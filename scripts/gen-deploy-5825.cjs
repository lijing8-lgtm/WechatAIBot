// 从**真实文件**生成 deploy-v5825-staged.ps1 (sha 绝不手抄 —— 9/14 抄错一字符导致发布链断)。
// 用法: node scripts/gen-deploy-5825.cjs
const fs = require("fs");
const path = require("path");
const crypto = require("crypto");

const repo = path.join(__dirname, "..");
const sha256 = (p) => crypto.createHash("sha256").update(fs.readFileSync(p)).digest("hex").toUpperCase();

// 1) 最新 5.8.25 候选 zip
const zipDir = path.join(repo, "release_artifacts");
const zips = fs
  .readdirSync(zipDir)
  .filter((f) => /^WeikeAI-v5\.8\.25-setup-\d{8}-\d{4}\.zip$/.test(f))
  .map((f) => ({ f, t: fs.statSync(path.join(zipDir, f)).mtimeMs }))
  .sort((a, b) => b.t - a.t);
if (zips.length === 0) throw new Error("找不到 5.8.25 候选 zip (先跑 night-v5825-chain.ps1)");
const zipRel = path.posix.join("release_artifacts", zips[0].f);
const zipAbs = path.join(repo, zipRel);

// 2) 最新 5.8.25 NSIS 安装包
const nsisDir = path.join(repo, "src-tauri", "target", "release", "bundle", "nsis");
if (!fs.existsSync(nsisDir)) throw new Error("找不到 NSIS 输出目录: " + nsisDir);
const inss = fs
  .readdirSync(nsisDir)
  .filter((f) => f.includes("5.8.25") && f.endsWith("_x64-setup.exe"))
  .map((f) => ({ f, t: fs.statSync(path.join(nsisDir, f)).mtimeMs }))
  .sort((a, b) => b.t - a.t);
if (inss.length === 0) throw new Error("找不到 5.8.25 安装包 (NSIS 是否成功?)");
const insAbs = path.join(nsisDir, inss[0].f);

// 3) 真值
const zipSha = sha256(zipAbs);
const insSha = sha256(insAbs);

// 4) 填充模板 (断言占位符都被替换掉)
const tplPath = path.join(__dirname, "deploy-v5825-template.ps1");
let tpl = fs.readFileSync(tplPath, "utf8");
for (const [k, v] of [["@@ZIPSTAMPED@@", zipRel], ["@@ZIPSHA@@", zipSha], ["@@INSSHA@@", insSha]]) {
  if (!tpl.includes(k)) throw new Error(`模板缺少占位符 ${k}`);
  tpl = tpl.split(k).join(v);
}
for (const k of ["@@ZIPSTAMPED@@", "@@ZIPSHA@@", "@@INSSHA@@"]) {
  if (tpl.includes(k)) throw new Error(`占位符未被替换: ${k}`);
}
if (tpl.includes("@@")) {
  const leftovers = tpl.match(/@@[A-Z_]+@@/g);
  if (leftovers) throw new Error("残留占位符: " + leftovers.join(","));
}

const outPath = path.join(__dirname, "deploy-v5825-staged.ps1");
fs.writeFileSync(outPath, tpl, "utf8");

// 5) 回读自检: 写出的脚本里的 sha 必须等于真实文件的 sha
const back = fs.readFileSync(outPath, "utf8");
if (!back.includes(zipSha)) throw new Error("自检失败: 生成的脚本里没有真实 zip sha");
if (!back.includes(insSha)) throw new Error("自检失败: 生成的脚本里没有真实 installer sha");
if (!back.includes(zipRel)) throw new Error("自检失败: 生成的脚本里没有 zip 路径");

console.log("OK  生成 scripts/deploy-v5825-staged.ps1");
console.log("    zip     = " + zipRel + "  (" + fs.statSync(zipAbs).size + " bytes)");
console.log("    zip sha = " + zipSha);
console.log("    ins     = " + inss[0].f);
console.log("    ins sha = " + insSha);
