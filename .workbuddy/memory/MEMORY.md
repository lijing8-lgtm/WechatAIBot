# WechatAIBot-Rust — Project Memory

## 核心约束
- Tauri 2 + Svelte 5 + Vite 6 + Rust nightly-gnu
- 必须对齐 wechatbot.NET 8/23 alpha23 (`D:\minimax_backup\workspace\WechatAIBot\`), 与蜂答/叮当小宝无关
- 老板偏好"源码更新+部署二进制刷新、不每次出安装包"
- UI 改动必须截图验证实际生效 (`node ../.workbuddy/skills/wechataibot-build/scripts/verify-exe.mjs`)

## Build 流程规矩 (铁律, 2026-08-26 老板拍板建立)
**绝对不能省略任何一步, 否则 cargo build 白跑**:

1. `npm run build` — vite 编译 src → dist
2. `cd src-tauri; touch src/lib.rs src/main.rs` — 让 cargo 感知 src 改动
3. `cargo clean -p wechat-ai-bot` — 清本 crate 编译缓存 (含 proc-macro stale cache), 约 1.1GB
4. `cargo build --release --offline` — 完整重 build (~7-9min)
5. **`node ../.workbuddy/skills/wechataibot-build/scripts/verify-exe.mjs`** — 验证 EXE 内容
6. **verify pass 才算 build 完成**, 没有 pass 不要告诉老板

**绝对禁止**: 裸跑 `cargo build --release` 没 invalidation (会做无用功)
**绝对禁止**: 裸跑 `cargo clean` 不带 `-p` (会清 native deps 缓存, 下次 15+ 分钟)

## 关键路径
- 源码根: `D:\minimax_backup\workspace\WechatAIBot-Rust\`
- Rust entry: `src-tauri/src/main.rs` → `wechat_ai_bot_lib::run()` (lib.rs L974 是 `tauri::generate_context!()`)
- 前端 entry: `src/App.svelte` (1598 行, 含 17:54 首页 A 计划 + 规则页)
- dist 输出: `dist/assets/index-XXX.js + .css`
- GCC: `C:\MinGW\bin\gcc.exe` v15.2.0
- stdarg.h: `C:\MinGW\lib\gcc\x86_64-w64-mingw32\15.2.0\include\stdarg.h`
- 构建产物: `src-tauri/target/release/wechat-ai-bot.exe`
- 测试部署: `D:\WechatAIBot-Rust-Test2\wechat-ai-bot.exe`

## 已踩陷阱 (绝对不要再踩)
1. **Tauri 2 frontendDist embed 是 proc-macro 不是 build script** — 必须 invalidate proc-macro cache
2. **老板说过 NSIS 装包非必要 (NSIS 5.2.70 太慢, 不每次打装包)**, 部署只用 cp EXE
3. **MAVIS data folder 在 D 盘** — git push 不带上 data/, 部署后从 src/

---

## 🏗️ 微信自动回复架构 (v5.3.7, 老板 8/26 22:55+ 拍板)

### 核心链路 (handle_new_message → process_once)

```
audio trigger (wasapi 事件驱动, 老板 8/25 14:07+ 拍 A)
  ↓
process_once / handle_new_message
  ↓
1. 拿到微信主窗口 hwnd (find_wechat_main_window, 已缓存)
  ↓
2. ensure_in_foreground (SwitchToThisWindow + BringWindowToTop)
  ↓
3. switch_to_unread (unread_jumper.rs) — **核心逻辑**
  ├─ calculate win rect via GetWindowRect(hwnd)
  ├─ tab_x = win_left + GREEN_CIRCLE_DX (30)
  ├─ tab_y = win_top + GREEN_CIRCLE_DY (112)
  ├─ double_click_at(tab_x, tab_y)  ← 触发"微信 chat list 重排, 最新顶到 row 1"
  ├─ capture_window(hwnd)
  └─ check_no_badge(cap):
       └─ if 模板 ≥ 0.95 → "无角标" = 已最新 → return NoBadge, skip row1 click
       └─ else → "有角标" = 有更新消息 → click row1
  ├─ row_x = win_left + ROW1_DX (165)
  ├─ row_y = win_top + ROW1_DY (112)
  ├─ click_at(row_x, row_y)  ← 现在 row1 一定是最新一条消息
  └─ return Switched
  ↓
4. capture (PrintWindow + PW_RENDERFULLCONTENT)
  ↓
5. ROI_CACHE.get_or_detect → RoiInfo { top, bottom, left, right, input_box_bottom_y }
   (失败 fallback: top=50, bottom=916)
  ↓
6. ocr_run → blocks
   └─ if blocks.is_empty() → return Err
  ↓
7. 步骤4.5 voice icon scan (chat content [roi.top, roi.bottom] 内 only)
   ├─ find_voice_icon_inverted_y (JKL+chat region, pipeline.rs)
   │    ├─ J = DBSCAN-like cluster 5 px (noise point skip)
   │    ├─ K = Gauss Blur σ=1.0 double match 综合
   │    ├─ L = multi-scale [1.0, 1.15]
   │    ├─ Y range [chat_top, chat_bottom] (用 ROI_CACHE)
   │    ├─ threshold 0.85 + second-best cluster gap 0.03
   │    └─ if no match → return None → caller skip convert
   ├─ convert_voice_to_text (right_click + send_down + send_enter)
   │  ← 仅当 voice 真正命中才调, 否则不会触发
   └─ sleep 2s
  ↓
8. extract_peer_latest_line (color-judge v3.1)
  ↓
9. extract_chat_title (roi.top 限定)
  ↓
10. pipeline.process (whitelist → AI → send)
   ├─ whitelist 不匹配 → SKIP
   ├─ AI 拿 user_text + system_prompt → reply
   ├─ active=false → fallback_reply ("客服暂时不在电脑前...")
   └─ KB match → KB_reply
```

### 核心算法表 (老板 8/26 22:55+ 拍板定稿)

| 项 | 坐标/算法 | 文件 | 行号 |
|---|---|---|---|
| **绿圆双击** | `(win_left + 30, win_top + 112)` 硬编码 | `unread_jumper.rs` | 91-98 |
| **row1 点击** | `(win_left + 165, win_top + 112)` 硬编码 | `unread_jumper.rs` | 113-116 |
| **角标检测** | `wechat_tab_no_badge.png` 双模板 (no_badge vs has_badge), maxVal 阈值 0.95, 哪个高信哪个 | `unread_jumper.rs` | 154-190 |
| **voice icon** | JKL 算法 (DBSCAN + Gauss Blur 双匹配 + 多尺度), chat region 限制 | `pipeline.rs` | `find_voice_icon_inverted_y` |
| **input box** | ROI_CACHE.input_box_bottom_y - 70 | `watcher.rs` | 730 |
| **App.svelte 双路轮询** | 5s 同时查 auth_account + pay_get_orders + pay_get_license | `App.svelte` | `buyPlan()` |

### 老板核心洞察 (8/26 22:55+)

1. **绿圆位置永远不变** — 是微信 chat list 顶部固定 UI 控件 (不是 chat avatar)
2. **row1 位置永远不变** — 双击绿圆后 chat list 重排, 最新消息冒到顶, row1 = 最新
3. **不需要 anchor 模板匹配** — 老板 15:14 实测 (30, 112) 已经标了 anchor 实际位置, 直接 hardcoded 比模板匹配快且稳
4. **角标检测才是核心信号** — 绿圆双击后角标消失 = 当前 chat 已最新; 角标仍在 = 还有更新
5. **不要扫"红点未读 chat 位置"** — 老板认为算法应该更简单: 永远双击绿圆 + 观察角标
6. **不需要 excluded_chats** — 双击绿圆 + 角标判断够了

### 模板文件 (D:\WechatAIBot-Rust-Test2\data\templates\)

| 文件 | 尺寸 | 用途 |
|---|---|---|
| `wechat_tab_no_badge.png` | 26x27px | 角标检测 (no_badge) |
| `wechat_tab_no_badge_v2.png` | 52x52px | 备用 no_badge |
| `wechat_voice_icon.png` | 15x21px | voice icon (JKL 算法) |
| `wechat_voice_bubble_reddot.png` | 55x21px | 备用 |
| `wechat_voice_reddot.png` | 12x12px | 备用 |
| `wechat_contacts_icon.png` | 34x36px | 备用 (anchor) |
| `wechat_chat_tab_circle.png` | 24x24px | 备用 (绿圆) |
| ... | ... | ... |

### 历史版本部署

| 版本 | SHA 前 12 | 时间 | 状态 |
|---|---|---|---|
| v5.3.3 | bdf92af4 | 17:34 (8/26) | 17:15 dist fix |
| v5.3.4 | d4a7e26d | 20:15 | plus v11 hardcoded |
| v5.3.5 | 6ba53cc1 | 21:04 | + tray icon, + App.svelte 双路 |
| v5.3.6 | c45c5ecc | 21:57 | + debug_force_row1_click |
| **v5.3.7** | **6669edd8** | **22:58** | **JKL voice + chat region** |

备份链: `bak-pre_v535.20260826_192952`, `bak-pre_v536-old`, `bak-pre_v537-old`

### 老板测试用例 (8/26 23:00+ 触发)

1. 重启 v5.3.7 EXE → 让朋友发**非语音**消息 → 步骤4.5 不应再误匹配 "中国..." avatar 位置
2. 让朋友发**语音**消息 → 步骤4.5 真触发 convert_voice_to_text, 语音转文字 OK
3. 全程看 `D:\WechatAIBot-Rust-Test2\data\runtime.log`:
   - `[watcher] 步骤4.5: scan voice icon... (老板 8/25 17:45+ 拍板 v5.4 + 8/26 22:42+ JKL 拍板)`
   - `[watcher] 找到 voice icon 窗口 ...` ← 只在真语音时
   - `[watcher] 步骤4.5: 无 voice icon (chat content [..] 内没找到), 跳过` ← 文本消息时
