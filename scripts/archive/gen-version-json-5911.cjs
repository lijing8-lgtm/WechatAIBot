// 生成 v5.9.11 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语/英文)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.11-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.11",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.11-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.11 更新：语音回复更省事 — 软件里新增「一键安装语音声卡」，点一下自动装好，" +
    "装好后就能用语音回复客户，不用再自己动手配置；客户连着发好几条消息时，" +
    "现在会一条一条按顺序回复，不会只回第一条；语音开关的状态显示更准确，打开就是打开、关闭就是关闭。",
  mandatory: false
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
