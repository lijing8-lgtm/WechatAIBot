// P2 热修实弹验收 (ECS 跑): auth /api/gzh/* JWT 路由首次真枪 + 「msg_token 留空=保留」自证
// 手法: 用 JWT_SECRET 铸一次性账号 uid=888801 的 HS256 JWT (auth 本地解签不查库), 测完 SQL 清行。
// 敏感值只 grep 单行; 断言全可复算。exit 0=全过。
const http = require("http");
const crypto = require("crypto");
const { execFileSync } = require("child_process");

function grepEnv(file, key) {
  const t = execFileSync("grep", ["-m1", key + "=", file], { encoding: "utf8" });
  return t.split("=").slice(1).join("=").trim();
}
const SECRET = grepEnv("/opt/wechatbot-auth/.env", "JWT_SECRET");
const IT = grepEnv("/opt/wechatbot-ai/.env", "INTERNAL_TOKEN");
const b64u = (b) => Buffer.from(typeof b === "string" ? b : JSON.stringify(b)).toString("base64url");
const jwt = b64u({ alg: "HS256", typ: "JWT" }) + "." + b64u(JSON.stringify({ user_id: 888801, sub: "888801", phone: "00000000000", iat: Math.floor(Date.now() / 1000), exp: Math.floor(Date.now() / 1000) + 3600 })) + "." +
  crypto.createHmac("sha256", SECRET).update(b64u({ alg: "HS256", typ: "JWT" }) + "." + b64u(JSON.stringify({ user_id: 888801, sub: "888801", phone: "00000000000", iat: Math.floor(Date.now() / 1000), exp: Math.floor(Date.now() / 1000) + 3600 }))).digest("base64url");

function req(method, path, body, token, itToken) {
  return new Promise((resolve, reject) => {
    const data = body ? JSON.stringify(body) : null;
    const r = http.request(
      { host: "127.0.0.1", port: path.startsWith("/internal") && itToken ? 4460 : 4460, path, method,
        headers: Object.assign({ "Content-Type": "application/json" },
          data ? { "Content-Length": Buffer.byteLength(data) } : {},
          itToken ? { Authorization: "Bearer " + IT } : { Authorization: "Bearer " + token }) },
      (res) => { let b = ""; res.on("data", (c) => (b += c)); res.on("end", () => { try { resolve({ status: res.statusCode, j: JSON.parse(b) }); } catch { resolve({ status: res.statusCode, j: { raw: b.slice(0, 200) } }); } }); }
    );
    r.on("error", reject);
    if (data) r.write(data);
    r.end();
  });
}
let pass = 0, fail = 0;
const ck = (n, cond, d) => { if (cond) { pass++; console.log("PASS " + n); } else { fail++; console.log("FAIL " + n + " :: " + JSON.stringify(d)); } };

(async () => {
  // A1 新建租户 (带 token)
  const s1 = await req("POST", "/api/gzh/tenant/save", { name: "验收测试号", original_id: "gh_acctestv2", msg_token: "origToken123456", config: { system_prompt: "测试人设" } }, jwt);
  ck("A1 save新建200", s1.status === 200 && s1.j.success, s1.j);
  const tid = s1.j.id;
  ck("A1b 回 callback_url", String(s1.j.callback_url || "").includes("/wechatbot/gzh/callback/"), s1.j);

  // A2 ★热修自证: 更新时 msg_token 留空 → 库里 MsgToken 保持原值
  const s2 = await req("POST", "/api/gzh/tenant/save", { id: tid, name: "验收测试号改", original_id: "gh_acctestv2", msg_token: "", config: { system_prompt: "测试人设v2", human_keys: ["店主"] } }, jwt);
  ck("A2 空token更新200(热修主案)", s2.status === 200 && s2.j.success, s2.j);
  const snap = await req("GET", "/internal/gzh/snapshot", null, null, true);
  const t2 = (snap.j.tenants || []).find((x) => x.original_id === "gh_acctestv2");
  ck("A2b 快照内 token 未被抹掉", t2 && t2.msg_token === "origToken123456", t2 && t2.msg_token);
  ck("A2c 快照 config 已更新", t2 && t2.config && t2.config.system_prompt === "测试人设v2", t2 && t2.config);

  // A3 更新时显式传新 token → 覆盖 (换 token 通道不能被热修堵死)
  const s3 = await req("POST", "/api/gzh/tenant/save", { id: tid, name: "验收测试号改", original_id: "gh_acctestv2", msg_token: "newToken789012" }, jwt);
  const snap2 = await req("GET", "/internal/gzh/snapshot", null, null, true);
  const t3 = (snap2.j.tenants || []).find((x) => x.original_id === "gh_acctestv2");
  ck("A3 显式新token生效", s3.status === 200 && t3 && t3.msg_token === "newToken789012", t3 && t3.msg_token);

  // A4 kb 全流程: upsert→list→publish→delete
  const u1 = await req("POST", "/api/gzh/kb/upsert", { tenant_id: tid, entries: [{ q: "验收问题一", a: "答案一", keywords: "验收,问题一" }, { q: "验收问题二", a: "答案二", keywords: "" }] }, jwt);
  ck("A4 upsert 2条", u1.status === 200 && u1.j.inserted === 2, u1.j);
  const kl = await req("GET", "/api/gzh/kb?tenant_id=" + tid + "&offset=0&limit=50", null, jwt);
  ck("A4b kb list total=2", kl.j.data && kl.j.data.total === 2, kl.j.data);
  const id1 = kl.j.data.rows[0].id;
  const del = await req("POST", "/api/gzh/kb/delete", { tenant_id: tid, ids: [id1] }, jwt);
  ck("A4c kb delete 1", del.status === 200 && del.j.deleted === 1, del.j);
  const pu = await req("POST", "/api/gzh/tenant/publish", { id: tid }, jwt);
  ck("A4d publish bump", pu.status === 200 && pu.j.kb_version === 2, pu.j);

  // A5 归属闸: 换个 uid 的 JWT 看不到这个租户
  const jwtB = b64u({ alg: "HS256", typ: "JWT" }) + "." + b64u(JSON.stringify({ user_id: 888802, sub: "888802", phone: "x", iat: Math.floor(Date.now() / 1000), exp: Math.floor(Date.now() / 1000) + 600 })) + "." +
    crypto.createHmac("sha256", SECRET).update(b64u({ alg: "HS256", typ: "JWT" }) + "." + b64u(JSON.stringify({ user_id: 888802, sub: "888802", phone: "x", iat: Math.floor(Date.now() / 1000), exp: Math.floor(Date.now() / 1000) + 600 }))).digest("base64url");
  const cross = await req("GET", "/api/gzh/kb?tenant_id=" + tid + "&offset=0&limit=50", null, jwtB);
  ck("A5 跨账号读被拒404", cross.status === 404, cross);

  // A6 industries 透传 ai
  const ind = await req("GET", "/api/gzh/industries", null, jwt);
  ck("A6 industries 数组含包", ind.status === 200 && Array.isArray(ind.j.data) && ind.j.data.length >= 3, ind.j && ind.j.data && ind.j.data.length);

  // 清理: SQL 删测试行 (租户+kb), 桥下轮快照自然消失
  execFileSync("mysql", ["-u", "weikeai_license_user", "-p" + grepEnv("/opt/wechatbot-auth/.env", "MYSQL_PASSWORD"), "weikeai_license", "-e", "DELETE FROM GzhKb WHERE TenantId=" + tid + "; DELETE FROM GzhTenants WHERE Id=" + tid + ";"]);
  console.log("CLEANUP-DONE");
  console.log(`==== ${pass} PASS / ${fail} FAIL ====`);
  process.exit(fail ? 1 : 0);
})().catch((e) => { console.error("RUNNER-ERR " + e.message); process.exit(2); });
