// 4 大需求 #3: 热更新 (老板 8/18 11:00+ 拍板)
// 24h WechatAIBot-Rust - 跟 https version.json 模式一致
// 流程: 拉 https://.../version.json → 跟本地版本比较 → 拉新 EXE → Process.Start
// 24h 简化: HTTP 拉 + 进程启动, 文件落地跳过
//
// v5.4.5 上线审计 P1-1 (老板 9/1 晚拍 A+B):
//   1. version.json URL 强制 https + 域名白名单 (防止前端传任意 URL → SSRF/供应链投毒入口)
//   2. VersionInfo 预留 sha256 字段 — 未来实现"下载 EXE"时必须校验哈希后再拉起
//      (当前仓库尚无下载落地逻辑, start_new_version 无调用方, 风险为理论性)
use serde::{Deserialize, Serialize};
use std::process::Command;

/// 更新服务器域名白名单 (仅允许从这些域拉版本/安装包)
const ALLOWED_HOSTS: [&str; 2] = ["dingdang.asia", "shaicheck.asia"];

#[derive(Debug, Deserialize, Serialize)]
pub struct VersionInfo {
    pub version: String,
    pub url: String,
    #[serde(default)]
    pub changelog: String,
    /// v5.4.5 P1-1: 新 EXE 的 SHA256 (server 端发布时计算), 下载方校验后再运行
    #[serde(default)]
    pub sha256: String,
}

fn validate_version_url(version_url: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(version_url).map_err(|e| format!("bad url: {}", e))?;
    if parsed.scheme() != "https" {
        return Err("update url must be https".to_string());
    }
    let host = parsed.host_str().unwrap_or_default().to_lowercase();
    if !ALLOWED_HOSTS.contains(&host.as_str()) {
        return Err(format!("update host not allowed: {}", host));
    }
    Ok(())
}

pub fn check_update(version_url: &str) -> Result<VersionInfo, String> {
    validate_version_url(version_url)?;
    let body = reqwest::blocking::get(version_url)
        .map_err(|e| format!("HTTP GET: {}", e))?
        .text()
        .map_err(|e| format!("read body: {}", e))?;
    serde_json::from_str(&body).map_err(|e| format!("parse version.json: {}", e))
}

pub fn start_new_version(exe_path: &str) -> Result<(), String> {
    // P1-1 备注: 调用方必须先完成 sha256 校验, 不得直接运行未校验的落地文件
    Command::new(exe_path)
        .spawn()
        .map_err(|e| format!("spawn: {}", e))?;
    Ok(())
}
