// Generate scripts/deploy-v5816-staged.ps1 from the 5.8.15 chain.
// The three artifact facts (zip path / zip sha / installer sha) are left as @@placeholders@@
// and filled by fill-deploy-5816.cjs from the real files -- sha is NEVER hand-typed
// (9/14 incident: one hand-copied character made the client's tamper gate reject the package).
const fs = require("fs");
const path = require("path");
const dir = __dirname;
let s = fs.readFileSync(path.join(dir, "deploy-v5815-staged.ps1"), "utf8");

function rep(a, b) {
  if (!s.includes(a)) {
    console.error("anchor missing: " + JSON.stringify(a.slice(0, 70)));
    process.exit(1);
  }
  s = s.split(a).join(b);
}

rep("WeikeAI v5.8.15 ECS deploy chain", "WeikeAI v5.8.16 ECS deploy chain");
rep(
  'Boss approved 2026-09-14 ("可以了，部署") -> prod ECS upload authorized.',
  'Boss approved 2026-09-14 ("全部修复优化好") -> prod ECS upload authorized.',
);
rep("deploy-v5815-staged.ps1", "deploy-v5816-staged.ps1");
rep(
  "night-v5815-chain (2026-09-14 12:50, ALL PASS, 359 tests green)",
  "night-v5816-chain (2026-09-14, ALL PASS, 362 tests green)",
);
rep(
  "# NOTE: these are the ICON-FIXED build. The 12:18 build (payload 976C5C69...) is superseded.",
  "# NOTE: the three artifact facts below are filled by scripts/fill-deploy-5816.cjs from the real files (sha never hand-typed).\n# Scope: auth self-heal (P0) + quota weekly-reset display + download progress/long timeout/manual link.",
);
rep('$ZipStamped = "release_artifacts\\WeikeAI-v5.8.15-setup-20260914-1250.zip"', '$ZipStamped = "@@ZIPSTAMPED@@"');
rep('$ZipName    = "WeikeAI-v5.8.15-setup.zip"', '$ZipName    = "WeikeAI-v5.8.16-setup.zip"');
rep('$ZipSha     = "8A6E1FA02EC0FAFA5F53F59E71079E7B91B49F80A83540EDC72BCAB6456AAC67"', '$ZipSha     = "@@ZIPSHA@@"');
rep('$InsSha     = "F8F568DAA97E0CEF807645322BA5FE19F777AE6C0FA9A929F5AB77E8086D34B3"', '$InsSha     = "@@INSSHA@@"');
s = s.split("*5.8.15_x64-setup.exe").join("*5.8.16_x64-setup.exe");
s = s.split("FAIL: 5.8.15 installer not found").join("FAIL: 5.8.16 installer not found");
s = s.split("5\\.8\\.15").join("5\\.8\\.16");
s = s.split("5.8.15").join("5.8.16");

for (const n of ["@@ZIPSTAMPED@@", "@@ZIPSHA@@", "@@INSSHA@@"]) {
  if (!s.includes(n)) { console.error("MISSING placeholder " + n); process.exit(1); }
}
if (/5\.8\.15/.test(s)) { console.error("residual 5.8.15 in deploy script"); process.exit(1); }
fs.writeFileSync(path.join(dir, "deploy-v5816-staged.ps1"), s, "utf8");
console.log("deploy-v5816-staged.ps1 OK with 3 placeholders");
