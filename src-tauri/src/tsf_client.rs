// v5.11 TSF 输入法注入 - 命名管道客户端 (2026-08-31)
//
// 用途: 替代 Ctrl+V 剪贴板方案, 通过 Windows TSF (Text Services Framework)
//       注入文本到当前焦点窗口, 抗微信风控指纹检测
//
// 架构:
//   WechatAIBot.exe (Rust) --[命名管道 JSON 行]--> WechatAIBotIme64.dll
//                                                                |
//                                              [ITfInsertAtSelection]
//                                                                v
//                                                       微信输入框
//
// 协议 (来自 WechatAIBotIme IPC, OpenLess windows-ime 同款):
//   请求:  {"type":"submit","protocolVersion":1,"sessionId":"<uuid>","text":"..."}
//   响应:  {"type":"submitResult","protocolVersion":1,"sessionId":"...","status":"committed"|"failed"|"rejected","errorCode":"..."}
//
// 失败处理: 任何阶段失败都返回 Err, 让 watcher 路径自动 fallback 到剪贴板方案
//
// 注意: DLL 必须注册 (v5.5.5 起 ime_register.rs 首启自注册, NSIS 也 regsvr32)

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::time::{Duration, Instant};

use uuid::Uuid;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_FILE_NOT_FOUND, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAGS_AND_ATTRIBUTES, FILE_GENERIC_READ,
    FILE_GENERIC_WRITE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Pipes::WaitNamedPipeW;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// DLL 端管道名前缀 — ipc_client.cpp PipeNameForCurrentThread():
/// 实际管道 = 前缀 + "-" + 宿主进程PID + "-" + 激活线程TID, 且只在输入法激活态存在
/// (Activate() 起 / Deactivate() 停)。
/// v5.5.5 根因修复: 旧客户端连裸名, 服务端从未用过裸名 → TSF 通道 0 次成功。
const PIPE_PREFIX: &str = "WechatAIBotImeSubmit";

/// 单次注入超时 (毫秒) — ReadFile 等响应的 deadline
const SUBMIT_TIMEOUT_MS: u64 = 1500;

/// A45 (老板 9/5 "卡在AI正在思考回复" 修复): 外层硬超时
///   实锤 2026-09-05 07:34:23: IME DLL 管道服务端存在但未 listen → 同步 CreateFileW
///   无限期阻塞 → 发送线程卡死 → 主循环瘫痪, 状态永久停在"AI 正在思考回复"。
///   Win32 同步管道调用没有内建超时, 只能隔离线程 + 超时放弃:
///   超时后主链路立即 fallback 剪贴板, 阻塞线程被遗弃 (正常场景线程秒回, 不泄漏)。
const SUBMIT_HARD_TIMEOUT_MS: u64 = 3000;

/// 协议版本 (与 DLL 端固化为 1 一致)
const PROTOCOL_VERSION: u32 = 1;

/// TSF 注入结果 (UI / 日志用)
#[derive(Clone, Debug)]
pub enum TsfResult {
    /// 文本成功插入到焦点窗口
    Committed,
    /// DLL 拒绝 (返回 rejected + 错误码)
    Rejected(String),
    /// 通信错误 (管道不通 / DLL 未注册 / 输入法未激活)
    TransportError(String),
}

/// 向 TSF 管道发送文本并等待响应
/// A45: 外层隔离线程 + 硬超时 — 内部任何 Win32 调用 (CreateFileW/ReadFile) 阻塞
/// 都不会拖死调用方 (发送主链路), 超时返回 TransportError → watcher fallback 剪贴板
///
/// α″ 支柱② (老板 9/10 拍板): wechat_pid 必传 — 管道**只允许**匹配微信进程的实例。
///   旧缺口 (9/10 复盘根因#2): 按"前台进程"选管道, 而我们的 IME DLL 在 Chromium/Electron
///   (如 ZCode) 里同样会加载并起管道 → 前台切走瞬间文本会插进别的软件。
///   现在结构上不可能: 非微信 PID 的管道前缀根本不进候选集。
///   DLL 端 ITfInsertAtSelection 作用于**微信进程内**的焦点文档组件, 与全局前台无关。
pub fn submit_text_via_tsf(text: &str, wechat_pid: u32) -> TsfResult {
    let text_owned = text.to_string();
    let (tx, rx) = std::sync::mpsc::channel::<TsfResult>();
    let spawned = std::thread::Builder::new()
        .name("tsf-submit".into())
        .spawn(move || {
            let _ = tx.send(submit_text_via_tsf_inner(&text_owned, wechat_pid));
        });
    match spawned {
        Ok(_) => match rx.recv_timeout(Duration::from_millis(SUBMIT_HARD_TIMEOUT_MS)) {
            Ok(r) => r,
            Err(_) => TsfResult::TransportError(format!(
                "TSF 注入硬超时 ({}ms, 管道服务端无响应) → fallback 剪贴板",
                SUBMIT_HARD_TIMEOUT_MS
            )),
        },
        Err(_) => TsfResult::TransportError("TSF 隔离线程创建失败 → fallback 剪贴板".into()),
    }
}

/// 前台窗口的 (pid, tid) — α″ 起**只作提示与诊断**, 不再决定注入目标:
///   - tid 命中微信时用于优先选"前台线程的激活实例" (绝大多数情况激活线程=前台线程)
///   - 前台 pid != 微信 pid 时打 WARN 日志 (老板切窗的可观测证据), 但注入目标仍钉死微信
fn foreground_hint() -> Option<(u32, u32)> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || tid == 0 {
            return None;
        }
        Some((pid, tid))
    }
}

/// v5.9.29 (老板 9/24 李攀事故): "注册表说授权过" ≠ "通道真的能用"。
///   HKLM 输入法档案在、但本登录会话里 Windows 没把 DLL 装载进微信 (用户关掉了
///   Windows 的输入法装载提示 / 授权后未重启) → 每条回复撞红线漏发。
///   本探针 = 存活判据: 只枚举管道命名空间 + WaitNamedPipeW 限时 100ms,
///   **绝不 CreateFileW** (9/5 实锤"存在但未 listen"会无限阻塞), 快且不可能卡死。
pub fn wechat_pipe_alive(wechat_pid: u32) -> bool {
    if wechat_pid == 0 {
        return false;
    }
    let prefix = format!("{PIPE_PREFIX}-{wechat_pid}-");
    let mut found: Option<String> = None;
    if let Ok(entries) = std::fs::read_dir(r"\\.\pipe\") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with(&prefix) {
                found = Some(name.to_string());
                break;
            }
        }
    }
    let Some(name) = found else { return false };
    // 实例存在 → 再问一句"有服务端在 listen 吗" (限时, 不满足立即 false)
    let full = format!(r"\\.\pipe\{name}");
    let wide: Vec<u16> = OsStr::new(&full).encode_wide().chain(std::iter::once(0)).collect();
    unsafe { WaitNamedPipeW(PCWSTR(wide.as_ptr()), 100).as_bool() }
}

/// v5.9.29: 微信主窗口的进程 PID (engine_status 探针用; 微信没开 → None)
pub fn wechat_main_pid() -> Option<u32> {
    let hwnd = crate::watcher::find_wechat_main_window()?;
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        None
    } else {
        Some(pid)
    }
}

/// v5.9.33 (老板 9/26 实报"输入法未装?本机已经装过的"): 判据纯函数 (可单测)。
///
///   ⚠ 被修掉的真事故 (v5.9.31→32 全量误报): 这里原本写死 `== "wechat-aibot-ime64.dll"`
///   —— **磁盘上/进程里的真实文件名是 `WechatAIBotIme64.dll`** (无连字符, 见
///   `ime_register::DLL_NAME` 与安装目录实物)。小写后是 `wechataibotime64.dll`,
///   跟那串带连字符的字面量**永远不可能相等** ⇒ 只要微信主窗存在, `ime_loaded` 恒为
///   `Some(false)` ⇒ 前端横幅恒亮「输入法未装载…重启一次电脑」(且该形态没有「暂不」,
///   等于永久横幅, 把装好的客户全催去重启), 而设置页同一时刻显示"✓ 已启用" —— 自相矛盾。
///   重启一万次也不会变, 因为这个判断跟重启无关 (纯字符串比错)。
///
///   修法: 归一化比较 —— 去 `-`/`_` + 小写。两种写法 (带连字符/不带) 都命中,
///   且未来改名 (下划线风格) 也不会静默失效。只比这一件事, 不引入任何 IO。
pub fn is_our_ime_module_name(raw: &str) -> bool {
    /// 目标归一形: WechatAIBotIme64.dll → wechataibotime64.dll
    const TARGET_NORM: &str = "wechataibotime64.dll";
    let mut norm = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        match ch {
            '-' | '_' => {}
            _ => norm.push(ch.to_ascii_lowercase()),
        }
    }
    norm == TARGET_NORM
}

/// v5.9.31 (老板 9/24 截图实锤 pipe_alive 误报): "输入法装载进微信了吗"的**正确判据**。
///   管道 (wechat_pipe_alive) 只在输入法被**激活**后存在 —— 引擎空闲、本会话还没回复过
///   任何一条时同样没管道, 拿它当"没装载"会把健康机器误催重启。
///   真判据 = 微信进程模块表里有没有 WechatAIBotIme64.dll:
///   - Some(true)  = Windows 本会话已装载 (李攀案的反面, 健康态, 哪怕管道未开);
///   - Some(false) = 授权过但本会话没装载 (首载提示被关/授权后没重启) → 才该催重启;
///   - None        = 微信没开 / 快照权限不足 → 无从探测, 绝不据此吓用户。
///   纯只读快照枚举, 零副作用, 毫秒级 (9/20 冻死教训: 不许挂秒级 IO)。
pub fn ime_loaded_in_wechat() -> Option<bool> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Module32First, Module32Next, MODULEENTRY32, TH32CS_SNAPMODULE,
        TH32CS_SNAPMODULE32,
    };
    let pid = wechat_main_pid()?;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid).ok()?;
        let mut me = MODULEENTRY32 {
            dwSize: std::mem::size_of::<MODULEENTRY32>() as u32,
            ..Default::default()
        };
        let mut found = false;
        if Module32First(snap, &mut me).is_ok() {
            loop {
                let len = me.szModule.iter().position(|&c| c == 0).unwrap_or(me.szModule.len());
                // windows 0.58 的 szModule 是 [i8; 260] (每元素一个 UTF-16 码元), 逐元素转 u16
                let units: Vec<u16> = me.szModule[..len].iter().map(|&c| c as u16).collect();
                let name = String::from_utf16_lossy(&units);
                if is_our_ime_module_name(&name) {
                    found = true;
                    break;
                }
                if Module32Next(snap, &mut me).is_err() {
                    break;
                }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
        Some(found)
    }
}

/// 纯逻辑 (可测): 从管道命名空间枚举结果里挑目标进程的实例
#[allow(dead_code)]
fn pick_pipe_for_pid(names: &[String], pid: u32) -> Option<String> {
    let prefix = format!("{PIPE_PREFIX}-{pid}-");
    names.iter().find(|n| n.starts_with(&prefix)).cloned()
}

/// α″ 支柱②: 解析**微信进程**的注入管道全名 (轮询等待 DLL 加载):
///   候选集 = 前缀 WechatAIBotImeSubmit-<wechat_pid>- 的实例, 仅此一家。
///   1) 优先精确 <pid>-<fg_tid> (前台线程=激活线程的常见情形)
///   2) 否则同进程其他线程的实例
/// 其他进程 (ZCode/浏览器/资源管理器) 的管道在结构上不可能被选中 —
/// 这正是 9/10 复盘"文本灌进 ZCode"根因#2 的根治。
/// 轮询 1.2s: ImeGuard 激活 → 微信进程 TSF 加载 DLL → Activate() 起管道 是异步链,
/// 老版本解析一次就放弃, 管道还没起来就报 "未加载" (真机 41ms 秒败的根因之一)。
fn resolve_pipe_name(wechat_pid: u32) -> Result<String, String> {
    if wechat_pid == 0 {
        return Err("wechat_pid=0 非法 (调用方必须传微信主窗口的真实 PID)".into());
    }
    let hint = foreground_hint();
    if let Some((fg_pid, _)) = hint {
        if fg_pid != wechat_pid {
            crate::runtime_log::warn(&format!(
                "[tsf] 前台进程 pid={fg_pid} 不是微信 pid={wechat_pid} — 仍只向微信管道注入 (α″ 钉死)"
            ));
        }
    }
    let prefix = format!("{PIPE_PREFIX}-{wechat_pid}-");
    let want_exact = hint
        .filter(|(fg_pid, _)| *fg_pid == wechat_pid)
        .map(|(_, tid)| format!("{prefix}{tid}"));
    let deadline = Instant::now() + Duration::from_millis(1200);
    loop {
        if let Ok(entries) = std::fs::read_dir(r"\\.\pipe\") {
            let mut fallback: Option<String> = None;
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else { continue };
                if !name.starts_with(&prefix) {
                    continue; // 非微信进程实例: 直接跳过, 永不候选
                }
                if want_exact.as_deref() == Some(name) {
                    return Ok(format!(r"\\.\pipe\{name}"));
                }
                if fallback.is_none() {
                    fallback = Some(name.to_string());
                }
            }
            if let Some(n) = fallback {
                return Ok(format!(r"\\.\pipe\{n}"));
            }
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    Err(format!(
        "微信进程(pid={wechat_pid}) 未加载微客输入法管道 (DLL 未注册 / 输入法未激活)"
    ))
}

/// 实际管道通信 (只应从 submit_text_via_tsf 的隔离线程调用)
fn submit_text_via_tsf_inner(text: &str, wechat_pid: u32) -> TsfResult {
    let session_id = Uuid::new_v4().to_string();
    let request = build_request(&session_id, text);
    let request_bytes = request.into_bytes();

    // α″ 支柱②: 管道定位钉死微信 PID (DLL 端管道带 -PID-TID 后缀且激活态才存在)
    let pipe_name = match resolve_pipe_name(wechat_pid) {
        Ok(n) => n,
        Err(e) => return TsfResult::TransportError(e),
    };
    let path_wide: Vec<u16> = OsStr::new(&pipe_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        // 0) A45 预检: 管道存在但服务端未 listen 时, 同步 CreateFileW 会无限期阻塞
        //    (07:34 现场根因)。WaitNamedPipeW 最多等 1.5s 等可用实例;
        //    管道不存在 (DLL 未注册) / 忙 (server 卡死) → 立即放弃走剪贴板
        if !WaitNamedPipeW(PCWSTR(path_wide.as_ptr()), 1500).as_bool() {
            let code = GetLastError().0 as u32;
            if code == ERROR_FILE_NOT_FOUND.0 {
                return TsfResult::TransportError(
                    "管道不可达 (DLL 未注册 / 输入法未激活)".into(),
                );
            }
            return TsfResult::TransportError(format!(
                "管道忙/无可用实例 (WaitNamedPipe err={:#x})", code
            ));
        }

        // 1) 打开命名管道 (客户端模式; 预检通过后通常立即成功)
        let pipe = CreateFileW(
            PCWSTR(path_wide.as_ptr()),
            FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0), // 同步模式
            HANDLE(std::ptr::null_mut()),
        );
        let pipe = match pipe {
            Ok(h) if !h.is_invalid() && h.0 != -1isize as _ => h,
            Ok(_) => return TsfResult::TransportError("CreateFileW 返回无效句柄".into()),
            Err(e) => {
                let code = e.code().0 as u32;
                if code == ERROR_FILE_NOT_FOUND.0 {
                    return TsfResult::TransportError(
                        "管道不可达 (DLL 未注册 / 输入法未激活)".into(),
                    );
                }
                return TsfResult::TransportError(format!("CreateFileW err={:#x}", code));
            }
        };

        // 2) 写入请求 (UTF-8 JSON, 显式长度, DLL 端 ReadJsonLine 读到 \n 为止)
        let write_result = write_all_sync(pipe, &request_bytes);
        if let Err(e) = write_result {
            let _ = CloseHandle(pipe);
            return TsfResult::TransportError(format!("写入失败: {}", e));
        }

        // 3) 读响应 (JSON 行, 通常 60-100 B)
        let mut buf = vec![0u8; 1024];
        let mut total = 0usize;
        let deadline = Instant::now() + Duration::from_millis(SUBMIT_TIMEOUT_MS);
        while total < buf.len() && Instant::now() < deadline {
            let mut bytes_read = 0u32;
            let r = ReadFile(pipe, Some(&mut buf[total..total + 1]), Some(&mut bytes_read), None);
            match r {
                Ok(()) if bytes_read > 0 => {
                    total += bytes_read as usize;
                    if buf[total - 1] == b'\n' {
                        break;
                    }
                }
                Ok(()) => break,
                Err(_) => break,
            }
        }
        let _ = CloseHandle(pipe);

        if total == 0 {
            return TsfResult::TransportError("管道无响应".into());
        }
        let response = match String::from_utf8(buf[..total].to_vec()) {
            Ok(s) => s,
            Err(_) => return TsfResult::TransportError("响应非 UTF-8".into()),
        };

        // 4) 解析响应 (单字段解析, 不引 serde_json 避免增加依赖)
        parse_response(&response)
    }
}

unsafe fn write_all_sync(pipe: HANDLE, data: &[u8]) -> Result<(), String> {
    let mut written = 0u32;
    let r = WriteFile(pipe, Some(data), Some(&mut written), None);
    match r {
        Ok(()) if written as usize == data.len() => Ok(()),
        Ok(()) => Err(format!("部分写入 {}/{}", written, data.len())),
        Err(e) => Err(format!("WriteFile err={:#x}", e.code().0)),
    }
}

fn build_request(session_id: &str, text: &str) -> String {
    // 手写 JSON 拼装 (避免 serde_json), 所有字符串值都转义 \ " 控制字符
    // 注意: type 必须是 "submitText" (ipc_client.cpp HandleSubmitLine 校验,
    // 旧客户端发 "submit" → DLL 回 failed:protocolError)
    let escaped = json_escape(text);
    let escaped_sid = json_escape(session_id);
    format!(
        "{{\"type\":\"submitText\",\"protocolVersion\":{},\"sessionId\":\"{}\",\"text\":\"{}\"}}\n",
        PROTOCOL_VERSION, escaped_sid, escaped
    )
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// 从 DLL 返回的 submitResult JSON 提取 status
/// 示例: {"type":"submitResult","protocolVersion":1,"sessionId":"...","status":"committed"}
///     {"type":"submitResult",...,"status":"rejected","errorCode":"canceled"}
fn parse_response(resp: &str) -> TsfResult {
    let trimmed = resp.trim();
    // 简易查找 "status":"..."
    if let Some(start) = trimmed.find("\"status\":\"") {
        let after = &trimmed[start + "\"status\":\"".len()..];
        if let Some(end) = after.find('"') {
            let status = &after[..end];
            return match status {
                "committed" => TsfResult::Committed,
                "rejected" => {
                    let err_code = extract_field(trimmed, "errorCode").unwrap_or_default();
                    TsfResult::Rejected(err_code)
                }
                "failed" => {
                    let err_code = extract_field(trimmed, "errorCode").unwrap_or_default();
                    TsfResult::Rejected(format!("failed:{}", err_code))
                }
                other => TsfResult::Rejected(format!("unknown_status:{}", other)),
            };
        }
    }
    TsfResult::TransportError(format!("无法解析响应: {}", trimmed))
}

fn extract_field(json: &str, field: &str) -> Option<String> {
    let needle = format!("\"{}\":\"", field);
    let start = json.find(&needle)? + needle.len();
    let rest = &json[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

// ══════════════════════════════════════════════════════════════════════════════
// v5.9.4 流式打字节奏规划 (老板 2026-09-17 拍板: "执行, 不怕慢. 我们要的就是
//   模拟真人. 但是速度可以尽量极速, 减少停顿")
//
// 把一段回复切成一串"敲击" (beats): 每拍 = 一次 TSF 提交 (真人用输入法选词,
//   本来就是一跳 2~4 字出现在输入框; 表情一次上屏)。逐拍提交之间 sleep 间隔,
//   微信端观感 = 字一个个往外蹦 + 自带的"正在输入中"状态。
// 节奏刻意**偏快** (老板令): 拍长 2~4 字, 基础间隔 55~80ms, 标点只留小停顿。
// 确定性旋转 (不用 rand): 单测可锁死, 行为可复现。
// 红线: [微笑] 类官方表情**必须整拍一次上屏** — 拆成 "[微"+"笑]" 两拍微信不会
//   渲染成表情, 会把字面字符串贴进框里。
// ══════════════════════════════════════════════════════════════════════════════

/// 流式打字总开关 (v5.9.4 老板拍板默认开; 真机若需退路, 这里改 false 重编)
pub const TYPING_STREAM_ENABLED: bool = true;

/// 拍长 (字符/拍) 与基础间隔 (ms) 的旋转表
const BEAT_LEN: [usize; 6] = [3, 2, 4, 2, 3, 4];
const BEAT_GAP_MS: [u64; 6] = [55, 70, 60, 80, 65, 55];

/// 拍尾字符的加时 (真人标点前会顿一下 — 按老板令压到最小)
fn extra_pause(c: Option<char>) -> u64 {
    match c {
        Some('，') | Some('；') | Some('、') | Some('：') => 60,
        Some('。') | Some('？') | Some('！') | Some('…') => 120,
        Some(',') | Some(';') => 60,
        Some('.') | Some('?') | Some('!') => 120,
        Some('\n') => 200,
        _ => 0,
    }
}

/// 规划器: "好的[微笑]马上发" → [("好的",55),("[微笑]",165),("马上",60),("发",55)]
/// (第二项 = 该拍**提交后**距下一拍的间隔 ms)
/// emoji_names = 官方表情白名单 (emoji_codes::load_whitelist()), 空表 = 表情不特判
pub fn plan_typing_rhythm(text: &str, emoji_names: &[String]) -> Vec<(String, u64)> {
    let chars: Vec<char> = text.chars().collect();
    // 1) 切成单元: 白名单表情 = 整单元, 其余 = 单字符单元
    let mut units: Vec<(String, bool)> = Vec::with_capacity(chars.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '[' {
            let mut hit = false;
            for name in emoji_names {
                let nch: Vec<char> = name.chars().collect();
                if nch.is_empty() {
                    continue;
                }
                let end = i + 1 + nch.len();
                if end + 1 <= chars.len()
                    && chars[i + 1..end] == nch[..]
                    && chars[end] == ']'
                {
                    units.push((format!("[{}]", name), true));
                    i = end + 1;
                    hit = true;
                    break;
                }
            }
            if hit {
                continue;
            }
        }
        units.push((String::from(chars[i]), false));
        i += 1;
    }
    // 2) 普通字按旋转拍长聚拍; 表情独占一拍
    let mut out: Vec<(String, u64)> = Vec::new();
    let mut cur = String::new();
    let mut beat = 0usize; // 已产出拍数 (取旋转表下标)
    for (s, is_emoji) in units {
        if is_emoji {
            if !cur.is_empty() {
                let last = cur.chars().next_back();
                let gap = BEAT_GAP_MS[beat % BEAT_GAP_MS.len()] + extra_pause(last);
                out.push((std::mem::take(&mut cur), gap));
                beat += 1;
            }
            // 表情 = 输入法一次选词上屏, 停顿稍长于常规拍 (极速版: 110ms 量级)
            out.push((s, 110));
            beat += 1;
            continue;
        }
        let last_char = s.chars().next();
        cur.push_str(&s);
        if cur.chars().count() >= BEAT_LEN[beat % BEAT_LEN.len()] {
            let gap = BEAT_GAP_MS[beat % BEAT_GAP_MS.len()] + extra_pause(last_char);
            out.push((std::mem::take(&mut cur), gap));
            beat += 1;
        }
    }
    if !cur.is_empty() {
        let last = cur.chars().next_back();
        let gap = BEAT_GAP_MS[beat % BEAT_GAP_MS.len()] + extra_pause(last);
        out.push((cur, gap));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_json_escape() {
        assert_eq!(json_escape("hello"), "hello");
        assert_eq!(json_escape("a\"b"), "a\\\"b");
        assert_eq!(json_escape("a\\b"), "a\\\\b");
        assert_eq!(json_escape("a\nb"), "a\\nb");
    }

    #[test]
    fn test_build_request_shape() {
        let s = build_request("abc", "你好");
        assert!(s.starts_with("{"));
        assert!(s.ends_with("}\n"));
        // v5.5.5: type 必须是 "submitText" — 旧值 "submit" 会被 DLL 回 failed:protocolError
        assert!(s.contains("\"type\":\"submitText\""));
        assert!(!s.contains("\"type\":\"submit\"\""), "不得误匹配旧值");
        assert!(s.contains("\"protocolVersion\":1"));
        assert!(s.contains("\"sessionId\":\"abc\""));
        assert!(s.contains("\"text\":\"你好\""));
    }

    #[test]
    fn test_parse_committed() {
        let r = parse_response(r#"{"type":"submitResult","status":"committed"}"#);
        matches!(r, TsfResult::Committed);
    }

    #[test]
    fn test_parse_rejected_with_code() {
        let r = parse_response(
            r#"{"type":"submitResult","status":"rejected","errorCode":"canceled"}"#,
        );
        match r {
            TsfResult::Rejected(c) => assert_eq!(c, "canceled"),
            _ => panic!("expected Rejected"),
        }
    }

    #[test]
    fn test_pick_pipe_for_pid() {
        let names: Vec<String> = vec![
            "WechatAIBotImeSubmit-1000-2000".into(),
            "WechatAIBotImeSubmit-3000-4000".into(),
        ]
        .into_iter()
        .collect();
        // 精确 pid 匹配 (tid 无所谓 — 激活线程可能与前台窗口线程不同)
        assert_eq!(
            pick_pipe_for_pid(&names, 3000),
            Some("WechatAIBotImeSubmit-3000-4000".to_string())
        );
        // 其他进程的管道绝不连 (会把文本打进别的应用)
        assert_eq!(pick_pipe_for_pid(&names, 9999), None);
        assert_eq!(pick_pipe_for_pid(&[], 1000), None);
        // 前缀必须带 "-pid-", 防止 100 撞 1000
        let tricky: Vec<String> = vec!["WechatAIBotImeSubmit-1000-1".into()];
        assert_eq!(pick_pipe_for_pid(&tricky, 100), None);
    }

    // ══ v5.9.4 流式打字节奏规划器 ══
    fn wl() -> Vec<String> {
        ["微笑", "呲牙"].iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn rhythm_reassembles_to_original() {
        // 铁律: 拼接所有拍 = 原文 (不丢字不重字)
        for src in [
            "你好，欢迎光临本店",
            "好的[微笑]马上给您发报价单。",
            "a",
            "价格199元/件[呲牙][微笑]包邮哦～～",
            "多行\n第二行内容",
        ] {
            let plan = plan_typing_rhythm(src, &wl());
            let joined: String = plan.iter().map(|(s, _)| s.as_str()).collect();
            assert_eq!(joined, src, "重组不一致: {:?}", plan);
        }
    }

    #[test]
    fn rhythm_emoji_never_split() {
        // [微笑] 必须整拍上屏 — 拆开微信不认表情, 会把字面 "[微笑]" 贴进框
        let plan = plan_typing_rhythm("好的[微笑]马上", &wl());
        assert!(
            plan.iter().any(|(s, _)| s == "[微笑]"),
            "表情未成整拍: {:?}",
            plan
        );
        for (s, _) in &plan {
            assert!(
                !(s.contains("[微笑") && s != "[微笑]"),
                "表情被拆散: {:?}",
                plan
            );
        }
    }

    #[test]
    fn rhythm_empty_whitelist_splits_bracket_normally() {
        // 白名单空 = 表情功能关闭 (与 emoji 渲染无关), 按普通字符拍切不特殊处理
        let plan = plan_typing_rhythm("好的[微笑]", &[]);
        let joined: String = plan.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(joined, "好的[微笑]");
        assert!(!plan.iter().any(|(s, _)| s == "[微笑]"));
    }

    #[test]
    fn rhythm_beat_len_and_gaps() {
        // 极速版 (老板 9/17 "尽量极速, 减少停顿"): 每拍最多 4 字; 间隔全在 40~340ms
        let plan = plan_typing_rhythm("这是一段比较长的中文回复内容，用来检查拍长与间隔。", &wl());
        assert!(plan.len() >= 8);
        for (s, g) in &plan {
            assert!(s.chars().count() <= 4, "拍超长: {:?}", s);
            assert!((40..=340).contains(g), "间隔异常: {} {:?}", g, s);
        }
        // 节奏体感: 50 字回复总打字时间 ≤ 3s (极速令的回归锁 —— 哪天改慢了这里先红)
        let total: u64 = plan.iter().map(|(_, g)| *g).sum();
        assert!(
            total <= 3000,
            "总停顿预算被撑大 (改节奏请过老板): {}ms / {} 字",
            total,
            plan.iter().map(|(s, _)| s.chars().count()).sum::<usize>()
        );
    }

    #[test]
    fn rhythm_punctuation_pauses_longer_than_plain() {
        // 同拍位对照: 拍长旋转 [3,2,4,2,3,4] → 前 5 拍吃掉 3+2+4+2+3=14 字,
        //   第 6 拍 (idx=5) 从第 15 字起吃 4 字。构造两串只差该拍尾字符 (平字 vs 逗号):
        //   plain 拍5 尾 = '八'(平字) gap=55;  comma 拍5 尾 = '，' gap=55+60
        let plain = plan_typing_rhythm("一二三四五六七八九十一二三五六七八九", &wl());
        let comma = plan_typing_rhythm("一二三四五六七八九十一二三五六七八，", &wl());
        assert_eq!(plain[5].0.chars().count(), 4, "拍5 未被 4 字拍长截满: {:?}", plain[5]);
        assert!(plain[5].0.ends_with('九'));
        assert!(comma[5].0.ends_with('，'));
        assert!(
            comma[5].1 > plain[5].1,
            "逗号拍尾未加停顿: plain={:?} comma={:?}",
            plain[5],
            comma[5]
        );
    }

    #[test]
    fn rhythm_single_char_one_beat() {
        let plan = plan_typing_rhythm("好", &wl());
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].0, "好");
    }

    // ===== v5.9.33 (老板 9/26 实报"输入法未装?本机已经装过的"): 模块名判据 =====
    // 真机铁证: 微信主进程 (Weixin PID 4292) 模块表里的实际名字 = "WechatAIBotIme64.dll",
    //   而 v5.9.31/32 的判据写死 "wechat-aibot-ime64.dll" (带连字符) ⇒ 恒不相等 ⇒
    //   ime_loaded 恒 false ⇒ 横幅把装好的客户全催去重启 (重启无用, 纯字符串比错)。
    #[test]
    fn ime_module_name_matches_real_machine_filename() {
        // 真机模块表读数 (大小写混排, 与 Toolhelp 原样一致)
        assert!(is_our_ime_module_name("WechatAIBotIme64.dll"));
        // 旧字面量形态 (带连字符): 修前只认这个, 所以真机全挂; 现在两种都认
        assert!(is_our_ime_module_name("wechat-aibot-ime64.dll"));
        // 全小写 / 全大写 / 下划线风格 (未来改名) 都不能静默失效
        assert!(is_our_ime_module_name("wechataibotime64.dll"));
        assert!(is_our_ime_module_name("WECHATAIBOTIME64.DLL"));
        assert!(is_our_ime_module_name("wechat_aibot_ime_64.dll"));
        // 首尾空白 (Toolhelp 读数偶带) 不影响
        assert!(is_our_ime_module_name("  WechatAIBotIme64.dll "));
    }

    #[test]
    fn ime_module_name_rejects_others() {
        // 系统/第三方输入法模块不得误命中 —— 误命中 = "装载了"假绿 (比误报更危险)
        assert!(!is_our_ime_module_name("msctf.dll"));
        assert!(!is_our_ime_module_name("ChsPinyinDS.dll"));
        assert!(!is_our_ime_module_name("WechatAIBot.exe"));
        // 差一个字符不得命中 (防归一扫得太宽)
        assert!(!is_our_ime_module_name("WechatAIBotIme32.dll"));
        assert!(!is_our_ime_module_name("WechatAIBotIme64"));
        assert!(!is_our_ime_module_name(""));
    }
}
