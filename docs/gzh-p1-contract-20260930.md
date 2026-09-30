# gzh 模块 P1 · 接口契约（施工蓝图，2026-09-30）

> 从属于 docs/gzh-module-design-20260930.md（复核版 01670be）。本文件=四路并行施工（auth/ai/桥/控制台页）的唯一接口真值，改这里必须同步改所有消费方。密钥一律不进本文件/仓库。

## 0. 端口与链路
- auth 127.0.0.1:4460（公网经 nginx `^~ /wechatbot/auth/` 剥前缀转发）
- ai 127.0.0.1:6000；桥 127.0.0.1:6010（nginx `^~ /wechatbot/gzh/`）
- INTERNAL_TOKEN：三服务（auth/ai/桥）同一值（auth 现状没有此 env，**部署时从 ai 现行值同步添加**；ECS 读取只 grep 单行，禁 source .env）。
- nginx 加固（本次一并）：`^~ /wechatbot/` 各代理 location 内嵌套 `location ~ /internal/ { return 403; }`（^~ 优先于同级正则，必须嵌套写；改前 tar 备份）。

## 1. 表结构（auth MySQL 库 weikeai_license，PascalCase 对齐 Users/Licenses 风）
迁移文件：`server/wechatbot-auth/migrations/2026-09-30-gzh.sql`（幂等 CREATE TABLE IF NOT EXISTS）

```
GzhTenants
  Id INT AUTO_INCREMENT PK
  UserId INT NOT NULL                -- 归属会员；0=自营号(免闸免账)
  OriginalId VARCHAR(64) UNIQUE      -- gh_xxx，POST 路由键(ToUserName)
  Code VARCHAR(24) UNIQUE            -- GET 验签路径提示 /callback/<code>（验签 GET 无租户信息，靠 path）
  Name VARCHAR(64)
  AppId VARCHAR(64) DEFAULT ''       -- 可选(备用 image/异步链)，P1 快照不外发
  AppSecretCipher TEXT NULL          -- aes-256-gcm(key=env GZH_SECRET_KEY 32B base64)，iv+tag+cipher base64:分隔
  MsgToken VARCHAR(64)               -- 开发者平台消息 Token（验签用，快照内发给桥，这是桥的工作前提）
  Status TINYINT DEFAULT 1           -- 1=active 0=停用
  ConfigJson TEXT                    -- 见 §2 config 形状
  KbVersion INT DEFAULT 1            -- 发布计数（快照版本一致性用）
  CreateTime DATETIME, UpdateTime DATETIME

GzhKb
  Id INT AUTO_INCREMENT PK
  TenantId INT NOT NULL, KEY(TenantId)
  Q VARCHAR(500) NOT NULL
  A TEXT NOT NULL                    -- 应用层限 ≤2000 字
  Keywords VARCHAR(500) DEFAULT ''   -- 逗号/空格分隔 → 桥解析为数组
  Priority INT DEFAULT 0             -- 预留同分排序
  CreateTime, UpdateTime
  UNIQUE KEY (TenantId, Q(128))      -- 防同租户重复灌；跨租户可同名
```
闸：每用户 ≤5 租户（自营除外）；每租户 ≤2000 条；单条 Q≤500/A≤2000/Keywords≤500。

## 2. 租户 config 形状（ConfigJson，控制台可编辑，快照透传）
```
{
  "system_prompt": "租户人设+业务卡+价目卡（自营=现 server.js SYSTEM_PROMPT 原文迁入）",
  "subscribe_text": "关注欢迎语",
  "human_keys": ["人工","转人工","客服微信","加微信","找客服","真人"],
  "kefu_picurl": "图文卡片封面(mmbiz/自有CDN)", "kefu_url": "卡片点击链",
  "fallbacks": [ {"keys":[...],"reply":"..."} ],
  "default_fallback": "兜底话术",
  "industry": "ecommerce" | "" ,          -- §6 行业包代号；""=只 base_common
  "image_note": "图片消息回执文案"
}
```
缺省规则：桥侧字段缺省用自营现行默认（HUMAN_KEYS/FALLBACKS/DEFAULT_FALLBACK/image 回执）——自营迁移行 ConfigJson 给全量。

## 3. auth 公开 API（挂 authMiddleware JWT；经 nginx `/wechatbot/auth/api/gzh/*`）
| 端点 | 入参 | 出参/语义 |
|---|---|---|
| GET `/api/gzh/tenants` | — | `{success,data:[{id,code,name,original_id,status,industry,kefu_picurl,config,kb_count,kb_version,secret_set}]}` secret_set=bool，**永不回明文/密文** |
| POST `/api/gzh/tenant/save` | `{id?,name,original_id,msg_token,appid?,appsecret?,config}` | upsert；appsecret 空=保留原值；新建自动生成 Code（8位csprng）；返回 `{id,code,callback_url:"https://dingdang.asia/wechatbot/gzh/callback/<code>"}` |
| POST `/api/gzh/tenant/delete` | `{id}` | Status=0 + 级联删 GzhKb（发布闸：删除即触发快照失效） |
| GET `/api/gzh/kb?tenant_id&kw&offset&limit=50` | — | `{data:{rows:[{id,q,a,keywords,updated_at}],total}}` |
| POST `/api/gzh/kb/upsert` | `{tenant_id, entries:[{q,a,keywords,id?}]}` ≤50条/批 | 逐条校验长度；`{ok,replaced,inserted}`；不自动 bump KbVersion（发布是显式动作） |
| POST `/api/gzh/kb/delete` | `{tenant_id, ids:[]}` | `{deleted}` |
| POST `/api/gzh/tenant/publish` | `{id}` | KbVersion+1 → fire-and-forget POST `http://127.0.0.1:6010/internal/invalidate`（Bearer INTERNAL_TOKEN；失败忽略，TTL 兜底） |
| GET `/api/gzh/industries` | — | 5min 缓存转 ai `/internal/gzh/corpus-names` → `[{industry,name,entries}]` |

## 4. auth INTERNAL（loopbackOnly + Bearer INTERNAL_TOKEN，照抄 ai 三连写法）
- GET `/internal/gzh/snapshot` → `{version, tenants:[{code, original_id, user_id, msg_token, config(解析后), kb:[{q,a,keywords}]}]}` 仅 Status=1。**不含 AppId/Secret**。version=MAX(KbVersion)×1e6+行数校验的简单单调值（实现自由，须可比较新旧）。
- GET `/internal/gzh/license/:user_id` → `{plan, active, activated_at, reason}`（口径=现 /api/auth/verify 的 account 部分，ai 用 user_id 查，不带 JWT）。

## 5. ai 新端点
### POST `/api/gzh/chat`（loopbackOnly+INTERNAL_TOKEN；桥=唯一调用方，user_id 由桥的租户关系给出，非客户输入）
入参 `{user_id, openid, messages[≤64条], max_tokens(封顶1024), temperature}`
链路：user_id=0 → 免闸免账直调 callUpstreamAI（自营号）；否则 getUserPlanActive **改走 §4 license 内部口**（uid 查询，60s 缓存同 _userCache）→ shouldHardBlock→402 `{error:"license_expired"}` → `quota.consume(uid,plan,active,anchor)` → 失败 429 `{error:reason}` → callUpstreamAI；**上游失败当场 refund（同 /api/ai/chat）**。
成功返回 `{success:true, content, quota_token:"<hex16>"|null}`——consume 发生时生成 token 入台账（Map: token→{uid,ts}，TTL 60s，一次性）。
### POST `/api/gzh/refund` `{quota_token}` → 台账存在且<60s且未用 → `quota.refund(uid)` → `{success,refunded:true}`；否则 `{refunded:false}`（**幂等：已用/过期都不重退**，绝不新增 Status）。
### GET `/internal/gzh/corpus-names` → `[{industry,name,entries}]`（读 BRAIN_DIR/corpus.json packs 键）
### GET `/internal/gzh/corpus?pack=base_common|industry_x` → 该包 JSON（含 entries）；`?v=` 比对同 brain corpus 模式。

## 6. 行业包层数据源（不新建第二份）
brain.js BRAIN_DIR corpus.json（cloud-brain/build-brain.cjs 产物，现 v7）：`packs.base_common` + `packs.industry_{b2b,ecommerce,edu,hr,local_store,onsite,weikeai}`；entry=`{q,a,keywords[],category,priority,...}`。桥取包条目与租户 kb **同分池检索**（客户端 kb_pack.rs 挂载语义：包只读、参与排序不参与冲突）。

## 7. 桥多租户形态（server.js P3 重写 + kb_engine.js 新文件）
- 路由：`GET/POST /callback`（自营 legacy，验签用快照内 original_id 或兜底 env GZH_TOKEN）；`GET/POST /callback/:code`。POST 权威租户键=**ToUserName**（body），签名校验用该租户 msg_token。
- 快照：启动拉 auth `/internal/gzh/snapshot`；TTL 5min 重拉；`/internal/invalidate`(loopback+token) 触发即拉；auth 挂了用旧快照+日志，绝不因快照失败停回复（自营兜底行常驻）。
- 检索：`kb_engine.searchKb(entries, message, topK=3)` —— **kb_matcher.rs 关键词路逐判据 JS 移植**（精确1.0/短消息1.0/关键词0.9+纯疑问词黑名单/覆盖度0.34起/模糊0.5，同分 priority 高者先；无 embedding）。命中条目渲染进 config.system_prompt 后：`【知识库命中，优先据此回答】\nQ:..\nA:..`。
- 会话记忆/排重/限速：sessions 键=tenant+openid；seen 键=tenant+MsgId；限速 30/min/租户（超限走 localAnswer 兜底不烧 AI 不排队）。
- AI 调用改 `/api/gzh/chat`（带 user_id）；**送达退款**：quota_token 非空且回写 XML 失败（res 'close' 时 !writableEnded / 'error'）→ POST `/api/gzh/refund`。
- 转人工/兜底/欢迎/图片回执全部租户化（config 缺省=自营现文案）；HUMAN 直命中优先级、news 卡片链沿用已验代码。
- env（gzh.conf 增）：GZH_AUTH_URL=http://127.0.0.1:4460、GZH_INTERNAL_TOKEN(=ai 同值)、GZH_SNAPSHOT_TTL_MS=300000；旧 GZH_TOKEN 等保留为自营兜底垫。

## 8. 控制台页（website/gzh/index.html，自包含，形态=payment/src/agent.html 先例）
登录（复用 auth /api/auth/login，token localStorage `gzh_token`）→ 租户卡片列表（绑定表单：AppID/AppSecret/Token/原始ID 展示 callback_url 复制+「开发者平台三步」引导卡，含**开推送=菜单+自动回复双失效**显式告知）→ 知识库表格（增删改+CSV 粘贴导入（表头 q,a,keywords）+行业包下拉+转人工配置（二维码图 URL）+发布按钮）→ 用量占位（P1 只读显示租户条目数；合并用量 P2）。API 前缀 `/wechatbot/auth/`；页脚链回官网。

## 8.5 实现期勘误（9/30 部署日实测定稿，以此为准）

1. **snapshot 响应形状**：auth 实回 `{version, tenants}`，无 `success` 字段（§4 未定义 success，桥判据=`Array.isArray(tenants)`，不认 success）。
2. **V3 验收语义修正**：陌生/无套餐 uid 调 /api/gzh/chat = **402 license_expired 硬停**（getActiveSubscription 确定 no_license），不是"落 trial 池"——到期硬停执行力扩到新渠道本就是产品要求；真账链路验收须用 DB 里真实 active 账号（consume→发票→当场退=净零，账不动）。
3. **gzh-admin CLI 参数只认 `--k=v` 形态**（parseFlags 不消费空格分隔值；`--user-id 0` 会把 `0` 丢掉）。deploy 模板已钉注释。
4. **E2E MsgId 必须每次唯一**（写死会被桥排重挡成空串=假 FAIL，`DUP` 日志即实锤）。
5. **自营租户 config 必须自足**：seed 除 system_prompt 外要写全 kefu_picurl/kefu_url/human_keys/industry（从 gzh.env 读值注入），env `GZH_KEFU_*` 只作冷启动兜底垫；日后清 env 不致卡片退化。
6. 网关加固落地形态：nginx `^~ /wechatbot/(auth|payment|gzh)/` 与 `/ai-proxy/` 四块内**嵌套** `location ~ /internal/ { return 403; }`（^~ 跳同级正则=必须嵌套，9/23 webroot 血案同源机制）；公网反向自证 403 在 verify-p3 V5a 常驻。

## 9. 测试与验收（全绿才部署）
- `server/wechatbot-gzh/kb_engine.test.cjs`：移植 kb_matcher.rs test 模块关键用例（含 9/18 纯疑问词黑名单钉死用例）。
- `selftest.cjs` 扩展 P3 多租户场景：fake auth 快照+fake ai（带 token/refund）：T13+ 租户路由(双号)/各自验签/各自HUMAN/限速429路径/送达退款幂等/快照失效重拉。
- auth/ai：`node --check` + ECS E2E 脚本（gzh-e2e.mjs：内部口快照/license/闸账退→自营号真实消息回归「你好/多少钱/人工」三场景）。
- 部署序：迁移 SQL → nginx 加固(备份) → auth/ai 服务更新重启(四道验收) → 桥更新重启 → 自营号行 seed（ECS 上 CLI 读现值，不进仓）→ E2E。
