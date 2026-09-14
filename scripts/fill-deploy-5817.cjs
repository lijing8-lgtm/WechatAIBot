// v5.8.17 release facts, generated FROM THE REAL FILES (zero hand-typing).
// 9/14 incident: one hand-copied character in sha256 made the client's tamper gate correctly
// reject the package. So: compute shas from bytes, write version.json, then read back and
// compare programmatically -- never by eye.
//
// Does three things:
//   1) find the newest built zip + NSIS installer for 5.8.16
//   2) write website/version.json (sha256 computed from the zip bytes)
//   3) substitute @@placeholders@@ in scripts/deploy-v5817-staged.ps1
const fs = require("fs");
const path = require("path");
const crypto = require("crypto");

const root = path.join(__dirname, "..");
const sha256 = (p) => crypto.createHash("sha256").update(fs.readFileSync(p)).digest("hex");

// 1) artifacts
const artDir = path.join(root, "release_artifacts");
const zips = fs
  .readdirSync(artDir)
  .filter((f) => /^WeikeAI-v5\.8\.17-setup-\d{8}-\d{4}\.zip$/.test(f))
  .map((f) => ({ f, m: fs.statSync(path.join(artDir, f)).mtimeMs }))
  .sort((a, b) => b.m - a.m);
if (zips.length === 0) { console.error("FAIL: no 5.8.17 zip in release_artifacts"); process.exit(1); }
const zipRel = path.join("release_artifacts", zips[0].f);
const zipAbs = path.join(root, zipRel);
const zipSha = sha256(zipAbs);

const nsisDir = path.join(root, "src-tauri", "target", "release", "bundle", "nsis");
if (!fs.existsSync(nsisDir)) { console.error("FAIL: nsis bundle dir missing"); process.exit(1); }
const ins = fs
  .readdirSync(nsisDir)
  .filter((f) => f.includes("5.8.17") && f.endsWith("-setup.exe"))
  .map((f) => ({ f, m: fs.statSync(path.join(nsisDir, f)).mtimeMs }))
  .sort((a, b) => b.m - a.m)[0];
if (!ins) { console.error("FAIL: no 5.8.17 installer exe"); process.exit(1); }
const insAbs = path.join(nsisDir, ins.f);
const insSha = sha256(insAbs).toUpperCase();
const payloadAbs = path.join(root, "src-tauri", "target", "release", "wechat-ai-bot.exe");
const payloadSha = sha256(payloadAbs).toUpperCase();

console.log("zip     = " + zipRel);
console.log("zip sha = " + zipSha.toUpperCase());
console.log("installer = " + ins.f);
console.log("ins sha   = " + insSha);
console.log("payload   = " + payloadSha);

// 2) version.json -- NOTE the changelog is customer-facing: no internal jargon, no absolutes
const obj = {
  version: "5.8.17",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.8.17-setup.zip",
  sha256: zipSha,
  changelog:
    "v5.8.17 更新：月额度改为按购买日每月刷新（比如 26 号购买，就每月 26 号刷新），额度详情里会显示具体的刷新时间；同时把开始运行时找不到微信的提示改得更清楚，会直接告诉您先把微信打开并登录",
  mandatory: false,
};
const vjPath = path.join(root, "website", "version.json");
fs.writeFileSync(vjPath, JSON.stringify(obj, null, 4) + "\n", "utf8");
const back = JSON.parse(fs.readFileSync(vjPath, "utf8"));
const okVj = back.sha256 === zipSha && back.version === "5.8.17" && back.url.endsWith("WeikeAI-v5.8.17-setup.zip");
console.log("VERSION_JSON_" + (okVj ? "OK" : "FAILED"));
if (!okVj) process.exit(1);

// 3) deploy script placeholders
const depPath = path.join(__dirname, "deploy-v5817-staged.ps1");
let dep = fs.readFileSync(depPath, "utf8");
for (const [ph, val] of [["@@ZIPSTAMPED@@", zipRel], ["@@ZIPSHA@@", zipSha.toUpperCase()], ["@@INSSHA@@", insSha]]) {
  if (!dep.includes(ph)) { console.error("FAIL: placeholder gone already: " + ph); process.exit(1); }
  dep = dep.split(ph).join(val);
}
fs.writeFileSync(depPath, dep, "utf8");
const depBack = fs.readFileSync(depPath, "utf8");
// check the three SYMBOLS, not a bare "@@" (the header comment itself may legitimately contain @@)
const okDep =
  ["@@ZIPSTAMPED@@", "@@ZIPSHA@@", "@@INSSHA@@"].every((ph) => !depBack.includes(ph)) &&
  depBack.includes(zipSha.toUpperCase()) &&
  depBack.includes(insSha) &&
  depBack.includes(zips[0].f);
console.log("DEPLOY_SCRIPT_" + (okDep ? "OK" : "FAILED"));
if (!okDep) process.exit(1);

console.log("RELEASE_FACTS_OK");
