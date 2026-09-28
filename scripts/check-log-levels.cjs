// check-log-levels.cjs — 失败路径日志级别启发式警告 (9/28 审计 P1-6)
// 背景: runtime_log::info()/debug() 在 release 构建是 no-op (runtime_log.rs:116-124,
//   防机制泄露的设计)。团队已两次被咬 (9/19 语音发没发零痕迹; 5.9.35 排障时把关键
//   info 升级成 warn)。新代码若在失败/拦截路径用 info() = 线上完全隐身。
// 判据 (启发式, **只警告不拦截** — 精确失败分支判定静态做不到, 硬拦会误伤发布链):
//   runtime_log::info( 调用行, 同一行字符串内含失败语义关键词 → 列出提醒改 warn/err。
// 用法: node scripts/check-log-levels.cjs   (永远 exit 0)
const fs = require("fs");
const path = require("path");
const srcDir = path.join(__dirname, "..", "src-tauri", "src");
const FAIL_WORDS = ["失败", "拦截", "拒绝", "中止", "超时", "未送达", "被拒", "误", "不匹配", "拒发", "放弃"];
let hits = 0;
for (const f of fs.readdirSync(srcDir)) {
  if (!f.endsWith(".rs")) continue;
  const lines = fs.readFileSync(path.join(srcDir, f), "utf8").split("\n");
  lines.forEach((ln, i) => {
    if (!/runtime_log::info\(/.test(ln)) return;
    if (FAIL_WORDS.some((w) => ln.includes(w))) {
      console.log(`[log-level WARN] ${f}:${i + 1} 失败语义行用了 info() — release 下隐身, 考虑 warn/err:\n    ${ln.trim().slice(0, 120)}`);
      hits++;
    }
  });
}
if (hits === 0) console.log("[log-level] 无失败路径 info() 命中");
else console.log(`[log-level] ${hits} 处建议复核 (警告级, 不拦发布)`);
process.exit(0);
