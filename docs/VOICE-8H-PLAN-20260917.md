# v5.9.0 语音全双工 · 8小时端到端交付计划 (2026-09-17 凌晨开工)

> 老板 9/17 临睡令: 「制定一个8小时持续优化微客AI助手的目标, 我需要你端到端交付所有功能。」
> 本文件是整个无人值守期的**总纲**: 目标 / 里程碑 / 验收物 / 纪律。任何接手会话先读本文件。

## 00 总目标 (一句话)

**v5.9.0 「声音复刻 + 语音回复」全功能端到端交付**: 客户在设置页录一段自己的声音 → 云端复刻成专属音色 →
AI 回复自动转成店主声音的微信语音消息发出; 客户发来的语音自动转文字进 AI; PRO/无限版专属、1语音=3文字扣额;
全链测试全绿、打包、发布上线、官网/文档同步。

## 01 背景与已 completed 部分 (9/16 夜已落地, 勿重做)

- ✅ 录音采集模块 `src-tauri/src/voice.rs` (cpal/WASAPI, 实时电平, 设备枚举, 线程隔离) — 13/13 单测绿
- ✅ 素材处理链: 裁静音→高通80Hz→噪声门→响度标准化(-20dBFS)→限幅 (纯 Rust, 零 ffmpeg)
- ✅ 设置页「声音复刻」卡片 + 三路录制弹窗 (主路径电脑录音窗 / 备选扫码占位 / 兜底文件上传)
- ✅ Tauri 命令: voice_list_mics / voice_record_start / voice_record_status / voice_record_stop /
  voice_record_cancel / voice_import_file / voice_material_info
- ✅ 实机验证: cpal 真机采集 OK; 兜底路径跑老板真素材 -31.2→-20.8dBFS (目标-20) ✓
- ✅ A/B 素材已合成: `D:\build_tmp\AB_new.wav`(新处理链) vs `AB_old.wav`(旧手法), 待老板耳朵判
- ⚠️ 9/16 深夜发现并修复两个真 bug: 底噪估计无上限导致噪声门压话音; 噪声门每帧增益重置(200Hz颤音)

## 02 里程碑 (每段独立可验收, 验收物落盘)

### M1 收尾与全量回归 (0:00-1:00)
- [ ] 全量 `cargo test --release --lib` 全绿 (376+13 条, 9/16 夜被中断的那次)
- [ ] `npm run build` 前端零错误 (已过一次, 任何后续前端改动后重跑)
- 验收物: `_vfull.log` 的 `test result: ok` 行

### M2 云端复刻 + 音色管理 + 语音发送链 (1:00-4:30) — 本期核心
- [ ] ECS: wechatbot-ai 加 `/api/tts/enroll` + `/api/tts/synthesize` (key 只在云端, 客户端零 key)
      + `/api/tts/voices` (列可用音色)。走既有 /ai-proxy nginx 子路径, 不新增端口不新增常驻进程
- [ ] 客户端: voice_enroll (传 my_voice.wav → voice_id 存 data/voice/profile.json)
- [ ] 客户端: voice_say (文字→TTS wav 落盘 data/voice/tts_last.wav)
- [ ] 发送链 (照 9/16 PoC wx-voice-send.ps1 的已验证时序移植 Rust):
      找微信窗→点输入框→右Alt按下→TTS定向播进CABLE Input→右Alt松开→补KEYUP防粘键
      纪律: 绝不切系统默认设备; 只在微信前台时动作
- [ ] 30 秒预估纯函数 + 超长降级文字 (plan 文档 §04)
- [ ] PRO/无限闸: plan_allows_voice (克隆 express 模式) + 额度 note_llm_reply_weighted(3)
- [ ] 接入主循环: 语音模式开启时, AI 文字回复走 TTS→语音发送; 失败自动降级文字 (永不丢单)
- 验收物: 用老板已有素材 (boss_new.wav→处理→enroll→TTS→经虚拟声卡→文件传输助手实发一条语音)
  全链日志 + 发送成功截图/日志行

### M3 扫码手机录制 (4:30-6:00)
- [ ] ECS: /microai/voice-rec/ 静态 HTTPS 页 (MediaRecorder, 服务器已有证书) + 中转接口
- [ ] 客户端: voice_qr_session (建会话) + QR 码渲染 + 轮询取回录音 → 走同一条处理链
- 验收物: 手机扫码→录音→PC 自动收到的全链截图/日志 (若手机不在手边, 以 curl 模拟手机端上传走通为准)

### M4 集成与发布 (6:00-7:30)
- [ ] 全量测试全绿 + 前端构建
- [ ] 版本号 5.9.0 全链对齐 (Cargo/tauri.conf/官网/安装包)
- [ ] NSIS 打包 → zip → SHA256 → 上 ECS → 远端 sha 对账 → version.json → 官网页面
- [ ] `D:\WechatAIBot-Rust\微客AI助手安装包-最新.exe` 覆盖 (老板铁律)
- 验收物: zip SHA256 双端一致 + version.json 200 + 官网下载链接可下

### M5 文档与交接 (7:30-8:00)
- [ ] HANDOFF.md 更新 v5.9.0 状态
- [ ] changelog 对外话术 (禁写内部 bug 细节 — 老板铁律)
- [ ] memory 更新 + 本文件勾结 + 待老板验收清单

## 03 纪律 (全程有效, 违反即返工)

1. **绝不切系统默认音频设备** (9/16 老板电脑静音事故; 定向播放进 CABLE Input, 用完即弃)
2. **不拿真实客户消息测试**, 只用文件传输助手; 不花一分钱之外的额度; TTS 有 3 RPS 限速
3. **让打包才打包** → 本次老板已令"端到端交付", 打包/发布链视为已授权, 但每步留 hash 验收物
4. ECS 只加语音路由, 不动其它服务; 内存 3.4GB, 不新增常驻进程
5. LLM 禁编造错误码/原因, 失败贴原始返回
6. 客户可见文案只写对外话术
7. 真人耳听的最终验收 (AB_new vs AB_old 哪个更像) 留给老板, 不自行拍板音质
8. 多会话协调: 心跳锁 `D:\build_tmp\voice-8h\heartbeat.txt` (10 分钟内新鲜=有会话在干, 其它会话只读不动手)

## 04 风险与预案

- 微信前台判定/输入框定位失败 → 降级文字回复, 记 runtime.log, 不丢单不重试风暴
- TTS 限速 3 RPS → 发送队列天然串行 (main_loop 单飞 worker), 语音任务间距 ≥400ms
- ECS 内存紧张 → 语音接口是请求式转发, 零常驻, 音频不落 ECS 磁盘 (base64 直转)
- 客户机没有 VB-Cable → 语音开关置灰 + 引导卡 (voice.rs pick 时检测 CABLE 设备缺失)

## 05 状态日志 (倒序追加)
- 09-17 晨 **老板拍板①**: 听过 AB_new.wav —— "声音质量可以了"。新素材处理链方向定案, process_material 参数冻结为当前实现。晨间清单剩 ②真机扫码 ③升级实测 ④云端 quota weight。

- 09-17 04:5x **看护会话收尾巡检 (主会话已收工, 心跳过期接管)**: 全栈复核通过 — wechatbot-ai active/health ok/配额 ok, 内存 1.65G 可用无回归; version.json 200; 线上 zip 可下载 (206 range); 固定入口在位。**结论: v5.9.0 已完整交付发布, M1-M5 全部完成, 无未竟事项。** 后续任何看护触发一律按"已交付, 只汇报即结束"处理, 不要开工、不要重部署、不要动任何文件。剩余四项全部阻塞在老板本人: ①听 AB 对比音 (D:\build_tmp\AB_new.wav vs AB_old.wav) ②真机扫码测手机录制 ③升级 5.9.0 实测语音回复 ④拍板云端 quota weight。

- 09-17 04:1x **交付完成**。M4 正规打包走 tools/build_installer.ps1 (抓出 staging 旧 exe 大坑, 两次假 5.9.0 包拦在部署前); 静默安装自检 FileVersion 5.9.0; zip SHA 991e4446… 云端对账一致; 官网 23 页同步; 固定入口覆盖; git 推送完成 (顺带清掉 9/14 起堆积的安装包 zip, 根治 GitHub 100MB 限拒收)。M5: HANDOFF 快照 + PROGRESS 验收物 + memory 就绪。**剩余待老板: 听 AB 对比音 / 真机扫码 / 升级实测 / 拍板云端 quota weight。**

- 09-17 03:2x M4 发布链启动: 版本号三处对齐 5.9.0 + commit 937177e (先 commit 后 build 保 mtime 链) + 官方 run-tests + MSVC 构建 + NSIS + make-zip。物料就绪: scripts/site-590-replace.cjs (版本+日期+SHA 三遍守恒替换), scripts/gen-version-json-590.cjs (对外话术 changelog), scripts/deploy-v590.ps1 (zip 原子上传→远端 sha 对账→才推页面→固定入口覆盖)。
- 09-17 03:1x M3 完成: 中转三路由上线 (create 401 鉴权闸 ✓ / upload / status 一票一用), 手机页 voice-rec 已部署 HTTPS 200, curl 全链 create→upload→status 字节级一致 (BYTE_EXACT)。真机扫码待老板晨验。客户端: qrcode 纯 Rust 出 PNG + voice_qr_create/voice_qr_poll 命令 + 弹窗扫码 UI (2.5s 轮询自动取回→处理链→result 页)。
- 09-17 02:4x M2 完成: send_bubble_strict 语音优先闸 (voice_reply_gate: PRO闸/开关/音色/虚拟声卡/无标记/≤30s), 失败静默降级文字永不丢单; 1语音=3文字 (主链记1+语音成功补2, stats/limits 加权); 设置页语音卡片全量 UI (开关/预设+我的声音/试听/测试一条[OCR只发文件传输助手]); **全量回归 390/0**。
- 09-17 02:3x **端到端实发成功**: OCR 认会话=文件传输助手 → 走生产代理 enroll (voice_id wk9-da18ab92..) → synthesize 4.2s → CABLE 定向播放+右Alt → 微信 6″ 语音气泡落 chat (截图 D:\build_tmp\voice-8h\e2e_sent_wechat.png)。途中抓出**漏 WAV 头真 bug** (enroll 上传裸 PCM, 差 44 字节, 云端 DecoderError) — wav16_bytes 统一头产出根治。
- 09-17 01:2x ECS 语音代理三路由上线并 E2E (voices/enroll/synthesize 200, 客户端零 key); 修素材质量闸 (登记前拦过短/无声素材)。
- 09-17 00:5x M1 完成: 全量回归 387/0 (voice 13 测); cpal 底座实机采集验证。
- 09-17 00:4x 计划立, 心跳锁 voice-8h/heartbeat.txt + 50min 看护 cron (automation-3f264d19)。
