// 生成 v5.9.1 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.1-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.1",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.1-setup.zip",
  sha256: sha,
  changelog: "v5.9.1 更新：语音音色全新升级——预设音色采用最新语音模型，声音更自然、更像真人；新增语音回复时机选择（客户发语音时回复 / 所有回复都用语音）；语音回复按 1 条扣 3 条额度计费，开通前会明确提示；多项细节优化，运行更稳定。",
  mandatory: false
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
