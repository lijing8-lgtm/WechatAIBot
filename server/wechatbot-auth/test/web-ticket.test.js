// test/web-ticket.test.js —— 2026-10-01 网页控制台免登录跳转 auth 侧集成测试
//   端点: POST /api/gzh/web-ticket (JWT 签发一次性 ticket) + POST /api/gzh/web-ticket/redeem (换正式 JWT)
//   覆盖: 签发形状(ticket 64hex/url 带 #t=/ttl=90) / 无 JWT 401 / 格式闸 400 /
//         兑换成功(JWT 可验, user_id 对) / 重放 401(单用先焚后签) / 每用户 3 张未消费闸 429 → 消费后放行
//   跑法: node test/web-ticket.test.js  (MySQL 全 mock + bcrypt stub, 零外呼零生产接触;
//         组织方式仿 gzh-qy-autobind.test.js)
const assert = require("assert");
const http = require("http");
const path = require("path");
const Module = require("module");

process.env.NODE_PATH =
  path.join(__dirname, "..", "..", "wechatbot-payment", "node_modules") +
  (process.env.NODE_PATH ? path.delimiter + process.env.NODE_PATH : "");
Module._initPaths();

process.env.JWT_SECRET = "webticket-itest-jwt";
process.env.PORT = "14461";
process.env.MYSQL_PASSWORD = "x";
process.env.INTERNAL_TOKEN = "webticket-itest-internal";
process.env.GZH_SECRET_KEY = Buffer.alloc(32, 0x2b).toString("base64");
process.env.SMS_DEV_MODE = "1";
process.env.GZH_WEB_CONSOLE_URL = "https://dingdang.asia/microai/gzh/";

const _origLoad = Module._load;
Module._load = function (request, ...rest) {
  if (request === "bcrypt")
    return { hashSync: () => "$2b$stub", compareSync: () => true, hash: async () => "$2b$stub" };
  return _origLoad.apply(this, [request, ...rest]);
};

// ---------- mock mysql2/promise (本两端点零 SQL, 只需 createPool 可加载) ----------
const mysql = require("mysql2/promise");
mysql.createPool = () => ({ getConnection: async () => ({ release: () => {} }), query: async () => [[]] });

require(path.join(__dirname, "..", "src", "server.js"));
const jwt = require("jsonwebtoken");
const TK = jwt.sign({ user_id: 777, sub: "777", phone: "13800007777" }, process.env.JWT_SECRET);

function req(method, p2, body, tok) {
  return new Promise((resolve, reject) => {
    const data = body ? JSON.stringify(body) : null;
    const r = http.request(
      {
        host: "127.0.0.1", port: Number(process.env.PORT), method, path: p2,
        headers: Object.assign(
          { "Content-Type": "application/json" },
          tok ? { Authorization: "Bearer " + tok } : {},
          data ? { "Content-Length": Buffer.byteLength(data) } : {}
        ),
      },
      (res) => {
        let b = "";
        res.on("data", (d) => (b += d));
        res.on("end", () => { let j = null; try { j = JSON.parse(b); } catch (e) {} resolve({ status: res.statusCode, text: b, j }); });
      }
    );
    r.on("error", reject);
    if (data) r.write(data);
    r.end();
  });
}

let passed = 0;
async function t(name, fn) {
  try { await fn(); passed++; console.log(`  ✓ ${name}`); }
  catch (e) { console.error(`  ✗ ${name}\n    ${e.stack ? e.stack.split("\n").slice(0, 3).join("\n    ") : e.message}`); process.exitCode = 1; }
}

setTimeout(async () => {
  console.log("web-ticket 集成测试 (fake pool, 端口 " + process.env.PORT + "):");
  const issued = [];

  await t("1 无 JWT 签发 → 401", async () => {
    const r = await req("POST", "/api/gzh/web-ticket", {});
    assert.strictEqual(r.status, 401, r.text);
  });

  await t("2 签发: ticket 64hex / url=控制台#t= / ttl 90", async () => {
    const r = await req("POST", "/api/gzh/web-ticket", {}, TK);
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.success, true);
    assert.ok(/^[0-9a-f]{64}$/.test(r.j.ticket), "ticket 形状: " + r.j.ticket);
    assert.strictEqual(r.j.url, "https://dingdang.asia/microai/gzh/#t=" + r.j.ticket);
    assert.strictEqual(r.j.ttl, 90);
    issued.push(r.j.ticket);
  });

  await t("3 兑换: 坏格式 400 (非64hex)", async () => {
    for (const bad of ["", "abc", "Z".repeat(64), "a".repeat(63) + "g"]) {
      const r = await req("POST", "/api/gzh/web-ticket/redeem", { ticket: bad });
      assert.strictEqual(r.status, 400, `bad=${bad} → ${r.status}`);
    }
  });

  await t("4 兑换成功: token 可验且 user_id 对", async () => {
    const r = await req("POST", "/api/gzh/web-ticket/redeem", { ticket: issued[0] });
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.success, true);
    const claims = jwt.verify(r.j.token, process.env.JWT_SECRET, { algorithms: ["HS256"] });
    assert.strictEqual(claims.user_id, 777);
    assert.strictEqual(claims.phone, "13800007777");
  });

  await t("5 重放同票 → 401 (单用先焚后签)", async () => {
    const r = await req("POST", "/api/gzh/web-ticket/redeem", { ticket: issued[0] });
    assert.strictEqual(r.status, 401, r.text);
  });

  await t("6 每用户 3 张未消费闸: 第 4 张 429, 消费后放行", async () => {
    const a = (await req("POST", "/api/gzh/web-ticket", {}, TK)).j.ticket;
    const b = (await req("POST", "/api/gzh/web-ticket", {}, TK)).j.ticket;
    const c = (await req("POST", "/api/gzh/web-ticket", {}, TK)).j.ticket;
    const full = await req("POST", "/api/gzh/web-ticket", {}, TK);
    assert.strictEqual(full.status, 429, full.text);
    const ok = await req("POST", "/api/gzh/web-ticket/redeem", { ticket: b });
    assert.strictEqual(ok.status, 200);
    const again = await req("POST", "/api/gzh/web-ticket", {}, TK);
    assert.strictEqual(again.status, 200, again.text);
    issued.push(a, c, again.j.ticket);
  });

  await t("7 其他用户互不影响 (B 号不受 A 的闸拖累)", async () => {
    const TK_B = jwt.sign({ user_id: 888, sub: "888" }, process.env.JWT_SECRET);
    const r = await req("POST", "/api/gzh/web-ticket", {}, TK_B);
    assert.strictEqual(r.status, 200, r.text);
    const rd = await req("POST", "/api/gzh/web-ticket/redeem", { ticket: r.j.ticket });
    assert.strictEqual(rd.status, 200);
    const claims = jwt.verify(rd.j.token, process.env.JWT_SECRET, { algorithms: ["HS256"] });
    assert.strictEqual(claims.user_id, 888);
  });

  console.log(`\n==== ${passed} PASS / ${process.exitCode ? "FAIL" : "0 FAIL"} ====`);
  process.exit(process.exitCode || 0);
}, 300);
