# diag_smoke.ps1 - 启动安装后的 EXE 看 stderr
$ErrorActionPreference = 'Continue'
$exe = 'C:\Program Files\WechatAIBot-Rust\wechat-ai-bot.exe'
$work = 'C:\Program Files\WechatAIBot-Rust'
$logDir = 'D:\minimax_backup\workspace\WechatAIBot-Rust\diag'
New-Item -ItemType Directory -Path $logDir -Force | Out-Null
$out = Join-Path $logDir 'exe.out'
$err = Join-Path $logDir 'exe.err'
Remove-Item $out, $err -ErrorAction SilentlyContinue

# 检查 EXE 存在
if (-not (Test-Path $exe)) {
    Write-Host "EXE not installed at $exe — trying alternate paths..."
    $candidates = @(
        'C:\WechatAIBot-TestInstall\WechatAI\wechat-ai-bot.exe',
        'D:\WechatAIBot-Rust\wechat-ai-bot.exe',
        'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\wechat-ai-bot.exe'
    )
    foreach ($c in $candidates) {
        if (Test-Path $c) { $exe = $c; $work = Split-Path $c; Write-Host "use: $exe"; break }
    }
}

Write-Host "[$(Get-Date -Format 'HH:mm:ss')] Launching $exe in $work..."

$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $exe
$psi.WorkingDirectory = $work
$psi.UseShellExecute = $false
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$psi.CreateNoWindow = $true
$p = [System.Diagnostics.Process]::Start($psi)
Start-Sleep 5
if (-not $p.HasExited) {
    Write-Host "killing after 5s..."
    $p.Kill()
}
$stdout = $p.StandardOutput.ReadToEnd()
$stderr = $p.StandardError.ReadToEnd()
[System.IO.File]::WriteAllText($out, $stdout, [System.Text.Encoding]::UTF8)
[System.IO.File]::WriteAllText($err, $stderr, [System.Text.Encoding]::UTF8)
Write-Host "---out---"
if ($stdout) { Write-Host $stdout.Substring(0, [Math]::Min(2000, $stdout.Length)) } else { Write-Host '(empty)' }
Write-Host "---err---"
if ($stderr) { Write-Host $stderr.Substring(0, [Math]::Min(2000, $stderr.Length)) } else { Write-Host '(empty)' }
