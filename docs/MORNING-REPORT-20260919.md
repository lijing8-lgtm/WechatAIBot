# 微客AI 夜班晨报 2026-09-19 05:00 前

> 夜班任务: 老板休息令 "综合微客AI助手项目的全盘, 看需要设置什么样的目标, 你可以工作一整夜"。
> 四阶段全部收口: ①收尾+帮助文档 ②VB-CABLE 一键安装取证 ③逐条回复审计+边界补测 ④全盘体检+本晨报。
> 所有动作遵守: 生产 ECS 只读 (备份修复只验证了修法, 没动生产脚本) / 不打包 (无新打包令) / 不发真实客户消息。

---

## ⚠ P0 待拍板: 云端数据库备份连败 7 天 (数据本身无损)

**发现**: ECS 上 weikeai_license (微客授权/订单/分佣库) 的每日备份从 **9/12 起连续 FAIL**
(`疑似0字节假备份, size=374B`)。9/9~9/11 是好的。

**根因** (只读取证钉死):
1. 备份脚本 `mysqldump ... weikeai_license` 不带账号参数, 吃 `/root/.my.cnf` 默认值;
2. `.my.cnf` 默认账号现在是 `dingdang_auth_user` (9/11→9/12 之间变的, 恰逢 9/12 06:45 服务器重启);
   该账号对 weikeai_license 无权限 → mysqldump 只写出头注释就死 → gz 374B;
3. 大小闸 (<500B 判假) 一直在正确工作, 所以这 7 天没有把假备份当好备份 —— 闸有效, 源头坏了。

**影响**: 万一库坏, 只能回滚到 9/11 的备份, 且那份缺 9/18 分佣批的 3 张新表
(ActivationCodes/Commissions/PayoutRequests)。**当前活库无损**: Users=3 / Licenses=3 / Orders=20,
数据文件 9/18 02:23 仍在正常写; 授权服务 9/1 后几乎没有请求 (客户走 JWT 服务)。

**修法已验证** (在 /tmp 试跑后已删, 没动生产): 脚本里加
`-h 127.0.0.1 -u weikeai_license_user -p<app凭据>` → 完整 dump 3575B / 8 表全出。
改生产脚本是 ECS 写操作, **等你批准**, 批准后 1 分钟改完 + 立即手动补跑一次真备份。

---

## 今夜工作明细

### 1. 收尾 (完成)
- 启动日志版本串改编译期常量 (`env!("CARGO_PKG_VERSION")`) — 昨晚已提交 476e7c9,
  未进 5.9.11 包, 随下一版出包 (生产日志里那行 "[init] v5.9.10" 就是它, 装的确实是 5.9.11)。
- **帮助文档补齐** (设置-帮助弹窗, 客户可见口径): ①"8. 设置"新增「语音回复」整块
  (开关/音色/时机/1条=3条/虚拟声卡一键装) ②FAQ 新增第 12 问「想用语音回复客户怎么弄」
  ③第 13 问「语音开关点不动/语音发不出去」。随下一版出包。
- watcher.rs 里 12 处 "v5.9.12" 注释标签改为实际随包版本 "v5.9.11" (防止以后考古误导)。

### 2. VB-CABLE 一键安装取证 —— ⚠**抓出三个真缺陷并已修复** (本夜最大战果)
- 零风险取证 (昨晚已完成): 驱动 CAT 签名 **Valid** (Microsoft WHQL) / INF 类 GUID 与代码闸门
  完全一致 / 官方 Pack45 原包下载留档 (D:\build_tmp\VBCABLE_Driver_Pack45.zip, SHA b950e39f…),
  我们随包的 INF/SYS/CAT 与官方**逐字节一致** (61c857be/f0134460/0a921eba)。
- **缺陷发现过程**: 写了"真 INF 第二实例端到端"自检 (在首个空槽 0001 装一个真实例→验→精确拆回,
  全程不碰在役的 0000)。三轮真机跑出三个根因, 每轮机器都零残留 (安装函数自带回滚 + 拆回前不
  做内容断言):
  ① `0xE0000219 SPAPI_E_NO_ASSOCIATED_SERVICE` — 建节点没挂硬件 ID, 单 INF 匹配不到 models 行
     → 修复: inf_hardware_ids() 解析 INF + SPDRP_HARDWAREID 挂节点 (devcon <hwid> 等价);
  ② 挂了 HWID 依旧 0xE0000219 — 缺驱动选型两步: SetupDiBuildDriverInfoList +
     DIF_SELECTBESTCOMPATDRV (devcon InstallCmd 同款前置), INSTALLDEVICE 拿不到已选驱动节点;
  ③ 选型过了换报 `0xE0000217 SPAPI_E_BAD_SERVICE_INSTALLSECT` — 真 INF 的 ServiceBinary 用
     dirid %13% (驱动商店), 必须先 SetupCopyOEMInfW 导入商店再装 (官方 Setup.exe 实际走法)。
- **修复后全绿** (提权真机, exit=0): `install_devnode(真INF) -> Ok(false)` (装成功+端点当场就绪,
  无需重启) → 新增节点恰 `ROOT\MEDIA\0001` → 精确拆回 exit=0 → 残留 [] → 既有设备/端点原样在。
  同场 8 测全过 (含 2 条新增 HWID 解析单测 + dummy INF 回滚路径自检)。
- ⚠**波及警示: 5.9.11 已装版的一键安装在"没装过 VB-Cable 的客户机"上必然失败**
  (本机因已装 0000, 按钮按设计隐藏, 所以出包前验不到)。客户不被困死: 失败会有明确报错,
  且设置页还有"自己去装"官网下载兜底。**修复必须随下一版出包 (高优先)**。
- "卸载生产 0000 → 装回"的最后一格仍留给你值守时做 (安装链已实证, 拆装无忧; 无装机器首验同理)。

### 3. 逐条回复代码审计 + 边界补测 (完成, 测试 2/2 绿)
审计结论 (排水循环 watcher.rs:1318-1408 + pending 判定 3149-3166):
- 补轮预算 `PEER_DRAIN_MAX=4` 只在「本轮真回了 + 回完画面里还有未回」时递减;
  失败轮不烧预算也不会死循环 (PENDING 标志每轮开头清零, 只有成功回复后才可能重置)。
- 防双回复闸完整保留: 回复成功且无剩余 → A11-B 立即断; 单飞闸帧只在「全部回完」时记账。
- 账本为空 (软件重启后) → 选靶恒 None → 不翻旧账, 行为与拍板一致。
- 语音定向转写失败 → `stalled_voice_y` 当轮标记为"已处理"防原地打转, 下一次触发会重试转写。
- 两道选靶上限 `PEER_SCAN_MAX=6` / `PEER_SCAN_MAX_GAP=520px` 此前**零测试覆盖**, 已补:
  新测试 `pick_unanswered_target_scan_caps` 钉死 5 种边界 (8 连发只取窗内最老 / 520px 整=窗内
  / 521px=出窗 / 出窗语音不当候选 / 距离先于条数截断)。
- 测试结果: `pick_unanswered_target_rules` + `pick_unanswered_target_scan_caps` **2 passed / 0 failed**。
- **全量套件 @ HEAD (af3ad67)**: `run-tests.ps1` 同款单线程跑法 → **435 passed / 0 failed / 3 ignored**。
  (勘误: 我先裸跑 `cargo test` 默认并行时 kb 两条测试挂了 —— 套件依赖进程内全局状态,
  run-tests.ps1 头注释早写明必须 `--test-threads=1`, 是跑法问题不是代码回归; 此坑已记录)。

### 4. 全盘体检 (三面只读, 完成)
| 面 | 结果 |
|---|---|
| 官网 | version.json=5.9.11+SHA 一致; zip 在线 (37,712,706B); 页面 5 处 5.9.11 标记齐 (剩的 "5.9.10" 是"上一版"更新说明, 正常) |
| 云端服务 | License 服务 (pm2, 9/12 起在跑) 核心 3 路由活; JWT 服务 (8/16 起) 活; nginx/mysql 正常; 内存余 1.6G |
| 推荐返佣/激活链 | 客户端调的 3 个路由 (bind/summary/withdraw) 全部在线, 未登录正确返 401「未登录」 |
| 客户端生产位 | 5.9.11, SHA 390644a1… 与构建一致 (MATCH), 进程 23:52:35 起在跑, 启动日志干净, 每日本地备份 OK |
| 磁盘 | ECS 用 77% (余 8.6G) — 暂不紧张, 记录在案 |

---

## 遗留清单 (优先级)

- **P0 备份修复** — 等你批准 (一行改动 + 立即补跑一次真备份; 顺手把 9/11 后缺的 3 张新表补进备份)。
- **P0 VB-CABLE 修复随下一版出包** — 5.9.11 的一键安装在全新客户机必失败 (本页第 2 节),
  代码已修好 + 真机自检全绿, 只差出包 (需你的打包令)。出包前客户兜底 = 设置页"自己去装"。
- **P1 待真机** (只有你能做):
  ① 找台没装过 VB-Cable 的机器点「一键安装语音声卡」, 看日志 `[vbcable]` 行 (修复后的包);
  ② 让客户/小号连发 2~3 条 (含 1 条语音) 验"逐条回复";
  ③ 你值守时, 本机可做"卸载 0000 → 一键装回"的最终实证 (官方 Pack45 原包已留档兜底)。
- **P2**:
  - 帮助文档改动 + 版本串日志修 + scan_caps 测试都随**下一版**出包;
  - ECS 磁盘 77%: 下次清理可看 /var/backups 旧包与 docker 残留;
  - 微客栈 .NET 源码在 ECS 是 8/15 快照, 比活库表结构旧 (文档性差异, 提醒勿拿它当权威)。

## 待老板 (晨起 3 件事)
1. 拍板备份修复 (P0) + 给下一版打包令 (带上 VB-CABLE 修复, P0);
2. 连发 2~3 条 + 无装机器声卡首验 (P1 两件);
3. 今晚其余改动 (帮助文档/日志修/测试) 已在仓库, 会随下一版一并带上。

---

## 附录 A: 真机自检原始输出 (scripts/vbcable-selftest.log, 最后一轮全绿)
```
[selftest2] endpoint_before=true
[selftest2] install_devnode(真INF) -> Ok(false)            // 装成功, 端点当场就绪
[selftest2] 新增节点(应恰 1 个): ["ROOT\\MEDIA\\0001"]      // 首个空槽, 精确 1 个
[selftest2] 拆回 ROOT\MEDIA\0001: exit=0
[selftest2] 拆回后残留: []                                  // 零残留, 0000 全程无恙
[selftest2] endpoint_after=true
[selftest2] 装成功路径实证: needs_reboot=false
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 433 filtered out
exit=0
```
三轮根因复盘: ①无 HWID → 0xE0000219; ②无选型 (BuildDriverInfoList+SelectBestCompatDrv) → 仍 0xE0000219;
③无商店导入 (SetupCopyOEMInf, dirid %13%) → 0xE0000217; 三修全补后全绿。
