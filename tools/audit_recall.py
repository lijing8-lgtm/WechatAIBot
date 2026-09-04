# -*- coding: utf-8 -*-
"""套包召回率审计 —— 复刻线上真实匹配链路 kb_matcher.rs

为什么需要这个工具
------------------
线上回复走的是 reply_pipeline.rs:219 `KbMatcher::search(&kb_entries, ...)`,
条目来自 kb.rs:378 `kb_entries_snapshot()`。它的算法是:

  1) 关键词命中  kb_matcher.rs:134  msg.contains(kw)   —— 命中即 return, 只算第一个
                                   msg长度 <= kw长度*2 ? 1.0 : 0.9
  2) 精确匹配    kb_matcher.rs:155  msg == question(按 | 拆分)        -> 1.0
  3) 模糊匹配    kb_matcher.rs:166  question长度>=3 且 双向 contains
                                   -> 0.5 + 0.3 * (min_len/max_len)
  4) 覆盖度匹配  kb_matcher.rs:190  中文逐字(去停用词)命中比例 >= 0.34
                                   -> 0.3 + 0.5 * coverage

注意与 kb_search_unified (kb.rs:422) 的区别, 别建模错:
  - kb_search_unified 是 每条 keyword +10、q 命中 +20、可累加 —— 线上不用它
  - kb_matcher 是 首个命中的 keyword 就 return, 不可累加, 分数 0.9/1.0
  - 两边排序都只看 score, 都不读 priority (kb.rs:433 / kb_matcher.rs:123)

平局语义: Rust `sort_by` 是稳定排序, 同分保留容器顺序。
kb_entries_snapshot 的 push 顺序是 KB_GENERAL(公共层) -> auto -> goutoujunshi
-> business。行业套包若追加在末尾, 则**所有平局都判给公共层**。
本工具默认按这个悲观顺序建容器 (公共层在前), 除非 --pack-first。

用法
----
  # 单包自检 (默认用每条自己的 q 当用例)
  python tools/audit_recall.py src-tauri/data/packs/industry_local_store.json

  # 联合实测 (公共层 + 行业包, 真实运行态) —— 推荐, 价值最高
  python tools/audit_recall.py src-tauri/data/packs/industry_local_store.json \
      --base src-tauri/data/packs/base_common.json --joint

  # 用改写说法集 (盲造, 未在写 keyword 时看过, 才能测出泛化能力)
  python tools/audit_recall.py <pack> --joint --cases cases.json

cases.json 格式: { "<条目 q>": ["客户说法1", "客户说法2", ...], ... }
"""
import argparse
import json
import string
import sys

# ---- kb_matcher.rs 常量 ----
KEYWORD_BASE_SCORE = 0.9
KEYWORD_SHORT_SCORE = 1.0
EXACT_SCORE = 1.0
FUZZY_BASE_SCORE = 0.5
FUZZY_RATIO_WEIGHT = 0.3
COVERAGE_MIN = 0.34
COVERAGE_BASE_SCORE = 0.3
COVERAGE_WEIGHT = 0.5

STOP = "的是了吗呢啊吧呀是什么怎有个在这那我你他她它们不要会能就都也还很对把被让给上下着过与和之其为可以什么怎么哪"


def coverage_units(msg):
    """复刻 kb_matcher.rs coverage_units: 中文逐字, 字母数字按连续段, 去停用词"""
    s = msg.lower()
    units, buf = [], ""
    for c in s:
        isalnum = c.isascii() and c.isalnum()
        dot = (c == '.' and buf and buf[-1].isdigit())
        if isalnum or dot:
            buf += c
        else:
            if buf:
                units.append(buf)
                buf = ""
            is_punct = c in string.punctuation and c.isascii()
            if not c.isspace() and not is_punct and c not in STOP:
                units.append(c)
    if buf:
        units.append(buf)
    return units


def score_entry(entry, msg):
    """复刻 kb_matcher.rs score_entry, 返回 (score, reason, matched_kw) 或 None"""
    msg = msg.strip()
    lmsg = msg.lower()

    # 1) 关键词命中 —— 首个命中即返回, 不累加
    for kw in entry.get("keywords", []):
        kw = kw.strip()
        if not kw:
            continue
        if lmsg.count(kw.lower()):
            score = KEYWORD_SHORT_SCORE if len(msg) <= len(kw) * 2 else KEYWORD_BASE_SCORE
            return score, "keyword", kw

    # 2) 精确匹配
    for q in entry["q"].split("|"):
        q = q.strip()
        if q and msg.lower() == q.lower():
            return EXACT_SCORE, "exact", None

    # 3) 模糊匹配
    for q in entry["q"].split("|"):
        q = q.strip()
        if len(q) < 3:
            continue
        lq = q.lower()
        if lmsg.count(lq) or lq.count(lmsg):
            lo, hi = sorted((len(msg), len(q)))
            ratio = lo / hi
            return FUZZY_BASE_SCORE + FUZZY_RATIO_WEIGHT * ratio, "fuzzy", None

    # 4) 覆盖度匹配
    units = coverage_units(msg)
    if len(units) >= 2:
        hay = (entry["q"] + " " + entry.get("source_ref", "")).lower()
        hit = sum(1 for u in units if hay.count(u))
        coverage = hit / len(units)
        if coverage >= COVERAGE_MIN:
            return COVERAGE_BASE_SCORE + COVERAGE_WEIGHT * coverage, "coverage", None

    return None


def search(entries, msg, top_k=3):
    """复刻 KbMatcher::search —— 稳定排序, 同分保留容器顺序"""
    results = []
    for i, e in enumerate(entries):
        r = score_entry(e, msg)
        if r is not None:
            results.append((r[0], i, e, r[1], r[2]))
    results.sort(key=lambda x: (-x[0], x[1]))  # 分数降序, 同分按容器顺序
    return results[:top_k]


def load_pack(path, tag):
    d = json.load(open(path, encoding="utf-8"))
    out = []
    for e in d.get("entries", []):
        out.append({
            "q": e["q"], "a": e.get("a", ""), "keywords": e.get("keywords", []),
            "source_ref": e.get("source_ref", ""), "tag": tag,
        })
    return out, d


def main():
    ap = argparse.ArgumentParser(description="套包召回率审计 (复刻 kb_matcher.rs)")
    ap.add_argument("pack", help="行业套包 JSON 路径")
    ap.add_argument("--base", help="公共层 JSON 路径 (--joint 时用)")
    ap.add_argument("--joint", action="store_true",
                    help="联合加载公共层+套包, 测真实运行态")
    ap.add_argument("--cases", help="改写说法集 JSON: {条目q: [客户说法, ...]}")
    ap.add_argument("--pack-first", action="store_true",
                    help="假设套包在容器中排在公共层之前 (默认排在后面=悲观)")
    ap.add_argument("--topk", type=int, default=3)
    ap.add_argument("--show-ok", action="store_true", help="也打印命中的用例")
    args = ap.parse_args()

    pack_entries, pack_doc = load_pack(args.pack, "pack")
    base_entries = []
    if args.joint:
        if not args.base:
            print("[错误] --joint 需要 --base", file=sys.stderr)
            return 2
        base_entries, _ = load_pack(args.base, "base")

    entries = (pack_entries + base_entries) if args.pack_first else (base_entries + pack_entries)

    # 用例
    if args.cases:
        cases_doc = json.load(open(args.cases, encoding="utf-8"))
        cases = [(m, q) for q, msgs in cases_doc.items() for m in msgs]
    else:
        print("[提示] 未传 --cases, 退化为自测: 用每条自己的 q 当客户说法。")
        print("       这只能验证「条目能否答对自己的问题」, 测不出泛化能力。")
        print("       要测真实召回, 请盲造改写说法集 (写 keyword 时不看它)。\n")
        cases = [(e["q"], e["q"]) for e in pack_entries]

    stat = {"hit": 0, "miss": 0, "wrong": 0, "tie": 0}
    rows = []
    for msg, expect in cases:
        res = search(entries, msg, args.topk)
        if not res:
            stat["miss"] += 1
            rows.append((msg, expect, None, 0, "-", "漏答"))
            continue
        top = res[0][0]
        tied = [r for r in res if abs(r[0] - top) < 1e-9]
        want = [r for r in tied if r[2]["tag"] == "pack" and r[2]["q"] == expect]
        if len(tied) > 1 and not want:
            stat["tie"] += 1
            rows.append((msg, expect, tied[0][2], top, tied[0][3],
                         "平局(判给%s「%s」)" % (tied[0][2]["tag"], tied[0][2]["q"])))
        elif want:
            stat["hit"] += 1
            rows.append((msg, expect, want[0][2], top, want[0][3], "命中"))
        else:
            stat["wrong"] += 1
            rows.append((msg, expect, res[0][2], top, res[0][3], "错配"))

    total = len(cases)
    print("=" * 92)
    print("审计对象: %s" % args.pack)
    print("模式: %s   容器顺序: %s" % (
        "联合(公共层+套包)" if args.joint else "单包",
        "套包在前" if args.pack_first else "公共层在前(悲观, 平局判给公共层)"))
    print("条目: 套包 %d 条%s" % (
        len(pack_entries),
        " + 公共层 %d 条" % len(base_entries) if args.joint else ""))
    print("=" * 92)

    for msg, expect, got, score, reason, verdict in rows:
        if verdict == "命中" and not args.show_ok:
            continue
        gq = got["q"] if got else "-"
        gt = got["tag"] if got else "-"
        print("  [%s] %-26s -> %s「%s」 %.2f (%s)" % (verdict, msg, gt, gq, score, reason))

    print("-" * 92)
    bad = stat["miss"] + stat["wrong"]
    print("  用例 %d 条:  命中 %d (%.0f%%) | 错配 %d | 漏答 %d | 平局 %d" % (
        total, stat["hit"], stat["hit"] * 100.0 / total if total else 0,
        stat["wrong"], stat["miss"], stat["tie"]))
    print("  不可用率(错配+漏答+平局): %.0f%%" % (
        (bad + stat["tie"]) * 100.0 / total if total else 0))

    # 结构体检
    print("-" * 92)
    warn = []
    for e in pack_entries:
        for kw in e["keywords"]:
            if len(kw) <= 1:
                warn.append((e["q"], kw, "单字词, 极易误伤"))
    if warn:
        print("  [警告] 单字 keyword %d 个:" % len(warn))
        for q, kw, why in warn[:10]:
            print("      %s -> 「%s」 (%s)" % (q, kw, why))
    lens = [len(k) for e in pack_entries for k in e["keywords"]]
    if lens:
        print("  keyword 平均 %.1f 字 (共 %d 个), >=6 字 %d 个" % (
            sum(lens) / len(lens), len(lens), sum(1 for l in lens if l >= 6)))
    print("=" * 92)
    return 0


if __name__ == "__main__":
    sys.exit(main())
