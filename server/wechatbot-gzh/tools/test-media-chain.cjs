// 真枪: 租户7 发送素材链 (snapshot→KB池→media hint→/api/gzh/chat→标记提取)
// 复刻桥 askAI 路径, 在 ECS 上跑: node /tmp/test-media-chain.cjs
const http = require("http");
const fs = require("fs");
const IT = process.env.IT;
const AUTH = "http://127.0.0.1:4460";
const AI = { host: "127.0.0.1", port: 6000, path: "/api/gzh/chat" };

function get(url, token) {
  return new Promise((resolve, reject) => {
    http.get(url, { headers: { Authorization: "Bearer " + token } }, (rs) => {
      let b = ""; rs.on("data", (c) => (b += c)); rs.on("end", () => resolve({ status: rs.statusCode, body: b }));
    }).on("error", reject);
  });
}
function post(body) {
  return new Promise((resolve, reject) => {
    const data = JSON.stringify(body);
    const req = http.request({ ...AI, method: "POST", headers: { "Content-Type": "application/json", Authorization: "Bearer " + IT, "Content-Length": Buffer.byteLength(data) } }, (rs) => {
      let b = ""; rs.on("data", (c) => (b += c)); rs.on("end", () => resolve({ status: rs.statusCode, body: b }));
    });
    req.on("error", reject); req.end(data);
  });
}
function splitMediaRefs(raw, media) {
  const allow = new Map((media || []).map((m) => [m.filename, m]));
  const refs = [];
  const stripped = String(raw || "").replace(/\[SEND_FILE:([^\]\n]+)\]/g, (_a, name) => {
    const hit = allow.get(String(name).trim());
    if (hit && refs.every((r) => r.filename !== hit.filename)) refs.push(hit);
    return "";
  }).replace(/[ \t]+\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim();
  return { stripped: stripped || String(raw || "").trim(), refs };
}

(async () => {
  const snap = JSON.parse((await get(AUTH + "/internal/gzh/snapshot", IT)).body);
  const t = snap.tenants.find((x) => x.code === "q4ktcgtb");
  if (!t) throw new Error("tenant7 not in snapshot");
  console.log("media:", JSON.stringify(t.media));

  const q = process.argv[2] || "把报价单发我一份";
  const pool = t.kb.filter((e) => String(e.channels || "gzh").split(",").includes("qywx"));
  let sys = t.config.system_prompt;
  // 精确复刻桥 media hint 模板 (server.js L307-318) — 模板两边一致铁律
  if (Array.isArray(t.media) && t.media.length) {
    const ex = t.media[0];
    sys += "\n\n[可发送资料库, 客户索要资料时按需发送, 只允许发送下面列出的文件]:\n" +
      t.media.map((m) => "- " + m.filename + (m.kb_q ? ": " + m.kb_q : "") + " → [SEND_FILE:" + m.filename + "]").join("\n") +
      "\n[发送判定 — 每条客户消息都必须先过这一步, 与回复长短无关]:\n" +
      "第一步: 客户有没有开口要资料? 算「要」的: 提到资料名/文件名 (如\"报价单\"), 或说\"发我一份\"\"发个XX\"\"把XX发来\"\"给我一份\"。\n" +
      "不算「要」的: 只是问价格、问产品、问功能、闲聊 → 只用文字回复, 绝不追加任何标记 (防骚扰铁律, 不能违反)。\n" +
      "第二步: 判定=「要」→ 回复末尾必须追加对应标记: 先换行, 标记单独占一行, 把清单里那个方括号串原样照抄 (一字不改)。\n" +
      "只说\"好嘞这就发你\"却不带标记 = 任务失败 = 骗客户, 绝不允许。标记是回复的一部分, 不是可选项。\n" +
      "判定只看上面清单的文件名: 客户要的与任一文件名相同或明显指同一份 → 直接发, 不要反问, 不要被知识库内容带偏。\n" +
      "客户要的资料清单里没有 → 回复: 目前没有这份资料, 我让人补上。不追加标记, 绝不编造文件名。\n" +
      "示例: 客户说\"把" + ex.filename + "发我一份\" → 你的回复形如 (第一行说法可以自然变化, 第二行标记必须原样照抄):\n好嘞 这就发你\n[SEND_FILE:" + ex.filename + "]";
  }
  const r = await post({ user_id: t.user_id, openid: "oMediaChainTest", messages: [{ role: "system", content: sys }, { role: "user", content: q }], max_tokens: 220 });
  console.log("http", r.status);
  const j = JSON.parse(r.body);
  console.log("RAW:", JSON.stringify(j.content));
  const parsed = splitMediaRefs(j.content, t.media);
  console.log("TEXT:", JSON.stringify(parsed.stripped));
  console.log("REFS:", JSON.stringify(parsed.refs.map((x) => ({ id: x.id, filename: x.filename, kind: x.kind }))));
  if (/SEND_FILE/.test(parsed.stripped)) console.log("!! 标记未剥净");
})().catch((e) => { console.error("FAIL", e.message); process.exit(1); });
