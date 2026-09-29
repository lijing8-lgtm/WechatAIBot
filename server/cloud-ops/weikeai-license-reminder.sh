#!/bin/bash
# weikeai-license-reminder.sh — 试用到期/未付意向 每日提醒 (老板 9/29 拍板"自动提醒")
# 每天 09:05 cron。有内容才发, 走 weikeai-alert.conf 的企微自建应用通道。
# 手机号一律 SQL 内打码 (前3****后4); 日志不落明文; SELECT 永不 * Users (9/29 教训: 密码哈希入日志)。
set -u
CONF=/opt/scripts/weikeai-alert.conf
LOG=/var/log/weikeai-license-reminder.log
MYCNF=/root/.my.cnf.weikeai
TS=$(date '+%F %T')
[ -f "$CONF" ] && . "$CONF"
M() { mysql --defaults-file="$MYCNF" weikeai_license -N -B -e "$1" 2>>"$LOG"; }

# 1) 试用 3 天内到期 (含今天)
Q1=$(M "SELECT CONCAT(LEFT(u.PhoneOrEmail,3),'****',RIGHT(u.PhoneOrEmail,4),'|到期|',DATE_FORMAT(l.ExpiresAt,'%m-%d %H:%i'))
          FROM Licenses l JOIN Users u ON u.Id=l.UserId
         WHERE l.Revoked=0 AND l.Plan='trial' AND l.ExpiresAt BETWEEN NOW() AND NOW()+INTERVAL 3 DAY
         ORDER BY l.ExpiresAt LIMIT 20;")
# 2) 试用已到期 7 天内未转化 (提醒跟进)
Q2=$(M "SELECT CONCAT(LEFT(u.PhoneOrEmail,3),'****',RIGHT(u.PhoneOrEmail,4),'|已到期|',DATE_FORMAT(l.ExpiresAt,'%m-%d'))
          FROM Licenses l JOIN Users u ON u.Id=l.UserId
         WHERE l.Revoked=0 AND l.Plan='trial' AND l.ExpiresAt < NOW() AND l.ExpiresAt > NOW() - INTERVAL 7 DAY
         ORDER BY l.ExpiresAt DESC LIMIT 20;")
# 3) 7 天内 ¥100+ 未付意向单 (排除 boss/渠道白名单手机号)
Q3=$(M "SELECT CONCAT(LEFT(u.PhoneOrEmail,3),'****',RIGHT(u.PhoneOrEmail,4),'|',o.Plan,'|¥',o.Amount,'|下单',DATE_FORMAT(o.CreatedAt,'%m-%d %H:%i'))
          FROM Orders o JOIN Users u ON u.Id = CAST(SUBSTRING(o.Hwid,5) AS UNSIGNED)
         WHERE o.Status='PENDING' AND o.HupijiaoTradeNo LIKE 'WAI-%' AND o.Amount >= 100
           AND o.CreatedAt > NOW() - INTERVAL 7 DAY AND u.PhoneOrEmail NOT IN ('15921036065','18620802069')
         ORDER BY o.CreatedAt DESC LIMIT 20;")

BODY=""
if [ -n "$Q1" ]; then BODY="${BODY}【3天内到期】
$(echo "$Q1" | tr '|' '  ')
"; fi
if [ -n "$Q2" ]; then BODY="${BODY}【近7天已到期未转化】
$(echo "$Q2" | tr '|' '  ')
"; fi
if [ -n "$Q3" ]; then BODY="${BODY}【7天内未付意向单】
$(echo "$Q3" | tr '|' '  ')
"; fi
if [ -z "$BODY" ]; then
  echo "$TS NOTHING-TO-REMIND" >> "$LOG"; exit 0
fi
MSG="【微客AI·到期提醒】$(date +%m-%d)
$BODY跟进入口: https://dingdang.asia/wechatbot/payment/agent"
echo "$TS SENDING len=${#MSG}" >> "$LOG"

# 企微自建应用通道 (JSON 用 python3 组装 — sed/awk 转义在 shell 多层引号下必坏, 9/29 实锤)
if [ -n "${WECOM_CORP_ID:-}" ] && [ -n "${WECOM_CORP_SECRET:-}" ] && [ -n "${WECOM_AGENT_ID:-}" ]; then
  TOK=$(curl -s -m 8 "https://qyapi.weixin.qq.com/cgi-bin/gettoken?corpid=${WECOM_CORP_ID}&corpsecret=${WECOM_CORP_SECRET}" 2>/dev/null | sed -n 's/.*"access_token":"\([^"]*\)".*/\1/p')
  if [ -n "$TOK" ]; then
    export PYTHONIOENCODING=utf-8
    PAYLOAD=$(printf '%s' "$MSG" | python3 -c 'import json,sys; print(json.dumps({"touser":sys.argv[1],"msgtype":"text","agentid":int(sys.argv[2]),"text":{"content":sys.stdin.read()}}, ensure_ascii=False))' "${WECOM_TO_USER:-@all}" "$WECOM_AGENT_ID")
    R=$(curl -s -m 8 -X POST "https://qyapi.weixin.qq.com/cgi-bin/message/send?access_token=$TOK" \
      -H 'Content-Type: application/json' --data-binary "$PAYLOAD" 2>/dev/null)
    echo "$TS APP-RESULT ${R:0:140}" >> "$LOG"
    case "$R" in *'"errcode":0'*) exit 0;; esac
  fi
fi
echo "$TS SEND-FAIL (只落日志)" >> "$LOG"
exit 1
