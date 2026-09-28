# v5.9.3 upload+deploy: zip -> remote sha check -> atomic rename -> version.json -> website -> verify
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\deploy-v593.ps1
$ErrorActionPreference = "Stop"
Set-Location "D:\minimax_backup\workspace\WechatAIBot-Rust"
$key = "$env:USERPROFILE\.ssh\dingdang_ecs.pem"
$ecs = "root@59.110.222.241"
$zip = "release_artifacts\WeikeAI-v5.9.3-setup.zip"
$node = "D:\nodejs\node.exe"

$sha = (Get-FileHash $zip -Algorithm SHA256).Hash
Write-Output "local sha = $sha"

# 1) upload zip to tmp name, verify remote sha, atomic rename, remove old 5.9.2 zip
scp -i $key -o StrictHostKeyChecking=no $zip "${ecs}:/var/www/dingdang.asia/microai/downloads/WeikeAI-v5.9.3-setup.zip.new" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "zip upload failed" }
ssh -i $key -o StrictHostKeyChecking=no $ecs "cd /var/www/dingdang.asia/microai/downloads && echo '$sha  WeikeAI-v5.9.3-setup.zip.new' | sha256sum -c - && mv WeikeAI-v5.9.3-setup.zip.new WeikeAI-v5.9.3-setup.zip && rm -f WeikeAI-v5.9.2-setup.zip *.bak && ls -la" 2>&1 | Write-Output
if ($LASTEXITCODE -ne 0) { throw "remote sha mismatch" }

# 2) version.json from real sha (changelog already customer-safe)
& $node scripts\gen-version-json-593.cjs
if ($LASTEXITCODE -ne 0) { throw "version.json failed" }
scp -i $key -o StrictHostKeyChecking=no release-artifacts\version.json "${ecs}:/var/www/dingdang.asia/microai/version.json" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "version.json upload failed" }

# 3) website page (must be version-bumped BEFORE this step)
scp -i $key -o StrictHostKeyChecking=no website\index.html "${ecs}:/var/www/dingdang.asia/microai/index.html" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "index.html upload failed" }

# 4) remote end-to-end verify
ssh -i $key -o StrictHostKeyChecking=no $ecs "curl -s https://dingdang.asia/microai/version.json | head -c 260; echo; curl -s -o /tmp/chk.zip https://dingdang.asia/microai/downloads/WeikeAI-v5.9.3-setup.zip && sha256sum /tmp/chk.zip && rm -f /tmp/chk.zip; curl -s -o /dev/null -w 'page=%{http_code}\n' https://dingdang.asia/microai/" 2>&1 | Write-Output
Write-Output "DEPLOY-593-OK"