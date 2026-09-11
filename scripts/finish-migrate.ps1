# 收尾: ①验收迁移结果 ②修正 rules.json (UTF-8 无 BOM, 强制严格白名单开+迁移标记, 保留老板 keyword)
$ErrorActionPreference = "Stop"
$SRC = "C:\Users\Administrator\AppData\Local\WechatAIBot-Rust\data"
$DST = "C:\Users\Administrator\AppData\Local\微客AI助手\data"
$U8  = New-Object System.Text.UTF8Encoding($false)   # 无 BOM (Rust serde_json 不吃 BOM)

Write-Host "=== 迁移后新目录验收 ==="
foreach ($f in @('whitelist.json','kb_auto.json','kb_general.json','kb_unified.json','kb_suggestions.json','history.db','rules.json')) {
  $p = Join-Path $DST $f
  if (Test-Path $p) { '{0,-20} {1,9} B' -f $f, (Get-Item $p).Length } else { '{0,-20} 缺失' -f $f }
}
foreach ($d in @('media','media_send')) {
  $p = Join-Path $DST $d
  '{0,-20} {1} 文件' -f $d, (Get-ChildItem $p -Recurse -File -EA SilentlyContinue | Measure-Object).Count
}

# 修正 rules.json: 读旧(UTF8) → 强制 strict=true + whitelist_migrated=true → 写新(UTF8 无BOM)
$srcRules = Join-Path $SRC 'rules.json'
if (Test-Path $srcRules) {
  $txt = [System.IO.File]::ReadAllText($srcRules, [System.Text.Encoding]::UTF8)
  $r = $txt | ConvertFrom-Json
  $r.strict_whitelist = $true
  if ($null -eq $r.PSObject.Properties['whitelist_migrated']) {
    $r | Add-Member -NotePropertyName whitelist_migrated -NotePropertyValue $true -Force
  } else { $r.whitelist_migrated = $true }
  # 去掉已废弃的 discount 键 (A43 删模块; serde 会忽略, 顺手清)
  if ($r.PSObject.Properties['discount']) { $r.PSObject.Properties.Remove('discount') }
  $json = $r | ConvertTo-Json -Depth 8
  [System.IO.File]::WriteAllText((Join-Path $DST 'rules.json'), $json, $U8)
  Write-Host "`n[rules.json] 已修正: strict_whitelist=true, whitelist_migrated=true, keyword 保留, discount 清理"
}

Write-Host "`n=== 新 rules.json ==="
[System.IO.File]::ReadAllText((Join-Path $DST 'rules.json'), [System.Text.Encoding]::UTF8)
Write-Host "`n=== 新 whitelist.json ==="
[System.IO.File]::ReadAllText((Join-Path $DST 'whitelist.json'), [System.Text.Encoding]::UTF8)
