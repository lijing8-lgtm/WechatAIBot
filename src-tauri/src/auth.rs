// 批 A v3: 鉴权 + license_key + hwid → JWT (wechatbot 自建云端, 跟 dingdong 解耦)
// 老板 8/24 14:22+ 拍: 走 wechatbot 自建 (JwtAddon :6001 /api/license/jwt-issue), 不用 dingdong-auth
// 老板 8/16 20:38+ 拍 C2: license + hwid 鉴权, 查 Licenses 表 (MySQL weikeai_license)
// 端点: POST https://dingdang.asia/jwt/api/license/jwt-issue
//   请求: {license_key, hwid}
//   响应: {success, message, token, plan, expires_at, token_expiry}
// 客户端无 key, hwid 第一次启动自动生成并写 config.json (HWID 跟机器绑定, 防多设备)
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthConfig {
    pub endpoint: String,
    pub license_key: String,
    pub hwid: String,
}

impl AuthConfig {
    pub fn from_config_json() -> Option<Self> {
        let path = crate::screenshot::data_path("config.json");
        let s = std::fs::read_to_string(&path).ok()?;
        let v: serde_json::Value = serde_json::from_str(&s).ok()?;
        let ai = v.get("ai")?;
        Some(Self {
            endpoint: ai.get("endpoint")?.as_str()?.to_string(),
            license_key: ai.get("license_key").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            hwid: ai.get("hwid").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        })
    }

    /// 第一次启动自动生成 hwid (CPU + hostname 拼一个稳定串), 写回 config.json
    pub fn ensure_hwid(cfg: &mut Self) {
        if !cfg.hwid.is_empty() { return; }
        cfg.hwid = generate_hwid();
        // 写回 config.json
        let path = crate::screenshot::data_path("config.json");
        if let Ok(s) = std::fs::read_to_string(&path) {
            if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&s) {
                if let Some(ai) = v.get_mut("ai") {
                    if let Some(obj) = ai.as_object_mut() {
                        obj.insert("hwid".to_string(), serde_json::Value::String(cfg.hwid.clone()));
                    }
                }
                if let Ok(out) = serde_json::to_string_pretty(&v) {
                    let _ = std::fs::write(path, out);
                }
            }
        }
    }
}

fn generate_hwid() -> String {
    // Windows: 用 COMPUTERNAME + PROCESSOR_IDENTIFIER 拼一个稳定串
    #[cfg(windows)]
    {
        let computer = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "unknown".into());
        let processor = std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "unknown".into());
        let raw = format!("WIN:{}:{}", computer, processor);
        // 简单 hash
        let h: u64 = raw.bytes().fold(0u64, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u64));
        return format!("{:016x}", h);
    }
    #[cfg(not(windows))]
    {
        let host = std::env::var("HOSTNAME").unwrap_or_else(|_| "unknown".into());
        let raw = format!("UNIX:{}", host);
        let h: u64 = raw.bytes().fold(0u64, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u64));
        return format!("{:016x}", h);
    }
}

#[derive(Clone, Debug, Deserialize)]
struct JwtIssueResp {
    success: bool,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    plan: Option<String>,
    #[serde(default)]
    expires_at: Option<String>,
    #[serde(default)]
    token_expiry: Option<String>,
}

#[derive(Clone, Debug)]
struct CachedToken {
    access: String,
    obtained_at: Instant,
    expires_in: Duration,
}

#[derive(Default)]
struct AuthState {
    token: Option<CachedToken>,
}

#[derive(Clone)]
pub struct AuthClient {
    state: Arc<Mutex<AuthState>>,
    config: Option<AuthConfig>,
    client: reqwest::blocking::Client,
}

impl AuthClient {
    pub fn new(mut config: Option<AuthConfig>) -> Self {
        if let Some(cfg) = config.as_mut() {
            AuthConfig::ensure_hwid(cfg);
        }
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .expect("auth http client build");
        Self { state: Arc::new(Mutex::new(AuthState::default())), config, client }
    }

    pub fn ensure_token(&self) -> Result<String, String> {
        {
            let s = self.state.lock();
            if let Some(tok) = &s.token {
                let elapsed = tok.obtained_at.elapsed();
                if elapsed + Duration::from_secs(60) < tok.expires_in {
                    return Ok(tok.access.clone());
                }
            }
        }
        self.login()
    }

    pub fn login(&self) -> Result<String, String> {
        let cfg = self.config.as_ref().ok_or("auth config missing (config.json ai.endpoint/license_key/hwid)")?;
        if cfg.license_key.is_empty() {
            return Err("config.json ai.license_key 为空, 请填 license_key".into());
        }
        if cfg.hwid.is_empty() {
            return Err("config.json ai.hwid 为空 (启动时自动生成, 失败请手动填)".into());
        }
        let url = format!("{}/api/license/jwt-issue", cfg.endpoint.trim_end_matches('/'));
        let body = serde_json::json!({
            "license_key": cfg.license_key,
            "hwid": cfg.hwid,
        });
        let resp = self.client.post(&url).json(&body).send().map_err(|e| format!("login send: {}", e))?;
        let status = resp.status();
        let text = resp.text().map_err(|e| format!("login read: {}", e))?;
        if !status.is_success() {
            return Err(format!("login HTTP {}: {}", status.as_u16(), &text.chars().take(200).collect::<String>()));
        }
        let parsed: JwtIssueResp = serde_json::from_str(&text).map_err(|e| format!("login parse: {} body={}", e, &text.chars().take(200).collect::<String>()))?;
        if !parsed.success {
            return Err(format!("login biz failed: {:?}", parsed.message));
        }
        let access = parsed.token.ok_or("login no token")?;
        // token_expiry 默认 24h (JwtAddon 源码: tokenExpiry = min(expiresAt, now+24h))
        let expires_in = Duration::from_secs(24 * 3600);
        let now = Instant::now();
        let mut s = self.state.lock();
        s.token = Some(CachedToken {
            access: access.clone(),
            obtained_at: now,
            expires_in,
        });
        Ok(access)
    }

    pub fn invalidate(&self) {
        let mut s = self.state.lock();
        s.token = None;
    }
}

pub static AUTH_CLIENT: once_cell::sync::Lazy<AuthClient> =
    once_cell::sync::Lazy::new(|| AuthClient::new(AuthConfig::from_config_json()));
