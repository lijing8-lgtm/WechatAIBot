$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'

# Clean tauri build cache + release cache (force re-embed dist)
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] Cleaning build cache..."
Remove-Item "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\build" -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\.fingerprint" -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\incremental" -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\bundle" -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\nsis" -Recurse -Force -ErrorAction SilentlyContinue

# MSVC env
$env:PATH = 'C:\msvc\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\kits\bin\10.0.22621.0\x64;C:\Users\Administrator\.cargo\bin;' + $env:PATH
$env:INCLUDE = 'C:\msvc\VC\Tools\MSVC\14.44.35207\include;C:\kits\Include\10.0.22621.0\ucrt;C:\kits\Include\10.0.22621.0\um;C:\kits\Include\10.0.22621.0\shared'
$env:LIB = 'C:\msvc\VC\Tools\MSVC\14.44.35207\lib\x64;C:\kits\Lib\10.0.22621.0\ucrt\x64;C:\kits\Lib\10.0.22621.0\um\x64'
Remove-Item Env:LIBPATH -ErrorAction SilentlyContinue

Set-Location 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri'
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] cargo build --release (clean rebuild + devUrl removed + base='')"
& 'C:\Users\Administrator\.cargo\bin\cargo.exe' build --release 2>&1
$ec = $LASTEXITCODE
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] cargo build exit=$ec"

if ($ec -ne 0) {
    Write-Host "cargo build FAILED, aborting"
    exit $ec
}

Write-Host "[$(Get-Date -Format 'HH:mm:ss')] cargo tauri bundle --bundles nsis"
& 'C:\Users\Administrator\.cargo\bin\cargo.exe' tauri bundle --bundles nsis 2>&1
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] bundle done, exit=$LASTEXITCODE"
