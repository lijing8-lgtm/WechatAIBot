$ErrorActionPreference = 'Continue'
$exe = "C:\WechatAI-Diag\wechat-ai-bot.exe"

# Reset
Remove-Item "C:\WechatAI-Diag\data\runtime.log" -ErrorAction SilentlyContinue
& $env:USERPROFILE\Documents\WechatAIBot\logs -ErrorAction SilentlyContinue

# Capture longer (webview may take 5-15s)
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $exe
$psi.WorkingDirectory = "C:\WechatAI-Diag"
$psi.UseShellExecute = $false
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$psi.CreateNoWindow = $false  # let window actually show
$proc = [System.Diagnostics.Process]::Start($psi)
Write-Host "PID=$($proc.Id) - waiting 30s for webview"

# Wait 30s polling
$runtimeLog = "C:\WechatAI-Diag\data\runtime.log"
$lastSize = 0
for ($i = 0; $i -lt 15; $i++) {
    Start-Sleep -Seconds 2
    if ($proc.HasExited) {
        Write-Host "  EXITED at iter $i"
        break
    }
    if (Test-Path $runtimeLog) {
        $cur = (Get-Item $runtimeLog).Length
        if ($cur -gt $lastSize) {
            Get-Content $runtimeLog -Encoding UTF8 | Select-Object -Last 1 | ForEach-Object { Write-Host "  [rt] $_" }
            $lastSize = $cur
        }
    }
}

if (-not $proc.HasExited) {
    Write-Host "  process still running, killing to free port"
    $proc.Kill()
    Start-Sleep -Seconds 2
}

# After kill, look at any webview-related diagnostic
Write-Host "--- webview/connect related ---"
if (Test-Path $runtimeLog) {
    $content = Get-Content $runtimeLog -Encoding UTF8
    $content | Where-Object { $_ -match "webview|connect|http|tauri://|localhost|frontend|window|csp|ERROR|refused|panic|fallback" } | Select-Object -First 30 | ForEach-Object { Write-Host "  $_" }
}
