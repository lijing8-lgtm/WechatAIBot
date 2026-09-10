# v5.38.7 真机发图+发文件 一键验证 (老板 9/10 /goal 拍板后手测)
# 前置:
#   1. 微信已登录; bot 已启动 (scripts\start-bot-detached.ps1 已在后台)
#   2. 文件传输助手在微信已存在 (默认所有微信账号都有)
#   3. data\media_send\images\测试图片.png 存在 (默认就有, bot 自带)
#   4. data\media_send\files\测试文件.txt 存在 (老板可手创建)
# 用法 (在文件传输助手里说 '发个图片' 后跑):
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\verify-send-image-file.ps1
# 验证项:
#   1. 微信主窗存在
#   2. 当前会话是文件传输助手 (指纹匹配)
#   3. bot 1-2 秒内调 send_image → 截图落证
#   4. bot 调 send_file → 截图落证
#   5. 报告 PASS/FAIL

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

Write-Host "== v5.38.7 真机发图+发文件 一键验证 ==" -ForegroundColor Cyan
Write-Host "前置: 微信已登录, bot 已启动, 在文件传输助手说 '发个图片'/'发个文件' 后跑"
Write-Host ""

cmd /c "cargo test --release --lib live_send_image_to_filehelper -- --ignored --nocapture 2>&1"
Write-Host "EXIT=$LASTEXITCODE"