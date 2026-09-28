# 微客AI助手 — AI 交接文档 (HANDOFF)

> **接手 AI 第一步：整篇读完本文件，禁止先盘点仓库。**
> 版本: 2026-09-20 18:3x | 交接自: **v5.9.17 发布轮 (§1.9m)** ← 前序: 5.9.16 发布轮 (§1.9k) + 9/20 中午卡死事故轮 (§1.9h) + 防冻死全面扫查 (§1.9i) + 微信卡死事件轮 (§1.9j) + 渲染挂死检测 (§1.9l) | 当前线上版本: **v5.9.17**

## 1.9m v5.9.17 已出包/已部署/已装机 (2026-09-20 18:2x, 老板令「出包」)

**随版内容** = §1.9l 渲染挂死检测 + vision 白图护栏 + §1.9i 遗留 8 条同步命令全 async 化销账 +
build_installer **版本号三处一致性硬闸** (本轮首用即过 — 打包名一次翻新, 不再靠事后人眼)。

**发布账**: 三处版本号 5.9.17 | exe SHA `1f961c4d44dd384124f999e035074f3a705d87bcd972454d41bd8f911c4d24b2` |
zip SHA `db9c06f5eb6f329c4b746cee5a9fb334815a7136e54f1c41508c6c4f801c168f` (本地==公网 curl 复验) |
make-zip/verify-zip 三重 PASS | version.json+官网 5 处已推 page=200 |
装机 6s 版本翻新+SHA 逐字节终验 | 注册表前置闸过 | VB-CABLE 4 件 SHA 全对 |
数据存活 (人设 5/5, KB base=97, 每日备份 OK) | 18:27 横幅 v5.9.17 编译期常量落地 | pid 36088 Responding=True。

**待老板**: 点「开始运行」恢复值守 (旧例, 不自动启动)。ECS `WeikeAI-v5.9.16-setup.zip` 留作回滚垫,
老板验收 ("吱") 后删。渲染挂死检测的实弹验证 = 下次微信再白屏时看是否弹提醒。

## 1.9n 9/20 晚: 全站文字大审查 (官网 25 文件已修已部署 + 应用帮助页重写进库存)

老板令「检查所有文字, 不合适的全部修改」。双路审查 agent (官网 25 文件 + App.svelte 全部用户可见文字)
→ 三轮带断言脚本 `scripts/site-text-audit-920.cjs` (幂等可重跑) + 手工精修帮助区。已上线。

**修了什么 (归类)**:
1. **事实错误**: 行业套包全站写"7 大(含定制/房产)"= 不存在 → 实际 **6 行业(电商/门店/上门/批发B2B/教培/人力资源)**;
   FAQ 页 19 问全站引用"12 问"; 首页能力卡 10 张说"九个"; 无限版"不限量"与每日 2000 条防刷上限冲突
   (terms 一直是对的, 其余页面对齐); "年卡只付半年钱"对无限版算术不成立 → "低至半年价"口径;
   天气帮助"未来三天预报"超售 (后端只有实时) → 删; "1 分钟内到账" → "几分钟以页面为准"。
2. **机制暴露去术语**: OCR 模型/多模态/视觉直读/挂接协议/进程/读屏幕/KB/三级降级/灰度/webhook/
   解耦/SOP/hook+注入 (帮助里还教英文术语) 全清。⚠ 保留判断: "不读内部数据、像本人一样键鼠操作"
   这类**给用户澄清隐私/安全**的抽象说法保留, 只删实现细节词。
3. **绝对化降级** (永不沉默/绝不外流/完全合规/100%/最稳/最值钱): → 设计性表述。**封号口径以
   ban-risk 篇为基准**(全站唯一"不做承诺只做拆解"的范文), 首页两处封号答案补了免责尾句。
4. **合规硬伤**: 话术模板篇"截图好评领 3 元返现"= 教唆违反电商法 → 改合规晒单话术。
5. **口径统一** (全站最大矛盾组): "试用全功能可用" vs "语音/天气/快递=专业专属" → 统一
   "核心 AI 回复功能全可用 + 增值功能按档位" (terms 合同句同步); "聊天记录不上传第三方" vs
   云端推理事实 → 统一"本地保存, 仅生成回复瞬间加密传输、服务器不留存; 学习资料主动上传才存自己账号"。
6. **帮助页与实现对齐** (App.svelte, **随下一版出包**): 六章按真实侧栏重写
   (主页/规则/资料三标签/名单三标签/联系人/购买/设置/关闭), 严格白名单模式位置从"规则页"改到
   "名单页顶部", 删不存在的服务连接/关于卡/表情卡, 补发送素材+群聊@介绍, 状态示例用真实横幅文案,
   账号徽章对齐"已激活/未激活", 退款口径=官网页(7天+0条AI回复), "工作台"→"主页"。
7. UI 小项: payOrderStatus 英文直出→人话; "已冲销"→"已失效"; 多模态→"文字图片都能看懂"。

**验证**: 公网 curl 实锤 (19 问/6 大套包/十个能力/返现=0/挂接=0/OCR=0); vite build 绿; 全量测试绿后 commit。
**下版出包时带上**: 帮助页改动 (App.svelte) 目前只在库存, 老板机跑 v5.9.17 还是旧帮助。

## 1.9l v5.9.16 后加料: 微信渲染挂死检测 (待随下一版出包)

9/20 下午微信白屏十几轮 AI 傻转无人知晓 (§1.9j) 的**根治加料** (不只是提示词):
- **判据 (保守)**: 走到步骤5.5 = 消息铃已响必有新消息; 该轮聊天区 OCR 无文字 (`chat_area_has_text=false`)
  且图片气泡也没有 (`bubble_found=false`) = "零读"一轮。**连击 ≥3 轮** (`render_stuck_suspect` 纯函数+单测) →
  toast + 前端事件 `wechat-render-stuck` (弹窗+待办红条+flow 留痕, 复用 tray 强提醒同款样式)。
- **自动收口**: 任何一轮读到东西 (聊天区有文字 或 找到气泡) → 计数清零; 若此前提醒过,
  发 `wechat-render-ok` 自动撤弹窗/红条, 不用用户手动关。
- **误报余地**: 对方连发 3+ 条本程序认不出的类型 (视频/特殊表情) 理论可触发 —— 文案已写明
  "若是刚发的认不出的类型可忽略本提醒"; 阈值刻意 3 轮 (2 轮不算: 刚点开未渲染完的过渡期)。
- 代码位: `watcher.rs` (static RENDER_ZERO_STREAK/RENDER_NOTICE_SENT + 计数嵌进步骤5 后/5.5 后两处,
  notify/emit 在 process_one_round 前); `App.svelte` (wechatRenderStuck/renderDialog state、
  两个 listener、红条、弹窗)。vite build 绿。
- **老板机现跑的 5.9.15/16 exe 没有这个检测** —— 下版出包带上。

## 1.9k v5.9.16 已出包/已部署/已装机 (2026-09-20 15:1x, 老板令「出包」)

**随版带走 (三轮累积, 代码 commit 见 §1.9h/i/j)**: b05179f 防冻死补丁 + 63fa76c 全仓阻塞命令
async 化 + 9c2983f 登录页/托盘双状态提示 & 防双击。

**发布账**: 三处版本号 5.9.16 (tauri.conf.json / Cargo.toml / installer.nsi APP_VERSION) |
exe SHA `9243991c77ae1dd6d137a71b3c2fd33763ca12ed2c04fc4a1519fa4744966cc2` |
zip SHA `c43e1aea2827cbcd63ec0115de2ef979deab752a7fd294189e342003bb30e113` (本地==公网 curl 复验) |
NSIS 36.0MB → make-zip/verify-zip 三重 PASS (EFS 0x800/条目名/解压 SHA) | version.json+官网 5 处已推
| 装机 6s 版本翻新+SHA 逐字节终验 | VB-CABLE 4 件 SHA 全对 | 注册表 InstallLocation 核对通过 (无 LocalTest 残留) |
数据存活: 人设 5/5, base=97 条, suggest 3 pending, 每日备份 OK, 登录态 config 未动 |
新机启动横幅 v5.9.16 ✓ 15:14 起 Responding=True。

**⚠ 本轮执行教训 (自己踩的, §5 第 1 条文档早就写全了还是漏)**: 出包时只改了两处版本号,
**漏了 installer.nsi 的 `!define APP_VERSION`** → 第一次 NSIS 打出包名仍是 5.9.15 (内容却是新 exe)。
兜底自检配方: **NSIS 产物文件名自带版本号 = 天然交叉核对点, 出包后第一眼必看输出文件名是否翻新**,
不对就重打 (旧名产物当场删除, 不留混淆)。**§5 流程要逐条对照着执行, 不能凭记忆。**

**待老板**: 真机点「开始运行」→ 值守恢复; 语音开关/防冻死 (网络慢时界面不卡) 顺手体验。
ECS 旧包 v5.9.15 暂留作回滚垫, 老板验收通过后删 (deploy-v5916.ps1 已删 13/14)。

**销账 (同日 15:2x, 老板回「吱」= 验收通过)**: ① 值守已恢复 — 15:16:40 `[core] try_start pids=[微信6进程]`
(防冻死轮新加的 warn 级入口日志在 release 首次可见 = 日志闸生效实证), 之后零 err/零锁超时;
② ECS `WeikeAI-v5.9.15-setup.zip` 已删 (公网复验 404), 盘上只剩 5.9.16 (200); downloads 目录收口。

## 1.9h 9/20 中午老板报「微客AI助手卡死」— 已恢复 + 防冻死补丁 (已随 v5.9.16 出包, 见 §1.9k)

**现场还原** (11:09~11:53):
- 11:09:17 `[calibrate] FAIL: 窗口尺寸异常 296x388` — 老板点「开始运行」链入口; **之后监控整天没起来,
  runtime.log 再无业务日志** (只有每 30 分钟的 p4 心跳)。
- 11:20:48 主进程 (43172, `--update` 模式拉起) 亲自 spawn 了一个**提权的自身副本** (35944),
  该子进程 60K 内存一动不动僵死; **主窗口同时起 Responding=False, 冻死至 11:53**。
- 11:53 ZCode 处置: 杀 43172 → **35944 同秒自行消失** (它在等父进程持有的东西, 父死锁放, 办完事退出);
  重启新实例 42400 正常, v5.9.15 横幅正常, 30 秒观察无异常子进程。

**根因定位现状** (诚实记录):
- 全库穷举自拉起点: ShellExecuteExW 仅 2 处 (ime/vbcable, 都**先记日志且带 120s/180s 超时**),
  Command::new 11 处 (无一能提权); 两处事前日志 + ime 的事后判断日志都**不在** runtime.log 里。
- TSF 机器级档案在注册表 (HKLM CTF TIP {A5A433DA...} 存在) → ime 路不可能触发。
- `install_vbcable` 本来就是 `#[tauri::command(async)]`。**精确卡点未钉死** — 进程已杀, 无法取栈。
- 主嫌疑 (旁证最强): 「开始运行」= `trigger_start_pids` **同步命令跑主线程** → `core_trigger::try_start`
  里 `STATE.lock().unwrap()` **死等锁**; 若上一轮异常滞留 STATE → 主线程永挂; 且入口日志是 info 级
  **release 被优化** → 卡死现场零日志, 与现场完全吻合。

**已打防冻死补丁 (工作区, 测试后 commit, 随下版出包; 未出包前老板机跑的是 5.9.15 无此修复)**:
1. `ime_enable` / `voice_test_send` / `trigger_start` / `trigger_start_pids` / `trigger_stop`
   **全改 async** — 任何内部卡住都不再冻结 UI (9/20 事故类根治)。
2. `core_trigger::try_start`: 入口日志 info→**warn** (release 可见) + STATE 死等改 **5s try_lock 超时**,
   拿不到回人话「请点停止后再开始, 不行就重启软件」+ err 日志。
3. `ime_register` / `vbcable_install` 提权等待补**事后日志** (用时 ms/读码/退出码)。
4. `vbcable_install` 驱动直装套 **90s 超时线程** (设备服务卡死时回人话, 不再无限吊着)。

**附带发现/待办**:
- ~~微信主窗当时缩在托盘/异常态~~ → **9/20 下午修正误诊 (见 §1.9j)**: 11:09 calibrate FAIL 的
  "296x388" 实为**微信登录窗** (微信从早上就没登录, 不是缩托盘)。判据配方: 找微信窗口后
  **尺寸 <400x300 = 停在登录页**, `watcher::wechat_login_state()` 早就有三态区分 (v5.37),
  托盘态和登录态的提示话术必须分开 (v5.9.16 已改, 见 §1.9j)。
- 老板机 9/16 17:11 起未重启 (4 天+), 上午还出现过提权僵尸进程 — **建议今天重启一次**。
- 冻死现场取证配方 (下次再冻): **先** `powershell Get-Process <pid> | Select Responding` + 记下
  子进程 WMI CommandLine/ParentProcessId, 有条件先 MiniDumpWriteDump 存栈, **再**杀进程。
- ~~`voice_qr_poll` 也是同步长命令, 未改~~ → **9/20 下午已销账, 且升级成全面扫查, 见 §1.9i**。

## 1.9j 9/20 下午老板报「微信卡死了」— 微信本体渲染挂死, 已重启恢复 + 提示词双状态改进

**事件还原** (靠微客AI runtime.log + 现场取证):
- 今天微信**从早上就停在登录窗** (296x388, 同标题"微信"同类 Qt51514QWindowIcon, 不占任务栏图标)
  — 上午"卡死"报告时的 calibrate FAIL 就是这个 (误诊为"缩托盘", §1.9h 已修正)。
- 12:56 微客AI 读到正常会话 (那时微信在桌面被点开过); ~13:2x 微信**聊天区渲染挂死**:
  进程/窗口活着 (Responding=True, 908x770 可见), 但会话消息区纯白 — 我用 PrintWindow 抓微信
  窗口像素实锤; 微客AI 同时段 OCR 读空/气泡检测 found=false 互证。**微信自身问题**
  (机器 9/16 起 4 天未重启是温床), 与微客AI 无涉。
- 处置: 停微客AI → 最小化/改尺寸强制重绘 (两次无效) → **taskkill Weixin 全组 + 重启微信**。
  新微信渲染正常, 落在登录页 (账号"李晶"+「进入微信」按钮, **无需扫码**)。合成点击 (真鼠标
  坐标 ×3 + SendMessage) 均未能替老板点登录按钮 → **留待老板手点「进入微信」+ 微客AI「开始运行」**。
- 微客AI 已由我重启 (pid 32236, Responding=True)。

**顺藤摸出的产品缺陷 + 已改 (v5.9.16 随下版)**: 任务栏门卫"找不到微信图标"分支把
**登录页状态误喊成"微信被收进托盘了, 请点开微信窗口 (别点×)"** — 老板对着屏幕找不到该点哪,
被绕了一整天。修法 (复用 v5.37 现成三态, 不造新轮子):
1. `taskbar_actuator.rs` 门卫 None 分支: `wechat_login_state()==ScanQr` → 文案改"微信停在登录页:
   点「进入微信」或扫码登录"; 真托盘态保持原文案。toast + 前端事件 payload 同步分状态。
2. `main_loop.rs` ScanQr 文案: "用手机扫码登录" → "点「进入微信」(或手机扫码)" — 新版记住账号
   时根本不用扫码, 旧文案害老板找二维码。
3. 前端 `App.svelte` `trayReason` state: 红条/弹窗/flow 三处按 "login"|"tray" 双文案
   (payload 缺省按 tray, 向后兼容)。
4. 另一处防回归: `report_pack` async 化后双击会并发收集 → 前端加 `reportBusy` 锁+按钮 disabled。

## 1.9i 9/20 下午: 全仓阻塞命令大扫查 (冻死事故类根治另一半, 随下版出包)

1.9h 只 async 化了事故当时点名的 5 条命令。本轮把 lib.rs 全部 ~140 条 `#[tauri::command]`
逐类审计 (阻塞原语反查: reqwest::blocking / thread::sleep / 锁 / CPU-DSP / 播放等待),
**12 条前端可达的阻塞命令**全部改成仓内已验证的 `async fn + tauri::async_runtime::spawn_blocking`
(cloud_quota_fetch 同款; ⚠ reqwest::blocking 不能跑在 tokio worker 上, 必须 spawn_blocking 才合法):

1. **STATE 锁类**: `trigger_status` / `trigger_stats` — 前端轮询 + 启动对账必查 (5.9.10 链),
   内部 `is_running()`/`stats()` 都是 `STATE.lock().unwrap()`, 与 9/20 事故同款死等面。
2. **网络等待类**: `voice_qr_create` / `voice_qr_poll` (15s GET + ensure_token 过期时触发网络重登) /
   `voice_enroll` (**90s 超时上传**) / `voice_say` (TTS) / `media_send_suggest_desc` (资料解析+ai_call)。
3. **播放等待类**: `voice_preview_play` — `play_wav_to_device` 阻塞到整段播完 (时长+10s 兜底),
   试听 5s 语音 = 旧代码主线程冻 5 秒+。
4. **CPU/IO 类**: `voice_record_stop` (join 录音线程+DSP 链) / `voice_import_file` (解码+DSP) /
   `report_pack` (拷 10 张大调试截图)。

返回形状变化仅三处 (String/值 → Result): trigger_status / trigger_stats / kb_embed_search;
前端三处调用点逐一核对过: 成功分支值不变, 且都已有 try/catch 或 .catch 兜底。

**~~未动的同步命令~~ → 9/20 傍晚全部销账**: `send_image`/`send_file`/`voice_convert`/`ocr_init`/
`ocr_run_now`/`screenshot`/`voice_scan` 改 `#[tauri::command(async)]`; `ai_login_status` 改
async fn + spawn_blocking (ensure_token 过期会走 reqwest::blocking 网络重登, worker 上会 panic)。
前提核实过: 这批函数生产链 (reply_pipeline 发图/发文件、watcher 语音右键) **本就在 worker 线程跑**,
且 UIA/OLE 调用各自 CoInitializeEx (uia_send/ole_dragdrop 自带) — 出主线程安全。
license_status (缓存)/calibrate_screen (毫秒级找窗+读矩形)/auth 本地写盘类 — 无长等待, 保留同步。

## 1.9g v5.9.15 已出包/已部署/已装机 (2026-09-20 02:0x, 老板拍板「完全相信 AI」+看图链根治)

**老板报障/拍板**: ①③"发了图片给 AI, AI 没识别图片内容, 回复牛头不对马嘴" (收图看图问题, 非发送问题);
②"对面明明没要报价单, 这边 AI 却发送了" (22:58:06~22:59:19 71 秒连发 4 次实锤, 对面 AI 推销话术
"您发报价单是想看哪款呀"命中关键词意图闸); ③"核实检测图片时有没有反色, 我记得以前是有的";
④**拍板原话**: "是不是应该完全让 AI 来判断应该发什么？而不是关键词。关键词有误触发的情况。应该相信 AI 的判断。"

**本版内容 (全部落地)**:
1. **关键词意图闸整体移除** (老板 9/20 凌晨拍板, watcher.rs ~405 行函数群全删):
   resolve_media_gate/is_material_request/is_elliptical_ask/is_inbound/INBOUND_PATTERNS/
   pick_generic_asset/best_send_asset/overlap_score/norm_asset_name/recent_peer_texts/MediaGate
   enum/gate_dedup_ok/MEDIA_GATE_LAST/note_gate_sent/gate_dedup_check + 9 个测试全删。
   步骤9 media_refs 现在只来自 extract_media_refs (LLM 标记) + sanitize 全名格式纠偏。
   ⚠ 以后不要再提"关键词/正则判意图"方案, 老板明确否决过 — 修误触发只能走 prompt/模型能力。
2. **sanitize_reply_media_leak 砍 b) 分支**: "主名+发送动词→只补发"也是误触发面 (AI 自己话说
   "自拍照发您啦"≠客户要); 只留 a) 全名(带扩展名)出现→剥名转标记 (防客户收到文件名字符串)。
3. **prompt 铁律** (ai.rs 素材标记规则): "客户没有索要时绝不主动发送任何资料/图片 — 哪怕话术
   上下文提到了资料名 (比如自己在推销里说'您发报价单是想看哪款'), 那不是客户在要, 发了就是骚扰。
   只有客户本人明确开口要, 才追加标记。"
4. **看图链根治** (①的修): 步骤4.8 前置 detect_peer_image_bubble → extract_peer_messages 加第7参
   image_bubble: 气泡矩形内的 OCR 块整组剔除 (块中心在 rect 内), 该位置产出 PeerMsg{text:"[图片消息]",
   is_image:true}; 选靶选中图片消息 → 气泡 PNG 直传主 LLM (A11-A 看图直答, vision_used=true);
   非最下面的图片消息一律当"已处理"边界; groups 统一尾部 sort_by_key。之前: 图片内文字被 OCR 当
   消息碎片喂 LLM (22:58:37 选靶"说明后目识加和店个四配都仕止吊运行"即碎片) → 答非所问。
5. **"反色"核实结论 (老板问③, 后经老板澄清实指"改RGB" — 修正记录)**: 两个仓库都**没有反色**
   (grep 反色/Invert 零命中; 反色数学上不改变方差/Canny 幅度, 对检出气泡无效)。老板记忆里的
   改动 = **v5.12b (8/31 16:00 老板拍板) "不用灰度, 改 RGB 三通道"**: 检测入口不转灰度, B/G/R
   三通道各跑 Canny 再 OR 合并 (image_detect.rs:80-113), 内部 stddev 三通道分别算取最大
   (:229-258), 三个调用点全传原始彩图 cap.bgr — **该改动一直在用, 5.9.15 完整继承**, 兜的正是
   "图片颜色与聊天背景明暗度接近"的漏检场景。内部纹理阈值另在 v5.19 (8/31) 放宽过 18→14。
   **残余缺口**: 图在 R/G/B 三通道都与背景几乎同值 (真正完全融入) 仍漏检 → 后续走气泡外形
   (边框) 检测, 别动内容阈值 (会误吞文字气泡)。

**发版证据**: 438/438 绿 (run-tests.ps1; 5.9.14 基线 445 − 9 个意图闸测试 + 1 个图片气泡新测试)
→ vite 新鲜度闸 PASS (index-DIvK2HHG.js 新于 App.svelte) → cargo release **7681eb5e** → NSIS
setup → zip 三重 PASS → ECS zip SHA **591785fd** 回读一致 + version.json 5.9.15 + 官网 5 处替换
→ **install-5915 6 秒装完**, 装出 exe 7681eb5e == cargo 产物逐字节, VB-CABLE 四件 SHA OK →
进程 43172 跑 v5.9.15, 教材自愈 0/402 (垃圾已清)。

**★新坑钉死 (5914 装机假超时根因)**: **NSIS 保留包内文件的打包 mtime** — 装机位 exe mtime
02:03:56 = cargo 构建完成时刻, 不是安装时刻 (02:06) → 旧判据 "mtime ≥ installStart" 永不满足。
install-5915 判据已换代: FileVersion 翻新版号 (5.9.14 在装, 翻 5.9.15 即证明覆盖) + SHA256 终验
(NSIS 写一半时 SHA 不符, 自动续等) — mtime 彻底退出判据。

**待老板真机验收**: 本机点「开始运行」; **对面李翠机升 ≥5.9.14** (复读根治的前提, 5.9.15 更好);
验: ①连发几条看逐条回复 ②发图片看 AI 是否看懂内容再回 ③两 AI 对聊看是否还误发报价单 ④语音听有无表情词。

## 1.9f v5.9.14 已出包/已部署/已装机 (2026-09-20 00:3x, 老板深夜四连报)

**老板报障 (对面=李翠机也已升 5.9.13)**: ①语音仍不回+一次"语音过短"提示 ②发图片/表情对面看不到 ③对面 AI 仍复读"这图23:35…" ④"我问一句回答一长串"(两张截图) ⑤语音念出"微笑"两字 ⑥令: 接入 qwen3.8-flash (现 3.7-flash)。

**六修 (commit 10d2791, 445 测绿)**:
1. **语音念表情** = strip_voice_markers 只管方括号; emoji unicode (😊) 与圆括号 "(微笑)" 漏网 → TTS 念成表情名。修: voice_reply_gate 加 `strip_for_speech()` (剥 emoji 1F000-1FAFF/2600-27BF/2B00/2190/FE0F/200D + 圆括号整段), 剥完 <2 字走既有"无可念内容"降级文字。
2. **"语音过短"** = 微信「按住说话」"说话时间太短"提示; 22:57:49 那轮代码走完全程零 Err (Ok 误报), 成功路径 info 在 release 是空操作 → 零日志。修: try_send_voice_reply 合成后 wav <1.0s 拒发降文字; send_voice_message played <1.0s 拒发 (补 KEYUP+还原录音设备); 成功路径 info→warn 全留痕 ("语音已发送: 播放Xs 按住Ys")。
3. **图片/文件对面看不到** = input.rs「疑似空提交」是诊断级 (22:58/22:59 两次 WARN), Ctrl+V 真没生效照旧 Enter 假报 OK; media_commit_receipt 被空输入框骗过。修: **取证闭环升级硬闸** `paste_and_confirm()` — 三次采样 NeverSeen → 重放剪贴板+粘贴一次 → 仍 NeverSeen → Err 中止提交 (不假报成功); Unknown 维持放行。
4. **对面仍复读"这图23:35"** = **CONTEXT 会话上下文是第 4 条通道** (5.9.13 只洗了 RAG 教材/kb_suggestions/history.db), build_messages 每轮把旧例喂回 LLM。修: context.rs push 入口拒收 textbook_junk_hit + build_messages 出口滤存量 (双保险)。⚠ 对面要装 5.9.14 才生效。
5. **一问一长串** = split_bubbles ≥55字试3段 + 逐条回复叠加 = 1进4出。修: seg_counts 恒 &[2] + build_prompt_v2 sys 加「说话的分寸」短句硬约束 (恒定段不破 A30 缓存)。
6. **已回消息 OCR 抖字变体绕过账本** (22:58 同句两次读出不同字符) → 反复接话挤掉语音靶。修: answered_inbound_state 加 `inbound_text_drift()` 模糊匹配 (≥10字+字符重合率≥0.55+长度差<1.5), 短文本仍精确。

**qwen3.8-flash 已切 (服务端, 客户端零改动不发版)**: `/opt/wechatbot-ai/.env` `UPSTREAM_MODEL=qwen3.7-flash→qwen3.8-flash` + `systemctl restart wechatbot-ai` (systemd 守护, 端口 6000)。验证: /health `"model":"qwen3.8-flash"` + 本机 config.json 真实 JWT curl /api/ai/chat 出话成功 (消耗 1 条额度)。备份 .env.bak-model-20260919。

**发版证据**: 445/445 绿 (run-tests.ps1) → cargo release d2403355 → setup 3cdf7b44 → zip 三重 PASS → 公网 version.json+官网 5.9.14 (5 处, 上一版尾串 5.9.13) → 装机位 exe d2403355 mtime 00:28:08 MATCH (装出 exe == cargo 产物逐字节) → VB-CABLE 四件 SHA OK → 进程 41436 跑 v5.9.14, 首启教材自愈清 3/405 (22:58 新入库垃圾)。

**⚠ 新坑 (install-5914.ps1 轮询超时误报)**: 装机实际 2s 完成, 但轮询 90 次×2s 全不 break — `$fv -like "5.9.14*" -and $mt -ge $installStart.AddSeconds(-3)` 判据在"文件已覆盖"时报 180s 超时 (throw 时自己显示 5.9.14/00:28:08)。本次人工按 SHA 核验过关; 下版修脚本 (怀疑 NSIS 保留 zip 内 mtime 或 $installStart 时序, 未深究)。

## 1.9e v5.9.13 已出包/已部署/已装机 (2026-09-19 21:0x, 老板令「全部修复, 下一版更新, 删除所有垃圾知识库」)

**背景 (9/19 19:1x 实锤的双 AI 对聊事故)**: 老板真机发现对面 (李翠机, 也装了微客AI) 一直回
"这图19:13是电脑版微信界面, 说明软件在本地电脑正常运行没抽风" — 时间戳是 LLM 现编的 (那轮没图)。
根因三层: ①学习/RAG 把对方 AI 的输出记成教材, 场景性碎片 (离开截图就无含义) 被当范文 → 复读;
②学习准入闸把 OCR 乱码/系统消息/场景对话全抓进建议库 (90 条 pending 零确认); ③**两台 AI 互聊
互相学习**, 人聊一次产一条教材, AI 对聊每轮都在产。本机 kb_suggestions 里同款条目 count=4 实锤。

**本版内容 (全部落地, commit e50dd7d)**:
① **教材垃圾指纹 `ai::textbook_junk_hit`** (纯函数): "这图"/[配图]/[图片]/撤回了/对方已取消/
   "[SEND_"/转文字"占位/钟点时间+画面叙述词 → 判垃圾。RAG 教材 (build_prompt_v2) 与学习准入共用;
② **RAG 教材内容洗白**: 命中指纹的历史条目整条不喂 LLM (history 原文不动, TextDiffer 仍用);
③ **学习准入闸 `kb_suggest::should_capture`**: 垃圾问法不进建议库; **boot 自愈**清 pending/ignored
   里的指纹条目 (adopted 老板采纳的不动);
④ **对聊检测 — 已按老板两次拍板整体移除 (9/19 晚)**: 原设计"90s/4 轮 → skip"老板否决
   ("如何判断是机器人? 优先保证对面消息 100% 得到回复"), 改"只提醒"后老板再拍板**通知也不要** —
   最终 v5.9.13 **不含任何对聊检测/拦截/通知**, 回复链路零干预。复读根治在教材链 (①②③⑧)。
   ⚠ 以后不要再提"基于节奏的对端机器人判定", 老板明确否决过;
⑤ **键盘闸"假停手"根治**: 清框/补完的 SendInput 把 since_bot_last_inject 与系统 idle 同时打到 ≈0,
   is_human_recent 的 300ms 归零误差被自己人刷新 → 清框后首查必判"老板已停手 (等了 0ms)"
   (9/19 19:16:55 真机日志实锤, 老板正在打字被抢发)。修: 回车带放行前静默 ≥1.2s (pause_gate_ok
   纯函数, 15s 有界上限不变);
⑥ **语音根因修复 is_voice 图标融合** (老板报"对面最新版仍不能语音回复"):
   - **判据增强 (代码修复)**: `extract_peer_messages` 加 `voice_icon_ys` 参数 — 步骤4.5 声波图标
     (模板匹配, 不依赖 OCR 文本) 命中 y 与消息锚 y ±45px → 也判语音。旧判据只认 OCR 读出的
     `3"` 形态角标, 小字引号被 OCR 吃掉 → 语音被当文字 → in_voice=false → 回文字 (对面真机复现
     的最可能根因)。文本角标仍是主判据 (图标扫描只返回最新一条 y), 两判据互补, 4 断言单测。
   - **拒因全可见**: 语音跳过原因 debug→warn (release 此前零输出);
   - **"测试一条"补套餐闸**: 自动回复链第一道就是 voice_feature_enabled (专业/无限版专属), 测试
     按钮此前直连合成链: 测试能发、自动回复却静默降级。现在测试前同闸同判, 拒因直达前端弹窗。
     对面取证法: 点「测试一条」→ 语音发出=套餐闸实锤 (升级套餐即修); 报错=弹窗直接给原因。
   - 套餐不一致假设已排除: 前端 quota.tier 与后端 account_plan_cached 同源 (auth plan)。
⑦ **OCR 可观测性**: 耗时分解原是 info (release 空操作), 改慢查询模式 detect>1500ms 才 warn;
   `examples/ocr_bench.rs` 实测: 单次 detect ≈ **300ms** (268-348ms @673×619, 引擎加载 817ms 一次性)
   — 8/30 "2.2-2.8s" 是 max_side_len=1024 时代, 540 折中后已不是瓶颈;
⑧ **教材垃圾启动自愈** `history_store::purge_junk_textbook`: 启动 20s 后台线程清 history 命中
   指纹的条目。装机后实清 **85/479 条** (18% 是垃圾)。

**数据清理 (老板令, 装机前手动)**: 本机 kb_suggestions.json pending 90 条全清 (备份
data/backup/pre-clean-20260919/); kb_auto/kb_unified/kb_seed/kb_pending 扫描零污染;
kb_general 那条 "转文字" 是正常客服知识 (解释功能) 保留; history 85 条垃圾由 ⑧ 清。

**发布链 (重出轮 21:5x 终版)**: vite (20:36) + MSVC release 12m02s → exe 36,736,512 B sha `a8a42efa…`
mtime 21:54; NSIS setup sha `17fc6076751ee931a87ef5d07c2c03dc830b0708b011c64c179742b6dffd7e74`
(37,719,647 B); zip sha `ec6962dc354027d050b7b96d0a1ef97732b82b62fc006cf58d352749d1338c29` (三重 ALL PASS);
version.json mandatory=true; 官网 5 处; 公网 curl 回读逐字节一致 + page=200; 5.9.12 旧包已删;
**生产位装机位 exe sha `a8a42efa…` mtime 21:54 MATCH=True**; 启动日志 `[init] v5.9.13` +
boot 自愈 (suggest 0 pending / 教材垃圾 0/394 幂等 — 首装轮已清 85/479); 进程在跑。
测试 442/442 绿 (storm 测试随功能移除, 新增 is_voice 图标融合 4 断言)。

**⚠ 新坑 (deploy 脚本复制陷阱)**: 从 deploy-v5912.ps1 sed 生成 5913 版时, `s/5\.9\.12/5.9.13/g`
只换了带点的版本号, **没换文件名里的 5912** → gen/site 仍调 5912 脚本, 把公网 version.json+官网
打回 5.9.12 (zip 本身无损)。已 `s/5912/5913/g` 修复并重部署恢复。**教训: 复制版本脚本必须同时
替换带点与不带点两种形态, 部署后必须回读 version.json 确认版本号**。

**⚠ 新坑 (原地重出同版本号的装机假通过)**: install-59xx 轮询判据只有 FileVersion — 原地重出
5.9.13→5.9.13 时旧 exe 也匹配, 轮询 2s 假通过, NSIS 未覆盖完 → 核验装出旧 exe (mtime 停在上一轮)。
修: install-5913.ps1 轮询判据 = FileVersion 匹配 **且** exe mtime ≥ 安装开始时间。
**教训: 原地重出必须用 sha/mtime 验装, 版本号匹配不构成"已覆盖"证据**。

**待老板**: ①对面 (李翠机) 升 5.9.13 后点「测试一条」验证语音 (套餐闸实锤与否); ②连发多条验逐条+
对聊熔断 (两台 AI 再互聊应触发通知); ③无装机器一键装首验仍待; ④is_voice 判据增强 (OCR 丢引号
场景) 待对面日志取证后 5.9.14 动。


## 1.9d v5.9.12 已出包/已部署/已装机 (2026-09-19 10:1x, 老板令「打包部署」)

**本版内容 (全部来自夜班轮)**: ① **VB-CABLE 一键安装三缺陷根治** (P0: 建节点挂 HWID +
补驱动选型 BuildDriverInfoList/DIF_SELECTBESTCOMPATDRV + SetupCopyOEMInf 导入商店解 dirid %13%;
5.9.11 的按钮在全新客户机上必失败, 本机因已装 0000 按设计隐藏所以出包前验不到 —— 真机第二实例自检
(装 0001→Ok(false) 端点就绪→精确拆回零残留) 是交付闸, 跑法 scripts/vbcable-selftest.ps1
filter=vbcable --include-ignored, 提权+WEIKEAI_TEST_MANIFEST=1 缺一即 0xc0000139);
② 设置-帮助补语音回复/声卡 3 处; ③ 启动日志版本串改编译期常量 (装机实锤 `[init] v5.9.12:`);
④ scan_caps 边界测试 (HEAD 全量 435/435 绿)。

**发布链**: vite 重建 (10:0x) + MSVC release 21m32s → exe 36,772,480 B (FileVersion 5.9.12, mtime 10:02);
NSIS 安装包 SHA `4a55ac881f343653e1827857e33f6b23cd1fd00b7f3e75bbdad24e7845814259` (37,711,847 B, 10 硬闸全过);
热更 zip SHA `5d53e22ca6411b1e518936990e98cb5444f1784b9c75c1d0219d1e2d9c11e147` (**三重校验 ALL PASS**);
ECS 部署: 远端 sha256sum -c 对账 → 原子改名 → **5.9.11 旧包已删**; version.json/官网已同步;
公网 curl 回读 SHA 逐字节一致 + 页面 200;
**生产位 5.9.12 已装机 (6s, 装机位 exe sha 2735d391… 与构建产物 MATCH=True)**;
固定入口两处已覆盖 (同 sha 4a55ac88…)。注册表无 LocalTest 劫持残留 (装机前查)。

**装机核验 (全绿)**: FileVersion 5.9.12 / VB-CABLE 随包 4 文件 SHA 全对 / 客户数据存活
(kb_general 14102 B + kb_suggestions 22026 B 与装机前逐字节同值, 无 `.bak_upgrade` 残留) /
新实例 10:17:06 起跑无报错 / 启动日志 `[init] v5.9.12` (版本串修在产包生效)。

**发布链新增两坑 (build-msvc.ps1 已修)**: ① PS5.1 EAP=Stop 下 vite 写 stderr (a11y 警告) 会当异常停脚本
→ vite 改走 cmd /c 全量重定向看退出码; ② 从别处调脚本时 cwd 不定 → vite "Could not resolve entry module"
→ 加 Set-Location $ProjectRoot 钉死。**出包机与云端一致性已核**; 待老板真机: 无装机器首点一键安装 + 连发验逐条。
**云端备份 P0 已修复销账** (老板 9/19 令「执行」, 10:27): `--defaults-file` 独占凭据
(`--defaults-extra-file` 会被 /root/.my.cnf 的 dingdang 账号抢跑), 真备份 3576B/8 表 (含 9/18 分佣新表),
9/11 后第一个完整恢复点; cron 今晚 4:30 自愈。
**version.json `mandatory=true` 已拍板已上线** (老板 9/19, commit 0850d5d): 5.7.0 起的强制升级字段,
老客户启动即被推过 5.9.11 一键装必失败版; 公网已核验 5.9.12 + mandatory=true + sha 5d53e22c,
5.9.11 旧包 404、官网 200 (9/19 复核)。部署链注意: deploy-v59xx 系列用 `release-artifacts/version.json`,
`website/version.json` 只是官网副本 (9/19 已同步到 5.9.12, 曾滞后在 5.8.26)。

## 1.9c v5.9.11 已出包/已部署/已装机 (2026-09-19 00:0x)

**发布链**: 前端 vite 重建 (22:42) + MSVC release 60m02s → exe 36,714,496 B (FileVersion 5.9.11, mtime 09/18 23:42);
NSIS 安装包 SHA `14e5ba71f49e86028c133beb18725e40574205648ae79437410da1b487482929` (35.97 MB, 比 5.9.10 大 90,634 B = vbcable 4 文件压缩后);
热更 zip SHA `273a28653dc8fb300c569770ca0ef697d634e1a16b12caa8d0eab0ba011899a0` (**三重校验 ALL PASS**: 条目名/EFS 0x800/解压内容 SHA);
公网 curl 回读 SHA 逐字节一致 + 页面 200; version.json/官网 5 处标记已同步;
**生产位 5.9.11 已装机 (8s, 装机位 exe sha 390644a1… 与构建产物 MATCH=True)**; 固定入口两处已覆盖 (同 sha 14e5ba71…)。

**装机核验 (全绿)**: ① FileVersion 5.9.11; ② **VB-CABLE 随包 4 文件全部落地且 SHA 全对**
(`vbMmeCable64_win10.inf` / `vbaudio_cable64_win10.cat` / `vbaudio_cable64_win10.sys` / `vbaudio_cable64arm_win10.sys`,
装机位 `%LOCALAPPDATA%\微客AI助手\vbcable\`); ③ 客户数据 8 项全存活 (config/whitelist/persona/kb_general 14102/
kb_auto/kb_pending/stats/rules, 无 `.bak_upgrade` 残留 = 还原链干净); ④ 35 条官网知识 (kb_general.json 14102 B + kb_suggestions.json 22026 B) 在位;
⑤ 启动日志干净 (套包 5 成功/100 条 pending/素材库 4+4 全在位/每日备份 OK)。

**⚠ 装机脚本假失败 (已修)**: `install-5911.ps1` 首跑报 "VB-CABLE 目录没落地" —— **是脚本的错不是包的错**:
轮询判据只等 `wechat-ai-bot.exe` 的 FileVersion 翻版就往下走, 而 NSIS 里 vbcable 的 File 排在主 exe **之后**,
那一刻目录还没建 → 误报。实际 2 秒后 4 文件就位且 SHA 全对 (已核实)。修法 = 核验前先把"等目录出现"变成
显式轮询 (20×500ms), 判据要等产物而不是等先出现的那一半。

**⚠ 本机无法验的一环**: 本机**早就装过 VB-Cable** (`Get-PnpDevice` 有 MEDIA\VB-Audio Virtual Cable + 3 个音频端点),
所以「一键安装语音声卡」按钮在本机**按设计不显示** (按钮条件是 `!voiceCable && planAllowsProFeature()`) ——
这条路径的**首次真机验证必须在一台没装过 VB-Cable 的机器上做**: 点按钮 → 允许一次 UAC → 看日志 `[vbcable]` 行
→ 设置页重新检测应变「已安装」。同理 **逐条回复也未在本机真机验过** (无法模拟客户连发), 待老板真机: 连发 2~3 条 (含语音) 应逐条各回一条。

**待下一版的小修 (本次未进包)**: `lib.rs` 启动日志那行写死 `"v5.9.10: 不自动启动监控"` 与真实版本对不上
(排查时易误判"装的还是旧版"), 已改为 `env!("CARGO_PKG_VERSION")` 编译期常量。**纯日志字符串, 随下一版出包即可, 不影响本版功能。**

## 1.9 v5.9.11 (老板 9/18 · 语音开关根治 + VB-CABLE 一键安装 + **连续多条逐条回复**)

**④ 连续多条消息只回第一条 (老板实报: "连续来好几条消息，比如语音消息时，只处理了第一条语音消息，后面的没有处理"；截图 语音3"/text/语音4"(转文字)/语音2")** — 老板拍板 **逐条回复** (原话理由: 连发少见; 语音转写+合成本身很耗时, 多条转写再合并回复等待不可接受)。取证出**三个结构性死点**, 全修:
1. **只提取最下面一条**: `extract_peer_latest_line` 永远只返回画面最下面那条对方消息, 上面那些从没进过任何判断。
   → 新增 `extract_peer_messages` (全量·老→新, 与旧函数共用 `collect_peer_blocks` 过滤防判据漂移) +
   `pick_unanswered_target` (纯函数选靶: 自下而上扫, **遇"账本说回过"当边界**, 取最老一条"明确没回过"的;
   **账本为空直接放弃**=重启后不翻旧账; 上限 6 条 / 纵向 520px; 语音没转写也算候选)。
2. **语音标记在账本里无从判断 → 永久跳过**: 对方那条是没转写的语音时 `peer_now` 是时长标记 ('4"'),
   `answered_inbound_state` 对它一律 None, 旧判据 `!= Some(false)` 把整轮**永久**跳过
   (真机日志 13:16:05–13:16:21: 十六秒里 8 轮全是"跳过本轮")。
   → 先把标记解析成画面上的转写文本再判; 更早的语音 (非最下面那条) 走新增的 **定向转写**
   (把声波图标扫描带卡到目标 y=±120px, 命中 y 偏离目标 >45px 直接放弃 —— 宁可漏转也不转错条)。
3. **单飞闸把剩下的消息一起挡掉**: 回复后记的那帧哈希把"含其余未回消息的画面"标成"已处理" →
   下一轮早退。→ 回复后若画面里仍有未回消息则**不记帧**, 并在一轮触发内用补轮预算
   (`PEER_DRAIN_MAX=4`) 继续补 —— 触发是**按消息响铃**事件驱动的 (core_trigger 音频峰), 客户连发时
   不一定每条都响铃, 光靠下一轮触发会把剩下的晾着。

安全底线 (防复读铁律一条不松): 账本命中的消息永不重发; **已展开的语音绝不再右键** (菜单第一项会变
"收起文字", 一点就把转写折叠掉 —— v5.5.5 老教训); 定向转写任何一步不成立就退回老路并在当轮把它
标 `stalled` (不当候选, 防原地打转)。`in_voice` (语音回复时机) 改为跟随**选中那条**, 不再沿用
"最下面那条是语音"的旧语义。+5 单测 (全量提取+语音标记/折行合并按读序/选靶五规则/与旧提取一致性/账本按会话闸); 全量测试 **434/434 绿**。

## 1.9b v5.9.11 上半场 (客户报"语音开关灰着点不动" → 语音声卡根治三拍板)

**① 开关灰着点不动 (客户实报, 版本核实=5.9.10)** — 根因不是开关坏: 客户机没装 VB-CABLE → `voiceCable=false` → `disabled`, **但 CSS 没有 :disabled 样式** → 绿色"开"只被浏览器淡灰化, 客户看成"关着且坏了"; 且检测只在启动跑一次, 装完驱动不重启软件永远灰着。修 (四处): 文案说清真实状态 ("已开启 · 但虚拟声卡未装, 开关暂时点不动") / `:disabled` 显式样式 (45% 透明+灰度+not-allowed) / 「重新检测」按钮 / 进设置页自动重读。

**② 老板追问"能不能自己写个虚拟声卡替代?" → 调研否决**: 冒充麦克风必须是内核驱动 (用户态无法向全系统暴露录音设备), 自写 = 内核驱动开发数月 + 微软 WHQL 签名 (EV 证书年费) + 每 Win 大版本维护 + 蓝屏责任全担; VB-Cable 的 .cat 正是"Microsoft Windows Hardware Compatibility Publisher"签名, 它 14 年攒的就是这个。老板随后拍板"**A+B: 把 VB-CABLE 整合进我们软件**"。
  - **合规**: 官方许可明文允许基础版随第三方安装包嵌入+静默安装, 条件 = 用户能认出这是 VB-Audio 捐赠软件且有捐赠渠道 → 设置页署名行 + `src-tauri/vbcable/PROVENANCE.md` 存证 (Pack45 整包 SHA `b950e39f…`, 4 个入包文件逐一 SHA 留档; 禁捆绑的 A+B/C+D 变体没碰)。
  - **官方 Setup.exe 没有静默参数** (Pack45 二进制串核实; 早前 strings 里那 10 个 "/S" 是二进制噪声) → 但其 import 表 = 标准 devcon-install 序列 → `vbcable_install.rs` 1:1 移植: 取类 GUID → 找空槽建 `ROOT\MEDIA\NNNN` (老板机现装设备取证同形态, hwid `VBAudioVACWDM`) → DIF_REGISTERDEVICE → `DI_ENUMSINGLEINF+DriverPath` 只认随包 inf → DIF_INSTALLDEVICE, 失败 DIF_REMOVE 回滚 → 全程零 GUI → 轮询端点 30s 没出来按官方 readme 口径提示"重启一次"。
  - **UAC 治理不破**: NSIS `RequestExecutionLevel user` 装不了驱动 → A 的形态 = 安装器只随包放文件 (build_installer.ps1 对 4 文件做 **SHA256 硬闸**, 改动=拒包) + 首启待办红条; 真正安装 = 用户点「一键安装」/待办「马上装」之后: 先直装 (管理员上下文/老板机 UAC=0 无感通过), 被 ACCESS_DENIED 才 runas 拉本程序 `--vbcable-install` 子进程装完即退 (同 --ime-enable 家族, 10 分钟限流)。
  - 前端三入口: 设置页「一键安装语音声卡」主按钮 (仅 `vbcable_pack_present` 显示 — **热更 zip 通道不带 vbcable 目录**, 老包自动退回"自己去装+重新检测") / 待办红条 (仅"语音已开启且无声卡"时挂, 从不碰语音的人不骚扰) / 「自己去装」官网兜底。

**③ 新坑 (接手 AI 必读)**:
- **PS5.1 无 BOM 的中文注释 .ps1 = param 行被 GBK 双字节解码吞进上一行注释** → 新脚本 (scripts/cargo-msvc.ps1 / vbcable-selftest.ps1) 已补 BOM; 另 PS5.1 `& cargo $arr` 丢参, 必须 `cmd /c "cargo …"`。
- 微客AI cargo 一律 MSVC 链 (GNU 的 ort-sys 直接挂), 复用 `scripts/cargo-msvc.ps1 check --release --lib --tests`。
- windows 0.58 `Error::code()` 返 HRESULT(i32) 不是 WIN32_ERROR → 比对一律 `.0 as u32`; **SetupSetQueueInstallFile 不在公开 SDK** (lib.exe /LIST 实证无此成员, 链接期才爆) — 移植 Win32 算法必须对着本机 SDK 头文件核符号, 别信记忆。
- 设备节点创建序列的验证配方: `scripts/vbcable-selftest.ps1` (管理员跑 #[ignore] 生命周期测试: 无二进制假 inf 造节点→拆回, **不碰老板机在用驱动**)。
  **⚠ 9/18 晚实况: 该生命周期测试尚未完整跑完过** —— 老板机 ensure_installed 会因驱动已在早返回(测不到建节点), 唯一替代验证路径被多会话并发编译连环打断 (17:11~20:00 间 cargo 三次被外部全量杀, 含本会话误杀一次, 台账已登记)。当前证据 = 429/429 + 编译期与 SDK 头文件逐符号核过 + 老板机现装设备取证同形态 (ROOT\MEDIA\0000 / hwid VBAudioVACWDM) + 失败路径有 DIF_REMOVE 回滚且不伤文字链路。**首次真机验证发生在装有 5.9.11 安装包但没声卡的客户机上** —— 打包后留意日志 `[vbcable]` 前缀, 失败只报给用户不会伤机身。
- 多会话并发铁律更新: 本机任何 cargo 异常/锁等待, **禁止 `taskkill /IM cargo.exe` 全量杀** (会杀别的会话), 只能精确杀自己启动的 PID; 见台账 9/18 变更日志。
- 测试 429/429 (9/18 16:55), +4 为本模块 (宽字符/错误码钉值/打包路径/治理契约), #[ignore] 生命周期测试另计。

## 1.8 v5.9.10 (老板 9/18 中午 · 三条实报 + 一次方案否决)

**① "点击开始运行, 按钮仍然显示开始运行" (老板实报)** — 界面「已停止」+ 按钮「开始运行」, 点下去只弹"启动失败: 智能监控已经在运行中", 怎么点都不动。
   - **真凶: 前端 `running` 是纯内存态, 从不向后端查询真实状态**。后端其实提供了 `trigger_status` 命令 (lib.rs:245), **前端一次都没调用过**。webview 一旦重挂载 (实测 9/18 10:48:35, `performance.timeOrigin` 与日志"未找到微信窗口"同一秒), Svelte 把 `running` 重置为初始 `false`, 而后端监控线程还在跑 → 点按钮被 `try_start` 拒"已在运行" → 前端走 catch 只报失败、**不修正 running** → 按钮永远卡住。
   - **⚠ 关键事实: AI 一直在工作, 只是界面显示错了** (实测 `trigger_stats polls` 6 秒内 13888→14012, 正是 50ms 轮询节奏)。老板以为没在回, 实际在回。
   - 修 (两处兜底): ① 挂载时对账 —— `$effect` 启动段查一次 `trigger_status`, 是 running 就同步界面; ② 点到"已在运行"时**自愈** —— 不当失败, 直接把界面同步成运行态。
   - 教训: **界面状态只要是内存副本, 就必须在挂载时向后端对账**; 凡是"只在某个成功分支里赋值"的状态, 遇到重载就永久错位。

**② "发信息微信弹出卡死" + 老板追问"是否会被微信检测到? 弊大于利, 可以完全取消" → 已取消**
   - 现场取证: 11:04:09 日志 `[taskbar] 门卫: 微信被关到托盘且无人操作 → 已自动还原窗口` —— **正是 v5.9.9 新加的托盘自动还原在动作**; 而当时前台 pid=16468 = **ZCode.exe** (老板正在打字), 却被判定成"无人操作"。
   - 闸门失准根因: `is_human_recent` 靠键鼠空闲时间判"人在不在", **看着屏幕不动 5 秒就算无人**。
   - 微信本身没卡死 (实测 `hung=False / ping 0ms`); 真正卡住的是发送: 日志里 11 条 `发送前微信窗口已不在前台, 中止回复 (防乱点)`, 每 ~20 秒空转一轮。
   - **老板拍板完全取消** (三条理由: ① 逆用户意图 —— 点 × 就是不想它在任务栏; ② 闸门测不准; ③ 收益小 (省一次点击) 而"非用户操作的窗口状态改变"是不必要的风控特征)。
   - 改法 (`taskbar_actuator.rs`): 删掉 `try_restore_wechat_from_tray` + `tray_should_auto_restore` + 单测 + 不再需要的 `ShowWindow/SW_RESTORE/IsWindow` 导入与 `watcher::human_recently_active`。改为**完全不碰微信窗口**的三层强提醒: ① 系统通知 (`notify_wechat_tray_needed`, 拿 `APP_HANDLE` 的方式同 `reply_pipeline::notify_boss_needed`) ② 界面红色待办条 (排最前) ③ 弹窗一次 (复用"窗口太小"那套样式)。去重位 `TRAY_NOTICE_SENT` 保证同一托盘态只提醒一次, 窗口恢复可见时复位。

**③ "AI 回复每一句都加一个表情" (老板实报) → 按老板拍板 A 落地 (两道闸)**
   - **真机数据 (400 条样本)**: 191 条回复带方括号表情 (**46%**), 且几乎全是 `[咖啡]`; 其中 **117 条是"客户没带表情、AI 自己加" (29%)** —— 已排除"回声记录"可能 (逐条比对, 与客户消息完全相同的 0 条)。
   - **根因 = RAG 历史示例是放大器**: 每轮把 3 条"相似问答"当教材喂 LLM, 老板微信里习惯用 [咖啡] → 教材里 50/60 条带表情 → **LLM 照着学**。所以 9/15 已经把提示词改成"默认不用/每 5~10 条最多 1 次"仍压不住 —— **教材比指令有说服力**。
   - **闸一 (治本) `ai::strip_emoji_for_example`**: 喂 LLM 的示例先剥表情标记。只剥教材, **不动 history 存储原文** (老板自己的习惯不该被改写)。实测: **教材带表情 50/60 → 0/60**。
   - **闸二 (老板拍板 A) `emoji_codes::emoji_allowed_for_chat`**: 按**对话**决定是否注入表情块, 每 10 段约 3 段开放; 不开放时**整个块一个字都不注入** (老板原话"压根不提表情这回事", 避免否定词反而勾起使用)。锚在会话而非单条消息 → 同一段对话行为一致, 不会让客户觉得换了个人。同一对话内恒定 → 不破坏 A30 前缀缓存不变量。
   - ⚠ **判据必须是白名单精确匹配, 不能猜长度**: 第一版按"方括号内 ≤8 字"猜, **被自己的单测抓住**把正文 `[规格书.pdf]` 也剥了; 改查白名单后又发现非表情方括号被吃掉右括号。两个自身 bug 都是单测抓出来的 (见 §测试)。

**测试**: **425/425 绿** (新增 4 个: `strip_emoji_with` 白名单精确性 / RAG 教材洗白 / 按对话概率闸确定性+比例有界 / 清单为空仍关闭)。
   - ⚠ **单测必须不依赖运行环境**: RAG 那测最初用真实 `load_whitelist()`, 干净仓库 (无落盘 emoji_whitelist.json) 上必挂 → 改为显式白名单 + 条件断言。

**发布链 (5.9.10)**: 安装包 SHA `2b15688d79973fd9a7403ae9d185dfcf8e2ee78438c7a7aa8fd35cb82a302eaf`; zip SHA `b8306d6cc0f828f19d7f2d79c053ef8e7b8e2ba0c4c594bdadffc912bd9d9591` (三重校验 ALL PASS); 公网 curl 回读 SHA 一致 + 页面 200; **生产位 5.9.10 已装机 (6s, sha ef601585…)**, 35 条 KB 存活, 已恢复「运行中 · 微信在线」, 固定入口两处已覆盖。
   - exe 字符串实证: `v5.9.10` init tag + 新托盘提醒文案 **FOUND**; 已删除的 `已自动还原窗口` **MISSING** (确认旧逻辑真的不在包里)。

## 1.7 v5.9.9 (老板 9/18 上午 · 四条实报 + 网站知识入库)

**① 暂停后再点「开始运行」提示"请先登录"(老板截图实报)** — 截图里账号徽章明明显示「已激活」, 消息记录却连着 4 条"启动失败：请先登录软件"(09:25~09:26)。
   - 根因 (07:42 自动重登 → 09:25 起连续被拒): `login_inner` 成功时只写 `state.token` + 落盘 config.json, **唯独没回写 `self.config` 内存副本**; 而 `is_logged_in()` / `auth_status()` 读的正是这个副本。JWT 07:42 过期 → `ensure_token` 走 `invalidate()` 清空内存副本 → 自动重登成功也只补了盘和 state → **内存副本永远是空的** → 登录闸永久拒绝, 只有重启进程才恢复。`register()` / `login()` 两条路径都有回写, 只有这条自动重登漏了 (族谱 = v5.8.16 同款镜像)。
   - 修: `login_inner` 补上与 register/login 同款的 `self.config` 回写 → 三层状态 (state / 内存副本 / 盘) 一致。
   - 现场处置: 重启进程让盘上有效 JWT 重新载入 → `auth_status` 立刻 `logged_in:true`, 点开始运行正常。

**② 客户发语音, AI 看不到内容 / 不正面回答 (老板实报 "语音的问题没有正面回答 也可能是知识库没有")** — 两条独立根因, runtime.log 08:26/08:27/08:29 三轮铁证:
   - **根因 A (转写被丢)**: 步骤5 直读窗口以声波图标 y 为锚, 常锚到我们自己的气泡或旧气泡 → 落空 → 占位文案 → AI 回"没听清"。而 OCR **其实已经读到了转写文本** ("你这个微客AI助手包月多少钱呢？"), 只是那份文本此前**只写进 voice_done 账本 (防折叠用), 从没设成步骤5 的 override**。修: 转写成功 = 本帧最高置信来源, 直接 `voice_transcription_override = Some(t)`。
   - **根因 B (孤立时间戳误判)**: `extract_peer_latest_line` 的启发式里, top1 与 top2 的 y 差 >25px 就当"孤立时间戳"降级; 转写行恰好在对方气泡上/下方 ~43px 处 → 被当时间戳丢掉。修: 该判据补 `&& is_timestamp_like(&blocks[top1].text)` (只有真长得像时间戳才降级)。
   - **配套 KB 质量修 (三层)**: 08:25 那轮 "那今天最低温度是多少呢？" 被 `KB 命中: mode=InPrompt score=0.90 Q='能便宜点吗'` 错误命中 —— 价格条目的关键词里有「最低」, "最低温度" 含「最低」。① `kb_matcher.rs` 加 `GENERIC_QUESTION_KEYWORDS` 疑问词黑名单 (多少/几个/什么/为什么/怎么/哪个/几点…) 在关键词匹配时跳过; ② `data/packs/base_common.json` 「最低」→「最低价」; ③ `kb_context_builder.rs` 提示词块头部重写, 明确"先判断相关: 只参考和客户当前问题对得上的条目; 对不上的条目一律无视" + "一般闲聊 (天气/时间/问候) 直接自然回答, 知识库没写也能答"。2 个新测锁死。

**③ 语音回复开头 2-3 秒静音 (老板实报, 并问"是否可以延迟 2 秒左右按下录音按钮")** — 诊断: 静音**发生在按下录音键之后**, 因为 `play_wav_to_device` 在那时才建 WASAPI/cpal 流 + 虚拟声卡上电 (冷启动 1~2 秒), 而按键已经开始录音了 → 录进去一段空。
   - **老板的直觉 (延迟按键) 方向相反会把音频开头切掉** —— 正确修法是**预热**: 新增 `PreparedPlayer::prepare(device)`, 在**点输入框之前**就把流建好并 `play()`, 等回调真跑起来 (最多 2s) 才返回; 按键后 `play_blocking(wav)` 只做"清队列 + 归零计数 + 推样本", **毫秒级出声**。`play_wav_to_device` 保留给试听/探针。

**④ 微信关到托盘 = 消息静默漏回 (9/18 早终检发现, 老板拍板方案①)** — 微信关到托盘后任务栏无图标, 点不到 → 消息被静默跳过。
   - 修 (`taskbar_actuator.rs`): 新增纯函数 `tray_should_auto_restore(window_visible, human_active) = !visible && !human_active` + `try_restore_wechat_from_tray(hwnd)` (hwnd 失效则回退 `find_wechat_main_window`; `ShowWindow(SW_RESTORE)` → 等 1200ms → 复查可见性)。`prepare_wechat_foreground` 的 None 分支先尝试托盘还原: 成功则**重扫一次再点**, 失败回原错误文案。**闸门语义 = 只在"窗口不可见且人不在电脑前"时才自动弹窗** (`watcher::human_recently_active()` 新公开单点入口), 人在电脑前时不抢焦点。1 个新单测 (4 断言)。

**⑤ 官网站内容 → 产品知识库 35 条 (老板令 "把微客AI助手的网页内容全部打包, 让助手学习")** — 从网站源码 13 个页面 (index/llms.txt/faq/features/refund/terms/privacy + 5 篇文章) 提取 67KB 文本 → 整理成 **35 条口语化 Q/A** (价格/试用/退款/安全/多平台/语音/返佣/激活码/隐私…)。
   - 注入方式: CDP `kb_manual_add` 逐条写入 → `kb_list` 核验 **35/35 落地**。
   - **匹配实测** (1:1 复刻 reply_pipeline 打分, 脚本 `D:\build_tmp\weikeai-kb-product\pipeline-match-test.cjs`): 真实产品问题 top1 全对 (多少钱 0.66 / 封号 0.80 / 语音 0.73 / 退款 1.00 精确), 对照组 (在吗 / 装货地址) **零污染**。
   - 底稿留档: `D:\build_tmp\weikeai-kb-product\微客AI产品知识库-35条.md` + `kb-entries.json`。
   - ⚠ **重装存活已实证**: NSIS 对 `data\kb_general.json` 有"先改名 .bak_upgrade → 装完再还原"的保护 (installer.nsi L267/L306), 本次 5.9.9 装机后实测 **35 条仍在** (文件 mtime 未变)。

**⑥ 出包链修的两个假报 bug (本机, 防重踩)**: `zip-575.ps1` 每次发布都报 `[2] EFS 位 FAIL` —— 实为 ① 脚本**无 BOM** 导致中文条目名比较失败; ② gpFlag 读在中央目录偏移 **+6** (那是"解压所需版本" 0x0014), 真值在 **+8**; ③ 本机 PS5 的 `[byte] -shl 8` 会算成 0, 必须用 `[BitConverter]::ToUInt16` 小端整读。三处全修后 **三重校验 ALL PASS** (独立 node 逐字节复核一致)。

**7. 发布链 (5.9.9 已上线)**: 测试 **421/421 绿**; vite 重建 + cargo 13m14s; NSIS 安装包 SHA `94bbeddb4d88ba430bc1cb4805417a3e958ca259a682a4760ff271fdf03b47d2`; 热更 zip SHA `dce2ec513f7020a4d4b1766ff1626d42ab9db19d4bf1bd1135fda9c4900da937` (EFS+条目名+内容 SHA 三重 PASS); 公网拉回逐字节 MATCH; version.json + 官网 5 处标记 + 页面 200 全核验; **生产位 5.9.9 已装机 (8s 完成, FileVersion=5.9.9, sha 6c0b6f47…)**; 已点开始运行恢复「运行中 · 微信在线」; 固定入口两处已覆盖。

**⚠ 仍需老板真机验收 (v5.9.9)**: (a) 客户发语音 → AI 能正面回答语音里的问题; (b) 语音回复**开头不再有空白**; (c) 微信关到托盘 + 人离开电脑 → 有新消息时自动弹出窗口并回复; (d) 暂停 → 开始运行 **不再误报"请先登录"**。


## 1.6 v5.9.5 (老板 9/17 夜 · 朋友/客户双报)

**① 升级永远停在"正在校验" (客户机事故, 根因已实锤)** — 隔离实验 (真记事本当靶子): 目标 exe 被运行中的进程锁住时, NSIS 静默装**卡死 45s+ 不退出**, 弹一个**隐藏的"重试/取消"框**死等人工点击, 安装段根本没跑完。老代码注释写着"当前进程必须退出", 但实现里**从没有哪一步真的退出过** (`.status()` 同步死等)。五层修复:
   1. `updater::silent_install` 改 `spawn` 不阻塞 + 置 `installing` 进度态 (界面不再撒谎);
   2. 加**硬闸**: 装机进程 1.5s 内退出 = onInit 拒绝/包损坏 → 中止升级且**本进程不退出** (防止软件凭空消失);
   3. `lib.rs` 装后延迟 1.5s **优雅退出**让出 exe 锁 (走既有 `app.exit(0)`, run-state 仍 clean=1);
   4. **NSIS 段首兜底闸**: `tasklist` 查到旧进程才 `Sleep 2500` + `taskkill` (正常路径 0 秒通过, 不误杀);
   5. 前端 15 分钟整体超时 → 停轮询 + 人话提示 + 手动下载兜底。
   - **实机验证**: 旧进程运行中装 5.9.5 → **12.6s 完成** (修复前 45s+ 不退出), 用户数据 (config/persona/voice profile) 全保住, 装完自动拉起新进程 ✓
   - ⚠ 出包后扫 exe 字符串**扫不到** `updater::` 的 info 日志串是正常的: `runtime_log::info` 在 release 下是 no-op (`if !cfg!(debug_assertions) { return; }`), 编译器把纯 info 用的字符串优化掉了 — **判代码入包要挑 warn/err 级或用于逻辑判断的串**, 或看外部可观测行为。

**② 长语音转文字读不到 (老板 9/17 晚问 "语音稍长就读不到")** — 根因: 转写等待是**固定 3s × 最多 2 次 = 6 秒常量**, 与语音长度无关; 而微信转写耗时随语音时长线性增长 (20s 语音 ≈ 8~15s) → 6 秒到点判"没拿到新文字" → **整轮中止 (后面排队的文字消息一起连坐)**。修法:
   - 等待预算**自适应**: `clamp(6000 + 时长×600, 6000, 24000)` → 5" 给 9s / 20" 给 18s / 60" 封顶 24s (短语音仍是 3s 返回, 不拖慢);
   - 新增 `parse_duration_secs()`: 从角标抠秒数 (含 OCR 误读壳 `刃3"`), 用于帧间比较;
   - 新增"**转写渲染中**"识别: 只出现比旧帧**更长的**时长角标 = 微信正在逐字出字 → 本拍不算命中, 继续等 (不再误判中止);
   - 2 个新单测锁死预算公式与角标解析。404 测 / 0 失败。

**发布链**: vite mtime 闸 + cargo 18m52s; zip SHA `d5071725041fbf44f91bff2684bde84b476d8a03606bf2d53a4fcdffef71b6cf` (EFS+逐字节回读验); 云端对账一致, 5.9.4 老包已删; 官网+固定入口两处+生产位 5.9.5 (19:49 实例) 全就位。

**③ 待老板拍板 (未开工)**: 天气查询功能 (复用高德免费 API, 与小贝同学同源)。已核实: 老板 key 是 Web 服务类型, `/v3/weather/weatherInfo` 等实测可用 (`D:\BossSecretary\src\tools\amap.py`, key 在 `D:\BossSecretary\config\.env`); 建议**放云端** (key 不外泄+可限流) 且**专业版/无限版专属** (与语音/快递同档)。~~**等老板答两问**: (a) 该 key 可否给微客AI 商用; (b) 客户没写城市时的默认策略~~ → **✅ 9/20 15:5x 老板已拍板**: (a) key 可以商用（是老板的 key）; (b) 默认城市为空——提醒用户填写即可。**功能可开工**（云端+专业版专属, 非上市阻塞项）。

## 1.5 v5.9.4 流式打字 (老板 9/17 晚拍板: "执行, 不怕慢, 要的就是模拟真人, 速度尽量极速减少停顿")

- **实现**: `tsf_client::plan_typing_rhythm(text, emoji白名单)` 纯函数把人回复切成"拍" (每拍 2~4 字, 基础间隔 55~80ms 旋转表, 逗号 +60/句号 +120/换行 +200ms; **[微笑] 类官方表情必须整拍** — 拆开微信不渲染表情)。`watcher::typing_stream_inject` 编排: **探针拍** (第一拍失败 = 框内零字符回退整段旧路径, 无残留) → 逐拍 TSF 提交 (ITfInsertAtSelection 光标处插入 = 天然拼接不重字) → Enter 走既有回车带护栏。
- **护栏**: ①每拍前 is_human_recent — 老板动真键鼠 → 剩余全文一次性补完 ("绝不丢单"优先于节奏; TSF 注入不更新 GetLastInputInfo, 自己不误触发判据); ②中途断 → 3×200ms 残段一次性补完; ③补不上 → clear_input_box 清残留 + 本轮不发 (绝不半截话/堆叠发给客户)。
- **开关**: `TYPING_STREAM_ENABLED: bool = true` (编译期 const, tsf_client.rs); 50 字回复实测节奏约 1~1.5s (极速档)。
- **发布**: 402 测/0 (7 新节奏单测); zip SHA `61f87ee6472cfb0dd4cb555d2bb5c5c10bbba6455efcd4244a0ad5e3306e8c89` (EFS+逐字节回读验); 云端对账一致 5.9.3 老包已删; 官网+固定入口两处+老板生产位 5.9.4 (18:30 实例运行) 全就位。zip 打包用 `D:\build_tmp\voice-8h\zip-single.cjs` (node 手写器, 见 §5 铁律)。
- **验收待老板**: 真机发一条消息 → 看微信窗口里回复**逐字蹦出**+"正在输入中"状态; 50 字回复打字 ≤~1.5s。

---

## 1. 项目一页纸

- **产品**: 微客AI助手 — Windows 桌面端微信 AI 自动回复软件（已上市销售的商品软件，客户可见的一切文案必须用对外话术）。
- **仓库**: `D:\minimax_backup\workspace\WechatAIBot-Rust`（git 分支 master）
- **GitHub**: `22109906/WechatAIBot`（private）
- **技术栈**: Tauri 2.11.5 + Rust（MSVC 链）+ **Svelte 5 + Vite 6 前端**（`src/App.svelte` 单文件大 UI + `src/main.js`；⚠️ 曾有 AI 误记为 React，2026-09-08 核验 `package.json` 实锤：svelte ^5 / @sveltejs/vite-plugin-svelte / vite ^6，**零 react 依赖**。写前端代码前先确认 package.json，别信本文件旧版描述）；云端 Node.js（auth/payment/ai）跑在 ECS。
- **官网**: https://dingdang.asia/microai/
- **ECS**: `root@59.110.222.241`（2核/3.4GB，跑 ai:6000 / auth:4460 / payment:4470 + nginx 静态站）。密钥 `C:\Users\Administrator\.ssh\dingdang_ecs.pem`。**只有 3.4GB 内存，新常驻进程前必查 OOM；未经老板批准不动生产（只读探活可以）。**

## 2. 当前状态快照（2026-09-18 中午, **v5.9.10 已上线**: 按钮状态对账/取消托盘自动弹出/表情两道闸）

> **9/18 中午轮已完成并上线 → 详见 §1.8**（按钮不同步真凶 + 托盘自动还原被老板否决并删除 + 表情泛滥两道闸）。
> 装机后核验: 生产位 5.9.10 (sha ef601585…) / 35 条 KB 存活 / 已恢复「运行中 · 微信在线」/ 公网 zip SHA 一致 / 固定入口已覆盖。
> **9/18 上午轮 (v5.9.9) → 详见 §1.7**（四条老板实报根因 + 官网知识入库 35 条 + 出包链两个假报 bug）。

### 9/18 早间轮 (上市前终检): 8 页走查 + 账号页实测 + 云端安全深审 — 全绿 (已随 5.9.9 上线)

- **已修并已上线 (5.9.9)**: 账号页「有效期至」直接渲染服务器裸 ISO 串
  (`2125-09-16T16:00:00.000Z`), 违反"界面禁英文"红线 → App.svelte 新增 `fmtExpiry`
  (≥2100 年显示"长期有效", 否则"X年X月X日") + `fmtDaysLeft` (>3650 天→"长期有效"),
  兑换成功提示同步中文化; 版本号三处已升 5.9.9 (Cargo.toml / tauri.conf.json / lib.rs init 标签)。
- **微信托盘静默隐患 (老板 9/18 上午拍板方案① → 已实现并上线)**: 微信主窗被点 × 关到托盘后
  (9/18 07:47 实测两条消息被跳过), 任务栏找不到图标 → `taskbar_actuator.rs` 全扫落空 → 该条消息
  直接跳过 (v5.38.8 拍板的"找不到图标就明说"设计, **非 v5.9.8 回归**)。客户把微信关到托盘 =
  机器人静默, 对上市产品是真隐患。**已按"自动弹窗 + is_human_recent 闸"落地**, 详见 §1.7 ④。
  07:47 被跳过的消息不会补回, 重测需重新发。
- **走查/实测/安全结论**: 8 页 CDP 走查 (主页/资料/规则/设置/联系人/名单/账号/套餐)
  零异常; 账号页 5 场景全绿 (空码置灰 / 假激活码走云端回"激活码不存在" / 空推荐码提示 /
  垃圾码被服务端"已有付费记录, 不能补绑推荐人"拒 / ¥0 提现置灰); 云端深审零漏洞:
  提现双 `FOR UPDATE` 防并发双提 + 锁内 throw 统一回滚, 绑码防自推 (`不能填自己的推荐码`)
  + `WHERE ReferrerId IS NULL` 原子条件更新, 支付回调强制验签 (HS256 固定算法),
  0 元 REDEEM 单不计佣, Commissions.OrderId 唯一幂等, redeem/bind/withdraw 未授权实测 401,
  /downloads/ 403 不列举; redeem 未加限流 = 评估后有意不加 (32^16 空间不可枚举, 资金操作全在锁内)。

老板 9/17 深夜~9/18 凌晨三连指令, 全部落地:

- **提示信息全面中文化 (老板: "提示信息竟然写老板9.10拍板之类的话…不能有英文, 不能有乱七八糟的话")**:
  全软件客户可见文案审计: watcher/管道/main_loop/auth/express/updater 全部改为纯中文;
  铁规则 = **凡兜底文案含 ASCII 字母一律替换为行为指引** (英文原文只进 runtime_log)。
  快递查询失败、素材未入库、发送失败、微信窗口无法激活、登录/更新失败等全部重写。
- **语音拟人化 (老板: "机械感太重…说话自由一些…适当加语气助词和停顿, 需要100%拟人化")**:
  ① 口语稿提示词 `reply_pipeline::inject_spoken_style_hint` (voice_hint 命中时拼 user 段, A30 缓存友好):
  短句/语气助词(呢哈呀啦哦, 不每句带)/标点停顿/禁书面语序号符号表情/数字口语化;
  ② `voice::tts_clean_text` 合成前清洗: 剥 `[表情]`/`*#` 等符号/换行转逗号/标点连排取最强;
  ③ watcher 按 `reply_mode==all_voice || 本条是语音` 决定 hint, `process_with_voice` 进管道。
- **手机录音原音保真 (老板: "确保是原音, 没有经过任何压缩")**:
  手机页 voice-rec 重写: MediaRecorder(webm/opus 有损+EC/NS 染色) → **AudioWorklet 直采 PCM**
  (getUserMedia 关 echoCancellation/noiseSuppression/autoGainControl) + ScriptProcessor 兜底,
  OfflineAudioContext 16k 重采样 → 16bit WAV → base64 上传; 客户端链路 (qr_poll 原始字节 →
  process_file 仅 PCM/WAV → 登记前 16k 重采样) 本就无损, 已核对。已部署 ECS。
- **分销分佣 + 激活码体系 (另一对话 weikeai-ref-20260918 交付, 本会话集成收口)**:
  云端 (另一对话已部署, 本会话核验+补全):
  - 推荐返佣: auth 4460 `/api/referral/summary|bind|withdraw`; 首单20%/续费10%/冻结7天/满¥50提现/
    加油包不计佣; payment 回调 `accrueReferralCommission` (OrderId 唯一幂等);
    佣金/提现/抵扣余额口径三处一致 (referral-common + auth referralBalances + admin)。
  - **激活码 (本会话新建)**: 表 `ActivationCodes` (migration-activation-20260918.sql, 全库 dump 先行);
    payment `POST /api/payment/redeem` (JWT; FOR UPDATE 锁码+占码 affectedRows 并发闸; 落 0 元订单
    → `activateLicense` 与付款同链 (顺延/升级/降级拒); 异常/被拒**退码+订单 FAILED**; 0 元单不计佣);
    referral-admin 新命令 `gen-codes <plan> <数量> [备注] / codes / code-void`
    (16位大写去0O1I, 展示 XXXX-XXXX-XXXX-XXXX)。
    云端测试: ref-activation-test 14/14 + ref-pack 3/3 + ref-sandbox 11/11 全绿, 临时数据已清。
  - 客户端 (本会话): `auth::referral_summary/bind/withdraw` (400 中文 message 透传) +
    `payment::redeem_code`; 账号页两卡片「推荐返佣」(余额/解冻/累计/提现/复制链接/补绑/明细) +
    「激活码兑换」(兑换成功回显新到期日+自动刷新套餐); 注册页/帮助页/协议页 7 天奖励旧文案
    全部改为返佣口径; `refreshAccount` 加 authPhoneInput 空值守卫。
  - ⚠ **已踩坑 (CDP 冒烟实测抓出)**: 账号页用了 `bindBusy` 却没声明 (状态块整理时漏掉) →
    Svelte 不报编译错, 运行时 `ReferenceError` 且**整个账号页导航失效**。修 = 补声明;
    以后凡改账号页必须过一遍 §5 的 CDP 冒烟检查 (装机后 remote-debugging-port 驱动点导航+读异常)。
  - 官网: 首页新增「推荐赚钱」三步板块 + 激活码提示行; register.html 早已是返佣版 (md5 同)。
- **上市前安全核查 (本会话)**: 新端点全部 JWT 闸 (公网探测 401 ✓); SQL 全参数化; 内部端口
  6000/4460/4470 外网不可达 (SG 拦截, curl 实测超时); nginx 只暴露设计内路由; SMS 限流在位。
- 发布链: 418 测/0 失败 (含 tts_clean 2 条新测); **v5.9.8 终版 zip SHA
  `252860225e3d1831d01d8d9284e47954b657a53fac25a7971719a6726ba92e39`** (首发的 211c7595… 包
  含 bindBusy 缺陷, 已被覆盖删除, 以终版为准); 官网/version.json/固定入口/装机位全部对齐终版。
- **真机实测 (9/18 03:42, 全绿)**: 装机后 CDP 冒烟 — 账号页正常导航, 推荐返佣卡片读云真实数据
  (推荐码 B8JP5Q, 余额/解冻/累计), 激活码兑换卡片在位, 全页无 stale 文案; 「开始运行」→
  运行中·微信在线; 「立即回复」全链 — 识别→AI 思考→TSF 输入→消息落 文件传输助手
  ("这啥意思 咱还是说正事吧 架子装哪", 按画像续聊); 运行日志 init 标签已改 v5.9.8。
- **待老板真机验收**: ①手机发消息到 文件传输助手 → AI 自动回 (软件已在运行位); ②语音回复
  听感 (口语稿+语气助词生效与否); ③手机录一段声音 → 复刻音色是否明显更原声; ④推荐码/提现/
  激活码三流程过目; ⑤v5.9.7 遗留五项 (停止立即生效/未登录零动作/UAC 可懂/连发两条都回/天气门控)。

### 历史快照 (v5.9.7, 2026-09-17 深夜)

老板 9/17 夜里连报 5 条 (其中 2 条 P0, 均为客户实报), 全部根治并发布 v5.9.7:

- **P0 "用户安装了, TSF 输入法有问题" (事件流: TSF 输入通道不可用 → 本轮不发送)**:
  根因 = 客户在安装完成页点"否"/取消 UAC → HKLM CTF 档案没写 → TSF 不可用, 而 9/12 红线
  "绝不降级剪贴板"让**整条回复一个字都发不出去** (客户只见"AI 在想")。
  修 = `ime_register::engine_enabled()` 分流: **未启用** → `input::paste_text_only` (写剪贴板 + Ctrl+V,
  回车仍交 watcher 步骤6 真人护栏, 与安装器授权说明"点否=改用系统粘贴方式"对齐); **已启用**时的瞬时
  故障仍守 9/12 红线 (重试后宁漏发不降级)。同批: 主页常驻横幅 + 一键启用 (7 天可"暂不") + 新
  `BotStage::InputEngineOff` 事件; "回车带重注入"路径同通道 (否则白丢一条)。
- **"开始运行-停止运行按钮好像没有作用: 按了停止运行但并没有停止回答"**:
  根因 = v5.4.4 的 **15s "微信后开自动补启守护线程"** —— 用户点停止后它发现微信还在就又把监控拉起来。
  同批: `core_trigger::try_stop` 旧版逐个 `join` 线程, 线程卡在 COM 时 `trigger_stop` 永久阻塞
  (前端 await 不返回 = 按钮像没作用) → 改非阻塞 (置位即返回, 回收转后台); 新增**停止闸** ——
  用户点停止后本轮已生成的回复直接丢弃 (`send_reply_to_wechat` 唯一出口 + 轮次循环入口),
  手动「立即回复」不受影响 (`main_loop::ManualRoundGuard`); 开始按钮点击时现查微信进程。
- **"AI 经常回复上一个问题, 而不是最新的一条信息"**:
  根因 = 步骤5 "画面最下面一条是我们自己发的 → 跳过本轮 (防复读)" 一刀切 —— 客户在生成/打字期间
  又发一条时画面是 Q1, Q2, 我们的回复A1 (A1 最下), Q2 从没被回过却被永久跳过。
  修 = 取最下面**对方**气泡: 命中"已回过账本"或无从判断 (账本空/短句/语音占位) 才跳过, 明确没回过
  → 不跳过。新增 `answered_inbound_state` 三态纯函数 + 单测。
- **UAC 窗口内容不可懂 (客户实拍: "Windows 命令处理程序" + 一屏 reg add)**:
  修 = 提权目标换成**本程序** `wechat-ai-bot.exe --ime-enable` (UAC 窗口标题=微客AI助手);
  `run()` 最早拦截该开关, 只写 8 条常量注册表数据后立即退出 (0=成功/2=失败, 不收参数/不读文件/不联网);
  父进程 `ShellExecuteEx(runas)` + 等 + 读退出码 (设置页能报**真实结果**), 安装完成页改为**读回校验**
  (≤10s) 并明确告知结果。常量表 `ctf_reg_writes()` 为唯一事实源, 单测继续锁"不许出现 DLL/脚本/安装目录"。
  ⚠ 取舍: 被提权的映像从系统签名 `cmd.exe` 变成我们自己的 exe (同用户可写) —— 缓解=只写常量/唯一入口
  是用户显式同意/10 分钟限流; 若老板更看重这一点, 回退只需改回 `runas cmd.exe` + 旧文案。
- **"未登录/未点开始运行不能有任何动作" (客户反馈安装时就开始点微信)**:
  修 = 删启动时的"自动启动智能监控" + 15s 补启守护线程 (v5.4.4 遗留, 与"必须手点开始运行"冲突) +
  后端登录闸 `auth::is_logged_in()` (与前端 `auth_status` 同一把尺子) 拒绝 `trigger_start[_pids]`。
- **另含 5.9.6 未交付两条**: 天气/时间提示词**关键词门控** (命中"天气/冷不冷/几点了"等才注入; 快递
  早已关键词+单号双条件) + 知识库条目**编辑/删除** (手写 + 学到)。
- **发布链**: 414 测/0 失败; vite mtime 闸 + stale-artifact 闸通过; staging exe FileVersion=5.9.7;
  真机实测 `--ime-enable` 非提权 exit=2 (不弹窗不崩, 1.2s) / 提权 exit=0; 装机后运行日志实锤
  `[init] v5.9.7: 不自动启动监控` 且 `try_start` 计数=0; zip SHA `0ebf1633e31f3f18813582cc5757fb5a7b05a2f1dd6e303a415fa9fa661582c8`
  (EFS + 逐字节回读验) 云端对账一致, 5.9.6 老包已删; 官网 + version.json + 固定入口两处已更新;
  生产位 `wechat-ai-bot.exe` FileVersion=**5.9.7** (mtime 09/17 23:48)。
- **待老板真机验收**: ①点「停止运行」后确实不再回任何消息; ②未登录/未点开始运行期间鼠标不动微信;
  ③客户新机安装时看清那个系统窗口并点"是" → 设置页显示"已启用 ✓"; ④连发两条消息 → 两条都被回;
  ⑤天气/时间只在聊到相关话题时才被 AI 提及。

### 历史快照 (v5.9.3, 2026-09-17 傍晚)

老板 9/17 下午实测 5.9.2 报三条问题 (全局语音不生效 / 微信窗口反复最大化最小化 / 客户投诉弹管理员权限), 全部根治并发布 v5.9.3:

- **UAC 弹窗根因 (客户投诉源头)**: 安装器 `RequestExecutionLevel user` (v5.6.0 拍板"无管理员也能装") **从不写机器级 TSF 输入法档案** (HKLM\...\CTF\TIP 没有用户区替代), 于是旧运行链在首次回复时 `selfheal → runas reg.exe` 突然弹 UAC 吓到客户, 点"否"后每 10 分钟再弹。老板 9/17 拍板治理 (话术重点=100% 模拟真人输入的必要条件; 不同意→剪贴板粘贴但有被微信检测风险):
  1. **运行链绝不自弹** — `selfheal_after_transport_error` 只做免提权 HKCU COM 指向修复, 缺 HKLM 档案记 WARN 走剪贴板兜底 (照常回复)。
  2. **安装完成页说明窗** (installer.nsi `ImeConsentOnFinish`) — 先讲透 (TSF=输入法通道逐字打字/Windows 规定确认一次/只写常量注册表数据不执行程序不读资料不联网) → 点"是"才 `ExecShell runas cmd.exe reg add ×8` (与 ime_register.rs `ctf_reg_add_ops()` 逐字同常量; /SD IDNO 默认不弹; silent 模式跳过)。⚠ NSIS Function 内**禁放标签** (Invalid command 编译错) → 用 `IDNO +2` 行偏移跳转, MessageBox 与 ExecShell 之间不得插任何行 (偏移按物理行数)。
  3. **设置页「拟人输入引擎」卡** — `ime_status` 命令显示状态 (✓已启用 / 未启用+启用按钮); 按钮弹同款说明窗 → `ime_enable` 命令才请求管理员 (取消=人话提示+粘贴兜底, 永不自动弹)。
- **任务栏反复最大化/最小化 (抖动根修)**: 任务栏按钮是 **toggle 语义** — 旧门卫"点击后 1.5s 验证不过 (前台被别程序抢/还原动画慢)" → 原地重试/全扫**再点**, 第 2 点落在微信已前台的时刻 = **最小化**, 下一轮再点 = 还原, 窗口来回弹跳 (15:31 日志铁证: 同轮 4 连点)。修法 = 新原语 `click_taskbar_guarded`: **每次点击前现查 GetForegroundWindow()==hwnd, 是则跳过不点** (4 个调用点全覆盖)。
- **全局语音不生效 (双根因)**: ①profile.json reply_mode 实际仍是 voice_for_voice (保存偶发失败无感知) → 前端 setVoiceReplyMode 加**读回核验** (invoke 后再 voice_profile_get 比对, 不符红字提示); ②**标记闸一刀切** — AI 回复带 `[微笑]` 官方表情或 `[SEND_FILE:...]` 素材行时整条降级文字 (9/17 实测 6 轮全拦)。修法 = 新纯函数 `strip_voice_markers[_with]`: 剥离白名单表情 `[微笑]` 类 + `[SEND_FILE:/SEND_IMAGE:/表情/图片消息/客户发/语音消息` 协议行, **未知方括号保留仍降级**; `voice_reply_gate` 返回 Ok(净文本), 合成语音用净文本; 5 个单测锁死。
- **发布链**: 396 测/0 失败; vite mtime 硬闸+stale-artifact 闸全过; zip 用 node 手写打包器 (⚠.NET Framework ZipFile 不打 UTF-8 EFS 位 = updater 死穴, bsdtar 在 Git Bash 中文参数 GBK 破坏出坏包; `D:\build_tmp\voice-8h\zip-single.cjs` 手写 zip: gpFlag 0x800 + deflateRaw + crc32, 解压回读 SHA 逐字节一致); 云端 SHA `38d66431cdb2927087d6d86d1e5a0c13ea902e219a5065f8edfbc0c0b451cd74` 对账一致, 5.9.2 老包已删; 官网+version.json+固定入口两处+老板生产位 5.9.3 (16:56 运行中) 全就位。
- **⚠ exe 字符串扫描法不可用于 tauri 命令名**: 对照实测 `bot_status/get_quota` 等确定可用的命令名同样 =0 (命令名非明文/链接期去重), **别再用"命令名扫不到=没注册"下结论**; 判新代码入包用**中文日志字符串** (.rodata 明文, 可靠)。
- **老板机状态**: HKLM CTF 档案已在 (True, 历史补过) → 本机运行链不再弹; 客户新机走安装完成页一次性授权。

### 历史快照 (v5.9.2, 2026-09-17 下午)

老板 9/17 下午真机实测 5.9.1 报四根因 + 一条新需求, 已全部修完发布 (v5.9.2):

- **bug① 8 个音色按钮 = 全是同一女声**: 根因 = 出包链从不跑 `npm run build`（`tauri.conf.json` 的 `beforeBuildCommand` 仅在 `tauri build/dev` 时触发; 老板的出包链是裸 `cargo build --release` → vite 从未执行 → `dist/assets/*.js` 是 5.9.0 的旧音色清单 Cherry/Ethan/Nofish/Jennifer）。`build-msvc.ps1` 加 **mtime 硬闸**（`dist/assets/*.js` 必须晚于 src/App.svelte + tauri.conf.json）+ `tools/build_installer.ps1` 加 **stale-artifact 闸**（exe LastWriteTime 必须 ≥ 所有 .rs/.svelte/.nsi/dist）→ 5.9.1 假交付根除。
- **bug② 收到语音不再转文字**: 根因 = `lib.rs` 启动钩子把 `RestoreIfLeftover` 排在 release_all_modifiers 之前, 但 `audio_endpoint::arm/restore` 在 panic=abort 下 Drop 不跑 → 残留 marker 文件导致 device id stale, ROI 校验失败 → "微信窗口太小 (784x735)" 假 30 次 → 整轮中止 → 任何消息都不回。**让位顺序**: 把 restore_if_leftover 钩子移到所有 watcher 就绪之后。
- **bug③ 微信窗口 < 800x600 时整轮中止无任何提示**: 老板拍板「800x600 不工作合理, 但要强提醒」。App.svelte 新增 `winTooSmallPopup/winTooSmallMsg/winTooSmallActive` 三态 (10 分钟弹窗节流) + 持久红色横幅 + 模态弹窗 (匹配 7+ 测过的最小窗口)。
- **bug④ 语音回复无声**: 真凶 = **系统默认录音设备** 仍是 USB 麦, 不是 CABLE Output → wechat-fleet 录到的 wav RMS=244 (静音), 而 CABLE In→Output RMS=6196 (有声)。5.9.1 缺失了 PoC 的"录音期间临时切换默认录音设备到 CABLE Output"步骤。新增 `src-tauri/src/audio_endpoint.rs` (≈280 行): 手工写 `IPolicyConfig` vtable (`CLSID {870AF99C-171D-4F9E-AF0D-E63DF40C2BC9}` / `IID {F8679F50-850A-41CF-9C72-430F290290C8}`), windows crate 无绑定 → raw `extern "system"` + `#[link_name="CoCreateInstance"]`, 三个 role (eConsole/eMultimedia/eCommunications) 全切; `CaptureScope::arm("CABLE Output")` 在 ralt(true) 前切换, ralt 后切回; marker `capture_restore.json` 写于切换前/清于切回后; 切换失败 → Err → 文本降级 (永不丢单)。验证: probe.exe RMS=21180 (5.9.1 的 244 vs 现在 21180)。
- **新需求 学习额度与消息额度整合**: 老板拍板「资料学习扣 5 条消息额度, 不再单独设学习额度」。`limits.rs` 删除 TRIAL/STD/PRO/UNL_LEARN_CHARS/IMAGES 常量, 移除 learn_month_key/learn_chars/learn_images 字段 (serde ignores old JSON), 新增 `LEARN_COST_MSGS: u32 = 5`; `gate_learn()` 用 `learn_shortfall()` + `take_learn_cost()` 直接写 month_used + week_used +5 + persist (低频手动操作, 给即时 UI 反馈, 避免 PENDING 双计); UI 「每学 1 份资料消耗 5 条消息额度」3 处出现。
- **音色 8 个 (老板 9/17 拍板)**: 6 女 (longlanghongmo 虹沫·温柔亲和 / longlanquancheng 兰泉·清爽 / longjunhuixia 君慧·干练 / longlangxiwei 朗夕·知性 / longtongxuxian 童绪·俏皮 / longshuocanmu 说灿木·播音) + 2 男 (longyanzhihui 言智慧·沉稳 / longlanyufu 蓝语夫·清朗), 全是 plus 系统音色 (无需复刻), 8 个全部 HTTP 200 实测过。
- **发布链**: 测试 391/0; staging FileVersion 5.9.2; zip SHA `d746d5a6255d2c14c5a59f26035f8788613c1d0b2593992ffc8bcfecbfe12d60` 与云端逐字节对账一致; version.json (对外话术: 「v5.9.2 更新: 语音音色扩充到 8 种（6 女 2 男）任选； 资料学习改为与消息额度统一计费（每学 1 份消耗 5 条），额度界面更简洁。」); 官网 index.html 已同步; 固定入口两处 (`D:\minimax_backup\workspace\WechatAIBot-Rust\微客AI助手安装包-最新.exe` + `D:\WechatAIBot-Rust\微客AI助手安装包-最新.exe`) 已覆盖 5.9.2 (sha fb7cf999080afcc114e0edf12426e6476f5496949eccb2fcef9585d3173a7c5f); 老板生产位 `wechat-ai-bot.exe` FileVersion=5.9.2 (mtime 09/17 14:03, size 36573184) 已就位。
- **⚠本机新坑 (防重踩)**: ① PowerShell 控制台默认 OEM/ANSI 解码中文, **写 .ps1 必须 UTF-8 BOM** (无 BOM 中文文件名会被 decode 破坏, WriteAllBytes 直接 "路径中具有非法字符"); ② NSIS 静默装机的 Start-Process -Wait 会卡住, 因为 uninstall.exe 子进程退出流程不返回 — 改用 **不 -Wait + 轮询 `C:\...\微客AI助手\wechat-ai-bot.exe` FileVersion** 来判定成功; ③ Tauri 把 webview2 资产打进 exe, **生产目录无 `dist/assets/*.js`**, 校验音色必须查 exe 内的 bundled asset (用 `strings` 或 unzip -p NSIS 内层 exe); ④ 启动钩子的 `restore_if_leftover` 必须在所有 watcher 子系统就绪之后, 否则 abort 模式下 Drop 不跑导致设备滞留。

### 历史快照甲（v5.9.1, 2026-09-17 上午语音修复+时机选择发布）

老板真机实测 5.9.0 报两 bug + 两条新需求, 已全部修完发布 (v5.9.1), 并完成老板两个账号无限版升级:

- **bug① 录制弹窗关不掉** (`完成`无反应): 根因 = `App.svelte` 用了 `voicePollTimer` 却**从未声明**, `closeVoiceDlg` 一读它就抛 ReferenceError, `voiceDlg=false` 永远执行不到。补一行 `let voicePollTimer = null;` 根治 (电脑录音路径同受益)。
- **bug② 预设音色试听无声**: 根因 = 云端把 Cherry 等预设音色发给了 qwen-audio-tts (cosyvoice 引擎) → DashScope `Engine error [411]`。**老板 9/17 拍板: 预设音色必须用最新 `qwen-audio-3.0-tts-plus` 模型**。改法 (server.js, 备份 .bak-ttsplus-20260917): TTS_MODEL_DEFAULT → plus; 预设白名单 → plus 系统音色 `longanlingxin(灵心·女)/longanlufeng(鲁风·男)`; 旧名 Cherry/Ethan/Nofish/Jennifer 服务端映射兼容 (5.9.0 客户端不炸); 9/17 前登记的 flash 复刻音色按前缀路由回 flash (音色跨模型不可用)。三路实测全通。
- **新需求① 语音回复时机可选** (老板 9/17): VoiceProfile 新增 `reply_mode`: `voice_for_voice`(默认, 对方发语音才语音回) / `all_voice`(全部语音回); watcher 步骤4.5 声波图标命中/步骤5 时长角标或占位 → 本轮 `in_voice=true`, 语音闸按时机判定; 设置页语音卡新增二选一按钮。
- **新需求② ×3 额度提前告知** (老板 9/17): 语音卡常驻提示「1 条扣 3 条额度」+ **开启语音时弹确认框** (先告知再开) + 官网语音板块写明计费口径。
- **⚠本机双坑 (已修, 别再踩)**: ① 发布夜自检残留注册表 `HKCU\Software\微客AI助手\InstallDir = C:\WechatAI-LocalTest` — **NSIS 静默装机会被它劫走到测试目录** (老板 9/17 晨的 5.9.0 实际跑在 LocalTest!)。已改回生产位 `AppData\Local\微客AI助手` 并重装 5.9.1, 语音素材 (my_voice.wav/profile.json) 已从 LocalTest 迁回。`C:\WechatAI-LocalTest` 目录本体还在 (未删, 等老板发话)。② version.json/日志类中文在 Git Bash 终端显示乱码是 **GBK 显示问题**, 用 od/python json.load 验字节才算数。
- **账号批** (老板 9/17 令, 微客AI weikeai_license 库, TCP 3306 + weikeai_license_user, 密码在 /opt/wechatbot-auth/.env): 159****6065(UserId=9) 与 186****2069(UserId=10) 均已 `unl_yearly` 至 **2125-09-17**; 旧行备份 /opt/backups/lic-id4/id5-before-unl-20260917.txt。135****0454 / 180****9958 全服务器查无此号 (未注册)。
- **发布链**: 测试 390/0; staging FileVersion 5.9.1 出包前验证; zip SHA `98363e6dd38e4040b9405f7ef007ee34aeee0cfc491f1210a7fe9d8e36e27bf4` 云端逐字节一致; version.json/官网 (语音板块+计费告知) 已传; 固定入口已覆盖 5.9.1。老板生产位已装 5.9.1 并在运行。

### 历史快照甲（v5.7.2 hotfix, 内容在下方, 标题误挂 v5.9.0 字样）

刚完成 **v5.7.2 hotfix 全链发布**，修复老板实机报的「双击打开微客AI 触发千问录音」bug：

- 根因: tao 0.35.3 `set_focus` 抢不到前台时注入 `VK_LMENU + KEYEVENTF_EXTENDEDKEY`（SendInput "小黑客"），千问全局热键=右Alt，把这条注入解码成右Alt → 弹录音。窗口 `visible:false` 启动 + show + set_focus 是触发路径。
- 修法: `lib.rs` 新增 `focus_window_no_keys()`（SetForegroundWindow → AttachThreadInput+BringWindowToTop 兜底，**全程零按键注入**），替换全部 5 处 `window.set_focus()`。
- 三个 commit（均已 push）:
  - `70efbde` — v5.7.2 根因修复本体
  - `2eb24bd` — 热更包内层文件名对齐 + changelog 换对外话术
  - `a5d0dea` — updater 加固：**下一版才生效**（立即更新前强制重拉 version.json，防面板陈旧缓存导致 SHA 误报）

发布链状态（全部已核对一致）:

| 项 | 值 |
|---|---|
| NSIS 安装包 | `src-tauri\target\release\bundle\nsis\微客AI助手_5.7.2_x64-setup.exe` |
| 客户分发 zip | `release-artifacts\WeikeAI-v5.7.2-setup.zip`，内层文件名必须是 `微客AI助手_setup.exe`（见 §5 铁律） |
| zip SHA256 | `99a9d511c23cb4717aee1da6fc7ee935ff5a8560c52ce0b91a15c6536e8a3a93` |
| 云端 version.json | 同上 SHA，changelog=「优化程序启动与版本升级体验，提升运行稳定性」 |
| 远程实测 | `sha256sum` 对账 99a9d511… ✓；zip 条目名 UTF-8 EFS 位 ✓ |
| 老板固定入口 | `D:\WechatAIBot-Rust\微客AI助手安装包-最新.exe` 已覆盖为 5.7.2 ✓ |
| 测试 | 174/174 全绿（必须走 `scripts/run-tests.ps1`，见 §6） |

### 历史快照乙（2026-09-17 晨, v5.9.0 语音全双工发布）

9/17 凌晨 8 小时无人值守交付 **v5.9.0「声音复刻 + 语音回复」** 全链 (总纲 docs/VOICE-8H-PLAN-20260917.md, 证据 docs/PROGRESS.md v5.9.0 节):

- **功能**: 设置页录声音(实时音量条) → 云端复刻专属音色 → AI 回复自动转成店主声音发微信语音; 客户语音走微信自带转文字 (既有 voice_scan/voice_convert)。专业/无限专属, 1语音=3文字, 30秒超长自动降级文字, 语音失败静默降级文字永不丢单。三路录入: 电脑录音窗 / 扫码手机录制(ECS HTTPS 中转) / WAV 文件上传。
- **云端新增** (wechatbot-ai, systemd 单元 wechatbot-ai.service, 端口 6000): /api/tts/enroll|synthesize|voices + /api/voice-relay/* (扫码中转, 一票一用 15min TTL)。备份: server.js.bak-voice-20260917 / .bak-voicerelay-20260917。已知边界: 云端 quota.consume 未加语音 weight (客户端本地×3, 快照刷新后额度显示上浮=保守向), 待老板拍板单独批。
- **发布链**: NSIS exe FileVersion 5.9.0 实测 (静默安装自检过); zip SHA 991e4446664a6fbe3621eb06549a269937e854192aa5f1f73897e0e8e468371a 与云端逐字节对账一致; 官网 23 页已同步; 固定入口已覆盖。测试 390/0。
- **待老板晨间验收**: ①~~听 A/B 对比音~~ **已拍板 (9/17 晨): AB_new 声音质量可以, 新处理链定案** ②手机真机扫码测手机录制 (电脑打开设置页→录制我的声音→扫码手机录制) ③旧客户端检查更新升 5.9.0, 开语音开关点「测试一条」(只发文件传输助手)。
- **夜班抓出的坑** (都根治并有验收物): NSIS 打的是 staging 旧 exe — 必须走 tools/build_installer.ps1; enroll 上传裸 PCM 漏 44 字节 WAV 头 → 云端 DecoderError; 噪声门每帧增益重置=200Hz 颤音; PowerShell .ps1 无 BOM 中文乱码 (又踩两次, 一律 BOM); git 里堆了 9/14 起的安装包 zip (一个 239MB) 导致推送被 GitHub 拒 — 已全部摘出 + .gitignore。

## 3. 阻塞在老板侧的事（接手 AI 无法代做，不要自行推进）

1. **v5.7.2 真机验收（当前最高优先级）**: 老板在旧版客户端点「检查更新」→ 确认文案变成对外话术 → 点「立即更新」→ 重启到 v5.7.2 → **重点验收：双击打开微客AI，千问不再弹录音**。
   - 若他再报「SHA256 不匹配」: 面板缓存陈旧，让他先点「检查更新」或重启 app（代码级根治在 a5d0dea，随下一版生效）。
   - 若报其它失败: 拿 `data/pending_update.json` + `%LOCALAPPDATA%\WechatAIBot-Rust\data\runtime.log` 里 `[updater]` 行原样让老板贴，**禁止让 LLM 编造错误原因**（见 §4 铁律）。
2. **目标模式遗留清单（老板的活 bug 线程优先，未给信号前不要重启）**: P0-1 会话校验防护、P0-2 一键回归脚本、P0-3 夜间挂机（结构性阻塞需老板二选一：app 内 mock 测试模式 vs 专用测试机）、P1-4 安装链双验证、P1-5 云端体检、P2-6 上市物料。详见 `docs/PROGRESS.md`（注意其末尾轮次停留在 5.6.1，之后被 5.7.x 链覆盖，以本文件为准）。
3. **智谱按量计费接入**: 等老板给按量 API key + 省钱/质量优先级，不要自行选型。

## 4. 老板铁律（违反过一次就会被骂，全部有原话背书）

- **对外文案禁写内部 bug**: changelog / 官网 / 弹窗 / 通知只写对外话术（如「优化启动与升级体验，提升运行稳定性」）；根因细节只进 memory 和 commit message。老板原话「你不能乱写，我要上市的软件了。内部bug不要写。」
- **不发真实客户消息；不花一分钱；不动生产 ECS（只探活）；不重构已拍板的形态/定价/人设；每步验收物进文件。**
- **安装包固定入口**: 每次发布后 `cp` 覆盖 `D:\WechatAIBot-Rust\微客AI助手安装包-最新.exe`，老板令「以后不要让我问安装包在哪」。
- **出包必查 mtime 链**: exe mtime 必须晚于对应 commit 时间，防 stale dist 包（历史踩过多次）。
- **零冷却 + 串行队列**: 回复链路 100% 每条必回，禁止任何时间冷却；单飞 worker + FIFO。
- **LLM 禁编造错误码/拒绝话术**: 工具返空或返错时，必须拿原始 JSON/原始日志给老板看，禁止脑补解释（历史踩坑：自编 401 话术被识破）。
- **别在两个极端跳**: 听到「重新考虑」先停 3 秒自问「我听懂真实信号了吗」再动手。
- **平台方法按蜂答原结构 1:1**，自创启发式会导致焦点乱跳（微客AI 与钉钉客服 DingDangCS 通用教训）。
- 需要老板本人的事（真机微信实测、B 端合规、文档决策点）→ 记「待老板」，不要自行决定。

## 5. 发布全流程（5.9.21 起一条命令，版本号单源 Cargo.toml）

> 本节 2026-09-22 全面重写。旧版"手动 makensis → Compress-Archive → 手改 version.json"流程**已作废**——照做会绕过现役五道闸（版本三处闸 / 绑定闸 / npm-build 闸 / zip 三重校验 / 装机 SHA 终验）。

**主入口 `scripts/release.ps1`**（参数化，取代每版克隆 install-59xx / deploy-v59xx / gen-version-json-59xx；老脚本仅作历史存档，勿再克隆）：

```powershell
# 出包（测试→构建→NSIS→zip 三重校验）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 -Tests -Build -Zip
# 本机装机验证（FileVersion 翻新 + SHA 逐字节终验 + 注册表劫持检查）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 -Install
# 发版到云端（zip scp+SHA 对账 → version.json → 联检；云端方向闸内置，误发/回滚需 -Rollback）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 -Deploy -Changelog "v5.9.2x 更新：...(对外中文，禁内部术语/英文/内部bug)"
```

步骤说明与既有硬闸：
1. **改版本号三处对齐**: `src-tauri/Cargo.toml`（单源，release.ps1 从这读）、`src-tauri/tauri.conf.json`、`src-tauri/tools/installer.nsi` `!define APP_VERSION`。漏改会被 build_installer 三处闸或 release.ps1 绑定闸（exe FileVersion ≠ Cargo.toml 即拒）拦下。
2. `-Build` 内部先 `build-msvc.ps1`（vite build + "dist 必须新于 **src/ 全树+index.html**" 陈旧闸）再 `build_installer.ps1`（"exe 必须新于全部 .rs/.svelte/dist" 闸 + staging 出厂语料剔除闸 + 脏凭证闸 + VB-CABLE SHA 供应链闸）。
3. `-Zip` 走仓库根 `make-zip.cjs` + `verify-zip.cjs`（内层名必须是 `微客AI助手_setup.exe`，UTF-8 EFS bit=0x800——**不要**用 Compress-Archive，中文文件名/EFS 两个历史坑）。
4. `-Install` 前置注册表 InstallDir 劫持检查；判据 = 目标位 FileVersion 翻新 + SHA256 逐字节匹配（构建产物 exe 为基准，**不是** setup 外壳）；装机后必查进程 FileVersion。**装机必须老板点头**（会中断在跑的旧版）。
5. `-Deploy` 前置云端方向闸：线上 version.json ≥ 目标版本时拒绝（防误发/误回滚），真回滚显式 `-Rollback`。发完自动联检云端 version.json 已指新版。发版铁律不变：发完 SSH 到 ECS 跑 `bash /opt/scripts/prune-releases.sh`（保留当前版与回滚垫）。
6. **回滚语义（方向闸时代）**: 云端回指旧版只保护"未升客户"，已升客户因客户端 isRemoteNewer 闸不会降级——真回滚 = 发更高版本的热修包。回滚垫（前 2 版 zip）常驻 ECS downloads。
7. `cp` 固定入口（§4）+ commit + push + 验收物进 `docs/PROGRESS.md`。

云端服务发版（brain.js / server.js 改动，客户零发版）：备份原文件 → `node --check` → **`systemctl stop wechatbot-ai` 等 6000 端口释放再 start**（裸 restart 会撞 EADDRINUSE 崩溃环，9/5-9/6 曾致两天间歇降级）→ `bash /opt/wechatbot-ai/brain/selftest.sh 9`。改 brain.js 提示词模板必须同步客户端 `ai.rs`（铁律：两边一致）。

## 6. 本机环境与已踩过的坑（省钱省时，别重踩）

- **node**: 在 `/d/nodejs`（Git Bash 里可能不在 PATH）；**nsis** 见 §5；MSVC 14.44.35207 在 `C:\msvc`，SDK `C:\kits`（10.0.22621.0），`build-msvc.ps1` 已配好。
- **cargo test 0xc0000139**（STATUS_ENTRYPOINT_NOT_FOUND）: 真根因 = 测试二进制缺 comctl32 v6 manifest（tao/tray-icon 导入 `TaskDialogIndirect`），**与 DirectML 无关**。`build.rs` 认 `WEIKEAI_TEST_MANIFEST=1` 注入 tests.manifest，所以永远走 `scripts/run-tests.ps1`。
- **windows crate 0.58 用嵌套模块路径**: `Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId}`（不是下划线扁平路径）；`AttachThreadInput` 在 System::Threading 不在 KeyboardAndMouse；`HWND` 内部是 `*mut c_void`，Tauri 的 `hwnd()` 要 `hwnd.0 as *mut std::ffi::c_void`。
- **PowerShell 5 三个坑**: ① Git Bash 的 `/tmp` ≠ PS 的 `C:\tmp`；② `[IO.Compression.ZipFile]` 要先 `Add-Type -AssemblyName System.IO.Compression.FileSystem`；③ PS5 把无 BOM 的 UTF-8 `.ps1` 按 ANSI 读 → 脚本里的中文字面量全部乱码，**写含中文的 ps1 必须先加 UTF-8 BOM**。
- **PS 控制台 GBK 显示**: `cat` 出来中文乱码不代表文件坏了，用 `node -e JSON.parse` 验真身。
- **grep minified HTML 数标签用 `grep -o | wc -l`**，`grep -c` 按行计会假阴性；`curl` 打 prod 可能 403（CF），改用 vercel 预览域 + `-L`。
- **release-artifacts/ 是 gitignored**（version.json 是云端+本地产物，不上仓库，by design）。

## 7. 关键源码地图

| 文件 | 作用 / 关键点 |
|---|---|
| `src-tauri/src/lib.rs` | 主进程。`focus_window_no_keys()`（~L1508，v5.7.2 新）；setup 钩子启动 show；单实例回调 ×2；托盘菜单 show / 托盘左键 —— 这 5 处历史上都是 `set_focus()`，现全部走零按键；更新只走 `updater_download_and_install_guarded`（内含方向终验；无闸旧版已撤出注册表，终审 9/22） |
| `src-tauri/src/updater.rs` | 热更新。`DEFAULT_VERSION_URL` 指向 ECS version.json；启动自检缓存 → `data/pending_update.json`；`silent_install` L175 硬编码内层文件名 `微客AI助手_setup.exe` |
| `src-tauri/src/taskbar_actuator.rs` | 任务栏微信图标点击 + 位置漂移校验（v5.6.0 已上线） |
| `src-tauri/src/runtime_log.rs` | 运行日志（老板取证就贴这个） |
| `tauri.conf.json` | `visible:false` 隐藏启动（A22 拍板的形态，勿改） |
| `cloud/`（auth/payment/ai） | ECS 上跑的 Node 服务；quota 有周窗口 + 月池预扣逻辑（见 memory 5.6.0 系列条目） |

## 8. 持久记忆系统（比本文件更细的历史在这里）

机器级 memory 目录: `C:\Users\Administrator\.zcode\cli\memories\projects\default-dcb083377bfa19cd\memory\`，索引 `MEMORY.md` 每次会话自动加载。与本交接最相关的条目：
- `weikeai-v572-focus-alt-qianwen.md` — 千问录音案完整根因链 + 打包约定 + 构建坑
- `feedback-changelog-external-voice.md` — 对外话术铁律（老板原话）
- `weikeai-cargo-test-manifest-rootcause.md` / `weikeai-website-deploy-procedure.md` / `weikeai-installer-paths.md` / `weikeai-ecs-infra.md`
- v5.6.0 / v5.7.0 / v5.7.1 各系列条目（定价、人设 5+5、周月额度池、热更链、TSF 输入法通道…）

**约定: 新的经验教训、老板反馈、根因结论 → 落 memory 文件并更新 MEMORY.md 索引；仓库里已能查到的代码结构不用记。**

## 9. 立即行动指引（接手 AI 到岗后的第一件事）

等老板回报 v5.7.2 验收结果（§3-1）。通过了 → 把验收证据追加 `docs/PROGRESS.md`、memory 记「老板实测通过」、a5d0dea 加固在下一版顺带生效（**不要为它单独发包**，v5.7.2 在途，云端工件已对账一致，无证据禁止重发）。失败 → 按 §3-1 取证流程来，拿原始日志，不猜。
