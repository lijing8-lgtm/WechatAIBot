// H18-22: 业务逻辑 - 白名单匹配
// 24h WechatAIBot-Rust - 老板 8/15 02:59+ 拍板 SaaS 架构 + 8/15 13:33+ AI 误发白名单
// 8/25 老板拍 A: 数据结构改 v2.5.18 真跑通格式 autoReplyList: [{name, persona}]
// 模糊匹配 Contains+OrdinalIgnoreCase
// 批 D3: 加 wl_save 写回 data/whitelist.json
// P1-7 (12-04 盘查修复): 黑白名单**按线拆档** —— 旧版全局单份名单, 同一真人跨线
//   (实锤: '李晶@微信插件' vs '李晶-客服工具@微信' 是老板自己) 在一线被拉黑,
//   另一线同名联系人也永久静默; 反之"让它自动回"一线点一下, 另一线同名陌生人直接进闸。
//   个微沿用 whitelist.json/blacklist.json (存量零迁移), 企微独立
//   whitelist_wecom.json/blacklist_wecom.json (首启空档; 企微 strict 默认关不误伤)。
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::target::Target;

/// 自动回复条目 (v2.5.18 老板真跑通的数据结构: name + persona 一一对应)
/// 老板 v2.5.18 config.json 样例:
/// "autoReplyList": [
///   { "name": "张沐恬", "persona": "家人, 温柔语气" },
///   { "name": "李泊成", "persona": "工作同事, 简洁专业" }
/// ]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AutoReplyEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub persona: String,
}

/// 白名单配置 (v2.5.18 真跑通格式)
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WhitelistConfig {
    #[serde(default)]
    pub auto_reply: Vec<AutoReplyEntry>,
}

impl Default for WhitelistConfig {
    fn default() -> Self {
        Self { auto_reply: Vec::new() }
    }
}

static WHITELIST: once_cell::sync::Lazy<Arc<RwLock<WhitelistConfig>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(WhitelistConfig { auto_reply: Vec::new() })));
// P1-7: 企微线独立名单 (首启空档; 企微 strict 默认关, 空档不会误挡回复)
static WHITELIST_WECOM: once_cell::sync::Lazy<Arc<RwLock<WhitelistConfig>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(WhitelistConfig { auto_reply: Vec::new() })));

/// 按线取白名单锁 (个微=既有语义零迁移, 企微=新档)
fn wl_store(target: Target) -> &'static RwLock<WhitelistConfig> {
    match target {
        Target::Weixin => &WHITELIST,
        Target::WeCom => &WHITELIST_WECOM,
    }
}

/// v5.8.4 (老板 9/12 "锁的问题一并解决"): 白名单代际号
///   每次名单被写入 (wl_load / wl_save / wl_save_entries) 自增。
///   消费方 (ReplyPipeline) 记着自己上次同步的代际号, 只在变过时重读一次 ——
///   这样"保存名单"不必再去抢回复轮次那把锁 (旧写法正是 wl_save 卡死界面的根因)。
/// P1-7 (12-04): 代际号按线独立 ([0]=个微 [1]=企微) —— 企微名单保存不该触发
///   个微线的重读, 反之亦然; 消费方按 round_target 取自己那条线的号。
static WHITELIST_GENS: [std::sync::atomic::AtomicU64; 2] = [
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
];

fn gen_idx(target: Target) -> usize {
    match target {
        Target::Weixin => 0,
        Target::WeCom => 1,
    }
}

/// 个微线代际号 (既有消费方语义不变)
pub fn generation() -> u64 {
    generation_for(Target::Weixin)
}

pub fn generation_for(target: Target) -> u64 {
    WHITELIST_GENS[gen_idx(target)].load(std::sync::atomic::Ordering::Relaxed)
}

fn bump_generation(target: Target) {
    WHITELIST_GENS[gen_idx(target)].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub fn wl_load(path: &str) -> Result<(), String> {
    wl_load_into(Target::Weixin, path)
}

/// P1-7: 按线加载 (企微走 data/whitelist_wecom.json)
pub fn wl_load_for(target: Target, path: &str) -> Result<(), String> {
    wl_load_into(target, path)
}

fn wl_load_into(target: Target, path: &str) -> Result<(), String> {
    let data = std::fs::read_to_string(path).map_err(|e| format!("read: {}", e))?;
    // 兼容旧格式: Vec<String> → 转换为 [{name, persona: ""}]
    let parsed: WhitelistConfig = match serde_json::from_str(&data) {
        Ok(c) => c,
        Err(_) => {
            // 旧格式 {auto_reply: [name1, name2, ...]}
            #[derive(Deserialize)]
            struct OldFormat {
                auto_reply: Vec<String>,
            }
            let old: OldFormat = serde_json::from_str(&data)
                .map_err(|e| format!("parse: {}", e))?;
            WhitelistConfig {
                auto_reply: old.auto_reply.into_iter().map(|n| AutoReplyEntry {
                    name: n,
                    persona: String::new(),
                }).collect(),
            }
        }
    };
    // v5.9.33 自愈: 存量名单里的 OCR 形近字重复项 (真机: 张文宇 + 张文字, 后者是误读)
    //   一次误读经「让它自动回」落盘后, 会**永久**让会话判据每轮判"切走"并吞掉该人所有回复 ——
    //   光靠"写入闸"只能防新增, 已污染的机器必须能自己恢复。这里在装载口按同一规则去重。
    //   保留先出现的那个 (真实联系人通常是先加的老条目, 误读是后加的) —— 顺序来自落盘文件, 确定性可复算。
    //   ⚠ 代价写明: 若两个**真客户**恰好等长且只差 1 个汉字, 后者会被丢 (可见后果 = 该人不再自动回,
    //     表现为"新面孔"; 上面那行 WARN 是复核线索)。相比"回复被永久静默吞掉 + 身份分裂", 选可发现的那一侧。
    let mut kept: Vec<AutoReplyEntry> = Vec::with_capacity(parsed.auto_reply.len());
    for e in parsed.auto_reply {
        let names: Vec<String> = kept.iter().map(|k| k.name.clone()).collect();
        if let Some(first) = near_duplicate_entry(&e.name, &names) {
            crate::runtime_log::warn(&format!(
                "[wl_load] 名单自愈: 丢弃形近字重复项 '{}' (与既有 '{}' 只差一字 — OCR 误读落盘的历史污染, 否则该联系人回复会被会话判据永久吞掉)",
                e.name, first
            ));
            continue;
        }
        kept.push(e);
    }
    let parsed = WhitelistConfig { auto_reply: kept };
    let mut w = wl_store(target).write();
    *w = parsed;
    drop(w);
    bump_generation(target);
    Ok(())
}

/// 检查 chat_title 是否在白名单 (模糊 Contains+OrdinalIgnoreCase) — 个微线包装
pub fn is_in_whitelist(chat_title: &str) -> bool {
    is_in_whitelist_for(Target::Weixin, chat_title)
}

/// P1-7: 按线查白名单 (轮内调用点用 round_target())
pub fn is_in_whitelist_for(target: Target, chat_title: &str) -> bool {
    let w = wl_store(target).read();
    let ct = chat_title.to_lowercase();
    for entry in &w.auto_reply {
        if entry.name.is_empty() { continue; }
        let kw = entry.name.to_lowercase();
        if ct.contains(&kw) {
            return true;
        }
    }
    false
}

/// 查 AutoReply 名单, 返回 (是否在名单, 对应 persona) — 对标 alpha9 LookupAutoReply
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn lookup_auto_reply(chat_title: &str) -> (bool, String) {
    lookup_auto_reply_for(Target::Weixin, chat_title)
}

pub fn lookup_auto_reply_for(target: Target, chat_title: &str) -> (bool, String) {
    let w = wl_store(target).read();
    if chat_title.is_empty() {
        return (false, String::new());
    }
    let ct = chat_title.to_lowercase();
    for entry in &w.auto_reply {
        if entry.name.is_empty() { continue; }
        let kw = entry.name.to_lowercase();
        if ct.contains(&kw) {
            return (true, entry.persona.clone());
        }
    }
    (false, String::new())
}

/// 取第一个匹配的 persona (兼容旧 API)
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn get_persona() -> String {
    WHITELIST.read().auto_reply.first().map(|e| e.persona.clone()).unwrap_or_default()
}

/// 取所有 name 列表 (兼容旧 API) — 个微线包装
pub fn get_whitelist() -> Vec<String> {
    get_whitelist_for(Target::Weixin)
}

/// P1-7: 按线取 name 列表
pub fn get_whitelist_for(target: Target) -> Vec<String> {
    let w = wl_store(target).read();
    w.auto_reply.iter().map(|e| e.name.clone()).collect()
}

/// 取 AutoReplyEntry 列表 (新 API, 给 reply_pipeline 用) — 个微线包装
pub fn get_auto_reply_list() -> Vec<AutoReplyEntry> {
    WHITELIST.read().auto_reply.clone()
}

/// P1-7: 按线取 AutoReplyEntry 列表
pub fn get_auto_reply_list_for(target: Target) -> Vec<AutoReplyEntry> {
    wl_store(target).read().auto_reply.clone()
}

/// A12-2A(老板 9/2 18:13 拍板): OCR 标题杂质归一化
/// runtime.log 17:01:10 实锤: OCR 标题 '张女士目、' (比真名多 2 个杂质字符)。
/// contains 匹配让白名单/KB 侥幸通过, 但 history(profile/last_ocr/last_reply)/context
/// 5 个持久化 key 全用原始标题 → 画像断层 + TextDiffer 失效 + v5.17 死循环防线减弱。
/// 规则: 标题 contains 某白名单名 (取最长匹配) 且杂质 (多出字符数) <= 2 → 归一为名单名。
/// 护栏: 只处理"标题比名单名长"(杂质=多出的字); OCR 漏字 (标题比名单名短) 不碰, 保持现状。
///
/// v5.9.33 (老板 9/26 实报"提示会话已切走, 没有切走啊"): 补第二类 OCR 误差 —— **形近字替换**。
///   真机铁证 2026-09-26 09:17:08/09:17:19/09:17:44/09:18:10: 同一会话标题被两次独立 OCR
///   读成 '张文宇' (开轮整图) 和 '张文字' (发送前窄带) —— 宇/字 只差一笔, 4/4 全判"会话已切走"
///   拦截发送 → 该联系人当天 4 条回复全被丢; 且误读名 '张文字' 经「让它自动回」落进白名单
///   → 同一个人裂成两个身份 (白名单/profile/history/last_reply 全分裂)。
///   旧的"多出字符"规则挡不住这种**等长替换**, 所以要在这里(身份归一单点收口)一并归掉。
pub fn canonical_chat_title(chat_title: &str) -> String {
    canonical_chat_title_for(Target::Weixin, chat_title)
}

/// P1-7: 按线归一 (轮内调用点传 round_target(); 名单按线拆档后, 归一基准也必须同线)
pub fn canonical_chat_title_for(target: Target, chat_title: &str) -> String {
    if chat_title.is_empty() {
        return chat_title.to_string();
    }
    let w = wl_store(target).read();
    let names: Vec<&str> = w.auto_reply.iter().map(|e| e.name.as_str()).collect();
    canonical_chat_title_with(chat_title, &names)
}

/// 纯函数 (可测): canonical_chat_title 的全部规则, 名单显式传入 (单测免全局状态)。
pub fn canonical_chat_title_with(chat_title: &str, names: &[&str]) -> String {
    if chat_title.is_empty() {
        return chat_title.to_string();
    }
    let trimmed = chat_title.trim();
    let ct = trimmed.to_lowercase();
    // ① 精确命中名单 = 最强的身份证据, 原样返回, **绝不再做任何近似归一**。
    //    ⚠ 这一条是形近字归一的护栏: 抖动是**对称**的 (宇↔字 无从分辨哪个是原字),
    //    若名单里同时存在 '张文宇' 与污染名 '张文字', 少了这道短路就会把**真名**归到污染名上。
    //    宁可不归一 (交给会话判据去拦), 也不把回复挂到错误身份下。
    for entry in names {
        let name = entry.trim();
        if !name.is_empty() && name.to_lowercase() == ct {
            return name.to_string();
        }
    }
    // 取最长匹配的名单名 (防 'XX群2' → 'XX群' 误映射: 若 'XX群2' 本身在名单则匹配更长的)
    let mut best: Option<(usize, String)> = None; // (名单名 char 长度, 名单名)
    for entry in names {
        let name = entry.trim();
        if name.is_empty() {
            continue;
        }
        let kw = name.to_lowercase();
        if ct.contains(&kw) {
            let n = name.chars().count();
            if best.as_ref().map_or(true, |(bn, _)| n > *bn) {
                best = Some((n, name.to_string()));
            }
        }
    }
    // ② 名单名 + 2 个以内杂质 (OCR 尾部图标污染 '张女士目、' → '张女士') → 归一
    if let Some((name_len, name)) = best {
        let title_len = trimmed.chars().count();
        let extra = title_len.saturating_sub(name_len);
        if extra > 0 && extra <= 2 {
            return name;
        }
    }
    // ③ v5.9.33 形近字抖动 (等长差 1 个汉字 + 唯一候选) — 见函数头注释真机事故
    if let Some(name) = jitter_unique_candidate(trimmed, names) {
        return name;
    }
    trimmed.to_string()
}

/// v5.9.33 纯函数: 两个标题是否"等长、且只在**形近字**上差 1 个字" (OCR 抖动的形状)。
///
///   ⚠ 为什么不能简单用"差 1 个汉字" —— 这是本函数最容易写错、后果最重的地方:
///   老板真机白名单里同时有 **张女士** 和 **张先生** (只差 1 个汉字)。若判据是"差一字即同一人",
///   两者会被归一 → 给张女士的回复可能进张先生的会话 = **串聊**, 正是 P0-1 会话闸存在的理由。
///   所以判据收紧到"差异的那对字必须落在已知**形近**字表里"; 士/生 不形近 → 永不归一。
///
///   字表只收真正长得像、OCR 常互换的字对 (宁缺毋滥; 存疑不加 —— 漏归一只是少修一例,
///   错归一 = 串聊)。入库需有依据: 宇/字 = 2026-09-26 真机 4/4 实锤。
const CONFUSABLE_PAIRS: &[(char, char)] = &[
    ('宇', '字'), // 真机实锤 (宀+于 vs 宀+子)
    ('未', '末'),
    ('己', '已'),
    ('己', '巳'),
    ('已', '巳'),
    ('日', '曰'),
    ('人', '入'),
    ('士', '土'),
    ('千', '干'),
    ('大', '太'),
    ('木', '本'),
    ('王', '玉'),
    ('乌', '鸟'),
    ('兔', '免'),
    ('天', '夭'),
    ('戍', '戌'),
    ('戍', '戊'),
    ('戌', '戊'),
    ('微', '徽'),
    ('拨', '拔'),
    ('沐', '沭'),
    ('晴', '睛'),
    ('帅', '师'),
];

fn is_confusable_pair(a: char, b: char) -> bool {
    CONFUSABLE_PAIRS
        .iter()
        .any(|&(x, y)| (x == a && y == b) || (x == b && y == a))
}

pub fn is_confusable_diff(a: &str, b: &str) -> bool {
    let av: Vec<char> = a.trim().chars().collect();
    let bv: Vec<char> = b.trim().chars().collect();
    if av.len() != bv.len() || av.is_empty() {
        return false;
    }
    let mut diff_pos: Option<usize> = None;
    for (i, (x, y)) in av.iter().zip(bv.iter()).enumerate() {
        if x != y {
            if diff_pos.is_some() {
                return false; // 多处不同 → 不是抖动, 是两个名字
            }
            if !is_confusable_pair(*x, *y) {
                return false; // 差异字不形近 → 绝不归一
            }
            diff_pos = Some(i);
        }
    }
    let Some(pos) = diff_pos else { return false };
    // v5.9.33 二道护栏: **姓**那一格不同 → 不归一。
    //   中文名第一字是姓, 姓氏撞形近的概率远高于名字 (王/玉、师/帅 都是真实存在的姓),
    //   而真机那例 '张文宇'/'张文字' 差在**名** (第 3 字), 不受影响。
    //   宁可漏修 (少归一例), 不可错并 (串聊)。
    if pos == 0 {
        return false;
    }
    true
}

/// v5.9.33 纯函数: 形近字抖动的**唯一**归一候选 (歧义不归)。
///   例 (真机): '张文字' 对名单 ['张文宇', ...] → 唯一候选 '张文宇' → 归一;
///   若同时像两个名字 → None —— 交给上层会话判据去拦 (宁可拦, 不可错归到别人名下)。
pub fn jitter_unique_candidate(title: &str, names: &[&str]) -> Option<String> {
    let mut found: Option<String> = None;
    for entry in names {
        let name = entry.trim();
        if name.is_empty() {
            continue;
        }
        if !is_confusable_diff(title, name) {
            continue;
        }
        if found.is_some() {
            return None; // 歧义: 同时像两个名单名 → 不归一
        }
        found = Some(name.to_string());
    }
    found
}

/// v5.9.33 (老板 9/26 实报, 污染根治): 入参名是否只是 **existing 名单里已有条目** 的 OCR 形近抖动。
///   事故链 (真机 09:16): 开轮 OCR 把会话读成 '张文字' → 判新面孔 → 老板点「让它自动回」
///   → 前端把事件流里的**原始 OCR 名**原样写进白名单 → 同一个人从此两个身份:
///     白名单分裂 (张文宇 + 张文字) / profile 分裂 / history last_reply 分裂 /
///     会话判据此后每轮判"切走" (4/4 拦截, 该联系人回复全丢)。
///   这里在**写入闸**拦下: 新条目与已有条目等长且只差 1 个汉字 → 同一个人的误读 → 丢弃新条目。
///
///   返回: Some(已有条目名) = 判为误读, 应丢弃; None = 确实是新联系人。
///   ⚠ 只对"唯一候选"判; 同时像两个名字 → None (宁可让用户再点一次, 不猜错人)。
///   ⚠ existing 必须是**落盘前的旧名单**(不是本次正在拼的新名单):
///     抖动是**对称**的 (宇↔字 无从分辨哪个是原字), 拿新名单当基准会随入参顺序
///     把真名当误读丢掉 (名单顺序变了就删真人 = 灾难)。以旧名单为基准,
///     "原本就在名单里的那个名字"永远胜出 —— 真名保住, 误读被丢。
pub fn near_duplicate_entry(name: &str, existing: &[String]) -> Option<String> {
    let n = name.trim();
    if n.is_empty() {
        return None;
    }
    // 已有条目里精确同名的先短路 (重复点同一个人 = 幂等, 不算抖动)
    for e in existing {
        if e.trim().eq_ignore_ascii_case(n) {
            return None;
        }
    }
    let refs: Vec<&str> = existing.iter().map(|s| s.as_str()).collect();
    jitter_unique_candidate(n, &refs)
}

/// 批 D3: 写回 data/whitelist.json
///
/// v5.9.33: 写入前过一道形近字归一闸 —— 见 `near_duplicate_entry` 的污染事故说明。
///   基准 = 本次保存**之前**已落盘的名单 (`before`)。
///   守卫只在"旧名单里已有近形条目"时生效; 全新联系人 (旧名单为空/无近形) 行为与旧版完全一致。
pub fn wl_save(path: String, list: Vec<String>) -> Result<(), String> {
    wl_save_into(Target::Weixin, path, list)
}

/// P1-7: 按线保存 (企微落 data/whitelist_wecom.json)
pub fn wl_save_for(target: Target, path: String, list: Vec<String>) -> Result<(), String> {
    wl_save_into(target, path, list)
}

fn wl_save_into(target: Target, path: String, list: Vec<String>) -> Result<(), String> {
    let before: Vec<String> = wl_store(target).read().auto_reply.iter().map(|e| e.name.clone()).collect();
    let mut out: Vec<AutoReplyEntry> = Vec::with_capacity(list.len());
    for name in list {
        // ① 对**旧名单**归一: 原本就在名单里的名字永远胜出 (真名保住, 误读被丢)
        if let Some(real) = near_duplicate_entry(&name, &before) {
            crate::runtime_log::warn(&format!(
                "[wl_save] 形近字去重: '{}' 与既有条目 '{}' 只差一字 → 判同一个人的 OCR 误读, 不入名单 (防同一联系人裂成两个身份)",
                name, real
            ));
            continue;
        }
        // ② 对**本次已收下的条目**归一: 一次保存里同时带上两个抖动名 (旧名单里都没有) 时,
        //    无外部证据可分真假 → 保留先出现的那个, 后面的丢弃并留证。
        //    ⚠ 局限写明: 此时谁真谁假无从判定, 日志是唯一的复核线索; 靠 ① 覆盖真机那条事故链。
        let accepted: Vec<String> = out.iter().map(|e| e.name.clone()).collect();
        if let Some(first) = near_duplicate_entry(&name, &accepted) {
            crate::runtime_log::warn(&format!(
                "[wl_save] 形近字去重(同批次): '{}' 与本次已收的 '{}' 只差一字 → 弃后者 (名单同一人多身份害处更大; 若真是两个人请改名后再加)",
                name, first
            ));
            continue;
        }
        out.push(AutoReplyEntry {
            name,
            persona: String::new(),
        });
    }
    let cfg = WhitelistConfig { auto_reply: out };
    let s = serde_json::to_string_pretty(&cfg).map_err(|e| format!("serialize: {}", e))?;
    crate::atomic_write::write_atomic(std::path::Path::new(&path), s.as_bytes())
        .map_err(|e| format!("write {}: {}", path, e))?;
    let mut w = wl_store(target).write();
    *w = cfg;
    drop(w);
    bump_generation(target);
    Ok(())
}

/// 写回 v2.5.18 完整格式 (含 persona)
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn wl_save_entries(path: String, entries: Vec<AutoReplyEntry>) -> Result<(), String> {
    let cfg = WhitelistConfig { auto_reply: entries };
    let s = serde_json::to_string_pretty(&cfg).map_err(|e| format!("serialize: {}", e))?;
    crate::atomic_write::write_atomic(std::path::Path::new(&path), s.as_bytes())
        .map_err(|e| format!("write {}: {}", path, e))?;
    let mut w = WHITELIST.write();
    *w = cfg;
    drop(w);
    bump_generation(Target::Weixin);
    Ok(())
}

// ============ 黑名单 (老板 8/25 17:45+ 拍板 v5.3 功能) ============
// 互斥白名单: 命中黑名单直接 skip, 不走 AI 回复
// 跟白名单用相同数据结构（{name, persona}）方便前端复用 UI, persona 字段留空即可
// 文件: data/blacklist.json
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BlacklistConfig {
    #[serde(default)]
    pub blocked: Vec<AutoReplyEntry>,
}

impl Default for BlacklistConfig {
    fn default() -> Self {
        Self { blocked: Vec::new() }
    }
}

static BLACKLIST: once_cell::sync::Lazy<Arc<RwLock<BlacklistConfig>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(BlacklistConfig { blocked: Vec::new() })));
// P1-7: 企微线独立黑名单 (一线拉黑不该让另一线同名联系人永久静默)
static BLACKLIST_WECOM: once_cell::sync::Lazy<Arc<RwLock<BlacklistConfig>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(BlacklistConfig { blocked: Vec::new() })));

fn bl_store(target: Target) -> &'static RwLock<BlacklistConfig> {
    match target {
        Target::Weixin => &BLACKLIST,
        Target::WeCom => &BLACKLIST_WECOM,
    }
}

pub fn bl_load(path: &str) -> Result<(), String> {
    bl_load_into(Target::Weixin, path)
}

pub fn bl_load_for(target: Target, path: &str) -> Result<(), String> {
    bl_load_into(target, path)
}

fn bl_load_into(target: Target, path: &str) -> Result<(), String> {
    let data = std::fs::read_to_string(path).map_err(|e| format!("read: {}", e))?;
    // 兼容两种格式: {blocked: [{name}]} 或 {blocked: ["name1"]}
    let parsed: BlacklistConfig = match serde_json::from_str(&data) {
        Ok(c) => c,
        Err(_) => {
            #[derive(Deserialize)]
            struct OldFormat {
                blocked: Vec<String>,
            }
            let old: OldFormat = serde_json::from_str(&data)
                .map_err(|e| format!("parse: {}", e))?;
            BlacklistConfig {
                blocked: old.blocked.into_iter().map(|n| AutoReplyEntry {
                    name: n,
                    persona: String::new(),
                }).collect(),
            }
        }
    };
    let mut b = bl_store(target).write();
    *b = parsed;
    Ok(())
}

pub fn is_in_blacklist(chat_title: &str) -> bool {
    is_in_blacklist_for(Target::Weixin, chat_title)
}

/// P1-7: 按线查黑名单 (轮内调用点传 round_target())
pub fn is_in_blacklist_for(target: Target, chat_title: &str) -> bool {
    // 2026-12-06 老板令: 企微内置系统号 (客户联系/企业微信团队/群机器人…) 无条件不回复 —
    //   即使客户档被删/损坏/没写成, 内存判定也兜住。按**精确名**匹配 (不用 contains),
    //   避免「VIP客户群」这类真实客户群被「客户群」误伤。
    if target == Target::WeCom && is_wecom_builtin_blocked(chat_title) {
        return true;
    }
    let b = bl_store(target).read();
    let ct = chat_title.to_lowercase();
    for entry in &b.blocked {
        if entry.name.is_empty() { continue; }
        let kw = entry.name.to_lowercase();
        if ct.contains(&kw) {
            return true;
        }
    }
    false
}

/// 归一: 去首尾空白 + 小写 (OCR 可能带空格/大小写抖动)。
fn norm_block_title(s: &str) -> String {
    s.trim().to_lowercase()
}

/// 2026-12-06 老板令: 企微内置系统号精确命中 (逐个全等; 允许标题后紧跟括号补充, 如
/// 「客户群（3）」, 但绝不按子串匹配, 防误伤真实客户/客户群)。
pub fn is_wecom_builtin_blocked(chat_title: &str) -> bool {
    let t = norm_block_title(chat_title);
    if t.is_empty() { return false; }
    WECOM_DEFAULT_BLACKLIST.iter().any(|name| {
        let n = norm_block_title(name);
        if t == n { return true; }
        let Some(rest) = t.strip_prefix(&n) else { return false; };
        let r = rest.trim();
        if r.is_empty() { return true; }
        // 变体只认「括号补充」或「未读计数」; 名字后还有真实文字 (企业微信团队小王) 绝不误伤。
        r.starts_with('(') || r.starts_with('（') || r.starts_with('[') || r.starts_with('【')
            || r.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || "()（）条新消息".contains(c))
    })
}

pub fn bl_get() -> Vec<String> {
    bl_get_for(Target::Weixin)
}

pub fn bl_get_for(target: Target) -> Vec<String> {
    let b = bl_store(target).read();
    b.blocked.iter().map(|e| e.name.clone()).collect()
}

pub fn bl_save(path: String, list: Vec<String>) -> Result<(), String> {
    bl_save_into(Target::Weixin, path, list)
}

pub fn bl_save_for(target: Target, path: String, list: Vec<String>) -> Result<(), String> {
    bl_save_into(target, path, list)
}

fn bl_save_into(target: Target, path: String, list: Vec<String>) -> Result<(), String> {
    let cfg = BlacklistConfig {
        blocked: list.into_iter().map(|n| AutoReplyEntry {
            name: n,
            persona: String::new(),
        }).collect(),
    };
    let s = serde_json::to_string_pretty(&cfg).map_err(|e| format!("serialize: {}", e))?;
    crate::atomic_write::write_atomic(std::path::Path::new(&path), s.as_bytes())
        .map_err(|e| format!("write {}: {}", path, e))?;
    let mut b = bl_store(target).write();
    *b = cfg;
    Ok(())
}

// ============ v5.3 (老板 8/25 17:45+ 拍板): 我的昵称 (群聊@检测用) ============
static MY_NICKNAME: once_cell::sync::Lazy<Arc<RwLock<String>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(String::new())));

pub fn set_my_nickname(nick: String) {
    let mut n = MY_NICKNAME.write();
    *n = nick;
}

pub fn get_my_nickname() -> String {
    MY_NICKNAME.read().clone()
}

// ============ 2026-12-06 老板令: 企微内置系统号默认黑名单 ============
// 这些是 WXWork 自带的会话 (系统号/机器人/团队号), 客服场景绝不该被 AI 回复。
// 12-06 老板令: 这些必须**默认**在黑名单里, 商业软件不能漏回也不该乱回。
//   两层保障: ①启动 ensure 把默认档并进 blacklist_wecom.json (缺失/旧档都补齐, 用户其它条目保留);
//             ②is_in_blacklist_for 内存判定再按精确名兜底 (文件坏了/没写成也拦得住)。
pub const WECOM_DEFAULT_BLACKLIST: [&str; 13] = [
    "客户联系",
    "行业资讯",
    "企业微信团队",
    "企业微信服务商助手",
    "客户群",
    "workbuddy客服",
    "管理企业",
    "群机器人",
    "企业微信开发者中心",
    "微盘",
    "文件传输助手",
    "智能机器人",
    "快速会议",
];

/// 企微内置黑名单补齐 (可测): 文件不存在 → 写默认档; 已存在 → 只把**缺的默认条目**并进去,
/// 用户自己加的条目原样保留。返回 Ok(true) = 落盘有变化; Ok(false) = 已齐不用动。
/// 写失败才 Err。旧名 seed_wecom_default_blacklist_if_missing 保留为同义包装。
pub fn ensure_wecom_default_blacklist(path: &str) -> Result<bool, String> {
    let mut cfg = match std::fs::read_to_string(path) {
        Ok(data) => serde_json::from_str::<BlacklistConfig>(&data).unwrap_or_else(|_| {
            // 兼容旧格式 {blocked: ["名字"]}
            #[derive(Deserialize)]
            struct OldFormat { blocked: Vec<String> }
            serde_json::from_str::<OldFormat>(&data)
                .map(|old| BlacklistConfig {
                    blocked: old.blocked.into_iter().map(|n| AutoReplyEntry { name: n, persona: String::new() }).collect(),
                })
                .unwrap_or_default()
        }),
        Err(_) => BlacklistConfig::default(),
    };
    let mut changed = !std::path::Path::new(path).exists();
    for name in WECOM_DEFAULT_BLACKLIST {
        if !cfg.blocked.iter().any(|e| e.name == name) {
            cfg.blocked.push(AutoReplyEntry { name: name.to_string(), persona: String::new() });
            changed = true;
        }
    }
    if !changed {
        return Ok(false);
    }
    let s = serde_json::to_string_pretty(&cfg).map_err(|e| format!("serialize: {}", e))?;
    crate::atomic_write::write_atomic(std::path::Path::new(path), s.as_bytes())
        .map_err(|e| format!("write {}: {}", path, e))?;
    Ok(true)
}

/// 旧名兼容 (原语义=只在文件缺失时落档; 12-06 起升级为并集补齐)。
pub fn seed_wecom_default_blacklist_if_missing(path: &str) -> Result<bool, String> {
    ensure_wecom_default_blacklist(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-06 老板令: 企微内置系统号必须默认在黑名单 —— 首启落 12 条; 旧档只补缺,
    /// 用户自己加的条目保留; 补齐后再跑不重复写。
    #[test]
    fn wecom_default_blacklist_merges_and_keeps_user_entries() {
        let dir = std::env::temp_dir().join(format!(
            "wl_seed_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("blacklist_wecom.json");
        let ps = path.to_string_lossy().to_string();

        // 1) 首启: 文件不存在 → 落盘 12 条
        assert!(ensure_wecom_default_blacklist(&ps).unwrap());
        let raw = std::fs::read_to_string(&path).unwrap();
        let cfg: BlacklistConfig = serde_json::from_str(&raw).unwrap();
        assert_eq!(cfg.blocked.len(), WECOM_DEFAULT_BLACKLIST.len());
        assert!(cfg.blocked.iter().any(|e| e.name == "客户联系"));
        assert!(cfg.blocked.iter().any(|e| e.name == "企业微信团队"));
        // 已齐 → 不重复写
        assert!(!ensure_wecom_default_blacklist(&ps).unwrap());

        // 2) 旧档只有一条用户条目 → 补齐缺失默认, 用户条目原样保留
        std::fs::write(&path, r#"{"blocked":[{"name":"客户联系","persona":""},{"name":"我家老客户","persona":""}]}"#).unwrap();
        assert!(ensure_wecom_default_blacklist(&ps).unwrap());
        let raw2 = std::fs::read_to_string(&path).unwrap();
        assert!(raw2.contains("企业微信团队"), "缺的默认条目必须补进来");
        assert!(raw2.contains("我家老客户"), "用户自加条目必须保留");
        let cfg2: BlacklistConfig = serde_json::from_str(&raw2).unwrap();
        assert_eq!(cfg2.blocked.iter().filter(|e| e.name == "客户联系").count(), 1, "不得重复");

        // 3) 落盘档能被 bl_load_for 解析 (格式对齐)
        assert!(bl_load_for(Target::WeCom, &ps).is_ok());
        assert!(is_in_blacklist_for(Target::WeCom, "客户联系"));

        std::fs::remove_dir_all(&dir).ok();
    }

    /// 12-06 老板令: 内置系统号按精确名拦; 真实客户群「VIP客户群」绝不能被「客户群」误伤。
    #[test]
    fn wecom_builtin_block_is_exact_not_substring() {
        for n in WECOM_DEFAULT_BLACKLIST {
            assert!(is_wecom_builtin_blocked(n), "内置系统号必须拦: {n}");
            assert!(is_wecom_builtin_blocked(&format!(" {n} ")), "OCR 空白抖动也要拦: {n}");
        }
        assert!(is_wecom_builtin_blocked("客户群（3）"), "带括号计数变体也要拦");
        assert!(is_wecom_builtin_blocked("客户联系 3条新消息"), "未读计数尾巴也要拦");
        assert!(!is_wecom_builtin_blocked("VIP客户群"), "真实客户群不得被误伤");
        assert!(!is_wecom_builtin_blocked("企业微信团队小王"), "名字相近的真实联系人不得误伤");
        assert!(!is_wecom_builtin_blocked("张女士"));
    }

    /// v5.9.33 (老板 9/26 实报): 形近字抖动归一 —— 真机那对文本原样钉住, 防回归。
    ///   真机铁证 2026-09-26 09:17: 同一会话被两次 OCR 读成 '张文宇'(锚) / '张文字'(现值)。
    #[test]
    fn jitter_canonicalizes_real_machine_pair() {
        let names = ["张女士", "张先生", "秦凯", "文件传输助手", "老婆", "张文宇", "王某"];
        // 误读形 (窄带 OCR) → 归一到真名
        assert_eq!(canonical_chat_title_with("张文字", &names), "张文宇");
        // 真名原样
        assert_eq!(canonical_chat_title_with("张文宇", &names), "张文宇");
    }

    /// ⚠ 最重要的一条: 老板真机白名单里同时有 张女士 和 张先生 (只差 1 个汉字)。
    ///   若判据是"差一字即同一人", 两者会被归一 → 给张女士的回复可能进张先生的会话 = 串聊。
    ///   士/生 不形近 → 必须永不归一。
    #[test]
    fn confusable_rule_never_merges_real_distinct_contacts() {
        let names = ["张女士", "张先生"];
        assert_eq!(canonical_chat_title_with("张女士", &names), "张女士");
        assert_eq!(canonical_chat_title_with("张先生", &names), "张先生");
        assert!(!is_confusable_diff("张女士", "张先生"), "士/生 不形近, 绝不能当同一人");
        assert!(jitter_unique_candidate("张女士", &names).is_none(), "两个真实客户不得互相归一");
    }

    #[test]
    fn confusable_rule_only_accepts_known_pairs() {
        // 形近字表内 + 差在**名** → 认
        assert!(is_confusable_diff("张文宇", "张文字")); // 宇/字 (真机)
        assert!(is_confusable_diff("陈未央", "陈末央")); // 未/末 (差在第 2 字)
        assert!(is_confusable_diff("赵己明", "赵已明")); // 己/已
        // 表外 / 不同长度 / 多处不同 → 一律不认 (宁可漏修, 不可串聊)
        assert!(!is_confusable_diff("张三", "张四"));
        assert!(!is_confusable_diff("张文宇", "张文宇宇"), "长度不同不算抖动");
        assert!(!is_confusable_diff("张文宇", "赵文字"), "两处不同不算抖动");
        assert!(!is_confusable_diff("Tom", "Tim"), "字母差 1 个 = 两个人");
        assert!(!is_confusable_diff("", ""));
        // v5.9.33 姓那一格不同 → 不归一 (王/玉 都是真姓, 撞姓的概率远高于撞名)
        assert!(!is_confusable_diff("王小明", "玉小明"), "姓氏格不同不得归一");
        assert!(!is_confusable_diff("帅磊", "师磊"), "师/帅 都是真姓");
    }

    /// 歧义保护: 标题同时像两个名单名 → 不归一 (交给会话判据去拦, 不许猜错人)。
    ///   己/已/巳 是标准三方形近集, 用它构造真正的"双候选"。
    #[test]
    fn ambiguous_jitter_returns_none() {
        let two = ["赵己明", "赵已明"];
        // '赵巳明' 与两者都形近 (巳↔己, 巳↔已) → 歧义 → 不归一
        assert!(
            jitter_unique_candidate("赵巳明", &two).is_none(),
            "同时像两个名单名时必须拒绝归一 (宁可拦, 不可错认)"
        );
        // 只有一个候选时照常归一
        let one = ["赵己明", "王大明"];
        assert_eq!(jitter_unique_candidate("赵已明", &one), Some("赵己明".to_string()));
    }

    /// 回归: 旧的"尾部杂质"规则 (A12-2A) 不能被新代码破坏
    #[test]
    fn legacy_trailing_junk_still_canonicalizes() {
        let names = ["张女士", "张文宇"];
        assert_eq!(canonical_chat_title_with("张女士目、", &names), "张女士");
        assert_eq!(canonical_chat_title_with("张文宇xx", &names), "张文宇");
        // 杂质 > 2 字 → 不归一 (保持现状)
        assert_eq!(canonical_chat_title_with("张女士目、大", &names), "张女士目、大");
    }

    /// 精确命中名单 = 最强证据, 原样返回 (绝不因形近被改到别的名字上)
    #[test]
    fn exact_entry_match_wins_over_jitter() {
        // 名单里被污染成两个名字时 (真机 09:16 后的实际落盘状态):
        // 两侧都必须原样返回 —— 否则真名会被归到污染名上
        let polluted = ["张文宇", "张文字"];
        assert_eq!(canonical_chat_title_with("张文宇", &polluted), "张文宇");
        assert_eq!(canonical_chat_title_with("张文字", &polluted), "张文字");
    }

    /// 写入闸: 抖动名不得新增进名单 (真机污染链: 「让它自动回」把 OCR 误读名原样落盘)
    #[test]
    fn write_gate_rejects_jitter_of_existing_entry() {
        let existing = vec!["张女士".to_string(), "张文宇".to_string()];
        assert_eq!(
            near_duplicate_entry("张文字", &existing),
            Some("张文宇".to_string()),
            "误读名应判为已有条目的抖动"
        );
        // 真名/全新联系人照常放行
        assert_eq!(near_duplicate_entry("张文宇", &existing), None, "精确同名 = 幂等, 不算抖动");
        assert_eq!(near_duplicate_entry("王先生", &existing), None, "全新联系人必须能加进来");
        // 张女士/张先生 这类真实近名不得互相拦
        let two = vec!["张女士".to_string()];
        assert_eq!(near_duplicate_entry("张先生", &two), None, "士/生 是两个真人, 不得拦");
    }

    /// 全新客户 (名单为空) 行为与旧版完全一致 —— 新规则零副作用
    #[test]
    fn empty_roster_never_blocks_anyone() {
        let empty: Vec<String> = Vec::new();
        assert_eq!(near_duplicate_entry("张文宇", &empty), None);
        assert_eq!(near_duplicate_entry("随便谁来着", &empty), None);
        assert_eq!(canonical_chat_title_with("随便谁来着", &[]), "随便谁来着");
    }
}
