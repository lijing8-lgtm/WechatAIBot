// 生成 v5.9.7 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.7-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.7",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.7-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.7 更新：「开始运行 / 停止运行」点一下立即生效（停止后不会再回复任何消息）；" +
    "安装时的权限确认窗口现在显示本软件名称，并会明确提示启用结果；" +
    "提升回复稳定性：修复个别电脑上「能识别消息、回复却没发出去」的情况，未启用「拟人输入」的电脑会自动改用粘贴方式发送，并在主界面提供一键启用；" +
    "修复客户连发多条消息时可能漏回最新一条的问题（同时刻只回一次、永远回最新内容）；" +
    "未登录、未点击「开始运行」时软件不会进行任何操作；多项细节优化。",
  mandatory: false
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
