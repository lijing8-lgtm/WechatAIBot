# 微客AI助手 5.9.10 静默装机 (老板生产位)
# 铁律 (HANDOFF §6 坑②): 不能 Start-Process -Wait —— uninstall 子进程退出流程不返回会卡死;
#   改为启动后轮询安装位 wechat-ai-bot.exe 的 FileVersion 判定成功。
# 装机前必须先杀运行中的进程, 否则 NSIS 会弹隐藏的"重试/取消"框死等 45s+ (v5.9.5 实锤)。
$ErrorActionPreference = "Stop"
$Setup = "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\bundle\nsis\微客AI助手_5.9.10_x64-setup.exe"
$Target = "$env:LOCALAPPDATA\微客AI助手\wechat-ai-bot.exe"

if (-not (Test-Path $Setup)) { throw "安装包不存在: $Setup" }

Write-Output "[1/4] 杀旧进程 (让出文件锁)"
Get-Process wechat-ai-bot -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 2

$before = if (Test-Path $Target) { (Get-Item $Target).VersionInfo.FileVersion } else { "<none>" }
Write-Output "  装机前 FileVersion = $before"

Write-Output "[2/4] 静默安装 (不 -Wait)"
Start-Process -FilePath $Setup -ArgumentList '/S' -PassThru | Out-Null

Write-Output "[3/4] 轮询装机结果 (最长 180s)"
$ok = $false
for ($i = 0; $i -lt 90; $i++) {
    Start-Sleep -Seconds 2
    if (Test-Path $Target) {
        $fv = (Get-Item $Target).VersionInfo.FileVersion
        if ($fv -like "5.9.10*") { Write-Output "  [$([int](2*$i+2))s] FileVersion = $fv"; $ok = $true; break }
    }
}
if (-not $ok) { throw "装机超时: 180s 内未见 FileVersion=5.9.10 (当前 $((Get-Item $Target).VersionInfo.FileVersion))" }

Write-Output "[4/4] 核验产物"
$item = Get-Item $Target
$sha = (Get-FileHash $Target -Algorithm SHA256).Hash.ToLower()
Write-Output "  path = $($item.FullName)"
Write-Output "  ver  = $($item.VersionInfo.FileVersion)"
Write-Output "  size = $([math]::Round($item.Length/1MB,2)) MB"
Write-Output "  mtime= $($item.LastWriteTime)"
Write-Output "  sha  = $sha"
Write-Output "INSTALL-5910-OK"
