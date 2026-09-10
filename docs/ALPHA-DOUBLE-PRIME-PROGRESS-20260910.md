# α″ 执行进度与验收报告 — 2026-09-10

设计文档见 [架构定稿-输入安全与进程独立-20260910.md](架构定稿-输入安全与进程独立-20260910.md)。
执行 commit: `e9d4c49` (①②) + `364015f` (③④)。**当前停在待打包**（老板"让打包才打包"铁律）。

## 已完成（代码 + 离线验证）

| 支柱 | 改动 | 验收证据 |
|------|------|----------|
| ① 进程脱离 | start-bot-detached.ps1 改 WMI 断链；install-autostart.ps1 双轨（计划任务→HKCU Run 兜底）；NSIS 装包登记自启 | **真机实证**: bot PID=140 PPID=4528(WmiPrvSE.exe) 与终端彻底断链；本机非提升 shell 计划任务被拒 → Run 键兜底写入成功并读回核验 |
| ② TSF 钉微信 PID | submit_text_via_tsf 必传 wechat_pid，管道候选集只含微信进程实例；前台切走打 WARN 但仍钉微信 | 结构保证：非微信 PID 管道前缀不进候选；单测 `pick_pipe_for_pid` 覆盖（100 不撞 1000、异 PID 返 None） |
| ② 不重试+前台提示 | send_with_retry → send_bubble_strict：失败立即中止 + STATUS.publish 人话化原因走前端 | 250→252 单测基线全绿 |
| ② click 前台闸 | click_at/right_click_at/double_click_at 加 guard_expected_foreground；任务栏点击走专用豁免原语 click_taskbar_icon（防门卫自锁） | 豁免窗口=同线程 RAII，click 完立即撤销 |
| ③ OLE 完整手势 | drag_drop_with_gesture：真实按下→移过阈值→8步进输入框中心→释放→effect 必须 COPY；裸调旧函数标 deprecated 留作对照组 | 修根因#3（此前"OLE 从来没成功过"=裸调必取消，非微信拒收） |
| ③ 格式修正 | CF_DIB 剥 14 字节 BM 文件头（规范=DIB 本体）；图片对象改 CF_HDROP+CF_DIB 双格式（=手动拖文件，发原图） | 单测 test_png_to_dib_bytes_minimal 保持；供给路径剥头有长度/魔数保护 |
| ③ UIA 发送按钮 | uia_send.rs：两级找「发送」按钮 InvokePattern，隔离线程+3s 硬超时；媒体路径消灭无条件全局 Enter | 新单测：非法 hwnd 必须 Err 且 ≤5s 返回（不挂死） |
| ④ 发送回执 | 提交后读回输入框像素：预览消失=送达实锤；未确认 → 前端红条报原因，**绝不自动重发** | 新单测：纯白空输入框 vs 棋盘预览图可分 + 越界/短buffer 返回 None |

**全量单测: 252 passed / 0 failed / 2 ignored, EXIT=0**（tests/last-run/cargo-test-20260910-153415.log）

## 待老板配合的两步（当前阻塞项）

**第 1 步 — 探针二选一**（微信开着就能跑，约 10 分钟）：
1. 登录微信，人工点进「文件传输助手」会话；
2. 跑 `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\run-media-probe.ps1`；
3. 产出 4 行 `PROBE_RESULT`（ole/paste × 图/文件）+ `data\probe_assets\` 存证截图。
   都过 → 生产钉 ole（首选，零剪贴板竞争）；只 paste 过 → 钉 paste；都挂 → 拿存证回炉。

**第 2 步 — α″ 终验**（探针选定模式后）：老板在 ZCode 连续打字 30 秒，bot 同时向文件传输助手发 5 图+5 文件 → 验收 5/5 送达 + ZCode 零打扰（无字符灌入/无回车/不卡死）+ bot 存活。

终验通过 → 老板下"打包"指令 → build-msvc + NSIS（含自启登记）→ 装机 → 交付。

## 已知风险与对策（如实报告）

- **微信 4.x 搜索不响应程序化输入**（9/10 实锤已知限制）→ 探针不做程序化切会话，改人工前置+双红线校验（开跑前+每条发送前都 OCR 标题，不是文件传输助手立即 panic 终止）。
- **UIA 能否看到 Qt「发送」按钮未验证**（微信 Qt 树可能不暴露）→ 已留降级：UIA 失败走带前台闸的 Enter；探针存证会给出结论。
- **手势拖拽时序常数是经验值**（80ms 进模态/30ms 步进/150ms 停顿）→ 探针 PROBE_RESULT 带耗时，异常再调。
- NSIS/计划任务改动未出包验证（按铁律等打包指令）；本机 HKCU Run 键已实际写入（v5.38.7 exe，重启机器后 bot 应自起，可顺带验证）。
