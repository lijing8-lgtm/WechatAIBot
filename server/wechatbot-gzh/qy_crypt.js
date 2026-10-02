// qy_crypt.js v5.9.51 (2026-09-30): +verifyGetAny(两段式绑定: 验签解密同 verifyGet 但不比对 receiveid, 交调用方判格式)
// qy_crypt.js v5.9.51 (2026-09-30): 企业微信回调加解密(微信客服 kf 通道) —— 纯 node crypto, 零依赖 CJS
//   v5.9.51: +verifyGetAny —— 两段式自动绑定 pending 租户用, 同 verifyGet 但不比对 receiveid(契约 docs/qy-autobind-contract-20260930.md §4)。
//   算法=官方 WXBizMsgCrypt 核实: 验签 sha1(sort([token,timestamp,nonce,密文]).join) 小写hex;
//   AES-256-CBC key=Base64Decode(EncodingAESKey+"=") 32字节, iv=key 前16字节;
//   明文=random16 + msg_len(4字节网络序) + msg + receiveid, PKCS7 按块剥除(官方块长32, 兼容16倍数形态)。
//   receiveid 必须==corpid; 全部失败路径(错签/错key/坏padding/长度越界/错receiveid)返回 null 不抛, 调用方直接 403。
const crypto = require("crypto");

function sign(token, timestamp, nonce, encrypt) {
  return crypto.createHash("sha1").update([token || "", timestamp || "", nonce || "", encrypt || ""].sort().join(""), "utf8").digest("hex");
}

function pkcs7Strip(buf) { // 按块剥除: 尾字节 n 即填充长, 1..32(官方块32/16倍数形态同法兼容), 且尾 n 字节全等 n
  if (buf.length === 0 || buf.length % 16 !== 0) throw new Error("qy_pad_len");
  const n = buf[buf.length - 1];
  if (n < 1 || n > 32 || n > buf.length) throw new Error("qy_pad_val");
  for (let i = buf.length - n; i < buf.length; i++) if (buf[i] !== n) throw new Error("qy_pad_body");
  return buf.slice(0, buf.length - n);
}

function decrypt(aesKeyB64, cipherB64) { // → {msg, receiveid}; 坏输入抛异常, verifyGet/decryptPost 层兜成 null
  const key = Buffer.from(String(aesKeyB64) + "=", "base64");
  if (key.length !== 32) throw new Error("qy_bad_aes_key");
  const d = crypto.createDecipheriv("aes-256-cbc", key, key.slice(0, 16));
  d.setAutoPadding(false); // node 自解只认16块, 官方32块形态会 bad decrypt → 手动按块剥
  const plain = pkcs7Strip(Buffer.concat([d.update(Buffer.from(String(cipherB64), "base64")), d.final()]));
  if (plain.length < 20) throw new Error("qy_too_short");
  const len = plain.readUInt32BE(16);
  if (len > plain.length - 20) throw new Error("qy_bad_msg_len");
  return { msg: plain.slice(20, 20 + len).toString("utf8"), receiveid: plain.slice(20 + len).toString("utf8") };
}

function pickTag(xml, tag) { // indexOf CDATA(与 server.js pick 同款判据; 模块自包含, 不反向依赖桥)
  const open = "<" + tag + ">", close = "</" + tag + ">";
  const i = xml.indexOf(open);
  if (i < 0) return null;
  const j = xml.indexOf(close, i);
  let v = xml.slice(i + open.length, j < 0 ? xml.length : j);
  if (v.startsWith("<![CDATA[")) v = v.slice(9, v.lastIndexOf("]]>"));
  return v.trim();
}

function verifyGet(token, aesKeyB64, corpid, query) { // URL 接入验证: echostr=base64密文 → 验签+解密+对 corpid → 明文 | null
  try {
    const echo = query.echostr || "";
    if (!echo) return null;
    if (sign(token, query.timestamp, query.nonce, echo) !== (query.msg_signature || "")) return null;
    const r = decrypt(aesKeyB64, echo);
    if (r.receiveid !== corpid) return null;
    return r.msg;
  } catch { return null; }
}

function verifyGetAny(token, aesKeyB64, query) { // v5.9.51 两段式绑定(pending 租户): 与 verifyGet 同验签+解密, 但**不比对 receiveid**——
  // corpid 此时未知, 由调用方(server.js)拿回 {plain, receiveid} 过格式闸后交 auth 回填。失败路径同 verifyGet 一律 null 不抛。
  try {
    const echo = query.echostr || "";
    if (!echo) return null;
    if (sign(token, query.timestamp, query.nonce, echo) !== (query.msg_signature || "")) return null;
    const r = decrypt(aesKeyB64, echo);
    return { plain: r.msg, receiveid: r.receiveid };
  } catch { return null; }
}

function decryptPost(token, aesKeyB64, corpid, query, xmlBody) { // 消息推送: <xml>..><Encrypt>密文</Encrypt></xml> → {plainXml} | null
  try {
    const enc = pickTag(String(xmlBody || ""), "Encrypt");
    if (!enc) return null;
    if (sign(token, query.timestamp, query.nonce, enc) !== (query.msg_signature || "")) return null;
    const r = decrypt(aesKeyB64, enc);
    if (r.receiveid !== corpid) return null;
    return { plainXml: r.msg };
  } catch { return null; }
}

function decryptPostAny(token, aesKeyB64, query, xmlBody) { // v5.9.53 suite 指令回调: 与 decryptPost 同验签解密, 但不比对 receiveid
  // (第三方应用指令回调的 receiveid 是 suiteid 还是服务商 corpid 以真枪为准 → 桥侧拿回值过白名单 {suiteid, 服务商corpid} 再放行)。
  try {
    const enc = pickTag(String(xmlBody || ""), "Encrypt");
    if (!enc) return null;
    if (sign(token, query.timestamp, query.nonce, enc) !== (query.msg_signature || "")) return null;
    const r = decrypt(aesKeyB64, enc);
    return { plainXml: r.msg, receiveid: r.receiveid };
  } catch { return null; }
}

module.exports = { sign, decrypt, verifyGet, verifyGetAny, decryptPost, decryptPostAny };
