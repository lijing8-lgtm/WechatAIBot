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
    focus() {}, onclick: null, placeholder: "", disabled: false, selected: false, open: false, colSpan: 0, type: "", readOnly: false,
  };
  n.classList = {
    add: (c) => n._cls.add(c), remove: (c) => n._cls.delete(c), contains: (c) => n._cls.has(c),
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
Object.defineProperty(globalThis, "location", { value: { reload() {} }, configurable: true });
_els["g-title"] = makeNode("h2"); _els["g-title"].children.push({ textContent: "接下来：" });

global.__tenants = [];
const stub = `
var req = async function (p, o) {
  calls.push({ p: p, o: o || {} });
  if (p === "/api/gzh/tenants") return globalThis.__tenants;
  if (p === "/api/gzh/industries") return [];
  if (p === "/api/gzh/kb" ) return { rows: [], total: 0 };
  if (p.indexOf("/api/gzh/kb/") === 0) return { deleted: 1 };
  if (p === "/api/gzh/tenant/publish") return { success: true, kb_version: 5 };
  if (p === "/api/gzh/tenant/save") return { id: 77, code: "ab12cd34", callback_url: "https://dingdang.asia/wechatbot/gzh/callback/ab12cd34" };
  return { success: true };
};
`;
const EXPORTS = "openForm,saveTenant,showGuide,callbackUrl,genAes43,genToken32,renderTenants,isQy,isPending,s2Show,s2Poll,s2Done,resumePending,refreshWorkspaceBar,refreshPubBar,selectTenant,loadTenants,loadTuning,saveTuning,saveEntry,publishTenant,dirtyGet,csvPreview,csvImport,renderKb,loadKb,delTenant";
js = js.replace("if (token) enter();", "if (token) enter();\nreturn {" + EXPORTS + ", setTenants: function (v) { tenants = v; }, setCurrentId: function (v) { currentId = v; } };");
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

  console.log(fail === 0 ? "E2E ALL PASS" : "E2E FAILURES: " + fail);
  process.exit(fail ? 1 : 0);
})().catch((e) => { console.log("E2E CRASH:", e.stack || e); process.exit(2); });
