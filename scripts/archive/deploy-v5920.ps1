# v5.9.20 upload+deploy (zip / version.json / 官网 index.html)
# ⚠ 大脑上云首版: 客户端语料改云端下发, 服务端 brain 三接口必须在线 (已部署已验证)。
#   回滚 = 重挂 5.9.18 的 zip + version.json (ECS downloads 保留 5.9.17/5.9.18 回滚垫)。
$ErrorActionPreference = "Stop"
Set-Location "D:\minimax_backup\workspace\WechatAIBot-Rust"
$key = "$env:USERPROFILE\.ssh\dingdang_ecs.pem"
$ecs = "root@59.110.222.241"
$zip = "release_artifacts\WeikeAI-v5.9.20-setup.zip"
$node = "D:\nodejs\node.exe"

$sha = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
Write-Output "local sha = $sha"

scp -i $key -o StrictHostKeyChecking=no $zip "${ecs}:/var/www/dingdang.asia/microai/downloads/WeikeAI-v5.9.20-setup.zip.new" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "zip upload failed" }
ssh -i $key -o StrictHostKeyChecking=no $ecs "cd /var/www/dingdang.asia/microai/downloads && echo '$sha  WeikeAI-v5.9.20-setup.zip.new' | sha256sum -c - && mv WeikeAI-v5.9.20-setup.zip.new WeikeAI-v5.9.20-setup.zip && ls -la" 2>&1 | Write-Output
if ($LASTEXITCODE -ne 0) { throw "remote sha mismatch" }

& $node scripts\gen-version-json-5920.cjs
if ($LASTEXITCODE -ne 0) { throw "version.json failed" }
scp -i $key -o StrictHostKeyChecking=no release-artifacts\version.json "${ecs}:/var/www/dingdang.asia/microai/version.json" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "version.json upload failed" }

# 官网替换 (脚本幂等: 已替换过则仅校验并跳过) —— 上传始终执行
& $node scripts\site-5920-replace.cjs
if ($LASTEXITCODE -ne 0) { throw "site replace failed" }
scp -i $key -o StrictHostKeyChecking=no website\index.html "${ecs}:/var/www/dingdang.asia/microai/index.html" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "index.html upload failed" }

# 部署后联检: brain 三接口在位 + 官网/版本链通
ssh -i $key -o StrictHostKeyChecking=no $ecs "curl -s http://127.0.0.1:6000/health | head -c 80; echo; curl -s -o /dev/null -w 'brain_config_unauth=%{http_code}\n' https://dingdang.asia/ai-proxy/api/brain/config; curl -s https://dingdang.asia/microai/version.json | head -c 120; echo; curl -s -o /dev/null -w 'page=%{http_code}\n' https://dingdang.asia/microai/" 2>&1 | Write-Output
Write-Output "DEPLOY-5920-OK"
