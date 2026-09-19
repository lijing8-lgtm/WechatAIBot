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
Set-Location (Join-Path "D:\minimax_backup\workspace\WechatAIBot-Rust" "src-tauri")
# --include-ignored: 跑 vbcable 模块全部测试 = 两条 #[ignore] 真机自检
# (dummy inf 回滚路径 + 真 INF 第二实例装成功路径) + HWID 解析等普通单测
cmd /c "cargo test --release --lib vbcable -- --include-ignored --nocapture > `"D:\minimax_backup\workspace\WechatAIBot-Rust\scripts\vbcable-selftest.log`" 2>&1"
"exit=$LASTEXITCODE" | Add-Content "D:\minimax_backup\workspace\WechatAIBot-Rust\scripts\vbcable-selftest.log"
