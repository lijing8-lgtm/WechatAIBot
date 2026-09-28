// 生成 v5.9.20 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语/英文)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.20-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.20",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.20-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.20 更新：名单更好用了 — 添加联系人后立即保存生效，不用再单独点保存，" +
    "每次添加/删除都会显示保存结果，加了名单马上就能回复；" +
    "语音消息转出的文字不会再被误点收起，接待更连贯；客户开口索要文件（如报价单）时发送更可靠。" +
    "上一版 v5.9.19: AI 回复的聪明程度与稳定性全面升级。",
  mandatory: true
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
