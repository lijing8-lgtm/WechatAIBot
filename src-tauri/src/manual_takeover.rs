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
    for c in parsed.contacts {
        map.insert(key(&c.line, &c.name), c);
    }
    Ok(())
}

/// 登记待人工; 返回 true = 新增 (首次), false = 已在 (刷新预览与时间)
pub fn add(line: &str, name: &str, preview: &str) -> bool {
    let entry = PendingEntry {
        line: line.to_string(),
        name: name.to_string(),
        since: now_secs(),
        preview: preview.chars().take(40).collect(),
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

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 停答闸: 该联系人 (该线) 是否待人工中。
///   2026-12-04 老板令: 超 3 分钟 → 自动接回 (清状态), 返回 false 放行本轮回复。
pub fn is_pending(line: &str, name: &str) -> bool {
    let mut map = PENDING.write().unwrap_or_else(|e| e.into_inner());
    match map.get(&key(line, name)) {
        Some(e) if now_secs().saturating_sub(e.since) <= MANUAL_HOLD_SECS => true,
        Some(e) => {
            let waited = now_secs().saturating_sub(e.since);
            crate::runtime_log::warn(&format!(
                "[manual] chat='{}' 待人工 {}s 无人回复 → AI 接回 (老板 12-04 令 3 分钟超时)",
                e.name, waited
            ));
            map.remove(&key(line, name));
            if let Err(err) = persist_locked(&map) {
                crate::runtime_log::warn(&format!("[manual] 落盘失败: {}", err));
            }
            false
        }
        None => false,
    }
}

pub fn count() -> usize {
    PENDING.read().unwrap_or_else(|e| e.into_inner()).len()
}

pub fn list() -> Vec<PendingEntry> {
    let mut v: Vec<PendingEntry> = PENDING
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .values()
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
}
