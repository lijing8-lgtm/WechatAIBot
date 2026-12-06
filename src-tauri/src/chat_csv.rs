// chat_csv.rs — 聊天 CSV 导入解析 (老板 12-05 拍板两段式蒸馏架构的第二段入口)
//
// 管线: 独立导出 exe (wecom-chat-export-archiver 等) 只出原始 CSV, 零登录不碰微信;
//       本模块纯解析: CSV → 会话分组 → (客户问, 商家答) 对; LLM 蒸馏在 qa_distill.rs,
//       产物走 fact_card 核对向导 (kb_pending.json → 商家逐条盖章 → kb_auto.json)。
//
// CSV 形态 (2026-12-05 实测 wecom-20261205-181551.csv):
//   UTF-8 带 BOM; 表头 6 列: 会话,发送人,正文,附件,消息类型,时间; 5 列 (无附件) 兼容;
//   行序**不保证按时间** (实测同会话 10:14:45 排在 10:14:25 前) → 会话内按时间列重排;
//   正文含逗号/换行时带双引号包裹 (RFC4180), "" 转义字面引号。
//
// 铁律: 客户正文/发送人绝不进 Err 串 (项目红线); 异常行只回行号+代号, 由调用方 warn 落日志。

/// 一条保留下来的文字消息 (已过滤占位/系统行; ts 为原文 "YYYY-MM-DD HH:MM:SS" 形态)
#[derive(Clone, Debug)]
pub struct ChatMessage {
    pub sender: String,
    pub text: String,
    pub is_self: bool,
    pub ts: String,
    /// 原文件行号 (1 基, 表头算 1) — 异常行报错用, 不含内容
    pub row: usize,
}

/// 按会话分组后的聊天 (保持首现顺序; 会话内按时间升序)
#[derive(Clone, Debug)]
pub struct ChatSession {
    pub name: String,
    pub messages: Vec<ChatMessage>,
}

/// 一组配好的问答对 (客户连续发言=问, 紧随的本人连续发言=答)
#[derive(Clone, Debug, PartialEq)]
pub struct QaPair {
    pub question: String,
    pub answer: String,
}

/// 扫描统计 (chat_csv_scan 返回给前端勾选用; 不含任何消息原文)
#[derive(Clone, Debug, serde::Serialize)]
pub struct SessionStat {
    pub name: String,
    /// 保留的文字消息条数
    pub msgs: usize,
    /// 保留原文总字数 (计费口径: ceil(chars/500) 条)
    pub chars: u64,
    /// 就地配出的问答对数 (LLM 蒸馏还会再筛, 这是上限)
    pub qa_pairs: usize,
    /// 是否含本人发言 (false = 蒸不出问答, 前端默认不勾)
    pub has_self: bool,
}

/// 解析产物 (会话 + 异常行清单)
#[derive(Clone, Debug, Default)]
pub struct ParseOutcome {
    pub sessions: Vec<ChatSession>,
    /// (行号, 代号) — 代号: "col" 列数不足 / "hdr" 表头缺列; 绝不携带正文
    pub bad_rows: Vec<(usize, &'static str)>,
}

// ============ 占位/系统行过滤 (移植历史 wx_distill::keep_message, 实测口径) ============

/// 占位类消息 (非文本 or 微信系统占位), 蒸馏只看真实文字
const NOISE_TOKENS: [&str; 14] = [
    "[图片]", "[表情]", "[视频]", "[语音]", "[文件]", "[链接]", "[转账]", "[红包]", "[拍一拍]",
    "[小程序]", "[卡片]", "[位置]", "[音乐]", "[歌名]",
];

/// 判断一条 (文本类型) 消息正文是否值得进蒸馏语料 (纯函数)
pub fn keep_text(content: &str) -> bool {
    let c = content.trim();
    if c.is_empty() {
        return false;
    }
    for t in NOISE_TOKENS.iter() {
        if c.contains(t) {
            return false;
        }
    }
    // 撤回/系统提示类
    if c.contains("撤回了一条消息") || c.starts_with("你已添加了") || c.starts_with("以上是打招呼") {
        return false;
    }
    true
}

// ============ RFC4180 CSV 解析 (手写状态机, 项目无 csv 依赖不加新依赖) ============

/// 解析 CSV 全部记录 → [(行号, 字段数组)]。行号含表头 (1 基)。
/// 容错: UTF-8 BOM 由调用方剥离; 引号内逗号/换行/"" 转义; \r\n 与 \n 混排。
pub fn parse_csv_records(input: &str) -> Vec<(usize, Vec<String>)> {
    let mut out: Vec<(usize, Vec<String>)> = Vec::new();
    let mut field = String::new();
    let mut record: Vec<String> = Vec::new();
    let mut in_quotes = false;
    let mut row = 1usize;
    let mut any_char_in_row = false;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                // "" → 字面引号; 单个 " → 出引号 (后随字符按普通字段处理)
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => {
                in_quotes = true;
                any_char_in_row = true;
            }
            ',' => {
                record.push(std::mem::take(&mut field));
                any_char_in_row = true;
            }
            '\n' => {
                record.push(std::mem::take(&mut field));
                out.push((row, std::mem::take(&mut record)));
                row += 1;
                any_char_in_row = false;
            }
            '\r' => { /* \r\n 与裸 \r 都并入换行处理: \n 到来时收行; 行尾裸 \r 丢弃 */ }
            _ => {
                field.push(c);
                any_char_in_row = true;
            }
        }
    }
    if any_char_in_row || !field.is_empty() || !record.is_empty() {
        record.push(field);
        out.push((row, record));
    }
    out
}

// ============ 主入口: CSV 文本 → 会话 → 统计/问答对 ============

/// 列索引 (按表头名定位, 兼容列序变化)
struct Cols {
    session: usize,
    sender: usize,
    text: usize,
    ts: usize,
    msg_type: usize,
}

fn locate_cols(header: &[String]) -> Option<Cols> {
    let find = |name: &str| header.iter().position(|h| h.trim() == name);
    let c = Cols {
        session: find("会话")?,
        sender: find("发送人")?,
        text: find("正文")?,
        ts: find("时间")?,
        msg_type: find("消息类型")?,
    };
    Some(c)
}

/// 本人名字集合 (trim + 非空过滤)
pub fn self_name_set(self_names: &[String]) -> std::collections::HashSet<String> {
    self_names
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// CSV 全文 → 会话列表 (解析失败=表头不对时 Err, 文案不含任何正文)
pub fn parse_chat_csv(csv_str: &str, self_names: &[String]) -> Result<ParseOutcome, String> {
    let input = csv_str.trim_start_matches('\u{feff}');
    let records = parse_csv_records(input);
    let Some((_, header)) = records.first() else {
        return Err("CSV 是空的, 请确认导出的文件完整".into());
    };
    let Some(cols) = locate_cols(header) else {
        return Err(
            "CSV 表头不对: 需要包含「会话」「发送人」「正文」「消息类型」「时间」列 (导出工具默认表头即合规)".into(),
        );
    };
    let need = [cols.session, cols.sender, cols.text, cols.ts, cols.msg_type]
        .into_iter()
        .max()
        .unwrap_or(0);
    let selfs = self_name_set(self_names);

    let mut outcome = ParseOutcome::default();
    let mut idx_of: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut seq: usize = 0; // 时间并列时的稳定序 (按原行序)
    for (row, fields) in records.iter().skip(1) {
        if fields.len() <= need {
            outcome.bad_rows.push((*row, "col"));
            continue;
        }
        let msg_type = fields[cols.msg_type].trim();
        let text = fields[cols.text].trim();
        // 只收文本消息; 占位/系统行静默跳过 (不算异常行)
        if msg_type.contains("文本") && keep_text(text) {
            let sender = fields[cols.sender].trim().to_string();
            let msg = ChatMessage {
                is_self: !sender.is_empty() && selfs.contains(&sender),
                sender,
                text: text.to_string(),
                ts: fields[cols.ts].trim().to_string(),
                row: *row,
            };
            let name = fields[cols.session].trim().to_string();
            let si = match idx_of.get(&name) {
                Some(&i) => i,
                None => {
                    let i = outcome.sessions.len();
                    idx_of.insert(name.clone(), i);
                    outcome.sessions.push(ChatSession { name, messages: Vec::new() });
                    i
                }
            };
            seq += 1;
            // 挂原始顺序号到 ts 排序用 (借用 row 字段不够稳, 直接在排序时带索引)
            outcome.sessions[si].messages.push(ChatMessage { row: seq, ..msg });
        }
    }
    // 会话内按时间升序 (行序不可信); 时间并列/缺失按原文件顺序 (seq)
    for s in outcome.sessions.iter_mut() {
        s.messages.sort_by(|a, b| a.ts.cmp(&b.ts).then(a.row.cmp(&b.row)));
    }
    Ok(outcome)
}

// ============ 问答配对 (纯规则, LLM 只负责从配好的对里提炼) ============

/// 问答对最短长度: 问题/答案 ≥2 字 (只滤「嗯→好」这类单字噪声对)。
///   ⚠ 不可再抬: 「多少钱」「在吗」这类 2-3 字问题是真实高频问法, 答案恰是知识库最值钱的内容
///   (连续客户发言会先合并成一问, 合并后单独成对才判短)。LLM 侧还有「提不出就返回空数组」兜底。
const MIN_Q_CHARS: usize = 2;
const MIN_A_CHARS: usize = 2;

fn chars_of(s: &str) -> usize {
    s.chars().count()
}

/// 单会话消息 → 问答对: 连续非本人 = 客户问, 紧随的连续本人发言 = 商家答;
/// 会话开头没等商家回就结束的半截问、本人抢答前的独白都不成对。
pub fn build_qa_pairs(session: &ChatSession) -> Vec<QaPair> {
    let mut pairs = Vec::new();
    let mut cur_q: Vec<String> = Vec::new();
    let mut cur_a: Vec<String> = Vec::new();
    let mut in_answer = false;
    for m in session.messages.iter() {
        if m.is_self {
            cur_a.push(m.text.clone());
            in_answer = true;
        } else {
            if in_answer && !cur_q.is_empty() {
                // 问+答齐了 → 收一对, 开启下一轮
                flush_pair(&mut pairs, &cur_q, &cur_a);
                cur_q.clear();
                cur_a.clear();
            }
            // 答完又来客户消息: 新问题开始; 开头连续客户消息: 累积为同一问
            in_answer = false;
            cur_q.push(m.text.clone());
        }
    }
    // 收尾: 文件结束在本人发言后 → 最后一对
    if in_answer && !cur_q.is_empty() {
        flush_pair(&mut pairs, &cur_q, &cur_a);
    }
    pairs
}

fn flush_pair(pairs: &mut Vec<QaPair>, q: &[String], a: &[String]) {
    let question = q.join("\n").trim().to_string();
    let answer = a.join("\n").trim().to_string();
    if chars_of(&question) >= MIN_Q_CHARS && chars_of(&answer) >= MIN_A_CHARS {
        pairs.push(QaPair { question, answer });
    }
}

/// 会话 → 扫描统计 (不含任何原文, 可直接给前端)
pub fn session_stat(session: &ChatSession) -> SessionStat {
    let chars: u64 = session.messages.iter().map(|m| chars_of(&m.text) as u64).sum();
    let qa_pairs = build_qa_pairs(session).len();
    let has_self = session.messages.iter().any(|m| m.is_self);
    SessionStat {
        name: session.name.clone(),
        msgs: session.messages.len(),
        chars,
        qa_pairs,
        has_self,
    }
}

/// 选中会话的原文总字数 (计费口径)
pub fn selected_chars(sessions: &[ChatSession], selected: &[String]) -> u64 {
    sessions
        .iter()
        .filter(|s| selected.iter().any(|n| n == &s.name))
        .map(|s| s.messages.iter().map(|m| chars_of(&m.text) as u64).sum::<u64>())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(csv: &str, selfs: &[&str]) -> ParseOutcome {
        let names: Vec<String> = selfs.iter().map(|s| s.to_string()).collect();
        parse_chat_csv(csv, &names).expect("parse ok")
    }

    const HDR6: &str = "\u{feff}会话,发送人,正文,附件,消息类型,时间\n";
    const HDR5: &str = "会话,发送人,正文,消息类型,时间\n";

    #[test]
    fn test_parse_6col_and_session_group() {
        let csv = format!(
            "{HDR6}甲店,李工,这款有两色,,文本,2026-12-05 10:00:00\n\
             甲店,张三,白色的有吗,,文本,2026-12-05 09:59:00\n\
             乙店,李工,有的,,文本,2026-12-05 11:00:00\n\
             甲店,张三,那价格呢,,文本,2026-12-05 09:59:30\n"
        );
        let o = parse(&csv, &["李工"]);
        assert_eq!(o.sessions.len(), 2, "按会话列分组");
        assert_eq!(o.sessions[0].name, "甲店");
        assert_eq!(o.bad_rows, Vec::<(usize, &str)>::new());
        let jia = &o.sessions[0].messages;
        assert_eq!(jia.len(), 3);
        // 行序乱 → 会话内按时间重排: 09:59:00 < 09:59:30 < 10:00:00
        assert_eq!(jia[0].text, "白色的有吗");
        assert_eq!(jia[1].text, "那价格呢");
        assert_eq!(jia[2].text, "这款有两色");
        assert!(jia[2].is_self);
        assert!(!jia[0].is_self);
    }

    #[test]
    fn test_parse_5col_no_attachment() {
        // 5 列表头 + 5 字段数据行 (无附件列)
        let csv = format!("{HDR5}店A,我本人,你好呀,文本,2026-12-05 10:00:00\n");
        let o = parse(&csv, &["我本人"]);
        assert_eq!(o.sessions.len(), 1);
        assert_eq!(o.sessions[0].messages.len(), 1);
        assert!(o.sessions[0].messages[0].is_self);
    }

    #[test]
    fn test_quoted_field_with_comma_newline_and_escape() {
        let csv = format!(
            "{HDR6}店A,客户,\"含,逗号\",,文本,2026-12-05 10:00:00\n\
             店A,商家,\"多行\n正文\",\"a.png\",图片,2026-12-05 10:01:00\n\
             店A,商家,\"说\"\"引号\"\"话\",,文本,2026-12-05 10:02:00\n"
        );
        let o = parse(&csv, &["商家"]);
        let m = &o.sessions[0].messages;
        assert_eq!(m[0].text, "含,逗号");
        // 图片类型不进语料 (即使正文被引号包了多行)
        assert_eq!(m.len(), 2, "图片行应被滤掉");
        assert_eq!(m[1].text, "说\"引号\"话");
    }

    #[test]
    fn test_bom_and_crlf() {
        // BOM 剥离 + \r\n 行尾 + 5 列数据行
        let csv = "\u{feff}会话,发送人,正文,消息类型,时间\r\n店B,李工,好嘞马上发,文本,2026-12-05 10:00:00\r\n";
        let o = parse(csv, &["李工"]);
        assert_eq!(o.sessions.len(), 1);
        assert_eq!(o.sessions[0].messages[0].text, "好嘞马上发");
        assert!(o.sessions[0].messages[0].is_self);
    }

    #[test]
    fn test_noise_and_system_rows_skipped() {
        let csv = format!(
            "{HDR6}店C,客户,[图片],x.png,图片,2026-12-05 10:00:00\n\
             店C,客户,,时间戳占位,文本,2026-12-05 10:00:01\n\
             店C,客户,张三撤回了一条消息,,文本,2026-12-05 10:00:02\n\
             店C,客户,这个多少钱,,文本,2026-12-05 10:00:03\n"
        );
        let o = parse(&csv, &["商家"]);
        assert_eq!(o.sessions[0].messages.len(), 1, "只有「这个多少钱」留下");
        assert!(o.bad_rows.is_empty(), "空正文行属静默跳过, 不算异常行");
    }

    #[test]
    fn test_bad_header_rejected_without_content() {
        let e = parse_chat_csv("name,sender,text\n", &[]).unwrap_err();
        assert!(e.contains("表头"), "中文人话报错: {e}");
        assert!(parse_chat_csv("", &[]).unwrap_err().contains("空"));
    }

    #[test]
    fn test_short_column_rows_reported() {
        let csv = format!("{HDR6}店D,客户,缺列行,文本\n店D,客户,这个能便宜点吗,,文本,2026-12-05 10:00:00\n");
        let o = parse(&csv, &["商家"]);
        assert_eq!(o.bad_rows.len(), 1);
        assert_eq!(o.bad_rows[0], (2, "col"));
        assert_eq!(o.sessions[0].messages.len(), 1);
    }

    #[test]
    fn test_qa_pairing_basic() {
        let mk = |sender: &str, text: &str, is_self: bool| ChatMessage {
            sender: sender.into(),
            text: text.into(),
            is_self,
            ts: String::new(),
            row: 0,
        };
        let s = ChatSession {
            name: "店E".into(),
            messages: vec![
                mk("客", "在吗", false), // 开场白会与紧随的真实问题合并成一问
                mk("客", "白色还有货吗", false),
                mk("我", "有的", true),
                mk("我", "今天就能发", true),
                mk("客", "多少钱", false), // 3 字高价值问题, MIN_Q=2 必须保住
                mk("我", "219900", true),
            ],
        };
        let pairs = build_qa_pairs(&s);
        assert_eq!(pairs.len(), 2, "开场白并入真实问题 + 多少钱独立成对: {:?}", pairs);
        assert_eq!(pairs[0].question, "在吗\n白色还有货吗");
        assert_eq!(pairs[0].answer, "有的\n今天就能发");
        assert_eq!(pairs[1].question, "多少钱");
        assert_eq!(pairs[1].answer, "219900");
    }

    #[test]
    fn test_qa_pairing_drops_single_char_noise() {
        let mk = |text: &str, is_self: bool| ChatMessage {
            sender: String::new(),
            text: text.into(),
            is_self,
            ts: String::new(),
            row: 0,
        };
        // 单字噪声对 (嗯→好) 被最短长度滤掉
        let s = ChatSession {
            name: "店I".into(),
            messages: vec![mk("嗯", false), mk("好", true)],
        };
        assert!(build_qa_pairs(&s).is_empty(), "单字噪声对必须滤掉");
    }

    #[test]
    fn test_qa_pairing_trailing_and_opening_runs() {
        let mk = |text: &str, is_self: bool| ChatMessage {
            sender: String::new(),
            text: text.into(),
            is_self,
            ts: String::new(),
            row: 0,
        };
        // 开头客户连发 3 条 = 一问; 结尾商家答完收尾
        let s = ChatSession {
            name: "店F".into(),
            messages: vec![
                mk("发顺丰吗", false),
                mk("多久到", false),
                mk("急用", false),
                mk("顺丰, 明天到", true),
            ],
        };
        let pairs = build_qa_pairs(&s);
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].question, "发顺丰吗\n多久到\n急用");
        assert_eq!(pairs[0].answer, "顺丰, 明天到");

        // 只有客户问没答 → 0 对
        let s2 = ChatSession { name: "g".into(), messages: vec![mk("这个能用吗", false)] };
        assert!(build_qa_pairs(&s2).is_empty());
        // 只有商家独白 → 0 对
        let s3 = ChatSession { name: "g".into(), messages: vec![mk("欢迎光临", true)] };
        assert!(build_qa_pairs(&s3).is_empty());
    }

    #[test]
    fn test_session_stat_and_selected_chars() {
        let mk = |text: &str, is_self: bool| ChatMessage {
            sender: String::new(),
            text: text.into(),
            is_self,
            ts: String::new(),
            row: 0,
        };
        let a = ChatSession {
            name: "店G".into(),
            messages: vec![mk("这个多少钱一台", false), mk("100 元", true)],
        };
        let b = ChatSession { name: "店H".into(), messages: vec![mk("好的谢谢", false)] };
        let sa = session_stat(&a);
        assert_eq!(sa.msgs, 2);
        assert_eq!(sa.chars, 12, "「这个多少钱一台」=7 + 「100 元」=5");
        assert_eq!(sa.qa_pairs, 1);
        assert!(sa.has_self);
        let sb = session_stat(&b);
        assert!(!sb.has_self);
        assert_eq!(sb.qa_pairs, 0);
        let both = vec![a, b];
        assert_eq!(selected_chars(&both, &["店G".to_string()]), 12);
        assert_eq!(selected_chars(&both, &[]), 0);
    }

    #[test]
    fn test_keep_text() {
        assert!(keep_text("这个多少钱"));
        assert!(!keep_text("  "));
        assert!(!keep_text("[图片]"));
        assert!(!keep_text("你撤回了一条消息"));
        assert!(!keep_text("你已添加了张三，可以开始聊天了"));
    }

    #[test]
    fn test_parse_csv_records_edge_cases() {
        // 尾行无换行
        let r = parse_csv_records("a,b\nc,d");
        assert_eq!(r.len(), 2);
        assert_eq!(r[1].1, vec!["c", "d"]);
        // 引号内换行不折行, 行号按物理行计
        let r2 = parse_csv_records("x,\"y\nz\",w\n");
        assert_eq!(r2.len(), 1);
        assert_eq!(r2[0].0, 1);
        assert_eq!(r2[0].1, vec!["x", "y\nz", "w"]);
        // 空输入
        assert!(parse_csv_records("").is_empty());
        assert!(parse_csv_records("\n\n").len() <= 3, "空行不 panic");
    }

    /// 真实导出文件冒烟 (2026-12-05 企微导出实测样): 文件在本机才跑, 其他机器静默跳过。
    /// 只断言行数/会话规模等统计面, 不 assert 任何正文内容 (正文不进测试断言)。
    #[test]
    fn test_real_export_smoke_if_present() {
        let candidate = "E:\\Zcode数据\\.zcode\\workspace\\draft-6cd34369-def4-4de7-be63-6100aacb263a\\tmp-wecom-verify\\serverData\\exports\\wecom-20261205-181551.csv";
        let Ok(csv) = std::fs::read_to_string(candidate) else {
            return; // 本机没有实测样 → 跳过 (不红 CI)
        };
        let names: Vec<String> = vec!["李工".into()];
        let o = parse_chat_csv(&csv, &names).expect("真实导出必须能解析");
        let total_msgs: usize = o.sessions.iter().map(|s| s.messages.len()).sum();
        assert!(o.sessions.len() >= 10, "真实样应有几十个会话, 实际 {}", o.sessions.len());
        assert!(total_msgs >= 1000, "真实样应有上千条文字消息, 实际 {}", total_msgs);
        assert!(o.bad_rows.len() < total_msgs / 10, "异常行占比过高: {}", o.bad_rows.len());
        let stats: Vec<SessionStat> = o.sessions.iter().map(session_stat).collect();
        assert!(stats.iter().any(|s| s.has_self && s.qa_pairs > 0), "真实样应有可蒸馏会话");
    }
}
