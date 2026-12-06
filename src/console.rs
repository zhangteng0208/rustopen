//! 命令行输出：`windows_subsystem = "windows"` 下没有控制台，`println!` 会被丢掉。
//!
//! 这里做两件事：
//! 1. 如果启动时已经带着标准输出句柄（控制台，或 `> 文件` 重定向），直接写它；
//! 2. 否则尝试 `AttachConsole(ATTACH_PARENT_PROCESS)` 挂到父进程的控制台上。
//!
//! 两条都不成立（双击启动、无父控制台）时返回 false，调用方改用消息框。

use std::io::Write;
use std::sync::OnceLock;

/// 已解析好的输出目标；`None` 表示没有可写的控制台。
static SINK: OnceLock<Option<Console>> = OnceLock::new();

struct Console {
    inner: Sink,
}

enum Sink {
    /// 继承来的标准输出句柄（控制台或重定向文件）。
    Stdout,
    /// 挂到父控制台后重新打开的 `CONOUT$`。
    ConOut(std::fs::File),
}

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;

    pub const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    pub const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5;
    pub const INVALID_HANDLE_VALUE: isize = -1;

    #[link(name = "kernel32")]
    extern "system" {
        pub fn AttachConsole(process_id: u32) -> i32;
        pub fn GetStdHandle(which: u32) -> *mut c_void;
        pub fn SetConsoleOutputCP(code_page: u32) -> i32;
        pub fn GetConsoleOutputCP() -> u32;
    }

    /// 句柄看起来可用（非空、非 INVALID_HANDLE_VALUE）。
    pub fn usable(handle: *mut c_void) -> bool {
        let raw = handle as isize;
        raw != 0 && raw != INVALID_HANDLE_VALUE
    }
}

/// 准备输出目标。返回 true 表示有可写控制台。
pub fn attach() -> bool {
    SINK.get_or_init(resolve).is_some()
}

fn resolve() -> Option<Console> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;

        // 情况 1：启动时就带着标准输出句柄。cmd 的 `> out.txt` 重定向走这条，
        // 此时不能再 AttachConsole，否则输出会跑回屏幕、绕开重定向。
        let inherited = unsafe { sys::GetStdHandle(sys::STD_OUTPUT_HANDLE) as *mut c_void };
        if sys::usable(inherited) {
            return Some(Console {
                inner: Sink::Stdout,
            });
        }

        // 情况 2：挂到父进程的控制台（在 cmd / PowerShell 里直接跑）。
        if unsafe { sys::AttachConsole(sys::ATTACH_PARENT_PROCESS) } == 0 {
            return None;
        }
        // 中文输出需要 UTF-8 代码页，否则菜单项、路径会变问号。
        unsafe {
            sys::SetConsoleOutputCP(65001);
        }
        let _ = unsafe { sys::GetConsoleOutputCP() };
        if let Ok(file) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
            return Some(Console {
                inner: Sink::ConOut(file),
            });
        }
        None
    }
    #[cfg(not(windows))]
    {
        Some(Console {
            inner: Sink::Stdout,
        })
    }
}

/// 往控制台写一段文本；没有控制台时返回 false，交给调用方改用消息框。
pub fn write(text: &str) -> bool {
    if !attach() {
        return false;
    }
    let Some(console) = SINK.get().and_then(|slot| slot.as_ref()) else {
        return false;
    };
    let mut body = text.to_string();
    if !body.ends_with('\n') {
        body.push('\n');
    }
    match &console.inner {
        Sink::Stdout => {
            let mut out = std::io::stdout();
            let _ = out.write_all(body.as_bytes());
            let _ = out.flush();
        }
        Sink::ConOut(file) => {
            // CONOUT$ 需要按原始字节写，才能保证 UTF-8 不被再次转换。
            let mut handle = file;
            let _ = handle.write_all(body.as_bytes());
            let _ = handle.flush();
        }
    }
    true
}

/// 写控制台；没有控制台时退化成消息框。CLI 子命令统一走这里。
pub fn report(text: &str) {
    if !write(text) {
        crate::shellmenu::message_box(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_reports_whether_a_console_exists() {
        // 测试进程里通常有控制台；只要不 panic 并返回稳定结果即可。
        let first = write("rustopen console probe");
        let second = write("rustopen console probe");
        assert_eq!(first, second, "控制台可用性在进程内必须稳定");
    }
}
