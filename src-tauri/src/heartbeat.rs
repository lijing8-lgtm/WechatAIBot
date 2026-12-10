// heartbeat.rs - v5.9.91 (老板 12-08 拍板: 修 Heartbeats 表全空 — 客户行为统计从未上报落库)
// 背景: wechatbot-auth 库的 Heartbeats 表自建成以来 0 行 (12-08 查账实锤),
//   运营侧看不到任何客户的回复量/触发量/知识库命中 — 因为客户端从不发、服务端也从未有接收端点。
// 本模块: 每 30 分钟把当日 stats 计数 (fires/replies/kb_hits) + hwid POST 到
//   wechatbot-auth /api/heartbeat (JWT 鉴权, 服务端按 user→active license 解析 LicenseId 落库)。
// 设计约束:
//   - 后台线程零阻塞主流程 (同 limits::start_quota_tick 先例); 失败只 warn 不弹 UI、不重试风暴。
//   - 未登录/无密码 → 静默跳过本轮 (ensure_token 自己会报"未登录", 这里吞掉)。
//   - 计数口径 = stats.rs 当日快照 (与主页"今日回复"同源, 运营对账两不吃亏)。
//   - WechatVersion/LlmProvider 第一版留 NULL (列可空), 客户微信版本分布留后续采集补上。
use std::sync::atomic::{AtomicBool, Ordering};

/// 上报周期: 30 分钟 (与额度 tick 同频, 单客户日请求 ≤48 次, 服务端压力可忽略)
const HEARTBEAT_TICK_SECS: u64 = 1800;
/// 启动后首报延迟: 60 秒 (避开启动风暴: kb_pack boot/备份/backfill 都在头几十秒)
const FIRST_DELAY_SECS: u64 = 60;

static TICK_STARTED: AtomicBool = AtomicBool::new(false);

/// 组装当日心跳负载 (纯函数, 单测钉死字段口径)
pub fn build_body(hwid: &str, fires: u32, replies: u32, kb_hits: u32) -> serde_json::Value {
    serde_json::json!({
        "hwid": hwid,
        "trigger_count": fires,
        "reply_count": replies,
        "kb_hit_count": kb_hits,
    })
}

/// v5.9.92 (12-10): 从 AUTH_CLIENT 内存配置取 hwid。
///   旧实现读磁盘 config.json —— 但 A38 起 hwid 是启动时内存生成、刻意不落盘
///   (设备指纹写盘会泄露), 磁盘恒无 hwid → 上报恒空串 → 云端 Hwid 列全 NULL。
fn local_hwid() -> String {
    crate::auth::AUTH_CLIENT.auth_hwid()
}

/// 单次上报: 采集 → JWT POST → 失败只 warn。返回 Err 供单测/手动触发观察。
pub fn heartbeat_once() -> Result<(), String> {
    let snap = crate::stats::get_snapshot();
    let t = &snap.today;
    // 全 0 且从未登录过也发? 不发: 零数据心跳只会淹没有效记录
    if t.fires == 0 && t.replies == 0 && t.kb_hits == 0 {
        return Ok(());
    }
    let body = build_body(&local_hwid(), t.fires, t.replies, t.kb_hits);
    let base = crate::auth::AUTH_CLIENT.auth_base_url()?;
    let url = format!("{}/api/heartbeat", base.trim_end_matches('/'));
    crate::auth::AUTH_CLIENT.with_token_retry(|token| {
        let client = crate::net::client_builder()
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|_| "HTTP 客户端构造失败".to_string())?;
        let resp = client
            .post(&url)
            .bearer_auth(token)
            .json(&body)
            .send()
            .map_err(|_| "心跳上报网络连接失败".to_string())?;
        let status = resp.status();
        if status.is_success() {
            Ok(())
        } else {
            // 错误串绝不拼聊天正文 (C8): 状态码 + 固定短语即可
            Err(format!("心跳上报 HTTP {}", status.as_u16()))
        }
    })
}

/// 启动心跳上报线程 (幂等, 同 limits::start_quota_tick 模式)
pub fn start_heartbeat_tick() {
    if TICK_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::Builder::new()
        .name("heartbeat-tick".into())
        .spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(FIRST_DELAY_SECS));
            loop {
                if let Err(e) = heartbeat_once() {
                    // 未登录/离线属常态, warn 级足够 (release 下不刷屏 UI)
                    crate::runtime_log::warn(&format!("[heartbeat] 上报跳过: {}", e));
                }
                std::thread::sleep(std::time::Duration::from_secs(HEARTBEAT_TICK_SECS));
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_body_field_contract() {
        // 字段名与服务端 /api/heartbeat 解析口径一钉 (改名必红)
        let b = build_body("HW123", 7, 5, 2);
        assert_eq!(b["hwid"], "HW123");
        assert_eq!(b["trigger_count"], 7);
        assert_eq!(b["reply_count"], 5);
        assert_eq!(b["kb_hit_count"], 2);
        // 严禁把聊天内容/手机号塞进负载
        let s = b.to_string();
        assert!(!s.contains("phone"), "心跳负载不得含手机号字段");
    }

    #[test]
    fn build_body_zero_safe() {
        let b = build_body("", 0, 0, 0);
        assert_eq!(b["trigger_count"], 0);
    }
}
