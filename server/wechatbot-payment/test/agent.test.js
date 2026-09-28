// test/agent.test.js — 渠道代理纯逻辑单测 (9/28 激活码销售批)
// 跑法: node test/agent.test.js  (无依赖, 不连库不起服务)
const A = require("../src/agent");
const assert = require("assert");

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

// 与 payment server.js 的 PLANS 同步的最小影子 (只取 agent.js 用到的字段)
const PLANS = {
  std_monthly:   { id: "std_monthly",   tier: "标准版", price: 68,   days: 30,  quota: "2,800 条/月",  label: "标准版 · ¥68/月" },
  std_quarterly: { id: "std_quarterly", tier: "标准版", price: 168,  days: 90,  quota: "2,800 条/月",  label: "标准版 · ¥168/季 (省¥36)" },
  std_yearly:    { id: "std_yearly",    tier: "标准版", price: 408,  days: 365, quota: "2,800 条/月",  label: "标准版 · ¥408/年 (只付半年钱)" },
  pro_monthly:   { id: "pro_monthly",   tier: "专业版", price: 238,  days: 30,  quota: "12,000 条/月", label: "专业版 · ¥238/月" },
  pro_quarterly: { id: "pro_quarterly", tier: "专业版", price: 588,  days: 90,  quota: "12,000 条/月", label: "专业版 · ¥588/季 (省¥126)" },
  pro_yearly:    { id: "pro_yearly",    tier: "专业版", price: 1428, days: 365, quota: "12,000 条/月", label: "专业版 · ¥1,428/年 (只付半年钱)" },
  unl_monthly:   { id: "unl_monthly",   tier: "无限版", price: 488,  days: 30,  quota: "不限量",       label: "无限版 · ¥488/月" },
  unl_quarterly: { id: "unl_quarterly", tier: "无限版", price: 1180, days: 90,  quota: "不限量",       label: "无限版 · ¥1,180/季 (省¥284)" },
  unl_yearly:    { id: "unl_yearly",    tier: "无限版", price: 2980, days: 365, quota: "不限量",       label: "无限版 · ¥2,980/年 (只付半年钱)" },
  pack700:       { id: "pack700",       tier: "加油包", price: 19.8, days: 30,  quota: "+700 条",      label: "加油包 · ¥19.8/700条" },
};

// 老板 9/28 拍板的价目 (锚点 月卡68→15 = 2.2折, 改价必须老板令 + 本测试同步)
const APPROVED = {
  std_monthly: 15, std_quarterly: 35, std_yearly: 90,
  pro_monthly: 50, pro_quarterly: 125, pro_yearly: 315,
  unl_monthly: 105, unl_quarterly: 260, unl_yearly: 655,
};

console.log("agent.js 单测 (渠道激活码):");

t("价目表 = 老板 9/28 拍板数字, 一分都不能差", () => {
  assert.deepStrictEqual(A.AGENT_PRICES, APPROVED);
});

t("价目只覆盖 9 个套餐, pack700/trial 不发卡", () => {
  assert.strictEqual(Object.keys(A.AGENT_PRICES).length, 9);
  assert.ok(!("pack700" in A.AGENT_PRICES));
  assert.ok(!("trial" in A.AGENT_PRICES));
});

t("拿货价必须低于零售价 (否则渠道倒挂)", () => {
  for (const [id, ap] of Object.entries(A.AGENT_PRICES)) {
    assert.ok(ap < PLANS[id].price, `${id} 拿货 ¥${ap} 应低于零售 ¥${PLANS[id].price}`);
    assert.ok(ap >= PLANS[id].price * 0.15 && ap <= PLANS[id].price * 0.30, `${id} 拿货比例异常`);
  }
});

t("calcAmount: 标准月卡×5 = ¥75", () => {
  assert.deepStrictEqual(A.calcAmount("std_monthly", 5), { unit: 15, qty: 5, amount: 75 });
});

t("calcAmount: 无限年卡×1 = ¥655", () => {
  assert.deepStrictEqual(A.calcAmount("unl_yearly", 1), { unit: 655, qty: 1, amount: 655 });
});

t("calcAmount: 非法套餐 → null (pack700 拒绝)", () => {
  assert.strictEqual(A.calcAmount("pack700", 1), null);
  assert.strictEqual(A.calcAmount("std_weekly", 1), null);
  assert.strictEqual(A.calcAmount("", 1), null);
  assert.strictEqual(A.calcAmount(undefined, 1), null);
});

t("calcAmount: 数量硬校验 1~200, 小数/0/负数/超限/非数字全拒", () => {
  assert.strictEqual(A.calcAmount("std_monthly", 0), null);
  assert.strictEqual(A.calcAmount("std_monthly", -1), null);
  assert.strictEqual(A.calcAmount("std_monthly", 201), null);
  assert.strictEqual(A.calcAmount("std_monthly", 2.5), null);
  assert.strictEqual(A.calcAmount("std_monthly", "abc"), null);
  assert.strictEqual(A.calcAmount("std_monthly", "5"), null, "字符串数字也拒 (调用方 parseInt 后传)");
  assert.deepStrictEqual(A.calcAmount("std_monthly", 1).qty, 1);
  assert.deepStrictEqual(A.calcAmount("std_monthly", 200).qty, 200);
});

t("parseAllowlist: 常规/空格/缺标签/畸形段/空串", () => {
  const m = A.parseAllowlist("19911303244:lipan, 13800000000 : zhang ,bad-segment,,");
  assert.strictEqual(m.size, 2);
  assert.strictEqual(m.get("19911303244"), "lipan");
  assert.strictEqual(m.get("13800000000"), "zhang");
  assert.deepStrictEqual(A.parseAllowlist("").size, 0);
  assert.deepStrictEqual(A.parseAllowlist(null).size, 0);
  assert.strictEqual(A.parseAllowlist("13911112222").size, 0, "无冒号段跳过不炸");
  assert.strictEqual(A.parseAllowlist(":notag").size, 0, "空手机号段跳过");
  assert.strictEqual(A.parseAllowlist("13911112222:").get("13911112222"), "agent", "缺标签兜底 agent");
});

t("resolveAgent: 命中/未命中/空手机号", () => {
  assert.strictEqual(A.resolveAgent("19911303244", "19911303244:lipan"), "lipan");
  assert.strictEqual(A.resolveAgent("11111111111", "19911303244:lipan"), null);
  assert.strictEqual(A.resolveAgent("", "19911303244:lipan"), null);
  assert.strictEqual(A.resolveAgent(undefined, "19911303244:lipan"), null);
  assert.strictEqual(A.resolveAgent(" 19911303244 ", "19911303244:lipan"), "lipan", "手机号两端空白容忍");
});

t("mintCode: 16 位且字母表内 (去 0/O/1/I)", () => {
  for (let i = 0; i < 200; i++) {
    const c = A.mintCode();
    assert.strictEqual(c.length, 16);
    assert.ok(/^[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]+$/.test(c), `非法字符: ${c}`);
  }
});

t("mintCodes: 批内去重 + 数量正确 (200 张全有效)", () => {
  const codes = A.mintCodes(200);
  assert.strictEqual(codes.length, 200);
  assert.strictEqual(new Set(codes).size, 200);
  for (const c of codes) assert.ok(/^[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{16}$/.test(c));
});

t("fmtCode: 16 位 → 4-4-4-4 展示格式", () => {
  assert.strictEqual(A.fmtCode("23456789ABCDEFGH"), "2345-6789-ABCD-EFGH");
  assert.strictEqual(A.fmtCode("short"), "short", "非16位原样返回");
});

t("newAgentTradeNo: AGENT- 前缀 + WAI 不撞 + 格式稳定", () => {
  const n1 = A.newAgentTradeNo(new Date("2026-09-28T00:00:00Z"));
  assert.ok(/^AGENT-20260928000000-[0-9a-f]{6}$/.test(n1), n1);
  assert.notStrictEqual(A.newAgentTradeNo(new Date("2026-09-28T00:00:00Z")).slice(0, 20), "WAI-");
  assert.notStrictEqual(A.newAgentTradeNo(), A.newAgentTradeNo(), "随机段不撞");
});

t("listSkus: 零售价透传 PLANS + 拿货价并排", () => {
  const skus = A.listSkus(PLANS);
  assert.strictEqual(skus.length, 9);
  const byId = Object.fromEntries(skus.map((s) => [s.id, s]));
  assert.strictEqual(byId.std_monthly.retail, 68);
  assert.strictEqual(byId.std_monthly.agent_price, 15);
  assert.strictEqual(byId.unl_yearly.retail, 2980);
  assert.strictEqual(byId.unl_yearly.agent_price, 655);
  assert.strictEqual(byId.std_yearly.days, 365);
});

t("assertPricesConsistent: PLANS 改名要炸出来 + 正常通过", () => {
  const renamed = { ...PLANS };
  delete renamed.unl_yearly;
  assert.throws(() => A.assertPricesConsistent(renamed), /AGENT_PRICES/);
  A.assertPricesConsistent(PLANS); // 不抛
});

t("round2: 分位取舍", () => {
  assert.strictEqual(A.round2(15 * 3), 45);
  assert.strictEqual(A.round2(19.8 * 3), 59.4);
});

console.log(`\n${passed} 项通过${process.exitCode ? " (有失败)" : ""}`);
