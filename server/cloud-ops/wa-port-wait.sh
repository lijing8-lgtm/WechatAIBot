#!/bin/bash
# EADDRINUSE 崩溃环根治 (终审 9/22) + 参数化 (9/29 R3: 三服务共用, auth/payment 此前没有这层防呆)
# 用法: wa-port-wait.sh <port> [cmdline关键词, 默认 "node src/server.js"]
# 作 ExecStartPre: 自家残留杀掉让位; 别人占着就等 (30s 后放行, 让 node 自己报错留日志)。
PORT="${1:-6000}"
KEY="${2:-node src/server.js}"
for i in $(seq 1 30); do
  PID=$(ss -tlnp 2>/dev/null | grep ":$PORT " | grep -o 'pid=[0-9]*' | head -1 | cut -d= -f2)
  [ -z "$PID" ] && exit 0
  CMD=$(tr '\0' ' ' < /proc/$PID/cmdline 2>/dev/null)
  case "$CMD" in
    *"$KEY"*) echo "[wa-port-wait] 端口 $PORT 被自家残留 pid=$PID 持有, 杀掉让位"; kill "$PID" 2>/dev/null; sleep 1 ;;
    *) echo "[wa-port-wait] 端口 $PORT 被外部进程 pid=$PID 持有 ($CMD), 等待"; sleep 1 ;;
  esac
done
echo "[wa-port-wait] 端口 $PORT 仍被占, 放行让 node 自行报错 (日志可查)"
exit 0
