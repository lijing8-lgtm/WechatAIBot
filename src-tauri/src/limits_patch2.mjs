import fs from 'fs';
const p = 'D:/minimax_backup/workspace/WechatAIBot-Rust/src-tauri/src/limits.rs';
let t = fs.readFileSync(p, 'utf8');
let n = 0;
function rep(a, b) {
  if (!t.includes(a)) { console.log('MISS: ' + a.slice(0, 70)); process.exitCode = 1; return; }
  t = t.split(a).join(b);
  n++;
}
// status_json 体内: 持读锁时绝不能再进 reply_blocked (内部 roll_if_needed 拿写锁 = 自死锁)
rep(`    let state = if reply_blocked().is_some() {
        "blocked"
    } else if reply_warn() {
        "warn"
    } else {
        "ok"
    };`,
`    let state = if reply_blocked_cached().is_some() {
        "blocked"
    } else {
        // v5.5.4: 预警用读到的快照就地算 (reply_warn 内部会拿写锁, 持读时调用 = 死锁)
        let week_used_now = s.week_used as u64 + PENDING_WEEK.load(Ordering::Relaxed) as u64;
        let month_used_now = s.month_used as u64 + PENDING_MONTH.load(Ordering::Relaxed) as u64;
        let warn_w = daily.is_none()
            && week_used_now * 5 >= week_cap as u64 * 4
            && week_cap.saturating_sub(s.week_used) > 0;
        let warn_m = month_used_now * 5 >= (month_cap as u64 + s.bonus as u64) * 4
            && (month_cap as u64 + s.bonus as u64).saturating_sub(s.month_used as u64) > 0;
        if warn_w || warn_m { "warn" } else { "ok" }
    };`);
// add_pack 尾部: 到账后立即刷一次标志 (少等最多 30 分钟)
rep(`pub fn add_pack(order_id: i64) -> bool {
    roll_if_needed();`,
`pub fn add_pack(order_id: i64) -> bool {
    roll_if_needed();`);
fs.writeFileSync(p, t);
console.log('patch2: ' + n);
