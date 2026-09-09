// test/quote.test.js — M3 报价薄包装 + 有效期公式 + 订单链迁移口径 (与 server.js activateLicense 一致)
const assert = require("assert");
const Q = require("../src/quote");
const U = require("../src/upgrade");

// 与 server.js PLANS 对齐的最小镜像 (改价两处同步)
const PLANS = {
  std_monthly: { id: "std_monthly", price: 68, days: 30 },
  std_yearly: { id: "std_yearly", price: 408, days: 365 },
  pro_yearly: { id: "pro_yearly", price: 1428, days: 365 },
  pro_monthly: { id: "pro_monthly", price: 238, days: 30 },
};

const DAY = 86400000;
const NOW = new Date("2026-09-09T12:00:00Z").getTime();
let passed = 0;
function t(name, fn) {
  try { fn(); passed++; console.log(`  ✓ ${name}`); }
  catch (e) { console.error(`  ✗ ${name}\n    ${e.message}`); process.exitCode = 1; }
}

console.log("quote.js 单测 (M3 有效期/链迁移):");

t("new 无订阅 → 立即 +365d", () => {
  const q = Q.computeUpgradeQuote(null, PLANS.pro_yearly, PLANS);
  assert.strictEqual(q.action, "new");
  const exp = Q.activationExpiryMs(q, PLANS.pro_yearly, NOW);
  assert.strictEqual(exp - NOW, 365 * DAY);
});
t("renew → 非立即, baseExpiresMs=当前到期", () => {
  const cur = { plan: "std_yearly", expiresAtMs: NOW + 300 * DAY, pricePaid: 408 };
  const q = Q.computeUpgradeQuote(cur, PLANS.std_yearly, PLANS);
  assert.strictEqual(q.action, "renew");
  assert.strictEqual(q.immediate, false);
  assert.strictEqual(q.baseExpiresMs, cur.expiresAtMs);
  const exp = Q.activationExpiryMs(q, PLANS.std_yearly, NOW);
  assert.strictEqual(exp - cur.expiresAtMs, 365 * DAY, "顺延精确加整周期");
});
t("upgrade → 立即 +365d (旧剩余折抵扣)", () => {
  const cur = { plan: "std_yearly", expiresAtMs: NOW + 355 * DAY, pricePaid: 408 };
  const q = Q.computeUpgradeQuote(cur, PLANS.pro_yearly, PLANS);
  assert.strictEqual(q.action, "upgrade");
  assert.ok(q.credit > 300 && q.credit < 408);
  assert.strictEqual(Q.activationExpiryMs(q, PLANS.pro_yearly, NOW) - NOW, 365 * DAY);
});
t("buyup → 从当前到期日顺延 365d (月卡剩余天数不丢)", () => {
  const cur = { plan: "std_monthly", expiresAtMs: NOW + 10 * DAY, pricePaid: 68 };
  const q = Q.computeUpgradeQuote(cur, PLANS.std_yearly, PLANS);
  assert.strictEqual(q.action, "buyup");
  assert.strictEqual(q.pay, 340);
  const exp = Q.activationExpiryMs(q, PLANS.std_yearly, NOW);
  assert.strictEqual(exp - cur.expiresAtMs, 365 * DAY, "顺延锚点=旧到期日");
});
t("★renew 链迁移口径★ 两次 renew 后 SUM(链上已付)=204 → buyup 年卡 pay=408−204=204", () => {
  // 模拟: std_monthly 68 已付 × 2 次续 (链迁移后 3 笔订单都指向同一 LicenseId)
  const chain = [{ Amount: 68 }, { Amount: 68 }, { Amount: 68 }]; // 激活+续2次
  const paid = chain.reduce((s, o) => s + Number(o.Amount), 0);   // server.js 里是 SUM(Amount)
  const cur = { plan: "std_monthly", expiresAtMs: NOW + 15 * DAY, pricePaid: paid };
  const q = Q.computeUpgradeQuote(cur, PLANS.std_yearly, PLANS);
  assert.strictEqual(q.action, "buyup");
  assert.strictEqual(paid, 204);
  assert.strictEqual(q.pay, 204, "客户总付 204+204=408 = 年卡牌价, 一分不亏一分不多");
});
t("到期后才来 renew → 锚点=NOW (不把过期天数续回去)", () => {
  const q = { action: "renew", immediate: false, baseExpiresMs: NOW - 10 * DAY, extendDays: 365 };
  assert.strictEqual(Q.activationExpiryMs(q, PLANS.std_yearly, NOW) - NOW, 365 * DAY);
});
t("rejected quote → activationExpiryMs 抛错 (不可能激活被拒单)", () => {
  const cur = { plan: "pro_yearly", expiresAtMs: NOW + 300 * DAY, pricePaid: 1428 };
  const q = Q.computeUpgradeQuote(cur, PLANS.pro_monthly, PLANS);
  assert.strictEqual(q.rejected, true);
  assert.throws(() => Q.activationExpiryMs(q, PLANS.pro_monthly, NOW), /rejected/);
});

console.log(`\n${passed} 项通过${process.exitCode ? " (有失败)" : ", 全绿"}`);
