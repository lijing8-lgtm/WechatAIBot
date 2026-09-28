// 生成 v5.9.0 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.0-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.0",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.0-setup.zip",
  sha256: sha,
  changelog: "v5.9.0 更新：全新语音回复功能——一次录制，AI 用您自己的声音回复客户，更亲切、更高效；多项细节优化，运行更稳定。",
  mandatory: false
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
