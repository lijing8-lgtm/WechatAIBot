// CRM 会话画像 - 老板 8/24 21:36+ 拍"CRM 会话画像需要"
// 竞品 WePulse 有"AI 生成画像 + 用户补充画像"双栏, 我们补上
// 数据: data/profiles/{sanitized_chat_id}.json
//   {
//     "chat_id": "wechat:张沐恬",
//     "ai_profile": "AI 自动生成的画像 (服务端统一模型总结, 9/13 实锤 qwen3.7-flash)",
//     "user_profile": "老板手动补充的画像",
//     "ledger": [ {"topic":"架子安装","status":"已办结","note":"客户原话","updated_at":0,"cooldown_until":0} ],
//     "updated_at": 0,
//     "message_count": 0
//   }
// AI 生成时机: 每次主循环 AI 回复后异步调 LLM 总结 (不阻塞主流程)
// 台账 (9/13 老板拍板"拟人化记账"四件套): 回话即记账 — 主回复 LLM 顺手输出 ⟦记⟧ 行,
//   发送前 extract_ledger_line 剥离入账; 已办结事项永不再主动提; "事不过三"冷却防死缠。
//   全程零新增 LLM 调用。
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

const PROFILES_DIR: &str = "data/profiles";

pub const LEDGER_ACTIVE: &str = "进行中";
pub const LEDGER_DONE: &str = "已办结";
pub const LEDGER_REJECTED: &str = "已拒绝";

/// 记事行记号: 正常对话绝不会出现的符号对, 宽松剥离双保险的关键
pub const LEDGER_MARK: &str = "⟦记⟧";

/// 客户事项台账条目 — 拟人"办事账本": 这事办到哪一步了
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LedgerEntry {
    pub topic: String,
    pub status: String, // LEDGER_ACTIVE / LEDGER_DONE / LEDGER_REJECTED
    #[serde(default)]
    pub note: String, // 客户原话依据
    #[serde(default)]
    pub updated_at: i64,
    /// 事不过三冷却 (unix 秒): 连追 3 轮客户没接 → 先放下, 到点自动恢复跟进
    #[serde(default)]
    pub cooldown_until: i64,
}

impl LedgerEntry {
    pub fn is_closed(&self) -> bool {
        self.status == LEDGER_DONE || self.status == LEDGER_REJECTED
    }
    pub fn in_cooldown(&self, now: i64) -> bool {
        now < self.cooldown_until
    }
}

/// v5.9.28 (老板 9/24 P1): 进行中条目多久没更新就**不再注入**提示词。
///
/// 真机根因: `wechat_老婆.json` 的 ledger 里有一条 9/17 记的 `吃饭/进行中`,
/// 因为账本没有时效, 它一路以"客户手头的事"注入到 9/24 (卡了 6.4 天),
/// AI 于是深夜 23:00 还在追问"晚上吃什么""饭给你保温着"。
///
/// 取值 12 小时: 一顿饭/一次上门这类日常事由隔夜+半个白天没动静就不该再念叨;
/// 又留足跨夜余量("晚上定的事明早接着办"仍算手头的事)。
/// 注意**不清数据、不改状态** —— 只是这一轮不注入; 对方哪天重提, 记事项会把
/// updated_at 刷新回来, 自然恢复跟进。
pub const LEDGER_STALE_SECS: i64 = 12 * 3600;

/// 该条目是否已"过期"到不该再往提示词里注入。
///   判据用 updated_at (账本最近一次推进的时刻), 不是 cooldown_until ——
///   冷却管的是"连追 3 轮先闭嘴 2 小时", 这里管的是"这事早已翻篇"。
///   updated_at=0 (旧数据缺字段) 视为过期: 与其拿一条无时间依据的事去打扰客户, 不如不注入。
pub fn is_ledger_stale(e: &LedgerEntry, now: i64) -> bool {
    if e.updated_at <= 0 {
        return true;
    }
    now.saturating_sub(e.updated_at) > LEDGER_STALE_SECS
}

/// 12-04 老板令「必须有跨天记忆」: 情景记忆条目 — 对话窗口溢出的部分按批次
///   压缩成带日期的要点, **永不过期** (append-only + 超限粗化, 同人脑"记 gist 不记原话")。
///   与 ai_profile 职责分离: 画像 = 性格/风格 (9/20 手动挡, 机器绝不写);
///   episodic = 事情经过 (机器自动写)。台账 = 待办状态 (⟦记⟧ 实时)。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EpisodicEntry {
    /// 显示日期 "12-04" (本地时区)
    pub date: String,
    /// 要点正文 (≤60 字, 只记事实: 聊了什么/什么结论/什么情绪)
    pub text: String,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Profile {
    pub chat_id: String,
    /// 联系人显示名 (历史数据可能为空, 由客户档案维护)
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub ai_profile: String,
    #[serde(default)]
    pub user_profile: String,
    /// 9/13 拟人记账: 客户办事台账 (旧文件无此字段 → default 空_vec, 兼容)
    #[serde(default)]
    pub ledger: Vec<LedgerEntry>,
    /// 12-04 跨天记忆: 情景记忆 (旧文件无此字段 → default 空, 兼容)
    #[serde(default)]
    pub episodic: Vec<EpisodicEntry>,
    /// 情景记忆已总结覆盖到的 history rowid (增量游标; 0 = 从头)
    #[serde(default)]
    pub last_episodic_seq: i64,
    /// 上次记忆任务运行时刻 (unix 秒; 节流闸用)
    #[serde(default)]
    pub last_memory_run: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub message_count: u32,
}

static PROFILES: once_cell::sync::Lazy<RwLock<HashMap<String, Profile>>> =
    once_cell::sync::Lazy::new(|| RwLock::new(HashMap::new()));

fn profiles_dir() -> PathBuf {
    // v5.8.13 收尾: PROFILES_DIR 本身已含 "data/" 前缀, 必须走 rel_path (= <exe>/<rel>)。
    //   旧写法 data_path() 再拼一层 "data" → 实际落在 <exe>/data/data/profiles (双层路径)。
    //   装机实证 (9/14 夜): 那层至今是现行活跃路径, 由启动期 migrate_legacy_data_layer()
    //   一次性搬回单层 <exe>/data/profiles (旧层归档可回滚)。
    crate::screenshot::rel_path(PROFILES_DIR)
}

fn profile_path(chat_id: &str) -> PathBuf {
    // chat_id 可能含非法文件名 (中文 / 冒号), 做 sanitize
    let safe: String = chat_id.chars()
        .map(|c| if c.is_alphanumeric() || c == '_' || c == '-' || c == '.' { c } else { '_' })
        .collect();
    profiles_dir().join(format!("{}.json", safe))
}

/// 启动时加载全部画像
pub fn profiles_load() -> Result<usize, String> {
    let dir = profiles_dir();
    if !dir.exists() {
        std::fs::create_dir_all(&dir).map_err(|e| format!("create profiles dir: {}", e))?;
        return Ok(0);
    }
    // P1-5 (12-04 双线隔离): 旧键 `wechat:{name}` 一律归个微迁移为
    //   `wechat:weixin:{name}`。两遍法: 先收全部解析成功的画像, 新格式条目优先入 map,
    //   旧格式条目仅在新键不存在时迁移 (迁移成功的重写新文件并删旧文件)。
    let mut parsed: Vec<Profile> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().map(|e| e == "json").unwrap_or(false) {
                if let Ok(s) = std::fs::read_to_string(&path) {
                    if let Ok(p) = serde_json::from_str::<Profile>(&s) {
                        parsed.push(p);
                    }
                }
            }
        }
    }
    let mut map = HashMap::new();
    for p in parsed.iter() {
        if crate::target::migrate_legacy_chat_id(&p.chat_id).is_none() {
            map.insert(p.chat_id.clone(), p.clone());
        }
    }
    let mut count = 0usize;
    for mut p in parsed {
        if let Some(new_id) = crate::target::migrate_legacy_chat_id(&p.chat_id) {
            if map.contains_key(&new_id) {
                // 新键已有主 (同联系人已有线化档案) → 旧文件是残留, 直接删不迁移
                let _ = std::fs::remove_file(profile_path(&p.chat_id));
                continue;
            }
            let old_path = profile_path(&p.chat_id);
            p.chat_id = new_id;
            map.insert(p.chat_id.clone(), p.clone());
            profile_save(&p);
            let _ = std::fs::remove_file(&old_path);
            crate::runtime_log::info(&format!("[profile] P1-5 旧键迁移: {}", p.chat_id));
            count += 1;
        } else {
            count += 1;
        }
    }
    *PROFILES.write() = map;
    Ok(count)
}

fn profile_save(profile: &Profile) {
    // v5.8.8 (9/13 P2 修复, 三处):
    //   ① **原子写**: 原来 `fs::write` 截断式写, 被看门狗 process::exit / 断电 / AV 抖动
    //      打断就留半截 JSON, 而 profiles_load 对解析失败的画像文件是**静默丢弃** → 画像凭空消失。
    //   ② **不再无声**: 原 `let _ =` 吞掉一切, UI 显示已保存而磁盘上其实没有。
    //   ③ **丢更新**: 调用方统一是「加锁 → 改内存条目 → 克隆 → 放锁 → save(克隆)」。
    //      两个调用方交错时, 先改的那个可能**后**落盘, 用它那份旧快照覆盖掉后改的字段。
    //      内存 map 本身就是各方的合并点 (每次改动都先落进 map), 所以这里按 chat_id
    //      重新取**内存里的最新状态**落盘; 且持**读锁**期间取快照+写盘, 期间没有写者能改动它,
    //      "先改后写"的覆盖顺序问题被彻底消除。
    //      只持读锁且内容是几 KB 的原子写, 不会复现 A37 的"持锁长 IO 拖死界面"。
    //      锁序: 调用方一律先放 PROFILES 写锁再调本函数 (已核对 6 个调用点),
    //      这里只取 SAVE_GATE → PROFILES 读锁, 不存在反向获取, 无死锁环。
    static SAVE_GATE: once_cell::sync::Lazy<std::sync::Mutex<()>> =
        once_cell::sync::Lazy::new(|| std::sync::Mutex::new(()));
    let path = profile_path(&profile.chat_id);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _gate = SAVE_GATE.lock().unwrap_or_else(|e| e.into_inner());
    let latest = {
        let m = PROFILES.read();
        m.get(&profile.chat_id)
            .cloned()
            .unwrap_or_else(|| profile.clone())
    };
    match serde_json::to_string_pretty(&latest) {
        Ok(s) => {
            if let Err(e) = crate::atomic_write::write_atomic(&path, s.as_bytes()) {
                crate::runtime_log::warn(&format!(
                    "[profile] 画像写盘失败 (chat='{}'): {}",
                    profile.chat_id, e
                ));
            }
        }
        Err(e) => crate::runtime_log::warn(&format!(
            "[profile] 画像序列化失败 (chat='{}'): {}",
            profile.chat_id, e
        )),
    }
}

/// 获取画像 (无则创建空)
pub fn profile_get(chat_id: &str) -> Profile {
    let mut m = PROFILES.write();
    m.entry(chat_id.to_string()).or_insert_with(|| Profile {
        chat_id: chat_id.to_string(),
        ..Default::default()
    }).clone()
}

/// 列出所有画像 (UI 会话列表)
pub fn profiles_list() -> Vec<Profile> {
    let m = PROFILES.read();
    let mut v: Vec<Profile> = m.values().cloned().collect();
    // 11/26 老板令: 英文乱串联系人不应出现 — 空壳档案 (无备注无AI画像无台账, 只是
    // OCR 触摸出来的 message_count) 不列入; 有任何实质内容照常显示。
    v.retain(|p| !p.ai_profile.trim().is_empty() || !p.user_profile.trim().is_empty() || !p.ledger.is_empty());
    v.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    v
}

/// 老板手动补充/修改画像
pub fn profile_set_user(chat_id: &str, user_profile: String) -> Result<Profile, String> {
    let mut m = PROFILES.write();
    let p = m.entry(chat_id.to_string()).or_insert_with(|| Profile {
        chat_id: chat_id.to_string(),
        ..Default::default()
    });
    p.user_profile = user_profile;
    p.updated_at = now_unix();
    let out = p.clone();
    drop(m);
    profile_save(&out);
    Ok(out)
}

/// 老板手动编辑/清空 AI 画像 (9/20 老板拍板"手动挡": ai_profile 唯一写入口。
///   自动生成已整体移除 —— 画像从此不会自己变, 只有这条命令能改它, 等价于恒锁定。)
pub fn profile_set_ai(chat_id: &str, ai_profile: String) -> Result<Profile, String> {
    let mut m = PROFILES.write();
    let p = m.entry(chat_id.to_string()).or_insert_with(|| Profile {
        chat_id: chat_id.to_string(),
        ..Default::default()
    });
    p.ai_profile = ai_profile;
    p.updated_at = now_unix();
    let out = p.clone();
    drop(m);
    profile_save(&out);
    Ok(out)
}

/// v5.18 (老板 8/31 18:35+ 拍板): 手动删除联系人 (无需聊天触发, 老板主动维护)
///   客户可手动添加不存在的联系人画像 (profile_set_user 会自动创建空 profile),
///   删除时直接清掉 JSON 文件 + 内存条目
pub fn profile_delete(chat_id: &str) -> Result<(), String> {
    let mut m = PROFILES.write();
    m.remove(chat_id);
    drop(m);
    let path = profile_path(chat_id);
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("删除 profile 文件失败: {}", e))?;
    }
    Ok(())
}

/// 记录一次对话消息数 (主循环调用)
pub fn profile_touch(chat_id: &str) {
    let mut m = PROFILES.write();
    let p = m.entry(chat_id.to_string()).or_insert_with(|| Profile {
        chat_id: chat_id.to_string(),
        ..Default::default()
    });
    p.message_count += 1;
    p.updated_at = now_unix();
    let out = p.clone();
    drop(m);
    profile_save(&out);
}

// ── 拟人记账 (9/13 老板拍板): 回话即记账, 零新增 LLM 调用 ──

/// 记事行剥离: 从 LLM 回复里摘掉 ⟦记⟧ 事项|状态|原话 行 (客户永远看不到),
/// 返回 (干净回复, 解析出的台账变更)。
/// 宽松匹配防变体泄漏: 只要任何行含 ⟦记⟧ 就整行剥掉 — 剥了解析失败也只是不入账, 绝不穿帮。
pub fn extract_ledger_line(reply: &str) -> (String, Option<LedgerEntry>) {
    // v5.8.8 (9/13 P1-6 修复): 原实现 `mark_line_idx` 被逐行覆盖, 只记住**最后**一行含 ⟦记⟧
    //   的行, 清理时也只删那一行 → LLM 一轮吐两行 ⟦记⟧ (两个话题同轮推进) 时, 前一行带着
    //   内部标记**原样发给客户**, 直接违反本模块铁律"内部标记绝不穿帮"
    //   (注释 184 本来就写着"任何行含 ⟦记⟧ 就整行剥掉", 实现与它不符)。
    //   现在: 命中行**全部**剥掉; 入账仍取最后一行 (保持"以最后一条为准"的原语义不变)。
    let lines: Vec<&str> = reply.lines().collect();
    let marked: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.contains(LEDGER_MARK))
        .map(|(i, _)| i)
        .collect();
    let last_idx = match marked.last() {
        Some(i) => *i,
        None => return (reply.to_string(), None),
    };
    let marked_line = lines.get(last_idx).copied().unwrap_or("");
    // 解析 (宽松: 支持中英文竖线, 缺原话段不失败)
    let entry = marked_line
        .rsplit(LEDGER_MARK)
        .next()
        .map(|body| {
            let body = body.trim().replace('｜', "|");
            let parts: Vec<&str> = body.splitn(3, '|').map(|s| s.trim()).collect();
            if parts.len() < 2 || parts[0].is_empty() {
                // 连 "事项|状态" 结构都拼不出来 → 不入账 (防乱记账本); 行照样剥 (防泄漏)
                None
            } else {
                let raw_status = parts.get(1).copied().unwrap_or("");
                Some(LedgerEntry {
                    topic: parts[0].to_string(),
                    status: normalize_status(raw_status),
                    note: parts.get(2).copied().unwrap_or("").trim_matches(['"', '“', '”', '「', '」']).to_string(),
                    updated_at: now_unix(),
                    cooldown_until: 0,
                })
            }
        })
        .flatten();
    // 干净回复 = 删掉**所有**含标记的行, 去尾部空白行
    let clean: String = lines
        .iter()
        .enumerate()
        .filter(|(i, _)| !marked.contains(i))
        .map(|(_, l)| *l)
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_string();
    (clean, entry)
}

/// 状态归一 (容错 LLM 变体写法): 认不出的字样一律保守归"进行中" (不会误触发禁提)
pub fn normalize_status(raw: &str) -> String {
    if raw.contains("办结") || raw.contains("完成") || raw.contains("弄好") || raw.contains("装好") || raw.contains("搞定") {
        LEDGER_DONE.to_string()
    } else if raw.contains("拒") || raw.contains("不需") || raw.contains("不用") || raw.contains("取消") || raw.contains("不要") {
        LEDGER_REJECTED.to_string()
    } else {
        LEDGER_ACTIVE.to_string()
    }
}

/// 话题是否涉及文本 (召回优先): 全串命中, 或 topic 的一半以上字符出现在文本里。
///   词序变体现实存在 ("架子安装" vs "说下装架子的地址"), 2-gram 全命中接不住;
///   误放 = 该示例仍进 few-shot / gate 少计一轮 (退回现状, 无害), 误杀 = 少条示例 (无害)。
pub fn topic_matches_text(topic: &str, text: &str) -> bool {
    let topic = topic.replace([' ', '\u{3000}', ',', '，'], "");
    let chars: Vec<char> = topic.chars().collect();
    if chars.is_empty() {
        return false;
    }
    if text.contains(&topic) {
        return true;
    }
    if chars.len() < 2 {
        return false; // 单字话题太宽, 只认全串
    }
    let hit = chars.iter().filter(|c| text.contains(**c)).count();
    hit * 2 >= chars.len()
}

/// 同话题判定: 全等或互含 ("架子安装" 与 "架子" 是一件事)
fn same_topic(a: &str, b: &str) -> bool {
    a == b || a.contains(b) || b.contains(a)
}

/// 分句级剥除 (9/13 出口闸/画像净化共用): 按句读/空格/换行切段
///   (微信中文聊天空格=自然停顿), 含话题的段剥掉, 其余原序保留
pub fn strip_topic_clauses(reply: &str, topic: &str) -> String {
    let mut clauses: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in reply.chars() {
        cur.push(ch);
        if matches!(ch, '，' | ',' | '。' | '！' | '!' | '？' | '?' | '；' | ';' | '\n' | ' ') {
            clauses.push(std::mem::take(&mut cur));
        }
    }
    if !cur.trim().is_empty() {
        clauses.push(cur);
    }
    clauses
        .into_iter()
        .filter(|c| !topic_matches_text(topic, c))
        .collect::<String>()
        .trim()
        .to_string()
}

/// 已办结话题从文本中剥除 (逐话题过一遍); 无命中时原样返回
pub fn strip_closed_topics(text: &str, ledger: &[LedgerEntry]) -> String {
    let mut out = text.to_string();
    for e in ledger.iter().filter(|e| e.is_closed()) {
        let after = strip_topic_clauses(&out, &e.topic);
        if after != out {
            out = after;
        }
    }
    out
}

/// 台账落账: 同话题覆盖 (状态推进), 新话题追加。办结/拒绝清冷却, 进行中保留原冷却。
pub fn ledger_upsert(chat_id: &str, entry: LedgerEntry) {
    let mut m = PROFILES.write();
    let p = m.entry(chat_id.to_string()).or_insert_with(|| Profile {
        chat_id: chat_id.to_string(),
        ..Default::default()
    });
    let mut merged = entry;
    if let Some(old) = p.ledger.iter_mut().find(|e| same_topic(&e.topic, &merged.topic)) {
        merged.cooldown_until = if merged.is_closed() { 0 } else { old.cooldown_until };
        *old = merged.clone();
    } else {
        p.ledger.push(merged.clone());
    }
    p.updated_at = now_unix();
    let out = p.clone();
    drop(m);
    profile_save(&out);
}

// ── 情景记忆 (12-04 老板令「跨天记忆」): 窗口溢出对话的要点沉淀 ──

/// 追加情景条目并推进增量游标 (同一条 text 已在尾部则跳过, 防重跑总结时重复入账)
pub fn episodic_append(chat_id: &str, new_entries: Vec<EpisodicEntry>, last_seq: i64) {
    if new_entries.is_empty() && last_seq <= 0 {
        return;
    }
    let mut m = PROFILES.write();
    let p = m.entry(chat_id.to_string()).or_insert_with(|| Profile {
        chat_id: chat_id.to_string(),
        ..Default::default()
    });
    for e in new_entries {
        if p.episodic.last().map(|x| x.text == e.text).unwrap_or(false) {
            continue;
        }
        p.episodic.push(e);
    }
    if last_seq > p.last_episodic_seq {
        p.last_episodic_seq = last_seq;
    }
    p.last_memory_run = now_unix();
    p.updated_at = now_unix();
    let out = p.clone();
    drop(m);
    profile_save(&out);
}

/// 合并后整表回写 (粗化不丢: 只由 memory.rs 的合并流程调用)
pub fn episodic_replace(chat_id: &str, entries: Vec<EpisodicEntry>) {
    let mut m = PROFILES.write();
    let p = m.entry(chat_id.to_string()).or_insert_with(|| Profile {
        chat_id: chat_id.to_string(),
        ..Default::default()
    });
    p.episodic = entries;
    p.updated_at = now_unix();
    let out = p.clone();
    drop(m);
    profile_save(&out);
}

/// 事不过三: 给进行中话题设冷却 (默认 2 小时), 到点自动恢复跟进
pub fn ledger_set_cooldown(chat_id: &str, topic: &str, until: i64) {
    let mut m = PROFILES.write();
    let p = m.entry(chat_id.to_string()).or_insert_with(|| Profile {
        chat_id: chat_id.to_string(),
        ..Default::default()
    });
    let mut hit = false;
    for e in p.ledger.iter_mut() {
        if same_topic(&e.topic, topic) && !e.is_closed() {
            e.cooldown_until = until;
            hit = true;
        }
    }
    if hit {
        p.updated_at = now_unix();
    }
    let out = hit.then(|| p.clone());
    drop(m);
    if let Some(out) = out {
        profile_save(&out);
    }
}

/// AI 起草画像 (9/20 老板拍板"手动挡"): 同步执行, 返回草稿文本 —— **不写 ai_profile**。
///   旧实现是线程里把生成结果直接写进画像并落盘: 5/10/20/50 轮自动触发 + 前端按钮每点
///   一下烧一次 LLM, 文本在老板眼皮底下自己变、写错了没法改。现在生成只是"起草":
///   结果回给前端当草稿, 老板检查后点保存才经 profile_set_ai 落盘。
///   兜底记账保留 (草稿 LLM 顺手补记主回复漏掉的 ⟦记⟧ 状态变化); 生成失败零调用零开销。
///   调用方负责放线程 (LLM 秒级阻塞, 不得占 Tauri 主线程)。
pub fn profile_generate_draft(chat_id: &str) -> Result<String, String> {
    // 1. 拿最近对话上下文
    let all = crate::context::CONTEXT.get(chat_id);
    if all.is_empty() {
        return Err("暂无与该客户的聊天记录, 无法生成".into());
    }
    let history: Vec<&crate::context::ChatMessage> = all.iter().rev().take(8).collect();
    let history_text = history.iter().rev()
        .map(|m| format!("{}: {}", m.role, m.content))
        .collect::<Vec<_>>()
        .join("\n");

    // 2. LLM 总结 (限 300 字, 中文) + 台账兜底核对 (9/13 拟人记账: 主回复漏记的
    //    状态变化在这里从最近对话补记; 看不出来就不记, 零硬凑)
    //    9/13 老板点名"画像误导": 画像职责收窄为只写性格/沟通风格/偏好 —
    //    具体事项归台账管, 画像再写"关注X"就是持续邀请函 (01:48 实锤)
    let prompt = format!(
        "你是客户画像分析师。根据以下对话, 总结客户的沟通风格与偏好 (性格/语气/习惯), 输出 50-150 字中文, 直接输出, 不要 JSON。\
注意: 只写性格和偏好, 不要写客户正在办或办过的具体事情 (那由别处管理)。\
另外: 若对话里能明确看出某件事已办结/被拒绝/有新需求, 在末尾单独一行输出 {m}事项|状态|依据 (状态只写: 进行中/已办结/已拒绝); 看不出来就绝对不要输出该行:\n\n",
        m = LEDGER_MARK
    );
    let prompt = format!("{}{}", prompt, history_text.chars().take(1500).collect::<String>());

    let reply = crate::ai::AI_CLIENT.ai_call(crate::ai::AiRequest {
        query: prompt,
        kb_answer: None,
        persona: "default".into(),
        chat_id: format!("profile:{}", now_unix()),
        reply_style: "concise".into(),
        ai_name: "画像".into(),
        images: vec![],
        context_user_text: None,
    })
    .map_err(|e| format!("AI 调用失败: {}", e))?;

    // 3. 剥记事行 + 台账兜底入账 (客户原话依据不允许混进画像文本)
    let (clean_profile0, ledger_entry) = extract_ledger_line(&reply);
    if let Some(entry) = ledger_entry {
        crate::runtime_log::warn(&format!(
            "[profile] 画像兜底记账: '{}' → {} (依据: {})",
            entry.topic, entry.status, entry.note
        ));
        ledger_upsert(chat_id, entry);
    }
    // 4. 画像净化 (9/13 老板点名"画像误导"): 已办结话题不许残留在画像文本
    let ledger_now = profile_get(chat_id).ledger;
    let clean_profile = strip_closed_topics(&clean_profile0, &ledger_now);
    let trimmed: String = clean_profile.chars().take(300).collect();
    if trimmed.trim().is_empty() {
        return Err("AI 没能从聊天记录里总结出画像, 请重试".into());
    }
    Ok(trimmed)
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // v5.9.28 (老板 9/24 P1「半夜11点半还在说吃饭」根因回归):
    //   账本条目没有时效 → 9/17 记的"吃饭"一路注入到 9/24 (6.4 天), AI 深夜还在追问吃饭。
    #[test]
    fn ledger_stale_gate_bounds_topic_age() {
        const DAY: i64 = 86400;
        let now: i64 = 1_800_000_000;

        let mk = |updated: i64| LedgerEntry {
            topic: "吃饭".into(),
            status: LEDGER_ACTIVE.into(),
            note: "用户询问晚餐安排".into(),
            updated_at: updated,
            cooldown_until: 0,
        };

        // 真机那条: 6.4 天前更新 → 必须判过期 (不再注入)
        assert!(
            is_ledger_stale(&mk(now - (6 * DAY + 9 * 3600)), now),
            "卡了 6.4 天的『吃饭』必须判过期 — 这正是深夜追问的根因"
        );
        // 刚更新 → 不过期 (正常跟进)
        assert!(!is_ledger_stale(&mk(now - 60), now));
        // 边界内侧: 11 小时 → 仍算手头的事 (跨夜余量)
        assert!(!is_ledger_stale(&mk(now - 11 * 3600), now));
        // 边界外侧: 13 小时 → 过期
        assert!(is_ledger_stale(&mk(now - 13 * 3600), now));
        // 恰好 12 小时: 不大于阈值 → 不过期 (边界定义: > 才过期)
        assert!(!is_ledger_stale(&mk(now - LEDGER_STALE_SECS), now));
        assert!(is_ledger_stale(&mk(now - LEDGER_STALE_SECS - 1), now));
        // updated_at=0 (旧数据缺字段) → 判过期, 宁可不说也不打扰
        assert!(is_ledger_stale(&mk(0), now));
        assert!(is_ledger_stale(&mk(-5), now), "负数时戳同样当过期");
        // 未来时戳 (时钟回拨) → saturating_sub 兜底, 不 panic 且不判过期
        assert!(!is_ledger_stale(&mk(now + 3600), now));
        // 与 is_closed/in_cooldown 正交: 过期判定不管状态, 只管时效
        let mut done = mk(now - 6 * DAY);
        done.status = LEDGER_DONE.into();
        assert!(done.is_closed(), "已办结仍由 is_closed 负责");
        assert!(is_ledger_stale(&done, now), "已办结也同时满足 stale (分支各自生效)");
    }

    #[test]
    fn profile_path_sanitizes_chinese() {
        let p = profile_path("wechat:张沐恬");
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("wechat_") || name.contains('_'), "sanitized: {}", name);
        assert!(name.ends_with(".json"));
    }

    #[test]
    fn profile_set_and_get_roundtrip() {
        let p = profile_set_user("test-chat", "喜欢砍价, 复购率高".into()).unwrap();
        assert_eq!(p.user_profile, "喜欢砍价, 复购率高");
        let p2 = profile_get("test-chat");
        assert_eq!(p2.user_profile, "喜欢砍价, 复购率高");
        // 清理
        let _ = std::fs::remove_file(profile_path("test-chat"));
    }

    // 9/20 手动挡: profile_set_ai 是 ai_profile 唯一写入口, 空串=清空, 不动 user_profile
    #[test]
    fn profile_set_ai_roundtrip_and_clear() {
        profile_set_user("test-ai-chat", "老板补充不该被动".into()).unwrap();
        let p = profile_set_ai("test-ai-chat", "语气爽快, 直接谈价".into()).unwrap();
        assert_eq!(p.ai_profile, "语气爽快, 直接谈价");
        let p2 = profile_get("test-ai-chat");
        assert_eq!(p2.ai_profile, "语气爽快, 直接谈价");
        assert_eq!(p2.user_profile, "老板补充不该被动", "set_ai 不得碰补充栏");
        let p3 = profile_set_ai("test-ai-chat", String::new()).unwrap();
        assert_eq!(p3.ai_profile, "", "空串应能清空 AI 画像");
        assert_eq!(p3.user_profile, "老板补充不该被动");
        let _ = std::fs::remove_file(profile_path("test-ai-chat"));
    }

    #[test]
    fn profile_touch_increments() {
        profile_touch("touch-chat");
        profile_touch("touch-chat");
        let p = profile_get("touch-chat");
        assert_eq!(p.message_count, 2);
        let _ = std::fs::remove_file(profile_path("touch-chat"));
    }

    #[test]
    fn profile_serialize_roundtrip() {
        let p = Profile {
            chat_id: "x".into(),
            display_name: String::new(),
            ai_profile: "a".into(),
            user_profile: "u".into(),
            ledger: vec![LedgerEntry {
                topic: "架子安装".into(),
                status: LEDGER_DONE.into(),
                note: "我自己装好了".into(),
                updated_at: 1,
                cooldown_until: 0,
            }],
            updated_at: 123,
            message_count: 5,
            // 12-04 跨天记忆: episodic 三字段全 serde default, 手动构造也要列全 (E0063)
            episodic: vec![],
            last_episodic_seq: 0,
            last_memory_run: 0,
        };
        let s = serde_json::to_string(&p).unwrap();
        let p2: Profile = serde_json::from_str(&s).unwrap();
        assert_eq!(p2.ai_profile, "a");
        assert_eq!(p2.message_count, 5);
        assert_eq!(p2.ledger.len(), 1);
        assert!(p2.ledger[0].is_closed());
    }

    #[test]
    fn profile_old_json_without_ledger_compat() {
        // 旧版画像文件没有 ledger 字段 → 必须照常反序列化 (默认空账本)
        let old = r#"{"chat_id":"wechat:x","ai_profile":"熟客","user_profile":"","updated_at":1,"message_count":3}"#;
        let p: Profile = serde_json::from_str(old).unwrap();
        assert!(p.ledger.is_empty());
        assert_eq!(p.ai_profile, "熟客");
    }

    #[test]
    fn extract_ledger_strips_all_marked_lines_not_only_last() {
        // P1-6 回归: 一轮里出现**两行**台账标记时, 两行都必须剥掉。
        //   原实现只有一个 `mark_line_idx` 被逐行覆盖 → 只删最后一行,
        //   前一行会带着内部标记 ⟦记⟧ **原样发给客户** (违反"内部标记绝不穿帮")。
        let reply = "好嘞 我记下了\n⟦记⟧发货时间|进行中|周三前\n收到哈\n⟦记⟧换灯泡|已办结";
        let (clean, entry) = extract_ledger_line(reply);
        assert!(!clean.contains("⟦记⟧"), "任何标记行都不许残留: {}", clean);
        assert!(!clean.contains("发货时间|"), "第一行标记的内容也必须剥掉");
        assert!(clean.contains("好嘞 我记下了") && clean.contains("收到哈"), "正文保留: {}", clean);
        // 入账仍取**最后**一条 (保持原语义不变)
        let e = entry.expect("应解析出台账变更");
        assert_eq!(e.topic, "换灯泡");
        assert_eq!(e.status, LEDGER_DONE);
    }

    #[test]
    fn extract_ledger_strips_and_parses() {
        let reply = "哦这样啊 那不打扰啦\n⟦记⟧架子安装|已办结|\"我自己装好了，不需要了\"";
        let (clean, entry) = extract_ledger_line(reply);
        assert_eq!(clean, "哦这样啊 那不打扰啦");
        let e = entry.expect("应解析出台账变更");
        assert_eq!(e.topic, "架子安装");
        assert_eq!(e.status, LEDGER_DONE);
        assert_eq!(e.note, "我自己装好了，不需要了");
    }

    #[test]
    fn extract_ledger_no_line_noop() {
        let (clean, entry) = extract_ledger_line("好的哈 有问题随时找我");
        assert_eq!(clean, "好的哈 有问题随时找我");
        assert!(entry.is_none());
    }

    #[test]
    fn extract_ledger_variant_mark_still_stripped() {
        // 变体格式 (中文竖线/缺原话段) — 剥离必须无条件生效 (防泄漏优先), 解析尽力
        let (clean, _) = extract_ledger_line("那行,先这样哈\n⟦记⟧换灯泡｜已办结");
        assert_eq!(clean, "那行,先这样哈");
        // 彻底解析失败的行也要剥掉
        let (clean2, entry2) = extract_ledger_line("嗯嗯\n⟦记⟧不知道写了啥");
        assert_eq!(clean2, "嗯嗯");
        assert!(entry2.is_none());
    }

    #[test]
    fn extract_ledger_unknown_status_conservative() {
        let (_, entry) = extract_ledger_line("好嘞\n⟦记⟧修水管|客户说要等等|他说的");
        let e = entry.unwrap();
        // "客户说要等等" 认不出 → 保守归"进行中", 绝不误触发禁提
        assert_eq!(e.status, LEDGER_ACTIVE);
        assert!(!e.is_closed());
    }

    #[test]
    fn topic_matches_text_two_gram() {
        // 词序变体 (9/11 实锤话术): "装架子" 必须接得住 "架子安装"
        assert!(topic_matches_text("架子安装", "咱打字说下装架子的地址时间和型号呗"));
        assert!(topic_matches_text("架子安装", "架子安装.mp4 发您了"));
        assert!(topic_matches_text("装监控", "监控的事儿您考虑得怎么样啦"));
        assert!(!topic_matches_text("架子安装", "今天天气不错哈"));
        assert!(!topic_matches_text("安装", "今天天气不错哈"));
    }

    /// 9/13 老板点名"画像误导": 已办结话题必须能从画像文本里剥掉 (存量净化)
    #[test]
    fn strip_closed_topics_sanitizes_dirty_profile() {
        // 01:48 真机实锤的脏画像原文
        let dirty = "熟客，语气随意带点调侃，关注架子安装等实操问题。偏好微信直接沟通，喜欢表情包互动。";
        let ledger = vec![LedgerEntry {
            topic: "装架子".into(),
            status: LEDGER_DONE.into(),
            note: String::new(),
            updated_at: 1,
            cooldown_until: 0,
        }];
        let clean = strip_closed_topics(dirty, &ledger);
        assert!(!topic_matches_text("装架子", &clean), "画像里不得残留已办结话题: {}", clean);
        assert!(clean.contains("语气随意"), "无关内容必须保留");
        assert!(clean.contains("表情包"), "无关内容必须保留");
        // 无已办结条目 → 原样
        assert_eq!(strip_closed_topics(dirty, &[]), dirty);
    }

    #[test]
    fn ledger_upsert_and_cooldown_flow() {
        let cid = "ledger-flow-test";
        ledger_upsert(cid, LedgerEntry {
            topic: "架子安装".into(),
            status: LEDGER_ACTIVE.into(),
            note: "客户问怎么装".into(),
            updated_at: 1,
            cooldown_until: 0,
        });
        ledger_set_cooldown(cid, "架子", 999);
        let p = profile_get(cid);
        assert_eq!(p.ledger.len(), 1);
        assert_eq!(p.ledger[0].cooldown_until, 999, "互含话题应命中同一条");
        assert!(p.ledger[0].in_cooldown(500));
        assert!(!p.ledger[0].in_cooldown(1000));
        // 办结覆盖 → 冷却清零
        ledger_upsert(cid, LedgerEntry {
            topic: "架子安装".into(),
            status: LEDGER_DONE.into(),
            note: "装好了".into(),
            updated_at: 2,
            cooldown_until: 0,
        });
        let p2 = profile_get(cid);
        assert_eq!(p2.ledger.len(), 1, "同话题应覆盖不新增");
        assert!(p2.ledger[0].is_closed());
        assert_eq!(p2.ledger[0].cooldown_until, 0);
        let _ = std::fs::remove_file(profile_path(cid));
    }

    // v5.8.13 收尾: 画像目录必须落在单层 <exe>/data/profiles
    //   (旧常量走 data_path 曾双拼成 data/data/profiles, 见 profiles_dir 注释)
    #[test]
    fn profiles_dir_is_single_data_layer() {
        let p = profiles_dir().to_string_lossy().replace('/', "\\");
        assert!(p.ends_with("\\data\\profiles"), "画像目录应结束于 data\\profiles, 实际: {}", p);
        assert!(!p.contains("\\data\\data\\"), "画像目录不得出现双层 data: {}", p);
    }
}
