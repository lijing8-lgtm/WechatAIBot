// quote.js — M3 升级/续费报价 + 激活有效期决定 (纯函数, 无 DB / 无 HTTP)
// 单独成文件: server.js require 即连 MySQL + 监听端口测不了; 有效期公式是老板血坑核心, 必须可单测。
// 口径唯一事实源在 upgrade.js computeSubscriptionAction; 本文件只加:
//   1) computeUpgradeQuote — 归一化 current + 挂 baseExpiresMs/rejected
//   2) activationExpiryMs  — 由报价算新 License 到期毫秒 (renew/buyup 顺延, new/upgrade 立即)
const UPGRADE = require("./upgrade");

// current: { plan, pricePaid, expiresAtMs } | null ; targetPlan: PLANS[id]
function computeUpgradeQuote(current, targetPlan, PLANS = {}) {
  const normalized = current
    ? {
        plan: current.plan,
        expiresAtMs: current.expiresAtMs,
        paidPrice: current.pricePaid,
        paidDays: PLANS[current.plan] ? PLANS[current.plan].days : undefined,
      }
    : null;
  const q = UPGRADE.computeSubscriptionAction(normalized, targetPlan);
  q.rejected = q.action === "reject";
  q.baseExpiresMs = (q.action === "renew" || q.action === "buyup") && current ? current.expiresAtMs : null;
  return q;
}

// 新 License 到期毫秒:
//   new/upgrade (immediate=true): NOW + target.days
//   renew/buyup (immediate=false): max(NOW, baseExpiresMs) + extendDays
function activationExpiryMs(quote, targetPlan, nowMs = Date.now()) {
  if (quote.rejected) throw new Error("cannot activate a rejected quote");
  if (quote.immediate) return nowMs + targetPlan.days * 86400000;
  return Math.max(nowMs, quote.baseExpiresMs || nowMs) + (quote.extendDays || targetPlan.days) * 86400000;
}

module.exports = { computeUpgradeQuote, activationExpiryMs };
