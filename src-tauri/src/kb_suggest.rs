// A13-2(老板 9/3 拍板): 未命中成长闭环后端
// 链路: reply_pipeline KB=None 且真实 AI 回复 → record_miss(问法+当时回复=零额外 token)
//       → 商家资料页点"采纳" → adopt(): LLM 生成检索关键词 → kb_auto_add 入自动 KB
// 内存 KB_SUGGESTIONS 是唯一事实源, kb_suggestions.json 只是序列化, save 无覆盖风险
// 全模块无 panic: record_miss 吞错保回复链路; boot 解析失败只 warn + 空
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// 单条候选建议 (前端契约: list→Suggestion[], id/q/a/count/last_seen/status 蛇形)
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Suggestion {
    pub id: i64,        // 单调递增 (load 时取 max+1)
    pub q: String,      // 首次问法原话
    pub a: String,      // AI 当时实际回复
    pub count: u32,     // 聚合次数
    pub last_seen: i64, // unix 秒
    pub status: String, // pending / adopted / ignored
}

/// 落盘文件结构 {"suggestions":[...]}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct SuggestionsFile {
    #[serde(default)]
    suggestions: Vec<Suggestion>,
}

// ====== 内存容器 (照抄 kb_pack.rs:56 写法) ======

static KB_SUGGESTIONS: once_cell::sync::Lazy<RwLock<Vec<Suggestion>>> =
    once_cell::sync::Lazy::new(|| RwLock::new(Vec::new()));

/// 单调递增 id 发号器 (boot 时按盘上 max+1 初始化)
static NEXT_ID: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(1);

// ====== 阈值 ======

const MSG_MIN_CHARS: usize = 4;
const MSG_MAX_CHARS: usize = 60;
const MIN_UNITS: usize = 2;
const IGNORED_SIM: f64 = 0.8; // 与 ignored 条目相似度 ≥ 此值 → 丢弃
const MERGE_SIM: f64 = 0.5;   // 与 pending 条目相似度 ≥ 此值 → 聚合
const MAX_PENDING: usize = 100;

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn file_path() -> std::path::PathBuf {
    crate::screenshot::data_path("kb_suggestions.json")
}

// ====== 纯逻辑 (无 IO / 无全局, 供单测) ======

/// 相似度: 单元集合的 Jaccard (交集/并集), 空并集 → 0.0
pub(crate) fn jaccard(a: &[String], b: &[String]) -> f64 {
    let sa: HashSet<&String> = a.iter().collect();
    let sb: HashSet<&String> = b.iter().collect();
    let union = sa.union(&sb).count();
    if union == 0 {
        return 0.0;
    }
    sa.intersection(&sb).count() as f64 / union as f64
}

/// record_miss 决策枚举 (纯函数产出, IO 路径只在 record_miss 里落地)
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Agg {
    /// 过滤丢弃 (长度/图片占位/单元过少/命中 ignored)
    Skip,
    /// 与 pending[state.0] 聚合 (count+1 / 更新 a+last_seen / q 保留首次)
    Merge(usize),
    /// 新增一条 pending
    Push,
}

/// 纯决策: 给定当前全量 state 与新 (msg, reply), 判定 Skip / Merge(下标) / Push
/// state 为完整 Suggestion 切片; Merge 下标是 state 中命中的 pending 元素位置
pub(crate) fn decide_action(state: &[Suggestion], msg: &str, reply: &str) -> Agg {
    // 1) 长度 + 空回复过滤
    let n = msg.chars().count();
    if n < MSG_MIN_CHARS || n > MSG_MAX_CHARS || reply.trim().is_empty() {
        return Agg::Skip;
    }
    // 2) 图片占位符
    if msg.starts_with("[图片消息") {
        return Agg::Skip;
    }
    // 3) 检索单元过少 (无信息量)
    let units = crate::kb_matcher::coverage_units(msg);
    if units.len() < MIN_UNITS {
        return Agg::Skip;
    }
    // 4) 与任一 ignored 高相似 → 视为已被商家否决, 丢弃
    for s in state {
        if s.status == "ignored" && jaccard(&units, &crate::kb_matcher::coverage_units(&s.q)) >= IGNORED_SIM {
            return Agg::Skip;
        }
    }
    // 5) 与任一 pending 相似 → 聚合到首个命中项 (下标即 state 位置)
    for (i, s) in state.iter().enumerate() {
        if s.status == "pending" && jaccard(&units, &crate::kb_matcher::coverage_units(&s.q)) >= MERGE_SIM {
            return Agg::Merge(i);
        }
    }
    // 6) 否则新条
    Agg::Push
}

/// 纯逻辑: pending 超上限时按 last_seen 淘汰最老的 pending, 返回淘汰数
pub(crate) fn prune_pending(list: &mut Vec<Suggestion>) -> usize {
    let mut pend_idx: Vec<usize> = list
        .iter()
        .enumerate()
        .filter(|(_, s)| s.status == "pending")
        .map(|(i, _)| i)
        .collect();
    if pend_idx.len() <= MAX_PENDING {
        return 0;
    }
    // 按 last_seen 升序 (最老在前), 淘汰多余量
    pend_idx.sort_by_key(|&i| list[i].last_seen);
    let excess = pend_idx.len() - MAX_PENDING;
    let to_remove: HashSet<usize> = pend_idx.into_iter().take(excess).collect();
    let mut out: Vec<Suggestion> = Vec::with_capacity(list.len());
    for (i, s) in list.iter().enumerate() {
        if !to_remove.contains(&i) {
            out.push(s.clone());
        }
    }
    *list = out;
    excess
}

/// 关键词解析 (纯函数): LLM 响应 → 逗号/换行切分、trim、去空、去重、取前 6
pub(crate) fn parse_keywords(resp: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tok in resp.split(|c| c == ',' || c == '，' || c == '\n') {
        let t = tok.trim().trim_matches(|c| c == '、' || c == '.' || c == '"' || c == '\'');
        if t.is_empty() {
            continue;
        }
        if !out.iter().any(|x| x == t) {
            out.push(t.to_string());
        }
        if out.len() >= 6 {
            break;
        }
    }
    out
}

// ====== 持久化 ======

fn save_all(list: &[Suggestion]) {
    let path = file_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let file = SuggestionsFile { suggestions: list.to_vec() };
    match serde_json::to_string_pretty(&file) {
        Ok(s) => {
            if let Err(e) = std::fs::write(&path, s) {
                crate::runtime_log::warn(&format!("[suggest] 写盘失败 {}: {}", path.display(), e));
            }
        }
        Err(e) => crate::runtime_log::warn(&format!("[suggest] 序列化失败: {}", e)),
    }
}

// ====== 对外 API ======

/// 启动加载 (lib.rs setup 后台线程调用): 缺失/解析失败 → warn + 空, 绝不 panic
pub fn boot() {
    let path = file_path();
    let mut list: Vec<Suggestion> = match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<SuggestionsFile>(&text) {
            Ok(f) => f.suggestions,
            Err(e) => {
                crate::runtime_log::warn(&format!("[suggest] 解析失败置空 {}: {}", path.display(), e));
                Vec::new()
            }
        },
        Err(_) => Vec::new(), // 文件不存在是正常首启
    };
    let max_id = list.iter().map(|s| s.id).max().unwrap_or(0);
    NEXT_ID.store(max_id + 1, std::sync::atomic::Ordering::SeqCst);
    // v5.9.13 (老板 9/19 令「删除所有垃圾知识库」): 启动自愈 —
    //   场景性碎片 (q 或 a 命中 ai::textbook_junk_hit) 从 pending/ignored 里清除。
    //   adopted 不动: 那是老板亲手采纳的, 误删权不在程序 (它们进的是 kb_auto, 与本库无关)。
    let before = list.len();
    list.retain(|s| s.status == "adopted"
        || !(crate::ai::textbook_junk_hit(&s.q) || crate::ai::textbook_junk_hit(&s.a)));
    let purged = before - list.len();
    let pending = list.iter().filter(|s| s.status == "pending").count();
    *KB_SUGGESTIONS.write() = list.clone();
    if purged > 0 {
        save_all(&list);
        crate::runtime_log::warn(&format!(
            "[suggest] boot 自愈: 建议库 {} → {} 条 (清除 {} 条场景性碎片: 这图/配图/撤回/时间戳叙述类)",
            before,
            list.len(),
            purged
        ));
    }
    crate::runtime_log::warn(&format!("[suggest] boot: {} 条 pending", pending));
}

/// v5.9.13 准入闸纯函数 (可单测): 这条问法配不配进建议库。
///   下限与 decide_action 同款 (MSG_MIN_CHARS), 指纹闸见 ai::textbook_junk_hit。
pub fn should_capture(msg: &str) -> bool {
    let t = msg.trim();
    if t.chars().count() < MSG_MIN_CHARS {
        return false;
    }
    !crate::ai::textbook_junk_hit(t)
}

/// KB 未命中且真实 AI 回复时调用 (reply_pipeline 挂点)。吞错保回复链路, 无 Err 返回。
pub fn record_miss(msg: &str, reply: &str) {
    // v5.9.13 准入闸 (老板 9/19 令「全部修复」): OCR 占位 / 系统消息 / 场景性碎片
    //   ("这图19:13是电脑版微信界面…" / "转文字”4"" / "[配图]" / "撤回了" / 时间戳+画面叙述)
    //   一律不进建议库 —— 它们当不了知识, 采纳后就是脏 KB, 也是两台 AI 互聊时
    //   互相学习互相复读的正反馈燃料。判据与 RAG 教材洗白同一把尺 (ai::textbook_junk_hit)。
    if !should_capture(msg) {
        return;
    }
    let mut list = KB_SUGGESTIONS.write();
    let action = decide_action(&list, msg, reply);
    match action {
        Agg::Skip => return,
        Agg::Merge(i) => {
            let s = &mut list[i];
            s.count += 1;
            s.a = reply.to_string();
            s.last_seen = now_secs();
        }
        Agg::Push => {
            let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            list.push(Suggestion {
                id,
                q: msg.to_string(),
                a: reply.to_string(),
                count: 1,
                last_seen: now_secs(),
                status: "pending".to_string(),
            });
            prune_pending(&mut list);
        }
    }
    let snapshot = list.clone();
    drop(list);
    save_all(&snapshot);
}

/// 待处理列表: 只 pending, 按 count desc → last_seen desc
pub fn list() -> Vec<Suggestion> {
    let mut out: Vec<Suggestion> = KB_SUGGESTIONS
        .read()
        .iter()
        .filter(|s| s.status == "pending")
        .cloned()
        .collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then(b.last_seen.cmp(&a.last_seen)));
    out
}

/// 采纳: LLM 生成检索关键词 → kb_auto_add → 落盘, 返回自动 KB 总数
pub fn adopt(id: i64) -> Result<usize, String> {
    use crate::ai::{self, AiRequest};
    // 1) 取 pending 条目 (先只读定位, 再改状态)
    let (q, a) = {
        let rd = KB_SUGGESTIONS.read();
        match rd.iter().find(|s| s.id == id && s.status == "pending") {
            Some(s) => (s.q.clone(), s.a.clone()),
            None => return Err(format!("建议不存在或已处理: {}", id)),
        }
    };
    // 2) LLM 生成关键词 (仅采纳时调一次)
    let req = AiRequest {
        query: format!(
            "客户问题: {}\n从客户口语角度给出3-6个该问题的检索变体词(微信里客户真实会打的词, 长短搭配、从长到短), 只输出逗号分隔的关键词本身, 不要编号不要句子",
            q
        ),
        persona: "你是关键词提取器, 只输出逗号分隔关键词".to_string(),
        chat_id: "kb_suggest".to_string(),
        reply_style: "warm".to_string(),
        ai_name: "小智".to_string(),
        images: vec![],
        context_user_text: None,
        kb_answer: None,
    };
    let keywords: Vec<String> = match ai::AI_CLIENT.ai_call_media(req) {
        Ok(r) => {
            let kws = parse_keywords(&r.text);
            if kws.is_empty() {
                crate::runtime_log::warn(&format!("[suggest] adopt {} LLM 关键词为空, 降级 q 前缀", id));
                vec![q.chars().take(12).collect()]
            } else {
                kws
            }
        }
        Err(e) => {
            crate::runtime_log::warn(&format!("[suggest] adopt {} LLM 失败降级 q 前缀: {}", id, e));
            vec![q.chars().take(12).collect()]
        }
    };
    // 3) 入自动 KB (内存 KB_AUTO 唯一事实源, save 仅序列化)
    let entry = crate::kb::KbEntry {
        q: q.clone(),
        a,
        keywords,
        category: "采纳建议".to_string(),
        priority: 7,
        source: "auto".to_string(),
        created_at: now_secs(),
        checked_at: 0,
        source_ref: format!("suggest:{}", id),
        scope: crate::kb::default_scope(),
    };
    crate::kb::kb_auto_add(entry)?;
    let auto_path = crate::screenshot::data_path("kb_auto.json");
    crate::kb::kb_auto_save(&auto_path.to_string_lossy())?;
    // 4) status=adopted → 写盘
    {
        let mut w = KB_SUGGESTIONS.write();
        if let Some(s) = w.iter_mut().find(|s| s.id == id) {
            s.status = "adopted".to_string();
        }
        let snapshot = w.clone();
        drop(w);
        save_all(&snapshot);
    }
    Ok(crate::kb::kb_auto_count())
}

/// 忽略: status=ignored → 写盘
pub fn ignore(id: i64) -> Result<(), String> {
    let mut w = KB_SUGGESTIONS.write();
    match w.iter_mut().find(|s| s.id == id) {
        Some(s) => {
            s.status = "ignored".to_string();
            let snapshot = w.clone();
            drop(w);
            save_all(&snapshot);
            Ok(())
        }
        None => Err(format!("建议不存在: {}", id)),
    }
}

// ====== 单测 (纯逻辑, 无 exe 相对 IO — 参照 kb_pack tests 风格) ======

#[cfg(test)]
mod tests {
    use super::*;

    fn sug(id: i64, q: &str, status: &str, count: u32, last_seen: i64) -> Suggestion {
        Suggestion { id, q: q.into(), a: "答".into(), count, last_seen, status: status.into() }
    }

    #[test]
    fn jaccard_basic() {
        let a: Vec<String> = ["你", "好", "吗"].iter().map(|s| s.to_string()).collect();
        let b: Vec<String> = ["你", "好", "呀"].iter().map(|s| s.to_string()).collect();
        // 交集 {你,好}=2, 并集 {你,好,吗,呀}=4 → 0.5
        assert!((jaccard(&a, &b) - 0.5).abs() < 1e-9);
        assert!((jaccard(&a, &a) - 1.0).abs() < 1e-9);
        assert_eq!(jaccard(&[], &[]), 0.0);
    }

    #[test]
    fn decide_skip_short_and_image() {
        let st: Vec<Suggestion> = vec![];
        // <4 字
        assert_eq!(decide_action(&st, "在吗", "回复"), Agg::Skip);
        // 图片占位
        assert_eq!(decide_action(&st, "[图片消息] 这个怎么样", "回复"), Agg::Skip);
        // 空回复
        assert_eq!(decide_action(&st, "这个产品多少钱", "   "), Agg::Skip);
    }

    #[test]
    fn decide_skip_when_units_too_few() {
        let st: Vec<Suggestion> = vec![];
        // 全虚词 → coverage_units 过滤后 <2
        assert_eq!(decide_action(&st, "是的了吗", "回复内容"), Agg::Skip);
    }

    #[test]
    fn decide_merge_vs_push() {
        let st = vec![sug(1, "这个产品多少钱啊", "pending", 1, 100)];
        // 高相似问法 → Merge(0)
        let m = decide_action(&st, "这个产品多少钱呢", "新回复");
        assert!(matches!(m, Agg::Merge(0)), "应聚合到 idx0, 实得 {:?}", m);
        // 无关问法 → Push
        let p = decide_action(&st, "你们的发货时间是几天", "另回复");
        assert_eq!(p, Agg::Push);
    }

    #[test]
    fn decide_skip_ignored_high_sim() {
        let st = vec![sug(1, "这个产品多少钱啊", "ignored", 1, 100)];
        let d = decide_action(&st, "这个产品多少钱呢", "回复");
        assert_eq!(d, Agg::Skip);
    }

    #[test]
    fn prune_evicts_oldest_pending() {
        let mut list: Vec<Suggestion> = (0..=MAX_PENDING)
            .map(|i| sug(i as i64, &format!("问法{}", i), "pending", 1, 1000 + i as i64))
            .collect();
        // 混入一条 adopted (不应被淘汰)
        list.push(sug(9999, "已采纳的", "adopted", 1, 0));
        let removed = prune_pending(&mut list);
        assert_eq!(removed, 1, "101 条 pending 应淘汰 1");
        assert_eq!(list.iter().filter(|s| s.status == "pending").count(), MAX_PENDING);
        // 最老 (last_seen=1000) 被淘汰
        assert!(!list.iter().any(|s| s.q == "问法0"));
        // adopted 保留
        assert!(list.iter().any(|s| s.q == "已采纳的"));
    }

    #[test]
    fn suggestions_file_roundtrip() {
        let f = SuggestionsFile {
            suggestions: vec![sug(1, "多少钱", "pending", 2, 123), sug(2, "发货", "ignored", 1, 456)],
        };
        let json = serde_json::to_string(&f).unwrap();
        let back: SuggestionsFile = serde_json::from_str(&json).unwrap();
        assert_eq!(back.suggestions.len(), 2);
        assert_eq!(back.suggestions[0].q, "多少钱");
        assert_eq!(back.suggestions[1].status, "ignored");
    }

    #[test]
    fn parse_keywords_splits_and_caps() {
        let kws = parse_keywords(" 多少钱,价格, 价位、贵不贵\ncheap, 费用 ,");
        // , ， \n 切分, 、/空格/尾逗号产生空串被过滤, 上限 6
        assert_eq!(kws, vec!["多少钱", "价格", "价位、贵不贵", "cheap", "费用"]);
        assert!(parse_keywords("   ").is_empty());
        let many = parse_keywords("a,b,c,d,e,f,g,h");
        assert_eq!(many.len(), 6);
    }

    #[test]
    fn adopted_not_in_list() {
        // 用独立局部逻辑验证 list 语义: adopted 条目不应出现在 pending 视图
        let all = vec![sug(1, "a", "pending", 1, 10), sug(2, "b", "adopted", 1, 20)];
        let pending: Vec<_> = all.iter().filter(|s| s.status == "pending").collect();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, 1);
    }

    #[test]
    fn should_capture_blocks_junk_and_short() {
        // v5.9.13 准入闸 (老板 9/19 令): 真机 9/19 教材池原样样本不许再被抓取
        for junk in [
            "这图19:13是电脑版微信界面,",
            "转文字\"9\"",
            "你看看我的这一段录像\n[配图]",
            "\"王某\"撤回了一条消息",
        ] {
            assert!(!should_capture(junk), "垃圾问法必须拒收: {}", junk);
        }
        // 太短拒收 (与 decide_action 下限一致)
        assert!(!should_capture("嗯"));
        assert!(!should_capture("  "));
        // 正常问题放行
        for ok in ["多少钱包邮", "发什么快递呀", "架子怎么安装"] {
            assert!(should_capture(ok), "正常问法被误杀: {}", ok);
        }
    }
}
