// CRM 会话画像 - 老板 8/24 21:36+ 拍"CRM 会话画像需要"
// 竞品 WePulse 有"AI 生成画像 + 用户补充画像"双栏, 我们补上
// 数据: data/profiles/{sanitized_chat_id}.json
//   {
//     "chat_id": "wechat:李沐恬",
//     "ai_profile": "AI 自动生成的画像 (GLM-4-Flash 总结)",
//     "user_profile": "老板手动补充的画像",
//     "updated_at": 0,
//     "message_count": 0
//   }
// AI 生成时机: 每次主循环 AI 回复后异步调 LLM 总结 (不阻塞主流程)
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

const PROFILES_DIR: &str = "data/profiles";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Profile {
    pub chat_id: String,
    #[serde(default)]
    pub ai_profile: String,
    #[serde(default)]
    pub user_profile: String,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub message_count: u32,
}

static PROFILES: once_cell::sync::Lazy<RwLock<HashMap<String, Profile>>> =
    once_cell::sync::Lazy::new(|| RwLock::new(HashMap::new()));

fn profiles_dir() -> PathBuf {
    crate::screenshot::data_path(PROFILES_DIR)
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
    let mut map = HashMap::new();
    let mut count = 0;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().map(|e| e == "json").unwrap_or(false) {
                if let Ok(s) = std::fs::read_to_string(&path) {
                    if let Ok(p) = serde_json::from_str::<Profile>(&s) {
                        map.insert(p.chat_id.clone(), p);
                        count += 1;
                    }
                }
            }
        }
    }
    *PROFILES.write() = map;
    Ok(count)
}

fn profile_save(profile: &Profile) {
    let path = profile_path(&profile.chat_id);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(s) = serde_json::to_string_pretty(profile) {
        let _ = std::fs::write(path, s);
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

/// AI 自动生成画像 (异步线程, 不阻塞主流程)
/// 用最近对话上下文 (context.rs 已有 chat_id 的最近 8 轮) 让 LLM 总结客户画像
pub fn profile_generate_ai(chat_id: &str) {
    let chat_id = chat_id.to_string();
    std::thread::spawn(move || {
        // 1. 拿最近对话上下文
        let all = crate::context::CONTEXT.get(&chat_id);
        if all.is_empty() {
            return;
        }
        let history: Vec<&crate::context::ChatMessage> = all.iter().rev().take(8).collect();
        let history_text = history.iter().rev()
            .map(|m| format!("{}: {}", m.role, m.content))
            .collect::<Vec<_>>()
            .join("\n");

        // 2. LLM 总结 (限 300 字, 中文)
        let prompt = format!(
            "你是客户画像分析师。根据以下对话, 总结客户的画像 (性格/兴趣/需求/偏好), 输出 50-150 字中文, 直接输出, 不要 JSON:\n\n{}",
            history_text.chars().take(1500).collect::<String>()
        );

        let reply = match crate::ai::AI_CLIENT.ai_call(crate::ai::AiRequest {
            query: prompt,
            kb_answer: None,
            persona: "default".into(),
            chat_id: format!("profile:{}", now_unix()),
            reply_style: "concise".into(),
            ai_name: "画像".into(),
            images: vec![],
        }) {
            Ok(r) => r,
            Err(_) => return,
        };

        // 3. 写回画像
        let mut m = PROFILES.write();
        if let Some(p) = m.get_mut(&chat_id) {
            p.ai_profile = reply.chars().take(300).collect();
            p.updated_at = now_unix();
            let out = p.clone();
            drop(m);
            profile_save(&out);
        }
    });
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

    #[test]
    fn profile_path_sanitizes_chinese() {
        let p = profile_path("wechat:李沐恬");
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
            ai_profile: "a".into(),
            user_profile: "u".into(),
            updated_at: 123,
            message_count: 5,
        };
        let s = serde_json::to_string(&p).unwrap();
        let p2: Profile = serde_json::from_str(&s).unwrap();
        assert_eq!(p2.ai_profile, "a");
        assert_eq!(p2.message_count, 5);
    }
}
