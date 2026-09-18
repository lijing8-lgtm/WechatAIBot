# 5.7.5 热更 zip 三重校验 (纯校验, 不建 zip —— 建 zip 用 make-zip.cjs 保证 0x800 EFS)
# 用法: powershell -File zip-575.ps1 -Installer <安装包路径> -Zip <已存在的zip路径>
# 铁律 (updater.rs:175):
#   1. zip 内层文件名必须 = 微客AI助手_setup.exe
#   2. 条目必须带 UTF-8 EFS 位 (gpFlag & 0x800), 否则中文名解压乱码→updater 找不到 setup.exe
#   3. 解压内容 SHA256 必须 == 安装包 SHA256 (载荷字节一致)
param(
  [Parameter(Mandatory=$true)][string]$Installer,
  [Parameter(Mandatory=$true)][string]$Zip
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$Installer = (Resolve-Path $Installer).Path
$OutZipFull = [System.IO.Path]::GetFullPath($Zip)
$instHash = (Get-FileHash -Algorithm SHA256 $Installer).Hash.ToLower()
Write-Host "安装包 SHA256 = $instHash  size=$((Get-Item $Installer).Length)"
if (-not (Test-Path $OutZipFull)) { throw "zip 不存在: $OutZipFull (先跑 make-zip.cjs)" }
Write-Host "zip = $OutZipFull  size=$((Get-Item $OutZipFull).Length)"

# --- 校验 1: 条目名 ---
$zr = [System.IO.Compression.ZipFile]::OpenRead($OutZipFull)
try {
  $names = $zr.Entries | ForEach-Object { $_.FullName }
  $okName = ($names -join ",") -eq "微客AI助手_setup.exe"
  Write-Host ("[1] 条目名 = [{0}]  =>  {1}" -f ($names -join ","), $(if($okName){"PASS"}else{"FAIL"}))
} finally { $zr.Dispose() }

# --- 校验 2: EFS 位 (解析中央目录 gpFlag) ---
$bytes = [System.IO.File]::ReadAllBytes($OutZipFull)
# 中央目录头 PK\x01\x02 结构: sig(4) verNeeded(2) gpFlag(2) method(2) ...
#   => gpFlag 在签名后 offset 8; 历史上这里写的是 +6, 读到的是"解压所需版本"(0x0014),
#      于是每次发布都假报 FAIL (9/18 独立复核实锤: 真实 gpFlag=0x0800)。
#   ⚠另外本机 PS5 的 `[byte] -shl 8` 会算成 0 (实测 b[i+9]=8 但 (8 -shl 8)=0),
#     必须用 [BitConverter]::ToUInt16 按小端整读, 手写位移在这里不可信。
$efs = $false
for ($i=0; $i -lt $bytes.Length-4; $i++) {
  if ($bytes[$i] -eq 0x50 -and $bytes[$i+1] -eq 0x4b -and $bytes[$i+2] -eq 0x01 -and $bytes[$i+3] -eq 0x02) {
    $verNeeded = [System.BitConverter]::ToUInt16($bytes, $i+4)
    $flag = [System.BitConverter]::ToUInt16($bytes, $i+8)
    if (($flag -band 0x800) -ne 0) { $efs = $true }
    Write-Host ("    中央目录 gpFlag=0x{0:X4} (bit11 UTF-8={1}), verNeeded=0x{2:X4}" -f $flag, (($flag -band 0x800) -ne 0), $verNeeded)
    break
  }
}
Write-Host ("[2] UTF-8 EFS 位 (0x800)  =>  {0}" -f $(if($efs){"PASS"}else{"FAIL"}))

# --- 校验 3: 解压内容 SHA == 安装包 SHA ---
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("weikeai_zipchk_" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
try {
  [System.IO.Compression.ZipFile]::ExtractToDirectory($OutZipFull, $tmp)
  $extracted = Get-ChildItem $tmp | Select-Object -First 1
  $exHash = (Get-FileHash -Algorithm SHA256 $extracted.FullName).Hash.ToLower()
  $okContent = ($exHash -eq $instHash)
  Write-Host ("[3] 解压内容 SHA = {0}  安装包 SHA = {1}  =>  {2}" -f $exHash.Substring(0,8), $instHash.Substring(0,8), $(if($okContent){"PASS"}else{"FAIL"}))
} finally { Remove-Item $tmp -Recurse -Force }

$allpass = $okName -and $efs -and $okContent
Write-Host ("=== ZIP 三重校验: {0} ===" -f $(if($allpass){"ALL PASS"}else{"FAIL"}))
exit $(if($allpass){0}else{1})
