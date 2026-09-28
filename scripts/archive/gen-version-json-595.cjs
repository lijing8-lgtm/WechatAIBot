// 生成 v5.9.5 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.5-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.5",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.5-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.5 更新：修复部分电脑上升级卡住不动的问题（现在会明确显示「正在安装，软件将自动重启」，不再让人干等）；" +
    "较长语音消息的转文字识别更完整（此前部分长语音会漏读，现在会多等一会儿确保文字读全）；升级流程增加超时保护与手动下载兜底。多项细节优化，运行更稳定。",
  mandatory: false
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
