//! 会话：上次打开的标签、最近文件。
//!
//! 目标是「关掉再打开，东西还在」：崩溃或被强制结束时，最差也只是丢掉最后一次
//! 未保存的输入，而不是整个工作现场。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths;

const MAX_RECENT: usize = 12;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// 上次打开的文件，按标签顺序。
    pub open: Vec<PathBuf>,
    /// 上次激活的标签下标。
    pub active: usize,
    /// 最近打开过的文件，最新的在前。
    pub recent: Vec<PathBuf>,
}

impl Session {
    pub fn load() -> Session {
        let path = paths::session_path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Session::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::io::atomic_write(&paths::session_path(), text.as_bytes())
    }

    /// 记录一次打开；已存在就提到最前面，最多保留 [`MAX_RECENT`] 条。
    pub fn push_recent(&mut self, path: &Path) {
        let same = |a: &PathBuf, b: &Path| {
            a.to_string_lossy()
                .eq_ignore_ascii_case(&b.to_string_lossy())
        };
        self.recent.retain(|p| !same(p, path));
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(MAX_RECENT);
    }

    /// 丢掉已经不存在的文件，避免启动时弹一串「文件不存在」。
    pub fn prune_missing(&mut self) {
        self.open.retain(|p| p.exists());
        self.recent.retain(|p| p.exists());
    }

    pub fn clear_open(&mut self) {
        self.open.clear();
        self.active = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_is_deduped_and_capped() {
        let mut s = Session::default();
        for i in 0..20 {
            s.push_recent(Path::new(&format!("C:\\tmp\\{i}.txt")));
        }
        assert_eq!(s.recent.len(), MAX_RECENT);
        assert_eq!(s.recent[0], PathBuf::from("C:\\tmp\\19.txt"));

        s.push_recent(Path::new("c:\\TMP\\5.txt"));
        assert_eq!(s.recent[0], PathBuf::from("c:\\TMP\\5.txt"));
        assert_eq!(s.recent.len(), MAX_RECENT);
    }

    #[test]
    fn roundtrips_through_json() {
        let mut s = Session::default();
        s.open.push(PathBuf::from("C:\\a.txt"));
        s.push_recent(Path::new("C:\\a.txt"));
        s.active = 3;
        let text = serde_json::to_string(&s).unwrap();
        let back: Session = serde_json::from_str(&text).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn missing_files_are_pruned() {
        let mut s = Session::default();
        s.open
            .push(PathBuf::from("C:\\definitely\\missing\\file.txt"));
        s.prune_missing();
        assert!(s.open.is_empty());
    }
}
