// wechatbot-payment/server.js - 微客 AI 助手 支付服务
// 老板 8/25 拍板 A 定价: 月卡 39 / 季卡 99 / 年卡 299
// 端口: 4470 (跟 wechatbot-auth 4460 / payment-notify 3401 / wechat-ai-proxy 6000 错开)
// 数据库: weikeai_license (复用 Licenses/Orders 表)
// 端点:
//   GET  /api/payment/plans              → 三档套餐
//   GET  /api/payment/quote?plan=xxx     → (JWT) M3 升级报价 (新购原价/续费顺延/补差/抵扣换购/拒绝)
//   POST /api/payment/create-order       → (JWT) {plan} → 虎皮椒下单, 返回 url_qrcode (+quote)
//   POST /api/payment/notify             → 虎皮椒回调, 验签 + 激活套餐
//   GET  /api/payment/orders             → (JWT) 当前用户订单列表
//   GET  /api/payment/license            → (JWT) 当前用户 LicenseKey (给 wechat-ai-jwt 用)
//   GET  /agent                          → 渠道采购页 (老板 9/28; 数据走 /api/payment/agent/*)
//   GET|POST /api/payment/agent/*        → (JWT+白名单) 渠道价目/下单/查单; 回调 AGENT- 前缀自动发码
//   GET  /health                         → 健康检查
// 虎皮椒凭证: **只从环境变量读**, 不再在源码里留明文 (v5.8.11 老板 9/13 拍板"改")。
//   为什么必须删: 回调验签只用 AppKey —— 只要 AppKey 泄露, 攻击者就能给**自己那笔未付款订单**
//   签一个 status=OD 的回调, 直接白拿套餐 (下单能拿到自己的 trade_order_id, 金额也知道)。
//   所以 ①源码不留明文 (仓库私有也不留, 防哪天泄) ②回调再加一道向网关核验 (见 gatewayConfirmsPaid)。
//   Gateway: https://api.xunhupay.com/payment/do.html
require("dotenv").config();

const express = require("express");
const mysql = require("mysql2/promise");
const axios = require("axios");
const crypto = require("crypto");
const jwt = require("jsonwebtoken");
const { v4: uuidv4 } = require("uuid");
// 推荐返佣共享逻辑 (老板 9/18 拍板): 佣金入账 + 下单抵扣; 口径与 auth 服务 referralBalances 一致
const { accrueReferralCommission, referralAvailableBalance, round2 } = require("./referral-common");
// 渠道激活码 (老板 9/28: 只对白名单手机号开放, 付款回调自动发码; 纯逻辑在 agent.js 可单测)
const path = require("path");
const fs = require("fs");
const AGENT = require("./agent");
const AGENT_ALLOWLIST = process.env.AGENT_ALLOWLIST || ""; // "手机号:代号,..." 只存 ECS .env, 严禁进仓库

const PORT = parseInt(process.env.PORT || "4470");
const JWT_SECRET = process.env.JWT_SECRET; if (!JWT_SECRET) throw new Error("JWT_SECRET env required (发布安全: 不再提供默认值)");
const HUPIJIAO_APP_ID = process.env.HUPIJIAO_APP_ID;
const HUPIJIAO_APP_KEY = process.env.HUPIJIAO_APP_KEY;
if (!HUPIJIAO_APP_ID || !HUPIJIAO_APP_KEY) {
  throw new Error("HUPIJIAO_APP_ID / HUPIJIAO_APP_KEY env required (发布安全: 不再提供默认值)");
}
const HUPIJIAO_GATEWAY = "https://api.xunhupay.com/payment/do.html";
const HUPIJIAO_QUERY = "https://api.xunhupay.com/payment/query.html";
// ⚠ 9/28 实锤: 回调 URL 必须带 /api/payment 前缀 — 旧默认 …/wechatbot/payment/notify 经 nginx
//   剥前缀后到后端是 /notify, 与路由 /api/payment/notify 不匹配 → 虎皮椒回调恒 404 (上线起就这样,
//   9/23 审计"真实回调一次没进来过"即此因; 此前靠客户端轮询兜底, 9/28 老板 ¥15 采购单踩实后修)。
const NOTIFY_URL = process.env.NOTIFY_URL || "https://dingdang.asia/wechatbot/payment/api/payment/notify";
// 加油包计入云端账本 (ai 服务的内网端点, 与 dingdang 侧同一套 INTERNAL_TOKEN)
const AI_INTERNAL_URL = process.env.AI_INTERNAL_URL || "http://127.0.0.1:6000";
const INTERNAL_TOKEN = process.env.INTERNAL_TOKEN || "";
const PACK700_BONUS = parseInt(process.env.PACK700_BONUS || "700", 10);

// ========================================================================
// 三档套餐 (老板 8/25 拍板 A → 9/4 定价封版 → **v3 改版 老板 2026-11-25 定版, 对标叮当小宝CS**):
//   月价 28/88/168 (旧 68/238/488, 全线腰斩甩卖); 年卡=月×10 (充10送2, 替代「只付半年钱」);
//   季卡保留 (68/218/418); 额度数字一档不减 (畅享「不限量→3万/月」的闸门改动在 ai 侧,
//   本表只管钱与对外文案); 周额度体系取消 (付费即整月到账; 云端闸门从来只有月池+日闸,
//   周桶只活在老客户端 limits.rs 本地显示, 随 5.9.61 出包删除);
//   加油包家族 (包=本档池 1/4, 单价高于本档月池防倒挂, 全部永久有效用到完为止):
//     标准 ¥9.9/700 / 专业 ¥28/3,000 / 畅享 ¥48/7,500;
//     免费版首单包 ¥9.9/700 终身限购 1 次 (发放与限购账都在 auth 注册链, 不经本服务下单);
//   旧 pack700 (¥19.8/700) **停售**: 移出本表 → /plans 与 create-order 都不再认它;
//     存量 PENDING 单补账与推荐奖励仍走 PACK_FAMILY 特判 (见 notify/reconcile)。
//   推荐体系 v3: 「注册成功双方各 +700 条」, 现金返佣/提现取消 (见 referral 闸)。
// ========================================================================
// 2026-11-28 企微版上市 (老板拍板叮当 v3 68/198/498): 双产品线定价拆到 plans.js (纯数据可单测)。
//   PLANS / PACK_FAMILY 保持 = weike 线 (存量个人微信 100% 零回退, 渠道价目表口径不变);
//   wecom 线套餐与额度严格隔离走 PLANS_BY_LINE.wecom / PACK_FAMILY_BY_LINE.wecom。
const {
  productLineOf, PLANS, PLANS_BY_LINE, PACK_FAMILY, PACK_FAMILY_BY_LINE,
  isPackPlanIn, normalizeTierKey, tierRank, wecomFreePackDecision, WECOM_FREE_PACK_PLAN,
} = require("./plans");
const isPackPlan = (p) => isPackPlanIn(PACK_FAMILY, p); // 存量口径 (weike 包家族, 兼容既有引用)
const linePlansOf = (line) => PLANS_BY_LINE[line] || PLANS_BY_LINE.weike;
const linePacksOf = (line) => PACK_FAMILY_BY_LINE[line] || PACK_FAMILY_BY_LINE.weike;
const isLinePackPlan = (line, p) => isPackPlanIn(linePacksOf(line), p);

// 渠道拿货价与 PLANS 的一致性闸 (PLANS 改名/删档时启动即炸, 不然回调会发不存在的套餐)
AGENT.assertPricesConsistent(PLANS);

// ========================================================================
// M3 升级换购 (老板 9/9 拍板"完善所有升级逻辑"): 档位序/剩余价值抵扣/顺延/拒绝 — 纯逻辑在 upgrade.js (可单测)
// ========================================================================
const UPGRADE = require("./upgrade");
const Q = require("./quote");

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
    req.user = jwt.verify(token, JWT_SECRET, { algorithms: ["HS256"] });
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

async function hupijiaoCreateOrder(plan, tradeNo, productLine) {
  // 支付页标题按产品线切换 (客户微信支付页可见): wecom=智能办公助手(11/29中性名) / qianniu=微客AI助手·千牛版(12-06) / 缺省=微客AI助手
  const APP_TITLE = productLine === "wecom" ? "智能办公助手" : productLine === "qianniu" ? "微客AI助手·千牛版" : "微客AI助手";
  const params = {
    version: "1.1",
    appid: HUPIJIAO_APP_ID,
    trade_order_id: tradeNo,
    total_fee: plan.price.toFixed(2),
    // PLANS 里只有 tier/label, **没有 name** → 旧码下单标题是"微客AI助手 - undefined",
    //   这行字会直接出现在客户的微信支付页面上。
    title: `${APP_TITLE} - ${plan.tier || plan.label || plan.id}`,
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

// M3b (9/10 二维码不显示根治): rc56 收紧 CSP 后 img-src 白名单无 api.xunhupay.com →
// webview 拒载二维码图 → onerror 恒裂。服务端把二维码图拉下来转 data URL 回传
// (data: 本就在 img-src 白名单), 客户端零改动; 拉图失败回退原链接 (不比现状差)。
async function inlineQrDataUrl(url) {
  try {
    if (!url || !/^https:\/\//.test(url)) return url;
    const r = await axios.get(url, { responseType: "arraybuffer", timeout: 8000, maxRedirects: 5 });
    const ct = String((r.headers && r.headers["content-type"]) || "");
    if (!/^image\//.test(ct)) return url;
    const b64 = Buffer.from(r.data).toString("base64");
    return `data:${ct.split(";")[0]};base64,${b64}`;
  } catch (e) {
    console.warn("[CREATE-ORDER] 二维码内联失败, 回退原链接:", e.message);
    return url;
  }
}

/// 向虎皮椒查一笔订单的真实状态。
///   ⚠ 2026-09-13 实测: 查询接口的字段名是 **out_trade_order**, 用 trade_order_id 会永远返回
///   "Invalid open_order_id or out_trade_order!" (仓库里旧实现就是这么写的, 所以从来没被调用过)。
///   实测返回: {errcode:0, data:{status:"WP", total_amount:"19.80", paid_date:null, transaction_id:null,…}}
///   未支付 = "WP"; 已支付 = "OD" (与回调同口径)。
async function hupijiaoQuery(tradeNo) {  const params = {
    appid: HUPIJIAO_APP_ID,
    out_trade_order: tradeNo,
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

// 把"客户花钱买的加油包"真正记进云端账本。
//   ai 服务才是做硬闸的那一方 (客户端本地 bonus 只影响本地显示)。
//   旧码只把订单标 PAID, 注释写"客户端轮询自行入账" → 客户端本地 +700, 云端仍在 2800 处砍断,
//   客户花了 ¥19.8 却依旧被限流 = 付了钱没拿到东西。
async function creditPackToCloud(userId, amount, tradeNo, productLine) {
  if (!INTERNAL_TOKEN) {
    console.error(`[NOTIFY] INTERNAL_TOKEN 未配置 → 加油包未计入云端账本 tradeNo=${tradeNo} userId=${userId} 需人工补 ${amount} 条`);
    return false;
  }
  const line = productLine === "wecom" || productLine === "qianniu" ? productLine : "weike"; // 条数入对应产品线账本 (绝不互用)
  try {
    const r = await axios.post(
      `${AI_INTERNAL_URL}/internal/quota-bonus`,
      { user_ids: [userId], amount, product_line: line },
      {
        headers: { Authorization: `Bearer ${INTERNAL_TOKEN}`, "Content-Type": "application/json" },
        timeout: 8000,
        validateStatus: () => true,
      }
    );
    if (r.status >= 200 && r.status < 300 && r.data && r.data.success) {
      console.log(`[NOTIFY] 加油包已计入云端账本 userId=${userId} +${amount} tradeNo=${tradeNo}`);
      return true;
    }
    console.error(`[NOTIFY] 加油包入账失败 HTTP ${r.status} tradeNo=${tradeNo} body=${JSON.stringify(r.data).slice(0, 200)} → 需人工补 ${amount} 条`);
    return false;
  } catch (e) {
    console.error(`[NOTIFY] 加油包入账异常 tradeNo=${tradeNo}: ${e.message} → 需人工补 ${amount} 条`);
    return false;
  }
}

// ========================================================================
// 回调核验: 向虎皮椒问一次"这笔单到底付没付"。
//   为什么必须做 (v5.8.11): 回调只验签名, 而签名只需要 AppKey —— 泄露即可伪造"已支付"。
//   向网关问一次是唯一伪造不了的一环: 响应来自虎皮椒, 攻击者无法影响。
//   三种裁决 (关键设计, 宁可放过不可误杀真付款):
//     paid    —— status=OD 或带了 paid_date/transaction_id → 正常激活
//     unpaid  —— 明确查到未支付 (status=WP 之类) → 拒单并返回 fail (虎皮椒会重试; 真付款届时会被确认)
//                —— 攻击者伪造的那笔单在网关那儿永远是未支付, 于是永远激活不了
//     unknown —— 查询失败/超时/errcode 非 0 → **照常激活** + 打 ERROR 留痕
//                因为"客户付了钱没激活"远比"极小概率的伪造"严重, 绝不因我方故障阻断付款客户
const QUERY_RETRY = parseInt(process.env.HUPIJIAO_QUERY_RETRY || "3", 10);
async function gatewayConfirmsPaid(tradeNo) {
  let last = null;
  for (let i = 0; i < QUERY_RETRY; i++) {
    try {
      const r = await hupijiaoQuery(tradeNo);
      last = r;
      if (r && r.errcode === 0 && r.data) {
        const d = r.data;
        const st = String(d.status || "").toUpperCase();
        if (st === "OD" || d.paid_date || d.transaction_id) {
          return { verdict: "paid", status: st, data: d };
        }
        return { verdict: "unpaid", status: st || "(空)", data: d };
      }
      console.warn(`[NOTIFY] 网关核验第 ${i + 1} 次未取到明确状态: ${JSON.stringify(r).slice(0, 200)}`);
    } catch (e) {
      last = { err: e.message };
      console.warn(`[NOTIFY] 网关核验第 ${i + 1} 次异常: ${e.message}`);
    }
    if (i < QUERY_RETRY - 1) await new Promise((res) => setTimeout(res, 1000));
  }
  return { verdict: "unknown", raw: last };
}

// ========================================================================
// 激活套餐 (M3: 升级换购/续费顺延, 结构决定在事务内自算, 与 create-order 同一批纯函数 → 口径一致)
// 幂等: 只有把订单从 PENDING→PAID 的 affectedRows=1 那次才真正插入, 双回调只生效一次
// ========================================================================
// ========================================================================
// 对账兜底 (R3-P0-1, 9/29 审计实锤: 回调是唯一发卡/激活触发器, 回调一丢 = 钱收了码不发)
//   两层: ①触发式 — 渠道商查单/零售订单列表时, 对 PENDING>30min 且 24h 内的单顺手向网关查一次
//         ②定时式 — 每小时扫全部 PENDING>30min 的零售+渠道单向网关补账 (REDEEM 0 元单排除)
//   安全性: 补账只信网关 (gatewayConfirmsPaid verdict=paid 才动), unknown/unpaid 一律跳过
//         等下轮; 激活/发码全部复用既有幂等链 (activateLicense / agentOrderFulfill 条件更新闸),
//         回调与对账同时到达也只生效一次。不新增 Status 值 (9/28 REFUND_PENDING 回归教训)。
// ========================================================================
const RECONCILE_MIN_AGE_MIN = parseInt(process.env.RECONCILE_MIN_AGE_MIN || "30", 10);
const RECONCILE_INTERVAL_MS = parseInt(process.env.RECONCILE_INTERVAL_MS || "3600000", 10);
const RECONCILE_BATCH = parseInt(process.env.RECONCILE_BATCH || "50", 10);
const RECONCILE_TRIGGER_MAX_AGE_H = 24; // 触发式只看 24h 内的单 (老尸体单交给定时式, 防列表请求打爆网关)
const reconcileTriggerThrottle = new Map(); // tradeNo -> last trigger ts (5min 内同单只查一次网关)

function reconcileUidFromHwid(hwid) {
  const userId = parseInt(String(hwid || "").replace(/^uid:/, ""), 10);
  return Number.isFinite(userId) && userId > 0 ? userId : 0;
}

// 零售单补账: 与 notify 第 4/5 段同构 (pack700 加油包特例 / activateLicense), 差别只在
// 没有回调验签前提 → unknown 必须跳过 (notify 的 unknown 放行是建立在验签已过之上, 对账无此前提)。
async function reconcileOneRetailOrder(o) {
  const verdict = await gatewayConfirmsPaid(o.HupijiaoTradeNo);
  if (verdict.verdict !== "paid") return verdict.verdict;
  const userId = reconcileUidFromHwid(o.Hwid);
  if (!userId) {
    console.error(`[RECONCILE] 网关=已支付但订单 uid 解析失败, 需人工处理 tradeNo=${o.HupijiaoTradeNo} hwid=${o.Hwid}`);
    return "unknown";
  }
  const line = o.ProductLine === "wecom" ? "wecom" : "weike"; // 按单落库时产品线补账 (存量行=weike)
  if (o.Plan === "access_fee") {
    const [updF] = await pool.query(
      "UPDATE Orders SET Status = 'PAID', PaidAt = NOW(6) WHERE HupijiaoTradeNo = ? AND Status = 'PENDING'",
      [o.HupijiaoTradeNo]
    );
    if (updF.affectedRows > 0) console.log("[RECONCILE] 接入费补单 tradeNo=" + o.HupijiaoTradeNo + " userId=" + userId);
    return "paid";
  }
  if (linePacksOf(line)[o.Plan]) {
    const [upd] = await pool.query(
      "UPDATE Orders SET Status = 'PAID', PaidAt = NOW(6) WHERE HupijiaoTradeNo = ? AND Status = 'PENDING'",
      [o.HupijiaoTradeNo]
    );
    if (upd.affectedRows > 0) await creditPackToCloud(userId, linePacksOf(line)[o.Plan].bonus, o.HupijiaoTradeNo, line);
    console.log(`[RECONCILE] 加油包补账 tradeNo=${o.HupijiaoTradeNo} userId=${userId} line=${line}`);
    return "paid";
  }
  await activateLicense(userId, o.Plan, o.HupijiaoTradeNo, o.Id, line);
  console.log(`[RECONCILE] 零售单补激活 tradeNo=${o.HupijiaoTradeNo} userId=${userId} plan=${o.Plan} line=${line} (回调丢失, 网关确认已付)`);
  return "paid";
}

async function reconcilePendingOrders() {
  try {
    const [retail] = await pool.query(
      "SELECT Id, HupijiaoTradeNo, Plan, Hwid, ProductLine FROM Orders WHERE Status = 'PENDING' AND HupijiaoTradeNo NOT LIKE 'REDEEM-%' AND CreatedAt < NOW(6) - INTERVAL ? MINUTE ORDER BY Id LIMIT ?",
      [RECONCILE_MIN_AGE_MIN, RECONCILE_BATCH]
    );
    let nPaid = 0;
    for (const o of retail) {
      try {
        if ((await reconcileOneRetailOrder(o)) === "paid") nPaid++;
      } catch (e) {
        console.error(`[RECONCILE] 零售单补账异常 tradeNo=${o.HupijiaoTradeNo}: ${e.message}`);
      }
    }
    const [agent] = await pool.query(
      "SELECT TradeNo FROM AgentOrders WHERE Status = 'PENDING' AND CreatedAt < NOW(6) - INTERVAL ? MINUTE ORDER BY Id LIMIT ?",
      [RECONCILE_MIN_AGE_MIN, RECONCILE_BATCH]
    );
    let nAgent = 0;
    for (const o of agent) {
      try {
        // agentOrderFulfill 自带幂等闸 + 金额核对 + 网关核验, data={} → 跳过回调金额字段核对
        const r = await agentOrderFulfill(o.TradeNo, {});
        if (r === "success") nAgent++;
      } catch (e) {
        console.error(`[RECONCILE] 渠道单补账异常 tradeNo=${o.TradeNo}: ${e.message}`);
      }
    }
    if (retail.length || agent.length) {
      console.log(`[RECONCILE] 本轮扫描: 零售PENDING=${retail.length} 补激活=${nPaid} / 渠道PENDING=${agent.length} 补发码=${nAgent}`);
    }
    await redeemOrphanSweep();
  } catch (e) {
    console.error("[RECONCILE] ERROR", e);
  }
}

// 兑换孤儿码自愈 (R3-P1-3): 事务A(占码+落单) commit 后、activateLicense 完成前进程死亡,
// 或激活异常后 releaseCode 自身失败 → 码 USED + REDEEM 单 PENDING = 客户持真金买的码无套餐。
// 补激活走 activateLicense 幂等闸; 降级被拒(rejected)则退码 (与主链同一处理)。
async function redeemOrphanSweep() {
  let rows;
  try {
    [rows] = await pool.query(
      `SELECT c.Code, c.Plan, c.ProductLine, c.UsedByUserId, o.Id AS OrderId, o.Hwid
         FROM ActivationCodes c JOIN Orders o ON o.HupijiaoTradeNo = CONCAT('REDEEM-', c.Code)
        WHERE c.Status = 'USED' AND o.Status = 'PENDING' LIMIT 20`
    );
  } catch (e) {
    console.error(`[REDEEM-SWEEP] 扫描异常: ${e.message}`);
    return;
  }
  for (const r of rows) {
    const userId = reconcileUidFromHwid(r.Hwid);
    if (!userId || (r.UsedByUserId && userId !== r.UsedByUserId)) {
      console.error(`[REDEEM-SWEEP] 孤儿码归属不一致需人工 code=${r.Code} UsedByUserId=${r.UsedByUserId} hwid=${r.Hwid}`);
      continue;
    }
    try {
      const activated = await activateLicense(userId, r.Plan, `REDEEM-${r.Code}`, r.OrderId, r.ProductLine === "wecom" || r.ProductLine === "qianniu" ? r.ProductLine : "weike");
      if (activated && activated.rejected) {
        // 降级被拒: 退码 + 单子标 FAILED-VOID (与主链 releaseCode 同款, 后缀用主键 Id 绝对唯一)
        await pool.query("UPDATE ActivationCodes SET Status='UNUSED', UsedByUserId=NULL, UsedAt=NULL WHERE Code=? AND UsedByUserId=?", [r.Code, userId]);
        await pool.query(
          "UPDATE Orders SET Status='FAILED', LocalTradeNo=CONCAT(LocalTradeNo,'-VOID-',Id) WHERE HupijiaoTradeNo=? AND Status IN ('PENDING','PAID','REFUND_PENDING')",
          [`REDEEM-${r.Code}`]
        );
        console.log(`[REDEEM-SWEEP] 孤儿码降级被拒已退码 code=${r.Code} userId=${userId}`);
      } else if (!activated || !activated.skipped) {
        console.log(`[REDEEM-SWEEP] 孤儿码补激活成功 code=${r.Code} userId=${userId} plan=${r.Plan}`);
      }
    } catch (e) {
      console.error(`[REDEEM-SWEEP] 孤儿码补激活失败 code=${r.Code} userId=${userId}: ${e.message}`);
    }
  }
}

// 触发式: 客户端/采购页轮询查单时顺手补账。5min 节流防打爆网关。
async function maybeTriggerReconcileTradeNo(kind, tradeNo, createdAt, status) {
  try {
    if (status !== "PENDING" || !tradeNo || !createdAt) return;
    const ageMs = Date.now() - new Date(createdAt).getTime();
    if (ageMs < RECONCILE_MIN_AGE_MIN * 60000 || ageMs > RECONCILE_TRIGGER_MAX_AGE_H * 3600000) return;
    const now = Date.now();
    const last = reconcileTriggerThrottle.get(tradeNo) || 0;
    if (now - last < 300000) return;
    reconcileTriggerThrottle.set(tradeNo, now);
    if (reconcileTriggerThrottle.size > 2000) {
      for (const [k, t] of reconcileTriggerThrottle) if (now - t >= 300000) reconcileTriggerThrottle.delete(k);
    }
    if (kind === "agent") {
      agentOrderFulfill(tradeNo, {}).then((r) => {
        if (r === "success") console.log(`[RECONCILE] 触发式补发码 tradeNo=${tradeNo}`);
      }).catch((e) => console.error(`[RECONCILE] 触发式补账异常 tradeNo=${tradeNo}: ${e.message}`));
    } else {
      const [rows] = await pool.query(
        "SELECT Id, HupijiaoTradeNo, Plan, Hwid, ProductLine FROM Orders WHERE HupijiaoTradeNo = ? LIMIT 1", [tradeNo]);
      if (rows.length) reconcileOneRetailOrder(rows[0]).catch((e) =>
        console.error(`[RECONCILE] 触发式补账异常 tradeNo=${tradeNo}: ${e.message}`));
    }
  } catch (e) {
    console.error(`[RECONCILE] maybeTrigger 异常 ${tradeNo}: ${e.message}`);
  }
}

const reconcileInitialTimer = setTimeout(reconcilePendingOrders, 60 * 1000);
reconcileInitialTimer.unref();
const reconcileIntervalTimer = setInterval(reconcilePendingOrders, RECONCILE_INTERVAL_MS);
reconcileIntervalTimer.unref();

async function activateLicense(userId, planId, tradeNo, orderId, productLine = "weike") {
  // 产品线分账 (2026-11-28 企微版): 套餐表按线取, 旧证撤销只限同线 —— wecom 激活绝不碰 weike 证。
  // 2026-12-06 千牛版: productLineOf 已在白名单层收口 (未知→weike), 这里直通即可。
  const line = productLine === "wecom" || productLine === "qianniu" ? productLine : "weike";
  const linePlans = linePlansOf(line);
  const plan = linePlans[planId];
  if (!plan) throw new Error(`unknown plan: ${planId} (line=${line})`);

  const conn = await pool.getConnection();
  try {
    await conn.beginTransaction();

    // 1) 条件更新订单 (PENDING → PAID), affectedRows=0 表示已被另一路回调处理 → 幂等返回
    const [upd] = await conn.query(
      "UPDATE Orders SET Status = 'PAID', PaidAt = NOW(6) WHERE HupijiaoTradeNo = ? AND Status = 'PENDING'",
      [tradeNo]
    );
    if (upd.affectedRows === 0) {
      await conn.commit();
      console.log(`[ACTIVATE] 幂等跳过 (订单非 PENDING) tradeNo=${tradeNo}`);
      return { skipped: true };
    }

    // 1.5) 推荐佣金入账 (老板 9/18 拍板): 与激活同事务, 激活回滚则佣金一并回滚。
    //   走到这里的单必然完成了 PENDING→PAID (真金白银已收), 即使下面报价被拒也已收款 → 照常计佣。
    // v3: 现金返佣取消 (老板 2026-11-25) —— 不再计佣, 推荐奖励走注册链发条数

    // 2) 读当前未过期订阅 (auth getActiveSubscription 同口径: Revoked=0, 同产品线, 取 ExpiresAt 最大, 且未过期)
    const current = await getCurrentLicenseInfo(conn, userId, line);

    // 3) 纯函数算动作 (报价按线套餐表注入)
    const q = computeUpgradeQuote(current, plan, linePlans);
    if (q.rejected) {
      // 理论上 create-order 已拦截; 走到这 = 报价后又买了别的 → 退回, 旧 License 原样不动 (钱已收未换档, 日志留痕)
      await conn.commit();
      // R2-P2-C8 (二轮审计 9/29): 钱收了档没换 = 客户全款买空气, 只靠 warn 日志人工翻发现不了。
      //   订单标 REFUND_PENDING (对账可查) + [ALERT] 前缀 error 留痕。
      //   ⚠ 必须排除 REDEEM 0 元单 (R2b 部署后影子 E2E 实锤: REDEEM 单被标 REFUND_PENDING
      //   后, redeem 链 releaseCode 的 Status IN('PENDING','PAID') 匹配不到 → LocalTradeNo
      //   残留 → 同码重兑撞唯一键, C1 修复被打回归)。0 元单无钱可退, 不进退款流程。
      await pool.query("UPDATE Orders SET Status='REFUND_PENDING' WHERE Id=? AND HupijiaoTradeNo NOT LIKE 'REDEEM-%'", [orderId]).catch(() => {});
      console.error(`[ALERT][ACTIVATE] 降级/缩周期兜底退回 — 已收款未换档, 需人工退款/换档: userId=${userId} plan=${planId} tradeNo=${tradeNo} orderId=${orderId}`);
      return { rejected: true, days: 0 };
    }

    const nowMs = Date.now();

    // 3a) M3 核心: renew = **同一条 License 顺延** (不换 Key / 不撤销 / 订单链整体迁移到原 LicenseId)
    //     — 换 Key 会打爆 wechat-ai-jwt (key 已烘进 JWT, 轮换即 401 静默断服)
    //     — 链迁移保证已付本金 = SUM(Orders.LicenseId=该License), 多续几次再 buyup 抵扣才不丢本金
    //     锚点 = 旧 ExpiresAt 与 NOW 的较大者 (防到期后来续把过去天数续回去)
    if (q.action === "renew" && current) {
      const anchorMs = Math.max(nowMs, current.expiresAtMs);
      const expiresAt = new Date(anchorMs + plan.days * 86400000);
      await conn.query("UPDATE Licenses SET Plan = ?, ExpiresAt = ? WHERE Id = ?", [planId, expiresAt, current.id]);
      await conn.query("UPDATE Orders SET LicenseId = ? WHERE HupijiaoTradeNo = ?", [current.id, tradeNo]);
      await conn.commit();
      console.log(`[ACTIVATE] userId=${userId} plan=${planId} tradeNo=${tradeNo} action=renew license#${current.id} 顺延至 ${expiresAt.toISOString()}`);
      return { licenseKey: current.licenseKey, licenseId: current.id, action: "renew", expiresAt: expiresAt.toISOString() };
    }

    // 3b) new / upgrade / buyup: 撤销旧 License + 插新 (buyup 从当前到期日顺延, 其余立即生效)
    //   ⚠ 撤销必须带 ProductLine 过滤: wecom 激活绝不碰 weike 证 (跨线零串权的核心闸)
    const expiresAt = new Date(Q.activationExpiryMs(q, plan, nowMs));
    await conn.query("UPDATE Licenses SET Revoked = 1 WHERE UserId = ? AND ProductLine = ?", [userId, line]);
    const licenseKey = uuidv4();
    const [result] = await conn.query(
      `INSERT INTO Licenses (LicenseKey, UserId, Plan, ProductLine, ActivatedAt, ExpiresAt, Hwid, Revoked)
       VALUES (?, ?, ?, ?, NOW(6), ?, NULL, 0)`,
      [licenseKey, userId, planId, line, expiresAt]
    );
    await conn.query("UPDATE Orders SET LicenseId = ? WHERE HupijiaoTradeNo = ?", [result.insertId, tradeNo]);

    await conn.commit();
    console.log(`[ACTIVATE] userId=${userId} plan=${planId} line=${line} tradeNo=${tradeNo} action=${q.action} expiresAt=${expiresAt.toISOString()}`);
    return { licenseKey, licenseId: result.insertId, action: q.action, expiresAt: expiresAt.toISOString() };
  } catch (e) {
    await conn.rollback();
    throw e;
  } finally {
    conn.release();
  }
}

// ========================================================================
// 首月特惠 (老板 2026-11-29 令: 实际扣款对齐官网 48/138/328, 新客首月 28)
//   资格 = 该用户 weike 线从未有过实付 > 0 的 PAID 订单 (0 元 REDEEM 单不算付费);
//   只作用于 std_monthly; 次月起按原价 48。查库失败按"不享受"处理 (宁可原价, 不误发).
// ========================================================================
async function weikeFirstMonthEligible(userId) {
  try {
    const [rows] = await pool.query(
      "SELECT COUNT(*) AS n FROM Orders WHERE Hwid = ? AND ProductLine = 'weike' AND Status = 'PAID' AND Amount > 0",
      [`uid:${userId}`]
    );
    return ((rows[0] && rows[0].n) || 0) === 0;
  } catch (e) {
    console.error("[FIRST-MONTH] 资格查询失败, 按原价处理", e.message);
    return false;
  }
}

// ========================================================================
// M3 升级/续费报价 + 有效期: 纯函数在 quote.js (与单测同一事实源), 此处只做 PLANS 注入
// ========================================================================
function computeUpgradeQuote(current, targetPlan, linePlans) {
  return Q.computeUpgradeQuote(current, targetPlan, linePlans || PLANS);
}

// 读用户当前未过期最高 License (含已付本金回溯); 无有效订阅 → null
//   productLine (2026-11-28 企微版): 按 (UserId, ProductLine) 分账, 缺省 weike = 存量零回退
async function getCurrentLicenseInfo(conn, userId, productLine = "weike") {
  const line = productLine === "wecom" || productLine === "qianniu" ? productLine : "weike";
  const [rows] = await conn.query(
    "SELECT Id, LicenseKey, Plan, ExpiresAt FROM Licenses WHERE UserId = ? AND ProductLine = ? AND Revoked = 0 AND ExpiresAt > NOW(6) ORDER BY ExpiresAt DESC LIMIT 1",
    [userId, line]
  );
  if (!rows || rows.length === 0) return null;
  const lic = rows[0];
  // 已付本金: 回溯该 License 激活订单 Amount (renew/buyup 链累加, 取本 License 及其顺延来源链的最早一笔本金)
  let pricePaid = null;
  try {
    const [ors] = await conn.query(
      "SELECT COALESCE(SUM(Amount), 0) AS amt FROM Orders WHERE LicenseId = ? AND Status = 'PAID'",
      [lic.Id]
    );
    if (ors && ors.length > 0) pricePaid = parseFloat(ors[0].amt) || null;
  } catch (e) {
    console.warn("[getCurrentLicenseInfo] 回溯已付本金失败 (按 0 处理, 顺延不受影响):", e.message);
  }
  // 无 LicenseId 回溯 (老数据): 按 plan id 查最近一笔 PAID (限同产品线, 防 wecom 借 weike 本金)
  if (pricePaid == null) {
    try {
      const [ors] = await conn.query(
        "SELECT Amount FROM Orders WHERE Plan = ? AND ProductLine = ? AND Status = 'PAID' ORDER BY Id DESC LIMIT 1",
        [lic.Plan, line]
      );
      if (ors && ors.length > 0) pricePaid = parseFloat(ors[0].Amount) || null;
    } catch (_) {}
  }
  return { id: lic.Id, plan: lic.Plan, pricePaid, expiresAtMs: new Date(lic.ExpiresAt).getTime(), licenseKey: lic.LicenseKey };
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
  // 2026-11-28 企微版: 追加 X-Product-Line (双产品线客户端共用本服务, 按线分账)
  res.setHeader("Access-Control-Allow-Headers", "Content-Type,Authorization,X-Product-Line");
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

// 套餐 (无需鉴权, 公开) — 按产品线出表: 缺省 weike (存量客户端零感知), wecom 客户端带 X-Product-Line
app.get("/api/payment/plans", (req, res) => {
  const productLine = productLineOf(req);
  const linePlans = linePlansOf(productLine);
  // 10/13 access_fee 是授权门槛费，只从门禁弹窗路径下单，不在订阅列表出现
  res.json(ok({
    product_line: productLine,
    plans: Object.values(linePlans).filter((p) => p.id !== "access_fee" && !p.hidden),
  }));
});

// ===========================================================================
// M3 升级报价 (需要 JWT): GET /api/payment/quote?plan=xxx
//   返回 { action, pay, credit, extendDays, message } — 客户端套餐页据此显示
//   "立即续费/补差价升级/抵扣换购", rejected 时 pay=0 + reason
//   pack700 特例 (2026-10-01): 加油包不动订阅 (notify 第 4 段同口径), 走订阅档位逻辑会
//   把「年卡客户加量」算成"改购更短周期"直接拒单 → 必须原价直购, 与 create-order 特例对齐。
// ===========================================================================
app.get("/api/payment/quote", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const productLine = productLineOf(req);
    const linePlans = linePlansOf(productLine);
    let plan = String(req.query.plan || "");
    // 遗留 id 兼容 (v5.4.x 客户端缓存里存的是裸 monthly)
    if (["monthly", "quarterly", "yearly"].includes(plan)) plan = "std_" + plan;
    const planObj = linePlans[plan];
    if (!planObj) {
      return res.status(400).json(err(400, `未知套餐: ${req.query.plan || "(空)"} (可选: ${Object.keys(linePlans).join(" / ")})`));
    }
    const conn = await pool.getConnection();
    let current;
    try {
      current = await getCurrentLicenseInfo(conn, userId, productLine);
    } finally {
      conn.release();
    }
    // 加油包 = 加量包, 不参与升级/顺延计算: 原价直购, 有效期线不动 (条数文案按包动态拼, 不再硬编码 +700)
    const pack = isLinePackPlan(productLine, plan);
    let q = pack || plan === "access_fee"
      ? { action: "fee", pay: planObj.price, credit: 0, extendDays: 0, message: `加油包 +${(pack ? pack.bonus : 0).toLocaleString("en-US")} 条 · 原价直购 ¥${planObj.price}，不动套餐到期时间` }
      : computeUpgradeQuote(current, planObj, linePlans);
    // 首月特惠: 新客买标准版月卡付 ¥28, 次月起 ¥48
    if (!pack && productLine === "weike" && plan === "std_monthly" && !q.rejected && planObj.firstMonthPrice) {
      if (await weikeFirstMonthEligible(userId)) {
        q = { ...q, pay: planObj.firstMonthPrice, message: `新客首月特惠 ¥${planObj.firstMonthPrice}（次月起 ¥${planObj.price}/月）` };
      }
    }
    res.json(ok({
      product_line: productLine,
      quote: q.rejected
        ? { action: "reject", pay: 0, credit: 0, message: q.message }
        : { action: q.action, pay: q.pay, credit: q.credit, extendDays: q.extendDays, message: q.message },
      target: { id: plan, list_price: planObj.price },
      current: current ? { plan: current.plan, expires_at: new Date(current.expiresAtMs).toISOString(), price_paid: current.pricePaid } : null,
    }));
  } catch (e) {
    console.error("[QUOTE] ERROR", e);
    res.status(500).json(err(500, "报价失败: " + e.message));
  }
});

// ===========================================================================
// 创建订单 (需要 JWT)
// M3: 下单前先报价 — 金额=报价实付 (renew/buyup/upgrade 各按规则), 降级/缩周期直接拒单
// ===========================================================================
app.post("/api/payment/create-order", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const productLine = productLineOf(req); // 缺省 weike (存量客户端零感知)
    const linePlans = linePlansOf(productLine);
    let { plan } = req.body || {};
    plan = String(plan || "");
    // 遗留 id 兼容 (v5.4.x 客户端存的裸 monthly)
    if (["monthly", "quarterly", "yearly"].includes(plan)) plan = "std_" + plan;

    // v3 加油包档位门禁 (老板 2026-11-25): 包只能本档及以上购买 (同叮当 v3 买包错档拒)。
    //   wecom 特例 (老板 2026-11-28 拍板): 免费层可购体验包 pack1000_std 终身限购 1 次
    //   (PAID 历史 ≥1 拒单; 24h 内待支付单拒单防双开双付) —— 这是「免费→付费」的入口。
    if (isLinePackPlan(productLine, plan)) {
      const packDef = linePacksOf(productLine)[plan];
      const need = tierRank(packDef.min_tier);
      let curRank = 0;
      try {
        const connT = await pool.getConnection();
        try { const cur0 = await getCurrentLicenseInfo(connT, userId, productLine);
          curRank = tierRank(normalizeTierKey(cur0 && cur0.plan));
        } finally { connT.release(); }
      } catch (_) { curRank = 0; }
      if (curRank < need) {
        // wecom 免费层体验包限购闸 (档位不够但属体验包 → 走限购判定; 其余错档一律拒)
        if (productLine === "wecom" && plan === WECOM_FREE_PACK_PLAN) {
          let paidN = 0, pendN = 0;
          try {
            const [paidRows] = await pool.query(
              "SELECT COUNT(*) AS n FROM Orders WHERE Hwid = ? AND ProductLine = 'wecom' AND Plan = ? AND Status = 'PAID'",
              [`uid:${userId}`, WECOM_FREE_PACK_PLAN]);
            paidN = (paidRows[0] && paidRows[0].n) || 0;
            const [pendRows] = await pool.query(
              "SELECT COUNT(*) AS n FROM Orders WHERE Hwid = ? AND ProductLine = 'wecom' AND Plan = ? AND Status = 'PENDING' AND CreatedAt > DATE_SUB(NOW(6), INTERVAL 24 HOUR)",
              [`uid:${userId}`, WECOM_FREE_PACK_PLAN]);
            pendN = (pendRows[0] && pendRows[0].n) || 0;
          } catch (_) {}
          const blockedMsg = wecomFreePackDecision({ plan, curTierKey: "free", paidCount: paidN, pendingYoungCount: pendN });
          if (blockedMsg) {
            console.log(`[CREATE-ORDER] wecom 体验包限购拒单 userId=${userId} paid=${paidN} pending24h=${pendN}`);
            return res.status(400).json(err(400, blockedMsg));
          }
        } else {
          const tierNameCn = packDef.min_tier === "pro" ? "专业版" : packDef.min_tier === "unl" ? "畅享版" : "标准版";
          return res.status(400).json(err(400, `该加油包仅限${tierNameCn}及以上用户购买`));
        }
      }
    }
    if (!plan || !linePlans[plan]) {
      return res.status(400).json(err(400, `plan 必须是套餐 id (如 std_monthly / std_yearly / pro_yearly / unl_monthly / 加油包), 收到: ${plan || "(空)"}`));
    }
    const planObj = linePlans[plan];

    // M3: 报价 (加油包不动订阅, 原价直购) — 按线套餐表报价
    let quote = null;
    let finalAmount = planObj.price;
    if (!isLinePackPlan(productLine, plan) && plan !== "access_fee") {
      const conn0 = await pool.getConnection();
      let current = null;
      try {
        current = await getCurrentLicenseInfo(conn0, userId, productLine);
      } finally {
        conn0.release();
      }
      quote = computeUpgradeQuote(current, planObj, linePlans);
      if (quote.rejected) {
        return res.status(400).json(err(400, quote.message));
      }
      finalAmount = quote.pay;
      // 首月特惠 (老板 2026-11-29 令): 新客首月按 ¥28 下单, 与 quote 同口径
      if (productLine === "weike" && plan === "std_monthly" && planObj.firstMonthPrice
          && await weikeFirstMonthEligible(userId)) {
        finalAmount = planObj.firstMonthPrice;
        quote = { ...quote, pay: finalAmount, message: `新客首月特惠 ¥${finalAmount}（次月起 ¥${planObj.price}/月）` };
      }
    }

    // 1) 生成本地订单号 (WAI/WCOM-YYYYMMDDHHMMSS-6位随机; 企微线 WCOM- 前缀与个人微信隔离)
    const now = new Date();
    const pad = (n) => String(n).padStart(2, "0");
    const ts = `${now.getUTCFullYear()}${pad(now.getUTCMonth() + 1)}${pad(now.getUTCDate())}${pad(now.getUTCHours())}${pad(now.getUTCMinutes())}${pad(now.getUTCSeconds())}`;
    // 千牛线 QNB- 前缀 (12-06): 与 WAI/WCOM 隔离; 对账按 LocalTradeNo 前缀即可分线
    const tradePrefix = productLine === "wecom" ? "WCOM" : productLine === "qianniu" ? "QNB" : "WAI";
    const tradeNo = `${tradePrefix}-${ts}-${crypto.randomBytes(3).toString("hex")}`;

    // 2) 订单落库 (v3 老板 2026-11-25: 现金返佣取消, 佣金抵扣闸**永久关死**; 表与余额账保留审计),
    //    FOR UPDATE 锁该用户佣金行防并发双花; 抵扣记 Orders.CommissionUsed;
    //    FAILED / 超24h未支付的订单不占余额 (余额派生口径自动释放, 无需显式回滚)。
    //    至少留 ¥0.01 走虎皮椒 (避免 0 元单)。
    let commissionUsed = 0;
    {
      const connC = await pool.getConnection();
      try {
        await connC.beginTransaction();
        // v3: 不再计佣/不再抵扣 —— 推荐奖励改「注册双方各 +700 条」(auth 注册链发放)
        // 2026-11-28: 落库带 ProductLine (回调/对账/限购闸全按行取线)
        await connC.query(
          "INSERT INTO Orders (HupijiaoTradeNo, LocalTradeNo, LicenseId, Plan, ProductLine, Amount, Status, CreatedAt, Hwid, CommissionUsed) VALUES (?, ?, NULL, ?, ?, ?, 'PENDING', NOW(6), ?, ?)",
          [tradeNo, tradeNo, plan, productLine, finalAmount, `uid:${userId}`, commissionUsed > 0 ? commissionUsed : null]
        );
        await connC.commit();
      } catch (e) {
        await connC.rollback().catch(() => {});
        throw e;
      } finally {
        connC.release();
      }
    }

    // 3) 调虎皮椒下单 (M3: 金额用实付, 构造浅拷贝不动 PLANS; 标题按产品线)
    let result;
    try {
      result = await hupijiaoCreateOrder({ ...planObj, price: finalAmount }, tradeNo, productLine);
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

    console.log(`[CREATE-ORDER] userId=${userId} plan=${plan} tradeNo=${tradeNo} list=¥${planObj.price} pay=¥${finalAmount}${quote ? " action=" + quote.action : ""}${commissionUsed > 0 ? " 佣金抵扣=¥" + commissionUsed : ""} qr=${result.url_qrcode || result.url}`);
    res.json(ok({
      trade_no: tradeNo,
      plan: planObj,
      // M3b: 二维码转 data URL 直出 (CSP img-src 白名单无虎皮椒域名, 外链图 webview 必裂)
      url_qrcode: await inlineQrDataUrl(result.url_qrcode),
      url: result.url,
      oderid: result.oderid,
      // v5.9.27: 实付金额 (报价后再扣佣金抵扣) — 客户端弹窗直接显示, 别再自己拿报价减
      pay_amount: finalAmount,
      // M3: 报价随单返回, 客户端支付弹窗显示"抵扣¥X, 实付¥Y"
      quote: quote ? { action: quote.action, pay: quote.pay, credit: quote.credit, extendDays: quote.extendDays, message: quote.message } : null,
      // 9/18 推荐佣金抵扣: 本单用佣金抵了多少钱 (前端可显示"佣金抵扣¥X, 实付¥Y")
      commission_used: commissionUsed > 0 ? commissionUsed : null,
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

    // 2.2) 渠道采购单分流 (AGENT- 前缀: 验签已在上面做, 发码链见 agentOrderFulfill)
    if (String(tradeNo).startsWith("AGENT-")) {
      const reply = await agentOrderFulfill(tradeNo, data);
      return res.send(reply);
    }

    // 2.5) 金额核对 (纵深防御): hash 已经证明回调来自虎皮椒, 这里再核一次"回调金额 == 下单金额"。
    //   注意: 只有回调里**确实带了金额字段**且与订单不一致时才拒 ——
    //   有的渠道回调不带 total_fee, 不能因为字段缺失就误杀真实付款。
    {
      const paidRaw = data.total_fee !== undefined ? data.total_fee : data.money;
      if (paidRaw !== undefined && paidRaw !== null && paidRaw !== "") {
        const paid = parseFloat(paidRaw);
        const [amtRows] = await pool.query(
          "SELECT Amount FROM Orders WHERE HupijiaoTradeNo = ? LIMIT 1",
          [tradeNo]
        );
        const expect = amtRows[0] ? parseFloat(amtRows[0].Amount) : NaN;
        if (Number.isFinite(paid) && Number.isFinite(expect) && Math.abs(paid - expect) > 0.01) {
          console.error(`[NOTIFY] 金额不一致 tradeNo=${tradeNo} 回调=${paid} 订单=${expect} → 拒, 待人工核对`);
          return res.send("fail");
        }
      }
    }

    // 3) 查订单 (ProductLine 随行取线: 激活/充包全走下单时刻那条线, 2026-11-28)
    const [orderRows] = await pool.query(
      "SELECT Id, Plan, ProductLine, Status FROM Orders WHERE HupijiaoTradeNo = ? LIMIT 1",
      [tradeNo]
    );
    if (!orderRows || orderRows.length === 0) {
      console.warn(`[NOTIFY] 订单不存在 tradeNo=${tradeNo}`);
      return res.send("fail");
    }
    const order = orderRows[0];
    // 存量行 DEFAULT 'weike' — 非明确 wecom/qianniu 一律按个人微信线 (零回退)
    const line = order.ProductLine === "wecom" || order.ProductLine === "qianniu" ? order.ProductLine : "weike";
    if (order.Status === "PAID") {
      console.log(`[NOTIFY] 订单已处理 tradeNo=${tradeNo}`);
      return res.send("success");
    }

    // 4) 反查 user_id (从 Orders.Hwid "uid:NNN" 提取)
    //   (上面那条 SELECT 没取 Hwid, 这里单独查一次; 旧码还留了一行对 orderRows.Hwid 的死代码)
    const [hwidRows] = await pool.query("SELECT Hwid FROM Orders WHERE HupijiaoTradeNo = ? LIMIT 1", [tradeNo]);
    const userIdStr = (hwidRows[0]?.Hwid || "").replace(/^uid:/, "");
    const userId = parseInt(userIdStr, 10);
    if (!userId || isNaN(userId)) {
      console.warn(`[NOTIFY] 订单 uid 解析失败: ${hwidRows[0]?.Hwid}`);
      return res.send("fail");
    }

    // 4.5) v5.8.11: 向虎皮椒核验这一笔到底付没付 (回调验签只证明"来自虎皮椒", 不证明"已付款")
    const verdict = await gatewayConfirmsPaid(tradeNo);
    if (verdict.verdict === "unpaid") {
      console.error(
        `[NOTIFY] 网关核验=未支付, 拒单 tradeNo=${tradeNo} status=${verdict.status} data=${JSON.stringify(verdict.data).slice(0, 200)}`
        + " —— 伪造回调/未付款回调已被拦下 (返回 fail, 真付款的话虎皮椒重试时会被确认)"
      );
      return res.send("fail");
    }
    if (verdict.verdict === "unknown") {
      console.error(
        `[NOTIFY] 网关核验无法判定 (查询失败), 按验签结果放行 tradeNo=${tradeNo} raw=${JSON.stringify(verdict.raw).slice(0, 200)}`
        + " —— 放行是为了不误伤已付款客户; 若后续出现异常订单请查这行"
      );
    } else {
      // 金额以网关为准再核一次 (回调里的 total_fee 是攻击者可填的, 网关的 total_amount 不是)
      const amtRows2 = await pool.query("SELECT Amount FROM Orders WHERE HupijiaoTradeNo = ? LIMIT 1", [tradeNo]);
      const expect2 = amtRows2[0] && amtRows2[0][0] ? parseFloat(amtRows2[0][0].Amount) : NaN;
      const gwAmt = parseFloat(verdict.data && verdict.data.total_amount);
      if (Number.isFinite(gwAmt) && Number.isFinite(expect2) && Math.abs(gwAmt - expect2) > 0.01) {
        console.error(`[NOTIFY] 网关金额与订单不一致 tradeNo=${tradeNo} 网关=${gwAmt} 订单=${expect2} → 拒单`);
        return res.send("fail");
      }
      console.log(`[NOTIFY] 网关核验通过 tradeNo=${tradeNo} status=${verdict.status} amount=${verdict.data && verdict.data.total_amount}`);
    }

    // 5) 激活 License (M2: 加油包特例 — 不动 Licenses, 只标订单已支付 + 计入云端账本)
    // 10/13 接入费: 一次性门槛费（拍板：不抵扣订阅、不返佣、不发License）
    // PAID 落账即止；auth 门禁以 Orders(Hwid=uid:N, Plan=access_fee, Status=PAID) 为凭
    if (order.Plan === "access_fee") {
      const [updFee] = await pool.query(
        "UPDATE Orders SET Status = 'PAID', PaidAt = NOW(6) WHERE HupijiaoTradeNo = ? AND Status = 'PENDING'",
        [tradeNo]
      );
      if (updFee.affectedRows === 0) {
        console.log("[NOTIFY] 接入费重复通知(非PENDING) tradeNo=" + tradeNo);
        return res.send("success");
      }
      console.log("[NOTIFY] 接入费已收 tradeNo=" + tradeNo + " userId=" + userId);
      return res.send("success");
    }
    if (linePacksOf(line)[order.Plan]) {
      // 条件更新 + affectedRows 判断 = 幂等闸: 虎皮椒会重试回调, 只有把订单从 PENDING 改成 PAID
      // 的那一次才去加额度, 所以 bonus 只会发生一次 (否则重试会把额度加多次)。
      // 2026-11-28: 包家族按订单自己的产品线取 (wecom 单认 PACK_FAMILY_BY_LINE.wecom,
      // wecom 的 pack1000_std 在 weike 家族里不存在 — 不按线取会漏识别落进订阅激活)。
      const [upd] = await pool.query(
        "UPDATE Orders SET Status = 'PAID', PaidAt = NOW(6) WHERE HupijiaoTradeNo = ? AND Status = 'PENDING'",
        [tradeNo]
      );
      if (upd.affectedRows === 0) {
        console.log(`[NOTIFY] 加油包幂等跳过 (订单非 PENDING) tradeNo=${tradeNo}`);
        return res.send("success");
      }
      // 真正把 bonus 记进云端账本 (唯一做硬闸的地方; wecom 充 wecom 账本, weike 账本零迁移)。
      await creditPackToCloud(userId, linePacksOf(line)[order.Plan].bonus, tradeNo, line);
      // 推荐佣金: 加油包不计佣 (老板 9/18 拍板"加油包不计入佣金范围"), 故不调 accrueReferralCommission。
      //   首单判定同样排除 pack700 (见 referral-common), 先买加油包再买套餐仍算首单 20%。
      return res.send("success");
    }
    const r = await activateLicense(userId, order.Plan, tradeNo, order.Id, line);
    console.log(`[NOTIFY] 激活成功 tradeNo=${tradeNo} userId=${userId} plan=${order.Plan} line=${line} licenseId=${r.licenseId}`);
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
    const productLine = productLineOf(req); // 缺省 weike
    const [rows] = await pool.query(
      "SELECT Id, HupijiaoTradeNo, Plan, Amount, Status, CreatedAt, PaidAt FROM Orders WHERE Hwid = ? AND ProductLine = ? ORDER BY Id DESC LIMIT 50",
      [`uid:${userId}`, productLine]
    );
    // 触发式对账 (R3-P0-1): 客户端订单列表/支付弹窗轮询时, 对 24h 内 PENDING>30min 的单顺手查网关补激活
    for (const o of rows) maybeTriggerReconcileTradeNo("retail", o.HupijiaoTradeNo, o.CreatedAt, o.Status);
    res.json(ok({ orders: rows }));
  } catch (e) {
    console.error("[ORDERS] ERROR", e);
    res.status(500).json(err(500, "查询失败: " + e.message));
  }
});

// 单笔零售订单 (网页续费轮询用, 2026-10-01): 零售侧此前只有列表接口, 轮询列表既粗糙又每次
//   触发全列表对账; 照渠道侧 /agent/order/:tradeNo 同形补一个。归权判据 = Hwid "uid:<userId>"
//   (零售单落库时写入的用户指针), 防跨用户枚举。回调若丢, 轮询即顺手向网关查证补激活。
app.get("/api/payment/order/:tradeNo", authMiddleware, async (req, res) => {
  try {
    const productLine = productLineOf(req); // 缺省 weike
    const [rows] = await pool.query(
      "SELECT Id, HupijiaoTradeNo, Plan, Amount, Status, CreatedAt, PaidAt, CommissionUsed FROM Orders WHERE HupijiaoTradeNo = ? AND Hwid = ? AND ProductLine = ? LIMIT 1",
      [String(req.params.tradeNo || ""), `uid:${req.user.user_id}`, productLine]
    );
    if (!rows.length) return res.status(404).json(err(404, "订单不存在"));
    maybeTriggerReconcileTradeNo("retail", rows[0].HupijiaoTradeNo, rows[0].CreatedAt, rows[0].Status);
    res.json(ok({ order: rows[0] }));
  } catch (e) {
    console.error("[ORDER-GET] ERROR", e);
    res.status(500).json(err(500, "查询失败: " + e.message));
  }
});

// ===========================================================================
// 当前用户 LicenseKey (给桌面端拿去 wechat-ai-jwt 6001 签 RSA JWT)
// ===========================================================================
app.get("/api/payment/license", authMiddleware, async (req, res) => {
  try {
    const userId = req.user.user_id;
    const productLine = productLineOf(req); // 缺省 weike (存量客户端零感知)
    const [rows] = await pool.query(
      "SELECT LicenseKey, Plan, ActivatedAt, ExpiresAt FROM Licenses WHERE UserId = ? AND ProductLine = ? AND Revoked = 0 ORDER BY ExpiresAt DESC LIMIT 1",
      [userId, productLine]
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

// ===========================================================================
// 渠道代理激活码 (老板 9/28: 只对白名单手机号开放)
//   采购页: GET  /agent                          (静态页, 数据全部走下面带 JWT 的接口)
//   价目:   GET  /api/payment/agent/info         (白名单外 is_agent=false, 不泄露渠道价)
//   下单:   POST /api/payment/agent/order        {plan, qty} → 虎皮椒扫码
//   查单:   GET  /api/payment/agent/order/:tradeNo  (轮询支付结果 + 出码展示)
//   记录:   GET  /api/payment/agent/orders       (历史 + 每单的码/核销状态)
//   发码时机 = 回调确认到账后现生成 (AgentOrders 单事务内: 锁单→插码→标PAID, 原子无中间态)
// ===========================================================================
function agentTagOf(req) {
  return AGENT.resolveAgent(req.user.phone, AGENT_ALLOWLIST);
}

// 渠道操作手册 (R3-P1-2, 9/29: 李攀在官网 404 盲找手册; ⚠绝不放 /microai/ 公开静态目录 —
// 拿货价 2.2 折一旦被搜索引擎收录 = 零售价体系击穿。走鉴权路由: JWT + 白名单双重闸)。
// PDF 落 ECS /opt/wechatbot-payment/manual/ (600, 不进 webroot 不进 git)。
const AGENT_MANUAL_PATH = process.env.AGENT_MANUAL_PATH || path.join(__dirname, "..", "manual", "agent-manual.pdf");
app.get("/api/payment/agent/manual", authMiddleware, (req, res) => {
  if (!agentTagOf(req)) return res.status(403).json(err(403, "本入口仅对渠道合作商开放"));
  fs.stat(AGENT_MANUAL_PATH, (e, st) => {
    if (e || !st.isFile()) {
      console.error(`[AGENT-MANUAL] 手册文件缺失: ${AGENT_MANUAL_PATH}`);
      return res.status(404).json(err(404, "手册暂未上传, 请联系对接人"));
    }
    res.setHeader("Content-Type", "application/pdf");
    const fname = encodeURIComponent("微客AI渠道操作手册.pdf");
    res.setHeader("Content-Disposition", `inline; filename="agent-manual.pdf"; filename*=UTF-8''${fname}`);
    fs.createReadStream(AGENT_MANUAL_PATH).pipe(res);
  });
});

app.get("/agent", (req, res) => {
  res.sendFile(path.join(__dirname, "agent.html"));
});

app.get("/api/payment/agent/info", authMiddleware, async (req, res) => {
  const tag = agentTagOf(req);
  if (!tag) return res.json(ok({ is_agent: false }));
  res.json(ok({ is_agent: true, tag, skus: AGENT.listSkus(PLANS), qty_min: AGENT.QTY_MIN, qty_max: AGENT.QTY_MAX }));
});

app.post("/api/payment/agent/order", authMiddleware, async (req, res) => {
  try {
    const tag = agentTagOf(req);
    if (!tag) return res.status(403).json(err(403, "本入口仅对渠道合作商开放"));
    const userId = req.user.user_id;
    const plan = String((req.body && req.body.plan) || "");
    const calc = AGENT.calcAmount(plan, req.body && req.body.qty);
    if (!calc) {
      return res.status(400).json(err(400, `套餐或数量不合法 (数量须为 ${AGENT.QTY_MIN}~${AGENT.QTY_MAX} 的整数)`));
    }
    const tradeNo = AGENT.newAgentTradeNo();
    await pool.query(
      "INSERT INTO AgentOrders (TradeNo, UserId, AgentTag, Plan, Qty, UnitPrice, Amount, Status, CreatedAt) VALUES (?, ?, ?, ?, ?, ?, ?, 'PENDING', NOW(6))",
      [tradeNo, userId, tag, plan, calc.qty, calc.unit, calc.amount]
    );
    let result;
    try {
      result = await hupijiaoCreateOrder({ id: plan, tier: "渠道采购", price: calc.amount }, tradeNo);
    } catch (e) {
      console.error("[AGENT-ORDER] 虎皮椒请求失败", e.message);
      await pool.query("UPDATE AgentOrders SET Status = 'FAILED' WHERE TradeNo = ?", [tradeNo]);
      return res.status(502).json(err(502, "支付网关暂不可用: " + e.message));
    }
    if (result.errcode !== 0) {
      console.error(`[AGENT-ORDER] 虎皮椒返回失败: ${result.errcode} ${result.errmsg} tradeNo=${tradeNo}`);
      await pool.query("UPDATE AgentOrders SET Status = 'FAILED' WHERE TradeNo = ?", [tradeNo]);
      return res.status(400).json(err(400, `下单失败: ${result.errmsg} (${result.errcode})`));
    }
    console.log(`[AGENT-ORDER] userId=${userId} agent=${tag} plan=${plan} qty=${calc.qty} amount=¥${calc.amount} tradeNo=${tradeNo}`);
    res.json(ok({
      trade_no: tradeNo,
      plan,
      qty: calc.qty,
      unit_price: calc.unit,
      amount: calc.amount,
      url_qrcode: await inlineQrDataUrl(result.url_qrcode),
      url: result.url,
      oderid: result.oderid,
    }));
  } catch (e) {
    console.error("[AGENT-ORDER] ERROR", e);
    res.status(500).json(err(500, "创建采购单失败: " + e.message));
  }
});

// 单笔采购单 + 名下激活码 (码只在 PAID 后存在; 顺带带出核销状态供渠道对账)
async function agentOrderCodes(tradeNo) {
  const [cs] = await pool.query(
    "SELECT Code, Status, UsedByUserId, UsedAt FROM ActivationCodes WHERE SourceOrderNo = ? ORDER BY Id",
    [tradeNo]
  );
  return cs.map((c) => ({ code: AGENT.fmtCode(c.Code), status: c.Status, used: !!c.UsedByUserId, used_at: c.UsedAt }));
}

app.get("/api/payment/agent/order/:tradeNo", authMiddleware, async (req, res) => {
  try {
    if (!agentTagOf(req)) return res.status(403).json(err(403, "本入口仅对渠道合作商开放"));
    const [rows] = await pool.query(
      "SELECT TradeNo, Plan, Qty, UnitPrice, Amount, Status, CreatedAt, PaidAt FROM AgentOrders WHERE TradeNo = ? AND UserId = ? LIMIT 1",
      [String(req.params.tradeNo || ""), req.user.user_id]
    );
    if (!rows.length) return res.status(404).json(err(404, "采购单不存在"));
    // 触发式对账 (R3-P0-1): 回调若丢, 渠道商打开采购页即顺手向网关查证补发 (5min 节流, 不 await)
    maybeTriggerReconcileTradeNo("agent", rows[0].TradeNo, rows[0].CreatedAt, rows[0].Status);
    res.json(ok({ order: { ...rows[0], codes: rows[0].Status === "PAID" ? await agentOrderCodes(rows[0].TradeNo) : [] } }));
  } catch (e) {
    console.error("[AGENT-ORDER-GET] ERROR", e);
    res.status(500).json(err(500, "查询失败: " + e.message));
  }
});

app.get("/api/payment/agent/orders", authMiddleware, async (req, res) => {
  try {
    if (!agentTagOf(req)) return res.status(403).json(err(403, "本入口仅对渠道合作商开放"));
    const [rows] = await pool.query(
      "SELECT TradeNo, Plan, Qty, UnitPrice, Amount, Status, CreatedAt, PaidAt FROM AgentOrders WHERE UserId = ? ORDER BY Id DESC LIMIT 100",
      [req.user.user_id]
    );
    const out = [];
    for (const o of rows) {
      out.push({ ...o, codes: o.Status === "PAID" ? await agentOrderCodes(o.TradeNo) : [] });
    }
    res.json(ok({ orders: out }));
  } catch (e) {
    console.error("[AGENT-ORDERS] ERROR", e);
    res.status(500).json(err(500, "查询失败: " + e.message));
  }
});

// 回调 AGENT- 分支: 与零售同一套验签/金额核对/网关二次核验, 差别只在"激活"换成"发码"。
// 幂等闸 = AgentOrders PENDING→PAID 条件更新与发码同一事务 (FOR UPDATE 锁单行),
//   虎皮椒重试只会看到 PAID → 跳过; 崩溃则整体回滚重试, 不存在"收了钱没码/码多发"的中间态。
async function agentOrderFulfill(tradeNo, data) {
  try {
    const [ordRows] = await pool.query(
      "SELECT Id, Amount, Status, Plan, Qty, AgentTag FROM AgentOrders WHERE TradeNo = ? LIMIT 1",
      [tradeNo]
    );
    if (!ordRows.length) {
      console.warn(`[NOTIFY-AGENT] 采购单不存在 tradeNo=${tradeNo}`);
      return "fail";
    }
    // 金额核对 (回调带金额才核, 与零售同口径)
    const paidRaw = data.total_fee !== undefined ? data.total_fee : data.money;
    if (paidRaw !== undefined && paidRaw !== null && paidRaw !== "") {
      const paid = parseFloat(paidRaw);
      const expect = parseFloat(ordRows[0].Amount);
      if (Number.isFinite(paid) && Number.isFinite(expect) && Math.abs(paid - expect) > 0.01) {
        console.error(`[NOTIFY-AGENT] 金额不一致 tradeNo=${tradeNo} 回调=${paid} 采购单=${expect} → 拒, 待人工核对`);
        return "fail";
      }
    }
    // 网关二次核验 (同零售: 宁可放过不可误杀真付款)
    const verdict = await gatewayConfirmsPaid(tradeNo);
    if (verdict.verdict === "unpaid") {
      console.error(`[NOTIFY-AGENT] 网关核验=未支付, 拒单 tradeNo=${tradeNo} status=${verdict.status} (伪造/未付款回调已拦下)`);
      return "fail";
    }
    if (verdict.verdict === "unknown") {
      console.error(`[NOTIFY-AGENT] 网关核验无法判定, 按验签结果放行 tradeNo=${tradeNo} raw=${JSON.stringify(verdict.raw).slice(0, 200)} (若异常请查这行)`);
    } else {
      const gwAmt = parseFloat(verdict.data && verdict.data.total_amount);
      const expect = parseFloat(ordRows[0].Amount);
      if (Number.isFinite(gwAmt) && Number.isFinite(expect) && Math.abs(gwAmt - expect) > 0.01) {
        console.error(`[NOTIFY-AGENT] 网关金额与采购单不一致 tradeNo=${tradeNo} 网关=${gwAmt} 采购单=${expect} → 拒单`);
        return "fail";
      }
      console.log(`[NOTIFY-AGENT] 网关核验通过 tradeNo=${tradeNo} status=${verdict.status} amount=${verdict.data && verdict.data.total_amount}`);
    }
    // 事务: 锁单 → 幂等 → 发码 → 标 PAID (原子)
    const conn = await pool.getConnection();
    try {
      await conn.beginTransaction();
      const [locked] = await conn.query(
        "SELECT Id, Plan, Qty, Status, AgentTag FROM AgentOrders WHERE TradeNo = ? LIMIT 1 FOR UPDATE",
        [tradeNo]
      );
      if (!locked.length) {
        await conn.rollback();
        return "fail";
      }
      const o = locked[0];
      if (o.Status !== "PENDING") {
        await conn.commit();
        console.log(`[NOTIFY-AGENT] 幂等跳过 (采购单非 PENDING) tradeNo=${tradeNo}`);
        return "success";
      }
      const codes = AGENT.mintCodes(o.Qty);
      // 2026-11-28: 渠道采购只对个人微信线 (weike) 生效 — 发码显式落 ProductLine='weike',
      // 兑换时 redeem 会强校验码与请求产品线同线, 防 wecom 客户端误兑渠道码。
      await conn.query(
        "INSERT INTO ActivationCodes (Code, Plan, ProductLine, Status, BatchNote, SourceOrderNo, CreatedAt) VALUES ?",
        [codes.map((c) => [c, o.Plan, "weike", "UNUSED", `agent:${o.AgentTag}`, tradeNo, new Date()])]
      );
      const [upd] = await conn.query(
        "UPDATE AgentOrders SET Status = 'PAID', PaidAt = NOW(6) WHERE Id = ? AND Status = 'PENDING'",
        [o.Id]
      );
      if (upd.affectedRows === 0) throw new Error("采购单状态竞态 (FOR UPDATE 后仍非 PENDING)");
      await conn.commit();
      console.log(`[NOTIFY-AGENT] 采购单已支付并发码 tradeNo=${tradeNo} plan=${o.Plan} qty=${o.Qty} agent=${o.AgentTag} 码数=${codes.length}`);
      return "success";
    } catch (e) {
      await conn.rollback().catch(() => {});
      throw e;
    } finally {
      conn.release();
    }
  } catch (e) {
    console.error("[NOTIFY-AGENT] ERROR", e);
    return "fail";
  }
}

// ===========================================================================
// 激活码兑换 (需要 JWT): POST /api/payment/redeem { code }
//   渠道卡/补偿卡: 老板用 referral-admin.js gen-codes 生成 → 用户在软件「账号」页兑换。
//   走与购买完全相同的激活链 (activateLicense: 续费顺延/升级补差/降级拒绝 同一套规则),
//   落一张 0 元订单 (订单列表可见, 审计可查); 0 元单不计推荐佣金 (见 referral-common 闸)。
//   时序: 事务A 锁码+验码+占码(affectedRows 并发闸)+落订单 → activateLicense(自带事务)
//         → 激活异常/被拒则退码+订单标 FAILED (激活码未消耗, 用户可重试)。
// ===========================================================================
// 兑换防爆破 (16 位码空间 31^16 很大, 但仍限频: 每用户 10 分钟 10 次尝试, 成功失败都计)
const REDEEM_WINDOW_MS = 10 * 60 * 1000;
const REDEEM_MAX_TRIES = 10;
const redeemHits = new Map();
function redeemRateLimited(userId) {
  const now = Date.now();
  const arr = (redeemHits.get(userId) || []).filter((ts) => now - ts < REDEEM_WINDOW_MS);
  if (arr.length >= REDEEM_MAX_TRIES) {
    redeemHits.set(userId, arr);
    return true;
  }
  arr.push(now);
  redeemHits.set(userId, arr);
  if (redeemHits.size > 5000) {
    for (const [k, v] of redeemHits) {
      if (v.length === 0 || now - v[v.length - 1] >= REDEEM_WINDOW_MS) redeemHits.delete(k);
    }
  }
  return false;
}

app.post("/api/payment/redeem", authMiddleware, async (req, res) => {
  const reject400 = (m) => { const e = new Error(m); e.userMessage = m; e.httpStatus = 400; return e; };
  try {
    const userId = req.user.user_id;
    const productLine = productLineOf(req); // 缺省 weike (2026-11-28 双线隔离: 码与请求必须同线)
    if (redeemRateLimited(userId)) {
      return res.status(429).json(err(429, "操作太频繁, 请 10 分钟后再试"));
    }
    const code = String((req.body && req.body.code) || "").trim().toUpperCase().replace(/[\s-]/g, "");
    if (!code || code.length < 8 || code.length > 32 || !/^[A-Z0-9]+$/.test(code)) {
      return res.status(400).json(err(400, "请输入正确的激活码"));
    }
    const releaseCode = async () => {
      await pool.query(
        "UPDATE ActivationCodes SET Status='UNUSED', UsedByUserId=NULL, UsedAt=NULL WHERE Code=? AND UsedByUserId=?",
        [code, userId]);
      // R2-P1-C1 (二轮审计 9/29): 只标 FAILED 会留下 LocalTradeNo='REDEEM-<code>' 的行,
      //   撞 IX_Orders_LocalTradeNo 唯一键 → 该码此后任何一次兑换 INSERT 必 ER_DUP_ENTRY 500
      //   = 付费码永久变砖 (最典型触发: 降级被拒, 报错文案还引导客户"到期后再兑换")。
      //   改为: 行保留审计 + LocalTradeNo 加作废后缀腾出唯一键。后缀用主键 Id (绝对唯一) —
      //   影子 E2E 实锤 RIGHT(UUID(),12) 两次退码会撞同值, Id 永不可能。
      await pool.query(
        // REFUND_PENDING 兜底收录 (R2b 复盘): 万一该状态沾上 REDEEM 单也要能清
        "UPDATE Orders SET Status='FAILED', LocalTradeNo=CONCAT(LocalTradeNo,'-VOID-',Id) WHERE HupijiaoTradeNo=? AND Status IN ('PENDING','PAID','REFUND_PENDING')",
        [`REDEEM-${code}`]);
    };

    // 事务A: 锁码 + 验码 + 占码 + 落 0 元订单
    const conn = await pool.getConnection();
    let orderPlan = "";
    let orderId = 0;
    try {
      await conn.beginTransaction();
      const [locked] = await conn.query(
        "SELECT Id, Plan, ProductLine, Status FROM ActivationCodes WHERE Code = ? LIMIT 1 FOR UPDATE", [code]);
      if (locked.length === 0) throw reject400("激活码不存在, 请检查后重试");
      if (locked[0].Status === "USED") throw reject400("这个激活码已被使用");
      if (locked[0].Status !== "UNUSED") throw reject400("这个激活码已作废, 请联系客服");
      // 2026-11-28 双线隔离: 微客(个人微信)码与企微码绝不互兑 — 存量码 DEFAULT 'weike'
      //   2026-12-06 千牛版: 激活码按 ProductLine 隔离第三线
      if ((locked[0].ProductLine || "weike") !== productLine) {
        throw reject400(productLine === "wecom"
          ? "这是微客AI助手(个人微信)的激活码, 请在微客AI助手中兑换"
          : productLine === "qianniu"
          ? "这是智能办公助手的激活码, 请在微客AI助手·千牛版中兑换"
          : "这是智能办公助手的激活码, 请在智能办公助手中兑换");
      }
      orderPlan = locked[0].Plan;
      const [take] = await conn.query(
        "UPDATE ActivationCodes SET Status='USED', UsedByUserId=?, UsedAt=NOW(6) WHERE Id=? AND Status='UNUSED'",
        [userId, locked[0].Id]);
      if (take.affectedRows === 0) throw reject400("这个激活码已被使用");
      const [ins] = await conn.query(
        `INSERT INTO Orders (HupijiaoTradeNo, LocalTradeNo, Plan, ProductLine, Amount, Status, CreatedAt, Hwid)
         VALUES (?, ?, ?, ?, 0.00, 'PENDING', NOW(6), ?)`,
        [`REDEEM-${code}`, `REDEEM-${code}`, orderPlan, productLine, `uid:${userId}`]);
      orderId = ins.insertId;
      await conn.commit();
    } catch (e0) {
      await conn.rollback().catch(() => {});
      conn.release();
      if (e0.userMessage) return res.status(400).json(err(400, e0.userMessage));
      throw e0;
    }
    conn.release();

    // 激活 (activateLicense 自带事务, 与付款同一条链; 按请求产品线落证)
    let activated;
    try {
      activated = await activateLicense(userId, orderPlan, `REDEEM-${code}`, orderId, productLine);
    } catch (eAct) {
      console.error(`[REDEEM] 激活异常退码 code=${code} userId=${userId}: ${eAct.message}`);
      await releaseCode();
      return res.status(500).json(err(500, "兑换失败, 请稍后重试; 若持续失败请联系客服 (激活码未消耗)"));
    }
    if (activated && activated.rejected) {
      console.log(`[REDEEM] 降级被拒退码 code=${code} userId=${userId} plan=${orderPlan}`);
      await releaseCode();
      return res.status(400).json(err(400, "这张激活码对应的套餐低于你当前套餐, 暂时用不了; 可以到期后再兑换或转给需要的人 (激活码未消耗)"));
    }

    const [lic] = await pool.query(
      "SELECT Plan, ExpiresAt FROM Licenses WHERE UserId = ? AND ProductLine = ? AND Revoked = 0 ORDER BY ExpiresAt DESC LIMIT 1", [userId, productLine]);
    console.log(`[REDEEM] 兑换成功 code=${code} userId=${userId} plan=${orderPlan} line=${productLine} → ${lic[0] ? lic[0].ExpiresAt : "?"}`);
    res.json(ok({ plan: orderPlan, expires_at: lic[0] ? lic[0].ExpiresAt : null }, "兑换成功"));
  } catch (e) {
    if (e.userMessage) return res.status(e.httpStatus || 400).json(err(e.httpStatus || 400, e.userMessage));
    console.error("[REDEEM] ERROR", e);
    res.status(500).json(err(500, "服务异常: " + e.message));
  }
});

// 全局错误处理
// v5.8.10: 参数名不能叫 err —— 它会遮蔽模块级响应助手 err(), 于是 err(500, ...) 变成
//   "把 Error 对象当函数调" → TypeError 覆盖真实错误 (Express 退回默认处理器)。
app.use((e, req, res, next) => {
  console.error("[UNHANDLED]", e);
  res.status(500).json({ code: 500, message: "服务异常" });
});

app.listen(PORT, "127.0.0.1", () => {
  console.log(`[WECHATBOT-PAYMENT] listening on ${PORT} (v1.0.0)`);
});