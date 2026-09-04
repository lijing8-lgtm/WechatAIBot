---
name: wechataibot-build
description: WechatAIBot-Rust Tauri 2 + Svelte 5 构建流程规矩。触发场景：用户要求"打包 EXE"、"部署 EXE"、"build 试试"、"代码改了但 EXE 没变化"、"cargo build 白跑了"。解决 cargo build 不 embed frontendDist 的陷阱，提供 pre-build / build / post-build-verify 标准化流程，含 EXE 内容验证脚本。
agent_created: true
---

# WechatAIBot-Rust 构建流程规矩

> **核心铁律**：Tauri 2 的 frontendDist 嵌入是 **proc-macro** `tauri::generate_context!()` 在 `src-tauri/lib.rs:974` 编译时做的，**不是 build script**。Cargo 不感知 `../dist/` 文件变化 → 单纯 `cargo build --release` 经常不重 embed dist，导致 EXE 不含最新 UI。

---

## 0. 必须勾选的环境 (env prereq, 不要重新踩坑检查)

```bash
export PATH="/c/MinGW/bin:/c/Users/Administrator/.cargo/bin:$PATH"
which gcc          # 必须 C:\MinGW\bin\gcc.exe (v15.2.0)
which cargo        # 必须 C:\Users\Administrator\.cargo\bin\cargo
which windres      # 必须 ~/.cargo/bin/windres.exe (workaround)
ls /c/MinGW/lib/gcc/x86_64-w64-mingw32/15.2.0/include/stdarg.h  # 必须存在
```

**禁止执行 `cargo clean`** (会清光 native deps 缓存，下一次 build 15+ 分钟)。

---

## 1. 标准 5 步流程

### Step 1 — pre-build: 生成新 dist
```bash
cd D:\minimax_backup\workspace\WechatAIBot-Rust
npm run build
```
**目的**: vite 把 `src/App.svelte` → `dist/assets/index-XXX.js`。dist 现在含最新源码。
**验证**: `ls -la dist/assets/` mtime ≥ 当前。

### Step 2 — invalidate cache: 强制本 crate + proc-macro 重 build
```bash
cd src-tauri
# 关键！rustc 不看 mtime 只看内容, 必须真改源码加无害注释
echo "// PATCH $(date +%Y-%m-%d): force proc-macro re-embed dist" >> src/lib.rs
cargo clean -p wechat-ai-bot
```
**目的**: 让 rustc 真感知源码变了 + 清掉本 crate 旧的编译产物 (含 proc-macro stale cache)。
**重要警告**: 
- **`touch src/lib.rs` 不够!** rustc 看内容不 mtime (踩过两次坑)
- `cargo clean -p wechat-ai-bot` 只清本 crate (~1.1GB), **不**清 native deps
- 如果只 touch 没实际改源码, 重新 build 会生成 byte-identical EXE (除了 PE 时间戳 4 字节)

### Step 3 — build (必须 `cargo tauri build`, 不是 `cargo build`!)
```bash
cd src-tauri
cargo tauri build --no-bundle --offline
```
**为什么不用 `cargo build`**:
- `cargo build` 走标准 cargo incremental pipeline
- `tauri::generate_context!()` proc-macro 在编译期跑, 但是 cargo 的 incremental cache 对 proc-macro 的 token-stream fingerprint 处理有时 stale
- **`cargo build` = proc-macro 不一定重 embed dist** (实测: 多次 build 后 byte-identical EXE 仅 PE 时间戳变 4 字节)
- `cargo tauri build --no-bundle` 通过 tauri-cli 显式触发 codegen → 强制 proc-macro 重读 dist + brotli 压缩 + embed

**`--no-bundle` 跳过 NSIS 装包** (老板"不每次出安装包"). 输出到 `src-tauri/target/release/wechat-ai-bot.exe`。
**耗时**: ~8min (clean) / ~3min (incremental)

### Step 4 — verify (这一步**最容易跳过、出错最多**!)
```bash
node "../.workbuddy/skills/wechataibot-build/scripts/verify-exe.mjs" \
  "src-tauri/target/release/wechat-ai-bot.exe" \
  "D:\WechatAIBot-Rust-Test2\wechat-ai-bot.exe.bak-v533*"
```
或直接执行:
```bash
python references/diff-exe.py \
  <new_exe> <old_exe>
```

**verify 项** (自动校验):
- EXE size **必须变化** (不是 4 字节 PE 时间戳抖动)
- 必须 HIT dist 的中文关键字 ("实时事件流", "今日触发", "wechat_ai_rules" 等)
- 必须 HIT backend 关键字 ("bot-status", "flow", "rules")
- diff 字节数 > 1KB (procedural frontend embed → 字节差异必然 >1KB)

### Step 5 — deploy: 替换老 EXE + 备份
```bash
NEW="src-tauri/target/release/wechat-ai-bot.exe"
DST="D:\WechatAIBot-Rust-Test2\wechat-ai-bot.exe"
cp "$DST" "$DST.bak-v533.$(date +%Y%m%d_%H%M%S)" 2>&1  # 备份老 EXE
cp "$NEW" "$DST"                                              # 替换新 EXE
sha256sum "$NEW"                                              # 算 SHA 给老板
```
**严格禁止**: 不开 boss 拍板，就 `npm run build` → NSIS 重打包。**老板偏好"源码更新+部署二进制刷新、不每次出安装包"**。

---

## 2. 陷阱清单 (踩一次记一次)

| 陷阱 | 症状 | 解决 |
|---|---|---|
| **A.** 单纯 `cargo build --release` (无 invalidation) | EXE 只改 4 字节 PE 时间戳；dist JS bundle 还是老的 | 跑 Step 2 (touch + clean -p) |
| **B.** 跑 `cargo build` 但没 touch src/ | 2-3 秒 finish, no-op | 必须真改源码 (rustc 看内容) |
| **B2.** **`touch src/lib.rs` 但没真改内容** | rustc 看内容不 mtime, 仍 no-op (4 字节 diff) | **必须真改源码** (append 注释/whitespace) |
| **C.** 跑 `cargo clean` (无 -p) | 清了 native deps 缓存，下次 build 15+ 分钟 | 永远 `cargo clean -p <crate-name>` |
| **D.** 用 `cargo build` 而不是 `cargo tauri build` | proc-macro 不重 embed dist (4 字节 diff) | **永远用 `cargo tauri build`** |
| **E.** EXE 中找不到 "实时事件流" 但 dist JS 有 | dist 是 brotli 压缩的, 中文字符串 entropy 化了 | **检查 [name]-[hash].{js,css} hash 而非中文** |
| **F.** windres "NotAttempted" 错误 | `cp /c/MinGW/bin/windres.exe /c/Users/Administrator/.cargo/bin/windres.exe` 已做 (workaround) | 已经修了，别再研究 |
| **G.** E 盘 mingw64 sysroot 缺失 | 真换盘符了 — `C:\MinGW` 才是好的，linux path D: 或 E: 都失效 | 用 `C:\MinGW\bin\gcc.exe` |
| **H.** **byte-identical EXE (4 字节 diff = PE 时间戳)** | proc-macro 没重 embed dist — 必须走 Step 3 用 `cargo tauri build --no-bundle` | 跑 verify-exe.mjs, 失败就回 Step 3 |

---

## 3. Fallback: 清理式 rebuild (cargo build 不工作是最后的 fallback)

如果 `cargo tauri build --no-bundle` 都不出 dist embed (verify 还是 FAIL):

```bash
cd src-tauri
cargo clean   # 注意：全清, 下次 build 15-20 分钟
cargo tauri build --no-bundle --offline
```

但这操作**贵**, 平时不要碰 — 只有当 `cargo tauri build` 验证失败且找不到根因时才用。

`cargo tauri build` 会自动调 `tauri_build::build()` 并显式触发 codegen；如果这样仍不行，按 Step 4 验证。

---

## 4. 已踩过的血坑历史

| 日期 | 事故 | 教训 |
|---|---|---|
| 2026-08-26 | 三次 cargo build --release 完全白跑 | touch src/ + clean -p 才能让 proc-macro 重 embed |
| 2026-08-26 | EXE 里"实时事件流" MISS 才发现 embed 没做 | Step 4 验证必须做，**没有验证不算 build 完成** |

---

## 5. 改 EXE 后**严格必跑的最后一步**

跑 `verify-exe.mjs` 输出"EXE 通过验证"。**没有绿色 pass 不要告诉老板**。

如果失败但 EXE 出来了 — 立即停下，问老板要不要回滚 + 排查。**绝对禁止**"看着差不多就这么发了"。

---

## 6. 老板的工作习惯 (与 build 相关)

- "下次先不用打包了" — `cargo tauri build` 的 NSIS 阶段跳过
- "优先源码更新+部署二进制刷新" — cp EXE 替代装包
- 给老板的版本汇报只用 SHA256 前缀 (`2e94b26f...`)
- 老板常常说"build chain 不是好好的吗" → 验证 env 而不是先怀疑环境

---

## Skill 文件索引

- `scripts/verify-exe.mjs`: 端到端 EXE 内容验证（Node.js）
- `references/diff-exe.py`: 老 vs 新 EXE 字节差异 + 字符串对照 (Python)
- SKILL.md: 本文件
