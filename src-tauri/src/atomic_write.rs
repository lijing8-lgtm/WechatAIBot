//! 原子写文件 (临时文件 + rename) —— 防"写一半"留下截断/半截 JSON。
//!
//! v5.8.8 (9/13 全量漏洞审计 P1-4 / P2 批): 多处本地状态文件原本直接
//!   `std::fs::write(path, json)` (truncate-in-place)。而 release 是 `panic = "abort"`,
//!   看门狗超时还会 `process::exit`, 更新安装/断电/AV 抖动也都可能在写到一半时打断进程 ——
//!   留下的截断 JSON 下次一读就解析失败, 而各处的失败处理普遍是**静默退回默认值**,
//!   于是额度计数、记住的密码、已核对事实卡这类状态会无声丢失。
//!
//!   rename 在同盘上是原子的: 读者要么看到**旧的完整文件**, 要么看到**新的完整文件**,
//!   不存在"半截"这个中间态。临时文件放在目标同目录 (保证同盘, 否则 rename 会退化/失败)。

use std::path::{Path, PathBuf};

/// 临时文件名 (同目录, 带 pid + 序号避免并发互踩)
fn tmp_path_for(path: &Path) -> PathBuf {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "state".to_string());
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    parent.join(format!(".{}.tmp-{}-{}", name, std::process::id(), n))
}

/// 原子写: 写临时文件 → sync → rename 覆盖目标。
/// 失败返回 Err (由调用方决定记日志还是上抛); 失败时尽力清掉临时文件, 不留垃圾。
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = tmp_path_for(path);
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        // 先落盘再 rename: 否则掉电后可能 rename 已生效但内容仍在缓存里
        let _ = f.sync_all();
    }
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces_and_leaves_no_tmp() {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "atomic_test_{}.json",
            std::process::id()
        ));
        write_atomic(&p, b"{\"a\":1}").expect("首次写");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"a\":1}");
        // 覆盖写: 必须是完整新内容, 不能出现"旧+新"混合
        write_atomic(&p, b"{\"b\":2}").expect("覆盖写");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"b\":2}");
        // 同目录不留临时文件
        let leftovers: Vec<_> = std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains(".tmp-") && n.contains(&std::process::id().to_string()))
            .collect();
        assert!(leftovers.is_empty(), "残留临时文件: {:?}", leftovers);
        let _ = std::fs::remove_file(&p);
    }
}
