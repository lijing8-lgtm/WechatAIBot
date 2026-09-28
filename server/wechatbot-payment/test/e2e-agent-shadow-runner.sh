#!/bin/bash
# E2E runner (自包含, 在 ECS 上跑): 起影子→跑e2e→杀影子, 全程输出落文件, 不依赖 ssh 通道
set -u
PHONE="$1"

cd /opt/wechatbot-auth
PORT=4499 SMS_DEV_MODE=1 YUNPIAN_API_KEY= nohup node src/server.js </dev/null >/tmp/e2e-auth.log 2>&1 &
P1=$!
cd /opt/wechatbot-payment
PORT=4498 HUPIJIAO_QUERY_RETRY=0 AGENT_ALLOWLIST="$PHONE:e2e" nohup node src/server.js </dev/null >/tmp/e2e-pay.log 2>&1 &
P2=$!
sleep 4
A_OK=$(curl -s -m 3 http://127.0.0.1:4499/health | grep -c '"code":0')
P_OK=$(curl -s -m 3 http://127.0.0.1:4498/health | grep -c '"code":0')
echo "影子auth=$A_OK 影子pay=$P_OK PHONE=$PHONE"

# /tmp 下解析不到 dotenv/mysql2 → 拷进 payment 目录跑 (require 从脚本所在目录解析)
cp /tmp/e2e.js /opt/wechatbot-payment/e2e-tmp.js
node /opt/wechatbot-payment/e2e-tmp.js "$PHONE" > /tmp/e2e-result.log 2>&1
EC=$?
kill $P1 $P2 2>/dev/null
sleep 1
cat /tmp/e2e-result.log
echo "E2E_EXIT=$EC"
rm -f /opt/wechatbot-payment/e2e-tmp.js /tmp/e2e-result.log /tmp/e2e-auth.log /tmp/e2e-pay.log /tmp/e2e.js
exit $EC
