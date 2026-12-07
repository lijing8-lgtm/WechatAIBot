// A29 (老板 9/3 拍板 D4/D11/D12): 上传资料 → 结构化原子事实卡管线
//
// 管线: 文件 → (media.rs 解析抽文本, 复用现成) → LLM 抽原子卡 → 数字回比硬校验
//       → pending 暂存 → 商家核对向导逐条 [对/改/删] → 盖章后入 kb_auto (source="upload")
//
// 设计铁律 (PLAN-2026-09-03-A27-A31.md A29 节):
//   1. 一卡一事实: topic+attr → value (如 "白色PRO款"+"价格" → "219900")
//   2. 别名/口语变体入库时生成 —— 运行时检索靠它, 少注入也准
//   3. 数字逐字照抄禁换算 —— 数字回比硬编码正则, 不走 LLM, 防幻觉命门
//   4. 未核对盖章的卡**不进** kb_auto (D12: 语义缓存/检索只认已核对答案)
//   5. 价格/库存类卡 14 天时效降级"需确认" (D11, stale_hint 在注入侧追加提示)
use once_cell::sync::Lazy;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::ai::{AiRequest, AI_CLIENT};
use crate::kb::KbEntry;

/// 原子事实卡 (pending 与已入库共用结构; 入库时映射为 KbEntry)
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FactCard {
    /// 唯一 id: "<doc标签>#<序号>", 核对命令按它操作
    pub id: String,
    /// 主题 (商品/服务名), 如 "白色PRO款"
    pub topic: String,
    /// 属性, 如 "价格"/"库存"/"规格"/"时长"
    pub attr: String,
    /// 值 (≤50 字短事实), 如 "219900"
    pub value: String,
    /// 客户口语别名, 如 ["那台白的","白色pro","21.99那个"] —— 检索命中的关键
    #[serde(default)]
    pub aliases: Vec<String>,
    /// 来源标注 (给商家看), 如 "报价单p2"
    #[serde(default)]
    pub source: String,
    /// LLM 自评置信度 0~1
    #[serde(default)]
    pub conf: f64,
    /// 数字回比: value 中的全部数字是否在原文逐字出现 (false=存疑, UI 红标)
    #[serde(default)]
    pub num_ok: bool,
    /// 待核对 / 已确认 / 已改后确认
    #[serde(default)]
    pub status: String,
    /// 来源文件引用 ("doc:data/media/files/x.pdf"), 删除素材时联动清卡
    #[serde(default)]
    pub source_ref: String,
    /// 原始对话片段 (CSV 蒸馏卡专用, 供核对时查看整段原文; PDF/图片卡为空)
    /// 内容 = 该卡蒸馏时所喂的对话块 ("客: ..." / "我: ..." 逐行), 仅 pending 期展示, 不进 kb_auto
    #[serde(default)]
    pub dialog: String,
    /// 入库时间 (pending 期间为 0)
    #[serde(default)]
    pub confirmed_at: i64,
}

/// pending 卡文件 (data/kb_pending.json)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PendingFile {
    #[serde(default)]
    pub cards: Vec<FactCard>,
}

static PENDING: Lazy<RwLock<PendingFile>> = Lazy::new(|| RwLock::new(PendingFile::default()));

fn pending_path() -> std::path::PathBuf {
    crate::screenshot::data_path("kb_pending.json")
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 启动时加载 pending (lib.rs setup 调用)
pub fn pending_load() {
    let path = pending_path();
    match std::fs::read_to_string(&path) {
        Ok(s) => match serde_json::from_str::<PendingFile>(&s) {
            Ok(f) => {
                let n = f.cards.len();
                crate::runtime_log::info(&format!("[fact_card] pending 加载 OK: {} 条待核对", n));
                *PENDING.write() = f;
            }
            Err(e) => crate::runtime_log::warn(&format!("[fact_card] pending 解析失败(忽略): {}", e)),
        },
        Err(_) => crate::runtime_log::info("[fact_card] pending 文件不存在, 空列表启动"),
    }
}

fn pending_save() -> Result<(), String> {
    let g = PENDING.read();
    let json = serde_json::to_string_pretty(&*g).map_err(|e| e.to_string())?;
    // v5.8.8 (9/13 P2): 原子写 — 待核对卡是商家唯一的事实来源, 截断即全丢
    crate::atomic_write::write_atomic(&pending_path(), json.as_bytes())
        .map_err(|e| format!("写 kb_pending.json: {}", e))
}

// ============ 数字回比校验 (硬编码, 不走 LLM) ============

/// 抽出文本中全部数字串 (支持 1,000 / 3.5 / 219900 形态)
fn extract_number_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes: Vec<char> = s.chars().collect();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let mut tok = String::new();
            while i < bytes.len() && (bytes[i].is_ascii_digit() ||
                ((bytes[i] == ',' || bytes[i] == '.') && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit()))
            {
                if bytes[i] != ',' { tok.push(bytes[i]); }
                i += 1;
            }
            if !tok.is_empty() { out.push(tok); }
        } else {
            i += 1;
        }
    }
    out
}

/// value 中每个数字串都必须能在原文找到 (归一化: 去千分位逗号后 contains)
/// 原文里 "1,000" 会被抽成 "1000", 卡里写 "1000" 也能对上 —— 逗号形态不误杀
pub fn verify_numbers(card: &FactCard, original_text: &str) -> bool {
    let orig_norm = original_text.replace(',', "");
    let nums = extract_number_tokens(&card.value);
    nums.iter().all(|n| orig_norm.contains(n.as_str()))
}

// ============ LLM 结构化抽取 ============

const MAX_DOC_CHARS: usize = 6000; // 单文档喂 LLM 上限 (A31 起约 5 段 × 1200)

/// 长文档按段落边界切块
/// A31(9/4): 1800→1200 — 实测密集价目表 ~60 字就拆 4~5 张卡, 1200 字块 ≈45 卡
///   ≈3200 输出 token, 配合 max_tokens 4096 不截断; 单块提取 10~20s
fn split_chunks(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let total = chars.len().min(MAX_DOC_CHARS);
    let chunk_target = 1200usize;
    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < total {
        let mut end = (start + chunk_target).min(total);
        if end < total {
            // 回退到最近的换行/句号边界
            for k in (start + 200..=end).rev() {
                let c = chars[k - 1];
                if c == '\n' || c == '。' || c == '！' || c == '？' {
                    end = k;
                    break;
                }
            }
        }
        chunks.push(chars[start..end].iter().collect());
        start = end;
    }
    chunks
}

fn extract_prompt(chunk: &str) -> String {
    format!(
        "你是商家资料整理员。把下面的资料拆成一条条**原子事实卡** (一张卡只讲一个事实)。\n\
         返回严格 JSON 数组 (不要 markdown 代码块, 不要解释), 每个元素:\n\
         {{\"topic\":\"商品或服务名\",\"attr\":\"价格|库存|规格|时长|范围|政策|联系方式|其他\",\"value\":\"事实值,≤50字\",\"aliases\":[\"客户可能的口语叫法2-4个\"],\"source\":\"资料中的位置线索,如 报价单第2条\",\"conf\":0.9}}\n\
         规则:\n\
         - 数字必须逐字照抄原文, 禁止换算单位 (原文 219900 不许写成 21.99万)\n\
         - 只提取客观事实, 不要提取营销话术/形容词吹捧\n\
         - 一条原文含多个事实就拆多张卡\n\
         - 没有可提取事实的文本返回 []\n\
         - 输出紧凑单行 JSON (元素间不换行不缩进, 不要 markdown 代码块, 省 token)\n\
         \n资料:\n{}",
        chunk
    )
}

/// 解析 LLM 输出为卡数组 (容错: fence 剥离 + 截取 [...] 区间)
fn parse_cards(reply: &str, id_prefix: &str, source_ref: &str) -> Vec<FactCard> {
    let cleaned = crate::ai::strip_markdown_fence(reply);
    // A31 真修 (v5.6.1 P0-2 测试暴露): 截断输出通常缺收口 ']' → rfind(']') = None,
    //   旧代码此处直接 "无数组, 丢弃" 返回空, 下面的抢救逻辑是永远到不了的死代码。
    //   现在: 有 '[' 无 ']' → 从 '[' 切到串尾交给下方抢救 (回退找最后一个 '}');
    //   连 '[' 都没有才是真无数组。
    let json_str = match (cleaned.find('['), cleaned.rfind(']')) {
        (Some(a), Some(b)) if b > a => cleaned[a..=b].to_string(),
        (Some(a), _) => cleaned[a..].to_string(),
        _ => {
            crate::runtime_log::warn(&format!("[fact_card] LLM 输出无数组, 丢弃 (前80字): {}", &cleaned.chars().take(80).collect::<String>()));
            return vec![];
        }
    };
    let parsed: Vec<serde_json::Value> = match serde_json::from_str(&json_str) {
        Ok(v) => v,
        Err(e) => {
            // A31(9/4 复测发现): 密集资料下输出可能打满 max_tokens 被截断, 数组缺收口 ']'。
            //   抢救: 从尾部回退找最后一个完整对象的 '}', 补 ']' 重解析, 保住已生成部分
            //   (只丢尾部半张卡, 不再整块归零)。抢救成功走 warn —— release 日志可见。
            let chars: Vec<char> = json_str.chars().collect();
            let start = chars.iter().position(|&c| c == '[').unwrap_or(0);
            let mut salvaged: Vec<serde_json::Value> = Vec::new();
            for k in (start..chars.len()).rev() {
                if chars[k] != '}' {
                    continue;
                }
                let candidate: String = chars[start..=k].iter().collect::<String>() + "]";
                if let Ok(v) = serde_json::from_str::<Vec<serde_json::Value>>(&candidate) {
                    salvaged = v;
                    break;
                }
            }
            if salvaged.is_empty() {
                crate::runtime_log::warn(&format!("[fact_card] JSON 解析失败(含截断抢救失败): {}", e));
                return vec![];
            }
            crate::runtime_log::warn(&format!(
                "[fact_card] 输出疑超 max_tokens 截断, 抢救出 {} 张 (尾部不完整卡已弃, 原错误: {})",
                salvaged.len(),
                e
            ));
            salvaged
        }
    };
    let mut cards = Vec::new();
    for (i, item) in parsed.iter().enumerate() {
        let g = |k: &str| item.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let topic = g("topic");
        let value = g("value");
        if topic.is_empty() || value.is_empty() {
            continue;
        }
        let aliases = item
            .get("aliases")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|a| a.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .take(6)
                    .collect()
            })
            .unwrap_or_default();
        cards.push(FactCard {
            id: format!("{}#{}", id_prefix, i + 1),
            topic,
            attr: {
                let a = g("attr");
                if a.is_empty() { "其他".into() } else { a }
            },
            value,
            aliases,
            source: g("source"),
            conf: item.get("conf").and_then(|x| x.as_f64()).unwrap_or(0.5),
            num_ok: true, // 调用方逐卡 verify 覆盖
            status: "pending".into(),
            source_ref: source_ref.into(),
            dialog: String::new(), // 资料/图片卡无对话原文, 仅 CSV 蒸馏卡填
            confirmed_at: 0,
        });
    }
    cards
}

/// 主入口: 已抽好文本的资料 → LLM 原子卡 (带数字回比) → 追加进 pending
/// 返回本次新增 pending 卡
pub fn extract_and_stage(text: &str, doc_label: &str, source_ref: &str) -> Result<Vec<FactCard>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("文档无可用文本".into());
    }
    let chunks = split_chunks(text);
    crate::runtime_log::info(&format!(
        "[fact_card] 开始抽取 '{}' ({} 字, {} 块, 源={})",
        doc_label, text.chars().count(), chunks.len(), source_ref
    ));
    let mut all: Vec<FactCard> = Vec::new();
    for (ci, chunk) in chunks.iter().enumerate() {
        let reply = AI_CLIENT.ai_call(AiRequest {
            query: extract_prompt(chunk),
            kb_answer: None,
            persona: "default".into(),
            chat_id: format!("fact_extract:{}:{}", doc_label, ci),
            reply_style: "json".into(),
            ai_name: "KB".into(),
            images: vec![],
            context_user_text: None,
        })?;
        let prefix = format!("{}@{}", sanitize_label(doc_label), ci + 1);
        let mut cards = parse_cards(&reply, &prefix, source_ref);
        for c in cards.iter_mut() {
            c.num_ok = verify_numbers(c, text);
        }
        let bad = cards.iter().filter(|c| !c.num_ok).count();
        crate::runtime_log::info(&format!(
            "[fact_card] 块 {}/{} 抽卡 {} 张 (数字存疑 {} 张)",
            ci + 1, chunks.len(), cards.len(), bad
        ));
        all.append(&mut cards);
    }
    if all.is_empty() {
        return Err("没从资料里提取出可用事实 (LLM 判空)".into());
    }
    // 追加 pending: 同 source_ref 的旧 pending 先清 (重传视为重来)
    {
        let mut g = PENDING.write();
        g.cards.retain(|c| c.source_ref != source_ref);
        g.cards.extend(all.iter().cloned());
    }
    pending_save()?;
    crate::runtime_log::info(&format!("[fact_card] staging OK: '{}' 共 {} 张待核对", doc_label, all.len()));
    Ok(all)
}

fn sanitize_label(s: &str) -> String {    s.chars()
        .map(|c| if c.is_alphanumeric() || c == '_' || c == '-' || ('\u{4e00}'..='\u{9fff}').contains(&c) { c } else { '_' })
        .take(24)
        .collect()
}

/// 外部蒸馏管线 (qa_distill / 聊天 CSV) staging 入口: 同 source_ref 先清再追加 (重跑 = 替换旧候选)。
/// 返回实际入列张数。卡内容已由调用方构造好 (含数字回比), 这里只管入列+落盘。
pub fn stage_cards(cards: Vec<FactCard>, source_ref: &str) -> usize {
    if cards.is_empty() {
        return 0;
    }
    let n = cards.len();
    {
        let mut g = PENDING.write();
        g.cards.retain(|c| c.source_ref != source_ref);
        g.cards.extend(cards);
    }
    if let Err(e) = pending_save() {
        crate::runtime_log::warn(&format!("[fact_card] staging 蒸馏卡失败: {e}"));
        return 0;
    }
    crate::runtime_log::info(&format!("[fact_card] staging 蒸馏卡 OK: ref={} {n} 张待核对", sanitize_label(source_ref)));
    n
}

// ============ 核对向导后端接口 ============

/// 列出全部 pending 卡
pub fn pending_list() -> Vec<FactCard> {
    PENDING.read().cards.clone()
}

/// pending 数量 (前端角标用)
pub fn pending_count() -> usize {
    PENDING.read().cards.len()
}

/// 丢弃某文档全部 pending 卡
pub fn discard_doc(source_ref: &str) -> Result<usize, String> {
    let n;
    {
        let mut g = PENDING.write();
        let before = g.cards.len();
        g.cards.retain(|c| c.source_ref != source_ref);
        n = before - g.cards.len();
    }
    pending_save()?;
    crate::runtime_log::info(&format!("[fact_card] discard_doc {}: 丢弃 {} 张", source_ref, n));
    Ok(n)
}

/// 删除单张 pending 卡
pub fn discard_card(id: &str) -> Result<(), String> {
    {
        let mut g = PENDING.write();
        if !g.cards.iter().any(|c| c.id == id) {
            return Err(format!("卡不存在: {}", id));
        }
        g.cards.retain(|c| c.id != id);
    }
    pending_save()?;
    crate::runtime_log::info(&format!("[fact_card] discard_card {} OK", id));
    Ok(())
}

/// 逐字段修正 (商家改错别字/改值)
///
/// v5.8.8 (9/13 P1-13 修复, 两处):
///   ① **改完不落盘**: 同文件的 `discard_card` 结尾有 `pending_save()`, 这里漏了 ——
///      商家改完没点"对"就重启, 修正直接丢失, 界面又显示回原来的错值。
///   ② **改完仍然无法采纳 (死结)**: 前端"对"按钮是 `disabled={factBusyId === c.id || !c.num_ok}`,
///      后端 `confirm_card` 也硬拦 `!card.num_ok` 并提示"请先修正后再采纳" —— 但 edit_card
///      从不把 num_ok 置回 true。于是数字存疑的卡**改多少次都盖不了章**, 唯一被指引的修复
///      路径本身是死的 (商家只能卡在红字提示上)。
///      按结构体自带的状态定义 ("待核对 / 已确认 / **已改后确认**"): 人改过 = 人已核对过这个值。
///      数字回比是"防 LLM 抄错"的机器闸, 人手写进来的值不需要它把关。
pub fn edit_card(id: &str, topic: Option<String>, attr: Option<String>, value: Option<String>) -> Result<FactCard, String> {
    let out = {
        let mut g = PENDING.write();
        let card = g.cards.iter_mut().find(|c| c.id == id).ok_or(format!("卡不存在: {}", id))?;
        if let Some(t) = topic { if !t.trim().is_empty() { card.topic = t.trim().to_string(); } }
        if let Some(a) = attr { if !a.trim().is_empty() { card.attr = a.trim().to_string(); } }
        if let Some(v) = value { if !v.trim().is_empty() { card.value = v.trim().to_string(); } }
        card.num_ok = true;
        card.status = "已改后确认".to_string();
        card.clone()
    };
    pending_save()?;
    crate::runtime_log::info(&format!(
        "[fact_card] edit {} OK (已落盘, num_ok→true): {}|{} → {}",
        id, out.topic, out.attr, out.value
    ));
    Ok(out)
}

/// 卡 → KbEntry (盖章入库映射)
/// q 拼 "topic attr" 保证主题词进检索面; keywords = topic+attr+aliases (kb_matcher 关键词命中面)
fn card_to_entry(card: &FactCard) -> KbEntry {
    let q = format!("{} {}", card.topic, card.attr);
    let mut keywords: Vec<String> = vec![card.topic.clone(), card.attr.clone()];
    keywords.extend(card.aliases.iter().cloned());
    keywords.retain(|k| !k.trim().is_empty());
    keywords.dedup();
    KbEntry {
        q,
        a: card.value.clone(),
        keywords,
        category: card.attr.clone(),
        priority: 4, // 商家核对过的事实, 高于普通 auto(3)
        source: "upload".into(),
        created_at: now_unix(),
        checked_at: 0,
        source_ref: card.source_ref.clone(),
        scope: crate::kb::default_scope(),
    }
}

/// 商家点"对" → 盖章进 kb_auto (数字存疑的卡拒绝直入, 必须先 edit)
pub fn confirm_card(id: &str) -> Result<KbEntry, String> {
    let card = {
        let g = PENDING.read();
        g.cards.iter().find(|c| c.id == id).cloned().ok_or(format!("卡不存在: {}", id))?
    };
    if !card.num_ok {
        return Err("该卡数字与原文不一致, 请先修正后再采纳".into());
    }
    let entry = card_to_entry(&card);
    crate::kb::kb_auto_add(entry.clone())?;
    // A30-D12(老板 9/3 拍板): 改价清缓存 — 同 q 卡重新盖章 = 事实变了,
    //   旧答案缓存立即失效 (PLAN: "改价清对应缓存")
    let purged = crate::semantic_cache::purge_by_kb_q(&entry.q);
    if purged > 0 {
        crate::runtime_log::info(&format!("[fact_card] confirm 联动清语义缓存 {} 条 (kb_q='{}')", purged, entry.q));
    }
    // 从 pending 移除 + 已存在条目刷新 created_at (同 q 覆盖时效)
    {
        let mut g = PENDING.write();
        g.cards.retain(|c| c.id != id);
    }
    pending_save()?;
    // kb_auto 立即落盘 (仿 llm_summarize_to_kb 的 save)
    let auto_path = crate::screenshot::data_path("kb_auto.json").to_string_lossy().to_string();
    crate::kb::kb_auto_save(&auto_path)?;
    crate::runtime_log::info(&format!("[fact_card] confirm {} OK → kb_auto: q='{}' a='{}'", id, entry.q, entry.a));
    Ok(entry)
}

// ============ D11: 价格/库存类 14 天时效降级提示 ============

const STALE_ATTRS: [&str; 4] = ["价格", "库存", "优惠", "活动"];
const STALE_DAYS: i64 = 14;

/// 上传事实是否已过期 → 注入侧追加"先确认"提示 (返回 Some(hint))
/// 仅对 source="upload" 且 attr 命中时效类的条目生效
pub fn stale_hint_for(entry: &KbEntry) -> Option<String> {
    if entry.source != "upload" {
        return None;
    }
    if !STALE_ATTRS.iter().any(|a| entry.category.contains(a)) {
        return None;
    }
    let age_secs = now_unix().saturating_sub(entry.created_at);
    let age_days = age_secs / 86400;
    if age_days > STALE_DAYS {
        Some(format!("(此条已 {} 天未更新, 先口头确认再用)", age_days))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(value: &str) -> FactCard {
        FactCard {
            id: "t#1".into(), topic: "白色PRO款".into(), attr: "价格".into(),
            value: value.into(), aliases: vec![], source: "".into(), conf: 1.0,
            num_ok: true, status: "pending".into(), source_ref: "doc:x".into(),
            dialog: String::new(), confirmed_at: 0,
        }
    }

    #[test]
    fn test_number_tokens() {
        assert_eq!(extract_number_tokens("卖 219900 元, 送 3 年质保"), vec!["219900", "3"]);
        assert_eq!(extract_number_tokens("1,000 起, 打 8.5 折"), vec!["1000", "8.5"]);
        assert_eq!(extract_number_tokens("无数字"), Vec::<String>::new());
    }

    #[test]
    fn test_verify_numbers_pass() {
        // 千分位形态不误杀: 原文 "1,000" vs 卡 "1000"
        assert!(verify_numbers(&card("1000"), "活动价 1,000 元"));
        assert!(verify_numbers(&card("219900"), "白色PRO款 219900"));
        assert!(verify_numbers(&card("无数字值"), "随便什么原文"));
    }

    #[test]
    fn test_verify_numbers_reject() {
        // 605 抄成 650 → 必打回
        assert!(!verify_numbers(&card("650"), "原价 605 元"));
        // 换算事故: 原文 219900, 卡写 21.99 → 打回
        assert!(!verify_numbers(&card("21.99"), "售价 219900 元"));
    }

    #[test]
    fn test_split_chunks() {
        let short = split_chunks("短文本");
        assert_eq!(short.len(), 1);
        let long = "句子。".repeat(1000); // 4000 字
        let chunks = split_chunks(&long);
        assert!(chunks.len() >= 2 && chunks.len() <= 4, "len={}", chunks.len());
        let joined: String = chunks.concat();
        assert!(joined.chars().count() <= MAX_DOC_CHARS);
    }

    #[test]
    fn test_parse_cards_fenced_and_dirty() {
        let reply = "```json\n[{\"topic\":\"白PRO\",\"attr\":\"价格\",\"value\":\"219900\",\"aliases\":[\"那台白的\"],\"source\":\"p2\",\"conf\":0.95},{\"topic\":\"\",\"attr\":\"x\",\"value\":\"y\"}]\n```";
        let cards = parse_cards(reply, "报价单", "doc:报价单.pdf");
        assert_eq!(cards.len(), 1, "空 topic 卡应被丢弃: {:?}", cards);
        assert_eq!(cards[0].value, "219900");
        assert_eq!(cards[0].aliases, vec!["那台白的"]);
        assert_eq!(cards[0].id, "报价单#1");
    }

    #[test]
    fn test_card_to_entry() {
        let mut c = card("219900");
        c.aliases = vec!["那台白的".into(), "白色pro".into()];
        let e = card_to_entry(&c);
        assert_eq!(e.q, "白色PRO款 价格");
        assert!(e.keywords.contains(&"那台白的".to_string()));
        assert_eq!(e.source, "upload");
        assert_eq!(e.priority, 4);
    }

    #[test]
    fn test_stale_hint() {
        let mut e = card_to_entry(&card("219900"));
        e.created_at = now_unix();
        assert!(stale_hint_for(&e).is_none(), "刚入库不应降级");
        e.created_at = now_unix() - 15 * 86400;
        assert!(stale_hint_for(&e).is_some(), "15 天价格卡应提示先确认");
        e.category = "规格".into();
        assert!(stale_hint_for(&e).is_none(), "规格类不降时效");
        e.source = "manual".into();
        assert!(stale_hint_for(&e).is_none(), "非 upload 不动");
    }

    #[test]
    fn test_parse_cards_truncated_salvage() {
        // A31: 输出打满 max_tokens 截断 → 抢救完整对象, 不再整块归零
        let truncated = "[{\"topic\":\"格力\",\"value\":\"120元\"},{\"topic\":\"美的\",\"value\":\"150元\"},{\"topic\":\"海尔\",";
        let cards = parse_cards(truncated, "t", "doc:x");
        assert_eq!(cards.len(), 2, "截断抢救应出 2 张完整卡");
        assert_eq!(cards[1].topic, "美的");

        // 尾部恰断在完整对象后
        let t2 = "[{\"topic\":\"a\",\"value\":\"1元\"},{\"topic\":\"b\",\"value\":\"2元\"}";
        assert_eq!(parse_cards(t2, "t", "d").len(), 2);

        // value 内含 '}' 字符不误切
        let t3 = "[{\"topic\":\"含}括号\",\"value\":\"99元\"},{\"top";
        let c3 = parse_cards(t3, "t", "d");
        assert_eq!(c3.len(), 1);
        assert_eq!(c3[0].value, "99元");

        // 完整 JSON 走正常路径不受影响
        let ok = "[{\"topic\":\"x\",\"value\":\"5元\",\"conf\":0.9}]";
        assert_eq!(parse_cards(ok, "t", "d").len(), 1);

        // 无数组/纯垃圾 → 0 (不 panic)
        assert_eq!(parse_cards("随便说点什么", "t", "d").len(), 0);
        assert_eq!(parse_cards("[{broken", "t", "d").len(), 0);
    }
}
