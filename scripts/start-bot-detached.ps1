# 微客AI v5.38.5 起 bot — 脱离会话启动 (老板 9/9 拍板 P1-4)
# 用法: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\start-bot-detached.ps1
# 关键: Start-Process 独立进程, stdout/stderr 挂独立日志文件,
#   绝不挂编程工具 (ZCode 卡死教训 9/9: bot 曾是 Bash 子进程, 日志双写 stderr 回灌管道 + 运行时抢前台/全局键鼠)
# 与 build/run 解耦: 只负责"起", 不编译不部署。
$ErrorActionPreference = "Stop"
$exe = "C:\Users\Administrator\AppData\Local\WechatAIBot-Rust\wechat-ai-bot.exe"
$log = Join-Path (Split-Path $exe) "data\bot-stdout.log"
if (-not (Test-Path $exe)) { Write-Host "EXE_NOT_FOUND $exe"; exit 1 }
# v5.38.6b: 只认安装位实例 — soak 副本 (D:\soak_run) 同名进程会误判 ALREADY_RUNNING
$running = Get-Process wechat-ai-bot -ErrorAction SilentlyContinue | Where-Object {
    $_.Path -like "C:\Users\Administrator\AppData\Local\WechatAIBot-Rust*"
} | Select-Object -First 1
if ($running) { Write-Host "ALREADY_RUNNING PID=$($running.Id) (如要重启先 Stop-Process -Id $($running.Id) -Force)"; exit 0 }
$p = Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe) -WindowStyle Hidden `
    -RedirectStandardOutput $log -RedirectStandardError "$log.err" -PassThru
Write-Host "STARTED PID=$($p.Id) 脱离本会话; 日志: $log"
