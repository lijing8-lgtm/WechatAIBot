// qa_distill.rs — 聊天 CSV → 问答对蒸馏 (老板 12-05 拍板两段式蒸馏架构的蒸馏段)
//
// 定位: chat_csv.rs 配好 (客户问, 商家答) 对后, 本模块渲染对话文本 → 分块 → LLM 提炼
//       → 去重 → 映射为 FactCard → fact_card 核对向导 (kb_pending.json)。
//       商家逐条「对/改/删」走现成 fact_confirm/fact_edit/fact_discard, 零新 UI 后端。
//
// 历史出处: prompt/解析/扣费语义自 f5eefec (v5.9.64 wx_distill.rs) 移植,
//   老板 12-05 复活令改两段式: 只出问答对 (facts/风格画像不复活), 计费沿用 500 字=1 条。
//
// 铁律: Err 串只回中文人话 (网络/AI 服务异常代号), 绝不拼聊天正文或 LLM 回复;
//       分块失败逐块跳过不计费退还逻辑见 run_distill 尾部 (全失败才退)。

use crate::ai::{AiRequest, AI_CLIENT};
use crate::chat_csv::{ChatMessage, ChatSession};
use crate::fact_card::FactCard;

/// 单块字符上限 (历史实测: 6000 字 ≈ 3k token 输出预算内, 配 max_tokens 4096)
const CHUNK_CHARS: usize = 6000;
/// 单次蒸馏块数硬顶 (防手滑全选大文件烧穿额度; 历史 MAX_CHUNKS_PER_RUN 同值)
const MAX_CHUNKS_PER_RUN: usize = 2000;

/// 蒸馏块级进度 (12-07 假死修复): 命令层每完成一块 emit "qa-distill-progress" 给前端画进度条。
#[derive(Clone, Debug, serde::Serialize)]
pub struct DistillProgress {
    pub done: usize,
    pub total: usize,
    pub failed: usize,
    pub staged: usize,
}

/// 蒸馏运行结果 (给前端)
#[derive(Clone, Debug, serde::Serialize)]
pub struct DistillOutcome {
    /// 新增待核对问答卡数 (去重后)
    pub staged: usize,
    /// 本次消耗条数 (500 字原文 = 1 条)
    pub cost: u64,
    pub sessions: usize,
    pub chunks_done: usize,
    /// LLM 失败/解析失败跳过的块 (费用不退: 历史口径「个别块失败已跳过」)
    pub chunks_failed: usize,
}

// ============ 对话渲染与分块 (移植历史 wx_distill, 单测锚点) ============

/// 消息列表 → 带说话人标注的对话文本 ("客: ..." / "我: ...", 一条一行)
pub fn messages_to_dialog_text(msgs: &[ChatMessage]) -> String {
    let mut out = String::new();
    for m in msgs {
        let speaker = if m.is_self { "我" } else { "客" };
        let c = m.text.trim().replace(['\r', '\n'], " ");
        out.push_str(speaker);
        out.push_str(": ");
        out.push_str(&c);
        out.push('\n');
    }
    out
}

/// 按行边界切块: 单块 ≤ max_chars, 相邻块带一行重叠 (上下文衔接)
pub fn split_chat_chunks(text: &str, max_chars: usize) -> Vec<String> {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut chunks = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut cur_len = 0usize;
    for line in lines {
        let l = line.chars().count();
        if cur_len + l + 1 > max_chars && !cur.is_empty() {
            chunks.push(cur.join("\n"));
            // 重叠: 带上一块最后一行
            let last = *cur.last().unwrap();
            cur = vec![last];
            cur_len = last.chars().count();
        }
        cur.push(line);
        cur_len += l + 1;
    }
    if !cur.is_empty() {
        chunks.push(cur.join("\n"));
    }
    chunks
}

// ============ LLM 提炼 ============

/// 蒸馏 prompt (历史 f5eefec 实测版裁掉 facts 段: 老板 12-05 令问答对为主)
fn distill_prompt(chunk: &str) -> String {
    format!(
        "你是知识库提取专家。下面是一段微信聊天记录 ('我' = 商家本人, '客' = 客户)。\
提取商家业务知识的问答对, 供 AI 客服使用。\n\
只输出严格 JSON (不要 markdown 代码块):\n\
{{\"qa\": [{{\"q\": \"客户会问的问题(10-30字)\", \"a\": \"答案(50-200字, 照商家的答法)\", \"keywords\": [\"关键词\"], \"category\": \"价格|产品|服务|政策|物流|售后|其他\", \"priority\": 1}}]}}\n\
要求: 1) 只提取能确定的业务事实; 2) 数字必须逐字照抄原文, 禁止换算或补全; \
3) 客户问过且商家答得好的写成 qa; 4) 提不出就返回 {{\"qa\": []}}, 不要编造; \
5) 输出紧凑单行 JSON (元素间不换行不缩进, 省 token)。\n\n聊天记录:\n{chunk}"
    )
}

/// 提炼出的问答草稿 (LLM 原样, 未去重未校验)
#[derive(Clone, Debug)]
pub struct QaDraft {
    pub q: String,
    pub a: String,
    pub keywords: Vec<String>,
    pub category: String,
    pub priority: u32,
}

/// 解析蒸馏 LLM 输出 (历史 parse_distill_reply 的 qa 半边; lenient: 剥围栏, 找最外层花括号)
pub fn parse_qa_reply(reply: &str) -> Result<Vec<QaDraft>, String> {
    let cleaned = crate::ai::strip_markdown_fence(reply);
    let t = cleaned.trim();
    let start = t.find('{').ok_or("LLM 输出无 JSON")?;
    let end = t.rfind('}').ok_or("LLM 输出无 JSON 收尾")?;
    let v: serde_json::Value =
        serde_json::from_str(&t[start..=end]).map_err(|e| format!("JSON 解析: {e}"))?;
    let mut qas = Vec::new();
    if let Some(arr) = v.get("qa").and_then(|x| x.as_array()) {
        for q in arr {
            let q_text = q.get("q").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            let a_text = q.get("a").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            if q_text.is_empty() || a_text.is_empty() {
                continue;
            }
            qas.push(QaDraft {
                q: q_text,
                a: a_text,
                keywords: q
                    .get("keywords")
                    .and_then(|x| x.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|k| k.as_str().map(String::from))
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .take(6)
                            .collect()
                    })
                    .unwrap_or_default(),
                category: q.get("category").and_then(|x| x.as_str()).unwrap_or("其他").trim().to_string(),
                priority: q.get("priority").and_then(|x| x.as_u64()).unwrap_or(3).clamp(1, 5) as u32,
            });
        }
    }
    Ok(qas)
}

// ============ 映射与 staging ============

fn sanitize_label(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' || ('\u{4e00}'..='\u{9fff}').contains(&c) {
                c
            } else {
                '_'
            }
        })
        .take(24)
        .collect()
}

/// 问答草稿 → 待核对 FactCard (核对向导零改动复用: topic=问, attr=分类, value=答, aliases=关键词)
/// dialog = 该卡蒸馏时所喂的原始对话块 (供核对时查看整段原文, 老板 12-07 令「改时看到原文直接改」)
fn qa_to_card(draft: &QaDraft, id: String, session_label: &str, source_ref: &str, dialog: &str) -> FactCard {
    FactCard {
        id,
        topic: draft.q.clone(),
        attr: if draft.category.is_empty() { "其他".into() } else { draft.category.clone() },
        value: draft.a.clone(),
        aliases: draft.keywords.clone(),
        source: format!("聊天·{}", session_label),
        conf: 0.8,
        num_ok: true, // 调用方逐卡 verify_numbers 覆盖 (回比对象=该会话原文)
        status: "pending".into(),
        source_ref: source_ref.into(),
        dialog: dialog.to_string(),
        confirmed_at: 0,
    }
}

// ============ 主流程 ============

/// 蒸馏主入口 (计费语义与历史 run_distill 一致: 入口预检 → upfront 扣费 → 全失败退还)。
/// 会话数据来自 chat_csv::parse_chat_csv (由命令层读文件), 这里只管蒸馏。
pub fn run_distill(
    sessions: &[ChatSession],
    selected: &[String],
    file_stem: &str,
    on_progress: &(dyn Fn(DistillProgress) + Send + Sync),
) -> Result<DistillOutcome, String> {
    // 0) 选中会话就位 + 字数统计 (计费口径 = 保留原文)
    let mut chosen: Vec<&ChatSession> = Vec::new();
    for name in selected {
        if let Some(s) = sessions.iter().find(|s| &s.name == name) {
            if !s.messages.is_empty() {
                chosen.push(s);
            }
        }
    }
    if chosen.is_empty() {
        return Err("没有选中任何含文字消息的会话".into());
    }
    let chars_sel: u64 = chosen
        .iter()
        .map(|s| s.messages.iter().map(|m| m.text.chars().count() as u64).sum::<u64>())
        .sum();
    let cost = crate::limits::distill_cost_msgs(chars_sel);

    // 1) 资格 + 额度预检 (不烧 token), 过闸即 upfront 扣费 (入口已向用户确认条数)
    crate::limits::gate_distill(cost)?;
    crate::limits::record_distill(cost);
    crate::runtime_log::info(&format!(
        "[qa_distill] 开始: {} 会话 {} 字, 预计 {} 条",
        chosen.len(),
        chars_sel,
        cost
    ));

    // 2) 全部块先备齐 (会话 × 分块), 进度按块报
    //    (会话索引, 块列表, 会话原文用于数字回比) — 名称只进显示字段与 source_ref, 不进日志
    let mut all_chunks: Vec<(usize, Vec<String>, String)> = Vec::new();
    for (si, s) in chosen.iter().enumerate() {
        let dialog = messages_to_dialog_text(&s.messages);
        let chunks = split_chat_chunks(&dialog, CHUNK_CHARS);
        let raw = s.messages.iter().map(|m| m.text.trim()).collect::<Vec<_>>().join("\n");
        all_chunks.push((si, chunks, raw));
    }
    let total_chunks: usize = all_chunks.iter().map(|(_, c, _)| c.len()).sum::<usize>().min(MAX_CHUNKS_PER_RUN);
    if total_chunks == 0 {
        crate::limits::refund_distill(cost);
        return Err("选中的会话里没有可蒸馏的文字消息, 额度未扣除".into());
    }

    // 3) 逐块蒸馏 (个别块失败跳过不退费 — 历史「个别块失败已跳过」口径)
    let stem = sanitize_label(file_stem);
    // 去重面: kb_auto 的 q + 全部关键词 (QA 卡确认入库后 q 是「问题 分类」拼接,
    // 裸问题落在 keywords[0], 只比 q 会漏) + pending 里已排队的 csv 问答卡 (跨文件重导去重)
    let mut existing_q: std::collections::HashSet<String> = crate::kb::kb_auto_list()
        .into_iter()
        .flat_map(|e| {
            let mut v = vec![e.q.trim().to_string()];
            v.extend(e.keywords.iter().cloned());
            v
        })
        .collect();
    for c in crate::fact_card::pending_list() {
        if c.source_ref.starts_with("csv:") {
            existing_q.insert(c.topic.trim().to_string());
        }
    }
    let mut done = 0usize;
    let mut failed = 0usize;
    let mut staged = 0usize;
    // 进度上报 (12-07 假死修复): 先报总数, 前端立刻能画出 0/N
    on_progress(DistillProgress { done, total: total_chunks, failed, staged });
    'outer: for (si, chunks, raw) in all_chunks.iter() {
        let s = chosen[*si];
        let session_label: String = s.name.chars().take(24).collect();
        let source_ref = format!("csv:{}:{}", stem, sanitize_label(&s.name));
        let mut session_cards: Vec<FactCard> = Vec::new();
        for (ci, chunk) in chunks.iter().enumerate() {
            if done >= MAX_CHUNKS_PER_RUN {
                break 'outer;
            }
            let reply = match AI_CLIENT.ai_call(AiRequest {
                query: distill_prompt(chunk),
                kb_answer: None,
                persona: "default".into(),
                chat_id: format!("csv_distill:{}:{}:{}", stem, si + 1, ci),
                reply_style: "json".into(),
                ai_name: "KB".into(),
                images: vec![],
                context_user_text: None,
            }) {
                Ok(r) => r,
                Err(e) => {
                    failed += 1;
                    done += 1;
                    on_progress(DistillProgress { done, total: total_chunks, failed, staged });
                    crate::runtime_log::warn(&format!(
                        "[qa_distill] 会话#{} 块{} LLM 失败(跳过): {}",
                        si + 1,
                        ci + 1,
                        e
                    ));
                    continue;
                }
            };
            match parse_qa_reply(&reply) {
                Ok(qas) => {
                    for draft in qas {
                        let qt = draft.q.trim().to_string();
                        if existing_q.contains(&qt) {
                            continue; // 与现有知识库重复, 丢弃
                        }
                        existing_q.insert(qt);
                        // id 必须带会话身份 (source_ref 已含会话): 跨会话同块同序号才会撞 id,
                        // 撞了核对向导按 id 寻卡会指到别人的卡
                        let id = format!("{}@{}#{}", source_ref, ci + 1, session_cards.len() + 1);
                        // dialog = 本卡蒸馏所喂的对话块原文 (供核对向导展示整段对话, 老板 12-07 令)
                        session_cards.push(qa_to_card(&draft, id, &session_label, &source_ref, chunk));
                    }
                }
                Err(e) => {
                    failed += 1;
                    crate::runtime_log::warn(&format!(
                        "[qa_distill] 会话#{} 块{} 解析失败(跳过): {}",
                        si + 1,
                        ci + 1,
                        e
                    ));
                }
            }
            done += 1;
            on_progress(DistillProgress { done, total: total_chunks, failed, staged });
        }
        // 数字回比: 答案里的每个数字必须在该会话原文逐字出现 (防 LLM 抄错/换算)
        for c in session_cards.iter_mut() {
            c.num_ok = crate::fact_card::verify_numbers(c, raw);
        }
        if !session_cards.is_empty() {
            staged += crate::fact_card::stage_cards(session_cards, &source_ref);
        }
    }

    // 4) 处理过的块全部失败且一无所获 = 蒸馏没有意义, 退还额度 (历史「失败退还不计」口径;
    //    个别块失败但有产出则不退 — 历史口径「个别块失败已跳过」)
    if staged == 0 && done == failed {
        crate::limits::refund_distill(cost);
        crate::runtime_log::warn(&format!("[qa_distill] 全部 {} 块失败, 退还 {} 条", total_chunks, cost));
        return Err("蒸馏失败: 所有分块都未能处理 (网络或 AI 服务异常), 额度已退还".into());
    }
    crate::runtime_log::info(&format!(
        "[qa_distill] 完成: {} 块, 跳过 {}, 问答候选 {} 条 (消耗 {} 条)",
        done, failed, staged, cost
    ));
    Ok(DistillOutcome {
        staged,
        cost,
        sessions: chosen.len(),
        chunks_done: done,
        chunks_failed: failed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(text: &str, is_self: bool) -> ChatMessage {
        ChatMessage { sender: String::new(), text: text.into(), is_self, ts: String::new(), row: 0 }
    }

    #[test]
    fn test_dialog_text_rendering() {
        let msgs = vec![msg("这个多少钱", false), msg("219900", true)];
        let t = messages_to_dialog_text(&msgs);
        assert_eq!(t, "客: 这个多少钱\n我: 219900\n");
        // 消息内换行压成空格 (分块按行切的前提)
        let msgs2 = vec![msg("第一行\n第二行", true)];
        assert_eq!(messages_to_dialog_text(&msgs2), "我: 第一行 第二行\n");
    }

    #[test]
    fn test_split_chat_chunks_overlap_and_cap() {
        // 每行 10 字 × 1000 行 = 1 万字 → 至少 2 块, 相邻块共享一行
        let line = "0123456789\n";
        let text = line.repeat(1000);
        let chunks = split_chat_chunks(&text, 6000);
        assert!(chunks.len() >= 2, "len={}", chunks.len());
        for c in chunks.iter() {
            assert!(c.chars().count() <= 6000 + 11, "单块超限: {}", c.chars().count());
        }
        // 相邻块首行 = 前块末行 (重叠)
        let last_line_of = |c: &String| c.lines().last().unwrap().to_string();
        let first_line_of = |c: &String| c.lines().next().unwrap().to_string();
        for w in chunks.windows(2) {
            assert_eq!(last_line_of(&w[0]), first_line_of(&w[1]), "相邻块须带一行重叠");
        }
        assert_eq!(split_chat_chunks("", 100).len(), 0);
        assert_eq!(split_chat_chunks("一行", 100).len(), 1);
    }

    #[test]
    fn test_parse_qa_reply_fenced_and_dirty() {
        let reply = "```json\n{\"qa\": [{\"q\": \"白色有货吗\", \"a\": \"有, 今天发\", \"keywords\": [\"白色\",\"有货\"], \"category\": \"库存\", \"priority\": 2}, {\"q\": \"\", \"a\": \"残卡应弃\"}]}\n```";
        let qas = parse_qa_reply(reply).expect("fenced ok");
        assert_eq!(qas.len(), 1, "空 q 卡应被丢弃");
        assert_eq!(qas[0].q, "白色有货吗");
        assert_eq!(qas[0].category, "库存");
        assert_eq!(qas[0].keywords, vec!["白色", "有货"]);
        assert_eq!(qas[0].priority, 2);

        // 前后带闲聊也能截出最外层 JSON
        let dirty = "好的, 结果如下: {\"qa\": [{\"q\": \"能便宜吗\", \"a\": \"老客户 100\"}]} 请查收";
        assert_eq!(parse_qa_reply(dirty).unwrap().len(), 1);

        // 提不出 → 空数组合法
        assert!(parse_qa_reply("{\"qa\": []}").unwrap().is_empty());
        // 真垃圾 → Err
        assert!(parse_qa_reply("随便说点什么").is_err());
        assert!(parse_qa_reply("{\"qa\": [").is_err());
    }

    #[test]
    fn test_parse_qa_reply_priority_clamped_and_defaults() {
        let reply = "{\"qa\": [{\"q\": \"q1\", \"a\": \"a1\", \"priority\": 99}, {\"q\": \"q2\", \"a\": \"a2\"}]}";
        let qas = parse_qa_reply(reply).unwrap();
        assert_eq!(qas[0].priority, 5, "priority 钳到 1..=5");
        assert_eq!(qas[1].priority, 3, "缺省 3");
        assert_eq!(qas[1].category, "其他", "字段缺失解析层补「其他」; 空串由落卡层兜底 (见 test_qa_to_card_mapping)");
    }

    #[test]
    fn test_qa_to_card_mapping() {
        let d = QaDraft {
            q: "能便宜点吗".into(),
            a: "老客户 100".into(),
            keywords: vec!["便宜".into(), "价格".into()],
            category: "价格".into(),
            priority: 2,
        };
        let c = qa_to_card(&d, "t@1#1".into(), "王记早餐", "csv:f:王记早餐", "客: 能便宜点吗\n我: 老客户 100");
        assert_eq!(c.topic, "能便宜点吗");
        assert_eq!(c.attr, "价格");
        assert_eq!(c.value, "老客户 100");
        assert_eq!(c.aliases, vec!["便宜", "价格"]);
        assert_eq!(c.source, "聊天·王记早餐");
        assert_eq!(c.source_ref, "csv:f:王记早餐");
        assert_eq!(c.status, "pending");
        assert_eq!(c.conf, 0.8);
        assert_eq!(c.dialog, "客: 能便宜点吗\n我: 老客户 100", "dialog 存蒸馏所喂原文, 核对时可见");
        // category 缺省补「其他」
        let d2 = QaDraft { q: "q".into(), a: "a".into(), keywords: vec![], category: String::new(), priority: 3 };
        assert_eq!(qa_to_card(&d2, "i".into(), "s", "r", "").attr, "其他");
    }

    #[test]
    fn test_cost_anchors_match_limits() {
        // 500 字 = 1 条的本地锚 (真口径在 limits::distill_cost_msgs, 这里钉住一致性)
        let anchors: [(u64, u64); 5] = [(0, 0), (1, 1), (499, 1), (500, 1), (501, 2)];
        for (chars, want) in anchors {
            assert_eq!(crate::limits::distill_cost_msgs(chars), want, "chars={chars}");
        }
    }
}
