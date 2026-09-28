# 微客AI助手 5.9.13 静默装机 (老板生产位)
# 铁律 (HANDOFF §6 坑②): 不能 Start-Process -Wait —— uninstall 子进程退出流程不返回会卡死;
#   改为启动后轮询安装位 wechat-ai-bot.exe 的 FileVersion 判定成功。
# 装机前必须先杀运行中的进程, 否则 NSIS 会弹隐藏的"重试/取消"框死等 45s+ (v5.9.5 实锤)。
$ErrorActionPreference = "Stop"
$Setup = "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\bundle\nsis\微客AI助手_5.9.13_x64-setup.exe"
$Target = "$env:LOCALAPPDATA\微客AI助手\wechat-ai-bot.exe"

if (-not (Test-Path $Setup)) { throw "安装包不存在: $Setup" }

Write-Output "[1/5] 杀旧进程 (让出文件锁)"
Get-Process wechat-ai-bot -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 2

$before = if (Test-Path $Target) { (Get-Item $Target).VersionInfo.FileVersion } else { "<none>" }
Write-Output "  装机前 FileVersion = $before"

Write-Output "[2/5] 静默安装 (不 -Wait)"
# v5.9.13 重出轮新坑: **原地重出同版本号时, FileVersion 判据会瞬间假通过** —
#   旧 exe 也是 5.9.13, 轮询第一次查询就匹配, NSIS 还没覆盖完 → 核验装出旧 exe
#   (9/19 21:4x 实锤: 核验 sha=ff03c87d 旧包, mtime 停在 20:50)。修: 记录安装开始
#   时间, 轮询判据 = FileVersion 匹配 **且** exe mtime 晚于安装开始 (真的被覆盖过)。
$installStart = Get-Date
Start-Process -FilePath $Setup -ArgumentList '/S' -PassThru | Out-Null

Write-Output "[3/5] 轮询装机结果 (最长 180s, 判据=版本号+新 mtime)"
$ok = $false
for ($i = 0; $i -lt 90; $i++) {
    Start-Sleep -Seconds 2
    if (Test-Path $Target) {
        $fv = (Get-Item $Target).VersionInfo.FileVersion
        $mt = (Get-Item $Target).LastWriteTime
        if ($fv -like "5.9.13*" -and $mt -ge $installStart.AddSeconds(-3)) {
            Write-Output "  [$([int](2*$i+2))s] FileVersion = $fv (mtime=$mt, 已覆盖)"
            $ok = $true; break
        }
    }
}
if (-not $ok) { throw "装机超时: 180s 内未见 FileVersion=5.9.13 且 mtime 翻新 (当前 $((Get-Item $Target).VersionInfo.FileVersion) / $((Get-Item $Target).LastWriteTime))" }

Write-Output "[4/5] 核验产物"
$item = Get-Item $Target
$sha = (Get-FileHash $Target -Algorithm SHA256).Hash.ToLower()
Write-Output "  path = $($item.FullName)"
Write-Output "  ver  = $($item.VersionInfo.FileVersion)"
Write-Output "  size = $([math]::Round($item.Length/1MB,2)) MB"
Write-Output "  mtime= $($item.LastWriteTime)"
Write-Output "  sha  = $sha"

# v5.9.13: 核验 VB-CABLE 材料随装到位 (一键安装按钮的前提)
#   ⚠ 必须**先等目录出现再判失败**: 首次实测 (9/18 23:52) 撞到假失败 —— 轮询只等
#     wechat-ai-bot.exe 的 FileVersion 翻到 5.9.13 就往下走, 但 NSIS 里 vbcable 的
#     File/Copy 排在主 exe 之后, 那一刻目录还没建出来 → 脚本误报"材料缺失",
#     而实际 2 秒后 4 个文件就位且 SHA 全对。判据要等产物, 不能等先出现的那一半。
Write-Output "[5/5] 核验 VB-CABLE 驱动包随装"
$Vb = Join-Path (Split-Path $Target) 'vbcable'
for ($i = 0; $i -lt 20; $i++) {
    if (Test-Path $Vb) { break }
    Start-Sleep -Milliseconds 500
}
if (-not (Test-Path $Vb)) { throw "VB-CABLE 目录没落地: $Vb — 一键安装按钮会显示'材料缺失'" }
$want = @{
  'vbMmeCable64_win10.inf'       = '61c857be74831cc299d9be62f8d49d137f14063454fc54f859d5bc9b4b813daf'
  'vbaudio_cable64_win10.cat'    = '0a921ebadbe39cf3fa7c14ff37d1ca22565a9651244bd3ac177dc810bc99072e'
  'vbaudio_cable64_win10.sys'    = 'f01344602472f1b527de5ee98f18987c03db48fea444e457d061e937f1d531d5'
  'vbaudio_cable64arm_win10.sys' = '2dc35db3dfad0f25771a3e59af38e8b1268878ebe127476ea75fee109f2927dd'
}
foreach ($k in $want.Keys) {
    $f = Join-Path $Vb $k
    if (-not (Test-Path $f)) { throw "VB-CABLE 文件缺失: $f" }
    $got = (Get-FileHash $f -Algorithm SHA256).Hash.ToLower()
    if ($got -ne $want[$k]) { throw "VB-CABLE SHA 不符: $k got=$got want=$($want[$k])" }
    Write-Output "  OK $k"
}
Write-Output "INSTALL-5913-OK"
