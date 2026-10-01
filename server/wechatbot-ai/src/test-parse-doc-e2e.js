// test-parse-doc-e2e.js — /internal/gzh/parse-doc 端到端自测 (2026-10-01)
//   注入假 upstream (拦 axios) + 真 quota 账 (隔离的 QUOTA_STATE_PATH) + 真 doc_parse,
//   起一个真 HTTP 端口跑: 成功扣 5 / 失败退 5 / 余额不足 429 不扣 / 非环回 403 / 坏文件 400 不扣。
//   跑法: node src/test-parse-doc-e2e.js
const assert = require("assert");
const http = require("http");
const fs = require("fs");
const os = require("os");
const path = require("path");

/* ---- 隔离环境 (必须在 require server.js 之前) ---- */
const TMP = fs.mkdtempSync(path.join(os.tmpdir(), "parsedoc-"));
process.env.PORT = "6101";
process.env.JWT_SECRET = "itest-secret";
process.env.QUOTA_STATE_PATH = path.join(TMP, "quota_state.json");
process.env.INTERNAL_TOKEN = "itest-internal";
process.env.AUTH_URL = "http://127.0.0.1:4460";
process.env.DASHSCOPE_KEYS = "k1";
process.env.DASHSCOPE_KEYS_CIPHER = "";
process.env.DASHSCOPE_KEY_PASS = "";
process.env.UPSTREAM_MODEL = "qwen-test";

/* ---- 拦 axios: license 查询 + 上游 chat 全部由本进程假扮 ---- */
let UPSTREAM_MODE = "ok";     // ok | fail | badjson
let licenseActive = true;
// 账期锚点: 与生产同口径 —— license.activated_at 即 anchor, 所有 peek/deduct 必须用同一个值,
//   否则 peek(NaN) 会按自然月重算账期键, 与 deduct 的购买日键打架 → 误判"跨账期"清零 (本测试第一版踩到)
const FIXED_ISO = new Date(Date.now() - 3 * 86400000).toISOString();
const ANCHOR = Date.parse(FIXED_ISO);
const axios = require("axios");
const realAxiosGet = axios.get;
axios.get = async function (url, opts) {
  if (String(url).includes("/internal/gzh/license/")) {
    const uid = Number(String(url).split("/").pop());
    return {
      status: 200,
      data: licenseActive
        ? { plan: "std_monthly", active: true, activated_at: FIXED_ISO }
        : { plan: "std_monthly", active: false, reason: "inactive" },
      _uid: uid,
    };
  }
  return realAxiosGet.call(this, url, opts);
};
axios.post = async function (url, body, opts) {
  if (String(url).includes("dashscope") || String(url).includes("chat/completions")) {
    if (UPSTREAM_MODE === "fail") throw new Error("upstream down");
    const content = UPSTREAM_MODE === "badjson"
      ? "抱歉我无法整理"
      : JSON.stringify([
          { q: "怎么收费", a: "标准版 68 元每月", keywords: "价格,收费" },
          { q: "能退货吗", a: "7 天无理由退货", keywords: "退货" },
        ]);
    return { status: 200, data: { choices: [{ message: { content } }] } };
  }
  return { status: 200, data: {} };
};

/* ---- 起服务 ---- */
const srv = require(path.join(__dirname, "server.js"));
const PORT = 6101;
function req(method, p, body, headers) {
  return new Promise((resolve, reject) => {
    const data = body ? JSON.stringify(body) : null;
    const r = http.request(
      { host: "127.0.0.1", port: PORT, path: p, method, headers: Object.assign({ "Content-Type": "application/json" }, headers || {}) },
      (res) => {
        let out = "";
        res.on("data", (c) => (out += c));
        res.on("end", () => resolve({ status: res.statusCode, text: out }));
      }
    );
    r.on("error", reject);
    if (data) r.write(data);
    r.end();
  });
}
const H = { Authorization: "Bearer itest-internal" };
let fail = 0;
function ok(cond, msg) {
  console.log((cond ? "  PASS " : "  FAIL ") + msg);
  if (!cond) fail++;
}
const quota = require(path.join(__dirname, "quota.js"));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/* ---- 夹具: 一份真 xlsx (store zip 手写) ---- */
const zlib = require("zlib");
function crc32(buf) { let c, crc = 0xffffffff; for (let i = 0; i < buf.length; i++) { c = (crc ^ buf[i]) & 0xff; for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1)); crc = (crc >>> 8) ^ c; } return (crc ^ 0xffffffff) >>> 0; }
function makeZip(entries) {
  const parts = [], central = []; let off = 0;
  for (const [name, content] of entries) {
    const data = Buffer.isBuffer(content) ? content : Buffer.from(content, "utf8");
    const nameB = Buffer.from(name, "utf8");
    const crc = crc32(data);
    const lh = Buffer.alloc(30);
    lh.writeUInt32LE(0x04034b50, 0); lh.writeUInt16LE(20, 4); lh.writeUInt16LE(0, 6); lh.writeUInt16LE(0, 8);
    lh.writeUInt32LE(crc, 14); lh.writeUInt32LE(data.length, 18); lh.writeUInt32LE(data.length, 22);
    lh.writeUInt16LE(nameB.length, 26);
    parts.push(lh, nameB, data);
    const ch = Buffer.alloc(46);
    ch.writeUInt32LE(0x02014b50, 0); ch.writeUInt16LE(20, 4); ch.writeUInt16LE(20, 6); ch.writeUInt16LE(0, 8); ch.writeUInt16LE(0, 10);
    ch.writeUInt32LE(crc, 16); ch.writeUInt32LE(data.length, 20); ch.writeUInt32LE(data.length, 24);
    ch.writeUInt16LE(nameB.length, 28); ch.writeUInt32LE(off, 42);
    central.push(ch, nameB);
    off += lh.length + nameB.length + data.length;
  }
  const cd = Buffer.concat(central);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0); eocd.writeUInt16LE(entries.length, 8); eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(cd.length, 12); eocd.writeUInt32LE(off, 16);
  return Buffer.concat([...parts, cd, eocd]);
}
const XLSX = makeZip([
  ["xl/sharedStrings.xml", `<sst><si><t>问题</t></si></sst>`],
  ["xl/worksheets/sheet1.xml", `<worksheet><sheetData><row><c t="s"><v>0</v></c><c t="inlineStr"><is><t>怎么收费</t></is></c></row></sheetData></worksheet>`],
]);

(async function () {
  await sleep(400); // 等端口起来
  const UID = 777;

  // 0) 非环回 → 403 (本机测试即环回, 只能测 token 闸; 测 401)
  let r = await req("POST", "/internal/gzh/parse-doc", { user_id: UID, filename: "a.xlsx", content_b64: XLSX.toString("base64") }, {});
  ok(r.status === 401, "无 token → 401 (实际 " + r.status + ")");

  // 1) 成功: 扣 5 条, 返回条目
  r = await req("POST", "/internal/gzh/parse-doc", { user_id: UID, filename: "价目表.xlsx", content_b64: XLSX.toString("base64") }, H);
  ok(r.status === 200, "成功解析 200 (实际 " + r.status + " " + r.text.slice(0, 120) + ")");
  const j = JSON.parse(r.text);
  ok(j.success === true && Array.isArray(j.entries) && j.entries.length === 2, "返回 2 条 Q&A");
  ok(j.entries[0].q === "怎么收费" && j.entries[0].keywords === "价格,收费", "条目字段完整: " + JSON.stringify(j.entries[0]));
  ok(j.quota && j.quota.deducted === 5, "扣费标记 deducted=5: " + JSON.stringify(j.quota.deducted));
  const info1 = quota.peek(UID, "std_monthly", true, ANCHOR);
  ok(info1.month_used === 5, "云端账 month_used=5 (实际 " + info1.month_used + ")");

  // 2) 上游失败: 必须退 5 条 (解析没产出 = 不扣)
  UPSTREAM_MODE = "fail";
  r = await req("POST", "/internal/gzh/parse-doc", { user_id: UID, filename: "b.xlsx", content_b64: XLSX.toString("base64") }, H);
  ok(r.status === 502, "上游失败 → 502 (实际 " + r.status + ")");
  const info2 = quota.peek(UID, "std_monthly", true, ANCHOR);
  ok(info2.month_used === 5, "失败后 month_used 仍=5 (退回, 实际 " + info2.month_used + ")");

  // 3) 模型输出非 JSON: 同样退 5
  UPSTREAM_MODE = "badjson";
  r = await req("POST", "/internal/gzh/parse-doc", { user_id: UID, filename: "c.xlsx", content_b64: XLSX.toString("base64") }, H);
  ok(r.status === 502, "模型乱输出 → 502 (实际 " + r.status + ")");
  const info3 = quota.peek(UID, "std_monthly", true, ANCHOR);
  ok(info3.month_used === 5, "乱输出后 month_used 仍=5 (实际 " + info3.month_used + ")");
  UPSTREAM_MODE = "ok";

  // 7) 到期客户: 402 不扣 (用独立 uid — ai 对 license 有 60s 缓存, 同 uid 翻不动态)
  licenseActive = false;
  const UID2 = 778;
  const before402 = quota.peek(UID2, "std_monthly", true, ANCHOR).month_used;
  r = await req("POST", "/internal/gzh/parse-doc", { user_id: UID2, filename: "e.xlsx", content_b64: XLSX.toString("base64") }, H);
  ok(r.status === 402, "到期客户 → 402 (实际 " + r.status + ")");
  ok(quota.peek(UID2, "std_monthly", true, ANCHOR).month_used === before402, "402 不扣费");
  licenseActive = true;

  // 4) 额度不足: 先耗到只剩 3 条 → 429 且不扣
  //    std_monthly = 2800; 直接连解析 559 次太慢 → 用 deduct 直接压账到边缘
  quota.deduct(UID, "std_monthly", true, ANCHOR, 2792);
  const infoEdge = quota.peek(UID, "std_monthly", true, ANCHOR);
  ok(infoEdge.month_used === 2797, "压账到 2797/2800 (剩 3)");
  r = await req("POST", "/internal/gzh/parse-doc", { user_id: UID, filename: "d.xlsx", content_b64: XLSX.toString("base64") }, H);
  ok(r.status === 429, "余额不足 → 429 (实际 " + r.status + " " + r.text.slice(0, 100) + ")");
  const j429 = JSON.parse(r.text);
  ok(String(j429.message || "").includes("5 条"), "429 文案说明需要 5 条: " + j429.message);
  const info4 = quota.peek(UID, "std_monthly", true, ANCHOR);
  ok(info4.month_used === 2797, "429 时不扣 (实际 " + info4.month_used + ")");

  // 5) 坏文件 (非 zip 的 .xlsx): 400 且不扣 (先抽文本后扣费)
  const before = quota.peek(UID, "std_monthly", true, ANCHOR).month_used;
  r = await req("POST", "/internal/gzh/parse-doc", { user_id: UID, filename: "fake.xlsx", content_b64: Buffer.from("not a zip").toString("base64") }, H);
  ok(r.status === 400, "坏文件 → 400 (实际 " + r.status + ")");
  ok(quota.peek(UID, "std_monthly", true, ANCHOR).month_used === before, "坏文件不扣费");

  // 6) 不支持扩展: 400
  r = await req("POST", "/internal/gzh/parse-doc", { user_id: UID, filename: "virus.exe", content_b64: Buffer.from("MZ").toString("base64") }, H);
  ok(r.status === 400, "不支持的扩展 → 400 (实际 " + r.status + ")");

  // (旧位置 7 已上移 — license 闸先于额度闸, 必须在压账之前测)

  // 8) uid=0 自营: 不扣费
  r = await req("POST", "/internal/gzh/parse-doc", { user_id: 0, filename: "self.xlsx", content_b64: XLSX.toString("base64") }, H);
  ok(r.status === 200, "自营 uid=0 放行 (实际 " + r.status + ")");
  ok(JSON.parse(r.text).quota.deducted === 0, "自营不扣费");

  console.log(fail === 0 ? "\nE2E ALL PASS" : "\nE2E FAILURES: " + fail);
  process.exit(fail ? 1 : 0);
})().catch((e) => { console.log("CRASH:", e.stack || e); process.exit(2); });
