// v5.9.42 定时主动发送 (老板 9/28 拍板四决策):
//   ① 到点没发成 (软件没开/微信没登录/连续失败) → 标记「已错过」**不补发** (防开机/恢复瞬间爆群发)
//   ② 文案 = 固定文本; 多条 = 按 fire_count 轮换
//   ③ 目标仅限「白名单 ∪ 定时发送名单」里的人 (保存时校验+归一, 火时复核)
//   ④ 试运行先发「文件传输助手」(sched_test_send)
// 调度形态: 常驻线程 30s due-scan 扫描式 (抗睡眠/休眠/时钟跳变), **不用** schtasks/分离子进程
//   (竞品实勘共识: UI 自动化的调度器必须是应用自身常驻线程)。
// 串行性: 外发走 watcher::proactive_send, 与被动回复轮共用 PROCESS_LOCK。
// 持久化: data/scheduled_tasks.json + data/scheduled_names.json (atomic_write, 读失败不清盘)。
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const TASKS_FILE: &str = "scheduled_tasks.json";
pub const NAMES_FILE: &str = "scheduled_names.json";
/// 启动宽限: 到点后 120s 内启动的, 照常补发 (不算错过); 超过才算「已错过」
pub const BOOT_GRACE_SECS: i64 = 120;
/// 运行中瞬时失败 (微信忙/上轮未结束) 的重试次数: 每次调度 tick (30s) 重试一次
pub const RETRY_TICKS: u32 = 2;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SchedTask {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub targets: Vec<String>,
    /// 固定文本; 多条 = 轮换 (fire_count 取模)
    #[serde(default)]
    pub texts: Vec<String>,
    /// "once" | "daily" | "weekly"
    #[serde(default)]
    pub kind: String,
    /// kind=once: "YYYY-MM-DD HH:MM"
    #[serde(default)]
    pub at: String,
    /// kind=daily/weekly: "HH:MM"
    #[serde(default)]
    pub hhmm: String,
    /// kind=weekly: 1..=7 (1=周一)
    #[serde(default)]
    pub weekdays: Vec<u8>,
    #[serde(default)]
    pub enabled: bool,
    /// epoch 秒; 0 = 未排程 (已停用/单次已完成)
    #[serde(default)]
    pub next_fire_at: i64,
    #[serde(default)]
    pub last_fired_at: i64,
    #[serde(default)]
    pub last_ok: bool,
    /// 人话 (进 UI, 禁内部代号): 已发送 / 失败原因 / 已错过说明
    #[serde(default)]
    pub last_reason: String,
    /// 到点没发成且不补发 → UI 红色提示
    #[serde(default)]
    pub missed: bool,
    #[serde(default)]
    pub fire_count: i64,
    #[serde(default)]
    pub created_at: i64,
}

static TASKS: once_cell::sync::Lazy<RwLock<Vec<SchedTask>>> =
    once_cell::sync::Lazy::new(|| RwLock::new(Vec::new()));
static NAMES: once_cell::sync::Lazy<RwLock<Vec<String>>> =
    once_cell::sync::Lazy::new(|| RwLock::new(Vec::new()));
/// 任务文件代际号 (保存/装载自增; 预留给跨线程失效判断)
static SCHED_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 正在发送中的任务 id (防同一任务在长发送期间被下一 tick 重复投递)
static IN_FLIGHT: once_cell::sync::Lazy<parking_lot::Mutex<HashSet<String>>> =
    once_cell::sync::Lazy::new(|| parking_lot::Mutex::new(HashSet::new()));
/// 瞬时失败重试计数 (task_id → 已重试 tick 数)
static ATTEMPTS: once_cell::sync::Lazy<parking_lot::Mutex<HashMap<String, u32>>> =
    once_cell::sync::Lazy::new(|| parking_lot::Mutex::new(HashMap::new()));

static SCHED_TICK_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn bump_gen() {
    SCHED_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

// ==================== 纯函数 (单测覆盖) ====================

/// "HH:MM" / "H:MM" / "HHMM"?? 只收 "H:MM"/"HH:MM", 越界判无效
pub fn parse_hhmm(s: &str) -> Option<(u32, u32)> {
    let s = s.trim();
    let (h, m) = s.split_once(':')?;
    let h: u32 = h.trim().parse().ok()?;
    let m: u32 = m.trim().parse().ok()?;
    if h > 23 || m > 59 {
        return None;
    }
    Some((h, m))
}

/// 目标文本轮换: fire_count 取模 (发送成功才 +1 → 同一条失败重试不跳号)
pub fn rotation_text(texts: &[String], fire_count: i64) -> String {
    if texts.is_empty() {
        return String::new();
    }
    let idx = (fire_count.rem_euclid(texts.len() as i64)) as usize;
    texts[idx].trim().to_string()
}

/// 算下一次触发时刻 (epoch 秒)。once 已过 → None; daily/weekly 永远有下一个 (除非字段非法)。
pub fn next_fire_epoch(
    kind: &str,
    at: &str,
    hhmm: &str,
    weekdays: &[u8],
    from_epoch: i64,
) -> Option<i64> {
    use chrono::{Datelike, Duration, Local, TimeZone};
    let from = Local.timestamp_opt(from_epoch, 0).single()?;
    match kind {
        "once" => {
            let naive = chrono::NaiveDateTime::parse_from_str(at.trim(), "%Y-%m-%d %H:%M").ok()?;
            let dt = Local.from_local_datetime(&naive).single()?;
            let e = dt.timestamp();
            (e > from_epoch).then_some(e)
        }
        "daily" => {
            let (h, m) = parse_hhmm(hhmm)?;
            // DST/歧义时刻容错: from_local_datetime 不唯一时顺延一天再试 (最多 3 次)
            for add in 0..3i64 {
                let naive = (from.date_naive() + Duration::days(add)).and_hms_opt(h, m, 0)?;
                if let Some(dt) = Local.from_local_datetime(&naive).single() {
                    let e = dt.timestamp();
                    if e > from_epoch {
                        return Some(e);
                    }
                }
            }
            None
        }
        "weekly" => {
            let (h, m) = parse_hhmm(hhmm)?;
            for add in 0..=7i64 {
                let day = from.date_naive() + Duration::days(add);
                let wd = day.weekday().number_from_monday() as u8; // 1=周一..7=周日
                if !weekdays.contains(&wd) {
                    continue;
                }
                let naive = day.and_hms_opt(h, m, 0)?;
                if let Some(dt) = Local.from_local_datetime(&naive).single() {
                    let e = dt.timestamp();
                    if e > from_epoch {
                        return Some(e);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// 校验 + 目标归一。返回归一后的 targets (抖动名解析到名单正名)。
/// union = 白名单 ∪ 定时发送名单 —— 老板拍板: 目标只能从这里出。
pub fn validate_task(
    task: &mut SchedTask,
    whitelist: &[String],
    sched_names: &[String],
    now: i64,
) -> Result<Vec<String>, String> {
    task.name = task.name.trim().to_string();
    if task.name.is_empty() {
        return Err("请填写任务名称".to_string());
    }
    task.targets = task
        .targets
        .iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    if task.targets.is_empty() {
        return Err("请至少选择一个发送对象".to_string());
    }
    if task.targets.len() > 100 {
        return Err("发送对象最多 100 个".to_string());
    }
    task.texts = task
        .texts
        .iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    if task.texts.is_empty() {
        return Err("请至少填写一条发送内容".to_string());
    }
    if task.texts.len() > 20 {
        return Err("轮换内容最多 20 条".to_string());
    }
    for t in &task.texts {
        if t.chars().count() > 1000 {
            return Err("单条内容不能超过 1000 字".to_string());
        }
    }
    match task.kind.as_str() {
        "once" | "daily" | "weekly" => {}
        _ => return Err("重复类型无效 (只支持 单次/每天/每周)".to_string()),
    }
    if task.kind == "once" {
        if next_fire_epoch("once", &task.at, "", &[], now).is_none() {
            return Err("单次任务的发送时间无效或已过去, 请选一个未来的时间".to_string());
        }
    }
    if task.kind == "daily" && parse_hhmm(&task.hhmm).is_none() {
        return Err("每天任务的时间格式应为 HH:MM".to_string());
    }
    if task.kind == "weekly" {
        let mut wds: Vec<u8> = task
            .weekdays
            .iter()
            .copied()
            .filter(|w| (1..=7).contains(w))
            .collect();
        wds.sort_unstable();
        wds.dedup();
        if wds.is_empty() {
            return Err("每周任务请至少勾选一个星期".to_string());
        }
        task.weekdays = wds;
        if parse_hhmm(&task.hhmm).is_none() {
            return Err("每周任务的时间格式应为 HH:MM".to_string());
        }
    }
    // 目标归属校验 + 归一 (OCR 形近字抖动名 → 名单正名; 歧义不猜)
    let mut union: Vec<String> = whitelist.to_vec();
    for n in sched_names {
        if !union.iter().any(|u| u == n) {
            union.push(n.clone());
        }
    }
    let refs: Vec<&str> = union.iter().map(|s| s.as_str()).collect();
    let mut resolved: Vec<String> = Vec::new();
    for t in &task.targets {
        let hit = union
            .iter()
            .find(|u| u.trim().eq_ignore_ascii_case(t.as_str()));
        let canonical = match hit {
            Some(u) => u.clone(),
            None => match crate::whitelist::jitter_unique_candidate(t, &refs) {
                Some(real) => {
                    crate::runtime_log::warn(&format!(
                        "[sched] 目标「{}」按形近字归一到名单正名「{}」",
                        t, real
                    ));
                    real
                }
                None => {
                    return Err(format!(
                        "发送对象「{}」不在白名单或定时发送名单里, 请先在名单中添加",
                        t
                    ))
                }
            },
        };
        if !resolved.contains(&canonical) {
            resolved.push(canonical);
        }
    }
    Ok(resolved)
}

/// 发送成功后的状态推进 (纯函数): 单次 → 完成停用; 周期 → 推进到下一次
pub fn task_after_success(task: &SchedTask, now: i64) -> SchedTask {
    let mut t = task.clone();
    t.fire_count += 1;
    t.last_fired_at = now;
    t.last_ok = true;
    t.missed = false;
    if task.kind == "once" {
        t.enabled = false;
        t.next_fire_at = 0;
        t.last_reason = "已完成".to_string();
    } else {
        t.next_fire_at =
            next_fire_epoch(&t.kind, &t.at, &t.hhmm, &t.weekdays, now).unwrap_or(0);
        t.last_reason = "已发送".to_string();
    }
    t
}

/// 判定错过后的状态推进 (纯函数, 老板拍板: 不补发)
pub fn task_after_missed(task: &SchedTask, now: i64, reason: &str) -> SchedTask {
    let mut t = task.clone();
    t.last_ok = false;
    t.missed = true;
    t.last_reason = reason.to_string();
    if task.kind == "once" {
        t.enabled = false;
        t.next_fire_at = 0;
    } else {
        t.next_fire_at =
            next_fire_epoch(&t.kind, &t.at, &t.hhmm, &t.weekdays, now).unwrap_or(0);
    }
    t
}

/// 60s 内同目标同内容去重 (wx4py 实测参数): 与该会话最近发出的气泡逐一归一比对
pub fn is_dup_bubble(recent: &[String], text: &str) -> bool {
    let want = text.trim().to_lowercase();
    if want.is_empty() {
        return false;
    }
    recent
        .iter()
        .any(|b| b.trim().to_lowercase() == want)
}

// ==================== 持久化 ====================

fn tasks_file_path() -> std::path::PathBuf {
    crate::screenshot::data_path(TASKS_FILE)
}

fn names_file_path() -> std::path::PathBuf {
    crate::screenshot::data_path(NAMES_FILE)
}

/// 读失败**不**清盘 (9/8 审计教训: 文件被占用瞬间读空 → 把存量配置清成骨架)。
/// 返回 (任务, 是否来自磁盘)。
fn tasks_load_from_disk() -> (Vec<SchedTask>, bool) {
    match std::fs::read_to_string(tasks_file_path()) {
        Ok(s) => match serde_json::from_str::<Vec<SchedTask>>(&s) {
            Ok(v) => (v, true),
            Err(e) => {
                crate::runtime_log::err(&format!(
                    "[sched] 任务文件解析失败 (保留内存空态, 不清盘): {}",
                    e
                ));
                (Vec::new(), false)
            }
        },
        Err(_) => (Vec::new(), false),
    }
}

fn tasks_persist(tasks: &[SchedTask]) -> Result<(), String> {
    let s = serde_json::to_string_pretty(tasks).map_err(|e| format!("serialize: {}", e))?;
    crate::atomic_write::write_atomic(&tasks_file_path(), s.as_bytes())
        .map_err(|e| format!("写入任务文件失败: {}", e))
}

fn names_load_from_disk() -> Vec<String> {
    match std::fs::read_to_string(names_file_path()) {
        Ok(s) => serde_json::from_str::<Vec<String>>(&s).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

fn names_persist(names: &[String]) -> Result<(), String> {
    let s = serde_json::to_string_pretty(names).map_err(|e| format!("serialize: {}", e))?;
    crate::atomic_write::write_atomic(&names_file_path(), s.as_bytes())
        .map_err(|e| format!("写入定时名单失败: {}", e))
}

// ==================== 读写入口 (lib.rs 命令用) ====================

pub fn list() -> Vec<SchedTask> {
    TASKS.read().clone()
}

pub fn names_list() -> Vec<String> {
    NAMES.read().clone()
}

pub fn names_save(names: Vec<String>) -> Result<(), String> {
    let mut clean: Vec<String> = names
        .iter()
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .collect();
    clean.sort();
    clean.dedup();
    names_persist(&clean)?;
    *NAMES.write() = clean;
    bump_gen();
    Ok(())
}

/// 新建/保存。id 为空 = 新建。校验失败返回人话错误 (前端直接展示)。
pub fn save(mut task: SchedTask) -> Result<SchedTask, String> {
    let now = now_secs();
    // P1-7 (12-04 双线拆档): 收件人校验池 = 两线白名单合并 (定时任务可发给任一线联系人)
    let mut whitelist = crate::whitelist::get_whitelist_for(crate::target::Target::Weixin);
    for n in crate::whitelist::get_whitelist_for(crate::target::Target::WeCom) {
        if !whitelist.iter().any(|w| *w == n) {
            whitelist.push(n);
        }
    }
    let names = NAMES.read().clone();
    let resolved = validate_task(&mut task, &whitelist, &names, now)?;
    task.targets = resolved;
    task.next_fire_at = if task.enabled {
        next_fire_epoch(&task.kind, &task.at, &task.hhmm, &task.weekdays, now).unwrap_or(0)
    } else {
        0
    };
    let mut tasks = TASKS.read().clone();
    if task.id.trim().is_empty() {
        task.id = format!("t{:x}", std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0));
        task.created_at = now;
        task.fire_count = 0;
        task.last_fired_at = 0;
        task.last_ok = false;
        task.last_reason = String::new();
        task.missed = false;
        tasks.push(task.clone());
    } else {
        task.created_at = tasks
            .iter()
            .find(|t| t.id == task.id)
            .map(|t| t.created_at)
            .unwrap_or(now);
        match tasks.iter().position(|t| t.id == task.id) {
            Some(i) => tasks[i] = task.clone(),
            None => tasks.push(task.clone()),
        }
    }
    tasks_persist(&tasks)?;
    *TASKS.write() = tasks;
    bump_gen();
    crate::runtime_log::warn(&format!(
        "[sched] 任务已保存: id={} name='{}' 目标数={} kind={} enabled={}",
        task.id,
        task.name,
        task.targets.len(),
        task.kind,
        task.enabled
    ));
    Ok(task)
}

pub fn delete(id: &str) -> Result<(), String> {
    let mut tasks = TASKS.read().clone();
    let before = tasks.len();
    tasks.retain(|t| t.id != id);
    if tasks.len() == before {
        return Err("任务不存在或已删除".to_string());
    }
    tasks_persist(&tasks)?;
    *TASKS.write() = tasks;
    bump_gen();
    Ok(())
}

pub fn toggle(id: &str, enabled: bool) -> Result<SchedTask, String> {
    let now = now_secs();
    let mut tasks = TASKS.read().clone();
    let pos = tasks
        .iter()
        .position(|t| t.id == id)
        .ok_or_else(|| "任务不存在或已删除".to_string())?;
    tasks[pos].enabled = enabled;
    tasks[pos].missed = false;
    tasks[pos].next_fire_at = if enabled {
        next_fire_epoch(
            &tasks[pos].kind,
            &tasks[pos].at,
            &tasks[pos].hhmm,
            &tasks[pos].weekdays,
            now,
        )
        .unwrap_or(0)
    } else {
        0
    };
    let out = tasks[pos].clone();
    tasks_persist(&tasks)?;
    *TASKS.write() = tasks;
    bump_gen();
    Ok(out)
}

/// 候选目标 = 白名单 ∪ 定时发送名单 ∪ 联系人画像 (去重排序, 画像名过 OCR 归一)
pub fn contacts_candidates() -> Vec<String> {
    // P1-7: 候选列表 = 两线白名单合并 (企微线名单也要出现在定时任务收件人里)
    let mut out: Vec<String> = crate::whitelist::get_whitelist_for(crate::target::Target::Weixin);
    for n in crate::whitelist::get_whitelist_for(crate::target::Target::WeCom) {
        if !out.iter().any(|u| *u == n) {
            out.push(n);
        }
    }
    for n in NAMES.read().iter() {
        if !out.iter().any(|u| u == n) {
            out.push(n.clone());
        }
    }
    for p in crate::profile::profiles_list() {
        // P1-5 (12-04): chat_id 新格式 `wechat:{line}:{name}`, 旧格式 `wechat:{name}` —
        //   chat_name_of 两种都反解, 候选列表只取联系人显示名
        let name = crate::target::chat_name_of(&p.chat_id)
            .trim()
            .to_string();
        if name.is_empty() {
            continue;
        }
        // P1-7: 归一基准 = 该画像归属线的名单 (锁外显式取线, 不靠 round_target)
        let line = crate::target::chat_line_of(&p.chat_id);
        let name = crate::whitelist::canonical_chat_title_for(line, &name);
        if !name.is_empty() && !out.iter().any(|u| *u == name) {
            out.push(name);
        }
    }
    out.sort();
    out.dedup();
    out
}

/// 试发: 固定目标「文件传输助手」(老板拍板 ④)。多条文本合并为一次发送 (换行分隔)。
pub fn test_send(texts: Vec<String>) -> Result<String, String> {
    let mut clean: Vec<String> = texts
        .iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    if clean.is_empty() {
        return Err("请先填写发送内容再试发".to_string());
    }
    if clean.len() > 20 {
        clean.truncate(20);
    }
    let body = clean.join("\n");
    let t0 = std::time::Instant::now();
    match crate::watcher::proactive_send("文件传输助手", &body) {
        Ok(()) => {
            let _ = crate::history_store::HISTORY.trace_add_for_target(
                "weixin",
                "文件传输助手",
                &body,
                "scheduled_ok",
                "试发成功 (不发给客户)",
                t0.elapsed().as_millis() as u64,
            );
            Ok("试发成功: 已发到「文件传输助手」, 打开微信核对格式".to_string())
        }
        Err(e) => {
            let _ = crate::history_store::HISTORY.trace_add_for_target(
                "weixin",
                "文件传输助手",
                &body,
                "scheduled_failed",
                &format!("试发失败: {}", e),
                t0.elapsed().as_millis() as u64,
            );
            Err(e)
        }
    }
}

/// 定时发送的执行流水 (前端「运行记录」): msg_trace 里 outcome 以 scheduled_ 开头的行
pub fn recent_runs(limit: usize) -> Vec<crate::history_store::MsgTrace> {
    let all = crate::history_store::HISTORY.trace_recent(400).unwrap_or_default();
    all.into_iter()
        .filter(|t| t.outcome.starts_with("scheduled"))
        .take(limit)
        .collect()
}

// ==================== 启动 + 调度线程 ====================

/// 启动装载 + 错过判定 + 拉起常驻扫描线程 (lib.rs setup 里调用)
pub fn boot() {
    let (tasks, _from_disk) = tasks_load_from_disk();
    *TASKS.write() = tasks;
    *NAMES.write() = names_load_from_disk();

    // 错过判定 (老板拍板 ①: 不补发): 软件没开期间到点的任务 → 标记已错过, 推进到下一次。
    //   宽限 BOOT_GRACE_SECS 内的到点照常发 (软件只是晚开了一会儿, 不算错过)。
    let now = now_secs();
    let mut tasks = TASKS.read().clone();
    let mut changed = false;
    for t in tasks.iter_mut() {
        if t.enabled && t.next_fire_at > 0 && now.saturating_sub(t.next_fire_at) > BOOT_GRACE_SECS {
            let reason = "到点时软件未在运行, 已错过 (不补发)".to_string();
            crate::runtime_log::warn(&format!(
                "[sched] 任务 '{}' 错过触发时刻 (晚了 {}s) → 标记已错过",
                t.name,
                now - t.next_fire_at
            ));
            *t = task_after_missed(t, now, &reason);
            changed = true;
        }
    }
    if changed {
        if let Err(e) = tasks_persist(&tasks) {
            crate::runtime_log::err(&format!("[sched] 错过标记落盘失败: {}", e));
        }
        *TASKS.write() = tasks;
    }

    if SCHED_TICK_STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return; // 防重复启动 (limits::start_quota_tick 同款护栏)
    }
    let started = std::thread::Builder::new()
        .name("sched-tick".into())
        .spawn(|| {
            crate::runtime_log::warn("[sched] 调度线程启动 (30s 扫描)");
            std::thread::sleep(std::time::Duration::from_secs(5));
            loop {
                tick_once();
                std::thread::sleep(std::time::Duration::from_secs(30));
            }
        });
    if let Err(e) = started {
        SCHED_TICK_STARTED.store(false, std::sync::atomic::Ordering::SeqCst);
        crate::runtime_log::err(&format!("[sched] 调度线程启动失败: {}", e));
    }
}

struct InFlightGuard(String);
impl InFlightGuard {
    fn enter(id: &str) -> Self {
        IN_FLIGHT.lock().insert(id.to_string());
        InFlightGuard(id.to_string())
    }
}
impl Drop for InFlightGuard {
    fn drop(&mut self) {
        IN_FLIGHT.lock().remove(&self.0);
    }
}

/// 一次调度扫描: 找到到期任务 → 逐个 (串行) 外发 → 状态推进落盘
pub fn tick_once() {
    let now = now_secs();
    let due: Vec<SchedTask> = {
        let tasks = TASKS.read();
        let in_flight = IN_FLIGHT.lock();
        tasks
            .iter()
            .filter(|t| {
                t.enabled && t.next_fire_at > 0 && now >= t.next_fire_at && !in_flight.contains(&t.id)
            })
            .cloned()
            .collect()
    };
    for task in due {
        let _guard = InFlightGuard::enter(&task.id);
        fire_task(&task, now_secs());
    }
}

/// 执行一个到期任务: 多目标串行发送 (间隔 2~3s 随机抖动, wx4py 实测参数)
fn fire_task(task: &SchedTask, now: i64) {
    let text = rotation_text(&task.texts, task.fire_count);
    if text.is_empty() {
        let t = task_after_missed(task, now, "内容为空, 已跳过 (不补发)");
        finish_task_state(task, t);
        return;
    }
    // 60s 同目标同内容去重 (防重复发 = 定时任务最易出的事故)
    let first_bubble = crate::reply_pace::split_bubbles(&text)
        .first()
        .cloned()
        .unwrap_or_else(|| text.clone());

    let total = task.targets.len();
    let mut ok_cnt = 0usize;
    let mut first_err = String::new();
    for (i, target) in task.targets.iter().enumerate() {
        if i > 0 {
            let gap = 2000 + (fastrand_gap_jitter_ms());
            std::thread::sleep(std::time::Duration::from_millis(gap));
        }
        // 去重闸: 60s 内已发过一模一样的内容 → 跳过该目标 (记轨迹, 不算失败)
        let recent = crate::history_store::HISTORY
            .load_recent_sent_bubbles_since(target, 60)
            .unwrap_or_default();
        if is_dup_bubble(&recent, &first_bubble) {
            crate::runtime_log::warn(&format!(
                "[sched] 目标 '{}' 60s 内已发过相同内容 → 跳过 (防重复)",
                target
            ));
            let _ = crate::history_store::HISTORY.trace_add_for_target(
                "weixin",
                target,
                &text,
                "scheduled_ok",
                "60秒内已发过相同内容, 跳过重发 (防重复)",
                0,
            );
            // 内容已经到过这个目标 = 已达, 不算失败 (否则会被误标「已错过」)
            ok_cnt += 1;
            continue;
        }
        let t0 = std::time::Instant::now();
        match crate::watcher::proactive_send(target, &text) {
            Ok(()) => {
                ok_cnt += 1;
                let _ = crate::history_store::HISTORY.trace_add_for_target(
                    "weixin",
                    target,
                    &text,
                    "scheduled_ok",
                    "定时消息已发送",
                    t0.elapsed().as_millis() as u64,
                );
            }
            Err(e) => {
                if first_err.is_empty() {
                    first_err = e.clone();
                }
                let _ = crate::history_store::HISTORY.trace_add_for_target(
                    "weixin",
                    target,
                    &text,
                    "scheduled_failed",
                    &e,
                    t0.elapsed().as_millis() as u64,
                );
            }
        }
    }

    // 状态推进
    if ok_cnt == total {
        let t = task_after_success(task, now);
        ATTEMPTS.lock().remove(&task.id);
        finish_task_state(task, t);
        return;
    }
    // 有失败: 区分瞬时失败 (微信忙/没开 → 下一 tick 重试) 与终局失败 (目标找不到/额度尽 → 错过)
    let retriable = !first_err.contains("没找到联系人")
        && !first_err.contains("额度")
        && !first_err.contains("不在白名单")
        && !first_err.contains("为空");
    let attempts = {
        let mut m = ATTEMPTS.lock();
        let c = m.entry(task.id.clone()).or_insert(0);
        *c += 1;
        *c
    };
    if retriable && attempts <= RETRY_TICKS {
        crate::runtime_log::warn(&format!(
            "[sched] 任务 '{}' 暂时发不出去 ({}), 第 {}/{} 次重试将在下个扫描周期",
            task.name, first_err, attempts, RETRY_TICKS
        ));
        // next_fire_at 不动 → 下一 tick (30s) 自然重试; 状态暂不落盘
        return;
    }
    let reason = if first_err.is_empty() {
        "发送失败, 已错过 (不补发)".to_string()
    } else {
        format!("{} (已错过, 不补发)", first_err)
    };
    let t = task_after_missed(task, now, &reason);
    ATTEMPTS.lock().remove(&task.id);
    finish_task_state(task, t);
}

/// 把算好的新状态落内存 + 落盘 (按 id 合并: 发送期间任务可能被用户改/删, 尊重用户操作)
fn finish_task_state(_old: &SchedTask, new: SchedTask) {
    let mut tasks = TASKS.read().clone();
    match tasks.iter().position(|t| t.id == new.id) {
        Some(i) => tasks[i] = new,
        None => return, // 发送期间被删除 → 不复活
    }
    if let Err(e) = tasks_persist(&tasks) {
        crate::runtime_log::err(&format!("[sched] 任务状态落盘失败: {}", e));
    }
    *TASKS.write() = tasks;
    bump_gen();
}

/// 目标间随机抖动 0~1000ms (叠在 2000ms 基础间隔上, 共 2~3s)
fn fastrand_gap_jitter_ms() -> u64 {
    // 轻量 LCG (reply_pace 同款思路), 不引新依赖
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEED: AtomicU64 = AtomicU64::new(0);
    let s = SEED.load(Ordering::Relaxed);
    let next = if s == 0 {
        now_secs() as u64 ^ 0x9E3779B97F4A7C15
    } else {
        s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407)
    };
    SEED.store(next, Ordering::Relaxed);
    (next >> 33) % 1001
}

// ==================== 单测 ====================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hhmm_accepts_and_rejects() {
        assert_eq!(parse_hhmm("09:05"), Some((9, 5)));
        assert_eq!(parse_hhmm("9:5"), Some((9, 5)), "个位时分也合法");
        assert_eq!(parse_hhmm("23:59"), Some((23, 59)));
        assert_eq!(parse_hhmm("24:00"), None);
        assert_eq!(parse_hhmm("12:60"), None);
        assert_eq!(parse_hhmm("abc"), None);
        assert_eq!(parse_hhmm(""), None);
    }

    #[test]
    fn rotation_cycles_by_fire_count() {
        let texts = vec!["甲".to_string(), "乙".to_string(), "丙".to_string()];
        assert_eq!(rotation_text(&texts, 0), "甲");
        assert_eq!(rotation_text(&texts, 1), "乙");
        assert_eq!(rotation_text(&texts, 2), "丙");
        assert_eq!(rotation_text(&texts, 3), "甲", "循环回头");
        assert_eq!(rotation_text(&texts, 11), "丙");
        assert_eq!(rotation_text(&[], 0), "");
    }

    #[test]
    fn next_fire_daily_today_or_tomorrow() {
        let now = now_secs();
        let next = next_fire_epoch("daily", "", "23:59", &[], now).expect("daily 必有下一次");
        assert!(next > now, "必须在未来");
        assert!(next - now <= 86_400 + 3600, "最多明天同一时刻 (容差1h DST)");
        // 一天里已经很晚的时刻 → 明天
        let next2 = next_fire_epoch("daily", "", "00:00", &[], next - 1).expect("");
        assert!(next2 > next - 1);
    }

    #[test]
    fn next_fire_weekly_picks_nearest_selected_day() {
        use chrono::{Datelike, Local, TimeZone};
        let now = now_secs();
        // 选「今天或明天里, 真实的星期几」让断言与时区/当天时刻无关:
        let from = Local.timestamp_opt(now, 0).single().unwrap();
        let wd_today = from.weekday().number_from_monday() as u8;
        let wd_tomorrow = ((wd_today) % 7) + 1;
        let next = next_fire_epoch("weekly", "", "08:00", &[wd_today, wd_tomorrow], now)
            .expect("本周必有一天");
        assert!(next > now);
        assert!(next - now <= 2 * 86_400 + 3600, "选中的是天/明天之一, 最多后天 08:00");
        let dt = Local.timestamp_opt(next, 0).single().unwrap();
        let picked = dt.weekday().number_from_monday() as u8;
        assert!(picked == wd_today || picked == wd_tomorrow);
        if picked == wd_today {
            assert!(dt.time() > from.time(), "同一天必须选未来时刻");
        }
    }

    #[test]
    fn next_fire_once_past_is_none_future_is_some() {
        let now = now_secs();
        use chrono::{Local, TimeZone};
        let future = Local
            .timestamp_opt(now + 3600, 0)
            .single()
            .unwrap()
            .format("%Y-%m-%d %H:%M")
            .to_string();
        let past = Local
            .timestamp_opt(now - 3600, 0)
            .single()
            .unwrap()
            .format("%Y-%m-%d %H:%M")
            .to_string();
        assert!(next_fire_epoch("once", &future, "", &[], now).is_some());
        assert!(next_fire_epoch("once", &past, "", &[], now).is_none(), "过去时刻无效");
        assert!(next_fire_epoch("once", "垃圾输入", "", &[], now).is_none());
    }

    fn base_task() -> SchedTask {
        SchedTask {
            id: String::new(),
            name: "早报".to_string(),
            targets: vec!["张女士".to_string()],
            texts: vec!["早安".to_string()],
            kind: "daily".to_string(),
            at: String::new(),
            hhmm: "09:00".to_string(),
            weekdays: vec![],
            enabled: true,
            next_fire_at: 0,
            last_fired_at: 0,
            last_ok: false,
            last_reason: String::new(),
            missed: false,
            fire_count: 0,
            created_at: 0,
        }
    }

    #[test]
    fn validate_rejects_target_outside_union() {
        let mut t = base_task();
        t.targets = vec!["王先生".to_string()]; // 不在任何名单里
        let wl = vec!["张女士".to_string()];
        let names: Vec<String> = vec![];
        let err = validate_task(&mut t, &wl, &names, now_secs()).unwrap_err();
        assert!(err.contains("不在白名单"), "老板拍板③: 目标必须来自名单, 实际: {}", err);
        // 名单命中 → 通过
        let mut t2 = base_task();
        let ok = validate_task(&mut t2, &wl, &names, now_secs()).expect("白名单内目标必须通过");
        assert_eq!(ok, vec!["张女士".to_string()]);
        // 定时发送名单也算合法来源 (老板拍板③: 白名单 ∪ 定时发送名单)
        let mut t3 = base_task();
        t3.targets = vec!["赵老板".to_string()];
        let ok3 = validate_task(&mut t3, &wl, &vec!["赵老板".to_string()], now_secs())
            .expect("定时名单内目标必须通过");
        assert_eq!(ok3, vec!["赵老板".to_string()]);
    }

    #[test]
    fn validate_resolves_confusable_target_to_canonical() {
        // OCR 抖动名 (宇/字 真机对) 在保存口就归一到正名
        let mut t = base_task();
        t.targets = vec!["张文字".to_string()];
        let wl = vec!["张文宇".to_string()];
        let resolved = validate_task(&mut t, &wl, &[], now_secs()).expect("形近字唯一候选应归一");
        assert_eq!(resolved, vec!["张文宇".to_string()]);
    }

    #[test]
    fn validate_never_resolves_ambiguous_or_unconfusable_pairs() {
        let mut t = base_task();
        // 张女士/张先生 真实两客户 (士/生 不形近) → 绝不放行
        t.targets = vec!["张先生".to_string()];
        let wl = vec!["张女士".to_string()];
        assert!(validate_task(&mut t, &wl, &[], now_secs()).is_err());
    }

    #[test]
    fn validate_rejects_empty_texts_and_bad_schedule() {
        let mut t = base_task();
        t.texts = vec!["  ".to_string()];
        let wl = vec!["张女士".to_string()];
        assert!(validate_task(&mut t, &wl, &[], now_secs()).is_err());
        let mut t2 = base_task();
        t2.kind = "weekly".to_string();
        t2.weekdays = vec![];
        assert!(validate_task(&mut t2, &wl, &[], now_secs()).is_err());
        let mut t3 = base_task();
        t3.kind = "cron".to_string();
        assert!(validate_task(&mut t3, &wl, &[], now_secs()).is_err());
    }

    #[test]
    fn success_then_completion_for_once_task() {
        let mut t = base_task();
        t.kind = "once".to_string();
        t.at = "2999-01-01 09:00".to_string();
        t.next_fire_at = now_secs() + 1000;
        let done = task_after_success(&t, now_secs());
        assert_eq!(done.fire_count, 1);
        assert!(done.last_ok);
        assert!(!done.enabled, "单次任务发完即完成停用");
        assert_eq!(done.next_fire_at, 0);
        assert_eq!(done.last_reason, "已完成");
    }

    #[test]
    fn success_advances_recurring_task() {
        let t = base_task();
        let now = now_secs();
        let next = task_after_success(&t, now);
        assert_eq!(next.fire_count, 1);
        assert!(next.next_fire_at > now, "每天任务推进到明天");
        assert!(!next.missed);
        assert_eq!(next.last_reason, "已发送");
    }

    #[test]
    fn missed_marks_and_disables_once_advances_recurring() {
        let now = now_secs();
        let mut t = base_task();
        t.kind = "once".to_string();
        t.at = "2999-01-01 09:00".to_string();
        t.next_fire_at = now - 5000; // 已过点 (软件没开)
        let m = task_after_missed(&t, now, "到点时软件未在运行, 已错过 (不补发)");
        assert!(m.missed);
        assert!(!m.last_ok);
        assert!(!m.enabled);
        assert_eq!(m.next_fire_at, 0);

        let t2 = base_task();
        let m2 = task_after_missed(&t2, now, "x");
        assert!(m2.missed);
        assert!(m2.next_fire_at > now, "周期任务错过后排到下一次, 但不补发这次");
    }

    #[test]
    fn dedup_window_blocks_same_content_only() {
        let recent = vec!["  早安 ".to_string(), "在吗".to_string()];
        assert!(is_dup_bubble(&recent, "早安"), "trim+小写归一后相同 = 重复");
        assert!(!is_dup_bubble(&recent, "晚上好"));
        assert!(!is_dup_bubble(&[], "早安"));
        assert!(!is_dup_bubble(&recent, "  "));
    }

    #[test]
    fn task_json_roundtrip_tolerates_missing_fields() {
        let t = base_task();
        let s = serde_json::to_string(&t).unwrap();
        let back: SchedTask = serde_json::from_str(&s).unwrap();
        assert_eq!(back.name, t.name);
        // 前端/旧版本少传字段的容错 (serde default 全字段兜底)
        let sparse: SchedTask =
            serde_json::from_str(r#"{"name":"x","targets":["a"],"texts":["b"],"kind":"daily"}"#)
                .expect("缺省字段必须能反序列化");
        assert_eq!(sparse.kind, "daily");
        assert!(!sparse.enabled);
    }
}
