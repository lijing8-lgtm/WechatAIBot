// 24h WechatAIBot-Rust - Tauri 2.0 entry point
// v5.4.4 (老板 8/29 13:01+ 铁令): 黑窗口全程隐藏 (含 debug) — console 窗口显示日志会暴露内部机制
// debug 模式 println/eprintln 不可见, 但 runtime.log 文件日志不受影响 (调试照常用)
#![windows_subsystem = "windows"]

fn main() {
    wechat_ai_bot_lib::run();
}
