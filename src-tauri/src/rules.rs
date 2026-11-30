// P12-A/B (老板 8/30 18:59 拍板 A+B+C): 业务规则模块
//   - 关键词命中 → 直接回复（跳过 LLM，节省 token）
//   - 严格白名单模式 → 仅对白名单联系人回复
//   - 工作时段 → 时段外静默不回复
//   来源: 借鉴 WePulse "system_prompt + keyword + reply_scope + auto_pause" 设计
//        但用 local-first 架构，不依赖 SaaS 后端
// 关键问题修复: App.svelte 里的 rules 只存 localStorage, 后端 reply_pipeline 没读, 用户配了不生效
//   修法: 同步到 data/rules.json, 后端 reply_pipeline 步骤 0.6 读 RULES, 命中即返回
// MERGE-20261130 阶段3a: per-target 双档案 —— 老板 11-30 裁决① strict_whitelist
//   个微默认 true / 企微默认 false (per-target 两套)。个微沿用 data/rules.json
//   (存量用户零迁移), 企微独立 data/rules_wecom.json。旧 API 全部保留为个微包装。
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use chrono::Timelike;  // 老板 8/30 18:59 P12-B: is_in_time_window() 要 hour()/minute()

use crate::target::Target;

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

impl RulesConfig {
    /// per-target 出厂默认 (MERGE 阶段3a, 老板 11-30 裁决①):
    /// - Weixin: strict_whitelist=true (微信私人聊天铁律, 仅白名单回复)
    /// - WeCom:  strict_whitelist=false (企微是客服场景, 默认全回)
    /// whitelist_migrated 一律 true: 企微无"旧版无功能历史默认"要归一, 迁移安全网只属个微。
    pub fn default_for(target: Target) -> Self {
        Self {
            keyword: KeywordRule::default(),
            strict_whitelist: target.default_strict_whitelist(),
            time_window: TimeWindow::default(),
            whitelist_migrated: true,
        }
    }
}

// 两条线各一份档案 (个微=既有 RULES 语义不变, 企微=新档 rules_wecom.json)
static RULES: once_cell::sync::Lazy<Arc<RwLock<RulesConfig>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(RulesConfig::default())));
static RULES_WECOM: once_cell::sync::Lazy<Arc<RwLock<RulesConfig>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(RulesConfig::default_for(Target::WeCom))));

/// 取本线档案锁 (内部统一入口)
fn store(target: Target) -> &'static RwLock<RulesConfig> {
    match target {
        Target::Weixin => &RULES,
        Target::WeCom => &RULES_WECOM,
    }
}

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
    // 个微既有入口 (main_loop 启动时调, 路径 data/rules.json 不变)
    rules_load_for(Target::Weixin, path)
}

/// per-target 加载 (MERGE 阶段3a): 企微走 data/rules_wecom.json。
/// ⚠ 迁移安全网 (apply_whitelist_migration) 只属个微历史 —— 企微新档无旧默认问题,
///   但保留同一逻辑无害 (whitelist_migrated 缺键 → false → 归一 true 会覆盖
///   企微"默认 false"裁决!) → 故企微线**跳过**迁移归一, 缺键直接按 serde default_true
///   处理的前提是文件存在; 文件不存在 → default_for(WeCom) (strict=false)。
pub fn rules_load_for(target: Target, path: &str) -> Result<(), String> {
    let data = match std::fs::read_to_string(path) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // 首启无档案 → 出厂默认 (企微 = strict false, 老板裁决①)
            let mut w = store(target).write();
            *w = RulesConfig::default_for(target);
            crate::runtime_log::info(&format!(
                "[rules] {} 线无档案 ({}), 用出厂默认 strict_whitelist={}",
                target.key(),
                path,
                target.default_strict_whitelist()
            ));
            return Ok(());
        }
        Err(e) => return Err(format!("read: {}", e)),
    };
    let mut parsed: RulesConfig = serde_json::from_str(&data).map_err(|e| format!("parse: {}", e))?;
    // 一次性升级归一 (见 apply_whitelist_migration) → 命中则回写标记, 使迁移幂等。
    // 仅个微线执行: 企微的 strict=false 是产品默认不是历史脏值, 不得被归一翻成 true。
    if target == Target::Weixin && apply_whitelist_migration(&mut parsed) {
        match serde_json::to_string_pretty(&parsed) {
            Ok(s) => {
                if let Err(e) = std::fs::write(path, s) {
                    crate::runtime_log::warn(&format!("[rules] 迁移回写失败 (不影响本次生效): {}", e));
                }
            }
            Err(e) => crate::runtime_log::warn(&format!("[rules] 迁移序列化失败: {}", e)),
        }
    }
    let mut w = store(target).write();
    *w = parsed;
    Ok(())
}

pub fn rules_save(path: &str, rules: RulesConfig) -> Result<(), String> {
    rules_save_for(Target::Weixin, path, rules)
}

/// per-target 保存 (阶段3 UI 双卡片接线用)
pub fn rules_save_for(target: Target, path: &str, rules: RulesConfig) -> Result<(), String> {
    let data = serde_json::to_string_pretty(&rules).map_err(|e| format!("serialize: {}", e))?;
    std::fs::write(path, data).map_err(|e| format!("write: {}", e))?;
    let mut w = store(target).write();
    *w = rules;
    Ok(())
}

/// 前端 GET 时读全局 (个微)
pub fn rules_get() -> RulesConfig {
    rules_get_for(Target::Weixin)
}

/// per-target 读 (阶段3 UI 双卡片接线用)
pub fn rules_get_for(target: Target) -> RulesConfig {
    store(target).read().clone()
}

/// 检查 user_text 是否命中关键词规则, 返回 Some(fixed_reply) / None
/// 老板 8/30 18:59 P0: 命中即跳过 LLM 直接返回 fixed_reply (节省 token, WePulse 同款设计)
pub fn check_keyword_match(user_text: &str) -> Option<String> {
    check_keyword_match_for(Target::Weixin, user_text)
}

/// per-target 关键词命中 (阶段2c 分流后 reply_pipeline 按消息来源线调用)
pub fn check_keyword_match_for(target: Target, user_text: &str) -> Option<String> {
    let r = store(target).read();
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
                "[rules] 关键词命中({}): '{}' → '{}' (跳过 LLM)",
                target.key(),
                entry.kw,
                entry.reply
            ));
            return Some(entry.reply.clone());
        }
    }
    None
}

/// 检查严格白名单模式: 如果开启且白名单为空, 一律不回复
pub fn is_strict_whitelist_mode() -> bool {
    is_strict_whitelist_mode_for(Target::Weixin)
}

/// per-target 白名单开关 (老板 11-30 裁决①: 个微 true / 企微 false 各管各的档案)
pub fn is_strict_whitelist_mode_for(target: Target) -> bool {
    store(target).read().strict_whitelist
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
    is_in_time_window_for(Target::Weixin)
}

/// per-target 时段闸 (各线档案独立 time_window)
pub fn is_in_time_window_for(target: Target) -> bool {
    let r = store(target).read();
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
    fn per_target_defaults_follow_boss_ruling() {
        // 老板 11-30 裁决①: 个微 strict=true / 企微 strict=false 两套出厂默认
        assert!(RulesConfig::default_for(Target::Weixin).strict_whitelist);
        assert!(!RulesConfig::default_for(Target::WeCom).strict_whitelist);
        // 两线都视为已迁移 (企微无历史脏值; 个微新装也免归一)
        assert!(RulesConfig::default_for(Target::WeCom).whitelist_migrated);
    }

    #[test]
    fn stores_are_isolated_per_target() {
        // 双档案互不串: 改企微不影响个微, 反之亦然。
        // ⚠ 用非破坏性读-改-还原 (全局 static 跨测试共享, 不得留残留)。
        let wx_before = rules_get_for(Target::Weixin);
        let wc_before = rules_get_for(Target::WeCom);
        let mut flipped = wc_before.clone();
        flipped.strict_whitelist = !flipped.strict_whitelist;
        // 断言值先取: RulesConfig 非 Copy, 下一行 flipped 即被 move 进 store。
        // (cargo check --lib 不编 #[cfg(test)] → 借用顺序错误只在跑测试时暴露)
        let expect_wc = flipped.strict_whitelist;
        // 只写内存档案, 不碰磁盘 (save_for 会写文件 → 这里直接走 store 锁)
        *store(Target::WeCom).write() = flipped;
        assert_eq!(is_strict_whitelist_mode_for(Target::WeCom), expect_wc);
        assert_eq!(is_strict_whitelist_mode_for(Target::Weixin), wx_before.strict_whitelist,
            "个微档案不得被企微写入扰动");
        // 还原
        *store(Target::WeCom).write() = wc_before;
    }

    #[test]
    fn wecom_load_skips_migration_flip() {
        // 迁移安全网只属个微: 企微档案里 strict=false + migrated=false (模拟手改文件)
        // 不得被归一翻成 true (那是老板裁决①的产品默认, 不是历史脏值)。
        let dir = std::env::temp_dir().join(format!("weike_rules_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("rules_wecom.json");
        std::fs::write(&f, r#"{"strict_whitelist":false,"whitelist_migrated":false}"#).unwrap();
        rules_load_for(Target::WeCom, f.to_string_lossy().as_ref()).unwrap();
        assert!(!is_strict_whitelist_mode_for(Target::WeCom), "企微线不得触发迁移归一");
        // 个微同内容必须触发归一 (对照)
        let fw = dir.join("rules.json");
        std::fs::write(&fw, r#"{"strict_whitelist":false,"whitelist_migrated":false}"#).unwrap();
        rules_load_for(Target::Weixin, fw.to_string_lossy().as_ref()).unwrap();
        assert!(is_strict_whitelist_mode_for(Target::Weixin), "个微线迁移安全网照常生效");
        // 还原个微内存档案 (防污染其它测试) + 清临时目录
        *store(Target::Weixin).write() = RulesConfig::default();
        let _ = std::fs::remove_dir_all(&dir);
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