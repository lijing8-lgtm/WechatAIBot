// test/gzh-qy-autobind.test.js —— 2026-09-30 两段式自动绑定契约 auth 侧集成测试
//   契约: docs/qy-autobind-contract-20260930.md §auth.1/§auth.2/§auth.3
//   覆盖:
//     tenant/save: pending 建形(占位 "ww-pending-"+code / Status=1 / aes 必填拒缺 / secret 缺省可) /
//       显式 corpid 新建旧规则原样(corpid 闸+secret 必填) / agentid 不再校验 /
//       pending 改 token·aes 拒(含缺省) / pending 空 secret 允许 / pending save 带真 corpid=补绑 /
//       已绑行改 token·aes 放行 / gzh 租户回归(原行为零变化)
//     POST /internal/gzh/qy_bind: 成功 / 重放幂等 already:true / 非 pending 换 corpid 409 /
//       并发同 corpid 撞唯一键 409 / 404(code 不存在 或 code 属 gzh 行) / corpid 格式拒 400 / 无 Bearer 401
//   跑法: node test/gzh-qy-autobind.test.js  (MySQL 全 mock + bcrypt stub, 零外呼零生产接触;
//         组织方式仿 wechatbot-payment/test/integration.test.js)
const assert = require("assert");
const http = require("http");
const path = require("path");
const Module = require("module");

// auth 无本地 node_modules 且仓库 root nm 缺 express/jsonwebtoken/mysql2/axios/dotenv →
//   借用 wechatbot-payment 的 node_modules 作解析兜底 (express 4.22/jsonwebtoken 9 满足 auth
//   package.json 的 ^4.21/^9.0 声明; mysql2 真件仅被加载、createPool 随即被顶掉, 零真实连接;
//   bcrypt 原生件缺失 → 下方 _load 挡板)。不落任何新文件, 不装任何依赖。
process.env.NODE_PATH =
  path.join(__dirname, "..", "..", "wechatbot-payment", "node_modules") +
  (process.env.NODE_PATH ? path.delimiter + process.env.NODE_PATH : "");
Module._initPaths();

process.env.JWT_SECRET = "gzhqy-itest-jwt";
process.env.PORT = "14460";
process.env.MYSQL_PASSWORD = "x";
process.env.INTERNAL_TOKEN = "gzhqy-itest-internal";
process.env.GZH_SECRET_KEY = Buffer.alloc(32, 0x2a).toString("base64"); // 32B base64 (启动自检要过)
process.env.SMS_DEV_MODE = "1";

// auth server.js 头部 require("bcrypt") (仅注册/改密用, 本测试不触发) —— 仓库 root node_modules 无该
//   原生模块, 用 Module._load 挡板顶掉 (不落任何新文件)
const _origLoad = Module._load;
Module._load = function (request, ...rest) {
  if (request === "bcrypt")
    return { hashSync: () => "$2b$stub", compareSync: () => true, hash: async () => "$2b$stub" };
  return _origLoad.apply(this, [request, ...rest]);
};

// ---------- mock mysql2/promise (server.js 顶层 createPool 即拿这份) ----------
const DB = { GzhTenants: [], GzhKb: [], GzhMedia: [] };
let AUTOID = 10;
function dupErr(key, val) {
  const e = new Error(`Duplicate entry '${val}' for key '${key}'`);
  e.code = "ER_DUP_ENTRY";
  return e;
}
// 'ww-pending-%' → /^ww-pending-.*$/i (本 mock 只跑服务端真实会发的 LIKE 形状)
function likeToRe(pat) {
  return new RegExp(
    "^" + String(pat).split("%").map((x) => x.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join(".*") + "$",
    "i"
  );
}
// WHERE 子句求值: col = ? / col = 'lit' / col LIKE 'lit%' ; ? 按书写序从 p 消费
function evalWhere(where, p, row) {
  let pi = 0;
  return where.split(/\s+AND\s+/i).every((condRaw) => {
    const cond = condRaw.trim();
    let m;
    if ((m = cond.match(/^(\w+)\s*=\s*\?$/))) return row[m[1]] == p[pi++];
    if ((m = cond.match(/^(\w+)\s*=\s*'([^']*)'$/))) return String(row[m[1]]) === m[2];
    if ((m = cond.match(/^(\w+)\s*=\s*(-?\d+)$/))) return Number(row[m[1]]) === Number(m[2]);
    if ((m = cond.match(/^(\w+)\s+LIKE\s+'([^']*)'$/i))) return likeToRe(m[2]).test(String(row[m[1]] == null ? "" : row[m[1]]));
    throw new Error("mock 不支持的 WHERE 子句: " + cond);
  });
}
function fakeQuery(sql, params) {
  const s = String(sql).replace(/\s+/g, " ").trim();
  const p = (params || []).slice();
  let m;
  // A) 租户列表 (投影带相关子查询/表达式 → 手搭形状)
  if (/^SELECT t\.Id, t\.Code, .* FROM GzhTenants t WHERE t\.UserId = \? ORDER BY t\.Id ASC$/i.test(s)) {
    const rows = DB.GzhTenants.filter((r) => r.UserId == p[0])
      .sort((a, b) => a.Id - b.Id)
      .map((r) => ({
        Id: r.Id, Code: r.Code, Name: r.Name, OriginalId: r.OriginalId, Status: r.Status,
        ConfigJson: r.ConfigJson, KbVersion: r.KbVersion, Kind: r.Kind,
        KbCount: 0, SecretSet: r.AppSecretCipher ? 1 : 0,
      }));
    return [rows];
  }
  // B) 租户数闸 COUNT
  if (/^SELECT COUNT\(\*\) AS cnt FROM GzhTenants WHERE UserId = \?$/i.test(s))
    return [[{ cnt: DB.GzhTenants.filter((r) => r.UserId == p[0]).length }]];
  // C) INSERT (列名 + ?/字面量 混排: Status/KbVersion 为裸 1)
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
  // D) UPDATE (SET 恒为 col = ?; 绑定序 = 书写序: SET 先 WHERE 后)
  if ((m = s.match(/^UPDATE GzhTenants SET (.+?) WHERE (.+)$/i))) {
    const sets = [];
    m[1].split(",").forEach((piece) => {
      const mm = piece.trim().match(/^(\w+) = \?$/);
      if (!mm) throw new Error("mock 不支持的 SET: " + piece);
      sets.push([mm[1], p.shift()]);
    });
    const targets = DB.GzhTenants.filter((r) => evalWhere(m[2], p, r));
    const oid = sets.find((x) => x[0] === "OriginalId");
    if (oid && DB.GzhTenants.some((r) => String(r.OriginalId) === String(oid[1]) && !targets.includes(r)))
      throw dupErr("UX_GzhTenants_OriginalId", oid[1]);
    let n = 0;
    targets.forEach((r) => {
      if (sets.some(([k, v]) => String(r[k]) !== String(v))) n++; // MySQL 无 CLIENT_FOUND_ROWS: 值没变不计 affected
      sets.forEach(([k, v]) => (r[k] = v));
    });
    return [{ affectedRows: n }];
  }
  // E) 通用 SELECT (* 或 裸列投影, WHERE =?/=lit/LIKE, 可选 ORDER BY Id ASC / LIMIT)
  if ((m = s.match(/^SELECT (.+?) FROM GzhTenants(?: WHERE (.*?))?(?: ORDER BY Id ASC)?(?: LIMIT (\d+))?$/i))) {
    let rows = DB.GzhTenants.filter((r) => (m[2] ? evalWhere(m[2], p, r) : true));
    if (/ORDER BY Id ASC/i.test(s)) rows = rows.slice().sort((a, b) => a.Id - b.Id);
    if (m[3]) rows = rows.slice(0, Number(m[3]));
    if (m[1].trim() === "*") return [rows.map((r) => Object.assign({}, r))];
    const names = m[1].split(",").map((x) => x.trim());
    return [rows.map((r) => Object.fromEntries(names.map((n) => [n, r[n]])))];
  }
  // F) GzhMedia (2026-10-01 发送素材库): 只覆盖本测试用到的形状
  if (/^SELECT k\.TenantId, k\.Q, k\.A, k\.Keywords, k\.Channels AS channels FROM GzhKb k JOIN GzhTenants t ON t\.Id = k\.TenantId WHERE t\.Status = 1 ORDER BY k\.Priority DESC, k\.Id ASC$/i.test(s))
    return [DB.GzhKb.filter((r) => DB.GzhTenants.some((t) => t.Id == r.TenantId && t.Status == 1)).map((r) => ({ TenantId: r.TenantId, Q: r.Q, A: r.A, Keywords: r.Keywords, channels: r.Channels }))];
  if (/^SELECT COUNT\(\*\) AS cnt FROM GzhMedia WHERE TenantId = \? AND Filename <> \?$/i.test(s))
    return [[{ cnt: DB.GzhMedia.filter((r) => String(r.TenantId) === String(p[0]) && String(r.Filename) !== String(p[1])).length }]];
  if (/^SELECT Id, Filename, Kind, KbQ, MimeType, SizeBytes, CreatedAt FROM GzhMedia WHERE TenantId = \? ORDER BY Id ASC$/i.test(s))
    return [DB.GzhMedia.filter((r) => String(r.TenantId) === String(p[0])).map((r) => ({ Id: r.Id, Filename: r.Filename, Kind: r.Kind, KbQ: r.KbQ, MimeType: r.MimeType, SizeBytes: r.SizeBytes, CreatedAt: r.CreatedAt }))];
  if (/^SELECT Id, TenantId, Filename, Kind, MimeType, SizeBytes, ContentB64 FROM GzhMedia WHERE Id = \? LIMIT 1$/i.test(s))
    return [DB.GzhMedia.filter((r) => String(r.Id) === String(p[0])).map((r) => Object.assign({}, r))];
  if (/^INSERT INTO GzhMedia \(([^)]+)\) VALUES \(([^)]+)\) ON DUPLICATE KEY UPDATE/i.test(s)) {
    const cols = s.match(/^INSERT INTO GzhMedia \(([^)]+)\)/i)[1].split(",").map((x) => x.trim());
    const row = { Id: ++AUTOID, CreatedAt: new Date() };
    cols.forEach((c) => (row[c] = p.shift()));
    const hit = DB.GzhMedia.find((r) => String(r.TenantId) === String(row.TenantId) && String(r.Filename) === String(row.Filename));
    if (hit) Object.assign(hit, row, { Id: hit.Id });  // uniq(TenantId,Filename) 覆盖
    else DB.GzhMedia.push(row);
    return [{ affectedRows: 1, insertId: hit ? hit.Id : row.Id }];
  }
  if ((m = s.match(/^DELETE FROM GzhMedia WHERE Id = \? AND TenantId = \?$/i))) {
    const before = DB.GzhMedia.length;
    DB.GzhMedia = DB.GzhMedia.filter((r) => !(String(r.Id) === String(p[0]) && String(r.TenantId) === String(p[1])));
    return [{ affectedRows: before - DB.GzhMedia.length }];
  }
  if (/^SELECT m\.Id, m\.TenantId, m\.Filename, m\.Kind, m\.KbQ FROM GzhMedia m JOIN GzhTenants t ON t\.Id = m\.TenantId WHERE t\.Status = 1 ORDER BY m\.Id ASC$/i.test(s))
    return [DB.GzhMedia.filter((r) => DB.GzhTenants.some((t) => t.Id == r.TenantId && t.Status == 1)).map((r) => ({ Id: r.Id, TenantId: r.TenantId, Filename: r.Filename, Kind: r.Kind, KbQ: r.KbQ }))];
  throw new Error("mock 不支持的 SQL: " + s.slice(0, 140));
}
const conn = {
  query: async (sql, p2) => fakeQuery(sql, p2),
  beginTransaction: async () => {}, commit: async () => {}, rollback: async () => {}, release: () => {},
};
const mysql = require("mysql2/promise");
mysql.createPool = () => ({ getConnection: async () => conn, query: async (sql, p2) => fakeQuery(sql, p2) });

// ---------- 起服务 ----------
require(path.join(__dirname, "..", "src", "server.js"));
const jwt = require("jsonwebtoken");
const ITOK = process.env.INTERNAL_TOKEN;
const TK_A = jwt.sign({ user_id: 4242, sub: "4242" }, process.env.JWT_SECRET); // 会员甲
const TK_B = jwt.sign({ user_id: 5555, sub: "5555" }, process.env.JWT_SECRET); // 会员乙 (租户数闸 ≤5/人, 分流用)

function req(method, p2, body, tok) {
  return new Promise((resolve, reject) => {
    const data = body ? JSON.stringify(body) : null;
    const r = http.request(
      {
        host: "127.0.0.1", port: Number(process.env.PORT), method, path: p2,
        headers: Object.assign(
          { "Content-Type": "application/json" },
          tok ? { Authorization: "Bearer " + tok } : {},
          data ? { "Content-Length": Buffer.byteLength(data) } : {}
        ),
      },
      (res) => {
        let b = "";
        res.on("data", (d) => (b += d));
        res.on("end", () => {
          let j = null;
          try { j = JSON.parse(b); } catch (e) {}
          resolve({ status: res.statusCode, text: b, j });
        });
      }
    );
    r.on("error", reject);
    if (data) r.write(data);
    r.end();
  });
}
const save = (body, tok) => req("POST", "/api/gzh/tenant/save", body, tok || TK_A);
const bind = (code, corpid, tok) =>
  req("POST", "/internal/gzh/qy_bind", { code, corpid }, tok === undefined ? ITOK : tok);
const list = (tok) => req("GET", "/api/gzh/tenants", null, tok || TK_A);
const rowOf = (id) => DB.GzhTenants.find((r) => r.Id === id);

const AES43 = "A".repeat(43);
const AES43B = "B".repeat(43);
const TOKP = "pendingTok-0123456789abcdef"; // msg_token 各 pending 租户共用 (唯一键不含它, 无冲突)
let passed = 0;
async function t(name, fn) {
  try { await fn(); passed++; console.log(`  ✓ ${name}`); }
  catch (e) { console.error(`  ✗ ${name}\n    ${e.stack ? e.stack.split("\n").slice(0, 3).join("\n    ") : e.message}`); process.exitCode = 1; }
}

setTimeout(async () => {
  console.log("qy 两段式 auto-bind auth 侧集成测试 (fake pool, 端口 " + process.env.PORT + "):");
  let p1 = null; // 会员甲 pending 租户 {id, code}
  let p2 = null; // 会员甲第二个 pending (qy_bind 用)
  let gzhRow = null; // 会员甲 gzh 普通租户 (回归)

  await t("1 pending 建形: original_id 空 → OriginalId=ww-pending-<code>, Status=1, secret 可缺", async () => {
    const r = await save({ kind: "qywx", name: "pending号", msg_token: TOKP, qy_aes_key: AES43, original_id: "" });
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.success, true);
    p1 = { id: r.j.id, code: r.j.code };
    const row = rowOf(p1.id);
    assert.strictEqual(row.OriginalId, "ww-pending-" + r.j.code, "占位串必须随 code 派生");
    assert.strictEqual(row.Status, 1, "pending 行 Status=1");
    assert.strictEqual(row.Kind, "qywx");
    assert.strictEqual(row.MsgToken, TOKP);
    assert.strictEqual(row.QyAesKey, AES43);
    assert.ok(row.AppSecretCipher == null, "secret 缺省 → 不落密文列");
    const l = await list();
    const mine = l.j.data.find((x) => x.id === p1.id);
    assert.strictEqual(mine.pending, true, "列表派生 pending=true");
    assert.strictEqual(mine.secret_set, false);
  });

  await t("2 pending 建形: qy_aes_key 缺省/非法 43 位 → 拒 400", async () => {
    for (const aes of [undefined, "", "A".repeat(42), "A".repeat(44), "a".repeat(42) + "!!"]) {
      const r = await save({ kind: "qywx", name: "bad-aes", msg_token: TOKP, original_id: "", qy_aes_key: aes });
      assert.strictEqual(r.status, 400, `aes=${JSON.stringify(aes)} 应拒: ${r.text}`);
      assert.ok(/qy_aes_key/.test(r.j.error), r.j.error);
    }
  });

  await t("3 pending 建形: appsecret 给也收 (cipher 落库, secret_set=true)", async () => {
    const r = await save({ kind: "qywx", name: "pending带secret", msg_token: "t2-" + TOKP, original_id: "", qy_aes_key: AES43, appsecret: "s3cr3t-aaaa" });
    assert.strictEqual(r.status, 200, r.text);
    const row = rowOf(r.j.id);
    assert.ok(row.AppSecretCipher && String(row.AppSecretCipher).includes(":"), "密文形状 iv:tag:cipher");
    assert.ok(String(row.AppSecretCipher).indexOf("s3cr3t-aaaa") === -1, "密文列不得含明文");
    assert.ok(String(row.OriginalId).startsWith("ww-pending-"));
  });

  await t("4 agentid 不再校验: config.qy_agentid 垃圾值也放行 (旧规则 400)", async () => {
    const r = await save({ kind: "qywx", name: "残留agentid", msg_token: "t3-" + TOKP, original_id: "", qy_aes_key: AES43, config: { qy_agentid: "abc-XX!!!" } });
    assert.strictEqual(r.status, 200, "A: AgentId 全链零消费 → server 不得再拦: " + r.text);
  });

  await t("5 显式 corpid 新建旧规则原样: corpid 非法拒 / secret 缺省仍拒", async () => {
    const r1 = await save({ kind: "qywx", name: "坏corpid", msg_token: TOKP, original_id: "wx12345678", qy_aes_key: AES43, appsecret: "x" });
    assert.strictEqual(r1.status, 400);
    assert.ok(/corpid/.test(r1.j.error), r1.j.error);
    const r2 = await save({ kind: "qywx", name: "缺secret", msg_token: TOKP, original_id: "ww1234567890ab", qy_aes_key: AES43 });
    assert.strictEqual(r2.status, 400);
    assert.ok(/appsecret/.test(r2.j.error), r2.j.error);
  });

  await t("6 pending 改 token/aes 拒 (改成别的值 400); 空值=保留必须放行", async () => {
    const ph = "ww-pending-" + p1.code;
    const bad = [
      { msg_token: "changed-token", qy_aes_key: AES43 },          // 改 token
      { msg_token: TOKP, qy_aes_key: AES43B },                     // 改 aes
    ];
    for (const c of bad) {
      const r = await save(Object.assign({ id: p1.id, name: "pending号", original_id: ph }, c));
      assert.strictEqual(r.status, 400, JSON.stringify(c) + " 应拒: " + r.text);
      assert.ok(r.j.error.includes("pending 期 Token 与 EncodingAESKey 不可改"), r.j.error);
    }
    // ⚠ 集成复核: 空值=「空=保留」语义 —— 列表接口不回传凭据, 两前端第二步只能发空串, 必须放行
    //   (original_id 仍须回传本行占位串: 更新态 original_id 必填闸与 pending 守卫无关)
    for (const c of [{ msg_token: "", qy_aes_key: AES43 }, { msg_token: TOKP, qy_aes_key: "" }, { msg_token: "", qy_aes_key: "" }]) {
      const r = await save(Object.assign({ id: p1.id, name: "pending号(空格保留)", original_id: ph }, c));
      assert.strictEqual(r.status, 200, JSON.stringify(c) + " 空值应放行(=保留): " + r.text);
    }
    const row = rowOf(p1.id);
    assert.strictEqual(row.MsgToken, TOKP, "两次保存后存量 token 原样");
    assert.strictEqual(row.QyAesKey, AES43, "两次保存后存量 aes 原样");
  });

  await t("7 pending 更新 secret 缺省允许 (同名同 token/aes 回传=合法保存)", async () => {
    const r = await save({ id: p1.id, name: "pending号改", original_id: "ww-pending-" + p1.code, msg_token: TOKP, qy_aes_key: AES43 });
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(rowOf(p1.id).Name, "pending号改");
  });

  await t("8 pending save 带真 corpid = 补绑 (并转已绑形态, pending=false)", async () => {
    const r = await save({ id: p1.id, name: "pending号改", original_id: "ww112233445566", msg_token: TOKP, qy_aes_key: AES43, appsecret: "p1-secret" });
    assert.strictEqual(r.status, 200, r.text);
    const row = rowOf(p1.id);
    assert.strictEqual(row.OriginalId, "ww112233445566");
    const l = await list();
    const mine = l.j.data.find((x) => x.id === p1.id);
    assert.strictEqual(mine.pending, false);
    assert.strictEqual(mine.secret_set, true);
  });

  await t("9 已绑行改 token/aes 放行 (现行规则不变)", async () => {
    const r = await save({ id: p1.id, name: "pending号改", original_id: "ww112233445566", msg_token: "boundTok-NEW-001", qy_aes_key: AES43B });
    assert.strictEqual(r.status, 200, r.text);
    const row = rowOf(p1.id);
    assert.strictEqual(row.MsgToken, "boundTok-NEW-001");
    assert.strictEqual(row.QyAesKey, AES43B);
  });

  await t("9b 无变更保存不误报 404 (affectedRows=0 ≠ 不存在; 集成复核抓出的真 bug)", async () => {
    // 原实现: UPDATE 后 affectedRows=0 直接 404「租户不存在或不属于你」——
    //   MySQL 计的是"值真变了"的行数, 用户开编辑页原样点保存(值全同)也=0 → 被误伤。
    const body = { id: p1.id, name: "pending号改", original_id: "ww112233445566", msg_token: "boundTok-NEW-001", qy_aes_key: AES43B };
    const r1 = await save(body);
    assert.strictEqual(r1.status, 200, "原样保存应 200: " + r1.text);
    const r2 = await save(body); // 再来一次(彻底无变更)
    assert.strictEqual(r2.status, 200, "重复原样保存应 200: " + r2.text);
    // 反向自证: 真不存在仍必须 404 (修法不能把 404 语义弄丢)
    const r3 = await save({ id: 999999, name: "x", original_id: "ww112233445566", msg_token: "boundTok-NEW-001", qy_aes_key: AES43B });
    assert.strictEqual(r3.status, 404, "真不存在必须 404: " + r3.text);
  });

  await t("10 gzh 租户回归: 新建必填原样 / 更新 token 空=保留 不受影响", async () => {
    const r0 = await save({ kind: "gzh", name: "普通号", original_id: "gh_pubtest12345", msg_token: "gzhTok-01" });
    assert.strictEqual(r0.status, 200, r0.text);
    gzhRow = { id: r0.j.id, code: r0.j.code };
    const rBad = await save({ kind: "gzh", name: "x", original_id: "", msg_token: "t" });
    assert.strictEqual(rBad.status, 400, "gzh 空 original_id 仍必填 (pending 只属 qywx)");
    const r1 = await save({ id: gzhRow.id, name: "普通号改", original_id: "gh_pubtest12345" });
    assert.strictEqual(r1.status, 200, r1.text);
    assert.strictEqual(rowOf(gzhRow.id).MsgToken, "gzhTok-01", "gzh 更新 token 空=保留");
    const l = await list();
    assert.strictEqual(l.j.data.find((x) => x.id === gzhRow.id).pending, false, "gzh 行永不 pending");
  });

  await t("11 qy_bind 成功: pending→corpid 回填, 响应含 id/tenant_id/already:false", async () => {
    const r = await save({ kind: "qywx", name: "待绑号", msg_token: "b1-" + TOKP, original_id: "", qy_aes_key: AES43 });
    assert.strictEqual(r.status, 200, r.text);
    p2 = { id: r.j.id, code: r.j.code };
    const b = await bind(p2.code, "wwfeedface01");
    assert.strictEqual(b.status, 200, b.text);
    assert.strictEqual(b.j.success, true);
    assert.strictEqual(b.j.already, false);
    assert.strictEqual(b.j.id, p2.id);
    assert.strictEqual(b.j.tenant_id, p2.id);
    assert.strictEqual(rowOf(p2.id).OriginalId, "wwfeedface01");
  });

  await t("12 qy_bind 幂等重放 → already:true", async () => {
    const b = await bind(p2.code, "wwfeedface01");
    assert.strictEqual(b.status, 200, b.text);
    assert.strictEqual(b.j.success, true);
    assert.strictEqual(b.j.already, true);
    assert.strictEqual(rowOf(p2.id).OriginalId, "wwfeedface01");
  });

  await t("13 qy_bind 非 pending 且 corpid 不等 → 409 (不许换绑)", async () => {
    const b = await bind(p2.code, "wwdeadbeef99");
    assert.strictEqual(b.status, 409, b.text);
    assert.strictEqual(rowOf(p2.id).OriginalId, "wwfeedface01", "被拒后存量不动");
  });

  await t("14 qy_bind 并发同 corpid: 第二租户回填撞唯一键 → 409", async () => {
    const r3 = await save({ kind: "qywx", name: "抢绑A", msg_token: "raceA-" + TOKP, original_id: "", qy_aes_key: AES43 }, TK_B);
    const r4 = await save({ kind: "qywx", name: "抢绑B", msg_token: "raceB-" + TOKP, original_id: "", qy_aes_key: AES43 }, TK_B);
    assert.strictEqual(r3.status, 200, r3.text);
    assert.strictEqual(r4.status, 200, r4.text);
    const b1 = await bind(r3.j.code, "ww9988776655aa");
    assert.strictEqual(b1.status, 200, b1.text);
    const b2 = await bind(r4.j.code, "ww9988776655aa");
    assert.strictEqual(b2.status, 409, "撞 UX_GzhTenants_OriginalId 必须 409: " + b2.text);
    assert.ok(/corpid 已绑定其他租户/.test(b2.j.error), b2.j.error);
    assert.ok(String(rowOf(r4.j.id).OriginalId).startsWith("ww-pending-"), "抢绑失败者保持 pending");
  });

  await t("15 qy_bind 404: code 不存在 / code 属 gzh 行 (Kind 闸)", async () => {
    const b0 = await bind("nosuch00", "ww1234567890ab");
    assert.strictEqual(b0.status, 404, b0.text);
    const bg = await bind(gzhRow.code, "ww1234567890ab");
    assert.strictEqual(bg.status, 404, "gzh 行不得被 qy_bind 摸到: " + bg.text);
  });

  await t("16 qy_bind corpid 格式闸: 非法 → 400, 行不动", async () => {
    const r = await save({ kind: "qywx", name: "格式闸", msg_token: "fmt-" + TOKP, original_id: "", qy_aes_key: AES43 }, TK_B);
    assert.strictEqual(r.status, 200, r.text);
    const before = String(rowOf(r.j.id).OriginalId);
    for (const bad of ["", "bad", "wx12345678", "wwshort", "ww" + "x".repeat(40)]) {
      const b = await bind(r.j.code, bad);
      assert.strictEqual(b.status, 400, `corpid=${JSON.stringify(bad)} 应 400: ${b.text}`);
    }
    assert.strictEqual(String(rowOf(r.j.id).OriginalId), before);
  });

  await t("17 qy_bind 三连环: 无 Bearer → 401 / 错 token → 401", async () => {
    const b0 = await bind(p2.code, "wwfeedface01", null);
    assert.strictEqual(b0.status, 401, b0.text);
    const b1 = await bind(p2.code, "wwfeedface01", "wrong-token");
    assert.strictEqual(b1.status, 401, b1.text);
  });

  await t("18 pending 租户数闸回归: 每会员 ≤5 (含 pending 行)", async () => {
    // 会员乙已有: 抢绑A/抢绑B/格式闸 = 3 行 (抢绑A/B 已绑或 pending 都计数)
    for (let i = 0; i < 2; i++) {
      const r = await save({ kind: "qywx", name: "闸" + i, msg_token: `gate${i}-` + TOKP, original_id: "", qy_aes_key: AES43 }, TK_B);
      assert.strictEqual(r.status, 200, r.text);
    }
    const r6 = await save({ kind: "qywx", name: "超限", msg_token: "gate6-" + TOKP, original_id: "", qy_aes_key: AES43 }, TK_B);
    assert.strictEqual(r6.status, 400, r6.text);
    assert.ok(/最多 5 个租户/.test(r6.j.error), r6.j.error);
  });

  // ===== 知识文档解析转发 (2026-10-01 老板令) =====
  //   桩 ai: 起真 HTTP 6000 端口扮演 ai /internal/gzh/parse-doc, 断言 auth 的转发形状与归权闸。
  const aiSrv = http.createServer((areq, ares) => {
    let ab = "";
    areq.on("data", (d) => (ab += d));
    areq.on("end", () => {
      const j = (() => { try { return JSON.parse(ab); } catch (_) { return {}; } })();
      ares.setHeader("Content-Type", "application/json");
      if (areq.headers.authorization !== "Bearer " + ITOK) {
        ares.statusCode = 401; return ares.end(JSON.stringify({ success: false, error: "unauthorized" }));
      }
      if (j.filename === "bad.xlsx" || (j.content_b64 || "").length > 6 * 1024 * 1024) {
        ares.statusCode = 400;
        return ares.end(JSON.stringify({ success: false, error: "文件超过 3MB 上限" }));
      }
      if (j.filename === "lowquota.xlsx") {
        ares.statusCode = 429;
        return ares.end(JSON.stringify({ success: false, error: "quota_monthly", message: "解析知识文件需要 5 条额度, 当前余额不足" }));
      }
      ares.end(JSON.stringify({
        success: true,
        entries: [{ q: "怎么收费", a: "标准版 68 元/月", keywords: "价格" }],
        parsed: { chars: 42, kind: "xlsx" },
        quota: { deducted: 5 },
      }));
    });
  });
  await new Promise((r) => aiSrv.listen(6000, "127.0.0.1", r));

  await t("19 parse-doc 转发: 归权通过 → 透传 ai 结果 (entries/deducted)", async () => {
    const r = await req("POST", "/api/gzh/kb/parse-doc", { tenant_id: p1.id, filename: "价目表.xlsx", content_b64: "UEsDBBQ=" }, TK_A);
    assert.strictEqual(r.status, 200, r.text);
    assert.strictEqual(r.j.success, true);
    assert.strictEqual(r.j.entries.length, 1);
    assert.strictEqual(r.j.entries[0].q, "怎么收费");
    assert.strictEqual(r.j.deducted, 5, "扣 5 条要透传给前端");
  });

  await t("20 parse-doc 归权: 他人租户 404 / 无 tenant_id 400 / 无 token 401", async () => {
    const r1 = await req("POST", "/api/gzh/kb/parse-doc", { tenant_id: p1.id, filename: "a.xlsx", content_b64: "UEsDBBQ=" }, TK_B);
    assert.strictEqual(r1.status, 404, "乙不能借甲租户解析: " + r1.text);
    const r2 = await req("POST", "/api/gzh/kb/parse-doc", { filename: "a.xlsx", content_b64: "UEsDBBQ=" }, TK_A);
    assert.strictEqual(r2.status, 400, r2.text);
    const r3 = await req("POST", "/api/gzh/kb/parse-doc", { tenant_id: p1.id, filename: "a.xlsx", content_b64: "UEsDBBQ=" }, null);
    assert.strictEqual(r3.status, 401, r3.text);
  });

  await t("21 parse-doc 错误透传: ai 429 (额度不足) 的文案原样上屏", async () => {
    const r = await req("POST", "/api/gzh/kb/parse-doc", { tenant_id: p1.id, filename: "lowquota.xlsx", content_b64: "UEsDBBQ=" }, TK_A);
    assert.strictEqual(r.status, 502, r.text);
    assert.ok(/5 条额度/.test(r.j.error), "客户要看到'需要 5 条'而不是裸 429: " + r.j.error);
  });

  await t("22 parse-doc 错误透传: ai 400 (坏文件) 的 error 字段也要上屏", async () => {
    const r = await req("POST", "/api/gzh/kb/parse-doc", { tenant_id: p1.id, filename: "bad.xlsx", content_b64: "UEsDBBQ=" }, TK_A);
    assert.strictEqual(r.status, 502, r.text);
    assert.ok(/3MB 上限/.test(r.j.error), "应透传 ai 的 error 字段 (否则客户只看到'返回异常'): " + r.j.error);
  });

  // ===== 发送素材库 (2026-10-01 对齐桌面端) =====
  await t("23 media 上传/列表/取内容: 全链 + 归权 + 快照带元数据", async () => {
    const b64 = Buffer.from("%PDF-1.4 fake").toString("base64");
    const r1 = await req("POST", "/api/gzh/media/upload", { tenant_id: p1.id, filename: "报价单.pdf", content_b64: b64, kb_q: "客户要报价时发" }, TK_A);
    assert.strictEqual(r1.status, 200, r1.text);
    assert.strictEqual(r1.j.success, true);
    assert.strictEqual(r1.j.kind, "file", "pdf → file");
    const r2 = await req("GET", "/api/gzh/media?tenant_id=" + p1.id, null, TK_A);
    assert.strictEqual(r2.status, 200, r2.text);
    assert.strictEqual(r2.j.media.length, 1);
    assert.strictEqual(r2.j.media[0].filename, "报价单.pdf");
    assert.ok(r2.j.media[0].size_bytes === Buffer.from("%PDF-1.4 fake").length, "字节数落库: " + r2.j.media[0].size_bytes);
    // 内部取内容 (桥用): 三连环 + 内容回原样
    const r3 = await req("GET", "/internal/gzh/media/" + DB.GzhMedia[0].Id, null, ITOK);
    assert.strictEqual(r3.status, 200, r3.text);
    assert.strictEqual(r3.j.content_b64, b64, "内容 base64 往返一致");
    const r4 = await req("GET", "/internal/gzh/media/" + DB.GzhMedia[0].Id, null, null);
    assert.strictEqual(r4.status, 401, "无 token → 401");
    // 快照带 media 元数据 (不含 content_b64)
    const r5 = await req("GET", "/internal/gzh/snapshot", null, ITOK);
    assert.strictEqual(r5.status, 200);
    const t = r5.j.tenants.find((x) => x.code === p1.code);
    assert.ok(t && Array.isArray(t.media) && t.media.length === 1 && t.media[0].filename === "报价单.pdf", "快照 media: " + JSON.stringify(t && t.media));
    assert.ok(!("content_b64" in t.media[0]) && !("ContentB64" in t.media[0]), "快照绝不下发内容");
  });

  await t("24 media 闸: 越权 404 / 坏类型 400 / 图片自动判 kind=image", async () => {
    const r1 = await req("POST", "/api/gzh/media/upload", { tenant_id: p1.id, filename: "x.pdf", content_b64: "aGk=" }, TK_B);
    assert.strictEqual(r1.status, 404, "乙不能往甲租户上传: " + r1.text);
    const r2 = await req("POST", "/api/gzh/media/upload", { tenant_id: p1.id, filename: "evil.exe", content_b64: "aGk=" }, TK_A);
    assert.strictEqual(r2.status, 400, r2.text);
    assert.ok(/不支持的文件类型/.test(r2.j.error), r2.j.error);
    const img = Buffer.from([0xff, 0xd8, 0xff, 0xe0]).toString("base64");
    const r3 = await req("POST", "/api/gzh/media/upload", { tenant_id: p1.id, filename: "门店照.jpg", content_b64: img }, TK_A);
    assert.strictEqual(r3.status, 200, r3.text);
    assert.strictEqual(r3.j.kind, "image", "jpg 自动判 image");
  });

  await t("25 media 删除 + 个数闸 (≤10)", async () => {
    // 补到 10 个 (已有 2 个: 报价单.pdf/门店照.jpg)
    for (let i = 0; i < 8; i++) {
      const r = await req("POST", "/api/gzh/media/upload", { tenant_id: p1.id, filename: `f${i}.txt`, content_b64: "aGk=" }, TK_A);
      assert.strictEqual(r.status, 200, `第 ${i + 1} 个: ` + r.text);
    }
    const over = await req("POST", "/api/gzh/media/upload", { tenant_id: p1.id, filename: "f9.txt", content_b64: "aGk=" }, TK_A);
    assert.strictEqual(over.status, 400, "第 11 个必须拒: " + over.text);
    assert.ok(/最多 10 个/.test(over.j.error), over.j.error);
    // 同名覆盖不占新坑
    const same = await req("POST", "/api/gzh/media/upload", { tenant_id: p1.id, filename: "f0.txt", content_b64: "aGk=", kb_q: "改说明" }, TK_A);
    assert.strictEqual(same.status, 200, "同名覆盖应放行: " + same.text);
    const mid = DB.GzhMedia.find((r) => r.Filename === "f0.txt").Id;
    const del = await req("POST", "/api/gzh/media/delete", { tenant_id: p1.id, id: mid }, TK_A);
    assert.strictEqual(del.status, 200, del.text);
    assert.strictEqual(del.j.deleted, 1);
    const delOther = await req("POST", "/api/gzh/media/delete", { tenant_id: p1.id, id: mid }, TK_B);
    assert.strictEqual(delOther.status, 404, "别人的租户删不了");
  });

  console.log(`\n${passed} 项通过${process.exitCode ? " (有失败)" : ", 全绿"}`);
  aiSrv.close();
  process.exit(process.exitCode || 0);
}, 250);
