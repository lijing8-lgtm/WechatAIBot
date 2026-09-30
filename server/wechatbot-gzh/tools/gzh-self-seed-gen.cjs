// 自营租户 seed 配置生成器 (P1 迁移一次性工具)
// 纪律=行为零变化: system_prompt 从桥源码里把 SELF_SYSTEM_PROMPT 数组**原样抠出**, 不手抄(手抄必漂)。
// 运行: node tools/gzh-self-seed-gen.cjs  → 打印 JSON (落 self-config.json 供 gzh-admin tenant-upsert --config-file)
const fs = require("fs");
const vm = require("vm");
const path = require("path");

const src = fs.readFileSync(path.join(__dirname, "..", "server.js"), "utf8");

// 抠 "const NAME = [ ... ].join("\n");" 形态的字面量数组
function grabConst(name) {
  const re = new RegExp("const " + name + " = (\\[[\\s\\S]*?\\])\\.join\\(\"\\\\n\"\\)");
  const m = src.match(re);
  if (!m) throw new Error("const not found: " + name);
  return vm.runInNewContext(m[1]).join("\n"); // 抠数组本体后按源码同款 join, 保证逐字节一致
}
function grabStringConst(name) {
  const re = new RegExp('const ' + name + ' = "((?:[^"\\\\]|\\\\.)*)"');
  const m = src.match(re);
  if (!m) throw new Error("string const not found: " + name);
  return JSON.parse('"' + m[1] + '"');
}

const cfg = {
  system_prompt: grabConst("SELF_SYSTEM_PROMPT"),
  subscribe_text: grabStringConst("DEFAULT_SUBSCRIBE"),
  default_fallback: grabStringConst("DEFAULT_FALLBACK_TEXT"),
  image_note: grabStringConst("DEFAULT_IMAGE_NOTE"),
  expired_reply: grabStringConst("DEFAULT_EXPIRED_REPLY"),
  quota_reply: grabStringConst("DEFAULT_QUOTA_REPLY"),
};
// sanity: 与桥源码常量逐字节一致由构造保证; 再钉两条硬断言防抠错
if (!cfg.system_prompt.includes("由杉信息软件") || !cfg.system_prompt.includes("月卡68")) throw new Error("seed sanity FAIL prompt");
if (!cfg.default_fallback.includes("dingdang.asia")) throw new Error("seed sanity FAIL fallback");
console.log(JSON.stringify(cfg, null, 2));
