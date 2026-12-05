// reply_pipeline.rs - Phase 3-4 (老板 8/25 09:13+ 拍"Phase 3-4 一气呵成")
// 对标旧版 alpha9 WechatAIBot.Core/Pipeline/ReplyPipeline.cs (L1-295)
// 老板 8/25 08:54+ 调整: 删除 intent.rs (转人工/敏感词/价格意图) + safety.rs
//   微信不是电商平台, 本来就是模仿人, 不需要这些硬规则
// 保留链路 (9 步, 对标 alpha9):
//   0. 名单检查 (LookupAutoReply → 不在名单 skip)
//   0.5 dedup (md5 整段去重 60s + 买家冷却 30s + 短确认<8字放行)
//   1. KB 两档 (A10 老板 9/2 拍板废除 Direct: score>=0.35 InPrompt 拼 prompt 喂 LLM 总结 / None)
//   2. RAG 历史相似 (SearchSimilar topK=5)
//   3. build prompt (persona + KB context + RAG)
//   4. LLM 调用 (maxTokens 256)
//   5. 300 字符截断
//   6. dead-loop 检测 (10 条相同回复暂停)
//   7. 存 history + dedup mark
// Fallback: AI 401/network → mock reply, don't throw (对标 alpha9 L214-217)

use crate::ai::{self, AiReply};
use crate::dedup::{DedupFilter, DedupResult};
use crate::history_store::{HistoryItem, HistoryStore};
use crate::kb_context_builder::{KbContext, KbContextBuilder, KbMode};
use crate::kb_matcher::{KbEntry, KbMatcher};
use crate::status::{BotStage, STATUS};

// A30-D16(老板 9/3 拍板): 旧死常量 MAX_TOKENS: usize = 256 已删 —
//   实际生效值在 ai.rs ai_call_media 的 inner JSON (256→128), 此处只留注释防漂移
/// 回复最大字符数 (对标 alpha9 L229-232)
/// 2026-12-04: 300→500 与 max_tokens 512 对齐 (512 token ≈ 350~400 字,
///   300 会把没截断的模型输出在客户端再切半截 — 老板令"给客户发半截话"第二刀)
const MAX_REPLY_CHARS: usize = 500;
/// dead-loop 窗口 (对标 alpha9 L33)
const DEAD_LOOP_WINDOW: usize = 10;

// 表情包功能已于 9/10 老板拍板删除 (1x1 占位图 + 学习库禁发 → 功能本身站不住);
//   原预算制常量 (STICKER_INTERVAL/STICKER_BUDGET) 随功能一起去掉。

// ============================================================================
// A45 (老板 9/5 反馈"卡在AI正在思考回复"): 卡死诊断 + 看门狗
//   现场实锤 2026-09-05 07:34:23: [pipeline] 步骤1 KB 命中 WARN 之后零日志,
//   状态永久停在 AiThinking, 主循环线程卡死 → 后续消息全部排队不再处理。
//   release 下 INFO/DEBUG 是 no-op, LLM 成功/发送链无 WARN → 卡点不可见。
//   方案: process() 各阶段写 STAGE/TICK 原子戳, main_loop 看门狗线程每 30s
//   巡检, 超 120s 未推进 → ERROR 日志 (带阶段名, release 可见) + 前端提示。
//   阶段码: 0=空闲 1=开始 2=KB完成 3=prompt完成 4=LLM中 5=发送中 6=收尾
// ============================================================================
pub static STAGE_CODE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static STAGE_TICK_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

pub fn stage_mark(code: u64) {
    use std::sync::atomic::Ordering;
    STAGE_CODE.store(code, Ordering::SeqCst);
    STAGE_TICK_MS.store(
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0),
        Ordering::SeqCst,
    );
}

pub fn stage_snapshot() -> (u64, i64) {
    use std::sync::atomic::Ordering;
    (
        STAGE_CODE.load(Ordering::SeqCst),
        STAGE_TICK_MS.load(Ordering::SeqCst),
    )
}

pub fn stage_name(code: u64) -> &'static str {
    match code {
        0 => "空闲",
        1 => "开始(名单/dedup)",
        2 => "KB/历史检索",
        3 => "prompt组装",
        4 => "AI思考中",
        41 => "额度检查后",
        42 => "LLM调用中",
        43 => "LLM返回后",
        5 => "回复发送",
        6 => "收尾(落盘)",
        _ => "未知",
    }
}

// ============================================================================
// A42 (老板 9/5 拍板 "自己就是老板"): 真人老板介入通道
//   人设已授权 AI 以老板身份报价/抹零; 但投诉/退款/差评/大额砍价/连答不上时
//   AI 在回复末尾加 [NEED_BOSS] 标记 → 发送前剥掉(客户看不到) → Toast 弹窗 +
//   "boss-needed" 事件(前端红标) 真人老板掏手机(消息本来就多端同步)直接接手。
//   老板话术不再出现"我问老板/转老板"(空头支票), 改老板式拖延"晚点给你准信"。
// ============================================================================

/// 剥离回复文本中的 [NEED_BOSS] 标记; 返回 (干净文本, 是否有标记)
fn strip_need_boss(text: &str) -> (String, bool) {
    let had = text.contains("[NEED_BOSS]");
    if !had {
        return (text.to_string(), false);
    }
    let clean = text.replace("[NEED_BOSS]", "").trim_end().to_string();
    (clean, true)
}

/// [表情]文件名 标记剥离 (老板 9/8 拍板; 9/10 真机事故加固)。
///   目标只有一个: **内部标记绝不穿帮到客户窗口**。名字要不要用是次要的, 剥干净是硬要求。
///   ⚠ 9/10 真机事故: 旧实现只认"整行以 [表情] 开头", 而 LLM 这次写的是**行内**形态
///     "哈哈 过奖了 有啥想了解的随时说 [表情]微笑招手猫.png" (history.db 铁证)
///     → 没剥掉 → 客户收到文字气泡 "[表情]微笑招手猫.png"。
///   这和 9/9 修过的 extract_media_refs (内联标记) 是同一个 bug 类: 那处修了, 这处漏了。
///   现在: 标记出现在任何位置都剥; 取第一个非空文件名; 剥完归一行内空格。
fn strip_sticker_marker(text: &str) -> (String, Option<String>) {
    const MARK: &str = "[表情]";
    let mut name: Option<String> = None;
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(MARK) {
        out.push_str(&rest[..i]);
        let after = &rest[i + MARK.len()..];
        // 标记之后的整行都是"文件名" (到行尾为止) — 一并吃掉, 不留残渣
        match after.find('\n') {
            Some(j) => {
                let n = after[..j].trim();
                if !n.is_empty() && name.is_none() {
                    name = Some(n.to_string());
                }
                out.push('\n');
                rest = &after[j + 1..];
            }
            None => {
                let n = after.trim();
                if !n.is_empty() && name.is_none() {
                    name = Some(n.to_string());
                }
                rest = "";
            }
        }
    }
    out.push_str(rest);
    let cleaned = out
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    (cleaned.trim().to_string(), name)
}

/// 通知真人老板需要介入: 系统 Toast + 前端事件 (多端同步, 老板手机上直接回复)
pub(crate) fn notify_boss_needed(chat_title: &str, preview: &str, source: &str) {
    // 无线归属的告警 (license/dead_loop/输入框待发) 用空 line, 文案不带线名
    notify_boss_needed_line("", chat_title, preview, source)
}

/// 2026-12-04 老板令: 带 line 版 — 弹窗/事件文案「个微·张三 需要人工接待」/「企微·李四 需要人工接待」
pub(crate) fn notify_boss_needed_line(line: &str, chat_title: &str, preview: &str, source: &str) {
    let line_label = match line {
        "weixin" => "个微",
        "wecom" => "企微",
        _ => "",
    };
    let body = if line_label.is_empty() {
        format!("【{}】{}", chat_title, preview)
    } else {
        format!("{}·{} 需要人工接待\n{}", line_label, chat_title, preview)
    };
    crate::runtime_log::warn(&format!("[boss] 需人工介入 source={} line={} chat='{}' preview='{}'", source, line, chat_title, preview));
    use tauri_plugin_notification::NotificationExt;
    // 9/9 审计: lock 中毒会让通知路径永久 panic, 沿用 write_window_geom 的 into_inner 惯例降级
    if let Some(app) = crate::APP_HANDLE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = app.notification().builder()
            .title("微客AI · 需要你出场")
            .body(&body)
            .show();
        use tauri::Emitter;
        let _ = app.emit("boss-needed", serde_json::json!({
            "line": line,
            "chat": chat_title,
            "preview": preview,
            "source": source,
            "ts": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        }));
    }
}

/// 回复结果 (对标 alpha9 ReplyResult)
#[derive(Clone, Debug)]
pub struct ReplyResult {    /// "reply" | "kb_direct" | "skip" | "block" | "dead_loop"
    /// 注: A10 后 kb_direct 实际只有 keywords 关键词 fixed_reply 命中会用 (复用 watcher 发送路径);
    ///   KB 命中本身已不再直出, 全部走 reply (LLM 总结)
    pub action: String,
    pub reply: Option<String>,
    pub reason: String,
    pub confidence: f64,
    pub latency_ms: u64,
}

impl ReplyResult {
    fn new() -> Self {
        Self {
            action: "reply".to_string(),
            reply: None,
            reason: String::new(),
            confidence: 0.0,
            latency_ms: 0,
        }
    }
}

/// 自动回复名单条目 (对标 alpha9 AutoReplyEntry: name + persona)
#[derive(Clone, Debug)]
pub struct AutoReplyEntry {
    pub name: String,
    pub persona: String,
}

/// 回复流水线 (对标 alpha9 ReplyPipeline)
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
pub struct ReplyPipeline {
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    kb_matcher: KbMatcher,
    kb_ctx_builder: KbContextBuilder,
    dedup: DedupFilter,
    history: HistoryStore,
    /// 自动回复名单 (name + persona) — P1-7 (12-04 双线隔离): 按线各存一份
    ///   [0]=个微 [1]=企微。旧版单份全局名单: 企微轮 sync 会把个微名单整包换掉,
    ///   两线名单在内存里互相覆盖 (落盘文件虽分, 读闸用的是被串的那份)。
    auto_reply_lists: [Vec<AutoReplyEntry>; 2],
    /// v5.8.4 (老板 9/12 "锁的问题一并解决"): 这份名单副本对应的模块代际号 (按线)。
    ///   只有代际号变了才重读 (见 sync_whitelist_if_stale), 保存方因此不必抢 PIPELINE 锁。
    auto_reply_gens: [u64; 2],
    /// dead-loop 检测: 最近 N 条回复
    recent_replies: Vec<String>,
}

/// v5.7.5 白名单闸决策 (纯函数, 可单测): 该消息是否因白名单被拦下 (skip)。
///   strict=true  且 不在名单 → 拦 (防乱回复, 默认态)
///   strict=false             → 不拦 (全部回复模式, 用户明确要求)
///   在名单 (无论 strict)       → 不拦
pub(crate) fn whitelist_blocks(strict: bool, in_list: bool) -> bool {
    strict && !in_list
}

/// v5.9.28 (老板 9/24 P0): 这条"消息"是不是微信**系统提示**(不是人打的字)。
///   命中 → 回复主链直接 skip, 不生成也不发送。
///
/// 为什么单独写一个函数、而不复用 `ai::textbook_junk_hit`:
///   那支的判据里有 `[配图]` `[图片]` `[文件]` 这类**图片占位符** —— 它们在教材链里
///   确实该洗掉(学"对着看不见的图说话"会产出幻觉), 但**回复主链绝不能拦**:
///   真机 57 条 `"...\n[配图]"` 全是真实客户消息("下来接我\n[配图]"), 拦了就违反
///   "100% 必回"。两处目的不同 ⇒ 判据必须分开, 不能图省事共用。
///
/// 判据(纯字面, 零 LLM, 零正则):
///   ① 通话状态类: "对方已取消" / "已取消" / "通话时长" / "拒接" / "对方忙"
///   ② 撤回类:     "撤回了一条消息" / "撤回了"
///   ③ 互动类:     "拍了拍" / "邀请你加入了群聊" / "开启了朋友验证"
///   ④ 转账红包类: "请收款" / "已被退还" / "已存入零钱"
///   ⑤ 语音转文字的原始标记 "转文字” 形态 (OCR 读到的按钮文字)
///
/// 误伤防线: 判据要求**整条消息基本就是这个提示**(≤24 字), 不做裸包含 ——
///   否则客户真说的话里带"撤回了"("你刚撤回了啥")也会被拦。
pub(crate) fn is_wechat_system_notice(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > 24 {
        return false;
    }
    // "撤回了" 必须带"一条消息"才算系统条, 否则"你撤回了啥"会被误伤
    if t.contains("撤回了一条消息") {
        return true;
    }
    const EXACT_HITS: [&str; 14] = [
        "对方已取消",
        "已取消",
        "通话时长",
        "拒接",
        "对方忙",
        "拍了拍",
        "开启了朋友验证",
        "邀请你加入了群聊",
        "请收款",
        "已被退还",
        "已存入零钱",
        "转文字\"",
        "转文字”",
        "对方已挂断",
    ];
    // 通话时长形态: "通话时长10:48" / "通话时长 1:23" —— 只有提示条才这么写
    if t.starts_with("通话时长") {
        return true;
    }
    EXACT_HITS.iter().any(|k| t.contains(k))
}

impl ReplyPipeline {
    pub fn new(history: HistoryStore, auto_reply_list: Vec<AutoReplyEntry>) -> Self {
        // P1-7: 入参 = 个微名单 (存量调用点语义不变); 企微档由 sync 按线惰性拉取,
        //   初值直接读模块级 (启动 setup 已 wl_load_for 过), 代际号对齐避免首轮误报"已更新"。
        let wc: Vec<AutoReplyEntry> = crate::whitelist::get_auto_reply_list_for(crate::target::Target::WeCom)
            .into_iter()
            .map(|e| AutoReplyEntry { name: e.name, persona: e.persona })
            .collect();
        Self {
            kb_matcher: KbMatcher::new(),
            kb_ctx_builder: KbContextBuilder::new(),
            dedup: DedupFilter::new(),
            history,
            auto_reply_lists: [auto_reply_list, wc],
            auto_reply_gens: [
                crate::whitelist::generation_for(crate::target::Target::Weixin),
                crate::whitelist::generation_for(crate::target::Target::WeCom),
            ],
            recent_replies: Vec::new(),
        }
    }

    /// P10 (老板 8/30 15:56 拍板 B): 热重载白名单
    /// PIPELINE 启动时把白名单拷了一份在自己字段里, 文件改了它不知道 — 这个方法补救
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    pub fn set_whitelist(&mut self, list: Vec<AutoReplyEntry>) {
        crate::runtime_log::info(&format!("[reply_pipeline] 热重载白名单: {} 条", list.len()));
        self.auto_reply_lists[crate::target::Target::Weixin.idx()] = list;
        self.auto_reply_gens[crate::target::Target::Weixin.idx()] = crate::whitelist::generation_for(crate::target::Target::Weixin);
    }

    /// v5.8.4 (老板 9/12 "锁的问题一并解决"): 惰性同步白名单。
    ///   旧版是"保存方 (wl_save) 去抢 PIPELINE 锁, 把新名单推进来" —— 于是保存动作
    ///   必须等回复轮次放锁 (整轮最长 3 分钟), 界面因此卡死。
    ///   现在反过来: 保存方只写文件 + 刷新模块级 WHITELIST (代际号 +1),
    ///   回复轮在自己持锁的那一瞬间 (步骤7) 检查代际号, 变了才重读一次。
    ///   结果是: 名单改动下一轮生效 (不再需要重启), 而保存方完全不碰这把锁。
    ///   代际号相等时不做事 → 单测里手工注入的名单不会被全局状态覆盖。
    ///   P1-7 (12-04): 按线同步 —— 只刷本轮归属线那格, 另一线的缓存副本不再被覆盖。
    pub fn sync_whitelist_if_stale(&mut self) {
        let t = crate::target::round_target();
        let i = t.idx();
        let gen = crate::whitelist::generation_for(t);
        if gen == self.auto_reply_gens[i] {
            return;
        }
        let list: Vec<AutoReplyEntry> = crate::whitelist::get_auto_reply_list_for(t)
            .into_iter()
            .map(|e| AutoReplyEntry { name: e.name, persona: e.persona })
            .collect();
        crate::runtime_log::warn(&format!(
            "[reply_pipeline] 白名单已更新 ({}线 代际 {} → {}), 本轮读到 {} 条",
            t.key(),
            self.auto_reply_gens[i],
            gen,
            list.len()
        ));
        self.auto_reply_lists[i] = list;
        self.auto_reply_gens[i] = gen;
    }

    /// 兼容旧 List<String> 白名单 → AutoReplyList (Persona 空)
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
    /// 对标 alpha9 ConvertWhitelistToList (L64-67)
    pub fn from_whitelist(history: HistoryStore, whitelist: Vec<String>) -> Self {
        let entries = whitelist
            .into_iter()
            .map(|w| AutoReplyEntry { name: w, persona: String::new() })
            .collect();
        Self::new(history, entries)
    }

    /// 主处理: 对标 alpha9 ProcessAsync (L69-264)
    /// 输入: chat_title (OCR 顶部) + user_text (对方最新一条) + 可选图片路径
    /// 输出: ReplyResult
    pub fn process(
        &mut self,
        chat_title: &str,
        user_text: &str,
        bubble_png: Option<&[u8]>,
    ) -> ReplyResult {
        self.process_inner(chat_title, user_text, bubble_png, false)
    }

    /// v5.9.8 (老板 9/18 "语音要 100% 拟人, 适当加语气助词和停顿"):
    ///   voice_hint=true = 本轮回复将被转成语音读给对方听 (对方发语音 / 全语音模式)
    ///   → 给 LLM 注入「口语稿」写作指令。文本写得像说话, 合成出来才有人味;
    ///   写成书面语, 什么音色读出来都是播报腔。
    pub fn process_with_voice(
        &mut self,
        chat_title: &str,
        user_text: &str,
        bubble_png: Option<&[u8]>,
        voice_hint: bool,
    ) -> ReplyResult {
        self.process_inner(chat_title, user_text, bubble_png, voice_hint)
    }

    fn process_inner(
        &mut self,
        chat_title: &str,
        user_text: &str,
        bubble_png: Option<&[u8]>,
        voice_hint: bool,
    ) -> ReplyResult {
        let sw = std::time::Instant::now();
        let mut result = ReplyResult::new();
        // MERGE-20261130 阶段4 (老板 11-30 裁决①): 本轮归属线 (process_once_for 已在
        //   PROCESS_LOCK 内钉, 轮内不变)。名单/关键词/时段三闸全按线取各自档案 ——
        //   旧代码读全局 is_strict_whitelist_mode() 恒为个微 true, 企微轮会被个微严格白名单
        //   误拦成"几乎不回" (企微默认全回)。
        let round_t = crate::target::round_target();
        crate::runtime_log::info(&format!(
            "[pipeline] process START chat='{}' user='{}'",
            chat_title, user_text
        ));

        // A4(老板 9/2): 空文本守卫 — 修每条消息双发/连发
        //   runtime.log 00:31:28/41/46 实测: OCR 只剩时间戳 → has_text=true 不走 vision
        //   → extract_peer_latest_line 排除时间戳后 peer_latest="" → 本函数照跑
        //   → LLM 对空消息生成回复 → 发出后聊天区又剩时间戳 → 下一轮再空 → 循环连发
        //   (短文本 "<8 字放行" 的 dedup 豁免救不了空串; 宁可不回不乱回)
        if user_text.trim().is_empty() {
            result.action = "skip".to_string();
            result.reason = "empty_user_text (OCR 无对方有效文本, 不回复防连发)".to_string();
            result.latency_ms = sw.elapsed().as_millis() as u64;
            crate::runtime_log::warn(&format!("[pipeline] 步骤0.1 SKIP: {}", result.reason));
            return result;
        }

        // 0.15 (老板 9/24 P0): 微信系统提示不是人话 — 不许当客户消息回复。
        //   真机实锤 (data/history.db):
        //     ① #1807 [老婆] 买家="对方已取消" → AI 回"咋取消了？ 挺好的事咋说取消就取消…"
        //        ⇒ 对方收到的是"老公在追问一件从没发生过的事", 下一句直接回"你傻吧"。
        //     ② #676 [王某] 买家="通话时长10:48" → AI 回"收到 这绿色V图标就是微客AI助手"
        //        (把通话时长条读成对方发的消息)。
        //   为什么以前没拦住: textbook_junk_hit 里**已经有**"对方已取消"/"撤回了"这些字面,
        //   但那道闸只用在 ①喂 LLM 的 RAG 教材 ②学习库准入 —— **回复主链从来没查过它**。
        //   所以同一份判据在"不学坏"上生效, 在"不回错"上完全空转。
        if is_wechat_system_notice(&user_text) {
            result.action = "skip".to_string();
            result.reason = format!(
                "system_notice (微信系统提示不是客户消息, 不回复): {}",
                user_text.chars().take(24).collect::<String>()
            );
            result.latency_ms = sw.elapsed().as_millis() as u64;
            crate::runtime_log::warn(&format!("[pipeline] 步骤0.15 SKIP: {}", result.reason));
            return result;
        }

        // 0. 名单检查 + 严格白名单开关 (v5.7.5 老板 9/11 拍板 2-B: 开关真正交闸)
        //   strict_whitelist = true  (默认开): 非白名单联系人一律 skip → 防"乱回复"
        //   strict_whitelist = false (全部回复): 不套白名单闸, 名单外也回 (用户明确要求全部回复)
        //   旧版此开关只在 0.3 打日志、步骤 0 无条件 skip, 名不副实; 现按开关分支, 行为与文案对齐。
        let (in_list, persona) = self.lookup_auto_reply(chat_title);
        let strict = crate::rules::is_strict_whitelist_mode_for(round_t);
        if whitelist_blocks(strict, in_list) {
            let mode = if self.auto_reply_lists[round_t.idx()].is_empty() {
                "empty (most strict, v2.2.2 boss)"
            } else {
                &format!("in {} chats", self.auto_reply_lists[round_t.idx()].len())
            };
            result.action = "skip".to_string();
            result.reason = format!(
                "whitelist: chat='{}' not in auto-reply list ({})",
                if chat_title.is_empty() { "?" } else { chat_title },
                mode
            );
            result.latency_ms = sw.elapsed().as_millis() as u64;
            crate::runtime_log::info(&format!("[pipeline] 步骤0 SKIP: {}", result.reason));
            // v5.8.8 (9/13 审计): 让"一条都不回"在运维侧可见。
            //   严格白名单默认开 (`rules.rs` default_true) 且名单为空时, **每一条客户消息**
            //   都走这条 skip 路径, 而这里原本只有 info 级日志 (release 下 info 是空操作)
            //   + 一条瞬时状态 —— 老板的铁律恰恰是"100% 每条必回", 这条静默丢弃必须有人知道。
            //   每个会话只报一次, 防刷屏。
            {
                use std::collections::HashSet;
                static WARNED_SKIP: once_cell::sync::Lazy<std::sync::Mutex<HashSet<String>>> =
                    once_cell::sync::Lazy::new(|| std::sync::Mutex::new(HashSet::new()));
                let first = WARNED_SKIP
                    .lock()
                    .map(|mut s| s.insert(chat_title.to_string()))
                    .unwrap_or(true);
                if first {
                    crate::runtime_log::warn(&format!(
                        "[pipeline] 步骤0 白名单拦截 (本会话首次): chat='{}' — 严格白名单已开启且该会话不在名单内, 消息不会得到回复; 若期望回复请到「白名单」加入该联系人, 或关闭严格白名单",
                        if chat_title.is_empty() { "(空)" } else { chat_title }
                    ));
                }
            }
            return result;
        }
        if strict {
            crate::runtime_log::info(&format!("[pipeline] 步骤0 OK: 严格白名单模式, 名单命中 persona='{}'", persona));
        } else {
            crate::runtime_log::info(&format!(
                "[pipeline] 步骤0 OK: 全部回复模式 (严格白名单已关), chat='{}' in_list={}",
                chat_title, in_list
            ));
        }

        // 0.1 (v5.9.13 原对聊检测已整体移除, 老板 9/19 晚两次拍板: 不拦截也不弹通知 —
        //   "优先保证对面消息 100% 得到回复") 复读问题的根治在教材链: 指纹洗白 + 准入闸
        //   + 历史自愈清池, 与回复节奏无关, 这里保持零干预。

        // 0.2 v5.8.18 (老板 9/14 令 "到期需要强制停止AI回复"): 套餐到期 → 这一轮**什么都不发**。
        //   为什么必须是"什么都不发"而不是让 AI 调用失败后走兜底: 兜底会给买家发一句
        //   "行 我看到啦" 之类的模板话术 —— 对已停服的账号, 那既不是服务, 又是对买家的骚扰,
        //   还让店主误以为软件在正常工作。所以这里直接 block (action=block 在 watcher 里
        //   只提示不发送), 并让店主在软件里看到明确原因。
        //   判定源 = limits::license_blocked(): 只认云端**确定**的到期(见 limits.rs 注释),
        //   鉴权服务查不通一律放行, 绝不因为抖动停掉付费客户。
        // 2026-11-28 安全加固：双保险校验 —— 除了 limits::license_blocked()，
        // 生产构建同时检查 auth::license_active_cached()（受 24h 离线宽限期约束），
        // 未激活/超宽限期直接阻断整个 pipeline，禁止离线白嫖本地 KB 直答或自动发送。
        let auth_active = if cfg!(test) { true } else { crate::auth::license_active_cached() };
        if let Some(why) = should_block_for_license(crate::limits::license_blocked(), auth_active) {
            result.action = "block".to_string();
            result.reason = format!("license_expired: {}", why);
            result.latency_ms = sw.elapsed().as_millis() as u64;
            crate::runtime_log::warn(&format!(
                "[pipeline] 步骤0.2 BLOCK: 套餐已到期, 本轮不发送任何内容 ({})",
                why
            ));
            // 买家在等一个没人给的答复 → 真人店主必须知道 (与额度留言模式同一告警通道)
            notify_boss_needed(chat_title, &why, "license");
            return result;
        }

        // 0.5 dedup + cooldown (对标 alpha9 L118-126)
        // A11-A(老板 9/2 17:15 拍板): 图片直答后 user_text 固定 "[图片消息]" 占位,
        //   内容 dedup 会把连发的第 2 张图误杀 (A10 实战连发 5 张每条都回, 靠描述文本不同区分)
        //   → 带图消息跳过内容 dedup (气泡检测本身就是独立的新消息事件)
        let dedup_result = if bubble_png.is_some() {
            crate::runtime_log::info("[pipeline] 步骤0.5: 带图消息跳过内容 dedup (A11-A 看图直答)");
            crate::dedup::DedupResult::Allow
        } else {
            self.dedup.check("wechat_user", user_text)
        };
        if dedup_result == DedupResult::SkipDuplicate || dedup_result == DedupResult::SkipCooldown {
            result.action = "block".to_string();
            result.reason = format!("dedup_{:?}", dedup_result);
            result.latency_ms = sw.elapsed().as_millis() as u64;
            crate::runtime_log::info(&format!("[pipeline] 步骤0.5 BLOCK: {}", result.reason));
            return result;
        }
        crate::runtime_log::info("[pipeline] 步骤0.5 OK: 通过 dedup");

        // A9(老板 9/2 13:06 铁令): 删除 pair_dedup_30s — "每条信息都必须回复, 不要乱设置去重和冷却"
        //   实测误伤: 连发不同图片, vision 占位文本相同 → hash 相同 → 第 2/3 张被 block。
        //   真连发问题已由 A4 空文本守卫 + v5.17 死循环剔除兜住, 不需要内容级冷却。

        // 0.6 关键词规则 (P12-B 老板 8/30 18:59 拍板 A+B+C)
        //   借鉴 WePulse "single_host_fixed_reply": 某些触发条件用固定回复, 不调 LLM
        //   命中即返回 fixed_reply, 跳过后续 KB/RAG/LLM 全链路, 节省 token
        if let Some(fixed_reply) = crate::rules::check_keyword_match_for(round_t, user_text) {
            result.action = "kb_direct".to_string();  // 复用 reply 已有的发送路径
            result.reply = Some(strip_trailing_periods(&fixed_reply));
            result.reason = format!("keyword_match: '{}' (跳过 LLM, 节省 token)", fixed_reply);
            result.confidence = 1.0;
            result.latency_ms = sw.elapsed().as_millis() as u64;
            crate::runtime_log::info(&format!(
                "[pipeline] 步骤0.6 OK: 关键词命中, 直接返回 fixed_reply='{}' (latency={}ms)",
                fixed_reply, result.latency_ms
            ));
            return result;
        }
        crate::runtime_log::info("[pipeline] 步骤0.6 OK: 无关键词命中, 走 LLM");

        // 0.7 工作时段 (P12-B 老板 8/30 18:59 拍板)
        //   借鉴 WePulse "auto_pause": 时段外静默, 不打扰
        if !crate::rules::is_in_time_window_for(round_t) {
            result.action = "block".to_string();
            result.reason = "time_window: 当前不在工作时段, 静默不回复".to_string();
            result.latency_ms = sw.elapsed().as_millis() as u64;
            crate::runtime_log::info(&format!("[pipeline] 步骤0.7 BLOCK: {}", result.reason));
            return result;
        }

        // 0.8 A30-D12 语义缓存查询 (老板 9/3 拍板): 7 天内同店问过归一化相同的问题,
        //   且当时是基于商家盖章卡生成的真实回复 (写入侧把关) → 直接复用, 零 token.
        //   命中后仍走 history/回环防线记录, 与正常回复路径同等对待
        // 快递例外 (老板 9/8): normalize_query 保留数字 → 同一单号归一化后完全稳定,
        //   缓存命中会直返 7 天前的旧轨迹 (答错比不答更糟) → 命中快递意图的轮次不读缓存
        let express_no_pre = crate::express::detect_express_intent(user_text);
        let cached_hit: Option<String> = if express_no_pre.is_some() {
            crate::runtime_log::info(
                "[pipeline] 步骤0.8 SKIP 缓存读: 命中快递单号意图, 旧轨迹不能直返",
            );
            None
        } else {
            // v5.8.8 (9/13 P1-9): 传会话身份 — 缓存不再跨联系人取答案
            crate::semantic_cache::get(&crate::target::chat_id_for_round(chat_title), user_text)
        };
        if let Some(cached) = cached_hit {
            // 2026-12-03: 老缓存里可能存着分号/客服套词, 直返前同样过一道去 AI 腔
            let cached = strip_trailing_periods(&strip_ai_flavor(&cached));
            // 出口闸同样罩住缓存路径 (9/13): 缓存的是老回复, 可能含已办结话题
            let cached_profile = crate::profile::profile_get(&crate::target::chat_id_for_round(chat_title));
            let cached_closed: Vec<String> = cached_profile
                .ledger
                .iter()
                .filter(|e| e.is_closed())
                .map(|e| e.topic.clone())
                .collect();
            let (cached, _) = gate_closed_topics_on_exit(&cached, user_text, &cached_closed);
            result.action = "reply".to_string();
            result.reply = Some(cached.clone());
            result.reason = "semantic_cache_hit: 复用 7 天内已核对答案 (0 token)".to_string();
            result.confidence = 0.9;
            result.latency_ms = sw.elapsed().as_millis() as u64;
            let _ = self.history.save(chat_title, user_text, &cached, "auto");
            let _ = self.history.save_last_reply(chat_title, &cached);
            // 同步上下文窗口 (正常路径由 ai.rs 写入, 缓存路径跳过 LLM 需手动补,
            //   否则后续轮次看不到这次问答)
            let cid = crate::target::chat_id_for_round(chat_title);
            crate::context::CONTEXT.push(&cid, crate::context::ChatMessage { role: "user".into(), content: user_text.to_string() });
            crate::context::CONTEXT.push(&cid, crate::context::ChatMessage { role: "assistant".into(), content: cached.clone() });
            self.dedup.mark_replied("wechat_user", Some(user_text));
            crate::stats::record_cache_hit();
            crate::runtime_log::warn(&format!(
                "[pipeline] 步骤0.8 CACHE HIT: reply='{}' latency={}ms",
                cached, result.latency_ms
            ));
            return result;
        }

        // 0.9 A30 分层路由 (老板 9/3 拍板): 寒暄/确认类 → 极短 prompt 不注 KB/RAG/画像,
        //   输入 token 大头 (KB 块 + 3条RAG + 画像 + 近况) 全部跳过, 省 ~60% 输入
        let smalltalk = is_smalltalk(user_text);
        if smalltalk {
            crate::stats::record_smalltalk();
            crate::runtime_log::info(&format!(
                "[pipeline] 步骤0.9 寒暄路由: user='{}' → 短 prompt (不注 KB/RAG/画像)",
                user_text
            ));
        }

        // 1. KB 两档 (A10 老板 9/2 14:42 拍板 "不直出KB": Direct 已废, 命中一律 InPrompt 喂 LLM)
        // 老板 8/15 02:56+ 拍板: 关键词命中优先; A10 推翻 8/15 03:00 的 Direct 拍板
        // 9/20 老板拍板(精简不必要开销 / 回复快更重要): **寒暄轮整体跳过 KB 检索与 RAG 查库**。
        //   旧写法无条件跑检索, 到组装 prompt 时又用 empty_ctx/empty_rag 把它整个丢掉 ——
        //   白付一次云端 embed HTTP 往返 (3s 超时, 还受全局 2s 节流约束), "在吗/收到/好的"
        //   这 28 个字每一条都要白跑。现在寒暄轮直接走空上下文。
        //   下游一致性: 空 kb_ctx 的 mode=None → (12-02 额度撞墙已改为直接 skip, 不再有
        //   "留言模式/KB直出"分支, 此段仅描述寒暄轮空上下文的候选池影响)。
        //   未命中候选池门槛从 `mode==None` 变 true —— 但 record_miss 内部本来就有
        //   短消息拒收闸 (should_capture: MSG_MIN_CHARS), 寒暄字串一律被它挡掉, 行为不变。
        stage_mark(2); // A45 看门狗埋点: KB/检索段
        let kb_entries = if smalltalk { Vec::new() } else { self.load_kb_entries() };
        let kb_matches = if smalltalk {
            Vec::new()
        } else {
            KbMatcher::search(&kb_entries, user_text, 3)
        };
        let kb_ctx = KbContextBuilder::build(kb_matches);
        if smalltalk {
            crate::runtime_log::warn("[pipeline] 步骤1: 寒暄轮 → 跳过 KB 检索与云端 embedding (省一次网络往返)");
        }
        crate::runtime_log::info(&format!(
            "[pipeline] 步骤1 KB: {} entries 总, mode={:?}, top_score={:.2}",
            kb_entries.len(),
            kb_ctx.mode,
            kb_ctx.top_match.as_ref().map(|m| m.score).unwrap_or(0.0)
        ));
        // A7-4(老板 9/2 拍板): KB 命中升级 WARN — release 只剩 WARN/ERROR,
        //   本轮"回复质量差"诊断全靠猜 INFO 缺失; 命中模式+分数+问题必须生产可见
        if kb_ctx.mode != KbMode::None {
            crate::runtime_log::warn(&format!(
                "[pipeline] 步骤1 KB 命中: mode={:?} score={:.2} Q='{}'",
                kb_ctx.mode,
                kb_ctx.top_match.as_ref().map(|m| m.score).unwrap_or(0.0),
                kb_ctx.top_match.as_ref().map(|m| m.entry.question.chars().take(30).collect::<String>()).unwrap_or_default()
            ));
            // A41 (老板 9/5 拍板): KB 命中热力图 — top1 计数 (资料页可视化 + 商家优化 KB 依据)
            if let Some(top) = &kb_ctx.top_match {
                crate::stats::record_kb_hit_detail(&top.entry.question);
            }
        }

        if kb_ctx.mode == KbMode::InPrompt {
            result.reason = format!(
                "kb_inprompt:{}({:.2})",
                kb_reason_name(&kb_ctx),
                kb_ctx.top_match.as_ref().map(|m| m.score).unwrap_or(0.0)
            );
            crate::runtime_log::info(&format!("[pipeline] 步骤1 KB InPrompt: 拼 prompt, {}", result.reason));
        }

        // 2. RAG 历史相似 (对标 alpha9 L200, topK=5)
        // 9/20: 寒暄轮跳过查库 —— 它的结果在组装 prompt 时会被 empty_rag 丢掉
        //   (寒暄不需要历史教材), 属于白查; 本段之后 filter_rag_against_ledger 对空 Vec 无副作用。
        // v5.9.28 (老板 9/24 P1): 改走**按会话隔离**的检索 —— 原 search_similar 不分会话,
        //   实测 query="报价单" 时 5/5 条全来自「李女士」而调用方是「文件传输助手」,
        //   等于把别的客户的往来当范文教给当前客户 (串味/串话题)。
        let rag_items = if smalltalk {
            Vec::new()
        } else {
            self.history
                .search_similar_in_chat(chat_title, user_text, 5)
                .unwrap_or_default()
        };
        crate::runtime_log::info(&format!("[pipeline] 步骤2 RAG: 拿到 {} 条历史相似", rag_items.len()));

        // P11-B (老板 8/30 16:43 拍板 B): TextDiffer 拼多行消息
        //   watcher::extract_peer_latest_line 拿的是"对方最新一条" (P9 老板同意每次只取 1 条)
        //   但 OCR 可能返回多行, 这次取的最新一行可能跟上次 OCR 抓到的最新一行不一样
        //   TextDiffer 用 history.db 里上次 OCR 文本对比, 找出"上次没出现的新行" → 拼成多行
        //   例: 上次 OCR="你在哪里?", 本次 OCR="你在哪里?\n我在安徽"
        //       → 新行 = "我在安徽" → user_text = "我在安徽" (但单独回答)
        //   真正要 LLM 看到 3 条, 仍要靠 RAG (5 条历史相似) + KB + persona 完整 prompt
        let last_ocr_text = self
            .history
            .load_last_ocr(chat_title)
            .unwrap_or(None)
            .unwrap_or_default();
        let differ = crate::dedup::TextDiffer::new();
        let new_lines = differ.extract_new_lines(Some(&last_ocr_text), user_text);
        let combined_user_text = if new_lines.is_empty() {
            user_text.to_string()
        } else {
            // user_text 末尾 = 最新一行; new_lines 是新增行 (保序)
            // 把"新增行 + 最新一行"拼起来给 LLM, 让它感知到"这一波发了多条"
            let _new_count = new_lines.len();
            let mut all = new_lines;
            let last_line = user_text.lines().last().unwrap_or(user_text).trim().to_string();
            if !last_line.is_empty() && !all.iter().any(|l| l == &last_line) {
                all.push(last_line);
            }
            all.join("\n")
        };
        let final_user_text = if combined_user_text != user_text {
            // 已超出 user_text 范围: 至少 1 个新行
            crate::runtime_log::info(&format!(
                "[pipeline] 步骤2.5: TextDiffer 拼出多行 → 合并 user_text (长度 {} → {})",
                user_text.chars().count(),
                combined_user_text.chars().count()
            ));
            // 把"整段 OCR 文本"存回 history, 下次 OCR 时 diff 找新增
            // (load_last_ocr / save_last_ocr 是新加的方法, 见 history_store.rs)
            let _ = self.history.save_last_ocr(chat_title, user_text);
            combined_user_text
        } else {
            user_text.to_string()
        };
        // 快递意图 (老板 9/8): 多行 OCR 场景下 final_user_text 比 user_text 覆盖更全,
        //   单号可能落在新行里 → 这里再判一次, 取两个结果的并集
        let express_no = express_no_pre
            .or_else(|| crate::express::detect_express_intent(&final_user_text));

        // 3. build prompt (persona + 客户长期画像 + KB context + RAG, 对标 alpha9 L203)
        //   v3.1 老板 8/28 拍"完整全部执行并检验": 接入联系人画像, 让 AI 越聊越懂客户
        //   P11 (老板 8/30 16:14 拍板 B): 原 fallback "你是微信 AI 助手, 模仿真人语气, 简短回复"
        //     只有 17 字符, LLM 拿不到任何指令约束 → 答非所问 (例: "你在哪里?" → "我在为您服务")
        //   修: 加载 persona.json 的 `active` 预设作 fallback, 给 LLM 完整约束
        let chat_id_key = crate::target::chat_id_for_round(chat_title);
        let mut profile = crate::profile::profile_get(&chat_id_key);
        // 3.0 客户重新接话 → 冷却立即解除 (拟人: 对方都主动提了, 没有捂着不跟的道理)。
        //   零调用: topic_matches_text 对用户文本命中冷却条目即清冷却。
        if lift_cooldown_if_customer_rementions(&chat_id_key, &final_user_text) {
            profile = crate::profile::profile_get(&chat_id_key);
        }
        // 3.1 滤旧账 (9/13 拟人记账): 台账已办结话题的历史回复不再给 LLM 当教材 —
        //   账本说这事完了, "咱打字说下装架子的地址时间型号呗"这类旧话术就不许再翻出来教它复读
        let rag_items = filter_rag_against_ledger(rag_items, &profile.ledger);
        let persona_text = if persona.is_empty() {
            // A12-1A(老板 9/2 18:13 拍板): 同一 chat 首次 WARN, 后续降 debug
            //   release 日志只剩 WARN/ERROR, 17:00~17:04 实锤 4 分钟 18 条同内容刷屏淹真信号
            use std::collections::HashSet;
            static WARNED_PERSONA_EMPTY: once_cell::sync::Lazy<std::sync::Mutex<HashSet<String>>> =
                once_cell::sync::Lazy::new(|| std::sync::Mutex::new(HashSet::new()));
            let first_time = WARNED_PERSONA_EMPTY
                .lock()
                .unwrap()
                .insert(chat_title.to_string());
            let msg = format!(
                "[pipeline] 白名单 '{}' persona 字段空, 用 persona.json 的 active 预设 (老板 8/30 16:14 拍板 B)",
                chat_title
            );
            if first_time {
                crate::runtime_log::warn(&msg);
            } else {
                crate::runtime_log::debug(&msg);
            }
            // 读 persona.json 的 active 预设 system_prompt; 文件不存在则硬编码兜底
            crate::ai::AI_CLIENT.get_active_system_prompt_or_default()
        } else {
            // v5.6.0 (9/6 老板拍板): 联系人定制的是语气/关系, "我是谁"(姓名/性别/生日/籍贯)
            //   仍按全局人设答 — 追加身份块 (人设身份全空时返回空串, 零行为变化)
            let idb = crate::ai::identity_block_of_active();
            if idb.is_empty() { persona.to_string() } else { format!("{}\n{}", persona, idb.trim_start()) }
        };
        // P13-D (老板 8/30 22:21 拍板): 注入 chat 元信息 (今日/总条数 + 上次回复时间)
        // 生命周期: metadata 必须提到 block 外, 否则 &m 借用在 build_prompt_v2 调用结束后才释放
        stage_mark(3); // A45 看门狗埋点: prompt 组装段
        let metadata = {
            let m = self.history.get_metadata(chat_title);
            if m.total_count > 0 || !m.last_reply_at.is_empty() { Some(m) } else { None }
        };
        // 12-04 老板令「跨天记忆」: 情景要点 + 重逢判词 (memory.rs 纯本地组装, 零 LLM)。
        //   寒暄轮**也注入** — 重逢协议的意义就在隔了多天的那句"在吗"上;
        //   KB/RAG/画像照旧按 smalltalk 跳过, 不受影响。
        let memory_block =
            crate::memory::memory_block_for_prompt(chat_title, crate::target::round_target());
        // A30 分层路由: 寒暄类不注 KB 块 / RAG / 画像 / 近况 (E0716 修复:
        //   空值先落局部变量, 不能在三元里造临时值再借用)
        let empty_ctx = KbContext::empty();
        let empty_rag: Vec<HistoryItem> = Vec::new();
        let empty_ledger: Vec<crate::profile::LedgerEntry> = Vec::new();
        let (system_prompt, user_prompt) = ai::build_prompt_v2(
            &persona_text,
            &final_user_text,
            if smalltalk { &empty_ctx } else { &kb_ctx },
            if smalltalk { &empty_rag } else { &rag_items },
            // 长期画像对"在吗"毫无增益 → 寒暄轮跳过
            if smalltalk || (profile.ai_profile.is_empty() && profile.user_profile.is_empty()) {
                None
            } else {
                Some((profile.ai_profile.as_str(), profile.user_profile.as_str()))
            },
            if smalltalk { None } else { metadata.as_ref() },
            // 客户事项台账 (9/13 拟人记账): 跟画像一起寒暄轮跳过 (寒暄不推销);
            //   记事规则在 build_prompt_v2 内恒进 system, 不受此分支影响
            if smalltalk { &empty_ledger } else { &profile.ledger },
            // v5.9.10 (老板 9/18 拍板 A): 表情块按对话决定是否注入 (同一对话内恒定)
            &chat_title,
            // 12-04 跨天记忆块 (寒暄轮也注入 — 重逢协议)
            memory_block.as_deref(),
        );
        // 大脑上云 (v5.9.19): core = 本地数据渲染段 (消息+KB+近况+RAG+时间+天气)。
        //   之后的 hint/快递注入全部是**尾部追加** — decide 模式把 (core, 尾巴) 分开上报,
        //   本地组装链 (降级路径) 行为不变。
        let user_prompt_core = user_prompt.clone();
        // v5.34 (老板 9/1 11:09+ 拍 C): 检测 user_text 是时间戳/数字 (OCR 误识别聊天最新行)
        //   旧版: user_text='11:03' → LLM 看不到任何上下文 → 永远套开场白 "您好, 有什么可以帮您?"
        //   修: 检测短消息 + 时间戳模式, 给 LLM 加 hint "消息不清晰, 请礼貌确认而不是套开场白"
        //   实锤: 11:02:34~11:03:48 多次 '您好, 有什么可以帮您?' (peer_latest='11:03')
        // A30(老板 9/3 拍板): hint 含当轮 OCR 文本, 属动态段 — 改拼 user 而不是 system,
        //   保住"system 会话内恒定"的前缀缓存不变量
        let (system_prompt, user_prompt) = inject_ambiguous_msg_hint(system_prompt, &final_user_text, user_prompt);
        // v5.9.8 (老板 9/18): 本轮发语音 → 让 AI 直接写「说的话」。
        //   只拼 user 段 (A30: system 会话内恒定), 由调用方按 reply_mode + 对方是否语音决定。
        let user_prompt = if voice_hint {
            inject_spoken_style_hint(&user_prompt)
        } else {
            user_prompt
        };
        // 3.5 快递轨迹注入 (老板 9/8): 实时事实 → 只准拼 user 段尾部 (system 恒定才吃前缀缓存)。
        //   在 call_llm 之前同步跑完 (自带 3s 超时), 不吃 LLM 的 45s 硬超时预算;
        //   失败/超时/云端未配置 → 静默跳过, 不注入, 继续正常回复 (A9 铁令: 每条消息都必须回复)
        // 3.5a 定「查哪个单号 + 带什么尾号」(老板 9/8 方案 B 闭环):
        //   ① 本轮消息里就有单号 → 直接用
        //   ② 本轮只有裸 4 位数字 ("8000") 且上一轮刚问过尾号 → 接回 pending 单号一起查
        //      (不这么做的话客户补的尾号永远用不上, 方案 B 是残的)
        let (query_no, query_phone) = match express_no.as_deref() {
            Some(no) => (Some(no.to_string()), crate::express::detect_phone_tail(&final_user_text)),
            None => match crate::express::extract_tail_for_pending(&final_user_text) {
                Some(tail) => match crate::express::take_pending_number(chat_title) {
                    Some(pending_no) => {
                        crate::runtime_log::warn(&format!(
                            "[pipeline] 步骤3.5a: 客户补发尾号 → 接回待补单号 {} + 尾号 {}",
                            pending_no, tail
                        ));
                        (Some(pending_no), Some(tail))
                    }
                    None => (None, None),
                },
                None => (None, None),
            },
        };
        let user_prompt = match query_no.as_deref() {
            None => user_prompt,
            Some(no) => {
                crate::runtime_log::info(&format!("[pipeline] 步骤3.5: 快递意图命中 no='{}' → 查轨迹", no));
                // 走节流入口: 30 分钟内同单号只查一次 (快递100 官方: 高频查询会锁单)
                // 注: need_phone_tail (官方 408 被拒) 不算失败, 不进节流表, 允许带尾号重试
                match crate::express::express_query_throttled(no, query_phone.as_deref()) {
                    Ok(info) => {
                        // 查到了 → 这个会话不再等尾号 (pending 已在 take 时清掉, 这里兜个底)
                        let _ = crate::express::take_pending_number(chat_title);
                        crate::runtime_log::warn(&format!(
                            "[pipeline] 步骤3.5: 轨迹注入 {} / {} / {} ({} 节点)",
                            info.number, info.company_name, info.state_text, info.traces.len()
                        ));
                        format!("{}{}", user_prompt, crate::express::format_express_block(&info))
                    }
                    Err(e) => {
                        // 缺手机尾号 (老板 9/8 方案 B): 仍然要回复, 只是内容变成"请客户补发尾号"
                        if crate::express::is_need_phone_tail_err(&e) {
                            crate::express::note_pending_number(chat_title, no);
                            crate::runtime_log::warn(&format!(
                                "[pipeline] 步骤3.5: 缺手机尾号 no='{}' → 注入补问提示块 (等客户补尾号 10 分钟): {}",
                                no, e
                            ));
                            format!("{}{}", user_prompt, crate::express::format_need_phone_block(no))
                        } else {
                            // 未配置是常态不是故障 → debug; 其它错误也不 block 回复, 只记 info
                            // (v5.9.8: express 返回的错误已改纯中文, matcher 认新中文文案)
                            if e.starts_with(crate::express::ERR_NOT_CONFIGURED_ZH) {
                                crate::runtime_log::debug(&format!("[pipeline] 步骤3.5: 跳过 (未配置): {}", e));
                            } else {
                                crate::runtime_log::info(&format!("[pipeline] 步骤3.5: 轨迹查询失败, 静默跳过: {}", e));
                            }
                            user_prompt
                        }
                    }
                }
            }
        };
        crate::runtime_log::debug(&format!("[pipeline] 步骤3: system_prompt.len={}, user_prompt.len={}", system_prompt.len(), user_prompt.len()));

        // 4. LLM 调用 (对标 alpha9 L206-217, maxTokens 256)
        crate::runtime_log::info("[pipeline] 步骤4: LLM 调用开始");
        // 老板 8/28 07:12+ E1: AI 思考阶段发布 (chat_title 在 process() 入参能拿到)
        stage_mark(4); // A45 看门狗埋点: LLM 调用段
        // 12-02 复核审计: 状态按本轮归属线发布, 双端面板各显示各的「AI 正在思考」
        STATUS.publish_for(
            crate::target::round_target(),
            BotStage::AiThinking,
            chat_title,
            "AI 正在思考回复...",
        );
        // 9/20 老板拍板: 步骤 4 前的"代码端关键词素材自动发送"(try_match_and_send_asset) 已**整体删除**。
        //   旧实现取的是学习库 media_list() (media.rs:124, 与发送库 media_list_send 物理隔绝),
        //   按"客户原话包含 kb_q/关键词/文件名"子串命中即 input::send_image/send_file,
        //   全程不查 is_sendable_ref 末闸 (该闸只在 watcher.rs:3458 与 lib.rs:1016), 也不复查会话归属。
        //   与 9/19 误发报价单同一机制 (对面话术命中即外发文件), 且绕过 9/4「学习素材绝不进客户窗口」铁律。
        //   素材发送从此只有一条通路: AI 在回复里输出 [SEND_FILE]/[SEND_IMAGE] 标记 →
        //   watcher.rs 步骤 9.5 带末闸发送 (全部前置断言集中在那里)。
        // M2 额度闸 (12-02 老板两令覆盖 9/4 旧拍板):
        //   ①「周额度取消, 买了月卡就直接释放月卡额度」→ 只判月池 (见 limits.rs reply_blocked);
        //   ②「额度用完就不能自动回复了」→ 撞墙**直接 skip 停发**, 不再降级。
        //   旧「客户永不沉默」三级降级 (KB命中→KB直出 / 未命中→留言模式) 已整体作废:
        //   那会让客户以为仍在正常服务, 与「每发一条扣一条额度」的黑盒口径直接冲突 (老板 12-02)。
        //   店主侧信号 = 顶栏额度横幅 (quota.state==="blocked" → 升级入口) + 事件流跳过行,
        //   不再逐条 notify_boss_needed (撞墙后每条都弹 = 刷屏; 横幅已常驻)。
        let quota_blocked = crate::limits::reply_blocked_cached(); // v5.5.4: 无锁读标志 (后台30分钟tick), 回复链路零额度锁
        stage_mark(41); // v5.5.3 埋点: 额度检查已返回, 进入回复决策
        crate::runtime_log::warn(&format!("[p4] 额度检查完成 blocked={:?}", quota_blocked));
        if let Some(reason) = quota_blocked {
            result.action = "skip".to_string();
            result.reason = reason.to_string();
            result.reply = None;
            result.latency_ms = sw.elapsed().as_millis() as u64;
            crate::runtime_log::warn(&format!(
                "[pipeline] 额度撞墙 ({reason}) → 停止自动回复 (12-02 老板令: 用完即停, 不再降级)"
            ));
            return result;
        }
        let llm_resp = {
            stage_mark(42); // v5.5.3 埋点: 进入 LLM 调用包装层
            // 大脑上云 (v5.9.19, 老板 9/20 拍板): 决策模式启用 → 原文+本地渲染块+素材清单+上下文
            //   上报云端组提示词+调 LLM (模板收归服务端); 失败 fallthrough 本地组装链
            let brain_req = if crate::cloud_brain::decide_enabled() {
                // 方案B (老板 9/22 拍板"上"): 该联系人最近 3 条我方回复 → 服务端注入"别重复说法"。
                //   失败静默回空 — 防重复是增益, 绝不能挡回复主链。
                let recent = self.history.recent_bot_replies(chat_title, 3).unwrap_or_default();
                Some(build_decide_request(
                    &chat_id_key,
                    &final_user_text,
                    &user_prompt_core,
                    &user_prompt,
                    &persona,
                    &persona_text,
                    &chat_title,
                    smalltalk,
                    &profile,
                    &recent,
                    bubble_png,
                ))
            } else {
                None
            };
            // 9/20: 第 3 参 final_user_text = 原始客户消息 → 只有它进 CONTEXT 历史
            self.call_llm(&system_prompt, &user_prompt, &final_user_text, &crate::target::chat_id_for_round(chat_title), bubble_png, brain_req)
        };
        stage_mark(43); // v5.5.3 埋点: LLM 调用已返回 (含超时/mock 路径)
        crate::runtime_log::warn(&format!(
            "[pipeline] 步骤4: LLM 返回 {}",
            if llm_resp.is_some() { "OK" } else { "FAIL → mock fallback" }
        ));

        let (llm_resp, llm_degraded) = match llm_resp {
            Some((text, degraded)) => {
                // M2 计费口径: 只有真实 LLM 成功回复才计数 (降级/缓存/寒暄不计)
                //   12-02: 额度撞墙已在上方 early-return skip, 走到这里必然有额度,
                //   旧的 `quota_blocked.is_none()` 守卫成了恒真死条件, 移除。
                if !degraded {
                    crate::limits::note_llm_reply();
                }
                (text, degraded)
            }
            None => {
                // 12-02 (老板令「额度用完就不能自动回复了」): 若这次 LLM 失败的根因是
                //   云端额度拒单 (ai.rs 收 429 quota_* → note_cloud_reject 已同步置标志),
                //   绝不能 mock 兜底「行 我看到啦」照发 —— 那正是"用完还在回"的漏网洞。
                //   重查一次闸 (入口检查后、本次调用中才置位的窗口期): 额度类 → skip。
                //   真·网络抖动/超时不受影响: 标志只在 quota_* 拒单与 tick 结算时置位。
                if let Some(qr) = crate::limits::reply_blocked_cached() {
                    result.action = "skip".to_string();
                    result.reason = qr.to_string();
                    result.reply = None;
                    result.latency_ms = sw.elapsed().as_millis() as u64;
                    crate::runtime_log::warn(&format!(
                        "[pipeline] LLM 失败根因=额度耗尽 ({qr}) → 停止自动回复, 不走 mock 兜底"
                    ));
                    return result;
                }
                // LLM 失败 → mock reply (对标 alpha9 L214-217)
                result.reason = if result.reason.is_empty() {
                    "llm_fallback_mock".to_string()
                } else {
                    format!("{}+llm_fallback_mock", result.reason)
                };
                // A26(老板 9/3 拍板 A+B): 兜底文案拟人化 —— 旧 "好的, 收到您的消息~"
                //   固定句式一眼模板; 换自然短句变体轮换, 不引 rand 依赖
                (crate::ai::rot_pick(&[
                    "行 我看到啦",
                    "收到收到",
                    "嗯嗯 稍等我看下",
                ]).to_string(), true) // mock 也是兜底 → 禁入缓存
            }
        };

        // 5.0 记账行剥离 (9/13 拟人记账"回话即记账"): 必须先于截断 — 记事行在回复末尾,
        //   被 300 字截断切半就匹配不到了。剥出的正文客户才看得到, 台账变更留给步骤 7 落账。
        let (llm_resp, ledger_entry) = crate::profile::extract_ledger_line(&llm_resp);
        if let Some(e) = &ledger_entry {
            crate::runtime_log::warn(&format!(
                "[pipeline] 步骤5.0 记账: '{}' → {} (依据: {})",
                e.topic, e.status, e.note
            ));
        }
        // 5.0b 出口闸 (9/13 拟人记账最后一道): 已办结话题, 客户本轮没提 → 分句剥除。
        //   01:48 真机实锤: 记账/滤旧账都生效, 但 context 旧话术仍教唆 LLM 顺嘴复用
        //   ("咱就是问问装架子的事呗") — 唯有出口是确定性的, 账本划掉的事出不了这道闸。
        let mut closed_topics: Vec<String> = profile
            .ledger
            .iter()
            .filter(|e| e.is_closed())
            .map(|e| e.topic.clone())
            .collect();
        if let Some(e) = &ledger_entry {
            if e.is_closed() && !closed_topics.contains(&e.topic) {
                closed_topics.push(e.topic.clone()); // 本轮刚办的结, 立即生效
            }
        }
        let (llm_resp, exit_gated) = gate_closed_topics_on_exit(&llm_resp, &final_user_text, &closed_topics);
        if exit_gated {
            result.reason = if result.reason.is_empty() {
                "exit_gate_closed_topic".to_string()
            } else {
                format!("{}+exit_gate_closed_topic", result.reason)
            };
        }
        // 5. 300 字符截断 (对标 alpha9 L229-232)
        stage_mark(5); // A45 看门狗埋点: 回复后处理/落盘段
        let reply_text = truncate_chars(&llm_resp, MAX_REPLY_CHARS);
        // 2026-12-03 形状闸: 整行丢弃规划段/复述提示词泄漏行 (参考叮当 shape_guard, ≈5% 概率事故)
        let reply_text = strip_scaffold_lines(&reply_text);
        // 2026-12-03: 出口去 AI 腔 (中文分号/行首客服套词) — 确定性, 不依赖模型自觉
        let reply_text = strip_ai_flavor(&reply_text);
        // A9-4(老板 9/2 14:05 铁令 "句尾不写句号"): 代码级兜底剥尾, 不依赖 LLM 自觉
        let reply_text = strip_trailing_periods(&reply_text);
        // A42: 剥 [NEED_BOSS] 标记 (客户看不到) + 触发真人老板 Toast (在缓存/落盘前剥, 存库无标记)
        let (reply_text, need_boss) = strip_need_boss(&reply_text);
        // 2026-12-04 老板令: 安抚句也 = 需人工 — AI 说「我让老板来帮您看看」就该有人来接手。
        //   [NEED_BOSS] 只在"天大的事"才加 (A42 铁律), 但安抚句话术 (让老板/负责人/主管/专员
        //   看看) 是更常见的拿不准信号, 漏了标记也得有人接 → 正则兜底一并检测。
        let need_boss = need_boss || crate::manual_takeover::is_soothe_boss_reply(&reply_text);
        if need_boss {
            if crate::settings::allow_manual_takeover() {
                let line_key = round_t.key();
                let preview = user_text.chars().take(40).collect::<String>();
                // 登记待人工 (per-联系人, 双线各自独立): AI 停答让位, 老板人工回复后点「AI 继续接待」
                let fresh = crate::manual_takeover::add(line_key, chat_title, &preview);
                if fresh {
                    crate::runtime_log::warn(&format!("[pipeline] 步骤5.A42: chat='{}' 进入待人工 ({}), AI 停答让位", chat_title, line_key));
                }
                notify_boss_needed_line(line_key, chat_title, &preview, "ai_mark");
            } else {
                crate::runtime_log::info(&format!(
                    "[pipeline] 步骤5.A42: chat='{}' 命中需人工信号, 当前「全托管」模式 → 已剥除标记并保持自动接待",
                    chat_title
                ));
            }
        }
        // 5.5 表情包: 老板 9/10 拍板 **删除该功能** — 标记只剥不发。
        //   三条理由: ① 老板上传的"表情包"真身是 1x1 占位 png (70 字节), 发出去就是坏图;
        //            ② 它在学习库, 而"学习库素材绝不进客户窗口"是 9/4 拍板的双库铁律, 这个功能自己就站不住;
        //            ③ 客户要的是图片/文件/报价单, 不需要表情。
        //   剥离动作必须保留: 万一模型再写出标记 (历史 persona 里可能残留), 也绝不穿帮到客户窗口。
        let (reply_text, sticker_name) = strip_sticker_marker(&reply_text);
        if let Some(name) = sticker_name {
            crate::runtime_log::warn(&format!(
                "[pipeline] 步骤5.5: 表情包功能已删除 → 只剥离标记, 不发送 (标记名 '{}')",
                name
            ));
        }
        // 5.6 官方表情文字指令 (老板 9/11 拍板): [表情:名字] → /名字, 随正文发出后微信自动转官方表情。
        //   白名单 = 真机探测生成 (data/emoji_whitelist.json, 捂脸实测不转所以必须探测);
        //   表外标记剥除、每条最多翻 1 个 — 标记和表外名字都绝不穿帮到客户窗口。
        let (reply_text, emoji_ok_n, emoji_drop_n) = crate::emoji_codes::translate_emoji_markers(&reply_text);
        if emoji_ok_n > 0 || emoji_drop_n > 0 {
            crate::runtime_log::warn(&format!(
                "[pipeline] 步骤5.6: 表情指令 翻译 {} 个, 剥除 {} 个 (白名单=真机探测表)",
                emoji_ok_n, emoji_drop_n
            ));
        }
        crate::runtime_log::info(&format!("[pipeline] 步骤5: 截断后 {} 字符", reply_text.chars().count()));

        result.reply = Some(reply_text.clone());
        result.confidence = 0.8;
        result.latency_ms = sw.elapsed().as_millis() as u64;

        // 6. dead-loop 检测 (对标 alpha9 L238-247)
        self.recent_replies.push(reply_text.clone());
        self.trim_recent();
        if self.detect_dead_loop() {
            result.action = "dead_loop".to_string();
            result.reason = "dead_loop_detected".to_string();
            // A26(老板 9/3 拍板 A+B): 兜底文案拟人化 —— 旧文案含"自动回复"直接自曝机器人
            //   身份(绝对红线), 换口语短句变体轮换
            result.reply = Some(crate::ai::rot_pick(&[
                "这会儿有点事 晚点仔细回你",
                "刚在忙别的 我缓一下再接着聊",
                "手头有点事 稍后回来细说",
            ]).to_string());
            crate::runtime_log::warn("[pipeline] 步骤6: DEAD LOOP 检测, 发承接回复");
            // A42: 死循环 = 客户连问同题没人解决, 极易转差评 → 必须让真人老板知道
            // v5.8.8 (9/13 P0-3): 文案从"已暂缓回复"改为"已发承接回复" —— 原实现下游
            //   watcher 直接 Err 吞掉这条兜底 reply, 客户收沉默; 现改为照常下发承接句。
            notify_boss_needed(chat_title, &format!("客户连问同题, 已发承接回复, 建议接手: {}", user_text.chars().take(40).collect::<String>()), "dead_loop");
            return result;
        }
        crate::runtime_log::info("[pipeline] 步骤6: 无 dead_loop");

        // 7. 存 history + dedup mark + 联系人画像 touch (对标 alpha9 L250-251)
        //   v3.1 老板 8/28 拍"完整全部执行并检验": 画像接入主链路
        if let Err(e) = self.history.save_with_meta(chat_title, user_text, &reply_text, "auto", result.confidence) {
            crate::runtime_log::warn(&format!("[pipeline] 步骤7: history.save 失败: {}", e));
        }
        // v5.17 (老板 8/31 18:10+ 拍板 B): 存 LLM 最后回复, watcher OCR 比对剔除死循环
        //   即使 sample_bubble_color 修了颜色判断, OCR 仍可能漏判 AI 自己的绿色气泡,
        //   这里把 reply 也存下来做最后一道防线
        if let Err(e) = self.history.save_last_reply(chat_title, &reply_text) {
            crate::runtime_log::warn(&format!("[pipeline] 步骤7: history.save_last_reply 失败: {}", e));
        }
        self.dedup.mark_replied("wechat_user", Some(user_text));
        let chat_id_key = crate::target::chat_id_for_round(chat_title);
        // 7.1 记账落库 (9/13 拟人记账): 步骤 5.0 剥出的台账变更持久化 — 下一轮起
        //   build_prompt_v2 把台账注进 system, 已办结事项永不再主动提
        if let Some(entry) = ledger_entry {
            crate::profile::ledger_upsert(&chat_id_key, entry);
        }
        // 7.2 事不过三 (9/13 拟人记账): 进行中事项连追 3 轮客户没接 → 冷却 2 小时先放下
        maybe_trip_followup_gate(&chat_id_key, &reply_text);
        crate::profile::profile_touch(&chat_id_key);
        // 9/20 老板拍板"手动挡": 5/10/20/50 轮自动生成画像 + 首次空画像自动触发的整块
        //   已移除 —— 画像不再自己变/不再按轮烧配额, ai_profile 唯一写入口 = profile_set_ai
        //   (老板手写或手点"生成"出草稿后保存)。台账主路 (⟦记⟧) 不受影响, 零成本照跑。
        crate::runtime_log::info("[pipeline] 步骤7: 存 history + dedup mark + profile touch OK");

        // A13-2(老板 9/3 拍板): 未命中成长闭环 — KB None 且本轮真实 AI 回复 → 记候选（零额外 token）
        if kb_ctx.mode == KbMode::None && !result.reason.contains("llm_fallback_mock")
            && !result.reason.starts_with("quota_") {
            // M2: 额度撞墙的 KB 未命中/留言模式不算真实未命中 (LLM 没跑), 不入候选池
            crate::kb_suggest::record_miss(&final_user_text, &reply_text);
        }

        // 7.5 A30-D12 语义缓存写入 (老板 9/3 拍板): 只缓存"商家核对盖章的答案"派生回复.
        //   资格 = KB top 命中 stamped=true 且 score >= 0.6 且本轮 LLM 真实回复 且非寒暄轮
        //   (寒暄轮本身不注 KB, 无盖章依据; 蹭词低分命中直返有答非所问风险 → 门槛挡住)
        //   快递轮次额外排除 (老板 9/8): 轨迹是实时的, 写进缓存会污染 7 天
        //   (读取侧已在 0.8 拦, 这里拦写入 — 否则第一次查询的旧轨迹会被后续轮次复用)
        if !smalltalk && !llm_degraded && !result.reason.contains("llm_fallback_mock")
            && express_no.is_none()
        {
            if let Some(top) = &kb_ctx.top_match {
                if top.entry.stamped && top.score >= crate::semantic_cache::WRITE_MIN_SCORE {
                    crate::semantic_cache::put(
                        &crate::target::chat_id_for_round(chat_title),
                        user_text,
                        &reply_text,
                        &top.entry.question,
                        &top.entry.kb_source_ref,
                    );
                    crate::stats::record_cache_put();
                }
            }
        }

        crate::runtime_log::info(&format!(
            "[pipeline] process DONE action={} latency={}ms reply='{}'",
            result.action,
            result.latency_ms,
            reply_text
        ));
        result
    }

    /// 查 AutoReply 名单 (对标 alpha9 LookupAutoReply L284-294)
    ///   P1-7 (12-04): 按本轮归属线取名单格 (与 load_kb_entries 同口径)。
    fn lookup_auto_reply(&self, chat_key: &str) -> (bool, String) {
        if chat_key.is_empty() {
            return (false, String::new());
        }
        let chat_lower = chat_key.to_lowercase();
        for entry in &self.auto_reply_lists[crate::target::round_target().idx()] {
            if entry.name.trim().is_empty() {
                continue;
            }
            if chat_lower.contains(&entry.name.to_lowercase()) {
                return (true, entry.persona.clone());
            }
        }
        (false, String::new())
    }

    /// 加载 KB 条目 (从 kb.rs 的统一检索结果转成 KbEntry 数组)
    /// 对标 alpha9 KbStore.List()
    fn load_kb_entries(&self) -> Vec<KbEntry> {
        // 12-01 双端: 按本轮归属取 KB (shared 两端共用 + 该线专属; 另一线专属条目不进来)
        crate::kb::kb_entries_snapshot_for(Some(crate::target::round_target()))
    }

    /// LLM 调用 (对标 alpha9 LlmClient.ChatAsync, 走现有 ai.rs AI_CLIENT)
    /// A11-A(老板 9/2 17:15 拍板 "看图直答"): image 有值时气泡 PNG base64 进 AiRequest,
    /// 主 LLM 直接看图回复 (省掉 vision 30 字描述这一跳, 端到端更快).
    /// 带图调用失败 → 自动退回"描述两跳": vision 拿 30 字描述拼进 prompt 纯文本重试.
    /// A30: 返回 (text, degraded) — degraded=true 表示兜底文案 (biz error/空content),
    ///   禁入语义缓存
    fn call_llm(&self, system_prompt: &str, user_prompt: &str, ctx_user: &str, chat_id: &str, image: Option<&[u8]>, brain: Option<crate::cloud_brain::DecideRequest>) -> Option<(String, bool)> {
        crate::runtime_log::warn("[p4] call_llm 进入");
        // A45b (老板 9/5 "卡在AI正在思考回复"二次修复): 隔离线程 + 45s 硬超时
        //   看门狗实锤 08:43:28: 卡死轮停在阶段4 (call_llm 段) 129s+ 无推进;
        //   线程栈实锤: 全进程无网络等待线程 + reqwest 内部 runtime 空闲 —
        //   HTTP 客户端的 30s 总超时在该现场未生效 (机制存疑, 不再依赖)。
        //   无论内部为何不返回: 45s 外层强断 → 返回 None → mock 兜底回复照发,
        //   保证客户 100% 得到回复 (老板铁令)。卡住的内部线程被遗弃 (正常不触发)。
        let system = system_prompt.to_string();
        let user = user_prompt.to_string();
        // 9/20 老板拍板(上下文瘦身): 存进 CONTEXT 的是**原始客户消息**, 不是 user_prompt。
        let ctx_user = ctx_user.to_string();
        let chat = chat_id.to_string();
        let img = image.map(|b| b.to_vec());
        let (tx, rx) = std::sync::mpsc::channel::<Option<(String, bool)>>();
        let spawned = std::thread::Builder::new().name("llm-call".into()).spawn(move || {
            let _ = tx.send(call_llm_dispatch(brain.as_ref(), &system, &user, &ctx_user, &chat, img.as_deref()));
        });
        match spawned {
            Ok(_) => match rx.recv_timeout(std::time::Duration::from_secs(45)) {
                Ok(r) => r,
                Err(_) => {
                    crate::runtime_log::err("[pipeline] LLM 调用 45s 硬超时 (内部无响应) → mock 兜底回复");
                    None
                }
            },
            Err(_) => None,
        }
    }

    fn trim_recent(&mut self) {
        if self.recent_replies.len() > DEAD_LOOP_WINDOW {
            self.recent_replies.remove(0);
        }
    }

    fn detect_dead_loop(&self) -> bool {
        if self.recent_replies.len() < DEAD_LOOP_WINDOW {
            return false;
        }
        let first = &self.recent_replies[0];
        self.recent_replies.iter().all(|r| r == first)
    }
}

/// 终审 9/22: 云端 success=true 但文本为空 = 该轮无人说话 → 视同失败落本地链。
/// 此前空串直接当回复返回, 下游 send_text.trim().is_empty() 报"回复内容为空" —
/// 客户收沉默且空转重跑一轮, 是 100% 必回铁律唯一实洞 (本地链 ai.rs 有 degraded 兜底, decide 路径漏了)。
fn decide_reply_usable(text: &str) -> bool {
    !text.trim().is_empty()
}

/// 大脑上云 (v5.9.19): 云端决策优先, 失败 fallthrough 本地组装链 (100% 必回铁律不受影响)。
/// 成功路径的上下文写入/用量记账与 ai.rs parse_and_fallback_media 同口径。
fn call_llm_dispatch(
    brain: Option<&crate::cloud_brain::DecideRequest>,
    system_prompt: &str,
    user_prompt: &str,
    ctx_user: &str,
    chat_id: &str,
    image: Option<&[u8]>,
) -> Option<(String, bool)> {
    if let Some(br) = brain {
        match crate::cloud_brain::decide(br) {
            Ok(resp) if decide_reply_usable(&resp.text) => {
                crate::runtime_log::warn(&format!(
                    "[pipeline] 步骤4: 云端决策成功 (回复 {} 字符, 素材标记 {})",
                    resp.text.chars().count(),
                    resp.media_refs.len()
                ));
                if let Some(u) = &resp.usage {
                    crate::stats::record_llm_usage(u.prompt_tokens, u.completion_tokens);
                }
                // 上下文写入: 剥记账行 + 剥素材标记 + 按台账已办结话题剥分句 (与 ai.rs 同款三通道防线;
                //   素材标记不剥会被碎片过滤器整条拒收, 连正文一起丢 — 9/21 真机日志实锤)
                let ctx_profile = crate::profile::profile_get(br.chat_id.as_str());
                let (text_no_ledger, _) = crate::profile::extract_ledger_line(&resp.text);
                let (text_no_marker, _) = crate::ai::extract_media_refs(&text_no_ledger);
                let text_for_ctx = crate::profile::strip_closed_topics(&text_no_marker, &ctx_profile.ledger);
                crate::context::CONTEXT.push(
                    br.chat_id.as_str(),
                    crate::context::ChatMessage { role: "user".into(), content: ctx_user.to_string() },
                );
                crate::context::CONTEXT.push(
                    br.chat_id.as_str(),
                    crate::context::ChatMessage { role: "assistant".into(), content: text_for_ctx },
                );
                return Some((resp.text, false));
            }
            Err(e) => {
                crate::runtime_log::warn(&format!("[pipeline] 云端决策失败 → 本地组装链兜底: {e}"));
            }
            Ok(_) => {
                // 守卫分支漏下来的 = success 但空文本 (终审 9/22 补的洞)
                crate::runtime_log::warn("[pipeline] 云端决策成功但空文本 → 本地组装链兜底 (100% 必回)");
            }
        }
    }
    call_llm_impl(system_prompt, user_prompt, ctx_user, chat_id, image)
}

/// 大脑上云 (v5.9.19): 组装云端决策请求。
/// 切分原则 — 客户端只报"它看到什么+它本地数据渲染的块+素材清单",
/// 提示词模板 (人设解析/身份块/画像台账模板/记事规则/短句约束/风格规则/素材发送规则) 全在服务端。
fn build_decide_request(
    chat_id_key: &str,
    user_text: &str,
    core: &str,
    full_user: &str,
    whitelist_persona: &str,
    persona_text: &str,
    chat_title: &str,
    smalltalk: bool,
    profile: &crate::profile::Profile,
    recent_replies: &[(String, String)],
    bubble_png: Option<&[u8]>,
) -> crate::cloud_brain::DecideRequest {
    let mut req = crate::cloud_brain::DecideRequest {
        chat_id: chat_id_key.to_string(),
        user_text: user_text.to_string(),
        user_prompt_core: core.to_string(),
        ..Default::default()
    };
    // 尾部追加块 (模糊消息 hint / 语音口语 hint / 快递轨迹) — full_user = core + tail
    if full_user.len() > core.len() {
        req.user_extra_tail = full_user[core.len()..].to_string();
    }
    // 人设: 出厂内置 → 只报引用 (文本在服务端语料库); 商家自定义 → 报文本
    if whitelist_persona.is_empty() {
        let ap = crate::ai::AI_CLIENT.active_persona();
        if ap.is_builtin {
            req.persona_builtin = Some(ap.id.clone());
            req.identity = Some(crate::cloud_brain::DecideIdentity {
                nickname: ap.nickname.clone(),
                gender: ap.gender.clone(),
                birthday: ap.birthday.clone(),
                hometown: ap.hometown.clone(),
            });
        } else {
            req.persona_text = persona_text.to_string();
        }
    } else {
        // 联系人定制语气 (白名单 persona 字段) — 商家自己的话, 原文上报
        req.persona_text = persona_text.to_string();
    }
    // 画像/台账/表情块: 寒暄轮跳过口径与 build_prompt_v2 一致
    if !smalltalk {
        if !profile.ai_profile.is_empty() {
            req.profile_ai = Some(crate::profile::strip_closed_topics(&profile.ai_profile, &profile.ledger));
        }
        if !profile.user_profile.is_empty() {
            req.profile_user = Some(crate::profile::strip_closed_topics(&profile.user_profile, &profile.ledger));
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        req.ledger_topics = profile
            .ledger
            .iter()
            .filter(|e| !e.is_closed() && !e.in_cooldown(now))
            .map(|e| e.topic.clone())
            .collect();
    }
    req.emoji_block = crate::emoji_codes::emoji_prompt_block_for_chat(chat_title);
    // 方案B (老板 9/22 拍板"上"): 最近 3 条我方回复上报 — 每条拼时间标记 (v5.9.24b 点评采纳:
    //   "较早的价格只作参考"), 剥 SEND 标记行/截 100 字/相邻去重。
    //   防重复是增益: 这里只清洗, 取数失败的空 vec 在上游已静默。
    req.recent_replies = recent_replies
        .iter()
        .filter_map(|(r, ts)| {
            let joined = r
                .lines()
                .filter(|l| !l.trim_start().starts_with("[SEND_"))
                .collect::<Vec<_>>()
                .join(" ");
            let body = truncate_chars(joined.split_whitespace().collect::<Vec<_>>().join(" ").trim(), 90);
            if body.is_empty() {
                return None;
            }
            let label = ago_label(ts);
            Some(if label.is_empty() { body } else { format!("{}｜{}", body, label) })
        })
        .collect::<Vec<_>>();
    req.recent_replies.dedup();
    // 发送资料库清单 (服务端渲染规则 + 幻觉剥除; is_sendable_ref 末闸仍是最终权威)
    req.media = crate::media::media_list_send()
        .iter()
        .filter_map(|m| {
            let path = m.source_ref.splitn(2, ':').nth(1)?.to_string();
            if path.is_empty() {
                return None;
            }
            Some(crate::cloud_brain::DecideMedia {
                filename: m.filename.clone(),
                desc: m.kb_q.clone(),
                path,
                kind: m.kind.clone(),
            })
        })
        .collect();
    // 近期上下文 (出口洗白同 build_messages, ≤20 条)
    req.history = crate::context::CONTEXT
        .get(chat_id_key)
        .into_iter()
        .filter(|m| !crate::ai::textbook_junk_hit(&m.content))
        .take(20)
        .map(|m| crate::cloud_brain::DecideHistoryMsg { role: m.role, content: m.content })
        .collect();
    // 气泡截图 (看图直答)
    if let Some(png) = bubble_png {
        use base64::{engine::general_purpose, Engine as _};
        req.images = vec![general_purpose::STANDARD.encode(png)];
    }
    req
}

/// LLM 调用本体 (A45b 从 call_llm 方法抽出为自由函数 — 不依赖 self, 供隔离线程调用)
fn call_llm_impl(system_prompt: &str, user_prompt: &str, ctx_user: &str, chat_id: &str, image: Option<&[u8]>) -> Option<(String, bool)> {
    crate::runtime_log::warn("[p4] call_llm_impl 进入 (隔离线程)");
        use base64::{engine::general_purpose, Engine as _};
        let images: Vec<String> = match image {
            Some(png) => vec![general_purpose::STANDARD.encode(png)],
            None => vec![],
        };
        let request = ai::AiRequest {
            query: user_prompt.to_string(),
            kb_answer: None,
            persona: system_prompt.to_string(),
            chat_id: chat_id.to_string(),  // v3.1 老板 8/28 拍: 修硬编码, 让 history/profile 按联系人分组
            reply_style: "warm".to_string(),
            ai_name: "小智".to_string(),
            images,
            // 9/20(上下文瘦身): CONTEXT 只存原始客户消息 (query 含 KB/RAG/元数据块, 不能入历史)
            context_user_text: Some(ctx_user.to_string()),
        };
        // ai.rs 的 ai_call_media 接收 &str query, 返回 AiReply
        let reply: AiReply = match ai::AI_CLIENT.ai_call_media(request) {
            Ok(r) => {
                crate::runtime_log::debug(&format!("[pipeline] LLM 返回 {} 字符", r.text.len()));
                r
            }
            Err(e) => {
                // A11-A 兜底: 带图失败 → 退回"描述两跳" (peer_latest 里只有占位符, 需补描述)
                if let Some(png) = image {
                    crate::runtime_log::warn(&format!(
                        "[pipeline] LLM 带图调用失败: {} → 自动退回 vision 描述两跳兜底", e
                    ));
                    let desc = crate::vision::describe_image(
                        png,
                        "这是微信聊天对方发的图片。请用 30 字以内描述这张图的内容。",
                        100,
                    )
                    .unwrap_or_default();
                    let fallback_prompt = if desc.trim().is_empty() {
                        user_prompt.to_string()
                    } else {
                        format!("{}\n(图片内容: {})", user_prompt, desc.trim())
                    };
                    let request2 = ai::AiRequest {
                        query: fallback_prompt,
                        kb_answer: None,
                        persona: system_prompt.to_string(),
                        chat_id: chat_id.to_string(),
                        reply_style: "warm".to_string(),
                        ai_name: "小智".to_string(),
                        images: vec![],
                        context_user_text: Some(ctx_user.to_string()),
                    };
                    match ai::AI_CLIENT.ai_call_media(request2) {
                        Ok(r2) => {
                            crate::runtime_log::warn("[pipeline] A11-A 兜底生效: 描述两跳纯文本重试成功");
                            r2
                        }
                        Err(e2) => {
                            crate::runtime_log::err(&format!("[pipeline] LLM FAIL (带图+兜底都失败): {}", e2));
                            return None;
                        }
                    }
                } else {
                    crate::runtime_log::err(&format!("[pipeline] LLM FAIL: {}", e));
                    return None;
                }
            }
        };
        Some((reply.text, reply.degraded))
}

/// A30 分层路由(老板 9/3 拍板): 寒暄/确认类判定 — 纯函数可 probe 验证
///   判据: 归一化(去空白+标点, 保留字)后 ≤6 字 且命中寒暄词表 (全句等价, 不是包含 —
///   "你好 这个多少钱" 归一化后是"你好这个多少钱"≠表词 → 正常走 KB, 防误伤业务问题)
///   词表: 在吗/在么/有人吗/你好/您好/哈喽/嗨/早上好/晚上好/谢谢/谢了/好的/好滴/
///         收到/嗯/哦/行/OK/ok/嗯嗯/噢/哇/厉害/辛苦了/麻烦你了
pub fn is_smalltalk(user_text: &str) -> bool {
    // 复用语义缓存同一归一化 (去空白/标点, 小写)
    let norm = crate::semantic_cache::normalize_query(user_text);
    // 大脑上云 (v5.9.19): 词表/长度阈值走云端配置 (默认值与旧硬编码逐项相等)
    let st = crate::cloud_brain::config().smalltalk;
    if norm.is_empty() || norm.chars().count() > st.max_len.clamp(1, 50) {
        return false;
    }
    st.words.iter().any(|w| w == &norm)
}

/// v5.9.8 (老板 9/18 "语音要 100% 拟人, 适当加语气助词和停顿"): 口语稿写作指令。
///   为什么拼 user 段: 它描述"这一轮怎么写", 逐轮可能变 (A30: system 会话内恒定才吃前缀缓存)。
///   要点来自老板拍板: 口语化 / 短句 / 适当语气助词 / 用标点控制停顿 / 禁书面语与符号。
fn inject_spoken_style_hint(user_prompt: &str) -> String {
    format!(
        "{}\n(这条回复会转成你的语音消息发给对方, 请直接写成「说的话」: 像平时和人聊天那样口语化, 多用短句; \
适当带一点语气助词, 比如「呢、哈、呀、啦、哦」, 自然就好, 不要每句都带; \
该停顿的地方用逗号、句号断开, 读起来有呼吸感; \
不要书面语, 不要罗列条目, 不要序号和特殊符号, 不要表情文字; 数字尽量用口语说法)",
        user_prompt
    )
}

/// v5.34 (老板 9/1 11:09+ 拍 C): 检测 user_text 模糊 (短/只是时间戳), 给 LLM 加 hint
///   避免 LLM 套开场白循环发送 (runtime.log 实锤: 11:02:34~11:03:48 多次 '您好, 有什么可以帮您?')
///   返回 (system_prompt, user_prompt + hint)
///   A30(老板 9/3 拍板): hint 改拼 user 段 — 它含当轮原始文本逐轮变化, 拼 system 会打断
///   前缀缓存 (A30 缓存友好排序的核心不变量: system 会话内恒定)
fn inject_ambiguous_msg_hint(system: String, user_text: &str, user_prompt: String) -> (String, String) {
    let trimmed = user_text.trim();
    // 模式 1: 纯时间戳 (HH:MM 或 HH:MM:SS, 4-8 字符, 全数字 + 冒号)
    let is_time = {
        let bytes = trimmed.as_bytes();
        bytes.len() >= 4 && bytes.len() <= 8
            && bytes.iter().all(|&b| b.is_ascii_digit() || b == b':')
            && bytes.contains(&b':')
    };
    // 模式 2: 短消息 (≤ 2 个 alphanumeric 字符)
    let is_short = trimmed.chars().filter(|c| c.is_alphanumeric()).count() <= 2;
    if !is_time && !is_short {
        return (system, user_prompt);
    }
    let pattern = if is_time { "时间戳" } else { "短文本" };
    let hint = format!(
        "\n\n## 消息上下文提示\n客户最新一条消息解析为 `{}` ({}). 内容可能不清晰 (识别误码或客户只发了时间/单字).\n\
         不要套开场白, 随口问一句: '咱是想了解 X?' 或 '具体看哪块?' 等, 引导客户明确意图.",
        trimmed, pattern
    );
    crate::runtime_log::warn(&format!(
        "[pipeline] v5.34 检测模糊消息: pattern={}, user_text=`{}`, 加 hint 避免套开场白",
        pattern, trimmed
    ));
    (system, format!("{}{}", user_prompt, hint))
}

/// v5.9.24b (点评采纳"记忆必须带时间"): rfc3339 → 相对时间标签 (刚刚 / X分钟前 / X小时前 / X天前)。
///   解析失败回空串 (调用方省略标记, 宁缺勿错)。用于 recent_replies 上报文本的时效后缀。
fn ago_label(created_at_rfc3339: &str) -> String {
    let Ok(ts) = chrono::DateTime::parse_from_rfc3339(created_at_rfc3339) else {
        return String::new();
    };
    let secs = (chrono::Utc::now() - ts.with_timezone(&chrono::Utc)).num_seconds();
    if secs < 0 {
        return "刚刚".to_string(); // 时钟回拨容忍
    }
    if secs < 60 {
        "刚刚".to_string()
    } else if secs < 3600 {
        format!("{}分钟前", secs / 60)
    } else if secs < 86400 {
        format!("{}小时前", secs / 3600)
    } else {
        format!("{}天前", secs / 86400)
    }
}

/// 2026-12-03 形状闸 (参考叮当 ai_reply.py shape_guard 10/11 事故, 微客版收敛):
///   小模型偶发把"规划段/复述提示词"整行写进正文 (叮当实锤形态: "字数限制2-30字，直接答：" —
///   模板里不存在, 是模型自己复述出来的, journalctl 统计 ≈5% 概率)。发给客户=穿帮。
///   处置: 整行丢弃含泄漏标记的行; "回复：X" 行首标签由 strip_ai_flavor 剥标签保留 X;
///   全部剥空由调用方已有 rot_pick 空回复兜底接住。
///   标记只收"客户窗口绝不合法"的词 (带冒号的收带冒号, 防"直接答应他"这类正常话误伤):
///   知识库参考/字数限制/直接答：/作为客服/仿写：/回复如下。
///   ⚠ 与云端 brain.js dropScaffoldLines 同判据, 改一边必须同步另一边。
pub(crate) fn strip_scaffold_lines(text: &str) -> String {
    const MARKERS: [&str; 7] = ["知识库参考", "字数限制", "直接答：", "直接答:", "作为客服", "仿写：", "回复如下"];
    let lines: Vec<&str> = text
        .split('\n')
        .filter(|ln| !MARKERS.iter().any(|m| ln.contains(m)))
        .collect();
    lines.join("\n").trim().to_string()
}

/// 2026-12-03: 出口确定性去 AI 腔 (纯函数, 可单测)。
///   ① 中文分号 → 空格: 真人微信基本不打分号, 留着就是汇报体; 空格断句后随 reply_pace 自然拆条。
///   ② 行首客服套词剥离: "关于您咨询的问题，"/"好的呢，"/"没问题的，"/"这边为您"… 只剥行首,
///      句中正常用词一个字不动 (防误伤 "这样没问题" 这类客户真会说的话)。
///      "回复：" 标签同理 (形状闸配套: "回复：好嘞 这就发你" → "好嘞 这就发你")。
///   ③ 连续空格收口。剥空不在这里兜底 (调用方已有 rot_pick 空回复兜底)。
///   ⚠ 与云端 brain.js stripAiFlavor 同判据, 改一边必须同步另一边。
pub(crate) fn strip_ai_flavor(text: &str) -> String {
    const LEADING: [&str; 12] = [
        "关于您咨询的问题，",
        "关于您咨询的问题,",
        "关于这个问题，",
        "关于这个问题,",
        "好的呢，",
        "好的呢 ",
        "没问题的，",
        "没问题的 ",
        "这边为您",
        "为您",
        "回复：",
        "回复:",
    ];
    let mut lines: Vec<String> = Vec::with_capacity(text.lines().count());
    for raw in text.split('\n') {
        let mut line = raw.replace('；', " ");
        let mut t = line.trim_start();
        for p in LEADING {
            if let Some(rest) = t.strip_prefix(p) {
                line = rest.to_string();
                break;
            }
        }
        t = line.trim_start();
        // "这边帮您/这边给您/这边看下" 这类行首客服口吻: 只剥"这边", 保留后半句动作
        if let Some(rest) = t.strip_prefix("这边") {
            if rest.starts_with('帮') || rest.starts_with('给') || rest.starts_with('看') {
                line = rest.to_string();
            }
        }
        while line.contains("  ") {
            line = line.replace("  ", " ");
        }
        lines.push(line.trim_end().to_string());
    }
    lines.join("\n").trim().to_string()
}

/// 截断到 max_chars 字符 (对标 alpha9 L229-232: llmResp[..300])
/// A9-4(老板 9/2 14:05 铁令 "句尾不写句号"): 剥掉回复末尾的句号 (。．和英文 .)
///   只处理尾部 — 正文中的小数 ("5.3")、问号/叹号/~ 等真人会用的结尾全部保留
fn strip_trailing_periods(s: &str) -> String {
    let mut out = s.trim_end().to_string();
    while out.ends_with('。') || out.ends_with('．') || out.ends_with('.') {
        out.pop();
    }
    out.trim_end().to_string()
}

pub(crate) fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() > max_chars {
        s.chars().take(max_chars).collect()
    } else {
        s.to_string()
    }
}

/// 滤旧账 (9/13 拟人记账): 台账已办结话题的 RAG 历史示例不再给 LLM 当教材。
///   9/11 实锤: "咱打字说下装架子的地址时间型号呗" 连续 3 轮被检索进 few-shot,
///   "学语气"变成复读机燃料。账本说这事完了, 旧话术就不许再翻出来。
fn filter_rag_against_ledger(
    items: Vec<HistoryItem>,
    ledger: &[crate::profile::LedgerEntry],
) -> Vec<HistoryItem> {
    let closed: Vec<&String> = ledger
        .iter()
        .filter(|e| e.is_closed())
        .map(|e| &e.topic)
        .collect();
    if closed.is_empty() {
        return items;
    }
    let before = items.len();
    let kept: Vec<HistoryItem> = items
        .into_iter()
        .filter(|it| {
            !closed
                .iter()
                .any(|t| crate::profile::topic_matches_text(t, &it.bot_reply))
        })
        .collect();
    if kept.len() != before {
        crate::runtime_log::warn(&format!(
            "[pipeline] 滤旧账: 台账已办结话题命中, RAG 示例 {} → {} 条",
            before,
            kept.len()
        ));
    }
    kept
}

/// 客户重新接话 → 冷却解除 (9/13 拟人记账): 用户文本命中冷却中的条目就清掉冷却。
///   返回是否有解除发生 (调用方据此重取 profile)。
fn lift_cooldown_if_customer_rementions(chat_id_key: &str, user_text: &str) -> bool {
    if user_text.trim().is_empty() {
        return false;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let profile = crate::profile::profile_get(chat_id_key);
    let cooling: Vec<String> = profile
        .ledger
        .iter()
        .filter(|e| e.in_cooldown(now))
        .map(|e| e.topic.clone())
        .collect();
    let mut lifted = false;
    for topic in cooling {
        if crate::profile::topic_matches_text(&topic, user_text) {
            crate::profile::ledger_set_cooldown(chat_id_key, &topic, 0);
            crate::runtime_log::warn(&format!(
                "[pipeline] 冷却解除: 对方重新提起了 '{}', 恢复正常跟进",
                topic
            ));
            lifted = true;
        }
    }
    lifted
}

/// 出口闸 (9/13 拟人记账最后一道, 老板"彻底根治"令): 台账已办结的话题,
///   客户本轮没提 → 回复里就不许出现。分句级剥除, 零 LLM 调用, 确定性 —
///   context 旧话术/RAG 残留/LLM 顺嘴, 无论燃料线从哪来, 出不了这道闸。
///   拟人原型: 账本划掉的事, 话到嘴边咽得住。客户自己提起 → 放行 (正常接话)。
///   v5.8.8 (9/13 审计 P2): 放宽为 pub(crate) —— watcher 的"改写后再净化"也要用它
///   (回声闸/复读闸会改写即将发出的文本, 改写结果此前不过任何闸)。
pub(crate) fn gate_closed_topics_on_exit(
    reply: &str,
    user_text: &str,
    closed_topics: &[String],
) -> (String, bool) {
    if closed_topics.is_empty() || reply.is_empty() {
        return (reply.to_string(), false);
    }
    let mut out = reply.to_string();
    let mut gated = false;
    for topic in closed_topics {
        // 客户本轮在说这事 → 放行, 正常接话 (闸只堵"主动提", 不堵"回应")
        if crate::profile::topic_matches_text(topic, user_text) {
            continue;
        }
        let after = crate::profile::strip_topic_clauses(&out, topic);
        if after != out {
            gated = true;
            out = after;
        }
    }
    if gated {
        if out.trim().is_empty() {
            // 整条都在说已办结话题 → 换中性接话, 绝不失语 (A9 铁令)
            out = crate::ai::rot_pick(&["哈哈 是吧", "嗯嗯 是呢", "好嘞", "对的对的"]).to_string();
        }
        crate::runtime_log::warn(&format!(
            "[pipeline] 出口闸: 已办结话题在客户未提时出现, 分句剥除 → '{}'",
            out
        ));
    }
    (out, gated)
}

/// 事不过三 (9/13 拟人记账): 进行中事项, 最近 3 条自己的回复全在提且本轮还在提
///   → 客户一直没接这个话, 冷却 2 小时先放下 (到点自动恢复跟进)。
///   判定 = 纯字符串计数 (context assistant 消息 + topic 2-gram), 零 LLM 调用;
///   客户哪天重新提起, 状态自然翻新, 冷却被覆盖解除。
fn maybe_trip_followup_gate(chat_id_key: &str, reply_text: &str) {
    const FOLLOWUP_COOLDOWN_SECS: i64 = 2 * 3600;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let profile = crate::profile::profile_get(chat_id_key);
    let active: Vec<String> = profile
        .ledger
        .iter()
        .filter(|e| !e.is_closed() && !e.in_cooldown(now))
        .map(|e| e.topic.clone())
        .collect();
    if active.is_empty() {
        return;
    }
    // 正常路径 context 由 ai.rs 在步骤 4 写入, 这里已含本轮 assistant 回复
    let mine: Vec<String> = crate::context::CONTEXT
        .get(chat_id_key)
        .iter()
        .rev()
        .filter(|m| m.role == "assistant")
        .take(3)
        .map(|m| m.content.clone())
        .collect();
    if mine.len() < 3 {
        return;
    }
    for topic in active {
        let streak = mine
            .iter()
            .all(|m| crate::profile::topic_matches_text(&topic, m));
        let this_round = crate::profile::topic_matches_text(&topic, reply_text);
        if streak && this_round {
            crate::profile::ledger_set_cooldown(
                chat_id_key,
                &topic,
                now + FOLLOWUP_COOLDOWN_SECS,
            );
            crate::runtime_log::warn(&format!(
                "[pipeline] 事不过三: '{}' 连追 3 轮对方没接 → 冷却 2 小时先放下",
                topic
            ));
        }
    }
}

/// KB 命中原因名 (用于 reason 输出)
fn kb_reason_name(ctx: &KbContext) -> String {
    match ctx.top_match.as_ref() {
        Some(m) => match m.reason {
            crate::kb_matcher::KbMatchReason::KeywordHit => "关键词".to_string(),
            crate::kb_matcher::KbMatchReason::ExactMatch => "精确".to_string(),
            crate::kb_matcher::KbMatchReason::FuzzyMatch => "模糊".to_string(),
            crate::kb_matcher::KbMatchReason::CoverageMatch => "覆盖度".to_string(),
            crate::kb_matcher::KbMatchReason::EmbeddingHit => "语义".to_string(),
        },
        None => "无".to_string(),
    }
}

/// 2026-11-28 安全加固：双保险授权阻断判定，同时拦截 limits 到期与 auth 离线超宽限/未激活，
/// 彻底封死离线白嫖本地 KB 直答或自动发送的通道。
pub(crate) fn should_block_for_license(limits_why: Option<String>, auth_active: bool) -> Option<String> {
    if let Some(why) = limits_why {
        return Some(why);
    }
    if !auth_active {
        return Some("套餐未激活或离线已超 24 小时宽限期".to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decide_empty_text_is_not_usable_falls_to_local() {
        // 终审 9/22: 云端 success+空文本必须视同失败 (100% 必回), 空白串也算空
        assert!(!decide_reply_usable(""));
        assert!(!decide_reply_usable("   \n "));
        assert!(decide_reply_usable("在的"));
        assert!(decide_reply_usable("好嘞 这就发您\n[SEND_FILE:uploads/产品报价单.txt]"));
    }

    // 2026-12-03: 出口去 AI 腔 — 分号/行首客服套词剥除, 正常话一个字不动
    #[test]
    fn strip_ai_flavor_removes_report_style() {
        // 中文分号 → 空格 (真人微信不打分号)
        assert_eq!(strip_ai_flavor("早九晚六双休；加班有加班费"), "早九晚六双休 加班有加班费");
        // 行首客服套词剥除
        assert_eq!(strip_ai_flavor("好的呢，我这就给你看"), "我这就给你看");
        assert_eq!(strip_ai_flavor("关于您咨询的问题，价格是68"), "价格是68");
        assert_eq!(strip_ai_flavor("这边帮您查一下"), "帮您查一下");
        assert_eq!(strip_ai_flavor("这边看下仓库"), "看下仓库");
        // 句中正常用词不许误伤
        assert_eq!(strip_ai_flavor("这样没问题 你放心"), "这样没问题 你放心");
        assert_eq!(strip_ai_flavor("我这边忙完就回你"), "我这边忙完就回你");
        // 连续空格收口 + 空行保留
        assert_eq!(strip_ai_flavor("行   那就这样\n\n明早发你"), "行 那就这样\n\n明早发你");
        // 价格/标记不受影响
        assert_eq!(strip_ai_flavor("¥68/月 2,000条"), "¥68/月 2,000条");
        assert_eq!(strip_ai_flavor("好嘞 这就发你\n[SEND_FILE:a/b.txt]"), "好嘞 这就发你\n[SEND_FILE:a/b.txt]");
        // 12-03 形状闸配套: "回复：" 行首标签剥除留正文
        assert_eq!(strip_ai_flavor("回复：好嘞 这就发你"), "好嘞 这就发你");
        assert_eq!(strip_ai_flavor("回复:在的"), "在的");
        // 句中"回复"不动 (只剥行首标签)
        assert_eq!(strip_ai_flavor("回头回复你"), "回头回复你");
    }

    // 2026-12-03 形状闸 (参考叮当 shape_guard): 规划段/复述提示词整行丢弃, 正常回复一字不动
    #[test]
    fn strip_scaffold_lines_drops_leak_keeps_content() {
        // 叮当 10/11 实锤形态: 规划段+复述+答案混发 → 标记行删、答案留
        assert_eq!(
            strip_scaffold_lines("这是充气压力问题\n字数限制2-30字，直接答：\n打气筒就能解决"),
            "这是充气压力问题\n打气筒就能解决"
        );
        // "回复如下" 整行含标记 → 整行删 (内容由空回复兜底接住, 绝不把标签发给客户)
        assert_eq!(strip_scaffold_lines("回复如下：价格68"), "");
        assert_eq!(strip_scaffold_lines("回复如下：\n价格68"), "价格68");
        // 知识库参考头回显 (12-03 污染事故同源) 整行丢
        assert_eq!(strip_scaffold_lines("知识库参考:\n1. Q: 价格"), "1. Q: 价格");
        // 作为客服 自述行丢
        assert_eq!(strip_scaffold_lines("作为客服我建议尽快下单"), "");
        // 正常回复一字不动; "直接答应"不带冒号不误伤 (钉死防误伤判据)
        assert_eq!(strip_scaffold_lines("好嘞 这就发你\n[SEND_FILE:a/b.txt]"), "好嘞 这就发你\n[SEND_FILE:a/b.txt]");
        assert_eq!(strip_scaffold_lines("稍等 我确认下再回你"), "稍等 我确认下再回你");
        assert_eq!(strip_scaffold_lines("你直接答应他不就行了"), "你直接答应他不就行了");
    }

    // v5.9.28 (老板 9/24 P0): 微信系统提示不许当客户消息回复。
    //   两侧都要钉死: 真系统条必须拦; 真客户消息(尤其带 [配图] 的)一条都不许误拦。
    #[test]
    fn system_notice_is_blocked_real_messages_are_not() {
        // ——— 必须拦: 真机复现的两条 + 同类系统条 ———
        // #1807 [老婆] 实测: 回了"咋取消了？…" → 对方回"你傻吧"
        assert!(is_wechat_system_notice("对方已取消"));
        // #676 [王某] 实测: 回了"收到 这绿色V图标就是微客AI助手"
        assert!(is_wechat_system_notice("通话时长10:48"));
        assert!(is_wechat_system_notice("通话时长 1:23"));
        assert!(is_wechat_system_notice("对方已挂断"));
        assert!(is_wechat_system_notice("对方忙"));
        assert!(is_wechat_system_notice("拒接"));
        assert!(is_wechat_system_notice("\"王某\"撤回了一条消息"));
        assert!(is_wechat_system_notice("\"小王\"拍了拍我的头像"));
        assert!(is_wechat_system_notice("我开启了朋友验证"));
        assert!(is_wechat_system_notice("请收款"));
        // OCR 读到语音转文字按钮文字 (真机教材里出现过 "转文字”4"")
        assert!(is_wechat_system_notice("转文字”4\""));
        assert!(is_wechat_system_notice(" 对方已取消 "));  // 前后空白也要拦

        // ——— 绝不能拦: 真实客户消息 ———
        // 57 条真机 `[配图]` 类必须放行 (这是本函数与 textbook_junk_hit 分家的原因)
        assert!(!is_wechat_system_notice("下来接我\n[配图]"));
        assert!(!is_wechat_system_notice("带钥匙，要给电瓶车充电\n[配图]"));
        assert!(!is_wechat_system_notice("[图片消息]"));
        assert!(!is_wechat_system_notice("[图片消息] 最新一条是对方发来的5秒语音消息"));
        assert!(!is_wechat_system_notice("[文件] 产品报价单.txt"));
        assert!(!is_wechat_system_notice("这个，巧克力的\n[配图]"));
        // 客户话里带"撤回"字样 ≠ 系统条 (裸包含会误伤, 所以要求"撤回了一条消息")
        assert!(!is_wechat_system_notice("你刚撤回了啥"));
        assert!(!is_wechat_system_notice("我撤回了一个报价，重发你"));
        // 客户正常问时间/问通话, 别误判
        assert!(!is_wechat_system_notice("几点了还吃饭"));
        assert!(!is_wechat_system_notice("刚才那个电话没接到吗"));
        assert!(!is_wechat_system_notice("晚上吃什么？"));
        assert!(!is_wechat_system_notice("在吗"));
        // 空串交给上游 0.1 空文本守卫, 这里不重复判
        assert!(!is_wechat_system_notice(""));
        assert!(!is_wechat_system_notice("   "));
        // 超长文本直接放行 (系统条都很短; 长文本是客户在说话, 宁可放行不可误拦)
        assert!(!is_wechat_system_notice(
            "对方已取消你说这事儿闹的我们本来都约好了明天上午九点见面结果他临时有事就取消了我这边还得重新安排时间"
        ));
    }

    fn temp_history() -> HistoryStore {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "pipeline_test_{}.db",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        HistoryStore::new(p).unwrap()
    }

    fn ledger_item(topic: &str, status: &str) -> crate::profile::LedgerEntry {
        crate::profile::LedgerEntry {
            topic: topic.to_string(),
            status: status.to_string(),
            note: String::new(),
            updated_at: 0,
            cooldown_until: 0,
        }
    }

    // v5.9.24b: 记忆时间标记 (点评采纳"防旧价格被当新事实") — 三档粒度 + 坏输入回空
    #[test]
    fn ago_label_buckets_and_guards() {
        use chrono::{TimeDelta, Utc};
        let mk = |secs_ago: i64| (Utc::now() - TimeDelta::try_seconds(secs_ago).unwrap()).to_rfc3339();
        assert_eq!(ago_label(&mk(10)), "刚刚");
        assert_eq!(ago_label(&mk(120)), "2分钟前");
        assert_eq!(ago_label(&mk(7200)), "2小时前");
        assert_eq!(ago_label(&mk(172800)), "2天前");
        // 非法/空时间串 → 回空 (调用方省略标记, 宁缺勿错)
        assert_eq!(ago_label(""), "");
        assert_eq!(ago_label("not-a-timestamp"), "");
    }

    /// 9/13 滤旧账: 已办结话题的旧话术 (2-gram 命中) 必须被剔出 few-shot
    #[test]
    fn filter_rag_drops_closed_topic_replies() {
        let rag = vec![
            HistoryItem {
                id: 1,
                user_msg: "[图片消息]".to_string(),
                bot_reply: "咱还是打字说下装架子的地址时间和型号呗".to_string(),
                source: "auto".to_string(),
                created_at: "2026-09-11T15:07:00Z".to_string(),
            },
            HistoryItem {
                id: 2,
                user_msg: "发货时间?".to_string(),
                bot_reply: "3天内发".to_string(),
                source: "auto".to_string(),
                created_at: "2026-09-11T16:00:00Z".to_string(),
            },
        ];
        let ledger = vec![ledger_item("架子安装", crate::profile::LEDGER_DONE)];
        let kept = filter_rag_against_ledger(rag, &ledger);
        assert_eq!(kept.len(), 1, "已办结话题的旧话术应被滤掉");
        assert_eq!(kept[0].bot_reply, "3天内发");
        // 话题还在"进行中" → 不过滤 (进行中可以跟进)
        let active_ledger = vec![ledger_item("架子安装", crate::profile::LEDGER_ACTIVE)];
        let rag2 = vec![HistoryItem {
            id: 1,
            user_msg: "[图片消息]".to_string(),
            bot_reply: "咱还是打字说下装架子的地址时间和型号呗".to_string(),
            source: "auto".to_string(),
            created_at: "2026-09-11T15:07:00Z".to_string(),
        }];
        assert_eq!(filter_rag_against_ledger(rag2, &active_ledger).len(), 1);
        // 空账本 → 原样透传
        assert_eq!(filter_rag_against_ledger(Vec::new(), &[]).len(), 0);
    }

    /// 9/13 事不过三: 连追 3 轮客户没接 → 冷却生效; 客户没接话轮次不足 → 不触发
    #[test]
    fn followup_gate_trips_after_three_unanswered_pushes() {
        let cid = "gate-test-chat";
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        crate::profile::ledger_upsert(
            cid,
            ledger_item("装监控", crate::profile::LEDGER_ACTIVE),
        );
        crate::context::CONTEXT.clear(cid);
        let push = |t: &str| {
            crate::context::CONTEXT.push(
                cid,
                crate::context::ChatMessage {
                    role: "assistant".to_string(),
                    content: t.to_string(),
                },
            )
        };
        push("装监控可以联系我哈");
        push("要装监控的话发我个地址呗");
        push("监控的事儿您考虑得怎么样啦");
        // 2 条历史 + 本轮 (函数从 context 尾部取 3 条 assistant) — 此处已有 3 条 → 再触发即 4 条中取尾 3, 全命中
        maybe_trip_followup_gate(cid, "装监控记得发地址哈");
        let p = crate::profile::profile_get(cid);
        let e = p.ledger.iter().find(|e| e.topic == "装监控").unwrap();
        assert!(
            e.in_cooldown(now),
            "连追 3 轮 + 本轮还在追 → 应进入冷却"
        );
        crate::context::CONTEXT.clear(cid);
        let _ = crate::profile::profile_delete(cid);
    }

    /// 客户中途正常接话 (assistant 回复不再含话题) → 不触发冷却
    #[test]
    fn followup_gate_respects_customer_engagement() {        let cid = "gate-test-chat-2";
        crate::profile::ledger_upsert(
            cid,
            ledger_item("装监控", crate::profile::LEDGER_ACTIVE),
        );
        crate::context::CONTEXT.clear(cid);
        let push = |role: &str, t: &str| {
            crate::context::CONTEXT.push(
                cid,
                crate::context::ChatMessage {
                    role: role.to_string(),
                    content: t.to_string(),
                },
            )
        };
        push("assistant", "装监控可以联系我哈");
        push("assistant", "好的 那您忙");
        push("assistant", "装监控随时找我");
        maybe_trip_followup_gate(cid, "装监控记得发地址哈");
        let p = crate::profile::profile_get(cid);
        let e = p.ledger.iter().find(|e| e.topic == "装监控").unwrap();
        assert_eq!(e.cooldown_until, 0, "中间有轮没提话题 (客户在聊别的) → 不触发");
        crate::context::CONTEXT.clear(cid);
        let _ = crate::profile::profile_delete(cid);
    }

    /// 9/13 老板拍板修正: 冷却中的事客户自己重新提起 → 冷却立即解除
    #[test]
    fn customer_remention_lifts_cooldown() {
        let cid = "gate-test-chat-3";
        crate::profile::ledger_upsert(
            cid,
            ledger_item("装监控", crate::profile::LEDGER_ACTIVE),
        );
        crate::profile::ledger_set_cooldown(cid, "装监控", i64::MAX);
        // 客户没提 → 维持冷却
        assert!(!lift_cooldown_if_customer_rementions(cid, "今天天气不错哈"));
        assert!(
            crate::profile::profile_get(cid).ledger[0].in_cooldown(0),
            "无关消息不得解除冷却"
        );
        // 客户重新提起 → 立即解除
        assert!(lift_cooldown_if_customer_rementions(cid, "那个监控我还是想装一下"));
        let e = &crate::profile::profile_get(cid).ledger[0];
        assert_eq!(e.cooldown_until, 0, "对方都开口了, 冷却必须解除");
        let _ = crate::profile::profile_delete(cid);
    }

    /// 9/13 出口闸 (真机实锤场景): 客户没提已办结话题, LLM 顺嘴复用旧话 → 分句剥除
    #[test]
    fn exit_gate_strips_closed_topic_when_customer_silent() {
        let closed = vec!["装架子".to_string()];
        // 01:48 真机原话: 客户发图"中国人能飞", bot 复用了 context 里客户的旧话
        let (out, gated) = gate_closed_topics_on_exit(
            "哈哈这图太逗了 咱就是问问装架子的事呗 [呲牙]",
            "中国人能飞 [配图]",
            &closed,
        );
        assert!(gated);
        assert_eq!(out, "哈哈这图太逗了 [呲牙]", "含话题分句应被剥掉, 其余保留");
        // 词序变体 ("架子装好了啊") 也要接得住
        let (out2, gated2) = gate_closed_topics_on_exit(
            "架子装好了啊 那地址发我一下",
            "中国人能飞 [配图]",
            &closed,
        );
        assert!(gated2);
        assert_eq!(out2, "那地址发我一下");
    }

    /// 客户本轮自己提起话题 → 放行 (闸只堵主动提, 不堵回应)
    #[test]
    fn exit_gate_passes_when_customer_mentions_topic() {
        let closed = vec!["装架子".to_string()];
        let reply = "架子装好了就行 有问题随时找我哈";
        let (out, gated) = gate_closed_topics_on_exit(reply, "架子用着怎么样", &closed);
        assert!(!gated);
        assert_eq!(out, reply);
    }

    /// 整条回复都在说已办结话题 → 中性接话顶上 (A9 铁令: 绝不失语)
    #[test]
    fn exit_gate_full_hit_falls_back_to_neutral() {
        let closed = vec!["装架子".to_string()];
        let (out, gated) = gate_closed_topics_on_exit(
            "咱就是问问装架子的事呗",
            "早上好",
            &closed,
        );
        assert!(gated);
        assert!(!out.trim().is_empty());
        assert!(!crate::profile::topic_matches_text("装架子", &out), "中性句不得再含话题");
    }

    /// 空账本 / 本轮刚办结立即生效
    #[test]
    fn exit_gate_empty_ledger_noop_and_fresh_entry_counts() {
        let (out, gated) = gate_closed_topics_on_exit("好的哈", "早上好", &[]);
        assert!(!gated && out == "好的哈");
        let fresh = vec!["修水管".to_string()]; // 步骤5.0 刚剥出的本轮办结条目
        let (out2, gated2) = gate_closed_topics_on_exit(
            "辛苦啦 修水管这种事找师傅快一些",
            "哈哈晚上吃了吗",
            &fresh,
        );
        assert!(gated2);
        assert_eq!(out2, "辛苦啦");
    }

    #[test]
    fn test_empty_whitelist_most_strict() {
        // 空名单 → 最严模式 (v2.2.2 老板拍板), 全 skip
        let h = temp_history();
        let mut p = ReplyPipeline::new(h, vec![]);
        let r = p.process("张女士", "你好", None);
        assert_eq!(r.action, "skip");
        assert!(r.reason.contains("empty"));
    }

    #[test]
    fn test_not_in_whitelist_skip() {
        let h = temp_history();
        let list = vec![AutoReplyEntry { name: "张女士".into(), persona: "温柔".into() }];
        let mut p = ReplyPipeline::new(h, list);
        let r = p.process("张三", "你好", None);
        assert_eq!(r.action, "skip");
    }

    /// v5.8.4 (老板 9/12 "锁的问题一并解决"): 白名单惰性同步的两条契约
    ///   ① 代际没变 → 不覆盖构造时注入的名单 (单测/嵌入式用法不会被全局状态污染)
    ///   ② 代际变了 (界面保存名单 = 写盘 + 刷新模块) → 下一轮读到新名单
    ///      —— 这正是"保存方不必再抢 PIPELINE 锁"的根据: 生效点在回复轮自己这一步。
    #[test]
    fn whitelist_sync_is_lazy_and_picks_up_generation() {
        // ① 代际未变: 注入的空名单保持不动 (空名单 = 最严模式, 全 skip)
        let h = temp_history();
        let mut p = ReplyPipeline::new(h, vec![]);
        p.sync_whitelist_if_stale();
        let r = p.process("张女士", "你好", None);
        assert_eq!(r.action, "skip");
        assert!(
            r.reason.contains("empty"),
            "代际未变时不该覆盖注入的名单, 实际 reason={}",
            r.reason
        );

        // ② 模拟"用户在界面点了保存": 写盘 + 刷新模块级 WHITELIST (代际 +1), 全程不碰 PIPELINE
        let dir = std::env::temp_dir().join(format!("wl-gen-probe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("whitelist.json");
        std::fs::write(&f, r#"{"auto_reply":[{"name":"张女士","persona":""}]}"#).unwrap();
        crate::whitelist::wl_load(f.to_string_lossy().as_ref()).expect("wl_load");

        // ③ 下一轮惰性同步 → 读到 1 条 → 李女士放行 (不再因白名单 skip)
        p.sync_whitelist_if_stale();
        let r2 = p.process("张女士", "你好", None);
        assert_ne!(r2.action, "skip", "代际变化后应读到新名单, 实际 reason={}", r2.reason);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn whitelist_blocks_decision_matrix() {
        // v5.7.5 2-B 白名单闸语义 (纯函数决策矩阵, 不依赖全局/网络):
        //   严格模式开 (默认): 名单外拦下, 名单内放行
        assert!(whitelist_blocks(true, false), "严格开+名单外 → 拦");
        assert!(!whitelist_blocks(true, true), "严格开+名单内 → 放行");
        //   严格模式关 (全部回复): 名单外也放行
        assert!(!whitelist_blocks(false, false), "严格关(全部回复) → 名单外放行");
        assert!(!whitelist_blocks(false, true), "严格关+名单内 → 放行");
    }

    #[test]
    fn test_in_whitelist_passes() {
        let h = temp_history();
        let list = vec![AutoReplyEntry { name: "张女士".into(), persona: "温柔".into() }];
        let mut p = ReplyPipeline::new(h, list);
        // 在名单 → 不 skip; 走 KB (无匹配) → RAG (空) → LLM (mock fallback)
        let r = p.process("张女士", "你好呀", None);
        assert_ne!(r.action, "skip");
        // LLM 失败 → mock reply
        assert!(r.reply.is_some());
    }

    #[test]
    fn test_kb_direct_hit() {
        // 关键词命中 (score>=0.85) → 直接用 KB 答案
        let h = temp_history();
        let list = vec![AutoReplyEntry { name: "张女士".into(), persona: "".into() }];
        let _p = ReplyPipeline::new(h, list);
        // 直接调内部 KB 匹配逻辑验证 (不依赖真实数据)
        let entries = vec![KbEntry {
            id: 1,
            question: "价格".into(),
            answer: "99元".into(),
            keywords: "价格,多少钱".into(),
            hit_count: 0,
            ref_text: String::new(),
            stamped: false,
            kb_source_ref: String::new(),
            scope: "shared".to_string(),
        }];
        let matches = KbMatcher::search(&entries, "多少钱", 3);
        assert!(!matches.is_empty());
        let ctx = KbContextBuilder::build(matches);
        // A10(老板 9/2 14:42): 高分命中也不再直出, 走 InPrompt 拼 prompt 喂 LLM
        assert_eq!(ctx.mode, KbMode::InPrompt);
        assert!(ctx.has_prompt_context());
        let block = ctx.prompt_block.unwrap();
        assert!(block.contains("99元"));
    }

    #[test]
    fn test_truncate_300() {
        let long = "长".repeat(500);
        let t = truncate_chars(&long, 300);
        assert_eq!(t.chars().count(), 300);
    }

    #[test]
    fn test_dead_loop_detection() {
        let h = temp_history();
        let list = vec![AutoReplyEntry { name: "张女士".into(), persona: "".into() }];
        let mut p = ReplyPipeline::new(h, list);
        // 模拟 10 条相同回复
        for _ in 0..DEAD_LOOP_WINDOW {
            p.recent_replies.push("相同回复".to_string());
        }
        assert!(p.detect_dead_loop());
    }

    #[test]
    fn test_strip_sticker_marker() {
        // 末行标记 → 剥离 + 取名
        let (clean, name) = strip_sticker_marker("哈哈 太逗了\n[表情]可爱猫猫.gif");
        assert_eq!(clean, "哈哈 太逗了");
        assert_eq!(name.as_deref(), Some("可爱猫猫.gif"));
        // 无标记原样返回
        let (clean2, none) = strip_sticker_marker("普通回复");
        assert_eq!(clean2, "普通回复");
        assert!(none.is_none());
        // 多个标记行全部剥掉, 取第一个
        let (clean3, name3) = strip_sticker_marker("a\n[表情]x.png\n[表情]y.png");
        assert_eq!(clean3, "a");
        assert_eq!(name3.as_deref(), Some("x.png"));
    }

    // 9/10 真机事故回归: LLM 把标记写在**行内** → 客户收到文字气泡 "[表情]微笑招手猫.png"
    //   (history.db: BOT "哈哈 过奖了 有啥想了解的随时说 [表情]微笑招手猫.png")。
    //   这条守住的是"内部标记绝不穿帮" — 任何位置出现都必须剥干净。
    #[test]
    fn test_strip_sticker_marker_inline_never_leaks() {
        let (clean, name) = strip_sticker_marker("哈哈 过奖了 有啥想了解的随时说 [表情]微笑招手猫.png");
        assert_eq!(clean, "哈哈 过奖了 有啥想了解的随时说");
        assert_eq!(name.as_deref(), Some("微笑招手猫.png"));
        assert!(!clean.contains("[表情]"), "标记必须剥干净: {:?}", clean);
        assert!(!clean.contains(".png"), "文件名不能留在正文: {:?}", clean);
        // 行内 + 行尾标记混合
        let (clean2, name2) = strip_sticker_marker("正文一句 [表情]a.gif\n第二句 [表情]b.png");
        assert_eq!(clean2, "正文一句\n第二句");
        assert_eq!(name2.as_deref(), Some("a.gif"), "取第一个");
        assert!(!clean2.contains("[表情]") && !clean2.contains(".gif"));
        // 标记后面没名字 → 只剥标记, 不吞正文
        let (clean3, name3) = strip_sticker_marker("说完了 [表情]");
        assert_eq!(clean3, "说完了");
        assert!(name3.is_none());
    }

    #[test]
    fn test_history_save_and_rag() {
        let h = temp_history();
        h.save("测试会话", "发货时间", "3天内", "auto").unwrap();
        let items = h.search_similar("发货", 5).unwrap();
        assert!(!items.is_empty());
        assert_eq!(items[0].bot_reply, "3天内");
    }

    #[test]
    fn license_block_prevents_offline_kb_free_ride() {
        assert!(should_block_for_license(Some("已到期".into()), true).is_some());
        assert!(should_block_for_license(None, false).is_some());
        assert!(should_block_for_license(None, true).is_none());
    }
}
