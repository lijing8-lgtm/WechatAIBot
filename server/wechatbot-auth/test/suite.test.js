// test/suite.test.js —— 2026-10-02 企业微信第三方应用(suite)通道 auth 侧集成测试
//   端点: POST /internal/gzh/suite_event (桥转发指令回调) + POST /api/gzh/suite/auth-link (控制台)
//         + /internal/gzh/qy_token 的 suite 分支 (get_corp_token)
//   覆盖: 三连环 401 / ticket 落盘 / auth-link 形状(JWT闸+install URL+state) /
//         create_auth 换码→新建租户(qy_mode=suite, permanent_code 密文列) / state 单用+未知拒 /
//         同用户 self 行就地升级 / 异用户 409 / cancel_auth 停用 / auth_corpid 不一致 409 /
//         qy_token suite 分支 / 未知 info_type 400 / corpid 格式闸 400
//   跑法: node test/suite.test.js  (MySQL 全 mock + 假 qyapi http 注入 QYAPI_ORIGIN, 零外呼零生产接触;
//         组织方式仿 gzh-qy-autobind.test.js)
const assert = require("assert");
const http = require("http");
const fs = require("fs");
const path = require("path");
const Module = require("module");

process.env.NODE_PATH =
  path.join(__dirname, "..", "..", "wechatbot-payment", "node_modules") +
  (process.env.NODE_PATH ? path.delimiter + process.env.NODE_PATH : "");
Module._initPaths();

const QYAPI_PORT = 14499;
const SUITE_STATE_F = process.env.TMPDIR ? path.join(process.env.TMPDIR, "suite_state_itest.json") : "D:/tmp/suite_state_itest.json";
try { fs.unlinkSync(SUITE_STATE_F); } catch {}

process.env.JWT_SECRET = "suite-itest-jwt";
process.env.PORT = "14463";
process.env.MYSQL_PASSWORD = "x";
process.env.INTERNAL_TOKEN = "suite-itest-internal";
process.env.GZH_SECRET_KEY = Buffer.alloc(32, 0x2c).toString("base64");
process.env.SMS_DEV_MODE = "1";
process.env.QY_PROVIDER_CORPID = "wwProviderCorpIt";
process.env.QY_PROVIDER_SECRET = "provider-secret-xx";
process.env.QY_SUITE_ID = "wwSuiteIdIt";
process.env.QY_SUITE_SECRET = "suite-secret-xx";
process.env.QY_TPL_ID = "wwTplIdIt"; // 10/2 代开发模板凭据组
process.env.QY_TPL_SECRET = "tpl-secret-xx";
process.env.QYAPI_ORIGIN = "http://127.0.0.1:" + QYAPI_PORT; // 假 qyapi 注入 (核心 http 分支)
process.env.QY_SUITE_STATE_FILE = SUITE_STATE_F;
process.env.QY_SUITE_TEST_CORPIDS = "wwSuiteTestCo1,wwTplCorp99"; // 测试企业白名单 (安装测试页无 state; 18 号用例 tpl 路)
process.env.QY_SUITE_TEST_UID = "7777";
process.env.QY_KF_INDIE_SECRET = "indie-secret-xx"; // 10/2 独立版模式恢复用 (21 号用例)

const _origLoad = Module._load;
Module._load = function (request, ...rest) {
  if (request === "bcrypt")
    return { hashSync: () => "$2b$stub", compareSync: () => true, hash: async () => "$2b$stub" };
  return _origLoad.apply(this, [request, ...rest]);
};

// ---------- mock mysql2/promise (仿 gzh-qy-autobind.test.js, 裁剪到 suite 用到的形状) ----------
const DB = { GzhTenants: [] };
let AUTOID = 10;
function dupErr(key, val) {
  const e = new Error(`Duplicate entry '${val}' for key '${key}'`);
  e.code = "ER_DUP_ENTRY";
  return e;
}
function evalWhere(where, p, row) {
  let pi = 0;
  return where.split(/\s+AND\s+/i).every((condRaw) => {
    const cond = condRaw.trim();
    let m;
    if ((m = cond.match(/^(\w+)\s*=\s*\?$/))) return row[m[1]] == p[pi++];
    if ((m = cond.match(/^(\w+)\s*=\s*'([^']*)'$/))) return String(row[m[1]]) === m[2];
    if ((m = cond.match(/^(\w+)\s*=\s*(-?\d+)$/))) return Number(row[m[1]]) === Number(m[2]);
    throw new Error("mock 不支持的 WHERE 子句: " + cond);
  });
}
function fakeQuery(sql, params) {
  const s = String(sql).replace(/\s+/g, " ").trim();
  const p = (params || []).slice();
  let m;
  if ((m = s.match(/^INSERT INTO GzhTenants \(([^)]+)\) VALUES \((.+)\)$/i))) {
    const cols = m[1].split(",").map((x) => x.trim());
    const toks = m[2].split(",").map((x) => x.trim());
    const qn = toks.filter((t) => t === "?").length;
    if (qn !== p.length) throw new Error(`mock INSERT 占位符数(${qn}) ≠ 参数数(${p.length}): ${s.slice(0, 120)}`);
    const row = { Id: ++AUTOID };
    cols.forEach((c, i) => {
      const t = toks[i];
      row[c] = t === "?" ? p.shift() : /^'.*'$/.test(t) ? t.slice(1, -1) : /^-?\d+$/.test(t) ? Number(t) : t;
    });
    if (DB.GzhTenants.some((r) => String(r.Code) === String(row.Code))) throw dupErr("UX_GzhTenants_Code", row.Code);
    if (DB.GzhTenants.some((r) => String(r.OriginalId) === String(row.OriginalId)))
      throw dupErr("UX_GzhTenants_OriginalId", row.OriginalId);
    DB.GzhTenants.push(row);
    return [{ affectedRows: 1, insertId: row.Id }];
  }
  if ((m = s.match(/^UPDATE GzhTenants SET (.+?) WHERE (.+)$/i))) {
    const sets = [];
    m[1].split(",").forEach((piece) => {
      const mm = piece.trim().match(/^(\w+) = (\?|-?\d+)$/); // SET 支持字面量数字 (cancel_auth 的 Status = 0)
      if (!mm) throw new Error("mock 不支持的 SET: " + piece);
      sets.push([mm[1], mm[2] === "?" ? p.shift() : Number(mm[2])]);
    });
    const targets = DB.GzhTenants.filter((r) => evalWhere(m[2], p, r));
    let n = 0;
    targets.forEach((r) => {
      if (sets.some(([k, v]) => String(r[k]) !== String(v))) n++;
      sets.forEach(([k, v]) => (r[k] = v));
    });
    return [{ affectedRows: n }];
  }
  if ((m = s.match(/^SELECT (.+?) FROM GzhTenants(?: WHERE (.*?))?(?: LIMIT (\d+))?$/i))) {
    let rows = DB.GzhTenants.filter((r) => (m[2] ? evalWhere(m[2], p, r) : true));
    if (m[3]) rows = rows.slice(0, Number(m[3]));
    if (m[1].trim() === "*") return [rows.map((r) => Object.assign({}, r))];
    const names = m[1].split(",").map((x) => x.trim());
    return [rows.map((r) => Object.fromEntries(names.map((n) => [n, r[n]])))];
  }
  throw new Error("mock 不支持的 SQL: " + s.slice(0, 140));
}
const mysql = require("mysql2/promise");
mysql.createPool = () => ({ getConnection: async () => ({ release: () => {} }), query: async (sql, p2) => fakeQuery(sql, p2) });

// ---------- 假 qyapi ----------
let qyCalls = []; // {path, body}
let exchangeResp = { auth_corpid: "wwAuthCorpIt01", permanent_code: "PERM_CODE_XYZ", auth_info: { corp_info: { corp_name: "测试授权企业" } } };
let exchangeRespV2 = { auth_corp_info: { corpid: "wwV2Corp1", corp_name: "v2企业" }, permanent_code: "PERM_V2", state: "stV2" }; // tpl v2 形状 (10/2 深夜文档实锤: auth_corp_info.corpid + 顶层 state)
let suiteTokErr = false;
let accountListResp = { errcode: 0, account_list: [{ open_kfid: "wk_mock_1", name: "客服1" }] }; // 10/4 kf-status 检测口
const qySrv = http.createServer((req, res) => {
  let b = "";
  req.on("data", (c) => (b += c));
  req.on("end", () => {
    const u = (req.url || "").split("?")[0];
    let bj = {}; try { bj = JSON.parse(b || "{}"); } catch {}
    qyCalls.push({ path: u, body: bj, qs: req.url });
    res.setHeader("Content-Type", "application/json");
    if (u === "/cgi-bin/service/get_suite_token") {
      if (suiteTokErr) return res.end(JSON.stringify({ errcode: 40013, errmsg: "mock invalid secret" }));
      return res.end(JSON.stringify({ suite_access_token: bj.suite_id === "wwTplIdIt" ? "TPLTK_1" : "SATK_1", expires_in: 7200 })); // 10/2 代开发: 按凭据组发不同 token
    }
    if (u === "/cgi-bin/service/get_pre_auth_code") return res.end(JSON.stringify({ pre_auth_code: /TPLTK/.test(req.url || "") ? "PAC_TPL" : "PAC_1", expires_in: 1200 }));
    if (u === "/cgi-bin/service/get_permanent_code") return res.end(JSON.stringify(exchangeResp));
    if (u === "/cgi-bin/service/v2/get_permanent_code") return res.end(JSON.stringify(exchangeRespV2));
    if (u === "/cgi-bin/service/get_provider_token") return res.end(JSON.stringify({ errcode: 0, provider_access_token: "PTK_1", expires_in: 7200 }));
    if (u === "/cgi-bin/service/get_customized_auth_url") return res.end(JSON.stringify({ errcode: 0, qrcode_url: "https://open.work.weixin.qq.com/qrtest/" + (bj.state || "NOSTATE"), expires_in: 864000 }));
    if (u === "/cgi-bin/gettoken") return res.end(JSON.stringify({ errcode: 0, access_token: "GTK_1", expires_in: 7200 }));
    // 10/13: 路径官方形态 = kf/account/list (斜杠); 旧下划线形式线上实测 404
    if (u === "/cgi-bin/kf/account/list") return res.end(JSON.stringify(accountListResp)); // 10/4 kf-status 检测口
    if (u === "/cgi-bin/service/get_corp_token") return res.end(JSON.stringify({ access_token: /TPLTK/.test(req.url || "") ? "CTK_TPL" : "CTK_1", expires_in: 7200 }));
    res.statusCode = 404; res.end("{}");
  });
});

require(path.join(__dirname, "..", "src", "server.js"));
const jwt = require("jsonwebtoken");
const ITOK = process.env.INTERNAL_TOKEN;
const TK_A = jwt.sign({ user_id: 4242, sub: "4242" }, process.env.JWT_SECRET);
const TK_B = jwt.sign({ user_id: 5555, sub: "5555" }, process.env.JWT_SECRET);

function req(method, p2, body, tok) {
  return new Promise((resolve, reject) => {
    const data = body ? JSON.stringify(body) : null;
    const r = http.request(
      { host: "127.0.0.1", port: Number(process.env.PORT), method, path: p2,
        headers: Object.assign({ "Content-Type": "application/json" }, tok ? { Authorization: "Bearer " + tok } : {}, data ? { "Content-Length": Buffer.byteLength(data) } : {}) },
      (res) => { let b = ""; res.on("data", (d) => (b += d)); res.on("end", () => { let j = null; try { j = JSON.parse(b); } catch (e) {} resolve({ status: res.statusCode, text: b, j }); }); }
    );
    r.on("error", reject);
    if (data) r.write(data);
    r.end();
  });
}
const ev = (body, tok) => req("POST", "/internal/gzh/suite_event", body, tok === undefined ? ITOK : tok);
const rowOf = (id) => DB.GzhTenants.find((r) => r.Id === id);
const ACORP = "wwAuthCorpIt01";

let passed = 0;
async function t(name, fn) {
  try { await fn(); passed++; console.log(`  ✓ ${name}`); }
  catch (e) { console.error(`  ✗ ${name}\n    ${e.stack ? e.stack.split("\n").slice(0, 3).join("\n    ") : e.message}`); process.exitCode = 1; }
}

setTimeout(async () => {
  await new Promise((r) => qySrv.listen(QYAPI_PORT, "127.0.0.1", r));
  console.log("suite 第三方应用 auth 侧集成测试 (fake pool + 假 qyapi, 端口 " + process.env.PORT + "):");
  let linkState = "";

  await t("1 suite_event 三连环: 无 Bearer 401 / 错 token 401", async () => {
    const r1 = await ev({ info_type: "suite_ticket", ticket: "T" }, null);
    assert.strictEqual(r1.status, 401, r1.text);
    const r2 = await ev({ info_type: "suite_ticket", ticket: "T" }, "wrong");
    assert.strictEqual(r2.status, 401, r2.text);
  });

  await t("2 suite_ticket → success + 落盘 (重启自愈)", async () => {
    const r = await ev({ info_type: "suite_ticket", ticket: "TICKET_A" });
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.success, true);
    await new Promise((x) => setTimeout(x, 2600)); // debounce 2s 落盘
    const s = JSON.parse(fs.readFileSync(SUITE_STATE_F, "utf8"));
    assert.strictEqual(s.ticket, "TICKET_A", "票据必须落盘: " + SUITE_STATE_F);
  });

  await t("3 auth-link 无 JWT → 401", async () => {
    const r = await req("POST", "/api/gzh/suite/auth-link", {}, null);
    assert.strictEqual(r.status, 401, r.text);
  });

  await t("4 auth-link → install URL (suite_id/pre_auth_code/state/redirect_uri)", async () => {
    qyCalls = [];
    const r = await req("POST", "/api/gzh/suite/auth-link", { name: "扫码测试号" }, TK_A);
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.success, true);
    assert.match(r.j.url, /^https:\/\/open\.work\.weixin\.qq\.com\/3rdapp\/install\?suite_id=wwSuiteIdIt&pre_auth_code=PAC_1&redirect_uri=/);
    assert.ok(r.j.url.includes(encodeURIComponent("https://dingdang.asia/microai/gzh/")), "redirect_uri=控制台: " + r.j.url);
    assert.match(r.j.state, /^[0-9a-f]{16}$/, "state 形状: " + r.j.state);
    assert.strictEqual(r.j.ttl, 1200);
    assert.ok(qyCalls.some((c) => c.path === "/cgi-bin/service/get_suite_token"), "先取 suite token");
    assert.ok(qyCalls.some((c) => c.path === "/cgi-bin/service/get_pre_auth_code"), "取 pre_auth_code");
    linkState = r.j.state;
  });

  await t("5 create_auth (state 有效) → 换码 → 新建 suite 租户", async () => {
    qyCalls = [];
    exchangeResp = { auth_corpid: ACORP, permanent_code: "PERM_CODE_XYZ", auth_info: { corp_info: { corp_name: "授权企业名" } } };
    const r = await ev({ info_type: "create_auth", auth_corpid: ACORP, auth_code: "AUTHCODE_1", state: linkState });
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.success, true);
    const row = rowOf(r.j.tenant_id);
    assert.strictEqual(row.OriginalId, ACORP);
    assert.strictEqual(row.Kind, "qywx");
    assert.strictEqual(row.UserId, 4242, "归属=发链接的用户");
    assert.strictEqual(row.Status, 1);
    assert.ok(JSON.parse(row.ConfigJson).qy_mode === "suite", "ConfigJson.qy_mode=suite: " + row.ConfigJson);
    assert.ok(row.AppSecretCipher && !String(row.AppSecretCipher).includes("PERM_CODE_XYZ"), "permanent_code 只进密文列");
    assert.strictEqual(row.Name, "扫码测试号", "auth-link 带的 name 落库");
    assert.ok(qyCalls.some((c) => c.path === "/cgi-bin/service/get_permanent_code" && c.body.auth_code === "AUTHCODE_1"), "auth_code 换码");
    global.__ste1 = { id: row.Id, code: row.Code };
  });

  await t("6 state 单用: 同 state 重放 → 404 (ORPHAN 拒绑)", async () => {
    exchangeResp = { auth_corpid: "wwNoStateCorp99", permanent_code: "P6", auth_info: {} };
    const r = await ev({ info_type: "create_auth", auth_corpid: "wwNoStateCorp99", auth_code: "AUTHCODE_1", state: linkState });
    assert.strictEqual(r.status, 404, r.text);
    const r2 = await ev({ info_type: "create_auth", auth_corpid: "", outer_to: "wwSuiteIdIt", auth_code: "X", state: "ffffffffffffffff" });
    assert.strictEqual(r2.status, 404, "未知 state + 非白名单 corpid 也 404: " + r2.text);
    exchangeResp = { auth_corpid: ACORP, permanent_code: "PERM_CODE_XYZ", auth_info: { corp_info: { corp_name: "授权企业名" } } };
  });

  await t("7 create_auth auth_code 缺失 → 400 (事件 corpid 不再作闸, 权威 corpid 以 exchange 为准)", async () => {
    const r = await ev({ info_type: "create_auth", auth_corpid: "bad", auth_code: "", state: "y" });
    assert.strictEqual(r.status, 400, r.text);
    assert.ok(/auth_code/.test(r.j.error), r.j.error);
  });

  await t("8 exchange 返回 corpid 不一致 → 409 不落库", async () => {
    const before = DB.GzhTenants.length;
    // 重新发链接拿 state
    const lk = await req("POST", "/api/gzh/suite/auth-link", {}, TK_B);
    assert.strictEqual(lk.status, 200, lk.text);
    exchangeResp = { auth_corpid: "wwMismatchCorp1", permanent_code: "P2", auth_info: {} };
    const r = await ev({ info_type: "create_auth", auth_corpid: ACORP, auth_code: "A2", state: lk.j.state });
    assert.strictEqual(r.status, 409, r.text);
    assert.strictEqual(DB.GzhTenants.length, before, "被拒不落库");
    exchangeResp = { auth_corpid: ACORP, permanent_code: "PERM_CODE_XYZ", auth_info: { corp_info: { corp_name: "授权企业名" } } };
  });

  await t("9 同用户 self 行就地升级为 suite (上海由杉迁移路)", async () => {
    const selfRow = { Id: ++AUTOID, UserId: 4242, OriginalId: "wwSelfMigrate1", Code: "selfmg1", Name: "自建应用号", Kind: "qywx", Status: 1, MsgToken: "mt", QyAesKey: "A".repeat(43), AppSecretCipher: "old:cipher:x", ConfigJson: JSON.stringify({ qy_agentid: "残留" }) };
    DB.GzhTenants.push(selfRow);
    const lk = await req("POST", "/api/gzh/suite/auth-link", {}, TK_A);
    exchangeResp = { auth_corpid: "wwSelfMigrate1", permanent_code: "PERM_MIG", auth_info: { corp_info: { corp_name: "迁移企业" } } };
    const r = await ev({ info_type: "create_auth", auth_corpid: "wwSelfMigrate1", auth_code: "A3", state: lk.j.state });
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.tenant_id, selfRow.Id, "就地升级不换 id");
    const row = rowOf(selfRow.Id);
    assert.strictEqual(JSON.parse(row.ConfigJson).qy_mode === "suite", true, "升级后 qy_mode=suite");
    assert.notStrictEqual(row.AppSecretCipher, "old:cipher:x", "密文列换成 permanent_code 密文");
    assert.strictEqual(JSON.parse(row.ConfigJson).qy_prev_cipher, "old:cipher:x", "★旧自建凭据密文备份 qy_prev_cipher (血案防御)");
    assert.strictEqual(JSON.parse(row.ConfigJson).qy_agentid, "残留", "存量 config 键不清掉");
    assert.strictEqual(row.MsgToken, "mt", "存量 token/aes 原样 (self 回调路仍活)");
    exchangeResp = { auth_corpid: ACORP, permanent_code: "PERM_CODE_XYZ", auth_info: { corp_info: { corp_name: "授权企业名" } } }; // 还原给 10 号用例
  });

  await t("10 异用户已绑同 corpid → 409", async () => {
    const lk = await req("POST", "/api/gzh/suite/auth-link", {}, TK_B);
    const r = await ev({ info_type: "create_auth", auth_corpid: ACORP, auth_code: "A4", state: lk.j.state });
    assert.strictEqual(r.status, 409, r.text);
    assert.ok(/其他账号/.test(r.j.error), r.j.error);
  });

  await t("11 cancel_auth → Status=0 停用", async () => {
    const r = await ev({ info_type: "cancel_auth", auth_corpid: ACORP });
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(rowOf(global.__ste1.id).Status, 0);
    // 停用后 qy_token 拒发
    const tk = await req("GET", "/internal/gzh/qy_token?code=" + global.__ste1.code, null, ITOK);
    assert.strictEqual(tk.status, 404, "停用租户不发 token: " + tk.text);
    const r2 = await ev({ info_type: "cancel_auth", auth_corpid: "badcorp" });
    assert.strictEqual(r2.status, 400, "corpid 格式闸: " + r2.text);
  });

  await t("12 qy_token suite 分支 → get_corp_token (auth_corpid+permanent_code)", async () => {
    // 重新激活 + 用 9 号用例的迁移行 (UserId 4242, suite 模式)
    rowOf(global.__ste1.id).Status = 1;
    qyCalls = [];
    const r = await req("GET", "/internal/gzh/qy_token?code=" + global.__ste1.code + "&fresh=1", null, ITOK);
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.success, true);
    assert.strictEqual(r.j.access_token, "CTK_1");
    const c = qyCalls.find((x) => x.path === "/cgi-bin/service/get_corp_token");
    assert.ok(c, "走 get_corp_token");
    assert.strictEqual(c.body.auth_corpid, ACORP);
    assert.ok(/suite_access_token=SATK_1/.test(c.qs), "带 suite token: " + c.qs);
  });

  await t("13 change_auth → success (日志动作); 未知 info_type → 400", async () => {
    const r = await ev({ info_type: "change_auth", auth_corpid: ACORP });
    assert.strictEqual(r.status, 200, r.text);
    const r2 = await ev({ info_type: "weird_thing" });
    assert.strictEqual(r2.status, 400, r2.text);
  });

  await t("14 exchange 失败 (auth_code 过期) → 502 且响应无 secret (state 不焚可重试)", async () => {
    const lk = await req("POST", "/api/gzh/suite/auth-link", {}, TK_A);
    assert.strictEqual(lk.status, 200, lk.text);
    exchangeResp = { errcode: 40029, errmsg: "invalid code" };
    const r = await ev({ info_type: "create_auth", auth_corpid: ACORP, auth_code: "GONE", state: lk.j.state });
    assert.strictEqual(r.status, 502, r.text);
    assert.ok(!r.text.includes("suite-secret-xx") && !r.text.includes("provider-secret-xx"), "错误响应不得漏 secret: " + r.text);
    // state 未被焚 → 换回成功响应后同 state 重试可成 (企微重推自愈路)
    exchangeResp = { auth_corpid: "wwRetryCorp1", permanent_code: "PERM_R", auth_info: { corp_info: { corp_name: "重试企业" } } };
    const r2 = await ev({ info_type: "create_auth", auth_corpid: "wwRetryCorp1", auth_code: "A9", state: lk.j.state });
    assert.strictEqual(r2.status, 200, "exchange 失败后 state 应可重试: " + r2.text);
  });

  await t("15 测试企业白名单: 无 state create_auth → TEST_BIND 到指定 uid (安装测试页路)", async () => {
    exchangeResp = { auth_corpid: "wwSuiteTestCo1", permanent_code: "PERM_T15", auth_info: { corp_info: { corp_name: "测试企业一" } } };
    const r = await ev({ info_type: "create_auth", auth_corpid: "wwSuiteTestCo1", auth_code: "A15", state: "" });
    assert.strictEqual(r.status, 200, r.text);
    const row = rowOf(r.j.tenant_id);
    assert.strictEqual(row.UserId, 7777, "白名单路绑到 QY_SUITE_TEST_UID");
    assert.strictEqual(row.OriginalId, "wwSuiteTestCo1");
    assert.ok(JSON.parse(row.ConfigJson).qy_mode === "suite");
    // 白名单外 + 无 state 仍拒 (权威 corpid = exchange 返回值, 与事件字段无关)
    exchangeResp = { auth_corpid: "wwNotInList99", permanent_code: "P15c", auth_info: {} };
    const r2 = await ev({ info_type: "create_auth", auth_corpid: "", auth_code: "A16", state: "" });
    assert.strictEqual(r2.status, 404, "白名单外无 state 必须 404: " + r2.text);
    exchangeResp = { auth_corpid: "wwSuiteTestCo1", permanent_code: "PERM_T15", auth_info: { corp_info: { corp_name: "测试企业一" } } };
  });

  await t("16 create_auth 内层 AuthCorpId 缺失 → 外层 outer_to 兜底绑定 (10/2 测试授权事件形态)", async () => {
    const lk = await req("POST", "/api/gzh/suite/auth-link", {}, TK_A);
    assert.strictEqual(lk.status, 200, lk.text);
    exchangeResp = { auth_corpid: "wwOuterOnly1", permanent_code: "PERM_O", auth_info: { corp_info: { corp_name: "外层企业" } } };
    const r = await ev({ info_type: "create_auth", auth_corpid: "", outer_to: "wwOuterOnly1", auth_code: "A16", state: lk.j.state });
    assert.strictEqual(r.status, 200, r.text);
    const row = rowOf(r.j.tenant_id);
    assert.strictEqual(row.OriginalId, "wwOuterOnly1");
    // exchange 结果缺 auth_corpid → 502 (拒绝盲绑, 权威 corpid 必须有)
    const lk2 = await req("POST", "/api/gzh/suite/auth-link", {}, TK_A);
    exchangeResp = { auth_corpid: "", permanent_code: "P16c", auth_info: {} };
    const r2 = await ev({ info_type: "create_auth", auth_corpid: "", outer_to: "", auth_code: "A16b", state: lk2.j.state });
    assert.strictEqual(r2.status, 502, "exchange 缺 corpid 必须 502: " + r2.text);
    exchangeResp = { auth_corpid: ACORP, permanent_code: "PERM_CODE_XYZ", auth_info: { corp_info: { corp_name: "授权企业名" } } };
  });

  await t("17 测试授权事件真实形态 (无 corpid 无 state, outer=SuiteID) → exchange 权威 corpid + TEST_BIND", async () => {
    // 10/2 真枪: EVT_KEYS 实锤测试事件只有 SuiteId/AuthCode/InfoType/TimeStamp; 外层 ToUserName=SuiteID
    exchangeResp = { auth_corp_info: { auth_corpid: "wwSuiteTestCo1", auth_corp_name: "测试企业17" }, permanent_code: "PERM_T17", auth_info: { agent: [] } }; // 10/2 EXCH_KEYS 实锤真实形状
    const r = await ev({ info_type: "create_auth", auth_corpid: "", outer_to: "wwSuiteIdIt", auth_code: "A17", state: "" });
    assert.strictEqual(r.status, 200, r.text);
    const row = rowOf(r.j.tenant_id);
    assert.strictEqual(row.OriginalId, "wwSuiteTestCo1");
    assert.strictEqual(row.UserId, 7777, "TEST_BIND 白名单路");
    assert.ok(JSON.parse(row.ConfigJson).qy_mode === "suite");
  });

  await t("18 代开发(tpl)全链: 带参二维码→create_auth(v2 换码+state 认领)→bind tpl→qy_token gettoken", async () => {
    // ① tpl ticket 独立存储
    let r = await ev({ source: "tpl", info_type: "suite_ticket", ticket: "TPL_TICKET_A" });
    assert.strictEqual(r.status, 200, r.text);
    await new Promise((x) => setTimeout(x, 2600));
    const s = JSON.parse(fs.readFileSync(SUITE_STATE_F, "utf8"));
    assert.strictEqual(s.tplTicket, "TPL_TICKET_A", "tpl 票据独立落盘");
    // ② tpl auth-link: get_customized_auth_url (provider token + templateid_list + state) → qrcode_url
    qyCalls = [];
    r = await req("POST", "/api/gzh/suite/auth-link", { source: "tpl", name: "代开发号" }, TK_A);
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.kind, "qrcode", "tpl 出二维码链接");
    assert.ok(r.j.qrcode_url.includes("qrtest/" + r.j.state), "qrcode_url 带参: " + r.j.qrcode_url);
    assert.strictEqual(r.j.url, r.j.qrcode_url, "url 兼容字段同值");
    const provCall = qyCalls.find((c) => c.path === "/cgi-bin/service/get_provider_token");
    assert.ok(provCall && provCall.body.corpid === "wwProviderCorpIt" && provCall.body.provider_secret === "provider-secret-xx", "provider token 用服务商凭据");
    const custCall = qyCalls.find((c) => c.path === "/cgi-bin/service/get_customized_auth_url");
    assert.ok(custCall && custCall.body.templateid_list[0] === "wwTplIdIt" && custCall.body.state === r.j.state, "带参二维码: 模板ID+state");
    assert.ok(!qyCalls.some((c) => c.path === "/cgi-bin/service/get_pre_auth_code"), "tpl 不走 pre_auth_code (48002 死路)");
    // ③ tpl create_auth: 事件无 state (带参二维码实况), 换码响应顶层回传 state → 认领 auth-link 归属
    //    (10/2 深夜真枪: tpl 走 v2 换码成功但响应缺 auth_corp_info → tpl 回退 v1; v1 顶层 state 同样回传)
    exchangeResp = { auth_corp_info: { auth_corpid: "wwTplCorp99", auth_corp_name: "代开发企业" }, permanent_code: "PERM_TPL", state: r.j.state, auth_info: { agent: [] } };
    r = await ev({ source: "tpl", info_type: "create_auth", auth_corpid: "", outer_to: "wwTplIdIt", auth_code: "A18", state: "" });
    assert.strictEqual(r.status, 200, r.text);
    const row = rowOf(r.j.tenant_id);
    assert.strictEqual(row.OriginalId, "wwTplCorp99");
    assert.strictEqual(row.UserId, 4242, "换码顶层 state 认领 (正式客户路, 非 TEST_BIND)");
    assert.strictEqual(JSON.parse(row.ConfigJson).qy_mode, "tpl", "mode=tpl 落库");
    assert.ok(!String(row.AppSecretCipher).includes("PERM_TPL"), "永久码(=代开发secret)只进密文");
    const v1Call = qyCalls.find((c) => c.path === "/cgi-bin/service/get_permanent_code" && c.body.auth_code === "A18");
    assert.ok(v1Call && /TPLTK_1/.test(v1Call.qs), "v1 换码用 tpl suite token: " + (v1Call || {}).qs);
    // ④ qy_token: tpl 行 → gettoken (corpid+permanent_code), 与自建应用同路 (10/2 文档实锤)
    qyCalls = [];
    const tk = await req("GET", "/internal/gzh/qy_token?code=" + row.Code + "&fresh=1", null, ITOK);
    assert.strictEqual(tk.status, 200, tk.text);
    assert.strictEqual(tk.j.access_token, "GTK_1", "tpl 企业凭证走 gettoken");
    const gt = qyCalls.find((c) => c.path === "/cgi-bin/gettoken");
    assert.ok(gt, "qy_token 打 gettoken");
    assert.ok(/corpsecret=PERM_TPL/.test(gt.qs) && /corpid=wwTplCorp99/.test(gt.qs), "gettoken 参数 corpid+permanent_code: " + gt.qs);
    assert.ok(!qyCalls.some((c) => c.path === "/cgi-bin/service/get_corp_token"), "tpl 不走 get_corp_token");
  });

  await t("19 suite 通道不受 tpl 改造影响: auth-link install 链 + qy_token get_corp_token 原样", async () => {
    qyCalls = [];
    const r = await req("POST", "/api/gzh/suite/auth-link", { source: "suite", name: "回归号" }, TK_A);
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.kind, "install", "suite 仍出 install 链接");
    assert.ok(r.j.url.includes("pre_auth_code=PAC_1") && r.j.url.includes("suite_id=wwSuiteIdIt"), "install 链形状不变: " + r.j.url);
    assert.ok(!qyCalls.some((c) => c.path === "/cgi-bin/service/get_provider_token"), "suite 链路不碰 provider token");
    assert.ok(!qyCalls.some((c) => c.path === "/cgi-bin/service/get_customized_auth_url"), "suite 链路不走带参二维码接口");
  });

  await t("20 企微 wp 格式企业ID (代开发授权真枪形状) → 无 state 安装测试扫码 TEST_BIND 落 wp 本体+三件套自动配齐", async () => {
    // 10/2 深夜实锤: 换码响应 auth_corp_info{corpid:"wpC-..."} 非 ww 格式, 旧正则拒之 → 只能换白名单 corpid 权宜;
    //   10/4 wp 放行后: wp 本体直接落库 (original_id 即企微 API 的 auth_corpid), 无 state(安装测试页) 认领到 TEST_UID。
    const TK_T = jwt.sign({ user_id: 7777, sub: "7777" }, process.env.JWT_SECRET);
    let r = await req("POST", "/api/gzh/suite/auth-link", { source: "tpl", name: "wp格式号" }, TK_T);
    assert.strictEqual(r.status, 200, r.text);
    exchangeResp = { auth_corp_info: { corpid: "wpC-oFKgAA6FI4L-KECm64MGWpD0646g", corp_name: "上海由杉信息技术", corp_type: "verified" }, permanent_code: "PERM_WP1", auth_info: { agent: [] }, auth_user_info: { userid: "li" } };
    r = await ev({ source: "tpl", info_type: "create_auth", auth_corpid: "", outer_to: "wwTplIdIt", auth_code: "A20", state: "" });
    assert.strictEqual(r.status, 200, r.text);
    const row = rowOf(r.j.tenant_id);
    assert.strictEqual(row.OriginalId, "wpC-oFKgAA6FI4L-KECm64MGWpD0646g", "wp 本体落库");
    assert.strictEqual(row.UserId, 7777, "无 state 测试扫码 → TEST_UID");
    assert.strictEqual(JSON.parse(row.ConfigJson).qy_mode, "tpl", "mode=tpl");
    assert.ok(row.MsgToken && String(row.MsgToken).length === 32 && row.QyAesKey && String(row.QyAesKey).length === 43, "回调三件套自动生成");
    assert.ok(!String(row.AppSecretCipher).includes("PERM_WP1"), "永久码只进密文");
    // 无 state 白名单路重放语义: 就地升级幂等 (200 同租户), 不焚不留 state
    const r2 = await ev({ source: "tpl", info_type: "create_auth", auth_corpid: "", outer_to: "wwTplIdIt", auth_code: "A20b", state: "" });
    assert.ok(r2.status === 200 || r2.status === 409 || r2.status === 404, "重放幂等或被拒: " + r2.status);
    if (r2.status === 200) assert.strictEqual(rowOf(r2.j.tenant_id).Id, row.Id, "重放落同一行(就地升级)");
  });

  await t("21 kf 独立版模式 (qy_kf_indie=1): qy_token 用 QY_KF_INDIE_SECRET, 不动租户密文列", async () => {
    // 10/2 事故: kf 独立后台「企业内部接入」启用即切独立版, 停用不回切, 联合版 token 全 95012;
    //   独立版 Secret (QY_KF_INDIE_SECRET) + 同一套回调三件套 → 桥零改动恢复收发
    const row = DB.GzhTenants.find((r) => r.OriginalId === "wwSuiteTestCo1");
    row.ConfigJson = JSON.stringify({ qy_mode: "tpl", qy_kf_indie: 1 });
    qyCalls = [];
    let r = await req("GET", "/internal/gzh/qy_token?code=" + row.Code + "&fresh=1", null, ITOK);
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.access_token, "GTK_1", "独立版同走 gettoken 形状");
    const gt = qyCalls.find((c) => c.path === "/cgi-bin/gettoken");
    assert.ok(gt, "qy_token 打 gettoken");
    assert.ok(/corpsecret=indie-secret-xx/.test(gt.qs) && /corpid=wwSuiteTestCo1/.test(gt.qs), "gettoken 用独立版 Secret+租户 corpid: " + gt.qs);
    assert.ok(!/PERM_WP1/.test(gt.qs), "租户密文 permanent_code 不参与独立版取 token");
    delete process.env.QY_KF_INDIE_SECRET; // 缺配置 → 500 显式报错, 不裸奔
    r = await req("GET", "/internal/gzh/qy_token?code=" + row.Code + "&fresh=1", null, ITOK);
    assert.strictEqual(r.status, 500, r.text);
    assert.ok(/QY_KF_INDIE_SECRET/.test(r.text), "报错指明缺哪个配置: " + r.text);
  });

  await t("23 扫码一条龙 (10/4 老板令): wp 企业ID 正常认领建租户 + 服务端自动配 Token/AESKey/默认话术 + kf-status 检测口", async () => {
    // 10/2 真枪实锤: 代开发授权返回 wp 开头 32 位企业ID, 旧正则拒之 → 502 烧码; 放行后正式认领路直达,
    //   新租户回调三件套与默认话术全部服务端生成 —— 客户只扫码, 零手填。
    const TK_C = jwt.sign({ user_id: 8888, sub: "8888" }, process.env.JWT_SECRET);
    let r = await req("POST", "/api/gzh/suite/auth-link", { source: "tpl", name: "wp一条龙" }, TK_C);
    assert.strictEqual(r.status, 200, r.text);
    exchangeResp = { auth_corp_info: { corpid: "wpCq23CorpAb32bit000000000x", corp_name: "wp新格式企业" }, permanent_code: "PERM_WP23", state: r.j.state, auth_info: { agent: [] } };
    r = await ev({ source: "tpl", info_type: "create_auth", auth_corpid: "", outer_to: "wwTplIdIt", auth_code: "A23", state: "" });
    assert.strictEqual(r.status, 200, r.text);
    assert.ok(!r.j.wl_bind, "非白名单用户走正式认领路 (不再 502 NO_CORPID)");
    const row = rowOf(r.j.tenant_id);
    assert.strictEqual(row.OriginalId, "wpCq23CorpAb32bit000000000x", "wp corpid 直接落库");
    assert.strictEqual(row.UserId, 8888, "state 认领属主");
    assert.strictEqual(row.Status, 1, "开箱启用");
    const cfg = JSON.parse(row.ConfigJson);
    assert.strictEqual(cfg.qy_mode, "tpl", "mode=tpl");
    assert.deepStrictEqual(cfg.human_keys, ["人工", "转人工", "找客服", "真人"], "默认人工词表");
    assert.ok(cfg.subscribe_text && cfg.default_fallback, "默认话术配齐");
    assert.ok(row.MsgToken && String(row.MsgToken).length === 32, "服务端生成 MsgToken(32位): " + String(row.MsgToken).length);
    assert.ok(row.QyAesKey && String(row.QyAesKey).length === 43, "服务端生成 QyAesKey(43位)");
    assert.ok(!String(row.AppSecretCipher).includes("PERM_WP23"), "永久码只进密文");
    // kf-status 检测口: 属主可查(走内部 qy_token 口+account/list), 非属主 404, 95012 → unbind+指路
    r = await req("GET", "/api/gzh/tenant/kf-status?code=" + row.Code, null, TK_C);
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.state, "ok", "account/list 通 → ok");
    assert.strictEqual(r.j.accounts[0].open_kfid, "wk_mock_1", "账号列表透传");
    assert.ok(qyCalls.some((c) => c.path === "/cgi-bin/kf/account/list"), "account/list 真打 qyapi");
    r = await req("GET", "/api/gzh/tenant/kf-status?code=" + row.Code, null, TK_A);
    assert.strictEqual(r.status, 404, "非属主 404");
    accountListResp = { errcode: 95012, errmsg: "mock not bound" };
    r = await req("GET", "/api/gzh/tenant/kf-status?code=" + row.Code, null, TK_C);
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.state, "unbind", "95012 → unbind");
    assert.ok(/通过API管理会话消息/.test(r.j.hint || ""), "hint 指路企微后台: " + (r.j.hint || ""));
    accountListResp = { errcode: 0, account_list: [{ open_kfid: "wk_mock_1", name: "客服1" }] };
  });

  await t("22 客户外联: qy_external_token 用 QY_PROVIDER_CORPID+QY_EXTERNAL_SECRET, 缺配置 500, 带缓存", async () => {
    // 10/4 客户联系营销(联系我/客户群发/客户朋友圈)分权: 独立自建应用 Secret, 与 kf 租户 token 完全分轨
    process.env.QY_PROVIDER_CORPID = "wwSuiteTestCo1";
    process.env.QY_EXTERNAL_SECRET = "ext-secret-yy";
    qyCalls = [];
    let r = await req("GET", "/internal/gzh/qy_external_token", null, ITOK);
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.access_token, "GTK_1", "同走 gettoken 形状");
    const gt = qyCalls.find((c) => c.path === "/cgi-bin/gettoken");
    assert.ok(gt && /corpsecret=ext-secret-yy/.test(gt.qs) && /corpid=wwSuiteTestCo1/.test(gt.qs), "gettoken 用客户联系凭据: " + (gt || {}).qs);
    const before = qyCalls.filter((c) => c.path === "/cgi-bin/gettoken").length;
    r = await req("GET", "/internal/gzh/qy_external_token", null, ITOK);
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.cached, true, "命中缓存标记");
    assert.strictEqual(qyCalls.filter((c) => c.path === "/cgi-bin/gettoken").length, before, "缓存命中不回源");
    delete process.env.QY_EXTERNAL_SECRET;
    r = await req("GET", "/internal/gzh/qy_external_token?fresh=1", null, ITOK);
    assert.strictEqual(r.status, 500, r.text);
    assert.ok(/QY_EXTERNAL_SECRET/.test(r.text), "报错指明缺哪个配置: " + r.text);
  });

  console.log(`\n==== ${passed} PASS / ${process.exitCode ? "FAIL" : "0 FAIL"} ====`);
  qySrv.close();
  try { fs.unlinkSync(SUITE_STATE_F); } catch {}
  process.exit(process.exitCode || 0);
}, 300);
