// H22-24+ 主循环: 事件触发 → 截图 → 屏幕识别 → 白名单 → KB/AI → 发送
// 24h WechatAIBot-Rust - 老板 8/15 13:33+ 拍板白名单 (自动回复必须严格匹配)
// 老板 8/14 16:41+ 拍板"必须真实键盘动作, 否则客户端不识别" (SendInput + keybd_event)
// 批 D4 v2 (8/24 16:30+ 老板 P0 拍"撤回智谱, 改用微信内置 + OCR"):
//   整图倒序扫声波图标 → 右键 → Down+Enter → 等 2s → 重截 OCR → 用转文字结果当 query
// v5.2 (8/24 23:16+ 老板拍执行):
//   - 抽 process_once() 供 事件触发 + 立即回复 复用
//   - 全流程状态 emit (等待/识别/思考/回复/跳过/失败) 到前端
use std::sync::mpsc::Receiver;

use crate::status::{BotStage, STATUS};

// 加载声波图标模板 (从 data/templates/wechat_voice_icon.png, 30x34 PNG, 679 字节)
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
fn load_voice_icon_template() -> Option<image::GrayImage> {
    let path = crate::screenshot::data_path("templates/wechat_voice_icon.png");
    if !path.exists() {
        crate::runtime_log::warn(&format!("[loop] 声波模板不存在: {}", path.display()));
        return None;
    }
    let img = image::open(&path).ok()?.to_luma8();
    crate::runtime_log::info(&format!("[loop] 声波模板加载: {}x{}", img.width(), img.height()));
    Some(img)
}

/// 全局 ReplyPipeline 实例 (watcher 主流程 + 立即回复 共用)
/// 对标 alpha9 ReplyPipeline 单例注入
pub static PIPELINE: once_cell::sync::Lazy<parking_lot::Mutex<crate::reply_pipeline::ReplyPipeline>> =
    once_cell::sync::Lazy::new(|| {
        // 从 data/whitelist.json 加载名单 (v2.5.18 老板真跑通格式: autoReplyList: [{name, persona}])
        let wl_path = crate::screenshot::data_path("whitelist.json");
        let entries: Vec<crate::reply_pipeline::AutoReplyEntry> = if wl_path.exists() {
            crate::whitelist::wl_load(wl_path.to_string_lossy().as_ref()).ok();
            // v5.3 老板 8/25 17:45+ 拍板: 启动加载黑名单 (互斥白名单)
            let bl_path = crate::screenshot::data_path("blacklist.json");
            crate::whitelist::bl_load(bl_path.to_string_lossy().as_ref()).ok();
            // P1-7 (12-04 双线拆档): 企微线独立名单 (文件不存在 = 空档, ok() 静默)
            let wl_wc = crate::screenshot::data_path("whitelist_wecom.json");
            crate::whitelist::wl_load_for(crate::target::Target::WeCom, wl_wc.to_string_lossy().as_ref()).ok();
            let bl_wc = crate::screenshot::data_path("blacklist_wecom.json");
            // 12-06 老板令: 先把 13 个企微内置系统号并进黑名单档 (缺失/旧档补齐,
            //   用户条目保留), 再加载 —— 保证内存档从首启就带默认黑名单。
            if !bl_wc.exists() {
                match crate::whitelist::ensure_wecom_default_blacklist(bl_wc.to_string_lossy().as_ref()) {
                    Ok(true) => crate::runtime_log::warn("[whitelist] 已落企微内置系统号默认黑名单 (13 号)"),
                    Ok(false) => {}
                    Err(e) => crate::runtime_log::err(&format!("[whitelist] 企微默认黑名单落盘失败: {e}")),
                }
            }
            crate::whitelist::bl_load_for(crate::target::Target::WeCom, bl_wc.to_string_lossy().as_ref()).ok();
            // v5.3 加载统计 (持久化)
            let stats_path = crate::screenshot::data_path("stats.json");
            crate::stats::load(stats_path.to_string_lossy().as_ref()).ok();
            // P12-A/B (老板 8/30 18:59 拍板): 启动加载业务规则
            //   之前 rules 只在 App.svelte localStorage, 后端不知道, 用户配了不生效
            //   → 现在存 data/rules.json, reply_pipeline 步骤 0.6 直接读
            let rules_path = crate::screenshot::data_path("rules.json");
            if let Err(e) = crate::rules::rules_load(rules_path.to_string_lossy().as_ref()) {
                crate::runtime_log::warn(&format!("[init] rules.json 加载失败 (首次运行正常): {}", e));
            } else {
                let r = crate::rules::rules_get();
                crate::runtime_log::info(&format!(
                    "[init] rules 加载: keyword={} 条 (enabled={}), strict_whitelist={}, time_window={}~{} (enabled={})",
                    r.keyword.entries.len(), r.keyword.enabled,
                    r.strict_whitelist, r.time_window.start, r.time_window.end, r.time_window.enabled
                ));
            }
            // P2-12 (12-04 盘查修复): 企微规则档案接线 —— pipeline 的关键词/时段/strict
            //   早已按 round_target 读 RULES_WECOM, 但启动从不加载它 (文件改了内存不知道,
            //   界面也配不到它)。rules_load_for 对"文件不存在"自带出厂默认, 无需特判。
            let rules_wc = crate::screenshot::data_path("rules_wecom.json");
            if let Err(e) = crate::rules::rules_load_for(crate::target::Target::WeCom, rules_wc.to_string_lossy().as_ref()) {
                crate::runtime_log::warn(&format!("[init] rules_wecom.json 加载失败: {}", e));
            }
            // v5.3 加载我的昵称 (群聊@检测用, 从 config.json my_nickname 字段)
            let cfg_path = crate::screenshot::data_path("config.json");
            if let Ok(s) = std::fs::read_to_string(&cfg_path) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                    if let Some(n) = v.get("my_nickname").and_then(|x| x.as_str()) {
                        crate::whitelist::set_my_nickname(n.to_string());
                    }
                }
            }
            crate::whitelist::get_auto_reply_list()
                .into_iter()
                .map(|e| crate::reply_pipeline::AutoReplyEntry {
                    name: e.name,
                    persona: e.persona,
                })
                .collect()
        } else {
            Vec::new()
        };
        crate::runtime_log::info(&format!("[loop] 加载白名单 {} 条: {:?}",
            entries.len(),
            entries.iter().map(|e| (&e.name, &e.persona)).collect::<Vec<_>>()
        ));

        // SQLite 历史 (data/history.db, 对标 alpha9 data/history.db)
        // v5.8.8 (9/13 P0-2): 原为 new().unwrap_or_else(.. new(..).expect(..)) —— 内层
        //   `.expect` 在 release panic="abort" 下同样是"进程瞬间消失且无弹窗"。
        //   改走 open_resilient: 主库→备用库→临时库→退化实例, 全程零 panic。
        let history = crate::history_store::HistoryStore::open_resilient(
            crate::screenshot::data_path("history.db"),
        );

        parking_lot::Mutex::new(crate::reply_pipeline::ReplyPipeline::new(history, entries))
    });

/// v5.2.4 (老板 8/25 17:04+ 拍板): fire 排队串行
/// 老板原话: "如果老 fire 正在处理, 则必须等他处理完毕, 再进行新 fire 步骤。列队串行。不能互相影响。"
/// 之前问题: 智能监控检测线程串行消费 fire channel (mpsc for event in rx), 但立即回复按钮 (run_now)
///           独立 thread spawn 调 process_once → 跟 fire 线程并发 → race condition (鼠标乱点, 角标 race)
/// 修复: process_once 入口拿全局 PROCESS_LOCK, 老 fire 不放锁, 新 fire 阻塞等
///       fire 不被吞 (Mutex 阻塞保证一定处理), 老 fire 不被打断 (不 cancel)
pub static PROCESS_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// 完整处理一次消息 (激活微信→截图→识别→名单→KB/AI→发送)
/// 事件触发 + 立即回复按钮 都调这个
/// 返回 (chat_title, reply_text) 或 Err
/// v5.2 Phase 3 (老板 8/25 09:13+ 拍): 走 watcher + ReplyPipeline (对标 alpha9 9 步链路)
/// v5.2.4 (老板 8/25 17:04+ 拍): 加 PROCESS_LOCK 排队串行
///
/// v5.30 (老板 8/31 23:06+ 拍 A): 加 manual 参数
///   manual=true  → 立即回复按钮触发 → max_rounds=1 (只处理当前窗口 1 次)
///   manual=false → 事件触发 → max_rounds=2 (扫多个未读消息, row1 hash 退出)
///   老板原话: "我点击了一次立即回复, 为什么回了两句话" → 旧版硬编码 2 轮导致 run_now 也跑 2 轮
/// v5.9.7 (老板 9/17 "按了停止运行, 但并没有停止回答"): 标记"本轮是用户主动点的「立即回复」"。
///   watcher 的停止闸靠它区分: 监控已停时, 手动轮照发 (用户就是要这一条), 事件轮一个字都不发。
static MANUAL_ROUND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn manual_round_active() -> bool {
    MANUAL_ROUND.load(std::sync::atomic::Ordering::SeqCst)
}

struct ManualRoundGuard;
impl ManualRoundGuard {
    fn enter(manual: bool) -> Self {
        MANUAL_ROUND.store(manual, std::sync::atomic::Ordering::SeqCst);
        ManualRoundGuard
    }
}
impl Drop for ManualRoundGuard {
    fn drop(&mut self) {
        MANUAL_ROUND.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// v5.9.42 定时主动发送轮标记: 让发送链的停止闸放行定时轮。
///   老板 9/28 拍板: 用户显式建了定时任务, 监控停着也照发; 被动回复照旧被停止闸丢弃。
///   ⚠ 语义与 MANUAL_ROUND 一致 = "这一轮是用户意志", 所以停止闸的三个条件是并列豁免。
static PROACTIVE_ROUND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn proactive_round_active() -> bool {
    PROACTIVE_ROUND.load(std::sync::atomic::Ordering::SeqCst)
}

pub struct ProactiveRoundGuard;
impl ProactiveRoundGuard {
    pub fn enter() -> Self {
        PROACTIVE_ROUND.store(true, std::sync::atomic::Ordering::SeqCst);
        ProactiveRoundGuard
    }
}
impl Drop for ProactiveRoundGuard {
    fn drop(&mut self) {
        PROACTIVE_ROUND.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// 跨进程桌面键鼠/前台/剪贴板互斥锁：确保企微版与个微版同机双开时串行执行，绝不互相抢焦点或覆盖剪贴板
struct CrossProcessDesktopGuard {
    handle: windows::Win32::Foundation::HANDLE,
    acquired: bool,
}

impl CrossProcessDesktopGuard {
    fn acquire(timeout_ms: u32) -> Option<Self> {
        use windows::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
        unsafe {
            let h = match CreateMutexW(None, false, windows::core::w!("Local\\WeikeRPA.DesktopInput.Mutex")) {
                Ok(h) if !h.is_invalid() => h,
                _ => return Some(Self { handle: windows::Win32::Foundation::HANDLE::default(), acquired: false }),
            };
            let wait_res = WaitForSingleObject(h, timeout_ms);
            if wait_res == WAIT_OBJECT_0 || wait_res == WAIT_ABANDONED {
                Some(Self { handle: h, acquired: true })
            } else {
                let _ = CloseHandle(h);
                None
            }
        }
    }
}

impl Drop for CrossProcessDesktopGuard {
    fn drop(&mut self) {
        if self.acquired && !self.handle.is_invalid() {
            unsafe {
                let _ = windows::Win32::System::Threading::ReleaseMutex(self.handle);
                let _ = windows::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
}

/// 12-04 盘查 P0-1/P0-3 修复 (老板令): 锁外桌面操作统一守卫。
///   背景: 双线的"同一时刻只有一轮"前提完全押在 PROCESS_LOCK 整轮持锁上
///   (target.rs:364 明确以此为全局态安全依据)。但 send_image/send_file/
///   voice_test_send 这类界面命令此前**不拿锁直接动剪贴板+前台+按键** →
///   与另一条线在跑的轮次并发: EXPECTED_HWND 单槽被互相覆盖 → 给企微客户的
///   素材打进个微窗口 (错窗事故); 剪贴板被覆盖 → 图片变文字。
///   本守卫 = PROCESS_LOCK + RoundTargetGuard + 跨进程桌面锁 三合一 (与
///   process_once_for 同款锁序: 进程锁 → 钉线 → 跨进程锁), RAII 全路径释放。
pub struct DesktopRoundGuard {
    // ⚠ 声明序 = Drop 序 (Rust 字段按声明顺序 drop)。必须与 process_once_for 局部
    //   变量的逆序释放一致: 先放跨进程桌面锁 → 再清线归属钉 → 最后放 PROCESS_LOCK。
    //   若 _process 声明在前, 会出现"锁已放、钉还在"窗口, 另一线拿到锁后瞬间读到错钉。
    _cross: CrossProcessDesktopGuard,
    _target: crate::target::RoundTargetGuard,
    _process: parking_lot::MutexGuard<'static, ()>,
}

impl DesktopRoundGuard {
    /// 拿三合一守卫; 进程锁等待超 timeout_ms 拿不到 → None (调用方决定报错文案)。
    pub fn acquire(target: crate::target::Target, timeout_ms: u64) -> Option<Self> {
        let _process = PROCESS_LOCK.try_lock_for(std::time::Duration::from_millis(timeout_ms))?;
        let _target = crate::target::RoundTargetGuard::enter(target);
        let _cross = CrossProcessDesktopGuard::acquire(timeout_ms as u32)?;
        Some(Self { _cross, _target, _process })
    }
}

pub fn process_once(manual: bool) -> Result<(String, String), String> {
    // 个微既有入口 (lib.rs run_now 手动轮调它): 本轮归属=个微, 行为零改动。
    process_once_for(manual, crate::target::Target::Weixin)
}

/// MERGE-20261130 阶段2c: per-target 轮次入口。
/// 归属钉在 PROCESS_LOCK **拿到之后** (两线 fire 背靠背时锁外钉会互相踩),
/// RAII guard 保证任何早退路径 (锁超时/未运行/Err) 都清钉。
pub fn process_once_for(
    manual: bool,
    target: crate::target::Target,
) -> Result<(String, String), String> {
    crate::runtime_log::info(&format!(
        "[loop] process_once START (manual={}, target={}, v5.2.4 排队串行)",
        manual,
        target.key()
    ));
    // v5.9.7: 挂"手动轮"标记 —— 必须覆盖整轮 (含 watcher 发送), 退出/提前 return 都要清掉 (RAII)
    let _manual_guard = ManualRoundGuard::enter(manual);

    // v5.2.4 排队串行: 老 fire 没结束就阻塞等 (保证 fire 不被吞 + 不并发 race)
    // A45b (老板 9/5 卡死二次修复): 排队等待加 180s 上限 — 上轮线程卡死时
    //   不再永久堵死队列, 强制放弃本轮并接管 (配合 call_llm 45s 硬超时, 正常轮远小于 180s)
    let _guard = PROCESS_LOCK.try_lock_for(std::time::Duration::from_secs(180)).ok_or_else(|| {
        crate::runtime_log::err("[loop] 上轮处理 >180s 未结束 (线程卡死), 强制放弃本轮并接管队列");
        STATUS.publish_for(
            target,
            crate::status::BotStage::Skipped,
            "",
            "上一条消息处理异常, 已恢复接收新消息",
        );
        // 9/20 排障地基: 这条是**真实的消息被丢** (触发到了但没回), 必须留痕 ——
        //   旧实现只发一行事件流, 事后无法统计"因为卡死丢过几条"。
        let _ = crate::history_store::HISTORY.trace_add_for_target(
            target.key(),
            "",
            "",
            "failed",
            "上轮超过180秒未结束, 本条被放弃 (线程卡死)",
            0,
        );
        "processing_lock_stale".to_string()
    })?;
    // MERGE-20261130 阶段2c: 归属钉在锁内 (PROCESS_LOCK 整轮持锁 = 同一时刻只有一轮,
    // 锁内钉无踩踏; watcher 全链经 target::round_target() 读取), Drop 自动清钉。
    let _target_guard = crate::target::RoundTargetGuard::enter(target);
    crate::runtime_log::info("[loop] 拿到 PROCESS_LOCK, 开始排队等待跨进程桌面锁");
    let _cross_guard = CrossProcessDesktopGuard::acquire(180_000).ok_or_else(|| {
        crate::runtime_log::err("[loop] 跨进程桌面互斥锁等待 >180s 超时, 放弃本轮");
        "cross_process_lock_timeout".to_string()
    })?;
    crate::runtime_log::info("[loop] 拿到跨进程桌面锁, 开始处理");
    crate::reply_pipeline::stage_mark(1); // A45 看门狗埋点: 本轮开始

    // MERGE-20261130 阶段4-3 (企微仓 v0.2.x 风控实证搬入, per-target 化):
    //   安全验证/风控弹窗熔断 —— 企微弹出「安全验证/安全中心/设备验证/风险提示/异常登录」
    //   窗口时继续模拟操作是封号高危动作, 必须立即停轮等人处理。
    //   判据: target.rs::detect_security_prompt (EnumWindows×可见×本线进程×标题熔断词表,
    //   只读不动窗口)。个微 has_security_prompt_fuse()=false 直接短路 (无实测证据端不接,
    //   接了只会误停)。位置与 B 仓同款: 两把锁都拿到之后、任何键鼠动作之前。
    if target.has_security_prompt_fuse() {
        if let Some(sec_title) = target.detect_security_prompt() {
            crate::runtime_log::warn(&format!(
                "[loop] 检测到企业微信安全验证窗 '{}'，触发风控熔断，中止本轮操作",
                sec_title
            ));
            STATUS.publish_for(
                target,
                BotStage::Skipped,
                "",
                "检测到企业微信安全验证，已自动暂停自动操作，请先在企业微信完成验证",
            );
            return Err("企业微信安全验证熔断".to_string());
        }
    }

    // v5.4.4 (老板 8/29 14:26 反馈铁令): 微信未运行直接中止, 不发"收到消息"误导事件流
    //   覆盖 run_now (手动) + 音频触发 (事件) 两条路径的共同入口
    // v5.37 (9/9 目标模式 R2 "出错有温度"): 区分「微信没开」和「没登录只挂着扫码窗」——
    //   扫码窗同标题会被 find_wechat_main_window 找到, 旧版从此空转截二维码还显示
    //   "等待消息中" (假活)。现在明确告诉用户"扫码后自动开始"。
    // MERGE-20261130 阶段2c: 登录态按本轮归属判定 (个微锚微信窗 / 企微锚企业微信窗)。
    // 文案: 个微线逐字保留既有客户可见串 (零回归), 企微线同款句式换主语。
    let (app_word, enter_hint) = match target {
        crate::target::Target::Weixin => ("微信", "在微信窗口点「进入微信」(或手机扫码)"),
        crate::target::Target::WeCom => ("企业微信", "在企业微信窗口扫码登录"),
    };
    match crate::watcher::login_state_for(target) {
        crate::watcher::WechatLoginState::NotFound => {
            crate::runtime_log::warn(&format!("[loop] {} 未运行, 中止 process_once", app_word));
            STATUS.publish_for(target, BotStage::Skipped, "", format!("{}未运行, 无法处理", app_word));
            return Err(format!("{}未运行", app_word));
        }
        crate::watcher::WechatLoginState::ScanQr => {
            crate::runtime_log::warn(&format!("[loop] {} 停在登录窗 (未登录), 中止 process_once", app_word));
            // v5.9.16 (9/20 微信卡登录窗一整天): 新版微信记住账号后点「进入微信」即可,
            //   未必要扫码 —— 文案两种路径都给出, 别再让老板满屏幕找二维码。
            STATUS.publish_for(
                target,
                BotStage::Skipped,
                "",
                format!("{}还没登录: {} 登录后就会自动开始回复", app_word, enter_hint),
            );
            return Err(format!("{}未登录(登录窗)", app_word));
        }
        crate::watcher::WechatLoginState::LoggedIn(_) => {}
    }

    // 老板 8/28 07:12+ 拍板: 文案细化 (chat 还没拿到, 留空; watcher 内部已发带 chat 的 Skipped, 这里只是兜底)
    STATUS.publish_for(target, BotStage::MessageReceived, "", "收到消息, 正在处理...");
    // v5.8.4 (老板 9/12 "锁的问题一并解决"): 这里**不再**持有 PIPELINE。
    //   旧写法: process_once 开头 try_lock_for(PIPELINE) 一直攥到整轮结束 → 那把锁被
    //   截图/OCR/AI/发送 + 键鼠空闲闸(最长3分钟)占着, 保存设置的人被整轮挡住 = 界面卡死。
    //   现在管线锁下沉到 watcher 步骤7 现场 (真正用它的唯一一处)。
    //   轮次串行性由上面的 PROCESS_LOCK 保证 (老板 8/25 拍板"列队串行"就是它)。
    // v5.30: manual=true → 1 轮 (避免回两句话), manual=false → 2 轮 (扫多未读)
    let max_rounds = if manual { 1 } else { 2 };
    let result = crate::watcher::handle_new_message(max_rounds);
    match &result {
        Ok((chat, reply)) => {
            // v5.38.3 (老板 9/9 拍板): Replied 守护 — watcher 返回 Ok 即代表
            //   步骤 9 文字气泡 OK + 步骤 9.5 素材 OK (或 media_refs 为空/末闸拦截,
            //   这些不算失败) + 步骤 9.6 定位卡片 (失败静默降级不算失败)
            //   步骤 9.5 真实发送失败已在 watcher 内 return Err, 不会到这里
            // 老板 9/9 P0 反馈根因: 旧版只看 process_one_round Ok 就 publish Replied,
            //   实际素材 (CF_HDROP/CF_BITMAP) 在步骤 9.5 静默吞掉 → 用户看到 Replied 但啥都没发
            //   现在 watcher 步骤 9.5 send fail 必须 return Err, 这里看到的 Ok 就是真发完了
            STATUS.publish_for(target, BotStage::Replied, chat.clone(), format!("\"{}\"", reply));
            crate::runtime_log::info(&format!("[loop] 已回复 chat={} reply={}", chat, reply));
            // 9/20 排障地基: 成功轮也落一行轨迹 (与失败行同表, 用来对账"客户说没回"时到底哪边对)
            let _ = crate::history_store::HISTORY.trace_add_for_target(
                target.key(),
                chat,
                reply,
                "ok",
                "已回复",
                0,
            );
        }
        Err(e) => {
            // watcher 内部已经发了带 chat 的 Skipped, 这里只兜底 (5 秒节流避免重复刷屏)
            // 仅当 chat 信息没拿到时这条才出现在事件流
            STATUS.publish_for(target, BotStage::Skipped, "", humanize_skip_err(&e));
            crate::runtime_log::warn(&format!("[loop] 处理结束(跳过或失败): {}", e));
            // 9/20 排障地基: 未回复的原因落库 —— 旧实现只写了内存事件流 (重启即无),
            //   "客户说没回"时无据可查。终审 9/22: 落库存人话 (原始串上面 runtime.log 已留;
            //   此前直接落库会把 processing_lock_stale 这类内部代号渲染进「最近处理记录」,
            //   界面还引导客户截图外传)。
            // 12-02 第三轮: 分类提成纯函数 classify_round_outcome (单测钉死, 见 tests)
            let outcome = classify_round_outcome(&e);
            // v5.9.33 (真机 09:17 三行空 chat 实锤): 失败轮也要能查出"是谁被拦了"。
            //   旧写法无条件传 ("", "") —— 09:17 那三次"会话已切走"在排障表里 chat/preview 全空,
            //   「最近处理记录」看不出对象 (排障地基在这条路径上有洞)。
            //   现在从 watcher 记下的本轮现场取; 本轮没识别出会话时仍为空 (如实, 不编)。
            let (t_chat, t_prev) = crate::watcher::round_context_snapshot().unwrap_or_default();
            let _ = crate::history_store::HISTORY.trace_add_for_target(
                target.key(),
                &t_chat,
                &t_prev,
                outcome,
                &humanize_skip_err(&e),
                0,
            );
        }
    }
    crate::runtime_log::info("[loop] 释放 PROCESS_LOCK");
    result
}

/// 9/20 老板拍板(排障地基): 看门狗自愈前的"卡死现场快照"。
///   背景事故模式: 420s 卡死 → 拉起新进程 → 本进程 exit(70) → 新进程轮转 runtime.log。
///   旧实现只留一行 err, 卡死那轮"停在哪个阶段/最后一条状态/卡了多久"全丢。
///   这里把可查信息追加进 data/watchdog_snapshot.log (不随启动轮转, 保留历史便于看复发频率)。
///   纯文件写入, 失败只记 WARN (自愈动作本身绝不能因此被拖住)。
fn dump_watchdog_snapshot(stage_code: u64, age_ms: i64) {
    let path = crate::screenshot::data_path("watchdog_snapshot.log");
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    let recent: Vec<String> = crate::status::STATUS
        .history_snapshot()
        .iter()
        .rev()
        .take(12)
        .map(|ev| format!("    {} [{:?}] chat={} {}", ev.ts, ev.kind, ev.chat, ev.text))
        .collect();
    let body = format!(
        "========== 卡死现场 {} ==========\n\
         阶段={} ({}) 无推进时长={:.0}s\n\
         最近状态流 (新→旧, 最多 12 条):\n{}\n",
        now,
        stage_code,
        crate::reply_pipeline::stage_name(stage_code),
        age_ms as f64 / 1000.0,
        if recent.is_empty() { "    (无)".to_string() } else { recent.join("\n") }
    );
    if let Err(e) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut f| std::io::Write::write_all(&mut f, body.as_bytes()))
    {
        crate::runtime_log::warn(&format!("[watchdog] 现场快照写入失败: {}", e));
    } else {
        crate::runtime_log::warn(&format!("[watchdog] 卡死现场已落盘: {}", path.display()));
    }
}

/// 12-02 第三轮 (老板报「只显示失败、按钮点不了」根因): 失败轮落库时的 outcome 分类 (纯函数, 可单测)。
///   旧版只认「停/跳过/未运行/未登录/切走」五个关键词, 漏了两类**本质是跳过**的串:
///   ① watcher 内部规则跳过 (新面孔/白名单/黑名单/冷却/去重) → "规则: ..." 前缀;
///   ② 窗口被最小化/收托盘时步骤2 中止 → "{}窗口不可用" (等用户恢复窗口, 非真失败)。
///   这两类被误判成 failed 后, 前端 feedSkipKind 要求 outcome==="skipped" 才渲染
///   「让它自动回」按钮 → 按钮消失 + 标签显示「失败」盖住真实原因 (DB 行 421-426 实锤)。
fn classify_round_outcome(e: &str) -> &'static str {
    if e.contains("停")
        || e.contains("跳过")
        || e.contains("未运行")
        || e.contains("未登录")
        || e.contains("切走")
        || e.contains("规则")
        || e.contains("窗口不可用")
        || e.contains("无法激活到前台")
        || e.contains("最小化")
        || e.contains("托盘")
    {
        "skipped"
    } else {
        "failed"
    }
}

/// v5.37 (9/9 目标模式 "出错有温度"): 事件流兜底文案人话化 —
///   旧版把内部错误串原样端给用户 ("跳过: 步骤9 重试前激活失败: 鼠标操作失败",
///   9/9 凌晨锁屏/虚拟鼠标脱离时实测刷屏)。
///   按错误类别映射成用户能懂+知道下一步的人话; 未识别的保持原文兜底。
fn humanize_skip_err(e: &str) -> String {
    // 激活/点击类失败: 锁屏、无鼠标、任务栏找不到图标都落在这类
    //   R9 历史回放发现: watcher 把底层操作失败包装成 "微信窗口无法激活"
    //   (事件流最常见的错, 按人话关键词统一映射, 绝不把内部术语端给用户)
    // 12-02 第三轮 (老板报「企微没最小化、只是被别的软件挡住, 也提示回复不了让我点击」):
    //   旧版把 NoFocus (窗口明明可见、只是在别的软件后面, 两段激活阶梯没抢到前台) 和真最小化/托盘
    //   统统塞进 "电脑暂时操作不了目标窗口 (可能锁屏或窗口暂时不可用)" → 老板窗口在眼前却被告知
    //   "操作不了/窗口不可用", 以为软件冤枉他最小化了。拆成两句各说各话:
    //   ① 抢前台失败 (遮挡) → 只说"被其他软件挡住", 绝不提锁屏/最小化;
    //   ② 窗口真没了 (IsIconic/收托盘) → 才说"最小化或收进托盘"。
    if e.contains("无法激活到前台") {
        let label = if e.contains("企业微信") { "企业微信" } else { "微信" };
        return format!(
            "{label}窗口被其他软件挡住了, 自动切到最前面没成功, 这条先跳过 —— 手动点一下{label}窗口到最前, 下一条会自动回复"
        );
    }
    if e.contains("窗口不可用") {
        let label = if e.contains("企业微信") { "企业微信" } else { "微信" };
        return format!(
            "{label}窗口被最小化或收进托盘了, 请点开窗口 (可以放在其他软件后面, 但别点 × 收进托盘), 之后新消息会自动继续回复"
        );
    }
    if e.contains("激活失败") || e.contains("窗口无法激活") || e.contains("窗口句柄已失效") {
        return "电脑暂时操作不了目标窗口 (可能锁屏或窗口暂时不可用), 恢复后新消息会自动继续回复".to_string();
    }
    // 阶段一-5: 必须先匹配企业微信, 否则 "企业微信未运行" 会掉进"微信未运行"分支,
    //   给用户看到错主语 (C8: 客户可见文案必须准确且全中文)。
    if e.contains("企业微信未运行") {
        return "企业微信没在运行, 打开企业微信并登录后会自动继续".to_string();
    }
    if e.contains("企业微信未登录") {
        return "企业微信还没登录: 用手机扫码登录后就会自动开始回复".to_string();
    }
    if e.contains("微信未运行") {
        return "微信没在运行, 打开微信并登录后会自动继续".to_string();
    }
    if e.contains("微信未登录") {
        return "微信还没登录: 用手机扫码登录后就会自动开始回复".to_string();
    }
    // v5.38.1 (老板 9/9 拍板): 四条异常路径全覆盖 — 断网 / 额度耗尽 / 云端限流
    //   顺序: 必须先判特征最具体的 (429 / quota_exhausted), 否则会被前面"ai send"等
    //   通用关键词误判为"网络问题"。这是单测 test_cloud_throttle_humanized 实测发现。
    // 12-02 (老板两令): 旧文案"本周回复次数已用完, 下周一自动恢复"两处都错 ——
    //   ①周额度已取消 (月卡一次性全额释放), 没有"本周/下周"概念;
    //   ②额度用完不再降级、也不会自动恢复, 须充值/升级 (或等次月额度刷新)。
    //   日防刷 (quota_daily) 先判: 它才是"明天自动恢复"。
    // 12-05 (老板令修「额度误判」P0): 判定顺序重排 + 关键词收窄。
    //   事故: 12-05 08:15 死循环剔除串里拼了 AI 回复正文, 正文含「额度用完…买加油包」,
    //   被宽泛中文词判定误报成「本月额度已用完」写进 msg_trace, 而云端账本当时
    //   20000/163 完全充足。根因两条: ①错误串带正文 (已在 watcher.rs 三处拔除, 第一道防线);
    //   ②关键词型分支排在判定代号之前 (本处修, 第二道防线)。
    //   原则: **判定代号** (软件自己写的结构化标志, 正文冒充不了) 必须排在
    //   额度/限流/网络这三个"关键词型"分支之前 —— "额度/429/timeout"客户消息里随时出现。
    if e.contains("死循环剔除") || e.contains("回环剔除") || e.contains("回声闸") || e.contains("单飞闸")
        || e.contains("刚回复过") || e.contains("重复发送") {
        return "相同内容刚回复过, 已自动去重".to_string();
    }
    // 额度: 只认结构化代号 (删掉 contains("额度")&&("用完"/"耗尽"…) 这类会命中正文的宽泛词)。
    //   真实来源已核实: 云端 quota.js:425/433 拒单 reason → server.js:1371/1878 →
    //   ai.rs:679 note_cloud_reject → Err("quota_exhausted: {code}")。
    //   日防刷 (quota_daily) 先判: 它才是"明天自动恢复"。
    if e.contains("quota_daily") {
        return "今日回复已达上限, 明天自动恢复".to_string();
    }
    if e.contains("quota_exhausted") || e.contains("quota_monthly") {
        return "本月额度已用完, 已停止自动回复 — 买加油包或升级套餐后立即恢复, 否则次月额度刷新后自动继续".to_string();
    }
    // 限流: 必须排在网络分支**之前** —— 真实限流串 "ai send: 429 Too Many Requests"
    //   同时含 "ai send" 与 "429", 顺序反了会被网络分支吃掉 (旧代码即靠此顺序)。
    //   裸 "429" 保留 (真实限流串靠它), 但已排到判定代号之后, 正文劫持路径已关闭。
    if e.contains("429") || e.contains("rate limit") || e.contains("throttle") {
        return "云端暂时有点忙 (限流保护), 等几秒会自己恢复".to_string();
    }
    // 网络: 只认 ai.rs:643/645 的固定前缀 (删掉裸 "connect"/"timeout", 正文常含这俩词)。
    if e.contains("ai send") || e.contains("ai read") {
        return "网络有点问题 (可能断网/慢), 这条没回出去, 网络恢复后下一条会自动重试".to_string();
    }
    // ── v5.9.8 (老板 9/18 令: 事件流提示禁英文/禁内部话术) 收口 ──
    // 内部防线的**代号**先翻成人话 (它们的错误串是中文+英文代号混排, 必须在英文兜底之前判)
    // 12-05: 「死循环剔除/回环剔除/回声闸/单飞闸/刚回复过/重复发送」已上移到额度/限流/网络
    //   分支之前 (判定代号优先, 防正文劫持), 此处不再重复判。
    if e.contains("已停止运行") {
        return "已停止运行, 本条未发送".to_string();
    }
    if e.contains("回复内容为空") {
        return "这次没能生成合适的回复, 已跳过".to_string();
    }
    if e.contains("输入通道异常") || e.contains("拟人输入") {
        return "打字引擎暂时不可用, 这条没能发出。请到「设置 → 拟人输入引擎」点一次「启用」".to_string();
    }
    if e.contains("上一条消息处理异常") || e.contains("processing_lock_stale") {
        return "上一条消息处理异常, 已恢复接收新消息".to_string();
    }
    // 12-02 第三轮: watcher 的规则跳过串 ("规则: 新面孔 — 点下方…" / "规则: 在黑名单…") 后半段
    //   本来就是给小白写好的成品文案, 只需摘掉内部前缀, 不再叠一层 "跳过: 规则: " (客户看不懂"规则")。
    if let Some(rest) = e.strip_prefix("规则: ") {
        return rest.to_string();
    }
    // 最后防线: 只要错误串里带英文字母 = 内部细节 (函数名/错误码/字段名), 绝不原样端给客户;
    // 细节已在运行日志里, 界面上只给人话。纯中文的原因 (如"在黑名单, 跳过") 保留原样。
    if e.chars().any(|c| c.is_ascii_alphabetic()) {
        return "这条消息暂时没能回复, 软件会自动继续处理后续消息".to_string();
    }
    format!("跳过: {}", e)
}

// 主循环线程: 收到事件触发后处理
// v5.4.4 (老板 8/29 20:26 铁令): 每条消息都要回复, 不得节流
//   串行排队由 process_once 内部的 PROCESS_LOCK 保证 (上一轮没处理完就阻塞等)
/// 阶段二-3: 双端公平调度 (纯函数, 可单测)。
/// 上一轮服务 A 线后, 下一轮**优先** B 线 (即使 A 还有积压); 只有 B 空了才回头取 A。
/// 两端都空返回 None。单端运行时行为与旧版逐条 FIFO 完全一致 (零回归)。
fn pick_round_robin_target(
    pending: &std::collections::HashMap<
        crate::target::Target,
        std::collections::VecDeque<crate::event_trigger::TriggerEvent>,
    >,
    last_served: Option<crate::target::Target>,
) -> Option<crate::target::Target> {
    let preferred = match last_served {
        Some(crate::target::Target::Weixin) => crate::target::Target::WeCom,
        Some(crate::target::Target::WeCom) => crate::target::Target::Weixin,
        None => {
            // 首次无历史: 固定先个微 (单端发布零回归; 不用 HashMap 迭代顺序)
            if pending.get(&crate::target::Target::Weixin).is_some_and(|q| !q.is_empty()) {
                return Some(crate::target::Target::Weixin);
            }
            return pending.get(&crate::target::Target::WeCom).is_some_and(|q| !q.is_empty())
                .then_some(crate::target::Target::WeCom);
        }
    };
    if pending.get(&preferred).is_some_and(|q| !q.is_empty()) {
        return Some(preferred);
    }
    let fallback = match preferred {
        crate::target::Target::Weixin => crate::target::Target::WeCom,
        crate::target::Target::WeCom => crate::target::Target::Weixin,
    };
    pending.get(&fallback).is_some_and(|q| !q.is_empty()).then_some(fallback)
}

pub fn start_loop(rx: Receiver<crate::event_trigger::TriggerEvent>) {
    std::thread::spawn(move || {
        crate::runtime_log::info("[loop] 主循环启动: 智能监控");
        // A45 (老板 9/5 "卡在AI正在思考回复"): 看门狗巡检线程
        //   process 各段写 stage 原子戳, 这里每 30s 检查: 超 120s 无推进 → ERROR
        //   (release 可见, 修复前卡死无任何日志只能瞎猜) + 前端提示。报警 5 分钟一次防刷屏。
        std::thread::spawn(|| {
            let mut last_alert_ms: i64 = 0;
            loop {
                std::thread::sleep(std::time::Duration::from_secs(30));
                let (code, tick) = crate::reply_pipeline::stage_snapshot();
                if code == 0 || tick <= 0 { continue; }
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let age = now_ms - tick;
                if age < 120_000 || now_ms - last_alert_ms < 300_000 { continue; }
                last_alert_ms = now_ms;
                crate::runtime_log::err(&format!(
                    "[watchdog] 本轮处理已 {}s 无推进, 阶段{} ({}) — 疑似卡死",
                    age / 1000, code, crate::reply_pipeline::stage_name(code)
                ));
                STATUS.publish(
                    crate::status::BotStage::Skipped,
                    "",
                    "本轮消息处理耗时异常, 正在等待恢复",
                );
                // v5.5.3 (老板 9/5 "一直显示AI正在思考" 三修): 看门狗升级为自愈 —
                //   实测 (D:\WechatAIBot-Rust 全新装 12:55): process-once 卡死在无限等 (cdb 栈铁证
                //   WaitOnAddress timeout=-2), wedged 线程持有锁永不释放, 180s 接管救不回
                //   (13:02/13:03 连续两轮同样卡死)。420s (二次报警) 仍无推进 = 进程级卡死 →
                //   自愈: 2s 后拉起新进程, 本进程退出。新进程拿到干净锁状态, 后续消息照常回复
                //   (老板铁令: 100% 必回, 不允许永久"AI正在思考")。
                //   限速: 10 分钟窗口最多自愈 3 次, 超限只报警 (防意外死循环)。
                //   代价: 卡死那一条消息丢回复 + 重启 ~10s; 对比无限卡死 (所有后续消息全丢), 可接受。
                if age >= 420_000 {
                    let marker = crate::screenshot::data_path("watchdog_restarts.log");
                    let now_s = now_ms / 1000;
                    let mut recent: Vec<i64> = std::fs::read_to_string(&marker)
                        .map(|s| {
                            s.lines()
                                .filter_map(|l| l.trim().parse::<i64>().ok())
                                .collect()
                        })
                        .unwrap_or_default();
                    recent.retain(|t| now_s - *t < 600);
                    if recent.len() < 3 {
                        recent.push(now_s);
                        let _ = std::fs::write(
                            &marker,
                            recent
                                .iter()
                                .map(|t| t.to_string())
                                .collect::<Vec<_>>()
                                .join("\n"),
                        );
                        crate::runtime_log::err("[watchdog] 卡死未自恢复, 自愈: 2s 后拉起新进程接管, 本进程退出");
                        // 9/20 老板拍板(排障地基): 自愈前先把"卡死现场"落盘 —— 旧实现只记一行 err
                        //   就 exit(70), 而新进程启动会轮转 runtime.log (旧日志变 .prev.log 只留 1 份),
                        //   连续自愈两次现场即丢。这里把可查的最后状态写进独立文件, 重启不清、只追加。
                        dump_watchdog_snapshot(code, age);
                        if let Ok(exe) = std::env::current_exe() {
                            // 单实例插件要求旧进程先退出新进程才存活 → 经 cmd 延迟 ping 3s 拉起 (timeout 无控制台会立即报错, 15:01 实战踩坑)
                            // (CREATE_NO_WINDOW 0x08000000, 不闪黑框)
                            let script = format!(
                                "ping -n 4 127.0.0.1 >nul & start \"\" \"{}\"",
                                exe.to_string_lossy()
                            );
                            use std::os::windows::process::CommandExt;
                            let _ = std::process::Command::new("cmd")
                                .args(["/C", &script])
                                .creation_flags(0x0800_0000)
                                .spawn();
                            // 给日志/状态落盘时间
                            std::thread::sleep(std::time::Duration::from_millis(1500));
                            std::process::exit(70);
                        }
                    } else {
                        crate::runtime_log::err("[watchdog] 10 分钟内自愈已达 3 次上限, 不再自动重启 (请检查环境)");
                    }
                }
            }
        });
        // 老板 8/27 02:21+ 拍板: 不暴露内部机制 (核心商业机密)
        STATUS.publish(BotStage::Waiting, "", "等待消息中...");
        // 阶段二-3: 双端公平调度 — 每端独立队列, 上轮服务 A 后下轮优先 B,
        // 防一端连续来消息把另一端饿死。执行仍串行 (PROCESS_LOCK + 单 process-once 线程)。
        let mut pending: std::collections::HashMap<
            crate::target::Target,
            std::collections::VecDeque<crate::event_trigger::TriggerEvent>,
        > = std::collections::HashMap::new();
        let mut last_served: Option<crate::target::Target> = None;
        // 12-04 盘查 P0-2 修复 (老板令): fire 事件 pid → 线归属。
        //   旧版认不出就 unwrap_or(Weixin) → 企微进程短暂不可读 (刚重启/OpenProcess 被拒)
        //   时, 企微触发被路由去跑**个微轮** = 企微客户漏回 + 个微凭空回一条 (错窗)。
        //   新判据: for_pid 认出 → 用它; 认不出但只有一条线开着 → 归那条线 (单线零回归);
        //   双线都开还认不出 → 丢弃该 fire 并 trace 留痕 (宁漏一条, 不发错窗)。
        let classify_fire = |pid: i32| -> Option<crate::target::Target> {
            if let Some(t) = crate::target::Target::for_pid(pid as u32) {
                return Some(t);
            }
            let active = crate::core_trigger::active_lines();
            if active.len() == 1 {
                crate::runtime_log::warn(&format!(
                    "[loop] fire pid={} 进程不可读, 仅一条线开启 → 归 {}",
                    pid, active[0].key()
                ));
                return Some(active[0]);
            }
            crate::runtime_log::warn(&format!(
                "[loop] fire pid={} 无法归属且双线在开 → 丢弃 (12-04 P0-2: 宁漏不串窗)。留痕只进日志: 事件无真实线归属, 写 msg_trace 会污染前端按线分组",
                pid
            ));
            None
        };
        loop {
            let has_work = pending.values().any(|q| !q.is_empty());
            if !has_work {
                match rx.recv() {
                    Ok(event) => {
                        if event.kind != "fire" {
                            crate::runtime_log::debug(&format!("[loop] 收到非 fire 事件: kind={}", event.kind));
                            continue;
                        }
                        let Some(t) = classify_fire(event.pid) else { continue };
                        pending.entry(t).or_default().push_back(event);
                    }
                    Err(_) => break,
                }
            } else {
                // 有待办时非阻塞尽量攒批, 让轮转选择看到两端真实积压
                while let Ok(event) = rx.try_recv() {
                    if event.kind != "fire" {
                        continue;
                    }
                    let Some(t) = classify_fire(event.pid) else { continue };
                    pending.entry(t).or_default().push_back(event);
                }
            }
            let Some(round_t) = pick_round_robin_target(&pending, last_served) else {
                continue;
            };
            let Some(event) = pending.get_mut(&round_t).and_then(|q| q.pop_front()) else {
                continue;
            };
            last_served = Some(round_t);
            // ⚠ 只分类不钉全局: 归属必须发生在 PROCESS_LOCK 拿到之后 (process_once 内部)。
            // 老板 8/27 02:21+ 拍板: 不暴露内部细节
            crate::runtime_log::info("[loop] 收到消息, 进入 pipeline (串行排队)");

            // A45b (老板 9/5 卡死二次修复): 本轮处理放隔离线程 + 180s 等待上限 —
            //   线程卡死时主循环线程不再陪葬, 到点放弃并继续接收新消息
            let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<(String, String), String>>();
            std::thread::Builder::new()
                .name("process-once".into())
                .spawn(move || {
                    let r = process_once_for(false, round_t);
                    let _ = done_tx.send(r);
                })
                .ok();
            match done_rx.recv_timeout(std::time::Duration::from_secs(180)) {
                Ok(r) => {
                    if let Err(e) = r {
                        crate::runtime_log::warn(&format!("[loop] 处理结束(跳过或失败): {}", e));
                    }
                }
                Err(_) => {
                    crate::runtime_log::err("[loop] 本轮处理 >180s 无结果 (线程卡死), 放弃等待并继续接收新消息");
                    STATUS.publish_for(
                        round_t,
                        BotStage::Skipped,
                        "",
                        "消息处理超时, 已恢复接收新消息",
                    );
                    // 9/20 排障地基: 超时丢弃也要留痕 (与锁超时同款)
                    let _ = crate::history_store::HISTORY.trace_add_for_target(
                        round_t.key(),
                        "",
                        "",
                        "failed",
                        "本轮处理超过180秒未返回结果, 已放弃等待",
                        180_000,
                    );
                }
            }
            // E2: Waiting 同一 stage 5 秒内不重复 publish
            STATUS.publish(BotStage::Waiting, "", "等待消息中...");
        }
        crate::runtime_log::info("[loop] 主循环退出");
        STATUS.publish(BotStage::Waiting, "", "已停止运行");
    });
}

#[cfg(test)]
mod humanize_tests {
    use super::{classify_round_outcome, humanize_skip_err};

    #[test]
    fn test_cursor_failures_map_to_human_text() {
        let e = "步骤9 重试前激活失败: 窗口暂时不可用";
        let out = humanize_skip_err(e);
        assert!(out.contains("锁屏"), "应提示锁屏可能: {}", out);
        assert!(out.contains("自动继续"), "应说明会自动恢复: {}", out);
        assert!(!out.contains("失败:"), "不得泄露内部术语: {}", out);
    }

    #[test]
    fn test_unknown_err_keeps_original() {
        assert_eq!(humanize_skip_err("某个未知错误"), "跳过: 某个未知错误");
    }

    /// 阶段一-5: 企业微信错误串不能被"微信"分支吃掉 (双端错主语事故)。
    #[test]
    fn test_wecom_not_running_uses_wecom_wording() {
        let out = humanize_skip_err("企业微信未运行");
        assert!(out.contains("企业微信"), "必须保留企业微信主语: {}", out);
        assert!(!out.contains("打开微信并登录"), "不得错主语: {}", out);
        let out2 = humanize_skip_err("企业微信未登录");
        assert!(out2.contains("企业微信还没登录"), "{}", out2);
        // 个微仍然正常命中原分支
        assert!(humanize_skip_err("微信未运行").contains("微信没在运行"));
    }

    // ── v5.9.8 (老板 9/18 令: 事件流禁英文/禁内部话术) ──

    #[test]
    fn test_english_error_never_leaks() {
        // 带英文字母的未知错误 = 内部细节, 绝不原样透出
        let out = humanize_skip_err("peer_latest matches last LLM reply (死循环剔除)");
        assert!(!out.contains("peer_latest"), "不得泄露英文字段名: {}", out);
        assert!(!out.contains("LLM"), "不得泄露 LLM: {}", out);
        assert!(out.contains("已自动去重"), "内部防线应翻译成人话: {}", out);

        let out2 = humanize_skip_err("GetWindowRect: 操作完成");
        assert!(!out2.contains("GetWindowRect"), "不得泄露函数名: {}", out2);
        assert!(out2.contains("暂时没能回复"), "应给通用人话: {}", out2);

        let out3 = humanize_skip_err("processing_lock_stale");
        assert!(out3.contains("已恢复接收新消息"), "锁接管应有人话: {}", out3);
    }

    #[test]
    fn test_stop_and_engine_branches() {
        assert_eq!(humanize_skip_err("已停止运行, 本条未发送"), "已停止运行, 本条未发送");
        let out = humanize_skip_err("输入通道异常, 本条未发出");
        assert!(out.contains("拟人输入引擎"), "应引导启用: {}", out);
    }

    // v5.38.1 (老板 9/9 拍板): 四条异常路径全覆盖 — 断网/额度耗尽/云端限流
    //   错误码来源: ai.rs send_once() 返 "ai send: ..." / "ai read: ..." (断网/超时)
    //              limits.rs 返 "quota_exhausted" / "周额度上限 ..." (额度耗尽)
    //              ECS 429 / dashscope 限流 返 "429 ..." (云端限流)
    //   验证: humanize 必须把人话提示返出来 + 不泄露原始 error code

    #[test]
    fn test_network_failure_humanized() {
        // 断网/超时 路径
        for raw in [
            "ai send: error sending request: connection refused",
            "ai send: 操作超时 connect timeout",
            "ai read: 连接已重置",
        ] {
            let out = humanize_skip_err(raw);
            assert!(out.contains("网络"), "应提示网络问题: {} -> {}", raw, out);
            assert!(out.contains("自动重试") || out.contains("自动继续"), "应说明会恢复: {}", out);
            assert!(!out.contains("ai send"), "不得泄露内部术语: {}", out);
            assert!(!out.contains("connect"), "不得泄露 connect: {}", out);
        }
    }

    #[test]
    fn test_quota_exhausted_humanized() {
        // 额度耗尽 路径 (云端 quota_exhausted 错误码)
        // 12-02 (老板两令): 周额度已取消 + 用完即停 → 文案不得再写"下周自动恢复",
        // 必须给出可行动出路 (加油包/升级/次月刷新)。
        // 12-05 收窄: 只认结构化代号 (云端真实来源 quota.js:425/433 + ai.rs:679)。
        //   旧用例里的 "本月额度已用尽" / "额度已用完, 无法生成回复" 已全仓 grep 确认
        //   **生产代码零产生** (仅单测虚构), 且正是它们的宽泛中文词引爆了 12-05 的额度误判,
        //   故移出本用例、改由 test_reason_body_never_hijacks_classification 钉死"不得误判"。
        for raw in [
            "quota_exhausted",
            "quota_monthly",
            "quota_exhausted: quota_monthly",
        ] {
            let out = humanize_skip_err(raw);
            assert!(out.contains("已用完"), "应说明额度已用完: {} -> {}", raw, out);
            assert!(
                out.contains("加油包") || out.contains("升级") || out.contains("次月"),
                "应给可行动出路: {} -> {}",
                raw,
                out
            );
            assert!(!out.contains("下周"), "周额度已取消, 不得再承诺下周恢复: {} -> {}", raw, out);
            assert!(!out.contains("quota_exhausted"), "不得泄露内部术语: {}", out);
            assert!(!out.contains("quota_monthly"), "不得泄露内部术语: {}", out);
        }
        // 日防刷是另一码事: 明天自动恢复 (仍成立)
        let d = humanize_skip_err("quota_daily");
        assert!(d.contains("今日") && d.contains("明天"), "日上限应说明明天恢复: {}", d);
    }

    /// 12-05 (老板令修「额度误判」P0) 防复发: 错误串里带的**正文**绝不能劫持归类。
    ///   事故现场: 死循环剔除串拼了 AI 上次回复正文, 正文含「额度用完…买加油包」,
    ///   宽泛中文词判定把它误报成「本月额度已用完」(云端当时 20000/163 完全充足)。
    ///   污染源已在 watcher.rs 三处拔除, 这里钉死第二道防线 —— 未来任何把正文带进
    ///   错误串的新代码, 都不会再改变归类。
    #[test]
    fn test_reason_body_never_hijacks_classification() {
        // 真实事故串 (12-05 08:15:57 runtime.log 原文)
        let real = "peer_latest matches last LLM reply (死循环剔除): 封号这块儿，微客AI不碰微信内部数据\
聊天就在软件里进行，额度用完AI就停，不会偷偷换别的回复应付你，想接着用就买加油包19.9元500条永久有效，或者升级档位";
        let out = humanize_skip_err(real);
        assert!(out.contains("已自动去重"), "必须归类为去重跳过, 实际: {}", out);
        assert!(!out.contains("额度"), "绝不得误报成额度问题, 实际: {}", out);

        // 正文含限流/网络关键词也不得劫持
        for (body, must_not) in [
            ("peer_latest matches own sent bubble (逐气泡死循环剔除): 这边 429 限流了", "云端暂时有点忙"),
            ("peer_latest matches sent location card (回环剔除): 连接 timeout 超时", "网络有点问题"),
            ("peer_latest matches last LLM reply (死循环剔除): 今日已达上限", "今日回复已达上限"),
        ] {
            let o = humanize_skip_err(body);
            assert!(o.contains("已自动去重"), "必须归类为去重跳过: {} -> {}", body, o);
            assert!(!o.contains(must_not), "正文不得劫持归类: {} -> {}", body, o);
        }
    }

    /// 12-05: 收窄后真拒额路径必须仍然通 (不能只顾防误判把"用完即停"弄坏)。
    ///   各串形态均取自生产代码: ai.rs:679/683、quota.js:425/433、server.js:1371/1878。
    #[test]
    fn test_real_cloud_rejects_still_classified() {
        assert!(humanize_skip_err("quota_exhausted: quota_monthly").contains("已用完"));
        assert!(humanize_skip_err("quota_exhausted: quota_daily").contains("今日"));
        // ai.rs:683 的真实限流串形态 (带 "ai HTTP" 前缀)
        assert!(humanize_skip_err("ai HTTP 429: rate limit exceeded").contains("云端"));
        // ai.rs:643/645 的真实网络串形态
        assert!(humanize_skip_err("ai send: error sending request").contains("网络"));
        assert!(humanize_skip_err("ai read: 连接已重置").contains("网络"));
    }

    #[test]
    fn test_cloud_throttle_humanized() {
        // 云端限流 路径
        for raw in [
            "ai send: 429 Too Many Requests",
            "dashscope 返回限流 (rate limit)",
            "云端 API 临时 throttle",
        ] {
            let out = humanize_skip_err(raw);
            assert!(out.contains("云端") || out.contains("限流"), "应提示云端忙: {} -> {}", raw, out);
            assert!(out.contains("恢复") || out.contains("等几秒"), "应说明会自动恢复: {}", out);
            assert!(!out.contains("429"), "不得泄露 HTTP 状态码: {}", out);
        }
    }

    #[test]
    fn test_wechat_login_paths_unchanged() {
        // 回归: 老板 9/8 拍板的 3 类微信端路径不被新加 3 类覆盖错乱
        assert!(humanize_skip_err("微信未运行").contains("打开微信"));
        assert!(humanize_skip_err("微信未登录(扫码窗)").contains("扫码登录"));
    }

    // R9 (老板 9/9 拍板): runtime.log 历史回放发现 watcher 把底层失败包装成
    //   "微信窗口无法激活" — 事件流最常见的错误串, humanize 必须命中并翻成人话。
    #[test]
    fn test_v5381_r9_wrapped_wechat_window_error_humanized() {
        // R9 真实场景: watcher 把底层操作失败包成"微信窗口无法激活"
        let out = humanize_skip_err("微信窗口无法激活");
        assert!(out.contains("锁屏"), "应映射到锁屏/鼠标类提示: {}", out);
        assert!(out.contains("自动继续"), "应说明会自动恢复: {}", out);
        assert!(!out.contains("微信窗口无法激活"), "不得泄露原文 (内部术语包装串): {}", out);
    }

    // 12-02 第三轮 (老板报「企微没最小化、只是被挡住, 也提示回复不了让我点击」):
    //   humanize 拆遮挡/最小化两套文案, 不再把抢前台失败误报成「可能锁屏」。
    #[test]
    fn test_v5933_obscured_vs_minimized_separate_wording() {
        // 遮挡 (窗口可见、被别的软件挡住、抢前台没成功) → 只说"被其他软件挡住", 不提锁屏/最小化
        let obscured = humanize_skip_err("企业微信窗口无法激活到前台 (已尝试切到最前台仍未就绪)");
        assert!(obscured.contains("被其他软件挡住了"), "遮挡应说挡住: {}", obscured);
        assert!(!obscured.contains("锁屏"), "遮挡不提锁屏: {}", obscured);
        assert!(!obscured.contains("最小化"), "遮挡不提最小化: {}", obscured);

        // 真最小化 (IsIconic) → 才说"最小化或收进托盘"
        let minimized = humanize_skip_err("企业微信窗口不可用");
        assert!(minimized.contains("最小化"), "最小化应说最小化: {}", minimized);
        assert!(minimized.contains("托盘"), "最小化应提托盘: {}", minimized);
    }

    // 12-02 第三轮: classify_round_outcome 纯函数单测 (钉死 outcome 分类, 防回归)。
    #[test]
    fn test_classify_round_outcome_skips_rules_and_window_states() {
        // 规则跳过 (新面孔/白名单/黑名单/冷却/去重) → skipped
        assert_eq!(classify_round_outcome("规则: 新面孔 — 点下方「让它自动回」就开始回"), "skipped");
        assert_eq!(classify_round_outcome("规则: 在黑名单, 跳过"), "skipped");
        // 窗口不可用 (最小化/收托盘) → skipped (等用户恢复窗口, 非真失败)
        assert_eq!(classify_round_outcome("企业微信窗口不可用"), "skipped");
        // 遮挡抢前台失败 (窗口可见、在别的软件后面) → skipped (人话文案明说"这条先跳过")
        assert_eq!(classify_round_outcome("企业微信窗口无法激活到前台 (已尝试切到最前台仍未就绪)"), "skipped");
        // 旧关键词保留
        assert_eq!(classify_round_outcome("已停止运行"), "skipped");
        assert_eq!(classify_round_outcome("跳过: 最新一条是自己发的"), "skipped");
        // 发送失败 → failed (真失败)
        assert_eq!(classify_round_outcome("发送未成功 (微信窗口暂时无法操作)"), "failed");
        assert_eq!(classify_round_outcome("步骤9 文字气泡发送失败"), "failed");
    }
}

#[cfg(test)]
mod round_robin_tests {
    use super::pick_round_robin_target;
    use crate::event_trigger::TriggerEvent;
    use crate::target::Target;
    use std::collections::{HashMap, VecDeque};

    fn fire() -> TriggerEvent {
        TriggerEvent {
            kind: "fire".into(),
            peak: 0.0,
            duration_ms: 0,
            pid: 0,
            msg: String::new(),
        }
    }

    #[test]
    fn alternates_between_lines_even_when_one_has_backlog() {
        let mut pending: HashMap<Target, VecDeque<TriggerEvent>> = HashMap::new();
        pending.entry(Target::Weixin).or_default().extend([fire(), fire(), fire()]);
        pending.entry(Target::WeCom).or_default().extend([fire(), fire()]);
        assert_eq!(pick_round_robin_target(&pending, None), Some(Target::Weixin));
        assert_eq!(
            pick_round_robin_target(&pending, Some(Target::Weixin)),
            Some(Target::WeCom),
            "个微刚服务完, 必须优先企微 (防饿死)"
        );
        assert_eq!(
            pick_round_robin_target(&pending, Some(Target::WeCom)),
            Some(Target::Weixin)
        );
    }

    #[test]
    fn falls_back_to_backlogged_line_when_other_is_empty() {
        let mut pending: HashMap<Target, VecDeque<TriggerEvent>> = HashMap::new();
        pending.entry(Target::Weixin).or_default().push_back(fire());
        assert_eq!(
            pick_round_robin_target(&pending, Some(Target::WeCom)),
            Some(Target::Weixin),
            "企微空了应回头取个微积压"
        );
        // 模拟主循环 pop 掉这一条后, 两端都空 → None
        pending.get_mut(&Target::Weixin).unwrap().pop_front();
        assert_eq!(pick_round_robin_target(&pending, Some(Target::Weixin)), None);
    }
}
