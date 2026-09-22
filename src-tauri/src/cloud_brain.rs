// cloud_brain.rs — 决策大脑上云 (老板 2026/9/20 拍板 "1,2,3都上云。执行。")
//
// 三条通道 (服务端 = wechatbot-ai /ai-proxy/api/brain/*, 见 cloud-brain/brain.js):
//   ① BrainConfig  拟人参数/策略下发 (reply_pace 节拍 / emoji 开放比 / 寒暄词表 / decide 开关)
//                  —— 客户端内嵌**等值默认**, 拉不到云端时行为与 5.9.18 完全一致 (零漂移)
//   ② Corpus       出厂语料下发 (行业包/base_common + 内置人设预设) — 5.9.19 起安装包
//                  不再携带 (build_installer 新闸); 本地只存 DPAPI 加密缓存
//                  (data/brain_cache/*.dpapi, 复用 auth.rs 的 CryptProtectData 通道)
//   ③ decide       云端决策: 客户端上报"看到什么"(原始消息+本地渲染块+素材清单+上下文),
//                  服务端组装完整提示词 (模板只存在于服务端) → 调 LLM → 回"怎么回"
//                  失败 → 调用方 fallthrough 到本地组装链 (100% 必回铁律不受影响)
//
// 鉴权: 全部走现有 JWT (AUTH_CLIENT.with_token_retry, 401/403 自动重登重试一次);
// 计费/到期硬停由服务端 brain 路由与 /api/ai/chat 同口径处理 (402 → 本地停发闸)。
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

// ============ ① BrainConfig (默认值 = 5.9.18 硬编码常量, 逐项对齐) ============

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TimingCfg {
    #[serde(default = "d_fast_base")]
    pub fast_base_ms: u64,
    #[serde(default = "d_fast_per_char")]
    pub fast_per_char_ms: u64,
    #[serde(default = "d_natural_base")]
    pub natural_base_ms: u64,
    #[serde(default = "d_natural_per_char")]
    pub natural_per_char_ms: u64,
    #[serde(default = "d_cap")]
    pub cap_ms: u64,
    #[serde(default = "d_jitter")]
    pub jitter_pct_max: u64,
    #[serde(default = "d_gap_min")]
    pub bubble_gap_min_ms: u64,
    #[serde(default = "d_gap_max")]
    pub bubble_gap_max_ms: u64,
}
// 手写 Default (derive(Default) 会给 u64 零值, 与 serde 缺省函数脱钩 — 实测抓过)
impl Default for TimingCfg {
    fn default() -> Self {
        Self {
            fast_base_ms: d_fast_base(),
            fast_per_char_ms: d_fast_per_char(),
            natural_base_ms: d_natural_base(),
            natural_per_char_ms: d_natural_per_char(),
            cap_ms: d_cap(),
            jitter_pct_max: d_jitter(),
            bubble_gap_min_ms: d_gap_min(),
            bubble_gap_max_ms: d_gap_max(),
        }
    }
}
fn d_fast_base() -> u64 { 1000 }
fn d_fast_per_char() -> u64 { 80 }
fn d_natural_base() -> u64 { 2000 }
fn d_natural_per_char() -> u64 { 150 }
fn d_cap() -> u64 { 15_000 }
fn d_jitter() -> u64 { 40 }
fn d_gap_min() -> u64 { 1500 }
fn d_gap_max() -> u64 { 3000 }

impl TimingCfg {
    /// (base, per_char) by pace — 与 reply_pace.rs 硬编码一一对应
    pub fn pace_params(&self, pace: &str) -> (u64, u64) {
        if pace == "fast" {
            (self.fast_base_ms, self.fast_per_char_ms)
        } else {
            (self.natural_base_ms, self.natural_per_char_ms)
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EmojiCfg {
    #[serde(default = "d_emoji_num")]
    pub open_num: u64,
    #[serde(default = "d_emoji_den")]
    pub open_den: u64,
}
impl Default for EmojiCfg {
    fn default() -> Self {
        Self { open_num: d_emoji_num(), open_den: d_emoji_den() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SmalltalkCfg {
    #[serde(default = "d_st_len")]
    pub max_len: usize,
    #[serde(default = "d_st_words")]
    pub words: Vec<String>,
}
impl Default for SmalltalkCfg {
    fn default() -> Self {
        Self { max_len: d_st_len(), words: d_st_words() }
    }
}
fn d_emoji_num() -> u64 { 3 }
fn d_emoji_den() -> u64 { 10 }

fn d_st_len() -> usize { 6 }
fn d_st_words() -> Vec<String> {
    [
        "在吗", "在么", "在吗在", "有人吗", "有人在吗", "你好", "您好", "哈喽", "嗨",
        "早上好", "晚上好", "中午好", "谢谢", "谢了", "感谢", "好的", "好滴", "好哒",
        "收到", "嗯", "嗯嗯", "哦", "噢", "行", "ok", "辛苦了", "麻烦你了", "晚安",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DecideCfg {
    #[serde(default = "d_decide_on")]
    pub enabled: bool,
    #[serde(default = "d_decide_timeout")]
    pub timeout_ms: u64,
    #[serde(default = "d_refresh")]
    pub refresh_minutes: u64,
}
impl Default for DecideCfg {
    fn default() -> Self {
        Self { enabled: d_decide_on(), timeout_ms: d_decide_timeout(), refresh_minutes: d_refresh() }
    }
}
fn d_decide_on() -> bool { true }
fn d_decide_timeout() -> u64 { 30_000 }
fn d_refresh() -> u64 { 60 }

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BrainConfig {
    pub version: u64,
    pub timing: TimingCfg,
    pub emoji: EmojiCfg,
    pub smalltalk: SmalltalkCfg,
    pub decide: DecideCfg,
}

static CONFIG: once_cell::sync::Lazy<RwLock<Option<BrainConfig>>> =
    once_cell::sync::Lazy::new(|| RwLock::new(None));

/// 当前生效配置 (云端未拉到 = 等值默认, 行为与旧版一致)
pub fn config() -> BrainConfig {
    CONFIG.read().clone().unwrap_or_default()
}

// ============ ② Corpus (出厂语料 + 内置人设预设) ============

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CorpusData {
    pub version: u64,
    #[serde(default)]
    pub persona: CorpusPersona,
    #[serde(default)]
    pub packs: std::collections::BTreeMap<String, crate::kb_pack::IndustryPackFile>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CorpusPersona {
    #[serde(default)]
    pub active_hint: String,
    #[serde(default)]
    pub presets: Vec<crate::ai::PersonaPreset>,
}

static CORPUS: once_cell::sync::Lazy<RwLock<Option<Arc<CorpusData>>>> =
    once_cell::sync::Lazy::new(|| RwLock::new(None));

pub fn corpus_version() -> Option<u64> {
    CORPUS.read().as_ref().map(|c| c.version)
}

/// 按键取语料包 (key = 文件名去 .json, 如 "base_common" / "industry_b2b")
pub fn corpus_pack(key: &str) -> Option<crate::kb_pack::IndustryPackFile> {
    CORPUS.read().as_ref().and_then(|c| c.packs.get(key).cloned())
}

/// 全部语料包 (key, pack) — kb_pack list_available 用
pub fn corpus_packs_all() -> Vec<(String, crate::kb_pack::IndustryPackFile)> {
    CORPUS
        .read()
        .as_ref()
        .map(|c| c.packs.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

// ============ DPAPI 加密缓存 (data/brain_cache/) ============

fn cache_dir() -> std::path::PathBuf {
    crate::screenshot::data_path("brain_cache")
}

fn cache_write(name: &str, json: &str) {
    let dir = cache_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let protected = crate::auth::dpapi_protect(json);
    let _ = std::fs::write(dir.join(name), protected);
}

fn cache_read(name: &str) -> Option<String> {
    let p = cache_dir().join(name);
    let raw = std::fs::read_to_string(p).ok()?;
    let plain = crate::auth::dpapi_unprotect(&raw);
    if plain.is_empty() || plain == raw && raw.starts_with("dpapi:") {
        return None; // 解密失败 (换机/换 Windows 账号) = 无缓存
    }
    Some(plain)
}

// ============ 拉取与注入 ============

fn fetch_config() -> Result<BrainConfig, String> {
    let endpoint = crate::ai::read_config_endpoint().ok_or("config.json ai.endpoint missing")?;
    let url = format!("{}/api/brain/config", endpoint.trim_end_matches('/'));
    let (status, text) = crate::auth::AUTH_CLIENT.with_token_retry(|token| {
        let resp = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|e| format!("brain http build: {e}"))?
            .get(&url)
            .bearer_auth(token)
            .send()
            .map_err(|e| format!("brain config send: {e}"))?;
        let status = resp.status().as_u16();
        let text = resp.text().map_err(|e| format!("brain config read: {e}"))?;
        Ok((status, text))
    })?;
    if status != 200 {
        return Err(format!("brain config HTTP {status}"));
    }
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("brain config parse: {e}"))?;
    if v.get("success").and_then(|s| s.as_bool()) != Some(true) {
        return Err("brain config success=false".into());
    }
    let cfg: BrainConfig = serde_json::from_value(v).map_err(|e| format!("brain config shape: {e}"))?;
    Ok(cfg)
}

fn fetch_corpus() -> Result<CorpusData, String> {
    let endpoint = crate::ai::read_config_endpoint().ok_or("config.json ai.endpoint missing")?;
    let want = corpus_version().map(|v| v.to_string()).unwrap_or_default();
    let url = if want.is_empty() {
        format!("{}/api/brain/corpus", endpoint.trim_end_matches('/'))
    } else {
        format!("{}/api/brain/corpus?v={}", endpoint.trim_end_matches('/'), want)
    };
    let (status, text) = crate::auth::AUTH_CLIENT.with_token_retry(|token| {
        let resp = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| format!("brain http build: {e}"))?
            .get(&url)
            .bearer_auth(token)
            .send()
            .map_err(|e| format!("brain corpus send: {e}"))?;
        let status = resp.status().as_u16();
        let text = resp.text().map_err(|e| format!("brain corpus read: {e}"))?;
        Ok((status, text))
    })?;
    if status != 200 {
        return Err(format!("brain corpus HTTP {status}"));
    }
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("brain corpus parse: {e}"))?;
    if v.get("success").and_then(|s| s.as_bool()) != Some(true) {
        return Err("brain corpus success=false".into());
    }
    if v.get("unchanged").and_then(|u| u.as_bool()) == Some(true) {
        return Err("unchanged".into()); // 调用方忽略此错 (版本没变)
    }
    let data: CorpusData = serde_json::from_value(v).map_err(|e| format!("brain corpus shape: {e}"))?;
    Ok(data)
}

/// 语料注入 (策略: **落盘 data/packs/ + 复用现有加载机制** —
/// 安装包不再携带出厂语料 (build_installer 新闸), 云端语料成为 packs 文件的唯一更新源;
/// 方案卡/条目编辑/persona 预载全部走既有代码路, 零平行实现)
fn apply_corpus(c: &CorpusData) {
    // ① 内置人设预设 (出厂定稿跟进通道, 替代旧 include_str 编译期内嵌)
    for p in &c.persona.presets {
        if let Err(e) = crate::kb_pack::upsert_persona_if_changed(p) {
            crate::runtime_log::warn(&format!("[brain] 人设预设 {} 注入失败: {}", p.id, e));
        }
    }
    // ② 语料包落盘 (内容没变不写, 防每小时 mtime 抖动)
    let mut n = 0usize;
    for (key, pack) in &c.packs {
        match crate::kb_pack::ingest_cloud_pack_file(key, pack) {
            Ok(true) => n += 1,
            Ok(false) => {}
            Err(e) => crate::runtime_log::warn(&format!("[brain] 语料包 {} 落盘失败: {}", key, e)),
        }
    }
    // ③ 重载 statics (base 常驻 + 当前激活行业包)
    crate::kb_pack::reload_from_dir();
    crate::runtime_log::warn(&format!(
        "[brain] 语料 v{} 已应用: 更新 {} / 共 {} 包, 人设预设 {}",
        c.version,
        n,
        c.packs.len(),
        c.persona.presets.len()
    ));
}

/// 启动挂钩 (lib.rs setup, 在 kb_pack::boot 之后):
///   先吃 DPAPI 缓存 (秒级可用, 断网也有出厂语料), 再后台按分钟级刷新云端。
pub fn init() {
    // ① 缓存即时回放 (不网络等待)
    if let Some(json) = cache_read("config.dpapi") {
        if let Ok(c) = serde_json::from_str::<BrainConfig>(&json) {
            *CONFIG.write() = Some(c);
        }
    }
    if let Some(json) = cache_read("corpus.dpapi") {
        if let Ok(c) = serde_json::from_str::<CorpusData>(&json) {
            apply_corpus(&c);
            *CORPUS.write() = Some(Arc::new(c));
        }
    }
    // ② 后台刷新线程
    let spawned = std::thread::Builder::new().name("cloud-brain".into()).spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_secs(10));
        let logged = crate::auth::AUTH_CLIENT.ensure_token().is_ok();
        let mut refreshed = false;
        if logged {
            match fetch_config() {
                Ok(c) => {
                    let json = serde_json::to_string(&c).unwrap_or_default();
                    cache_write("config.dpapi", &json);
                    *CONFIG.write() = Some(c);
                    refreshed = true;
                }
                Err(e) => crate::runtime_log::info(&format!("[brain] 配置拉取: {e}")),
            }
            match fetch_corpus() {
                Ok(c) => {
                    let json = serde_json::to_string(&c).unwrap_or_default();
                    cache_write("corpus.dpapi", &json);
                    apply_corpus(&c);
                    *CORPUS.write() = Some(Arc::new(c));
                    refreshed = true;
                }
                Err(e) if e == "unchanged" => {
                    refreshed = true; // 版本没变, 算成功 (下轮再查)
                }
                Err(e) => crate::runtime_log::info(&format!("[brain] 语料拉取: {e}")),
            }
        }
        let mins = if logged && refreshed {
            config().decide.refresh_minutes.clamp(10, 1440)
        } else if logged {
            10 // 拉取失败 10 分钟后重试
        } else {
            3 // 未登录 3 分钟后再探 (登录后立即补拉)
        };
        std::thread::sleep(std::time::Duration::from_secs(mins * 60));
    });
    if spawned.is_err() {
        crate::runtime_log::err("[brain] 后台刷新线程启动失败 (语料用缓存/出厂默认)");
    }
}

// ============ ③ 云端决策 ============

/// 云端决策是否启用 (配置开关 + 已激活; 未激活走 ai_call_media 的兜底闸, 不重复处理)
pub fn decide_enabled() -> bool {
    config().decide.enabled && crate::auth::license_active_cached()
}

#[derive(Clone, Debug, Serialize)]
pub struct DecideIdentity {
    #[serde(default)]
    pub nickname: String,
    #[serde(default)]
    pub gender: String,
    #[serde(default)]
    pub birthday: String,
    #[serde(default)]
    pub hometown: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct DecideMedia {
    pub filename: String,
    #[serde(rename = "desc")]
    pub desc: String,
    pub path: String,
    /// "image" | 其它=文件
    pub kind: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct DecideHistoryMsg {
    pub role: String,
    pub content: String,
}

/// 云端决策请求: 客户端本地数据渲染块 + 元信息; 提示词模板全在服务端
#[derive(Clone, Debug, Default, Serialize)]
pub struct DecideRequest {
    pub chat_id: String,
    /// 当轮客户消息 (多行合并后的原始文本)
    pub user_text: String,
    /// build_prompt_v2 产出的 user 段 (消息+KB块+近况+RAG+时间+天气, 客户端本地数据渲染)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub user_prompt_core: String,
    /// pipeline 级追加块 (模糊消息 hint / 语音口语 hint / 快递轨迹)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub user_extra_tail: String,
    /// 出厂人设引用 (客户端不持有出厂人设文本时用; 服务端从语料库解析)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub persona_builtin: Option<String>,
    /// 商家自定义人设文本 (含身份块; 出厂人设走 persona_builtin 时此字段留空)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub persona_text: String,
    /// 人设身份 4 字段 (出厂人设时由服务端渲染身份块)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<DecideIdentity>,
    /// 客户长期画像 (已按台账办结话题净化)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_ai: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_user: Option<String>,
    /// 客户手头的事 (进行中且未冷却)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ledger_topics: Vec<String>,
    /// 方案B (老板 9/22 拍板"上"): 该联系人最近 ≤3 条我方回复 (每条 ≤100 字, 已剥标记)。
    ///   服务端据此注入"你最近回过的话→必须换说法"块, 防"同题同答"。空 = 旧客户端, 不注入。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent_replies: Vec<String>,
    /// 表情教学块 (客户端按会话哈希闸渲染, 空串=不注入)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub emoji_block: String,
    /// 发送资料库清单 (服务端渲染发送规则 + 幻觉标记剥除; 客户端 is_sendable_ref 仍是最终闸)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<DecideMedia>,
    /// 近期上下文 (CONTEXT 出口洗白后, ≤20 条)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<DecideHistoryMsg>,
    /// 气泡截图 base64 (看图直答)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct DecideReply {
    pub text: String,
    #[serde(default)]
    pub media_refs: Vec<String>,
    #[serde(default)]
    pub usage: Option<DecideUsage>,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct DecideUsage {
    #[serde(default)]
    pub prompt_tokens: u64,
    #[serde(default)]
    pub completion_tokens: u64,
}

/// 云端决策 (调用方: reply_pipeline call_llm 隔离线程内; 失败 → fallthrough 本地链)
pub fn decide(req: &DecideRequest) -> Result<DecideReply, String> {
    let endpoint = crate::ai::read_config_endpoint().ok_or("config.json ai.endpoint missing")?;
    let url = format!("{}/api/brain/decide", endpoint.trim_end_matches('/'));
    // 终审 9/22: 客户端硬上限 20s。此前可被云端配置推到 44s, 而 decide+本地链共享 45s
    // 总预算 — 云端挂起时本地链只剩 1~15s 被饿成模板句。云端故障时本地链必须有余量作答。
    let timeout_ms = config().decide.timeout_ms.clamp(10_000, 20_000);
    let body = serde_json::to_string(req).map_err(|e| format!("brain decide serialize: {e}"))?;
    let (status, text) = crate::auth::AUTH_CLIENT.with_token_retry(|token| {
        let resp = reqwest::blocking::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(8))
            .timeout(std::time::Duration::from_millis(timeout_ms))
            .build()
            .map_err(|e| format!("brain http build: {e}"))?
            .post(&url)
            .bearer_auth(token)
            .header("Content-Type", "application/json")
            .body(body.clone())
            .send()
            .map_err(|e| format!("brain decide send: {e}"))?;
        let status = resp.status().as_u16();
        let text = resp.text().map_err(|e| format!("brain decide read: {e}"))?;
        Ok((status, text))
    })?;
    // 402 = 到期硬停 (与 ai.rs 同口径): 本地停发闸落位, 返回 Err → 调用方走本地兜底
    if status == 402 {
        crate::limits::set_license_inactive("license_expired");
        return Err("brain decide: license_expired".into());
    }
    if status != 200 {
        let msg = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(|s| s.to_string()))
            .unwrap_or_default();
        return Err(format!("brain decide HTTP {status}: {msg}"));
    }
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("brain decide parse: {e}"))?;
    if v.get("success").and_then(|s| s.as_bool()) != Some(true) {
        return Err("brain decide success=false".into());
    }
    let reply: DecideReply = serde_json::from_value(v).map_err(|e| format!("brain decide shape: {e}"))?;
    Ok(reply)
}

// ============ 单测 ============

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_defaults_equal_legacy_constants() {
        // 大脑上云铁律: 云端没拉到配置时, 行为必须与 5.9.18 硬编码完全一致
        let c = BrainConfig::default();
        assert_eq!(c.timing.pace_params("fast"), (1000, 80));
        assert_eq!(c.timing.pace_params("natural"), (2000, 150));
        assert_eq!(c.timing.cap_ms, 15_000);
        assert_eq!(c.timing.jitter_pct_max, 40);
        assert_eq!(c.timing.bubble_gap_min_ms, 1500);
        assert_eq!(c.timing.bubble_gap_max_ms, 3000);
        assert_eq!(c.emoji.open_num, 3);
        assert_eq!(c.emoji.open_den, 10);
        assert_eq!(c.smalltalk.max_len, 6);
        assert_eq!(c.smalltalk.words.len(), 28);
        assert!(c.smalltalk.words.iter().any(|w| w == "在吗"));
        assert!(c.decide.enabled);
        assert_eq!(c.decide.timeout_ms, 30_000);
        assert_eq!(c.decide.refresh_minutes, 60);
    }

    #[test]
    fn test_config_parses_partial_server_payload() {
        // 服务端只回部分字段 → 缺失字段落默认 (向后兼容, 服务端加字段客户端不炸)
        let raw = serde_json::json!({
            "success": true, "version": 2,
            "timing": { "fast_base_ms": 900 },
            "emoji": { "open_num": 2 },
            "smalltalk": { "words": ["在吗", "你好"] },
            "decide": { "enabled": false }
        });
        let c: BrainConfig = serde_json::from_value(raw).unwrap();
        assert_eq!(c.version, 2);
        assert_eq!(c.timing.fast_base_ms, 900);
        assert_eq!(c.timing.fast_per_char_ms, 80, "缺失字段必须落默认");
        assert_eq!(c.emoji.open_num, 2);
        assert_eq!(c.emoji.open_den, 10);
        assert_eq!(c.smalltalk.words.len(), 2);
        assert_eq!(c.smalltalk.max_len, 6);
        assert!(!c.decide.enabled);
    }

    #[test]
    fn test_decide_request_serializes_compact() {
        // skip_serializing_if: 空块不出网 (省流量 + 服务端模板注入路径单一)
        let req = DecideRequest {
            chat_id: "wechat:张三".into(),
            user_text: "在吗".into(),
            ..Default::default()
        };
        let s = serde_json::to_string(&req).unwrap();
        assert!(s.contains("user_text"));
        assert!(!s.contains("user_prompt_core"), "空 core 不应序列化: {s}");
        assert!(!s.contains("history"), "空 history 不应序列化: {s}");
        assert!(!s.contains("persona_builtin"));
        assert!(!s.contains("recent_replies"), "空 recent_replies 不应序列化 (旧客户端兼容口径): {s}");
    }

    #[test]
    fn test_decide_request_recent_replies_serializes() {
        // 方案B (老板 9/22 "上"): 有值时必须出网, 服务端据此注入"别重复说法"块
        let req = DecideRequest {
            chat_id: "wechat:张三".into(),
            user_text: "多少钱".into(),
            recent_replies: vec!["智能灯泡15元一个，满50包邮".into()],
            ..Default::default()
        };
        let s = serde_json::to_string(&req).unwrap();
        assert!(s.contains("recent_replies"), "有值必须序列化: {s}");
        assert!(s.contains("智能灯泡15元一个"), "回复原文必须原样上报: {s}");
    }

    #[test]
    fn test_corpus_shape_parses() {
        let raw = serde_json::json!({
            "success": true, "version": 1,
            "persona": { "active_hint": "microai_sales", "presets": [ {
                "id": "microai_sales", "name": "销售顾问", "system_prompt": "你是销售顾问",
                "is_builtin": true } ] },
            "packs": { "base_common": {
                "pack_version": 1, "industry": "common", "name": "通用基础方案",
                "entries": [ { "q": "价格", "a": "398", "keywords": ["多少钱"] } ] } }
        });
        let c: CorpusData = serde_json::from_value(raw).unwrap();
        assert_eq!(c.version, 1);
        assert_eq!(c.persona.presets.len(), 1);
        assert_eq!(c.persona.presets[0].id, "microai_sales");
        assert_eq!(c.packs.len(), 1);
        assert_eq!(c.packs["base_common"].entries.len(), 1);
    }

    #[test]
    fn test_decide_reply_parses_live_server_payload() {
        // 用生产服务器真实返回字节 (2026-09-21 selftest 场景6 curl 捕获) 钉死解析契约:
        // 客户端必须原样拿到 text (含尾部素材标记行, watcher 靠它走末闸) + media_refs + usage。
        let raw = r#"{"success":true,"text":"好嘞 这就给您发\n[SEND_FILE:data/media_send/产品报价单.txt]","media_refs":["data/media_send/产品报价单.txt"],"usage":{"completion_tokens":20,"prompt_tokens":1021,"prompt_tokens_details":{"cached_tokens":0,"text_tokens":1021},"total_tokens":1041},"model":"qwen3.8-flash"}"#;
        let v: serde_json::Value = serde_json::from_str(raw).unwrap();
        assert_eq!(v.get("success").and_then(|s| s.as_bool()), Some(true));
        let reply: DecideReply = serde_json::from_value(v).unwrap();
        assert!(reply.text.contains("好嘞 这就给您发"));
        assert!(reply.text.ends_with("[SEND_FILE:data/media_send/产品报价单.txt]"), "标记必须留在 text 尾部 (watcher 发送依据): {}", reply.text);
        assert_eq!(reply.media_refs.len(), 1);
        assert_eq!(reply.media_refs[0], "data/media_send/产品报价单.txt");
        let u = reply.usage.unwrap();
        assert_eq!(u.prompt_tokens, 1021);
        assert_eq!(u.completion_tokens, 20);
    }

    #[test]
    fn test_decide_reply_tolerates_missing_usage() {
        // 服务端 usage 缺失/为 null 时不得解析失败 (失败会误降级本地链)
        let raw = serde_json::json!({"success": true, "text": "在的", "media_refs": [], "usage": null});
        let reply: DecideReply = serde_json::from_value(raw).unwrap();
        assert_eq!(reply.text, "在的");
        assert!(reply.usage.is_none());
    }
}
