$cur = 'C:\Users\Administrator\AppData\Local\微客AI助手\data'
$old = 'C:\Users\Administrator\AppData\Local\WechatAIBot-Rust\data'
$pkg = 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\data'

Write-Host "=== 大小对比: 旧(老板5.7.3) / 现在(5.7.6) / 包内默认 ==="
foreach ($f in @('config.json','persona.json','whitelist.json','kb_seed.json')) {
  $a = Join-Path $old $f; $b = Join-Path $cur $f; $c = Join-Path $pkg $f
  $sa = if (Test-Path $a) { (Get-Item $a).Length } else { '-' }
  $sb = if (Test-Path $b) { (Get-Item $b).Length } else { '-' }
  $sc = if (Test-Path $c) { (Get-Item $c).Length } else { '-' }
  Write-Host ("{0,-14} 旧={1,-8} 现={2,-8} 包默认={3,-8}" -f $f, $sa, $sb, $sc)
}

Write-Host "`n=== 现在(5.7.6) config.json 内容 ==="
Get-Content (Join-Path $cur 'config.json') -Raw -Encoding UTF8

Write-Host "`n=== 旧 config.json 内容(前 1200 字) ==="
$oc = Get-Content (Join-Path $old 'config.json') -Raw -Encoding UTF8
if ($oc.Length -gt 1200) { $oc.Substring(0,1200) } else { $oc }
