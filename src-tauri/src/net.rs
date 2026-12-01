//! 2026-11-29 根因修复: 系统代理"僵尸"会让客户端所有云端功能全瘫。
//!
//! 现场: 客户机翻墙工具关掉后, 注册表 `HKCU\...\Internet Settings` 仍是
//!   `ProxyEnable=1` + `ProxyServer=127.0.0.1:2080`, 但 2080 没人监听。
//!   reqwest 0.12 的 default features 含 `system-proxy` —— 默认读 Windows 系统代理,
//!   于是 AI 回复 / 额度查询 / 授权校验 / 知识库向量 全部 `error sending request`,
//!   界面只显示"云端暂时查询不到", 看起来像云端挂了。
//!
//! 修法: 建客户端前探一次系统代理 —— 端口连不上就本次一律直连 (`.no_proxy()`);
//!   代理真活着就照旧吃代理 (照顾必须走代理的客户网络)。
//!   探测结果缓存 60s: 代理工具刚开/刚关都能很快跟上, 又不会每次请求都探一遍。
//!   更新模块 (updater.rs) 早就有"直连优先"的写法, 这里把同一思路做成全局入口。

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 代理探测结果缓存时长
const PROBE_TTL: Duration = Duration::from_secs(60);
/// 探代理端口的超时 (本机回环, 真要活着毫秒级就通)
const PROBE_TIMEOUT: Duration = Duration::from_millis(400);

static CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);

/// 统一入口: 云端 HTTP 客户端一律从这里起 (自动躲僵尸代理)。
pub fn client_builder() -> reqwest::blocking::ClientBuilder {
    let b = reqwest::blocking::Client::builder();
    // 12-02 复核审计 (本地回环抓包代理): 正式包里系统代理若指向本机回环
    //   (127.0.0.1 / localhost / ::1 …), 等于把明文协议交给 Fiddler/mitmproxy 之类的
    //   中间人 —— 即使端口活着也不走它, 直接连官方端。开发构建保留代理, 便于本机联调。
    #[cfg(not(debug_assertions))]
    {
        if let Some((host, port)) = read_system_proxy() {
            if is_loopback_proxy_host(&host) {
                crate::runtime_log::warn(&format!(
                    "[net] 系统代理 {}:{} 指向本机回环 → 正式版强制直连 (防本地抓包中间人)",
                    host, port
                ));
                return b.no_proxy();
            }
        }
    }
    if system_proxy_usable() {
        b
    } else {
        b.no_proxy()
    }
}

/// 代理主机是否为本机回环 (纯函数, 可单测): localhost / IPv4 127.0.0.0/8 / IPv6 ::1。
fn is_loopback_proxy_host(host: &str) -> bool {
    let h = host.trim().trim_start_matches('[').trim_end_matches(']');
    if h.eq_ignore_ascii_case("localhost") {
        return true;
    }
    h.parse::<std::net::IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

/// 系统代理是否可用。true = 没配代理, 或配了且端口能连上; false = 配了但已死。
pub fn system_proxy_usable() -> bool {
    if let Ok(guard) = CACHE.lock() {
        if let Some((at, v)) = *guard {
            if at.elapsed() < PROBE_TTL {
                return v;
            }
        }
    }
    let v = probe();
    if let Ok(mut guard) = CACHE.lock() {
        *guard = Some((Instant::now(), v));
    }
    v
}

fn probe() -> bool {
    let Some((host, port)) = read_system_proxy() else {
        return true; // 没配代理 → 不用改, 直连即可
    };
    let alive = tcp_alive(&host, port, PROBE_TIMEOUT);
    if !alive {
        crate::runtime_log::warn(&format!(
            "[net] 系统代理 {}:{} 连不上 (多半是代理工具已关但设置没清) — 本进程云端请求改直连",
            host, port
        ));
    }
    alive
}

/// 读注册表里的系统代理 (开着的才有)。读不到 = 没配。
fn read_system_proxy() -> Option<(String, u16)> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    use winreg::RegKey;

    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings",
            KEY_READ,
        )
        .ok()?;
    let enabled: u32 = key.get_value("ProxyEnable").unwrap_or(0);
    if enabled == 0 {
        return None;
    }
    let server: String = key.get_value("ProxyServer").ok()?;
    parse_proxy_server(&server)
}

/// "127.0.0.1:2080" / "http://127.0.0.1:2080" / "http=h:1;https=h:2" → (host, port)
fn parse_proxy_server(s: &str) -> Option<(String, u16)> {
    let raw = s.trim();
    if raw.is_empty() {
        return None;
    }
    // 分协议写法: 优先 https=, 其次 http=, 否则取第一段
    let chosen: String = if raw.contains('=') {
        let (mut https, mut http, mut first) = (None, None, None);
        for kv in raw.split(';') {
            let mut it = kv.splitn(2, '=');
            let (k, v) = match (it.next(), it.next()) {
                (Some(k), Some(v)) => (k.trim().to_ascii_lowercase(), v.trim().to_string()),
                _ => continue,
            };
            if first.is_none() {
                first = Some(v.clone());
            }
            match k.as_str() {
                "https" => https = Some(v),
                "http" => http = Some(v),
                _ => {}
            }
        }
        https.or(http).or(first)?
    } else {
        raw.to_string()
    };
    let chosen = chosen.trim();
    let chosen = chosen
        .strip_prefix("http://")
        .or_else(|| chosen.strip_prefix("https://"))
        .unwrap_or(chosen);
    let (host, port) = chosen.rsplit_once(':')?;
    let port: u16 = port.trim().parse().ok()?;
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() || port == 0 {
        return None;
    }
    Some((host.to_string(), port))
}

fn tcp_alive(host: &str, port: u16, timeout: Duration) -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    let Some(addr) = (host, port).to_socket_addrs().ok().and_then(|mut it| it.next()) else {
        return false;
    };
    TcpStream::connect_timeout(&addr, timeout).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_plain_host_port() {
        assert_eq!(
            parse_proxy_server("127.0.0.1:2080"),
            Some(("127.0.0.1".to_string(), 2080))
        );
    }

    #[test]
    fn parse_scheme_prefixed() {
        assert_eq!(
            parse_proxy_server("http://127.0.0.1:7890"),
            Some(("127.0.0.1".to_string(), 7890))
        );
    }

    #[test]
    fn parse_per_scheme_prefers_https() {
        assert_eq!(
            parse_proxy_server("http=127.0.0.1:1111;https=127.0.0.1:2222"),
            Some(("127.0.0.1".to_string(), 2222))
        );
        assert_eq!(
            parse_proxy_server("http=127.0.0.1:1111"),
            Some(("127.0.0.1".to_string(), 1111))
        );
    }

    #[test]
    fn parse_rejects_garbage() {
        assert_eq!(parse_proxy_server(""), None);
        assert_eq!(parse_proxy_server("127.0.0.1"), None);
        assert_eq!(parse_proxy_server("127.0.0.1:0"), None);
        assert_eq!(parse_proxy_server(":8080"), None);
    }

    #[test]
    fn parse_ipv6_bracketed() {
        assert_eq!(
            parse_proxy_server("[::1]:2080"),
            Some(("::1".to_string(), 2080))
        );
    }

    // 本机回环上没人监听的端口必须判死 (僵尸代理的判据)
    #[test]
    fn dead_local_port_is_not_alive() {
        assert!(!tcp_alive("127.0.0.1", 1, Duration::from_millis(200)));
    }

    // 12-02 复核审计: 正式版必须识别本机回环代理并强制直连 (防 Fiddler/mitmproxy 抓包)
    #[test]
    fn loopback_proxy_hosts_detected() {
        for h in ["127.0.0.1", "127.5.6.7", "localhost", "LOCALHOST", "::1", "[::1]"] {
            assert!(is_loopback_proxy_host(h), "{h} 应判为本机回环");
        }
        for h in ["10.0.0.1", "192.168.1.8", "dingdang.asia", "8.8.8.8", ""] {
            assert!(!is_loopback_proxy_host(h), "{h} 不应判为本机回环");
        }
    }
}
