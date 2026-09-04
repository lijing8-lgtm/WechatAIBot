$ErrorActionPreference = 'Continue'
$exe = "C:\WechatAI-Diag\wechat-ai-bot.exe"
Remove-Item "C:\WechatAI-Diag\data\runtime.log" -ErrorAction SilentlyContinue

$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $exe
$psi.WorkingDirectory = "C:\WechatAI-Diag"
$psi.UseShellExecute = $false
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$psi.CreateNoWindow = $false
$proc = [System.Diagnostics.Process]::Start($psi)
Write-Host "PID=$($proc.Id) - 20s smoke"

for ($i = 0; $i -lt 10; $i++) {
    Start-Sleep -Seconds 2
    if ($proc.HasExited) { Write-Host "EXITED early!"; break }
}

if (-not $proc.HasExited) { $proc.Kill(); Start-Sleep -Seconds 1 }

$rt = "C:\WechatAI-Diag\data\runtime.log"
if (Test-Path $rt) {
    Write-Host "---key lines---"
    Get-Content $rt -Encoding UTF8 | Where-Object { $_ -match "\[ocr\]|ERROR|panic|FAIL|未激活|license" } | Select-Object -First 15 | ForEach-Object { Write-Host "  $_" }
    Write-Host "---total lines: $((Get-Content $rt).Count)---"
}
