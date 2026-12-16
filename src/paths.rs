//! 应用数据目录与其中各个文件的路径，集中一处，测试可以用
//! `RUSTOPEN_DATA_DIR` 指到临时目录，不污染真实的 `%APPDATA%`。

use std::path::PathBuf;

/// 默认 `%APPDATA%\RustOpen`。
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("RUSTOPEN_DATA_DIR") {
        return PathBuf::from(dir);
    }
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("RustOpen")
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn session_path() -> PathBuf {
    data_dir().join("session.json")
}

pub fn log_path() -> PathBuf {
    data_dir().join("rustopen.log")
}

pub fn reading_path() -> PathBuf {
    data_dir().join("reading.json")
}

pub fn recovery_path() -> PathBuf {
    data_dir().join("recovery.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_stable() {
        assert_eq!(settings_path().file_name().unwrap(), "settings.json");
        assert_eq!(session_path().file_name().unwrap(), "session.json");
    }
}
