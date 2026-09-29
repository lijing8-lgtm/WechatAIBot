#!/bin/bash
# wa-deploy.sh — 微客AI 三服务标准部署 (9/29 R3 铁令: 两次 nohup 裸进程事故后, 部署只走 systemctl)
# 用法: wa-deploy.sh <wechatbot-auth|wechatbot-payment|wechatbot-ai>
# 四道验收: is-active=active → /health=200 → 端口 PID == systemd MainPID (裸进程=假绿, curl 探针过不算数)。
set -u
SVC="${1:-}"
case "$SVC" in
  wechatbot-auth) PORT=4460 ;;
  wechatbot-payment) PORT=4470 ;;
  wechatbot-ai) PORT=6000 ;;
  *) echo "usage: wa-deploy.sh <wechatbot-auth|wechatbot-payment|wechatbot-ai>"; exit 1 ;;
esac
systemctl restart "$SVC"
active=""
for i in $(seq 1 24); do
  sleep 2
  active=$(systemctl is-active "$SVC" 2>/dev/null)
  [ "$active" = "active" ] && break
done
if [ "$active" != "active" ]; then echo "DEPLOY-FAIL: $SVC not active after restart"; exit 1; fi
sleep 1
HP=$(curl -s -o /dev/null -w '%{http_code}' --max-time 5 "http://127.0.0.1:$PORT/health" 2>/dev/null)
if [ "$HP" != "200" ]; then echo "DEPLOY-FAIL: $SVC health=$HP (port $PORT)"; exit 1; fi
SPID=$(ss -tlnp 2>/dev/null | grep ":$PORT " | grep -o 'pid=[0-9]*' | head -1 | cut -d= -f2)
MPID=$(systemctl show "$SVC" -p MainPID --value)
if [ -z "$SPID" ] || [ "$SPID" != "$MPID" ]; then
  echo "DEPLOY-FAIL: 端口 $PORT 被 pid=$SPID 持有但 systemd MainPID=$MPID (裸进程顶替? kill 后重试)"; exit 1
fi
echo "DEPLOY-OK: $SVC active MainPID=$MPID port=$PORT health=200 (端口=systemd亲生)"
