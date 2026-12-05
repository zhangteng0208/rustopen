//! 资源管理器集成：右键菜单、ProgID、打开方式。
//!
//! 全部写 `HKCU\Software\Classes`，不需要管理员权限：
//!
//! * `*\shell\RustOpen`            —— 任意文件右键里的「用 RustOpen 打开」
//! * `RustOpen.Document`           —— ProgID，供「打开方式」与默认应用使用
//! * `Applications\<exe>`          —— 加入「打开方式 → 选择其他应用」候选
//!
//! 历史教训（0.1 的真实故障）：注册表里存的是**注册当时的绝对路径**。程序从
//! `E:\RustNote\...` 挪到 `E:\RustOpen\...` 之后，右键项和默认打开都指向一个
//! 已经不存在的 exe，点下去毫无反应。所以这里：
//!
//! 1. 每次安装都用**当前** exe 路径重写；
//! 2. 启动时检查已注册路径，陈旧就静默自愈（[`heal_if_stale`]）；
//! 3. `--doctor` 能把状态打出来，而不是让用户对着「点了没反应」猜。
//!
//! 写入方式是把整份 `.reg`（UTF-16LE + BOM）交给 `reg import` 一次执行，
//! 而不是像 0.1 那样每个键 fork 一次 `reg.exe`（约 30 次进程创建）。

use std::path::{Path, PathBuf};
use std::process::Command;

pub const VERB_NAME: &str = "RustOpen";
pub const PROGID: &str = "RustOpen.Document";
pub const MENU_LABEL: &str = "用 RustOpen 打开";

const LEGACY_VERB_NAME: &str = "RustNote";
const LEGACY_PROGID: &str = "RustNote.Document";

/// 在「打开方式」里声明支持的扩展名。
pub const SUPPORTED: &[&str] = &[
    ".rs",
    ".toml",
    ".json",
    ".jsonc",
    ".md",
    ".markdown",
    ".txt",
    ".log",
    ".ini",
    ".cfg",
    ".conf",
    ".env",
    ".yaml",
    ".yml",
    ".py",
    ".js",
    ".mjs",
    ".cjs",
    ".ts",
    ".tsx",
    ".jsx",
    ".c",
    ".h",
    ".cpp",
    ".hpp",
    ".cc",
    ".cs",
    ".java",
    ".go",
    ".lua",
    ".sql",
    ".html",
    ".htm",
    ".css",
    ".xml",
    ".sh",
    ".bat",
    ".cmd",
    ".ps1",
    ".diff",
    ".patch",
    ".dockerfile",
    ".makefile",
];

pub fn verb_key() -> String {
    format!(r"HKCU\Software\Classes\*\shell\{VERB_NAME}")
}

/// 文件夹（选中目录，右键）上的菜单项。
pub fn dir_verb_key() -> String {
    format!(r"HKCU\Software\Classes\Directory\shell\{VERB_NAME}")
}

/// 文件夹空白处（背景）右键的菜单项。
pub fn dir_background_key() -> String {
    format!(r"HKCU\Software\Classes\Directory\Background\shell\{VERB_NAME}")
}

pub fn progid_key() -> String {
    format!(r"HKCU\Software\Classes\{PROGID}")
}

pub fn app_key() -> String {
    format!(r"HKCU\Software\Classes\Applications\{}", exe_file_name())
}

/// 当前可执行文件路径。
pub fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("rustopen.exe"))
}

fn exe_str() -> String {
    exe_path().to_string_lossy().into_owned()
}

/// `Applications` 子键必须和真实文件名一致，否则资源管理器查不到。
fn exe_file_name() -> String {
    exe_path()
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|| "rustopen.exe".to_string())
}

fn command_line() -> String {
    format!("\"{}\" \"%1\"", exe_str())
}

fn icon_line() -> String {
    format!("\"{}\",0", exe_str())
}

/// 把一条命令藏起来跑（GUI 子系统不能弹黑框）。
fn run(args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("reg");
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().map_err(|e| format!("无法执行 reg.exe：{e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(if msg.is_empty() {
        format!(
            "reg {} 失败（退出码 {:?}）",
            args.first().unwrap_or(&""),
            out.status.code()
        )
    } else {
        msg
    })
}

/// `.reg` 里的字符串值：反斜杠双写、引号转义。
fn reg_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn header() -> String {
    String::from("Windows Registry Editor Version 5.00\r\n\r\n")
}

/// 完整注册内容（右键项 + ProgID + 打开方式 + 支持类型）。
pub fn reg_text() -> String {
    let verb = format!(r"HKEY_CURRENT_USER\Software\Classes\*\shell\{VERB_NAME}");
    let progid = format!("HKEY_CURRENT_USER\\Software\\Classes\\{PROGID}");
    let app = format!(
        "HKEY_CURRENT_USER\\Software\\Classes\\Applications\\{}",
        exe_file_name()
    );
    let open = reg_escape(&command_line());
    let icon = reg_escape(&icon_line());

    let mut s = header();
    s.push_str(&format!("[{verb}]\r\n@=\"{MENU_LABEL}\"\r\n"));
    s.push_str(&format!("\"Icon\"=\"{icon}\"\r\n"));
    s.push_str("\"MultiSelectModel\"=\"Document\"\r\n\r\n");
    s.push_str(&format!("[{verb}\\command]\r\n@=\"{open}\"\r\n\r\n"));

    // 文件夹：选中目录右键 → 用 RustOpen 打开目录树
    let dir = format!(r"HKEY_CURRENT_USER\Software\Classes\Directory\shell\{VERB_NAME}");
    let dir_open = reg_escape(&format!("\"{}\" \"%1\"", exe_str()));
    s.push_str(&format!("[{dir}]\r\n@=\"在 RustOpen 中打开\"\r\n"));
    s.push_str(&format!("\"Icon\"=\"{icon}\"\r\n\r\n"));
    s.push_str(&format!("[{dir}\\command]\r\n@=\"{dir_open}\"\r\n\r\n"));

    // 文件夹背景空白处右键 → 用 %V（当前目录）打开
    let bg = format!(r"HKEY_CURRENT_USER\Software\Classes\Directory\Background\shell\{VERB_NAME}");
    let bg_open = reg_escape(&format!("\"{}\" \"%V\"", exe_str()));
    s.push_str(&format!("[{bg}]\r\n@=\"在此用 RustOpen 打开\"\r\n"));
    s.push_str(&format!("\"Icon\"=\"{icon}\"\r\n\r\n"));
    s.push_str(&format!("[{bg}\\command]\r\n@=\"{bg_open}\"\r\n\r\n"));

    s.push_str(&format!("[{progid}]\r\n@=\"RustOpen 文档\"\r\n"));
    s.push_str("\"FriendlyTypeName\"=\"RustOpen 文档\"\r\n\r\n");
    s.push_str(&format!("[{progid}\\DefaultIcon]\r\n@=\"{icon}\"\r\n\r\n"));
    s.push_str(&format!(
        "[{progid}\\shell\\open\\command]\r\n@=\"{open}\"\r\n\r\n"
    ));

    s.push_str(&format!(
        "[{app}]\r\n\"FriendlyAppName\"=\"RustOpen\"\r\n\r\n"
    ));
    s.push_str(&format!(
        "[{app}\\shell\\open\\command]\r\n@=\"{open}\"\r\n\r\n"
    ));
    s.push_str(&format!("[{app}\\SupportedTypes]\r\n"));
    for ext in SUPPORTED {
        s.push_str(&format!("\"{ext}\"=\"\"\r\n"));
    }
    s.push_str("\r\n");

    // 「打开方式」里任何类型的候选
    s.push_str("[HKEY_CURRENT_USER\\Software\\Classes\\*\\OpenWithProgids]\r\n");
    s.push_str(&format!("\"{PROGID}\"=hex(0):\r\n"));

    // 每个支持的类型也登记一次：资源管理器的「打开方式」列表按扩展名查这里，
    // 只写 `*` 时经常看不到 RustOpen。
    for ext in SUPPORTED {
        s.push_str(&format!(
            "\r\n[HKEY_CURRENT_USER\\Software\\Classes\\{ext}\\OpenWithProgids]\r\n\"{PROGID}\"=hex(0):\r\n"
        ));
    }
    s
}

fn deletion_text(include_legacy: bool) -> String {
    let mut s = header();
    for key in [
        format!(r"HKEY_CURRENT_USER\Software\Classes\*\shell\{VERB_NAME}"),
        format!(r"HKEY_CURRENT_USER\Software\Classes\Directory\shell\{VERB_NAME}"),
        format!(r"HKEY_CURRENT_USER\Software\Classes\Directory\Background\shell\{VERB_NAME}"),
        format!("HKEY_CURRENT_USER\\Software\\Classes\\{PROGID}"),
        format!(
            "HKEY_CURRENT_USER\\Software\\Classes\\Applications\\{}",
            exe_file_name()
        ),
    ] {
        s.push_str(&format!("[-{key}]\r\n"));
    }
    if include_legacy {
        for key in [
            format!(r"HKEY_CURRENT_USER\Software\Classes\*\shell\{LEGACY_VERB_NAME}"),
            format!("HKEY_CURRENT_USER\\Software\\Classes\\{LEGACY_PROGID}"),
            r"HKEY_CURRENT_USER\Software\Classes\Applications\rustnote.exe".to_string(),
        ] {
            s.push_str(&format!("[-{key}]\r\n"));
        }
    }
    // OpenWithProgids 这个键本身别人也在用，只删我们的值
    s.push_str("\r\n[HKEY_CURRENT_USER\\Software\\Classes\\*\\OpenWithProgids]\r\n");
    s.push_str(&format!("\"{PROGID}\"=-\r\n"));
    for ext in SUPPORTED {
        s.push_str(&format!(
            "\r\n[HKEY_CURRENT_USER\\Software\\Classes\\{ext}\\OpenWithProgids]\r\n\"{PROGID}\"=-\r\n"
        ));
    }
    if include_legacy {
        s.push_str(&format!("\"{LEGACY_PROGID}\"=-\r\n"));
    }
    s
}

/// 把完整注册文本写到指定路径（UTF-16LE + BOM），供手动合并或审阅。
pub fn write_reg_file_to(path: &Path) -> Result<(), String> {
    write_reg_contents(path, &reg_text()).map(|_| ())
}

/// 写成 UTF-16LE + BOM，`reg import` 才能正确处理中文菜单名。
fn write_reg_contents(path: &Path, contents: &str) -> Result<PathBuf, String> {
    let mut bytes: Vec<u8> = vec![0xFF, 0xFE];
    for unit in contents.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(path, &bytes).map_err(|e| format!("无法写入注册文件：{e}"))?;
    Ok(path.to_path_buf())
}

fn write_reg_file(contents: &str) -> Result<PathBuf, String> {
    let path = std::env::temp_dir().join(format!("rustopen-{}.reg", std::process::id()));
    write_reg_contents(&path, contents)
}

fn import(contents: &str) -> Result<(), String> {
    let path = write_reg_file(contents)?;
    let result = run(&["import", &path.to_string_lossy()]);
    let _ = std::fs::remove_file(&path);
    result.map(|_| ())
}

/// 注册右键菜单 + 打开方式。可重复调用，总是用当前 exe 路径覆盖。
pub fn install() -> Result<(), String> {
    let mut text = deletion_text(true);
    text.push_str("\r\n");
    text.push_str(&reg_text().replace(&header(), ""));
    import(&text)
}

/// 移除注册时写入的全部键（含旧名字残留）。
pub fn uninstall() -> Result<(), String> {
    import(&deletion_text(true))
}

/// 把某个扩展名默认关联到 RustOpen。
///
/// Windows 10/11 会用 `UserChoice`（带哈希）覆盖这里的设置；当系统已经记录过
/// 用户选择时，本函数只能让 RustOpen 出现在「打开方式」里，无法强改默认程序。
pub fn associate_extension(ext: &str) -> Result<(), String> {
    let ext = if ext.starts_with('.') {
        ext.to_string()
    } else {
        format!(".{ext}")
    };
    if ext.len() < 2 || ext.contains('\\') || ext.contains('/') {
        return Err(format!("无效扩展名：{ext}"));
    }
    let key = format!("HKEY_CURRENT_USER\\Software\\Classes\\{ext}");
    let mut s = header();
    s.push_str(&format!("[{key}]\r\n@=\"{PROGID}\"\r\n\r\n"));
    s.push_str(&format!(
        "[{key}\\OpenWithProgids]\r\n\"{PROGID}\"=hex(0):\r\n"
    ));
    import(&s)
}

/// 读取右键项里登记的命令行。
fn verb_command() -> Option<String> {
    let out = run(&["query", &format!("{}\\command", verb_key()), "/ve"]).ok()?;
    for line in out.lines() {
        if let Some((_, value)) = line.split_once("REG_SZ") {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

fn first_quoted(command: &str) -> Option<&str> {
    let start = command.find('"')?;
    let rest = &command[start + 1..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    };
    norm(a) == norm(b)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegState {
    /// 没有注册。
    Missing,
    /// 已注册，且指向当前 exe。
    Current,
    /// 已注册，但指向别的路径（改名/移动/换构建后的典型症状）。
    Stale(String),
}

pub fn registration_state() -> RegState {
    if !key_exists(&verb_key()) || !key_exists(&dir_verb_key()) {
        return RegState::Missing;
    }
    let Some(command) = verb_command() else {
        return RegState::Missing;
    };
    let Some(path) = first_quoted(&command) else {
        return RegState::Stale(command);
    };
    if same_path(Path::new(path), &exe_path()) {
        RegState::Current
    } else {
        RegState::Stale(path.to_string())
    }
}

fn key_exists(key: &str) -> bool {
    let mut cmd = Command::new("reg");
    cmd.args(["query", key, "/ve"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.output().map(|o| o.status.success()).unwrap_or(false)
}

pub fn is_registered() -> bool {
    registration_state() == RegState::Current
}

/// 启动时调用：注册过但路径已经失效，就用当前 exe 静默重写。
///
/// 这正是「右键 / 双击打不开」的根因修复；没有注册过则什么都不做（不打扰用户）。
pub fn heal_if_stale() -> Option<String> {
    match registration_state() {
        RegState::Stale(old) => match install() {
            Ok(()) => Some(format!("已修复过期注册：{old} → {}", exe_str())),
            Err(err) => Some(format!("注册路径已过期（{old}），自动修复失败：{err}")),
        },
        _ => None,
    }
}

/// `--doctor` 的输出：一眼看出关联为什么失效。
pub fn doctor_report() -> String {
    let exe = exe_path();
    let state = registration_state();
    let mut lines = Vec::new();
    lines.push(format!("RustOpen {}", env!("CARGO_PKG_VERSION")));
    lines.push(format!("当前程序：{}", exe.display()));
    lines.push(format!("程序存在：{}", exe.exists()));
    lines.push(match &state {
        RegState::Current => "右键菜单：已注册，指向当前程序".to_string(),
        RegState::Missing => "右键菜单：未注册（运行 --register-shell）".to_string(),
        RegState::Stale(path) => {
            format!("右键菜单：指向 {path}（该路径已失效，运行 --register-shell 修复）")
        }
    });
    lines.push(format!(
        "文件夹右键：{}",
        if key_exists(&dir_verb_key()) {
            "已注册（选中目录）"
        } else {
            "未注册（运行 --register-shell）"
        }
    ));
    lines.push(format!(
        "文件夹背景右键：{}",
        if key_exists(&dir_background_key()) {
            "已注册（目录空白处）"
        } else {
            "未注册（运行 --register-shell）"
        }
    ));
    lines.push(format!(
        "ProgID：{}",
        if key_exists(&progid_key()) {
            "已注册"
        } else {
            "未注册"
        }
    ));
    lines.push(format!(
        "打开方式条目：{}",
        if key_exists(&app_key()) {
            "已注册"
        } else {
            "未注册"
        }
    ));
    let data = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("RustOpen");
    lines.push(format!("配置目录：{}", data.display()));
    lines.push(format!(
        "配置文件：{}",
        data.join("settings.json").display()
    ));
    lines.join("\n")
}

/// 简单的系统消息框（GUI 子系统下 `println!` 没人看得见）。
pub fn message_box(text: &str) {
    #[cfg(windows)]
    {
        use std::iter::once;
        let mut wide: Vec<u16> = text.encode_utf16().chain(once(0)).collect();
        let mut title: Vec<u16> = "RustOpen".encode_utf16().chain(once(0)).collect();
        const MB_OK: u32 = 0x0000_0000;
        const MB_ICONINFORMATION: u32 = 0x0000_0040;
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                wide.as_mut_ptr(),
                title.as_mut_ptr(),
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }
    #[cfg(not(windows))]
    {
        println!("{text}");
    }
}

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(
        hwnd: *mut core::ffi::c_void,
        text: *const u16,
        caption: *const u16,
        utype: u32,
    ) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reg_text_covers_every_component() {
        let t = reg_text();
        assert!(t.starts_with("Windows Registry Editor Version 5.00"));
        assert!(t.contains(r"[HKEY_CURRENT_USER\Software\Classes\*\shell\RustOpen]"));
        assert!(t.contains(r"RustOpen\command]"));
        assert!(t.contains(r"Software\Classes\RustOpen.Document]"));
        assert!(t.contains(r"RustOpen.Document\shell\open\command]"));
        assert!(t.contains("Applications\\"));
        assert!(t.contains(r"SupportedTypes]"));
        assert!(t.contains(&format!("\"{PROGID}\"=hex(0):\r\n")));
        assert!(
            t.contains(r"Software\Classes\.md\OpenWithProgids]"),
            "per-extension OpenWithProgids missing"
        );
        assert!(t.contains(r"Software\Classes\.rs\OpenWithProgids]"));
    }

    #[test]
    fn reg_text_also_covers_folders() {
        let t = reg_text();
        assert!(
            t.contains(r"[HKEY_CURRENT_USER\Software\Classes\Directory\shell\RustOpen]"),
            "选中文件夹的右键项缺失"
        );
        assert!(t.contains(r"Directory\shell\RustOpen\command]"));
        assert!(
            t.contains(r"[HKEY_CURRENT_USER\Software\Classes\Directory\Background\shell\RustOpen]"),
            "文件夹背景右键项缺失"
        );
        assert!(t.contains("\\\"%V\\\""), "背景菜单应使用 %V");
        let d = deletion_text(false);
        assert!(d.contains(r"[-HKEY_CURRENT_USER\Software\Classes\Directory\shell\RustOpen]"));
        assert!(d.contains(
            r"[-HKEY_CURRENT_USER\Software\Classes\Directory\Background\shell\RustOpen]"
        ));
    }

    #[test]
    fn reg_text_points_at_this_exe_and_escapes_it() {
        let t = reg_text();
        let exe = exe_str().replace('\\', "\\\\");
        assert!(t.contains(&exe), "exe path not escaped: {t}");
        assert!(t.contains("\\\"%1\\\""));
    }

    #[test]
    fn supported_types_include_the_ones_we_actually_highlight() {
        for ext in [".rs", ".md", ".json", ".toml", ".py", ".cpp", ".sql"] {
            assert!(SUPPORTED.contains(&ext), "missing {ext}");
        }
    }

    #[test]
    fn deletion_text_removes_legacy_and_current() {
        let d = deletion_text(true);
        assert!(d.contains(r"[-HKEY_CURRENT_USER\Software\Classes\*\shell\RustOpen]"));
        assert!(d.contains(r"[-HKEY_CURRENT_USER\Software\Classes\RustOpen.Document]"));
        assert!(d.contains(r"[-HKEY_CURRENT_USER\Software\Classes\*\shell\RustNote]"));
        assert!(d.contains("\"RustNote.Document\"=-"));
    }

    #[test]
    fn first_quoted_picks_the_exe_from_a_command_line() {
        assert_eq!(
            first_quoted(r#""C:\Program Files\RustOpen\rustopen.exe" "%1""#),
            Some(r"C:\Program Files\RustOpen\rustopen.exe")
        );
        assert_eq!(first_quoted("no quotes"), None);
    }

    #[test]
    fn same_path_ignores_case_and_separators() {
        assert!(same_path(
            Path::new(r"C:\Tools\rustopen.exe"),
            Path::new(r"c:/tools/RustOpen.exe")
        ));
        assert!(!same_path(Path::new(r"C:\a.exe"), Path::new(r"D:\a.exe")));
    }

    #[test]
    fn associate_rejects_obviously_wrong_extensions() {
        // 只测非法输入：合法扩展名会真的改注册表，测试不碰系统状态。
        assert!(associate_extension(".a\\b").is_err());
        assert!(associate_extension(".").is_err());
        assert!(associate_extension("").is_err());
    }
}
