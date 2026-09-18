// v5.9.9 官网版本标记替换 (softwareVersion / changelog 段 / 下载标题 / 下载链接 / SHA / 页脚时间)
const fs = require("fs");
const vj = JSON.parse(fs.readFileSync("release-artifacts/version.json", "utf8"));
if (vj.version !== "5.9.9") throw new Error("version.json 不是 5.9.9: " + vj.version);
const sha = vj.sha256;
const p = "website/index.html";
let s = fs.readFileSync(p, "utf8");
const before = s;

s = s.replace(/"softwareVersion":\s*"5\.9\.\d+"/, '"softwareVersion": "5.9.9"');

const CHANGELOG_HTML =
  'v5.9.9 更新: <b>微信关到托盘也不漏回复</b> — 你不在电脑前时, 有新消息会自动打开微信窗口完成回复; ' +
  '<b>语音回复开头不再有空白</b>, 客户发来的语音消息回答更准确; 账号页有效期显示更清晰。' +
  '上一版 v5.9.8: 推荐返佣 + 激活码兑换上线, 提示全面优化为清晰中文。';
s = s.replace(/v5\.9\.\d+ 更新: [\s\S]*?(?=<\/p>)/, CHANGELOG_HTML);

s = s.replace(/<h2>v5\.9\.\d+ 安装包<\/h2>/, "<h2>v5.9.9 安装包</h2>");
s = s.replace(/\/microai\/downloads\/WeikeAI-v5\.9\.\d+-setup\.zip/g, "/microai/downloads/WeikeAI-v5.9.9-setup.zip");
s = s.replace(/(<p class="download-meta">SHA )[0-9a-f]{64}/, "$1" + sha);
s = s.replace(/v5\.9\.\d+ · \d+ 月 \d+ 日更新/, "v5.9.9 · 9 月 18 日更新");

// 幂等: 若已替换过 (本次会话手动跑过一遍), 不再报错 —— 重复调用 = 无操作
if (s === before) {
  if (/"softwareVersion":\s*"5\.9\.9"/.test(s) && new RegExp(sha).test(s)) {
    console.log(`site SKIP: 已是 5.9.9 (SHA=${sha.slice(0, 8)}) — 幂等, 视为成功`);
    process.exit(0);
  }
  throw new Error("官网没有任何一处被替换 — 标记格式变了?");
}
fs.writeFileSync(p, s, "utf8");
console.log(`site OK: 5.9.9 出现 ${(s.match(/5\.9\.9/g) || []).length} 处, SHA=${sha.slice(0, 8)}`);
