$ErrorActionPreference = "Continue"
$msvcVer = "14.44.35207"
$msvcRoot = "C:\msvc\VC\Tools\MSVC\$msvcVer"
$sdk = "C:\kits"
if (-not (Test-Path $sdk)) { $sdk = "C:\Program Files (x86)\Windows Kits\10" }
$sdkVer = "10.0.22621.0"
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"
$env:PATH = "$msvcRoot\bin\Hostx64\x64;$sdk\bin\$sdkVer\x64;$env:PATH"
$env:INCLUDE = "$msvcRoot\include;$sdk\Include\$sdkVer\ucrt;$sdk\Include\$sdkVer\um;$sdk\Include\$sdkVer\shared;$sdk\Include\$sdkVer\winrt;$sdk\Include\$sdkVer\cppwinrt"
$env:LIB = "$msvcRoot\lib\x64;$sdk\Lib\$sdkVer\ucrt\x64;$sdk\Lib\$sdkVer\um\x64"
Set-Location "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri"
Write-Host "== cargo check --release --all-targets =="
cmd /c "cargo check --release --all-targets 2>&1" | Select-String -Pattern "^error|^warning: unused|error\[|cannot find|expected|mismatched|--> " -Context 0,1
Write-Host "CHECK_EXIT=$LASTEXITCODE"
