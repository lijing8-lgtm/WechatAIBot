# 一键回归: 单元测试 (P0-2 第一步) — 微客AI助手 v5.6.1
# 用法: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\run-tests.ps1
# 产出: tests\last-run\cargo-test-<时间戳>.log (运行输出存档)
#
# 为什么必须设 WEIKEAI_TEST_MANIFEST=1:
#   测试二进制导入了 comctl32!TaskDialogIndirect (只在 v6), 无内嵌 manifest 时
#   解析到 5.82 老版 → 启动即 STATUS_ENTRYPOINT_NOT_FOUND (0xc0000139)。
#   build.rs 检测该环境变量后为链接注入 /MANIFEST:EMBED (见 build.rs 注释)。
#   普通出包 (build-msvc.ps1 / tauri build) 不设该变量, 链接行为零变化。

$ErrorActionPreference = "Continue"
$repo = Split-Path -Parent $PSScriptRoot
$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$outDir = Join-Path $repo "tests\last-run"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$log = Join-Path $outDir "cargo-test-$stamp.log"

# MSVC 原生链 (本机 rustup 默认 GNU, ort-sys 必须 MSVC; 见 build-msvc.ps1 同款环境)
# 9/28 审计 P1-7: 原实现写死 C:\msvc\VC\Tools\MSVC\14.44.35207 + 10.0.22621.0 绝对路径,
#   换机/升小版本/上 CI 直接跑不了。改**自动发现优先**: vswhere 找 VS → VC\Tools\MSVC
#   最高版; Windows Kits → 最高 SDK。发现失败回退本机历史路径, 本机构建链零行为变化。
$msvcVer = "14.44.35207"
$msvcRoot = "C:\msvc\VC\Tools\MSVC\$msvcVer"
$sdk = "C:\kits"
$sdkVer = "10.0.22621.0"
try {
  $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
  if (Test-Path $vswhere) {
    $vsPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null
    if ($vsPath -and (Test-Path (Join-Path $vsPath "VC\Tools\MSVC"))) {
      $found = (Get-ChildItem (Join-Path $vsPath "VC\Tools\MSVC") -Directory | Sort-Object Name -Descending | Select-Object -First 1).FullName
      if ($found) { $msvcRoot = $found }
    }
  }
  foreach ($cand in @((Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10"), "C:\kits")) {
    if (Test-Path (Join-Path $cand "Lib")) {
      $sdk = $cand
      $v = (Get-ChildItem (Join-Path $cand "Lib") -Directory | Where-Object { $_.Name -match "^\d+\." } | Sort-Object Name -Descending | Select-Object -First 1).Name
      if ($v) { $sdkVer = $v }
      break
    }
  }
  if (-not (Test-Path (Join-Path $msvcRoot "bin\Hostx64\x64"))) { throw "发现结果无效" }
  Write-Host ("[env] MSVC=" + $msvcRoot + "  SDK=" + $sdk + " " + $sdkVer)
} catch {
  Write-Host ("[env] 自动发现失败, 回退历史路径: " + $msvcRoot + " / " + $sdk + " " + $sdkVer)
}
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"
$env:PATH = "$msvcRoot\bin\Hostx64\x64;$sdk\bin\$sdkVer\x64;$env:PATH"
$env:INCLUDE = "$msvcRoot\include;$sdk\Include\$sdkVer\ucrt;$sdk\Include\$sdkVer\um;$sdk\Include\$sdkVer\shared;$sdk\Include\$sdkVer\winrt;$sdk\Include\$sdkVer\cppwinrt"
$env:LIB = "$msvcRoot\lib\x64;$sdk\Lib\$sdkVer\ucrt\x64;$sdk\Lib\$sdkVer\um\x64"
$env:WEIKEAI_TEST_MANIFEST = "1"

Set-Location (Join-Path $repo "src-tauri")
Write-Host "== cargo test --release --lib (log: $log)"
# --test-threads=1 (v5.8.13): suite depends on process-global state (session DPI scale
#   CURRENT_DPI_SCALE). In parallel runs, roi_detector DPI tests leave the global at
#   1.5/2.0 and poison watcher tests whose fixtures assume 1.0 (8 red tests, 9/14 night).
#   Serial is the correct semantics here; production has a single watcher thread anyway.
cmd /c "cargo test --release --lib -- --test-threads=1 > `"$log`" 2>&1"
$code = $LASTEXITCODE
Get-Content $log -Tail 12

# 提取测试统计行进存档摘要
$stats = Select-String -Path $log -Pattern "test result:" | ForEach-Object { $_.Line }
Write-Host "== 结果统计:"
$stats | ForEach-Object { Write-Host "   $_" }
Write-Host "EXIT=$code"
exit $code
