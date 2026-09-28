// 写 website/version.json —— sha256 **由 zip 现算**, 严禁手抄 (9/14 抄错一个字符导致
//   客户端防篡改闸正确拦截、发布链断掉的教训)。
// 用法: node scripts/write-version-json-5820.cjs release_artifacts/WeikeAI-v5.8.26-setup-<stamp>.zip
const fs = require("fs");
const crypto = require("crypto");
const path = require("path");

const zipPath = process.argv[2];
if (!zipPath) throw new Error("用法: node scripts/write-version-json-5820.cjs <zip 路径>");
if (!fs.existsSync(zipPath)) throw new Error("zip 不存在: " + zipPath);

const VER = "5.8.26";
const zipName = `WeikeAI-v${VER}-setup.zip`;
// 远端文件名固定为 WeikeAI-v<ver>-setup.zip (不带时间戳) —— 与 deploy 脚本一致
const sha = crypto.createHash("sha256").update(fs.readFileSync(zipPath)).digest("hex");

const json = {
  version: VER,
  url: `https://dingdang.asia/microai/downloads/${zipName}`,
  sha256: sha,
  changelog:
    "v5.8.26 更新：优化各类屏幕显示比例下的界面与操作适配（高分屏/系统放大显示下窗口更整齐，不再出现超出屏幕或按钮点不到）；任务栏图标与语音按钮识别更准",
  mandatory: false,
};

const out = path.join("website", "version.json");
fs.writeFileSync(out, JSON.stringify(json, null, 4) + "\n", "utf8");

// 回读自检: 写进去的 sha 必须等于 zip 现算的 sha (防"写了别的文件/编码坏了")
const back = JSON.parse(fs.readFileSync(out, "utf8"));
if (back.sha256 !== sha) throw new Error("自检失败: 回读 sha 与 zip 现算不符");
if (back.version !== VER) throw new Error("自检失败: version 不是 " + VER);
console.log(`OK  ${out}`);
console.log(`    version = ${back.version}`);
console.log(`    sha256  = ${sha}   (zip 现算, 非手抄)`);
console.log(`    zip     = ${zipName}`);
