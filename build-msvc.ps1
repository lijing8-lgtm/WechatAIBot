# MSVC 原生链构建 (rustup gnu 默认链 ort-sys 无预编译包, 必须 msvc)
#
# ⚠ v5.9.2 (老板 9/17 拍板 "修复"): 本脚本**必须先构建前端再編譯 Rust**。
#   事故复盘: 原脚本只跑 `cargo build --release`, 而 `src-tauri/tauri.conf.json` 的
#   `beforeBuildCommand: "npm run build"` 只在 `tauri build`/`tauri dev` 时生效 ——
#   我们走裸 cargo, 于是 vite 从不执行: `dist/` 停在最后一次手工构建的时刻, 之后
#   所有 `src/App.svelte` 改动**一个字节都进不了 exe**。
#   9/17 实锤: dist 是 02:59 (内容是 5.9.0 的 Cherry/Ethan/Nofish/Jennifer 四音色),
#   App.svelte 是 08:39 (已改成 2 音色 + 弹窗修复), exe 09:30 → 老板看到的还是旧界面,
#   而汇报里说"前端已修"。这是**假交付**, 必须用硬闸堵死。
$ErrorActionPreference = "Stop"
$msvcVer = "14.44.35207"
$msvcRoot = "C:\msvc\VC\Tools\MSVC\$msvcVer"

# SDK 路径不能写死: 本机的 Windows SDK 曾从 C:\kits\Lib\<ver>\ 迁到 C:\msvc\sdk-libs\ 的
#   "include 与 lib 分开放"布局, 写死旧路径的症状是 cargo 编译到第一个 build script 就
#   LNK1181 打不开 kernel32.lib (v5.9.59 出包实锤)。按候选表探测 kernel32.lib, 找不到立刻
#   报清楚, 不让它跑到链接器才炸。
$sdkCandidates = @(
  @{ Name = "sdk-libs 26100"; Bin = "C:\msvc\sdk-libs\all\c\bin\10.0.26100.0\x64";
     Inc = "C:\msvc\sdk-libs\all\c\Include\10.0.26100.0";
     LibUm = "C:\msvc\sdk-libs\x64\c\um\x64"; LibUcrt = "C:\msvc\sdk-libs\x64\c\ucrt\x64" },
  @{ Name = "kits 22621"; Bin = "C:\kits\bin\10.0.22621.0\x64";
     Inc = "C:\kits\Include\10.0.22621.0";
     LibUm = "C:\kits\Lib\10.0.22621.0\um\x64"; LibUcrt = "C:\kits\Lib\10.0.22621.0\ucrt\x64" }
)
$sdkPick = $null
foreach ($cand in $sdkCandidates) {
  if (Test-Path (Join-Path $cand.LibUm "kernel32.lib")) { $sdkPick = $cand; break }
}
if (-not $sdkPick) {
  throw ("找不到可用的 Windows SDK (试过: {0}) — 链接器会因 kernel32.lib 失败" -f `
    (($sdkCandidates | ForEach-Object { $_.LibUm }) -join ", "))
}
Write-Host ("[sdk] 使用 {0}: {1}" -f $sdkPick.Name, $sdkPick.Inc)

# ---- 前端构建 (npm 不在 PATH, 用绝对 node) ----
$ProjectRoot = "D:\minimax_backup\workspace\WechatAIBot-Rust"
$NodeExe = "D:\nodejs\node.exe"
$ViteJs  = Join-Path $ProjectRoot "node_modules\vite\bin\vite.js"
$DistJs  = Join-Path $ProjectRoot "dist\assets"
$AppSvelte = Join-Path $ProjectRoot "src\App.svelte"

if (-not (Test-Path $NodeExe)) { throw "找不到 node.exe: $NodeExe" }
if (-not (Test-Path $ViteJs))  { throw "找不到 vite: $ViteJs (先 npm install)" }

Write-Host "[frontend] 构建前端 (vite build)..."
# PS5.1 陷阱: EAP=Stop 下原生程序写 stderr (vite 的 a11y 警告) 会把脚本当错误直接停掉
#   (9/19 打包实锤) —— 与下面 cargo 同款走 cmd /c 全量重定向, 看退出码不看 stderr。
# cwd 陷阱 (同日第二实锤): vite 的入口是 index.html (项目根), 从别处调本脚本时 cwd
#   不对 → "Could not resolve entry module" —— 必须 Set-Location 钉死再跑。
Set-Location $ProjectRoot
cmd /c "`"$NodeExe`" `"$ViteJs`" build > build_msvc_frontend.log 2>&1"
if ($LASTEXITCODE -ne 0) {
  Get-Content build_msvc_frontend.log -Tail 10
  throw "前端构建失败 (vite build exit=$LASTEXITCODE) — 拒绝继续出包"
}

# ---- 硬闸: dist 产物必须比全部前端源码新 ----
#   为什么必须查: 上面那条命令只要没报错就会往下走, 但如果有人把 vite build 注释掉/
#   路径写错, dist 还是旧的 —— 光看退出码看不出来。用时间戳把"前端确实重新构建了"钉死。
#   终审 9/22 修正口径: 原来只比 App.svelte, 改 src/ 下别的文件 (独立 css/js/index.html)
#   不重建时无闸报警 —— 基准改为 src/ 全树 + index.html 的最新 mtime。
$frontSrc = @(Get-ChildItem (Join-Path $ProjectRoot "src") -Recurse -File -ErrorAction SilentlyContinue)
$idxHtml = Join-Path $ProjectRoot "index.html"
if (Test-Path $idxHtml) { $frontSrc += Get-Item $idxHtml }
$srcTime = ($frontSrc | Sort-Object LastWriteTime -Descending | Select-Object -First 1).LastWriteTime
$srcNewestName = ($frontSrc | Sort-Object LastWriteTime -Descending | Select-Object -First 1).Name
if (-not $srcTime) { throw "src/ 下没有前端源码? 基准取不到, 拒绝继续" }
$newestDist = Get-ChildItem $DistJs -Filter "*.js" -ErrorAction SilentlyContinue |
  Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $newestDist) { throw "dist\assets 下没有 .js 产物 — 前端构建没生效" }
if ($newestDist.LastWriteTime -lt $srcTime) {
  throw ("前端产物比源码旧, 拒绝出包！`n  {0} : {1}`n  dist/{2} : {3}`n" -f `
    $srcNewestName, $srcTime, $newestDist.Name, $newestDist.LastWriteTime)
}
Write-Host ("[frontend] OK: {0} ({1}) 新于 {2} ({3})" -f `
  $newestDist.Name, $newestDist.LastWriteTime, $srcNewestName, $srcTime)

# ---- Rust 构建 ----
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"
$env:PATH = "$msvcRoot\bin\Hostx64\x64;$($sdkPick.Bin);$env:PATH"
$env:INCLUDE = "$msvcRoot\include;$($sdkPick.Inc)\ucrt;$($sdkPick.Inc)\um;$($sdkPick.Inc)\shared;$($sdkPick.Inc)\winrt;$($sdkPick.Inc)\cppwinrt"
$env:LIB = "$msvcRoot\lib\x64;$($sdkPick.LibUcrt);$($sdkPick.LibUm)"

Set-Location (Join-Path $ProjectRoot "src-tauri")
cmd /c "cargo build --release > build_msvc.log 2>&1"
$code = $LASTEXITCODE
Get-Content build_msvc.log -Tail 5
Write-Host "EXIT=$code"
exit $code
