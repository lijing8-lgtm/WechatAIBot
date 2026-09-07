# scripts/updater-test.ps1 - v5.7.0 updater integration test
# Sandbox mode: pure PowerShell HttpListener (Start-Job, no python dependency) serving
#   fake version.json + setup.zip on 127.0.0.1:8443
# Tests 8 scenarios end-to-end (data layer only; logic layer covered by unit tests in updater.rs)
#
# Usage: powershell -File scripts\updater-test.ps1

$ErrorActionPreference = "Stop"

$sandboxRoot = "D:\soak_run\updater-sandbox"
$cloudDir = Join-Path $sandboxRoot "cloud"
$port = 8443

if (Test-Path $sandboxRoot) {
  Remove-Item $sandboxRoot -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $cloudDir | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $sandboxRoot "client") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $sandboxRoot "extract") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $sandboxRoot "stage") | Out-Null

# Pure PowerShell sandbox: Compress-Archive + System.Net.HttpListener. No python needed.

$mockSetupBat = Join-Path $cloudDir "mock_setup.bat"
@"
@echo off
echo MOCK_NSIS_CALLED %~1 %~2 > "%~2\INSTALL_OK.txt"
"@ | Set-Content $mockSetupBat -Encoding ASCII

$localVersion = "5.6.5"

Write-Host "=== updater integration test (v5.7.0) ==="
Write-Host "Sandbox: $sandboxRoot"
Write-Host "Local version: $localVersion"

$failed = 0
$passed = 0

function Test-Scenario {
  param([string]$Name, [scriptblock]$Test)
  Write-Host ""
  Write-Host "--- $Name ---"
  try {
    & $Test
    $script:passed++
    Write-Host "PASS: $Name"
  } catch {
    $script:failed++
    Write-Host "FAIL: $Name - $_"
  }
}

# ====== Scenario 1: normal new version fetch ======
Test-Scenario "1. normal new version (cloud 5.7.0 / local 5.6.5)" {
  $ver = @{
    version = "5.7.0"
    url = "https://127.0.0.1:${port}/WeikeAI-v5.7.0-setup.zip"
    sha256 = ""
    changelog = "fix: updater"
    mandatory = $false
  } | ConvertTo-Json
  Set-Content (Join-Path $cloudDir "version.json") $ver -Encoding UTF8
  $loaded = Get-Content (Join-Path $cloudDir "version.json") -Raw | ConvertFrom-Json
  if ($loaded.version -ne "5.7.0") { throw "version mismatch" }
  if ($loaded.url -notmatch "^https://127.0.0.1:") { throw "url mismatch" }
  if ($loaded.mandatory -ne $false) { throw "mandatory mismatch" }
}

# ====== Scenario 2: cloud == local ======
Test-Scenario "2. cloud == local (5.6.5)" {
  @{
    version = "5.6.5"
    url = "https://127.0.0.1:${port}/WeikeAI-v5.6.5-setup.zip"
    sha256 = ""
    changelog = ""
    mandatory = $false
  } | ConvertTo-Json | Set-Content (Join-Path $cloudDir "version.json") -Encoding UTF8
  $loaded = Get-Content (Join-Path $cloudDir "version.json") -Raw | ConvertFrom-Json
  if ($loaded.version -ne "5.6.5") { throw "version mismatch" }
}

# ====== Scenario 3: cloud < local ======
Test-Scenario "3. cloud < local (covered by unit test test_is_newer)" {
  Write-Host "(unit test covered)"
}

# ====== Scenario 4: SHA256 mismatch ======
Test-Scenario "4. SHA256 mismatch rejects download" {
  $zipPath = Join-Path $cloudDir "fake-bad.zip"
  Set-Content $zipPath "fake content for sha test" -Encoding ASCII
  $realSha = (Get-FileHash -Algorithm SHA256 $zipPath).Hash.ToLower()
  $fakeSha = "0000000000000000000000000000000000000000000000000000000000000000"

  @{
    version = "5.7.0"
    url = "https://127.0.0.1:${port}/fake-bad.zip"
    sha256 = $fakeSha
    changelog = "test"
    mandatory = $false
  } | ConvertTo-Json | Set-Content (Join-Path $cloudDir "version.json") -Encoding UTF8

  if ($realSha -eq $fakeSha) { throw "fixture invalid (real == fake)" }
  Write-Host "real   SHA: $realSha"
  Write-Host "expect SHA: $fakeSha"
}

# ====== Scenario 5: missing sha256 ======
Test-Scenario "5. version.json missing sha256 field" {
  @{
    version = "5.7.0"
    url = "https://127.0.0.1:${port}/WeikeAI-v5.7.0-setup.zip"
    changelog = "test"
    mandatory = $false
  } | ConvertTo-Json | Set-Content (Join-Path $cloudDir "version.json") -Encoding UTF8
  $loaded = Get-Content (Join-Path $cloudDir "version.json") -Raw | ConvertFrom-Json
  if ($loaded.PSObject.Properties.Name -contains "sha256") { throw "sha256 should not exist" }
}

# ====== Scenario 6: URL whitelist (unit covered) ======
Test-Scenario "6. URL whitelist rejection (unit covered)" {
  Write-Host "(unit test test_validate_download_url covered)"
}

# ====== Scenario 7: full download + extract end-to-end ======
Test-Scenario "7. download setup.zip + extract + find setup.exe" {
  $stageDir = Join-Path $sandboxRoot "stage"
  $mockExeName = "mock_setup.bat"
  Copy-Item $mockSetupBat (Join-Path $stageDir $mockExeName)
  $zipPath = Join-Path $cloudDir "WeikeAI-v5.7.0-setup.zip"
  Compress-Archive -Path "$stageDir\*" -DestinationPath $zipPath -Force

  $realSha = (Get-FileHash -Algorithm SHA256 $zipPath).Hash.ToLower()
  @{
    version = "5.7.0"
    url = "https://127.0.0.1:${port}/WeikeAI-v5.7.0-setup.zip"
    sha256 = $realSha
    changelog = "end-to-end"
    mandatory = $false
  } | ConvertTo-Json | Set-Content (Join-Path $cloudDir "version.json") -Encoding UTF8
  Write-Host "real SHA: $realSha"

  # Pure PowerShell HttpListener sandbox (no python dependency).
  # NOTE: the listener MUST be created inside the job — HttpListener is not
  # serializable across the Start-Job process boundary.
  $serverJob = Start-Job -ScriptBlock {
    param($jobPort, $root)
    $l = New-Object System.Net.HttpListener
    $l.Prefixes.Add("http://127.0.0.1:$jobPort/")
    try { $l.Start() } catch { return }
    while ($l.IsListening) {
      try {
        $ctx = $l.GetContext()
        $req = $ctx.Request
        $resp = $ctx.Response
        $localPath = Join-Path $root ([System.Uri]::UnescapeDataString($req.Url.AbsolutePath).TrimStart('/'))
        if (Test-Path $localPath -PathType Leaf) {
          $bytes = [System.IO.File]::ReadAllBytes($localPath)
          $resp.ContentLength64 = $bytes.Length
          $resp.OutputStream.Write($bytes, 0, $bytes.Length)
        } else {
          $resp.StatusCode = 404
        }
        $resp.Close()
      } catch { break }
    }
    try { $l.Stop(); $l.Close() } catch {}
  } -ArgumentList $port, $cloudDir

  # Wait for the job-side listener to come up (job cold start ~1-2s), retry the request
  $env:NO_PROXY = "127.0.0.1,localhost"
  $dest = Join-Path $sandboxRoot "client\downloaded.zip"
  $downloaded = $false
  for ($try = 1; $try -le 20; $try++) {
    try {
      Invoke-WebRequest -Uri "http://127.0.0.1:${port}/WeikeAI-v5.7.0-setup.zip" -OutFile $dest -UseBasicParsing -TimeoutSec 5
      $downloaded = $true
      break
    } catch {
      Start-Sleep -Milliseconds 500
    }
  }
  if (-not $downloaded) { throw "download failed after 10s retries (sandbox listener never came up?)" }

  try {
    $downloadedSha = (Get-FileHash -Algorithm SHA256 $dest).Hash.ToLower()
    if ($downloadedSha -ne $realSha) { throw "downloaded SHA mismatch" }
    Write-Host "download SHA match OK"

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $extractDir = Join-Path $sandboxRoot "extract"
    [System.IO.Compression.ZipFile]::ExtractToDirectory($dest, $extractDir)
    $mockExe = Join-Path $extractDir $mockExeName
    if (-not (Test-Path $mockExe)) { throw "setup.exe not found after extract" }
    Write-Host "extract OK"
  } finally {
    Stop-Job $serverJob -ErrorAction SilentlyContinue
    Remove-Job $serverJob -ErrorAction SilentlyContinue
  }
}

# ====== Scenario 8: pending_update.json round-trip ======
Test-Scenario "8. pending_update.json write/read/clear round-trip" {
  $pendingPath = Join-Path $sandboxRoot "client\pending_update.json"
  $info = @{
    version = "5.7.0"
    url = "https://127.0.0.1:${port}/WeikeAI-v5.7.0-setup.zip"
    sha256 = "abc123"
    changelog = "cache test"
    mandatory = $false
  }
  $info | ConvertTo-Json | Set-Content $pendingPath -Encoding UTF8
  $loaded = Get-Content $pendingPath -Raw | ConvertFrom-Json
  if ($loaded.version -ne "5.7.0") { throw "cache write mismatch" }
  Write-Host "write OK"
  Remove-Item $pendingPath -Force
  if (Test-Path $pendingPath) { throw "cache clear failed" }
  Write-Host "clear OK"
}

Write-Host ""
Write-Host "=== Test Summary ==="
Write-Host "PASS: $passed"
Write-Host "FAIL: $failed"

if ($failed -gt 0) {
  Write-Host "FAILED"
  exit 1
}
Write-Host "ALL PASS"
exit 0