// v5.8.24 版本号四处对齐 (锚点断言, 缺一处就报错退出)
//   历史教训: 5.7.3 漏改 Cargo.toml → 客户永远弹更新; 5.8.13 漏改 tauri.conf.json 同理。
//   所以这里对每处都要求"恰好改到一处", 改不到/改到多处一律失败, 不静默放过。
const fs = require("fs");

const OLD = "5.8.23";
const NEW = "5.8.24";

const targets = [
  { file: "src-tauri/Cargo.toml", anchor: `version = "${OLD}"`, repl: `version = "${NEW}"`, label: "Cargo.toml (package)" },
  { file: "src-tauri/tauri.conf.json", anchor: `"version": "${OLD}"`, repl: `"version": "${NEW}"`, label: "tauri.conf.json" },
  { file: "src-tauri/tools/installer.nsi", anchor: `!define APP_VERSION "${OLD}"`, repl: `!define APP_VERSION "${NEW}"`, label: "installer.nsi" },
];

let changed = 0;
for (const t of targets) {
  const src = fs.readFileSync(t.file, "utf8");
  const n = src.split(t.anchor).length - 1;
  if (n !== 1) throw new Error(`${t.label}: 期望锚点恰好 1 处, 实际 ${n} 处 (${t.anchor})`);
  fs.writeFileSync(t.file, src.split(t.anchor).join(t.repl), "utf8");
  console.log(`OK  ${t.label} -> ${NEW}`);
  changed++;
}

// Cargo.lock: 必须改到 wechat-ai-bot 这个包的那一行, 不能碰其它包的版本号
{
  const file = "src-tauri/Cargo.lock";
  const lines = fs.readFileSync(file, "utf8").split("\n");
  let idx = -1;
  for (let i = 0; i < lines.length; i++) {
    if (lines[i].trim() === 'name = "wechat-ai-bot"') { idx = i; break; }
  }
  if (idx < 0) throw new Error("Cargo.lock: 未找到 wechat-ai-bot 包");
  // 其后的第一条 version = "..." 就是它自己的版本
  let vIdx = -1;
  for (let i = idx + 1; i < Math.min(idx + 6, lines.length); i++) {
    if (/^version = "/.test(lines[i].trim())) { vIdx = i; break; }
  }
  if (vIdx < 0) throw new Error("Cargo.lock: wechat-ai-bot 后未找到 version 行");
  if (lines[vIdx].trim() !== `version = "${OLD}"`) {
    throw new Error(`Cargo.lock: 期望 ${OLD}, 实际 ${JSON.stringify(lines[vIdx])}`);
  }
  lines[vIdx] = `version = "${NEW}"`;
  fs.writeFileSync(file, lines.join("\n"), "utf8");
  console.log(`OK  Cargo.lock (wechat-ai-bot) -> ${NEW}`);
  changed++;
}

if (changed !== 4) throw new Error(`应有 4 处, 实际改了 ${changed} 处`);

// 收尾自检: 四处都必须不再出现旧版本号 (打错一处也不会漏)
for (const f of ["src-tauri/Cargo.toml", "src-tauri/Cargo.lock", "src-tauri/tauri.conf.json", "src-tauri/tools/installer.nsi"]) {
  const s = fs.readFileSync(f, "utf8");
  if (f.endsWith("Cargo.lock")) continue; // lock 里还有别的包, 不能用全局检查
  if (s.includes(`"${OLD}"`) || s.includes(`"${OLD}`)) throw new Error(`${f} 仍残留 ${OLD}`);
}
console.log(`\nDONE: 版本号四处 = ${NEW}`);
