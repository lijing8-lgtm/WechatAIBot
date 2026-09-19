// v5.9.14 官网版本标记替换 (softwareVersion / changelog 段 / 下载标题 / 下载链接 / SHA / 页脚时间)
// 幂等: 已替换过则仅校验并跳过 (部署脚本可能重复调用)
const fs = require("fs");
const vj = JSON.parse(fs.readFileSync("release-artifacts/version.json", "utf8"));
if (vj.version !== "5.9.14") throw new Error("version.json 不是 5.9.14: " + vj.version);
const sha = vj.sha256;
const p = "website/index.html";
let s = fs.readFileSync(p, "utf8");
const before = s;

s = s.replace(/"softwareVersion":\s*"5\.9\.\d+"/, '"softwareVersion": "5.9.14"');

const CHANGELOG_HTML =
  'v5.9.14 更新: 语音回复更自然了 — 语音里不再读出表情符号; 图片和文件发送更可靠, ' +
  '偶发的『显示已发送但对方没收到』已修复, 发不出去时会自动重试、绝不谎报成功; ' +
  '进一步减少重复回复的情况, 对话更顺畅。' +
  '上一版 v5.9.13: 复读机问题根治 + 语音声卡判据图形化。';
s = s.replace(/v5\.9\.\d+ 更新: [\s\S]*?(?=<\/p>)/, CHANGELOG_HTML);

s = s.replace(/<h2>v5\.9\.\d+ 安装包<\/h2>/, "<h2>v5.9.14 安装包</h2>");
s = s.replace(/\/microai\/downloads\/WeikeAI-v5\.9\.\d+-setup\.zip/g, "/microai/downloads/WeikeAI-v5.9.14-setup.zip");
s = s.replace(/(<p class="download-meta">SHA )[0-9a-f]{64}/, "$1" + sha);
s = s.replace(/v5\.9\.\d+ · \d+ 月 \d+ 日更新/, "v5.9.14 · 9 月 19 日更新");

if (s === before) {
  if (/"softwareVersion":\s*"5\.9\.14"/.test(s) && new RegExp(sha).test(s)) {
    console.log(`site SKIP: 已是 5.9.14 (SHA=${sha.slice(0, 8)}) — 幂等, 视为成功`);
    process.exit(0);
  }
  throw new Error("官网没有任何一处被替换 — 标记格式变了?");
}
fs.writeFileSync(p, s, "utf8");
console.log(`site OK: 5.9.14 出现 ${(s.match(/5\.9\.14/g) || []).length} 处, SHA=${sha.slice(0, 8)}`);
