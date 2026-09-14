// v5.8.18 到期硬闸自测 (老板 9/14 令 "到期需要强制停止AI回复")
//
// 为什么必须单测: 这个判定决定"客户还能不能用", 两个方向都会出事 ——
//   该停不停  = 到期客户继续白拿服务 (老板要修的就是这个);
//   不该停却停 = 鉴权抖一下, 全体**付费**客户回复停摆, 客户会认为软件坏了。
// 另外还有一条契约必须钉住: 响应文案不得含 401/403/"令牌"/"unauthorized",
//   否则客户端 (ai.rs) 会把它当成"登录过期"去作废令牌 + 重新登录 + 重试。
//
// 运行: node scripts/license-gate-selftest.cjs   (纯函数, 不需要起服务)
const path = require("path");
const g = require(path.join(__dirname, "..", "server", "wechatbot-ai", "src", "license_gate.js"));

let pass = 0, fail = 0;
function eq(label, got, want) {
  if (got === want) { pass++; console.log(`  ok   ${label} = ${JSON.stringify(got)}`); }
  else { fail++; console.log(`  FAIL ${label}: got ${JSON.stringify(got)}, want ${JSON.stringify(want)}`); }
}
function ok(label, cond) { eq(label, !!cond, true); }

console.log("== 1) 最重要的安全性质: 判不了就不许停发");
{
  // auth 查不通 → server.js 的降级路径给 good:false (可能带上次已知的 active 值)
  eq("auth 查不通(无历史档位) → unknown", g.licenseStateOf({ good: false, active: false }), "unknown");
  eq("auth 查不通 → 不停发", g.shouldHardBlock({ good: false, active: false }), false);
  // 关键: 降级路径沿用了"上次已知 active=false", 仍然不许停发 —— 否则鉴权抖一下全员停摆
  eq("降级沿用 active=false 也不停发", g.shouldHardBlock({ good: false, active: false, reason: "inactive" }), false);
  eq("降级沿用 active=true → unknown", g.licenseStateOf({ good: false, active: true }), "unknown");
  eq("缺失 planActive → 不停发", g.shouldHardBlock(undefined), false);
  eq("空对象 → 不停发", g.shouldHardBlock({}), false);
}

console.log("== 2) 确定有效 → 放行");
{
  eq("active=true → active", g.licenseStateOf({ good: true, active: true }), "active");
  eq("active=true → 不停发", g.shouldHardBlock({ good: true, active: true, plan: "std" }), false);
}

console.log("== 3) 确定到期/未激活 → 停发 (老板要的效果)");
{
  eq("active=false → inactive", g.licenseStateOf({ good: true, active: false }), "inactive");
  eq("active=false → 停发", g.shouldHardBlock({ good: true, active: false }), true);

  const expired = g.hardBlockReason({ good: true, active: false, reason: "expired", plan: "trial" });
  ok("expired 给确定结论", expired && expired.reason === "expired");
  ok("expired 文案说清已停止", expired && expired.message.includes("已停止"));
  ok("expired 文案含到期字样", expired && expired.message.includes("到期"));

  const none = g.hardBlockReason({ good: true, active: false, reason: "no_license" });
  ok("no_license 文案区分'尚未开通'", none && none.message.includes("尚未开通"));

  const other = g.hardBlockReason({ good: true, active: false });
  ok("无 reason 时给中性文案", other && other.message.includes("未激活"));
}

console.log("== 4) 契约: 文案不得触发客户端的'登录过期'判定");
{
  const shapes = [
    { good: true, active: false, reason: "expired" },
    { good: true, active: false, reason: "no_license" },
    { good: true, active: false },
    { good: true, active: false, reason: "inactive" },
  ];
  const banned = ["401", "403", "令牌", "unauthorized", "Unauthorized", "登录已过期", "jwt"];
  let bad = [];
  for (const s of shapes) {
    const m = g.hardBlockReason(s).message;
    for (const b of banned) if (m.includes(b)) bad.push(`${JSON.stringify(s)} → 含 "${b}"`);
  }
  eq("四个形态的文案均不含禁词", bad.length, 0);
  if (bad.length) bad.forEach((x) => console.log(`       ${x}`));
  // 反向自证: 禁词表本身能抓到东西 (否则这条断言是空转)
  ok("禁词检查器自证有效", banned.some((b) => "ai HTTP 401: jwt expired".includes(b)));
}

console.log("== 5) 两函数口径一致 (server.js 只用 hardBlockReason)");
{
  const cases = [
    { good: true, active: false },
    { good: true, active: true },
    { good: false, active: false },
    {},
  ];
  let mismatch = 0;
  for (const c of cases) {
    const a = g.shouldHardBlock(c);
    const b = g.hardBlockReason(c) !== null;
    if (a !== b) mismatch++;
  }
  eq("shouldHardBlock ≡ (hardBlockReason !== null)", mismatch, 0);
}

console.log("== 6) /api/embed 闸与主链同边界 (9/15 夜班对齐, 防回退到 !pa.active)");
{
  const fs2 = require("fs");
  const serverJs = fs2.readFileSync(path.join(__dirname, "..", "server", "wechatbot-ai", "src", "server.js"), "utf8");
  ok("embed 闸已改用 shouldHardBlock", serverJs.includes("licenseGate.shouldHardBlock(pa)"));
  eq("旧口径 !pa.active 已移除", serverJs.includes("!pa.active"), false);
  eq("旧 plan_inactive+403 组合已移除", serverJs.includes("plan_inactive"), false);
  eq("402+license_expired 响应在主链与 embed 两处", (serverJs.match(/status\(402\)\.json/g) || []).length >= 2, true);
}

console.log(`\nRESULT: ${pass} passed, ${fail} failed`);
process.exit(fail === 0 ? 0 : 1);
