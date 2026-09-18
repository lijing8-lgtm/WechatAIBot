# v5.9.11: 出包前真机自检 —— 用管理员跑 vbcable_install 的 #[ignore] 生命周期测试
# (假 inf 造节点→拆回, 不碰真 VB-Cable)。老板机 UAC=0, RunAs 静默。
# 用法: powershell -File scripts/vbcable-selftest.ps1 ; 看 scripts\vbcable-selftest.log
$ErrorActionPreference = "Stop"
$ProjectRoot = Split-Path $PSScriptRoot -Parent
$log = Join-Path $PSScriptRoot "vbcable-selftest.log"
$inner = Join-Path $PSScriptRoot "vbcable-selftest-inner.ps1"
@'
$ErrorActionPreference = "Stop"
$msvcVer = "14.44.35207"
$msvcRoot = "C:\msvc\VC\Tools\MSVC\$msvcVer"
$sdk = "C:\kits"
$sdkVer = "10.0.22621.0"
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"
$env:PATH = "$msvcRoot\bin\Hostx64\x64;$sdk\bin\$sdkVer\x64;$env:PATH"
$env:INCLUDE = "$msvcRoot\include;$sdk\Include\$sdkVer\ucrt;$sdk\Include\$sdkVer\um;$sdk\Include\$sdkVer\shared;$sdk\Include\$sdkVer\winrt;$sdk\Include\$sdkVer\cppwinrt"
$env:LIB = "$msvcRoot\lib\x64;$sdk\Lib\$sdkVer\ucrt\x64;$sdk\Lib\$sdkVer\um\x64"
# run-tests.ps1 头注释铁律: 无 v6 manifest → 测试 exe 启动即 0xc0000139 (9/19 实锤踩中)
$env:WEIKEAI_TEST_MANIFEST = "1"
Set-Location (Join-Path "{PROJECTROOT}" "src-tauri")
# --include-ignored: 跑 vbcable 模块全部测试 = 两条 #[ignore] 真机自检
# (dummy inf 回滚路径 + 真 INF 第二实例装成功路径) + HWID 解析等普通单测
cmd /c "cargo test --release --lib vbcable -- --include-ignored --nocapture > `"{LOG}`" 2>&1"
"exit=$LASTEXITCODE" | Add-Content "{LOG}"
'@ -replace '\{PROJECTROOT\}', $ProjectRoot -replace '\{LOG\}', $log | Set-Content -Encoding UTF8 $inner
Write-Host "[selftest] RunAs 提权跑中 (老板机 UAC=0 应无弹窗) ..."
Start-Process powershell -Verb RunAs -ArgumentList @("-NoProfile","-ExecutionPolicy","Bypass","-WindowStyle","Hidden","-File", "`"$inner`"") -Wait
Write-Host "[selftest] ===== $log ====="
Get-Content $log
exit 0
