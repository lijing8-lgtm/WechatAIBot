// emoji_codes.rs — 微信官方表情·文字指令 (老板 9/11 拍板: "像千牛那样输入字符产生表情")
// 机制 (老板真机实证): PC 微信输入框打 /表情名 发送后自动转成官方表情;
//   表外名字不转、以原样文字发出 (/微笑 ✓ /捂脸 ✗) → 白名单绝不能抄网上列表,
//   唯一可信来源 = 本机探测 (WEIKEAI_EMOJI_PROBE=1, 见 run_probe_and_exit)。
// 安全模型: 纯文本通道 — 和回复正文同一条 TSF 注入链, 零坐标点击/零面板操作/零素材文件。
//   模型侧只允许输出 [表情:名字] 标记; 发送前翻译, 白名单外剥除, 标记永不穿帮到客户窗口。

use std::path::PathBuf;

/// 探测候选集 (老板 9/11 拍板 "10 个左右常用"; 全部经典代表情 — 捂脸/笑哭等新代已实测不转)
pub const CANDIDATES: [&str; 10] = [
    "微笑", "呲牙", "得意", "流泪", "撇嘴", "发呆", "强", "握手", "咖啡", "玫瑰",
];

/// 白名单落盘路径: data/emoji_whitelist.json (探测写, 回复链读)
pub fn whitelist_path() -> PathBuf {
    let mut p = crate::screenshot::rel_path("data");
    p.push("emoji_whitelist.json");
    p
}

/// 读白名单; 文件不存在/损坏 → 空表 (= 功能整体关闭: 提示词不注入, 标记照剥)
pub fn load_whitelist() -> Vec<String> {
    let raw = match std::fs::read_to_string(whitelist_path()) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let v: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    v.get("names")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|n| n.as_str())
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty() && n.chars().count() <= 12)
                .take(20) // 安全上限: 提示词块不因坏文件膨胀
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_whitelist(names: &[String]) -> Result<(), String> {
    let path = whitelist_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let json = serde_json::json!({ "names": names, "probed_at": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string() });
    std::fs::write(&path, serde_json::to_string_pretty(&json).unwrap_or_default())
        .map_err(|e| format!("write {}: {}", path.display(), e))
}

/// 提示词块 (拼 system 恒定段; 白名单空 → "" = 不注入, A30 前缀缓存不变量不受逐轮影响)
pub fn emoji_prompt_block() -> String {
    let wl = load_whitelist();
    emoji_prompt_block_with(&wl)
}

/// v5.9.10 (老板 9/18 拍板 A "用提示词管控概率"): 这一段对话是否开放表情。
///   为什么按**对话**而不是按**每条消息**掷骰子: 同一段对话里时有时无, 客户视角像换了个人;
///   锚在会话上则"要么这段一直可用、要么这段完全不提", 行为一致。
///   为什么是确定性哈希而不是随机数: 重启/重跑同一段对话结果稳定, 可复现可排查;
///   随机数会让"这条为什么带表情"永远说不清。
///   实测背景: 提示词已写"默认不用/每 5~10 条最多 1 次"(9/15 改过) 仍条条带 [咖啡] —— 
///   因为 RAG 教材里 46% 带表情 (见 ai::strip_emoji_for_example), 教材压过指令。
///   现在教材已洗白, 这层再按 ~30% 的对话给出"可用表情"指令, 期望整体降到偶尔出现。
pub fn emoji_allowed_for_chat(chat_title: &str) -> bool {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    chat_title.trim().hash(&mut h);
    // 大脑上云 (v5.9.19): 开放比例走云端配置 (默认 3/10 与旧硬编码一致), 本地夹逼防呆
    let e = crate::cloud_brain::config().emoji;
    let den = e.open_den.clamp(1, 100);
    let num = e.open_num.clamp(0, den);
    h.finish() % den < num
}

/// 不带概率闸的版本 (保留给单测/无 chat 上下文场景)
pub fn emoji_prompt_block_with(names: &[String]) -> String {
    if names.is_empty() {
        return String::new();
    }
    // v5.8.22 (老板 9/15 反馈"带表情的概率太高了"): 措辞从"每 3~5 条 1 个"改"默认不用"。
    // v5.9.27 第二性审查 (老板 9/23 "不要过分限制模型的发挥"): ~250 字 → ~100 字 —
    //   ①"每 5~10 条最多 1 次"/"绝不允许连续两条"是模型无法跨回复跟踪的配额, 删;
    //     换成它真能自查的 "别连着几条都带" (system 里有「你最近回过的话」可对照)。
    //   ②"每条最多 1 个"/"名单外不要写" 代码已硬性执行 (translate_with 只翻第一个、表外剥除), 不占提示词。
    //   ③镜像规则"对方没带你也不要带"堵死真人行为 (客户文字道谢、咱回个表情是人之常情), 删。
    //   ④markdown 星号按 v5.9.26 三遍审查铁律清掉 (会教模型发给客户)。
    //   兜底闸不变: 会话哈希 ~30% 才注入本块 + translate_with 每条只翻一个 + 表外剥除。
    format!(
        "\n\n## 可用表情\n\
         平时回纯文字就行; 只有对方明显在轻松闲聊时才偶尔用一个 [表情:名字] (会自动转成微信表情), 别连着几条都带。\n\
         名字只能从这些里选: {}。\n",
        names.join("、")
    )
}

/// v5.9.10 (老板 9/18 拍板 A): 按对话决定是否注入表情块 —— 这一段对话不开放时**一个字都不提**,
///   连"可用表情"这个标题都不出现 (老板原话: "压根不提表情这回事"),
///   避免 LLM 看到"默认不用"反而惦记着用 (指令里的否定词对模型是弱约束)。
pub fn emoji_prompt_block_for_chat(chat_title: &str) -> String {
    let wl = load_whitelist();
    emoji_prompt_block_for_chat_with(&wl, chat_title)
}

pub fn emoji_prompt_block_for_chat_with(names: &[String], chat_title: &str) -> String {
    if names.is_empty() || !emoji_allowed_for_chat(chat_title) {
        return String::new();
    }
    emoji_prompt_block_with(names)
}

/// 标记翻译 (纯函数, 白名单作参数以便单测): [表情:名字] → /名字
///   - 只翻译**第一个**白名单内标记 (每条回复最多 1 个), 其余标记一律剥除 (留原文会穿帮)
///   - 表外/空名字 → 剥除
///   - 无闭合 ] → 视作普通文本原样保留 (防吞正文)
///   返回 (翻译后文本, 翻译数, 剥除数)
pub fn translate_with(text: &str, whitelist: &[&str]) -> (String, usize, usize) {
    const HEAD: &str = "[表情:";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut translated = 0usize;
    let mut dropped = 0usize;
    while let Some(i) = rest.find(HEAD) {
        out.push_str(&rest[..i]);
        let after = &rest[i + HEAD.len()..];
        match after.find(']') {
            Some(j) => {
                let name = after[..j].trim();
                rest = &after[j + 1..];
                let allowed = !name.is_empty()
                    && translated == 0
                    && whitelist.iter().any(|w| *w == name);
                if allowed {
                    out.push('/');
                    out.push_str(name);
                    translated += 1;
                } else {
                    dropped += 1;
                }
            }
            None => {
                // 没有闭合括号: 不是完整标记, 原样保留剩余文本并结束
                out.push_str(HEAD);
                out.push_str(after);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    // 剥除/翻译后的行内空白收敛 (与 strip_sticker_marker 同款约定): 剥掉标记会留下
    // " 好的"/"a  b" 这类残渣 — 按行收敛空白、丢空行, 客户可见文本不留双空格
    let cleaned = out
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    (cleaned.trim().to_string(), translated, dropped)
}

/// 回复链入口: 用落盘白名单翻译
pub fn translate_emoji_markers(text: &str) -> (String, usize, usize) {
    let wl = load_whitelist();
    // Vec<String> → Vec<&str> 借用即可, 不额外分配
    let refs: Vec<&str> = wl.iter().map(|s| s.as_str()).collect();
    translate_with(text, &refs)
}

// ══════════════════════════════════════════════════════════════════════════
// 真机探测 (WEIKEAI_EMOJI_PROBE=1): 只向「文件传输助手」逐个发 /候选名,
//   OCR 读回判转换 (读回含原样文字 = 未转换), 结果写 data/emoji_whitelist.json 后退出。
// 红线前置 (不满足即中止, 绝不乱发): 微信在前台 + 当前会话是「文件传输助手」(OCR 标题复核)。
// 注意: 需先退出常驻的微客AI 再跑探测 (避免单实例互斥/双进程抢微信窗口)。
// ══════════════════════════════════════════════════════════════════════════
pub fn run_probe_and_exit() -> ! {
    let say = |m: &str| {
        crate::runtime_log::err(&format!("[emoji-probe] {}", m));
        println!("[emoji-probe] {}", m);
    };
    say("=== 官方表情指令真机探测开始 (只发「文件传输助手」) ===");

    let hwnd = match crate::watcher::find_wechat_main_window() {
        Some(h) => h,
        None => {
            say("找不到微信主窗口 → 中止 (请先打开微信并登录)");
            std::process::exit(2);
        }
    };
    // 前置 1: 微信必须前台 (发送链路自身的前台闸也会拒, 这里先给出可读提示)
    let fg = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    if fg.is_invalid() || fg.0 != hwnd.0 {
        say("微信不在前台 → 中止 (请点开微信 → 切到「文件传输助手」会话 → 保持微信在前台, 再重跑)");
        std::process::exit(3);
    }
    // 前置 2: 会话复核 (OCR 标题带) — 红线: 测试消息只准进文件传输助手
    let cap_w = match crate::capture::capture_window(hwnd) {
        Ok(c) => c.width as i32,
        Err(e) => {
            say(&format!("截微信窗口失败 → 中止: {}", e));
            std::process::exit(4);
        }
    };
    let title = crate::watcher::reidentify_chat_title_band(hwnd, 0, cap_w);
    if !title.contains("文件传输助手") {
        say(&format!(
            "当前会话 OCR 标题='{}' 不是「文件传输助手」→ 中止 (防测试消息灌进真实会话)",
            title
        ));
        std::process::exit(5);
    }
    say(&format!("会话复核 OK: '{}' — 开始逐个探测 {} 个候选", title, CANDIDATES.len()));

    let mut converted: Vec<String> = Vec::new();
    for name in CANDIDATES.iter() {
        let literal = format!("/{}", name);
        if let Err(e) = crate::watcher::send_reply_to_wechat(hwnd, &literal) {
            say(&format!("{} → 发送失败 ({}), 不入白名单", literal, e));
            continue;
        }
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let ocr = ocr_window_text(hwnd);
        let hit = ocr.contains(&literal);
        if hit {
            say(&format!("{} → 未转换 (读回原样文字), 不入白名单", literal));
        } else {
            say(&format!("{} → 已转换 ✓", literal));
            converted.push((*name).to_string());
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }

    match save_whitelist(&converted) {
        Ok(_) => say(&format!(
            "=== 探测完成: {} 个可用 {:?} → 已写 {} (功能即刻生效; 重启后恢复常驻服务) ===",
            converted.len(),
            converted,
            whitelist_path().display()
        )),
        Err(e) => say(&format!("白名单写入失败: {} (本次探测结果未落盘)", e)),
    }
    std::process::exit(0);
}

/// 截微信窗口全文 OCR (探测读回用; 失败返回空串 → 候选按"未转换含 literal=否"处理,
///   配合 send Ok 判定, 宁可误入白名单一次、真机手测兜底, 也不空转)
fn ocr_window_text(hwnd: windows::Win32::Foundation::HWND) -> String {
    let cap = match crate::capture::capture_window(hwnd) {
        Ok(c) => c,
        Err(_) => return String::new(),
    };
    match crate::ocr::ocr_run(&cap.bgr, cap.width as i32, cap.height as i32) {
        Ok(lines) => lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>().join("\n"),
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translate_whitelisted_inline() {
        // 行内标记 (9/10 表情包事故同款位置) → 翻译成 /名字
        let (out, t, d) = translate_with("好的 [表情:微笑] 已收到", &["微笑"]);
        assert_eq!(out, "好的 /微笑 已收到");
        assert_eq!((t, d), (1, 0));
        assert!(!out.contains("[表情"), "标记不得残留: {:?}", out);
    }

    #[test]
    fn translate_unknown_name_stripped() {
        // 表外名字 (捂脸实测不转) → 剥除, 绝不原样漏出
        let (out, t, d) = translate_with("[表情:捂脸] 好的", &["微笑"]);
        assert_eq!(out, "好的");
        assert_eq!((t, d), (0, 1));
        assert!(!out.contains("捂脸"), "表外名字不得残留: {:?}", out);
    }

    #[test]
    fn translate_only_first_is_translated_rest_dropped() {
        // 每条最多 1 个: 第一个白名单内翻译, 后续全部剥除 (剥除优先于翻译, 不留原文)
        let (out, t, d) = translate_with("[表情:微笑][表情:呲牙]", &["微笑", "呲牙"]);
        assert_eq!(out, "/微笑");
        assert_eq!((t, d), (1, 1));
    }

    #[test]
    fn translate_second_whitelisted_after_first_also_dropped() {
        let (out, t, d) = translate_with("a [表情:呲牙] b [表情:微笑] c", &["微笑", "呲牙"]);
        assert_eq!(out, "a /呲牙 b c");
        assert_eq!((t, d), (1, 1));
        assert!(!out.contains("[表情"));
    }

    #[test]
    fn translate_unclosed_bracket_untouched() {
        // 无闭合 ] → 普通文本, 原样保留 (防吞正文)
        let (out, t, d) = translate_with("看看 [表情:微笑 这个写法", &["微笑"]);
        assert_eq!(out, "看看 [表情:微笑 这个写法");
        assert_eq!((t, d), (0, 0));
    }

    #[test]
    fn translate_empty_name_dropped() {
        let (out, t, d) = translate_with("x [表情:] y", &["微笑"]);
        assert_eq!(out, "x y");
        assert_eq!((t, d), (0, 1));
    }

    #[test]
    fn translate_empty_whitelist_strips_all() {
        // 白名单空 (未探测/功能关闭) → 所有标记剥除, 零翻译
        let (out, t, d) = translate_with("a [表情:微笑] b", &[]);
        assert_eq!(out, "a b");
        assert_eq!((t, d), (0, 1));
    }

    #[test]
    fn prompt_block_empty_whitelist_is_empty() {
        assert_eq!(emoji_prompt_block_with(&[]), "");
    }

    #[test]
    fn prompt_block_lists_names_and_caps_rule() {
        let wl = vec!["微笑".to_string(), "呲牙".to_string()];
        let b = emoji_prompt_block_with(&wl);
        assert!(b.contains("[表情:名字]"));
        assert!(b.contains("微笑、呲牙"));
        assert!(b.contains("别连着几条都带"), "防连发必须留 (模型可对照「最近回过的话」自查)");
    }

    #[test]
    fn prompt_block_default_off_tone() {
        // v5.9.27 第二性审查 (老板 9/23 "不要过分限制模型的发挥"):
        //   默认不用语气保留; 但不可跟踪的频率配额 (5~10 条 1 个) 和镜像规则 (对方没带也不带)
        //   已删 — 前者模型跨不了回复计数, 后者堵死"客户文字道谢咱回表情"的真人行为。
        //   代码侧硬闸仍在: translate_with 每条只翻第一个 + 表外剥除 + 会话哈希 ~30% 才注入本块。
        let wl = vec!["微笑".to_string()];
        let b = emoji_prompt_block_with(&wl);
        assert!(b.contains("平时回纯文字"), "必须先声明平时纯文字: {}", b);
        assert!(!b.contains("**"), "markdown 星号必须清 (v5.9.26 铁律)");
        assert!(!b.contains("3~5"), "旧鼓励频率措辞必须移除");
        assert!(!b.contains("5~10"), "不可跟踪的跨回复配额已删");
        assert!(!b.contains("连续两条"), "配额式禁连发已删 (换可自查的'别连着几条都带')");
    }

    #[test]
    fn chat_gate_is_deterministic_and_bounded() {
        // v5.9.10 (老板 9/18 拍板 A "用提示词管控概率"): 按对话决定是否注入表情块。
        //   ① 确定性: 同一个 chat 反复问结果必须一致 (重启/重跑可复现, 否则"为什么这条带表情"说不清);
        //   ② 比例有界: 开放比例应落在 ~30% 附近, 不能全开也不能全关。
        let wl = vec!["微笑".to_string(), "咖啡".to_string()];
        // 确定性
        for c in ["李攀", "李女士", "张三", "客户A"] {
            let a = emoji_allowed_for_chat(c);
            for _ in 0..5 {
                assert_eq!(a, emoji_allowed_for_chat(c), "同一 chat 判定必须稳定: {}", c);
            }
        }
        // 比例 (1000 个采样, 期望 ~30%, 给宽松容差防哈希偏斜误伤)
        let names: Vec<String> = (0..1000).map(|i| format!("客户{}", i)).collect();
        let open = names.iter().filter(|n| emoji_allowed_for_chat(n)).count();
        assert!(
            (150..=450).contains(&open),
            "开放比例应在 15%~45% 之间 (期望 ~30%), 实测 {}%",
            open / 10
        );
        // 关闭组一个字都不注入 (老板原话: 压根不提表情这回事)
        let closed: Vec<&String> = names
            .iter()
            .filter(|n| !emoji_allowed_for_chat(n))
            .take(1)
            .collect();
        assert_eq!(
            emoji_prompt_block_for_chat_with(&wl, closed[0]),
            "",
            "关闭组必须完全空串 (连标题都不能出现)"
        );
        // 开放组正常给出教学块
        let opened = names.iter().find(|n| emoji_allowed_for_chat(n)).unwrap();
        assert!(
            emoji_prompt_block_for_chat_with(&wl, opened).contains("[表情:名字]"),
            "开放组必须给出表情教学块"
        );
    }

    #[test]
    fn chat_gate_whitelist_empty_still_off() {
        // 白名单为空 = 功能整体关闭, 与概率闸无关 (仍不得注入)
        assert_eq!(emoji_prompt_block_for_chat_with(&[], "李攀"), "");
    }
}
