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
// 注意: DLL 必须先 regsvr32 注册, 老板机器上老板已注册过

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::time::{Duration, Instant};

use uuid::Uuid;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAGS_AND_ATTRIBUTES, FILE_GENERIC_READ,
    FILE_GENERIC_WRITE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Pipes::CreateNamedPipeW;

/// 管道名 (与 WechatAIBotIme64.dll 的 kPipeNamePrefix 完全一致)
const PIPE_NAME: &str = r"\\.\pipe\WechatAIBotImeSubmit";

/// 单次注入超时 (毫秒)
const SUBMIT_TIMEOUT_MS: u64 = 1500;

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

/// 向 TSF 管道发送文本并等待响应 (同步, 单次调用最多 SUBMIT_TIMEOUT_MS)
pub fn submit_text_via_tsf(text: &str) -> TsfResult {
    let session_id = Uuid::new_v4().to_string();
    let request = build_request(&session_id, text);
    let request_bytes = request.into_bytes();

    let path_wide: Vec<u16> = OsStr::new(PIPE_NAME)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        // 1) 打开命名管道 (客户端模式, 超时 1.5s)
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
    let escaped = json_escape(text);
    let escaped_sid = json_escape(session_id);
    format!(
        "{{\"type\":\"submit\",\"protocolVersion\":{},\"sessionId\":\"{}\",\"text\":\"{}\"}}\n",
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
        assert!(s.contains("\"type\":\"submit\""));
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
}
