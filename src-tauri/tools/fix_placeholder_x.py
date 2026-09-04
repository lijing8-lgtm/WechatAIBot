# A7-2(老板 9/2 拍板): 清理 KB 答案与 persona 示例中的 X 占位符
# 根因: kb_direct 原文照发 + persona few-shot 示例带 X → 客户看到 "X 小时内答复"
# 用法: python fix_placeholder_x.py <data_dir> [<data_dir2> ...]
import json, sys, re

KB_FIX = {
    "客户要求老板特批价/打折": "\"我做不了主，我帮您和老板申请下，最晚今天给您答复\"",
    "客户要商业敏感信息": "\"这个不太方便说，公开资料里应该能查到，您稍后我发您链接\"",
    "客户问隐私/敏感信息": "\"抱歉这个不在我能说的范围内，您走官方渠道查询最稳妥\"",
    "客户用\"算了吧\"": "\"哥/姐别这么说，您的事我能帮一定帮，您给我个机会\"",
    "客户骂脏话/极度激动": "\"您说的我都理解，您看这样行不行：我先帮您把问题反馈给老板，您看能不能接受\"",
    "客户透露家暴/被控制": "\"您说的情况我帮您转给老板，情况紧急也可以拨打 110 求助\"",
    "客户跑题聊无关话题": "\"您说的有意思～不过咱们先把正事搞定，您看？\"",
    "客户要求立刻处理（但需时）": "\"我理解您急，但这事我帮您催下老板，今天内给您明确答复\"",
    "客户发\"？\"或无语": "\"我在呢，您说～ 是刚才那件事吗？\"",
    "客户发图片不说话": "\"收到，您是想咨询图片里的东西吗？\"",
}
# 通用兜底: 残留的 "X 小时内" / "X 渠道" 等
GEN = [
    (re.compile(r"X 小时内"), "尽快"),
    (re.compile(r"X 渠道"), "官方渠道"),
    (re.compile(r"了解 X 吗"), "了解这个吗"),
    (re.compile(r"X 问题"), "正事"),
    (re.compile(r"是 X 这件事"), "是刚才那件事"),
    (re.compile(r"拨打 X 求助"), "拨打 110 求助"),
    (re.compile(r"我帮您 X，"), "我帮您处理，"),
]

# persona: 示例话术里的 X 占位 → 中文括号占位 (LLM 不会照搬括号占位给客户, 会自行具体化)
def fix_persona_prompt(s):
    s = s.replace("'您是 X 天内的老客户", "'您是近 X 天内的老客户".replace("X 天", "几天"))
    s = s.replace("'订单号 X, 我帮您备注 X", "'订单号发我，我帮您备注好")
    s = s.replace("需要 X 时间", "需要多久")
    s = s.replace("'这是 X 已知问题, 已在 Y ", "'这是已知问题, 已在修复 ")
    s = s.replace("'X 是另一个产品", "'那个是另一个产品")
    s = s.replace("基于 X 考虑", "基于整体考虑")
    s = s.replace("'X 月 X 日 X 点, 地点 X", "'把时间地点跟您确认一遍")
    s = s.replace("'原 X 改到 X", "'把原定时间改到新时间")
    s = s.replace("'X 月 X 日放假, 老板 X 日", "'按老板通知的放假时间为准")
    s = s.replace("'X 月 X 日 X 点来店", "'跟您约好来店时间")
    s = s.replace("'首付 X, 月供 X, 我帮您算", "'首付月供我帮您详细算一版")
    s = s.replace("'您觉得 X 和 Y 哪个更适合?'", "'您觉得这两款哪个更适合?'")
    s = s.replace("'本期报名送 X, 截止 X 月 X 日", "'本期报名有赠品，名额有期限")
    s = s.replace("'我帮您备注 X, X 天内联系您安排开", "'我帮您备注好，这两天联系您安排")
    return s

for d in sys.argv[1:]:
    # 1) kb_unified.json
    p = d + "/kb_unified.json"
    try:
        data = json.load(open(p, encoding="utf-8"))
        n = 0
        for it in data.get("entries", []):
            q = it.get("q", "")
            a = it.get("a", "")
            if q in KB_FIX and a != KB_FIX[q]:
                it["a"] = KB_FIX[q]; n += 1
            elif "X" in a:
                for rx, rep in GEN:
                    a = rx.sub(rep, a)
                if a != it["a"]:
                    it["a"] = a; n += 1
        json.dump(data, open(p, "w", encoding="utf-8"), ensure_ascii=False, indent=1)
        left = sum(1 for it in data["entries"] if "X" in it.get("a", ""))
        print(p, "fixed", n, "left_with_X", left)
    except FileNotFoundError:
        print(p, "skip (missing)")
    # 2) persona.json
    p = d + "/persona.json"
    try:
        data = json.load(open(p, encoding="utf-8"))
        n = 0
        for pr in data.get("presets", []):
            s = pr.get("system_prompt", "")
            s2 = fix_persona_prompt(s)
            if s2 != s:
                pr["system_prompt"] = s2; n += 1
        json.dump(data, open(p, "w", encoding="utf-8"), ensure_ascii=False, indent=1)
        left = sum(pr["system_prompt"].count("X") for pr in data["presets"])
        print(p, "fixed", n, "presets, residual X chars:", left)
    except FileNotFoundError:
        print(p, "skip (missing)")
    # 3) few_shot_business.json (话术示例同样可能带 X)
    for fs in ("few_shot_business.json", "few_shot_goutoujunshi.json"):
        p = d + "/" + fs
        try:
            data = json.load(open(p, encoding="utf-8"))
            n = 0
            for it in data:
                o = it.get("output", "")
                if "X" in o:
                    it["output"] = fix_persona_prompt(o); n += 1
            json.dump(data, open(p, "w", encoding="utf-8"), ensure_ascii=False, indent=1)
            print(p, "fixed", n)
        except FileNotFoundError:
            print(p, "skip (missing)")
