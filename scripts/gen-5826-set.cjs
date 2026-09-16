// v5.8.26 脚本集生成 — 从 5.8.25 克隆 (同 gen-5825-set.cjs 的三类坑防护)
//   ① 版本串普通形式 (5.8.25)  ② 版本串转义形式 (5\.8\.25)  ③ 文件名引用 (-5825 / v5825)
const fs = require("fs");

const V_OLD = "5.8.25", V_NEW = "5.8.26";
const E_OLD = "5\\.8\\.25", E_NEW = "5\\.8\\.26";

function gen(from) {
  let s = fs.readFileSync(from, "utf8");
  s = s.split("v5825").join("v5826");
  s = s.split("-5825").join("-5826").split("_5825").join("_5826");
  s = s.split(E_OLD).join(E_NEW).split(V_OLD).join(V_NEW);
  return s;
}
function assertClean(name, s, olds) {
  for (const o of olds) if (s.includes(o)) throw new Error(name + ": 残留 " + JSON.stringify(o));
}

const olds = [V_OLD, E_OLD, "-5825", "v5825"];

for (const [from, to] of [
  ["scripts/night-v5825-chain.ps1", "scripts/night-v5826-chain.ps1"],
  ["scripts/run-chain-5825-detached.ps1", "scripts/run-chain-5826-detached.ps1"],
  ["scripts/deploy-v5825-staged.ps1", "scripts/deploy-v5826-staged.ps1"],
  ["scripts/deploy-v5825-template.ps1", "scripts/deploy-v5826-template.ps1"],
  ["scripts/site-5825-replace.cjs", "scripts/site-5826-replace.cjs"],
  ["scripts/write-version-json-5825.cjs", "scripts/write-version-json-5826.cjs"],
  ["scripts/gen-deploy-5825.cjs", "scripts/gen-deploy-5826.cjs"],
]) {
  if (!fs.existsSync(from)) { console.log("skip (源不存在):", from); continue; }
  const s = gen(from);
  assertClean(to, s, olds);
  fs.writeFileSync(to, s, "utf8");
  console.log("OK", to);
}
console.log("5826 脚本集完成 (bump-5826.cjs 已单独存在)");
