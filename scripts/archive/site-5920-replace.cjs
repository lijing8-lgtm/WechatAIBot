// v5.9.20 官网版本标记替换 (softwareVersion / changelog 段 / 下载标题 / 下载链接 / SHA / 页脚时间)
// 幂等: 已替换过则仅校验并跳过 (部署脚本可能重复调用)
const fs = require("fs");
const vj = JSON.parse(fs.readFileSync("release-artifacts/version.json", "utf8"));
if (vj.version !== "5.9.20") throw new Error("version.json 不是 5.9.20: " + vj.version);
const sha = vj.sha256;
const p = "website/index.html";
let s = fs.readFileSync(p, "utf8");
const before = s;

s = s.replace(/"softwareVersion":\s*"5\.9\.\d+"/, '"softwareVersion": "5.9.20"');

const CHANGELOG_HTML =
  'v5.9.20 更新: 名单更好用了 — 添加联系人后立即保存生效, 不用再单独点保存, ' +
  '每次添加/删除都会显示保存结果, 加了名单马上就能回复; ' +
  '语音消息转出的文字不会再被误点收起, 接待更连贯; 客户开口索要文件(如报价单)时发送更可靠。' +
  '上一版 v5.9.19: AI 回复的聪明程度与稳定性全面升级。';
s = s.replace(/v5\.9\.\d+ 更新: [\s\S]*?(?=<\/p>)/, CHANGELOG_HTML);

s = s.replace(/<h2>v5\.9\.\d+ 安装包<\/h2>/, "<h2>v5.9.20 安装包</h2>");
s = s.replace(/\/microai\/downloads\/WeikeAI-v5\.9\.\d+-setup\.zip/g, "/microai/downloads/WeikeAI-v5.9.20-setup.zip");
s = s.replace(/(<p class="download-meta">SHA )[0-9a-f]{64}/, "$1" + sha);
s = s.replace(/v5\.9\.\d+ · \d+ 月 \d+ 日更新/, "v5.9.20 · 9 月 21 日更新");

if (s === before) {
  if (/"softwareVersion":\s*"5\.9\.20"/.test(s) && new RegExp(sha).test(s)) {
    console.log(`site SKIP: 已是 5.9.20 (SHA=${sha.slice(0, 8)}) — 幂等, 视为成功`);
    process.exit(0);
  }
  throw new Error("官网没有任何一处被替换 — 标记格式变了?");
}
fs.writeFileSync(p, s, "utf8");
console.log(`site OK: 5.9.20 出现 ${(s.match(/5\.9\.20/g) || []).length} 处, SHA=${sha.slice(0, 8)}`);
