// v5.9.13 官网版本标记替换 (softwareVersion / changelog 段 / 下载标题 / 下载链接 / SHA / 页脚时间)
// 幂等: 已替换过则仅校验并跳过 (部署脚本可能重复调用)
const fs = require("fs");
const vj = JSON.parse(fs.readFileSync("release-artifacts/version.json", "utf8"));
if (vj.version !== "5.9.13") throw new Error("version.json 不是 5.9.13: " + vj.version);
const sha = vj.sha256;
const p = "website/index.html";
let s = fs.readFileSync(p, "utf8");
const before = s;

s = s.replace(/"softwareVersion":\s*"5\.9\.\d+"/, '"softwareVersion": "5.9.13"');

const CHANGELOG_HTML =
  'v5.9.13 更新: 自动回复更懂分寸了 — 修复个别情况下会反复说同一句话、答非所问的问题; ' +
  '跟同一个人聊得特别快时会自动缓一缓, 不再无限来回刷屏。' +
  '语音回复如果没发出去, 具体原因会记进运行日志, 售后排查更快。' +
  '上一版 v5.9.12: 语音声卡一键安装更稳 + 使用帮助补语音回复说明。';
s = s.replace(/v5\.9\.\d+ 更新: [\s\S]*?(?=<\/p>)/, CHANGELOG_HTML);

s = s.replace(/<h2>v5\.9\.\d+ 安装包<\/h2>/, "<h2>v5.9.13 安装包</h2>");
s = s.replace(/\/microai\/downloads\/WeikeAI-v5\.9\.\d+-setup\.zip/g, "/microai/downloads/WeikeAI-v5.9.13-setup.zip");
s = s.replace(/(<p class="download-meta">SHA )[0-9a-f]{64}/, "$1" + sha);
s = s.replace(/v5\.9\.\d+ · \d+ 月 \d+ 日更新/, "v5.9.13 · 9 月 19 日更新");

if (s === before) {
  if (/"softwareVersion":\s*"5\.9\.13"/.test(s) && new RegExp(sha).test(s)) {
    console.log(`site SKIP: 已是 5.9.13 (SHA=${sha.slice(0, 8)}) — 幂等, 视为成功`);
    process.exit(0);
  }
  throw new Error("官网没有任何一处被替换 — 标记格式变了?");
}
fs.writeFileSync(p, s, "utf8");
console.log(`site OK: 5.9.13 出现 ${(s.match(/5\.9\.13/g) || []).length} 处, SHA=${sha.slice(0, 8)}`);
