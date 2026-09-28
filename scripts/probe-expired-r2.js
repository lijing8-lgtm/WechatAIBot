// R2-P1-C2 前后对照探针 (在 ECS 上跑): 找一个过期的 pro/unl 账号, 签短期 JWT 打 weather/express。
//   修复前预期: 200 (plan 字符串闸拦不住过期账号 = 漏洞存在)
//   修复后预期: 402 {"error":"license_expired"} (到期硬停生效)
// 顺带查已砖的 REDEEM 行 (R2-P1-C1 的存量数据)。secret/token 只留在 ECS, 输出仅状态码与脱敏信息。
const fs = require("fs");
const http = require("http");
const mysql = require("/opt/wechatbot-payment/node_modules/mysql2/promise");
const jwt = require("/opt/wechatbot-payment/node_modules/jsonwebtoken");

function envGet(file, k) {
  const m = fs.readFileSync(file, "utf8").match(new RegExp("^" + k + "=(.*)$", "m"));
  return m ? m[1].trim() : "";
}

(async () => {
  const conn = await mysql.createConnection({
    host: envGet("/opt/wechatbot-payment/.env", "MYSQL_HOST") || "127.0.0.1",
    port: Number(envGet("/opt/wechatbot-payment/.env", "MYSQL_PORT") || 3306),
    user: envGet("/opt/wechatbot-payment/.env", "MYSQL_USER"),
    password: envGet("/opt/wechatbot-payment/.env", "MYSQL_PASSWORD"),
    database: envGet("/opt/wechatbot-payment/.env", "MYSQL_DATABASE"),
  });

  // 存量砖码行 (只读)
  const [brick] = await conn.query(
    "SELECT Id, Status, CreatedAt FROM Orders WHERE LocalTradeNo LIKE 'REDEEM-%' AND LocalTradeNo NOT LIKE '%-VOID-%' AND Status IN ('FAILED','PENDING') ORDER BY Id DESC LIMIT 10");
  const [redeemStats] = await conn.query(
    "SELECT Status, COUNT(*) c FROM Orders WHERE LocalTradeNo LIKE 'REDEEM-%' GROUP BY Status");
  console.log("REDEEM_STATS=" + JSON.stringify(redeemStats));
  console.log("BRICKED_ROWS=" + JSON.stringify(brick));

  // 过期 pro/unl 账号
  const [rows] = await conn.query(
    "SELECT l.UserId, l.Plan, l.ExpiresAt FROM Licenses l WHERE l.Revoked=0 AND l.ExpiresAt < NOW() AND (l.Plan LIKE '%pro%' OR l.Plan LIKE '%unl%') ORDER BY l.ExpiresAt DESC LIMIT 1");
  await conn.end();
  if (!rows.length) { console.log("NO_EXPIRED_PRO_ACCOUNT (对照实验做不了, 只验部署健康)"); return; }
  const u = rows[0];
  console.log("EXPIRED_USER user_id=" + u.UserId + " plan=" + u.Plan + " expired_at=" + new Date(u.ExpiresAt).toISOString());

  const token = jwt.sign(
    { user_id: u.UserId, sub: String(u.UserId) },
    envGet("/opt/wechatbot-ai/.env", "JWT_SECRET"),
    { expiresIn: "10m" });

  const call = (path, body) => new Promise((resolve) => {
    const data = JSON.stringify(body);
    const r = http.request(
      { host: "127.0.0.1", port: 6000, path, method: "POST", timeout: 15000,
        headers: { "Content-Type": "application/json", Authorization: "Bearer " + token,
          "Content-Length": Buffer.byteLength(data) } },
      (res) => { let b = ""; res.on("data", (c) => (b += c)); res.on("end", () => resolve({ status: res.statusCode, body: b.slice(0, 160) })); });
    r.on("error", (e) => resolve({ status: 0, body: e.message }));
    r.write(data); r.end();
  });

  const w = await call("/api/weather/query", { city: "上海", offset: 0 });
  console.log("WEATHER(过期pro) status=" + w.status + " body=" + w.body);
  const e = await call("/api/express/query", { number: "12345678901234" });
  console.log("EXPRESS(过期pro) status=" + e.status + " body=" + e.body);

  // 不误伤验证: 活跃 pro/unl 账号打 weather 必须 200 (修复只拦过期的, 不拦在费的)
  const [act] = await mysql.createConnection({
    host: envGet("/opt/wechatbot-payment/.env", "MYSQL_HOST") || "127.0.0.1",
    port: Number(envGet("/opt/wechatbot-payment/.env", "MYSQL_PORT") || 3306),
    user: envGet("/opt/wechatbot-payment/.env", "MYSQL_USER"),
    password: envGet("/opt/wechatbot-payment/.env", "MYSQL_PASSWORD"),
    database: envGet("/opt/wechatbot-payment/.env", "MYSQL_DATABASE"),
  }).then(async (c) => {
    const [r] = await c.query(
      "SELECT l.UserId, l.Plan, l.ExpiresAt FROM Licenses l WHERE l.Revoked=0 AND l.ExpiresAt > NOW() AND (l.Plan LIKE '%pro%' OR l.Plan LIKE '%unl%') ORDER BY l.ExpiresAt DESC LIMIT 1");
    await c.end();
    return r;
  });
  if (act.length) {
    const a = act[0];
    console.log("ACTIVE_USER user_id=" + a.UserId + " plan=" + a.Plan + " expires=" + new Date(a.ExpiresAt).toISOString());
    const t2 = jwt.sign({ user_id: a.UserId, sub: String(a.UserId) },
      envGet("/opt/wechatbot-ai/.env", "JWT_SECRET"), { expiresIn: "10m" });
    const w2 = await new Promise((resolve) => {
      const data = JSON.stringify({ city: "上海", offset: 0 });
      const r = http.request(
        { host: "127.0.0.1", port: 6000, path: "/api/weather/query", method: "POST", timeout: 15000,
          headers: { "Content-Type": "application/json", Authorization: "Bearer " + t2,
            "Content-Length": Buffer.byteLength(data) } },
        (res) => { let b = ""; res.on("data", (c) => (b += c)); res.on("end", () => resolve({ status: res.statusCode, body: b.slice(0, 120) })); });
      r.on("error", (e2) => resolve({ status: 0, body: e2.message }));
      r.write(data); r.end();
    });
    console.log("WEATHER(活跃pro) status=" + w2.status + " body=" + w2.body);
  } else {
    console.log("NO_ACTIVE_PRO_ACCOUNT (不误伤验证做不了)");
  }
})().catch((e) => { console.error("ERR", e.message); process.exit(1); });
