// DPAPI 加密自证探针 (与 src/auth.rs dpapi_protect/unprotect 完全相同的调用路径)
// 验证: ① 加密产物带 dpapi: 前缀且不含明文 ② roundtrip 还原 ③ 老明文透传

use base64::Engine as _;
use windows::Win32::Foundation::LocalFree;
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

fn protect(plain: &str) -> String {
    unsafe {
        let mut input = plain.as_bytes().to_vec();
        let data_in = CRYPT_INTEGER_BLOB {
            cbData: input.len() as u32,
            pbData: input.as_mut_ptr(),
        };
        let mut out = CRYPT_INTEGER_BLOB::default();
        let r = CryptProtectData(
            &data_in,
            windows::core::w!("weikeai-auth"),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        );
        if r.is_err() || out.pbData.is_null() || out.cbData == 0 {
            return String::from("<protect FAIL>");
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize);
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        let _ = LocalFree(windows::Win32::Foundation::HLOCAL(out.pbData.cast()));
        format!("dpapi:{b64}")
    }
}

fn unprotect(stored: &str) -> String {
    let Some(b64) = stored.strip_prefix("dpapi:") else {
        return stored.to_string();
    };
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else {
        return String::new();
    };
    unsafe {
        let mut input = bytes;
        let data_in = CRYPT_INTEGER_BLOB {
            cbData: input.len() as u32,
            pbData: input.as_mut_ptr(),
        };
        let mut out = CRYPT_INTEGER_BLOB::default();
        let r = CryptUnprotectData(
            &data_in,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        );
        if r.is_err() || out.pbData.is_null() || out.cbData == 0 {
            return String::from("<unprotect FAIL>");
        }
        let s = String::from_utf8_lossy(std::slice::from_raw_parts(out.pbData, out.cbData as usize))
            .into_owned();
        let _ = LocalFree(windows::Win32::Foundation::HLOCAL(out.pbData.cast()));
        s
    }
}

fn main() {
    let secret = "lijing1005";
    let stored = protect(secret);
    println!("[1] stored    = {stored}");
    assert!(stored.starts_with("dpapi:"), "必须带 dpapi: 前缀");
    assert!(!stored.contains(secret), "密文不得含明文片段");
    let back = unprotect(&stored);
    println!("[2] roundtrip = {back}");
    assert_eq!(back, secret, "roundtrip 必须还原");
    assert_eq!(unprotect("old_plain"), "old_plain", "老明文必须透传");
    assert_eq!(unprotect(""), "", "空值透传");
    println!("=== DPAPI 探针 4/4 PASS ===");
}
