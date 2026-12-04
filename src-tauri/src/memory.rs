// 跨天记忆引擎 (12-04 老板令「必须有跨天记忆。微信生态是熟人生态, 一个会话可能长达
//   1 个月断断续续」) — 按人脑分层, 不做逐字回放:
//   L0 逐字窗口   context.rs 最近 20 轮 (本轮由 10→20)
//   L1 情景记忆   本模块: 窗口溢出的对话按批 LLM 压缩成带日期要点, append-only 沉淀,
//                 超 20 条自动粗化最老 10 条 (记 gist 不记原话, 永不丢)
//   L2 人设画像   profile.ai_profile (9/20 老板拍板"手动挡", 机器绝不写 — 本模块不碰)
//   L3 事项台账   ledger (⟦记⟧ 实时入账; 本模块总结时顺手兜底核对, 与画像草稿同款)
//   重逢协议      距上次回复 ≥24h → 提示词注入"N 天没聊 + 上次聊到 X + 没办完 Y",
//                 AI 像老朋友一样接旧话头, 绝不重复自我介绍/开场白
// 成本: 每 ~8 轮一次后台小调用 (~200 token, 不计客户额度, 与画像草稿同款先例);
//       注入块封顶 6 条要点 ≈ 300 字, 全在 user 段尾部 (A30: system 会话内恒定)。
use crate::profile::{EpisodicEntry, LedgerEntry, Profile};

/// 攒够多少**新轮** (source='auto' 完整问答行) 才值得跑一次压缩
pub const MEMORY_ROUNDS_TRIGGER: i64 = 8;
/// 两次压缩任务最小间隔 (防重试风暴; 真正的幂等闸是 last_episodic_seq 游标)
pub const MEMORY_MIN_INTERVAL_SECS: i64 = 30 * 60;
/// 情景条目上限: 超过就把最老 MERGE_COUNT 条粗化合并
pub const EPISODIC_MAX_ENTRIES: usize = 20;
pub const EPISODIC_MERGE_COUNT: usize = 10;
/// 每条要点字数上限 (LLM 输出再截一道, 防跑飞)
pub const EPISODIC_TEXT_CAP: usize = 60;
/// 提示词最多注入最近几条情景 (旧→新)
pub const EPISODIC_INJECT_MAX: usize = 6;
/// 重逢判定: 距上次我方回复超过 24h
pub const REUNION_GAP_SECS: i64 = 24 * 3600;

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn today_cn() -> String {
    chrono::Local::now().format("%m-%d").to_string()
}

// ── 纯函数 (单测覆盖) ──

/// 任务闸: 新轮数够 + 距上次运行够久
pub fn should_run_job(new_rounds: i64, last_run: i64, now: i64) -> bool {
    if new_rounds < MEMORY_ROUNDS_TRIGGER {
        return false;
    }
    if last_run > 0 && now.saturating_sub(last_run) < MEMORY_MIN_INTERVAL_SECS {
        return false;
    }
    true
}

/// 解析压缩 LLM 输出: 非标记行 → 情景要点; ⟦记⟧行 → 台账兜底 (与画像草稿同款剥离逻辑)。
/// 两遍法: 台账兜底**全量扫描**, 与要点 3 条上限解耦 — 否则要点先攒满 3 条 break,
/// 排在后面的 ⟦记⟧ 行永远入不了账 (12-04 回归实锤)。
pub fn parse_memory_reply(reply: &str, date: &str) -> (Vec<EpisodicEntry>, Option<LedgerEntry>) {
    let mut ledger = None;
    for line in reply.lines() {
        let line = line.trim();
        if line.contains(crate::profile::LEDGER_MARK) {
            // 复用台账剥离解析 (宽松, 解析失败不入账)
            let (_, entry) = crate::profile::extract_ledger_line(line);
            if entry.is_some() {
                ledger = entry;
            }
        }
    }
    let mut entries = Vec::new();
    for line in reply.lines() {
        if entries.len() >= 3 {
            break; // 一次最多沉淀 3 条, 防跑飞
        }
        let line = line.trim();
        if line.is_empty() || line.contains(crate::profile::LEDGER_MARK) {
            continue;
        }
        // 去掉常见序号前缀 ("1. " / "1、" / "- ")
        let body = line
            .trim_start_matches(['-', '•', ' '])
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start_matches(['.', '、', ' '])
            .trim();
        if body.is_empty() {
            continue;
        }
        let text: String = body.chars().take(EPISODIC_TEXT_CAP).collect();
        entries.push(EpisodicEntry {
            date: date.to_string(),
            text: text.to_string(),
            created_at: now_unix(),
        });
    }
    (entries, ledger)
}

/// 超限判定: 返回本次应合并的最老条数 (None = 不用合并)
pub fn merge_take(len: usize) -> Option<usize> {
    if len > EPISODIC_MAX_ENTRIES {
        Some(EPISODIC_MERGE_COUNT.min(len))
    } else {
        None
    }
}

/// 重逢判词 (gap 秒 → 人话); 未达重逢阈值返回 None
pub fn reunion_line(gap_secs: i64) -> Option<String> {
    if gap_secs < REUNION_GAP_SECS {
        return None;
    }
    let days = gap_secs / 86400;
    if days <= 1 {
        Some("你们昨天聊过之后隔了一夜才又联系, 自然接上昨晚的话头就行, 别重新自我介绍".to_string())
    } else {
        Some(format!(
            "你们已经 {} 天没聊了: 像老朋友一样先自然地接上一句近况, 别重复开场白/自我介绍",
            days
        ))
    }
}

// ── 提示词注入块 (每轮同步组装, 纯本地零 LLM) ──

/// 组装记忆块: 情景要点 + 重逢判词 + 手头未办完的事。
///   无任何内容 → None (一个字都不注入, 省 token)。
pub fn memory_block_for_prompt(chat_title: &str, target: crate::target::Target) -> Option<String> {
    let chat_id = crate::target::chat_id_for(target, chat_title);
    let profile: Profile = crate::profile::profile_get(&chat_id);
    let now = now_unix();
    let last_reply = crate::history_store::HISTORY
        .last_bot_reply_unix(chat_title, target.key());
    let gap = last_reply.map(|t| now.saturating_sub(t)).unwrap_or(0);

    let mut lines: Vec<String> = Vec::new();
    // 1) 重逢判词 (最优先 — 这决定这一轮的语气)
    if let Some(r) = reunion_line(gap) {
        lines.push(r);
    }
    // 2) 情景要点 (最老 → 最新, 封顶 6 条)
    let start = profile.episodic.len().saturating_sub(EPISODIC_INJECT_MAX);
    for e in profile.episodic.iter().skip(start) {
        let text: String = e.text.chars().take(EPISODIC_TEXT_CAP).collect();
        lines.push(format!("- {} {}", e.date, text));
    }
    // 3) 手头的事 (进行中且未过期未冷却 — 台账注入本就带这些闸, 这里只取文案)
    let active: Vec<String> = profile
        .ledger
        .iter()
        .filter(|e| !e.is_closed() && !crate::profile::is_ledger_stale(e, now) && !e.in_cooldown(now))
        .take(2)
        .map(|e| {
            if e.note.is_empty() {
                format!("- 他手头还有件事: {} (进行中), 时机合适可以跟进一句", e.topic)
            } else {
                format!(
                    "- 他手头还有件事: {} (进行中, 他说过「{}」), 时机合适可以跟进一句",
                    e.topic,
                    e.note.chars().take(30).collect::<String>()
                )
            }
        })
        .collect();
    lines.extend(active);

    if lines.is_empty() {
        return None;
    }
    let mut block = String::from("\n## 你和这位客户的长期记忆 (跨天)\n");
    block.push_str(&lines.join("\n"));
    Some(block)
}

// ── 后台压缩任务 ──

/// 回复发送成功后的异步钩子 (不阻塞轮次)。内部自闸, 未达条件 = 零开销返回。
pub fn maybe_run_memory_job(chat_title: String, target: crate::target::Target) {
    if chat_title.trim().is_empty() {
        return;
    }
    std::thread::Builder::new()
        .name("memory-job".into())
        .spawn(move || run_memory_job(&chat_title, target))
        .map_err(|e| crate::runtime_log::warn(&format!("[memory] 任务线程启动失败: {}", e)))
        .ok();
}

fn run_memory_job(chat_title: &str, target: crate::target::Target) {
    let chat_id = crate::target::chat_id_for(target, chat_title);
    let profile = crate::profile::profile_get(&chat_id);
    let now = now_unix();
    if !should_run_job(
        {
            let (n, _) = crate::history_store::HISTORY
                .memory_rounds_since(chat_title, target.key(), profile.last_episodic_seq);
            n
        },
        profile.last_memory_run,
        now,
    ) {
        return;
    }
    // 拉窗口溢出的新对话 (最多 40 轮 / 1500 字, 从旧到新)
    let rounds = crate::history_store::HISTORY
        .memory_rounds_text(chat_title, target.key(), profile.last_episodic_seq, 40)
        .unwrap_or_default();
    if rounds.is_empty() {
        return;
    }
    let max_id = rounds.last().map(|r| r.0).unwrap_or(profile.last_episodic_seq);
    let mut convo = String::new();
    for (_, user, bot) in rounds.iter() {
        if !user.trim().is_empty() {
            convo.push_str(&format!("客户: {}\n", user.trim()));
        }
        if !bot.trim().is_empty() {
            convo.push_str(&format!("我方: {}\n", bot.trim()));
        }
    }
    let convo: String = convo.chars().take(1500).collect();
    if convo.trim().is_empty() {
        // 只有空壳行也推进游标, 防永远重扫
        crate::profile::episodic_append(&chat_id, vec![], max_id);
        return;
    }

    // LLM 压缩 (要点 + 台账兜底, 一次调用两件事)
    let prompt = format!(
        "你是记忆管理员。下面是你和一位客户一段跨时段的聊天记录。把它压缩成 1-3 条**值得长期记住的要点**, \
每条一行、不超过 60 字、直接输出、不要 JSON、不要序号。\
只记事实和结论 (聊了什么/什么价格/什么承诺/什么情绪/什么没办完), 不要寒暄不要评价自己的回复。\
另外: 若能明确看出某件事已办结/被拒绝/有新需求, 在末尾单独一行输出 {m}事项|状态|依据 (状态只写: 进行中/已办结/已拒绝); 看不出来就绝对不要输出该行:\n\n{convo}",
        m = crate::profile::LEDGER_MARK,
        convo = convo
    );
    let reply = match crate::ai::AI_CLIENT.ai_call(crate::ai::AiRequest {
        query: prompt,
        kb_answer: None,
        persona: "default".into(),
        chat_id: format!("memory:{}", now),
        reply_style: "concise".into(),
        ai_name: "记忆".into(),
        images: vec![],
        context_user_text: None,
    }) {
        Ok(r) => r,
        Err(e) => {
            crate::runtime_log::warn(&format!("[memory] 压缩调用失败 (下轮重试): {}", e));
            return;
        }
    };
    let (entries, ledger_entry) = parse_memory_reply(&reply, &today_cn());
    if let Some(entry) = ledger_entry {
        crate::runtime_log::warn(&format!(
            "[memory] 兜底记账: '{}' → {} (依据: {})",
            entry.topic, entry.status, entry.note
        ));
        crate::profile::ledger_upsert(&chat_id, entry);
    }
    crate::profile::episodic_append(&chat_id, entries, max_id);
    crate::runtime_log::warn(&format!(
        "[memory] 情景记忆已沉淀: chat='{}' 新 {} 条 (游标 {} → {})",
        chat_title,
        {
            let p = crate::profile::profile_get(&chat_id);
            p.episodic.len()
        },
        profile.last_episodic_seq,
        max_id
    ));

    // 粗化: 超限就把最老 10 条合并成 1-2 条 (失败保留原样, 绝不丢记忆)
    let current = crate::profile::profile_get(&chat_id).episodic;
    if let Some(take) = merge_take(current.len()) {
        let old_slice = &current[..take];
        let mut merge_src = String::new();
        for e in old_slice {
            merge_src.push_str(&format!("- {} {}\n", e.date, e.text));
        }
        let merge_prompt = format!(
            "把下面这几条跨天记忆合并成 1-2 条更粗的要点 (保留关键事实: 价格/承诺/结论/情绪), \
每条一行、不超过 60 字、直接输出、不要 JSON:\n{}",
            merge_src
        );
        if let Ok(merged) = crate::ai::AI_CLIENT.ai_call(crate::ai::AiRequest {
            query: merge_prompt,
            kb_answer: None,
            persona: "default".into(),
            chat_id: format!("memory-merge:{}", now),
            reply_style: "concise".into(),
            ai_name: "记忆".into(),
            images: vec![],
            context_user_text: None,
        }) {
            let (mut merged_entries, _) = parse_memory_reply(&merged, &old_slice[0].date);
            if !merged_entries.is_empty() {
                let mut next: Vec<EpisodicEntry> = current[take..].to_vec();
                next.append(&mut merged_entries);
                crate::profile::episodic_replace(&chat_id, next);
                crate::runtime_log::warn(&format!(
                    "[memory] 情景记忆粗化: chat='{}' 合并最老 {} 条 → 现 {} 条",
                    chat_title,
                    take,
                    crate::profile::profile_get(&chat_id).episodic.len()
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── 任务闸 ──

    #[test]
    fn gate_requires_rounds_and_interval() {
        let now: i64 = 1_800_000_000;
        // 新轮不够 → 不跑 (哪怕从没跑过)
        assert!(!should_run_job(MEMORY_ROUNDS_TRIGGER - 1, 0, now));
        // 轮数够 + 从没跑过 → 跑
        assert!(should_run_job(MEMORY_ROUNDS_TRIGGER, 0, now));
        // 轮数够但 10 分钟前刚跑过 → 不跑 (防重试风暴)
        assert!(!should_run_job(MEMORY_ROUNDS_TRIGGER + 5, now - 600, now));
        // 轮数够 + 上次运行在 31 分钟前 → 跑
        assert!(should_run_job(
            MEMORY_ROUNDS_TRIGGER,
            now - MEMORY_MIN_INTERVAL_SECS - 60,
            now
        ));
    }

    // ── 压缩输出解析 ──

    #[test]
    fn parse_takes_facts_drops_ledger_line_and_prefixes() {
        let reply = "1. 聊企微定价, 嫌178贵, 说要考虑\n- 12-03: 孩子生病, 情绪低, 安慰过\n2、问发货时间, 承诺明天发\n⟦记⟧发货|进行中|明天发\n废话行不用管";
        let (entries, ledger) = parse_memory_reply(reply, "12-04");
        assert_eq!(entries.len(), 3, "最多沉淀 3 条");
        assert!(entries[0].text.contains("178"), "序号前缀应剥掉: {}", entries[0].text);
        assert_eq!(entries[0].date, "12-04");
        assert!(entries[1].text.contains("孩子"), "破折号前缀应剥掉");
        assert!(entries[2].text.contains("发货"), "顿号前缀应剥掉");
        let l = ledger.expect("⟦记⟧行应入账");
        assert_eq!(l.topic, "发货");
        assert_eq!(l.status, crate::profile::LEDGER_ACTIVE);
    }

    #[test]
    fn parse_caps_text_len_and_skips_ledger_mark_in_facts() {
        let long = "这一条特别长的记忆要点超过六十个字上限应该被截断掉后面的部分全部丢掉不要保留啦啦啦啦啦啦啦啦啦多余尾巴";
        let reply = format!("{}\n⟦记⟧装机|已办结|装好了", long);
        let (entries, ledger) = parse_memory_reply(&reply, "12-04");
        assert_eq!(entries.len(), 1);
        assert!(entries[0].text.chars().count() <= EPISODIC_TEXT_CAP);
        let l = ledger.expect("办结行应入账");
        assert_eq!(l.status, crate::profile::LEDGER_DONE);
    }

    // ── 粗化合并 ──

    #[test]
    fn merge_triggers_only_over_limit() {
        assert_eq!(merge_take(EPISODIC_MAX_ENTRIES), None, "恰好 20 条不合并");
        assert_eq!(merge_take(EPISODIC_MAX_ENTRIES + 1), Some(EPISODIC_MERGE_COUNT));
        assert_eq!(merge_take(0), None);
    }

    // ── 重逢协议 ──

    #[test]
    fn reunion_line_respects_gap_threshold() {
        assert_eq!(reunion_line(REUNION_GAP_SECS - 60), None, "不到 24h 不是重逢");
        assert!(reunion_line(REUNION_GAP_SECS).is_some(), "恰好 24h 算重逢");
        let overnight = reunion_line(30 * 3600).unwrap();
        assert!(overnight.contains("隔了一夜"), "隔夜话术: {}", overnight);
        let week = reunion_line(6 * 86400).unwrap();
        assert!(week.contains('6'), "N 天话术: {}", week);
        assert!(week.contains("别重复开场白"), "必须带防重复指令");
    }
}
