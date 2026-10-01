/* 控制台第一性原理重构 · 本地桩 + 视觉走查截图 (2026-09-30) */
const http = require("http");
const fs = require("fs");
const p = require("puppeteer-core");

const HTML = fs.readFileSync("D:/minimax_backup/workspace/WechatAIBot-Rust/website/gzh/index.html");
const TENANTS = [
  { id: 2, code: "b2shop12", name: "某某小铺", original_id: "ww1234567890abcdef", kind: "qywx", status: 1, pending: false,
    industry: "canyin", kefu_picurl: "", config: { system_prompt: "你是「某某小铺」的客服小助主，主营烘焙点心，回复简短热情。", subscribe_text: "欢迎光临～想问什么直接发文字，回复「人工」转客服。", human_keys: ["人工", "转人工", "找老板"], industry: "canyin" },
    kb_count: 3, kb_version: 4, secret_set: true },
  { id: 1, code: "pend1ab", name: "新店待验证", original_id: "ww-pending-pend1ab", kind: "qywx", status: 1, pending: true, config: {}, kb_count: 0, kb_version: 1, secret_set: false },
  { id: 3, code: "gzh9x8y7", name: "公众号小号", original_id: "gh_ab12cd34ef56", kind: "gzh", status: 1, industry: "", config: {}, kb_count: 1, kb_version: 2, secret_set: false },
];
const KB = [
  { id: 11, q: "你们几点上班？", a: "9:00-18:00，周末不休。", keywords: "营业,时间", channels: "qywx", updated_at: "2026-09-30T02:11:00.000Z" },
  { id: 12, q: "怎么收费？", a: "基础版 ¥68/月，详情见官网定价页。", keywords: "", channels: "qywx", updated_at: "2026-09-30T03:20:00.000Z" },
  { id: 13, q: "支持退货吗？", a: "7 天无理由，定制商品除外。", keywords: "退货,退换", channels: "qywx", updated_at: "2026-09-29T09:00:00.000Z" },
];

const srv = http.createServer((req, res) => {
  const u = new URL(req.url, "http://x");
  const done = (obj) => { res.setHeader("Content-Type", "application/json"); res.end(JSON.stringify(obj)); };
  if (u.pathname === "/") { res.setHeader("Content-Type", "text/html; charset=utf-8"); res.end(HTML); return; }
  if (u.pathname === "/wechatbot/auth/api/auth/login") return done({ code: 0, token: "mock-token", message: "ok" });
  if (u.pathname === "/wechatbot/auth/api/auth/me") {
    /* 账户态可切换 (走查末尾拍「将到期」对照): SOON=true 时按剩 5 天出账 */
    if (globalThis.SOON) return done({ code: 0, data: { user: { Id: 1, PhoneOrEmail: "138****0000" }, account: { active: true, plan: "std_yearly", expires_at: new Date(Date.now() + 5 * 86400000).toISOString(), days_left: 5, status: "active" } } });
    return done({ code: 0, data: { user: { Id: 1, PhoneOrEmail: "138****0000" }, account: { active: true, plan: "std_yearly", expires_at: new Date(Date.now() + 231 * 86400000).toISOString(), days_left: 231, status: "active" } } });
  }
  if (u.pathname === "/wechatbot/auth/api/gzh/tenants") return done({ success: true, data: TENANTS });
  if (u.pathname === "/wechatbot/auth/api/gzh/industries") return done({ success: true, data: [{ industry: "canyin", name: "餐饮美食", entries: 120 }, { industry: "lingshou", name: "零售电商", entries: 96 }] });
  if (u.pathname === "/wechatbot/auth/api/gzh/kb") return done({ success: true, rows: KB, total: KB.length });
  if (u.pathname.endsWith("/kb/upsert")) return done({ success: true });
  if (u.pathname.endsWith("/kb/delete")) return done({ success: true, deleted: 1 });
  if (u.pathname.endsWith("/tenant/publish")) return done({ success: true, kb_version: 5 });
  if (u.pathname.endsWith("/tenant/save")) return done({ success: true, id: 2, code: "b2shop12" });
  /* 会员卡 (2026-10-01): payment 侧桩 — 价格/报价一律照真接口形状给 */
  if (u.pathname === "/wechatbot/payment/api/payment/plans") return done({ code: 0, data: { plans: [
    { id: "std_monthly", tier: "标准版", price: 68, days: 30, quota: "2,800 条/月" },
    { id: "std_quarterly", tier: "标准版", price: 168, days: 90, quota: "2,800 条/月" },
    { id: "std_yearly", tier: "标准版", price: 408, days: 365, quota: "2,800 条/月" },
    { id: "pro_monthly", tier: "专业版", price: 238, days: 30, quota: "12,000 条/月" },
    { id: "pro_quarterly", tier: "专业版", price: 588, days: 90, quota: "12,000 条/月" },
    { id: "pro_yearly", tier: "专业版", price: 1428, days: 365, quota: "12,000 条/月" },
    { id: "unl_monthly", tier: "无限版", price: 488, days: 30, quota: "不限量" },
    { id: "unl_yearly", tier: "无限版", price: 2980, days: 365, quota: "不限量" },
    { id: "pack700", tier: "加油包", price: 19.8, days: 30, quota: "+700 条" },
  ] } });
  if (u.pathname === "/wechatbot/payment/api/payment/quote") return done({ code: 0, data: { quote: { action: "renew", pay: 408, credit: 0, extendDays: 365, message: "原价¥408, 有效期顺延365天 (到期日基础上续, 一天不亏)" }, target: { id: "std_yearly", list_price: 408 }, current: { plan: "std_yearly", expires_at: new Date(Date.now() + 231 * 86400000).toISOString(), price_paid: 408 } } });
  if (u.pathname === "/wechatbot/payment/api/payment/create-order") return done({ code: 0, data: { trade_no: "WAI-VISUAL-1", pay_amount: 408, url_qrcode: "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='220' height='220'><rect width='220' height='220' fill='%23eef3f0'/><text x='110' y='115' font-size='13' text-anchor='middle' fill='%235a6070'>示例二维码</text></svg>", url: "https://x.hupijiao.com/pay/1", quote: { action: "renew", pay: 408, credit: 0, extendDays: 365, message: "顺延" } } });
  if (u.pathname.indexOf("/wechatbot/payment/api/payment/order/") === 0) return done({ code: 0, data: { order: { HupijiaoTradeNo: "WAI-VISUAL-1", Plan: "std_yearly", Amount: 408, Status: "PENDING" } } });
  if (u.pathname === "/wechatbot/payment/api/payment/orders") return done({ code: 0, data: { orders: [
    { Id: 2, HupijiaoTradeNo: "WAI-20260930-abc123", Plan: "std_yearly", Amount: 408, Status: "PAID", CreatedAt: Date.now() - 2 * 86400000 },
    { Id: 1, HupijiaoTradeNo: "WAI-20260915-def456", Plan: "std_monthly", Amount: 68, Status: "PAID", CreatedAt: Date.now() - 17 * 86400000 },
  ] } });
  done({ success: true });
});

(async () => {
  await new Promise((r) => srv.listen(8123, "127.0.0.1", r));
  const b = await p.launch({ executablePath: "C:/Program Files/Google/Chrome/Application/chrome.exe", headless: "new", args: ["--hide-scrollbars", "--disable-gpu"] });
  const pg = await b.newPage();
  const errors = [];
  pg.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
  pg.on("pageerror", (e) => errors.push("PAGEERROR " + e.message));
  await pg.setViewport({ width: 1024, height: 950 });
  await pg.setExtraHTTPHeaders({ "Accept-Language": "zh-CN" });
  // 预置登录态 + 一条脏标记(某某小铺 2 处未发布) → 直进控制台
  await pg.evaluateOnNewDocument(() => {
    localStorage.setItem("gzh_token", "mock-token");
    localStorage.setItem("gzh_kb_dirty", JSON.stringify({ "2": 2 }));
  });
  const shot = (n) => pg.screenshot({ path: "D:/tmp/shot/gzh2-" + n + ".png", fullPage: true }).then(() => console.log("shot", n));
  const clickByText = async (txt) => pg.evaluate((t) => {
    const els = [...document.querySelectorAll("button")];
    const b = els.find((x) => x.textContent.indexOf(t) >= 0 && x.offsetParent);
    if (b) { b.click(); return true; } return false;
  }, txt);

  await pg.goto("http://127.0.0.1:8123/", { waitUntil: "networkidle0" });
  await new Promise((r) => setTimeout(r, 600));
  await shot("s1-list");

  // 会员弹层 (2026-10-01 老板令: 套餐墙收进右上角「会员」chip) — 先开弹层再报价
  await pg.evaluate(() => { document.getElementById("btn-member").click(); });
  await new Promise((r) => setTimeout(r, 700));
  await shot("m0-member-open");
  await pg.evaluate(() => {
    const btns = [...document.querySelectorAll("#m-plans button")];
    const b = btns.find((x) => x.textContent.indexOf("¥408") >= 0);
    if (b) b.click();
  });
  await new Promise((r) => setTimeout(r, 700));
  await shot("m1-member-quote");
  // 去支付 → 支付弹窗 (PENDING 轮询, 3s 后会自动再探一次, 截图在首探前)
  await pg.evaluate(() => { document.getElementById("btn-m-buy").click(); });
  await new Promise((r) => setTimeout(r, 800));
  await shot("m2-pay-dialog");
  await pg.evaluate(() => { document.getElementById("pay-close").click(); });
  await pg.evaluate(() => { document.getElementById("btn-m-close").click(); });
  await new Promise((r) => setTimeout(r, 300));

  // 进工作区 (某某小铺)
  await pg.evaluate(() => {
    const cards = [...document.querySelectorAll(".tenant .tacts .btn-main")];
    const b = cards.find((x) => x.textContent.indexOf("进入工作台") >= 0);
    if (b) b.click();
  });
  await new Promise((r) => setTimeout(r, 600));
  await shot("s2-workspace-dirty");

  // 脏态清零对照: 点发布
  await pg.evaluate(() => { document.getElementById("btn-publish").click(); });
  await new Promise((r) => setTimeout(r, 600));
  await shot("s3-published");

  // 绑定表单: 企微第一步
  await pg.evaluate(() => document.getElementById("btn-new-tenant").click());
  await pg.evaluate(() => { const s = document.getElementById("f-kind"); s.value = "qywx"; s.dispatchEvent(new Event("change")); });
  await new Promise((r) => setTimeout(r, 400));
  await shot("s4-qy-step1");

  // 两段式第二步卡 (真表单流: 填名 → 保存)
  await pg.evaluate(() => { document.getElementById("btn-cancel-edit").click(); });
  await pg.evaluate(() => document.getElementById("btn-new-tenant").click());
  await pg.evaluate(() => {
    const s = document.getElementById("f-kind"); s.value = "qywx"; s.dispatchEvent(new Event("change"));
    document.getElementById("f-name").value = "演示新店";
  });
  await clickByText("生成回调配置");
  await new Promise((r) => setTimeout(r, 700));
  await shot("s5-qy-step2");

  // 编辑接入信息 + 凭据折叠区展开 (公众号租户切企微看凭据区: 用绑定租户编辑)
  await pg.evaluate(() => { document.getElementById("btn-s2-cancel").click(); });
  await pg.evaluate(() => { document.getElementById("btn-edit-tenant").click(); });
  await new Promise((r) => setTimeout(r, 300));
  await pg.evaluate(() => { const d = document.getElementById("f-cred"); d.open = true; });
  await new Promise((r) => setTimeout(r, 300));
  await shot("s6-edit-cred");

  // 移动端工作区
  await pg.setViewport({ width: 390, height: 844 });
  await new Promise((r) => setTimeout(r, 400));
  await shot("s7-mobile-workspace");

  // 移动端会员弹层 (套餐墙在手机上的可用性: 可滚动弹层, 不糊边不漏钮)
  await pg.evaluate(() => { document.getElementById("btn-member").click(); });
  await new Promise((r) => setTimeout(r, 700));
  await shot("s7b-mobile-member");
  await pg.evaluate(() => { document.getElementById("btn-m-close").click(); });
  await new Promise((r) => setTimeout(r, 200));

  // 将到期提醒条对照 (剩 5 天 → 琥珀 chip + 条上屏): 切账户态后重载
  globalThis.SOON = true;
  await pg.setViewport({ width: 1024, height: 950 });
  await pg.reload({ waitUntil: "networkidle0" });
  await new Promise((r) => setTimeout(r, 700));
  await shot("s8-member-soon");
  globalThis.SOON = false;

  console.log("console errors:", errors.length ? errors : "0");
  await b.close();
  srv.close();
  process.exit(errors.length ? 1 : 0);
})().catch((e) => { console.error("WALK CRASH:", e); process.exit(2); });
