$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'

# MSVC env
$env:PATH = 'C:\msvc\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\kits\bin\10.0.22621.0\x64;C:\Users\Administrator\.cargo\bin;' + $env:PATH
$env:INCLUDE = 'C:\msvc\VC\Tools\MSVC\14.44.35207\include;C:\kits\Include\10.0.22621.0\ucrt;C:\kits\Include\10.0.22621.0\um;C:\kits\Include\10.0.22621.0\shared'
$env:LIB = 'C:\msvc\VC\Tools\MSVC\14.44.35207\lib\x64;C:\kits\Lib\10.0.22621.0\ucrt\x64;C:\kits\Lib\10.0.22621.0\um\x64'
Remove-Item Env:LIBPATH -ErrorAction SilentlyContinue

Set-Location 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri'

# 老板 8/27 18:09+ P0 强制: 删 release/bundle + release/wechat-ai-bot.exe, 防止 cargo 缓存跳步
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] Cleaning release artifacts..."
Remove-Item "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\bundle" -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\nsis" -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\wechat-ai-bot.exe" -ErrorAction SilentlyContinue
Remove-Item "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\wechat_ai_bot_lib.dll" -ErrorAction SilentlyContinue

Write-Host "[$(Get-Date -Format 'HH:mm:ss')] cargo build --release (clean)"
& 'C:\Users\Administrator\.cargo\bin\cargo.exe' build --release 2>&1 | Select-Object -Last 3
$ec = $LASTEXITCODE
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] cargo build exit=$ec"
if ($ec -ne 0) { exit $ec }

Write-Host "[$(Get-Date -Format 'HH:mm:ss')] cargo tauri bundle --bundles nsis"
& 'C:\Users\Administrator\.cargo\bin\cargo.exe' tauri bundle --bundles nsis 2>&1 | Select-Object -Last 5
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] bundle exit=$LASTEXITCODE"
