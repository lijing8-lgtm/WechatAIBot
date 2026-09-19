// 生成 v5.9.14 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语/英文)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.14-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.14",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.14-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.14 更新：语音回复更自然了 — 语音里不再读出表情符号；图片和文件发送更可靠，" +
    "偶发的『显示已发送但对方没收到』已修复，发不出去时会自动重试、绝不谎报成功；" +
    "进一步减少重复回复的情况，对话更顺畅。" +
    "语音回复如果没发出去，具体原因会记进运行日志，售后排查更快。",
  mandatory: true
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
