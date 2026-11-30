// payment.rs - 虎皮椒支付客户端 (走 wechatbot-payment 4470)
// 老板 8/25 拍板: 套餐 ¥39 / ¥99 / ¥299, 走虎皮椒微信支付
// 所有调用都依赖 wechatbot-auth 4460 颁发的 HS256 JWT (auth_jwt)
// A38 (发布安全): 默认 payment_url base64 编码, 防 strings 静态提取品牌/云端
use serde_json::Value;
use std::time::Duration;

const DEFAULT_PAYMENT_URL_B64: &str = "aHR0cHM6Ly9kaW5nZGFuZy5hc2lhL3dlY2hhdGJvdC9wYXltZW50";

fn b64_dec(s: &str) -> String {
    use base64::Engine;
    String::from_utf8_lossy(&base64::engine::general_purpose::STANDARD.decode(s).unwrap_or_default()).into_owned()
}

fn read_payment_url() -> String {
    let path = crate::screenshot::data_path("config.json");
    if let Ok(s) = std::fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(p) = v.get("payment_url").and_then(|x| x.as_str()) {
                return p.to_string();
            }
        }
    }
    b64_dec(DEFAULT_PAYMENT_URL_B64)
}

fn read_auth_jwt() -> Option<String> {
    // 1) 内存缓存
    if let Some(tok) = &crate::auth::AUTH_CLIENT.state.lock().token {
        return Some(tok.access.clone());
    }
    // 2) config.json
    let path = crate::screenshot::data_path("config.json");
    if let Ok(s) = std::fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(ai) = v.get("ai") {
                if let Some(jwt) = ai.get("auth_jwt").and_then(|x| x.as_str()) {
                    if !jwt.is_empty() {
                        return Some(jwt.to_string());
                    }
                }
            }
        }
    }
    None
}

fn call_wechatbot_payment(method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let base = read_payment_url();
    let url = format!("{}{}", base.trim_end_matches('/'), path);
    let token = read_auth_jwt().ok_or_else(|| "未登录: 请先登录".to_string())?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("http client: {}", e))?;
    let mut req = match method {
        "GET" => client.get(&url),
        "POST" => client.post(&url),
        _ => return Err(format!("unsupported method: {}", method)),
    };
    req = req.bearer_auth(&token);
    if let Some(b) = body {
        req = req.json(b);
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

pub fn get_plans() -> Result<Value, String> {
    let base = read_payment_url();
    let url = format!("{}/api/payment/plans", base.trim_end_matches('/'));
    // plans 公开端点, 不需要 JWT
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("http client: {}", e))?;
    let resp = client.get(&url).send().map_err(|e| format!("send: {}", e))?;
    let status = resp.status();
    let text = resp.text().map_err(|e| format!("read: {}", e))?;
    let parsed: Value = serde_json::from_str(&text).map_err(|e| format!("parse: {} body={}", e, &text.chars().take(200).collect::<String>()))?;
    if !status.is_success() {
        return Err(format!("HTTP {}: {}", status.as_u16(), &text.chars().take(200).collect::<String>()));
    }
    Ok(parsed)
}

pub fn create_order(plan: &str, qty: Option<u32>) -> Result<Value, String> {
    // 12-01 定价终令: 加油包可选数量 1-99 (服务端 packQtyFor 硬校验, 客户端只透传)。
    //   订阅单 qty 一律不带 (None → 服务端缺省 1, 与旧行为逐字一致)。
    let mut body = serde_json::json!({ "plan": plan });
    if let Some(q) = qty {
        body["qty"] = serde_json::json!(q);
    }
    call_wechatbot_payment("POST", "/api/payment/create-order", Some(&body))
}

/// M3 (老板 9/9 完善升级逻辑): 升级/续费报价 — 服务端算动作 (new/renew/buyup/upgrade/reject) + 实付金额
pub fn get_quote(plan: &str) -> Result<Value, String> {
    let enc = plan.replace(' ', "%20");
    call_wechatbot_payment("GET", &format!("/api/payment/quote?plan={}", enc), None)
}

pub fn get_license() -> Result<Value, String> {
    call_wechatbot_payment("GET", "/api/payment/license", None)
}

pub fn get_orders() -> Result<Value, String> {
    call_wechatbot_payment("GET", "/api/payment/orders", None)
}
/// 激活码兑换 (上市批 9/18): 卡密由运营发放, 用户在「账号」页输入兑换。
///   服务端 400 的 message 是中文行为指引 (如「这个激活码已被使用」), 直接透传;
///   其余 (网络/底层) 一律统一中文话术, 不暴露原始报错 (v5.9.8 客户可见禁英文)。
pub fn redeem_code(code: &str) -> Result<Value, String> {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return Err("请先输入激活码".to_string());
    }
    let body = serde_json::json!({ "code": trimmed });
    match call_wechatbot_payment("POST", "/api/payment/redeem", Some(&body)) {
        Ok(v) => Ok(v),
        Err(raw) => {
            // 错误格式 "HTTP <状态>: <body>" → 取服务端 JSON 里的中文 message 给用户
            let msg = raw
                .split_once("HTTP ")
                .and_then(|(_, rest)| rest.split_once(": "))
                .and_then(|(_, body)| serde_json::from_str::<Value>(body).ok())
                .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(String::from))
                .map(|m| m.trim().to_string())
                .filter(|m| !m.is_empty());
            Err(msg.unwrap_or_else(|| {
                "兑换失败, 请检查网络后重试; 若持续失败请联系客服 (激活码未消耗)".to_string()
            }))
        }
    }
}
