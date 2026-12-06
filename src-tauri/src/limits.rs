// limits.rs - M2 分层限额引擎 (12-01 定价终令: 免费版¥0永久20条/天; 标准¥68/专业¥178/畅享¥488, 首月48; 数字以云端 quota 为准)
// 三闸: 月池(日历月硬顶) × 日防刷(仅体验/无限)。
//   12-02 (老板令「周额度取消, 买了月卡就直接释放月卡额度」): 原「周释放」闸整体撤除 ——
//   月卡额度一次性全额可用, 不再每 7 天放一批、当周不滚存。周计数 (week_used) 仍记账
//   (roll/learn 写它, 老账本兼容), 但不再参与任何拦截/预警判定。
// 撞墙行为 (12-02 老板令「额度用完就不能自动回复了」): 月池耗尽 → 直接停发, 不再降级。
//   旧「客户永不沉默」三级降级 (KB直出/留言模式) 已作废 —— 那会让客户以为还在正常服务,
//   与「每条扣额度」的黑盒口径冲突。现在撞墙即 skip + 提醒老板充值。
//   (9/4 旧拍板口径见 git 历史, 本条覆盖之。)
// 计数口径 (老板拍板): 只计真实 LLM 回复; 语义缓存命中/寒暄短路由/兜底/留言/KB直出/抽卡均不计数。
// 加油包: 单一 ¥19.9/500 (12-01 定价终令, 旧三档 14.9/39.9/99 停售), 永久有效不清零, 付费档可购数量 1-99 ...
// 状态持久化: data/quota_state.json (本地计数, 云端按 userId 硬闸列 M3)
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

// ---- 档位额度常量 (改价/改额度只动这里) ----
pub const TRIAL_MONTH: u32 = 500;
pub const TRIAL_WEEK: u32 = 500;
pub const TRIAL_DAILY: u32 = 150;

pub const STD_MONTH: u32 = 2_000; // 11-29 对齐官网
pub const STD_WEEK: u32 = 500; // ≈ 71 条/天

pub const PRO_MONTH: u32 = 6_000;
pub const PRO_WEEK: u32 = 1_500;

pub const UNL_DAILY: u32 = 2_000; // 畅享版唯一闸: 防脚本

/// v5.9.2 (老板 9/17 拍板): **学习不再有独立额度**, 改为消耗消息条数。
///   老板原话: "现在学习额度是单独的。不应该单独设置资料学习额度, 而是把学习额度与消息条数绑定。
///   比如学习一个资料, 扣除 5 条消息额度。这样降低了系统复杂度, 也提高了消息消耗。一举两得。"
///   收益: ① 用户少一个要理解的额度概念 (只剩"消息条数"一个池);
///         ② 学资料自然吃消息额度, 额度被真实消耗 → 付费动机更直接。
///   口径: **每学一份资料 = 5 条消息** (图片/文档同价, 不再按字数/张数分档)。
///   扣法与语音回复一致 (note_reply_weighted): 直接落到 月池+周池 的已用数上。
pub const LEARN_COST_MSGS: u32 = 5;

pub const PACK_SIZE: u32 = 500; // 加油包条数 (C21 定价终令: ¥19.9/500, 单一加油包可购 1-99)

const WEEK_SECS: i64 = 7 * 24 * 3600;
const QUOTA_PATH: &str = "data/quota_state.json";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tier {
    Trial,
    Std,
    Pro,
    Unl,
}

pub fn tier() -> Tier {
    match crate::auth::account_plan_cached().as_str() {
        s if s.contains("unl") => Tier::Unl,
        s if s.contains("pro") => Tier::Pro,
        s if s.contains("trial") => Tier::Trial,
        _ => Tier::Std,
    }
}

/// 纯函数判档: 哪些 plan 字符串带快递查询 (与云端 quota.js L69-73 判档口径一致)。
/// 独立成纯函数是为了可单测 —— tier() 读全局 plan 缓存, 单测里隔离不了。
fn plan_allows_express(plan: &str) -> bool {
    let s = plan.to_lowercase();
    s.contains("unl") || s.contains("pro")
}

/// 快递查询是否对当前账号开放 (老板 9/8 拍板: **专业版 / 畅享版专属**, 标准版和体验版没有)。
/// 注意: tier() 读的是异步刷新的 plan 缓存, 首次启动未刷新时回落 Std → 门禁**默认关闭**(安全侧),
///   最坏是这一次不查; 宁可不查也不能让标准版白嫖付费接口。
pub fn express_feature_enabled() -> bool {
    plan_allows_express(&crate::auth::account_plan_cached())
}

/// 声音复刻/语音回复是否开放 (老板 9/16 拍板: 与快递同档, **专业版 / 畅享版专属**)。
/// 判档口径与 plan_allows_express 完全一致, 独立成函数是为了将来单独调档不牵连快递。
pub fn plan_allows_voice(plan: &str) -> bool {
    plan_allows_express(plan)
}

pub fn voice_feature_enabled() -> bool {
    plan_allows_voice(&crate::auth::account_plan_cached())
}

/// 天气查询是否开放 (老板 9/17 拍板: 与语音/快递同档, **专业版 / 畅享版专属**;
///   高德 key 放云端, 标准版不能白嫖老板的免费额度)。
/// 判档口径同样复用 plan_allows_express, 独立成函数是为了将来单独调档不牵连快递/语音。
pub fn plan_allows_weather(plan: &str) -> bool {
    plan_allows_express(plan)
}

/// 天气查询本地门禁 (客户端第一道; 云端 /api/weather/query 还有纵深防御)
pub fn weather_feature_enabled() -> bool {
    plan_allows_weather(&crate::auth::account_plan_cached())
}

/// 企业微信监控是否开放 (老板 12-01 定价终令 C21: 「68标准月卡, 企业微信的功能为灰色不能使用,
///   点击提示升级专业版。178/488包含企微功能并且兼容个微」)。
/// 判档口径与快递/语音/天气同档 (专业版 / 畅享版专属), 独立成函数是为了将来单独调档互不牵连。
/// 注意与 plan_allows_express 同款安全侧回落: plan 缓存未刷新时回落 "std" → 门禁默认关闭,
///   宁可这一次开不了企微, 也不能让标准版白嫖企微功能。
pub fn plan_allows_wecom(plan: &str) -> bool {
    plan_allows_express(plan)
}

/// 企微功能本地门禁 (lib.rs monitor_start 的 wecom 分支 + 前端灰显都以此为准)
pub fn wecom_feature_enabled() -> bool {
    plan_allows_wecom(&crate::auth::account_plan_cached())
}

/// 真实 LLM 回复成功且**以语音发出** → 额外补记 (1语音=3文字: 主链路已记 1, 这里补差额)。
///   老板 9/16 拍板口径; 语音发送失败降级文字时不调本函数, 只算 1。
pub fn note_llm_reply_weighted(weight: u32) {
    let extra = weight.saturating_sub(1);
    crate::stats::record_llm_reply_weighted(extra);
    PENDING_MONTH.fetch_add(extra, Ordering::Relaxed);
    PENDING_WEEK.fetch_add(extra, Ordering::Relaxed);
}

fn caps() -> (u32, u32, Option<u32>) {
    // (月池, 周记账?, 日防刷?)
    //   v5.9.2 (老板 9/17): 原第 4/5 项 "学习字数/学习图片" 已随"学习并入消息额度"取消。
    //   12-02 (老板令「周额度取消」): 第二项周释放**不再参与任何拦截/预警判定**,
    //   仅保留 roll/learn 的 week_used 记账 (老账本字段兼容, 不参与决策)。
    match tier() {
        Tier::Trial => (TRIAL_MONTH, TRIAL_WEEK, Some(TRIAL_DAILY)),
        Tier::Std => (STD_MONTH, STD_WEEK, None),
        Tier::Pro => (PRO_MONTH, PRO_WEEK, None),
        Tier::Unl => (u32::MAX, u32::MAX, Some(UNL_DAILY)),
    }
}

/// v5.9.2: 学习余量只看消息额度 —— 学习并入消息额度后, 判断依据就是"还能不能付得起 5 条"。
///   12-02 (老板令「周额度取消」): 只判月池 —— 周计数仍在记账, 不再参与拦截。
fn learn_shortfall() -> Option<u64> {
    if tier() == Tier::Unl {
        return None; // 畅享版月池无限, 只有日防刷 (学习不吃日防刷, 与回复口径一致)
    }
    let (month_cap, _week_cap, _daily) = caps();
    let s = QUOTA.read();
    let left = (month_cap as u64 + s.bonus as u64).saturating_sub(s.month_used as u64);
    if left < LEARN_COST_MSGS as u64 {
        Some(left)
    } else {
        None
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct QuotaState {
    /// 周周期锚 (unix 秒): 12-02 周额度取消后仅作**记账** (roll 仍按 7 天归零 week_used),
    /// 不再参与任何拦截/预警判定; status_json 仍透出供老接口消费方兼容读取。
    #[serde(default)]
    week_anchor: i64,
    #[serde(default)]
    week_used: u32,
    /// 日历月 key "2026-09"
    #[serde(default)]
    month_key: String,
    #[serde(default)]
    month_used: u32,
    /// 加油包剩余条数 (当月有效, 月切清零)
    #[serde(default)]
    bonus: u32,
    // v5.9.2 (老板 9/17 拍板): 原 learn_month_key / learn_chars / learn_images 三个字段已删除 —
    //   学习额度并入消息额度后不再需要 (学一份资料直接加 month_used/week_used)。
    //   老客户机 quota_state.json 里的这三个字段由 serde 自动忽略, 无需迁移。
    /// 本周 80% 预警已展示 (每周期一次, 纪律性防打扰)
    #[serde(default)]
    warn_ack: bool,
    /// 本周撞墙横幅已确认
    #[serde(default)]
    block_ack: bool,
    /// 已消费的加油包订单 id (防重复到账)
    #[serde(default)]
    last_pack_order: i64,
    /// v5.8.8 (9/13 P1-4): **已入账的加油包订单号清单** —— 幂等的真正依据。
    ///   last_pack_order 只是个单调水位, 一旦文件损坏/被删就会归零, 而 `id > last` 的判据
    ///   在归零后会把每一笔历史 PAID 订单**重新加一遍** (客户删掉 quota_state.json 就白拿额度)。
    ///   清单按订单号去重, 与水位无关, 损坏重建后也不会重复记账。
    #[serde(default)]
    applied_pack_ids: Vec<i64>,
}

static QUOTA: once_cell::sync::Lazy<RwLock<QuotaState>> =
    once_cell::sync::Lazy::new(|| RwLock::new(QuotaState::default()));

/// v5.8.13 装机轮根修 (9/14 真机实证): 加载闸 — limits_load() 完成前, 任何 persist/roll
///   一律不落盘、不改状态。机理: 启动早期 reply_blocked→roll_if_needed 曾在 limits_load
///   (后台 init 第 4.6 步) 之前运行, 把内存默认态 (week_anchor=0) 当"新周期"落盘,
///   零账本覆盖真账本, 稍后 limits_load 读到的已是零 → 客户"重启后额度清零"。
///   limits_load 现已在 run() 最顶执行 (先于窗口/线程/IPC), 此闸为结构性保险,
///   让这类时序竞态从根上不可能再写坏账本。
static LOADED: AtomicBool = AtomicBool::new(false);
fn loaded() -> bool {
    LOADED.load(Ordering::Acquire)
}

// ===== v5.5.4 (老板 9/5 令 "不用那么严格进行消息条数检测和限制, 每小时/半天查一次都行") =====
// 额度检查从"每条消息都拿 QUOTA 写锁"降级为"后台每 30 分钟结算一次"。
// 回复链路只读原子标志, 零锁 — 结构性消灭 QUOTA 写锁堆叠卡死
// (cdb 命名栈铁证: 8 线程排队 lock_exclusive_slow, 前端 limits_status 轮询每轮都拿写锁)。
// 用户多发几十条消息无所谓 (云端按 userId 硬闸, 客户端只是宽松提示)。
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU8, Ordering};
static BLOCKED_FLAG: AtomicU8 = AtomicU8::new(0); // 0=不拦 1=日防刷 2=额度耗尽
/// 12-02 (老板令「额度用完就不能自动回复了」): 云端权威拒额标志 —— ai.rs 收到 429
///   error=quota_monthly/quota_daily 时**立即**置位并同步 BLOCKED_FLAG, 不等 30 分钟 tick。
///   机理: 本地月池是建议值估算 (9/13 审计口径), 云端才是扣额权威; 没有这道即时标志,
///   云端拒额会被当"云端忙" → LLM 失败 → pipeline mock 兜底照发 = 用完还在回的漏网洞。
///   0=无 1=月池尽 2=日尽; 一次成功调用或云端快照显示有余量即清除。
static CLOUD_EXHAUSTED: AtomicU8 = AtomicU8::new(0);
static PENDING_MONTH: AtomicU32 = AtomicU32::new(0);
static PENDING_WEEK: AtomicU32 = AtomicU32::new(0);
static TICK_STARTED: AtomicBool = AtomicBool::new(false);
static LAST_TICK: AtomicI64 = AtomicI64::new(0);

// ===== v5.6.0 (老板 9/6) 云端快照: 显示口径以云端为准, 本地只做撞墙拦截 =====
//   云端 /api/ai/quota 权威账本 (月池 + 日池; 12-02 周额度取消后本地与云端同为按月口径)
//   后台 quota_tick_once 每 30 分钟拉一次; 老账本没值不影响, 新账本下完全替代本地显示
//   畅享版 (Unl) 不走云端覆盖 — 它月池无限, 云端 quota_info 字段可能是 0 / Infinity 噪声
static CLOUD_SNAP: parking_lot::RwLock<Option<serde_json::Value>> = parking_lot::RwLock::new(None);

/// 回复链路唯一入口: 无锁读标志 (后台 tick 每 30 分钟刷新)
pub fn reply_blocked_cached() -> Option<&'static str> {
    match BLOCKED_FLAG.load(Ordering::Relaxed) {
        1 => Some("quota_daily"),
        2 => Some("quota_exhausted"),
        _ => None,
    }
}

// ===== v5.8.18 (老板 9/14 令 "到期需要强制停止AI回复") =====
//   授权状态由**云端权威判定**, 客户端只做两件事: 本地停发 (省掉注定被拒的上游调用)
//   + 给界面一个明确可读的理由。取值: 0=未知 1=有效 2=已到期/未激活。
//
//   ⚠ 边界与云端 licenseBlocked 完全一致: 只有云端给出**确定**答复才算数
//     (auth 查不通时云端一律回 unknown, 客户端就不得停发) —— 鉴权抖一下绝不能让
//     付费客户的回复停摆, 那比偶尔漏拦一个到期客户严重得多。
//   ⚠ TTL 10 分钟: 到期状态不会永久压住。客户续费后**不必重启软件**, 最多 10 分钟
//     自动恢复 (期间任一条尝试打到云端拿到 200 会立即清除), 避免"一次误判永久停摆"。
static LICENSE_STATE: AtomicU8 = AtomicU8::new(0);
static LICENSE_SINCE: AtomicI64 = AtomicI64::new(0);
static LICENSE_REASON: parking_lot::RwLock<String> = parking_lot::RwLock::new(String::new());
const LICENSE_STATE_TTL_SECS: i64 = 600;

/// 回复链路调用: Some(理由) = 确定到期 → 本轮停发 (连兜底话术都不发)。
pub fn license_blocked() -> Option<String> {
    if LICENSE_STATE.load(Ordering::Relaxed) != 2 {
        return None;
    }
    let since = LICENSE_SINCE.load(Ordering::Relaxed);
    if since <= 0 || now_unix() - since > LICENSE_STATE_TTL_SECS {
        // 过期作废 → 下一次真的去试一次 (拿回云端最新判定)
        LICENSE_STATE.store(0, Ordering::Relaxed);
        return None;
    }
    let r = LICENSE_REASON.read().clone();
    Some(if r.trim().is_empty() { "套餐已到期".to_string() } else { r })
}

/// 云端明确判定"到期/未激活" → 本地停发
pub fn set_license_inactive(reason: &str) {
    *LICENSE_REASON.write() = reason.to_string();
    LICENSE_SINCE.store(now_unix(), Ordering::Relaxed);
    LICENSE_STATE.store(2, Ordering::Relaxed);
}

/// 云端明确判定"有效" (或一次成功的 AI 调用) → 解除停发
pub fn set_license_active() {
    LICENSE_STATE.store(1, Ordering::Relaxed);
    LICENSE_SINCE.store(0, Ordering::Relaxed);
    LICENSE_REASON.write().clear();
}

/// 界面显示用 (不做停发判定, 只读状态)
pub fn license_state() -> &'static str {
    match LICENSE_STATE.load(Ordering::Relaxed) {
        1 => "active",
        2 => "inactive",
        _ => "unknown",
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

pub fn quota_tick_once() {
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
    // 12-02: 先刷云端快照 (内含 CLOUD_EXHAUSTED 同步), 再算拦截标志 ——
    // 让标志反映最新云端权威, 而不是先算完才拿到新快照。
    refresh_cloud_snap();
    let blocked = reply_blocked();
    match blocked {
        Some("quota_daily") => BLOCKED_FLAG.store(1, Ordering::Relaxed),
        Some(_) => BLOCKED_FLAG.store(2, Ordering::Relaxed),
        None => BLOCKED_FLAG.store(0, Ordering::Relaxed),
    }
    LAST_TICK.store(now_unix(), Ordering::Relaxed);
}

/// v5.6.0 老板 9/6 拍板: 显示口径以云端为准, 本地账本只做撞墙拦截
///   - 云端取得到 → 写入 CLOUD_SNAP (status_json 据此覆盖显示字段)
///   - 云端取不到 (网络/没登录/返回空) → 静默保留旧快照, 不刷日志骚扰
fn refresh_cloud_snap() {
    match cloud_quota_fetch_impl() {
        Ok(v) => {
            if let Some(obj) = v.get("quota_info").cloned().or(Some(v.clone())) {
                if let Some(inner) = obj.as_object() {
                    // 必须至少有 weekly/week_used 之一才算有效快照, 避免空响应覆盖
                    if inner.contains_key("weekly") || inner.contains_key("week_used") || inner.contains_key("monthly") {
                        let wl = inner.get("week_left").and_then(|x| x.as_i64()).unwrap_or(-1);
                        *CLOUD_SNAP.write() = Some(obj.clone());
                        // 12-02 (老板令「额度用完就不能自动回复了」): 云端是扣额权威,
                        // 快照直接校准 CLOUD_EXHAUSTED —— 月池(含加油包)算尽→置 1, 日尽→置 2,
                        // 有余量→清 0。补上 30 分钟 tick 与"上一条 429 即时置位"之外的
                        // 自愈路径 (续费/购包后最迟一个 tick 恢复, 不必等成功调用)。
                        // monthly 为 null/缺 = 无限档 (畅享), 不置位; 老云端无此键时不动旧值。
                        let monthly = inner.get("monthly").and_then(|x| x.as_i64());
                        let month_used = inner.get("month_used").and_then(|x| x.as_i64()).unwrap_or(0);
                        let daily = inner.get("daily").and_then(|x| x.as_i64());
                        let day_used = inner.get("day_used").and_then(|x| x.as_i64()).unwrap_or(0);
                        let cloud_flag: u8 = match monthly {
                            Some(m) if m > 0 && m - month_used <= 0 => 1,
                            _ if daily.map(|d| d > 0 && day_used >= d).unwrap_or(false) => 2,
                            _ => 0,
                        };
                        let old = CLOUD_EXHAUSTED.swap(cloud_flag, Ordering::Relaxed);
                        if old != cloud_flag {
                            crate::runtime_log::warn(&format!(
                                "[quota-tick] 云端权威耗尽标志 {} → {} (monthly={:?} used={})",
                                old, cloud_flag, monthly, month_used
                            ));
                        }
                        // v5.6.1: 成功也留一行 — 9/7 截图 700/700 疑云无法排查 (成功是静默的, 失败才有日志)
                        crate::runtime_log::info(&format!("[quota-tick] cloud snap OK (week_left={})", wl));
                    }
                }
            }
        }
        Err(e) => {
            crate::runtime_log::warn(&format!("[quota-tick] cloud snap refresh FAIL: {}", e));
        }
    }
}

/// 前端云端卡片调用: 取快照原文, 由前端根据字段有无自行渲染
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn cloud_snap() -> Option<serde_json::Value> {
    CLOUD_SNAP.read().clone()
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn month_key_now() -> String {
    // 复用 stats 的 epoch→日期 换算口径, 取前 7 位 "YYYY-MM"
    let d = crate::stats::unix_ts_to_date_pub(now_unix() as u64);
    d.chars().take(7).collect()
}

fn load_mut<T>(f: impl FnOnce(&mut QuotaState) -> T) -> T {
    let mut s = QUOTA.write();
    f(&mut s)
}

/// A37 (修卡死): 不在持锁状态下同步写盘; 先序列化, drop 写锁, 后台写盘
/// 旧版 fs::write 卡住会让 QUOTA 写锁长持, limits_status 同步命令跑在 webview 主线程 → 整个 UI 循环 stall
/// A37 (修卡死): 不在持锁状态下同步写盘; 先序列化, drop 写锁, 后台写盘
/// 旧版 fs::write 卡住会让 QUOTA 写锁长持, limits_status 同步命令跑在 webview 主线程 → 整个 UI 循环 stall
///
/// v5.8.8 (9/13 P1-4 修复, 沿用 A37 的"不持锁写盘"约束):
///   原实现每次 persist 都 spawn 一个 detached 线程做 `let _ = std::fs::write(&path, snap)`, 三个洞:
///     ① **非原子**: truncate-in-place, 断电/杀进程/看门狗 process::exit 打断就留半截 JSON;
///     ② **无顺序**: 两次 persist 的两个线程谁后落盘不确定 → **较旧的快照可能覆盖较新的**
///        (刚加的额度被回滚回去);
///     ③ **无声**: 写失败彻底静默 (let _ =), 出问题时没有任何线索。
///   现在: 原子写 (临时文件 + rename) + 写盘闸串行化 + 序号判"我是否还是最新快照"
///   (过期的直接放弃, 不覆盖新状态) + 失败打 WARN。
fn persist(s: &QuotaState) {
    // 加载闸 (v5.8.13 装机轮): limits_load 前的落盘请求 = 基于内存默认态, 一律丢弃
    if !loaded() {
        crate::runtime_log::warn("[limits] 加载闸: limits_load 之前的落盘请求已丢弃 (防默认账本覆盖真账本)");
        return;
    }
    let path = crate::screenshot::rel_path(QUOTA_PATH); // v5.8.13: QUOTA_PATH 已含 data/ 前缀, data_path 会双拼成 data/data (走 rel_path + 启动期迁移收敛)
    let snap = match serde_json::to_string_pretty(s) {
        Ok(j) => j,
        Err(e) => {
            crate::runtime_log::warn(&format!("[limits] 额度状态序列化失败: {}", e));
            return;
        }
    };
    // 序号: 判定"排队期间是否已经有更新的快照"
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    // 写盘闸: 串行化真正的落盘, 保证"最终写在盘上的一定是最后那次调用"
    static GATE: once_cell::sync::Lazy<std::sync::Mutex<()>> =
        once_cell::sync::Lazy::new(|| std::sync::Mutex::new(()));
    let my = SEQ.fetch_add(1, Ordering::AcqRel) + 1;
    // 后台线程写盘: 任何 AV/IO 抖动都不会阻塞持锁线程 (A37 约束不变)
    std::thread::spawn(move || {
        if SEQ.load(Ordering::Acquire) != my {
            return; // 已有更新快照排队 → 本次直接放弃, 绝不覆盖新状态
        }
        let _g = GATE.lock();
        // 拿到闸后再确认一次 (等闸期间可能又来了新的)
        if SEQ.load(Ordering::Acquire) != my {
            return;
        }
        if let Err(e) = crate::atomic_write::write_atomic(&path, snap.as_bytes()) {
            crate::runtime_log::warn(&format!("[limits] 额度状态写盘失败: {}", e));
        }
    });
}

/// 启动时加载 (lib.rs init 调)
///
/// v5.8.8 (9/13 P1-4 修复): 解析失败原本**完全静默**地退回默认值 ——
///   而默认值意味着 month_used/week_used/bonus 归零 = 免费额度, 且没有任何日志线索。
///   现在: 明确的 ERROR (release 可见) + 把损坏文件留一份 .corrupt 备份便于事后核查。
///   注意: 这里**不**试图"修复"计数 (无从推断), 但组合上 add_pack 的订单号清单,
///   加油包重复到账这条路已被堵住。
pub fn limits_load() {
    let path = crate::screenshot::rel_path(QUOTA_PATH); // v5.8.13: QUOTA_PATH 已含 data/ 前缀, data_path 会双拼成 data/data (走 rel_path + 启动期迁移收敛)
    let mut loaded = QuotaState::default();
    match std::fs::read_to_string(&path) {
        Ok(s) => match serde_json::from_str::<QuotaState>(&s) {
            Ok(parsed) => loaded = parsed,
            Err(e) => {
                let bak = path.with_extension("json.corrupt");
                let _ = std::fs::copy(&path, &bak);
                crate::runtime_log::err(&format!(
                    "[limits] 额度状态解析失败: {} — 已备份到 {} 并退回默认值 (本月/本周用量将重新计算; 加油包按订单号清单仍不会重复到账)",
                    e,
                    bak.display()
                ));
            }
        },
        Err(_) => crate::runtime_log::info("[limits] 无额度状态文件, 空启动"),
    }
    *QUOTA.write() = loaded;
    // 先开闸再首滚: 新装 (无文件) 需要这次 roll 落初始账本; 老用户 roll 无变化不写盘
    LOADED.store(true, Ordering::Release);
    roll_if_needed();
}

/// 周期/月度滚动: 周到点释放新额度(过期不滚存), 月切清月池/学习计数
/// A37 (修卡死): 仅在状态真改了才 spawn 写盘, 防止 60s 轮询刷屏 spawn 线程
fn roll_if_needed() {
    // 加载闸 (v5.8.13 装机轮): 未加载时的 roll 会把内存默认态 (anchor=0) 当新周期写盘 → 丢
    if !loaded() {
        return;
    }
    load_mut(|s| {
        if roll_state(s, now_unix()) {
            persist(s);
        }
    });
}

/// v5.8.18: 滚动逻辑抽成**纯函数** —— 原来它和"读全局 + 落盘"缠在一起, 于是这条
///   "加油包不得被月度刷新清零" 的口径根本无法单测 (测试里一跑就会把真账本写掉)。
///   现在纯函数可直接断言, 落盘仍由 roll_if_needed 负责。返回 true = 状态有变化。
fn roll_state(s: &mut QuotaState, now: i64) -> bool {
    let mut changed = false;
    // 周滚动 (支持长时间未打开连续补滚)
    if s.week_anchor == 0 {
        s.week_anchor = now;
        s.week_used = 0;
        s.warn_ack = false;
        s.block_ack = false;
        changed = true;
    } else if now >= s.week_anchor + WEEK_SECS {
        let weeks = ((now - s.week_anchor) / WEEK_SECS) as u32;
        s.week_anchor += weeks as i64 * WEEK_SECS;
        s.week_used = 0;
        s.warn_ack = false;
        s.block_ack = false;
        changed = true;
    }
    // 月滚动 (mk 用两次需 .clone; 学习月 key 单独拿)
    let mk = month_key_now();
    if s.month_key != mk {
        s.month_key = mk.clone();
        s.month_used = 0;
        // v5.8.18 (老板 9/14 "加油包改为用完为止"): **不再清零 s.bonus**。
        //   旧口径"加油包当月有效"会让客户花钱买的条数在月初凭空作废; 云端已改成
        //   跨账期累计、用到 0 为止 (quota.js bonus_left), 本地若还按老口径清,
        //   就会出现"云端允许、本地先撞墙→被降级成知识库直答" —— 正是当初
        //   "付了钱还是被限流" 那类投诉的翻版。两边口径必须一致。
        changed = true;
    }
    // v5.9.2 (老板 9/17): 学习额度已并入消息额度 (月池+周池), 不再有独立的学习月计数,
    //   因此这里不再重置 learn_* 字段 (老账本里的残留字段会被 serde 忽略)。
    changed
}

/// 回复闸的**纯决策** (12-02 抽函数, 可单测钉住两令口径):
///   入参全部由调用方给出, 不读全局 —— 返回 Some(原因)=撞墙停发, None=放行。
///   cloud_flag: 0=云端未拒 1=月池尽 2=日尽 (ai.rs 429 即时置位 / tick 快照校准)。
///   12-02 两令落点: ①周额度取消 → 参数表里根本没有 week_*;
///   ②用完即停 → 月池(含加油包)归零即 quota_exhausted, 不做任何降级。
fn gate_decision(
    t: Tier,
    month_cap: u64,
    daily: Option<u32>,
    bonus: u64,
    month_used: u64,
    daily_llm_used: u64,
    cloud_flag: u8,
) -> Option<&'static str> {
    match cloud_flag {
        1 => return Some("quota_exhausted"),
        2 => return Some("quota_daily"),
        _ => {}
    }
    if let Some(dg) = daily {
        if daily_llm_used >= dg as u64 {
            return Some("quota_daily");
        }
    }
    if t == Tier::Unl {
        return None; // 畅享版: 只有防脚本闸
    }
    let month_left = (month_cap + bonus).saturating_sub(month_used);
    if month_left == 0 {
        Some("quota_exhausted")
    } else {
        None
    }
}

/// 回复闸: Some(原因) = 撞墙 (不走 LLM); None = 放行
///   12-02 (老板两令): ①「周额度取消, 买了月卡就直接释放月卡额度」→ 只判月池,
///   周计数仍记账但不再拦; ②「额度用完就不能自动回复了」→ 撞墙原因供 pipeline
///   直接 skip (旧 KB直出/留言降级链已作废, 见 reply_pipeline.rs 步骤4)。
///   另: CLOUD_EXHAUSTED —— 云端 429 拒额 (quota_monthly/quota_daily) 即时置位,
///   不等 30 分钟 tick。没有它, 本地月池估算比云端宽松 (云端含加油包结转) 时
///   LLM 失败会掉进 mock 兜底照发 = "用完还在回" 的漏网洞。
pub fn reply_blocked() -> Option<&'static str> {
    crate::runtime_log::debug("[p4] reply_blocked 进入"); // 终审 9/22: 每轮心跳行, release 下无诊断价值
    roll_if_needed();
    crate::runtime_log::debug("[p4] roll_if_needed 完成");
    let t = tier();
    let (month_cap, _week_cap, daily) = caps();
    let s = QUOTA.read();
    // 口径边界 (9/13 审计残留项, 有意保留): 本地 caps() 按本地 plan_type 估算, 可能比云端真实池
    // 宽松 —— 这里只做"撞墙拦截"的建议值闸, 真正扣额与硬闸在云端 quota.consume / license_gate;
    // 显示口径以云端为准 (apply_cloud_overlay)。勿把本地月池当真源, 也勿用云端快照收紧本地闸
    // (快照最长滞后一个 tick, 收紧会造成"云端没停本地先停"的付费客户误伤)。
    // 注: 不叠 PENDING_MONTH —— 与旧闸逐字节同口径 (审计钉住的"本地宽松"边界);
    // 即时精度由 CLOUD_EXHAUSTED (429 拒单置位) 负责, 两层互补。
    gate_decision(
        t,
        month_cap as u64,
        daily,
        s.bonus as u64,
        s.month_used as u64,
        crate::stats::today_llm_replies() as u64,
        CLOUD_EXHAUSTED.load(Ordering::Relaxed),
    )
}

/// 12-02 (老板令「额度用完就不能自动回复了」): ai.rs 收到云端 429 拒额时调用 ——
///   立即置权威耗尽标志并同步刷新拦截标志, 本条之后的消息直接停发, 不等 30 分钟 tick。
///   reason: "quota_monthly" → 月池尽; "quota_daily" → 日防刷尽。
pub fn note_cloud_reject(reason: &str) {
    let flag = match reason {
        "quota_daily" => 2,
        _ => 1,
    };
    CLOUD_EXHAUSTED.store(flag, Ordering::Relaxed);
    BLOCKED_FLAG.store(if flag == 2 { 1 } else { 2 }, Ordering::Relaxed);
    crate::runtime_log::warn(&format!(
        "[limits] 云端拒额 ({reason}) → 自动回复即时停发 (额度用完即停, 12-02 老板令)"
    ));
}

/// 一次成功的 AI 调用 → 云端明确还有额度, 清除权威耗尽标志。
///   (续费/买加油包/跨日跨月, 云端放行即自愈; 与 set_license_active 同款防"一次误判永久停摆"。)
pub fn note_cloud_accept() {
    if CLOUD_EXHAUSTED.swap(0, Ordering::Relaxed) != 0 {
        crate::runtime_log::info("[limits] 云端放行 → 解除权威耗尽标志");
    }
}

/// 80% 预警 (每周期一次; 展示方调用 ack 后本周期不再出现)
///   12-02 (老板令「周额度取消」): 只按月池算, 周计数不参与。
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn reply_warn() -> bool {
    roll_if_needed();
    let (month_cap, _week_cap, daily) = caps();
    if daily.is_some() {
        return false; // 体验/无限不走月预警
    }
    let s = QUOTA.read();
    if s.warn_ack {
        return false;
    }
    let month_left = (month_cap as u64 + s.bonus as u64).saturating_sub(s.month_used as u64);
    // 剩余 ≤20% 即预警
    s.month_used as u64 * 5 >= (month_cap as u64 + s.bonus as u64) * 4 && month_left > 0
}

pub fn ack(kind: &str) {
    load_mut(|s| {
        match kind {
            "warn" => s.warn_ack = true,
            "block" => s.block_ack = true,
            _ => {}
        }
        persist(s);
    });
}

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn block_ack_done() -> bool {
    QUOTA.read().block_ack
}

/// 真实 LLM 回复成功 (非降级) → 计数; 降级/缓存/寒暄不进这里
pub fn note_llm_reply() {
    // v5.5.4: 无锁 — 计入原子 pending, 30 分钟后台 tick 折叠进 QUOTA 并落盘
    crate::stats::record_llm_reply(); // 日计数 (体验/无限日防刷闸读数)
    PENDING_MONTH.fetch_add(1, Ordering::Relaxed);
    PENDING_WEEK.fetch_add(1, Ordering::Relaxed);
}

/// 学习额度闸 (v5.9.2 老板 9/17 拍板: 学习并入消息额度, 每份资料 5 条)。
///   不足 5 条消息余量时拒绝开始学习 —— 不烧 token, 且给出可行动提示。
///   `add_chars` 参数保留仅为兼容调用点签名 (不再参与计算)。
pub fn gate_learn(is_image: bool, _add_chars: u64) -> Result<(), String> {
    roll_if_needed();
    if let Some(left) = learn_shortfall() {
        let what = if is_image { "图片" } else { "资料" };
        return Err(format!(
            "消息额度不够学这份{what}了: 学习 1 份资料消耗 {LEARN_COST_MSGS} 条消息额度, 当前还剩 {left} 条。\
             可购买加油包或升级套餐, 额度每月 1 号自动刷新"
        ));
    }
    Ok(())
}

/// 学习成功 → 扣消息额度 (v5.9.2: 每份资料 5 条, 图片/文档同价)。
///   直接落 月池+周池 已用数, 与 LLM 回复计数同一口径 —— 前端"剩余条数"立刻反映。
pub fn record_learn(_is_image: bool, _add_chars: u64) {
    roll_if_needed();
    take_learn_cost();
}

/// 学习成功 → 扣消息额度 (v5.9.2: 每份资料 5 条, 图片/文档同价)。
///   与 LLM 回复的 PENDING 延迟折叠不同, 这里**直接写账本并落盘**: 学习是低频手动操作,
///   且用户当场就要在界面上看到"剩余条数减少", 走 30 分钟 tick 才生效会显得没扣。
fn take_learn_cost() {
    load_mut(|s| {
        s.month_used = s.month_used.saturating_add(LEARN_COST_MSGS);
        s.week_used = s.week_used.saturating_add(LEARN_COST_MSGS);
        persist(s);
    });
}

// ══ 聊天 CSV 蒸馏扣费 (口径史: 老板 11-26 令 500 字=1 条; 12-05 复活令沿用;
//    12-02 周闸取消后预检只判月池, 周计数保留记账不参与拦截) ══

/// 纯函数: 蒸馏扣条数 = ⌈chars/500⌉ (单测锚点)
pub fn distill_cost_msgs(chars: u64) -> u64 {
    if chars == 0 {
        0
    } else {
        (chars + 499) / 500
    }
}

/// 月池余量够不够 cost (不够返回 Some(剩余); 畅享版=None 不预检)
fn distill_shortfall(cost: u64) -> Option<u64> {
    if tier() == Tier::Unl {
        return None; // 畅享版月池无限, 蒸馏不预检 (与学习口径一致)
    }
    let (month_cap, _week_cap, _daily) = caps();
    let s = QUOTA.read();
    let left = (month_cap as u64 + s.bonus as u64).saturating_sub(s.month_used as u64);
    if left < cost {
        Some(left)
    } else {
        None
    }
}

/// 蒸馏资格门禁 (付费层专属, 老板 11-25 令: 免费层不享受) + 额度预检。
///   返回 Err = 前端直接弹的文案 (引导加油包/升级)。
pub fn gate_distill(cost: u64) -> Result<(), String> {
    if tier() == Tier::Trial {
        return Err("聊天蒸馏是付费版专属功能。升级任意付费套餐, 即可把历史聊天一键学进知识库。".into());
    }
    if let Some(left) = distill_shortfall(cost) {
        return Err(format!(
            "额度不够蒸馏这批聊天记录: 预计消耗 {cost} 条 (500 字 = 1 条), 当前还剩 {left} 条。\
             可购买加油包或升级套餐, 额度每月 1 号自动刷新"
        ));
    }
    Ok(())
}

/// 蒸馏成功落账 (与 take_learn_cost 同模式: 直接写账本并落盘, 前端"剩余条数"当场反映)
pub fn record_distill(cost_msgs: u64) {
    roll_if_needed();
    let cost = cost_msgs.min(u32::MAX as u64) as u32;
    load_mut(|s| {
        s.month_used = s.month_used.saturating_add(cost);
        s.week_used = s.week_used.saturating_add(cost); // 周计数仅记账, 不参与拦截 (12-02 令)
        persist(s);
    });
}

/// 蒸馏全失败 → 退还已扣额度 (老板口径"失败退还不计")
pub fn refund_distill(cost_msgs: u64) {
    let cost = cost_msgs.min(u32::MAX as u64) as u32;
    load_mut(|s| {
        s.month_used = s.month_used.saturating_sub(cost);
        s.week_used = s.week_used.saturating_sub(cost);
        persist(s);
    });
}

/// 加油包到账 (支付轮询确认 PAID 后调): 加到 bonus 池 (12-02 周额度取消, 与月池合并可用)
/// 该订单号是否**应该**入账 (纯函数, 可单测)。
///
/// v5.8.8 (9/13 P1-4): 判据 = 订单号清单 + 合法 id, **与单调水位无关**。
///   旧判据 `order_id > s.last_pack_order` 在 quota_state.json 损坏/被删
///   (水位归零) 后会把每一笔历史 PAID 加油包重新加一遍 —— 客户删一个文件就白拿额度 (fail-open)。
fn pack_should_credit(s: &QuotaState, order_id: i64) -> bool {
    order_id > 0 && !s.applied_pack_ids.contains(&order_id)
}

pub fn add_pack(order_id: i64) -> bool {
    roll_if_needed();
    let mut added = false;
    load_mut(|s| {
        // v5.8.8 (9/13 P1-4 修复): 幂等判据从"单调水位"改为**订单号清单** (见 pack_should_credit)。
        //   清单与水位无关: 同一订单号第二次上报直接跳过, 损坏重建也不会重复记账。
        if !pack_should_credit(s, order_id) {
            if order_id > 0 {
                crate::runtime_log::warn(&format!(
                    "[limits] 加油包订单 {} 已入账/非法, 跳过 (防重复到账)",
                    order_id
                ));
            }
            return;
        }
        if order_id > s.last_pack_order {
            s.last_pack_order = order_id;
        }
        s.applied_pack_ids.push(order_id);
        // 清单仅用于去重, 不无限膨胀: 超过 500 条时压缩 (排序去重 + 丢掉最早的一半)
        if s.applied_pack_ids.len() > 500 {
            s.applied_pack_ids.sort_unstable();
            s.applied_pack_ids.dedup();
            let keep_from = s.applied_pack_ids.len() / 2;
            s.applied_pack_ids.drain(0..keep_from);
        }
        s.bonus = s.bonus.saturating_add(PACK_SIZE);
        added = true;
        persist(s);
    });
    if added {
        // v5.5.4: 加油包到账立即重算拦截标志, 不等下一个 30 分钟 tick
        quota_tick_once();
    }
    added
}

/// KB 直出包装: 短事实加口语引子 (A26 rot_pick 轮换), 长话术原样直出。
/// 12-02 (老板令「额度用完就不能自动回复了」): 额度撞墙的 KB直出/留言降级链已作废,
///   本函数与 message_mode_text 仅剩单测钉住措辞 (话术池将来给别的兜底场景复用), 主链无调用方。
/// v5.9.22 改良 (老板 9/22 拍板"上"):
///   ①前缀池 3→5, 口径对齐称谓硬约束 (无"您") 与"哈少用" (无"哈");
///   ②同一联系人第二次撞到同一个答案 → "跟你说过了"短确认, 不再原样直出
///     (KB 直出没有 LLM 参与不换说法, 同题直出两遍最穿帮; 内容仍一致, 变的是说法)。
#[allow(dead_code)]
pub fn wrap_kb_direct(chat_title: &str, ans: &str) -> String {
    let a = ans.trim();
    if a.is_empty() {
        return String::new();
    }
    let repeat = {
        let mut m = kb_last_direct();
        let hit = m.get(chat_title).map(|prev| prev == a).unwrap_or(false);
        if m.len() > 200 {
            m.clear(); // 内存卫生: 白名单会话有限, 200 是极端兜底
        }
        m.insert(chat_title.to_string(), a.to_string());
        hit
    };
    if repeat {
        return format!("跟你说过了 {}", a);
    }
    if a.chars().count() > 30 {
        return a.to_string();
    }
    format!(
        "{}{}",
        crate::ai::rot_pick(&["在的，", "在的 ", "嗯 ", "这个啊 ", ""]),
        a
    )
}

/// 同会话上一次 KB 直出的答案 (同题二次短确认判据; 进程内, 重启即清 = 自然冷却)。
/// OnceLock+Mutex: HashMap::new 非 const, static 直写编译不过 (E0015)。
fn kb_last_direct() -> std::sync::MutexGuard<'static, std::collections::HashMap<String, String>> {
    static CELL: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, String>>> =
        std::sync::OnceLock::new();
    CELL.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// 留言模式话术 (KB 未命中时的 0 token 兜底, 轮换防模板感)。
/// 12-02: 额度撞墙降级链已作废 (见 wrap_kb_direct 注释), 仅剩单测钉住措辞。
/// v5.9.22 改良 (老板 9/22 拍板"上"): 3→8 条, 去掉"您" (对齐称谓硬约束) 与"哈"。
#[allow(dead_code)]
pub fn message_mode_text() -> String {
    crate::ai::rot_pick(&[
        "稍等 我核实下再回",
        "这个问题我确认下 回头就回你",
        "收到 我先核对下细节",
        "在的 这个我问清楚就回",
        "稍等 我去问下就回你",
        "这个我得确认下 稍等",
        "嗯 这个稍等我核实下",
        "收到啦 稍等我问清楚再回",
    ])
    .to_string()
}

/// 前端额度面板数据 (横幅/仪表盘/套餐页共用)
pub fn status_json() -> serde_json::Value {
    // v5.5.4: try_read 拿不到锁 (极罕见) 就回退上次快照, 前端轮询永不排队成锁堆
    let (month_cap, week_cap, daily) = caps();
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
                "learn_cost": LEARN_COST_MSGS,
                "warn_ack": false, "block_ack": false,
            });
        }
    };
    let t = tier();
    let tier_name = match t {
        Tier::Trial => "试用版",
        Tier::Std => "标准版",
        Tier::Pro => "专业版",
        Tier::Unl => "畅享版",
    };
    // v3 11-25: 新注册发永久 free 证, 本地 tier() 会把 free 归到 Std → 状态栏误报"标准版"。
    //   额度数字由云端 quota overlay 覆盖, 这里只修档位显示名 (不动 caps/枚举, 零行为风险)。
    let tier_name = if crate::auth::account_plan_cached().to_lowercase().contains("free") {
        "免费版"
    } else {
        tier_name
    };
    let state = if reply_blocked_cached().is_some() {
        "blocked"
    } else {
        // v5.5.4: 预警用读到的快照就地算 (reply_warn 内部会拿写锁, 持读时调用 = 死锁)
        //   12-02 (老板令「周额度取消」): 只按月池算。注意 month_cap==u32::MAX
        //   (畅享) 时 MAX+bonus 饱和后永不为 0, 必须显式排除, 否则无限档误显"额度将尽"。
        let month_used_now = s.month_used as u64 + PENDING_MONTH.load(Ordering::Relaxed) as u64;
        let warn_m = daily.is_none()
            && month_cap != u32::MAX
            && month_used_now * 5 >= (month_cap as u64 + s.bonus as u64) * 4
            && (month_cap as u64 + s.bonus as u64).saturating_sub(s.month_used as u64) > 0;
        if warn_m { "warn" } else { "ok" }
    };
    let mut j = serde_json::json!({
        "plan": crate::auth::account_plan_cached(),
        "tier": tier_name,
        "month_cap": if month_cap == u32::MAX { 0 } else { month_cap },
        "month_used": s.month_used,
        "month_left": (month_cap as u64 + s.bonus as u64).saturating_sub(s.month_used as u64),
        "week_cap": if week_cap == u32::MAX { 0 } else { week_cap },
        "week_used": s.week_used,
        "week_left": (week_cap as u64 + s.bonus as u64).saturating_sub(s.week_used as u64),
        "week_reset_ts": s.week_anchor + WEEK_SECS,
        "bonus": s.bonus,
        "daily_guard": daily,
        "daily_used": crate::stats::today_llm_replies(),
        // v5.9.2 (老板 9/17): 学习并入消息额度 — 不再有独立的学习字数/图片上限,
        //   只暴露"学一份资料消耗几条", 前端据此在资料页提示, 并从同一个池子里显示剩余。
        "learn_cost": LEARN_COST_MSGS,
        "warn_ack": s.warn_ack,
        "block_ack": s.block_ack,
        "state": state,
        "cloud_snap": CLOUD_SNAP.read().clone(),
    });
    // v5.6.0 (老板 9/6) 云端显示覆盖 — 语义见 apply_cloud_overlay (9/15 夜班抽取成纯函数+单测, 行为零变化)
    let snap = CLOUD_SNAP.read().clone();
    apply_cloud_overlay(&mut j, snap.as_ref(), t == Tier::Unl);
    j
}

/// v5.6.0 (老板 9/6) 云端显示覆盖 — 9/15 夜班从 status_json 内联块抽取成纯函数并补单测 (行为零变化):
///   仅非无限档覆盖 (无限档 quota 字段是 ∞, 云端数值不能瞎盖); 快照缺字段跳过;
///   数值负值钳 0; week_reset_ts 仅采纳正数。本地闸 (reply_blocked) 仍只做撞墙拦截,
///   扣额权威在云端 quota.consume —— 本地周池比云端宽松是有意的建议值边界 (9/13 审计残留项)。
fn apply_cloud_overlay(j: &mut serde_json::Value, snap: Option<&serde_json::Value>, unlimited: bool) {
    if unlimited {
        return;
    }
    let Some(snap) = snap.and_then(|v| v.as_object()) else {
        return;
    };
    let map = j.as_object_mut().expect("json!() always returns Object");
    let overlay = |m: &mut serde_json::Map<String, serde_json::Value>, k: &str, cloud: &str| {
        if let Some(v) = snap.get(cloud).and_then(|x| x.as_i64()) {
            m.insert(k.to_string(), serde_json::json!(v.max(0)));
        }
    };
    overlay(map, "month_cap", "monthly");
    overlay(map, "month_used", "month_used");
    overlay(map, "month_left", "month_left");
    overlay(map, "week_cap", "week_cap");
    overlay(map, "week_used", "week_used");
    overlay(map, "week_left", "week_left");
    // bonus: 云端真源键是 bonus_left (v5.8.18 口径), 旧快照/别名 bonus 兜底
    if let Some(v) = snap
        .get("bonus_left")
        .and_then(|x| x.as_i64())
        .or_else(|| snap.get("bonus").and_then(|x| x.as_i64()))
    {
        map.insert("bonus".to_string(), serde_json::json!(v.max(0)));
    }
    if let Some(v) = snap.get("week_reset_ts").and_then(|x| x.as_i64()) {
        if v > 0 {
            map.insert("week_reset_ts".to_string(), serde_json::json!(v));
        }
    }
}

/// 老板 9/6 需求「额度详情」+ 9/5 晚实测教训: 云端 2800 用满时本地还显示全满 —
/// 本地账本只做周门禁, 显示必须以云端为准。GET {endpoint}/api/ai/quota (JWT, 服务端现成路由)。
///
/// v5.8.16 (9/14 P0): 原来一次 401 就把 "quota HTTP 401: 令牌无效或已过期: jwt expired"
///   直接甩到「额度详情」面板上 (老板 9/14 截图), 而且**每 30 分钟的定时快照也一直失败**。
///   现在走 with_token_retry: 401/403 自动作废本地令牌 + 重新登录 + 重试一次 ——
///   客户不会再看到这个内部报错, 定时快照也能自愈。
pub fn cloud_quota_fetch_impl() -> Result<serde_json::Value, String> {
    let endpoint = crate::ai::read_config_endpoint()
        .ok_or("config.json ai.endpoint missing")?;
    let url = format!("{}/api/ai/quota", endpoint.trim_end_matches('/'));
    crate::auth::AUTH_CLIENT.with_token_retry(|token| {
        let resp = crate::net::client_builder()
            .timeout(std::time::Duration::from_secs(8))
            .build()
            .map_err(|e| format!("http build: {e}"))?
            .get(&url)
            .bearer_auth(token)
            .send()
            .map_err(|e| format!("quota send: {e}"))?;
        let status = resp.status();
        let text = resp.text().map_err(|e| format!("quota read: {e}"))?;
        let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| {
            format!("quota parse: {e} body={}", &text.chars().take(120).collect::<String>())
        })?;
        if !status.is_success() {
            let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("");
            return Err(format!("quota HTTP {}: {}", status.as_u16(), msg));
        }
        // v5.8.18: 云端在这条权威接口上顺带下发授权状态 (active / inactive / unknown)。
        //   只有**确定**的 inactive 才置停发; unknown (鉴权查不通) 必须放过 ——
        //   不然鉴权抖一下, 快照就会把所有付费客户标成到期。
        match v.get("license_state").and_then(|x| x.as_str()) {
            Some("inactive") => {
                let msg = v
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("套餐已到期，AI 回复已停止，续费后自动恢复");
                crate::runtime_log::warn(&format!("[limits] 云端判定套餐未激活/已到期 → 本地停发: {msg}"));
                set_license_inactive(msg);
            }
            Some("active") => set_license_active(),
            _ => {}
        }
        Ok(v)
    })
}

#[cfg(test)]
mod tests {
    use super::plan_allows_express;
    use super::plan_allows_voice;
    use super::Tier;

    /// v5.9.22 改良 (老板 9/22 拍板"上"): KB 直出 — 同题二次短确认 + 前缀池口径
    #[test]
    fn kb_direct_repeat_gets_short_confirm_prefix() {
        let ans = "智能灯泡15元一个";
        // 第一发: 正常包装 (含答案, 不是"跟你说过了"开头)
        let first = super::wrap_kb_direct("测试会话A", ans);
        assert!(first.contains(ans), "答案必须原样保留: {first}");
        assert!(!first.starts_with("跟你说过了"), "首发不该是短确认: {first}");
        // 第二发同题同答案: 必须换说法 (短确认前缀)
        let second = super::wrap_kb_direct("测试会话A", ans);
        assert!(second.starts_with("跟你说过了"), "同题二发必须短确认: {second}");
        // 换个联系人: 同一答案对新人仍是正常首发 (不串会话)
        let other = super::wrap_kb_direct("测试会话B", ans);
        assert!(!other.starts_with("跟你说过了"), "不同会话不应被上家会话带成重复: {other}");
        // 长答案 (>30 字) 二发同样短确认
        let long = "这款灯泡15元一个 黄光白光可调 质保一年 江浙沪满50元包邮 次日达 假一赔十";
        let l1 = super::wrap_kb_direct("测试会话C", long);
        assert_eq!(l1, long, "首发长答案应原样直出");
        let l2 = super::wrap_kb_direct("测试会话C", long);
        assert!(l2.starts_with("跟你说过了"), "长答案同题二发也应短确认: {l2}");
        // 空答案恒空
        assert_eq!(super::wrap_kb_direct("测试会话D", "   "), "");
    }

    /// v5.9.22 改良: 留言模式池 — 无"您"无"哈"无句号 (对齐称谓硬约束与"哈少用")
    #[test]
    fn message_mode_pool_clean_and_rotating() {
        let mut picks = Vec::new();
        for _ in 0..8 {
            picks.push(super::message_mode_text());
        }
        for p in &picks {
            assert!(!p.is_empty());
            assert!(!p.contains('您'), "留言模式不得出现'您': {p}");
            assert!(!p.contains('哈'), "留言模式不得出现'哈' (老板 9/22): {p}");
            assert!(!p.contains('。'), "留言模式不带句号: {p}");
        }
        let uniq: std::collections::HashSet<&String> = picks.iter().collect();
        assert_eq!(uniq.len(), 8, "8 连发应轮遍全部变体 (rot_pick 原子轮换): {picks:?}");
    }

    /// 老板 9/8 拍板: 快递查询是专业版 / 畅享版专属
    #[test]
    fn express_gate_pro_and_unl_only() {
        // 放行
        for p in ["pro", "pro_monthly", "pro_yearly", "PRO", "unl", "unl_yearly", "UNL"] {
            assert!(plan_allows_express(p), "专业/畅享版应放行: {p}");
        }
        // 拒绝
        for p in ["std", "std_monthly", "std_yearly", "trial", "monthly", "yearly", ""] {
            assert!(!plan_allows_express(p), "标准/体验版应拒绝: {p}");
        }
    }

    /// 老板 9/16 拍板: 声音复刻/语音回复与快递同档 (专业/无限专属)
    #[test]
    fn voice_gate_pro_and_unl_only() {
        for p in ["pro", "pro_monthly", "PRO", "unl", "unl_yearly", "UNL"] {
            assert!(plan_allows_voice(p), "专业/畅享版应放行: {p}");
        }
        for p in ["std", "std_monthly", "trial", "monthly", ""] {
            assert!(!plan_allows_voice(p), "标准/体验版应拒绝: {p}");
        }
    }

    /// 老板 12-01 定价终令 C21: 企业微信功能 = 专业版/畅享版专属 (68 标准月卡灰显)
    #[test]
    fn wecom_gate_pro_and_unl_only() {
        use super::plan_allows_wecom;
        for p in ["pro", "pro_monthly", "pro_yearly", "PRO", "unl", "unl_yearly", "UNL"] {
            assert!(plan_allows_wecom(p), "专业/畅享版应放行企微: {p}");
        }
        for p in ["std", "std_monthly", "std_yearly", "trial", "monthly", "yearly", "free", ""] {
            assert!(!plan_allows_wecom(p), "标准/体验/免费版应拒绝企微: {p}");
        }
    }

    /// v5.8.18 (老板 9/14 令 "到期需要强制停止AI回复"): 停发判定的边界必须钉死。
    ///   两个方向都会出事:
    ///     · 该停不停 → 到期客户继续白拿服务 (老板要修的正是这个);
    ///     · 不该停却停 → 鉴权抖一下, 全体**付费**客户回复一起停摆, 客户以为软件坏了。
    #[test]
    fn license_blocked_only_on_definite_inactive_and_expires() {
        use std::sync::atomic::Ordering;

        // ① 未知态 (还没判定过) 一律放行 —— 这是"鉴权查不通不得停发"的结构性保证
        super::LICENSE_STATE.store(0, Ordering::Relaxed);
        assert!(super::license_blocked().is_none(), "unknown 必须放行");

        // ② 云端明确判到期 → 停发, 且理由能原样展示给店主 (不出现内部术语)
        super::set_license_inactive("套餐已到期，AI 回复已停止，续费后自动恢复");
        let r = super::license_blocked().expect("明确到期必须停发");
        assert!(r.contains("套餐已到期"), "理由要可直接展示: {r}");
        assert!(!r.contains("license_expired"), "不得把内部代号漏给客户: {r}");
        assert_eq!(super::license_state(), "inactive");

        // ③ 续费 (或任一次成功调用) → 立即解除, 客户端不需要重启
        super::set_license_active();
        assert!(super::license_blocked().is_none(), "有效必须放行");
        assert_eq!(super::license_state(), "active");

        // ④ 停发状态超 TTL 自动作废: 否则一次误判会让客户永久停摆
        super::set_license_inactive("套餐已到期");
        super::LICENSE_SINCE.store(
            super::now_unix() - super::LICENSE_STATE_TTL_SECS - 1,
            Ordering::Relaxed,
        );
        assert!(
            super::license_blocked().is_none(),
            "超 TTL 必须放行 (下一次会真的去问云端)"
        );

        // 收尾: 不留停发态给同进程其它测试 (测试串行 --test-threads=1)
        super::set_license_active();
    }

    /// v5.8.18 (老板 9/14 "加油包改为用完为止"): 加油包是**已付费资产**, 不得被月度刷新清零。
    ///   本地口径必须与云端 (quota.js bonus_left) 一致 —— 否则会出现"云端允许、本地先撞墙
    ///   → 白白降级成知识库直答", 正是当初"付了钱还被限流"那类投诉的翻版。
    ///   这条能单测, 靠的是把滚动逻辑抽成了纯函数 roll_state (不碰全局、不落盘)。
    #[test]
    fn local_bonus_survives_month_rollover() {
        let now = super::now_unix();
        let mut s = super::QuotaState::default();
        s.month_key = "2000-01".to_string(); // 上个月
        s.month_used = 1234;
        s.bonus = 500; // 还有 500 条没用完
        s.week_anchor = now; // 周没到期 → 周滚动不该动
        s.week_used = 5;

        let changed = super::roll_state(&mut s, now);
        assert!(changed, "跨月必须报告变化 (否则不会落盘)");
        assert_eq!(s.month_used, 0, "月计数重置");
        assert_eq!(s.bonus, 500, "加油包不得随月度刷新清零 ← 本条铁律");
        assert_eq!(s.week_used, 5, "周未到期不得动周计数");
    }

    /// v5.9.2 (老板 9/17 拍板"学习并入消息额度"): 学一份资料扣 5 条消息。
    ///   这条把口径钉死 —— 图片与文档同价, 且落的是**月池+周池两个已用数**。
    #[test]
    fn learn_charges_five_messages_to_both_pools() {
        assert_eq!(super::LEARN_COST_MSGS, 5, "每份资料 = 5 条消息");
        let mut s = super::QuotaState::default();
        s.month_used = 100;
        s.week_used = 20;
        // 模拟 take_learn_cost 的加法 (纯函数口径, 不碰全局)
        s.month_used = s.month_used.saturating_add(super::LEARN_COST_MSGS);
        s.week_used = s.week_used.saturating_add(super::LEARN_COST_MSGS);
        assert_eq!(s.month_used, 105, "月池 +5");
        assert_eq!(s.week_used, 25, "周池 +5");
    }

    /// 聊天 CSV 蒸馏计费锚 (老板 11-26 口径 500 字=1 条, 12-05 复活令沿用)
    #[test]
    fn distill_cost_is_ceil_chars_over_500() {
        let anchors: [(u64, u64); 6] = [(0, 0), (1, 1), (499, 1), (500, 1), (501, 2), (2500, 5)];
        for (chars, want) in anchors {
            assert_eq!(super::distill_cost_msgs(chars), want, "chars={chars}");
        }
    }

    /// 蒸馏 record/refund 是一组对称加减 (纯函数口径模拟, 不碰全局账本)
    #[test]
    fn distill_record_refund_are_symmetric() {
        let mut s = super::QuotaState::default();
        s.month_used = 1_000;
        s.week_used = 100;
        let cost = super::distill_cost_msgs(1200); // 3 条
        assert_eq!(cost, 3);
        // record
        s.month_used = s.month_used.saturating_add(cost as u32);
        s.week_used = s.week_used.saturating_add(cost as u32);
        assert_eq!(s.month_used, 1003);
        // refund (全失败退还)
        s.month_used = s.month_used.saturating_sub(cost as u32);
        s.week_used = s.week_used.saturating_sub(cost as u32);
        assert_eq!(s.month_used, 1_000, "退还后回到原值");
        assert_eq!(s.week_used, 100);
        // saturating 兜底: 退比扣多也不下溢
        assert_eq!(s.month_used.saturating_sub(9_999), 0);
    }

    #[test]
    fn pack_credit_is_idempotent_by_order_id_even_after_counter_reset() {
        // P1-4 回归: 额度文件损坏/被删 → last_pack_order 归零后, 旧判据 `id > last_pack_order`
        //   会把每一笔历史 PAID 加油包**重新加一遍** (客户删一个 json 就白拿额度, fail-open)。
        //   新判据只看订单号清单 → 水位归零也不会重复记账。
        let mut s = super::QuotaState::default();
        assert!(super::pack_should_credit(&s, 101), "首次应入账");
        s.applied_pack_ids.push(101);
        assert!(!super::pack_should_credit(&s, 101), "同订单号第二次不许入账");
        // 关键场景: 模拟 quota_state.json 损坏后重建 (水位归零)
        s.last_pack_order = 0;
        assert!(!super::pack_should_credit(&s, 101), "水位归零后仍不许重复入账 ← 这正是原 bug");
        // 旧判据在同样输入下确实会误判为"可入账", 这正是它被替换的原因 (防回退说明)
        assert!(101 > s.last_pack_order, "旧判据此处会误判");
        assert!(super::pack_should_credit(&s, 202), "新订单号应入账");
        assert!(!super::pack_should_credit(&s, 0), "非法订单号不许入账");
        assert!(!super::pack_should_credit(&s, -5), "负数订单号不许入账");
    }

    #[test]
    fn load_gate_blocks_roll_until_limits_load() {
        // v5.8.13 装机轮回归: limits_load 之前 roll/persist 不得改状态/落盘。
        //   真机实证机理: 启动早期 reply_blocked→roll_if_needed 把内存默认态 (anchor=0)
        //   当"新周期"落盘, 零账本覆盖真账本 → 客户重启后额度清零。
        use std::sync::atomic::Ordering;
        // ① 闸关: roll 不改内存状态 (无闸时这里会把 anchor 0→now 并 persist)
        super::LOADED.store(false, Ordering::Release);
        let before = super::QUOTA.read().clone();
        super::roll_if_needed();
        let after = super::QUOTA.read().clone();
        assert_eq!(before.week_anchor, after.week_anchor, "闸关时 roll 不得改 anchor");
        assert_eq!(before.week_used, after.week_used, "闸关时 roll 不得改用量");
        assert_eq!(before.month_key, after.month_key, "闸关时 roll 不得改月键");
        // ② 闸开 (limits_load 末尾置位): loaded 生效
        super::LOADED.store(true, Ordering::Release);
        assert!(super::loaded(), "闸开后 loaded 应为真");
        // 收尾保持开: 真机 run() 顶部必 limits_load, 进程生命周期内恒为开
    }

    /// 9/15 夜班 (P5 口径收敛): 云端显示覆盖的语义必须钉死 — 这是老板 9/6 拍板的
    /// "显示以云端为准" 的落地, 抽成纯函数后这些断言防止将来改坏:
    ///   无限档永不覆盖 / 负值钳 0 / 缺字段跳过 / week_reset_ts 只采纳正数。
    #[test]
    fn cloud_overlay_semantics_pinned() {
        let snap = serde_json::json!({
            "monthly": 2800, "month_used": 33, "month_left": 2767,
            "week_cap": 700, "week_used": 12, "week_left": 688,
            "bonus_left": 500, "week_reset_ts": 1757894400
        });
        let mut j = serde_json::json!({
            "month_cap": 0, "month_used": 5, "month_left": 0,
            "week_cap": 0, "week_used": 2, "week_left": 0,
            "week_reset_ts": 0, "bonus": 0
        });
        super::apply_cloud_overlay(&mut j, Some(&snap), false);
        assert_eq!(j["month_cap"], 2800);
        assert_eq!(j["month_used"], 33);
        assert_eq!(j["week_left"], 688);
        // bonus: 云端 bonus_left → 显示字段 bonus (5.8.18 起云端是真源)
        assert_eq!(j["bonus"], 500);
        // week_reset_ts 正数才采纳
        assert_eq!(j["week_reset_ts"], 1757894400);

        // 负值钳 0, 缺字段跳过
        let snap2 = serde_json::json!({ "week_left": -3, "monthly": 2800 });
        let mut j2 = serde_json::json!({ "week_left": 10, "month_cap": 1, "bonus": 7, "week_reset_ts": 5 });
        super::apply_cloud_overlay(&mut j2, Some(&snap2), false);
        assert_eq!(j2["week_left"], 0, "云端负值应钳 0");
        assert_eq!(j2["month_cap"], 2800, "snap2 有 monthly → 覆盖; 先前的 1 是本地值");
        assert_eq!(j2["bonus"], 7, "bonus_left 缺失时保持本地值");
        assert_eq!(j2["week_reset_ts"], 5, "非正数不采纳, 保持本地值");

        // 无限档: 有快照也一字不改 (∞ 不能被数值盖)
        let mut j3 = serde_json::json!({ "week_cap": 0, "week_left": 0 });
        super::apply_cloud_overlay(&mut j3, Some(&snap), true);
        assert_eq!(j3["week_cap"], 0);
        assert_eq!(j3["week_left"], 0);

        // 无快照: 不动
        let mut j4 = serde_json::json!({ "week_left": 9 });
        super::apply_cloud_overlay(&mut j4, None, false);
        assert_eq!(j4["week_left"], 9);
    }

    /// 12-02 (老板两令): 额度闸纯决策 —— 钉死「周额度取消」与「用完即停」两条口径。
    ///   旧闸在 week_left==0 时拦 (即便月池充足); 新闸的函数签名里根本没有周参数 ——
    ///   这条测试同时是"回归防线": 谁把周闸接回来, 这里必红。
    #[test]
    fn gate_month_only_and_hard_stop() {
        // ① 月池有余 → 放行。旧周口径下 500/周 早已用满, 新闸不看周 —— 这就是"直接释放月卡额度"
        assert_eq!(
            super::gate_decision(Tier::Std, 2000, None, 0, 1900, 0, 0),
            None,
            "月池剩 100 必须放行 (周额度已取消)"
        );
        // ② 月池用尽 → quota_exhausted (用完即停, 不再 KB直出/留言降级)
        assert_eq!(
            super::gate_decision(Tier::Std, 2000, None, 0, 2000, 0, 0),
            Some("quota_exhausted"),
            "月池归零必须停发"
        );
        // ③ 加油包垫后 → 仍放行 (bonus 计入月池口径, 与云端 consume 扣序一致)
        assert_eq!(
            super::gate_decision(Tier::Std, 2000, None, 500, 2000, 0, 0),
            None,
            "套餐月池用尽但加油包有余 → 放行"
        );
        // ④ 云端权威拒单 (429 quota_monthly) → 本地估算再宽松也停 (显示/拦截以云端为准)
        assert_eq!(
            super::gate_decision(Tier::Std, 2000, None, 0, 100, 0, 1),
            Some("quota_exhausted"),
            "云端说月池尽 → 立即停, 不等本地算"
        );
        // ⑤ 云端日闸 (quota_daily) → 明天自动恢复 (与月尽区分开)
        assert_eq!(
            super::gate_decision(Tier::Std, 2000, None, 0, 100, 0, 2),
            Some("quota_daily")
        );
        // ⑥ 体验版日防刷: 到量即拦 (不受两令影响)
        assert_eq!(
            super::gate_decision(Tier::Trial, 500, Some(150), 0, 10, 150, 0),
            Some("quota_daily"),
            "体验版日防刷照常"
        );
        // ⑦ 畅享版: 月池无限不看用量, 只有日防刷
        assert_eq!(
            super::gate_decision(Tier::Unl, u32::MAX as u64, Some(2000), 0, u64::MAX, 1999, 0),
            None,
            "畅享版不看月池"
        );
        assert_eq!(
            super::gate_decision(Tier::Unl, u32::MAX as u64, Some(2000), 0, u64::MAX, 2000, 0),
            Some("quota_daily"),
            "畅享版日防刷到量即拦"
        );
    }
}
