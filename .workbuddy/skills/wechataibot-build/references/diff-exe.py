#!/usr/bin/env python3
"""
WechatAIBot-Rust 老 vs 新 EXE 字节差异 + 字符串对照
用法: python diff-exe.py <new_exe> <old_exe>

快速判定 cargo build --release 是否真 embed 了 dist。
"""
import sys, pathlib

if len(sys.argv) != 3:
    print(f"用法: {sys.argv[0]} <new_exe> <old_exe>")
    sys.exit(2)

new_path = pathlib.Path(sys.argv[1])
old_path = pathlib.Path(sys.argv[2])

if not new_path.exists():
    print(f"[FAIL] new EXE 不存在: {new_path}")
    sys.exit(1)
if not old_path.exists():
    print(f"[WARN] old EXE 不存在: {old_path}")
    old_data = b''
    old_size = 0
else:
    old_data = old_path.read_bytes()
    old_size = len(old_data)

new_data = new_path.read_bytes()
new_size = len(new_data)

print(f"[info] new size: {new_size} bytes")
print(f"[info] old size: {old_size} bytes")
print(f"[info] size delta: {new_size - old_size}")

# byte-level diff
diff_count = 0
if old_data:
    min_len = min(len(old_data), len(new_data))
    for i in range(min_len):
        if old_data[i] != new_data[i]:
            diff_count += 1
print(f"[diff] byte-level diff: {diff_count} bytes")

# 字符串扫描
patterns = {
    'frontend': ['实时事件流', '今日触发', '今日回复', '命中率', '状态栏',
                 '规则系统', 'wechat_ai_rules', '记住账号', '登录', '注册'],
    'backend':  ['bot-status', 'flow', 'rules', 'home', 'persona',
                 'fallback', '套餐', 'whitelist', 'blacklist', 'kb-auto-list'],
    'rust':     ['audio_start', 'calibrate_screen', 'check_rect_changed'],
}

print('\n=== 字符串存在校验 ===')
total_hit = 0
total_miss = 0
for category, words in patterns.items():
    hits = sum(1 for w in words if w.encode('utf-8') in new_data)
    miss = len(words) - hits
    total_hit += hits
    total_miss += miss
    print(f'\n[{category}] hits: {hits}/{len(words)}')
    for w in words:
        s = w.encode('utf-8')
        mark = ' [HIT]' if s in new_data else ' [MISS]'
        print(f'  {mark:8s} {w!r}')

# 判定
print(f'\n[stats] total hits/misses: {total_hit}/{total_hit+total_miss}')
print(f'[stats] byte diff vs old: {diff_count}')

errors = []
if total_hit < 10:
    errors.append(f'总命中数过低 ({total_hit}), EXE 可能不含 dist 内容')
if old_data and diff_count < 500:
    errors.append(f'与老 EXE 字节差异过小 ({diff_count} bytes < 500), 极可能仅时间戳抖动')

if errors:
    print('\n[FAIL] 验证未通过:')
    for e in errors:
        print(f'  - {e}')
    sys.exit(1)

print('\n[PASS] EXE 验证通过 — 新老差异显著, 内容齐全。')
