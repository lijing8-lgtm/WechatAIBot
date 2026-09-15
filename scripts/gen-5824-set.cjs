// v5.8.24 脚本集生成 — 从 5822 克隆 (同 gen-5822-set.cjs 的三类坑防护)
//   ① 版本串普通形式 (5.8.22)  ② 版本串转义形式 (5\.8\.22)  ③ 文件名引用 (…-5822…, 无点连写)
const fs = require("fs");

const V_OLD = "5.8.22", V_NEW = "5.8.24";
const E_OLD = "5\\.8\\.22", E_NEW = "5\\.8\\.23";

function gen(from, to, fixes = {}) {
  let s = fs.readFileSync(from, "utf8");
  s = s.split("v5822").join("v5824");            // night-v5822-chain.ps1 (v 紧贴, -5822 吃不到)
  s = s.split("-5822").join("-5824").split("_5822").join("_5824").split("5822-build1").join("5824-build1");
  s = s.split(E_OLD).join(E_NEW).split(V_OLD).join(V_NEW);
  for (const [a, b] of Object.entries(fixes)) s = s.split(a).join(b);
  return s;
}
function assertClean(name, s, olds) {
  for (const o of olds) if (s.includes(o)) throw new Error(name + ": 残留 " + JSON.stringify(o));
}

const olds = [V_OLD, E_OLD];

// bump: OLD 必须是 5.8.22 (链位: 上一版)
let s = gen("scripts/bump-5822.cjs", "scripts/bump-5824.cjs");
assertClean("bump-5824", s, olds);
fs.writeFileSync("scripts/bump-5824.cjs", s, "utf8");

// night chain: $ver 与标题
s = gen("scripts/night-v5822-chain.ps1", "scripts/night-v5824-chain.ps1");
assertClean("night-v5824", s, olds);
fs.writeFileSync("scripts/night-v5824-chain.ps1", s, "utf8");

// detached runner: 文件名引用已由 -5822→-5824 修好
s = gen("scripts/run-chain-5822-detached.ps1", "scripts/run-chain-5824-detached.ps1");
assertClean("run-chain-5824", s, olds);
if (!s.includes("night-v5824-chain.ps1")) throw new Error("run-chain-5824: 未引用 night-v5824-chain.ps1");
fs.writeFileSync("scripts/run-chain-5824-detached.ps1", s, "utf8");

// site replace: OLD 链位 = 5.8.22 (源文件 OLD 可能停在更早版本, 按行正则钉死)
s = gen("scripts/site-5822-replace.cjs", "scripts/site-5824-replace.cjs");
s = s.replace(/const OLD = "[0-9.]+";/, 'const OLD = "' + V_OLD + '";');
assertClean("site-5824", s, [E_OLD]);
if (!s.includes('const OLD = "' + V_OLD + '";') || !s.includes('const NEW = "' + V_NEW + '";')) throw new Error("site-5824: OLD/NEW 不对");
fs.writeFileSync("scripts/site-5824-replace.cjs", s, "utf8");

// write-version-json: changelog 由调用方后改, 这里先克隆
s = gen("scripts/write-version-json-5822.cjs", "scripts/write-version-json-5824.cjs");
assertClean("write-version-json-5824", s, olds);
fs.writeFileSync("scripts/write-version-json-5824.cjs", s, "utf8");

// gen-deploy: 版本形式 + 文件名引用 (模板/产物路径)
s = gen("scripts/gen-deploy-5822.cjs", "scripts/gen-deploy-5824.cjs");
assertClean("gen-deploy-5824", s, olds);
if (!s.includes("deploy-v5824-template.ps1") || !s.includes("deploy-v5824-staged.ps1")) throw new Error("gen-deploy-5824: 文件名引用不对");
fs.writeFileSync("scripts/gen-deploy-5824.cjs", s, "utf8");

// deploy template
s = gen("scripts/deploy-v5822-template.ps1", "scripts/deploy-v5824-template.ps1");
assertClean("deploy-v5824-template", s, olds);
if (!s.includes("WeikeAI-v" + V_NEW + "-setup.zip")) throw new Error("template: zip 名不对");
if (!s.includes('"' + E_NEW + '"')) throw new Error("template: live json 断言(转义形式)不对");
fs.writeFileSync("scripts/deploy-v5824-template.ps1", s, "utf8");

console.log("OK 全部 5824 脚本生成, 断言通过");
