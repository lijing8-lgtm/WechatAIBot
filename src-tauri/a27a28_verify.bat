@echo off
setlocal
set "PATH=C:\vctools\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\kits\bin\10.0.22621.0\x64;%PATH%"
set "INCLUDE=C:\vctools\VC\Tools\MSVC\14.44.35207\include;C:\kits\Include\10.0.22621.0\ucrt;C:\kits\Include\10.0.22621.0\um;C:\kits\Include\10.0.22621.0\shared;C:\kits\Include\10.0.22621.0\winrt"
set "LIB=C:\vctools\VC\Tools\MSVC\14.44.35207\lib\x64;C:\kits\Lib\10.0.22621.0\ucrt\x64;C:\kits\Lib\10.0.22621.0\um\x64"
set "RUSTUP_TOOLCHAIN=stable-x86_64-pc-windows-msvc"
set "CARGO_INCREMENTAL=0"
cd /d D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri
echo ===== STEP1 cargo check --lib =====
"C:\Users\Administrator\.rustup\toolchains\stable-x86_64-pc-windows-msvc\bin\cargo.exe" check --lib
echo CHECK_EXIT=%errorlevel%
echo ===== STEP2 cargo test --lib (A27/A28 相关单测) =====
"C:\Users\Administrator\.rustup\toolchains\stable-x86_64-pc-windows-msvc\bin\cargo.exe" test --lib -- rules:: history_store:: reply_pace:: kb_context_builder::
echo TEST_EXIT=%errorlevel%
