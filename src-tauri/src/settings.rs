// settings.rs — 进程级行为开关 (v5.9.25, 老板 9/22 深夜拍板"自动发送的开关补上")
//
// 教训入档: 5.9.21 撤掉的"自动发送"开关是纯前端装饰 (state 不连后端不落盘, AI 一直自动发),
//   假开关比没开关更坏 (老板以为关了能逐条过目, 实际照发) → 本模块只做"真的":
//   每个开关都有 ①进程内权威状态 (AtomicU8/AtomicBool, watcher/pipeline 直读) ②config.json 持久化
//   ③启动 Lazy 恢复。三样缺一个就是假开关。
use once_cell::sync::Lazy;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// 接待模式 (v5.9.84 老板拍板 3 档模式选择器, 替换原隐晦的"自动发送 开/关"):
///   - FullAuto ("full_auto"): 全托管 — AI 自动发送; 即使遇到 [NEED_BOSS]/安抚句也不停答让位/弹窗
///                             (仍剥离标记防穿帮, 仍保留双线 AI 互聊熔断防烧额度)
///   - Collab   ("collab", 默认): 人机协作 — AI 自动发送; 遇退赔/投诉/拿不准停答 3 分钟并弹窗通知老板
///   - Draft    ("draft"):    人工草稿 — 回复打进微信输入框**不按回车**, 通知店主过目后亲手发送
///                             (边界不变: 素材轮/语音轮仍自动发; 多气泡拆条合并成多行一次过目)
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ReplyMode {
    FullAuto = 0,
    Collab = 1,
    Draft = 2,
}

impl ReplyMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ReplyMode::FullAuto => "full_auto",
            ReplyMode::Collab => "collab",
            ReplyMode::Draft => "draft",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim() {
            "full_auto" => Some(ReplyMode::FullAuto),
            "collab" => Some(ReplyMode::Collab),
            "draft" => Some(ReplyMode::Draft),
            _ => None,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            0 => ReplyMode::FullAuto,
            2 => ReplyMode::Draft,
            _ => ReplyMode::Collab,
        }
    }
}

/// 从 config.json 恢复接待模式 (纯函数, 方便单测钉死老版本兼容迁移):
///   1. 优先认新字段 `reply_mode` ("full_auto" / "collab" / "draft")
///   2. 无有效 `reply_mode` 时回退旧字段 `auto_send`: false → Draft, true/缺失 → Collab (老客户零感知)
pub fn parse_reply_mode_from_json(v: &serde_json::Value) -> ReplyMode {
    if let Some(m) = v
        .get("reply_mode")
        .and_then(|x| x.as_str())
        .and_then(ReplyMode::from_str)
    {
        return m;
    }
    match v.get("auto_send").and_then(|x| x.as_bool()) {
        Some(false) => ReplyMode::Draft,
        _ => ReplyMode::Collab,
    }
}

static REPLY_MODE: Lazy<AtomicU8> = Lazy::new(|| {
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).unwrap_or_default();
    let mode = serde_json::from_str::<serde_json::Value>(&s)
        .ok()
        .map(|v| parse_reply_mode_from_json(&v))
        .unwrap_or(ReplyMode::Collab);
    AtomicU8::new(mode as u8)
});

pub fn reply_mode() -> ReplyMode {
    ReplyMode::from_u8(REPLY_MODE.load(Ordering::Relaxed))
}

/// 仅内存置位; 落盘由 lib.rs set_reply_mode 命令负责 (读-改-写失败即中止, 防清配置)
pub fn set_reply_mode(mode: ReplyMode) {
    REPLY_MODE.store(mode as u8, Ordering::Relaxed);
}

/// 兼容接口: 是否自动按回车发送 (FullAuto/Collab = true, Draft = false)
pub fn auto_send() -> bool {
    reply_mode() != ReplyMode::Draft
}

/// 兼容接口: 仅内存置位; true → Collab, false → Draft
pub fn set_auto_send(on: bool) {
    set_reply_mode(if on { ReplyMode::Collab } else { ReplyMode::Draft });
}

/// 是否允许因 [NEED_BOSS]/安抚句 进入 3 分钟人工停答让位 + 弹窗提醒。
///   FullAuto (全托管) 关闭此人工接管停答; Collab/Draft 开启。
pub fn allow_manual_takeover() -> bool {
    reply_mode() != ReplyMode::FullAuto
}

/// 人工草稿判定纯函数 (单测钉死边界): 仅 Draft 模式且无素材/非语音才进输入框草稿
pub fn manual_stage_for(mode: ReplyMode, has_media: bool, is_voice: bool) -> bool {
    mode == ReplyMode::Draft && !has_media && !is_voice
}

/// 拟人拆条 (12-04 老板拍板「拆条做成开关, 默认关」): false = 一问一答单条直发 (最快);
///   true = 25~90 字回复拆 2 条气泡连发, 更像真人打字。计费不变 — 拆条只是显示层,
///   一次 LLM 调用仍记 1 条 (老板令: 界面必须注明"回答 1 个问题只扣 1 条")。
static SPLIT_BUBBLES: Lazy<AtomicBool> = Lazy::new(|| {
    // 启动从 config.json 恢复 (AUTO_SEND 同款模式; 缺字段 = 默认 false)
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).unwrap_or_default();
    let on = serde_json::from_str::<serde_json::Value>(&s)
        .ok()
        .and_then(|v| v.get("split_bubbles").and_then(|x| x.as_bool()))
        .unwrap_or(false);
    AtomicBool::new(on)
});

pub fn split_bubbles() -> bool {
    SPLIT_BUBBLES.load(Ordering::Relaxed)
}

/// 仅内存置位; 落盘由 lib.rs set_split_bubbles 命令负责 (同 set_auto_send)
pub fn set_split_bubbles(on: bool) {
    SPLIT_BUBBLES.store(on, Ordering::Relaxed);
}

/// 人工审核判定纯函数 (单测钉死边界): 素材轮/语音轮不走草稿通道
pub fn manual_stage(auto_send: bool, has_media: bool, is_voice: bool) -> bool {
    !auto_send && !has_media && !is_voice
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_stage_boundaries() {
        // 只有"关自动发送 + 无素材 + 非语音"才进人工草稿
        assert!(manual_stage(false, false, false));
        // 素材轮: 文件通道无法等回车, 永远自动发 (防"文字说了发而文件躺着"穿帮)
        assert!(!manual_stage(false, true, false));
        // 语音轮: 语音合成发送不走输入框
        assert!(!manual_stage(false, false, true));
        // 开关开: 一切照旧
        assert!(!manual_stage(true, false, false));
        assert!(!manual_stage(true, true, true));
    }

    #[test]
    fn auto_send_flag_roundtrip() {
        // 默认必须 true (老客户升级零感知); 测完必须还原, 避免污染并行用例的全局状态
        let before = reply_mode();
        set_auto_send(false);
        assert!(!auto_send());
        assert_eq!(reply_mode(), ReplyMode::Draft);
        set_auto_send(true);
        assert!(auto_send());
        assert_eq!(reply_mode(), ReplyMode::Collab);
        set_reply_mode(before);
    }

    #[test]
    fn reply_mode_migration_from_config_json() {
        // 新字段优先
        assert_eq!(
            parse_reply_mode_from_json(&serde_json::json!({"reply_mode": "full_auto", "auto_send": false})),
            ReplyMode::FullAuto
        );
        assert_eq!(
            parse_reply_mode_from_json(&serde_json::json!({"reply_mode": "draft", "auto_send": true})),
            ReplyMode::Draft
        );
        assert_eq!(
            parse_reply_mode_from_json(&serde_json::json!({"reply_mode": "collab"})),
            ReplyMode::Collab
        );
        // 老配置无 reply_mode: auto_send=false → Draft, auto_send=true/空 → Collab
        assert_eq!(
            parse_reply_mode_from_json(&serde_json::json!({"auto_send": false})),
            ReplyMode::Draft
        );
        assert_eq!(
            parse_reply_mode_from_json(&serde_json::json!({"auto_send": true})),
            ReplyMode::Collab
        );
        assert_eq!(
            parse_reply_mode_from_json(&serde_json::json!({})),
            ReplyMode::Collab
        );
        // 脏值回退旧 auto_send
        assert_eq!(
            parse_reply_mode_from_json(&serde_json::json!({"reply_mode": "unknown", "auto_send": false})),
            ReplyMode::Draft
        );
    }

    #[test]
    fn reply_mode_behaviors_and_roundtrip() {
        let before = reply_mode();
        set_reply_mode(ReplyMode::FullAuto);
        assert!(auto_send());
        assert!(!allow_manual_takeover());
        assert!(!manual_stage_for(ReplyMode::FullAuto, false, false));

        set_reply_mode(ReplyMode::Collab);
        assert!(auto_send());
        assert!(allow_manual_takeover());
        assert!(!manual_stage_for(ReplyMode::Collab, false, false));

        set_reply_mode(ReplyMode::Draft);
        assert!(!auto_send());
        assert!(allow_manual_takeover());
        assert!(manual_stage_for(ReplyMode::Draft, false, false));
        assert!(!manual_stage_for(ReplyMode::Draft, true, false));
        assert!(!manual_stage_for(ReplyMode::Draft, false, true));

        set_reply_mode(before);
    }
}
