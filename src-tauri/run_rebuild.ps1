$ErrorActionPreference = 'Continue'
$env:PATH = 'C:\msvc\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\kits\bin\10.0.22621.0\x64;C:\Users\Administrator\.cargo\bin;' + $env:PATH
$env:INCLUDE = 'C:\msvc\VC\Tools\MSVC\14.44.35207\include;C:\kits\Include\10.0.22621.0\ucrt;C:\kits\Include\10.0.22621.0\um;C:\kits\Include\10.0.22621.0\shared'
$env:LIB = 'C:\msvc\VC\Tools\MSVC\14.44.35207\lib\x64;C:\kits\Lib\10.0.22621.0\ucrt\x64;C:\kits\Lib\10.0.22621.0\um\x64'
Remove-Item Env:LIBPATH -ErrorAction SilentlyContinue
Set-Location 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri'
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] start direct cargo.exe invocation (no Start-Process)"
& 'C:\Users\Administrator\.cargo\bin\cargo.exe' build --release 2>&1 | ForEach-Object { Write-Host "[cargo] $_" }
Write-Host "Done. Last exit: $LASTEXITCODE"
