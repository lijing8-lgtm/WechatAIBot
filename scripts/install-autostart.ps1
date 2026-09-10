# 微客AI v5.38.8 登录自启注册 (α″ 支柱①: 进程脱离)
# 用法: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install-autostart.ps1
#
# 策略 (双轨):
#   1) 计划任务 WeikeAI-Bot: 登录触发 + 崩溃自动重启 (RestartCount=3, IntervalIntoRestartNextRun)。
#      真实用户装机走 NSIS (已提权) 时此路必成; 本机非提升 shell 可能被拒 (0x80070005)。
#   2) 被拒 → 兜底 HKCU\...\Run 键 (用户态零提权, 但无崩溃自动重启)。
#   两轨都登记同一 exe 安装位; 输出 MODE=SCHEDULED_TASK|RUN_KEY 供对账。
$ErrorActionPreference = "Stop"
$exe = "C:\Users\Administrator\AppData\Local\WechatAIBot-Rust\wechat-ai-bot.exe"
$workdir = Split-Path $exe
$taskName = "WeikeAI-Bot"
if (-not (Test-Path $exe)) { Write-Host "EXE_NOT_FOUND $exe"; exit 1 }

# ---- 轨1: 计划任务 ----
$taskOk = $false
try {
    # 已存在则先删重建 (幂等)
    if (Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue) {
        Unregister-ScheduledTask -TaskName $taskName -Confirm:$false
    }
    $action = New-ScheduledTaskAction -Execute $exe -WorkingDirectory $workdir
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $env:USERNAME
    # 崩溃自动重启: 失败后每 1 分钟重试, 最多 3 次; 不允许并发实例
    # (PS5.1 无 -MultipleInstances 参数 → 建对象后直写 CIM 属性: 1=IgnoreNew)
    $settings = New-ScheduledTaskSettingsSet -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1) `
        -ExecutionTimeLimit ([TimeSpan]::Zero)
    $settings.MultipleInstances = 1
    $principal = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive -RunLevel Limited
    Register-ScheduledTask -TaskName $taskName -Action $action -Trigger $trigger `
        -Settings $settings -Principal $principal -Description "微客AI助手 登录自启+崩溃重启" | Out-Null
    # 读回核验
    $t = Get-ScheduledTask -TaskName $taskName -ErrorAction Stop
    if ($t) {
        Write-Host "MODE=SCHEDULED_TASK 已注册 $taskName (AtLogOn + RestartCount=3)"
        $taskOk = $true
    }
} catch {
    Write-Host "SCHEDULED_TASK_REFUSED: $($_.Exception.Message)"
}

# ---- 轨2: HKCU Run 兜底 ----
if (-not $taskOk) {
    $runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
    Set-ItemProperty -Path $runKey -Name "WeikeAI-Bot" -Value "`"$exe`""
    $v = (Get-ItemProperty -Path $runKey -Name "WeikeAI-Bot")."WeikeAI-Bot"
    if ($v -like "*wechat-ai-bot.exe*") {
        Write-Host "MODE=RUN_KEY 已写 HKCU Run WeikeAI-Bot=$v (无崩溃自动重启, 提升 shell 重跑本脚本可升级计划任务)"
    } else {
        Write-Host "RUN_KEY_VERIFY_FAILED"; exit 2
    }
} else {
    # 计划任务成功 → 清掉可能残留的 Run 键避免双起
    Remove-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "WeikeAI-Bot" -ErrorAction SilentlyContinue
}
Write-Host "AUTOSTART_DONE"
