//! GPUI Kit 版界面：标签 / 工具栏 / 编辑器 / Markdown 与图片预览 / 设置面板。
//!
//! 设计原则：
//! - 编辑器与滚动都由 GPUI Kit 的 `EditorState` 提供（自带行号、折叠、tree-sitter 高亮）；
//! - 应用自身只负责 chrome（工具栏、标签条、状态栏）与设置；
//! - 品牌色只用朱红 #D1441A，且只出现在主操作与活动指示上；
//! - 任何会写盘的操作都必须先确认「这份内容确实能被无损写回」。

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::input::{
    Editor, EditorState, InputEvent, OverviewRulerDecoration, OverviewRulerDecorationCollection,
    OverviewRulerLane, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, TabSize,
};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::text::markdown;
use gpui_kit::component::Size;
use gpui_kit::component::{ActiveTheme, Icon, IndexPath, Sizable, Theme, ThemeMode};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::codetheme;
use crate::fmt;
use crate::folder::FolderTree;
use crate::hotkey::GlobalHotkey;
use crate::io::{self, Encoding, Eol};
use crate::fonts;
use crate::look;
use crate::outline::{self, OutlineItem};
use crate::search::SearchState;
use crate::session::Session;
use crate::settings::{CodeTheme, ImageBackdrop, Settings, UiTheme};
use crate::single_instance::Instance;
use crate::update;

#[derive(Clone, Copy, PartialEq)]
enum DocKind {
    Code,
    Markdown,
    Image,
    Pdf,
    /// 「视图 → API 请求」打开的标签：粘 curl、发请求、看响应。
    Api,
}

/// 设置窗口的六个页面。左栏只切换它，正文只构建当前页 —— 一屏最多十几个
/// 元素，切页不重建其它页的视图树。
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum SettingsPage {
    #[default]
    Appearance,
    Typography,
    Editor,
    Preview,
    Files,
    Update,
    Keys,
}

impl SettingsPage {
    const ALL: [Self; 7] = [
        Self::Appearance,
        Self::Typography,
        Self::Editor,
        Self::Preview,
        Self::Files,
        Self::Update,
        Self::Keys,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Appearance => "外观",
            Self::Typography => "字体",
            Self::Editor => "编辑器",
            Self::Preview => "预览",
            Self::Files => "文件与会话",
            Self::Update => "更新",
            Self::Keys => "快捷键",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Appearance => "界面深浅与代码高亮配色",
            Self::Typography => "代码与界面的字体和字号",
            Self::Editor => "行号、换行与缩进",
            Self::Preview => "Markdown 与图片预览",
            Self::Files => "自动保存、会话恢复与 Windows 集成",
            Self::Update => "版本检查与自动更新",
            Self::Keys => "全部快捷键一览",
        }
    }
}

/// 系统文件对话框：必须在后台线程跑，否则模态消息循环会在 gpui 派发事件时
/// 重入 `App`，触发 `RefCell already borrowed` 直接终止进程。
#[derive(Clone, Copy, Debug, PartialEq)]
enum DialogKind {
    OpenFile,
    OpenFolder,
    /// 选一个装着 .ttf/.otf 的目录，作为额外字体来源。
    FontDir,
    SaveAs(usize),
}

enum PendingAction {
    Open(PathBuf),
    FontDir(PathBuf),
    SaveAsTo(usize, PathBuf),
}

struct Doc {
    path: Option<PathBuf>,
    /// 去重用的规范化键：小写、正斜杠、去掉 `\\?\` 前缀。
    key: String,
    title: String,
    kind: DocKind,
    lang: String,
    editor: Option<Entity<EditorState>>,
    /// 编辑器的文本快照。`SharedString` 克隆是 O(1)，避免每次按键整篇复制。
    text: SharedString,
    dirty: bool,
    encoding: Encoding,
    eol: Eol,
    read_only: bool,
    /// 磁盘上的文件比内存里的新（外部修改）。
    stale: bool,
    zoom: f32,
    /// 图片 / PDF 视图自己维护的滚动偏移（gpui-component 的 Scrollable 不处理滚轮）。
    scroll_x: f32,
    scroll_y: f32,
    image_size: Option<(u32, u32)>,
    /// PDF 渲染出的页面（路径, 宽, 高）。
    pdf_pages: Vec<(PathBuf, u32, u32)>,
    /// PDF 渲染进度/错误提示。
    pdf_note: String,
    chars: usize,
    lines: usize,
    outline: Vec<OutlineItem>,
    mtime: Option<SystemTime>,
    /// 查找命中的底色块。跟着 editor 走：编辑器被重建后集合失效，必须置回
    /// `None` 让下次查找重新创建。
    find_marks: Option<RangeDecorationCollection>,
    /// 滚动条上的命中刻度，同样跟着 editor 走。
    find_ruler: Option<OverviewRulerDecorationCollection>,
    /// API 视图的状态：解析结果、响应、后台线程的回执通道。非 API 标签为 None。
    api: Option<Box<ApiState>>,
}

/// 「API 请求」标签的全部状态。
///
/// curl 输入本身就在 `Doc::editor` 里，和普通标签共用输入管线（IME、粘贴、
/// 撤销都白拿）；这里只放解析结果与网络往返。
struct ApiState {
    /// 空输入是 None，解析失败是 Err —— 界面据此决定提示什么。
    parsed: Option<Result<crate::api::Request, String>>,
    response: Option<crate::api::Response>,
    error: String,
    sending: bool,
    started: Option<Instant>,
    /// 后台发请求的线程回执。
    rx: Option<Receiver<Result<crate::api::Response, String>>>,
    /// 响应体是否按 JSON 重排。
    pretty: bool,
    /// SM4 解密区是否展开。
    sm4_open: bool,
    /// 手动指定要解的密文；留空则自动从响应体的 `data` 一类字段里取。
    sm4_cipher: Option<Entity<EditorState>>,
    sm4_key: Option<Entity<EditorState>>,
    sm4_iv: Option<Entity<EditorState>>,
    /// 上一次解密的结果：`Ok(明文)` 或 `Err(为什么解不出来)`。
    sm4_result: Option<Result<String, String>>,
}

impl ApiState {
    fn new() -> Self {
        Self {
            parsed: None,
            response: None,
            error: String::new(),
            sending: false,
            started: None,
            rx: None,
            pretty: true,
            sm4_open: true,
            sm4_cipher: None,
            sm4_key: None,
            sm4_iv: None,
            sm4_result: None,
        }
    }

    /// 输入变了就重新解析；空输入不报错，只清空。
    fn refresh(&mut self, text: &str) {
        self.parsed = if text.trim().is_empty() {
            None
        } else {
            Some(crate::api::parse_curl(text))
        };
    }
}

impl Doc {
    fn display_name(&self) -> String {
        if self.dirty {
            format!("● {}", self.title)
        } else {
            self.title.clone()
        }
    }

    /// 图片 / PDF 视图的内容尺寸，用于计算滚动范围。
    fn content_size(&self) -> (f32, f32) {
        let zoom = self.zoom.clamp(0.1, 8.0);
        match self.kind {
            DocKind::Image => {
                let (w, h) = self.image_size.unwrap_or((960, 640));
                (w as f32 * zoom + 48.0, h as f32 * zoom + 48.0)
            }
            DocKind::Pdf => {
                let scale = zoom * 0.55;
                let mut w = 0.0f32;
                let mut h = 48.0f32;
                for (_, pw, ph) in &self.pdf_pages {
                    w = w.max(*pw as f32 * scale);
                    h += *ph as f32 * scale + 20.0;
                }
                (w + 48.0, h)
            }
            DocKind::Code | DocKind::Markdown | DocKind::Api => (0.0, 0.0),
        }
    }
}

/// 滚轮增量归一成像素：行模式按一行 48px 折算。
fn wheel_delta(ev: &ScrollEvent) -> (f32, f32) {
    match ev.delta {
        ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y)),
        ScrollDelta::Lines(l) => (f32::from(l.x) * 48.0, f32::from(l.y) * 48.0),
    }
}

/// 菜单栏当前展开的一级菜单。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    File,
    Edit,
    View,
}

pub struct RustOpenApp {
    docs: Vec<Doc>,
    active: usize,
    settings: Settings,
    mono_fonts: Vec<String>,
    /// 设置面板里的字体下拉。等宽字体候选可能有上百个，逐个点 ‹ › 不可用。
    font_select: Option<Entity<SelectState<Vec<SharedString>>>>,
    /// 上次同步给下拉的候选快照，避免每帧 set_items。
    font_select_items: Vec<SharedString>,
    /// 界面字体下拉；候选和上面的字体下拉是同一份系统字体表。
    ui_font_select: Option<Entity<SelectState<Vec<SharedString>>>>,
    ui_font_select_items: Vec<SharedString>,
    /// 下拉确认后需要 Window 才能落地的设置变更（apply_theme / sync_editor_options）。
    settings_apply_pending: bool,
    /// 从 settings.font_dir 载入、但不在系统字体表里的家族名。
    extra_fonts: Vec<String>,
    show_settings: bool,
    /// 菜单栏展开中的一级菜单；None 表示全部收起。
    menu: Option<Menu>,
    /// 设置窗口当前页（左栏选中项）。
    settings_page: SettingsPage,
    message: String,
    message_at: Option<Instant>,
    preview_open: bool,
    shell_registered: bool,
    focus: FocusHandle,
    session: Session,
    instance: Option<Instance>,
    find: SearchState,
    /// 查找/替换用 1 行 Editor：走 gpui-base 的输入管线，IME 中文才进得来。
    find_query_input: Entity<EditorState>,
    find_replace_input: Entity<EditorState>,
    outline_open: bool,
    pending_close: bool,
    pending_close_tab: Option<usize>,
    /// 来自菜单「退出」/ Ctrl+Q 的真退出请求。
    ///
    /// 窗口关闭按钮只最小化（热键要留着用），只有这里置真才会真的退出。
    quitting: bool,
    pending_open: Vec<PathBuf>,
    /// 打开二进制文件前的确认：(路径, 类型说明)。点了「仍然打开」才真的读盘。
    pending_binary: Option<(PathBuf, String)>,
    /// 「仍然打开」放行的一次性标记，避免重入时又问一遍。
    binary_bypass: Option<PathBuf>,
    last_autosave: Instant,
    last_external_check: Instant,
    /// 左侧目录树；Some 时才显示。
    folder: Option<FolderTree>,
    folder_scroll: ScrollHandle,
    /// 后台 PDF 渲染任务：(文档 key, 结果通道)。
    pdf_jobs: Vec<(
        String,
        std::sync::mpsc::Receiver<Result<crate::pdf::RenderedPdf, String>>,
    )>,
    /// 图片 / PDF 视图的可视区尺寸，render 时更新，用于滚动范围与「适应」计算。
    viewport_w: f32,
    viewport_h: f32,
    /// 正在等待结果的文件对话框（后台线程 + 通道）。
    dialog: Option<(DialogKind, std::sync::mpsc::Receiver<Option<PathBuf>>)>,
    /// 本窗口的原生句柄，render 时记录；系统对话框用它做 owner，才不会开到窗口后面。
    hwnd: isize,
    /// 对话框 / 后台任务产生、需要在 render（有 Window）里执行的动作。
    pending_actions: Vec<PendingAction>,
    /// 全局热键：在资源管理器里选中文件后按组合键直接打开。
    hotkey: Option<GlobalHotkey>,
    hotkey_tx: Sender<Vec<PathBuf>>,
    hotkey_rx: Receiver<Vec<PathBuf>>,
    /// 设置面板正在等待用户按下组合键。
    capturing_hotkey: bool,
    /// 状态栏编码徽章弹出的「按哪种编码重新打开」小面板。
    encoding_menu: bool,
    /// 更新检查 / 下载的后台通道。`Some` 表示有任务在跑。
    update_rx: Option<Receiver<crate::update::Progress>>,
    /// 更新这一行显示的文字（状态、进度、结果）。
    update_note: String,
    /// 已下载并校验通过、等着用户点「立即重启并更新」的包。
    update_staged: Option<crate::update::Staged>,
    /// 上一次检查到的最新版本，用于「跳过这个版本」。
    update_latest: String,
    /// 上次「启动时检查」的时刻，避免每 tick 都发请求。
    last_update_check: Instant,
    _ticker: Task<()>,
}

impl RustOpenApp {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        files: Vec<PathBuf>,
        instance: Option<Instance>,
    ) -> Self {
        let mut settings = Settings::load();
        settings.sanitize();
        let mono_fonts = settings.available_fonts();
        let preview_open = settings.preview_open;
        let outline_open = settings.outline_open;
        let session = Session::load();
        let find_query_input = cx.new(|cx| {
            let mut state = EditorState::new(window, cx);
            state.set_line_number(false, window, cx);
            state.set_soft_wrap(true, window, cx);
            state.set_searchable(false, cx);
            state.set_tab_size(
                TabSize {
                    tab_size: 2,
                    hard_tabs: false,
                },
                cx,
            );
            state
        });
        let find_replace_input = cx.new(|cx| {
            let mut state = EditorState::new(window, cx);
            state.set_line_number(false, window, cx);
            state.set_soft_wrap(true, window, cx);
            state.set_searchable(false, cx);
            state.set_tab_size(
                TabSize {
                    tab_size: 2,
                    hard_tabs: false,
                },
                cx,
            );
            state
        });

        let (hotkey_tx, hotkey_rx) = std::sync::mpsc::channel::<Vec<PathBuf>>();
        let hotkey = if settings.hotkey.is_empty() {
            None
        } else {
            match GlobalHotkey::start(&settings.hotkey, hotkey_tx.clone()) {
                Ok(h) => {
                    crate::logging::info(&format!("全局热键已注册：{}", settings.hotkey));
                    Some(h)
                }
                Err(err) => {
                    crate::logging::warn(&format!("全局热键注册失败：{err}"));
                    None
                }
            }
        };

        let mut app = Self {
            docs: Vec::new(),
            active: 0,
            settings,
            mono_fonts,
            font_select: None,
            font_select_items: Vec::new(),
            ui_font_select: None,
            ui_font_select_items: Vec::new(),
            settings_apply_pending: false,
            extra_fonts: Vec::new(),
            show_settings: false,
            menu: None,
            settings_page: SettingsPage::default(),
            message: String::new(),
            message_at: None,
            preview_open,
            shell_registered: crate::shellmenu::is_registered(),
            focus: cx.focus_handle(),
            session,
            instance,
            find: SearchState::default(),
            find_query_input,
            find_replace_input,
            outline_open,
            pending_close: false,
            pending_close_tab: None,
            quitting: false,
            pending_open: Vec::new(),
            pending_binary: None,
            binary_bypass: None,
            last_autosave: Instant::now(),
            last_external_check: Instant::now(),
            folder: None,
            folder_scroll: ScrollHandle::new(),
            pdf_jobs: Vec::new(),
            viewport_w: 0.0,
            viewport_h: 0.0,
            dialog: None,
            hwnd: 0,
            pending_actions: Vec::new(),
            hotkey,
            hotkey_tx,
            hotkey_rx,
            capturing_hotkey: false,
            encoding_menu: false,
            update_rx: None,
            update_note: String::new(),
            update_staged: None,
            update_latest: String::new(),
            last_update_check: Instant::now(),
            _ticker: Task::ready(()),
        };

        // 字体目录先载入，后面建编辑器时家族名才解析得到。
        app.apply_font_dir(cx);
        app.apply_theme(window, cx);

        // 关闭窗口前先问一句：三份没保存的内容比一个「秒退」重要得多。
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |app, cx| app.request_close(window, cx))
                .unwrap_or(true)
        });

        let query_input = app.find_query_input.clone();
        cx.subscribe(&query_input, |app, _, event: &InputEvent, cx| match event {
            InputEvent::Change => app.sync_find_query(cx),
            InputEvent::PressEnter { shift, .. } => app.find_nav(!*shift, cx),
            _ => {}
        })
        .detach();
        // 光靠 `InputEvent::Change` 不够：键盘输入走的是另一条替换路径，
        // 实测只有 `Focus` 会到订阅者手上。换成观察通知 —— 输入框只要有改动
        // 就会 notify，这里再比对一次值，避免每帧全文重扫。
        let query_watch = app.find_query_input.clone();
        cx.observe(&query_watch, |app, _, cx| app.sync_find_query(cx))
            .detach();
        let replace_input = app.find_replace_input.clone();
        cx.subscribe(&replace_input, |app, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                app.sync_find_replacement(cx);
            }
        })
        .detach();
        // 和查找框同样的原因，输入事件不可靠，用观察兜住。
        let replace_watch = app.find_replace_input.clone();
        cx.observe(&replace_watch, |app, _, cx| app.sync_find_replacement(cx))
            .detach();

        if files.is_empty() {
            let restored: Vec<PathBuf> = if app.settings.restore_session {
                app.session
                    .open
                    .iter()
                    .filter(|p| p.is_file())
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            };
            if restored.is_empty() {
                app.new_blank(window, cx);
            } else {
                for file in restored {
                    app.open_path(&file, window, cx);
                }
            }
        } else {
            for file in files {
                app.open_path(&file, window, cx);
            }
            if app.docs.is_empty() {
                app.new_blank(window, cx);
            }
        }
        app.sync_session();
        app.start_ticker(cx);
        app
    }

    /// 后台任务的结局落到界面上。四种结局四条文案，不用再猜。
    fn finish_update(&mut self, outcome: update::Outcome, cx: &mut Context<Self>) {
        match outcome {
            update::Outcome::UpToDate { current } => {
                self.update_note = format!("已是最新版本（{current}）");
                self.update_staged = None;
            }
            update::Outcome::Available(release) => {
                self.update_latest = release.version.clone();
                // 用户跳过过的版本只提示一句，不反复弹。
                if !self.settings.update_skipped.is_empty()
                    && self.settings.update_skipped == release.version
                {
                    self.update_note =
                        format!("{} 可用（已跳过，可在下方取消跳过）", release.version);
                } else {
                    self.update_note = format!("发现新版本 {}", release.version);
                }
                self.update_staged = None;
            }
            update::Outcome::Staged(staged) => {
                self.update_latest = staged.version.clone();
                self.update_note = format!("已下载 {}，点「立即重启并更新」安装", staged.version);
                self.update_staged = Some(staged);
            }
            update::Outcome::Failed(err) => {
                self.update_note = err;
                self.update_staged = None;
            }
        }
        cx.notify();
    }

    /// 开始检查 + 下载。`probe_only` 为真时只查不下载。
    fn start_update(&mut self, probe_only: bool, cx: &mut Context<Self>) {
        if self.update_rx.is_some() {
            return;
        }
        let source = self.settings.update_source.clone();
        self.update_note = "正在读取更新清单…".to_string();
        self.update_staged = None;
        self.update_rx = Some(update::spawn(move |progress| {
            if probe_only {
                update::run_probe(&source, progress)
            } else {
                update::run_check(&source, progress)
            }
        }));
        cx.notify();
    }

    /// 把已下载的包换上去，然后重启自己。
    fn apply_update(&mut self, cx: &mut Context<Self>) {
        let Some(staged) = self.update_staged.clone() else {
            return;
        };
        match update::apply(&staged.path) {
            Ok(backup) => {
                crate::logging::info(&format!(
                    "更新到 {} 完成，旧程序备份在 {}",
                    staged.version,
                    backup.display()
                ));
                // 换完必须重启：当前进程还在跑旧映像。
                match std::process::Command::new(update::restart_target()).spawn() {
                    Ok(_) => std::process::exit(0),
                    Err(err) => {
                        self.update_note =
                            format!("已更新到 {}，但自动重启失败（{err}），请手动重开", staged.version);
                        cx.notify();
                    }
                }
            }
            Err(err) => {
                self.update_note = err;
                cx.notify();
            }
        }
    }

    fn start_ticker(&mut self, cx: &mut Context<Self>) {        self._ticker = cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(700))
                .await;
            if this.update(cx, |app, cx| app.tick(cx)).is_err() {
                break;
            }
        });
    }

    /// 把 settings.font_dir 里的字体交给 GPUI 字体库。
    ///
    /// 系统没装这些字体时注册表里查不到，只能读文件字节；
    /// dd_fonts 之后新出现的家族名就是这批字体，记下来供设置面板切用。
    fn apply_font_dir(&mut self, cx: &mut Context<Self>) {
        self.extra_fonts.clear();
        let dir = self.settings.font_dir.trim().to_string();
        if dir.is_empty() {
            self.refresh_mono_fonts(cx);
            return;
        }

        let paths = fonts::files(std::path::Path::new(&dir));
        if paths.is_empty() {
            crate::logging::warn(&format!("字体目录里没有可用的 .ttf/.otf：{dir}"));
            self.refresh_mono_fonts(cx);
            return;
        }

        let before: std::collections::HashSet<String> = cx
            .text_system()
            .all_font_names()
            .into_iter()
            .collect();

        let mut fonts = Vec::new();
        let mut families = Vec::new();
        for path in &paths {
            match std::fs::read(path) {
                Ok(bytes) => {
                    if let Some(name) = fonts::family_name(&bytes) {
                        if !families.iter().any(|f: &String| f.eq_ignore_ascii_case(&name)) {
                            families.push(name);
                        }
                    }
                    // DirectWrite 的内存字体引用不复制数据：缓冲一旦释放，
                    // 字体文件就失效（选择时静默回退到系统字体）。这里故意
                    // 泄漏成 &'static [u8]，让字体在整个进程生命周期内有效。
                    let leaked: &'static [u8] = Box::leak(bytes.into_boxed_slice());
                    fonts.push(std::borrow::Cow::Borrowed(leaked));
                }
                Err(error) => crate::logging::warn(&format!("读取字体失败 {}：{error}", path.display())),
            }
        }
        if fonts.is_empty() {
            self.refresh_mono_fonts(cx);
            return;
        }

        match cx.text_system().add_fonts(fonts) {
            Ok(()) => {
                // 系统字体表不一定把新加的家族列出来，先用自己解析的名字兜底。
                self.extra_fonts = cx
                    .text_system()
                    .all_font_names()
                    .into_iter()
                    .filter(|name| !before.contains(name))
                    .collect();
                for family in families {
                    if !self
                        .extra_fonts
                        .iter()
                        .any(|f| f.eq_ignore_ascii_case(&family))
                    {
                        self.extra_fonts.push(family);
                    }
                }
                crate::logging::info(&format!(
                    "已载入字体目录 {dir}：{}",
                    self.extra_fonts.join(", ")
                ));
            }
            Err(error) => {
                crate::logging::warn(&format!("载入字体失败：{error}"));
                self.notify_message(format!("载入字体失败：{error}"), cx);
            }
        }
        self.refresh_mono_fonts(cx);
    }

    /// 系统已安装字体 + 字体目录里的家族，去重后作为字体选择列表。
    fn refresh_mono_fonts(&mut self, cx: &mut Context<Self>) {
        let mut list = self.settings.available_fonts();
        for family in &self.extra_fonts {
            if !list.iter().any(|f| f.eq_ignore_ascii_case(family)) {
                list.push(family.clone());
            }
        }
        self.mono_fonts = list;
        cx.notify();
    }

    /// 懒建 / 增量同步设置面板里的等宽字体下拉。
    ///
    /// 候选列表来自 `mono_fonts`（系统字体 + 字体目录里认出来的），它会在
    /// 「重新扫描」后变化；`settings.mono_font` 也可能被配置文件手改或
    /// 「恢复本页默认」改掉。两条路径都在这里对齐到同一个下拉状态上。
    fn sync_font_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items: Vec<SharedString> = self
            .mono_fonts
            .iter()
            .cloned()
            .map(SharedString::from)
            .collect();
        let current = SharedString::from(self.settings.mono_font.clone());

        match self.font_select.clone() {
            Some(state) => {
                if self.font_select_items != items {
                    state.update(cx, |state, cx| {
                        state.set_items(items.clone(), window, cx);
                    });
                    self.font_select_items = items;
                }
                if state.read(cx).selected_value() != Some(&current) {
                    state.update(cx, |state, cx| {
                        state.set_selected_value(&current, window, cx);
                    });
                }
            }
            None => {
                let index = items
                    .iter()
                    .position(|font| font == &current)
                    .map(IndexPath::new);
                let initial = items.clone();
                let state = cx.new(|cx| {
                    SelectState::new(initial, index, window, cx).searchable(true)
                });
                cx.subscribe(
                    &state,
                    |app, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                        if let SelectEvent::Confirm(Some(font)) = event {
                            let font = font.to_string();
                            if app.settings.mono_font != font {
                                app.settings.mono_font = font;
                                // 回调里没有 Window，主题与编辑器选项留到下一次 render。
                                app.settings_apply_pending = true;
                                cx.notify();
                            }
                        }
                    },
                )
                .detach();
                self.font_select = Some(state);
                self.font_select_items = items;
            }
        }

        if std::mem::take(&mut self.settings_apply_pending) {
            self.update_settings(window, cx);
        }
    }

    /// 界面字体下拉：候选与等宽字体同一份系统字体表，只是写到
    /// `settings.ui_font` 上，直接影响标签、菜单和状态栏。
    fn sync_ui_font_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items: Vec<SharedString> = self
            .mono_fonts
            .iter()
            .cloned()
            .map(SharedString::from)
            .collect();
        let current = SharedString::from(self.settings.ui_font.clone());

        match self.ui_font_select.clone() {
            Some(state) => {
                if self.ui_font_select_items != items {
                    state.update(cx, |state, cx| {
                        state.set_items(items.clone(), window, cx);
                    });
                    self.ui_font_select_items = items;
                }
                if state.read(cx).selected_value() != Some(&current) {
                    state.update(cx, |state, cx| {
                        state.set_selected_value(&current, window, cx);
                    });
                }
            }
            None => {
                let index = items
                    .iter()
                    .position(|font| font == &current)
                    .map(IndexPath::new);
                let initial = items.clone();
                let state =
                    cx.new(|cx| SelectState::new(initial, index, window, cx).searchable(true));
                cx.subscribe(
                    &state,
                    |app, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                        if let SelectEvent::Confirm(Some(font)) = event {
                            let font = font.to_string();
                            if app.settings.ui_font != font {
                                app.settings.ui_font = font;
                                app.settings_apply_pending = true;
                                cx.notify();
                            }
                        }
                    },
                )
                .detach();
                self.ui_font_select = Some(state);
                self.ui_font_select_items = items;
            }
        }

        if std::mem::take(&mut self.settings_apply_pending) {
            self.update_settings(window, cx);
        }
    }

    /// 只把当前页涉及的字段恢复成出厂值，其它页不动。
    fn reset_settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let defaults = Settings::default();
        match self.settings_page {
            SettingsPage::Appearance => {
                self.settings.ui_theme = defaults.ui_theme;
                self.settings.code_theme = defaults.code_theme;
            }
            SettingsPage::Typography => {
                self.settings.mono_font = defaults.mono_font;
                self.settings.mono_size = defaults.mono_size;
                self.settings.ui_font = defaults.ui_font;
                self.settings.ui_size = defaults.ui_size;
                self.settings.font_dir = defaults.font_dir;
                self.extra_fonts.clear();
                self.apply_font_dir(cx);
            }
            SettingsPage::Editor => {
                self.settings.show_line_numbers = defaults.show_line_numbers;
                self.settings.wrap = defaults.wrap;
                self.settings.show_whitespace = defaults.show_whitespace;
                self.settings.outline_open = defaults.outline_open;
                self.settings.tab_size = defaults.tab_size;
            }
            SettingsPage::Preview => {
                self.settings.preview_open = defaults.preview_open;
                self.settings.image_backdrop = defaults.image_backdrop;
                self.settings.preview_width = defaults.preview_width;
            }
            SettingsPage::Files => {
                self.settings.autosave_seconds = defaults.autosave_seconds;
                self.settings.auto_reload = defaults.auto_reload;
                self.settings.restore_session = defaults.restore_session;
            }
            SettingsPage::Update => {
                self.settings.update_source = defaults.update_source;
                self.settings.update_on_start = defaults.update_on_start;
                self.settings.update_skipped = defaults.update_skipped;
                self.update_note.clear();
                self.update_latest.clear();
            }
            SettingsPage::Keys => {}
        }
        self.update_settings(window, cx);
        self.notify_message(format!("已恢复「{}」的默认值", self.settings_page.label()), cx);
        cx.notify();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;

        if let Some(instance) = &self.instance {
            for path in instance.take_pending() {
                self.pending_open.push(path);
                changed = true;
            }
        }

        // 全局热键：资源管理器里选中的文件直接排进待打开队列。
        while let Ok(paths) = self.hotkey_rx.try_recv() {
            for path in paths {
                self.pending_open.push(path);
                changed = true;
            }
        }

        // 窗口最小化或藏在后台时 GPUI 不出帧，光等 render 里的 drain_pending 会把队列卡住
        // （关窗留在后台后按热键就是这个场景）。这里主动把窗口唤回来，并就地打开。
        if !self.pending_open.is_empty() {
            self.wake_window(cx);
        }

        if self.settings.autosave_seconds > 0
            && self.last_autosave.elapsed()
                >= Duration::from_secs(self.settings.autosave_seconds as u64)
        {
            self.last_autosave = Instant::now();
            for index in 0..self.docs.len() {
                if self.docs[index].dirty && self.docs[index].path.is_some() {
                    self.save_doc(index, cx);
                    changed = true;
                }
            }
        }

        if self.settings.auto_reload && self.last_external_check.elapsed() >= Duration::from_secs(2)
        {
            self.last_external_check = Instant::now();
            for doc in &mut self.docs {
                let Some(path) = &doc.path else { continue };
                if doc.dirty {
                    continue;
                }
                let Some(mtime) = io::modified(path) else {
                    continue;
                };
                if doc.mtime.is_some_and(|known| mtime > known) {
                    doc.stale = true;
                    changed = true;
                }
            }
        }

        if !self.pdf_jobs.is_empty() {
            let mut pending = Vec::new();
            for (key, receiver) in self.pdf_jobs.drain(..) {
                match receiver.try_recv() {
                    Ok(Ok(rendered)) => {
                        if let Some(doc) = self.docs.iter_mut().find(|d| d.key == key) {
                            doc.pdf_note = if rendered.truncated() {
                                format!(
                                    "仅渲染前 {} 页（共 {} 页）",
                                    rendered.pages.len(),
                                    rendered.page_count
                                )
                            } else {
                                String::new()
                            };
                            doc.pdf_pages = rendered.pages;
                        }
                        changed = true;
                    }
                    Ok(Err(err)) => {
                        if let Some(doc) = self.docs.iter_mut().find(|d| d.key == key) {
                            doc.pdf_note = format!("PDF 渲染失败：{err}");
                        }
                        changed = true;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => pending.push((key, receiver)),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        changed = true;
                    }
                }
            }
            self.pdf_jobs = pending;
        }

        // 更新任务：后台线程把进度塞进通道，这里每 700ms 取一次。
        if let Some(receiver) = self.update_rx.take() {
            let mut keep = true;
            loop {
                match receiver.try_recv() {
                    Ok(update::Progress::Status(text)) => {
                        self.update_note = text;
                        changed = true;
                    }
                    Ok(update::Progress::Bytes(got, total)) => {
                        self.update_note = if total > 0 {
                            format!(
                                "正在下载：{:.1} / {:.1} MB（{}%）",
                                got as f64 / 1_048_576.0,
                                total as f64 / 1_048_576.0,
                                got * 100 / total.max(1)
                            )
                        } else {
                            format!("正在下载：{:.1} MB", got as f64 / 1_048_576.0)
                        };
                        changed = true;
                    }
                    Ok(update::Progress::Done(outcome)) => {
                        self.finish_update(outcome, cx);
                        keep = false;
                        changed = true;
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.update_note = "更新任务已结束，但没有回报结果".to_string();
                        keep = false;
                        changed = true;
                        break;
                    }
                }
            }
            if keep {
                self.update_rx = Some(receiver);
            }
        }

        // 启动时检查更新：只在用户自己打开开关后才发请求，默认不联网。
        if self.settings.update_on_start
            && self.update_rx.is_none()
            && self.update_staged.is_none()
            && self.update_note.is_empty()
            && self.last_update_check.elapsed() >= Duration::from_secs(5)
        {
            self.last_update_check = Instant::now();
            let source = self.settings.update_source.clone();
            self.update_note = "正在检查更新…".to_string();
            self.update_rx = Some(update::spawn(move |progress| {
                update::run_probe(&source, progress)
            }));
            changed = true;
        }

        // API 视图的后台请求：先把回执收完再改状态，避免借用冲突。
        let mut api_results: Vec<(usize, Result<crate::api::Response, String>)> = Vec::new();
        let mut api_dead: Vec<usize> = Vec::new();
        for index in 0..self.docs.len() {
            let Some(api) = self.docs[index].api.as_ref() else {
                continue;
            };
            let Some(receiver) = api.rx.as_ref() else {
                continue;
            };
            match receiver.try_recv() {
                Ok(result) => api_results.push((index, result)),
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => api_dead.push(index),
            }
        }
        for (index, result) in api_results {
            if let Some(api) = self.docs[index].api.as_mut() {
                api.sending = false;
                api.rx = None;
                api.started = None;
                match result {
                    Ok(response) => {
                        crate::logging::info(&format!("API 响应：HTTP {} · {} ms · {} 字节{}", response.status, response.elapsed_ms, response.bytes, if response.truncated { "（已截断）" } else { "" }));
                        api.error.clear();
                        api.response = Some(response);
                    }
                    Err(message) => {
                        crate::logging::info(&format!("API 失败：{message}"));
                        api.response = None;
                        api.error = message;
                    }
                }
            }
            changed = true;
        }
        for index in api_dead {
            if let Some(api) = self.docs[index].api.as_mut() {
                api.sending = false;
                api.rx = None;
                api.error = "后台线程没有回报结果".to_string();
            }
            changed = true;
        }

        if let Some((kind, receiver)) = self.dialog.take() {            match receiver.try_recv() {
                Ok(Some(path)) => {
                    match kind {
                        DialogKind::OpenFile | DialogKind::OpenFolder => {
                            self.pending_actions.push(PendingAction::Open(path));
                        }
                        DialogKind::FontDir => {
                            self.pending_actions.push(PendingAction::FontDir(path));
                        }
                        DialogKind::SaveAs(index) => {
                            self.pending_actions
                                .push(PendingAction::SaveAsTo(index, path));
                        }
                    }
                    changed = true;
                }
                Ok(None) => {}
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.dialog = Some((kind, receiver));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            }
        }
        if !self.pending_actions.is_empty() {
            changed = true;
        }

        if self
            .message_at
            .is_some_and(|at| at.elapsed() > Duration::from_secs(6))
        {
            self.message.clear();
            self.message_at = None;
            changed = true;
        }

        if changed {
            cx.notify();
        }
    }

    // ---------------------------------------------------------------- 主题

    fn apply_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kind = self.settings.ui_theme;
        let dark = kind.is_dark();
        let mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, Some(window), cx);

        // 先用一套中性灰阶覆盖整块色板，再只把强调色钉在一处。
        // 走 `Theme::update` 而不是 `global_mut`，否则 colors / tokens / base
        // 三份拷贝会各走各的（滚动条、画布背景会留在旧配色）。
        Theme::update(cx, |theme| {
            look::apply(theme, kind);

            theme.mono_font_family = self.settings.mono_font.clone().into();
            theme.mono_font_size = px(self.settings.mono_size);
            theme.font_family = self.settings.ui_font.clone().into();
            theme.font_size = px(self.settings.ui_size);

            // 强调色：浅色 / 深色是朱红，Claude 换成 Anthropic 的珊瑚，
            // Apple 换成 Action Blue（按下走 #0055AA，比 focus 蓝 #0071E3 稳住），
            // DeepSeek 用品牌钴蓝 #4176E6，按下取深两档的 #2C53AB，
            // SpaceX 没有品牌色，白本身就是强调。
            let accent: Hsla = rgb(kind.accent()).into();
            let (hover, active) = match kind {
                UiTheme::Claude => (0xBC6C50, 0xA9583E),
                UiTheme::Apple => (0x0071E3, 0x0055AA),
                UiTheme::DeepSeek => (0x3662C9, 0x2C53AB),
                UiTheme::SpaceX => (0xD8D8DC, 0xB4B4BA),
                UiTheme::Dark => (0xB93A16, 0xA3330F),
                UiTheme::Light => (0xB93A14, 0xA3330F),
            };
            let accent_hover: Hsla = rgb(hover).into();
            let accent_active: Hsla = rgb(active).into();
            let on_accent: Hsla = rgb(kind.accent_foreground()).into();

            theme.colors.accent = accent;
            theme.colors.accent_foreground = on_accent;
            theme.colors.caret = accent;
            theme.colors.primary = accent;
            theme.colors.primary_foreground = on_accent;
            theme.colors.primary_hover = accent_hover;
            theme.colors.primary_active = accent_active;
            theme.colors.button_primary = accent;
            theme.colors.button_primary_hover = accent_hover;
            theme.colors.button_primary_active = accent_active;
            theme.colors.button_primary_foreground = on_accent;
            theme.colors.ring = accent;
            theme.colors.link = accent;
            theme.colors.link_hover = accent_hover;
            // 选区只是强调色的淡淡一层，不抢文字。
            theme.colors.selection = Hsla {
                a: if dark { 0.28 } else { 0.16 },
                ..accent
            };

            let json = codetheme::theme_json(self.settings.code_theme, dark);
            if let Ok(highlight) = serde_json::from_str::<HighlightTheme>(&json) {
                theme.highlight_theme = std::sync::Arc::new(highlight);
            }
        });

        // 原生标题栏默认永远是浅色，深色主题下会顶上一条白边。
        // GPUI 不管这块，需要自己叫 DWM 打开沉浸式深色。
        sync_native_chrome(window, kind);
    }

    fn update_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.sanitize();
        if let Err(err) = self.settings.save() {
            self.notify_message(format!("设置保存失败：{err}"), cx);
        }
        self.apply_theme(window, cx);
        self.sync_editor_options(window, cx);
        self.outline_open = self.settings.outline_open;
        cx.notify();
    }

    fn sync_editor_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let numbers = self.settings.show_line_numbers;
        let wrap = self.settings.wrap;
        let whitespace = self.settings.show_whitespace;
        let tab_size = self.settings.tab_size;
        for doc in &self.docs {
            if let Some(editor) = &doc.editor {
                editor.update(cx, |state, cx| {
                    state.set_line_number(numbers, window, cx);
                    state.set_soft_wrap(wrap, window, cx);
                    state.set_show_whitespaces(whitespace, window, cx);
                    state.set_tab_size(
                        TabSize {
                            tab_size,
                            hard_tabs: false,
                        },
                        cx,
                    );
                });
            }
        }
    }

    fn notify_message(&mut self, text: String, cx: &mut Context<Self>) {
        self.message = text;
        self.message_at = Some(Instant::now());
        cx.notify();
    }

    /// 把声明的扩展名接管成默认程序。
    ///
    /// `include_risky` 为真时连 `.html` / `.bat` 这类一起接管——它们双击本来
    /// 是「开浏览器」「跑脚本」，抢过来会打断日常操作，所以默认不动它们。
    fn take_default_apps(&mut self, include_risky: bool, cx: &mut Context<Self>) {
        let exts: Vec<&str> = crate::shellmenu::SUPPORTED
            .iter()
            .copied()
            .filter(|ext| include_risky || !crate::shellmenu::RISKY.contains(ext))
            .collect();
        // 先补齐 ProgID / Capabilities，接管才有落点。
        if let Err(err) = crate::shellmenu::install() {
            self.notify_message(format!("注册失败：{err}"), cx);
            return;
        }
        self.shell_registered = true;
        let report = crate::shellmenu::take_over(&exts);
        let mut text = report.summary();
        if include_risky {
            text.push_str("（.html/.bat 这类也归了 RustOpen）");
        } else {
            // 顺手把历史遗留的劫持还回去：老版本 `--associate` 可能给 .bat 写过默认值。
            let released = crate::shellmenu::release_risky();
            if !released.is_empty() {
                text.push_str(&format!("；已还原 {}", released.join(" ")));
            }
            let stuck = crate::shellmenu::stuck_extensions();
            if !stuck.is_empty() {
                text.push_str(&format!(
                    "；{} 归系统文本处理，可在右键「打开方式」里手动选一次",
                    stuck.join(" ")
                ));
            }
            text.push_str("，.html/.bat/.ps1 等仍归原程序");
        }
        crate::logging::info(&format!("默认程序：{text}"));
        self.notify_message(text, cx);
    }

    // ---------------------------------------------------------------- 文档

    fn language_for(path: &Path) -> &'static str {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        // 有些文件没有点，扩展名直接粘在名字末尾（`综合体检-税务风险通用版json`），
        // 没有扩展名时取名字结尾的字母串再试一次。
        let ext = if ext.is_empty() {
            trailing_letters(&name)
        } else {
            ext
        };
        match ext.as_str() {
            "rs" => "rust",
            "py" | "pyw" => "python",
            "js" | "mjs" | "cjs" | "jsx" => "javascript",
            "ts" | "tsx" | "mts" | "cts" => "typescript",
            "json" | "jsonc" => "json",
            "toml" => "toml",
            "yaml" | "yml" => "yaml",
            "md" | "markdown" | "mdx" => "markdown",
            "html" | "htm" | "xhtml" => "html",
            "css" | "scss" | "less" => "css",
            "sh" | "bash" | "zsh" | "fish" | "ps1" => "bash",
            "c" | "h" => "c",
            "cc" | "cpp" | "cxx" | "hpp" | "hxx" => "cpp",
            "cs" => "csharp",
            "go" => "go",
            "java" => "java",
            "lua" => "lua",
            "sql" => "sql",
            "mk" => "make",
            "cmake" => "cmake",
            "diff" | "patch" => "diff",
            "proto" => "proto",
            _ if name == "makefile" || name == "dockerfile" => "text",
            _ => "text",
        }
    }

    fn is_image(path: &Path) -> bool {
        matches!(
            path.extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
        )
    }

    fn is_pdf(path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
    }

    /// 规范化路径：既能去重（`.\a.txt` 与 `a.txt` 是同一个文件），又不拿来当
    /// 显示名（`\\?\E:\...` 太丑）。
    fn canonical_key(path: &Path) -> String {
        let absolute = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let text = absolute.to_string_lossy().replace('\\', "/");
        text.strip_prefix("//?/")
            .unwrap_or(&text)
            .to_ascii_lowercase()
    }

    /// 单行文本输入框（SM4 的 key / iv / 密文用）。
    ///
    /// 不复用 [`Self::make_editor`]：那个会给编辑器挂 `on_edited`，用来把内容
    /// 回写给 `Doc` 并标脏 —— API 面板里的 key 不是文档，走那条路会把整个
    /// 标签当成被改过的文件。这里只造一个裸输入框，值在点「解密」时现读。
    #[allow(dead_code)]
    fn make_plain_input(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        let text = text.to_string();
        cx.new(|cx| {
            let mut state = EditorState::new(window, cx);
            state.set_line_number(false, window, cx);
            state.set_soft_wrap(false, window, cx);
            state.set_show_whitespaces(false, window, cx);
            state.set_folding(false, window, cx);
            state.set_searchable(false, cx);
            state.set_readonly(false, cx);
            state.set_value(text, window, cx);
            state.language("text")
        })
    }

    fn make_editor(
        &mut self,
        text: &str,
        lang: &str,
        read_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        let text = text.to_string();
        let numbers = self.settings.show_line_numbers;
        let wrap = self.settings.wrap;
        let whitespace = self.settings.show_whitespace;
        let tab_size = self.settings.tab_size;
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx);
            state.set_value(text, window, cx);
            state.set_line_number(numbers, window, cx);
            state.set_soft_wrap(wrap, window, cx);
            state.set_show_whitespaces(whitespace, window, cx);
            state.set_tab_size(
                TabSize {
                    tab_size,
                    hard_tabs: false,
                },
                cx,
            );
            state.set_readonly(read_only, cx);
            state.set_folding(true, window, cx);
            // 编辑器自带一套内置查找面板（绑了 ctrl-f），面板只有计数和几个
            // 无标签小按钮，和我们的查找栏重复。关掉后 ctrl-f 会冒泡到根节点，
            // 由 handle_shortcut 打开真正可用的查找栏。
            state.set_searchable(false, cx);
            state.language(lang)
        });

        cx.subscribe(
            &editor,
            |this: &mut Self, editor, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.on_edited(editor.entity_id(), cx);
                }
            },
        )
        .detach();

        editor
    }

    fn new_blank(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = "text";
        let editor = self.make_editor("", lang, false, window, cx);
        let title = next_untitled_title(self.docs.iter().map(|d| d.title.as_str()));
        self.docs.push(Doc {
            path: None,
            key: String::new(),
            title,
            kind: DocKind::Code,
            lang: lang.to_string(),
            editor: Some(editor.clone()),
            text: SharedString::default(),
            dirty: false,
            encoding: Encoding::Utf8,
            eol: Eol::Lf,
            read_only: false,
            stale: false,
            zoom: 1.0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            pdf_pages: Vec::new(),
            pdf_note: String::new(),
            image_size: None,
            chars: 0,
            lines: 1,
            outline: Vec::new(),
            mtime: None,
            find_marks: None,
            find_ruler: None,
            api: None,
        });
        self.active = self.docs.len() - 1;
        let handle = editor.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        self.sync_session();
        cx.notify();
    }

    fn open_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let key = Self::canonical_key(path);
        if let Some(existing) = self
            .docs
            .iter()
            .position(|d| !d.key.is_empty() && d.key == key)
        {
            self.active = existing;
            self.focus_active(window, cx);
            cx.notify();
            return;
        }

        if !path.exists() {
            self.notify_message(format!("文件不存在：{}", path.display()), cx);
            return;
        }

        // 拖进来/命令行给的是目录：当作工作区展开，不占标签。
        if path.is_dir() {
            self.open_folder(path, cx);
            return;
        }

        let title = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        let lang = Self::language_for(path).to_string();
        let mtime = io::modified(path);

        if Self::is_pdf(path) {
            let (sender, receiver) = std::sync::mpsc::channel();
            let target = path.to_path_buf();
            // WinRT 的 PDF 渲染是同步阻塞的，放后台线程，UI 靠 tick 轮询结果。
            std::thread::spawn(move || {
                let result = crate::pdf::render(&target);
                let _ = sender.send(result);
            });
            self.docs.push(Doc {
                path: Some(path.to_path_buf()),
                key: key.clone(),
                title,
                kind: DocKind::Pdf,
                lang,
                editor: None,
                text: SharedString::default(),
                dirty: false,
                encoding: Encoding::Utf8,
                eol: Eol::Lf,
                read_only: true,
                stale: false,
                zoom: 1.0,
                scroll_x: 0.0,
                scroll_y: 0.0,
                image_size: None,
                pdf_pages: Vec::new(),
                pdf_note: "正在渲染 PDF…".to_string(),
                chars: 0,
                lines: 0,
                outline: Vec::new(),
                mtime,
                find_marks: None,
                find_ruler: None,
                api: None,
            });
            self.active = self.docs.len() - 1;
            self.pdf_jobs.push((key, receiver));
            self.session.push_recent(path);
            self.sync_session();
            self.notify_message(format!("正在渲染 PDF：{}", path.display()), cx);
            return;
        }

        if Self::is_image(path) {
            let bytes = std::fs::read(path).unwrap_or_default();
            self.docs.push(Doc {
                path: Some(path.to_path_buf()),
                key,
                title,
                kind: DocKind::Image,
                lang,
                editor: None,
                text: SharedString::default(),
                dirty: false,
                encoding: Encoding::Utf8,
                eol: Eol::Lf,
                read_only: true,
                stale: false,
                zoom: 1.0,
                scroll_x: 0.0,
                scroll_y: 0.0,
                pdf_pages: Vec::new(),
                pdf_note: String::new(),
                image_size: io::image_dimensions(&bytes),
                chars: 0,
                lines: 0,
                outline: Vec::new(),
                mtime,
                find_marks: None,
                find_ruler: None,
                api: None,
            });
            self.active = self.docs.len() - 1;
            self.session.push_recent(path);
            self.sync_session();
            self.notify_message(format!("图片预览：{}", path.display()), cx);
            return;
        }

        // 二进制文件（xlsx/docx/pptx/压缩包/可执行文件…）读成文本只会是乱码，
        // 先问一句再决定；用户点过「仍然打开」就用一次性标记放行。
        if self.binary_bypass.as_deref() != Some(path) {
            if let Some(note) = io::binary_note(path) {
                self.pending_binary = Some((path.to_path_buf(), note));
                cx.notify();
                return;
            }
        }

        let decoded = match io::read_text(path) {
            Ok(text) => text,
            Err(err) => {
                self.notify_message(format!("打开失败：{err}"), cx);
                return;
            }
        };
        let binary = {
            use std::io::Read as _;
            std::fs::File::open(path)
                .ok()
                .and_then(|mut file| {
                    let mut buf = [0u8; 8192];
                    file.read(&mut buf)
                        .ok()
                        .map(|read| io::looks_binary(&buf[..read]))
                })
                .unwrap_or(false)
        };
        let kind = if lang == "markdown" {
            DocKind::Markdown
        } else {
            DocKind::Code
        };
        if kind == DocKind::Markdown {
            self.preview_open = true;
        }
        let read_only = decoded.read_only() || binary;
        let editor = self.make_editor(&decoded.text, &lang, read_only, window, cx);
        let chars = decoded.text.chars().count();
        let lines = decoded.text.lines().count().max(1);
        let outline = if self.outline_open {
            outline::outline_for(&lang, &decoded.text)
        } else {
            Vec::new()
        };

        self.docs.push(Doc {
            path: Some(path.to_path_buf()),
            key,
            title,
            kind,
            lang,
            editor: Some(editor.clone()),
            text: SharedString::from(decoded.text),
            dirty: false,
            encoding: decoded.encoding,
            eol: decoded.eol,
            read_only,
            stale: false,
            zoom: 1.0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            pdf_pages: Vec::new(),
            pdf_note: String::new(),
            image_size: None,
            chars,
            lines,
            outline,
            mtime,
            find_marks: None,
            find_ruler: None,
            api: None,
        });
        self.active = self.docs.len() - 1;
        self.session.push_recent(path);
        self.sync_session();
        let handle = editor.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        // 提示只说文件名：整条路径会把浮层撑得很宽，还压住正文。
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        let mut note = format!("已打开 {name}");
        if read_only {
            note.push_str(if binary {
                "（二进制文件，已按只读打开，内容是乱码）"
            } else {
                "（编码无法无损还原，已按只读打开）"
            });
        }
        self.notify_message(note, cx);
    }

    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        if let Some(editor) = &doc.editor {
            let handle = editor.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
    }

    fn on_edited(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let Some(index) = self
            .docs
            .iter()
            .position(|d| d.editor.as_ref().map(|e| e.entity_id()) == Some(id))
        else {
            return;
        };
        let Some(editor) = self.docs[index].editor.clone() else {
            return;
        };
        let snapshot = editor.read(cx).value();
        // API 标签的输入是 curl 命令，不是文件：只重新解析，既不标脏也不进会话。
        if self.docs[index].kind == DocKind::Api {
            let chars = snapshot.chars().count();
            let lines = snapshot.lines().count().max(1);
            let doc = &mut self.docs[index];
            doc.text = snapshot.clone();
            doc.chars = chars;
            doc.lines = lines;
            if let Some(api) = doc.api.as_mut() {
                api.refresh(&snapshot);
            }
            cx.notify();
            return;
        }
        let chars = snapshot.chars().count();
        let lines = snapshot.lines().count().max(1);
        let doc = &mut self.docs[index];
        doc.text = snapshot;
        doc.dirty = true;
        doc.chars = chars;
        doc.lines = lines;
        if self.outline_open {
            let lang = doc.lang.clone();
            doc.outline = outline::outline_for(&lang, &doc.text);
        }
        if self.find.open {
            let hay = self.docs[index].text.to_string();
            self.find.refresh(&hay);
            self.sync_find_marks(cx);
        }
        self.sync_session();
        cx.notify();
    }

    /// 把当前标签写回磁盘。返回是否真的写成功。
    fn save_doc(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let Some(doc) = self.docs.get(index) else {
            return false;
        };
        if doc.kind == DocKind::Image {
            self.notify_message("图片是只读预览，不会写回文件".to_string(), cx);
            return false;
        }
        if doc.read_only {
            self.notify_message(
                "这份文件按只读打开：编码无法无损还原，禁止覆盖原文件".to_string(),
                cx,
            );
            return false;
        }
        let Some(path) = doc.path.clone() else {
            self.notify_message("尚未选择保存位置：请用「另存为」".to_string(), cx);
            return false;
        };

        let bytes = io::encode(&doc.text, doc.encoding, doc.eol);
        match io::atomic_write(&path, &bytes) {
            Ok(()) => {
                let mtime = io::modified(&path);
                if let Some(doc) = self.docs.get_mut(index) {
                    doc.dirty = false;
                    doc.stale = false;
                    doc.mtime = mtime;
                }
                self.session.push_recent(&path);
                self.sync_session();
                self.notify_message(format!("已保存 {}", path.display()), cx);
                true
            }
            Err(err) => {
                self.notify_message(format!("保存失败：{err}"), cx);
                false
            }
        }
    }

    fn save_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        if self.docs.get(index).is_some_and(|d| d.path.is_none()) {
            self.save_as(index, window, cx);
            return;
        }
        self.save_doc(index, cx);
    }

    /// 在后台线程弹系统对话框：结果的接收交给 ticker，真正的打开 / 保存放在 render。
    fn start_dialog(
        &mut self,
        kind: DialogKind,
        start_dir: Option<PathBuf>,
        file_name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.dialog.is_some() {
            self.notify_message("已有选择对话框在等待操作".to_string(), cx);
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        crate::logging::info(&format!("打开系统对话框：{:?}", kind));
        let parent = ParentHwnd(self.hwnd);
        std::thread::spawn(move || {
            let picked = with_sta(move || {
                let mut dialog = rfd::FileDialog::new();
                if parent.0 != 0 {
                    dialog = dialog.set_parent(&parent);
                }
                if let Some(dir) = start_dir.filter(|dir| dir.is_dir()) {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(name) = file_name {
                    dialog = dialog.set_file_name(name);
                }
                match kind {
                    DialogKind::OpenFolder | DialogKind::FontDir => dialog.pick_folder(),
                    DialogKind::OpenFile => dialog.pick_file(),
                    DialogKind::SaveAs(_) => dialog.save_file(),
                }
            });
            crate::logging::info(&format!(
                "系统对话框返回：{:?}",
                picked.as_ref().map(|p| p.display().to_string())
            ));
            let _ = tx.send(picked);
        });
        self.dialog = Some((kind, rx));
        cx.notify();
    }

    fn choose_font_dir(&mut self, cx: &mut Context<Self>) {
        let dir = if self.settings.font_dir.trim().is_empty() {
            None
        } else {
            Some(std::path::PathBuf::from(self.settings.font_dir.clone()))
        };
        self.start_dialog(DialogKind::FontDir, dir, None, cx);
    }

    fn choose_open(&mut self, cx: &mut Context<Self>) {
        let dir =
            (!self.settings.last_dir.is_empty()).then(|| PathBuf::from(&self.settings.last_dir));
        self.start_dialog(DialogKind::OpenFile, dir, None, cx);
    }

    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let dir =
            (!self.settings.last_dir.is_empty()).then(|| PathBuf::from(&self.settings.last_dir));
        self.start_dialog(DialogKind::OpenFolder, dir, None, cx);
    }

    fn save_as(&mut self, index: usize, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(index) else {
            return;
        };
        if doc.kind == DocKind::Image {
            self.notify_message("图片不能另存为文本".to_string(), cx);
            return;
        }
        let start_dir = doc
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
            .or_else(|| {
                (!self.settings.last_dir.is_empty()).then(|| PathBuf::from(&self.settings.last_dir))
            });
        let file_name = Some(doc.title.clone());
        self.start_dialog(DialogKind::SaveAs(index), start_dir, file_name, cx);
    }

    fn save_doc_to(
        &mut self,
        index: usize,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.docs.get(index) else {
            return;
        };
        let path = path.to_path_buf();
        let new_lang = Self::language_for(&path).to_string();
        let text = doc.text.to_string();
        let encoding = doc.encoding;
        let eol = doc.eol;
        let bytes = io::encode(&text, encoding, eol);
        if let Err(err) = io::atomic_write(&path, &bytes) {
            self.notify_message(format!("保存失败：{err}"), cx);
            return;
        }

        let title = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let key = Self::canonical_key(&path);
        let mtime = io::modified(&path);
        let lang_changed = self.docs[index].lang != new_lang;
        {
            let doc = &mut self.docs[index];
            doc.path = Some(path.clone());
            doc.key = key;
            doc.title = title;
            doc.lang = new_lang.clone();
            doc.dirty = false;
            doc.stale = false;
            doc.mtime = mtime;
            doc.kind = if new_lang == "markdown" {
                DocKind::Markdown
            } else {
                DocKind::Code
            };
        }
        if lang_changed {
            // 换语言 = 换语法树，只能重建 EditorState；文本原样带过去。
            let read_only = self.docs[index].read_only;
            let editor = self.make_editor(&text, &new_lang, read_only, window, cx);
            self.docs[index].editor = Some(editor);
            // 旧编辑器上的装饰集合随之作废，必须让下次查找重建。
            self.docs[index].find_marks = None;
            self.docs[index].find_ruler = None;
        }
        self.settings.last_dir = path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let _ = self.settings.save();
        self.session.push_recent(&path);
        self.sync_session();
        self.notify_message(format!("已保存 {}", path.display()), cx);
        self.focus_active(window, cx);
    }

    fn reload_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        let Some(doc) = self.docs.get(index) else {
            return;
        };
        let Some(path) = doc.path.clone() else { return };
        if doc.dirty {
            self.notify_message("文件有未保存的修改，先保存再重新载入".to_string(), cx);
            return;
        }
        let Ok(decoded) = io::read_text(&path) else {
            self.notify_message("重新载入失败".to_string(), cx);
            return;
        };
        // 二进制文件就算解得出文本也不能写回：`open_path` 与这里必须用同一份判定，
        // 否则打开时只读、重新载入后变成可写，一按 Ctrl+S 就把原文件毁了。
        let binary = looks_binary_file(&path);
        let read_only = decoded.read_only() || binary;
        let lang = self.docs[index].lang.clone();
        let editor = self.make_editor(&decoded.text, &lang, read_only, window, cx);
        let chars = decoded.text.chars().count();
        let lines = decoded.text.lines().count().max(1);
        let outline = if self.outline_open {
            outline::outline_for(&lang, &decoded.text)
        } else {
            Vec::new()
        };
        let mtime = io::modified(&path);
        let doc = &mut self.docs[index];
        doc.editor = Some(editor);
        // 编辑器和文本一起换了，旧的装饰集合已经没有对应的文档。
        doc.find_marks = None;
        doc.find_ruler = None;
        doc.text = SharedString::from(decoded.text);
        doc.encoding = decoded.encoding;
        doc.eol = decoded.eol;
        doc.read_only = read_only;
        doc.stale = false;
        doc.mtime = mtime;
        doc.chars = chars;
        doc.lines = lines;
        doc.outline = outline;
        self.notify_message("已重新载入".to_string(), cx);
        self.focus_active(window, cx);
    }

    fn request_close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.docs.len() {
            return;
        }
        if self.docs[index].dirty {
            self.pending_close_tab = Some(index);
            cx.notify();
            return;
        }
        self.close_tab_now(index, cx);
    }

    fn close_tab_now(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.docs.len() {
            return;
        }
        self.docs.remove(index);
        if self.docs.is_empty() {
            self.active = 0;
            self.session.clear_open();
            let _ = self.session.save();
            cx.notify();
            return;
        }
        if self.active >= self.docs.len() {
            self.active = self.docs.len() - 1;
        } else if index < self.active {
            self.active -= 1;
        }
        // 命中列表属于被关掉的那份文档，换个标签重新算。
        if self.find.open {
            self.refresh_find(cx);
        }
        self.sync_session();
        cx.notify();
    }

    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // 点窗口的关闭按钮时只收起窗口：全局热键挂在本进程上，进程一退
        // 「选中文件按快捷键打开」就全失效了。真退出走菜单 / Ctrl+Q。
        if close_action(self.quitting, self.settings.run_in_background) == CloseAction::Minimize {
            self.sync_session();
            let _ = self.session.save();
            window.minimize_window();
            crate::logging::info("关闭窗口：保留在后台（全局热键仍可用，退出请用 Ctrl+Q）");
            return false;
        }
        let dirty: Vec<usize> = self
            .docs
            .iter()
            .enumerate()
            .filter(|(_, d)| d.dirty)
            .map(|(i, _)| i)
            .collect();
        if dirty.is_empty() {
            self.sync_session();
            let _ = self.session.save();
            return true;
        }
        self.pending_close = true;
        let _ = window;
        cx.notify();
        false
    }

    fn save_all_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let untitled = self.docs.iter().any(|d| d.dirty && d.path.is_none());
        if untitled {
            self.notify_message("有未命名文档：请先「另存为」再退出".to_string(), cx);
            return;
        }
        for index in 0..self.docs.len() {
            if self.docs[index].dirty && !self.save_doc(index, cx) {
                return;
            }
        }
        self.pending_close = false;
        self.sync_session();
        let _ = self.session.save();
        window.remove_window();
    }

    fn discard_all_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for doc in &mut self.docs {
            doc.dirty = false;
        }
        self.pending_close = false;
        self.sync_session();
        let _ = self.session.save();
        let _ = cx;
        window.remove_window();
    }

    // ---------------------------------------------------------------- 查找

    fn active_text(&self) -> Option<String> {
        self.docs.get(self.active).map(|d| d.text.to_string())
    }

    fn open_find(&mut self, with_replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.find.open = true;
        self.find.replace_visible = with_replace;
        // 查找面板开着时活动编辑器置为只读，避免鼠标点回文档后字符漏进正文。
        self.sync_readonly_mode(cx);
        // 光标停在编辑器里时，把选中的单词直接带进查找框。
        if self.find.query.is_empty() {
            if let Some(snippet) = self.selected_snippet(cx) {
                self.find.query = snippet;
            }
        }
        let query = self.find.query.clone();
        let hay = self.active_text().unwrap_or_default();
        self.find.refresh(&hay);
        self.sync_find_marks(cx);
        // 查找框是 1 行 Editor，自带 gpui-base 的输入管线，聚焦后中文输入法也能用。
        // 焦点与取值放到事件派发之后再执行：直接在当前窗口事件里更新实体，
        // 会和外层 dispatch_event 持有的 App 借用冲突（async_context.rs:66 panic）。
        cx.defer_in(window, move |this, window, cx| {
            let input = this.find_query_input.clone();
            input.update(cx, |state, cx| {
                state.set_value(query, window, cx);
                state.focus(window, cx);
            });
            cx.notify();
        });
    }

    fn sync_find_query(&mut self, cx: &mut Context<Self>) {
        let query = self.find_query_input.read(cx).value().to_string();
        // 观察通知比输入事件密集得多（光标移动、选中变化都会 notify），
        // 值没变就别重扫全文。
        if query == self.find.query {
            return;
        }
        self.find.query = query;
        self.refresh_find(cx);
    }

    fn sync_find_replacement(&mut self, cx: &mut Context<Self>) {
        self.find.replacement = self.find_replace_input.read(cx).value().to_string();
        cx.notify();
    }

    fn focus_find_field(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let input = if replace {
            self.find_replace_input.clone()
        } else {
            self.find_query_input.clone()
        };
        cx.defer_in(window, move |_this, window, cx| {
            input.update(cx, |state, cx| state.focus(window, cx));
        });
    }

    /// 选中文本里可以安全塞进单行查找框的那一段。
    fn selected_snippet(&self, cx: &Context<Self>) -> Option<String> {
        let editor = self.docs.get(self.active)?.editor.clone()?;
        let text = editor.read(cx).selected_text().to_string();
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.contains('\n') || trimmed.chars().count() > 80 {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find.close();
        self.sync_readonly_mode(cx);
        // 关掉面板后命中块也要一起撤掉，否则文档上留着一片本来就无法操作的色块。
        self.sync_find_marks(cx);
        let editor = self
            .docs
            .get(self.active)
            .and_then(|doc| doc.editor.clone());
        cx.defer_in(window, move |_this, window, cx| {
            if let Some(editor) = editor {
                let handle = editor.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
            }
        });
        cx.notify();
    }

    /// 查找面板开着时活动编辑器必须只读，否则字符会漏进文档。
    fn sync_readonly_mode(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        let Some(editor) = doc.editor.clone() else {
            return;
        };
        let read_only = doc.read_only || self.find.open;
        editor.update(cx, |state, cx| state.set_readonly(read_only, cx));
    }

    fn refresh_find(&mut self, cx: &mut Context<Self>) {
        let query = self.find.query.clone();
        if let Some(hay) = self.active_text() {
            self.find.set_query(query, &hay);
        }
        self.sync_find_marks(cx);
        cx.notify();
    }

    /// 把查找命中画进编辑器：所有命中一层淡色块，当前这一处加重。
    ///
    /// 装饰集合挂在编辑器实体上，必须复用同一份句柄 —— 每次按键都新建一个
    /// 集合会一直堆积。编辑器被重建（换语言 / 重新载入）时 `find_marks`
    /// 已被置回 `None`，这里自然重新创建。
    fn sync_find_marks(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.docs.get(self.active).and_then(|d| d.editor.clone()) else {
            return;
        };
        let accent: Hsla = cx.theme().colors.accent;
        let current = if self.find.open {
            self.find.current_range()
        } else {
            None
        };
        let marks: Vec<RangeDecoration> = if self.find.open {
            self.find
                .matches
                .iter()
                .map(|range| {
                    let color = if Some(range) == current.as_ref() {
                        accent.opacity(0.35)
                    } else {
                        accent.opacity(0.16)
                    };
                    RangeDecoration::new(range.clone())
                        .with_style(RangeDecorationStyle::Fill)
                        .with_color(color)
                })
                .collect()
        } else {
            Vec::new()
        };
        // 标尺上的刻度只画当前命中：一万条刻度既看不清也白吃布局时间。
        let ruler: Vec<OverviewRulerDecoration> = current
            .map(|range| OverviewRulerDecoration::new(range).with_lane(OverviewRulerLane::Full))
            .into_iter()
            .collect();

        let (marks_handle, ruler_handle) = {
            let Some(doc) = self.docs.get_mut(self.active) else {
                return;
            };
            match (doc.find_marks.clone(), doc.find_ruler.clone()) {
                (Some(marks), Some(ruler)) => (marks, ruler),
                _ => {
                    let marks = editor.update(cx, |state, cx| {
                        state.create_range_decorations_collection(Vec::new(), cx)
                    });
                    let ruler = editor.update(cx, |state, cx| {
                        state.create_overview_ruler_decorations_collection(Vec::new(), cx)
                    });
                    if let Some(doc) = self.docs.get_mut(self.active) {
                        doc.find_marks = Some(marks.clone());
                        doc.find_ruler = Some(ruler.clone());
                    }
                    (marks, ruler)
                }
            }
        };
        marks_handle.set(marks, cx);
        ruler_handle.set(ruler, cx);
    }

    /// 查找面板打开时接管几个组合键；字符输入交给查找框自己的输入管线。
    fn find_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &event.keystroke;
        let key = keystroke.key.as_str();
        let control = keystroke.modifiers.control;
        if control && key == "enter" {
            if keystroke.modifiers.shift {
                self.replace_every(window, cx);
            } else {
                self.replace_one(window, cx);
            }
            return true;
        }
        if control && key == "e" && self.find.replace_visible {
            self.focus_find_field(true, window, cx);
            return true;
        }
        if key == "escape" {
            self.close_find(window, cx);
            return true;
        }
        if key == "enter" || key == "tab" {
            // Input 已经把回车吞掉了的话这里不会触发，页面上还有按钮兜底。
            return false;
        }
        false
    }

    fn find_step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        self.find_nav(forward, cx);
    }

    /// 输入框里按回车时的跳转：不抢焦点，键盘可以连续敲。
    fn find_nav(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(range) = self.find.step(forward) else {
            cx.notify();
            return;
        };
        if let Some(editor) = self.docs.get(self.active).and_then(|d| d.editor.clone()) {
            editor.update(cx, |state, cx| state.set_selected_range(range, cx));
        }
        // 当前命中换了位置，色块和标尺刻度要跟着换。
        self.sync_find_marks(cx);
        cx.notify();
    }

    fn jump_to(
        &mut self,
        range: std::ops::Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        let Some(editor) = doc.editor.clone() else {
            return;
        };
        editor.update(cx, |state, cx| {
            state.set_selected_range(range, cx);
        });
        let handle = editor.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn replace_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hay) = self.active_text() else {
            return;
        };
        let Some(next) = self.find.replace_current(&hay) else {
            self.notify_message("没有可替换的匹配".to_string(), cx);
            return;
        };
        self.apply_text(next, "已替换 1 处".to_string(), window, cx);
    }

    fn replace_every(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hay) = self.active_text() else {
            return;
        };
        let Some((next, count)) = self.find.replace_all(&hay) else {
            self.notify_message("没有可替换的匹配".to_string(), cx);
            return;
        };
        self.apply_text(next, format!("已替换 {count} 处"), window, cx);
    }

    /// 把替换结果写回编辑器：替换期间编辑器是只读的，先临时解开。
    fn apply_text(
        &mut self,
        next: String,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = {
            let Some(doc) = self.docs.get_mut(self.active) else {
                return;
            };
            doc.dirty = true;
            doc.text = next.clone().into();
            doc.editor.clone()
        };
        if let Some(editor) = editor {
            let payload = next.clone();
            editor.update(cx, |state, cx| {
                state.set_readonly(false, cx);
                state.set_value(payload, window, cx);
                // 查找面板还开着：替换完继续保持只读，避免按键漏进文档。
                state.set_readonly(true, cx);
            });
        }
        self.rebuild_outline(cx);
        let hay = self.active_text().unwrap_or_default();
        self.find.refresh(&hay);
        self.sync_find_marks(cx);
        if let Some(doc) = self.docs.get_mut(self.active) {
            doc.chars = doc.text.chars().count();
            doc.lines = doc.text.lines().count().max(1);
        }
        self.notify_message(message, cx);
        cx.notify();
    }

    // ---------------------------------------------------------------- 其他

    /// 一键格式化当前文档：把压缩成一行的 JSON / JSONC 重新排版。
    fn format_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        if doc.kind == DocKind::Image || doc.kind == DocKind::Pdf {
            self.notify_message("当前文档不是文本，无法格式化".to_string(), cx);
            return;
        }
        if doc.read_only {
            self.notify_message("只读文件不能格式化".to_string(), cx);
            return;
        }
        let Some(editor) = doc.editor.clone() else {
            return;
        };
        let lang = doc.lang.clone();
        let source = editor.read(cx).value().to_string();
        // 没有扩展名（例如 `...通用版json`）或语言识别失败时，按内容嗅探一次 JSON。
        let sniffed_json = {
            let trimmed = source.trim_start_matches('\u{feff}').trim_start();
            trimmed.starts_with('{') || trimmed.starts_with('[')
        };
        if !fmt::supports(&lang) && !sniffed_json {
            self.notify_message(
                "「格式化」目前支持 JSON / JSONC 文件".to_string(),
                cx,
            );
            return;
        }
        match fmt::format_json(&source, self.settings.tab_size) {
            Ok(next) if next == source => {
                self.notify_message("已经是格式化后的排版".to_string(), cx);
            }
            Ok(next) => {
                let lines = next.lines().count();
                self.apply_text(next, format!("已格式化：{lines} 行"), window, cx);
                self.sync_readonly_mode(cx);
            }
            Err(error) => self.notify_message(format!("格式化失败：{error}"), cx),
        }
    }

    fn sync_session(&mut self) {
        self.session.open = self.docs.iter().filter_map(|d| d.path.clone()).collect();
        self.session.active = self.active.min(self.session.open.len().saturating_sub(1));
        self.session.prune_missing();
    }

    /// 把窗口从最小化/后台捞回前台，让 render 里的 drain_pending 有机会跑。
    ///
    /// 只靠 render 里的 drain_pending 不够：窗口最小化时 gpui 不再出帧，队列会一直躺着，
    /// 用户就会觉得"按了快捷键/双击文件没反应"。
    ///
    /// 这里刻意不碰 GPUI：`tick` 是在 `this.update(cx, ...)` 内部跑的，App 已被可变借用，
    /// 此时再 `window.activate_window()`（内部走 `handle.update`）就是二次可变借用，
    /// gpui 的 RefCell 会 panic；而这条 panic 落在 WndProc 回调里，进程直接 abort。
    /// 所以只对 HWND 做系统级的前台操作。
    fn wake_window(&mut self, cx: &mut Context<Self>) {
        crate::wake::bring_to_front_async(self.hwnd);
        let _ = cx;
    }

    fn drain_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pending = std::mem::take(&mut self.pending_open);
        if pending.is_empty() {
            return;
        }
        for path in pending {
            self.open_path(&path, window, cx);
        }
        // 热键/单实例转发过来的打开请求，把窗口带到前台，否则用户看不到结果。
        self.wake_window(cx);
    }

    fn window_title(&self) -> String {
        match self.docs.get(self.active) {
            Some(doc) => {
                let dot = if doc.dirty { "● " } else { "" };
                format!("{dot}{} — RustOpen", doc.title)
            }
            None => "RustOpen".to_string(),
        }
    }

    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.show_settings = true;
        cx.notify();
    }

    /// 让设置面板进入「按组合键」状态，下一次按键被当成热键。
    fn begin_hotkey_capture(&mut self, cx: &mut Context<Self>) {
        self.capturing_hotkey = true;
        self.notify_message(
            "请按下组合键（至少含 ctrl / alt / win，Esc 取消）".to_string(),
            cx,
        );
    }

    fn capture_hotkey(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        let key = stroke.key.to_ascii_lowercase();
        if key == "escape" && !stroke.modifiers.control && !stroke.modifiers.alt {
            self.capturing_hotkey = false;
            self.notify_message("已取消热键设置".to_string(), cx);
            return;
        }
        // 只按修饰键本身时继续等待真正的按键。
        if matches!(
            key.as_str(),
            "control" | "ctrl" | "alt" | "shift" | "win" | "super" | "meta"
        ) {
            return;
        }
        let mut mods = 0u32;
        if stroke.modifiers.control {
            mods |= crate::hotkey::MOD_CONTROL;
        }
        if stroke.modifiers.alt {
            mods |= crate::hotkey::MOD_ALT;
        }
        if stroke.modifiers.shift {
            mods |= crate::hotkey::MOD_SHIFT;
        }
        if stroke.modifiers.platform {
            mods |= crate::hotkey::MOD_WIN;
        }
        let spec = crate::hotkey::format(mods, &key);
        if !crate::hotkey::is_valid(&spec) {
            self.notify_message(
                "热键需要 ctrl / alt / win 中至少一个，请重按".to_string(),
                cx,
            );
            return;
        }
        self.capturing_hotkey = false;
        self.settings.hotkey = spec.clone();
        self.register_hotkey(&spec, cx);
    }

    /// 注销旧热键并按新设置注册；失败时把原因写进消息条。
    fn register_hotkey(&mut self, spec: &str, cx: &mut Context<Self>) {
        self.hotkey = None; // Drop 时向热键线程投递 WM_QUIT
        if spec.is_empty() {
            let _ = self.settings.save();
            self.notify_message("已关闭全局热键".to_string(), cx);
            return;
        }
        match GlobalHotkey::start(spec, self.hotkey_tx.clone()) {
            Ok(handle) => {
                self.hotkey = Some(handle);
                self.notify_message(format!("全局热键已生效：{spec}"), cx);
            }
            Err(err) => {
                self.settings.hotkey.clear();
                self.notify_message(format!("热键注册失败：{err}"), cx);
            }
        }
        let _ = self.settings.save();
        cx.notify();
    }

    fn handle_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let control = event.keystroke.modifiers.control;
        let shift = event.keystroke.modifiers.shift;
        let key = event.keystroke.key.as_str();
        if self.capturing_hotkey {
            self.capture_hotkey(event, cx);
            return;
        }
        if self.menu.is_some() && key == "escape" {
            self.menu = None;
            cx.notify();
            return;
        }
        if self.find.open && self.find_key(event, window, cx) {
            return;
        }
        // 设置窗口打开时：Ctrl+1..6 直达分页，↑/↓ 顺序切换，Tab 不再逃到编辑器。
        if self.show_settings {
            let here = SettingsPage::ALL
                .iter()
                .position(|page| *page == self.settings_page)
                .unwrap_or(0);
            let total = SettingsPage::ALL.len();
            let target = match key {
                "1" | "2" | "3" | "4" | "5" | "6" | "7" if control => {
                    SettingsPage::ALL.get((key.as_bytes()[0] - b'1') as usize).copied()
                }
                "up" => Some(SettingsPage::ALL[(here + total - 1) % total]),
                "down" => Some(SettingsPage::ALL[(here + 1) % total]),
                _ => None,
            };
            if let Some(page) = target {
                self.settings_page = page;
                cx.notify();
                return;
            }
        }
        // Shift+Alt+F：一键格式化（JSON / JSONC）。
        if shift && event.keystroke.modifiers.alt && key == "f" {
            self.format_active(window, cx);
            return;
        }
        match (control, shift, key) {
            (true, false, "s") => self.save_active(window, cx),
            (true, true, "f") => self.format_active(window, cx),
            (true, true, "s") => {
                let index = self.active;
                self.save_as(index, window, cx);
            }
            (true, false, "o") => self.choose_open(cx),
            (true, true, "d" | "D") => self.take_default_apps(false, cx),
            (true, false, "n") => self.new_blank(window, cx),
            (true, false, "w") => {
                let index = self.active;
                self.request_close_tab(index, cx);
            }
            (true, false, "f") => self.open_find(false, window, cx),
            (true, false, "h") => self.open_find(true, window, cx),
            (true, false, "r") => self.reload_active(window, cx),
            (true, false, "b") => {
                self.outline_open = !self.outline_open;
                self.settings.outline_open = self.outline_open;
                self.rebuild_outline(cx);
                let _ = self.settings.save();
                cx.notify();
            }
            (true, false, "p") => {
                self.preview_open = !self.preview_open;
                self.settings.preview_open = self.preview_open;
                let _ = self.settings.save();
                cx.notify();
            }
            (true, false, ",") => {
                self.show_settings = !self.show_settings;
                cx.notify();
            }
            (true, false, "q") => {
                // 菜单里一直写着 Ctrl+Q；这里补上对应分支，否则只有点菜单能退。
                // 窗口关闭按钮只最小化，所以这里必须先标记「真退出」。
                self.quitting = true;
                if self.request_close(window, cx) {
                    window.remove_window();
                }
            }
            (false, false, "escape") => {
                if self.pending_binary.is_some() {
                    self.pending_binary = None;
                    cx.notify();
                } else if self.encoding_menu {
                    self.encoding_menu = false;
                    cx.notify();
                } else if self.pending_close {
                    self.pending_close = false;
                    cx.notify();
                } else if self.show_settings {
                    self.show_settings = false;
                    cx.notify();
                } else if self.find.open {
                    self.close_find(window, cx);
                }
            }
            _ => {}
        }
    }

    fn rebuild_outline(&mut self, cx: &mut Context<Self>) {
        for doc in &mut self.docs {
            doc.outline = if self.outline_open {
                outline::outline_for(&doc.lang, &doc.text)
            } else {
                Vec::new()
            };
        }
        cx.notify();
    }

    // ---------------------------------------------------------------- 渲染

    fn action_button(
        entity: &Entity<Self>,
        id: &'static str,
        label: &'static str,
        handler: fn(&mut Self, &mut Window, &mut Context<Self>),
    ) -> Button {
        // id 必须跨帧稳定：gpui 用 ElementId 配对 mouse down/up，
        // 每帧换 id 会让“按下”和“抬起”落在两个元素上，on_click 永远不触发。
        // 唯一性交给调用方（同名按钮要各给一个 id，例如查找面板的两个「替换」）。
        let entity = entity.clone();
        Button::new(id)
            .label(label)
            .small()
            // 工具栏不要一堆带边框的小方块：透明底 + hover 时才浮出底色，
            // 视觉上只剩文字，工具栏因此安静下来。
            .ghost()
            .on_click(move |_, window, cx| {
                entity.update(cx, |app, cx| handler(app, window, cx));
            })
    }

    /// 工具栏分组之间的 1px 细线，比留白更能说明「这些按钮是一组」。
    /// 图片 / PDF：按可视区宽度拟合，并回到左上角。
    fn zoom_fit(&mut self) {
        let (vw, _) = self.viewport();
        if let Some(doc) = self.docs.get_mut(self.active) {
            let page_w = match doc.kind {
                DocKind::Image => doc.image_size.map(|(w, _)| w as f32),
                DocKind::Pdf => doc
                    .pdf_pages
                    .iter()
                    .map(|(_, w, _)| *w as f32)
                    .fold(None, |acc: Option<f32>, w| Some(acc.map_or(w, |a| a.max(w)))),
                _ => None,
            };
            if let Some(w) = page_w.filter(|w| *w > 0.0) {
                let fit = ((vw - 48.0) / w).clamp(0.1, 8.0);
                doc.zoom = if doc.kind == DocKind::Pdf {
                    (fit / 0.55).clamp(0.1, 8.0)
                } else {
                    fit
                };
                doc.scroll_x = 0.0;
                doc.scroll_y = 0.0;
            }
        }
    }

    /// Notepad 式菜单栏：一级菜单 + 下拉项，右侧只留两个图标快捷键。
    fn menu_bar(&mut self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let open = self.menu;
        let mut bar = div()
            .flex()
            .items_center()
            .h(px(32.0))
            .px_2()
            .gap_1()
            .bg(theme.colors.title_bar)
            .border_b_1()
            .border_color(theme.colors.border);

        for (menu, label) in [
            (Menu::File, "文件"),
            (Menu::Edit, "编辑"),
            (Menu::View, "视图"),
        ] {
            let is_open = open == Some(menu);
            bar = bar.child(
                div()
                    .id(label)
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .cursor_pointer()
                    .when(is_open, |el| {
                        el.bg(theme.colors.secondary)
                            .text_color(theme.colors.accent)
                    })
                    .when(!is_open, |el| {
                        el.hover(|style| style.bg(theme.colors.list_hover))
                    })
                    .on_click({
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity.update(cx, |app, cx| {
                                app.menu = if app.menu == Some(menu) {
                                    None
                                } else {
                                    Some(menu)
                                };
                                cx.notify();
                            });
                        }
                    })
                    .child(label),
            );
        }

        bar.child(div().flex_1())
            .child(Self::icon_button(
                &theme,
                entity,
                "quick-find",
                IconName::Search,
                |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    app.open_find(false, window, cx)
                },
            ))
            .child(Self::icon_button(
                &theme,
                entity,
                "quick-settings",
                IconName::Settings,
                |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    app.show_settings = !app.show_settings;
                    cx.notify();
                },
            ))
            .into_any_element()
    }

    /// 菜单栏展开后的下拉面板。挂在根节点最后，才能盖住正文。
    fn menu_overlay(&mut self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(menu) = self.menu else {
            return div().into_any_element();
        };
        let kind = self.docs.get(self.active).map(|d| d.kind);
        let text_doc = matches!(kind, Some(DocKind::Code) | Some(DocKind::Markdown));
        let image_active = kind == Some(DocKind::Image);
        let pdf_active = kind == Some(DocKind::Pdf);
        let markdown = kind == Some(DocKind::Markdown);
        let stale = self.docs.get(self.active).is_some_and(|d| d.stale);

        let mut items: Vec<AnyElement> = Vec::new();
        let left = match menu {
            Menu::File => {
                items.push(Self::menu_item(
                    &theme,
                    entity,
                    "menu-new",
                    IconName::FilePlus,
                    "新建",
                    "Ctrl+N",
                    |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        app.new_blank(window, cx)
                    },
                ));
                items.push(Self::menu_item(
                    &theme,
                    entity,
                    "menu-open",
                    IconName::FolderOpen,
                    "打开文件…",
                    "Ctrl+O",
                    |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| app.choose_open(cx),
                ));
                items.push(Self::menu_item(
                    &theme,
                    entity,
                    "menu-open-folder",
                    IconName::FolderPlus,
                    "打开文件夹…",
                    "",
                    |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| app.choose_folder(cx),
                ));
                items.push(Self::menu_sep(&theme));
                items.push(Self::menu_item(
                    &theme,
                    entity,
                    "menu-save",
                    IconName::Save,
                    "保存",
                    "Ctrl+S",
                    |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        app.save_active(window, cx)
                    },
                ));
                items.push(Self::menu_item(
                    &theme,
                    entity,
                    "menu-save-as",
                    IconName::SaveAll,
                    "另存为…",
                    "Ctrl+Shift+S",
                    |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        let index = app.active;
                        app.save_as(index, window, cx);
                    },
                ));
                items.push(Self::menu_sep(&theme));
                items.push(Self::menu_item(
                    &theme,
                    entity,
                    "menu-close-tab",
                    IconName::X,
                    "关闭标签",
                    "Ctrl+W",
                    |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                        app.request_close_tab(app.active, cx)
                    },
                ));
                items.push(Self::menu_item(
                    &theme,
                    entity,
                    "menu-quit",
                    IconName::LogOut,
                    "退出",
                    "Ctrl+Q",
                    |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        app.quitting = true;
                        let _ = app.request_close(window, cx);
                        cx.notify();
                    },
                ));
                // 最近打开：`session.recent` 一直存着 12 条，之前只有启动时才会
                // 被读取，菜单里没有入口。已经开着的文件不再重复列出来 —— 右侧
                // 标签栏已经有一份，重复只会让菜单变长。
                let recent = self.recent_menu_items();
                if !recent.is_empty() {
                    items.push(Self::menu_sep(&theme));
                    items.push(
                        div()
                            .px_3()
                            .py_1()
                            .text_size(px(11.0))
                            .text_color(theme.colors.muted_foreground)
                            .child("最近打开")
                            .into_any_element(),
                    );
                    for (slot, target) in recent.into_iter().enumerate() {
                        let name = target
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| target.display().to_string());
                        let hint = target
                            .parent()
                            .map(|p| truncate_path(&p.display().to_string(), 44))
                            .unwrap_or_default();
                        items.push(Self::menu_item_owned(
                            &theme,
                            entity,
                            format!("menu-recent-{slot}"),
                            IconName::File,
                            name,
                            hint,
                            move |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                                app.open_path(&target, window, cx);
                            },
                        ));
                    }
                }
                8.0
            }
            Menu::Edit => {
                items.push(Self::menu_item(
                    &theme,
                    entity,
                    "menu-find",
                    IconName::Search,
                    "查找",
                    "Ctrl+F",
                    |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        app.open_find(false, window, cx)
                    },
                ));
                items.push(Self::menu_item(
                    &theme,
                    entity,
                    "menu-replace",
                    IconName::ReplaceAll,
                    "替换",
                    "Ctrl+H",
                    |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        app.open_find(true, window, cx)
                    },
                ));
                if text_doc {
                    items.push(Self::menu_sep(&theme));
                    items.push(Self::menu_item(
                        &theme,
                        entity,
                        "menu-fold",
                        IconName::FoldVertical,
                        "折叠全部",
                        "",
                        |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                            if let Some(editor) =
                                app.docs.get(app.active).and_then(|d| d.editor.clone())
                            {
                                editor.update(cx, |state, cx| state.fold_all(cx));
                            }
                        },
                    ));
                    items.push(Self::menu_item(
                        &theme,
                        entity,
                        "menu-unfold",
                        IconName::UnfoldVertical,
                        "展开全部",
                        "",
                        |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                            if let Some(editor) =
                                app.docs.get(app.active).and_then(|d| d.editor.clone())
                            {
                                editor.update(cx, |state, cx| state.unfold_all(cx));
                            }
                        },
                    ));
                }
                if text_doc && !image_active && !pdf_active {
                    items.push(Self::menu_item(
                        &theme,
                        entity,
                        "menu-format",
                        IconName::Sparkles,
                        "格式化",
                        "Ctrl+Shift+F",
                        |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                            app.format_active(window, cx)
                        },
                    ));
                }
                52.0
            }
            Menu::View => {
                if markdown {
                    let preview_label = if self.preview_open {
                        "隐藏 Markdown 预览"
                    } else {
                        "Markdown 预览"
                    };
                    items.push(Self::menu_item(
                        &theme,
                        entity,
                        "menu-preview",
                        IconName::PanelRight,
                        preview_label,
                        "Ctrl+P",
                        |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                            app.preview_open = !app.preview_open;
                            app.settings.preview_open = app.preview_open;
                            let _ = app.settings.save();
                            cx.notify();
                        },
                    ));
                }
                let outline_label = if self.outline_open {
                    "收起大纲"
                } else {
                    "显示大纲"
                };
                items.push(Self::menu_item(
                    &theme,
                    entity,
                    "menu-outline",
                    IconName::ListTree,
                    outline_label,
                    "Ctrl+B",
                    |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                        app.outline_open = !app.outline_open;
                        app.settings.outline_open = app.outline_open;
                        let _ = app.settings.save();
                        app.rebuild_outline(cx);
                    },
                ));
                if self.folder.is_some() {
                    items.push(Self::menu_item(
                        &theme,
                        entity,
                        "menu-close-folder",
                        IconName::PanelRightClose,
                        "关闭目录树",
                        "",
                        |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| app.close_folder(cx),
                    ));
                }
                if image_active || pdf_active {
                    items.push(Self::menu_sep(&theme));
                    items.push(Self::menu_item(
                        &theme,
                        entity,
                        "menu-zoom-in",
                        IconName::ZoomIn,
                        "放大",
                        "Ctrl+滚轮",
                        |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                            if let Some(doc) = app.docs.get_mut(app.active) {
                                doc.zoom = (doc.zoom + 0.25).min(8.0);
                            }
                            cx.notify();
                        },
                    ));
                    items.push(Self::menu_item(
                        &theme,
                        entity,
                        "menu-zoom-out",
                        IconName::ZoomOut,
                        "缩小",
                        "Ctrl+滚轮",
                        |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                            if let Some(doc) = app.docs.get_mut(app.active) {
                                doc.zoom = (doc.zoom - 0.25).max(0.1);
                            }
                            cx.notify();
                        },
                    ));
                    items.push(Self::menu_item(
                        &theme,
                        entity,
                        "menu-zoom-fit",
                        IconName::Maximize,
                        "适应宽度",
                        "",
                        |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                            app.zoom_fit();
                            cx.notify();
                        },
                    ));
                }
                if stale {
                    items.push(Self::menu_item(
                        &theme,
                        entity,
                        "menu-reload",
                        IconName::RefreshCw,
                        "重新载入",
                        "",
                        |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                            app.reload_active(window, cx)
                        },
                    ));
                }
                items.push(Self::menu_sep(&theme));
                items.push(Self::menu_item(
                    &theme,
                    entity,
                    "menu-settings",
                    IconName::Settings,
                    "设置…",
                    "Ctrl+,",
                    |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                        app.open_settings(cx)
                    },
                ));
                96.0
            }
        };

        div()
            .absolute()
            .top(px(31.0))
            .left(px(left))
            .w(px(248.0))
            .p_1()
            .rounded_md()
            .bg(theme.colors.popover)
            .border_1()
            .border_color(theme.colors.border)
            .children(items)
            .into_any_element()
    }

    fn menu_sep(theme: &Theme) -> AnyElement {
        div()
            .h(px(1.0))
            .my_1()
            .bg(theme.colors.border)
            .into_any_element()
    }

    fn menu_item<H>(
        theme: &Theme,
        entity: &Entity<Self>,
        id: &'static str,
        icon: IconName,
        label: &'static str,
        shortcut: &'static str,
        handler: H,
    ) -> AnyElement
    where
        H: Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    {
        let entity = entity.clone();
        div()
            .id(id)
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .text_sm()
            .text_color(theme.colors.foreground)
            .hover(|style| style.bg(theme.colors.list_hover))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                crate::logging::info(&format!("菜单点击：{id}"));
                entity.update(cx, |app, cx| {
                    app.menu = None;
                    handler(app, window, cx);
                    cx.notify();
                });
            })
            .child(
                div()
                    .w(px(18.0))
                    .flex()
                    .items_center()
                    .child(
                        Icon::new(icon)
                            .with_size(Size::Small)
                            .text_color(theme.colors.foreground.opacity(0.62)),
                    ),
            )
            .child(div().flex_1().child(label))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(theme.colors.muted_foreground)
                    .child(shortcut),
            )
            .into_any_element()
    }

    /// `menu_item` 的运行时文本版：最近打开的路径、文件名都是运行时才知道的，
    /// 塞不进 `&'static str`。
    fn menu_item_owned<H>(
        theme: &Theme,
        entity: &Entity<Self>,
        id: String,
        icon: IconName,
        label: String,
        shortcut: String,
        handler: H,
    ) -> AnyElement
    where
        H: Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    {
        let entity = entity.clone();
        div()
            .id(id.clone())
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .text_sm()
            .text_color(theme.colors.foreground)
            .hover(|style| style.bg(theme.colors.list_hover))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                crate::logging::info(&format!("菜单点击：{id}"));
                entity.update(cx, |app, cx| {
                    app.menu = None;
                    handler(app, window, cx);
                    cx.notify();
                });
            })
            .child(
                div()
                    .w(px(18.0))
                    .flex()
                    .items_center()
                    .child(
                        Icon::new(icon)
                            .with_size(Size::Small)
                            .text_color(theme.colors.foreground.opacity(0.62)),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(label),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(theme.colors.muted_foreground)
                    .whitespace_nowrap()
                    .child(shortcut),
            )
            .into_any_element()
    }

    /// 「最近打开」里可以列出来的文件：跳过已经不存在的路径，以及已经开着的
    /// 标签（右侧标签栏已经有一份）。
    fn recent_menu_items(&self) -> Vec<PathBuf> {
        const MENU_LIMIT: usize = 8;
        let open: Vec<String> = self
            .docs
            .iter()
            .filter(|doc| !doc.key.is_empty())
            .map(|doc| doc.key.clone())
            .collect();
        self.session
            .recent
            .iter()
            .filter(|path| path.is_file())
            .filter(|path| !open.contains(&Self::canonical_key(path)))
            .take(MENU_LIMIT)
            .cloned()
            .collect()
    }

    fn icon_button<H>(
        theme: &Theme,
        entity: &Entity<Self>,
        id: &'static str,
        icon: IconName,
        handler: H,
    ) -> AnyElement
    where
        H: Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    {
        let entity = entity.clone();
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .w(px(26.0))
            .h(px(24.0))
            .rounded_md()
            .cursor_pointer()
            .hover(|style| style.bg(theme.colors.list_hover))
            .on_click(move |_, window, cx| {
                entity.update(cx, |app, cx| {
                    handler(app, window, cx);
                    cx.notify();
                });
            })
            .child(
                Icon::new(icon)
                    .with_size(Size::Small)
                    .text_color(theme.colors.foreground.opacity(0.62)),
            )
            .into_any_element()
    }

    fn tabs(&mut self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let accent = theme.colors.accent;
        let tabs = self
            .docs
            .iter()
            .enumerate()
            .map(|(index, doc)| {
                let active = index == self.active;
                let close_entity = entity.clone();
                let middle_entity = entity.clone();
                let pick_entity = entity.clone();
                let label = doc.display_name();
                div()
                    .id(("tab", index))
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(34.0))
                    .px_3()
                    .flex_shrink_0()
                    .cursor_pointer()
                    // 2px 顶部指示条：活动标签唯一的强调，不加边框。
                    .border_t_2()
                    .border_color(if active {
                        accent
                    } else {
                        theme.colors.tab
                    })
                    .when(active, |el| {
                        el.bg(theme.colors.tab_active)
                            .text_color(theme.colors.tab_active_foreground)
                    })
                    .when(!active, |el| {
                        el.bg(theme.colors.tab)
                            .text_color(theme.colors.tab_foreground)
                    })
                    .hover(|style| style.bg(theme.colors.list_hover))
                    .on_click(move |_, _, cx| {
                        pick_entity.update(cx, |app, cx| {
                            app.active = index;
                            app.sync_readonly_mode(cx);
                            // 命中列表属于上一份文档，换标签要按新文档重算。
                            if app.find.open {
                                app.refresh_find(cx);
                            }
                            app.sync_session();
                            cx.notify();
                        });
                    })
                    .on_mouse_down(MouseButton::Middle, move |_, _, cx| {
                        middle_entity.update(cx, |app, cx| app.request_close_tab(index, cx));
                    })
                    .child(div().text_sm().child(label))
                    .child(
                        div()
                            .id(("tab-close", index))
                            .w(px(18.0))
                            .h(px(18.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .text_size(px(12.0))
                            .text_color(theme.colors.muted_foreground)
                            .cursor_pointer()
                            .hover(|style| {
                                style
                                    .bg(theme.colors.list_active)
                                    .text_color(theme.colors.foreground)
                            })
                            .on_click(move |_, _, cx| {
                                close_entity.update(cx, |app, cx| app.request_close_tab(index, cx));
                            })
                            .child("×"),
                    )
            })
            .collect::<Vec<_>>();

        div()
            .flex()
            .items_end()
            .h(px(34.0))
            .bg(theme.colors.tab_bar)
            .border_b_1()
            .border_color(theme.colors.border)
            .overflow_x_scrollbar()
            .children(tabs)
            .into_any_element()
    }

    fn find_panel(&mut self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let status = if self.find.status.is_empty() {
            String::new()
        } else {
            self.find.status.clone()
        };
        let location = self
            .find
            .current_range()
            .and_then(|range| self.docs.get(self.active).map(|d| (d, range)))
            .map(|(doc, range)| {
                let (line, col) = outline::line_col_at(&doc.text, range.start);
                format!("第 {line} 行 {col} 列")
            })
            .unwrap_or_default();
        let status = if location.is_empty() {
            status
        } else {
            format!("{status} · {location}")
        };
        let case = self.find.case_sensitive;
        let word = self.find.whole_word;
        let replace_visible = self.find.replace_visible;
        let query_input = self.find_query_input.clone();
        let replace_input = self.find_replace_input.clone();

        let mut panel = div()
            .flex()
            .flex_col()
            .gap_1()
            .mx_3()
            .my_2()
            .px_3()
            .py_2()
            .rounded_md()
            .bg(theme.colors.popover)
            .border_1()
            .border_color(theme.colors.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child("查找"),
                    )
                    .child(
                        div()
                            .w(px(240.0))
                            .h(px(26.0))
                            .px_2()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .border_1()
                            .border_color(theme.colors.border)
                            .rounded_md()
                            .overflow_hidden()
                            .child(
                                Editor::new(&query_input)
                                    .with_size(Size::XSmall)
                                    .h(px(26.0)),
                            ),
                    )
                    .child(
                        div()
                            .w(px(120.0))
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child(status),
                    )
                    // 计数靠左跟着输入框，按钮压到最右边，中间留白。
                    .child(div().flex_1())
                    .child(
                        Self::action_button(entity, "find-case", "Aa", |app, _, cx| {
                            app.find.case_sensitive = !app.find.case_sensitive;
                            app.refresh_find(cx);
                        })
                        .when(case, |b| b.primary()),
                    )
                    .child(
                        Self::action_button(entity, "find-word", "全词", |app, _, cx| {
                            app.find.whole_word = !app.find.whole_word;
                            app.refresh_find(cx);
                        })
                        .when(word, |b| b.primary()),
                    )
                    .child(Self::action_button(
                        entity,
                        "find-prev",
                        "上一个",
                        |app, window, cx| {
                            app.find_step(false, window, cx);
                        },
                    ))
                    .child(Self::action_button(
                        entity,
                        "find-next",
                        "下一个",
                        |app, window, cx| {
                            app.find_step(true, window, cx);
                        },
                    ))
                    .child(Self::action_button(
                        entity,
                        "find-replace-mode",
                        "替换",
                        |app, window, cx| {
                            app.find.replace_visible = !app.find.replace_visible;
                            let _ = window;
                            cx.notify();
                        },
                    ))
                    .child(Self::action_button(
                        entity,
                        "find-close",
                        "关闭",
                        |app, window, cx| {
                            app.close_find(window, cx);
                        },
                    )),
            );

        if replace_visible {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child("替换"),
                    )
                    .child(
                        div()
                            .w(px(240.0))
                            .h(px(26.0))
                            .px_2()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .border_1()
                            .border_color(theme.colors.border)
                            .rounded_md()
                            .overflow_hidden()
                            .child(
                                Editor::new(&replace_input)
                                    .with_size(Size::XSmall)
                                    .h(px(26.0)),
                            ),
                    )
                    .child(Self::action_button(
                        entity,
                        "find-replace-one",
                        "替换",
                        |app, window, cx| {
                            app.replace_one(window, cx);
                        },
                    ))
                    .child(Self::action_button(
                        entity,
                        "find-replace-all",
                        "全部替换",
                        |app, window, cx| {
                            app.replace_every(window, cx);
                        },
                    )),
            );
        }

        panel.into_any_element()
    }

    fn outline_panel(&mut self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let items = self
            .docs
            .get(self.active)
            .map(|d| d.outline.clone())
            .unwrap_or_default();
        let text = self
            .docs
            .get(self.active)
            .map(|d| d.text.to_string())
            .unwrap_or_default();

        let rows = items.into_iter().enumerate().map(|(ix, item)| {
            let entity = entity.clone();
            let offset = outline::offset_of_line(&text, item.line).unwrap_or(0);
            let end = (offset + item.title.len()).min(text.len());
            let indent = px(8.0 + item.depth as f32 * 12.0);
            div()
                .id(("outline", ix))
                .h(px(24.0))
                .pl(indent)
                .pr_2()
                .flex()
                .items_center()
                .text_sm()
                .cursor_pointer()
                .hover(|style| style.bg(theme.colors.list_hover))
                .on_click(move |_, window, cx| {
                    let range = offset..end.max(offset);
                    entity.update(cx, |app, cx| {
                        app.jump_to(range, window, cx);
                    });
                })
                .child(item.title)
        });

        div()
            .w(px(220.0))
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.background)
            .overflow_y_scrollbar()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .text_color(theme.colors.muted_foreground)
                    .child("大纲"),
            )
            .children(rows)
            .into_any_element()
    }

    fn viewport(&self) -> (f32, f32) {
        (self.viewport_w.max(160.0), self.viewport_h.max(160.0))
    }

    /// 图片 / PDF 视图共用：滚轮滚动（Ctrl 时缩放）。
    fn scroll_active(&mut self, dx: f32, dy: f32) {
        let (vw, vh) = self.viewport();
        if let Some(doc) = self.docs.get_mut(self.active) {
            let (cw, ch) = doc.content_size();
            doc.scroll_x = (doc.scroll_x - dx).clamp(0.0, (cw - vw).max(0.0));
            doc.scroll_y = (doc.scroll_y - dy).clamp(0.0, (ch - vh).max(0.0));
        }
    }

    fn zoom_active(&mut self, dy: f32, cx: &mut Context<Self>) {
        let steps = if dy > 0.0 {
            -0.1
        } else if dy < 0.0 {
            0.1
        } else {
            0.0
        };
        if let Some(doc) = self.docs.get_mut(self.active) {
            doc.zoom = (doc.zoom + steps).clamp(0.1, 8.0);
        }
        cx.notify();
    }

    fn image_view(&self, entity: &Entity<Self>, cx: &mut Context<Self>, doc: &Doc) -> AnyElement {
        let theme = cx.theme().clone();
        let backdrop = self.settings.image_backdrop;
        let (w, h) = doc.image_size.unwrap_or((960, 640));
        let zoom = doc.zoom.clamp(0.1, 8.0);
        let width = (w as f32 * zoom).max(32.0);
        let height = (h as f32 * zoom).max(32.0);
        let path = doc.path.clone().unwrap_or_default();

        let (vw, vh) = self.viewport();
        let content_w = (width + 48.0).max(vw);
        let content_h = (height + 48.0).max(vh);
        let max_x = (content_w - vw).max(0.0);
        let max_y = (content_h - vh).max(0.0);
        let sx = doc.scroll_x.clamp(0.0, max_x);
        let sy = doc.scroll_y.clamp(0.0, max_y);

        let content = div()
            .absolute()
            .left(px(-sx))
            .top(px(-sy))
            .w(px(content_w))
            .h(px(content_h))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(
                img(path)
                    .w(px(width))
                    .h(px(height))
                    .object_fit(ObjectFit::Contain),
            );

        let thumb = if max_y > 1.0 {
            let track = (vh - 12.0).max(24.0);
            let thumb_h = (track * vh / content_h).clamp(24.0, track);
            let top = 6.0 + (track - thumb_h) * (sy / max_y).clamp(0.0, 1.0);
            Some(
                div()
                    .absolute()
                    .right(px(3.0))
                    .top(px(top))
                    .w(px(6.0))
                    .h(px(thumb_h))
                    .rounded_full()
                    .bg(theme.colors.border)
                    .into_any_element(),
            )
        } else {
            None
        };

        let mut stage = div()
            .id("image-stage")
            .relative()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .on_scroll({
                let entity = entity.clone();
                move |ev: &ScrollEvent, _window, cx| {
                    let (dx, dy) = wheel_delta(ev);
                    entity.update(cx, |app, cx| {
                        if ev.modifiers.control {
                            app.zoom_active(dy, cx);
                        } else {
                            app.scroll_active(dx, dy);
                            cx.notify();
                        }
                    });
                }
            });

        stage = match backdrop {
            ImageBackdrop::Plain => stage.bg(theme.colors.background),
            ImageBackdrop::Dark => stage.bg(rgb(0x1B1D21)),
            ImageBackdrop::Checker => stage.child(checkerboard()),
        };

        stage.child(content).children(thumb).into_any_element()
    }

    /// PDF：把后台渲染好的页面纵向排开，复用图片的缩放比例。
    fn pdf_view(&self, cx: &mut Context<Self>, doc: &Doc) -> AnyElement {
        let theme = cx.theme().clone();
        let note = doc.pdf_note.clone();
        let pages = doc.pdf_pages.clone();
        let zoom = doc.zoom.clamp(0.1, 8.0);
        let scale = zoom * 0.55;

        let mut body = div()
            .flex()
            .flex_col()
            .items_center()
            .gap_5()
            .child(div().h(px(24.0)));

        if pages.is_empty() {
            body = body.child(
                div()
                    .py_10()
                    .text_sm()
                    .text_color(theme.colors.muted_foreground)
                    .child(if note.is_empty() {
                        "没有可显示的页面".to_string()
                    } else {
                        note.clone()
                    }),
            );
        } else {
            if !note.is_empty() {
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(theme.colors.muted_foreground)
                        .child(note.clone()),
                );
            }
            for (path, w, h) in pages {
                body = body.child(
                    div().flex().flex_col().items_center().gap_1().child(
                        img(path)
                            .w(px((w as f32 * scale).max(32.0)))
                            .h(px((h as f32 * scale).max(32.0)))
                            .object_fit(ObjectFit::Contain),
                    ),
                );
            }
        }

        let (vw, vh) = self.viewport();
        let (content_w, content_h) = doc.content_size();
        let content_w = content_w.max(vw);
        let content_h = content_h.max(vh);
        let max_y = (content_h - vh).max(0.0);
        let sy = doc.scroll_y.clamp(0.0, max_y);

        let thumb = if max_y > 1.0 {
            let track = (vh - 12.0).max(24.0);
            let thumb_h = (track * vh / content_h).clamp(24.0, track);
            let top = 6.0 + (track - thumb_h) * (sy / max_y).clamp(0.0, 1.0);
            Some(
                div()
                    .absolute()
                    .right(px(3.0))
                    .top(px(top))
                    .w(px(6.0))
                    .h(px(thumb_h))
                    .rounded_full()
                    .bg(theme.colors.border)
                    .into_any_element(),
            )
        } else {
            None
        };

        div()
            .id("pdf-stage")
            .relative()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .bg(theme.colors.secondary)
            .on_scroll({
                let entity = cx.entity();
                move |ev: &ScrollEvent, _window, cx| {
                    let (dx, dy) = wheel_delta(ev);
                    entity.update(cx, |app, cx| {
                        if ev.modifiers.control {
                            app.zoom_active(dy, cx);
                        } else {
                            app.scroll_active(dx, dy);
                            cx.notify();
                        }
                    });
                }
            })
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(-sy))
                    .w(px(content_w))
                    .h(px(content_h))
                    .child(body),
            )
            .children(thumb)
            .into_any_element()
    }

    // ---------------------------------------------------------------- 文件夹

    fn open_folder(&mut self, path: &Path, cx: &mut Context<Self>) {
        let tree = FolderTree::new(path);
        let count = tree.entries.len();
        let truncated = tree.truncated();
        self.folder = Some(tree);
        self.notify_message(
            if truncated {
                format!("已展开目录（前 {count} 项，已截断）")
            } else {
                format!("已展开目录（{count} 项），点左侧文件在右侧打开")
            },
            cx,
        );
    }

    fn close_folder(&mut self, cx: &mut Context<Self>) {
        self.folder = None;
        cx.notify();
    }

    fn toggle_folder_entry(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(folder) = &mut self.folder {
            folder.toggle(&path);
        }
        cx.notify();
    }

    /// 折叠状态下要跳过的子项。
    fn visible_folder_entries(&self) -> Vec<crate::folder::FolderEntry> {
        self.folder
            .as_ref()
            .map(|folder| folder.visible())
            .unwrap_or_default()
    }

    fn folder_panel(&self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(folder) = &self.folder else {
            return div().into_any_element();
        };
        let active_key = self
            .docs
            .get(self.active)
            .map(|d| d.key.clone())
            .unwrap_or_default();

        let mut rows = Vec::new();
        for entry in self.visible_folder_entries() {
            let is_active =
                !active_key.is_empty() && Self::canonical_key(&entry.path) == active_key;
            let collapsed = folder.collapsed.contains(&entry.path);
            let indent = px(8.0 + entry.depth as f32 * 12.0);
            let icon = if entry.dir {
                if collapsed {
                    "▸"
                } else {
                    "▾"
                }
            } else {
                "·"
            };
            let color = if is_active {
                theme.colors.accent
            } else if entry.dir {
                theme.colors.foreground
            } else {
                theme.colors.muted_foreground
            };

            let row = div()
                .id(format!("folder:{}", entry.path.to_string_lossy()))
                .flex()
                .items_center()
                .gap_1()
                .h(px(22.0))
                .pl(indent)
                .pr_2()
                .rounded_sm()
                .cursor_pointer()
                .text_xs()
                .text_color(color)
                .when(is_active, |el| el.bg(theme.colors.list_hover))
                .hover(|style| style.bg(theme.colors.list_hover))
                .child(div().w(px(10.0)).child(icon))
                .child(
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(entry.name.clone()),
                )
                .on_click({
                    let entity = entity.clone();
                    let path = entry.path.clone();
                    let is_dir = entry.dir;
                    move |_, window, cx| {
                        entity.update(cx, |app, cx| {
                            if is_dir {
                                app.toggle_folder_entry(path.clone(), cx);
                            } else {
                                app.open_path(&path, window, cx);
                            }
                        });
                    }
                });
            rows.push(row);
        }

        div()
            .w(px(280.0))
            .h_full()
            .min_h_0()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.background)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(theme.colors.border)
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child(folder.name.clone()),
                    )
                    .child(
                        div()
                            .id("folder-close")
                            .cursor_pointer()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .hover(|style| style.text_color(theme.colors.foreground))
                            .child("×")
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |app, cx| app.close_folder(cx));
                                }
                            }),
                    ),
            )
            .when(folder.entries.is_empty(), {
                let root = folder.root.display().to_string();
                move |el| {
                    el.child(
                        div()
                            .px_3()
                            .py_2()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child(format!("空目录：{root}")),
                    )
                }
            })
            .child(
                div()
                    .id("folder-tree")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .track_scroll(&self.folder_scroll)
                    .overflow_y_scrollbar()
                    .py_1()
                    .children(rows),
            )
            .into_any_element()
    }

    fn preview_view(&self, doc: &Doc, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let base = doc.path.as_deref().and_then(|p| p.parent());
        let body = crate::mdpaths::rewrite_image_paths(&doc.text, base);
        let width = self.settings.preview_width;
        div()
            .w(px(width))
            .h_full()
            .border_l_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.background)
            .overflow_y_scrollbar()
            .child(div().p_4().child(markdown(body)))
            .into_any_element()
    }

    fn status_bar(&self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let doc = self.docs.get(self.active);
        let path = match doc {
            Some(d) => match d.path.as_ref() {
                Some(p) => truncate_path(&p.display().to_string(), 70),
                None => d.title.clone(),
            },
            None => "空白".to_string(),
        };
        let (line, col) = doc
            .and_then(|d| d.editor.as_ref())
            .map(|editor| {
                let pos = editor.read(cx).cursor_position();
                (pos.line + 1, pos.character + 1)
            })
            .unwrap_or((0, 0));
        let lang = doc
            .map(|d| d.lang.clone())
            .unwrap_or_else(|| "text".to_string());
        let encoding = doc.map(|d| d.encoding.label()).unwrap_or("UTF-8");
        let eol = doc.map(|d| d.eol.label()).unwrap_or("LF");
        let size = doc
            .and_then(|d| d.path.as_ref())
            .map(|p| io::file_size(p))
            .map(io::human_size)
            .unwrap_or_else(|| format!("{} 字符", doc.map(|d| d.chars).unwrap_or(0)));

        let is_image = doc.is_some_and(|d| d.kind == DocKind::Image);
        let is_pdf = doc.is_some_and(|d| d.kind == DocKind::Pdf);
        let is_api = doc.is_some_and(|d| d.kind == DocKind::Api);
        let zoom = doc.map(|d| d.zoom).unwrap_or(1.0);
        let dims = doc
            .and_then(|d| d.image_size)
            .map(|(w, h)| format!("{w}×{h}"));
        let read_only = doc.is_some_and(|d| d.read_only);
        let dirty = doc.is_some_and(|d| d.dirty);

        let mut meta: Vec<String> = Vec::new();
        if is_image {
            meta.push(format!("{:.0}%", zoom * 100.0));
            if let Some(dims) = dims {
                meta.push(dims);
            }
            meta.push(size);
            meta.push("图片".to_string());
        } else if is_pdf {
            let pages = doc.map(|d| d.pdf_pages.len()).unwrap_or(0);
            let total = doc
                .and_then(|d| d.pdf_note.split("共 ").nth(1))
                .and_then(|rest| rest.split(' ').next())
                .unwrap_or("");
            meta.push(if total.is_empty() {
                format!("{pages} 页")
            } else {
                format!("{pages}/{total} 页")
            });
            meta.push(format!("{:.0}%", zoom * 100.0));
            meta.push(size);
            meta.push("PDF".to_string());
        } else if is_api {
            if let Some(api) = doc.and_then(|d| d.api.as_deref()) {
                if let Some(Ok(request)) = &api.parsed {
                    meta.push(request.method.clone());
                    meta.push(request.host().to_string());
                }
                if let Some(response) = &api.response {
                    meta.push(format!("HTTP {}", response.status));
                    meta.push(format!("{} ms", response.elapsed_ms));
                    meta.push(io::human_size(response.bytes as u64));
                } else if api.sending {
                    meta.push("发送中…".to_string());
                }
            }
            meta.push("API".to_string());
        } else {
            meta.push(format!("Ln {line}, Col {col}"));
            meta.push(format!("{} 行", doc.map(|d| d.lines).unwrap_or(0)));
            meta.push(size);
            meta.push(eol.to_string());
            meta.push(lang);
        }
        if read_only {
            meta.push("只读".to_string());
        }

        let mut bar = div()
            .flex()
            .items_center()
            .gap_3()
            .h(px(26.0))
            .px_3()
            .text_size(px(11.0))
            .text_color(theme.colors.muted_foreground)
            .bg(theme.colors.status_bar)
            .border_t_1()
            .border_color(theme.colors.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(path),
            );

        if dirty {
            // 未保存只在状态栏留一个朱红小点，不用文字吵闹。
            bar = bar.child(
                div()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded_full()
                    .bg(theme.colors.accent)
                    .flex_shrink_0(),
            );
        }

        let right = div()
            .flex()
            .items_center()
            .gap_3()
            .flex_shrink_0()
            .children(meta.into_iter().map(|item| div().child(item)));
        let right = if is_image || is_pdf {
            right
        } else {
            // 编码单独做成可点徽章：解错了当场就能换一种重开，不用去猜设置里
            // 有没有这个开关。
            let entity = entity.clone();
            let encoding = encoding.to_string();
            let open = self.encoding_menu;
            right.child(
                div()
                    .id("status-encoding")
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.colors.list_hover))
                    .on_click(move |_, _window, cx| {
                        entity.update(cx, |app, cx| {
                            app.encoding_menu = !app.encoding_menu;
                            cx.notify();
                        });
                    })
                    .child(encoding)
                    .child(
                        Icon::new(if open {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .with_size(Size::XSmall),
                    ),
            )
        };
        bar.child(right).into_any_element()
    }

    /// 状态栏编码徽章弹出的面板：按指定编码重新解码当前文件。
    ///
    /// 必须挂在根节点上绝对定位 —— 状态栏只有 26px 高，塞在里面的弹层会被裁掉。
    fn encoding_popup(&mut self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let current = self
            .docs
            .get(self.active)
            .map(|d| d.encoding)
            .unwrap_or(io::Encoding::Utf8);
        let choices = [
            io::Encoding::Utf8,
            io::Encoding::Utf8Bom,
            io::Encoding::Gbk,
            io::Encoding::Utf16Le,
            io::Encoding::Utf16Be,
        ];

        let mut panel = div()
            .id("encoding-popup")
            .absolute()
            .right(px(12.0))
            .bottom(px(30.0))
            .w(px(196.0))
            .p_1()
            .flex()
            .flex_col()
            .gap(px(1.0))
            .bg(theme.colors.popover)
            .border_1()
            .border_color(theme.colors.border)
            .rounded_md()
            .shadow_md()
            .child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(11.0))
                    .text_color(theme.colors.muted_foreground)
                    .child("按哪种编码重新打开"),
            );

        for encoding in choices {
            let entity = entity.clone();
            let active = encoding == current;
            panel = panel.child(
                div()
                    .id(format!("encoding-choice-{:?}", encoding))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .text_sm()
                    .cursor_pointer()
                    .text_color(if active {
                        theme.colors.accent
                    } else {
                        theme.colors.foreground
                    })
                    .hover(|style| style.bg(theme.colors.list_hover))
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |app, cx| app.switch_encoding(encoding, window, cx));
                    })
                    .child(div().w(px(10.0)).child(if active { "·" } else { "" }))
                    .child(encoding.label()),
            );
        }

        // 点面板以外的地方关掉它。放在面板下层，先铺满整个窗口。
        div()
            .id("encoding-popup-layer")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                div()
                    .id("encoding-popup-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .on_click(cx.listener(|app, _, _window, cx| {
                        app.encoding_menu = false;
                        cx.notify();
                    })),
            )
            .child(panel)
            .into_any_element()
    }

    /// 按指定编码把当前文件重新读一遍。
    ///
    /// 有未保存的修改就拒绝 —— 重解码会把编辑器里的内容整体换掉，直接做等于
    /// 静默丢改动。
    fn switch_encoding(
        &mut self,
        encoding: io::Encoding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.encoding_menu = false;
        let Some(doc) = self.docs.get(self.active) else {
            cx.notify();
            return;
        };
        if doc.dirty {
            self.notify_message("文件有未保存的修改，先保存再换编码".to_string(), cx);
            cx.notify();
            return;
        }
        let Some(path) = doc.path.clone() else {
            self.notify_message("还没保存的文件没有原始字节可解码".to_string(), cx);
            cx.notify();
            return;
        };
        let Ok(bytes) = std::fs::read(&path) else {
            self.notify_message("读不到文件".to_string(), cx);
            cx.notify();
            return;
        };
        let decoded = io::decode_as(&bytes, encoding);
        let read_only = decoded.read_only() || io::looks_binary(&bytes);
        let lang = self.docs[self.active].lang.clone();
        let editor = self.make_editor(&decoded.text, &lang, read_only, window, cx);
        let chars = decoded.text.chars().count();
        let lines = decoded.text.lines().count().max(1);
        let outline = if self.outline_open {
            outline::outline_for(&lang, &decoded.text)
        } else {
            Vec::new()
        };
        let label = decoded.encoding.label().to_string();
        let lossy = decoded.lossy;
        let mtime = io::modified(&path);
        let doc = &mut self.docs[self.active];
        doc.editor = Some(editor);
        doc.find_marks = None;
        doc.find_ruler = None;
        doc.text = SharedString::from(decoded.text);
        doc.encoding = decoded.encoding;
        doc.eol = decoded.eol;
        doc.read_only = read_only;
        doc.stale = false;
        doc.mtime = mtime;
        doc.chars = chars;
        doc.lines = lines;
        doc.outline = outline;
        if self.find.open {
            self.refresh_find(cx);
        }
        self.focus_active(window, cx);
        let mut message = format!("已按 {label} 解码");
        if lossy {
            message.push_str("；有解不出的字节，这份内容只读");
        }
        self.notify_message(message, cx);
        cx.notify();
    }

// ------------------------------------------------------------- 设置窗口

    /// 设置窗口：左栏导航 + 右栏单页表单。
    ///
    /// 布局取舍（性能与体验各让一步的地方）：
    /// - 固定 904×624，不随窗口尺寸抖动；正文只构建**当前页**，单帧元素数从
    ///   「全部设置项堆在一列」降到「一屏十来个」，切页即换子树；
    /// - 标题栏与操作栏常驻，正文独立滚动：`完成` 永远在原地，不用滚到底；
    /// - 每一行都是「标签 + 一句解释 + 右侧控件」：开关用 Switch，互斥选项用
    ///   分段按钮，配色用带真实色板的单选行，字号用步进器 —— 一眼能扫、一击能改。
    fn settings_panel(&mut self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let page = self.settings_page;

        let rail = div()
            .w(px(212.0))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(theme.colors.sidebar)
            .border_r_1()
            .border_color(theme.colors.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .px_4()
                    .pt_4()
                    .pb_4()
                    .child(div().text_lg().child("设置"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child("改动即时生效并自动保存"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .px_2()
                    .children(SettingsPage::ALL.iter().map(|item| {
                        settings_nav_item(&theme, entity, *item, *item == page)
                    })),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .px_4()
                    .pt_3()
                    .pb_4()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child(format!("RustOpen {}", env!("CARGO_PKG_VERSION"))),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child("Esc 关闭 · ↑↓ 或 Ctrl 1–7 分页"),
                    ),
            );

        let header = div()
            .h(px(56.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .px_5()
            .border_b_1()
            .border_color(theme.colors.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(div().text_base().child(page.label()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child(page.hint()),
                    ),
            )
            .child({
                let entity = entity.clone();
                Button::new("settings-close")
                    .label("✕")
                    .small()
                    .ghost()
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |app, cx| {
                            app.show_settings = false;
                            cx.notify();
                        });
                    })
            });

        let body = self.settings_page_body(entity, cx);

        let footer = div()
            .h(px(58.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .px_5()
            .border_t_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.sidebar)
            .child(kbd(&theme, "Ctrl ,", "随时打开设置"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(page != SettingsPage::Keys, |this| {
                        let entity = entity.clone();
                        this.child(
                            Button::new("settings-reset")
                                .label("恢复本页默认")
                                .small()
                                .ghost()
                                .on_click(move |_, window, cx| {
                                    entity
                                        .update(cx, |app, cx| app.reset_settings_page(window, cx));
                                }),
                        )
                    })
                    .child({
                        let entity = entity.clone();
                        Button::new("settings-done")
                            .label("完成")
                            .small()
                            .primary()
                            .on_click(move |_, _, cx| {
                                entity.update(cx, |app, cx| {
                                    app.show_settings = false;
                                    cx.notify();
                                });
                            })
                    }),
            );

        let column = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .h_full()
                            .overflow_y_scrollbar()
                            .id(format!("settings-scroll-{}", page.label()))
                            .child(
                                div()
                                    .px_5()
                                    .py_4()
                                    .flex()
                                    .flex_col()
                                    .gap_4()
                                    .child(body),
                            ),
                    ),
            )
            .child(footer);

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .bg(theme.colors.overlay)
            .child(
                div()
                    .w(px(904.0))
                    // 主题一路加到六套、代码配色到八项，外观页越排越长，
                    // 抬到 720 才不用先滚动就能看见「当前配色速览」。
                    .h(px(720.0))
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .overflow_hidden()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.colors.border)
                    .bg(theme.colors.popover)
                    .child(rail)
                    .child(column),
            )
            .into_any_element()
    }

    /// 只构建当前页的表单内容。
    fn settings_page_body(
        &self,
        entity: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let s = &self.settings;
        let dark = s.ui_theme.is_dark();
        let mut groups: Vec<AnyElement> = Vec::new();

        match self.settings_page {
            SettingsPage::Appearance => {
                let theme_labels: Vec<&'static str> =
                    UiTheme::all().iter().map(|mode| mode.label()).collect();
                let chosen = UiTheme::all()
                    .iter()
                    .position(|mode| *mode == s.ui_theme)
                    .unwrap_or(0);
                groups.push(settings_group(
                    &theme,
                    Some("界面主题"),
                    vec![settings_row(
                        &theme,
                        "主题模式",
                        Some(format!("{} · {}", s.ui_theme.label(), s.ui_theme.hint()).into()),
                        segmented(
                            &theme,
                            "ui-theme",
                            entity,
                            &theme_labels,
                            chosen,
                            |app, index| app.settings.ui_theme = UiTheme::all()[index],
                        ),
                    )],
                ));

                let rows = CodeTheme::all()
                    .iter()
                    .map(|scheme| {
                        let scheme = *scheme;
                        let selected = s.code_theme == scheme;
                        settings_choice(
                            &theme,
                            entity,
                            format!("code-theme-{}", scheme.label()),
                            scheme.label(),
                            selected,
                            code_swatch(&theme, codetheme::swatches(scheme, dark)),
                            move |app| app.settings.code_theme = scheme,
                        )
                    })
                    .collect::<Vec<_>>();
                groups.push(settings_group(&theme, Some("代码配色"), rows));

                groups.push(settings_group(
                    &theme,
                    Some("当前配色速览"),
                    vec![div()
                        .px_3()
                        .py_3()
                        .flex()
                        .items_end()
                        .gap_3()
                        .child(palette_chip(&theme, "背景", theme.colors.background))
                        .child(palette_chip(&theme, "文字", theme.colors.foreground))
                        .child(palette_chip(&theme, "边框", theme.colors.border))
                        .child(palette_chip(&theme, "强调", theme.colors.accent))
                        .into_any_element()],
                ));
            }

            SettingsPage::Typography => {
                // 字体候选少则四五个、多则几百个，逐个点 ‹ › 是折磨：换成可搜索下拉。
                let mono_font = match self.font_select.clone() {
                    Some(state) => Select::new(&state)
                        .small()
                        .w(px(210.0))
                        .menu_width(px(300.0))
                        .into_any_element(),
                    None => div()
                        .text_sm()
                        .child(s.mono_font.clone())
                        .into_any_element(),
                };
                let ui_font = match self.ui_font_select.clone() {
                    Some(state) => Select::new(&state)
                        .small()
                        .w(px(210.0))
                        .menu_width(px(300.0))
                        .into_any_element(),
                    None => div()
                        .text_sm()
                        .child(s.ui_font.clone())
                        .into_any_element(),
                };

                groups.push(settings_group(
                    &theme,
                    Some("字体"),
                    vec![
                        settings_row(
                            &theme,
                            "代码字体",
                            Some(format!("系统字体共 {} 个，可搜索", self.mono_fonts.len()).into()),
                            mono_font,
                        ),
                        settings_row(
                            &theme,
                            "界面字体",
                            Some("标签、菜单、状态栏用的字体".into()),
                            ui_font,
                        ),
                        settings_row(
                            &theme,
                            "字号",
                            Some("代码正文字号，9 – 32 px".into()),
                            stepper("mono-size", entity, s.mono_size, 9.0, 32.0, |app, value| {
                                app.settings.mono_size = value
                            }),
                        ),
                    ],
                ));

                groups.push(settings_group(
                    &theme,
                    Some("样张"),
                    vec![div()
                        .px_3()
                        .py_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(s.mono_size))
                                .font_family(s.mono_font.clone())
                                .text_color(theme.colors.foreground)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child("fn main() { let 定位 = 0O1lI; } // 汉字与数字的宽度"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.colors.muted_foreground)
                                .child(format!("{} · {:.1} px", s.mono_font, s.mono_size)),
                        )
                        .into_any_element()],
                ));

                let font_dir_text = if s.font_dir.is_empty() {
                    "未设置：只用系统已安装字体".to_string()
                } else {
                    truncate_path(&s.font_dir, 24)
                };
                groups.push(settings_group(
                    &theme,
                    Some("界面字号与额外字体"),
                    vec![
                        settings_row(
                            &theme,
                            "界面字号",
                            Some("标签、状态栏、设置窗自身，10 – 22 px".into()),
                            stepper("ui-size", entity, s.ui_size, 10.0, 22.0, |app, value| {
                                app.settings.ui_size = value
                            }),
                        ),
                        settings_row(
                            &theme,
                            "字体目录",
                            Some(font_dir_text.into()),
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child({
                                    let entity = entity.clone();
                                    Button::new("font-dir-pick")
                                        .label("选择目录")
                                        .small()
                                        .on_click(move |_, _, cx| {
                                            entity.update(cx, |app, cx| app.choose_font_dir(cx));
                                        })
                                })
                                .child({
                                    let entity = entity.clone();
                                    Button::new("font-dir-clear")
                                        .label("清除")
                                        .small()
                                        .ghost()
                                        .on_click(move |_, window, cx| {
                                            entity.update(cx, |app, cx| {
                                                app.settings.font_dir.clear();
                                                app.extra_fonts.clear();
                                                app.refresh_mono_fonts(cx);
                                                app.update_settings(window, cx);
                                                app.notify_message(
                                                    "已清除字体目录".to_string(),
                                                    cx,
                                                );
                                            });
                                        })
                                }),
                        ),
                    ],
                ));
            }

            SettingsPage::Editor => {
                groups.push(settings_group(
                    &theme,
                    Some("显示"),
                    vec![
                        settings_row(
                            &theme,
                            "行号",
                            Some("编辑器左侧的行号槽".into()),
                            settings_switch("set-gutter", entity, s.show_line_numbers, |app, on| {
                                app.settings.show_line_numbers = on
                            }),
                        ),
                        settings_row(
                            &theme,
                            "自动换行",
                            Some("长行折到可视宽度，不再横向滚动".into()),
                            settings_switch("set-wrap", entity, s.wrap, |app, on| {
                                app.settings.wrap = on
                            }),
                        ),
                        settings_row(
                            &theme,
                            "空白字符",
                            Some("把空格与制表符画成点，对齐一目了然".into()),
                            settings_switch("set-whitespace", entity, s.show_whitespace, |app, on| {
                                app.settings.show_whitespace = on
                            }),
                        ),
                        settings_row(
                            &theme,
                            "打开文件时展开大纲",
                            Some("右侧大纲默认展开".into()),
                            settings_switch("set-outline", entity, s.outline_open, |app, on| {
                                app.settings.outline_open = on
                            }),
                        ),
                    ],
                ));
                groups.push(settings_group(
                    &theme,
                    Some("缩进"),
                    vec![settings_row(
                        &theme,
                        "缩进宽度",
                        Some("Tab 与自动缩进使用的空格数".into()),
                        segmented(
                            &theme,
                            "tab-size",
                            entity,
                            &["2", "4", "8"],
                            match s.tab_size {
                                2 => 0,
                                8 => 2,
                                _ => 1,
                            },
                            |app, index| app.settings.tab_size = [2usize, 4, 8][index],
                        ),
                    )],
                ));
            }

            SettingsPage::Preview => {
                groups.push(settings_group(
                    &theme,
                    Some("默认状态"),
                    vec![settings_row(
                        &theme,
                        "打开文件时显示预览",
                        Some("Markdown 渲染 / 图片 / PDF".into()),
                        settings_switch("set-preview", entity, s.preview_open, |app, on| {
                            app.settings.preview_open = on
                        }),
                    )],
                ));
                let backdrop_labels: Vec<&'static str> =
                    ImageBackdrop::all().iter().map(|mode| mode.label()).collect();
                let backdrop_index = ImageBackdrop::all()
                    .iter()
                    .position(|mode| *mode == s.image_backdrop)
                    .unwrap_or(0);
                groups.push(settings_group(
                    &theme,
                    Some("图片"),
                    vec![settings_row(
                        &theme,
                        "透明区域",
                        Some("看图时透明部分铺什么".into()),
                        segmented(
                            &theme,
                            "image-backdrop",
                            entity,
                            &backdrop_labels,
                            backdrop_index,
                            |app, index| app.settings.image_backdrop = ImageBackdrop::all()[index],
                        ),
                    )],
                ));
                let width_index = match s.preview_width.round() as i32 {
                    0..=519 => 0,
                    520..=639 => 1,
                    640..=809 => 2,
                    _ => 3,
                };
                groups.push(settings_group(
                    &theme,
                    Some("Markdown"),
                    vec![settings_row(
                        &theme,
                        "预览栏宽度",
                        Some("右侧 Markdown 栏的像素宽度".into()),
                        segmented(
                            &theme,
                            "preview-width",
                            entity,
                            &["480", "560", "720", "900"],
                            width_index,
                            |app, index| app.settings.preview_width = [480.0, 560.0, 720.0, 900.0][index],
                        ),
                    )],
                ));
            }

            SettingsPage::Files => {
                let autosave_index = match s.autosave_seconds {
                    0 => 0,
                    1..=15 => 1,
                    16..=45 => 2,
                    _ => 3,
                };
                groups.push(settings_group(
                    &theme,
                    Some("保存"),
                    vec![
                        settings_row(
                            &theme,
                            "自动保存",
                            Some("有未保存改动时，按间隔写回磁盘".into()),
                            segmented(
                                &theme,
                                "autosave",
                                entity,
                                &["关闭", "10 秒", "30 秒", "60 秒"],
                                autosave_index,
                                |app, index| {
                                    app.settings.autosave_seconds =
                                        [0u32, 10, 30, 60][index]
                                },
                            ),
                        ),
                        settings_row(
                            &theme,
                            "提示外部修改",
                            Some("文件被其它程序改动时在状态栏提醒".into()),
                            settings_switch("set-reload", entity, s.auto_reload, |app, on| {
                                app.settings.auto_reload = on
                            }),
                        ),
                    ],
                ));
                groups.push(settings_group(
                    &theme,
                    Some("启动"),
                    vec![settings_row(
                        &theme,
                        "恢复上次的文件",
                        Some("下次启动时还原上次的标签与位置".into()),
                        settings_switch("set-restore", entity, s.restore_session, |app, on| {
                            app.settings.restore_session = on
                        }),
                    )],
                ));

                let shell_text = if self.shell_registered {
                    "已注册「用 RustOpen 打开」".to_string()
                } else {
                    "尚未注册".to_string()
                };
                let (hotkey_label, capturing) = if self.capturing_hotkey {
                    ("按下组合键…".to_string(), true)
                } else if s.hotkey.is_empty() {
                    ("未设置".to_string(), false)
                } else {
                    (s.hotkey.clone(), false)
                };
                groups.push(settings_group(
                    &theme,
                    Some("Windows 集成"),
                    vec![
                        settings_row(
                            &theme,
                            "右键菜单",
                            Some(shell_text.into()),
                            {
                                let entity = entity.clone();
                                Button::new("shell-reinstall")
                                    .label("重新注册")
                                    .small()
                                    .on_click(move |_, _, cx| {
                                        entity.update(cx, |app, cx| {
                                            match crate::shellmenu::install() {
                                                Ok(()) => {
                                                    app.shell_registered = true;
                                                    app.notify_message(
                                                        "右键菜单已重新注册".to_string(),
                                                        cx,
                                                    );
                                                }
                                                Err(err) => {
                                                    app.notify_message(
                                                        format!("注册失败：{err}"),
                                                        cx,
                                                    );
                                                }
                                            }
                                        });
                                    })
                            },
                        ),
                        settings_row(
                            &theme,
                            "默认程序",
                            Some(default_app_hint().into()),
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child({
                                    let entity = entity.clone();
                                    Button::new("default-take-over")
                                        .label("设为默认")
                                        .small()
                                        .primary()
                                        .on_click(move |_, _, cx| {
                                            entity.update(cx, |app, cx| {
                                                app.take_default_apps(false, cx)
                                            });
                                        })
                                })
                                .child({
                                    let entity = entity.clone();
                                    Button::new("default-take-over-all")
                                        .label("含脚本/网页")
                                        .small()
                                        .ghost()
                                        .on_click(move |_, _, cx| {
                                            entity.update(cx, |app, cx| {
                                                app.take_default_apps(true, cx)
                                            });
                                        })
                                })
                                .child({
                                    let entity = entity.clone();
                                    Button::new("default-apps")
                                        .label("系统设置…")
                                        .small()
                                        .ghost()
                                        .on_click(move |_, _, cx| {
                                            entity.update(cx, |app, cx| {
                                                match crate::shellmenu::open_default_apps() {
                                                    Ok(()) => app.notify_message(
                                                        "已打开系统「默认应用」设置：找到 RustOpen 后点一次「设为默认值」。"
                                                            .to_string(),
                                                        cx,
                                                    ),
                                                    Err(err) => app
                                                        .notify_message(format!("打不开设置：{err}"), cx),
                                                }
                                            });
                                        })
                                }),
                        ),
                        settings_row(
                            &theme,
                            "全局热键",
                            Some("在资源管理器里选中文件后按此键直接打开".into()),
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child({
                                    let entity = entity.clone();
                                    Button::new("hotkey-capture")
                                        .label(hotkey_label)
                                        .small()
                                        .when(capturing, |b| b.primary())
                                        .on_click(move |_, _, cx| {
                                            entity.update(cx, |app, cx| app.begin_hotkey_capture(cx));
                                        })
                                })
                                .child({
                                    let entity = entity.clone();
                                    Button::new("hotkey-clear")
                                        .label("清除")
                                        .small()
                                        .ghost()
                                        .on_click(move |_, _, cx| {
                                            entity.update(cx, |app, cx| {
                                                app.capturing_hotkey = false;
                                                app.settings.hotkey.clear();
                                                app.register_hotkey("", cx);
                                            });
                                        })
                                }),
                        ),
                        settings_row(
                            &theme,
                            "关闭窗口时保留后台",
                            Some(
                                "关窗只最小化（热键要继续可用就得留着进程）；彻底退出用 Ctrl+Q"
                                    .into(),
                            ),
                            settings_switch(
                                "run-in-background",
                                entity,
                                s.run_in_background,
                                |app, on| app.settings.run_in_background = on,
                            ),
                        ),
                    ],
                ));
            }

            SettingsPage::Update => {
                let busy = self.update_rx.is_some();
                let note = if self.update_note.is_empty() {
                    "还没有检查过".to_string()
                } else {
                    self.update_note.clone()
                };

                // 「检查」永远可用；「立即更新」只有在包已经下载并校验过、
                // 且没有任务在跑时才真正动手，否则只提示一句。
                let check_button = {
                    let entity = entity.clone();
                    Button::new("update-check")
                        .label(if busy { "检查中…" } else { "检查并下载" })
                        .small()
                        .when(!busy, |b| b.primary())
                        .on_click(move |_, _, cx| {
                            entity.update(cx, |app, cx| app.start_update(false, cx));
                        })
                };

                let install_button = {
                    let entity = entity.clone();
                    let ready = self.update_staged.is_some();
                    Button::new("update-apply")
                        .label("立即重启并更新")
                        .small()
                        .when(ready, |b| b.primary())
                        .on_click(move |_, _, cx| {
                            entity.update(cx, |app, cx| {
                                if app.update_staged.is_some() {
                                    app.apply_update(cx);
                                } else {
                                    app.notify_message(
                                        "先点「检查并下载」把新版本取下来".to_string(),
                                        cx,
                                    );
                                }
                            });
                        })
                };

                let source_text = if s.update_source.trim().is_empty() {
                    format!("内置地址：{}", update::DEFAULT_SOURCE)
                } else {
                    format!("自定义：{}", truncate_path(&s.update_source, 56))
                };

                let mut rows = vec![
                    settings_row(
                        &theme,
                        "当前版本",
                        Some(source_text.into()),
                        div()
                            .text_sm()
                            .font_family(s.mono_font.clone())
                            .child(update::current_version()),
                    ),
                    settings_row(
                        &theme,
                        "检查更新",
                        Some(note.into()),
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(check_button)
                            .child(install_button),
                    ),
                    settings_row(
                        &theme,
                        "启动时检查",
                        Some("关闭时完全不联网，只有手动点检查才发请求".into()),
                        settings_switch("update-on-start", entity, s.update_on_start, |app, on| {
                            app.settings.update_on_start = on
                        }),
                    ),
                ];

                if !self.update_latest.is_empty() {
                    let skipped = s.update_skipped == self.update_latest;
                    rows.push(settings_row(
                        &theme,
                        "版本提醒",
                        Some(format!("最新版本 {}", self.update_latest).into()),
                        {
                            let entity = entity.clone();
                            let latest = self.update_latest.clone();
                            Button::new("update-skip")
                                .label(if skipped { "取消跳过" } else { "跳过这个版本" })
                                .small()
                                .on_click(move |_, _, cx| {
                                    let latest = latest.clone();
                                    entity.update(cx, |app, cx| {
                                        app.settings.update_skipped =
                                            if app.settings.update_skipped == latest {
                                                String::new()
                                            } else {
                                                latest.clone()
                                            };
                                        let _ = app.settings.save();
                                        let message = if app.settings.update_skipped.is_empty() {
                                            "不再跳过，下次会正常提示".to_string()
                                        } else {
                                            format!("已跳过 {latest}，只提示不打扰")
                                        };
                                        app.notify_message(message, cx);
                                    });
                                })
                        },
                    ));
                }

                groups.push(settings_group(&theme, Some("版本更新"), rows));

                // 有更新说明时把它显示出来：Release 正文里通常写着改了什么。
                if let Some(staged) = &self.update_staged {
                    if !staged.notes.trim().is_empty() {
                        groups.push(settings_group(
                            &theme,
                            Some("这次更新改了什么"),
                            vec![div()
                                .px_3()
                                .py_3()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .text_xs()
                                .text_color(theme.colors.muted_foreground)
                                .children(
                                    staged
                                        .notes
                                        .lines()
                                        .take(12)
                                        .map(|line| div().child(line.to_string())),
                                )
                                .into_any_element()],
                        ));
                    }
                }

                groups.push(settings_group(
                    &theme,
                    Some("更新是怎么做的"),
                    vec![div()
                        .px_3()
                        .py_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_xs()
                        .text_color(theme.colors.muted_foreground)
                        .child("· 只替换 rustopen.exe，设置、会话、PDF 缓存都不动")
                        .child("· 下载完先校验 SHA-256，对不上就丢弃，不会装进去")
                        .child("· 旧版本留在同目录的 rustopen.old.exe，出问题可以直接改回来")
                        .child("· 装在 Program Files 下时可能因权限失败，此时会明确告诉你")
                        .into_any_element()],
                ));
            }

            SettingsPage::Keys => {
                let shortcuts: [(&'static str, &'static [&'static str]); 12] = [
                    ("打开文件", &["Ctrl", "O"]),
                    ("新建空白页", &["Ctrl", "N"]),
                    ("保存", &["Ctrl", "S"]),
                    ("另存为", &["Ctrl", "Shift", "S"]),
                    ("关闭标签", &["Ctrl", "W"]),
                    ("重新载入", &["Ctrl", "R"]),
                    ("查找", &["Ctrl", "F"]),
                    ("替换", &["Ctrl", "H"]),
                    ("切换大纲", &["Ctrl", "B"]),
                    ("切换预览", &["Ctrl", "P"]),
                    ("格式化 JSON", &["Shift", "Alt", "F"]),
                    ("打开设置", &["Ctrl", ","]),
                ];
                let rows = shortcuts
                    .iter()
                    .map(|(label, keys)| shortcut_row(&theme, label, keys))
                    .collect::<Vec<_>>();
                groups.push(settings_group(&theme, Some("全部快捷键"), rows));
            }
        }

        div()
            .flex()
            .flex_col()
            .gap_4()
            .children(groups)
            .into_any_element()
    }

    // ------------------------------------------------------------ API 视图

    /// 「视图 → API 请求」：同一个时间只留一个标签 —— 它是工具，不是文档。
    ///
    /// 菜单入口与快捷键已经撤掉，这里留着是为了还能重建已经存在于会话里的
    /// API 标签；真要用它，把菜单项加回来即可。
    #[allow(dead_code)]
    fn open_api_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(existing) = self.docs.iter().position(|d| d.kind == DocKind::Api) {
            self.active = existing;
            self.menu = None;
            self.focus_active(window, cx);
            cx.notify();
            return;
        }
        let editor = self.make_editor("", "bash", false, window, cx);
        let mut state = ApiState::new();
        state.refresh("");
        let key_text = self.settings.sm4_key.clone();
        let iv_text = self.settings.sm4_iv.clone();
        state.sm4_key = Some(self.make_plain_input(&key_text, window, cx));
        state.sm4_iv = Some(self.make_plain_input(&iv_text, window, cx));
        state.sm4_cipher = Some(self.make_plain_input("", window, cx));
        self.docs.push(Doc {
            path: None,
            key: String::new(),
            title: "API 请求".to_string(),
            kind: DocKind::Api,
            lang: "bash".to_string(),
            editor: Some(editor.clone()),
            text: SharedString::default(),
            dirty: false,
            encoding: Encoding::Utf8,
            eol: Eol::Lf,
            read_only: false,
            stale: false,
            zoom: 1.0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            pdf_pages: Vec::new(),
            pdf_note: String::new(),
            image_size: None,
            chars: 0,
            lines: 1,
            outline: Vec::new(),
            mtime: None,
            find_marks: None,
            find_ruler: None,
            api: Some(Box::new(state)),
        });
        self.active = self.docs.len() - 1;
        self.menu = None;
        let handle = editor.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        self.sync_session();
        cx.notify();
    }

    /// 把剪贴板里的 curl 灌进输入框：比让人自己按 Ctrl+V 稳，也方便重复粘贴。
    fn paste_api_curl(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx
            .read_from_clipboard()
            .and_then(|item| item.text().map(|value| value.to_string()))
            .unwrap_or_default();
        if text.trim().is_empty() {
            self.notify_message("剪贴板里没有文本".to_string(), cx);
            cx.notify();
            return;
        }
        let index = self.active;
        let Some(doc) = self.docs.get_mut(index) else {
            return;
        };
        if let Some(editor) = doc.editor.clone() {
            editor.update(cx, |state, cx| state.set_value(text.clone(), window, cx));
        }
        doc.text = SharedString::from(text.clone());
        doc.chars = text.chars().count();
        doc.lines = text.lines().count().max(1);
        if let Some(api) = doc.api.as_mut() {
            api.refresh(&text);
            api.error.clear();
            api.response = None;
        }
        cx.notify();
    }

    /// 把当前解析出的请求丢到后台线程真发一次。
    fn send_api(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let Some(api) = doc.api.as_mut() else {
            return;
        };
        if api.sending {
            return;
        }
        let request = match &api.parsed {
            Some(Ok(request)) => request.clone(),
            Some(Err(message)) => {
                api.error = message.clone();
                cx.notify();
                return;
            }
            None => {
                api.error = "先在上面粘一段 curl".to_string();
                cx.notify();
                return;
            }
        };
        api.sending = true;
        api.error.clear();
        api.response = None;
        api.started = Some(Instant::now());
        let (sender, receiver) = std::sync::mpsc::channel();
        api.rx = Some(receiver);
        crate::logging::info(&format!("API 发送：{} {}（{} 头，体 {} 字符）", request.method, request.url, request.headers.len(), request.body.as_deref().map(|b| b.chars().count()).unwrap_or(0)));
        // WinHTTP 是同步阻塞的，放在 UI 线程会冻住整帧；结果靠 tick 轮询取回。
        std::thread::spawn(move || {
            let _ = sender.send(crate::api::send(&request));
        });
        cx.notify();
    }

    /// 按当前 key/iv/模式解一次响应体里的 SM4 密文。
    ///
    /// 取密文的顺序：手输框有内容就用它，否则从响应 JSON 里挑（`data` 一类
    /// 字段）。key/iv 解完顺手写回 settings —— 同一套接口的密钥不会天天变，
    /// 下次开面板直接能用。
    fn run_sm4(&mut self, cx: &mut Context<Self>) {
        let index = self.active;
        let key_text = self
            .docs
            .get(index)
            .and_then(|doc| doc.api.as_ref())
            .and_then(|api| api.sm4_key.clone())
            .map(|editor| editor.read(cx).value().to_string())
            .unwrap_or_default();
        let iv_text = self
            .docs
            .get(index)
            .and_then(|doc| doc.api.as_ref())
            .and_then(|api| api.sm4_iv.clone())
            .map(|editor| editor.read(cx).value().to_string())
            .unwrap_or_default();
        let typed = self
            .docs
            .get(index)
            .and_then(|doc| doc.api.as_ref())
            .and_then(|api| api.sm4_cipher.clone())
            .map(|editor| editor.read(cx).value().to_string())
            .unwrap_or_default();

        // 密文从哪来：手输优先，其次响应体。
        let body = self
            .docs
            .get(index)
            .and_then(|doc| doc.api.as_ref())
            .and_then(|api| api.response.as_ref())
            .map(|response| response.body.clone());

        let source = if !typed.trim().is_empty() {
            Some(typed.trim().to_string())
        } else {
            body.as_deref().and_then(crate::sm4::extract_cipher)
        };

        let outcome = (|| -> Result<String, String> {
            let cipher_text = source
                .ok_or_else(|| "响应体里没找到密文字段，把手上的密文贴到下面那栏".to_string())?;
            let key = crate::sm4::parse_fixed(&key_text, "key")?;
            let mode = match self.settings.sm4_mode.as_str() {
                "ecb" => crate::sm4::Mode::Ecb,
                _ => crate::sm4::Mode::Cbc,
            };
            let padding = match self.settings.sm4_padding.as_str() {
                "zero" => crate::sm4::Padding::Zero,
                "none" => crate::sm4::Padding::None,
                _ => crate::sm4::Padding::Pkcs7,
            };
            let iv = if mode == crate::sm4::Mode::Ecb {
                // ECB 不参与链接，IV 只是占位。
                [0u8; 16]
            } else {
                crate::sm4::parse_fixed(&iv_text, "iv")?
            };
            let cipher = crate::sm4::base64_decode(&cipher_text)?;
            let config = crate::sm4::Config {
                key,
                iv,
                mode,
                padding,
            };
            let plain = crate::sm4::decrypt(&cipher, &config)?;
            Ok(crate::sm4::render(&plain))
        })();

        crate::logging::info(&format!(
            "API SM4 解密：{}",
            match &outcome {
                Ok(text) => format!("成功，明文 {} 字符", text.chars().count()),
                Err(message) => format!("失败：{message}"),
            }
        ));

        // 密钥写回设置，下次开面板不用重敲。
        let key_changed = self.settings.sm4_key.trim() != key_text.trim()
            || self.settings.sm4_iv.trim() != iv_text.trim();
        if key_changed {
            self.settings.sm4_key = key_text.trim().to_string();
            self.settings.sm4_iv = iv_text.trim().to_string();
            let _ = self.settings.save();
        }

        if let Some(api) = self.docs.get_mut(index).and_then(|doc| doc.api.as_mut()) {
            api.sm4_result = Some(outcome);
            api.sm4_open = true;
        }
        cx.notify();
    }

    /// 「方法 / 状态码」用一个等宽小块显示，避免长文本把行撑开。
    fn api_chip(text: String, fg: Hsla, bg: Hsla) -> AnyElement {
        div()
            .px_2()
            .py(px(2.0))
            .rounded_md()
            .bg(bg)
            .text_color(fg)
            .text_size(px(11.0))
            .font_weight(FontWeight::MEDIUM)
            .child(text)
            .into_any_element()
    }

    fn api_view(&mut self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let muted = theme.colors.muted_foreground;
        let doc = &self.docs[self.active];
        let editor = doc.editor.clone();
        let state = doc.api.as_deref();

        let sending = state.map(|s| s.sending).unwrap_or(false);
        let pretty = state.map(|s| s.pretty).unwrap_or(true);
        let error = state.map(|s| s.error.clone()).unwrap_or_default();
        let response = state.and_then(|s| s.response.clone());
        let parsed = state.and_then(|s| s.parsed.clone());
        let sm4_open = state.map(|s| s.sm4_open).unwrap_or(true);
        let sm4_result = state.and_then(|s| s.sm4_result.clone());
        let sm4_key_editor = state.and_then(|s| s.sm4_key.clone());
        let sm4_iv_editor = state.and_then(|s| s.sm4_iv.clone());
        let sm4_cipher_editor = state.and_then(|s| s.sm4_cipher.clone());
        let sm4_mode = self.settings.sm4_mode.clone();
        let sm4_padding = self.settings.sm4_padding.clone();
        // 自动从响应体里挑出来的密文，用来在面板上显示「这次要解哪一段」。
        let auto_cipher = response
            .as_ref()
            .and_then(|response| crate::sm4::extract_cipher(&response.body));
        let parse_error = match &parsed {
            Some(Err(message)) => Some(message.clone()),
            _ => None,
        };
        let (method, url, header_count, body_chars) = match &parsed {
            Some(Ok(request)) => (
                request.method.clone(),
                request.url.clone(),
                request.headers.len(),
                request.body.as_ref().map(|b| b.chars().count()).unwrap_or(0),
            ),
            _ => (String::new(), String::new(), 0, 0),
        };

        let send_button = Button::new("api-send")
            .label(if sending { "发送中…" } else { "发送" })
            .small()
            .primary()
            .on_click({
                let entity = entity.clone();
                move |_, _, cx| {
                    entity.update(cx, |app, cx| app.send_api(cx));
                }
            });
        let clear_button = Button::new("api-clear")
            .label("清空")
            .small()
            .on_click({
                let entity = entity.clone();
                move |_, window, cx| {
                    entity.update(cx, |app, cx| {
                        if let Some(doc) = app.docs.get(app.active) {
                            if let Some(editor) = doc.editor.clone() {
                                editor.update(cx, |state, cx| {
                                    state.set_value("", window, cx);
                                });
                            }
                        }
                        if let Some(api) = app.docs.get_mut(app.active).and_then(|d| d.api.as_mut())
                        {
                            api.parsed = None;
                            api.response = None;
                            api.error.clear();
                        }
                        cx.notify();
                    });
                }
            });

        let paste_button = Button::new("api-paste")
            .label("粘贴")
            .small()
            .on_click({
                let entity = entity.clone();
                move |_, window, cx| {
                    entity.update(cx, |app, cx| app.paste_api_curl(window, cx));
                }
            });

        let mut root = div().flex().flex_col().size_full().min_h_0();

        // ① 输入区：标题行 + curl 编辑框。
        root = root.child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .border_b_1()
                .border_color(theme.colors.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().text_sm().child("curl"))
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child("浏览器 Network 面板里「Copy as cURL」，整段粘进来"),
                        )
                        .child(div().flex_1())
                        .child(paste_button)
                        .child(clear_button)
                        .child(send_button),
                )
                .child(
                    div()
                        .h(px(188.0))
                        .w_full()
                        .min_h_0()
                        .rounded_md()
                        .border_1()
                        .border_color(theme.colors.border)
                        .bg(theme.colors.input)
                        .child(match &editor {
                            Some(editor) => div()
                                .size_full()
                                .child(Editor::new(editor))
                                .into_any_element(),
                            None => div().into_any_element(),
                        }),
                ),
        );

        // ② 解析结果：方法、地址、头与请求体规模。
        if let Some(message) = parse_error {
            root = root.child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .bg(rgb(0xC64545).opacity(0.12))
                    .text_color(rgb(0xC64545))
                    .text_xs()
                    .child(message),
            );
        } else if !method.is_empty() {
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .bg(theme.colors.secondary)
                    .border_b_1()
                    .border_color(theme.colors.border)
                    .child(Self::api_chip(
                        method.clone(),
                        theme.colors.accent_foreground,
                        theme.colors.accent,
                    ))
                    .child(div().flex_1().min_w_0().text_xs().child(url))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .whitespace_nowrap()
                            .child(format!("{header_count} 个头 · 请求体 {body_chars} 字符")),
                    ),
            );
        }

        // ③ 请求头明细：发出去之前先让人看清带了什么。
        let header_lines: Vec<String> = match &parsed {
            Some(Ok(request)) => crate::api::request_lines(request).into_iter().skip(1).collect(),
            _ => Vec::new(),
        };
        if !header_lines.is_empty() {
            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(theme.colors.border)
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("请求头 {} 行，发送时原样带上", header_lines.len())),
                    )
                    .children(header_lines.iter().map(|line| {
                        div().text_xs().text_color(muted).child(SharedString::from(line.clone()))
                    })),
            );
        }

        // ④ 响应区：状态行、响应头、正文。
        let mut area = div()
            .id("api-response")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .p_3()
            .overflow_y_scrollbar();

        if !error.is_empty() {
            area = area.child(
                div()
                    .text_sm()
                    .text_color(rgb(0xC64545))
                    .child(format!("请求失败：{error}")),
            );
        } else if sending {
            area = area.child(div().text_sm().text_color(muted).child("正在发送…"));
        } else if let Some(response) = response {
            let ok = (200..300).contains(&response.status);
            area = area.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Self::api_chip(
                        format!("{}", response.status),
                        if ok { rgb(0xFFFFFF).into() } else { rgb(0xFFFFFF).into() },
                        if ok { rgb(0x3D7A4A).into() } else { rgb(0xC64545).into() },
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("{} ms · {}", response.elapsed_ms, io::human_size(response.bytes as u64))),
                    )
                    .when(response.truncated, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(rgb(0xC64545))
                                .child("响应过大，已截断"),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("api-pretty")
                            .label(if pretty { "看原文" } else { "JSON 美化" })
                            .small()
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |app, cx| {
                                        if let Some(api) =
                                            app.docs.get_mut(app.active).and_then(|d| d.api.as_mut())
                                        {
                                            api.pretty = !api.pretty;
                                        }
                                        cx.notify();
                                    });
                                }
                            }),
                    ),
            );

            if !response.headers.is_empty() {
                area = area.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("响应头 {} 行", response.headers.len())),
                        )
                        .children(response.headers.iter().map(|line| {
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(SharedString::from(line.clone()))
                        })),
                );
            }

            let body = if pretty {
                response.pretty_body()
            } else {
                response.body.clone()
            };
            if body.trim().is_empty() {
                area = area.child(div().text_sm().text_color(muted).child("（响应体为空）"));
            } else {
                // 4 MB 的文本直接塞进元素会把一帧拖到几秒，先砍到 200 KB。
                let shown = if body.len() > 200_000 {
                    format!("{}…（已省略 {} 字节）", &body[..200_000], body.len() - 200_000)
                } else {
                    body
                };
                area = area.child(
                    div()
                        .p_2()
                        .rounded_md()
                        .bg(theme.colors.secondary)
                        .text_sm()
                        .child(SharedString::from(shown)),
                );
            }
        } else {
            area = area.child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child("还没有响应。粘好 curl，点右上角「发送」真发一次。"),
            );
        }

        // ⑤ SM4 解密区：国密接口的响应体里 `data` 一般是一段 base64，
        // 解出来才是真正的业务 JSON。它跟着响应走，没有响应也能单独用 ——
        // 手上有别处抄来的密文时直接贴进来解。
        let input_box = |editor: Option<Entity<EditorState>>,
                         placeholder: &'static str,
                         key: &'static str,
                         height: f32|
         -> AnyElement {
            match editor {
                Some(editor) => div()
                    .id(key)
                    .h(px(height))
                    .flex_1()
                    .flex_shrink_0()
                    .min_w_0()
                    .px_1()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.colors.border)
                    .bg(theme.colors.input)
                    .child(Editor::new(&editor))
                    .into_any_element(),
                None => div()
                    .text_xs()
                    .text_color(muted)
                    .child(placeholder)
                    .into_any_element(),
            }
        };

        let mode_button = |label: &'static str,
                           id: &'static str,
                           active: bool,
                           value: &'static str,
                           field: &'static str|
         -> AnyElement {
            let button = Button::new(id).label(label).small();
            let button = if active { button.primary() } else { button };
            button
                .on_click({
                    let entity = entity.clone();
                    let value = value.to_string();
                    let field = field.to_string();
                    move |_, _, cx| {
                        entity.update(cx, |app, cx| {
                            match field.as_str() {
                                "mode" => app.settings.sm4_mode = value.clone(),
                                _ => app.settings.sm4_padding = value.clone(),
                            }
                            let _ = app.settings.save();
                            cx.notify();
                        });
                    }
                })
                .into_any_element()
        };

        // 这一块给死高度、不许被挤：它一被 flex 压缩，30px 的输入框会被压成
        // 几像素的细条，点都点不到。它常驻在面板底部，响应正文自己滚。
        let mut sm4 = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_2()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(theme.colors.border);

        sm4 = sm4.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("SM4 解密"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(muted)
                        .child(match &auto_cipher {
                            Some(text) => format!(
                                "响应体里认出一段 {} 字符的密文",
                                text.chars().count()
                            ),
                            None => "填上 key，密文留空则按响应体自动取".to_string(),
                        }),
                )
                .child(
                    Button::new("sm4-toggle")
                        .label(if sm4_open { "收起" } else { "展开" })
                        .small()
                        .on_click({
                            let entity = entity.clone();
                            move |_, _, cx| {
                                entity.update(cx, |app, cx| {
                                    if let Some(api) =
                                        app.docs.get_mut(app.active).and_then(|d| d.api.as_mut())
                                    {
                                        api.sm4_open = !api.sm4_open;
                                    }
                                    cx.notify();
                                });
                            }
                        }),
                ),
        );

        if sm4_open {
            sm4 = sm4
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .w(px(34.0))
                                .text_xs()
                                .text_color(muted)
                                .child("key"),
                        )
                        .child(input_box(
                            sm4_key_editor.clone(),
                            "key",
                            "sm4-key",
                            30.0,
                        ))
                        .child(
                            div()
                                .w(px(22.0))
                                .text_xs()
                                .text_color(muted)
                                .child("iv"),
                        )
                        .child(input_box(sm4_iv_editor.clone(), "iv", "sm4-iv", 30.0)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .whitespace_nowrap()
                                .child("模式"),
                        )
                        .child(mode_button(
                            crate::sm4::Mode::Cbc.label(),
                            "sm4-mode-cbc",
                            sm4_mode != "ecb",
                            "cbc",
                            "mode",
                        ))
                        .child(mode_button(
                            crate::sm4::Mode::Ecb.label(),
                            "sm4-mode-ecb",
                            sm4_mode == "ecb",
                            "ecb",
                            "mode",
                        ))
                        .child(div().w(px(8.0)))
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .whitespace_nowrap()
                                .child("填充"),
                        )
                        .child(mode_button(
                            crate::sm4::Padding::Pkcs7.label(),
                            "sm4-pad-pkcs7",
                            sm4_padding != "zero" && sm4_padding != "none",
                            "pkcs7",
                            "padding",
                        ))
                        .child(mode_button(
                            crate::sm4::Padding::Zero.label(),
                            "sm4-pad-zero",
                            sm4_padding == "zero",
                            "zero",
                            "padding",
                        ))
                        .child(mode_button(
                            crate::sm4::Padding::None.label(),
                            "sm4-pad-none",
                            sm4_padding == "none",
                            "none",
                            "padding",
                        ))
                        .child(div().flex_1())
                        .child(
                            Button::new("sm4-run")
                                .label("解密")
                                .small()
                                .primary()
                                .on_click({
                                    let entity = entity.clone();
                                    move |_, _, cx| {
                                        entity.update(cx, |app, cx| app.run_sm4(cx));
                                    }
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .w(px(34.0))
                                .text_xs()
                                .text_color(muted)
                                .child("密文"),
                        )
                        .child(input_box(
                            sm4_cipher_editor.clone(),
                            "留空自动取响应体里的 data",
                            "sm4-cipher",
                            56.0,
                        )),
                );

            match &sm4_result {
                Some(Ok(text)) => {
                    let text = text.clone();
                    let shown = if text.len() > 200_000 {
                        format!("{}…（已省略 {} 字节）", &text[..200_000], text.len() - 200_000)
                    } else {
                        text
                    };
                    // 明文是 JSON 就顺手重排一下，国密接口解出来基本都是 JSON。
                    let shown = match serde_json::from_str::<serde_json::Value>(shown.trim()) {
                        Ok(value) => serde_json::to_string_pretty(&value).unwrap_or(shown),
                        Err(_) => shown,
                    };
                    sm4 = sm4.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(format!("明文 {} 字符", shown.chars().count())),
                                    )
                                    .child(div().flex_1())
                                    .child(
                                        Button::new("sm4-copy")
                                            .label("复制")
                                            .small()
                                            .on_click({
                                                let text = shown.clone();
                                                move |_, _, cx| {
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(text.clone()),
                                                    );
                                                }
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .p_2()
                                    .max_h(px(200.0))
                                    .overflow_y_scrollbar()
                                    .rounded_md()
                                    .bg(theme.colors.secondary)
                                    .text_sm()
                                    .child(SharedString::from(shown)),
                            ),
                    );
                }
                Some(Err(message)) => {
                    sm4 = sm4.child(
                        div()
                            .p_2()
                            .rounded_md()
                            .bg(rgb(0xC64545).opacity(0.12))
                            .text_xs()
                            .text_color(rgb(0xC64545))
                            .child(SharedString::from(message.clone())),
                    );
                }
                None => {}
            }
        }

        // SM4 面板常驻在响应区外面：它不跟着正文滚，也不许被压缩。
        let sm4_bar = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme.colors.border)
            .child(sm4);

        root.child(area).child(sm4_bar).into_any_element()
    }

    /// 二进制文件的确认框：说清这是什么类型，给「用默认程序打开」和「仍然以文本打开」两条路。
    fn binary_dialog(&mut self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (path, note) = self
            .pending_binary
            .clone()
            .unwrap_or_else(|| (PathBuf::new(), String::new()));
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());

        let system_path = path.clone();
        let text_path = path.clone();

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
                    .w(px(460.0))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded_lg()
                    .bg(theme.colors.popover)
                    .border_1()
                    .border_color(theme.colors.border)
                    .child(div().text_lg().child("无法以文本打开"))
                    .child(
                        div()
                            .text_sm()
                            .child(format!("「{name}」是 {note}，用文本方式打开只会看到乱码。")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.colors.muted_foreground)
                            .child("可以交给系统默认程序打开，或者坚持按文本看一眼。"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(Button::new("b-cancel").label("取消").small().on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |app, cx| {
                                        app.pending_binary = None;
                                        cx.notify();
                                    });
                                }
                            }))
                            .child(
                                Button::new("b-system")
                                    .label("用默认程序打开")
                                    .small()
                                    .on_click({
                                        let entity = entity.clone();
                                        let path = system_path.clone();
                                        move |_, _, cx| {
                                            entity.update(cx, |app, cx| {
                                                app.pending_binary = None;
                                                let name = file_name_of(&path);
                                                if open_with_system(&path) {
                                                    app.notify_message(
                                                        format!("已交给系统打开 {name}"),
                                                        cx,
                                                    );
                                                } else {
                                                    app.notify_message(
                                                        format!("系统没有打开 {name}"),
                                                        cx,
                                                    );
                                                }
                                                cx.notify();
                                            });
                                        }
                                    }),
                            )
                            .child(
                                Button::new("b-text")
                                    .label("仍然以文本打开")
                                    .small()
                                    .primary()
                                    .on_click({
                                        let entity = entity.clone();
                                        let path = text_path.clone();
                                        move |_, window, cx| {
                                            entity.update(cx, |app, cx| {
                                                app.pending_binary = None;
                                                app.binary_bypass = Some(path.clone());
                                                app.open_path(&path, window, cx);
                                                app.binary_bypass = None;
                                                cx.notify();
                                            });
                                        }
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn confirm_dialog(&mut self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (title, detail) = if self.pending_close {
            let count = self.docs.iter().filter(|d| d.dirty).count();
            (
                "还有未保存的修改".to_string(),
                format!("{count} 个文档没有保存，退出后会丢失。"),
            )
        } else {
            let index = self.pending_close_tab.unwrap_or(0);
            let name = self
                .docs
                .get(index)
                .map(|d| d.title.clone())
                .unwrap_or_default();
            ("未保存的修改".to_string(), format!("「{name}」没有保存。"))
        };

        let save_label = if self.pending_close {
            "全部保存"
        } else {
            "保存"
        };
        let close_entity = entity.clone();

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
                    .w(px(420.0))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded_lg()
                    .bg(theme.colors.popover)
                    .border_1()
                    .border_color(theme.colors.border)
                    .child(div().text_lg().child(title))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.colors.muted_foreground)
                            .child(detail),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(Button::new("取消").label("取消").small().on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |app, cx| {
                                        app.pending_close = false;
                                        app.pending_close_tab = None;
                                        cx.notify();
                                    });
                                }
                            }))
                            .child(Button::new("不保存").label("不保存").small().on_click({
                                let entity = entity.clone();
                                move |_, window, cx| {
                                    entity.update(cx, |app, cx| {
                                        if app.pending_close {
                                            app.discard_all_and_close(window, cx);
                                        } else if let Some(index) = app.pending_close_tab.take() {
                                            app.docs[index].dirty = false;
                                            app.close_tab_now(index, cx);
                                        }
                                    });
                                }
                            }))
                            .child(
                                Button::new(save_label)
                                    .label(save_label)
                                    .small()
                                    .primary()
                                    .on_click({
                                        let close_entity = close_entity.clone();
                                        move |_, window, cx| {
                                            close_entity.update(cx, |app, cx| {
                                                if app.pending_close {
                                                    app.save_all_and_close(window, cx);
                                                } else if let Some(index) = app.pending_close_tab {
                                                    if app.save_doc(index, cx) {
                                                        app.pending_close_tab = None;
                                                        app.close_tab_now(index, cx);
                                                    }
                                                }
                                            });
                                        }
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for RustOpenApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.hwnd = window_hwnd(window).unwrap_or(self.hwnd);
        self.drain_pending(window, cx);
        if !self.pending_actions.is_empty() {
            for action in std::mem::take(&mut self.pending_actions) {
                match action {
                    PendingAction::Open(path) => self.open_path(&path, window, cx),
                    PendingAction::FontDir(path) => {
                        self.settings.font_dir = path.display().to_string();
                        self.update_settings(window, cx);
                        self.apply_font_dir(cx);
                    }
                    PendingAction::SaveAsTo(index, path) => {
                        self.save_doc_to(index, &path, window, cx)
                    }
                }
            }
        }
        // 字体下拉：候选列表与选中值都来自设置，只在设置面板开着时需要。
        if self.show_settings {
            self.sync_font_select(window, cx);
            self.sync_ui_font_select(window, cx);
        }
        // active 可能因关闭标签而越界：先夹住，避免 render 里索引 panic。
        if self.docs.is_empty() {
            self.active = 0;
        } else {
            self.active = self.active.min(self.docs.len() - 1);
        }
        window.set_window_title(&self.window_title());

        let entity = cx.entity();
        let theme = cx.theme().clone();
        let active_kind = self.docs.get(self.active).map(|d| d.kind);
        let image_active = active_kind == Some(DocKind::Image);
        let markdown_active = active_kind == Some(DocKind::Markdown);
        let show_preview = markdown_active && self.preview_open;

        // 记录内容区可视尺寸：图片 / PDF 的滚动范围与「适应」都靠它。
        let viewport = window.viewport_size();
        let mut vw = f32::from(viewport.width) - 24.0;
        if self.folder.is_some() {
            vw -= 280.0;
        }
        if self.outline_open && !image_active {
            vw -= 220.0;
        }
        self.viewport_w = vw.max(160.0);
        self.viewport_h = (f32::from(viewport.height) - 32.0 - 34.0 - 26.0).max(160.0);

        let body: AnyElement = if self.docs.is_empty() {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(
                    div()
                        .text_lg()
                        .text_color(theme.colors.foreground)
                        .child("把文件拖进窗口"),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.colors.muted_foreground)
                        .child("或者用下面的方式打开"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(kbd(&theme, "Ctrl O", "打开文件"))
                        .child(kbd(&theme, "Ctrl N", "新建"))
                        .child(kbd(&theme, "Ctrl F", "查找")),
                )
                .into_any_element()
        } else if active_kind == Some(DocKind::Api) {
            self.api_view(&entity, cx)
        } else if image_active {
            let doc = &self.docs[self.active];
            self.image_view(&entity, cx, doc)
        } else if active_kind == Some(DocKind::Pdf) {
            let doc = &self.docs[self.active];
            self.pdf_view(cx, doc)
        } else {
            let find_panel = if self.find.open {
                Some(self.find_panel(&entity, cx))
            } else {
                None
            };
            let editor = self.docs[self.active].editor.clone();
            let preview = if show_preview {
                Some(self.preview_view(&self.docs[self.active], cx))
            } else {
                None
            };
            div()
                .flex()
                .size_full()
                .min_h_0()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .children(find_panel)
                        .child(match &editor {
                            Some(editor) => div()
                                .flex_1()
                                .h_full()
                                .min_h_0()
                                .w_full()
                                .child(Editor::new(editor).h_full())
                                .into_any_element(),
                            None => div().into_any_element(),
                        }),
                )
                .children(preview)
                .into_any_element()
        };

        let folder_panel = if self.folder.is_some() {
            Some(self.folder_panel(&entity, cx))
        } else {
            None
        };

        let mut root = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.colors.background)
            .text_color(theme.colors.foreground)
            .track_focus(&self.focus)
            .on_key_down({
                let entity = entity.clone();
                move |event: &KeyDownEvent, window, cx| {
                    entity.update(cx, |app, cx| {
                        app.handle_shortcut(event, window, cx);
                    });
                }
            })
            .on_drop::<ExternalPaths>({
                let entity = entity.clone();
                move |paths: &ExternalPaths, window, cx| {
                    entity.update(cx, |app, cx| {
                        for path in paths.paths() {
                            app.open_path(path, window, cx);
                        }
                    });
                }
            })
            .child(self.menu_bar(&entity, cx))
            .child(self.tabs(&entity, cx))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .on_mouse_down(MouseButton::Left, {
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity.update(cx, |app, cx| {
                                if app.menu.is_some() {
                                    app.menu = None;
                                    cx.notify();
                                }
                            });
                        }
                    })
                    .children(folder_panel)
                    .when(self.outline_open && !image_active, |el| {
                        el.child(self.outline_panel(&entity, cx))
                    })
                    .child(div().flex().flex_1().min_w_0().child(body))
                    // 提示浮层贴右下角：贴在顶部会盖住查找面板，
                    // 贴底部又不会挡住正在读的正文。
                    .when(!self.message.is_empty(), |el| {
                        el.child(
                            div()
                                .absolute()
                                .right(px(12.0))
                                .bottom(px(10.0))
                                .flex()
                                .justify_end()
                                .child(
                                    div()
                                        .px_3()
                                        .py_1()
                                        .rounded_md()
                                        .bg(theme.colors.popover)
                                        .border_1()
                                        .border_color(theme.colors.border)
                                        .text_xs()
                                        .text_color(theme.colors.foreground)
                                        .child(self.message.clone()),
                                ),
                        )
                    }),
            )
            .child(self.status_bar(&entity, cx));

        if self.menu.is_some() {
            root = root.child(self.menu_overlay(&entity, cx));
        }
        if self.show_settings {
            root = root.child(self.settings_panel(&entity, cx));
        }
        if self.pending_close || self.pending_close_tab.is_some() {
            root = root.child(self.confirm_dialog(&entity, cx));
        }
        if self.encoding_menu {
            root = root.child(self.encoding_popup(&entity, cx));
        }
        if self.pending_binary.is_some() {
            root = root.child(self.binary_dialog(&entity, cx));
        }
        root
    }
}

// -------------------------------------------------------------------- 小组件

/// 取文件名做提示：整条路径会把浮层撑得很宽。
fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string())
}

/// 交给系统默认程序打开。返回 false 表示系统没接管（没有关联程序、被拒绝等）。
#[cfg(windows)]
fn open_with_system(path: &Path) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let op = HSTRING::from("open");
    let file = HSTRING::from(&*path.to_string_lossy());
    let result = unsafe { ShellExecuteW(None, &op, &file, None, None, SW_SHOWNORMAL) };
    result.0 as isize > 32
}

#[cfg(not(windows))]
fn open_with_system(_path: &Path) -> bool {
    false
}

/// 取窗口的原生 HWND。拿不到时返回 None，调用方按「没有 owner」处理。
fn window_hwnd(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
        _ => None,
    }
}

/// 只拿着一个 HWND 的包装：rfd 要 `HasWindowHandle` 才肯认 owner，
/// 而 GPUI 的 `Window` 只在 render 里有，没法规避生命周期，就传个裸句柄过去。
struct ParentHwnd(isize);

impl raw_window_handle::HasWindowHandle for ParentHwnd {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let hwnd =
            std::num::NonZeroIsize::new(self.0).ok_or(raw_window_handle::HandleError::Unavailable)?;
        let raw = raw_window_handle::RawWindowHandle::Win32(
            raw_window_handle::Win32WindowHandle::new(hwnd),
        );
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw) })
    }
}

impl raw_window_handle::HasDisplayHandle for ParentHwnd {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        let raw =
            raw_window_handle::RawDisplayHandle::Windows(raw_window_handle::WindowsDisplayHandle::new());
        Ok(unsafe { raw_window_handle::DisplayHandle::borrow_raw(raw) })
    }
}

/// 在 STA 线程上跑阻塞式系统对话框。
///
/// `rfd` 走的是 `IFileDialog`，必须在单线程套间里调；`std::thread::spawn` 出来的
/// 线程默认是 MTA，直接调时对话框既不出现也不返回，线程会一直卡在 `Show` 里，
/// 于是 `self.dialog` 永久占位，之后所有「打开文件 / 打开文件夹」都被挡掉。
/// 这里显式初始化 STA，并在返回后配对 `CoUninitialize`。
fn with_sta<F>(run: F) -> Option<PathBuf>
where
    F: FnOnce() -> Option<PathBuf>,
{
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
        };

        let hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let picked = run();
        if hr >= 0 {
            CoUninitialize();
        }
        picked
    }
    #[cfg(not(windows))]
    {
        run()
    }
}

/// 让 Windows 自绘的标题栏跟随应用的深浅色。
///
/// GPUI 只画客户区，标题栏由 DWM 画，默认恒为浅色；深色主题下会顶上一条
/// 白边，割裂得厉害。`DWMWA_USE_IMMERSIVE_DARK_MODE` 在 Win10 1903+ 可用，
/// 老系统上调用失败也没有副作用，直接忽略。
fn sync_native_chrome(window: &mut Window, kind: UiTheme) {
    let Some(hwnd) = window_hwnd(window) else {
        return;
    };

    let hwnd = hwnd as windows_sys::Win32::Foundation::HWND;
    let (caption, border, text) = look::window_frame(kind);
    let dark = kind.is_dark();

    // DWM 的四个属性都是 4 字节整数；COLORREF 是 0x00BBGGRR，
    // 和别处用的 0xRRGGBB 差一次字节序，必须转。
    let colorref = |rgb: u32| -> i32 {
        let (r, g, b) = ((rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF);
        ((b << 16) | (g << 8) | r) as i32
    };

    let immersive: i32 = i32::from(dark);
    let caption = colorref(caption);
    let border = colorref(border);
    let text = colorref(text);

    // 这些属性 Win11 才有；Win10 上调用返回失败，不影响任何东西。
    unsafe {
        use windows_sys::Win32::Graphics::Dwm::*;
        let set = |attribute: DWMWINDOWATTRIBUTE, value: &i32| {
            DwmSetWindowAttribute(
                hwnd,
                attribute as u32,
                value as *const i32 as *const core::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
        };
        set(DWMWA_USE_IMMERSIVE_DARK_MODE, &immersive);
        set(DWMWA_CAPTION_COLOR, &caption);
        set(DWMWA_BORDER_COLOR, &border);
        set(DWMWA_TEXT_COLOR, &text);
    }
}

/// 快捷键提示：键帽 + 说明，空状态里用来说明怎么开始。
fn kbd(theme: &Theme, keys: &str, label: &str) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(theme.colors.secondary)
                .border_1()
                .border_color(theme.colors.border)
                .text_size(px(11.0))
                .text_color(theme.colors.muted_foreground)
                .child(keys.to_string()),
        )
        .child(
            div()
                .text_sm()
                .text_color(theme.colors.muted_foreground)
                .child(label.to_string()),
        )
        .into_any_element()
}

/// 左栏导航项：高 32，活动项用 2px 朱红竖条 + 面板底色标出来。
fn settings_nav_item(
    theme: &Theme,
    entity: &Entity<RustOpenApp>,
    page: SettingsPage,
    active: bool,
) -> AnyElement {
    let entity = entity.clone();
    div()
        .id(format!("settings-tab-{}", page.label()))
        .h(px(32.0))
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .rounded_md()
        .cursor_pointer()
        .when(active, |this| this.bg(theme.colors.list_active))
        .hover(|this| this.bg(theme.colors.list_hover))
        .child(
            div()
                .w(px(2.0))
                .h(px(16.0))
                .rounded_sm()
                .when(active, |this| this.bg(theme.colors.accent)),
        )
        .child(
            div()
                .text_sm()
                .when(active, |this| this.text_color(theme.colors.foreground))
                .child(page.label()),
        )
        .on_click(move |_, _, cx| {
            entity.update(cx, |app, cx| {
                if app.settings_page != page {
                    app.settings_page = page;
                    cx.notify();
                }
            });
        })
        .into_any_element()
}

/// 「默认程序」这一行的说明：Windows 的默认程序是系统决定的事，我们只能注册
/// 能力、把用户送到设置页，然后把实际生效的结果读回来给用户看。
fn default_app_hint() -> String {
    let (own, total) = crate::shellmenu::own_count();
    if own == 0 {
        return format!("{total} 个扩展名，当前都不是 RustOpen");
    }
    if own == total {
        return format!("{total} 个扩展名全部由 RustOpen 打开");
    }
    format!("已接管 {total} 个里的 {own} 个（其余归别的程序）")
}

/// 一组设置：一张卡片，行与行之间插一条 1px 细线，行自己不带边框。
fn settings_group(
    theme: &Theme,
    title: Option<&'static str>,
    rows: Vec<AnyElement>,
) -> AnyElement {
    let mut card = div()
        .rounded_md()
        .border_1()
        .border_color(theme.colors.border)
        .overflow_hidden()
        .flex()
        .flex_col();

    if let Some(title) = title {
        card = card.child(
            div()
                .px_3()
                .py_2()
                .bg(theme.colors.muted)
                .text_xs()
                .text_color(theme.colors.muted_foreground)
                .child(title),
        );
        if !rows.is_empty() {
            card = card.child(div().h(px(1.0)).flex_shrink_0().bg(theme.colors.border));
        }
    }

    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            card = card.child(div().h(px(1.0)).flex_shrink_0().bg(theme.colors.border));
        }
        card = card.child(row);
    }

    card.into_any_element()
}

/// 一行设置：左边「标签 + 一句解释」，右边控件。
fn settings_row(
    theme: &Theme,
    label: &'static str,
    desc: Option<SharedString>,
    control: impl IntoElement,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .min_h(px(44.0))
        .px_3()
        .py_2()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap(px(1.0))
                .min_w_0()
                .child(
                    div()
                        .text_sm()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(label),
                )
                .when_some(desc, |this, desc| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .max_w(px(268.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(desc),
                    )
                }),
        )
        .child(div().flex_shrink_0().flex().items_center().child(control))
        .into_any_element()
}

/// 开关行：Switch 只负责写一个字段，保存与重绘集中在这里。
fn settings_switch(
    id: &'static str,
    entity: &Entity<RustOpenApp>,
    on: bool,
    change: fn(&mut RustOpenApp, bool),
) -> Switch {
    let entity = entity.clone();
    Switch::new(id)
        .checked(on)
        .on_click(move |checked: &bool, window, cx| {
            entity.update(cx, |app, cx| {
                change(app, *checked);
                app.update_settings(window, cx);
            });
        })
}

/// 互斥选项：分段按钮。索引 → 值由调用方决定。
fn segmented<F>(
    theme: &Theme,
    id: &'static str,
    entity: &Entity<RustOpenApp>,
    labels: &[&'static str],
    selected: usize,
    apply: F,
) -> AnyElement
where
    F: Fn(&mut RustOpenApp, usize) + 'static,
{
    // 分段控件自己画：ButtonGroup 的选中态只写无障碍信息，视觉上分不出选谁。
    // 轨道用 muted 底，选中项用朱红实心块，两个主题下都一眼看清。
    let entity = entity.clone();
    let apply = std::rc::Rc::new(apply);
    let mut track = div()
        .flex()
        .items_center()
        .gap(px(2.0))
        .p(px(2.0))
        .flex_shrink_0()
        .rounded_md()
        .border_1()
        .border_color(theme.colors.border)
        .bg(theme.colors.muted);
    for (index, label) in labels.iter().enumerate() {
        let is_on = selected == index;
        let entity = entity.clone();
        let apply = apply.clone();
        track = track.child(
            div()
                .id(format!("{id}-{index}"))
                .h(px(24.0))
                .px_2()
                .min_w(px(40.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .cursor_pointer()
                .text_xs()
                .when(is_on, |this| {
                    this.bg(theme.colors.accent)
                        .text_color(theme.colors.accent_foreground)
                })
                .when(!is_on, |this| {
                    this.text_color(theme.colors.muted_foreground)
                        .hover(|this| this.text_color(theme.colors.foreground))
                })
                .child(*label)
                .on_click(move |_, window, cx| {
                    entity.update(cx, |app, cx| {
                        apply(app, index);
                        app.update_settings(window, cx);
                    });
                }),
        );
    }
    track.into_any_element()
}

/// 配色单选项：左侧活动点 + 名称，右侧真实色板缩略。
fn settings_choice(
    theme: &Theme,
    entity: &Entity<RustOpenApp>,
    id: String,
    label: &'static str,
    selected: bool,
    preview: AnyElement,
    apply: impl Fn(&mut RustOpenApp) + 'static,
) -> AnyElement {
    let click = id.clone();
    let entity = entity.clone();
    div()
        .id(click)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .min_h(px(44.0))
        .px_3()
        .py_2()
        .cursor_pointer()
        .when(selected, |this| this.bg(theme.colors.list_active))
        .hover(|this| this.bg(theme.colors.list_hover))
        .child(
            div()
                .w(px(14.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.colors.accent)
                        .child(if selected { "✓" } else { "" }),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(div().text_sm().child(label)),
        )
        .child(div().flex_shrink_0().child(preview))
        .on_click(move |_, window, cx| {
            entity.update(cx, |app, cx| {
                apply(app);
                app.update_settings(window, cx);
            });
        })
        .into_any_element()
}

/// 代码配色的色板：底色 / 正文 / 关键字 / 字符串。
/// 配色速览里的一枚色块：色卡 + 名称，用来一句话看懂当前主题。
fn palette_chip(theme: &Theme, label: &'static str, color: Hsla) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .gap_1()
        .child(
            div()
                .h(px(28.0))
                .w_full()
                .rounded_sm()
                .border_1()
                .border_color(theme.colors.border)
                .bg(color),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.colors.muted_foreground)
                .child(label),
        )
        .into_any_element()
}

fn code_swatch(theme: &Theme, colors: [u32; 4]) -> AnyElement {
    div()
        .w(px(56.0))
        .h(px(26.0))
        .flex_shrink_0()
        .flex()
        .rounded_sm()
        .overflow_hidden()
        .border_1()
        .border_color(theme.colors.border)
        .child(div().flex_1().bg(rgb(colors[0])))
        .child(div().w(px(10.0)).bg(rgb(colors[1])))
        .child(div().w(px(10.0)).bg(rgb(colors[2])))
        .child(div().w(px(10.0)).bg(rgb(colors[3])))
        .into_any_element()
}

/// 快捷键表的一行：动作名在左，键帽在右。
fn shortcut_row(theme: &Theme, label: &'static str, keys: &'static [&'static str]) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .min_h(px(40.0))
        .px_3()
        .py_2()
        .child(div().text_sm().child(label))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(3.0))
                .children(keys.iter().map(|key| keycap(theme, *key))),
        )
        .into_any_element()
}

fn keycap(theme: &Theme, keys: &str) -> AnyElement {
    div()
        .px_1()
        .py(px(1.0))
        .rounded_sm()
        .border_1()
        .border_color(theme.colors.border)
        .bg(theme.colors.secondary)
        .text_xs()
        .text_color(theme.colors.muted_foreground)
        .child(keys.to_string())
        .into_any_element()
}

fn stepper(
    id: &'static str,
    entity: &Entity<RustOpenApp>,
    value: f32,
    min: f32,
    max: f32,
    set: fn(&mut RustOpenApp, f32),
) -> AnyElement {
    let entity_down = entity.clone();
    let entity_up = entity.clone();
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            Button::new(format!("{id}-down"))
                .label("−")
                .small()
                .on_click(move |_, window, cx| {
                    entity_down.update(cx, |app, cx| {
                        let next = (value - 0.5).clamp(min, max);
                        set(app, next);
                        app.update_settings(window, cx);
                    });
                }),
        )
        .child(div().w(px(36.0)).text_sm().child(format!("{value:.1}")))
        .child(
            Button::new(format!("{id}-up"))
                .label("+")
                .small()
                .on_click(move |_, window, cx| {
                    entity_up.update(cx, |app, cx| {
                        let next = (value + 0.5).clamp(min, max);
                        set(app, next);
                        app.update_settings(window, cx);
                    });
                }),
        )
        .into_any_element()
}

/// 棋盘格：直接画方块，不依赖任何贴图资源。
fn checkerboard() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |bounds, _, window, _cx| {
            let cell = px(16.0);
            let cols = (bounds.size.width / cell).ceil() as i32;
            let rows = (bounds.size.height / cell).ceil() as i32;
            for y in 0..rows {
                for x in 0..cols {
                    if (x + y) % 2 == 0 {
                        continue;
                    }
                    let origin = bounds.origin + point(cell * x as f32, cell * y as f32);
                    let cell_bounds = Bounds {
                        origin,
                        size: size(cell, cell),
                    };
                    window.paint_quad(fill(cell_bounds, rgb(0xE7E9EE)));
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn truncate_path(path: &str, max: usize) -> String {
    let path = path
        .strip_prefix(r"\\?\")
        .or_else(|| path.strip_prefix(r"\\.\"))
        .unwrap_or(path);
    let count = path.chars().count();
    if count <= max {
        return path.to_string();
    }
    let head: String = path.chars().take(max / 2 - 1).collect();
    let tail: String = path.chars().skip(count - (max / 2 - 1)).collect();
    format!("{head}…{tail}")
}


/// 二进制文件判定：`open_path` 与 `reload_active` 必须用同一份，否则会出现
/// 「打开时只读、重新载入后变可写」。读不出来就当文本，交给后面的解码去判。
fn looks_binary_file(path: &Path) -> bool {
    use std::io::Read as _;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 8192];
    match file.read(&mut buf) {
        Ok(read) => io::looks_binary(&buf[..read]),
        Err(_) => false,
    }
}

/// 名字结尾连续出现的 ASCII 字母（小写化），用于识别「扩展名粘在名字后面」的文件。
fn trailing_letters(name: &str) -> String {
    name.chars()
        .rev()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<Vec<char>>()
        .into_iter()
        .rev()
        .collect::<String>()
        .to_ascii_lowercase()
}

/// 新建空白文档的默认名字：`空白-1`、`空白-2`……
/// 取已有编号的最大值 + 1，所以关掉一个再新建不会重号。
fn next_untitled_title<'a>(titles: impl Iterator<Item = &'a str>) -> String {
    let mut max = 0usize;
    for title in titles {
        let rest = match title.strip_prefix("空白-").or_else(|| title.strip_prefix("未命名-")) {
            Some(rest) => rest,
            None => continue,
        };
        if let Ok(n) = rest.parse::<usize>() {
            max = max.max(n);
        }
    }
    format!("空白-{}", max + 1)
}

/// 点关闭按钮时该做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseAction {
    /// 真退出进程（菜单「退出」/ Ctrl+Q，或用户关掉了后台常驻）。
    Quit,
    /// 只最小化窗口，进程继续跑，全局热键照样有效。
    Minimize,
}

fn close_action(quitting: bool, run_in_background: bool) -> CloseAction {
    if quitting || !run_in_background {
        CloseAction::Quit
    } else {
        CloseAction::Minimize
    }
}

#[cfg(test)]
mod language_tests {
    use super::trailing_letters;

    #[test]
    fn picks_letters_stuck_to_the_end_of_a_name() {
        assert_eq!(trailing_letters("综合体检-税务风险通用版json"), "json");
        assert_eq!(trailing_letters("notes.md"), "md");
        assert_eq!(trailing_letters("README"), "readme");
        assert_eq!(trailing_letters("2026-12-04"), "");
    }

    #[test]
    fn untitled_titles_count_up() {
        use super::next_untitled_title;
        let none: Vec<&str> = Vec::new();
        assert_eq!(next_untitled_title(none.into_iter()), "空白-1");
        assert_eq!(
            next_untitled_title(["空白-1", "demo.rs", "空白-2"].into_iter()),
            "空白-3"
        );
        // 关掉 2 号后再新建：仍然接着最大编号往下走，不重号。
        assert_eq!(next_untitled_title(["空白-1", "空白-3"].into_iter()), "空白-4");
        // 兼容旧版本留下的名字。
        assert_eq!(next_untitled_title(["未命名-1"].into_iter()), "空白-2");
    }

    #[test]
    fn closing_the_window_only_minimizes() {
        use super::{CloseAction, close_action};
        // 默认设置：点关闭按钮只收起，热键继续活着。
        assert_eq!(close_action(false, true), CloseAction::Minimize);
        // 菜单「退出」/ Ctrl+Q 才是真退出。
        assert_eq!(close_action(true, true), CloseAction::Quit);
        // 用户明确关掉后台常驻，就照旧关窗即退。
        assert_eq!(close_action(false, false), CloseAction::Quit);
        assert_eq!(close_action(true, false), CloseAction::Quit);
    }
}





















