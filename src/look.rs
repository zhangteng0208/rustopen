//! 视觉基调：把 gpui-component 的主题色板整体换掉，让 chrome（工具栏 / 标签 /
//! 状态栏 / 面板 / 按钮 / 滚动条）共用一套中性灰阶，只留一个朱红作为强调色。
//!
//! 这里的数字是按「纸感中性灰 + 一种强调色」选的：
//! - 面板比正文浅一档（浅色主题）/ 深一档（深色主题），靠 1px 描边分层，不用阴影；
//! - 正文与面板的对比都在 4.5:1 以上，次要文字用 muted_foreground；
//! - 强调色只出现在焦点、活动标签指示条、主按钮与未保存点上。

use gpui_kit::component::Theme;
use gpui_kit::{px, rgb, Hsla};

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// 原生窗口外框（标题栏 / 边框 / 标题文字）的 RGB。
///
/// DWM 只吃 COLORREF 的裸整数，先在这里和色板对齐一次，
/// 免得标题栏和工具栏差着一个色号。返回 `(caption, border, text)`。
pub fn window_frame(dark: bool) -> (u32, u32, u32) {
    if dark {
        (0x1C1E23, 0x2B2D33, 0xE6E8EC)
    } else {
        (0xF7F8FA, 0xE6E7EB, 0x1F2328)
    }
}

/// 浅色与深色两套中性灰阶，一起写在一处，方便对照。
pub fn apply(theme: &mut Theme, dark: bool) {
    let colors = &mut theme.colors;

    // 圆角比默认略大：3px 太硬，6px 更接近现在的桌面应用。
    theme.radius = px(6.0);

    if dark {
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

    fn theme(dark: bool) -> Theme {
        let mut theme = Theme::default();
        apply(&mut theme, dark);
        theme
    }

    #[test]
    fn chrome_and_content_are_distinguishable() {
        for dark in [false, true] {
            let t = theme(dark);
            assert_ne!(
                t.colors.background, t.colors.secondary,
                "面板与正文必须分色"
            );
            assert_ne!(
                t.colors.background, t.colors.border,
                "描边必须与底色分开"
            );
        }
    }

    #[test]
    fn muted_text_stays_readable() {
        for dark in [false, true] {
            let t = theme(dark);
            let bg = t.colors.background;
            let fg = t.colors.foreground;
            let muted = t.colors.muted_foreground;
            assert!(
                luminance(fg) > luminance(bg) + 0.45 || luminance(bg) > luminance(fg) + 0.45,
                "正文对比不足"
            );
            assert!(
                luminance(muted) > luminance(bg) + 0.2 || luminance(bg) > luminance(muted) + 0.2,
                "次要文字对比不足"
            );
        }
    }

    fn luminance(color: Hsla) -> f32 {
        let rgba: Rgba = color.into();
        (rgba.r * 0.2126 + rgba.g * 0.7152 + rgba.b * 0.0722) as f32
    }
}




