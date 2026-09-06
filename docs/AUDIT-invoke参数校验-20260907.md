# P0-1 审计: 发送链路会话校验 + 全库 invoke 参数校验扫描 (v5.6.1)

日期: 2026-09-07 · 范围: `src-tauri/src/{watcher,lib,stats}.rs` · 结论: **2 处真洞已修, 其余安全**

## 背景 (老板目标模式 P0-1)

> 修已知路由洞: 发送链路不校验前端会话, 可能把回复发进错误会话。加会话校验防护+单测,
> 并全库扫同类 invoke 参数校验缺失。不碰已拍板的其他项。

## 洞 1: 发送链路不校验前端会话 (已修)

**场景**: 步骤6 识别锚点 chat_title 后, LLM 调用 + 首条延迟 + 气泡间隔共 2~6s+。期间老板
手动点开另一个会话时, 微信窗口仍在前台 → `send_reply_to_wechat` 步骤3 的"窗口前台防线"
拦不住 → 回复/素材打进**错误聊天 = 隐私事故**。

**与既有拍板的关系**:
- P13-A (8/30 "发送前 OCR 二次校验取消") 撤的是**消息新旧**校验 (人类客服也回上一条话题) —— 不违背, 本修复不碰消息内容。
- 9/6 合并窗口会话锁定 (铁律"绝不跨会话串消息") 只覆盖合并窗口 —— 本修复把同一铁律**延伸到发送瞬间**。
- 每条必回 (零冷却铁律) 优先级更高 → 标题不可识别时**放行不拦** (宁回错话题不吞回复)。

**修复** (`watcher.rs`):
- 新增纯函数 `session_switched(anchor, current) -> bool`: 双方可识别 (非空非 `?`) 且不相等 = 切走。**8 个单测用例全过** (watcher.rs tests 末尾)。
- 新增 `reidentify_chat_title_band(hwnd, roi_left, roi_right)`: 重截图只 OCR 标题带 (60 行, 远小于整轮 OCR), 重识别标题走 `canonical_chat_title` 归一。截图/OCR 失败返回空 = 放行。
- 接线: **每条气泡发送前** (步骤9) + **每个素材发送前** (步骤9.5) 校验; 拦截时 `runtime_log warn` + `stats record_session_guard` + 前端事件流 publish "会话已切走, 已拦截发送 (防串聊)" + 返回 Err (不写 history, 不污染错误会话的画像)。
- 新统计字段 `stats.rs DayStats.session_guards` (`serde(default)`, 老账本兼容)。

## 洞 2: `send_image`/`send_file` 直发命令绕过发送库末闸 (已修)

**场景**: 两个 tauri 命令接受任意路径直接注入当前聚焦的微信聊天, 且**绕过 9/4 老板铁律的
发送库末闸** (watcher 步骤9.5 有 `is_sendable_ref` 物理隔绝, 前端直发命令没有)。前端
App.svelte 目前零调用 (属注册未接线的裸命令), 但 webview 内任何 invoke 都可达。

**修复** (`lib.rs`): 新增 `gate_sendable_path()` 统一闸刀 — 绝对路径必须在数据目录内、
相对路径禁止 `..`、最终必须过 `media::is_sendable_ref` (data/media_send/ 在册) — 三重
校验后放行; `send_file` 先全量过闸再统一发送 (不允许半途发送)。**3 个单测**: 系统目录
路径拒绝 / `..` 穿越拒绝 / 发送库目录内不在册拒绝 (lib.rs `send_gate_tests`)。

## 全库 invoke 命令扫描结论 (~135 个命令)

扫描方法: 枚举 `lib.rs` 全部 `#[tauri::command]` 签名, 逐个核对"参数是否在执行前校验"。

| 类别 | 命令 | 结论 |
|---|---|---|
| 路径打开 | `open_report_dir` | 安全: 已有数据目录前缀 + is_dir 双校验 |
| 直发 | `send_image`/`send_file` | **已修** (洞 2) |
| 路径读 | `kb_load`/`wl_load`/`bl_load`/`kb_auto_load`/`kb_auto_save` | 安全: UI 只有固定路径 `data/kb_general.json` (App.svelte:1136); 其余为 dev-only 零 UI 调用 |
| 任意坐标点击 | `voice_convert` / `debug_force_row1_click` | 低风险, 不动: dev-only 零 UI 调用, 不发送内容; watcher 内部语音转换走内部路径不经此命令 |
| 任意 URL | `updater_check` | 低风险, 不动: dev-only 零 UI 调用; 官网升级链走 version.json + 自研校验 |
| 删除类 (id/ref) | `kb_auto_remove`/`media_delete`/`fact_discard*`/`profile_delete`/`kb_manual_remove` | 安全: 内部存储按键删除, 不存在的 id 自然 no-op/Err |
| 业务 id | `kb_pack_*`/`fact_confirm`/`media_send_set_desc`/`kb_suggest_*`/`persona_*` | 安全: 均有存在性校验或枚举校验 (kb_pack.rs industry_valid 等) |
| 上传 | `media_upload` | 安全: 路径来自用户文件选择器, 存在性校验 + 发送/学习双库配额后端强制 |
| 会话归属 | `profile_get/set_user/delete` (chat_id) | 安全: 画像存储按键操作, 不触达发送链路 |

## 顺带根治: cargo test 启动即 STATUS_ENTRYPOINT_NOT_FOUND (0xc0000139)

**这是本项目 cargo test 从未跑绿过的真根因** (此前误记为 "DirectML 已知坑")。
- 根因: tao/tray-icon 导入 `comctl32!TaskDialogIndirect` (只在 comctl32 v6); 主程序由 tauri-build 内嵌 manifest 走 v6, **测试二进制无 manifest** → 解析到 5.82 老版 → 加载即死。
- 取证链: dumpbin 导入表 (4 个 comctl32 函数含 TaskDialogIndirect) → probe 对照二进制 (无 comctl32) 正常运行 → System32 两份 comctl32 导出表对比 (5.82 无 TaskDialogIndirect)。
- 修复: `build.rs` 环境变量门 `WEIKEAI_TEST_MANIFEST=1` → 注入 `/MANIFEST:EMBED /MANIFESTINPUT:tests.manifest` (新增 `tests.manifest`, 含 Common-Controls v6)。cargo 没有 lib-test 专用 link-arg 指令 (`rustc-link-arg-tests` 只对集成测试生效, 实测报 "does not have a test target"), 只能全量注入; 环境变量门保证普通出包链接零影响, `rerun-if-env-changed` 保证切换时正确重链。
- 影响: P0-2 (一键回归 cargo test 全绿) 从此有跑道; 测试统一经 `scripts\run-tests.ps1` 跑 (自动设该变量)。

## 验收物

- 单测: `cargo test --release --lib` (watcher 3 个新用例 + lib 3 个新用例 + 既有用例), 运行输出见 docs/PROGRESS.md 当轮记录。
- 增量: watcher.rs / lib.rs / stats.rs / build.rs / tests.manifest (git diff 77ce290..)。
