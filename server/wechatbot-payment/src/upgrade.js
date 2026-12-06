// upgrade.js — M3 升级换购纯逻辑 (老板 9/9 拍板"完善所有升级逻辑", 9/9 定版)
// 单独成文件为了可单测 (server.js require 即连 MySQL + 监听端口, 测不了)。
//
// 档位序: trial(0) < std(1) < pro(2) < unl(3)   周期序: monthly(30d) < quarterly(90d) < yearly(365d)
// 五条规则 (computeSubscriptionAction):
//   1) 无订阅/已过期        → new      原价买断, 有效期 = 下单日起整周期
//   2) 同档同周期           → renew    原价, 有效期从**当前到期日**顺延整周期 (一天不亏)
//   3) 同档升周期 (月→年)   → buyup    补差 = 目标价 − 本周期已付本金 (口径: 月卡跳年卡累计实付 = 年卡原价),
//                                     顺延目标周期天数
//   4) 跨档升级 (std→pro)   → upgrade  剩余价值抵扣 = 日价(已付本金/购买天数) × 剩余天数(向下取整),
//                                     实付 = max(¥1, 目标价 − 抵扣), **立即生效**整周期 (旧订阅停止计时)
//   5) 跨档降级 / 同档缩周期 → reject   零抵扣零作废 (根治"年费买月卡把年卡撤销"的血坑)
// ¥1 底价: 虎皮椒收不了 0 元单; 抵扣超出目标价部分不返现 (旧订阅剩余价值 > 目标总价, 本来就不该买短的)。
// 加油包 pack700 不走此逻辑 (只加条数不动 License, server.js notify 特例)。

const TIER_LEVEL = { trial: 0, free: 0, std: 1, pro: 2, unl: 3 };
const TIER_NAMES = { trial: "试用版", free: "免费版", std: "标准版", pro: "专业版", unl: "畅享版" }; // 客户可见文案用 (禁漏内部代号; 11-25 v3: 新注册一律发 free「免费版」永久证, trial 只给存量 13 张兜底)
const CYCLE_DAYS = { monthly: 30, quarterly: 90, yearly: 365 };
// 套餐 id → 客户可见名 ("pro_yearly" → "专业版年付")。所有 message 里禁止直接插 id。
function planDisplayName(id) {
  const tier = TIER_NAMES[planToTier(id)] || "套餐";
  const p = String(id || "").toLowerCase();
  const cycle = p.includes("year") ? "年付" : p.includes("quarter") ? "季付" : p.includes("month") ? "月付" : "";
  return cycle ? tier + cycle : tier;
}
const CYCLE_RANK = { monthly: 1, quarterly: 2, yearly: 3 };
const UPGRADE_MIN_CHARGE = 1; // 元, 升级单最低实付

function round2(x) {
  return Math.round(x * 100) / 100;
}

// plan id → 档位前缀 ('std_yearly'→'std', 'trial'→'trial', 'free'→'free'); 未知按 std (与 quota.js normalize 兜底一致)
// 2026-11-28: 补 free 档 — 免费层是真实落库的证 (Plan='free'), 不认它会被当 std 档算出天价抵扣
function planToTier(plan) {
  const p = String(plan || "").toLowerCase();
  if (p.includes("unl")) return "unl";
  if (p.includes("pro")) return "pro";
  if (p === "free" || p.includes("free")) return "free";
  if (p.includes("trial")) return "trial";
  return "std";
}

// plan id → 周期 ('std_yearly'→'yearly'); trial 视同月卡 (7 天试用, 无可比周期)
function planToCycle(plan) {
  const p = String(plan || "").toLowerCase();
  if (p.includes("year")) return "yearly";
  if (p.includes("quarter")) return "quarterly";
  return "monthly";
}

// 剩余天数: 向下取整 (不足一天不计价, 对公司有利方向取整, 口径与客户"已用不退"对称)
function remainingDays(expiresAtMs, nowMs) {
  return Math.max(0, Math.floor((expiresAtMs - nowMs) / 86400000));
}

// current: null 或 { plan, expiresAtMs, paidPrice, paidDays }
//   paidPrice = 本档本周期累计已付本金 (renew 链累加, 见 server.js resolvePaidPrice)
//   调用方保证: 只在未过期订阅时传 current; 过期订阅传 null 走 new
// target: PLANS[id] 对象 ({ id, price, days })
function computeSubscriptionAction(current, target, nowMs = Date.now()) {
  if (!target || target.price == null || target.days == null) {
    return { action: "reject", reason: "bad_plan", message: "未知套餐" };
  }
  if (!current || !current.plan) {
    return {
      action: "new",
      pay: round2(target.price),
      credit: 0,
      extendDays: target.days,
      immediate: true,
      message: "",
    };
  }

  const curTier = planToTier(current.plan);
  const tgtTier = planToTier(target.id);

  // ---- 跨档 ----
  if (curTier !== tgtTier) {
    const curLevel = TIER_LEVEL[curTier];
    const tgtLevel = TIER_LEVEL[tgtTier];
    if (tgtLevel <= curLevel) {
      return {
        action: "reject",
        reason: "downgrade",
        // 2026-10-01 visual-judge 实锤: 旧文案漏内部代号 ("当前unl订阅原样保留") 客户看不懂 → 一律中文档位名
        // 2026-11-28: 补 free 档名 (降级到免费版要有准确文案, 不能漏"更低档位"这种内部话)
        message: `不可降级到${tgtTier === "trial" ? "试用版" : tgtTier === "free" ? "免费版" : "更低档位"} — 当前${TIER_NAMES[curTier] || curTier}订阅原样保留, 到期后可再购`,
      };
    }
    // 升级: 剩余价值抵扣 (旧订阅立即失效, 价值折进抵扣, 不作废)
    // 试用版(trial)/免费版(free)都是白送的, 折算抵扣 = ¥0 (老板定价口径: 免费层升级直接付正价;
    //   free 证没有本金, 若走"缺价按1元/天估值"兜底会给免费客户凭空算出抵扣)
    const paidDays = current.paidDays > 0 ? current.paidDays : CYCLE_DAYS[planToCycle(current.plan)] || 30;
    const paidPrice = current.paidPrice != null ? current.paidPrice : paidDays; // 缺价兜底: 按 1元/天 估值
    const daysLeft = remainingDays(current.expiresAtMs, nowMs);
    const credit = (curTier === "trial" || curTier === "free") ? 0 : round2((paidPrice / paidDays) * daysLeft);
    // 抵扣已盖过目标套餐总价 → 客户换短卡必亏 (时间价值凭空蒸发) → 拒, 与同档缩周期口径统一
    if (credit >= target.price) {
      return {
        action: "reject",
        reason: "credit_exceeds_target",
        message: `原套餐剩余价值 ¥${credit} 已超过本套餐总价 ¥${target.price}, 换购会亏 — 请选更长周期或更高档位`,
      };
    }
    const pay = Math.max(UPGRADE_MIN_CHARGE, round2(target.price - credit));
    return {
      action: "upgrade",
      pay,
      credit,
      extendDays: target.days,
      immediate: true,
      message: credit > 0
        ? `抵扣¥${credit} (原套餐剩余${daysLeft}天价值), 实付¥${pay}`
        : `立即生效, 实付¥${pay}`,
    };
  }

  // ---- 同档 ----
  const curRank = CYCLE_RANK[planToCycle(current.plan)];
  const tgtRank = CYCLE_RANK[planToCycle(target.id)];
  if (tgtRank > curRank) {
    // 升周期: 补差 = 目标价 − 已付本金 (已付全额抵本金, 跳档不亏)
    const paid = current.paidPrice != null ? round2(current.paidPrice) : 0;
    const pay = Math.max(UPGRADE_MIN_CHARGE, round2(target.price - paid));
    return {
      action: "buyup",
      pay,
      credit: paid,
      extendDays: target.days,
      immediate: false, // 顺延: 从当前到期日往后加整周期, 月卡剩余天数不丢
      // 2026-10-01: 客户可见文案一律中文 (旧版 `升级${target.id}` 会甩出 pro_yearly 这种内部代号)
      message: `补差¥${pay} 升级到${planDisplayName(target.id)} (已付¥${paid}全额抵本金), 顺延${target.days}天`,
    };
  }
  if (tgtRank < curRank) {
    return {
      action: "reject",
      reason: "shorter_cycle",
      message: `当前${curRank === 3 ? "年" : curRank === 2 ? "季" : "月"}订阅周期更长, 不支持改购更短周期`,
    };
  }
  // 同周期续费顺延
  return {
    action: "renew",
    pay: round2(target.price),
    credit: 0,
    extendDays: target.days,
    immediate: false, // 顺延: 到期日基础上续整周期, 一天不亏
    message: `原价¥${round2(target.price)}, 有效期顺延${target.days}天 (到期日基础上续, 一天不亏)`,
  };
}

module.exports = {
  TIER_LEVEL,
  CYCLE_DAYS,
  CYCLE_RANK,
  UPGRADE_MIN_CHARGE,
  round2,
  planToTier,
  planToCycle,
  remainingDays,
  computeSubscriptionAction,
};
