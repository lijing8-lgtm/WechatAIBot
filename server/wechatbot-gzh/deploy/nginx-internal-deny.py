#!/usr/bin/env python3
# nginx internal 遮蔽加固 (P1 部署 2026-09-30): 公网代理前缀的 location 块内嵌 internal 403。
# 为什么必须嵌: ^~ 前缀 location 会跳过同级正则(9/23 webroot .bak 血案同款机制), 顶层加 regex 拦不住。
# 现状=internal 端点全靠 loopbackOnly+INTERNAL_TOKEN, 但 nginx 转发后 remoteAddress 恒 127.0.0.1,
# loopbackOnly 对公网路径不设防 → token 是唯一闸。纵深防御: 公网直接 403, 内部服务间走 127.0.0.1 直连不经 nginx。
# 用法(先备份!): cp dingdang.asia.conf dingdang.asia.conf.bak-<date> && python3 nginx-internal-deny.py && nginx -t && systemctl reload nginx
# 幂等: 已含 "internal-deny-p1" 标记则跳过; 失败(nginx -t 不过)人工回滚备份。
import re, sys

CONF = "/etc/nginx/conf.d/dingdang.asia.conf"
MARK = "# internal-deny-p1"
# 目标: 这四个剥前缀反代块 (auth 4460 / payment 4470 / gzh 6010 / ai-proxy 6000)
TARGETS = ["location ^~ /wechatbot/auth/ {", "location ^~ /wechatbot/payment/ {",
           "location ^~ /wechatbot/gzh/ {", "location ^~ /ai-proxy/ {"]
DENY = ('        %s 公网禁达 internal 端点(2026-09-30 P1, 服务间走127.0.0.1直连)\n'
        '        location ~ /internal/ { return 403; }\n' % MARK)

src = open(CONF, encoding="utf-8").read()
if MARK in src:
    print("SKIP: already patched"); sys.exit(0)
out_lines, i, done = src.split("\n"), 0, []
lines = src.split("\n")
result, patched = [], 0
for idx, line in enumerate(lines):
    result.append(line)
    for tgt in TARGETS:
        if line.strip().startswith(tgt):
            # 在该块首个 "    }" 闭前插 (块内无嵌套大括号是现状——assert 之)
            j = idx + 1
            depth = 1
            while j < len(lines):
                depth += lines[j].count("{") - lines[j].count("}")
                if depth == 0:
                    break
                j += 1
            if j >= len(lines):
                print("PARSE FAIL near " + tgt); sys.exit(1)
            result.extend(DENY.split("\n")[:-1])
            patched += 1
            break
open(CONF, "w", encoding="utf-8").write("\n".join(result))
print("PATCHED blocks=%d (expect 4)" % patched)
sys.exit(0 if patched == 4 else 1)
