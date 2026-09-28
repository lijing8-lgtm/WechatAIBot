// 生成 v5.9.17 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语/英文)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.17-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.17",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.17-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.17 更新：AI 现在能第一时间发现微信自身画面出了状况 — 微信聊天界面卡住读不到消息时会立刻提醒您" +
    "重启微信恢复，不会再出现漏了消息却毫不知情的情况；软件各项操作的响应也更顺滑。" +
    "上一版 v5.9.16: 长时间连续运行大幅加固。",
  mandatory: true
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
