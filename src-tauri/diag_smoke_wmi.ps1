$ErrorActionPreference = 'Continue'
$exe = 'C:\WechatAI-Diag\wechat-ai-bot.exe'
$work = 'C:\WechatAI-Diag'
$logOut = 'D:\minimax_backup\workspace\WechatAIBot-Rust\diag\exe.out'
$logErr = 'D:\minimax_backup\workspace\WechatAIBot-Rust\diag\exe.err'
New-Item -ItemType Directory (Split-Path $logOut) -Force | Out-Null
Remove-Item $logOut, $logErr -ErrorAction SilentlyContinue
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] start $exe (5s smoke, capture stdout/stderr via cmd)"

# 用 cmd.exe redirect to file via tee
$cmdLine = "`"$exe`" > `"$logOut`" 2> `"$logErr`""
Write-Host "cmd /c $cmdLine"
# 用 WMI 启动
$process = [WmiProcess]@{
    CommandLine = $cmdLine
    WorkingDirectory = $work
} | Select-Object
# 改: 用 Invoke-Command via cmd
$proc = Start-Process -FilePath 'cmd.exe' -ArgumentList '/c', "`"$exe`" > `"$logOut`" 2> `"$logErr`"" -WorkingDirectory $work -WindowStyle Hidden -PassThru
Start-Sleep 5
if (-not $proc.HasExited) {
    Write-Host "still running after 5s, killing"
    Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
}
Start-Sleep 1
Write-Host "---stderr ($logErr)---"
if (Test-Path $logErr) { Get-Content $logErr -Raw | Select-Object -First 2000 } else { Write-Host "(no err file)" }
Write-Host "---stdout ($logOut)---"
if (Test-Path $logOut) { Get-Content $logOut -Raw | Select-Object -First 2000 } else { Write-Host "(no out file)" }

# Get-Process .exe also
Get-Process wechat-ai-bot -ErrorAction SilentlyContinue | Select-Object Id, StartTime, CPU, WS | Format-Table -AutoSize | Out-String
