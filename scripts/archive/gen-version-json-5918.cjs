// 生成 v5.9.18 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语/英文)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.18-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.18",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.18-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.18 更新：回复更麻利 — 常见招呼语秒接话不绕弯，发完消息不再空等，连着几条消息也跟得更紧。" +
    "设置里新增「最近处理记录」，哪条消息什么时候回的一目了然，遇到问题您截图我们就能更快定位。" +
    "上一版 v5.9.17: 微信画面出状况会第一时间提醒您。",
  mandatory: true
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
