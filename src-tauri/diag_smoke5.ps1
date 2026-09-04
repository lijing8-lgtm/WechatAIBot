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
Write-Host "PID=$($p.Id)"
Start-Sleep 10
if (-not $p.HasExited) { Write-Host "killing"; $p.Kill() }
Start-Sleep 1
$out = $p.StandardOutput.ReadToEnd()
$err = $p.StandardError.ReadToEnd()
[System.IO.File]::WriteAllText($logOut, $out, [System.Text.Encoding]::UTF8)
[System.IO.File]::WriteAllText($logErr, $err, [System.Text.Encoding]::UTF8)
Write-Host "stderr bytes: $($err.Length)"
Write-Host "---OCR + INIT relevant---"
$err | Select-String -Pattern '\[(ocr|OCR)' | ForEach-Object { Write-Host $_.Line }
Write-Host "---all logger output---"
$err | Select-String -Pattern '\[(INIT|INFO|ERROR|DEBUG|ocr)\]' | ForEach-Object { Write-Host $_.Line }
