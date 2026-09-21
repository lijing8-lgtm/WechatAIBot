# 微客AI 自启 + 崩溃自愈注册 (α″ 支柱① + 终审 9/22 第三轨)
# 用法: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install-autostart.ps1
#
# 策略 (三轨):
#   1) 计划任务 WeikeAI-Bot: 登录触发 + 崩溃自动重启 (RestartCount=3)。
#   2) 计划任务 WeikeAI-KeepAlive: 每 5 分钟跑 keepalive.vbs — 进程消失(panic=abort/AV 不走
#      进程内钩子) 且上轮非正常退出(clean=0) 才拉回; 用户正常退出(clean=1) 不打扰 (终审 9/22)。
#   3) 自启被拒 → 兜底 HKCU\...\Run 键 (用户态零提权, 但无崩溃自动重启)。
# 输出 MODE=SCHEDULED_TASK|RUN_KEY / KEEPALIVE=OK|REFUSED 供对账。
$ErrorActionPreference = "Stop"

# ---- 动态解析安装位 (终审 9/22: 旧脚本写死 WechatAIBot-Rust 目录, 装到 微客AI助手 就失效) ----
$exe = $null
$reg = Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*","HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*","HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*" -ErrorAction SilentlyContinue |
  Where-Object { $_.DisplayName -like "*微客AI*" } | Select-Object -First 1
if ($reg -and $reg.InstallLocation) {
  $cand = Join-Path $reg.InstallLocation "wechat-ai-bot.exe"
  if (Test-Path $cand) { $exe = $cand }
}
if (-not $exe) {
  foreach ($d in @("$env:LOCALAPPDATA\微客AI助手", "$env:LOCALAPPDATA\WechatAIBot-Rust")) {
    $cand = Join-Path $d "wechat-ai-bot.exe"
    if (Test-Path $cand) { $exe = $cand; break }
  }
}
if (-not $exe) { Write-Host "EXE_NOT_FOUND"; exit 1 }
$workdir = Split-Path $exe
$vbs = Join-Path $workdir "keepalive.vbs"
Write-Host "EXE=$exe"

# ---- 轨1: 登录自启 + 崩溃重启 ----
$taskOk = $false
try {
    if (Get-ScheduledTask -TaskName "WeikeAI-Bot" -ErrorAction SilentlyContinue) {
        Unregister-ScheduledTask -TaskName "WeikeAI-Bot" -Confirm:$false
    }
    $action = New-ScheduledTaskAction -Execute $exe -WorkingDirectory $workdir
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $env:USERNAME
    # 崩溃自动重启: 失败后每 1 分钟重试, 最多 3 次; 不允许并发实例
    # (PS5.1 无 -MultipleInstances 参数 → 建对象后直写 CIM 属性: 1=IgnoreNew)
    $settings = New-ScheduledTaskSettingsSet -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1) `
        -ExecutionTimeLimit ([TimeSpan]::Zero)
    $settings.MultipleInstances = 1
    $principal = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive -RunLevel Limited
    Register-ScheduledTask -TaskName "WeikeAI-Bot" -Action $action -Trigger $trigger `
        -Settings $settings -Principal $principal -Description "微客AI助手 登录自启+崩溃重启" | Out-Null
    if (Get-ScheduledTask -TaskName "WeikeAI-Bot" -ErrorAction Stop) {
        Write-Host "MODE=SCHEDULED_TASK 已注册 WeikeAI-Bot (AtLogOn + RestartCount=3)"
        $taskOk = $true
    }
} catch {
    Write-Host "SCHEDULED_TASK_REFUSED: $($_.Exception.Message)"
}

# ---- 轨2: 崩溃自愈 KeepAlive (终审 9/22) ----
$kaOk = $false
try {
    if (Get-ScheduledTask -TaskName "WeikeAI-KeepAlive" -ErrorAction SilentlyContinue) {
        Unregister-ScheduledTask -TaskName "WeikeAI-KeepAlive" -Confirm:$false
    }
    if (Test-Path $vbs) {
        $kaAction = New-ScheduledTaskAction -Execute "wscript.exe" -Argument "`"$vbs`"" -WorkingDirectory $workdir
        $kaTrigger = New-ScheduledTaskTrigger -Once -At (Get-Date).AddMinutes(1) `
            -RepetitionInterval (New-TimeSpan -Minutes 5) -RepetitionDuration (New-TimeSpan -Days 3650)
        $kaSettings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::FromMinutes(5)) `
            -StartWhenAvailable -MultipleInstances 1
        $kaPrincipal = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive -RunLevel Limited
        Register-ScheduledTask -TaskName "WeikeAI-KeepAlive" -Action $kaAction -Trigger $kaTrigger `
            -Settings $kaSettings -Principal $kaPrincipal -Description "微客AI助手 崩溃自愈 (进程消失+非正常退出才拉回)" | Out-Null
        if (Get-ScheduledTask -TaskName "WeikeAI-KeepAlive" -ErrorAction Stop) {
            Write-Host "KEEPALIVE=OK 已注册 WeikeAI-KeepAlive (每5分钟, 只在崩溃后拉回)"
            $kaOk = $true
        }
    } else {
        Write-Host "KEEPALIVE=NO_VBS ($vbs 不存在 — 旧版安装, 升级后重跑本脚本)"
    }
} catch {
    Write-Host "KEEPALIVE=REFUSED: $($_.Exception.Message)"
}

# ---- 轨3: HKCU Run 兜底 (自启计划任务被拒时) ----
$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
if (-not $taskOk) {
    Set-ItemProperty -Path $runKey -Name "WeikeAI-Bot" -Value "`"$exe`""
    $v = (Get-ItemProperty -Path $runKey -Name "WeikeAI-Bot")."WeikeAI-Bot"
    if ($v -like "*wechat-ai-bot.exe*") {
        Write-Host "MODE=RUN_KEY 已写 HKCU Run WeikeAI-Bot=$v (无崩溃自动重启, 提升 shell 重跑本脚本可升级计划任务)"
    } else {
        Write-Host "RUN_KEY_VERIFY_FAILED"; exit 2
    }
} else {
    # 计划任务成功 → 清掉可能残留的 Run 键避免双起
    Remove-ItemProperty -Path $runKey -Name "WeikeAI-Bot" -ErrorAction SilentlyContinue
}
if ($taskOk -and $kaOk) { Write-Host "AUTOSTART_DONE (full: 自启+崩溃重启+崩溃自愈)" }
else { Write-Host "AUTOSTART_DONE (partial: 自启=$taskOk KeepAlive=$kaOk)" }
