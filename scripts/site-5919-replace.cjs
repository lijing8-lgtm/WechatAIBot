// v5.9.19 官网版本标记替换 (softwareVersion / changelog 段 / 下载标题 / 下载链接 / SHA / 页脚时间)
// 幂等: 已替换过则仅校验并跳过 (部署脚本可能重复调用)
const fs = require("fs");
const vj = JSON.parse(fs.readFileSync("release-artifacts/version.json", "utf8"));
if (vj.version !== "5.9.19") throw new Error("version.json 不是 5.9.19: " + vj.version);
const sha = vj.sha256;
const p = "website/index.html";
let s = fs.readFileSync(p, "utf8");
const before = s;

s = s.replace(/"softwareVersion":\s*"5\.9\.\d+"/, '"softwareVersion": "5.9.19"');

const CHANGELOG_HTML =
  'v5.9.19 更新: 资料发送更稳妥 — 只在客户明确索要时才发送对应资料, 进一步减少误发; ' +
  '软件与云端协同优化, 整体运行更顺畅, 也为后续持续改进打好基础。' +
  '上一版 v5.9.18: 回复更麻利, 新增「最近处理记录」。';
s = s.replace(/v5\.9\.\d+ 更新: [\s\S]*?(?=<\/p>)/, CHANGELOG_HTML);

s = s.replace(/<h2>v5\.9\.\d+ 安装包<\/h2>/, "<h2>v5.9.19 安装包</h2>");
s = s.replace(/\/microai\/downloads\/WeikeAI-v5\.9\.\d+-setup\.zip/g, "/microai/downloads/WeikeAI-v5.9.19-setup.zip");
s = s.replace(/(<p class="download-meta">SHA )[0-9a-f]{64}/, "$1" + sha);
s = s.replace(/v5\.9\.\d+ · \d+ 月 \d+ 日更新/, "v5.9.19 · 9 月 21 日更新");

if (s === before) {
  if (/"softwareVersion":\s*"5\.9\.19"/.test(s) && new RegExp(sha).test(s)) {
    console.log(`site SKIP: 已是 5.9.19 (SHA=${sha.slice(0, 8)}) — 幂等, 视为成功`);
    process.exit(0);
  }
  throw new Error("官网没有任何一处被替换 — 标记格式变了?");
}
fs.writeFileSync(p, s, "utf8");
console.log(`site OK: 5.9.19 出现 ${(s.match(/5\.9\.19/g) || []).length} 处, SHA=${sha.slice(0, 8)}`);
