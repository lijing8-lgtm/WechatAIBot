// bump.cjs — 参数化版本号 bump (9/28 审计 P0-2, 取代"每版复制一个 bump-59xx.cjs"模式)
// 用法: node scripts/bump.cjs 5.9.44
// 规则: 先跑四处一致校验 (verify-version-sync 同源逻辑) → 不一致直接拒 (防在脏状态上 bump);
//   OLD = 现值唯一, NEW = 入参; 四文件各自 replace 后**逐处断言命中**, 一处 0 命中 = 回滚全部并报错
//   (旧 bump-5942.cjs 曾因 NEW 常量抄错把 5.9.41 写进包名, 断言防同类)。
const fs = require("fs");
const path = require("path");
const root = path.join(__dirname, "..");
const read = (p) => fs.readFileSync(path.join(root, p), "utf8");

const NEW = process.argv[2];
if (!NEW || !/^\d+\.\d+\.\d+$/.test(NEW)) {
  console.error("用法: node scripts/bump.cjs <x.y.z> (必须是三段数字)");
  process.exit(2);
}

// --- 现状 ---
const anchors = {
  "src-tauri/Cargo.toml": /^version = "([^"]+)"/m,
  "src-tauri/tauri.conf.json": /"version"\s*:\s*"([^"]+)"/,
  "src-tauri/tools/installer.nsi": /!define APP_VERSION "([^"]+)"/,
  "src-tauri/Cargo.lock": /name = "wechat-ai-bot"\nversion = "([^"]+)"/,
};
const cur = {};
for (const [f, re] of Object.entries(anchors)) {
  const m = read(f).match(re);
  if (!m) { console.error("FATAL 锚点丢失:", f); process.exit(2); }
  cur[f] = m[1];
}
const uniq = new Set(Object.values(cur));
if (uniq.size !== 1) {
  console.error("BUMP 拒绝执行: 四处版本已不一致 (先在脏源头对齐):", cur);
  process.exit(1);
}
const OLD = cur["src-tauri/Cargo.toml"];
if (OLD === NEW) { console.error("BUMP 无意义: 已是 " + NEW); process.exit(2); }

// --- 改写 (每处独立 old→new 字面串) ---
const edits = [
  ["src-tauri/Cargo.toml", `version = "${OLD}"`, `version = "${NEW}"`],
  ["src-tauri/tauri.conf.json", `"version": "${OLD}"`, `"version": "${NEW}"`],
  ["src-tauri/tools/installer.nsi", `!define APP_VERSION "${OLD}"`, `!define APP_VERSION "${NEW}"`],
  ["src-tauri/Cargo.lock", `name = "wechat-ai-bot"\nversion = "${OLD}"`, `name = "wechat-ai-bot"\nversion = "${NEW}"`],
];
const backups = [];
try {
  for (const [f, a, b] of edits) {
    const p = path.join(root, f);
    const before = fs.readFileSync(p, "utf8"); // p 已是绝对路径, 不再过 read() 二次 join
    backups.push([p, before]);
    const hits = before.split(a).length - 1;
    if (hits < 1) throw new Error(`锚点 0 命中: ${f} (想找 "${a}")`);
    fs.writeFileSync(p, before.split(a).join(b));
  }
} catch (e) {
  for (const [p, text] of backups) fs.writeFileSync(p, text); // 全量回滚
  console.error("BUMP 失败已回滚全部:", e.message);
  process.exit(1);
}

// --- 终验 (复算, 不信任写入) ---
for (const [f, re] of Object.entries(anchors)) {
  const now = read(f).match(re)[1];
  if (now !== NEW) { console.error(`终验失败: ${f} = ${now} 期望 ${NEW}`); process.exit(1); }
}
console.log(`BUMP OK: ${OLD} -> ${NEW} (四处一致, 终验复算通过)`);
