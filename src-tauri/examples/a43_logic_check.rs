// A43 全量逻辑验证 (example 形态绕过 test harness 缺 manifest 的环境问题)
//   v5.39.2 (老板 9/11 拍板): 砍价让利授权模块整体删除, 原第 1 节 discount_prompt_block 三态检验随之移除
//   1) KbMatcher 关键词双路命中
//   2) 微客AI销售 KB 语料命中率检验 (老板 9/5 任务: 用微客AI接待潜在客户)
use wechat_ai_bot_lib::kb_matcher::{KbEntry, KbMatcher};

fn main() {
    let mut pass = 0u32;
    let mut fail = 0u32;

    // ============ 1. KbMatcher 关键词命中 ============
    let entries = vec![KbEntry {
        id: 1, question: "你们几点下班".into(), answer: "晚上九点".into(),
        keywords: "几点,下班".into(), hit_count: 0, ref_text: String::new(), stamped: false, kb_source_ref: String::new(), scope: "shared".into(),
    }];
    let hits = KbMatcher::search(&entries, "几点关门啊", 3);
    if !hits.is_empty() && hits[0].score >= 0.6 { pass += 1; println!("1 关键词命中: PASS (score={:.2})", hits[0].score); } else { fail += 1; println!("1 关键词命中: FAIL"); }

    // ============ 2. 微客AI销售 KB 语料检验 ============
    // KB 与 C:/WechatAI-Diag/data/kb_general.json 同步 (销售接待知识)
    let kb_json = std::fs::read_to_string("C:/WechatAI-Diag/data/kb_general.json").expect("read kb_general.json");
    let kb: serde_json::Value = serde_json::from_str(&kb_json).expect("parse kb");
    let entries: Vec<KbEntry> = kb["entries"].as_array().expect("entries").iter().enumerate().map(|(i, e)| KbEntry {
        id: i as i64,
        question: e["q"].as_str().unwrap_or("").into(),
        answer: e["a"].as_str().unwrap_or("").into(),
        keywords: e["keywords"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(",")).unwrap_or_default(),
        hit_count: 0, ref_text: String::new(), stamped: false, kb_source_ref: format!("kb_general:{}", i), scope: "shared".into(),
    }).collect();
    println!("\n2. 销售 KB 共 {} 条, 语料检验:", entries.len());

    // (模拟客户问法, 期望命中条目关键词, 最低分)
    let corpus: Vec<(&str, &str, f64)> = vec![
        ("多少钱怎么卖", "价格", 0.35),
        ("有什么功能", "功能", 0.35),
        ("会不会封号啊", "封号", 0.35),
        ("怎么安装", "安装", 0.35),
        ("能试用吗", "试用", 0.35),
        ("知识库怎么弄", "知识库", 0.35),
        ("聊天记录安全吗", "隐私", 0.35),
        ("用的什么ai模型", "模型", 0.35),
        ("电脑要一直开着吗", "开机", 0.35),
        ("能发产品资料给客户吗", "发送", 0.35),
    ];
    let mut hit_cnt = 0;
    for (q, kw_expect, min_score) in &corpus {
        let hits = KbMatcher::search(&entries, q, 3);
        let ok = hits.iter().any(|h| h.score >= *min_score && (h.entry.keywords.contains(kw_expect) || h.entry.question.contains(kw_expect)));
        if ok { hit_cnt += 1; println!("   {:<18} → 命中 [{:.2}] {}", q, hits[0].score, hits[0].entry.question); }
        else { println!("   {:<18} → ✗ 未命中关键词 '{}'", q, kw_expect); }
    }
    println!("   语料命中: {}/{}", hit_cnt, corpus.len());
    if hit_cnt >= 8 { pass += 1; println!("2 销售KB语料: PASS (≥8/10)"); } else { fail += 1; println!("2 销售KB语料: FAIL ({}/10, 需≥8)", hit_cnt); }

    println!("\n=== 结果: PASS {} / FAIL {} ===", pass, fail);
    if fail > 0 { std::process::exit(1); }
}
