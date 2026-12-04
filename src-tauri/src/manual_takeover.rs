//! 2026-12-04 老板令: 人工接待状态机 (按联系人, 双线各自独立)
//!
//! 流程 (老板 12-04 口述定稿):
//!   AI 发出安抚句 (「我让老板来帮您看看」之类, 含 [NEED_BOSS] 标记) →
//!   该联系人进「待人工」: AI 停答 (仿黑名单闸, 不与老板抢话筒) +
//!   语音播报 + 软件内弹窗 (「个微·张三 需要人工接待」) →
//!   老板自己在个微/企微页面人工回复 → 回复完在软件内点「AI 继续接待」恢复;
//!   3 分钟内人工没回复 → 客户再来消息时 AI 自动接回 (老板 12-04 补令)。
//!
//! 设计要点:
//!   - 状态存 data/manual_pending.json (重启不丢, 启动时 load 回填)
//!   - 键 = "{line}:{name}" (双线同名人互不串)
//!   - 停答判定在 pipeline 入口前 (watcher 步骤7, 黑名单闸同款位置),
//!     AI 调用根本不发生 — 不靠 prompt 标记 (叮当同款硬拦截思路)
//!   - 人工期间客户消息照常进上下文; 老板自己发的气泡由读取路径
//!     save 到 history (恢复后 AI 知道老板说了什么, 不重复答)

use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// 一条待人工记录
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PendingEntry {
    /// "weixin" | "wecom" (Target::as_str)
    pub line: String,
    /// 联系人 (chat_title 原文)
    pub name: String,
    /// 进入待人工的时间 (unix 秒)
    pub since: u64,
    /// 触发时客户消息预览 (≤40 字)
    pub preview: String,
    /// 12-04 盘查 P2-14: 让位期间最后一条客户消息时间 (超时从它起算, 0=还没收到过,
    ///   load 时回填为 since)。语义: 客户连发时老板可能正在打字, AI 不插话;
    ///   客户静默满超时时长才接回。
    #[serde(default)]
    pub last_seen: u64,
    /// 12-04 盘查 P1-10: 本条的停答时长 (秒); 0 = 用默认 MANUAL_HOLD_SECS。
    ///   互聊熔断进长停答 (SELF_CHAT_HOLD_SECS) —— 3 分钟接回会让长期互聊退化成
    ///   周期性互聊 (每轮烧两边额度)。
    #[serde(default)]
    pub hold_secs: u64,
}

#[derive(Serialize, Deserialize, Default)]
struct PendingFile {
    contacts: Vec<PendingEntry>,
}

static PENDING: Lazy<Arc<RwLock<HashMap<String, PendingEntry>>>> =
    Lazy::new(|| Arc::new(RwLock::new(HashMap::new())));

fn key(line: &str, name: &str) -> String {
    format!("{}:{}", line, name)
}

fn file_path() -> std::path::PathBuf {
    crate::screenshot::data_path("manual_pending.json")
}

fn persist_locked(map: &HashMap<String, PendingEntry>) -> Result<(), String> {
    let cfg = PendingFile {
        contacts: map.values().cloned().collect(),
    };
    let s = serde_json::to_string_pretty(&cfg).map_err(|e| format!("serialize: {}", e))?;
    crate::atomic_write::write_atomic(&file_path(), s.as_bytes())
        .map_err(|e| format!("write {}: {}", file_path().display(), e))
}

/// 启动时回填 (lib.rs 启动序列调用; 文件不存在 = 空表, 不算错)
pub fn load() -> Result<(), String> {
    let p = file_path();
    let data = match std::fs::read_to_string(&p) {
        Ok(d) => d,
        Err(_) => return Ok(()), // 首次无文件
    };
    let parsed: PendingFile =
        serde_json::from_str(&data).map_err(|e| format!("parse {}: {}", p.display(), e))?;
    let mut map = PENDING
        .write()
        .unwrap_or_else(|e| e.into_inner());
    map.clear();
    for mut c in parsed.contacts {
        // P2-14: 旧文件无 last_seen 字段 (serde 默认 0) → 回填为 since, 超时语义统一
        if c.last_seen == 0 {
            c.last_seen = c.since;
        }
        map.insert(key(&c.line, &c.name), c);
    }
    Ok(())
}

/// 登记待人工 (默认 3 分钟档); 返回 true = 新增 (首次), false = 已在 (刷新预览与时间)
pub fn add(line: &str, name: &str, preview: &str) -> bool {
    add_with_hold(line, name, preview, 0)
}

/// 12-04 盘查 P1-10: 带自定义停答时长的登记 (hold_secs=0 → 用默认 MANUAL_HOLD_SECS)。
///   互聊熔断走 SELF_CHAT_HOLD_SECS 长停答 (防周期互聊); 已在表内时也升级时长
///   (先安抚句 3 分钟档进表、随后熔断 → 应升级为长停答)。
pub fn add_with_hold(line: &str, name: &str, preview: &str, hold_secs: u64) -> bool {
    let now = now_secs();
    let entry = PendingEntry {
        line: line.to_string(),
        name: name.to_string(),
        since: now,
        preview: preview.chars().take(40).collect(),
        last_seen: now,
        hold_secs,
    };
    let mut map = PENDING.write().unwrap_or_else(|e| e.into_inner());
    let fresh = !map.contains_key(&key(line, name));
    map.insert(key(line, name), entry);
    if let Err(e) = persist_locked(&map) {
        crate::runtime_log::warn(&format!("[manual] 落盘失败: {}", e));
    }
    fresh
}

/// 待人工有效期 (老板 12-04 令): 3 分钟内人工没回复, 客户再来消息时 AI 接回。
///   「3分钟后如果用户继续问, AI接回」— 不做定时器, 停答闸检查时懒清除
///   (没新消息就不需要回, 状态留着无害)。
const MANUAL_HOLD_SECS: u64 = 180;

/// 12-04 盘查 P1-10: 互聊熔断专用长停答 (老板令「停答+通知」的延伸):
///   3 分钟接回会让长期互聊退化成周期性互聊 (接回→又互聊→3 轮又熔断, 每轮烧两边额度)。
///   熔断 = 明确异常, 停 30 分钟等老板人工处置; 期间弹窗/红条一直在, 不是沉默。
const SELF_CHAT_HOLD_SECS: u64 = 1800;

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 12-04 盘查 P1-8: OCR 标题抖动容错 (本机实锤: crocodiletears@微信 有 3 个变体,
///   约 25% 轮次读串; canonical_chat_title 只对白名单内名字兜底, 企微新面孔裸奔)。
///   精确键 miss 时在同线找「归一化前缀互含」的登记名: 串名 = 正名 + 尾部气泡文字
///   (「…@微信唯独我W」) 或正名是串名截断。门槛: 短侧归一化后 ≥4 字符 (防
///   「张三」误配「张三丰」), 多候选取最长 (最接近)。命中只判停答, 不改登记名
///   (名字继续抖也能命中同一登记)。
fn find_fuzzy(map: &HashMap<String, PendingEntry>, line: &str, name: &str) -> Option<String> {
    let norm = normalize_for_match(name);
    if norm.chars().count() < 4 {
        return None;
    }
    let mut best: Option<(usize, String)> = None; // (登记名长度, key)
    for (k, e) in map.iter() {
        if e.line != line {
            continue;
        }
        let ne = normalize_for_match(&e.name);
        let (short, long) = if ne.chars().count() <= norm.chars().count() {
            (&ne, &norm)
        } else {
            (&norm, &ne)
        };
        if short.chars().count() >= 4 && long.starts_with(short.as_str()) {
            let len = ne.chars().count();
            if best.as_ref().map(|(l, _)| len > *l).unwrap_or(true) {
                best = Some((len, k.clone()));
            }
        }
    }
    best.map(|(_, k)| k)
}

/// 停答闸: 该联系人 (该线) 是否待人工中。
///   2026-12-04 老板令: 超 3 分钟 → 自动接回 (清状态), 返回 false 放行本轮回复。
///   12-04 盘查修复: ① 精确键 miss 走 OCR 抖名容错 (见 find_fuzzy);
///   ② 停答时长按条 (hold_secs, 熔断=30 分钟); ③ 命中时刷新 last_seen (审计用,
///   超时起点仍是 since —— 老板原令「3分钟人工没回复 AI 接回」按进入时刻计)。
pub fn is_pending(line: &str, name: &str) -> bool {
    let mut map = PENDING.write().unwrap_or_else(|e| e.into_inner());
    let k = match map.get(&key(line, name)) {
        Some(_) => key(line, name),
        None => match find_fuzzy(&map, line, name) {
            Some(fk) => {
                crate::runtime_log::warn(&format!(
                    "[manual] chat='{}' 精确键未命中, OCR 抖名容错命中登记 '{}' (12-04 P1-8)",
                    name,
                    map[&fk].name
                ));
                fk
            }
            None => return false,
        },
    };
    let (since, hold, ename) = match map.get(&k) {
        Some(e) => (e.since, if e.hold_secs > 0 { e.hold_secs } else { MANUAL_HOLD_SECS }, e.name.clone()),
        None => return false,
    };
    let waited = now_secs().saturating_sub(since);
    if waited <= hold {
        if let Some(e) = map.get_mut(&k) {
            e.last_seen = now_secs(); // 仅内存 (重启丢失无害), 不落盘防每条消息写文件
        }
        return true;
    }
    crate::runtime_log::warn(&format!(
        "[manual] chat='{}' 待人工 {}s 无人回复 → AI 接回 (老板 12-04 令 3 分钟超时)",
        ename, waited
    ));
    map.remove(&k);
    if let Err(err) = persist_locked(&map) {
        crate::runtime_log::warn(&format!("[manual] 落盘失败: {}", err));
    }
    false
}

pub fn count() -> usize {
    PENDING.read().unwrap_or_else(|e| e.into_inner()).len()
}

pub fn list() -> Vec<PendingEntry> {
    // P2-14 (12-04 盘查修复): 过滤已过期项 —— is_pending 是懒清除 (下条消息命中才清),
    //   旧版 list() 把过期项也返回给前端 → 超时后红条常驻 UI 但后端已接回 (两边不一致)。
    //   这里只过滤返回视图, 不动存储 (清除时机仍归 is_pending, 保留"接回"WARN 留痕)。
    let now = now_secs();
    let mut v: Vec<PendingEntry> = PENDING
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .filter(|e| {
            let hold = if e.hold_secs > 0 { e.hold_secs } else { MANUAL_HOLD_SECS };
            now.saturating_sub(e.since) <= hold
        })
        .cloned()
        .collect();
    v.sort_by(|a, b| a.since.cmp(&b.since)); // 先来先显示
    v
}

/// 「AI 继续接待」: 移除并落盘; 返回 true = 确实移除了一条
pub fn remove(line: &str, name: &str) -> bool {
    let mut map = PENDING.write().unwrap_or_else(|e| e.into_inner());
    let removed = map.remove(&key(line, name)).is_some();
    if removed {
        if let Err(e) = persist_locked(&map) {
            crate::runtime_log::warn(&format!("[manual] 落盘失败: {}", e));
        }
    }
    removed
}

// ---------------------------------------------------------------------------
// 安抚句检测 (2026-12-04 老板令): AI 回复里出现「让/找/请/问 + 老板/负责人/主管/专员」
// 或「老板/负责人/主管/专员 + 看看/回复你/帮你」= 拿不准要人接手。
// 词表 = 12-03 STYLE_RULES 定稿的四个人称词, 只检测 AI 自己的回复 (不扫客户消息),
// 陈述句 (「我们老板定的价」「老板说可以」) 无动词引导, 不触发。
// ---------------------------------------------------------------------------
const BOSS_WORDS: [&str; 4] = ["老板", "负责人", "主管", "专员"];
const SOOTHE_VERBS: [&str; 4] = ["让", "找", "请", "问"];
const BOSS_ACTIONS: [&str; 6] = ["看看", "回复你", "帮您", "帮你", "给您", "给你"];

pub fn is_soothe_boss_reply(text: &str) -> bool {
    for w in BOSS_WORDS.iter() {
        for v in SOOTHE_VERBS.iter() {
            if text.contains(&format!("{}{}", v, w)) {
                return true;
            }
        }
        for a in BOSS_ACTIONS.iter() {
            if text.contains(&format!("{}{}", w, a)) {
                return true;
            }
        }
    }
    false
}

// ---------------------------------------------------------------------------
// AI 互聊熔断 (2026-12-04 老板拍板 A): 个微线和企微线互加好友时, 两个 AI 会
//   无限互聊 (烧额度+对话滚雪球)。指纹 = 对方消息在复读**另一条线**我方 AI
//   刚发的回复 (10 分钟窗口内)。
//   连续 3 次命中 → 熔断: 该联系人进待人工停答 + 弹窗通知老板人工处置;
//   未达 3 次的命中轮次直接静默 skip (不调 AI 不烧额度)。对侧对称自动熔断。
// ---------------------------------------------------------------------------

/// 连续命中次数达到即熔断
const SELF_CHAT_TRIP_N: u32 = 3;
/// 指纹窗口 (另一条线 bot_reply 的时间上限)
const SELF_CHAT_WINDOW_SECS: i64 = 600;
/// 另一条线候选回复的拉取条数 (Rust 侧再按时间过滤)
const SELF_CHAT_FETCH_N: usize = 50;

static SELF_CHAT_STREAK: Lazy<Arc<std::sync::Mutex<HashMap<String, u32>>>> =
    Lazy::new(|| Arc::new(std::sync::Mutex::new(HashMap::new())));

/// 归一化: 去空白与常见中英文标点 + 小写 — 全半角差异/换行不误伤指纹比对
fn normalize_for_match(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c,
            '，' | '。' | '！' | '？' | '、' | '：' | '；' | '“' | '”' | '（' | '）'
            | ',' | '.' | '!' | '?' | ':' | ';' | '"' | '\'' | '(' | ')' | '~' | '…'))
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// 两段文本是否互聊同源: 归一化后相等, 或一方完整包含另一方 (防截断/追加一两个字)
fn same_source_text(a: &str, b: &str) -> bool {
    let (na, nb) = (normalize_for_match(a), normalize_for_match(b));
    // 门槛用字符数 (中文 3 字节/字, 用 len() 会让「好的呢」这类短应答漏过门槛)
    if na.chars().count() < 6 || nb.chars().count() < 6 {
        return false; // 过短文本 (「嗯」「好的」) 不作指纹, 防误伤
    }
    na == nb || na.contains(&nb) || nb.contains(&na)
}

/// 熔断判定纯函数 (可单测): 输入本轮是否命中 + 之前连续命中数,
///   输出 (本轮是否 skip, 新的连续计数, 是否触发熔断)。
///   拍板 A 语义: 命中即静默 skip (不烧额度), 连续 3 次熔断; 断连清零。
fn self_chat_step(hit: bool, prev: u32) -> (bool, u32, bool) {
    if !hit {
        return (false, 0, false); // 放行 + 清零
    }
    let n = prev + 1;
    if n >= SELF_CHAT_TRIP_N {
        (true, 0, true) // skip + 清零 + 熔断
    } else {
        (true, n, false) // skip + 累计
    }
}

/// 互聊检测: 本轮对方消息是否在复读另一条线我方 AI 的回复。
///   返回 true = 命中 (本轮应静默 skip)。内部计数, 达 3 次自动熔断进待人工+通知。
pub fn self_chat_hit(line: &str, chat: &str, peer_text: &str) -> bool {
    if peer_text.chars().count() < 6 {
        return false;
    }
    let now = now_secs();
    let other = match crate::history_store::HISTORY
        .recent_bot_replies_other_line(line, SELF_CHAT_FETCH_N)
    {
        Ok(v) => v,
        Err(e) => {
            crate::runtime_log::warn(&format!("[selfchat] 查询失败 (放行): {}", e));
            return false;
        }
    };
    let mut hit = false;
    for (reply, created_at) in &other {
        // 时间窗: RFC3339 解析失败视为过期 (宁放不拦)
        let fresh = chrono::DateTime::parse_from_rfc3339(created_at)
            .map(|t| (now as i64) - t.timestamp() <= SELF_CHAT_WINDOW_SECS)
            .unwrap_or(false);
        if fresh && same_source_text(peer_text, reply) {
            hit = true;
            break;
        }
    }
    let key = key(line, chat);
    let mut streak = SELF_CHAT_STREAK.lock().unwrap_or_else(|e| e.into_inner());
    let prev = streak.get(&key).copied().unwrap_or(0);
    let (skip, n, trip) = self_chat_step(hit, prev);
    if !hit {
        streak.remove(&key);
        return false;
    }
    if trip {
        streak.remove(&key);
        drop(streak);
        crate::runtime_log::warn(&format!(
            "[selfchat] chat='{}' 连续 {} 次复读另一线 AI 回复 → 熔断进待人工 (老板 12-04 拍板 A)",
            chat, SELF_CHAT_TRIP_N
        ));
        // 12-04 盘查 P1-10: 熔断走 30 分钟长停答 (add_with_hold) —— 旧版 3 分钟接回
        //   会让长期互聊退化成周期性互聊 (接回→又互聊→3 轮又熔断, 每轮烧两边额度)。
        add_with_hold(line, chat, "检测到两个AI互聊, 已自动停答", SELF_CHAT_HOLD_SECS);
        crate::reply_pipeline::notify_boss_needed_line(
            line,
            chat,
            "检测到个人微信与企业微信的两个AI在互聊, 已自动停答, 请人工处置",
            "self_chat",
        );
    } else {
        streak.insert(key, n);
        crate::runtime_log::warn(&format!(
            "[selfchat] chat='{}' 疑似互聊 ({}/{}), 本轮静默", chat, n, SELF_CHAT_TRIP_N
        ));
    }
    skip
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soothe_detects_boss_phrases() {
        assert!(is_soothe_boss_reply("好的 我让老板来帮您看看再回你"));
        assert!(is_soothe_boss_reply("这个价格得问老板"));
        assert!(is_soothe_boss_reply("稍等 我找负责人来看看"));
        assert!(is_soothe_boss_reply("我请主管帮你确认下"));
    }

    #[test]
    fn soothe_not_triggered_by_statements() {
        // 陈述句 (价格是老板定的) 不触发 — 无动词引导
        assert!(!is_soothe_boss_reply("这是我们老板定的价, 没法再低了"));
        assert!(!is_soothe_boss_reply("好的呢"));
        assert!(!is_soothe_boss_reply("这款扫地机器人销量不错"));
        // 「专员」是产品词一部分时不误伤
        assert!(!is_soothe_boss_reply("客服专员为您服务")); // 含"专员"+为您, 不在动作表
    }

    #[test]
    fn pending_add_remove_roundtrip() {
        // 注意: 用专属测试键名, 避免与真实数据混淆; 状态是进程内共享的
        let line = "test_line";
        let name = "测试联系人_状态机";
        assert!(!is_pending(line, name));
        assert!(add(line, name, "客户问退款")); // 新增
        assert!(is_pending(line, name));
        assert!(!add(line, name, "客户又问")); // 已在 → false
        assert_eq!(count() >= 1, true);
        assert!(remove(line, name)); // 恢复
        assert!(!is_pending(line, name));
        assert!(!remove(line, name)); // 再删 → false
    }

    #[test]
    fn self_chat_trip_logic() {
        // 拍板 A: 命中即 skip, 连续 3 次熔断, 断连清零
        assert_eq!(self_chat_step(true, 0), (true, 1, false)); // 1/3 skip
        assert_eq!(self_chat_step(true, 1), (true, 2, false)); // 2/3 skip
        assert_eq!(self_chat_step(true, 2), (true, 0, true)); // 3/3 熔断
        assert_eq!(self_chat_step(false, 2), (false, 0, false)); // 断连清零放行
        assert_eq!(self_chat_step(false, 0), (false, 0, false));
    }

    #[test]
    fn self_chat_normalize_and_match() {
        // 全半角标点/空白差异不误伤; 过短文本不作指纹
        let a = "优惠有两点：新客首月特惠 48 元, 额度不够还能买加油包！";
        let b = "优惠有两点,新客首月特惠48元,额度不够还能买加油包";
        assert!(same_source_text(a, b));
        assert!(!same_source_text("好的呢", "好的呢")); // <6 字不作指纹
        assert!(!same_source_text("今天天气真不错适合出门散步晒太阳", "这款扫地机器人销量一直很不错哦"));
        // 归一化稳定
        assert_eq!(normalize_for_match("48 元！"), normalize_for_match("48元"));
    }

    #[test]
    fn pending_expires_after_3_min() {
        // 老板 12-04 令: 3 分钟人工没回 → 客户再来消息时 AI 接回
        let line = "test_line";
        let name = "测试联系人_超时";
        add(line, name, "客户问退款");
        assert!(is_pending(line, name)); // 未超时 → 停答
        {
            let mut map = PENDING.write().unwrap_or_else(|e| e.into_inner());
            map.get_mut(&key(line, name)).unwrap().since -= 240; // 拨回 4 分钟前
        }
        assert!(!is_pending(line, name)); // 超时 → AI 接回 (自动清除)
        assert!(!remove(line, name)); // 已被超时清掉, 再删 → false
    }

    #[test]
    fn pending_fuzzy_matches_ocr_jitter() {
        // 12-04 P1-8 回归闸: OCR 标题抖动 (本机实锤 ~25% 轮次读串) 不得击穿停答闸。
        //   登记名 = 正名, 检查名 = 正名 + 尾部气泡串扰 → 前缀互含容错命中。
        let line = "test_line";
        add(line, "crocodiletears@微信", "客户问优惠");
        assert!(is_pending(line, "crocodiletears@微信唯独我W")); // 串名 → 仍停答
        assert!(is_pending(line, "crocodiletears@微信")); // 正名 → 停答
        assert!(remove(line, "crocodiletears@微信"));
        assert!(!is_pending(line, "crocodiletears@微信唯独我W")); // 已恢复 → 放行
    }

    #[test]
    fn pending_fuzzy_never_crosses_lines_or_short_names() {
        // 12-04 P1-8: 容错只在本线内找; 过短名 (<4 归一化字符) 不容错 (防「张三」配「张三丰」)。
        add("test_line", "张三丰的店铺代购", "x");
        // 另一条线同名前缀 → 不得命中
        assert!(!is_pending("test_line_2", "张三丰的店铺代购A"));
        // 同线前缀互含 → 命中
        assert!(is_pending("test_line", "张三丰的店铺代购A"));
        assert!(remove("test_line", "张三丰的店铺代购"));
        // 短名不容错: 「张三」≠「张三丰」
        add("test_line", "张三", "x");
        assert!(!is_pending("test_line", "张三丰"));
        assert!(remove("test_line", "张三"));
    }

    #[test]
    fn self_chat_trip_uses_long_hold() {
        // 12-04 P1-10: 熔断登记 hold_secs=1800 → 4 分钟后仍停答 (旧版 180s 已接回)
        let line = "test_line";
        let name = "测试联系人_长停";
        add_with_hold(line, name, "互聊熔断", 1800);
        {
            let mut map = PENDING.write().unwrap_or_else(|e| e.into_inner());
            map.get_mut(&key(line, name)).unwrap().since -= 240; // 拨回 4 分钟前
        }
        assert!(is_pending(line, name)); // 长停答档: 240s < 1800s → 仍停
        {
            let mut map = PENDING.write().unwrap_or_else(|e| e.into_inner());
            map.get_mut(&key(line, name)).unwrap().since -= 1700; // 合计超 1800s
        }
        assert!(!is_pending(line, name)); // 超 30 分钟 → 接回
    }
}
