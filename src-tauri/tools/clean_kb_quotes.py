# A10(老板 9/2 14:42 拍板): KB 数据清洗
# 污染实锤: goutoujunshi 来源条目 answer 整体被英文双引号包裹 (62/63),
#   且个别条目尾部带中文括号元噪声如 "（澄清请求）" — 这些是方法论笔记, 不是话术
# 清洗规则:
#   1. 剥成对的首尾英文双引号 (可能多于一层)
#   2. 剥尾部中文括号元噪声 (2-8 字, 如 （澄清请求）/（报价话术）), 再剥残留引号
#   3. 剥内部剩余英文双引号 (防 Direct/InPrompt 文本带杂字符)
#   4. 仅改 answer, q/keywords 等字段不动
# 用法: python clean_kb_quotes.py <kb_unified.json 路径>
import json, io, re, sys

path = sys.argv[1]
raw = io.open(path, encoding='utf-8').read()
d = json.loads(raw)

meta_tail = re.compile(r'（[^（）]{2,8}）\s*$')

changed = 0
samples = []
for it in d.get('entries', []):
    old = it.get('a', '')
    if not old:
        continue
    a = old
    # 1. 剥成对首尾引号 (循环防多层)
    while len(a) >= 2 and a[0] == '"' and a[-1] == '"':
        a = a[1:-1].strip()
    # 2. 剥尾部中文括号元噪声 + 再剥可能残留的尾部引号
    while True:
        b = meta_tail.sub('', a).strip()
        b = b.rstrip('"').strip()
        if b == a or not b:
            break
        a = b
    # 3. 剥内部残留英文双引号
    a = a.replace('"', '')
    if a != old:
        it['a'] = a
        changed += 1
        if len(samples) < 6:
            samples.append((it.get('q', '')[:18], old[:45], a[:45]))

io.open(path, 'w', encoding='utf-8').write(json.dumps(d, ensure_ascii=False, indent=2))
print('entries:', len(d.get('entries', [])), 'changed:', changed)
for q, o, n in samples:
    print('---', q)
    print('  old:', o)
    print('  new:', n)
# 验证: 清洗后不应再有任何英文双引号在 answer 里
left = [it for it in d['entries'] if '"' in it.get('a', '')]
print('answer still with dquote:', len(left))
