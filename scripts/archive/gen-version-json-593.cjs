// 生成 v5.9.3 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.3-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.3",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.3-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.3 更新：拟人输入组件改为安装时一次性确认（Windows 规定输入法注册需管理员确认一次，之后永不打扰；" +
    "未在安装的电脑上也可随时在 设置→拟人输入引擎 里一键启用）；" +
    "语音回复支持带表情的消息内容（此前这类回复一律走文字）；" +
    "优化微信窗口激活逻辑，窗口不再反复弹跳；语音回复时机设置增加保存校验；多项细节优化，运行更稳定。",
  mandatory: false
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
