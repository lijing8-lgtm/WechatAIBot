# =============================================================
# WeikeAI v5.8.25 ECS deploy chain  (TEMPLATE - do not run directly)
#   Real shas are injected by scripts/gen-deploy-5825.cjs from the actual files.
# Fuse: requires WEIKEAI_PUSH_APPROVED=1
# Iron order: zip FIRST + remote sha verified -> version.json -> pages -> fixed entry.
# Scope: internal hardening (P5 quota display overlay pinned + P6 download progress frame).
# ASCII-only (PS5 reads no-BOM UTF-8 .ps1 as GBK; Chinese literals corrupt).
# =============================================================
$ErrorActionPreference = "Stop"
if ($env:WEIKEAI_PUSH_APPROVED -ne "1") {
    Write-Host "BLOCKED: set WEIKEAI_PUSH_APPROVED=1 (boss approval) before touching prod ECS."
    exit 1
}

$repo = Split-Path -Parent $PSScriptRoot
$ecsHost = "root@dingdang.asia"
$ecsRoot = "/var/www/dingdang.asia/microai"

$ZipStamped = "release_artifacts/WeikeAI-v5.8.25-setup-20260916-1408.zip"
$ZipName    = "WeikeAI-v5.8.25-setup.zip"
$ZipSha     = "EA94C6998F38F61FEB983AD697AEAA9A5250AFBCA66BDC83FC5556D65383A215"
$InsSha     = "42A1A673436A700EB462C9B61467B3731C73C8E8C7E942E37F0AC6EA4E80941D"

$zipLocal = (Get-Item (Join-Path $repo $ZipStamped) -ErrorAction SilentlyContinue).FullName
if (-not $zipLocal) { Write-Host "FAIL: candidate zip missing ($ZipStamped)"; exit 1 }
$ins = Get-ChildItem (Join-Path $repo "src-tauri\target\release\bundle\nsis") -Filter "*5.8.25_x64-setup.exe" -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $ins) { Write-Host "FAIL: 5.8.25 installer not found"; exit 1 }

# [0] pre-flight: local artifacts + sha (code compare, never eyeball)
$zipShaActual = (Get-FileHash $zipLocal -Algorithm SHA256).Hash
if ($zipShaActual -ne $ZipSha) { Write-Host "FAIL: zip sha mismatch local=$zipShaActual expected=$ZipSha"; exit 1 }
$insShaActual = (Get-FileHash $ins.FullName -Algorithm SHA256).Hash
if ($insShaActual -ne $InsSha) { Write-Host "FAIL: installer sha mismatch local=$insShaActual expected=$InsSha"; exit 1 }
Write-Host "[0] local artifacts + sha OK"

# [1] upload zip FIRST
scp -o BatchMode=yes "$zipLocal" "${ecsHost}:${ecsRoot}/downloads/$ZipName"
if ($LASTEXITCODE -ne 0) { Write-Host "FAIL: scp zip"; exit 1 }
Write-Host "[1] zip uploaded"

# [2] remote sha verify (byte-identical) BEFORE touching version.json
$remoteSha = ssh -o BatchMode=yes $ecsHost "sha256sum ${ecsRoot}/downloads/$ZipName | cut -d' ' -f1"
if ("$remoteSha".Trim().ToUpper() -ne $ZipSha.ToUpper()) {
    Write-Host "FAIL: remote zip sha mismatch remote=$remoteSha"; exit 1
}
Write-Host "[2] remote zip sha MATCH (zip live before json - iron rule satisfied)"

# [3] version.json + every page carrying the version string (preserve relative path)
$webRoot = Join-Path $repo "website"
$pages = @(Get-ChildItem $webRoot -Recurse -Filter *.html | Where-Object {
    (Get-Content $_.FullName -Raw) -match '5\.8\.25'
})
Write-Host ("[3] pages to sync: " + $pages.Count)
scp -o BatchMode=yes (Join-Path $webRoot "version.json") "${ecsHost}:${ecsRoot}/version.json"
if ($LASTEXITCODE -ne 0) { Write-Host "FAIL: scp version.json"; exit 1 }
Write-Host "[3] version.json uploaded"
$fail = 0
foreach ($p in $pages) {
    $rel = $p.FullName.Substring($webRoot.Length + 1).Replace('\', '/')
    $remote = "$ecsRoot/$rel"
    $remoteDir = $remote.Substring(0, $remote.LastIndexOf('/'))
    ssh -o BatchMode=yes $ecsHost "mkdir -p $remoteDir" | Out-Null
    scp -o BatchMode=yes $p.FullName "${ecsHost}:$remote" | Out-Null
    if ($LASTEXITCODE -ne 0) { Write-Host ("  FAIL " + $rel); $fail++; continue }
    $rs = ssh -o BatchMode=yes $ecsHost "sha256sum $remote | cut -d' ' -f1"
    $ls = (Get-FileHash $p.FullName -Algorithm SHA256).Hash
    if ("$rs".Trim().ToUpper() -eq $ls) { Write-Host ("  OK   " + $rel) } else { Write-Host ("  MISMATCH " + $rel); $fail++ }
}
if ($fail -gt 0) { Write-Host "FAIL: $fail page(s) not synced"; exit 1 }
Write-Host "[3] all pages synced + per-page sha MATCH"

# [4] live verification
$liveJson = (Invoke-WebRequest -Uri "https://dingdang.asia/microai/version.json" -UseBasicParsing).Content
if ($liveJson -notmatch "5\.8\.25") { Write-Host "FAIL: live version.json not 5.8.25"; exit 1 }
$parsed = $liveJson | ConvertFrom-Json
if ($parsed.sha256.ToLower() -ne $ZipSha.ToLower()) { Write-Host "FAIL: live json sha != build sha"; exit 1 }
$liveZip = Invoke-WebRequest -Uri "https://dingdang.asia/microai/downloads/$ZipName" -Method Head -UseBasicParsing
$localLen = (Get-Item $zipLocal).Length
if ([int64]$liveZip.Headers."Content-Length" -ne $localLen) { Write-Host ("FAIL: live zip length " + $liveZip.Headers."Content-Length" + " != local " + $localLen); exit 1 }
$liveFaq = (Invoke-WebRequest -Uri "https://dingdang.asia/microai/faq/" -UseBasicParsing).Content
$faqOk = $liveFaq -match "5\.8\.25"
Write-Host ("[4] live version.json=5.8.25 sha MATCH; zip HEAD=" + $liveZip.StatusCode + " len=" + $liveZip.Headers."Content-Length" + " (== local); faq page 5.8.25=" + $faqOk)
if (-not $faqOk) { Write-Host "FAIL: faq page not synced"; exit 1 }

# [5] fixed entry (boss double-click installer; keep original CN filename, locate dynamically)
$fixDir = "D:\WechatAIBot-Rust"
$fixExe = Get-ChildItem $fixDir -Filter "*.exe" | Select-Object -First 1
if (-not $fixExe) { Write-Host "FAIL: no exe found in $fixDir"; exit 1 }
Copy-Item $ins.FullName $fixExe.FullName -Force
$fixSha = (Get-FileHash $fixExe.FullName -Algorithm SHA256).Hash
if ($fixSha -ne $InsSha) { Write-Host "FAIL: fixed entry sha mismatch"; exit 1 }
Write-Host ("[5] fixed entry updated (" + $fixExe.FullName + ") + sha MATCH")

Write-Host "DONE: 5.8.25 live."
