#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""第二轮补漏：第一轮未命中的精确文本 + 新发现的过时降级链文案。"""
import sys, os
root = sys.argv[1]
REPL = [
 # index.html 过时降级链（811/1008/1009/1112/1237）
 ("index.html", "微客AI设计为不冷场。知识库命中 → 直接发实质答案(报价/型号); 未命中 → 智能留言, 客户感知是稍等核实一下。设计上不会出现额度/套餐/机器人字样。", "额度用完即停止自动回复，买加油包或升级套餐后立即恢复；什么都不买，次月额度刷新后自动继续。不会偷偷降级，主页顶部会明确提示。"),
 ("index.html", "双重兜底：命中知识库直接给出实质答案；没命中就转留言提醒你，客户不会觉得没人接，也看不到机器人字样。", "额度用完即停止自动回复，主页顶部明确提示；买加油包或升级套餐后立即恢复，不会偷偷降级。"),
 ("index.html", "<div class=\"taglist\"><span>知识库秒答</span><span>智能留言</span></div>", "<div class=\"taglist\"><span>用完即停</span><span>即充即恢复</span></div>"),
 ("index.html", "额度用尽后知识库直答、留言模式不扣额度。", "额度用完即停止自动回复，买加油包或升级后立即恢复。"),
 ("index.html", "微客AI设计为不冷场。知识库命中 → 直接发实质答案（报价/型号）；未命中 → 智能留言，客户感知是稍等核实一下。设计上不会出现「额度 / 套餐 / 机器人」字样。", "额度用完即停止自动回复，买加油包或升级套餐后立即恢复；什么都不买，次月额度刷新后自动继续。主页顶部会明确提示，不会偷偷降级。"),
 # download/index.html 标题（与 download.html 不同，是通用标题）
 ("download/index.html", "微客AI助手下载 - Windows 个微企微双端 AI 自动回复软件 (注册即用永久免费层)", "微客AI助手下载 - Windows 微信生态多场景 AI 智能客服软件 (注册即用永久免费层)"),
 # features 891 整段
 ("features/index.html", "额度用尽后命中知识库直答不扣。标准版 / 专业版每月额度整月到账（2,000 / 6,000 条），天天有人接不断档；额度耗尽也不冷场 —— 命中知识库继续实质秒答，未命中转留言模式，客户听到的是「稍等核实一下」，不会看到「额度不足」或「机器人」字样。", "额度用完即停止自动回复，买加油包或升级后立即恢复。标准版 / 专业版每月额度整月到账（2,000 / 6,000 条）；进阶场景在专业版及以上解锁。"),
 # terms 849 真实文本（用关键词截断匹配）
 ("terms/index.html", "额度用尽后命中知识库仍可免费直答，未命中转留言模式", "额度用完即停止自动回复，买加油包或升级后立即恢复"),
 # llms.txt 15 行真实文本（半角括号）
 ("llms.txt", "(语音回复、天气、快递查询、企业微信端为专业版·畅享版专属)", "(语音回复、天气、快递查询、进阶场景为专业版·畅享版专属)"),
 # token-cost 858/895
 ("articles/weixin-ai-token-cost/index.html", "额度用完也不会冷场：知识库命中的问题继续秒答，未命中的进入留言模式，客户侧看不到额度、套餐这类字样。", "额度用完即停止自动回复，不会偷偷降级；买加油包或升级套餐后立即恢复，什么都不买次月额度刷新后自动继续。"),
 ("articles/weixin-ai-token-cost/index.html", "按条计费的方案不会。额度用完后，知识库命中的问题继续秒答，未命中的转留言模式，不产生意外账单。需要更多就升档或加 19.9 元 500 条的加油包，永久有效。", "按条计费的方案不会产生意外账单。额度用完即停止自动回复，买加油包或升级套餐后立即恢复；什么都不买，次月额度刷新后自动继续。需要更多可加 19.9 元 500 条的加油包，永久有效。"),
 # kefu-price 896 一句话总结
 ("articles/weixin-ai-kefu-price/index.html", "额度用尽后知识库直答不扣, 先免费注册免费用。", "额度用完即停止自动回复、买加油包或升级后立即恢复, 先免费注册免费用。"),
]
from collections import defaultdict
byfile = defaultdict(list)
for rel, old, new in REPL: byfile[rel].append((old,new))
hit=miss=0
for rel,pairs in byfile.items():
    path=os.path.join(root,rel)
    if not os.path.exists(path): print("[缺]",rel); continue
    with open(path,encoding="utf-8") as f: txt=f.read()
    orig=txt; ch=0
    for old,new in pairs:
        n=txt.count(old)
        if n==0: print("[未命中]",rel,":",old[:55]); miss+=1
        else: txt=txt.replace(old,new); ch+=n; hit+=n
    if txt!=orig:
        with open(path,"w",encoding="utf-8",newline="\n") as f: f.write(txt)
        print("[已改]",rel,ch,"处")
print(f"\n第二轮: 命中 {hit}, 未命中 {miss}")
