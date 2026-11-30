// 状态总线 - v5.4 (v5.3.9 基础上加老板 P5 拍板: 不暴露内部实现)
// 老板约束:
//   - 不暴露 OCR/事件驱动/校准 等术语 (核心商业机密)
//   - 校准不通知用户 (除非失败)
//   - 小窗口 (>700x500) 才提示用户拉大 (v5.9.40 放宽, 原 800x600)
// E1: status.text 关联消息内容 (chat title + 消息片段)
// E2: 节流 (同一 stage 5 秒内不重复 publish)
// MERGE-20261130 阶段2b: 事件带 target (weixin/wecom), 节流 per-target 独立计数 ——
//   双端并发监控下两条线的状态流互不吞事件; 旧 publish() 保留为个微包装 (零回归)。
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use tauri::Emitter;

use crate::target::Target;

/// 状态种类 (前端映射颜色) — 颜色, 不变
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum BotStatusKind {
    Working,  // 蓝: 进行中
    Success,  // 绿: 成功
    Warn,     // 橙: 警告/跳过
    Error,    // 红: 错误
    Idle,     // 灰: 空闲
}

/// 阶段 (老板 8/27 02:25+ 拍板: 用户友好, 不暴露内部实现)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum BotStage {
    /// 等待消息中 (Idle, 不暴露内部机制)
    Waiting,
    /// 收到消息 (Working, 不暴露"fire/peak")
    MessageReceived,
    /// AI 正在识别屏幕 (老板指定, 不用"OCR")
    ScreenReading,
    /// AI 正在思考回复 (不暴露"LLM/KB")
    AiThinking,
    /// AI 已回复
    Replied,
    /// 跳过信息
    Skipped,
    /// 发送图片
    ImageSent,
    /// 发送文件
    FileSent,
    /// 发送语音 (未来支持)
    VoiceSent,

    /// 微信窗口太小 (老板 8/27 02:21+ 拍板: 必须提示用户把窗口拉大到 ≥700x500 (v5.9.40 放宽))
    /// kind=Error, 不暴露校准/OCR/内部机制术语
    WindowTooSmall,
    /// 老板 8/28 07:12+ 拍板 F-1: 收到的语音消息正在转文字 (working, 不是 Success)
    /// 区别于 VoiceSent (已发送语音消息, Success)
    VoiceConverting,

    /// v5.9.7 (老板 9/17 "用户安装了, TSF 输入法有问题"): 拟人输入引擎未启用 → 本次发送走了
    /// 粘贴兜底 (或引擎已启用但通道异常, 那条根本没发出去)。
    ///   kind=Error, 前端据此弹"一键启用拟人输入"横幅 —— 客户不用去翻设置页找按钮。
    InputEngineOff,
}

impl BotStage {
    /// 默认颜色 (kind)
    pub fn default_kind(&self) -> BotStatusKind {
        match self {
            BotStage::Waiting => BotStatusKind::Idle,
            BotStage::MessageReceived => BotStatusKind::Working,
            BotStage::ScreenReading => BotStatusKind::Working,
            BotStage::AiThinking => BotStatusKind::Working,
            BotStage::Replied => BotStatusKind::Success,
            BotStage::Skipped => BotStatusKind::Warn,
            BotStage::ImageSent => BotStatusKind::Success,
            BotStage::FileSent => BotStatusKind::Success,
            BotStage::VoiceSent => BotStatusKind::Success,
            BotStage::WindowTooSmall => BotStatusKind::Error,
            BotStage::VoiceConverting => BotStatusKind::Working,
            BotStage::InputEngineOff => BotStatusKind::Error,
        }
    }
}

/// 状态事件 (E1: 加 chat 字段关联消息内容)
/// MERGE-20261130 阶段2b: 加 target 字段 ("weixin"/"wecom") —— 前端双列信息流按线分流;
/// 旧前端忽略未知字段, 单目标发布零影响。
#[derive(Clone, Debug, Serialize)]
pub struct BotStatusEvent {
    pub kind: BotStatusKind,
    pub stage: BotStage,
    pub chat: String,    // chat title ("李先生" / "飞虹北村") — 空 = 无上下文
    pub text: String,    // 详细文本
    pub ts: i64,         // unix timestamp (秒)
    pub target: &'static str, // 事件归属线 (Target::key)
}

/// 信息流历史 (E2: 最近 100 条, 前端可滚动查看)
const HISTORY_MAX: usize = 100;

/// 节流 (E2: 同一 stage 5 秒内不重复 publish)
const THROTTLE_MS: i64 = 5000;

/// 全局状态总线: emit 实时最新 + 缓存历史
pub struct StatusBus {
    tx: std::sync::mpsc::Sender<BotStatusEvent>,
    history: Mutex<VecDeque<BotStatusEvent>>,
    // MERGE 阶段2b: 节流 per-target 独立计数 (旧全局单槽会让个微刚发过 Waiting,
    // 企微同 stage 事件 5s 内被吞 → 双端并发下状态流缺线)。
    last_publish: Mutex<HashMap<&'static str, (BotStage, i64)>>, // (target_key → (stage, unix_ms))
}

impl StatusBus {
    pub fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<BotStatusEvent>();
        // 转发线程: 监听 rx → emit 到前端 + 入历史
        std::thread::spawn(move || {
            while let Ok(ev) = rx.recv() {
                if let Ok(guard) = crate::APP_HANDLE.lock() {
                    if let Some(app) = guard.as_ref() {
                        let _ = app.emit("bot-status", &ev);
                    }
                }
            }
        });
        Self {
            tx,
            history: Mutex::new(VecDeque::with_capacity(HISTORY_MAX)),
            last_publish: Mutex::new(HashMap::new()),
        }
    }

    /// E2: 节流发布 (个微旧入口, 全部既有调用点零改动)
    pub fn publish(&self, stage: BotStage, chat: impl Into<String>, text: impl Into<String>) {
        self.publish_for(Target::Weixin, stage, chat, text);
    }

    /// per-target 发布 (MERGE 阶段2b): 节流键 = (target, stage), 两线互不吞事件。
    pub fn publish_for(
        &self,
        target: Target,
        stage: BotStage,
        chat: impl Into<String>,
        text: impl Into<String>,
    ) {
        let chat = chat.into();
        let text = text.into();
        let now_ms = now_unix_ms();
        let tk = target.key();

        // 节流: 同线同 stage 5 秒内不重复 (避免主循环空闲时刷屏)
        {
            let mut last = self.last_publish.lock().unwrap();
            if let Some((s, t)) = last.get(tk) {
                if *s == stage && now_ms - *t < THROTTLE_MS {
                    return; // 节流跳过
                }
            }
            last.insert(tk, (stage.clone(), now_ms));
        }

        let ev = BotStatusEvent {
            kind: stage.default_kind(),
            stage,
            chat,
            text,
            ts: now_ms / 1000,
            target: tk,
        };

        // 入历史缓冲
        {
            let mut h = self.history.lock().unwrap();
            h.push_back(ev.clone());
            if h.len() > HISTORY_MAX {
                h.pop_front();
            }
        }

        // 推最新到前端
        let _ = self.tx.send(ev);
    }

    /// 拿历史 (前端 dashboard 信息流展示用)
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
    pub fn history_snapshot(&self) -> Vec<BotStatusEvent> {
        self.history.lock().unwrap().iter().cloned().collect()
    }

    /// 清空历史 (测试用)。MERGE 阶段2b: 一并清节流态 —— 节流表跨测试残留会让
    /// 后续测试的首条 publish 被误吞 (旧版全局单槽靠 stage 轮换侥幸避开)。
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
    pub fn clear_history(&self) {
        self.history.lock().unwrap().clear();
        self.last_publish.lock().unwrap().clear();
    }
}

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub static STATUS: once_cell::sync::Lazy<StatusBus> =
    once_cell::sync::Lazy::new(StatusBus::new);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_default_kind_mapping() {
        assert_eq!(BotStage::Waiting.default_kind(), BotStatusKind::Idle);
        assert_eq!(BotStage::MessageReceived.default_kind(), BotStatusKind::Working);
        assert_eq!(BotStage::ScreenReading.default_kind(), BotStatusKind::Working);
        assert_eq!(BotStage::AiThinking.default_kind(), BotStatusKind::Working);
        assert_eq!(BotStage::Replied.default_kind(), BotStatusKind::Success);
        assert_eq!(BotStage::Skipped.default_kind(), BotStatusKind::Warn);
        // 老板 8/28 07:12+ F-1: 语音转换是 working (进行中), 不是 success (已发送)
        assert_eq!(BotStage::VoiceConverting.default_kind(), BotStatusKind::Working);
    }

    #[test]
    fn status_publish_no_panic() {
        // 无 app handle 时 publish 不应 panic (转发线程拿到 None 跳过)
        STATUS.publish(BotStage::Waiting, "", "等待消息中...");
        STATUS.publish(BotStage::Replied, "李先生", "已回复: '好的'");
    }

    #[test]
    fn throttle_skips_repeated_publish() {
        // 同一 stage 5 秒内不重复 publish (E2)
        STATUS.clear_history();
        let before = STATUS.history_snapshot().len();
        STATUS.publish(BotStage::Waiting, "", "test 1");
        STATUS.publish(BotStage::Waiting, "", "test 2 (应被节流)");
        let after = STATUS.history_snapshot().len();
        assert_eq!(after - before, 1, "节流应只 publish 1 条");
    }

    #[test]
    fn throttle_is_per_target_independent() {
        // MERGE 阶段2b: 同 stage 但不同 target 的两条事件不得互相节流
        // (双端并发下企微 Waiting 不能被个微刚发的 Waiting 吞掉)。
        STATUS.clear_history();
        STATUS.publish_for(Target::Weixin, BotStage::Waiting, "", "wx");
        STATUS.publish_for(Target::WeCom, BotStage::Waiting, "", "wecom");
        let hist = STATUS.history_snapshot();
        assert_eq!(hist.len(), 2, "两条线各自独立, 都应入历史");
        assert_eq!(hist[0].target, "weixin");
        assert_eq!(hist[1].target, "wecom");
        // 同线重复才被吞
        STATUS.publish_for(Target::WeCom, BotStage::Waiting, "", "wecom-again");
        assert_eq!(STATUS.history_snapshot().len(), 2, "同线同 stage 应被节流");
    }

    #[test]
    fn history_capacity_limit() {
        STATUS.clear_history();
        // 测试超过 100 条会丢最早的。
        // 注意: publish 有 E2 节流 (同 stage 5 秒内跳过), 旧测试连发 105 条 Replied
        //   只会入历史 1 条。这里轮换其它测试不用的 stage, 相邻 publish stage 必不同
        //   → 节流不触发, 纯测容量。
        const CYCLE: [BotStage; 3] = [BotStage::ImageSent, BotStage::FileSent, BotStage::VoiceSent];
        for i in 0..105 {
            STATUS.publish(CYCLE[i % 3].clone(), format!("chat{}", i), format!("msg{}", i));
        }
        let hist = STATUS.history_snapshot();
        assert_eq!(hist.len(), HISTORY_MAX);
        assert!(hist[0].text.contains("msg5")); // msg0-msg4 应被丢
    }
}