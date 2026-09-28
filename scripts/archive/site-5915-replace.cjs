// v5.9.15 官网版本标记替换 (softwareVersion / changelog 段 / 下载标题 / 下载链接 / SHA / 页脚时间)
// 幂等: 已替换过则仅校验并跳过 (部署脚本可能重复调用)
const fs = require("fs");
const vj = JSON.parse(fs.readFileSync("release-artifacts/version.json", "utf8"));
if (vj.version !== "5.9.15") throw new Error("version.json 不是 5.9.15: " + vj.version);
const sha = vj.sha256;
const p = "website/index.html";
let s = fs.readFileSync(p, "utf8");
const before = s;

s = s.replace(/"softwareVersion":\s*"5\.9\.\d+"/, '"softwareVersion": "5.9.15"');

const CHANGELOG_HTML =
  'v5.9.15 更新: 看图能力大幅升级 — 客户发来的图片和截图, 现在能真正看懂内容再回复, ' +
  '不再答非所问; 发送图片和文件更懂分寸, 只在客户真正需要时才发送, 绝不打扰。' +
  '上一版 v5.9.14: 语音更自然、图片和文件发送更可靠。';
s = s.replace(/v5\.9\.\d+ 更新: [\s\S]*?(?=<\/p>)/, CHANGELOG_HTML);

s = s.replace(/<h2>v5\.9\.\d+ 安装包<\/h2>/, "<h2>v5.9.15 安装包</h2>");
s = s.replace(/\/microai\/downloads\/WeikeAI-v5\.9\.\d+-setup\.zip/g, "/microai/downloads/WeikeAI-v5.9.15-setup.zip");
s = s.replace(/(<p class="download-meta">SHA )[0-9a-f]{64}/, "$1" + sha);
s = s.replace(/v5\.9\.\d+ · \d+ 月 \d+ 日更新/, "v5.9.15 · 9 月 20 日更新");

if (s === before) {
  if (/"softwareVersion":\s*"5\.9\.15"/.test(s) && new RegExp(sha).test(s)) {
    console.log(`site SKIP: 已是 5.9.15 (SHA=${sha.slice(0, 8)}) — 幂等, 视为成功`);
    process.exit(0);
  }
  throw new Error("官网没有任何一处被替换 — 标记格式变了?");
}
fs.writeFileSync(p, s, "utf8");
console.log(`site OK: 5.9.15 出现 ${(s.match(/5\.9\.15/g) || []).length} 处, SHA=${sha.slice(0, 8)}`);
