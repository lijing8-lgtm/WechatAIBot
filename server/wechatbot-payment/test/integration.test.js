// test/integration.test.js — M3 端到端: fake-pool 注入 → require server.js → HTTP 全链路
//   覆盖: 老板场景 (std_yearly 剩 355 天 → pro_yearly 抵扣换购) + renew 不换 Key + 幂等双回调 + 降级拒单
//   跑法: node test/integration.test.js (MySQL/虎皮椒全 mock, 零外呼零生产接触)
const assert = require("assert");
const crypto = require("crypto");
const http = require("http");
const path = require("path");

process.env.JWT_SECRET = "itest";
process.env.MYSQL_PASSWORD = "x";
process.env.PORT = "4475";
process.env.HUPIJIAO_APP_KEY = "testkey";
process.env.HUPIJIAO_APP_ID = "testapp"; // v5.8.11: APP_ID/KEY 都成了必需项 (不再有硬编码兜底)
process.env.NOTIFY_URL = "http://127.0.0.1:4475/api/payment/notify";
// v5.8.10: 加油包入账要调 ai 服务的内网端点 → 测试里给 token 并把该端点一并 mock
process.env.INTERNAL_TOKEN = "itest-internal";
process.env.AI_INTERNAL_URL = "http://127.0.0.1:6000";
process.env.HUPIJIAO_QUERY_RETRY = "2"; // 回调核验重试次数 (测试取小值)

// ---------- mock mysql2 (server.js 顶层 createPool 即拿这份) ----------
const NOW = Date.now();
const DAY = 86400000;
const DB = {
  Users: [{ Id: 1, PhoneOrEmail: "13800000000" }],
  Licenses: [
    // 老板场景: std_yearly 刚付款 (剩 355 天), 激活订单 68... 不, 年卡单 408, LicenseId=1 已回填
    { Id: 1, LicenseKey: "KEY-STD-YEAR", UserId: 1, Plan: "std_yearly", ActivatedAt: NOW - 10 * DAY, ExpiresAt: NOW + 355 * DAY, Hwid: null, Revoked: 0 },
  ],
  Orders: [
    { Id: 1, HupijiaoTradeNo: "WAI-FIRST", LocalTradeNo: "WAI-FIRST", LicenseId: 1, Plan: "std_yearly", Amount: 408, Status: "PAID", CreatedAt: NOW - 10 * DAY, PaidAt: NOW - 10 * DAY, Hwid: "uid:1" },
  ],
};
let AUTOID = 100;

function runQuery(sql, params) {
  params = (params || []).slice();
  const s = sql.replace(/\s+/g, " ").trim();
  let m;
  // SELECT ... FROM T [WHERE ...] [ORDER BY ...] [LIMIT n]
  if ((m = s.match(/^SELECT (.+) FROM (\w+)(?: WHERE (.*?))?(?: ORDER BY .*?)?(?: LIMIT (\d+))?$/i))) {
    const [, cols, table, where, limit] = m;
    // 佣金余额三连 (referral-common.js referralAvailableBalance, 2026-09-29 起 quote/create-order 必调):
    //   测试场景无佣金/无提现 → 余额恒 0。必须排在通用 WHERE 解析之前 (IN/IS NOT NULL/OR 它解析不了)
    if (/AS amt FROM (Commissions|PayoutRequests)/.test(s) || /SUM\(CommissionUsed\)/.test(s)) return [[{ amt: 0 }]];
    // 每行用独立参数索引 (filter 会逐行跑 every, 不能 shift 消费外层 params)
    const rows = (DB[table] || []).filter((r) => {
      if (!where) return true;
      let pi = 0;
      return where.split(/\s+AND\s+/i).every((p) => {
        const mm = p.trim().match(/^(\w+)\s*(=|>|<)\s*(.+)$/);
        const [, col, op, raw] = mm;
        let val = raw.trim();
        if (val === "?") val = params[pi++];
        else if (val === "NOW(6)") val = Date.now();
        else if (/^'.*'$/.test(val)) val = val.slice(1, -1);
        const a = r[col];
        if (op === "=") return a == val;
        if (op === ">") return Number(a) > Number(val);
        return Number(a) < Number(val);
      });
    });
    let out = rows;
    if (/ORDER BY ExpiresAt DESC/i.test(s) && out.length) out = out.slice().sort((a, b) => b.ExpiresAt - a.ExpiresAt);
    if (/ORDER BY Id DESC/i.test(s) && out.length) out = out.slice().sort((a, b) => b.Id - a.Id);
    if (limit) out = out.slice(0, Number(limit));
    if (/SUM\(Amount\)/i.test(s)) return [[{ amt: out.reduce((x, r) => x + (r.Amount || 0), 0) }]];
    // 零售单笔订单接口 (2026-10-01): 全字段返回 — 必须排在 Hwid 投影规则之前, 否则行被削成 {Hwid}
    if (/PaidAt, CommissionUsed FROM Orders/.test(s)) return [out];
    if (/\bHwid\b/.test(cols) && /FROM Orders/i.test(s)) return [out.map((r) => ({ Hwid: r.Hwid }))];
    if (/Id, Plan, Status FROM Orders/i.test(s)) return [out.map((r) => ({ Id: r.Id, Plan: r.Plan, Status: r.Status }))];
    return [out];
  }
  // INSERT INTO T (...) VALUES (...[, NOW(6)])
  if ((m = s.match(/^INSERT INTO (\w+) \(([^)]+)\) VALUES \((.+)\)$/i))) {
    const [, table, colsRaw, valsRaw] = m;
    const cols = colsRaw.split(",").map((x) => x.trim());
    // INSERT 拆值: 顶层逗号 = depth 0 且不在引号内 (NOW(6) 的括号深度本就为 0)
    const vals = [];
    let depth = 0, cur = "", inStr = false;
    for (const ch of valsRaw) {
      if (ch === "'" && !inStr) { inStr = true; cur += ch; continue; }
      if (ch === "'" && inStr) { inStr = false; cur += ch; continue; }
      if (!inStr && ch === "(") depth++;
      if (!inStr && ch === ")") depth--;
      if (!inStr && depth === 0 && ch === ",") { vals.push(cur); cur = ""; }
      else cur += ch;
    }
    vals.push(cur);
    const row = {};
    cols.forEach((c, i) => {
      let v = vals[i].trim();
      if (v === "NOW(6)") v = Date.now();
      else if (v === "?") v = params.shift();
      else if (v === "NULL") v = null;
      else if (/^'.*'$/.test(v)) v = v.slice(1, -1);
      else if (/^-?\d+(\.\d+)?$/.test(v)) v = Number(v); // 裸数字 (Revoked 0 / 字面量额度)
      row[c] = v;
    });
    row.Id = ++AUTOID;
    if (!DB[table]) DB[table] = [];
    DB[table].push(row);
    return [{ affectedRows: 1, insertId: row.Id }];
  }
  // UPDATE T SET a = ?, b = ? [WHERE ...]
  if ((m = s.match(/^UPDATE (\w+) SET (.+?)(?: WHERE (.*))?$/i))) {
    const [, table, setRaw, where] = m;
    const target = (DB[table] || []).filter((r) => {
      if (!where) return true;
      let consumed = false;
      return where.split(/\s+AND\s+/i).every((p) => {
        const mm = p.trim().match(/^(\w+)\s*=\s*(.+)$/);
        const [, col, raw] = mm;
        let val = raw.trim();
        if (val === "?") { val = params.shift(); consumed = true; }
        else if (val === "NOW(6)") val = Date.now();
        else if (/^'.*'$/.test(val)) val = val.slice(1, -1);
        return r[col] == val;
      });
    });
    // SET 部分同样按 ? 顺序消费 (仅当 WHERE 没用完参数时才轮到 SET — 语义与 MySQL 一致: 先 SET 后 WHERE? 实际 MySQL 绑定顺序=SQL 书写顺序, SET 在前)
    // 上面 WHERE 解析先消费了参数 → 为简化: 本测试里 UPDATE 的参数全部书写为 SET 在前 (activateLicense 均如此), 重新按书写顺序消费:
    return null; // 占位, 真正实现见下
  }
  throw new Error("mock 不支持的 SQL: " + s.slice(0, 80));
}

// 重新按 MySQL 绑定顺序 (书写顺序: SET 先, WHERE 后) 实现 UPDATE
function runUpdate(s, params) {
  const m = s.match(/^UPDATE (\w+) SET (.+?)(?: WHERE (.*))?$/i);
  const [, table, setRaw, where] = m;
  const p2 = params.slice();
  const sets = [];
  // SET 拆分: 顶层逗号 (depth 0 + 引号外) — "Status = 'PAID', PaidAt = NOW(6)" 必须拆成两段
  const pieces = [];
  let depth = 0, cur = "", inStr = false;
  for (const ch of setRaw) {
    if (ch === "'") inStr = !inStr;
    if (!inStr && (ch === "(" || ch === "[")) depth++;
    if (!inStr && (ch === ")" || ch === "]")) depth--;
    if (!inStr && depth === 0 && ch === ",") { pieces.push(cur); cur = ""; }
    else cur += ch;
  }
  pieces.push(cur);
  pieces.forEach((piece) => {
    const mm = piece.trim().match(/^(\w+)\s*=\s*(.+)$/);
    let v = mm[2].trim();
    if (v === "?") v = p2.shift();
    else if (v === "NOW(6)") v = Date.now();
    else if (/^'.*'$/.test(v)) v = v.slice(1, -1);
    else if (/^-?\d+(\.\d+)?$/.test(v)) v = Number(v); // SET 裸数字 (Revoked = 1)
    sets.push([mm[1], v]);
  });
  // SET 部分已 shift 消费, p2 剩余即 WHERE 参数 (每行重置索引 pi)
  let n = 0;
  (DB[table] || []).forEach((r) => {
    if (!where) { n++; sets.forEach(([k, v]) => (r[k] = v)); return; }
    let hit = true;
    let pi = 0;
    where.split(/\s+AND\s+/i).forEach((p) => {
      const mm = p.trim().match(/^(\w+)\s*=\s*(.+)$/);
      let v = mm[2].trim();
      if (v === "?") v = p2[pi++];
      else if (v === "NOW(6)") v = Date.now();
      else if (/^'.*'$/.test(v)) v = v.slice(1, -1);
      if (r[mm[1]] != v) hit = false;
    });
    if (hit) { n++; sets.forEach(([k, v]) => (r[k] = v)); }
  });
  return [{ affectedRows: n }];
}

function query(sql, params) {
  const s = sql.replace(/\s+/g, " ").trim();
  if (process.env.MOCK_DEBUG) console.error("[MOCK]", JSON.stringify(s.slice(0, 110)), "params:", JSON.stringify(params));
  if (/^UPDATE/i.test(s)) return runUpdate(s, params.slice());
  const r = runQuery(s, params.slice());
  if (process.env.MOCK_DEBUG) console.error("[MOCK→]", JSON.stringify(r).slice(0, 200));
  return r;
}
const conn = {
  query,
  beginTransaction: async () => {},
  commit: async () => {},
  rollback: async () => {},
  release: () => {},
};
const mysql = require("mysql2/promise");
mysql.createPool = () => ({ getConnection: async () => conn, query: async (sql, p) => query(sql, p) });

// mock 虎皮椒 (axios) — 零真实下单
const axios = require("axios");
const capturedFees = [];
const bonusCalls = [];
// v5.8.11 回调核验: 虎皮椒 query 接口 mock. gatewayQueryState: OD=已支付 / WP=未支付 / ERR=查询异常
let gatewayQueryState = "OD";
axios.post = async (url, body) => {
  if (url.includes("/payment/query.html")) {
    if (gatewayQueryState === "ERR") throw new Error("mock query down");
    const p = Object.fromEntries(new URLSearchParams(body));
    const o = DB.Orders.find((x) => x.HupijiaoTradeNo === p.out_trade_order);
    const amt = o ? Number(o.Amount) : 0;
    return { data: { errcode: 0, errmsg: "", data: { status: gatewayQueryState, total_amount: String(amt), paid_date: gatewayQueryState === "OD" ? "2026-09-13 21:00:00" : null, transaction_id: gatewayQueryState === "OD" ? "4200" : null, out_trade_order: p.out_trade_order } } };
  }
  if (url.includes("/internal/quota-bonus")) {
    bonusCalls.push(body);
    return { status: 200, data: { success: true, results: [{ user_id: body.user_ids[0], bonus: body.amount }] } };
  }
  if (url.includes("do.html")) {
    const p = Object.fromEntries(new URLSearchParams(body));
    capturedFees.push({ tradeNo: p.trade_order_id, fee: p.total_fee });
    return { data: { errcode: 0, url_qrcode: "https://api.xunhupay.com/payments/wechat/qrcode_v3?id=TEST", url: "mock://pay", oderid: "MOCK" } };
  }
  return { data: { errcode: 1, errmsg: "unexpected url " + url } };
};
// M3b: 二维码内联 — mock 图片下载 (302 跟随后 image/png)
axios.get = async (url) => {
  if (/qrcode_v3\?id=TEST/.test(url)) {
    return { headers: { "content-type": "image/png" }, data: Buffer.from("fake-png-bytes") };
  }
  throw new Error("unexpected axios.get " + url);
};

// ---------- 起服务 ----------
require(path.join(__dirname, "..", "src", "server.js"));
const jwt = require("jsonwebtoken");
const TOKEN = jwt.sign({ user_id: 1, sub: "1", phone: "13800000000" }, "itest");

function req(method, path2, body, tok) {
  return new Promise((resolve, reject) => {
    const data = body ? JSON.stringify(body) : null;
    const r = http.request(
      {
        host: "127.0.0.1", port: 4475, method, path: path2,
        headers: Object.assign(
          { "Content-Type": "application/json" },
          tok ? { Authorization: "Bearer " + tok } : {},
          data ? { "Content-Length": Buffer.byteLength(data) } : {}
        ),
      },
      (res) => {
        let b = "";
        res.on("data", (d) => (b += d));
        res.on("end", () => resolve({ status: res.statusCode, text: b }));
      }
    );
    r.on("error", reject);
    if (data) r.write(data);
    r.end();
  });
}
function signNotify(fields) {
  const key = "testkey";
  const sorted = Object.keys(fields).filter((k) => k !== "hash" && fields[k] !== undefined && fields[k] !== "").sort();
  const str = sorted.map((k) => `${k}=${fields[k]}`).join("&") + key;
  return Object.assign({}, fields, { hash: crypto.createHash("md5").update(str).digest("hex") });
}
let passed = 0;
async function t(name, fn) {
  try { await fn(); passed++; console.log(`  ✓ ${name}`); }
  catch (e) { console.error(`  ✗ ${name}\n    ${e.stack ? e.stack.split("\n").slice(0, 3).join("\n    ") : e.message}`); process.exitCode = 1; }
}

setTimeout(async () => {
  console.log("M3 集成测试 (fake pool, 端口 4475):");

  // 1) 报价: std_yearly(剩355天,已付408) → pro_yearly = upgrade 抵扣换购
  await t("报价: 老板场景 std_yearly→pro_yearly = upgrade 抵扣≈397", async () => {
    const r = await req("GET", "/api/payment/quote?plan=pro_yearly", null, TOKEN);
    const j = JSON.parse(r.text);
    assert.strictEqual(r.status, 200);
    assert.strictEqual(j.data.quote.action, "upgrade");
    assert.ok(j.data.quote.credit > 390 && j.data.quote.credit < 408, `credit=${j.data.quote.credit}`);
    assert.ok(j.data.quote.pay > 1020 && j.data.quote.pay < 1038, `pay=${j.data.quote.pay}`);
  });

  // 2) 报价: 同套餐续费 = renew 原价顺延
  await t("报价: std_yearly 续费 = renew ¥408 顺延", async () => {
    const j = JSON.parse((await req("GET", "/api/payment/quote?plan=std_yearly", null, TOKEN)).text);
    assert.strictEqual(j.data.quote.action, "renew");
    assert.strictEqual(j.data.quote.pay, 408);
  });

  // 3) 报价: 降级被拒
  await t("报价: std_yearly→pro_monthly (抵扣盖过价) = reject", async () => {
    const j = JSON.parse((await req("GET", "/api/payment/quote?plan=pro_monthly", null, TOKEN)).text);
    assert.strictEqual(j.data.quote.action, "reject");
    assert.ok(j.data.quote.message.includes("亏") || j.data.quote.message.includes("周期"), j.data.quote.message);
  });

  // 4) create-order 锁抵扣价
  let tradeNo;
  await t("create-order: 实付=抵扣价 (非年卡原价1428)", async () => {
    const j = JSON.parse((await req("POST", "/api/payment/create-order", { plan: "pro_yearly" }, TOKEN)).text);
    assert.strictEqual(j.code, 0);
    tradeNo = j.data.trade_no;
    assert.ok(j.data.url_qrcode.startsWith("data:image/png;base64,"), "M3b 二维码必须内联为 data URL (CSP img-src 白名单无虎皮椒域名, 外链图 webview 必裂): " + String(j.data.url_qrcode).slice(0, 60));
    assert.strictEqual(j.data.quote.action, "upgrade");
    const order = DB.Orders.find((o) => o.HupijiaoTradeNo === tradeNo);
    assert.ok(order.Amount > 1020 && order.Amount < 1038, `Orders.Amount=${order.Amount} 应为抵扣价`);
    const fee = capturedFees[capturedFees.length - 1];
    assert.strictEqual(fee.fee, order.Amount.toFixed(2), `虎皮椒下单金额=${fee.fee} 必须=实付`);
  });

  // 5) 降级直接拒单 (400, 不建单)
  await t("create-order: reject 单被拒 (400)", async () => {
    const before = DB.Orders.length;
    const r = await req("POST", "/api/payment/create-order", { plan: "pro_monthly" }, TOKEN);
    assert.strictEqual(r.status, 400);
    assert.strictEqual(DB.Orders.length, before, "拒单不得写入 Orders");
  });

  // 6) notify 回调 → 升级生效 (立即 +365d, 旧卡撤销, Key 轮换)
  await t("notify: 换购到账 → pro_yearly 立即生效整年, 旧 std License 撤销", async () => {
    const r = await req("POST", "/api/payment/notify", signNotify({ trade_order_id: tradeNo, status: "OD" }));
    assert.strictEqual(r.text, "success");
    const newLic = DB.Licenses.find((l) => l.Revoked === 0);
    assert.strictEqual(newLic.Plan, "pro_yearly");
    assert.notStrictEqual(newLic.LicenseKey, "KEY-STD-YEAR");
    const days = Math.round((newLic.ExpiresAt - Date.now()) / DAY);
    assert.ok(days === 365, `新License剩 ${days} 天, 应为 365 (立即生效)`);
    const old = DB.Licenses.find((l) => l.LicenseKey === "KEY-STD-YEAR");
    assert.strictEqual(old.Revoked, 1, "旧 std 年卡换购后撤销 (价值已折进抵扣)");
    assert.strictEqual(DB.Orders.find((o) => o.HupijiaoTradeNo === tradeNo).LicenseId, newLic.Id, "订单链回填 LicenseId");
  });

  // 7) 幂等: 重复回调不双插
  await t("notify 双回调幂等 (License 数量不变)", async () => {
    const before = DB.Licenses.filter((l) => l.Revoked === 0).length;
    await req("POST", "/api/payment/notify", signNotify({ trade_order_id: tradeNo, status: "OD" }));
    assert.strictEqual(DB.Licenses.filter((l) => l.Revoked === 0).length, before);
  });

  // 8) renew 顺延不换 Key: pro_yearly 续 pro_yearly
  await t("renew: 同 Key 顺延 (LicenseKey 不轮换, AI JWT 不打爆)", async () => {
    const licBefore = DB.Licenses.find((l) => l.Revoked === 0);
    const beforeKey = licBefore.LicenseKey;
    const beforeId = licBefore.Id;
    const beforeExpiry = new Date(licBefore.ExpiresAt).getTime(); // 快照标量 (renew 原地 UPDATE, 引用会变)
    const j = JSON.parse((await req("POST", "/api/payment/create-order", { plan: "pro_yearly" }, TOKEN)).text);
    assert.strictEqual(j.data.quote.action, "renew");
    const tn = j.data.trade_no;
    const r = await req("POST", "/api/payment/notify", signNotify({ trade_order_id: tn, status: "OD" }));
    assert.strictEqual(r.text, "success");
    const licAfter = DB.Licenses.find((l) => l.Revoked === 0);
    assert.strictEqual(licAfter.LicenseKey, beforeKey, "renew 不换 Key");
    assert.strictEqual(licAfter.Id, beforeId, "renew 是同一条 License");
    const days = Math.round((new Date(licAfter.ExpiresAt).getTime() - beforeExpiry) / DAY);
    assert.strictEqual(days, 365, "顺延整 365 天");
  });

  // 9) 升级后报价连锁: pro_yearly(剩约730天) → unl_yearly upgrade 抵扣
  await t("换购后再升 unl: 链本金已付 2460 → 剩~730天价值盖过 unl 年卡 2980 → 拒换购防亏", async () => {
    const j = JSON.parse((await req("GET", "/api/payment/quote?plan=unl_yearly", null, TOKEN)).text);
    // pro 链本金 = 1032.3 (换购) + 1428 (续) = 2460.3; 剩约 729 天 → 抵扣 ≈ 4910 > 2980 → reject
    assert.strictEqual(j.data.quote.action, "reject", JSON.stringify(j.data.quote));
    assert.ok(j.data.quote.message.includes("亏"), j.data.quote.message);
  });

  // 10) 遗留 id 兼容
  await t("遗留裸 yearly 自动映射 std_yearly", async () => {
    const r = await req("GET", "/api/payment/quote?plan=yearly", null, TOKEN);
    assert.strictEqual(r.status, 200);
    assert.ok(r.text.includes("std_yearly") || r.text.includes('"plan":"std_yearly"'), r.text.slice(0, 150));
  });

  // 10b) 加油包报价特例 (2026-10-01): 加量包不动订阅 — 年卡持有者必须能原价买,
  //      走订阅档位逻辑会被算成"改购更短周期"拒单 (网页续费卡实测踩到)
  await t("quote pack700: 加量包原价直购, 任何档位都不拒", async () => {
    const r = await req("GET", "/api/payment/quote?plan=pack700", null, TOKEN);
    assert.strictEqual(r.status, 200, r.text.slice(0, 120));
    const j = JSON.parse(r.text);
    assert.strictEqual(j.data.quote.action, "pack", JSON.stringify(j.data.quote));
    assert.strictEqual(j.data.quote.pay, 19.8, "加油包实付=原价");
    assert.strictEqual(j.data.quote.extendDays, 0, "加量包不得动到期时间");
  });

  // 11) 加油包: 回调必须把 +700 真正记进云端账本, 且重试只入账一次
  //     旧码只把订单标 PAID 就完事(注释写"客户端轮询自行入账") → 客户端本地 +700,
  //     真正砍流的云端仍在 2800 处拦断 = 客户花了 ¥19.8 却依旧被限流。
  await t("加油包回调 → 云端账本入账恰好一次 (重试回调不重复加)", async () => {
    const tn = "WAI-PACK-1";
    DB.Orders.push({
      Id: ++AUTOID, HupijiaoTradeNo: tn, LocalTradeNo: tn, LicenseId: null,
      Plan: "pack700", Amount: 19.8, Status: "PENDING",
      CreatedAt: Date.now(), PaidAt: null, Hwid: "uid:1",
    });
    bonusCalls.length = 0;
    // 捕获入账失败日志: 只断言"调用发生了"不够, 还要断言服务端把这次入账判成了成功
    const errs = [];
    const realErr = console.error;
    console.error = (...a) => { errs.push(String(a.join(" "))); };
    const r1 = await req("POST", "/api/payment/notify", signNotify({ trade_order_id: tn, status: "OD", total_fee: "19.80" }));
    assert.strictEqual(String(r1.text).trim(), "success", r1.text);
    const order = DB.Orders.find((o) => o.HupijiaoTradeNo === tn);
    assert.strictEqual(order.Status, "PAID", "订单应被标 PAID");
    assert.strictEqual(bonusCalls.length, 1, "应恰好调用一次云端入账, 实际 " + bonusCalls.length);
    assert.strictEqual(bonusCalls[0].amount, 700, "加油包额度应是 700 条");
    assert.deepStrictEqual(bonusCalls[0].user_ids, [1], "应记在订单所属 user 上");
    console.error = realErr;
    assert.deepStrictEqual(errs.filter((x) => x.includes("需人工补")), [], "入账被判定为失败: " + errs.join(" | "));

    // 虎皮椒会重试回调直到收到 success → 额度绝不能被加第二次
    const r2 = await req("POST", "/api/payment/notify", signNotify({ trade_order_id: tn, status: "OD", total_fee: "19.80" }));
    assert.strictEqual(String(r2.text).trim(), "success", r2.text);
    assert.strictEqual(bonusCalls.length, 1, "重试回调不得重复入账, 实际 " + bonusCalls.length);
  });

  // 12) 回调金额与订单不符 → 拒单 (纵深防御)
  await t("回调金额与订单不一致 → 拒单, 不标 PAID 不入账", async () => {
    const tn = "WAI-AMT-1";
    DB.Orders.push({
      Id: ++AUTOID, HupijiaoTradeNo: tn, LocalTradeNo: tn, LicenseId: null,
      Plan: "pack700", Amount: 19.8, Status: "PENDING",
      CreatedAt: Date.now(), PaidAt: null, Hwid: "uid:1",
    });
    bonusCalls.length = 0;
    const r = await req("POST", "/api/payment/notify", signNotify({ trade_order_id: tn, status: "OD", total_fee: "0.01" }));
    assert.strictEqual(String(r.text).trim(), "fail", r.text);
    assert.strictEqual(DB.Orders.find((o) => o.HupijiaoTradeNo === tn).Status, "PENDING", "金额不符不得标 PAID");
    assert.strictEqual(bonusCalls.length, 0, "金额不符不得入账");
  });

  // 13) v5.8.11 回调核验: 网关说"未支付" → 必须拒单 (这就是 AppKey 泄露也被挡住的那一环)
  //     伪造手法的本质: 攻击者自己下一单拿到 trade_order_id, 用泄露的 AppKey 签一个 status=OD 的回调。
  //     但网关那边这笔单永远是未支付 → 核验直接拦下。
  await t("网关核验=未支付(WP) → 拒单, 订单不标 PAID、不入账", async () => {
    const tn = "WAI-FAKE-1";
    DB.Orders.push({
      Id: ++AUTOID, HupijiaoTradeNo: tn, LocalTradeNo: tn, LicenseId: null,
      Plan: "pack700", Amount: 19.8, Status: "PENDING",
      CreatedAt: Date.now(), PaidAt: null, Hwid: "uid:1",
    });
    bonusCalls.length = 0;
    gatewayQueryState = "WP";                       // 网关: 未支付
    try {
      const r = await req("POST", "/api/payment/notify", signNotify({ trade_order_id: tn, status: "OD", total_fee: "19.80" }));
      assert.strictEqual(String(r.text).trim(), "fail", "未支付却返回 success, 伪造回调会被放行");
    } finally {
      gatewayQueryState = "OD";                     // 还原
    }
    assert.strictEqual(DB.Orders.find((o) => o.HupijiaoTradeNo === tn).Status, "PENDING", "未支付不得标 PAID");
    assert.strictEqual(bonusCalls.length, 0, "未支付不得入账");
  });

  // 14) 验收边界 (关键, 别搞反): 网关查询**失败**时必须放行 ——
  //     "客户付了钱没激活"比"极小概率伪造"严重得多, 绝不因我方故障阻断已付款客户。
  await t("网关查询异常 → 放行(降级), 仍正常激活", async () => {
    const tn = "WAI-DEGRADE-1";
    DB.Orders.push({
      Id: ++AUTOID, HupijiaoTradeNo: tn, LocalTradeNo: tn, LicenseId: null,
      Plan: "pack700", Amount: 19.8, Status: "PENDING",
      CreatedAt: Date.now(), PaidAt: null, Hwid: "uid:1",
    });
    bonusCalls.length = 0;
    gatewayQueryState = "ERR";                      // 网关查询异常
    try {
      const r = await req("POST", "/api/payment/notify", signNotify({ trade_order_id: tn, status: "OD", total_fee: "19.80" }));
      assert.strictEqual(String(r.text).trim(), "success", "查询异常时必须降级放行, 否则会误伤已付款客户");
    } finally {
      gatewayQueryState = "OD";
    }
    assert.strictEqual(DB.Orders.find((o) => o.HupijiaoTradeNo === tn).Status, "PAID", "降级放行后订单应照常标 PAID");
  });

  // 15) 零售单笔订单接口 (2026-10-01 网页续费轮询用): 本人可查 / 他人或不存在 404
  //     自包含: 自己推一笔单, 不依赖前面用例的共享变量 (曾因变量 undefined 请求过 /order/undefined)
  await t("GET /order/:tradeNo: 本人订单可查, 不存在的单 404", async () => {
    const tn = "WAI-GET-1";
    DB.Orders.push({
      Id: ++AUTOID, HupijiaoTradeNo: tn, LocalTradeNo: tn, LicenseId: null,
      Plan: "pack700", Amount: 19.8, Status: "PENDING",
      CreatedAt: Date.now(), PaidAt: null, Hwid: "uid:1", CommissionUsed: null,
    });
    const r = await req("GET", "/api/payment/order/" + tn, null, TOKEN);
    assert.strictEqual(r.status, 200, r.text.slice(0, 120));
    const j = JSON.parse(r.text);
    assert.strictEqual(j.data.order.HupijiaoTradeNo, tn, "应返回所查那笔单");
    assert.strictEqual(j.data.order.Status, "PENDING", "状态应原样落库");
    assert.strictEqual(j.data.order.Plan, "pack700", "Plan/金额等字段应完整");
    assert.strictEqual(j.data.order.Hwid, "uid:1", "本人单 Hwid=uid:1");
    const r2 = await req("GET", "/api/payment/order/WAI-NOPE-0000", null, TOKEN);
    assert.strictEqual(r2.status, 404, "不存在的单必须 404");
  });

  console.log(`\n${passed} 项通过${process.exitCode ? " (有失败)" : ", 全绿"}`);
  process.exit(process.exitCode || 0);
}, 700);
