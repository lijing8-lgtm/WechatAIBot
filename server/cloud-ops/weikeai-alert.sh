#!/bin/bash
# weikeai-alert.sh — 微客AI 云端 P0 告警巡检 (老板 9/24 拍板: 告警只发老板, 用户零感知)
# 5 分钟一轮 (cron)。状态翻转或超冷却才发, 同一异常静默期内不重发。
# 五道闸 (2026-09-24 现场逐条验证):
#   G1 云脑 key 池    全 cooldown = 全体客户 AI 静默失效        (吸收旧 key_alert.sh)
#   G2 三服务 systemd wechatbot-ai/auth/payment + 各自 /health
#   G3 发布链         version.json 解析失败 / 指向的安装包非 200 (客户卡更新)
#   G4 磁盘水位       根分区 >=90% (8/27 满盘事故复用)
#   G5 备份新鲜度     weikeai_license 最新一份 > 26h (9/19 假备份事故: 374B 空壳)
# 通道 (conf /opt/scripts/weikeai-alert.conf): 企微webhook > 钉钉webhook > 短信 > 只落日志
#   投递判据 = 响应体 errcode, 不是 curl 退出码 (93000 假 webhook 也回 HTTP200)
set -u
CONF=/opt/scripts/weikeai-alert.conf
LOG=/var/log/weikeai-alert.log
STATE=/var/lib/weikeai-alert/state
ALERT_ENV=/opt/wechatbot-ai/.alert_env
[ -f "$CONF" ] && . "$CONF"
mkdir -p "$STATE"

TS=$(date '+%F %T')
NOW=$(date +%s)
COOLDOWN=${ALERT_COOLDOWN:-3600}
DISK_TH=${ALERT_DISK_THRESHOLD:-90}
BACKUP_MAX_AGE=${ALERT_BACKUP_MAX_AGE_SECS:-93600}
AI_PORT=6000
AUTH_PORT=4460
PAY_PORT=4470
VERSION_URL=${ALERT_VERSION_URL:-https://dingdang.asia/microai/version.json}
BACKUP_DIR=/var/backups/weikeai_license

# ---- 探针 ----
PROBES=()
PROBES+=("SVC_ai|$(systemctl is-active wechatbot-ai 2>/dev/null)")
PROBES+=("SVC_auth|$(systemctl is-active wechatbot-auth 2>/dev/null)")
PROBES+=("SVC_payment|$(systemctl is-active wechatbot-payment 2>/dev/null)")
H_ALL=active
for s in wechatbot-ai wechatbot-auth wechatbot-payment; do
  [ "$(systemctl is-active "$s" 2>/dev/null)" = active ] || H_ALL=dead
done
[ "$H_ALL" = active ] || H_ALL=skip
H_AUTH=$(curl -s -o /dev/null -w '%{http_code}' --max-time 5 "http://127.0.0.1:${AUTH_PORT}/health" 2>/dev/null)
H_PAY=$(curl -s -o /dev/null -w '%{http_code}' --max-time 5 "http://127.0.0.1:${PAY_PORT}/health" 2>/dev/null)
H_AI=$(curl -s -o /dev/null -w '%{http_code}' --max-time 5 "http://127.0.0.1:${AI_PORT}/health" 2>/dev/null)
PROBES+=("HEALTH_auth|${H_AUTH}H${H_ALL}")
PROBES+=("HEALTH_pay|${H_PAY}H${H_ALL}")
PROBES+=("HEALTH_ai|${H_AI}H${H_ALL}")

TOKEN=$(grep '^INTERNAL_TOKEN=' /opt/wechatbot-ai/.env 2>/dev/null | head -1 | cut -d= -f2-)
KP="unread"
if [ -n "$TOKEN" ]; then
  KP=$(curl -s -H "Authorization: Bearer $TOKEN" "http://127.0.0.1:${AI_PORT}/internal/health" --max-time 5 \
    | node -e "let d='';process.stdin.on('data',c=>d+=c).on('end',()=>{try{const j=JSON.parse(d);const p=j.key_pool||{};process.stdout.write((p.active!=null?p.active:'?')+'/'+(p.total!=null?p.total:'?'))}catch(e){process.stdout.write('unread')}})" 2>/dev/null)
fi
case "$KP" in
  0/*)  PROBES+=("KEY_POOL|all-cooldown-$KP");;
  ?*)   [ "${KP%%/*}" != "?" ] && PROBES+=("KEY_POOL|ok-$KP") || PROBES+=("KEY_POOL|probe-fail");;
  *)    PROBES+=("KEY_POOL|probe-fail");;
esac

VJ=$(curl -s --max-time 10 "$VERSION_URL" 2>/dev/null)
ZURL=$(echo "$VJ" | node -e "let d='';process.stdin.on('data',c=>d+=c).on('end',()=>{try{process.stdout.write(JSON.parse(d).url||'')}catch(e){}})" 2>/dev/null)
if [ -z "$VJ" ] || [ -z "$ZURL" ]; then
  PROBES+=("RELEASE|version-json-parse-fail")
elif [ "$(curl -s -o /dev/null -w '%{http_code}' -I --max-time 10 "$ZURL" 2>/dev/null)" != 200 ]; then
  PROBES+=("RELEASE|zip-not-200")
else
  PROBES+=("RELEASE|ok")
fi

DISK=$(df -P / | awk 'NR==2{gsub("%","",$5); print $5}')
PROBES+=("DISK|$([ "${DISK:-100}" -lt "$DISK_TH" ] && echo "ok-${DISK}pct" || echo "high-${DISK}pct")")

NEWEST=$(find "$BACKUP_DIR" -name 'weikeai_license_*.sql.gz' -printf '%T@ %p\n' 2>/dev/null | sort -rn | head -1 | awk '{print int($1)}')
if [ -z "$NEWEST" ]; then
  PROBES+=("BACKUP|none-found")
else
  AGE=$(( NOW - NEWEST ))
  PROBES+=("BACKUP|$([ "$AGE" -lt "$BACKUP_MAX_AGE" ] && echo fresh || echo "stale-$(( AGE/3600 ))h")")
fi

# ---- 投递 ----
post_webhook() { # $1=url $2=msg → errcode 才算送达
  local R
  R=$(curl -s -m 8 -X POST "$1" -H 'Content-Type: application/json' \
      -d "{\"msgtype\":\"text\",\"text\":{\"content\":\"$2\"}}" 2>/dev/null)
  case "$R" in
    *'"errcode":0'*) return 0;;
    *) echo "$TS WEBHOOK-FAIL ${R:0:120}" >> "$LOG"; return 1;;
  esac
}

send_alert() { # $1=gate $2=detail $3=tag
  local msg="【微客AI云告警】$1 异常: $2"
  echo "$TS ALERT $1 $2 (state=$3)" >> "$LOG"
  # 通道1(主): 企微自建应用 message/send — 单人企业可用, 无需群/机器人 (9/25 老板"云告警"应用)
  if [ -n "${WECOM_CORP_ID:-}" ] && [ -n "${WECOM_CORP_SECRET:-}" ] && [ -n "${WECOM_AGENT_ID:-}" ]; then
    local TOK R
    TOK=$(curl -s -m 8 "https://qyapi.weixin.qq.com/cgi-bin/gettoken?corpid=${WECOM_CORP_ID}&corpsecret=${WECOM_CORP_SECRET}" 2>/dev/null | sed -n 's/.*"access_token":"\([^"]*\)".*/\1/p')
    if [ -n "$TOK" ]; then
      R=$(curl -s -m 8 -X POST "https://qyapi.weixin.qq.com/cgi-bin/message/send?access_token=$TOK" \
        -H 'Content-Type: application/json' \
        -d "{\"touser\":\"${WECOM_TO_USER:-@all}\",\"msgtype\":\"text\",\"agentid\":${WECOM_AGENT_ID},\"text\":{\"content\":\"$msg\"}}" 2>/dev/null)
      echo "$TS APP-RESULT ${R:0:140}" >> "$LOG"
      case "$R" in *'"errcode":0'*) return 0;; esac
    fi
  fi
  # 通道2: 企微群机器人 webhook (需纯内部群)
  [ -n "${WECOM_WEBHOOK:-}" ]   && post_webhook "$WECOM_WEBHOOK"   "$msg" && return 0
  [ -n "${DINGTALK_WEBHOOK:-}" ] && post_webhook "$DINGTALK_WEBHOOK" "$msg" && return 0
  if [ -n "${ALERT_SMS_PHONE:-}" ]; then
    local KEY TPL HEX R SHORT
    KEY=$(grep '^YUNPIAN_API_KEY=' /opt/wechatbot-auth/.env 2>/dev/null | head -1 | cut -d= -f2-)
    TPL=${ALERT_SMS_TEMPLATE_ID:-4710720}
    [ -f "$ALERT_ENV" ] && . "$ALERT_ENV" 2>/dev/null
    SHORT="${msg:0:20}"
    HEX=$(printf '%s' "$SHORT" | od -An -tx1 | tr -d ' \n' | sed 's/../%&/g')
    R=$(curl -s -m 8 -X POST 'https://api.yunpian.com/v2/sms/send.json' \
        -d "api_key=$KEY" -d "mobile=$ALERT_SMS_PHONE" -d "tpl_id=$TPL" \
        -d "tpl_value=%23msg%23%3D${HEX}" 2>/dev/null)
    echo "$TS SMS-RESULT ${R:0:160}" >> "$LOG"
    return 0
  fi
  echo "$TS NO-CHANNEL 告警未投递 (只落日志)" >> "$LOG"
}

# ---- 状态比对 (防翻转, 9/29 R3: 单次采样在 crash-loop 间隙随机踩中 active → 假 RECOVER 风暴;
#      H_ALL 后缀抖动使 PREV!=VAL 恒真 → 每 5min 一条 ALERT, 当日 135 条=告警实质失效) ----
#   ALERT 需连续 BAD_STREAK 次 BAD (3 次 × 5min); RECOVER 需连续 GOOD_STREAK 次 GOOD (6 次 = 30min);
#   首次见到的值只立基线不发 (与旧版 [ -n "$PREV" ] 同语义)。
BAD_STREAK_N=${ALERT_BAD_STREAK:-3}
GOOD_STREAK_N=${ALERT_GOOD_STREAK:-6}
for P in "${PROBES[@]}"; do
  ID="${P%%|*}"; VAL="${P#*|}"
  if echo "$VAL" | grep -qE '^(ok|fresh|active|200Hactive)'; then OKVAL=GOOD; else OKVAL=BAD; fi
  PF="$STATE/$ID"; BF="$STATE/$ID.bad"; GF="$STATE/$ID.good"
  PREV=""; PREV_T=0
  [ -f "$PF" ] && read -r PREV PREV_T < "$PF" 2>/dev/null
  if [ "$OKVAL" = BAD ]; then
    BC=$(( $(cat "$BF" 2>/dev/null || echo 0) + 1 )); echo "$BC" > "$BF"; echo 0 > "$GF"
    if [ "$BC" -lt "$BAD_STREAK_N" ]; then continue; fi   # 未达连击阈值: 静默 (等确认)
    if [ "$PREV" != "$VAL" ] || [ $(( NOW - ${PREV_T:-0} )) -ge "$COOLDOWN" ]; then
      send_alert "$ID" "$VAL" "$([ "$PREV" != "$VAL" ] && echo new || echo repeat)"
      printf '%s %s\n' "$VAL" "$NOW" > "$PF"
    fi
  else
    GC=$(( $(cat "$GF" 2>/dev/null || echo 0) + 1 )); echo "$GC" > "$GF"; echo 0 > "$BF"
    if [ "$PREV" != "$VAL" ]; then
      if [ -z "$PREV" ]; then
        printf '%s %s\n' "$VAL" "$NOW" > "$PF"
      elif [ "$GC" -ge "$GOOD_STREAK_N" ]; then
        echo "$TS RECOVER $ID $PREV -> $VAL" >> "$LOG"
        printf '%s %s\n' "$VAL" "$NOW" > "$PF"
      fi   # 未达 GOOD 连击: 静默 (状态文件保持坏值, 下轮再验)
    fi
  fi
done
