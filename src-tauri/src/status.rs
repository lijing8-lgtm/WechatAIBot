// 状态总线 - 生产版 UI v5.2 (老板 8/24 23:16+ 拍执行)
// 对标老款 AiStatusBus: 后端流程状态 → tauri emit → 前端显示
// 状态: 连接/校准/主流程/异常 4 类, 前端只显示用户需要知道的
use serde::{Deserialize, Serialize};
use tauri::Emitter;

/// 状态种类 (前端映射颜色)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum BotStatusKind {
    /// 进行中 (蓝)
    Working,
    /// 成功 (绿)
    Success,
    /// 警告 (橙)
    Warn,
    /// 错误 (红)
    Error,
    /// 空闲 (灰)
    Idle,
}

/// 状态事件 (emit 到前端 "bot-status")
#[derive(Clone, Debug, Serialize)]
pub struct BotStatusEvent {
    pub kind: BotStatusKind,
    pub text: String,
    pub ts: i64,
}

/// 全局状态 channel (main_loop → tauri emit)
pub struct StatusBus {
    tx: std::sync::mpsc::Sender<BotStatusEvent>,
}

impl StatusBus {
    pub fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<BotStatusEvent>();
        // 转发线程: 监听 rx → 若 app handle 可用则 emit
        std::thread::spawn(move || {
            while let Ok(ev) = rx.recv() {
                if let Ok(guard) = crate::APP_HANDLE.lock() {
                    if let Some(app) = guard.as_ref() {
                        let _ = app.emit("bot-status", &ev);
                    }
                }
            }
        });
        Self { tx }
    }

    pub fn publish(&self, kind: BotStatusKind, text: impl Into<String>) {
        let ev = BotStatusEvent {
            kind,
            text: text.into(),
            ts: now_unix(),
        };
        let _ = self.tx.send(ev);
    }
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub static STATUS: once_cell::sync::Lazy<StatusBus> =
    once_cell::sync::Lazy::new(StatusBus::new);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_kind_serialize() {
        let ev = BotStatusEvent {
            kind: BotStatusKind::Success,
            text: "已回复".into(),
            ts: 123,
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert!(json.contains("Success"));
        assert!(json.contains("已回复"));
    }

    #[test]
    fn status_publish_no_panic() {
        // 无 app handle 时 publish 不应 panic (转发线程拿到 None 跳过)
        STATUS.publish(BotStatusKind::Working, "正在等待消息...");
        STATUS.publish(BotStatusKind::Error, "发送失败");
        // 无断言, 能跑过即可
    }
}
