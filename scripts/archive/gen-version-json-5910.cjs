// 生成 v5.9.10 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.10-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.10",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.10-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.10 更新：修复运行状态偶尔不同步的问题 — 软件实际在正常工作时，界面偶尔会显示成已停止，" +
    "点「开始运行」没有反应。现在打开软件时界面会自动和运行状态对齐，点一下即可恢复显示；" +
    "回复不再每句都带表情，表情只在少数对话里偶尔出现，更像真人在打字；" +
    "微信被收进托盘时不再自动弹出你的微信窗口，改为在软件里明确提醒你怎么操作。",  // 老板铁律: 对外话术禁内部术语
  mandatory: false
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
