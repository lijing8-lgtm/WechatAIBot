# -*- coding: utf-8 -*-
"""A28-4 周报脚本: 读 history.db 统计回复话术六指标 + 穿帮词命中。

指标口径 (对 bot_reply 计算):
  1. 尾哈率      —— 以"哈"结尾的回复占比
  2. 您好开头率  —— 以"您好"开头的回复占比
  3. 带问号率    —— 含 ?/? 的回复占比
  4. 平均回复长度 —— bot_reply 字符数均值
  5. 句号结尾率  —— 以"。"或"."结尾的回复占比
  6. 单条>60字率 —— 长度超过 60 字的回复占比

穿帮词: 回复中出现暴露 AI 身份/内部机制的词, 逐词给出命中条数与样例。

触发→送达耗时: 预留字段。现网 history 表只有 created_at 单时间列,
待 reply_pipeline 落库 triggered_at/sent_at 后自动启用计算 (detect_latency_columns)。

用法:
  python tools/weekly_report.py [db路径] [--since 2026-08-27] [--json-out out.json]
  默认 db: C:\\WechatAI-Diag\\data\\history.db
"""
import argparse
import json
import sqlite3
import sys

DEFAULT_DB = r"C:\WechatAI-Diag\data\history.db"

# 穿帮词表 (可在 SLIP_WORDS 里增删)
SLIP_WORDS = [
    "作为AI", "我是AI", "我是人工智能", "人工智能", "语言模型",
    "转人工", "人工客服", "老板", "系统提示", "知识库", "人设", "提示词",
]

QUESTION_MARKS = ("?", "？")
PERIOD_MARKS = (".", "。")


def detect_latency_columns(con, table="history"):
    """触发→送达耗时预留: 表里出现 triggered_at + sent_at 两列时启用。"""
    cols = {r[1] for r in con.execute("PRAGMA table_info(%s)" % table)}
    if {"triggered_at", "sent_at"} <= cols:
        return ["triggered_at", "sent_at"]
    return []


def load_rows(db_path, since):
    con = sqlite3.connect(db_path)
    sql = "SELECT user_msg, bot_reply, source, created_at FROM history"
    args = []
    if since:
        sql += " WHERE created_at >= ?"
        args.append(since)
    rows = con.execute(sql, args).fetchall()
    latency_cols = detect_latency_columns(con)
    con.close()
    return rows, latency_cols


def rate(n, total):
    return round(n / total, 4) if total else 0.0


def compute(rows):
    replies = [r[1] for r in rows if r[1] and r[1].strip()]
    total = len(replies)
    m = {}
    m["回复条数"] = total
    if total == 0:
        return m
    end_ha = sum(1 for t in replies if t.rstrip().endswith("哈"))
    start_nh = sum(1 for t in replies if t.lstrip().startswith("您好"))
    has_q = sum(1 for t in replies if any(c in t for c in QUESTION_MARKS))
    end_period = sum(1 for t in replies if t.rstrip().endswith(tuple(PERIOD_MARKS)))
    over60 = sum(1 for t in replies if len(t) > 60)
    avg_len = sum(len(t) for t in replies) / total
    m["尾哈率"] = rate(end_ha, total)
    m["您好开头率"] = rate(start_nh, total)
    m["带问号率"] = rate(has_q, total)
    m["平均回复长度"] = round(avg_len, 1)
    m["句号结尾率"] = rate(end_period, total)
    m["单条>60字率"] = rate(over60, total)

    hits = {}
    for w in SLIP_WORDS:
        matched = [t for t in replies if w in t]
        if matched:
            hits[w] = {"条数": len(matched), "占比": rate(len(matched), total),
                       "样例": matched[0][:60]}
    m["穿帮词命中"] = hits
    m["穿帮词命中条数"] = sum(v["条数"] for v in hits.values())
    return m


def render_text(meta, m):
    lines = []
    lines.append("====== 周报话术指标 ======")
    lines.append("db: %s" % meta["db"])
    lines.append("时间范围: %s 起 (since=%s)" % (meta["data_range"], meta["since"] or "全部"))
    lines.append("回复条数: %d" % m.get("回复条数", 0))
    if not m.get("回复条数"):
        lines.append("(无数据)")
        return "\n".join(lines)
    lines.append("1. 尾哈率       : %.1f%%" % (m["尾哈率"] * 100))
    lines.append("2. 您好开头率   : %.1f%%" % (m["您好开头率"] * 100))
    lines.append("3. 带问号率     : %.1f%%" % (m["带问号率"] * 100))
    lines.append("4. 平均回复长度 : %.1f 字" % m["平均回复长度"])
    lines.append("5. 句号结尾率   : %.1f%%" % (m["句号结尾率"] * 100))
    lines.append("6. 单条>60字率  : %.1f%%" % (m["单条>60字率"] * 100))
    lines.append("穿帮词命中总条数: %d" % m["穿帮词命中条数"])
    for w, v in m["穿帮词命中"].items():
        lines.append("   - %s: %d 条 (%.1f%%) 如「%s」" % (w, v["条数"], v["占比"] * 100, v["样例"]))
    lines.append("触发→送达耗时: 预留字段 (现网表无耗时列, 落库后自动启用)")
    return "\n".join(lines)


def main():
    ap = argparse.ArgumentParser(description="周报话术六指标 + 穿帮词统计")
    ap.add_argument("db", nargs="?", default=DEFAULT_DB, help="history.db 路径")
    ap.add_argument("--since", default=None, help="起始时间 (ISO, 含), 如 2026-08-27")
    ap.add_argument("--json-out", default=None, help="JSON 结果输出文件路径")
    a = ap.parse_args()

    rows, latency_cols = load_rows(a.db, a.since)
    meta = {
        "db": a.db,
        "since": a.since,
        "data_range": (min(r[3] for r in rows), max(r[3] for r in rows)) if rows else "无数据",
        "latency_columns": latency_cols or "未落库(预留)",
    }
    m = compute(rows)
    out = {"meta": meta, "metrics": m,
           "latency_seconds": None}  # 预留字段
    js = json.dumps(out, ensure_ascii=False, indent=2)
    print(render_text(meta, m))
    if a.json_out:
        with open(a.json_out, "w", encoding="utf-8") as f:
            f.write(js)
        print("\nJSON 已写入: %s" % a.json_out)
    else:
        print("\n---- JSON ----")
        print(js)


if __name__ == "__main__":
    sys.exit(main())
