# 5.7.5 用户数据迁移: 旧装位(WechatAIBot-Rust) → 真装位(微客AI助手)
# 背景: tauri NSIS 真装位=%LOCALAPPDATA%\微客AI助手; 老板的历史数据(白名单/KB/素材/history)
#       都在旧手工部署位=%LOCALAPPDATA%\WechatAIBot-Rust。不迁则 5.7.5 白名单空+KB空+素材空。
# 安全: 先备份(旧源 + 新目标将被覆盖的文件)到 目标\backup\pre-migrate-<stamp>\; bot 运行中则中止。
$ErrorActionPreference = "Stop"
$SRC = "C:\Users\Administrator\AppData\Local\WechatAIBot-Rust\data"
$DST = "C:\Users\Administrator\AppData\Local\微客AI助手\data"
$stamp = Get-Date -Format "yyyyMMdd-HHmmss"

# 0) bot 必须未运行 (否则 kb_*.json / history.db 被锁)
$bot = Get-CimInstance Win32_Process -Filter "Name='wechat-ai-bot.exe'"
if ($bot) { Write-Host ("ABORT: bot 在跑 pid=" + $bot.ProcessId) -ForegroundColor Red; exit 1 }
if (-not (Test-Path $SRC)) { Write-Host "ABORT: 旧目录不存在 $SRC"; exit 1 }
if (-not (Test-Path $DST)) { Write-Host "ABORT: 新目录不存在 $DST"; exit 1 }

# 1) 备份
$bk = Join-Path $DST "backup\pre-migrate-$stamp"
New-Item -ItemType Directory -Force -Path (Join-Path $bk "from-old") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $bk "from-new-overwritten") | Out-Null
Write-Host "备份目录: $bk"

# 用户内容清单 (白名单/KB/历史/素材); 不含 config/persona/kb_seed/models/packs/templates 等资源或版本敏感文件
$files = @('whitelist.json','kb_auto.json','kb_general.json','kb_pending.json','kb_unified.json','kb_suggestions.json','history.db')
$dirs  = @('media','media_send')

# 备份旧源 + 新目标现有
foreach ($f in $files) {
  $s = Join-Path $SRC $f; $d = Join-Path $DST $f
  if (Test-Path $s) { Copy-Item $s (Join-Path $bk "from-old\$f") -Force }
  if (Test-Path $d) { Copy-Item $d (Join-Path $bk "from-new-overwritten\$f") -Force }
}
foreach ($dir in $dirs) {
  $s = Join-Path $SRC $dir; $d = Join-Path $DST $dir
  if (Test-Path $s) { Copy-Item $s (Join-Path $bk "from-old\$dir") -Recurse -Force }
  if (Test-Path $d) { Copy-Item $d (Join-Path $bk "from-new-overwritten\$dir") -Recurse -Force }
}
Write-Host "[1/3] 备份完成"

# 2) 迁移普通文件 (整份覆盖)
$migrated = @()
foreach ($f in $files) {
  $s = Join-Path $SRC $f
  if (Test-Path $s) { Copy-Item $s (Join-Path $DST $f) -Force; $migrated += $f }
}
# 素材目录: 递归合并 (旧→新, 同名覆盖)
foreach ($dir in $dirs) {
  $s = Join-Path $SRC $dir
  if (Test-Path $s) {
    Copy-Item (Join-Path $s '*') (Join-Path $DST $dir) -Recurse -Force
    $migrated += "$dir\ (递归合并)"
  }
}
Write-Host "[2/3] 文件迁移完成: $($migrated -join ', ')"

# 3) rules.json 特判: 保留老板 keyword/时段, 但强制 严格白名单=开 + 迁移标记 (安全默认, 防升级乱回复)
$srcRules = Join-Path $SRC 'rules.json'
if (Test-Path $srcRules) {
  $r = Get-Content $srcRules -Raw | ConvertFrom-Json
  $r.strict_whitelist = $true
  # whitelist_migrated 若字段不存在则加上
  if ($null -eq $r.PSObject.Properties['whitelist_migrated']) {
    $r | Add-Member -NotePropertyName whitelist_migrated -NotePropertyValue $true -Force
  } else { $r.whitelist_migrated = $true }
  ($r | ConvertTo-Json -Depth 8) | Set-Content (Join-Path $DST 'rules.json') -Encoding UTF8
  Write-Host "[3/3] rules.json 已迁 (keyword 保留, strict_whitelist 强制 true + whitelist_migrated=true)"
}

# 4) 验收
Write-Host "`n=== 迁移后验收 (新目录) ==="
foreach ($f in @('whitelist.json','kb_auto.json','kb_general.json','history.db','rules.json')) {
  $d = Join-Path $DST $f
  if (Test-Path $d) { '{0,-20} {1,9} B' -f $f, (Get-Item $d).Length } else { '{0,-20} 缺失!' -f $f }
}
foreach ($dir in $dirs) {
  $d = Join-Path $DST $dir
  $cnt = (Get-ChildItem $d -Recurse -File -EA SilentlyContinue | Measure-Object).Count
  '{0,-20} {1} 个文件' -f $dir, $cnt
}
Write-Host "白名单内容:"; Get-Content (Join-Path $DST 'whitelist.json') -Raw -Encoding UTF8
Write-Host "=== 迁移完成 (备份保留在 $bk) ==="
