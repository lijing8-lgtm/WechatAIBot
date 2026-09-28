// v5.9.11 官网版本标记替换 (softwareVersion / changelog 段 / 下载标题 / 下载链接 / SHA / 页脚时间)
// 幂等: 已替换过则仅校验并跳过 (部署脚本可能重复调用)
const fs = require("fs");
const vj = JSON.parse(fs.readFileSync("release-artifacts/version.json", "utf8"));
if (vj.version !== "5.9.11") throw new Error("version.json 不是 5.9.11: " + vj.version);
const sha = vj.sha256;
const p = "website/index.html";
let s = fs.readFileSync(p, "utf8");
const before = s;

s = s.replace(/"softwareVersion":\s*"5\.9\.\d+"/, '"softwareVersion": "5.9.11"');

const CHANGELOG_HTML =
  'v5.9.11 更新: 语音回复更省事 — 软件里新增「一键安装语音声卡」, 点一下自动装好, 装好后就能用语音回复客户, ' +
  '不用再自己动手配置。' +
  '<b>客户连着发好几条消息时, 现在会一条一条按顺序回复</b> — 不会只回第一条。' +
  '语音开关的状态显示更准确, 打开就是打开、关闭就是关闭。' +
  '上一版 v5.9.10: 运行状态显示和安全对齐 + 回复不再每句都带表情。';
s = s.replace(/v5\.9\.\d+ 更新: [\s\S]*?(?=<\/p>)/, CHANGELOG_HTML);

s = s.replace(/<h2>v5\.9\.\d+ 安装包<\/h2>/, "<h2>v5.9.11 安装包</h2>");
s = s.replace(/\/microai\/downloads\/WeikeAI-v5\.9\.\d+-setup\.zip/g, "/microai/downloads/WeikeAI-v5.9.11-setup.zip");
s = s.replace(/(<p class="download-meta">SHA )[0-9a-f]{64}/, "$1" + sha);
s = s.replace(/v5\.9\.\d+ · \d+ 月 \d+ 日更新/, "v5.9.11 · 9 月 18 日更新");

if (s === before) {
  if (/"softwareVersion":\s*"5\.9\.11"/.test(s) && new RegExp(sha).test(s)) {
    console.log(`site SKIP: 已是 5.9.11 (SHA=${sha.slice(0, 8)}) — 幂等, 视为成功`);
    process.exit(0);
  }
  throw new Error("官网没有任何一处被替换 — 标记格式变了?");
}
fs.writeFileSync(p, s, "utf8");
console.log(`site OK: 5.9.11 出现 ${(s.match(/5\.9\.11/g) || []).length} 处, SHA=${sha.slice(0, 8)}`);
