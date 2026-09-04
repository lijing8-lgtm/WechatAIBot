$ErrorActionPreference = 'Continue'
$env:RUSTUP_TOOLCHAIN = 'stable-x86_64-pc-windows-msvc'  # A37 修卡死: MSVC toolchain (GNU 默认无 onnxruntime 二进制)
$env:PATH = 'C:\msvc\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\kits\bin\10.0.22621.0\x64;C:\Users\Administrator\.cargo\bin;' + $env:PATH
$env:INCLUDE = 'C:\msvc\VC\Tools\MSVC\14.44.35207\include;C:\kits\Include\10.0.22621.0\ucrt;C:\kits\Include\10.0.22621.0\um;C:\kits\Include\10.0.22621.0\shared'
$env:LIB = 'C:\msvc\VC\Tools\MSVC\14.44.35207\lib\x64;C:\kits\Lib\10.0.22621.0\ucrt\x64;C:\kits\Lib\10.0.22621.0\um\x64'
Remove-Item Env:LIBPATH -ErrorAction SilentlyContinue
Set-Location 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri'

$log = 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\build_v5.log'
Remove-Item $log -ErrorAction SilentlyContinue
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] cargo build --release (logged)"
& 'C:\Users\Administrator\.cargo\bin\cargo.exe' build --release 2>&1 | ForEach-Object { Write-Host $_; $_ | Out-File -FilePath $log -Encoding utf8 -Append }
$ec = $LASTEXITCODE
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] exit=$ec"
if ($ec -ne 0) {
    Write-Host "--- error grep ---"
    Get-Content $log | Select-String -Pattern "^error|panicked|failed" -Context 0,8 | Select-Object -First 3 | ForEach-Object { Write-Host $_.Line; $_.Context.PostContext | ForEach-Object { Write-Host "  $_" } }
}
