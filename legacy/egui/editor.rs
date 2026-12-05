use crate::doc::Document;
use crate::folds::{self, DocMap};
use crate::highlight;
use crate::lang::Language;
use crate::theme::Theme;
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange, LayoutJob},
    text_edit::TextEditState,
    Color32, Galley, Margin, Pos2, Rect, Sense, Stroke, TextEdit, Ui, Vec2,
};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
pub struct EditorOptions {
    pub highlight: bool,
    pub show_folds: bool,
    pub show_numbers: bool,
}

impl Default for EditorOptions {
    fn default() -> Self {
        Self {
            highlight: true,
            show_folds: true,
            show_numbers: true,
        }
    }
}

#[derive(Clone, PartialEq)]
struct CacheKey {
    doc_id: usize,
    revision: u64,
    font_milli: i32,
    lang: Language,
    highlight: bool,
    folds: bool,
}

#[derive(Clone, Copy, Default)]
struct LineMeta {
    orig_line: usize,
    region: Option<usize>,
    collapsed: bool,
}

pub struct EditorState {
    pub font_size: f32,
    pub show_numbers: bool,
    key: Option<CacheKey>,
    disp: String,
    map: DocMap,
    job: Option<Arc<LayoutJob>>,
    galley: Option<Arc<Galley>>,
    lines: Vec<LineMeta>,
    orig_line_starts: Vec<usize>,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub cursor_byte: usize,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            font_size: 14.0,
            show_numbers: true,
            key: None,
            disp: String::new(),
            map: DocMap::default(),
            job: None,
            galley: None,
            lines: Vec::new(),
            orig_line_starts: Vec::new(),
            cursor_line: 0,
            cursor_col: 0,
            cursor_byte: 0,
        }
    }
}

impl EditorState {
    pub fn invalidate(&mut self) {
        self.key = None;
    }
}

pub struct EditorOutcome {
    pub changed: bool,
    /// 选中字符数（0 表示只有光标没有选区）。
    pub selection: usize,
    pub goto_used: bool,
}

fn region_index_for_line(doc: &Document, line: usize) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (i, r) in doc.folds.regions.iter().enumerate() {
        if r.open_line == line {
            match best {
                Some(b) if doc.folds.regions[b].close_line >= r.close_line => {}
                _ => best = Some(i),
            }
        }
    }
    best
}

fn refresh(
    ui: &Ui,
    state: &mut EditorState,
    doc: &Document,
    opts: EditorOptions,
    doc_id: usize,
) {
    let key = CacheKey {
        doc_id,
        revision: doc.revision,
        font_milli: (state.font_size * 100.0) as i32,
        lang: doc.lang,
        highlight: opts.highlight,
        folds: opts.show_folds,
    };
    if state.key.as_ref() == Some(&key) && state.job.is_some() && state.galley.is_some() {
        return;
    }

    let (disp, map) = folds::build_display(&doc.text, &doc.folds, opts.show_folds);
    let font = Theme.mono(state.font_size);
    let plain_job = LayoutJob {
        text: disp.clone(),
        ..Default::default()
    };
    let job = if opts.highlight {
        highlight::layout_job(&disp, doc.lang, &font, Theme::TEXT)
    } else {
        plain_job
    };
    let job = Arc::new(job);
    let galley = ui.fonts(|f| f.layout_job(job.as_ref().clone()));

    let starts = folds::line_starts(&doc.text);
    let mut lines = Vec::with_capacity(map.segs.len());
    for &(_, os) in &map.segs {
        let idx = starts.partition_point(|s| *s <= os).saturating_sub(1);
        let region = region_index_for_line(doc, idx);
        let collapsed = region
            .map(|r| doc.folds.is_collapsed(doc.folds.regions[r].sig))
            .unwrap_or(false);
        lines.push(LineMeta {
            orig_line: idx,
            region,
            collapsed,
        });
    }

    state.key = Some(key);
    state.disp = disp;
    state.map = map;
    state.job = Some(job);
    state.galley = Some(galley);
    state.lines = lines;
    state.orig_line_starts = starts;
}

fn floor_char_boundary(s: &str, mut i: usize) -> usize {
    if i >= s.len() {
        return s.len();
    }
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub fn show(
    ui: &mut Ui,
    state: &mut EditorState,
    doc: &mut Document,
    opts: EditorOptions,
    doc_id: usize,
) -> EditorOutcome {
    let font = Theme.mono(state.font_size);
    let row_h = ui.fonts(|f| f.row_height(&font));
    let te_id = ui.make_persistent_id(("RustOpen_editor", doc_id));

    // Apply a pending "jump to offset" request before laying out.
    let mut initial_scroll: Option<f32> = None;
    let mut goto_used = false;
    if let Some(target) = doc.goto.take() {
        refresh(ui, state, doc, opts, doc_id);
        let d = floor_char_boundary(&state.disp, state.map.to_disp(target));
        let char_idx = state.disp[..d].chars().count();
        let mut st = TextEditState::load(ui.ctx(), te_id).unwrap_or_default();
        st.cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(char_idx))));
        st.store(ui.ctx(), te_id);
        let line = state.map.disp_line_of(d);
        initial_scroll = Some(((line as f32) * row_h - ui.available_height() * 0.35).max(0.0));
        goto_used = true;
        ui.memory_mut(|m| m.request_focus(te_id));
    }

    refresh(ui, state, doc, opts, doc_id);

    let galley_w = state
        .galley
        .as_ref()
        .map(|g| g.rect.width())
        .unwrap_or(0.0);
    let rows = state.lines.len().max(1);
    let content_h = rows as f32 * row_h + 14.0;
    let total_lines = doc.line_count().max(1);
    let digits = total_lines.to_string().len().max(2);
    let gutter_w = if opts.show_numbers || opts.show_folds {
        (digits as f32 * 8.2 + 30.0).clamp(46.0, 92.0)
    } else {
        10.0
    };

    let mut changed = false;
    let mut disp = std::mem::take(&mut state.disp);
    let galley = state.galley.clone();
    let job = state.job.clone();
    let lang = doc.lang;
    let font_for_layout = font.clone();
    let mut layouter = move |ui: &Ui, s: &str, _w: f32| -> Arc<Galley> {
        if let Some(g) = &galley {
            if g.text() == s {
                return g.clone();
            }
        }
        if let Some(j) = &job {
            if j.text == s {
                let g = ui.fonts(|f| f.layout_job(j.as_ref().clone()));
                return g;
            }
        }
        let j = highlight::layout_job(s, lang, &font_for_layout, Theme::TEXT);
        ui.fonts(|f| f.layout_job(j))
    };

    let mut scroll = egui::ScrollArea::both()
        .auto_shrink([false, false])
        .id_salt(("editor_scroll", doc_id));
    if let Some(off) = initial_scroll {
        scroll = scroll.vertical_scroll_offset(off);
    }

    let mut cursor_line = state.cursor_line;
    let mut cursor_col = state.cursor_col;
    let mut cursor_byte = state.cursor_byte;
    let mut selection = 0usize;
    let mut fold_toggle: Option<usize> = None;
    let mut te_galley_pos = Pos2::ZERO;

    scroll.show(ui, |ui| {
        ui.horizontal_top(|ui| {
            let (gutter_rect, gutter_resp) = ui.allocate_exact_size(
                Vec2::new(gutter_w, content_h),
                Sense::click(),
            );

            let te = TextEdit::multiline(&mut disp)
                .id(te_id)
                .font(font.clone())
                .desired_width((galley_w + 40.0).max(620.0))
                .desired_rows(rows)
                .margin(Margin::symmetric(8, 6))
                .frame(false)
                .lock_focus(true)
                .layouter(&mut layouter);

            let out = te.show(ui);

            te_galley_pos = out.galley_pos;
            let top = out.galley_pos.y;
            let text_rect = Rect::from_min_max(
                Pos2::new(gutter_rect.right(), gutter_rect.top()),
                Pos2::new(
                    ui.min_rect().right().max(out.galley_pos.x + galley_w + 8.0),
                    gutter_rect.bottom(),
                ),
            );

            // current line band
            if cursor_line < state.lines.len() {
                let y = top + cursor_line as f32 * row_h;
                let band = Rect::from_min_max(
                    Pos2::new(gutter_rect.left(), y),
                    Pos2::new(text_rect.right(), y + row_h),
                );
                if band.intersects(ui.clip_rect()) {
                    ui.painter()
                        .rect_filled(band, 0.0, Theme::ROW_BAND);
                }
            }

            // gutter background + numbers + fold chevrons
            ui.painter().rect_filled(
                gutter_rect,
                0.0,
                Theme::GUTTER,
            );
            ui.painter().line_segment(
                [
                    Pos2::new(gutter_rect.right() - 0.5, gutter_rect.top()),
                    Pos2::new(gutter_rect.right() - 0.5, gutter_rect.bottom()),
                ],
                Stroke::new(1.0_f32, Theme::BORDER),
            );

            let clip = ui.clip_rect();
            let num_font = Theme.mono(state.font_size - 1.0);
            let num_color = Theme::GUTTER_TEXT;
            let cur_color = Theme::ACCENT;
            for (i, meta) in state.lines.iter().enumerate() {
                let y = top + i as f32 * row_h;
                if y + row_h < clip.top() || y > clip.bottom() {
                    continue;
                }
                if i == cursor_line {
                    ui.painter().rect_filled(
                        Rect::from_min_size(
                            Pos2::new(gutter_rect.left(), y),
                            Vec2::new(3.0, row_h),
                        ),
                        0.0,
                        Theme::ACCENT,
                    );
                }
                if opts.show_numbers {
                    let txt = format!("{}", meta.orig_line + 1);
                    ui.painter().text(
                        Pos2::new(gutter_rect.right() - 8.0, y + row_h * 0.5),
                        egui::Align2::RIGHT_CENTER,
                        txt,
                        num_font.clone(),
                        if i == cursor_line { cur_color } else { num_color },
                    );
                }
                if let Some(ri) = meta.region {
                    let region = &doc.folds.regions[ri];
                    let cx = gutter_rect.left() + 9.0;
                    let cy = y + row_h * 0.5;
                    let color = if meta.collapsed {
                        Theme::WARN
                    } else {
                        Theme::GUTTER_ICON
                    };
                    draw_chevron(ui.painter(), Pos2::new(cx, cy), !meta.collapsed, color);
                    if meta.collapsed {
                        let hidden = region.close_line.saturating_sub(region.open_line);
                        ui.painter().text(
                            Pos2::new(cx + 7.0, cy),
                            egui::Align2::LEFT_CENTER,
                            format!("{hidden}"),
                            Theme.mono((state.font_size - 3.0).max(9.0)),
                            Theme::GUTTER_TEXT,
                        );
                    }
                }
            }

            if gutter_resp.clicked() {
                if let Some(pos) = gutter_resp.interact_pointer_pos() {
                    let idx = ((pos.y - top) / row_h).floor();
                    if idx >= 0.0 && (idx as usize) < state.lines.len() {
                        if let Some(ri) = state.lines[idx as usize].region {
                            fold_toggle = Some(ri);
                        }
                    }
                }
            }

            if let Some(cr) = out.cursor_range {
                let a = disp
                    .char_indices()
                    .nth(cr.primary.ccursor.index)
                    .map(|(b, _)| b)
                    .unwrap_or(disp.len());
                let b = disp
                    .char_indices()
                    .nth(cr.secondary.ccursor.index)
                    .map(|(b, _)| b)
                    .unwrap_or(disp.len());
                selection = disp[a.min(b)..a.max(b)].chars().count();
                let cc = cr.primary.ccursor;
                if cc.index <= disp.len() {
                    let start = disp
                        .char_indices()
                        .nth(cc.index)
                        .map(|(b, _)| b)
                        .unwrap_or(disp.len());
                    let orig = state.map.to_orig(start);
                    let line = state
                        .orig_line_starts
                        .partition_point(|s| *s <= orig)
                        .saturating_sub(1);
                    let ls = state
                        .orig_line_starts
                        .get(line)
                        .copied()
                        .unwrap_or(0)
                        .min(orig);
                    cursor_byte = orig;
                    cursor_col = doc.text[ls..orig].chars().count();
                    cursor_line = state.map.disp_line_of(start);
                }
            }

            if out.response.changed() {
                let restored = folds::restore(&doc.text, &state.map, &disp);
                if restored != doc.text {
                    doc.text = restored;
                    doc.on_text_changed();
                    changed = true;
                }
                state.key = None;
            }
        });
    });

    let _ = te_galley_pos;
    if changed {
        // `disp` was consumed by the widget; next refresh rebuilds it.
    } else {
        state.disp = disp;
    }

    if let Some(ri) = fold_toggle {
        let sig = doc.folds.regions[ri].sig;
        doc.folds.toggle(sig);
        doc.revision = doc.revision.wrapping_add(1);
        state.key = None;
    }

    state.cursor_line = cursor_line;
    state.cursor_col = cursor_col;
    state.cursor_byte = cursor_byte;

    EditorOutcome { changed, goto_used, selection }
}

fn draw_chevron(painter: &egui::Painter, c: Pos2, down: bool, color: Color32) {
    let r = 4.0;
    let pts = if down {
        vec![
            Pos2::new(c.x - r, c.y - r * 0.45),
            Pos2::new(c.x + r, c.y - r * 0.45),
            Pos2::new(c.x, c.y + r * 0.6),
        ]
    } else {
        vec![
            Pos2::new(c.x - r * 0.45, c.y - r),
            Pos2::new(c.x + r * 0.6, c.y),
            Pos2::new(c.x - r * 0.45, c.y + r),
        ]
    };
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}