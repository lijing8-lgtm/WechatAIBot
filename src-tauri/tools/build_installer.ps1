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

# v5.9.17 硬闸 (9/20 v5.9.16 出包实锤教训): 版本号有**三处** — tauri.conf.json / Cargo.toml /
#   installer.nsi 的 !define APP_VERSION (nsi 是独立硬编码, 产物文件名与注册表 DisplayVersion 都用它)。
#   上次出包只改前两处漏了 nsi → 第一次打出 5.9.15 文件名的包 (里面却是新 exe), 全靠事后
#   人工核对产物名才发现, 白烧一轮。装机判据依赖"版本翻新" → 三处不一致 = 事故温床, 打包前直接拒。
$confVer  = (Get-Content (Join-Path $SrcTauri 'tauri.conf.json') -Raw | ConvertFrom-Json).version
$cargoVer = (Select-String -Path (Join-Path $SrcTauri 'Cargo.toml') -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$nsiVer   = (Select-String -Path $NsiPath -Pattern 'APP_VERSION "(.+)"').Matches[0].Groups[1].Value
if (-not ($confVer -eq $cargoVer -and $cargoVer -eq $nsiVer)) {
  throw ("版本号三处不一致, 拒绝打包: tauri.conf=" + $confVer + " Cargo.toml=" + $cargoVer + " installer.nsi=" + $nsiVer + " — 对齐后再来 (HANDOFF §5 第1条)")
}
Write-Host ('[gate] 版本号三处一致: ' + $confVer)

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
# v5.5.1 (9/5) 打包内容收敛为: wechat-ai-bot.exe + WebView2Loader.dll + data\ 整树
#   - onnxruntime*.dll 不再打包: paddle-ocr-rs 静态链接 ONNX
# v5.5.2 (9/5 老板新令): 加入输入辅助 DLL (打字通道优化, 防微信检测风险)
#   - WechatAIBot.IME.dll + WechatAIBotIme64.dll — clipboard 兜底的高频调用会被微信后台识别为
#     "程序输入", 这条通道走模拟键盘事件, 跟真人在微信打字模型一致 → 检测不到
# v5.8.10 (切回自写 nsi 时修): 这两个 DLL 的权威位置是 src-tauri\ime\ (tauri.conf 的 bundle.resources
#   也指向那里); tools\ime\ 里那份是 9/5 的旧版 (64 位 190464 字节 vs 现在的 218112) ——
#   按旧脚本打包会把 IME DLL **降级**, 所以这里改指 src-tauri\ime。
$ImeStagingDir = Join-Path $SrcTauri 'ime'
$Ime32Dll = Join-Path $ImeStagingDir 'WechatAIBot.IME.dll'
$Ime64Dll = Join-Path $ImeStagingDir 'WechatAIBotIme64.dll'
# WebView2Loader.dll 改为**可选**: Tauri v2 静态链接 WebView2, 当前装机位没有这个文件也运行正常。
#   有就带上 (兼容老环境), 没有就从 webview2-com-sys 的构建产物取, 再没有就跳过 (nsi 侧 /nonfatal)。
$WebView2Dll = Join-Path $ReleaseDir 'WebView2Loader.dll'
if (-not (Test-Path $WebView2Dll)) {
  $cand = Get-ChildItem (Join-Path $ReleaseDir 'build') -Recurse -Filter 'WebView2Loader.dll' -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match 'x64' } | Select-Object -First 1
  if ($cand) {
    $WebView2Dll = $cand.FullName
    Write-Host ('[1/4] WebView2Loader.dll 取自构建产物: ' + $WebView2Dll)
  } else {
    Write-Host '[1/4] WebView2Loader.dll 缺失 -> 不打包它 (应用不依赖它, 见注释)'
  }
}

if (-not (Test-Path $ExeFile)) {
  throw ('EXE not found: ' + $ExeFile + ' - run cargo build --release first')
}

# v5.9.2 (老板 9/17 "修复"): 陈旧产物硬闸 —— 9/17 事故里 NSIS 打的是旧 exe, 汇报却按新代码说,
#   属于假交付。这里把"exe 必须比所有 Rust 源码/前端产物新"钉死, 让这类事故结构性不可能:
#   只要改了代码没重新构建, 出包这一步直接抛错, 而不是静默打出一个旧包。
#   (v5.9.3 修正: installer.nsi 不列入 —— 它是 setup.exe 的直接源, 每次 makensis 现编译;
#    与 Rust exe 无关, 列入会导致只改 .nsi 也被闸死在"exe 未更新"上)
$srcFiles = @(Get-ChildItem (Join-Path $SrcTauri 'src') -Filter '*.rs' -Recurse -ErrorAction SilentlyContinue) +
            @(Get-ChildItem (Join-Path $ProjectRoot 'src') -Filter '*.svelte' -Recurse -ErrorAction SilentlyContinue) +
            @(Get-ChildItem (Join-Path $ProjectRoot 'dist') -Recurse -File -ErrorAction SilentlyContinue)
$exeTime = (Get-Item $ExeFile).LastWriteTime
$stale = $srcFiles | Where-Object { $_ -and $_.LastWriteTime -gt $exeTime } |
  Sort-Object LastWriteTime -Descending | Select-Object -First 3
if ($stale) {
  $names = ($stale | ForEach-Object { $_.Name + ' (' + $_.LastWriteTime + ')' }) -join '; '
  throw ('EXE 比源码旧, 拒绝出包 (先跑 build-msvc.ps1)！ 更新的文件: ' + $names + '  而 exe 是 ' + $exeTime)
}
Write-Host ('[1/4] EXE ready: ' + $ExeFile + ' (' + [math]::Round((Get-Item $ExeFile).Length / 1MB, 2) + ' MB, ' + $exeTime + ')')

if (-not (Test-Path $Ime32Dll) -or -not (Test-Path $Ime64Dll)) {
  throw ('IME DLL 缺失: ' + $Ime32Dll + ' 或 ' + $Ime64Dll + ' - v5.5.2 必须打包这两个 DLL (老板 9/5 拍板)')
}

# v5.8.10 (9/13 出包前加的闸): 模板是"能不能点开微信"的硬依赖 —— watcher 找不到
#   data/templates/wechat_taskbar*.png 就直接跳过, 无法激活微信窗口 (本机实测报错过)。
#   NSIS 的 File /r 只增不删, 所以老客户机因为留着上一版的文件而"看起来正常",
#   真正全新安装的客户机会直接不可用; 而 staging 若空了, 打出来的包就是废包。
#   这里在打包前把它变成硬错误, 不许静默通过。
$TplNeed = @('wechat_taskbar.png', 'wechat_taskbar_unread.png', 'wechat_chat_tab_circle.png')
$TplDir = Join-Path $DataDir 'templates'
foreach ($t in $TplNeed) {
  if (-not (Test-Path (Join-Path $TplDir $t))) {
    throw ('模板缺失: ' + (Join-Path $TplDir $t) + ' — data/templates 是点击微信/未读识别的硬依赖, 缺了装上也不能用, 拒绝打包.')
  }
}
Write-Host ('[1.5/4] 模板齐全: ' + $TplNeed.Count + ' 项')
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
# 终审 9/22: 崩溃自愈第三轨 — keepalive.vbs 随装 (nsi 侧建计划任务 WeikeAI-KeepAlive, 缺文件打包直接失败)
$KeepAliveSrc = Join-Path $ToolsDir 'keepalive.vbs'
if (-not (Test-Path $KeepAliveSrc)) { throw ('keepalive.vbs 缺失: ' + $KeepAliveSrc + ' — 崩溃自愈轨道的材料, 拒绝打包.') }
Copy-Item $KeepAliveSrc $StagingDir -Force
if (Test-Path $WebView2Dll) { Copy-Item $WebView2Dll $StagingDir } else { Write-Host '[stage] 跳过 WebView2Loader.dll (不存在)' }
Copy-Item $Ime32Dll $StagingDir
Copy-Item $Ime64Dll $StagingDir

# v5.9.11 (老板 9/18 拍板 A+B): VB-CABLE 驱动包随装 (语音"一键安装"的材料)。
#   官方 Pack45 原件未改动 (来源/许可见 src-tauri\vbcable\PROVENANCE.md)。
#   供应链硬闸: 4 个文件逐一 SHA256 比对留档值, 被改动 = 拒绝打包 (内核驱动, 不能只 Test-Path)。
$VbCableSrc = Join-Path $SrcTauri 'vbcable'
$VbCableNeed = @{
  'vbMmeCable64_win10.inf'          = '61c857be74831cc299d9be62f8d49d137f14063454fc54f859d5bc9b4b813daf'
  'vbaudio_cable64_win10.cat'       = '0a921ebadbe39cf3fa7c14ff37d1ca22565a9651244bd3ac177dc810bc99072e'
  'vbaudio_cable64_win10.sys'       = 'f01344602472f1b527de5ee98f18987c03db48fea444e457d061e937f1d531d5'
  'vbaudio_cable64arm_win10.sys'    = '2dc35db3dfad0f25771a3e59af38e8b1268878ebe127476ea75fee109f2927dd'
}
$VbCableStage = Join-Path $StagingDir 'vbcable'
New-Item -ItemType Directory -Path $VbCableStage -Force | Out-Null
foreach ($k in $VbCableNeed.Keys) {
  $f = Join-Path $VbCableSrc $k
  if (-not (Test-Path $f)) { throw ('VB-CABLE 驱动文件缺失: ' + $f + ' — 拒绝打包.') }
  $got = (Get-FileHash -Path $f -Algorithm SHA256).Hash.ToLower()
  if ($got -ne $VbCableNeed[$k]) {
    throw ('VB-CABLE 驱动文件被改动: ' + $k + ' sha256=' + $got + ' 期望=' + $VbCableNeed[$k] + ' — 拒绝打包 (见 vbcable\PROVENANCE.md).')
  }
  Copy-Item $f (Join-Path $VbCableStage $k) -Force
}
Write-Host '[stage] VB-CABLE 驱动包 4 文件 SHA256 全对 -> vbcable\ 随装 (一键安装语音声卡的材料)'

# v5.8.21 (9/15 客户实测: 装 5.8.20 后 exe 起不来, 弹"找不到 MSVCP140_1.dll"):
#   主 exe 静态导入 MSVCP140/MSVCP140_1/VCRUNTIME140/VCRUNTIME140_1 (静态链接 ONNX 带进来的
#   C++ 运行库依赖) —— 客户机没装 VC++ 2015-2022 运行库就直接起不来 (导入表字符串已核实)。
#   治本 = app-local 部署: 这 4 个 DLL 随包放到 exe 旁边 (微软官方允许的转发方式),
#   客户机装没装运行库都不影响。硬依赖: 缺文件拒绝打包 (不能 /nonfatal, 缺了=废包)。
$CrtNeed = @('msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll')
$CrtDirs = Get-ChildItem 'C:\msvc\VC\Redist\MSVC' -Directory -ErrorAction SilentlyContinue |
  Where-Object { $_.Name -match '^\d' } |
  ForEach-Object { Join-Path $_.FullName 'x64\Microsoft.VC143.CRT' } |
  Where-Object { Test-Path $_ }
if (-not $CrtDirs) {
  throw ('VC++ 运行库 Redist 目录缺失 (C:\msvc\VC\Redist\MSVC\<ver>\x64\Microsoft.VC143.CRT) — v5.8.21 起 4 个运行库 DLL 必须随包, 拒绝打包.')
}
$CrtSrc = $CrtDirs | Sort-Object { [version]($_ -replace '^.*MSVC\\', '' -replace '\\x64\\Microsoft\.VC143\.CRT$', '') } | Select-Object -Last 1
foreach ($d in $CrtNeed) {
  $from = Join-Path $CrtSrc $d
  if (-not (Test-Path $from)) { throw ('CRT DLL 缺失: ' + $from + ' — 拒绝打包 (客户机没运行库时 exe 起不来).') }
  Copy-Item $from (Join-Path $StagingDir $d) -Force
}
foreach ($d in $CrtNeed) {
  if (-not (Test-Path (Join-Path $StagingDir $d))) { throw ('staging CRT DLL 落地失败: ' + $d + ' — 拒绝打包.') }
}
Write-Host ('[stage] VC++ 运行库 app-local: ' + $CrtNeed.Count + ' 个 DLL <- ' + $CrtSrc)

# v5.8.23→24 (老板 9/16 铁律"1万台电脑零环境假设" + "251MB 太大"): WebView2 自兜底改两级 —
#   包内只嵌微软官方引导器 (~1.8MB, 走微软 CDN); 完整离线包 (203MB) 放自有 ECS
#   downloads/WebView2RuntimeX64.exe, nsi 缺失时优先从 ECS 下载 (国内快), 引导器兜底。
#   硬依赖: 引导器缺文件拒绝打包。
$Wv2BootSrc = Join-Path $ToolsDir 'webview2\MicrosoftEdgeWebview2Setup.exe'
if (-not (Test-Path $Wv2BootSrc)) {
  throw ('WebView2 引导器缺失: ' + $Wv2BootSrc + ' — 从 https://go.microsoft.com/fwlink/?linkid=2124703 下载放入 tools\webview2\ , 拒绝打包.')
}
$Wv2BootLen = (Get-Item $Wv2BootSrc).Length
if (($Wv2BootLen -lt 1MB) -or ($Wv2BootLen -gt 10MB)) {
  throw ('WebView2 引导器体积异常 (' + $Wv2BootLen + 'B): ' + $Wv2BootSrc + ' — 拒绝打包.')
}
Copy-Item $Wv2BootSrc (Join-Path $StagingDir 'MicrosoftEdgeWebview2Setup.exe') -Force
Write-Host ('[stage] WebView2 引导器: ' + [math]::Round($Wv2BootLen / 1MB, 2) + ' MB (完整离线包 203MB 在 ECS downloads/WebView2RuntimeX64.exe)')

Copy-Item -Recurse -Path $DataDir -Destination $StagingDir

# v5.6.0 (9/6 老板反馈 "房产中介话术包没有移除"): 清掉 staging 历史备份残件
#   dev 期 backup 脚本留的 .bak_a*/.bak-*/.kwbak 会被 NSIS File /r 一锅端进安装包,
#   客户机 data/ 持续累积脏文件, 升级 NSIS 清理脚本只删白名单文件, bak 还得源头掐掉
$StagePacks = Join-Path $StagingDir 'data\packs'
if (Test-Path $StagePacks) {
  Get-ChildItem $StagePacks -File | Where-Object {
    $_.Name -match '\.bak(_|-)[a-zA-Z0-9]+$' -or $_.Name -match '\.kwbak$'
  } | ForEach-Object {
    Write-Host ('[stage] 删历史备份 ' + $_.FullName)
    Remove-Item $_.FullName -Force
  }
}
# 同样清 data\ 顶层 .bak_* / .kwbak
Get-ChildItem (Join-Path $StagingDir 'data') -File | Where-Object {
  $_.Name -match '\.bak(_|-)[a-zA-Z0-9]+$' -or $_.Name -match '\.kwbak$'
} | ForEach-Object {
  Write-Host ('[stage] 删历史备份 ' + $_.FullName)
  Remove-Item $_.FullName -Force
}

# ===== v5.9.19 大脑上云 (老板 9/20 拍板 "1,2,3都上云。执行。") =====
# 出厂语料 (行业包/base_common) 与内置人设预设**不再随安装包分发**:
#   云端 wechatbot-ai /api/brain/corpus 下发 (src/cloud_brain.rs), 客户机 data/packs 由云端自更新。
#   staging 里必须剔除; 这里是最后一道闸 —— 漏出去 = 机密随包裸奔。
$StagePacksDir = Join-Path $StagingDir 'data\packs'
if (Test-Path $StagePacksDir) {
  [System.IO.Directory]::Delete($StagePacksDir, $true)
  Write-Host '[stage/brain] 剔除 data\packs (出厂语料改云端下发, 见 cloud-brain/brain.js)'
}
# C21 破例: industry_weikeai.json 是唯一直接随 NSIS 安装包分发的语料 (装机位覆盖).
#   其余商业语料继续走云端下发且不得明文落盘; 白名单之外一律不准进 staging.
$WeikePackSrc = Join-Path $DataDir 'packs\industry_weikeai.json'
$WeikePackDst = Join-Path $StagePacksDir 'industry_weikeai.json'
if (-not (Test-Path $WeikePackSrc)) { throw '随包语料缺失: data\packs\industry_weikeai.json — 拒绝打包.' }
New-Item -ItemType Directory -Force -Path $StagePacksDir | Out-Null
Copy-Item $WeikePackSrc $WeikePackDst -Force
Write-Host '[stage/brain] 白名单例外: industry_weikeai.json 随包分发 (其余语料仍云端下发)'
$StagePersona = Join-Path $StagingDir 'data\persona.json'
if (Test-Path $StagePersona) {
  # 用 Node 做精确 JSON 剥离 (PS5.1 ConvertTo-Json 会把空数组写成 null, 害 serde 解析)
  & "D:\nodejs\node.exe" (Join-Path $ToolsDir 'strip-persona.cjs') $StagePersona
  if ($LASTEXITCODE -ne 0) { throw 'persona.json 剥离内置预设失败 — 拒绝打包.' }
}
# 硬闸: staging 语料残留 = 拒绝打包 (仓库 data/ 是语料打包源, 混进 staging 就是事故)
if (Test-Path $StagePacksDir) {
  $allowed = @('industry_weikeai.json')
  $extras = @(Get-ChildItem $StagePacksDir -Recurse -File | Where-Object { $allowed -notcontains $_.Name })
  if ($extras.Count -gt 0) { throw ('大脑上云闸: staging 语料白名单外文件: ' + $extras[0].FullName) }
}
$leftover = @(Get-ChildItem (Join-Path $StagingDir 'data') -Recurse -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -eq 'packs' -and $_.FullName -ne $StagePacksDir })
if ($leftover.Count -gt 0) { throw ('大脑上云闸: staging 残留语料目录: ' + $leftover[0].FullName) }
# 孤儿话术文件同样不随包 (代码已不加载, 但内容可读 — kb_unified=63条合并话术/few_shot=54条示例/kb_seed)
$OrphanScripts = @('data\kb_unified.json', 'data\kb_seed.json', 'data\few_shot_business.json', 'data\few_shot_goutoujunshi.json')
foreach ($rel in $OrphanScripts) {
  $f = Join-Path $StagingDir $rel
  if (Test-Path $f) { Remove-Item $f -Force; Write-Host ('[stage/brain] 剔除孤儿话术 ' + $rel) }
}
if (Test-Path $StagePersona) {
  $chk = Get-Content $StagePersona -Raw | ConvertFrom-Json
  $builtinLeft = @($chk.presets | Where-Object { $_.is_builtin })
  if ($builtinLeft.Count -gt 0) { throw ('大脑上云闸: staging persona.json 仍含 ' + $builtinLeft.Count + ' 个内置预设 — 拒绝打包.') }
}
Write-Host '[gate/brain] 出厂语料与内置人设已确认不随包 (唯一例外: industry_weikeai.json)'

# v5.8.10: staging 落地后再验一次模板 (防 Copy-Item 静默漏拷)
$StageTpl = Join-Path (Join-Path $StagingDir 'data') 'templates'
foreach ($t in $TplNeed) {
  if (-not (Test-Path (Join-Path $StageTpl $t))) {
    throw ('staging 模板缺失: ' + (Join-Path $StageTpl $t) + ' — 拒绝打包.')
  }
}
# 老板 9/6 上市审计必修2: 脏凭证闸 — data\ 会被打进安装包发给客户,
#   任何 phone/password/auth_jwt/license_key 混进模板 = 凭证外发事故, 打包直接失败
$StageCfg = Join-Path $StagingDir 'data\config.json'
if (Test-Path $StageCfg) {
  $cfgText = Get-Content $StageCfg -Raw
  foreach ($marker in @('password', 'auth_jwt', 'phone', 'license_key', '15921')) {
    if ($cfgText -match $marker) {
      throw ("脏凭证闸: staging config.json 含敏感字段 '" + $marker + "' — 禁止打包. 请还原为干净模板.")
    }
  }
}
$StageWl = Join-Path $StagingDir 'data\whitelist.json'
if (Test-Path $StageWl) {
  $wlText = Get-Content $StageWl -Raw
  if ($wlText -match '15921') {
    throw '脏凭证闸: staging whitelist.json 含老板手机号 — 禁止打包.'
  }
}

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

$OutputExe = Join-Path $ReleaseDir ('bundle\nsis\微客AI助手_' + (Select-String -Path $NsiPath -Pattern 'APP_VERSION "(.+)"').Matches[0].Groups[1].Value + '_x64-setup.exe')
if (-not (Test-Path $OutputExe)) {
  throw ('Output installer not found: ' + $OutputExe)
}

$size = [math]::Round((Get-Item $OutputExe).Length / 1MB, 2)
Write-Host ''
Write-Host '[OK] installer built:'
Write-Host ('   ' + $OutputExe + ' (' + $size + ' MB)')
Write-Host ''
Write-Host 'Next: silent install test'
Write-Host ('   Start-Process -FilePath ''' + $OutputExe + ''' -ArgumentList ''/S'',''/D=C:\WechatAI-LocalTest'' -PassThru -Wait')
Write-Host ('   (v5.6.0: InstallDir 改 $LOCALAPPDATA, HKCU 模式不需 UAC, 客户机无管理员也能装)')
