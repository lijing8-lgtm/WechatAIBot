# v5.9.11: 微客AI 的 Rust 检查/构建必须走 MSVC 链 (GNU 链 ort-sys 直接 build failed)。
#   用法: powershell -File scripts/cargo-msvc.ps1 check --release --lib
#         测试端参数走 -TestArgs "..." (Git Bash→PS -File 会把裸 -- 当参数结束符吞掉)
#   环境变量与 build-msvc.ps1 完全同源 (msvcVer/C:\msvc/C:\kits 三件套)。
#   输出落 scripts\cargo-msvc.log 并回显 — stdout 在部分宿主下会被吞, 文件是唯一可靠通道。
param(
  [Parameter(Position = 1, ValueFromRemainingArguments = $true)][string[]]$CargoArgs,
  [string]$TestArgs = ""
)
if ($TestArgs) { $CargoArgs = @($CargoArgs) + @('--') + ($TestArgs -split ' ') }
$ErrorActionPreference = "Stop"
$msvcVer = "14.44.35207"
$msvcRoot = "C:\msvc\VC\Tools\MSVC\$msvcVer"
$sdk = "C:\kits"
$sdkVer = "10.0.22621.0"
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"
$env:PATH = "$msvcRoot\bin\Hostx64\x64;$sdk\bin\$sdkVer\x64;$env:PATH"
$env:INCLUDE = "$msvcRoot\include;$sdk\Include\$sdkVer\ucrt;$sdk\Include\$sdkVer\um;$sdk\Include\$sdkVer\shared;$sdk\Include\$sdkVer\winrt;$sdk\Include\$sdkVer\cppwinrt"
$env:LIB = "$msvcRoot\lib\x64;$sdk\Lib\$sdkVer\ucrt\x64;$sdk\Lib\$sdkVer\um\x64"
# test 子命令必须带这个 (run-tests.ps1 头注释: 无 v6 manifest → 启动 0xc0000139)
if ($CargoArgs -contains "test") { $env:WEIKEAI_TEST_MANIFEST = "1" }
$ProjectRoot = Split-Path $PSScriptRoot -Parent
Set-Location (Join-Path $ProjectRoot "src-tauri")
$log = Join-Path $PSScriptRoot "cargo-msvc.log"
cmd /c "cargo $($CargoArgs -join ' ') > `"$log`" 2>&1"
$code = $LASTEXITCODE
Write-Host "exit=$code log=$log"
Get-Content $log -Tail 15 | ForEach-Object { Write-Host $_ }
exit $code
