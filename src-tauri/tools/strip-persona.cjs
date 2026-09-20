// strip-persona.cjs — 大脑上云打包闸: staging 的 persona.json 剥离内置预设 (内置人设改云端语料下发)
// 用法: node strip-persona.cjs <persona.json 路径>
// 输出: stripped=<数量>; UTF8 无 BOM (serde_json 不认 BOM)
"use strict";
const fs = require("fs");
const p = process.argv[2];
if (!p) { console.error("need <persona.json>"); process.exit(2); }
const j = JSON.parse(fs.readFileSync(p, "utf8"));
const before = (j.presets || []).length;
j.presets = (j.presets || []).filter((x) => !x.is_builtin);
fs.writeFileSync(p, JSON.stringify(j, null, 2));
console.log(`stripped=${before - j.presets.length} left=${j.presets.length} active=${j.active || ""}`);
