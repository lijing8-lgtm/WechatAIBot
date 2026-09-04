# -*- coding: utf-8 -*-
# 验证 4 份素材文本层可被正常抽取（软件上传入事实卡的前提）
import os
OUT = os.path.dirname(os.path.abspath(__file__))

# --- DOCX ---
from docx import Document
d = Document(os.path.join(OUT, "空调故障代码对照手册.docx"))
paras = [p.text for p in d.paragraphs if p.text.strip()]
print("[DOCX] 段落数:", len(paras), "表格数:", len(d.tables))
hit = [p for p in paras if "化霜" in p or "E6" in p]
print("[DOCX] 抽查关键词命中:", len(hit), "条")
t0 = d.tables[0]
print("[DOCX] 表1首行:", [c.text for c in t0.rows[0].cells])
for r in t0.rows:
    cells = [c.text for c in r.cells]
    if cells and cells[0] == "E6":
        print("[DOCX] 格力E6行:", cells)
        break

# --- PDF 文本层 ---
try:
    from pypdf import PdfReader
    rd = PdfReader(os.path.join(OUT, "老陈家电维修_价目表.pdf"))
    txt = "".join((pg.extract_text() or "") for pg in rd.pages)
    print("[PDF] 页数:", len(rd.pages), "抽取字符数:", len(txt))
    for kw in ["上门费", "高空作业", "加氟", "保修"]:
        print("  关键词", kw, "=>", "命中" if kw in txt else "缺失")
except Exception as e:
    print("[PDF] pypdf 抽取失败(可能软件用别的解析器):", e)

# --- TXT ---
with open(os.path.join(OUT, "老陈客服FAQ话术.txt"), encoding="utf-8") as f:
    t = f.read()
print("[TXT] 字符数:", len(t), "| 问答条数:", t.count("问："))
