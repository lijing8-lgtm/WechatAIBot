// gzh-admin.js —— 公众号模块 P1 · ECS 运维 CLI (契约 docs/gzh-p1-contract-20260930.md §9 部署序最后一步 "自营号行 seed")
// 只在 ECS 上跑 (直连本机 MySQL / 本机 auth 端口), 不进公网链路。
// env 读取机制照 server.js 头部: require("dotenv").config() —— 请在服务目录下执行
//   (systemd 起的服务本身带 EnvironmentFile, cron/手工跑时靠同目录 .env; MYSQL_* / INTERNAL_TOKEN / GZH_SECRET_KEY 同一份配置)。
//
// 用法:
//   node src/gzh-admin.js tenant-upsert --user-id <uid> --name <显示名> [--config-file <cfg.json>]
//       ↑ 非敏感参数走 argv; 敏感值一律走环境变量 (绝不出现在命令行/ps 历史):
//         GZH_SEED_ORIGINAL_ID   gh_xxx 原始ID (必填, 也是 upsert 的定位键)
//         GZH_SEED_MSG_TOKEN     开发者平台消息 Token (必填)
//         GZH_SEED_APPID         可选 AppID
//         GZH_SEED_APPSECRET     可选 AppSecret 明文 → 用 GZH_SECRET_KEY 加密后入库, 不回显
//         GZH_SEED_KIND          v5.9.50 可选 "gzh"(缺省)|"qywx"; 已建租户 kind 不可改 (与 server.js 同闸)
//         GZH_SEED_AES_KEY       v5.9.50 kind=qywx 播种必填: EncodingAESKey (恰好 43 位 [A-Za-z0-9]) → 存 QyAesKey 列;
//                                更新时留空=保留存量 (与 token/secret 同构), 仅 qywx 行写入, Kind 列不进 UPDATE
//       upsert 语义: OriginalId 已存在 → 更新 (appsecret 缺省=保留旧值); 不存在 → 新建 (自动生成 8 位 Code,
//       并套用与 API 相同的 ≤5 租户闸; UserId=0 自营不受闸)。输出 id/code/callback_url, msg_token 打码。
//   node src/gzh-admin.js kb-bulk <tenant_id> <entries.json>
//       entries.json = [{q,a,keywords?,channels?,id?}, ...] 或 {"entries":[...]} —— 无 50 条/批闸 (那是 API 面),
//       但保留逐条闸 (Q≤500/A≤2000/Keywords≤500; channels=gzh,qywx 逗号分隔 ≤32, 缺省 gzh —— 与 server.js 8.5
//       同口径, 两处改动必须同步) 与每租户 ≤2000 条闸; 不 bump KbVersion (发布是显式动作)。
//   node src/gzh-admin.js snapshot-check
//       GET 本机 auth /internal/gzh/snapshot (Bearer INTERNAL_TOKEN, 环回) → 打印 version/租户数/各租户条目数,
//       绝不打印 msg_token/config 正文。
//   node src/gzh-admin.js license-check <uid>
//       GET 本机 auth /internal/gzh/license/<uid> → 原样打印 {plan,active,activated_at,reason}。
//
// 例:
//   GZH_SEED_ORIGINAL_ID=gh_deadbeef GZH_SEED_MSG_TOKEN=abcd node src/gzh-admin.js tenant-upsert --user-id 0 --name 自营号
//   node src/gzh-admin.js kb-bulk 7 ./kb-seed.json
//   node src/gzh-admin.js snapshot-check
//   node src/gzh-admin.js license-check 123

require("dotenv").config();
const crypto = require("crypto");
const fs = require("fs");
const http = require("http");
const path = require("path");
const mysql = require("mysql2/promise");

const PORT = parseInt(process.env.PORT || "4460");
const INTERNAL_TOKEN = process.env.INTERNAL_TOKEN || "";
const GZH_CALLBACK_BASE = "https://dingdang.asia/wechatbot/gzh/callback/";
const GZH_TENANT_MAX = 5;
const GZH_KB_MAX_PER_TENANT = 2000;
const GZH_Q_MAX = 500;
const GZH_A_MAX = 2000;
const GZH_KW_MAX = 500;
const GZH_CHANNELS_MAX = 32; // 同 server.js: Channels 列宽 varchar(32)
const GZH_CHANNELS_RE = /^(gzh|qywx)(,(gzh|qywx))*$/; // gzh=公众号 qywx=企业微信(预留), 逗号分隔 —— 两处改动必须同步
// v5.9.50 企业微信(微信客服)通道: qywx 租户复用 GzhTenants 行 (Kind='qywx', QyAesKey=EncodingAESKey) —— 与 server.js 同口径, 两处改动必须同步
const GZH_CORPID_RE = /^ww[A-Za-z0-9_-]{8,32}$/; // corpid: ww 开头 + 8~32 位
const GZH_AESKEY_RE = /^[A-Za-z0-9]{43}$/; // EncodingAESKey: 恰好 43 位
const lenChar = (s) => Array.from(String(s == null ? "" : s)).length;
const mask = (s) => (s ? String(s).slice(0, 3) + "****" + String(s).slice(-2) : "(空)");

// 与 server.js gzhChannelsOf 同形状: 缺省/null/'' → "gzh"; 去全部空格后校验; 非法返回 null —— 两处改动必须同步
function gzhChannelsOf(raw) {
  const s = String(raw == null ? "" : raw).replace(/\s+/g, "") || "gzh";
  if (s.length > GZH_CHANNELS_MAX || !GZH_CHANNELS_RE.test(s)) return null;
  return s;
}

// 与 server.js 同形状: base64(iv):base64(tag):base64(cipher) —— 两处改动必须同步
function gzhEncrypt(plain) {
  const keyBuf = Buffer.from(String(process.env.GZH_SECRET_KEY || ""), "base64");
  if (keyBuf.length !== 32) throw new Error("需要 GZH_SECRET_KEY (32B base64, openssl rand -base64 32) 才能存 AppSecret");
  const iv = crypto.randomBytes(12);
  const c = crypto.createCipheriv("aes-256-gcm", keyBuf, iv);
  const enc = Buffer.concat([c.update(String(plain), "utf8"), c.final()]);
  return `${iv.toString("base64")}:${c.getAuthTag().toString("base64")}:${enc.toString("base64")}`;
}
const GZH_CODE_ALPHABET = "abcdefghjkmnpqrstuvwxyz23456789";
function gzhGenCode() {
  let s = "";
  for (let i = 0; i < 8; i++) s += GZH_CODE_ALPHABET[crypto.randomInt(0, GZH_CODE_ALPHABET.length)];
  return s;
}

const pool = mysql.createPool({
  host: process.env.MYSQL_HOST || "127.0.0.1",
  port: parseInt(process.env.MYSQL_PORT || "3306"),
  user: process.env.MYSQL_USER || "weikeai_license_user",
  password: process.env.MYSQL_PASSWORD, // 照 server.js: 无默认值
  database: process.env.MYSQL_DATABASE || "weikeai_license",
  connectionLimit: 2,
  charset: "utf8mb4",
});

function parseFlags(argv) {
  const out = {};
  for (const a of argv) {
    if (!a.startsWith("--")) continue;
    const eq = a.indexOf("=");
    if (eq > 0) out[a.slice(2, eq)] = a.slice(eq + 1);
    else out[a.slice(2)] = true;
  }
  return out;
}

function httpGetLoopback(p) {
  return new Promise((resolve, reject) => {
    if (!INTERNAL_TOKEN) return reject(new Error("INTERNAL_TOKEN 未配置, internal 口会 503"));
    const req = http.request(
      { host: "127.0.0.1", port: PORT, path: p, method: "GET", headers: { Authorization: "Bearer " + INTERNAL_TOKEN }, timeout: 5000 },
      (r) => {
        let body = "";
        r.on("data", (c) => (body += c));
        r.on("end", () => (r.statusCode === 200 ? resolve(body) : reject(new Error(`HTTP ${r.statusCode}: ${body.slice(0, 200)}`))));
      }
    );
    req.on("timeout", () => req.destroy(new Error("timeout 5s (auth 服务没起?)")));
    req.on("error", reject);
    req.end();
  });
}

// ---------------------------------------------------------------- tenant-upsert
async function cmdTenantUpsert(flags) {
  const userId = Number(flags["user-id"]);
  const name = String(flags.name || "").trim();
  const originalId = String(process.env.GZH_SEED_ORIGINAL_ID || "").trim();
  const msgToken = String(process.env.GZH_SEED_MSG_TOKEN || "").trim();
  const appid = String(process.env.GZH_SEED_APPID || "").trim();
  const appsecret = String(process.env.GZH_SEED_APPSECRET || "").trim();
  // v5.9.50: kind / aes_key 播种 (qywx 测试租户)。GZH_SEED_KIND 未显式给 → 缺省 gzh。
  const kindRaw = process.env.GZH_SEED_KIND;
  const hasKind = kindRaw != null && String(kindRaw).trim() !== "";
  const kind = (hasKind ? String(kindRaw).trim().toLowerCase() : "gzh");
  const aesKey = String(process.env.GZH_SEED_AES_KEY || "").trim();
  if (!Number.isInteger(userId) || userId < 0) throw new Error("--user-id 必填整数 (0=自营)");
  if (!name || lenChar(name) > 64) throw new Error("--name 必填 (≤64)");
  if (!originalId || lenChar(originalId) > 64) throw new Error("环境变量 GZH_SEED_ORIGINAL_ID 必填");
  if (!msgToken || lenChar(msgToken) > 64) throw new Error("环境变量 GZH_SEED_MSG_TOKEN 必填");
  if (hasKind && kind !== "gzh" && kind !== "qywx") throw new Error("GZH_SEED_KIND 只能是 gzh 或 qywx");
  let configJson = null;
  if (flags["config-file"]) {
    const raw = fs.readFileSync(path.resolve(String(flags["config-file"])), "utf8");
    const o = JSON.parse(raw);
    if (!o || typeof o !== "object" || Array.isArray(o)) throw new Error("config-file 必须是 JSON 对象 (§2 形状)");
    configJson = JSON.stringify(o);
  }

  const [exist] = await pool.query("SELECT Id, Code, Kind FROM GzhTenants WHERE OriginalId = ? LIMIT 1", [originalId]);
  // 生效 kind: 更新=存量 (kind 不可改, 只挑校验规则); 新建=请求值
  const effKind = exist.length > 0 ? (String(exist[0].Kind) === "qywx" ? "qywx" : "gzh") : kind;
  if (exist.length > 0 && hasKind && kind !== effKind)
    throw new Error("已建租户不允许修改 kind (GZH_SEED_KIND 与存量 Kind 不一致)");

  // qywx 专属校验 (与 server.js /tenant/save 同口径)
  if (effKind === "qywx") {
    if (!GZH_CORPID_RE.test(originalId)) throw new Error("kind=qywx: GZH_SEED_ORIGINAL_ID 必须是合法 corpid (ww 开头 8~32 位)");
    if (configJson != null) {
      const ag = JSON.parse(configJson).qy_agentid;
      if (ag != null && String(ag).trim() !== "" && !/^\d{1,12}$/.test(String(ag).trim()))
        throw new Error("kind=qywx: config.qy_agentid 必须是数字串且 ≤12 位");
    }
    if (exist.length === 0) {
      // 新建 qywx: aes + appsecret 必填 (更新时 aes 空=保留, appsecret 空=保留)
      if (!GZH_AESKEY_RE.test(aesKey)) throw new Error("kind=qywx 播种: GZH_SEED_AES_KEY 必须是恰好 43 位 [A-Za-z0-9]");
      if (!appsecret) throw new Error("kind=qywx 播种: GZH_SEED_APPSECRET 必填 (编辑时可留空=保留)");
    } else if (aesKey !== "" && !GZH_AESKEY_RE.test(aesKey)) {
      throw new Error("kind=qywx: GZH_SEED_AES_KEY 非空时必须是恰好 43 位 [A-Za-z0-9]");
    }
  }

  const cipher = appsecret ? gzhEncrypt(appsecret) : null; // 明文只在这一步存在, 加密后立即丢弃

  if (exist.length > 0) {
    const sets = ["Name = ?", "MsgToken = ?", "AppId = ?", "Status = 1"]; // 运维 upsert 顺带复活停用行
    const vals = [name, msgToken, appid];
    if (configJson != null) { sets.push("ConfigJson = ?"); vals.push(configJson); }
    if (cipher) { sets.push("AppSecretCipher = ?"); vals.push(cipher); } // 缺省=保留旧值
    // v5.9.50: qy_aes_key 空=保留 (与 token/secret 同构), 仅 qywx 行写; Kind 永不进 UPDATE (不可变)
    if (effKind === "qywx" && aesKey !== "") { sets.push("QyAesKey = ?"); vals.push(aesKey); }
    vals.push(exist[0].Id);
    await pool.query(`UPDATE GzhTenants SET ${sets.join(", ")} WHERE Id = ?`, vals);
    console.log(`[tenant-upsert] 更新 id=${exist[0].Id} kind=${effKind} name=${name} original=${originalId} msgToken=${mask(msgToken)} secretTouched=${!!cipher} aesTouched=${effKind === "qywx" && aesKey !== ""}`);
    console.log(`  code=${exist[0].Code} callback_url=${GZH_CALLBACK_BASE}${exist[0].Code}`);
    return;
  }
  if (userId > 0) {
    const [[{ cnt }]] = await pool.query("SELECT COUNT(*) AS cnt FROM GzhTenants WHERE UserId = ?", [userId]);
    if (cnt >= GZH_TENANT_MAX) throw new Error(`user ${userId} 名下已有 ${cnt} 租户 (> ${GZH_TENANT_MAX}) — API 同闸`);
  }
  for (let i = 0; i < 8; i++) {
    const code = gzhGenCode();
    try {
      const [r] = await pool.query(
        `INSERT INTO GzhTenants (UserId, OriginalId, Code, Name, AppId, AppSecretCipher, MsgToken, Status, ConfigJson, KbVersion, Kind, QyAesKey)
         VALUES (?, ?, ?, ?, ?, ?, ?, 1, ?, 1, ?, ?)`,
        [userId, originalId, code, name, appid, cipher, msgToken, configJson != null ? configJson : "{}", kind, kind === "qywx" ? aesKey : ""]
      );
      console.log(`[tenant-upsert] 新建 id=${r.insertId} userId=${userId} kind=${kind} name=${name} original=${originalId} msgToken=${mask(msgToken)} secretSet=${!!cipher} aesLen=${kind === "qywx" ? aesKey.length : 0}`);
      console.log(`  code=${code} callback_url=${GZH_CALLBACK_BASE}${code}`);
      return;
    } catch (e) {
      if (e && e.code === "ER_DUP_ENTRY") {
        if (String(e.message).includes("UX_GzhTenants_Code")) continue;
        throw new Error("唯一键冲突: " + e.message);
      }
      throw e;
    }
  }
  throw new Error("Code 连续 8 次撞唯一索引, 请重试");
}

// ---------------------------------------------------------------- kb-bulk
async function cmdKbBulk(tenantIdRaw, jsonFile) {
  const tid = Number(tenantIdRaw);
  if (!(tid > 0)) throw new Error("用法: kb-bulk <tenant_id> <entries.json>");
  if (!jsonFile) throw new Error("用法: kb-bulk <tenant_id> <entries.json>");
  const [ts] = await pool.query("SELECT Id FROM GzhTenants WHERE Id = ? LIMIT 1", [tid]);
  if (!ts.length) throw new Error(`租户 ${tid} 不存在`);
  const parsed = JSON.parse(fs.readFileSync(path.resolve(jsonFile), "utf8"));
  const entries = Array.isArray(parsed) ? parsed : parsed && Array.isArray(parsed.entries) ? parsed.entries : null;
  if (!entries || !entries.length) throw new Error("entries.json = [{q,a,keywords?,id?},...] 或 {\"entries\":[...]}, 且非空");
  // 逐条闸 (同 API 口径); CLI 无 50 条/批限制 (那是 HTTP 面的)
  entries.forEach((e0, i) => {
    const q = String((e0 || {}).q == null ? "" : e0.q).trim();
    const a = String((e0 || {}).a == null ? "" : e0.a).trim();
    const kws = String((e0 || {}).keywords == null ? "" : e0.keywords).trim();
    if (!q || lenChar(q) > GZH_Q_MAX) throw new Error(`第 ${i + 1} 条: q 必填 (≤${GZH_Q_MAX})`);
    if (!a || lenChar(a) > GZH_A_MAX) throw new Error(`第 ${i + 1} 条: a 必填 (≤${GZH_A_MAX} 字)`);
    if (lenChar(kws) > GZH_KW_MAX) throw new Error(`第 ${i + 1} 条: keywords ≤${GZH_KW_MAX}`);
    // channels 闸 (同 server.js 8.5 口径: 去空格枚举正则 + ≤32; 缺省 gzh) —— 两处改动必须同步
    if (gzhChannelsOf((e0 || {}).channels) == null)
      throw new Error(`第 ${i + 1} 条: channels 非法 (允许 gzh,qywx 逗号分隔, ≤${GZH_CHANNELS_MAX})`);
  });
  const [[{ cnt }]] = await pool.query("SELECT COUNT(*) AS cnt FROM GzhKb WHERE TenantId = ?", [tid]);
  if (cnt + entries.length > GZH_KB_MAX_PER_TENANT)
    throw new Error(`租户 ${tid} 现有 ${cnt} 条, 再灌 ${entries.length} 条将超上限 ${GZH_KB_MAX_PER_TENANT}`);
  let inserted = 0, replaced = 0, unchanged = 0;
  for (const e0 of entries) {
    const q = String(e0.q).trim(), a = String(e0.a).trim(), kws = String(e0.keywords == null ? "" : e0.keywords).trim();
    const ch = gzhChannelsOf(e0.channels) || "gzh"; // 预检已保证合法, ||"gzh" 仅类型兜底
    if (e0.id != null && e0.id !== "") {
      const [r] = await pool.query("UPDATE GzhKb SET Q = ?, A = ?, Keywords = ?, Channels = ? WHERE Id = ? AND TenantId = ?", [q, a, kws, ch, Number(e0.id), tid]);
      if (!r.affectedRows) throw new Error(`条目 id=${e0.id} 不存在或不在租户 ${tid} 下`);
      replaced++;
      continue;
    }
    // 整体覆盖语义 (同 server.js 8.5): 同条重推时渠道以本次为准, Channels 与 A/Keywords 一样进 ODKU
    const [r] = await pool.query(
      `INSERT INTO GzhKb (TenantId, Q, A, Keywords, Channels) VALUES (?, ?, ?, ?, ?)
       ON DUPLICATE KEY UPDATE A = VALUES(A), Keywords = VALUES(Keywords), Channels = VALUES(Channels)`,
      [tid, q, a, kws, ch]
    );
    if (r.affectedRows === 1) inserted++;
    else if (r.affectedRows === 2) replaced++;
    else unchanged++;
  }
  console.log(`[kb-bulk] tenant=${tid} inserted=${inserted} replaced=${replaced} unchanged=${unchanged} (KbVersion 不动 — 发布是显式动作)`);
}

// ---------------------------------------------------------------- snapshot-check
async function cmdSnapshotCheck() {
  const body = await httpGetLoopback("/internal/gzh/snapshot");
  const snap = JSON.parse(body);
  const totalKb = (snap.tenants || []).reduce((n, t) => n + (t.kb ? t.kb.length : 0), 0);
  console.log(`[snapshot-check] version=${snap.version} tenants=${(snap.tenants || []).length} kb_rows=${totalKb}`);
  for (const t of snap.tenants || []) {
    // 只打行数级信息; msg_token/config 正文绝不外打到终端日志
    // v5.9.50: kind 与 aes_key 存在性 (aes_key 脱敏 → 只显示长度, 不打值)
    console.log(`  code=${t.code} kind=${t.kind || "gzh"} original=${t.original_id} user_id=${t.user_id} kb=${(t.kb || []).length} msg_token=${mask(t.msg_token)} aes_key_len=${(t.aes_key || "").length}`);
  }
}

// ---------------------------------------------------------------- license-check
async function cmdLicenseCheck(uidRaw) {
  const uid = Number(uidRaw);
  if (!Number.isInteger(uid) || uid <= 0) throw new Error("用法: license-check <uid>");
  const body = await httpGetLoopback(`/internal/gzh/license/${uid}`);
  console.log(`[license-check] uid=${uid} →`);
  console.log(JSON.stringify(JSON.parse(body), null, 2));
}

// ---------------------------------------------------------------- main
(async () => {
  const [, , cmd, ...rest] = process.argv;
  try {
    if (cmd === "tenant-upsert") await cmdTenantUpsert(parseFlags(rest));
    else if (cmd === "kb-bulk") await cmdKbBulk(rest[0], rest[1]);
    else if (cmd === "snapshot-check") await cmdSnapshotCheck();
    else if (cmd === "license-check") await cmdLicenseCheck(rest[0]);
    else {
      console.log("用法: node src/gzh-admin.js <tenant-upsert|kb-bulk|snapshot-check|license-check> ... (详见文件头注释)");
      process.exitCode = cmd ? 1 : 0;
    }
  } catch (e) {
    console.error("[gzh-admin] FAIL:", e.message);
    process.exitCode = 1;
  } finally {
    await pool.end().catch(() => {});
  }
})();
