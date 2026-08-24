// 4 大需求 #3: 热更新 (老板 8/18 11:00+ 拍板)
// 24h WechatAIBot-Rust - 跟 https version.json 模式一致
// 流程: 拉 https://.../version.json → 跟本地版本比较 → 拉新 EXE → Process.Start
// 24h 简化: HTTP 拉 + 进程启动, 文件落地跳过
use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Debug, Deserialize, Serialize)]
pub struct VersionInfo {
    pub version: String,
    pub url: String,
    #[serde(default)]
    pub changelog: String,
}

pub fn check_update(version_url: &str) -> Result<VersionInfo, String> {
    let body = reqwest::blocking::get(version_url)
        .map_err(|e| format!("HTTP GET: {}", e))?
        .text()
        .map_err(|e| format!("read body: {}", e))?;
    serde_json::from_str(&body).map_err(|e| format!("parse version.json: {}", e))
}

pub fn start_new_version(exe_path: &str) -> Result<(), String> {
    Command::new(exe_path)
        .spawn()
        .map_err(|e| format!("spawn: {}", e))?;
    Ok(())
}
