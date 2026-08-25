// trigger.rs - v5.2 Phase 1
// 老板 8/25 02:35+ 拍 A1: 保留 Rust 现有 audio fire (WASAPI 峰值触发)
// 旧版 alpha9 用 FileSystemWatcher 监听 incremental.material mtime,
// Rust 版走 audio 峰值事件 (audio.rs peak_callback → main_loop::start_loop rx)
// 本模块作为 A1 选型标记 + 未来兼容 FileSystemWatcher 二选一路径的占位
//
// 对标旧版 (alpha9 production-ready WechatTrigger.cs):
//   - 老板 8/14 18:20+ 拍板: 文本行级 dedup 避免重复回复
//   - 老板 8/15 12:09+ 拍板: 手动 TriggerNowAsync 绕过 FSW
//   - 当前 Rust 版用 audio.rs 已实现相同语义, 故不重复实现

/// 标记 trigger 模式 (跟老板拍板选项一一对应)
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TriggerMode {
    /// Rust 当前主路径 - WASAPI 音频峰值 (audio.rs peak_callback)
    AudioPeak,
    /// 旧版 alpha9 主路径 - FileSystemWatcher 监听 incremental.material mtime (暂未实现, Phase 1 占位)
    FileSystemWatcher,
}

/// 当前模式: A1 (老板 8/25 02:35+ 拍板)
pub const MODE: TriggerMode = TriggerMode::AudioPeak;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_mode_is_audio_peak() {
        // 老板 8/25 02:35+ 拍 A1: 保留 audio fire
        assert_eq!(MODE, TriggerMode::AudioPeak);
    }
}