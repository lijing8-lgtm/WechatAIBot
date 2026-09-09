# v5.38.6 真机发图验证 (老板 9/10 目标③) — MSVC 环境同 run-tests.ps1, 但跑 #[ignore] 真机测试
# 前置: 微信已登录; 目标会话=文件传输助手 (测试内钉死, 零真实客户)
$ErrorActionPreference = "Continue"
$repo = Split-Path -Parent $PSScriptRoot
$msvcVer = "14.44.35207"
$msvcRoot = "C:\msvc\VC\Tools\MSVC\$msvcVer"
$sdk = "C:\kits"
$sdkVer = "10.0.22621.0"
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"
$env:PATH = "$msvcRoot\bin\Hostx64\x64;$sdk\bin\$sdkVer\x64;$env:PATH"
$env:INCLUDE = "$msvcRoot\include;$sdk\Include\$sdkVer\ucrt;$sdk\Include\$sdkVer\um;$sdk\Include\$sdkVer\shared;$sdk\Include\$sdkVer\winrt;$sdk\Include\$sdkVer\cppwinrt"
$env:LIB = "$msvcRoot\lib\x64;$sdk\Lib\$sdkVer\ucrt\x64;$sdk\Lib\$sdkVer\um\x64"
$env:WEIKEAI_TEST_MANIFEST = "1"
Set-Location (Join-Path $repo "src-tauri")
cmd /c "cargo test --release --lib live_send_image_to_filehelper -- --ignored --nocapture 2>&1"
Write-Host "LIVE_EXIT=$LASTEXITCODE"
