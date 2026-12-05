//! 全局热键：在资源管理器里选中文件后按组合键，直接把选中项交给 RustOpen。
//!
//! 两个部分：
//! 1. [`parse`] / [`format`] —— 「ctrl+alt+r」这种写法和 Win32 的 (修饰键, 虚拟键) 互转，纯逻辑，可测。
//! 2. [`GlobalHotkey`] —— 一条独立线程 `RegisterHotKey` + 消息循环，触发时用 Shell COM 读
//!    资源管理器当前选中项，再通过通道交回界面线程。

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// 修饰键集合，和 Win32 的 `MOD_*` 位值一致。
pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
pub const MOD_NOREPEAT: u32 = 0x4000;

/// 把 "ctrl+alt+r" 解析成 (修饰键位, 虚拟键码)。必须带至少一个 ctrl/alt/win。
pub fn parse(spec: &str) -> Option<(u32, u32)> {
    let mut mods = 0u32;
    let mut vk = None;
    for part in spec
        .split('+')
        .map(|p| p.trim().to_ascii_lowercase())
        .filter(|p| !p.is_empty())
    {
        match part.as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "super" | "meta" => mods |= MOD_WIN,
            other => {
                if vk.is_some() {
                    return None;
                }
                vk = Some(key_to_vk(other)?);
            }
        }
    }
    let vk = vk?;
    if mods & (MOD_CONTROL | MOD_ALT | MOD_WIN) == 0 {
        return None;
    }
    Some((mods, vk))
}

/// 规范化写法：修饰键按 ctrl+alt+shift+win 顺序，键名小写。
pub fn format(mods: u32, key: &str) -> String {
    let mut out = Vec::new();
    if mods & MOD_CONTROL != 0 {
        out.push("ctrl");
    }
    if mods & MOD_ALT != 0 {
        out.push("alt");
    }
    if mods & MOD_SHIFT != 0 {
        out.push("shift");
    }
    if mods & MOD_WIN != 0 {
        out.push("win");
    }
    out.push(key);
    out.join("+")
}

/// 校验并规范化用户输入，非法返回空串（表示「未设置」）。
pub fn normalize(spec: &str) -> String {
    let spec = spec.trim();
    if spec.is_empty() {
        return String::new();
    }
    match parse(spec) {
        Some((mods, vk)) => format(mods, &vk_to_key(vk)),
        None => String::new(),
    }
}

pub fn is_valid(spec: &str) -> bool {
    parse(spec).is_some()
}

fn key_to_vk(key: &str) -> Option<u32> {
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_alphanumeric() {
            return Some(c.to_ascii_uppercase() as u32);
        }
    }
    if let Some(num) = key.strip_prefix('f') {
        if let Ok(n) = num.parse::<u32>() {
            if (1..=24).contains(&n) {
                // VK_F1 = 0x70
                return Some(0x70 + n - 1);
            }
        }
    }
    let vk = match key {
        "space" => 0x20,
        "tab" => 0x09,
        "enter" | "return" => 0x0D,
        "escape" | "esc" => 0x1B,
        "backspace" => 0x08,
        "insert" => 0x2D,
        "delete" => 0x2E,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "," => 0xBC,
        "." => 0xBE,
        "/" => 0xBF,
        ";" => 0xBA,
        "'" => 0xDE,
        "[" => 0xDB,
        "]" => 0xDD,
        "\\" => 0xDC,
        "-" => 0xBD,
        "=" => 0xBB,
        "`" => 0xC0,
        _ => return None,
    };
    Some(vk)
}

fn vk_to_key(vk: u32) -> String {
    if (0x30..=0x39).contains(&vk) || (0x41..=0x5A).contains(&vk) {
        return char::from_u32(vk)
            .unwrap_or('?')
            .to_ascii_lowercase()
            .to_string();
    }
    if (0x70..=0x87).contains(&vk) {
        return format!("f{}", vk - 0x70 + 1);
    }
    let key = match vk {
        0x20 => "space",
        0x09 => "tab",
        0x0D => "enter",
        0x1B => "escape",
        0x08 => "backspace",
        0x2D => "insert",
        0x2E => "delete",
        0x24 => "home",
        0x23 => "end",
        0x21 => "pageup",
        0x22 => "pagedown",
        0x26 => "up",
        0x28 => "down",
        0x25 => "left",
        0x27 => "right",
        0xBC => ",",
        0xBE => ".",
        0xBF => "/",
        0xBA => ";",
        0xDE => "'",
        0xDB => "[",
        0xDD => "]",
        0xDC => "\\",
        0xBD => "-",
        0xBB => "=",
        0xC0 => "`",
        _ => "?",
    };
    key.to_string()
}

/// 一条已注册的全局热键。Drop 时注销。
pub struct GlobalHotkey {
    thread_id: u32,
    handle: Option<JoinHandle<()>>,
}

impl GlobalHotkey {
    /// 注册热键；触发时把资源管理器选中项通过 `tx` 发回。
    /// 失败原因：格式不对、被别的程序占用、线程起不来。
    pub fn start(spec: &str, tx: Sender<Vec<PathBuf>>) -> Result<Self, String> {
        let Some((mods, vk)) = parse(spec) else {
            return Err("热键格式不正确（需要 ctrl/alt/win 加一个键）".to_string());
        };
        let (ready_tx, ready_rx) = mpsc::channel::<u32>();
        let handle = thread::Builder::new()
            .name("rustopen-hotkey".to_string())
            .spawn(move || run_hotkey_thread(mods, vk, tx, ready_tx))
            .map_err(|e| format!("热键线程启动失败：{e}"))?;

        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(0) => Err("热键已被其他程序占用".to_string()),
            Ok(thread_id) => Ok(Self {
                thread_id,
                handle: Some(handle),
            }),
            Err(_) => Err("热键线程无响应".to_string()),
        }
    }
}

impl Drop for GlobalHotkey {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
            let _ = PostThreadMessageW(
                self.thread_id,
                WM_QUIT,
                Default::default(),
                Default::default(),
            );
        }
        // 线程收到 WM_QUIT 会自行退出；这里不 join，避免界面线程被卡住。
        self.handle.take();
    }
}

#[cfg(windows)]
fn run_hotkey_thread(mods: u32, vk: u32, tx: Sender<Vec<PathBuf>>, ready: Sender<u32>) {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

    const HOTKEY_ID: i32 = 0x5250; // 'RP'

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let modifiers = HOT_KEY_MODIFIERS(mods | MOD_NOREPEAT);
        if RegisterHotKey(None, HOTKEY_ID, modifiers, vk).is_err() {
            let _ = ready.send(0);
            CoUninitialize();
            return;
        }
        let _ = ready.send(GetCurrentThreadId());

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY {
                let selected = explorer_selection();
                crate::logging::info(&format!("热键触发：前台窗口选中 {} 项", selected.len()));
                if !selected.is_empty() {
                    let _ = tx.send(selected);
                }
            }
        }
        let _ = UnregisterHotKey(None, HOTKEY_ID);
        CoUninitialize();
    }
}

#[cfg(not(windows))]
fn run_hotkey_thread(_: u32, _: u32, _: Sender<Vec<PathBuf>>, ready: Sender<u32>) {
    let _ = ready.send(0);
}

/// 读取当前前台资源管理器窗口里选中的文件/文件夹。
/// 前台不是资源管理器、或没有选中项时返回空。
///
/// 先用 `ShellWindows`（标准资源管理器注册的 COM 集合），拿不到时改用 UI Automation
/// 读前台窗口的列表项——某些精简/替换 shell 的环境里 ShellWindows 是空的。
#[cfg(windows)]
pub fn explorer_selection() -> Vec<PathBuf> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetForegroundWindow, GA_ROOT};

    unsafe {
        let fg: HWND = GetAncestor(GetForegroundWindow(), GA_ROOT);
        if fg.0.is_null() {
            return Vec::new();
        }
        let mut paths = shell_selection(fg);
        if paths.is_empty() {
            paths = uia_selection(fg);
        }
        paths
    }
}

#[cfg(windows)]
unsafe fn shell_selection(fg: windows::Win32::Foundation::HWND) -> Vec<PathBuf> {
    use windows::core::Interface;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::{
        IShellFolderViewDual, IShellWindows, IWebBrowser2, ShellWindows,
    };

    let Ok(shell) = CoCreateInstance::<_, IShellWindows>(&ShellWindows, None, CLSCTX_ALL) else {
        crate::logging::warn("读取资源管理器选中项失败：无法创建 ShellWindows");
        return Vec::new();
    };
    let count = shell.Count().unwrap_or(0);
    if std::env::var_os("RUSTOPEN_SELECTION_DEBUG").is_some() {
        crate::logging::info(&format!(
            "选中项诊断：前台 hwnd={:?}，ShellWindows 数量={count}",
            fg.0
        ));
    }
    for index in 0..count {
        let Ok(dispatch) = shell.Item(&VARIANT::from(index)) else {
            continue;
        };
        let Ok(browser) = dispatch.cast::<IWebBrowser2>() else {
            continue;
        };
        // 只看前台那个窗口，避免把后台资源管理器里的选中项也打开。
        if browser.HWND().map(|h| h.0).unwrap_or(0) != fg.0 as isize {
            continue;
        }
        let Ok(document) = browser.Document() else {
            continue;
        };
        let Ok(folder) = document.cast::<IShellFolderViewDual>() else {
            continue;
        };
        let Ok(items) = folder.SelectedItems() else {
            continue;
        };
        let total = items.Count().unwrap_or(0);
        let mut paths = Vec::new();
        for i in 0..total {
            if let Ok(item) = items.Item(&VARIANT::from(i)) {
                if let Ok(path) = item.Path() {
                    let path = path.to_string();
                    if !path.is_empty() {
                        paths.push(PathBuf::from(path));
                    }
                }
            }
        }
        return paths;
    }
    Vec::new()
}

/// UI Automation 兜底：读前台窗口里被选中的列表项，用地址栏的路径拼出完整文件名。
#[cfg(windows)]
unsafe fn uia_selection(fg: windows::Win32::Foundation::HWND) -> Vec<PathBuf> {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationSelectionItemPattern, IUIAutomationValuePattern,
        TreeScope_Descendants, UIA_AutomationIdPropertyId, UIA_ControlTypePropertyId,
        UIA_ListItemControlTypeId, UIA_SelectionItemPatternId, UIA_ValuePatternId,
    };

    let Ok(automation) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_ALL)
    else {
        return Vec::new();
    };
    if !is_file_manager(fg) {
        return Vec::new();
    }
    let Ok(root) = automation.ElementFromHandle(fg) else {
        return Vec::new();
    };
    // 文件夹路径：优先解析窗口标题（Win11 的资源管理器标题就是完整路径），
    // 拿不到再退回地址栏的可读文本。
    let folder = window_folder(fg)
        .or_else(|| folder_from_breadcrumb(&automation, &root))
        .or_else(|| {
            automation
                .CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from("TextBox"))
                .ok()
                .and_then(|cond| root.FindFirst(TreeScope_Descendants, &cond).ok())
                .and_then(|el| {
                    el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                        .ok()
                })
                .and_then(|value| value.CurrentValue().ok())
                .and_then(|value| clean_address(&value.to_string()))
        });
    let Some(folder) = folder else {
        return Vec::new();
    };

    let Ok(cond) = automation.CreatePropertyCondition(
        UIA_ControlTypePropertyId,
        &VARIANT::from(UIA_ListItemControlTypeId.0),
    ) else {
        return Vec::new();
    };
    let Ok(items) = root.FindAll(TreeScope_Descendants, &cond) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    for i in 0..items.Length().unwrap_or(0) {
        let Ok(item) = items.GetElement(i) else {
            continue;
        };
        let selected = item
            .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
            .ok()
            .and_then(|pattern| pattern.CurrentIsSelected().ok())
            .map(|value| value.as_bool())
            .unwrap_or(false);
        if !selected {
            continue;
        }
        let Ok(name) = item.CurrentName() else {
            continue;
        };
        let raw = name.to_string();
        if let Some(path) = resolve_item(&folder, &raw) {
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    paths
}

/// 只对文件管理器窗口做 UIA 读取，避免在任意程序里误读列表项。
#[cfg(windows)]
fn is_file_manager(hwnd: windows::Win32::Foundation::HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;

    let mut buffer = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) };
    if len <= 0 {
        return false;
    }
    let class = String::from_utf16_lossy(&buffer[..len as usize]);
    // 常见文件管理器：资源管理器、Arke、Directory Opus、Total Commander、Files。
    matches!(
        class.as_str(),
        "CabinetWClass" | "ExploreWClass" | "ArkeWindow" | "TTOTAL_CMD"
    ) || class.eq_ignore_ascii_case("dopus.lister")
        || class.contains("FileExplorer")
}

/// Arke 之类的文件管理器把「文件名, 类型, 大小, 时间」塞进一个 Name，这里只取文件名。
#[cfg(test)]
fn display_name(raw: &str) -> String {
    let head = raw.split(", ").next().unwrap_or(raw).trim();
    if head.is_empty() {
        raw.trim().to_string()
    } else {
        head.to_string()
    }
}

/// 从地址栏面包屑（E: / 报告中心 / …）重建文件夹路径。
#[cfg(windows)]
unsafe fn folder_from_breadcrumb(
    automation: &windows::Win32::UI::Accessibility::IUIAutomation,
    root: &windows::Win32::UI::Accessibility::IUIAutomationElement,
) -> Option<PathBuf> {
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{
        TreeScope_Children, TreeScope_Descendants, UIA_ControlTypePropertyId,
        UIA_HyperlinkControlTypeId, UIA_ToolBarControlTypeId,
    };

    let bar_cond = automation
        .CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &VARIANT::from(UIA_ToolBarControlTypeId.0),
        )
        .ok()?;
    let bars = root.FindAll(TreeScope_Descendants, &bar_cond).ok()?;
    let mut bar = None;
    for i in 0..bars.Length().ok()? {
        let Ok(candidate) = bars.GetElement(i) else {
            continue;
        };
        let name = candidate
            .CurrentName()
            .map(|n| n.to_string())
            .unwrap_or_default();
        if name == "地址栏" {
            bar = Some(candidate);
            break;
        }
    }
    let bar = bar?;
    let link_cond = automation
        .CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &VARIANT::from(UIA_HyperlinkControlTypeId.0),
        )
        .ok()?;
    let links = bar.FindAll(TreeScope_Children, &link_cond).ok()?;
    let mut segments: Vec<String> = Vec::new();
    for i in 0..links.Length().ok()? {
        let Ok(kid) = links.GetElement(i) else {
            continue;
        };
        if let Ok(name) = kid.CurrentName() {
            let name = name.to_string();
            if !name.is_empty() {
                segments.push(name);
            }
        }
    }
    if segments.is_empty() {
        return None;
    }
    let first = segments[0].trim();
    if !(first.len() == 2 && first.ends_with(':')) {
        return None; // 「此电脑」「网络」这类没有盘符
    }
    let mut path = format!("{}\\", first);
    for segment in &segments[1..] {
        path.push_str(segment);
        path.push('\\');
    }
    let path = path.trim_end_matches('\\').to_string();
    Some(PathBuf::from(path))
}

/// 从资源管理器窗口标题里取出当前文件夹的完整路径。
fn window_folder(hwnd: windows::Win32::Foundation::HWND) -> Option<PathBuf> {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextLengthW, GetWindowTextW};

    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return None;
        }
        let mut buffer = vec![0u16; len as usize + 1];
        let read = GetWindowTextW(hwnd, &mut buffer);
        if read <= 0 {
            return None;
        }
        let title = String::from_utf16_lossy(&buffer[..read as usize]);
        let stem = title
            .rsplit_once(" - ")
            .map(|(head, _)| head)
            .unwrap_or(&title)
            .trim();
        if is_absolute_path(stem) {
            Some(PathBuf::from(stem))
        } else {
            None
        }
    }
}

fn is_absolute_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    if text.starts_with("\\\\") {
        return true;
    }
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

/// 地址栏文本在 UIA 里可能是「E：、RustOpen、target」，尽量还原成路径。
fn clean_address(text: &str) -> Option<PathBuf> {
    let mut cleaned = text.replace('：', ":").replace('、', "\\");
    if !cleaned.contains('\\') {
        cleaned = cleaned.replace('/', "\\");
    }
    if is_absolute_path(&cleaned) {
        Some(PathBuf::from(cleaned))
    } else {
        None
    }
}

/// 把 UI 上显示的名字还原成真实路径：先直接拼；不存在时按「去掉扩展名」匹配目录项。
fn resolve_entry(folder: &Path, name: &str) -> Option<PathBuf> {
    let direct = folder.join(name);
    if direct.exists() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(folder).ok()?;
    let mut fallback = None;
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().to_string();
        if file_name.eq_ignore_ascii_case(name) {
            return Some(path);
        }
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_default();
        if stem.eq_ignore_ascii_case(name) {
            fallback = Some(path);
        }
    }
    fallback
}

/// 列表项的名字可能带「, 类型, 大小, 时间」后缀，文件名本身也可能含逗号：
/// 从整串开始，逐段从右侧裁掉 ", xxx"，直到命中真实文件。
#[cfg(windows)]
fn resolve_item(folder: &Path, raw: &str) -> Option<PathBuf> {
    let mut candidate = raw.trim();
    loop {
        if let Some(path) = resolve_entry(folder, candidate) {
            return Some(path);
        }
        match candidate.rfind(", ") {
            Some(index) => candidate = candidate[..index].trim_end(),
            None => return None,
        }
    }
}

#[cfg(not(windows))]
pub fn explorer_selection() -> Vec<PathBuf> {
    Vec::new()
}

#[allow(dead_code)]
pub fn channel() -> (Sender<Vec<PathBuf>>, Receiver<Vec<PathBuf>>) {
    mpsc::channel()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_round_trip() {
        let (mods, vk) = parse("Ctrl+Alt+R").unwrap();
        assert_eq!(mods, MOD_CONTROL | MOD_ALT);
        assert_eq!(vk, 'R' as u32);
        assert_eq!(format(mods, &vk_to_key(vk)), "ctrl+alt+r");
        assert_eq!(normalize(" alt + CTRL + r "), "ctrl+alt+r");
    }

    #[test]
    fn strips_file_manager_metadata_from_item_names() {
        // Arke 把类型/大小/时间拼在 Name 里，只保留文件名。
        assert_eq!(
            display_name("贷后报告.pdf, WPS PDF 文档, 1.1 MB, 2026-11-06 10:54"),
            "贷后报告.pdf"
        );
        // 资源管理器的 Name 只有文件名，原样返回。
        assert_eq!(display_name("notes.md"), "notes.md");
        assert_eq!(display_name("  "), "");
    }

    #[test]
    fn requires_a_modifier() {
        assert!(parse("r").is_none());
        assert!(parse("shift+r").is_none());
        assert!(parse("ctrl+alt").is_none());
        assert_eq!(normalize("r"), "");
    }

    #[test]
    fn supports_function_and_named_keys() {
        assert_eq!(parse("ctrl+f12"), Some((MOD_CONTROL, 0x7B)));
        assert_eq!(parse("win+space"), Some((MOD_WIN, 0x20)));
        assert_eq!(normalize("ctrl+shift+pageup"), "ctrl+shift+pageup");
    }

    #[test]
    fn rejects_unknown_keys() {
        assert!(parse("ctrl+alt+nosuchkey").is_none());
        assert!(parse("ctrl+a+b").is_none());
    }

    #[test]
    fn recognises_absolute_paths() {
        assert!(is_absolute_path(r"E:\RustOpen\README.md"));
        assert!(is_absolute_path(r"\\server\share"));
        assert!(!is_absolute_path("此电脑"));
        assert!(!is_absolute_path("报告中心"));
        assert!(!is_absolute_path(r"E:"));
    }

    #[test]
    fn repairs_address_bar_text() {
        let path = clean_address("E：、RustOpen、target、ui-check").unwrap();
        assert_eq!(path, PathBuf::from(r"E:\RustOpen\target\ui-check"));
        assert!(clean_address("此电脑").is_none());
    }

    #[test]
    fn resolves_display_name_without_extension() {
        let dir = std::env::temp_dir().join(format!("rustopen-resolve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("demo.pdf");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(resolve_entry(&dir, "demo.pdf"), Some(file.clone()));
        assert_eq!(resolve_entry(&dir, "demo"), Some(file));
        assert_eq!(resolve_entry(&dir, "missing"), None);
        std::fs::remove_dir_all(&dir).ok();
    }
}


