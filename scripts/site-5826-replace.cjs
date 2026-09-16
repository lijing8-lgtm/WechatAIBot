// v5.8.26 官网版本号同步 (精确串替换 + 次数守恒断言)
//   两遍: ① "5.8.19" -> "5.8.26" (含下载链接 WeikeAI-v5.8.19-setup.zip)
//         ② 页脚日期字面量 (5.8.19 已是 9 月 15 日, 这一步通常 0 页, 只在跨日发版时生效)
//   防误伤: 每遍断言替换次数守恒 + 无残留。
// 顺序要求: 必须在 zip 上传并由远端 sha 校验通过**之后**才推页面, 否则下载链接会 404
//   (该纪律由 deploy 脚本保证, 这里只管改本地文件)。
const fs = require("fs");
const path = require("path");

const OLD = "5.8.25";
const NEW = "5.8.26";
const OLD_DATE = "v" + OLD + " · 9 月 16 日更新";
const NEW_DATE = "v" + NEW + " · 9 月 16 日更新";
const webRoot = "website";

function walk(dir, acc = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p, acc);
    else if (e.name.endsWith(".html")) acc.push(p);
  }
  return acc;
}

const pages = walk(webRoot);
// 真值 SHA: 从 release_artifacts 里最新 5.8.26 zip 现算 —— 页面展示的 SHA 必须与真实包一致,
//   否则客户按页面 SHA 核对会得出"包被篡改"的错误结论 (9/16 发现首页 SHA 长期停在旧值且不属任何现存版本)。
const crypto = require("crypto");
const zipDir = "release_artifacts";
const zips = fs.readdirSync(zipDir)
  .filter((f) => new RegExp("^WeikeAI-v" + NEW.replace(/\./g, "\\.") + "-setup-\\d{8}-\\d{4}\\.zip$").test(f))
  .map((f) => ({ f, t: fs.statSync(path.join(zipDir, f)).mtimeMs }))
  .sort((a, b) => b.t - a.t);
if (zips.length === 0) throw new Error("找不到 " + NEW + " 候选 zip, 无法取真值 SHA");
const TRUE_SHA = crypto.createHash("sha256").update(fs.readFileSync(path.join(zipDir, zips[0].f))).digest("hex");
console.log("真值 SHA (" + zips[0].f + ") = " + TRUE_SHA);

let filesChanged = 0;
let totalRepl = 0;
let datePages = 0;
let shaPages = 0;
const changed = [];
for (const p of pages) {
  let src = fs.readFileSync(p, "utf8");
  // 遍 ①: 版本号
  const n = src.split(OLD).length - 1;
  if (n > 0) {
    const out = src.split(OLD).join(NEW);
    const after = out.split(NEW).length - 1;
    const before = src.split(NEW).length - 1;
    if (after !== before + n) throw new Error(`${p}: 替换次数不守恒 (${before} -> ${after}, 应 +${n})`);
    if (out.includes(OLD)) throw new Error(`${p}: 仍残留 ${OLD}`);
    src = out;
    filesChanged++;
    totalRepl += n;
    changed.push(`${p} (${n})`);
  }
  // 遍 ②: 页脚日期 (基于已换版本的文本)
  const d = src.split(OLD_DATE).length - 1;
  if (d > 0 && OLD_DATE !== NEW_DATE) {
    src = src.split(OLD_DATE).join(NEW_DATE);
    if (src.includes(OLD_DATE)) throw new Error(`${p}: 日期仍残留`);
    datePages++;
  }
  // 遍 ③: 首页展示的下载 SHA -> 真值 (只改 "SHA <64hex>" 形态, 不误伤别的数字串)
  let shaChanged = false;
  const shaRe = /SHA [a-f0-9]{64}/g;
  const found = src.match(shaRe);
  if (found) {
    for (const hit of found) {
      const cur = hit.slice(4);
      if (cur.toLowerCase() !== TRUE_SHA) {
        src = src.split(hit).join("SHA " + TRUE_SHA);
        shaChanged = true;
        console.log(`    SHA 同步 ${p}: ${cur.slice(0, 12)}… -> ${TRUE_SHA.slice(0, 12)}…`);
      }
    }
    if (shaChanged) shaPages++;
  }
  if (n > 0 || d > 0 || shaChanged) fs.writeFileSync(p, src, "utf8");
}
if (filesChanged === 0) throw new Error(`没有任何页面包含 ${OLD} —— 版本号可能已被改过, 停止`);
console.log(`OK  ${filesChanged} 个页面, 共 ${totalRepl} 处 ${OLD} -> ${NEW}`);
changed.forEach((c) => console.log("    " + c));
console.log(`OK  页脚日期更新 ${datePages} 个页面 (${OLD_DATE} -> ${NEW_DATE})`);
console.log(`OK  首页下载 SHA 同步 ${shaPages} 个页面`);
