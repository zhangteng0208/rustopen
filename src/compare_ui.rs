//! 只读文件对比工作区：不可变快照、后台计算、虚拟差异列表与来源选择。
//!
//! 这里是 `ui` 的子模块，以便复用应用的窗口焦点、系统文件对话框与主题；
//! 差异算法本身留在 `diff`，文件读取与预算检查留在 `compare`。

use super::*;
use crate::compare::{self, CompareOutput, SourceOrigin, SourceSnapshot};
use crate::diff::{DiffResult, RowKind};
use std::ops::Range;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

const ROW_HEIGHT: f32 = 25.0;
const GUTTER_WIDTH: f32 = 52.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    A,
    B,
}

impl Slot {
    fn badge(self) -> &'static str {
        match self {
            Slot::A => "A · 基准",
            Slot::B => "B · 对照",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Slot::A => "基准 A",
            Slot::B => "对照 B",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum CompareChoice {
    Tab(usize),
    File(PathBuf),
}

#[derive(Clone)]
struct CompareConfig {
    left: Option<CompareChoice>,
    right: Option<CompareChoice>,
    /// 候选列表或“从磁盘选择”当前要填充的一侧。
    picking: Option<Slot>,
    message: Option<String>,
}

enum Prepared {
    Ready(SourceSnapshot),
    Disk(PathBuf),
}

fn prepare_snapshot(prepared: Prepared) -> Result<SourceSnapshot, String> {
    match prepared {
        Prepared::Ready(snapshot) => Ok(snapshot),
        Prepared::Disk(path) => SourceSnapshot::from_disk(&path),
    }
}

fn compute_comparison(a: Prepared, b: Prepared) -> Result<CompareOutput, String> {
    let a = prepare_snapshot(a)?;
    let b = prepare_snapshot(b)?;
    compare::run(a, b)
}

enum Phase {
    Closed,
    Config(CompareConfig),
    Loading {
        generation: u64,
        receiver: Receiver<Result<CompareOutput, String>>,
        left: CompareChoice,
        right: CompareChoice,
    },
    Viewing(Box<CompareView>),
}

pub(super) struct CompareState {
    phase: Phase,
    generation: u64,
    /// “更换来源”或重新打开配置时暂存旧结果；取消配置后原地恢复。
    previous_view: Option<Box<CompareView>>,
}

impl Default for CompareState {
    fn default() -> Self {
        Self {
            phase: Phase::Closed,
            generation: 0,
            previous_view: None,
        }
    }
}

impl CompareState {
    pub(super) fn is_viewing(&self) -> bool {
        matches!(self.phase, Phase::Viewing(_))
    }

    pub(super) fn is_overlay_open(&self) -> bool {
        matches!(self.phase, Phase::Config(_) | Phase::Loading { .. })
    }

    pub(super) fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.phase = Phase::Closed;
        self.previous_view = None;
    }

    fn stash_view_for_config(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if let Phase::Viewing(_) = self.phase {
            let Phase::Viewing(view) = std::mem::replace(&mut self.phase, Phase::Closed) else {
                unreachable!();
            };
            self.previous_view = Some(view);
        } else {
            self.phase = Phase::Closed;
            self.previous_view = None;
        }
    }

    fn dismiss_overlay(&mut self) {
        if let Some(previous) = self.previous_view.take() {
            self.generation = self.generation.wrapping_add(1);
            self.phase = Phase::Viewing(previous);
        } else {
            self.reset();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    SideBySide,
    Unified,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UnifiedPart {
    Full,
    Old,
    New,
}

#[derive(Clone, Copy)]
struct UnifiedEntry {
    /// 对应的并排行索引，当前差异块高亮和导航都用它。
    row: usize,
    kind: RowKind,
    a: Option<u32>,
    b: Option<u32>,
    part: UnifiedPart,
}

enum DisplayRows {
    Side(Rc<Vec<usize>>),
    Unified(Rc<Vec<UnifiedEntry>>),
}

struct CompareView {
    output: Rc<CompareOutput>,
    choices: (CompareChoice, CompareChoice),
    mode: ViewMode,
    only_changes: bool,
    display: Rc<DisplayRows>,
    hunk_index: Option<usize>,
    scroll: VirtualListScrollHandle,
}

impl CompareView {
    fn new(output: CompareOutput, left: CompareChoice, right: CompareChoice) -> Self {
        let mut view = Self {
            output: Rc::new(output),
            choices: (left, right),
            mode: ViewMode::SideBySide,
            only_changes: false,
            display: Rc::new(DisplayRows::Side(Rc::new(Vec::new()))),
            hunk_index: None,
            scroll: VirtualListScrollHandle::new(),
        };
        view.rebuild_display();
        if !view.output.diff.hunk_starts.is_empty() {
            view.hunk_index = Some(0);
            view.scroll_current();
        }
        view
    }

    fn display_count(&self) -> usize {
        match self.display.as_ref() {
            DisplayRows::Side(rows) => rows.len(),
            DisplayRows::Unified(rows) => rows.len(),
        }
    }

    fn rebuild_display(&mut self) {
        let rows = &self.output.diff.rows;
        self.display = match self.mode {
            ViewMode::SideBySide => {
                let visible: Vec<usize> = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| !self.only_changes || row.kind != RowKind::Equal)
                    .map(|(index, _)| index)
                    .collect();
                Rc::new(DisplayRows::Side(Rc::new(visible)))
            }
            ViewMode::Unified => {
                let mut visible = Vec::with_capacity(rows.len() + rows.len() / 8);
                for (index, row) in rows.iter().enumerate() {
                    if row.kind == RowKind::Equal {
                        if !self.only_changes {
                            visible.push(UnifiedEntry {
                                row: index,
                                kind: RowKind::Equal,
                                a: row.a,
                                b: row.b,
                                part: UnifiedPart::Full,
                            });
                        }
                    } else if row.kind == RowKind::Replace {
                        visible.push(UnifiedEntry {
                            row: index,
                            kind: RowKind::Delete,
                            a: row.a,
                            b: None,
                            part: UnifiedPart::Old,
                        });
                        visible.push(UnifiedEntry {
                            row: index,
                            kind: RowKind::Insert,
                            a: None,
                            b: row.b,
                            part: UnifiedPart::New,
                        });
                    } else {
                        visible.push(UnifiedEntry {
                            row: index,
                            kind: row.kind,
                            a: row.a,
                            b: row.b,
                            part: UnifiedPart::Full,
                        });
                    }
                }
                Rc::new(DisplayRows::Unified(Rc::new(visible)))
            }
        };
    }

    fn hunk_position(&self, hunk: usize) -> Option<usize> {
        let start = *self.output.diff.hunk_starts.get(hunk)?;
        match self.display.as_ref() {
            DisplayRows::Side(rows) => rows.binary_search(&start).ok(),
            DisplayRows::Unified(rows) => {
                let position = rows.partition_point(|entry| entry.row < start);
                rows.get(position)
                    .is_some_and(|entry| entry.row == start)
                    .then_some(position)
            }
        }
    }

    fn scroll_current(&self) {
        if let Some(position) = self.hunk_index.and_then(|hunk| self.hunk_position(hunk)) {
            self.scroll.scroll_to_item(position, ScrollStrategy::Center);
        }
    }

    fn toggle_mode(&mut self) {
        self.mode = match self.mode {
            ViewMode::SideBySide => ViewMode::Unified,
            ViewMode::Unified => ViewMode::SideBySide,
        };
        self.rebuild_display();
        self.scroll_current();
    }

    fn toggle_only_changes(&mut self) {
        self.only_changes = !self.only_changes;
        self.rebuild_display();
        if self.hunk_index.is_none() {
            self.hunk_index = (!self.output.diff.hunk_starts.is_empty()).then_some(0);
        }
        self.scroll_current();
    }

    /// 循环定位到下一处或上一处差异，并返回新的块编号。
    fn step(&mut self, forward: bool) -> Option<usize> {
        let count = self.output.diff.hunk_starts.len();
        if count == 0 {
            return None;
        }
        let next = match (self.hunk_index, forward) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(current), true) => (current + 1) % count,
            (Some(current), false) => (current + count - 1) % count,
        };
        self.hunk_index = Some(next);
        self.scroll_current();
        Some(next)
    }
}

fn selected_hunk_row(diff: &DiffResult, current: Option<usize>, row: usize) -> bool {
    let Some(current) = current else {
        return false;
    };
    let Some(&start) = diff.hunk_starts.get(current) else {
        return false;
    };
    let end = diff
        .hunk_starts
        .get(current + 1)
        .copied()
        .unwrap_or(diff.rows.len());
    row >= start
        && row < end
        && diff
            .rows
            .get(row)
            .is_some_and(|item| item.kind != RowKind::Equal)
}

#[derive(Clone)]
struct DiffPalette {
    removed_bg: Hsla,
    removed_strong: Hsla,
    added_bg: Hsla,
    added_strong: Hsla,
    empty_bg: Hsla,
    normal_bg: Hsla,
    normal_gutter_bg: Hsla,
    error: Hsla,
}

impl DiffPalette {
    fn new(dark: bool, theme: &Theme) -> Self {
        let (removed_bg, removed_strong, added_bg, added_strong, empty_bg, error) = if dark {
            (
                rgb(0x3A1B20),
                rgb(0x7A2E38),
                rgb(0x143828),
                rgb(0x226B4A),
                rgb(0x14161A),
                rgb(0xFF8A80),
            )
        } else {
            (
                rgb(0xFCE8E8),
                rgb(0xF6B8B8),
                rgb(0xE3F4E8),
                rgb(0xA9DFB8),
                rgb(0xF1F2F4),
                rgb(0xB42318),
            )
        };
        Self {
            removed_bg: removed_bg.into(),
            removed_strong: removed_strong.into(),
            added_bg: added_bg.into(),
            added_strong: added_strong.into(),
            empty_bg: empty_bg.into(),
            normal_bg: theme.colors.background,
            normal_gutter_bg: theme.colors.list,
            error: error.into(),
        }
    }
}

fn gutter(line: Option<u32>, marker: &'static str, bg: Hsla, fg: Hsla, font: &str) -> Div {
    let number = line
        .map(|value| (value as usize + 1).to_string())
        .unwrap_or_default();
    div()
        .w(px(GUTTER_WIDTH))
        .h_full()
        .flex()
        .items_center()
        .justify_end()
        .gap_1()
        .pr_2()
        .bg(bg)
        .text_color(fg)
        .font_family(font.to_owned())
        .text_size(px(12.0))
        .child(div().w(px(12.0)).child(marker))
        .child(div().child(number))
}

fn rich_text(
    text: &str,
    inline: Option<Range<usize>>,
    fg: Hsla,
    strong_bg: Hsla,
    base_bg: Hsla,
    font: &str,
) -> Div {
    let mut line = div()
        .flex()
        .items_center()
        .h_full()
        .overflow_hidden()
        .whitespace_nowrap()
        .bg(base_bg)
        .text_color(fg)
        .font_family(font.to_owned())
        .text_size(px(12.5));
    let valid = inline.filter(|range| {
        range.start < range.end
            && range.end <= text.len()
            && text.is_char_boundary(range.start)
            && text.is_char_boundary(range.end)
    });
    if let Some(range) = valid {
        if range.start > 0 {
            line = line.child(div().h_full().child(text[..range.start].to_string()));
        }
        line = line.child(
            div()
                .h_full()
                .bg(strong_bg)
                .child(text[range.clone()].to_string()),
        );
        if range.end < text.len() {
            line = line.child(div().h_full().child(text[range.end..].to_string()));
        }
    } else {
        line = line.child(text.to_string());
    }
    line
}

#[allow(clippy::too_many_arguments)]
fn side_pane(
    text: Option<&str>,
    line: Option<u32>,
    left: bool,
    kind: RowKind,
    inline: Option<Range<usize>>,
    palette: &DiffPalette,
    fg: Hsla,
    font: &str,
) -> Div {
    let removed = kind == RowKind::Delete || (kind == RowKind::Replace && left);
    let added = kind == RowKind::Insert || (kind == RowKind::Replace && !left);
    let empty = text.is_none();
    let base_bg = if empty {
        palette.empty_bg
    } else if removed {
        palette.removed_bg
    } else if added {
        palette.added_bg
    } else {
        palette.normal_bg
    };
    let gutter_bg = if empty {
        palette.empty_bg
    } else if removed {
        palette.removed_strong
    } else if added {
        palette.added_strong
    } else {
        palette.normal_gutter_bg
    };
    let marker = if empty {
        ""
    } else if removed {
        "-"
    } else if added {
        "+"
    } else {
        ""
    };
    let strong_bg = if removed {
        palette.removed_strong
    } else {
        palette.added_strong
    };
    let mut pane = div()
        .flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .bg(base_bg)
        .child(gutter(line, marker, gutter_bg, fg, font));
    if let Some(text) = text {
        pane = pane.child(rich_text(text, inline, fg, strong_bg, base_bg, font));
    }
    pane
}

#[allow(clippy::too_many_arguments)]
fn unified_row(
    index: usize,
    entry: UnifiedEntry,
    output: &CompareOutput,
    selected: bool,
    palette: &DiffPalette,
    fg: Hsla,
    border: Hsla,
    accent: Hsla,
    font: &str,
) -> AnyElement {
    let removed = entry.kind == RowKind::Delete;
    let added = entry.kind == RowKind::Insert;
    let base_bg = if removed {
        palette.removed_bg
    } else if added {
        palette.added_bg
    } else {
        palette.normal_bg
    };
    let old_gutter_bg = if removed {
        palette.removed_strong
    } else if added {
        palette.empty_bg
    } else {
        palette.normal_gutter_bg
    };
    let new_gutter_bg = if added {
        palette.added_strong
    } else if removed {
        palette.empty_bg
    } else {
        palette.normal_gutter_bg
    };
    let old_marker = if removed { "-" } else { "" };
    let new_marker = if added { "+" } else { "" };
    let (text, inline, strong_bg) = if removed {
        (
            entry
                .a
                .and_then(|line| output.diff.a_lines.get(line as usize))
                .map(String::as_str),
            (entry.part == UnifiedPart::Old)
                .then(|| output.inline.get(entry.row).and_then(|item| item.as_ref()))
                .flatten()
                .map(|ranges| ranges.0.clone()),
            palette.removed_strong,
        )
    } else if added {
        (
            entry
                .b
                .and_then(|line| output.diff.b_lines.get(line as usize))
                .map(String::as_str),
            (entry.part == UnifiedPart::New)
                .then(|| output.inline.get(entry.row).and_then(|item| item.as_ref()))
                .flatten()
                .map(|ranges| ranges.1.clone()),
            palette.added_strong,
        )
    } else {
        (
            entry
                .a
                .and_then(|line| output.diff.a_lines.get(line as usize))
                .map(String::as_str),
            None,
            palette.added_strong,
        )
    };
    let mut row = div()
        .id(("compare-row", index))
        .flex()
        .w_full()
        .h(px(ROW_HEIGHT))
        .overflow_hidden()
        .bg(base_bg)
        .when(selected, |el| el.bg(base_bg))
        .child(div().w(px(3.0)).h_full().when(selected, |el| el.bg(accent)))
        .child(gutter(entry.a, old_marker, old_gutter_bg, fg, font));
    // 统一视图第二条行号栏较窄，给正文腾出空间。
    row = row.child(
        div()
            .w(px(GUTTER_WIDTH - 8.0))
            .h_full()
            .flex()
            .items_center()
            .justify_end()
            .gap_1()
            .pr_2()
            .bg(new_gutter_bg)
            .text_color(fg)
            .font_family(font.to_owned())
            .text_size(px(12.0))
            .child(div().w(px(12.0)).child(new_marker))
            .child(
                entry
                    .b
                    .map(|value| (value as usize + 1).to_string())
                    .unwrap_or_default(),
            ),
    );
    row = row.child(div().w(px(1.0)).h_full().bg(border));
    if let Some(text) = text {
        row = row.child(rich_text(text, inline, fg, strong_bg, base_bg, font));
    }
    row.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn pane_header(
    badge: &'static str,
    title: &str,
    detail: &str,
    disk: bool,
    theme: &Theme,
    accent: Hsla,
) -> Div {
    let origin = if disk {
        "磁盘快照"
    } else {
        "编辑器缓冲"
    };
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .child(
            div()
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(theme.colors.list_hover)
                .text_xs()
                .text_color(accent)
                .child(badge),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.colors.foreground)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(title.to_string()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.colors.muted_foreground)
                                .child(origin),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.colors.muted_foreground)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(detail.to_string()),
                ),
        )
}

impl RustOpenApp {
    fn compare_tab_eligible(&self, index: usize) -> bool {
        self.docs.get(index).is_some_and(|doc| {
            matches!(doc.kind, DocKind::Code | DocKind::Markdown)
                && doc.editor.is_some()
                && !doc.read_only
        })
    }

    fn compare_choice_info(&self, choice: &CompareChoice) -> (String, String) {
        match choice {
            CompareChoice::Tab(index) => match self.docs.get(*index) {
                Some(doc) => {
                    let detail = match &doc.path {
                        Some(path) => format!(
                            "{} · {}",
                            if doc.dirty {
                                "未保存缓冲（打开对比时的快照）"
                            } else {
                                "编辑器缓冲"
                            },
                            path.display()
                        ),
                        None => {
                            if doc.dirty {
                                "未命名缓冲 · 有未保存修改".to_string()
                            } else {
                                "未命名缓冲".to_string()
                            }
                        }
                    };
                    (doc.title.clone(), detail)
                }
                None => ("已关闭的标签".to_string(), "请重新选择来源".to_string()),
            },
            CompareChoice::File(path) => {
                let title = file_name_of(path);
                let detail = path.display().to_string();
                (title, detail)
            }
        }
    }

    fn compare_prepare_choice(&self, choice: &CompareChoice) -> Result<Prepared, String> {
        match choice {
            CompareChoice::Tab(index) => {
                let doc = self
                    .docs
                    .get(*index)
                    .ok_or_else(|| "所选标签已经关闭，请重新选择来源。".to_string())?;
                if !matches!(doc.kind, DocKind::Code | DocKind::Markdown)
                    || doc.editor.is_none()
                    || doc.read_only
                {
                    return Err(format!(
                        "「{}」不是可比较的可编辑文本；请选择文本标签或磁盘文件。",
                        doc.title
                    ));
                }
                let (title, detail) = self.compare_choice_info(choice);
                let snapshot = SourceSnapshot::from_buffer(
                    title,
                    detail,
                    doc.text.to_string(),
                    doc.eol,
                    doc.encoding,
                )?;
                Ok(Prepared::Ready(snapshot))
            }
            CompareChoice::File(path) => Ok(Prepared::Disk(path.clone())),
        }
    }

    fn compare_config_error(&mut self, message: String, cx: &mut Context<Self>) {
        if let Phase::Config(config) = &mut self.compare.phase {
            config.message = Some(message);
        }
        cx.notify();
    }

    fn compare_pick_slot(&mut self, slot: Slot, cx: &mut Context<Self>) {
        if let Phase::Config(config) = &mut self.compare.phase {
            config.picking = Some(slot);
            config.message = None;
            cx.notify();
        }
    }

    fn compare_assign(&mut self, slot: Slot, choice: CompareChoice, cx: &mut Context<Self>) {
        if let Phase::Config(config) = &mut self.compare.phase {
            match slot {
                Slot::A => config.left = Some(choice),
                Slot::B => config.right = Some(choice),
            }
            config.message = None;
            cx.notify();
        }
    }

    fn compare_choice_dir(&self, choice: &CompareChoice) -> Option<PathBuf> {
        match choice {
            CompareChoice::Tab(index) => self
                .docs
                .get(*index)
                .and_then(|doc| doc.path.as_deref())
                .and_then(Path::parent)
                .map(Path::to_path_buf),
            CompareChoice::File(path) => path.parent().map(Path::to_path_buf),
        }
    }

    fn compare_browse_file(&mut self, cx: &mut Context<Self>) {
        let Phase::Config(config) = &self.compare.phase else {
            return;
        };
        let slot = config.picking.unwrap_or(Slot::B);
        let selected = match slot {
            Slot::A => config.left.as_ref(),
            Slot::B => config.right.as_ref(),
        };
        let dir = selected
            .and_then(|choice| self.compare_choice_dir(choice))
            .or_else(|| {
                (!self.settings.last_dir.is_empty()).then(|| PathBuf::from(&self.settings.last_dir))
            });
        self.start_dialog(DialogKind::CompareFiles, dir, None, cx);
    }

    pub(super) fn compare_file_picked(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let slot = match &self.compare.phase {
            Phase::Config(config) => config.picking.unwrap_or(Slot::B),
            _ => return,
        };
        self.compare_assign(slot, CompareChoice::File(path), cx);
    }

    fn compare_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Config(config) = &self.compare.phase else {
            return;
        };
        let (Some(left), Some(right)) = (config.left.clone(), config.right.clone()) else {
            self.compare_config_error("请先为基准 A 和对照 B 各选择一份来源。".to_string(), cx);
            return;
        };
        let prepared_left = match self.compare_prepare_choice(&left) {
            Ok(value) => value,
            Err(message) => {
                self.compare_config_error(format!("基准 A：{message}"), cx);
                return;
            }
        };
        let prepared_right = match self.compare_prepare_choice(&right) {
            Ok(value) => value,
            Err(message) => {
                self.compare_config_error(format!("对照 B：{message}"), cx);
                return;
            }
        };
        let left_info = self.compare_choice_info(&left);
        let right_info = self.compare_choice_info(&right);
        let generation = self.compare.generation.wrapping_add(1);
        self.compare.generation = generation;
        let (tx, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(compute_comparison(prepared_left, prepared_right));
        });
        self.compare.phase = Phase::Loading {
            generation,
            receiver,
            left,
            right,
        };
        // 来源按钮不能一直持有键盘焦点；对比期间由根视图接收 F8 / Esc。
        window.focus(&self.focus, cx);
        self.notify_message(
            format!("正在后台比较「{}」与「{}」…", left_info.0, right_info.0),
            cx,
        );
    }

    pub(super) fn open_compare_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let left = if self.compare_tab_eligible(self.active) {
            Some(CompareChoice::Tab(self.active))
        } else {
            (0..self.docs.len())
                .find(|index| self.compare_tab_eligible(*index))
                .map(CompareChoice::Tab)
        };
        let right = match &left {
            Some(CompareChoice::Tab(index)) => {
                let disk = self
                    .docs
                    .get(*index)
                    .and_then(|doc| doc.path.as_ref())
                    .filter(|path| path.is_file())
                    .map(|path| CompareChoice::File(path.clone()));
                disk.or_else(|| {
                    (0..self.docs.len())
                        .find(|other| other != index && self.compare_tab_eligible(*other))
                        .map(CompareChoice::Tab)
                })
            }
            _ => None,
        };
        let picking = if left.is_none() { Slot::A } else { Slot::B };
        self.compare.stash_view_for_config();
        self.compare.phase = Phase::Config(CompareConfig {
            left,
            right,
            picking: Some(picking),
            message: None,
        });
        self.palette_open = false;
        self.show_activity = false;
        self.menu = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn compare_reopen_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Viewing(view) = &self.compare.phase else {
            return;
        };
        let (left, right) = view.choices.clone();
        self.compare.stash_view_for_config();
        self.compare.phase = Phase::Config(CompareConfig {
            left: Some(left),
            right: Some(right),
            picking: Some(Slot::B),
            message: None,
        });
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn compare_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.compare.dismiss_overlay();
        if self.compare.is_viewing() || self.docs.is_empty() {
            window.focus(&self.focus, cx);
        } else {
            self.focus_active(window, cx);
        }
        cx.notify();
    }

    fn compare_toggle_mode(&mut self, cx: &mut Context<Self>) {
        if let Phase::Viewing(view) = &mut self.compare.phase {
            view.toggle_mode();
            cx.notify();
        }
    }

    fn compare_toggle_only_changes(&mut self, cx: &mut Context<Self>) {
        if let Phase::Viewing(view) = &mut self.compare.phase {
            view.toggle_only_changes();
            cx.notify();
        }
    }

    pub(super) fn compare_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Phase::Viewing(view) = &mut self.compare.phase {
            view.step(forward);
            cx.notify();
        }
    }

    /// 由 ticker 轮询后台线程；过期代际的结果直接丢弃。
    pub(super) fn poll_compare(&mut self, cx: &mut Context<Self>) -> bool {
        let phase = std::mem::replace(&mut self.compare.phase, Phase::Closed);
        match phase {
            Phase::Loading {
                generation,
                receiver,
                left,
                right,
            } => {
                match receiver.try_recv() {
                    Ok(Ok(output)) => {
                        let changed = output.diff.changed_blocks;
                        let insertions = output.diff.insertions;
                        let deletions = output.diff.deletions;
                        let message = if changed == 0 {
                            if output.diff.trailing_newline_diff {
                                "对比就绪：行内容一致，仅文件末尾换行不同。".to_string()
                            } else {
                                "对比就绪：两份文本内容一致。".to_string()
                            }
                        } else {
                            format!("对比就绪：{changed} 处差异，+{insertions} −{deletions}；只读快照。")
                        };
                        let view = CompareView::new(output, left, right);
                        self.compare.previous_view = None;
                        self.compare.phase = Phase::Viewing(Box::new(view));
                        self.notify_message(message, cx);
                        true
                    }
                    Ok(Err(message)) => {
                        self.compare.phase = Phase::Config(CompareConfig {
                            left: Some(left),
                            right: Some(right),
                            picking: Some(Slot::B),
                            message: Some(message),
                        });
                        cx.notify();
                        true
                    }
                    Err(TryRecvError::Empty) => {
                        self.compare.phase = Phase::Loading {
                            generation,
                            receiver,
                            left,
                            right,
                        };
                        false
                    }
                    Err(TryRecvError::Disconnected) => {
                        self.compare.phase = Phase::Config(CompareConfig {
                            left: Some(left),
                            right: Some(right),
                            picking: Some(Slot::B),
                            message: Some("对比后台任务意外中止，请重试。".to_string()),
                        });
                        cx.notify();
                        true
                    }
                }
            }
            other => {
                self.compare.phase = other;
                false
            }
        }
    }

    pub(super) fn compare_overlay(
        &mut self,
        entity: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        match &self.compare.phase {
            Phase::Config(config) => {
                let config = config.clone();
                self.compare_config_dialog(entity, &theme, config, cx)
            }
            Phase::Loading { left, right, .. } => {
                let left_info = self.compare_choice_info(left);
                let right_info = self.compare_choice_info(right);
                let cancel_entity = entity.clone();
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(theme.colors.overlay)
                    .child(
                        div()
                            .w(px(560.0))
                            .p_5()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .rounded_lg()
                            .bg(theme.colors.popover)
                            .border_1()
                            .border_color(theme.colors.border)
                            .child(div().text_lg().child("正在准备对比…"))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.colors.muted_foreground)
                                    .child("正在读取不可变快照、统一逻辑换行，并在后台计算差异。计算完成前不会改动编辑器或磁盘文件。"),
                            )
                            .child(
                                div()
                                    .p_3()
                                    .rounded_md()
                                    .bg(theme.colors.list)
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .text_xs()
                                    .child(format!("A · {}", left_info.0))
                                    .child(format!("B · {}", right_info.0)),
                            )
                            .child(
                                div().flex().justify_end().child(
                                    Button::new("compare-loading-cancel")
                                        .label("取消")
                                        .small()
                                        .on_click(move |_, window, cx| {
                                            let entity = cancel_entity.clone();
                                            entity.update(cx, |app, cx| {
                                                app.compare_close(window, cx);
                                            });
                                        }),
                                ),
                            ),
                    )
                    .into_any_element()
            }
            _ => div().into_any_element(),
        }
    }

    fn compare_config_dialog(
        &mut self,
        entity: &Entity<Self>,
        theme: &Theme,
        config: CompareConfig,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        let picking = config.picking.unwrap_or(Slot::B);
        let card = |_: &Self| -> AnyElement {
            let left_info = config
                .left
                .as_ref()
                .map(|choice| self.compare_choice_info(choice));
            let right_info = config
                .right
                .as_ref()
                .map(|choice| self.compare_choice_info(choice));
            let mut candidates: Vec<(CompareChoice, String, String, &'static str)> = self
                .docs
                .iter()
                .enumerate()
                .filter(|(index, _)| self.compare_tab_eligible(*index))
                .map(|(index, doc)| {
                    (
                        CompareChoice::Tab(index),
                        format!("标签 · {}", doc.title),
                        match &doc.path {
                            Some(path) => format!(
                                "{} · {}",
                                if doc.dirty {
                                    "未保存缓冲"
                                } else {
                                    "可编辑文本"
                                },
                                path.display()
                            ),
                            None => "未命名文本缓冲".to_string(),
                        },
                        if index == self.active {
                            "当前"
                        } else {
                            "标签"
                        },
                    )
                })
                .collect();
            let mut disk_paths: Vec<PathBuf> = Vec::new();
            for doc in &self.docs {
                if let Some(path) = &doc.path {
                    if path.is_file() && !disk_paths.contains(path) {
                        disk_paths.push(path.clone());
                    }
                }
            }
            for path in disk_paths {
                candidates.push((
                    CompareChoice::File(path.clone()),
                    format!("磁盘版本 · {}", file_name_of(&path)),
                    path.display().to_string(),
                    "磁盘",
                ));
            }

            let card_entity = entity.clone();
            let source_card = |slot: Slot,
                               choice: &Option<CompareChoice>,
                               info: &Option<(String, String)>|
             -> AnyElement {
                let selected = picking == slot;
                let title = info
                    .as_ref()
                    .map(|item| item.0.clone())
                    .unwrap_or_else(|| "尚未选择".to_string());
                let detail = info
                    .as_ref()
                    .map(|item| item.1.clone())
                    .unwrap_or_else(|| "点击此卡片后，在下方选择来源".to_string());
                let click_entity = card_entity.clone();
                let _ = choice;
                let slot_id: usize = if slot == Slot::A { 0 } else { 1 };
                div()
                    .id(("compare-source-card", slot_id))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(if selected {
                        theme.colors.accent
                    } else {
                        theme.colors.border
                    })
                    .bg(if selected {
                        theme.colors.list_hover
                    } else {
                        theme.colors.background
                    })
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        let entity = click_entity.clone();
                        entity.update(cx, |app, cx| app.compare_pick_slot(slot, cx));
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .rounded_sm()
                                    .bg(if selected {
                                        theme.colors.accent
                                    } else {
                                        theme.colors.list_hover
                                    })
                                    .text_xs()
                                    .text_color(if selected {
                                        theme.colors.background
                                    } else {
                                        theme.colors.foreground
                                    })
                                    .child(slot.badge()),
                            )
                            .when(selected, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.colors.accent)
                                        .child("正在为这一侧选择"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_base()
                            .text_color(theme.colors.foreground)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(detail),
                    )
                    .into_any_element()
            };
            let left_card = source_card(Slot::A, &config.left, &left_info);
            let right_card = source_card(Slot::B, &config.right, &right_info);

            let mut list = div()
                .id("compare-candidate-scroll")
                .flex()
                .flex_col()
                .max_h(px(230.0))
                .overflow_y_scroll()
                .rounded_md()
                .border_1()
                .border_color(theme.colors.border);
            for (index, (choice, title, detail, kind)) in candidates.into_iter().enumerate() {
                let is_left = config.left.as_ref() == Some(&choice);
                let is_right = config.right.as_ref() == Some(&choice);
                let click_entity = card_entity.clone();
                let click_choice = choice.clone();
                list = list.child(
                    div()
                        .id(("compare-candidate", index))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .cursor_pointer()
                        .bg(if is_left || is_right {
                            theme.colors.list_hover
                        } else {
                            theme.colors.background
                        })
                        .hover(|style| style.bg(theme.colors.list_hover))
                        .on_click(move |_, _, cx| {
                            let entity = click_entity.clone();
                            let choice = click_choice.clone();
                            entity.update(cx, |app, cx| {
                                app.compare_assign(picking, choice.clone(), cx)
                            });
                        })
                        .child(
                            div()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .bg(theme.colors.popover)
                                .border_1()
                                .border_color(theme.colors.border)
                                .text_xs()
                                .text_color(theme.colors.muted_foreground)
                                .child(kind),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(theme.colors.foreground)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.colors.muted_foreground)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(detail),
                                ),
                        )
                        .when(is_left, |el| {
                            el.child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .rounded_sm()
                                    .bg(theme.colors.list)
                                    .text_xs()
                                    .text_color(theme.colors.foreground)
                                    .child("A"),
                            )
                        })
                        .when(is_right, |el| {
                            el.child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .rounded_sm()
                                    .bg(theme.colors.list)
                                    .text_xs()
                                    .text_color(theme.colors.foreground)
                                    .child("B"),
                            )
                        }),
                );
            }

            let browse_entity = card_entity.clone();
            let start_entity = card_entity.clone();
            let cancel_entity = card_entity.clone();
            let missing_tabs = config
                .left
                .as_ref()
                .into_iter()
                .chain(config.right.iter())
                .any(|choice| matches!(choice, CompareChoice::Tab(index) if !self.compare_tab_eligible(*index)));
            let dialog = div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme.colors.overlay)
                .child(
                    div()
                        .w(px(720.0))
                        .max_h(px(660.0))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_5()
                        .rounded_lg()
                        .bg(theme.colors.popover)
                        .border_1()
                        .border_color(theme.colors.border)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().text_lg().child("比较文件"))
                                .child(div().px_2().py_1().rounded_sm().bg(theme.colors.list_hover).text_xs().text_color(theme.colors.muted_foreground).child("只读 · 快照隔离"))
                                .child(div().flex_1())
                                .child(div().text_xs().text_color(theme.colors.muted_foreground).child("Ctrl+Alt+D")),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.colors.muted_foreground)
                                .child("固定左侧为基准 A、右侧为对照 B。可选择已打开标签的当前缓冲，或磁盘上的文本文件；开始后读取快照，不会写入或改动任何源文档。"),
                        )
                        .child(div().flex().gap_3().items_stretch().child(left_card).child(right_card))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(div().text_sm().child(format!("为{}选择来源", picking.name())))
                                .child(Button::new("compare-browse").label("从磁盘选择文件…").small().on_click(move |_, _, cx| {
                                    let entity = browse_entity.clone();
                                    entity.update(cx, |app, cx| app.compare_browse_file(cx));
                                })),
                        )
                        .child(list)
                        .when_some(config.message.clone(), |el, message| {
                            el.child(div().px_3().py_2().rounded_md().bg(theme.colors.list).text_sm().text_color(DiffPalette::new(self.settings.ui_theme.is_dark(), theme).error).child(format!("提示 · {message}")))
                        })
                        .when(missing_tabs, |el| el.child(div().text_xs().text_color(theme.colors.muted_foreground).child("之前选中的某个标签已不可用，请在下方重新选择。")))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(div().text_xs().text_color(theme.colors.muted_foreground).child("单侧上限 8 MiB，两侧合计最多 200,000 行。Esc 取消。"))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(Button::new("compare-cancel").label("取消").small().on_click(move |_, window, cx| {
                                            let entity = cancel_entity.clone();
                                            entity.update(cx, |app, cx| app.compare_close(window, cx));
                                        }))
                                        .child(Button::new("compare-start").label("开始对比").small().primary().on_click(move |_, window, cx| {
                                            let entity = start_entity.clone();
                                            entity.update(cx, |app, cx| app.compare_start(window, cx));
                                        })),
                                ),
                        ),
                );
            dialog.into_any_element()
        };
        card(&*self)
    }

    pub(super) fn compare_workspace(
        &mut self,
        entity: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let Phase::Viewing(view) = &self.compare.phase else {
            return div().into_any_element();
        };
        let output = view.output.clone();
        let display = view.display.clone();
        let mode = view.mode;
        let only_changes = view.only_changes;
        let current = view.hunk_index;
        let display_count = view.display_count();
        let total_hunks = output.diff.hunk_starts.len();
        let mono_font = self.settings.mono_font.clone();
        let width = self.viewport_w.max(320.0);
        let sizes = Rc::new(vec![size(px(width), px(ROW_HEIGHT)); display_count]);
        let palette = DiffPalette::new(self.settings.ui_theme.is_dark(), &theme);
        let border = theme.colors.border;
        let accent = theme.colors.accent;
        let fg = theme.colors.foreground;
        let row_output = output.clone();
        let row_display = display.clone();
        let row_palette = palette.clone();
        let row_font = mono_font.clone();
        let list = v_virtual_list(
            entity.clone(),
            "compare-list",
            sizes,
            move |_app, range, _window, _cx| match row_display.as_ref() {
                DisplayRows::Side(side_rows) => range
                    .filter_map(|display_index| {
                        let row_index = *side_rows.get(display_index)?;
                        let row = row_output.diff.rows.get(row_index)?;
                        let inline = row_output
                            .inline
                            .get(row_index)
                            .and_then(|item| item.as_ref());
                        let selected = selected_hunk_row(&row_output.diff, current, row_index);
                        let a_text = row
                            .a
                            .and_then(|line| row_output.diff.a_lines.get(line as usize))
                            .map(String::as_str);
                        let b_text = row
                            .b
                            .and_then(|line| row_output.diff.b_lines.get(line as usize))
                            .map(String::as_str);
                        let a_inline = inline.map(|ranges| ranges.0.clone());
                        let b_inline = inline.map(|ranges| ranges.1.clone());
                        Some(
                            div()
                                .id(("compare-row", display_index))
                                .flex()
                                .w_full()
                                .h(px(ROW_HEIGHT))
                                .overflow_hidden()
                                .child(div().w(px(3.0)).h_full().when(selected, |el| el.bg(accent)))
                                .child(side_pane(
                                    a_text,
                                    row.a,
                                    true,
                                    row.kind,
                                    a_inline,
                                    &row_palette,
                                    fg,
                                    &row_font,
                                ))
                                .child(div().w(px(1.0)).h_full().bg(border))
                                .child(side_pane(
                                    b_text,
                                    row.b,
                                    false,
                                    row.kind,
                                    b_inline,
                                    &row_palette,
                                    fg,
                                    &row_font,
                                ))
                                .into_any_element(),
                        )
                    })
                    .collect::<Vec<_>>(),
                DisplayRows::Unified(entries) => range
                    .filter_map(|display_index| {
                        let entry = *entries.get(display_index)?;
                        let selected = selected_hunk_row(&row_output.diff, current, entry.row);
                        Some(unified_row(
                            display_index,
                            entry,
                            &row_output,
                            selected,
                            &row_palette,
                            fg,
                            border,
                            accent,
                            &row_font,
                        ))
                    })
                    .collect::<Vec<_>>(),
            },
        )
        .track_scroll(&view.scroll)
        .flex_1()
        .min_h_0()
        .w_full();

        let active_entity = entity.clone();
        let side_button = Button::new("compare-mode-side")
            .label("并排")
            .small()
            .when(mode == ViewMode::SideBySide, |button| button.primary())
            .on_click(move |_, _, cx| {
                let entity = active_entity.clone();
                entity.update(cx, |app, cx| app.compare_toggle_mode(cx));
            });
        let active_entity = entity.clone();
        let unified_button = Button::new("compare-mode-unified")
            .label("统一")
            .small()
            .when(mode == ViewMode::Unified, |button| button.primary())
            .on_click(move |_, _, cx| {
                let entity = active_entity.clone();
                entity.update(cx, |app, cx| app.compare_toggle_mode(cx));
            });
        let active_entity = entity.clone();
        let only_button = Button::new("compare-only-changes")
            .label(if only_changes {
                "仅看差异 ✓"
            } else {
                "仅看差异"
            })
            .small()
            .when(only_changes, |button| button.primary())
            .on_click(move |_, _, cx| {
                let entity = active_entity.clone();
                entity.update(cx, |app, cx| app.compare_toggle_only_changes(cx));
            });
        let active_entity = entity.clone();
        let prev_button = Button::new("compare-prev")
            .label("上一处")
            .small()
            .on_click(move |_, _, cx| {
                let entity = active_entity.clone();
                entity.update(cx, |app, cx| app.compare_step(false, cx));
            });
        let active_entity = entity.clone();
        let next_button = Button::new("compare-next")
            .label("下一处")
            .small()
            .on_click(move |_, _, cx| {
                let entity = active_entity.clone();
                entity.update(cx, |app, cx| app.compare_step(true, cx));
            });
        let active_entity = entity.clone();
        let sources_button = Button::new("compare-reopen")
            .label("更换来源")
            .small()
            .on_click(move |_, window, cx| {
                let entity = active_entity.clone();
                entity.update(cx, |app, cx| app.compare_reopen_config(window, cx));
            });
        let active_entity = entity.clone();
        let close_button = Button::new("compare-workspace-close")
            .label("关闭对比")
            .small()
            .on_click(move |_, window, cx| {
                let entity = active_entity.clone();
                entity.update(cx, |app, cx| app.compare_close(window, cx));
            });

        let changed = output.diff.changed_blocks;
        let identical = output.diff.is_identical();
        let mut stats = if identical {
            if output.diff.trailing_newline_diff {
                "末尾换行不同 · 行内容一致".to_string()
            } else {
                "两份文本内容一致".to_string()
            }
        } else {
            format!(
                "{} 处差异 · +{} −{}",
                changed, output.diff.insertions, output.diff.deletions
            )
        };
        if changed > 0 {
            stats.push_str(&format!(" · 相同 {} 行", output.diff.equal_lines));
        }
        if output.diff.trailing_newline_diff && changed > 0 {
            stats.push_str(" · 末尾换行不同");
        }
        if output.diff.coarse_regions > 0 {
            stats.push_str(&format!(
                " · {} 段大改写按块标记",
                output.diff.coarse_regions
            ));
        }
        let count_label = if total_hunks == 0 {
            "0 / 0".to_string()
        } else {
            format!(
                "{} / {total_hunks}",
                current.map(|value| value + 1).unwrap_or(0)
            )
        };

        let empty_message: Option<(&'static str, &'static str)> = if display_count == 0 {
            if identical {
                Some((
                    "两份文本内容一致",
                    if only_changes {
                        "当前已开启“仅看差异”，没有差异行需要显示；关闭后可查看全文。"
                    } else {
                        "没有可显示的文本行。"
                    },
                ))
            } else if changed == 0 && output.diff.trailing_newline_diff {
                Some((
                    "仅文件末尾换行不同",
                    "所有行内容一致，当前只显示差异行；可关闭“仅看差异”查看全文。",
                ))
            } else {
                Some(("没有可显示的差异行", "请尝试切换视图或关闭筛选。"))
            }
        } else {
            None
        };
        let content: AnyElement = if let Some((title, detail)) = empty_message {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    div()
                        .text_base()
                        .text_color(theme.colors.foreground)
                        .child(title),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.colors.muted_foreground)
                        .child(detail),
                )
                .into_any_element()
        } else {
            list.into_any_element()
        };

        let side_header = pane_header(
            Slot::A.badge(),
            &output.a.title,
            &output.a.detail,
            output.a.origin == SourceOrigin::Disk,
            &theme,
            accent,
        );
        let other_header = pane_header(
            Slot::B.badge(),
            &output.b.title,
            &output.b.detail,
            output.b.origin == SourceOrigin::Disk,
            &theme,
            accent,
        );
        let mut workspace = div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(theme.colors.background)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(42.0))
                    .px_3()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.colors.foreground)
                            .child("文件对比"),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .bg(theme.colors.list_hover)
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child("只读"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.colors.foreground)
                            .child(stats),
                    )
                    .child(div().flex_1())
                    .child(sources_button)
                    .child(close_button),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .border_b_1()
                    .border_color(border)
                    .child(side_button)
                    .child(unified_button)
                    .child(only_button)
                    .child(div().w(px(1.0)).h(px(18.0)).bg(border))
                    .child(prev_button)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child(count_label),
                    )
                    .child(next_button)
                    .child(div().flex_1())
                    .when(width > 800.0, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme.colors.muted_foreground)
                                .child("F8 下一处 · Shift+F8 上一处 · Esc 返回编辑"),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .h(px(44.0))
                    .border_b_1()
                    .border_color(border)
                    .child(side_header)
                    .child(div().w(px(1.0)).h_full().bg(border))
                    .child(other_header),
            );
        if let Some(note) = output.encoding_note() {
            workspace = workspace.child(
                div()
                    .px_3()
                    .py_1()
                    .bg(theme.colors.list_hover)
                    .text_xs()
                    .text_color(theme.colors.muted_foreground)
                    .child(format!("格式提示 · {note}。差异按统一换行后的逻辑行展示。")),
            );
        }
        workspace.child(content).into_any_element()
    }
}

#[cfg(test)]
pub(crate) fn regression_checks() {
    let snapshot = || {
        SourceSnapshot::from_buffer(
            "sample.txt",
            "测试快照",
            "first\nsecond\n".to_string(),
            Eol::Lf,
            Encoding::Utf8,
        )
        .expect("测试文本应满足对比预算")
    };
    let output = compare::run(snapshot(), snapshot()).expect("生成测试视图");
    let view = CompareView::new(output, CompareChoice::Tab(0), CompareChoice::Tab(1));
    let original_result = Rc::as_ptr(&view.output) as usize;
    let mut state = CompareState {
        phase: Phase::Viewing(Box::new(view)),
        ..CompareState::default()
    };

    state.stash_view_for_config();
    assert!(matches!(state.phase, Phase::Closed));
    assert!(state.previous_view.is_some());
    state.phase = Phase::Config(CompareConfig {
        left: Some(CompareChoice::Tab(0)),
        right: Some(CompareChoice::Tab(1)),
        picking: Some(Slot::B),
        message: None,
    });
    state.dismiss_overlay();
    let Phase::Viewing(view) = &state.phase else {
        panic!("取消更换来源后应回到原有对比结果");
    };
    assert_eq!(Rc::as_ptr(&view.output) as usize, original_result);
    assert!(state.previous_view.is_none());

    // 再次取消时已没有暂存结果，才是真正关闭对比。
    state.dismiss_overlay();
    assert!(matches!(state.phase, Phase::Closed));

    let mut fresh = CompareState::default();
    fresh.stash_view_for_config();
    assert!(matches!(fresh.phase, Phase::Closed));
    assert!(fresh.previous_view.is_none());
    fresh.dismiss_overlay();
    assert!(matches!(fresh.phase, Phase::Closed));
}
