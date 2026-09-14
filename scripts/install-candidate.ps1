# Install a candidate WeikeAI build on the boss machine, the safe way:
#   1) stop the running instance FIRST (boss rule: never overwrite a running exe)
#   2) silent NSIS install (/S) -- launched WITHOUT -Wait: the installer re-launches the app
#      with --update, and -Wait hangs on the child's stdio pipe (learned 9/14)
#   3) verify the installed payload byte-for-byte against the built payload (no eyeballing)
#   4) report version + pid + the sha comparison
# ASCII-only on purpose (PS5 reads no-BOM UTF-8 .ps1 as GBK; Chinese literals would corrupt).
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install-candidate.ps1 -Setup <path\to\setup.exe> -PayloadSha <hex>
param(
  [Parameter(Mandatory=$true)][string]$Setup,
  [Parameter(Mandatory=$true)][string]$PayloadSha
)
$ErrorActionPreference = "Stop"
$instDir = Join-Path $env:LOCALAPPDATA (( [char]0x5FAE + [char]0x5BA2 + "AI" + [char]0x52A9 + [char]0x624B ))
$exe = Join-Path $instDir "wechat-ai-bot.exe"
$procName = "wechat-ai-bot"

if (-not (Test-Path $Setup)) { Write-Host "FAIL: setup not found $Setup"; exit 1 }

# 1) stop running instance (and any straggler) before touching files
$old = @(Get-Process -Name $procName -ErrorAction SilentlyContinue)
if ($old.Count -gt 0) {
    Write-Host ("[1] stopping " + $old.Count + " running instance(s): " + (($old | ForEach-Object { $_.Id }) -join ","))
    $old | Stop-Process -Force
    Start-Sleep -Seconds 3
} else { Write-Host "[1] no running instance" }
$still = @(Get-Process -Name $procName -ErrorAction SilentlyContinue)
if ($still.Count -gt 0) { Write-Host "FAIL: instance still alive"; exit 1 }

# 2) silent install (no -Wait)
Write-Host "[2] silent install: $Setup"
$p = Start-Process -FilePath $Setup -ArgumentList "/S" -PassThru
Start-Sleep -Seconds 5
# wait for the installer itself to exit (bounded)
$deadline = (Get-Date).AddSeconds(180)
while (-not $p.HasExited -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 2 }
Write-Host ("    installer exited=" + $p.HasExited)

# 3) let the app come up, then verify payload sha
$deadline = (Get-Date).AddSeconds(60)
while ((Get-Date) -lt $deadline) {
    if (Test-Path $exe) { break }
    Start-Sleep -Seconds 2
}
if (-not (Test-Path $exe)) { Write-Host "FAIL: installed exe missing $exe"; exit 1 }
$actual = (Get-FileHash $exe -Algorithm SHA256).Hash
$match = ($actual -eq $PayloadSha.ToUpper())
Write-Host ("[3] installed payload sha=" + $actual)
Write-Host ("    expected payload sha=" + $PayloadSha.ToUpper())
Write-Host ("    PAYLOAD_" + $(if ($match) { "MATCH" } else { "MISMATCH" }))
if (-not $match) { Write-Host "FAIL: payload mismatch"; exit 1 }

# 4) version + process
$vi = (Get-Item $exe).VersionInfo
Write-Host ("[4] FileVersion=" + $vi.FileVersion + " ProductVersion=" + $vi.ProductVersion)
$now = @(Get-Process -Name $procName -ErrorAction SilentlyContinue)
Write-Host ("    processes: " + (($now | ForEach-Object { $_.Id }) -join ","))
Write-Host "INSTALL_OK"
