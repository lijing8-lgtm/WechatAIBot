# 微客AI v5.38.8 起 bot — WMI 断链启动 (α″ 支柱①: 进程脱离)
# 用法: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\start-bot-detached.ps1
#
# 为什么不再用 Start-Process (v5.38.5 版):
#   Start-Process 起的子进程仍在调用方 session/job 里 —— 终端(ZCode/Bash)重启会连带 SIGKILL 进程树,
#   这是"微客AI助手自己被杀死"的根因。真实用户电脑同样怕任意终端被杀。
#   WMI Win32_Process.Create 由 WmiPrvSE.exe 代为 CreateProcess, bot 父进程=WmiPrvSE,
#   与本 shell 彻底断链, 终端重启/关闭杀不到 bot。用户态即可, 无需提权。
#
# 与 build/run 解耦: 只负责"起", 不编译不部署。
$ErrorActionPreference = "Stop"
# 9/12: NSIS 正式安装位是 微客AI助手 (5.7.x 起); 旧位 WechatAIBot-Rust 残留 5.7.3 —
#   起错位会双 bot 抢键鼠 + 跑旧版本, 已实锤一次 (9/12 09:19)
$exe = "C:\Users\Administrator\AppData\Local\微客AI助手\wechat-ai-bot.exe"
$workdir = Split-Path $exe
$log = Join-Path $workdir "data\bot-stdout.log"
if (-not (Test-Path $exe)) { Write-Host "EXE_NOT_FOUND $exe"; exit 1 }
if (-not (Test-Path (Split-Path $log))) { New-Item -ItemType Directory -Force -Path (Split-Path $log) | Out-Null }

# 只认安装位实例 — 旧位 (WechatAIBot-Rust) / soak 副本 (D:\soak_run) 同名进程不算
$running = Get-Process wechat-ai-bot -ErrorAction SilentlyContinue | Where-Object {
    $_.Path -like "C:\Users\Administrator\AppData\Local\微客AI助手*"
} | Select-Object -First 1
if ($running) { Write-Host "ALREADY_RUNNING PID=$($running.Id) (如要重启先 Stop-Process -Id $($running.Id) -Force)"; exit 0 }

# WMI 断链启动: 由 WmiPrvSE 代起, 父进程脱离本 shell
$cmdLine = "`"$exe`""
$started = $false
try {
    $res = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{
        CommandLine = $cmdLine; CurrentDirectory = $workdir
    } -ErrorAction Stop
    if ($res.ReturnValue -eq 0 -and $res.ProcessId) {
        $newPid = $res.ProcessId
        $started = $true
        Write-Host "STARTED_WMI_DETACHED PID=$newPid 父进程=WmiPrvSE (与终端断链); 日志: $log"
    } else {
        Write-Host "WMI_CREATE_FAILED ReturnValue=$($res.ReturnValue) — 回退 Start-Process"
    }
} catch {
    Write-Host "WMI_EXCEPTION $_ — 回退 Start-Process"
}
if (-not $started) {
    $p = Start-Process -FilePath $exe -WorkingDirectory $workdir -WindowStyle Hidden -PassThru
    $newPid = $p.Id
    Write-Host "STARTED_FALLBACK PID=$newPid"
}

# 读回核验 (老板铁律: 动作必须读回): 3 秒后确认进程活着且父进程不是本终端系
Start-Sleep -Seconds 3
$proc = Get-CimInstance Win32_Process -Filter "ProcessId=$newPid" -ErrorAction SilentlyContinue
if (-not $proc) { Write-Host "VERIFY_FAILED PID=$newPid 3秒后已退出"; exit 2 }
$parent = Get-CimInstance Win32_Process -Filter "ProcessId=$($proc.ParentProcessId)" -ErrorAction SilentlyContinue
$pn = if ($parent) { $parent.Name } else { "?" }
Write-Host "VERIFY_OK PID=$newPid PPID=$($proc.ParentProcessId)($pn)"
if ($pn -notmatch 'WmiPrvSE|svchost') { Write-Host "WARN_PARENT_UNEXPECTED 父进程=$pn 非 WmiPrvSE/svchost — 断链可能未生效(回退路径)" }
