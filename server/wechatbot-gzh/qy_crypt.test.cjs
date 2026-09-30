// qy_crypt.test.cjs v5.9.51: 企微加解密单测 —— 自造加密样本 round-trip + 全失败路径(错签/错key/错receiveid/坏长度) + verifyGetAny(pending 绑定路, 不比对 receiveid)
// 运行: node qy_crypt.test.cjs (直跑无框架; 密钥取确定性字节序列, 篡改样本结果可复算不随机会漂)
const crypto = require("crypto");
const qyc = require("./qy_crypt");

let pass = 0, fail = 0;
function ok(name, cond, detail) {
  if (cond) { pass++; console.log("PASS " + name); }
  else { fail++; console.log("FAIL " + name + " :: " + (detail || "")); }
}

const TOKEN = "QyTokenTESTabc";
const AES = Buffer.from(Array.from({ length: 32 }, (_, i) => (i * 7 + 13) & 0xff)).toString("base64").replace(/=+$/, ""); // 43位
const AES_BAD = Buffer.from(Array.from({ length: 32 }, (_, i) => (i * 5 + 1) & 0xff)).toString("base64").replace(/=+$/, "");
const CORPID = "ww1234567890abcdef";

// encrypt 辅助: 明文=random16 + msg_len(4B网络序) + msg + receiveid, PKCS7 到 block 倍数(官方32, 可传16测兼容)
function encrypt(aesKeyB64, msg, receiveid, block) {
  const key = Buffer.from(String(aesKeyB64) + "=", "base64");
  const bs = block || 32;
  const lenB = Buffer.alloc(4);
  lenB.writeUInt32BE(Buffer.byteLength(msg, "utf8"));
  let buf = Buffer.concat([crypto.randomBytes(16), lenB, Buffer.from(msg, "utf8"), Buffer.from(receiveid, "utf8")]);
  const pad = bs - (buf.length % bs);
  buf = Buffer.concat([buf, Buffer.alloc(pad, pad)]);
  const c = crypto.createCipheriv("aes-256-cbc", key, key.slice(0, 16));
  c.setAutoPadding(false);
  return Buffer.concat([c.update(buf), c.final()]).toString("base64");
}
function signOf(ts, nonce, cipher, token) { return qyc.sign(token || TOKEN, ts, nonce, cipher); }

// 1) sign: 小写hex 且与手算 sha1(sort join) 一致
{
  const ts = "1759219000", nonce = "n1", cipher = "abcDEF==";
  const hand = crypto.createHash("sha1").update([TOKEN, ts, nonce, cipher].sort().join("")).digest("hex");
  const got = qyc.sign(TOKEN, ts, nonce, cipher);
  ok("1 sign 与手算 sha1 一致", got === hand, got + " vs " + hand);
  ok("1b sign 输出 40 位小写hex", /^[0-9a-f]{40}$/.test(got), got);
}

// 2-4) round-trip: 中文消息 verifyGet 明文 + receiveid + decrypt
{
  const plain = "你好企微，事件Token=ETK_中文多字节验证";
  const enc = encrypt(AES, plain, CORPID);
  const q = { msg_signature: signOf("1759219001", "n2", enc), timestamp: "1759219001", nonce: "n2", echostr: enc };
  ok("2 round-trip: verifyGet 还原 echostr 明文(中文)", qyc.verifyGet(TOKEN, AES, CORPID, q) === plain);
  const r = qyc.decrypt(AES, enc);
  ok("3 round-trip: receiveid 还原", r.receiveid === CORPID, r.receiveid);
  ok("4 decrypt: msg_len 按字节(非字符)网络序解析", r.msg === plain, String(r.msg.length) + " vs " + Buffer.byteLength(plain, "utf8"));
}

// 5) 长度整块边界: msg 字节数+16+4+corpid 恰为 32 倍数 → 满块填充仍能剥
{
  const filler = "A".repeat(32 - ((Buffer.byteLength(CORPID, "utf8") + 20) % 32)); // 凑 body%32==0 后再看 pad=32 分支
  const enc = encrypt(AES, filler, CORPID);
  const q = { msg_signature: signOf("1759219002", "n3", enc), timestamp: "1759219002", nonce: "n3", echostr: enc };
  ok("5 整块边界(满 pad)round-trip", qyc.verifyGet(TOKEN, AES, CORPID, q) === filler);
}

// 6) 16 倍数填充形态兼容(任务书口径)
{
  const msg = "<xml><Event><![CDATA[kf_msg_or_event]]></Event></xml>";
  const enc = encrypt(AES, msg, CORPID, 16);
  const body = "<xml><ToUserName><![CDATA[" + CORPID + "]]></ToUserName><Encrypt><![CDATA[" + enc + "]]></Encrypt></xml>";
  const q = { msg_signature: signOf("1759219003", "n4", enc), timestamp: "1759219003", nonce: "n4" };
  const d = qyc.decryptPost(TOKEN, AES, CORPID, q, body);
  ok("6 block16 PKCS7 兼容: decryptPost 还原 plainXml", !!d && d.plainXml === msg, JSON.stringify(d));
}

// 7) 错 key → verifyGet/decryptPost 一律 null (确定性: 固定 key, 乱码尾部过不了 pad/len 闸)
{
  const enc = encrypt(AES, "hello", CORPID);
  const q = { msg_signature: signOf("1759219004", "n5", enc), timestamp: "1759219004", nonce: "n5", echostr: enc };
  ok("7a 错 aesKey verifyGet=null", qyc.verifyGet(TOKEN, AES_BAD, CORPID, q) === null);
  ok("7b 错 aesKey decrypt() 抛异常", (() => { try { qyc.decrypt(AES_BAD, enc); return false; } catch { return true; } })());
}

// 8) 错 receiveid → null
{
  const enc = encrypt(AES, "hello", "ww_other_corpid");
  const q = { msg_signature: signOf("1759219005", "n6", enc), timestamp: "1759219005", nonce: "n6", echostr: enc };
  ok("8a 错 receiveid verifyGet=null", qyc.verifyGet(TOKEN, AES, CORPID, q) === null);
  const body = "<xml><Encrypt><![CDATA[" + enc + "]]></Encrypt></xml>";
  const qp = { msg_signature: signOf("1759219005", "n6", enc), timestamp: "1759219005", nonce: "n6" };
  ok("8b 错 receiveid decryptPost=null", qyc.decryptPost(TOKEN, AES, CORPID, qp, body) === null);
}

// 9) 篡改签名 → null
{
  const enc = encrypt(AES, "hello", CORPID);
  const q = { msg_signature: "0000000000000000000000000000000000000000", timestamp: "1759219006", nonce: "n7", echostr: enc };
  ok("9 错 msg_signature verifyGet=null", qyc.verifyGet(TOKEN, AES, CORPID, q) === null);
}

// 10) 篡改密文 msg_len 高字节 → 长度越界 → decryptPost=null (翻转 16 字节偏移处 = len 首字节, CBC 只坏该块, 结果确定)
{
  const enc = encrypt(AES, "hello world 长度篡改样本", CORPID);
  const bad = Buffer.from(enc, "base64");
  bad[16] ^= 0x80;
  const badB64 = bad.toString("base64");
  const body = "<xml><Encrypt><![CDATA[" + badB64 + "]]></Encrypt></xml>";
  const q = { msg_signature: signOf("1759219007", "n8", badB64), timestamp: "1759219007", nonce: "n8" };
  ok("10 密文长度字段被篡改 decryptPost=null", qyc.decryptPost(TOKEN, AES, CORPID, q, body) === null);
}

// 11) 畸形输入: 无 Encrypt / echostr 缺失 → null
{
  ok("11a body 无 Encrypt → null", qyc.decryptPost(TOKEN, AES, CORPID, { timestamp: "1", nonce: "2", msg_signature: "3" }, "<xml><Foo>1</Foo></xml>") === null);
  ok("11b query 无 echostr → null", qyc.verifyGet(TOKEN, AES, CORPID, { timestamp: "1", nonce: "2", msg_signature: "3" }) === null);
}

// 12) decryptPost 正样本: 还原完整解密后事件 XML
{
  const evXml = "<xml><ToUserName><![CDATA[" + CORPID + "]]></ToUserName><FromUserName><![CDATA[wm_ext1]]></FromUserName>"
    + "<MsgType><![CDATA[event]]></MsgType><Event><![CDATA[kf_msg_or_event]]></Event><Token><![CDATA[ETKabc]]></Token><OpenKfId><![CDATA[wk_kf1]]></OpenKfId></xml>";
  const enc = encrypt(AES, evXml, CORPID);
  const body = "<xml><ToUserName><![CDATA[" + CORPID + "]]></ToUserName><AgentID>1000001</AgentID><Encrypt><![CDATA[" + enc + "]]></Encrypt></xml>";
  const q = { msg_signature: signOf("1759219008", "n9", enc), timestamp: "1759219008", nonce: "n9" };
  const d = qyc.decryptPost(TOKEN, AES, CORPID, q, body);
  ok("12 事件推送 round-trip: plainXml 逐字节还原", !!d && d.plainXml === evXml);
}

// 13) v5.9.51 verifyGetAny(pending 绑定路): 同验签解密但不比对 receiveid → {plain, receiveid} | null
{
  const plain = "ECHO_any_任意corpid回显";
  const OTHER = "wwDiscoveredCorp9x"; // ≠ CORPID: 正是 pending 场景(租户还不知道自己 corpid)
  const enc = encrypt(AES, plain, OTHER);
  const q = { msg_signature: signOf("1759219009", "na", enc), timestamp: "1759219009", nonce: "na", echostr: enc };
  const r = qyc.verifyGetAny(TOKEN, AES, q);
  ok("13a verifyGetAny 正样本: {plain,receiveid} 齐解", !!r && r.plain === plain && r.receiveid === OTHER, JSON.stringify(r));
  ok("13b 同一样本 verifyGet(严格比对) 仍 null(证明 Any 未偷比对)", qyc.verifyGet(TOKEN, AES, CORPID, q) === null);
  const qBad = Object.assign({}, q, { msg_signature: "0".repeat(40) });
  ok("13c 错签 verifyGetAny=null", qyc.verifyGetAny(TOKEN, AES, qBad) === null);
  ok("13d 错 aesKey verifyGetAny=null", qyc.verifyGetAny(TOKEN, AES_BAD, q) === null);
  ok("13e 缺 echostr verifyGetAny=null", qyc.verifyGetAny(TOKEN, AES, { msg_signature: "x", timestamp: "1", nonce: "2" }) === null);
}

console.log(`\n==== qy_crypt: ${pass} PASS / ${fail} FAIL ====`);
process.exit(fail ? 1 : 0);
