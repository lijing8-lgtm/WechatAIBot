#!/bin/bash
# wechatbot P3 部署 (公众号模块): auth(表+API) / ai(gzh chat+corpus) / gzh 桥(多租户) / nginx internal 遮蔽 / webroot 控制台页
# 铁律: .env 禁 source 只 grep 单行 · webroot 改前 tar · 四道验收(is-active+health+PID==MainPID+反向自证) · 测试全绿才跑本脚本
set -e
cd /root/p3-deploy 2>/dev/null || { mkdir -p /root/p3-deploy; cd /root/p3-deploy; }
D=$(date +%Y%m%d-%H%M%S)

# ── 0. 预检: 文件齐 + 语法全绿 ─────────────────────────────────
for f in server-auth.js server-ai.js server-gzh.js kb-engine.js gzh-admin.js migration-gzh.sql console.html nginx-internal-deny.py seed-self.json; do
  [ -s "$f" ] || { echo "PREFAIL missing $f"; exit 1; }
done
node --check server-auth.js && node --check server-ai.js && node --check server-gzh.js && node --check kb-engine.js && node --check gzh-admin.js
echo "PRE-OK syntax"

# ── 1. 备份(全时间戳, 失败可回滚) ───────────────────────────────
cp -a /opt/wechatbot-auth/src/server.js /opt/wechatbot-auth/src/server.js.bak-$D
cp gzh-admin.js /opt/wechatbot-auth/src/gzh-admin.js   # P1 全新文件(运维 CLI), 直落
cp -a /opt/wechatbot-ai/src/server.js /opt/wechatbot-ai/src/server.js.bak-$D
cp -a /opt/wechatbot-gzh/server.js /opt/wechatbot-gzh/server.js.bak-$D
cp -a /etc/nginx/conf.d/dingdang.asia.conf /etc/nginx/conf.d/dingdang.asia.conf.bak-$D-p3
tar -czf /root/webroot-microai-backup-$D.tgz -C /var/www/dingdang.asia microai
echo "BAK-OK $D"

# ── 2. DB 迁移(幂等 SQL) + INTERNAL_TOKEN 注入 auth .env ────────
AP=$(grep -m1 '^MYSQL_PASSWORD=' /opt/wechatbot-auth/.env | cut -d= -f2-)
mysql -u weikeai_license_user "-p$AP" weikeai_license < migration-gzh.sql
mysql -u weikeai_license_user "-p$AP" -e "SHOW TABLES LIKE 'Gzh%'" weikeai_license | grep -q GzhTenants && echo "DB-OK tables"
grep -q '^INTERNAL_TOKEN=' /opt/wechatbot-auth/.env || echo "INTERNAL_TOKEN=$(grep -m1 '^INTERNAL_TOKEN=' /opt/wechatbot-ai/.env | cut -d= -f2-)" >> /opt/wechatbot-auth/.env
grep -q '^GZH_SECRET_KEY=' /opt/wechatbot-auth/.env || echo "GZH_SECRET_KEY=$(openssl rand -base64 32)" >> /opt/wechatbot-auth/.env
chmod 600 /opt/wechatbot-auth/.env

# ── 3. auth 服务更新 + 四道验收 ─────────────────────────────────
cp server-auth.js /opt/wechatbot-auth/src/server.js
systemctl restart wechatbot-auth
sleep 3
[ "$(systemctl is-active wechatbot-auth)" = active ] || { echo "AUTH-DEPLOY-FAIL not active"; exit 1; }
MP=$(systemctl show -p MainPID --value wechatbot-auth)
SP=$(ss -tlnp | grep ":4460 " | grep -o "pid=[0-9]*" | head -1 | cut -d= -f2)
[ "$MP" = "$SP" ] || { echo "AUTH-DEPLOY-FAIL pid mismatch $MP/$SP"; exit 1; }
H=$(curl -s -o /dev/null -w "%{http_code}" --max-time 5 http://127.0.0.1:4460/health)
[ "$H" = 200 ] || { echo "AUTH-DEPLOY-FAIL health=$H"; exit 1; }
# 反向自证: internal 口无 token → 401
R=$(curl -s -o /dev/null -w "%{http_code}" http://127.0.0.1:4460/internal/gzh/snapshot)
[ "$R" = 401 ] || { echo "AUTH-NEGATIVE-FAIL snapshot-noauth=$R"; exit 1; }
echo "AUTH-OK"

# ── 4. ai 服务更新 + 四道验收 + gzh 端点自证 ────────────────────
cp server-ai.js /opt/wechatbot-ai/src/server.js
systemctl restart wechatbot-ai
sleep 3
[ "$(systemctl is-active wechatbot-ai)" = active ] || { echo "AI-DEPLOY-FAIL"; exit 1; }
MP=$(systemctl show -p MainPID --value wechatbot-ai)
SP=$(ss -tlnp | grep ":6000 " | grep -o "pid=[0-9]*" | head -1 | cut -d= -f2)
[ "$MP" = "$SP" ] || { echo "AI-PID-FAIL $MP/$SP"; exit 1; }
H=$(curl -s -o /dev/null -w "%{http_code}" --max-time 5 http://127.0.0.1:6000/health)
[ "$H" = 200 ] || { echo "AI-HEALTH-FAIL"; exit 1; }
IT=$(grep -m1 '^INTERNAL_TOKEN=' /opt/wechatbot-ai/.env | cut -d= -f2-)
CN=$(curl -s --max-time 5 -H "Authorization: Bearer $IT" http://127.0.0.1:6000/internal/gzh/corpus-names)
echo "$CN" | grep -q base_common && echo "AI-CORPUS-OK"
# 实弹一枪: 自营 uid=0 直答(真调模型, 冒烟)
GZ=$(curl -s --max-time 8 -X POST -H "Authorization: Bearer $IT" -H 'Content-Type: application/json' \
  -d '{"user_id":0,"openid":"e2e-smoke","messages":[{"role":"system","content":"只回两个字"},{"role":"user","content":"你好"}],"max_tokens":220}' \
  http://127.0.0.1:6000/api/gzh/chat)
echo "$GZ" | grep -q '"success":true' || { echo "AI-GZHCHAT-FAIL $GZ"; exit 1; }
echo "AI-OK chat+corpus"

# ── 5. 桥更新(先本地 selftest 绿, 这里装机) ─────────────────────
cp server-gzh.js /opt/wechatbot-gzh/server.js
cp kb-engine.js /opt/wechatbot-gzh/kb_engine.js
grep -q '^GZH_AUTH_URL=' /opt/wechatbot-gzh/gzh.conf || printf 'GZH_AUTH_URL=http://127.0.0.1:4460\n' >> /opt/wechatbot-gzh/gzh.conf
grep -q '^GZH_INTERNAL_TOKEN=' /opt/wechatbot-gzh/gzh.conf || printf "GZH_INTERNAL_TOKEN=$IT\n" >> /opt/wechatbot-gzh/gzh.conf
chmod 600 /opt/wechatbot-gzh/gzh.conf
systemctl restart wechatbot-gzh
sleep 3
[ "$(systemctl is-active wechatbot-gzh)" = active ] || { echo "GZH-DEPLOY-FAIL"; exit 1; }
MP=$(systemctl show -p MainPID --value wechatbot-gzh)
SP=$(ss -tlnp | grep ":6010 " | grep -o "pid=[0-9]*" | head -1 | cut -d= -f2)
[ "$MP" = "$SP" ] || { echo "GZH-PID-FAIL $MP/$SP"; exit 1; }
HG=$(curl -s --max-time 5 http://127.0.0.1:6010/health)
echo "$HG" | grep -q '"ok":true' || { echo "GZH-HEALTH-FAIL $HG"; exit 1; }
echo "GZH-OK $HG"

# ── 6. seed 自营租户行(原硬编码卡迁 DB, 人设逐字节=seed-gen 产物) ─
node -e "const s=require('fs').readFileSync('seed-self.json','utf8'); JSON.parse(s); console.log('SEEDJSON-OK')"
# CLI 形态(照 gzh-admin.js usage): original_id/msg_token 只走环境变量, 不进命令行/ps 历史;
# 在 /opt/wechatbot-auth 下跑(dotenv 找同目录 .env); Code 由 CLI 自动生成 8 位。
# 铁律: .env/conf 禁 source/eval, 单行 grep 取值(值里若有 shell 元字符 eval 就是执行)
( cd /opt/wechatbot-auth && GZH_SEED_ORIGINAL_ID=gh_bc28fb7dbe5b \
GZH_SEED_MSG_TOKEN=$(grep -m1 '^GZH_TOKEN=' /opt/wechatbot-gzh/gzh.conf | cut -d= -f2-) \
node src/gzh-admin.js tenant-upsert --user-id=0 --name=由杉自营号 --config-file=/root/p3-deploy/seed-self.json )
# ⚠ parseFlags 只认 --k=v (空格分隔的值会被丢弃), 参数一律 = 形态
# 快照含自营行+兜底垫双在 → 桥立即重拉
curl -s -X POST -H "Authorization: Bearer $IT" http://127.0.0.1:6010/internal/invalidate
sleep 1
tail -6 /var/log/wechatbot-gzh.log | grep -E "SNAP_OK" || { echo "SEED-SNAP-FAIL"; exit 1; }
echo "SEED-OK"

# ── 7. nginx internal 遮蔽 + 控制台页 ───────────────────────────
python3 nginx-internal-deny.py
nginx -t && systemctl reload nginx
mkdir -p /var/www/dingdang.asia/microai/gzh
cp console.html /var/www/dingdang.asia/microai/gzh/index.html
# 反向自证: 公网走代理打 internal 必须 403(遮蔽生效), 而公网 health 仍 200
P1=$(curl -s -o /dev/null -w "%{http_code}" https://dingdang.asia/wechatbot/auth/internal/gzh/snapshot)
P2=$(curl -s -o /dev/null -w "%{http_code}" https://dingdang.asia/wechatbot/auth/health)
[ "$P1" = 403 ] || { echo "NGINX-DENY-FAIL internal=$P1"; exit 1; }
[ "$P2" = 200 ] || { echo "NGINX-HEALTH-FAIL $P2"; exit 1; }
echo "NGINX-OK internal=403 health=200"

echo "P3-DEPLOY-DONE $D"
