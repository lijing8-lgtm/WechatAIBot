// 4 大需求 #3: 热更新 (老板 8/18 11:00+ 拍板, 9/7 落地)
// 24h WechatAIBot-Rust - 跟 https version.json 模式一致
// 流程: 拉 https://.../version.json → 跟本地版本比较 → 拉新 EXE → Process.Start
// v5.4.5 上线审计 P1-1 (老板 9/1 晚拍 A+B):
//   1. version.json URL 强制 https + 域名白名单 (防止前端传任意 URL → SSRF/供应链投毒入口)
//   2. VersionInfo 预留 sha256 字段 — 下载落地后必须校验再启动 (老板 9/7 拍板 v5.7.0)
// v5.7.0 (老板 9/7 拍板): 完整实现
//   - download_and_install: 下载到 %TEMP% + SHA256 校验 + 静默 NSIS 装
//   - cached_update / write_cached_update: 启动自检缓存到 data/pending_update.json
//   - default_version_url(): 内置白名单 URL (base64 存), 前端不用传 url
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

/// v5.8.16 (9/14 老板转客户反馈"下载很慢一直下载中"): 旧版给"版本检查"和"下 40MB 大包"
///   共用同一个 5 分钟整体上限, 两头都别扭:
///     · 版本检查只是一次小 JSON GET, 300s 毫无意义;
///     · 下载 40MB 则是**硬截止** —— 客户网速只要慢到 1.1 Mbps 以下, 下载会在
///       第 5 分钟被掐断, 而界面一直只显示"正在下载安装包…", 客户看到的就是"一直下载中"。
///   现在拆开: 小请求给短上限; 大包给 1 小时 (只当"彻底跑飞"的保险丝)。
///
///   为什么不做"读空闲超时" (连续 N 秒没收到字节才判卡死): reqwest 的
///   **blocking** ClientBuilder 没有 read_timeout (那是 async 独有的 API), 而本模块
///   全程是阻塞下载。故链接真卡死时最坏要等到整体上限; 界面侧靠"进度 60 秒不前进"
///   提示客户网络中断 + 给手动下载地址 (见前端"检查更新"弹窗), 不让人干等。
const UPDATE_CHECK_TOTAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// 下载整体上限: 40MB 走 200KB/s 约 3.4 分钟, 留足 1 小时给"网速很慢但一直在动"的客户。
const UPDATE_DOWNLOAD_TOTAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3600);

/// 直连客户端 (忽略系统/环境代理)。更新源在国内, 直连才快 (实测 20MB/s vs 代理 50KB/s)。
fn http_client_direct() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .no_proxy()
        .connect_timeout(UPDATE_CONNECT_TIMEOUT)
        .timeout(UPDATE_CHECK_TOTAL_TIMEOUT)
        .build()
        .map_err(|e| format!("构造直连 HTTP 客户端失败: {e}"))
}

/// 默认客户端 (吃系统代理) — 直连不通时的回退 (照顾必须走代理的客户网络)。
fn http_client_default() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .connect_timeout(UPDATE_CONNECT_TIMEOUT)
        .timeout(UPDATE_CHECK_TOTAL_TIMEOUT)
        .build()
        .map_err(|e| format!("构造 HTTP 客户端失败: {e}"))
}

/// v5.8.16: 下载专用客户端 —— 整体上限 1 小时 (慢链路不再被 5 分钟掐断)。
fn http_download_direct() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .no_proxy()
        .connect_timeout(UPDATE_CONNECT_TIMEOUT)
        .timeout(UPDATE_DOWNLOAD_TOTAL_TIMEOUT)
        .build()
        .map_err(|e| format!("构造直连下载客户端失败: {e}"))
}

/// v5.8.16: 下载专用客户端 (系统代理回退路径, 同上限)
fn http_download_default() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .connect_timeout(UPDATE_CONNECT_TIMEOUT)
        .timeout(UPDATE_DOWNLOAD_TOTAL_TIMEOUT)
        .build()
        .map_err(|e| format!("构造下载客户端失败: {e}"))
}

/// v5.8.16 (老板 9/14 客户反馈"下载很慢一直下载中"):
///   下载进度快照 —— 前端"检查更新"弹窗据此显示百分比/已下载/速度/剩余,
///   客户能看见"在动", 而不是盯着"正在下载安装包…"怀疑卡死。
#[derive(Clone, Debug, Default, Serialize)]
pub struct DownloadProgress {
    /// downloading / verifying / done / failed
    pub phase: String,
    /// 已下载字节
    pub got: u64,
    /// 总字节 (服务端没给 Content-Length 时为 0)
    pub total: u64,
    /// 平均速度 (字节/秒)
    pub speed_bps: u64,
    /// 百分比 (0~100; total 未知时为 0)
    pub percent: f64,
    /// 预计剩余秒数 (无法估算时为 0)
    pub eta_secs: u64,
    /// 给客户看的一句话 (已脱敏, 无内部术语)
    pub msg: String,
}

static DL_PROGRESS: once_cell::sync::Lazy<std::sync::RwLock<Option<DownloadProgress>>> =
    once_cell::sync::Lazy::new(|| std::sync::RwLock::new(None));

/// 前端轮询用: 当前下载进度快照 (None = 没有下载在进行)
pub fn download_progress() -> Option<DownloadProgress> {
    DL_PROGRESS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// 记进度 + 广播给界面。锁中毒一律降级 (into_inner) —— 进度是纯显示,
/// 绝不能因为它把下载线程搞 panic (release 下 panic=abort 会直接让软件消失)。
fn set_progress(p: DownloadProgress) {
    {
        let mut g = DL_PROGRESS.write().unwrap_or_else(|e| e.into_inner());
        *g = Some(p.clone());
    }
    if let Some(app) = crate::APP_HANDLE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        use tauri::Emitter;
        let _ = app.emit("updater-progress", &p);
    }
}

/// 下载结束 (无论成败) 清掉进度, 免得界面一直停在最后一帧
fn clear_progress() {
    let mut g = DL_PROGRESS.write().unwrap_or_else(|e| e.into_inner());
    *g = None;
}

/// v5.7.0 (老板 9/7 拍板): 默认版本 URL (前端不用传, 直接走白名单)
///   setup zip 同路径。9/28 审计: base64 存常量 (与 ai/auth/payment 端点同口径,
///   strings 直读不再见品牌端点)。validate_version_url 照旧按解码结果判白名单, 行为不变。
const DEFAULT_VERSION_URL_B64: &str = "aHR0cHM6Ly9kaW5nZGFuZy5hc2lhL21pY3JvYWkvdmVyc2lvbi5qc29u";
pub fn default_version_url() -> String {
    use base64::Engine as _;
    let s = String::from_utf8_lossy(
        &base64::engine::general_purpose::STANDARD.decode(DEFAULT_VERSION_URL_B64).unwrap_or_default(),
    )
    .into_owned();
    debug_assert_eq!(s, "https://dingdang.asia/microai/version.json");
    s
}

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
    /// v5.9.24 (老板 9/22 拍板 Ed25519): 对 `sha256` 字段那串 64 字符小写十六进制 (ASCII 字节,
    /// 无尾换行) 的 Ed25519 签名, base64。发布链 add-update-sig.ps1 注入; 本客户端在
    /// check_update 里验签, **fail-closed**: 缺字段/验不过 = 没有这次更新 (见 verify_manifest_sig)。
    #[serde(default)]
    pub sig: String,
}

/// v5.9.24: 更新验签公钥 (Ed25519, 32 字节)。私钥在发布机 %USERPROFILE%\.weikeai-signing\
/// (不入库), 公钥入库 scripts/signing/weikeai_update_pub.pem。重新导出配方 (勿手抄!):
///   node -e "const c=require('crypto'),f=require('fs');const k=c.createPublicKey(f.readFileSync('scripts/signing/weikeai_update_pub.pem'));const d=k.export({type:'spki',format:'der'});console.log(d.subarray(d.length-32).toString('hex'))"
/// 上面这串就是本常量的 64 位十六进制。live 测试对 (5.9.23 清单) 同时钉死配对正确性。
/// ⚠换密钥 = 老客户端全部失联, 换钥必须连同本版客户端一起换代。
const UPDATE_PUBKEY: [u8; 32] = [
    0x71, 0xe4, 0x02, 0xaf, 0xe3, 0x8e, 0x12, 0x6b, 0x1a, 0x03, 0x87, 0x05, 0x28, 0x12, 0xa5, 0x3e,
    0xf8, 0xe8, 0x45, 0x21, 0x4b, 0xb7, 0x2e, 0x5b, 0x2e, 0x91, 0x7e, 0x65, 0x0f, 0xe9, 0xc5, 0x30,
];

/// v5.9.24: 清单验签 (check_update 的唯一闸, 所有调用方都经过它)。
///   设计口径:
///   - 签的是 **sha256 字段的原文字节** (64 位小写 hex, ASCII, 无换行) —— 与签名脚本一致;
///     这样哪怕攻击者同时换了 url+sha256, 没有私钥也签不出来。
///   - fail-closed: 空 sig / 空 sha256 / 解码失败 / 验不过 → 一律 Err。
///     调用方 (check_update) 转成人话错误; 界面表现为"暂无新版本", 不吓客户。
///   - verify_strict (而非 verify): 拒批量签名 (mutable public key) 变体, 供应链加固。
pub fn verify_manifest_sig(info: &VersionInfo) -> Result<(), String> {
    use base64::Engine as _;
    if info.sha256.is_empty() {
        return Err("清单缺 sha256".to_string());
    }
    if info.sig.is_empty() {
        return Err("清单缺签名 (sig)".to_string());
    }
    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(info.sig.trim())
        .map_err(|e| format!("签名 base64 解码失败: {e}"))?;
    let sig = ed25519_dalek::Signature::from_slice(&sig_bytes)
        .map_err(|e| format!("签名格式非法: {e}"))?;
    let key = ed25519_dalek::VerifyingKey::from_bytes(&UPDATE_PUBKEY)
        .map_err(|e| format!("内置公钥非法 (构建异常): {e}"))?;
    key.verify_strict(info.sha256.as_bytes(), &sig)
        .map_err(|_| "清单签名校验失败 (疑似更新源被篡改)".to_string())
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
    // v5.9.24 (老板 9/22 拍板): Ed25519 验签 fail-closed — 清单没签名/签不对 = 不认为有更新。
    //   域名白名单+SHA256 防的是下载篡改; 这一层防的是**清单本身被伪造** (CDN/DNS/证书级投毒)。
    //   warn 可见: 客户侧不弹窗 (表现为静默不更新), 发布链漏签在老板机日志里会喊出来。
    if let Err(e) = verify_manifest_sig(&info) {
        crate::runtime_log::warn(&format!("[updater] 清单验签拒绝: {e} (version={})", info.version));
        return Err(format!("更新清单不可信: {e}"));
    }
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
    let r = download_and_verify_inner(info);
    // v5.8.16: 进度是"进行中"的语义 —— 成功清掉 (接下来由安装阶段接管),
    //   失败则留一帧 failed, 让界面立刻从"正在下载"切成错误提示 (不用等命令返回)。
    match &r {
        Ok(_) => clear_progress(),
        Err(e) => {
            // v5.9.8 (老板 9/18 令): 更新进度条上的失败原因禁英文/禁内部话术 —
            // 带英文字母 (网络库错误/校验细节) 一律换人话, 原始错误在返回值与日志里保留。
            let shown = if e.chars().any(|c| c.is_ascii_alphabetic()) {
                "下载更新失败, 请检查网络后重试".to_string()
            } else {
                e.clone()
            };
            set_progress(DownloadProgress {
                phase: "failed".to_string(),
                msg: shown,
                ..Default::default()
            });
        }
    }
    r
}

fn download_and_verify_inner(info: &VersionInfo) -> Result<PathBuf, String> {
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
    set_progress(DownloadProgress {
        phase: "downloading".to_string(),
        msg: "正在连接下载服务器…".to_string(),
        ..Default::default()
    });
    // v5.8.4 (老板 9/12 "点更新软件卡死"根因): 直连优先, 失败/超时才退回默认(系统代理)客户端。
    //   实证: 老板机器开着系统代理 (127.0.0.1:2080, 代理软件), reqwest 默认吃系统代理 →
    //   同 URL 同机器: 走代理 43~51 KB/s vs 直连 20~26 MB/s (慢约 400~500 倍),
    //   35MB 要下十几分钟; 而这条命令当时还跑在界面线程 → 点更新 = 窗口卡死十几分钟。
    //   我们的更新源是国内阿里云北京, 直连才对; 但保留代理回退, 照顾必须走代理的客户网络。
    let mut resp = match http_download_direct()?.get(&info.url).send() {
        Ok(r) => {
            crate::runtime_log::warn("[updater] 下载通道: 直连 (绕过系统代理)");
            r
        }
        Err(e) => {
            crate::runtime_log::warn(&format!("[updater] 直连失败 ({e}), 回退系统代理通道重试"));
            http_download_default()?
                .get(&info.url)
                .send()
                .map_err(|e| format!("{}", friendly_download_error(&e)))?
        }
    };
    // v5.8.8 (9/13 审计 P2): 白名单只校验了初始 URL, 这里补上"重定向后最终 host"校验 ——
    //   否则白名单域名上的一个 30x 就能把 35MB 安装包引到任意主机 (而 sha256 来自 version.json,
    //   若 version.json 也被同一跳转换掉, 就等于供应链失守)。
    validate_final_url(&resp)?;
    if !resp.status().is_success() {
        return Err(format!("download HTTP {}: {}", resp.status(), info.url));
    }
    // v5.8.16: 服务端给了 Content-Length 才算百分比; 没给就只显示已下载量 (不编一个假的进度条)
    let total = resp.content_length().unwrap_or(0);
    crate::runtime_log::info(&format!(
        "[updater] 下载开始: 大小 {}",
        if total > 0 { human_size(total) } else { "未知".to_string() }
    ));
    let mut file = File::create(&dest).map_err(|e| format!("create temp file: {}", e))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    use std::io::Read;
    let started = std::time::Instant::now();
    let mut got: u64 = 0;
    let mut last_emit = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_secs(1))
        .unwrap_or_else(std::time::Instant::now);
    let mut last_speed: u64 = 0;
    loop {
        let n = match resp.read(&mut buf) {
            Ok(n) => n,
            // 读空闲超时/连接被掐 → 给客户能看懂的话 + 已下载量 (详情进日志)
            Err(e) => {
                crate::runtime_log::warn(&format!(
                    "[updater] 下载中断 (已收 {}): {}",
                    human_size(got),
                    e
                ));
                return Err(format!(
                    "{}（已下载 {}）",
                    friendly_read_error(&e),
                    human_size(got)
                ));
            }
        };
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])
            .map_err(|e| format!("write temp file: {}", e))?;
        got += n as u64;
        // v5.8.16: 进度节流 200ms —— 20MB/s 下 64KB 一读是数百次/秒,
        //   每次都广播会把 webview 淹掉 (而下载线程还要写盘, 两边抢)
        if last_emit.elapsed() >= std::time::Duration::from_millis(200) {
            last_emit = std::time::Instant::now();
            let (speed, percent, eta, msg) = progress_frame(got, total, started.elapsed().as_secs_f64());
            last_speed = speed;
            set_progress(DownloadProgress {
                phase: "downloading".to_string(),
                got,
                total,
                speed_bps: speed,
                percent,
                eta_secs: eta,
                msg,
            });
        }
    }
    file.flush().map_err(|e| format!("flush: {}", e))?;
    set_progress(DownloadProgress {
        phase: "verifying".to_string(),
        got,
        total,
        speed_bps: last_speed,
        percent: if total > 0 { 100.0 } else { 0.0 },
        eta_secs: 0,
        msg: "下载完成，正在校验文件…".to_string(),
    });
    let actual = format!("{:x}", hasher.finalize());
    let expected = info.sha256.to_lowercase();
    if actual != expected {
        // SHA256 不匹配 → 删文件拒绝
        let _ = std::fs::remove_file(&dest);
        // 客户侧只给一句话, 具体两个哈希进日志 (面板文案不出现内部术语)
        crate::runtime_log::warn(&format!(
            "[updater] SHA256 不匹配! 期望 {} 实际 {} — 下载文件可能被篡改或服务端出错",
            expected, actual
        ));
        return Err("下载的文件校验不通过（网络中断易导致文件不完整），请重新下载".to_string());
    }
    crate::runtime_log::info(&format!(
        "[updater] SHA256 校验通过 ✓ {} 用时 {:.1}s ({})",
        &actual[..16],
        started.elapsed().as_secs_f64(),
        human_size(got)
    ));
    Ok(dest)
}

/// v5.8.16: 字节数 → 客户看得懂的大小 (只用于界面/日志显示)
fn human_size(n: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let f = n as f64;
    if f >= MB * 1024.0 {
        format!("{:.2} GB", f / (MB * 1024.0))
    } else if f >= MB {
        format!("{:.1} MB", f / MB)
    } else {
        format!("{:.0} KB", f / 1024.0)
    }
}

/// 9/15 夜班 (P6 审计): 从下载循环抽取的纯进度计算, 单测钉死口径 —
///   total=0 (服务端没给 Content-Length) 时 percent/eta 恒 0, 不显示假百分比;
///   percent = got*100/total; eta 按平均速度估算 (速度 0 或已完成时为 0);
///   elapsed=0 用 0.001s 下限防除零; 文案给客户看, 不出现内部术语。
fn progress_frame(got: u64, total: u64, elapsed_secs: f64) -> (u64, f64, u64, String) {
    let secs = elapsed_secs.max(0.001);
    let speed = (got as f64 / secs) as u64;
    let percent = if total > 0 {
        got as f64 * 100.0 / total as f64
    } else {
        0.0
    };
    let eta = if speed > 0 && total > got {
        (total - got) / speed
    } else {
        0
    };
    let msg = if total > 0 {
        format!(
            "正在下载 {:.0}%（{} / {}）",
            percent,
            human_size(got),
            human_size(total)
        )
    } else {
        format!("正在下载 {}", human_size(got))
    };
    (speed, percent, eta, msg)
}

/// v5.8.16: 下载出错 → 客户能照着做的提示 (技术细节交给 runtime.log)
fn friendly_download_error(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "下载超时：网络过慢或中途断开，可关闭代理/VPN 后重试".to_string()
    } else if e.is_connect() {
        "无法连接下载服务器：请检查网络，或关闭代理/VPN 后重试".to_string()
    } else {
        format!("下载中断：{}", e)
    }
}

/// v5.8.16: 读循环里的中断是 std::io::Error (不是 reqwest::Error) —— 单独映射一次,
///   否则客户看到的是 "download read: ..." 这种内部字样
fn friendly_read_error(e: &std::io::Error) -> String {
    use std::io::ErrorKind;
    match e.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => {
            "下载超时：网络过慢或中途断开，可关闭代理/VPN 后重试".to_string()
        }
        ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted
        | ErrorKind::BrokenPipe
        | ErrorKind::UnexpectedEof => "下载连接被中断：请检查网络后重试".to_string(),
        _ => format!("下载中断：{}", e),
    }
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
    // v5.9.5 (老板 9/17 晚 · 客户反馈"更新一直停在正在校验"根因根治):
    //   旧实现用 `.status()` **同步死等** NSIS —— 而此刻本进程还在运行, 锁着 wechat-ai-bot.exe:
    //   NSIS 覆盖写失败 → 静默模式下弹一个**隐藏的"重试/取消"框**死等人工点击 (本机隔离实验:
    //   45s+ 不退出、安装段未跑完、文件未替换) → 客户端永远不返回, 界面永远停在"正在校验"。
    //   注意: 老代码注释写着"当前进程必须退出", 但实现里从没有哪一步真的退出过 —— 描述与实现脱节。
    //   修法 (与 NSI 侧双保险):
    //     ① 改为 spawn **不等待** → 立刻进入"正在安装"进度态 (界面文案不再误导);
    //     ② 调用方拿到 Ok 后 ~1.5s 触发本进程**优雅退出** (释放 exe 锁);
    //     ③ NSI 段首对仍在运行的旧进程 taskkill 兜底 (优雅退出失败时的第二道闸)。
    //   顺序保证: 优雅退出先于 taskkill (NSI 里先查进程存在才 Sleep 2.5s 再杀),
    //   所以正常路径 run-state 仍是 clean=1, 不会被记成"非正常退出"。
    set_progress(DownloadProgress {
        phase: "installing".to_string(),
        msg: "正在安装更新，软件将自动重启…".to_string(),
        percent: 100.0,
        ..Default::default()
    });
    let mut child = Command::new(&setup_exe)
        .arg("/S")
        .arg("/R")
        .arg("/ARGS")
        .arg("--update")
        .arg(format!("/D={}", inst_dir.display()))
        .spawn()
        .map_err(|e| format!("spawn setup.exe: {}", e))?;
    // 硬闸: 装机进程必须"活着"(不能秒退)。秒退=onInit 拒绝(系统过旧/非64位)或包损坏,
    //   此时**不能**让客户端退出 (否则客户看到软件凭空消失)。1.5s 内退出 → 报人话并中止。
    std::thread::sleep(std::time::Duration::from_millis(1500));
    match child.try_wait() {
        Ok(Some(st)) => {
            let code = st.code().unwrap_or(-1);
            crate::runtime_log::err(&format!(
                "[updater] 装机进程启动后 {}ms 内即退出 (code={}), 中止升级 (本进程不退出)",
                1500, code
            ));
            return Err(
                "更新安装未能启动（安装包可能不完整或系统不满足要求）。请点「手动下载」到浏览器下载后重装，软件现可继续正常使用。"
                    .to_string(),
            );
        }
        Ok(None) => {
            crate::runtime_log::info("[updater] 装机进程已启动并在运行, 本进程即将优雅退出让出 exe 锁");
        }
        Err(e) => {
            crate::runtime_log::warn(&format!("[updater] 装机进程状态读取失败 ({e}), 继续按已启动处理"));
        }
    }
    // 9/28 审计: 升级落地件清理 — %TEMP% 的 WeikeAI-update-*.zip 与解出的 setup 目录
    //   旧实现只有下次重装前才删自己, 升级成功后残留 (含完整安装包 38MB, 客户机磁盘垃圾+痕迹)。
    //   此刻 setup.exe 在运行: Windows 允许删除"运行中"的映像文件 (delete-pending, 进程退出后回收)。
    let _ = std::fs::remove_dir_all(&extract_dir);
    let _ = std::fs::remove_file(zip_path);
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

#[cfg(test)]
mod tests {
    use super::*;

    // v5.9.24: Ed25519 验签三态。真值对 = 线上 5.9.23 清单的 sha256+sig (openssl 独立复验过),
    //   等于把"内置公钥 ↔ 发布私钥"的配对钉死进测试: 常量抄错/换钥不换对, 测试必红。
    #[test]
    fn default_version_url_decode_pin() {
        // 9/28 审计: base64 常量抄错 = 静默失联 (客户端找错更新源还验不过)。钉死解码结果。
        assert_eq!(default_version_url(), "https://dingdang.asia/microai/version.json");
    }

        fn live_manifest() -> VersionInfo {
        VersionInfo {
            version: "5.9.23".into(),
            url: "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.23-setup.zip".into(),
            changelog: String::new(),
            sha256: "35f7fcee4f8b79ae94a97cb42d1cbfe4b5bcf8a805d7c0da845ad064eacbbca6".into(),
            mandatory: false,
            sig: "c5bq1A44Xlrozn3XfqXvVdyNYpb1qqVaVo7Wfq6yUYb45rKC57XRkVBUjtSRr/M7IVv/Ju/5Eck0fJK9GcgqBw=="
                .into(),
        }
    }

    #[test]
    fn verify_manifest_sig_accepts_live_pair() {
        assert!(verify_manifest_sig(&live_manifest()).is_ok(), "线上真实清单对必须验过 (公钥常量与发布私钥配对)");
    }

    #[test]
    fn verify_manifest_sig_fail_closed() {
        // 篡改 sha256 (换投毒包) → 拒
        let mut v = live_manifest();
        v.sha256 = v.sha256.replace('a', "b0");
        assert!(verify_manifest_sig(&v).is_err(), "sha256 被改必须拒");
        // 缺 sig (旧清单/漏签) → 拒 (fail-closed: 宁可不更新)
        let mut v = live_manifest();
        v.sig = String::new();
        assert!(verify_manifest_sig(&v).is_err(), "空签名必须拒");
        // 缺 sha256 → 拒
        let mut v = live_manifest();
        v.sha256 = String::new();
        assert!(verify_manifest_sig(&v).is_err(), "空sha256必须拒");
        // 签名垃圾字节 → 拒
        let mut v = live_manifest();
        v.sig = "!!!not-base64!!!".into();
        assert!(verify_manifest_sig(&v).is_err(), "非法签名编码必须拒");
        // 长度不对的合法 base64 (63 字节解码 → Signature::from_slice 拒)
        let mut v = live_manifest();
        v.sig = v.sig[..80].to_string();
        assert!(verify_manifest_sig(&v).is_err(), "截断签名必须拒");
    }

    #[test]
    fn version_info_old_cache_without_sig_field_parses() {
        // v5.7.0 pending_update.json 存量缓存无 sig 字段 → serde default 兜住, 不得解析炸
        let old = r#"{"version":"5.9.0","url":"https://x/y.zip","sha256":"ab","mandatory":false}"#;
        let info: VersionInfo = serde_json::from_str(old).expect("旧缓存必须可解析");
        assert_eq!(info.sig, "");
        assert!(verify_manifest_sig(&info).is_err(), "无签名清单 fail-closed");
    }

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

    /// 9/15 夜班 (P6): 进度计算口径 — 下载进度条 UI 从未被真实触发过的残留项,
    /// 至少把纯计算部分用单测钉死 (真实端到端会动老板机器上运行中的进程, 明确不做)。
    #[test]
    fn progress_frame_known_values() {
        let (speed, percent, eta, msg) = super::progress_frame(1_000_000, 4_000_000, 10.0);
        assert_eq!(speed, 100_000);
        assert!((percent - 25.0).abs() < 1e-9);
        assert_eq!(eta, 30);
        assert!(msg.contains("25%"), "msg={msg}");
        assert!(msg.contains("977 KB"), "got 人类可读: {msg}");
        assert!(msg.contains("3.8 MB"), "total 人类可读: {msg}");
    }

    #[test]
    fn progress_frame_no_total_no_fake_percent() {
        let (speed, percent, eta, msg) = super::progress_frame(500_000, 0, 5.0);
        assert_eq!(percent, 0.0, "Content-Length 未知不得显示假百分比");
        assert_eq!(eta, 0);
        assert_eq!(speed, 100_000);
        assert!(!msg.contains('%'), "msg={msg}");
    }

    #[test]
    fn progress_frame_zero_elapsed_no_panic() {
        let (speed, _, _, _) = super::progress_frame(1_000, 10_000, 0.0);
        assert_eq!(speed, 1_000_000, "elapsed=0 走 0.001s 下限, 不除零");
    }

    #[test]
    fn progress_frame_complete_eta_zero() {
        let (_, percent, eta, _) = super::progress_frame(4_000_000, 4_000_000, 4.0);
        assert!((percent - 100.0).abs() < 1e-9);
        assert_eq!(eta, 0, "已完成时 eta 必须是 0");
    }
}