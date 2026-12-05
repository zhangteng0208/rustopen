use crate::doc::{Document, Encoding, Eol};
use crate::icons::{self, Icon};
use crate::editor::{self, EditorOptions, EditorState};
use crate::lang::Language;
use crate::outline::Symbol;
use crate::theme;
use crate::theme::Theme;
use eframe::egui::{
    self, Align2, Color32, InputState, Key, Layout, Modifiers, Pos2, Rect, RichText, Sense,
    Stroke, TextEdit, Vec2, ViewportCommand,
};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use std::path::PathBuf;

#[derive(Clone)]
enum Req {
    New,
    OpenDialog,
    OpenPath(PathBuf),
    Save,
    SaveAs,
    Reload,
    Tab(usize),
    CloseTab(usize),
    Quit,
    FindNext,
    ReplaceOne,
    ReplaceAll,
    FoldAll,
    ExpandAll,
    TogglePreview,
    ConvertEol(Eol),
    SetBom(bool),
}

pub struct RustOpenApp {
    docs: Vec<Document>,
    active: usize,
    untitled_seq: usize,
    editor: EditorState,
    md_cache: CommonMarkCache,

    highlight_on: bool,
    folds_on: bool,
    outline_open: bool,
    preview_on: bool,

    action: Option<Req>,
    pending: Option<Req>,
    confirm_open: bool,
    quit: bool,

    recent: Vec<PathBuf>,
    message: Option<(String, bool)>,

    find_open: bool,
    find_text: String,
    replace_text: String,
    find_case: bool,

    last_title: String,
    selection: usize,

    /// 资源管理器右键菜单是否已注册（帮助菜单里的开关读取它）
    shell_registered: bool,
}

impl RustOpenApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install(&cc.egui_ctx);
        let mut app = Self {
            docs: Vec::new(),
            active: 0,
            untitled_seq: 1,
            editor: EditorState::default(),
            md_cache: CommonMarkCache::default(),
            highlight_on: true,
            folds_on: true,
            outline_open: false,
            preview_on: true,
            action: None,
            pending: None,
            confirm_open: false,
            quit: false,
            recent: load_recent(),
            message: None,
            find_open: false,
            find_text: String::new(),
            replace_text: String::new(),
            find_case: false,
            last_title: String::new(),
            selection: 0,
            shell_registered: crate::shellmenu::is_registered(),
        };

        let args: Vec<String> = std::env::args().skip(1).collect();
        for a in args {
            let p = PathBuf::from(a);
            if p.is_file() {
                app.open_path(p);
            }
        }
        if app.docs.is_empty() {
            app.docs.push(Document::untitled(app.untitled_seq));
            app.untitled_seq += 1;
            app.active = 0;
        }
        app
    }

    fn doc(&self) -> Option<&Document> {
        self.docs.get(self.active)
    }

    fn doc_mut(&mut self) -> Option<&mut Document> {
        self.docs.get_mut(self.active)
    }

    fn any_dirty(&self) -> bool {
        self.docs.iter().any(|d| d.dirty)
    }

    fn open_path(&mut self, path: PathBuf) {
        if let Some(i) = self
            .docs
            .iter()
            .position(|d| d.path.as_ref().is_some_and(|p| p == &path))
        {
            self.active = i;
            return;
        }
        if self.docs.len() == 1 && self.docs[0].path.is_none() && !self.docs[0].dirty && self.docs[0].text.is_empty() {
            self.docs.clear();
        }
        match Document::open(path.clone()) {
            Ok(d) => {
                self.docs.push(d);
                self.active = self.docs.len() - 1;
                self.editor.invalidate();
                self.push_recent(path.clone());
                self.message = Some((format!("已打开 {}", path.to_string_lossy()), false));
            }
            Err(e) => {
                self.message = Some((format!("打开失败：{e}"), true));
            }
        }
        if self.docs.is_empty() {
            self.docs.push(Document::untitled(self.untitled_seq));
            self.untitled_seq += 1;
            self.active = 0;
        }
    }

    fn push_recent(&mut self, path: PathBuf) {
        self.recent.retain(|p| p != &path);
        self.recent.insert(0, path);
        self.recent.truncate(12);
        save_recent(&self.recent);
    }

    fn save_doc(&mut self, idx: usize) -> Result<(), String> {
        let Some(doc) = self.docs.get_mut(idx) else {
            return Err("没有这个文档".into());
        };
        if doc.path.is_none() {
            let mut dlg = rfd::FileDialog::new();
            if let Some(p) = &doc.path {
                if let Some(dir) = p.parent() {
                    dlg = dlg.set_directory(dir);
                }
            }
            let Some(path) = dlg
                .add_filter("所有文件", &["*"])
                .add_filter("Markdown", &["md", "markdown"])
                .add_filter("文本", &["txt", "log"])
                .set_file_name(&doc.title)
                .save_file()
            else {
                return Err("已取消保存".into());
            };
            doc.save_to(path.clone())
                .map_err(|e| format!("保存失败：{e}"))?;
            self.push_recent(path);
        } else {
            doc.save().map_err(|e| format!("保存失败：{e}"))?;
        }
        self.message = Some(("已保存".into(), false));
        Ok(())
    }

    fn save_all_dirty(&mut self) -> bool {
        for i in 0..self.docs.len() {
            if self.docs[i].dirty {
                if self.save_doc(i).is_err() {
                    return false;
                }
            }
        }
        true
    }

    fn perform(&mut self, req: Req) {
        match req {
            Req::New => {
                self.docs.push(Document::untitled(self.untitled_seq));
                self.untitled_seq += 1;
                self.active = self.docs.len() - 1;
                self.editor.invalidate();
            }
            Req::OpenDialog => {
                let mut dlg = rfd::FileDialog::new()
                    .add_filter("所有文件", &["*"])
                    .add_filter("代码", &["rs", "py", "js", "ts", "c", "cpp", "h", "hpp", "go", "java"])
                    .add_filter("配置", &["json", "toml", "yaml", "yml", "ini", "cfg", "conf"])
                    .add_filter("Markdown", &["md", "markdown"])
                    .add_filter("文本", &["txt", "log", "csv"]);
                if let Some(dir) = self
                    .recent
                    .first()
                    .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                {
                    dlg = dlg.set_directory(dir);
                }
                if let Some(p) = dlg.pick_file() {
                    self.open_path(p);
                }
            }
            Req::OpenPath(p) => self.open_path(p),
            Req::Save => {
                let idx = self.active;
                if let Err(e) = self.save_doc(idx) {
                    self.message = Some((e, true));
                }
            }
            Req::SaveAs => {
                if let Some(doc) = self.docs.get_mut(self.active) {
                    let mut dlg = rfd::FileDialog::new()
                        .add_filter("所有文件", &["*"])
                        .set_file_name(&doc.title);
                    if let Some(p) = &doc.path {
                        if let Some(dir) = p.parent() {
                            dlg = dlg.set_directory(dir);
                        }
                    }
                    if let Some(path) = dlg.save_file() {
                        match doc.save_to(path.clone()) {
                            Ok(_) => {
                                self.push_recent(path);
                                self.message = Some(("已另存".into(), false));
                            }
                            Err(e) => self.message = Some((format!("保存失败：{e}"), true)),
                        }
                    }
                }
            }
            Req::Reload => {
                let mut msg = None;
                if let Some(doc) = self.docs.get_mut(self.active) {
                    match doc.reload() {
                        Ok(()) => {
                            self.editor.invalidate();
                            msg = Some(("已从磁盘重新载入".to_string(), false));
                        }
                        Err(e) => msg = Some((format!("重新载入失败：{e}"), true)),
                    }
                }
                self.message = msg;
            }
            Req::Tab(i) => {
                if i < self.docs.len() {
                    self.active = i;
                    self.editor.invalidate();
                }
            }
            Req::CloseTab(i) => {
                if i < self.docs.len() {
                    self.docs.remove(i);
                    if self.docs.is_empty() {
                        self.docs.push(Document::untitled(self.untitled_seq));
                        self.untitled_seq += 1;
                        self.active = 0;
                    } else if self.active >= self.docs.len() {
                        self.active = self.docs.len() - 1;
                    } else if i < self.active {
                        self.active -= 1;
                    }
                    self.editor.invalidate();
                }
            }
            Req::Quit => self.quit = true,
            Req::FindNext => self.find_next(),
            Req::ReplaceOne => self.replace_one(),
            Req::ReplaceAll => self.replace_all(),
            Req::ConvertEol(eol) => {
                if let Some(doc) = self.doc_mut() {
                    doc.convert_eol(eol);
                    self.message = Some((format!("换行符已改为 {}", eol.label()), false));
                }
                self.editor.invalidate();
            }
            Req::SetBom(bom) => {
                if let Some(doc) = self.doc_mut() {
                    let enc = if bom { Encoding::Utf8Bom } else { Encoding::Utf8 };
                    doc.set_encoding(enc);
                    self.message = Some((format!("保存编码：{}", enc.label()), false));
                }
                self.editor.invalidate();
            }
            Req::FoldAll => {
                if let Some(doc) = self.doc_mut() {
                    doc.folds.collapse_all();
                    doc.revision = doc.revision.wrapping_add(1);
                }
                self.editor.invalidate();
            }
            Req::ExpandAll => {
                if let Some(doc) = self.doc_mut() {
                    doc.folds.expand_all();
                    doc.revision = doc.revision.wrapping_add(1);
                }
                self.editor.invalidate();
            }
            Req::TogglePreview => {
                if let Some(doc) = self.doc_mut() {
                    doc.preview = !doc.preview;
                }
            }
        }
    }

    fn request(&mut self, req: Req) {
        let needs_guard = match &req {
            Req::New | Req::OpenDialog | Req::OpenPath(_) | Req::Quit => true,
            Req::CloseTab(i) => self.docs.get(*i).map(|d| d.dirty).unwrap_or(false),
            _ => false,
        };
        if needs_guard && self.any_dirty() {
            self.pending = Some(req);
            self.confirm_open = true;
        } else {
            self.perform(req);
        }
    }

    fn find_next(&mut self) {
        let needle = self.find_text.clone();
        if needle.is_empty() {
            return;
        }
        let start = self.editor.cursor_byte;
        let (found, wrapped) = {
            let Some(doc) = self.docs.get(self.active) else {
                return;
            };
            let hay = if self.find_case {
                doc.text.clone()
            } else {
                doc.text.to_lowercase()
            };
            let pat = if self.find_case {
                needle.clone()
            } else {
                needle.to_lowercase()
            };
            let from = start.min(hay.len());
            let from = floor_boundary(&hay, from);
            if let Some(pos) = hay[from..].find(&pat) {
                (Some(from + pos), false)
            } else {
                (hay.find(&pat), true)
            }
        };
        match found {
            Some(pos) => {
                if let Some(doc) = self.doc_mut() {
                    doc.goto = Some(pos);
                }
                self.editor.invalidate();
                self.message = Some((
                    if wrapped {
                        "已从头开始查找".to_string()
                    } else {
                        "找到匹配".to_string()
                    },
                    false,
                ));
            }
            None => self.message = Some(("未找到匹配内容".into(), true)),
        }
    }

    fn replace_one(&mut self) {
        let needle = self.find_text.clone();
        if needle.is_empty() {
            return;
        }
        let pos = {
            let Some(doc) = self.docs.get(self.active) else {
                return;
            };
            doc.text.find(&needle)
        };
        let replacement = self.replace_text.clone();
        match pos {
            Some(p) => {
                if let Some(doc) = self.doc_mut() {
                    doc.text.replace_range(p..p + needle.len(), &replacement);
                    doc.on_text_changed();
                }
                self.editor.invalidate();
                self.find_next();
            }
            None => self.message = Some(("未找到匹配内容".into(), true)),
        }
    }

    fn replace_all(&mut self) {
        let needle = self.find_text.clone();
        if needle.is_empty() {
            return;
        }
        let mut count = 0usize;
        let replacement = self.replace_text.clone();
        if let Some(doc) = self.doc_mut() {
            let new_text = doc.text.replace(&needle, &replacement);
            if new_text != doc.text {
                count = doc.text.matches(&needle).count();
                doc.text = new_text;
                doc.on_text_changed();
            }
        }
        if count > 0 {
            self.editor.invalidate();
            self.message = Some((format!("替换了 {count} 处"), false));
        } else {
            self.message = Some(("未找到匹配内容".into(), true));
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // egui 的 consume_shortcut 用 matches_logically：按 Ctrl+Shift+S 也会命中 Ctrl+S。
        // Notepad3 的快捷键是「完全匹配」，这里改成修饰键严格相等后再消费按键。
        let ctrl = Modifiers::COMMAND;
        let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let mut toggle_find = false;
        let mut toggle_outline = false;
        let mut toggle_preview = false;
        let hits = ctx.input_mut(|i| {
            let mut v: Vec<Req> = Vec::new();
            if take_shortcut(i, ctrl_shift, Key::S) {
                v.push(Req::SaveAs);
            } else if take_shortcut(i, ctrl, Key::S) {
                v.push(Req::Save);
            }
            if take_shortcut(i, ctrl_shift, Key::O) {
                toggle_outline = true;
            } else if take_shortcut(i, ctrl, Key::O) {
                v.push(Req::OpenDialog);
            }
            if take_shortcut(i, ctrl_shift, Key::M) {
                toggle_preview = true;
            }
            if take_shortcut(i, ctrl, Key::N) {
                v.push(Req::New);
            }
            if take_shortcut(i, ctrl, Key::W) {
                v.push(Req::CloseTab(usize::MAX));
            }
            if take_shortcut(i, ctrl, Key::F) {
                toggle_find = true;
            }
            if take_shortcut(i, ctrl_shift, Key::F11) {
                v.push(Req::FoldAll);
            }
            if take_shortcut(i, ctrl_shift, Key::F12) {
                v.push(Req::ExpandAll);
            }
            if take_shortcut(i, ctrl, Key::Q) {
                v.push(Req::Quit);
            }
            v
        });

        // Esc 收起查找窗（TextEdit 可能把 Esc 吃掉，所以直接看事件流）
        if self.find_open
            && ctx.input(|i| {
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key {
                            key: Key::Escape,
                            pressed: true,
                            ..
                        }
                    )
                })
            })
        {
            self.find_open = false;
        }
        if toggle_find {
            self.find_open = !self.find_open;
        }
        if toggle_outline {
            self.outline_open = !self.outline_open;
        }
        if toggle_preview {
            let md = self
                .docs
                .get(self.active)
                .map(|d| d.lang.is_markdown())
                .unwrap_or(false);
            if md {
                self.preview_on = !self.preview_on;
            } else {
                self.message = Some(("Markdown 预览只对 .md 文件可用".to_string(), true));
            }
        }
        for req in hits {
            let req = match req {
                Req::CloseTab(_) => Req::CloseTab(self.active),
                other => other,
            };
            self.request(req);
        }
    }
    /// Notepad3 式菜单栏：文件 / 编辑 / 格式 / 查看 / 帮助。
    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let style = |s: &str| RichText::new(s).size(12.5).color(Theme::TEXT);

        ui.menu_button(style("文件"), |ui| {
            if ui.button("新建            Ctrl+N").clicked() {
                self.action = Some(Req::New);
            }
            if ui.button("打开…           Ctrl+O").clicked() {
                self.action = Some(Req::OpenDialog);
            }
            ui.menu_button("最近打开", |ui| {
                if self.recent.is_empty() {
                    ui.label(RichText::new("（暂无记录）").color(Theme::DIM));
                }
                let recent = self.recent.clone();
                for p in recent {
                    let name = p
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.to_string_lossy().to_string());
                    if ui
                        .button(name)
                        .on_hover_text(p.to_string_lossy().to_string())
                        .clicked()
                    {
                        self.action = Some(Req::OpenPath(p.clone()));
                    }
                }
            });
            ui.separator();
            if ui.button("保存            Ctrl+S").clicked() {
                self.action = Some(Req::Save);
            }
            if ui.button("另存为…         Ctrl+Shift+S").clicked() {
                self.action = Some(Req::SaveAs);
            }
            if ui.button("从磁盘重新载入").clicked() {
                self.action = Some(Req::Reload);
            }
            ui.separator();
            if ui.button("关闭标签        Ctrl+W").clicked() {
                self.action = Some(Req::CloseTab(self.active));
            }
            if ui.button("退出            Ctrl+Q").clicked() {
                self.action = Some(Req::Quit);
            }
        });

        ui.menu_button(style("编辑"), |ui| {
            if ui.button("查找 / 替换     Ctrl+F").clicked() {
                self.find_open = !self.find_open;
            }
            ui.separator();
            if ui.button("折叠全部        Ctrl+Shift+F11").clicked() {
                self.action = Some(Req::FoldAll);
            }
            if ui.button("展开全部        Ctrl+Shift+F12").clicked() {
                self.action = Some(Req::ExpandAll);
            }
        });

        ui.menu_button(style("格式"), |ui| {
            let cur_eol = self.doc().map(|d| d.eol).unwrap_or(Eol::Lf);
            ui.menu_button("换行符", |ui| {
                for eol in [Eol::Crlf, Eol::Lf, Eol::Cr] {
                    if ui
                        .radio(eol == cur_eol, format!("{}", eol.label()))
                        .clicked()
                    {
                        self.action = Some(Req::ConvertEol(eol));
                        ui.close_menu();
                    }
                }
            });
            let bom = self.doc().map(|d| d.encoding).unwrap_or(Encoding::Utf8) == Encoding::Utf8Bom;
            ui.menu_button("编码", |ui| {
                if ui.radio(!bom, "UTF-8").clicked() {
                    self.action = Some(Req::SetBom(false));
                    ui.close_menu();
                }
                if ui.radio(bom, "UTF-8 BOM").clicked() {
                    self.action = Some(Req::SetBom(true));
                    ui.close_menu();
                }
            });
            ui.separator();
            ui.checkbox(&mut self.highlight_on, "语法高亮");
            ui.checkbox(&mut self.folds_on, "代码折叠");
            ui.checkbox(&mut self.editor.show_numbers, "行号");
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(RichText::new("字号").size(12.5));
                if ui.small_button("A-").clicked() {
                    self.editor.font_size = (self.editor.font_size - 1.0).max(9.0);
                    self.editor.invalidate();
                }
                ui.label(
                    RichText::new(format!("{:.0}", self.editor.font_size))
                        .size(12.0)
                        .color(Theme::DIM),
                );
                if ui.small_button("A+").clicked() {
                    self.editor.font_size = (self.editor.font_size + 1.0).min(28.0);
                    self.editor.invalidate();
                }
            });
        });

        let active_is_md = self
            .docs
            .get(self.active)
            .map(|d| d.lang.is_markdown())
            .unwrap_or(false);

        ui.menu_button(style("查看"), |ui| {
            ui.checkbox(&mut self.outline_open, "大纲面板");
            if active_is_md {
                ui.checkbox(&mut self.preview_on, "Markdown 预览");
            }
            ui.separator();
            let current = self.doc().map(|d| d.lang);
            ui.menu_button("语言", |ui| {
                for lang in Language::all() {
                    let selected = current == Some(*lang);
                    if ui
                        .radio(selected, format!("{}  ({})", lang.label(), ext_hint(*lang)))
                        .clicked()
                    {
                        if let Some(doc) = self.doc_mut() {
                            doc.set_language(*lang);
                        }
                        self.editor.invalidate();
                        ui.close_menu();
                    }
                }
            });
            ui.separator();
            if ui.button("快捷键与说明").clicked() {
                self.message = Some((
                    "Ctrl+N 新建 / Ctrl+O 打开 / Ctrl+S 保存 / Ctrl+Shift+S 另存 / Ctrl+W 关闭 / Ctrl+F 查找 / 行号左侧三角折叠".into(),
                    false,
                ));
            }
        });

        ui.menu_button(style("帮助"), |ui| {
            ui.label(
                RichText::new("RustOpen — Rust 写的小型代码编辑器")
                    .size(12.0)
                    .color(Theme::DIM),
            );
            ui.separator();
            if ui.button("快捷键与说明").clicked() {
                self.message = Some((
                    "Ctrl+N 新建 / Ctrl+O 打开 / Ctrl+S 保存 / Ctrl+Shift+S 另存 / Ctrl+W 关闭 / Ctrl+F 查找".into(),
                    false,
                ));
            }
            ui.separator();
            let mut want = self.shell_registered;
            if ui
                .checkbox(&mut want, "资源管理器右键菜单")
                .on_hover_text("在文件右键菜单里加一项「用 RustOpen 打开」，写入 HKCU，不需要管理员")
                .changed()
            {
                let result = if want {
                    crate::shellmenu::install()
                } else {
                    crate::shellmenu::uninstall()
                };
                match result {
                    Ok(()) => {
                        self.shell_registered = want;
                        self.message = Some((
                            if want {
                                "已加入右键菜单：任意文件 → 右键 → 用 RustOpen 打开".into()
                            } else {
                                "已从右键菜单移除".into()
                            },
                            false,
                        ));
                    }
                    Err(e) => self.message = Some((format!("注册表写入失败：{e}"), true)),
                }
            }
            if ui.button("导出 .reg 文件（手动导入）").clicked() {
                let path = dirs_fallback().join("RustOpen-context-menu.reg");
                let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
                let text = crate::shellmenu::reg_text();
                match std::fs::write(&path, text) {
                    Ok(()) => {
                        self.message = Some((format!("已写入 {}", path.display()), false));
                        let _ = std::process::Command::new("explorer.exe")
                            .arg(format!("/select,{}", path.display()))
                            .spawn();
                    }
                    Err(e) => self.message = Some((format!("写入失败：{e}"), true)),
                }
            }
        });
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top")
            .frame(
                egui::Frame::new()
                    .fill(Theme::PANEL)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ctx, |ui| {
                // 菜单栏
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            self.menu_bar(ui);
                            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                                let info = self
                                    .doc()
                                    .map(|d| {
                                        format!(
                                            "{} · {} · {}",
                                            d.lang.label(),
                                            d.encoding.label(),
                                            d.eol.label()
                                        )
                                    })
                                    .unwrap_or_else(|| "无文档".to_string());
                                ui.label(RichText::new(info).size(11.5).color(Theme::DIM));
                            });
                        });
                    });
                hairline(ui);

                // 工具栏：全矢量图标，分组分隔
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            if icons::tool_button(ui, Icon::NewFile, false, "新建 (Ctrl+N)").clicked() {
                                self.action = Some(Req::New);
                            }
                            if icons::tool_button(ui, Icon::OpenFile, false, "打开 (Ctrl+O)").clicked() {
                                self.action = Some(Req::OpenDialog);
                            }
                            if icons::tool_button(ui, Icon::Save, false, "保存 (Ctrl+S)").clicked() {
                                self.action = Some(Req::Save);
                            }
                            icons::tool_separator(ui);
                            if icons::tool_button(ui, Icon::Find, self.find_open, "查找 / 替换 (Ctrl+F)").clicked() {
                                self.find_open = !self.find_open;
                            }
                            icons::tool_separator(ui);
                            if icons::tool_button(ui, Icon::FoldAll, false, "折叠全部 (Ctrl+Shift+F11)").clicked() {
                                self.action = Some(Req::FoldAll);
                            }
                            if icons::tool_button(ui, Icon::UnfoldAll, false, "展开全部 (Ctrl+Shift+F12)").clicked() {
                                self.action = Some(Req::ExpandAll);
                            }
                            icons::tool_separator(ui);
                            if icons::tool_button(ui, Icon::Outline, self.outline_open, "大纲面板").clicked() {
                                self.outline_open = !self.outline_open;
                            }
                            let md_doc = self
                                .docs
                                .get(self.active)
                                .map(|d| d.lang.is_markdown())
                                .unwrap_or(false);
                            if md_doc
                                && icons::tool_button(ui, Icon::Preview, self.preview_on, "Markdown 预览")
                                    .clicked()
                            {
                                self.preview_on = !self.preview_on;
                            }
                            if icons::tool_button(ui, Icon::LineNumbers, self.editor.show_numbers, "显示行号").clicked() {
                                self.editor.show_numbers = !self.editor.show_numbers;
                            }
                        });
                    });
                hairline(ui);

                // 标签条（整行，Notepad3 的文档标签）
                egui::Frame::new()
                    .fill(Theme::PANEL)
                    .inner_margin(egui::Margin::ZERO)
                    .show(ui, |ui| {
                        self.tab_strip(ui);
                    });
                hairline(ui);
            });
    }

    fn tab_strip(&mut self, ui: &mut egui::Ui) {
        let entries: Vec<(usize, String, String, bool, bool)> = self
            .docs
            .iter()
            .enumerate()
            .map(|(i, d)| {
                (
                    i,
                    d.title.clone(),
                    d.path_label(),
                    i == self.active,
                    d.dirty,
                )
            })
            .collect();
        if entries.is_empty() {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), Theme::TAB_H), Sense::hover());
            ui.painter().rect_filled(rect, 0.0, Theme::PANEL);
            return;
        }

        let mut act: Option<Req> = None;
        let mut close_req: Option<Req> = None;
        egui::ScrollArea::horizontal()
            .id_salt("tabs")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (i, name, path, active, dirty) in entries {
                        let galley = ui.painter().layout_no_wrap(
                            name.clone(),
                            Theme.text(12.5),
                            Theme::TEXT,
                        );
                        let w = (galley.size().x + if active { 46.0 } else { 30.0 }).max(100.0);
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(w, Theme::TAB_H), Sense::click());
                        let ptr = ui.input(|inp| inp.pointer.hover_pos());
                        let close_rect = Rect::from_center_size(
                            Pos2::new(rect.right() - 12.0, rect.center().y),
                            Vec2::splat(16.0),
                        );
                        let close_hot = ptr.map(|q| close_rect.contains(q)).unwrap_or(false);
                        let show_close = active || resp.hovered();

                        let p = ui.painter();
                        let bg = if active {
                            Theme::BG
                        } else if resp.hovered() {
                            Theme::PANEL_HI
                        } else {
                            Theme::PANEL
                        };
                        p.rect_filled(rect, 0.0, bg);
                        if active {
                            p.rect_filled(
                                Rect::from_min_size(rect.min, Vec2::new(rect.width(), 2.0)),
                                0.0,
                                Theme::ACCENT,
                            );
                        }
                        p.line_segment(
                            [
                                Pos2::new(rect.right() - 0.5, rect.top() + 4.0),
                                Pos2::new(rect.right() - 0.5, rect.bottom() - 4.0),
                            ],
                            Stroke::new(1.0_f32, Theme::BORDER),
                        );

                        let mut tx = rect.left() + 9.0;
                        if dirty {
                            p.circle_filled(Pos2::new(tx + 2.5, rect.center().y), 2.6, Theme::WARN);
                            tx += 10.0;
                        }
                        p.galley(
                            Pos2::new(tx, rect.center().y - galley.size().y * 0.5),
                            galley,
                            if active { Theme::TEXT } else { Theme::DIM },
                        );
                        if show_close {
                            let c = close_rect.center();
                            let col = if close_hot { Theme::TEXT } else { Theme::GUTTER_ICON };
                            let st = Stroke::new(1.2_f32, col);
                            p.line_segment(
                                [
                                    Pos2::new(c.x - 3.5, c.y - 3.5),
                                    Pos2::new(c.x + 3.5, c.y + 3.5),
                                ],
                                st,
                            );
                            p.line_segment(
                                [
                                    Pos2::new(c.x + 3.5, c.y - 3.5),
                                    Pos2::new(c.x - 3.5, c.y + 3.5),
                                ],
                                st,
                            );
                        }

                        if resp.clicked() {
                            act = Some(if close_hot { Req::CloseTab(i) } else { Req::Tab(i) });
                        }
                        if resp.middle_clicked() {
                            close_req = Some(Req::CloseTab(i));
                        }
                        let _ = resp.clone().on_hover_text(path);
                    }
                });
            });
        if let Some(req) = close_req.or(act) {
            self.action = Some(req);
        }
    }

    fn outline_panel(&mut self, ctx: &egui::Context) {
        if !self.outline_open {
            return;
        }
        egui::SidePanel::left("outline")
            .resizable(true)
            .default_width(232.0)
            .width_range(160.0..=420.0)
            .frame(
                egui::Frame::new()
                    .fill(Theme::PANEL)
                    .stroke(Stroke::new(1.0_f32, Theme::BORDER))
                    .inner_margin(egui::Margin::symmetric(8, 4)),
            )
            .show(ctx, |ui| {
                let count = self.doc().map(|d| d.outline.len()).unwrap_or(0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("大纲")
                            .size(11.5)
                            .color(Theme::DIM)
                            .strong(),
                    );
                    ui.label(RichText::new(format!("{count}")).size(11.0).color(Theme::GUTTER_TEXT));
                    ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Label::new(RichText::new("×").size(13.0).color(Theme::DIM))
                                    .sense(Sense::click()),
                            )
                            .on_hover_text("关闭大纲")
                            .clicked()
                        {
                            self.outline_open = false;
                        }
                    });
                });
                hairline(ui);

                let mut goto_line: Option<usize> = None;
                let mut toggle_region: Option<u64> = None;
                egui::ScrollArea::vertical()
                    .id_salt("outline_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let Some(doc) = self.docs.get(self.active) else {
                            return;
                        };
                        if doc.outline.is_empty() {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("当前文件没有可提取的结构。\n支持 Markdown 标题、Rust/C/Python/JS 函数与类型、配置分节等。")
                                    .color(Theme::DIM)
                                    .size(12.0),
                            );
                        }
                        let symbols: &[Symbol] = &doc.outline;
                        for (idx, sym) in symbols.iter().enumerate() {
                            let indent = (sym.level.min(6) as f32) * 12.0;
                            ui.horizontal(|ui| {
                                ui.add_space(indent);
                                let label = RichText::new(format!("{}  {}", sym.kind.glyph(), sym.text))
                                    .size(12.5)
                                    .color(sym.kind.color());
                                let resp = ui.add(
                                    egui::Label::new(label)
                                        .sense(egui::Sense::click())
                                        .truncate(),
                                );
                                if resp.clicked() {
                                    goto_line = Some(sym.line);
                                }
                                let _ = idx;
                            });
                        }
                        let folds = &doc.folds.regions;
                        if !folds.is_empty() {
                            ui.add_space(6.0);
                            ui.separator();
                            egui::CollapsingHeader::new(
                                RichText::new(format!("可折叠区域 ({})", folds.len()))
                                    .size(11.0)
                                    .color(Theme::DIM),
                            )
                            .id_salt("outline_folds")
                            .default_open(false)
                            .show(ui, |ui| {
                                for r in folds.iter().take(400) {
                                    let collapsed = doc.folds.is_collapsed(r.sig);
                                    let text = RichText::new(format!(
                                        "{} L{}–L{}",
                                        if collapsed { "▶" } else { "▼" },
                                        r.open_line + 1,
                                        r.close_line + 1
                                    ))
                                    .size(11.0)
                                    .color(if collapsed { Theme::WARN } else { Theme::DIM });
                                    if ui
                                        .add(egui::Label::new(text).sense(egui::Sense::click()))
                                        .clicked()
                                    {
                                        toggle_region = Some(r.sig);
                                    }
                                }
                            });
                        }
                    });

                if let Some(line) = goto_line {
                    if let Some(doc) = self.doc_mut() {
                        let off = doc.line_start_offset(line);
                        doc.goto = Some(off);
                    }
                    self.editor.invalidate();
                }
                if let Some(sig) = toggle_region {
                    if let Some(doc) = self.doc_mut() {
                        doc.folds.toggle(sig);
                        doc.revision = doc.revision.wrapping_add(1);
                    }
                    self.editor.invalidate();
                }
            });
    }

    fn preview_panel(&mut self, ctx: &egui::Context) {
        if !self.preview_on {
            return;
        }
        let is_md = self
            .docs
            .get(self.active)
            .map(|d| d.lang.is_markdown())
            .unwrap_or(false);
        if !is_md {
            return;
        }
        let show = self.docs.get(self.active).map(|d| d.preview).unwrap_or(false);
        if !show {
            return;
        }
        egui::SidePanel::right("preview")
            .resizable(true)
            .default_width(520.0)
            .width_range(240.0..=1200.0)
            .frame(
                egui::Frame::new()
                    .fill(Theme::BG)
                    .stroke(Stroke::new(1.0_f32, Theme::BORDER))
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("预览")
                            .size(11.5)
                            .color(Theme::DIM)
                            .strong(),
                    );
                    ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Label::new(RichText::new("×").size(13.0).color(Theme::DIM))
                                    .sense(Sense::click()),
                            )
                            .on_hover_text("关闭预览")
                            .clicked()
                        {
                            if let Some(doc) = self.doc_mut() {
                                doc.preview = false;
                            }
                        }
                    });
                });
                hairline(ui);
                egui::ScrollArea::vertical()
                    .id_salt("preview_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let (doc, cache) = (&self.docs[self.active], &mut self.md_cache);
                        let _ = CommonMarkViewer::new()
                            .max_image_width(Some(ui.available_width().min(900.0) as usize))
                            .show(ui, cache, &doc.text);
                    });
            });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status")
            .exact_height(Theme::STATUS_H)
            .frame(
                egui::Frame::new()
                    .fill(Theme::PANEL)
                    .inner_margin(egui::Margin::symmetric(0, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (path, lang, line, col, enc, eol, chars, bytes, lines, folded) =
                        match self.doc() {
                            Some(d) => (
                                short_path(&d.path_label()),
                                d.lang.label().to_string(),
                                self.editor.cursor_line + 1,
                                self.editor.cursor_col + 1,
                                d.encoding.label().to_string(),
                                d.eol.describe().to_string(),
                                d.char_count(),
                                d.byte_len(),
                                d.line_count(),
                                d.folds.collapsed_count(),
                            ),
                            None => (
                                String::new(),
                                String::new(),
                                0,
                                0,
                                String::new(),
                                String::new(),
                                0,
                                0,
                                0,
                                0,
                            ),
                        };

                    status_cell(ui, &path, Theme::DIM, 250.0);
                    status_cell(ui, &lang, Theme::ACCENT, 92.0);
                    status_cell(ui, &format!("行 {line}, 列 {col}"), Theme::TEXT, 96.0);
                    status_cell(ui, &format!("选择 {}", self.selection), Theme::DIM, 82.0);
                    status_cell(ui, &enc, Theme::DIM, 90.0);
                    status_cell(ui, &eol, Theme::DIM, 112.0);
                    status_cell(
                        ui,
                        &format!("{chars} 字符 · {bytes} 字节 · {lines} 行"),
                        Theme::DIM,
                        196.0,
                    );
                    status_cell(ui, &format!("折叠 {folded}"), Theme::DIM, 74.0);

                    ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(8.0);
                        match &self.message {
                            Some((msg, err)) => {
                                ui.label(
                                    RichText::new(clip_text(msg, 42))
                                        .size(11.5)
                                        .color(if *err { Theme::ERR } else { Theme::OK }),
                                );
                            }
                            None => {
                                ui.label(RichText::new("拖入文件即可打开").size(11.5).color(Theme::DIM));
                            }
                        }
                    });
                });
            });
    }

    fn find_window(&mut self, ctx: &egui::Context) {
        if !self.find_open {
            return;
        }
        let mut open = self.find_open;
        egui::Window::new("查找 / 替换")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .anchor(Align2::RIGHT_TOP, Vec2::new(-16.0, 76.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("查找");
                    ui.add(TextEdit::singleline(&mut self.find_text).desired_width(180.0));
                    ui.checkbox(&mut self.find_case, "区分大小写");
                });
                ui.horizontal(|ui| {
                    ui.label("替换");
                    ui.add(TextEdit::singleline(&mut self.replace_text).desired_width(180.0));
                });
                ui.horizontal(|ui| {
                    if primary_button(ui, "下一个").clicked() {
                        self.action = Some(Req::FindNext);
                    }
                    if ui.button("替换").clicked() {
                        self.action = Some(Req::ReplaceOne);
                    }
                    if ui.button("全部替换").clicked() {
                        self.action = Some(Req::ReplaceAll);
                    }
                });
            });
        self.find_open = open;
    }

    fn confirm_window(&mut self, ctx: &egui::Context) {
        if !self.confirm_open {
            return;
        }
        let mut open = true;
        egui::Window::new("未保存的更改")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label("有文件尚未保存，是否先保存？");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if primary_button(ui, "保存并继续").clicked() {
                        if self.save_all_dirty() {
                            if let Some(req) = self.pending.take() {
                                self.perform(req);
                            }
                            open = false;
                        }
                    }
                    if ui.button("不保存").clicked() {
                        if let Some(req) = self.pending.take() {
                            self.perform(req);
                        }
                        open = false;
                    }
                    if ui.button("取消").clicked() {
                        self.pending = None;
                        open = false;
                    }
                });
            });
        if !open {
            self.confirm_open = false;
        }
    }

    fn welcome(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.28);
            ui.label(RichText::new("RustOpen").size(20.0).color(Theme::DIM));
            ui.add_space(4.0);
            ui.label(
                RichText::new("轻量代码 / 配置 / Markdown 编辑器")
                    .size(12.0)
                    .color(Theme::GUTTER_TEXT),
            );
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                let total = ui.available_width();
                ui.add_space((total - 320.0).max(0.0) / 2.0);
                if ui.button("打开文件").clicked() {
                    self.action = Some(Req::OpenDialog);
                }
                if ui.button("新建空白").clicked() {
                    self.action = Some(Req::New);
                }
                if ui.button("新建 Markdown").clicked() {
                    let mut d = Document::blank_with(Language::Markdown);
                    d.text = "# 新文档\n\n开始写作…\n".to_string();
                    d.on_text_changed();
                    d.dirty = false;
                    self.docs.push(d);
                    self.active = self.docs.len() - 1;
                    self.editor.invalidate();
                }
            });
            ui.add_space(18.0);
            ui.label(
                RichText::new("也可以把文件直接拖进窗口，或从「文件 → 最近打开」里选择")
                    .size(11.5)
                    .color(Theme::GUTTER_TEXT),
            );
        });
    }
}

impl eframe::App for RustOpenApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.quit {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        if ctx.input(|i| i.viewport().close_requested()) {
            if self.any_dirty() && !self.quit {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.pending = Some(Req::Quit);
                self.confirm_open = true;
            }
        }

        self.handle_shortcuts(ctx);

        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        for p in dropped {
            self.open_path(p);
        }

        self.top_bar(ctx);
        self.outline_panel(ctx);
        self.preview_panel(ctx);
        self.status_bar(ctx);
        self.find_window(ctx);
        self.confirm_window(ctx);

        let center = egui::CentralPanel::default().frame(
            egui::Frame::new()
                .fill(Theme::BG)
                .inner_margin(egui::Margin::ZERO),
        );
        center.show(ctx, |ui| {
            if self.docs.is_empty() {
                self.welcome(ui);
                return;
            }
            let opts = EditorOptions {
                highlight: self.highlight_on,
                show_folds: self.folds_on,
                show_numbers: self.editor.show_numbers,
            };
            let active = self.active;
            let out = match self.docs.get_mut(active) {
                Some(doc) => editor::show(ui, &mut self.editor, doc, opts, active),
                None => return,
            };
            self.selection = out.selection;
            if out.changed {
                self.message = None;
            }
            if out.goto_used {
                self.message = None;
            }
        });

        if let Some(req) = self.action.take() {
            self.request(req);
        }

        let title = self
            .doc()
            .map(|d| format!("{} — RustOpen", d.title))
            .unwrap_or_else(|| "RustOpen".to_string());
        if title != self.last_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }
}


/// 严格匹配修饰键并消费这一次按键，避免 Ctrl+Shift+X 误触发 Ctrl+X。
fn take_shortcut(i: &mut InputState, m: Modifiers, key: Key) -> bool {
    // 注意：不能读 i.modifiers（那是本帧结束时的状态，合成按键会串味），
    // 必须用每个 Key 事件自带的修饰键快照来判定，再把这次按键从事件流里摘掉。
    let mut hit = false;
    i.events.retain(|e| {
        if let egui::Event::Key {
            key: k,
            pressed: true,
            modifiers,
            ..
        } = e
        {
            if *k == key && modifiers.matches_exact(m) {
                hit = true;
                return false;
            }
        }
        true
    });
    hit
}

fn hairline(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(1.0), 1.0),
        Sense::hover(),
    );
    ui.painter().rect_filled(rect, 0.0, Theme::BORDER);
}

fn status_cell(ui: &mut egui::Ui, text: &str, color: Color32, w: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, Theme::STATUS_H), Sense::hover());
    let clip = ui.clip_rect().intersect(rect);
    if !clip.is_positive() {
        return;
    }
    let painter = ui.painter().with_clip_rect(clip);
    painter.text(
        Pos2::new(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        Theme.text(11.5),
        color,
    );
    painter.line_segment(
        [
            Pos2::new(rect.right() - 0.5, rect.top() + 4.0),
            Pos2::new(rect.right() - 0.5, rect.bottom() - 4.0),
        ],
        Stroke::new(1.0_f32, Theme::BORDER),
    );
}

/// 状态栏路径：太长时保留尾部（文件名 + 最近目录）。
fn clip_text(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{head}…")
}

fn short_path(full: &str) -> String {
    let chars: Vec<char> = full.chars().collect();
    if chars.len() <= 34 {
        return full.to_string();
    }
    let tail: String = chars[chars.len() - 33..].iter().collect();
    format!("…{tail}")
}

fn floor_boundary(s: &str, mut i: usize) -> usize {
    if i > s.len() {
        i = s.len();
    }
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn ext_hint(lang: Language) -> &'static str {
    match lang {
        Language::Rust => "*.rs",
        Language::Python => "*.py",
        Language::JavaScript => "*.js",
        Language::TypeScript => "*.ts",
        Language::C => "*.c/*.h",
        Language::Cpp => "*.cpp/*.hpp",
        Language::Json => "*.json",
        Language::Toml => "*.toml",
        Language::Yaml => "*.yml",
        Language::Ini => "*.ini/*.cfg",
        Language::Markdown => "*.md",
        Language::Html => "*.html",
        Language::Css => "*.css",
        Language::Shell => "*.sh",
        Language::Sql => "*.sql",
        Language::Xml => "*.xml",
        Language::Batch => "*.bat",
        Language::Plain => "任意",
    }
}

/// 配置目录（%APPDATA%\RustOpen），失败时退化为当前目录。
fn dirs_fallback() -> PathBuf {
    config_path()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 主操作按钮：橘红实底 + 白字。整个界面只有「下一步该点哪儿」用这个样式，
/// 其余按钮保持白底描边，避免到处是重点等于没有重点。
fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let button = egui::Button::new(
        RichText::new(text)
            .size(13.0)
            .color(egui::Color32::WHITE),
    )
    .fill(Theme::ACCENT)
    .stroke(egui::Stroke::NONE)
    .corner_radius(egui::CornerRadius::same(3));
    ui.add(button)
}

fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))?;
    let dir = base.join("RustOpen");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("recent.txt"))
}

fn load_recent() -> Vec<PathBuf> {
    let Some(p) = config_path() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(p) else {
        return Vec::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .take(12)
        .collect()
}

fn save_recent(list: &[PathBuf]) {
    let Some(p) = config_path() else { return };
    let body = list
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let _ = std::fs::write(p, body);
}
