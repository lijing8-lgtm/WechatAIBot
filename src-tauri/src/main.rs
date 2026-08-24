// 24h WechatAIBot-Rust - Tauri 2.0 entry point
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    wechat_ai_bot_lib::run();
}
