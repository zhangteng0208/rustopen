//! User settings persisted as JSON in `%APPDATA%\RustOpen\settings.json`.
//!
//! The file is intentionally forgiving: unknown keys are ignored and every
//! field has a default, so an older or hand-edited file still loads.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Syntax palette used by the editor and by fenced code blocks in previews.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CodeTheme {
    /// 旧设置里可能还留着 `contrast`，按暖白读回来，免得整份配置被判定损坏。
    #[serde(alias = "contrast")]
    Warm,
    /// Claude：奶油画布 + 珊瑚关键字，跟着 Anthropic 品牌色板走。
    Claude,
    /// Apple：纯白画布 + Action Blue 关键字，只用蓝色与灰阶。
    Apple,
    /// SpaceX：纯黑画布 + 白字，只有明度层次，没有色相。
    #[serde(rename = "spacex", alias = "space-x")]
    SpaceX,
    /// DeepSeek：白纸画布 + 钴蓝关键字，跟着官网那套蓝走。
    #[serde(rename = "deepseek", alias = "deep-seek")]
    DeepSeek,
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
            CodeTheme::Claude => "Claude",
            CodeTheme::Apple => "Apple",
            CodeTheme::SpaceX => "SpaceX",
            CodeTheme::DeepSeek => "DeepSeek",
            CodeTheme::Solarized => "Solarized Light",
            CodeTheme::GitHub => "GitHub Light",
            CodeTheme::Dracula => "Dracula",
        }
    }

    pub fn all() -> &'static [CodeTheme] {
        &[
            CodeTheme::Warm,
            CodeTheme::Claude,
            CodeTheme::Apple,
            CodeTheme::SpaceX,
            CodeTheme::DeepSeek,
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
    /// 点窗口关闭按钮时只最小化、保留在后台。
    ///
    /// 全局热键由本进程注册（`RegisterHotKey`），进程一退热键就消失；
    /// 关窗即退出会让「选中文件按热键打开」在没有窗口时全部失效，
    /// 所以默认开启。真正的退出走菜单「退出」/ Ctrl+Q。
    pub run_in_background: bool,
    /// 用户已经选择过「关闭窗口」的默认行为；首次关闭时给一次可记住的选择。
    pub tray_close_ack: bool,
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
            run_in_background: true,
            tray_close_ack: false,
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
        self.update_source =
            if source.is_empty() || source.starts_with("https://") || source.starts_with("http://")
            {
                source
            } else {
                crate::logging::warn(&format!("更新源必须是 http(s) 地址，忽略：{source}"));
                String::new()
            };
        self.update_skipped = self.update_skipped.trim().to_string();
    }

    /// 系统里装着的每一个字体家族（中文系统上就是「微软雅黑」这类名字本身），
    /// 等宽与常见编程字体排在最前，其余按字母序 —— 设置页的字体下拉就用它。
    pub fn available_fonts(&self) -> Vec<String> {
        let faces = sysfont::installed();
        let mut out: Vec<String> = Vec::new();
        let push = |name: &str, out: &mut Vec<String>| {
            let name = name.trim();
            if !name.is_empty() && !out.iter().any(|f| f.eq_ignore_ascii_case(name)) {
                out.push(name.to_string());
            }
        };

        // 已知编程字体先按固定顺序出现，再补其它等宽字体。
        for name in MONO_FONT_CHOICES {
            if let Some(face) = faces.iter().find(|f| f.family.eq_ignore_ascii_case(name)) {
                push(&face.family, &mut out);
            }
        }
        let mut monospaced: Vec<&str> = faces
            .iter()
            .filter(|face| face.monospaced)
            .map(|face| face.family.as_str())
            .filter(|family| {
                !MONO_FONT_CHOICES
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(family))
            })
            .collect();
        monospaced.sort_by_key(|f| f.to_lowercase());
        for family in monospaced {
            push(family, &mut out);
        }

        let mut rest: Vec<&str> = faces
            .iter()
            .filter(|face| !face.monospaced)
            .map(|face| face.family.as_str())
            .filter(|family| !has_style_variant(family))
            .collect();
        rest.sort_by_key(|f| f.to_lowercase());
        for family in rest {
            push(family, &mut out);
        }

        // 配置文件里手写的字体名、以及当前选择，永远要能在下拉里找到。
        push(&self.mono_font.clone(), &mut out);
        push(&self.ui_font.clone(), &mut out);
        out
    }
}

/// Reads the machine's current font list. Kept in its own module so both the
/// settings panel and tests can use it without a window.
pub mod sysfont {
    /// One installed font family, as Windows itself reports it.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Face {
        pub family: String,
        /// `true` when every glyph has the same advance width.
        pub monospaced: bool,
    }

    /// Every family installed for this user, in the order Windows hands them
    /// over. Style variants ("Arial Bold") are already collapsed by GDI, which
    /// reports one entry per family and puts the style in a separate field.
    /// 每次重新枚举，安装字体后重扫设置即可看到新家族。
    pub fn installed() -> Vec<Face> {
        read_faces()
    }

    #[allow(dead_code)]
    pub fn installed_monospaced() -> Vec<String> {
        installed()
            .into_iter()
            .filter(|face| face.monospaced)
            .map(|face| face.family)
            .collect()
    }

    #[cfg(windows)]
    fn read_faces() -> Vec<Face> {
        use windows::Win32::Foundation::LPARAM;
        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleDC, DeleteDC, EnumFontFamiliesExW, DEFAULT_CHARSET, LOGFONTW,
            TEXTMETRICW,
        };

        // GDI 回调拿到的家族名是 Unicode 的（中文系统上就是「微软雅黑」这类
        // 本地化名），顺带还能从 TEXTMETRICW 里看出是不是等宽 —— 比读注册表
        // 再猜名字靠谱得多：`reg query` 的输出是 OEM 代码页，中文家族名会
        // 被解成乱码。
        unsafe extern "system" fn collect(
            logfont: *const LOGFONTW,
            metric: *const TEXTMETRICW,
            font_type: u32,
            lparam: LPARAM,
        ) -> i32 {
            let faces = unsafe { &mut *(lparam.0 as *mut Vec<Face>) };
            // 0x0004 = TRUETYPE_FONTTYPE（OpenType/CFF 也走这一档）。只保留它，
            // System / Terminal / Fixedsys 这些点阵字体，以及 Modern / Roman /
            // Script 这类老式矢量字体，都不支持 Unicode，不该出现在选择器里。
            if font_type & 0x0004 == 0 {
                return 1;
            }
            let name = unsafe { &(*logfont).lfFaceName };
            let len = name.iter().position(|c| *c == 0).unwrap_or(name.len());
            let family = String::from_utf16_lossy(&name[..len]).trim().to_string();
            // 带 @ 前缀的是竖排版本的别名，同一个字体而已。
            if family.is_empty() || family.starts_with('@') {
                return 1;
            }
            // TMPF_FIXED_PITCH（0x01）的名字是反的：置位表示**不是**等宽。
            let monospaced = unsafe { (*metric).tmPitchAndFamily.0 } & 0x01 == 0;
            if !faces
                .iter()
                .any(|f: &Face| f.family.eq_ignore_ascii_case(&family))
            {
                faces.push(Face { family, monospaced });
            }
            1 // 继续枚举
        }

        let mut faces: Vec<Face> = Vec::new();
        unsafe {
            let hdc = CreateCompatibleDC(None);
            if hdc.is_invalid() {
                return registry_faces();
            }
            let mut logfont = LOGFONTW::default();
            logfont.lfCharSet = DEFAULT_CHARSET;
            let _: i32 = EnumFontFamiliesExW(
                hdc,
                &logfont,
                Some(collect),
                LPARAM(&mut faces as *mut Vec<Face> as isize),
                0,
            );
            let _ = DeleteDC(hdc);
        }
        if faces.is_empty() {
            registry_faces()
        } else {
            faces
        }
    }

    /// Fallback for the rare machine where GDI enumeration comes back empty.
    /// 注册表数值名里的中文在管道下是 OEM 代码页，这里只用 ASCII 家族名，
    /// 中文字体留给 GDI 那条主路径。
    #[cfg(windows)]
    fn registry_faces() -> Vec<Face> {
        let mut faces: Vec<Face> = Vec::new();
        for key in [
            r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts",
            r"HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts",
        ] {
            for family in query_family_names(key) {
                if !faces
                    .iter()
                    .any(|face: &Face| face.family.eq_ignore_ascii_case(&family))
                {
                    let monospaced = super::looks_monospaced(&family);
                    faces.push(Face { family, monospaced });
                }
            }
        }
        if faces.is_empty() {
            Face::fallback()
        } else {
            faces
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
    fn read_faces() -> Vec<Face> {
        Face::fallback()
    }

    impl Face {
        fn fallback() -> Vec<Face> {
            vec![
                Face {
                    family: "Consolas".to_string(),
                    monospaced: true,
                },
                Face {
                    family: "Courier New".to_string(),
                    monospaced: true,
                },
                Face {
                    family: "Segoe UI".to_string(),
                    monospaced: false,
                },
            ]
        }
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
        let s: Settings =
            serde_json::from_str(r#"{"code_theme":"contrast","tab_size":8}"#).unwrap();
        assert_eq!(s.code_theme, CodeTheme::Warm);
        assert_eq!(s.tab_size, 8);
    }

    #[test]
    fn code_theme_menu_drops_contrast() {
        let labels: Vec<_> = CodeTheme::all().iter().map(|t| t.label()).collect();
        assert_eq!(
            labels,
            vec![
                "暖白（默认）",
                "Claude",
                "Apple",
                "SpaceX",
                "DeepSeek",
                "Solarized Light",
                "GitHub Light",
                "Dracula"
            ]
        );
    }

    #[test]
    fn every_code_theme_round_trips() {
        for theme in CodeTheme::all() {
            let text = serde_json::to_string(&theme).unwrap();
            let back: CodeTheme = serde_json::from_str(&text).unwrap();
            assert_eq!(back, *theme, "代码配色 {theme:?} 必须能原样存盘并读回");
        }
        let spacex: Settings = serde_json::from_str(r#"{"code_theme":"space-x"}"#).unwrap();
        assert_eq!(spacex.code_theme, CodeTheme::SpaceX);
    }

    #[test]
    fn retired_ui_theme_key_is_ignored_and_not_written_back() {
        // 主题模式已取消：老配置里的 ui_theme（无论哪个名字）都被忽略，
        // 其余设置照常读出，下一次保存不再写回这个键。
        for json in [
            r#"{"ui_theme":"apple","code_theme":"apple","tab_size":2}"#,
            r#"{"ui_theme":"claude","code_theme":"claude"}"#,
            r#"{"ui_theme":"spacex","code_theme":"spacex"}"#,
            r#"{"ui_theme":"deepseek","code_theme":"deepseek"}"#,
            r#"{"ui_theme":"light","code_theme":"warm"}"#,
            r#"{"ui_theme":"dark","code_theme":"dracula"}"#,
            r#"{"ui_theme":"anything-else","mono_size":15.0}"#,
        ] {
            let s: Settings = serde_json::from_str(json)
                .unwrap_or_else(|e| panic!("老配置 {json} 应当照常加载：{e}"));
            let text = serde_json::to_string(&s).unwrap();
            assert!(!text.contains("ui_theme"), "取消后的键不该再写回：{text}");
        }
        let s: Settings =
            serde_json::from_str(r#"{"ui_theme":"apple","code_theme":"apple","tab_size":2}"#)
                .unwrap();
        assert_eq!(s.code_theme, CodeTheme::Apple);
        assert_eq!(s.tab_size, 2);
        let default = serde_json::to_string(&Settings::default()).unwrap();
        assert!(!default.contains("ui_theme"));
        assert!(default.contains("\"code_theme\":\"warm\""));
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
            ui_font: "My Private UI".to_string(),
            ..Settings::default()
        };
        let fonts = s.available_fonts();
        assert!(fonts.iter().any(|f| f == "My Private Mono"));
        assert!(fonts.iter().any(|f| f == "My Private UI"));
    }

    #[test]
    fn installed_fonts_come_from_the_system() {
        let faces = sysfont::installed();
        assert!(!faces.is_empty(), "至少要拿到回退列表");
        assert!(
            faces.iter().any(|face| face.monospaced),
            "系统里应该至少有一个等宽字体：{:?}",
            faces.iter().map(|f| &f.family).collect::<Vec<_>>()
        );
        println!("读到 {} 个字体家族", faces.len());
        for face in faces.iter().take(8) {
            println!("  {} (等宽={})", face.family, face.monospaced);
        }
        // 中文系统的字体必须按名字原样出现（注册表路径会把它解成乱码）。
        let cjk: Vec<&String> = faces
            .iter()
            .map(|face| &face.family)
            .filter(|family| {
                family
                    .chars()
                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
            })
            .collect();
        println!("中文家族 {} 个：{:?}", cjk.len(), cjk);
        assert!(
            faces.iter().all(|face| !face.family.contains('\u{fffd}')),
            "字体名里不该出现替换字符（编码解错了）"
        );
    }

    #[test]
    fn available_fonts_lists_every_installed_family_once() {
        let s = Settings::default();
        let fonts = s.available_fonts();
        assert!(
            fonts.len() > 3,
            "应该读到整张系统字体表，实际只有 {fonts:?}"
        );
        let unique: std::collections::HashSet<_> = fonts.iter().map(|f| f.to_lowercase()).collect();
        assert_eq!(unique.len(), fonts.len(), "候选里不能有重复家族");
        // 当前选择永远在列表里，否则下拉会显示空白。
        assert!(fonts.iter().any(|f| f == &s.mono_font));
        assert!(fonts.iter().any(|f| f == &s.ui_font));
    }

    #[test]
    fn every_cjk_family_reaches_the_picker() {
        let faces = sysfont::installed();
        let cjk: Vec<String> = faces
            .iter()
            .map(|face| face.family.clone())
            .filter(|family| {
                family
                    .chars()
                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
            })
            .collect();
        if cjk.is_empty() {
            return; // 非中文系统，没什么可查的
        }
        let picked = Settings::default().available_fonts();
        let missing: Vec<&String> = cjk
            .iter()
            .filter(|family| !picked.iter().any(|name| name == *family))
            .collect();
        // 「微软雅黑 Light」这类样式变体本来就会被合并掉，其余必须都能选。
        assert!(
            missing.iter().all(|family| has_style_variant(family)),
            "这些中文字体没进下拉：{missing:?}"
        );
    }
}
