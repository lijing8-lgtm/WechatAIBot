// settings.rs — 进程级行为开关 (v5.9.25, 老板 9/22 深夜拍板"自动发送的开关补上")
//
// 教训入档: 5.9.21 撤掉的"自动发送"开关是纯前端装饰 (state 不连后端不落盘, AI 一直自动发),
//   假开关比没开关更坏 (老板以为关了能逐条过目, 实际照发) → 本模块只做"真的":
//   每个开关都有 ①进程内权威状态 (AtomicBool, watcher 发送路径直读) ②config.json 持久化
//   ③启动 Lazy 恢复。三样缺一个就是假开关。
use once_cell::sync::Lazy;
use std::sync::atomic::{AtomicBool, Ordering};

/// 自动发送 (默认 true = 老客户零感知)。false = 人工审核模式:
///   AI 把回复打进微信输入框但**不按回车**, 配桌面通知提醒店主过目后亲手发送。
///   边界 (拍板时上报, 老板认可): 素材轮/语音轮仍自动发 (文件通道/语音链不经过输入框回车,
///   无法"等人看一眼"); 新回复到来时旧草稿被覆盖 (只清我们登记过的框, 见 watcher 侧)。
static AUTO_SEND: Lazy<AtomicBool> = Lazy::new(|| {
    // 启动从 config.json 恢复 (reply_pace PACE 同款模式; 缺字段 = 默认 true)
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).unwrap_or_default();
    let on = serde_json::from_str::<serde_json::Value>(&s)
        .ok()
        .and_then(|v| v.get("auto_send").and_then(|x| x.as_bool()))
        .unwrap_or(true);
    AtomicBool::new(on)
});

pub fn auto_send() -> bool {
    AUTO_SEND.load(Ordering::Relaxed)
}

/// 仅内存置位; 落盘由 lib.rs set_auto_send 命令负责 (读-改-写失败即中止, 同 set_reply_pace)
pub fn set_auto_send(on: bool) {
    AUTO_SEND.store(on, Ordering::Relaxed);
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
        let before = auto_send();
        set_auto_send(false);
        assert!(!auto_send());
        set_auto_send(true);
        assert!(auto_send());
        set_auto_send(before);
    }
}
