# 企微两段式自动绑定契约 (A+B) — 2026-09-30 晚 老板令「A+B开工」

目标: 客户手抄凭据从 3 项(corpid/AgentId/Secret) 降到 **1 项(仅 Secret)**。
- A: AgentId 全链零消费(桥不读/auth 只格式校验) → 表单删栏, 服务端不再必填。
- B: corpid 自动发现 → 两段式绑定(pending 租户 + 企微 GET 校验时解出 receiveid 回填)。

## 状态语义 (唯一判据)

qywx 租户 `OriginalId` 以 **`ww-pending-`** 开头 = 「待企微校验」(pending)。
回填成功后 OriginalId=真实 corpid (^ww[A-Za-z0-9_-]{8,32}$)。gzh 租户永不出现该前缀。
- pending 租户: Status=1, 有 MsgToken+QyAesKey, **可无 Secret**。
- 桥对 pending 租户: 只服务 GET /qy/callback(校验+发现), POST 事件一律 403(无 secret 干不了活, 日志 [qy] PENDING_SKIP)。
- 控制台/客户端对 pending 租户: 列表可见(标注「待企微验证」), 知识库/发布照常可用(发布不依赖 secret)。

## auth 侧 (server/wechatbot-auth/src/server.js)

1. `POST /api/gzh/tenant/save` qywx 新建改造:
   - `original_id` 允许空串/缺省 → 服务端先生成 8 位 Code, 再 INSERT OriginalId=`ww-pending-<code>`。
   - 新建时 corpid 格式闸只对**非 pending**(用户显式给了 original_id)生效; pending 免除。
   - `qy_aes_key` 新建仍必填 43 位(GET 校验要用)。`appsecret` 新建**改为可空**(旧规则「新建必填」废除; 编辑留空=保留不变)。
   - 显式给 original_id 的旧路径必须保持可用(acc-qy/自营 seed 兼容)。
2. 新内部接口 `POST /internal/gzh/qy_bind` (gzhInternalGate, Bearer INTERNAL_TOKEN):
   - body `{code, corpid}`; corpid 必须过 GZH_CORPID_RE。
   - 命中条件: `Code=? AND Kind='qywx' AND OriginalId LIKE 'ww-pending-%'`; 不中 → 404。
   - 唯一性: 若该 corpid 已被别的租户占用 → 409 `{success:false,error:"corpid 已绑定其他租户"}`。
   - 成功: UPDATE OriginalId=corpid → `{success:true, id, already:false}`; 若该行 OriginalId 已==corpid(重放) → `{success:true, already:true}`。
   - 日志 `[QY-BIND] code=... tenant=... corpid=ww_ab***`(corpid 打码尾段)。
3. `GET /api/gzh/tenants` 回包加 `pending: true|false` (派生自前缀, 前端不用自己拼字符串)。
4. snapshot (/internal/gzh/snapshot): 不加新字段 — 桥用 `original_id.startsWith("ww-pending-")` 自判。

## 桥侧 (server/wechatbot-gzh/server.js + qy_crypt.js)

1. qy_crypt.js 新增 `verifyGetAny(token, aesKey, q)` → `{plain, receiveid}` 或 null:
   与 verifyGet 同验签/解密, 但**不做 receiveid 匹配**(匹配交调用方)。verifyGet 原函数不动。
2. GET /qy/callback/:code pending 分支:
   - 命中租户 && aes_key && original_id 以 ww-pending- 开头 → verifyGetAny →
     receiveid 过 corpid 正则 → POST auth `/internal/gzh/qy_bind` {code, corpid} →
     success → res.end(plain) + 日志 `[qy] BIND_PASS <code> → <corpid打码>`;
     auth 409/网络失败 → 403 (不回填 echostr, 企微侧显示校验失败=正确语义)。
   - 非 pending → 原 verifyGet 严格匹配路, 行为零变化。
3. POST /qy/callback: 找到租户后, pending → 403 + `[qy] PENDING_SKIP`。
4. selftest.cjs 新增组: pending GET 校验全链(假 auth qy_bind 收 {code,corpid}) + 回填后二次校验走严格路 + PENDING_SKIP + bind 409→403。

## 客户端 (src-tauri/src/gzh.rs + src/App.svelte)

1. 删 AgentId: 表单字段、qyBind.agentid 状态、gzh.rs agentid 校验与透传(config 里不再写 qy_agentid; 存量行里的残留键不清洗, 无害)。
2. 两段式(qy tab 未绑定形态):
   - 第一步: 名称 + 自动 Token/AESKey → 保存(corpid 传空) → 显示回调 URL/Token/AESKey 三行「复制」+ 状态「等待企业微信验证…」(每 6s 轮询 gzh_list_tenants, 直到该租户 pending=false 或 120s 超时给排查提示)。
   - 第二步: 验证通过后显示「已识别企业: ww_xxx***」→ 露出 Secret 输入 → 保存(id=该租户) 完成。
   - 已绑定形态(现有管理卡)不变; pending 租户卡片标「待验证」。
3. gzh.rs build_save_body: corpid 空+新建 → 不发 original_id 键(服务端 pending 路); agentid 键全删; 其余「空=保留」语义不动。
4. cargo 测试: 删 agentid 相关用例, 加 pending 形态用例(corpid 空透传形状)。

## 控制台 (website/gzh/index.html) — 主控自改

与客户端同形态两段式; 删 AgentId 栏与校验; 编辑态/引导文案同步。

## 铁律不变

测试全过才部署; Secret 只进加密列; 桥不碰 secret(仍走 auth qy_token); ECS .env 只 grep 单行; 当批回填仓库; 客户端不打包(待「出包」令)。
