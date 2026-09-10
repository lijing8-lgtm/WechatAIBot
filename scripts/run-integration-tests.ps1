# 集成测试 (MSVC 链)
# 用法: powershell -NoProfile -ExecutionPolicy Bypass -File scripts/run-integration-tests.ps1
$ErrorActionPreference = "Continue"
$repo = Split-Path -Parent $PSScriptRoot
$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$outDir = Join-Path $repo "tests\last-run"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$log = Join-Path $outDir "integration-test-$stamp.log"

# MSVC 链
$msvcVer = "14.44.35207"
$msvcRoot = "C:\msvc\VC\Tools\MSVC\$msvcVer"
$sdk = "C:\kits"
$sdkVer = "10.0.22621.0"
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"
$env:PATH = "$msvcRoot\bin\Hostx64\x64;$sdk\bin\$sdkVer\x64;$env:PATH"
$env:INCLUDE = "$msvcRoot\include;$sdk\Include\$sdkVer\ucrt;$sdk\Include\$sdkVer\um;$sdk\Include\$sdkVer\shared;$sdk\Include\$sdkVer\winrt;$sdk\Include\$sdkVer\cppwinrt"
$env:LIB = "$msvcRoot\lib\x64;$sdk\Lib\$sdkVer\ucrt\x64;$sdk\Lib\$sdkVer\um\x64"
$env:WEIKEAI_TEST_MANIFEST = "1"

Set-Location (Join-Path $repo "src-tauri")
Write-Host "== cargo test --release --test ole_dragdrop_e2e (log: $log)"
cmd /c "cargo test --release --test ole_dragdrop_e2e > `"$log`" 2>&1"
$code = $LASTEXITCODE
Get-Content $log -Tail 30
Write-Host "EXIT=$code"
exit $code