# =============================================================
# WeikeAI v5.8.17 ECS deploy chain
# Boss approved 2026-09-14 ("月额度按购买时间按月更新" + "pids empty 文案改人话") -> prod ECS upload authorized.
# Fuse kept: requires WEIKEAI_PUSH_APPROVED=1 + local sha must equal build-chain truth.
# Iron order: zip FIRST + remote sha verified, version.json AFTER.
# ASCII-only on purpose (PS5 reads no-BOM UTF-8 .ps1 as GBK; Chinese literals corrupt).
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\deploy-v5817-staged.ps1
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

# ---- FILLED FROM BUILD CHAIN night-v5817-chain (2026-09-14, ALL PASS, tests green) ----
# NOTE: the three artifact facts below are filled by scripts/fill-deploy-5817.cjs from the real files (sha never hand-typed).
# Scope: monthly pool cycle anchored to the license purchase day (server) + clearer start-failure wording.
$ZipStamped = "release_artifacts\WeikeAI-v5.8.17-setup-20260914-1935.zip"
$ZipName    = "WeikeAI-v5.8.17-setup.zip"
$ZipSha     = "0759EEEBD246A87B55A7600FCAD0A2E7A038BA6884E167E5B9A8555EC2C0C545"
$InsSha     = "5F6D04B5723E0A4E545CC9580D3526BD053F1D4B77CC9B79D06FE1A5B3B4BAD1"
# ---------------------------------------------------------------------------------------------

$zipLocal = (Get-Item (Join-Path $repo $ZipStamped) -ErrorAction SilentlyContinue).FullName
if (-not $zipLocal) { Write-Host "FAIL: candidate zip missing ($ZipStamped)"; exit 1 }
$ins = Get-ChildItem (Join-Path $repo "src-tauri\target\release\bundle\nsis") -Filter "*5.8.17_x64-setup.exe" |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $ins) { Write-Host "FAIL: 5.8.17 installer not found"; exit 1 }

# [0] pre-flight: local artifacts + sha (code compare)
$zipShaActual = (Get-FileHash $zipLocal -Algorithm SHA256).Hash
if ($zipShaActual -ne $ZipSha) { Write-Host "FAIL: zip sha mismatch local=$zipShaActual expected=$ZipSha"; exit 1 }
$insShaActual = (Get-FileHash $ins.FullName -Algorithm SHA256).Hash
if ($insShaActual -ne $InsSha) { Write-Host "FAIL: installer sha mismatch local=$insShaActual expected=$InsSha"; exit 1 }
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

# [3] upload version.json + every website html page carrying 5.8.17 (preserve relative path)
$webRoot = Join-Path $repo "website"
$pages = @(Get-ChildItem $webRoot -Recurse -Filter *.html | Where-Object {
    (Get-Content $_.FullName -Raw) -match '5\.8\.17'
})
Write-Host ("[3] pages to sync: " + $pages.Count)
scp -i $key (Join-Path $webRoot "version.json") "${ecsHost}:${ecsRoot}/version.json"
if ($LASTEXITCODE -ne 0) { Write-Host "FAIL: scp version.json"; exit 1 }
Write-Host "[3] version.json uploaded"
$fail = 0
foreach ($p in $pages) {
    $rel = $p.FullName.Substring($webRoot.Length + 1).Replace('\', '/')
    $remote = "$ecsRoot/$rel"
    $remoteDir = $remote.Substring(0, $remote.LastIndexOf('/'))
    ssh -i $key $ecsHost "mkdir -p $remoteDir" | Out-Null
    scp -i $key $p.FullName "${ecsHost}:$remote" | Out-Null
    if ($LASTEXITCODE -ne 0) { Write-Host ("  FAIL " + $rel); $fail++; continue }
    $rs = ssh -i $key $ecsHost "sha256sum $remote | cut -d' ' -f1"
    $ls = (Get-FileHash $p.FullName -Algorithm SHA256).Hash
    if ("$rs".Trim().ToUpper() -eq $ls) { Write-Host ("  OK   " + $rel) } else { Write-Host ("  MISMATCH " + $rel); $fail++ }
}
if ($fail -gt 0) { Write-Host "FAIL: $fail page(s) not synced"; exit 1 }
Write-Host "[3] all pages synced + per-page sha MATCH"

# [4] live verification
$liveJson = (Invoke-WebRequest -Uri "https://dingdang.asia/microai/version.json" -UseBasicParsing).Content
if ($liveJson -notmatch "5\.8\.17") { Write-Host "FAIL: live version.json not 5.8.17"; exit 1 }
$parsed = $liveJson | ConvertFrom-Json
if ($parsed.sha256.ToLower() -ne $ZipSha.ToLower()) { Write-Host "FAIL: live json sha != build sha"; exit 1 }
$liveZip = Invoke-WebRequest -Uri "https://dingdang.asia/microai/downloads/$ZipName" -Method Head -UseBasicParsing
$localLen = (Get-Item $zipLocal).Length
if ([int64]$liveZip.Headers."Content-Length" -ne $localLen) { Write-Host ("FAIL: live zip length " + $liveZip.Headers."Content-Length" + " != local " + $localLen); exit 1 }
$liveFaq = (Invoke-WebRequest -Uri "https://dingdang.asia/microai/faq/" -UseBasicParsing).Content
$faqOk = $liveFaq -match "5\.8\.17"
Write-Host ("[4] live version.json=5.8.17 sha MATCH; zip HEAD=" + $liveZip.StatusCode + " len=" + $liveZip.Headers."Content-Length" + " (== local); faq page 5.8.17=" + $faqOk)
if (-not $faqOk) { Write-Host "FAIL: faq page not synced"; exit 1 }

# [5] fixed entry (boss double-click installer; keep original CN filename, locate dynamically)
$fixDir = "D:\WechatAIBot-Rust"
$fixExe = Get-ChildItem $fixDir -Filter "*.exe" | Select-Object -First 1
if (-not $fixExe) { Write-Host "FAIL: no exe found in $fixDir"; exit 1 }
Copy-Item $ins.FullName $fixExe.FullName -Force
$fixSha = (Get-FileHash $fixExe.FullName -Algorithm SHA256).Hash
if ($fixSha -ne $InsSha) { Write-Host "FAIL: fixed entry sha mismatch"; exit 1 }
Write-Host ("[5] fixed entry updated (" + $fixExe.FullName + ") + sha MATCH")

Write-Host "DONE: 5.8.17 live."
