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
    /// 关键字加粗：无彩配色里没有色相可用，只能靠字重把关键字顶出来。
    bold_keyword: bool,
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
    bold_keyword: false,
};

/// Claude 的语法配色：奶油画布（#FAF9F5）+ 暖墨正文，关键字取珊瑚的深一档
/// (#A9583E)，类型走 teal、函数走灰蓝、字符串走苔绿 —— 都压暗过一档，
/// 保证在奶油底上仍然够对比，又不会把界面强调色抢走。
const CLAUDE: Palette = Palette {
    bg: "#FAF9F5",
    fg: "#141413",
    active_line: "#F5F0E8",
    line_number: "#9A968D",
    active_line_number: "#141413",
    gutter: "#F5F0E8",
    keyword: "#A9583E",
    type_: "#2F7D6F",
    function: "#3D6B9E",
    string: "#4F7A46",
    number: "#A9682B",
    comment: "#8E8B82",
    constant: "#A9583E",
    operator: "#6C6A64",
    property: "#3D6B9E",
    tag: "#A9583E",
    title: "#2F7D6F",
    punctuation: "#6C6A64",
    self_canvas: false,
    bold_keyword: false,
};

/// Apple：纯白画布 + Action Blue。整个色板只有蓝与灰阶两族 —— 关键字用
/// #0066CC，函数/属性往深一档压成 #0058B0，字符串走蓝灰 #5B6B7A，
/// 注释与行号用系统灰，靠明度分层次而不是靠色相，跟官网"UI 退后"的调子一致。
const APPLE: Palette = Palette {
    bg: "#FFFFFF",
    fg: "#1D1D1F",
    active_line: "#F5F5F7",
    line_number: "#A1A1A6",
    active_line_number: "#1D1D1F",
    gutter: "#F5F5F7",
    keyword: "#0066CC",
    type_: "#343438",
    function: "#0058B0",
    string: "#5B6B7A",
    number: "#0066CC",
    comment: "#A1A1A6",
    constant: "#0058B0",
    operator: "#6E6E73",
    property: "#0058B0",
    tag: "#0066CC",
    title: "#1D1D1F",
    punctuation: "#86868B",
    self_canvas: false,
    bold_keyword: false,
};

/// SpaceX：纯黑画布 + 白字。公文里写死了"黑与白就是全部色彩"，所以这套
/// 没有色相，只有明度：关键字最亮、注释最暗，中间靠冷灰分档。
/// 唯一的冷调来自 canvas-cool #F0F0FA，用来给数字/类型一点冷光。
///
/// 正文从纯白退到 #D8D8DE：关键字原本和正文同是 #FFFFFF，扫代码时找不到
/// 结构。压暗正文一档、关键字留在纯白并加粗（`bold_keyword`），黑底上也
/// 能一眼分辨，同时不需要引入任何色相。
const SPACEX: Palette = Palette {
    bg: "#000000",
    fg: "#D8D8DE",
    active_line: "#0F0F11",
    line_number: "#4C4C52",
    active_line_number: "#FFFFFF",
    gutter: "#0A0A0A",
    keyword: "#FFFFFF",
    type_: "#E6E8F2",
    function: "#C6CAD8",
    string: "#9BA4B5",
    number: "#DDE1F0",
    comment: "#5A5A5F",
    constant: "#E6E8F2",
    operator: "#8E929E",
    property: "#C6CAD8",
    tag: "#FFFFFF",
    title: "#FFFFFF",
    punctuation: "#7A7E8A",
    self_canvas: true,
    bold_keyword: true,
};

/// DeepSeek：白纸画布 + 钴蓝关键字。官网全站只有 logo、发送键和激活的
/// "Search" chip 用钴蓝 #4176E6，代码里把这份稀缺感留给关键字与数字，
/// 其余靠 ink #1E232C → ink-muted #575757 的单色阶，字符串退到低饱和青。
const DEEPSEEK: Palette = Palette {
    bg: "#FFFFFF",
    fg: "#1E232C",
    active_line: "#F4F7FC",
    line_number: "#A6ADB9",
    active_line_number: "#1E232C",
    gutter: "#F7F9FC",
    keyword: "#4176E6",
    type_: "#152443",
    function: "#2B5B96",
    string: "#2F6B62",
    number: "#4176E6",
    comment: "#81858C",
    constant: "#152443",
    operator: "#575757",
    property: "#315E9E",
    tag: "#4176E6",
    title: "#152443",
    punctuation: "#575757",
    self_canvas: false,
    bold_keyword: false,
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
    bold_keyword: false,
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
    bold_keyword: false,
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
    bold_keyword: false,
};

fn palette(theme: CodeTheme) -> &'static Palette {
    match theme {
        CodeTheme::Warm => &WARM,
        CodeTheme::Claude => &CLAUDE,
        CodeTheme::Apple => &APPLE,
        CodeTheme::SpaceX => &SPACEX,
        CodeTheme::DeepSeek => &DEEPSEEK,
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

    // 无彩色板只靠字重把关键字顶出来。`ThemeStyle::font_weight` 走
    // serde_repr，序列化成数字（700），写成 "bold" 会让整份主题反序列化失败，
    // 而 ui.rs 那边失败是静默回退，等于配色全丢。
    let strong = |c: &str| {
        if p.bold_keyword {
            serde_json::json!({ "color": c, "font_weight": 700 })
        } else {
            serde_json::json!({ "color": c })
        }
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
                "attribute": strong(&adjust(p.keyword)),
                "boolean": { "color": adjust(p.constant) },
                "comment": { "color": comment },
                "comment.doc": { "color": comment },
                "constant": { "color": adjust(p.constant) },
                "constructor": { "color": adjust(p.type_) },
                "embedded": { "color": adjust(p.fg) },
                "enum": { "color": adjust(p.type_) },
                "function": { "color": adjust(p.function) },
                "keyword": strong(&adjust(p.keyword)),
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
                // ui.rs 用 `if let Ok(..)` 接高亮主题，解析失败会静默回退到默认
                // 配色。字段名或类型写错时用户只看到"配色没生效"，所以这里让
                // 真正的 HighlightTheme 也吃一遍。
                serde_json::from_str::<gpui_kit::component::highlighter::HighlightTheme>(&text)
                    .unwrap_or_else(|err| panic!("{} 的配色被高亮器拒绝：{err}", theme.label()));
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
        // 浅色 / 深色主题的界面强调色是 #D1441A；代码关键字用紫色系，
        // 这样强调色始终只表示「可操作」，不会和关键字混淆。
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
    fn claude_palette_wears_the_cream_canvas() {
        let text = theme_json(CodeTheme::Claude, false);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["appearance"], "light");
        assert_eq!(v["style"]["editor.background"], "#FAF9F5");
        assert_eq!(v["style"]["editor.foreground"], "#141413");
        assert_eq!(v["style"]["syntax"]["keyword"]["color"], "#A9583E");
        assert_eq!(v["style"]["syntax"]["string"]["color"], "#4F7A46");
        assert_eq!(v["style"]["syntax"]["type"]["color"], "#2F7D6F");
        // 深色界面下仍走统一的石墨画布，关键字被提亮而不是留在奶油底上。
        let v: serde_json::Value = serde_json::from_str(&theme_json(CodeTheme::Claude, true)).unwrap();
        assert_eq!(v["appearance"], "dark");
        assert_eq!(v["style"]["editor.background"], "#1E1F22");
        assert_ne!(v["style"]["syntax"]["keyword"]["color"], "#A9583E");
    }

    #[test]
    fn apple_palette_is_white_with_a_single_blue() {
        let v: serde_json::Value =
            serde_json::from_str(&theme_json(CodeTheme::Apple, false)).unwrap();
        assert_eq!(v["appearance"], "light");
        assert_eq!(v["style"]["editor.background"], "#FFFFFF");
        assert_eq!(v["style"]["editor.foreground"], "#1D1D1F");
        assert_eq!(v["style"]["syntax"]["keyword"]["color"], "#0066CC");
        assert_eq!(v["style"]["syntax"]["function"]["color"], "#0058B0");
        assert_eq!(v["style"]["syntax"]["comment"]["color"], "#A1A1A6");
        // 单一色相的约束：关键字、数字、标签都用同一支 Action Blue，
        // 免得像别的主题那样每种 token 换一个色相。
        assert_eq!(v["style"]["syntax"]["number"]["color"], "#0066CC");
        assert_eq!(v["style"]["syntax"]["tag"]["color"], "#0066CC");
        // 深色界面下画布跟着走石墨，关键字换成更亮的蓝。
        let v: serde_json::Value =
            serde_json::from_str(&theme_json(CodeTheme::Apple, true)).unwrap();
        assert_eq!(v["appearance"], "dark");
        assert_eq!(v["style"]["editor.background"], "#1E1F22");
        assert_ne!(v["style"]["syntax"]["keyword"]["color"], "#0066CC");
    }

    #[test]
    fn spacex_palette_is_black_without_a_hue() {
        for ui_dark in [false, true] {
            let v: serde_json::Value =
                serde_json::from_str(&theme_json(CodeTheme::SpaceX, ui_dark)).unwrap();
            // 自带画布，浅色界面下也是纯黑。
            assert_eq!(v["appearance"], "dark");
            assert_eq!(v["style"]["editor.background"], "#000000");
            assert_eq!(v["style"]["editor.foreground"], "#D8D8DE");
            assert_eq!(v["style"]["syntax"]["keyword"]["color"], "#FFFFFF");
            assert_eq!(v["style"]["syntax"]["comment"]["color"], "#5A5A5F");
        }
    }

    #[test]
    fn spacex_keyword_stands_above_body_text() {
        for ui_dark in [false, true] {
            let v: serde_json::Value =
                serde_json::from_str(&theme_json(CodeTheme::SpaceX, ui_dark)).unwrap();
            let body = v["style"]["editor.foreground"].as_str().unwrap();
            let keyword = v["style"]["syntax"]["keyword"]["color"].as_str().unwrap();
            // 关键字和正文同色等于没有强调，这套黑白配色只能靠纯白 + 加粗拉开。
            assert_ne!(body, keyword, "SpaceX 的关键字必须比正文白");
            assert_eq!(v["style"]["syntax"]["keyword"]["font_weight"], 700);
        }
    }

    #[test]
    fn deepseek_palette_is_paper_with_a_cobalt_keyword() {
        // 浅色界面：白纸画布原样落地。
        let v: serde_json::Value =
            serde_json::from_str(&theme_json(CodeTheme::DeepSeek, false)).unwrap();
        assert_eq!(v["appearance"], "light");
        assert_eq!(v["style"]["editor.background"], "#FFFFFF");
        assert_eq!(v["style"]["editor.foreground"], "#1E232C");
        // 钴蓝只给关键字与数字。
        assert_eq!(v["style"]["syntax"]["keyword"]["color"], "#4176E6");
        assert_eq!(v["style"]["syntax"]["number"]["color"], "#4176E6");
        // 字符串退到低饱和青，注释用 ink-soft。
        assert_eq!(v["style"]["syntax"]["string"]["color"], "#2F6B62");
        assert_eq!(v["style"]["syntax"]["comment"]["color"], "#81858C");
        // 深色界面：和其他白纸配色一样把画布压到 #1E1F22，关键字提亮才看得见。
        let v: serde_json::Value =
            serde_json::from_str(&theme_json(CodeTheme::DeepSeek, true)).unwrap();
        assert_eq!(v["appearance"], "dark");
        assert_eq!(v["style"]["editor.background"], "#1E1F22");
        assert_ne!(v["style"]["syntax"]["keyword"]["color"], "#4176E6");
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
