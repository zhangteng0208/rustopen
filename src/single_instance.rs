//! 单实例：第二个 `rustopen.exe` 把文件转发给已经在跑的窗口，然后自己退出。
//!
//! 判据只用标准库：`instance.lock` 以 `share_mode(0)` 打开——进程活着的时候第二个
//! 进程打不开，这就是「是否已有实例」的判据，崩溃留下的文件不会误判（没有句柄就
//! 能打开）。
//!
//! 转发不再共用一个 `instance.inbox` 做 append。共用一个文件时，读端是
//! 「读到内存 → `set_len(0)`」两步，两步之间新 append 进来的一整行会被一起截掉，
//! 用户看到的就是「已经开着一个窗口，双击另一个文件却没反应」；并发高的时候
//! `set_len(0)` 还会在别人的写偏移前留一段 NUL 空洞，把后面的 JSON 顶成解析失败。
//!
//! 现在每个转发进程把自己的路径写成一个独立小文件：先写 `.tmp-*` 临时名，再
//! `rename` 进 `pending/` 目录（同目录 rename 是原子的）。主实例只读到完整文件，
//! 读完即删，任何时刻都没有「半行」。旧的 `instance.inbox` 仍然会被取一次，
//! 便于从老版本平滑过渡。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::paths;

/// 转发落盘的目录名，位于 [`paths::data_dir`] 之下。
const SPOOL: &str = "pending";
/// 旧版本用的单文件队列，只读一次做迁移。
const LEGACY_INBOX: &str = "instance.inbox";

static SEQ: AtomicU64 = AtomicU64::new(0);

pub struct Instance {
    _lock: File,
    dir: PathBuf,
}

impl Instance {
    /// 尝试成为唯一实例；已有实例在跑时返回 `None`。
    pub fn acquire() -> Option<Instance> {
        match acquire_in(&paths::data_dir()) {
            Ok(instance) => instance,
            Err(err) => {
                crate::logging::warn(&format!("单实例锁不可用（{err}），按多实例继续"));
                None
            }
        }
    }

    /// 取走其他进程转发过来的文件（取完即删）。
    pub fn take_pending(&self) -> Vec<PathBuf> {
        let mut out = take_spooled(&self.dir);
        out.extend(take_legacy(&self.dir));
        out
    }
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn acquire_in(dir: &Path) -> io::Result<Option<Instance>> {
    fs::create_dir_all(dir)?;
    let lock_path = dir.join("instance.lock");
    let mut options = OpenOptions::new();
    options.write(true).create(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // 不允许其他进程共享：第二个实例打开会直接失败。
        options.share_mode(0);
    }
    match options.open(&lock_path) {
        Ok(mut lock) => {
            let _ = lock.set_len(0);
            let _ = writeln!(lock, "{}", std::process::id());
            sweep_stale_temps(dir);
            Ok(Some(Instance {
                _lock: lock,
                dir: dir.to_path_buf(),
            }))
        }
        Err(err) if is_already_running(&err) => Ok(None),
        Err(err) => Err(err),
    }
}

/// 转发进程若在写临时文件时被杀，`pending/.tmp-*` 会留下垃圾；启动时清掉过期的。
fn sweep_stale_temps(dir: &Path) {
    let spool = dir.join(SPOOL);
    let Ok(entries) = fs::read_dir(&spool) else {
        return;
    };
    let cutoff = Duration::from_secs(600);
    for entry in entries.flatten() {
        let path = entry.path();
        let is_temp = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(".tmp-"));
        if !is_temp {
            continue;
        }
        let expired = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| SystemTime::now().duration_since(at).ok())
            .is_none_or(|age| age > cutoff);
        if expired {
            let _ = fs::remove_file(&path);
        }
    }
}

fn is_already_running(err: &io::Error) -> bool {
    // Windows: ERROR_SHARING_VIOLATION (32) / ERROR_LOCK_VIOLATION (33)
    matches!(err.raw_os_error(), Some(32) | Some(33))
        || err.kind() == io::ErrorKind::PermissionDenied
}

/// 把一个或多个路径交给主实例。
pub fn forward(paths: &[PathBuf]) -> io::Result<()> {
    forward_to(&paths::data_dir(), paths)
}

fn forward_to(dir: &Path, paths: &[PathBuf]) -> io::Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let spool = dir.join(SPOOL);
    fs::create_dir_all(&spool)?;
    let list: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let body = serde_json::to_string(&list).map_err(io::Error::other)?;

    // 先写临时名再 rename：主实例永远读不到写了一半的文件。
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let temp = spool.join(format!(".tmp-{}-{}", std::process::id(), seq));
    {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)?;
        file.write_all(body.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
    }
    let final_path = spool.join(format!("{:020}-{}-{}.json", now_nanos(), std::process::id(), seq));
    match fs::rename(&temp, &final_path) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = fs::remove_file(&temp);
            Err(err)
        }
    }
}

fn take_spooled(dir: &Path) -> Vec<PathBuf> {
    let spool = dir.join(SPOOL);
    let Ok(entries) = fs::read_dir(&spool) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    // 文件名以纳秒时间戳开头，按名字排序就是按转发先后排序。
    files.sort();

    let mut out = Vec::new();
    for path in files {
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(list) = serde_json::from_str::<Vec<String>>(text.trim()) {
                out.extend(list.into_iter().map(PathBuf::from));
            }
        }
        let _ = fs::remove_file(&path);
    }
    out
}

/// 老版本的共享队列：只取一次，取完清空，之后不再写它。
fn take_legacy(dir: &Path) -> Vec<PathBuf> {
    let inbox = dir.join(LEGACY_INBOX);
    let Ok(text) = fs::read_to_string(&inbox) else {
        return Vec::new();
    };
    if text.trim().is_empty() {
        return Vec::new();
    }
    // 清空而不是删除：老版本可能还持有句柄往里 append。
    if let Ok(file) = OpenOptions::new().write(true).truncate(true).open(&inbox) {
        let _ = file.sync_all();
    }
    text.lines()
        .filter_map(|line| serde_json::from_str::<Vec<String>>(line).ok())
        .flatten()
        .map(PathBuf::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rustopen-instance-{tag}-{}-{}",
            std::process::id(),
            now_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn second_instance_is_refused() {
        let dir = temp_dir("lock");
        let first = acquire_in(&dir).unwrap();
        assert!(first.is_some(), "first instance must win the lock");
        assert!(
            acquire_in(&dir).unwrap().is_none(),
            "second must be refused"
        );
        drop(first);
        assert!(
            acquire_in(&dir).unwrap().is_some(),
            "lock must be released when the handle drops"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn forwarded_paths_can_be_drained_once() {
        let dir = temp_dir("inbox");
        forward_to(
            &dir,
            &[PathBuf::from(r"C:\a.txt"), PathBuf::from(r"C:\b.md")],
        )
        .unwrap();
        let instance = acquire_in(&dir).unwrap().unwrap();
        let first = instance.take_pending();
        assert_eq!(
            first,
            vec![PathBuf::from(r"C:\a.txt"), PathBuf::from(r"C:\b.md")]
        );
        assert!(instance.take_pending().is_empty(), "inbox must be emptied");
        let _ = fs::remove_dir_all(&dir);
    }

    /// 这条用例就是「双击了却没反应」的回归测试：一边并发转发，一边不停取。
    /// 旧的单文件 append + 读后截断会在这里丢路径。
    #[test]
    fn concurrent_forwards_are_never_lost() {
        let dir = temp_dir("race");
        let instance = acquire_in(&dir).unwrap().unwrap();
        let total = 200;
        let mut seen = Vec::new();

        let writer_dir = dir.clone();
        let writer = std::thread::spawn(move || {
            for i in 0..total {
                let path = PathBuf::from(format!(r"C:\burst\{i}.txt"));
                forward_to(&writer_dir, &[path]).unwrap();
            }
        });

        // 主实例的 700ms 定时器在这里换成紧凑轮询，制造最坏的读-写交叠。
        while writer.is_finished() == false || seen.len() < total {
            seen.extend(instance.take_pending());
            if seen.len() >= total {
                break;
            }
            std::thread::yield_now();
        }
        writer.join().unwrap();
        seen.extend(instance.take_pending());

        let unique: std::collections::HashSet<String> =
            seen.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        assert_eq!(
            unique.len(),
            total,
            "every forwarded path must arrive exactly once"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_inbox_is_drained_then_cleared() {
        let dir = temp_dir("legacy");
        fs::create_dir_all(&dir).unwrap();
        let inbox = dir.join(LEGACY_INBOX);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&inbox)
            .unwrap();
        writeln!(file, r#"["C:\\old.txt"]"#).unwrap();
        drop(file);

        let instance = acquire_in(&dir).unwrap().unwrap();
        assert_eq!(instance.take_pending(), vec![PathBuf::from(r"C:\old.txt")]);
        assert!(instance.take_pending().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
