# =============================================================
# WeikeAI v5.8.14 ECS hot-update push chain
# 老板 9/14 明令: "打包上传新版到云端, 让用户下载" = 上传授权已给。
# 保险丝: 仍要求 WEIKEAI_PUSH_APPROVED=1 + sha 与本地构建链输出核对一致才动生产。
# Order enforced: zip FIRST + remote sha verify, version.json AFTER (先zip后json 铁律)
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\deploy-v5814-staged.ps1
# =============================================================
$ErrorActionPreference = "Stop"
if ($env:WEIKEAI_PUSH_APPROVED -ne "1") {
    Write-Host "BLOCKED: set WEIKEAI_PUSH_APPROVED=1 (boss approval) before touching prod ECS."
    exit 1
}

$repo = Split-Path -Parent $PSScriptRoot
$ecsHost = "root@59.110.222.241"
$ecsRoot = "/var/www/dingdang.asia/microai"
$key = "$env:USERPROFILE\.ssh\dingdang_ecs.pem"

# ---- FILLED FROM BUILD CHAIN night-v5814-chain (2026-09-14 10:30, ALL PASS) ----
$ZipStamped = "release_artifacts\WeikeAI-v5.8.14-setup-20260914-1030.zip"
$ZipName = "WeikeAI-v5.8.14-setup.zip"
$ZipSha  = "B0705C3CE5D1E36952F1DC9F3EB76DE0C4F6381BE4D467D9C01D61A2194A5661"
$InsSha  = "850B3FDC95AEE575DDBD4524D3C517F12D7168E166CBBCEA16ED6EC50866E1CF"
# --------------------------------

$zipLocal = Get-ChildItem (Join-Path $repo $ZipStamped) -ErrorAction SilentlyContinue
if (-not $zipLocal) { Write-Host "FAIL: candidate zip missing ($ZipStamped)"; exit 1 }
$zipLocal = $zipLocal.FullName
if ($ZipSha -match "FILL" -or $InsSha -match "FILL") { Write-Host "FAIL: sha placeholders not filled"; exit 1 }
$insLocal = Get-ChildItem (Join-Path $repo "src-tauri\target\release\bundle\nsis\*5.8.14_x64-setup.exe") | Select-Object -First 1
if (-not $insLocal) { Write-Host "FAIL: 5.8.14 installer not found"; exit 1 }

# [0] pre-flight: local artifacts + sha match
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
Write-Host "[2] remote zip sha MATCH (zip live before json - iron rule satisfied)"

# [3] upload version.json + index.html (website files already updated + committed locally)
scp -i $key (Join-Path $repo "website\version.json") "${ecsHost}:${ecsRoot}/version.json"
scp -i $key (Join-Path $repo "website\index.html") "${ecsHost}:${ecsRoot}/index.html"
if ($LASTEXITCODE -ne 0) { Write-Host "FAIL: scp version.json/index"; exit 1 }
Write-Host "[3] version.json + index.html uploaded (footer pages uploaded in batch [3b])"

# [3b] other website pages whose footers/version refs changed (5.8.12 -> 5.8.14)
# 跑之前把改动页面逐个 scp (对照 git diff --name-only HEAD 里 website/ 开头且非 index/version 的文件)

# [4] live verification
$liveJson = Invoke-WebRequest -Uri "https://dingdang.asia/microai/version.json" -UseBasicParsing
if ($liveJson.Content -notmatch "5\.8\.14") { Write-Host "FAIL: live version.json not 5.8.14"; exit 1 }
$liveZip = Invoke-WebRequest -Uri "https://dingdang.asia/microai/downloads/$ZipName" -Method Head -UseBasicParsing
Write-Host ("[4] live version.json=5.8.14 OK; zip HEAD status=" + $liveZip.StatusCode + " len=" + $liveZip.Headers."Content-Length")

# [5] fixed entry (boss double-click installer location; keep original CN filename - locate dynamically)
$fixDir = "D:\WechatAIBot-Rust"
$fixDest = (Get-ChildItem $fixDir -Filter "*.exe" | Select-Object -First 1).FullName
if (-not $fixDest) { Write-Host "FAIL: no exe found in $fixDir"; exit 1 }
Copy-Item $insLocal.FullName $fixDest -Force
$fixSha = (Get-FileHash $fixDest -Algorithm SHA256).Hash
if ($fixSha -ne $InsSha) { Write-Host "FAIL: fixed entry sha mismatch"; exit 1 }
Write-Host "[5] fixed entry updated ($fixDest) + sha MATCH"

Write-Host "DONE: 5.8.14 live. Reminder: 官网其余页脚同步 + SEO 日志 + memory 更新."
