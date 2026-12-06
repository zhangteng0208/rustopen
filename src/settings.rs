//! User settings persisted as JSON in `%APPDATA%\RustOpen\settings.json`.
//!
//! The file is intentionally forgiving: unknown keys are ignored and every
//! field has a default, so an older or hand-edited file still loads.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Colour scheme of the application chrome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiTheme {
    /// White surfaces with a vermilion accent.
    Light,
    /// Graphite surfaces with the same accent.
    Dark,
}

impl Default for UiTheme {
    fn default() -> Self {
        UiTheme::Light
    }
}

impl UiTheme {
    /// 分段按钮上的短标签；详细说明放在设置行的副标题里。
    pub fn label(self) -> &'static str {
        match self {
            UiTheme::Light => "浅色",
            UiTheme::Dark => "深色",
        }
    }

    pub fn all() -> &'static [UiTheme] {
        &[UiTheme::Light, UiTheme::Dark]
    }
}

/// Syntax palette used by the editor and by fenced code blocks in previews.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CodeTheme {
    /// 旧设置里可能还留着 `contrast`，按暖白读回来，免得整份配置被判定损坏。
    #[serde(alias = "contrast")]
    Warm,
    Solarized,
    GitHub,
    /// Dracula：自带深色画布，浅色界面下也保持原样。
    Dracula,
}

impl Default for CodeTheme {
    fn default() -> Self {
        CodeTheme::Warm
    }
}

impl CodeTheme {
    pub fn label(self) -> &'static str {
        match self {
            CodeTheme::Warm => "暖白（默认）",
            CodeTheme::Solarized => "Solarized Light",
            CodeTheme::GitHub => "GitHub Light",
            CodeTheme::Dracula => "Dracula",
        }
    }

    pub fn all() -> &'static [CodeTheme] {
        &[
            CodeTheme::Warm,
            CodeTheme::Solarized,
            CodeTheme::GitHub,
            CodeTheme::Dracula,
        ]
    }
}

/// Background painted behind an image preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ImageBackdrop {
    /// Match the editor surface.
    Plain,
    /// Alternating light squares, so transparency is visible.
    Checker,
    /// Dark canvas, useful for light artwork.
    Dark,
}

impl Default for ImageBackdrop {
    fn default() -> Self {
        ImageBackdrop::Checker
    }
}

impl ImageBackdrop {
    pub fn label(self) -> &'static str {
        match self {
            ImageBackdrop::Plain => "跟随主题",
            ImageBackdrop::Checker => "棋盘格",
            ImageBackdrop::Dark => "深色画布",
        }
    }

    pub fn all() -> &'static [ImageBackdrop] {
        &[
            ImageBackdrop::Plain,
            ImageBackdrop::Checker,
            ImageBackdrop::Dark,
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub ui_theme: UiTheme,
    pub code_theme: CodeTheme,
    /// Font family used for code, both in the editor and in previews.
    pub mono_font: String,
    pub mono_size: f32,
    /// Font family used by the rest of the interface.
    pub ui_font: String,
    pub ui_size: f32,
    pub show_line_numbers: bool,
    /// Spaces inserted for one indent level.
    pub tab_size: usize,
    /// Soft-wrap long lines in the editor.
    pub wrap: bool,
    pub image_backdrop: ImageBackdrop,
    /// Draw the outline panel the first time a document opens.
    pub outline_open: bool,
    /// Open Markdown documents in preview mode.
    pub preview_open: bool,
    pub show_whitespace: bool,
    /// Width of the Markdown preview column, in logical pixels.
    pub preview_width: f32,
    /// Auto-save dirty documents every N seconds; 0 disables it.
    pub autosave_seconds: u32,
    /// Reopen the files from the last session on startup.
    pub restore_session: bool,
    /// Reload documents silently when they change on disk and have no local edits.
    pub auto_reload: bool,
    /// Remember the last used directory for the file dialog.
    pub last_dir: String,
    /// 全局热键，例如 "ctrl+alt+r"；空串表示不注册。
    pub hotkey: String,
    /// 额外字体目录：启动时把目录里的 .ttf/.otf 交给 GPUI 字体库，
    /// 用于那些没有装进系统的字体（例如 Maple Mono NF CN）。
    pub font_dir: String,
    /// 更新清单地址。空串表示用内置的 GitHub Releases 地址。
    pub update_source: String,
    /// 启动时静默检查一次更新（只在设置里打开后才发请求）。
    pub update_on_start: bool,
    /// 上次检查到的新版本号，用来避免每次启动都提醒同一个版本。
    pub update_skipped: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            ui_theme: UiTheme::default(),
            code_theme: CodeTheme::default(),
            mono_font: "Consolas".to_string(),
            mono_size: 13.5,
            ui_font: "Segoe UI".to_string(),
            ui_size: 14.0,
            show_line_numbers: true,
            tab_size: 4,
            wrap: false,
            image_backdrop: ImageBackdrop::default(),
            outline_open: false,
            preview_open: true,
            show_whitespace: false,
            preview_width: 560.0,
            autosave_seconds: 0,
            restore_session: true,
            auto_reload: true,
            last_dir: String::new(),
            hotkey: String::new(),
            font_dir: String::new(),
            update_source: String::new(),
            update_on_start: false,
            update_skipped: String::new(),
        }
    }
}

/// Font families offered in the settings panel, filtered down to what is
/// actually installed by [`Settings::available_mono_fonts`].
pub const MONO_FONT_CHOICES: &[&str] = &[
    "Consolas",
    "Cascadia Mono",
    "Cascadia Code",
    "JetBrains Mono",
    "Fira Code",
    "Source Code Pro",
    "IBM Plex Mono",
    "Courier New",
    "Lucida Console",
];

/// Style suffixes the registry exposes as separate families; we never want
/// "Consolas Bold Italic" in a picker.
const STYLE_TOKENS: &[&str] = &[
    "bold",
    "italic",
    "oblique",
    "light",
    "semilight",
    "semibold",
    "demibold",
    "extrabold",
    "extralight",
    "black",
    "thin",
    "medium",
    "med",
    "regular",
    "reg",
    "ret",
    "semibd",
    "sembd",
    "semib",
    "semilt",
    "lt",
    "bk",
    "propo",
    "condensed",
    "narrow",
    "heavy",
];

fn looks_monospaced(family: &str) -> bool {
    let lower = family.to_lowercase();
    // Word-level match first: "Monotype Corsiva" must not pass just because
    // its name happens to contain the letters "mono".
    let words: Vec<&str> = lower
        .split(|c: char| c == ' ' || c == '-' || c == '_' || c == '+')
        .filter(|word| !word.is_empty())
        .collect();
    const MONO_WORDS: &[&str] = &["mono", "monospace", "code", "console", "coding", "terminal"];
    if words.iter().any(|word| MONO_WORDS.contains(word)) {
        return true;
    }
    // Substring match is safe for these unmistakable brand names.
    const BRANDS: &[&str] = &[
        "consol",
        "courier",
        "menlo",
        "monaco",
        "cascadia",
        "fira",
        "jetbrains",
        "inconsolata",
        "proggy",
        "sarasa",
        "等距",
        "编程",
        "hack nerd",
        "nerd font mono",
    ];
    BRANDS.iter().any(|brand| lower.contains(brand))
}

fn has_style_variant(family: &str) -> bool {
    // "Courier 10,12,15" style bitmap aliases are never what anyone wants.
    if family.contains(',') {
        return true;
    }
    let lower = family.to_lowercase();
    lower
        .split(|c: char| c == ' ' || c == '-' || c == '_')
        .any(|word| !word.is_empty() && STYLE_TOKENS.contains(&word))
}

fn appdata_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

pub fn settings_path() -> PathBuf {
    crate::paths::settings_path()
}

/// 改名（RustNote → RustOpen）后的配置迁移：把旧目录整体搬到新目录。
///
/// 只在「新目录还不存在、旧目录存在」时动手，所以只跑一次；`rename` 跨卷或
/// 被占用失败时退化成只复制 `settings.json`，宁可少搬也不要覆盖新配置。
fn adopt_legacy_settings_dir() {
    let base = appdata_dir();
    let old = base.join("RustNote");
    let new = base.join("RustOpen");
    if new.exists() || !old.exists() {
        return;
    }
    if std::fs::rename(&old, &new).is_ok() {
        return;
    }
    let _ = std::fs::create_dir_all(&new);
    let _ = std::fs::copy(old.join("settings.json"), new.join("settings.json"));
}

impl Settings {
    pub fn load() -> Settings {
        adopt_legacy_settings_dir();
        let path = settings_path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Settings::default();
        };
        match serde_json::from_str::<Settings>(&text) {
            Ok(mut settings) => {
                settings.sanitize();
                settings
            }
            Err(err) => {
                // 手改坏的配置不要静默丢掉：留一份 .bak，方便用户找回自己的设置。
                let backup = path.with_extension("json.bak");
                let _ = std::fs::copy(&path, &backup);
                crate::logging::warn(&format!(
                    "settings: {} 解析失败（{err}），已备份到 {}",
                    path.display(),
                    backup.display()
                ));
                Settings::default()
            }
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = settings_path();
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // 原子写：崩溃时最多留下 .tmp，不会把配置写成半截。
        crate::io::atomic_write(&path, text.as_bytes())
    }

    /// Clamp values that would make the UI unusable if edited by hand.
    pub fn sanitize(&mut self) {
        self.mono_size = self.mono_size.clamp(9.0, 32.0);
        self.ui_size = self.ui_size.clamp(10.0, 22.0);
        self.tab_size = self.tab_size.clamp(1, 8);
        self.preview_width = self.preview_width.clamp(320.0, 1200.0);
        self.autosave_seconds = self.autosave_seconds.min(600);
        if self.mono_font.trim().is_empty() {
            self.mono_font = Settings::default().mono_font;
        }
        if self.ui_font.trim().is_empty() {
            self.ui_font = Settings::default().ui_font;
        }
        self.hotkey = crate::hotkey::normalize(&self.hotkey);
        // 更新源是用户手填的，只接受 http/https；写错时回落内置地址，
        // 而不是让 WinHTTP 报一个看不懂的错误。
        let source = self.update_source.trim().to_string();
        self.update_source = if source.is_empty()
            || source.starts_with("https://")
            || source.starts_with("http://")
        {
            source
        } else {
            crate::logging::warn(&format!("更新源必须是 http(s) 地址，忽略：{source}"));
            String::new()
        };
        self.update_skipped = self.update_skipped.trim().to_string();
    }

    /// Monospace families installed on this machine, always including the
    /// configured one so the picker never shows a blank row.
    ///
    /// Listing every installed family was a mistake: the registry reports
    /// "Arial Bold", "Arial Bold Italic" and friends, which are useless for
    /// code. We keep the curated [`MONO_FONT_CHOICES`] first, then any other
    /// family whose name looks monospaced, and drop style variants.
    pub fn available_mono_fonts(&self) -> Vec<String> {
        let installed = sysfont::installed_families();
        let lookup = |name: &str| {
            installed
                .iter()
                .find(|f| f.eq_ignore_ascii_case(name))
                .cloned()
        };

        let mut out: Vec<String> = Vec::new();
        let push = |name: String, out: &mut Vec<String>| {
            if !out.iter().any(|f| f.eq_ignore_ascii_case(&name)) {
                out.push(name);
            }
        };

        for name in MONO_FONT_CHOICES {
            if let Some(found) = lookup(name) {
                push(found, &mut out);
            }
        }

        let mut extra: Vec<String> = installed
            .iter()
            .filter(|f| looks_monospaced(f))
            .filter(|f| !has_style_variant(f))
            .cloned()
            .collect();
        extra.sort_by_key(|f| f.to_lowercase());
        for family in extra {
            push(family, &mut out);
        }

        push(self.mono_font.clone(), &mut out);
        out
    }
}

/// Reads the machine's font list once. Kept in its own module so both the
/// settings panel and tests can use it without a window.
pub mod sysfont {
    use std::sync::OnceLock;

    static FAMILIES: OnceLock<Vec<String>> = OnceLock::new();

    pub fn installed_families() -> Vec<String> {
        FAMILIES.get_or_init(read_families).clone()
    }

    #[cfg(windows)]
    fn read_families() -> Vec<String> {
        // 注册表是最便宜的来源，不需要额外 crate。两个 hive 都要查：
        // Windows 10 1809 起「为当前用户安装」的字体会写进 HKCU，
        // 只查 HKLM 会让 JetBrains Mono / Cascadia 这类常见选择凭空消失。
        let mut names: Vec<String> = Vec::new();
        for key in [
            r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts",
            r"HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts",
        ] {
            for family in query_family_names(key) {
                if !names.iter().any(|n| n.eq_ignore_ascii_case(&family)) {
                    names.push(family);
                }
            }
        }
        if names.is_empty() {
            fallback()
        } else {
            names
        }
    }

    #[cfg(windows)]
    fn query_family_names(key: &str) -> Vec<String> {
        let output = std::process::Command::new("reg")
            .args(["query", key])
            .creation_flags_no_window()
            .output();
        let Ok(output) = output else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut names = Vec::new();
        for line in text.lines() {
            let Some((name, _)) = line.split_once("REG_SZ") else {
                continue;
            };
            // "Consolas (TrueType)" -> "Consolas"
            let family = name
                .trim()
                .split(" (")
                .next()
                .unwrap_or_default()
                .trim()
                .to_string();
            if !family.is_empty() {
                names.push(family);
            }
        }
        names
    }

    #[cfg(not(windows))]
    fn read_families() -> Vec<String> {
        fallback()
    }

    fn fallback() -> Vec<String> {
        vec![
            "Consolas".to_string(),
            "Courier New".to_string(),
            "Segoe UI".to_string(),
        ]
    }

    trait NoWindow {
        fn creation_flags_no_window(&mut self) -> &mut Self;
    }

    impl NoWindow for std::process::Command {
        fn creation_flags_no_window(&mut self) -> &mut Self {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                self.creation_flags(0x0800_0000);
            }
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_roundtrip_through_json() {
        let text = serde_json::to_string(&Settings::default()).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back, Settings::default());
    }

    #[test]
    fn partial_file_keeps_defaults_for_missing_keys() {
        let s: Settings =
            serde_json::from_str(r#"{"mono_font":"Fira Code","mono_size":16.0}"#).unwrap();
        assert_eq!(s.mono_font, "Fira Code");
        assert_eq!(s.mono_size, 16.0);
        assert!(s.show_line_numbers);
        assert_eq!(s.tab_size, 4);
    }

    #[test]
    fn unknown_theme_names_are_rejected_but_known_ones_parse() {
        let s: Settings = serde_json::from_str(r#"{"code_theme":"solarized"}"#).unwrap();
        assert_eq!(s.code_theme, CodeTheme::Solarized);
        let s: Settings = serde_json::from_str(r#"{"code_theme":"dracula"}"#).unwrap();
        assert_eq!(s.code_theme, CodeTheme::Dracula);
        assert!(serde_json::from_str::<Settings>(r#"{"code_theme":"nord"}"#).is_err());
    }

    #[test]
    fn retired_contrast_theme_reads_back_as_warm() {
        // 「高对比」已下线，老配置里写的 contrast 不能把整份设置变成损坏文件。
        let s: Settings = serde_json::from_str(r#"{"code_theme":"contrast","tab_size":8}"#).unwrap();
        assert_eq!(s.code_theme, CodeTheme::Warm);
        assert_eq!(s.tab_size, 8);
    }

    #[test]
    fn code_theme_menu_drops_contrast() {
        let labels: Vec<_> = CodeTheme::all().iter().map(|t| t.label()).collect();
        assert_eq!(
            labels,
            vec!["暖白（默认）", "Solarized Light", "GitHub Light", "Dracula"]
        );
    }

    #[test]
    fn sanitize_clamps_hostile_values() {
        let mut s = Settings {
            mono_size: 400.0,
            ui_size: 1.0,
            tab_size: 0,
            mono_font: "  ".to_string(),
            ..Settings::default()
        };
        s.sanitize();
        assert_eq!(s.mono_size, 32.0);
        assert_eq!(s.ui_size, 10.0);
        assert_eq!(s.tab_size, 1);
        assert_eq!(s.mono_font, "Consolas");
    }

    #[test]
    fn new_layout_settings_have_sane_defaults_and_clamps() {
        let mut s = Settings {
            preview_width: 5000.0,
            autosave_seconds: 99_999,
            ..Settings::default()
        };
        s.sanitize();
        assert_eq!(s.preview_width, 1200.0);
        assert_eq!(s.autosave_seconds, 600);
        assert!(s.restore_session);
    }

    #[test]
    fn missing_new_keys_fall_back_to_defaults() {
        let s: Settings = serde_json::from_str(r#"{"wrap":true}"#).unwrap();
        assert!(s.wrap);
        assert_eq!(s.preview_width, 560.0);
        assert_eq!(s.autosave_seconds, 0);
    }

    #[test]
    fn configured_font_stays_selectable() {
        let s = Settings {
            mono_font: "My Private Mono".to_string(),
            ..Settings::default()
        };
        let fonts = s.available_mono_fonts();
        assert!(fonts.iter().any(|f| f == "My Private Mono"));
    }
}

