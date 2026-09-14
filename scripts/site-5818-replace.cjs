// v5.8.18 官网版本号同步 (14 个页面 + 下载链接)
// 做法: 只替换 "5.8.17" 这个精确串 (含 "WeikeAI-v5.8.17-setup.zip" 里的那份), 并断言
//   替换前后总出现次数守恒 —— 防止误伤别处的 5.8.x 文案或漏改某个页面。
// 顺序要求: 必须在 zip 上传并由远端 sha 校验通过**之后**才推页面, 否则下载链接会 404
//   (该纪律由 deploy 脚本保证, 这里只管改本地文件)。
const fs = require("fs");
const path = require("path");

const OLD = "5.8.17";
const NEW = "5.8.18";
const webRoot = "website";

function walk(dir, acc = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p, acc);
    else if (e.name.endsWith(".html")) acc.push(p);
  }
  return acc;
}

const pages = walk(webRoot);
let filesChanged = 0;
let totalRepl = 0;
const changed = [];
for (const p of pages) {
  const src = fs.readFileSync(p, "utf8");
  const n = src.split(OLD).length - 1;
  if (n === 0) continue;
  const out = src.split(OLD).join(NEW);
  // 守恒断言: 替换后新串出现次数必须等于旧串原出现次数
  const after = out.split(NEW).length - 1;
  const before = src.split(NEW).length - 1;
  if (after !== before + n) throw new Error(`${p}: 替换次数不守恒 (${before} -> ${after}, 应 +${n})`);
  if (out.includes(OLD)) throw new Error(`${p}: 仍残留 ${OLD}`);
  fs.writeFileSync(p, out, "utf8");
  filesChanged++;
  totalRepl += n;
  changed.push(`${p} (${n})`);
}
if (filesChanged === 0) throw new Error(`没有任何页面包含 ${OLD} —— 版本号可能已被改过, 停止`);
console.log(`OK  ${filesChanged} 个页面, 共 ${totalRepl} 处 ${OLD} -> ${NEW}`);
changed.forEach((c) => console.log("    " + c));
