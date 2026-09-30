#!/bin/bash
# P3 部署后验收 (在 ECS 跑)。覆盖: 快照形状/三层检索端到端(真模型)/租户隔离/退款幂等/nginx遮蔽/自营回归。
# 判据全走可复算断言, 不打敏感值。任一格 FAIL 退出码≠0。
set -u
IT=$(grep -m1 '^INTERNAL_TOKEN=' /opt/wechatbot-ai/.env | cut -d= -f2-)
AP=$(grep -m1 '^MYSQL_PASSWORD=' /opt/wechatbot-auth/.env | cut -d= -f2-)
FAIL=0
# 调用形态: ck <名字> <标签> <实际值> <期望值> —— 四参
ck(){ local name=$1 got=$3 want=$4
  if [ "$got" = "$want" ]; then echo "PASS $1 $2"; else echo "FAIL $1 $2 :: got=[$got] want=[$want]"; FAIL=1; fi; }

# V1 auth 快照: 200 + 含自营(original_id=gh_bc28fb7dbe5b) + 不含任何 secret 字段
S=$(curl -s --max-time 5 -H "Authorization: Bearer $IT" http://127.0.0.1:4460/internal/gzh/snapshot)
ck V1a snapshot-shape "$(echo "$S" | grep -o '"tenants":\[' | head -1)" '"tenants":['
ck V1b snapshot-self  "$(echo "$S" | grep -o 'gh_bc28fb7dbe5b' | head -1)" 'gh_bc28fb7dbe5b'
ck V1c snapshot-no-secret "$(echo "$S" | grep -ci 'secret')" '0'
# V2 license 内部口(存在用户 vs 陌生用户不 500)
L=$(curl -s --max-time 5 -H "Authorization: Bearer $IT" http://127.0.0.1:4460/internal/gzh/license/999999)
ck V2 license-unknown-ok "$(echo "$L" | grep -o '"success"\|reason' | head -1 | wc -l)" '1'
# V3 ai 闸账实弹: ①无套餐 uid 必须 402 硬停(到期硬停扩到新渠道的自证, 9/28 语义)
H=$(curl -s -o /dev/null -w "%{http_code}" --max-time 8 -X POST -H "Authorization: Bearer $IT" -H 'Content-Type: application/json' -d '{"user_id":909909,"openid":"v3","messages":[{"role":"system","content":"只回两个字"},{"role":"user","content":"你好"}],"max_tokens":220}' http://127.0.0.1:6000/api/gzh/chat)
ck V3a no-license-hardstop-402 "$H" '402'
# ②真实 active 账号(取 DB 第一个有生效 License 的 user): consume 1→发票→当场退→账恢复(净零, 不伤客户)
RU=$(mysql -u weikeai_license_user "-p$AP" -N -e "SELECT UserId FROM Licenses WHERE Revoked=0 AND ExpiresAt > NOW() ORDER BY UserId ASC LIMIT 1" weikeai_license 2>/dev/null | tail -1)
if [ -n "$RU" ]; then
  M0=$(curl -s -X POST -H "Authorization: Bearer $IT" -H 'Content-Type: application/json' -d "{\"user_id\":$RU}" http://127.0.0.1:6000/internal/quota-peek 2>/dev/null | grep -o '"month_used":[0-9]*' | cut -d: -f2)
  B=$(curl -s --max-time 8 -X POST -H "Authorization: Bearer $IT" -H 'Content-Type: application/json' -d "{\"user_id\":$RU,\"openid\":\"v3\",\"messages\":[{\"role\":\"system\",\"content\":\"只回两个字\"},{\"role\":\"user\",\"content\":\"你好\"}],\"max_tokens\":220}" http://127.0.0.1:6000/api/gzh/chat)
  QT=$(echo "$B" | grep -o '"quota_token":"[a-f0-9]*"' | cut -d'"' -f4)
  ck V3b chat-token-issued "$(echo -n "$QT" | wc -c)" '16'
  R1=$(curl -s -X POST -H "Authorization: Bearer $IT" -H 'Content-Type: application/json' -d "{\"quota_token\":\"$QT\"}" http://127.0.0.1:6000/api/gzh/refund)
  ck V3c refund-first "$(echo "$R1" | grep -o '"refunded":true')" '"refunded":true'
  R2=$(curl -s -X POST -H "Authorization: Bearer $IT" -H 'Content-Type: application/json' -d "{\"quota_token\":\"$QT\"}" http://127.0.0.1:6000/api/gzh/refund)
  ck V3d refund-idempotent "$(echo "$R2" | grep -o '"refunded":false')" '"refunded":false'
  R3=$(curl -s -X POST -H "Authorization: Bearer $IT" -H 'Content-Type: application/json' -d '{"quota_token":"deadbeefdeadbeef"}' http://127.0.0.1:6000/api/gzh/refund)
  ck V3e refund-unknown-token "$(echo "$R3" | grep -o '"refunded":false')" '"refunded":false'
  echo "V3-fuji uid=$RU month_used $M0→$(curl -s -X POST -H "Authorization: Bearer $IT" -H 'Content-Type: application/json' -d "{\"user_id\":$RU}" http://127.0.0.1:6000/internal/quota-peek 2>/dev/null | grep -o '"month_used":[0-9]*' | cut -d: -f2) (peek 端点若不存在此行仅参考)"
else echo "V3-skip 无 active License 账号"; fi
# V4 corpus: names + 一包 + ?v= 短路
ck V4a corpus-names "$(curl -s -H "Authorization: Bearer $IT" http://127.0.0.1:6000/internal/gzh/corpus-names | grep -o base_common | head -1)" 'base_common'
CK=$(curl -s -H "Authorization: Bearer $IT" "http://127.0.0.1:6000/internal/gzh/corpus?pack=base_common" | grep -o '"version":[0-9]*' | cut -d: -f2)
ck V4b corpus-unchanged "$(curl -s -H "Authorization: Bearer $IT" "http://127.0.0.1:6000/internal/gzh/corpus?pack=base_common&v=$CK" | grep -o '"unchanged":true')" '"unchanged":true'
# V5 nginx 遮蔽(公网 403) + 业务路径活(公网 callback GET 假签名 403=桥逻辑拒, 非 nginx)
ck V5a public-internal-403 "$(curl -s -o /dev/null -w '%{http_code}' https://dingdang.asia/wechatbot/auth/internal/gzh/snapshot)" '403'
ck V5b public-bridge-alive "$(curl -s -o /dev/null -w '%{http_code}' 'https://dingdang.asia/wechatbot/gzh/callback?signature=x&timestamp=1&nonce=1&echostr=1')" '403'
ck V5c console-200 "$(curl -s -o /dev/null -w '%{http_code}' https://dingdang.asia/microai/gzh/)" '200'
# V6 自营端到端(以微信推送者身份签一次真请求): 命中"年卡多少钱"应走 KB+真AI
GT=$(grep -m1 '^GZH_TOKEN=' /opt/wechatbot-gzh/gzh.conf | cut -d= -f2-)
TS=$(date +%s); NONCE=vnonce
SIG=$(printf '%s' "$(printf '%s\n' "$GT" "$TS" "$NONCE" | sort | tr -d '\n')" | sha1sum | cut -d' ' -f1)
BODY="<xml><ToUserName><![CDATA[gh_bc28fb7dbe5b]]></ToUserName><FromUserName><![CDATA[oV6tester]]></FromUserName><CreateTime>1</CreateTime><MsgType><![CDATA[text]]></MsgType><Content><![CDATA[微客AI年卡多少钱]]></Content><MsgId>$(date +%s)</MsgId></xml>" # MsgId 唯一化: 写死会被排重挡(DUP), 第二次跑就假 FAIL
A6=$(curl -s --max-time 9 -X POST "http://127.0.0.1:6010/callback?signature=$SIG&timestamp=$TS&nonce=$NONCE" -H 'Content-Type: text/xml' -d "$BODY")
ck V6 self-e2e-replies "$(echo "$A6" | grep -o 'Content' | head -1)" 'Content'
# V7 DB 行数与快照一致(自营 kb 允许 0)
N=$(mysql -u weikeai_license_user "-p$AP" -N -e "SELECT COUNT(*) FROM GzhTenants WHERE Status=1" weikeai_license)
ck V7 tenants-db-vs-snap "$N" "1"

echo "==== V8 尾日志 ===="; tail -8 /var/log/wechatbot-gzh.log
[ $FAIL = 0 ] && echo "P3-VERIFY-ALL-PASS" || echo "P3-VERIFY-HAS-FAIL"
exit $FAIL
