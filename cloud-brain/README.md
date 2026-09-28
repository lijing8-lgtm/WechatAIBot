# cloud-brain — 决策大脑上云 (v5.9.19)

老板 2026-09-20 拍板「1,2,3 都上云」。三步并一版落地：

| 步骤 | 内容 | 落点 |
|---|---|---|
| ① 参数上云 | 拟人节拍/表情开放比/寒暄词表/决策开关 | `GET /api/brain/config` |
| ② 语料上云 | 行业包 + base_common + 内置人设预设 | `GET /api/brain/corpus` |
| ③ 决策上云 | 提示词模板 + LLM 调用 + 素材决策 | `POST /api/brain/decide` |

服务端: `wechatbot-ai` (Node/Express, systemd, `/opt/wechatbot-ai/`)。
- `src/brain.js` — 三接口实现 (deps 注入复用 auth/rateLimit/license 402/quota/上游 key 池)
- `brain/config.json` — 参数 (改完即生效, mtime 热加载)
- `brain/corpus.json` — 语料 (版本比对: 客户端 `?v=N`, 未变只回 `{unchanged:true}`)
- `brain/selftest.sh <uid>` — 自检 (401/200/unchanged/LLM 回路)
- 部署: `cp server.js server.js.bak-<日期>` → 改 → `node --check` → `systemctl restart wechatbot-ai`
- ⚠ brain.js 已收仓 (9/29): 真源 = `server/wechatbot-ai/src/brain.js`, cloud-brain/brain.js 只是生成物副本 — 改 brain 必须改仓库 src 版并随 server.js 一起 scp, 否则按仓库重建 AI 服务会 MODULE_NOT_FOUND (二轮审计 R2-P2-C3)
- 语料重打包: 仓库 `node cloud-brain/build-brain.cjs` → scp `config.json corpus.json` → `/opt/wechatbot-ai/brain/` (改版本号 bump `corpus.meta.json`)

客户端: `src-tauri/src/cloud_brain.rs`
- DPAPI 加密缓存 `data/brain_cache/*.dpapi` (换机/换 Windows 账号自动失效)
- 后台线程: 登录后拉取, 失败 10 分钟重试, 成功每 60 分钟刷新
- `decide_enabled()` = 配置开关 + license 已激活
- 决策失败 → fallthrough 本地组装链 (100% 必回铁律不受影响)

## decide 契约 (关键切分)

客户端**只报它看到什么**: 原始消息 + 本地数据渲染块 (`user_prompt_core` = 消息+KB块+近况+RAG+时间+天气;
`user_extra_tail` = 模糊hint/语音hint/快递块) + 素材清单 + CONTEXT 历史 + 气泡图。
服务端**持有全部模板**: 人设解析(出厂)/身份块/画像台账模板/记事规则/说话分寸/风格规则/称谓硬约束/
打字微风格(FNV-1a 64, 与客户端旧实现逐位一致)/语言跟随/素材发送规则, 组装后调 LLM,
素材标记提取+清单校验(幻觉剥除), 校验通过的标记**拼回文本尾部单独一行** → 客户端 watcher
按既有链路 extract_media_refs → `is_sendable_ref` 末闸发送 (最终权威在客户端不变)。

计费与 /api/ai/chat 同口径: license 402 硬停(不扣量) → quota.consume(1条) → 上游失败 quota.refund。

## 打包闸 (tools/build_installer.ps1)

staging 强制剔除 `data/packs/` + `persona.json` 剥离 `is_builtin` 预设, 残留即拒打包。
仓库 `data/packs` + `data/persona.json` 是语料**打包源**(build-brain.cjs 读它), 保留在仓库。

## 模板同步红线

`brain.js` 内的提示词模板移植自客户端 `ai.rs` (2026-09-20 版, 逐字节对齐)。
改任何一边必须同步另一边, 否则云端决策与本地降级行为漂移。
