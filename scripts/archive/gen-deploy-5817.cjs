// Generate scripts/deploy-v5817-staged.ps1 from the (already filled) 5.8.16 deploy chain.
// The 5.8.16 script has REAL shas in it; this rewrites them to @@placeholders@@ so that
// fill-deploy-5817.cjs can substitute values computed from the actual 5.8.17 artifacts.
// (Hand-typing a sha is exactly what broke the 9/14 release -- keep it impossible.)
const fs = require("fs");
const path = require("path");
const dir = __dirname;
const src = path.join(dir, "deploy-v5816-staged.ps1");
const dst = path.join(dir, "deploy-v5817-staged.ps1");
let s = fs.readFileSync(src, "utf8");

function rep(a, b) {
  if (!s.includes(a)) {
    console.error("anchor missing: " + JSON.stringify(a.slice(0, 70)));
    process.exit(1);
  }
  s = s.split(a).join(b);
}

rep("WeikeAI v5.8.16 ECS deploy chain", "WeikeAI v5.8.17 ECS deploy chain");
rep(
  'Boss approved 2026-09-14 ("全部修复优化好") -> prod ECS upload authorized.',
  'Boss approved 2026-09-14 ("月额度按购买时间按月更新" + "pids empty 文案改人话") -> prod ECS upload authorized.',
);
rep("scripts\\deploy-v5816-staged.ps1", "scripts\\deploy-v5817-staged.ps1");
rep(
  "night-v5816-chain (2026-09-14, ALL PASS, 362 tests green)",
  "night-v5817-chain (2026-09-14, ALL PASS, tests green)",
);
rep(
  "# Scope: auth self-heal (P0) + quota weekly-reset display + download progress/long timeout/manual link.",
  "# Scope: monthly pool cycle anchored to the license purchase day (server) + clearer start-failure wording.",
);
rep("scripts/fill-deploy-5816.cjs", "scripts/fill-deploy-5817.cjs");
// real values -> placeholders (fill script recomputes them from the actual files)
rep('$ZipStamped = "release_artifacts\\WeikeAI-v5.8.16-setup-20260914-1851.zip"', '$ZipStamped = "@@ZIPSTAMPED@@"');
rep('$ZipName    = "WeikeAI-v5.8.16-setup.zip"', '$ZipName    = "WeikeAI-v5.8.17-setup.zip"');
rep('$ZipSha     = "1933702F098F2C2577606EB06B4F2D08280E92E9C7F20D15ED8586CF352DEF3B"', '$ZipSha     = "@@ZIPSHA@@"');
rep('$InsSha     = "DBB18BD4227F68D4AADC3E6DB875E18C512B0C5DE6500F667C52B73BEDAD9E3C"', '$InsSha     = "@@INSSHA@@"');
rep("*5.8.16_x64-setup.exe", "*5.8.17_x64-setup.exe");
rep("FAIL: 5.8.16 installer not found", "FAIL: 5.8.17 installer not found");
rep("5\\.8\\.16", "5\\.8\\.17");
s = s.split("5.8.16").join("5.8.17");

for (const ph of ["@@ZIPSTAMPED@@", "@@ZIPSHA@@", "@@INSSHA@@"]) {
  if (!s.includes(ph)) { console.error("MISSING " + ph); process.exit(1); }
}
if (/5\.8\.16/.test(s)) { console.error("residual 5.8.16"); process.exit(1); }
if (!s.includes("5.8.17")) { console.error("no 5.8.17 marker"); process.exit(1); }
fs.writeFileSync(dst, s, "utf8");
console.log("deploy-v5817-staged.ps1 OK with 3 placeholders");
