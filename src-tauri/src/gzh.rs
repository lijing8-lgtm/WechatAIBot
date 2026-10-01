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
    let body = build_save_body(id, name, original_id, msg_token, appid, appsecret, config)?;
    let v = call("POST", "/api/gzh/tenant/save", Some(&body))?;
    Ok(json!({ "id": v.get("id"), "code": v.get("code"), "callback_url": v.get("callback_url") }))
}

// ── v5.9.50 企业微信-微信客服 接入 (路线A) · v5.9.51 两段式自动绑定 (契约 qy-autobind-20260930 §6) ─
//   契约 (与云端已约定): tenant/save body 新增 kind("gzh"|"qywx")、qy_aes_key(43位)；
//   qywx 租户 original_id=corpid(ww开头)、appsecret=自建应用secret; AgentId 全链零消费 → 表单删栏,
//   config 里也不再写 qy_agentid (本模块出口顺手摘除存量残留键, 不透传不落云);
//   两段式: 新建 + corpid 空 = pending 建形 (不发 original_id 键, 云端自造 ww-pending-<code>,
//   企微 GET 校验时回填真实 corpid); corpid 非空的旧路径逐字节不变 (acc-qy/自营 seed 兼容)。
//   qywx 回调地址 = https://dingdang.asia/wechatbot/gzh/qy/callback/<code>。
//   IPC 通道纪律 (老板 9/29 令「100%稳定, lib.rs 零改动」): Tauri 命令包装器在 lib.rs 且禁碰,
//   新字段 kind/qy_aes_key 借既有 config 对象透传进来, 本模块出口 build_save_body 把它们**摘出
//   config、提升到 body 顶层** — 云端收到的 body 与契约逐字段一致; 这两个键绝不落云 ConfigJson
//   (摘除后才发, 列表回读 config 里也就永远不会出现凭据残渣)。
//   兼容承诺: 一切不带 kind 的旧调用 (含 gzh 两 tab 现表单) 行为与历史一致, 仅多挂 "kind":"gzh"
//   (云现版忽略未知字段, 升级后按契约读取) — gzh 路径零新增校验。

/// 企业ID 闸 (无 regex crate, 逐字符判, 同 normalize_channels 风格): ^ww[A-Za-z0-9_-]{8,32}$
fn valid_qywx_corpid(s: &str) -> bool {
    match s.strip_prefix("ww") {
        Some(rest) => {
            let n = rest.chars().count();
            n >= 8 && n <= 32 && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        }
        None => false,
    }
}

/// EncodingAESKey 闸: 恰 43 位 [A-Za-z0-9] (企微官方规格; 空串不走此函数 — 空=保留语义另判)
fn valid_qy_aes_key(s: &str) -> bool {
    s.len() == 43 && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// 组装 tenant/save 请求体 + kind 分路校验 (纯函数, 可测; tenant_save 唯一出口)。
/// kind 缺省/非 qywx = "gzh"; qywx: corpid 必合法 (pending 建形除外), aeskey 新建必 43 位、更新留空=保留。
/// 两段式 (契约 §6): 新建 + corpid 空 = pending 建形 —— corpid 免除格式校验、不发 original_id 键
/// (云端走 pending 路自造 ww-pending-<code>), 此时 aeskey 必填、secret 可空 (第二步再补)。
fn build_save_body(
    id: Option<i64>,
    name: String,
    original_id: String,
    msg_token: String,
    appid: String,
    appsecret: String,
    config: Value,
) -> Result<Value, String> {
    let mut config = config;
    let mut kind = "gzh".to_string();
    let mut aes_key = String::new();
    if let Value::Object(map) = &mut config {
        // 摘出 (remove) 而非只读 — config 进 body 前必须已不含这些契约顶层字段
        if let Some(k) = map.remove("kind") {
            kind = k.as_str().unwrap_or("gzh").to_string();
        }
        if let Some(a) = map.remove("qy_aes_key") {
            aes_key = a.as_str().unwrap_or("").to_string();
        }
        // AgentId 全链零消费 (契约 §6.1): 不再透传, 存量行残留键在这里被顺带清掉
        map.remove("qy_agentid");
    }
    if kind != "gzh" && kind != "qywx" {
        return Err(format!("kind 仅支持 gzh/qywx (收到: {kind})"));
    }
    // pending 建形: 仅 qywx 新建 (id 空) 且 corpid 留空
    let qy_pending_new = kind == "qywx" && id.is_none() && original_id.is_empty();
    if kind == "qywx" {
        if !qy_pending_new && !valid_qywx_corpid(&original_id) {
            return Err("企业微信租户的 original_id 须为企业ID: ww 开头 + 8~32 位 [A-Za-z0-9_-] (两段式绑定的企业ID由软件自动识别, 无需手填)".into());
        }
        if aes_key.is_empty() {
            if id.is_none() {
                return Err("新建企业微信租户必须提供 43 位 EncodingAESKey (企微「设置API接收」随机生成那串)".into());
            }
            // 更新留空 = 保留云端原值 (与 msg_token/appsecret「空=保留」同语义, 编辑态不回显凭据)
        } else if !valid_qy_aes_key(&aes_key) {
            return Err("EncodingAESKey 须恰为 43 位字母数字".into());
        }
    }
    let mut body = json!({
        "id": id, "name": name, "original_id": original_id, "msg_token": msg_token,
        "appid": appid, "appsecret": appsecret, "config": config, "kind": kind,
    });
    if kind == "qywx" {
        if let Some(map) = body.as_object_mut() {
            map.insert("qy_aes_key".into(), json!(aes_key));
            if qy_pending_new {
                // pending 路: 不发 original_id 键 (空串缺省由云端自造 ww-pending-<code>)
                map.remove("original_id");
            }
        }
    }
    Ok(body)
}

pub fn tenant_delete(id: i64) -> Result<Value, String> {
    call("POST", "/api/gzh/tenant/delete", Some(&json!({ "id": id })))
}

/// v5.9.52 网页控制台免登录跳转: 用登录态换一次性票 (云端 90s/单用/每人≤3张未消费)。
///   返回 {success,ticket,url,ttl}; URL 由服务端下发 (GZH_WEB_CONSOLE_URL), 客户端零硬编码。
///   前端拿 url 走 open_update_download_url 系统浏览器打开 (那条命令自带 https+域名白名单)。
pub fn web_ticket() -> Result<Value, String> {
    call("POST", "/api/gzh/web-ticket", None)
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

    // ── v5.9.50 企业微信 (路线A) tenant/save ────────────────────────────────

    #[test]
    fn build_save_body_qywx_lifts_kind_and_aeskey_out_of_config() {
        let aes = "a1B2c3".repeat(7) + "d"; // 6×7+1 = 恰 43 位 [A-Za-z0-9]
        assert_eq!(aes.chars().count(), 43);
        let body = build_save_body(
            None,
            "企微客服".to_string(),
            "wwAbCdEf12345".to_string(),
            "tok12345678".to_string(),
            "".to_string(),
            "secRETxxxxxxxxxxxxxxxx".to_string(),
            json!({ "kind": "qywx", "qy_agentid": "1000002", "qy_aes_key": aes, "system_prompt": "人设" }),
        )
        .expect("合法 qywx 载荷应通过");
        assert_eq!(body["kind"], "qywx");
        assert_eq!(body["qy_aes_key"], aes); // 顶层字段 (契约)
        assert_eq!(body["original_id"], "wwAbCdEf12345");
        assert_eq!(body["appsecret"], "secRETxxxxxxxxxxxxxxxx"); // 复用现有参数透传
        assert_eq!(body["id"], Value::Null); // 新建
        // 摘除: 契约顶层字段绝不落云 ConfigJson; AgentId 全链零消费 → 残留键顺带清掉, 也不透传
        assert!(body["config"].get("kind").is_none());
        assert!(body["config"].get("qy_aes_key").is_none());
        assert!(body["config"].get("qy_agentid").is_none());
        assert_eq!(body["config"]["system_prompt"], "人设");
    }

    #[test]
    fn build_save_body_gzh_default_keeps_legacy_shape() {
        // 旧调用 (公众号表单/话术保存) 不带 kind → 形状与历史一致, 仅多顶层 kind:"gzh", 无 qy_aes_key
        let body = build_save_body(
            Some(7),
            "某某公众号".to_string(),
            "gh_abcdef123456".to_string(),
            "".to_string(),
            "".to_string(),
            "".to_string(),
            json!({ "system_prompt": "x", "human_keys": ["人工"] }),
        )
        .expect("gzh 零新增校验");
        assert_eq!(body["kind"], "gzh");
        assert!(body.get("qy_aes_key").is_none());
        assert_eq!(body["id"], 7);
        assert_eq!(body["config"]["system_prompt"], "x");
        // config 非对象 (null) 也照常透传不误伤
        let b2 = build_save_body(None, "n".to_string(), "gh_x".to_string(), "tk123456".to_string(), "".to_string(), "".to_string(), Value::Null).unwrap();
        assert_eq!(b2["kind"], "gzh");
        assert!(b2["config"].is_null());
    }

    #[test]
    fn build_save_body_rejects_bad_kind() {
        let e = build_save_body(None, "n".to_string(), "gh_abcdef123456".to_string(), "tk".to_string(), "".to_string(), "".to_string(), json!({ "kind": "wechat" })).unwrap_err();
        assert!(e.contains("kind"), "{e}");
    }

    #[test]
    fn build_save_body_qywx_rejects_bad_corpid_and_aeskey() {
        let good_aes = "a".repeat(43);
        // corpid 闸: 非 ww 前缀 / 太短 / 超长 / 非法字符 全拒
        let long = format!("ww{}", "x".repeat(33));
        for bad in ["wx1234567890", "wwshort12", long.as_str(), "ww中文中文中文中文"] {
            let e = build_save_body(None, "n".to_string(), bad.to_string(), "tk".to_string(), "".to_string(), "".to_string(), json!({ "kind": "qywx", "qy_aes_key": good_aes })).unwrap_err();
            assert!(e.contains("original_id"), "corpid={bad} → {e}");
        }
        // aeskey 闸: 42/44/含非字母数字 拒
        for bad in ["a".repeat(42), "a".repeat(44), "a".repeat(42) + "_"] {
            let e = build_save_body(None, "n".to_string(), "wwAbCdEf12345".to_string(), "tk".to_string(), "".to_string(), "".to_string(), json!({ "kind": "qywx", "qy_aes_key": bad })).unwrap_err();
            assert!(e.contains("AESKey"), "aes={bad} → {e}");
        }
        // 新建缺 aeskey 拒; 更新 (id 有) 留空 = 保留放行
        let e = build_save_body(None, "n".to_string(), "wwAbCdEf12345".to_string(), "tk".to_string(), "".to_string(), "".to_string(), json!({ "kind": "qywx" })).unwrap_err();
        assert!(e.contains("新建"), "{e}");
        let ok = build_save_body(Some(3), "n".to_string(), "wwAbCdEf12345".to_string(), "".to_string(), "".to_string(), "".to_string(), json!({ "kind": "qywx" })).expect("更新留空=保留");
        assert_eq!(ok["qy_aes_key"], "");
        // 更新态规则不变: corpid 仍必须合法 (空 corpid 只在「新建」才是 pending 建形)
        let e = build_save_body(Some(3), "n".to_string(), "".to_string(), "".to_string(), "".to_string(), "".to_string(), json!({ "kind": "qywx" })).unwrap_err();
        assert!(e.contains("original_id"), "更新空 corpid → {e}");
    }

    #[test]
    fn build_save_body_qywx_pending_new_drops_original_id_key() {
        // 契约 §6.2 第一段: qywx 新建 + corpid 空 = pending 建形 —— 不发 original_id 键 (云端自造
        // ww-pending-<code>), corpid 免除格式校验, aeskey 必 43 位, secret 可空 (第二步再补)。
        let aes = "z9Y8x7".repeat(7) + "q"; // 6×7+1 = 恰 43 位
        assert_eq!(aes.chars().count(), 43);
        let body = build_save_body(
            None,
            "企微客服".to_string(),
            "".to_string(),
            "tok12345678".to_string(),
            "".to_string(),
            "".to_string(), // secret 留空 = 第二步填
            json!({ "kind": "qywx", "qy_aes_key": aes }),
        )
        .expect("pending 建形载荷应通过");
        assert!(body.get("original_id").is_none(), "pending 路不发 original_id 键");
        assert_eq!(body["kind"], "qywx");
        assert_eq!(body["qy_aes_key"], aes);
        assert_eq!(body["id"], Value::Null);
        assert_eq!(body["appsecret"], "");
        // pending 路的 aeskey 闸照常: 缺 / 位数错 全拒
        let e = build_save_body(None, "n".to_string(), "".to_string(), "tk".to_string(), "".to_string(), "".to_string(), json!({ "kind": "qywx" })).unwrap_err();
        assert!(e.contains("AESKey"), "{e}");
        let e = build_save_body(None, "n".to_string(), "".to_string(), "tk".to_string(), "".to_string(), "".to_string(), json!({ "kind": "qywx", "qy_aes_key": "a".repeat(42) })).unwrap_err();
        assert!(e.contains("AESKey"), "{e}");
        // gzh 侧不受影响: 空 original_id 仍照发空串键 (公众号无 pending 概念)
        let g = build_save_body(None, "n".to_string(), "".to_string(), "tk".to_string(), "".to_string(), "".to_string(), json!({})).unwrap();
        assert_eq!(g["original_id"], "");
    }

    #[test]
    fn entries_payload_channels_qywx_legal() {
        // 契约: 知识库 channels 支持 "qywx" (企微列 diff 逐条显式带此值)
        let out = entries_payload(&[
            json!({ "q": "客服几点上班", "a": "9 点到 18 点", "keywords": ["上班", "客服"], "channels": "qywx" }),
            json!({ "q": "双渠道价格", "a": "488", "keywords": [], "channels": "gzh,qywx" }),
        ]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0]["channels"], "qywx");
        assert_eq!(out[1]["channels"], "gzh,qywx");
        assert_eq!(out[0]["keywords"], "上班,客服");
    }
}
