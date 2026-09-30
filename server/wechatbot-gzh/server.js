// wechatbot-gzh (2026-09-30 P1): 公众号消息桥 —— AI 直答 + 4.2s 硬超时 + 关键词兜底 + openid 会话记忆
//   订阅号(未认证)形态: custom/send 无权限, 只有 5 秒被动回复一次出结果 →
//   AI 必须在窗口内返回; 超时/上游故障绝不放任消息石沉大海, 降级本地兜底话术 (100%必回铁律公众号版)。
const http = require("http");
const https = require("https");
const crypto = require("crypto");
const fs = require("fs");

const PORT = parseInt(process.env.GZH_PORT || "6010", 10);
const TOKEN = process.env.GZH_TOKEN;
if (!TOKEN) { console.error("[gzh] GZH_TOKEN missing"); process.exit(1); }
const LOG = process.env.GZH_LOG || "/var/log/wechatbot-gzh.log";
const AI_URL = process.env.GZH_AI_URL || "http://127.0.0.1:6000/internal/chat";
const AI_TOKEN = process.env.GZH_AI_TOKEN || "";
const AI_DEADLINE_MS = parseInt(process.env.GZH_AI_DEADLINE_MS || "4200", 10);
// P0 兼容: GZH_AI_DISABLED=1 时跳过 AI 直回管道验证话术 (部署冒烟用)
const AI_DISABLED = process.env.GZH_AI_DISABLED === "1";
// 转人工二维码链路 (可选): 配齐 APPID+SECRET+客服图 才启用"人工→回二维码图", 缺任何一环自动降级文字引导
const WX_APPID = process.env.GZH_APPID || "";
const WX_SECRET = process.env.GZH_APPSECRET || "";
const KEFU_IMG_PATH = process.env.GZH_KEFU_IMG || "";

function log(s) { fs.appendFileSync(LOG, new Date().toISOString() + " " + s + "\n"); }

// ── 产品知识库 (事实全部来自 9/29 统一口径官网文案+台账; 名单外一律不编, 引导官网/人工) ──
const SYSTEM_PROMPT = [
  "你是「由杉信息软件」微信公众号的AI客服，帮商家解答自家三款软件。",
  "【微客AI助手】桌面AI自动回复软件（Windows 10/11）。7×24小时自动回复客户消息，客户感知不到机器人。",
  "核心能力：上传价目表(PDF/Word/图片)AI拆成可追溯报价卡，错价拦截；知识库/商品资料学习；6大行业话术套包(电商/本地店/上门服务/B2B/教育/房产等)；客户发产品图直接看懂秒答；语音消息听懂直接聊(可用店主音色语音回复)；快递单号自动查轨迹；学习库与发送库分离防内部资料外流；数据全存自己电脑，云端只做授权/支付/推理不留存经营数据。",
  "定价：试用0元7天全功能；月卡68元、季卡168元、年卡488元起（按规模分档年卡低至5折），量不够可加购加油包。",
  "下载：官网 dingdang.asia 微客AI下载页。",
  "【叮咚小宝】电商多平台AI客服（Windows）。千牛/淘宝天猫、拼多多、京东、闲鱼、快手、微信小店、抖音等主流电商客服台自动接待：买家消息AI秒回，商品资料（图片+文案）自动学习，Excel知识库导入，需人工的场景有转人工面板。版本3.6.x持续更新。",
  "【智检卫士】电商合规检测工具（Windows 5.2.x）。批量检测淘宝/天猫商品的标题、主图、详情图里的违规词/极限词/广告法风险词，OCR识别图片文字，出检测报告，上架前扫雷防违规扣分。官网 shaicheck.asia。",
  "三款都是装在商家自己电脑上使用的桌面软件。价格只有上面写了的才能说（微客AI：月卡68/季卡168/年卡488起/试用0元7天）；叮咚小宝、智检卫士的价格名单里没有，一律不要编，引导官网或回复「人工」报价。",
  "回答规则：",
  "- 中文，口语化，先给结论，总字数控制在120字内。",
  "- 只根据上面事实回答，不编造功能与价格；拿不准就说官网或回复「人工」。",
  "- 绝不提及自己是AI模型/大语言模型，你就是公众号客服助手。",
  "- 涉及退款、投诉、故障、合作代理 → 引导回复「人工」。",
].join("\n");

// ── 兜底话术 (AI 超时/故障时; 也作关键词直答) ────────────────────────────────
// 注意: 裸"客服"二字太宽(功能提问常含它, 9/30 实测误杀), 不进兜底/人工组; 转人工触发见 HUMAN_KEYS
const FALLBACKS = [
  { keys: ["投诉", "退款", "退货", "故障", "坏了", "用不了"],
    reply: "好的，已记录您的问题，客服会在工作时间跟进（官网 dingdang.asia 也可联系我们）。" },
  { keys: ["价格", "多少钱", "收费", "费用", "定价", "月卡", "季卡", "年卡"],
    reply: "微客AI助手：试用0元7天全功能；月卡68元、季卡168元、年卡488元起（按规模分档，年卡低至5折），可加购加油包。详情见官网 dingdang.asia" },
  { keys: ["下载", "官网", "购买", "试用", "体验", "注册"],
    reply: "官网 dingdang.asia 可免费下载，试用0元7天全功能。" },
  { keys: ["功能", "是什么", "能干什么", "干嘛的", "介绍", "微信回复", "自动回复", "外挂", "封号"],
    reply: "微客AI助手是微信客服AI自动回复工具：电脑装好后AI学习你的知识库和商品资料，客户消息自动秒回，敏感场景转人工。合规拟人形态，不涉及协议外挂。详情官网 dingdang.asia" },
  { keys: ["代理", "加盟", "合作", "渠道"],
    reply: "渠道合作欢迎！回复「人工」留下联系方式，或直接到官网 dingdang.asia 洽谈。" },
];
const DEFAULT_FALLBACK = "收到！这里是「由杉信息软件」，微客AI助手等产品信息见官网 dingdang.asia，回复「人工」可转客服。";
function localAnswer(text) {
  for (const f of FALLBACKS) if (f.keys.some(k => text.includes(k))) return f.reply;
  return null;
}

// ── 会话记忆: openid -> messages(不含system), TTL 30min, 滑窗8条 ──────────────
const SESSION_TTL_MS = 30 * 60 * 1000, SESSION_WINDOW = 8, SESSION_MAX = 2000;
const sessions = new Map();
function getSession(openid) {
  const now = Date.now();
  for (const [k, v] of sessions) if (now - v.ts > SESSION_TTL_MS) sessions.delete(k);
  let s = sessions.get(openid);
  if (!s) { s = { msgs: [], ts: now }; sessions.set(openid, s); }
  if (sessions.size > SESSION_MAX) {
    for (const k of [...sessions.keys()].slice(0, SESSION_MAX >> 1)) if (k !== openid) sessions.delete(k);
  }
  s.ts = now;
  return s;
}
function pushMsg(s, role, content) {
  s.msgs.push({ role, content });
  if (s.msgs.length > SESSION_WINDOW) s.msgs = s.msgs.slice(-SESSION_WINDOW);
}

// ── XML 解析: indexOf 版 (heredoc/传输链路会剥正则反斜杠, 9/30 踩坑, 勿改回正则) ──
function pick(xml, tag) {
  const open = "<" + tag + ">";
  const close = "</" + tag + ">";
  const i = xml.indexOf(open);
  if (i < 0) return null;
  const j = xml.indexOf(close, i);
  let v = xml.slice(i + open.length, j < 0 ? xml.length : j);
  if (v.startsWith("<![CDATA[")) v = v.slice(9, v.lastIndexOf("]]>"));
  return v.trim();
}
function checkSig(signature, timestamp, nonce) {
  const arr = [TOKEN, timestamp || "", nonce || ""].sort();
  return crypto.createHash("sha1").update(arr.join(""), "utf8").digest("hex") === signature;
}
function textReply(from, to, content) {
  const safe = String(content).replace("]]>", "]]&gt;").slice(0, 600);
  return "<xml><ToUserName><![CDATA[" + from + "]]></ToUserName><FromUserName><![CDATA[" + to + "]]></FromUserName>"
    + "<CreateTime>" + Math.floor(Date.now() / 1000) + "</CreateTime><MsgType><![CDATA[text]]></MsgType>"
    + "<Content><![CDATA[" + safe + "]]></Content></xml>";
}
function imageReply(from, to, mediaId) {
  return "<xml><ToUserName><![CDATA[" + from + "]]></ToUserName><FromUserName><![CDATA[" + to + "]]></FromUserName>"
    + "<CreateTime>" + Math.floor(Date.now() / 1000) + "</CreateTime><MsgType><![CDATA[image]]></MsgType>"
    + "<Image><MediaId><![CDATA[" + mediaId + "]]></MediaId></Image></xml>";
}
// 图文被动回复: 素材库图片的 CDN 永久链接当封面, 打开即大图长按识别(未认证号拿不到 media_id 的正解, 9/30 实查)
function newsReply(from, to, title, desc, picUrl, url) {
  const x = (s) => String(s).replace("]]>", "]]&gt;");
  return "<xml><ToUserName><![CDATA[" + x(from) + "]]></ToUserName><FromUserName><![CDATA[" + x(to) + "]]></FromUserName>"
    + "<CreateTime>" + Math.floor(Date.now() / 1000) + "</CreateTime><MsgType><![CDATA[news]]></MsgType><ArticleCount>1</ArticleCount><Articles><item>"
    + "<Title><![CDATA[" + x(title) + "]]></Title><Description><![CDATA[" + x(desc) + "]]></Description>"
    + "<PicUrl><![CDATA[" + x(picUrl) + "]]></PicUrl><Url><![CDATA[" + x(url) + "]]></Url>"
    + "</item></Articles></xml>";
}
// 转人工触发组: 优先于 AI。有二维码图链→图文卡片; 没有则文字引导
const HUMAN_KEYS = ["人工", "转人工", "客服微信", "加微信", "找客服", "真人"];
const KEFU_PICURL = process.env.GZH_KEFU_PICURL || "";
const KEFU_URL = process.env.GZH_KEFU_URL || ""; // 点击卡片打开的页面 (可指原图直链)
function humanReply(from, to) {
  if (KEFU_PICURL) return newsReply(from, to, "人工客服微信二维码", "点开图片长按识别，加客服微信直接聊", KEFU_PICURL, KEFU_URL || KEFU_PICURL);
  if (kefuMediaId) return imageReply(from, to, kefuMediaId);
  return textReply(from, to, "客服二维码正在配置中，急事可先到官网 dingdang.asia 联系我们，或稍后回复「人工」再试一次。");
}

// ── 微信 API (转人工二维码用): token 缓存 + 临时素材上传, 全部核心 https.request ──
function httpsJson(url) {
  return new Promise((resolve, reject) => {
    https.get(url, { timeout: 3000 }, (res) => {
      let b = ""; res.on("data", c => b += c);
      res.on("end", () => { try { resolve(JSON.parse(b)); } catch (e) { reject(e); } });
    }).on("error", reject).on("timeout", function () { this.destroy(new Error("wx_api_timeout")); });
  });
}
function wxUploadImage(filePath, token) {
  return new Promise((resolve, reject) => {
    const buf = fs.readFileSync(filePath);
    const boundary = "gzhbd" + Date.now();
    const head = Buffer.from("--" + boundary + "\r\nContent-Disposition: form-data; name=\"media\"; filename=\"kefu.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n");
    const tail = Buffer.from("\r\n--" + boundary + "--\r\n");
    const body = Buffer.concat([head, buf, tail]);
    const req = https.request(
      "https://api.weixin.qq.com/cgi-bin/media/upload?access_token=" + encodeURIComponent(token) + "&type=image",
      { method: "POST", timeout: 5000, headers: { "Content-Type": "multipart/form-data; boundary=" + boundary, "Content-Length": body.length } },
      (res) => { let b = ""; res.on("data", c => b += c); res.on("end", () => { try { resolve(JSON.parse(b)); } catch (e) { reject(e); } }); }
    );
    req.on("error", reject).on("timeout", () => req.destroy(new Error("upload_timeout")));
    req.end(body);
  });
}
let _wxToken = { v: "", exp: 0 };
let kefuMediaId = "";
async function refreshKefuMedia() {
  if (!WX_APPID || !WX_SECRET || !KEFU_IMG_PATH || !fs.existsSync(KEFU_IMG_PATH)) return;
  try {
    if (!_wxToken.v || Date.now() > _wxToken.exp) {
      const t = await httpsJson("https://api.weixin.qq.com/cgi-bin/token?grant_type=client_credential&appid=" + WX_APPID + "&secret=" + WX_SECRET);
      if (!t.access_token) { log("WX_TOKEN_FAIL " + JSON.stringify(t).slice(0, 120)); return; } // 常见: 40164 IP不在白名单
      _wxToken = { v: t.access_token, exp: Date.now() + (t.expires_in - 600) * 1000 };
    }
    const up = await wxUploadImage(KEFU_IMG_PATH, _wxToken.v);
    if (up.media_id) { kefuMediaId = up.media_id; log("KEFU_MEDIA_OK " + kefuMediaId.slice(0, 10) + "***"); }
    else { log("KEFU_UPLOAD_FAIL " + JSON.stringify(up).slice(0, 120)); if (up.errcode === 40164) _wxToken.v = ""; }
  } catch (e) { log("KEFU_REFRESH_ERR " + String(e.message).slice(0, 100)); }
}
// 临时素材 3 天过期: 启动一次 + 每 24h 续一次; 拉不到就文字降级
if (WX_APPID && WX_SECRET && KEFU_IMG_PATH) {
  refreshKefuMedia();
  setInterval(refreshKefuMedia, 24 * 3600 * 1000).unref();
}

// ── AI 调用: 用核心 http.request, 不能用全局 fetch —
//   Node18+ 的 undici 按 fetch 标准拦截 blocked ports, 6000=X11 在名单里 → TypeError:bad port (9/30 线上实锤)。
//   硬超时 = socket timeout; 任何失败返回 null 交给兜底。
function httpPostJson(url, headers, payload, timeoutMs) {
  return new Promise((resolve, reject) => {
    const u = new URL(url);
    const data = JSON.stringify(payload);
    const req = http.request(
      { hostname: u.hostname, port: u.port || 80, path: u.pathname + u.search, method: "POST",
        headers: Object.assign({ "Content-Type": "application/json", "Content-Length": Buffer.byteLength(data) }, headers),
        timeout: timeoutMs },
      (res) => {
        let body = "";
        res.on("data", (c) => (body += c));
        res.on("end", () => resolve({ status: res.statusCode, body }));
      }
    );
    req.on("error", reject);
    req.on("timeout", () => { req.destroy(new Error("gzh_ai_timeout_" + timeoutMs + "ms")); });
    req.end(data);
  });
}

async function askAI(openid, text) {
  if (AI_DISABLED || !AI_TOKEN) return null;
  const s = getSession(openid);
  pushMsg(s, "user", text);
  const messages = [{ role: "system", content: SYSTEM_PROMPT }].concat(s.msgs);
  const t0 = Date.now();
  try {
    const r = await httpPostJson(
      AI_URL,
      { Authorization: "Bearer " + AI_TOKEN },
      { messages, max_tokens: 220, temperature: 0.7 },
      AI_DEADLINE_MS
    );
    const cost = Date.now() - t0;
    let j = {};
    try { j = JSON.parse(r.body); } catch {}
    if (r.status !== 200 || !j.success || !j.content) {
      log(`AI_FAIL http=${r.status} cost=${cost}ms err=${String(j.error || "").slice(0, 80)}`);
      s.msgs.pop(); // 失败轮不进记忆
      return null;
    }
    log(`AI_OK cost=${cost}ms len=${j.content.length}`);
    pushMsg(s, "assistant", j.content);
    return j.content;
  } catch (e) {
    log(`AI_ERR cost=${Date.now() - t0}ms ${(e.name + ":" + e.message).slice(0, 120)}`);
    s.msgs.pop();
    return null;
  }
}

const seen = new Map();
function seenDup(id) {
  const now = Date.now();
  for (const [k, v] of seen) if (now - v > 15 * 60 * 1000) seen.delete(k);
  if (seen.has(id)) return true;
  seen.set(id, now);
  return false;
}

const server = http.createServer((req, res) => {
  const u = new URL(req.url, "http://gzh");
  if (u.pathname === "/health") { res.end("ok"); return; }
  if (u.pathname !== "/callback") { res.statusCode = 404; res.end(); return; }
  if (req.method === "GET") {
    const q = u.searchParams;
    if (checkSig(q.get("signature"), q.get("timestamp"), q.get("nonce"))) {
      log("CHECK_PASS");
      res.end(q.get("echostr") || "");
    } else { log("CHECK_FAIL sig=" + q.get("signature")); res.statusCode = 403; res.end("forbidden"); }
    return;
  }
  if (req.method !== "POST") { res.statusCode = 405; res.end(); return; }
  const q = u.searchParams;
  let body = "";
  req.on("data", c => { body += c; if (body.length > 200000) { res.statusCode = 413; res.end(); req.destroy(); } });
  req.on("end", async () => {
    try {
      if (!checkSig(q.get("signature"), q.get("timestamp"), q.get("nonce"))) {
        log("POST_SIG_FAIL"); res.statusCode = 403; res.end("forbidden"); return;
      }
      const msgType = pick(body, "MsgType");
      const msgId = pick(body, "MsgId") || "";
      const from = pick(body, "FromUserName") || "";
      const to = pick(body, "ToUserName") || "";
      const fromMask = from.slice(0, 6) + "***";
      if (msgId && seenDup(msgId)) { log("DUP id=" + msgId); res.end(""); return; }
      log("MSG type=" + msgType + " id=" + msgId + " from=" + fromMask);
      if (msgType === "text") {
        const content = (pick(body, "Content") || "").slice(0, 500);
        log("TEXT " + fromMask + ": " + content.slice(0, 60));
        if (HUMAN_KEYS.some(k => content.includes(k))) return res.end(humanReply(from, to));
        const answer = (await askAI(from, content)) || localAnswer(content) || DEFAULT_FALLBACK;
        res.end(textReply(from, to, answer));
      } else if (msgType === "voice") {
        const rec = (pick(body, "Recognition") || "").slice(0, 500);
        log(`VOICE ${fromMask} rec_len=${rec.length}`);
        if (!rec) return res.end(textReply(from, to, "没听清呢，麻烦用文字再说一下～"));
        if (HUMAN_KEYS.some(k => rec.includes(k))) return res.end(humanReply(from, to));
        const answer = (await askAI(from, rec)) || localAnswer(rec) || DEFAULT_FALLBACK;
        res.end(textReply(from, to, answer));
      } else if (msgType === "event") {
        const ev = pick(body, "Event") || "";
        log("EVENT " + ev + " from=" + fromMask);
        if (ev === "subscribe") res.end(textReply(from, to, "欢迎了解由杉信息软件～微客AI助手（微信客服AI自动回复）试用0元7天全功能，想问什么直接发文字，回复「人工」转客服。"));
        else res.end("");
      } else if (msgType === "image") {
        res.end(textReply(from, to, "图片收到啦～目前先用文字把问题说清楚，我能更快帮到您（回复「人工」可转客服）。"));
      } else { res.end(""); }
    } catch (e) { log("ERR " + e.message); res.end(""); }
  });
});

server.listen(PORT, "127.0.0.1", () => log("START port=" + PORT + " ai=" + (AI_DISABLED ? "disabled" : AI_URL)));
