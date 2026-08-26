// 批 A v3: 多模态走 /license-server/api/llm/chat (跟 dingdong 解耦)
// 老板 8/24 14:22+ 拍"自建云端" 真实是 wechatbot 自建 (WechatAIBot.Server :5000, 5 智谱 key 池)
// 老板 8/19 10:38+ 拍 vision 自动: body 含 image_url → glm-4v-flash, 否则 glm-4-flash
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
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).map_err(|e| format!("config read: {}", e))?;
    let v: serde_json::Value = serde_json::from_str(&s).map_err(|e| format!("config parse: {}", e))?;
    v.get("ai").and_then(|a| a.get("endpoint"))
        .and_then(|x| x.as_str())
        .map(|s| s.trim_end_matches('/').to_string())
        .ok_or_else(|| "config.json ai.endpoint missing".to_string())
}

fn http_client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .expect("vision http client")
}

/// 收图视觉: image_bytes + prompt → /license-server/api/llm/chat (后端自动 vision)
/// 老板 8/23 16:13+ alpha18 拍: 30 字 + 关键细节 (人物表情/手势/动作)
pub fn describe_image(image_bytes: &[u8], prompt: &str, max_tokens: u32) -> Result<String, String> {
    // 老板 8/26 12:59 拍板: 套餐未激活 → 视觉描述也走兜底, 不调云端
    if !crate::auth::license_active_cached() {
        return Ok("[未激活] 图片描述功能需激活套餐后可用".into());
    }
    let base = endpoint_base()?;
    let b64 = general_purpose::STANDARD.encode(image_bytes);
    let body = serde_json::json!({
        "model": "glm-4-flash",  // 后端 vision 自动切 glm-4v-flash
        "messages": [{
            "role": "user",
            "content": [
                { "type": "text", "text": prompt },
                { "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{}", b64) } }
            ]
        }],
        "max_tokens": max_tokens,
        "temperature": 0.5,
    });
    let url = format!("{}/api/llm/chat", base);
    let resp = http_client().post(&url).json(&body).send()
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
