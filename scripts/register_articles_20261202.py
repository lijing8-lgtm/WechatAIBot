#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""登记两篇新 SEO 文章到 articles/index.html 与 llms.txt。"""
import sys, os
root = sys.argv[1]

# ---- articles/index.html ----
p = os.path.join(root, "articles/index.html")
with open(p, encoding="utf-8") as f: t = f.read()

# 1) numberOfItems 38 -> 40
assert t.count('"numberOfItems":38') == 1, t.count('"numberOfItems":38')
t = t.replace('"numberOfItems":38', '"numberOfItems":40')

# 2) 在 ItemList 末尾（position 38 那条）后追加 position 39/40
old38 = '{"@type":"ListItem","position":38,"name":"微信怎么让 AI 自动回复","url":"https://dingdang.asia/microai/articles/weixin-zenme-ai-huifu/"}]}'
new38 = ('{"@type":"ListItem","position":38,"name":"微信怎么让 AI 自动回复","url":"https://dingdang.asia/microai/articles/weixin-zenme-ai-huifu/"},'
         '{"@type":"ListItem","position":39,"name":"微信自动回复机器人怎么弄","url":"https://dingdang.asia/microai/articles/weixin-auto-reply-bot-pick/"},'
         '{"@type":"ListItem","position":40,"name":"企业微信自动回复在哪里设置","url":"https://dingdang.asia/microai/articles/wecom-auto-reply-where-set/"}]}')
assert t.count(old38) == 1, t.count(old38)
t = t.replace(old38, new38)

# 3) 在「上手与选型」组末尾（free-wechat-auto-reply 卡片）后插入两张新卡片
# 定位第 6 张卡片结束 </a> 后紧跟空白行 + 下一组 <h2 class="sec-title">按行业看
anchor = '''<a class="card reveal" style="--d:120ms" href="../articles/free-wechat-auto-reply/">'''
i = t.find(anchor)
assert i > 0, "free card anchor missing"
end = t.find("</a>", i) + len("</a>")
new_cards = '''
<a class="card reveal" href="../articles/weixin-auto-reply-bot-pick/">
<div class="ic-box"><svg viewBox="0 0 24 24"><rect x="4" y="7" width="16" height="12" rx="3"/><path d="M8 11h.01M16 11h.01M8 15h8"/><path d="M12 7V4"/></svg></div>
<h3>微信自动回复机器人怎么弄</h3>
<p>2026 软件选择与免费下载指南</p>
<div class="taglist"><span>机器人</span><span>选型</span></div>
</a>
<a class="card reveal" style="--d:60ms" href="../articles/wecom-auto-reply-where-set/">
<div class="ic-box b"><svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/></svg></div>
<h3>企业微信自动回复在哪里设置</h3>
<p>欢迎语与机器人开启步骤</p>
<div class="taglist"><span>设置位置</span><span>欢迎语</span></div>
</a>'''
t = t[:end] + new_cards + t[end:]

with open(p, "w", encoding="utf-8", newline="\n") as f: f.write(t)
print("[OK] articles/index.html: numberOfItems=40, +2 ListItem, +2 卡片")

# ---- llms.txt ----
p2 = os.path.join(root, "llms.txt")
with open(p2, encoding="utf-8") as f: t2 = f.read()
# 在「微信自动回复怎么设置（分步教程）」行后插入
anchor2 = "- [微信自动回复怎么设置（分步教程）](https://dingdang.asia/microai/articles/weixin-auto-reply-setup/)："
i = t2.find(anchor2)
assert i > 0, "llms anchor missing"
eol = t2.find("\n", i)
add = ("\n- [微信自动回复机器人怎么弄（2026 选型与免费下载）](https://dingdang.asia/microai/articles/weixin-auto-reply-bot-pick/)：机器人三类路线、好机器人看四点、四步上手、免费层与避坑"
       "\n- [企业微信自动回复在哪里设置（欢迎语与开启步骤）](https://dingdang.asia/microai/articles/wecom-auto-reply-where-set/)：官方欢迎语与 AI 知识库答疑两种入口的查找位置与开启步骤")
t2 = t2[:eol] + add + t2[eol:]
with open(p2, "w", encoding="utf-8", newline="\n") as f: f.write(t2)
print("[OK] llms.txt: +2 指南文章")
