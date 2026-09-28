// 生成 v5.9.9 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.9-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.9",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.9-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.9 更新：微信关到托盘也不漏回复 — 你不在电脑前时，有新消息会自动打开微信窗口完成回复；" +
    "语音回复开头不再有空白，客户发来的语音消息回答更准确；账号页有效期显示更清晰。",  // 老板铁律: 对外话术禁内部术语
  mandatory: false
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
