// 生成 v5.9.8 云端 version.json (changelog 对外话术 — 老板铁律: 禁写内部 bug/内部术语)
const fs = require("fs");
const crypto = require("crypto");
const zip = "release_artifacts/WeikeAI-v5.9.8-setup.zip";
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");
const out = {
  version: "5.9.8",
  url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.8-setup.zip",
  sha256: sha,
  changelog:
    "v5.9.8 更新：界面提示全面优化，所有提示统一为清晰的中文；" +
    "新增「推荐返佣」— 把你的推荐码发给朋友，朋友买套餐首单你拿 20%、续费再拿 10%，满 50 元可提现到微信；" +
    "新增「激活码兑换」— 客服或渠道给的激活码，在账号页输入即可开通；" +
    "语音回复更自然口语化，手机录制的声音原样上传不再压缩。",  // 老板铁律: 对外话术禁内部术语
  mandatory: false
};
fs.writeFileSync("release-artifacts/version.json", JSON.stringify(out, null, 4) + "\n", "utf8");
console.log("version.json OK sha=" + sha);
