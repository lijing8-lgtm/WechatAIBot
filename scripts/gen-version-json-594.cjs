// 生成 v5.9.4 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.4-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.4",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.4-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.4 更新：回复改为像真人一样逐字敲出（打字节奏+微信自带「正在输入中」状态，接待更像真人、更不易被识别为机器人）；" +
    "打字速度采用极速档，几乎不增加等待；上一版拟人输入引擎一次性授权、窗口激活优化等全部保留。多项细节优化，运行更稳定。",
  mandatory: false
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
