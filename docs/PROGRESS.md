# 微客AI助手 · 目标模式进度账本 (2026-09-07 起)

> 目标: 个人版达到正式开卖标准。每轮追加"做了什么 + 证据"。
> 待老板事项统一记在文末「待老板」段, 不编造结果。

---

## 2026-09-07 轮 1: P0-1 发送链路会话校验 + 全库 invoke 审计 (+ 顺带根治 cargo test)

**做了什么**

1. **洞 1 修复 (发送链路会话校验)**: `watcher.rs` 新增 `session_switched()` 纯函数 +
   `reidentify_chat_title_band()` 轻量重识别 (只 OCR 标题带 60 行), 接线到步骤9 **每条
   气泡发送前** + 步骤9.5 **每个素材发送前**。锚点与当前标题不符 → 拦截发送 (防把 A 的
   回复打进 B 的聊天), 走 Err + 前端事件流可见 + 新统计 `session_guards`。窄口径设计:
   只校验**会话身份**, 不校验消息新旧 — 不违背 P13-A (8/30 拍板) 与"每条必回" (标题
   不可识别时放行)。
2. **洞 2 修复 (直发命令绕过发送库末闸)**: `lib.rs` `send_image`/`send_file` 新增
   `gate_sendable_path()` 三重校验 (数据目录内 / 禁 `..` / 发送库在册), 与 9/4
   "物理隔绝"末闸同一刀口。`send_file` 先全量过闸再统一发送。
3. **全库 invoke 审计**: ~135 个命令逐个核对, 报告见 `docs/AUDIT-invoke参数校验-20260907.md`。
   结论: 除上述 2 洞外, 其余安全 (open_report_dir 已有校验; 文件加载类 UI 只用固定路径;
   voice_convert/updater_check 为 dev-only 零 UI 调用, 报告留档不动)。
4. **根治 cargo test 启动即死 (STATUS_ENTRYPOINT_NOT_FOUND 0xc0000139)** — 本项目
   cargo test 从未跑绿过的真根因 (此前误记"DirectML 已知坑"): tao/tray-icon 导入
   `comctl32!TaskDialogIndirect` (只在 v6), 测试二进制无内嵌 manifest → 解析到 5.82
   老版即死。修法: `build.rs` 环境变量门 `WEIKEAI_TEST_MANIFEST=1` → 链接注入
   `/MANIFEST:EMBED /MANIFESTINPUT:tests.manifest` (新增文件); 普通出包零影响。
5. **修复 14 个陈旧单测 + 1 个生产 bug** (测试二进制此前从未能跑, 测试烂尾 v5.6.0 全程):
   - watcher×2: 气泡画到 x≥CHAT_LIST_WIDTH(280/311) 右侧 + y 差 25 避时间戳启发式
   - dedup×2: 断言**零冷却铁律** (8/30 P11-B: CONTENT_TTL=0/BUYER_COOLDOWN=0) 作护栏
   - text_differ: 长度闸按字节数 (2 字节 "hi" 保留)
   - roi_detector×4: 对齐现行实测值 (280/32/w-4) + 纠正 1064 测试错把标题 X 偏移当 ROI
   - status×1: E2 节流 (同 stage 5s) 下轮换 stage 测容量
   - tsf×1: 断言 `submitText` (v5.5.5 协议修正)
   - taskbar×1: 测试环境模板目录回退仓库根 (cfg(test) 门, 生产零影响)
   - kb_matcher×1: 命中关键词实为 "多少钱" (短消息路径 1.0), 原注释算错
   - history_store×1: 关键词 HashSet 无序 → 排序比较
   - **生产 bug (fact_card A31 截断抢救是死代码)**: 截断输出缺 `]` → `rfind(']')`=None
     → 直接走"无数组丢弃"返回空, 抢救逻辑永远到不了。修: `(Some(a), _)` 分支放行,
     交给抢救回退找最后一个 `}`。该 bug 意味着 9/4 上线的"资料提取抗截断"实际从未生效。
6. **P0-2 第一步**: `scripts/run-tests.ps1` (MSVC 环境 + WEIKEAI_TEST_MANIFEST 门 +
   cargo test 全量 + 运行日志存档 tests/last-run/); 新增 `src/regression_tests.rs`
   mock 回归链路 (白名单→KB→RAG→LLM 降级→回复产出 4 用例, 零微信窗/零真实消息/零云端)。

**证据**

- 单测: **168 passed / 0 failed 全绿** (`tests/last-run/cargo-test-20260907-044*.log`,
  经 scripts/run-tests.ps1 跑出); 新增用例: session_switched×3, gate_sendable×3,
  regression_mock×4; 修复陈旧用例 14 个。
- 审计报告: `docs/AUDIT-invoke参数校验-20260907.md`
- 变更文件: watcher.rs / lib.rs / stats.rs / dedup.rs / fact_card.rs / kb_matcher.rs /
  roi_detector.rs / status.rs / tsf_client.rs / taskbar_actuator.rs / history_store.rs /
  build.rs / tests.manifest / scripts/run-tests.ps1 / src-tauri/src/regression_tests.rs
- git: 本轮 commit (hash 见 git log, P0-1 主题)

**待老板**

- 无新增。fact_card A31 死代码修复会改变"学习资料提取"的可观察行为 (截断不再整块归零),
  属 bug 修复, 不改变任何拍板形态。
