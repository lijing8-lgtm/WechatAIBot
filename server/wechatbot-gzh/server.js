// wechatbot-gzh P0 (2026-09-30): 公众号消息管道验证 —— 收发+验签+排重+被动回复, 不接AI
const http = require("http");
const crypto = require("crypto");
const fs = require("fs");

const PORT = parseInt(process.env.GZH_PORT || "6010", 10);
const TOKEN = process.env.GZH_TOKEN;
if (!TOKEN) { console.error("[gzh] GZH_TOKEN missing"); process.exit(1); }
const LOG = process.env.GZH_LOG || "/var/log/wechatbot-gzh.log";
function log(s) { fs.appendFileSync(LOG, new Date().toISOString() + " " + s + "\n"); }

const seen = new Map();
function dup(id) {
  const now = Date.now();
  for (const [k, v] of seen) if (now - v > 15 * 60 * 1000) seen.delete(k);
  if (seen.has(id)) return true;
  seen.set(id, now);
  return false;
}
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
  return "<xml><ToUserName><![CDATA[" + from + "]]></ToUserName><FromUserName><![CDATA[" + to + "]]></FromUserName>"
    + "<CreateTime>" + Math.floor(Date.now() / 1000) + "</CreateTime><MsgType><![CDATA[text]]></MsgType>"
    + "<Content><![CDATA[" + content + "]]></Content></xml>";
}

http.createServer((req, res) => {
  const u = new URL(req.url, "http://gzh");
  if (u.pathname !== "/callback" && u.pathname !== "/health") { res.statusCode = 404; res.end(); return; }
  if (u.pathname === "/health") { res.end("ok"); return; }
  if (req.method === "GET") {
    const q = u.searchParams;
    if (checkSig(q.get("signature"), q.get("timestamp"), q.get("nonce"))) {
      log("CHECK_PASS");
      res.end(q.get("echostr") || "");
    } else { log("CHECK_FAIL sig=" + q.get("signature")); res.statusCode = 403; res.end("forbidden"); }
    return;
  }
  if (req.method === "POST") {
    const q = u.searchParams;
    let body = "";
    req.on("data", c => { body += c; if (body.length > 200000) { res.statusCode = 413; res.end(); req.destroy(); } });
    req.on("end", () => {
      try {
        if (!checkSig(q.get("signature"), q.get("timestamp"), q.get("nonce"))) {
          log("POST_SIG_FAIL"); res.statusCode = 403; res.end("forbidden"); return;
        }
        const msgType = pick(body, "MsgType");
        const msgId = pick(body, "MsgId") || "";
        const from = pick(body, "FromUserName") || "";
        const to = pick(body, "ToUserName") || "";
        const fromMask = from.slice(0, 6) + "***";
        log("MSG type=" + msgType + " id=" + msgId + " from=" + fromMask);
        if (msgId && dup(msgId)) { log("DUP id=" + msgId); res.end(""); return; }
        if (msgType === "text") {
          const content = (pick(body, "Content") || "").slice(0, 200);
          log("TEXT " + fromMask + ": " + content.slice(0, 60));
          res.end(textReply(from, to, "【管道验证】已收到：" + content + " ——微客AI公众号桥 P0 OK"));
        } else if (msgType === "event") {
          const ev = pick(body, "Event") || "";
          log("EVENT " + ev + " from=" + fromMask);
          if (ev === "subscribe") res.end(textReply(from, to, "欢迎！微客AI公众号管道已接通（P0 验证消息）"));
          else res.end("");
        } else if (msgType === "image") {
          res.end(textReply(from, to, "【管道验证】图片消息已收到（P0 阶段仅文本走 AI 链路）"));
        } else { res.end(""); }
      } catch (e) { log("ERR " + e.message); res.end(""); }
    });
    return;
  }
  res.statusCode = 405; res.end();
}).listen(PORT, "127.0.0.1", () => log("START port=" + PORT));
