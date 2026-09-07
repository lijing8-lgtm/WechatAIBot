//! soak.rs — v5.6.1 P0-3 (老板目标模式 9/7 拍板路线①): app 内测试挂机模式。
//!
//! 开关: 环境变量 WEIKEAI_SOAK=1 (普通用户/生产路径完全不进这里, 出包零影响)。
//!
//! 设计: 挂的是**真实进程** — tauri 事件循环 / main_loop / A45 看门狗 / quota_tick /
//! 前端 webview / runtime_log / stats 全部真实运行; 唯独"消息来源"与"AI 端点"被替换:
//!   - 本进程内 mock HTTP 服务器 (127.0.0.1:WEIKEAI_SOAK_PORT, 默认 44610) 扮演
//!     auth 登录 + ai chat + quota 三个端点 → 登录/LLM 走**真实客户端代码路径**
//!     (真实 reqwest/JWT/解析), 零云端流量、零成本;
//!   - 注入器线程按 WEIKEAI_SOAK_INTERVAL_MS (默认 30s) 合成一条客户消息,
//!     走真实 ReplyPipeline::process (白名单→KB→RAG→LLM→回复产出)。
//!
//! 不碰真实微信: watcher/触发器只在用户点「开始运行」后才启动 (poc106 拍板),
//! soak 不点; 注入器直接驱动 pipeline, 全程零窗口点击、零 OCR、零键鼠。
//!
//! 指标: 每条消息延迟追加 data/soak_metrics.jsonl (P95 报告用);
//! 内存/看门狗/卡死由 scripts/run-soak.ps1 外部采样 + runtime.log grep 汇总。

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub fn enabled() -> bool {
    std::env::var("WEIKEAI_SOAK")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn port() -> u16 {
    std::env::var("WEIKEAI_SOAK_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(44610)
}

fn interval_ms() -> u64 {
    std::env::var("WEIKEAI_SOAK_INTERVAL_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30_000)
}

fn llm_delay_ms() -> u64 {
    std::env::var("WEIKEAI_SOAK_LLM_DELAY_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1_200)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// v5.6.1 P0-3 入口 (lib.rs run() 最先调用): soak 模式走纯 headless 挂机,
///   完全不进 tauri/WebView2 —— 正式实例同标识运行时 WebView2 UDF 被锁会让
///   窗口创建失败秒退 (182ms 实测), 且 headless 天然零窗口/零干扰/零微信。
///   挂机覆盖的原生服务层: quota tick / runtime_log / stats / ReplyPipeline 全链
///   (白名单→KB→RAG→真实 reqwest 登录+LLM HTTP→回复) / history / 事件埋点。
pub fn run_headless() {
    let log_path = crate::screenshot::data_path("runtime.log");
    if let Err(e) = crate::runtime_log::init(log_path.to_string_lossy().as_ref()) {
        eprintln!("[FATAL] runtime_log init failed: {}", e);
    }
    crate::runtime_log::info(&format!(
        "WechatAIBot-Rust SOAK headless 启动, exe={:?}, pid={}",
        std::env::current_exe().ok(),
        std::process::id()
    ));
    // mock 端点必须先于 quota tick 首跑 (冒烟实测: 反过来首 tick 会 login 失败)
    let port = port();
    std::thread::spawn(move || mock_server_loop(port));
    // 与真实 boot 同款后台服务: quota tick (云端配额刷新循环, 指向 mock 端点)
    crate::limits::quota_tick_once();
    crate::limits::start_quota_tick();
    std::thread::spawn(injector_loop);
    crate::runtime_log::info(&format!(
        "[soak] mock端点=127.0.0.1:{}, 注入间隔={}ms, LLM模拟延迟={}ms",
        port,
        interval_ms(),
        llm_delay_ms()
    ));
    // 停机文件轮询: 驱动脚本写入 stop 文件后优雅退出
    let stop = crate::screenshot::data_path("SOAK_STOP");
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if stop.exists() {
            crate::runtime_log::info("[soak] 收到停机文件, 优雅退出");
            return;
        }
    }
}

// ===== mock 服务器 (auth login / ai chat / ai quota) =====

fn mock_server_loop(port: u16) {
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(e) => {
            crate::runtime_log::err(&format!("[soak] mock 端口 {} 绑定失败: {} (登录/LLM 将失败)", port, e));
            return;
        }
    };
    crate::runtime_log::info(&format!("[soak] mock 服务器已监听 127.0.0.1:{}", port));
    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                std::thread::spawn(move || handle_conn(s));
            }
            Err(_) => continue,
        }
    }
}

fn handle_conn(mut stream: std::net::TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    // 读到头部结束
    let head_end = loop {
        match stream.read(&mut tmp) {
            Ok(0) => return,
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
                    break pos + 4;
                }
                if buf.len() > 1 << 20 {
                    return;
                }
            }
            Err(_) => return,
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let first_line = head.lines().next().unwrap_or("").to_string();
    // 消费 body (按 Content-Length)
    let content_len = head
        .to_ascii_lowercase()
        .lines()
        .find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()))
        .unwrap_or(0);
    while buf.len() < head_end + content_len {
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(_) => break,
        }
    }

    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    // 模拟 LLM 思考延迟 (只对 chat; 让 P95 延迟有真实量级)
    if path.starts_with("/api/ai/chat") {
        std::thread::sleep(Duration::from_millis(llm_delay_ms()));
    }
    let (status, body) = route(method, path);
    let resp = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        status.0,
        status.1,
        body.len(),
        body
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

fn route(method: &str, path: &str) -> ((u16, &'static str), String) {
    let path = path.split('?').next().unwrap_or(path);
    match (method, path) {
        ("POST", "/api/auth/login") => (
            (200, "OK"),
            format!(
                "{{\"code\":0,\"message\":\"ok\",\"token\":\"soak-mock-jwt-{}\",\"user\":{{\"id\":1,\"phone\":\"13800000000\"}},\"account\":{{\"plan\":\"std\"}}}}",
                now_secs()
            ),
        ),
        ("POST", "/api/ai/chat") => {
            // 回复轮换 — 模拟生产 LLM 每次措辞不同; 若固定一句, 死循环防线
            // (DEAD_LOOP_WINDOW=10 连续雷同回复即拦) 会在第 10 条后全部拦截 (冒烟实测)
            static REPLY_IDX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            const REPLIES: [&str; 12] = [
                "好的,收到啦!这边马上给您安排,请稍等~",
                "在的呢亲,这个问题我看一下马上回复您~",
                "收到!稍等,我帮您查一下详细信息~",
                "嗯嗯,可以的,您放心,这边给您备注好~",
                "您好,在的,您说的这个情况没问题~",
                "好嘞,我这就去帮您确认,稍等一下哈~",
                "没问题,您放心,有消息我第一时间告诉您~",
                "在的在的,您稍等,我看看库存情况~",
                "好的,感谢您的耐心等待,马上给您答复~",
                "收到收到,这个好办,您就放心吧~",
                "亲,这个可以有,回头我给您留一个~",
                "嗯,理解您的意思了,这就给您处理哈~",
            ];
            let n = REPLY_IDX.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % REPLIES.len();
            let content = REPLIES[n].replace('"', "\\\"");
            (
                (200, "OK"),
                format!(
                    "{{\"choices\":[{{\"message\":{{\"content\":\"{}\"}}}}],\"usage\":{{\"prompt_tokens\":37,\"completion_tokens\":18}}}}",
                    content
                ),
            )
        }
        ("GET", "/api/ai/quota") => (
            (200, "OK"),
            format!(
                "{{\"success\":true,\"tier\":\"std\",\"monthly\":2800,\"month_used\":33,\"month_left\":2767,\"month_transferred\":2100,\"weekly\":700,\"week_used\":12,\"week_left\":688,\"week_cap\":700,\"week_reset_ts\":{},\"bonus\":0,\"daily\":100,\"day_used\":5}}",
                now_secs() + 7 * 86400
            ),
        ),
        _ => ((404, "Not Found"), "{\"message\":\"soak mock 404\"}".to_string()),
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|w| w == needle)
}

// ===== 注入器 (合成客户消息 → 真实 pipeline) =====

fn injector_loop() {
    // 暖机: 等 tauri 窗口/配置/auth 就绪
    std::thread::sleep(Duration::from_secs(20));
    let interval = Duration::from_millis(interval_ms().max(1_000));
    let db_path = crate::screenshot::data_path("soak_history.db");
    let history = match crate::history_store::HistoryStore::new(db_path) {
        Ok(h) => h,
        Err(e) => {
            crate::runtime_log::err(&format!("[soak] history store 创建失败: {} (注入器退出)", e));
            return;
        }
    };
    let whitelist = vec![crate::reply_pipeline::AutoReplyEntry {
        name: "soak测试客户".to_string(),
        persona: String::new(),
    }];
    let mut pipeline = crate::reply_pipeline::ReplyPipeline::new(history, whitelist);

    let msgs: [&str; 40] = [
        "你好,在吗?", "这件还有货吗?", "发货到上海要几天?", "能便宜一点吗?", "质量怎么样啊?",
        "怎么付款?", "多久能到货?", "有其他颜色吗?", "可以退换货吗?", "包邮吗?",
        "适合身高170穿吗?", "面料是什么成分?", "洗了会掉色吗?", "有实体店吗?", "能发个细节图吗?",
        "和图片一样吗?", "尺码偏大还是偏小?", "有哪些规格?", "保修多久?", "是正品吗?",
        "能开发票吗?", "支持货到付款吗?", "多久发货?", "用的什么快递?", "能发顺丰吗?",
        "批量采购有优惠吗?", "晚上几点前下单今天发?", "缺货了什么时候补?", "能定制logo吗?", "有赠品吗?",
        "包装结实吗?", "第一次买有什么优惠?", "会员有什么福利?", "能不能再送个小礼物?", "评价是真的吗?",
        "和不粘锅套装哪个划算?", "适合送礼吗?", "冬天用会冷吗?", "安装麻烦吗?", "有说明书吗?",
    ];
    let metrics_path = crate::screenshot::data_path("soak_metrics.jsonl");
    let mut i: u64 = 0;
    crate::runtime_log::info("[soak] 注入器就绪, 开始合成消息");
    loop {
        std::thread::sleep(interval);
        // 序号盐值保证每条消息唯一 — 否则 40 条轮换 + 高频注入会触发死循环防线
        // (老板 9/5 拍板: 客户连问同题 → 暂缓回复, 这是生产正确行为, soak 不该踩它)
        let msg = format!("{} (单号{})", msgs[(i % 40) as usize], i + 1);
        let t0 = Instant::now();
        crate::reply_pipeline::stage_mark(2); // 看门狗埋点: 模拟真实阶段推进
        crate::status::STATUS.publish(
            crate::status::BotStage::MessageReceived,
            "soak测试客户",
            format!("soak 消息 #{}: {}", i + 1, msg),
        );
        let result = pipeline.process("soak测试客户", &msg, None);
        crate::reply_pipeline::stage_mark(0); // 本轮结束 → 空闲 (真实流程同款)
        let latency = t0.elapsed().as_millis() as u64;
        let line = format!(
            "{{\"ts\":{},\"seq\":{},\"msg\":\"{}\",\"latency_ms\":{},\"action\":\"{}\",\"reason\":\"{}\",\"replied\":{}}}\n",
            now_secs(),
            i + 1,
            msg,
            latency,
            result.action,
            result.reason.replace('"', "'"),
            result.action == "reply"
        );
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&metrics_path)
        {
            let _ = f.write_all(line.as_bytes());
        }
        if i % 10 == 0 {
            crate::runtime_log::info(&format!(
                "[soak] 消息 #{} latency={}ms action={} reason={}",
                i + 1,
                latency,
                result.action,
                result.reason
            ));
        }
        i += 1;
    }
}
