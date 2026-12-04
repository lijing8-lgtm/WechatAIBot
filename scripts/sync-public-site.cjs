// 公开站 (weike.dingdang.asia) 版本同步器 — 2026-12-05 根治「公开站落后发版」缺口
//
// 背景: 客户看的页面在 /var/www/weike.dingdang.asia/，而 release.ps1 历来只把 index.html
//   传到 /var/www/dingdang.asia/microai/ —— 那条路径除 version.json 与 downloads 外一律
//   301 跳 weike，等于发版更新的首页客户看不到。12-05 实锤公开站停在 v5.9.74 落后 8 版。
//
// 为什么不能整文件覆盖: weike 根是仓库 website/ 的「域名改写分支」—— canonical/og/JSON-LD
//   都指向 weike 域，且带 ECS 独有内容（JSON-LD、验证文件）。覆盖会丢这些 → 只做原地替换。
//
// 用法 (由 release.ps1 -Deploy 调用，也可在 ECS 上单独跑):
//   node sync-public-site.cjs <siteRoot> <version> <sha256> <changelog>
// 幂等: 替换后内容与原文相同即视为 NO-CHANGE，重复跑不炸。
// 失败即抛 (锚点缺失 = 标记格式变了)，绝不静默漏改。
const fs = require("fs");

const root = process.argv[2] || "/var/www/weike.dingdang.asia";
const VER = process.argv[3];
const SHA = process.argv[4];
const CHANGELOG = process.argv[5] || "";
if (!/^\d+\.\d+\.\d+$/.test(VER || "")) throw new Error("版本格式异常: " + VER);
if (!/^[0-9a-f]{64}$/.test(SHA || "")) throw new Error("sha256 格式异常: " + SHA);

const now = new Date();
const dateIso = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
const dateCn = `${now.getMonth() + 1} 月 ${now.getDate()} 日更新`;
const log = [];

// 原地替换: must 锚点必须存在 (否则中止防静默漏改)。内容相同则 s 不变, 幂等天然成立。
function rep(s, name, mustRe, oldRe, newStr) {
  if (!mustRe.test(s)) throw new Error(`[${name}] 锚点缺失, 中止 (标记格式变了?)`);
  log.push(`${name}: ${oldRe.test(s) ? "已替换" : "已是新值"}`);
  return s.replace(oldRe, () => newStr);
}

// ── index.html ──
{
  const p = `${root}/index.html`;
  let s = fs.readFileSync(p, "utf8");
  const orig = s;

  s = rep(s, "softwareVersion", /"softwareVersion":\s*"\d+\.\d+\.\d+"/, /"softwareVersion":\s*"[\d.]+"/, `"softwareVersion": "${VER}"`);
  s = rep(s, "dateModified", /"dateModified":\s*"\d{4}-\d{2}-\d{2}"/, /"dateModified":\s*"[\d-]+"/, `"dateModified": "${dateIso}"`);
  s = rep(s, "安装包标题", /<h2>v\d+\.\d+\.\d+ 安装包<\/h2>/, /<h2>v[\d.]+ 安装包<\/h2>/, `<h2>v${VER} 安装包</h2>`);
  s = rep(s, "下载链接", /href="https:\/\/weike\.dingdang\.asia\/downloads\/WeikeAI-v[\d.]+-setup\.zip"/, /WeikeAI-v[\d.]+-setup\.zip/, `WeikeAI-v${VER}-setup.zip`);
  s = rep(s, "SHA", /SHA [0-9a-f]{64}/, /SHA [0-9a-f]{64}/, `SHA ${SHA}`);
  s = rep(s, "尾标版本", /v\d+\.\d+\.\d+ · \d+ 月 \d+ 日更新/, /v[\d.]+ · \d+ 月 \d+ 日更新/, `v${VER} · ${dateCn}`);
  if (CHANGELOG) {
    s = rep(s, "更新说明", /v\d+\.\d+\.\d+ 更新[:：][\s\S]*?(?=<\/p>)/, /v[\d.]+ 更新[:：][\s\S]*?(?=<\/p>)/, CHANGELOG);
    s = rep(s, "更新标签", /<span>v\d+\.\d+\.\d+ 更新<\/span>/, /<span>v[\d.]+ 更新<\/span>/, `<span>v${VER} 更新</span>`);
  }

  if (s !== orig) fs.writeFileSync(p, s, "utf8");
  log.unshift(s !== orig ? "index.html: PATCHED" : "index.html: NO-CHANGE");
}

// ── features/index.html (尾标版本) ──
{
  const p = `${root}/features/index.html`;
  if (fs.existsSync(p)) {
    let s = fs.readFileSync(p, "utf8");
    const orig = s;
    s = rep(s, "features 尾标", /v\d+\.\d+\.\d+ · \d+ 月 \d+ 日更新/, /v[\d.]+ · \d+ 月 \d+ 日更新/, `v${VER} · ${dateCn}`);
    if (s !== orig) fs.writeFileSync(p, s, "utf8");
    log.push(s !== orig ? "features/index.html: PATCHED" : "features/index.html: NO-CHANGE");
  }
}

log.forEach((l) => console.log("  - " + l));
console.log(`PUBLIC-SITE-SYNC OK v${VER}`);
