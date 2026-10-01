"use strict";
/* 控制台第一性原理重构 E2E v5 (2026-09-30): 微 DOM 桩
 *   覆盖: 企微两段式(新/轮询/完成/恢复) + 公众号新建 + pending 行编辑载体修复(原 400 bug)
 *         + 调教卡拆分(saveTuning 只发 config, saveTenant 不摸调教字段)
 *         + 脏标记/发布状态条(改动→琥珀→发布清零) + 删除。 */
const fs = require("fs");
const html = fs.readFileSync("D:/minimax_backup/workspace/WechatAIBot-Rust/website/gzh/index.html", "utf8");
let js = html.match(/<script>([\s\S]*?)<\/script>/)[1];
const calls = [];

function makeNode(tag) {
  const n = {
    tagName: (tag || "div").toUpperCase(), children: [], _cls: new Set(),
    style: {}, dataset: {}, value: "", checked: false, _text: "", className: "",
    appendChild(c) { this.children.push(c); return c; },
    removeChild(c) { const i = this.children.indexOf(c); if (i >= 0) this.children.splice(i, 1); return c; },
    scrollIntoView() {}, click() { if (this.onclick) this.onclick(); },
    addEventListener(nm, h) { (this._h = this._h || {})[nm] = h; },
    fire(nm) { if (this._h && this._h[nm]) this._h[nm]({ key: "Enter" }); },
    focus() {}, onclick: null, placeholder: "", disabled: false, selected: false, open: false, colSpan: 0, type: "", readOnly: false, files: [],
  };
  n.classList = {
    /* 真 DOMTokenList 的 add/remove 是变参 — 桩必须同语义, 否则 remove("a","b") 只删一个=假红 */
    add: (...cs) => { cs.forEach((c) => n._cls.add(c)); },
    remove: (...cs) => { cs.forEach((c) => n._cls.delete(c)); }, contains: (c) => n._cls.has(c),
    toggle: (c, force) => { if (force === undefined) { n._cls.has(c) ? n._cls.delete(c) : n._cls.add(c); } else { force ? n._cls.add(c) : n._cls.delete(c); } return !!force; },
  };
  Object.defineProperty(n, "textContent", { get() { return n._text; }, set(v) { n._text = String(v); n.children = []; } });
  Object.defineProperty(n, "firstChild", { get() { return n.children[0] || null; } });
  return n;
}
const _els = {};
global.document = {
  _els,
  getElementById(id) { if (!_els[id]) { _els[id] = makeNode("div"); _els[id].id = id; } return _els[id]; },
  createElement(t) { return makeNode(t); },
  createTextNode(s) { const n = makeNode("#text"); n._text = String(s); return n; },
  addEventListener() {}, body: makeNode("body"),
};
const _ls = {};
global.localStorage = {
  getItem: (k) => (k in _ls ? _ls[k] : null),
  setItem: (k, v) => { _ls[k] = String(v); },
  removeItem: (k) => { delete _ls[k]; },
};
Object.defineProperty(globalThis, "navigator", { value: { clipboard: null }, configurable: true });
Object.defineProperty(globalThis, "location", { value: { reload() {}, hash: "", pathname: "/", search: "" }, configurable: true });
global.history = { replaceState() {} };
/* 文档解析: FileReader 桩 (读文件→base64 的 data URL), 内容固定 */
globalThis.FileReader = function () {
  this.readAsDataURL = () => { this.result = "data:application/vnd.ms-excel;base64,UEsDBBQ="; if (this.onload) this.onload(); };
};
_els["g-title"] = makeNode("h2"); _els["g-title"].children.push({ textContent: "接下来：" });

global.__tenants = [];
const stub = `
var req = async function (p, o) {
  calls.push({ p: p, o: o || {} });
  if (p === "/api/auth/me") return { user: { Id: 1 }, account: globalThis.__PAY_STUB.me.account };
  if (p === "/api/gzh/tenants") return globalThis.__tenants;
  if (p === "/api/gzh/industries") return [];
  if (p === "/api/gzh/kb") return { rows: [], total: 0 };
  if (p === "/api/gzh/kb/parse-doc") {
    if (globalThis.__docMode === "fail") { var e2 = new Error("解析知识文件需要 5 条额度, 当前余额不足 — 请在「会员与续费」购买套餐或加油包后重试"); throw e2; }
    return { entries: [{ q: "怎么收费", a: "标准版 68 元/月", keywords: "价格,收费" }, { q: "能退货吗", a: "7 天无理由", keywords: "退货" }], parsed: { chars: 120, kind: "xlsx", truncated: false }, deducted: 5 };
  }
  if (p.indexOf("/api/gzh/kb/") === 0) return { deleted: 1 };
  if (p.indexOf("/api/gzh/media?") === 0) return { media: globalThis.__mediaList || [], max: 10 };
  if (p === "/api/gzh/media/upload") { if (globalThis.__mediaMode === "fail") throw new Error("文件超过 3MB 上限"); return { success: true, filename: (o.body || {}).filename }; }
  if (p === "/api/gzh/media/delete") return { success: true, deleted: 1 };
  if (p === "/api/gzh/tenant/publish") return { success: true, kb_version: 5 };
  if (p === "/api/gzh/tenant/save") return { id: 77, code: "ab12cd34", callback_url: "https://dingdang.asia/wechatbot/gzh/callback/ab12cd34" };
  return { success: true };
};
`;
const EXPORTS = "openForm,saveTenant,showGuide,callbackUrl,genAes43,genToken32,renderTenants,isQy,isPending,s2Show,s2Poll,s2Done,resumePending,refreshWorkspaceBar,refreshPubBar,selectTenant,loadTenants,loadTuning,saveTuning,saveEntry,publishTenant,dirtyGet,csvPreview,csvImport,renderKb,loadKb,delTenant,loadMember,selectPlan,buySelected,payTick,renderMember,renderMemberChip,openMember,closeMember,loadOrders,parseDoc,importDocEntries,renderDocPreview,loadMedia,uploadMedia,renderMedia,isMediaTenant,buyablePreview,bootConsole,redeemTicket";

/* ── 会员卡 fetch 桩 (payReq 走 fetch(PAY_BASE+path); 页面在 new Function 里, fetch 从 global 解析) ── */
const PAY_CALLS = [];
let PAY_MODE = "ok";
const PAY_STUB = {
  me: { user: { Id: 1, PhoneOrEmail: "13800000000" }, account: { active: true, plan: "std_yearly", expires_at: new Date(Date.now() + 231 * 86400000).toISOString(), days_left: 231, status: "active" } },
  plans: { plans: [
    { id: "std_monthly", tier: "标准版", price: 68, days: 30, quota: "2,800 条/月" },
    { id: "std_quarterly", tier: "标准版", price: 168, days: 90, quota: "2,800 条/月" },
    { id: "std_yearly", tier: "标准版", price: 408, days: 365, quota: "2,800 条/月" },
    { id: "pro_monthly", tier: "专业版", price: 238, days: 30, quota: "12,000 条/月" },
    { id: "pack700", tier: "加油包", price: 19.8, days: 30, quota: "+700 条" },
  ] },
  quote: { quote: { action: "renew", pay: 408, credit: 0, extendDays: 365, message: "原价¥408, 有效期顺延365天 (到期日基础上续, 一天不亏)" } },
  packQuote: { quote: { action: "pack", pay: 19.8, credit: 0, extendDays: 0, message: "加油包 +700 条 · 原价直购 ¥19.8，不动套餐到期时间" } },
  order: { order: { HupijiaoTradeNo: "WAI-TEST-1", Plan: "std_yearly", Amount: 408, Status: "PENDING" } },
  create: { trade_no: "WAI-TEST-1", pay_amount: 408, url_qrcode: "data:image/png;base64,AAAA", url: "https://x.hupijiao.com/pay/1", quote: { action: "renew", pay: 408, credit: 0, extendDays: 365, message: "顺延" } },
  orders: { orders: [{ Id: 1, HupijiaoTradeNo: "WAI-TEST-0", Plan: "std_yearly", Amount: 408, Status: "PAID", CreatedAt: Date.now() - 86400000 }] },
};
globalThis.fetch = async function (url, opts) {
  PAY_CALLS.push({ url: String(url), opts: opts || {} });
  const path = String(url);
  const mk = (body) => ({ ok: true, status: 200, json: async () => body });
  if (path.endsWith("/plans")) return mk({ code: 0, data: PAY_STUB.plans });
  if (path.indexOf("/quote?plan=") >= 0) {
    if (path.indexOf("pack700") >= 0) return mk({ code: 0, data: PAY_STUB.packQuote });
    if (PAY_MODE === "reject") return mk({ code: 0, data: { quote: { action: "reject", pay: 0, credit: 0, message: "不可降级 — 当前专业版订阅原样保留, 到期后可再购" } } });
    return mk({ code: 0, data: PAY_STUB.quote });
  }
  if (path.endsWith("/create-order")) return mk({ code: 0, data: PAY_STUB.create });
  if (path.indexOf("/order/") >= 0) {
    if (PAY_MODE === "paid") return mk({ code: 0, data: { order: Object.assign({}, PAY_STUB.order.order, { Status: "PAID" }) } });
    return mk({ code: 0, data: PAY_STUB.order });
  }
  if (path.endsWith("/orders")) return mk({ code: 0, data: PAY_STUB.orders });
  if (path.indexOf("/web-ticket/redeem") >= 0) {
    if (globalThis.__ticketMode === "expired") return { ok: false, status: 401, json: async () => ({ success: false, error: "跳转已过期，请回软件重新打开" }) };
    if (globalThis.__ticketMode === "netfail") throw new Error("ECONNREFUSED");
    return mk({ success: true, token: "tk-" + JSON.parse((opts || {}).body || "{}").ticket.slice(0, 8) });
  }
  return mk({ code: 0, data: {} });
};
globalThis.__PAY_STUB = PAY_STUB;
globalThis.__setPayMode = (m) => { PAY_MODE = m; };
js = js.replace("bootConsole();", "bootConsole();\nreturn {" + EXPORTS + ", setTenants: function (v) { tenants = v; }, setCurrentId: function (v) { currentId = v; }, setToken: function (v) { token = v; } };");
const api = new Function("calls", '"use strict";' + stub + js)(calls);
const g = global.document._els;
let fail = 0;
const ok = (cond, msg) => { console.log(cond ? "PASS " + msg : "FAIL " + msg); if (!cond) fail++; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

(async function () {
  /* ── A. 企微两段式 ── */
  await api.loadTenants();
  g["f-kind"].value = "qywx";
  api.openForm("new", null);
  ok(g["f-oid-field"].classList.contains("hide"), "A1 企微第一步隐藏企业ID栏");
  ok(g["f-token-field"].classList.contains("hide") && g["f-cred"].classList.contains("hide"), "A2 企微第一步只露名称 (Token/凭据全隐藏)");
  ok(/^[a-z0-9]{32}$/.test(g["f-token"].value) && /^[A-Za-z0-9]{43}$/.test(g["f-aeskey"].value), "A3 Token/AESKey 隐藏载体已自动生成");
  ok(g["btn-save"].textContent.indexOf("生成回调配置") >= 0, "A4 按钮=生成回调配置");

  g["f-name"].value = "某某客服";
  calls.length = 0;
  await api.saveTenant();
  const save1 = calls.find((c) => c.p === "/api/gzh/tenant/save").o.body;
  ok(save1.original_id === "" && save1.kind === "qywx" && save1.qy_aes_key.length === 43 && !("appsecret" in save1) && !("config" in save1),
    "A5 第一步载荷: original_id 空/kind/AESKey43/无 secret/无 config");
  ok(!g["s2-card"].classList.contains("hide"), "A6 第二步卡已展示");
  ok(g["s2-url"].value === "https://dingdang.asia/wechatbot/gzh/qy/callback/ab12cd34", "A7 回调 URL 由 code 拼");
  ok(g["s2-token"].value.length === 32 && g["s2-aes"].value.length === 43, "A8 第二步展示 Token/AESKey 可复制");
  ok(g["s2-secret-field"].classList.contains("hide") && g["btn-s2-done"].classList.contains("hide"), "A9 未验证前 Secret 栏与完成钮隐藏");

  global.__tenants = [{ id: 77, code: "ab12cd34", name: "某某客服", original_id: "ww-pending-ab12cd34", kind: "qywx", status: 1, pending: true, config: {}, secret_set: false }];
  api.s2Poll(); await sleep(30);
  ok(g["s2-secret-field"].classList.contains("hide"), "A10 pending 期间仍锁定");
  global.__tenants = [{ id: 77, code: "ab12cd34", name: "某某客服", original_id: "ww1a2b3c4d5e6f7g8", kind: "qywx", status: 1, pending: false, config: {}, secret_set: false }];
  api.s2Poll(); await sleep(30);
  ok(!g["s2-secret-field"].classList.contains("hide") && !g["btn-s2-done"].classList.contains("hide"), "A11 校验通过 → 解锁");
  ok(g["s2-status-txt"].textContent.indexOf("ww1a2b3c4d5e6f7g8") >= 0, "A12 状态显示自动识别的企业ID");

  g["s2-secret"].value = "SECRETval123456";
  calls.length = 0;
  await api.s2Done();
  const save2 = calls.find((c) => c.p === "/api/gzh/tenant/save").o.body;
  ok(save2.id === 77 && save2.appsecret === "SECRETval123456", "A13 完成绑定: id + appsecret");
  ok(!("msg_token" in save2) && !("qy_aes_key" in save2) && !("config" in save2) && !("kind" in save2), "A14 完成绑定: 不回发 token/aes/config/kind");

  api.resumePending({ id: 77, code: "ab12cd34", name: "某某客服", original_id: "ww-pending-ab12cd34", kind: "qywx", config: {} });
  ok(g["s2-token"].value === "" && g["s2-aes"].value === "" && !g["btn-s2-done"].classList.contains("hide"), "A15 恢复: crypto 留空 + 完成钮可用");
  g["s2-secret"].value = "SECRETval123456";
  calls.length = 0;
  await api.s2Done();
  const save3 = calls.find((c) => c.p === "/api/gzh/tenant/save").o.body;
  ok(!("config" in save3) && !("msg_token" in save3) && !("qy_aes_key" in save3), "A16 恢复路径: 不覆盖云端任何值");

  /* ── B. 公众号新建: Token 可见, 不发 config ── */
  g["f-kind"].value = "gzh";
  api.openForm("new", null);
  ok(!g["f-token-field"].classList.contains("hide") && g["f-cred"].classList.contains("hide"), "B1 公众号新建: Token 可见/凭据区隐藏");
  g["f-name"].value = "某号"; g["f-oid"].value = "gh_abc123";
  calls.length = 0;
  await api.saveTenant();
  const save4 = calls.find((c) => c.p === "/api/gzh/tenant/save").o.body;
  ok(save4.original_id === "gh_abc123" && save4.msg_token.length === 32 && !("config" in save4) && !("kind" in save4) && !("qy_aes_key" in save4),
    "B2 公众号新建载荷: oid/token/无 config/无 kind");

  /* ── C. pending 行编辑载体修复 (原 400 bug: 曾回传空 original_id) ── */
  api.openForm("edit", { id: 77, name: "某某客服", original_id: "ww-pending-ab12cd34", kind: "qywx", status: 1, pending: true, config: {}, secret_set: false });
  ok(!g["f-cred"].classList.contains("hide"), "C1 企微编辑: 凭据折叠区可见");
  ok(g["f-oid"].value === "ww-pending-ab12cd34", "C2 载体: original_id 原样回传含占位串");
  g["f-name"].value = "改名不改凭据";
  calls.length = 0;
  await api.saveTenant();
  const save5 = calls.find((c) => c.p === "/api/gzh/tenant/save").o.body;
  ok(save5.id === 77 && save5.original_id === "ww-pending-ab12cd34" && save5.name === "改名不改凭据", "C3 pending 改名: 载体原样回传 (auth 400 根治)");
  ok(!("msg_token" in save5) && !("qy_aes_key" in save5) && !("appsecret" in save5) && !("config" in save5), "C4 编辑不碰凭据/config (空=保留)");

  /* ── D. 调教卡: 拆分后只发 config ── */
  global.__tenants = [
    { id: 2, code: "b2", name: "已绑定", original_id: "ww1234567890abcdef", kind: "qywx", status: 1, pending: false, config: { system_prompt: "旧人设", human_keys: ["人工"], subscribe_text: "欢迎", kefu_picurl: "", industry: "" }, kb_count: 3, kb_version: 4, secret_set: true },
  ];
  api.setTenants(global.__tenants);
  api.setCurrentId(null);
  api.selectTenant(2);
  ok(g["c-prompt"].value === "旧人设" && g["c-human"].value === "人工" && g["c-subscribe"].value === "欢迎", "D1 调教卡灌值");
  ok(g["c-picurl-field"].classList.contains("hide"), "D2 企微隐藏二维码字段");
  ok(g["w-name"].textContent.indexOf("企业微信客服 · 已绑定") === 0, "D3 工作区标题");
  g["c-prompt"].value = "新人设";
  calls.length = 0;
  await api.saveTuning();
  const save6 = calls.find((c) => c.p === "/api/gzh/tenant/save").o.body;
  ok(save6.id === 2 && save6.config && save6.config.system_prompt === "新人设" && save6.config.subscribe_text === "欢迎", "D4 调教保存: config 更新+未编辑键保留");
  ok(!("msg_token" in save6) && !("qy_aes_key" in save6) && !("appsecret" in save6), "D5 调教保存不碰凭据");
  ok(save6.original_id === "ww1234567890abcdef", "D6 调教保存带 original_id 载体");

  /* ── E. 脏标记 + 发布状态条 ── */
  api.refreshPubBar();
  ok(g["pub-txt"].textContent.indexOf("v4") >= 0 && g["pub-txt"].textContent.indexOf("未发布") < 0, "E1 干净态: 线上版本可见");
  calls.length = 0;
  await api.saveEntry(null, "怎么退货?", "7天无理由", "退货");
  const up = calls.find((c) => c.p === "/api/gzh/kb/upsert");
  ok(up && up.o.body.entries[0].channels === "qywx", "E2 条目自动打渠道标");
  ok(api.dirtyGet(2) === 1, "E3 改动后脏计数=1");
  api.refreshPubBar();
  ok(g["pub-txt"].textContent.indexOf("有 1 处") >= 0 && g["pub-bar"].classList.contains("dirty"), "E4 状态条转琥珀");
  api.renderTenants();
  let txt = [];
  g["tenant-list"].children.forEach((c) => { (function w(n) { if (n._text) txt.push(n._text); (n.children || []).forEach(w); })(c); });
  ok(txt.join(" ").includes("未发布 1 处"), "E5 卡片出现未发布徽标");
  global.__tenants = [{ id: 2, code: "b2", name: "已绑定", original_id: "ww1234567890abcdef", kind: "qywx", status: 1, pending: false, config: {}, kb_count: 4, kb_version: 4 }];
  global.__tenants[0].kb_version = 5; api.setTenants(global.__tenants); api.setCurrentId(2);
  calls.length = 0;
  await api.publishTenant();
  const pub = calls.find((c) => c.p === "/api/gzh/tenant/publish");
  ok(pub && pub.o.body.id === 2, "E6 发布载荷 id");
  ok(api.dirtyGet(2) === 0, "E7 发布后脏计数清零");
  ok(g["pub-txt"].textContent.indexOf("v5") >= 0, "E8 状态条回干净态并显示新版本 v5");

  /* ── F. 列表形态与删除 ── */
  global.__tenants = [
    { id: 1, code: "p1", name: "待验证", original_id: "ww-pending-p1", kind: "qywx", status: 1, pending: true, config: {}, kb_count: 0, kb_version: 1 },
    { id: 3, code: "g3", name: "公众号", original_id: "gh_abc123", kind: "gzh", status: 1, config: {}, kb_count: 0, kb_version: 1 },
  ]; api.setTenants(global.__tenants);
  api.renderTenants();
  txt = [];
  g["tenant-list"].children.forEach((c) => { (function w(n) { if (n._text) txt.push(n._text); (n.children || []).forEach(w); })(c); });
 const j = txt.join(" ");
  ok(j.includes("待企微验证") && j.includes("继续配置") && j.includes("进入工作台"), "F1 pending 卡: 继续配置+仍可进工作台");
  ok(j.includes("三步引导") && j.includes("删除"), "F2 公众号卡: 引导+删除");
  ok(api.isPending({ original_id: "ww-pending-xyz" }) === true && api.isPending({ original_id: "ww1234567890ab" }) === false, "F3 isPending 前缀兜底");
  calls.length = 0;
  api.delTenant({ id: 3, name: "公众号", kb_count: 2 });
  g["confirm-yes"].click();
  await sleep(30);
  const del = calls.find((c) => c.p === "/api/gzh/tenant/delete");
  ok(del && del.o.body.id === 3, "F4 删除走确认弹窗");

  /* ── G. 知识库空态文案 ── */
  api.setCurrentId(1); api.renderKb();
  let kbTxt = [];
  g["kb-body"].children.forEach((c) => { (function w(n) { if (n._text) kbTxt.push(n._text); (n.children || []).forEach(w); })(c); });
  const k = kbTxt.join(" ");
  ok(k.includes("知识库还是空的") && k.includes("发布"), "G1 空态文案含发布指引");

  /* ── H. 会员卡与续费 (2026-10-01) ── */
  await api.loadMember();
  let mTxt = [];
  g["m-status"].children.forEach((c) => { (function w(n) { if (n._text) mTxt.push(n._text); (n.children || []).forEach(w); })(c); });
  ok(mTxt.join(" ").includes("标准版") && mTxt.join(" ").includes("231"), "H1 会员状态: 套餐名+剩余天数");
  mTxt = [];
  g["m-plans"].children.forEach((c) => { (function w(n) { if (n._text) mTxt.push(n._text); (n.children || []).forEach(w); })(c); });
  const mj = mTxt.join(" ");
  ok(mj.includes("标准版") && mj.includes("专业版") && mj.includes("加油包"), "H2 套餐按档分行");
  ok(mj.includes("¥408") && mj.includes("¥19.8"), "H3 价格来自接口 (未写死)");

  // 选一个周期 → 报价 (报价金额取自服务端)
  await api.selectPlan("std_yearly");
  ok(!g["m-quote-box"].classList.contains("hide"), "H4 报价框弹出");
  ok(g["m-quote-pay"].textContent.indexOf("实付 ¥408") >= 0, "H5 报价显示服务端实付金额: " + g["m-quote-pay"].textContent);
  ok(g["m-quote-msg"].textContent.indexOf("顺延") >= 0, "H6 报价文案来自服务端 message");

  // 下单 → 支付弹窗 + 轮询 pending 不动作
  api.setToken("mock-token");
  PAY_CALLS.length = 0;
  await api.buySelected();
  ok(!g["pay-mask"].classList.contains("hide"), "H7 支付弹窗打开");
  ok(g["pay-qr"].src === "data:image/png;base64,AAAA", "H8 二维码=服务端 data URL 直用");
  ok(g["pay-h5"].href === "https://x.hupijiao.com/pay/1", "H9 H5 跳转链接同屏");
  ok(g["pay-amt"].textContent.indexOf("¥408") >= 0, "H10 弹窗金额=pay_amount");
  const co = PAY_CALLS.find((c) => c.url.endsWith("/create-order"));
  ok(co && JSON.parse(co.opts.body).plan === "std_yearly" && co.opts.headers.Authorization === "Bearer mock-token", "H11 下单载荷 + Bearer 复用 gzh_token");
  await api.payTick("WAI-TEST-1", 0);
  ok(g["pay-status"].textContent.indexOf("等待支付中") >= 0, "H12 PENDING 不误报成功");

  // 付成 → 状态翻转 + 重拉会员
  globalThis.__setPayMode("paid");
  PAY_CALLS.length = 0;
  await api.payTick("WAI-TEST-1", 0);
  ok(g["pay-status"].textContent.indexOf("支付成功") >= 0, "H13 PAID → 弹窗状态翻转");
  await sleep(1000); // 等 900ms 后关窗+loadMember
  ok(g["pay-mask"].classList.contains("hide"), "H14 成功后自动关弹窗");
  ok(PAY_CALLS.some((c) => c.url.endsWith("/plans")), "H15 成功后重拉会员状态");
  globalThis.__setPayMode("ok");

  // 拒单套餐: 按钮**永不消失**(老板实测「点了没支付按钮」→ 旧版 display:none 被当成系统坏了) →
  //   禁用 + 文案说原因 + 指路可买档位
  globalThis.__setPayMode("reject");
  await api.selectPlan("std_monthly");
  ok(g["btn-m-buy"].style.display !== "none" && g["btn-m-buy"].disabled && g["btn-m-buy"].textContent.indexOf("暂不可购买") >= 0,
    "H16 拒单: 按钮保留但禁用+改文案 (绝不 display:none)");
  ok(g["m-quote-msg"].textContent.indexOf("不可降级") >= 0 && g["m-quote-msg"].textContent.indexOf("你当前是") >= 0,
    "H16b 拒单: 原因+当前档位指路文案: " + g["m-quote-msg"].textContent.slice(0, 80));
  PAY_CALLS.length = 0;
  await api.buySelected();
  ok(!PAY_CALLS.some((c) => c.url.endsWith("/create-order")), "H17 拒单时去支付不发请求");
  globalThis.__setPayMode("ok");

  // 加油包: 加量包原价直购 + 文案说明不动到期时间 (年卡客户加量场景)
  await api.selectPlan("pack700");
  ok(g["m-quote-pay"].textContent.indexOf("实付 ¥19.8") >= 0 && g["m-quote-msg"].textContent.indexOf("不动套餐到期时间") >= 0, "H19 加油包: 原价直购+不提顺延");
  ok(!g["btn-m-buy"].disabled && g["btn-m-buy"].style.display !== "none" && g["btn-m-buy"].textContent === "去支付", "H20 加油包可下单");
  // 前端预判灰化 (不改变可点击, 只是视觉提示; 权威判据仍是服务端报价)
  ok(api.buyablePreview("pack700") === true, "H21a 加油包预判可买");
  ok(api.buyablePreview("std_monthly") === false, "H21b 持年卡时标月版预判不可买 (灰化提示)");

  // 订单列表
  await api.loadOrders();
  let oTxt = [];
  g["m-orders"].children.forEach((c) => { (function w(n) { if (n._text) oTxt.push(n._text); (n.children || []).forEach(w); })(c); });
  ok(oTxt.join(" ").includes("已支付") && oTxt.join(" ").includes("¥408"), "H18 订单列表: 状态+金额");

  /* ── K. 会员入口重排 (2026-10-01 老板令: 套餐墙不占首屏, 收进右上角「会员」) ── */
  // 1) 套餐墙整体不在首屏静态骨架里 — m-plans 已移进 #m-mask 弹层
  const htmlSrc = require("fs").readFileSync("D:/minimax_backup/workspace/WechatAIBot-Rust/website/gzh/index.html", "utf8");
  const maskIdx = htmlSrc.indexOf('id="m-mask"');
  const plansIdx = htmlSrc.indexOf('id="m-plans"');
  ok(maskIdx >= 0 && plansIdx > maskIdx, "K1 套餐墙收进会员弹层 (m-plans 在 m-mask 内)");
  ok(htmlSrc.indexOf('id="m-card"') < 0, "K2 首屏不再有会员大卡 (m-card 已移除)");

  // 2) chip 常态: 生效中年卡 → 显示「会员 · 剩 N 天」, 不挂提醒条
  globalThis.__PAY_STUB.me.account = { active: true, plan: "std_yearly", expires_at: new Date(Date.now() + 231 * 86400000).toISOString(), days_left: 231, status: "active" };
  await api.loadMember();
  ok(g["btn-member-txt"].textContent.indexOf("剩 231 天") >= 0, "K3 chip 常态显示剩余天数: " + g["btn-member-txt"].textContent);
  ok(g["m-alert"].classList.contains("hide") && !g["btn-member"].classList.contains("warn") && !g["btn-member"].classList.contains("bad"),
    "K4 常态不挂提醒条 (不打扰)");

  // 3) ≤7 天到期 → 琥珀 chip + 提醒条上屏 (续费窗口提示)
  globalThis.__PAY_STUB.me.account = { active: true, plan: "std_yearly", expires_at: new Date(Date.now() + 5 * 86400000).toISOString(), days_left: 5, status: "active" };
  await api.loadMember();
  ok(g["btn-member"].classList.contains("warn") && !g["m-alert"].classList.contains("hide"), "K5 ≤7 天: chip 转琥珀+提醒条出现");
  ok(g["m-alert-txt"].textContent.indexOf("5 天") >= 0, "K6 提醒条写明剩余天数");
  ok(g["m-alert"].classList.contains("bad") === false, "K7 将到期=琥珀非红 (还没断)");

  // 4) 已到期 → 红 chip + 红条 (AI 已停, 必须醒目)
  globalThis.__PAY_STUB.me.account = { active: false, plan: "std_yearly", expires_at: new Date(Date.now() - 86400000).toISOString(), days_left: 0, status: "expired" };
  await api.loadMember();
  ok(g["btn-member"].classList.contains("bad") && g["m-alert"].classList.contains("bad"), "K8 已到期: chip/条双红");
  ok(g["m-alert-txt"].textContent.indexOf("暂停") >= 0, "K9 到期条写明 AI 已暂停");

  // 5) 未开通 → 引导开通
  globalThis.__PAY_STUB.me.account = { active: false, plan: null, expires_at: null, status: "none" };
  await api.loadMember();
  ok(g["btn-member-txt"].textContent.indexOf("未开通") >= 0 && g["m-alert-txt"].textContent.indexOf("先开通") >= 0, "K10 未开通: 引导开通文案");

  // 6) 状态加载失败 → 中性 chip, 不挂条 (不拿网络故障吓人)
  globalThis.__PAY_STUB.me.account = null;   // account=null → mAccount=null
  await api.loadMember();
  ok(g["btn-member-txt"].textContent === "会员" && g["m-alert"].classList.contains("hide") && !g["btn-member"].classList.contains("bad"),
    "K11 加载失败: 中性 chip 不挂条");

  // 6b) 无限年卡 (到 2125, 剩几万天) → 显示「长期有效」, 不显示荒唐天数
  globalThis.__PAY_STUB.me.account = { active: true, plan: "unl_yearly", expires_at: "2125-01-01T00:00:00.000Z", days_left: 37000, status: "active" };
  await api.loadMember();
  ok(g["btn-member-txt"].textContent.indexOf("长期有效") >= 0 && g["btn-member-txt"].textContent.indexOf("37000") < 0,
    "K11b 长期套餐: 显示「长期有效」而非 37000 天");

  // 6c) 查询抖动 (status=unknown, active=false 但非真到期) → 中性显示不报红
  globalThis.__PAY_STUB.me.account = { active: false, status: "unknown", reason: "query_failed" };
  await api.loadMember();
  ok(g["btn-member-txt"].textContent === "会员" && !g["btn-member"].classList.contains("bad") && g["m-alert"].classList.contains("hide"),
    "K11c 服务端查库抖动: 中性 chip 不误报到期");

  // 7) 弹层开合 + 打开即刷新
  globalThis.__PAY_STUB.me.account = { active: true, plan: "std_yearly", expires_at: new Date(Date.now() + 231 * 86400000).toISOString(), days_left: 231, status: "active" };
  api.openMember();
  ok(!g["m-mask"].classList.contains("hide"), "K12 点会员打开弹层");
  await sleep(30);                                  // 等 openMember 内的 loadMember
  ok(g["m-status"].children.length > 0, "K13 打开即刷新会员状态");
  api.selectPlan("std_yearly"); await sleep(20);
  api.closeMember();
  ok(g["m-mask"].classList.contains("hide") && g["m-quote-box"].classList.contains("hide"), "K14 关闭弹层并复位报价选择");

  /* ── I. 上传文档学习 (2026-10-01 对齐桌面端) ── */
  // 准备好工作区: 选中企微租户 2 (调教用例里已 setTenants)
  global.__tenants = [{ id: 2, code: "b2", name: "已绑定", original_id: "ww1234567890abcdef", kind: "qywx", status: 1, pending: false, config: {}, kb_count: 0, kb_version: 4 }];
  api.setTenants(global.__tenants);
  api.setCurrentId(2);
  // 选好文件 (桩 input: files 数组 + size)
  document.getElementById("doc-file").files = [{ name: "价目表.xlsx", size: 1024 }];

  calls.length = 0;
  await api.parseDoc();
  const pd = calls.find((c) => c.p === "/api/gzh/kb/parse-doc");
  ok(pd && pd.o.body.tenant_id === 2 && pd.o.body.filename === "价目表.xlsx" && pd.o.body.content_b64 === "UEsDBBQ=", "I1 解析请求: 租户+文件名+base64 载荷");
  ok(document.getElementById("doc-info").textContent.indexOf("本次已扣 5 条") >= 0, "I2 结果区显式回显扣 5 条: " + document.getElementById("doc-info").textContent);
  ok(!g["doc-preview"].classList.contains("hide"), "I3 预览区展开");
  ok(g["btn-doc-import"].textContent.indexOf("2 条") >= 0, "I4 导入钮显示勾选条数");

  // 取消勾选一条 → 按钮数变化
  const rowCb = (function find(n) { if (n.type === "checkbox") return n; for (const c of n.children || []) { const r = find(c); if (r) return r; } return null; })(g["doc-rows"]);
  ok(!!rowCb, "I5 预览行有勾选框");
  rowCb.checked = false; rowCb._h.change();
  ok(g["btn-doc-import"].textContent.indexOf("1 条") >= 0, "I6 取消勾选后剩 1 条");

  // 入库: 走既有 kb/upsert, 渠道随租户类型
  calls.length = 0;
  await api.importDocEntries();
  const up2 = calls.find((c) => c.p === "/api/gzh/kb/upsert");
  ok(up2 && up2.o.body.entries.length === 1 && up2.o.body.entries[0].q === "能退货吗" && up2.o.body.entries[0].channels === "qywx", "I7 入库: 只提交勾选行(第一条已取消)+打企微渠道标: " + JSON.stringify(up2 && up2.o.body.entries));
  ok(g["doc-preview"].classList.contains("hide"), "I8 入库后预览收起");

  // 失败路径: 额度不足 → 文案上屏 + 不扣提示
  globalThis.__docMode = "fail";
  document.getElementById("doc-file").files = [{ name: "大表.xlsx", size: 2048 }];
  calls.length = 0;
  await api.parseDoc();
  ok(document.getElementById("doc-err").textContent.indexOf("5 条额度") >= 0, "I9 额度不足文案上屏: " + document.getElementById("doc-err").textContent);
  ok(document.getElementById("doc-info").textContent.indexOf("不扣额度") >= 0, "I10 失败提示不扣额度");
  globalThis.__docMode = "ok";

  // 超大文件前置拦截 (不耗额度)
  document.getElementById("doc-file").files = [{ name: "huge.xlsx", size: 4 * 1024 * 1024 }];
  calls.length = 0;
  await api.parseDoc();
  ok(calls.filter((c) => c.p === "/api/gzh/kb/parse-doc").length === 0 && document.getElementById("doc-err").textContent.indexOf("3MB") >= 0, "I11 超大文件本地拦截, 不发请求");

  /* ── J. 发送素材 (2026-10-01, 仅企微) ── */
  global.__tenants = [{ id: 2, code: "b2", name: "已绑定", original_id: "ww1234567890abcdef", kind: "qywx", status: 1, pending: false, config: {}, kb_count: 0, kb_version: 4 }];
  api.setTenants(global.__tenants); api.setCurrentId(2);
  globalThis.__mediaList = [{ id: 501, filename: "报价单.pdf", kind: "file", kb_q: "问价格时发", size_bytes: 2048, created_at: new Date().toISOString() }];
  await api.loadMedia();
  ok(!document.getElementById("media-box").classList.contains("hide"), "J1 企微租户显示素材卡");
  let jTxt = [];
  document.getElementById("media-list").children.forEach((c) => { (function w(n) { if (n._text) jTxt.push(n._text); (n.children || []).forEach(w); })(c); });
  ok(jTxt.join(" ").includes("报价单.pdf") && jTxt.join(" ").includes("问价格时发") && jTxt.join(" ").includes("2KB"), "J2 素材行: 文件名+场景+大小");

  // 上传: 字段齐 + 成功后清空输入
  document.getElementById("media-file").files = [{ name: "门店照.jpg", size: 1024 }];
  document.getElementById("media-kbq").value = "客户要门店实拍时发";
  calls.length = 0;
  await api.uploadMedia();
  const mu = calls.find((c) => c.p === "/api/gzh/media/upload");
  ok(mu && mu.o.body.tenant_id === 2 && mu.o.body.filename === "门店照.jpg" && mu.o.body.kb_q === "客户要门店实拍时发" && mu.o.body.content_b64 === "UEsDBBQ=", "J3 上传载荷: 租户/文件名/场景/base64");
  ok(document.getElementById("media-file").value === "" && document.getElementById("media-kbq").value === "", "J4 上传后清空输入");

  // 超大文件本地拦截 (不耗上传)
  document.getElementById("media-file").files = [{ name: "huge.pdf", size: 4 * 1024 * 1024 }];
  calls.length = 0;
  await api.uploadMedia();
  ok(calls.filter((c) => c.p === "/api/gzh/media/upload").length === 0 && document.getElementById("media-err").textContent.indexOf("3MB") >= 0, "J5 超 3MB 本地拦截, 不发请求");

  // 服务端拒 (个数闸/类型) 文案上屏
  globalThis.__mediaMode = "fail";
  document.getElementById("media-file").files = [{ name: "x.pdf", size: 1024 }];
  await api.uploadMedia();
  ok(document.getElementById("media-err").textContent.indexOf("3MB 上限") >= 0, "J6 服务端错误文案上屏");
  globalThis.__mediaMode = "ok";

  // 公众号租户: 卡片隐藏
  global.__tenants = [{ id: 3, code: "g3", name: "公众号", original_id: "gh_abc123", kind: "gzh", status: 1, config: {} }];
  api.setTenants(global.__tenants); api.setCurrentId(3);
  await api.loadMedia();
  ok(document.getElementById("media-box").classList.contains("hide"), "J7 公众号租户隐藏素材卡 (微信客服通道专属)");
  ok(api.isMediaTenant({ kind: "qywx" }) === true && api.isMediaTenant({ kind: "gzh" }) === false, "J8 isMediaTenant 判据");

  /* ── L. 免登录跳转 (2026-10-01): #t= 一次性票兑换换正式 JWT ── */
  localStorage.removeItem("gzh_token"); api.setToken("");
  globalThis.location.hash = "";
  globalThis.__ticketMode = "ok";
  PAY_CALLS.length = 0;
  await api.bootConsole();
  ok(!PAY_CALLS.some((c) => c.url.indexOf("/web-ticket/redeem") >= 0), "L1 无 #t= 不发兑换请求");

  // 过期票 + 本地无登录态 → 登录页红字提示回软件重开 (enter 不运行: loadTenants 不发)
  globalThis.location.hash = "#t=" + "b".repeat(64);
  globalThis.__ticketMode = "expired";
  calls.length = 0;
  await api.bootConsole();
  ok(!calls.some((c) => c.p === "/api/gzh/tenants") && document.getElementById("login-err").textContent.indexOf("跳转已过期") >= 0,
    "L2 过期票+无登录态: 留在登录页并提示回软件重开: " + document.getElementById("login-err").textContent);

  // 过期票 + 本地已有登录态 → 照常进控制台 + toast 一句 (不把人挡在门外)
  api.setToken("mock-token"); localStorage.setItem("gzh_token", "mock-token");
  await api.bootConsole();
  ok(!document.getElementById("v-main").classList.contains("hide") && document.getElementById("toast").textContent.indexOf("跳转已过期") >= 0,
    "L3 票废但有本地登录态: 照常进控制台+toast");

  // 好票 → 兑换成功: 请求带票 / token 落地 localStorage / 进控制台
  globalThis.location.hash = "#t=" + "c".repeat(64);
  globalThis.__ticketMode = "ok";
  PAY_CALLS.length = 0;
  await api.bootConsole();
  const rd = PAY_CALLS.find((c) => c.url.indexOf("/web-ticket/redeem") >= 0);
  ok(!!rd && JSON.parse(rd.opts.body).ticket === "c".repeat(64), "L4 兑换请求带 64hex 票");
  ok(localStorage.getItem("gzh_token") === "tk-cccccccc" && !document.getElementById("v-main").classList.contains("hide"),
    "L5 兑换成功: token 写入 localStorage + 进控制台: " + localStorage.getItem("gzh_token"));

  // 坏格式票 (非 64hex) → 不发请求, 直接判无效
  globalThis.location.hash = "#t=short";
  PAY_CALLS.length = 0;
  localStorage.removeItem("gzh_token"); api.setToken("");
  await api.bootConsole();
  ok(!PAY_CALLS.some((c) => c.url.indexOf("/web-ticket/redeem") >= 0) && document.getElementById("login-err").textContent.indexOf("无效") >= 0,
    "L6 坏格式票本地拦截, 不发请求");
  globalThis.__ticketMode = null;
  globalThis.location.hash = "";

  console.log(fail === 0 ? "E2E ALL PASS" : "E2E FAILURES: " + fail);
  process.exit(fail ? 1 : 0);
})().catch((e) => { console.log("E2E CRASH:", e.stack || e); process.exit(2); });
