// v5.8.17 账期自测: "月池按购买日每月同日刷新"的边界 (老板 9/14 令)
// 为什么必须有: 这是计费口径, 出错就是"客户被多扣/白拿一个月"; 而边界(月末 31 号、闰年 2/29、
// 守住整点那一刻)恰恰是肉眼看不出来的地方。全部断言按北京时间墙钟, 不用本机时区。
// 运行: node scripts/quota-cycle-selftest.cjs   (不需要起服务, 只跑纯函数)
const path = require("path");
const q = require(path.join(__dirname, "..", "server", "wechatbot-ai", "src", "quota.js"));

const TZ = 8 * 3600 * 1000;
/** 北京时间墙钟 → 绝对毫秒 */
function bjMs(y, m, d, hh = 0, mi = 0, ss = 0) {
  return Date.UTC(y, m - 1, d, hh, mi, ss) - TZ;
}
/** 绝对毫秒 → 北京墙钟串 (断言可读) */
function bjStr(ms) {
  const t = new Date(ms + TZ);
  const p = (n) => String(n).padStart(2, "0");
  return `${t.getUTCFullYear()}-${p(t.getUTCMonth() + 1)}-${p(t.getUTCDate())} ${p(t.getUTCHours())}:${p(t.getUTCMinutes())}`;
}

let pass = 0, fail = 0;
function eq(label, got, want) {
  if (got === want) { pass++; console.log(`  ok   ${label} = ${got}`); }
  else { fail++; console.log(`  FAIL ${label}: got ${got}, want ${want}`); }
}

console.log("== 1) 常规: 8/26 12:40 购买 → 每月 26 号 12:40 刷新");
{
  const anchor = bjMs(2026, 8, 26, 12, 40);
  // 9/14 时点: 当前账期 8/26 起, 下次 9/26 12:40
  eq("cycleKey(9/14)", q.cycleKey(anchor, bjMs(2026, 9, 14, 19, 0)), "2026-08-26");
  eq("nextReset(9/14)", bjStr(q.nextMonthResetTs(anchor, bjMs(2026, 9, 14, 19, 0)) * 1000), "2026-09-26 12:40");
  // 恰好刷新那一刻: 属于**新**账期 (>= 即翻页)
  eq("cycleKey(9/26 12:40 整)", q.cycleKey(anchor, bjMs(2026, 9, 26, 12, 40)), "2026-09-26");
  eq("cycleKey(9/26 12:39)", q.cycleKey(anchor, bjMs(2026, 9, 26, 12, 39)), "2026-08-26");
  eq("nextReset(9/26 12:40)", bjStr(q.nextMonthResetTs(anchor, bjMs(2026, 9, 26, 12, 40)) * 1000), "2026-10-26 12:40");
}

console.log("== 2) 跨年: 11/15 购买 → 次年 1 月仍是 15 号");
{
  const anchor = bjMs(2026, 11, 15, 9, 30);
  eq("cycleKey(2027-01-02)", q.cycleKey(anchor, bjMs(2027, 1, 2, 10, 0)), "2026-12-15");
  eq("nextReset(2027-01-02)", bjStr(q.nextMonthResetTs(anchor, bjMs(2027, 1, 2, 10, 0)) * 1000), "2027-01-15 09:30");
}

console.log("== 3) 短月夹取: 1/31 购买 → 2 月按 28(平年)/29(闰年) 刷, 3 月回到 31 号");
{
  const anchor = bjMs(2026, 1, 31, 8, 0);
  eq("cycleKey(2/15)", q.cycleKey(anchor, bjMs(2026, 2, 15)), "2026-01-31");
  eq("nextReset(2/15 平年)", bjStr(q.nextMonthResetTs(anchor, bjMs(2026, 2, 15)) * 1000), "2026-02-28 08:00");
  eq("cycleKey(2/28 之后)", q.cycleKey(anchor, bjMs(2026, 3, 1)), "2026-02-28");
  eq("nextReset(3/1)", bjStr(q.nextMonthResetTs(anchor, bjMs(2026, 3, 1)) * 1000), "2026-03-31 08:00");
  // 闰年 2 月有 29 天 → 夹到 29
  const anchor24 = bjMs(2028, 1, 31, 8, 0);
  eq("nextReset(2028-02 闰年)", bjStr(q.nextMonthResetTs(anchor24, bjMs(2028, 2, 15)) * 1000), "2028-02-29 08:00");
}

console.log("== 4) 闰日购买: 2/29 购买 → 平年夹到 2/28, 闰年回到 2/29");
{
  const anchor = bjMs(2024, 2, 29, 20, 5);
  eq("cycleKey(2026-03-01)", q.cycleKey(anchor, bjMs(2026, 3, 1)), "2026-02-28");
  eq("nextReset(2026-03-01)", bjStr(q.nextMonthResetTs(anchor, bjMs(2026, 3, 1)) * 1000), "2026-03-29 20:05");
  eq("nextReset(2028-02-10 闰年)", bjStr(q.nextMonthResetTs(anchor, bjMs(2028, 2, 10)) * 1000), "2028-02-29 20:05");
}

console.log("== 5) 无锚点 (老数据/verify 降级) → 自然月 1 号 00:00, 不会漏算");
{
  eq("cycleKey(no anchor)", q.cycleKey(NaN, bjMs(2026, 9, 14)), null);
  eq("nextReset(no anchor)", bjStr(q.nextMonthResetTs(NaN, bjMs(2026, 9, 14, 19, 0)) * 1000), "2026-10-01 00:00");
}

console.log("== 6) 连续 24 个账期必须严格递增且间隔 28~31 天 (锚点 8/31)");
{
  const anchor = bjMs(2026, 8, 31, 23, 59);
  let prev = -Infinity, monotonic = true, minGap = Infinity, maxGap = -Infinity;
  for (let k = 0; k <= 24; k++) {
    const t = q.anniversaryMs(anchor, k);
    if (t <= prev) monotonic = false;
    if (k > 0) {
      const gap = (t - prev) / 86400000;
      if (gap < minGap) minGap = gap;
      if (gap > maxGap) maxGap = gap;
    }
    prev = t;
  }
  eq("严格递增", monotonic, true);
  eq("最短账期(天)", Math.round(minGap), 28);
  eq("最长账期(天)", Math.round(maxGap), 31);
}

console.log("== 7) peek 返回权威刷新时刻 + 计数不跨账期");
{
  // 直接用一个独立 uid 走 peek/consume (peek 不应有副作用)
  const uid = "__selftest__" + Date.now();
  const anchor = bjMs(2026, 9, 13, 15, 51);
  const before = q.peek(uid, "yearly", true, anchor);
  eq("空条目 month_used", before.month_used, 0);
  eq("空条目 month_anchored", before.month_anchored, true);
  eq("空条目 month_reset_ts", bjStr(before.month_reset_ts * 1000), "2026-10-13 15:51");
  // 有锚点时的账期键应等于锚点当天
  eq("账期键=购买日", q.cycleKey(anchor, bjMs(2026, 9, 20)), "2026-09-13");
}

// ============================================================================
// 8) 状态层行为: 关键断言 —— **跨过 1 号不清零, 跨过购买日才清零**
//    直接用"种状态文件 + 重载模块"的办法造现场 (quota.js 在 require 时 load())。
//    锚点取"今天往前 19 天" ⇒ 今天必然落在第 0 个账期里(下次刷新还在未来), 断言与真实日期无关。
// ============================================================================
console.log("== 8) 月池只在购买日刷新, 不在每月 1 号刷新 (种状态验证)");
{
  const nowMs = Date.now();
  const bjToday = new Date(nowMs + TZ);
  const y = bjToday.getUTCFullYear(), m = bjToday.getUTCMonth() + 1, d = bjToday.getUTCDate();
  const anchor = bjMs(y, m, d - 19, 12, 40);          // 19 天前 12:40 购买
  const curKey = q.cycleKey(anchor, nowMs);            // 今天所处账期的键 (= 购买日当天)
  const legacyKey = q.monthKey(new Date(nowMs));       // 旧口径: 当前自然月
  console.log(`     (今天=${bjStr(nowMs)}, 购买日=${bjStr(anchor)}, 本账期键=${curKey}, 旧自然月键=${legacyKey})`);

  const statePath = require("path").join(require("os").tmpdir(), `quota_selftest_${Date.now()}.json`);
  const seed = {
    cur:   { plan: "yearly", active: true, month_used: 42, month_key: curKey,    day_used: 1, day_key: q.dayKey(new Date(nowMs)), bonus: 7, updated_at: nowMs },
    older: { plan: "yearly", active: true, month_used: 42, month_key: "2020-01-01", day_used: 1, day_key: q.dayKey(new Date(nowMs)), bonus: 7, updated_at: 0 },
    legac: { plan: "yearly", active: true, month_used: 42, month_key: legacyKey,  day_used: 1, day_key: q.dayKey(new Date(nowMs)), bonus: 7, updated_at: nowMs },
    stale: { plan: "yearly", active: true, month_used: 42, month_key: "1970-01",   day_used: 1, day_key: q.dayKey(new Date(nowMs)), bonus: 7, updated_at: 0 },
  };
  require("fs").writeFileSync(statePath, JSON.stringify(seed), "utf8");
  process.env.QUOTA_STATE_PATH = statePath;

  // 重新加载模块 → 触发 load() 读入上面这份状态 (不新起进程)
  delete require.cache[require.resolve(path.join(__dirname, "..", "server", "wechatbot-ai", "src", "quota.js"))];
  const q2 = require(path.join(__dirname, "..", "server", "wechatbot-ai", "src", "quota.js"));

  // ① 本账期内(哪怕已经跨过了 1 号) → 计数必须原样保留
  eq("跨过 1 号不清零(本账期计数保留)", q2.peek("cur", "yearly", true, anchor).month_used, 42);
  eq("本账期 bonus 保留", q2.peek("cur", "yearly", true, anchor).bonus, 7);
  // ② 上一个购买日账期 → 已经翻页, 必须清零
  eq("跨过购买日清零", q2.peek("older", "yearly", true, anchor).month_used, 0);
  // ③ 迁移期: 存的还是"当前自然月"的旧键 → 只换键不清零 (否则上线白送一个月)
  eq("迁移期保留旧自然月计数", q2.peek("legac", "yearly", true, anchor).month_used, 42);
  // ④ 陈年旧键(不是当前自然月) → 不给它把老计数带过来
  eq("陈年旧键不带计数", q2.peek("stale", "yearly", true, anchor).month_used, 0);

  // ⑤ 闸门与显示同口径: consume 之后 peek 必须看到同一条计数 (+1)
  const cr = q2.consume("cur", "yearly", true, anchor);
  eq("consume 放行", cr.ok, true);
  eq("consume 后计数 43", cr.quota_info.month_used, 43);
  eq("peek 与闸门一致(43)", q2.peek("cur", "yearly", true, anchor).month_used, 43);
  // ⑥ 迁移条目被 consume 时也应保留旧计数 (不是从 0 重新计)
  const cl = q2.consume("legac", "yearly", true, anchor);
  eq("迁移条目 consume 后计数 43", cl.quota_info.month_used, 43);

  try { require("fs").unlinkSync(statePath); } catch (_) {}
}

// ============================================================================
// 9) v5.8.18 (老板 9/14 "加油包改为用完为止")
//    这是**已付费资产**: 出错的方向只有两种 —— 客户花钱买的条数被静默作废 (客户投诉/退款),
//    或凭白多给永久额度 (白送钱)。两条都必须被断言钉死。
// ============================================================================
console.log("== 9) 加油包用完为止: 跨账期不清零 / 先用套餐月池 / 不因清理被没收");
{
  const nowMs = Date.now();
  const bjToday = new Date(nowMs + TZ);
  const y = bjToday.getUTCFullYear(), m = bjToday.getUTCMonth() + 1, d = bjToday.getUTCDate();
  const anchor = bjMs(y, m, d - 19, 12, 40);            // 与第 8 节同一锚点
  const curKey = q.cycleKey(anchor, nowMs);             // 当前账期键
  const dk = q.dayKey(new Date(nowMs));

  const statePath9 = require("path").join(require("os").tmpdir(), `quota_selftest9_${Date.now()}.json`);
  const seed9 = {
    // ① 上一账期就有了 700 加油包, 一直没用 → 跨过购买日后**必须还在**
    carried: { plan: "std", active: true, month_used: 2800, month_key: "2020-01-01", day_used: 3, day_key: dk, bonus_left: 700, updated_at: nowMs },
    // ② 旧口径字段 (bonus) 的迁移: 月池 2800 已满、month_used=3000 ⇒ 已从加油包用掉 200
    legacy:  { plan: "std", active: true, month_used: 3000, month_key: curKey, day_used: 3, day_key: dk, bonus: 700, updated_at: nowMs },
    // ③ 月池刚好用满 → 下一条必须扣加油包
    atcap:   { plan: "std", active: true, month_used: 2800, month_key: curKey, day_used: 3, day_key: dk, bonus_left: 700, updated_at: nowMs },
    // ④ 无加油包的过期记录 → 照常被清理 (不能因为新守卫就不回收内存)
    nobody:  { plan: "std", active: true, month_used: 5, month_key: "2020-01-01", day_used: 0, day_key: dk, bonus_left: 0, updated_at: 0 },
  };
  require("fs").writeFileSync(statePath9, JSON.stringify(seed9), "utf8");
  process.env.QUOTA_STATE_PATH = statePath9;

  delete require.cache[require.resolve(path.join(__dirname, "..", "server", "wechatbot-ai", "src", "quota.js"))];
  const q3 = require(path.join(__dirname, "..", "server", "wechatbot-ai", "src", "quota.js"));

  // ① 跨账期保留 (旧口径在 rollover 里把它清零, 那是"没收已付费资产")
  const p1 = q3.peek("carried", "std", true, anchor);
  eq("跨账期加油包保留", p1.bonus_left, 700);
  eq("跨账期月池已重置", p1.month_used, 0);
  const c1 = q3.consume("carried", "std", true, anchor);
  eq("跨账期后消费放行", c1.ok, true);
  eq("先用套餐月池(月池+1)", c1.quota_info.month_used, 1);
  eq("先用套餐月池(加油包不动)", c1.quota_info.bonus_left, 700);

  // ② 旧字段迁移: 700 里已用掉 200 → 剩 500 (既不作废, 也不重发)
  eq("旧 bonus 迁移扣掉已用部分", q3.peek("legacy", "std", true, anchor).bonus_left, 500);

  // ③ 月池用满 → 扣加油包
  const c3 = q3.consume("atcap", "std", true, anchor);
  eq("月池满时仍放行(有加油包)", c3.ok, true);
  eq("月池满后扣加油包", c3.quota_info.bonus_left, 699);
  eq("月池计数不再虚增", c3.quota_info.month_used, 2800);

  // ④ 买两次必须累加 (第二单不能覆盖第一单没用完的余额)
  eq("首次入账 700", q3.addBonus("atcap", 700), 1399);
  // ⑤ pruneStale 不得删掉"还有加油包"的记录 (删了=把付费条数没收), 但必须照常回收空记录
  eq("清理前账本条目数", q3.entryCount(), 4);
  q3.pruneStale();
  eq("保留加油包记录/回收空记录", q3.entryCount(), 3);
  eq("清理后加油包仍在(未被删行)", q3.addBonus("carried", 10), 710);
  eq("空记录被回收后重建(从0起算)", q3.addBonus("nobody", 10), 10);

  try { require("fs").unlinkSync(statePath9); } catch (_) {}
}

console.log(`\nRESULT: ${pass} passed, ${fail} failed`);
process.exit(fail === 0 ? 0 : 1);
