//! 视觉基调：整套 chrome 固定为 SpaceX 设计语言。
//!
//! 来源：`DESIGN-spacex.md`。界面只有黑、白、冷白和一根发丝线：
//! - `CANVAS_NIGHT #000000`：窗口画布；
//! - `CANVAS_NIGHT_SOFT #0A0A0A`：从画布上微微抬起的薄片；
//! - `CANVAS_COOL #F0F0FA`：选中行 / 反白控件的底色，字改成 `INK`；
//! - `HAIRLINE_ON_DARK #3A3A3F`：所有 1px 描边，不用阴影、模糊和渐变；
//! - 没有任何色相：强调色就是白本身，压在白上的前景换黑。
//!
//! 主题模式已经取消，用户能选的只有编辑器语法配色（`CodeTheme`），
//! 所以这里的色板不再按主题分支，也没有 `UiTheme` 参数。

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{px, rgb, Hsla};

/// 纯黑画布 `colors.canvas-night`。
pub const CANVAS_NIGHT: u32 = 0x000000;
/// 微微抬起的近黑 `colors.canvas-night-soft`。
pub const CANVAS_NIGHT_SOFT: u32 = 0x0A0A0A;
/// 反白控件的冷白底 `colors.canvas-cool`。
pub const CANVAS_COOL: u32 = 0xF0F0FA;
/// 深色面上的发丝线 `colors.hairline-on-dark`。
pub const HAIRLINE_ON_DARK: u32 = 0x3A3A3F;
/// 浅色面上的发丝线 `colors.hairline-on-light`。
#[allow(dead_code)]
pub const HAIRLINE_ON_LIGHT: u32 = 0xE0E0E8;
/// 深色面的默认文字与描边 `colors.on-primary`。
pub const ON_PRIMARY: u32 = 0xFFFFFF;
/// 深色面的次要文字 `colors.on-primary-mute`。
pub const ON_PRIMARY_MUTE: u32 = 0xF0F0FA;
/// 浅色面上的默认文字 `colors.ink`。
pub const INK: u32 = 0x000000;
/// 浅色面上的次要文字 `colors.ink-mute`。
#[allow(dead_code)]
pub const INK_MUTE: u32 = 0x5A5A5F;
/// 深色列表行悬停时比 `CANVAS_NIGHT_SOFT` 再抬一档的中性色。
pub const ROW_HOVER: u32 = 0x15151A;

/// D-DIN 不可得时设计文档指定的替代字族，随包内置。
pub const FONT_DISPLAY: &str = "Inter";

/// SpaceX 的强调就是白；选中块 / 主按钮压在白上的字必须换黑。
pub const ACCENT: u32 = ON_PRIMARY;
pub const ACCENT_FOREGROUND: u32 = INK;
pub const ACCENT_HOVER: u32 = CANVAS_COOL;
pub const ACCENT_ACTIVE: u32 = HAIRLINE_ON_LIGHT;

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// 原生窗口外框（标题栏 / 边框 / 标题文字）的 RGB。
///
/// DWM 只吃 COLORREF 的裸整数，先在这里和色板对齐一次，
/// 免得标题栏和工具栏差着一个色号。返回 `(caption, border, text)`。
pub fn window_frame() -> (u32, u32, u32) {
    (CANVAS_NIGHT, HAIRLINE_ON_DARK, ON_PRIMARY)
}

/// Markdown 行内代码的 `(文字色, 底色)`。
///
/// 组件库默认拿 `theme.colors.accent` 当行内代码底色；SpaceX 的强调是纯白，
/// 于是白底继承了正文的白色，代码就变成了一排纯白药丸。行内代码需要自己的
/// 语义色：比画布抬一档的安静底色，配高对比的白色正文。
pub fn inline_code_colors() -> (Hsla, Hsla) {
    (c(ON_PRIMARY), c(0x1F1F22))
}

/// 把 SpaceX 色板写进 gpui-component 的主题。
pub fn apply(theme: &mut Theme) {
    let colors = &mut theme.colors;

    // 表单 / 输入框用 rounded.xs 的 4px；胶囊按钮自己取 32px。
    theme.radius = px(4.0);
    theme.mode = ThemeMode::Dark;

    colors.background = c(CANVAS_NIGHT);
    colors.foreground = c(ON_PRIMARY);
    colors.border = c(HAIRLINE_ON_DARK);
    colors.window_border = c(HAIRLINE_ON_DARK);

    colors.secondary = c(CANVAS_NIGHT_SOFT);
    colors.secondary_foreground = c(ON_PRIMARY);
    colors.secondary_hover = c(0x161618);
    colors.secondary_active = c(0x1F1F22);

    colors.muted = c(CANVAS_NIGHT_SOFT);
    // 设计稿的 on-primary-mute 太接近正文，留给设置面板里的说明文字；
    // 全局 muted 仍取一等中性灰，保证行号、禁用态这类三级信息有层次。
    colors.muted_foreground = c(0x9A9AA2);

    colors.popover = c(CANVAS_NIGHT_SOFT);
    colors.popover_foreground = c(ON_PRIMARY);

    colors.title_bar = c(CANVAS_NIGHT);
    colors.title_bar_border = c(HAIRLINE_ON_DARK);
    colors.status_bar = c(CANVAS_NIGHT);
    colors.status_bar_border = c(HAIRLINE_ON_DARK);

    colors.tab_bar = c(CANVAS_NIGHT);
    colors.tab = c(CANVAS_NIGHT);
    colors.tab_active = c(0x161618);
    colors.tab_foreground = c(0x9A9AA2);
    colors.tab_active_foreground = c(ON_PRIMARY);

    colors.list = c(CANVAS_NIGHT);
    colors.list_hover = c(CANVAS_NIGHT_SOFT);
    colors.list_active = c(0x1A1A1D);
    colors.list_active_border = c(HAIRLINE_ON_DARK);
    colors.list_even = c(0x050505);
    colors.list_head = c(CANVAS_NIGHT_SOFT);

    // ThemeColor.input 是 Input / Select 的描边色，用发丝线才看得清字段边界。
    colors.input = c(HAIRLINE_ON_DARK);

    colors.button = c(CANVAS_NIGHT_SOFT);
    colors.button_hover = c(0x17171A);
    colors.button_active = c(0x222226);
    colors.button_foreground = c(ON_PRIMARY);

    colors.sidebar = c(CANVAS_NIGHT);
    colors.sidebar_border = c(HAIRLINE_ON_DARK);

    colors.scrollbar_thumb = c(HAIRLINE_ON_DARK);
    colors.scrollbar_thumb_hover = c(0x55555C);
    colors.scrollbar = c(CANVAS_NIGHT);

    // RustShell 的 scrim：rgba(0,0,0,0.9)，底下的编辑器只剩若隐若现的轮廓。
    colors.overlay = c(CANVAS_NIGHT).opacity(0.9);
    colors.skeleton = c(0x111113);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::Rgba;

    fn theme() -> Theme {
        let mut theme = Theme::default();
        apply(&mut theme);
        theme
    }

    fn luminance(color: Hsla) -> f32 {
        let rgba: Rgba = color.into();
        (rgba.r * 0.2126 + rgba.g * 0.7152 + rgba.b * 0.0722) as f32
    }

    fn relative_luminance(color: Hsla) -> f32 {
        let rgba: Rgba = color.into();
        let linear = |channel: f32| {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(rgba.r) + 0.7152 * linear(rgba.g) + 0.0722 * linear(rgba.b)
    }

    fn contrast_ratio(first: Hsla, second: Hsla) -> f32 {
        let first = relative_luminance(first);
        let second = relative_luminance(second);
        (first.max(second) + 0.05) / (first.min(second) + 0.05)
    }

    fn rgb8(color: Hsla) -> (u8, u8, u8) {
        let rgba: Rgba = color.into();
        (
            (rgba.r * 255.0).round() as u8,
            (rgba.g * 255.0).round() as u8,
            (rgba.b * 255.0).round() as u8,
        )
    }

    #[test]
    fn chrome_is_pure_black_with_a_hairline() {
        let t = theme();
        assert_eq!(rgb8(t.colors.background), (0, 0, 0), "画布是纯黑");
        assert_eq!(rgb8(t.colors.foreground), (255, 255, 255), "正文是纯白");
        assert_eq!(
            rgb8(t.colors.border),
            (0x3A, 0x3A, 0x3F),
            "描边是深色发丝线"
        );
        assert_eq!(rgb8(t.colors.sidebar), (0, 0, 0));
        assert_eq!(rgb8(t.colors.overlay), (0, 0, 0));
        assert_eq!(t.radius, px(4.0), "表单圆角取 rounded.xs 的 4px");
        assert_eq!(t.mode, ThemeMode::Dark, "原生标题栏与滚动条按深色绘制");
    }

    #[test]
    fn chrome_and_content_are_distinguishable() {
        let t = theme();
        assert_ne!(
            t.colors.background, t.colors.secondary,
            "画布与薄片必须分色"
        );
        assert_ne!(t.colors.background, t.colors.border, "描边必须与底色分开");
    }

    #[test]
    fn muted_text_stays_readable() {
        let t = theme();
        assert!(luminance(t.colors.foreground) > luminance(t.colors.background) + 0.45);
        assert!(luminance(t.colors.muted_foreground) > luminance(t.colors.background) + 0.2);
        // on-primary-mute 用作设置面板里的说明文字，必须过 AA 正文线。
        assert!(contrast_ratio(c(ON_PRIMARY_MUTE), c(CANVAS_NIGHT_SOFT)) >= 7.0);
        // 反白选中行：冷白底上的黑字与次级墨色。
        assert!(contrast_ratio(c(INK), c(CANVAS_COOL)) >= 7.0);
        assert!(contrast_ratio(c(INK_MUTE), c(CANVAS_COOL)) >= 4.5);
        // ghost pill 的白边与白字压在近黑薄片上。
        assert!(contrast_ratio(c(ON_PRIMARY), c(CANVAS_NIGHT_SOFT)) >= 7.0);
    }

    #[test]
    fn markdown_inline_code_is_readable_on_the_night_canvas() {
        let t = theme();
        let (foreground, background) = inline_code_colors();
        let text_contrast = contrast_ratio(foreground, background);
        assert!(
            text_contrast >= 7.0,
            "行内代码文字对比不足：{text_contrast:.2}:1"
        );
        let canvas_contrast = contrast_ratio(background, t.colors.background);
        assert!(
            canvas_contrast >= 1.10,
            "行内代码底色与画布区分不足：{canvas_contrast:.2}:1"
        );
    }

    #[test]
    fn native_frame_uses_the_same_night_palette() {
        assert_eq!(window_frame(), (CANVAS_NIGHT, HAIRLINE_ON_DARK, ON_PRIMARY));
    }

    #[test]
    fn no_accent_introduces_a_hue() {
        // 强调色、悬停、按下都是中性色：纯黑白，或设计稿里的冷白 #F0F0FA
        // （R=G=240、B=250，只有 10 级蓝偏，肉眼读作白）。发丝线也只允许极轻的冷偏。
        for hex in [
            ACCENT,
            ACCENT_FOREGROUND,
            ACCENT_HOVER,
            ACCENT_ACTIVE,
            HAIRLINE_ON_DARK,
        ] {
            let (r, g, b) = ((hex >> 16) & 0xFF, (hex >> 8) & 0xFF, hex & 0xFF);
            assert!(
                r.abs_diff(g) <= 2 && g.abs_diff(b) <= 12,
                "#{hex:06X} 不该带色相"
            );
        }
    }
}
