$ErrorActionPreference = 'Continue'
$exe = 'C:\WechatAI-Diag\wechat-ai-bot.exe'
$logOut = 'D:\minimax_backup\workspace\WechatAIBot-Rust\diag\exe.out'
$logErr = 'D:\minimax_backup\workspace\WechatAIBot-Rust\diag\exe.err'
New-Item -ItemType Directory (Split-Path $logOut) -Force | Out-Null
Remove-Item $logOut, $logErr -ErrorAction SilentlyContinue

$pi = New-Object System.Diagnostics.ProcessStartInfo
$pi.FileName = $exe
$pi.WorkingDirectory = 'C:\WechatAI-Diag'
$pi.UseShellExecute = $false
$pi.RedirectStandardOutput = $true
$pi.RedirectStandardError = $true
$pi.CreateNoWindow = $true
$p = [System.Diagnostics.Process]::Start($pi)
Write-Host "PID=$($p.Id), wait 15s..."
Start-Sleep 15
if (-not $p.HasExited) {
    Write-Host "killing"
    $p.Kill()
}
Start-Sleep 1
$out = $p.StandardOutput.ReadToEnd()
$err = $p.StandardError.ReadToEnd()
[System.IO.File]::WriteAllText($logOut, $out, [System.Text.Encoding]::UTF8)
[System.IO.File]::WriteAllText($logErr, $err, [System.Text.Encoding]::UTF8)
Write-Host "stdout bytes: $($out.Length), stderr bytes: $($err.Length)"
Write-Host "---err tail---"
if ($err.Length -gt 0) { Write-Host $err.Substring([Math]::Max(0, $err.Length - 4000)) }
Write-Host "---out tail---"
if ($out.Length -gt 0) { Write-Host $out.Substring([Math]::Max(0, $out.Length - 2000)) }

Write-Host "---data/runtime.log---"
$runtimeLog = 'C:\WechatAI-Diag\data\runtime.log'
if (Test-Path $runtimeLog) { Get-Content $runtimeLog -Tail 40 }
