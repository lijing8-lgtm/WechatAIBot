# cloud/prune-releases.sh
# 终审 9/22 收进仓库存档 — 真身部署在 ECS /opt/scripts/prune-releases.sh。
# 发版铁律: 每次发版后 SSH 跑一次 (从 ECS 侧 api+yml 解析当前版本, 只留引用版, 保留回滚垫)。
#!/usr/bin/env bash
# 发版铁律(9/19老板拍板): 官网只保留【当前线上引用版本】的安装包, 旧包一律删除.
# 用法: 每次发版上传新包+更新 yml/api 之后, 在服务器执行: bash /opt/scripts/prune-releases.sh
# 逻辑: 从 /api/version 和各 latest.yml 解析当前版本号, 只保留引用版本的文件, 其余版本文件全删.
set -uo pipefail
D_DIR=/var/www/shaicheck.asia/downloads/dingdang
Z_DIR=/var/www/shaicheck.asia/downloads/zhijian
U_DIR=/var/www/shaicheck.asia/updates

VER=$(curl -s --max-time 10 https://dingdang.asia/api/version | grep -oP '"version":"\K[^"]+' || true)
if [ -z "$VER" ]; then echo 'WARN: /api/version 拿不到版本, 跳过 dingdang 清理(勿盲删)'; else
  for f in "$D_DIR"/*; do [ -e "$f" ] || continue; b=$(basename "$f")
    case "$b" in latest.yml|latest.sig|dingdang-latest.exe|*"$VER"*) continue;; esac
    echo "rm $f"; rm -f -- "$f"
  done
fi

for DIR in "$Z_DIR" "$U_DIR"; do
  Y=$DIR/latest.yml; [ -f "$Y" ] || { echo "WARN: $Y 不存在, 跳过"; continue; }
  V=$(grep -oP '^version:\s*\K[0-9.]+' "$Y" || true)
  if [ -z "$V" ]; then echo "WARN: $Y 无版本行, 跳过"; continue; fi
  find "$DIR" -maxdepth 1 -type f | while read -r f; do b=$(basename "$f")
    [ "$b" = latest.yml ] && continue
    case "$b" in *"$V"*) continue;; esac
    echo "rm $f"; rm -f -- "$f"
  done
done
rm -f "$Z_DIR"/RELEASES
echo '--- prune done ---'; df -h / | tail -1
