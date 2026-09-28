# =============================================================
# WeikeAI v5.8.13 ECS hot-update push chain - STAGED, NOT EXECUTED
# Guard: runs ONLY when boss explicitly says "push" and operator sets
#        WEIKEAI_PUSH_APPROVED=1  (red line: no prod ECS writes without boss approval)
# Order enforced: zip FIRST, version.json AFTER (iron rule: xian zip hou json)
# Fill $ZipName/$ZipSha/$InsSha from the build chain output before running.
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\deploy-v5813-staged.ps1
# =============================================================
$ErrorActionPreference = "Stop"
if ($env:WEIKEAI_PUSH_APPROVED -ne "1") {
    Write-Host "BLOCKED: waiting for boss approval. Set WEIKEAI_PUSH_APPROVED=1 only after boss says go."
    exit 1
}

$repo = Split-Path -Parent $PSScriptRoot
$ecsHost = "root@59.110.222.241"
$ecsRoot = "/var/www/dingdang.asia/microai"
$key = "$env:USERPROFILE\.ssh\dingdang_ecs.pem"

# ---- FILL AFTER BUILD CHAIN (chain 20260914-0921, quota-gate fix build) ----
$ZipName = "WeikeAI-v5.8.13-setup.zip"
$ZipSha  = "B9E55015A2C34A3690F95B7BF4E7E477C867B0316166F623074195CA03046777"
$InsSha  = "7E00B341C5259917AC5F09BE0449DDB79D47F35338C2C02F243A388787C7B3A3"
# --------------------------------

$zipLocal = Get-ChildItem (Join-Path $repo "release_artifacts\WeikeAI-v5.8.13-setup-20260914-0921.zip") -ErrorAction SilentlyContinue
if (-not $zipLocal) { Write-Host "FAIL: candidate zip missing"; exit 1 }
$zipLocal = $zipLocal.FullName
$insLocal = Get-ChildItem (Join-Path $repo "src-tauri\target\release\bundle\nsis\*5.8.13_x64-setup.exe") | Select-Object -First 1

# [0] pre-flight: local artifacts + sha match
if (-not (Test-Path $zipLocal)) { Write-Host "FAIL: zip missing $zipLocal"; exit 1 }
$zipShaActual = (Get-FileHash $zipLocal -Algorithm SHA256).Hash
if ($zipShaActual -ne $ZipSha) { Write-Host "FAIL: zip sha mismatch local=$zipShaActual expected=$ZipSha"; exit 1 }
$insShaActual = (Get-FileHash $insLocal.FullName -Algorithm SHA256).Hash
if ($insShaActual -ne $InsSha) { Write-Host "FAIL: installer sha mismatch"; exit 1 }
Write-Host "[0] local artifacts + sha OK"

# [1] upload zip FIRST
scp -i $key "$zipLocal" "${ecsHost}:${ecsRoot}/downloads/$ZipName"
if ($LASTEXITCODE -ne 0) { Write-Host "FAIL: scp zip"; exit 1 }
Write-Host "[1] zip uploaded"

# [2] remote sha verify (byte-identical) BEFORE touching version.json
$remoteSha = ssh -i $key $ecsHost "sha256sum ${ecsRoot}/downloads/$ZipName | cut -d' ' -f1"
if ("$remoteSha".Trim().ToUpper() -ne $ZipSha.ToUpper()) {
    Write-Host "FAIL: remote zip sha mismatch remote=$remoteSha"; exit 1
}
Write-Host "[2] remote zip sha MATCH (iron rule satisfied: zip live before json)"

# [3] upload version.json + changed pages (local edits already committed)
scp -i $key (Join-Path $repo "website\version.json") "${ecsHost}:${ecsRoot}/version.json"
scp -i $key (Join-Path $repo "website\index.html") "${ecsHost}:${ecsRoot}/index.html"
if ($LASTEXITCODE -ne 0) { Write-Host "FAIL: scp version.json/index"; exit 1 }
Write-Host "[3] version.json + index.html uploaded (other pages uploaded separately if footers changed)"

# [4] live verification
$liveJson = Invoke-WebRequest -Uri "https://dingdang.asia/microai/version.json" -UseBasicParsing
if ($liveJson.Content -notmatch "5\.8\.13") { Write-Host "FAIL: live version.json not 5.8.13"; exit 1 }
$liveZip = Invoke-WebRequest -Uri "https://dingdang.asia/microai/downloads/$ZipName" -Method Head -UseBasicParsing
Write-Host ("[4] live version.json=5.8.13 OK; zip HEAD status=" + $liveZip.StatusCode + " len=" + $liveZip.Headers."Content-Length")

# [5] fixed entry (boss double-click installer location; keep original CN filename - locate dynamically)
$fixDir = "D:\WechatAIBot-Rust"
$fixDest = (Get-ChildItem $fixDir -Filter "*.exe" | Select-Object -First 1).FullName
if (-not $fixDest) { Write-Host "FAIL: no exe found in $fixDir"; exit 1 }
Copy-Item $insLocal.FullName $fixDest -Force
$fixSha = (Get-FileHash $fixDest -Algorithm SHA256).Hash
if ($fixSha -ne $InsSha) { Write-Host "FAIL: fixed entry sha mismatch"; exit 1 }
Write-Host "[5] fixed entry updated ($fixDest) + sha MATCH"

# [6] search-engine ping (index only; sitemap URLs unchanged)
$node = "D:\nodejs\node.exe"
Write-Host "DONE: 5.8.13 live. Reminder: Baidu push + IndexNow + SEO log entry."
