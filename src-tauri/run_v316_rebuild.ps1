# v3.1.6 rebuild: ensure embedded dist is index-V26bEdsK (v3.1.3/v3.1.4)
# Steps:
#  1) npm run build (refresh dist)
#  2) cargo build (debug profile -> target/debug/wechat-ai-bot.exe)
#  3) cargo build --release (release profile -> target/release/wechat-ai-bot.exe)
#  4) Copy debug exe to C:\WechatAI-Diag\wechat-ai-bot.exe (老板 dev workflow)
#  5) Grep new exe to verify embedded bundle = index-V26bEdsK

[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$ErrorActionPreference = 'Continue'

# MSVC env vars
$env:PATH = 'C:\msvc\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\kits\bin\10.0.22621.0\x64;C:\Users\Administrator\.cargo\bin;' + $env:PATH
$env:INCLUDE = 'C:\msvc\VC\Tools\MSVC\14.44.35207\include;C:\kits\Include\10.0.22621.0\ucrt;C:\kits\Include\10.0.22621.0\um;C:\kits\Include\10.0.22621.0\shared'
$env:LIB = 'C:\msvc\VC\Tools\MSVC\14.44.35207\lib\x64;C:\kits\Lib\10.0.22621.0\ucrt\x64;C:\kits\Lib\10.0.22621.0\um\x64'
Remove-Item Env:LIBPATH -ErrorAction SilentlyContinue

Set-Location 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri'
New-Item -ItemType Directory -Force -Path 'diag' | Out-Null

# Step 1: npm run build
Write-Host '===== 1) npm run build (refresh dist) =====' -ForegroundColor Cyan
Set-Location 'D:\minimax_backup\workspace\WechatAIBot-Rust'
& npm run build 2>&1 | Out-File 'diag/v316_npm_build.log' -Encoding utf8
$distJs = Get-ChildItem 'dist/assets/*.js' | Select-Object -First 1
Write-Host "npm exit=$LASTEXITCODE, dist js=$($distJs.Name) size=$($distJs.Length) mtime=$($distJs.LastWriteTime)"
if ($LASTEXITCODE -ne 0) {
    Write-Host 'npm run build FAILED' -ForegroundColor Red
    Get-Content 'diag/v316_npm_build.log' | Select-Object -Last 30
    exit 1
}

# Step 2: cargo build (debug)
Write-Host '===== 2) cargo build --lib (debug) =====' -ForegroundColor Cyan
Set-Location 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri'
& 'C:\Users\Administrator\.cargo\bin\cargo.exe' build --lib 2>&1 | Out-File 'diag/v316_cargo_build.log' -Encoding utf8
Write-Host "cargo build exit=$LASTEXITCODE"
if ($LASTEXITCODE -ne 0) {
    Write-Host 'cargo build FAILED' -ForegroundColor Red
    Get-Content 'diag/v316_cargo_build.log' | Select-Object -Last 30
    exit 1
}

# Step 3: cargo build --release
Write-Host '===== 3) cargo build --lib --release =====' -ForegroundColor Cyan
& 'C:\Users\Administrator\.cargo\bin\cargo.exe' build --lib --release 2>&1 | Out-File 'diag/v316_cargo_release.log' -Encoding utf8
Write-Host "cargo build --release exit=$LASTEXITCODE"
if ($LASTEXITCODE -ne 0) {
    Write-Host 'release build FAILED' -ForegroundColor Red
    Get-Content 'diag/v316_cargo_release.log' | Select-Object -Last 30
    exit 1
}

# Step 4: Copy debug exe to C:\WechatAI-Diag\
$debugExe = 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\debug\wechat-ai-bot.exe'
$devTarget = 'C:\WechatAI-Diag\wechat-ai-bot.exe'
if (Test-Path $debugExe) {
    $debugHash = (Get-FileHash -Path $debugExe -Algorithm SHA256).Hash
    Write-Host "debug exe SHA: $debugHash"
    Copy-Item -Path $debugExe -Destination $devTarget -Force
    $newHash = (Get-FileHash -Path $devTarget -Algorithm SHA256).Hash
    Write-Host "Copied -> $devTarget SHA: $newHash" -ForegroundColor Green
} else {
    Write-Host 'debug exe not found' -ForegroundColor Red
    exit 1
}

# Step 5: grep 新 exe 验证嵌入 bundle
Write-Host '===== 5) verify embedded bundle =====' -ForegroundColor Cyan
$rgOut = & 'C:\Users\Administrator\.cargo\bin\rg.exe' -a --no-config --line-buffered -o 'index-[A-Za-z0-9_-]{1,15}' $devTarget 2>&1 | Sort-Object -Unique
Write-Host "Embedded bundles in $devTarget :"
foreach ($b in $rgOut) { Write-Host "  $b" }

# Step 6: kill old process
Write-Host '===== 6) kill old wechat-ai-bot.exe =====' -ForegroundColor Cyan
$oldProc = Get-Process -Name 'wechat-ai-bot' -ErrorAction SilentlyContinue
if ($oldProc) {
    Write-Host "killing PID $($oldProc.Id) at $($oldProc.Path)"
    Stop-Process -Id $oldProc.Id -Force
    Start-Sleep -Seconds 2
} else {
    Write-Host 'no running process'
}

Write-Host '===== DONE =====' -ForegroundColor Green
Write-Host "老板手动启动: $devTarget"