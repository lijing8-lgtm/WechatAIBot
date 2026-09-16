// 批 A v3: 多模态走 /license-server/api/llm/chat (跟 dingdong 解耦)
// 老板 8/24 14:22+ 拍"自建云端" 真实是 wechatbot 自建 (WechatAIBot.Server :5000, 5 智谱 key 池)
// 老板 8/19 10:38+ 拍 vision 自动: body 含 image_url → glm-4v-flash, 否则 glm-4-flash
// (模型选型后已收归服务端统一, 9/13 实锤 UPSTREAM_MODEL=qwen3.7-flash)
// 客户端不直连智谱, 走云端 /license-server/api/llm/chat (OpenAI 兼容), vision 由后端自动切换
// audio: 8/19 10:38+ 老板拍 vision; audio 暂没拍, 留 P1 (智谱 audio 端点不同, 不在 LlmProxy 自动检测范围)
use base64::{engine::general_purpose, Engine as _};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct OpenAiResp {
    choices: Option<Vec<Choice>>,
}
#[derive(Debug, Deserialize)]
struct Choice {
    message: Option<RespMessage>,
}
#[derive(Debug, Deserialize)]
struct RespMessage {
    content: Option<String>,
}

fn endpoint_base() -> Result<String, String> {
    // v5.34 (老板 9/1 11:09+ 拍 C): 跟 ai.rs read_config_endpoint 统一, 默认 fallback https://dingdang.asia/ai-proxy
    //   旧版缺 endpoint 直接 Err → 步骤5.5/5.6 vision 失败, 跟 ai.rs 行为不一致
    //   runtime.log 11:01:51 / 11:02:52 / 11:03:02 / 11:03:12 多次 "vision 描述空/失败"
    crate::ai::read_config_endpoint()
        .map(|s| s.trim_end_matches('/').to_string())
        .ok_or_else(|| "config.json ai.endpoint missing (config.json 没 ai 节)".to_string())
}

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
fn http_client() -> Result<reqwest::blocking::Client, String> {
    http_client_timeout(30)
}

/// v5.8.8 (9/13 审计 P2): 改成返回 Result —— 原实现 `.expect("vision http client")`
///   在 release `panic = "abort"` 下, 一次 TLS 后端初始化失败 = **整个进程瞬间消失无弹窗**;
///   而视觉描述只是"锦上添花"的功能, 它不可用绝不该带走整个软件。
fn http_client_timeout(secs: u64) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(secs))
        .build()
        .map_err(|e| {
            crate::runtime_log::err(&format!("[vision] HTTP 客户端构造失败: {}", e));
            format!("视觉通道不可用: {}", e)
        })
}

/// 收图视觉: image_bytes + prompt → /license-server/api/llm/chat (后端自动 vision)
/// 老板 8/23 16:13+ alpha18 拍: 30 字 + 关键细节 (人物表情/手势/动作)
pub fn describe_image(image_bytes: &[u8], prompt: &str, max_tokens: u32) -> Result<String, String> {
    // 老板 8/26 12:59 拍板: 套餐未激活 → 视觉描述也走兜底, 不调云端
    if !crate::auth::license_active_cached() {
        return Ok("[未激活] 图片描述功能需激活套餐后可用".into());
    }
    chat_image_url(image_bytes, "image/png", prompt, max_tokens, 30)
}

/// A31(老板 9/4 拍板): 素材图片视觉直读 — qwen3.7-flash 多模态抄录图中文字 (保条目/表格版式),
///   给 fact_card 抽卡管线当文本源。实测: 洗衣机图册 193KB → 3.4s / in≈1400 tok / 0 思考 token。
///   失败/空结果由调用方 (media.rs image_to_text) 回退本地 PaddleOCR; 未激活由调用方拦截。
pub fn transcribe_document_image(path: &std::path::Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read image: {}", e))?;
    let mime = match path.extension().map(|s| s.to_string_lossy().to_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("bmp") => "image/bmp",
        other => return Err(format!("unsupported image ext for vision: {:?}", other)),
    };
    let prompt = "这是商家上传的资料图。把图里的文字内容抄出来, 保持条目结构, 不要解释。";
    chat_image_url(&bytes, mime, prompt, 2048, 90)
}

/// 图片视觉调用公共体 (describe_image / transcribe_document_image 共用)
fn chat_image_url(
    image_bytes: &[u8],
    mime: &str,
    prompt: &str,
    max_tokens: u32,
    timeout_secs: u64,
) -> Result<String, String> {
    let base = endpoint_base()?;
    let b64 = general_purpose::STANDARD.encode(image_bytes);
    // A3(老板 9/2): 服务端 /api/ai/chat 要求 {message:{messages,...}} 嵌套 (同 ai.rs L306)
    //   旧版顶层 {messages} → 400 "message.messages 必填" (runtime.log 00:31:25)
    //   A1(老板 9/2): 不传 model, 服务端统一决定 (A31 起 qwen3.7-flash, 原生多模态 image_url 自动识别)
    let inner = serde_json::json!({
        "messages": [{
            "role": "user",
            "content": [
                { "type": "text", "text": prompt },
                { "type": "image_url", "image_url": { "url": format!("data:{};base64,{}", mime, b64) } }
            ]
        }],
        "max_tokens": max_tokens,
        "temperature": 0.5,
    });
    let body = serde_json::json!({ "message": inner });
    let url = format!("{}/api/ai/chat", base);
    // v5.24 (老板 8/31 20:36+ 拍板): vision 调用缺 JWT, 云端 401 返回空 → 步骤5.6 一直 "vision 描述空/失败"
    //   runtime.log 证据: 19:34:41 / 20:11:16 多次 "vision 描述空/失败, 仅发文字"
    //   ai.rs 用 ensure_token() + bearer_auth, vision.rs 没带 token → 云端拒绝
    //   修: 跟 ai.rs 一样, 调用 ensure_token() + bearer_auth(token)
    // v5.35.1 (老板 9/1 12:53+ 铁令): 恢复 ensure_token() (key 全在云端, 客户端不持)
    let token = crate::auth::AUTH_CLIENT.ensure_token()
        .map_err(|e| format!("vision no token: {}", e))?;
    crate::runtime_log::debug(&format!("[vision] chat_image_url url={} bytes={} mime={} max_tokens={} timeout={}s", url, image_bytes.len(), mime, max_tokens, timeout_secs));
    let resp = http_client_timeout(timeout_secs)?.post(&url)
        .json(&body)
        .bearer_auth(&token)
        .send()
        .map_err(|e| format!("vision send: {}", e))?;
    let status = resp.status();
    let text = resp.text().map_err(|e| format!("vision read: {}", e))?;
    if !status.is_success() {
        return Err(format!("vision HTTP {}: {}", status.as_u16(), &text.chars().take(200).collect::<String>()));
    }
    let parsed: OpenAiResp = serde_json::from_str(&text)
        .map_err(|e| format!("vision parse: {} body={}", e, &text.chars().take(200).collect::<String>()))?;
    let content = parsed.choices.into_iter().flatten()
        .filter_map(|c| c.message)
        .filter_map(|m| m.content)
        .next()
        .unwrap_or_default();
    if content.trim().is_empty() {
        return Err("vision 响应为空".into());
    }
    Ok(content.trim().to_string())
}

/// 收语音转文字: P1 推后
/// 8/24 16:30+ 老板 P0 拍: 撤回智谱 GLM-4-Voice 方案, 改用微信内置 STT + OCR
/// (老板 P0 拍: 微信内置准确率 98%+, 0 体积, 0 成本, 不用 API 按时长收费)
/// 实施在 main_loop.rs: OCR 检测"语音"行 → click 触发微信转文字 → 等 1.5s → 再 OCR 拿转文字结果
/// 这里保留占位 API (App.svelte UI 按钮也撤了, 后续可重启用)
pub fn transcribe_audio(_audio_bytes: &[u8], _mime: &str, _prompt: &str) -> Result<String, String> {
    Err("D4 v2: 走微信内置 + OCR (在 main_loop.rs 集成), P1 后续支持文件 API".into())
}
