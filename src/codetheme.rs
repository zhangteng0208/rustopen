//! Syntax palettes shipped with RustOpen.
//!
//! The JSON follows Zed's highlight-theme shape, which is what
//! `gpui-component` deserializes into `HighlightTheme`:
//!
//! ```json
//! { "name": "...", "appearance": "light", "style": { "editor.background": "#fff", "syntax": { "keyword": { "color": "#..." } } } }
//! ```

use crate::settings::CodeTheme;

struct Palette {
    bg: &'static str,
    fg: &'static str,
    active_line: &'static str,
    line_number: &'static str,
    active_line_number: &'static str,
    gutter: &'static str,
    keyword: &'static str,
    type_: &'static str,
    function: &'static str,
    string: &'static str,
    number: &'static str,
    comment: &'static str,
    constant: &'static str,
    operator: &'static str,
    property: &'static str,
    tag: &'static str,
    title: &'static str,
    punctuation: &'static str,
    /// 调色板自带深色画布：不跟随界面主题，也不做提亮处理。
    self_canvas: bool,
}

const WARM: Palette = Palette {
    bg: "#FFFFFF",
    fg: "#1F2328",
    active_line: "#FAFBFC",
    line_number: "#8C939E",
    active_line_number: "#1F2328",
    gutter: "#FCFDFE",
    keyword: "#8B3AB8",
    type_: "#1F6FB2",
    function: "#00695C",
    string: "#2E7D32",
    number: "#B45309",
    comment: "#767E89",
    constant: "#B45309",
    operator: "#4B5563",
    property: "#1F6FB2",
    tag: "#A02718",
    title: "#0B5C8A",
    punctuation: "#6B727D",
    self_canvas: false,
};

const SOLARIZED: Palette = Palette {
    bg: "#FDF6E3",
    fg: "#4A5A60",
    active_line: "#F5EDD8",
    line_number: "#A3AFAD",
    active_line_number: "#4A5A60",
    gutter: "#FBF3E0",
    keyword: "#859900",
    type_: "#B58900",
    function: "#268BD2",
    string: "#2AA198",
    number: "#D33682",
    comment: "#93A1A1",
    constant: "#CB4B16",
    operator: "#6C71C4",
    property: "#268BD2",
    tag: "#CB4B16",
    title: "#268BD2",
    punctuation: "#93A1A1",
    self_canvas: false,
};

const GITHUB: Palette = Palette {
    bg: "#FFFFFF",
    fg: "#1F2328",
    active_line: "#F6F8FA",
    line_number: "#8C959F",
    active_line_number: "#1F2328",
    gutter: "#FBFCFD",
    keyword: "#CF222E",
    type_: "#953800",
    function: "#8250DF",
    string: "#0A3069",
    number: "#0550AE",
    comment: "#6E7781",
    constant: "#0550AE",
    operator: "#CF222E",
    property: "#0550AE",
    tag: "#116329",
    title: "#0550AE",
    punctuation: "#6E7781",
    self_canvas: false,
};

/// Dracula 1.2.5 的配色，取自 dracula/highlightjs 的 `dracula.css`：
/// 关键字 #FF79C6、函数 #50FA7B、字符串 #F1FA8C、数字 #BD93F9、
/// 类型/内置 #8BE9FD、注释 #6272A4，画布 #282A36。
const DRACULA: Palette = Palette {
    bg: "#282A36",
    fg: "#F8F8F2",
    active_line: "#343746",
    line_number: "#6272A4",
    active_line_number: "#F8F8F2",
    gutter: "#21222C",
    keyword: "#FF79C6",
    type_: "#8BE9FD",
    function: "#50FA7B",
    string: "#F1FA8C",
    number: "#BD93F9",
    comment: "#6272A4",
    constant: "#BD93F9",
    operator: "#FF79C6",
    property: "#8BE9FD",
    tag: "#FF79C6",
    title: "#50FA7B",
    punctuation: "#F8F8F2",
    self_canvas: true,
};

fn palette(theme: CodeTheme) -> &'static Palette {
    match theme {
        CodeTheme::Warm => &WARM,
        CodeTheme::Solarized => &SOLARIZED,
        CodeTheme::GitHub => &GITHUB,
        CodeTheme::Dracula => &DRACULA,
    }
}

/// 设置面板里的配色样本：`[画布, 前景, 关键字, 字符串]`，已按当前界面深浅
/// 做过同样的提亮处理，所以面板上看到的颜色就是编辑器里会出现的颜色。
pub fn swatches(theme: CodeTheme, ui_dark: bool) -> [u32; 4] {
    let p = palette(theme);
    let dark = ui_dark || p.self_canvas;
    let value = |hex: &str| {
        let (r, g, b) = rgb(hex);
        (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
    };
    let shift = |hex: &str| {
        if p.self_canvas {
            value(hex)
        } else if dark {
            value(&lighten(hex, 0.35))
        } else {
            value(hex)
        }
    };
    let canvas = if p.self_canvas {
        value(p.bg)
    } else if dark {
        0x1E1F22
    } else {
        value(p.bg)
    };
    [canvas, shift(p.fg), shift(p.keyword), shift(p.string)]
}

fn rgb(hex: &str) -> (u8, u8, u8) {
    let h = hex.trim_start_matches('#');
    let parse = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
    (parse(0), parse(2), parse(4))
}

fn to_hex((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Mix `color` towards white by `amount` (0..=1).
fn lighten(color: &str, amount: f32) -> String {
    let (r, g, b) = rgb(color);
    let mix = |c: u8| (c as f32 + (255.0 - c as f32) * amount).round() as u8;
    to_hex((mix(r), mix(g), mix(b)))
}

/// Mix `color` towards black by `amount` (0..=1).
fn darken(color: &str, amount: f32) -> String {
    let (r, g, b) = rgb(color);
    let mix = |c: u8| (c as f32 * (1.0 - amount)).round() as u8;
    to_hex((mix(r), mix(g), mix(b)))
}

/// Build the highlight-theme JSON for `theme` in the requested appearance.
pub fn theme_json(theme: CodeTheme, ui_dark: bool) -> String {
    let p = palette(theme);
    // Dracula 自带深色画布：界面是浅色时也照原样上色，只把 appearance 标成 dark。
    let dark = ui_dark || p.self_canvas;
    let (bg, fg, active_line, gutter) = if p.self_canvas {
        (
            p.bg.to_string(),
            p.fg.to_string(),
            p.active_line.to_string(),
            p.gutter.to_string(),
        )
    } else if dark {
        // A shared graphite canvas keeps every palette legible on dark chrome.
        let bg = "#1E1F22";
        (
            bg.to_string(),
            lighten(p.fg, 0.82),
            lighten(bg, 0.06),
            darken("#2A2C31", 0.0),
        )
    } else {
        (
            p.bg.to_string(),
            p.fg.to_string(),
            p.active_line.to_string(),
            p.gutter.to_string(),
        )
    };

    let adjust = |c: &str| {
        if p.self_canvas {
            c.to_string()
        } else if dark {
            lighten(c, 0.35)
        } else {
            c.to_string()
        }
    };
    let comment = if p.self_canvas {
        p.comment.to_string()
    } else if dark {
        lighten(p.comment, 0.30)
    } else {
        p.comment.to_string()
    };
    let line_number = if p.self_canvas {
        p.line_number.to_string()
    } else if dark {
        "#7C848F".to_string()
    } else {
        p.line_number.to_string()
    };
    let active_line_number = if p.self_canvas {
        p.active_line_number.to_string()
    } else if dark {
        lighten(p.fg, 0.90)
    } else {
        p.active_line_number.to_string()
    };

    let value = serde_json::json!({
        "name": theme.label(),
        "appearance": if dark { "dark" } else { "light" },
        "style": {
            "editor.background": bg,
            "editor.foreground": fg,
            "editor.active_line.background": active_line,
            "editor.line_number": line_number,
            "editor.active_line_number": active_line_number,
            "editor.gutter.background": gutter,
            "syntax": {
                "attribute": { "color": adjust(p.keyword) },
                "boolean": { "color": adjust(p.constant) },
                "comment": { "color": comment },
                "comment.doc": { "color": comment },
                "constant": { "color": adjust(p.constant) },
                "constructor": { "color": adjust(p.type_) },
                "embedded": { "color": adjust(p.fg) },
                "enum": { "color": adjust(p.type_) },
                "function": { "color": adjust(p.function) },
                "keyword": { "color": adjust(p.keyword) },
                "label": { "color": adjust(p.property) },
                "number": { "color": adjust(p.number) },
                "operator": { "color": adjust(p.operator) },
                "property": { "color": adjust(p.property) },
                "punctuation": { "color": adjust(p.punctuation) },
                "punctuation.bracket": { "color": adjust(p.punctuation) },
                "punctuation.delimiter": { "color": adjust(p.punctuation) },
                "string": { "color": adjust(p.string) },
                "string.escape": { "color": adjust(p.number) },
                "string.regex": { "color": adjust(p.string) },
                "string.special": { "color": adjust(p.string) },
                "tag": { "color": adjust(p.tag) },
                "text.literal": { "color": adjust(p.string) },
                "title": { "color": adjust(p.title) },
                "type": { "color": adjust(p.type_) },
                "variable": { "color": adjust(p.fg) },
                "variable.special": { "color": adjust(p.property) },
                "variant": { "color": adjust(p.constant) }
            }
        }
    });
    serde_json::to_string(&value).expect("highlight theme is serializable")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_palette_produces_parseable_json() {
        for theme in CodeTheme::all() {
            for dark in [false, true] {
                let text = theme_json(*theme, dark);
                let v: serde_json::Value =
                    serde_json::from_str(&text).expect("palette must be valid JSON");
                assert!(v["style"]["syntax"]["keyword"]["color"].is_string());
                // Dracula 自带深色画布，界面浅色时 appearance 也是 dark。
                let expected = if dark || palette(*theme).self_canvas {
                    "dark"
                } else {
                    "light"
                };
                assert_eq!(v["appearance"], expected);
            }
        }
    }

    #[test]
    fn warm_palette_keeps_the_vermilion_family_out_of_code() {
        let v: serde_json::Value =
            serde_json::from_str(&theme_json(CodeTheme::Warm, false)).unwrap();
        // The UI accent is #D1441A; code keywords use the violet family so the
        // accent keeps meaning "action" rather than "here is a keyword".
        let keyword = v["style"]["syntax"]["keyword"]["color"].as_str().unwrap();
        assert_ne!(keyword.to_uppercase(), "#D1441A");
    }

    #[test]
    fn dark_variants_use_a_dark_canvas() {
        let v: serde_json::Value =
            serde_json::from_str(&theme_json(CodeTheme::Warm, true)).unwrap();
        assert_eq!(v["style"]["editor.background"], "#1E1F22");
    }

    #[test]
    fn dracula_keeps_its_own_canvas_and_colors_in_both_ui_modes() {
        for ui_dark in [false, true] {
            let v: serde_json::Value =
                serde_json::from_str(&theme_json(CodeTheme::Dracula, ui_dark)).unwrap();
            assert_eq!(v["appearance"], "dark");
            assert_eq!(v["style"]["editor.background"], "#282A36");
            assert_eq!(v["style"]["editor.foreground"], "#F8F8F2");
            // 不做 dark 提亮：Dracula 的原色必须原样落地。
            assert_eq!(v["style"]["syntax"]["keyword"]["color"], "#FF79C6");
            assert_eq!(v["style"]["syntax"]["string"]["color"], "#F1FA8C");
            assert_eq!(v["style"]["syntax"]["comment"]["color"], "#6272A4");
            assert_eq!(v["style"]["syntax"]["number"]["color"], "#BD93F9");
            assert_eq!(v["style"]["syntax"]["function"]["color"], "#50FA7B");
            assert_eq!(v["style"]["syntax"]["type"]["color"], "#8BE9FD");
        }
    }
}

