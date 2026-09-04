$ErrorActionPreference = 'Continue'
$exe = 'C:\WechatAI-Diag\wechat-ai-bot.exe'
$work = 'C:\WechatAI-Diag'
$logOut = 'D:\minimax_backup\workspace\WechatAIBot-Rust\diag\exe.out'
$logErr = 'D:\minimax_backup\workspace\WechatAIBot-Rust\diag\exe.err'
New-Item -ItemType Directory (Split-Path $logOut) -Force | Out-Null
Remove-Item $logOut, $logErr -ErrorAction SilentlyContinue

$pi = New-Object System.Diagnostics.ProcessStartInfo
$pi.FileName = $exe
$pi.WorkingDirectory = $work
$pi.UseShellExecute = $false
$pi.RedirectStandardOutput = $true
$pi.RedirectStandardError = $true
$pi.CreateNoWindow = $true
$p = [System.Diagnostics.Process]::Start($pi)
Write-Host "started PID=$($p.Id)"
Start-Sleep 5
if (-not $p.HasExited) {
    Write-Host "killing"
    $p.Kill()
}
$out = $p.StandardOutput.ReadToEnd()
$err = $p.StandardError.ReadToEnd()
[System.IO.File]::WriteAllText($logOut, $out, [System.Text.Encoding]::UTF8)
[System.IO.File]::WriteAllText($logErr, $err, [System.Text.Encoding]::UTF8)
Write-Host "---out---"
if ($out) { Write-Host $out.Substring(0, [Math]::Min(3000, $out.Length)) } else { Write-Host '(empty)' }
Write-Host "---err---"
if ($err) { Write-Host $err.Substring(0, [Math]::Min(3000, $err.Length)) } else { Write-Host '(empty)' }
