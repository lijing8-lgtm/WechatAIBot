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
// v3 推荐奖励 (老板 2026-11-25): 注册绑定成功 -> 新号与推荐人各 +700 条永久额度。
//   通道 = ai /internal/quota-bonus (环回 + Bearer INTERNAL_TOKEN, 与 payment 同口径);
//   失败重试一次, 再失败只 [ALERT] 留痕 (条数可人工补, 注册绝不回滚)。
//   现金返佣/提现已取消 (payment 侧计佣/抵扣闸全关; 提现路由下方显式拒绝)。
// ========================================================================
const AI_INTERNAL_URL = process.env.AI_INTERNAL_URL || "http://127.0.0.1:6000";
const REFERRAL_BONUS_MSGS = parseInt(process.env.REFERRAL_BONUS_MSGS || "700", 10);
async function aiQuotaBonus(userIds, amount, productLine) {
  const token = process.env.INTERNAL_TOKEN || "";
  if (!token) throw new Error("INTERNAL_TOKEN 未配置 -> 推荐条数未入账");
  const line = productLine === "wecom" ? "wecom" : "weike"; // 产品线分账: wecom 条数入 wecom 账本
  const r = await axios.post(
    AI_INTERNAL_URL + "/internal/quota-bonus",
    { user_ids: userIds, amount, product_line: line },
    { headers: { Authorization: "Bearer " + token }, timeout: 8000, validateStatus: () => true }
  );
  if (!(r.status >= 200 && r.status < 300) || !r.data || r.data.success !== true) {
    throw new Error("quota-bonus HTTP " + r.status);
  }
  return r.data;
}
async function grantReferralBonus(newUserId, referrerId, productLine) {
  const ids = [newUserId, referrerId];
  try {
    await aiQuotaBonus(ids, REFERRAL_BONUS_MSGS, productLine);
    console.log("[REFERRAL-BONUS] 双方各 +" + REFERRAL_BONUS_MSGS + " 条 uid=" + newUserId + "/" + referrerId + " line=" + (productLine === "wecom" ? "wecom" : "weike"));
  } catch (e1) {
    try {
      await aiQuotaBonus(ids, REFERRAL_BONUS_MSGS, productLine);
      console.log("[REFERRAL-BONUS] 重试成功 uid=" + newUserId + "/" + referrerId);
    } catch (e2) {
      console.error("[ALERT][REFERRAL-BONUS] uid=" + newUserId + "/" + referrerId + " 条数未入账, 需人工补 " + REFERRAL_BONUS_MSGS + " 条: " + e2.message);
    }
  }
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
// 产品线 (2026-11-28 企微版上市, 老板拍板叮当小宝 v3 定价):
//   weike = 微客AI助手 (个人微信, 存量全部) / wecom = 微客企微AI助手。
//   2026-12-06 千牛版上市 (老板定价终令): 第三线 qianniu = 微客AI助手·千牛版 (独立仓独立身份,
//   qn_* SKU; 千牛版不自动发免费证 — 首登无证落 no_license, 客户端走体验版态)。
// 铁律 (向后兼容 100%): 所有未带 X-Product-Line / product_line 的请求一律按 weike ——
//   存量个人微信客户端与服务零感知; 同一手机号跨产品线绝不互用套餐与额度。
// ========================================================================
const PRODUCT_LINES = new Set(["weike", "wecom", "qianniu"]);
function productLineOf(req) {
  const raw = String(
    req.headers["x-product-line"] ||
    (req.body && req.body.product_line) ||
    (req.query && req.query.product_line) ||
    ""
  ).trim().toLowerCase();
  return PRODUCT_LINES.has(raw) ? raw : "weike";
}

// ========================================================================
// 套餐状态查询（复用 Licenses 表, 按 (UserId, ProductLine) 严格分账）
// wecom 特例: 老用户 (含个人微信终身卡) 首次登企微版且名下无 wecom 证 → 自动补发一张
//   Plan='free' 永久免费证, 绝不继承 weike 付费档位 (跨线零串权的根)。
// ========================================================================
async function getActiveSubscription(userId, productLine = "weike") {
  const line = PRODUCT_LINES.has(productLine) ? productLine : "weike";
  try {
    let [rows] = await pool.query(
      `SELECT Id, LicenseKey, UserId, Plan, ActivatedAt, ExpiresAt, Revoked
       FROM Licenses
       WHERE UserId = ? AND ProductLine = ? AND Revoked = 0
       ORDER BY ExpiresAt DESC
       LIMIT 1`,
      [userId, line]
    );
    if (line === "wecom" && (!rows || rows.length === 0)) {
      // 并发首登可能各插一张 free 证: 均为 0 元免费档, 危害为零 (取 ExpiresAt 最新一条), 不加锁
      try {
        const freeKey = require("crypto").randomUUID();
        const [ins] = await pool.query(
          `INSERT INTO Licenses (LicenseKey, UserId, Plan, ProductLine, ActivatedAt, ExpiresAt, Hwid, Revoked)
           VALUES (?, ?, 'free', 'wecom', NOW(6), DATE_ADD(NOW(6), INTERVAL 10 YEAR), NULL, 0)`,
          [freeKey, userId]
        );
        console.log(`[WECOM-FREE] userId=${userId} 首次登企微版自动开通免费层 licenseId=${ins.insertId}`);
        [rows] = await pool.query("SELECT Id, LicenseKey, UserId, Plan, ActivatedAt, ExpiresAt, Revoked FROM Licenses WHERE Id = ?", [ins.insertId]);
      } catch (e) {
        console.error("[WECOM-FREE] 自动开通免费层 FAIL userId=" + userId + ":", e.message);
      }
    }
    if (!rows || rows.length === 0) {
      return { active: false, status: "none", reason: "no_license", product_line: line, wecom_entitled: line === "wecom" };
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
      product_line: line,
      wecom_entitled: line === "wecom",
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
// v5.9.52 (2026-10-01): 4mb —— 知识文档解析要上传文件 (xlsx 3MB → base64 ≈4MB), 由
//   /api/gzh/kb/parse-doc 单点消费, 其余端点体积情不变 (逐类型上限在 ai doc_parse 里收)。
app.use(express.json({ limit: "4mb" }));

// CORS
app.use((req, res, next) => {
  res.setHeader("Access-Control-Allow-Origin", "*");
  res.setHeader("Access-Control-Allow-Methods", "POST,GET,OPTIONS");
  // 2026-11-28 企微版: 追加 X-Product-Line (客户端/网页按产品线带标头, 缺省视为 weike)
  res.setHeader("Access-Control-Allow-Headers", "Content-Type,Authorization,X-Product-Line");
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
    const productLine = productLineOf(req); // 缺省 weike (存量客户端零感知); 企微端带 X-Product-Line: wecom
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

    // v3 (老板 2026-11-25 付费体系定版, 替代 M2/9-4 的「1 天试用证」): 注册发**永久免费层证**
    //   (Plan='free')。闸门在 ai 侧 quota.js: free=20 条/天、0 点(北京)重置、不限月总量。
    //   ExpiresAt=+10 年只让 auth 的 ExpiresAt>NOW 永真; 对外口径「注册即可享受免费试用」,
    //   不出现天数。存量 13 张 trial 证自然到期 → 到期瞬间 ai 降级 free (licenseBlocked v3),
    //   回复永不断; 期间试用额度 (100 条/天) 原样保留, 不追溯改动。
    try {
      const freeKey = require("crypto").randomUUID();
      await pool.query(
        `INSERT INTO Licenses (LicenseKey, UserId, Plan, ProductLine, ActivatedAt, ExpiresAt, Hwid, Revoked)
         VALUES (?, ?, 'free', ?, NOW(6), DATE_ADD(NOW(6), INTERVAL 10 YEAR), NULL, 0)`,
        [freeKey, userId, productLine]
      );
      console.log(`[REGISTER] 免费层已开通 userId=${userId} line=${productLine}`);
    } catch (e) {
      console.error("[REGISTER] 免费层开通 FAIL:", e.message);
    }

    // 推荐码绑定 (v3 改版 老板 2026-11-25: 现金返佣取消, 改「注册成功双方各 +700 条」):
    //   带 ref → 绑 ReferrerId → 新号与推荐人各走 ai /internal/quota-bonus 发 700 条
    //   (bonus_left 永久额度, 跨账期用到完为止; 免费层同样收得到, 月池 Infinity 只吃日闸)。
    //   发放失败只告警不回滚注册; 重试一次。
    if (ref) {
      try {
        const b = await bindReferrer(pool, userId, ref);
        if (!b.ok) console.log(`[REGISTER] userId=${userId} 推荐码未绑定: ${b.message}`);
        else {
          console.log(`[REGISTER] userId=${userId} 已绑定推荐人 userId=${b.referrerId}`);
          grantReferralBonus(userId, b.referrerId, productLine).catch((e) =>
            console.error("[REFERRAL-BONUS] FAIL:", e.message));
        }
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

    console.log(`[REGISTER] phone=${maskPhone(phone)} userId=${userId} 注册成功 line=${productLine}`);
    res.json({
      code: 0,
      message: "注册成功",
      token,
      user: { id: userId, phone },
      product_line: productLine,
      account: await getActiveSubscription(userId, productLine),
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

    // 套餐状态 (按产品线分账: wecom 首登自动补 free 证, 绝不继承 weike 付费档)
    const productLine = productLineOf(req);
    const account = await getActiveSubscription(row.Id, productLine);

    console.log(`[LOGIN] phone=${maskPhone(phone)} userId=${row.Id} 登录成功 line=${productLine}, plan=${account.plan || "none"}, days_left=${account.days_left}`);
    res.json({
      code: 0,
      message: "ok",
      token,
      user: { id: row.Id, phone: row.PhoneOrEmail },
      product_line: productLine,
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
    const productLine = productLineOf(req);
    const account = await getActiveSubscription(userId, productLine);
    res.json(ok({ user, account, product_line: productLine }));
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
    // ai 服务按产品线带 X-Product-Line 查 (同一手机号在两条线各自独立套餐)
    const productLine = productLineOf(req);
    const account = await getActiveSubscription(userId, productLine);
    res.json(ok({ user_id: userId, product_line: productLine, account }));
  } catch (e) {
    console.error("[VERIFY] ERROR", e);
    res.status(500).json(err(500, "服务异常: " + e.message));
  }
});

// ===========================================================================
// 6.5 客户行为统计心跳 (老板 12-08 拍板: 修 Heartbeats 表自建成以来 0 行)
//   客户端 heartbeat.rs 每 30 分钟 POST 当日 fires/replies/kb_hits + hwid。
//   落库口径: 单 App 双端并发 → stats 是两线合并数, 故按 user 取「当前生效执照」
//   (Revoked=0, ExpiresAt 最新, 跨产品线) 的 LicenseId 落, 与 verify 同源取最新证。
//   无生效执照 (未付费/全吊销) → 仍返回 code 0 但不落库 (accepted:false), 避免客户端 warn 刷屏。
// ===========================================================================
app.post("/api/heartbeat", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const b = req.body || {};
    // 计数强制非负整 (客户端已保证, 这里二次护栏防脏数据/越界)
    const clampInt = (v) => {
      const n = Number(v);
      if (!Number.isFinite(n) || n < 0) return 0;
      return Math.min(Math.floor(n), 2147483647);
    };
    const trigger = clampInt(b.trigger_count);
    const reply = clampInt(b.reply_count);
    const kbHit = clampInt(b.kb_hit_count);
    const hwid = typeof b.hwid === "string" ? b.hwid.slice(0, 64) : null;
    // 取当前生效执照 (跨产品线, 最新到期; 与 getActiveSubscription 的 ORDER BY 同口径)
    const [lic] = await pool.query(
      `SELECT Id FROM Licenses
       WHERE UserId = ? AND Revoked = 0
       ORDER BY ExpiresAt DESC LIMIT 1`,
      [userId]
    );
    if (!lic || lic.length === 0) {
      // 无生效执照: 接受请求但不落库 (客户端不关心, 也不该刷 warn)
      return res.json(ok({ accepted: false, reason: "no_active_license" }));
    }
    await pool.query(
      `INSERT INTO Heartbeats (LicenseId, Hwid, WechatVersion, LlmProvider, TriggerCount, ReplyCount, KbHitCount, RecordedAt)
       VALUES (?, ?, NULL, NULL, ?, ?, ?, NOW(6))`,
      [lic[0].Id, hwid, trigger, reply, kbHit]
    );
    res.json(ok({ accepted: true, license_id: lic[0].Id }));
  } catch (e) {
    console.error("[HEARTBEAT] ERROR", e);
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

// v3 永久关闭 (老板 2026-11-25): 现金返佣取消, 推荐奖励改「注册成功双方各 +700 条」(grantReferralBonus)。
//   先插 410 路由拦下一切提现请求; 下方旧实现整段保留作审计参考, 永不可达。
//   (存量 Commissions 实跑为 0 条 ¥0, 无需折发; 表与历史账保留。)
app.post("/api/referral/withdraw", authMiddleware, (req, res) =>
  res.status(410).json(err(410, "推荐返现已停止, 推荐奖励为双方各 700 条永久额度")));

// [v3 停用] 申请提现 (旧实现保留备查): 默认全额, 须 ≥¥50 且无进行中的申请; 到账=老板微信手动转账后在后台标记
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

// ===========================================================================
// 8. 公众号模块 P1 (契约 docs/gzh-p1-contract-20260930.md §1/§3/§4, 2026-09-30)
//   公开: /api/gzh/*   —— 挂 authMiddleware (JWT), 错误形状 {success:false,error} (对齐 ai/gzh 侧)
//   内部: /internal/gzh/* —— loopbackOnly + Bearer INTERNAL_TOKEN 三连环 (照抄 ai L1273-1284 写法),
//         供桥拉租户快照与 ai 按 user_id 查 license (免 JWT)
//   INTERNAL_TOKEN 可空 = internal 口直接 503 (与 ai 行为一致; 部署时从 ai 现行值同步添加, §0)
//   GZH_SECRET_KEY = 32B base64 (aes-256-gcm 密钥), 仅在要写 AppSecret 时必需;
//         给了但解出来不是 32 字节 = 配置错误, 启动即 throw (防半坏状态上线)
// ===========================================================================
const http = require("http");
const https = require("https"); // v5.9.50: 企业微信 access_token 回源用 core https (不经 axios)
const INTERNAL_TOKEN = process.env.INTERNAL_TOKEN || "";
let GZH_SECRET_BUF = null;
if (process.env.GZH_SECRET_KEY) {
  GZH_SECRET_BUF = Buffer.from(String(process.env.GZH_SECRET_KEY), "base64");
  if (GZH_SECRET_BUF.length !== 32)
    throw new Error("GZH_SECRET_KEY 必须 base64 解出 32 字节 (生成: openssl rand -base64 32)");
}
const GZH_BRIDGE = { host: "127.0.0.1", port: Number(process.env.GZH_BRIDGE_PORT) || 6010 }; // §0 桥 (v5.9.58: port 可 env 覆盖, 仅测试桩用)
// v5.9.52: port 加 env 覆盖 (仅测试桩用, 生产不设 = 6000 不变)
const GZH_AI = { host: "127.0.0.1", port: Number(process.env.GZH_AI_PORT) || 6000 };     // §0 ai
const GZH_CALLBACK_BASE = "https://dingdang.asia/wechatbot/gzh/callback/"; // §3 callback_url
// §1 闸: 每用户 ≤5 租户(自营除外) / 每租户 ≤2000 条 / Q≤500 / A≤2000 / Keywords≤500
const GZH_TENANT_MAX = 5;
const GZH_KB_MAX_PER_TENANT = 2000;
const GZH_KB_BATCH_MAX = 50; // §3 kb/upsert ≤50 条/批
const GZH_Q_MAX = 500;
const GZH_A_MAX = 2000;
const GZH_KW_MAX = 500;
// 三端一脑·渠道维度: 条目按渠道发布 (gzh=公众号, qywx=企业微信 预留), 逗号分隔; Channels 列宽 varchar(32)
const GZH_CHANNELS_MAX = 32;
const GZH_CHANNELS_RE = /^(gzh|qywx)(,(gzh|qywx))*$/;
// v5.9.50 企业微信(微信客服)通道: qywx 租户复用 GzhTenants 行 (Kind='qywx', OriginalId=corpid,
//   MsgToken=回调Token, AppSecretCipher=gzhEncrypt(自建应用secret), AppId 留空, QyAesKey=EncodingAESKey)。
// 2026-09-30 两段式契约 (docs/qy-autobind-contract-20260930.md §auth):
//   A) AgentId 全链零消费 → GZH_AGENTID_RE 与 server 侧校验整体移除 (存量 ConfigJson.qy_agentid 残留键不清洗, 无害);
//   B) pending 语义: OriginalId 以 "ww-pending-" 开头 = 待企微校验 (Status=1, 有 Token+AESKey, 可无 Secret)。
//   以下闸与契约 (与桥侧/客户端已约定) 同口径:
const GZH_KINDS = ["gzh", "qywx"];                        // 租户类型白名单 (缺省 gzh)
const GZH_CORPID_RE = /^(ww[A-Za-z0-9_-]{8,32}|wp[A-Za-z0-9_-]{6,32})$/; // corpid: ww 传统 8~32 位, 或 wp 新格式(10/2 真枪实锤: 代开发授权返回 wp 开头 32 位企业ID, 旧正则拒之 → 扫码开通全断 502; 10/4 老板令「一条龙」放行)
const GZH_AESKEY_RE = /^[A-Za-z0-9]{43}$/;                // EncodingAESKey: 恰好 43 位
const GZH_PENDING_PREFIX = "ww-pending-";                 // 两段式 pending 占位前缀 (gzh 租户永不出现)

// ---- AES-256-GCM (node:crypto 原生, 禁 shell) ----
// 密文形状: base64(iv[12B]):base64(tag[16B]):base64(cipher)。AppSecret 只进不回:
// 任何 API/快照一律不回传明文或密文, 只回 secret_set 布尔。
function gzhSecretKey() {
  if (!GZH_SECRET_BUF) {
    const e = new Error("GZH_SECRET_KEY 未配置 (仅写入 AppSecret 时必需)");
    e.httpStatus = 503;
    throw e;
  }
  return GZH_SECRET_BUF;
}
function gzhEncrypt(plain) {
  const iv = crypto.randomBytes(12);
  const c = crypto.createCipheriv("aes-256-gcm", gzhSecretKey(), iv);
  const enc = Buffer.concat([c.update(String(plain), "utf8"), c.final()]);
  return `${iv.toString("base64")}:${c.getAuthTag().toString("base64")}:${enc.toString("base64")}`;
}
// P1 的 API/快照都不解回明文; 本函数留给备用链路 (image/异步链取真 secret 调微信 API)
function gzhDecrypt(cipherStr) {
  const parts = String(cipherStr || "").split(":");
  if (parts.length !== 3) throw new Error("AppSecretCipher 形状损坏");
  const d = crypto.createDecipheriv("aes-256-gcm", gzhSecretKey(), Buffer.from(parts[0], "base64"));
  d.setAuthTag(Buffer.from(parts[1], "base64"));
  return Buffer.concat([d.update(Buffer.from(parts[2], "base64")), d.final()]).toString("utf8");
}

// ---- 环回守卫 + 三连环 (从 ai server.js 照抄, 含 LOOPBACK_ADDRS 集合) ----
const LOOPBACK_ADDRS = new Set(["127.0.0.1", "::1", "::ffff:127.0.0.1"]);
function loopbackOnly(req, res) {
  const ra = (req.socket && req.socket.remoteAddress) || "";
  if (!LOOPBACK_ADDRS.has(ra)) {
    res.status(403).json({ success: false, error: "internal endpoint is loopback-only" });
    return false;
  }
  return true;
}
// 环回 → INTERNAL_TOKEN 未配置 503 → Bearer 不匹配 401 (与 ai /internal/* 三连同文案)
function gzhInternalGate(req, res) {
  if (!loopbackOnly(req, res)) return false;
  if (!INTERNAL_TOKEN) {
    res.status(503).json({ success: false, error: "INTERNAL_TOKEN not configured" });
    return false;
  }
  const auth = (req.headers.authorization || "").replace(/^Bearer\s+/i, "").trim();
  if (auth !== INTERNAL_TOKEN) {
    res.status(401).json({ success: false, error: "unauthorized" });
    return false;
  }
  return true;
}

// ---- 小工具 ----
const gzhErr = (res, status, message) => res.status(status).json({ success: false, error: message });
// 长度闸按"字符"数 (码点计, emoji 算 1 字, 对齐契约 A≤2000 字的语义)
const lenChar = (s) => Array.from(String(s == null ? "" : s)).length;
// channels 归一 (8.5 kb/upsert 与 gzh-admin.js kb-bulk 同形状同口径 —— 两处改动必须同步):
// 缺省/null/'' → 默认 "gzh"; 去全部空格后校验; 非法(不合枚举正则或超列宽 ≤32)返回 null, 由调用方报 400/抛错
function gzhChannelsOf(raw) {
  const s = String(raw == null ? "" : raw).replace(/\s+/g, "") || "gzh";
  if (s.length > GZH_CHANNELS_MAX || !GZH_CHANNELS_RE.test(s)) return null;
  return s;
}
function gzhParseConfig(raw) {
  if (!raw) return {};
  try {
    const o = JSON.parse(raw);
    return o && typeof o === "object" && !Array.isArray(o) ? o : {};
  } catch (e) {
    return {};
  }
}
// JWT 用户归属校验: 只看/只改自己名下租户 (自营 UserId=0, 会员 user_id≥1, 天然不可达)
async function gzhOwnTenant(userId, id) {
  const [rows] = await pool.query(
    "SELECT * FROM GzhTenants WHERE Id = ? AND UserId = ? LIMIT 1",
    [Number(id), Number(userId)]
  );
  return rows[0] || null;
}
// §3 publish/delete: fire-and-forget 通知桥立即重拉快照 (Bearer INTERNAL_TOKEN, 2s 超时;
//   失败仅 console.warn —— 桥侧 TTL 5min 会兜底重拉, 绝不阻塞本服务响应)
function gzhInvalidateBridge() {
  try {
    const body = "{}";
    const req = http.request(
      {
        ...GZH_BRIDGE,
        method: "POST",
        path: "/internal/invalidate",
        headers: {
          "Authorization": "Bearer " + INTERNAL_TOKEN,
          "Content-Type": "application/json",
          "Content-Length": Buffer.byteLength(body),
        },
        timeout: 2000,
      },
      (r) => {
        r.resume(); // 消费掉响应体, 释放 socket
        if (r.statusCode >= 400)
          console.warn(`[GZH] invalidate 桥返回 ${r.statusCode} (TTL 5min 兜底)`);
      }
    );
    req.on("timeout", () => req.destroy(new Error("timeout 2s")));
    req.on("error", (e) => console.warn(`[GZH] invalidate 通知桥失败(TTL 5min 兜底): ${e.message}`));
    req.end(body);
  } catch (e) {
    console.warn(`[GZH] invalidate 通知桥异常: ${e.message}`);
  }
}
function gzhHttpGet(origin, path, timeoutMs) {
  return new Promise((resolve, reject) => {
    const req = http.request(
      { ...origin, method: "GET", path, headers: { "Authorization": "Bearer " + INTERNAL_TOKEN }, timeout: timeoutMs },
      (r) => {
        let body = "";
        r.on("data", (c) => (body += c));
        r.on("end", () => {
          if (r.statusCode !== 200) return reject(new Error(`HTTP ${r.statusCode}: ${String(body).slice(0, 120)}`));
          try { resolve(JSON.parse(body)); } catch (e) { reject(new Error("非 JSON 响应: " + String(body).slice(0, 80))); }
        });
      }
    );
    req.on("timeout", () => req.destroy(new Error(`timeout ${timeoutMs}ms`)));
    req.on("error", reject);
    req.end();
  });
}

// v5.9.52 (10/1 文档解析): 带 body 的 POST 变体 —— 解析要传 base64 文件与 user_id。
//   与 gzhHttpGet 同纪律: 环回 + INTERNAL_TOKEN, 非 2xx 也把 body 片段带进错误 (ai 会给可读 message)。
function gzhHttpJson(origin, method, path, timeoutMs, bodyObj) {
  return new Promise((resolve, reject) => {
    const payload = Buffer.from(JSON.stringify(bodyObj || {}), "utf8");
    const req = http.request(
      {
        ...origin, method, path,
        headers: {
          "Authorization": "Bearer " + INTERNAL_TOKEN,
          "Content-Type": "application/json",
          "Content-Length": payload.length,
        },
        timeout: timeoutMs,
      },
      (r) => {
        let body = "";
        r.on("data", (c) => (body += c));
        r.on("end", () => {
          let parsed = null;
          try { parsed = JSON.parse(body); } catch (_) {}
          if (parsed) return resolve(parsed);   // 4xx/5xx 的 JSON 结构由调用方判 success
          reject(new Error(`HTTP ${r.statusCode}: ${String(body).slice(0, 120)}`));
        });
      }
    );
    req.on("timeout", () => req.destroy(new Error(`timeout ${timeoutMs}ms`)));
    req.on("error", reject);
    req.end(payload);
  });
}

// 8.1 GET /api/gzh/tenants —— 名下租户列表 (§3; secret_set 只回布尔, 永不回明文/密文)
//   v5.9.50: 回显 kind (gzh|qywx) 供控制台区分企业微信/公众号卡片; corpid/original_id 原样回显 (非机密)
//   2026-09-30 契约 §auth.3: 加 pending (OriginalId 以 "ww-pending-" 开头的派生布尔, 前端不自己拼字符串)
app.get("/api/gzh/tenants", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const [rows] = await pool.query(
      `SELECT t.Id, t.Code, t.Name, t.OriginalId, t.Status, t.ConfigJson, t.KbVersion, t.Kind,
              (SELECT COUNT(*) FROM GzhKb k WHERE k.TenantId = t.Id) AS KbCount,
              (t.AppSecretCipher IS NOT NULL AND t.AppSecretCipher <> '') AS SecretSet
       FROM GzhTenants t WHERE t.UserId = ? ORDER BY t.Id ASC`,
      [userId]
    );
    res.json({
      success: true,
      data: rows.map((r) => {
        const cfg = gzhParseConfig(r.ConfigJson);
        return {
          id: r.Id, code: r.Code, name: r.Name, original_id: r.OriginalId, status: r.Status,
          kind: String(r.Kind) === "qywx" ? "qywx" : "gzh",
          pending: String(r.OriginalId).startsWith(GZH_PENDING_PREFIX),
          industry: cfg.industry || "", kefu_picurl: cfg.kefu_picurl || "",
          config: cfg, kb_count: Number(r.KbCount), kb_version: r.KbVersion,
          secret_set: Number(r.SecretSet) === 1,
        };
      }),
    });
  } catch (e) {
    console.error("[GZH-TENANTS] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// 8.2 POST /api/gzh/tenant/save —— upsert (§3)
//   id 有=改自己的; 无=新建(闸 ≤5 + 自动生成 8 位 csprng Code)
//   appsecret 空串/缺省 = 保留旧值 (更新) / 留 NULL (新建); 非空才必需 GZH_SECRET_KEY
//   v5.9.50: 新增 kind("gzh"|"qywx" 缺省"gzh") 与 qy_aes_key。qywx 校验: original_id=corpid、
//   qy_aes_key 恰好 43 位、msg_token 规则同现有、appsecret 新建必填(编辑空=保留)。
//   2026-09-30 两段式契约 §auth.1 改造:
//   - 新建 qywx 且 original_id 空/缺省 → pending 行: Code 先生成, OriginalId="ww-pending-"+code
//     (撞 UX_GzhTenants_Code 重试时占位串随新 code 重算); corpid 格式闸免除; qy_aes_key 仍必填(GET 校验要用);
//     appsecret 允许缺省。
//   - 新建 qywx 显式给 original_id → 现行 corpid 校验 + secret 必填规则原样保留 (acc-qy/自营 seed 兼容)。
//   - 更新 qywx pending 行 → msg_token/qy_aes_key 不可改 (缺省/不一致都拒 400), secret 缺省=允许;
//     带真 corpid 保存即补绑 (走普通 UPDATE, OriginalId 唯一键兜底撞占用 409)。
//   已建租户 kind 不可改; Kind 列永不进 UPDATE。agentid 全链零消费, server 侧不再校验。
const GZH_CODE_ALPHABET = "abcdefghjkmnpqrstuvwxyz23456789"; // 去易歧义字符 i/l/o/1/0 (同推荐码思路)
function gzhGenCode() {
  let s = "";
  for (let i = 0; i < 8; i++) s += GZH_CODE_ALPHABET[crypto.randomInt(0, GZH_CODE_ALPHABET.length)];
  return s;
}
app.post("/api/gzh/tenant/save", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const b = req.body || {};
    const id = b.id != null && b.id !== "" ? Number(b.id) : 0;
    const name = String(b.name == null ? "" : b.name).trim();
    const originalId = String(b.original_id == null ? "" : b.original_id).trim();
    const msgToken = String(b.msg_token == null ? "" : b.msg_token).trim();
    const appid = String(b.appid == null ? "" : b.appid).trim();
    const appsecret = String(b.appsecret == null ? "" : b.appsecret).trim();
    // v5.9.50: kind / qy_aes_key (EncodingAESKey)。kind 非法值直接拒; 缺省 gzh。
    const rawKind = b.kind == null ? "" : String(b.kind).trim().toLowerCase();
    if (rawKind !== "" && !GZH_KINDS.includes(rawKind)) return gzhErr(res, 400, "kind 只能是 gzh 或 qywx");
    const reqKind = rawKind || "gzh";
    const qyAesKey = String(b.qy_aes_key == null ? "" : b.qy_aes_key).trim();

    if (!name || lenChar(name) > 64) return gzhErr(res, 400, "name 必填 (≤64)");
    // 两段式 §auth.1: 仅"新建 qywx 且 original_id 空/缺省"这一种形态放行空值 (pending, 稍后以
    //   "ww-pending-"+code 占位入库); 其余路径必填规则原样不动 (更新带空 original_id 会抹掉占位/真值, 必须拒)。
    const qyPendingCreate = id === 0 && reqKind === "qywx" && originalId === "";
    if (originalId && lenChar(originalId) > 64) return gzhErr(res, 400, "original_id 必填 (≤64)");
    if (!originalId && !qyPendingCreate) return gzhErr(res, 400, "original_id 必填 (≤64)");
    // msg_token: 新建必填; 更新空=保留 (列表接口不回传 token=客户凭据, 编辑 config 时前端拿不到它;
    //   曾按"更新也必填"实现 → 控制台编辑态用 genToken32() 兜底 → 一保存云端换 token 而微信后台还是旧的
    //   → 该号验签全挂=静默炸号事故。两处前端(控制台/客户端)同受此保留语义保护。)
    if (lenChar(msgToken) > 64) return gzhErr(res, 400, "msg_token ≤64");
    if (id === 0 && !msgToken) return gzhErr(res, 400, "msg_token 必填 (新建时)");
    if (lenChar(appid) > 64) return gzhErr(res, 400, "appid ≤64");
    let configJson = null;
    if (b.config !== undefined && b.config !== null) {
      if (typeof b.config !== "object" || Array.isArray(b.config))
        return gzhErr(res, 400, "config 必须是对象 (§2 形状)");
      configJson = JSON.stringify(b.config);
    }

    // 生效 kind: 新建=请求值; 更新=存量值 (kind 不可变, 只用于挑选校验规则)。
    // 更新时先取存量行 (gzhOwnTenant 现含 Kind/QyAesKey), 顺带拒"显式改 kind"。
    let effKind = reqKind;
    let existing = null;
    if (id > 0) {
      existing = await gzhOwnTenant(userId, id);
      if (!existing) return gzhErr(res, 404, "租户不存在或不属于你");
      effKind = String(existing.Kind) === "qywx" ? "qywx" : "gzh";
      if (rawKind !== "" && reqKind !== effKind) return gzhErr(res, 400, "已建租户不允许修改 kind");
    }

    // qywx 专属校验 (按 effKind)。2026-09-30 两段式: agentid 校验整体移除 (AgentId 全链零消费);
    //   新建路按 original_id 是否给了真 corpid 分成显式路(现行规则原样)与 pending 路(免 corpid 闸、免 secret)。
    if (effKind === "qywx") {
      if (id === 0 && originalId === "") {
        // pending 新建: corpid 格式闸免除; aes 必填 (GET 回调校验要用); secret 允许缺省
        if (!GZH_AESKEY_RE.test(qyAesKey))
          return gzhErr(res, 400, "kind=qywx 新建: qy_aes_key 必须是恰好 43 位 [A-Za-z0-9]");
      } else {
        if (!GZH_CORPID_RE.test(originalId))
          return gzhErr(res, 400, "kind=qywx: original_id 必须是合法 corpid (ww 开头 8~32 位)");
        if (id === 0) {
          if (!GZH_AESKEY_RE.test(qyAesKey))
            return gzhErr(res, 400, "kind=qywx 新建: qy_aes_key 必须是恰好 43 位 [A-Za-z0-9]");
          if (!appsecret)
            return gzhErr(res, 400, "kind=qywx 新建: appsecret 必填 (编辑时可留空=保留)");
        } else if (qyAesKey !== "" && !GZH_AESKEY_RE.test(qyAesKey)) {
          // 更新: 空=保留(不校验也不 SET); 非空才要求合法 43 位
          return gzhErr(res, 400, "kind=qywx: qy_aes_key 非空时必须是恰好 43 位 [A-Za-z0-9]");
        }
        // pending 行保护 (§auth.1 / 状态语义): 待企微校验期间 Token/EncodingAESKey 是 GET 校验的
        //   唯一凭据, 不可**改成别的值** —— 非空且与存量不一致才拒。
        //   ⚠ 空值必须放行=「空=保留」: 列表接口按设计不回传这两个凭据, 两前端(控制台/客户端)第二步
        //     「完成绑定」只能发空串; 若把空也判成"改", 完成绑定 100% 400 (集成复核抓出, 测试已钉死)。
        //   (注: "ww-pending-abcdefgh" 恰好也过 GZH_CORPID_RE, 编辑态原样回传占位串即走此守卫。)
        if (id > 0 && String(existing.OriginalId).startsWith(GZH_PENDING_PREFIX) &&
            ((msgToken !== "" && msgToken !== String(existing.MsgToken)) ||
             (qyAesKey !== "" && qyAesKey !== String(existing.QyAesKey == null ? "" : existing.QyAesKey))))
          return gzhErr(res, 400, "pending 期 Token 与 EncodingAESKey 不可改（留空即可，原值自动保留）");
      }
    }

    let cipher = null;
    if (appsecret) {
      try { cipher = gzhEncrypt(appsecret); }
      catch (e) { if (e.httpStatus) return gzhErr(res, e.httpStatus, e.message); throw e; }
    }

    if (id > 0) {
      const sets = ["Name = ?", "OriginalId = ?"];
      const vals = [name, originalId];
      // token/appid 与 appsecret 同构「空=保留」(列表接口不回传这两个客户凭据字段, 无条件覆盖会抹掉存量值)
      if (msgToken !== "") { sets.push("MsgToken = ?"); vals.push(msgToken); }
      if (appid !== "") { sets.push("AppId = ?"); vals.push(appid); }
      if (configJson != null) { sets.push("ConfigJson = ?"); vals.push(configJson); }
      if (cipher) { sets.push("AppSecretCipher = ?"); vals.push(cipher); } // 空=保留旧值, 不碰该列
      // v5.9.50: qy_aes_key 与 token/secret 同构「空=保留」; 仅 qywx 行才写; Kind 永不进 UPDATE (不可变)
      if (effKind === "qywx" && qyAesKey !== "") { sets.push("QyAesKey = ?"); vals.push(qyAesKey); }
      vals.push(id, userId);
      try {
        const [r] = await pool.query(`UPDATE GzhTenants SET ${sets.join(", ")} WHERE Id = ? AND UserId = ?`, vals);
        // ⚠ affectedRows=0 ≠ 不存在: MySQL 计的是"值真变了"的行数, 全等值更新(用户开编辑页直接点保存)也是 0。
        //   曾据此直接 404「租户不存在或不属于你」=误伤无变更保存(集成复核抓出)。改回查一次存在性再判。
        if (!r.affectedRows) {
          const again = await gzhOwnTenant(userId, id);
          if (!again) return gzhErr(res, 404, "租户不存在或不属于你");
        }
      } catch (e) {
        if (e && e.code === "ER_DUP_ENTRY")
          return gzhErr(res, 409, String(e.message).includes("OriginalId") ? "original_id 已被占用" : "唯一键冲突");
        throw e;
      }
      console.log(`[GZH-SAVE] userId=${userId} tenant=${id} kind=${effKind} 更新 secretTouched=${!!cipher} aesTouched=${effKind === "qywx" && qyAesKey !== ""}`);
      // v5.9.51 两段式: 新建/编辑后立刻通知桥重拉快照 —— 客户建完 pending 马上到企微点「保存」,
      //   桥若还持旧快照 → pending 租户找不到 → GET 校验 403 → 客户看到"校验失败"干等 5 分钟 TTL。
      gzhInvalidateBridge();
      return res.json({ success: true, id, code: existing.Code, callback_url: GZH_CALLBACK_BASE + existing.Code });
    }

    // 新建: 租户数闸 (§1, 每用户 ≤5; 自营 UserId=0 不在用户名下, 天然不占闸)
    const [[{ cnt }]] = await pool.query("SELECT COUNT(*) AS cnt FROM GzhTenants WHERE UserId = ?", [userId]);
    if (cnt >= GZH_TENANT_MAX) return gzhErr(res, 400, `每个会员最多 ${GZH_TENANT_MAX} 个租户`);
    const cfg = configJson != null ? configJson : "{}"; // 新建缺 config → 空对象, 桥按 §2 缺省规则垫自营默认
    for (let i = 0; i < 8; i++) {
      // 8 位 csprng Code, 撞唯一索引重试 (同 ensureRefCode 思路)
      const code = gzhGenCode();
      // pending 行占位 OriginalId 必须随 code 派生: 撞 UX_GzhTenants_Code 重试时换新 code 重算
      const insOriginalId = qyPendingCreate ? GZH_PENDING_PREFIX + code : originalId;
      try {
        const [r] = await pool.query(
          `INSERT INTO GzhTenants (UserId, OriginalId, Code, Name, AppId, AppSecretCipher, MsgToken, Status, ConfigJson, KbVersion, Kind, QyAesKey)
           VALUES (?, ?, ?, ?, ?, ?, ?, 1, ?, 1, ?, ?)`,
          [userId, insOriginalId, code, name, appid, cipher, msgToken, cfg, reqKind, reqKind === "qywx" ? qyAesKey : ""]
        );
        console.log(`[GZH-SAVE] userId=${userId} tenant=${r.insertId} kind=${reqKind} 新建 code=${code} original=${insOriginalId}${qyPendingCreate ? " (pending)" : ""}`);
        // v5.9.51 两段式: 见 8.2 更新路注释 (客户建完 pending 立刻去企微点保存, 桥必须马上能看到该租户)
        gzhInvalidateBridge();
        return res.json({ success: true, id: r.insertId, code, callback_url: GZH_CALLBACK_BASE + code });
      } catch (e) {
        if (e && e.code === "ER_DUP_ENTRY") {
          if (String(e.message).includes("UX_GzhTenants_Code")) continue; // 只有撞 Code 才重试
          return gzhErr(res, 409, String(e.message).includes("OriginalId") ? "original_id 已被占用" : "唯一键冲突");
        }
        throw e;
      }
    }
    return gzhErr(res, 500, "Code 连续 8 次撞唯一索引, 请重试");
  } catch (e) {
    console.error("[GZH-SAVE] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// 8.3 POST /api/gzh/tenant/delete —— Status=0 + 级联删 GzhKb; 发布闸: 删除即触发快照失效 (§3)
app.post("/api/gzh/tenant/delete", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const id = Number((req.body || {}).id);
    if (!(id > 0)) return gzhErr(res, 400, "id 必填");
    const t = await gzhOwnTenant(userId, id);
    if (!t) return gzhErr(res, 404, "租户不存在或不属于你");
    await pool.query("UPDATE GzhTenants SET Status = 0 WHERE Id = ? AND UserId = ?", [id, userId]);
    const [kb] = await pool.query("DELETE FROM GzhKb WHERE TenantId = ?", [id]);
    console.log(`[GZH-DEL] userId=${userId} tenant=${id} kbDeleted=${kb.affectedRows} → 通知桥快照失效`);
    gzhInvalidateBridge();
    res.json({ success: true, deleted: true, kb_deleted: kb.affectedRows });
  } catch (e) {
    console.error("[GZH-DEL] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// 8.4 GET /api/gzh/kb?tenant_id&kw&offset&limit=50 —— 分页列表 (§3)
app.get("/api/gzh/kb", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const tid = Number(req.query.tenant_id);
    if (!(tid > 0)) return gzhErr(res, 400, "tenant_id 必填");
    const t = await gzhOwnTenant(userId, tid);
    if (!t) return gzhErr(res, 404, "租户不存在或不属于你");
    const kw = String(req.query.kw || "").trim().slice(0, 100);
    const offset = Math.max(0, parseInt(req.query.offset || "0", 10) || 0);
    const limit = Math.min(200, Math.max(1, parseInt(req.query.limit || "50", 10) || 50));
    let where = "TenantId = ?";
    const vals = [tid];
    if (kw) {
      // 转义 LIKE 通配符后只作为参数传入 (不拼字面量进 SQL)
      const like = "%" + kw.replace(/[\\%_]/g, "\\$&") + "%";
      where += " AND (Q LIKE ? OR Keywords LIKE ?)";
      vals.push(like, like);
    }
    const [[{ total }]] = await pool.query(`SELECT COUNT(*) AS total FROM GzhKb WHERE ${where}`, vals);
    const [rows] = await pool.query(
      `SELECT Id, Q, A, Keywords, Channels AS channels, UpdateTime FROM GzhKb WHERE ${where}
       ORDER BY Priority DESC, Id DESC LIMIT ? OFFSET ?`,
      [...vals, limit, offset]
    );
    res.json({
      success: true,
      data: {
        rows: rows.map((r) => ({ id: r.Id, q: r.Q, a: r.A, keywords: r.Keywords, channels: r.channels, updated_at: r.UpdateTime })),
        total: Number(total),
      },
    });
  } catch (e) {
    console.error("[GZH-KB-LIST] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// 8.5 POST /api/gzh/kb/upsert —— ≤50 条/批; 逐条长度闸; 不自动 bump KbVersion (发布是显式动作) (§3)
//   entry 带 id=定向更新 (必须属于该租户); 不带 id=按 Q upsert (UNIQUE(TenantId,Q(128)) 兜底覆盖)
//   entry 可选 channels (gzh/qywx 逗号分隔, 缺省/null → 'gzh'): 同条重推时渠道以本次为准 = 整体覆盖语义
//   (INSERT 列与 ODKU 都带 Channels; 定向 id 更新同样整体覆盖 —— 与 Q/A/Keywords 的"以本次为准"一致)
app.post("/api/gzh/kb/upsert", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const b = req.body || {};
    const tid = Number(b.tenant_id);
    if (!(tid > 0)) return gzhErr(res, 400, "tenant_id 必填");
    const t = await gzhOwnTenant(userId, tid);
    if (!t) return gzhErr(res, 404, "租户不存在或不属于你");
    const entries = Array.isArray(b.entries) ? b.entries : [];
    if (!entries.length || entries.length > GZH_KB_BATCH_MAX)
      return gzhErr(res, 400, `entries 必填, ≤${GZH_KB_BATCH_MAX} 条/批`);
    // 全批预检: 有半条不合格就不落库 (避免"灌一半"的尴尬中间态)
    for (let i = 0; i < entries.length; i++) {
      const e0 = entries[i] || {};
      const q = String(e0.q == null ? "" : e0.q).trim();
      const a = String(e0.a == null ? "" : e0.a).trim();
      const kws = String(e0.keywords == null ? "" : e0.keywords).trim();
      if (!q || lenChar(q) > GZH_Q_MAX) return gzhErr(res, 400, `第 ${i + 1} 条: q 必填 (≤${GZH_Q_MAX})`);
      if (!a || lenChar(a) > GZH_A_MAX) return gzhErr(res, 400, `第 ${i + 1} 条: a 必填 (≤${GZH_A_MAX} 字)`);
      if (lenChar(kws) > GZH_KW_MAX) return gzhErr(res, 400, `第 ${i + 1} 条: keywords ≤${GZH_KW_MAX}`);
      // channels 闸: 去空格后枚举正则 + 长度 ≤32 (列宽); 缺省/null/'' → 默认 gzh (gzhChannelsOf 内归一)
      if (gzhChannelsOf(e0.channels) == null)
        return gzhErr(res, 400, `第 ${i + 1} 条: channels 非法 (允许 gzh,qywx 逗号分隔, ≤${GZH_CHANNELS_MAX})`);
    }
    // 条数闸 (§1 每租户 ≤2000; 同用户并发批之间为近似值, 属自助超限, 可接受)
    const [[{ cnt }]] = await pool.query("SELECT COUNT(*) AS cnt FROM GzhKb WHERE TenantId = ?", [tid]);
    if (cnt + entries.length > GZH_KB_MAX_PER_TENANT)
      return gzhErr(res, 400, `租户知识库上限 ${GZH_KB_MAX_PER_TENANT} 条 (当前 ${cnt})`);
    let inserted = 0, replaced = 0, unchanged = 0;
    for (const e0 of entries) {
      const q = String(e0.q).trim(), a = String(e0.a).trim(), kws = String(e0.keywords == null ? "" : e0.keywords).trim();
      const ch = gzhChannelsOf(e0.channels) || "gzh"; // 预检已保证合法, ||"gzh" 仅类型兜底
      if (e0.id != null && e0.id !== "") {
        const [r] = await pool.query(
          "UPDATE GzhKb SET Q = ?, A = ?, Keywords = ?, Channels = ? WHERE Id = ? AND TenantId = ?",
          [q, a, kws, ch, Number(e0.id), tid]
        );
        // ⚠ affectedRows=0 ≠ 不存在: 内容完全没变(用户在行内点保存没改字)也是 0。
        //   曾据此直接 400「条目不存在」=误伤无变更保存(与 tenant/save 同源 bug, 集成复核一并抓出)。回查存在性再判。
        if (!r.affectedRows) {
          const [[{ c2 }]] = await pool.query("SELECT COUNT(*) AS c2 FROM GzhKb WHERE Id = ? AND TenantId = ?", [Number(e0.id), tid]);
          if (!c2) return gzhErr(res, 400, `条目 id=${e0.id} 不存在或不在该租户下`);
          unchanged++;
          continue;
        }
        replaced++;
        continue;
      }
      // 整体覆盖语义: 同条重推时渠道以本次推送为准 (Channels 与 A/Keywords 一样进 ODKU, 不做增量合并)
      const [r] = await pool.query(
        `INSERT INTO GzhKb (TenantId, Q, A, Keywords, Channels) VALUES (?, ?, ?, ?, ?)
         ON DUPLICATE KEY UPDATE A = VALUES(A), Keywords = VALUES(Keywords), Channels = VALUES(Channels)`,
        [tid, q, a, kws, ch]
      );
      // MySQL affectedRows 语义: 1=新插 2=撞 UNIQUE(TenantId,Q) 覆盖 0=内容完全没变
      if (r.affectedRows === 1) inserted++;
      else if (r.affectedRows === 2) replaced++;
      else unchanged++;
    }
    console.log(`[GZH-KB-UPSERT] userId=${userId} tenant=${tid} inserted=${inserted} replaced=${replaced} unchanged=${unchanged} (KbVersion 不动)`);
    res.json({ success: true, ok: true, replaced, inserted, unchanged });
  } catch (e) {
    console.error("[GZH-KB-UPSERT] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// 8.6 POST /api/gzh/kb/delete —— {tenant_id, ids:[]} → {deleted} (§3)
app.post("/api/gzh/kb/delete", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const b = req.body || {};
    const tid = Number(b.tenant_id);
    if (!(tid > 0)) return gzhErr(res, 400, "tenant_id 必填");
    const t = await gzhOwnTenant(userId, tid);
    if (!t) return gzhErr(res, 404, "租户不存在或不属于你");
    const ids = (Array.isArray(b.ids) ? b.ids : []).map(Number).filter((n) => Number.isInteger(n) && n > 0);
    if (!ids.length) return gzhErr(res, 400, "ids[] 必填");
    const [r] = await pool.query(`DELETE FROM GzhKb WHERE TenantId = ? AND Id IN (?)`, [tid, ids]);
    console.log(`[GZH-KB-DEL] userId=${userId} tenant=${tid} deleted=${r.affectedRows}/${ids.length}`);
    res.json({ success: true, deleted: r.affectedRows });
  } catch (e) {
    console.error("[GZH-KB-DEL] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// 8.6b POST /api/gzh/kb/parse-doc —— 知识文档解析 (2026-10-01 老板令「对齐微客AI助手」)
//   网页端没有桌面端的 Rust 本地解析器 → 云端转一道: auth 只管鉴权/归权/转发, 解析与
//   LLM 提炼在 ai /internal/gzh/parse-doc (§额度: 每文件扣 5 条, ai 侧先闸后扣/失败即退)。
//   客户端拿回条目数组后走既有 /api/gzh/kb/upsert 入库 → 发布 (与手工/CSV 同一条路)。
//   ⚠ 消耗公司 AI key 池与客户额度, 必须有 tenant_id (证明是本人租户) 防白嫖。
app.post("/api/gzh/kb/parse-doc", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const b = req.body || {};
    const tid = Number(b.tenant_id);
    if (!(tid > 0)) return gzhErr(res, 400, "tenant_id 必填");
    const t = await gzhOwnTenant(userId, tid);
    if (!t) return gzhErr(res, 404, "租户不存在或不属于你");
    const filename = String(b.filename || "").trim();
    if (!filename) return gzhErr(res, 400, "filename 必填");
    const contentB64 = String(b.content_b64 || "");
    if (!contentB64) return gzhErr(res, 400, "content_b64 必填");
    if (contentB64.length > 6 * 1024 * 1024) return gzhErr(res, 413, "文件过大 (≤4MB)");
    if (!INTERNAL_TOKEN) return gzhErr(res, 503, "INTERNAL_TOKEN not configured");
    const data = await gzhHttpJson(GZH_AI, "POST", "/internal/gzh/parse-doc", 120000, {
      user_id: userId, filename, content_b64: contentB64,
      max_entries: Number(b.max_entries) || 20,
    });
    if (!data || data.success !== true) {
      // ai 侧失败分两类文案: message (429 额度/可读说明) 与 error (400 拒收原因, 如"不支持的类型")
      const msg = (data && (data.message || data.error)) || "解析服务返回异常";
      console.warn(`[GZH-PARSE] userId=${userId} tenant=${tid} file=${filename} ai 拒绝: ${msg}`);
      return gzhErr(res, 502, msg);
    }
    console.log(`[GZH-PARSE] userId=${userId} tenant=${tid} file=${filename} → ${data.entries.length} 条 (扣 ${data.quota?.deducted ?? 0} 条)`);
    res.json({ success: true, entries: data.entries, parsed: data.parsed, quota: data.quota, deducted: data.quota ? data.quota.deducted : 0 });
  } catch (e) {
    console.error("[GZH-PARSE] ERROR", e);
    gzhErr(res, 502, "解析失败 (可能超时或文件格式异常): " + e.message);
  }
});

// 8.6c 发送素材库 (2026-10-01 老板令「发送文件功能对齐微客AI助手」)
//   桌面端语义: 每租户素材库 ≤10 个/≤10MB, 场景说明 ≤60 字; AI 系统提示注入清单,
//   客户索要时 AI 追加 [SEND_FILE:文件名] → 桥上传企微临时素材后以 file/image 消息发出。
//   物理隔绝: 本库只收显式加入的文件; 知识库解析(parse-doc)产物永不入此表。
const GZH_MEDIA_MAX = 10;
const GZH_MEDIA_MAX_BYTES = 3 * 1024 * 1024;  // ⚠ 三处联动: 本值 / auth json limit(4mb, base64 膨胀4/3→实收≈3MB) / nginx client_max_body_size(5m); 调大必须三处同改
const GZH_MEDIA_KINDS = ["file", "image"];
const GZH_MEDIA_EXT_RE = /\.(pdf|docx?|xlsx?|pptx?|txt|md|csv|png|jpe?g|webp|bmp|gif|zip)$/i;

// GET /api/gzh/media?tenant_id=N → { media:[{id,filename,kind,kb_q,size_bytes,created_at}] } (不含内容)
app.get("/api/gzh/media", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const tid = Number(req.query.tenant_id);
    if (!(tid > 0)) return gzhErr(res, 400, "tenant_id 必填");
    const t = await gzhOwnTenant(userId, tid);
    if (!t) return gzhErr(res, 404, "租户不存在或不属于你");
    const [rows] = await pool.query(
      "SELECT Id, Filename, Kind, KbQ, MimeType, SizeBytes, CreatedAt FROM GzhMedia WHERE TenantId = ? ORDER BY Id ASC",
      [tid]
    );
    res.json({
      success: true,
      max: GZH_MEDIA_MAX,
      max_bytes: GZH_MEDIA_MAX_BYTES,
      media: rows.map((r) => ({ id: r.Id, filename: r.Filename, kind: r.Kind, kb_q: r.KbQ, mime_type: r.MimeType, size_bytes: r.SizeBytes, created_at: r.CreatedAt })),
    });
  } catch (e) {
    console.error("[GZH-MEDIA-LIST] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// POST /api/gzh/media/upload —— {tenant_id, filename, content_b64, kb_q?, kind?}
//   kind 缺省按扩展名推断 (图片→image, 其余→file); 同名覆盖 (uniq key 决定)。
app.post("/api/gzh/media/upload", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const b = req.body || {};
    const tid = Number(b.tenant_id);
    if (!(tid > 0)) return gzhErr(res, 400, "tenant_id 必填");
    const t = await gzhOwnTenant(userId, tid);
    if (!t) return gzhErr(res, 404, "租户不存在或不属于你");
    const filename = String(b.filename || "").trim();
    if (!filename || filename.length > 200) return gzhErr(res, 400, "filename 必填 (≤200 字)");
    if (!GZH_MEDIA_EXT_RE.test(filename)) return gzhErr(res, 400, "不支持的文件类型 (" + filename.slice(filename.lastIndexOf(".")) + "); 支持 pdf/doc/docx/xls/xlsx/ppt/pptx/txt/md/csv/zip/图片");
    const kbQ = String(b.kb_q || "").trim().slice(0, 60);
    const contentB64 = String(b.content_b64 || "");
    if (!contentB64) return gzhErr(res, 400, "content_b64 必填");
    const buf = Buffer.from(contentB64, "base64");
    if (!buf.length) return gzhErr(res, 400, "文件内容为空");
    if (buf.length > GZH_MEDIA_MAX_BYTES) return gzhErr(res, 413, "文件超过 3MB 上限");
    let kind = String(b.kind || "").trim().toLowerCase();
    if (!GZH_MEDIA_KINDS.includes(kind)) kind = /\.(png|jpe?g|webp|bmp|gif)$/i.test(filename) ? "image" : "file";
    // 个数闸: 同名覆盖不占新坑
    const [[cnt]] = await pool.query("SELECT COUNT(*) AS cnt FROM GzhMedia WHERE TenantId = ? AND Filename <> ?", [tid, filename]);
    if ((cnt.cnt | 0) >= GZH_MEDIA_MAX) return gzhErr(res, 400, `素材库最多 ${GZH_MEDIA_MAX} 个文件, 请先删除不用的`);
    const md5 = crypto.createHash("md5").update(buf).digest("hex");
    const mime = String(b.mime_type || "").slice(0, 100);
    await pool.query(
      `INSERT INTO GzhMedia (TenantId, Filename, Kind, KbQ, MimeType, SizeBytes, ContentMd5, ContentB64)
       VALUES (?, ?, ?, ?, ?, ?, ?, ?)
       ON DUPLICATE KEY UPDATE Kind=VALUES(Kind), KbQ=VALUES(KbQ), MimeType=VALUES(MimeType), SizeBytes=VALUES(SizeBytes), ContentMd5=VALUES(ContentMd5), ContentB64=VALUES(ContentB64)`,
      [tid, filename, kind, kbQ, mime, buf.length, md5, contentB64]
    );
    console.log(`[GZH-MEDIA-UP] userId=${userId} tenant=${tid} file=${filename} kind=${kind} bytes=${buf.length}`);
    gzhInvalidateBridge();   // 素材清单进快照 → 立即通知桥重拉 (AI 才能看到新素材)
    res.json({ success: true, filename, kind, size_bytes: buf.length });
  } catch (e) {
    console.error("[GZH-MEDIA-UP] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// POST /api/gzh/media/delete —— {tenant_id, id}
app.post("/api/gzh/media/delete", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const b = req.body || {};
    const tid = Number(b.tenant_id);
    const mid = Number(b.id);
    if (!(tid > 0) || !(mid > 0)) return gzhErr(res, 400, "tenant_id 与 id 必填");
    const t = await gzhOwnTenant(userId, tid);
    if (!t) return gzhErr(res, 404, "租户不存在或不属于你");
    const [r] = await pool.query("DELETE FROM GzhMedia WHERE Id = ? AND TenantId = ?", [mid, tid]);
    console.log(`[GZH-MEDIA-DEL] userId=${userId} tenant=${tid} media=${mid} deleted=${r.affectedRows}`);
    gzhInvalidateBridge();
    res.json({ success: true, deleted: r.affectedRows });
  } catch (e) {
    console.error("[GZH-MEDIA-DEL] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// GET /internal/gzh/media/:id —— 桥取素材内容 (三连环; 只回 base64+元数据, 供上传企微临时素材)
app.get("/internal/gzh/media/:id", async (req, res) => {
  if (!gzhInternalGate(req, res)) return;
  try {
    const mid = Number(req.params.id);
    if (!(mid > 0)) return gzhErr(res, 400, "id 非法");
    const [rows] = await pool.query(
      "SELECT Id, TenantId, Filename, Kind, MimeType, SizeBytes, ContentB64 FROM GzhMedia WHERE Id = ? LIMIT 1",
      [mid]
    );
    if (!rows.length) return gzhErr(res, 404, "素材不存在");
    const r = rows[0];
    res.json({ success: true, id: r.Id, tenant_id: r.TenantId, filename: r.Filename, kind: r.Kind, mime_type: r.MimeType, size_bytes: r.SizeBytes, content_b64: r.ContentB64 });
  } catch (e) {
    console.error("[GZH-MEDIA-GET] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// 8.7 POST /api/gzh/tenant/publish —— KbVersion+1, fire-and-forget 通知桥重拉 (§3, 失败忽略 TTL 兜底)
app.post("/api/gzh/tenant/publish", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const id = Number((req.body || {}).id);
    if (!(id > 0)) return gzhErr(res, 400, "id 必填");
    const t = await gzhOwnTenant(userId, id);
    if (!t) return gzhErr(res, 404, "租户不存在或不属于你");
    const [r] = await pool.query("UPDATE GzhTenants SET KbVersion = KbVersion + 1 WHERE Id = ? AND UserId = ?", [id, userId]);
    if (!r.affectedRows) return gzhErr(res, 404, "租户不存在或不属于你");
    const [after] = await pool.query("SELECT KbVersion FROM GzhTenants WHERE Id = ?", [id]);
    console.log(`[GZH-PUBLISH] userId=${userId} tenant=${id} KbVersion=${t.KbVersion}→${after[0].KbVersion} → 通知桥重拉`);
    gzhInvalidateBridge();
    res.json({ success: true, kb_version: after[0].KbVersion });
  } catch (e) {
    console.error("[GZH-PUBLISH] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// 8.8 GET /api/gzh/industries —— 5min 内存缓存转 ai /internal/gzh/corpus-names (§3/§5)
const GZH_INDUSTRIES_TTL_MS = 5 * 60 * 1000;
let _gzhIndustriesCache = { at: 0, data: null };
app.get("/api/gzh/industries", authMiddleware, async (req, res) => {
  try {
    if (!INTERNAL_TOKEN) return gzhErr(res, 503, "INTERNAL_TOKEN not configured");
    if (_gzhIndustriesCache.data && Date.now() - _gzhIndustriesCache.at < GZH_INDUSTRIES_TTL_MS)
      return res.json({ success: true, data: _gzhIndustriesCache.data, cached: true });
    const data = await gzhHttpGet(GZH_AI, "/internal/gzh/corpus-names", 4000);
    if (!Array.isArray(data)) return gzhErr(res, 502, "ai corpus-names 返回形状异常");
    _gzhIndustriesCache = { at: Date.now(), data };
    res.json({ success: true, data });
  } catch (e) {
    console.warn(`[GZH-INDUSTRIES] 转 ai 失败: ${e.message}`);
    gzhErr(res, 502, "行业包服务暂不可用: " + e.message);
  }
});

// 8.9 GET /internal/gzh/snapshot —— 桥快照 (三连环; 仅 Status=1; 不含 AppId/AppSecretCipher) (§4)
//   v5.9.50: 每租户对象加 kind 与 aes_key (aes_key 仅 kind=qywx 有意义, gzh 行给 ""); 快照仍绝不下发 secret/cipher。
//   (aes_key=EncodingAESKey, 桥解企业微信回调所需, 性质同已下发的 msg_token; appsecret 才是机密, 不外发。)
// version 算法 (契约 §4 "MAX(KbVersion)×1e6+行数校验", 实现自由, 可比较新旧):
//   version = MAX(活跃租户的 KbVersion) × 1_000_000 + SUM(活跃租户的 KB 条目行数)
//   · publish 是 KbVersion 唯一写口 → ×1e6 主导, 发布必让版本严格变大;
//   · kb 增删/租户增删改变行数 → 低 6 位随之变化 → 桥据此判"变了/更新了";
//   · 行数超过 999999 才会向高位进位 (全平台十万级条目才会摸到, 远超 P1 规模), 届时改实现即可。
app.get("/internal/gzh/snapshot", async (req, res) => {
  if (!gzhInternalGate(req, res)) return;
  try {
    const [trows] = await pool.query(
      `SELECT Id, Code, OriginalId, UserId, MsgToken, ConfigJson, KbVersion, Kind, QyAesKey
       FROM GzhTenants WHERE Status = 1 ORDER BY Id ASC`
    );
    const [krows] = await pool.query(
      `SELECT k.TenantId, k.Q, k.A, k.Keywords, k.Channels AS channels FROM GzhKb k
       JOIN GzhTenants t ON t.Id = k.TenantId WHERE t.Status = 1
       ORDER BY k.Priority DESC, k.Id ASC`
    );
    // 发送素材元数据 (2026-10-01): 只下 id/filename/kind/kb_q —— 内容走 /internal/gzh/media/:id 单取,
    //   避免快照里塞 base64 (10 个 × 10MB 会把每次快照变成几十 MB)。media 进 version 低位。
    const [mrows] = await pool.query(
      `SELECT m.Id, m.TenantId, m.Filename, m.Kind, m.KbQ FROM GzhMedia m
       JOIN GzhTenants t ON t.Id = m.TenantId WHERE t.Status = 1 ORDER BY m.Id ASC`
    );
    const byTenant = new Map(
      trows.map((t) => [
        t.Id,
        {
          code: t.Code, original_id: t.OriginalId, user_id: t.UserId, msg_token: t.MsgToken,
          kind: String(t.Kind) === "qywx" ? "qywx" : "gzh", aes_key: String(t.Kind) === "qywx" ? t.QyAesKey : "",
          auth_mode: String(t.Kind) === "qywx" && ["suite", "tpl"].includes(gzhParseConfig(t.ConfigJson).qy_mode) ? gzhParseConfig(t.ConfigJson).qy_mode : "self",
          config: gzhParseConfig(t.ConfigJson), kb: [], media: [],
        },
      ])
    );
    for (const k of krows) {
      const tenant = byTenant.get(k.TenantId);
      // channels 原样字符串透传 (逗号分隔枚举, 解析归桥侧) —— 三端一脑第一步
      if (tenant) tenant.kb.push({ q: k.Q, a: k.A, keywords: k.Keywords, channels: k.channels });
    }
    for (const m of mrows) {
      const tenant = byTenant.get(m.TenantId);
      if (tenant) tenant.media.push({ id: m.Id, filename: m.Filename, kind: m.Kind, kb_q: m.KbQ });
    }
    const maxVer = trows.reduce((m, t) => Math.max(m, t.KbVersion), 0);
    // version (2026-10-01 起): MAX(KbVersion)×1e9 + KB行数×1000 + 素材数 —— 三类变化都能体现,
    //   量级余量充足 (KB 行数需 100 万才进位)。桥只在日志/health 观测它, 重拉靠 TTL+invalidate,
    //   故此处只需单调可比, 不承担正确性。
    const version = maxVer * 1000000000 + krows.length * 1000 + Math.min(mrows.length, 999);
    console.log(`[GZH-SNAPSHOT] tenants=${trows.length} kb=${krows.length} media=${mrows.length} maxVer=${maxVer} version=${version}`);
    res.json({ version, tenants: trows.map((t) => byTenant.get(t.Id)) });
  } catch (e) {
    console.error("[GZH-SNAPSHOT] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// 8.10 GET /internal/gzh/license/:user_id —— ai 免 JWT 按 uid 查套餐 (§4)
//   口径与 §6 /api/auth/verify 的 account 完全同源 (同一个 getActiveSubscription → 同一 SQL),
//   只回契约点名的四字段 {plan, active, activated_at, reason}
app.get("/internal/gzh/license/:user_id", async (req, res) => {
  if (!gzhInternalGate(req, res)) return;
  try {
    const uid = Number(req.params.user_id);
    if (!Number.isInteger(uid) || uid <= 0) return gzhErr(res, 400, "user_id 非法");
    // 2026-11-28 企微版: ai 侧可带 ?product_line=wecom / X-Product-Line 按线查证 (缺省 weike = 存量桥零变化)
    //   2026-12-06 千牛版: 第三线 qianniu 同通道查证 (白名单在 getActiveSubscription 内收口)
    const rawLine = String(req.query.product_line || req.headers["x-product-line"] || "").trim().toLowerCase();
    const productLine = rawLine === "wecom" || rawLine === "qianniu" ? rawLine : "weike";
    const account = await getActiveSubscription(uid, productLine);
    res.json({
      plan: account.plan || null,
      active: !!account.active,
      activated_at: account.activated_at || null,
      reason: account.reason || null,
      product_line: productLine,
    });
  } catch (e) {
    console.error("[GZH-LICENSE] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// 8.11 GET /internal/gzh/qy_token?code=<租户code>[&fresh=1] —— 企业微信 access_token (v5.9.50)
//   三连环鉴权与 snapshot 同级 (gzhInternalGate)。桥调微信客服 API 前取 token。
//   进程内缓存 Map<tenantId,{token,exp(绝对ms)}>; 命中且距计划过期>200s 直接回, 否则 (未命中/fresh=1/将过期) 回源。
//   回源: corpid(OriginalId) + gzhDecrypt(AppSecretCipher) → core https GET qyapi gettoken (超时 8s)。
//   绝不打日志 token/secret 明文; appsecret 明文只在函数栈内作 query 参数, 不进任何 log/响应。
//   错误形状: 租户不存在/非 qywx → 404 {success:false,error}; qyapi 报错 → 502 {success:false,errcode,errmsg}。
const _qyTokenCache = new Map(); // tenantId -> { token, exp }
const QY_TOKEN_REFRESH_AHEAD_MS = 200 * 1000; // 距"计划过期点"不足 200s → 回源
const QY_TOKEN_CACHE_MARGIN_MS = 300 * 1000; // 相对微信 expires_in 提前 300s 记为过期 (安全垫)
function qyGetToken(corpid, secret) {
  return qyGetJson(`/cgi-bin/gettoken?corpid=${encodeURIComponent(corpid)}&corpsecret=${encodeURIComponent(secret)}`);
}
app.get("/internal/gzh/qy_token", async (req, res) => {
  if (!gzhInternalGate(req, res)) return;
  try {
    const code = String(req.query.code || "").trim();
    const fresh = String(req.query.fresh || "") === "1";
    if (!code) return gzhErr(res, 400, "code 必填");
    const [rows] = await pool.query(
      "SELECT Id, Kind, Status, OriginalId, AppSecretCipher, ConfigJson FROM GzhTenants WHERE Code = ? LIMIT 1", [code]
    );
    const t = rows[0];
    // 不存在 / 非 qywx / 已停用 → 404 (停用租户不发企业微信 token)
    if (!t || String(t.Kind) !== "qywx" || Number(t.Status) !== 1) return gzhErr(res, 404, "qywx 租户不存在");
    const now = Date.now();
    const ent = _qyTokenCache.get(t.Id);
    if (!fresh && ent && ent.exp - now > QY_TOKEN_REFRESH_AHEAD_MS) {
      console.log(`[QY-TOKEN] tenant=${t.Id} 命中缓存 (剩 ${Math.round((ent.exp - now) / 1000)}s)`);
      return res.json({ success: true, access_token: ent.token, cached: true });
    }
    let secret;
    try {
      secret = gzhDecrypt(t.AppSecretCipher);
    } catch (e) {
      console.warn(`[QY-TOKEN] tenant=${t.Id} 解密 AppSecret 失败: ${e.message}`); // 只报错类型, 不打密文
      return gzhErr(res, 500, "AppSecret 解密失败 (GZH_SECRET_KEY 不匹配或密文损坏)");
    }
    let data;
    const qyCfg = gzhParseConfig(t.ConfigJson);
    const qyMode = qyCfg.qy_mode;
    if (Number(qyCfg.qy_kf_indie) === 1) {
      // 微信客服独立版模式 (10/2 事故实锤: kf 独立后台「企业内部接入」启用即把企业切到独立版,
      //   停用不回切, 联合版 token 调 kf 接口全 95012; 独立版 Secret + 同一套回调三件套 → 桥零改动恢复收发)
      const indieSecret = String(process.env.QY_KF_INDIE_SECRET || "");
      if (!indieSecret) return gzhErr(res, 500, "独立版 Secret 未配置 (QY_KF_INDIE_SECRET)");
      try {
        data = await qyGetToken(t.OriginalId, indieSecret);
      } catch (e) {
        console.warn(`[QY-TOKEN] tenant=${t.Id} 独立版 gettoken 异常: ${e.message}`);
        return res.status(502).json({ success: false, errcode: -1, errmsg: "独立版 gettoken 失败" });
      }
    } else if (qyMode === "suite") {
      // 第三方应用租户: AppSecretCipher 存的是 permanent_code → get_corp_token (100635=码失效/已取消授权 → 404 防桥打转)
      try {
        const tok = await suiteAccessToken("suite", fresh);
        data = await qyPostJson("/cgi-bin/service/get_corp_token?suite_access_token=" + encodeURIComponent(tok), { auth_corpid: t.OriginalId, permanent_code: secret });
        if (data && Number(data.errcode) === 100635) {
          console.warn(`[QY-TOKEN] tenant=${t.Id} permanent_code 失效 (授权已取消?)`);
          return gzhErr(res, 404, "授权已失效，请重新扫码开通");
        }
      } catch (e) {
        console.warn(`[QY-TOKEN] tenant=${t.Id} get_corp_token 异常: ${e.message}`);
        return res.status(e.httpStatus || 502).json({ success: false, errcode: -1, errmsg: String(e.message || "get_corp_token 失败").slice(0, 200) });
      }
    } else {
      // self 自建 + tpl 代开发: gettoken (10/2 深夜终局实锤: 代开发 secret=permanent_code,
      //   微信客服权限企业确认后 kf/account/list errcode:0 真枪通过 → 过渡路(qy_prev_cipher 优先)已移除)
      try {
        data = await qyGetToken(t.OriginalId, secret);
      } catch (e) {
        console.warn(`[QY-TOKEN] tenant=${t.Id} gettoken 异常: ${e.message}`);
        return res.status(502).json({ success: false, errcode: -1, errmsg: String(e.message || "gettoken 失败").slice(0, 200) });
      }
    }
    if (!data || typeof data !== "object") return res.status(502).json({ success: false, errcode: -1, errmsg: "qyapi 响应形状异常" });
    if (!qyOk(data) || !data.access_token) {
      console.warn(`[QY-TOKEN] tenant=${t.Id} qyapi errcode=${data.errcode}`); // 不打 token/secret
      return res.status(502).json({ success: false, errcode: data.errcode != null ? data.errcode : -1, errmsg: String(data.errmsg || "gettoken 失败").slice(0, 200) });
    }
    const expiresIn = Number(data.expires_in) || 7200;
    const exp = now + Math.max(60000, expiresIn * 1000 - QY_TOKEN_CACHE_MARGIN_MS);
    _qyTokenCache.set(t.Id, { token: data.access_token, exp });
    console.log(`[QY-TOKEN] tenant=${t.Id} 回源成功 (expiresIn=${expiresIn}s, 缓存至 ${Math.round((exp - now) / 1000)}s 后)`);
    return res.json({ success: true, access_token: data.access_token });
  } catch (e) {
    console.error("[QY-TOKEN] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// 8.11b GET /internal/gzh/qy_external_token —— 客户联系(外部联系人)API token (2026-10-04)
//   与 qy_token(kf) 分权: 客户联系接口(联系我/客户群发/客户朋友圈)须用「AI自动回复」自建应用的 Secret。
//   凭据只来自 env QY_PROVIDER_CORPID + QY_EXTERNAL_SECRET (600 conf), 缺配置 → 500 (桥侧降级, 不打转)。
//   进程内单槽缓存 (token 全企业共用一份, 非按租户); 绝不打 secret/token 明文。
const _qyExtTokenCache = { token: "", exp: 0 };
app.get("/internal/gzh/qy_external_token", async (req, res) => {
  if (!gzhInternalGate(req, res)) return;
  try {
    const fresh = String(req.query.fresh || "") === "1";
    const corpid = String(process.env.QY_PROVIDER_CORPID || "").trim();
    const secret = String(process.env.QY_EXTERNAL_SECRET || "").trim();
    if (!corpid || !secret) return gzhErr(res, 500, "客户联系凭据未配置 (QY_PROVIDER_CORPID/QY_EXTERNAL_SECRET)");
    const now = Date.now();
    if (!fresh && _qyExtTokenCache.token && _qyExtTokenCache.exp - now > QY_TOKEN_REFRESH_AHEAD_MS) {
      return res.json({ success: true, access_token: _qyExtTokenCache.token, cached: true });
    }
    let data;
    try {
      data = await qyGetToken(corpid, secret);
    } catch (e) {
      console.warn(`[QY-EXT-TOKEN] gettoken 异常: ${e.message}`); // 只报错类型, 不打凭据
      return res.status(502).json({ success: false, errcode: -1, errmsg: "客户联系 gettoken 失败" });
    }
    if (!data || typeof data !== "object" || !qyOk(data) || !data.access_token) {
      console.warn(`[QY-EXT-TOKEN] qyapi errcode=${data && data.errcode}`);
      return res.status(502).json({ success: false, errcode: data && data.errcode != null ? data.errcode : -1, errmsg: String((data && data.errmsg) || "gettoken 失败").slice(0, 200) });
    }
    const expiresIn = Number(data.expires_in) || 7200;
    _qyExtTokenCache.token = data.access_token;
    _qyExtTokenCache.exp = now + Math.max(60000, expiresIn * 1000 - QY_TOKEN_CACHE_MARGIN_MS);
    return res.json({ success: true, access_token: data.access_token });
  } catch (e) {
    console.error("[QY-EXT-TOKEN] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// 8.12 POST /internal/gzh/qy_bind —— 两段式自动绑定回填 (2026-09-30 契约 §auth.2)
//   挂 gzhInternalGate (三连环, 与 snapshot/qy_token 同级)。桥 GET /qy/callback 对 pending 租户
//   解出 receiveid(=corpid) 后调本口回填: OriginalId "ww-pending-<code>" → 真 corpid。
//   body {code, corpid}: corpid 必须过 GZH_CORPID_RE 否则 400。
//   按 Code 找 Kind='qywx' 行 (gzh 行/无此行 → 404):
//     - 已非 pending 且 OriginalId===corpid → 幂等重放 {success:true, already:true}
//     - 已非 pending 且不等 → 409 (不许改绑)
//     - pending → UPDATE ... WHERE Id=? AND OriginalId LIKE 'ww-pending-%'; affectedRows=0=并发抢绑 409;
//       撞 UX_GzhTenants_OriginalId (并发改同一 corpid) → 409 "corpid 已绑定其他租户"。
//   成功回 {success:true, id, tenant_id, already:false} (id=契约 §auth.2 字段名, tenant_id=桥侧消费字段, 双发)。
//   日志 corpid 打码 (留头 5 位); 本口不碰 secret/cipher。
function qyMaskCorpid(c) { return String(c).slice(0, 5) + "***"; }
app.post("/internal/gzh/qy_bind", async (req, res) => {
  if (!gzhInternalGate(req, res)) return;
  try {
    const b = req.body || {};
    const code = String(b.code == null ? "" : b.code).trim();
    const corpid = String(b.corpid == null ? "" : b.corpid).trim();
    if (!code) return gzhErr(res, 400, "code 必填");
    if (!GZH_CORPID_RE.test(corpid)) return gzhErr(res, 400, "corpid 格式非法 (ww 开头 8~32 位)");
    const [rows] = await pool.query(
      "SELECT Id, OriginalId FROM GzhTenants WHERE Code = ? AND Kind = 'qywx' LIMIT 1", [code]
    );
    const t = rows[0];
    if (!t) return gzhErr(res, 404, "qywx 租户不存在");
    if (!String(t.OriginalId).startsWith(GZH_PENDING_PREFIX)) {
      if (t.OriginalId === corpid) {
        console.log(`[QY-BIND] code=${code} tenant=${t.Id} corpid=${qyMaskCorpid(corpid)} 重放=幂等`);
        return res.json({ success: true, already: true, id: t.Id, tenant_id: t.Id });
      }
      return gzhErr(res, 409, "租户已绑定其他 corpid, 不可改绑");
    }
    let r;
    try {
      [r] = await pool.query(
        "UPDATE GzhTenants SET OriginalId = ? WHERE Id = ? AND OriginalId LIKE 'ww-pending-%'",
        [corpid, t.Id]
      );
    } catch (e) {
      if (e && e.code === "ER_DUP_ENTRY") return gzhErr(res, 409, "corpid 已绑定其他租户");
      throw e;
    }
    if (!r.affectedRows) return gzhErr(res, 409, "绑定冲突: pending 状态已变, 请重试");
    console.log(`[QY-BIND] code=${code} tenant=${t.Id} corpid=${qyMaskCorpid(corpid)} 回填成功`);
    res.json({ success: true, already: false, id: t.Id, tenant_id: t.Id });
  } catch (e) {
    console.error("[QY-BIND] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// ===========================================================================
// 员工号侧边栏 AI 草稿 (v5.9.58, 2026-10-13 老板令「员工号侧边栏加上AI自动草稿功能」)
//   场景: 员工在企业微信聊天侧边栏打开本 H5 → JS-SDK 取当前外部联系人 → AI 按租户人设+KB+会话
//   历史起草回复 → 员工在文本框改完「手动发送」(WeCom 侧边栏不允许 API 代发, 合规要求员工确认)。
//   身份: 侧边栏页面由企微注入 ?code=, 服务端用 auth/getuserinfo 换员工 userid (snsapi_base 静默)。
//   鉴权: 页面本身公开 (任何人打开无身份 = 换不到 userid, 拿不到草稿); config/draft 必须以
//         「code 换出的 userid 属于本企业」为闸 —— 无有效 code 一律 401, 不退化为公开 AI 口。
//   凭据: 外部联系人应用 (QY_PROVIDER_CORPID + QY_EXTERNAL_SECRET, 与 kf 分权) 取 corpid/agentid,
//         access_token 走 kf 外部 token 缓存; jsapi/agent ticket 进程内缓存 (7000s)。
//   绝不打 token/secret 明文。
// ===========================================================================
const QY_EXTERNAL_AGENTID = String(process.env.QY_EXTERNAL_AGENTID || "").trim();
const _qyJsapiTicket = { corp: { ticket: "", exp: 0 }, agent: { ticket: "", exp: 0 } };
const QY_TICKET_CACHE_MS = 7000 * 1000; // 官方 7200s, 留 200s 安全边

// 外部联系人应用 access_token (与 /internal/gzh/qy_external_token 同源同缓存)
async function qySidebarExtToken(fresh) {
  const corpid = String(process.env.QY_PROVIDER_CORPID || "").trim();
  const secret = String(process.env.QY_EXTERNAL_SECRET || "").trim();
  if (!corpid || !secret) { const e = new Error("客户联系凭据未配置"); e.httpStatus = 500; throw e; }
  const now = Date.now();
  if (!fresh && _qyExtTokenCache.token && _qyExtTokenCache.exp - now > 200 * 1000) return _qyExtTokenCache.token;
  const j = await qyGetToken(corpid, secret);
  if (!j || !qyOk(j) || !j.access_token) {
    const e = new Error("gettoken 失败 errcode=" + (j && j.errcode)); e.httpStatus = 502; throw e;
  }
  _qyExtTokenCache.token = j.access_token;
  _qyExtTokenCache.exp = now + Math.max(60000, (Number(j.expires_in) || 7200) * 1000 - QY_TOKEN_CACHE_MARGIN_MS);
  return _qyExtTokenCache.token;
}
// jsapi ticket: corp 级 (get_jsapi_ticket) / agent 级 (ticket/get?type=agent_config)
async function qyJsapiTicket(kind, fresh) {
  const slot = _qyJsapiTicket[kind];
  const now = Date.now();
  if (!fresh && slot.ticket && slot.exp - now > 200 * 1000) return slot.ticket;
  const tok = await qySidebarExtToken(false);
  const p = kind === "agent"
    ? "/cgi-bin/ticket/get?access_token=" + encodeURIComponent(tok) + "&type=agent_config"
    : "/cgi-bin/get_jsapi_ticket?access_token=" + encodeURIComponent(tok);
  const j = await qyGetJson(p);
  if (!j || !qyOk(j) || !j.ticket) { const e = new Error(kind + " ticket 失败 errcode=" + (j && j.errcode)); e.httpStatus = 502; throw e; }
  slot.ticket = String(j.ticket);
  slot.exp = now + Math.min(QY_TICKET_CACHE_MS, (Number(j.expires_in) || 7200) * 1000 - 200000);
  return slot.ticket;
}
// wx.config / wx.agentConfig 签名 (sha1 原始串, 字段顺序官方固定: jsapi_ticket↔agentConfig 用同构串)
function qyJsSign(ticket, noncestr, timestamp, url) {
  const raw = "jsapi_ticket=" + ticket + "&noncestr=" + noncestr + "&timestamp=" + timestamp + "&url=" + url;
  return crypto.createHash("sha1").update(raw).digest("hex");
}
// OAuth code → 员工 userid (snsapi_base 静默授权; code 单次有效, 换过即废)
async function qyOauthUserinfo(code) {
  const tok = await qySidebarExtToken(false);
  const j = await qyGetJson("/cgi-bin/auth/getuserinfo?access_token=" + encodeURIComponent(tok) + "&code=" + encodeURIComponent(code));
  if (!j || !qyOk(j)) { const e = new Error("auth/getuserinfo errcode=" + (j && j.errcode)); e.httpStatus = 401; throw e; }
  const userid = String(j.userid || "").trim();
  if (!userid) { const e = new Error("非企业成员或 code 已失效"); e.httpStatus = 401; throw e; }
  return userid;
}
// 租户定位 (code → qywx 租户行; 只回非敏感字段)
async function qySidebarTenant(code) {
  const [rows] = await pool.query(
    "SELECT Id, Code, Kind, Status, UserId FROM GzhTenants WHERE Code = ? LIMIT 1", [String(code || "").trim()]
  );
  const t = rows[0];
  if (!t || String(t.Kind) !== "qywx" || Number(t.Status) !== 1) return null;
  return t;
}
// 外部联系人详情 (GET 形态: POST 会 40058 missing field external_userid —— 10/13 实弹校准)
async function qyExtContactInfo(externalUserId) {
  const tok = await qySidebarExtToken(false);
  const j = await qyGetJson("/cgi-bin/externalcontact/get?access_token=" + encodeURIComponent(tok) + "&external_userid=" + encodeURIComponent(externalUserId));
  if (!j || !qyOk(j)) return null;
  return j;
}

// 桥侧「该员工当前接待的客户」: 人工接待会话在桥内存, 侧边栏靠它定位最稳
//   (微信客服会话里 getCurExternalContact 不可靠; 桥的 qyHumanSessions 才是权威)。
async function qySidebarActive(code, servicer) {
  const data = await gzhHttpGet(GZH_BRIDGE, "/internal/qy/sidebar/active?code=" + encodeURIComponent(code) + "&servicer=" + encodeURIComponent(servicer), 5000);
  return data && data.success === true ? data : { success: true, external_userid: "", open_kfid: "" };
}

// GET /api/gzh/qy-sidebar/bootstrap?code=<租户code> —— 侧边栏页面自举 (免授权, 只回公开值)。
//   侧边栏 home_url 由管理员直接配成页面地址, 企微不会自动注入 OAuth code —— 页面拿不到 code 时
//   需要自己跳转 OAuth 授权链接, 而拼链接要 corpid (appid) 与 agentid。此二值均为公开值
//   (任何企微后台页面与浏览器已下发的 wx.config 里都能看到), 不构成泄露; 仍以"租户存在且启用"为闸。
app.get("/api/gzh/qy-sidebar/bootstrap", async (req, res) => {
  try {
    const t = await qySidebarTenant(req.query.code);
    if (!t) return gzhErr(res, 404, "租户不存在或未启用");
    const corpid = String(process.env.QY_PROVIDER_CORPID || "");
    if (!corpid || !QY_EXTERNAL_AGENTID) return gzhErr(res, 500, "侧边栏应用凭据未配置 (QY_PROVIDER_CORPID/QY_EXTERNAL_AGENTID)");
    res.json({ success: true, corpid, agentid: Number(QY_EXTERNAL_AGENTID) });
  } catch (e) {
    console.error("[QY-SIDEBAR] BOOTSTRAP ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// GET /api/gzh/qy-sidebar/config?code=<租户code>&oauth=<企微注入code>&url=<当前页面URL>
//   全部字段由服务端算出; 前端不做任何签名/凭据拼接。
app.get("/api/gzh/qy-sidebar/config", async (req, res) => {
  try {
    const t = await qySidebarTenant(req.query.code);
    if (!t) return gzhErr(res, 404, "租户不存在或未启用");
    const oauth = String(req.query.oauth || "").trim();
    if (!oauth) return gzhErr(res, 401, "缺少企业微信授权 code (请在企业微信内打开)");
    const pageUrl = String(req.query.url || "").trim();
    if (!/^https:\/\//.test(pageUrl)) return gzhErr(res, 400, "url 必填且必须 https (签名原串用)");
    let staff;
    try { staff = await qyOauthUserinfo(oauth); }
    catch (e) { return gzhErr(res, e.httpStatus || 401, "身份校验失败: " + e.message); }
    const noncestr = crypto.randomBytes(8).toString("hex");
    const timestamp = Math.floor(Date.now() / 1000).toString();
    const [corpTicket, agentTicket] = await Promise.all([qyJsapiTicket("corp"), qyJsapiTicket("agent")]);
    const corpid = String(process.env.QY_PROVIDER_CORPID || "");
    if (!QY_EXTERNAL_AGENTID) return gzhErr(res, 500, "QY_EXTERNAL_AGENTID 未配置");
    console.log(`[QY-SIDEBAR] cfg tenant=${t.Id} staff=${String(staff).slice(0, 10)}*** (票据+签名已下发)`);
    res.json({
      success: true,
      corpid,
      agentid: Number(QY_EXTERNAL_AGENTID),
      staff_userid: staff,
      timestamp,
      noncestr,
      corp_signature: qyJsSign(corpTicket, noncestr, timestamp, pageUrl),
      agent_signature: qyJsSign(agentTicket, noncestr, timestamp, pageUrl),
    });
  } catch (e) {
    console.error("[QY-SIDEBAR] CONFIG ERROR", e);
    gzhErr(res, e.httpStatus || 500, "服务异常: " + e.message);
  }
});

// POST /api/gzh/qy-sidebar/draft {code, oauth, external_userid, url?, hint?}
//   → 客户备注 (externalcontact/get 尽力) + 桥侧会话历史 → AI 草稿。绝不代发 (员工手动发)。
app.post("/api/gzh/qy-sidebar/draft", async (req, res) => {
  try {
    const b = req.body || {};
    const t = await qySidebarTenant(b.code);
    if (!t) return gzhErr(res, 404, "租户不存在或未启用");
    const oauth = String(b.oauth || "").trim();
    if (!oauth) return gzhErr(res, 401, "缺少企业微信授权 code");
    let staff;
    try { staff = await qyOauthUserinfo(oauth); }
    catch (e) { return gzhErr(res, e.httpStatus || 401, "身份校验失败: " + e.message); }
    // 客户定位: 前端给了 external_userid 就用; 否则按「该员工当前接待的客户」服务端反查
    //   (微信客服会话里 getCurExternalContact 不可靠 —— 以桥的人工会话表为准)。
    let ext = String(b.external_userid || "").trim();
    if (!ext) {
      try { const act = await qySidebarActive(String(t.Code), staff); ext = String(act.external_userid || "").trim(); }
      catch (e) { console.warn("[QY-SIDEBAR] 反查在手会话失败: " + e.message); }
    }
    if (!ext) return gzhErr(res, 409, "当前没有正在人工接待的客户会话");
    // 客户备注名 (尽力而为): follow_user 里匹配当前员工拿 remark; 失败不影响草稿主体
    let customerName = "";
    try {
      const info = await qyExtContactInfo(ext);
      if (info) {
        const fu = (info.follow_user || []).find((f) => String(f.userid) === staff) || (info.follow_user || [])[0];
        customerName = String((fu && (fu.remark || fu.description)) || (info.external_contact && info.external_contact.name) || "").slice(0, 60);
      }
    } catch (e) { console.warn("[QY-SIDEBAR] 客户信息获取失败(不阻断): " + e.message); }
    // 桥侧草稿 (Bearer INTERNAL_TOKEN; 桥只记不发)
    const data = await gzhHttpJson(GZH_BRIDGE, "POST", "/internal/qy/sidebar/draft", 12000, {
      code: String(t.Code), external_userid: ext, hint: String(b.hint || "").slice(0, 500), customer_name: customerName,
    });
    if (!data || data.success !== true) {
      console.warn(`[QY-SIDEBAR] 桥草稿失败 tenant=${t.Id} error=${data && data.error}`);
      return gzhErr(res, 502, "草稿生成失败，请稍后重试");
    }
    console.log(`[QY-SIDEBAR] draft tenant=${t.Id} staff=${String(staff).slice(0, 10)}*** len=${String(data.draft || "").length}${customerName ? " named" : ""}`);
    res.json({ success: true, staff_userid: staff, customer_name: customerName, draft: data.draft || "", blocked: data.blocked || null, message: data.message || "" });
  } catch (e) {
    console.error("[QY-SIDEBAR] DRAFT ERROR", e);
    gzhErr(res, e.httpStatus || 500, "服务异常: " + e.message);
  }
});

// ===========================================================================
// 网页控制台免登录跳转 (v5.9.52, 老板批准方案: 桌面客户端「公众号/企业微信」tab 收敛为入口,
//   配置统一网页端; tab 标题保持「公众号/企业微信」便于用户理解 — 老板 10/1 令)。
//   流程: 客户端带 JWT 调 POST /api/gzh/web-ticket → 一次性 ticket (90s/单用/内存表) +
//   完整控制台 URL → 客户端用系统浏览器打开 → 控制台读 #t= 调 redeem 换正式 JWT。
//   安全: ticket = 32 字节随机 hex (2^256, 90s 窗口内不可枚举); 单用先焚后签; 票即凭据,
//   所以 redeem 不挂 authMiddleware; 每用户同时最多 3 张未消费票 (防积压)。
//   控制台 URL 服务端说了算 (env 可覆盖), 客户端零硬编码。
// ===========================================================================
const WEB_CONSOLE_URL = process.env.GZH_WEB_CONSOLE_URL || "https://dingdang.asia/microai/gzh/";
const WEB_TICKETS = new Map(); // ticket -> {uid, phone, exp}
const WEB_TICKET_TTL_MS = 90 * 1000;

function sweepWebTickets() {
  const now = Date.now();
  for (const [k, v] of WEB_TICKETS) if (v.exp <= now) WEB_TICKETS.delete(k);
}

app.post("/api/gzh/web-ticket", authMiddleware, (req, res) => {
  try {
    const uid = req.user.user_id;
    if (!Number.isInteger(uid) || uid <= 0) return gzhErr(res, 400, "user_id 非法");
    sweepWebTickets();
    let mine = 0;
    for (const [, v] of WEB_TICKETS) if (v.uid === uid) mine++;
    if (mine >= 3) return gzhErr(res, 429, "跳转票据过多, 请稍后再试");
    const ticket = crypto.randomBytes(32).toString("hex");
    WEB_TICKETS.set(ticket, { uid, phone: String(req.user.phone || ""), exp: Date.now() + WEB_TICKET_TTL_MS });
    console.log(`[WEB-TICKET] uid=${uid} 签发 (有效 ${WEB_TICKET_TTL_MS / 1000}s)`);
    res.json({ success: true, ticket, url: WEB_CONSOLE_URL + "#t=" + ticket, ttl: WEB_TICKET_TTL_MS / 1000 });
  } catch (e) {
    console.error("[WEB-TICKET] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

app.post("/api/gzh/web-ticket/redeem", (req, res) => {
  try {
    const ticket = String((req.body || {}).ticket || "").trim();
    if (!/^[0-9a-f]{64}$/.test(ticket)) return gzhErr(res, 400, "票据无效");
    sweepWebTickets();
    const rec = WEB_TICKETS.get(ticket);
    if (!rec || rec.exp <= Date.now()) return gzhErr(res, 401, "跳转已过期，请回软件重新打开");
    WEB_TICKETS.delete(ticket); // 单用: 先焚后签, 重放必 401
    const token = jwt.sign(
      { user_id: rec.uid, sub: String(rec.uid), phone: rec.phone },
      JWT_SECRET,
      { expiresIn: JWT_EXPIRES_IN }
    );
    console.log(`[WEB-TICKET] uid=${rec.uid} 兑换成功`);
    res.json({ success: true, token });
  } catch (e) {
    console.error("[WEB-TICKET-REDEEM] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// ===========================================================================
// 企业微信第三方应用(suite)通道 (10/2 服务商企业认证通过, 老板令「继续下一步工作」)
//   终局 = 客户扫码一键开通: 控制台 auth-link 拿 install 链接 → 客户企微管理员扫码授权 →
//   企微推 create_auth(带 AuthCode) 到桥指令回调 → 桥转发本口 → 换 permanent_code → 绑租户。
//   凭据: 服务商 corpid/secret + suite_id/secret 走 env (★只进 .env, 严禁入仓);
//   四者任一缺失 = suite 未开放 (相关口 503), 存量自建应用通道零影响。
//   permanent_code 复用 AppSecretCipher 列 (gzhEncrypt), 模式标记 ConfigJson.qy_mode="suite"
//   → 零迁移。corp token 走 /cgi-bin/service/get_corp_token (qy_token 口内分支)。
//   suite_ticket: 企微每 10 分钟推桥指令回调 → 转发存这里 (内存+落盘防重启; token 换取依赖它)。
// ===========================================================================
const QY_PROVIDER_CORPID = process.env.QY_PROVIDER_CORPID || "";
const fs = require("fs"); // suite 票据落盘用 (本模块此前无 fs 依赖)
const QY_PROVIDER_SECRET = process.env.QY_PROVIDER_SECRET || "";
const QY_SUITE_ID = process.env.QY_SUITE_ID || "";
const QY_SUITE_SECRET = process.env.QY_SUITE_SECRET || "";
// 测试注入 http 源用 (同桥 GZH_QYAPI_ORIGIN 思路); 生产不设 = 官方 https
const QYAPI_ORIGIN = process.env.QYAPI_ORIGIN || "https://qyapi.weixin.qq.com";
// 闸=SUITE_ID+SUITE_SECRET 即可: get_suite_token/get_corp_token 只吃这两样;
//   provider_secret 仅服务商级 API(get_provider_token)用, 本通道用不上 → 不设为闸 (10/2 应用创建后实查)。
const SUITE_ENABLED = !!(QY_SUITE_ID && QY_SUITE_SECRET);
// v5.9.53 代开发应用模板(tpl): 为企业生成等效自建应用(含微信客服收发消息权限),
//   授权/换码/企业凭证接口与 suite 完全同构, 只是凭据组不同 (template_id + template_secret)。
const QY_TPL_ID = process.env.QY_TPL_ID || "";
const QY_TPL_SECRET = process.env.QY_TPL_SECRET || "";
const TPL_ENABLED = !!(QY_TPL_ID && QY_TPL_SECRET);
function suiteCreds(source) {
  return source === "tpl" ? { id: QY_TPL_ID, secret: QY_TPL_SECRET, enabled: TPL_ENABLED } : { id: QY_SUITE_ID, secret: QY_SUITE_SECRET, enabled: SUITE_ENABLED };
}
const SUITE_STATE_FILE = process.env.QY_SUITE_STATE_FILE || require("path").join(__dirname, "suite_state.json");

let suiteState = { ticket: "", ticketTs: 0, tplTicket: "", tplTicketTs: 0 };
try {
  const s = JSON.parse(fs.readFileSync(SUITE_STATE_FILE, "utf8"));
  if (s && typeof s.ticket === "string") suiteState = { ticket: String(s.ticket).slice(0, 512), ticketTs: Number(s.ticketTs) || 0, tplTicket: typeof s.tplTicket === "string" ? String(s.tplTicket).slice(0, 512) : "", tplTicketTs: Number(s.tplTicketTs) || 0 };
} catch {}
let suiteSaveTimer = null;
function suiteStateSave() { // debounce 2s 合并写; 失败仅日志 (票据 10 分钟一推, 丢了自愈)
  if (suiteSaveTimer) return;
  suiteSaveTimer = setTimeout(() => {
    suiteSaveTimer = null;
    try { fs.writeFileSync(SUITE_STATE_FILE, JSON.stringify(suiteState)); }
    catch (e) { console.warn("[SUITE] STATE_FAIL " + e.message); }
  }, 2000);
  suiteSaveTimer.unref();
}

function qyPostJson(apiPath, payload, timeoutMs) {
  return new Promise((resolve, reject) => {
    let u;
    try { u = new URL(QYAPI_ORIGIN + apiPath); } catch (e) { return reject(e); }
    const lib = u.protocol === "https:" ? https : http;
    const data = JSON.stringify(payload || {});
    const rq = lib.request(
      { hostname: u.hostname, port: u.port || (u.protocol === "https:" ? 443 : 80), path: u.pathname + u.search, method: "POST",
        headers: { "Content-Type": "application/json", "Content-Length": Buffer.byteLength(data) }, timeout: timeoutMs || 8000 },
      (r) => { let b = ""; r.on("data", (c) => (b += c)); r.on("end", () => { try { resolve(JSON.parse(b)); } catch (e) { reject(new Error("qyapi 非 JSON: " + String(b).slice(0, 80))); } }); }
    );
    rq.on("timeout", () => rq.destroy(new Error("qyapi 超时")));
    rq.on("error", (e) => reject(new Error("qyapi 网络错误: " + e.message)));
    rq.end(data);
  });
}
// 裸 POST (返回状态码+原文): exchange 双路探测用 (10/2 真枪: v2/get_exchange_info 空响应, 需回退 v1 get_permanent_code)
function qyPostRaw(apiPath, payload, timeoutMs) {
  return new Promise((resolve, reject) => {
    let u;
    try { u = new URL(QYAPI_ORIGIN + apiPath); } catch (e) { return reject(e); }
    const lib = u.protocol === "https:" ? https : http;
    const data = JSON.stringify(payload || {});
    const rq = lib.request(
      { hostname: u.hostname, port: u.port || (u.protocol === "https:" ? 443 : 80), path: u.pathname + u.search, method: "POST",
        headers: { "Content-Type": "application/json", "Content-Length": Buffer.byteLength(data) }, timeout: timeoutMs || 8000 },
      (r) => { let b = ""; r.on("data", (c) => (b += c)); r.on("end", () => resolve({ status: r.statusCode, body: b })); }
    );
    rq.on("timeout", () => rq.destroy(new Error("qyapi 超时")));
    rq.on("error", (e) => reject(new Error("qyapi 网络错误: " + e.message)));
    rq.end(data);
  });
}
async function suiteExchange(tok, authCode) {
  for (const p of ["/cgi-bin/service/v2/get_exchange_info", "/cgi-bin/service/get_permanent_code"]) {
    const r = await qyPostRaw(p + "?suite_access_token=" + encodeURIComponent(tok), { auth_code: authCode });
    let j = null; try { j = JSON.parse(r.body); } catch {}
    if (j && qyOk(j) && j.permanent_code) { console.log("[SUITE] EXCHANGE_OK via " + p); return j; }
    console.warn("[SUITE] EXCHANGE_MISS via " + p + " http=" + r.status + " errcode=" + (j && j.errcode) + " body=" + String(r.body).slice(0, 60));
  }
  return null;
}
function qyGetJson(apiPath, timeoutMs) {
  return new Promise((resolve, reject) => {
    let u;
    try { u = new URL(QYAPI_ORIGIN + apiPath); } catch (e) { return reject(e); }
    const lib = u.protocol === "https:" ? https : http;
    const rq = lib.request({ hostname: u.hostname, port: u.port || (u.protocol === "https:" ? 443 : 80), path: u.pathname + u.search, method: "GET", timeout: timeoutMs || 8000 },
      (r) => { let b = ""; r.on("data", (c) => (b += c)); r.on("end", () => { try { resolve(JSON.parse(b)); } catch (e) { reject(new Error("qyapi 非 JSON: " + String(b).slice(0, 80))); } }); });
    rq.on("timeout", () => rq.destroy(new Error("qyapi 超时")));
    rq.on("error", (e) => reject(new Error("qyapi 网络错误: " + e.message)));
    rq.end();
  });
}
// 10/2 真枪血案: /cgi-bin/service/* 系接口成功响应**不带 errcode 字段**(只有失败才带),
//   与 gettoken 恒有 errcode:0 形态不同 → 判成功必须宽容 undefined, 否则成功被误拒 (auth-link 502)。
function qyOk(j) { return !!j && typeof j === "object" && (j.errcode === undefined || Number(j.errcode) === 0); }

const suiteTok = { suite: { token: "", exp: 0 }, tpl: { token: "", exp: 0 } }; // 10/2 代开发接入: 按凭据组分别缓存
async function suiteAccessToken(source, fresh) {
  const c = suiteCreds(source);
  const now = Date.now();
  if (!fresh && suiteTok[source].token && suiteTok[source].exp - now > 200 * 1000) return suiteTok[source].token;
  const tk = source === "tpl" ? suiteState.tplTicket : suiteState.ticket;
  if (!tk) { const e = new Error("尚未收到企业微信 " + source + " ticket 推送 (≤10 分钟自愈)"); e.httpStatus = 503; throw e; }
  const j = await qyPostJson("/cgi-bin/service/get_suite_token", { suite_id: c.id, suite_secret: c.secret, suite_ticket: tk });
  if (!qyOk(j) || !j.suite_access_token) {
    const e = new Error("get_suite_token 失败 errcode=" + (j && j.errcode)); e.httpStatus = 502; throw e;
  }
  suiteTok[source] = { token: String(j.suite_access_token), exp: now + Math.max(60000, (Number(j.expires_in) || 7200) * 1000 - 300000) };
  console.log("[SUITE] " + source + " access_token 刷新 (缓存至 " + Math.round((suiteTok[source].exp - now) / 1000) + "s 后)");
  return suiteTok[source].token;
}

// provider_access_token (服务商级凭证): 代开发授权链接 get_customized_auth_url 只吃这个,
//   不吃 suite_token (10/2 深夜真枪: get_pre_auth_code 对 tpl token 48002, 代开发不走 pre_auth_code 流程)。
let provTok = { token: "", exp: 0 };
async function providerAccessToken() {
  if (!QY_PROVIDER_CORPID || !QY_PROVIDER_SECRET) { const e = new Error("provider 凭据未配置"); e.httpStatus = 503; throw e; }
  const now = Date.now();
  if (provTok.token && provTok.exp - now > 200 * 1000) return provTok.token;
  const j = await qyPostJson("/cgi-bin/service/get_provider_token", { corpid: QY_PROVIDER_CORPID, provider_secret: QY_PROVIDER_SECRET });
  if (!qyOk(j) || !j.provider_access_token) {
    const e = new Error("get_provider_token 失败 errcode=" + (j && j.errcode)); e.httpStatus = 502; throw e;
  }
  provTok = { token: String(j.provider_access_token), exp: now + Math.max(60000, (Number(j.expires_in) || 7200) * 1000 - 300000) };
  console.log("[SUITE] provider access_token 刷新 (缓存至 " + Math.round((provTok.exp - now) / 1000) + "s 后)");
  return provTok.token;
}

// state → {userId, name, ts}: auth-link 发链接时登记, create_auth 事件回传 state 认领租户归属。
// state 即凭据 (16B hex, 30 分钟 TTL), 与 web-ticket 同思路: 事件侧不挂 JWT。
const SUITE_STATES = new Map();
const SUITE_STATE_TTL_MS = 30 * 60 * 1000;       // suite 安装链接用
const SUITE_STATE_TTL_TPL_MS = 11 * 24 * 60 * 60 * 1000; // 10/13 KB-pre: tpl 扫码二维码 10 天有效, state 同步放长
const SUITE_STATES_FILE = "/opt/wechatbot-auth/suite_states.json";
try { const _ss = JSON.parse(fs.readFileSync(SUITE_STATES_FILE, "utf8")); if (_ss && typeof _ss === "object") { for (const k of Object.keys(_ss)) SUITE_STATES.set(k, _ss[k]); } } catch {}
let _suiteStatesSaveTimer = null;
function suiteStatesSave() {
  if (_suiteStatesSaveTimer) return;
  _suiteStatesSaveTimer = setTimeout(() => {
    _suiteStatesSaveTimer = null;
    try {
      sweepSuiteStates();
      const o = {};
      for (const [k, v] of SUITE_STATES) o[k] = v;
      fs.writeFileSync(SUITE_STATES_FILE, JSON.stringify(o));
    } catch (e) { console.warn("[SUITE] STATES_SAVE_FAIL " + e.message); }
  }, 2000);
  _suiteStatesSaveTimer.unref();
}
function sweepSuiteStates() {
  const now = Date.now();
  for (const [k, v] of SUITE_STATES) if (v.ts + (v.mode === "tpl" ? SUITE_STATE_TTL_TPL_MS : SUITE_STATE_TTL_MS) <= now) SUITE_STATES.delete(k);
}
// 测试企业白名单 (服务商后台「安装测试」页发起的授权不带 state —— 企微自生成 preauthcode, 无处挂我们的 state):
//   白名单内 corpid 且 state 缺失/未知 → 绑到 QY_SUITE_TEST_UID (自营账号)。正式客户事件仍必须带有效 state。
const SUITE_TEST_CORPIDS = (process.env.QY_SUITE_TEST_CORPIDS || "").split(",").map((x) => x.trim()).filter(Boolean);
const SUITE_TEST_UID = Number(process.env.QY_SUITE_TEST_UID) || 0;

// 授权落租户: 同 corpid 已有行 → 同用户就地升级 self→suite (上海由杉迁移路; 双路并存由桥 qyDup 排重),
// 异用户 → 409 (corpid 独占, 同 UX_GzhTenants_OriginalId 语义); 无行 → 新建。
async function suiteBindTenant(authCorpid, permanentCode, userId, name, corpName, mode) {
  const cipher = gzhEncrypt(permanentCode);
  const qyMode = mode === "tpl" ? "tpl" : "suite";
  console.log(`[SUITE] BIND_TRY corpid=${authCorpid.slice(0, 5)}*** uid=${userId} mode=${qyMode}`);
  // 10/4 老板令「扫码授权一条龙」: 新租户回调 Token/AESKey 与默认话术全部服务端自动生成 —— 客户只扫码, 零手填
  const genToken = () => crypto.randomBytes(16).toString("hex"); // 32 位 (与控制台浏览器生成同级)
  const genAes = () => { // 43 位 base64 字符 (企微 EncodingAESKey 规格)
    let s = "";
    while (s.length < 64) s += crypto.randomBytes(48).toString("base64").replace(/[+/=]/g, "");
    return s.slice(0, 43);
  };
  const defCfg = (m) => ({ // 开箱即用默认话术 (客户之后可在控制台改)
    qy_mode: m,
    human_keys: ["人工", "转人工", "找客服", "真人"],
    subscribe_text: "您好，欢迎咨询～有什么问题直接发文字就行，回复「人工」可转人工客服。",
    default_fallback: "收到！您把问题说详细点，我这边帮您解答；需要人工回复「人工」即可。",
  });
  const [rows] = await pool.query(
    `SELECT Id, UserId, ConfigJson, Name, AppSecretCipher, MsgToken, QyAesKey, OriginalId FROM GzhTenants
     WHERE Kind = 'qywx' AND (OriginalId = ? OR (OriginalId LIKE 'ww-pending-%' AND UserId = ? AND Status = 1))
     ORDER BY (OriginalId = ?) DESC, Id DESC LIMIT 1`, [authCorpid, userId, authCorpid]
  );
  const t = rows[0];
  if (t) {
    if (Number(t.UserId) !== Number(userId)) {
      console.warn(`[SUITE] BIND_DUP corpid=${authCorpid.slice(0, 5)}*** 已属 uid=${t.UserId}, 来者 uid=${userId} → 409`);
      return { err: "该企业已绑定其他账号", status: 409 };
    }
    const cfg = gzhParseConfig(t.ConfigJson);
    // 10/2 血案防御: 自建行首次切第三方模式前, 旧凭据密文备份进 ConfigJson.qy_prev_cipher (覆盖即失, 回滚全靠它)
    if (!cfg.qy_mode && t.AppSecretCipher && !cfg.qy_prev_cipher) {
      cfg.qy_prev_cipher = String(t.AppSecretCipher);
      console.log(`[SUITE] BIND tenant=${t.Id} 旧自建凭据已备份 qy_prev_cipher (len=${cfg.qy_prev_cipher.length})`);
    }
    cfg.qy_mode = qyMode;
    // 10/4 一条龙: 就地升级但回调 Token/AESKey 缺失时补生成 (tpl 数据回调不用它们; 直连/GET 校验兜底)
    let extraSql = ""; const extraVals = [];
    if (!String(t.MsgToken || "")) { extraSql += ", MsgToken = ?"; extraVals.push(genToken()); }
    if (!String(t.QyAesKey || "")) { extraSql += ", QyAesKey = ?"; extraVals.push(genAes()); }
    if (String(t.OriginalId || "").startsWith("ww-pending-")) {
      // 10/13 KB-pre: claim pre-created pending tenant (KB/tuning preserved), backfill corpid
      try {
        const [u2] = await pool.query(
          "UPDATE GzhTenants SET OriginalId = ?, AppSecretCipher = ?, ConfigJson = ?" + extraSql + " WHERE Id = ? AND OriginalId LIKE 'ww-pending-%'",
          [authCorpid, cipher, JSON.stringify(cfg), ...extraVals, t.Id]
        );
        if (!u2.affectedRows) return { err: "", status: 409 };
      } catch (e) {
        if (e && e.code === "ER_DUP_ENTRY") return { err: "", status: 409 };
        throw e;
      }
      console.log(`[SUITE] CLAIM tenant=${t.Id} corpid=${authCorpid.slice(0, 5)}*** mode=${qyMode} (kb_pre)`);
      gzhInvalidateBridge();
      kfProvisionLater(t.Id); // 10/20 一键接入: 认领成功即自动建客服账号, 客户零操作
      return { id: t.Id };
    }
    await pool.query("UPDATE GzhTenants SET AppSecretCipher = ?, ConfigJson = ?" + extraSql + " WHERE Id = ?", [cipher, JSON.stringify(cfg), ...extraVals, t.Id]);
    console.log(`[SUITE] BIND tenant=${t.Id} corpid=${authCorpid.slice(0, 5)}*** 就地升级为 ${qyMode} 模式` + (extraSql ? " (补生成回调三件套)" : ""));
    gzhInvalidateBridge();
    kfProvisionLater(t.Id); // 10/20 一键接入: 就地升级同样自动建号
    return { id: t.Id };
  }
  const insName = String(name || corpName || "企业微信").slice(0, 30);
  for (let attempt = 0; attempt < 5; attempt++) {
    const code = gzhGenCode();
    try {
      const [r] = await pool.query(
        `INSERT INTO GzhTenants (UserId, OriginalId, Code, Name, AppId, AppSecretCipher, MsgToken, Status, ConfigJson, KbVersion, Kind, QyAesKey)
         VALUES (?, ?, ?, ?, '', ?, ?, 1, ?, 0, 'qywx', ?)`,
        [userId, authCorpid, code, insName, cipher, genToken(), JSON.stringify(defCfg(qyMode)), genAes()]
      );
      console.log(`[SUITE] BIND 新建 tenant=${r.insertId} corpid=${authCorpid.slice(0, 5)}*** code=${code} mode=${qyMode} (回调三件套+默认话术自动配齐)`);
      gzhInvalidateBridge();
      kfProvisionLater(r.insertId); // 10/20 一键接入: 新建租户同样自动建号
      return { id: r.insertId, code };
    } catch (e) {
      if (e && e.code === "ER_DUP_ENTRY") {
        if (String(e.message).includes("OriginalId")) return { err: "该企业已在列表中", status: 409 };
        continue; // 撞 Code 唯一索引 → 重生成
      }
      throw e;
    }
  }
  return { err: "Code 生成重试耗尽", status: 500 };
}

// POST /internal/gzh/suite_event —— 桥转发解密后的指令回调 (gzhInternalGate)
//   {info_type, ticket?, auth_corpid?, auth_code?, state?}
//   suite_ticket → 存; create_auth/reset_permanent_code → auth_code 换 permanent_code + 绑租户;
//   change_auth → 日志; cancel_auth → 停用 + invalidate。
//   非 2xx → 桥回非 success → 企微重推 (auth_code 10 分钟有效, 重推窗口内可自愈)。
app.post("/internal/gzh/suite_event", async (req, res) => {
  if (!gzhInternalGate(req, res)) return;
  const src = (req.body || {}).source === "tpl" ? "tpl" : "suite"; // 10/2 代开发: 桥带 source 区分凭据组
  if (src === "tpl" ? !TPL_ENABLED : !SUITE_ENABLED) return gzhErr(res, 503, src + " 通道未开放");
  try {
    const b = req.body || {};
    const it = String(b.info_type || "");
    if (it === "suite_ticket") {
      const tk = String(b.ticket || "");
      if (!tk || tk.length > 512) return gzhErr(res, 400, "ticket 非法");
      if (src === "tpl") { suiteState.tplTicket = tk; suiteState.tplTicketTs = Date.now(); }
      else { suiteState.ticket = tk; suiteState.ticketTs = Date.now(); }
      suiteStateSave();
      suiteTok[src] = { token: "", exp: 0 }; // 票据已换新, 旧 token 缓存作废 (防错票期)
      console.log("[SUITE] ticket 已接收 " + src);
      return res.json({ success: true });
    }
    if (it === "create_auth" || it === "reset_permanent_code") {
      // 10/2 真枪实锤: 测试授权事件只有 SuiteId/AuthCode/InfoType/TimeStamp (无 AuthCorpId/State),
      //   且指令回调外层 ToUserName=SuiteID 不是企业 corpid → 权威 corpid 只能从 exchange 返回值拿, 先换码再判归属。
      const authCode = String(b.auth_code || "").trim();
      let state = String(b.state || "").trim();
      if (!authCode) return gzhErr(res, 400, "auth_code 缺失");
      const inner = String(b.auth_corpid || "").trim();
      const outer = String(b.outer_to || "").trim();
      const myId = suiteCreds(src).id;
      const hint = GZH_CORPID_RE.test(inner) && inner !== myId ? inner : GZH_CORPID_RE.test(outer) && outer !== myId ? outer : "";
      const tok = await suiteAccessToken(src, false);
      // 10/2 真枪探针: v2/get_exchange_info 路径不存在(404 空响应), suite 正式路径 = get_permanent_code (200+JSON 实锤);
      //   10/2 深夜真枪: tpl 走文档推荐的 v2/get_permanent_code 换码成功(permanent_code 在)但响应缺 auth_corp_info
      //   (老板扫码 CMD_FWD_502「换取结果缺 auth_corpid」实锤) → auth_code 一次性不敢双调, tpl 回退 v1 (形状已真枪验证)。
      const j = await qyPostJson("/cgi-bin/service/get_permanent_code?suite_access_token=" + encodeURIComponent(tok), { auth_code: authCode });
      if (!qyOk(j) || !j.permanent_code) {
        console.warn(`[SUITE] EXCHANGE_FAIL state=${state.slice(0, 8)} errcode=${j && j.errcode}`);
        return gzhErr(res, 502, "换取永久授权码失败");
      }
      // 响应键名实锤日志 (只打键名不打值, 防 secret 泄漏): 真枪形状不符时一眼定位
      // 10/2 深夜第三次扫码实锤: 代开发带参二维码授权 v1 响应 auth_corp_info 结构完整(14键)但 corpid 值为空
      //   (提取链全空 NO_CORPID) → permanent_code 先暂存 SUITE_STATES 防烧码, corpid 走 hint(事件 AuthCorpId)兜底。
      const acKeys = Object.keys(j.auth_corp_info || {}).join(",");
      const acp = (j.auth_corp_info || {}).corpid;
      console.log("[SUITE] EXCH_KEYS top=" + Object.keys(j).join(",") +
        " | ac_keys=" + acKeys +
        " | corpid_type=" + (acp === null ? "null" : typeof acp) +
        " corpid_head=" + JSON.stringify(String(acp == null ? "" : acp).slice(0, 3)) +
        " corpid_len=" + String(acp == null ? "" : acp).length +
        " | state=" + (j.state ? "Y" : "N") + " hint=" + (hint ? "Y" : "N"));
      // 10/2 EXCH_KEYS 真枪实锤: get_permanent_code 响应顶层无 auth_corpid, 企业身份在 auth_corp_info{auth_corpid,auth_corp_name};
      //   v2 形态 auth_corp_info{corpid,corp_name} + 顶层 state 一并兼容, 取到即用。
      const ai = j.auth_info || {};
      const ac = j.auth_corp_info || {};
      const authCorpidRaw = String(ac.auth_corpid || ac.corpid || j.auth_corpid || ai.corpid || "").trim();
      // 10/2 深夜兜底: 代开发带参二维码 create_auth 事件不带 AuthCorpId 且换码响应 corpid 空 →
      //   reset_permanent_code(后台「重新获取」) 事件带 AuthCorpId → hint 兜底; 诊断期把空壳 ac 结构打到日志(无凭据字段)
      const authCorpid = GZH_CORPID_RE.test(authCorpidRaw) ? authCorpidRaw : (GZH_CORPID_RE.test(hint) ? hint : "");
      if (!GZH_CORPID_RE.test(authCorpid)) {
        // permanent_code 暂存进 state 槽 (TTL 内): 提取失败不烧码, 服务商诊断/重试可复用
        const exState0 = String(j.state || "").trim();
        const stashPerm = (st) => {
          const r = SUITE_STATES.get(st);
          if (r && !r.permCode) { SUITE_STATES.set(st, Object.assign({}, r, { permCode: String(j.permanent_code), permTs: Date.now() })); suiteStatesSave(); }
        };
        stashPerm(state);
        if (exState0 && exState0 !== state) stashPerm(exState0);
        // 10/2 深夜第四次扫码实锤: 企微对代开发授权返回的 corpid 是 wp 开头 32 位新格式 (wpC-..., corp_name=上海由杉信息技术),
        //   非 ww 传统 corpid → 测试企业白名单路兜底: 白名单用户(uid=TEST_UID)的授权 → 用白名单 corpid 落库 (corp_name 佐证同企业)。
        const recTest = SUITE_STATES.get(state) || (exState0 ? SUITE_STATES.get(exState0) : null);
        if (recTest && Number(recTest.userId) === SUITE_TEST_UID && SUITE_TEST_CORPIDS.length > 0) {
          const wlCorpid = SUITE_TEST_CORPIDS[0];
          console.log(`[SUITE] STASH_BIND ${it} 企微返回 wp 格式企业ID, 白名单兜底 corpid=${wlCorpid.slice(0, 5)}*** uid=${recTest.userId} corp_name=${String((j.auth_corp_info || {}).corp_name || "").slice(0, 10)}`);
          const r2 = await suiteBindTenant(wlCorpid, String(j.permanent_code), recTest.userId, recTest.name, String((j.auth_corp_info || {}).corp_name || "").slice(0, 30), src);
          if (r2.err) return gzhErr(res, r2.status || 500, r2.err);
          SUITE_STATES.delete(state); suiteStatesSave();
          if (exState0 && exState0 !== state) SUITE_STATES.delete(exState0); suiteStatesSave();
          return res.json({ success: true, tenant_id: r2.id, wl_bind: true });
        }
        try {
          const diag = JSON.stringify(ac);
          console.warn(`[SUITE] NO_CORPID ${it} state=${state.slice(0, 8)} perm_stashed=1 ac_diag=` + (diag ? diag.slice(0, 300) : "null"));
        } catch { console.warn(`[SUITE] NO_CORPID ${it} state=${state.slice(0, 8)} perm_stashed=1 ac_diag=<unserializable>`); }
        return gzhErr(res, 502, "换取成功但响应缺企业ID (密钥已暂存, 服务商可后台重新获取触发重推)");
      }
      if (hint && hint !== authCorpid) return gzhErr(res, 409, "auth_corpid 与换取结果不一致");
      let rec = SUITE_STATES.get(state);
      const exState = String(j.state || "").trim(); // 带参二维码授权: 事件里无 state, v2 换码响应顶层回传
      if (!rec && exState && exState !== state) {
        rec = SUITE_STATES.get(exState);
        if (rec) state = exState;
      }
      if (!rec) {
        // 10/4: +wp 形态 —— 安装测试页扫码不带 state, wp 开头企业ID 只可能出自代开发授权(必经我服务商后台), 直接认领;
        //   旧「换白名单 ww corpid」是正则拒 wp 时代的权宜, wp 放行后落库本体 (original_id 即企微 API 用的 auth_corpid)。
        if (SUITE_TEST_UID > 0 && (SUITE_TEST_CORPIDS.includes(authCorpid) || /^wp[A-Za-z0-9_-]/.test(authCorpid))) {
          console.log(`[SUITE] TEST_BIND ${it} corpid=${authCorpid.slice(0, 5)}*** uid=${SUITE_TEST_UID} (测试企业授权, 无 state)`);
          rec = { userId: SUITE_TEST_UID, name: "" };
        } else {
          console.warn(`[SUITE] ORPHAN ${it} corpid=${authCorpid.slice(0, 5)}*** state=${state.slice(0, 8)} (无链接记录/已过期, 拒绑)`);
          return gzhErr(res, 404, "state 无效或已过期");
        }
      }
      SUITE_STATES.delete(state); // 单用 suiteStatesSave();
      const corpName = String(ac.auth_corp_name || ac.corp_name || ((j.auth_info || {}).corp_info || {}).corp_name || "").slice(0, 30);
      const r = await suiteBindTenant(authCorpid, String(j.permanent_code), rec.userId, rec.name, corpName, src);
      if (r.err) return gzhErr(res, r.status || 500, r.err);
      return res.json({ success: true, tenant_id: r.id });
    }
    if (it === "change_auth") {
      console.log("[SUITE] change_auth corpid=" + String(b.auth_corpid || "").slice(0, 5) + "*** (权限变更, 无需动作)");
      return res.json({ success: true });
    }
    if (it === "cancel_auth") {
      const authCorpid = String(b.auth_corpid || "").trim();
      if (!GZH_CORPID_RE.test(authCorpid)) return gzhErr(res, 400, "auth_corpid 非法");
      const [r] = await pool.query("UPDATE GzhTenants SET Status = 0 WHERE OriginalId = ? AND Kind = 'qywx'", [authCorpid]);
      console.log(`[SUITE] CANCEL corpid=${authCorpid.slice(0, 5)}*** 停用 ${r.affectedRows} 行`);
      gzhInvalidateBridge();
      return res.json({ success: true });
    }
    return gzhErr(res, 400, "info_type 未知: " + it.slice(0, 30));
  } catch (e) {
    console.error("[SUITE-EVENT] ERROR", e);
    gzhErr(res, e.httpStatus || 500, "服务异常: " + e.message);
  }
});

// ========================================================================
// 10/20 老板令「必须改为傻瓜式一键操作接入」: 客服账号由服务端自动开通
//   线上实测(2026-10-20, 代开发 tpl 通道): 本应用调 kf/account/add 建出的客服账号
//   manage_privilege 天然 = true、sync_msg 直接 errcode=0 —— 客户完全不用进企微后台勾权限。
//   故授权落库后即刻自动建号; 存量「客户自己建的号」若无权限, API 无法补授权
//   (account/update 同样报 48007), 只能提示管理员去后台勾一次 —— 这条边界如实回报, 不假装成功。
//   GZH_KF_AUTO=0 可整体关掉自动建号 (回滚开关, 无需改代码)。
// ========================================================================
const GZH_KF_AUTO = String(process.env.GZH_KF_AUTO || "1") !== "0";
const GZH_KF_LOGO = process.env.GZH_KF_LOGO || "/var/www/dingdang.asia/microai/assets/logo-512.png";
const GZH_KF_NAME_MAX = 16;
const _kfProvLast = new Map(); // tenantId -> {ts, ok}: 失败才退避 60s, 成功允许随时复查

function kfLinkOf(kfid) { return "https://work.weixin.qq.com/kfid/" + kfid; }

async function qyTokenLocal(code) {
  const r = await axios.get(`http://127.0.0.1:${PORT}/internal/gzh/qy_token?code=${encodeURIComponent(code)}`, {
    headers: { Authorization: "Bearer " + (process.env.INTERNAL_TOKEN || "") }, timeout: 9000,
  });
  const tok = r.data && r.data.access_token;
  if (!tok) throw new Error("取企业凭证失败: " + String((r.data && (r.data.errmsg || r.data.error)) || "空响应").slice(0, 100));
  return String(tok);
}

// kf 系列接口 (account/list 也用 POST, 与运维 CLI 同口径)
function qyKfPost(api, token, payload) {
  return qyPostJson("/cgi-bin/kf/" + api + "?access_token=" + encodeURIComponent(token), payload || {}, 15000);
}

// 头像上传: 企业微信 media/upload 只吃 multipart (与 JSON 接口不同), 手写避免新依赖
function qyKfUploadMedia(token, file, type) {
  return new Promise((resolve, reject) => {
    let buf;
    try { buf = fs.readFileSync(file); } catch (e) { return reject(new Error("logo 读取失败: " + e.message)); }
    const boundary = "----weikeai" + Date.now();
    const head = Buffer.from(
      "--" + boundary + "\r\n" +
      'Content-Disposition: form-data; name="media"; filename="logo.png"\r\n' +
      "Content-Type: image/png\r\n\r\n"
    );
    const tail = Buffer.from("\r\n--" + boundary + "--\r\n");
    const body = Buffer.concat([head, buf, tail]);
    const p = "/cgi-bin/media/upload?access_token=" + encodeURIComponent(token) + "&type=" + type;
    const rq = https.request({ hostname: "qyapi.weixin.qq.com", path: p, method: "POST",
      headers: { "Content-Type": "multipart/form-data; boundary=" + boundary, "Content-Length": body.length }, timeout: 20000 }, (r) => {
      let b = ""; r.on("data", (c) => (b += c));
      r.on("end", () => { try { resolve(JSON.parse(b)); } catch (e) { reject(new Error("media/upload 非 JSON: " + String(b).slice(0, 60))); } });
    });
    rq.on("timeout", () => rq.destroy(new Error("media/upload 超时")));
    rq.on("error", (e) => reject(new Error("media/upload 网络错误: " + e.message)));
    rq.end(body);
  });
}

// 客服账号名: 取租户名去掉空白, 截 16 字 (企微客服账号名长度限制)
function kfPickName(t) {
  const raw = String((t && t.Name) || "").replace(/\s+/g, "");
  const s = raw ? Array.from(raw).slice(0, GZH_KF_NAME_MAX).join("") : "";
  return s || "在线客服";
}

// 幂等开通: 已有「可用(manage_privilege=true)」账号直接复用, 没有就建一个。
// 返回 { ok, open_kfid, link, reused|created, reason? }
//   reason: auto_disabled / recent_try / list_failed / add_failed / no_privilege / error
async function kfProvision(t) {
  if (!GZH_KF_AUTO) return { ok: false, reason: "auto_disabled" };
  const now = Date.now();
  const prev = _kfProvLast.get(t.Id);
  if (prev && !prev.ok && now - prev.ts < 60000) return { ok: false, reason: "recent_try" };
  let out;
  try {
    const token = await qyTokenLocal(t.Code);
    const lb = await qyKfPost("account/list", token, { cursor: "", limit: 100 });
    if (!qyOk(lb)) {
      const ec = Number(lb && lb.errcode);
      console.warn(`[KF-AUTO] tenant=${t.Id} account_list errcode=${ec} ${String((lb && lb.errmsg) || "").slice(0, 60)}`);
      out = { ok: false, errcode: ec, reason: "list_failed" };
      return out;
    }
    const list = lb.account_list || [];
    const usable = list.filter((a) => a && a.manage_privilege === true && a.open_kfid);
    if (usable.length) {
      const a = usable[0];
      console.log(`[KF-AUTO] tenant=${t.Id} 复用已有可用账号 kfid=${a.open_kfid}`);
      out = { ok: true, open_kfid: String(a.open_kfid), link: kfLinkOf(String(a.open_kfid)), reused: true };
      return out;
    }
    const name = kfPickName(t);
    // 同名但无权限: 企微不许重名, 再建会被拒 → 如实回报「需管理员勾一次」
    const dup = list.find((a) => String((a && a.name) || "") === name);
    if (dup) {
      console.warn(`[KF-AUTO] tenant=${t.Id} 同名账号 ${dup.open_kfid} 无管理权限 (API 不可补授权)`);
      out = { ok: false, open_kfid: String(dup.open_kfid || ""), reason: "no_privilege", name: name };
      return out;
    }
    let mediaId = "";
    try {
      if (GZH_KF_LOGO && fs.existsSync(GZH_KF_LOGO)) {
        const up = await qyKfUploadMedia(token, GZH_KF_LOGO, "image");
        if (qyOk(up) && up.media_id) mediaId = String(up.media_id);
        else console.warn(`[KF-AUTO] tenant=${t.Id} 头像上传失败 errcode=${up && up.errcode} (继续无头像建号)`);
      }
    } catch (e) { console.warn(`[KF-AUTO] tenant=${t.Id} 头像上传异常: ${e.message} (继续无头像建号)`); }
    const payload = { name: name };
    if (mediaId) payload.media_id = mediaId;
    const j = await qyKfPost("account/add", token, payload);
    if (!qyOk(j) || !j.open_kfid) {
      console.warn(`[KF-AUTO] tenant=${t.Id} account/add 失败 errcode=${j && j.errcode} ${String((j && j.errmsg) || "").slice(0, 80)}`);
      out = { ok: false, errcode: Number(j && j.errcode), errmsg: String((j && j.errmsg) || "").slice(0, 80), reason: "add_failed" };
      return out;
    }
    const kfid = String(j.open_kfid);
    // 建完当场复验「权限 + 收发」: 一键接入能不能真收发话, 只认这两项实测, 不假设
    const after = await qyKfPost("account/list", token, { cursor: "", limit: 100 });
    const me = (after.account_list || []).find((a) => a.open_kfid === kfid);
    const pv = me ? me.manage_privilege === true : false;
    const sy = await qyKfPost("sync_msg", token, { token: "", limit: 10, open_kfid: kfid });
    console.log(`[KF-AUTO] tenant=${t.Id} 建号完成 kfid=${kfid} pv=${pv} sync=${sy && sy.errcode}`);
    out = { ok: pv, open_kfid: kfid, link: kfLinkOf(kfid), created: true, sync_errcode: Number(sy && sy.errcode), reason: pv ? "" : "no_privilege" };
    return out;
  } catch (e) {
    console.warn(`[KF-AUTO] tenant=${t.Id} 异常: ${e.message}`);
    out = { ok: false, reason: "error", detail: String(e.message).slice(0, 120) };
    return out;
  } finally {
    _kfProvLast.set(t.Id, { ts: now, ok: !!(out && out.ok) });
  }
}

// 授权��库后异步补号: 不阻塞企微回调响应 (超时会触发重推), 失败由 kf-status 轮询兜底
function kfProvisionLater(tenantId) {
  if (!GZH_KF_AUTO) return;
  const tm = setTimeout(async () => {
    try {
      const [rows] = await pool.query("SELECT Id, Code, Name, Kind, Status, OriginalId FROM GzhTenants WHERE Id = ? LIMIT 1", [Number(tenantId)]);
      const t = rows[0];
      if (!t || String(t.Kind) !== "qywx" || Number(t.Status) !== 1) return;
      if (String(t.OriginalId || "").startsWith(GZH_PENDING_PREFIX)) return; // 还没认领
      const r = await kfProvision(t);
      console.log(`[KF-AUTO] tenant=${tenantId} 授权后补号 ${r && r.ok ? "完成 kfid=" + r.open_kfid : "未完成 reason=" + ((r && r.reason) || "?")}`);
    } catch (e) { console.warn(`[KF-AUTO] tenant=${tenantId} 后台补号异常: ${e.message}`); }
  }, 300);
  if (tm.unref) tm.unref();
}

// GET /api/gzh/tenant/kf-status?code= —— 微信客服接通检测 (10/4 一条龙: 扫码授权后客户一键自查「最后一步」)
//   state: ok=已接通(有客服账号) / empty=账号列表为空(需在企微后台建客服账号) / unbind=「通过API管理会话消息」未勾选 / disabled / error
//   权限: 仅租户属主 (UserId 双闸); token 走内部 qy_token 口(共享缓存), 任何密文/明文凭据不出服务。
app.get("/api/gzh/tenant/kf-status", authMiddleware, async (req, res) => {
  try {
    const code = String(req.query.code || "").trim();
    const [rows] = await pool.query("SELECT Id, Kind, Status FROM GzhTenants WHERE Code = ? AND UserId = ? LIMIT 1", [code, req.user.user_id]);
    const t = rows[0];
    if (!t || String(t.Kind) !== "qywx") return gzhErr(res, 404, "租户不存在");
    if (Number(t.Status) !== 1) return res.json({ success: true, state: "disabled", hint: "租户已停用，请先在列表中启用" });
    let tok;
    try {
      const r = await axios.get(`http://127.0.0.1:${PORT}/internal/gzh/qy_token?code=${encodeURIComponent(code)}`, {
        headers: { Authorization: "Bearer " + (process.env.INTERNAL_TOKEN || "") }, timeout: 9000,
      });
      tok = r.data && r.data.access_token;
      if (!tok) return res.json({ success: true, state: "error", errmsg: String((r.data && (r.data.errmsg || r.data.error)) || "取企业凭证失败").slice(0, 120) });
    } catch (e) {
      const body = (e.response && e.response.data) || {};
      return res.json({ success: true, state: "error", errmsg: String(body.errmsg || body.error || e.message).slice(0, 120) });
    }
    // 10/13 真枪修正: 官方路径是 kf/account/list (斜杠), 旧 account_list 下划线形式线上实测 404 空响应
    //   → kf-status 对任何租户恒判 error。改斜杠后 tenant7 真枪 errcode:0; tenant8 未接通时 48002 → unbind。
    const j = await qyGetJson("/cgi-bin/kf/account/list?access_token=" + encodeURIComponent(tok));
    if (qyOk(j)) {
      // 10/20 修正假绿灯: 10/19 线上实锤「列表非空但单账号 manage_privilege=false」→ 旧实现照样回 ok,
      //   客户看到绿灯、消息全 48007 卡死 (由杉软件号 9184 次 SYNC_FAIL)。改按每账号权限判:
      //   只有存在 manage_privilege=true 的账号才算 ok; 全是无权限号 = nopriv (需管理员勾一次, API 补不了)。
      const all = (j.account_list || []).map((a) => ({
        name: String((a && a.name) || "").slice(0, 30),
        open_kfid: String((a && a.open_kfid) || ""),
        manage_privilege: !!(a && a.manage_privilege === true),
      }));
      const accounts = all.filter((a) => a.manage_privilege);
      if (!accounts.length && all.length && GZH_KF_AUTO) {
        // 自助兜底: 客户自己建的全是无权限号时, 由本应用另建一个可用号 (同名会撞, 故换名)
        const [[row]] = await pool.query("SELECT Id, Code, Name, Kind, Status, OriginalId FROM GzhTenants WHERE Code = ? LIMIT 1", [code]);
        const r = await kfProvision(Object.assign({}, row, { Name: kfPickName(row) }));
        if (r && r.ok) {
          return res.json({ success: true, state: "ok", accounts: [{ name: "", open_kfid: r.open_kfid, manage_privilege: true }],
            kf_link: r.link, auto_created: true, note: "已自动开通可用客服账号，客户无需进企微后台" });
        }
      }
      if (!all.length) return res.json({ success: true, state: "empty", accounts: [], hint: "该企业还没有微信客服账号，稍等自动创建" });
      if (!accounts.length) {
        return res.json({ success: true, state: "nopriv", accounts: all,
          hint: "已有客服账号未授权本应用" + (GZH_KF_AUTO ? "，自动开通未成功" : "") + "；请企业微信管理员到「应用管理→微信客服→通过API管理会话消息」勾选本应用与客服账号（一次性）" });
      }
      return res.json({ success: true, state: "ok",
        accounts: all.filter((a) => a.manage_privilege),
        kf_link: accounts[0].open_kfid ? kfLinkOf(accounts[0].open_kfid) : undefined,
        blocked: all.filter((a) => !a.manage_privilege).length || undefined });
    }
    const ec = Number(j.errcode);
    const st = [95012, 48002, 48004].includes(ec) ? "unbind" : "error";
    return res.json({ success: true, state: st, errcode: ec, errmsg: String(j.errmsg || "").slice(0, 120),
      hint: st === "unbind" ? "请在企业微信管理后台「应用管理→微信客服→通过API管理会话消息→前往配置」勾选本应用与客服账号（一次性动作）" : "调用微信客服接口失败" });
  } catch (e) { console.error("[KF-STATUS] ERROR", e); gzhErr(res, 500, "服务异常: " + e.message); }
});

// ========================================================================
// 10/20 老板令「必须改为傻瓜式一键操作接入，这样我们也方便用户也方便」
//   POST /api/gzh/kf/oneclick           —— 客户只填一个名称, 服务端把「建草稿 + 出授权码」一次做完
//   GET  /api/gzh/kf/oneclick/status    —— 同一入口轮询: 授权认领 + 客服账号自动开通进度一步到位
//   与旧两步(创建客服账号 → 扫码开通)完全兼容: 旧 pending 草稿会被直接复用, 不重复建。
// ========================================================================
function gzhAccessFeeGate(uid) {
  return (async () => {
    const feeExempt = String(process.env.ACCESS_FEE_EXEMPT_UIDS || "").split(",").map((x) => x.trim()).filter(Boolean);
    if (feeExempt.includes(String(uid))) return true;
    const [feeRows] = await pool.query(
      "SELECT COUNT(*) AS n FROM Orders WHERE Hwid = ? AND Plan = 'access_fee' AND Status = 'PAID'",
      ["uid:" + uid]
    );
    return !!(feeRows[0] && Number(feeRows[0].n) > 0);
  })();
}
function kfGenToken() { return crypto.randomBytes(16).toString("hex"); }
function kfGenAes() {
  let s = "";
  while (s.length < 64) s += crypto.randomBytes(48).toString("base64").replace(/[+/=]/g, "");
  return s.slice(0, 43);
}
async function kfMakeAuthLink(uid, name) {
  const src = TPL_ENABLED ? "tpl" : "suite";
  if (src === "tpl" ? !TPL_ENABLED : !SUITE_ENABLED) { const e = new Error("扫码授权通道暂未开放"); e.httpStatus = 503; throw e; }
  sweepSuiteStates();
  if (SUITE_STATES.size >= 20) { const oldest = SUITE_STATES.keys().next().value; SUITE_STATES.delete(oldest); }
  const state = crypto.randomBytes(8).toString("hex");
  let url = "", ttl = 0, kind = "install";
  if (src === "tpl") {
    const pt = await providerAccessToken();
    const r = await qyPostJson("/cgi-bin/service/get_customized_auth_url?provider_access_token=" + encodeURIComponent(pt), { state, templateid_list: [suiteCreds(src).id] });
    if (!qyOk(r) || !r.qrcode_url) { const e = new Error("获取代开发授权链接失败"); e.httpStatus = 502; throw e; }
    url = String(r.qrcode_url); ttl = Number(r.expires_in) || 864000; kind = "qrcode";
  } else {
    const tok = await suiteAccessToken(src, false);
    const pre = await qyGetJson("/cgi-bin/service/get_pre_auth_code?suite_access_token=" + encodeURIComponent(tok));
    if (!qyOk(pre) || !pre.pre_auth_code) { const e = new Error("获取预授权码失败"); e.httpStatus = 502; throw e; }
    url = "https://open.work.weixin.qq.com/3rdapp/install?suite_id=" + encodeURIComponent(suiteCreds(src).id) +
      "&pre_auth_code=" + encodeURIComponent(pre.pre_auth_code) +
      "&redirect_uri=" + encodeURIComponent(WEB_CONSOLE_URL) + "&state=" + state;
    ttl = Number(pre.expires_in) || 1200;
  }
  SUITE_STATES.set(state, { userId: uid, name: String(name || ""), ts: Date.now(), mode: src });
  suiteStatesSave();
  return { src, kind, url, ttl, state };
}

app.post("/api/gzh/kf/oneclick", authMiddleware, async (req, res) => {
  try {
    const uid = req.user.user_id;
    if (!Number.isInteger(uid) || uid <= 0) return gzhErr(res, 400, "user_id 非法");
    if (!(await gzhAccessFeeGate(uid))) {
      console.log("[KF-ONECLICK] FEE_GATE uid=" + uid + " need_access_fee");
      return res.status(402).json({ success: false, code: 402, error: "access_fee_required", message: "请先支付 99 元接入费，支付成功后即可一键接入" });
    }
    const name = String((req.body || {}).name == null ? "" : (req.body || {}).name).trim().slice(0, 30);
    if (!name) return gzhErr(res, 400, "请填写公司/客服名称（≤30 字）");

    // 已有待认领草稿 → 直接复用 (旧两步流程建的草稿也认), 只更新名称
    const [pendRows] = await pool.query(
      "SELECT Id, Code, Name FROM GzhTenants WHERE UserId = ? AND Kind = 'qywx' AND Status = 1 AND OriginalId LIKE ? ORDER BY Id DESC LIMIT 1",
      [uid, GZH_PENDING_PREFIX + "%"]
    );
    let tenantId = 0, code = "", pending = true;
    if (pendRows[0]) {
      tenantId = Number(pendRows[0].Id); code = String(pendRows[0].Code);
      if (String(pendRows[0].Name) !== name) await pool.query("UPDATE GzhTenants SET Name = ? WHERE Id = ? AND UserId = ?", [name, tenantId, uid]);
      console.log(`[KF-ONECLICK] uid=${uid} 复用草稿 tenant=${tenantId}`);
    } else {
      // 10/20 一键接入补洞: 企微 corp 与租户 1:1, 已授权的企业再扫码只会落回既有租户,
      //   新建草稿将永远停在 pending (客户盯着"等待扫码"到天亮) → 已接过就直接把既有租户的接通状态回给前端
      const [authRows] = await pool.query(
        "SELECT Id, Code, Name FROM GzhTenants WHERE UserId = ? AND Kind = 'qywx' AND Status = 1 AND OriginalId NOT LIKE ? ORDER BY Id DESC LIMIT 1",
        [uid, GZH_PENDING_PREFIX + "%"]
      );
      const at = authRows[0];
      if (at) {
        const r = await kfProvision(at);
        const ok = !!(r && r.ok);
        console.log(`[KF-ONECLICK] uid=${uid} 已有授权租户 tenant=${at.Id} → 直接复用 state=${ok ? "ok" : ((r && r.reason) || "?")}`);
        return res.json({
          success: true, already: true, tenant_id: at.Id, code: at.Code, name: at.Name,
          state: ok ? "ok" : (r && r.reason === "no_privilege" ? "nopriv" : "provisioning"),
          open_kfid: ok ? r.open_kfid : "", kf_link: ok ? r.link : undefined,
          auto_created: ok ? !!r.created : undefined,
          hint: ok
            ? "这个企业已经接入过了，客服链接如下；如需再接入另一家企业，请用「企业微信 · 扫码开通」"
            : (r && r.reason === "no_privilege"
              ? "这个企业已经接入过，但客服账号缺一次授权勾选：请管理员到企微后台「应用管理→微信客服→通过API管理会话消息」勾选本应用与客服账号"
              : "这个企业已经接入过，客服账号正在自动开通中（本页会自动刷新）"),
        });
      }
      // 走 ≤5 闸
      const [[{ cnt }]] = await pool.query("SELECT COUNT(*) AS cnt FROM GzhTenants WHERE UserId = ?", [uid]);
      if (cnt >= GZH_TENANT_MAX) return gzhErr(res, 400, `每个会员最多 ${GZH_TENANT_MAX} 个租户`);
      const cfg = JSON.stringify({
        human_keys: ["人工", "转人工", "找客服", "真人"],
        subscribe_text: "您好，欢迎咨询～有什么问题直接发文字就行，回复「人工」可转人工客服。",
        default_fallback: "收到！您把问题说详细点，我这边帮您解答；需要人工回复「人工」即可。",
      });
      let ins = null;
      for (let i = 0; i < 8 && !ins; i++) {
        const c = gzhGenCode();
        try {
          const [r] = await pool.query(
            `INSERT INTO GzhTenants (UserId, OriginalId, Code, Name, AppId, AppSecretCipher, MsgToken, Status, ConfigJson, KbVersion, Kind, QyAesKey)
             VALUES (?, ?, ?, ?, '', NULL, ?, 1, ?, 1, 'qywx', ?)`,
            [uid, GZH_PENDING_PREFIX + c, c, name, kfGenToken(), cfg, kfGenAes()]
          );
          ins = { id: r.insertId, code: c };
        } catch (e) {
          if (e && e.code === "ER_DUP_ENTRY") continue;
          throw e;
        }
      }
      if (!ins) return gzhErr(res, 500, "租户编号生成失败，请重试");
      tenantId = Number(ins.id); code = String(ins.code);
      gzhInvalidateBridge();
      console.log(`[KF-ONECLICK] uid=${uid} 新建草稿 tenant=${tenantId} code=${code}`);
    }
    const lnk = await kfMakeAuthLink(uid, name);
    console.log(`[KF-ONECLICK] uid=${uid} tenant=${tenantId} src=${lnk.src} kind=${lnk.kind}`);
    res.json({ success: true, tenant_id: tenantId, code, name, pending,
      mode: lnk.src, kind: lnk.kind, url: lnk.url, qrcode_url: lnk.kind === "qrcode" ? lnk.url : undefined, ttl: lnk.ttl });
  } catch (e) {
    console.error("[KF-ONECLICK] ERROR", e);
    gzhErr(res, e.httpStatus || 500, "服务异常: " + e.message);
  }
});

app.get("/api/gzh/kf/oneclick/status", authMiddleware, async (req, res) => {
  try {
    const uid = req.user.user_id;
    const code = String(req.query.code || "").trim();
    const sql = "SELECT Id, Code, Name, Kind, Status, OriginalId FROM GzhTenants WHERE UserId = ?" + (code ? " AND Code = ?" : "") +
      " ORDER BY Id DESC LIMIT 1";
    const [rows] = await pool.query(sql, code ? [uid, code] : [uid]);
    const t = rows[0];
    if (!t) return res.json({ success: true, state: "none" });
    if (String(t.Kind) !== "qywx") return res.json({ success: true, state: "none" });
    if (Number(t.Status) !== 1) return res.json({ success: true, state: "disabled", tenant_id: t.Id });
    if (String(t.OriginalId || "").startsWith(GZH_PENDING_PREFIX)) {
      return res.json({ success: true, state: "pending", tenant_id: t.Id, code: t.Code });
    }
    // 已授权: 顺带把客服账号状态一并回, 前端一次轮询就能收尾
    const r = await kfProvision(t);
    if (r && r.ok) {
      return res.json({ success: true, state: "ok", tenant_id: t.Id, code: t.Code, name: t.Name,
        open_kfid: r.open_kfid, kf_link: r.link, auto_created: !!r.created });
    }
    return res.json({ success: true, state: r && r.reason === "no_privilege" ? "nopriv" : "provisioning",
      tenant_id: t.Id, code: t.Code, name: t.Name,
      open_kfid: (r && r.open_kfid) || "", reason: (r && r.reason) || "?",
      errcode: (r && r.errcode) || undefined,
      hint: r && r.reason === "no_privilege"
        ? "该企业已有同名客服账号但未授权本应用；请管理员到企微后台「应用管理→微信客服→通过API管理会话消息」勾选本应用与客服账号（一次性）"
        : (r && r.reason === "add_failed"
          ? "自动开通客服账号被企微拒绝（errcode " + (r.errcode || "?") + " " + (r.errmsg || "") + "），我们运维会跟进；也可先按旧方式在企微后台自建一个客服账号"
          : "正在自动开通客服账号，请稍候（本页自动刷新）") });
  } catch (e) {
    console.error("[KF-ONECLICK-STATUS] ERROR", e);
    gzhErr(res, 500, "服务异常: " + e.message);
  }
});

// POST /api/gzh/suite/auth-link (authMiddleware) —— 控制台「扫码授权接入」入口
//   suite(第三方应用): get_pre_auth_code → install 链接; tpl(代开发): get_customized_auth_url → qrcode_url
//   (10/2 深夜文档实锤: 代开发不走 pre_auth_code, 授权链接=带参临时二维码 URL, 企业管理员扫码授权)。
app.post("/api/gzh/suite/auth-link", authMiddleware, async (req, res) => {
  try {
    const src = (req.body || {}).source === "tpl" ? "tpl" : "suite"; // 10/2 代开发: source=tpl 出代开发模板授权链接
    if (src === "tpl" ? !TPL_ENABLED : !SUITE_ENABLED) return gzhErr(res, 503, "扫码授权通道暂未开放");
    const uid = req.user.user_id;
    if (!Number.isInteger(uid) || uid <= 0) return gzhErr(res, 400, "user_id 非法");
    // 10/13 接入费门禁（老板拍板：99 元一次性门槛费，不抵扣、不返佣）
    // 已付判定: Orders(Hwid=uid:N, Plan=access_fee, Status=PAID)；白名单 ACCESS_FEE_EXEMPT_UIDS 存量免检
    {
      const feeExempt = String(process.env.ACCESS_FEE_EXEMPT_UIDS || "").split(",").map((x) => x.trim()).filter(Boolean);
      if (!feeExempt.includes(String(uid))) {
        const [feeRows] = await pool.query(
          "SELECT COUNT(*) AS n FROM Orders WHERE Hwid = ? AND Plan = 'access_fee' AND Status = 'PAID'",
          ["uid:" + uid]
        );
        if (!feeRows[0] || feeRows[0].n === 0) {
          console.log("[SUITE] FEE_GATE uid=" + uid + " src=" + src + " need_access_fee");
          return res.status(402).json({ success: false, code: 402, error: "access_fee_required", message: "请先支付 99 元接入费，支付成功后即可扫码授权" });
        }
      }
    }
    const name = String((req.body || {}).name == null ? "" : (req.body || {}).name).trim().slice(0, 30);
    sweepSuiteStates();
    if (SUITE_STATES.size >= 20) { const oldest = SUITE_STATES.keys().next().value; SUITE_STATES.delete(oldest); } // 防积压 suiteStatesSave();
    const state = crypto.randomBytes(8).toString("hex");
    let url = "", ttl = 0, kind = "install";
    if (src === "tpl") {
      const pt = await providerAccessToken();
      const r = await qyPostJson("/cgi-bin/service/get_customized_auth_url?provider_access_token=" + encodeURIComponent(pt), { state, templateid_list: [suiteCreds(src).id] });
      if (!qyOk(r) || !r.qrcode_url) {
        console.warn("[SUITE] CUSTOMURL_FAIL errcode=" + (r && r.errcode));
        return gzhErr(res, 502, "获取代开发授权链接失败");
      }
      url = String(r.qrcode_url); ttl = Number(r.expires_in) || 864000; kind = "qrcode";
    } else {
      const tok = await suiteAccessToken(src, false);
      const pre = await qyGetJson("/cgi-bin/service/get_pre_auth_code?suite_access_token=" + encodeURIComponent(tok));
      if (!qyOk(pre) || !pre.pre_auth_code) {
        console.warn("[SUITE] PREAUTH_FAIL errcode=" + (pre && pre.errcode));
        return gzhErr(res, 502, "获取预授权码失败");
      }
      url = "https://open.work.weixin.qq.com/3rdapp/install?suite_id=" + encodeURIComponent(suiteCreds(src).id) +
        "&pre_auth_code=" + encodeURIComponent(pre.pre_auth_code) +
        "&redirect_uri=" + encodeURIComponent(WEB_CONSOLE_URL) + "&state=" + state;
      ttl = Number(pre.expires_in) || 1200;
    }
    SUITE_STATES.set(state, { userId: uid, name, ts: Date.now(), mode: src });
    suiteStatesSave();
    console.log(`[SUITE] AUTH-LINK uid=${uid} src=${src} kind=${kind} state=${state.slice(0, 8)}***`);
    res.json({ success: true, mode: src, kind, url, qrcode_url: kind === "qrcode" ? url : undefined, state, ttl });
  } catch (e) {
    console.error("[SUITE-LINK] ERROR", e);
    gzhErr(res, e.httpStatus || 500, "服务异常: " + e.message);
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