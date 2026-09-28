// v5.9.8 官网版本标记替换 (softwareVersion / changelog 段 / 下载标题 / 下载链接 / SHA / 页脚时间)
const fs = require("fs");
const vj = JSON.parse(fs.readFileSync("release-artifacts/version.json", "utf8"));
if (vj.version !== "5.9.8") throw new Error("version.json 不是 5.9.8: " + vj.version);
const sha = vj.sha256;
const p = "website/index.html";
let s = fs.readFileSync(p, "utf8");
const before = s;

s = s.replace(/"softwareVersion":\s*"5\.9\.\d+"/, '"softwareVersion": "5.9.8"');

const CHANGELOG_HTML =
  'v5.9.8 更新: <b>推荐返佣上线</b> — 「账号」页生成推荐码, 朋友买套餐首单你拿 20%、续费拿 10%, 满 ¥50 提现到微信; ' +
  '<b>激活码兑换</b>上线 — 客服/渠道给的激活码在「账号」页直接开通; 界面提示全面优化为清晰中文; 语音回复更自然。' +
  '上一版 v5.9.7: 开始/停止立即生效 + 回复发送更稳定。';
s = s.replace(/v5\.9\.\d+ 更新: [\s\S]*?(?=<\/p>)/, CHANGELOG_HTML);

s = s.replace(/<h2>v5\.9\.\d+ 安装包<\/h2>/, "<h2>v5.9.8 安装包</h2>");
s = s.replace(/\/microai\/downloads\/WeikeAI-v5\.9\.\d+-setup\.zip/g, "/microai/downloads/WeikeAI-v5.9.8-setup.zip");
s = s.replace(/(<p class="download-meta">SHA )[0-9a-f]{64}/, "$1" + sha);
s = s.replace(/v5\.9\.\d+ · \d+ 月 \d+ 日更新/, "v5.9.8 · 9 月 18 日更新");

if (s === before) throw new Error("官网没有任何一处被替换 — 标记格式变了?");
fs.writeFileSync(p, s, "utf8");
console.log(`site OK: 5.9.8 出现 ${(s.match(/5\.9\.8/g) || []).length} 处, SHA=${sha.slice(0, 8)}`);
