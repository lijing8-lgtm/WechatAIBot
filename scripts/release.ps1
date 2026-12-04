# release.ps1 - 终审 9/22 收口: 一条命令出包/装机/发版, 版本号只从 Cargo.toml 读一次贯穿全程。
# 取代每版手抄 install-59xx/deploy-v59xx/gen-version-json-59xx 克隆链 (106 个一次性脚本的坑源)。
#
# 用法 (按需组合开关):
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 -Tests -Build -Zip
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 -Install
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 -Deploy -Changelog "v5.9.21 更新：...(对外中文, 禁内部术语/英文)"
#   回滚 (目标 ≤ 线上):  -Deploy -Rollback -Changelog "..."
# 任何一步失败立即停, 前面已过的闸不会白过 (幂等可重入)。
param(
  [switch]$Tests,
  [switch]$Build,
  [switch]$Zip,
  [switch]$Install,
  [switch]$Deploy,
  [string]$Changelog = "",
  [switch]$Rollback
)
$ErrorActionPreference = "Stop"
$ProjectRoot = "D:\minimax_backup\workspace\WechatAIBot-Rust"
Set-Location $ProjectRoot
$Node = "D:\nodejs\node.exe"
$PS = "powershell"

# ---- 版本号单源: Cargo.toml ----
$Ver = (Select-String -Path (Join-Path $ProjectRoot "src-tauri\Cargo.toml") -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$Exe    = Join-Path $ProjectRoot "src-tauri\target\release\wechat-ai-bot.exe"
$Setup  = Join-Path $ProjectRoot ("src-tauri\target\release\bundle\nsis\微客AI助手_" + $Ver + "_x64-setup.exe")
$ZipOut = Join-Path $ProjectRoot ("release_artifacts\WeikeAI-v" + $Ver + "-setup.zip")
$Target = "$env:LOCALAPPDATA\微客AI助手\wechat-ai-bot.exe"
$Key = "$env:USERPROFILE\.ssh\dingdang_ecs.pem"
# D组 SSH 固定指纹 (老板审计 D 项): 换掉 StrictHostKeyChecking=no, 用仓库内固定主机公钥。
#   取指纹: ssh-keygen -lf scripts\server_known_hosts
#   主机重装/换密钥时才需要更新此文件 (否则发版机会拒绝连接 = 故意的)。
$KH = Join-Path $ProjectRoot "scripts\server_known_hosts"
$Ecs = "root@59.110.222.241"
Write-Host ("== release: v" + $Ver + " (单源 Cargo.toml)")

function Run-Step([string]$cmd) {
  Write-Host ("-- " + $cmd)
  cmd /c $cmd
  if ($LASTEXITCODE -ne 0) { throw ("步骤失败 (exit " + $LASTEXITCODE + "): " + $cmd) }
}

# ---- 绑定闸: 广告版本 = 包内真实版本 (终审 P1) ----
#   三处版本闸只保证"内部一致", 不保证"真的升了版"。这里拿产物 exe 的 FileVersion
#   与 Cargo.toml 对表 — 全漏 bump 时 exe 是旧版, 在这里就拦下。
#   ⚠ 时机: 只能在 -Build 之后查 (构建前查的是旧产物, 必误报 — 首跑 1 分钟就踩了)。
#   实施位置: Build 块尾 + Install/Deploy 块头 (无 -Build 的直装/直发也要查)。
function Assert-Binding([string]$ver, [string]$exe) {
  if (-not (Test-Path $exe)) { throw ("产物不存在: " + $exe + " (先构建)") }
  $fv = (Get-Item $exe).VersionInfo.FileVersion
  if ($fv -ne $ver) {
    throw ("绑定闸失败: exe FileVersion=" + $fv + " 而 Cargo.toml=" + $ver + " — 版本没 bump 或产物陈旧, 拒绝继续")
  }
  Write-Host ("[gate] 绑定闸 OK: exe FileVersion = Cargo.toml = " + $ver)
}

if ($Tests) {
  Run-Step ("powershell -NoProfile -ExecutionPolicy Bypass -File scripts\run-tests.ps1")
  & $Node scripts\check-log-levels.cjs
}

if ($Build) {
  # 9/28 审计 P0-2 硬闸: 版本号四处一致 (含 build_installer 没查的 Cargo.lock), 不一致禁打包
  Run-Step ("$Node scripts\verify-version-sync.cjs")
  Run-Step ("powershell -NoProfile -ExecutionPolicy Bypass -File build-msvc.ps1")
  Run-Step ("powershell -NoProfile -ExecutionPolicy Bypass -File src-tauri\tools\build_installer.ps1")
  if (-not (Test-Path $Setup)) { throw ("安装包没落位: " + $Setup) }
  Assert-Binding $Ver $Exe
  Write-Host ("[build] setup OK: " + $Setup + " (" + [math]::Round((Get-Item $Setup).Length/1MB,2) + " MB)")
}

if ($Zip) {
  if (-not (Test-Path $Setup)) { throw ("安装包不存在: " + $Setup + " (先 -Build)") }
  & $Node make-zip.cjs $Setup $ZipOut
  if ($LASTEXITCODE -ne 0) { throw "make-zip 失败" }
  & $Node verify-zip.cjs $Setup $ZipOut
  if ($LASTEXITCODE -ne 0) { throw "verify-zip 失败" }
  Write-Host ("[zip] OK: " + $ZipOut)
}

if ($Install) {
  Assert-Binding $Ver $Exe
  # 装机判据 = FileVersion 翻新 + SHA256 逐字节终验 (install-5920 同款逻辑, 版本参数化)
  $refSha = (Get-FileHash $Exe -Algorithm SHA256).Hash.ToLower()
  Write-Host ("[install] 基准SHA(构建产物) = " + $refSha)
  $reg = (Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*","HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*","HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*" -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -like "*微客AI*" } | Select-Object -First 1).InstallLocation
  if ($reg -and ($reg -notlike "*微客AI助手*")) { throw ("注册表 InstallLocation 异常 (会被劫持): " + $reg + " — 先清残留再装") }
  # 9/28 真机修 (v2): KeepAlive 每 5min 扫, 判据「进程没了 + run-state clean=0」→ 强杀必留 clean=0,
  #   它在"杀进程→NSIS 拷贝"窗口把旧 exe 拉回锁文件 → NSIS /S 覆盖不动静默跳过 → 装机位停旧 SHA。
  #   ⚠ 不能靠 schtasks /change 停任务: 非提权 shell 报「拒绝访问」(9/28 实测, EAP=Stop 下还会炸脚本)。
  #   根治 = 杀进程**前**先写 clean=1 → 判据②从源头不成立, KeepAlive 自己不会拉回;
  #   app 只在启动写 clean=0/优雅退出写 clean=1, 强杀不改文件, 所以预写的 clean=1 能存活整个装机窗口。
  $state = Join-Path (Split-Path $Target) "data\run-state.txt"
  if (Test-Path $state) { (Get-Content $state -Raw) -replace 'clean=0', 'clean=1' | Set-Content $state -Encoding UTF8 }
  try {
    Get-Process wechat-ai-bot -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Seconds 2
    # 9/28 15:59 装机超时定案: 进程退出后 exe 句柄释放有延迟 (防病毒扫映像/内存解映射),
    #   sleep 2 不够时 NSIS File 静默失败 → 装机位停旧 SHA。正道 = 独占写权探测轮询,
    #   文件真能打开才起 setup (16:06 手跑同流程实锤: 探测过 = 拷贝必成)。
    $free = $false
    for ($t = 0; $t -lt 15; $t++) {
      try {
        $fs = [System.IO.File]::Open($Target, 'Open', 'ReadWrite', 'None')
        $fs.Close(); $free = $true; break
      } catch { Start-Sleep -Seconds 1 }
    }
    if (-not $free) { throw "目标 exe 15s 内始终被占用, 放弃装机 (查谁锁了 $Target)" }
    Write-Host "[install] 写权探测通过, 开始拷贝"
    # 9/28 审计收编: 此处原有第二轮写权轮询 (15x2s) — 与上面的 $free 探测同判据, 第一段过了
    #   第二段第 0 轮恒 break, 纯冗余 (9/28 两次修装机超时层层叠进留下的修丁), 已删。
    # NSIS /S 自启的 app 是 setup 子进程, -Wait 会挂死在 setup 不退出 (9/28 实锤)。
    #   改后台起 + 轮询装机位 SHA 判完成 (SHA 命中即拷贝已成, 不依赖 setup 进程退出)。
    Start-Process -FilePath $Setup -ArgumentList '/S' | Out-Null
    $ok = $false
    for ($i = 0; $i -lt 90; $i++) {
      Start-Sleep -Seconds 2
      if (Test-Path $Target) {
        $fv = (Get-Item $Target).VersionInfo.FileVersion
        if ($fv -like ($Ver + "*")) {
          $sha = (Get-FileHash $Target -Algorithm SHA256).Hash.ToLower()
          if ($sha -eq $refSha) { Write-Host ("  [" + (2*$i+2) + "s] FileVersion=" + $fv + " SHA 匹配"); $ok = $true; break }
          Write-Host ("  [" + (2*$i+2) + "s] 版本已翻, SHA 未就位, 继续等")
        }
      }
    }
    if (-not $ok) { throw ("装机超时: 180s 未达成 版本=" + $Ver + "+SHA匹配") }
    # 装机后必查进程 FileVersion (铁律) + 强制重启 (9/22 事故修):
    #   NSIS 静默路径 ExecShell 自启的实例 **webview 输入可能是死的** — 界面渲染正常但
    #   所有点击无效 (老板 "点开始运行没反应", 复现实锤: 侧栏导航都不动、后端零日志)。
    #   杀掉 NSIS 拉起的实例, 直接重新拉起一次, 输入即恢复正常。
    Start-Sleep -Seconds 3
    Get-Process wechat-ai-bot -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Seconds 2
    $appDir = Split-Path $Target
    Start-Process -FilePath $Target -WorkingDirectory $appDir | Out-Null
    Start-Sleep -Seconds 6
    $p = Get-Process wechat-ai-bot -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($p) { Write-Host ("[install] 已重启, 进程 FileVersion=" + $p.MainModule.FileVersionInfo.FileVersion + " (PID=" + $p.Id + ")") }
    else { Write-Host "[install] 警告: 重启后进程未在跑, 请手动启动" }
    Write-Host "[install] OK"
  } finally {
    # 9/28 审计 P1-5 回收: 旧 finally 的 schtasks /change /enable 是空转 —— v2 起从不
    #   disable 任务 (非提权报拒绝访问), 防复活全靠上面的 clean=1 预写, 无状态可恢复。
    Write-Host "[install] 装机块收工 (KeepAlive 从未被停, clean=1 预写已防复活)"
  }
}

if ($Deploy) {
  Assert-Binding $Ver $Exe
  if (-not $Changelog.Trim()) { throw "发版必须给 -Changelog (对外中文话术, 禁内部术语/英文)" }
  if (-not (Test-Path $ZipOut)) { throw ("zip 不存在: " + $ZipOut + " (先 -Zip)") }
  # 方向闸 (云端侧): 线上版本必须比目标旧, 否则视为误发/回滚
  $liveJson = Invoke-RestMethod -Uri ("https://dingdang.asia/microai/version.json?t=" + (Get-Random))
  $live = [version]($liveJson.version)
  $goal = [version]$Ver
  if ($goal -le $live -and -not $Rollback) {
    throw ("线上已是 " + $live + ", 目标 " + $Ver + " 不比线上新 — 误发或需要回滚? 回滚请显式加 -Rollback")
  }
  if ($goal -gt $live -and $Rollback) { throw ("目标 " + $Ver + " 比线上 " + $live + " 新, 不需要 -Rollback (去掉它)") }
  $zipName = Split-Path $ZipOut -Leaf
  $sha = (Get-FileHash $ZipOut -Algorithm SHA256).Hash.ToLower()
  Write-Host ("[deploy] 本地 zip sha = " + $sha)
  scp -i $Key -o StrictHostKeyChecking=yes -o UserKnownHostsFile=$KH -o GlobalKnownHostsFile=NUL $ZipOut ("${ecs}:/var/www/dingdang.asia/microai/downloads/" + $zipName + ".new") | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "zip 上传失败" }
  ssh -i $Key -o StrictHostKeyChecking=yes -o UserKnownHostsFile=$KH -o GlobalKnownHostsFile=NUL $ecs ("cd /var/www/dingdang.asia/microai/downloads && echo '" + $sha + "  " + $zipName + ".new' | sha256sum -c - && mv " + $zipName + ".new " + $zipName + " && ls -la " + $zipName)
  if ($LASTEXITCODE -ne 0) { throw "云端 SHA 校验失败" }
  & $Node scripts\gen-version-json.cjs $Changelog
  if ($LASTEXITCODE -ne 0) { throw "version.json 生成失败" }
  # D组 Ed25519 签名 (老板 9/22 拍板"先做"): 给 version.json 的 sha256 加签, 客户端验签 fail-closed。
  #   旧客户端 serde 默认忽略未知 sig 字段 -> 万台存量机器零影响; 签名/验签任一步失败 = 抛, 停在上传之前。
  Run-Step ("powershell -NoProfile -ExecutionPolicy Bypass -File scripts\add-update-sig.ps1")
  # 上传前兜底断言: 没签上不许 scp (防未来重排步骤把签名步骤弄丢)
  $sigNow = $null
  try { $sigNow = (Get-Content release-artifacts\version.json -Raw -Encoding UTF8 | ConvertFrom-Json).sig } catch { }
  if (-not $sigNow) { throw "version.json 缺 sig 字段 — 拒绝上传未签名清单" }
  & $Node scripts\site-replace.cjs
  if ($LASTEXITCODE -ne 0) { throw "官网版本替换失败" }
  scp -i $Key -o StrictHostKeyChecking=yes -o UserKnownHostsFile=$KH -o GlobalKnownHostsFile=NUL release-artifacts\version.json "${ecs}:/var/www/dingdang.asia/microai/version.json" | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "version.json 上传失败" }
  scp -i $Key -o StrictHostKeyChecking=yes -o UserKnownHostsFile=$KH -o GlobalKnownHostsFile=NUL website\index.html "${ecs}:/var/www/dingdang.asia/microai/index.html" | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "index.html 上传失败" }
  # ── 2026-12-05 根治「公开站落后发版」──
  #   客户看的页面在 weike.dingdang.asia (/var/www/weike.dingdang.asia/)，而上面这步传的是
  #   /microai/ —— 该路径除 version.json 与 downloads 外一律 301 跳 weike，客户根本看不到，
  #   12-05 实锤公开站停在 v5.9.74 落后 8 版（新客下载到旧包）。
  #   weike 根是「域名改写分支」(canonical/og/JSON-LD 指向 weike 域 + ECS 独有内容)，
  #   整文件覆盖会丢这些 → 用 sync-public-site.cjs 在 ECS 上原地幂等替换版本号/下载链/SHA。
  #   同时把安装包拷一份到 weike 根 downloads（公开站下载链指向那里），并回读核验。
  scp -i $Key -o StrictHostKeyChecking=yes -o UserKnownHostsFile=$KH -o GlobalKnownHostsFile=NUL scripts\sync-public-site.cjs "${ecs}:/tmp/sync-public-site.cjs" | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "sync-public-site.cjs 上传失败" }
  # 更新说明要与页面 <p> 同行, 换行会破坏 HTML → 压成单行再传
  $changelogOneLine = ($Changelog -replace "`r?`n", " ")
  ssh -i $Key -o StrictHostKeyChecking=yes -o UserKnownHostsFile=$KH -o GlobalKnownHostsFile=NUL $ecs ("cp /var/www/dingdang.asia/microai/downloads/" + $zipName + " /var/www/weike.dingdang.asia/downloads/" + $zipName + " && node /tmp/sync-public-site.cjs /var/www/weike.dingdang.asia " + $Ver + " " + $sha + " '" + $changelogOneLine + "'")
  if ($LASTEXITCODE -ne 0) { throw "公开站 (weike) 同步失败" }
  $pubHtml = Invoke-WebRequest -Uri ("https://weike.dingdang.asia/?t=" + (Get-Random)) -UseBasicParsing
  if ($pubHtml.Content -notmatch [regex]::Escape("v" + $Ver + " 安装包")) { throw ("公开站核验失败: weike 首页未出现 v" + $Ver) }
  if ($pubHtml.Content -notmatch [regex]::Escape("WeikeAI-v" + $Ver + "-setup.zip")) { throw ("公开站核验失败: weike 首页下载链未指向 v" + $Ver) }
  Write-Host ("[deploy] 公开站已同步 v" + $Ver + " (weike.dingdang.asia 首页 + 下载链)")
  # 部署后联检: 云端 version.json 已指新版 + 下载头 200
  $live2 = Invoke-RestMethod -Uri ("https://dingdang.asia/microai/version.json?t=" + (Get-Random))
  if ($live2.version -ne $Ver) { throw ("部署后核验失败: 云端 version=" + $live2.version + " 期望 " + $Ver) }
  Write-Host ("[deploy] OK: 云端已指 v" + $Ver + " (客户机横幅/定时检查将自动触达)")
}
Write-Host ("RELEASE-DONE v" + $Ver)
