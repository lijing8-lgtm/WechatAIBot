import fs from 'fs';
const p = 'D:/minimax_backup/workspace/WechatAIBot-Rust/src-tauri/src/limits.rs';
let t = fs.readFileSync(p, 'utf8');
let n = 0;
function rep(a, b) {
  if (!t.includes(a)) { console.log('MISS: ' + a.slice(0, 70)); process.exitCode = 1; return; }
  t = t.split(a).join(b);
  n++;
}

// 1) 原子量 + 缓存标志 (插在 QUOTA 声明后)
rep(`static QUOTA: once_cell::sync::Lazy<RwLock<QuotaState>> =
    once_cell::sync::Lazy::new(|| RwLock::new(QuotaState::default()));`,
`static QUOTA: once_cell::sync::Lazy<RwLock<QuotaState>> =
    once_cell::sync::Lazy::new(|| RwLock::new(QuotaState::default()));

// ===== v5.5.4 (老板 9/5 令 "不用那么严格进行消息条数检测和限制, 每小时/半天查一次都行") =====
// 额度检查从"每条消息都拿 QUOTA 写锁"降级为"后台每 30 分钟结算一次"。
// 回复链路只读原子标志, 零锁 — 结构性消灭 QUOTA 写锁堆叠卡死
// (cdb 命名栈铁证: 8 线程排队 lock_exclusive_slow, 前端 limits_status 轮询每轮都拿写锁)。
// 用户多发几十条消息无所谓 (云端按 userId 硬闸, 客户端只是宽松提示)。
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU8, Ordering};
static BLOCKED_FLAG: AtomicU8 = AtomicU8::new(0); // 0=不拦 1=日防刷 2=额度耗尽
static PENDING_MONTH: AtomicU32 = AtomicU32::new(0);
static PENDING_WEEK: AtomicU32 = AtomicU32::new(0);
static TICK_STARTED: AtomicBool = AtomicBool::new(false);
static LAST_TICK: AtomicI64 = AtomicI64::new(0);

/// 回复链路唯一入口: 无锁读标志 (后台 tick 每 30 分钟刷新)
pub fn reply_blocked_cached() -> Option<&'static str> {
    match BLOCKED_FLAG.load(Ordering::Relaxed) {
        1 => Some("quota_daily"),
        2 => Some("quota_exhausted"),
        _ => None,
    }
}

/// 后台结算线程: 每 30 分钟一次 ( roll + 折叠 pending 计数 + 落盘 + 刷新标志 )
pub fn start_quota_tick() {
    if TICK_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::Builder::new()
        .name("quota-tick".into())
        .spawn(|| loop {
            quota_tick_once();
            std::thread::sleep(std::time::Duration::from_secs(1800));
        })
        .ok();
}

fn quota_tick_once() {
    roll_if_needed();
    load_mut(|s| {
        let pm = PENDING_MONTH.swap(0, Ordering::Relaxed) as u32;
        let pw = PENDING_WEEK.swap(0, Ordering::Relaxed) as u32;
        if pm > 0 {
            s.month_used = s.month_used.saturating_add(pm);
        }
        if pw > 0 {
            s.week_used = s.week_used.saturating_add(pw);
        }
        persist(s);
    });
    let blocked = reply_blocked();
    match blocked {
        Some("quota_daily") => BLOCKED_FLAG.store(1, Ordering::Relaxed),
        Some(_) => BLOCKED_FLAG.store(2, Ordering::Relaxed),
        None => BLOCKED_FLAG.store(0, Ordering::Relaxed),
    }
    LAST_TICK.store(now_unix(), Ordering::Relaxed);
}`);

// 2) note_llm_reply → 无锁原子计数 (折叠交给 tick)
rep(`pub fn note_llm_reply() {
    roll_if_needed();
    crate::stats::record_llm_reply(); // 日计数 (体验/无限日防刷闸读数)
    load_mut(|s| {
        s.week_used = s.week_used.saturating_add(1);
        s.month_used = s.month_used.saturating_add(1);
        persist(s);
    });
}`,
`pub fn note_llm_reply() {
    // v5.5.4: 无锁 — 计入原子 pending, 30 分钟后台 tick 折叠进 QUOTA 并落盘
    crate::stats::record_llm_reply(); // 日计数 (体验/无限日防刷闸读数)
    PENDING_MONTH.fetch_add(1, Ordering::Relaxed);
    PENDING_WEEK.fetch_add(1, Ordering::Relaxed);
}`);

// 3) status_json → try_read 永不排队, 不再 roll (roll 归 tick)
rep(`pub fn status_json() -> serde_json::Value {
    roll_if_needed();
    let (month_cap, week_cap, daily, chars_cap, img_cap) = caps();
    let s = QUOTA.read();
    let t = tier();`,
`pub fn status_json() -> serde_json::Value {
    // v5.5.4: try_read 拿不到锁 (极罕见) 就回退上次快照, 前端轮询永不排队成锁堆
    let (month_cap, week_cap, daily, chars_cap, img_cap) = caps();
    let s_guard = QUOTA.try_read();
    let s = match s_guard {
        Some(g) => g,
        None => {
            let pm = PENDING_MONTH.load(Ordering::Relaxed) as u64;
            let pw = PENDING_WEEK.load(Ordering::Relaxed) as u64;
            return serde_json::json!({
                "plan": crate::auth::account_plan_cached(),
                "tier": "标准版", "state": "ok",
                "month_cap": 0, "month_used": pm, "month_left": 0,
                "week_cap": 0, "week_used": pw, "week_left": 0,
                "week_reset_ts": 0, "bonus": 0, "daily_guard": serde_json::Value::Null,
                "daily_used": crate::stats::today_llm_replies(),
                "learn_chars_cap": 0, "learn_chars_used": 0,
                "learn_images_cap": 0, "learn_images_used": 0,
                "warn_ack": false, "block_ack": false, "kb_direct_mode": true,
            });
        }
    };
    let t = tier();`);

fs.writeFileSync(p, t);
console.log('limits.rs patched: ' + n + ' edits');
