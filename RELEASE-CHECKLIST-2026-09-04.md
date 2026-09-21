> ⚠ 已作废 (终审 9/22): 本清单停在 5.4.4 时代, 与现役发版链严重脱节 — 照做会绕过全部现役闸。
> 现行流程唯一权威 = **HANDOFF.md §5** (release.ps1 一条命令出包/装机/发版)。本文件仅作历史存档。

# 生产版发布检查清单 2026-09-04

## 1. 交付物总览

| 项 | 值 | 状态 |
|---|---|---|
| 现网 exe SHA | `8D2A7F43E7D79F61A7333706912CD281D33CBAEECB8D8261F24E618C05931F5B` (35,000,832 B) | ✅ 部署中 |
| 部署位 | `C:\WechatAI-Diag\wechat-ai-bot.exe` | ✅ |
| 回滚链 | p61_a30 / a31_final_aaf3 / a32_authfix / a33_dualib / a34_pack19 / a35_700 完好 | ✅ |
| 官网 | https://dingdang.asia/microai/ | ✅ HTTP 200 |
| 官网下载 | https://dingdang.asia/microai/downloads/WeikeAI-v5.4.4-build-a35.zip | ✅ HTTP 200 |
| 自动更新 version.json | `version.json` LatestVersion=2.5.7.57（**待老板决定是否 bump**） | ⚠️ |
| 云端支付 | wechatbot-payment 已重启 active, 10 档 PLANS | ✅ |
| 云端认证 | wechatbot-auth 已重启 active, 注册自动开 trial | ✅ |
| 云端 AI | wechatbot-ai 已 active, qwen3.7-flash + 思考关 | ✅ |
| nginx /ai-proxy/ | proxy_read_timeout 90s | ✅ |
| SSH 通道 | `ssh -i ~/.ssh/dingdang_ecs.pem root@59.110.222.241` | ✅ |
| 备份 (server.js × 2) | server.js.bak-20260904-m2 / .bak-20260904-pack19 | ✅ |
| 备份 (.env × 0) | (无, .env 改动走 server.js 默认值, 无 bak) | ⚠️ |

## 2. 已通过冒烟测试（9/4 14:0x 实测）

| # | 测试 | 结果 | 备注 |
|---|---|---|---|
| 1 | 官网主页 | ✅ | 200，含年卡"只付半年钱"+加油包 |
| 2 | 套餐列表 10 档 | ✅ | 体验/标准/专业/无限 × 月季年 + pack700 |
| 3 | 加油包价 | ✅ | pack700 ¥19.8 |
| 4 | 登录拿 JWT | ✅ | 187 字符 |
| 5 | license verify | ✅ | active=true, plan=yearly |
| 6 | AI qwen3.7-flash | ✅ | 0.4s, reason=0 |
| 7 | 5 路并发回复 | ✅ | 0.4~1.3s 全成功 |
| 8 | 40 行密集提取 | ✅ | 25.7s, 4096 token（边界触发抢救逻辑） |
| 9 | nginx /ai-proxy/ 90s | ✅ | （沿用 A31 测试） |
| 10 | 嵌入前端 hash | ✅ | `index-BMtYo1M8.js` 与 dist 一致 |

## 3. 待老板自测（30 分钟清单）

### A31 素材链路
1. 上传 `testdata\老陈家电维修_价目表.pdf` → 资料页应出"待核对"卡（40~120s）
2. 上传 `testdata\洗衣机常见问题图册.png` → 卡片带价格"90元/160元"

### A32 登录预填
3. 重启 exe → 登录页应预填手机号密码
4. runtime.log 不再出现"缺 ai 字段"

### A33 双库分离
5. 传 `公司介绍.pdf` 到"发送资料"→ 秒登记，无抽卡
6. 用另一手机对 AI 说"发我一下公司介绍"→ 应收到文件
7. 对 AI 说"发我内部价目表"→ 应不发，runtime.log 出"末闸拦截"WARN

### A34 M2 三级降级 + 限额
8. 升级套餐页看到 10 档 SKU，年卡三档金块置顶
9. 注册新手机号 → 云端自动开 500 条/7 天试用 license
10. 撞墙提问：KB 命中应直出实质答案（如价格/型号），未命中应留言模式
11. 购买加油包 → 支付后 +700 条秒到账

### A35 加油包
12. 套餐页加油包小卡显示 ¥19.8 / 700 条
13. 支付完成提示"加油包已到账 +700 条"

## 4. 已知边界（老板 9/4 接受）

| 项 | 说明 | 风险 |
|---|---|---|
| OCR 输出在 release 是 no-op | runtime_log.rs:65 info 级不进文件；统计/回退/失败/截断走 WARN 可见 | 验收信号只能靠 UI 或 WARN |
| qwen3.7-flash 默认思考开 | 必须 enable_thinking:false；.env 与 server.js 默认值两处都要改 | 一处漏改即回复 6~13s |
| .env 无备份 | server.js 默认值正确, 但若老板手动改过 .env 后再装新 server.js 会丢键 | 极低 |
| 版本号未 bump | tauri.conf.json version 仍是 5.4.0（老板按 A 号管理） | 0 |
| 配置 ai 段偶尔丢 | A32 治本后已恢复；老 exe 留下的 config.json 不带 ai 段会被自动补齐 | 0 |
| 40 行提取输出超 4096 token | 抢救逻辑救回部分卡，warn 可见 | 视觉抽查覆盖即可 |

## 5. 一键回滚命令（老板决定时用）

```cmd
:: 客户端回滚 (任选一)
copy /y C:\WechatAI-Diag\wechat-ai-bot_p61_a30.exe C:\WechatAI-Diag\wechat-ai-bot.exe
copy /y C:\WechatAI-Diag\wechat-ai-bot_a31_final_aaf3.exe C:\WechatAI-Diag\wechat-ai-bot.exe
copy /y C:\WechatAI-Diag\wechat-ai-bot_a32_authfix.exe C:\WechatAI-Diag\wechat-ai-bot.exe
copy /y C:\WechatAI-Diag\wechat-ai-bot_a33_dualib.exe C:\WechatAI-Diag\wechat-ai-bot.exe
copy /y C:\WechatAI-Diag\wechat-ai-bot_a34_pack19.exe C:\WechatAI-Diag\wechat-ai-bot.exe
copy /y C:\WechatAI-Diag\wechat-ai-bot_a35_700.exe C:\WechatAI-Diag\wechat-ai-bot.exe
```

```bash
# 云端回滚
ssh -i ~/.ssh/dingdang_ecs.pem root@59.110.222.241 "cp /opt/wechatbot-payment/src/server.js.bak-20260904-pack19 /opt/wechatbot-payment/src/server.js && cp /opt/wechatbot-auth/src/server.js.bak-20260904-m2 /opt/wechatbot-auth/src/server.js && systemctl restart wechatbot-payment wechatbot-auth"

# 官网回滚 (用本地备份覆盖)
scp -i ~/.ssh/dingdang_ecs.pem <原microai.html备份> root@59.110.222.241:/var/www/dingdang.asia/microai/index.html
```

## 6. 老板拍板确认项（投产前）

- [ ] 官网首页文案与价格 → 已按最新价目表重写
- [ ] 加油包改 19.8/700 → ✅ 已上线
- [ ] 是否 bump tauri.conf version 到 5.4.4
- [ ] 是否更新 version.json LatestVersion 让老用户自动升级
- [ ] 是否启用渠道分销（预留 30% 返佣空间）

## 7. 报告位置

| 报告 | 路径 |
|---|---|
| 完整 VERIFY | `D:\minimax_backup\workspace\WechatAIBot-Rust\VERIFY-2026-09-04-A31.md` |
| 发布清单（本文件） | `D:\minimax_backup\workspace\WechatAIBot-Rust\RELEASE-CHECKLIST-2026-09-04.md` |
| 项目记忆 | `C:\Users\Administrator\.zcode\cli\memories\projects\default-dcb083377bfa19cd\memory\weikeai-factcard-timeout-rootcause.md` |
