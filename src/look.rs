//! 视觉基调：把 gpui-component 的主题色板整体换掉，让 chrome（工具栏 / 标签 /
//! 状态栏 / 面板 / 按钮 / 滚动条）共用一套中性灰阶，只留一个朱红作为强调色。
//!
//! 这里的数字是按「纸感中性灰 + 一种强调色」选的：
//! - 面板比正文浅一档（浅色主题）/ 深一档（深色主题），靠 1px 描边分层，不用阴影；
//! - 正文与面板的对比都在 4.5:1 以上，次要文字用 muted_foreground；
//! - 强调色只出现在焦点、活动标签指示条、主按钮与未保存点上。

use gpui_kit::component::Theme;
use gpui_kit::{px, rgb, Hsla};

use crate::settings::UiTheme;

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// 原生窗口外框（标题栏 / 边框 / 标题文字）的 RGB。
///
/// DWM 只吃 COLORREF 的裸整数，先在这里和色板对齐一次，
/// 免得标题栏和工具栏差着一个色号。返回 `(caption, border, text)`。
pub fn window_frame(theme: UiTheme) -> (u32, u32, u32) {
    match theme {
        UiTheme::Dark => (0x1C1E23, 0x2B2D33, 0xE6E8EC),
        UiTheme::Claude => (0xF5F0E8, 0xE6DFD8, 0x141413),
        UiTheme::Apple => (0xF5F5F7, 0xD2D2D7, 0x1D1D1F),
        UiTheme::SpaceX => (0x000000, 0x3A3A3F, 0xFFFFFF),
        UiTheme::DeepSeek => (0xEBF2F9, 0xC3CCD9, 0x1E232C),
        UiTheme::Light => (0xF7F8FA, 0xE6E7EB, 0x1F2328),
    }
}

/// Markdown 行内代码的 `(文字色, 底色)`。
///
/// 组件库默认拿 `theme.colors.accent` 当行内代码底色；在本应用里那是品牌强调色，
/// SpaceX 的强调甚至是纯白，于是白底继承了正文的白色，代码就变成了一排纯白药丸。
/// 行内代码需要自己的语义色：比页面稍深（或稍亮）的安静底色，配高对比的正文色，
/// 不复用按钮、选中态或未保存圆点的强调色。
pub fn inline_code_colors(kind: UiTheme) -> (Hsla, Hsla) {
    let (foreground, background) = match kind {
        UiTheme::Light => (0x1B1C20, 0xE9EBEF),
        UiTheme::Dark => (0xE8E9EC, 0x2D3037),
        UiTheme::Claude => (0x141413, 0xEFE9DE),
        UiTheme::Apple => (0x1D1D1F, 0xEBEBEF),
        UiTheme::SpaceX => (0xFFFFFF, 0x1F1F22),
        UiTheme::DeepSeek => (0x1E232C, 0xD5E1F1),
    };
    (c(foreground), c(background))
}

/// 浅色 / 深色 / Claude / Apple / SpaceX 五套色板，一起写在一处，方便对照。
pub fn apply(theme: &mut Theme, kind: UiTheme) {
    let colors = &mut theme.colors;

    // 圆角比默认略大：3px 太硬，6px 更接近现在的桌面应用。
    // Claude 走设计文档的 8px（按钮 / 输入），Apple 用 rounded.sm 的 8px。
    theme.radius = match kind {
        UiTheme::Claude | UiTheme::Apple => px(8.0),
        UiTheme::SpaceX => px(4.0),
        // 公文里按钮是 rounded.md 的 12px、卡片 16px，控件层取 sm=10px，
        // 比前四套明显圆，又不至于让 28px 高的菜单项变成胶囊。
        UiTheme::DeepSeek => px(10.0),
        _ => px(6.0),
    };

    if kind == UiTheme::Claude {
        // Anthropic 的三层地表：奶油画布 / 奶油卡片 / 暖墨正文，
        // 描边一律用 hairline（#E6DFD8），靠色阶分层而不是阴影。
        colors.background = c(0xFAF9F5);
        colors.foreground = c(0x141413);
        colors.border = c(0xE6DFD8);
        colors.window_border = c(0xE6DFD8);

        colors.secondary = c(0xF5F0E8);
        colors.secondary_foreground = c(0x141413);
        colors.secondary_hover = c(0xEFE9DE);
        colors.secondary_active = c(0xE8E0D2);

        colors.muted = c(0xEFE9DE);
        colors.muted_foreground = c(0x6C6A64);

        colors.popover = c(0xFAF9F5);
        colors.popover_foreground = c(0x141413);

        colors.title_bar = c(0xF5F0E8);
        colors.title_bar_border = c(0xE6DFD8);
        colors.status_bar = c(0xF5F0E8);
        colors.status_bar_border = c(0xE6DFD8);

        colors.tab_bar = c(0xF5F0E8);
        colors.tab = c(0xF5F0E8);
        colors.tab_active = c(0xFAF9F5);
        colors.tab_foreground = c(0x6C6A64);
        colors.tab_active_foreground = c(0x141413);

        colors.list = c(0xFAF9F5);
        colors.list_hover = c(0xF5F0E8);
        colors.list_active = c(0xE8E0D2);
        colors.list_active_border = c(0xD8CDBA);
        colors.list_even = c(0xF7F4EE);
        colors.list_head = c(0xF5F0E8);

        colors.input = c(0xFAF9F5);

        colors.button = c(0xEFE9DE);
        colors.button_hover = c(0xE8E0D2);
        colors.button_active = c(0xDDD3C3);
        colors.button_foreground = c(0x141413);

        colors.sidebar = c(0xF5F0E8);
        colors.sidebar_border = c(0xE6DFD8);

        colors.scrollbar_thumb = c(0xD9D0BF);
        colors.scrollbar_thumb_hover = c(0xC2B7A2);
        colors.scrollbar = c(0xFAF9F5);

        colors.overlay = c(0x141413).opacity(0.32);
        colors.skeleton = c(0xEFE9DE);
        return;
    }

    if kind == UiTheme::Apple {
        // Apple 的做法是把界面收起来：纯白纸面 + parchment 侧栏 + 1px hairline，
        // 没有阴影也没有渐变，级差全靠色阶；强调色只有 Action Blue 一支。
        colors.background = c(0xFFFFFF);
        colors.foreground = c(0x1D1D1F);
        colors.border = c(0xE0E0E0);
        colors.window_border = c(0xE0E0E0);

        colors.secondary = c(0xF5F5F7);
        colors.secondary_foreground = c(0x1D1D1F);
        colors.secondary_hover = c(0xFAFAFC);
        colors.secondary_active = c(0xEBEBEF);

        colors.muted = c(0xF5F5F7);
        colors.muted_foreground = c(0x7A7A7A);

        colors.popover = c(0xFFFFFF);
        colors.popover_foreground = c(0x1D1D1F);

        colors.title_bar = c(0xF5F5F7);
        colors.title_bar_border = c(0xE0E0E0);
        colors.status_bar = c(0xF5F5F7);
        colors.status_bar_border = c(0xE0E0E0);

        colors.tab_bar = c(0xF5F5F7);
        colors.tab = c(0xF5F5F7);
        colors.tab_active = c(0xFFFFFF);
        colors.tab_foreground = c(0x7A7A7A);
        colors.tab_active_foreground = c(0x1D1D1F);

        colors.list = c(0xFFFFFF);
        colors.list_hover = c(0xF5F5F7);
        colors.list_active = c(0xEBEBEF);
        colors.list_active_border = c(0xD2D2D7);
        colors.list_even = c(0xFAFAFC);
        colors.list_head = c(0xF5F5F7);

        colors.input = c(0xFFFFFF);

        colors.button = c(0xF5F5F7);
        colors.button_hover = c(0xEBEBEF);
        colors.button_active = c(0xE0E0E3);
        colors.button_foreground = c(0x1D1D1F);

        colors.sidebar = c(0xF5F5F7);
        colors.sidebar_border = c(0xE0E0E0);

        colors.scrollbar_thumb = c(0xD2D2D7);
        colors.scrollbar_thumb_hover = c(0xB9B9BF);
        colors.scrollbar = c(0xFFFFFF);

        colors.overlay = c(0x1D1D1F).opacity(0.32);
        colors.skeleton = c(0xF0F0F0);
        return;
    }

    if kind == UiTheme::DeepSeek {
        // 论文纸底 + 磨砂蓝面板：canvas #F9F8F8 是纸，glass #EBF2F9 是那层雾，
        // 白 surface #FFFFFF 留给真正的「内容面」（编辑区、列表、弹层）。
        // 钴蓝 #4176E6 只出现在强调位置，其余靠明度加一点蓝相撑起层级。
        colors.background = c(0xF9F8F8);
        colors.foreground = c(0x1E232C);
        colors.border = c(0xEAE9E9);
        colors.window_border = c(0xC3CCD9);

        colors.secondary = c(0xEBF2F9);
        colors.secondary_foreground = c(0x1E232C);
        colors.secondary_hover = c(0xE1EAF5);
        colors.secondary_active = c(0xD5E1F1);

        colors.muted = c(0xEBF2F9);
        colors.muted_foreground = c(0x575757);

        colors.popover = c(0xFFFFFF);
        colors.popover_foreground = c(0x1E232C);

        colors.title_bar = c(0xEBF2F9);
        colors.title_bar_border = c(0xDCE4EF);
        colors.status_bar = c(0xEBF2F9);
        colors.status_bar_border = c(0xDCE4EF);

        colors.tab_bar = c(0xEBF2F9);
        colors.tab = c(0xEBF2F9);
        colors.tab_active = c(0xFFFFFF);
        colors.tab_foreground = c(0x575757);
        colors.tab_active_foreground = c(0x1E232C);

        colors.list = c(0xFFFFFF);
        colors.list_hover = c(0xF2F6FB);
        colors.list_active = c(0xE4ECF8);
        colors.list_active_border = c(0xC3CCD9);
        colors.list_even = c(0xFCFCFD);
        colors.list_head = c(0xEBF2F9);

        colors.input = c(0xFFFFFF);

        colors.button = c(0xE9EEF7);
        colors.button_hover = c(0xDFE7F3);
        colors.button_active = c(0xCFDBEE);
        colors.button_foreground = c(0x1E232C);

        colors.sidebar = c(0xEBF2F9);
        colors.sidebar_border = c(0xDCE4EF);

        colors.scrollbar_thumb = c(0xC3CCD9);
        colors.scrollbar_thumb_hover = c(0xAAB8CB);
        colors.scrollbar = c(0xF9F8F8);

        colors.overlay = c(0x121C31).opacity(0.32);
        colors.skeleton = c(0xEBF2F9);
        return;
    }

    if kind == UiTheme::SpaceX {
        // 整套只有黑、白、一根 hairline：没有强调色，也没有阴影和渐变，
        // 级差全部由 #000000 / #0A0A0A 这两级黑和文字明度来交代。
        colors.background = c(0x000000);
        colors.foreground = c(0xFFFFFF);
        colors.border = c(0x3A3A3F);
        colors.window_border = c(0x3A3A3F);

        colors.secondary = c(0x0A0A0A);
        colors.secondary_foreground = c(0xFFFFFF);
        colors.secondary_hover = c(0x161618);
        colors.secondary_active = c(0x1F1F22);

        colors.muted = c(0x0A0A0A);
        // 公文里深色面只有 on-primary #FFF 与 on-primary-mute #F0F0FA，
        // 两者都太亮当不了次要文字，这里取一等灰，仍不引入色相。
        colors.muted_foreground = c(0x9A9AA2);

        colors.popover = c(0x0A0A0A);
        colors.popover_foreground = c(0xFFFFFF);

        colors.title_bar = c(0x000000);
        colors.title_bar_border = c(0x3A3A3F);
        colors.status_bar = c(0x000000);
        colors.status_bar_border = c(0x3A3A3F);

        colors.tab_bar = c(0x000000);
        colors.tab = c(0x000000);
        colors.tab_active = c(0x161618);
        colors.tab_foreground = c(0x9A9AA2);
        colors.tab_active_foreground = c(0xFFFFFF);

        colors.list = c(0x000000);
        colors.list_hover = c(0x0A0A0A);
        colors.list_active = c(0x1A1A1D);
        colors.list_active_border = c(0x3A3A3F);
        colors.list_even = c(0x050505);
        colors.list_head = c(0x0A0A0A);

        colors.input = c(0x0A0A0A);

        colors.button = c(0x0A0A0A);
        colors.button_hover = c(0x17171A);
        colors.button_active = c(0x222226);
        colors.button_foreground = c(0xFFFFFF);

        colors.sidebar = c(0x000000);
        colors.sidebar_border = c(0x3A3A3F);

        colors.scrollbar_thumb = c(0x3A3A3F);
        colors.scrollbar_thumb_hover = c(0x55555C);
        colors.scrollbar = c(0x000000);

        colors.overlay = c(0x000000).opacity(0.72);
        colors.skeleton = c(0x111113);
        return;
    }

    if kind == UiTheme::Dark {
        colors.background = c(0x17181B);
        colors.foreground = c(0xE8E9EC);
        colors.border = c(0x2B2D33);
        colors.window_border = c(0x2B2D33);

        colors.secondary = c(0x202227);
        colors.secondary_foreground = c(0xE8E9EC);
        colors.secondary_hover = c(0x26292F);
        colors.secondary_active = c(0x2D3037);

        colors.muted = c(0x1D1F24);
        colors.muted_foreground = c(0x8B8F98);

        colors.popover = c(0x1E2025);
        colors.popover_foreground = c(0xE8E9EC);

        colors.title_bar = c(0x1C1E23);
        colors.title_bar_border = c(0x2B2D33);
        colors.status_bar = c(0x1C1E23);
        colors.status_bar_border = c(0x2B2D33);

        colors.tab_bar = c(0x1C1E23);
        colors.tab = c(0x1C1E23);
        colors.tab_active = c(0x26282E);
        colors.tab_foreground = c(0x8B8F98);
        colors.tab_active_foreground = c(0xE8E9EC);

        colors.list = c(0x17181B);
        colors.list_hover = c(0x23252B);
        colors.list_active = c(0x2A2D34);
        colors.list_active_border = c(0x3A3D45);
        colors.list_even = c(0x1A1C20);
        colors.list_head = c(0x1E2025);

        colors.input = c(0x202227);

        colors.button = c(0x26282E);
        colors.button_hover = c(0x2D3037);
        colors.button_active = c(0x343840);
        colors.button_foreground = c(0xE8E9EC);

        colors.sidebar = c(0x1B1D21);
        colors.sidebar_border = c(0x2B2D33);

        colors.scrollbar_thumb = c(0x3A3D45);
        colors.scrollbar_thumb_hover = c(0x4A4E57);
        colors.scrollbar = c(0x17181B);

        colors.overlay = c(0x000000).opacity(0.58);
        colors.skeleton = c(0x23252B);
    } else {
        colors.background = c(0xFFFFFF);
        colors.foreground = c(0x1B1C20);
        colors.border = c(0xE6E7EB);
        colors.window_border = c(0xE6E7EB);

        colors.secondary = c(0xF6F7F9);
        colors.secondary_foreground = c(0x1B1C20);
        colors.secondary_hover = c(0xF0F1F4);
        colors.secondary_active = c(0xE9EBEF);

        colors.muted = c(0xF1F2F5);
        colors.muted_foreground = c(0x7D818A);

        colors.popover = c(0xFFFFFF);
        colors.popover_foreground = c(0x1B1C20);

        colors.title_bar = c(0xF7F8FA);
        colors.title_bar_border = c(0xE6E7EB);
        colors.status_bar = c(0xF7F8FA);
        colors.status_bar_border = c(0xE6E7EB);

        colors.tab_bar = c(0xF7F8FA);
        colors.tab = c(0xF7F8FA);
        colors.tab_active = c(0xFFFFFF);
        colors.tab_foreground = c(0x7D818A);
        colors.tab_active_foreground = c(0x1B1C20);

        colors.list = c(0xFFFFFF);
        colors.list_hover = c(0xF2F3F6);
        colors.list_active = c(0xECEEF2);
        colors.list_active_border = c(0xD6D9E0);
        colors.list_even = c(0xFAFBFC);
        colors.list_head = c(0xF7F8FA);

        colors.input = c(0xFFFFFF);

        colors.button = c(0xF4F5F7);
        colors.button_hover = c(0xEAECF0);
        colors.button_active = c(0xE2E5EA);
        colors.button_foreground = c(0x1B1C20);

        colors.sidebar = c(0xF9FAFB);
        colors.sidebar_border = c(0xE6E7EB);

        colors.scrollbar_thumb = c(0xD2D5DB);
        colors.scrollbar_thumb_hover = c(0xB6BAC2);
        colors.scrollbar = c(0xFFFFFF);

        colors.overlay = c(0x0F1115).opacity(0.32);
        colors.skeleton = c(0xF1F2F5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::Rgba;

    fn theme(kind: UiTheme) -> Theme {
        let mut theme = Theme::default();
        apply(&mut theme, kind);
        theme
    }

    #[test]
    fn chrome_and_content_are_distinguishable() {
        for kind in UiTheme::all() {
            let t = theme(*kind);
            assert_ne!(
                t.colors.background, t.colors.secondary,
                "{} 的面板与正文必须分色",
                kind.label()
            );
            assert_ne!(
                t.colors.background, t.colors.border,
                "{} 的描边必须与底色分开",
                kind.label()
            );
        }
    }

    #[test]
    fn muted_text_stays_readable() {
        for kind in UiTheme::all() {
            let t = theme(*kind);
            let bg = t.colors.background;
            let fg = t.colors.foreground;
            let muted = t.colors.muted_foreground;
            assert!(
                luminance(fg) > luminance(bg) + 0.45 || luminance(bg) > luminance(fg) + 0.45,
                "{} 正文对比不足",
                kind.label()
            );
            assert!(
                luminance(muted) > luminance(bg) + 0.2 || luminance(bg) > luminance(muted) + 0.2,
                "{} 次要文字对比不足",
                kind.label()
            );
        }
    }

    #[test]
    fn claude_uses_the_anthropic_cream_canvas() {
        let t = theme(UiTheme::Claude);
        let bg: Rgba = t.colors.background.into();
        // #FAF9F5：暖底，红通道最高、蓝通道最低，绝不能是冷白灰。
        assert!(bg.r > bg.g && bg.g > bg.b, "Claude 的底色必须偏暖");
        assert!(bg.r > 0.9 && bg.b < 0.99, "底色应是奶油纸而不是纯白");
        // 正文用暖墨 #141413，比纯黑浅、且三通道不完全相等。
        let fg: Rgba = t.colors.foreground.into();
        assert!(fg.r < 0.2 && fg.r >= fg.b, "正文应是暖墨而不是纯黑");
        assert_eq!(t.radius, px(8.0), "Claude 的圆角是设计稿的 8px");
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

    #[test]
    fn markdown_inline_code_is_readable_in_every_theme() {
        for kind in UiTheme::all() {
            let (foreground, background) = inline_code_colors(*kind);
            let text_contrast = contrast_ratio(foreground, background);
            assert!(
                text_contrast >= 7.0,
                "{} 的行内代码文字对比度不足：{text_contrast:.2}:1",
                kind.label()
            );

            let canvas_contrast = contrast_ratio(background, theme(*kind).colors.background);
            assert!(
                canvas_contrast >= 1.10,
                "{} 的行内代码底色与画布区分不足：{canvas_contrast:.2}:1",
                kind.label()
            );
        }
    }

    #[test]
    fn apple_uses_the_pure_canvas_and_parchment_chrome() {
        let t = theme(UiTheme::Apple);
        // 设计稿的 canvas 是纯白 #FFFFFF —— 编辑区必须一尘不染，
        // 级差交给 parchment 侧栏，而不是把纸面也调灰。
        let bg: Rgba = t.colors.background.into();
        assert_eq!((bg.r, bg.g, bg.b), (1.0, 1.0, 1.0), "Apple 的编辑区是纯白");
        // 标题栏 / 标签栏 / 状态栏统一 #F5F5F7，构成 parchment 那一层。
        for (name, color) in [
            ("title_bar", t.colors.title_bar),
            ("tab_bar", t.colors.tab_bar),
            ("status_bar", t.colors.status_bar),
            ("sidebar", t.colors.sidebar),
        ] {
            let c: Rgba = color.into();
            assert!(
                (c.r - 0.9608).abs() < 0.01 && (c.b - 0.9686).abs() < 0.01,
                "{name} 应该是 parchment #F5F5F7，实际 {c:?}"
            );
        }
        // 正文是近黑墨 #1D1D1F，三通道几乎相等（无彩色偏），且不是纯黑。
        let fg: Rgba = t.colors.foreground.into();
        assert!(fg.r < 0.15 && fg.r > 0.05, "正文应是 #1D1D1F 的近黑墨");
        assert!((fg.r - fg.g).abs() < 0.02 && (fg.g - fg.b).abs() < 0.02);
        assert_eq!(t.radius, px(8.0), "Apple 用 rounded.sm 的 8px");
    }

    #[test]
    fn spacex_is_pure_black_with_a_hairline() {
        let t = theme(UiTheme::SpaceX);
        let bg: Rgba = t.colors.background.into();
        assert_eq!((bg.r, bg.g, bg.b), (0.0, 0.0, 0.0), "SpaceX 的编辑区是纯黑");
        let fg: Rgba = t.colors.foreground.into();
        assert_eq!((fg.r, fg.g, fg.b), (1.0, 1.0, 1.0), "正文是纯白");
        // 描边是 #3A3A3F：亮点但仍是深色，不能亮成灰框。
        let border: Rgba = t.colors.border.into();
        assert!(border.r < 0.3 && border.r > 0.18, "hairline 应是 #3A3A3F");
        // chrome 不引入色相：三通道相等。
        for (name, color) in [
            ("title_bar", t.colors.title_bar),
            ("tab_active", t.colors.tab_active),
            ("popover", t.colors.popover),
        ] {
            let c: Rgba = color.into();
            assert!(
                (c.r - c.g).abs() < 0.01 && (c.g - c.b).abs() < 0.02,
                "{name} 不该有色相，实际 {c:?}"
            );
        }
        assert!(UiTheme::SpaceX.is_dark(), "SpaceX 的标题栏要按深色画");
        assert_eq!(t.radius, px(4.0), "SpaceX 用 rounded.xs 的 4px");
    }

    #[test]
    fn deepseek_is_paper_with_frosted_blue_chrome() {
        let t = theme(UiTheme::DeepSeek);
        // 编辑区是 paper canvas #F9F8F8：近白、几乎中性，但蓝通道略高。
        let bg: Rgba = t.colors.background.into();
        assert!(bg.r > 0.95 && bg.g > 0.95 && bg.b > 0.95, "画布应是纸白");
        assert!(bg.r >= bg.b && bg.r - bg.b < 0.01, "画布是近中性的暖白 #F9F8F8");
        // 真内容面必须比画布更白，否则层级立不住。
        let list: Rgba = t.colors.list.into();
        assert!(list.r > bg.r && list.g > bg.g && list.b > bg.b, "列表要用 surface 纯白，bg={bg:?} list={list:?}");
        // chrome 是那层雾蓝 glass #EBF2F9：蓝通道最高，且整体亮。
        let bar: Rgba = t.colors.title_bar.into();
        assert!(bar.b > bar.g && bar.g > bar.r, "标题栏应是偏蓝的雾面");
        assert!(bar.r > 0.85, "雾面仍是浅色，不能压成中蓝");
        // 正文是墨色 #1E232C。
        let fg: Rgba = t.colors.foreground.into();
        assert!(fg.r < 0.2, "正文应是墨色");
        assert!(!UiTheme::DeepSeek.is_dark(), "DeepSeek 是浅色主题");
        assert_eq!(t.radius, px(10.0), "DeepSeek 用 rounded.sm 的 10px");
    }
}
