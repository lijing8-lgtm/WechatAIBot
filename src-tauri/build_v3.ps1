$ErrorActionPreference = 'Continue'
$env:PATH = 'C:\msvc\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\kits\bin\10.0.22621.0\x64;C:\Users\Administrator\.cargo\bin;' + $env:PATH
$env:INCLUDE = 'C:\msvc\VC\Tools\MSVC\14.44.35207\include;C:\kits\Include\10.0.22621.0\ucrt;C:\kits\Include\10.0.22621.0\um;C:\kits\Include\10.0.22621.0\shared'
$env:LIB = 'C:\msvc\VC\Tools\MSVC\14.44.35207\lib\x64;C:\kits\Lib\10.0.22621.0\ucrt\x64;C:\kits\Lib\10.0.22621.0\um\x64'
Remove-Item Env:LIBPATH -ErrorAction SilentlyContinue
Set-Location 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri'

$log = 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\build_v3.log'
Remove-Item $log -ErrorAction SilentlyContinue
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] cargo build --release"
& 'C:\Users\Administrator\.cargo\bin\cargo.exe' build --release 2>&1 | ForEach-Object { Write-Host $_; $_ | Out-File -FilePath $log -Encoding utf8 -Append }
$ec = $LASTEXITCODE
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] exit=$ec"

if ($ec -ne 0) {
    Write-Host "--- errors ---"
    Get-Content $log -ErrorAction SilentlyContinue | Select-String -Pattern "^error" -Context 0,8 | Select-Object -First 5 | ForEach-Object { Write-Host $_.Line; $_.Context.PostContext | ForEach-Object { Write-Host "  $_" } }
}
