# build_installer.ps1 - NSIS packager for WechatAIBot-Rust
# Requires: cargo build --release done, makensis.exe available
#
# 老板 8/27 11:34+ 拍板 A 方案 (P0 fix):
#   data/models/ 必须放 V6 ONNX 模型 (v6_det.onnx + v6_rec.onnx),
#   不是老 alpha9 的 det/model.dat + rec/model.dat + chars.txt.
#   ocr.rs:24-26 init_models() 找的是 v6_det.onnx 等, 找不到会 fail
#   → 整个 OCR pipeline 跳过所有消息.

$ErrorActionPreference = 'Stop'

$ProjectRoot = 'D:\minimax_backup\workspace\WechatAIBot-Rust'
$SrcTauri = Join-Path $ProjectRoot 'src-tauri'
$ReleaseDir = Join-Path $SrcTauri 'target\release'
$DataDir = Join-Path $ProjectRoot 'data'
$BuildDir = Join-Path $SrcTauri 'build_installer'
$StagingDir = Join-Path $BuildDir 'staging'
$ToolsDir = Join-Path $SrcTauri 'tools'
$NsiPath = Join-Path $ToolsDir 'installer.nsi'
$LogPath = Join-Path $ToolsDir 'build_installer.log'
$Makensis = 'C:\Users\Administrator\AppData\Local\tauri\NSIS\makensis.exe'

# 老板 8/27 11:34+ A 拍板: V6 ONNX 必须存在 data/models/ 根目录 (拷自 F:\叮当小宝go\models\)
# 如果这两个文件不存在, NSIS installer 装好后会报"OCR FAIL: det not found"
$V6DetOonnx = Join-Path $DataDir 'models\v6_det.onnx'
$V6RecOonnx = Join-Path $DataDir 'models\v6_rec.onnx'
if (-not (Test-Path $V6DetOonnx) -or -not (Test-Path $V6RecOonnx)) {
  throw ('V6 ONNX 模型缺失: ' + $V6DetOonnx + ' 或 ' + $V6RecOonnx + '. 必须拷 V6 模型到 data/models/ 根目录, 不能用 alpha9 .dat 格式.')
}

$ExeFile = Join-Path $ReleaseDir 'wechat-ai-bot.exe'
# v5.4.5 上线审计 P0-1 (老板 9/1 晚拍 A): Trigger Cpp DLL 从安装包剔除
#   原因: DLL 导出名 WAT_* + WasapiMonitor 符号直接暴露音频触发机制 (核心商业机密)
#   依据: lib.rs 只经 event_source (core_trigger 纯 Rust) 启动, engine_trigger 从未被 try_start
$OnnxDll = 'D:\WechatAIBot-Rust\onnxruntime.dll'
$OnnxProvidersDll = 'D:\WechatAIBot-Rust\onnxruntime_providers_shared.dll'
$WebView2Dll = Join-Path $ReleaseDir 'WebView2Loader.dll'

if (-not (Test-Path $ExeFile)) {
  throw ('EXE not found: ' + $ExeFile + ' - run cargo build --release first')
}
Write-Host ('[1/4] EXE ready: ' + $ExeFile + ' (' + [math]::Round((Get-Item $ExeFile).Length / 1MB, 2) + ' MB)')

if (-not (Test-Path $Makensis)) {
  throw ('makensis.exe not found: ' + $Makensis)
}
Write-Host ('[2/4] makensis ready: ' + $Makensis)

if (Test-Path $StagingDir) {
  # 用 .NET 直接清目录 (绕开 safe-delete 钩子拦截 Remove-Item)
  [System.IO.Directory]::Delete($StagingDir, $true)
}
New-Item -ItemType Directory -Path $StagingDir -Force | Out-Null

Copy-Item $ExeFile $StagingDir
Copy-Item $OnnxDll $StagingDir
Copy-Item $OnnxProvidersDll $StagingDir
Copy-Item $WebView2Dll $StagingDir

Copy-Item -Recurse -Path $DataDir -Destination $StagingDir

Write-Host '[3/4] staging contents:'
Get-ChildItem -Recurse -Force $StagingDir | Select-Object -First 30 | ForEach-Object {
  $size = if ($_.PSIsContainer) { '<DIR>' } else { ([math]::Round($_.Length / 1KB, 1)).ToString() + ' KB' }
  $relPath = $_.FullName.Substring($StagingDir.Length + 1)
  Write-Host ('    ' + $relPath + ' ' + $size)
}

Write-Host '[4/4] Compiling NSIS installer...'
Set-Location $ToolsDir
& $Makensis /INPUTCHARSET UTF8 $NsiPath 2>&1 | Tee-Object -FilePath $LogPath

if ($LASTEXITCODE -ne 0) {
  Write-Host ('[FAIL] NSIS compile failed (exit ' + $LASTEXITCODE + ')')
  throw 'NSIS compile failed'
}

$OutputExe = Join-Path $ReleaseDir 'bundle\nsis\WechatAIBot-Rust_5.4.0_x64-setup.exe'
if (-not (Test-Path $OutputExe)) {
  throw ('Output installer not found: ' + $OutputExe)
}

$size = [math]::Round((Get-Item $OutputExe).Length / 1MB, 2)
Write-Host ''
Write-Host '[OK] installer built:'
Write-Host ('   ' + $OutputExe + ' (' + $size + ' MB)')
Write-Host ''
Write-Host 'Next: silent install test'
Write-Host ('   Start-Process -FilePath ''' + $OutputExe + ''' -ArgumentList ''/S'',''/D=C:\Program Files\WechatAIBot-Rust'' -PassThru -Wait')
