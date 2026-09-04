#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""行业 KB 套包统一自检 (四包交叉校验)

用法: python tools/check_packs.py
检查项:
  A 结构: 必填字段 / entries 非空
  B 字段: source 必须 manual (kb.rs:226 只认 goutoujunshi/business, 其它静默丢弃)
  C 话术: 无 {{占位符}} / 无句号 / 无禁用词
  D 命中: keywords >= 4
  E 拟人: 答案必须带反问 (? 或 ？)
  F 跨包: 同行业包内 q 不重复
  G 跨包: keywords 跨包重复 (base_common vs 行业包) —— 会造成抢命中
  H 危险: keywords 含跨行业歧义词 (上门/预约/改约 等)
"""
import json, os, sys, io, collections

sys.stdout.reconfigure(encoding='utf-8')

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PACKS = os.path.join(ROOT, 'src-tauri', 'data', 'packs')

FORBIDDEN = ['亲', '您好', '感谢您的咨询', '祝您生活愉快']

# ---- E 反问规则 (按 category 分类, 不是一刀切) ----
# 实测依据: 微信真人客服的真实行为
#   必须反问: 推进对话的场景 (业务问答/冲突/共情/拒绝) —— 单方面陈述=机器人感
#   安全类:   必须反问, 但反问内容是"确认当事人安全/引导求助", 这是责任不是拟人
#   豁免:     礼仪收尾 (谢谢/晚安/收到/在吗/随便看看) —— 真人也不加问号, 加反而假
REVERSE_REQUIRED = {'售前', '售后', '基础信息', '议价', '冲突', '共情',
                    '尴尬', '边界', '拒绝', '安全', '对话',
                    # 行业包自定义 category 一律要求反问
                    }
REVERSE_EXEMPT = {'寒暄'}
# 豁免的具体条目 (q 精确匹配)
REVERSE_EXEMPT_Q = {
    '客户说"谢谢"', '客户发"晚安"', '客户说"收到/好的"', '在吗',
    '客户说"随便看看"', '客户说"算了我自己处理"', '客户发"？"或无语',
}

# ---- I 短核心词规则 (实测: 两条链路都是子串包含, 无分词) ----
# kb.rs:453 与 kb_matcher.rs:141 均为 msg.contains(&kw), 无分词/无 BM25
# 推论: keyword 是"客户消息里的子串片段", 不是"语义标签"
#   - 长整句 keyword 客户必须一字不差打出才命中 -> 召回极脆弱
#   - 每条必须有 >=2 个 <=3 字的核心短词兜底
MIN_SHORT_KW = 2        # 每条至少几个短核心词
SHORT_KW_MAXLEN = 3     # 短核心词的最大字数
# 跨行业歧义词: 出现在 keywords 里会跨行业抢命中, 必须配合限定词使用
AMBIGUOUS = [
    '上门',      # 通用层=威胁闹事 / 上门服务行业=正常服务
    '预约',      # 到店=排期 / 上门=派单 / 通用=档期
    '改约', '改时间', '换个时间',  # 到店 vs 上门 语义不同
    '报价', '多少钱', '价格', '收费',  # 各行业报价口径不同
]

# 允许出现在特定包里的歧义词 (白名单: (industry, kw))
AMBIG_ALLOW = {
    ('onsite', '上门'), ('onsite', '预约'), ('onsite', '改约'),
    ('onsite', '改时间'), ('onsite', '换个时间'), ('onsite', '报价'),
    ('onsite', '多少钱'), ('onsite', '价格'), ('onsite', '收费'),
    ('local_store', '预约'), ('local_store', '改约'), ('local_store', '改时间'),
    ('local_store', '换个时间'), ('local_store', '报价'), ('local_store', '多少钱'),
    ('local_store', '价格'), ('local_store', '收费'),
    ('ecommerce', '报价'), ('ecommerce', '多少钱'), ('ecommerce', '价格'),
    # A14 新 4 包 (9/3): 行业内部语义明确即放行; 行业包一次只激活一个, 互撞不存在
    ('b2b', '报价'), ('b2b', '多少钱'), ('b2b', '价格'), ('b2b', '收费'),
    ('edu', '预约'), ('edu', '改约'), ('edu', '改时间'), ('edu', '换个时间'),
    ('edu', '报价'), ('edu', '多少钱'), ('edu', '价格'), ('edu', '收费'), ('edu', '上门'),
    ('custom', '预约'), ('custom', '改约'), ('custom', '改时间'), ('custom', '换个时间'),
    ('custom', '报价'), ('custom', '多少钱'), ('custom', '价格'), ('custom', '收费'), ('custom', '上门'),
    ('realestate', '预约'), ('realestate', '改约'), ('realestate', '改时间'), ('realestate', '换个时间'),
    ('realestate', '报价'), ('realestate', '多少钱'), ('realestate', '价格'), ('realestate', '收费'),
}

REQUIRED_PACK = ['pack_version', 'industry', 'name', 'icon', 'description',
                 'author', 'updated_at', 'persona', 'entries']


def _is_normal_qin(a):
    """判断答案里的「亲」是不是正常词汇 (亲自/亲爱/亲人/亲戚), 而非客服腔称呼"""
    ok = ('亲自', '亲爱', '亲人', '亲戚', '亲眼', '亲手', '亲生', '亲切')
    idx, res = 0, True
    while True:
        i = a.find('亲', idx)
        if i < 0:
            break
        if not any(a.startswith(w, i) for w in ok):
            res = False
            break
        idx = i + 1
    return res


def norm_qm(s):
    """问号归一: 全角? 与半角? 视为同一字符, 用于反问检测"""
    return s.replace('？', '?')


def main():
    errs, warns = [], []
    files = sorted(f for f in os.listdir(PACKS) if f.endswith('.json'))
    if not files:
        print('!! packs 目录为空'); return 1

    packs = {}
    for fn in files:
        p = os.path.join(PACKS, fn)
        try:
            d = json.load(io.open(p, encoding='utf-8'))
        except Exception as ex:
            errs.append('[%s] JSON 解析失败: %s' % (fn, ex)); continue
        packs[fn] = d

        # A 结构
        for k in REQUIRED_PACK:
            if k not in d:
                errs.append('[%s] 缺字段 %s' % (fn, k))
        ents = d.get('entries', [])
        if not ents:
            errs.append('[%s] entries 为空' % fn)

        # persona 结构
        pe = d.get('persona')
        if pe is not None:
            for k in ('id', 'name', 'scene', 'icon', 'description', 'system_prompt'):
                if k not in pe:
                    errs.append('[%s] persona 缺字段 %s' % (fn, k))

        seen_q = {}
        for i, e in enumerate(ents):
            q = e.get('q', ''); a = e.get('a', ''); kws = e.get('keywords', [])
            tag = '%s#%d %s' % (fn, i, q)

            # B source
            if e.get('source') != 'manual':
                errs.append('[B] %s source=%r (必须 manual)' % (tag, e.get('source')))
            # C 话术
            if '{{' in a:
                errs.append('[C] %s 含占位符' % tag)
            if '。' in a:
                errs.append('[C] %s 含句号' % tag)
            for w in FORBIDDEN:
                if w in a:
                    # "亲" 在 亲自/亲爱/亲人/亲戚 里是正常词, 不是客服腔
                    # 例: "老板亲自回复" —— 已确认是误报, 排除
                    if w == '亲' and _is_normal_qin(a):
                        continue
                    errs.append('[C] %s 禁用词「%s」' % (tag, w))
            # D keywords
            if len(kws) < 4:
                errs.append('[D] %s keywords 仅 %d 个' % (tag, len(kws)))
            # E 反问 (按 category 分类判断, 见文件头说明)
            cat = e.get('category', '')
            need_reverse = (cat in REVERSE_REQUIRED
                            or cat not in REVERSE_EXEMPT)
            if need_reverse and q not in REVERSE_EXEMPT_Q and '?' not in norm_qm(a):
                errs.append('[E] %s [%s] 需带反问' % (tag, cat))

            # I 短核心词兜底 (子串包含机制下, 没有短词 = 召回脆弱)
            short_kw = [k for k in kws if len(k.strip()) <= SHORT_KW_MAXLEN]
            if len(short_kw) < MIN_SHORT_KW:
                errs.append('[I] %s 仅 %d 个<=%d字核心词 (长整句无人一字不差打出) -> %s'
                            % (tag, len(short_kw), SHORT_KW_MAXLEN,
                               sorted(kws, key=len)[:3]))

            # F 包内 q 重复
            if q in seen_q:
                errs.append('[F] %s q 与 #%d 重复' % (tag, seen_q[q]))
            seen_q[q] = i

            # H 歧义词 (仅行业包自查; base_common 骨架靠权重让位给行业包, 架构层解决)
            is_base = fn.startswith('base_')
            if not is_base:
                for k in kws:
                    if k in AMBIGUOUS and (d.get('industry'), k) not in AMBIG_ALLOW:
                        errs.append('[H] %s keywords 含歧义词「%s」(跨行业会抢命中)' % (tag, k))
            # 问号 keywords 归一提示
            for k in kws:
                if '?' in norm_qm(k) and k not in ('?', '？'):
                    warns.append('%s keywords「%s」含问号, 客户实际很少打问号' % (tag, k))

    # G 跨包 keywords 重复
    # 只查 base_common vs 行业包 —— 这两个一定同时安装, 撞车是真抢命中
    # 行业包之间不同时安装 (一次只装一个行业), 互查是噪音, 故豁免
    kwmap = collections.defaultdict(set)
    for fn, d in packs.items():
        for e in d.get('entries', []):
            for k in e.get('keywords', []):
                kk = norm_qm(k).strip().lower()
                if kk:
                    kwmap[kk].add((fn, e.get('q', '')))
    for k, owners in sorted(kwmap.items()):
        fns = set(f for f, _ in owners)
        if len(fns) > 1 and any(f.startswith('base_') for f in fns):
            detail = '; '.join('%s/%s' % (f, q) for f, q in sorted(owners))
            errs.append('[G] keyword「%s」公共层与行业包撞车 -> %s' % (k, detail))

    # 汇总
    print('=' * 66)
    for fn, d in packs.items():
        ents = d.get('entries', [])
        cats = collections.Counter(e.get('category', '') for e in ents)
        print('%-32s %2d 条  %s' % (fn, len(ents), dict(cats)))
    print('=' * 66)
    if errs:
        print('待修 %d 项:' % len(errs))
        for x in errs: print('  x ' + x)
    else:
        print('PASS: 无待修项')
    if warns:
        print('提示 %d 项:' % len(warns))
        for x in warns: print('  ! ' + x)
    return 1 if errs else 0


if __name__ == '__main__':
    sys.exit(main())
