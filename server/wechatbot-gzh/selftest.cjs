// wechatbot-gzh P3 本地全场景测试: fake auth(快照可控热改) + fake AI(/api/gzh/chat+refund+corpus 可控模式) + 桥 + 断言
// v5.9.50: +QY 段 —— fake qyapi(kf 四口) + fake auth qy_token + 真加密回调打桥(验签/解密/success/cursor持久/转人工/退款/欢迎语/渠道闸)
// v5.9.51: +Q10 两段式绑定段 —— fake auth /internal/gzh/qy_bind + pending 租户(快照可变 original_id):
//   发现403→bind409→bind成功回显→invalidate后严格路放行 全链 + POST pending=CB_PENDING 403 + 假auth自证(404/401闸)
// 运行: node selftest.cjs  (不起真实服务; kb_engine 走真件)
const { spawn } = require("child_process");
const crypto = require("crypto");
const http = require("http");
const net = require("net");
const fs = require("fs");

const INTERNAL = "itkl-test-001";
const TOK_A = "tokAAA-tenant-self";     // 租户甲(自营形态, user_id=0)
const TOK_B = "tokBBB-tenant-biz";      // 租户乙(付费客户形态, user_id=7)
const TOK_SELF_ENV = "legacy-env-token"; // 自营兜底垫(auth 快照没甲行时生效)
const GZH_PORT = 16010, RL_PORT = 16011, FAKE_AUTH_PORT = 16460, FAKE_AI_PORT = 16000, QYAPI_PORT = 16900;
const LOGF = "D:/tmp/gzh-selftest.log";
const QY_STATE_F = "D:/tmp/qy_state_test.json"; // QY 段 cursor 落盘文件(默认同目录=禁写仓库, 必须注入)
try { fs.unlinkSync(LOGF); } catch {}
try { fs.unlinkSync(QY_STATE_F); } catch {}

let pass = 0, fail = 0;
function ok(name, cond, detail) {
  if (cond) { pass++; console.log("PASS " + name); }
  else { fail++; console.log("FAIL " + name + " :: " + (detail || "")); }
}
function sigOf(token, ts, nonce) {
  return crypto.createHash("sha1").update([token, ts, nonce].sort().join("")).digest("hex");
}
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

// ── v5.9.50 QY(企微微信客服 kf) 段常量与助手 ────────────────────────────────────
const QY_CORPID = "ww_qytest_corpid";      // qywx 租户 original_id 存的就是 corpid
const QY_MSG_TOKEN = "qyTok-QY1-tenant";   // 回调 Token(qywx 行仍复用 msg_token 字段)
const KF_ID = "wk_kf_test001";
const QY_AES = Buffer.from(Array.from({ length: 32 }, (_, i) => (i * 7 + 13) & 0xff)).toString("base64").replace(/=+$/, "");   // 43位定值
const QY_AES_BAD = Buffer.from(Array.from({ length: 32 }, (_, i) => (i * 5 + 91) & 0xff)).toString("base64").replace(/=+$/, "");
// v5.9.51 两段式绑定(Q10): pending 租户 = original_id 走可变闭包(fake auth qy_bind 回填即改这里, invalidate 后桥快照自证更新)
const PEND_CODE = "qy9";                       // 回调路径 code(qy_bind body.code = 这个)
const PEND_CORPID = "wwPendCorp77ab";          // 待发现真 corpid: 过 /^ww[A-Za-z0-9_-]{8,32}$/
let pendOriginal = "ww-pending-P8CODE01";      // 初始 pending 态; bind 成功后 = PEND_CORPID
let qyBindCalls = [], bindMode = "ok";         // ok | conflict(409)
let bind404 = false;                            // true=fake 一律 404(不中: Code≠/非 pending)
let bindDown = null;                            // "refuse"=qy_bind 请求直接掐连接(在服 req 上 destroy, 绕开 keep-alive 假通路, 测桥端 BIND_ERR 路)
const PEND_BAD_CORPID = "wwx";                  // 过不了格式闸的 receiveid(<8 尾段): 桥须 403 且零 bind
const qyBindHits = () => qyBindCalls.length;
let suiteEventCalls = [], suiteEventMode = "ok"; // 10/2 Q14: 桥→auth suite_event 转发记录 / 注入失败
function qyEncrypt(aesKeyB64, msg, receiveid) { // 自造官方形态密文: random16 + len(4B网络序) + msg + receiveid + PKCS7(块32)
  const key = Buffer.from(String(aesKeyB64) + "=", "base64");
  const lenB = Buffer.alloc(4); lenB.writeUInt32BE(Buffer.byteLength(msg, "utf8"));
  let buf = Buffer.concat([crypto.randomBytes(16), lenB, Buffer.from(msg, "utf8"), Buffer.from(receiveid, "utf8")]);
  const pad = 32 - (buf.length % 32);
  buf = Buffer.concat([buf, Buffer.alloc(pad, pad)]);
  const c = crypto.createCipheriv("aes-256-cbc", key, key.slice(0, 16));
  c.setAutoPadding(false);
  return Buffer.concat([c.update(buf), c.final()]).toString("base64");
}
const qySignOf = (token, ts, nonce, cipher) => crypto.createHash("sha1").update([token, ts, nonce, cipher].sort().join("")).digest("hex");
const qyNow = () => String(Math.floor(Date.now() / 1000));
const qy9 = () => chatCalls.filter((c) => c.uid === 9).length; // qy 租户 user_id=9 的 AI 调用计数
async function qyFireEvent(port, evToken, openKfId, opts = {}) { // 模拟企微推送: 加密事件 POST → /qy/callback(缺 code=ToUserName 权威定位)
  const ts = qyNow(), nonce = "qn" + (++msgSeq);
  const toCorp = opts.corp || QY_CORPID; // v5.9.57: qyh 租户独立 corpid (QY_CORPID+"h")
  const plain = `<xml><ToUserName><![CDATA[${toCorp}]]></ToUserName><FromUserName><![CDATA[${toCorp}]]></FromUserName><CreateTime>${ts}</CreateTime><MsgType><![CDATA[event]]></MsgType><Event><![CDATA[kf_msg_or_event]]></Event><Token><![CDATA[${evToken}]]></Token><OpenKfId><![CDATA[${openKfId}]]></OpenKfId></xml>`;
  const enc = qyEncrypt(opts.key || QY_AES, plain, opts.receiveid || toCorp);
  const sig = qySignOf(opts.token || QY_MSG_TOKEN, ts, nonce, enc);
  const p = opts.code ? `/qy/callback/${opts.code}` : "/qy/callback";
  const to = opts.to || toCorp; // v5.9.51: pending 段用真实 corpid 当外层 ToUserName(code 降级定位)
  const t0 = Date.now();
  const r = await fetch(`http://127.0.0.1:${port}${p}?msg_signature=${sig}&timestamp=${ts}&nonce=${nonce}`, {
    method: "POST", body: `<xml><ToUserName><![CDATA[${to}]]></ToUserName><AgentID>1000001</AgentID><Encrypt><![CDATA[${enc}]]></Encrypt></xml>`,
  });
  const text = await r.text();
  return { status: r.status, text, ms: Date.now() - t0 };
}
const qyTextMsg = (msgid, from, content, ageSec) => ({ msgid, open_kfid: KF_ID, external_userid: from, send_time: Math.floor(Date.now() / 1000) - (ageSec || 0), origin: 3, msgtype: "text", text: { content } });
const qyEventMsg = (msgid, from, event) => ({ msgid, open_kfid: KF_ID, external_userid: from, send_time: Math.floor(Date.now() / 1000), origin: 3, msgtype: "event", event }); // v5.9.57: 状态变化等事件注入

// ── 租户快照 (fake auth 可变; v2=去掉甲行以自证自营兜底垫) ─────────────────────
function tenantSelf() {
  return { code: "self", original_id: "gh_test", user_id: 0, msg_token: TOK_A,
    config: { system_prompt: "你是甲家客服(快照版)。", human_keys: ["人工", "找客服"],
      fallbacks: [{ keys: ["价格"], reply: "甲关键词兜底68" }], default_fallback: "甲默认兜底",
      subscribe_text: "甲欢迎语", image_note: "甲图片回执", industry: "" },
    kb: [{ q: "甲家年卡多少钱", a: "甲家年卡899", keywords: ["年卡", "多少钱"] }] };
}
function tenantBiz() {
  return { code: "b2", original_id: "gh_biz", user_id: 7, msg_token: TOK_B,
    config: { system_prompt: "你是乙商家客服。", human_keys: ["店主"],
      fallbacks: [], default_fallback: "乙号兜底话术", subscribe_text: "欢迎来乙店",
      image_note: "乙图片回执", expired_reply: "乙到期话术", quota_reply: "乙额度话术", industry: "ecommerce" },
    kb: [{ q: "乙店营业时间", a: "乙店9-18点", keywords: ["营业时间"] },
      { q: "仅企微条目", a: "企微专用答案", keywords: ["企微"], channels: "qywx" },
      { q: "双渠道条目", a: "两处都答", keywords: ["双渠道"], channels: "gzh,qywx" }] };
}
let snapshotV = 1;
function snapshotBody() {
  const tenants = snapshotV === 2 ? [tenantBiz(), tenantQy(), tenantQyPending()]
    : snapshotV === 4 ? [tenantSelfNoFallback(), tenantBiz(), tenantQy(), tenantQyPending(), tenantNoPersona()]
    : [tenantSelf(), tenantBiz(), tenantQy(), tenantQyPending(), tenantNoPersona()]; // v5.9.51: 全版本带 pending 行(Q10); 10/1: +空人设租户(Q12); 10/2: v4=自营行无fallbacks键(Q13d)
  if (snapshotV === 3) tenants[0].kb = tenants[0].kb.concat([{ q: "新条目热加载问题", a: "新条目答案", keywords: ["热加载"] }]);
  tenants.push(tenantQySuite()); // 10/2 Q14: suite 模式租户 (全版本带)
  tenants.push(tenantMkt()); // 10/4 Q15: 定时朋友圈租户 (enabled+wday=-1+hour=当前 → 首个 tick 必命中)
  tenants.push(tenantTpl()); // 10/4 Q16: tpl 代开发租户 (wp 新格式 corpid + auth_mode=tpl, 数据回调路)
  tenants.push(tenantQyHuman()); // v5.9.57 Q5x: 真转人工租户 (human_servicer 配置)
  return { success: true, version: snapshotV, tenants };
}
function tenantQyHuman() { // v5.9.57: 同企业独立 corpid + 独立 kf 号 (真转人工配置; 独立 corpid 防 byOriginal 覆盖 qy1)
  return { code: "qyh", original_id: QY_CORPID + "h", user_id: 9, msg_token: QY_MSG_TOKEN, kind: "qywx", aes_key: QY_AES,
    config: { system_prompt: "你是企微客服。", human_keys: ["人工"], subscribe_text: "企微欢迎语", default_fallback: "企微默认兜底", fallbacks: [], industry: "",
      human_servicer: "LiJing", human_transfer_reply: "马上转人工", human_close_text: "感谢咨询" },
    kb: [], media: [] };
}
function tenantQy() { // v5.9.50 企微 kf 租户: 快照多 kind/aes_key 两字段, original_id=corpid
  return { code: "qy1", original_id: QY_CORPID, user_id: 9, msg_token: QY_MSG_TOKEN, kind: "qywx", aes_key: QY_AES,
    config: { system_prompt: "你是企微客服。", human_keys: ["人工"], subscribe_text: "企微欢迎语", default_fallback: "企微默认兜底", fallbacks: [], industry: "", kefu_picurl: `http://127.0.0.1:${FAKE_AUTH_PORT}/kefu.png`, moment_sender: "LiJing" },
    kb: [{ q: "qy专属问题", a: "qy库答案", keywords: ["qy专属"], channels: "qywx" },
      { q: "gzh专属问题", a: "gzh库答案", keywords: ["gzh专属"], channels: "gzh" }],
    // 2026-10-01 发送素材: 元数据进快照 (内容走 /internal/gzh/media/:id)
    media: [{ id: 501, filename: "产品报价单.pdf", kind: "file", kb_q: "客户问价格/要报价时发" },
            { id: 502, filename: "门店照片.jpg", kind: "image", kb_q: "客户要门店实拍时发" }] };
}
// 2026-10-04 Q15: 定时朋友圈租户 —— moment_enabled=1 + wday=-1(每天) + hour=当前小时(快照服务时算, 恒命中)
//   → 桥的 momentTick 应在首个 tick 建任务, 且当日 marker 只建 1 次 (Q15f)。
function tenantMkt() {
  return { code: "mkt1", original_id: "wwMktCorp01a", user_id: 12, msg_token: QY_MSG_TOKEN, kind: "qywx", aes_key: QY_AES,
    config: { system_prompt: "你是营销号客服。", human_keys: ["人工"], subscribe_text: "mkt欢迎语", default_fallback: "mkt兜底", fallbacks: [], industry: "",
      moment_enabled: 1, moment_texts: ["mkt周一文案", "mkt周二文案"], moment_sender: "WangSell", moment_wday: -1, moment_hour: new Date().getHours() },
    kb: [] };
}
function tenantQyPending() { // v5.9.51 两段式 pending 租户: original_id=闭包可变(fake auth qy_bind 回填即改), GET 校验走 verifyGetAny+bind 路
  return { code: PEND_CODE, original_id: pendOriginal, user_id: 10, msg_token: QY_MSG_TOKEN, kind: "qywx", aes_key: QY_AES,
    config: { system_prompt: "你是 pending 企微客服。", human_keys: ["人工"], subscribe_text: "pending 欢迎语", default_fallback: "pending 兜底", fallbacks: [], industry: "" },
    kb: [] };
}
// 2026-10-01: 空人设租户 —— 真机事故复现盘 (租户7 config={} → 底层模型在知识库未命中时
//   对客户自称"我是GLM/Z.ai训练的大语言模型"= 穿帮)。断言: 桥必须回落通用客服人设, 且人设含
//   "绝不提及自己是 AI/大语言模型/机器人" 约束, 并明令未命中的问题不得编造。
function tenantNoPersona() {
  return { code: "nop", original_id: "gh_nop", user_id: 8, msg_token: TOK_B,
    config: {}, kb: [{ q: "空人设店的营业时间", a: "9点到18点", keywords: ["空人设店"], channels: "gzh" }] };
}
// 2026-10-02 Q13d: 自营行不带 fallbacks 键 (= 线上租户1真实形状) → 自营分支须识别注入的中性默认并补 SELF_FALLBACKS
function tenantSelfNoFallback() {
  return { code: "selfnf", original_id: "gh_test", user_id: 0, msg_token: TOK_A,
    config: { system_prompt: "你是甲家客服(无fallbacks版)。", human_keys: ["人工"],
      default_fallback: "收到！有问题直接描述就行，回复「人工」可转客服。产品信息见官网 dingdang.asia",
      subscribe_text: "甲欢迎语", industry: "" }, kb: [] };
}
// 2026-10-02 Q14: suite(第三方应用)模式租户 —— auth_mode=suite, 租户级 aes_key/msg_token 皆空
//   (解密用 suite 级全局 key), original_id=授权企业 corpid。
const SUITE_CORPID = "wwSuiteAuthCorp1";
function tenantQySuite() {
  return { code: "ste1", original_id: SUITE_CORPID, user_id: 11, msg_token: "", kind: "qywx", aes_key: "", auth_mode: "suite",
    config: { system_prompt: "你是 suite 企微客服。", human_keys: ["人工"], subscribe_text: "suite 欢迎语", default_fallback: "suite 兜底", fallbacks: [], industry: "" },
    kb: [] };
}
// 2026-10-04 Q16: tpl 代开发模式租户 —— auth_mode=tpl, original_id=wp 新格式企业ID (10/2 真枪: 代开发授权返回 wp 开头 32 位);
//   解密用 tpl 级全局 key, 数据回调 /qy/tpl/data 与 /qy/tpl 无 InfoType 分流两路都认。
const TPL_CORPID = "wpCq16CorpAb32bit000000000xx";
function tenantTpl() {
  return { code: "tpl9", original_id: TPL_CORPID, user_id: 13, msg_token: "", kind: "qywx", aes_key: "", auth_mode: "tpl",
    config: { system_prompt: "你是代开发企微客服。", human_keys: ["人工"], subscribe_text: "tpl 欢迎语", default_fallback: "tpl 兜底", fallbacks: [], industry: "" },
    kb: [] };
}
// ── fake auth ─────────────────────────────────────────────────────────────────
let invalidateHits = 0, badAuthHits = 0, qyTokenHits = 0, qyTokenFreshHits = 0;
let qyExtTokenHits = 0, qyExtFail = false; // 10/4 Q15: 客户联系 token 计数/故障注入
let mediaFetchCalls = []; // 2026-10-01 素材内容取用计数
let mediaVariant = "v1";  // 素材内容变体: 换内容=换 md5=桥侧 media_id 缓存必 miss (测上传失败路用)
const fakeAuth = http.createServer((req, res) => {
  let b = ""; req.on("data", (c) => (b += c));
  req.on("end", () => {
    if (req.url === "/kefu.png") { // 10/2 人工二维码测试图 (1x1 PNG)
      res.setHeader("Content-Type", "image/png");
      return res.end(Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==", "base64"));
    }
    if (req.url === "/internal/gzh/snapshot") {
      if ((req.headers.authorization || "") !== "Bearer " + INTERNAL) { badAuthHits++; res.statusCode = 401; return res.end("{}"); }
      res.setHeader("Content-Type", "application/json");
      return res.end(JSON.stringify(snapshotBody()));
    }
    if ((req.url || "").startsWith("/internal/gzh/qy_token")) { // v5.9.50: 桥取 qyapi access_token(auth 侧缓存; fresh=1=失效强刷)
      if ((req.headers.authorization || "") !== "Bearer " + INTERNAL) { badAuthHits++; res.statusCode = 401; return res.end("{}"); }
      qyTokenHits++;
      if (/fresh=1/.test(req.url || "")) qyTokenFreshHits++;
      return res.end(JSON.stringify({ success: true, access_token: "QYATK" + qyTokenHits }));
    }
    if ((req.url || "").startsWith("/internal/gzh/qy_external_token")) { // 10/4 Q15: 客户联系 token (AI自动回复应用; 全企业一份)
      if ((req.headers.authorization || "") !== "Bearer " + INTERNAL) { badAuthHits++; res.statusCode = 401; return res.end("{}"); }
      if (qyExtFail) return req.socket.destroy(); // 模拟 auth 网络故障 → 桥 502
      qyExtTokenHits++;
      return res.end(JSON.stringify({ success: true, access_token: "EXTATK" + qyExtTokenHits }));
    }
    if (req.url === "/internal/gzh/qy_bind" && req.method === "POST") { // v5.9.51 契约§2.2 假实现: 闸/Bearer/命中条件/唯一性可控
      if (bindDown) return req.socket.destroy(); // 模拟网络故障: 不响应直接掐(桥端复用 keep-alive 连接也能测到 error 路; 关端口重听法会被 keep-alive 骗过)
      if ((req.headers.authorization || "") !== "Bearer " + INTERNAL) { badAuthHits++; res.statusCode = 401; return res.end("{}"); }
      let bj = {}; try { bj = JSON.parse(b || "{}"); } catch {}
      qyBindCalls.push(bj);
      if (bind404) { res.statusCode = 404; return res.end(JSON.stringify({ success: false, error: "not_found" })); } // 不中(Code≠/非pending)
      if (bindMode === "conflict") { res.statusCode = 409; return res.end(JSON.stringify({ success: false, error: "corpid 已绑定其他租户" })); }
      if (bj.code !== PEND_CODE) { res.statusCode = 404; return res.end(JSON.stringify({ success: false, error: "not_found" })); }
      if (!/^ww[A-Za-z0-9_-]{8,32}$/.test(String(bj.corpid || ""))) { res.statusCode = 400; return res.end(JSON.stringify({ success: false, error: "bad_corpid" })); } // 契约§2.2 GZH_CORPID_RE 闸
      if (pendOriginal === bj.corpid) return res.end(JSON.stringify({ success: true, id: 91, already: true })); // 重放(快照滞后窗): 行已==corpid → already:true
      if (!pendOriginal.startsWith("ww-pending-")) { res.statusCode = 404; return res.end(JSON.stringify({ success: false, error: "not_found" })); } // 已回填成别的 corpid → 不中
      pendOriginal = bj.corpid;
      return res.end(JSON.stringify({ success: true, id: 91, already: false }));
    }
    if (req.url === "/internal/invalidate-nope") { res.statusCode = 404; return res.end(); }
    if (req.url === "/internal/gzh/suite_event" && req.method === "POST") { // 10/2 Q14: 桥转发 suite 指令回调的假接收口
      if ((req.headers.authorization || "") !== "Bearer " + INTERNAL) { badAuthHits++; res.statusCode = 401; return res.end("{}"); }
      let bj = {}; try { bj = JSON.parse(b || "{}"); } catch {}
      suiteEventCalls.push(bj);
      if (suiteEventMode === "fail") { res.statusCode = 502; return res.end(JSON.stringify({ success: false, error: "boom" })); }
      return res.end(JSON.stringify({ success: true }));
    }
    if ((req.url || "").startsWith("/internal/gzh/media/")) { // 2026-10-01 素材内容单取 (桥发附件时调)
      if ((req.headers.authorization || "") !== "Bearer " + INTERNAL) { badAuthHits++; res.statusCode = 401; return res.end("{}"); }
      const id = Number((req.url || "").split("/").pop());
      mediaFetchCalls.push(id);
      if (id === 501) return res.end(JSON.stringify({ success: true, id: 501, filename: "产品报价单.pdf", kind: "file", size_bytes: 11, content_b64: Buffer.from("%PDF-1.4 " + mediaVariant).toString("base64") }));
      if (id === 502) return res.end(JSON.stringify({ success: true, id: 502, filename: "门店照片.jpg", kind: "image", size_bytes: 8, content_b64: Buffer.from([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 4]).toString("base64") }));
      res.statusCode = 404; return res.end(JSON.stringify({ success: false, error: "not_found" }));
    }
    res.statusCode = 404; res.end();
  });
});

// ── fake AI (chat/refund/corpus) ─────────────────────────────────────────────
let fakeMode = "ok";            // ok | delay | error500 | expired | quota | empty
let chatCalls = [];             // {uid, body}
let refundLog = [];
const fakeAI = http.createServer((req, res) => {
  let b = ""; req.on("data", (c) => (b += c));
  req.on("end", async () => {
    if ((req.headers.authorization || "") !== "Bearer " + INTERNAL) { res.statusCode = 401; return res.end("{}"); }
    const url = req.url.split("?")[0];
    if (url === "/internal/gzh/corpus") {
      const pack = decodeURIComponent((req.url.match(/pack=([^&]+)/) || [])[1] || "");
      if (pack === "base_common") return res.end(JSON.stringify({ success: true, version: 7, entries: [{ q: "发货多久", a: "48小时内发货", keywords: ["发货"], priority: 2 }] }));
      if (pack === "industry_ecommerce") return res.end(JSON.stringify({ success: true, version: 7, entries: [{ q: "电商专有条目", a: "电商包答案", keywords: ["电商专有"], priority: 2 }] }));
      res.statusCode = 404; return res.end("{}");
    }
    if (url === "/api/gzh/chat") {
      const body = JSON.parse(b);
      chatCalls.push({ uid: body.user_id, body });
      if (fakeMode === "error500") { res.statusCode = 500; return res.end('{"success":false,"error":"boom"}'); }
      if (fakeMode === "expired") { res.statusCode = 402; return res.end('{"success":false,"error":"license_expired"}'); }
      if (fakeMode === "quota") { res.statusCode = 429; return res.end('{"success":false,"error":"quota_monthly"}'); }
      if (fakeMode === "empty") { res.statusCode = 200; return res.end('{"success":true,"content":""}'); }
      if (fakeMode === "delay") await wait(300);
      const users = body.messages.filter((m) => m.role === "user").length;
      const lastMsg = body.messages[body.messages.length - 1].content;
      const last = lastMsg.slice(0, 12);
      // 2026-10-01 素材标记: 客户文本里出现「要文件」→ 回带标记 (含真名/幻觉名/无标记三种, 供白名单闸断言)
      if (/要文件/.test(lastMsg)) return res.end(JSON.stringify({ success: true, content: `好嘞 这就发你\n[SEND_FILE:产品报价单.pdf]`, quota_token: "tokQ" + chatCalls.length }));
      if (/要照片/.test(lastMsg)) return res.end(JSON.stringify({ success: true, content: `这是门店照片\n[SEND_FILE:门店照片.jpg]`, quota_token: "tokQ" + chatCalls.length }));
      if (/要瞎编/.test(lastMsg)) return res.end(JSON.stringify({ success: true, content: `好的\n[SEND_FILE:不存在的文件.pdf]`, quota_token: "tokQ" + chatCalls.length }));
      if (/要两个/.test(lastMsg)) return res.end(JSON.stringify({ success: true, content: `都发你\n[SEND_FILE:产品报价单.pdf]\n[SEND_FILE:门店照片.jpg]\n[SEND_FILE:不存在的.png]`, quota_token: "tokQ" + chatCalls.length }));
      return res.end(JSON.stringify({ success: true, content: `AI应答[轮${users}] ${last}`, quota_token: body.user_id > 0 ? "tokQ" + chatCalls.length : null }));
    }
    if (url === "/api/gzh/refund") {
      refundLog.push(JSON.parse(b).quota_token);
      return res.end(JSON.stringify({ success: true, refunded: true }));
    }
    res.statusCode = 404; res.end("{}");
  });
});

// ── v5.9.50 fake qyapi: 企微 kf 四口(sync 游标=消息池切片, send 可注入失败测退款) ──
let qySyncCalls = [], qySendCalls = [], qyEvCalls = [], qyMsgPool = [], qySendFail = false;
let qyUploadCalls = [];   // 2026-10-01 media/upload (multipart)
let qyUploadFail = false;
let qyMomentCalls = [], qyGroupCalls = [], qyMktFail = false; // 10/4 Q15: 客户联系营销任务
let qyBurnTest = false, qyBurnMsgsServed = false, qyBurnMsgs = [], qyBurnCalls = [], qySyncDelayMs = 0; // Q15h/i: 游标烧毁自愈 + 在途锁
let qyStateCalls = [], qyStateGetCalls = [], qyStateTransFail = false; // v5.9.57: 会话状态机 (真转人工)
let qyhPool = null; // v5.9.57 Q5x: qyh 租户独立消息池 (null=不启用)。与 qy1 完全分池——曾用共享池+起始偏移, qyh 的 4 条人工流消息落在共享池里, qy1 游标追上来会整段重放 (Q6/Q8/Q9 三连污染)
const fakeQyApi = http.createServer((req, res) => {
  const chunks = []; req.on("data", (c) => chunks.push(c));
  req.on("end", () => {
    const rawBuf = Buffer.concat(chunks);
    const b = rawBuf.toString("utf8");   // JSON 口用 (multipart 口另用 rawBuf)
    res.setHeader("Content-Type", "application/json");
    const url = (req.url || "").split("?")[0];
    if (url === "/cgi-bin/kf/service_state/trans") { // v5.9.57 真转人工 (线上真枪: 斜杠路径 200, 下划线名 404)
      const body = JSON.parse(b); qyStateCalls.push(body);
      if (qyStateTransFail) return res.end(JSON.stringify({ errcode: 95016, errmsg: "mock_not_allow_transition" }));
      return res.end(JSON.stringify({ errcode: 0, msgid: "st_" + qyStateCalls.length, msg_code: "MC_" + qyStateCalls.length }));
    }
    if (url === "/cgi-bin/kf/service_state/get") { // v5.9.57 状态对账
      const body = JSON.parse(b); qyStateGetCalls.push(body);
      return res.end(JSON.stringify({ errcode: 0, service_state: 1 }));
    }
    if (url === "/cgi-bin/kf/sync_msg") {
      const body = JSON.parse(b); qySyncCalls.push(body);
      const respond = () => {
        if (qyBurnTest) { // Q15h: 95011 游标烧毁剧本 (10/3 真枪: 官方后台在线烧 cursor → 桥曾永久卡死)
          if (body.cursor === "BURNME") { qyBurnCalls.push("burn"); return res.end(JSON.stringify({ errcode: 95011, errmsg: "mock already use in wecom" })); }
          if (!body.cursor && !qyBurnMsgsServed) { qyBurnMsgsServed = true; return res.end(JSON.stringify({ errcode: 0, next_cursor: "BURNME", has_more: false, msg_list: [] })); } // 首轮: 种下会被烧的游标
          if (!body.cursor) return res.end(JSON.stringify({ errcode: 0, next_cursor: "", has_more: false, msg_list: qyBurnMsgs })); // 重置后重拉: 一旧一新
        }
        if (qyhPool) { // v5.9.57 Q5x: qyh 租户独立消息池, cursor 独立计数
          const start = body.cursor ? parseInt(body.cursor, 10) : 0;
          return res.end(JSON.stringify({ errcode: 0, next_cursor: String(qyhPool.length), has_more: false, msg_list: qyhPool.slice(start) }));
        }
        const start = body.cursor ? parseInt(body.cursor, 10) : 0;
        res.end(JSON.stringify({ errcode: 0, next_cursor: String(qyMsgPool.length), has_more: false, msg_list: qyMsgPool.slice(start) }));
      };
      if (qySyncDelayMs) setTimeout(respond, qySyncDelayMs); else respond();
      return;
    }
    if (url === "/cgi-bin/kf/send_msg") {
      const body = JSON.parse(b); qySendCalls.push(body);
      if (qySendFail) return res.end(JSON.stringify({ errcode: 44004, errmsg: "mock_send_fail" }));
      return res.end(JSON.stringify({ errcode: 0, msgid: "srv_" + qySendCalls.length, benchmark_msgid: "bm_" + qySendCalls.length }));
    }
    if (url === "/cgi-bin/kf/send_msg_on_event") {
      const body = JSON.parse(b); qyEvCalls.push(body);
      return res.end(JSON.stringify({ errcode: 0, msgid: "ev_" + qyEvCalls.length }));
    }
    if (url === "/cgi-bin/media/upload") { // 2026-10-01: 临时素材上传 (桥发附件时调; 记 type 与表单字段名)
      const type = (String(req.url).match(/[?&]type=([a-z]+)/) || [])[1] || "";
      const sb = rawBuf.toString("binary");
      qyUploadCalls.push({ type, hasFormFieldMedia: /name="media"/.test(sb), filename: (sb.match(/filename="([^"]*)"/) || [])[1] || "", size: rawBuf.length });
      if (qyUploadFail) return res.end(JSON.stringify({ errcode: 40004, errmsg: "mock_upload_fail" }));
      return res.end(JSON.stringify({ errcode: 0, media_id: "MID_" + qyUploadCalls.length, type, created_at: Math.floor(Date.now() / 1000) }));
    }
    if (url === "/cgi-bin/kf/gettoken") return res.end(JSON.stringify({ errcode: 0, access_token: "unused-on-bridge-side" })); // 桥不直连 gettoken(走 auth), 备而不用
    if (url === "/cgi-bin/externalcontact/add_moment_task") { // 10/4 Q15: 朋友圈发表任务
      const body = JSON.parse(b); qyMomentCalls.push(body);
      const sl = body.visible_range && body.visible_range.sender_list;
      if (!sl || typeof sl !== "object" || Array.isArray(sl) || !Array.isArray(sl.user_list) || typeof sl.user_list[0] !== "string") // 10/4 真枪 40058×2: 官方形是对象{user_list:["userid"]}, 数组/对象数组都打回防回归
        return res.end(JSON.stringify({ errcode: 40058, errmsg: "mock field visible_range.sender_list expect type object" }));
      if (qyMktFail) return res.end(JSON.stringify({ errcode: 40001, errmsg: "mock_token_expired" })); // 40001=逼桥走 token 强刷路 (Q15e)
      return res.end(JSON.stringify({ errcode: 0, jobid: "JOB_" + qyMomentCalls.length }));
    }
    if (url === "/cgi-bin/externalcontact/add_msg_template") { // 10/4 Q15: 客户群发任务
      const body = JSON.parse(b); qyGroupCalls.push(body);
      if (qyMktFail) return res.end(JSON.stringify({ errcode: 48002, errmsg: "mock_mkt_forbidden" }));
      return res.end(JSON.stringify({ errcode: 0, msgid: "GMSG_" + qyGroupCalls.length, fail_list: [] }));
    }
    res.statusCode = 404; res.end("{}");
  });
});

const commonEnv = {
  ...process.env,
  GZH_LOG: LOGF, GZH_INTERNAL_TOKEN: INTERNAL,
  GZH_AUTH_URL: `http://127.0.0.1:${FAKE_AUTH_PORT}`,
  GZH_AI_ORIGIN: `http://127.0.0.1:${FAKE_AI_PORT}`,
  GZH_AI_DEADLINE_MS: "120",            // 压到 120ms 方便测超时(非 delay 模式 fake 都秒回)
  GZH_SNAPSHOT_TTL_MS: "3600000",       // 心跳关大, 热加载全靠 invalidate 显式触发
  GZH_SELF_ORIGINAL_ID: "gh_test",
  GZH_TOKEN: TOK_SELF_ENV,              // 自营兜底垫
  GZH_QYAPI_ORIGIN: `http://127.0.0.1:${QYAPI_PORT}`, // QY 段: qyapi 出站注水口(核心 http 分支, 协议嗅探); AUTH_URL 亦走 http 且端口 16460——自证桥端内网调用必须核心 http(全局 fetch 见 6000=bad port 血案)
  GZH_QY_STATE: QY_STATE_F,             // cursor 落盘注入 /tmp(默认同目录=污染仓库)
  GZH_MOMENT_TICK_MS: "0",              // 10/4 Q15: 定时朋友圈默认关(测试多实例并存, 只有主实例开 300ms)
};
function spawnBridge(port, extra) {
  return spawn(process.execPath, [__dirname + "/server.js"], {
    env: { ...commonEnv, GZH_PORT: String(port), ...(extra || {}) }, stdio: "ignore",
  });
}

let msgSeq = 0;
async function post(port, token, toUser, msgXml, opts = {}) {
  const ts = "1759219000", nonce = "n" + (++msgSeq);
  const body = `<xml><ToUserName><![CDATA[${toUser}]]></ToUserName><FromUserName><![CDATA[${opts.from || "oUserA"}]]></FromUserName><CreateTime>1</CreateTime>${msgXml}<MsgId>${opts.msgId || 100 + msgSeq}</MsgId></xml>`;
  const r = await fetch(`http://127.0.0.1:${port}/callback?signature=${sigOf(token, ts, nonce)}&timestamp=${ts}&nonce=${nonce}`, { method: "POST", body });
  const t = await r.text();
  const m = t.indexOf("<Content><![CDATA[");
  return { status: r.status, raw: t, content: m >= 0 ? t.slice(m + 18, t.indexOf("]]>", m)) : t };
}
const textXml = (s) => `<MsgType><![CDATA[text]]></MsgType><Content><![CDATA[${s}]]></Content>`;

async function run() {
  await new Promise((r) => fakeAuth.listen(FAKE_AUTH_PORT, "127.0.0.1", r));
  await new Promise((r) => fakeAI.listen(FAKE_AI_PORT, "127.0.0.1", r));
  await new Promise((r) => fakeQyApi.listen(QYAPI_PORT, "127.0.0.1", r));
  const gzh = spawnBridge(GZH_PORT, { GZH_RATE_PER_MIN: "100000", GZH_MOMENT_TICK_MS: "300" }); // 主实例限速放开+开营销定时器
  await wait(900);
  try {
    // T0 fake 自证
    ok("T0 fake auth snapshot 200", (await (await fetch(`http://127.0.0.1:${FAKE_AUTH_PORT}/internal/gzh/snapshot`, { headers: { Authorization: "Bearer " + INTERNAL } })).json()).tenants.length === 9); // v5.9.51 +qy9 pending 行; 10/1 +nop 空人设行; 10/2 +ste1 suite 行; 10/4 +mkt1 营销行 +tpl9 代开发行; v5.9.57 +qyh 真转人工行

    // T1 验签分租户
    const ts = "1759219000";
    const g1 = await fetch(`http://127.0.0.1:${GZH_PORT}/callback?signature=${sigOf(TOK_A, ts, "x1")}&timestamp=${ts}&nonce=x1&echostr=e1`);
    ok("T1 legacy /callback=自营甲验签", (await g1.text()) === "e1");
    const g2 = await fetch(`http://127.0.0.1:${GZH_PORT}/callback/b2?signature=${sigOf(TOK_B, ts, "x2")}&timestamp=${ts}&nonce=x2&echostr=e2`);
    ok("T1b /callback/<code> 租户乙验签", (await g2.text()) === "e2");
    const g3 = await fetch(`http://127.0.0.1:${GZH_PORT}/callback/b2?signature=${sigOf(TOK_A, ts, "x3")}&timestamp=${ts}&nonce=x3&echostr=e3`);
    ok("T1c 跨租户签名 403", g3.status === 403);

    // T2 POST 租户路由 = ToUserName(权威), 签名须属该租户
    fakeMode = "ok";
    const pA = await post(GZH_PORT, TOK_A, "gh_test", textXml("甲家问题"), { from: "o1" });
    ok("T2 甲AI直答", pA.content.startsWith("AI应答[轮1]"), JSON.stringify(pA));
    const pB = await post(GZH_PORT, TOK_A, "gh_biz", textXml("越权路由测试"), { from: "o1" });
    ok("T2b 乙号+甲签名 → 403", pB.status === 403, pB.content);
    const pB2 = await post(GZH_PORT, TOK_B, "gh_biz", textXml("乙家问题"), { from: "o1" });
    ok("T2c 乙AI直答", pB2.content.startsWith("AI应答[轮1]"), pB2.content);

    // T3 system prompt 租户化 + KB 命中注入(甲) + 行业包注入(乙 industry=ecommerce)
    const callA = chatCalls[chatCalls.length - 2];
    ok("T3 甲 system=快照配置", callA.body.messages[0].content.startsWith("你是甲家客服(快照版)"), callA.body.messages[0].content.slice(0, 40));
    const callB = chatCalls[chatCalls.length - 1];
    const sysB = callB.body.messages[0].content;
    ok("T3b 乙 prompt 无甲人设", !sysB.includes("甲家客服"));
    const kbHitA = await post(GZH_PORT, TOK_A, "gh_test", textXml("甲家年卡多少钱"), { from: "oKB" });
    ok("T3c 甲租户KB命中(判据来自真件 kb_engine)", kbHitA.content.startsWith("AI应答"), kbHitA.content);
    const sysHit = chatCalls[chatCalls.length - 1].body.messages[0].content;
    ok("T3d 命中条目进 prompt", sysHit.includes("知识库命中") && sysHit.includes("甲家年卡899"), sysHit.slice(-80));
    await post(GZH_PORT, TOK_B, "gh_biz", textXml("发货多久"), { from: "oP1" });
    const sysPack = chatCalls[chatCalls.length - 1].body.messages[0].content;
    ok("T3e base_common 包条目命中", sysPack.includes("48小时内发货"), sysPack.slice(-80));
    await post(GZH_PORT, TOK_B, "gh_biz", textXml("电商专有条目"), { from: "oP2" });
    const sysInd = chatCalls[chatCalls.length - 1].body.messages[0].content;
    ok("T3f 行业包(ecommerce)命中", sysInd.includes("电商包答案"), sysInd.slice(-80));
    await post(GZH_PORT, TOK_A, "gh_test", textXml("电商专有条目"), { from: "oP3" });
    const sysNoInd = chatCalls[chatCalls.length - 1].body.messages[0].content;
    ok("T3g 甲(industry='')不吃电商包", !sysNoInd.includes("电商包答案"), sysNoInd.slice(-80));

    // T4 会话隔离: 同 openid 跨租户不串 (甲已3轮? o1 甲1轮/乙1轮)
    const iso = await post(GZH_PORT, TOK_B, "gh_biz", textXml("第二个问题"), { from: "o1" });
    ok("T4 同openid跨租户=各自会话", iso.content.startsWith("AI应答[轮2]"), iso.content);
    const isoA = await post(GZH_PORT, TOK_A, "gh_test", textXml("甲的第二问"), { from: "o1" });
    ok("T4b 甲会话独立计数", isoA.content.startsWith("AI应答[轮2]"), isoA.content);

    // T5 超时降级(甲=快照 default_fallback) 与 AI 故障/空应答
    fakeMode = "delay"; // fake 300ms > deadline 120ms
    const t5 = await post(GZH_PORT, TOK_A, "gh_test", textXml("超时测试"), { from: "oT5" });
    ok("T5 AI超时→租户兜底话术", t5.content === "甲默认兜底", t5.content);
    fakeMode = "error500";
    const t5b = await post(GZH_PORT, TOK_A, "gh_test", textXml("价格"), { from: "oT5" });
    ok("T5b AI故障→本地关键词兜底", t5b.content.includes("68"), t5b.content);
    fakeMode = "empty";
    const t5c = await post(GZH_PORT, TOK_A, "gh_test", textXml("空应答"), { from: "oT5c" });
    ok("T5c 空content视为失败→兜底", t5c.content === "甲默认兜底", t5c.content);

    // T6 到期/额度 透传租户化话术 (乙)
    fakeMode = "expired";
    const t6 = await post(GZH_PORT, TOK_B, "gh_biz", textXml("到期了吗"), { from: "oT6" });
    ok("T6 402→乙到期话术", t6.content === "乙到期话术", t6.content);
    fakeMode = "quota";
    const t6b = await post(GZH_PORT, TOK_B, "gh_biz", textXml("还有量吗"), { from: "oT6" });
    ok("T6b 429→乙额度话术", t6b.content === "乙额度话术", t6b.content);
    ok("T6c 到期/额度轮不进会话记忆", true); // 行为由 T6d 钉
    fakeMode = "ok";
    const t6d = await post(GZH_PORT, TOK_B, "gh_biz", textXml("恢复提问"), { from: "oT6" });
    ok("T6d 失败轮不入记忆(仍轮1)", t6d.content.startsWith("AI应答[轮1]"), t6d.content);

    // T7 转人工=租户词表(乙只认"店主"): 甲词"人工"在乙不触发; 乙 picurl 未配→文字降级
    const t7a = await post(GZH_PORT, TOK_B, "gh_biz", textXml("人工"), { from: "oT7" });
    ok("T7 甲词不越租户(乙走了AI)", t7a.content.startsWith("AI应答"), t7a.content);
    const t7b = await post(GZH_PORT, TOK_B, "gh_biz", textXml("找店主"), { from: "oT7" });
    ok("T7b 乙租户词命中→降级文字", t7b.content.includes("二维码正在配置"), t7b.content);

    // T8 MsgId 排重: 同租户空串 / 跨租户同号互不挡
    const dupXml = textXml("排重测试");
    const d1 = await post(GZH_PORT, TOK_A, "gh_test", dupXml, { from: "oD", msgId: 7001 });
    ok("T8 首发正常", d1.content.startsWith("AI应答"), d1.content);
    const d2 = await post(GZH_PORT, TOK_A, "gh_test", dupXml, { from: "oD", msgId: 7001 });
    ok("T8b 同租户重放=空串", d2.raw === "", d2.raw.slice(0, 60));
    const d3 = await post(GZH_PORT, TOK_B, "gh_biz", dupXml, { from: "oD", msgId: 7001 });
    ok("T8c 跨租户同MsgId不互挡", d3.content.startsWith("AI应答"), d3.content);

    // T9 事件/图片/语音 全部租户化文案
    const sub = `<xml><ToUserName><![CDATA[gh_biz]]></ToUserName><FromUserName><![CDATA[oS]]></FromUserName><MsgType><![CDATA[event]]></MsgType><Event><![CDATA[subscribe]]></Event></xml>`;
    const r9 = await fetch(`http://127.0.0.1:${GZH_PORT}/callback?signature=${sigOf(TOK_B, ts, "s9")}&timestamp=${ts}&nonce=s9`, { method: "POST", body: sub });
    ok("T9 乙关注语租户化", (await r9.text()).includes("欢迎来乙店"));
    const img = `<xml><ToUserName><![CDATA[gh_biz]]></ToUserName><FromUserName><![CDATA[oI]]></FromUserName><MsgType><![CDATA[image]]></MsgType><MsgId>8101</MsgId></xml>`;
    const r9b = await fetch(`http://127.0.0.1:${GZH_PORT}/callback?signature=${sigOf(TOK_B, ts, "i9")}&timestamp=${ts}&nonce=i9`, { method: "POST", body: img });
    ok("T9b 乙图片回执租户化", (await r9b.text()).includes("乙图片回执"));
    const vce = `<xml><ToUserName><![CDATA[gh_test]]></ToUserName><FromUserName><![CDATA[oV]]></FromUserName><MsgType><![CDATA[voice]]></MsgType><Recognition><![CDATA[你们发货多久]]></Recognition><MsgId>8102</MsgId></xml>`;
    const r9c = await fetch(`http://127.0.0.1:${GZH_PORT}/callback?signature=${sigOf(TOK_A, ts, "v9")}&timestamp=${ts}&nonce=v9`, { method: "POST", body: vce });
    ok("T9c 语音转写走AI", (await r9c.text()).includes("AI应答[轮1]"));
    const vEmpty = `<xml><ToUserName><![CDATA[gh_test]]></ToUserName><FromUserName><![CDATA[oVE]]></FromUserName><MsgType><![CDATA[voice]]></MsgType><MsgId>8103</MsgId></xml>`;
    const r9d = await fetch(`http://127.0.0.1:${GZH_PORT}/callback?signature=${sigOf(TOK_A, ts, "v9d")}&timestamp=${ts}&nonce=v9d`, { method: "POST", body: vEmpty });
    ok("T9d 无转写语音提示", (await r9d.text()).includes("没听清"));

    // T10 未知租户 403 (验签前就要挡)
    const unk = `<xml><ToUserName><![CDATA[gh_nobody]]></ToUserName><FromUserName><![CDATA[oU]]></FromUserName><MsgType><![CDATA[text]]></MsgType><Content><![CDATA[x]]></Content><MsgId>8104</MsgId></xml>`;
    const r10 = await fetch(`http://127.0.0.1:${GZH_PORT}/callback?signature=${sigOf(TOK_A, ts, "u10")}&timestamp=${ts}&nonce=u10`, { method: "POST", body: unk });
    ok("T10 未知租户 403", r10.status === 403);

    // T11 送达退款 watchdog: 独立实例(deadline 600) + fake delay 300ms + 客户端 30ms 掐线
    //   → token 在连接已断后回来 → pre-end 退款; 主实例 deadline=120 会先超时拿不到 token, 测不到这条链。
    fakeMode = "delay";
    const gzhRf = spawnBridge(16012, { GZH_AI_DEADLINE_MS: "600", GZH_RATE_PER_MIN: "100000" });
    await wait(700);
    await new Promise((resolve) => {
      const c = net.connect(16012, "127.0.0.1", () => {
        const nn = "r11" + (++msgSeq);
        const bdy = `<xml><ToUserName><![CDATA[gh_biz]]></ToUserName><FromUserName><![CDATA[oR11]]></FromUserName><MsgType><![CDATA[text]]></MsgType><Content><![CDATA[退款链路]]></Content><MsgId>8200</MsgId></xml>`;
        c.write(`POST /callback?signature=${sigOf(TOK_B, ts, nn)}&timestamp=${ts}&nonce=${nn} HTTP/1.1\r\nHost: x\r\nContent-Type: text/xml\r\nContent-Length: ${Buffer.byteLength(bdy)}\r\nConnection: close\r\n\r\n${bdy}`);
        setTimeout(() => c.destroy(), 60); // AI 还在路上就掐
      });
      c.on("error", () => {}); c.on("close", resolve);
    });
    await wait(800);
    ok("T11 掐连触发退款(带 ai 发的 quota_token)", refundLog.some((x) => /^tokQ\d+$/.test(String(x))), JSON.stringify(refundLog));
    fakeMode = "ok";
    const before = refundLog.length;
    await post(GZH_PORT, TOK_B, "gh_biz", textXml("正常送达不退款"), { from: "oR12" });
    await wait(300);
    ok("T12 正常送达不多退", refundLog.length === before, `${before}→${refundLog.length}`);
    gzhRf.kill();

    // T13 热加载: v3 快照新条目 → invalidate → 立即命中; 错误 token 401
    snapshotV = 3;
    const bad = await fetch(`http://127.0.0.1:${GZH_PORT}/internal/invalidate`, { method: "POST", headers: { Authorization: "Bearer wrong" } });
    ok("T13 invalidate 错token 401", bad.status === 401);
    const inv = await fetch(`http://127.0.0.1:${GZH_PORT}/internal/invalidate`, { method: "POST", headers: { Authorization: "Bearer " + INTERNAL } });
    ok("T13b invalidate 200", inv.status === 200 && (await inv.text()).includes("ok"));
    await wait(600);
    const t13 = await post(GZH_PORT, TOK_A, "gh_test", textXml("新条目热加载问题"), { from: "oH" });
    const sysH = chatCalls[chatCalls.length - 1].body.messages[0].content;
    ok("T13c 发布≤1s生效(新KB命中)", sysH.includes("新条目答案"), sysH.slice(-80));

    // T14 自营兜底垫: v2 快照无甲行 → env GZH_TOKEN 顶上(legacy 场景不哑)
    snapshotV = 2;
    await fetch(`http://127.0.0.1:${GZH_PORT}/internal/invalidate`, { method: "POST", headers: { Authorization: "Bearer " + INTERNAL } });
    await wait(600);
    const g14 = await fetch(`http://127.0.0.1:${GZH_PORT}/callback?signature=${sigOf(TOK_SELF_ENV, ts, "x14")}&timestamp=${ts}&nonce=x14&echostr=e14`);
    ok("T14 auth无自营行时env垫兜底(验签通过)", (await g14.text()) === "e14");
    const p14 = await post(GZH_PORT, TOK_SELF_ENV, "gh_test", textXml("兜底垫提问"), { from: "oBk" });
    const sys14 = chatCalls[chatCalls.length - 1].body.messages[0].content;
    ok("T14b 兜底垫=原硬编码人设+user_id=0", sys14.includes("由杉信息软件") && chatCalls[chatCalls.length - 1].uid === 0, sys14.slice(0, 50));
    snapshotV = 1;
    await fetch(`http://127.0.0.1:${GZH_PORT}/internal/invalidate`, { method: "POST", headers: { Authorization: "Bearer " + INTERNAL } });
    await wait(400);

    // T15 限速(独立实例 RATE=3): 第4条起走本地兜底不烧AI
    const gzhRl = spawnBridge(RL_PORT, { GZH_RATE_PER_MIN: "3" });
    await wait(700);
    const rlFrom = "oRL" + Date.now();
    const n0 = chatCalls.filter((c) => c.uid === 7).length;
    await post(RL_PORT, TOK_B, "gh_biz", textXml("限速一"), { from: rlFrom });
    await post(RL_PORT, TOK_B, "gh_biz", textXml("限速二"), { from: rlFrom });
    await post(RL_PORT, TOK_B, "gh_biz", textXml("限速三"), { from: rlFrom });
    const r15 = await post(RL_PORT, TOK_B, "gh_biz", textXml("限速四"), { from: rlFrom });
    const dn = chatCalls.filter((c) => c.uid === 7).length - n0;
    ok("T15 超限→租户兜底话术", r15.content === "乙号兜底话术", r15.content);
    ok("T15b 超限轮不烧AI(3条入账)", dn === 3, "calls+" + dn);
    gzhRl.kill();

    // T16 渠道维度(channels, 2026-09-29): gzh 桥只答含 gzh 的条目; qywx-only 只存不发
    const before16 = fs.readFileSync(LOGF, "utf8").length;
    await post(GZH_PORT, TOK_B, "gh_biz", textXml("双渠道 企微"), { from: "oCh1" });
    const sys16 = chatCalls[chatCalls.length - 1].body.messages[0].content;
    ok("T16 双渠道条目命中(prompt 含两处都答)", sys16.includes("知识库命中") && sys16.includes("两处都答"), sys16.slice(-120));
    ok("T16b 仅企微条目不入 prompt", !sys16.includes("企微专用答案"), sys16.slice(-120));
    // 不过滤时 "双渠道 企微" 会同击两条(n=2); n=1 钉死 qywx-only 条目没进池
    const hit16 = fs.readFileSync(LOGF, "utf8").slice(before16).split("\n").find((l) => l.includes("KB_HIT b2")) || "";
    ok("T16c KB_HIT n 不含仅企微条目(n=1)", hit16.includes(" n=1 "), hit16 || "无KB_HIT行");
    const t16d = await post(GZH_PORT, TOK_B, "gh_biz", textXml("企微"), { from: "oCh2" });
    const sys16d = chatCalls[chatCalls.length - 1].body.messages[0].content;
    ok("T16d 纯企微消息永不命中(qywx-only 条目永不可见)", t16d.content.startsWith("AI应答") && !sys16d.includes("企微专用答案"), t16d.content);

    // ══ QY 段 (v5.9.50 企业微信-微信客服 kf; 主实例已带 qy1 租户 kind=qywx) ══════
    fakeMode = "ok";
    // Q1 GET 接入验证(echostr 密文→明文回显) + 双向防串道
    const echoPlain = "ECHO_" + Date.now();
    {
      const ts2 = qyNow(), nonce2 = "qg1", enc = qyEncrypt(QY_AES, echoPlain, QY_CORPID);
      const g1 = await fetch(`http://127.0.0.1:${GZH_PORT}/qy/callback/qy1?msg_signature=${qySignOf(QY_MSG_TOKEN, ts2, nonce2, enc)}&timestamp=${ts2}&nonce=${nonce2}&echostr=${encodeURIComponent(enc)}`);
      ok("Q1 qy GET echostr 验签解密原样回显(纯文本)", g1.status === 200 && (await g1.text()) === echoPlain);
      const g2 = await fetch(`http://127.0.0.1:${GZH_PORT}/qy/callback/qy1?msg_signature=${"f".repeat(40)}&timestamp=${ts2}&nonce=${nonce2}&echostr=${encodeURIComponent(enc)}`);
      ok("Q1b qy GET 错 msg_signature 403", g2.status === 403);
      const g3 = await fetch(`http://127.0.0.1:${GZH_PORT}/callback/qy1?signature=${sigOf(QY_MSG_TOKEN, ts2, nonce2)}&timestamp=${ts2}&nonce=${nonce2}&echostr=x`);
      ok("Q1c 公众号 GET 拒 qywx 租户(防串道)", g3.status === 403);
      const g4 = await fetch(`http://127.0.0.1:${GZH_PORT}/qy/callback/b2?msg_signature=${qySignOf(TOK_B, ts2, nonce2, enc)}&timestamp=${ts2}&nonce=${nonce2}&echostr=${encodeURIComponent(enc)}`);
      ok("Q1d qy GET 拒 gzh 租户", g4.status === 403);
      const bd = `<xml><ToUserName><![CDATA[${QY_CORPID}]]></ToUserName><FromUserName><![CDATA[oX]]></FromUserName><MsgType><![CDATA[text]]></MsgType><Content><![CDATA[x]]></Content><MsgId>90001</MsgId></xml>`;
      const g5 = await fetch(`http://127.0.0.1:${GZH_PORT}/callback?signature=${sigOf(QY_MSG_TOKEN, ts2, nonce2)}&timestamp=${ts2}&nonce=${nonce2}`, { method: "POST", body: bd });
      ok("Q1e 公众号 POST 遇 corpid(qywx行) 403", g5.status === 403);
    }
    // Q2 客户文本端到端: 先回 success → sync(冷启动) → AI → send_msg; 含 KB 渠道闸与冷启动新鲜度闸
    qyMsgPool.push(qyTextMsg("m_old", "wm_ext_Z", "陈旧历史", 600)); // 600s 前 → 冷启动闸必须吞
    qyMsgPool.push(qyTextMsg("m_a", "wm_ext_A", "qy专属 gzh专属"));
    const q9b = qy9();
    const e2 = await qyFireEvent(GZH_PORT, "ETK2", KF_ID); // 不带 code: ToUserName=corpid 权威定位
    ok("Q2 5s内纯文本 success", e2.status === 200 && e2.text === "success" && e2.ms < 5000, JSON.stringify(e2));
    await wait(700);
    ok("Q2b sync_msg 带事件Token/limit1000/open_kfid 冷启动无cursor", qySyncCalls.length === 1 && qySyncCalls[0].token === "ETK2" && qySyncCalls[0].limit === 1000 && qySyncCalls[0].open_kfid === KF_ID && !qySyncCalls[0].cursor, JSON.stringify(qySyncCalls[0] || {}));
    ok("Q2c send_msg=touser客户+open_kfid+AI应答", qySendCalls.length === 1 && qySendCalls[0].touser === "wm_ext_A" && qySendCalls[0].open_kfid === KF_ID && qySendCalls[0].msgtype === "text" && qySendCalls[0].text.content.startsWith("AI应答"), JSON.stringify(qySendCalls[0] || {}));
    ok("Q2d 冷启动新鲜度闸: 600s前消息不重放不烧AI", qy9() - q9b === 1, "chat+" + (qy9() - q9b));
    const sysQ = chatCalls[chatCalls.length - 1].body.messages[0].content;
    ok("Q2e KB渠道闸(qywx条目进prompt/gzh-only不可见)", sysQ.includes("知识库命中") && sysQ.includes("qy库答案") && !sysQ.includes("gzh库答案"), sysQ.slice(-100));
    ok("Q2f access_token 走 auth /internal/gzh/qy_token", qyTokenHits >= 1, "hits=" + qyTokenHits);
    // Q3 cursor 持久化(debounce 2s 落盘) → 二轮带 cursor 不重放
    await wait(2400);
    let qySt = {}; try { qySt = JSON.parse(fs.readFileSync(QY_STATE_F, "utf8")); } catch {}
    ok("Q3 cursor 落 GZH_QY_STATE(code|openKfId)", qySt["qy1|" + KF_ID] === "2", JSON.stringify(qySt));
    qyMsgPool.push(qyTextMsg("m_b", "wm_ext_A", "第二问"));
    const e3 = await qyFireEvent(GZH_PORT, "ETK3", KF_ID);
    await wait(700);
    ok("Q3b 二轮 sync 带持久cursor=2 仅新消息进AI并回复", e3.text === "success" && qySyncCalls.length === 2 && qySyncCalls[1].cursor === "2" && qySendCalls.length === 2 && qySendCalls[1].text.content.includes("第二问"), JSON.stringify(qySyncCalls[1] || {}));
    // Q4 验签/解密失败路径一律 403(且绝不触发 sync)
    const e4a = await qyFireEvent(GZH_PORT, "ETK4", KF_ID, { token: "wrongToken" });
    ok("Q4 错签名 403", e4a.status === 403);
    const e4b = await qyFireEvent(GZH_PORT, "ETK4", KF_ID, { receiveid: "ww_other_corp" });
    ok("Q4b receiveid≠corpid 403", e4b.status === 403);
    const e4c = await qyFireEvent(GZH_PORT, "ETK4", KF_ID, { key: QY_AES_BAD });
    ok("Q4c 错 aes_key 解不开 403", e4c.status === 403);
    ok("Q4d 失败回调零 sync(未进业务)", qySyncCalls.length === 2, "sync=" + qySyncCalls.length);
    // Q5 命中 human_keys: 文字+人工二维码图 (10/2 老板实令「人工必发微信二维码」), 不走 AI
    const q5b = qy9();
    const q5u = qyUploadCalls.length;
    qyMsgPool.push(qyTextMsg("m_h", "wm_ext_H", "我要转人工"));
    await qyFireEvent(GZH_PORT, "ETK5", KF_ID);
    await wait(900);
    ok("Q5 human_keys→文字+二维码图 不发AI", qySendCalls.length === 4 && qySendCalls[2].touser === "wm_ext_H" && qySendCalls[2].text.content === "长按识别二维码，加客服微信直接聊～" && qySendCalls[3].touser === "wm_ext_H" && qySendCalls[3].msgtype === "image" && qySendCalls[3].image.media_id === "MID_" + (q5u + 1) && qy9() === q5b, JSON.stringify(qySendCalls.slice(2)));
    ok("Q5b 二维码上传 multipart type=image filename=kefu_qr.png", qyUploadCalls.length === q5u + 1 && qyUploadCalls[q5u].type === "image" && qyUploadCalls[q5u].hasFormFieldMedia && qyUploadCalls[q5u].filename === "kefu_qr.png", JSON.stringify(qyUploadCalls[q5u] || {}));
    // v5.9.57 Q5x 真转人工: cfg.human_servicer 配了 → human_keys 命中走状态机(1→3) 不再发二维码; 人工期 AI 禁言; 状态事件对账
    {
      qyhPool = []; // qyh 独立消息池 (不再从 qyMsgPool 切片, 防游标互踩)
      const nState = qyStateCalls.length, q5xb = qy9();
      qyhPool.push(qyTextMsg("m_ht", "wm_ext_HT", "请转人工"));
      await qyFireEvent(GZH_PORT, "ETK5x", KF_ID, { code: "qyh", corp: QY_CORPID + "h" });
      await wait(900);
      const stCall = qyStateCalls[nState];
      ok("Q5x human_keys+servicer→state/trans 1→3(带servicer)", qyStateCalls.length === nState + 1 && stCall && stCall.service_state === 3 && stCall.servicer_userid === "LiJing" && stCall.open_kfid === KF_ID && stCall.external_userid === "wm_ext_HT", JSON.stringify(stCall || {}));
      ok("Q5xb 转接话术=cfg.human_transfer_reply 不发二维码不烧AI", qy9() === q5xb && qySendCalls.some((s) => s.touser === "wm_ext_HT" && s.text && s.text.content === "马上转人工") && !qySendCalls.some((s) => s.touser === "wm_ext_HT" && s.msgtype === "image"), JSON.stringify(qySendCalls.slice(-3)));
      const nChat = chatCalls.length;
      qyhPool.push(qyTextMsg("m_hm", "wm_ext_HT", "人工接住了吗"));
      await qyFireEvent(GZH_PORT, "ETK5x2", KF_ID, { code: "qyh", corp: QY_CORPID + "h" });
      await wait(900);
      ok("Q5xc 人工期 AI 禁言(不进 chat 不回复)", chatCalls.length === nChat && !qySendCalls.some((s) => s.touser === "wm_ext_HT" && s.text && s.text.content.includes("接住了吗")), "chat+" + (chatCalls.length - nChat));
      // v5.9.58 Q5xe 员工号侧边栏 AI 草稿: 人工期客户消息进记忆(只记不回)→ 草稿口按此上下文起草,
      //   绝不发送/绝不污染记忆; 无 JWT 级鉴权走 Bearer INTERNAL_TOKEN (桥内部口)。
      {
        const mkSide = (body, tok) => fetch(`http://127.0.0.1:${GZH_PORT}/internal/qy/sidebar/draft`, { method: "POST", headers: { "Content-Type": "application/json", Authorization: "Bearer " + (tok === undefined ? INTERNAL : tok) }, body: JSON.stringify(body) });
        ok("Q5xe 草稿口错 token 401", (await mkSide({ code: "qyh", external_userid: "wm_ext_HT" }, "nope")).status === 401);
        const sb1 = await mkSide({ code: "nope", external_userid: "wm_ext_HT" });
        const sb2 = await mkSide({ code: "qyh", external_userid: "" });
        const sb3 = await mkSide({ code: "nop", external_userid: "wm_ext_HT" }); // gzh 租户不放行
        ok("Q5xf 草稿口坏code/缺客户/gzh租户 400", sb1.status === 400 && sb2.status === 400 && sb3.status === 400, sb1.status + "/" + sb2.status + "/" + sb3.status);
        const nDraftSend = qySendCalls.length, nD = chatCalls.length;
        const sd = await mkSide({ code: "qyh", external_userid: "wm_ext_HT" });
        const jd = await sd.json();
        const dcall = chatCalls[nD];
        const histHasMute = dcall && Array.isArray(dcall.body.messages) && dcall.body.messages.some((m) => m.role === "user" && String(m.content).includes("接住了吗"));
        ok("Q5xg 草稿: 按人工期客户消息起草(uid=9, 历史含禁言期消息)", sd.status === 200 && jd.success === true && typeof jd.draft === "string" && jd.draft.length > 0 && dcall && dcall.uid === 9 && histHasMute, JSON.stringify({ st: sd.status, dr: String(jd.draft || "").slice(0, 30), uid: dcall && dcall.uid, histHasMute }));
        ok("Q5xh 草稿绝不自动发送", qySendCalls.length === nDraftSend, "send+" + (qySendCalls.length - nDraftSend));
        // 草稿不污染记忆: 再打一次, 历史条数不因草稿轮增长 (对比两次请求的 messages 长度)
        const nD2 = chatCalls.length;
        await mkSide({ code: "qyh", external_userid: "wm_ext_HT" });
        const d1 = chatCalls[nD], d2 = chatCalls[nD2];
        ok("Q5xi 草稿不入会话记忆(两次历史等长)", d1 && d2 && d2.body.messages.length === d1.body.messages.length, `${d1 && d1.body.messages.length}→${d2 && d2.body.messages.length}`);
        // Q5xj 在手会话反查: servicer=LiJing 正接待 wm_ext_HT → 服务端能定位 (侧边栏客户定位权威源)
        const act = await (await fetch(`http://127.0.0.1:${GZH_PORT}/internal/qy/sidebar/active?code=qyh&servicer=LiJing`, { headers: { Authorization: "Bearer " + INTERNAL } })).json();
        ok("Q5xj 反查在手会话(servicer→external_userid)", act.success === true && act.external_userid === "wm_ext_HT" && act.open_kfid === KF_ID, JSON.stringify(act));
        const actNo = await (await fetch(`http://127.0.0.1:${GZH_PORT}/internal/qy/sidebar/active?code=qyh&servicer=SomeoneElse`, { headers: { Authorization: "Bearer " + INTERNAL } })).json();
        ok("Q5xk 非接待员反查为空(不越权)", actNo.success === true && actNo.external_userid === "", JSON.stringify(actNo));
        ok("Q5xl 反查口错 token 401", (await fetch(`http://127.0.0.1:${GZH_PORT}/internal/qy/sidebar/active?code=qyh&servicer=LiJing`, { headers: { Authorization: "Bearer nope" } })).status === 401);
      }
      // 员工 App 端旁路: 状态变化事件 3→1(转回AI) → 标记清除, 客户再发消息 AI 正常接
      const evBack = qyEventMsg("m_ev_st", "wm_ext_HT", { eventtype: "service_state_change", service_state: 1, servicer_userid: "LiJing" });
      qyhPool.push(evBack);
      await qyFireEvent(GZH_PORT, "ETK5x3", KF_ID, { code: "qyh", corp: QY_CORPID + "h" });
      await wait(900);
      const nChat2 = chatCalls.length;
      qyhPool.push(qyTextMsg("m_hb", "wm_ext_HT", "转回AI了吗"));
      await qyFireEvent(GZH_PORT, "ETK5x4", KF_ID, { code: "qyh", corp: QY_CORPID + "h" });
      await wait(900);
      ok("Q5xd state_change→1 后 AI 恢复接待", chatCalls.length === nChat2 + 1 && qySendCalls.some((s) => s.touser === "wm_ext_HT" && s.text && s.text.content.includes("转回AI")), "chat+" + (chatCalls.length - nChat2));
      qyhPool = null; // qyh 段结束, 后续测试 (Q6+) 恢复 qy1 普通视角
    }
    // Q6 send_msg 失败(errcode≠0)→ quota_token 退款(ai 退款口同 gzh 送达退款链)
    qySendFail = true;
    const rf6 = refundLog.length;
    qyMsgPool.push(qyTextMsg("m_rf", "wm_ext_R", "退款路径测试"));
    await qyFireEvent(GZH_PORT, "ETK6", KF_ID);
    await wait(1000);
    ok("Q6 send失败→refund(带quota_token且不多退)", refundLog.length === rf6 + 1 && /^tokQ\d+$/.test(String(refundLog[refundLog.length - 1])), `${rf6}→${refundLog.length} ${JSON.stringify(refundLog.slice(-2))}`);
    qySendFail = false;
    // Q7 enter_session 事件 → send_msg_on_event 欢迎语(租户 subscribe_text)
    qyMsgPool.push({ msgid: "m_enter", open_kfid: KF_ID, external_userid: "wm_ext_W", send_time: Math.floor(Date.now() / 1000), origin: 4, msgtype: "event", event: { eventtype: "enter_session", welcome_code: "WELCOME_9" } });
    await qyFireEvent(GZH_PORT, "ETK7", KF_ID);
    await wait(700);
    ok("Q7 enter_session→send_msg_on_event(code+欢迎语)", qyEvCalls.length === 1 && qyEvCalls[0].code === "WELCOME_9" && qyEvCalls[0].msgtype === "text" && qyEvCalls[0].text.content === "企微欢迎语", JSON.stringify(qyEvCalls[0] || {}));
    // Q8 非文字消息(图片) → 一次性文字引导
    qyMsgPool.push({ msgid: "m_img", open_kfid: KF_ID, external_userid: "wm_ext_I", send_time: Math.floor(Date.now() / 1000), origin: 3, msgtype: "image", image: { pic_url: "http://x/1.jpg" } });
    await qyFireEvent(GZH_PORT, "ETK8", KF_ID);
    await wait(700);
    ok("Q8 图片消息→文字引导", qySendCalls.length === 8 && qySendCalls[7].touser === "wm_ext_I" && qySendCalls[7].text.content === "请直接用文字描述您的问题~", JSON.stringify(qySendCalls[6] || {})); // v5.9.57: +2=Q5x 转接话术+AI恢复话术
    // Q9 msgid 排重: 同批/企微重发已处理 msgid 不再回复(游标之外的保险丝)
    qyMsgPool.push(qyTextMsg("m_b", "wm_ext_A", "第二问")); // 重发 Q3 已处理过的 msgid
    const q9c = qy9();
    await qyFireEvent(GZH_PORT, "ETK9", KF_ID);
    await wait(700);
    ok("Q9 msgid 排重(重发不烧AI不重复回)", qySendCalls.length === 8 && qy9() === q9c && qySyncCalls.length === 11, `send=${qySendCalls.length} sync=${qySyncCalls.length}`); // v5.9.57: send 6→8, sync 7→11 (Q5x 增量: 2 send + 4 sync)
    // ══ Q10 段 (v5.9.51 两段式自动绑定: pending 租户 GET 发现→auth 回填→严格路接管; POST pending 一律 403) ══
    // 时序自洽: 此段前快照 v1 恒含 qy9(original_id=ww-pending-*) 行; pendOriginal 仅 fake auth 侧可变。
    // Q10a POST pending → CB_PENDING 403(回 forbidden 绝不 success)
    const x10a = await qyFireEvent(GZH_PORT, "ETKX", KF_ID, { code: PEND_CODE, to: PEND_CORPID, receiveid: PEND_CORPID });
    ok("Q10a pending 租户 POST→403 且 body≠success", x10a.status === 403 && x10a.text === "forbidden", JSON.stringify(x10a));
    // Q10b 解出 receiveid 不合 corpid 正则 → 403 且绝不打 auth(不回填)
    {
      const h = qyBindHits();
      const tsx = qyNow(), ncx = "q10b", enc = qyEncrypt(QY_AES, "ECHO_BADID", PEND_BAD_CORPID);
      const g = await fetch(`http://127.0.0.1:${GZH_PORT}/qy/callback/${PEND_CODE}?msg_signature=${qySignOf(QY_MSG_TOKEN, tsx, ncx, enc)}&timestamp=${tsx}&nonce=${ncx}&echostr=${encodeURIComponent(enc)}`);
      ok("Q10b 发现 corpid 过不了格式闸→403 零 bind", g.status === 403 && qyBindHits() === h, "hits " + h + "→" + qyBindHits());
    }
    // Q10c auth bind 409(corpid 已占) → GET 403 不回填
    {
      bindMode = "conflict";
      const tsx = qyNow(), ncx = "q10c", enc = qyEncrypt(QY_AES, "ECHO_C409", PEND_CORPID);
      const g = await fetch(`http://127.0.0.1:${GZH_PORT}/qy/callback/${PEND_CODE}?msg_signature=${qySignOf(QY_MSG_TOKEN, tsx, ncx, enc)}&timestamp=${tsx}&nonce=${ncx}&echostr=${encodeURIComponent(enc)}`);
      ok("Q10c bind 409→GET 403(不回显 echostr)", g.status === 403 && (await g.text()) !== "ECHO_C409");
      bindMode = "ok";
    }
    // Q10d auth 404(不命中) → 同样 403
    {
      bind404 = true;
      const tsx = qyNow(), ncx = "q10d", enc = qyEncrypt(QY_AES, "ECHO_D404", PEND_CORPID);
      const g = await fetch(`http://127.0.0.1:${GZH_PORT}/qy/callback/${PEND_CODE}?msg_signature=${qySignOf(QY_MSG_TOKEN, tsx, ncx, enc)}&timestamp=${tsx}&nonce=${ncx}&echostr=${encodeURIComponent(enc)}`);
      ok("Q10d bind 404→GET 403", g.status === 403);
      bind404 = false;
    }
    // Q10e bind 网络拒绝 → 403(BIND_ERR 路, 不挂桥)
    {
      bindDown = "refuse";
      const tsx = qyNow(), ncx = "q10e", enc = qyEncrypt(QY_AES, "ECHO_E", PEND_CORPID);
      const g = await fetch(`http://127.0.0.1:${GZH_PORT}/qy/callback/${PEND_CODE}?msg_signature=${qySignOf(QY_MSG_TOKEN, tsx, ncx, enc)}&timestamp=${tsx}&nonce=${ncx}&echostr=${encodeURIComponent(enc)}`);
      ok("Q10e auth 网络失败→GET 403(桥存活)", g.status === 403);
      bindDown = null;
    }
    // Q10f 正链: GET pending → verifyGetAny 发现 corpid → fake auth 收 {code,corpid} → success → 回显 echostr 明文
    {
      const before = fs.readFileSync(LOGF, "utf8").length;
      const echoX = "ECHO_BIND_OK_" + Date.now();
      const tsx = qyNow(), ncx = "q10f", enc = qyEncrypt(QY_AES, echoX, PEND_CORPID);
      const g = await fetch(`http://127.0.0.1:${GZH_PORT}/qy/callback/${PEND_CODE}?msg_signature=${qySignOf(QY_MSG_TOKEN, tsx, ncx, enc)}&timestamp=${tsx}&nonce=${ncx}&echostr=${encodeURIComponent(enc)}`);
      const body = await g.text();
      const tailLog = fs.readFileSync(LOGF, "utf8").slice(before);
      ok("Q10f pending GET 全链: 200+明文回显", g.status === 200 && body === echoX, g.status + "|" + body.slice(0, 40));
      const hit = qyBindCalls[qyBindCalls.length - 1] || {};
      ok("Q10fb fake auth 收到 {code,corpid}", hit.code === PEND_CODE && hit.corpid === PEND_CORPID, JSON.stringify(hit));
      ok("Q10fc 日志 BIND_PASS 且 corpid 打码(无完整串)", tailLog.includes("[qy] BIND_PASS " + PEND_CODE) && !tailLog.includes(PEND_CORPID), tailLog.slice(-220));
      ok("Q10fd 桥侧 Bearer=INTERNAL_TOKEN(fake auth 零 401)", badAuthHits === 0, "badAuthHits=" + badAuthHits);
    }
    // Q10g 重放(快照滞后窗): auth 已回填但桥快照仍旧 → 桥仍走 pending 路 → fake 返回 already:true → 200 幂等
    {
      const h0 = qyBindHits();
      const echoR = "ECHO_REPLAY_" + Date.now();
      const tsx = qyNow(), ncx = "q10g", enc = qyEncrypt(QY_AES, echoR, PEND_CORPID);
      const g = await fetch(`http://127.0.0.1:${GZH_PORT}/qy/callback/${PEND_CODE}?msg_signature=${qySignOf(QY_MSG_TOKEN, tsx, ncx, enc)}&timestamp=${tsx}&nonce=${ncx}&echostr=${encodeURIComponent(enc)}`);
      ok("Q10g bind 重放(already:true)→GET 仍 200+明文", g.status === 200 && (await g.text()) === echoR && qyBindHits() === h0 + 1, "hits " + h0 + "→" + qyBindHits());
    }
    // Q10h invalidate 同步回填后: 严格比对路接管(不再打 bind) + POST 放行 success + 错 corpid 密文被挡
    {
      await fetch(`http://127.0.0.1:${GZH_PORT}/internal/invalidate`, { method: "POST", headers: { Authorization: "Bearer " + INTERNAL } });
      await wait(700);
      const h0 = qyBindHits();
      const echoY = "ECHO_STRICT_" + Date.now();
      const tsx = qyNow(), ncx = "q10h", enc = qyEncrypt(QY_AES, echoY, PEND_CORPID);
      const g = await fetch(`http://127.0.0.1:${GZH_PORT}/qy/callback/${PEND_CODE}?msg_signature=${qySignOf(QY_MSG_TOKEN, tsx, ncx, enc)}&timestamp=${tsx}&nonce=${ncx}&echostr=${encodeURIComponent(enc)}`);
      ok("Q10h 回填后同 GET 走严格路(零 bind 调用)→200+明文", g.status === 200 && (await g.text()) === echoY && qyBindHits() === h0, "hits " + h0 + "→" + qyBindHits());
      const xh = qyFireEvent(GZH_PORT, "", "", { to: PEND_CORPID, receiveid: PEND_CORPID }); // 空 evToken/kfId: 不触发 handleKfEvent, 零副作用
      const x = await xh;
      ok("Q10hb 回填后 POST 放行 success", x.status === 200 && x.text === "success", JSON.stringify(x));
      const enc2 = qyEncrypt(QY_AES, "ECHO_WRONG", "wwZzzOtherCorp1");
      const ts2 = qyNow();
      const g2 = await fetch(`http://127.0.0.1:${GZH_PORT}/qy/callback/${PEND_CODE}?msg_signature=${qySignOf(QY_MSG_TOKEN, ts2, "q10hc", enc2)}&timestamp=${ts2}&nonce=q10hc&echostr=${encodeURIComponent(enc2)}`);
      ok("Q10hc 回填后 receiveid≠corpid → 403(pending 特权已收回)", g2.status === 403 && qyBindHits() === h0);
    }
    // Q10i fake auth 自证(直连, 不经桥): 错 Bearer=401 / Code 不命中=404 / 重放=already:true / 错 corpid 形状=400
    {
      const badHdr = await fetch(`http://127.0.0.1:${FAKE_AUTH_PORT}/internal/gzh/qy_bind`, { method: "POST", headers: { Authorization: "Bearer nope", "Content-Type": "application/json" }, body: "{}" });
      ok("Q10i fake auth 错 Bearer→401", badHdr.status === 401);
      const miss = await fetch(`http://127.0.0.1:${FAKE_AUTH_PORT}/internal/gzh/qy_bind`, { method: "POST", headers: { Authorization: "Bearer " + INTERNAL, "Content-Type": "application/json" }, body: JSON.stringify({ code: "nope", corpid: PEND_CORPID }) });
      ok("Q10ib Code 不命中→404", miss.status === 404);
      const rp = await (await fetch(`http://127.0.0.1:${FAKE_AUTH_PORT}/internal/gzh/qy_bind`, { method: "POST", headers: { Authorization: "Bearer " + INTERNAL, "Content-Type": "application/json" }, body: JSON.stringify({ code: PEND_CODE, corpid: PEND_CORPID }) })).json();
      ok("Q10ic 重放→{success:true,already:true}", rp.success === true && rp.already === true, JSON.stringify(rp));
      const badId = await fetch(`http://127.0.0.1:${FAKE_AUTH_PORT}/internal/gzh/qy_bind`, { method: "POST", headers: { Authorization: "Bearer " + INTERNAL, "Content-Type": "application/json" }, body: JSON.stringify({ code: PEND_CODE, corpid: "notAcorpid" }) });
      ok("Q10id corpid 形状闸→400", badId.status === 400);
    }
    // ══ Q11 段 (2026-10-01 发送素材: 标记解析→白名单→上传→file/image 消息) ══
    {
      // Q11a 素材清单必须进系统提示 (AI 才能照抄文件名)
      const lastSys = chatCalls[chatCalls.length - 1].body.messages[0].content;
      ok("Q11a 素材清单进 prompt(文件名+标记格式+判定规则)", lastSys.includes("可发送资料库") && lastSys.includes("产品报价单.pdf") && lastSys.includes("[SEND_FILE:产品报价单.pdf]"), lastSys.slice(-180));
      // Q11b 要文件 → 上传 type=file + send_msg msgtype=file + 正文已剥离标记
      const nS = qySendCalls.length, nU = qyUploadCalls.length;
      qyMsgPool.push(qyTextMsg("m_media1", "wm_ext_M", "要文件"));
      await qyFireEvent(GZH_PORT, "ETK11", KF_ID);
      await wait(900);
      ok("Q11b 上传 media/upload type=file 含表单字段 media", qyUploadCalls.length === nU + 1 && qyUploadCalls[nU].type === "file" && qyUploadCalls[nU].hasFormFieldMedia, JSON.stringify(qyUploadCalls[nU] || {}));
      const midFile501 = qySendCalls[nS + 1] && qySendCalls[nS + 1].file && qySendCalls[nS + 1].file.media_id;
      ok("Q11c 正文发文字(标记已剥离) + 随后发 file 消息带 media_id", qySendCalls.length === nS + 2 && qySendCalls[nS].msgtype === "text" && qySendCalls[nS].text.content === "好嘞 这就发你" && !qySendCalls[nS].text.content.includes("SEND_FILE") && qySendCalls[nS + 1].msgtype === "file" && midFile501 === "MID_" + (nU + 1), JSON.stringify(qySendCalls.slice(nS)));
      ok("Q11d 内容从 auth /internal/gzh/media/501 现取", mediaFetchCalls.includes(501));
      // Q11e 图片标记 → type=image + msgtype=image
      const nS2 = qySendCalls.length;
      qyMsgPool.push(qyTextMsg("m_media2", "wm_ext_M", "要照片"));
      await qyFireEvent(GZH_PORT, "ETK12", KF_ID);
      await wait(900);
      ok("Q11e 图片: 上传 type=image + send_msg image", qyUploadCalls[qyUploadCalls.length - 1].type === "image" && qySendCalls.length === nS2 + 2 && qySendCalls[nS2 + 1].msgtype === "image" && qySendCalls[nS2 + 1].image.media_id, JSON.stringify(qySendCalls.slice(nS2)));
      // Q11f 幻觉文件名 → 白名单剥掉: 不传不发, 正文只留文字
      const nS3 = qySendCalls.length, nU3 = qyUploadCalls.length;
      qyMsgPool.push(qyTextMsg("m_media3", "wm_ext_M", "要瞎编"));
      await qyFireEvent(GZH_PORT, "ETK13", KF_ID);
      await wait(900);
      ok("Q11f 幻觉文件名被剥: 只发一条文字, 零上传零附件", qySendCalls.length === nS3 + 1 && qySendCalls[nS3].msgtype === "text" && qySendCalls[nS3].text.content === "好的" && qyUploadCalls.length === nU3, `send+${qySendCalls.length - nS3} up+${qyUploadCalls.length - nU3}`);
      // Q11g 三标记(2 真 1 假) → 真两个都发, 假的剥掉, 顺序保持
      const nS4 = qySendCalls.length;
      qyMsgPool.push(qyTextMsg("m_media4", "wm_ext_M", "要两个"));
      await qyFireEvent(GZH_PORT, "ETK14", KF_ID);
      await wait(1200);
      ok("Q11g 多标记: 文字1条+附件2条(假名剔除)", qySendCalls.length === nS4 + 3 && qySendCalls[nS4].msgtype === "text" && qySendCalls[nS4 + 1].msgtype === "file" && qySendCalls[nS4 + 2].msgtype === "image", JSON.stringify(qySendCalls.slice(nS4).map((x) => x.msgtype)));
      // Q11h 上传失败 → 主链不受影响 (文字已送达, 附件静默丢)
      //   缓存键含内容 md5 → 换内容即 cache miss, 保证这条真的走上传口再注入失败
      const nS5 = qySendCalls.length;
      mediaVariant = "v2";
      qyUploadFail = true;
      qyMsgPool.push(qyTextMsg("m_media5", "wm_ext_M2", "要文件"));
      await qyFireEvent(GZH_PORT, "ETK15", KF_ID);
      await wait(900);
      ok("Q11h 上传失败不砸主链: 文字照发, 无附件", qySendCalls.length === nS5 + 1 && qySendCalls[nS5].msgtype === "text" && qySendCalls[nS5].text.content === "好嘞 这就发你", `send+${qySendCalls.length - nS5}`);
      qyUploadFail = false;
      mediaVariant = "v1";
      // Q11i media_id 缓存: 同素材二次发送不重复上传
      const nU9 = qyUploadCalls.length, nS6 = qySendCalls.length;
      qyMsgPool.push(qyTextMsg("m_media6", "wm_ext_M", "要文件"));
      await qyFireEvent(GZH_PORT, "ETK16", KF_ID);
      await wait(900);
      ok("Q11i media_id 缓存命中: 二次发送零新上传", qyUploadCalls.length === nU9 && qySendCalls.length === nS6 + 2 && qySendCalls[nS6 + 1].file.media_id === midFile501, `up+${qyUploadCalls.length - nU9}`);
      // Q11j 公众号路不带素材 (channel !== qywx 不注入) — 用 gzh 客户回归验证系统提示无素材段
      qyMsgPool.push(qyTextMsg("m_media7", "wm_ext_M3", "普通问题"));
      await qyFireEvent(GZH_PORT, "ETK17", KF_ID);
      await wait(700);
      ok("Q11j 普通消息不带标记: 只发文字", qySendCalls.length === nS6 + 3 && qySendCalls[qySendCalls.length - 1].msgtype === "text", "");
    }
    // ══ Q12 段 (2026-10-01 空人设穿帮事故: 租户7 config={} → AI 对客户自称"我是GLM/Z.ai训练的大语言模型") ══
    //   桥必须回落通用客服人设 (含"绝不提及自己是 AI/大语言模型/机器人"), 而不是把空系统提示发给模型。
    {
      const r12 = await post(GZH_PORT, TOK_B, "gh_nop", textXml("空人设店 几点营业"), { from: "oNop1" });
      const sys12 = chatCalls[chatCalls.length - 1].body.messages[0].content;
      ok("Q12a 空人设租户仍能答(KB 命中)", r12.content.startsWith("AI应答"), r12.content.slice(0, 60));
      ok("Q12b 空人设回落通用客服人设(非空系统提示)", sys12.length > 30 && sys12.includes("在线客服"), sys12.slice(0, 100));
      ok("Q12c 人设含身份保密约束(绝不提及AI/大语言模型/机器人)",
        sys12.includes("绝不提及自己是 AI") && sys12.includes("大语言模型") && sys12.includes("机器人"), sys12.slice(0, 200));
      ok("Q12d 人设含不准编造+转人工指路",
        sys12.includes("只依据提供的知识库回答") && sys12.includes("人工"), sys12.slice(0, 200));
      // 自配人设的租户不被覆盖 (回归: 只有空/全空白才回落)
      const r12e = await post(GZH_PORT, TOK_B, "gh_biz", textXml("乙店营业时间"), { from: "oBiz9" });
      const sys12e = chatCalls[chatCalls.length - 1].body.messages[0].content;
      ok("Q12e 有自配人设的租户不被默认人设覆盖", sys12e.includes("你是乙商家客服。") && !sys12e.includes("绝不提及自己是 AI"), sys12e.slice(0, 60));
    }
    // ══ Q13 段 (2026-10-02 老板令「我公司的人设、知识库不要预设给每个用户」): 客户租户默认零我司信息 ══
    //   默认 fallbacks/默认兜底/过期/超额话术全中性; 自营报价兜底拆 SELF_* 只挂自营行。
    {
      fakeMode = "error500";
      const r13a = await post(GZH_PORT, TOK_B, "gh_nop", textXml("价格"), { from: "oNop2" });
      ok("Q13a 客户租户价格题=中性兜底(零我司报价/官网)",
        r13a.content.includes("价格") && !r13a.content.includes("微客AI") && !r13a.content.includes("68") && !r13a.content.includes("dingdang"), r13a.content);
      fakeMode = "empty";
      const r13b = await post(GZH_PORT, TOK_B, "gh_nop", textXml("随便聊聊"), { from: "oNop3" });
      ok("Q13b 客户租户默认兜底=中性(无官网引流)",
        r13b.content.startsWith("收到！") && !r13b.content.includes("官网") && !r13b.content.includes("dingdang"), r13b.content);
      // 自营行自带自定义兜底不被覆盖 (引用相等识别回归: 甲的 fallbacks/default_fallback 都是快照自带的)
      fakeMode = "delay";
      const r13c = await post(GZH_PORT, TOK_A, "gh_test", textXml("超时回归"), { from: "oT13" });
      ok("Q13c 自营自带default_fallback不被自营版覆盖", r13c.content === "甲默认兜底", r13c.content);
      // Q13d 线上租户1真实形状: 自营行 snapshot 不带 fallbacks 键 → normalizeTenant 注入中性默认,
      //   自营分支须用引用相等识别并换回 SELF_FALLBACKS (否则自营号价格题不再报价=回归)。
      snapshotV = 4;
      await fetch(`http://127.0.0.1:${GZH_PORT}/internal/invalidate`, { method: "POST", headers: { Authorization: "Bearer " + INTERNAL } });
      await wait(600);
      fakeMode = "error500";
      const r13d = await post(GZH_PORT, TOK_A, "gh_test", textXml("价格"), { from: "oSelf13" });
      ok("Q13d 自营行无fallbacks键→自营分支补报价版(含微客AI价格+官网)",
        r13d.content.includes("微客AI助手") && r13d.content.includes("68") && r13d.content.includes("dingdang"), r13d.content);
      snapshotV = 1;
      await fetch(`http://127.0.0.1:${GZH_PORT}/internal/invalidate`, { method: "POST", headers: { Authorization: "Bearer " + INTERNAL } });
      await wait(400);
      fakeMode = "ok";
    }
    // ══ Q14 段 (2026-10-02 服务商 suite 第三方应用通道): 指令回调 /qy/suite + 数据回调 /qy/suite/data ══
    {
      const SUITE_PORT = 16014;
      const SUITE_AES = Buffer.from(Array.from({ length: 32 }, (_, i) => (i * 11 + 7) & 0xff)).toString("base64").replace(/=+$/, "");
      const SUITE_TK = "suiteTokQ14";
      const SUITE_SID = "wwSuiteIdTest";
      const SUITE_PC = "wwProviderCorp1";
      async function suitePost(port, path2, plain, opts = {}) {
        const ts = qyNow(), nonce = "sn" + (++msgSeq);
        const enc = qyEncrypt(opts.key || SUITE_AES, plain, opts.receiveid || SUITE_SID);
        const sig = qySignOf(opts.token || SUITE_TK, ts, nonce, enc);
        const r = await fetch(`http://127.0.0.1:${port}${path2}?msg_signature=${sig}&timestamp=${ts}&nonce=${nonce}`, {
          method: "POST", body: `<xml><ToUserName><![CDATA[${opts.to || SUITE_SID}]]></ToUserName><Encrypt><![CDATA[${enc}]]></Encrypt></xml>`,
        });
        return { status: r.status, text: await r.text() };
      }
      async function suiteGet(port, path2, plain, receiveid, opts = {}) {
        const ts = qyNow(), nonce = "sg" + (++msgSeq);
        const enc = qyEncrypt(opts.key || SUITE_AES, plain, receiveid);
        const sig = qySignOf(opts.token || SUITE_TK, ts, nonce, enc);
        const r = await fetch(`http://127.0.0.1:${port}${path2}?msg_signature=${sig}&timestamp=${ts}&nonce=${nonce}&echostr=${encodeURIComponent(enc)}`);
        return { status: r.status, text: await r.text() };
      }
      // Q14m 主实例没配 suite env → 路由必须 404 (存量行为零影响自证), 在起 suite 实例前先测
      const g14m = await suiteGet(GZH_PORT, "/qy/suite", "ECHO_M", SUITE_SID);
      ok("Q14m suite 未配置=路由 404 (存量实例零影响)", g14m.status === 404, "status=" + g14m.status);
      const TPL_AES_16 = Buffer.from(Array.from({ length: 32 }, (_, i) => (i * 13 + 3) & 0xff)).toString("base64").replace(/=+$/, "");
      const TPL_TK_16 = "tplTokQ16";
      const gzhS = spawnBridge(SUITE_PORT, { GZH_SUITE_TOKEN: SUITE_TK, GZH_SUITE_AESKEY: SUITE_AES, GZH_SUITE_ID: SUITE_SID, GZH_PROVIDER_CORPID: SUITE_PC, GZH_TPL_TOKEN: TPL_TK_16, GZH_TPL_AESKEY: TPL_AES_16 });
      await wait(900);
      try {
        const g14a = await suiteGet(SUITE_PORT, "/qy/suite", "ECHO_CMD_OK", SUITE_SID);
        ok("Q14a GET 指令回调 receiveid=suiteid → 回显明文", g14a.status === 200 && g14a.text === "ECHO_CMD_OK", g14a.status + "|" + g14a.text);
        const g14b = await suiteGet(SUITE_PORT, "/qy/suite", "ECHO_CMD_PC", SUITE_PC);
        ok("Q14b GET 指令回调 receiveid=服务商corpid → 回显 (两形态都放行)", g14b.status === 200 && g14b.text === "ECHO_CMD_PC", g14b.status + "|" + g14b.text);
        const g14c = await suiteGet(SUITE_PORT, "/qy/suite", "ECHO_CMD_BAD", "wwNotWhitelisted99");
        ok("Q14c GET 指令回调 receiveid 非白名单 → 403", g14c.status === 403, "status=" + g14c.status);
        const g14d = await suiteGet(SUITE_PORT, "/qy/suite/data", "ECHO_DATA", SUITE_PC);
        ok("Q14d GET 数据回调验证 → 回显明文", g14d.status === 200 && g14d.text === "ECHO_DATA", g14d.status + "|" + g14d.text);
        const g14e = await suiteGet(SUITE_PORT, "/qy/suite", "ECHO_BADKEY", SUITE_SID, { key: QY_AES });
        ok("Q14e GET 错 AES key → 403", g14e.status === 403, "status=" + g14e.status);
        suiteEventCalls = [];
        const p14f = await suitePost(SUITE_PORT, "/qy/suite", `<xml><SuiteId><![CDATA[${SUITE_SID}]]></SuiteId><InfoType><![CDATA[suite_ticket]]></InfoType><TimeStamp>${qyNow()}</TimeStamp><SuiteTicket><![CDATA[TICKET_10MIN]]></SuiteTicket></xml>`, { receiveid: SUITE_SID });
        ok("Q14f POST 指令回调 suite_ticket → success+转发 auth",
          p14f.text === "success" && suiteEventCalls.length === 1 && suiteEventCalls[0].info_type === "suite_ticket" && suiteEventCalls[0].ticket === "TICKET_10MIN", p14f.status + "|" + JSON.stringify(suiteEventCalls[0] || {}));
        suiteEventCalls = [];
        const p14g = await suitePost(SUITE_PORT, "/qy/suite", `<xml><SuiteId><![CDATA[${SUITE_SID}]]></SuiteId><InfoType><![CDATA[create_auth]]></InfoType><TimeStamp>${qyNow()}</TimeStamp><AuthCorpId><![CDATA[${SUITE_CORPID}]]></AuthCorpId><State><![CDATA[st14abcdef]]></State><AuthCode><![CDATA[AUTHCODE_14]]></AuthCode></xml>`, { receiveid: SUITE_PC });
        ok("Q14g POST 指令回调 create_auth → corpid/state/auth_code/outer_to 全量转发",
          p14g.text === "success" && suiteEventCalls.length === 1 && suiteEventCalls[0].info_type === "create_auth" && suiteEventCalls[0].auth_corpid === SUITE_CORPID && suiteEventCalls[0].auth_code === "AUTHCODE_14" && suiteEventCalls[0].state === "st14abcdef" && suiteEventCalls[0].outer_to === SUITE_SID, JSON.stringify(suiteEventCalls[0] || {}));
        suiteEventMode = "fail";
        suiteEventCalls = [];
        const p14h = await suitePost(SUITE_PORT, "/qy/suite", `<xml><InfoType><![CDATA[suite_ticket]]></InfoType><SuiteTicket><![CDATA[T2]]></SuiteTicket></xml>`, { receiveid: SUITE_SID });
        ok("Q14h auth 502 → 桥回 502 (企微重推)", p14h.status === 502, "status=" + p14h.status);
        suiteEventMode = "ok";
        suiteEventCalls = [];
        const p14i = await suitePost(SUITE_PORT, "/qy/suite", `<xml><InfoType><![CDATA[suite_ticket]]></InfoType><SuiteTicket><![CDATA[T3]]></SuiteTicket></xml>`, { receiveid: "wwEvilCorp999" });
        ok("Q14i POST 指令回调 receiveid 非白名单 → 403 零转发", p14i.status === 403 && suiteEventCalls.length === 0, "status=" + p14i.status);
        const sendBefore = qySendCalls.length;
        qyMsgPool = [qyTextMsg("m14a", "wm_suite_user", "你好套件通道", 5)];
        const p14j = await suitePost(SUITE_PORT, "/qy/suite/data", `<xml><ToUserName><![CDATA[${SUITE_CORPID}]]></ToUserName><FromUserName><![CDATA[${SUITE_CORPID}]]></FromUserName><CreateTime>${qyNow()}</CreateTime><MsgType><![CDATA[event]]></MsgType><Event><![CDATA[kf_msg_or_event]]></Event><Token><![CDATA[EVTK14]]></Token><OpenKfId><![CDATA[${KF_ID}]]></OpenKfId></xml>`, { receiveid: SUITE_CORPID, to: SUITE_CORPID });
        await wait(1500);
        const sent14 = qySendCalls.slice(sendBefore);
        ok("Q14j POST 数据回调 kf 事件 → suite 租户全链 AI(uid11)→SEND",
          p14j.text === "success" && sent14.length === 1 && sent14[0].text.content.includes("你好套件通道") && chatCalls.some((c) => c.uid === 11), p14j.status + "|" + JSON.stringify(sent14[0] || {}).slice(0, 120));
        const p14k = await suitePost(SUITE_PORT, "/qy/suite/data", `<xml><ToUserName><![CDATA[gh_test]]></ToUserName><Encrypt>x</Encrypt></xml>`, { receiveid: SUITE_CORPID, to: "gh_test" });
        ok("Q14k 数据回调外层 ToUserName=非 suite 租户 → 403", p14k.status === 403, "status=" + p14k.status);
        const p14l = await suitePost(SUITE_PORT, "/qy/suite/data", `<xml><Event><![CDATA[kf_msg_or_event]]></Event></xml>`, { receiveid: SUITE_CORPID, to: SUITE_CORPID, key: QY_AES });
        ok("Q14l 数据回调错 key 解密 → 403", p14l.status === 403, "status=" + p14l.status);
        // ══ Q16 段 (2026-10-04 扫码授权一条龙: tpl 代开发数据回调落地) ══
        {
          const nS16 = qySendCalls.length, nC16 = () => chatCalls.filter((c) => c.uid === 13).length;
          const g16a = await suiteGet(SUITE_PORT, "/qy/tpl/data", "ECHO_TPL_DATA", TPL_CORPID, { key: TPL_AES_16, token: TPL_TK_16 });
          ok("Q16a GET /qy/tpl/data 回调验证 → 回显", g16a.status === 200 && g16a.text === "ECHO_TPL_DATA", g16a.status + "|" + g16a.text);
          suiteEventCalls = [];
          const p16b = await suitePost(SUITE_PORT, "/qy/tpl", `<xml><InfoType><![CDATA[suite_ticket]]></InfoType><SuiteTicket><![CDATA[TT16]]></SuiteTicket></xml>`, { receiveid: TPL_CORPID, key: TPL_AES_16, token: TPL_TK_16 });
          ok("Q16b POST /qy/tpl 指令(suite_ticket)仍转发 auth(source=tpl)", p16b.text === "success" && suiteEventCalls.length === 1 && suiteEventCalls[0].source === "tpl" && suiteEventCalls[0].info_type === "suite_ticket", JSON.stringify(suiteEventCalls[0] || {}));
          suiteEventCalls = [];
          const kfEv = (m) => `<xml><ToUserName><![CDATA[${TPL_CORPID}]]></ToUserName><FromUserName><![CDATA[${TPL_CORPID}]]></FromUserName><CreateTime>${qyNow()}</CreateTime><MsgType><![CDATA[event]]></MsgType><Event><![CDATA[kf_msg_or_event]]></Event><Token><![CDATA[EVTK16]]></Token><OpenKfId><![CDATA[${KF_ID}]]></OpenKfId></xml>`;
          qyMsgPool = [qyTextMsg("m16a", "wm_tpl_user", "你好代开发通道", 5)];
          const nC16a = nC16();
          const p16c = await suitePost(SUITE_PORT, "/qy/tpl", kfEv(), { receiveid: TPL_CORPID, to: TPL_CORPID, key: TPL_AES_16, token: TPL_TK_16 });
          await wait(1200);
          ok("Q16c /qy/tpl 无InfoType数据事件 → tpl租户全链 AI(uid13)→SEND",
            p16c.text === "success" && qySendCalls.length === nS16 + 1 && qySendCalls[qySendCalls.length - 1].text.content.includes("你好代开发通道") && nC16() === nC16a + 1, p16c.status + "|" + JSON.stringify(qySendCalls[qySendCalls.length - 1] || {}).slice(0, 120));
          qyMsgPool = qyMsgPool.concat([qyTextMsg("m16b", "wm_tpl_user2", "专用路事件", 5)]); // 追加不重赋: 持久游标按池下标切片, 重赋会让 cursor=1 切到空
          const nC16b = nC16();
          const p16d = await suitePost(SUITE_PORT, "/qy/tpl/data", kfEv(), { receiveid: TPL_CORPID, to: TPL_CORPID, key: TPL_AES_16, token: TPL_TK_16 });
          await wait(1200);
          ok("Q16d /qy/tpl/data 专用路 → tpl租户全链 AI→SEND",
            p16d.text === "success" && qySendCalls.length === nS16 + 2 && qySendCalls[qySendCalls.length - 1].touser === "wm_tpl_user2" && nC16() === nC16b + 1, p16d.status + "|" + JSON.stringify(qySendCalls[qySendCalls.length - 1] || {}).slice(0, 120));
          const p16e = await suitePost(SUITE_PORT, "/qy/tpl/data", kfEv(), { receiveid: TPL_CORPID, to: "wwUnknownCorp999", key: TPL_AES_16, token: TPL_TK_16 });
          ok("Q16e 数据回调 ToUserName 未知企业 → 403", p16e.status === 403, "status=" + p16e.status);
          const p16f = await suitePost(SUITE_PORT, "/qy/tpl", kfEv(), { receiveid: "wwOtherCorpId12345", to: TPL_CORPID, key: TPL_AES_16, token: TPL_TK_16 });
          ok("Q16f /qy/tpl 数据事件 receiveid≠租户corpid → 403", p16f.status === 403, "status=" + p16f.status);
        }
      } finally { gzhS.kill(); }
    }
    // ══ Q15 段 (2026-10-04 客户联系营销: 群发/朋友圈 官方合规任务, token 走 qy_external_token) ══
    {
      const mkPost = (p, body, tok) => fetch(`http://127.0.0.1:${GZH_PORT}` + p, { method: "POST", headers: { "Content-Type": "application/json", Authorization: "Bearer " + (tok == null ? INTERNAL : tok) }, body: JSON.stringify(body) });
      // Q15a 无效 token 401
      const r15a = await mkPost("/internal/qy/moment", { code: "qy1", text: "x" }, "wrong");
      ok("Q15a 营销口错 token 401", r15a.status === 401, "status=" + r15a.status);
      // Q15b 坏 code / 空 text / gzh 租户 → 400
      const r15b = await mkPost("/internal/qy/moment", { code: "nope", text: "x" });
      const r15b2 = await mkPost("/internal/qy/moment", { code: "qy1", text: "   " });
      const r15b3 = await mkPost("/internal/qy/moment", { code: "nop", text: "gzh租户不放行" });
      ok("Q15b 坏code/空text/gzh租户 400", r15b.status === 400 && r15b2.status === 400 && r15b3.status === 400, `${r15b.status}/${r15b2.status}/${r15b3.status}`);
      // Q15c 朋友圈手动口: qy1 (moment_sender=LiJing) → add_moment_task {sender_list, text}, 返回 jobid
      const r15c = await mkPost("/internal/qy/moment", { code: "qy1", text: "本周新品上线" });
      const j15c = await r15c.json();
      const mc15 = qyMomentCalls[qyMomentCalls.length - 1];
      ok("Q15c 朋友圈手动口建任务(sender_list+text)", r15c.status === 200 && j15c.success === true && String(j15c.jobid).startsWith("JOB_") && mc15 && mc15.visible_range.sender_list && mc15.visible_range.sender_list.user_list && mc15.visible_range.sender_list.user_list[0] === "LiJing" && mc15.text.content === "本周新品上线", JSON.stringify(mc15 || {}));
      // Q15d 群发手动口: add_msg_template chat_type=single + sender + external_userid 名单
      const r15d = await mkPost("/internal/qy/groupmsg", { code: "qy1", text: "老客回馈", external_userid: ["wmA", "wmB"] });
      const j15d = await r15d.json();
      const gc15 = qyGroupCalls[qyGroupCalls.length - 1];
      ok("Q15d 群发手动口(chat_type+sender+名单)", r15d.status === 200 && j15d.success === true && String(j15d.msgid).startsWith("GMSG_") && gc15 && gc15.chat_type === "single" && gc15.sender === "LiJing" && Array.isArray(gc15.external_userid) && gc15.external_userid.length === 2 && gc15.text.content === "老客回馈", JSON.stringify(gc15 || {}));
      // Q15e token 失效强刷撞上 auth 故障 → 502 JSON出口 (直打 auth 挂路; token 有缓存, 必须先 40001 逼强刷)
      qyMktFail = true;  // fake qyapi 回 40001 → 桥走 fresh 强刷
      qyExtFail = true;  // auth qy_external_token 直接掐连接
      const r15e = await mkPost("/internal/qy/moment", { code: "qy1", text: "auth挂了也要有出口" });
      qyMktFail = false;
      qyExtFail = false;
      ok("Q15e 强刷撞auth故障→502 JSON出口", r15e.status === 502, "status=" + r15e.status);
      // Q15f 定时朋友圈: mkt1 (enabled+wday=-1+hour=当前, sender=WangSell) 首个 tick 建任务, 当日 marker 只建 1 次
      const mktTexts = () => qyMomentCalls.filter((c) => c.text && c.text.content === "mkt周一文案"); // 只有调度器用 mkt 文案(轮换序0)
      await wait(1000);
      const n1 = mktTexts().length;
      await wait(900);
      const n2 = mktTexts().length;
      const m15f = mktTexts()[0];
      ok("Q15f 定时朋友圈建1次+同日去重", n1 === 1 && n2 === 1 && m15f && m15f.visible_range.sender_list && m15f.visible_range.sender_list.user_list && m15f.visible_range.sender_list.user_list[0] === "WangSell", `n1=${n1} n2=${n2} row=${JSON.stringify(m15f || {}).slice(0, 100)}`);
      // Q15g 营销口 token 与 kf token 分轨: qy_external_token 被取过且 kf 口计数不受影响
      ok("Q15g token 分轨(ext>0, 不串 kf)", qyExtTokenHits > 0, "ext=" + qyExtTokenHits);
      // Q15h 游标烧毁自愈 (10/3 真枪 95011 实锤: 官方客服后台在线烧 cursor → 桥曾永久卡死): 95011 → 弃游标重拉, 冷闸5分钟只回新消息
      qyBurnTest = true;
      qyBurnMsgs = [qyTextMsg("m_burn_old", "wm_burn_old", "旧消息不该回", 4000), qyTextMsg("m_burn_new", "wm_burn_new", "普通问题走AI", 0)];
      const mktEv = (tok) => qyFireEvent(GZH_PORT, tok, KF_ID, { code: "mkt1", receiveid: "wwMktCorp01a", to: "wwMktCorp01a" });
      const nB12 = chatCalls.filter((c) => c.uid === 12).length;
      await mktEv("ETKB1"); // 首轮: 无游标 → fake 种 BURNME
      await wait(700);
      await mktEv("ETKB2"); // 二轮: BURNME → 95011 → 弃游标重拉 → 一旧(STALE_SKIP)一新(回AI)
      await wait(1200);
      const bSends = qySendCalls.filter((s) => s.touser === "wm_burn_old" || s.touser === "wm_burn_new");
      ok("Q15h 95011弃游标重拉(旧SKIP新回AI)", qyBurnCalls.length === 1 && bSends.length === 1 && bSends[0].touser === "wm_burn_new" && chatCalls.filter((c) => c.uid === 12).length === nB12 + 1, "burn=" + JSON.stringify(qyBurnCalls) + " sends=" + JSON.stringify(bSends.map((s) => s.touser)));
      qyBurnTest = false;
      // Q15i 同租户在途锁: 并发双事件只拉一次(第二事件 SYNC_BUSY 丢弃), 回调仍双双 success
      qySyncDelayMs = 300;
      const syncBefore = qySyncCalls.length;
      const [rB1, rB2] = await Promise.all([mktEv("ETKB3"), mktEv("ETKB4")]);
      await wait(900);
      ok("Q15i 在途锁: 并发双事件单次sync+双双success", rB1.text === "success" && rB2.text === "success" && qySyncCalls.length === syncBefore + 1, `r1=${rB1.text} r2=${rB2.text} syncΔ=${qySyncCalls.length - syncBefore}`);
      qySyncDelayMs = 0;
    }
    console.log("QY 段: qy_token hits=" + qyTokenHits + " fresh=" + qyTokenFreshHits + " sync=" + qySyncCalls.length + " send=" + qySendCalls.length + " ev=" + qyEvCalls.length + " bind=" + qyBindHits() + " upload=" + qyUploadCalls.length + " suite_fwd=" + suiteEventCalls.length + " moment=" + qyMomentCalls.length + " group=" + qyGroupCalls.length + " ext_tok=" + qyExtTokenHits);
  } finally {
    gzh.kill(); fakeAuth.close(); fakeAI.close(); fakeQyApi.close();
    console.log(`\n==== ${pass} PASS / ${fail} FAIL ====`);
    console.log("---- 桥日志尾:");
    try { console.log(fs.readFileSync(LOGF, "utf8").split("\n").slice(-16).join("\n")); } catch {}
    process.exit(fail ? 1 : 0);
  }
}
run();
