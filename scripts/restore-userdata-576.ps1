# 修复 5.7.6 安装覆盖用户配置: 从旧装位(老板 5.7.3 实盘)恢复 config.json + persona.json
#   config.json: 保留老板全部字段(auth_jwt/license_key/phone/reply_pace/close_behavior/window_geom...),
#                仅把陈旧的 ai.endpoint(license-server) 改成当前正确值 https://dingdang.asia/ai-proxy
#   persona.json: 直接恢复老板 8 预设 + active=course_consultant
$ErrorActionPreference = "Stop"
$old = 'C:\Users\Administrator\AppData\Local\WechatAIBot-Rust\data'
$cur = 'C:\Users\Administrator\AppData\Local\微客AI助手\data'
$U8 = New-Object System.Text.UTF8Encoding($false)   # 无 BOM

# 备份被安装覆盖的当前版本
$bk = Join-Path $cur ('backup\post-install-overwritten-' + (Get-Date -Format yyyyMMdd-HHmmss))
New-Item -ItemType Directory -Force -Path $bk | Out-Null
foreach ($f in @('config.json','persona.json')) { $p = Join-Path $cur $f; if (Test-Path $p) { Copy-Item $p (Join-Path $bk $f) -Force } }
Write-Host "被覆盖版本已备份 -> $bk"

# config.json: 文本级替换 endpoint, 保所有字段
$oldCfg = [System.IO.File]::ReadAllText((Join-Path $old 'config.json'), [System.Text.Encoding]::UTF8)
if ($oldCfg -notmatch '"endpoint"') { throw "旧 config.json 无 endpoint 字段, 中止" }
$fixed = [System.Text.RegularExpressions.Regex]::Replace(
  $oldCfg,
  '"endpoint"\s*:\s*"[^"]*"',
  '"endpoint": "https://dingdang.asia/ai-proxy"')
[System.IO.File]::WriteAllText((Join-Path $cur 'config.json'), $fixed, $U8)
Write-Host "[config.json] 已恢复老板配置, endpoint -> ai-proxy"

# persona.json: 直接恢复老板版
[System.IO.File]::WriteAllBytes((Join-Path $cur 'persona.json'), [System.IO.File]::ReadAllBytes((Join-Path $old 'persona.json')))
Write-Host "[persona.json] 已恢复老板版"

# 验收
$c = [System.IO.File]::ReadAllText((Join-Path $cur 'config.json'), [System.Text.Encoding]::UTF8) | ConvertFrom-Json
Write-Host ("验收 config: ai.endpoint=" + $c.ai.endpoint)
Write-Host ("  含 auth_jwt=" + [bool]$c.ai.auth_jwt + " license_key=" + [bool]$c.ai.license_key + " phone=" + $c.ai.phone + " reply_pace=" + $c.reply_pace)
$p = [System.IO.File]::ReadAllText((Join-Path $cur 'persona.json'), [System.Text.Encoding]::UTF8) | ConvertFrom-Json
Write-Host ("验收 persona: presets=" + $p.presets.Count + " active=" + $p.active)
