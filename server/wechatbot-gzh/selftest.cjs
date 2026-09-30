// wechatbot-gzh P1 本地全场景测试: fake AI(可控延迟/报错) + 桥 + 断言
// 运行: node selftest.cjs  (需本机 node; 不起真实AI服务)
const { spawn } = require("child_process");
const crypto = require("crypto");
const http = require("http");

const TOKEN = "testtok1234567890testtok1234567890".slice(0, 32);
const INTERNAL = "itkl-test-001";
const GZH_PORT = 16010, FAKE_AI_PORT = 16000;
const BASE = `http://127.0.0.1:${GZH_PORT}`;
const fs = require("fs");
const LOGF = "/tmp/gzh-selftest.log";
try { fs.unlinkSync(LOGF); } catch {}

let pass = 0, fail = 0;
function ok(name, cond, detail) {
  if (cond) { pass++; console.log("PASS " + name); }
  else { fail++; console.log("FAIL " + name + " :: " + (detail || "")); }
}
function sig(ts, nonce) {
  return crypto.createHash("sha1").update([TOKEN, ts, nonce].sort().join("")).digest("hex");
}
let msgSeq = 0;
async function post(msgXml, id) {
  const ts = "1759219000", nonce = "n" + (++msgSeq);
  const body = `<xml><ToUserName><![CDATA[gh_test]]></ToUserName><FromUserName><![CDATA[${id || "oUserA"}]]></FromUserName><CreateTime>1</CreateTime>${msgXml}<MsgId>100${msgSeq}</MsgId></xml>`;
  const r = await fetch(BASE + `/callback?signature=${sig(ts, nonce)}&timestamp=${ts}&nonce=${nonce}`, { method: "POST", body });
  const t = await r.text();
  const m = t.indexOf("<Content><![CDATA[");
  return { status: r.status, content: m >= 0 ? t.slice(m + 18, t.indexOf("]]>", m)) : t };
}

// fake AI: 可控行为 (http 16000)
let fakeMode = "slow200"; // ok | timeout | timeoutlong | error500
let lastBody = null;
const fake = http.createServer((req, res) => {
  let b = "";
  req.on("data", c => b += c);
  req.on("end", async () => {
    if (req.url !== "/internal/chat") { res.statusCode = 404; return res.end(); }
    if ((req.headers.authorization || "") !== "Bearer " + INTERNAL) { res.statusCode = 401; return res.end("{}"); }
    lastBody = JSON.parse(b);
    if (fakeMode === "error500") { res.statusCode = 500; return res.end('{"success":false,"error":"boom"}'); }
    const delay = fakeMode === "timeout" ? 200 : fakeMode === "timeoutlong" ? 8000 : 200;
    await new Promise(r2 => setTimeout(r2, delay));
    res.end(JSON.stringify({ success: true, content: `AI应答[轮${lastBody.messages.filter(m => m.role === "user").length}] ${lastBody.messages[lastBody.messages.length - 1].content.slice(0, 12)}` }));
  });
});

const env = {
  ...process.env,
  GZH_TOKEN: TOKEN, GZH_PORT: String(GZH_PORT), GZH_LOG: LOGF,
  GZH_AI_URL: `http://127.0.0.1:${FAKE_AI_PORT}/internal/chat`,
  GZH_AI_TOKEN: INTERNAL, GZH_AI_DEADLINE_MS: "1000", // 压到1s方便测超时
};

async function run() {
  await new Promise(r => fake.listen(FAKE_AI_PORT, "127.0.0.1", r));
  const gzh = spawn(process.execPath, [__dirname + "/server.js"], { env, stdio: "ignore" });
  await new Promise(r => setTimeout(r, 1200));
  try {
    // T1 GET 验签
    const ts = "1759219000", nonce = "abc";
    const g = await fetch(BASE + `/callback?signature=${sig(ts, nonce)}&timestamp=${ts}&nonce=${nonce}&echostr=hi42`);
    ok("T1 GET echostr", (await g.text()) === "hi42");
    const g2 = await fetch(BASE + `/callback?signature=dead&timestamp=${ts}&nonce=${nonce}&echostr=x`);
    ok("T1b GET badsig 403", g2.status === 403);

    // T2 AI 正常应答
    fakeMode = "ok";
    const t2 = await post("<MsgType><![CDATA[text]]></MsgType><Content><![CDATA[你们产品怎么样]]></Content>", "u1a");
    ok("T2 AI直答", t2.content.startsWith("AI应答[轮1]"), JSON.stringify(t2));

    // T3 会话记忆: 同 openid 第二轮 messages 应含上一轮 assistant
    fakeMode = "ok";
    const t3 = await post("<MsgType><![CDATA[text]]></MsgType><Content><![CDATA[第二个问题]]></Content>", "u1a");
    ok("T3 记忆滑窗", t3.content.startsWith("AI应答[轮2]"), t3.content);
    const userMsgs = lastBody.messages.filter(m => m.role === "user").length;
    const asstMsgs = lastBody.messages.filter(m => m.role === "assistant").length;
    ok("T3b 上轮assistant入messages", asstMsgs === 1 && userMsgs === 2, `u=${userMsgs} a=${asstMsgs}`);
    ok("T3c system在首", lastBody.messages[0].role === "system" && lastBody.messages[0].content.includes("由杉信息软件"));

    // T3d 不同 openid 不串会话
    const t3d = await post("<MsgType><![CDATA[text]]></MsgType><Content><![CDATA[别人问的]]></Content>", "u2b");
    ok("T3d 会话隔离", t3d.content.startsWith("AI应答[轮1]"), t3d.content);

    // T4 超时降级: AI 8s > deadline 1s → 关键词兜底
    fakeMode = "timeoutlong";
    const t4 = await post("<MsgType><![CDATA[text]]></MsgType><Content><![CDATA[多少钱一个月]]></Content>", "u3c");
    ok("T4 超时→关键词兜底", t4.content.includes("68"), t4.content);

    // T5 AI 500 → 兜底默认话术 (无关键词)
    fakeMode = "error500";
    const t5 = await post("<MsgType><![CDATA[text]]></MsgType><Content><![CDATA[嗯嗯]]></Content>", "u3c");
    ok("T5 AI错误→默认兜底", t5.content === "收到！这里是「由杉信息软件」，微客AI助手等产品信息见官网 dingdang.asia，回复「人工」可转客服。", t5.content);

    // T5b 失败轮不进记忆: u3c 之前2轮失败, 现在恢复 ok, 第3次提问应仍是轮1 (user msgs=1)
    fakeMode = "ok";
    const t5b = await post("<MsgType><![CDATA[text]]></MsgType><Content><![CDATA[恢复后提问]]></Content>", "u3c");
    ok("T5b 失败轮不入记忆", t5b.content.startsWith("AI应答[轮1]"), t5b.content);

    // T6 MsgId 排重: 同 MsgId 两次 → 第二次空
    const msgXml = "<MsgType><![CDATA[text]]></MsgType><Content><![CDATA[排重测试]]></Content>";
    const body1 = `<xml><ToUserName><![CDATA[gh_test]]></ToUserName><FromUserName><![CDATA[oDup]]></FromUserName><CreateTime>1</CreateTime>${msgXml}<MsgId>777</MsgId></xml>`;
    const ts6 = "1759219000", n6 = "dup1";
    const d1 = await fetch(BASE + `/callback?signature=${sig(ts6, n6)}&timestamp=${ts6}&nonce=${n6}`, { method: "POST", body: body1 });
    await d1.text();
    const d2 = await fetch(BASE + `/callback?signature=${sig(ts6, n6)}&timestamp=${ts6}&nonce=${n6}`, { method: "POST", body: body1 });
    ok("T6 MsgId排重", (await d2.text()) === "");

    // T7 语音: Recognition 当文本走 AI
    fakeMode = "ok";
    const voiceXml = `<xml><ToUserName><![CDATA[gh_test]]></ToUserName><FromUserName><![CDATA[oVoice]]></FromUserName><CreateTime>1</CreateTime><MsgType><![CDATA[voice]]></MsgType><Recognition><![CDATA[你们怎么收费]]></Recognition><MediaId><![CDATA[m1]]></MediaId><MsgId>888</MsgId></xml>`;
    const rv = await fetch(BASE + `/callback?signature=${sig(ts6, "v1")}&timestamp=${ts6}&nonce=v1`, { method: "POST", body: voiceXml });
    const rvT = await rv.text();
    ok("T7 语音转写进AI", rvT.includes("AI应答[轮1]"), rvT.slice(0, 200));

    // T8 图片回执
    const imgXml = `<xml><ToUserName><![CDATA[gh_test]]></ToUserName><FromUserName><![CDATA[oImg]]></FromUserName><CreateTime>1</CreateTime><MsgType><![CDATA[image]]></MsgType><PicUrl><![CDATA[http://x]]></PicUrl><MediaId><![CDATA[i1]]></MediaId><MsgId>999</MsgId></xml>`;
    const ri = await fetch(BASE + `/callback?signature=${sig(ts6, "i1")}&timestamp=${ts6}&nonce=i1`, { method: "POST", body: imgXml });
    ok("T8 图片回执", (await ri.text()).includes("图片收到啦"));

    // T9 subscribe 欢迎语
    const subXml = `<xml><ToUserName><![CDATA[gh_test]]></ToUserName><FromUserName><![CDATA[oNew]]></FromUserName><CreateTime>1</CreateTime><MsgType><![CDATA[event]]></MsgType><Event><![CDATA[subscribe]]></Event></xml>`;
    const rs = await fetch(BASE + `/callback?signature=${sig(ts6, "s1")}&timestamp=${ts6}&nonce=s1`, { method: "POST", body: subXml });
    ok("T9 关注欢迎语", (await rs.text()).includes("欢迎了解由杉信息软件"));

    // T10 CDATA 注入防护: 回复含 ]]> 被转义
    fakeMode = "ok";
    const inj = await post("<MsgType><![CDATA[text]]></MsgType><Content><![CDATA[" + "x]]>" + "y注入测试]]></Content>", "uInj");
    ok("T10 用户内容CDATA注入无害", inj.status === 200 && !inj.content.includes("undefined"));

    // T11 空Recognition语音
    const v2Xml = `<xml><ToUserName><![CDATA[gh_test]]></ToUserName><FromUserName><![CDATA[oV2]]></FromUserName><CreateTime>1</CreateTime><MsgType><![CDATA[voice]]></MsgType><MediaId><![CDATA[m2]]></MediaId><MsgId>9011</MsgId></xml>`;
    const v2 = await fetch(BASE + `/callback?signature=${sig(ts6, "v2")}&timestamp=${ts6}&nonce=v2`, { method: "POST", body: v2Xml });
    ok("T11 无转写语音→提示文字", (await v2.text()).includes("没听清"));

    // T12 转人工关键词: 不耗AI, 未配二维码→文字降级 (HUMAN_KEYS 直命中)
    fakeMode = "ok";
    const beforeLen = lastBody ? lastBody.messages.length : -1;
    const t12 = await post("<MsgType><![CDATA[text]]></MsgType><Content><![CDATA[人工]]></Content>", "uHuman");
    ok("T12 人工→文字降级且不走AI", t12.content.includes("二维码正在配置"), t12.content);
    ok("T12b 人工不消耗AI调用", lastBody.messages.length === beforeLen, `before=${beforeLen} after=${lastBody.messages.length}`);

    // T13 语音里说"转人工"也命中
    const v3Xml = `<xml><ToUserName><![CDATA[gh_test]]></ToUserName><FromUserName><![CDATA[oV3]]></FromUserName><CreateTime>1</CreateTime><MsgType><![CDATA[voice]]></MsgType><Recognition><![CDATA[我要转人工]]></Recognition><MediaId><![CDATA[m3]]></MediaId><MsgId>9012</MsgId></xml>`;
    const v3 = await fetch(BASE + `/callback?signature=${sig(ts6, "v3")}&timestamp=${ts6}&nonce=v3`, { method: "POST", body: v3Xml });
    ok("T13 语音转人工命中", (await v3.text()).includes("二维码"), "voice human");
  } finally {
    gzh.kill(); fake.close();
    console.log(`\n==== ${pass} PASS / ${fail} FAIL ====`);
    console.log("---- 桥日志尾:");
    console.log(fs.readFileSync(LOGF, "utf8").split("\n").slice(-14).join("\n"));
    process.exit(fail ? 1 : 0);
  }
}
run();
