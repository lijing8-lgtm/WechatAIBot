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
// 鉴权: JWT HS256, 24h 过期 (微客三服务共用同一 secret = 同产品线单点登录设计;
//   与 aicheck-auth 的 secret **相互独立** — 9/29 ECS 取证实锤, 两产品 token 互不可用)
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
// 短信通道缺失时是否允许"开发直通"(把验证码打到日志, 不真发短信)。
//   生产必须显式 SMS_DEV_MODE=1 才允许 —— 否则宁可不发, 也不能假报"已发送"。
const SMS_DEV_MODE = process.env.SMS_DEV_MODE === "1";
if (!YUNPIAN_API_KEY && !SMS_DEV_MODE) {
  console.error("[FATAL-CONFIG] YUNPIAN_API_KEY 为空: 所有注册/改密验证码都发不出去。请配置 .env 或显式 SMS_DEV_MODE=1(仅开发)。");
}
const crypto = require("crypto");

// ========================================================================
// 短信验证码（内存版, 生产换 Redis）
// ========================================================================
const smsCodes = new Map(); // phone -> { code, expiresAt, purpose, sentAt }
const SMS_EXPIRES_SEC = 5 * 60;
const RATE_LIMIT_SEC = 60;

// 验证码必须用 CSPRNG (Math.random 不是密码学安全随机, 状态可被反推)
function genCode() {
  return crypto.randomInt(100000, 1000000).toString();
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

// 验证码尝试次数上限 (旧实现零限次: 5 分钟窗口内可以无限猜 6 位码)
const SMS_MAX_ATTEMPTS = 5;

// 定长常量时间比较 (避免按字符提前返回的时序泄漏)
function safeEqual(a, b) {
  const ba = Buffer.from(String(a || ""));
  const bb = Buffer.from(String(b || ""));
  if (ba.length !== bb.length) return false;
  return crypto.timingSafeEqual(ba, bb);
}

// 只校验, 不消费 (保留给需要"先校验后落库"的调用方用)
function verifyCode(phone, code, purpose) {
  const r = smsCodes.get(phone);
  if (!r) return { ok: false, message: "请先发送验证码" };
  if (r.expiresAt < Date.now()) {
    smsCodes.delete(phone);
    return { ok: false, message: "验证码已过期" };
  }
  if (purpose && r.purpose !== purpose) return { ok: false, message: "验证码用途不匹配" };
  if (!safeEqual(r.code, code)) {
    r.attempts = (r.attempts || 0) + 1;
    if (r.attempts >= SMS_MAX_ATTEMPTS) {
      smsCodes.delete(phone); // 猜错太多次: 直接作废, 必须重新获取
      console.warn(`[SMS] phone=${maskPhone(phone)} 尝试超限(${SMS_MAX_ATTEMPTS}), 验证码已作废`);
      return { ok: false, message: "验证码错误次数过多, 请重新获取验证码" };
    }
    return { ok: false, message: "验证码错误" };
  }
  return { ok: true };
}

// 校验 + 一次性消费 (同步完成, 中间没有 await)。
//   旧实现是"verifyCode → 若干次 await(查库/bcrypt) → smsCodes.delete",
//   两个并发请求可以同时通过校验 = 同一验证码用两次 (TOCTOU)。
//   现在校验通过就**立刻删除**, 之后的 await 期间码已不存在。
function consumeCode(phone, code, purpose) {
  const v = verifyCode(phone, code, purpose);
  if (v.ok) smsCodes.delete(phone);
  return v;
}

async function sendSms(phone, code) {
  if (!YUNPIAN_API_KEY) {
    // 旧实现: 无 key 时把验证码打进日志, 接口照样回 "验证码已发送" →
    //   用户永远收不到码(注册全废), 而验证码还明文躺在日志里。
    //   现在只有显式 SMS_DEV_MODE=1 (仅开发) 才允许直通, 生产直接报错。
    if (!SMS_DEV_MODE) {
      throw new Error("短信通道未配置(YUNPIAN_API_KEY 为空)");
    }
    console.log(`[SMS-DEV] phone=${String(phone).slice(0, 3)}****${String(phone).slice(-4)} code=${code} (SMS_DEV_MODE=1, 仅开发)`);
    return { dev: true };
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
    req.user = jwt.verify(token, JWT_SECRET, { algorithms: ["HS256"] });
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
// 推荐返佣 (老板 9/18 拍板): 注册绑推荐人 → 被推荐人每笔实付, 推荐人拿 首单20%/续费10%
// 冻结7天(覆盖退款窗口), 提现门槛¥50, 抵扣续费在 payment 服务做。
// 余额全部派生 (账本 append-only), 与 payment 服务 referral-common.js 的口径必须一致:
//   可用 = Σ佣金(未冲销且已解冻) − Σ订单抵扣(PAID 或 24h内PENDING) − Σ提现(PENDING+PAID)
// ========================================================================
const REFERRAL_RATE_FIRST = parseFloat(process.env.REFERRAL_RATE_FIRST || "0.20");
const REFERRAL_RATE_RENEW = parseFloat(process.env.REFERRAL_RATE_RENEW || "0.10");
const COMMISSION_FREEZE_DAYS = parseInt(process.env.COMMISSION_FREEZE_DAYS || "7", 10);
const WITHDRAW_MIN = parseFloat(process.env.WITHDRAW_MIN || "50");
// v5.9.27 (9/23 审计): 代码里的旧默认 /register 页面不存在(nginx 404)。
//   生产 .env 用的是 /microai/register.html (网页注册页, 支持 ?ref= 预填推荐码), 默认值对齐它。
const REF_LINK_BASE = process.env.REF_LINK_BASE || "https://dingdang.asia/microai/register.html";
const REF_CODE_ALPHABET = "23456789ABCDEFGHJKMNPQRSTUVWXYZ"; // 32个无歧义字符 (去 0/O/1/I/L)
const round2 = (n) => Math.round(n * 100) / 100;

function maskPhone(p) {
  const s = String(p || "");
  return s.length >= 7 ? s.slice(0, 3) + "****" + s.slice(-4) : s;
}

// 给没有推荐码的用户生成 (8位无歧义大写, 唯一索引兜底并发)
async function ensureRefCode(userId) {
  const [rows] = await pool.query("SELECT ReferralCode FROM Users WHERE Id = ? LIMIT 1", [userId]);
  if (rows[0] && rows[0].ReferralCode) return rows[0].ReferralCode;
  for (let i = 0; i < 5; i++) {
    let code = "";
    for (let j = 0; j < 8; j++) code += REF_CODE_ALPHABET[crypto.randomInt(0, REF_CODE_ALPHABET.length)];
    const [r] = await pool.query("UPDATE Users SET ReferralCode = ? WHERE Id = ? AND ReferralCode IS NULL", [code, userId]);
    if (r.affectedRows === 1) return code;
  }
  const [again] = await pool.query("SELECT ReferralCode FROM Users WHERE Id = ? LIMIT 1", [userId]);
  if (again[0] && again[0].ReferralCode) return again[0].ReferralCode;
  throw new Error("推荐码生成失败(重试5次撞唯一索引)");
}

// 绑定推荐人: 先到先得, 绑后不可改; 自己绑自己/已绑/码不存在 → 拒
async function bindReferrer(conn, userId, code) {
  const clean = String(code || "").trim().toUpperCase();
  if (!clean) return { ok: false, message: "推荐码不能为空" };
  const [owner] = await conn.query("SELECT Id FROM Users WHERE ReferralCode = ? LIMIT 1", [clean]);
  if (!owner || owner.length === 0) return { ok: false, message: "推荐码不存在" };
  if (owner[0].Id === userId) return { ok: false, message: "不能填自己的推荐码" };
  const [r] = await conn.query("UPDATE Users SET ReferrerId = ? WHERE Id = ? AND ReferrerId IS NULL", [owner[0].Id, userId]);
  if (r.affectedRows === 0) return { ok: false, message: "已绑定过推荐人, 不能修改" };
  await conn.query("UPDATE Users SET ReferralCount = ReferralCount + 1 WHERE Id = ?", [owner[0].Id]);
  return { ok: true, referrerId: owner[0].Id };
}

// 余额派生 (口径见顶部注释; payment 服务下单抵扣用同一口径)
async function referralBalances(userId, conn) {
  const c = conn || pool;
  const [[pos]] = await c.query(
    `SELECT COALESCE(SUM(Amount),0) AS amt FROM Commissions
     WHERE UserId = ? AND Status IN ('FROZEN','AVAILABLE') AND (Status = 'AVAILABLE' OR UnlockAt <= NOW(6))`, [userId]);
  const [[off]] = await c.query(
    `SELECT COALESCE(SUM(CommissionUsed),0) AS amt FROM Orders
     WHERE Hwid = ? AND CommissionUsed IS NOT NULL
       AND (Status = 'PAID' OR (Status = 'PENDING' AND CreatedAt > DATE_SUB(NOW(6), INTERVAL 24 HOUR)))`, [`uid:${userId}`]);
  const [[pay]] = await c.query(
    `SELECT COALESCE(SUM(CASE WHEN Status='PENDING' THEN Amount ELSE 0 END),0) AS pending,
            COALESCE(SUM(CASE WHEN Status='PAID' THEN Amount ELSE 0 END),0) AS paid
     FROM PayoutRequests WHERE UserId = ? AND Status IN ('PENDING','PAID')`, [userId]);
  const [[agg]] = await c.query(
    `SELECT COALESCE(SUM(CASE WHEN Status != 'REVERSED' THEN Amount ELSE 0 END),0) AS earned,
            COALESCE(SUM(CASE WHEN Status = 'FROZEN' AND UnlockAt > NOW(6) THEN Amount ELSE 0 END),0) AS frozen
     FROM Commissions WHERE UserId = ?`, [userId]);
  return {
    available: Math.max(0, round2(pos.amt - off.amt - pay.pending - pay.paid)),
    frozen: round2(agg.frozen),
    total_earned: round2(agg.earned),
    offset_used: round2(off.amt),
    pending_payout: round2(pay.pending),
    paid_payout: round2(pay.paid),
  };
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

// 只有"请求确实来自本机(nginx 反代)"时才采信 X-Forwarded-For。
//   旧实现无条件信任 XFF → 任何人每次请求换一个 XFF 就能绕过 IP 风控
//   (_ipRegisterCount 按 IP 计数形同虚设 → 免费短信被刷 = 真金白银的短信任性消费)。
function getClientIp(req) {
  const remote = (req.socket && req.socket.remoteAddress) || "";
  const isLoopback =
    remote === "127.0.0.1" || remote === "::1" || remote === "::ffff:127.0.0.1";
  if (isLoopback) {
    const xff = (req.headers["x-forwarded-for"] || "").toString().split(",")[0].trim();
    if (xff) return xff;
    const xri = (req.headers["x-real-ip"] || "").toString().trim();
    if (xri) return xri;
  }
  return remote || "unknown";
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

// 只读判断: 该号码是否在 24h 注册冷静期内。**绝不写状态**。
//   旧实现 (checkPhoneCooldown) 在判断的同时就把时间戳写下去, 而调用点在校验验证码之前:
//     ① 用户验证码输错一次 → 被"该手机号 24h 内已注册"锁死 24 小时;
//     ② 任何人拿别人手机号随便 POST 一次 → 把该号码的注册入口烧掉 24h (批量封号式 DoS)。
function isPhoneInRegisterCooldown(phone) {
  const last = _phoneRegisterAt.get(phone);
  if (!last) return false;
  return (Math.floor(Date.now() / 1000) - last) < PHONE_REGISTER_COOLDOWN_SEC;
}
// 冷静期唯一写入口: 只在**注册真的成功**之后调用
function markPhoneRegistered(phone) {
  _phoneRegisterAt.set(phone, Math.floor(Date.now() / 1000));
}

// 内存限流表定期清理。
//   旧实现只在"下次访问同一个 key"时才可能删, 且 ip/phone 两个 Map 从不删 →
//   每个见过的 IP/手机号都永久驻留 (3.4GB 小机器上被刷就 OOM, OOM 期间全员发不出短信)。
const _sweepTimer = setInterval(() => {
  const now = Date.now();
  for (const [k, v] of smsCodes.entries()) {
    if (!v || v.expiresAt < now) smsCodes.delete(k);
  }
  for (const [k, v] of _ipRegisterCount.entries()) {
    if (!v || now > v.resetAt) _ipRegisterCount.delete(k);
  }
  for (const [k, v] of _loginFails.entries()) {
    if (!v || now > v.resetAt) _loginFails.delete(k);
  }
  const cutoff = Math.floor(now / 1000) - PHONE_REGISTER_COOLDOWN_SEC;
  for (const [k, ts] of _phoneRegisterAt.entries()) {
    if (ts < cutoff) _phoneRegisterAt.delete(k);
  }
}, 10 * 60 * 1000);
if (_sweepTimer.unref) _sweepTimer.unref();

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
    // v5.9.27 (9/23 审计): 客户端「忘记密码」页发 purpose="forgot" (App.svelte sendSmsCode("forgot")),
    //   白名单原来只有 register/change_password → 忘记密码连验证码都发不出, 全断。补上 forgot。
    if (!["register", "change_password", "forgot"].includes(p))
      return res.status(400).json(err(400, "purpose 必须是 register 或 change_password"));

// send-sms 注册场景: 加 IP 风控

    // 改密/找回场景: 必须已注册才发（防止枚举; 不存在时也回 sent:true, 不暴露"没注册过"）
    if (p === "change_password" || p === "forgot") {
      const [rows] = await pool.query("SELECT Id FROM Users WHERE PhoneOrEmail = ? LIMIT 1", [phone]);
      if (rows.length === 0) {
        console.log(`[SEND-SMS] change_password phone=${maskPhone(phone)} 不存在 → 防枚举`);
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
    console.log(`[SEND-SMS] phone=${maskPhone(phone)} purpose=${p} 验证码已发送`);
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
    // v5.9.27 (9/23 审计): 客户端 v5.9.25 及以前发的参数名是 referralCode (auth.rs register),
    //   服务端只读 ref → 推荐关系从上线起就没绑上过 (生产 Users.ReferrerId 全 NULL 实锤)。
    //   两个参数名都收, 推荐链接 ?ref= 与客户端字段都不断。
    const ref = String((req.body && (req.body.ref || req.body.referralCode)) || "").trim();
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
    //   v5.8.10: 这里只**判断**, 不写冷静期 (旧码在此就把号码锁 24h → 验证码输错也锁, 还能被恶意烧号)
    if (isPhoneInRegisterCooldown(phone)) {
      console.log(`[REGISTER] phone=${maskPhone(phone)} 24h 内已注册过, 拒`);
      return res.status(429).json(err(429, "该手机号 24h 内已注册, 请直接登录或换号注册"));
    }

    // 校验验证码 (校验通过即消费, 同码不可复用)
    const v = consumeCode(phone, smsCode, "register");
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
    let result;
    try {
      [result] = await pool.query(
        "INSERT INTO Users (PhoneOrEmail, PasswordHash, CreatedAt) VALUES (?, ?, NOW(6))",
        [phone, hash]
      );
    } catch (e) {
      // 并发注册同号时, 靠唯一索引兜底 (旧码只先 SELECT 再 INSERT, 两个并发请求会各插一行,
      // 之后 SELECT ... LIMIT 1 随机命中其中一个账号 = 客户"登进去看不到自己的套餐")
      if (e && (e.code === "ER_DUP_ENTRY" || String(e.message).includes("Duplicate entry"))) {
        return res.status(409).json(err(409, "该手机号已注册, 请直接登录"));
      }
      throw e;
    }
    const userId = result.insertId;
    // 注册成功才登记 24h 冷静期 (唯一写入口)
    markPhoneRegistered(phone);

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

    // 推荐码绑定 (老板 9/18): 注册请求带 ref=推荐码 → 先到先得绑 ReferrerId (失败不影响注册本身)
    if (ref) {
      try {
        const b = await bindReferrer(pool, userId, ref);
        if (!b.ok) console.log(`[REGISTER] userId=${userId} 推荐码未绑定: ${b.message}`);
        else console.log(`[REGISTER] userId=${userId} 已绑定推荐人 userId=${b.referrerId}`);
      } catch (e) {
        console.warn("[REGISTER] 推荐码绑定异常(不影响注册):", e.message);
      }
    }
    // 新用户立刻有自己的推荐码 (注册即分享; 失败可由 summary 懒生成兜底)
    try { await ensureRefCode(userId); } catch (e) { console.warn("[REGISTER] 生成推荐码失败:", e.message); }

    // 清除验证码
    smsCodes.delete(phone);

    // 自动登录: 颁发 JWT
    const token = jwt.sign(
      { user_id: userId, sub: String(userId), phone },
      JWT_SECRET,
      { expiresIn: JWT_EXPIRES_IN }
    );

    console.log(`[REGISTER] phone=${maskPhone(phone)} userId=${userId} 注册成功`);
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
// 登录防爆破 (旧实现: /api/auth/login **没有任何限流**, 可无限次猜密码;
//   每次还都跑一遍 bcrypt, 顺带把 CPU 打满)。
//   双计数: 同手机号 10 次 / 15 分钟; 同 IP 60 次 / 15 分钟 (宽一些, 避免公司 NAT 误伤)。
const LOGIN_FAIL_MAX_PHONE = parseInt(process.env.LOGIN_FAIL_MAX_PHONE || "10", 10);
const LOGIN_FAIL_MAX_IP = parseInt(process.env.LOGIN_FAIL_MAX_IP || "60", 10);
const LOGIN_WINDOW_MS = 15 * 60 * 1000;
const _loginFails = new Map(); // "p:<phone>" / "i:<ip>" -> {count, resetAt}

function _bumpLoginFail(key, max, now) {
  let e = _loginFails.get(key);
  if (!e || now > e.resetAt) {
    e = { count: 0, resetAt: now + LOGIN_WINDOW_MS };
    _loginFails.set(key, e);
  }
  e.count += 1;
  return e.count;
}
function loginBlocked(phone, ip) {
  const now = Date.now();
  const p = _loginFails.get("p:" + phone);
  if (p && now < p.resetAt && p.count >= LOGIN_FAIL_MAX_PHONE) return true;
  const i = _loginFails.get("i:" + ip);
  if (i && now < i.resetAt && i.count >= LOGIN_FAIL_MAX_IP) return true;
  return false;
}
function noteLoginFail(phone, ip) {
  const now = Date.now();
  const pc = _bumpLoginFail("p:" + phone, LOGIN_FAIL_MAX_PHONE, now);
  const ic = _bumpLoginFail("i:" + ip, LOGIN_FAIL_MAX_IP, now);
  if (pc === LOGIN_FAIL_MAX_PHONE || ic === LOGIN_FAIL_MAX_IP) {
    console.warn(`[LOGIN] 触发登录限流 phone=${maskPhone(phone)} ip=${ip} (phoneFails=${pc} ipFails=${ic})`);
  }
}
function clearLoginFails(phone, ip) {
  _loginFails.delete("p:" + phone);
  _loginFails.delete("i:" + ip);
}

// 用户不存在时也走一次同代价的 bcrypt, 抹平"存在/不存在"的响应时间差 (防用户名枚举)
const LOGIN_DUMMY_HASH = bcrypt.hashSync("dummy-password-for-timing", 10);

app.post("/api/auth/login", async (req, res) => {
  try {
    const { phone, password } = req.body || {};
    if (!phone || !password) {
      return res.status(400).json(err(400, "手机号/密码 不能为空"));
    }
    if (!/^1[3-9]\d{9}$/.test(phone)) {
      return res.status(400).json(err(400, "手机号格式不正确"));
    }
    const req_ip = getClientIp(req);
    if (loginBlocked(phone, req_ip)) {
      return res.status(429).json(err(429, "登录尝试过于频繁, 请 15 分钟后再试"));
    }

    const [rows] = await pool.query(
      "SELECT Id, PhoneOrEmail, PasswordHash FROM Users WHERE PhoneOrEmail = ? LIMIT 1",
      [phone]
    );
    if (!rows || rows.length === 0) {
      await bcrypt.compare(password, LOGIN_DUMMY_HASH); // 同代价, 防枚举
      noteLoginFail(phone, req_ip);
      return res.status(401).json(err(401, "手机号或密码错误"));
    }
    const row = rows[0];
    if (!row.PasswordHash) {
      // 统一话术: 不再用"账号未设置密码"这种可区分账号是否存在/状态的提示
      await bcrypt.compare(password, LOGIN_DUMMY_HASH);
      noteLoginFail(phone, req_ip);
      return res.status(401).json(err(401, "手机号或密码错误"));
    }
    const passOk = await bcrypt.compare(password, row.PasswordHash);
    if (!passOk) {
      noteLoginFail(phone, req_ip);
      return res.status(401).json(err(401, "手机号或密码错误"));
    }
    clearLoginFails(phone, req_ip);

    // 颁发 JWT
    const token = jwt.sign(
      { user_id: row.Id, sub: String(row.Id), phone: row.PhoneOrEmail },
      JWT_SECRET,
      { expiresIn: JWT_EXPIRES_IN }
    );

    // 套餐状态
    const account = await getActiveSubscription(row.Id);

    console.log(`[LOGIN] phone=${maskPhone(phone)} userId=${row.Id} 登录成功, plan=${account.plan || "none"}, days_left=${account.days_left}`);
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

    // 校验验证码 (校验通过即消费)
    const v = consumeCode(phone, smsCode, "change_password");
    if (!v.ok) return res.status(400).json(err(400, v.message));

    const hash = await bcrypt.hash(newPassword, 10);
    await pool.query("UPDATE Users SET PasswordHash = ? WHERE Id = ?", [hash, userId]);

    smsCodes.delete(phone);
    console.log(`[CHANGE-PWD] userId=${userId} phone=${maskPhone(phone)} 密码修改成功`);
    res.json(ok({ changed: true }, "密码修改成功"));
  } catch (e) {
    console.error("[CHANGE-PWD] ERROR", e);
    res.status(500).json(err(500, "服务异常: " + e.message));
  }
});

// ===========================================================================
// 4.5 忘记密码重置 (免 JWT, 靠短信验证码) — v5.9.27 (9/23 审计) 补:
//   客户端 v5.8.x 起就有「忘记密码」页, 调 POST /api/auth/reset-password {phone, smsCode, newPassword}
//   (auth.rs reset_password, 注释声称 8/27 已有此端点 —— 实际服务端从未实现, 全断)。
//   密码强度与 register/change-password 同口径; 验证码 purpose 必须是 send-sms 发的 "forgot"。
// ===========================================================================
app.post("/api/auth/reset-password", async (req, res) => {
  try {
    const { phone, smsCode, newPassword } = req.body || {};
    if (!phone || !smsCode || !newPassword) {
      return res.status(400).json(err(400, "手机号/验证码/新密码 不能为空"));
    }
    if (!/^1[3-9]\d{9}$/.test(phone)) {
      return res.status(400).json(err(400, "手机号格式不正确"));
    }
    if (newPassword.length < 6) return res.status(400).json(err(400, "密码至少 6 位"));
    if (!/[a-zA-Z]/.test(newPassword) || !/[0-9]/.test(newPassword)) {
      return res.status(400).json(err(400, "密码必须包含字母和数字"));
    }
    // 先验号存在再消费验证码: 号不存在时不烧码, 用户换个已注册的号还能用同一条码? 不 ——
    // 码按 phone 存, 换号本来就要重发; 这里先查只是省一次无效消费。
    const [rows] = await pool.query("SELECT Id FROM Users WHERE PhoneOrEmail = ? LIMIT 1", [phone]);
    if (rows.length === 0) {
      // R2-P2-C4 (二轮审计 9/29): 旧响应 404"该手机号尚未注册" = 批量探测微客客户名单的口子
      //   (与 send-sms 的防枚举口径自相矛盾)。改统一 400 话术 — 号不存在时码必然校验失败,
      //   用户看到的错误与"码错了"一致, 无法区分号是否存在; 不烧码语义保持。
      console.log(`[RESET-PWD] phone=${maskPhone(phone)} 未注册 → 防枚举统一话术`);
      return res.status(400).json(err(400, "验证码错误或已过期, 请重新获取"));
    }
    const v = consumeCode(phone, smsCode, "forgot");
    if (!v.ok) return res.status(400).json(err(400, v.message));
    const hash = await bcrypt.hash(newPassword, 10);
    await pool.query("UPDATE Users SET PasswordHash = ? WHERE Id = ?", [hash, rows[0].Id]);
    console.log(`[RESET-PWD] userId=${rows[0].Id} phone=${maskPhone(phone)} 密码重置成功`);
    res.json(ok({ reset: true }, "密码重置成功, 请用新密码登录"));
  } catch (e) {
    console.error("[RESET-PWD] ERROR", e);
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
// 6. JWT 校验 + 套餐状态 (前端轮询; 接口形态与 aicheck-auth 兼容, secret 相互独立)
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

// ===========================================================================
// 7. 推荐返佣 (老板 9/18 拍板): 首单20%/续费10%, 冻结7天, 满50提现
// ===========================================================================

// 我的推荐码/链接 + 佣金余额 + 明细
app.get("/api/referral/summary", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const code = await ensureRefCode(userId);
    const [me] = await pool.query("SELECT ReferralCount FROM Users WHERE Id = ? LIMIT 1", [userId]);
    const balances = await referralBalances(userId);
    const [commissions] = await pool.query(
      `SELECT c.Id, c.Amount, c.Rate, c.Status, c.CreatedAt, c.UnlockAt, u.PhoneOrEmail AS FromPhone
       FROM Commissions c JOIN Users u ON u.Id = c.FromUserId
       WHERE c.UserId = ? ORDER BY c.Id DESC LIMIT 20`, [userId]);
    const [payouts] = await pool.query(
      "SELECT Id, Amount, Status, RequestedAt, ProcessedAt, Note FROM PayoutRequests WHERE UserId = ? ORDER BY Id DESC LIMIT 10", [userId]);
    res.json(ok({
      ref_code: code,
      ref_link: `${REF_LINK_BASE}?ref=${code}`,
      referred_count: me[0] ? me[0].ReferralCount : 0,
      rate_first: REFERRAL_RATE_FIRST,
      rate_renew: REFERRAL_RATE_RENEW,
      freeze_days: COMMISSION_FREEZE_DAYS,
      withdraw_min: WITHDRAW_MIN,
      balance: balances,
      commissions: commissions.map((r) => ({ ...r, FromPhone: maskPhone(r.FromPhone) })),
      payouts,
    }));
  } catch (e) {
    console.error("[REFERRAL-SUMMARY] ERROR", e);
    res.status(500).json(err(500, "服务异常: " + e.message));
  }
});

// 补绑推荐人: 只给"注册时没填/功能上线前的老用户" — 硬约束: 从未付费过才允许
app.post("/api/referral/bind", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const { code } = req.body || {};
    const [me] = await pool.query("SELECT ReferrerId FROM Users WHERE Id = ? LIMIT 1", [userId]);
    if (!me[0]) return res.status(404).json(err(404, "用户不存在"));
    if (me[0].ReferrerId) return res.status(400).json(err(400, "已绑定过推荐人, 不能修改"));
    const [paid] = await pool.query("SELECT COUNT(*) AS n FROM Orders WHERE Hwid = ? AND Status = 'PAID'", [`uid:${userId}`]);
    if (paid[0].n > 0) return res.status(400).json(err(400, "已有付费记录, 不能补绑推荐人"));
    const b = await bindReferrer(pool, userId, code);
    if (!b.ok) return res.status(400).json(err(400, b.message));
    console.log(`[REFERRAL] userId=${userId} 补绑推荐人 userId=${b.referrerId}`);
    res.json(ok({ bound: true, referrer_id: b.referrerId }, "绑定成功"));
  } catch (e) {
    console.error("[REFERRAL-BIND] ERROR", e);
    res.status(500).json(err(500, "服务异常: " + e.message));
  }
});

// 申请提现: 默认全额, 须 ≥¥50 且无进行中的申请; 到账=老板微信手动转账后在后台标记
// ⚠ mysql2 的 conn.release() 不会自动回滚开放事务 —— 带锁的事务回池会锁死后续请求
//   (9/18 HTTP 测试实锤: 余额不足的早退路径曾把佣金表间隙锁到 50s 超时)。
//   所以事务内一律"校验失败就 throw", 由 catch 统一 rollback, 不允许 begin 之后裸 return。
app.post("/api/referral/withdraw", authMiddleware, async (req, res) => {
  const reject400 = (m) => { const e = new Error(m); e.userMessage = m; e.httpStatus = 400; return e; };
  try {
    const userId = req.user.user_id;
    const conn = await pool.getConnection();
    let requested = 0;
    try {
      await conn.beginTransaction();
      // 锁佣金行 + 提现行, 防并发双提
      await conn.query("SELECT Id FROM Commissions WHERE UserId = ? FOR UPDATE", [userId]);
      await conn.query("SELECT Id FROM PayoutRequests WHERE UserId = ? FOR UPDATE", [userId]);
      const [pend] = await conn.query("SELECT Id FROM PayoutRequests WHERE UserId = ? AND Status = 'PENDING' LIMIT 1", [userId]);
      if (pend.length > 0) throw reject400("已有待处理的提现申请, 请等待处理");
      const balances = await referralBalances(userId, conn);
      requested = req.body && req.body.amount !== undefined ? round2(parseFloat(req.body.amount)) : balances.available;
      if (!Number.isFinite(requested) || requested <= 0 || requested > balances.available) {
        throw reject400(`可提现余额不足 (可用 ¥${balances.available})`);
      }
      if (requested < WITHDRAW_MIN) throw reject400(`满 ¥${WITHDRAW_MIN} 才能提现 (当前可提 ¥${balances.available})`);
      await conn.query(
        "INSERT INTO PayoutRequests (UserId, Amount, Status, RequestedAt) VALUES (?, ?, 'PENDING', NOW(6))",
        [userId, requested]);
      await conn.commit();
    } catch (e) {
      await conn.rollback().catch(() => {});
      throw e;
    } finally {
      conn.release();
    }
    console.log(`[REFERRAL] userId=${userId} 申请提现 ¥${requested}`);
    res.json(ok({ requested }, "提现申请已提交"));
  } catch (e) {
    if (e.userMessage) return res.status(e.httpStatus || 400).json(err(e.httpStatus || 400, e.userMessage));
    console.error("[REFERRAL-WITHDRAW] ERROR", e);
    res.status(500).json(err(500, "服务异常: " + e.message));
  }
});

// 全局错误处理
// v5.8.10: 参数名不能叫 err —— 它会把模块级的响应助手 `err()` 遮蔽掉,
//   于是 err(500, ...) 变成"把 Error 对象当函数调用" → TypeError,
//   真正的错误信息与状态码全丢, Express 退回默认处理器 (可能把堆栈吐给客户端)。
app.use((e, req, res, next) => {
  console.error("[UNHANDLED]", e);
  res.status(500).json({ code: 500, message: "服务异常" });
});

app.listen(PORT, "127.0.0.1", () => {
  console.log(`[WECHATBOT-AUTH] listening on ${PORT} (v1.0.0)`);
});