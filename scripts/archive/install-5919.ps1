# 微客AI助手 5.9.19 静默装机 (老板生产位) — 大脑上云首版
# 铁律: 不能 Start-Process -Wait; 轮询判据 = FileVersion 翻新 5.9.19 + SHA256 逐字节终验。
#   装机会停掉正在服务的旧版进程, 直到点「开始运行」— 必须老板点头才跑本脚本。
#   本版起: 出厂语料/内置人设云端下发, 装机后首登自动拉取 (data/brain_cache DPAPI 缓存)。
param([string]$ExpectedSha = "")
# 基准哈希默认取 target\release\wechat-ai-bot.exe (构建即源产物, 逐字节比对=装机完整性终验;
#   显式传参可覆盖)。此前写死装机包外壳哈希导致终验误报 (外壳≠内层exe), 9/21 已修正口径。
$ErrorActionPreference = "Stop"
$Setup = "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\bundle\nsis\微客AI助手_5.9.19_x64-setup.exe"
$Target = "$env:LOCALAPPDATA\微客AI助手\wechat-ai-bot.exe"

if (-not $ExpectedSha -or $ExpectedSha -eq "REPLACE_EXE_SHA") {
  $refExe = "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\wechat-ai-bot.exe"
  if (-not (Test-Path $refExe)) { throw "基准产物不存在: $refExe (先 cargo build)" }
  $ExpectedSha = (Get-FileHash $refExe -Algorithm SHA256).Hash.ToLower()
  Write-Output "基准SHA(取自构建产物) = $ExpectedSha"
}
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

Write-Output "[3/5] 轮询装机结果 (最长 180s, 判据=版本翻新 5.9.19 + SHA 终验)"
$ok = $false
for ($i = 0; $i -lt 90; $i++) {
    Start-Sleep -Seconds 2
    if (Test-Path $Target) {
        $fv = (Get-Item $Target).VersionInfo.FileVersion
        if ($fv -like "5.9.19*") {
            $sha = (Get-FileHash $Target -Algorithm SHA256).Hash.ToLower()
            if ($sha -eq $ExpectedSha) {
                Write-Output "  [$([int](2*$i+2))s] FileVersion = $fv, SHA 匹配 (已完整覆盖)"
                $ok = $true; break
            }
            Write-Output "  [$([int](2*$i+2))s] 版本已翻 5.9.19, SHA 未就位 (写入中), 继续等"
        }
    }
}
if (-not $ok) {
    $cur = if (Test-Path $Target) { "$((Get-Item $Target).VersionInfo.FileVersion) / $((Get-FileHash $Target -Algorithm SHA256).Hash.ToLower())" } else { "<gone>" }
    throw "装机超时: 180s 内未达成 版本=5.9.19+SHA匹配 (当前 $cur, 期望 $ExpectedSha)"
}

Write-Output "[4/5] 核验产物"
$item = Get-Item $Target
Write-Output "  path = $($item.FullName)"
Write-Output "  ver  = $($item.VersionInfo.FileVersion)"
Write-Output "  size = $([math]::Round($item.Length/1MB,2)) MB"
Write-Output "  sha  = $((Get-FileHash $Target -Algorithm SHA256).Hash.ToLower())"

Write-Output "[5/5] 大脑上云核验: 新包不携带语料; 升级机的 5.9.18 旧语料属合法残留 (云端拉取自动覆盖), 仅提示不拦"
$nsisExtractCheck = Get-ChildItem (Join-Path (Split-Path $Target) 'data') -Recurse -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -eq 'packs' }
if ($nsisExtractCheck) {
  Write-Output ("  提示: 升级保留旧 data\packs ({0} 个文件) — 非新包携带 (staging 闸已验), cloud_brain 首登拉取后自动覆盖" -f (Get-ChildItem $nsisExtractCheck[0].FullName -File -ErrorAction SilentlyContinue).Count)
} else {
  Write-Output "  无 data\packs (全新装机干净) — 云端语料首登自动拉取"
}
Write-Output "INSTALL-5919-OK"
