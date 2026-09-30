// gzh.rs - 微信公众号模块 客户端云代理 (P2 2026-09-30, 老板令「打包装机我测试」)
//   云端 API 契约真值: docs/gzh-p1-contract-20260930.md §3 — wechatbot-auth 网关 /api/gzh/* 全挂 JWT。
//   纪律:
//   · 零平行实现: 凭证走 AUTH_CLIENT.with_token_retry (401/403 自愈重登与 brain/limits 同语义),
//     基址走 auth_base_url (config ai.auth_url, 默认域名 b64 藏在 auth.rs)。
//   · 客户端零新增存储: 「已发布」勾选态 = 拉云端 GzhKb 比对 (云端唯一真值)。本地 manual 库 q 唯一
//     (kb.rs upsert 按 q 命中替换), 按 q 匹配干净; **auto(学习层)条目永不上云** — 方案 4.1 红线,
//     UI 连勾选框都不给 (勾选项只从 kb_list 出)。
//   · 发布是显式动作: kb 增删改后必须 tenant/publish, 云端 KbVersion+1 → 桥 ≤5min/invalidate 生效。
use serde_json::{json, Value};

const HTTP_TIMEOUT_SECS: u64 = 15;
const UPSERT_BATCH: usize = 50; // 云 API 面闸 (契约 §3: ≤50 条/批)
const DELETE_BATCH: usize = 100;
const KB_PAGE: i64 = 200; // 拉全量分页 (云侧 limit 钳 ≤200)
const KB_MAX_PAGES: usize = 20; // 20×200 远超云 2000 条上限, 防分页 bug 死循环

fn request(method: &str, path: &str, body: Option<&Value>) -> Result<(u16, String), String> {
    let base = crate::auth::AUTH_CLIENT.auth_base_url()?;
    let url = format!("{}{}", base.trim_end_matches('/'), path);
    let body = body.cloned();
    let m = method.to_string();
    crate::auth::AUTH_CLIENT.with_token_retry(move |token| {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(HTTP_TIMEOUT_SECS))
            .build()
            .map_err(|e| format!("gzh http build: {e}"))?;
        let mut req = match m.as_str() {
            "GET" => client.get(&url),
            "POST" => client.post(&url),
            other => return Err(format!("gzh bad method {other}")),
        };
        req = req.bearer_auth(token);
        if let Some(b) = &body {
            req = req.json(b);
        }
        let resp = req.send().map_err(|e| format!("gzh {m} send: {e}"))?;
        let status = resp.status().as_u16();
        let text = resp.text().map_err(|e| format!("gzh {m} read: {e}"))?;
        Ok((status, text))
    })
}

/// 成功判据 = HTTP 2xx 且 body.success==true; 其余把云端 error/message 冒泡给 UI (不吞)。
fn call(method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let (status, text) = request(method, path, body)?;
    let v: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({ "raw": text }));
    if status >= 200 && status < 300 && v.get("success").and_then(|s| s.as_bool()) == Some(true) {
        return Ok(v);
    }
    let msg = v
        .get("message")
        .or_else(|| v.get("error"))
        .and_then(|s| s.as_str())
        .unwrap_or("云端返回失败")
        .to_string();
    Err(format!("HTTP {status}: {msg}"))
}

pub fn tenants_list() -> Result<Vec<Value>, String> {
    let v = call("GET", "/api/gzh/tenants", None)?;
    Ok(v.get("data").and_then(|d| d.as_array()).cloned().unwrap_or_default())
}

pub fn industries() -> Result<Vec<Value>, String> {
    let v = call("GET", "/api/gzh/industries", None)?;
    Ok(v.get("data").and_then(|d| d.as_array()).cloned().unwrap_or_default())
}

/// keywords 归一: 本地 KbEntry.keywords 是数组, 云 GzhKb.Keywords 是逗号分隔字符串 (契约 §1)
fn normalize_keywords(v: &Value) -> String {
    match v {
        Value::Array(arr) => arr
            .iter()
            .filter_map(|x| x.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(","),
        Value::String(s) => s.clone(),
        _ => String::new(),
    }
}

/// channels 归一 (渠道维度 2026-09-29): 合法 = 小写字母/数字 token 逗号分隔, 等价正则
/// ^[a-z0-9]+(,[a-z0-9]+)*$ (如 "gzh" / "gzh,qywx"; 无 regex crate, 逐字符判)。
/// 非法/缺省/非字符串 → "gzh" (与桥 normalizeTenant 缺省语义一致: 不带渠道=公众号可见)。
fn normalize_channels(v: Option<&Value>) -> String {
    if let Value::String(s) = v.unwrap_or(&Value::Null) {
        if !s.is_empty()
            && s.split(',').all(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
        {
            return s.clone();
        }
    }
    "gzh".to_string()
}

/// 上云条目清洗: q/a 必非空, q≤500/a≤2000 字 (云端也会再闸, 本地先滤免得整批被拒);
/// 返回 payload 元素 [{q,a,keywords,channels}] — id 不在本功能使用 (客户端按 q upsert)。
fn entries_payload(entries: &[Value]) -> Vec<Value> {
    entries
        .iter()
        .filter_map(|e| {
            let q = e.get("q").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            let a = e.get("a").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            if q.is_empty() || a.is_empty() { return None; }
            Some(json!({ "q": q, "a": a, "keywords": normalize_keywords(e.get("keywords").unwrap_or(&Value::Null)), "channels": normalize_channels(e.get("channels")) }))
        })
        .collect()
}

fn chunk<T: Clone>(v: &[T], n: usize) -> Vec<&[T]> {
    if v.is_empty() { return vec![]; }
    v.chunks(n.max(1)).collect()
}

/// 已发布行裁剪 (纯函数, published 用): UI 用 q 匹配勾选态, id 供取消勾选删除;
/// channels 原样透传 (云旧行缺该列 → null, 不造假值)。
fn published_row(r: &Value) -> Value {
    json!({ "id": r.get("id"), "q": r.get("q"), "channels": r.get("channels") })
}

/// 已发布集: 分页拉全 → [{id,q,channels}]。UI 用 q 匹配勾选态, id 供取消勾选删除。
pub fn published(tenant_id: i64) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for page in 0..KB_MAX_PAGES as i64 {
        let path = format!("/api/gzh/kb?tenant_id={}&offset={}&limit={}", tenant_id, page * KB_PAGE, KB_PAGE);
        let v = call("GET", &path, None)?;
        let rows = v.get("data").and_then(|d| d.get("rows")).and_then(|r| r.as_array()).cloned().unwrap_or_default();
        let total = v.get("data").and_then(|d| d.get("total")).and_then(|t| t.as_i64()).unwrap_or(0);
        for r in rows.iter() {
            out.push(published_row(r));
        }
        if (page + 1) * KB_PAGE >= total || rows.is_empty() { return Ok(out); }
    }
    Err("gzh kb 分页超限 (条目数与 total 不一致?)".into())
}

/// 一次同步 = 增/改推送 + 取消勾选删除 + 显式发布。counts 原样聚合云响应。
pub fn kb_sync(tenant_id: i64, entries: Vec<Value>, remove_ids: Vec<i64>) -> Result<Value, String> {
    let payload = entries_payload(&entries);
    let mut inserted = 0i64;
    let mut replaced = 0i64;
    let mut unchanged = 0i64;
    for b in chunk(&payload, UPSERT_BATCH) {
        let v = call("POST", "/api/gzh/kb/upsert", Some(&json!({ "tenant_id": tenant_id, "entries": b })))?;
        inserted += v.get("inserted").and_then(|x| x.as_i64()).unwrap_or(0);
        replaced += v.get("replaced").and_then(|x| x.as_i64()).unwrap_or(0);
        unchanged += v.get("unchanged").and_then(|x| x.as_i64()).unwrap_or(0);
    }
    let mut deleted = 0i64;
    for b in chunk(&remove_ids, DELETE_BATCH) {
        let v = call("POST", "/api/gzh/kb/delete", Some(&json!({ "tenant_id": tenant_id, "ids": b })))?;
        deleted += v.get("deleted").and_then(|x| x.as_i64()).unwrap_or(0);
    }
    let pv = call("POST", "/api/gzh/tenant/publish", Some(&json!({ "id": tenant_id })))?;
    Ok(json!({
        "inserted": inserted, "replaced": replaced, "unchanged": unchanged, "deleted": deleted,
        "kb_version": pv.get("kb_version"),
    }))
}

pub fn tenant_save(
    id: Option<i64>,
    name: String,
    original_id: String,
    msg_token: String,
    appid: String,
    appsecret: String,
    config: Value,
) -> Result<Value, String> {
    let v = call("POST", "/api/gzh/tenant/save", Some(&json!({
        "id": id, "name": name, "original_id": original_id, "msg_token": msg_token,
        "appid": appid, "appsecret": appsecret, "config": config,
    })))?;
    Ok(json!({ "id": v.get("id"), "code": v.get("code"), "callback_url": v.get("callback_url") }))
}

pub fn tenant_delete(id: i64) -> Result<Value, String> {
    call("POST", "/api/gzh/tenant/delete", Some(&json!({ "id": id })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_keywords_array_and_string() {
        assert_eq!(normalize_keywords(&json!(["年卡", " 价格 ", ""])), "年卡,价格");
        assert_eq!(normalize_keywords(&json!("年卡,价格")), "年卡,价格");
        assert_eq!(normalize_keywords(&Value::Null), "");
        assert_eq!(normalize_keywords(&json!(42)), "");
    }

    #[test]
    fn entries_payload_filters_bad_and_maps_keywords() {
        let in_ = vec![
            json!({ "q": "年卡多少钱", "a": "488起", "keywords": ["年卡", "多少钱"] }),
            json!({ "q": "  ", "a": "空q被滤", "keywords": [] }),
            json!({ "q": "空a被滤", "a": "", "keywords": [] }),
            json!({ "q": "无keywords字段", "a": "x", }),
        ];
        let out = entries_payload(&in_);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0]["keywords"], "年卡,多少钱");
        assert_eq!(out[1]["keywords"], "");
        assert_eq!(out[0]["q"], "年卡多少钱");
    }

    #[test]
    fn chunk_boundaries() {
        let v: Vec<i64> = (0..101).collect();
        let c = chunk(&v, 50);
        assert_eq!(c.len(), 3);
        assert_eq!(c[2].len(), 1);
        assert!(chunk(&Vec::<i64>::new(), 50).is_empty());
        // 单批内整批直通
        assert_eq!(chunk(&[1i64, 2, 3], 50).len(), 1);
    }

    #[test]
    fn entries_payload_channels_passthrough_and_fallback() {
        let in_ = vec![
            json!({ "q": "双渠道问答", "a": "x", "keywords": ["k"], "channels": "gzh,qywx" }), // 合法: 逗号分隔小写token
            json!({ "q": "企微专用", "a": "x", "keywords": ["k"], "channels": "qywx" }),       // 合法: 单 token
            json!({ "q": "大写非法", "a": "x", "keywords": ["k"], "channels": "GZH" }),        // 非法 → gzh
            json!({ "q": "空段非法", "a": "x", "keywords": ["k"], "channels": "gzh," }),       // 非法 → gzh
            json!({ "q": "中文非法", "a": "x", "keywords": ["k"], "channels": "企业微信" }),    // 非法 → gzh
            json!({ "q": "非串非法", "a": "x", "keywords": ["k"], "channels": 7 }),            // 非法 → gzh
            json!({ "q": "缺省", "a": "x", "keywords": ["k"] }),                               // 缺省 → gzh
        ];
        let out = entries_payload(&in_);
        assert_eq!(out.len(), 7);
        assert_eq!(out[0]["channels"], "gzh,qywx");
        assert_eq!(out[1]["channels"], "qywx");
        for i in 2..7 {
            assert_eq!(out[i]["channels"], "gzh", "idx {}", i);
        }
        // 既有三键形状不回归
        assert_eq!(out[0]["keywords"], "k");
        assert_eq!(out[0]["q"], "双渠道问答");
    }

    #[test]
    fn published_row_shape_adds_channels_only() {
        let row = published_row(&json!({ "id": 7, "q": "年卡多少钱", "channels": "gzh,qywx", "a": "488", "priority": 3 }));
        assert_eq!(row["id"], 7);
        assert_eq!(row["q"], "年卡多少钱");
        assert_eq!(row["channels"], "gzh,qywx");
        // 行仍只裁 id/q(/channels), 其余列不进 UI
        assert!(row.get("a").is_none());
        assert!(row.get("priority").is_none());
        // 云旧行无 channels 列 → null 透传, 不造假值
        let legacy = published_row(&json!({ "id": 1, "q": "旧行" }));
        assert!(legacy.get("channels").unwrap().is_null());
    }
}
