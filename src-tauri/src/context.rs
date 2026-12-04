// 批 C: 上下文窗口 + disk 持久化
// 老板 8/24 P0 拍"上下文持久化", 跨重启保留 (data/context/{sha1}.json)
// 启动时遍历加载, push 后 sync 写盘, 读失败 skip + warn 不影响主流程
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

/// v5.6.3 (老板 9/7 拍板): 历史 4 轮 → 10 轮 —
///   微信聊天平均一句十几个字, 10 轮 ≈ 240 字上下文 ≈ 320 tokens, token 成本 +1.25x
///   (qwen3.7-flash ¥0.0006/条, 500 条体验套餐 +¥0.3, 几乎无感)
///   长期信息不丢:
///   - 客户画像 (profile.rs ai_profile/user_profile) 已注入 system 兜底
///   - RAG 历史相似 (history.db search_similar top5) 负责跨轮记忆
///   - embedding 语义检索 (v5.5.5-poc3 qwen3.7-text-embedding-flash) 负责跨会话命中
///   12-04 老板令「跨天记忆」(熟人生态一个月断续聊): 10→20 轮 = 40 条 messages,
///   近期细节更厚; 更早的由 memory.rs 情景记忆承担 (压缩沉淀, 永不丢)。
///   token 影响: 非寒暄轮每轮输入 +~40%, 寒暄轮有短 prompt 路由不在此列。
const MAX_TURNS: usize = 20;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,    // "user" | "assistant"
    pub content: String,
}

#[derive(Default)]
struct ContextState {
    chats: HashMap<String, VecDeque<ChatMessage>>,
}

#[derive(Clone, Default)]
pub struct ContextStore {
    state: Arc<Mutex<ContextState>>,
    data_dir: PathBuf,
}

fn context_dir() -> PathBuf {
    crate::screenshot::data_path("context")
}

fn chat_id_to_filename(chat_id: &str) -> String {
    // SHA1 hex (40 字符) 避免文件名非法字符 (: / \ 等) + 短
    let mut h = Sha1::new();
    h.update(chat_id.as_bytes());
    format!("{:x}.json", h.finalize())
}

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
fn chat_id_from_filename(_name: &str) -> Option<String> {
    // 文件名 → 原 chat_id 需要反向, 但我们直接用 filename 当 key 即可
    // (启动加载时 filename 跟原 chat_id 没关系, 内容里也没有原 ID)
    // → 我们改成在文件里存 {chat_id, messages}
    None
}

impl ContextStore {
    pub fn new() -> Self {
        let data_dir = context_dir();
        let me = Self { state: Arc::new(Mutex::new(ContextState::default())), data_dir: data_dir.clone() };
        me.load_from_disk();
        me
    }

    fn load_from_disk(&self) {
        // 启动时遍历 data/context/*.json 加载 (文件内容是 {chat_id, messages})
        if !self.data_dir.exists() {
            return;
        }
        let entries = match std::fs::read_dir(&self.data_dir) {
            Ok(e) => e,
            Err(err) => { eprintln!("[context] read_dir fail: {}", err); return; }
        };
        let mut s = self.state.lock();
        // P1-5 (12-04 双线隔离): 旧键 `wechat:{name}` 上下文归个微迁移为
        //   `wechat:weixin:{name}`。两遍法: 新格式先入 map, 旧格式仅在新键空缺时接管,
        //   接管后立即按新键重写文件并删旧文件 (文件名是 SHA1(chat_id), 必须重算)。
        #[derive(Deserialize)]
        struct Persist { chat_id: String, messages: Vec<ChatMessage> }
        let mut legacy: Vec<(String, PathBuf, VecDeque<ChatMessage>)> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") { continue; }
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(err) => { eprintln!("[context] read {:?} fail: {}", path.file_name(), err); continue; }
            };
            match serde_json::from_slice::<Persist>(&bytes) {
                Ok(p) if !p.chat_id.is_empty() => {
                    let mut q = VecDeque::new();
                    for m in p.messages.into_iter().take(MAX_TURNS * 2) {
                        q.push_back(m);
                    }
                    match crate::target::migrate_legacy_chat_id(&p.chat_id) {
                        None => { s.chats.insert(p.chat_id, q); }
                        Some(new_id) => {
                            if !s.chats.contains_key(&new_id) {
                                legacy.push((new_id, path, q));
                            } else {
                                let _ = std::fs::remove_file(&path); // 新键已有主, 旧文件是残留
                            }
                        }
                    }
                }
                Ok(_) => { eprintln!("[context] {:?} empty chat_id skip", path.file_name()); }
                Err(err) => { eprintln!("[context] parse {:?} fail: {}", path.file_name(), err); }
            }
        }
        for (new_id, old_path, q) in legacy {
            // 新格式文件可能后扫到且已入 map → 新键数据优先, 旧文件只清理不接管
            if !s.chats.contains_key(&new_id) {
                s.chats.insert(new_id.clone(), q.clone());
                self.persist(&new_id, &q);
            }
            let _ = std::fs::remove_file(&old_path);
        }
        eprintln!("[context] loaded {} chats from {:?}", s.chats.len(), self.data_dir);
    }

    fn persist(&self, chat_id: &str, q: &VecDeque<ChatMessage>) {
        if !self.data_dir.exists() {
            let _ = std::fs::create_dir_all(&self.data_dir);
        }
        let file = self.data_dir.join(chat_id_to_filename(chat_id));
        #[derive(Serialize)]
        struct Persist<'a> { chat_id: &'a str, messages: &'a VecDeque<ChatMessage> }
        let body = match serde_json::to_string(&Persist { chat_id, messages: q }) {
            Ok(s) => s,
            Err(err) => { eprintln!("[context] serialize fail: {}", err); return; }
        };
        if let Err(err) = std::fs::write(&file, body) {
            eprintln!("[context] write {:?} fail: {}", file.file_name(), err);
        }
    }

    pub fn push(&self, chat_id: &str, msg: ChatMessage) {
        // v5.9.14 (9/19 晚对面升 5.9.13 仍在复读"这图22:58…"实锤): 上下文是第四条通道 —
        //   RAG 教材/kb_suggestions/history.db 三条 5.9.13 都洗了, 唯独 CONTEXT 里挂着的
        //   旧对话每轮随 build_messages 进 prompt, LLM 照着上下文里的旧例继续现编
        //   "这图+时间戳"。入口拒收: 场景性碎片/占位话不许进上下文当"范文"。
        if crate::ai::textbook_junk_hit(&msg.content) {
            crate::runtime_log::warn(&format!(
                "[context] 拒收场景性碎片入上下文 (role={}): {}",
                msg.role,
                truncate_for_log(&msg.content)
            ));
            return;
        }
        let mut s = self.state.lock();
        let q = s.chats.entry(chat_id.to_string()).or_insert_with(VecDeque::new);
        q.push_back(msg);
        while q.len() > MAX_TURNS * 2 {
            q.pop_front();
        }
        // 复制一份出来, 释放锁, 再写盘 (避免持锁 IO)
        let snapshot: Vec<ChatMessage> = q.iter().cloned().collect();
        drop(s);
        let q2: VecDeque<ChatMessage> = snapshot.into_iter().collect();
        self.persist(chat_id, &q2);
    }

    pub fn get(&self, chat_id: &str) -> Vec<ChatMessage> {
        let s = self.state.lock();
        s.chats.get(chat_id).map(|q| q.iter().cloned().collect()).unwrap_or_default()
    }

    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
    pub fn clear(&self, chat_id: &str) {
        let mut s = self.state.lock();
        s.chats.remove(chat_id);
        let file = self.data_dir.join(chat_id_to_filename(chat_id));
        if file.exists() {
            let _ = std::fs::remove_file(&file);
        }
    }

    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    pub fn list_chats(&self) -> Vec<String> {
        let s = self.state.lock();
        s.chats.keys().cloned().collect()
    }

    /// A11-A(老板 9/2 17:15 拍板 "看图直答"): images 非空时最后一条 user 消息转
    /// OpenAI 兼容多模态 content 数组 [{type:text},{type:image_url}], 服务端 qwen3.8-flash
    /// 原生多模态自动识别 (vision.rs 同格式已跑通). images 空 = 原纯文本行为不变.
    pub fn build_messages(&self, chat_id: &str, system_prompt: &str, user_msg: &str, images: &[String]) -> Vec<serde_json::Value> {
        let mut out: Vec<serde_json::Value> = Vec::new();
        if !system_prompt.is_empty() {
            out.push(serde_json::json!({ "role": "system", "content": system_prompt }));
        }
        // v5.9.14: 出口过滤 — 入口拒收 (push) 只管新消息, 这里清存量:
        //   老版本已写进磁盘的"这图…"旧例在加载后照样会教唆 LLM, 出口再洗一遍才彻底。
        for m in self.get(chat_id) {
            if crate::ai::textbook_junk_hit(&m.content) {
                crate::runtime_log::warn(&format!(
                    "[context] 出口剔除场景性碎片 (role={}): {}",
                    m.role,
                    truncate_for_log(&m.content)
                ));
                continue;
            }
            out.push(serde_json::json!({ "role": m.role, "content": m.content }));
        }
        if images.is_empty() {
            out.push(serde_json::json!({ "role": "user", "content": user_msg }));
        } else {
            let mut content = vec![serde_json::json!({ "type": "text", "text": user_msg })];
            for b64 in images {
                content.push(serde_json::json!({
                    "type": "image_url",
                    "image_url": { "url": format!("data:image/png;base64,{}", b64) }
                }));
            }
            out.push(serde_json::json!({ "role": "user", "content": content }));
        }
        out
    }
}

pub static CONTEXT: once_cell::sync::Lazy<ContextStore> =
    once_cell::sync::Lazy::new(ContextStore::new);

/// 日志用截断 (拒收/剔除记录只留前 40 字, 防日志被长消息刷爆)
fn truncate_for_log(s: &str) -> String {
    if s.chars().count() <= 40 {
        s.to_string()
    } else {
        let head: String = s.chars().take(40).collect();
        format!("{}…", head)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_rejects_scene_junk_and_build_filters_legacy() {
        // 手工构造 (data_dir 指临时目录) — 不碰真实 context 盘上数据
        let store = ContextStore {
            state: Arc::new(Mutex::new(ContextState::default())),
            data_dir: std::env::temp_dir().join("weikeai-ctx-test-5914"),
        };
        let chat = "test-junk-chat";
        // 9/19 真机样本: 对面 AI 的场景性碎片不许入上下文
        store.push(chat, ChatMessage { role: "user".into(), content: "这图22:58是电脑版微信界面，说明软件在本地电脑正常运行没抽风。".into() });
        assert!(store.get(chat).is_empty(), "入口拒收: 垃圾不许进上下文");
        // 正常对话照常入库
        store.push(chat, ChatMessage { role: "user".into(), content: "你们这个多少钱一个月".into() });
        store.push(chat, ChatMessage { role: "assistant".into(), content: "标准版一个月 68, 年付更划算".into() });
        assert_eq!(store.get(chat).len(), 2);
        // 存量污染 (模拟老版本已写盘的旧例) 在出口被剔
        store.push(chat, ChatMessage { role: "user".into(), content: "转文字\"5\"".into() });
        // push 已拒收, 手工塞进底层状态模拟存量
        {
            let mut s = store.state.lock();
            let q = s.chats.get_mut(chat).unwrap();
            q.push_front(ChatMessage { role: "user".into(), content: "这图19:13是电脑版微信界面,".into() });
        }
        let msgs = store.build_messages(chat, "sys", "多少钱", &[]);
        let contents: Vec<String> = msgs
            .iter()
            .filter(|m| m["role"] != "system")
            .map(|m| m["content"].as_str().unwrap_or("").to_string())
            .collect();
        // 存量干净 2 条 + 当轮 user ("多少钱") = 3; 存量垃圾 ("这图19:13" / "转文字") 一条不许有
        assert_eq!(contents.len(), 3, "出口必须剔除存量垃圾, 剩干净两条+当轮: {:?}", contents);
        assert!(contents.iter().all(|c| !c.contains("这图") && !c.contains("转文字")));
    }
}
