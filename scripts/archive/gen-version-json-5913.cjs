// 生成 v5.9.13 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语/英文)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.13-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.13",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.13-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.13 更新：自动回复更懂分寸了 — 修复个别情况下会反复说同一句话、答非所问的问题；" +
    "跟同一个人聊得特别快时会自动缓一缓，不再无限来回刷屏；语音回复如果没发出去，" +
    "具体原因会记进运行日志，售后排查更快。",
  mandatory: true
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
