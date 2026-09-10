# α″ 支柱③ 真机探针: OLE完整手势(O) vs CF_DIB/CF_HDROP粘贴(V) 双路对比 (老板 9/10 批准)
# 前置: 1) 微信已登录 2) 人工点开「文件传输助手」会话并保持 (红线不过=测试panic终止)
# 产出: PROBE_RESULT 逐条 + data\probe_assets\probe_after_*.png 存证
# 判定: 都过→生产钉 ole; 只V过→钉 paste; 都挂→拿存证回炉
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
cmd /c "cargo test --release --lib live_probe_media_ole_vs_paste -- --ignored --nocapture 2>&1"
Write-Host "PROBE_EXIT=$LASTEXITCODE"
Write-Host "存证目录: $repo\src-tauri\data\probe_assets\"
