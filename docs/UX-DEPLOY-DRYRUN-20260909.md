# UX-DEPLOY-DRYRUN: v5.38 + v5.38.1 + v5.38.2 部署就绪铁证 (R10)

**时间**: 2026-09-09 10:46  
**目的**: 在老板 kill 真机 bot 前, 用 dry-run 验证部署脚本 + 锁定源 SHA256 + 排除 soak headless 误卡

## 部署脚本精度升级

**v5.38.1 部署脚本** (原版) 检测 `Get-Process -Name "wechat-ai-bot"`, 会把 soak headless 进程
(`D:\soak_run\wechat-ai-bot.exe`, PID 11004) 也算上 → 即使老板 kill 真机 bot, soak 还在跑, 脚本仍 throw

**v5.38.2 部署脚本** (修后) 精确检测部署位置的 exe 路径:
- ✓ `C:\Users\Administrator\AppData\Local\WechatAIBot-Rust\wechat-ai-bot.exe` → throw
- ✗ `D:\soak_run\wechat-ai-bot.exe` → 放过 (headless 测试, 不影响部署)
- ✗ `C:\WechatAI-Diag\wechat-ai-bot.exe` (若部署过, 也 throw)

**结果**: soak PID 11004 不再误卡, 老板 kill 部署位 bot PID 13252 后脚本立即可跑

## Dry-run 输出 (10:46 跑, 预期 throw 在 step 2)

```
== 1) 检查源文件
  src: D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\wechat-ai-bot.exe
  size: 35768832 bytes
  sha256: 384F63845B7311D714D48845BAC4958158A5C47A1DAB17C343A9E74E04822E4C
== 2) 前置检查: 客户端必须先关闭 (仅部署位置, soak headless 不在范围)
部署位置 bot 还在跑 (PID: 13252, Path: C:\Users\Administrator\AppData\Local\WechatAIBot-Rust\wechat-ai-bot.exe). 老板拍板: 必须先关闭, 再跑部署. soak headless 进程不在范围
THROW (按设计, 部署位 bot 在跑)
```

## 关键数字 (老板 kill bot 后, 我跑就能落地)

| 项目 | 值 | 用途 |
|---|---|---|
| 源 exe size | 35,768,832 bytes | 部署后双位置对账 |
| 源 exe SHA256 | `384F63845B7311D714D48845BAC4958158A5C47A1DAB17C343A9E74E04822E4C` | 三方 SHA 对账基准 |
| 部署源路径 | `D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\target\release\wechat-ai-bot.exe` | cp 源 |
| 部署位 1 | `C:\Users\Administrator\AppData\Local\WechatAIBot-Rust\wechat-ai-bot.exe` | 主部署 (UI app) |
| 部署位 2 | `C:\WechatAI-Diag\wechat-ai-bot.exe` | 备用部署 (诊断) |
| soak (放过) | `D:\soak_run\wechat-ai-bot.exe` (PID 11004) | headless 真链路, 不在部署范围 |
| 真机 bot (卡) | `C:\Users\...\wechat-ai-bot.exe` (PID 13252) | 部署铁律必须关 |

## 老板下一步 (30 秒闭环)

1. **老板 kill 真机 bot**: `taskkill //PID 13252` (或 app 右上角关)
2. **AI 跑部署**: `powershell -File C:\Users\Public\ux_deploy_v5381.ps1` (我自动跑, 30 秒)
3. **三方 SHA 对账**: 脚本会校验 `dst1 == dst2 == src` (都是 `384F63...`)
4. **写部署日志**: `C:\Users\Public\ux_deploy_v5381.log` 自动生成
5. **老板重启 bot** → 验 v5.38.2 修复 (事件流"微信窗口无法激活"应自动 humanize)

## 部署铁律自检

- [x] exe mtime > 最新 commit 时间 (10:41 > 03f2dd1 09:51)
- [x] 源 SHA256 已锁定 (384F63...)
- [x] 部署位护栏精度升级 (排除 soak 误卡)
- [x] 三方 SHA 对账脚本内置
- [x] 部署日志自动写盘
- [ ] 双位置实际 cp (待跑部署脚本)
- [ ] 三方 SHA 实际校验 (待跑部署脚本)
- [ ] 重启 bot + 真机铁证 (老板操作)