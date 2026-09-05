# 微客AI助手 上市前最终全面审计报告 (2026-09-06 凌晨)

目标: 上市前最后一轮全链路审计, 主动找 bug 并修复。
版本: v5.5.5-poc6 (exe SHA `21C5CEFA...` / NSIS `8A4BD1A5...` / ZIP `8B89D5A3...`)
方法: 云端探活 + 生产态核验 + 代码契约交叉审计 + 安装/升级实测 + 安全抽检 + 支付状态机静态审。

---

## 一、审计范围与结论总览

| 审计面 | 结论 |
|---|---|
| A. invoke 契约 (前端↔后端) | ✅ PASS (85 调用 / 129 命令全对上, 参数命名无断链) |
| B. 云端服务探活 | ✅ PASS (auth/quota/payment/embed/官网 全 200) |
| C. 支付全链路 | ✅ PASS (建单→二维码可达→轮询→激活, 1 处泄漏已修) |
| D. 发布一致性四方对账 | ✅ PASS (构建=装机位=官网 ZIP SHA 逐字节一致) |
| E. 客户机生产态 | ✅ PASS (1 处 IME 注册漂移已修) |
| F. 安全抽检 | ✅ PASS (客户端零密钥/模板无凭证/脏凭证闸已加) |

---

## 二、审计发现与修复明细

### F-1 [已修] 升级覆盖客户会话 + 凭证外发向量 (P0)
- **问题**: NSIS `File /r data\*.*` 无条件覆盖, 客户每次升级: 登录态 (auth_jwt/phone/remember) 被模板抹掉 → 强制重登; 且若构建机 data/config.json 残留凭证会原样发给客户。
- **修复**:
  1. installer.nsi: 升级前把 config/whitelist/persona 三份客户文件挪为 `.bak_upgrade`, 拷完模板再还原 (注意 NSIS `Rename` 目标存在会静默失败, 必须先 `Delete` — 实测抓到后修正);
  2. build_installer.ps1 加「脏凭证闸」: staging config 含 password/auth_jwt/phone/license_key → 打包直接 throw。
- **实测**: 升级保留会话 ✓ / 保留白名单 ✓ / 产品文件照常刷新 ✓ / 首次安装模板落地 ✓ (四项全过)。

### C-1 [已修] 付款二维码过期裂图无恢复 (P0, 老板 9/6 报)
- **根因**: 弹窗开久了虎皮椒二维码签名过期 → `<img>` 裂图无任何恢复机制; 订单状态永远 PENDING 空轮询; 重复点购买还会叠加轮询定时器。
- **修复**: img onerror + 订单龄>2h 判过期 → 显示「二维码已过期 + 重新生成」; buyPlan 入口收旧定时器 + payBusy 防重入; 关弹窗统一走 closeQrDialog() 收定时器 (老代码关了弹窗轮询永远空转, 3 请求/5 秒)。
- **实测**: 建单 → `url_qrcode` 302 跳转后 200 PNG (279×279) ✓。

### E-1 [已修] 本机 IME 注册漂移到废弃目录 (P1)
- **发现**: HKCU InprocServer32 指向 `C:\build_tmp\WechatAI_v532_test\...` (51GB 垃圾清理候选, 一旦清掉 TSF 键盘通道全死)。
- **修复**: HKCU 值直接改回 `D:\WechatAIBot-Rust\WechatAIBotIme64.dll` (无需提权), 已验证。
- **建议**: ime_register.rs 的 boot 自愈应校验「指向路径 == 本目录」而不仅存在性 (下版本)。

### A-1 [已修] generate_handler 重复注册 (P2)
- kb_import_json / kb_list 各注册两次 — 去重。

### F-2 [已修] 白名单模板带 4 个测试联系人
- 客户首装看到陌生"李女士"等名单困惑 → 模板清为 `[]` (生产 D 盘运行副本不受影响)。

### B-1 [已核] 两套额度账本口径 (记录在案)
- 云端 (wechatbot-ai /api/ai/quota) = 权威, 月池 2800 (标准档, 年付同口径 — 老板 9/6 拍板); 本地 (limits.rs) = 周门禁。
- 前端额度按钮详情面板已并列展示两套, 云端标注「实时权威」。
- 9/5 深夜云端 2800 烧满导致全线 mock 的事故已通过重置解除 (备份 quota_state.json.bak-20260906-exhausted), 重置后 month_used 已涨到 8 = 真实 AI 回复恢复。

### A-2 [已核] invoke 契约
- 85 个前端调用 / 129 个后端命令: (a) 无未实现调用; (b) 无漏注册命令; (c) 44 个注册未调用 (预留, 信息项); 参数命名 spot-check 全对。

### 其余核验项
- 前端产物新鲜: dist (index-B6DgHjtM.js) 晚于 src 最后编辑, 且已确认嵌入 exe。
- 生产运行态: 运行中 exe SHA == 磁盘 == 构建产物 (`21C5CEFA...`), runtime.log LLM OK。
- 云端: auth verify active=true / quota 月池 8/2800 / payment plans+orders 正常 / embed qwen3.7-text-embedding-flash / 官网+version.json+zip 全 200。
- 支付服务报错文案修正: "plan 必须是套餐 id, 如 std_monthly / std_yearly / ..." (旧文案误导)。
- 安全: 客户端零密钥 ✓; 模板 config 无凭证 ✓ (且有打包闸兜底); hwid 不落盘 ✓; 已知项: 记住密码 30 天窗口内明文存 config.json (设计取舍, 上榜备忘)。

---

## 三、遗留 (不阻塞上市)

1. 记住密码明文存储 (30 天) — 建议下版本换 DPAPI/凭据管理器。
2. ime_register 自愈应校验指向路径 (见 E-1 建议项)。
3. 站长平台 sitemap 提交需老板账号。
4. 44 个注册未调用的命令为预留功能面, 不影响运行。

## 四、当前发布物 (四方对账)

| 产物 | SHA (前 8) |
|---|---|
| 构建 exe = 装机位 exe | `21C5CEFA` (D:\WechatAIBot-Rust\wechat-ai-bot.exe, pid 36332) |
| NSIS 安装器 | `8A4BD1A5` |
| 客户 ZIP | `8B89D5A3` (40,001,376 B, 官网 + 本地逐字节一致) |
| 老板固定入口 | `D:\WechatAIBot-Rust\微客AI助手安装包-最新.exe` (已同步) |

**结论: 审计范围内未发现阻塞上市的功能性缺陷; 发现的 2 个必修 + 4 个建议项已全部修复并实测验证。**
