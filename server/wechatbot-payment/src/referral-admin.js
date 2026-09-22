#!/usr/bin/env node
// referral-admin.js - 推荐佣金后台工具 (老板手动结算用, 不开 HTTP 面, 只在 ECS 本机跑)
// 用法 (cwd 任意, 读 /opt/wechatbot-payment/.env):
//   node /opt/wechatbot-payment/src/referral-admin.js payouts                    # 待处理提现申请
//   node /opt/wechatbot-payment/src/referral-admin.js payout-paid <id> [备注]     # 微信转账后标记已付
//   node /opt/wechatbot-payment/src/referral-admin.js payout-reject <id> [备注]   # 驳回 (余额自动释放)
//   node /opt/wechatbot-payment/src/referral-admin.js month 2026-09              # 某月佣金明细 CSV (stdout)
//   node /opt/wechatbot-payment/src/referral-admin.js backfill                   # 补账: PAID 订单漏入佣金
//   node /opt/wechatbot-payment/src/referral-admin.js reverse <orderId> [备注]    # 退款冲销该订单佣金
//   node /opt/wechatbot-payment/src/referral-admin.js show <userId>              # 某用户佣金/推荐概况
// 激活码 (上市批):
//   node /opt/wechatbot-payment/src/referral-admin.js gen-codes <plan> <数量> [批次备注]  # 生成卡密, stdout 直接分发
//   node /opt/wechatbot-payment/src/referral-admin.js codes [UNUSED|USED|DISABLED]        # 最近 200 张
//   node /opt/wechatbot-payment/src/referral-admin.js code-void <卡密>                     # 作废未用卡密
require("dotenv").config();
const crypto = require("crypto");
const mysql = require("mysql2/promise");
const { accrueReferralCommission, referralAvailableBalance } = require("./referral-common");

const pool = mysql.createPool({
  host: process.env.MYSQL_HOST || "127.0.0.1",
  port: parseInt(process.env.MYSQL_PORT || "3306"),
  user: process.env.MYSQL_USER || "weikeai_license_user",
  password: process.env.MYSQL_PASSWORD,
  database: process.env.MYSQL_DATABASE || "weikeai_license",
  waitForConnections: true,
  connectionLimit: 2,
  charset: "utf8mb4",
});

const mask = (p) => {
  const s = String(p || "");
  return s.length >= 7 ? s.slice(0, 3) + "****" + s.slice(-4) : s;
};
const csvCell = (v) => {
  const s = v == null ? "" : String(v);
  return /[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
};

async function cmdPayouts() {
  const [rows] = await pool.query(
    `SELECT p.Id, p.Amount, p.Status, p.RequestedAt, p.Note, u.PhoneOrEmail, u.WechatName
     FROM PayoutRequests p JOIN Users u ON u.Id = p.UserId
     WHERE p.Status = 'PENDING' ORDER BY p.Id`);
  if (rows.length === 0) { console.log("(无待处理提现申请)"); return; }
  console.log("待处理提现申请:");
  for (const r of rows) {
    console.log(`  #${r.Id}  ¥${r.Amount}  ${mask(r.PhoneOrEmail)} (${r.WechatName || "无名"})  申请于 ${r.RequestedAt.toISOString ? r.RequestedAt.toISOString() : r.RequestedAt}`);
    console.log(`       转账后执行: node src/referral-admin.js payout-paid ${r.Id} "微信转账凭证号"`);
  }
}

async function cmdPayoutSet(id, status, note) {
  if (!id) { console.error("用法: payout-paid <id> [备注]"); process.exit(1); }
  const [r] = await pool.query(
    "UPDATE PayoutRequests SET Status = ?, ProcessedAt = NOW(6), Note = ? WHERE Id = ? AND Status = 'PENDING'",
    [status, note || null, id]);
  if (r.affectedRows === 0) { console.error(`#${id} 不存在或已处理过 (只允许 PENDING → ${status})`); process.exit(1); }
  console.log(`#${id} 已标记 ${status}${note ? " (" + note + ")" : ""}`);
}

async function cmdMonth(ym) {
  if (!/^\d{4}-\d{2}$/.test(ym || "")) { console.error("用法: month 2026-09"); process.exit(1); }
  const start = `${ym}-01 00:00:00`;
  const [rows] = await pool.query(
    `SELECT c.Id, c.CreatedAt, c.Amount, c.Rate, c.Status, c.UnlockAt,
            ru.Id AS ReferrerId, ru.PhoneOrEmail AS ReferrerPhone, ru.WechatName AS ReferrerName,
            bu.Id AS BuyerId, bu.PhoneOrEmail AS BuyerPhone,
            o.HupijiaoTradeNo, o.Plan, o.Amount AS OrderAmount
     FROM Commissions c
     JOIN Users ru ON ru.Id = c.UserId
     JOIN Users bu ON bu.Id = c.FromUserId
     JOIN Orders o ON o.Id = c.OrderId
     WHERE c.CreatedAt >= ? AND c.CreatedAt < DATE_ADD(?, INTERVAL 1 MONTH)
     ORDER BY ru.Id, c.Id`, [start, start]);
  console.log(`ref_id,ref_phone,ref_name,buyer_id,buyer_phone,trade_no,plan,order_amount,rate,commission,status,unlock_at,created_at`);
  let total = 0;
  for (const r of rows) {
    total += r.Status === "REVERSED" ? 0 : parseFloat(r.Amount);
    console.log([r.ReferrerId, mask(r.ReferrerPhone), r.ReferrerName || "", r.BuyerId, mask(r.BuyerPhone),
      r.HupijiaoTradeNo, r.Plan, r.OrderAmount, r.Rate, r.Amount, r.Status, r.UnlockAt, r.CreatedAt].map(csvCell).join(","));
  }
  console.error(`\n共 ${rows.length} 行, 净佣金 ¥${total.toFixed(2)} (明细在 stdout, 汇总在 stderr, 可重定向存盘)`);
}

async function cmdBackfill() {
  const [rows] = await pool.query(
    `SELECT o.Id, o.Hwid FROM Orders o
     JOIN Users u ON u.Id = CAST(SUBSTRING(o.Hwid, 5) AS UNSIGNED)
     WHERE o.Status = 'PAID' AND o.Hwid LIKE 'uid:%' AND u.ReferrerId IS NOT NULL
       AND o.Plan != 'pack700' AND o.Amount > 0
       AND NOT EXISTS (SELECT 1 FROM Commissions c WHERE c.OrderId = o.Id)
     ORDER BY o.Id`);
  if (rows.length === 0) { console.log("(无漏账订单, 账本完整)"); return; }
  console.log(`发现 ${rows.length} 笔漏账订单, 开始补...`);
  for (const r of rows) {
    const uid = parseInt(String(r.Hwid).replace(/^uid:/, ""), 10);
    await accrueReferralCommission(pool, uid, r.Id);
  }
  console.log("补账完成。");
}

async function cmdReverse(orderId, note) {
  if (!orderId) { console.error("用法: reverse <orderId> [备注]"); process.exit(1); }
  const [rows] = await pool.query("SELECT Id, UserId, Amount, Status FROM Commissions WHERE OrderId = ?", [orderId]);
  if (rows.length === 0) { console.log(`订单 #${orderId} 没有佣金行, 无需冲销`); return; }
  if (rows[0].Status === "REVERSED") { console.log(`订单 #${orderId} 佣金已是 REVERSED`); return; }
  await pool.query("UPDATE Commissions SET Status = 'REVERSED' WHERE Id = ?", [rows[0].Id]);
  console.log(`佣金 #${rows[0].Id} (¥${rows[0].Amount}, 用户${rows[0].UserId}) 已冲销${note ? ": " + note : ""}。注意: 若该佣金已被提现走, 需线下向推荐人追回或从其后续佣金扣。`);
}

async function cmdShow(userId) {
  const [[u]] = await pool.query("SELECT Id, PhoneOrEmail, ReferralCode, ReferrerId, ReferralCount FROM Users WHERE Id = ?", [userId]);
  if (!u) { console.error("用户不存在"); process.exit(1); }
  const balances = await referralAvailableBalance(pool, userId);
  const [[agg]] = await pool.query(
    `SELECT COALESCE(SUM(CASE WHEN Status != 'REVERSED' THEN Amount ELSE 0 END),0) AS earned
     FROM Commissions WHERE UserId = ?`, [userId]);
  console.log(`用户 #${u.Id} ${mask(u.PhoneOrEmail)} 推荐码=${u.ReferralCode || "(未生成)"} 推荐人=${u.ReferrerId || "无"} 直推=${u.ReferralCount}人`);
  console.log(`累计佣金 ¥${parseFloat(agg.earned).toFixed(2)}, 当前可用 ¥${balances.toFixed(2)}`);
  const [rows] = await pool.query(
    `SELECT c.Id, c.Amount, c.Rate, c.Status, c.CreatedAt, bu.PhoneOrEmail AS Buyer
     FROM Commissions c JOIN Users bu ON bu.Id = c.FromUserId
     WHERE c.UserId = ? ORDER BY c.Id DESC LIMIT 10`, [userId]);
  for (const r of rows) console.log(`  #${r.Id} ¥${r.Amount} rate=${r.Rate} ${r.Status} ${mask(r.Buyer)} ${r.CreatedAt.toISOString()}`);
}

// ==================== 激活码 (上市批) ====================
const PLAN_IDS = new Set([
  "std_monthly", "std_quarterly", "std_yearly",
  "pro_monthly", "pro_quarterly", "pro_yearly",
  "unl_monthly", "unl_quarterly", "unl_yearly",
]); // 与 payment server.js 的 PLANS 同步 (pack700 加油包只走支付, 不发卡)
const CODE_ALPHABET = "23456789ABCDEFGHJKLMNPQRSTUVWXYZ"; // 去 0/O/1/I 防误抄误读
const mintCode = () => {
  const cs = crypto.randomBytes(16);
  let s = "";
  for (let i = 0; i < 16; i++) s += CODE_ALPHABET[cs[i] % CODE_ALPHABET.length];
  return s; // 入库不带分隔符
};
const fmtCode = (c) => String(c).replace(/^(.{4})(.{4})(.{4})(.{4})$/, "$1-$2-$3-$4");

async function cmdGenCodes(plan, count, note) {
  if (!PLAN_IDS.has(plan)) { console.error(`套餐必须是: ${[...PLAN_IDS].join(" / ")}`); process.exit(1); }
  const n = parseInt(count, 10);
  if (!Number.isInteger(n) || n < 1 || n > 500) { console.error("数量必须是 1~500"); process.exit(1); }
  const made = [];
  for (let i = 0; i < n; i++) {
    for (let tries = 0; ; tries++) {
      const code = mintCode();
      try {
        await pool.query(
          "INSERT INTO ActivationCodes (Code, Plan, Status, BatchNote, CreatedAt) VALUES (?, ?, 'UNUSED', ?, NOW(6))",
          [code, plan, note || null]);
        made.push(code);
        break;
      } catch (e) {
        if (e && e.code === "ER_DUP_ENTRY" && tries < 5) continue; // 撞码重生成 (16位随机, 概率≈0)
        throw e;
      }
    }
  }
  console.log(`已生成 ${n} 张「${plan}」激活码${note ? " (" + note + ")" : ""}, 直接复制分发:`);
  for (const c of made) console.log("  " + fmtCode(c));
}

async function cmdCodes(status) {
  const st = ["UNUSED", "USED", "DISABLED"].includes(status) ? status : null;
  const [rows] = await pool.query(
    `SELECT Id, Code, Plan, Status, UsedByUserId, UsedAt, BatchNote, CreatedAt FROM ActivationCodes
     ${st ? "WHERE Status = ?" : ""} ORDER BY Id DESC LIMIT 200`, st ? [st] : []);
  if (rows.length === 0) { console.log("(无卡密记录)"); return; }
  for (const r of rows) {
    const used = r.UsedByUserId ? ` 用户#${r.UsedByUserId} @${r.UsedAt ? new Date(r.UsedAt).toISOString() : "?"}` : "";
    console.log(`#${r.Id} ${fmtCode(r.Code)} ${r.Plan} ${r.Status}${used}${r.BatchNote ? " [" + r.BatchNote + "]" : ""}`);
  }
}

async function cmdCodeVoid(code) {
  const clean = String(code || "").trim().toUpperCase().replace(/[\s-]/g, "");
  const [r] = await pool.query("UPDATE ActivationCodes SET Status = 'DISABLED' WHERE Code = ? AND Status = 'UNUSED'", [clean]);
  if (r.affectedRows === 0) { console.error("卡不存在或已使用/已作废 (只能作废未使用的卡)"); process.exit(1); }
  console.log(`卡 ${fmtCode(clean)} 已作废`);
}

(async () => {
  const [cmd, a1, a2] = process.argv.slice(2);
  try {
    if (cmd === "payouts") await cmdPayouts();
    else if (cmd === "payout-paid") await cmdPayoutSet(a1, "PAID", a2);
    else if (cmd === "payout-reject") await cmdPayoutSet(a1, "REJECTED", a2);
    else if (cmd === "month") await cmdMonth(a1);
    else if (cmd === "backfill") await cmdBackfill();
    else if (cmd === "reverse") await cmdReverse(a1, a2);
    else if (cmd === "show") await cmdShow(a1);
    else if (cmd === "gen-codes") await cmdGenCodes(a1, a2, process.argv.slice(5).join(" "));
    else if (cmd === "codes") await cmdCodes(a1);
    else if (cmd === "code-void") await cmdCodeVoid(a1);
    else console.log("命令: payouts | payout-paid <id> [备注] | payout-reject <id> [备注] | month 2026-09 | backfill | reverse <orderId> [备注] | show <userId> | gen-codes <plan> <数量> [备注] | codes [状态] | code-void <卡密>");
  } catch (e) {
    console.error("ERROR:", e.message);
    process.exit(1);
  } finally {
    await pool.end();
  }
})();
