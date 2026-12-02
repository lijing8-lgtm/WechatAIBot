#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""登记 10 篇新文章：articles/index.html 40→50 + llms.txt。"""
import sys, os
root = sys.argv[1]
SLUGS = ["wechat-kefu-bot-free","wechat-bot-howto","wecom-bot-setup","wechat-kefu-system",
         "ai-kefu-bot-price","wechat-private-tools","wechat-smart-kefu","wechat-msg-auto-reply-set",
         "wechat-bot-free","wechat-kefu-manage"]
NAMES = ["微信客服机器人免费版怎么选","微信机器人怎么用与怎么添加","企业微信机器人怎么设置",
         "微信客服系统如何对接","AI 客服机器人价格多少","微信私域运营工具有哪些",
         "微信智能客服怎么设置","微信消息自动回复怎么设置","微信机器人免费版下载安装","微信客服管理系统怎么选"]
DESCS = ["免费版三种含义与避坑","怎么添加、设置白名单知识库","webhook 与 AI 机器人两条路",
         "四种对接方案对比","按条/按月/自搭成本算清","消息接待这一环怎么做",
         "官方能力与桌面助手两条路","在哪里设置与设置步骤","哪种免费真能用、哪种是坑","客户消息不漏接的做法"]
TAGS = [["客服机器人","免费版"],["上手教程","机器人"],["企业微信","设置"],["方案对比","对接"],
        ["价格","成本"],["私域运营","接待"],["设置教程","智能客服"],["设置教程","消息回复"],
        ["下载避坑","免费版"],["选型指南","管理"]]

# ---- articles/index.html ----
p = os.path.join(root,"articles/index.html")
with open(p,encoding="utf-8") as f: t=f.read()
assert t.count('"numberOfItems":40')==1
t = t.replace('"numberOfItems":40','"numberOfItems":50')

# ListItem: 追加到 position 40 那条之后（上两篇是 39/40，其中 40 是 wecom-auto-reply-where-set）
a40 = '{"@type":"ListItem","position":40,"name":"企业微信自动回复在哪里设置","url":"https://dingdang.asia/microai/articles/wecom-auto-reply-where-set/"}]}'
assert t.count(a40)==1, t.count(a40)
items = ""
for i,(s,n) in enumerate(zip(SLUGS,NAMES)):
    items += f',{{"@type":"ListItem","position":{41+i},"name":"{n}","url":"https://dingdang.asia/microai/articles/{s}/"}}'
t = t.replace(a40, a40[:-2] + items + ']}')  # a40 末尾是 ']}', 去掉后接 items 再补 ']}'

# 卡片：插到「上手与选型」组末尾（上一批 wecom-auto-reply-where-set 卡片之后）
anchor = '<a class="card reveal" style="--d:60ms" href="../articles/wecom-auto-reply-where-set/">'
i = t.find(anchor)
assert i>0, "anchor missing"
end = t.find('</a>', i)+len('</a>')
cards = ""
for i,(s,n,d,tg) in enumerate(zip(SLUGS,NAMES,DESCS,TAGS)):
    delay = "" if i%3==0 else (f' style="--d:{60*(i%3)}ms"' if i%3 else "")
    box = "" if i%3==0 else (" b" if i%3==1 else " c")
    tags = "".join(f'<span>{x}</span>' for x in tg)
    cards += (f'\n<a class="card reveal"{delay} href="../articles/{s}/">'
              f'\n<div class="ic-box{box}"><svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/></svg></div>'
              f'\n<h3>{n}</h3>\n<p>{d}</p>\n<div class="taglist">{tags}</div>\n</a>')
t = t[:end]+cards+t[end:]
with open(p,"w",encoding="utf-8",newline="\n") as f: f.write(t)
print("[OK] articles/index.html: 40→50, +10 ListItem, +10 卡片")

# ---- llms.txt ----
p2 = os.path.join(root,"llms.txt")
with open(p2,encoding="utf-8") as f: l=f.read()
anchor2 = "- [企业微信自动回复在哪里设置（欢迎语与开启步骤）](https://dingdang.asia/microai/articles/wecom-auto-reply-where-set/)：官方欢迎语与 AI 知识库答疑两种入口的查找位置与开启步骤"
assert l.count(anchor2)==1, l.count(anchor2)
lines = ""
for s,n,d in zip(SLUGS,NAMES,DESCS):
    lines += f"\n- [{n}](https://dingdang.asia/microai/articles/{s}/)：{d}"
l = l.replace(anchor2, anchor2+lines)
with open(p2,"w",encoding="utf-8",newline="\n") as f: f.write(l)
print("[OK] llms.txt: +10 指南文章")
