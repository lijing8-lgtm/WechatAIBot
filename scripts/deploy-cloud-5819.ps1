# =============================================================
# WeikeAI 云端 P4 上线: /api/embed license gate 对齐 (server.js)
#   老板 2026-09-15 "打包-部署" 授权。
#   改动: embed 闸改用主链同款 shouldHardBlock 判据 (只拦确定未激活) + 402 语义。
# Fuse: 需要 WEIKEAI_PUSH_APPROVED=1
# 纪律: 先备份 -> 上传 -> 远端 node --check -> 比对 md5(代码比对, 不许肉眼) -> 重启 -> 验活
#   quota.js / license_gate.js 本批无改动, 一并上传做一致性核对 (md5 必须与本地一致)。
#   远端预检 (9/15 09:4x): server.js remote=84fc467f(=pre-P4 基线) quota/license_gate 与本地一致。
# ASCII-only (PS5 把无 BOM 的 UTF-8 .ps1 当 GBK 读, 中文字面量会坏)。
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\deploy-cloud-5819.ps1
# =============================================================
$ErrorActionPreference = "Stop"
if ($env:WEIKEAI_PUSH_APPROVED -ne "1") {
    Write-Host "BLOCKED: set WEIKEAI_PUSH_APPROVED=1 (boss approval) before touching prod ECS."
    exit 1
}

$repo = Split-Path -Parent $PSScriptRoot
$host_ = "root@dingdang.asia"
$remoteDir = "/opt/wechatbot-ai/src"
$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$files = @("quota.js", "server.js", "license_gate.js")

# [0] local pre-flight: node --check on each file before we dare upload
$node = "D:\nodejs\node.exe"
foreach ($f in $files) {
    $p = Join-Path $repo "server\wechatbot-ai\src\$f"
    if (-not (Test-Path $p)) { Write-Host "FAIL: local file missing $f"; exit 1 }
    & $node --check $p
    if ($LASTEXITCODE -ne 0) { Write-Host "FAIL: node --check $f"; exit 1 }
}
Write-Host "[0] local syntax OK for all 3 files"

# [1] backup remote copies (rollback path)
$bk = "$remoteDir/.bak-v5819embed-pre-$stamp"
ssh -o BatchMode=yes $host_ "mkdir -p $bk && cp -a $remoteDir/quota.js $remoteDir/server.js $remoteDir/license_gate.js $bk/ && ls -1 $bk"
if ($LASTEXITCODE -ne 0) { Write-Host "FAIL: remote backup"; exit 1 }
Write-Host "[1] remote backup at $bk"

# [2] upload
foreach ($f in $files) {
    scp -o BatchMode=yes (Join-Path $repo "server\wechatbot-ai\src\$f") "${host_}:$remoteDir/$f"
    if ($LASTEXITCODE -ne 0) { Write-Host "FAIL: scp $f"; exit 1 }
}
Write-Host "[2] uploaded: $($files -join ', ')"

# [3] remote syntax + byte compare (code, never eyeball)
$bad = 0
foreach ($f in $files) {
    $remotePath = "$remoteDir/$f"
    $chk = ssh -o BatchMode=yes $host_ "node --check $remotePath && echo SYNTAX_OK"
    if ("$chk" -notmatch "SYNTAX_OK") { Write-Host "  FAIL syntax: $f"; $bad++; continue }
    $r = (ssh -o BatchMode=yes $host_ "md5sum $remotePath | cut -d' ' -f1").Trim()
    $l = (Get-FileHash (Join-Path $repo "server\wechatbot-ai\src\$f") -Algorithm MD5).Hash.ToLower()
    if ($r -ne $l) { Write-Host "  MISMATCH $f remote=$r local=$l"; $bad++ } else { Write-Host "  OK   $f md5=$l" }
}
if ($bad -gt 0) {
    Write-Host "FAIL: $bad file(s) bad -> ROLLING BACK"
    ssh -o BatchMode=yes $host_ "cp -a $bk/quota.js $bk/server.js $bk/license_gate.js $remoteDir/ && systemctl restart wechatbot-ai && echo ROLLED_BACK"
    exit 1
}
Write-Host "[3] remote syntax + md5 all MATCH"

# [4] restart + health
ssh -o BatchMode=yes $host_ "systemctl restart wechatbot-ai && sleep 4 && systemctl is-active wechatbot-ai" | Write-Host
$h = (Invoke-WebRequest -Uri "https://dingdang.asia/ai-proxy/health" -UseBasicParsing).Content
Write-Host ("[4] live health: " + $h)
if ($h -notmatch '"status":"ok"') { Write-Host "FAIL: health not ok"; exit 1 }
if ($h -notmatch '"quota_state":"ok"') { Write-Host "FAIL: quota_state not ok"; exit 1 }

# [5] prove P4 is really live: embed gate marker (shouldHardBlock in server.js, pre-P4 count=0)
$marker = ssh -o BatchMode=yes $host_ "grep -c 'shouldHardBlock' $remoteDir/server.js; test -f $remoteDir/license_gate.js && echo GATE_FILE_PRESENT"
Write-Host ("[5] markers: " + ($marker -join ' | '))
if ("$marker" -notmatch "^1") { Write-Host "FAIL: shouldHardBlock count != 1 (embed gate not live?)"; exit 1 }
if ("$marker" -notmatch "GATE_FILE_PRESENT") { Write-Host "FAIL: license_gate.js absent on remote"; exit 1 }

Write-Host "DONE: cloud P4 embed gate live (backup: $bk)"
