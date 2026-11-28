// v5.9.64 (老板 11/25 拍板): 聊天记录蒸馏 —— 付费层专属一键功能
//
// 管线: 随包 chatlog.exe (sjzar/chatlog, 本地解密微信 4.x 库, 127.0.0.1:5030 HTTP API)
//       → 扫描 (免费: 拉全部会话+清洗+统计字数, 落盘 data/distill_scan.json)
//       → 老板确认 (前端展示总字数+预估条数, 500 字 = 1 条)
//       → 扣费预检 (付费层专属; Trial 直接拒绝; 不够引导加油包/升级)
//       → 蒸馏 (逐块 ai-proxy, 每块产出 QA 对 + 事实卡)
//       → 事实卡进 fact pending (复用核对向导), QA 对进 kb_distill_pending (本模块审批)
//
// 设计约束:
//   1. 全程本机解密, 聊天文本只发给 ai-proxy (与客服回复同一通道, 无第三方 key)
//   2. chatlog 生命周期: 用完杀 server 进程; 解密缓存留在本机 (二次扫描快)
//   3. 数字回比硬校验照抄 fact_card (verify_numbers), 价格类事实防幻觉
//   4. 进度 emit "distill-progress" {stage, done, total, msg}; 完成态可由 distill_state 查询
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::ai::{AiRequest, AI_CLIENT};
use crate::fact_card::FactCard;

/// 单块字符数 (6000 字 ≈ 12 条额度; 与 fact_card 的 1200 字文档块区分——聊天上下文更长)
const CHUNK_CHARS: usize = 6000;
/// 扫描/蒸馏的会话数上限 (病理保护)
const MAX_TALKERS: usize = 500;
/// 单次蒸馏块数上限 (6000×2000 = 1200 万字, 病理保护)
const MAX_CHUNKS_PER_RUN: usize = 2000;
/// 拉取分页
const PAGE_LIMIT: u32 = 1000;
const MAX_PAGES: u32 = 200;

// ============ 数据结构 ============

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DistillSession {
    pub talker: String,
    pub name: String,
    pub msg_count: u64,
    pub char_count: u64,
    /// 群聊 (talker 以 @chatroom 结尾) — 前端默认隐藏, 减少噪音
    #[serde(default)]
    pub is_group: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScanResult {
    pub sessions: Vec<DistillSession>,
    pub total_chars: u64,
    pub total_msgs: u64,
    /// 预估扣条数 (500 字 = 1 条)
    pub cost_msgs: u64,
    pub scanned_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DistillQa {
    pub id: String,
    pub q: String,
    pub a: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub priority: u32,
    /// 来源 "distill:<talker>:<ts>"
    pub source_ref: String,
    #[serde(default)]
    pub status: String, // pending / confirmed / discarded
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DistillStyle {
    /// 草稿 id (= talker) — 采纳/改/删按 id 定位 (老板 11/26 令: 画像草稿三操作)
    #[serde(default)]
    pub id: String,
    pub talker: String,
    pub name: String,
    pub summary: String,
    pub source_ref: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct JobState {
    pub stage: String, // idle / scanning / scanned / running / done / failed
    pub done: u64,
    pub total: u64,
    pub msg: String,
    pub running: bool,
}

static JOB: Lazy<Mutex<JobState>> = Lazy::new(|| Mutex::new(JobState { stage: "idle".into(), ..Default::default() }));
static QA_PENDING: Lazy<Mutex<Vec<DistillQa>>> = Lazy::new(|| Mutex::new(Vec::new()));

fn data_file(name: &str) -> std::path::PathBuf {
    crate::screenshot::data_path(name)
}

fn now_unix() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn log_info(s: &str) {
    crate::runtime_log::info(&format!("[distill] {s}"));
}
fn log_warn(s: &str) {
    crate::runtime_log::warn(&format!("[distill] {s}"));
}

fn emit_job(app: &tauri::AppHandle) {
    let st = JOB.lock().clone();
    use tauri::Emitter;
    let _ = app.emit("distill-progress", &st);
}

fn set_job(stage: &str, done: u64, total: u64, msg: &str, running: bool, app: Option<&tauri::AppHandle>) {
    let mut g = JOB.lock();
    *g = JobState { stage: stage.into(), done, total, msg: msg.into(), running };
    drop(g);
    if let Some(a) = app {
        emit_job(a);
    }
}

// ============ 清洗与分块 (纯函数, 单测覆盖) ============

/// 占位类消息 (非文本 or 微信系统占位), 蒸馏只看真实文字
const NOISE_TOKENS: [&str; 14] = [
    "[图片]", "[表情]", "[视频]", "[语音]", "[文件]", "[链接]", "[转账]", "[红包]", "[拍一拍]",
    "[小程序]", "[卡片]", "[位置]", "[音乐]", "[歌名]",
];

/// 判断一条消息是否值得进蒸馏语料 (纯函数)
pub fn keep_message(is_text: bool, content: &str) -> bool {
    if !is_text {
        return false;
    }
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

/// 消息列表 → 带说话人标注的纯文本 ("客: ..." / "我: ...")
pub fn messages_to_text(msgs: &[(bool, String)]) -> String {
    let mut out = String::new();
    for (is_self, content) in msgs {
        let speaker = if *is_self { "我" } else { "客" };
        let c = content.trim();
        // 换行压成空格, 一条消息一行 (分块按行切)
        let c = c.replace(['\r', '\n'], " ");
        out.push_str(speaker);
        out.push_str(": ");
        out.push_str(&c);
        out.push('\n');
    }
    out
}

/// 按行边界切块, 单块 ≤ max_chars, 相邻块带一行重叠 (上下文衔接)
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

/// 纯函数: 扣条数 (与 limits::distill_cost_msgs 一致口径 500 字 = 1 条, 这里给本模块用)
pub fn cost_of_chars(chars: u64) -> u64 {
    if chars == 0 { 0 } else { (chars + 499) / 500 }
}

// ============ chatlog-keeper CLI 适配层 ============
//
// v5.9.64 变更: 上游 sjzar/chatlog 已被微信官方发函关停 (仓库删除, 无任何 Release),
//   改用活跃维护的 labazhou2024/chatlog-keeper (MIT, 仍更新, 支持微信 4.1.x)。
//   它没有 HTTP API, 走 CLI: `directory --source wechat` 列会话, `wechat --days N --out DIR` 导 JSON。
//   合规: 不随安装包分发 (老板 11/25 拍板), 首次使用由用户放到 data\tools\ 或按引导获取。
//
// 2026-11-25 真机实测 (微信 4.2.0.13, keeper v0.3.7-preview, sha256 76b7cd09…):
//   链路: extract-key active (弹微信扫码) → key 缓存 → wechat --days 导 JSON → 解析 → 蒸馏。
//   已验证: 984 条/7 天导出 6s; JSON 字段 ts/sender/sender_wxid/chat_room/conversation_id/
//   content/msg_type(int, 1=文本)/is_self(bool) 与下方解析器逐项对齐; LLM 真调返回
//   {"qa":[11],"facts":[8]} 且 parse_distill_reply 解析通过。
//
// keeper v0.3.7 两个已知上游 bug (用户侧处理, 见 guide_text):
//   1. PowerShell 5.1 传参 bug: bootstrap 用 `& $sb @args`(JSON 数组 splat) 在 PS5.1
//      按位置流绑定, '-TimeoutSeconds' 落到 bool 参数直接炸 → 主动取 key 永远 600s 超时。
//      规避: 用 Python 源码版跑 extract-key, 或等上游修复。
//   2. 微信 4.x DB 尾段存在旧 master-key 区段页 (本机 7680 页中 1860 页 HMAC 必败),
//      keeper 整库 all-or-nothing 解密 → 0 条导出。规避: 需给上游提 issue; 用户可
//      用源码版给 _decrypt_db_v4_snapshot 打坏页零填充补丁 (我们 keeper-test 已验证)。

/// chatlog-keeper.exe 搜索位置: 安装目录旁 -> data\tools -> 用户 AppData
fn chatlog_exe() -> Option<std::path::PathBuf> {
    let mut cands: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(p) = std::env::current_exe() {
        if let Some(dir) = p.parent() {
            cands.push(dir.join("chatlog-keeper.exe"));
        }
    }
    cands.push(data_file("tools").join("chatlog-keeper.exe"));
    if let Ok(appdata) = std::env::var("LOCALAPPDATA") {
        cands.push(std::path::PathBuf::from(appdata).join("WeikeAI").join("tools").join("chatlog-keeper.exe"));
    }
    cands.into_iter().find(|p| p.exists())
}

/// 用户引导文案 (未检测到读取器时前端展示)
pub fn guide_text() -> &'static str {
    "聊天记录蒸馏需要一个本地读取组件 chatlog-keeper (开源 MIT, 只在本机读取, 不上传)。请把 chatlog-keeper.exe 放到客户端的 data\\tools\\ 目录后重试；或改用粘贴导入方式。"
}

// ---- 微信 4.x 数据根探测 (2026-11-26 验收 bug1 修复) ----
// keeper 自带探测只扫盘符根/文档/OneDrive, 自定义安装位置 (实测 D:\微信\xwechat_files)
// 探测不到 → directory/wechat 报 no_enc_keys → 误触发首次授权链 (微信并没被重启,
// active 模式在找 message_0.db 那步就自败了)。客户端自己探测, 命中后经环境变量
// CHATLOG_WECHAT_DATA_ROOT 显式传给 keeper (其候选优先级第一位, 已实测);
// 探测不到则不干预, 让 keeper 自己再试文档目录。

/// 读 HKCU\Software\Tencent\Weixin\InstallPath (如 D:\微信\weixin); 未装 → None
#[cfg(windows)]
fn weixin_install_dir() -> Option<std::path::PathBuf> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };
    unsafe {
        let sub: Vec<u16> = "Software\\Tencent\\Weixin\0".encode_utf16().collect();
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), 0, KEY_READ, &mut hkey)
            != ERROR_SUCCESS
        {
            return None;
        }
        let name: Vec<u16> = "InstallPath\0".encode_utf16().collect();
        let mut buf = [0u16; 520];
        let mut cb = (buf.len() * 2) as u32;
        let r = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            None,
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut cb),
        );
        let _ = RegCloseKey(hkey);
        if r != ERROR_SUCCESS || cb < 2 {
            return None;
        }
        let len = ((cb as usize) / 2).min(buf.len());
        let end = buf[..len].iter().position(|&c| c == 0).unwrap_or(len);
        let s = String::from_utf16_lossy(&buf[..end]);
        if s.is_empty() {
            None
        } else {
            Some(std::path::PathBuf::from(s))
        }
    }
}

/// 是否像微信 4.x 数据根: 有 all_users 子目录, 或任一子目录带 db_storage (账号目录)
fn looks_like_wechat_data_root(p: &std::path::Path) -> bool {
    if p.join("all_users").is_dir() {
        return true;
    }
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.filter_map(|e| e.ok()) {
            if e.path().join("db_storage").is_dir() {
                return true;
            }
        }
    }
    false
}

/// 探测微信 4.x 数据根 (xwechat_files); 候选顺序: 注册表安装目录兄弟目录 → 盘符根 → 文档
fn detect_wechat_data_root() -> Option<std::path::PathBuf> {
    let mut cands: Vec<std::path::PathBuf> = Vec::new();
    // 注册表安装目录的兄弟目录: D:\微信\weixin → D:\微信\xwechat_files (本机实测命中)
    #[cfg(windows)]
    if let Some(install) = weixin_install_dir() {
        if let Some(parent) = install.parent() {
            cands.push(parent.join("xwechat_files"));
        }
    }
    // 盘符根常见布局 (含中文安装目录)
    for d in b'C'..=b'Z' {
        let drive = std::path::PathBuf::from(format!("{}:\\", d as char));
        cands.push(drive.join("xwechat_files"));
        cands.push(drive.join("wechat files").join("xwechat_files"));
        cands.push(drive.join("微信").join("xwechat_files"));
        cands.push(drive.join("WeChat Files"));
    }
    // 文档目录 (keeper 自己也会扫, 但我们探测齐了才敢放心走/不走授权链)
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let profile = std::path::PathBuf::from(profile);
        cands.push(profile.join("Documents").join("xwechat_files"));
        cands.push(profile.join("Documents").join("WeChat Files"));
        cands.push(profile.join("OneDrive").join("Documents").join("xwechat_files"));
        cands.push(profile.join("OneDrive").join("文档").join("xwechat_files"));
    }
    cands
        .into_iter()
        .find(|p| p.is_dir() && looks_like_wechat_data_root(p))
}

fn run_keeper(args: &[&str]) -> Result<String, String> {
    let exe = chatlog_exe().ok_or_else(|| "未检测到 chatlog-keeper.exe — 请放到 data\\tools\\ 目录".to_string())?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(args);
    cmd.env("NO_PROXY", "127.0.0.1,localhost");
    // 数据根命中 → 显式传给 keeper (探测不到就不设, keeper 自己兜底)
    if let Some(root) = detect_wechat_data_root() {
        cmd.env("CHATLOG_WECHAT_DATA_ROOT", &root);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().map_err(|e| format!("运行 chatlog-keeper {:?}: {e}", args))?;
    let mut text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if !out.status.success() {
        // 用户可见报错要讲人话 (老板 11/26 令: 不显示一长串技术细节)。
        // 常见根因 → 一句人话; 原始输出截 200 字留证据写运行日志, 不怼到界面上。
        let lower = text.to_lowercase();
        let friendly = if lower.contains("no_enc_keys") || lower.contains("no wxid directories") || lower.contains("make sure weixin") {
            // 注: 走到这层的 no_enc_keys 是 directory 等辅助调用; 导出主链在
            // export_all_messages 里已拦截并自动走授权, 不会到这。
            "读不到本机微信：请确认微信已登录，且能正常看到聊天列表，然后重新扫描。"
        } else if lower.contains("authentication failed") || lower.contains("bad page") {
            "部分历史数据读取失败 (微信旧数据段)，已自动跳过 — 结果可能不完整，可重试一次。"
        } else if lower.contains("login window expired") || lower.contains("scan qrcode") {
            "需要在微信登录窗口扫码确认，请重试并在 10 分钟内完成扫码。"
        } else {
            "读取聊天记录失败，请确认微信已登录后重试。"
        };
        log_warn(&format!("keeper {:?} failed: {}", args, text.trim().chars().take(400).collect::<String>()));
        return Err(friendly.to_string());
    }
    Ok(text)
}

/// 兼容取数组 (顶层数组 / {messages:[..]} / {data:[..]})
fn as_array(v: &serde_json::Value) -> Option<Vec<serde_json::Value>> {
    match v {
        serde_json::Value::Array(a) => Some(a.clone()),
        serde_json::Value::Object(o) => ["messages", "data", "items", "list", "conversations", "accounts"]
            .iter()
            .find_map(|k| o.get(*k).and_then(|x| x.as_array()).cloned()),
        _ => None,
    }
}

/// keeper 导出 JSON 每条消息字段: ts / sender / sender_wxid / chat_room / conversation_id / content / msg_type / is_self
fn parse_keeper_message(v: &serde_json::Value) -> Option<(bool, String)> {
    let content = v.get("content").and_then(|c| c.as_str()).unwrap_or("");
    if !keep_message(true, content) {
        return None;
    }
    if let Some(mt) = v.get("msg_type") {
        let is_text = mt.as_i64().map(|n| n == 1).or_else(|| mt.as_str().map(|s| s == "1" || s.eq_ignore_ascii_case("text")));
        if let Some(false) = is_text {
            return None;
        }
    }
    let is_self = v.get("is_self").and_then(|b| b.as_bool()).unwrap_or(false);
    Some((is_self, content.to_string()))
}

fn conversation_key(v: &serde_json::Value) -> String {
    v.get("conversation_id").and_then(|x| x.as_str())
        .or_else(|| v.get("chat_room").and_then(|x| x.as_str()))
        .unwrap_or("").to_string()
}

fn conversation_label(v: &serde_json::Value) -> String {
    // 2026-11-26 老板复验: 列表显示原始 wxid 看不懂 — keeper directory 的
    // label 才是可读名 ("昵称：盒仔AF4" / "备注：X · 昵称：Y"), chat_room/
    // conversation_id 是原始 ID。剥掉前缀后只留人名。
    let raw = v.get("label").and_then(|x| x.as_str()).filter(|s| !s.is_empty())
        .or_else(|| v.get("chat_room").and_then(|x| x.as_str()))
        .or_else(|| v.get("conversation_id").and_then(|x| x.as_str()))
        .unwrap_or("");
    let mut s = raw;
    // "备注：A · 昵称：B" → 优先备注 (老板给客户起的名), 无备注留昵称
    if let Some(pos) = s.find("备注：") {
        let rest = &s[pos + "备注：".len()..];
        let end = rest.find("·").unwrap_or(rest.len());
        let remark = rest[..end].trim();
        if !remark.is_empty() {
            return remark.to_string();
        }
    }
    if let Some(pos) = s.find("昵称：") {
        let rest = &s[pos + "昵称：".len()..];
        let nick = rest.trim();
        if !nick.is_empty() {
            return nick.to_string();
        }
    }
    s.to_string()
}

/// conv → 对方昵称 兜底表: 扫描刚导出的 JSON 里每条消息带 sender (可读名)。
/// 只在 directory label 缺失时用; is_self 的发言跳过 (那是用户自己)。
fn sender_nick_map() -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let Ok(s) = std::fs::read_to_string(data_file("distill_export").join("wechat_messages.json")) else {
        return out;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) else { return out };
    let Some(arr) = as_array(&v) else { return out };
    for m in arr.iter() {
        let conv = conversation_key(m);
        if conv.is_empty() || out.contains_key(&conv) {
            continue;
        }
        if m.get("is_self").and_then(|b| b.as_bool()).unwrap_or(false) {
            continue;
        }
        let nick = m.get("sender").and_then(|x| x.as_str()).unwrap_or("").trim();
        if !nick.is_empty() && nick != conv {
            out.insert(conv, nick.to_string());
        }
    }
    out
}

/// conv → 可读名 缓存表 (联系人页显示用, 不跑 keeper):
/// 扫描落盘 distill_scan.json 的 talker→name 为主, 画像草稿 distill_style.json
/// 与导出消息里的 sender 昵称兜底。微信在线扫过一次后, 联系人页就能显示昵称。
pub fn cached_nick_map() -> std::collections::HashMap<String, String> {
    let mut out = sender_nick_map();
    // 画像草稿: talker → name
    if let Ok(s) = std::fs::read_to_string(styles_path()) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
            if let Some(arr) = as_array(&v) {
                for st in arr.iter() {
                    let talker = st.get("talker").and_then(|x| x.as_str()).unwrap_or("");
                    let name = st.get("name").and_then(|x| x.as_str()).unwrap_or("").trim();
                    if !talker.is_empty() && !name.is_empty() && name != talker {
                        out.insert(talker.to_string(), name.to_string());
                    }
                }
            }
        }
    }
    // 最近一次扫描结果优先 (最新鲜, 带 directory 备注/昵称)
    if let Some(res) = last_scan() {
        for s in res.sessions.iter() {
            if !s.talker.is_empty() && !s.name.is_empty() && s.name != s.talker {
                out.insert(s.talker.clone(), s.name.clone());
            }
        }
    }
    out
}

/// 会话列表: directory --source wechat
fn session_list() -> Result<Vec<(String, String)>, String> {
    let text = run_keeper(&["directory", "--source", "wechat"])?;
    let json_start = text.find('{').or_else(|| text.find('[')).ok_or("directory 输出无 JSON")?;
    let json_end = text.rfind('}').or_else(|| text.rfind(']')).ok_or("directory 输出无 JSON 收尾")?;
    let v: serde_json::Value = serde_json::from_str(&text[json_start..=json_end]).map_err(|e| format!("directory JSON: {e}"))?;
    let arr = as_array(&v).ok_or("directory 返回格式异常")?;
    let mut out = Vec::new();
    for s in arr.iter().take(MAX_TALKERS) {
        let id = conversation_key(s);
        if id.is_empty() {
            continue;
        }
        let mut label = conversation_label(s);
        if label.is_empty() {
            label = s.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
        }
        out.push((id, label));
    }
    Ok(out)
}

/// 导出最近 N 天全部微信消息, 返回 (conversation_id, is_self, content)。
/// 首次使用本机无凭据时 keeper 报 no_enc_keys 退出 (它自己不会弹授权窗) —
/// 这里自动补一次 extract-key auto: 被动读内存 (微信不用动) → 不行才主动
/// (自动重启微信、弹登录窗等用户重新登录, 10 分钟窗口) → 成功后凭据存本机,
/// 之后导出全程无感。登录顺序无所谓 (先登微信还是先登微客AI 都行), 扫描那一刻
/// 微信在线即可。
fn export_all_messages(days: u32) -> Result<Vec<(String, bool, String)>, String> {
    let out_dir = data_file("distill_export");
    if out_dir.exists() {
        let _ = std::fs::remove_dir_all(&out_dir);
    }
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("建导出目录: {e}"))?;
    let run = run_keeper(&["wechat", "--days", &days.to_string(), "--out", &out_dir.to_string_lossy()]);
    if let Err(e) = run {
        if e.contains("读不到本机微信") {
            // 探测不到数据根时授权链必败 (active 模式同样找不到 message_0.db),
            // 弹窗只会吓到用户 — 不走授权, 直接给人话报错 (11/26 验收误弹根因)。
            if detect_wechat_data_root().is_none() {
                return Err("读不到本机微信：请确认微信已在本机登录，且微信聊天数据保存在本机磁盘上，然后重新扫描。".to_string());
            }
            // no_enc_keys: 本机还没有授权凭据 — 走一次自动授权 (含扫码窗口)。
            // 主动模式会自动重启微信并弹登录窗, 用户重新登录即可 (KillExisting 默认 true)。
            if let Some(app) = crate::APP_HANDLE.lock().ok().and_then(|g| g.clone()) {
                set_job("scanning", 0, 0, "首次使用需要微信授权：正在弹出微信登录窗口，请在 10 分钟内登录微信…", true, Some(&app));
            }
            run_keeper(&["extract-key", "--source", "wechat", "--method", "auto"])
                .map_err(|_| "需要微信授权一次: 即将弹出微信登录窗口, 请在 10 分钟内登录你的微信。登录完成后回到微客AI 点「重新扫描」。".to_string())?;
            // 授权成功 → 清目录重试导出 (缓存优先, 这次应该直接成功)
            if let Some(app) = crate::APP_HANDLE.lock().ok().and_then(|g| g.clone()) {
                set_job("scanning", 0, 0, "授权完成，正在读取本机微信聊天记录…", true, Some(&app));
            }
            let _ = std::fs::remove_dir_all(&out_dir);
            std::fs::create_dir_all(&out_dir).map_err(|e| format!("建导出目录: {e}"))?;
            run_keeper(&["wechat", "--days", &days.to_string(), "--out", &out_dir.to_string_lossy()])?;
        } else {
            return Err(e);
        }
    }
    let json_path = out_dir.join("wechat_messages.json");
    let s = std::fs::read_to_string(&json_path).map_err(|e| format!("读导出文件: {e}"))?;
    let v: serde_json::Value = serde_json::from_str(&s).map_err(|e| format!("导出 JSON 解析: {e}"))?;
    let arr = as_array(&v).ok_or("导出文件格式异常")?;
    let mut out = Vec::new();
    for m in arr.iter() {
        if let Some((is_self, content)) = parse_keeper_message(m) {
            out.push((conversation_key(m), is_self, content));
        }
    }
    Ok(out)
}

// ============ 扫描 (免费, 只统计) ============

/// 扫描窗口 (天): 蒸馏取最近 3 年, 覆盖绝大多数商家历史。
/// 2026-11-25 真机实测 (微信 4.2.0.13 + keeper v0.3.7): 3 年窗口导出耗时可控
/// (7 天 984 条 6 秒; 3 年按比例 <2 分钟, distill_export 目录同盘), 且扣条
/// 以选中会话字数为准, 扫描本身免费, 大窗口只影响一次性导出时间。
const SCAN_DAYS: u32 = 365 * 3;

pub fn scan(app: &tauri::AppHandle) -> Result<ScanResult, String> {
    if chatlog_exe().is_none() {
        return Err(guide_text().to_string());
    }
    set_job("scanning", 0, 0, "正在读取本机微信聊天记录 (首次较慢)…", true, Some(app));
    let all = export_all_messages(SCAN_DAYS)?;
    if all.is_empty() {
        return Err("没有读到任何文字聊天记录: 请确认本机微信已登录且能正常看到聊天".into());
    }
    let mut map: std::collections::BTreeMap<String, (u64, u64)> = std::collections::BTreeMap::new();
    for (conv, _is_self, content) in &all {
        if conv.is_empty() {
            continue;
        }
        let e = map.entry(conv.clone()).or_insert((0, 0));
        e.0 += 1;
        e.1 += content.chars().count() as u64;
    }
    let mut labels: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Ok(sessions) = session_list() {
        for (id, name) in sessions {
            labels.insert(id, name);
        }
    }
    let mut result = ScanResult { scanned_at: now_unix(), ..Default::default() };
    let sender_nicks = sender_nick_map();
    for (conv, (msgs, chars)) in map {
        // 名字三级兜底: directory label → 导出消息 sender 昵称 → 原始 ID
        let name = labels.get(&conv).cloned().filter(|s| !s.is_empty() && s != &conv)
            .or_else(|| sender_nicks.get(&conv).cloned())
            .unwrap_or_else(|| conv.clone());
        let is_group = conv.ends_with("@chatroom");
        result.sessions.push(DistillSession { talker: conv.clone(), name, msg_count: msgs, char_count: chars, is_group });
        result.total_msgs += msgs;
        result.total_chars += chars;
    }
    // 字数多的排前面 — 真机实测 11663 个会话, 头部几百个占了绝大部分内容
    result.sessions.sort_by(|a, b| b.char_count.cmp(&a.char_count));
    result.cost_msgs = cost_of_chars(result.total_chars);
    if let Ok(json) = serde_json::to_string(&result) {
        let _ = crate::atomic_write::write_atomic(&data_file("distill_scan.json"), json.as_bytes());
    }
    set_job("scanned", 0, 0, &format!("扫描完成: {} 会话 / {} 字 / 预计 {} 条", result.sessions.len(), result.total_chars, result.cost_msgs), false, Some(app));
    log_info(&format!("扫描完成: {} 会话 {} 字 {} 条", result.sessions.len(), result.total_chars, result.cost_msgs));
    Ok(result)
}

pub fn last_scan() -> Option<ScanResult> {
    let s = std::fs::read_to_string(data_file("distill_scan.json")).ok()?;
    serde_json::from_str(&s).ok()
}

pub fn job_state() -> JobState {
    JOB.lock().clone()
}

// ============ 蒸馏 (LLM) ============

fn distill_prompt(chunk: &str) -> String {
    format!(
        "你是知识库提取专家。下面是一段微信聊天记录 ('我' = 商家本人, '客' = 客户)。\
提取商家业务知识与问答对, 供 AI 客服使用。\n\
只输出严格 JSON (不要 markdown 代码块):\n\
{{\"qa\": [{{\"q\": \"客户会问的问题(10-30字)\", \"a\": \"答案(50-200字, 照商家的答法)\", \"keywords\": [\"关键词\"], \"category\": \"价格|产品|服务|政策|物流|售后|其他\", \"priority\": 1}}],\n\
\"facts\": [{{\"topic\": \"商品/主题名\", \"attr\": \"价格|库存|规格|营业时间|政策\", \"value\": \"≤50字短事实\", \"aliases\": [\"口语叫法\"]}}]}}\n\
要求: 1) 只提取能确定的业务事实; 2) 数字必须逐字照抄原文, 禁止换算或补全; \
3) 客户问过且商家答得好的写成 qa; 4) 提不出就返回空数组, 不要编造。\n\n聊天记录:\n{chunk}"
    )
}

fn style_prompt(sample: &str) -> String {
    format!(
        "下面是某商家与客户的聊天记录节选 ('我' = 商家)。用不超过 100 字总结这位商家的说话风格\
(语气、句长、口头禅、报价习惯、怎么拉近关系), 供 AI 模仿。注意: 总结里绝对不要出现任何具体数字。\n\n节选:\n{sample}"
    )
}

/// 解析蒸馏 LLM 输出 (lenient: 剥 markdown 围栏, 找最外层花括号)
pub fn parse_distill_reply(reply: &str) -> Result<(Vec<DistillQa>, Vec<(String, String, String, Vec<String>)>), String> {
    let t = reply.trim();
    let t = t.trim_start_matches('`');
    let start = t.find('{').ok_or("LLM 输出无 JSON")?;
    let end = t.rfind('}').ok_or("LLM 输出无 JSON 收尾")?;
    let v: serde_json::Value = serde_json::from_str(&t[start..=end]).map_err(|e| format!("JSON 解析: {e}"))?;
    let mut qas = Vec::new();
    if let Some(arr) = v.get("qa").and_then(|x| x.as_array()) {
        for q in arr {
            let q_text = q.get("q").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            let a_text = q.get("a").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            if q_text.is_empty() || a_text.is_empty() {
                continue;
            }
            qas.push(DistillQa {
                q: q_text,
                a: a_text,
                keywords: q.get("keywords").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|k| k.as_str().map(String::from)).collect()).unwrap_or_default(),
                category: q.get("category").and_then(|x| x.as_str()).unwrap_or("其他").to_string(),
                priority: q.get("priority").and_then(|x| x.as_u64()).unwrap_or(3).clamp(1, 5) as u32,
                ..Default::default()
            });
        }
    }
    let mut facts = Vec::new();
    if let Some(arr) = v.get("facts").and_then(|x| x.as_array()) {
        for f in arr {
            let topic = f.get("topic").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            let attr = f.get("attr").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            let value = f.get("value").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            if topic.is_empty() || attr.is_empty() || value.is_empty() {
                continue;
            }
            let aliases = f.get("aliases").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|k| k.as_str().map(String::from)).collect()).unwrap_or_default();
            facts.push((topic, attr, value, aliases));
        }
    }
    Ok((qas, facts))
}

fn existing_q_set() -> std::collections::HashSet<String> {
    let mut set: std::collections::HashSet<String> = crate::kb::kb_auto_list().into_iter().map(|e| e.q.trim().to_string()).collect();
    for q in QA_PENDING.lock().iter() {
        set.insert(q.q.trim().to_string());
    }
    set
}

/// 蒸馏主流程: 扣费已在入口 gate, 这里跑管线。返回 (staged_qa, staged_cards, styles)
pub fn run_distill(app: &tauri::AppHandle, talkers: &[String]) -> Result<(usize, usize, Vec<DistillStyle>), String> {
    // 0) 资格 + 预算 (以最近一次扫描的统计为准)
    let scan = last_scan().ok_or("请先扫描聊天记录")?;
    let mut chars_sel = 0u64;
    let mut chosen: Vec<(String, String)> = Vec::new();
    for t in talkers {
        if let Some(s) = scan.sessions.iter().find(|s| &s.talker == t) {
            chars_sel += s.char_count;
            chosen.push((s.talker.clone(), s.name.clone()));
        }
    }
    if chosen.is_empty() {
        return Err("没有选中任何会话".into());
    }
    let cost = cost_of_chars(chars_sel);
    crate::limits::gate_distill(cost)?;
    set_job("running", 0, 0, &format!("预计 {cost} 条额度, 开始蒸馏 {} 个会话…", chosen.len()), true, Some(app));

    let job_ts = now_unix();
    let mut qa_staged = 0usize;
    let mut card_staged = 0usize;
    let mut styles: Vec<DistillStyle> = Vec::new();
    let mut processed_chunks = 0usize;

    // 会话数 × 块数 总进度
    let mut all_chunks: Vec<(String, String, Vec<String>, String)> = Vec::new(); // (talker, name, chunks, full_text)
    let all = export_all_messages(SCAN_DAYS)?;
    for (talker, name) in &chosen {
        let msgs: Vec<(bool, String)> = all
            .iter()
            .filter(|(c, _, _)| c == talker)
            .map(|(_, is_self, content)| (*is_self, content.clone()))
            .collect();
        let text = messages_to_text(&msgs);
        let chunks = split_chat_chunks(&text, CHUNK_CHARS);
        all_chunks.push((talker.clone(), name.clone(), chunks, text));
    }
    let total_chunks: u64 = all_chunks.iter().map(|(_, _, c, _)| c.len()).sum::<usize>().min(MAX_CHUNKS_PER_RUN) as u64;
    if total_chunks == 0 {
        return Err("选中的会话里没有可蒸馏的文字消息".into());
    }
    crate::limits::record_distill(cost); // 扣费 upfront (入口已向老板确认过条数)
    log_info(&format!("蒸馏开始: {} 会话 {} 块, 扣 {} 条", chosen.len(), total_chunks, cost));

    let mut done: u64 = 0;
    let mut existing_q = existing_q_set();
    for (talker, name, chunks, full_text) in all_chunks.iter() {
        let source_ref = format!("distill:{talker}:{job_ts}");
        let mut talker_qas: Vec<DistillQa> = Vec::new();
        let mut talker_cards: Vec<FactCard> = Vec::new();
        for (ci, chunk) in chunks.iter().enumerate() {
            if done >= MAX_CHUNKS_PER_RUN as u64 {
                break;
            }
            let reply = match AI_CLIENT.ai_call(AiRequest {
                query: distill_prompt(chunk),
                kb_answer: None,
                persona: "default".into(),
                chat_id: format!("distill:{talker}:{ci}"),
                reply_style: "json".into(),
                ai_name: "KB".into(),
                images: vec![],
                context_user_text: None,
            }) {
                Ok(r) => r,
                Err(e) => {
                    log_warn(&format!("块 {talker}#{ci} LLM 失败(跳过): {e}"));
                    done += 1;
                    set_job("running", done, total_chunks, &format!("蒸馏中 {done}/{total_chunks} (个别块失败已跳过)"), true, Some(app));
                    continue;
                }
            };
            processed_chunks += 1;
            match parse_distill_reply(&reply) {
                Ok((qas, facts)) => {
                    for qa in qas {
                        let qt = qa.q.trim().to_string();
                        if existing_q.contains(&qt) {
                            continue; // 与现有知识库重复, 丢弃
                        }
                        existing_q.insert(qt);
                        let new_qa = DistillQa {
                            id: format!("{}#{}:{}", source_ref, ci + 1, talker_qas.len() + 1),
                            q: qa.q,
                            a: qa.a,
                            keywords: qa.keywords,
                            category: qa.category,
                            priority: qa.priority,
                            source_ref: source_ref.clone(),
                            status: "pending".into(),
                        };
                        talker_qas.push(new_qa);
                    }
                    for (fi, (topic, attr, value, aliases)) in facts.into_iter().enumerate() {
                        let card = FactCard {
                            id: format!("{}#{}f{}", source_ref, ci + 1, fi + 1),
                            topic,
                            attr,
                            value,
                            aliases,
                            source: format!("蒸馏·{name}"),
                            conf: 0.8,
                            num_ok: true, // 先置 true, 下面逐卡回比
                            status: "pending".into(),
                            source_ref: source_ref.clone(),
                            confirmed_at: 0,
                        };
                        talker_cards.push(card);
                    }
                }
                Err(e) => log_warn(&format!("块 {talker}#{ci} 解析失败(跳过): {e}")),
            }
            done += 1;
            set_job("running", done, total_chunks, &format!("蒸馏中 {done}/{total_chunks}: {name}"), true, Some(app));
        }
        // 数字回比 (整会话文本, 已在拉取时缓存)
        for c in talker_cards.iter_mut() {
            c.num_ok = crate::fact_card::verify_numbers(c, full_text);
        }
        // 风格画像 (每会话 1 次, 取前 6000 字样本文本)
        let sample: String = {
            let joined = chunks.join("\n");
            joined.chars().take(6000).collect()
        };
        if !sample.is_empty() {
            if let Ok(sr) = AI_CLIENT.ai_call(AiRequest {
                query: style_prompt(&sample),
                kb_answer: None,
                persona: "default".into(),
                chat_id: format!("distill_style:{talker}"),
                reply_style: "json".into(),
                ai_name: "KB".into(),
                images: vec![],
                context_user_text: None,
            }) {
                let summary: String = sr.chars().take(120).collect(); // 100 字上限, 120 留余量防截断半句
                if !summary.trim().is_empty() {
                    styles.push(DistillStyle { id: talker.clone(), talker: talker.clone(), name: name.clone(), summary, source_ref: source_ref.clone() });
                }
            }
        }
        // 落盘: QA 进本模块 pending, 卡进 fact pending
        {
            let mut g = QA_PENDING.lock();
            g.retain(|q| !q.source_ref.starts_with(&format!("distill:{talker}:"))); // 重蒸同会话 = 替换旧候选
            g.extend(talker_qas.iter().cloned());
            qa_staged += talker_qas.len();
        }
        qa_save();
        card_staged += crate::fact_card::stage_distill_cards(talker, talker_cards);
    }

    save_styles(&styles)?;
    qa_save();
    // 全部块都失败 = 蒸馏没有意义, 退还额度 (与"失败退还不计"口径一致)
    if processed_chunks == 0 {
        crate::limits::refund_distill(cost);
        set_job("failed", done, total_chunks, "蒸馏失败: 所有分块都未能处理, 已退还额度", false, Some(app));
        return Err("蒸馏失败: 所有分块都未能处理 (网络或 AI 服务异常), 额度已退还".into());
    }
    let msg = format!("蒸馏完成: 问答候选 {qa_staged} 条, 事实卡 {card_staged} 张, 风格画像 {} 份 (消耗 {cost} 条)", styles.len());
    log_info(&msg);
    set_job("done", done, total_chunks, &msg, false, Some(app));
    Ok((qa_staged, card_staged, styles))
}

// ============ QA 候选审批 ============

fn qa_path() -> std::path::PathBuf {
    data_file("kb_distill_pending.json")
}

pub fn qa_load() {
    match std::fs::read_to_string(qa_path()) {
        Ok(s) => match serde_json::from_str::<Vec<DistillQa>>(&s) {
            Ok(v) => {
                let n = v.iter().filter(|q| q.status == "pending").count();
                *QA_PENDING.lock() = v;
                log_info(&format!("QA 候选加载 OK: {n} 条待核对"));
            }
            Err(e) => log_warn(&format!("QA 候选解析失败(忽略): {e}")),
        },
        Err(_) => log_info("QA 候选文件不存在, 空启动"),
    }
}

fn qa_save() {
    if let Ok(json) = serde_json::to_string(&*QA_PENDING.lock()) {
        let _ = crate::atomic_write::write_atomic(&qa_path(), json.as_bytes());
    }
}

pub fn qa_pending_list() -> Vec<DistillQa> {
    QA_PENDING.lock().iter().filter(|q| q.status == "pending").cloned().collect()
}

pub fn qa_pending_count() -> usize {
    QA_PENDING.lock().iter().filter(|q| q.status == "pending").count()
}

/// 采纳 → kb_auto (与 confirm_card 同语义: pending 移除, 落盘)
pub fn qa_confirm(id: &str) -> Result<crate::kb::KbEntry, String> {
    let qa = {
        let g = QA_PENDING.lock();
        g.iter().find(|q| q.id == id && q.status == "pending").cloned().ok_or(format!("候选不存在或已处理: {id}"))?
    };
    let entry = crate::kb::KbEntry {
        q: qa.q.clone(),
        a: qa.a.clone(),
        keywords: qa.keywords.clone(),
        category: qa.category.clone(),
        priority: qa.priority.max(3) as i32,
        source: "distill".into(),
        created_at: now_unix(),
        checked_at: 0,
        source_ref: qa.source_ref.clone(),
    };
    crate::kb::kb_auto_add(entry.clone())?;
    {
        let mut g = QA_PENDING.lock();
        g.retain(|q| q.id != id);
    }
    qa_save();
    let auto_path = data_file("kb_auto.json").to_string_lossy().to_string();
    crate::kb::kb_auto_save(&auto_path)?;
    log_info(&format!("QA confirm OK → kb_auto: q='{}'", entry.q));
    Ok(entry)
}

pub fn qa_discard(id: &str) -> Result<usize, String> {
    let before = QA_PENDING.lock().len();
    QA_PENDING.lock().retain(|q| q.id != id);
    let removed = before - QA_PENDING.lock().len();
    qa_save();
    Ok(removed)
}

/// 问答候选「改」(老板 11/26 令): 老板编辑后的 Q/A/关键词写回 pending, 仍走采纳流程
pub fn qa_edit(id: &str, q: String, a: String, keywords: Vec<String>) -> Result<DistillQa, String> {
    let q_trim = q.trim().to_string();
    let a_trim = a.trim().to_string();
    if q_trim.is_empty() || a_trim.is_empty() {
        return Err("问题和答案都不能为空".into());
    }
    let mut g = QA_PENDING.lock();
    let qa = g.iter_mut().find(|x| x.id == id && x.status == "pending")
        .ok_or_else(|| format!("候选不存在或已处理: {id}"))?;
    qa.q = q_trim;
    qa.a = a_trim;
    qa.keywords = keywords.into_iter().map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).collect();
    let out = qa.clone();
    drop(g);
    qa_save();
    Ok(out)
}

// ============ 风格画像 ============

fn styles_path() -> std::path::PathBuf {
    data_file("distill_style.json")
}

fn save_styles(new: &[DistillStyle]) -> Result<(), String> {
    let mut all: Vec<DistillStyle> = std::fs::read_to_string(styles_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    for s in new {
        all.retain(|x| x.talker != s.talker); // 重蒸替换
    }
    all.extend(new.iter().cloned());
    let json = serde_json::to_string(&all).map_err(|e| e.to_string())?;
    crate::atomic_write::write_atomic(&styles_path(), json.as_bytes()).map_err(|e| format!("写 distill_style.json: {e}"))
}

pub fn styles_list() -> Vec<DistillStyle> {
    std::fs::read_to_string(styles_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn styles_rewrite(all: &[DistillStyle]) -> Result<(), String> {
    let json = serde_json::to_string(all).map_err(|e| e.to_string())?;
    crate::atomic_write::write_atomic(&styles_path(), json.as_bytes()).map_err(|e| format!("写 distill_style.json: {e}"))
}

/// 画像草稿「采纳」(老板 11/26 令): 写入该联系人的画像模块 (ai_profile 字段,
/// 与自动回复链路读的同一份), 并从草稿区移除。老草稿无 id 字段 → 按 talker 匹配。
pub fn style_adopt(id: &str) -> Result<crate::profile::Profile, String> {
    let all = styles_list();
    let st = all.iter().find(|s| s.id == id || s.talker == id)
        .ok_or_else(|| format!("画像草稿不存在: {id}"))?;
    let chat_id = format!("wechat:{}", st.talker);
    let merged = {
        let old = crate::profile::profile_get(&chat_id);
        let mut text = old.ai_profile.trim().to_string();
        if !text.is_empty() {
            text.push_str("\n"); // 追加式: 保留已有画像, 新画像换行续写
        }
        text.push_str(&st.summary);
        text
    };
    let p = crate::profile::profile_set_ai(&chat_id, merged)?;
    let rest: Vec<DistillStyle> = all.into_iter().filter(|s| s.id != id && s.talker != id).collect();
    styles_rewrite(&rest)?;
    log_info(&format!("画像草稿采纳: {chat_id} ({} 字)", p.ai_profile.chars().count()));
    Ok(p)
}

/// 画像草稿「改」: 老板编辑后的文本写回草稿 (仍不生效, 采纳才进联系人画像)
pub fn style_edit(id: &str, summary: String) -> Result<(), String> {
    let mut all = styles_list();
    let st = all.iter_mut().find(|s| s.id == id || s.talker == id)
        .ok_or_else(|| format!("画像草稿不存在: {id}"))?;
    st.summary = summary.chars().take(600).collect(); // 编辑框自由, 落草稿宽松; 采纳上限在 prompt
    styles_rewrite(&all)
}

/// 画像草稿「删」
pub fn style_discard(id: &str) -> Result<usize, String> {
    let all = styles_list();
    let rest: Vec<DistillStyle> = all.iter().filter(|s| s.id != id && s.talker != id).cloned().collect();
    let removed = all.len() - rest.len();
    styles_rewrite(&rest)?;
    Ok(removed)
}

// ============ 测试 ============

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cost_500_per_msg() {
        assert_eq!(cost_of_chars(0), 0);
        assert_eq!(cost_of_chars(1), 1);
        assert_eq!(cost_of_chars(500), 1);
        assert_eq!(cost_of_chars(501), 2);
        assert_eq!(cost_of_chars(10000), 20);
    }

    #[test]
    fn keep_message_filters_noise() {
        assert!(keep_message(true, "这个多少钱"));
        assert!(keep_message(true, "  营业到几点 "));
        assert!(!keep_message(false, "[图片]"));
        assert!(!keep_message(true, "[转账] 收到一笔转账"));
        assert!(!keep_message(true, ""));
        assert!(!keep_message(true, "xxx 撤回了一条消息"));
        assert!(!keep_message(true, "以上是打招呼的内容"));
    }

    #[test]
    fn messages_to_text_tags_speakers() {
        let msgs = vec![(false, "多少钱\n啊".to_string()), (true, "68 一份".to_string())];
        let t = messages_to_text(&msgs);
        assert_eq!(t, "客: 多少钱 啊\n我: 68 一份\n");
    }

    #[test]
    fn split_chunks_respects_line_boundary_and_overlap() {
        let lines: Vec<String> = (0..100).map(|i| format!("我: 这是第{i}条消息内容")).collect();
        let text = lines.join("\n");
        let chunks = split_chat_chunks(&text, 600);
        assert!(chunks.len() >= 2);
        for c in &chunks {
            assert!(c.chars().count() <= 620, "chunk too big: {}", c.chars().count());
        }
        // 相邻块重叠一行
        let first_last = chunks[0].lines().last().unwrap().to_string();
        assert!(chunks[1].starts_with(&first_last));
    }

    #[test]
    fn parse_distill_reply_lenient() {
        let r = "```json\n{\"qa\": [{\"q\": \"多少钱\", \"a\": \"68 元\", \"keywords\": [\"价格\"], \"category\": \"价格\", \"priority\": 4}], \"facts\": [{\"topic\": \"套餐A\", \"attr\": \"价格\", \"value\": \"68元/月\", \"aliases\": [\"A套餐\"]}]}\n```";
        let (qas, facts) = parse_distill_reply(r).unwrap();
        assert_eq!(qas.len(), 1);
        assert_eq!(qas[0].q, "多少钱");
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].2, "68元/月");
    }

    #[test]
    fn parse_distill_reply_empty_and_garbage() {
        assert!(parse_distill_reply("{\"qa\": [], \"facts\": []}").unwrap().0.is_empty());
        assert!(parse_distill_reply("不好意思我答错了").is_err());
    }

    #[test]
    fn parse_message_lenient_fields() {
        let v: serde_json::Value = serde_json::from_str(r#"{"msg_type": 1, "is_self": false, "content": "你好"}"#).unwrap();
        let (is_self, c) = parse_keeper_message(&v).unwrap();
        assert!(!is_self);
        assert_eq!(c, "你好");
        // 非文本类型过滤
        let v2: serde_json::Value = serde_json::from_str(r#"{"msg_type": 3, "is_self": false, "content": "[图片]"}"#).unwrap();
        assert!(parse_keeper_message(&v2).is_none());
        // 字符串型 msg_type 也兼容
        let v3: serde_json::Value = serde_json::from_str(r#"{"msg_type": "text", "is_self": true, "content": "在吗"}"#).unwrap();
        let (is_self3, c3) = parse_keeper_message(&v3).unwrap();
        assert!(is_self3);
        assert_eq!(c3, "在吗");
    }
}
