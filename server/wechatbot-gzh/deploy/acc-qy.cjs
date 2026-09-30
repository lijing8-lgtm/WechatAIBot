// acc-qy.cjs —— v5.9.50 企业微信(微信客服)通道 · auth qywx 扩展 ECS 实弹验收
// 手法 (仿 acc-test.cjs): 本地用 JWT_SECRET 铸一次性账号 uid=888801 的 HS256 JWT (auth 本地解签不查库);
//   公开面 /api/gzh/* 走 https://dingdang.asia/wechatbot/auth/* 公网链路 (nginx 剥前缀转 4460);
//   内部面 /internal/gzh/* (snapshot / qy_token) 是 loopback-only, nginx 对 /internal 直接 403,
//   故走环回 http://127.0.0.1:4460 + Bearer INTERNAL_TOKEN (与 acc-test.cjs 取快照同法); 结束 SQL 清理。
// 断言全可复算, exit 0=全过。机密 (appsecret/token) 只在参数里出现, 绝不打日志; aes 只断长度/等值。
// 运行: /usr/bin/node acc-qy.cjs   (ECS 本机跑, 不进公网链路, 不做任何部署动作)
const https = require("https");
const http = require("http");
const crypto = require("crypto");
const { execFileSync } = require("child_process");

const AUTH_ENV = "/opt/wechatbot-auth/.env";
const AI_ENV = "/opt/wechatbot-ai/.env";

function grepEnv(file, key) {
  try {
    const t = execFileSync("grep", ["-m1", key + "=", file], { encoding: "utf8" });
    return t.split("=").slice(1).join("=").trim();
  } catch (e) { return ""; }
}
const SECRET = grepEnv(AUTH_ENV, "JWT_SECRET");
if (!SECRET) throw new Error("JWT_SECRET 未取到 (检查 " + AUTH_ENV + ")");
let IT = grepEnv(AUTH_ENV, "INTERNAL_TOKEN");
if (!IT) IT = grepEnv(AI_ENV, "INTERNAL_TOKEN"); // 与 auth 同值 (契约 §0)
if (!IT) throw new Error("INTERNAL_TOKEN 未取到 (检查 auth/ai .env)");

// ---- 铸 JWT (uid=888801, 一次性; auth 只验签不查库) ----
const b64u = (b) => Buffer.from(typeof b === "string" ? b : JSON.stringify(b)).toString("base64url");
const HEAD = b64u({ alg: "HS256", typ: "JWT" });
const PAY = b64u({ user_id: 888801, sub: "888801", phone: "00000000000", iat: Math.floor(Date.now() / 1000), exp: Math.floor(Date.now() / 1000) + 3600 });
const JWT = HEAD + "." + PAY + "." + crypto.createHmac("sha256", SECRET).update(HEAD + "." + PAY).digest("base64url");

// ---- 公开面: https 公网 (经 nginx /wechatbot/auth/ 剥前缀 → 4460) ----
function pubReq(method, apiPath, body) {
  return new Promise((resolve, reject) => {
    const data = body ? JSON.stringify(body) : null;
    const r = https.request(
      {
        host: "dingdang.asia", port: 443, path: "/wechatbot/auth" + apiPath, method,
        headers: Object.assign({ "Content-Type": "application/json", Authorization: "Bearer " + JWT },
          data ? { "Content-Length": Buffer.byteLength(data) } : {}),
        timeout: 20000,
      },
      (res) => { let b = ""; res.on("data", (c) => (b += c)); res.on("end", () => { try { resolve({ status: res.statusCode, j: JSON.parse(b) }); } catch (e) { resolve({ status: res.statusCode, j: { raw: String(b).slice(0, 300) } }); } }); }
    );
    r.on("timeout", () => r.destroy(new Error("pub timeout 20s")));
    r.on("error", reject);
    if (data) r.write(data);
    r.end();
  });
}
// ---- 内部面: 环回 http + Bearer INTERNAL_TOKEN (loopback-only) ----
function intReq(method, fullPath) {
  return new Promise((resolve, reject) => {
    const r = http.request(
      { host: "127.0.0.1", port: 4460, path: fullPath, method, headers: { Authorization: "Bearer " + IT }, timeout: 15000 },
      (res) => { let b = ""; res.on("data", (c) => (b += c)); res.on("end", () => { try { resolve({ status: res.statusCode, j: JSON.parse(b) }); } catch (e) { resolve({ status: res.statusCode, j: { raw: String(b).slice(0, 300) } }); } }); }
    );
    r.on("timeout", () => r.destroy(new Error("int timeout 15s")));
    r.on("error", reject);
    r.end();
  });
}

let pass = 0, fail = 0;
const ck = (n, cond, d) => { if (cond) { pass++; console.log("PASS " + n); } else { fail++; console.log("FAIL " + n + " :: " + JSON.stringify(d)); } };

// ---- 随机测试材料 ----
const ALNUM = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const rnd = (n) => { let s = ""; for (let i = 0; i < n; i++) s += ALNUM[crypto.randomInt(0, ALNUM.length)]; return s; };
const AES = rnd(43);              // EncodingAESKey 恰好 43 位
const CORP = "ww" + rnd(14);      // corpid: ww + 14 位 (落在 8~32)
const MSGTOKEN = rnd(16);
const APPSECRET = rnd(20);
const KB_Q = "qy验收问题" + rnd(4);

(async () => {
  let tid = null, code = null;
  try {
    // A1 建 qywx 租户 (corpid=ww+随机、aeskey=43随机、token、secret、agentid)
    const a1 = await pubReq("POST", "/api/gzh/tenant/save", {
      kind: "qywx", name: "qy验收号", original_id: CORP, msg_token: MSGTOKEN, appsecret: APPSECRET,
      qy_aes_key: AES, config: { system_prompt: "qy人设", qy_agentid: "1000001" },
    });
    ck("A1 建qywx租户200", a1.status === 200 && a1.j && a1.j.success && a1.j.id, a1.j);
    tid = a1.j && a1.j.id; code = a1.j && a1.j.code;

    // A2 列表回显 kind/corpid 但无 secret
    const a2 = await pubReq("GET", "/api/gzh/tenants", null);
    const row = (a2.j && a2.j.data ? a2.j.data : []).find((x) => x.id === tid);
    const noSecretField = row ? Object.keys(row).every((k) => !/secret/i.test(k) || k === "secret_set") : false;
    ck("A2 列表 kind=qywx", !!row && row.kind === "qywx", row);
    ck("A2b 列表 original_id=corpid", !!row && row.original_id === CORP, row && row.original_id);
    ck("A2c 列表无 secret 明文字段(仅 secret_set)", !!row && noSecretField, row && Object.keys(row));
    ck("A2d 列表 secret_set=true", !!row && row.secret_set === true, row);

    // A3 编辑传空 secret/aes/token → 保留; 内部 snapshot 含 kind=qywx 且 aes_key 正确且无 secret 字段
    const a3 = await pubReq("POST", "/api/gzh/tenant/save", { id: tid, name: "qy验收号改", original_id: CORP, msg_token: "", appsecret: "", qy_aes_key: "" });
    ck("A3 空secret编辑200", a3.status === 200 && a3.j && a3.j.success, a3.j);
    const snapA = await intReq("GET", "/internal/gzh/snapshot");
    const tsnap = (snapA.j && snapA.j.tenants ? snapA.j.tenants : []).find((x) => x.code === code);
    const snapNoSecret = tsnap ? Object.keys(tsnap).every((k) => !/secret|cipher/i.test(k)) : false;
    ck("A3b snapshot kind=qywx", !!tsnap && tsnap.kind === "qywx", tsnap && tsnap.kind);
    ck("A3c snapshot aes_key=原值(空编辑=保留)", !!tsnap && tsnap.aes_key === AES, tsnap && String(tsnap.aes_key).length);
    ck("A3d snapshot msg_token 保留(空编辑)", !!tsnap && tsnap.msg_token === MSGTOKEN, tsnap && "masked");
    ck("A3e snapshot 无 secret/cipher 字段", !!tsnap && snapNoSecret, tsnap && Object.keys(tsnap));

    // A4 kb/upsert channels="qywx" 成功且 snapshot kb 行带 channels
    const a4 = await pubReq("POST", "/api/gzh/kb/upsert", { tenant_id: tid, entries: [{ q: KB_Q, a: "qy答案", keywords: "qy,验收", channels: "qywx" }] });
    ck("A4 kb upsert inserted=1", a4.status === 200 && a4.j && a4.j.inserted === 1, a4.j);
    const snapB = await intReq("GET", "/internal/gzh/snapshot");
    const tb = (snapB.j && snapB.j.tenants ? snapB.j.tenants : []).find((x) => x.code === code);
    const kbRow = tb && (tb.kb || []).find((k) => k.q === KB_Q);
    ck("A4b snapshot kb 行 channels=qywx", !!kbRow && kbRow.channels === "qywx", kbRow);

    // A5 非法: 42位aeskey拒、corpid非ww拒、kind改gzh拒
    const badAes = AES.slice(0, 42);
    const a5a = await pubReq("POST", "/api/gzh/tenant/save", { kind: "qywx", name: "bad-aes", original_id: "ww" + rnd(12), msg_token: rnd(16), appsecret: rnd(16), qy_aes_key: badAes });
    ck("A5 42位aeskey 拒400", a5a.status === 400, a5a);
    const a5b = await pubReq("POST", "/api/gzh/tenant/save", { kind: "qywx", name: "bad-corp", original_id: "zx" + rnd(12), msg_token: rnd(16), appsecret: rnd(16), qy_aes_key: AES });
    ck("A5b corpid非ww 拒400", a5b.status === 400, a5b);
    const a5c = await pubReq("POST", "/api/gzh/tenant/save", { id: tid, kind: "gzh", name: "qy验收号改", original_id: CORP });
    ck("A5c kind改gzh 拒400", a5c.status === 400, a5c);

    // A6 /internal/gzh/qy_token 对不存在 code=404 (真租户会真调 qyapi 失败=预期, 不断言)
    const a6 = await intReq("GET", "/internal/gzh/qy_token?code=nosuch99");
    ck("A6 qy_token 不存在code=404", a6.status === 404, a6);
    try {
      const real = await intReq("GET", "/internal/gzh/qy_token?code=" + encodeURIComponent(String(code)));
      console.log("INFO A6b 真租户 qy_token 状态=" + real.status + " (corpid/secret 为假值, 502 属预期, 不断言)");
    } catch (e) { console.log("INFO A6b 真租户 qy_token 调用异常(网络/超时), 不断言: " + e.message); }

    // A7 删除租户级联清 kb
    const a7 = await pubReq("POST", "/api/gzh/tenant/delete", { id: tid });
    ck("A7 删除200", a7.status === 200 && a7.j && a7.j.deleted, a7.j);
    ck("A7b 级联清 kb>=1", a7.j && a7.j.kb_deleted >= 1, a7.j);
  } finally {
    // 清理: 硬删测试 uid 名下全部 kb + 租户 (A5 非法均未落库; 兜底崩溃残留)
    try {
      const MP = grepEnv(AUTH_ENV, "MYSQL_PASSWORD");
      execFileSync("mysql", ["-u", "weikeai_license_user", "-p" + MP, "weikeai_license", "-e",
        "DELETE FROM GzhKb WHERE TenantId IN (SELECT Id FROM GzhTenants WHERE UserId=888801); DELETE FROM GzhTenants WHERE UserId=888801;"]);
      console.log("CLEANUP-DONE");
    } catch (e) { console.error("CLEANUP-ERR " + e.message); }
  }
  console.log(`==== ${pass} PASS / ${fail} FAIL ====`);
  process.exit(fail ? 1 : 0);
})().catch((e) => { console.error("RUNNER-ERR " + e.message); process.exit(2); });
