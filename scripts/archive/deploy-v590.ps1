// M4 上传部署: zip + version.json + 官网 (顺序纪律: 先 zip→远端sha对账→再推页面)
// 用法: powershell -File deploy-v590.ps1
$ErrorActionPreference = "Stop"
Set-Location "D:\minimax_backup\workspace\WechatAIBot-Rust"
$key = "$env:USERPROFILE\.ssh\dingdang_ecs.pem"
$ecs = "root@59.110.222.241"
$zip = "release-artifacts\WeikeAI-v5.9.0-setup.zip"

$sha = (Get-FileHash $zip -Algorithm SHA256).Hash
Write-Output "local sha = $sha"

# 1) 传 zip (先到 tmp 名, 校验过再原子改名, 防客户下到半截包)
scp -i $key -o StrictHostKeyChecking=no $zip "${ecs}:/var/www/dingdang.asia/microai/downloads/WeikeAI-v5.9.0-setup.zip.new" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "zip 上传失败" }

# 2) 远端 sha 对账 + 原子改名 + 删旧版 zip (含 .bak, 公网不残留)
ssh -i $key -o StrictHostKeyChecking=no $ecs "cd /var/www/dingdang.asia/microai/downloads && echo '$sha  WeikeAI-v5.9.0-setup.zip.new' | sha256sum -c - && mv WeikeAI-v5.9.0-setup.zip.new WeikeAI-v5.9.0-setup.zip && rm -f WeikeAI-v5.8.*-setup.zip *.bak && ls -la" 2>&1 | Write-Output
if ($LASTEXITCODE -ne 0) { throw "远端 sha 对账失败" }

# 3) 官网版本号同步 (此刻才允许改页面, 下载链接才不会 404)
node scripts\site-590-replace.cjs
if ($LASTEXITCODE -ne 0) { throw "官网替换失败" }

# 4) 生成 version.json (真 SHA) + 随官网页一起上传
node scripts\gen-version-json-590.cjs
scp -i $key -o StrictHostKeyChecking=no release-artifacts\version.json "${ecs}:/var/www/dingdang.asia/microai/version.json" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "version.json 上传失败" }
scp -i $key -o StrictHostKeyChecking=no website\index.html "${ecs}:/var/www/dingdang.asia/microai/index.html" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "index.html 上传失败" }

# 5) 远端终验: version.json 可读 + 线上 zip sha 与本地一致 + 下载链接 200
ssh -i $key -o StrictHostKeyChecking=no $ecs "curl -s https://dingdang.asia/microai/version.json | head -c 300; echo; curl -s -o /tmp/chk.zip https://dingdang.asia/microai/downloads/WeikeAI-v5.9.0-setup.zip && sha256sum /tmp/chk.zip && rm -f /tmp/chk.zip; curl -s -o /dev/null -w 'page=%{http_code}\n' https://dingdang.asia/microai/" 2>&1 | Write-Output

# 6) 固定入口覆盖 (老板铁律: 不要让他问安装包在哪)
Copy-Item "src-tauri\target\release\bundle\nsis\微客AI助手_5.9.0_x64-setup.exe" "D:\WechatAIBot-Rust\微客AI助手安装包-最新.exe" -Force
Write-Output "固定入口已覆盖: D:\WechatAIBot-Rust\微客AI助手安装包-最新.exe (5.9.0)"
Write-Output "DEPLOY_DONE"
