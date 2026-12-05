//! 工具栏图标：全部用 `Painter` 画 1.35px 矢量线条，不依赖字体里的符号。
//! 好处是缩放、深色/浅色切换都不会出现豆腐块，也不会像 emoji 那样抢眼。

use eframe::egui::{self, Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2};

use crate::theme::Theme;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    NewFile,
    OpenFile,
    Save,
    Find,
    FoldAll,
    UnfoldAll,
    Outline,
    Preview,
    LineNumbers,
    Chevron,
}

pub fn tool_button(ui: &mut Ui, icon: Icon, active: bool, tip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(26.0, Theme::ROW_H - 2.0),
        Sense::click(),
    );
    let bg = if resp.is_pointer_button_down_on() {
        Theme::PANEL_DOWN
    } else if resp.hovered() {
        Theme::PANEL_HI
    } else if active {
        Theme::ACCENT_DIM
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect.shrink(1.0), 3, bg);
    }
    let fg = if active {
        Theme::ACCENT
    } else if resp.hovered() {
        Theme::TEXT
    } else {
        Theme::DIM
    };
    draw(ui.painter(), icon, Rect::from_center_size(rect.center(), Vec2::splat(14.0)), fg);
    resp.on_hover_text(tip)
}

/// 1px 竖直分隔线，用来把工具按钮分组。
pub fn tool_separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(9.0, Theme::ROW_H - 2.0), Sense::hover());
    let c = rect.center();
    ui.painter().line_segment(
        [
            Pos2::new(c.x, c.y - 7.0),
            Pos2::new(c.x, c.y + 7.0),
        ],
        Stroke::new(1.0_f32, Theme::BORDER),
    );
}

pub fn draw(p: &egui::Painter, icon: Icon, r: Rect, color: Color32) {
    let s = Stroke::new(1.2_f32, color);
    let (x0, y0, x1, y1) = (r.left(), r.top(), r.right(), r.bottom());
    let pt = |x: f32, y: f32| Pos2::new(x0 + x, y0 + y);
    let line = |a: Pos2, b: Pos2| p.line_segment([a, b], s);

    match icon {
        Icon::NewFile => {
            p.add(Shape::convex_polygon(
                vec![pt(3.0, 1.5), pt(10.0, 1.5), pt(10.0, 12.5), pt(3.0, 12.5)],
                Color32::TRANSPARENT,
                s,
            ));
            line(pt(9.5, 8.0), pt(13.0, 8.0));
            line(pt(11.25, 6.25), pt(11.25, 9.75));
        }
        Icon::OpenFile => {
            p.add(Shape::convex_polygon(
                vec![
                    pt(1.0, 12.5),
                    pt(1.0, 4.0),
                    pt(5.2, 4.0),
                    pt(6.6, 6.0),
                    pt(13.0, 6.0),
                    pt(13.0, 12.5),
                ],
                Color32::TRANSPARENT,
                s,
            ));
            line(pt(2.6, 8.4), pt(11.4, 8.4));
        }
        Icon::Save => {
            p.rect_stroke(r.shrink(1.0), 1.5, s, egui::StrokeKind::Inside);
            p.rect_stroke(
                Rect::from_min_max(pt(4.0, 1.0), pt(10.0, 5.2)),
                0.0,
                s,
                egui::StrokeKind::Inside,
            );
            p.rect_stroke(
                Rect::from_min_max(pt(3.4, 8.2), pt(10.6, 13.0)),
                0.0,
                s,
                egui::StrokeKind::Inside,
            );
        }
        Icon::Find => {
            p.circle_stroke(pt(5.8, 5.8), 4.0, s);
            line(pt(8.9, 8.9), pt(12.6, 12.6));
        }
        Icon::FoldAll => {
            line(pt(2.0, 2.4), pt(12.0, 2.4));
            p.add(Shape::convex_polygon(
                vec![pt(4.6, 12.4), pt(9.4, 12.4), pt(7.0, 7.4)],
                Color32::TRANSPARENT,
                s,
            ));
        }
        Icon::UnfoldAll => {
            line(pt(2.0, 11.6), pt(12.0, 11.6));
            p.add(Shape::convex_polygon(
                vec![pt(4.6, 1.6), pt(9.4, 1.6), pt(7.0, 6.6)],
                Color32::TRANSPARENT,
                s,
            ));
        }
        Icon::Outline => {
            for (i, y) in [3.2_f32, 7.0, 10.8].iter().enumerate() {
                p.circle_filled(pt(1.8, *y), if i == 0 { 1.5 } else { 1.1 }, color);
                line(pt(5.0, *y), pt(13.0, *y));
            }
        }
        Icon::Preview => {
            p.rect_stroke(Rect::from_min_max(pt(1.0, 2.2), pt(13.0, 11.8)), 1.0, s, egui::StrokeKind::Inside);
            line(pt(7.4, 2.2), pt(7.4, 11.8));
            line(pt(3.2, 5.2), pt(5.4, 5.2));
            line(pt(3.2, 7.0), pt(5.4, 7.0));
            line(pt(3.2, 8.8), pt(5.4, 8.8));
        }
        Icon::LineNumbers => {
            line(pt(4.6, 2.0), pt(4.6, 12.0));
            line(pt(9.4, 2.0), pt(9.4, 12.0));
            line(pt(1.6, 4.6), pt(12.4, 4.6));
            line(pt(1.6, 9.4), pt(12.4, 9.4));
        }
        Icon::Chevron => {
            p.add(Shape::convex_polygon(
                vec![pt(4.0, 5.6), pt(10.0, 5.6), pt(7.0, 9.6)],
                color,
                Stroke::NONE,
            ));
        }
    }
    let _ = (x1, y1);
}