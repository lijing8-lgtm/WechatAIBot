# v5.8.15 candidate build chain (键鼠闸 B 档: 12s->5s / 界面静默 / 回车带 / send_down+Alt+补键 全补 mark)
# run-tests -> build-msvc -> NSIS installer -> make-zip -> verify-zip
$ErrorActionPreference = 'Continue'
$repo = 'D:\minimax_backup\workspace\WechatAIBot-Rust'
$node = 'D:\nodejs\node.exe'
$stamp = Get-Date -Format 'yyyyMMdd-HHmm'

Write-Host "===== [1/5] run-tests ====="
powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $repo 'scripts\run-tests.ps1')
if ($LASTEXITCODE -ne 0) { Write-Host "CHAIN STOP: tests red"; exit 1 }

Write-Host "===== [2/5] build-msvc ====="
powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $repo 'build-msvc.ps1')
if ($LASTEXITCODE -ne 0) { Write-Host "CHAIN STOP: build-msvc failed"; exit 1 }

Write-Host "===== [3/5] NSIS installer ====="
powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $repo 'src-tauri\tools\build_installer.ps1')
if ($LASTEXITCODE -ne 0) { Write-Host "CHAIN STOP: installer failed"; exit 1 }

Write-Host "===== [4/5] locate artifacts ====="
$ins = Get-ChildItem (Join-Path $repo 'src-tauri\target\release\bundle') -Recurse -Filter '*.exe' -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -match 'setup' } | Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $ins) {
    $ins = Get-ChildItem (Join-Path $repo 'src-tauri\build_installer') -Recurse -Filter '*.exe' -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -match 'setup' } | Sort-Object LastWriteTime -Descending | Select-Object -First 1
}
if (-not $ins) { Write-Host "CHAIN STOP: installer exe not found"; exit 1 }
Write-Host ("installer: " + $ins.FullName)
$zip = Join-Path $repo ("release_artifacts\WeikeAI-v5.8.15-setup-$stamp.zip")
New-Item -ItemType Directory -Force -Path (Split-Path $zip) | Out-Null

Write-Host "===== [5/5] make-zip + verify-zip ====="
& $node (Join-Path $repo 'make-zip.cjs') $ins.FullName $zip
if ($LASTEXITCODE -ne 0) { Write-Host "CHAIN STOP: make-zip failed"; exit 1 }
& $node (Join-Path $repo 'verify-zip.cjs') $ins.FullName $zip
if ($LASTEXITCODE -ne 0) { Write-Host "CHAIN STOP: verify-zip failed"; exit 1 }

Write-Host "===== sha256 ====="
$sha = Get-FileHash -Algorithm SHA256 $ins.FullName; Write-Host ("installer sha256: " + $sha.Hash)
$shaz = Get-FileHash -Algorithm SHA256 $zip; Write-Host ("zip sha256: " + $shaz.Hash)
$exe = Join-Path $repo 'src-tauri\target\release\wechat-ai-bot.exe'
$shaE = Get-FileHash -Algorithm SHA256 $exe; Write-Host ("payload exe sha256: " + $shaE.Hash)
Write-Host ("zip path: " + $zip)
Write-Host "CHAIN ALL PASS (local candidate only - nothing uploaded)"
