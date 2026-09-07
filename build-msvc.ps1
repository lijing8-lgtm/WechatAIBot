# MSVC 原生链构建 (rustup gnu 默认链 ort-sys 无预编译包, 必须 msvc)
$ErrorActionPreference = "Stop"
$msvcVer = "14.44.35207"
$msvcRoot = "C:\msvc\VC\Tools\MSVC\$msvcVer"
$sdk = "C:\kits"
$sdkVer = "10.0.22621.0"

$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"
$env:PATH = "$msvcRoot\bin\Hostx64\x64;$sdk\bin\$sdkVer\x64;$env:PATH"
$env:INCLUDE = "$msvcRoot\include;$sdk\Include\$sdkVer\ucrt;$sdk\Include\$sdkVer\um;$sdk\Include\$sdkVer\shared;$sdk\Include\$sdkVer\winrt;$sdk\Include\$sdkVer\cppwinrt"
$env:LIB = "$msvcRoot\lib\x64;$sdk\Lib\$sdkVer\ucrt\x64;$sdk\Lib\$sdkVer\um\x64"

Set-Location "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri"
cmd /c "cargo build --release > build_msvc.log 2>&1"
$code = $LASTEXITCODE
Get-Content build_msvc.log -Tail 5
Write-Host "EXIT=$code"
exit $code
