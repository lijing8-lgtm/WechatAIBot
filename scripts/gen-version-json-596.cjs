// 生成 v5.9.6 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.6-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.6",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.6-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.6 更新：知识库条目现在可以编辑和删除（手写与学习到的内容都支持，改错字不用删了重加）；" +
    "新增天气查询（专业版/无限版）：在「设置 → 天气查询」填写所在城市后，AI 回复可结合当地实时天气，寒暄更自然（如「今天降温注意保暖」）；" +
    "多项细节优化，运行更稳定。",
  mandatory: false
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
