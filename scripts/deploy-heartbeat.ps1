# deploy-heartbeat.ps1 — 心跳端点上线一键链 (老板点头后才跑; 全程备份+校验+回滚路径)
# 用法: powershell -NoProfile -ExecutionPolicy Bypass -File scripts/deploy-heartbeat.ps1
# 前置: make-heartbeat-patch.cjs 已对最新线上版生成 /tmp/server-ecs-patched.js (md5 对表线上)
$ErrorActionPreference = "Stop"
$Key = "$env:USERPROFILE\.ssh\dingdang_ecs.pem"
$KH = "D:\minimax_backup\workspace\WechatAIBot-Rust\scripts\server_known_hosts"
$Ecs = "root@59.110.222.241"
$Remote = "/opt/wechatbot-auth/src/server.js"
$Patched = "C:\Users\Administrator\AppData\Local\Temp\server-ecs-patched.js"
$SSH = @("-i", $Key, "-o", "StrictHostKeyChecking=yes", "-o", "UserKnownHostsFile=$KH", "-o", "GlobalKnownHostsFile=NUL")

if (-not (Test-Path $Patched)) { throw "补丁产物不存在: $Patched — 先跑 node scripts/make-heartbeat-patch.cjs" }

# [0] 线上现状快照: md5 必须与打补丁时的基线一致 (防拉取后又有人热改)
# 注: stderr 必须在远端吞掉 (2>/dev/null), 否则 ErrorActionPreference=Stop 把 ssh 的 stderr 变终止错误
$ExpectedBase = "130fb9cc1b559973079f6e21570a31d3"
Write-Host "[0] 核对线上基线..."
$liveMd5 = ((ssh @SSH $Ecs "md5sum $Remote 2>/dev/null") -split ' ')[0]
Write-Host "    线上=$liveMd5"
if ($liveMd5 -ne $ExpectedBase) { throw "线上已漂移 ($liveMd5 != $ExpectedBase) — 停! 重新拉取并重跑 make-heartbeat-patch.cjs" }

# [1] 备份 (带时间戳, 回滚路径)
$ts = Get-Date -Format "yyyyMMdd-HHmmss"
ssh @SSH $Ecs "cp $Remote ${Remote}.bak-heartbeat-$ts && echo BACKUP-OK ${Remote}.bak-heartbeat-$ts" 2>/dev/null
if ($LASTEXITCODE -ne 0) { throw "备份失败" }

# [2] 上传补丁产物为 .new, 远端 node --check 通过才替换 (原子 mv)
scp @SSH $Patched "${Ecs}:/opt/wechatbot-auth/src/server.js.new"
if ($LASTEXITCODE -ne 0) { throw "上传失败" }
ssh @SSH $Ecs "cp /opt/wechatbot-auth/src/server.js.new /tmp/hb-check.js && node --check /tmp/hb-check.js && rm /tmp/hb-check.js && ! grep -q qianniu /opt/wechatbot-auth/src/server.js.new && mv /opt/wechatbot-auth/src/server.js.new $Remote && echo REPLACE-OK" 2>/dev/null
if ($LASTEXITCODE -ne 0) { throw "远端校验/替换失败 — 线上未动 (.new 不会被启用)" }

# [3] 重启服务 + 健康检查
ssh @SSH $Ecs "systemctl restart wechatbot-auth && sleep 2 && systemctl is-active wechatbot-auth" 2>/dev/null
if ($LASTEXITCODE -ne 0) { throw "服务重启失败 — 立即回滚: ssh ... 'cp ${Remote}.bak-heartbeat-$ts $Remote && systemctl restart wechatbot-auth'" }

# [4] 端点实测: 无 token 必须 401 (证明路由挂上且鉴权生效); /health 正常
# 注: $r 是多行数组, -notmatch 会返回未匹配元素 (非空即真) 造成误判, 必须先 -join 成字符串
$r = ((ssh @SSH $Ecs "curl -s -o /dev/null -w '%{http_code}' -X POST http://127.0.0.1:4460/api/heartbeat -H 'Content-Type: application/json' -d '{}'; echo; curl -s http://127.0.0.1:4460/health" 2>/dev/null) -join ' ')
Write-Host "[4] heartbeat 无token响应 + health: $r"
if ($r -notmatch '401') { throw "端点未按预期 401 — 检查路由注册, 必要时回滚" }

Write-Host "DEPLOY-HEARTBEAT-OK — 回滚备份: ${Remote}.bak-heartbeat-$ts"
