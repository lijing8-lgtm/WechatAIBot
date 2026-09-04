// wechatbot-auth/server.js - 微客 AI 助手 独立认证服务
// 老板 8/25 拍板: 走自己端点, 跟 dingdang-auth 解耦
// 端口: 4460 (跟 dingdong-server 3458 / aicheck-auth 3457 / payment-notify 3401 错开)
// 数据库: weikeai_license (复用, Users/Licenses/Orders 表已存在)
// 端点:
//   POST /api/auth/send-sms          → 发注册/改密验证码 (云片网)
//   POST /api/auth/register          → 手机号+验证码+密码 注册
//   POST /api/auth/login             → 手机号+密码 登录 → JWT
//   POST /api/auth/change-password   → 改密 (JWT + 验证码)
//   GET  /api/auth/me                → 当前用户 + 套餐状态
//   GET  /api/auth/verify            → 校验 JWT + 套餐状态 (前端轮询)
//   GET  /health                     → 健康检查
// 鉴权: JWT HS256, 24h 过期 (跟 aicheck-auth 用同一 secret)
require("dotenv").config();

const express = require("express");
const mysql = require("mysql2/promise");
const bcrypt = require("bcrypt");
const jwt = require("jsonwebtoken");
const axios = require("axios");

const PORT = parseInt(process.env.PORT || "4460");
const JWT_SECRET = process.env.JWT_SECRET; if (!JWT_SECRET) throw new Error("JWT_SECRET env required (发布安全: 不再提供默认值)");
const JWT_EXPIRES_IN = process.env.JWT_EXPIRES_IN || "24h";
const YUNPIAN_API_KEY = process.env.YUNPIAN_API_KEY || "";

// ========================================================================
// 短信验证码（内存版, 生产换 Redis）
// ========================================================================
const smsCodes = new Map(); // phone -> { code, expiresAt, purpose, sentAt }
const SMS_EXPIRES_SEC = 5 * 60;
const RATE_LIMIT_SEC = 60;

function genCode() {
  return Math.floor(100000 + Math.random() * 900000).toString();
}

function setCode(phone, purpose) {
  const last = smsCodes.get(phone);
  if (last && last.sentAt && Date.now() - last.sentAt < RATE_LIMIT_SEC * 1000) {
    return { ok: false, code: 429, message: "请稍后再试" };
  }
  const code = genCode();
  smsCodes.set(phone, {
    code,
    expiresAt: Date.now() + SMS_EXPIRES_SEC * 1000,
    purpose,
    sentAt: Date.now(),
  });
  return { ok: true, code };
}

function verifyCode(phone, code, purpose) {
  const r = smsCodes.get(phone);
  if (!r) return { ok: false, message: "请先发送验证码" };
  if (r.expiresAt < Date.now()) {
    smsCodes.delete(phone);
    return { ok: false, message: "验证码已过期" };
  }
  if (r.code !== code) return { ok: false, message: "验证码错误" };
  if (purpose && r.purpose !== purpose) return { ok: false, message: "验证码用途不匹配" };
  return { ok: true };
}

async function sendSms(phone, code) {
  if (!YUNPIAN_API_KEY) {
    console.log(`[SMS-DEV] phone=${phone} code=${code}`);
    return { dev: true, code };
  }
  const url = "https://sms.yunpian.com/v2/sms/single_send.json";
  const body = new URLSearchParams({
    apikey: YUNPIAN_API_KEY,
    mobile: phone,
    text: `【上海由杉信息】正在进行注册或修改密码操作，您的验证码是${code}`,
  });
  const r = await axios.post(url, body, {
    headers: { "Content-Type": "application/x-www-form-urlencoded" },
    timeout: 10000,
  });
  return { provider: "yunpian", raw: r.data };
}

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
    console.log("[WECHATBOT-AUTH] MySQL OK");
    c.release();
  })
  .catch((e) => console.error("[WECHATBOT-AUTH] MySQL FAIL:", e.message));

// ========================================================================
// 通用响应
// ========================================================================
const ok = (data, message = "ok") => ({ code: 0, message, data });
const err = (code, message, status = 200) => ({ code, message, status });

// 鉴权中间件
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
// 套餐状态查询（复用 Licenses 表）
// ========================================================================
async function getActiveSubscription(userId) {
  try {
    const [rows] = await pool.query(
      `SELECT Id, LicenseKey, UserId, Plan, ActivatedAt, ExpiresAt, Revoked
       FROM Licenses
       WHERE UserId = ? AND Revoked = 0
       ORDER BY ExpiresAt DESC
       LIMIT 1`,
      [userId]
    );
    if (!rows || rows.length === 0) {
      return { active: false, status: "none", reason: "no_license" };
    }
    const row = rows[0];
    const now = new Date();
    const expires = new Date(row.ExpiresAt);
    const expired = expires < now;
    const active = !expired;
    const days_left = Math.max(0, Math.floor((expires - now) / 86400000));

    return {
      active,
      plan: row.Plan,
      period: planToPeriod(row.Plan),
      license_key: row.LicenseKey,
      activated_at: row.ActivatedAt,
      expires_at: row.ExpiresAt,
      status: active ? "active" : "expired",
      days_left,
      ...(expired && { reason: "expired", expired_at: row.ExpiresAt }),
    };
  } catch (e) {
    console.error("[getActiveSubscription] ERROR", e);
    return { active: false, status: "unknown", reason: "query_failed" };
  }
}

function planToPeriod(plan) {
  // monthly -> 30, quarterly -> 90, yearly -> 365
  if (!plan) return "monthly";
  const p = plan.toLowerCase();
  if (p.includes("year")) return "yearly";
  if (p.includes("quarter")) return "quarterly";
  return "monthly";
}

// ========================================================================
// 路由
// ========================================================================
const app = express();
app.use(express.json({ limit: "1mb" }));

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
  res.json(ok({ service: "wechatbot-auth", version: "1.0.0", uptime: process.uptime() }));
});

// ===========================================================================
// 1. 发送验证码
// ===========================================================================

// ============ A39 反 AI 加固: IP + phone 风控 ============
const _ipRegisterCount = new Map();
const _phoneRegisterAt = new Map();
const IP_REGISTER_MAX_PER_HOUR = 5;
const PHONE_REGISTER_COOLDOWN_SEC = 24 * 3600;

function getClientIp(req) {
  return (req.headers["x-forwarded-for"] || req.headers["x-real-ip"] || req.socket.remoteAddress || "")
    .toString().split(",")[0].trim() || "unknown";
}

function checkIpRegisterQuota(ip) {
  const now = Date.now();
  let e = _ipRegisterCount.get(ip);
  if (!e || now > e.resetAt) {
    e = { count: 0, resetAt: now + 3600 * 1000 };
    _ipRegisterCount.set(ip, e);
  }
  e.count += 1;
  return e.count <= IP_REGISTER_MAX_PER_HOUR;
}

function checkPhoneCooldown(phone) {
  const last = _phoneRegisterAt.get(phone);
  const now = Math.floor(Date.now() / 1000);
  if (last && (now - last) < PHONE_REGISTER_COOLDOWN_SEC) return false;
  _phoneRegisterAt.set(phone, now);
  return true;
}

app.post("/api/auth/send-sms", async (req, res) => {
  try {
    const { phone, purpose } = req.body || {};
    if (!phone) return res.status(400).json(err(400, "手机号不能为空"));
    if (!/^1[3-9]\d{9}$/.test(phone))
      return res.status(400).json(err(400, "手机号格式不正确"));
    const p = purpose || "register";
    const req_ip = getClientIp(req);
    if (!checkIpRegisterQuota(req_ip)) {
      console.log(`[SEND-SMS] IP=${req_ip} 注册频率过高, 拒 (anti-bot)`);
      return res.status(429).json(err(429, "注册请求过于频繁, 请 1 小时后再试 (反 AI 加固)"));
    }
    if (!["register", "change_password"].includes(p))
      return res.status(400).json(err(400, "purpose 必须是 register 或 change_password"));

// send-sms 注册场景: 加 IP 风控

    // 改密场景: 必须已注册才发（防止枚举）
    if (p === "change_password") {
      const [rows] = await pool.query("SELECT Id FROM Users WHERE PhoneOrEmail = ? LIMIT 1", [phone]);
      if (rows.length === 0) {
        console.log(`[SEND-SMS] change_password phone=${phone} 不存在 → 防枚举`);
        return res.json(ok({ sent: true }, "验证码已发送"));
      }
    }

    const r = setCode(phone, p);
    if (!r.ok) return res.status(429).json(err(r.code, r.message));

    try {
      await sendSms(phone, r.code);
    } catch (e) {
      console.error("[SEND-SMS] 云片发送失败", e.message);
      return res.status(500).json(err(500, "短信发送失败: " + e.message));
    }
    console.log(`[SEND-SMS] phone=${phone} purpose=${p} 验证码已发送`);
    res.json(ok({ sent: true }, "验证码已发送"));
  } catch (e) {
    console.error("[SEND-SMS] ERROR", e);
    res.status(500).json(err(500, "服务异常: " + e.message));
  }
});

// ===========================================================================
// 2. 注册 (手机号 + 验证码 + 密码)
// ===========================================================================
app.post("/api/auth/register", async (req, res) => {
  try {
    const { phone, smsCode, password } = req.body || {};
    if (!phone || !smsCode || !password) {
      return res.status(400).json(err(400, "手机号/验证码/密码 不能为空"));
    }
    if (!/^1[3-9]\d{9}$/.test(phone)) {
      return res.status(400).json(err(400, "手机号格式不正确"));
    }
    if (password.length < 6) return res.status(400).json(err(400, "密码至少 6 位"));
    if (!/[a-zA-Z]/.test(password) || !/[0-9]/.test(password)) {
      return res.status(400).json(err(400, "密码必须包含字母和数字"));
    }

    // A39 反 AI: 同 phone 24h 内只能 register 一次
    if (!checkPhoneCooldown(phone)) {
      console.log("[REGISTER] phone=" + phone + " 24h 内已注册过, 拒");
      return res.status(429).json(err(429, "该手机号 24h 内已注册, 请明天再试或直接登录"));
    }

    // 校验验证码
    const v = verifyCode(phone, smsCode, "register");
    if (!v.ok) return res.status(400).json(err(400, v.message));

    // 检查手机号是否已注册
    const [existing] = await pool.query(
      "SELECT Id FROM Users WHERE PhoneOrEmail = ? LIMIT 1",
      [phone]
    );
    if (existing.length > 0) {
      return res.status(409).json(err(409, "该手机号已注册, 请直接登录"));
    }

    // 写库
    const hash = await bcrypt.hash(password, 10);
    const [result] = await pool.query(
      "INSERT INTO Users (PhoneOrEmail, PasswordHash, CreatedAt) VALUES (?, ?, NOW(6))",
      [phone, hash]
    );
    const userId = result.insertId;

    // M2(9/4): 体验版自动开通 — 注册即发 7 天/500 条试用 license (Plan='trial')
    try {
      const trialKey = require("crypto").randomUUID();
      await pool.query(
        `INSERT INTO Licenses (LicenseKey, UserId, Plan, ActivatedAt, ExpiresAt, Hwid, Revoked)
         VALUES (?, ?, 'trial', NOW(6), DATE_ADD(NOW(6), INTERVAL 7 DAY), NULL, 0)`,
        [trialKey, userId]
      );
      console.log(`[REGISTER] 体验版已开通 userId=${userId} trialKey=${trialKey}`);
    } catch (e) {
      console.error("[REGISTER] 体验版开通 FAIL:", e.message);
    }

    // 清除验证码
    smsCodes.delete(phone);

    // 自动登录: 颁发 JWT
    const token = jwt.sign(
      { user_id: userId, sub: String(userId), phone },
      JWT_SECRET,
      { expiresIn: JWT_EXPIRES_IN }
    );

    console.log(`[REGISTER] phone=${phone} userId=${userId} 注册成功`);
    res.json({
      code: 0,
      message: "注册成功",
      token,
      user: { id: userId, phone },
      account: await getActiveSubscription(userId),
    });
  } catch (e) {
    console.error("[REGISTER] ERROR", e);
    res.status(500).json(err(500, "注册失败: " + e.message));
  }
});

// ===========================================================================
// 3. 登录 (手机号 + 密码)
// ===========================================================================
app.post("/api/auth/login", async (req, res) => {
  try {
    const { phone, password } = req.body || {};
    if (!phone || !password) {
      return res.status(400).json(err(400, "手机号/密码 不能为空"));
    }
    if (!/^1[3-9]\d{9}$/.test(phone)) {
      return res.status(400).json(err(400, "手机号格式不正确"));
    }

    const [rows] = await pool.query(
      "SELECT Id, PhoneOrEmail, PasswordHash FROM Users WHERE PhoneOrEmail = ? LIMIT 1",
      [phone]
    );
    if (!rows || rows.length === 0) {
      return res.status(401).json(err(401, "手机号或密码错误"));
    }
    const row = rows[0];
    if (!row.PasswordHash) {
      return res.status(401).json(err(401, "账号未设置密码, 无法登录"));
    }
    const passOk = await bcrypt.compare(password, row.PasswordHash);
    if (!passOk) {
      return res.status(401).json(err(401, "手机号或密码错误"));
    }

    // 颁发 JWT
    const token = jwt.sign(
      { user_id: row.Id, sub: String(row.Id), phone: row.PhoneOrEmail },
      JWT_SECRET,
      { expiresIn: JWT_EXPIRES_IN }
    );

    // 套餐状态
    const account = await getActiveSubscription(row.Id);

    console.log(`[LOGIN] phone=${phone} userId=${row.Id} 登录成功, plan=${account.plan || "none"}, days_left=${account.days_left}`);
    res.json({
      code: 0,
      message: "ok",
      token,
      user: { id: row.Id, phone: row.PhoneOrEmail },
      account,
    });
  } catch (e) {
    console.error("[LOGIN] ERROR", e);
    res.status(500).json(err(500, "登录失败: " + e.message));
  }
});

// ===========================================================================
// 4. 修改密码 (JWT + 验证码)
// ===========================================================================
app.post("/api/auth/change-password", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const { smsCode, newPassword } = req.body || {};
    if (!smsCode || !newPassword) {
      return res.status(400).json(err(400, "验证码/新密码 不能为空"));
    }
    if (newPassword.length < 6) return res.status(400).json(err(400, "密码至少 6 位"));
    if (!/[a-zA-Z]/.test(newPassword) || !/[0-9]/.test(newPassword)) {
      return res.status(400).json(err(400, "密码必须包含字母和数字"));
    }

    const [rows] = await pool.query(
      "SELECT Id, PhoneOrEmail FROM Users WHERE Id = ? LIMIT 1",
      [userId]
    );
    if (!rows || rows.length === 0) {
      return res.status(404).json(err(404, "用户不存在"));
    }
    const phone = rows[0].PhoneOrEmail;

    // 校验验证码
    const v = verifyCode(phone, smsCode, "change_password");
    if (!v.ok) return res.status(400).json(err(400, v.message));

    const hash = await bcrypt.hash(newPassword, 10);
    await pool.query("UPDATE Users SET PasswordHash = ? WHERE Id = ?", [hash, userId]);

    smsCodes.delete(phone);
    console.log(`[CHANGE-PWD] userId=${userId} phone=${phone} 密码修改成功`);
    res.json(ok({ changed: true }, "密码修改成功"));
  } catch (e) {
    console.error("[CHANGE-PWD] ERROR", e);
    res.status(500).json(err(500, "服务异常: " + e.message));
  }
});

// ===========================================================================
// 5. 当前用户信息 (JWT + 套餐状态)
// ===========================================================================
app.get("/api/auth/me", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const [rows] = await pool.query(
      "SELECT Id, PhoneOrEmail, WechatName, Scenario, CreatedAt FROM Users WHERE Id = ? LIMIT 1",
      [userId]
    );
    if (!rows || rows.length === 0) return res.status(404).json(err(404, "用户不存在"));
    const user = rows[0];
    const account = await getActiveSubscription(userId);
    res.json(ok({ user, account }));
  } catch (e) {
    console.error("[ME] ERROR", e);
    res.status(500).json(err(500, "服务异常: " + e.message));
  }
});

// ===========================================================================
// 6. JWT 校验 + 套餐状态 (前端轮询, 跟 aicheck-auth 兼容)
// ===========================================================================
app.get("/api/auth/verify", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const account = await getActiveSubscription(userId);
    res.json(ok({ user_id: userId, account }));
  } catch (e) {
    console.error("[VERIFY] ERROR", e);
    res.status(500).json(err(500, "服务异常: " + e.message));
  }
});

// 全局错误处理
app.use((err, req, res, next) => {
  console.error("[UNHANDLED]", err);
  res.status(500).json(err(500, "服务异常: " + err.message));
});

app.listen(PORT, () => {
  console.log(`[WECHATBOT-AUTH] listening on ${PORT} (v1.0.0)`);
});