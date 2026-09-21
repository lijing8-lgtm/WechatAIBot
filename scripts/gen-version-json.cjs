// 终审 9/22: 通用 version.json 生成器 — 替代每版手抄的 gen-version-json-*.cjs (106 个一次性脚本的源头之一)。
// 版本号只从 src-tauri/Cargo.toml 读 = 广告版本与包内版本结构性绑定 (旧脚本硬写版本号,
// 三处全漏 bump 时会把旧 exe 挂新号发全量, 该洞已堵死)。
// mandatory 死配置已删: updater.rs 从未消费该字段, 留着只会让发版人误以为"发了强制升级"。
// 用法: node scripts/gen-version-json.cjs "<对外changelog>"
const fs = require("fs");
const path = require("path");
const crypto = require("crypto");

const repo = path.resolve(__dirname, "..");
const cargo = fs.readFileSync(path.join(repo, "src-tauri", "Cargo.toml"), "utf8");
const m = cargo.match(/^version = "(.+)"$/m);
if (!m) { console.error("Cargo.toml 里读不到 version"); process.exit(1); }
const ver = m[1];

const zip = path.join(repo, "release_artifacts", `WeikeAI-v${ver}-setup.zip`);
if (!fs.existsSync(zip)) { console.error(`zip 不存在: ${zip} (先出包)`); process.exit(1); }
const sha = crypto.createHash("sha256").update(fs.readFileSync(zip)).digest("hex");

const changelog = process.argv[2];
if (!changelog || !changelog.trim()) {
  console.error("用法: node scripts/gen-version-json.cjs \"<对外changelog — 禁内部术语/英文>\"");
  process.exit(1);
}

const out = {
  version: ver,
  url: `https://dingdang.asia/microai/downloads/WeikeAI-v${ver}-setup.zip`,
  sha256: sha,
  changelog: changelog.trim(),
};
const dst = path.join(repo, "release-artifacts", "version.json");
fs.writeFileSync(dst, JSON.stringify(out, null, 4) + "\n", "utf8");
console.log(`version.json OK version=${ver} sha=${sha}`);
