// 生成 v5.9.15 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语/英文)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.15-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.15",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.15-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.15 更新：看图能力大幅升级 — 客户发来的图片和截图，现在能真正看懂内容再回复，" +
    "不再答非所问；发送图片和文件更懂分寸，只在客户真正需要时才发送，绝不打扰。" +
    "上一版 v5.9.14: 语音更自然、发送更可靠。",
  mandatory: true
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
