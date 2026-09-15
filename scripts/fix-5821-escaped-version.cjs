// v5.8.21 发布脚本版本串修正 — 把 5821 克隆里残留的 5.8.20 (普通+转义两种形式) 统一换成 5.8.21。
// 背景: 上一轮 5820 克隆时漏掉转义形式 5\.8\.19 → gen-deploy 真挑中了 5.8.19 的包。
//   这次用本脚本(文件级, 不走命令行转义)统一替换 + 残留断言, 两形式都吃。
const fs = require("fs");

const targets = ["scripts/gen-deploy-5821.cjs", "scripts/deploy-v5821-template.ps1"];
const pairs = [
  ["5\\.8\\.20", "5\\.8\\.21"], // 转义形式先换 (否则普通替换会把 5\.8\.20 里的 5.8.20 部分吃掉产生 5\.8\.21? 不会, 但先换转义更稳)
  ["5.8.20", "5.8.21"],
];
let changedTotal = 0;
for (const f of targets) {
  let s = fs.readFileSync(f, "utf8");
  let n = 0;
  for (const [a, b] of pairs) {
    const c = s.split(a).length - 1;
    if (c > 0) { s = s.split(a).join(b); n += c; }
  }
  fs.writeFileSync(f, s, "utf8");
  const back = fs.readFileSync(f, "utf8");
  if (back.includes("5\\.8\\.20") || back.includes("5.8.20")) throw new Error(f + ": 仍残留 5.8.20 (任意形式)");
  console.log(`OK  ${f}: ${n} 处 -> 5.8.21`);
  changedTotal += n;
}
// 关键锚点断言
const g = fs.readFileSync("scripts/gen-deploy-5821.cjs", "utf8");
if (!g.includes("/^WeikeAI-v5\\.8\\.21-setup-")) throw new Error("gen: zip 过滤器未指向 5.8.21 (转义形式)");
const t = fs.readFileSync("scripts/deploy-v5821-template.ps1", "utf8");
if (!t.includes('"5\\.8\\.21"')) throw new Error("template: live json 断言未指向 5.8.21 (转义形式)");
if (!t.includes("WeikeAI-v5.8.21-setup.zip")) throw new Error("template: zip 名未指向 5.8.21");
console.log(`\nDONE: ${changedTotal} 处修正, 锚点断言全过`);
