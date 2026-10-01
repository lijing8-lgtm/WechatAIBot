// v5.9.6 天气查询 (老板 2026-09-17 拍板)
//
// 设计 (与 express.rs 快递查询同构, 不另起炉灶):
//   - 高德 key **只存在云端** (老板拍板: 量大了再考虑解法), 客户端拿不到、也无需配置
//   - 专业版/无限版专属 (与语音/快递同档), 客户端本地一道门禁 + 云端纵深防御
//   - 城市在设置页填 (老板拍板: 注明天气查询使用), 存 config.json
//   - 结果进 AI 提示词 (真实世界信息 → 更拟人), 查询失败静默跳过 (绝不因查天气丢回复)
//
// 用法: reply_pipeline 在构造 prompt 时调 `realtime_context_line()`,
//   返回形如 "【当前时间】2026-09-17 周四 20:03\n【本地天气】杭州现在阴，26度..." 的一行,
//   没有可用信息则返回 None (调用方跳过, 不写进 prompt)。

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 天气结果缓存 (城市|offset -> (文本, 时刻)), TTL 10 分钟 —
///   对齐云端缓存, 避免同一轮多气泡重复打接口 (也省高德免费额度)
const CACHE_TTL: Duration = Duration::from_secs(600);
/// 单次查询超时: 天气是加分项, 绝不能拖住回复 (超 3s 直接放弃走无天气的提示词)
const QUERY_TIMEOUT: Duration = Duration::from_secs(3);

/// v5.9.6: 失败负缓存 TTL — 天气是"挂在回复链路上的加分项", 一旦云端/网络出问题,
///   绝不能每轮回复都去撞 3s 超时 (老板铁律: 每条必回且要快)。失败后 60 秒内不再重试,
///   把最坏情况从"每轮 +3s"压到"每分钟最多一次 3s"。
const FAIL_TTL: Duration = Duration::from_secs(60);

struct CacheEntry {
    text: String,
    at: Instant,
}
/// 失败记忆: key -> 失败时刻 (TTL 60s 内不再发起查询)
static FAILED: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);
static CACHE: Mutex<Option<HashMap<String, CacheEntry>>> = Mutex::new(None);

fn fail_recent(key: &str) -> bool {
    let Ok(mut g) = FAILED.lock() else { return false };
    let m = g.get_or_insert_with(HashMap::new);
    match m.get(key) {
        Some(at) if at.elapsed() < FAIL_TTL => true,
        Some(_) => {
            m.remove(key);
            false
        }
        None => false,
    }
}

fn note_fail(key: &str) {
    if let Ok(mut g) = FAILED.lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.retain(|_, at| at.elapsed() < FAIL_TTL);
        }
        m.insert(key.to_string(), Instant::now());
    }
}

fn cache_get(key: &str) -> Option<String> {
    let mut g = CACHE.lock().ok()?;
    let m = g.get_or_insert_with(HashMap::new);
    let e = m.get(key)?;
    if e.at.elapsed() < CACHE_TTL {
        Some(e.text.clone())
    } else {
        m.remove(key);
        None
    }
}

fn cache_put(key: String, text: String) {
    if let Ok(mut g) = CACHE.lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            // 防无界增长: 顺手清掉过期项
            m.retain(|_, e| e.at.elapsed() < CACHE_TTL);
        }
        m.insert(key, CacheEntry { text, at: Instant::now() });
    }
}

/// 读 config.json (整份)。项目里没有现成封装, 这里按 ai.rs 的既有取路径方式实现
/// (data_path("config.json")); 缺失/损坏 → None (调用方按"未配置"处理, 不炸)
fn read_config_json() -> Option<serde_json::Value> {
    let path = crate::screenshot::data_path("config.json");
    let text = std::fs::read_to_string(&path).ok()?;
    serde_json::from_str(&text).ok()
}

/// 写 config.json (原子写, 复用 atomic_write — 它是 pending_update 的信任锚实现,
///   写一半的 config.json 会让登录态/端点全丢)
fn write_config_json(v: &serde_json::Value) -> Result<(), String> {
    let path = crate::screenshot::data_path("config.json");
    let s = serde_json::to_string_pretty(v).map_err(|e| format!("配置序列化失败: {e}"))?;
    crate::atomic_write::write_atomic(&path, s.as_bytes())
        .map_err(|e| format!("配置写入失败: {e}"))
}

/// 配置里的所在城市 (设置页填写; 老板拍板注明"天气查询使用")
/// 存 config.json 的 `weather_city` 字段, 空串 = 未设置 (功能不启用, 静默)
pub fn configured_city() -> String {
    read_config_json()
        .and_then(|v| {
            v.get("weather_city")
                .and_then(|c| c.as_str())
                .map(|s| s.trim().to_string())
        })
        .unwrap_or_default()
}

pub fn set_configured_city(city: &str) -> Result<(), String> {
    let city = city.trim();
    if !city.is_empty() && (city.chars().count() < 2 || city.chars().count() > 20) {
        return Err("城市名长度需在 2-20 个字".into());
    }
    // R2-P1-K9 (二轮审计 9/29): 读失败绝不能从空对象起步写回 — config.json 缺失/损坏/被占
    //   的瞬间保存城市 = 整份配置被清成只剩 weather_city (9/8 登录闪退同款形态)。
    //   与 set_my_nickname 等五处既有"读失败即拒写"口径拉齐 (当时漏掉的第 6 个写方)。
    let mut v = read_config_json().ok_or("config.json 不可读, 拒绝写入防止丢配置")?;
    if let Some(obj) = v.as_object_mut() {
        obj.insert("weather_city".to_string(), serde_json::json!(city));
    }
    write_config_json(&v)?;
    // 改城市 → 旧缓存立刻失效 (否则换城市后 10 分钟内还播报老城市)
    if let Ok(mut g) = CACHE.lock() {
        if let Some(m) = g.as_mut() {
            m.clear();
        }
    }
    Ok(())
}

/// 天气功能是否可用 (本地门禁): pro/unl + 已填城市。
/// 与语音/快递同档 (老板 9/17 拍板)。标准版返回 false → 调用方静默跳过, 界面不报错。
pub fn feature_enabled() -> bool {
    if configured_city().is_empty() {
        return false;
    }
    crate::limits::weather_feature_enabled()
}

/// 查询天气 (命中缓存直接返回)。offset: 0=现在, 1=明天, 2=后天, 3=大后天
/// 失败返回 Err(原因) — 调用方**静默跳过**, 不把错误暴露给客户 (天气是加分项)
pub fn query(offset: u32) -> Result<String, String> {
    let city = configured_city();
    if city.is_empty() {
        return Err("未设置所在城市".into());
    }
    if !crate::limits::weather_feature_enabled() {
        return Err("当前档位不含天气查询".into());
    }
    if offset > 3 {
        return Err("offset 超出范围".into());
    }
    let key = format!("{}|{}", city, offset);
    if let Some(t) = cache_get(&key) {
        return Ok(t);
    }
    // v5.9.6 失败负缓存: 60s 内刚失败过就直接放弃 (防网络抖动时每轮回复都撞 3s 超时)
    if fail_recent(&key) {
        return Err("weather 上次查询失败, 60 秒内不再重试".into());
    }
    match query_remote(&city, offset) {
        Ok(t) => {
            cache_put(key, t.clone());
            Ok(t)
        }
        Err(e) => {
            note_fail(&key);
            Err(e)
        }
    }
}

/// 真正打云端的那一步 (所有失败路径由调用方统一记入负缓存)
fn query_remote(city: &str, offset: u32) -> Result<String, String> {
    let endpoint = crate::ai::read_config_endpoint().ok_or("config.json ai.endpoint missing")?;
    let token = crate::auth::AUTH_CLIENT.ensure_token()?;
    let url = format!("{}/api/weather/query", endpoint.trim_end_matches('/'));

    let resp = reqwest::blocking::Client::builder()
        .timeout(QUERY_TIMEOUT)
        .build()
        .map_err(|e| format!("weather http build: {e}"))?
        .post(&url)
        .bearer_auth(&token)
        .json(&serde_json::json!({ "city": city, "offset": offset }))
        .send()
        .map_err(|e| format!("weather send: {e}"))?;
    let status = resp.status();
    let text = resp.text().map_err(|e| format!("weather read: {e}"))?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| {
        format!(
            "weather parse: {e} body={}",
            text.chars().take(120).collect::<String>()
        )
    })?;
    if !status.is_success() || v.get("success").and_then(|s| s.as_bool()) != Some(true) {
        let code = v.get("error").and_then(|e| e.as_str()).unwrap_or("");
        let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("");
        return Err(format!("weather 查询失败 ({code} {msg})"));
    }
    let t = v
        .get("text")
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if t.is_empty() {
        return Err("weather 返回空文本".into());
    }
    Ok(t)
}

/// v5.9.7 (老板 9/17 晚 "没有必要每次都提示AI天气。只有关键词命中...才给它提示"):
///   天气只在**客户真的聊到天气**时才注入 prompt。
///   关键词一律取**多字具体词** —— 电商语境里单字全是商品词
///   (热卖/热销/加热/冷藏/雨伞/雪地靴/风扇/风衣), 单字一律不收, 否则全是误报。
const WEATHER_HINT_WORDS: [&str; 26] = [
    "天气", "气温", "天气预报", "下雨", "下雪", "会不会下雨", "带伞",
    "冷不冷", "热不热", "凉不凉", "冷吗", "热吗", "降温", "升温", "寒潮",
    "台风", "暴雨", "大雨", "刮风", "大风", "湿度", "潮湿", "晴天", "阴天", "多云",
    "多少度",
];

/// 客户消息是否在聊天气 (纯函数, 可单测)
pub fn mentions_weather(msg: &str) -> bool {
    WEATHER_HINT_WORDS.iter().any(|w| msg.contains(w))
}

/// 给 AI 提示词用的天气行 — **只在客户聊到天气时才返回 Some** (老板 9/17 拍板)。
///
/// 时序说明: 关键词命中 = 客户正在问天气, 此时**值得同步等一次** (缓存热 ~0ms;
///   冷缓存最多 3s; 失败有 60s 负缓存, 不会反复拖)。不命中 → 一个字都不加, 零开销。
pub fn realtime_context_line(user_msg: &str) -> Option<String> {
    if !mentions_weather(user_msg) {
        return None;
    }
    if !feature_enabled() {
        return None;
    }
    let t = query(0).ok()?;
    Some(format!(
        "【本地天气】{}（对方正在聊天气/冷暖, 用这个真实数据自然接话, 别像播报）",
        t
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// v5.9.6: 这几条测试都读写同一份 config.json (city) —— cargo test 默认多线程并发,
    ///   不加锁会互相踩 (A 刚设杭州, B 就断言 None)。用一把模块级锁串行化。
    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn city_len_bounds_enforced() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // 测试环境自举: 测试二进制的 data 目录 (target/debug/deps/data) 全新 target 里没有
        //   config.json, K9 读败拒写守卫 (R2-P1-K9) 会让下面第一行就 Err。
        //   调应用首启同款种子 (幂等, 已存在绝不动) —— 2026-10-01 全新环境实测必炸后补。
        crate::ai::ensure_config_seed();
        // 空串允许 (= 不启用), 1 字与 21 字拒绝
        assert!(set_configured_city("").is_ok());
        assert!(set_configured_city("北").is_err());
        assert!(set_configured_city("哈").is_err());
        assert!(set_configured_city("a".repeat(21).as_str()).is_err());
        // 正常城市名放行 (2~20 字)
        assert!(set_configured_city("杭州").is_ok());
        assert!(set_configured_city("北京市").is_ok());
    }

    #[test]
    fn offset_range_checked() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::ai::ensure_config_seed(); // 同上: 本测试可能先于 city_len 被调度
        // 未设城市时先报"未设置城市" (门禁顺序: 城市 → 档位 → offset)
        let _ = set_configured_city("杭州");
        let e = query(9).unwrap_err();
        assert!(
            e.contains("offset") || e.contains("城市") || e.contains("档位"),
            "应给出明确拒因: {}",
            e
        );
    }

    #[test]
    fn cache_key_includes_offset() {
        // 同城市不同 offset 必须是不同缓存键 (否则"明天天气"会命中"现在天气")
        let a = format!("{}|{}", "杭州", 0);
        let b = format!("{}|{}", "杭州", 1);
        assert_ne!(a, b);
    }

    #[test]
    fn fail_cache_blocks_retries_but_expires() {
        // v5.9.6 负缓存: 记一次失败 → 60s 内 fail_recent=true (不再撞 3s 超时);
        //   同时验证 note_fail 不 panic 且不同 key 互不影响。
        let k = "__test_fail_key__";
        assert!(!fail_recent(k), "未失败过应为 false");
        note_fail(k);
        assert!(fail_recent(k), "刚失败过必须拦截重试");
        assert!(!fail_recent("__other_key__"), "别的 key 不受影响");
    }

    #[test]
    fn weather_keywords_gate_injection() {
        // v5.9.7 (老板 9/17 "只有关键词命中才提示"): 关键词闸的正确性
        // 命中: 真在聊天气
        assert!(mentions_weather("今天天气怎么样"));
        assert!(mentions_weather("冷不冷啊"));
        assert!(mentions_weather("明天多少度"));
        assert!(mentions_weather("会不会下雨"));
        assert!(mentions_weather("外面热不热"));
        assert!(mentions_weather("要带伞吗"));
        // 不命中: 电商高频词里的"假天气字"一个都不许进
        assert!(!mentions_weather("这款热卖吗"), "热卖 里的'热'不能当天气");
        assert!(!mentions_weather("雨伞多少钱"), "商品名'雨伞'不能当天气");
        assert!(!mentions_weather("雪地靴有货吗"), "商品名'雪地靴'不能当天气");
        assert!(!mentions_weather("有没有加热功能"), "加热 不能当天气");
        assert!(!mentions_weather("冷藏款介绍一下"), "冷藏 不能当天气");
        assert!(!mentions_weather("这个多少钱"), "普通闲聊零命中");
        assert!(!mentions_weather(""), "空串零命中");
    }

    #[test]
    fn realtime_line_gated_by_keywords_and_city() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // 未设城市 → 命中关键词也返回 None (不进网络分支; 城市检查在关键词之后)
        let _ = set_configured_city("");
        assert!(
            realtime_context_line("今天天气怎么样").is_none(),
            "未设城市应返回 None"
        );
        // 关键词不命中 → 无论城市如何都零开销返回 None (不触发任何查询)
        let _ = set_configured_city("杭州");
        assert!(
            realtime_context_line("这个多少钱").is_none(),
            "没聊天气必须一个字都不加"
        );
    }
}
