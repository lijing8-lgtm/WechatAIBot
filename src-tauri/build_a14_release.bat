@echo off
set "CARGO_INCREMENTAL=0"
set "PATH=C:\msvc\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\Program Files (x86)\Windows Kits\10\bin\10.0.22621.0\x64;%PATH%"
set "INCLUDE=C:\msvc\VC\Tools\MSVC\14.44.35207\include;C:\Program Files (x86)\Windows Kits\10\Include\10.0.22621.0\ucrt;C:\Program Files (x86)\Windows Kits\10\Include\10.0.22621.0\shared;C:\Program Files (x86)\Windows Kits\10\Include\10.0.22621.0\um;C:\Program Files (x86)\Windows Kits\10\Include\10.0.22621.0\winrt"
set "LIB=C:\msvc\VC\Tools\MSVC\14.44.35207\lib\x64;C:\Program Files (x86)\Windows Kits\10\Lib\10.0.22621.0\ucrt\x64;C:\Program Files (x86)\Windows Kits\10\Lib\10.0.22621.0\um\x64"
cd /d D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri
rem ????? (MEMORY ??): dist ?? index-m0r0tVvm.js, ?? clean -p ?????
rustup run stable-x86_64-pc-windows-msvc cargo clean -p wechat-ai-bot
rustup run stable-x86_64-pc-windows-msvc cargo build --release > build_a14_release.log 2>&1
echo EXIT=%ERRORLEVEL% > build_a14_release_exit.txt
