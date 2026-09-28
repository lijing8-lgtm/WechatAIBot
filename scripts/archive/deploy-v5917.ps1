# v5.9.17 upload+deploy (zip / version.json / 官网 index.html)
# 旧包回收: v5.9.16 保留为回滚垫, 装机验收通过后另行删除 (5915 轮同款策略)
$ErrorActionPreference = "Stop"
Set-Location "D:\minimax_backup\workspace\WechatAIBot-Rust"
$key = "$env:USERPROFILE\.ssh\dingdang_ecs.pem"
$ecs = "root@59.110.222.241"
$zip = "release_artifacts\WeikeAI-v5.9.17-setup.zip"
$node = "D:\nodejs\node.exe"

$sha = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
Write-Output "local sha = $sha"

scp -i $key -o StrictHostKeyChecking=no $zip "${ecs}:/var/www/dingdang.asia/microai/downloads/WeikeAI-v5.9.17-setup.zip.new" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "zip upload failed" }
ssh -i $key -o StrictHostKeyChecking=no $ecs "cd /var/www/dingdang.asia/microai/downloads && echo '$sha  WeikeAI-v5.9.17-setup.zip.new' | sha256sum -c - && mv WeikeAI-v5.9.17-setup.zip.new WeikeAI-v5.9.17-setup.zip && rm -f *.bak && ls -la WeikeAI-*.zip" 2>&1 | Write-Output
if ($LASTEXITCODE -ne 0) { throw "remote sha mismatch" }

& $node scripts\gen-version-json-5917.cjs
if ($LASTEXITCODE -ne 0) { throw "version.json failed" }
scp -i $key -o StrictHostKeyChecking=no release-artifacts\version.json "${ecs}:/var/www/dingdang.asia/microai/version.json" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "version.json upload failed" }

# 官网替换 (脚本幂等: 已替换过则仅校验并跳过) —— 上传始终执行
& $node scripts\site-5917-replace.cjs
if ($LASTEXITCODE -ne 0) { throw "site replace failed" }
scp -i $key -o StrictHostKeyChecking=no website\index.html "${ecs}:/var/www/dingdang.asia/microai/index.html" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "index.html upload failed" }

ssh -i $key -o StrictHostKeyChecking=no $ecs "curl -s https://dingdang.asia/microai/version.json | head -c 200; echo; curl -s -o /tmp/chk.zip https://dingdang.asia/microai/downloads/WeikeAI-v5.9.17-setup.zip && sha256sum /tmp/chk.zip && rm -f /tmp/chk.zip; curl -s -o /dev/null -w 'page=%{http_code}\n' https://dingdang.asia/microai/" 2>&1 | Write-Output
Write-Output "DEPLOY-5917-OK"
