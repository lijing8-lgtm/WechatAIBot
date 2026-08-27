// auth.rs - 批 A v4: 手机号+密码 → JWT (走 wechatbot-auth 4460, 跟 dingdang-auth 完全解耦)
// 老板 8/25 拍板: 不用 dingdang-auth, 不用 license_key + hwid 老路, 改用手机号注册登录
// 端点: POST https://dingdang.asia/wechatbot/auth/api/auth/login {phone, password} → {token (HS256), user, account}
// 桌面端存: HS256 JWT (24h) + PhoneNumber, 定期调 /api/auth/verify 校验套餐
// AI 调用仍走 wechat-ai-jwt 6001 /api/license/jwt-issue (用历史 license_key, 待 Step 3 改 Hupijiao 后统一)
// 配置 schema (config.json ai 节):
//   {
//     "ai": {
//       "phone": "13800001111",          // 手机号 (新)
//       "password": "abc123",             // 密码 (新, 桌面不存, 仅登录用一次拿 JWT)
//       "endpoint": "https://dingdang.asia/license-server",  // AI 端点 (不变)
//       "hwid": "BOSS-HWID-NEW-001",     // hwid (保留, wechat-ai-jwt 还要)
//       "license_key": "d89d...",        // 历史 license_key (保留兼容)
//       "auth_jwt": "eyJ...",             // HS256 JWT (登录后缓存, 24h)
//       "auth_url": "https://dingdang.asia/wechatbot/auth"  // wechatbot-auth 网关
//     }
//   }
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthConfig {
    pub endpoint: String,           // AI endpoint (e.g. https://dingdang.asia/license-server)
    pub auth_url: String,           // wechatbot-auth 网关 (e.g. https://dingdang.asia/wechatbot/auth)
    pub phone: String,              // 手机号
    pub password: String,           // 密码 (登录一次拿 JWT 后, 可清空)
    #[serde(default)]
    pub license_key: String,        // 历史 license_key (兼容, wechat-ai-jwt 还要)
    #[serde(default)]
    pub hwid: String,               // hwid (wechat-ai-jwt 用)
    #[serde(default)]
    pub auth_jwt: String,           // HS256 JWT 缓存 (24h)
    #[serde(default)]
    pub auth_jwt_at: i64,           // JWT 获取 unix 时间戳
    #[serde(default)]
    pub remember_until: i64,        // 老板 8/26 拍板: 记住账号密码到期 unix ts (0=不记)
}

impl AuthConfig {
    pub fn from_config_json() -> Option<Self> {
        let path = crate::screenshot::data_path("config.json");
        let s = std::fs::read_to_string(&path).ok()?;
        let v: serde_json::Value = serde_json::from_str(&s).ok()?;
        let ai = v.get("ai")?;
        Some(Self {
            endpoint: ai.get("endpoint")?.as_str()?.to_string(),
            auth_url: ai.get("auth_url").and_then(|x| x.as_str()).unwrap_or("https://dingdang.asia/wechatbot/auth").to_string(),
            phone: ai.get("phone").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            password: ai.get("password").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            license_key: ai.get("license_key").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            hwid: ai.get("hwid").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            auth_jwt: ai.get("auth_jwt").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            auth_jwt_at: ai.get("auth_jwt_at").and_then(|x| x.as_i64()).unwrap_or(0),
            remember_until: ai.get("remember_until").and_then(|x| x.as_i64()).unwrap_or(0),
        })
    }

    /// 第一次启动自动生成 hwid (CPU + hostname), 写回 config.json
    pub fn ensure_hwid(cfg: &mut Self) {
        if !cfg.hwid.is_empty() { return; }
        cfg.hwid = generate_hwid();
        let _ = write_field_to_config("hwid", &cfg.hwid);
    }
}

fn generate_hwid() -> String {
    #[cfg(windows)]
    {
        let computer = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "unknown".into());
        let processor = std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "unknown".into());
        let raw = format!("WIN:{}:{}", computer, processor);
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

fn write_field_to_config(field: &str, value: &str) -> std::io::Result<()> {
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path)?;
    let mut v: Value = serde_json::from_str(&s).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    if let Some(ai) = v.get_mut("ai") {
        if let Some(obj) = ai.as_object_mut() {
            obj.insert(field.to_string(), Value::String(value.to_string()));
        }
    }
    let out = serde_json::to_string_pretty(&v).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    std::fs::write(path, out)
}

// ========================================================================
// wechatbot-auth 响应
// ========================================================================
#[derive(Clone, Debug, Deserialize)]
struct LoginResp {
    code: i32,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    user: Option<LoginUser>,
    #[serde(default)]
    account: Option<Value>,
}

#[derive(Clone, Debug, Deserialize)]
struct LoginUser {
    id: i64,
    #[serde(default)]
    phone: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CachedToken {
    pub access: String,
    pub obtained_at: Instant,
}

#[derive(Default)]
pub struct AuthState {
    pub token: Option<CachedToken>,
}

#[derive(Clone)]
pub struct AuthClient {
    pub state: Arc<Mutex<AuthState>>,
    config: Arc<Mutex<Option<AuthConfig>>>,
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
        Self {
            state: Arc::new(Mutex::new(AuthState::default())),
            config: Arc::new(Mutex::new(config)),
            client,
        }
    }

    /// 确保有 HS256 JWT, 没有或过期就去登录
    pub fn ensure_token(&self) -> Result<String, String> {
        // 1. 检查内存缓存 (24h 内有效)
        {
            let s = self.state.lock();
            if let Some(tok) = &s.token {
                if tok.obtained_at.elapsed() < Duration::from_secs(23 * 3600) {
                    return Ok(tok.access.clone());
                }
            }
        }
        // 2. 检查 config.json 缓存
        if let Some(cfg) = self.config.lock().as_ref() {
            if !cfg.auth_jwt.is_empty() {
                let age = now_unix() - cfg.auth_jwt_at;
                if age < 23 * 3600 {
                    let mut s = self.state.lock();
                    s.token = Some(CachedToken {
                        access: cfg.auth_jwt.clone(),
                        obtained_at: Instant::now(),
                    });
                    return Ok(cfg.auth_jwt.clone());
                }
            }
        }
        // 3. 重新登录
        self.login()
    }

    /// 用 phone + password 登录 wechatbot-auth 拿 HS256 JWT
    pub fn login(&self) -> Result<String, String> {
        let cfg_lock = self.config.lock();
        let cfg = cfg_lock.as_ref().ok_or("auth config missing (config.json ai.endpoint/auth_url/phone)")?;
        if cfg.phone.is_empty() {
            return Err("config.json ai.phone 为空, 请先注册/登录".into());
        }
        if cfg.password.is_empty() {
            return Err("config.json ai.password 为空, 请先注册/登录".into());
        }
        let url = format!("{}/api/auth/login", cfg.auth_url.trim_end_matches('/'));
        let body = serde_json::json!({
            "phone": cfg.phone,
            "password": cfg.password,
        });
        let resp = self.client.post(&url).json(&body).send().map_err(|e| format!("login send: {}", e))?;
        let status = resp.status();
        let text = resp.text().map_err(|e| format!("login read: {}", e))?;
        if !status.is_success() {
            return Err(format!("login HTTP {}: {}", status.as_u16(), &text.chars().take(200).collect::<String>()));
        }
        let parsed: LoginResp = serde_json::from_str(&text).map_err(|e| format!("login parse: {} body={}", e, &text.chars().take(200).collect::<String>()))?;
        if parsed.code != 0 {
            return Err(format!("login biz failed: {:?}", parsed.message));
        }
        let token = parsed.token.ok_or("login no token")?;

        // 缓存到内存
        let mut s = self.state.lock();
        s.token = Some(CachedToken {
            access: token.clone(),
            obtained_at: Instant::now(),
        });

        // 缓存到 config.json (auth_jwt + auth_jwt_at), 下次免登录 24h
        let _ = write_field_to_config("auth_jwt", &token);
        let _ = write_field_to_config("auth_jwt_at", &now_unix().to_string());

        Ok(token)
    }

    /// 拿到套餐状态 (供 UI 显示)
    /// 修复 2026-08-26 老板拍板: 拆分嵌套锁 — 先复制 auth_url → drop 锁 → ensure_token() 内部可安全 lock
    pub fn account_info(&self) -> Result<Value, String> {
        let auth_url = {
            let cfg_lock = self.config.lock();
            let cfg = cfg_lock.as_ref().ok_or("auth config missing")?;
            if cfg.phone.is_empty() {
                return Err("未登录".into());
            }
            cfg.auth_url.clone()
        }; // cfg_lock drop here, 锁已释放
        let token = self.ensure_token()?;
        let url = format!("{}/api/auth/verify", auth_url.trim_end_matches('/'));
        let resp = self.client.get(&url).bearer_auth(&token).send().map_err(|e| format!("verify send: {}", e))?;
        let text = resp.text().map_err(|e| format!("verify read: {}", e))?;
        let parsed: Value = serde_json::from_str(&text).map_err(|e| format!("verify parse: {} body={}", e, &text.chars().take(200).collect::<String>()))?;
        Ok(parsed)
    }

    pub fn invalidate(&self) {
        let mut s = self.state.lock();
        s.token = None;
        // 也清 config.json
        let _ = write_field_to_config("auth_jwt", "");
        let _ = write_field_to_config("auth_jwt_at", "0");
    }
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 供其他模块拿时间戳 (kb.rs 手动 KB created_at 用)
pub fn now_unix_pub() -> i64 {
    now_unix()
}

pub static AUTH_CLIENT: once_cell::sync::Lazy<AuthClient> =
    once_cell::sync::Lazy::new(|| AuthClient::new(AuthConfig::from_config_json()));

// ===========================================================================
// 批 A v4: 走 wechatbot-auth 4460 的快捷方法 (供 tauri commands 调用)
// ===========================================================================

fn read_auth_url() -> String {
    let path = crate::screenshot::data_path("config.json");
    if let Ok(s) = std::fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(ai) = v.get("ai") {
                if let Some(url) = ai.get("auth_url").and_then(|x| x.as_str()) {
                    return url.to_string();
                }
            }
        }
    }
    "https://dingdang.asia/wechatbot/auth".to_string()
}

fn call_wechatbot_auth(method: &str, path: &str, body: Option<&Value>, token: Option<&str>) -> Result<Value, String> {
    let base = read_auth_url();
    let url = format!("{}{}", base.trim_end_matches('/'), path);
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("http client: {}", e))?;
    let mut req = match method {
        "GET" => client.get(&url),
        "POST" => client.post(&url),
        _ => return Err(format!("unsupported method: {}", method)),
    };
    if let Some(b) = body {
        req = req.json(b);
    }
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    let resp = req.send().map_err(|e| format!("send: {}", e))?;
    let status = resp.status();
    let text = resp.text().map_err(|e| format!("read: {}", e))?;
    let parsed: Value = serde_json::from_str(&text).map_err(|e| format!("parse: {} body={}", e, &text.chars().take(200).collect::<String>()))?;
    if !status.is_success() {
        return Err(format!("HTTP {}: {}", status.as_u16(), &text.chars().take(200).collect::<String>()));
    }
    Ok(parsed)
}

pub fn send_sms(phone: &str, purpose: &str) -> Result<Value, String> {
    let body = serde_json::json!({
        "phone": phone,
        "purpose": purpose,
    });
    call_wechatbot_auth("POST", "/api/auth/send-sms", Some(&body), None)
}

pub fn register(phone: &str, sms_code: &str, password: &str) -> Result<Value, String> {
    let body = serde_json::json!({
        "phone": phone,
        "smsCode": sms_code,
        "password": password,
    });
    let r = call_wechatbot_auth("POST", "/api/auth/register", Some(&body), None)?;

    // 注册成功 → 自动写 phone/password 到 config.json, 缓存 JWT
    if let Some(token) = r.get("token").and_then(|x| x.as_str()) {
        let _ = write_field_to_config("phone", phone);
        let _ = write_field_to_config("password", password);
        let _ = write_field_to_config("auth_jwt", token);
        let _ = write_field_to_config("auth_jwt_at", &now_unix().to_string());

        // 修复 2026-08-26 老板拍板: state.lock() 改为独立 scope, 避免与其他锁嵌套
        {
            let mut s = AUTH_CLIENT.state.lock();
            s.token = Some(CachedToken {
                access: token.to_string(),
                obtained_at: Instant::now(),
            });
        } // state 锁 drop

        // 同步内存 config: 先取出 cfg → drop → 写回 (拆分嵌套锁)
        let new_cfg = {
            let cfg_lock = AUTH_CLIENT.config.lock();
            cfg_lock.as_ref().map(|c| {
                let mut cfg = c.clone();
                cfg.phone = phone.to_string();
                cfg.password = password.to_string();
                cfg.auth_jwt = token.to_string();
                cfg.auth_jwt_at = now_unix();
                cfg
            })
        };
        if let Some(cfg) = new_cfg {
            *AUTH_CLIENT.config.lock() = Some(cfg);
        }
    }
    Ok(r)
}

pub fn login(phone: &str, password: &str) -> Result<Value, String> {
    let body = serde_json::json!({
        "phone": phone,
        "password": password,
    });
    let r = call_wechatbot_auth("POST", "/api/auth/login", Some(&body), None)?;

    // 登录成功 → 缓存 (8/25 老板拍板: phone 持久化, password 不持久化, JWT 缓存 24h)
    if let Some(token) = r.get("token").and_then(|x| x.as_str()) {
        let _ = write_field_to_config("phone", phone);
        let _ = write_field_to_config("password", "");  // 关键: 清掉明文密码
        let _ = write_field_to_config("auth_jwt", token);
        let _ = write_field_to_config("auth_jwt_at", &now_unix().to_string());

        // 修复 2026-08-26 老板拍板: state.lock() 独立 scope
        {
            let mut s = AUTH_CLIENT.state.lock();
            s.token = Some(CachedToken {
                access: token.to_string(),
                obtained_at: Instant::now(),
            });
        }

        // 拆分嵌套锁: 先取出 cfg → drop → 修改 password 为空 → 写回
        let new_cfg = {
            let cfg_lock = AUTH_CLIENT.config.lock();
            cfg_lock.as_ref().map(|c| {
                let mut cfg = c.clone();
                cfg.phone = phone.to_string();
                cfg.password = "".to_string();
                cfg.auth_jwt = token.to_string();
                cfg.auth_jwt_at = now_unix();
                cfg
            })
        };
        if let Some(cfg) = new_cfg {
            *AUTH_CLIENT.config.lock() = Some(cfg);
        }
    }
    Ok(r)
}

/// 重置密码 (老板 8/27 02:55+ P3 拍板: 云端 wechatbot-auth 已有 /api/auth/reset-password 端点)
/// 调用云端 POST /api/auth/reset-password {phone, smsCode, newPassword}
/// 成功 → 云端直接更新密码,客户端不需要本地缓存更新(下次登录会重新拿 JWT)
pub fn reset_password(phone: &str, sms_code: &str, new_password: &str) -> Result<Value, String> {
    let body = serde_json::json!({
        "phone": phone,
        "smsCode": sms_code,
        "newPassword": new_password,
    });
    let r = call_wechatbot_auth("POST", "/api/auth/reset-password", Some(&body), None)?;
    Ok(r)
}

// ===========================================================================
// 批 A v4 (8/25 老板拍): auth_status / save_credentials
//   - 启动时 UI 调 auth_status → 没 phone 或 JWT 失效 → 弹登录页
//   - 登录页注册/登录成功 → 调 save_credentials 写 phone 到 config.json
//   - 不持久化 password (安全考虑, 明文密码不存盘)
// ===========================================================================

/// 检查当前登录状态
/// 修复 2026-08-26 老板拍板: parking_lot::Mutex 不可重入, 连续 4 次 lock 会 panic; 改为一次性 lock 复制所有字段
pub fn auth_status() -> Value {
    let (has_phone, has_jwt, jwt_age_hours, phone, remember_until, remember_active) = {
        let cfg_lock = AUTH_CLIENT.config.lock();
        match cfg_lock.as_ref() {
            Some(c) => {
                let has_phone = !c.phone.is_empty();
                let has_jwt = !c.auth_jwt.is_empty();
                let jwt_age_hours = if c.auth_jwt.is_empty() {
                    -1.0
                } else {
                    (now_unix() - c.auth_jwt_at) as f64 / 3600.0
                };
                let remember_active = c.remember_until > now_unix() && !c.password.is_empty();
                (has_phone, has_jwt, jwt_age_hours, c.phone.clone(), c.remember_until, remember_active)
            }
            None => (false, false, -1.0, String::new(), 0, false),
        }
    }; // cfg_lock drop here
    // JWT < 23h 视为有效 (wechatbot-auth 颁发 24h, 留 1h buffer)
    let jwt_valid = jwt_age_hours >= 0.0 && jwt_age_hours < 23.0;
    let logged_in = has_phone && has_jwt && jwt_valid;

    serde_json::json!({
        "logged_in": logged_in,
        "has_phone": has_phone,
        "has_jwt": has_jwt,
        "jwt_valid": jwt_valid,
        "jwt_age_hours": jwt_age_hours,
        "phone": phone,
        "remember_until": remember_until,
        "remember_active": remember_active,
    })
}

/// 保存登录凭证 (老板 8/26 拍板: 可选记住账号密码 30天)
/// 修复 2026-08-26 老板拍板: 拆分嵌套锁 — 闭包内 lock 会 deadlock
pub fn save_credentials(phone: &str, password: Option<&str>) -> Result<(), String> {
    let _ = write_field_to_config("phone", phone);
    let (stored_pwd, remember_until) = match password {
        Some(p) if !p.is_empty() => {
            let until = now_unix() + 30 * 24 * 3600; // 30 天后过期
            let _ = write_field_to_config("password", p);
            let _ = write_field_to_config_int("remember_until", until);
            (p.to_string(), until)
        }
        _ => {
            let _ = write_field_to_config("password", "");
            let _ = write_field_to_config_int("remember_until", 0);
            (String::new(), 0)
        }
    };
    // 同步内存 config: 先取出当前 cfg, 立刻 drop 锁, 再写回
    let new_cfg = {
        let cfg_lock = AUTH_CLIENT.config.lock();
        cfg_lock.as_ref().map(|c| {
            let mut cfg = c.clone();
            cfg.phone = phone.to_string();
            cfg.password = stored_pwd;
            cfg.remember_until = remember_until;
            cfg
        })
    }; // cfg_lock drop
    if let Some(cfg) = new_cfg {
        *AUTH_CLIENT.config.lock() = Some(cfg);
    }
    Ok(())
}

fn write_field_to_config_int(field: &str, value: i64) -> std::io::Result<()> {
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path)?;
    let mut v: Value = serde_json::from_str(&s).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    if let Some(ai) = v.get_mut("ai") {
        if let Some(obj) = ai.as_object_mut() {
            obj.insert(field.to_string(), Value::Number(value.into()));
        }
    }
    let out = serde_json::to_string_pretty(&v).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    std::fs::write(path, out)
}

/// v5.3.1 老板 8/26 拍板: 用 config.json 里的 phone + password 自动登录 (remember_login)
pub fn remember_login() -> Result<Value, String> {
    let (phone, password) = {
        let cfg_lock = AUTH_CLIENT.config.lock();
        let cfg = cfg_lock.as_ref().ok_or("auth config missing")?;
        if cfg.phone.is_empty() || cfg.password.is_empty() {
            return Err("没有记住的账号或密码".into());
        }
        if cfg.remember_until <= now_unix() {
            return Err("记住的账号密码已过期".into());
        }
        (cfg.phone.clone(), cfg.password.clone())
    }; // cfg_lock drop
    login(&phone, &password)
}

// ===========================================================================
// 老板 8/26 12:59 拍板: 套餐激活状态 (未激活也能用, 但 AI 回复走兜底)
//   - license_active_cached: 带 60s 内存缓存的激活状态查询
//   - 未激活 → ai.rs 走 fallback 兜底回复, 不调云端 AI
// ===========================================================================

const FALLBACK_REPLY: &str = "亲，您好！客服暂时不在电脑前，您的消息我们已经收到，看到后会第一时间回复您，感谢您的耐心等待~";

/// 兜底回复文案 (未激活套餐时 ai_call 用)
pub fn fallback_reply() -> &'static str {
    FALLBACK_REPLY
}

static LICENSE_CACHE: once_cell::sync::Lazy<Mutex<Option<(bool, i64)>>> =
    once_cell::sync::Lazy::new(|| Mutex::new(None));

/// 查套餐激活状态 (60s 内存缓存, 避免每次 AI 调用都打云端)
/// true=已激活(正常 AI), false=未激活(兜底回复)
pub fn license_active_cached() -> bool {
    let now = now_unix();
    {
        let cache = LICENSE_CACHE.lock();
        if let Some((active, cached_at)) = *cache {
            if now - cached_at < 60 {
                return active;
            }
        }
    } // cache 锁 drop

    // 缓存失效 → 调云端 verify 查一次
    let active = match AUTH_CLIENT.account_info() {
        Ok(v) => {
            // verify 返回 {code, message, data:{user_id, account:{active, status, reason}}}
            // 老板 8/27 17:04+ P0 诊断: 前端徽章与横幅数据源相同但结果不同 → 打原始返回定位
            let acct = v.get("data").and_then(|d| d.get("account")).cloned()
                .or_else(|| v.get("account").cloned())
                .unwrap_or(serde_json::Value::Null);
            let raw_active = acct.get("active").cloned().unwrap_or(serde_json::Value::Null);
            let parsed = raw_active.as_ref().map(json_truthy).unwrap_or(false);
            crate::runtime_log::info(&format!(
                "[license] verify acct.active raw={} ({}) → parsed={} | acct keys={:?}",
                raw_active,
                match &raw_active { serde_json::Value::Null => "MISSING".to_string(), x => format!("type={}", type_name_of(x)) },
                parsed,
                acct.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(),
            ));
            parsed
        }
        Err(e) => {
            // 查询失败按未激活处理 (保守, 走兜底) — 但必须留痕, 老板 8/27 反馈横幅误报无法定位
            crate::runtime_log::err(&format!("[license] verify FAIL → 按未激活: {}", e));
            false
        }
    };
    *LICENSE_CACHE.lock() = Some((active, now));
    active
}

fn type_name_of(v: &serde_json::Value) -> &'static str {
    match v {
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Null => "null",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}

/// 老板 8/27 16:18+ P0: 云端 active 字段类型不统一 (bool/string/number)
/// JSON as_bool() 只认 boolean, 字符串 "true"/数字 1 会误判未激活
/// 对齐前端 JS truthy 语义: "true"/"1"/非零数字 都算激活
fn json_truthy(x: &serde_json::Value) -> bool {
    match x {
        serde_json::Value::Bool(b) => *b,
        serde_json::Value::String(s) => {
            let s = s.trim().to_lowercase();
            s == "true" || s == "1" || s == "yes" || s == "on"
        }
        serde_json::Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        _ => false,
    }
}

/// 强制刷新激活状态缓存 (买完套餐后前端可调)
pub fn license_refresh_cache() -> bool {
    *LICENSE_CACHE.lock() = None;
    license_active_cached()
}

/// 当前 license 详细状态 (供前端显示)
pub fn license_status() -> Value {
    let active = license_active_cached();
    serde_json::json!({
        "active": active,
        "fallback_reply": FALLBACK_REPLY,
    })
}

/// 注销 (清 phone + jwt + 内存 token)
/// 修复 2026-08-26 老板拍板: 拆分嵌套锁
pub fn auth_logout_full() -> Result<(), String> {
    AUTH_CLIENT.invalidate();
    let _ = write_field_to_config("phone", "");
    let _ = write_field_to_config("auth_jwt", "");
    let _ = write_field_to_config("auth_jwt_at", "0");
    let new_cfg = {
        let cfg_lock = AUTH_CLIENT.config.lock();
        cfg_lock.as_ref().map(|c| {
            let mut cfg = c.clone();
            cfg.phone = "".to_string();
            cfg.password = "".to_string();
            cfg.auth_jwt = "".to_string();
            cfg.auth_jwt_at = 0;
            cfg
        })
    }; // cfg_lock drop
    if let Some(cfg) = new_cfg {
        *AUTH_CLIENT.config.lock() = Some(cfg);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hwid_format() {
        let h = generate_hwid();
        assert_eq!(h.len(), 16);
        assert!(h.chars().all(|c| c.is_ascii_hexdigit()));
    }
}