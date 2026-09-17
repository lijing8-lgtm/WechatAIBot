//! 客户端物流轨迹接入 (老板 9/8 拍板)
//! 场景: 小微商家客户在微信里问"我的快递到哪了 YT1234567890" → 客户端识别单号 →
//!   调云端 `POST /api/express/query` (密钥只在云端, 客户端零 API key) →
//!   把实时轨迹拼到 user_prompt 尾部喂 LLM → LLM 用自己的话转述给客户。
//!
//! 三条纪律 (违反即返工):
//!   1. 实时轨迹是动态段, 只准拼 user_prompt 尾部, 不许碰 system (system 会话内恒定吃云端前缀缓存)
//!   2. 快递查询失败/超时/云端未配置 → 静默跳过, 不注入, 继续正常回复
//!      (A9 铁令 reply_pipeline.rs:270: 每条消息都必须回复)
//!   3. 命中快递意图的轮次必须跳过语义缓存的读和写
//!      (semantic_cache::normalize_query 保留数字 → 同一单号 7 天内归一化完全稳定 →
//!       不拦的话客户第二次问同一单号会拿到 7 天前的旧轨迹, 答错比不答更糟)
//!   4. 同一单号 30 分钟内只允许查一次 (快递100 官方: 查询频率高于半小时会**锁单**)
//!      上次成功 → 复用旧轨迹 (略旧但比锁单好); 上次失败 → 这 30 分钟直接不查不注入

use once_cell::sync::Lazy;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 云端未配置快递查询时的错误码标记 (云端返回体里用; 客户可见错误用下面的中文版)
pub const ERR_NOT_CONFIGURED: &str = "express_not_configured";
/// v5.9.8 (老板 9/18 令): 客户可见的错误文案 — 纯中文, 上层 matcher 也改认这句
pub const ERR_NOT_CONFIGURED_ZH: &str = "快递查询暂未开通, 请联系客服";

/// 云端返回「该快递要手机号后四位才查得到」的标记 (老板 9/8 方案 B: 查不到时才向客户补问尾号,
/// 不预先问所有客户 — 预问太啰嗦)。上层据此改注入"请客户补发尾号"的提示块而不是静默跳过。
/// 云端返回体里用英文码; 客户可见错误用下面的中文版。
pub const ERR_NEED_PHONE_TAIL: &str = "need_phone_tail";
/// v5.9.8: 客户可见的"缺手机尾号"文案 (is_need_phone_tail_err 认它, 也兼容旧英文码)
pub const ERR_NEED_PHONE_TAIL_ZH: &str = "这类快递需要手机号后四位才能查询";

/// 同一单号的查询节流窗口 (老板 9/8 拍板, 依据快递100 官方文档: 低于 30 分钟会锁单)
pub const THROTTLE_TTL: Duration = Duration::from_secs(30 * 60);

/// 官方 num 字段最大 32 位, 超过的一律不识别
const MAX_NUMBER_LEN: usize = 32;

/// 单号 → (上次查询时刻, 上次结果)。None = 上次失败
static THROTTLE: Lazy<Mutex<HashMap<String, (Instant, Option<ExpressInfo>)>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// 「待补手机尾号」表: chat 标识 → (待补尾号的单号, 记入时刻)
/// 客户只回「8000」这类裸 4 位数字时, 用它把上一轮的单号接回来 (老板 9/8 方案 B 闭环)
pub const PENDING_TTL: Duration = Duration::from_secs(10 * 60);
static PENDING: Lazy<Mutex<HashMap<String, (String, Instant)>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// 节流判定结果
#[derive(Debug, Clone, PartialEq)]
pub enum ThrottleState {
    /// 窗口内没查过 → 可以发请求
    Fresh,
    /// 窗口内查过且成功 → 复用上次结果 (轨迹略旧, 但比锁单好)
    Reuse(ExpressInfo),
    /// 窗口内查过且失败 → 不再重试, 本次不注入
    Skip,
}

/// 单号意图词 (缺一不查): 宁可漏不可误 — 误触发会白烧一次云端查询 + 注入错误上下文
const INTENT_WORDS: [&str; 20] = [
    "快递", "物流", "单号", "运单", "发货", "寄", "到哪", "到货", "签收", "派件",
    "顺丰", "中通", "圆通", "韵达", "申通", "极兔", "京东", "邮政", "查件", "ems",
];

/// 手机号提取的上下文词 (只有出现这些字样的 11 位 1 开头数字才当 phone)
const PHONE_HINT_WORDS: [&str; 6] = ["手机号", "电话", "下单手机", "手机", "尾号", "后四位"];
/// 只跟 4 位数字搭配的上下文词 (官方 phone 字段含义就是后四位)
const PHONE_TAIL_WORDS: [&str; 2] = ["尾号", "后四位"];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExpressTrace {
    pub time: String,
    pub desc: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExpressInfo {
    pub number: String,
    pub company_name: String,
    pub state_text: String,
    pub signed: bool,
    pub traces: Vec<ExpressTrace>,
}

/// 是否含快递意图词
fn has_intent(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    INTENT_WORDS.iter().any(|w| lower.contains(w))
}

/// 切出所有 ASCII 字母数字连续段 (单号/手机号候选)
/// 无 regex 依赖: reqwest 的 regex 是私有依赖, 不能直接用
fn scan_tokens(text: &str) -> Vec<String> {
    let b = text.as_bytes();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        if !b[i].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < b.len() && b[j].is_ascii_alphanumeric() {
            j += 1;
        }
        // alnum 都是单字节 ASCII, 字节切片不会切坏 UTF-8
        out.push(text[i..j].to_string());
        i = j;
    }
    out
}

/// 单号形态判定 (保守): 纯数字 10~30 位; 或 2~5 位字母前缀 + >=6 位数字 (总长 8~30)
/// 11 位且 1 开头 = 手机号形态, 永远不当单号
fn is_tracking_token(t: &str) -> bool {
    let n = t.len();
    if n < 8 || n > MAX_NUMBER_LEN {
        return false;
    }
    if t.bytes().all(|c| c.is_ascii_digit()) {
        if n < 10 {
            return false;
        }
        return !(n == 11 && t.starts_with('1'));
    }
    let letters = t.bytes().take_while(|c| c.is_ascii_alphabetic()).count();
    if letters < 2 || letters > 5 {
        return false;
    }
    // 前缀之后必须全是数字 (SF12A34 这种不是单号)
    if !t[letters..].bytes().all(|c| c.is_ascii_digit()) {
        return false;
    }
    n - letters >= 6
}

/// 从客户消息里识别快递单号
/// 返回命中的单号 (取最长匹配); 没同时满足"意图词 + 单号形态" → None
pub fn detect_express_intent(text: &str) -> Option<String> {
    if text.trim().is_empty() || !has_intent(text) {
        return None;
    }
    let mut best: Option<String> = None;
    for t in scan_tokens(text) {
        if !is_tracking_token(&t) {
            continue;
        }
        let take = match &best {
            Some(b) => t.len() > b.len(),
            None => true,
        };
        if take {
            best = Some(t);
        }
    }
    best
}

/// 提取 phone 字段 —— 官方含义是**手机号后四位** (顺丰/中通查件必填, 传 11 位全号会被拒)
/// 优先「尾号/后四位 + 4 位数字」; 其次 11 位 1 开头手机号取后 4 位
/// 两种都需要上下文里有 PHONE_HINT_WORDS 字样, 避免把单号/金额误当手机号
pub fn detect_phone_tail(text: &str) -> Option<String> {
    if !PHONE_HINT_WORDS.iter().any(|w| text.contains(w)) {
        return None;
    }
    let tokens = scan_tokens(text);
    if PHONE_TAIL_WORDS.iter().any(|w| text.contains(w)) {
        if let Some(t) = tokens.iter().find(|t| t.len() == 4 && t.bytes().all(|c| c.is_ascii_digit())) {
            return Some(t.clone());
        }
    }
    let full = tokens
        .iter()
        .find(|t| t.len() == 11 && t.starts_with('1') && t.bytes().all(|c| c.is_ascii_digit()))?;
    Some(full[full.len() - 4..].to_string())
}

/// 节流查询判定: 30 分钟内同一单号不再发新请求 (防锁单)
pub fn throttle_check(number: &str) -> ThrottleState {
    let Ok(mut m) = THROTTLE.lock() else {
        // 锁中毒 (上次持锁线程 panic) → 放行。节流只是保护, 不能变成单点故障
        return ThrottleState::Fresh;
    };
    if let Some((at, cached)) = m.get(number).cloned() {
        if Instant::now().duration_since(at) < THROTTLE_TTL {
            return match cached {
                Some(info) => ThrottleState::Reuse(info),
                None => ThrottleState::Skip,
            };
        }
        m.remove(number); // 过期: 清掉, 本次重新查
    }
    ThrottleState::Fresh
}

/// 记录一次真实查询的结果 (成功记 Some 供复用, 失败记 None 供跳过)
pub fn throttle_note(number: String, res: Option<ExpressInfo>) {
    if let Ok(mut m) = THROTTLE.lock() {
        if m.len() > 64 {
            let now = Instant::now();
            m.retain(|_, (at, _)| now.duration_since(*at) < THROTTLE_TTL);
        }
        m.insert(number, (Instant::now(), res));
    }
}

/// 按查询结果决定记什么进节流表 (老板 9/8 拍板):
///   need_phone_tail = 请求被拒、根本没查 (官方 408), 不存在锁单风险 → **不记表**。
///   记表的话客户补了尾号再查会被 Skip 挡死, 方案 B 直接死锁。
fn note_query_result(number: String, res: &Result<ExpressInfo, String>) {
    match res {
        Ok(info) => throttle_note(number, Some(info.clone())),
        Err(e) if is_need_phone_tail_err(e) => {} // 不记表, 允许带尾号重试
        Err(_) => throttle_note(number, None),
    }
}

/// 带节流的查询入口 (主链路 / 前端命令都走这里, 唯一发请求的地方是 express_query_impl)
pub fn express_query_throttled(number: &str, phone: Option<&str>) -> Result<ExpressInfo, String> {
    // 专业版门禁 (老板 9/8 拍板: 标准版不含快递查询)。
    // 放在节流之前: 档位不够时连节流表都不碰, 零外网请求、零额度占用。
    // 返回 Err 而非 panic: reply_pipeline 对非 need_phone_tail 的 Err 一律静默跳过,
    //   客户侧不会看到任何"套餐/版本"字样, AI 照常走普通物流话术。
    if !crate::limits::express_feature_enabled() {
        return Err("当前套餐不含快递查询".to_string());
    }
    let key = number.trim().to_string();
    match throttle_check(&key) {
        ThrottleState::Reuse(info) => return Ok(info),
        ThrottleState::Skip => {
            return Err("这个单号刚查询失败过, 请 30 分钟后再试".to_string())
        }
        ThrottleState::Fresh => {}
    }
    let res = express_query_impl(number, phone);
    note_query_result(key, &res);
    res
}

/// 记下「这个会话在等客户补手机尾号」(查询返回 need_phone_tail 时调)
pub fn note_pending_number(chat: &str, number: &str) {
    if chat.trim().is_empty() || number.trim().is_empty() {
        return;
    }
    if let Ok(mut m) = PENDING.lock() {
        if m.len() > 64 {
            let now = Instant::now();
            m.retain(|_, (_, at)| now.duration_since(*at) < PENDING_TTL);
        }
        m.insert(chat.to_string(), (number.trim().to_string(), Instant::now()));
    }
}

/// 取出并清除该会话待补尾号的单号; 超 10 分钟自动失效 (客户一直不回就不再追问, 避免骚扰)
pub fn take_pending_number(chat: &str) -> Option<String> {
    let Ok(mut m) = PENDING.lock() else {
        return None;
    };
    let (no, at) = m.remove(chat)?;
    if Instant::now().duration_since(at) < PENDING_TTL {
        Some(no)
    } else {
        None
    }
}

/// 除了数字/空白/标点, 还有没有汉字/字母等"成句"的字符
fn has_word_chars(t: &str) -> bool {
    t.chars().any(|c| {
        !c.is_ascii_digit()
            && !c.is_whitespace()
            && !matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '-' | '_' | '(' | ')' | '[' | ']'
                | '{' | '}' | '"' | '\'' | '、' | '。' | '，' | '；' | '：' | '！' | '？' | '（' | '）'
                | '【' | '】' | '~' | '～' | '#' | '*')
    })
}

/// 从客户"补发尾号"的这条消息里取手机尾号 (老板 9/8 方案 B 闭环用)。两条命中路径:
///   1. 去掉空白/标点后**恰好 4 位数字** ("8000" / "8000。" / "8 000")
///   2. 含上下文词「尾号 / 后四位」+ 连续 4 位数字 ("尾号8000" / "后四位是 8000"),
///      给 11 位全号时取后四位 (复用 detect_phone_tail)
/// 防误伤底线: 路径 1 必须是纯数字串, 路径 2 必须含上下文词 —
///   所以「快递费8000」「这个 8000 能便宜点吗」一律不匹配
pub fn extract_tail_for_pending(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    let digits: String = t.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() == 4 && !has_word_chars(t) {
        return Some(digits);
    }
    if PHONE_TAIL_WORDS.iter().any(|w| t.contains(w)) {
        return detect_phone_tail(t);
    }
    None
}

/// 查云端快递代理 `POST {endpoint}/api/express/query`
/// 自建 3s 超时的 blocking client (不用 ai.rs 的 30s/slow client: 轨迹查询在主链路同步跑,
/// 必须自己兜住最坏耗时; 老板硬指标是端到端回复 ≤5s, 查询不能独占 5s 预算,
/// 超时就降级不注入, 且不吃 call_llm 的 45s 硬超时)
pub fn express_query_impl(number: &str, phone: Option<&str>) -> Result<ExpressInfo, String> {
    let number = number.trim();
    if number.is_empty() {
        return Err("请先输入快递单号".to_string());
    }
    let endpoint = crate::ai::read_config_endpoint().ok_or("查询通道未配置, 请重启软件".to_string())?;
    let token = crate::auth::AUTH_CLIENT.ensure_token()?;
    let url = format!("{}/api/express/query", endpoint.trim_end_matches('/'));

    let mut body = serde_json::Map::new();
    body.insert("number".to_string(), serde_json::json!(number));
    if let Some(p) = phone {
        let p = p.trim();
        if !p.is_empty() {
            body.insert("phone".to_string(), serde_json::json!(p));
        }
    }

    // v5.9.8 (老板 9/18 令): 这些错误会显示在快递查询页/进事件流 — 一律纯中文,
    // 原始技术细节 (HTTP 码/云端返回体) 只进运行日志。
    let resp = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .map_err(|e| {
            crate::runtime_log::warn(&format!("[express] client build 失败: {e}"));
            "查询通道异常, 请稍后重试".to_string()
        })?
        .post(&url)
        .bearer_auth(&token)
        .json(&serde_json::Value::Object(body))
        .send()
        .map_err(|e| {
            crate::runtime_log::warn(&format!("[express] 请求失败: {e}"));
            "查询超时或网络异常, 请稍后重试".to_string()
        })?;
    let status = resp.status();
    let text = resp.text().map_err(|e| {
        crate::runtime_log::warn(&format!("[express] 读响应失败: {e}"));
        "查询失败, 请稍后重试".to_string()
    })?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| {
        crate::runtime_log::warn(&format!(
            "[express] 返回无法解析: {e} body={}",
            text.chars().take(120).collect::<String>()
        ));
        "快递服务返回异常, 请稍后重试".to_string()
    })?;

    let ok = status.is_success() && v.get("success").and_then(|s| s.as_bool()) == Some(true);
    if !ok {
        let code = v.get("error").and_then(|e| e.as_str()).unwrap_or("");
        let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("");
        crate::runtime_log::warn(&format!(
            "[express] 查询失败: HTTP {} code={} msg={}",
            status.as_u16(), code, msg
        ));
        // 云端没配快递供应商是常态 (不是故障): 错误串以固定中文标记开头,
        // 上层 (reply_pipeline) 据此只打 debug, 不刷 WARN
        if code == ERR_NOT_CONFIGURED {
            return Err(ERR_NOT_CONFIGURED_ZH.to_string());
        }
        if code == ERR_NEED_PHONE_TAIL {
            return Err(ERR_NEED_PHONE_TAIL_ZH.to_string());
        }
        return Err("快递查询失败, 请稍后重试".to_string());
    }

    let data = v.get("data").cloned().unwrap_or(serde_json::Value::Null);
    let s = |k: &str| -> String {
        data.get(k)
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let traces: Vec<ExpressTrace> = data
        .get("traces")
        .and_then(|t| t.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|t| {
                    let time = t.get("time").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
                    let desc = t.get("desc").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
                    if time.is_empty() && desc.is_empty() {
                        None
                    } else {
                        Some(ExpressTrace { time, desc })
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(ExpressInfo {
        number: if s("number").is_empty() { number.to_string() } else { s("number") },
        company_name: s("company_name"),
        state_text: s("state_text"),
        signed: data.get("signed").and_then(|x| x.as_bool()).unwrap_or(false),
        traces,
    })
}

/// 该错误是不是"缺手机尾号" (老板 9/8 方案 B): 是 → 让 AI 向客户补问尾号; 否 → 静默跳过
/// v5.9.8: 认中文新文案, 兼容旧英文码 (历史日志/测试回放)
pub fn is_need_phone_tail_err(e: &str) -> bool {
    e.contains(ERR_NEED_PHONE_TAIL) || e.contains(ERR_NEED_PHONE_TAIL_ZH)
}

/// 查不到时注入的"请客户补发手机尾号"提示块 (与 format_express_block 同风格)
/// 措辞上刻意不出现"系统/接口/失败/验证"等词 — 明令"不要说 X"反而容易把 X 带进回复,
/// 直接说该怎么做更稳 (老板 9/8 方案 B)
pub fn format_need_phone_block(number: &str) -> String {
    format!(
        "\n## 查询提示(内部参考, 不要原样念)\n\
- 客户给了快递单号 {}, 但这家快递要手机号后四位才查得到, 现在还查不到\n\
- 用你自己的话随口请客户补发一下手机尾号(4 位数字), 语气自然, 不要解释原因\n\
- 不要编造任何物流状态, 也不要生硬地说\"查不到\"\n",
        number
    )
}

/// 生成注入 user_prompt 尾部的轨迹块 (照 KB 块风格 kb_context_builder.rs:96)
/// 只取最新 5 条, 最新在前
pub fn format_express_block(info: &ExpressInfo) -> String {
    let mut sb = String::from("\n## 刚查到的物流轨迹(实时事实, 只准照实转述)\n");
    let company = if info.company_name.is_empty() { "未知快递" } else { info.company_name.as_str() };
    sb.push_str(&format!("- 单号 {} / {}\n", info.number, company));
    let state = if info.state_text.is_empty() { "未知" } else { info.state_text.as_str() };
    sb.push_str(&format!("- 当前状态: {}\n", state));

    let mut traces: Vec<&ExpressTrace> = info.traces.iter().collect();
    // 云端返回顺序不保证: 时间串 "YYYY-MM-DD HH:MM" 字典序 = 时间序, 倒序即最新在前
    traces.sort_by(|a, b| b.time.cmp(&a.time));
    if traces.is_empty() {
        sb.push_str("- 暂无轨迹节点, 如实说明当前状态即可, 不要编造节点\n");
    }
    for (i, t) in traces.iter().take(5).enumerate() {
        let line = if t.time.is_empty() {
            t.desc.clone()
        } else if t.desc.is_empty() {
            t.time.clone()
        } else {
            format!("{} {}", t.time, t.desc)
        };
        if line.trim().is_empty() {
            continue;
        }
        if i == 0 {
            sb.push_str(&format!("- 最新节点: {}\n", line));
        } else {
            sb.push_str(&format!("- 更早节点: {}\n", line));
        }
    }
    sb.push_str(
        "- 用你自己的话转述给客户, 不要原样念时间戳, 不要编造上面没有的节点, 查不到就说查不到\n",
    );
    sb
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t1_hit_plain_number() {
        assert_eq!(
            detect_express_intent("我的快递到哪了 YT1234567890"),
            Some("YT1234567890".to_string())
        );
        assert_eq!(
            detect_express_intent("帮我查下物流 780098068058"),
            Some("780098068058".to_string())
        );
    }

    #[test]
    fn t2_no_intent_word_no_hit() {
        // 有单号形态但没有意图词 → 不查 (保守, 宁可漏)
        assert_eq!(detect_express_intent("今天天气不错 YT1234567890"), None);
        assert_eq!(detect_express_intent("在的"), None);
    }

    #[test]
    fn t3_price_number_no_hit() {
        // 纯价格/数量数字: 位数不够 10 位
        assert_eq!(detect_express_intent("快递费12800元 对吗"), None);
        assert_eq!(detect_express_intent("这个多少钱 129.00"), None);
    }

    #[test]
    fn t4_phone_number_no_hit() {
        // 11 位 1 开头 = 手机号形态, 永远不当单号
        assert_eq!(detect_express_intent("快递 13800138000"), None);
        assert_eq!(detect_express_intent("我的快递单号 13800138000 查下"), None);
    }

    #[test]
    fn t5_alpha_prefix_hit() {
        assert_eq!(
            detect_express_intent("顺丰 SF1234567890123 到哪了"),
            Some("SF1234567890123".to_string())
        );
        assert_eq!(
            detect_express_intent("极兔 JT1234567890 签收了吗"),
            Some("JT1234567890".to_string())
        );
    }

    #[test]
    fn t6_multiline_hit_and_longest() {
        // OCR 多行: 单号在第 2 行也能抓到 (final_user_text 覆盖全行)
        assert_eq!(
            detect_express_intent("你好\n我的单号是 780098068058\n麻烦查下"),
            Some("780098068058".to_string())
        );
        // 同一条消息里有长短两个候选 → 取最长
        assert_eq!(
            detect_express_intent("运单 1234567890 或者 JD0123456789012 都查下"),
            Some("JD0123456789012".to_string())
        );
    }

    #[test]
    fn t7_phone_tail_only_with_hint() {
        // 官方 phone = 手机号后四位, 不传 11 位全号
        assert_eq!(
            detect_phone_tail("快递 SF1234567890123 手机 13800138000"),
            Some("8000".to_string())
        );
        assert_eq!(detect_phone_tail("手机号 13800138000"), Some("8000".to_string()));
        // 直接给尾号
        assert_eq!(
            detect_phone_tail("快递 YT1234567890 尾号 8000"),
            Some("8000".to_string())
        );
        assert_eq!(
            detect_phone_tail("中通 780098068058 后四位 4321"),
            Some("4321".to_string())
        );
        // 没有上下文字样 / 没有号码 → None
        assert_eq!(detect_phone_tail("快递 YT1234567890"), None);
        assert_eq!(detect_phone_tail("手机号没写"), None);
    }

    #[test]
    fn t8_format_block_non_empty() {
        let info = ExpressInfo {
            number: "YT123".to_string(),
            company_name: "圆通速递".to_string(),
            state_text: "已签收".to_string(),
            signed: true,
            traces: vec![
                ExpressTrace { time: "2026-09-08 14:20".into(), desc: "已到达【杭州转运中心】".into() },
                ExpressTrace { time: "2026-09-07 09:00".into(), desc: "已揽收".into() },
            ],
        };
        let b = format_express_block(&info);
        assert!(!b.is_empty());
        assert!(b.contains("单号 YT123 / 圆通速递"));
        assert!(b.contains("当前状态: 已签收"));
        assert!(b.contains("最新节点: 2026-09-08 14:20"));
        // 最新在前
        assert!(b.find("2026-09-08 14:20").unwrap() < b.find("2026-09-07 09:00").unwrap());

        let empty = ExpressInfo {
            number: "SF1".to_string(),
            company_name: String::new(),
            state_text: String::new(),
            signed: false,
            traces: vec![],
        };
        assert!(!format_express_block(&empty).is_empty());
    }

    #[test]
    fn t9_reject_malformed_tokens() {
        // 字母在中间 / 位数不足 / 前缀过长 → 都不是单号
        assert_eq!(detect_express_intent("快递 SF12A345678"), None);
        assert_eq!(detect_express_intent("发货 12345"), None);
        assert_eq!(detect_express_intent("快递 abcdefgh12345678"), None);
    }

    #[test]
    fn t10_number_len_cap_32() {
        let n32 = "1".repeat(32);
        assert_eq!(
            detect_express_intent(&format!("快递 {}", n32)),
            Some(n32),
            "官方 num 上限 32 位, 32 位应识别"
        );
        let n33 = "1".repeat(33);
        assert_eq!(
            detect_express_intent(&format!("快递 {}", n33)),
            None,
            "超过 32 位一律丢弃不识别"
        );
    }

    // ===== 节流 (防锁单) =====
    fn seed(no: &str, res: Option<ExpressInfo>, age: Duration) {
        let mut m = THROTTLE.lock().unwrap();
        m.insert(no.to_string(), (Instant::now() - age, res));
    }

    fn sample_info(number: &str) -> ExpressInfo {
        ExpressInfo {
            number: number.to_string(),
            company_name: "圆通速递".to_string(),
            state_text: "已签收".to_string(),
            signed: true,
            traces: vec![ExpressTrace { time: "2026-09-08 14:20".into(), desc: "已签收".into() }],
        }
    }

    #[test]
    fn t11_throttle_reuse_on_success() {
        // 9/9: 3780bbc 在节流前加了专业版门禁, 本测试须预置 pro 档才能走到节流路径
        crate::auth::test_set_plan_cache("pro");
        let no = "THROTTLE_OK_1";
        seed(no, Some(sample_info(no)), Duration::from_secs(60));
        // ① 第二次调用命中复用, 不发请求
        assert!(matches!(throttle_check(no), ThrottleState::Reuse(_)));
        let got = express_query_throttled(no, None)
            .expect("应命中节流复用 (若真发了请求, 本机无云端配置必然 Err)");
        assert_eq!(got.number, no);
        // ② 仍在窗口内: 再查一次还是复用
        assert!(matches!(throttle_check(no), ThrottleState::Reuse(_)));
    }

    #[test]
    fn t12_throttle_skip_on_failure() {
        crate::auth::test_set_plan_cache("pro");
        let no = "THROTTLE_FAIL_1";
        seed(no, None, Duration::from_secs(60));
        assert_eq!(throttle_check(no), ThrottleState::Skip);
        let err = express_query_throttled(no, None).expect_err("失败窗口内应直接跳过");
        // v5.9.8: 错误文案已改纯中文 ("这个单号刚查询失败过, 请 30 分钟后再试")
        assert!(err.contains("30 分钟后再试"), "err={}", err);
    }

    #[test]
    fn t13_throttle_expired_after_30min() {
        let ok_no = "THROTTLE_OLD_OK";
        seed(ok_no, Some(sample_info(ok_no)), Duration::from_secs(31 * 60));
        assert_eq!(
            throttle_check(ok_no),
            ThrottleState::Fresh,
            "超过 30 分钟应重新发请求"
        );
        let fail_no = "THROTTLE_OLD_FAIL";
        seed(fail_no, None, Duration::from_secs(31 * 60));
        assert_eq!(
            throttle_check(fail_no),
            ThrottleState::Fresh,
            "失败记录过期后也应重试"
        );
        // 边界内 (29 分钟) 仍然拦住
        let in_win = "THROTTLE_IN_WIN";
        seed(in_win, None, Duration::from_secs(29 * 60));
        assert_eq!(throttle_check(in_win), ThrottleState::Skip);
    }

    #[test]
    fn t17_need_phone_tail_not_throttled() {
        // 408 被拒 = 没真正查询 → 不进节流表, 客户补尾号后能再查
        let no = "NEED_TAIL_NOT_THROTTLED";
        note_query_result(no.to_string(), &Err(ERR_NEED_PHONE_TAIL_ZH.to_string()));
        assert_eq!(
            throttle_check(no),
            ThrottleState::Fresh,
            "need_phone_tail 不记表, 带尾号再查同一单号应能真正发请求 (不能被 Skip 挡死)"
        );
        // 对照: 普通失败照旧进表
        let no2 = "NORMAL_FAIL_STILL_THROTTLED";
        note_query_result(no2.to_string(), &Err("查询超时或网络异常, 请稍后重试".to_string()));
        assert_eq!(throttle_check(no2), ThrottleState::Skip);
        // 对照: 成功照旧记复用
        let no3 = "OK_STILL_REUSED";
        note_query_result(no3.to_string(), &Ok(sample_info(no3)));
        assert!(matches!(throttle_check(no3), ThrottleState::Reuse(_)));
    }

    #[test]
    fn t18_bare_phone_tail() {
        // 路径 1: 纯 4 位数字
        assert_eq!(extract_tail_for_pending("8000"), Some("8000".to_string()));
        assert_eq!(extract_tail_for_pending("  8000  "), Some("8000".to_string()));
        assert_eq!(extract_tail_for_pending("8000。"), Some("8000".to_string()));
        assert_eq!(extract_tail_for_pending("8 000"), Some("8000".to_string()));
        // 只要不是纯 4 位就不算, 避免误伤
        assert_eq!(extract_tail_for_pending("80000"), None);
        assert_eq!(extract_tail_for_pending("80"), None);
        assert_eq!(extract_tail_for_pending("YT1234567890"), None);
        assert_eq!(extract_tail_for_pending(""), None);
    }

    #[test]
    fn t21_tail_with_context_word() {
        // 路径 2: 含「尾号 / 后四位」+ 连续 4 位数字
        assert_eq!(
            extract_tail_for_pending("尾号8000"),
            Some("8000".to_string())
        );
        assert_eq!(
            extract_tail_for_pending("后四位是 8000"),
            Some("8000".to_string())
        );
        assert_eq!(
            extract_tail_for_pending("手机尾号13800138000"),
            Some("8000".to_string()),
            "给全号时取后四位"
        );
        assert_eq!(
            extract_tail_for_pending("我的尾号是8000"),
            Some("8000".to_string())
        );
        // 防误伤: 没有上下文词的 4 位数字一律不算
        assert_eq!(extract_tail_for_pending("快递费8000"), None);
        assert_eq!(extract_tail_for_pending("这个 8000 能便宜点吗"), None);
        assert_eq!(extract_tail_for_pending("买了8000的东西"), None);
    }

    #[test]
    fn t19_pending_number_roundtrip() {
        let chat = "PENDING_CHAT_A";
        assert_eq!(take_pending_number(chat), None);
        note_pending_number(chat, "SF1234567890123");
        assert_eq!(take_pending_number(chat), Some("SF1234567890123".to_string()));
        // 取走即清除, 不会重复消费
        assert_eq!(take_pending_number(chat), None);
        // 空 chat / 空单号不记
        note_pending_number("", "SF1");
        note_pending_number("PENDING_CHAT_B", "");
        assert_eq!(take_pending_number("PENDING_CHAT_B"), None);
    }

    #[test]
    fn t20_pending_number_expired() {
        let chat = "PENDING_CHAT_OLD";
        {
            let mut m = PENDING.lock().unwrap();
            m.insert(
                chat.to_string(),
                ("SF1234567890123".to_string(), Instant::now() - Duration::from_secs(11 * 60)),
            );
        }
        assert_eq!(
            take_pending_number(chat),
            None,
            "超 10 分钟自动失效, 不再追问客户"
        );
        // 9 分钟仍在窗口内
        let chat2 = "PENDING_CHAT_IN_WIN";
        {
            let mut m = PENDING.lock().unwrap();
            m.insert(
                chat2.to_string(),
                ("SF1234567890123".to_string(), Instant::now() - Duration::from_secs(9 * 60)),
            );
        }
        assert_eq!(take_pending_number(chat2), Some("SF1234567890123".to_string()));
    }

    #[test]
    fn t15_need_phone_tail_block() {
        let b = format_need_phone_block("YT1234567890");
        assert!(!b.is_empty());
        assert!(b.contains("YT1234567890"), "要带上单号: {}", b);
        assert!(b.contains("尾号"), "要点明要的是尾号: {}", b);
        // 会穿帮的词一个都不许出现在提示块里 (写"不要说 X"反而容易把 X 带进回复)
        for w in ["系统", "接口", "失败", "验证", "错误", "机器人", "程序"] {
            assert!(!b.contains(w), "提示块不该出现穿帮词 '{}': {}", w, b);
        }
    }

    #[test]
    fn t16_need_phone_tail_err_judgement() {
        // 缺尾号 → 走"向客户补问"分支
        assert!(is_need_phone_tail_err(
            "need_phone_tail: 该快递需手机号后四位才能查 ()"
        ));
        assert!(is_need_phone_tail_err(
            "express query failed HTTP 400 error=need_phone_tail msg=缺尾号"
        ));
        // 其它错误 → 静默跳过不注入
        assert!(!is_need_phone_tail_err(
            "express_not_configured: 云端未配置快递查询 ()"
        ));
        assert!(!is_need_phone_tail_err(
            "这个单号刚查询失败过, 请 30 分钟后再试"
        ));
        assert!(!is_need_phone_tail_err("查询超时或网络异常, 请稍后重试"));
        // v5.9.8: 中文新文案必须命中 (这是实际会返回给客户/链路的形态)
        assert!(is_need_phone_tail_err(ERR_NEED_PHONE_TAIL_ZH));
        assert!(is_need_phone_tail_err(
            "这类快递需要手机号后四位才能查询 (缺尾号)"
        ));
    }

    #[test]
    fn t14_throttle_note_roundtrip() {
        let no = "THROTTLE_NOTE_1";
        assert_eq!(throttle_check(no), ThrottleState::Fresh);
        throttle_note(no.to_string(), Some(sample_info(no)));
        assert!(matches!(throttle_check(no), ThrottleState::Reuse(_)));
        throttle_note(no.to_string(), None);
        assert_eq!(throttle_check(no), ThrottleState::Skip);
    }
}
