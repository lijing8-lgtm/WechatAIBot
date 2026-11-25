// test/qy-sidebar.test.js —— 2026-10-13 员工号侧边栏 AI 草稿 auth 侧集成测试
//   端点: GET /api/gzh/qy-sidebar/config + POST /api/gzh/qy-sidebar/draft
//   覆盖: 无 oauth 401 / 坏 code 404 / oauth 换身份失败 401 / config 签名形状(sha1 可复算) /
//         员工身份不符 401 / draft 转发桥(带 customer_name+staff) / 桥失败 502 /
//         draft 失败不代发(只回草稿文本) / gzh 租户不放行 404
//   跑法: node test/qy-sidebar.test.js (MySQL 全 mock + qyapi 假源, 零外呼零生产接触)
const assert = require("assert");
const http = require("http");
const crypto = require("crypto");
const path = require("path");
const Module = require("module");

process.env.NODE_PATH =
  path.join(__dirname, "..", "..", "wechatbot-payment", "node_modules") +
  (process.env.NODE_PATH ? path.delimiter + process.env.NODE_PATH : "");
Module._initPaths();

process.env.JWT_SECRET = "sidebar-itest-jwt";
process.env.PORT = "14462";
process.env.MYSQL_PASSWORD = "x";
process.env.INTERNAL_TOKEN = "sidebar-itest-internal";
process.env.GZH_SECRET_KEY = Buffer.alloc(32, 0x2b).toString("base64");
process.env.SMS_DEV_MODE = "1";
process.env.QY_PROVIDER_CORPID = "wwSidebarTestCorp01";
process.env.QY_EXTERNAL_SECRET = "sidebar-test-secret";
process.env.QY_EXTERNAL_AGENTID = "1000003";
process.env.GZH_BRIDGE_PORT = "16011";
const QYAPI_PORT = 16901;
process.env.QYAPI_ORIGIN = "http://127.0.0.1:" + QYAPI_PORT;

const _origLoad = Module._load;
Module._load = function (request, ...rest) {
  if (request === "bcrypt")
    return { hashSync: () => "$2b$stub", compareSync: () => true, hash: async () => "$2b$stub" };
  return _origLoad.apply(this, [request, ...rest]);
};

// ---------- mock mysql2/promise: 只回 qywx 租户行 (侧边栏只查 GzhTenants) ----------
const TENANTS = {
  q4ktcgtb: { Id: 7, Code: "q4ktcgtb", Kind: "qywx", Status: 1, UserId: 9 },
  nop: { Id: 3, Code: "nop", Kind: "gzh", Status: 1, UserId: 8 },
  off: { Id: 6, Code: "off", Kind: "qywx", Status: 0, UserId: 9 },
};
const mysql = require("mysql2/promise");
mysql.createPool = () => ({
  getConnection: async () => ({ release: () => {} }),
  query: async (sql, params) => {
    if (/FROM GzhTenants WHERE Code = \? LIMIT 1/.test(sql)) {
      const r = TENANTS[String(params[0])];
      return [r ? [r] : []];
    }
    return [[]];
  },
});

require(path.join(__dirname, "..", "src", "server.js"));

// ---------- fake qyapi: gettoken / jsapi ticket / getuserinfo / externalcontact ----------
let extTokenHits = 0, oauthFails = false, extContactFails = false, lastExtUrl = "";
const fakeQy = http.createServer((req, res) => {
  const u = req.url || "";
  res.setHeader("Content-Type", "application/json");
  if (u.startsWith("/cgi-bin/gettoken")) {
    return res.end(JSON.stringify({ errcode: 0, errmsg: "ok", access_token: "SBTK" + (++extTokenHits), expires_in: 7200 }));
  }
  if (u.startsWith("/cgi-bin/get_jsapi_ticket")) {
    return res.end(JSON.stringify({ errcode: 0, errmsg: "ok", ticket: "CORP_TICKET_ABC", expires_in: 7200 }));
  }
  if (u.startsWith("/cgi-bin/ticket/get")) {
    if (!/type=agent_config/.test(u)) return res.end(JSON.stringify({ errcode: 40056, errmsg: "bad type" }));
    return res.end(JSON.stringify({ errcode: 0, errmsg: "ok", ticket: "AGENT_TICKET_XYZ", expires_in: 7200 }));
  }
  if (u.startsWith("/cgi-bin/auth/getuserinfo")) {
    if (oauthFails || !/code=GOODCODE/.test(u)) return res.end(JSON.stringify({ errcode: 40029, errmsg: "invalid code" }));
    return res.end(JSON.stringify({ errcode: 0, errmsg: "ok", userid: "LiJing" }));
  }
  if (u.startsWith("/cgi-bin/externalcontact/get")) {
    lastExtUrl = u;
    if (extContactFails) return res.end(JSON.stringify({ errcode: 40096, errmsg: "invalid external_userid" }));
    return res.end(JSON.stringify({ errcode: 0, errmsg: "ok", external_contact: { external_userid: "wm_ext_1", name: "客户张三" },
      follow_user: [{ userid: "LiJing", remark: "张三-意向客户" }] }));
  }
  res.statusCode = 404; res.end(JSON.stringify({ errcode: 404 }));
});

// ---------- fake 桥: /internal/qy/sidebar/draft + /internal/qy/sidebar/active ----------
let bridgeCalls = [], bridgeFail = false, activeExt = "", activeFail = false;
const fakeBridge = http.createServer((req, res) => {
  res.setHeader("Content-Type", "application/json");
  if (/\/internal\/qy\/sidebar\/active/.test(req.url || "")) {
    if (activeFail) { res.statusCode = 502; return res.end("{}"); }
    const m = /servicer=([^&]*)/.exec(req.url || "");
    const who = m ? decodeURIComponent(m[1]) : "";
    return res.end(JSON.stringify({ success: true, external_userid: who === "LiJing" ? activeExt : "", open_kfid: who === "LiJing" ? "wk_1" : "" }));
  }
  if (!/\/internal\/qy\/sidebar\/draft/.test(req.url || "")) { res.statusCode = 404; return res.end("{}"); }
  let b = "";
  req.on("data", (c) => (b += c));
  req.on("end", () => {
    let j = {}; try { j = JSON.parse(b || "{}"); } catch {}
    bridgeCalls.push({ body: j, auth: req.headers.authorization });
    if (bridgeFail) return res.end(JSON.stringify({ success: false, error: "ai_unavailable" }));
    return res.end(JSON.stringify({ success: true, draft: "您好，" + (j.customer_name || "亲") + "，这款现货有需要随时说～" }));
  });
});

function req(method, p2, body, headers) {
  return new Promise((resolve, reject) => {
    const data = body ? JSON.stringify(body) : null;
    const r = http.request(
      { host: "127.0.0.1", port: Number(process.env.PORT), method, path: p2,
        headers: Object.assign({ "Content-Type": "application/json" }, headers || {}, data ? { "Content-Length": Buffer.byteLength(data) } : {}) },
      (res) => { let b = ""; res.on("data", (d) => (b += d)); res.on("end", () => { let j = null; try { j = JSON.parse(b); } catch (e) {} resolve({ status: res.statusCode, text: b, j }); }); }
    );
    r.on("error", reject); if (data) r.write(data); r.end();
  });
}

let pass = 0, fail = 0;
function ok(name, cond, extra) {
  if (cond) { pass++; console.log("PASS " + name); }
  else { fail++; console.log("FAIL " + name + (extra ? " :: " + extra : "")); }
}
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

(async () => {
  await new Promise((r) => fakeQy.listen(QYAPI_PORT, "127.0.0.1", r));
  await new Promise((r) => fakeBridge.listen(16011, "127.0.0.1", r));
  await wait(400);

  // S1 无 oauth → 401
  const s1 = await req("GET", "/api/gzh/qy-sidebar/config?code=q4ktcgtb&url=https%3A%2F%2Fx%2Fa");
  ok("S1 无 oauth code 401", s1.status === 401, "status=" + s1.status);

  // S2 坏租户 → 404；gzh 租户 → 404；停用租户 → 404
  const s2a = await req("GET", "/api/gzh/qy-sidebar/config?code=nope&oauth=GOODCODE&url=https%3A%2F%2Fx%2Fa");
  const s2b = await req("GET", "/api/gzh/qy-sidebar/config?code=nop&oauth=GOODCODE&url=https%3A%2F%2Fx%2Fa");
  const s2c = await req("GET", "/api/gzh/qy-sidebar/config?code=off&oauth=GOODCODE&url=https%3A%2F%2Fx%2Fa");
  ok("S2 坏code/gzh租户/停用租户 404", s2a.status === 404 && s2b.status === 404 && s2c.status === 404, `${s2a.status}/${s2b.status}/${s2c.status}`);

  // S3 url 非 https → 400
  const s3 = await req("GET", "/api/gzh/qy-sidebar/config?code=q4ktcgtb&oauth=GOODCODE&url=http%3A%2F%2Fx%2Fa");
  ok("S3 url 非 https 400", s3.status === 400, "status=" + s3.status);

  // S4 oauth 换不到身份 (假 code) → 401
  const s4 = await req("GET", "/api/gzh/qy-sidebar/config?code=q4ktcgtb&oauth=BADCODE&url=https%3A%2F%2Fx%2Fa");
  ok("S4 无效 oauth code 401", s4.status === 401, "status=" + s4.status + " " + String(s4.text).slice(0, 80));

  // S5 config 正常: 回 corpid/agentid/员工/staff + 两枚签名可复算
  const PAGE = "https://dingdang.asia/wechatbot/gzh/qy-sidebar/";
  const s5 = await req("GET", "/api/gzh/qy-sidebar/config?code=q4ktcgtb&oauth=GOODCODE&url=" + encodeURIComponent(PAGE));
  const j5 = s5.j || {};
  const corpSign = crypto.createHash("sha1").update(
    "jsapi_ticket=CORP_TICKET_ABC&noncestr=" + j5.noncestr + "&timestamp=" + j5.timestamp + "&url=" + PAGE).digest("hex");
  const agentSign = crypto.createHash("sha1").update(
    "jsapi_ticket=AGENT_TICKET_XYZ&noncestr=" + j5.noncestr + "&timestamp=" + j5.timestamp + "&url=" + PAGE).digest("hex");
  ok("S5 config 形状(corpid/agentid/员工/签名可复算)",
    s5.status === 200 && j5.success === true && j5.corpid === "wwSidebarTestCorp01" && j5.agentid === 1000003 &&
    j5.staff_userid === "LiJing" && j5.corp_signature === corpSign && j5.agent_signature === agentSign,
    JSON.stringify({ st: s5.status, corp: j5.corpid, ag: j5.agentid, staff: j5.staff_userid, cs: j5.corp_signature === corpSign, as: j5.agent_signature === agentSign }));

  // S6 draft: 桥转发 + customer_name 从 follow_user.remark 取 + Bearer INTERNAL_TOKEN
  const s6 = await req("POST", "/api/gzh/qy-sidebar/draft", { code: "q4ktcgtb", oauth: "GOODCODE", external_userid: "wm_ext_1" });
  const j6 = s6.j || {};
  const bc = bridgeCalls[bridgeCalls.length - 1];
  ok("S6 draft 转发桥(带备注名+员工+Bearer)",
    s6.status === 200 && j6.success === true && j6.customer_name === "张三-意向客户" && typeof j6.draft === "string" && j6.draft.length > 0 &&
    bc && bc.body.code === "q4ktcgtb" && bc.body.external_userid === "wm_ext_1" && bc.body.customer_name === "张三-意向客户" &&
    bc.auth === "Bearer " + process.env.INTERNAL_TOKEN,
    JSON.stringify({ st: s6.status, nm: j6.customer_name, bc: bc && bc.body }));

  // S7 externalcontact/get 必须 GET 形态 (POST 会 40058) —— 断言抓包 URL 形态与 access_token 参数
  ok("S7 客户信息走 GET 形态(带 access_token&external_userid)",
    /externalcontact\/get\?access_token=/.test(lastExtUrl) && /external_userid=wm_ext_1/.test(lastExtUrl), lastExtUrl.slice(0, 90));

  // S8 客户信息取不到 → 不阻断, 草稿仍出 (备注名空)
  extContactFails = true;
  const s8 = await req("POST", "/api/gzh/qy-sidebar/draft", { code: "q4ktcgtb", oauth: "GOODCODE", external_userid: "wm_ext_2" });
  extContactFails = false;
  const bc8 = bridgeCalls[bridgeCalls.length - 1];
  ok("S8 客户信息失败不阻断草稿(备注空)", s8.status === 200 && s8.j.success === true && s8.j.customer_name === "" && bc8.body.customer_name === "", JSON.stringify({ st: s8.status, nm: s8.j && s8.j.customer_name }));

  // S9 draft 无 oauth → 401; 客户定位: 有在手会话→服务端反查成功
  const s9a = await req("POST", "/api/gzh/qy-sidebar/draft", { code: "q4ktcgtb", external_userid: "wm_ext_1" });
  activeExt = "wm_active_9";
  const s9c = await req("POST", "/api/gzh/qy-sidebar/draft", { code: "q4ktcgtb", oauth: "GOODCODE" }); // 不带 external_userid
  const bc9c = bridgeCalls[bridgeCalls.length - 1];
  ok("S9 draft 无oauth 401 / 缺客户名由服务端反查在手会话", s9a.status === 401 && s9c.status === 200 && bc9c.body.external_userid === "wm_active_9", `${s9a.status}/${s9c.status} ext=${bc9c && bc9c.body.external_userid}`);

  // S9b 无在手会话 → 409 (不裸奔生成)
  activeExt = "";
  const s9b = await req("POST", "/api/gzh/qy-sidebar/draft", { code: "q4ktcgtb", oauth: "GOODCODE" });
  activeExt = "wm_ext_1";
  ok("S9b 无在手人工会话 409", s9b.status === 409, "status=" + s9b.status + " " + String(s9b.text).slice(0, 60));

  // S10 桥失败 → 502 (绝不返回半截草稿)
  bridgeFail = true;
  const s10 = await req("POST", "/api/gzh/qy-sidebar/draft", { code: "q4ktcgtb", oauth: "GOODCODE", external_userid: "wm_ext_1" });
  bridgeFail = false;
  ok("S10 桥失败 502 无草稿", s10.status === 502 && !(s10.j && s10.j.draft), "status=" + s10.status);

  // S11 响应无任何代发字段
  const s11 = await req("POST", "/api/gzh/qy-sidebar/draft", { code: "q4ktcgtb", oauth: "GOODCODE", external_userid: "wm_ext_1" });
  ok("S11 响应无代发字段(员工须手动发)", s11.status === 200 && !/send|msgid|touser/i.test(Object.keys(s11.j).join(",")), Object.keys(s11.j).join(","));

  // S12 bootstrap: 免授权只回公开 corpid/agentid; 坏租户 404
  const s12 = await req("GET", "/api/gzh/qy-sidebar/bootstrap?code=q4ktcgtb");
  const s12b = await req("GET", "/api/gzh/qy-sidebar/bootstrap?code=nope");
  ok("S12 bootstrap 回公开 corpid/agentid, 坏租户 404",
    s12.status === 200 && s12.j.success === true && s12.j.corpid === "wwSidebarTestCorp01" && s12.j.agentid === 1000003 && s12b.status === 404,
    JSON.stringify({ st: s12.status, j: s12.j, b: s12b.status }));

  console.log(`\n==== ${pass} PASS / ${fail} FAIL ====`);
  fakeQy.close(); fakeBridge.close();
  process.exit(fail ? 1 : 0);
})().catch((e) => { console.error("ITEST ERROR", e); process.exit(2); });
