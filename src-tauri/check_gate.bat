@echo off
rem 门禁改动后的 lib 编译 + 单测 (detached, 轮询 check_gate_exit.txt)
set "PATH=C:\msvc\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\Program Files (x86)\Windows Kits\10\bin\10.0.22621.0\x64;%PATH%"
set "INCLUDE=C:\msvc\VC\Tools\MSVC\14.44.35207\include;C:\Program Files (x86)\Windows Kits\10\Include\10.0.22621.0\ucrt;C:\Program Files (x86)\Windows Kits\10\Include\10.0.22621.0\shared;C:\Program Files (x86)\Windows Kits\10\Include\10.0.22621.0\um;C:\Program Files (x86)\Windows Kits\10\Include\10.0.22621.0\winrt"
set "LIB=C:\msvc\VC\Tools\MSVC\14.44.35207\lib\x64;C:\Program Files (x86)\Windows Kits\10\Lib\10.0.22621.0\ucrt\x64;C:\Program Files (x86)\Windows Kits\10\Lib\10.0.22621.0\um\x64"
cd /d D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri
set CARGO_INCREMENTAL=0
rustup run stable-x86_64-pc-windows-msvc cargo test --lib > check_gate_out.log 2>&1
echo EXIT=%ERRORLEVEL% > check_gate_exit.txt
