$ErrorActionPreference = 'Continue'
$env:PATH = 'C:\msvc\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\kits\bin\10.0.22621.0\x64;C:\Users\Administrator\.cargo\bin;' + $env:PATH
$env:INCLUDE = 'C:\msvc\VC\Tools\MSVC\14.44.35207\include;C:\kits\Include\10.0.22621.0\ucrt;C:\kits\Include\10.0.22621.0\um;C:\kits\Include\10.0.22621.0\shared'
$env:LIB = 'C:\msvc\VC\Tools\MSVC\14.44.35207\lib\x64;C:\kits\Lib\10.0.22621.0\ucrt\x64;C:\kits\Lib\10.0.22621.0\um\x64'
Remove-Item Env:LIBPATH -ErrorAction SilentlyContinue

$manifestPath = 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\Cargo.toml'
$logOut = 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\cargo_release_build.out'
$logErr = 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\cargo_release_build.err'
Remove-Item $logOut, $logErr -ErrorAction SilentlyContinue
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] start cargo build --release"

$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = 'C:\Users\Administrator\.cargo\bin\cargo.exe'
$psi.WorkingDirectory = 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri'
$psi.Arguments = 'build --release --manifest-path "D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\Cargo.toml"'
$psi.UseShellExecute = $false
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$psi.CreateNoWindow = $true
$psi.StandardOutputEncoding = [System.Text.Encoding]::UTF8
$psi.StandardErrorEncoding = [System.Text.Encoding]::UTF8
$p = [System.Diagnostics.Process]::Start($psi)
Write-Host "PID=$($p.Id)"
$p.WaitForExit()
[System.IO.File]::WriteAllText($logOut, $p.StandardOutput.ReadToEnd(), [System.Text.Encoding]::UTF8)
[System.IO.File]::WriteAllText($logErr, $p.StandardError.ReadToEnd(), [System.Text.Encoding]::UTF8)
Write-Host "Done. ExitCode=$($p.ExitCode)"
Write-Host "out bytes: $((Get-Item $logOut).Length)"
Write-Host "err bytes: $((Get-Item $logErr).Length)"
Write-Host "===err last 60==="
Get-Content $logErr -Tail 60 -ErrorAction SilentlyContinue
