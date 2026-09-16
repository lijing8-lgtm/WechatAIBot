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
///   10 轮 = 20 条 messages (10 user + 10 assistant), 真人回忆上 10 条微信能力内,
///   不会"刚才说的那个"指代错. 与 RAG + embedding 互补: 短期 10 轮够长 + 长期双路检索
const MAX_TURNS: usize = 10;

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
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") { continue; }
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(err) => { eprintln!("[context] read {:?} fail: {}", path.file_name(), err); continue; }
            };
            #[derive(Deserialize)]
            struct Persist { chat_id: String, messages: Vec<ChatMessage> }
            match serde_json::from_slice::<Persist>(&bytes) {
                Ok(p) if !p.chat_id.is_empty() => {
                    let mut q = VecDeque::new();
                    for m in p.messages.into_iter().take(MAX_TURNS * 2) {
                        q.push_back(m);
                    }
                    s.chats.insert(p.chat_id, q);
                }
                Ok(_) => { eprintln!("[context] {:?} empty chat_id skip", path.file_name()); }
                Err(err) => { eprintln!("[context] parse {:?} fail: {}", path.file_name(), err); }
            }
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
        for m in self.get(chat_id) {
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
