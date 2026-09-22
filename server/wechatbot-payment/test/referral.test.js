// test/referral.test.js — 推荐返佣共享逻辑单测 (v5.9.27 9/23 审计批, 与 9/18 上线实现补齐配套)
// 跑法: node test/referral.test.js  (无依赖, 不连库不起服务 — conn 用 mock 按.sql 路由)
const { accrueReferralCommission, referralAvailableBalance, round2, REFERRAL_RATE_FIRST, REFERRAL_RATE_RENEW } = require("../src/referral-common");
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

// mock conn: query(sql) 按调用序/关键字路由, 捕获 SQL 供断言
function mockConn({ referrerId, priorPaid, orderAmount, dupInsert }) {
  const calls = [];
  return {
    calls,
    async query(sql, params) {
      calls.push({ sql, params });
      const s = sql.replace(/\s+/g, " ");
      if (/FROM Users WHERE Id/.test(s)) return [[{ ReferrerId: referrerId }]];
      if (/COUNT\(\*\) AS n FROM Orders/.test(s)) return [[{ n: priorPaid }]];
      if (/SELECT Amount FROM Orders WHERE Id/.test(s)) return [[{ Amount: orderAmount }]];
      if (/INSERT INTO Commissions/.test(s)) {
        if (dupInsert) { const e = new Error("Duplicate entry '7' for key 'UX_Commissions_OrderId'"); e.code = "ER_DUP_ENTRY"; throw e; }
        return [{ insertId: 1 }];
      }
      throw new Error("mockConn: 未路由的 SQL: " + sql.slice(0, 80));
    },
  };
}

console.log("referral-common.js 单测 (推荐返佣):");

t("常量口径: 首单 0.20 / 续费 0.10", () => {
  assert.strictEqual(REFERRAL_RATE_FIRST, 0.20);
  assert.strictEqual(REFERRAL_RATE_RENEW, 0.10);
});

t("round2 抹浮点尾数", () => {
  assert.strictEqual(round2(238 * 0.2), 47.6);
  assert.strictEqual(round2(19.8 * 0.1), 1.98);
});

async function run() {
  const tA = (name, fn) =>
    fn()
      .then(() => { passed++; console.log(`  ✓ ${name}`); })
      .catch((e) => { console.error(`  ✗ ${name}\n    ${e.message}`); process.exitCode = 1; });

  await tA("有推荐人+首单 → 20% 入账 FROZEN+7天", async () => {
    const conn = mockConn({ referrerId: 5, priorPaid: 0, orderAmount: "238.00" });
    const amt = await accrueReferralCommission(conn, 9, 101);
    assert.strictEqual(amt, 47.6);
    const ins = conn.calls.find((c) => /INSERT INTO Commissions/.test(c.sql));
    assert.ok(ins, "应有 INSERT");
    assert.deepStrictEqual(ins.params, [5, 9, 101, 0.2, 47.6, 7]);
    assert.ok(/'FROZEN'/.test(ins.sql) && /UnlockAt/.test(ins.sql));
  });

  await tA("有真实付费历史 → 续费 10%", async () => {
    const conn = mockConn({ referrerId: 5, priorPaid: 2, orderAmount: "408.00" });
    const amt = await accrueReferralCommission(conn, 9, 102);
    assert.strictEqual(amt, 40.8);
    const ins = conn.calls.find((c) => /INSERT INTO Commissions/.test(c.sql));
    assert.strictEqual(ins.params[3], 0.1);
  });

  await tA("只有 0 元兑换单历史 → 仍算首单 20% (v5.9.27 修)", async () => {
    const conn = mockConn({ referrerId: 5, priorPaid: 0, orderAmount: "238.00" });
    await accrueReferralCommission(conn, 9, 103);
    const cnt = conn.calls.find((c) => /COUNT\(\*\) AS n FROM Orders/.test(c.sql));
    assert.ok(/Amount > 0/.test(cnt.sql), "首单判定的 COUNT SQL 必须排除 0 元单 (Amount > 0)");
    const ins = conn.calls.find((c) => /INSERT INTO Commissions/.test(c.sql));
    assert.strictEqual(ins.params[3], 0.2, "兑换卡密不算付费, 首单 20% 不被压成 10%");
  });

  await tA("0 元单本身不计佣 (卡密兑换)", async () => {
    const conn = mockConn({ referrerId: 5, priorPaid: 0, orderAmount: "0.00" });
    const amt = await accrueReferralCommission(conn, 9, 104);
    assert.strictEqual(amt, null);
    assert.ok(!conn.calls.some((c) => /INSERT INTO Commissions/.test(c.sql)), "不应 INSERT");
  });

  await tA("买家无推荐人 → 静默跳过", async () => {
    const conn = mockConn({ referrerId: null, priorPaid: 0, orderAmount: "238.00" });
    assert.strictEqual(await accrueReferralCommission(conn, 9, 105), null);
  });

  await tA("重复回调 (Duplicate entry) → 幂等返回 null 不抛", async () => {
    const conn = mockConn({ referrerId: 5, priorPaid: 0, orderAmount: "238.00", dupInsert: true });
    assert.strictEqual(await accrueReferralCommission(conn, 9, 106), null);
  });

  await tA("余额口径: 已解冻佣金 − 订单抵扣 − 提现, 可为负时原样返回(调用方钳 0)", async () => {
    const conn = {
      async query(sql) {
        const s = sql.replace(/\s+/g, " ");
        if (/SUM\(Amount\),0\) AS amt FROM Commissions/.test(s)) return [[{ amt: 47.6 }]];
        if (/SUM\(CommissionUsed\),0\) AS amt FROM Orders/.test(s)) return [[{ amt: 7.6 }]];
        if (/SUM\(Amount\),0\) AS amt FROM PayoutRequests/.test(s)) return [[{ amt: 0 }]];
        throw new Error("mockConn: 未路由的 SQL: " + s.slice(0, 80));
      },
    };
    assert.strictEqual(await referralAvailableBalance(conn, 9), 40);
  });

  console.log(`\n共 ${passed} 通过`);
}
run();
