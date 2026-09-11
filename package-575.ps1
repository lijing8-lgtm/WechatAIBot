# 5.7.5 出包: MSVC 环境 + tauri build (vite dist -> cargo release -> NSIS installer)
# 复刻 build-msvc.ps1 的 MSVC 原生链 (ort-sys 必须 msvc), 额外把 node 目录塞进 PATH
#   以便 tauri 的 beforeBuildCommand "npm run build" 走绝对 node (npm 不在 PATH)。
# 产出: src-tauri\target\release\bundle\nsis\微客AI助手_5.7.5_x64-setup.exe
#       src-tauri\target\release\wechat-ai-bot.exe (载荷 exe)
# 铁律: 出包后必查 exe/安装包 mtime > commit 44b7ac3, 防 stale 包。
$ErrorActionPreference = "Stop"

# --- MSVC 原生链 env (同 build-msvc.ps1) ---
$msvcVer  = "14.44.35207"
$msvcRoot = "C:\msvc\VC\Tools\MSVC\$msvcVer"
$sdk      = "C:\kits"
$sdkVer   = "10.0.22621.0"
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"
$env:PATH  = "$msvcRoot\bin\Hostx64\x64;$sdk\bin\$sdkVer\x64;$env:PATH"
$env:INCLUDE = "$msvcRoot\include;$sdk\Include\$sdkVer\ucrt;$sdk\Include\$sdkVer\um;$sdk\Include\$sdkVer\shared;$sdk\Include\$sdkVer\winrt;$sdk\Include\$sdkVer\cppwinrt"
$env:LIB = "$msvcRoot\lib\x64;$sdk\Lib\$sdkVer\ucrt\x64;$sdk\Lib\$sdkVer\um\x64"

# --- node/npm 绝对路径塞 PATH (npm 不在系统 PATH); 版本目录名会变, 自动取最新含 node.exe 的 ---
$verRoot = "C:\Users\Administrator\.workbuddy\binaries\node\versions"
$nodeDir = Get-ChildItem $verRoot -Directory | Where-Object { Test-Path (Join-Path $_.FullName "node.exe") } | Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty FullName
if (-not $nodeDir) { throw "找不到 node.exe (检查 $verRoot)" }
Write-Host "nodeDir = $nodeDir"
$env:PATH = "$nodeDir;$env:PATH"

$repo = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $repo

Write-Host "== node/npm check =="
& "$nodeDir\node.exe" --version
& "$nodeDir\npm.cmd"  --version

Write-Host "== tauri build (vite + cargo release + nsis) =="
$tauri = Join-Path $repo "node_modules\@tauri-apps\cli\tauri.js"
$log = Join-Path $repo "package-575.log"
cmd /c "`"$nodeDir\node.exe`" `"$tauri`" build > `"$log`" 2>&1"
$code = $LASTEXITCODE
Write-Host "== tauri build EXIT=$code =="
Get-Content $log -Tail 20
exit $code
