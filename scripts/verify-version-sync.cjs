// verify-version-sync.cjs — 版本号四处一致硬闸 (9/28 审计 P0-2)
// 背景: 版本散布在 Cargo.toml / tauri.conf.json / installer.nsi / Cargo.lock 四处,
//   历史靠"每版复制一个 bump-59xx.cjs"同步 —— split 漏替换转义形式曾实锤把 5.8.19
//   旧包对外发版两次 (fix-5820/5821 注释自陈)。build_installer.ps1:31 已校验三处,
//   本脚本补齐第四处 Cargo.lock, 且独立可跑 (release.ps1 -Build 首行调用)。
// 用法: node scripts/verify-version-sync.cjs   (不一致 exit 1 + 打四处现值)
const fs = require("fs");
const path = require("path");
const root = path.join(__dirname, "..");
const read = (p) => fs.readFileSync(path.join(root, p), "utf8");

function get() {
  const cargo = read("src-tauri/Cargo.toml").match(/^version = "([^"]+)"/m);
  const conf = read("src-tauri/tauri.conf.json").match(/"version"\s*:\s*"([^"]+)"/);
  const nsi = read("src-tauri/tools/installer.nsi").match(/!define APP_VERSION "([^"]+)"/);
  const lock = read("src-tauri/Cargo.lock").match(/name = "wechat-ai-bot"\nversion = "([^"]+)"/);
  if (!cargo || !conf || !nsi || !lock) {
    console.error("FATAL: 版本锚点丢失 (文件被挪/格式变了?):", {
      cargo: !!cargo, conf: !!conf, nsi: !!nsi, lock: !!lock,
    });
    process.exit(2);
  }
  return { cargo: cargo[1], conf: conf[1], nsi: nsi[1], lock: lock[1] };
}

const v = get();
const uniq = new Set(Object.values(v));
if (uniq.size !== 1) {
  console.error("VERSION-ASYNC 四处版本不一致, 禁止出包:", v);
  console.error("修法: node scripts/bump.cjs <新版本> (参数化, 一次写齐四处)");
  process.exit(1);
}
console.log("VERSION-SYNC OK: 四处一致 = " + v.cargo);
