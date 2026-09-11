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

/// 完整规则配置
/// v5.39.2 (老板 9/11 拍板): A43 砍价让利授权模块整体删除 — 让利话术用户在知识库自行配置。
///   老用户 rules.json 里残留的 "discount" 键由 serde 默认忽略, 兼容不迁移。
/// v5.7.5 (老板 9/11 拍板 2-B): strict_whitelist 从"只打日志"变成交闸的真开关。
///   - true  (默认开): 仅白名单联系人回复 (防乱回复, 微信私人聊天铁律)
///   - false         : 全部回复模式 (用户在 UI 明确要求全部回复才置此值)
///   缺键 / 无文件 → default_true (与产品意图一致, 修复旧后端 derive Default=false 的相反默认)。
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RulesConfig {
    #[serde(default)]
    pub keyword: KeywordRule,
    #[serde(default = "default_true")]
    pub strict_whitelist: bool,
    #[serde(default)]
    pub time_window: TimeWindow,
    /// 一次性升级安全网标记: 旧版 strict_whitelist 无功能, 存量 rules.json 里存的是旧默认 false。
    ///   该 false 是"历史默认"而非"用户主动选了全部回复", 故首次加载时若未见此标记 → 强制归一回 true
    ///   (白名单生效), 防升级即给老用户放开全部回复 = 乱回复踩红线。用户此后在 UI 主动关掉才会是 false。
    #[serde(default)]
    pub whitelist_migrated: bool,
}

fn default_true() -> bool {
    true
}

impl Default for RulesConfig {
    fn default() -> Self {
        Self {
            keyword: KeywordRule::default(),
            strict_whitelist: true,      // 默认开: 仅白名单回复 (v5.7.5)
            time_window: TimeWindow::default(),
            whitelist_migrated: true,    // 新装即视为已迁移, 无需再归一
        }
    }
}

static RULES: once_cell::sync::Lazy<Arc<RwLock<RulesConfig>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(RulesConfig::default())));

/// v5.7.5 升级安全网 (纯函数, 可单测): 存量 rules.json 里的 strict_whitelist=false 是
/// "旧版无功能的历史默认", 不代表用户主动选了全部回复。首次读到未迁移标记 → 强制归一回 true
/// (白名单生效), 防升级即给老用户放开全部回复 = 乱回复踩红线。返回是否发生了迁移 (需回写)。
///   已迁移 (whitelist_migrated=true) 后, 用户主动关掉的 false 被完整尊重, 不再归一。
fn apply_whitelist_migration(cfg: &mut RulesConfig) -> bool {
    if !cfg.whitelist_migrated {
        cfg.strict_whitelist = true;
        cfg.whitelist_migrated = true;
        true
    } else {
        false
    }
}

pub fn rules_load(path: &str) -> Result<(), String> {
    let data = std::fs::read_to_string(path).map_err(|e| format!("read: {}", e))?;
    let mut parsed: RulesConfig = serde_json::from_str(&data).map_err(|e| format!("parse: {}", e))?;
    // 一次性升级归一 (见 apply_whitelist_migration) → 命中则回写标记, 使迁移幂等。
    if apply_whitelist_migration(&mut parsed) {
        match serde_json::to_string_pretty(&parsed) {
            Ok(s) => {
                if let Err(e) = std::fs::write(path, s) {
                    crate::runtime_log::warn(&format!("[rules] 迁移回写失败 (不影响本次生效): {}", e));
                }
            }
            Err(e) => crate::runtime_log::warn(&format!("[rules] 迁移序列化失败: {}", e)),
        }
    }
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
    fn new_default_is_strict_whitelist() {
        // v5.7.5: 全新配置默认严格白名单开 (仅白名单回复)
        assert!(RulesConfig::default().strict_whitelist);
        assert!(RulesConfig::default().whitelist_migrated);
    }

    #[test]
    fn missing_key_deserializes_to_true() {
        // rules.json 里缺 strict_whitelist 键 → serde default_true → true (不再走旧 false 默认)
        let cfg: RulesConfig =
            serde_json::from_str(r#"{"keyword":{"enabled":false,"entries":[]}}"#).unwrap();
        assert!(cfg.strict_whitelist, "缺 strict_whitelist 键应为 true");
    }

    #[test]
    fn legacy_false_strict_migrates_to_true() {
        // v5.7.5 升级安全网: 旧文件反序列化后 (strict=false, whitelist_migrated=false)
        //   → 归一 true + 标记 true, 返回 changed=true。
        let mut cfg: RulesConfig = serde_json::from_str(
            r#"{"strict_whitelist":false,"whitelist_migrated":false}"#,
        )
        .unwrap();
        assert!(!cfg.strict_whitelist, "前置: 模拟旧文件存的是 false");
        let changed = apply_whitelist_migration(&mut cfg);
        assert!(changed, "未迁移应触发回写");
        assert!(cfg.strict_whitelist, "旧 false 应被归一为 true");
        assert!(cfg.whitelist_migrated, "应打迁移标记");
    }

    #[test]
    fn explicit_reply_all_survives_after_migration() {
        // 迁移过一次后 (whitelist_migrated=true), 用户主动关掉的 false 必须被尊重, 不再归一。
        let mut cfg: RulesConfig = serde_json::from_str(
            r#"{"strict_whitelist":false,"whitelist_migrated":true}"#,
        )
        .unwrap();
        let changed = apply_whitelist_migration(&mut cfg);
        assert!(!changed, "已迁移不应再触发回写");
        assert!(!cfg.strict_whitelist, "已迁移用户主动关掉的 false 应保持 (全部回复模式)");
    }

    #[test]
    fn migration_is_idempotent() {
        // 连续跑两次: 第二次因已带标记, 不动 (幂等)。
        let mut cfg: RulesConfig =
            serde_json::from_str(r#"{"strict_whitelist":false,"whitelist_migrated":false}"#).unwrap();
        assert!(apply_whitelist_migration(&mut cfg));
        assert!(!apply_whitelist_migration(&mut cfg), "第二次不应再迁移");
    }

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