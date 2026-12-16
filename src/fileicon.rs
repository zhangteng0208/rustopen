//! 侧栏文件图标：按文件名挑一个 Nerd Font 字形。
//!
//! 只认文件名，不读内容，也不看大小。字形全在 Unicode 私有区，只有被
//! Nerd Font 补丁过的字体才有这些字，所以侧栏那一列必须单独指定等宽
//! 字体族，不能跟着界面字体（Segoe UI 之类）走，否则全是豆腐块。

/// 认不出类型的文件用它：一个空文档。
pub const DEFAULT: &str = "\u{f016}";

/// 按文件名给出图标。`name` 只取最后一段，不含路径。
pub fn glyph(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if let Some(icon) = named(&lower) {
        return icon;
    }
    let ext = lower.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    extension(ext)
}

/// 没有扩展名、但一眼能认出来的文件。
fn named(name: &str) -> Option<&'static str> {
    Some(match name {
        "cargo.toml" | "cargo.lock" => "\u{e7a8}",
        "license" | "license.md" | "license.txt" => "\u{f0fc}",
        "readme" => "\u{f48a}",
        _ => return None,
    })
}

/// 图标颜色，`0xRRGGBB`。
///
/// 借的是 VS Code 那套 `vscode-icons` 的调子：一种语言一个固定色，
/// 认得出是哪种文件就行。它只作用于图标这一列，不进主题体系——换主题时
/// 文件名、背景、选区仍然跟着主题走，只有图标保持自己的颜色。
pub fn color(name: &str) -> u32 {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    match ext {
        "rs" => 0xDEA584,
        "py" | "pyw" => 0xFFD43B,
        "js" | "mjs" | "cjs" => 0xF1E05A,
        "ts" | "tsx" => 0x4B8BE0,
        "go" => 0x00ADD8,
        "c" | "h" => 0x599EFF,
        "cc" | "cpp" | "cxx" | "hpp" | "hh" => 0xF34B7D,
        "java" => 0xCC3E44,
        "rb" => 0xCC342D,
        "php" => 0x8F94D8,
        "html" | "htm" | "xhtml" => 0xE44D26,
        "css" | "scss" | "sass" | "less" => 0x42A5F5,
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd" => 0x89E051,
        "json" | "json5" => 0xD9D24A,
        "toml" | "yml" | "yaml" | "ini" | "conf" | "cfg" | "env" | "xml" | "plist" => 0xD08B4A,
        "lock" => 0xF5C542,
        "md" | "markdown" => 0x5FA8D3,
        "txt" | "text" => 0x9CA3AF,
        "pdf" => 0xDC5B5B,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" | "svg" => 0xC792EA,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => 0xE4A76F,
        "mp4" | "mkv" | "mov" | "webm" | "avi" => 0xC77DBB,
        "exe" | "dll" | "sys" | "msi" => 0x93A3B8,
        "zip" | "gz" | "tgz" | "xz" | "7z" | "rar" | "tar" => 0xC48B54,
        _ => 0x9CA3AF,
    }
}

fn extension(ext: &str) -> &'static str {
    match ext {
        // 代码
        "rs" => "\u{e7a8}",
        "py" | "pyw" => "\u{e73c}",
        "js" | "mjs" | "cjs" => "\u{e74e}",
        "ts" | "tsx" => "\u{e628}",
        "go" => "\u{e627}",
        "c" | "h" => "\u{e61e}",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" => "\u{e61d}",
        "java" => "\u{e738}",
        "rb" => "\u{e739}",
        "php" => "\u{e73d}",
        "html" | "htm" | "xhtml" => "\u{e736}",
        "css" | "scss" | "sass" | "less" => "\u{e749}",
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd" => "\u{e795}",
        // 配置与数据
        "json" | "json5" => "\u{e60b}",
        "toml" | "yml" | "yaml" | "ini" | "conf" | "cfg" | "env" => "\u{e6b2}",
        "xml" | "plist" => "\u{e6b2}",
        "lock" => "\u{f023}",
        // 文档
        "md" | "markdown" => "\u{e73e}",
        "txt" | "text" => "\u{f15c}",
        "pdf" => "\u{f1c1}",
        // 媒体与二进制
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" => "\u{f1c5}",
        "svg" => "\u{f1c5}",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => "\u{f1c7}",
        "mp4" | "mkv" | "mov" | "webm" | "avi" => "\u{f1c8}",
        "exe" | "dll" | "sys" | "msi" => "\u{f17a}",
        "zip" | "gz" | "tgz" | "xz" | "7z" | "rar" | "tar" => "\u{f410}",
        _ => DEFAULT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_decides_the_icon() {
        assert_eq!(glyph("main.rs"), "\u{e7a8}");
        assert_eq!(glyph("ui.rs"), "\u{e7a8}");
        assert_eq!(glyph("script.py"), "\u{e73c}");
        assert_eq!(glyph("notes.md"), "\u{e73e}");
        assert_eq!(glyph("config.json"), "\u{e60b}");
        assert_eq!(glyph("Cargo.toml"), "\u{e7a8}");
    }

    #[test]
    fn upper_case_extension_still_matches() {
        assert_eq!(glyph("photo.PNG"), "\u{f1c5}");
        assert_eq!(glyph("README.MD"), "\u{e73e}");
    }

    #[test]
    fn names_without_extension_still_work() {
        assert_eq!(glyph("LICENSE"), "\u{f0fc}");
        assert_eq!(glyph("Dockerfile"), DEFAULT);
    }

    #[test]
    fn unknown_extension_falls_back_to_document() {
        assert_eq!(glyph("mystery.zzz"), DEFAULT);
        assert_eq!(glyph("no-ext"), DEFAULT);
    }
}
