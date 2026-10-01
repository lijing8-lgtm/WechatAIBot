// test/upgrade.test.js — M3 升级换购纯逻辑单测 (老板 9/9 拍板"完善所有升级逻辑")
// 跑法: node test/upgrade.test.js  (无依赖, 不连库不起服务)
const U = require("../src/upgrade");
const assert = require("assert");

const DAY = 86400000;
const NOW = new Date("2026-09-09T12:00:00Z").getTime();

// PLANS 镜像 (价格与 server.js 一致, 改价两处同步 — 注释铁律)
const std_monthly = { id: "std_monthly", price: 68, days: 30 };
const std_quarterly = { id: "std_quarterly", price: 168, days: 90 };
const std_yearly = { id: "std_yearly", price: 408, days: 365 };
const pro_monthly = { id: "pro_monthly", price: 238, days: 30 };
const pro_quarterly = { id: "pro_quarterly", price: 588, days: 90 };
const pro_yearly = { id: "pro_yearly", price: 1428, days: 365 };
const unl_yearly = { id: "unl_yearly", price: 2980, days: 365 };

function cur(plan, expiresAtMs, paidPrice, paidDays) {
  return { plan, expiresAtMs, paidPrice, paidDays };
}

let passed = 0;
function t(name, fn) {
  try {
    fn();
    passed++;
    console.log(`  ✓ ${name}`);
  } catch (e) {
    console.error(`  ✗ ${name}\n    ${e.message}`);
    process.exitCode = 1;
  }
}

console.log("upgrade.js 单测 (M3 升级换购):");

// ============ 规则1: 无订阅 = 新购原价 ============
t("R1 无订阅 → new 原价", () => {
  const q = U.computeSubscriptionAction(null, pro_yearly, NOW);
  assert.strictEqual(q.action, "new");
  assert.strictEqual(q.pay, 1428);
  assert.strictEqual(q.immediate, true);
});

// ============ 规则2: 同档同周期 = 顺延续费 (一天不亏) ============
t("R2 std_yearly 剩360天再买 std_yearly → renew 原价+顺延", () => {
  const q = U.computeSubscriptionAction(cur("std_yearly", NOW + 360 * DAY, 408), std_yearly, NOW);
  assert.strictEqual(q.action, "renew");
  assert.strictEqual(q.pay, 408);
  assert.strictEqual(q.immediate, false);
  assert.strictEqual(q.extendDays, 365);
});
t("R2 pro_monthly 剩10天续 pro_monthly → renew 238", () => {
  const q = U.computeSubscriptionAction(cur("pro_monthly", NOW + 10 * DAY, 238), pro_monthly, NOW);
  assert.strictEqual(q.action, "renew");
  assert.strictEqual(q.pay, 238);
});

// ============ 规则3: 同档升周期 = 补差 (已付本金抵, 跳档不亏) ============
t("R3 std_monthly(68已付) → std_yearly: 补差340, 顺延365", () => {
  const q = U.computeSubscriptionAction(cur("std_monthly", NOW + 10 * DAY, 68), std_yearly, NOW);
  assert.strictEqual(q.action, "buyup");
  assert.strictEqual(q.pay, 340); // 408 − 68: 月卡→年卡累计 = 年卡原价
  assert.strictEqual(q.extendDays, 365);
  assert.strictEqual(q.immediate, false); // 月卡剩余10天不丢, 年卡期从到期日顺延
});
t("R3 std_quarterly(168已付) → std_yearly: 补差240", () => {
  const q = U.computeSubscriptionAction(cur("std_quarterly", NOW + 60 * DAY, 168), std_yearly, NOW);
  assert.strictEqual(q.action, "buyup");
  assert.strictEqual(q.pay, 240); // 408 − 168
});

// ============ 规则4: 跨档升级 = 剩余价值抵扣, 立即生效 ============
t("R4 ★老板场景★ std_yearly 刚付剩355天 → pro_yearly: 抵扣≈396.9 实付≈1031", () => {
  const q = U.computeSubscriptionAction(cur("std_yearly", NOW + 355 * DAY, 408), pro_yearly, NOW);
  assert.strictEqual(q.action, "upgrade");
  const credit = Math.round((408 / 365) * 355 * 100) / 100; // 396.82
  assert.strictEqual(q.credit, credit);
  assert.strictEqual(q.pay, Math.round((1428 - credit) * 100) / 100); // 1031.18
  assert.strictEqual(q.immediate, true);
  assert.ok(q.message.includes(`抵扣¥${credit}`), q.message);
});
t("R4 pro_yearly 剩180天 → unl_yearly: 日价抵扣", () => {
  const q = U.computeSubscriptionAction(cur("pro_yearly", NOW + 180 * DAY, 1428), unl_yearly, NOW);
  assert.strictEqual(q.action, "upgrade");
  assert.strictEqual(q.credit, Math.round((1428 / 365) * 180 * 100) / 100);
  assert.strictEqual(q.pay, Math.round((2980 - q.credit) * 100) / 100);
});
t("R4 trial 剩5天 → std_monthly: 免费体验不折价, 付正价", () => {
  const q = U.computeSubscriptionAction(cur("trial", NOW + 5 * DAY, 0), std_monthly, NOW);
  assert.strictEqual(q.action, "upgrade");
  assert.strictEqual(q.credit, 0);
  assert.strictEqual(q.pay, 68);
});
t("R4 抵扣盖过目标总价 (std_yearly剩364天 → pro_monthly): 拒绝换购防亏", () => {
  const q = U.computeSubscriptionAction(cur("std_yearly", NOW + 364 * DAY, 408), pro_monthly, NOW);
  assert.strictEqual(q.action, "reject");
  assert.ok(q.message.includes("换购会亏"), q.message);
});
t("R4 抵扣略低于目标价 (std_yearly剩20天 credit≈22 → pro_monthly): 正常补差升档", () => {
  const q = U.computeSubscriptionAction(cur("std_yearly", NOW + 20 * DAY, 408), pro_monthly, NOW);
  assert.strictEqual(q.action, "upgrade");
  assert.ok(q.pay > 0 && q.pay < 238, `pay=${q.pay}`);
});
t("R4 缺已付价老数据: paidPrice=null → 按 paidDays 兜底估值不炸", () => {
  const q = U.computeSubscriptionAction({ plan: "std_yearly", expiresAtMs: NOW + 100 * DAY, paidPrice: null, paidDays: 365 }, pro_yearly, NOW);
  assert.strictEqual(q.action, "upgrade");
  assert.ok(q.credit >= 0 && q.pay >= 1);
});

// ============ 规则5: 降级 / 缩周期 = 拒绝 (零作废) ============
t("R5 ★血坑★ std_yearly 大量剩余 → pro_monthly: 抵扣盖过价直接拒绝 (旧逻辑会撤销年费)", () => {
  // 跨档升级且抵扣>目标总价 → reject (客户不亏); 同档缩周期拒绝:
  const q2 = U.computeSubscriptionAction(cur("pro_yearly", NOW + 300 * DAY, 1428), pro_monthly, NOW);
  assert.strictEqual(q2.action, "reject");
  assert.ok(q2.message.includes("更短周期"), q2.message);
  const q3 = U.computeSubscriptionAction(cur("std_yearly", NOW + 300 * DAY, 408), std_quarterly, NOW);
  assert.strictEqual(q3.action, "reject");
});
t("R5 pro_yearly → std_yearly 降级拒绝 (年费原样保留)", () => {
  const q = U.computeSubscriptionAction(cur("pro_yearly", NOW + 300 * DAY, 1428), std_yearly, NOW);
  assert.strictEqual(q.action, "reject");
  assert.ok(q.message.includes("不可降级"), q.message);
});
t("R5 pro → trial 不可购", () => {
  const q = U.computeSubscriptionAction(cur("pro_yearly", NOW + 100 * DAY, 1428), { id: "trial", price: 0, days: 7 }, NOW);
  assert.strictEqual(q.action, "reject");
});

// ============ 杂项边界 ============
t("剩0天向下取整: 到期日内抵扣=0 → 新价全额 (方向: 对公司有利, 与客户'已用不退'对称)", () => {
  const q = U.computeSubscriptionAction(cur("std_yearly", NOW + 23 * 3600 * 1000, 408), pro_yearly, NOW);
  assert.strictEqual(q.credit, 0);
  assert.strictEqual(q.pay, 1428);
});
t("planToTier/planToCycle 解析", () => {
  assert.strictEqual(U.planToTier("std_yearly"), "std");
  assert.strictEqual(U.planToTier("pro_monthly"), "pro");
  assert.strictEqual(U.planToTier("unl_quarterly"), "unl");
  assert.strictEqual(U.planToTier("trial"), "trial");
  assert.strictEqual(U.planToCycle("std_yearly"), "yearly");
  assert.strictEqual(U.planToCycle("trial"), "monthly");
});
t("bad target → reject bad_plan", () => {
  const q = U.computeSubscriptionAction(null, { id: "x" }, NOW);
  assert.strictEqual(q.action, "reject");
});

// ============ 客户可见文案: 禁漏内部代号 (2026-10-01 visual-judge 实锤 "当前unl订阅原样保留") ============
//   文案直接上屏给客户 (控制台报价框/桌面客户端账号页), 出现 std_/pro_/unl_/_yearly/pack700
//   这类代号 = 客户看到乱码。任何新增 message 都必须过这道闸。
t("所有 quote message 不得含内部套餐代号 (std_/pro_/unl_/_yearly/pack700)", () => {
  const proY2 = { id: "pro_yearly", price: 1428, days: 365 };
  const unlM2 = { id: "unl_monthly", price: 488, days: 30 };
  const pack2 = { id: "pack700", price: 19.8, days: 30 };
  const cases = [
    U.computeSubscriptionAction(cur("unl_yearly", NOW + 100 * DAY, 2980, 365), std_yearly, NOW), // 降级拒
    U.computeSubscriptionAction(cur("unl_yearly", NOW + 100 * DAY, 2980, 365), unlM2, NOW),      // 缩周期拒
    U.computeSubscriptionAction(cur("std_monthly", NOW + 10 * DAY, 68, 30), std_yearly, NOW),   // 升周期补差
    U.computeSubscriptionAction(cur("std_yearly", NOW + 300 * DAY, 408, 365), proY2, NOW),      // 跨档升级
    U.computeSubscriptionAction(cur("std_yearly", NOW + 100 * DAY, 408, 365), std_yearly, NOW), // 续费
    U.computeSubscriptionAction(cur("std_yearly", NOW + 100 * DAY, 408, 365), unl_yearly, NOW), // 跨档升级(无限)
    U.computeSubscriptionAction(cur("std_yearly", NOW + 100 * DAY, 408, 365), pack2, NOW),      // 加油包(调用方另有特例, 此处只验文案)
  ];
  const bad = ["std_", "pro_", "unl_", "yearly", "monthly", "quarterly", "pack700", "trial_"];
  for (const q of cases) {
    const m = String(q.message || "");
    for (const b of bad) {
      assert.ok(!m.includes(b), `文案漏内部代号 [${b}]: ${m} (action=${q.action})`);
    }
  }
  const downgrade = U.computeSubscriptionAction(cur("unl_yearly", NOW + 100 * DAY, 2980, 365), std_yearly, NOW);
  assert.ok(downgrade.message.includes("无限版"), "降级文案应含 无限版: " + downgrade.message);
  const buyup = U.computeSubscriptionAction(cur("std_monthly", NOW + 10 * DAY, 68, 30), std_yearly, NOW);
  assert.ok(buyup.message.includes("标准版年付"), "补差文案应含 标准版年付: " + buyup.message);
});

console.log(`\n${passed} 项通过${process.exitCode ? " (有失败)" : ", 全绿"}`);
