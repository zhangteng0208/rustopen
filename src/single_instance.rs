//! 单实例：第二个 `rustopen.exe` 把文件转发给已经在跑的窗口，然后自己退出。
//!
//! 实现只用标准库：
//!
//! * `instance.lock` 以 `share_mode(0)` 打开——进程活着的时候第二个进程打不开，
//!   这就是「是否已有实例」的判据，崩溃留下的文件不会误判（没有句柄就能打开）。
//! * `instance.inbox` 是转发队列：后启动的进程追加一行 JSON，主实例定时取走。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::paths;

pub struct Instance {
    _lock: File,
    inbox: PathBuf,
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

    /// 取走其他进程转发过来的文件（取完即清空）。
    pub fn take_pending(&self) -> Vec<PathBuf> {
        take_pending_from(&self.inbox)
    }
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
            Ok(Some(Instance {
                _lock: lock,
                inbox: dir.join("instance.inbox"),
            }))
        }
        Err(err) if is_already_running(&err) => Ok(None),
        Err(err) => Err(err),
    }
}

fn is_already_running(err: &io::Error) -> bool {
    // Windows: ERROR_SHARING_VIOLATION (32) / ERROR_LOCK_VIOLATION (33)
    matches!(err.raw_os_error(), Some(32) | Some(33))
        || err.kind() == io::ErrorKind::PermissionDenied
}

/// 把一个或多个路径交给主实例。文件列表以一行 JSON 追加。
pub fn forward(paths: &[PathBuf]) -> io::Result<()> {
    forward_to(&paths::data_dir(), paths)
}

fn forward_to(dir: &Path, paths: &[PathBuf]) -> io::Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    let inbox = dir.join("instance.inbox");
    let mut file = OpenOptions::new().create(true).append(true).open(inbox)?;
    let list: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    writeln!(
        file,
        "{}",
        serde_json::to_string(&list).map_err(io::Error::other)?
    )?;
    Ok(())
}

fn take_pending_from(inbox: &Path) -> Vec<PathBuf> {
    let Ok(mut file) = OpenOptions::new().read(true).write(true).open(inbox) else {
        return Vec::new();
    };
    let mut text = String::new();
    if file.read_to_string(&mut text).is_err() {
        return Vec::new();
    }
    let _ = file.set_len(0);
    let _ = file.seek(SeekFrom::Start(0));
    let mut out = Vec::new();
    for line in text.lines() {
        let Ok(list) = serde_json::from_str::<Vec<String>>(line) else {
            continue;
        };
        out.extend(list.into_iter().map(PathBuf::from));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rustopen-instance-{tag}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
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
}
