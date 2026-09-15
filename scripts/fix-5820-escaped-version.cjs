// 修 5820 脚本里被转义点漏掉的版本串 (踩坑: 克隆时用 split("5.8.19") 替换, 只吃普通点,
//   转义形式 "5\.8\.19" (JS 正则 / PowerShell -match / PS1 里的正则) 全部漏掉 ——
//   后果实测: gen-deploy-5820.cjs 的 zip 过滤器仍匹配 5.8.19 zip, 真的挑中了 5.8.19 的包
//   (sha 0414DDF1…= 5.8.19); deploy 模板的 live json 断言也还在断言 5.8.19。
//   本脚本按"任意点形式"统一替换 + 残留断言, 只改这两个文件。
const fs = require("fs");

const targets = ["scripts/gen-deploy-5820.cjs", "scripts/deploy-v5820-template.ps1"];
const OLD_PLAIN = "5.8.19";
const OLD_ESC = "5\\.8\\.19";
const NEW_PLAIN = "5.8.20";
const NEW_ESC = "5\\.8\\.20";

let total = 0;
for (const f of targets) {
  let s = fs.readFileSync(f, "utf8");
  const beforeEsc = s.split(OLD_ESC).length - 1;
  const beforePlain = s.split(OLD_PLAIN).length - 1;
  s = s.split(OLD_ESC).join(NEW_ESC);
  s = s.split(OLD_PLAIN).join(NEW_PLAIN);
  fs.writeFileSync(f, s, "utf8");
  const back = fs.readFileSync(f, "utf8");
  if (back.includes(OLD_ESC) || back.includes(OLD_PLAIN)) throw new Error(f + ": 仍残留 5.8.19 (任意形式)");
  console.log(`OK  ${f}: 转义形式 ${beforeEsc} 处 + 普通形式 ${beforePlain} 处 -> 5.8.20`);
  total += beforeEsc + beforePlain;
}

// 断言: 关键锚点已就位
const gen = fs.readFileSync("scripts/gen-deploy-5820.cjs", "utf8");
if (!gen.includes("WeikeAI-v5\\.8\\.20-setup")) throw new Error("gen: zip 过滤器未指向 5.8.20");
const tpl = fs.readFileSync("scripts/deploy-v5820-template.ps1", "utf8");
if (!tpl.includes('5\\.8\\.20')) throw new Error("template: live json 断言未指向 5.8.20");
if (!tpl.includes('5.8.20')) throw new Error("template: 版本字面量未更新");
console.log(`\nDONE: ${total} 处修正 + 锚点断言通过`);
