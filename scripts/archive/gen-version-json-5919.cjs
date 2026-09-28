// 生成 v5.9.19 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语/英文)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.19-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.19",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.19-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.19 更新：资料发送更稳妥 — 只在客户明确索要时才发送对应资料，进一步减少误发；" +
    "软件与云端协同优化，整体运行更顺畅，也为后续持续改进打好基础。" +
    "上一版 v5.9.18: 回复更麻利, 新增「最近处理记录」。",
  mandatory: true
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
