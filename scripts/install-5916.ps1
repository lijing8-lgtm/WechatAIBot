# 微客AI助手 5.9.16 静默装机 (老板生产位)
# 铁律 (HANDOFF §6 坑②): 不能 Start-Process -Wait —— uninstall 子进程退出流程不返回会卡死;
#   改为启动后轮询安装位 wechat-ai-bot.exe 判定成功。
# 轮询判据 (v5.9.15 轮换代, 5.9.14 假超时实锤): ① FileVersion 翻到 5.9.16 = 新包已覆盖
#   (NSIS 保留打包 mtime, mtime 判据永远不满足 = 假超时根因, 仅记录不作判据);
#   ② 版本翻新后再 SHA256 == 期望值 —— 逐字节终验。
# 装机前必须先杀运行中的进程, 否则 NSIS 会弹隐藏的"重试/取消"框死等 45s+ (v5.9.5 实锤)。
# ⚠ 5.9.16 装机前置检查 (HANDOFF §6 注册表坑): 注册表 InstallDir 若被 C:WechatAI-LocalTest
#   自检残留劫持, 静默安装会装错位 —— 装机脚本先读注册表核对, 不一致直接拒装。
param([string]$ExpectedSha = "9243991c77ae1dd6d137a71b3c2fd33763ca12ed2c04fc4a1519fa4744966cc2")
$ErrorActionPreference = "Stop"
$Setup = "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\bundle\nsis\微客AI助手_5.9.16_x64-setup.exe"
$Target = "$env:LOCALAPPDATA\微客AI助手\wechat-ai-bot.exe"

if ($ExpectedSha -eq "REPLACE_EXE_SHA") { throw "期望 SHA 未填 — 先出包再装机, 判据不许退化为只看版本号" }
if (-not (Test-Path $Setup)) { throw "安装包不存在: $Setup" }

Write-Output "[0/5] 注册表 InstallDir 核对 (防 C:WechatAI-LocalTest 劫持)"
$reg = (Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*","HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*","HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*" -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -like "*微客AI*" } | Select-Object -First 1).InstallLocation
if ($reg -and ($reg -notlike "*微客AI助手*")) { throw "注册表 InstallLocation 异常 (会被劫持): $reg — 先清残留再装" }
Write-Output "  注册表 OK (InstallLocation=$reg)"

Write-Output "[1/5] 杀旧进程 (让出文件锁)"
Get-Process wechat-ai-bot -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 2

$before = if (Test-Path $Target) { (Get-Item $Target).VersionInfo.FileVersion } else { "<none>" }
Write-Output "  装机前 FileVersion = $before"

Write-Output "[2/5] 静默安装 (不 -Wait)"
Start-Process -FilePath $Setup -ArgumentList '/S' -PassThru | Out-Null

Write-Output "[3/5] 轮询装机结果 (最长 180s, 判据=版本翻新 5.9.16 + SHA 终验)"
$ok = $false
for ($i = 0; $i -lt 90; $i++) {
    Start-Sleep -Seconds 2
    if (Test-Path $Target) {
        $fv = (Get-Item $Target).VersionInfo.FileVersion
        if ($fv -like "5.9.16*") {
            $sha = (Get-FileHash $Target -Algorithm SHA256).Hash.ToLower()
            if ($sha -eq $ExpectedSha) {
                Write-Output "  [$([int](2*$i+2))s] FileVersion = $fv, SHA 匹配 (已完整覆盖)"
                $ok = $true; break
            }
            Write-Output "  [$([int](2*$i+2))s] 版本已翻 5.9.16, SHA 未就位 (写入中), 继续等"
        }
    }
}
if (-not $ok) {
    $cur = if (Test-Path $Target) { "$((Get-Item $Target).VersionInfo.FileVersion) / $((Get-FileHash $Target -Algorithm SHA256).Hash.ToLower())" } else { "<gone>" }
    throw "装机超时: 180s 内未达成 版本=5.9.16+SHA匹配 (当前 $cur, 期望 $ExpectedSha)"
}

Write-Output "[4/5] 核验产物"
$item = Get-Item $Target
Write-Output "  path = $($item.FullName)"
Write-Output "  ver  = $($item.VersionInfo.FileVersion)"
Write-Output "  size = $([math]::Round($item.Length/1MB,2)) MB"
Write-Output "  mtime= $($item.LastWriteTime) (仅记录, 不作判据 — NSIS 保留打包 mtime)"
Write-Output "  sha  = $((Get-FileHash $Target -Algorithm SHA256).Hash.ToLower())"

Write-Output "[5/5] 核验 VB-CABLE 驱动包随装 (File 先于目录出现的假失败见 v5.9.14 注)"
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
Write-Output "INSTALL-5916-OK"
