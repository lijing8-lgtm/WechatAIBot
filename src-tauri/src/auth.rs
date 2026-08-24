// 批 A v2: 鉴权 + JWT 缓存
// 老板 8/24 拍 "走 dingdong-server 真实 AI 5 key 池, 不要 mock"
// 流程: 启动时 login, 内存缓存 JWT, 过期自动重登
// 端点: POST {endpoint}/auth/login {username, password, hardware_fingerprint, device_name}
// 响应: {code, message, data: {access_token, refresh_token, ...}}
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthConfig {
    pub endpoint: String,
    pub username: String,
    pub password: String,
}

impl AuthConfig {
    pub fn from_config_json() -> Option<Self> {
        let path = crate::screenshot::data_path("config.json");
        let s = std::fs::read_to_string(&path).ok()?;
        let v: serde_json::Value = serde_json::from_str(&s).ok()?;
        let ai = v.get("ai")?;
        Some(Self {
            endpoint: ai.get("endpoint")?.as_str()?.to_string(),
            username: ai.get("username")?.as_str()?.to_string(),
            password: ai.get("password")?.as_str()?.to_string(),
        })
    }
}

#[derive(Clone, Debug, Deserialize)]
struct LoginResponse {
    code: i32,
    message: Option<String>,
    data: Option<LoginData>,
}

#[derive(Clone, Debug, Deserialize)]
struct LoginData {
    access_token: Option<String>,
    refresh_token: Option<String>,
    token_expires_at: Option<String>,
}

#[derive(Clone, Debug)]
struct CachedToken {
    access: String,
    refresh: Option<String>,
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
    pub fn new(config: Option<AuthConfig>) -> Self {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .expect("auth http client build");
        Self { state: Arc::new(Mutex::new(AuthState::default())), config, client }
    }

    pub fn ensure_token(&self) -> Result<String, String> {
        // 已有且未过期 (剩 60s 余量)
        {
            let s = self.state.lock();
            if let Some(tok) = &s.token {
                let elapsed = tok.obtained_at.elapsed();
                if elapsed + Duration::from_secs(60) < tok.expires_in {
                    return Ok(tok.access.clone());
                }
            }
        }
        // 过期 / 没有 → 重登
        self.login()
    }

    pub fn login(&self) -> Result<String, String> {
        let cfg = self.config.as_ref().ok_or("auth config missing (config.json ai.username/password)")?;
        if cfg.username.is_empty() || cfg.password.is_empty() {
            return Err("config.json ai.username/password 为空, 请先填测试账号".into());
        }
        let url = format!("{}/auth/login", cfg.endpoint.trim_end_matches('/'));
        let body = serde_json::json!({
            "username": cfg.username,
            "password": cfg.password,
            "hardware_fingerprint": "wechat-ai-bot-rust",
            "device_name": "WechatAIBot-Tauri",
        });
        let resp = self.client.post(&url).json(&body).send().map_err(|e| format!("login send: {}", e))?;
        let status = resp.status();
        let text = resp.text().map_err(|e| format!("login read: {}", e))?;
        if !status.is_success() {
            return Err(format!("login HTTP {}: {}", status.as_u16(), &text.chars().take(200).collect::<String>()));
        }
        let parsed: LoginResponse = serde_json::from_str(&text).map_err(|e| format!("login parse: {} body={}", e, &text.chars().take(200).collect::<String>()))?;
        if parsed.code != 0 {
            return Err(format!("login biz code {}: {:?}", parsed.code, parsed.message));
        }
        let data = parsed.data.ok_or("login no data")?;
        let access = data.access_token.ok_or("login no access_token")?;
        // expires_in 默认 7 天 (老板 P0 拍"记住我 Token 7 天")
        let expires_in = Duration::from_secs(7 * 24 * 3600);
        let now = Instant::now();
        let mut s = self.state.lock();
        s.token = Some(CachedToken {
            access: access.clone(),
            refresh: data.refresh_token,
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
