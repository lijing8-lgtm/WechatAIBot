// stats.rs - v5.3 (老板 8/25 17:45+ 拍板: 统计驾驶舱)
// 全局统计: fire 数, reply 数, 命中率, 平均延迟, 今日/本周/全部
// 数据持久化: data/stats.json (每日 0 点滚动, 历史按天存)
// 实时推送: "bot-stats" event 给前端
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Instant;

/// 单日统计
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct DayStats {
    pub date: String,                // "2026-08-25"
    pub fires: u32,                  // 触发次数 (消息 fire)
    pub replies: u32,                // 回复成功次数
    pub dedup_skips: u32,            // 防抖跳过
    pub kb_hits: u32,                // KB 命中
    pub dead_loops: u32,             // 死循环检测
    pub blacklist_skips: u32,        // 黑名单跳过
    pub group_skips: u32,            // 群聊未@跳过
    pub total_latency_ms: u64,       // 累计延迟 (ms)
    pub reply_count_for_avg: u32,    // 用于算平均延迟的回复数
    // A30-6 计量面板(老板 9/3 拍板): 成本工程观测指标
    #[serde(default)]
    pub cache_hits: u32,             // 语义缓存命中 (0 token 直返)
    #[serde(default)]
    pub cache_puts: u32,             // 语义缓存写入
    #[serde(default)]
    pub smalltalk_hits: u32,         // 寒暄路由 (短 prompt 省输入)
    #[serde(default)]
    pub llm_calls: u32,              // 真实 LLM 调用次数 (排除缓存直返/关键词直答)
    // M2 分层限额 (老板 9/4 拍板): 计费口径计数, limits.rs 扣减依据
    #[serde(default)]
    pub llm_replies: u32,            // 真实 AI 回复条数 (非降级才计; 缓存/寒暄/留言/KB直出不计)
    // A30-6 完整版 (老板 9/3 拍板 A): 真 token 计量, 仅 stats.json 开发侧对账, 不进 UI
    #[serde(default)]
    pub llm_prompt_tokens: u64,      // 上游 usage.prompt_tokens 累计
    #[serde(default)]
    pub llm_completion_tokens: u64,  // 上游 usage.completion_tokens 累计
    // A41 (老板 9/5 拍板): KB 命中热力图数据源 — key=KB 问题文本, value=今日命中次数
    //   随 DayStats 按日清零; stats.json 落盘沿用现有链路
    #[serde(default)]
    pub kb_hit_map: std::collections::HashMap<String, u32>,
    // v5.6.1 P0-1 (老板目标模式 9/7): 发送前会话校验拦截次数 (防串聊护栏触发计数)
    #[serde(default)]
    pub session_guards: u32,
}

/// 全局统计快照
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct StatsSnapshot {
    pub today: DayStats,
    #[serde(default)]
    pub history: Vec<DayStats>, // 最近 30 天历史
}

impl DayStats {
    pub fn avg_latency_ms(&self) -> u64 {
        if self.reply_count_for_avg == 0 {
            return 0;
        }
        self.total_latency_ms / self.reply_count_for_avg as u64
    }
    pub fn hit_rate(&self) -> f64 {
        if self.fires == 0 { return 0.0; }
        (self.replies as f64 / self.fires as f64) * 100.0
    }
}

static SNAPSHOT: once_cell::sync::Lazy<Arc<RwLock<StatsSnapshot>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(StatsSnapshot {
        today: DayStats {
            date: today_str(),
            ..Default::default()
        },
        history: Vec::new(),
    })));

static LAST_FIRE_AT: once_cell::sync::Lazy<Arc<RwLock<Option<Instant>>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(None)));

fn today_str() -> String {
    use std::time::SystemTime;
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
    // 简化: 用 chrono-free 格式. 返回 YYYY-MM-DD (用 days since epoch mod)
    // 1970-01-01 是 epoch, 但实际需要真实日期. 用 SystemTime + 秒数换算
    // 简化做法: 写一个 unix_ts_to_date
    unix_ts_to_date(now)
}

/// M2: 供 limits.rs 做月度 key (YYYY-MM 前缀)
pub fn unix_ts_to_date_pub(ts: u64) -> String {
    unix_ts_to_date(ts)
}

fn unix_ts_to_date(ts: u64) -> String {
    // 简化: 不用 chrono, 手写 epoch → date. 1970-01-01 是周四
    let secs_per_day = 86400;
    let days = (ts / secs_per_day) as i64;
    let mut year = 1970i64;
    let mut remaining_days = days;
    loop {
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let year_days = if leap { 366 } else { 365 };
        if remaining_days < year_days { break; }
        remaining_days -= year_days;
        year += 1;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let month_days = if leap {
        [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    } else {
        [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    };
    let mut month = 0;
    for (i, &md) in month_days.iter().enumerate() {
        if remaining_days < md {
            month = i + 1;
            break;
        }
        remaining_days -= md;
    }
    format!("{:04}-{:02}-{:02}", year, month, remaining_days + 1)
}

fn ensure_today_fresh() {
    let mut snap = SNAPSHOT.write();
    let today = today_str();
    if snap.today.date != today {
        // 日期滚动: 把今天的塞进 history, 开新一天
        if snap.history.len() >= 30 {
            snap.history.remove(0); // 保持 30 天
        }
        let old_today = snap.today.clone();
        snap.today = DayStats { date: today, ..Default::default() };
        snap.history.push(old_today);
    }
}

/// fire 触发
pub fn record_fire() {
    ensure_today_fresh();
    let mut snap = SNAPSHOT.write();
    snap.today.fires += 1;
    *LAST_FIRE_AT.write() = Some(Instant::now());
}

/// 回复成功
pub fn record_reply(latency_ms: u64) {
    ensure_today_fresh();
    let mut snap = SNAPSHOT.write();
    snap.today.replies += 1;
    snap.today.total_latency_ms += latency_ms;
    snap.today.reply_count_for_avg += 1;
}

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn record_dedup_skip() { ensure_today_fresh(); let mut s = SNAPSHOT.write(); s.today.dedup_skips += 1; }
pub fn record_kb_hit() { ensure_today_fresh(); let mut s = SNAPSHOT.write(); s.today.kb_hits += 1; }

/// A41 (老板 9/5 拍板): KB 命中热力图 — 按条目问题文本递增今日计数 (top1 才记, 防长尾灌水)
pub fn record_kb_hit_detail(question: &str) {
    ensure_today_fresh();
    let mut s = SNAPSHOT.write();
    let key = question.trim().chars().take(60).collect::<String>();
    if key.is_empty() { return; }
    *s.today.kb_hit_map.entry(key).or_insert(0) += 1;
    // 防 map 无限膨胀: 超过 200 条时砍掉计数最小的 50 条 (热度低的没展示价值)
    if s.today.kb_hit_map.len() > 200 {
        let mut pairs: Vec<(String, u32)> = s.today.kb_hit_map.drain().collect();
        pairs.sort_by(|a, b| b.1.cmp(&a.1));
        pairs.truncate(150);
        s.today.kb_hit_map = pairs.into_iter().collect();
    }
}

/// A41: 取今日 KB 命中热力图 (前端资料页渲染, 按 count 降序)
pub fn today_kb_hit_map() -> Vec<(String, u32)> {
    ensure_today_fresh();
    let mut pairs: Vec<(String, u32)> = SNAPSHOT.read().today.kb_hit_map.iter()
        .map(|(k, v)| (k.clone(), *v)).collect();
    pairs.sort_by(|a, b| b.1.cmp(&a.1));
    pairs
}
pub fn record_dead_loop() { ensure_today_fresh(); let mut s = SNAPSHOT.write(); s.today.dead_loops += 1; }
pub fn record_blacklist_skip() { ensure_today_fresh(); let mut s = SNAPSHOT.write(); s.today.blacklist_skips += 1; }

/// v5.6.1 P0-1: 发送前会话校验拦截计数 (防串聊护栏触发)
pub fn record_session_guard() { ensure_today_fresh(); let mut s = SNAPSHOT.write(); s.today.session_guards += 1; }

/// M2: 计费口径回复计数 (limits.rs 月池扣减依据, 12-02 周额度取消); 今日已有条数供日防刷闸读
pub fn record_llm_reply() {
    ensure_today_fresh();
    let mut s = SNAPSHOT.write();
    s.today.llm_replies += 1;
}

/// 语音回复加权记账 (1语音=3文字, 老板 9/16 拍板): 主链路 record_llm_reply 记 1 后,
///   语音发送成功再由 limits::note_llm_reply_weighted 补差额。语音降级文字不补。
pub fn record_llm_reply_weighted(extra: u32) {
    if extra == 0 {
        return;
    }
    ensure_today_fresh();
    let mut s = SNAPSHOT.write();
    s.today.llm_replies += extra;
}

pub fn today_llm_replies() -> u32 {
    ensure_today_fresh();
    SNAPSHOT.read().today.llm_replies
}
pub fn record_group_skip() { ensure_today_fresh(); let mut s = SNAPSHOT.write(); s.today.group_skips += 1; }

// A30-6 计量面板 setters
pub fn record_cache_hit() { ensure_today_fresh(); let mut s = SNAPSHOT.write(); s.today.cache_hits += 1; }
pub fn record_cache_put() { ensure_today_fresh(); let mut s = SNAPSHOT.write(); s.today.cache_puts += 1; }
pub fn record_smalltalk() { ensure_today_fresh(); let mut s = SNAPSHOT.write(); s.today.smalltalk_hits += 1; }
pub fn record_llm_call() { ensure_today_fresh(); let mut s = SNAPSHOT.write(); s.today.llm_calls += 1; }
/// A30-6 完整版: 云端透传 usage 后记真 token (usage 缺失时不调用)
pub fn record_llm_usage(prompt_tokens: u64, completion_tokens: u64) {
    ensure_today_fresh();
    let mut s = SNAPSHOT.write();
    s.today.llm_prompt_tokens += prompt_tokens;
    s.today.llm_completion_tokens += completion_tokens;
}

/// 当前 fire 距今多久 (毫秒) - 用于算 latency
pub fn millis_since_last_fire() -> Option<u64> {
    LAST_FIRE_AT.read().map(|t| t.elapsed().as_millis() as u64)
}

/// 取当前快照 (前端轮询用)
pub fn get_snapshot() -> StatsSnapshot {
    ensure_today_fresh();
    SNAPSHOT.read().clone()
}

/// 持久化到 data/stats.json
pub fn save(path: &str) -> Result<(), String> {
    let s = serde_json::to_string_pretty(&*SNAPSHOT.read()).map_err(|e| format!("serialize: {}", e))?;
    std::fs::write(path, s).map_err(|e| format!("write {}: {}", path, e))?;
    Ok(())
}

/// 启动加载
pub fn load(path: &str) -> Result<(), String> {
    let data = std::fs::read_to_string(path).map_err(|e| format!("read: {}", e))?;
    let parsed: StatsSnapshot = serde_json::from_str(&data).map_err(|e| format!("parse: {}", e))?;
    let mut s = SNAPSHOT.write();
    *s = parsed;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unix_ts_to_date_basic() {
        // 1970-01-01
        assert_eq!(unix_ts_to_date(0), "1970-01-01");
        // 2026-01-01
        assert_eq!(unix_ts_to_date(1767225600), "2026-01-01");
    }
    #[test]
    fn day_stats_metrics() {
        let mut d = DayStats::default();
        d.fires = 10;
        d.replies = 7;
        d.total_latency_ms = 14000;
        d.reply_count_for_avg = 7;
        assert_eq!(d.hit_rate() as u32, 70);
        assert_eq!(d.avg_latency_ms(), 2000);
    }
}