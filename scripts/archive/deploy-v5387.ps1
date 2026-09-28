# 微客AI v5.38.7 一键部署脚本 (老板 9/10 /goal 拍板后执行)
# 用法: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\deploy-v5387.ps1
# 前置:
#   1. 老板指令 (反馈-build-only-when-ordered 铁律)
#   2. cargo build --release 已完成, exe 在 src-tauri\target\release\wechat-ai-bot.exe
#   3. 微信主进程已关闭 (部署铁律: 客户端运行中禁止刷 exe)
# 执行:
#   1. SHA 验三方 MATCH (产物/装机位/诊断位)
#   2. 部署到双位 (AppData\Local\WechatAIBot-Rust + C:\WechatAI-Diag)
#   3. 启动 bot (scripts\start-bot-detached.ps1)
#   4. 提示老板去文件传输助手手测 '发个图片' + '发个文件'
#
# 预期结果: 1-2 秒内 PC 文件传输助手收到图片/文件 (非字符串/非不发)

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
$exeSrc = Join-Path $repo "src-tauri\target\release\wechat-ai-bot.exe"
$installA = "C:\Users\Administrator\AppData\Local\WechatAIBot-Rust\wechat-ai-bot.exe"
$installB = "C:\WechatAI-Diag\wechat-ai-bot.exe"

if (-not (Test-Path $exeSrc)) {
    Write-Host "EXE_NOT_FOUND: $exeSrc — 先跑 build-msvc.ps1" -ForegroundColor Red
    exit 1
}

# 1. SHA 对账 (产物 → 双位)
$srcHash = (Get-FileHash $exeSrc -Algorithm SHA256).Hash
$haHash = if (Test-Path $installA) { (Get-FileHash $installA -Algorithm SHA256).Hash } else { "N/A" }
$hbHash = if (Test-Path $installB) { (Get-FileHash $installB -Algorithm SHA256).Hash } else { "N/A" }
Write-Host "产物 SHA256:    $srcHash"
Write-Host "装机位 A SHA256: $haHash"
Write-Host "诊断位 B SHA256: $hbHash"

# 2. 部署到双位 (覆盖)
New-Item -ItemType Directory -Force -Path (Split-Path $installA) | Out-Null
New-Item -ItemType Directory -Force -Path (Split-Path $installB) | Out-Null
Copy-Item $exeSrc $installA -Force
Copy-Item $exeSrc $installB -Force
Write-Host "[deploy] 已部署双位"

# 3. 三方 SHA 再次验证 (双位一致)
$haHash2 = (Get-FileHash $installA -Algorithm SHA256).Hash
$hbHash2 = (Get-FileHash $installB -Algorithm SHA256).Hash
if ($srcHash -ne $haHash2 -or $srcHash -ne $hbHash2) {
    Write-Host "SHA_MISMATCH after deploy!" -ForegroundColor Red
    Write-Host "  src=$srcHash"
    Write-Host "  A  =$haHash2"
    Write-Host "  B  =$hbHash2"
    exit 2
}
Write-Host "[deploy] 三方 SHA256 MATCH: $srcHash" -ForegroundColor Green

# 4. 启动 bot (start-bot-detached.ps1)
& (Join-Path $repo "scripts\start-bot-detached.ps1")
Write-Host ""
Write-Host "========================================================" -ForegroundColor Cyan
Write-Host "部署完成 — 等老板真机手测" -ForegroundColor Cyan
Write-Host "1. 打开文件传输助手" -ForegroundColor Cyan
Write-Host "2. 发 '发个图片' → 应在 1-2 秒内收到一张图片" -ForegroundColor Cyan
Write-Host "3. 发 '发个文件' → 应在 1-2 秒内收到一个文件" -ForegroundColor Cyan
Write-Host "若失败: data/bot-stdout.log + data/runtime.log 查日志" -ForegroundColor Cyan
Write-Host "========================================================" -ForegroundColor Cyan