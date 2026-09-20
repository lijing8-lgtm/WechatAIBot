// 生成 v5.9.16 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语/英文)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.16-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.16",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.16-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.16 更新：长时间连续运行的稳定性大幅升级 — 界面不再卡住，开始与停止消息识别更顺滑；" +
    "微信未登录或窗口被隐藏时，提示更清楚，一眼就知道该做什么。" +
    "上一版 v5.9.15: 看图能力大幅升级。",
  mandatory: true
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
