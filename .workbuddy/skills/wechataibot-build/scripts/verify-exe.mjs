#!/usr/bin/env node
/**
 * WechatAIBot-Rust EXE 验证脚本
 *
 * 实际可靠验证项:
 *   1) 与老 EXE 的 byte diff > 1KB (排除 PE 时间戳抖动)
 *   2) dist 里的 [name]-[hash].{js,css} 字面 hash 在 EXE 中 (说明 frontendDist 真的 embed 了)
 *   3) backend 命令名/event 名字面量在 EXE 中 (说明 Rust 重 build)
 *
 * 注意: dist 内容是 brotli 压缩进 EXE 的, 原始中文字符串"实时事件流"等不会以
 * 明文出现 (熵编码后是 binary 流). 只有 filename hash 才有 verbatim reference.
 *
 * 用法: node verify-exe.mjs <new_exe> [<old_exe>]
 * 退出码: 0 = 通过, 1 = 失败
 */
import { readFileSync, statSync, readdirSync } from "node:fs";
import { resolve, join } from "node:path";

const args = process.argv.slice(2);
if (args.length < 1) {
  console.error("用法: node verify-exe.mjs <new_exe> [<old_exe>]");
  process.exit(2);
}
const newPath = resolve(args[0]);
let oldPath = null;
if (args[1]) oldPath = resolve(args[1]);

console.log(`[verify] new: ${newPath}`);
console.log(`[verify] old: ${oldPath || "(none)"}`);

// 1. File exists + size
let newStat, oldStat;
try {
  newStat = statSync(newPath);
} catch (e) {
  console.error(`[FAIL] new EXE 不存在: ${e.message}`);
  process.exit(1);
}
console.log(`[info] new EXE size: ${newStat.size} bytes`);

if (oldPath) {
  try {
    oldStat = statSync(oldPath);
    console.log(`[info] old EXE size: ${oldStat.size} bytes`);
  } catch {}
}

const data = readFileSync(newPath);

// 2. dist/ 里读现行 hash
let distHashes = [];
const distDir = resolve("./dist/assets");
try {
  const files = readdirSync(distDir);
  distHashes = files
    .filter((f) => /^index-[A-Za-z0-9_\-]{6,15}\.(js|css)$/.test(f))
    .map((f) => f);
} catch {
  console.log("[warn] ./dist/assets/ 不可读, 跳过 hash 检查 (会回退 byte diff)");
}

console.log("\n=== frontend dist bundle hashes (literal in EXE) ===");
if (distHashes.length === 0) {
  console.log("  [warn] no dist hash files found in ./dist/assets/");
}
const frontendHits = distHashes.map((h) => ({
  name: h,
  found: data.includes(Buffer.from(h, "utf-8")),
}));
for (const h of frontendHits)
  console.log(`  ${h.found ? "[HIT]" : "[MISS]"}  ${h.name}`);

// 3. Backend 字面引用
const backendPatterns = [
  "bot-status", "fallback", "套餐", "rules", "home", "persona",
];
const backendHits = backendPatterns.map((p) => ({
  name: p,
  found: data.includes(Buffer.from(p, "utf-8")),
}));
console.log("\n=== backend patterns (Tauri runtime literals) ===");
for (const h of backendHits)
  console.log(`  ${h.found ? "[HIT]" : "[MISS]"}  ${h.name}`);

const frontendHitCount = frontendHits.filter((h) => h.found).length;
const backendHitCount = backendHits.filter((h) => h.found).length;
console.log(`\n[stats] frontend hits: ${frontendHitCount} / ${frontendHits.length}`);
console.log(`[stats] backend  hits: ${backendHitCount} / ${backendHits.length}`);

// 4. 与老 EXE 的 byte diff
let byteDiff = 0;
let byteLevelDiff = 0;
if (oldStat) {
  const oldData = readFileSync(oldPath);
  byteDiff = Math.abs(newStat.size - oldStat.size);
  byteLevelDiff = 0;
  const minLen = Math.min(oldData.length, data.length);
  for (let i = 0; i < minLen; i++) if (oldData[i] !== data[i]) byteLevelDiff++;
  byteDiff = Math.max(byteDiff, byteLevelDiff);
  console.log(
    `\n[diff] size delta: ${newStat.size - oldStat.size}, byte-level: ${byteLevelDiff}`
  );
}

// 5. 判定
const errors = [];
if (frontendHits.length && frontendHitCount === 0)
  errors.push(`dist hash 没在 EXE 找到 (0/${frontendHits.length}), 没 embed`);
if (backendHitCount < 4)
  errors.push(`backend 字面引用不足 (${backendHitCount}/${backendHits.length})`);
if (oldStat && byteDiff < 1000)
  errors.push(`与老 EXE 字节差异过小 (${byteDiff} bytes), 极可能仅时间戳抖动`);

if (errors.length) {
  console.error("\n[FAIL] EXE 验证未通过:");
  for (const e of errors) console.error("  - " + e);
  console.error("");
  console.error("💡 如果 frontendHits = 0:");
  console.error("   Tauri 2 frontendDist embed 是 proc-macro tauri::generate_context!()");
  console.error("   它在 src-tauri/src/lib.rs 编译时跑, 但 cargo incremental cache 经常 stale.");
  console.error("");
  console.error("   解决步骤:");
  console.error("   1. 在 src-tauri/src/lib.rs 顶部 append 一行无害注释 (rustc 看内容不看 mtime)");
  console.error("   2. cd src-tauri && cargo clean -p wechat-ai-bot");
  console.error("   3. cargo tauri build --no-bundle   (不要用 cargo build, 用 tauri-cli)");
  console.error("   4. node verify-exe.mjs 再跑一次");
  process.exit(1);
}

console.log("\n[PASS] EXE 验证通过 — dist 已 embed, backend 已 link, 与老 EXE 区别显著.");
