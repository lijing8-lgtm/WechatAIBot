// wechatbot-gzh (2026-09-30 P1): 公众号消息桥 —— AI 直答 + 4.2s 硬超时 + 关键词兜底 + openid 会话记忆
//   订阅号(未认证)形态: custom/send 无权限, 只有 5 秒被动回复一次出结果 →
//   AI 必须在窗口内返回; 超时/上游故障绝不放任消息石沉大海, 降级本地兜底话术 (100%必回铁律公众号版)。
const http = require("http");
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

function log(s) { fs.appendFileSync(LOG, new Date().toISOString() + " " + s + "\n"); }

// ── 产品事实 (9/29 定价口径: 计费 68/238/488 系) ────────────────────────────
const SYSTEM_PROMPT = [
  "你是「由杉信息软件」微信公众号的AI客服。公司产品：",
  "1) 微客AI助手：微信客服AI自动回复工具，Windows电脑版，读屏+输入法拟人直出，支持知识库问答、商品资料学习、试用到期提醒。定价：试用0元7天全功能；月卡68元、季卡168元、年卡488元起（按团队规模分档，年卡低至5折），消息量不够可买加油包。",
  "2) 叮咚小宝：淘宝/千牛/闲鱼等7平台电商AI客服。",
  "3) 智检卫士：电商图片违规词检测。",
  "官网：dingdang.asia（下载与详情），微客AI下载页在官网内。",
  "回答规则：",
  "- 中文，口语化，先给结论，总字数控制在120字内。",
  "- 不编造功能与价格；拿不准就引导去官网或回复「人工」。",
  "- 绝不提及自己是AI模型/大语言模型，你就是公众号客服助手。",
  "- 涉及退款、投诉、故障、合作代理 → 引导回复「人工」。",
].join("\n");

// ── 兜底话术 (AI 超时/故障时; 也作关键词直答) ────────────────────────────────
const FALLBACKS = [
  { keys: ["人工", "客服", "投诉", "退款", "退货", "故障", "坏了"],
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

// ── AI 调用: 用核心 http.request, **不能**用全局 fetch —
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
        const answer = (await askAI(from, content)) || localAnswer(content) || DEFAULT_FALLBACK;
        res.end(textReply(from, to, answer));
      } else if (msgType === "voice") {
        const rec = (pick(body, "Recognition") || "").slice(0, 500);
        log(`VOICE ${fromMask} rec_len=${rec.length}`);
        if (!rec) return res.end(textReply(from, to, "没听清呢，麻烦用文字再说一下～"));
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
