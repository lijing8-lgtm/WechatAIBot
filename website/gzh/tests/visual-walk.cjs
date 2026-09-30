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
  if (u.pathname === "/wechatbot/auth/api/gzh/tenants") return done({ success: true, data: TENANTS });
  if (u.pathname === "/wechatbot/auth/api/gzh/industries") return done({ success: true, data: [{ industry: "canyin", name: "餐饮美食", entries: 120 }, { industry: "lingshou", name: "零售电商", entries: 96 }] });
  if (u.pathname === "/wechatbot/auth/api/gzh/kb") return done({ success: true, rows: KB, total: KB.length });
  if (u.pathname.endsWith("/kb/upsert")) return done({ success: true });
  if (u.pathname.endsWith("/kb/delete")) return done({ success: true, deleted: 1 });
  if (u.pathname.endsWith("/tenant/publish")) return done({ success: true, kb_version: 5 });
  if (u.pathname.endsWith("/tenant/save")) return done({ success: true, id: 2, code: "b2shop12" });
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

  console.log("console errors:", errors.length ? errors : "0");
  await b.close();
  srv.close();
  process.exit(errors.length ? 1 : 0);
})().catch((e) => { console.error("WALK CRASH:", e); process.exit(2); });
