$ErrorActionPreference = 'Continue'
$installer = "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\bundle\nsis\WechatAIBot-Rust_5.4.0_x64-setup.exe"
$target = "C:\WechatAI-Diag"

# Clean test dir
Remove-Item $target -Recurse -Force -ErrorAction SilentlyContinue
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] Installing to $target..."
$p = Start-Process -FilePath $installer -ArgumentList "/S", "/D=$target" -Wait -PassThru
Write-Host "  install exit: $($p.ExitCode)"

Write-Host "--- installer SHA256 ---"
(Get-FileHash $installer -Algorithm SHA256).Hash
Write-Host "--- installed EXE SHA256 ---"
(Get-FileHash "$target\wechat-ai-bot.exe" -Algorithm SHA256).Hash

Write-Host "--- data/models ---"
Get-ChildItem "$target\data\models" | Select-Object Name, Length | Format-Table -AutoSize | Out-String

# Smoke test
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] Smoke test (15s)"
$logDir = "D:\minimax_backup\workspace\WechatAIBot-Rust\diag"
New-Item -ItemType Directory $logDir -Force | Out-Null
$logOut = "$logDir\exe.out"
$logErr = "$logDir\exe.err"
Remove-Item $logOut, $logErr -ErrorAction SilentlyContinue

$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = "$target\wechat-ai-bot.exe"
$psi.WorkingDirectory = $target
$psi.UseShellExecute = $false
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$psi.CreateNoWindow = $true
$proc = [System.Diagnostics.Process]::Start($psi)
Write-Host "  started PID=$($proc.Id)"

# Poll 15s
$end = (Get-Date).AddSeconds(15)
$runtimeLog = "$target\data\runtime.log"
$lastLogSize = 0
while ((Get-Date) -lt $end -and -not $proc.HasExited) {
    Start-Sleep -Seconds 2
    if (Test-Path $runtimeLog) {
        $cur = (Get-Item $runtimeLog).Length
        if ($cur -ne $lastLogSize) {
            $delta = (Get-Content $runtimeLog -Encoding UTF8 -Tail ([Math]::Ceiling(($cur - $lastLogSize) / 100)) -ErrorAction SilentlyContinue) | Select-Object -Last 1
            if ($delta) { Write-Host "  [runtime] $delta" }
            $lastLogSize = $cur
        }
    }
}
if (-not $proc.HasExited) {
    Write-Host "  killing after 15s smoke window"
    $proc.Kill()
    Start-Sleep -Seconds 1
}

# Read stderr from Process (UTF-8 by default; if garbled, fall back to UTF-16LE)
try {
    $out = $proc.StandardOutput.ReadToEnd()
} catch { $out = "" }
try {
    $err = $proc.StandardError.ReadToEnd()
} catch { $err = "" }
[System.IO.File]::WriteAllText($logOut, $out)
[System.IO.File]::WriteAllText($logErr, $err)

Write-Host "  stdout bytes: $($out.Length)  stderr bytes: $($err.Length)"
Write-Host "--- last 20 runtime.log entries ---"
if (Test-Path $runtimeLog) {
    Get-Content $runtimeLog -Encoding UTF8 -Tail 20 | ForEach-Object { Write-Host "  $_" }
}
Write-Host "--- error-like lines from stderr ---"
$err -split "`n" | Where-Object { $_ -match "ERROR|panic|fail|FAIL|refused|connection" } | Select-Object -First 10 | ForEach-Object { Write-Host "  $_" }
