// 生成 v5.9.12 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语/英文)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.12-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.12",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.12-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.12 更新：语音声卡一键安装更稳了 — 之前部分电脑点「一键安装语音声卡」会提示失败，" +
    "现在各种电脑都能一次装好，装完当场就能用语音回复客户；使用帮助里补上了语音回复的完整说明，" +
    "遇到问题照着帮助一步步点就行。",
  mandatory: false
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
