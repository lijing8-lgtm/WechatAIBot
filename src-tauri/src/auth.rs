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

// A38 发布安全: base64 解码 (替代硬编码域名)
fn base64_decode(s: &str) -> Vec<u8> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(s).unwrap_or_default()
}

/// 令牌安全余量: 距过期不足这么久就当作已过期, 提前换新
///   (避免"这一秒判定可用, 请求真正发出时已经过期"的边界)
const JWT_SKEW_SECS: i64 = 300;

/// v5.8.16 (9/14 P0): 从 JWT 里读 exp 声明 —— **只解 payload, 不验签**。
///   验签是服务端的事; 客户端只需要知道"这个令牌还能不能拿出去用"。
///   base64url 无填充; 解不开/没有 exp 一律返 None。
fn jwt_exp(token: &str) -> Option<i64> {
    use base64::Engine;
    let payload = token.split('.').nth(1)?;
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(payload))
        .ok()?;
    let v: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    v.get("exp").and_then(|x| x.as_i64())
}

/// 令牌是否还能用 (本地只看 exp)。
///   解不出 exp (非 JWT / 结构变了) → 不在这里判死, 交给服务端 401 + with_token_retry 兜底。
fn token_usable(token: &str) -> bool {
    match jwt_exp(token) {
        Some(exp) => exp - now_unix() > JWT_SKEW_SECS,
        None => true,
    }
}

/// 错误信息是否属于"令牌失效"这一类 (401/403/jwt expired)。
///   只用来决定"要不要重新登录再试一次" —— 宁可多认一点 (重登一次很便宜),
///   也不要把真正的失效漏过去让客户一直卡在 401。
pub fn is_auth_failure(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    m.contains("401")
        || m.contains("403")
        || m.contains("jwt expired")
        || m.contains("unauthorized")
        || msg.contains("令牌无效或已过期")
        || msg.contains("登录已过期")
}

/// 12-01 安全审计: 官方服务域名白名单 (纯函数, 可单测)。
///   生产构建里 config.json 可写 = 客户/恶意软件可把 AI endpoint 指到任意服务器,
///   等于把客户聊天内容(含图片)外发。所有"可配置的云端地址"必须过这一关。
///   规则: 必须 https + 主机是 dingdang.asia 或其子域 (大小写不敏感, 端口允许)。
pub fn is_official_service_url(u: &str) -> bool {
    let u = u.trim();
    let rest = match u.strip_prefix("https://") {
        Some(r) => r,
        None => return false,
    };
    // 取主机部分 (到 '/' 或 ':' 为止) —— 拒绝 "https://dingdang.asia@evil.com/" 这类伪装:
    //   主机段里出现 '@' 一律不认 (userinfo 是钓鱼常用手法)
    let host_port = rest.split('/').next().unwrap_or("");
    if host_port.contains('@') {
        return false;
    }
    let host = host_port.split(':').next().unwrap_or("").to_ascii_lowercase();
    host == "dingdang.asia" || host.ends_with(".dingdang.asia")
}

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
    /// A38 发布安全: 域名 base64 编码 (防止 strings 工具直接提取 dingdang.asia 暴露品牌/云端)
    /// 启动时解码; 用户 config.json 显式 endpoint/auth_url 时优先 (老板/代理可改)
    const DEFAULT_ENDPOINT_B64: &'static str = "aHR0cHM6Ly9kaW5nZGFuZy5hc2lhL2xpY2Vuc2Utc2VydmVy";
    const DEFAULT_AUTH_URL_B64: &'static str = "aHR0cHM6Ly9kaW5nZGFuZy5hc2lhL3dlY2hhdGJvdC9hdXRo";

    fn decode_b64(s: &str) -> String {
        // 简单 base64; 不需要强加密 (反编译可还原), 仅防 strings 静态提取
        String::from_utf8_lossy(&base64_decode(s)).into_owned()
    }

    /// 2026-11-28 安全加固：生产构建锁死官方后端域名，防止通过修改 config.json 指向本地假服务器绕过授权。
    /// 仅当 URL 属于官方 https://dingdang.asia 域（或处于 debug_assertions 开发测试模式）时才允许覆盖。
    pub(crate) fn resolve_service_urls(
        cfg_endpoint: Option<String>,
        cfg_auth_url: Option<String>,
        allow_custom: bool,
    ) -> (String, String) {
        let def_ep = Self::decode_b64(Self::DEFAULT_ENDPOINT_B64);
        let def_auth = Self::decode_b64(Self::DEFAULT_AUTH_URL_B64);
        let is_official = crate::auth::is_official_service_url;
        let ep = match cfg_endpoint {
            Some(u) if allow_custom || is_official(&u) => u,
            Some(_) => {
                crate::runtime_log::warn("[security] 生产构建拦截非官方 endpoint 配置，已强制锁定官方地址");
                def_ep
            }
            None => def_ep,
        };
        let auth = match cfg_auth_url {
            Some(u) if allow_custom || is_official(&u) => u,
            Some(_) => {
                crate::runtime_log::warn("[security] 生产构建拦截非官方 auth_url 配置，已强制锁定官方地址");
                def_auth
            }
            None => def_auth,
        };
        (ep, auth)
    }

    pub fn from_config_json() -> Option<Self> {
        let path = crate::screenshot::data_path("config.json");
        let s = std::fs::read_to_string(&path).ok()?;
        let v: serde_json::Value = serde_json::from_str(&s).ok()?;
        // A32(老板 9/4 拍板 A 治本): ai 段缺失不再归零凭证 —— 凭证一律读 auth 子对象
        //   (兼容回退老 ai 残留), 只有 endpoint/auth_url 缺失才用默认。
        //   旧实现: 重建分支 return 空凭证, 而 ai 段早已丢失且无人重建 →
        //   每次启动登录页预填空白, 老板被迫重输 (磁盘上密码其实一直在)。
        let ai = v.get("ai");
        let auth = v.get("auth");
        if ai.is_none() {
            crate::runtime_log::warn("[auth] config.json 缺 ai 字段, endpoint/auth_url 用默认 (凭证从 auth 段照常读取)");
        }
        let g_str = |node: Option<&serde_json::Value>, key: &str| -> Option<String> {
            node.and_then(|n| n.get(key)).and_then(|x| x.as_str()).map(|s| s.to_string())
        };
        let g_int = |node: Option<&serde_json::Value>, key: &str| -> Option<i64> {
            // BUG-7 (老板 9/5 20:35+): config.json 里 auth_jwt_at 旧版写成了 STRING "1788606305"
            //   as_i64() 对字符串返 None → unwrap_or(0) → ensure_token 判过期 (now_unix - 0 远超 23h)
            //   → login() 走 password 为空分支 → 老板每次启动都报「未登录」。
            // 兼容: 字符串数字也能解析; 真的解析不出来才 None.
            let v = node.and_then(|n| n.get(key))?;
            if let Some(n) = v.as_i64() { return Some(n); }
            if let Some(s) = v.as_str() {
                return s.trim().parse::<i64>().ok();
            }
            None
        };
        // v5.9 老板 8/31 12:26 反馈修复: ai 字段缺失时也返回 cfg (不再 None 导致 AUTH_CLIENT.config
        //   永远为 None → account_info 抛 "auth config missing" → doLogin "登录成功"但没跳转)
        let (endpoint, auth_url) = Self::resolve_service_urls(
            g_str(ai, "endpoint"),
            g_str(ai, "auth_url"),
            cfg!(debug_assertions),
        );
        Some(Self {
            endpoint,
            auth_url,
            // v5.42+ (老板 9/3 17:55+ 拍板): credentials 字段从 auth 子对象读, 旧版写进了 ai 但启动也读 ai → ai 被反复覆写, phone/password 从来没真存过
            //   兼容回退: 老用户 ai 里若残留 phone/password 字段也读一次, 保证老数据不被丢
            phone: g_str(auth, "phone").or_else(|| g_str(ai, "phone")).unwrap_or_default(),
            // v5.6.0 (老板 9/6 拍板): 记住密码 DPAPI 加密存储 — 磁盘上是 "dpapi:<b64>",
            //   载入内存即解密 (明文只活在进程内); 老明文无前缀原样通过, 下次保存自动迁移
            password: dpapi_unprotect(&g_str(auth, "password").or_else(|| g_str(ai, "password")).unwrap_or_default()),
            license_key: g_str(ai, "license_key").unwrap_or_default(),
            hwid: g_str(ai, "hwid").unwrap_or_default(),
            auth_jwt: g_str(auth, "auth_jwt").or_else(|| g_str(ai, "auth_jwt")).unwrap_or_default(),
            auth_jwt_at: g_int(auth, "auth_jwt_at").or_else(|| g_int(ai, "auth_jwt_at")).unwrap_or(0),
            remember_until: g_int(auth, "remember_until").or_else(|| g_int(ai, "remember_until")).unwrap_or(0),
        })
    }

    /// 第一次启动自动生成 hwid (CPU + hostname)
    /// A38 发布安全: 不再写回 config.json (hwid 是设备指纹, 写盘会泄露; 现在 ai 调用走 JWT 不再校验 hwid, 内存 hwid 够用)
    pub fn ensure_hwid(cfg: &mut Self) {
        if !cfg.hwid.is_empty() { return; }
        cfg.hwid = generate_hwid();
        // 不再写盘 — config.json 干净模板
    }
}

fn generate_hwid() -> String {
    #[cfg(windows)]
    {
        // v5.4.5 上线审计 P1-5 (老板 9/1 晚拍 A+B): hwid 加强
        //   旧: hash(计算机名+CPU) — 可枚举伪造
        //   新: 拼入注册表 MachineGuid (系统安装唯一 GUID, HKLM 普通用户可读, 无需管理员)
        let computer = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "unknown".into());
        let processor = std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "unknown".into());
        let machine_guid = std::process::Command::new("reg")
            .args(["query", r"HKLM\SOFTWARE\Microsoft\Cryptography", "/v", "MachineGuid"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default()
            .lines()
            .find(|l| l.contains("MachineGuid"))
            .and_then(|l| l.split_whitespace().last().map(|s| s.to_string()))
            .unwrap_or_else(|| "noguid".into());
        let raw = format!("WIN:{}:{}:{}", computer, processor, machine_guid);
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

// v5.31 P1-3 修复: 全局 Mutex 保护 config.json read-modify-write 原子性
//   旧版多线程并发 (register + verify 同时触发) 会损坏 config.json
//   用 std::sync::Mutex (不需要异步, 文件 IO 也同步)
// v5.6.0 (9/6 老板反馈 "账号密码未自动保存"): 暴露给 lib.rs::write_window_geom 共用,
//   防止 window resize 800ms debounce 后写 geom 把刚写好的 auth 字段覆盖掉
pub static CONFIG_WRITE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 对外暴露锁 (lib.rs::write_window_geom 拿这同一把锁)
pub fn config_write_lock() -> &'static std::sync::Mutex<()> {
    &CONFIG_WRITE_LOCK
}

fn write_field_to_config(field: &str, value: &str) -> std::io::Result<()> {
    let _guard = CONFIG_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = crate::screenshot::data_path("config.json");
    // v5.7.7: config.json 可能不存在(移出安装包资源+全新安装) → 缺失/损坏时以空对象起步,
    //   不再 `read_to_string?` 直接失败 (否则首次登录写盘即挂)。
    let mut v: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    // A32(治本): ai 缺失时自动创建空对象再写 —— 旧实现 if let Some(ai) 静默跳过,
    //   hwid/auth_jwt 缓存从此永久丢 (ai 段一旦丢没人重建)
    {
        let root = v.as_object_mut().ok_or_else(|| std::io::Error::other("config.json 顶层不是 object".to_string()))?;
        if !root.contains_key("ai") {
            root.insert("ai".to_string(), Value::Object(serde_json::Map::new()));
        }
        if let Some(obj) = root.get_mut("ai").and_then(|a| a.as_object_mut()) {
            obj.insert(field.to_string(), Value::String(value.to_string()));
        }
    }
    let out = serde_json::to_string_pretty(&v).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    crate::atomic_write::write_atomic(&path, out.as_bytes())
}

/// v5.42+ (老板 9/3 17:55+ 拍板): 写顶层 auth 子对象, 不复用 ai 写盘函数
/// 旧实现 save_credentials 调 write_field_to_config, 实际把 phone/password 写进 ai 对象里, 启动没人读 → config.json 永远没 credentials 字段
fn write_auth_field_to_config(field: &str, value: &str) -> std::io::Result<()> {
    let _guard = CONFIG_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = crate::screenshot::data_path("config.json");
    // v5.7.7: config.json 可能不存在(移出安装包资源+全新安装) → 缺失/损坏时以空对象起步,
    //   不再 `read_to_string?` 直接失败 (否则首次登录写盘即挂)。
    let mut v: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    let auth_obj = ensure_auth_object_mut(&mut v)?;
    auth_obj.insert(field.to_string(), Value::String(value.to_string()));
    let out = serde_json::to_string_pretty(&v).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    crate::atomic_write::write_atomic(&path, out.as_bytes())
}

fn write_auth_field_to_config_int(field: &str, value: i64) -> std::io::Result<()> {
    let _guard = CONFIG_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = crate::screenshot::data_path("config.json");
    // v5.7.7: config.json 可能不存在(移出安装包资源+全新安装) → 缺失/损坏时以空对象起步,
    //   不再 `read_to_string?` 直接失败 (否则首次登录写盘即挂)。
    let mut v: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    let auth_obj = ensure_auth_object_mut(&mut v)?;
    auth_obj.insert(field.to_string(), Value::Number(value.into()));
    let out = serde_json::to_string_pretty(&v).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    crate::atomic_write::write_atomic(&path, out.as_bytes())
}

/// 提取 auth 子对象 &mut, 缺失则建空对象 (避免调用方类型推断地狱)
fn ensure_auth_object_mut(v: &mut Value) -> std::io::Result<&mut serde_json::Map<String, Value>> {
    let root = v.as_object_mut().ok_or_else(|| std::io::Error::other("config.json 顶层不是 object".to_string()))?;
    if !root.contains_key("auth") {
        root.insert("auth".to_string(), Value::Object(serde_json::Map::new()));
    }
    root.get_mut("auth")
        .and_then(|a| a.as_object_mut())
        .ok_or_else(|| std::io::Error::other("auth 字段不是 object".to_string()))
}

// ========================================================================
// wechatbot-auth 响应
// ========================================================================
#[derive(Clone, Debug, Deserialize)]
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
struct LoginResp {
    code: i32,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    user: Option<LoginUser>,
    #[serde(default)]
    account: Option<Value>,
}

#[derive(Clone, Debug, Deserialize)]
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
struct LoginUser {
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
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
    // v5.8.8 (9/13 审计 P2): Option —— 构造失败不再 `.expect()` 打死进程
    //   (release panic="abort" 下, TLS 初始化失败 = 软件瞬间消失无弹窗)。
    //   None 时登录/校验调用返回 Err, 界面能看到明确原因。
    client: Option<reqwest::blocking::Client>,
    /// v5.8.16: 登录失败退避 (上次失败时刻, 原因)。
    ///   为什么必须有: 令牌过期后 ensure_token 会自动重登, 而界面每 5 秒轮一次
    ///   license/plan 状态 —— 万一存下来的密码已失效 (客户改过密码 / DPAPI 解不开),
    ///   旧行为会变成"每 5 秒打一次登录接口", 等于拿登录服务做压测。
    ///   失败后 30 秒内直接复用同一错误, 不打网络。
    login_backoff: Arc<Mutex<Option<(Instant, String)>>>,
}

/// 登录失败退避窗口
const LOGIN_FAIL_BACKOFF: Duration = Duration::from_secs(30);

impl AuthClient {
    pub fn new(mut config: Option<AuthConfig>) -> Self {
        if let Some(cfg) = config.as_mut() {
            AuthConfig::ensure_hwid(cfg);
            // A32(治本): 补写 ai.endpoint/auth_url, config.json 不再缺 ai 段 ——
            //   "缺 ai 字段"告警与重建分支从此成为历史 (配合 write_field_to_config 自动建 ai)
            let _ = write_field_to_config("endpoint", &cfg.endpoint);
            let _ = write_field_to_config("auth_url", &cfg.auth_url);
        }
        // v5.8.8 (9/13 审计 P2): 原 `.expect("auth http client build")` → 改为 None + ERROR 日志
        let client = match crate::net::client_builder()
            .timeout(Duration::from_secs(10))
            .build()
        {
            Ok(c) => Some(c),
            Err(e) => {
                crate::runtime_log::err(&format!(
                    "[auth] HTTP 客户端构造失败 ({}), 登录/校验通道不可用 (软件继续运行)",
                    e
                ));
                None
            }
        };
        Self {
            state: Arc::new(Mutex::new(AuthState::default())),
            config: Arc::new(Mutex::new(config)),
            client,
            login_backoff: Arc::new(Mutex::new(None)),
        }
    }

    /// 安全审计回归修复 (9/8 登录闪退根因): config=None 时现场重读 config.json
    ///   旧行为: AUTH Lazy 首次访问时若 config.json 不存在/暂不可读 → config=None 永久固化,
    ///   之后 save_credentials 写盘也不刷新 → login()/account_info() 永远报 "auth config missing"
    ///   → doLogin "登录成功"但被 refreshAccount 弹回登录页 (老板 9/8 23:24 实锤)。
    ///   修法: 三个入口 (login/account_info/remember_login) 先 ensure, None 则重读一次磁盘。
    fn ensure_config_loaded(&self) {
        let needs_reload = self.config.lock().as_ref().is_none();
        if needs_reload {
            if let Some(cfg) = AuthConfig::from_config_json() {
                let mut slot = self.config.lock();
                if slot.as_ref().map(|c| c.phone.is_empty() && c.auth_jwt.is_empty()).unwrap_or(true) {
                    *slot = Some(cfg);
                }
            }
        }
    }

    /// 确保有 HS256 JWT, 没有或过期就去登录
    /// BUG-7 (老板 9/5 20:35+): auth_jwt_at 旧版写成字符串, 加载器解析失败 → 这里 age 巨大 → 误判过期
    ///   → login() → 内存 password 已被 P0 F-1 清空 → 报「ai.password 为空」→ 上层转译成「未登录」
    /// 修法: 当 config.json 里有非空 JWT, 一律先返回 (让后端 /api/auth/verify 决定要不要 401)。
    ///       只在完全没 JWT 时才考虑 login() (login 也要 password 非空才能成功)。
    ///
    /// v5.8.16 (9/14 P0 修"云端查询失败: quota HTTP 401: 令牌无效或已过期: jwt expired"死循环):
    ///   上面那条"一律先返回"漏了最要紧的一步 —— **JWT 本身有 24h 有效期**。
    ///   老板机实证 (runtime.log 14:38→18:11): 第一次 cloud snap FAIL 后每 30 分钟一次、
    ///   每 5 秒 verify 一次全是 401 jwt expired; 而盘上 auth_jwt 早被 invalidate 清空,
    ///   请求却仍带着死令牌 —— 因为第 2 步读的是 **self.config 内存副本**,
    ///   而 invalidate 只清了 state.token 与落盘, 没清这个副本。
    ///   后果: 登录满 24h 后所有云端功能 (AI 回复 / 额度 / 激活) 全部 401 且**永不自愈**,
    ///   只有重启软件才会好 (from_config_json 重读了已被清空的盘上 JWT)。
    ///   现在: 令牌一律按 exp 判定, 过期就先作废 (内存+落盘) 再自动重登
    ///   (重登用已保存的密码, 客户无感); 另加 with_token_retry 兜住
    ///   "服务端吊销/换密钥"这类本地看不出来的失效。
    pub fn ensure_token(&self) -> Result<String, String> {
        // 1. 内存缓存 (未过期才用)
        {
            let s = self.state.lock();
            if let Some(tok) = &s.token {
                if tok.obtained_at.elapsed() < Duration::from_secs(23 * 3600)
                    && token_usable(&tok.access)
                {
                    return Ok(tok.access.clone());
                }
            }
        }
        // 2. config.json 缓存的 JWT — 只在**未过期**时使用
        //    先取出字符串、放锁后再处理: invalidate() 内部要拿 config 锁, 持锁调用 = 自死锁
        let disk_jwt = {
            let g = self.config.lock();
            g.as_ref()
                .map(|c| c.auth_jwt.clone())
                .filter(|t| !t.is_empty())
        };
        if let Some(t) = disk_jwt {
            if token_usable(&t) {
                let mut s = self.state.lock();
                s.token = Some(CachedToken {
                    access: t.clone(),
                    obtained_at: Instant::now(),
                });
                return Ok(t);
            }
            // 过期 → 清掉再登, 否则每次调用都白试一次 401 (老板机 5s 一次的实测噪音就是它)
            crate::runtime_log::warn(
                "[auth] 本地 JWT 已过期 → 作废并自动重新登录 (不再把死令牌发出去)",
            );
            self.invalidate();
        }
        // 3. 完全没 JWT → 必须登录
        //    没 password 也照样 login() (login 自己会报具体的「ai.password 为空」错误信息)
        //    不要再在 ensure_token 里二次判断, 避免错误信息被改写
        self.login()
    }

    /// v5.8.16 P0 自愈入口: 作废本地令牌 (内存副本 + 落盘) 后重新登录, 返回新令牌。
    pub fn force_relogin(&self) -> Result<String, String> {
        self.invalidate();
        self.login()
    }

    /// v5.8.16 P0: 令牌失效自愈包装 —— 首次用当前令牌; 若失败信息属于认证类失败
    /// (401/403/jwt expired), 作废本地令牌 → 重新登录 → 用新令牌**只重试一次**。
    ///   只对认证类失败重试: 业务/网络错误原样抛出, 不做无谓的第二次请求。
    ///   这条兜的是 ensure_token 本地看不出来的失效: 服务端吊销、JWT_SECRET 轮换、
    ///   客户机时钟偏差等。
    pub fn with_token_retry<T, F>(&self, f: F) -> Result<T, String>
    where
        F: Fn(&str) -> Result<T, String>,
    {
        let first = self.ensure_token()?;
        match f(&first) {
            Ok(v) => Ok(v),
            Err(e) if is_auth_failure(&e) => {
                crate::runtime_log::warn(&format!(
                    "[auth] 令牌被云端拒绝 ({}) → 作废本地令牌 + 重新登录, 重试一次",
                    e.chars().take(120).collect::<String>()
                ));
                let fresh = self.force_relogin()?;
                f(&fresh)
            }
            Err(e) => Err(e),
        }
    }

    /// P2 (9/30 公众号模块): 云端 auth 网关基址 (config ai.auth_url, 默认值本模块 b64 藏)。
    ///   gzh.rs 全部走 with_token_retry + 此基址拼 /api/gzh/*, 不平行实现第二套取址/凭证链。
    pub fn auth_base_url(&self) -> Result<String, String> {
        let c = self.config.lock();
        c.as_ref()
            .map(|x| x.auth_url.clone())
            .ok_or_else(|| "auth config missing (config.json ai 段)".to_string())
    }

    /// v5.9.92 (12-10 心跳 hwid 恒空修复): 取内存 hwid (CPU+hostname 指纹)。
    ///   A38 起 hwid 不落盘 (写盘泄露设备指纹), 只能从 AUTH_CLIENT 内存配置取;
    ///   heartbeat 旧实现读磁盘 config.json → 恒空串 → 云端 Hwid 列全 NULL。
    ///   未加载时先 ensure_config_loaded 重读, 仍无则现场 ensure_hwid 生成 (不落盘)。
    pub fn auth_hwid(&self) -> String {
        self.ensure_config_loaded();
        let mut g = self.config.lock();
        g.as_mut()
            .map(|c| {
                AuthConfig::ensure_hwid(c);
                c.hwid.clone()
            })
            .unwrap_or_default()
    }

    /// 用 phone + password 登录 wechatbot-auth 拿 HS256 JWT
    /// v5.8.16: 外面包一层失败退避 (见 login_inner)
    pub fn login(&self) -> Result<String, String> {
        // 30 秒内刚失败过 → 直接复用同一错误, 不打网络
        //   (令牌过期后本函数会被 5 秒一次的状态轮询反复触发, 密码失效时决不能变成压测)
        {
            let g = self.login_backoff.lock();
            if let Some((at, msg)) = g.as_ref() {
                if at.elapsed() < LOGIN_FAIL_BACKOFF {
                    crate::runtime_log::warn(&format!(
                        "[auth] 登录退避中 ({} 秒前失败): {}",
                        at.elapsed().as_secs(),
                        msg
                    ));
                    return Err(msg.clone());
                }
            }
        }
        let r = self.login_inner();
        {
            let mut g = self.login_backoff.lock();
            match &r {
                Ok(_) => *g = None,
                Err(e) => *g = Some((Instant::now(), e.clone())),
            }
        }
        r
    }

    fn login_inner(&self) -> Result<String, String> {
        self.ensure_config_loaded();
        // 修复 2026-11-11 老板拍板 (11-06/11-11 两次「登录卡死」根因):
        //   旧码 config.lock() 持锁横跨整个 HTTP 请求 —— 登录期间任何其他线程
        //   (状态轮询/「开始运行」登录闸) 需要 config 锁就全部排队, 网络一慢
        //   客户端整体冻结。改为先在紧作用域里把登录要用的三个值克隆出来,
        //   锁立刻 drop, 再发 HTTP。与 account_info 2026-08-26 拆锁同款手法。
        let (phone, password, auth_url) = {
            let cfg_lock = self.config.lock();
            let cfg = cfg_lock
                .as_ref()
                .ok_or("auth config missing (config.json ai.endpoint/auth_url/phone)")?;
            if cfg.phone.is_empty() {
                return Err("config.json ai.phone 为空, 请先注册/登录".into());
            }
            if cfg.password.is_empty() {
                return Err("config.json ai.password 为空, 请先注册/登录".into());
            }
            (cfg.phone.clone(), cfg.password.clone(), cfg.auth_url.clone())
        };
        let url = format!("{}/api/auth/login", auth_url.trim_end_matches('/'));
        let body = serde_json::json!({
            "phone": phone,
            "password": password,
        });
        let resp = self
            .client
            .as_ref()
            .ok_or_else(|| "登录通道不可用, 请重启软件再试".to_string())?
            .post(&url).json(&body).send().map_err(|_| "网络连接失败, 请检查网络后重试".to_string())?;
        let status = resp.status();
        let text = resp.text().map_err(|_| "网络连接失败, 请检查网络后重试".to_string())?;
        if !status.is_success() {
            // v5.9.8 (老板 9/18 令): 登录页错误文案禁英文/禁内部代号, 原始返回只进日志
            crate::runtime_log::warn(&format!(
                "[auth] 登录服务返回异常: HTTP {} {}",
                status.as_u16(),
                &text.chars().take(200).collect::<String>()
            ));
            return Err(format!("登录服务暂时不可用 (错误码 {}), 请稍后重试", status.as_u16()));
        }
        let parsed: LoginResp = serde_json::from_str(&text).map_err(|_| {
            crate::runtime_log::warn(&format!(
                "[auth] 登录服务返回无法解析: {}",
                &text.chars().take(200).collect::<String>()
            ));
            "登录服务返回异常, 请稍后重试".to_string()
        })?;
        if parsed.code != 0 {
            // v5.9.8: 云端的业务提示(如"手机号或密码错误")直接给人看; 万一是英文/空, 用人话兜底
            let m = parsed.message.unwrap_or_default();
            let zh = if m.is_empty() || m.chars().any(|c| c.is_ascii_alphabetic()) {
                "手机号或密码不正确".to_string()
            } else {
                m
            };
            return Err(zh);
        }
        let token = parsed.token.ok_or("登录服务返回异常, 请稍后重试")?;

        // 缓存到内存
        {
            let mut s = self.state.lock();
            s.token = Some(CachedToken {
                access: token.clone(),
                obtained_at: Instant::now(),
            });
        } // state 锁 drop

        // 缓存到 config.json (auth_jwt + auth_jwt_at), 下次免登录 24h
        let _ = write_field_to_config("auth_jwt", &token);
        let _ = write_field_to_config("auth_jwt_at", &now_unix().to_string());

        // v5.9.9 (老板 9/18 实测 "暂停后点开始运行提示没登陆" 根因):
        //   旧码只写 state.token + 落盘, **没回写 self.config 内存副本** ——
        //   而 is_logged_in()/auth_status() 读的正是这个副本。
        //   自动重登 (invalidate 清空内存副本 → login_inner) 后: 盘上 JWT 是新的、
        //   内存副本却仍是空的 → "账号已激活"显示正常, 但「开始运行」被登录闸永久拒绝,
        //   只有重启进程才恢复 (07:42 自动重登 → 09:25 起连续 4 次被拒, runtime.log 铁证)。
        //   修: 与 register/login 完全同款 — 登录成功后同步内存副本, 三层状态 (state/内存副本/盘) 一致。
        let new_cfg = {
            let cfg_lock = self.config.lock();
            cfg_lock.as_ref().map(|c| {
                let mut cfg = c.clone();
                cfg.auth_jwt = token.clone();
                cfg.auth_jwt_at = now_unix();
                cfg
            })
        };
        if let Some(cfg) = new_cfg {
            *self.config.lock() = Some(cfg);
        }

        Ok(token)
    }

    /// 拿到套餐状态 (供 UI 显示)
    /// 修复 2026-08-26 老板拍板: 拆分嵌套锁 — 先复制 auth_url → drop 锁 → ensure_token() 内部可安全 lock
    /// BUG-7 (老板 9/5 20:35+): phone 非空 + password 空 (P0 F-1 后常态) + JWT 有缓存 → 不应再判「未登录」,
    ///   应让 ensure_token() 直接用缓存 JWT 去 verify (后端 401 再走前端登录)。
    pub fn account_info(&self) -> Result<Value, String> {
        self.ensure_config_loaded();
        let (auth_url, _has_any_creds) = {
            let cfg_lock = self.config.lock();
            let cfg = cfg_lock.as_ref().ok_or("auth config missing")?;
            // 判定标准: phone + JWT 至少有一个能用来 verify
            let has_any = !cfg.phone.is_empty() || !cfg.auth_jwt.is_empty();
            if !has_any {
                return Err("未登录".into());
            }
            (cfg.auth_url.clone(), has_any)
        }; // cfg_lock drop here, 锁已释放
        let token = self.ensure_token()?;
        let url = format!("{}/api/auth/verify", auth_url.trim_end_matches('/'));
        let resp = self
            .client
            .as_ref()
            .ok_or_else(|| "登录通道不可用, 请重启软件再试".to_string())?
            .get(&url).bearer_auth(&token).send().map_err(|_| "网络连接失败, 请检查网络后重试".to_string())?;
        let status = resp.status();
        let text = resp.text().map_err(|_| "网络连接失败, 请检查网络后重试".to_string())?;
        // v5.8.10: 必须判 HTTP 状态。
        //   旧码把任何响应正文都当成功返回, 于是令牌过期(401)时正文是 {"code":401,...} 没有 account,
        //   上层 account_plan_cached 拿到空 plan → 回落 "std"、active 回落 true →
        //   **付费客户被静默降级成标准版, 而且不提示重新登录**。
        //   这里 401/403 直接作废本地令牌 (下次 ensure_token 会用已存的手机号+密码自动重新登录),
        //   错误原样抛给上层 → 上层保留上次缓存, 不用脏数据覆盖。
        if status.as_u16() == 401 || status.as_u16() == 403 {
            self.invalidate();
            return Err(format!("登录已过期 (错误码 {}), 请重新登录", status.as_u16()));
        }
        if !status.is_success() {
            // v5.9.8 (老板 9/18 令): 原始 body 只进日志, 给上层的错误不带英文/内部代号
            crate::runtime_log::warn(&format!(
                "[auth] 账号服务返回 HTTP {}: {}",
                status.as_u16(),
                &text.chars().take(200).collect::<String>()
            ));
            return Err(format!("服务暂时不可用 (错误码 {}), 请稍后重试", status.as_u16()));
        }
        let parsed: Value = serde_json::from_str(&text).map_err(|_| {
            crate::runtime_log::warn(&format!(
                "[auth] 账号服务返回无法解析: {}",
                &text.chars().take(200).collect::<String>()
            ));
            "服务返回异常, 请稍后重试".to_string()
        })?;
        Ok(parsed)
    }

    /// 作废本地令牌 (内存缓存 + self.config 内存副本 + 落盘)。
    /// v5.8.16 (9/14 P0): 旧码只清了 state.token 与落盘, **漏了 self.config 里的内存副本** ——
    ///   而 ensure_token 第 2 步读的正是这个副本 → 401 → invalidate → 下次又把同一个死令牌
    ///   交出去 → 401 永远循环, 直到进程重启 (老板机实测: 盘上 auth_jwt 已是空,
    ///   仍每 5 秒报一次「登录已过期 (HTTP 401)」)。
    ///   只清令牌, **不清 phone/password** —— 那是自动重登要用的 (退出登录才清)。
    pub fn invalidate(&self) {
        {
            let mut s = self.state.lock();
            s.token = None;
        }
        {
            let mut g = self.config.lock();
            if let Some(cfg) = g.as_mut() {
                cfg.auth_jwt = String::new();
                cfg.auth_jwt_at = 0;
            }
        }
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
    // 9/28 审计: base64 兜底 URL (与 read_config_endpoint/支付/授权端点同口径)
    use base64::Engine as _;
    String::from_utf8_lossy(&base64::engine::general_purpose::STANDARD.decode("aHR0cHM6Ly9kaW5nZGFuZy5hc2lhL3dlY2hhdGJvdC9hdXRo").unwrap_or_default()).into_owned()
}

fn call_wechatbot_auth(method: &str, path: &str, body: Option<&Value>, token: Option<&str>) -> Result<Value, String> {
    let base = read_auth_url();
    let url = format!("{}{}", base.trim_end_matches('/'), path);
    let client = crate::net::client_builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("http client: {}", e))?;
    let mut req = match method {
        "GET" => client.get(&url),
        "POST" => client.post(&url),
        // 理论不可达 (调用点全部写死 GET/POST); 文案按客户可见标准写
        _ => return Err("请求方式不受支持, 请升级软件".to_string()),
    };
    if let Some(b) = body {
        req = req.json(b);
    }
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    let resp = req.send().map_err(|_| "网络连接失败, 请检查网络后重试".to_string())?;
    let status = resp.status();
    let text = resp.text().map_err(|_| "网络连接失败, 请检查网络后重试".to_string())?;
    let parsed: Value = serde_json::from_str(&text).map_err(|_| {
        crate::runtime_log::warn(&format!(
            "[auth] 服务返回无法解析: {}",
            &text.chars().take(200).collect::<String>()
        ));
        "服务返回异常, 请稍后重试".to_string()
    })?;
    if !status.is_success() {
        // v5.9.8 (老板 9/18 令): 客户可见错误禁英文 — 原始返回进日志, 给人的只留错误码
        crate::runtime_log::warn(&format!(
            "[auth] 服务返回 HTTP {}: {}",
            status.as_u16(),
            &text.chars().take(200).collect::<String>()
        ));
        // v5.9.57 (老板 10/13 "点登录卡住"复盘): 401/403 是业务结果不是服务故障,
        //   谎报「服务暂时不可用」会误导排查方向 (10/13 实锤: 401 手机号或密码错误被显示成服务不可用)。
        //   尝试透出服务端中文 message; 英文/空才用兜底文案。
        if status.as_u16() == 401 || status.as_u16() == 403 {
            let m = parsed
                .get("message")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let zh = if !m.is_empty() && !m.chars().any(|c| c.is_ascii_alphabetic()) {
                m
            } else if status.as_u16() == 401 {
                "手机号或密码不正确".to_string()
            } else {
                "没有访问权限, 请重新登录".to_string()
            };
            return Err(zh);
        }
        return Err(format!("服务暂时不可用 (错误码 {}), 请稍后重试", status.as_u16()));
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

pub fn register(phone: &str, sms_code: &str, password: &str, referral_code: Option<&str>) -> Result<Value, String> {
    // v5.14 (老板 8/31 16:56+ 拍板): 推荐码透传给云端 (云端负责建立关系, 首单 20%/续费 10% 返佣)
    //   空 / None 时不送字段 (避免云端误把空串当作有效推荐码)
    //   v5.9.27 (9/23 审计): 字段名改 "ref" — 旧名 "referralCode" 服务端从不读,
    //     推荐关系从上线起就没绑上过 (生产 Users.ReferrerId 全 NULL 实锤); 云端现已两个名都收。
    let mut body = serde_json::json!({
        "phone": phone,
        "smsCode": sms_code,
        "password": password,
    });
    if let Some(code) = referral_code {
        let code = code.trim();
        if !code.is_empty() {
            body["ref"] = serde_json::Value::String(code.to_string());
        }
    }
    let r = call_wechatbot_auth("POST", "/api/auth/register", Some(&body), None)?;

    // 注册成功 → 写 phone + 清空 password 到 config.json (与 login 路径一致, 不持久化明文密码)
    // v5.31 (老板 9/1 10:04+ 拍 A): 修复 P0 F-1 明文密码泄漏 - register 后必须清空密码字段
    if let Some(token) = r.get("token").and_then(|x| x.as_str()) {
        let _ = write_field_to_config("phone", phone);
        let _ = write_field_to_config("password", "");  // P0 F-1 修复: 与 login 路径一致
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
        // P0 F-1: 内存 cfg.password 也清空 (避免 reload 时重新写回明文)
        let new_cfg = {
            let cfg_lock = AUTH_CLIENT.config.lock();
            cfg_lock.as_ref().map(|c| {
                let mut cfg = c.clone();
                cfg.phone = phone.to_string();
                cfg.password = "".to_string();  // P0 F-1 修复: 清空密码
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

/// v5.9.7 (老板 9/17 铁令 "还没有正式登录...不能进行任何的动作"): 后端登录闸。
///   未登录 → 拒绝启动监控 (前端登录页本来也到不了「开始运行」, 这里是防绕过前端入口的兜底)。
/// 判据与 auth_status().logged_in **完全一致** (有手机号 + 有 JWT + JWT < 23h),
///   两处口径不许漂移 —— 前端按 logged_in 显示登录页, 后端按这里放行, 必须是同一把尺子。
pub fn is_logged_in() -> bool {
    let (has_phone, has_jwt, age_h) = {
        let cfg_lock = AUTH_CLIENT.config.lock();
        match cfg_lock.as_ref() {
            Some(c) => (
                !c.phone.is_empty(),
                !c.auth_jwt.is_empty(),
                if c.auth_jwt.is_empty() {
                    -1.0
                } else {
                    (now_unix() - c.auth_jwt_at) as f64 / 3600.0
                },
            ),
            None => (false, false, -1.0),
        }
    };
    has_phone && has_jwt && age_h >= 0.0 && age_h < 23.0
}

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
// ===== v5.6.0 (老板 9/6 拍板): 记住密码 DPAPI 加密存储 =====
// 磁盘格式: "dpapi:<base64(CryptProtectData)>" — Windows CurrentUser 作用域,
//   同机同 Windows 账号才可解 (拷 config.json 到别的机器 = 废数据)。
// 兼容: 老明文无前缀原样通过, 用户下次登录保存时自动迁移为加密。
use base64::Engine as _;

const DPAPI_PREFIX: &str = "dpapi:";

/// 明文 → "dpapi:<b64>"。
/// v5.9.27 (9/23 审计): 加密失败时旧码退回**明文落盘** —— config.json 里躺明文密码,
/// 比"记住密码失效一次"严重得多。现在失败返回空串 = 不记住 (下次手输), 调用方均兼容:
/// password 存空 = 未记住; brain 缓存存空 = 读缓存 miss 重拉。
pub fn dpapi_protect(plain: &str) -> String {
    if plain.is_empty() {
        return String::new();
    }
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    unsafe {
        let mut input = plain.as_bytes().to_vec();
        let data_in = CRYPT_INTEGER_BLOB {
            cbData: input.len() as u32,
            pbData: input.as_mut_ptr(),
        };
        let mut out = CRYPT_INTEGER_BLOB::default();
        let r = CryptProtectData(
            &data_in,
            windows::core::w!("weikeai-auth"),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        );
        if r.is_err() || out.pbData.is_null() || out.cbData == 0 {
            crate::runtime_log::warn("[auth] DPAPI protect 失败 → 本次不落盘 (明文不再退回存储)");
            return String::new();
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize);
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        let _ = windows::Win32::Foundation::LocalFree(
            windows::Win32::Foundation::HLOCAL(out.pbData.cast()),
        );
        format!("{DPAPI_PREFIX}{b64}")
    }
}

/// "dpapi:<b64>" → 明文; 无前缀 (老明文) 原样返回; 解密失败 (换机/换账号) → 空 = 未记住
pub fn dpapi_unprotect(stored: &str) -> String {
    if stored.is_empty() {
        return String::new();
    }
    let Some(b64) = stored.strip_prefix(DPAPI_PREFIX) else {
        return stored.to_string();
    };
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else {
        return String::new();
    };
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    unsafe {
        let mut input = bytes;
        let data_in = CRYPT_INTEGER_BLOB {
            cbData: input.len() as u32,
            pbData: input.as_mut_ptr(),
        };
        let mut out = CRYPT_INTEGER_BLOB::default();
        let r = CryptUnprotectData(
            &data_in,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        );
        if r.is_err() || out.pbData.is_null() || out.cbData == 0 {
            crate::runtime_log::warn("[auth] DPAPI unprotect 失败 (换机/换 Windows 账号?) → 记住密码视为未存");
            return String::new();
        }
        let s = String::from_utf8_lossy(std::slice::from_raw_parts(out.pbData, out.cbData as usize))
            .into_owned();
        let _ = windows::Win32::Foundation::LocalFree(
            windows::Win32::Foundation::HLOCAL(out.pbData.cast()),
        );
        s
    }
}

pub fn save_credentials(phone: &str, password: Option<&str>) -> Result<(), String> {
    // v5.8.16: 客户刚录了新凭据 → 清掉登录失败退避, 让下一次登录立刻真打一次
    //   (否则 30 秒窗口内会把"上一个错误密码"的失败原因原样回给界面, 看着像没生效)
    *AUTH_CLIENT.login_backoff.lock() = None;
    // v5.42+ (老板 9/3 17:55+ 拍板): 改用 auth 子对象写盘, 旧 write_field_to_config 把 phone 写进了 ai 对象 (没人读, 所以 config.json 永远没 credentials)
    // v5.6.0 (老板 9/6 拍板): 密码 DPAPI 加密落盘 (CurrentUser 作用域, 换机/换 Windows 账号不可解), 内存仍持明文供登录链使用
    let _ = write_auth_field_to_config("phone", phone);
    let (stored_pwd, remember_until) = match password {
        Some(p) if !p.is_empty() => {
            let until = now_unix() + 30 * 24 * 3600; // 30 天后过期
            let _ = write_auth_field_to_config("password", &dpapi_protect(p));
            let _ = write_auth_field_to_config_int("remember_until", until);
            (p.to_string(), until)
        }
        _ => {
            let _ = write_auth_field_to_config("password", "");
            let _ = write_auth_field_to_config_int("remember_until", 0);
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

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
fn write_field_to_config_int(field: &str, value: i64) -> std::io::Result<()> {
    let path = crate::screenshot::data_path("config.json");
    // v5.7.7: config.json 可能不存在(移出安装包资源+全新安装) → 缺失/损坏时以空对象起步,
    //   不再 `read_to_string?` 直接失败 (否则首次登录写盘即挂)。
    let mut v: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(ai) = v.get_mut("ai") {
        if let Some(obj) = ai.as_object_mut() {
            obj.insert(field.to_string(), Value::Number(value.into()));
        }
    }
    let out = serde_json::to_string_pretty(&v).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    crate::atomic_write::write_atomic(&path, out.as_bytes())
}

/// v5.3.1 老板 8/26 拍板: 用 config.json 里的 phone + password 自动登录 (remember_login)
pub fn remember_login() -> Result<Value, String> {
    AUTH_CLIENT.ensure_config_loaded();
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

/// A45b (老板 9/5 反馈"记住密码功能失效"): 诊断 — config.json auth 段是否存有 phone
pub fn config_has_phone() -> bool {
    AUTH_CLIENT
        .config
        .lock()
        .as_ref()
        .map(|c| !c.phone.is_empty())
        .unwrap_or(false)
}

/// A45b: 诊断 — config.json auth 段的记住到期时间戳 (None = 未存)
pub fn config_remember_until() -> Option<i64> {
    AUTH_CLIENT.config.lock().as_ref().map(|c| c.remember_until)
}

// ===========================================================================
// 老板 8/26 12:59 拍板: 套餐激活状态 (未激活也能用, 但 AI 回复走兜底)
//   - license_active_cached: 带 60s 内存缓存的激活状态查询
//   - 未激活 → ai.rs 走 fallback 兜底回复, 不调云端 AI
// ===========================================================================

// A26(老板 9/3 拍板 A+B): 兜底文案拟人化 —— 旧 FALLBACK_REPLY 是经典客服机器人模板
//   ("亲/您好/感谢您的耐心等待" 全踩人设红线)。改为多变体原子轮换:
//   保留 &'static str 返回签名 (字符串字面量数组经 rvalue static promotion 为 'static),
//   对调用方 ai.rs L264 / license_status 零侵入。变体均不用句号结尾、不含 亲/您客气了/感谢,
//   不出现 AI/自动/人工/机器人 字样。
const FALLBACK_VARIANTS: &[&str] = &[
    "在的～这会儿没盯电脑 看到就回您",
    "刚没在电脑前 这就看您的消息",
    "在忙点儿小事 稍后仔细回您哈",
];

/// 兜底回复文案 (未激活套餐时 ai_call 用)
/// A26: 每次调用原子计数轮换变体, 同一条文案不会连续发两次 (防模板感穿帮)
pub fn fallback_reply() -> &'static str {
    crate::ai::rot_pick(FALLBACK_VARIANTS)
}

static LICENSE_CACHE: once_cell::sync::Lazy<Mutex<Option<(bool, i64)>>> =
    once_cell::sync::Lazy::new(|| Mutex::new(None));
/// 最近一次服务端明确返回 active=true 的时间戳（24h 离线宽限期基准，防改 hosts 永久白嫖）
static LAST_VERIFIED_ACTIVE_AT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
const OFFLINE_GRACE_SECS: i64 = 24 * 3600;

/// 纯函数判定：当服务端校验失败时，是否仍在 24 小时离线宽限期内（未曾成功校验过或超时则拒绝）。
pub(crate) fn within_offline_grace(last_verified_at: i64, now: i64) -> bool {
    last_verified_at > 0 && now.saturating_sub(last_verified_at) <= OFFLINE_GRACE_SECS
}

/// M2: 档位缓存 (limits.rs 四档额度依据) — 随 license verify 顺带刷新, 60s 一轮
/// plan 取值 = Licenses.Plan 原文 (trial / std_* / pro_* / unl_*; 老值 monthly/yearly 归标准档)
static PLAN_CACHE: once_cell::sync::Lazy<Mutex<Option<(String, i64)>>> =
    once_cell::sync::Lazy::new(|| Mutex::new(None));

/// A37 (修卡死): 后台异步 verify 标志, 防止并发重复触发云端请求
/// 缓存过期 → 直接返回上次值 + spawn 一个后台刷新线程, 调用方永不阻塞
static PLAN_REFRESHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 9/9 仅供单测: 预置档位缓存 (express 节流测试需要过专业版门禁; 生产路径零调用)
#[cfg(test)]
pub fn test_set_plan_cache(plan: &str) {
    *PLAN_CACHE.lock() = Some((plan.to_string(), now_unix()));
}

/// 当前档位字符串 (limits.rs tier() 解析); 未刷新过时先回上次缓存或标准档, verify 由后台线程异步刷
/// 老版 cache miss 同步 HTTP GET (reqwest blocking) 跑在 webview 主线程 → 前端 60s 轮询触发 UI stall
pub fn account_plan_cached() -> String {
    let cache = PLAN_CACHE.lock();
    if let Some((plan, at)) = cache.as_ref() {
        if now_unix() - at < 60 {
            return plan.clone();
        }
    }
    drop(cache);
    // 缓存过期: 用 CAS 抢一次刷新权, 抢到才 spawn 后台 verify; 调用方直接回退值(缓存或 std), 不阻塞
    if PLAN_REFRESHING
        .compare_exchange(false, true, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst)
        .is_ok()
    {
        std::thread::spawn(|| {
            let v = AUTH_CLIENT.account_info();
            let now = now_unix();
            match v {
                Ok(payload) => {
                    let acct = payload.get("data").and_then(|d| d.get("account")).cloned()
                        .or_else(|| payload.get("account").cloned())
                        .unwrap_or(serde_json::Value::Null);
                    let raw = acct.get("plan").and_then(|x| x.as_str()).unwrap_or("");
                    let plan = if raw.is_empty() { "std".to_string() } else { raw.to_lowercase() };
                    *PLAN_CACHE.lock() = Some((plan, now));
                    // 顺手把 active 状态也刷进 license cache, 给 license_active_cached 用
                    // 12-01 安全审计 (fail-open 收紧): 云端已返回 account 对象却**缺 active 字段**
                    //   = 契约异常, 不能当"已激活"放行 (旧版 unwrap_or(true) 等于老服务端/被篡改
                    //   响应都能白拿 AI)。只有整份响应没有 account (未登录/探测失败形态) 才保持乐观,
                    //   那种情况真正的闸门在调用方 (未登录根本走不到付费推理)。
                    let active_parsed = acct
                        .get("active")
                        .map(json_truthy)
                        .unwrap_or_else(|| !acct.is_object());
                    let raw_active = acct.get("active").cloned().unwrap_or(serde_json::Value::Null);
                    crate::runtime_log::info(&format!(
                        "[plan] async verify plan={} active={} ({})",
                        raw, active_parsed,
                        match &raw_active { serde_json::Value::Null => "MISSING".to_string(), x => format!("type={}", type_name_of(x)) },
                    ));
                    *LICENSE_CACHE.lock() = Some((active_parsed, now));
                }
                Err(e) => {
                    crate::runtime_log::err(&format!("[plan] async verify FAIL → 沿用缓存/std: {}", e));
                }
            }
            PLAN_REFRESHING.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }
    // 调用方不阻塞: 返回上次缓存值, 或首次未命中回 std (安全默认: 标准版额度最严格)
    PLAN_CACHE.lock().as_ref().map(|(p, _)| p.clone()).unwrap_or_else(|| "std".to_string())
}

/// 查套餐激活状态 (60s 内存缓存, 避免每次 AI 调用都打云端)
/// true=已激活(正常 AI), false=未激活(兜底回复)
/// A37 (修卡死): 缓存过期不阻塞调用方, 后台 spawn 异步刷新; 调用方立即返回上次值或 true (乐观)
/// 老版缓存失效时同步 HTTP GET 在 webview 主线程 → 启动/60s 轮询/AI 触发都卡 UI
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

    // 缓存失效: 抢一次刷新权, 抢到 spawn 后台 verify; 调用方返回乐观 true (上次缓存或首次默认 true)
    if PLAN_REFRESHING
        .compare_exchange(false, true, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst)
        .is_ok()
    {
        std::thread::spawn(|| {
            let v = AUTH_CLIENT.account_info();
            let now = now_unix();
            match v {
                Ok(payload) => {
                    let acct = payload.get("data").and_then(|d| d.get("account")).cloned()
                        .or_else(|| payload.get("account").cloned())
                        .unwrap_or(serde_json::Value::Null);
                    let raw_active = acct.get("active").cloned().unwrap_or(serde_json::Value::Null);
                    let parsed = acct.get("active").map(json_truthy).unwrap_or(false);
                    crate::runtime_log::info(&format!(
                        "[license] async verify acct.active raw={} ({}) → parsed={} | acct keys={:?}",
                        raw_active,
                        match &raw_active { serde_json::Value::Null => "MISSING".to_string(), x => format!("type={}", type_name_of(x)) },
                        parsed,
                        acct.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(),
                    ));
                    if let Some(plan) = acct.get("plan").and_then(|x| x.as_str()) {
                        if !plan.is_empty() {
                            *PLAN_CACHE.lock() = Some((plan.to_lowercase(), now));
                        }
                    }
                    if parsed {
                        LAST_VERIFIED_ACTIVE_AT.store(now, std::sync::atomic::Ordering::Relaxed);
                    }
                    *LICENSE_CACHE.lock() = Some((parsed, now));
                }
                Err(e) => {
                    let last_ok = LAST_VERIFIED_ACTIVE_AT.load(std::sync::atomic::Ordering::Relaxed);
                    if !within_offline_grace(last_ok, now) {
                        *LICENSE_CACHE.lock() = Some((false, now));
                        crate::runtime_log::err(&format!("[license] async verify FAIL 且已超 24h 宽限期 → 收紧为未激活: {}", e));
                    } else {
                        crate::runtime_log::err(&format!("[license] async verify FAIL (24h 宽限期内沿用缓存): {}", e));
                    }
                }
            }
            PLAN_REFRESHING.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }
    // 12-02 复核审计 (冷启动 fail-open 收紧): 缓存完全没有值时**不再默认放行**。
    //   - test 构建: 保持 true, 单测不依赖真实云端;
    //   - 生产构建: 只有"最近 24h 内云端明确返回过 active=true"才在离线宽限期内放行;
    //     从未校验过 (进程刚起、LAST_VERIFIED_ACTIVE_AT=0) 一律按未激活处理,
    //     后台 spawn 的异步校验通常 1s 内就会写入真值。
    let cached = LICENSE_CACHE.lock().as_ref().map(|(a, _)| *a);
    if let Some(v) = cached {
        return v;
    }
    #[cfg(test)]
    {
        true
    }
    #[cfg(not(test))]
    {
        let last_ok = LAST_VERIFIED_ACTIVE_AT.load(std::sync::atomic::Ordering::Relaxed);
        let ok = within_offline_grace(last_ok, now);
        if !ok {
            crate::runtime_log::warn(
                "[license] 冷启动尚未完成云端校验 → 暂按未激活处理 (后台校验中)",
            );
        }
        ok
    }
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
/// A37 (修卡死): license_active_cached 已改异步, 原版强制刷会触发同步 HTTP 仍卡
/// 改 spawn 后台刷, 调用方拿乐观值, 前端可用 60s 内自轮询拿到真值
pub fn license_refresh_cache() -> bool {
    *LICENSE_CACHE.lock() = None;
    *PLAN_CACHE.lock() = None;
    license_active_cached()
}

/// 当前 license 详细状态 (供前端显示)
pub fn license_status() -> Value {
    let active = license_active_cached();
    serde_json::json!({
        "active": active,
        // A26(老板 9/3 拍板 A+B): FALLBACK_REPLY const 已换成变体池, status 接口取一个代表文案
        "fallback_reply": fallback_reply(),
    })
}

/// 注销 (清 phone + jwt + 内存 token)
/// 修复 2026-08-26 老板拍板: 拆分嵌套锁
pub fn auth_logout_full() -> Result<(), String> {
    AUTH_CLIENT.invalidate();
    // v5.8.10: 连带清运行时缓存 — 旧码只清凭据, PLAN_CACHE/LICENSE_CACHE 还留着上一个账号的
    //   (plan, active) 与 60s 时间戳 → 退出登录后本机仍按上一个账号的付费档位走。
    *PLAN_CACHE.lock() = None;
    *LICENSE_CACHE.lock() = None;
    let _ = write_field_to_config("phone", "");
    let _ = write_field_to_config("auth_jwt", "");
    let _ = write_field_to_config("auth_jwt_at", "0");
    // v5.8.8 (9/13 P1-10 修复): 补清"记住密码"的**落盘**项。
    //   上面三行走的是 write_field_to_config, 它写的是 config.json 的 **ai** 子对象;
    //   而 save_credentials 写的是 **auth** 子对象 (write_auth_field_to_config)。
    //   于是 auth.password (dp1: DPAPI 密文) 与 auth.remember_until 在退出登录后**原样留在盘上**,
    //   下次启动 from_config_json 读回 + remember_login 见 remember_until 未过期且密码非空
    //   → **自动登录回去**。在共享/租借机器上"退出登录"形同虚设。
    //   这里按 save_credentials 的同一组写入函数清, 保证读写同一处。
    let _ = write_auth_field_to_config("password", "");
    let _ = write_auth_field_to_config_int("remember_until", 0);
    let _ = write_auth_field_to_config("phone", "");
    let new_cfg = {
        let cfg_lock = AUTH_CLIENT.config.lock();
        cfg_lock.as_ref().map(|c| {
            let mut cfg = c.clone();
            cfg.phone = "".to_string();
            cfg.password = "".to_string();
            cfg.remember_until = 0;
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

// ===========================================================================
// 推荐有礼 (现金返佣已下架, 注册成功双方各得 500 条·有效期1个月, 12-01 老板令) — 走 wechatbot-auth 4460
//   服务端的 400 message 是给用户看的行为指引, 与 call_wechatbot_auth
//   不同: 这里把中文 message 透传给界面; 英文/原始报错依旧只进日志 (v5.9.8 客户可见禁英文)。
// ===========================================================================
fn call_referral_api(method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let token = AUTH_CLIENT.ensure_token()?;
    let base = read_auth_url();
    let url = format!("{}{}", base.trim_end_matches('/'), path);
    let client = crate::net::client_builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|_| "网络连接失败, 请检查网络后重试".to_string())?;
    let mut req = match method {
        "GET" => client.get(&url),
        "POST" => client.post(&url),
        _ => return Err("请求方式不受支持, 请升级软件".to_string()),
    };
    if let Some(b) = body {
        req = req.json(b);
    }
    let resp = req
        .bearer_auth(&token)
        .send()
        .map_err(|_| "网络连接失败, 请检查网络后重试".to_string())?;
    let status = resp.status();
    let text = resp.text().map_err(|_| "网络连接失败, 请检查网络后重试".to_string())?;
    let parsed: Value = serde_json::from_str(&text).map_err(|_| {
        crate::runtime_log::warn(&format!(
            "[referral] 服务返回无法解析: {}",
            &text.chars().take(200).collect::<String>()
        ));
        "服务返回异常, 请稍后重试".to_string()
    })?;
    if !status.is_success() {
        crate::runtime_log::warn(&format!(
            "[referral] 服务返回 HTTP {}: {}",
            status.as_u16(),
            &text.chars().take(200).collect::<String>()
        ));
        // 优先透传服务端的中文行为指引 (如「已绑定过推荐人, 不能修改」)
        let msg = parsed
            .get("message")
            .and_then(|m| m.as_str())
            .map(str::trim)
            .filter(|m| !m.is_empty() && !m.chars().any(|c| c.is_ascii_alphabetic()));
        return Err(msg.map(String::from).unwrap_or_else(|| {
            format!("服务暂时不可用 (错误码 {}), 请稍后重试", status.as_u16())
        }));
    }
    Ok(parsed)
}

/// 我的推荐码 (GET /api/referral/summary)
pub fn referral_summary() -> Result<Value, String> {
    call_referral_api("GET", "/api/referral/summary", None)
}

/// 补绑推荐人 (注册时没填的老用户; 云端校验: 已绑过/已有付费记录都会拒绝)
pub fn referral_bind(code: &str) -> Result<Value, String> {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return Err("请先输入推荐码".to_string());
    }
    let body = serde_json::json!({ "code": trimmed });
    call_referral_api("POST", "/api/referral/bind", Some(&body))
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

    /// v5.8.16 P0 回归: 造一个形状正确的 JWT (只签名不验签, 这里够用)
    fn make_jwt(exp: i64) -> String {
        use base64::Engine;
        let e = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let header = e.encode(br#"{"alg":"HS256","typ":"JWT"}"#);
        let payload = e.encode(
            format!(r#"{{"user_id":7,"phone":"13800000000","exp":{}}}"#, exp).as_bytes(),
        );
        format!("{}.{}.c2ln", header, payload)
    }

    #[test]
    fn jwt_exp_reads_exp_claim() {
        assert_eq!(jwt_exp(&make_jwt(1_900_000_000)), Some(1_900_000_000));
        // 结构不对一律 None (不 panic)
        assert_eq!(jwt_exp("not-a-jwt"), None);
        assert_eq!(jwt_exp("a.b"), None);
        assert_eq!(jwt_exp(""), None);
        // 有 payload 但没 exp
        use base64::Engine;
        let p = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(br#"{"sub":"1"}"#);
        assert_eq!(jwt_exp(&format!("h.{}.s", p)), None);
    }

    /// 这是本次 P0 的核心断言: 过期令牌必须被判为不可用, 否则客户机 24h 后永久 401
    #[test]
    fn token_usable_honours_expiry_and_skew() {
        let now = now_unix();
        assert!(token_usable(&make_jwt(now + 3600)));
        assert!(!token_usable(&make_jwt(now - 1)), "已过期令牌必须不可用");
        assert!(
            !token_usable(&make_jwt(now + 60)),
            "距过期不足余量的令牌应提前换新"
        );
        // 解不出 exp → 保持老行为 (交给服务端 401 + with_token_retry 兜底)
        assert!(token_usable("garbage"));
    }

    #[test]
    fn is_auth_failure_matches_401_shapes() {
        // 老板机实测原文
        assert!(is_auth_failure("quota HTTP 401: 令牌无效或已过期: jwt expired"));
        assert!(is_auth_failure("ai HTTP 403: forbidden"));
        assert!(is_auth_failure("登录已过期 (HTTP 401), 请重新登录"));
        // 网络/业务错误不得被当成认证失败 (否则会多做一次无谓登录)
        assert!(!is_auth_failure("ai send: connection reset by peer"));
        assert!(!is_auth_failure("quota HTTP 500: quota_query_failed"));
    }
}
#[cfg(test)]
mod dpapi_tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip() {
        let secret = "lijing1005";
        let stored = dpapi_protect(secret);
        assert!(stored.starts_with("dpapi:"), "存储格式应带 dpapi: 前缀, got: {stored}");
        assert!(!stored.contains(secret), "密文不得包含明文片段");
        assert_eq!(dpapi_unprotect(&stored), secret, "roundtrip 必须还原明文");
    }

    #[test]
    fn dpapi_legacy_plaintext_passthrough() {
        // 老明文无前缀 → 原样通过 (兼容存量 config.json)
        assert_eq!(dpapi_unprotect("old_plain_pwd"), "old_plain_pwd");
        assert_eq!(dpapi_unprotect(""), "");
        assert_eq!(dpapi_protect(""), "");
    }
}

#[cfg(test)]
mod security_hardening_tests {
    use super::*;

    #[test]
    fn release_mode_blocks_non_official_custom_urls() {
        let (ep, auth) = AuthConfig::resolve_service_urls(
            Some("http://127.0.0.1:9999/fake".into()),
            Some("http://127.0.0.1:9999/auth".into()),
            false,
        );
        assert!(ep.starts_with("https://dingdang.asia/"), "生产模式必须拒绝本地假 endpoint: {ep}");
        assert!(auth.starts_with("https://dingdang.asia/"), "生产模式必须拒绝本地假 auth_url: {auth}");

        let (ep_dev, auth_dev) = AuthConfig::resolve_service_urls(
            Some("http://127.0.0.1:9999/fake".into()),
            Some("http://127.0.0.1:9999/auth".into()),
            true,
        );
        assert_eq!(ep_dev, "http://127.0.0.1:9999/fake");
        assert_eq!(auth_dev, "http://127.0.0.1:9999/auth");
    }

    #[test]
    fn offline_grace_enforces_24h_window_and_rejects_unverified() {
        assert!(!within_offline_grace(0, 100_000), "从未成功校验过不得放行");
        assert!(within_offline_grace(100_000, 100_000 + 3600), "24h 内允许宽限");
        assert!(!within_offline_grace(100_000, 100_000 + OFFLINE_GRACE_SECS + 1), "超过 24h 必须收紧");
    }

    /// 12-01: 官方域名白名单 — 只认 https + dingdang.asia 及其子域, 且挡 userinfo 伪装。
    #[test]
    fn official_service_url_whitelist_rejects_lookalikes() {
        assert!(is_official_service_url("https://dingdang.asia/ai-proxy"));
        assert!(is_official_service_url("https://DingDang.Asia/wechatbot/auth"));
        assert!(is_official_service_url("https://www.dingdang.asia:8443/x"));
        assert!(!is_official_service_url("http://dingdang.asia/ai-proxy"), "明文 http 不得放行");
        assert!(!is_official_service_url("https://evil.com/dingdang.asia"), "域名后缀伪装必须拒");
        assert!(!is_official_service_url("https://dingdang.asia.evil.com/x"), "前缀伪装必须拒");
        assert!(!is_official_service_url("https://dingdang.asia@evil.com/x"), "userinfo 伪装必须拒");
        assert!(!is_official_service_url("https://127.0.0.1:9999/x"), "本地假服务器必须拒");
        assert!(!is_official_service_url(""), "空串不是官方地址");
    }
}
