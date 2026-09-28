// e2e.js — 渠道发码全链影子 E2E (在 ECS 上跑, 影子 auth:4499 / 影子 payment:4498, 同生产库, 末尾自清理)
// 前置: 两个影子进程已起, PHONE 由 argv 传入, 影子 payment 带 HUPIJIAO_QUERY_RETRY=0(网关核验=unknown→放行) + AGENT_ALLOWLIST=<PHONE>:e2e
require("dotenv").config();
const jwt = require("jsonwebtoken");
const crypto = require("crypto");
const fs = require("fs");
const http = require("http");
const mysql = require("mysql2/promise");

const AUTH = "http://127.0.0.1:4499";
const PAY = "http://127.0.0.1:4498";
const PHONE = process.argv[2];
const PASSWORD = "e2etest123";
let passed = 0, failed = 0;
function t(name, cond, extra) {
  if (cond) { passed++; console.log("  PASS", name); }
  else { failed++; console.log("  FAIL", name, extra || ""); }
}

function req(method, url, body, token) {
  return new Promise((resolve, reject) => {
    const u = new URL(url);
    const data = body ? JSON.stringify(body) : null;
    const r = http.request(
      { host: u.hostname, port: u.port, path: u.pathname + u.search, method, timeout: 20000,
        headers: { "Content-Type": "application/json",
          ...(token ? { Authorization: "Bearer " + token } : {}),
          ...(data ? { "Content-Length": Buffer.byteLength(data) } : {}) } },
      (res) => { let b = ""; res.on("data", (c) => (b += c)); res.on("end", () => resolve({ status: res.statusCode, body: b })); }
    );
    r.on("error", reject);
    r.on("timeout", () => { r.destroy(new Error("req timeout")); });
    if (data) r.write(data);
    r.end();
  });
}
const j = (r) => JSON.parse(r.body);

function hupiSign(params, appKey) {
  const sorted = Object.keys(params)
    .filter((k) => k !== "hash" && k !== "sign" && params[k] !== undefined && params[k] !== "")
    .sort();
  return crypto.createHash("md5").update(sorted.map((k) => k + "=" + params[k]).join("&") + appKey).digest("hex");
}
function signedNotify(tradeNo, totalFee) {
  const p = { status: "OD", trade_order_id: tradeNo, total_fee: totalFee,
    time: Math.floor(Date.now() / 1000).toString(), nonce_str: crypto.randomBytes(12).toString("hex") };
  p.hash = hupiSign(p, process.env.HUPIJIAO_APP_KEY);
  return new URLSearchParams(p).toString();
}
function postNotify(tradeNo, totalFee) {
  return new Promise((resolve, reject) => {
    const data = signedNotify(tradeNo, totalFee);
    const r = http.request({ host: "127.0.0.1", port: 4498, path: "/api/payment/notify", method: "POST", timeout: 30000,
      headers: { "Content-Type": "application/x-www-form-urlencoded", "Content-Length": Buffer.byteLength(data) } },
      (res) => { let b = ""; res.on("data", (c) => (b += c)); res.on("end", () => resolve(b)); });
    r.on("error", reject);
    r.on("timeout", () => { r.destroy(new Error("notify timeout")); });
    r.write(data);
    r.end();
  });
}

(async () => {
  const conn = await mysql.createConnection({
    host: process.env.MYSQL_HOST || "127.0.0.1",
    port: parseInt(process.env.MYSQL_PORT || "3306", 10),
    user: process.env.MYSQL_USER || "weikeai_license_user",
    password: process.env.MYSQL_PASSWORD,
    database: process.env.MYSQL_DATABASE || "weikeai_license",
  });
  let token = "";
  const cleanup = [];

  console.log("== 1. 注册测试用户 (影子 auth, SMS_DEV_MODE) ==");
  await req("POST", AUTH + "/api/auth/send-sms", { phone: PHONE, purpose: "register" });
  await new Promise((r) => setTimeout(r, 500));
  const log = fs.existsSync("/tmp/e2e-auth.log") ? fs.readFileSync("/tmp/e2e-auth.log", "utf8") : "";
  const codes = [...log.matchAll(/code=(\d{4,8})/g)];
  const smsCode = codes.length ? codes[codes.length - 1][1] : "";
  t("抓到短信码", smsCode.length >= 4, "log=" + log.slice(-200));
  const reg = j(await req("POST", AUTH + "/api/auth/register", { phone: PHONE, smsCode, password: PASSWORD }));
  t("注册成功", reg.code === 0 && reg.token, JSON.stringify(reg).slice(0, 120));
  token = reg.token;
  const uid = reg.user ? reg.user.id : 0;
  cleanup.push(() => conn.query("DELETE FROM ActivationCodes WHERE SourceOrderNo LIKE 'AGENT-20260928%' AND BatchNote='agent:e2e'"));
  cleanup.push(() => conn.query("DELETE FROM Orders WHERE Hwid = ?", ["uid:" + uid]));
  cleanup.push(() => conn.query("DELETE FROM AgentOrders WHERE UserId = ?", [uid]));
  cleanup.push(() => conn.query("DELETE FROM Users WHERE Id = ?", [uid]));

  console.log("== 2. 白名单 + 价目 ==");
  const info = j(await req("GET", PAY + "/api/payment/agent/info", null, token));
  t("is_agent=true tag=e2e", info.data && info.data.is_agent === true && info.data.tag === "e2e");
  t("价目 9 档且月卡拿货 15", info.data.skus.length === 9 && info.data.skus.find((s) => s.id === "std_monthly").agent_price === 15);

  console.log("== 3. 下单 (真虎皮椒, 不支付) ==");
  const ord = j(await req("POST", PAY + "/api/payment/agent/order", { plan: "std_monthly", qty: 2 }, token));
  t("下单成功 ¥30", ord.code === 0 && ord.data.amount === 30 && ord.data.trade_no.startsWith("AGENT-"), JSON.stringify(ord).slice(0, 160));
  t("二维码 data URL 直出", /^data:image/.test(ord.data.url_qrcode || ""), (ord.data.url_qrcode || "").slice(0, 40));
  const tn1 = ord.data.trade_no;
  let [rows] = await conn.query("SELECT Status, Amount, Qty, Plan, AgentTag FROM AgentOrders WHERE TradeNo = ?", [tn1]);
  t("采购单 PENDING ¥30×2", rows[0] && rows[0].Status === "PENDING" && parseFloat(rows[0].Amount) === 30 && rows[0].Qty === 2);

  console.log("== 4. 签名回调 → 自动发码 ==");
  const n1 = await postNotify(tn1, "30.00");
  t("回调应答 success", n1.trim() === "success", n1);
  [rows] = await conn.query("SELECT Status FROM AgentOrders WHERE TradeNo = ?", [tn1]);
  t("采购单 PAID", rows[0] && rows[0].Status === "PAID");
  [rows] = await conn.query("SELECT Code, Plan, Status, BatchNote, SourceOrderNo FROM ActivationCodes WHERE SourceOrderNo = ? ORDER BY Id", [tn1]);
  t("自动出 2 张 UNUSED 码", rows.length === 2 && rows.every((r) => r.Status === "UNUSED"), "n=" + rows.length);
  t("码归属 BatchNote=agent:e2e", rows.length === 2 && rows.every((r) => r.BatchNote === "agent:e2e"));

  console.log("== 5. 幂等: 同一回调重放 ==");
  const n2 = await postNotify(tn1, "30.00");
  t("重放应答 success", n2.trim() === "success", n2);
  [rows] = await conn.query("SELECT COUNT(*) n FROM ActivationCodes WHERE SourceOrderNo = ?", [tn1]);
  t("码仍是 2 张(没多发)", rows[0].n === 2, "n=" + rows[0].n);

  console.log("== 6. 金额篡改拒付 ==");
  const ord2 = j(await req("POST", PAY + "/api/payment/agent/order", { plan: "std_yearly", qty: 1 }, token));
  const tn2 = ord2.data.trade_no;
  const n3 = await postNotify(tn2, "999.00");
  t("篡改金额应答 fail", n3.trim() === "fail", n3);
  [rows] = await conn.query("SELECT Status FROM AgentOrders WHERE TradeNo = ?", [tn2]);
  t("篡改单仍 PENDING", rows[0] && rows[0].Status === "PENDING");
  [rows] = await conn.query("SELECT COUNT(*) n FROM ActivationCodes WHERE SourceOrderNo = ?", [tn2]);
  t("篡改单 0 张码", rows[0].n === 0);
  const n4 = await postNotify(tn2, "90.00");
  t("正确金额重发 success(网关重试场景)", n4.trim() === "success", n4);
  [rows] = await conn.query("SELECT COUNT(*) n FROM ActivationCodes WHERE SourceOrderNo = ?", [tn2]);
  t("补发后 1 张码", rows[0].n === 1);

  console.log("== 7. 兑换链 ==");
  const [cds] = await conn.query("SELECT Code FROM ActivationCodes WHERE SourceOrderNo = ? ORDER BY Id", [tn1]);
  const [cdY] = await conn.query("SELECT Code FROM ActivationCodes WHERE SourceOrderNo = ? ORDER BY Id", [tn2]);
  const r1 = j(await req("POST", PAY + "/api/payment/redeem", { code: cds[0].Code }, token));
  t("兑换月卡成功", r1.code === 0 && r1.data.plan === "std_monthly", JSON.stringify(r1).slice(0, 120));
  const r1b = j(await req("POST", PAY + "/api/payment/redeem", { code: cds[0].Code }, token));
  t("同码再兑被拒(已被使用)", r1b.code === 400 && /已被使用/.test(r1b.message), JSON.stringify(r1b));
  const licExp = new Date(r1.data.expires_at).getTime();
  t("月卡到期 ≈ 现在+30天", Math.abs(licExp - (Date.now() + 30 * 86400000)) < 6 * 3600000, "exp=" + r1.data.expires_at);
  const r2 = j(await req("POST", PAY + "/api/payment/redeem", { code: cdY[0].Code }, token));
  t("年卡兑换成功(月转年 buyup)", r2.code === 0 && r2.data.plan === "std_yearly", JSON.stringify(r2).slice(0, 120));
  const yExp = new Date(r2.data.expires_at).getTime();
  t("年卡=月卡到期日顺延365天", Math.abs(yExp - (licExp + 365 * 86400000)) < 3600000, "exp=" + r2.data.expires_at);
  [rows] = await conn.query("SELECT COUNT(*) n FROM Orders WHERE Hwid = ? AND Amount = 0 AND Status = 'PAID'", ["uid:" + uid]);
  t("2 张 0 元兑换单落库", rows[0].n === 2, "n=" + rows[0].n);

  console.log("== 7b. R2-P1-C1 回归: 降级被拒退码后同码重兑必须走通 (修复前=LocalTradeNo 唯一键撞死, 砖码) ==");
  // 时序: 第 7 步用户已升 std_yearly → 兑 cds[1] (std_monthly 码) 必走"降级被拒退码"路径
  const r3 = await req("POST", PAY + "/api/payment/redeem", { code: cds[1].Code }, token);
  t("降级被拒 400 (年卡用户兑月卡码)", r3.status === 400 && /低于你当前套餐/.test(r3.body), r3.status + " " + r3.body.slice(0, 120));
  const r3b = await req("POST", PAY + "/api/payment/redeem", { code: cds[1].Code }, token);
  t("同码重兑仍是 400 降级拒 (修复前此处=500 ER_DUP_ENTRY 码永久变砖)", r3b.status === 400 && /低于你当前套餐/.test(r3b.body), r3b.status + " " + r3b.body.slice(0, 120));
  const [cd1b] = await conn.query("SELECT Status FROM ActivationCodes WHERE Code = ?", [cds[1].Code]);
  t("两次退码后码仍 UNUSED (未消耗)", cd1b[0] && cd1b[0].Status === "UNUSED", JSON.stringify(cd1b));
  const [voidRows] = await conn.query("SELECT COUNT(*) n FROM Orders WHERE Hwid = ? AND LocalTradeNo LIKE '%-VOID-%'", ["uid:" + uid]);
  t("退码行带 VOID 后缀落库(审计可查)", voidRows[0].n === 2, "n=" + voidRows[0].n);

  console.log("== 8. 兑换限流 ==");
  let got429 = false;
  for (let i = 0; i < 8; i++) {
    const rr = await req("POST", PAY + "/api/payment/redeem", { code: "ZZZZZZZZZZZZZZZZ" }, token);
    if (rr.status === 429) { got429 = true; break; }
  }
  t("10 分钟 10 次后 429", got429);

  console.log("== 9. 清理 ==");
  for (const fn of cleanup) await fn();
  const [left] = await conn.query("SELECT COUNT(*) n FROM AgentOrders WHERE UserId = ?", [uid]);
  const [leftC] = await conn.query("SELECT COUNT(*) n FROM ActivationCodes WHERE BatchNote='agent:e2e'");
  t("测试数据清零", left[0].n === 0 && leftC[0].n === 0);

  await conn.end();
  console.log(`\n结果: ${passed} 过 / ${failed} 败`);
  process.exit(failed ? 1 : 0);
})().catch((e) => { console.error("E2E ERROR:", e.message); process.exit(2); });
