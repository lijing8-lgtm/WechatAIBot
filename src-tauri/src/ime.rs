// P12-C (老板 8/30 18:59 拍板 A+B+C): TSF 输入法注入 native 模块
//   借鉴 WePulse 的 WePulseTextService 设计思路 (named pipe + UTF-16 text)
//   但老板当前用 注入鼠标事件/SendInput + 剪贴板注入, 改造为通过 WechatAIBot.IME.dll 注入
//   注意: 这是简化版, 完整 TSF COM 实现需要 OPENLESS 框架 (3000+ 行 C++)
//        老板如需深度反检测, 后续可替换
//
// 使用方式:
//   1. Tauri 启动时 LoadLibrary("WechatAIBot.IME.dll")
//   2. GetProcAddress("InjectTextW")
//   3. 直接调用 InjectTextW(text_ptr, char_count)
//   (named pipe 路径留给后续调试或跨进程调用)
use std::sync::OnceLock;

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
type InjectTextFn = unsafe extern "C" fn(*const u16, u32) -> i32;
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
type GetVersionFn = unsafe extern "C" fn() -> *const i8;

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
struct ImeHandle {
    _module: libloading::Library,
    inject: InjectTextFn,
    _get_version: GetVersionFn,
}

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
static IME: OnceLock<Result<ImeHandle, String>> = OnceLock::new();

/// 12-01 安全审计: DLL 白名单校验 —— 编译期钉进二进制的 sha256 (build.rs 生成)。
///   空串 = 出包机没有随包 DLL (极少数 CI 场景) → 跳过校验并记 WARN。
const EXPECTED_DLL_SHA256: &str = env!("IME_DLL_SHA256");

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

/// 加载前核对 DLL 哈希 (纯逻辑, 可单测)。返回 Err 时调用方绝不 LoadLibrary。
fn verify_dll_bytes(bytes: &[u8], expected: &str) -> Result<(), String> {
    if expected.trim().is_empty() {
        return Ok(());
    }
    let got = sha256_hex(bytes);
    if got.eq_ignore_ascii_case(expected.trim()) {
        Ok(())
    } else {
        Err(format!("DLL 哈希不匹配 (收到 {}, 期望 {}), 拒绝加载", got, expected.trim()))
    }
}

/// 加载 WechatAIBot.IME.dll (exe 同目录优先, 其次 ime/ 子目录)
/// 失败时返回错误 (不影响主流程 — 老板 SendInput 是 fallback)
/// v5.8.2: 旧版只按裸文件名 LoadLibrary → 资源铺在 ime/ 子目录时永远找不到;
///   改为**绝对路径**按候选顺序找 (exe 同目录 → exe\ime\), 与 ime_register 的搜索顺序一致。
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
fn load_ime() -> Result<&'static ImeHandle, &'static str> {
    let result = IME.get_or_init(|| {
        unsafe {
            let mut cands: Vec<std::path::PathBuf> = Vec::new();
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    cands.push(dir.join("WechatAIBot.IME.dll"));
                    cands.push(dir.join("ime").join("WechatAIBot.IME.dll"));
                }
            }
            cands.push(std::path::PathBuf::from("WechatAIBot.IME.dll"));
            let mut last_err = String::from("未找到 WechatAIBot.IME.dll");
            for p in cands {
                // 12-01: 白名单闸 —— 哈希不符绝不给 LoadLibrary 的机会 (防同目录替换劫持)
                match std::fs::read(&p) {
                    Ok(bytes) => {
                        if let Err(e) = verify_dll_bytes(&bytes, EXPECTED_DLL_SHA256) {
                            crate::runtime_log::err(&format!("[ime] {}", e));
                            last_err = e;
                            continue;
                        }
                    }
                    Err(_) => { last_err = format!("{}: 读取失败", p.display()); continue; }
                }
                match libloading::Library::new(&p) {
                    Ok(lib) => {
                        let inject: InjectTextFn = *lib.get(b"InjectTextW\0")
                            .map_err(|e| format!("GetProcAddress InjectTextW 失败: {}", e))?;
                        let get_ver: GetVersionFn = *lib.get(b"IME_GetVersion\0")
                            .map_err(|e| format!("GetProcAddress IME_GetVersion 失败: {}", e))?;
                        let v = get_ver();
                        let v_str = std::ffi::CStr::from_ptr(v as *const i8).to_string_lossy();
                        crate::runtime_log::warn(&format!(
                            "[ime] DLL 加载成功 ({}): {}", p.display(), v_str
                        ));
                        return Ok(ImeHandle {
                            _module: lib,
                            inject,
                            _get_version: get_ver,
                        });
                    }
                    Err(e) => last_err = format!("{}: {}", p.display(), e),
                }
            }
            Err(last_err)
        }
    });
    result.as_ref().map_err(|e| e.as_str())
}

/// 通过 IME DLL 注入文本到焦点窗口
/// 成功: true; 失败: false (调用方应 fallback 到 注入鼠标事件 + 剪贴板)
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn inject_text_via_ime(text: &str) -> bool {
    let handle = match load_ime() {
        Ok(h) => h,
        Err(e) => {
            crate::runtime_log::warn(&format!("[ime] DLL 加载失败, 用 fallback (SendInput+剪贴板): {}", e));
            return false;
        }
    };
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0); // null 终止 (DLL 用 wcs* 系列 API)
    let char_count = wide.len() as u32;  // 含 null
    unsafe {
        let result = (handle.inject)(wide.as_ptr(), char_count);
        if result == 0 {
            crate::runtime_log::info(&format!("[ime] 注入成功 ({} 字符)", text.chars().count()));
            true
        } else {
            crate::runtime_log::warn(&format!("[ime] 注入失败 code={}", result));
            false
        }
    }
}

#[cfg(test)]
mod hash_gate_tests {
    use super::*;

    /// 12-01: 哈希不符必须拒绝 (这就是防 DLL 替换劫持的唯一闸门)。
    #[test]
    fn rejects_bytes_that_do_not_match_expected_hash() {
        let good = sha256_hex(b"real dll bytes");
        assert!(verify_dll_bytes(b"real dll bytes", &good).is_ok());
        let err = verify_dll_bytes(b"tampered dll", &good).expect_err("换了内容必须拒绝");
        assert!(err.contains("哈希不匹配"), "错误信息要能直接排障: {err}");
    }

    /// 出包机没有随包 DLL 时 (期望值为空) 不阻断, 保持旧行为可用。
    #[test]
    fn empty_expected_hash_skips_check() {
        assert!(verify_dll_bytes(b"anything", "").is_ok());
        assert!(verify_dll_bytes(b"anything", "   ").is_ok());
    }

    /// 大小写不敏感 (大写 hex 也认)。
    #[test]
    fn hash_compare_is_case_insensitive() {
        let good = sha256_hex(b"abc").to_uppercase();
        assert!(verify_dll_bytes(b"abc", &good).is_ok());
    }
}