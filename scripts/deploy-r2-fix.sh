#!/bin/bash
# R2 修复部署 (9/29): payment R2-P1-C1 激活码退码撞键 + ai R2-P1-C2 express/weather 到期硬停
# 顺序: 备份 → 替换 → 语法闸(失败回滚) → 按 cwd 精确 kill → 原日志拉起 → health 闸(失败回滚+重启旧版)
# → 判据自测 → 存量砖码行修复 (与代码同判据, 幂等)
set -eu
TS=$(date +%Y%m%d-%H%M%S)
BAK=/opt/backups/r2-fix-$TS
mkdir -p "$BAK"
LOG() { echo "[deploy-r2] $*"; }

# 0) 备份
cp /opt/wechatbot-payment/src/server.js "$BAK/payment-server.js"
cp /opt/wechatbot-ai/src/server.js "$BAK/ai-server.js"
LOG "已备份到 $BAK"

rollback() {
  LOG "!!! $1 → 回滚旧版并重启"
  cp "$BAK/payment-server.js" /opt/wechatbot-payment/src/server.js
  cp "$BAK/ai-server.js" /opt/wechatbot-ai/src/server.js
  for d in /opt/wechatbot-payment /opt/wechatbot-ai; do
    for p in $(pgrep -x node); do
      [ "$(readlink /proc/$p/cwd 2>/dev/null)" = "$d" ] && kill "$p" 2>/dev/null || true
    done
  done
  sleep 1
  cd /opt/wechatbot-payment && nohup node src/server.js </dev/null >>/var/log/wechatbot-payment.log 2>&1 &
  cd /opt/wechatbot-ai && nohup node src/server.js </dev/null >>/var/log/wechatbot-ai.log 2>&1 &
  sleep 3
  exit 1
}

# 1) 替换 + 语法闸
cp /tmp/deploy/payment-server.js /opt/wechatbot-payment/src/server.js
cp /tmp/deploy/ai-server.js /opt/wechatbot-ai/src/server.js
node --check /opt/wechatbot-payment/src/server.js || rollback "payment 语法闸失败"
node --check /opt/wechatbot-ai/src/server.js || rollback "ai 语法闸失败"
LOG "替换完成, 语法闸过"

# 2) 按 cwd 精确 kill (三个服务都叫 node src/server.js, 不能 pkill -f) + 等进程真退出
for d in /opt/wechatbot-payment /opt/wechatbot-ai; do
  for p in $(pgrep -x node); do
    [ "$(readlink /proc/$p/cwd 2>/dev/null)" = "$d" ] && { LOG "kill $d pid=$p"; kill "$p"; }
  done
done
# 服务初始化/清理要数秒, 端口不释放新进程会 EADDRINUSE (9/29 首次部署实锤) → 等到进程消失, 最多 25s
for i in $(seq 1 25); do
  ALIVE=0
  for d in /opt/wechatbot-payment /opt/wechatbot-ai; do
    for p in $(pgrep -x node); do
      [ "$(readlink /proc/$p/cwd 2>/dev/null)" = "$d" ] && ALIVE=1
    done
  done
  [ "$ALIVE" = "0" ] && break
  sleep 1
done
# 残留强杀兜底
for d in /opt/wechatbot-payment /opt/wechatbot-ai; do
  for p in $(pgrep -x node); do
    [ "$(readlink /proc/$p/cwd 2>/dev/null)" = "$d" ] && { LOG "kill -9 残留 $d pid=$p"; kill -9 "$p" 2>/dev/null || true; }
  done
done
sleep 1
ss -tln | grep -qE ':(6000|4470)\b' && { LOG "端口仍被占 (非本服务进程?) → 中止, 不动现场"; ss -tlnp | grep -E ':(6000|4470)\b' || true; exit 1; }

# 3) 原方式拉起 (ppid=1 nohup 型, /dev/null 断 stdin, 原日志追加)
cd /opt/wechatbot-payment && nohup node src/server.js </dev/null >>/var/log/wechatbot-payment.log 2>&1 &
cd /opt/wechatbot-ai && nohup node src/server.js </dev/null >>/var/log/wechatbot-ai.log 2>&1 &

# 4) health 闸 (带重试: 服务加载 key 池/配额需数秒)
wait_health() {
  local url="$1" name="$2" i r
  for i in $(seq 1 10); do
    r=$(curl -s -m 5 "$url" | grep -cE '"code":0|"status":"ok"' || true)
    [ "$r" -ge 1 ] && { LOG "$name health OK (第 ${i} 次探测)"; return 0; }
    sleep 2
  done
  LOG "$name health 10 次探测全失败"
  return 1
}
wait_health http://127.0.0.1:4470/health payment || rollback "payment health 闸失败"
wait_health http://127.0.0.1:6000/health ai || rollback "ai health 闸失败"

# 5) 判据自测: shouldHardBlock 对 (expired pro) 必须 true, 对 (active pro) 必须 false
GATE=$(node -e '
const g = require("/opt/wechatbot-ai/src/license_gate");
const expired = { plan: "pro_monthly", active: false, good: true };
const active  = { plan: "pro_monthly", active: true,  good: true };
const bad     = (g.shouldHardBlock(expired) === true && g.shouldHardBlock(active) === false) ? "OK" : "BAD";
console.log(bad);
')
[ "$GATE" = "OK" ] || rollback "shouldHardBlock 判据自测失败"
LOG "shouldHardBlock 判据自测 OK (expired→拦, active→放)"

# 6) 存量砖码修复 (R2-P1-C1): 把退码留下的 FAILED REDEEM 行 LocalTradeNo 加 VOID 后缀, 让码复活
node -e '
const fs = require("fs");
const mysql = require("/opt/wechatbot-payment/node_modules/mysql2/promise");
const envGet = (f, k) => (fs.readFileSync(f, "utf8").match(new RegExp("^" + k + "=(.*)$", "m")) || [])[1];
(async () => {
  const c = await mysql.createConnection({
    host: envGet("/opt/wechatbot-payment/.env", "MYSQL_HOST") || "127.0.0.1",
    port: Number(envGet("/opt/wechatbot-payment/.env", "MYSQL_PORT") || 3306),
    user: envGet("/opt/wechatbot-payment/.env", "MYSQL_USER"),
    password: envGet("/opt/wechatbot-payment/.env", "MYSQL_PASSWORD"),
    database: envGet("/opt/wechatbot-payment/.env", "MYSQL_DATABASE"),
  });
  const [r] = await c.query(
    "UPDATE Orders SET LocalTradeNo=CONCAT(LocalTradeNo, \x27-VOID-\x27, RIGHT(UUID(),12)) WHERE LocalTradeNo LIKE \x27REDEEM-%\x27 AND LocalTradeNo NOT LIKE \x27%-VOID-%\x27 AND Status IN (\x27FAILED\x27,\x27PENDING\x27)");
  console.log("[deploy-r2] 砖码存量修复 affectedRows=" + r.affectedRows);
  const [chk] = await c.query("SELECT Id, Status FROM Orders WHERE LocalTradeNo LIKE \x27%-VOID-%\x27");
  console.log("[deploy-r2] 复核 VOID 行=" + JSON.stringify(chk));
  await c.end();
})().catch(e => { console.error("[deploy-r2] 数据修复失败:", e.message); process.exit(1); });
'

LOG "部署完成 (payment 4470 / ai 6000 已带 R2-P1-C1 + R2-P1-C2 重启, 备份在 $BAK)"
