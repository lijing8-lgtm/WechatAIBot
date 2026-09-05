// Auth debug probe: replicate the failing [plan] async verify path.
// Loads config.json from EXE dir, mimics ensure_token + account_info,
// prints every error string we see so we can pinpoint the source of "未登录".
use std::time::{Duration, Instant};

#[path = "../src/screenshot.rs"]
mod screenshot;

#[derive(Debug)]
struct CachedToken {
    access: String,
    obtained_at: Instant,
}

#[derive(Debug)]
struct AuthConfig {
    endpoint: String,
    auth_url: String,
    phone: String,
    password: String,
    #[allow(dead_code)]
    license_key: String,
    #[allow(dead_code)]
    hwid: String,
    auth_jwt: String,
    auth_jwt_at: i64,
    #[allow(dead_code)]
    remember_until: i64,
}

const DEFAULT_ENDPOINT_B64: &str = "aHR0cHM6Ly9kaW5nZGFuZy5hc2lhL2xpY2Vuc2Utc2VydmVy";
const DEFAULT_AUTH_URL_B64: &str = "aHR0cHM6Ly9kaW5nZGFuZy5hc2lhL3dlY2hhdGJvdC9hdXRo";

fn decode_b64(s: &str) -> String {
    use std::str;
    let bytes = match (0..s.len()).step_by(4).fold(Vec::new(), |mut acc, i| {
        let chunk = &s[i..std::cmp::min(i + 4, s.len())];
        let pad = chunk.len();
        let chunk = format!("{}{}", chunk, "===".get(..4 - pad).unwrap_or(""));
        match base64_decode(&chunk) {
            Ok(v) => { acc.extend(v); acc }
            Err(_) => acc,
        }
    }) {
        v => v,
    };
    str::from_utf8(&bytes).unwrap_or("").trim_end_matches('\0').to_string()
}

fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    // Minimal base64 decoder for the obfuscation constants
    let chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut buf: u32 = 0;
    let mut bits = 0;
    for &b in bytes {
        if b == b'=' { break; }
        let v = chars.find(b as char).ok_or_else(|| "bad char".to_string())? as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

fn now_unix() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

fn load_config() -> Option<AuthConfig> {
    let path = screenshot::data_path("config.json");
    println!("[probe] config path: {}", path.display());
    let s = std::fs::read_to_string(&path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&s).ok()?;
    let ai = v.get("ai");
    let auth = v.get("auth");
    let g_str = |node: Option<&serde_json::Value>, key: &str| -> Option<String> {
        node.and_then(|n| n.get(key)).and_then(|x| x.as_str()).map(|s| s.to_string())
    };
    let g_int = |node: Option<&serde_json::Value>, key: &str| -> Option<i64> {
        node.and_then(|n| n.get(key)).and_then(|x| x.as_i64())
    };
    Some(AuthConfig {
        endpoint: g_str(ai, "endpoint").unwrap_or_else(|| decode_b64(DEFAULT_ENDPOINT_B64)),
        auth_url: g_str(ai, "auth_url").unwrap_or_else(|| decode_b64(DEFAULT_AUTH_URL_B64)),
        phone: g_str(auth, "phone").or_else(|| g_str(ai, "phone")).unwrap_or_default(),
        password: g_str(auth, "password").or_else(|| g_str(ai, "password")).unwrap_or_default(),
        license_key: g_str(ai, "license_key").unwrap_or_default(),
        hwid: g_str(ai, "hwid").unwrap_or_default(),
        auth_jwt: g_str(auth, "auth_jwt").or_else(|| g_str(ai, "auth_jwt")).unwrap_or_default(),
        auth_jwt_at: g_int(auth, "auth_jwt_at").or_else(|| g_int(ai, "auth_jwt_at")).unwrap_or(0),
        remember_until: g_int(auth, "remember_until").or_else(|| g_int(ai, "remember_until")).unwrap_or(0),
    })
}

fn ensure_token(cfg: &AuthConfig, state_token: &mut Option<CachedToken>) -> Result<String, String> {
    if let Some(tok) = state_token.as_ref() {
        if tok.obtained_at.elapsed() < Duration::from_secs(23 * 3600) {
            return Ok(tok.access.clone());
        }
    }
    // BUG-7 fix mirror: if JWT present, return it regardless of auth_jwt_at parseability
    if !cfg.auth_jwt.is_empty() {
        *state_token = Some(CachedToken { access: cfg.auth_jwt.clone(), obtained_at: Instant::now() });
        return Ok(cfg.auth_jwt.clone());
    }
    Err("no JWT in config".into())
}

fn account_info(cfg: &AuthConfig) -> Result<serde_json::Value, String> {
    // Mirror of auth.rs:328-343
    if cfg.phone.is_empty() {
        return Err("未登录".into());
    }
    let token = ensure_token(cfg, &mut None)?;
    let url = format!("{}/api/auth/verify", cfg.auth_url.trim_end_matches('/'));
    println!("[probe] GET {}", url);
    let resp = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap()
        .get(&url).bearer_auth(&token).send().map_err(|e| format!("verify send: {}", e))?;
    let status = resp.status();
    let text = resp.text().map_err(|e| format!("verify read: {}", e))?;
    println!("[probe] HTTP {} body={}", status, &text.chars().take(300).collect::<String>());
    if !status.is_success() {
        return Err(format!("verify HTTP {}: {}", status.as_u16(), &text.chars().take(200).collect::<String>()));
    }
    let parsed: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("verify parse: {} body={}", e, &text.chars().take(200).collect::<String>()))?;
    Ok(parsed)
}

fn main() {
    println!("[probe] === auth debug probe ===");
    let cfg = load_config();
    let cfg = match cfg {
        Some(c) => c,
        None => { eprintln!("[probe] FAIL: load_config returned None"); return; }
    };
    println!("[probe] phone = '{}' (len={})", cfg.phone, cfg.phone.len());
    println!("[probe] auth_url = {}", cfg.auth_url);
    println!("[probe] endpoint = {}", cfg.endpoint);
    println!("[probe] auth_jwt present = {} ({}B), age = {}s", !cfg.auth_jwt.is_empty(), cfg.auth_jwt.len(), now_unix() - cfg.auth_jwt_at);
    let r = account_info(&cfg);
    match r {
        Ok(v) => println!("[probe] PASS: {:?}", v),
        Err(e) => println!("[probe] ERR: {}", e),
    }
}
