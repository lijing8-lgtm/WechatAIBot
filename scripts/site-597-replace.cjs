// v5.9.7 官网版本标记替换 (softwareVersion / changelog 段 / 下载标题 / 下载链接 / SHA / 页脚时间)
// 依赖: release-artifacts/version.json (由 gen-version-json-597.cjs 生成, 内含 zip 真 SHA)
const fs = require("fs");
const vj = JSON.parse(fs.readFileSync("release-artifacts/version.json", "utf8"));
if (vj.version !== "5.9.7") throw new Error("version.json 不是 5.9.7: " + vj.version);
const sha = vj.sha256;
const p = "website/index.html";
let s = fs.readFileSync(p, "utf8");
const before = s;

// 1) JSON-LD softwareVersion
s = s.replace(/"softwareVersion":\s*"5\.9\.\d+"/, '"softwareVersion": "5.9.7"');

// 2) 更新说明段 (紧跟下载区/页首的那一段 vX.Y.Z 更新)
const CHANGELOG_HTML =
  'v5.9.7 更新: <b>「开始运行 / 停止运行」立即生效</b>（停止后不再回复任何消息）; ' +
  '安装时的权限确认窗口现在显示本软件名称并明确提示结果; 修复个别电脑上<b>「识别到消息、回复却没发出去」</b>的情况（未启用拟人输入的电脑自动改用粘贴方式发送, 主界面一键启用）; ' +
  '修复客户连发多条消息时可能漏回最新一条; 未登录 / 未点「开始运行」时软件不做任何操作。上一版 v5.9.6: 知识库条目可编辑删除 + 天气查询（专业版/无限版）。';
s = s.replace(/v5\.9\.\d+ 更新: [\s\S]*?(?=<\/p>)/, CHANGELOG_HTML);

// 3) 下载区标题
s = s.replace(/<h2>v5\.9\.\d+ 安装包<\/h2>/, "<h2>v5.9.7 安装包</h2>");

// 4) 下载链接
s = s.replace(/\/microai\/downloads\/WeikeAI-v5\.9\.\d+-setup\.zip/g, "/microai/downloads/WeikeAI-v5.9.7-setup.zip");

// 5) 下载区 SHA (真 SHA, 之前几版漏更新过)
s = s.replace(/(<p class="download-meta">SHA )[0-9a-f]{64}/, "$1" + sha);

// 6) 页脚版本 + 日期
s = s.replace(/v5\.9\.\d+ · \d+ 月 \d+ 日更新/, "v5.9.7 · 9 月 17 日更新");

if (s === before) throw new Error("官网没有任何一处被替换 — 标记格式变了?");
fs.writeFileSync(p, s, "utf8");
const hits = (s.match(/5\.9\.7/g) || []).length;
console.log(`site OK: 5.9.7 出现 ${hits} 处, SHA=${sha.slice(0, 8)}`);
