// 生成 v5.9.2 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.2-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.2",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.2-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.2 更新：语音音色扩充到 8 种（6 女 2 男），可按店铺风格挑选；修复部分电脑上语音消息发出的声音异常问题；" +
    "微信窗口过小时会明确弹窗提醒（此前只显示等待中，容易误以为软件在工作）；" +
    "资料学习改为与消息额度统一计费（每学 1 份资料消耗 5 条额度），额度界面更简洁直观；多项细节优化，运行更稳定。",
  mandatory: false
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
