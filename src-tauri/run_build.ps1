$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$env:PATH = 'C:\msvc\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\kits\bin\10.0.22621.0\x64;C:\Users\Administrator\.cargo\bin;' + $env:PATH
$env:INCLUDE = 'C:\msvc\VC\Tools\MSVC\14.44.35207\include;C:\kits\Include\10.0.22621.0\ucrt;C:\kits\Include\10.0.22621.0\um;C:\kits\Include\10.0.22621.0\shared'
$env:LIB = 'C:\msvc\VC\Tools\MSVC\14.44.35207\lib\x64;C:\kits\Lib\10.0.22621.0\ucrt\x64;C:\kits\Lib\10.0.22621.0\um\x64'
Remove-Item Env:LIBPATH -ErrorAction SilentlyContinue
Set-Location 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri'
$logOut = 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\build_v540_full.out'
$logErr = 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\build_v540_full.err'
Remove-Item $logOut, $logErr -ErrorAction SilentlyContinue
Write-Host "[$(Get-Date -Format 'HH:mm:ss')] start cargo tauri build (Start-Process, file redirect, foreground wait)"
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = 'cargo.exe'
$psi.WorkingDirectory = 'D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri'
$psi.Arguments = 'tauri build --bundles nsis --verbose'
$psi.UseShellExecute = $false
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$psi.EnvironmentVariables['PATH'] = $env:PATH
$psi.EnvironmentVariables['INCLUDE'] = $env:INCLUDE
$psi.EnvironmentVariables['LIB'] = $env:LIB
$psi.EnvironmentVariables.Remove('LIBPATH') | Out-Null
$p = [System.Diagnostics.Process]::Start($psi)
Write-Host "PID=$($p.Id)"
$sOut = New-Object System.IO.StreamWriter($logOut, $false, [System.Text.Encoding]::UTF8)
$sErr = New-Object System.IO.StreamWriter($logErr, $false, [System.Text.Encoding]::UTF8)
while (-not $p.HasExited) {
    Start-Sleep -Milliseconds 500
    while ($p.StandardOutput.Peek() -ne -1) { $sOut.WriteLine($p.StandardOutput.ReadLine()) }
    while ($p.StandardError.Peek() -ne -1) { $sErr.WriteLine($p.StandardError.ReadLine()) }
}
$p.WaitForExit()
while ($p.StandardOutput.Peek() -ne -1) { $sOut.WriteLine($p.StandardOutput.ReadLine()) }
while ($p.StandardError.Peek() -ne -1) { $sErr.WriteLine($p.StandardError.ReadLine()) }
$sOut.Flush(); $sOut.Close(); $sErr.Flush(); $sErr.Close()
Write-Host "Done. ExitCode=$($p.ExitCode)"
Write-Host "out bytes: $((Get-Item $logOut).Length)"
Write-Host "err bytes: $((Get-Item $logErr).Length)"
Write-Host "===err last 80==="
Get-Content $logErr -Tail 80 -ErrorAction SilentlyContinue
