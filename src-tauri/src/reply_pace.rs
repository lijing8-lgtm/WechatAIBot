// A27 (老板 9/3 拍板 D8 + D6): 发送节奏 + 长回复拆条 + 逐气泡回环匹配
//
// 12-04 老板令「回复需要尽量快速! 去除故意增加的延迟。链路本身时间就不确定, 不需要
//   再人为增加耗时」: D8 拟人打字延迟 (fast 挡 1s+80ms/字+40% 抖动, 50 字曾干等 5~7s,
//   上限 15s) 与 watcher 侧秒回禁令 2s 底**整体退役** — compute_send_delay_ms 只留
//   ≤300ms 窗口稳定微等待 (云端可调 0~300, 本地硬顶), 任何挡位/字数绝不超 300ms。
//   原 fast/natural 挡位与云端 timing 字段保留 (向后兼容), 不再参与首条延迟计算。
//
// D6 长回复拆条 (12-04 老板拍板做成设置开关, 默认关): 开启后 25~90 字回复拆 2 条
//   气泡依次发送, 间隔 1.5~3s 随机 (拟人感的本体, 只在开关开启时生效)。
//   计费不变: 拆条只是显示层多发气泡, 一次 LLM 调用仍记 1 条 (老板令 UI 注明
//   "回答 1 个问题只扣 1 条")。
//   - <25 字不拆 (拆了反而假), >90 字不拆 (LLM 结构化长文, 拆了易断列表)
//   - 首段 ≥6 字才值得拆; 所有段 ≥6 字
//   - 绝不打断数字/价格 ("1,000" "3.5" "1999 元")
//   - 切点优先: 空格 / 逗号组 / 句末标点
//
// 回环加固: 拆条后 OCR 可能只读到第 2/3 条气泡, 单值 last_reply 比对不上,
//   这里提供 ocr_matches_any_bubble 对"最近 N 条已发送气泡"逐条双向包含比对
//
// 零依赖随机: AtomicU64 + 时间戳种子的 LCG (63位乘法), 只用于抖动, 不需要密码学强度
use std::sync::atomic::{AtomicU64, Ordering};

// ============ 节奏挡位 ============

static PACE: once_cell::sync::Lazy<std::sync::Mutex<String>> = once_cell::sync::Lazy::new(|| {
    // 启动时从 config.json 读 (缺省 fast, 老板 9/11 拍板), set_reply_pace 命令写入后同步持久化
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&s).unwrap_or(serde_json::json!({}));
    let p = v
        .get("reply_pace")
        .and_then(|x| x.as_str())
        .unwrap_or("fast")
        .to_string();
    std::sync::Mutex::new(if p == "fast" { "fast".to_string() } else { "natural".to_string() })
});

/// 当前节奏挡位 ("natural" | "fast")
pub fn get_pace() -> &'static str {
    let g = PACE.lock().unwrap();
    if g.as_str() == "fast" { "fast" } else { "natural" }
}

/// 设置节奏挡位 (仅内存; 持久化由 lib.rs 的 set_reply_pace 命令写 config.json)
pub fn set_pace(pace: &str) -> &'static str {
    *PACE.lock().unwrap() = if pace == "fast" { "fast".to_string() } else { "natural".to_string() };
    get_pace()
}

// ============ LCG 随机 (零新依赖) ============

static LCG_STATE: AtomicU64 = AtomicU64::new(0);

fn next_rand() -> u64 {
    let cur = LCG_STATE.load(Ordering::Relaxed);
    let seed = if cur == 0 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64 | 1)
            .unwrap_or(0x9E3779B97F4A7C15)
    } else {
        cur
    };
    let next = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    LCG_STATE.store(next, Ordering::Relaxed);
    next
}

/// 首条气泡发送前的窗口稳定等待 (ms)。
/// 12-04 老板令「去除故意增加的延迟」: 原拟人打字延迟 (base+每字+40% 抖动) 整体退役,
///   本函数不再按字数/挡位计延迟, 只留一个 ≤300ms 的微等待让微信把消息渲染稳。
///   云端 fast_base_ms 仍可下发, 但本地硬顶 300ms — 云端给再大也放不出来 (防呆红线)。
pub fn compute_send_delay_ms(text: &str) -> u64 {
    let _ = text;
    const HARD_CAP_MS: u64 = 300;
    let t = crate::cloud_brain::config().timing;
    let base = t.fast_base_ms.clamp(0, HARD_CAP_MS);
    let total = base + next_rand() % (base / 4 + 1); // 0~25% 微抖动, 防每轮精确同值
    total.min(HARD_CAP_MS)
}

/// 拆条气泡间隔 (ms): 1500~3000 随机 (云端可调, 本地夹逼防呆)。
/// 只在拆条开关开启时才会被走到 (默认关 = 单气泡, 间隔不触发); 拟人连发节奏是
/// 该模式的本体, 12-04 全砍令砍的是"客户等回复"的首条延迟, 此间隔不在其列。
pub fn bubble_gap_ms() -> u64 {
    let t = crate::cloud_brain::config().timing;
    let lo = t.bubble_gap_min_ms.clamp(200, 10_000);
    let hi = t.bubble_gap_max_ms.clamp(lo, lo + 10_000);
    lo + next_rand() % (hi - lo + 1)
}

/// 逐字键入单字间隔 (ms): 14~38 随机 (老板 11/29 拍板, 参考企微线 KEYEVENTF_UNICODE 方案)。
///   配合 input::type_text_only 使用 —— 手速区间 26~70 字/秒, 与真人拼音上屏同量级;
///   固定间隔反而成指纹, 所以必须逐字随机。
pub fn type_char_gap_ms() -> u64 {
    14 + next_rand() % 25
}

/// 按整条长度分档的单字间隔 (ms): 短句 14~38 (拟人), 长回复 (>80 字) 6~16 (防整轮超时)。
///   分档口径对齐企微线(智能办公助手) input::send_unicode_text_humanized。
pub fn type_char_gap_ms_for(char_count: usize) -> u64 {
    if char_count > 80 {
        6 + next_rand() % 11 // 6~16
    } else {
        type_char_gap_ms()
    }
}

/// 逐字键入的额外停顿 (ms): 标点后小停、换行后大停, 模仿真人打字的思考/断句节奏。
pub fn type_punct_pause_ms(ch: char) -> u64 {
    match ch {
        '\n' | '\r' => 120 + next_rand() % 141, // 120~260
        '，' | '。' | '！' | '？' | '；' | '：' | '、' | ',' | '.' | '!' | '?' | ';' | ':' => {
            60 + next_rand() % 101 // 60~160
        }
        _ => 0,
    }
}

// ============ D6 拆条 (纯函数) ============

/// A27: 25~90 字的回复拆成 2~3 条气泡; 其余原样返回 (单元素 Vec)。
/// 12-04 老板拍板「拆条做成设置开关, 默认关」: 关 = 一问一答单条直发 (最快);
///   开 = 拟人拆条。计费不变 — 拆条只是显示层多发气泡, 一次 LLM 调用仍记 1 条
///   (reply_pipeline 步骤4 M2 口径; 老板令 UI 注明"回答 1 个问题只扣 1 条")。
/// 三处发送链 (watcher 被动/主动外发/scheduled 定时) 都经本入口, 闸门在此统一生效。
pub fn split_bubbles(text: &str) -> Vec<String> {
    if !crate::settings::split_bubbles() {
        return vec![text.trim().to_string()];
    }
    split_bubbles_enabled(text)
}

/// 拆条核心 (纯函数, 与进程全局开关解耦) — 单测直测本函数, 不碰 settings 全局态
pub fn split_bubbles_enabled(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    if n < 25 || n > 90 {
        return vec![text.trim().to_string()];
    }

    // 候选切点: 边界标点之后的 char index
    let is_boundary =
        |c: char| matches!(c, ' ' | '，' | ',' | '、' | '。' | '！' | '？' | '!' | '?' | '~' | '；' | ';' | '…');
    let mut cuts: Vec<usize> = Vec::new();
    for i in 0..n {
        if is_boundary(chars[i]) {
            let prev = if i > 0 { chars[i - 1] } else { '\0' };
            let next = if i + 1 < n { chars[i + 1] } else { '\0' };
            if breaks_number_or_price(prev, chars[i], next) {
                continue; // 绝不打断数字/价格
            }
            cuts.push(i + 1);
        }
    }
    if cuts.is_empty() {
        return vec![text.trim().to_string()];
    }

    let min_seg = 6usize; // 首段 ≥6 字才值得拆; 所有段都 ≥6
    // v5.9.14 (老板 9/19 深夜实拍聊天图 + 当面训对面 AI"我问一句你回答一长串"):
    //   ≥55 字试 3 段的老策略让一问炸出 3-4 条连珠炮 (复读那条再叠一条 = 4 条)。
    //   上限收到 2 段: 拟人感保留, 连发最多两条。治"话痨"靠两条腿: 这里砍段数,
    //   build_prompt_v2 的短句指令压 LLM 输出长度 (双保险)。
    let seg_counts: &[usize] = &[2];
    for &k in seg_counts {
        let segs = if k == 3 {
            let c1 = pick_cut(&cuts, n / 3, min_seg, n - 2 * min_seg);
            let c1 = match c1 { Some(c) => c, None => continue };
            let c2 = pick_cut(&cuts, 2 * n / 3, c1 + min_seg, n - min_seg);
            match c2 {
                Some(c2) => build_segments(&chars, &[c1, c2]),
                None => continue,
            }
        } else {
            let c = pick_cut(&cuts, n / 2, min_seg, n - min_seg);
            match c {
                Some(c) => build_segments(&chars, &[c]),
                None => continue,
            }
        };
        // 校验: 每段 (trim 后) ≥6 字才算拆成功
        if segs.iter().all(|s| s.chars().count() >= min_seg) {
            return segs;
        }
    }
    vec![text.trim().to_string()]
}

/// 在候选切点里挑离 target 最近、且落在 [min, max] 区间的切点
fn pick_cut(cuts: &[usize], target: usize, min: usize, max: usize) -> Option<usize> {
    cuts.iter()
        .copied()
        .filter(|&c| c >= min && c <= max)
        .min_by_key(|&c| (c as isize - target as isize).abs())
}

/// 按 cut 索引切段 (切点=边界标点之后, 标点归前段), 各段 trim
fn build_segments(chars: &[char], cuts: &[usize]) -> Vec<String> {
    let mut segs: Vec<String> = Vec::new();
    let mut start = 0usize;
    for &c in cuts {
        segs.push(chars[start..c].iter().collect::<String>().trim().to_string());
        start = c;
    }
    segs.push(chars[start..].iter().collect::<String>().trim().to_string());
    segs.retain(|s| !s.is_empty());
    segs
}

/// 切点是否会打断数字/价格:
///   "1,000" (千分位) / "3.5" (小数): ASCII ',' '.' 两侧都是数字
///   "1999 元" / "50 块": 空格边界后紧跟货币单位且前面是数字
fn breaks_number_or_price(prev: char, boundary: char, next: char) -> bool {
    let d = |c: char| c.is_ascii_digit() || ('０'..='９').contains(&c);
    if (boundary == ',' || boundary == '.') && d(prev) && d(next) {
        return true;
    }
    if boundary == ' ' && d(prev) && matches!(next, '元' | '块' | '毛' | '角' | '%') {
        return true;
    }
    false
}

// ============ 逐气泡回环匹配 (纯函数) ============

/// A27: OCR 文本是否命中任意一条"最近已发送气泡" (双向包含, v5.17 同款逻辑)
///   - bubble.contains(ocr): OCR 只读到半条气泡 (仅当 ocr ≥ 4 字符才生效, 见下)
///   - ocr.contains(bubble): OCR 读到整条气泡
/// v5.7.5 单字误伤根治: `bubble.contains(ocr)` 方向对极短 ocr 高误报
///   (客户发单字"发", 只要它是某条 AI 气泡子串即被当回环吞掉, 违反 100% 每条必回)。
///   该方向仅在 ocr ≥ 4 字符时生效; 真正的回环 (AI 长气泡漏字读回) 长度 ≥ 4, 照常命中。
///   反向 `ocr.contains(bubble)` 要求 ocr ≥ bubble 长度, 本就伤不到短消息, 不动。
pub fn ocr_matches_any_bubble(ocr: &str, bubbles: &[String]) -> bool {
    let trimmed_ocr = ocr.trim();
    if trimmed_ocr.is_empty() {
        return false;
    }
    let ocr_len = trimmed_ocr.chars().count();
    bubbles.iter().any(|b| {
        let tb = b.trim();
        !tb.is_empty()
            && (trimmed_ocr.contains(tb)
                || (ocr_len >= 4 && tb.contains(trimmed_ocr)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // PACE 是进程级全局, 节奏相关测试串行执行避免互相干扰
    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    // ============ split_bubbles ============

    #[test]
    fn test_split_short_no_split() {
        // <25 字不拆
        assert_eq!(split_bubbles_enabled("行 我看到啦").len(), 1);
        assert_eq!(split_bubbles_enabled("在的哈 您说").len(), 1);
        // 空文本
        assert_eq!(split_bubbles_enabled("").len(), 1);
    }

    #[test]
    fn test_split_too_long_no_split() {
        // >90 字不拆 (LLM 结构化长文)
        let long_text = "这是一段很长的回复。".repeat(20); // 200 字
        assert_eq!(split_bubbles_enabled(&long_text).len(), 1);
    }

    #[test]
    fn test_split_normal_two_bubbles() {
        // 25~54 字 → 2 段
        let text = "这个我给您确认一下具体的到货时间哈 您先别着急 我马上去仓库问一下情况";
        let n = text.chars().count();
        assert!(n >= 25 && n <= 54, "len={}", n);
        let segs = split_bubbles_enabled(text);
        assert_eq!(segs.len(), 2, "segs={:?}", segs);
        // 每段 ≥6 字
        assert!(segs.iter().all(|s| s.chars().count() >= 6));
        // 每段都是原文的子串 (拆条只切不改编)
        for s in &segs {
            assert!(text.contains(s.as_str()), "段不是原文子串: '{}' in '{}'", s, text);
        }
    }

    #[test]
    fn test_split_longer_three_bubbles() {
        // v5.9.14 (老板 9/19 深夜令"我问一句你回答一长串"): ≥55 字也**最多拆 2 段** —
        //   老 3 段策略实测一问炸出 3 条连发, 加复读那条 4 条, 客户烦。
        let text = "好的这个型号我们有现货的哈 今天下单明天就能给您发出去 另外快递我们默认发顺丰 下雨天可能会晚一天到 有其他问题随时问我";
        let n = text.chars().count();
        assert!(n >= 55, "len={}", n);
        let segs = split_bubbles_enabled(text);
        assert!(segs.len() >= 1 && segs.len() <= 2, "最多两条: segs={:?}", segs);
        assert!(segs.iter().all(|s| s.chars().count() >= 6));
    }

    #[test]
    fn test_split_never_break_price() {
        // 价格 "1999元" 不能被拆断
        let text = "这个价格是1999元，可以小刀，你要的话今天就能发，运费这边给您出";
        let segs = split_bubbles_enabled(text);
        assert!(segs.len() >= 1);
        // "1999元" 必须完整出现在某一段里
        assert!(
            segs.iter().any(|s| s.contains("1999元")),
            "价格被拆断了: {:?}",
            segs
        );
    }

    #[test]
    fn test_split_never_break_thousands_separator() {
        // 千分位 "1,000" 不能拆成 "1," + "000"
        let text = "这款活动价是1,000元整，现在下单还有赠品，需要的抓紧拍下，数量不多了哈";
        let segs = split_bubbles_enabled(text);
        assert!(segs.iter().any(|s| s.contains("1,000")), "千分位被拆断: {:?}", segs);
    }

    #[test]
    fn test_split_address_sentence() {
        // 地址类: 逗号/空格边界切, 地址主体不碎
        let text = "收货地址发我一下哈 收件人和电话也要 一会我让仓库直接安排发货 你放心好了";
        let segs = split_bubbles_enabled(text);
        assert!(segs.len() >= 2 && segs.len() <= 3, "segs={:?}", segs);
        assert!(segs.iter().all(|s| s.chars().count() >= 6));
    }

    #[test]
    fn test_split_question_ending() {
        // 问句结尾: 末段保留 '?'
        let text = "您这边是要大的还是小的呢 两个价钱差得挺多的 小的更划算一些 您平时用哪个多？";
        let segs = split_bubbles_enabled(text);
        assert!(segs.len() >= 2, "segs={:?}", segs);
        let last = segs.last().unwrap();
        assert!(last.ends_with('？') || last.ends_with('?'), "末段问号丢失: {:?}", segs);
    }

    // ============ compute_send_delay_ms ============

    #[test]
    fn test_delay_hard_capped_300() {
        // 12-04 老板令「人为延迟全砍」: 任何挡位/任何字数, 首条等待绝不超 300ms
        let _g = TEST_LOCK.lock().unwrap();
        let long = "字".repeat(500);
        for pace in ["natural", "fast"] {
            set_pace(pace);
            for t in ["好", "一二三四五六七八九十", long.as_str()] {
                for _ in 0..20 {
                    let d = compute_send_delay_ms(t);
                    assert!(d <= 300, "人为延迟未砍干净 (12-04 令): pace={} len={} d={}", pace, t.len(), d);
                }
            }
        }
        set_pace("fast");
    }

    #[test]
    fn test_split_gate_defaults_off() {
        // 12-04 老板拍板: 拆条默认关 — split_bubbles 入口恒单条 (进程默认无 config 字段);
        // 开关核心 split_bubbles_enabled 不受开关影响, 该归拆还拆
        let _g = TEST_LOCK.lock().unwrap();
        let text = "这个我给您确认一下具体的到货时间哈 您先别着急 我马上去仓库问一下情况";
        assert_eq!(split_bubbles(text).len(), 1, "开关默认关, 必须单条");
        assert!(split_bubbles_enabled(text).len() >= 2, "核心拆条函数不受开关影响");
    }

    #[test]
    fn test_bubble_gap_bounds() {
        for _ in 0..50 {
            let g = bubble_gap_ms();
            assert!((1500..=3000).contains(&g), "g={}", g);
        }
    }

    // ============ ocr_matches_any_bubble (逐气泡回环) ============

    #[test]
    fn test_two_bubbles_read_by_ocr_no_retrigger() {
        // 核心场景: 拆成两条气泡发出后, OCR 分两轮分别读到, 每轮都必须被判"自己发的"
        let bubbles = vec![
            "这个我给您确认一下".to_string(),
            "稍后马上回您哈".to_string(),
        ];
        // OCR 整条读到第 2 条 → 命中
        assert!(ocr_matches_any_bubble("稍后马上回您哈", &bubbles));
        // OCR 漏字读到半条 → 命中 (ocr 是 bubble 子串)
        assert!(ocr_matches_any_bubble("马上回您", &bubbles));
        // OCR 读到第 1 条 → 命中
        assert!(ocr_matches_any_bubble("这个我给您确认一下", &bubbles));
        // 对方正常新消息 → 不命中
        assert!(!ocr_matches_any_bubble("那你们几点下班", &bubbles));
        // 空 OCR → 不命中
        assert!(!ocr_matches_any_bubble("", &bubbles));
        // 空气泡列表 → 不命中
        assert!(!ocr_matches_any_bubble("稍后马上回您哈", &[]));
    }

    #[test]
    fn single_char_peer_is_not_swallowed_by_bubble_substring() {
        // v5.7.5 单字误伤回归: 客户发单字/短词 (如"发"), 只要它是某条已发气泡的子串,
        // 改前会被 `bubble.contains(ocr)` 当回环吞掉 → 违反 100% 每条必回。
        // 现该方向要求 ocr ≥ 4 字符, 单字天然绕过 → 不被吞, 正常按内容回。
        let bubbles = vec!["自拍照发您啦".to_string(), "麻烦稍等一下哈".to_string()];
        assert!(!ocr_matches_any_bubble("发", &bubbles), "单字'发'不应被气泡子串吞掉");
        assert!(!ocr_matches_any_bubble("好", &["好的收到啦".to_string()]), "单字'好'不应被吞");
        assert!(!ocr_matches_any_bubble("在", &["在的哈您说".to_string()]), "单字'在'不应被吞");
        assert!(!ocr_matches_any_bubble("嗯", &["嗯呢好的".to_string()]), "单字'嗯'不应被吞");
        // 3 字符短词同样 <4, 不被吞 (保守边界: 阈值定在 4)
        assert!(!ocr_matches_any_bubble("多少钱", &["多少钱都给您便宜".to_string()]));
    }

    #[test]
    fn genuine_deadloop_fragment_still_swallowed() {
        // 反向锁死: 真正的回环 (AI 自己长气泡被漏字读回) peer ≥ 4, 仍须命中剔除,
        // 证明加 ≥4 前置没削弱死循环治理。
        let bubbles = vec!["您好, 请问有什么可以帮您的呢".to_string()];
        // OCR 漏字读到气泡中段 (≥4) → 命中
        assert!(ocr_matches_any_bubble("请问有什么可以帮", &bubbles), "长漏字片段仍应命中");
        // OCR 整条读到 (≥4, 走正向 ocr.contains(bubble)) → 命中
        assert!(ocr_matches_any_bubble("您好, 请问有什么可以帮您的呢", &bubbles));
    }

    // 11/29 逐字键入节奏 (企微线同款口径): 间隔落在档位区间内, 长句自动提速
    #[test]
    fn type_char_gap_bounds_and_tiers() {
        let _g = TEST_LOCK.lock().unwrap();
        for _ in 0..2000 {
            let short = type_char_gap_ms_for(20);
            assert!((14..=38).contains(&short), "短句间隔越界: {}", short);
            let long = type_char_gap_ms_for(200);
            assert!((6..=16).contains(&long), "长回复间隔越界: {}", long);
        }
        // 80 字是分界: 80 走 14~38, 81 走 6~16
        assert!((14..=38).contains(&type_char_gap_ms_for(80)));
        assert!((6..=16).contains(&type_char_gap_ms_for(81)));
    }

    // 11/29: 换行大停 (120~260), 标点小停 (60~160), 普通字不停
    #[test]
    fn type_punct_pause_bounds() {
        let _g = TEST_LOCK.lock().unwrap();
        for _ in 0..2000 {
            let nl = type_punct_pause_ms('\n');
            assert!((120..=260).contains(&nl), "换行停顿时长越界: {}", nl);
            let p = type_punct_pause_ms('，');
            assert!((60..=160).contains(&p), "标点停顿时长越界: {}", p);
        }
        assert_eq!(type_punct_pause_ms('好'), 0);
        assert_eq!(type_punct_pause_ms('a'), 0);
    }
}
