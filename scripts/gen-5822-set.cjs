// v5.8.22 脚本集生成 — 从 5821 克隆。一个脚本吃掉三类坑:
//   ① 版本串普通形式 (5.8.21)  ② 版本串转义形式 (5\.8\.21)  ③ 文件名引用 (…-5821…, 无点连写)
//   5821 轮实证: ③不换 → runner 引到旧 chain; ②不换 → gen-deploy 挑错 zip; bump/site 的 OLD 有链位偏移。
const fs = require("fs");

const V_OLD = "5.8.21", V_NEW = "5.8.22";
const E_OLD = "5\\.8\\.21", E_NEW = "5\\.8\\.22";

function gen(from, to, fixes = {}) {
  let s = fs.readFileSync(from, "utf8");
  s = s.split("v5821").join("v5822");            // night-v5821-chain.ps1 (v 紧贴, -5821 吃不到)
  s = s.split("-5821").join("-5822").split("_5821").join("_5822").split("5821-build1").join("5822-build1");
  s = s.split(E_OLD).join(E_NEW).split(V_OLD).join(V_NEW);
  for (const [a, b] of Object.entries(fixes)) s = s.split(a).join(b);
  return s;
}
function assertClean(name, s, olds) {
  for (const o of olds) if (s.includes(o)) throw new Error(name + ": 残留 " + JSON.stringify(o));
}

const olds = [V_OLD, E_OLD];

// bump: OLD 必须是 5.8.21 (链位: 上一版)
let s = gen("scripts/bump-5821.cjs", "scripts/bump-5822.cjs");
assertClean("bump-5822", s, olds);
fs.writeFileSync("scripts/bump-5822.cjs", s, "utf8");

// night chain: $ver 与标题
s = gen("scripts/night-v5821-chain.ps1", "scripts/night-v5822-chain.ps1");
assertClean("night-v5822", s, olds);
fs.writeFileSync("scripts/night-v5822-chain.ps1", s, "utf8");

// detached runner: 文件名引用已由 -5821→-5822 修好
s = gen("scripts/run-chain-5821-detached.ps1", "scripts/run-chain-5822-detached.ps1");
assertClean("run-chain-5822", s, olds);
if (!s.includes("night-v5822-chain.ps1")) throw new Error("run-chain-5822: 未引用 night-v5822-chain.ps1");
fs.writeFileSync("scripts/run-chain-5822-detached.ps1", s, "utf8");

// site replace: OLD 链位 = 5.8.21 (源文件 OLD 可能停在更早版本, 按行正则钉死)
s = gen("scripts/site-5821-replace.cjs", "scripts/site-5822-replace.cjs");
s = s.replace(/const OLD = "[0-9.]+";/, 'const OLD = "' + V_OLD + '";');
assertClean("site-5822", s, [E_OLD]);
if (!s.includes('const OLD = "' + V_OLD + '";') || !s.includes('const NEW = "' + V_NEW + '";')) throw new Error("site-5822: OLD/NEW 不对");
fs.writeFileSync("scripts/site-5822-replace.cjs", s, "utf8");

// write-version-json: changelog 由调用方后改, 这里先克隆
s = gen("scripts/write-version-json-5821.cjs", "scripts/write-version-json-5822.cjs");
assertClean("write-version-json-5822", s, olds);
fs.writeFileSync("scripts/write-version-json-5822.cjs", s, "utf8");

// gen-deploy: 版本形式 + 文件名引用 (模板/产物路径)
s = gen("scripts/gen-deploy-5821.cjs", "scripts/gen-deploy-5822.cjs");
assertClean("gen-deploy-5822", s, olds);
if (!s.includes("deploy-v5822-template.ps1") || !s.includes("deploy-v5822-staged.ps1")) throw new Error("gen-deploy-5822: 文件名引用不对");
fs.writeFileSync("scripts/gen-deploy-5822.cjs", s, "utf8");

// deploy template
s = gen("scripts/deploy-v5821-template.ps1", "scripts/deploy-v5822-template.ps1");
s = s.split("gen-deploy-5822.cjs").join("gen-deploy-5822.cjs");
assertClean("deploy-v5822-template", s, olds);
if (!s.includes("WeikeAI-v" + V_NEW + "-setup.zip")) throw new Error("template: zip 名不对");
if (!s.includes('"' + E_NEW + '"')) throw new Error("template: live json 断言(转义形式)不对");
fs.writeFileSync("scripts/deploy-v5822-template.ps1", s, "utf8");

console.log("OK 全部 5822 脚本生成, 断言通过");
