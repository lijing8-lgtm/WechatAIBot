// wechatbot-payment/server.js - 微客 AI 助手 支付服务
// 老板 8/25 拍板 A 定价: 月卡 39 / 季卡 99 / 年卡 299
// 端口: 4470 (跟 wechatbot-auth 4460 / payment-notify 3401 / wechat-ai-proxy 6000 错开)
// 数据库: weikeai_license (复用 Licenses/Orders 表)
// 端点:
//   GET  /api/payment/plans              → 三档套餐
//   POST /api/payment/create-order       → (JWT) {plan} → 虎皮椒下单, 返回 url_qrcode
//   POST /api/payment/notify             → 虎皮椒回调, 验签 + 激活套餐
//   GET  /api/payment/orders             → (JWT) 当前用户订单列表
//   GET  /api/payment/license            → (JWT) 当前用户 LicenseKey (给 wechat-ai-jwt 用)
//   GET  /health                         → 健康检查
// 虎皮椒凭证 (老板 8/15 给的, 8/20 已在 ai-jp-jobs 用过):
//   AppID: 201906180903
//   AppKey: fa46dfda4058c4155fd5eca9aca9a935
//   Gateway: https://api.xunhupay.com/payment/do.html
require("dotenv").config();

const express = require("express");
const mysql = require("mysql2/promise");
const axios = require("axios");
const crypto = require("crypto");
const jwt = require("jsonwebtoken");
const { v4: uuidv4 } = require("uuid");

const PORT = parseInt(process.env.PORT || "4470");
const JWT_SECRET = process.env.JWT_SECRET; if (!JWT_SECRET) throw new Error("JWT_SECRET env required (发布安全: 不再提供默认值)");
const HUPIJIAO_APP_ID = process.env.HUPIJIAO_APP_ID || "201906180903";
const HUPIJIAO_APP_KEY = process.env.HUPIJIAO_APP_KEY || "fa46dfda4058c4155fd5eca9aca9a935";
const HUPIJIAO_GATEWAY = "https://api.xunhupay.com/payment/do.html";
const HUPIJIAO_QUERY = "https://api.xunhupay.com/payment/query.html";
const NOTIFY_URL = process.env.NOTIFY_URL || "https://dingdang.asia/wechatbot/payment/notify";

// ========================================================================
// 三档套餐 (老板 8/25 拍板 A)
// ========================================================================
// M2 (老板 9/4 定价封版): 三档×三周期 + 加油包; Plan 值写进 Licenses, 客户端按前缀解析档位
const PLANS = {
  std_monthly:   { id: "std_monthly",   tier: "标准版", price: 68,   days: 30,  quota: "2,800 条/月",  label: "标准版 · ¥68/月" },
  std_quarterly: { id: "std_quarterly", tier: "标准版", price: 168,  days: 90,  quota: "2,800 条/月",  label: "标准版 · ¥168/季 (省¥36)" },
  std_yearly:    { id: "std_yearly",    tier: "标准版", price: 408,  days: 365, quota: "2,800 条/月",  label: "标准版 · ¥408/年 (只付半年钱)" },
  pro_monthly:   { id: "pro_monthly",   tier: "专业版", price: 238,  days: 30,  quota: "12,000 条/月", label: "专业版 · ¥238/月" },
  pro_quarterly: { id: "pro_quarterly", tier: "专业版", price: 588,  days: 90,  quota: "12,000 条/月", label: "专业版 · ¥588/季 (省¥126)" },
  pro_yearly:    { id: "pro_yearly",    tier: "专业版", price: 1428, days: 365, quota: "12,000 条/月", label: "专业版 · ¥1,428/年 (只付半年钱)" },
  unl_monthly:   { id: "unl_monthly",   tier: "无限版", price: 488,  days: 30,  quota: "不限量",       label: "无限版 · ¥488/月" },
  unl_quarterly: { id: "unl_quarterly", tier: "无限版", price: 1180, days: 90,  quota: "不限量",       label: "无限版 · ¥1,180/季 (省¥284)" },
  unl_yearly:    { id: "unl_yearly",    tier: "无限版", price: 2980, days: 365, quota: "不限量",       label: "无限版 · ¥2,980/年 (只付半年钱)" },
  pack700:       { id: "pack700",       tier: "加油包", price: 19.8, days: 30,  quota: "+700 条",      label: "加油包 · ¥19.8/700条 (当月有效, 标准版一周用量)" },
};

// ========================================================================
// MySQL 池
// ========================================================================
const pool = mysql.createPool({
  host: process.env.MYSQL_HOST || "127.0.0.1",
  port: parseInt(process.env.MYSQL_PORT || "3306"),
  user: process.env.MYSQL_USER || "weikeai_license_user",
  password: process.env.MYSQL_PASSWORD,  // A44: 无默认值, 泄密风险归零
  database: process.env.MYSQL_DATABASE || "weikeai_license",
  waitForConnections: true,
  connectionLimit: 5,
  queueLimit: 0,
  charset: "utf8mb4",
});

pool
  .getConnection()
  .then((c) => {
    console.log("[WECHATBOT-PAYMENT] MySQL OK");
    c.release();
  })
  .catch((e) => console.error("[WECHATBOT-PAYMENT] MySQL FAIL:", e.message));

// ========================================================================
// 通用响应
// ========================================================================
const ok = (data, message = "ok") => ({ code: 0, message, data });
const err = (code, message, status = 200) => ({ code, message, status });

function authMiddleware(req, res, next) {
  const auth = req.headers.authorization || "";
  const token = auth.replace(/^Bearer\s+/i, "").trim();
  if (!token) return res.status(401).json(err(401, "未登录"));
  try {
    req.user = jwt.verify(token, JWT_SECRET);
    next();
  } catch (e) {
    return res.status(401).json(err(401, "令牌无效或已过期"));
  }
}

// ========================================================================
// 虎皮椒 (xunhupay 新版) 签名 + 调用
// 字段顺序 ASCII 排序, key=value&key=value 拼接 + APPKEY, MD5 32位小写
// ========================================================================
function hupijiaoSign(params, appKey) {
  const sorted = Object.keys(params)
    .filter((k) => k !== "hash" && k !== "sign" && params[k] !== undefined && params[k] !== "")
    .sort();
  const str = sorted.map((k) => `${k}=${params[k]}`).join("&") + appKey;
  return crypto.createHash("md5").update(str).digest("hex");
}

function verifyNotifySign(formData, appKey) {
  const hash = formData.hash || formData.sign;
  if (!hash) return false;
  const expected = hupijiaoSign(formData, appKey);
  return expected === hash.toLowerCase();
}

function generateNonceStr(n) {
  return crypto.randomBytes(n).toString("hex").slice(0, n);
}

async function hupijiaoCreateOrder(plan, tradeNo) {
  const params = {
    version: "1.1",
    appid: HUPIJIAO_APP_ID,
    trade_order_id: tradeNo,
    total_fee: plan.price.toFixed(2),
    title: `微客AI助手 - ${plan.name}`,
    time: Math.floor(Date.now() / 1000).toString(),
    notify_url: NOTIFY_URL,
    nonce_str: generateNonceStr(24),
  };
  params.hash = hupijiaoSign(params, HUPIJIAO_APP_KEY);

  const body = new URLSearchParams(params);
  console.log(`[Hupijiao] POST ${HUPIJIAO_GATEWAY} trade_order_id=${tradeNo} total_fee=${params.total_fee}`);
  const r = await axios.post(HUPIJIAO_GATEWAY, body, {
    headers: { "Content-Type": "application/x-www-form-urlencoded" },
    timeout: 15000,
  });
  return r.data;
}

async function hupijiaoQuery(tradeNo) {
  const params = {
    appid: HUPIJIAO_APP_ID,
    trade_order_id: tradeNo,
    time: Math.floor(Date.now() / 1000).toString(),
    nonce_str: generateNonceStr(24),
  };
  params.hash = hupijiaoSign(params, HUPIJIAO_APP_KEY);
  const body = new URLSearchParams(params);
  const r = await axios.post(HUPIJIAO_QUERY, body, {
    headers: { "Content-Type": "application/x-www-form-urlencoded" },
    timeout: 15000,
  });
  return r.data;
}

// ========================================================================
// 激活套餐: 写 Licenses 表 + 更新 Orders.PaidAt + Status=PAID
// ========================================================================
async function activateLicense(userId, planId, tradeNo) {
  const plan = PLANS[planId];
  if (!plan) throw new Error(`unknown plan: ${planId}`);

  const conn = await pool.getConnection();
  try {
    await conn.beginTransaction();

    // 1) 更新订单状态
    await conn.query(
      "UPDATE Orders SET Status = 'PAID', PaidAt = NOW(6) WHERE HupijiaoTradeNo = ? AND Status = 'PENDING'",
      [tradeNo]
    );

    // 2) 撤销旧 License (Revoked = 1)
    await conn.query("UPDATE Licenses SET Revoked = 1 WHERE UserId = ?", [userId]);

    // 3) 写新 License (LicenseKey 用 UUID, ExpiresAt = NOW + plan.days)
    const licenseKey = uuidv4();
    const [result] = await conn.query(
      `INSERT INTO Licenses (LicenseKey, UserId, Plan, ActivatedAt, ExpiresAt, Hwid, Revoked)
       VALUES (?, ?, ?, NOW(6), DATE_ADD(NOW(6), INTERVAL ? DAY), NULL, 0)`,
      [licenseKey, userId, planId, plan.days]
    );

    await conn.commit();
    console.log(`[ACTIVATE] userId=${userId} plan=${planId} tradeNo=${tradeNo} licenseKey=${licenseKey} days=${plan.days}`);
    return { licenseKey, licenseId: result.insertId, days: plan.days };
  } catch (e) {
    await conn.rollback();
    throw e;
  } finally {
    conn.release();
  }
}

// ========================================================================
// 路由
// ========================================================================
const app = express();
app.use(express.json({ limit: "1mb" }));
app.use(express.urlencoded({ extended: true, limit: "1mb" }));

// CORS
app.use((req, res, next) => {
  res.setHeader("Access-Control-Allow-Origin", "*");
  res.setHeader("Access-Control-Allow-Methods", "POST,GET,OPTIONS");
  res.setHeader("Access-Control-Allow-Headers", "Content-Type,Authorization");
  if (req.method === "OPTIONS") {
    res.writeHead(200);
    return res.end();
  }
  next();
});

// 健康检查
app.get("/health", (req, res) => {
  res.json(ok({ service: "wechatbot-payment", version: "1.0.0", uptime: process.uptime() }));
});

// 套餐 (无需鉴权, 公开)
app.get("/api/payment/plans", (req, res) => {
  res.json(ok({ plans: Object.values(PLANS) }));
});

// ===========================================================================
// 创建订单 (需要 JWT)
// ===========================================================================
app.post("/api/payment/create-order", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const { plan } = req.body || {};
    if (!plan || !PLANS[plan]) {
      return res.status(400).json(err(400, "plan 必须是 monthly / quarterly / yearly"));
    }
    const planObj = PLANS[plan];

    // 1) 生成本地订单号 (WAI-YYYYMMDDHHMMSS-6位随机)
    const now = new Date();
    const pad = (n) => String(n).padStart(2, "0");
    const ts = `${now.getUTCFullYear()}${pad(now.getUTCMonth() + 1)}${pad(now.getUTCDate())}${pad(now.getUTCHours())}${pad(now.getUTCMinutes())}${pad(now.getUTCSeconds())}`;
    const tradeNo = `WAI-${ts}-${crypto.randomBytes(3).toString("hex")}`;

    // 2) 写 Orders 表 (PENDING) - Hwid 字段存 "uid:NNN" 用于 notify 反查
    await pool.query(
      "INSERT INTO Orders (HupijiaoTradeNo, LocalTradeNo, LicenseId, Plan, Amount, Status, CreatedAt, Hwid) VALUES (?, ?, NULL, ?, ?, 'PENDING', NOW(6), ?)",
      [tradeNo, tradeNo, plan, planObj.price, `uid:${userId}`]
    );

    // 3) 调虎皮椒下单
    let result;
    try {
      result = await hupijiaoCreateOrder(planObj, tradeNo);
    } catch (e) {
      console.error("[CREATE-ORDER] 虎皮椒请求失败", e.message);
      await pool.query("UPDATE Orders SET Status = 'FAILED' WHERE HupijiaoTradeNo = ?", [tradeNo]);
      return res.status(502).json(err(502, "支付网关暂不可用: " + e.message));
    }

    if (result.errcode !== 0) {
      console.error(`[CREATE-ORDER] 虎皮椒返回失败: ${result.errcode} ${result.errmsg}`);
      await pool.query("UPDATE Orders SET Status = 'FAILED' WHERE HupijiaoTradeNo = ?", [tradeNo]);
      return res.status(400).json(err(400, `下单失败: ${result.errmsg} (${result.errcode})`));
    }

    console.log(`[CREATE-ORDER] userId=${userId} plan=${plan} tradeNo=${tradeNo} qr=${result.url_qrcode || result.url}`);
    res.json(ok({
      trade_no: tradeNo,
      plan: planObj,
      url_qrcode: result.url_qrcode,
      url: result.url,
      oderid: result.oderid,
    }));
  } catch (e) {
    console.error("[CREATE-ORDER] ERROR", e);
    res.status(500).json(err(500, "创建订单失败: " + e.message));
  }
});

// ===========================================================================
// 虎皮椒回调 (无 JWT, 用 hash 验签)
// ===========================================================================
app.post("/api/payment/notify", async (req, res) => {
  try {
    const data = req.body || {};
    console.log(`[NOTIFY] 收到回调: ${JSON.stringify(data).slice(0, 300)}`);

    // 1) 验签
    if (!verifyNotifySign(data, HUPIJIAO_APP_KEY)) {
      console.warn("[NOTIFY] 验签失败");
      return res.send("fail");
    }

    const tradeNo = data.trade_order_id;
    const status = data.status;
    if (!tradeNo) {
      console.warn("[NOTIFY] 缺 trade_order_id");
      return res.send("fail");
    }

    // 2) 只处理 OD (已支付)
    if (status !== "OD") {
      console.log(`[NOTIFY] 状态非 OD (${status}), 忽略`);
      return res.send("success");
    }

    // 3) 查订单
    const [orderRows] = await pool.query(
      "SELECT Id, Plan, Status FROM Orders WHERE HupijiaoTradeNo = ? LIMIT 1",
      [tradeNo]
    );
    if (!orderRows || orderRows.length === 0) {
      console.warn(`[NOTIFY] 订单不存在 tradeNo=${tradeNo}`);
      return res.send("fail");
    }
    const order = orderRows[0];
    if (order.Status === "PAID") {
      console.log(`[NOTIFY] 订单已处理 tradeNo=${tradeNo}`);
      return res.send("success");
    }

    // 4) 反查 user_id (从 Orders.Hwid "uid:NNN" 提取)
    const userIdMatch = (orderRows[0]?.Hwid || "").match(/^uid:(\d+)$/);
    // 注: orderRows[0] 我们 SELECT 没 Hwid, 再查一次
    const [hwidRows] = await pool.query("SELECT Hwid FROM Orders WHERE HupijiaoTradeNo = ? LIMIT 1", [tradeNo]);
    const userIdStr = (hwidRows[0]?.Hwid || "").replace(/^uid:/, "");
    const userId = parseInt(userIdStr, 10);
    if (!userId || isNaN(userId)) {
      console.warn(`[NOTIFY] 订单 uid 解析失败: ${hwidRows[0]?.Hwid}`);
      return res.send("fail");
    }

    // 5) 激活 License (M2: 加油包特例 — 不动 Licenses, 只标订单已支付)
    if (order.Plan === "pack700") {
      await pool.query(
        "UPDATE Orders SET Status = 'PAID', PaidAt = NOW(6) WHERE HupijiaoTradeNo = ? AND Status = 'PENDING'",
        [tradeNo]
      );
      console.log(`[NOTIFY] 加油包到账 tradeNo=${tradeNo} userId=${userId} (+700 条, 客户端轮询 orders 自行入账)`);
      return res.send("success");
    }
    const r = await activateLicense(userId, order.Plan, tradeNo);
    console.log(`[NOTIFY] 激活成功 tradeNo=${tradeNo} userId=${userId} plan=${order.Plan} licenseId=${r.licenseId}`);
    res.send("success");
  } catch (e) {
    console.error("[NOTIFY] ERROR", e);
    return res.send("fail");
  }
});

// ===========================================================================
// 查询订单 (JWT)
// ===========================================================================
app.get("/api/payment/orders", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const [rows] = await pool.query(
      "SELECT Id, HupijiaoTradeNo, Plan, Amount, Status, CreatedAt, PaidAt FROM Orders WHERE Hwid = ? ORDER BY Id DESC LIMIT 50",
      [`uid:${userId}`]
    );
    res.json(ok({ orders: rows }));
  } catch (e) {
    console.error("[ORDERS] ERROR", e);
    res.status(500).json(err(500, "查询失败: " + e.message));
  }
});

// ===========================================================================
// 当前用户 LicenseKey (给桌面端拿去 wechat-ai-jwt 6001 签 RSA JWT)
// ===========================================================================
app.get("/api/payment/license", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const [rows] = await pool.query(
      "SELECT LicenseKey, Plan, ActivatedAt, ExpiresAt FROM Licenses WHERE UserId = ? AND Revoked = 0 ORDER BY ExpiresAt DESC LIMIT 1",
      [userId]
    );
    if (!rows || rows.length === 0) {
      return res.json(ok({ license: null }));
    }
    res.json(ok({ license: rows[0] }));
  } catch (e) {
    console.error("[LICENSE] ERROR", e);
    res.status(500).json(err(500, "查询失败: " + e.message));
  }
});

// 全局错误处理
app.use((err, req, res, next) => {
  console.error("[UNHANDLED]", err);
  res.status(500).json(err(500, "服务异常: " + err.message));
});

app.listen(PORT, () => {
  console.log(`[WECHATBOT-PAYMENT] listening on ${PORT} (v1.0.0)`);
});