$d = 'C:\Users\Administrator\AppData\Local\微客AI助手'
$data = Join-Path $d 'data'
$exe = Join-Path $d 'wechat-ai-bot.exe'
Write-Host ("装机位 exe: ver=" + (Get-Item $exe).VersionInfo.FileVersion + "  sha=" + (Get-FileHash $exe -Algorithm SHA256).Hash.ToLower().Substring(0,10) + "  mtime=" + (Get-Item $exe).LastWriteTime.ToString('MM-dd HH:mm'))
Write-Host "期望 ver=5.7.6"
Write-Host ("注册表 DisplayVersion = " + ((Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' -EA SilentlyContinue | Where-Object { $_.DisplayName -like '*微客*' }).DisplayVersion))

Write-Host "--- 用户数据存活 ---"
foreach ($f in @('whitelist.json','rules.json','kb_auto.json','history.db')) {
  $p = Join-Path $data $f
  if (Test-Path $p) { Write-Host ("{0,-16} OK {1} B" -f $f, (Get-Item $p).Length) } else { Write-Host ("{0,-16} 丢失!" -f $f) }
}
$wl = Get-Content (Join-Path $data 'whitelist.json') -Raw -Encoding UTF8 | ConvertFrom-Json
Write-Host ("白名单人数 = " + $wl.auto_reply.Count)
$ms = Get-ChildItem (Join-Path $data 'media') -Recurse -File -EA SilentlyContinue | Measure-Object
$ss = Get-ChildItem (Join-Path $data 'media_send') -Recurse -File -EA SilentlyContinue | Measure-Object
Write-Host ("学习库文件 = " + $ms.Count + " ; 发送库文件 = " + $ss.Count)

Write-Host "--- 资源/状态 ---"
Write-Host ("emoji_whitelist = " + $(if (Test-Path (Join-Path $data 'emoji_whitelist.json')) {'OK'} else {'缺'}))
Write-Host ("models onnx = " + (Get-ChildItem (Join-Path $data 'models') -Filter *.onnx -EA SilentlyContinue | Measure-Object).Count)
Write-Host ("Run 键 WeikeAI-Bot = " + (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'WeikeAI-Bot' -EA SilentlyContinue).'WeikeAI-Bot')
Write-Host ("pending_update = " + $(if (Test-Path (Join-Path $data 'pending_update.json')) {'存在!'} else {'无(OK)'}))
$bot = Get-CimInstance Win32_Process -Filter "Name='wechat-ai-bot.exe'"
Write-Host ("bot 进程 = " + $(if ($bot) {'在跑 pid ' + $bot.ProcessId} else {'未启动(静默装正常)'}))
