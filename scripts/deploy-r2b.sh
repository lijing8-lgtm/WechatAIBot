#!/bin/bash
# R2b 批部署 (9/29): auth 防枚举+注释修正 / ai 6000收口+voice-relay防OOM / payment rejected告警
#                     / brain.js 收仓推送 / nginx XFF 追加式→覆盖式 (C4)
# 顺序: 备份 → 替换+语法闸 → nginx 改+nginx -t 闸 → 三服务 kill(等退)+拉起+health 重试闸 → 终验
# 任一闸失败 → 全量回滚旧版并重启
set -eu
TS=$(date +%Y%m%d-%H%M%S)
BAK=/opt/backups/r2b-$TS
mkdir -p "$BAK"
LOG() { echo "[deploy-r2b] $*"; }

# 0) 备份
cp /opt/wechatbot-auth/src/server.js "$BAK/auth-server.js"
cp /opt/wechatbot-ai/src/server.js "$BAK/ai-server.js"
cp /opt/wechatbot-payment/src/server.js "$BAK/payment-server.js"
cp /opt/wechatbot-ai/src/brain.js "$BAK/brain.js" 2>/dev/null || true
cp /etc/nginx/conf.d/dingdang.asia.conf "$BAK/dingdang.asia.conf"
LOG "已备份到 $BAK"

rollback() {
  LOG "!!! $1 → 全量回滚旧版并重启"
  cp "$BAK/auth-server.js" /opt/wechatbot-auth/src/server.js
  cp "$BAK/ai-server.js" /opt/wechatbot-ai/src/server.js
  cp "$BAK/payment-server.js" /opt/wechatbot-payment/src/server.js
  [ -f "$BAK/brain.js" ] && cp "$BAK/brain.js" /opt/wechatbot-ai/src/brain.js
  cp "$BAK/dingdang.asia.conf" /etc/nginx/conf.d/dingdang.asia.conf
  nginx -t && nginx -s reload || true
  restart_all
  exit 1
}
restart_all() {
  for d in /opt/wechatbot-auth /opt/wechatbot-payment /opt/wechatbot-ai; do
    for p in $(pgrep -x node); do
      [ "$(readlink /proc/$p/cwd 2>/dev/null)" = "$d" ] && kill -9 "$p" 2>/dev/null || true
    done
  done
  sleep 1
  cd /opt/wechatbot-auth && nohup node src/server.js </dev/null >>/var/log/wechatbot-auth.log 2>&1 &
  cd /opt/wechatbot-payment && nohup node src/server.js </dev/null >>/var/log/wechatbot-payment.log 2>&1 &
  cd /opt/wechatbot-ai && nohup node src/server.js </dev/null >>/var/log/wechatbot-ai.log 2>&1 &
  sleep 3
}

# 1) 替换 + 语法闸
cp /tmp/deploy/auth-server.js /opt/wechatbot-auth/src/server.js
cp /tmp/deploy/ai-server.js /opt/wechatbot-ai/src/server.js
cp /tmp/deploy/payment-server.js /opt/wechatbot-payment/src/server.js
cp /tmp/deploy/brain.js /opt/wechatbot-ai/src/brain.js
node --check /opt/wechatbot-auth/src/server.js || rollback "auth 语法闸失败"
node --check /opt/wechatbot-ai/src/server.js || rollback "ai 语法闸失败"
node --check /opt/wechatbot-payment/src/server.js || rollback "payment 语法闸失败"
node --check /opt/wechatbot-ai/src/brain.js || rollback "brain 语法闸失败"
LOG "四文件替换完成, 语法闸过"

# 2) nginx XFF: 追加式 → 覆盖式 (C4; dingdang.asia 直连无 CDN 已取证)
sed -i 's/proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;/proxy_set_header X-Forwarded-For \$remote_addr;/g' /etc/nginx/conf.d/dingdang.asia.conf
if nginx -t; then
  nginx -s reload
  LOG "nginx XFF 已改覆盖式并 reload"
else
  cp "$BAK/dingdang.asia.conf" /etc/nginx/conf.d/dingdang.asia.conf
  rollback "nginx -t 失败 (conf 已还原)"
fi

# 3) 三服务重启 (等进程真退出, 首部署实锤 sleep 不够会 EADDRINUSE)
for d in /opt/wechatbot-auth /opt/wechatbot-payment /opt/wechatbot-ai; do
  for p in $(pgrep -x node); do
    [ "$(readlink /proc/$p/cwd 2>/dev/null)" = "$d" ] && { LOG "kill $d pid=$p"; kill "$p"; }
  done
done
for i in $(seq 1 25); do
  ALIVE=0
  for d in /opt/wechatbot-auth /opt/wechatbot-payment /opt/wechatbot-ai; do
    for p in $(pgrep -x node); do
      [ "$(readlink /proc/$p/cwd 2>/dev/null)" = "$d" ] && ALIVE=1
    done
  done
  [ "$ALIVE" = "0" ] && break
  sleep 1
done
for d in /opt/wechatbot-auth /opt/wechatbot-payment /opt/wechatbot-ai; do
  for p in $(pgrep -x node); do
    [ "$(readlink /proc/$p/cwd 2>/dev/null)" = "$d" ] && kill -9 "$p" 2>/dev/null || true
  done
done
sleep 1
ss -tln | grep -qE ':(6000|4460|4470)\b' && { LOG "端口仍被占 → 中止"; ss -tlnp | grep -E ':(6000|4460|4470)\b' || true; exit 1; }
cd /opt/wechatbot-auth && nohup node src/server.js </dev/null >>/var/log/wechatbot-auth.log 2>&1 &
cd /opt/wechatbot-payment && nohup node src/server.js </dev/null >>/var/log/wechatbot-payment.log 2>&1 &
cd /opt/wechatbot-ai && nohup node src/server.js </dev/null >>/var/log/wechatbot-ai.log 2>&1 &

# 4) health 重试闸
wait_health() {
  local url="$1" name="$2" i r
  for i in $(seq 1 10); do
    r=$(curl -s -m 5 "$url" | grep -cE '"code":0|"status":"ok"' || true)
    [ "$r" -ge 1 ] && { LOG "$name health OK (第 ${i} 次)"; return 0; }
    sleep 2
  done
  return 1
}
wait_health http://127.0.0.1:4460/health auth || rollback "auth health 失败"
wait_health http://127.0.0.1:4470/health payment || rollback "payment health 失败"
wait_health http://127.0.0.1:6000/health ai || rollback "ai health 失败"

# 5) 终验: 6000 只绑环回 + brain.js md5 对钉 + nginx 生效探针
LOG "6000 绑定: $(ss -tln | grep ':6000 ' | awk '{print $4}')"
LOG "brain.js md5: $(md5sum /opt/wechatbot-ai/src/brain.js | cut -d' ' -f1) (期望 a2e66f0fa271cfa9d780b6aab18940a9)"
curl -s -m 8 -H "X-Forwarded-For: 6.6.6.6" https://dingdang.asia/wechatbot/auth/health | grep -q '"code":0' && LOG "https 域名链路探针 OK" || { LOG "https 域名链路探针失败"; rollback "域名链路断"; }
LOG "R2b 部署完成 (备份在 $BAK)"
