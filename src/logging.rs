//! 极简日志：GUI 子系统下 stderr 没人看得见，出错必须落到文件里。
//!
//! 默认写到 `%APPDATA%\RustOpen\rustopen.log`；设 `RUSTOPEN_LOG=0` 可关闭。
//! 单文件超过 1 MB 时轮转一次（`.log` → `.log.1`），不做无限增长。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

static ENABLED: OnceLock<bool> = OnceLock::new();

fn enabled() -> bool {
    *ENABLED.get_or_init(|| {
        std::env::var("RUSTOPEN_LOG")
            .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
            .unwrap_or(true)
    })
}

pub fn log_path() -> PathBuf {
    crate::paths::log_path()
}

fn append(level: &str, message: &str) {
    if !enabled() {
        return;
    }
    let path = log_path();
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if fs::metadata(&path)
        .map(|m| m.len() > 1024 * 1024)
        .unwrap_or(false)
    {
        let _ = fs::rename(&path, path.with_extension("log.1"));
    }
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) else {
        return;
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = writeln!(file, "[{stamp}] {level} {message}");
}

pub fn info(message: &str) {
    append("INFO", message);
}

pub fn warn(message: &str) {
    append("WARN", message);
}

pub fn error(message: &str) {
    append("ERROR", message);
}

/// 安装 panic 钩子：先把 panic 写进日志，再交给默认钩子（release 下也能留下线索）。
pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_else(|| "unknown".to_string());
        let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "panic".to_string()
        };
        error(&format!("panic at {location}: {message}"));
        if std::env::var("RUSTOPEN_BACKTRACE").is_ok() {
            error(&format!(
                "backtrace:\n{}",
                std::backtrace::Backtrace::force_capture()
            ));
        }
        default(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_path_lives_under_the_app_directory() {
        let p = log_path();
        assert!(p.to_string_lossy().contains("RustOpen"));
        assert_eq!(p.file_name().unwrap(), "rustopen.log");
    }
}
