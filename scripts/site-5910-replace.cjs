// v5.9.10 官网版本标记替换 (softwareVersion / changelog 段 / 下载标题 / 下载链接 / SHA / 页脚时间)
// 幂等: 已替换过则仅校验并跳过 (部署脚本可能重复调用)
const fs = require("fs");
const vj = JSON.parse(fs.readFileSync("release-artifacts/version.json", "utf8"));
if (vj.version !== "5.9.10") throw new Error("version.json 不是 5.9.10: " + vj.version);
const sha = vj.sha256;
const p = "website/index.html";
let s = fs.readFileSync(p, "utf8");
const before = s;

s = s.replace(/"softwareVersion":\s*"5\.9\.\d+"/, '"softwareVersion": "5.9.10"');

const CHANGELOG_HTML =
  'v5.9.10 更新: 修复运行状态偶尔不同步的问题 — 软件实际在正常工作时, 界面偶尔显示成已停止, 点「开始运行」没有反应; ' +
  '现在打开软件时界面会自动和运行状态对齐, 点一下即可恢复。' +
  '<b>回复不再每句都带表情</b> — 表情只在少数对话里偶尔出现, 更像真人在打字。' +
  '微信被收进托盘时不再自动弹出你的微信窗口, 改为在软件里明确提醒你怎么操作。' +
  '上一版 v5.9.9: 微信关到托盘也不漏回复 + 语音回复开头不再有空白 + 客户语音回答更准确。';
s = s.replace(/v5\.9\.\d+ 更新: [\s\S]*?(?=<\/p>)/, CHANGELOG_HTML);

s = s.replace(/<h2>v5\.9\.\d+ 安装包<\/h2>/, "<h2>v5.9.10 安装包</h2>");
s = s.replace(/\/microai\/downloads\/WeikeAI-v5\.9\.\d+-setup\.zip/g, "/microai/downloads/WeikeAI-v5.9.10-setup.zip");
s = s.replace(/(<p class="download-meta">SHA )[0-9a-f]{64}/, "$1" + sha);
s = s.replace(/v5\.9\.\d+ · \d+ 月 \d+ 日更新/, "v5.9.10 · 9 月 18 日更新");

if (s === before) {
  if (/"softwareVersion":\s*"5\.9\.10"/.test(s) && new RegExp(sha).test(s)) {
    console.log(`site SKIP: 已是 5.9.10 (SHA=${sha.slice(0, 8)}) — 幂等, 视为成功`);
    process.exit(0);
  }
  throw new Error("官网没有任何一处被替换 — 标记格式变了?");
}
fs.writeFileSync(p, s, "utf8");
console.log(`site OK: 5.9.10 出现 ${(s.match(/5\.9\.10/g) || []).length} 处, SHA=${sha.slice(0, 8)}`);
