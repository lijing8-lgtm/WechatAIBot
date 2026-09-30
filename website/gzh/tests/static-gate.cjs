/* 控制台静态闸 v2 (2026-09-30 第一性原理重构批):
 *   v1 基础上 — corpid 字面量改判「控制台必须没有」(两段式后控制台不再手收 corpid, 载体原样回传,
 *   格式闸唯一归 auth; 双份校验=漂移温床); 新增 接入/调教拆卡 + 脏标记/发布条 结构断言。 */
const fs = require("fs");
const html = fs.readFileSync("D:/minimax_backup/workspace/WechatAIBot-Rust/website/gzh/index.html", "utf8");
const js = html.match(/<script>([\s\S]*?)<\/script>/)[1];
new Function(js); console.log("syntax OK");
const refs = [...new Set([...js.matchAll(/\$\("([A-Za-z0-9_-]+)"\)/g)].map((x) => x[1]))];
const ids = new Set([...html.matchAll(/id="([A-Za-z0-9_-]+)"/g)].map((x) => x[1]));
const missing = refs.filter((r) => !ids.has(r));
if (missing.length) throw new Error("MISSING IDS: " + missing.join(","));
console.log("id refs:", refs.length, "missing: []");

const auth = fs.readFileSync("D:/minimax_backup/workspace/WechatAIBot-Rust/server/wechatbot-auth/src/server.js", "utf8");
const aCorpid = auth.match(/GZH_CORPID_RE = (\/\^[^;]+\/)/)[1];
if (!aCorpid) throw new Error("auth 缺 GZH_CORPID_RE");
if (js.includes("ww[A-Za-z0-9_-]{8,32}")) throw new Error("控制台仍内联 corpid 正则 (载体化后格式闸唯一归 auth, 双份=漂移)");
const aAes = auth.match(/GZH_AESKEY_RE = (\/\^[^;]+\/)/)[1];
const lit = "/^[A-Za-z0-9]{43}$/";
let n = 0, i = 0;
while ((i = js.indexOf(lit, i)) >= 0) { n++; i++; }
if (n !== 2) throw new Error("AES 闸字面量条数=" + n + " 期望2 (qy新建静默重生成 + qy编辑校验)");
if (lit !== aAes) throw new Error("AES 口径与 auth 不一致");
if (js.includes("agentid") || js.includes("qy_agentid")) throw new Error("控制台仍含 agentid (A契约未落地)");
console.log("corpid 载体化(仅 auth 持闸) + aes 与 auth 逐字一致; agentid 已移除");

for (const k of ["qy_aes_key", "appsecret", "/qy/callback/", 'payload.kind = "qywx"', "channels", "59.110.222.241", "kbChannelsFor", "ww-pending-", "isPending", "s2Show", "resumePending", "s2Poll"])
  if (!js.includes(k)) throw new Error("missing contract: " + k);
console.log("contract literals OK");

/* ── 第一性原理重构结构断言 ── */
// 1) 接入表单不含调教字段: saveTenant 函数体内不得出现 c-prompt/c-subscribe/c-human/c-industry
const fnSlice = (name) => {
  const s = js.indexOf("async function " + name) >= 0 ? js.indexOf("async function " + name) : js.indexOf("function " + name);
  const next = js.indexOf("\nfunction ", s + 1) === -1 ? js.length : Math.min(...[js.indexOf("\nfunction ", s + 1), js.indexOf("\nasync function ", s + 1)].filter((x) => x > s));
  return js.slice(s, next);
};
const st = fnSlice("saveTenant");
for (const k of ["c-prompt", "c-subscribe", "c-human", "c-industry", "c-picurl"]) {
  if (st.includes('$("' + k + '")')) throw new Error("接入表单 saveTenant 仍摸调教字段: " + k);
}
if (!st.includes("config") === false && /config\s*[=:]/.test(st.replace("//", "\n"))) {
  // saveTenant 允许注释里提 config, 但不得发 config 键
  const bodyPart = st.slice(st.indexOf("var payload"));
  if (/"config"|config:/.test(bodyPart)) throw new Error("saveTenant 仍发送 config (调教已拆卡)");
}
// 2) 调教卡存在且只发 config+name+original_id
const sTU = fnSlice("saveTuning");
if (!sTU.includes("config: cfg")) throw new Error("saveTuning 未发 config");
if (sTU.includes("msg_token") || sTU.includes("qy_aes_key") || sTU.includes("appsecret")) throw new Error("saveTuning 不得摸凭据");
// 3) 调教字段从 f-card 区搬到工作区 t-sec: HTML 里 f-card 块内不得有 c-prompt
const fCardStart = html.indexOf('id="f-card"');
const fCardEnd = html.indexOf('id="s2-card"');
if (html.slice(fCardStart, fCardEnd).includes('id="c-prompt"')) throw new Error("调教字段仍在 f-card (未拆卡)");
if (!html.includes('id="t-sec"') || html.indexOf('id="c-prompt"') < html.indexOf('id="t-sec"')) throw new Error("调教区 t-sec 不在工作区");
// 4) 发布状态条 + 脏标记
for (const k of ["gzh_kb_dirty", "refreshPubBar", "dirtyAdd", "dirtyClear", 'id="pub-bar"', "pub-txt", "不发布也会在几分钟内自动生效"])
  if (!js.includes(k) && !html.includes(k)) throw new Error("missing pubbar/dirty: " + k);
// 5) 凭据折叠区存在 (fe-token) 且 pending 载体修复注释在位
if (!html.includes('id="fe-token"')) throw new Error("凭据折叠区 fe-token 缺失");
if (!js.includes("pending 占位串")) throw new Error("pending original_id 载体修复注释缺失 (回归防线)");
console.log("结构断言 OK: 拆卡/调教卡/发布条/脏标记/凭据折叠/pending 载体");

const leaks = [...html.matchAll(/(?:msg_token|appsecret|qy_aes_key|access_token|secret)\s*[:=]\s*["'][A-Za-z0-9_-]{16,}["']/gi)];
if (leaks.length) throw new Error("LEAK: " + leaks[0][0]);
console.log("credential-literal leaks: 0");
console.log("ALL PASS");
