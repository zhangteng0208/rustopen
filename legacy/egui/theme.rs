use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, TextStyle};

pub struct Theme;

impl Theme {
    /// 编辑区背景：纯白纸张。
    pub const BG: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
    /// 窗口 chrome：菜单栏、工具栏、标签条、状态栏（极浅冷灰，和白纸分层但不抢戏）。
    pub const PANEL: Color32 = Color32::from_rgb(0xF7, 0xF8, 0xFA);
    /// hover / 次级底色。
    pub const PANEL_HI: Color32 = Color32::from_rgb(0xEF, 0xF1, 0xF4);
    /// 按下态。
    pub const PANEL_DOWN: Color32 = Color32::from_rgb(0xE4, 0xE7, 0xEC);
    pub const BORDER: Color32 = Color32::from_rgb(0xE1, 0xE4, 0xE9);
    pub const GUTTER: Color32 = Color32::from_rgb(0xFC, 0xFD, 0xFE);
    pub const GUTTER_TEXT: Color32 = Color32::from_rgb(0x8C, 0x93, 0x9E);
    pub const GUTTER_ICON: Color32 = Color32::from_rgb(0x8A, 0x91, 0x9C);
    pub const TEXT: Color32 = Color32::from_rgb(0x1F, 0x23, 0x28);
    pub const DIM: Color32 = Color32::from_rgb(0x6B, 0x72, 0x7D);
    /// 强调色：橘红。白底对比度 4.6:1，既能当文字也能当描边/指示条。
    pub const ACCENT: Color32 = Color32::from_rgb(0xD1, 0x44, 0x1A);
    /// 强调色的浅底（选中页签、激活按钮、当前行）。
    pub const ACCENT_DIM: Color32 = Color32::from_rgb(0xFC, 0xE9, 0xE2);
    /// 当前行高亮带（比选中底色更淡，避免盖住文字）。
    pub const ROW_BAND: Color32 = Color32::from_rgb(0xFD, 0xF3, 0xEF);
    /// 文本选区底色。
    pub const SELECTION: Color32 = Color32::from_rgb(0xF9, 0xD8, 0xCB);
    pub const WARN: Color32 = Color32::from_rgb(0xB3, 0x6B, 0x00);
    pub const OK: Color32 = Color32::from_rgb(0x2E, 0x7D, 0x32);
    pub const ERR: Color32 = Color32::from_rgb(0xC0, 0x2D, 0x2D);

    /// 工具栏 / 菜单行高，Notepad3 那种紧凑 chrome。
    pub const ROW_H: f32 = 22.0;
    pub const TAB_H: f32 = 25.0;
    pub const STATUS_H: f32 = 22.0;

    pub fn mono_family() -> FontFamily {
        FontFamily::Name("mono".into())
    }

    pub fn mono(&self, size: f32) -> FontId {
        FontId::new(size, Self::mono_family())
    }

    pub fn text(&self, size: f32) -> FontId {
        FontId::new(size, FontFamily::Proportional)
    }
}

fn read_font(candidates: &[&str], fallback: &str) -> Vec<u8> {
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            if !bytes.is_empty() {
                return bytes;
            }
        }
    }
    std::fs::read(fallback).unwrap_or_default()
}

pub fn install(ctx: &egui::Context) {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
    let fonts_dir = format!("{windir}\\Fonts");

    let ui = read_font(
        &[
            &format!("{fonts_dir}\\Deng.ttf"),
            &format!("{fonts_dir}\\segoeui.ttf"),
        ],
        &format!("{fonts_dir}\\arial.ttf"),
    );

    let mono = read_font(
        &[
            &format!("{fonts_dir}\\consola.ttf"),
            &format!("{fonts_dir}\\cour.ttf"),
        ],
        &format!("{fonts_dir}\\arial.ttf"),
    );

    let mut fonts = FontDefinitions::default();
    fonts
        .font_data
        .insert("ui-cjk".to_owned(), std::sync::Arc::new(FontData::from_owned(ui)));
    fonts.font_data.insert(
        "mono-cjk".to_owned(),
        std::sync::Arc::new(FontData::from_owned(mono)),
    );

    if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
        family.insert(0, "ui-cjk".to_owned());
    } else {
        fonts
            .families
            .insert(FontFamily::Proportional, vec!["ui-cjk".to_owned()]);
    }

    fonts.families.insert(
        Theme::mono_family(),
        vec!["mono-cjk".to_owned(), "ui-cjk".to_owned()],
    );

    for family in [FontFamily::Monospace, FontFamily::Proportional] {
        if let Some(list) = fonts.families.get_mut(&family) {
            if !list.iter().any(|f| f == "mono-cjk") {
                list.push("mono-cjk".to_owned());
            }
        }
    }

    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.text_styles = [
        (TextStyle::Heading, FontId::new(21.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(13.0, Theme::mono_family())),
        (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
    ]
    .into();

    style.spacing.item_spacing = egui::vec2(7.0, 4.0);
    style.spacing.button_padding = egui::vec2(8.0, 3.0);
    style.spacing.menu_margin = egui::Margin::same(4);
    style.spacing.interact_size.y = 18.0;
    // 白底主题：从 egui 自带的 light 出发，再逐项压平（它自带的灰偏暖、边框偏重）。
    style.visuals = egui::Visuals::light();

    let v = &mut style.visuals;
    v.panel_fill = Theme::BG;
    v.window_fill = Theme::BG;
    v.extreme_bg_color = Theme::BG;
    v.faint_bg_color = Theme::PANEL;
    v.window_stroke = egui::Stroke::new(1.0_f32, Theme::BORDER);
    v.window_corner_radius = egui::CornerRadius::same(4);
    v.menu_corner_radius = egui::CornerRadius::same(4);
    v.selection.bg_fill = Theme::SELECTION;
    v.selection.stroke = egui::Stroke::new(1.0_f32, Theme::ACCENT);
    v.hyperlink_color = Theme::ACCENT;
    v.override_text_color = Some(Theme::TEXT);
    v.striped = false;

    v.widgets.noninteractive.bg_fill = Theme::PANEL;
    v.widgets.noninteractive.weak_bg_fill = Theme::PANEL;
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, Theme::BORDER);
    v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, Theme::TEXT);

    v.widgets.inactive.bg_fill = Theme::BG;
    v.widgets.inactive.weak_bg_fill = Theme::PANEL_HI;
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, Theme::BORDER);
    v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, Theme::TEXT);
    v.widgets.inactive.corner_radius = egui::CornerRadius::same(3);

    v.widgets.hovered.bg_fill = Theme::PANEL_HI;
    v.widgets.hovered.weak_bg_fill = Theme::PANEL_HI;
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, Theme::BORDER);
    v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, Theme::TEXT);
    v.widgets.hovered.corner_radius = egui::CornerRadius::same(3);

    // 选中/按下用橘红浅底 + 橘红字，这是界面上唯一的“强调”语义。
    v.widgets.active.bg_fill = Theme::ACCENT_DIM;
    v.widgets.active.weak_bg_fill = Theme::ACCENT_DIM;
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, Theme::ACCENT);
    v.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, Theme::ACCENT);
    v.widgets.active.corner_radius = egui::CornerRadius::same(3);

    v.widgets.open.bg_fill = Theme::ACCENT_DIM;
    v.widgets.open.weak_bg_fill = Theme::ACCENT_DIM;
    v.widgets.open.fg_stroke = egui::Stroke::new(1.0_f32, Theme::ACCENT);

    // 复选框/单选的勾选色也走强调色（egui 默认是蓝）。
    v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, Theme::TEXT);

    // egui 0.31 默认 theme_preference = System：系统切换主题时它会每帧用自带的
    // light/dark 顶掉我们的样式（深色那版曾因此在白底系统上冒出 248 灰的菜单）。
    // 现在锁 Light，两份槽位写同一份自定义样式，系统怎么切都不动。
    ctx.set_theme(egui::ThemePreference::Light);
    ctx.set_style(style.clone());
    ctx.set_style_of(egui::Theme::Dark, style);
    // 原生标题栏跟随：不设的话 Win11 会按系统主题给一条深色标题栏，和白窗口割裂。
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Light));
}