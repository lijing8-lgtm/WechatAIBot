@echo off
REM v3.1.6 detached build wrapper (ASCII only)
set PATH=C:\msvc\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\kits\bin\10.0.22621.0\x64;C:\Users\Administrator\.cargo\bin;%PATH%
set INCLUDE=C:\msvc\VC\Tools\MSVC\14.44.35207\include;C:\kits\Include\10.0.22621.0\ucrt;C:\kits\Include\10.0.22621.0\um;C:\kits\Include\10.0.22621.0\shared
set LIB=C:\msvc\VC\Tools\MSVC\14.44.35207\lib\x64;C:\kits\Lib\10.0.22621.0\ucrt\x64;C:\kits\Lib\10.0.22621.0\um\x64
set LIBPATH=
cd /d D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri
call C:\Users\Administrator\.cargo\bin\cargo.exe build
echo BUILD_EXIT=%ERRORLEVEL%
