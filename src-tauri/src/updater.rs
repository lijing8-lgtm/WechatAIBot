// 4 大需求 #3: 热更新 (老板 8/18 11:00+ 拍板, 9/7 落地)
// 24h WechatAIBot-Rust - 跟 https version.json 模式一致
// 流程: 拉 https://.../version.json → 跟本地版本比较 → 拉新 EXE → Process.Start
// v5.4.5 上线审计 P1-1 (老板 9/1 晚拍 A+B):
//   1. version.json URL 强制 https + 域名白名单 (防止前端传任意 URL → SSRF/供应链投毒入口)
//   2. VersionInfo 预留 sha256 字段 — 下载落地后必须校验再启动 (老板 9/7 拍板 v5.7.0)
// v5.7.0 (老板 9/7 拍板): 完整实现
//   - download_and_install: 下载到 %TEMP% + SHA256 校验 + 静默 NSIS 装
//   - cached_update / write_cached_update: 启动自检缓存到 data/pending_update.json
//   - DEFAULT_VERSION_URL: 内置白名单 URL, 前端不用传 url
//   - should_self_update: 启动时检测 --update 命令行, 若有 pending_update.json 走"装完即升"
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

/// 更新服务器域名白名单 (仅允许从这些域拉版本/安装包)
const ALLOWED_HOSTS: [&str; 2] = ["dingdang.asia", "shaicheck.asia"];

/// v5.8.4 (老板 9/12): 更新下载用的 HTTP 客户端参数。
///   连接 15s + 整体 5 分钟上限 —— 以前用裸 `reqwest::blocking::get`, 没有 timeout,
///   一旦链路卡住就无限等 (而当时它还跑在界面线程上 = 界面永久卡死)。
const UPDATE_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
const UPDATE_TOTAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

/// 直连客户端 (忽略系统/环境代理)。更新源在国内, 直连才快 (实测 20MB/s vs 代理 50KB/s)。
fn http_client_direct() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .no_proxy()
        .connect_timeout(UPDATE_CONNECT_TIMEOUT)
        .timeout(UPDATE_TOTAL_TIMEOUT)
        .build()
        .map_err(|e| format!("构造直连 HTTP 客户端失败: {e}"))
}

/// 默认客户端 (吃系统代理) — 直连不通时的回退 (照顾必须走代理的客户网络)。
fn http_client_default() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .connect_timeout(UPDATE_CONNECT_TIMEOUT)
        .timeout(UPDATE_TOTAL_TIMEOUT)
        .build()
        .map_err(|e| format!("构造 HTTP 客户端失败: {e}"))
}

/// v5.7.0 (老板 9/7 拍板): 默认版本 URL (前端不用传, 直接走白名单)
///   dingdang.asia/microai/version.json + setup zip 同路径
pub const DEFAULT_VERSION_URL: &str = "https://dingdang.asia/microai/version.json";

/// v5.7.0: 启动自检缓存文件路径
const PENDING_UPDATE_FILE: &str = "pending_update.json";

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VersionInfo {
    pub version: String,
    pub url: String,
    #[serde(default)]
    pub changelog: String,
    /// v5.4.5 P1-1: 新 EXE 的 SHA256 (server 端发布时计算), 下载方校验后再运行
    #[serde(default)]
    pub sha256: String,
    /// v5.7.0: 是否强制升级 (mandatory=true → 启动时强制安装, 用户跳不过)
    #[serde(default)]
    pub mandatory: bool,
}

/// v5.7.0 拍板: 比较本地版本 vs 云端版本
///   返回: Ok(None) 已是最新 / Ok(Some(VersionInfo)) 有新版 / Err 错误
pub fn is_newer(remote: &str, local: &str) -> bool {
    let parse = |v: &str| -> Vec<u32> {
        v.split(|c: char| !c.is_ascii_digit())
            .filter_map(|s| s.parse::<u32>().ok())
            .collect()
    };
    let r = parse(remote);
    let l = parse(local);
    r > l // Vec 比较逐元素, 缺位当 0
}

/// 校验**跟随重定向之后**的最终 URL (v5.8.8, 9/13 审计)。
///
///   `validate_version_url` / `validate_download_url` 只看**初始** URL, 而 reqwest 默认
///   跟随最多 10 次重定向 —— 白名单域名上一个 30x 就能把请求带到任意主机, host 白名单形同虚设。
///   这里对响应携带的最终 URL 再校验一次。
///   没有改成 `redirect::Policy::none()`: 正常的 http→https 跳转仍要允许,
///   校验**终点**比禁止跳转更贴合实际需求。
fn validate_final_url(resp: &reqwest::blocking::Response) -> Result<(), String> {
    let final_url = resp.url().as_str().to_string();
    validate_download_url(&final_url)
        .map_err(|e| format!("重定向后的最终地址不合规 ({}): {}", final_url, e))
}

pub fn check_update(version_url: &str) -> Result<VersionInfo, String> {
    validate_version_url(version_url)?;
    // v5.8.8 (9/13 审计 P2 修复): 原为裸 `reqwest::blocking::get` —— **完全没有 timeout**。
    //   调用方既有启动期的 detached 线程, 也有 #[tauri::command(async)]; 更新源一旦
    //   "接受连接后挂住", 该线程就永久卡死 (反复检查会持续吃掉阻塞线程池)。
    //   改用与下载同款的超时客户端 (直连优先, 失败回退系统代理, 照顾必须走代理的客户网络),
    //   并校验重定向后的最终 host。
    let resp = match http_client_direct()?.get(version_url).send() {
        Ok(r) => r,
        Err(e) => {
            crate::runtime_log::warn(&format!("[updater] 版本检查直连失败 ({e}), 回退系统代理通道"));
            http_client_default()?
                .get(version_url)
                .send()
                .map_err(|e| format!("HTTP GET: {}", e))?
        }
    };
    validate_final_url(&resp)?;
    let body = resp.text().map_err(|e| format!("read body: {}", e))?;
    let info: VersionInfo =
        serde_json::from_str(&body).map_err(|e| format!("parse version.json: {}", e))?;
    // version.json 里给的下载地址在此先校验一次 (下载前还会再校验, 这里让错误尽早暴露)
    validate_download_url(&info.url)?;
    Ok(info)
}

/// v5.7.0: 校验 version.json URL 必须在白名单 (老板 9/1 P1-1)
fn validate_version_url(version_url: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(version_url).map_err(|e| format!("bad url: {}", e))?;
    if parsed.scheme() != "https" {
        return Err("update url must be https".to_string());
    }
    let host = parsed.host_str().unwrap_or_default().to_lowercase();
    if !ALLOWED_HOSTS.contains(&host.as_str()) {
        return Err(format!("update host not allowed: {}", host));
    }
    Ok(())
}

/// v5.7.0: 校验 setup.zip 下载 URL 必须在白名单 (防 SSRF)
pub fn validate_download_url(download_url: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(download_url).map_err(|e| format!("bad url: {}", e))?;
    if parsed.scheme() != "https" {
        return Err("download url must be https".to_string());
    }
    let host = parsed.host_str().unwrap_or_default().to_lowercase();
    if !ALLOWED_HOSTS.contains(&host.as_str()) {
        return Err(format!("download host not allowed: {}", host));
    }
    Ok(())
}

/// v5.7.0: 下载 setup.zip 到 %TEMP%\WeikeAI-update-{version}.zip, 校验 SHA256
pub fn download_and_verify(info: &VersionInfo) -> Result<PathBuf, String> {
    validate_download_url(&info.url)?;
    if info.sha256.is_empty() {
        return Err("version.json 缺 sha256 字段, 拒绝下载 (供应链安全)".to_string());
    }
    let tmp_dir = std::env::temp_dir();
    let safe_ver = info.version.replace(|c: char| !c.is_alphanumeric() && c != '.', "_");
    let dest = tmp_dir.join(format!("WeikeAI-update-{}.zip", safe_ver));
    crate::runtime_log::info(&format!(
        "[updater] 下载 {} → {}",
        info.url,
        dest.display()
    ));
    // v5.8.4 (老板 9/12 "点更新软件卡死"根因): 直连优先, 失败/超时才退回默认(系统代理)客户端。
    //   实证: 老板机器开着系统代理 (127.0.0.1:2080, 代理软件), reqwest 默认吃系统代理 →
    //   同 URL 同机器: 走代理 43~51 KB/s vs 直连 20~26 MB/s (慢约 400~500 倍),
    //   35MB 要下十几分钟; 而这条命令当时还跑在界面线程 → 点更新 = 窗口卡死十几分钟。
    //   我们的更新源是国内阿里云北京, 直连才对; 但保留代理回退, 照顾必须走代理的客户网络。
    let mut resp = match http_client_direct()?.get(&info.url).send() {
        Ok(r) => {
            crate::runtime_log::warn("[updater] 下载通道: 直连 (绕过系统代理)");
            r
        }
        Err(e) => {
            crate::runtime_log::warn(&format!("[updater] 直连失败 ({e}), 回退系统代理通道重试"));
            http_client_default()?
                .get(&info.url)
                .send()
                .map_err(|e| format!("HTTP GET download: {}", e))?
        }
    };
    // v5.8.8 (9/13 审计 P2): 白名单只校验了初始 URL, 这里补上"重定向后最终 host"校验 ——
    //   否则白名单域名上的一个 30x 就能把 35MB 安装包引到任意主机 (而 sha256 来自 version.json,
    //   若 version.json 也被同一跳转换掉, 就等于供应链失守)。
    validate_final_url(&resp)?;
    if !resp.status().is_success() {
        return Err(format!("download HTTP {}: {}", resp.status(), info.url));
    }
    let mut file = File::create(&dest).map_err(|e| format!("create temp file: {}", e))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    use std::io::Read;
    loop {
        let n = resp
            .read(&mut buf)
            .map_err(|e| format!("download read: {}", e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])
            .map_err(|e| format!("write temp file: {}", e))?;
    }
    file.flush().map_err(|e| format!("flush: {}", e))?;
    let actual = format!("{:x}", hasher.finalize());
    let expected = info.sha256.to_lowercase();
    if actual != expected {
        // SHA256 不匹配 → 删文件拒绝
        let _ = std::fs::remove_file(&dest);
        return Err(format!(
            "SHA256 不匹配! 期望 {}, 实际 {} — 下载文件可能被篡改或服务端出错",
            expected, actual
        ));
    }
    crate::runtime_log::info(&format!(
        "[updater] SHA256 校验通过 ✓ {}",
        &actual[..16]
    ));
    Ok(dest)
}

/// v5.7.0: 启动 setup.exe 静默安装到当前 $INSTDIR
///   调用方必须在调此函数前完成 SHA256 校验 (download_and_verify 已做)
///   安装完启动新进程前, 当前进程必须退出 (NSIS /S 同步等待直到旧进程退出)
pub fn silent_install(zip_path: &PathBuf, inst_dir: &PathBuf) -> Result<(), String> {
    // 解压 zip 到临时目录, 找 setup.exe
    let extract_dir = zip_path.with_extension("extracted");
    if extract_dir.exists() {
        let _ = std::fs::remove_dir_all(&extract_dir);
    }
    std::fs::create_dir_all(&extract_dir).map_err(|e| format!("mkdir extract: {}", e))?;
    // 用 zip crate 解压 (项目已经引了 zip 0.6, 通过 tauri / serde)
    let f = File::open(zip_path).map_err(|e| format!("open zip: {}", e))?;
    let mut archive = zip::ZipArchive::new(f).map_err(|e| format!("read zip: {}", e))?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("zip entry: {}", e))?;
        let outpath = match entry.enclosed_name() {
            Some(p) => extract_dir.join(p),
            None => continue,
        };
        if entry.is_dir() {
            std::fs::create_dir_all(&outpath).ok();
        } else {
            if let Some(parent) = outpath.parent() {
                std::fs::create_dir_all(parent).ok();
            }
            let mut out = File::create(&outpath).map_err(|e| format!("create: {}", e))?;
            std::io::copy(&mut entry, &mut out).map_err(|e| format!("extract: {}", e))?;
        }
    }
    let setup_exe = extract_dir.join("微客AI助手_setup.exe");
    if !setup_exe.exists() {
        return Err(format!(
            "解压后找不到 setup.exe (extract_dir={})",
            extract_dir.display()
        ));
    }
    crate::runtime_log::info(&format!(
        "[updater] 启动 NSIS 静默装: {} /S /D={}",
        setup_exe.display(),
        inst_dir.display()
    ));
    // NSIS /S = 静默, /D=安装目录 (老板 9/1 拍板 LOCALAPPDATA) —— **/D= 必须是最后一个参数** (NSIS 要求)
    // v5.8.4 (老板 9/12 "更新完软件不见了"): 补 `/R` + `/ARGS --update`。
    //   实测生成的 NSIS 脚本里 .onInstSuccess 只在命令行带 /R 时才重开程序 (静默/被动模式),
    //   旧代码只传 /S /D= → 装完不自动起来, 客户以为"更新完软件没了"。
    //   `--update` 是客户端自己的标志 (lib.rs should_self_update): 新进程起来会清 pending 缓存。
    let status = Command::new(&setup_exe)
        .arg("/S")
        .arg("/R")
        .arg("/ARGS")
        .arg("--update")
        .arg(format!("/D={}", inst_dir.display()))
        .status()
        .map_err(|e| format!("spawn setup.exe: {}", e))?;
    if !status.success() {
        return Err(format!("NSIS 静默装失败: {:?}", status.code()));
    }
    crate::runtime_log::info("[updater] NSIS 静默装完成");
    Ok(())
}

/// v5.7.0: 启动自检缓存 — 写 VersionInfo 到 data/pending_update.json
pub fn write_cached_update(
    info: &VersionInfo,
) -> Result<(), String> {
    let path = crate::screenshot::data_path(PENDING_UPDATE_FILE);
    let json = serde_json::to_string_pretty(info).map_err(|e| format!("serialize: {}", e))?;
    // v5.8.8 (9/13 P2): 原子写 — 这个文件是启动自检的信任锚 (含 url + sha256),
    //   截断会让下次启动整份读不出 (升级提示丢失), 而非原子写的中间态还可能被读到半截内容
    crate::atomic_write::write_atomic(&path, json.as_bytes())
        .map_err(|e| format!("write pending: {}", e))?;
    crate::runtime_log::info(&format!(
        "[updater] 缓存 pending update: {} (changelog={} 字)",
        info.version,
        info.changelog.chars().count()
    ));
    Ok(())
}

/// v5.7.0: 读启动自检缓存
pub fn read_cached_update() -> Option<VersionInfo> {
    let path = crate::screenshot::data_path(PENDING_UPDATE_FILE);
    let text = std::fs::read_to_string(&path).ok()?;
    serde_json::from_str(&text).ok()
}

/// v5.7.0: 清缓存 (用户点"下次再说"或更新完成后)
pub fn clear_cached_update() -> Result<(), String> {
    let path = crate::screenshot::data_path(PENDING_UPDATE_FILE);
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("remove pending: {}", e))?;
    }
    Ok(())
}

/// v5.7.0: 检测命令行是否有 --update 标志 (NSIS 静默装完回调启动)
///   NSIS ExecShell 启动新 exe 时带 --update (老板 9/1 拍板: HKCU 模式 + 不需 UAC)
pub fn should_self_update() -> bool {
    std::env::args().any(|a| a == "--update")
}

/// v5.7.0: 旧 API 保留 (向后兼容, 但已不再被任何调用方使用 — 老板 9/7 拍板 v5.4.5 P1-1)
pub fn start_new_version(exe_path: &str) -> Result<(), String> {
    // P1-1 备注: 调用方必须先完成 sha256 校验, 不得直接运行未校验的落地文件
    Command::new(exe_path)
        .spawn()
        .map_err(|e| format!("spawn: {}", e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_newer() {
        // v5.7.0 > v5.6.5
        assert!(is_newer("5.7.0", "5.6.5"));
        // v5.6.5 > v5.6.4
        assert!(is_newer("5.6.5", "5.6.4"));
        // v5.6.5 == v5.6.5 (false)
        assert!(!is_newer("5.6.5", "5.6.5"));
        // v5.6.5 < v5.7.0 (false)
        assert!(!is_newer("5.6.5", "5.7.0"));
        // 缺位当 0: 5.7 == 5.7.0
        assert!(!is_newer("5.7", "5.7.0"));
        // 5.7.1 > 5.7.0
        assert!(is_newer("5.7.1", "5.7.0"));
        // 5.7.10 > 5.7.2 (Vec 比较逐位, 不会 5.7.10 < 5.7.2)
        assert!(is_newer("5.7.10", "5.7.2"));
    }

    #[test]
    fn test_validate_version_url() {
        assert!(validate_version_url("https://dingdang.asia/microai/version.json").is_ok());
        assert!(validate_version_url("https://shaicheck.asia/microai/version.json").is_ok());
        // http 拒绝
        assert!(validate_version_url("http://dingdang.asia/microai/version.json").is_err());
        // 白名单外域名拒绝
        assert!(validate_version_url("https://evil.com/version.json").is_err());
        // 缺 scheme 拒绝
        assert!(validate_version_url("dingdang.asia/version.json").is_err());
    }

    #[test]
    fn test_validate_download_url() {
        assert!(validate_download_url("https://dingdang.asia/microai/WeikeAI-v5.7.0-setup.zip").is_ok());
        assert!(validate_download_url("https://evil.com/setup.zip").is_err());
        assert!(validate_download_url("ftp://dingdang.asia/setup.zip").is_err());
    }
}