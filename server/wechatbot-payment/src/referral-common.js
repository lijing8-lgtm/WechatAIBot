// referral-common.js - 推荐返佣共享逻辑 (老板 9/18 拍板)
// 被 payment server.js (佣金入账 + 下单抵扣) 和 referral-admin.js (提现审批/月报/冲销/补账) 共用。
// 余额口径 (auth 服务 referralBalances 同一契约, 改口径必须三处同步):
//   可用 = Σ佣金(未冲销且已解冻) − Σ订单抵扣(PAID 或 24h内PENDING) − Σ提现(PENDING+PAID)
require("dotenv").config();

const REFERRAL_RATE_FIRST = parseFloat(process.env.REFERRAL_RATE_FIRST || "0.20"); // 首单 20%
const REFERRAL_RATE_RENEW = parseFloat(process.env.REFERRAL_RATE_RENEW || "0.10"); // 续费/复购 10%
const COMMISSION_FREEZE_DAYS = parseInt(process.env.COMMISSION_FREEZE_DAYS || "7", 10);
const round2 = (n) => Math.round(n * 100) / 100;

// 佣金入账: 订单 PAID + 买家有推荐人 → Commissions 插一行 (OrderId 唯一 = 幂等)。
// 首单/续费判定 = 买家此前的**套餐** PAID 订单数 (0 = 首单 20%, 否则 10%);
//   加油包不计佣也不参与首单判定 (老板 9/18 拍板"加油包不计入佣金范围"), 先买加油包再买套餐仍算首单。
//   v5.9.27 (9/23 审计): 首单判定排除 0 元单 (激活码兑换 REDEEM-*) —— 卡密不是真实付款,
//   老用户只兑换过卡密再真金付款, 推荐人仍应拿首单 20%, 不能被 0 元单压成 10%。
// 失败只打日志不上抛 —— 佣金是派生权益, 宁可漏了用 backfill 补, 不能影响付款激活主链。
async function accrueReferralCommission(conn, userId, orderId) {
  try {
    const [uRows] = await conn.query("SELECT ReferrerId FROM Users WHERE Id = ? LIMIT 1", [userId]);
    const referrerId = uRows[0] && uRows[0].ReferrerId;
    if (!referrerId) return null;
    const [prior] = await conn.query(
      "SELECT COUNT(*) AS n FROM Orders WHERE Hwid = ? AND Status = 'PAID' AND Id < ? AND Plan != 'pack700' AND Amount > 0",
      [`uid:${userId}`, orderId]
    );
    const rate = prior[0].n === 0 ? REFERRAL_RATE_FIRST : REFERRAL_RATE_RENEW;
    const [oRows] = await conn.query("SELECT Amount FROM Orders WHERE Id = ? LIMIT 1", [orderId]);
    // 0 元单 (激活码兑换 REDEEM-*) 不计佣: 卡密是渠道/补偿发放, 不是真实付款, 不给推荐人返 ¥0 脏账
    if (!(parseFloat(oRows[0].Amount) > 0)) return null;
    const amount = round2(parseFloat(oRows[0].Amount) * rate);
    await conn.query(
      `INSERT INTO Commissions (UserId, FromUserId, OrderId, Rate, Amount, Status, UnlockAt, CreatedAt)
       VALUES (?, ?, ?, ?, ?, 'FROZEN', DATE_ADD(NOW(6), INTERVAL ? DAY), NOW(6))`,
      [referrerId, userId, orderId, rate, amount, COMMISSION_FREEZE_DAYS]
    );
    console.log(`[REFERRAL] 佣金入账 buyer=${userId} → referrer=${referrerId} order#${orderId} rate=${rate} ¥${amount} (冻结${COMMISSION_FREEZE_DAYS}天)`);
    return amount;
  } catch (e) {
    if (e && (e.code === "ER_DUP_ENTRY" || String(e.message).includes("Duplicate entry"))) return null; // 幂等
    console.error(`[REFERRAL] 佣金入账失败 order#${orderId} buyer=${userId}: ${e.message} → 用 referral-admin.js backfill 补账`);
    return null;
  }
}

// 可用佣金余额 (下单抵扣用; conn 须在事务内, 由调用方先 FOR UPDATE 锁 Commissions 行)
async function referralAvailableBalance(conn, userId) {
  const [[pos]] = await conn.query(
    `SELECT COALESCE(SUM(Amount),0) AS amt FROM Commissions
     WHERE UserId = ? AND Status IN ('FROZEN','AVAILABLE') AND (Status = 'AVAILABLE' OR UnlockAt <= NOW(6))`, [userId]);
  const [[off]] = await conn.query(
    `SELECT COALESCE(SUM(CommissionUsed),0) AS amt FROM Orders
     WHERE Hwid = ? AND CommissionUsed IS NOT NULL
       AND (Status = 'PAID' OR (Status = 'PENDING' AND CreatedAt > DATE_SUB(NOW(6), INTERVAL 24 HOUR)))`, [`uid:${userId}`]);
  const [[pay]] = await conn.query(
    "SELECT COALESCE(SUM(Amount),0) AS amt FROM PayoutRequests WHERE UserId = ? AND Status IN ('PENDING','PAID')", [userId]);
  return round2(pos.amt - off.amt - pay.amt);
}

module.exports = { REFERRAL_RATE_FIRST, REFERRAL_RATE_RENEW, COMMISSION_FREEZE_DAYS, accrueReferralCommission, referralAvailableBalance, round2 };
