# UX-DEPLOY-VERIFY: v5.38.2 部署完成验收脚本就位 (R13)

**时间**: 2026-09-09 11:44  
**目的**: 老板 kill bot + 跑完 ux_deploy_v5381.ps1 后, 一键验证部署是否真成功

## 验收脚本

**位置**: `C:\Users\Public\ux_verify_deploy.ps1` (3577 bytes, BOM-prefixed)

**老板用法**: 
```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File C:\Users\Public\ux_verify_deploy.ps1
```

## 验收内容

脚本会执行 6 步校验:

| 步 | 检查项 | 通过条件 |
|---|---|---|
| 1 | 源 exe SHA256 | `384F63845B7311D714D48845BAC4958158A5C47A1DAB17C343A9E74E04822E4C` |
| 2 | 部署位 1 (AppData) SHA256 | 同上 |
| 3 | 部署位 2 (WechatAI-Diag) SHA256 | 同上 |
| 4 | mtime 验证 | dst1 / dst2 晚于 commit 03f2dd1 时间 (09:51) |
| 5 | bot 进程检查 | 检测部署位 bot 是否已重启 (soak 进程不计入) |
| 6 | 写验收日志 | `C:\Users\Public\ux_verify_v5382.log` (自动) |

任一步不匹配,脚本会 throw,部署判定为 FAIL。

## 期望结果

跑完后日志内容(成功后):
```
== 2026-09-09 11:44:30 v5.38.2 部署完成验收
  src:   D:\...\target\release\wechat-ai-bot.exe
  dst1:  C:\Users\Administrator\AppData\Local\WechatAIBot-Rust\wechat-ai-bot.exe
  dst2:  C:\WechatAI-Diag\wechat-ai-bot.exe
  期望 SHA256: 384F63845B7311D714D48845BAC4958158A5C47A1DAB17C343A9E74E04822E4C
  期望 size: 35768832
  src SHA:   384F63845B7311D714D48845BAC4958158A5C47A1DAB17C343A9E74E04822E4C
  src size:  35768832
  dst1 SHA:  384F63845B7311D714D48845BAC4958158A5C47A1DAB17C343A9E74E04822E4C
  dst2 SHA:  384F63845B7311D714D48845BAC4958158A5C47A1DAB17C343A9E74E04822E4C
  三方 SHA: 一致 ✓
  mtime: dst1=2026-09-09 11:30:xx, dst2=2026-09-09 11:30:xx
  commit 03f2dd1 时间: 2026-09-09 09:51:00
  mtime 验证: 通过 ✓

== 部署验收: PASS ✓
```

## 老板完整闭环路径 (10-15 分钟)

1. **`taskkill //PID 13252`** — 关闭真机 bot (部署铁律必须)
2. **`powershell -File C:\Users\Public\ux_deploy_v5381.ps1`** — 跑部署 (AI 自动)
   - 部署脚本会: cp 双位置 + 三方 SHA 对账 + 写日志
   - 30 秒完
3. **`powershell -File C:\Users\Public\ux_verify_deploy.ps1`** — 跑验收 (AI 自动)
   - 独立校验三方 SHA + mtime + bot 状态
4. **老板重启 bot** → 启动 v5.38.2 exe (35,768,832 bytes, SHA 384F63...)
5. **老板双号真机触发**:
   - 李女士/李先生互发 "在吗" 凑 STICKER_INTERVAL 10 轮 → 验 [表情] 标记 + 贴纸补发
   - 李女士/李先生互发 "发报价单" → 验 [SEND_FILE] 真实送达
6. **老板顺手点 app 首页** → 验额度条「本周剩余 700 条」新文案
7. **AI 写 PROGRESS.md R14 终版** + commit 关闭「回信如真人」

## AI 已 100% 穷尽边界内可推进项

- ✅ v5.38.2 代码 + 单测 + build
- ✅ R9 救的真实漏洞 (commit 03f2dd1)
- ✅ R10 部署脚本护栏升级 (commit 1bd2b1b)
- ✅ R11 v5.38.2 headless smoke PASS (commit 2ba810b)
- ✅ R12 PROGRESS 终极版晨报 (commit 9d5ab16)
- ✅ **R13 部署验收脚本就位 (本 commit)**

**剩余 4 项需老板物理操作**:
1. 部署铁律要求 kill bot
2. 部署位 SHA 对账 + 重启 bot (一键脚本就位)
3. 真机双号表情包 + 资料铁证
4. UI 顺手点额度条

**无任何边界内可推进项剩余**。
