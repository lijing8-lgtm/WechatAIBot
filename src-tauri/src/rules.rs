// P12-A/B (老板 8/30 18:59 拍板 A+B+C): 业务规则模块
//   - 关键词命中 → 直接回复（跳过 LLM，节省 token）
//   - 严格白名单模式 → 仅对白名单联系人回复
//   - 工作时段 → 时段外静默不回复
//   来源: 借鉴 WePulse "system_prompt + keyword + reply_scope + auto_pause" 设计
//        但用 local-first 架构，不依赖 SaaS 后端
// 关键问题修复: App.svelte 里的 rules 只存 localStorage, 后端 reply_pipeline 没读, 用户配了不生效
//   修法: 同步到 data/rules.json, 后端 reply_pipeline 步骤 0.6 读 RULES, 命中即返回
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use chrono::Timelike;  // 老板 8/30 18:59 P12-B: is_in_time_window() 要 hour()/minute()

/// 单个关键词规则
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct KeywordEntry {
    pub kw: String,
    pub reply: String,
}

/// 关键词规则 (启用开关 + 条目数组)
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct KeywordRule {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub entries: Vec<KeywordEntry>,
}

/// 工作时段 (HH:MM 24h 制)
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct TimeWindow {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_start")]
    pub start: String,
    #[serde(default = "default_end")]
    pub end: String,
}

fn default_start() -> String { "09:00".to_string() }
fn default_end() -> String { "22:00".to_string() }

/// A43 (老板 9/5 拍板): 砍价让利授权 — AI 必须严格遵守老板设置的折扣上限
///   mode = "percent" (按百分比) | "fixed" (按固定金额/元); min_price = 保底成交价 (0=不设)
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DiscountRule {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_discount_mode")]
    pub mode: String,
    #[serde(default)]
    pub percent: f64,     // 最多让利百分比 (5 = 最多便宜 5%)
    #[serde(default)]
    pub fixed: f64,       // 最多让利固定金额 (元)
    #[serde(default)]
    pub min_price: f64,   // 保底价: 成交价不得低于此值 (0 = 不设保底)
}
impl Default for DiscountRule {
    fn default() -> Self {
        Self { enabled: false, mode: default_discount_mode(), percent: 0.0, fixed: 0.0, min_price: 0.0 }
    }
}
fn default_discount_mode() -> String { "percent".to_string() }

/// 完整规则配置
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct RulesConfig {
    #[serde(default)]
    pub keyword: KeywordRule,
    #[serde(default)]
    pub strict_whitelist: bool,
    #[serde(default)]
    pub time_window: TimeWindow,
    #[serde(default)]
    pub discount: DiscountRule,
}

static RULES: once_cell::sync::Lazy<Arc<RwLock<RulesConfig>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(RulesConfig::default())));

pub fn rules_load(path: &str) -> Result<(), String> {
    let data = std::fs::read_to_string(path).map_err(|e| format!("read: {}", e))?;
    let parsed: RulesConfig = serde_json::from_str(&data).map_err(|e| format!("parse: {}", e))?;
    let mut w = RULES.write();
    *w = parsed;
    Ok(())
}

pub fn rules_save(path: &str, rules: RulesConfig) -> Result<(), String> {
    let data = serde_json::to_string_pretty(&rules).map_err(|e| format!("serialize: {}", e))?;
    std::fs::write(path, data).map_err(|e| format!("write: {}", e))?;
    let mut w = RULES.write();
    *w = rules;
    Ok(())
}

/// 前端 GET 时读全局
pub fn rules_get() -> RulesConfig {
    RULES.read().clone()
}

/// A43: 生成砍价让利授权段 (注入 system prompt, 老板改设置立即生效)
///   AI 的让利权限以这段为准 — 上限是硬约束, 超出即触发 [NEED_BOSS]
pub fn discount_prompt_block() -> String {
    let r = RULES.read();
    let d = &r.discount;
    if !d.enabled {
        // 未开启授权 = 零让利权限, 也要明确告知 AI (防自由心证)
        return "\n\n[砍价授权] 你没有任何降价权限。客户砍价一律不答应也不硬拒，说\"价格就这样了，东西值这个价\"；客户坚持要优惠 → 回复末尾加 [NEED_BOSS]".to_string();
    }
    let limit_desc = if d.mode == "fixed" {
        format!("你最多可以让利 {} 元", d.fixed.max(0.0))
    } else {
        format!("你最多可以让利原价的 {}%（按你报出的价格算）", d.percent.max(0.0))
    };
    let min_desc = if d.min_price > 0.0 {
        format!("；成交价绝对不能低于 {} 元，低于就是违规", d.min_price)
    } else {
        String::new()
    };
    format!(
        "\n\n[砍价授权] 客户砍价时，{limit}，这是你权限的硬上限，绝对不能超{min}。权限内你可以自己拍板成交，不用请示；超出权限的 → \"这个价我真做不了主，你说个心理价\"，回复末尾加 [NEED_BOSS]",
        limit = limit_desc,
        min = min_desc,
    )
}

/// 检查 user_text 是否命中关键词规则, 返回 Some(fixed_reply) / None
/// 老板 8/30 18:59 P0: 命中即跳过 LLM 直接返回 fixed_reply (节省 token, WePulse 同款设计)
pub fn check_keyword_match(user_text: &str) -> Option<String> {
    let r = RULES.read();
    if !r.keyword.enabled {
        return None;
    }
    let user_lower = user_text.to_lowercase();
    for entry in &r.keyword.entries {
        if entry.kw.is_empty() || entry.reply.is_empty() {
            continue;
        }
        let kw_lower = entry.kw.to_lowercase();
        // 关键词匹配: 子串包含 (微信里"价格"通常以"价格" "多少钱" 等形态出现)
        if user_lower.contains(&kw_lower) {
            crate::runtime_log::info(&format!(
                "[rules] 关键词命中: '{}' → '{}' (跳过 LLM)",
                entry.kw, entry.reply
            ));
            return Some(entry.reply.clone());
        }
    }
    None
}

/// 检查严格白名单模式: 如果开启且白名单为空, 一律不回复
pub fn is_strict_whitelist_mode() -> bool {
    RULES.read().strict_whitelist
}

/// A27: 把 "9:00" 这类无前导零输入规整成 "HH:MM" (越界按 23:59 截断)
///   空串或不含 ':' 的非法输入回退 fallback
pub fn normalize_hhmm(s: &str, fallback: &str) -> String {
    let s = s.trim();
    if s.is_empty() || !s.contains(':') {
        return fallback.to_string();
    }
    let mut parts = s.splitn(2, ':');
    let h: u32 = parts.next().unwrap_or("").trim().parse().unwrap_or(0);
    let m: u32 = parts.next().unwrap_or("0").trim().parse().unwrap_or(0);
    format!("{:02}:{:02}", h.min(23), m.min(59))
}

/// A27: 纯函数版时段判断 (可单测)
///   - Bug② 修复: start/end 为空串时回退默认 "09:00"/"22:00"
///     (旧行为: 空串 "" 与任何 "HH:MM" 比较恒为 true 且区间退化为 [end,end], 实际表现混乱)
///   - Bug① 修复: 跨零点窗口 ("18:00"~"02:00") 旧行为恒 false, 新行为 now>=start || now<=end
pub fn hhmm_in_window(now: &str, start: &str, end: &str) -> bool {
    // 空串回退默认值 (Bug②)
    let start = if start.trim().is_empty() { "09:00" } else { start };
    let end = if end.trim().is_empty() { "22:00" } else { end };
    let start = normalize_hhmm(start, "09:00");
    let end = normalize_hhmm(end, "22:00");
    let now = normalize_hhmm(now, "00:00");
    if start <= end {
        // 普通窗口: [start, end]
        now >= start && now <= end
    } else {
        // 跨零点窗口 (Bug①): 例 "18:00"~"02:00" → 23:30 / 01:00 都算在窗口内
        now >= start || now <= end
    }
}

/// 检查当前时间是否在工作时段内 (HH:MM 24h 比较)
///   true = 在时段内 (允许回复) / false = 时段外 (静默)
pub fn is_in_time_window() -> bool {
    let r = RULES.read();
    if !r.time_window.enabled {
        return true;  // 未启用时段限制, 默认通过
    }
    // 用 chrono::Local 取当前时间
    let now = chrono::Local::now();
    let now_hhmm = format!("{:02}:{:02}", now.hour(), now.minute());
    hhmm_in_window(&now_hhmm, &r.time_window.start, &r.time_window.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cross_midnight_window() {
        // Bug①: 跨零点窗口 "18:00"~"02:00"
        assert!(hhmm_in_window("23:30", "18:00", "02:00"));
        assert!(hhmm_in_window("01:00", "18:00", "02:00"));
        assert!(hhmm_in_window("18:00", "18:00", "02:00"));
        assert!(hhmm_in_window("02:00", "18:00", "02:00"));
        assert!(!hhmm_in_window("10:00", "18:00", "02:00"));
        assert!(!hhmm_in_window("12:00", "18:00", "02:00"));
    }

    #[test]
    fn test_normal_window() {
        // 普通窗口不受影响
        assert!(hhmm_in_window("10:00", "09:00", "22:00"));
        assert!(hhmm_in_window("09:00", "09:00", "22:00"));
        assert!(hhmm_in_window("22:00", "09:00", "22:00"));
        assert!(!hhmm_in_window("08:59", "09:00", "22:00"));
        assert!(!hhmm_in_window("22:01", "09:00", "22:00"));
    }

    #[test]
    fn test_empty_string_fallback() {
        // Bug②: 空串回退默认 "09:00"~"22:00"
        assert!(hhmm_in_window("10:00", "", ""));
        assert!(!hhmm_in_window("23:00", "", ""));
        assert!(!hhmm_in_window("08:00", "", ""));
    }

    #[test]
    fn test_normalize_hhmm() {
        // 无前导零规整
        assert_eq!(normalize_hhmm("9:00", "09:00"), "09:00");
        assert_eq!(normalize_hhmm("9:5", "09:00"), "09:05");
        assert_eq!(normalize_hhmm(" 9:30 ", "09:00"), "09:30");
        // 非法/空输入回退
        assert_eq!(normalize_hhmm("", "09:00"), "09:00");
        assert_eq!(normalize_hhmm("abc", "22:00"), "22:00");
        // 越界截断
        assert_eq!(normalize_hhmm("25:70", "09:00"), "23:59");
    }
}