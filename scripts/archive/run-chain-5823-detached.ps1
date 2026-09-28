# WMI 断链跑 5.8.23 出包链 — 防 ZCode 后台任务句柄丢失连坐杀进程树 (9/15 实证两次)
# 产物日志: tests\last-run\chain-5823-build1.log
$ErrorActionPreference = "Stop"
$log = "D:\minimax_backup\workspace\WechatAIBot-Rust\tests\last-run\chain-5823-build1.log"
$cmd = 'cmd /c "powershell -NoProfile -ExecutionPolicy Bypass -File D:\minimax_backup\workspace\WechatAIBot-Rust\scripts\night-v5823-chain.ps1 > ' + $log + ' 2>&1"'
$res = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = $cmd }
if ($res.ReturnValue -ne 0 -or -not $res.ProcessId) { Write-Host "WMI_CREATE_FAILED $($res.ReturnValue)"; exit 1 }
Write-Host "STARTED_WMI_DETACHED PID=$($res.ProcessId) log=$log"
Start-Sleep -Seconds 5
$p = Get-CimInstance Win32_Process -Filter "ProcessId=$($res.ProcessId)" -ErrorAction SilentlyContinue
if ($p) { Write-Host "VERIFY_OK alive after 5s" } else { Write-Host "WARN exited within 5s (check log)" }
