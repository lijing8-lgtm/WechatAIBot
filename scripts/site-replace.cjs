// 终审 9/22: 官网版本标记通用替换器 — 取代每版手抄的 site-59xx-replace.cjs。
// 版本/SHA/对外更新说明全部从 release-artifacts/version.json 读 (单源), 无硬编码。
// 幂等: 已替换过则仅校验并跳过 (部署脚本可能重复调用)。
// 用法: node scripts/site-replace.cjs
const fs = require("fs");
const vj = JSON.parse(fs.readFileSync("release-artifacts/version.json", "utf8"));
const ver = vj.version;
const sha = vj.sha256;
if (!/^\d+\.\d+\.\d+$/.test(ver)) throw new Error("version.json 版本格式异常: " + ver);
const date = new Date();
const dateCn = `${date.getMonth() + 1} 月 ${date.getDate()} 日更新`;
const p = "website/index.html";
let s = fs.readFileSync(p, "utf8");
const before = s;

// 对外话术直出 (version.json 的 changelog 已是老板过稿的对外中文, 不做破坏中文标点的变换)
const changelogHtml = vj.changelog;

s = s.replace(new RegExp(`"softwareVersion":\\s*"\\d+\\.\\d+\\.\\d+"`), `"softwareVersion": "${ver}"`);
// 冒号有两种写法: 官网正文用全角「：」, 旧文案用半角「: 」。只认半角会静默漏替换 ——
//   5.9.57 发版时就漏了, 线上更新说明一直停在 v5.9.20 (v5.9.59 发现)。
s = s.replace(/v\d+\.\d+\.\d+ 更新[:：][\s\S]*?(?=<\/p>)/, changelogHtml);
s = s.replace(new RegExp(`<h2>v\\d+\\.\\d+\\.\\d+ 安装包</h2>`), `<h2>v${ver} 安装包</h2>`);
s = s.replace(/\/microai\/downloads\/WeikeAI-v\d+\.\d+\.\d+-setup\.zip/g, `/microai/downloads/WeikeAI-v${ver}-setup.zip`);
s = s.replace(/(<p class="download-meta">SHA )[0-9a-f]{64}/, "$1" + sha);
s = s.replace(new RegExp(`v\\d+\\.\\d+\\.\\d+ · \\d+ 月 \\d+ 日更新`), `v${ver} · ${dateCn}`);

if (s === before) {
  if (new RegExp(`"softwareVersion":\\s*"${ver}"`).test(s) && new RegExp(sha).test(s)) {
    console.log(`site SKIP: 已是 ${ver} (SHA=${sha.slice(0, 8)}) — 幂等, 视为成功`);
    process.exit(0);
  }
  throw new Error("官网没有任何一处被替换 — 标记格式变了?");
}
fs.writeFileSync(p, s, "utf8");
console.log(`site OK: ${ver} 出现 ${(s.match(new RegExp(ver, "g")) || []).length} 处, SHA=${sha.slice(0, 8)}`);
