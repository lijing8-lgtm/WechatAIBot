// make-heartbeat-patch.cjs — 把 /api/heartbeat 端点外科插入「线上版」server.js
// 背景: 仓内 server.js 带 qianniu 扩段 (9360e67, 未部署), 线上没有 — 整文件覆盖=千牛泄漏。
// 做法: 锚点 = verify 端点函数体 (两版逐字节一致), 在其后插入仓内的 6.5 心跳段。
const fs = require("fs");

const repoSrc = fs.readFileSync("server/wechatbot-auth/src/server.js", "utf8");
const ecsSrc = fs.readFileSync(process.argv[2] || "/tmp/server-ecs.js", "utf8");

// 1) 从仓内版提取心跳段 (6.5 注释头 → 端点闭合 "});" 直到 referral 分隔线前)
const startMark = "// 6.5 客户行为统计心跳";
const endMark = "// 7. 推荐返佣";
const si = repoSrc.indexOf(startMark);
const ei = repoSrc.indexOf(endMark);
if (si < 0 || ei < 0 || ei <= si) { console.error("FAIL: 仓内版找不到心跳段锚点"); process.exit(1); }
// 往回吃到分隔线 "====" 行首
const sepIdx = repoSrc.lastIndexOf("// ====", si);
const block = repoSrc.slice(sepIdx, ei).replace(/\s+$/, "") + "\n\n";

// 2) 线上版锚点 = verify 端点结尾 (以其独有上下文定位: verify 函数体后的空行+分隔线)
const anchor = `    console.error("[VERIFY] ERROR", e);
    res.status(500).json(err(500, "服务异常: " + e.message));
  }
});
`;
const ai = ecsSrc.indexOf(anchor);
if (ai < 0) { console.error("FAIL: 线上版找不到 verify 锚点"); process.exit(1); }
if (ecsSrc.indexOf(anchor) !== ecsSrc.lastIndexOf(anchor)) { console.error("FAIL: verify 锚点不唯一"); process.exit(1); }
if (ecsSrc.includes(startMark)) { console.error("FAIL: 线上版已含心跳段, 勿重复打补丁"); process.exit(1); }

const insertAt = ai + anchor.length;
const out = ecsSrc.slice(0, insertAt) + "\n" + block + ecsSrc.slice(insertAt);

const outPath = process.argv[3] || "/tmp/server-ecs-patched.js";
fs.writeFileSync(outPath, out);
console.log("OK: 补丁已生成 →", outPath);
console.log("  原行数:", ecsSrc.split("\n").length, "→ 新行数:", out.split("\n").length);
console.log("  心跳段行数:", block.split("\n").length);
// 3) 自检: 补丁不含 qianniu
if (out.includes("qianniu")) { console.error("FAIL: 补丁产物含 qianniu 字样, 拒交"); process.exit(1); }
console.log("  qianniu 自检: 干净 (0 命中)");
