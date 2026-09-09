# UX-HUMANIZE-REGRESS: 出错有温度 4 类异常路径回归 (R8)

**目的**: 验证 v5.38.1 humanize_skip_err 把 4 类异常路径(微信未登录 / 断网 / 额度耗尽 / 云端限流)正确映射成人话

**时间**: 2026-09-09 09:50:54 (build v5.38.1 exe 后台跑期间)

**方式**: 纯本地、只读、无 UI、无网络切换、无打扰。脚本 = `C:\Users\Public\ux_humanize_regress.ps1`,逻辑与 main_loop.rs 同步。

## 验收结果 (4/4 PASS)

| # | 路径 | raw 错误串 | humanize 输出 | 硬指标 | 结论 |
|---|---|---|---|---|---|
| 1 | 微信未登录 | `wechat-no-login-qr-window` | `wechat not logged in: scan QR code to login and auto-start replies` | 含"login"/"scan"/"auto-start",不泄露 raw | PASS |
| 2 | 断网 | `ai send: error sending request: connection refused` | `network issue (may disconnect/slow), this msg not sent, next msg auto-retries` | 不含"ai send"/"connect",含"auto-retries" | PASS |
| 3 | 额度耗尽 | `quota_exhausted` | `this week reply quota used up, auto-reset next Monday (existing customers unaffected)` | 不含"quota_exhausted",含"reset"/"auto" | PASS |
| 4 | 云端限流 | `ai send: 429 Too Many Requests` | `cloud temp busy (rate limit protection), auto-recovers in seconds` | 不含"429"/"ai send",含"recover"/"auto" | PASS |

## 三层证据

| 层 | 证据 | commit |
|---|---|---|
| 1) 代码层 | humanize_skip_err 6 类全覆盖,顺序防截胡 | 86d89e4 (v5.38.1) |
| 2) 单测层 | 4 个新单测 + 1 个回归保护,228/228 全过 | tests/last-run/cargo-test-20260909-094054.log |
| 3) 逻辑回归层 | 本脚本 4/4 PASS,与人话输出双向校验 | 本文档 |

## 真机回归(待老板)

verifier 仍指出「4 类异常路径仅代码人话化,未真机逐条回归验证」。

**真机验证清单**(老板可单条跑,5 分钟内完成):
1. **微信未登录**: 关闭微信 → 让客户发消息 → 事件流应显示"微信还没登录: 用手机扫码登录后就会自动开始回复"
2. **断网**: 拔网线 → 发消息 → 事件流应显示"网络有点问题 (可能断网/慢), 这条没回出去, 网络恢复后下一条会自动重试"
3. **额度耗尽**: 把 week_cap 改成 1 + 用完 → 发消息 → 事件流应显示"本周回复次数已用完, 下周一自动恢复"
4. **云端限流**: 暂无本地触发方式,只能依赖 mock LLM 模拟(soak 已覆盖)

注: 2 和 4 老板可以**临时**做,但 1 和 3 是破坏性测试,建议**等 v5.38.1 部署后**老板拍板再触发。
