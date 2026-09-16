// v5.9.0 官网版本号同步 (精确串替换 + 次数守恒断言, 照 site-5826-replace.cjs 模式)
//   遍① 版本号 5.8.26 -> 5.9.0 (含下载链接)  遍② 页脚日期跨日  遍③ 下载 SHA (真值现算)
//   纪律: 必须在 zip 上传且远端 sha 校验通过后才推页面 (deploy 脚本保证顺序)。
const fs = require("fs");
const path = require("path");
const crypto = require("crypto");

const OLD = "5.8.26";
const NEW = "5.9.0";
const OLD_DATE = "v5.8.26 · 9 月 16 日更新";
const NEW_DATE = "v5.9.0 · 9 月 17 日更新";
const webRoot = "website";

// 真值 SHA: release_artifacts (复数, 9/16 实际目录名) 里 5.9.0 zip 现算
const zipDir = fs.existsSync("release_artifacts") ? "release_artifacts" : "release-artifacts";
const zips = fs.readdirSync(zipDir).filter(f => f.includes("5.9.0") && f.endsWith(".zip")).sort();
if (zips.length === 0) throw new Error("找不到 5.9.0 zip, 先跑 m4_release.ps1");
const TRUE_SHA = crypto.createHash("sha256").update(fs.readFileSync(path.join(zipDir, zips[0]))).digest("hex");

function walk(dir, out = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p, out);
    else if (p.endsWith(".html")) out.push(p);
  }
  return out;
}
const pages = walk(webRoot);
let filesChanged = 0, totalRepl = 0, datePages = 0, shaFiles = 0;
for (const p of pages) {
  let src = fs.readFileSync(p, "utf8");
  let hit = false;
  const n = src.split(OLD).length - 1;
  if (n > 0) {
    const after = src.split(NEW).length - 1;
    src = src.split(OLD).join(NEW);
    if (src.includes(OLD)) throw new Error(`${p}: 仍残留 ${OLD}`);
    if (src.split(NEW).length - 1 !== after + n) throw new Error(`${p}: 替换次数不守恒`);
    filesChanged++; totalRepl += n; hit = true;
  }
  const d = src.split(OLD_DATE).length - 1;
  if (d > 0) { src = src.split(OLD_DATE).join(NEW_DATE); datePages++; hit = true; }
  // 遍③: "SHA <64hex>" -> 真值 (只动展示位)
  const shaRe = /SHA [a-f0-9]{64}/g;
  if (shaRe.test(src)) { src = src.replace(/SHA [a-f0-9]{64}/g, "SHA " + TRUE_SHA); shaFiles++; hit = true; }
  if (hit) { fs.writeFileSync(p, src, "utf8"); console.log("changed:", p); }
}
console.log(`OK ${filesChanged} 页, ${totalRepl} 处版本号, 日期 ${datePages} 页, SHA ${shaFiles} 页`);
console.log("TRUE_SHA=" + TRUE_SHA);
