# v3.1.4 bundle script (skip cargo test - 0xc0000139 unrelated to product)
# v3.1.5 fix: add step 2.5 npm run build (cargo tauri bundle does NOT trigger beforeBuildCommand)
# Steps:
#  1) cargo check --lib
#  2) cargo build --lib --release
#  2.5) npm run build (refresh frontend dist; cargo tauri bundle skips beforeBuildCommand)
#  3) cargo tauri bundle --bundles nsis
#  4) Compute SHA256 + show path

[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$ErrorActionPreference = 'Continue'

# MSVC env vars
$env:PATH = 'C:\msvc\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\kits\bin\10.0.22621.0\x64;C:\Users\Administrator\.cargo\bin;' + $env:PATH
$env:INCLUDE = 'C:\msvc\VC\Tools\MSVC\14.44.35207\include;C:\kits\Include\10.0.22621.0\ucrt;C:\kits\Include\10.0.22621.0\um;C:\kits\Include\10.0.22621.0\shared'
$env:LIB = 'C:\msvc\VC\Tools\MSVC\14.44.35207\lib\x64;C:\kits\Lib\10.0.22621.0\ucrt\x64;C:\kits\Lib\10.0.22621.0\um\x64'
Remove-Item Env:LIBPATH -ErrorAction SilentlyContinue

Set-Location 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri'
New-Item -ItemType Directory -Force -Path 'diag' | Out-Null

# Step 1
Write-Host '===== 1) cargo check --lib =====' -ForegroundColor Cyan
& 'C:\Users\Administrator\.cargo\bin\cargo.exe' check --lib 2>&1 | Out-File 'diag/v314_check.log' -Encoding utf8
Write-Host "exit=$LASTEXITCODE"
if ($LASTEXITCODE -ne 0) {
    Write-Host 'cargo check FAILED' -ForegroundColor Red
    Get-Content 'diag/v314_check.log' | Select-Object -Last 30
    exit 1
}

# Step 2
Write-Host '===== 2) cargo build --lib --release =====' -ForegroundColor Cyan
& 'C:\Users\Administrator\.cargo\bin\cargo.exe' build --lib --release 2>&1 | Out-File 'diag/v314_build.log' -Encoding utf8
Write-Host "exit=$LASTEXITCODE"
if ($LASTEXITCODE -ne 0) {
    Write-Host 'release build FAILED' -ForegroundColor Red
    Get-Content 'diag/v314_build.log' | Select-Object -Last 30
    exit 1
}

# Step 2.5 - npm run build (refresh frontend dist, cargo tauri bundle skips beforeBuildCommand)
Write-Host '===== 2.5) npm run build (refresh dist) =====' -ForegroundColor Cyan
Set-Location 'D:\minimax_backup\workspace\WechatAIBot-Rust'
& npm run build 2>&1 | Out-File 'diag/v314_npm_build.log' -Encoding utf8
$npmExit = $LASTEXITCODE
Set-Location 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri'
$distJs = Get-ChildItem 'D:\minimax_backup\workspace\WechatAIBot-Rust\dist\assets\*.js' | Select-Object -First 1
Write-Host "npm exit=$npmExit, dist js=$($distJs.Name) size=$($distJs.Length) mtime=$($distJs.LastWriteTime)"
if ($npmExit -ne 0) {
    Write-Host 'npm run build FAILED' -ForegroundColor Red
    Get-Content 'diag/v314_npm_build.log' | Select-Object -Last 30
    exit 1
}

# Step 3
Write-Host '===== 3) cargo tauri bundle --bundles nsis =====' -ForegroundColor Cyan
& 'C:\Users\Administrator\.cargo\bin\cargo.exe' tauri bundle --bundles nsis 2>&1 | Out-File 'diag/v314_bundle.log' -Encoding utf8
Write-Host "bundle exit=$LASTEXITCODE"
if ($LASTEXITCODE -ne 0) {
    Write-Host 'bundle FAILED' -ForegroundColor Red
    Get-Content 'diag/v314_bundle.log' | Select-Object -Last 30
    exit 1
}

# Step 4
Write-Host '===== 4) SHA256 + Path =====' -ForegroundColor Cyan
$pkg = Get-ChildItem 'target/release/bundle/nsis/*.exe' | Select-Object -First 1
if ($pkg) {
    $hash = (Get-FileHash -Path $pkg.FullName -Algorithm SHA256).Hash
    $size = $pkg.Length
    $mtime = $pkg.LastWriteTime
    Write-Host "PATH: $($pkg.FullName)" -ForegroundColor Green
    Write-Host ("SIZE: {0} bytes ({1} MB)" -f $size, [math]::Round($size / 1MB, 2)) -ForegroundColor Green
    Write-Host "SHA256: $hash" -ForegroundColor Green
    Write-Host "MTIME: $mtime" -ForegroundColor Green
} else {
    Write-Host 'NSIS installer not found' -ForegroundColor Red
}

Write-Host '===== DONE =====' -ForegroundColor Green