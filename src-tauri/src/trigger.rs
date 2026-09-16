// trigger.rs - v5.4 老板 P5 拍板 (隐藏 "audio" 字眼, 核心机密)
// 保留 Rust 现有事件驱动触发器 (v5.2.3 老板 8/25 14:07+ 拍 A: 事件驱动)
// 旧版 alpha9 用 FileSystemWatcher 监听 incremental.material mtime,
// 本模块作为占位 + 未来兼容 FileSystemWatcher 二选一路径
//
// 对标旧版 (alpha9 production-ready WechatTrigger.cs):
//   - 老板 8/14 18:20+ 拍板: 文本行级 dedup 避免重复回复
//   - 老板 8/15 12:09+ 拍板: 手动 TriggerNowAsync 绕过 FSW
//   - 当前 Rust 版用 event_trigger + event_source 已实现相同语义

/// 标记 trigger 模式 (跟老板拍板选项一一对应)
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
pub enum TriggerMode {
    /// Rust 当前主路径 - 事件驱动峰值 (event_source)
    MessagePeak,
    /// 旧版 alpha9 主路径 - FileSystemWatcher 监听 incremental.material mtime (暂未实现, Phase 1 占位)
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    FileSystemWatcher,
}

/// 当前模式: 事件驱动 (老板 8/25 02:35+ 拍板)
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
pub const MODE: TriggerMode = TriggerMode::MessagePeak;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_mode_is_message_peak() {
        // 老板 8/25 02:35+ 拍板: 保留事件驱动触发器
        assert_eq!(MODE, TriggerMode::MessagePeak);
    }
}