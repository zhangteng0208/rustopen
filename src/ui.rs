//! GPUI Kit 版界面：标签 / 工具栏 / 编辑器 / Markdown 与图片预览 / 设置面板。
//!
//! 设计原则：
//! - 编辑器与滚动都由 GPUI Kit 的 `EditorState` 提供（自带行号、折叠、tree-sitter 高亮）；
//! - 应用自身只负责 chrome（工具栏、标签条、状态栏）与设置；
//! - 界面外观固定为 SpaceX 夜间设计：纯黑画布、冷白文字、1px 发丝线、4px 圆角（见 look.rs）；
//! - 设置 →「外观」只保留代码语法高亮配色（CodeTheme），不再提供界面主题模式；
//! - 任何会写盘的操作都必须先确认「这份内容确实能被无损写回」。

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::assets::IconName;
use gpui_kit::base::{
    v_virtual_list, InteractiveElementExt as _, ScrollableMask, Scrollbar, ScrollbarMode,
    VirtualListScrollHandle,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::highlighter::{HighlightTheme, SyntaxHighlighter};
use gpui_kit::component::input::{
    Editor, EditorState, InputEvent, OverviewRulerDecoration, OverviewRulerDecorationCollection,
    OverviewRulerLane, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, TabSize,
};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::text::markdown;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::Size;
use gpui_kit::component::{ActiveTheme, Icon, IndexPath, Rope, Sizable, Theme, ThemeMode};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::codetheme;
use crate::commands;
use crate::fmt;
use crate::folder::FolderTree;
use crate::fonts;
use crate::hotkey::GlobalHotkey;
use crate::image_view::{
    image_layout, max_scroll, thumb_geometry, zoom_at_viewport_center, zoom_by_wheel, ScrollAxis,
    ScrollDrag, ThumbGeometry, MAX_ZOOM, MIN_ZOOM,
};
use crate::io::{self, Encoding, Eol};
use crate::look;
use crate::outline::{self, OutlineItem};
use crate::search::SearchState;
use crate::session::Session;
use crate::settings::{CodeTheme, ImageBackdrop, Settings};
use crate::single_instance::Instance;
use crate::update;
use crate::workspace::{self, ReadingStore, RecoveryStore};

#[path = "compare_ui.rs"]
mod compare_ui;

/// 标签始终排成一行；放不下时横向滚动，把全部空间留给标签。
const TAB_ROW_HEIGHT: f32 = 34.0;
/// 横向滚动条单独占一条，不覆盖标签文字和关闭按钮；仅溢出时出现。
const TAB_SCROLLBAR_HEIGHT: f32 = 12.0;
/// 单个标签的最大宽度，避免长文件名把一行占满；超出部分省略，悬停看完整路径。
const TAB_MAX_WIDTH: f32 = 240.0;
/// 自绘标题栏与 RustShell 使用同一套比例：64px 高、纯黑底、底部一根发丝线。
const TITLE_BAR_HEIGHT: f32 = 64.0;
/// 左侧标识跨满字标与副标题两行，高度等于两行行高之和。
const TITLE_BAR_WORDMARK_HEIGHT: f32 = 27.0;
const TITLE_BAR_SUBTITLE_HEIGHT: f32 = 11.0;
const TITLE_BAR_LOGO_SIZE: f32 = TITLE_BAR_WORDMARK_HEIGHT + TITLE_BAR_SUBTITLE_HEIGHT;
const TITLE_BAR_LOGO_GAP: f32 = 8.0;
/// 品牌列固定宽度，菜单的起始位置和下拉层的锚点因此可以共用一组常量。
const TITLE_BAR_BRAND_WIDTH: f32 = 152.0 + TITLE_BAR_LOGO_SIZE + TITLE_BAR_LOGO_GAP;
const TITLE_BAR_MENU_LEFT: f32 = 223.0 + TITLE_BAR_LOGO_SIZE + TITLE_BAR_LOGO_GAP;
/// 窄窗口只收起右侧查找按钮，品牌、菜单、设置与三个窗口按钮始终可用。
const TITLE_BAR_SEARCH_MIN_WIDTH: f32 = 620.0;

/// 标题栏内嵌从仓库主稿导出的官方标识：原比例、原色，高度跟随两行行高。
static TITLE_BAR_LOGO: std::sync::LazyLock<std::sync::Arc<gpui_kit::Image>> =
    std::sync::LazyLock::new(|| {
        std::sync::Arc::new(gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Png,
            include_bytes!("../brand/png/rustopen-38.png").to_vec(),
        ))
    });

#[derive(Clone, Copy, PartialEq)]
enum DocKind {
    Code,
    Markdown,
    Image,
    Pdf,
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
            Self::Appearance => "界面外观固定 · 只选代码高亮配色",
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
    CompareFiles,
    /// 选一个装着 .ttf/.otf 的目录，作为额外字体来源。
    FontDir,
    SaveAs(usize),
}

enum PendingAction {
    Open(PathBuf),
    FontDir(PathBuf),
    SaveAsTo(usize, PathBuf),
    CompareFile(PathBuf),
}

#[derive(Clone)]
enum PaletteEntry {
    Command(usize),
    Tab(usize),
    File(PathBuf),
    Outline(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PaletteMode {
    Commands,
    QuickOpen,
    Goto,
    Outline,
}

/// Markdown 预览交给渲染器的文本。路径改写与解析都只在文档内容或基目录变化时发生。
struct PreviewCache {
    source: SharedString,
    base: Option<PathBuf>,
    body: SharedString,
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
    /// 上次成功读/写磁盘时的文本。撤销回这一份内容后自动恢复“未修改”。
    clean_text: SharedString,
    dirty: bool,
    encoding: Encoding,
    eol: Eol,
    read_only: bool,
    /// 磁盘上的文件比内存里的新（外部修改）。
    stale: bool,
    zoom: f32,
    /// 离开标签时记住的逻辑选区；切回来只恢复选择，不重新解析文件。
    selection: std::ops::Range<usize>,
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
    preview: Option<PreviewCache>,
    mtime: Option<SystemTime>,
    /// 乐观并发基线：保存前磁盘仍等于这份快照才允许覆盖。
    disk_stamp: Option<io::DiskStamp>,
    /// 未保存快照的稳定标识；已命名文件使用 `file:<key>`，未命名用随机代编号。
    recovery_id: String,
    /// 查找命中的底色块。跟着 editor 走：编辑器被重建后集合失效，必须置回
    /// `None` 让下次查找重新创建。
    find_marks: Option<RangeDecorationCollection>,
    /// 滚动条上的命中刻度，同样跟着 editor 走。
    find_ruler: Option<OverviewRulerDecorationCollection>,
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
                (
                    (w as f32 * zoom).max(32.0) + 48.0,
                    (h as f32 * zoom).max(32.0) + 48.0,
                )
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
            DocKind::Code | DocKind::Markdown => (0.0, 0.0),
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
    /// 已经注册到 GPUI 的目录字体：路径 →（家族名，字节数）。重扫复用这些
    /// 常驻内存的缓冲区，新增字重时才读盘注册，避免每次点击都泄漏一份。
    loaded_font_files: std::collections::HashMap<PathBuf, (String, u64)>,
    loaded_font_bytes: u64,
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
    /// 命令与已打开标签的统一入口；中文输入走同一套 Editor 管线。
    command_input: Entity<EditorState>,
    palette_open: bool,
    palette_query: String,
    palette_selected: usize,
    palette_confirm: bool,
    palette_mode: PaletteMode,
    outline_open: bool,
    pending_close: bool,
    /// 待关闭的标签下标，按升序保存；每次从末尾取出，先删右侧，避免下标失效。
    pending_close_tabs: Vec<usize>,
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
    folder_scroll: VirtualListScrollHandle,
    folder_input: Entity<EditorState>,
    folder_scan: Option<Receiver<FolderTree>>,
    folder_width: f32,
    folder_keyboard: bool,
    /// 后台 PDF 渲染任务：(文档 key, 结果通道)。
    pdf_jobs: Vec<(
        String,
        std::sync::mpsc::Receiver<Result<crate::pdf::RenderedPdf, String>>,
    )>,
    /// 图片 / PDF 视图的可视区尺寸，render 时更新，用于滚动范围与「适应」计算。
    viewport_w: f32,
    viewport_h: f32,
    /// 正在拖动的图片滚动条；仅图片视图会设置它。
    image_scroll_drag: Option<ScrollDrag>,
    /// 标签行的横向滚动位置；标签多到放不下时由底部独立滚动条和外层滚轮驱动。
    tab_scroll: ScrollHandle,
    /// 上一帧布局测得标签是否溢出；它决定是否显示独立滚动条。
    tabs_overflow: bool,
    /// 上一帧标签栏宽度；窗口缩放后把当前标签重新滚到完整可见的位置。
    tab_viewport_width: f32,
    /// 新建、打开、切换或关闭标签后，下一帧把当前标签完整滚入可视区。
    reveal_active_tab: bool,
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
    /// 保存撞到外部修改时等待用户决定：重新载入、另存为或明确覆盖。
    save_conflict: Option<usize>,
    /// 全部替换命中安全上限时暂存原文，等待用户明确确认全量扫描。
    replace_confirm: Option<String>,
    /// 系统托盘图标；仅在「关闭窗口后留在后台」启用时存在。
    tray: Option<crate::tray::Tray>,
    /// 托盘菜单点了退出：下一帧借窗口完成未保存内容的确认。
    pending_quit_from_tray: bool,
    tray_tip: String,
    /// 第一次点击窗口关闭按钮时的后台驻留选择。
    close_hint: bool,
    /// 最近访问过、可供 Alt+Left 返回的标签；只保存本次运行期的导航历史。
    tab_back: Vec<usize>,
    /// 本次运行的操作反馈；即使浮条消失，也能重新查看最近做了什么、是否失败。
    activity: std::collections::VecDeque<(Instant, String)>,
    show_activity: bool,
    compare: compare_ui::CompareState,
    reading: ReadingStore,
    recovery: RecoveryStore,
    recovery_dirty: bool,
    last_recovery_at: Instant,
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
        let command_input = cx.new(|cx| {
            let mut state = EditorState::new(window, cx);
            state.set_line_number(false, window, cx);
            state.set_soft_wrap(true, window, cx);
            state.set_searchable(false, cx);
            state
        });
        let folder_input = cx.new(|cx| {
            let mut state = EditorState::new(window, cx);
            state.set_line_number(false, window, cx);
            state.set_soft_wrap(true, window, cx);
            state.set_searchable(false, cx);
            state
        });
        let reading = ReadingStore::load();
        let startup_active = reading.active.clone().or_else(|| {
            settings
                .restore_session
                .then(|| session.open.get(session.active).cloned())
                .flatten()
        });
        let recovery = RecoveryStore::load();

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
            loaded_font_files: std::collections::HashMap::new(),
            loaded_font_bytes: 0,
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
            command_input,
            palette_open: false,
            palette_query: String::new(),
            palette_selected: 0,
            palette_confirm: false,
            palette_mode: PaletteMode::Commands,
            outline_open,
            pending_close: false,
            pending_close_tabs: Vec::new(),
            quitting: false,
            pending_open: Vec::new(),
            pending_binary: None,
            binary_bypass: None,
            last_autosave: Instant::now(),
            last_external_check: Instant::now(),
            folder: None,
            folder_scroll: VirtualListScrollHandle::new(),
            folder_input,
            folder_scan: None,
            folder_width: 280.0,
            folder_keyboard: false,
            pdf_jobs: Vec::new(),
            viewport_w: 0.0,
            viewport_h: 0.0,
            image_scroll_drag: None,
            tab_scroll: ScrollHandle::new(),
            tabs_overflow: false,
            tab_viewport_width: 0.0,
            reveal_active_tab: false,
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
            save_conflict: None,
            replace_confirm: None,
            tray: None,
            pending_quit_from_tray: false,
            tray_tip: String::new(),
            close_hint: false,
            tab_back: Vec::new(),
            activity: std::collections::VecDeque::new(),
            show_activity: false,
            compare: compare_ui::CompareState::default(),
            reading,
            recovery,
            recovery_dirty: false,
            last_recovery_at: Instant::now(),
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
        let command_input = app.command_input.clone();
        cx.observe(&command_input, |app, _, cx| {
            if !app.palette_open {
                return;
            }
            let query = app.command_input.read(cx).value().to_string();
            if query != app.palette_query {
                app.palette_query = query;
                app.palette_selected = 0;
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&command_input, |app, _, event: &InputEvent, cx| {
            if app.palette_open && matches!(event, InputEvent::PressEnter { .. }) {
                // 输入管线可能吞掉回车；借用结束后的 render 再执行当前选择。
                app.palette_confirm = true;
                cx.notify();
            }
        })
        .detach();
        let folder_input = app.folder_input.clone();
        cx.observe(&folder_input, |app, _, cx| {
            let query = app.folder_input.read(cx).value().to_string();
            if let Some(folder) = app.folder.as_mut() {
                if folder.filter != query {
                    folder.set_filter(&query);
                    cx.notify();
                }
            }
        })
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
        if let Some(path) = startup_active {
            if let Some(index) = app.docs.iter().position(|doc| {
                doc.path
                    .as_deref()
                    .is_some_and(|open| Self::canonical_key(open) == Self::canonical_key(&path))
            }) {
                app.activate_tab(index, false, window, cx);
            }
        }
        let recovered = app.recovery.entries.clone();
        for entry in recovered.into_iter().rev() {
            app.new_blank(window, cx);
            let text = entry.text.clone();
            if let Some(editor) = app.docs.get(app.active).and_then(|doc| doc.editor.clone()) {
                editor.update(cx, |state, cx| state.set_value(text.clone(), window, cx));
            }
            if let Some(doc) = app.docs.get_mut(app.active) {
                doc.title = format!("恢复 · {}", entry.title);
                doc.text = SharedString::from(entry.text);
                doc.clean_text = SharedString::default();
                doc.dirty = true;
                doc.recovery_id = entry.id;
                doc.chars = doc.text.chars().count();
                doc.lines = doc.text.lines().count().max(1);
            }
        }
        if !app.recovery.entries.is_empty() {
            app.notify_message(
                format!(
                    "已恢复 {} 份未保存草稿；请确认内容后另存为文件",
                    app.recovery.entries.len()
                ),
                cx,
            );
        }
        app.recovery_dirty = false;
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
                        self.update_note = format!(
                            "已更新到 {}，但自动重启失败（{err}），请手动重开",
                            staged.version
                        );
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

    fn start_ticker(&mut self, cx: &mut Context<Self>) {
        self._ticker = cx.spawn(async move |this, cx| loop {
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
    /// 按家族扫描整个目录，新增家族在重扫时增量注册，已有字重不重复占内存。
    fn apply_font_dir(&mut self, cx: &mut Context<Self>) {
        let mut extras = Vec::new();
        let dir = self.settings.font_dir.trim().to_string();
        if dir.is_empty() {
            self.extra_fonts.clear();
            self.refresh_mono_fonts(cx);
            return;
        }

        let catalog = fonts::catalog(std::path::Path::new(&dir));
        if catalog.is_empty() {
            self.extra_fonts.clear();
            crate::logging::warn(&format!("字体目录里没有可用的 .ttf/.otf：{dir}"));
            self.refresh_mono_fonts(cx);
            return;
        }

        let mut additions = Vec::new();
        let mut staged: Vec<(PathBuf, String, u64)> = Vec::new();
        for face in catalog {
            if let Some((family, _)) = self.loaded_font_files.get(&face.path) {
                if !extras
                    .iter()
                    .any(|name: &String| name.eq_ignore_ascii_case(family))
                {
                    extras.push(family.clone());
                }
                continue;
            }
            let remaining = fonts::MAX_DIR_BYTES.saturating_sub(self.loaded_font_bytes);
            if face.bytes > remaining {
                crate::logging::warn(&format!(
                    "字体目录预算不足，跳过 {}（需要 {} 字节，剩余 {} 字节）",
                    face.family, face.bytes, remaining
                ));
                continue;
            }
            match std::fs::read(&face.path) {
                Ok(bytes) => {
                    let actual = bytes.len() as u64;
                    if actual > remaining {
                        crate::logging::warn(&format!(
                            "字体文件大小超过预算，跳过 {}",
                            face.family
                        ));
                        continue;
                    }
                    // DirectWrite 的内存字体引用不复制数据：缓冲一旦释放，
                    // 字体文件就失效（选择时静默回退到系统字体）。这里故意
                    // 泄漏成 &'static [u8]，让字体在整个进程生命周期内有效。
                    let leaked: &'static [u8] = Box::leak(bytes.into_boxed_slice());
                    additions.push(std::borrow::Cow::Borrowed(leaked));
                    staged.push((face.path, face.family, actual));
                }
                Err(error) => {
                    crate::logging::warn(&format!("读取字体失败 {}：{error}", face.path.display()))
                }
            }
        }
        if additions.is_empty() {
            self.extra_fonts = extras;
            self.refresh_mono_fonts(cx);
            return;
        }

        match cx.text_system().add_fonts(additions) {
            Ok(()) => {
                let mut added = Vec::new();
                for (path, family, bytes) in staged {
                    self.loaded_font_files.insert(path, (family.clone(), bytes));
                    self.loaded_font_bytes = self.loaded_font_bytes.saturating_add(bytes);
                    if !extras
                        .iter()
                        .any(|name: &String| name.eq_ignore_ascii_case(&family))
                    {
                        extras.push(family.clone());
                    }
                    added.push(family);
                }
                crate::logging::info(&format!(
                    "已载入字体目录 {dir}：新增 {} 个家族（{}）",
                    added.len(),
                    added.join(", ")
                ));
            }
            Err(error) => {
                crate::logging::warn(&format!("载入字体失败：{error}"));
                self.notify_message(format!("载入字体失败：{error}"), cx);
            }
        }
        self.extra_fonts = extras;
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
                let state =
                    cx.new(|cx| SelectState::new(initial, index, window, cx).searchable(true));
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
        self.notify_message(
            format!("已恢复「{}」的默认值", self.settings_page.label()),
            cx,
        );
        cx.notify();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;

        if let Some(receiver) = &self.folder_scan {
            match receiver.try_recv() {
                Ok(tree) => {
                    let count = tree.entries.len();
                    let truncated = tree.truncated();
                    let mut tree = tree;
                    tree.set_filter(&self.folder_input.read(cx).value().to_string());
                    self.folder = Some(tree);
                    self.folder_scan = None;
                    self.notify_message(
                        if truncated {
                            format!(
                                "后台目录读取完成：前 {count} 项，已达数量上限，可输入关键字过滤"
                            )
                        } else {
                            format!("后台目录读取完成：{count} 项；输入过滤，F6 聚焦，F5 刷新")
                        },
                        cx,
                    );
                    changed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.folder_scan = None;
                    self.notify_message("后台读取目录失败；可重试或换一个目录".to_string(), cx);
                    changed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }

        // 托盘线程只传事件；恢复/退出涉及 GPUI 状态时仍回到主线程处理。
        while let Some(command) = self.tray.as_ref().and_then(|tray| tray.try_recv()) {
            match command {
                crate::tray::TrayCommand::ToggleShow => {
                    crate::wake::toggle_window_async(self.hwnd);
                }
                crate::tray::TrayCommand::OpenFile => {
                    self.wake_window(cx);
                    self.choose_open(cx);
                }
                crate::tray::TrayCommand::Settings => {
                    self.wake_window(cx);
                    self.open_settings(cx);
                }
                crate::tray::TrayCommand::Quit => {
                    self.quitting = true;
                    self.pending_quit_from_tray = true;
                    self.wake_window(cx);
                }
            }
            changed = true;
        }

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
                if self.docs[index].dirty
                    && self.docs[index].path.is_some()
                    && self.save_conflict != Some(index)
                {
                    self.save_doc(index, cx);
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

        if self.poll_compare(cx) {
            changed = true;
        }
        // 未保存内容每两秒落一份有界快照；主写入仍在保存命令，恢复副本独立存放。
        if self.recovery_dirty && self.last_recovery_at.elapsed() >= Duration::from_secs(2) {
            self.flush_recovery();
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

        if let Some((kind, receiver)) = self.dialog.take() {
            match receiver.try_recv() {
                Ok(Some(path)) => {
                    match kind {
                        DialogKind::OpenFile | DialogKind::OpenFolder => {
                            self.pending_actions.push(PendingAction::Open(path));
                        }
                        DialogKind::FontDir => {
                            self.pending_actions.push(PendingAction::FontDir(path));
                        }
                        DialogKind::CompareFiles => {
                            self.pending_actions.push(PendingAction::CompareFile(path));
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
        // 外观固定为 SpaceX 夜间设计：黑画布、白字、发丝线。主题模式已取消，
        // 这里没有分支；用户能选的只有代码语法配色（self.settings.code_theme）。
        Theme::change(ThemeMode::Dark, Some(window), cx);

        // 走 `Theme::update` 而不是 `global_mut`，否则 colors / tokens / base
        // 三份拷贝会各走各的（滚动条、画布背景会留在旧配色）。
        Theme::update(cx, |theme| {
            look::apply(theme);

            theme.mono_font_family = self.settings.mono_font.clone().into();
            theme.mono_font_size = px(self.settings.mono_size);
            theme.font_family = self.settings.ui_font.clone().into();
            theme.font_size = px(self.settings.ui_size);

            // 强调即白：选中块、主按钮压白底，字换黑。
            let accent: Hsla = rgb(look::ACCENT).into();
            let accent_hover: Hsla = rgb(look::ACCENT_HOVER).into();
            let accent_active: Hsla = rgb(look::ACCENT_ACTIVE).into();
            let on_accent: Hsla = rgb(look::ACCENT_FOREGROUND).into();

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
            // 选区只是白色的一层淡影，不抢文字。
            theme.colors.selection = Hsla { a: 0.28, ..accent };

            // 代码配色是独立选择：无论选哪套，都在近黑界面里按深色变体渲染。
            let json = codetheme::theme_json(self.settings.code_theme, true);
            if let Ok(highlight) = serde_json::from_str::<HighlightTheme>(&json) {
                theme.highlight_theme = std::sync::Arc::new(highlight);
            }
        });

        // 原生标题栏默认按系统主题走，这里钉成深色 + 近黑标题栏。
        sync_native_chrome(window);
    }
    fn update_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.sanitize();
        if let Err(err) = self.settings.save() {
            self.notify_message(format!("设置保存失败：{err}"), cx);
        }
        self.apply_theme(window, cx);
        self.sync_editor_options(window, cx);
        self.outline_open = self.settings.outline_open;
        self.sync_tray();
        self.refresh_tray_tip();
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
        self.message = text.clone();
        if self
            .activity
            .front()
            .is_none_or(|(_, previous)| previous != &text)
        {
            self.activity.push_front((Instant::now(), text));
            self.activity.truncate(40);
        }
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
        crate::folder::path_key(path)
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
        if !self.docs.is_empty() {
            self.stash_reading(self.active, cx);
        }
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
            clean_text: SharedString::default(),
            dirty: false,
            encoding: Encoding::Utf8,
            eol: Eol::Lf,
            read_only: false,
            stale: false,
            zoom: 1.0,
            selection: 0..0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            pdf_pages: Vec::new(),
            pdf_note: String::new(),
            image_size: None,
            chars: 0,
            lines: 1,
            outline: Vec::new(),
            preview: None,
            mtime: None,
            disk_stamp: None,
            recovery_id: workspace::draft_id(),
            find_marks: None,
            find_ruler: None,
        });
        self.active = self.docs.len() - 1;
        self.compare.reset();
        self.reveal_active_tab = true;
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
            self.activate_tab(existing, true, window, cx);
            return;
        }

        if !path.exists() {
            self.notify_message(format!("文件不存在：{}", path.display()), cx);
            return;
        }
        self.compare.reset();

        // 拖进来/命令行给的是目录：当作工作区展开，不占标签。
        if path.is_dir() {
            self.open_folder(path, window, cx);
            return;
        }
        if !self.docs.is_empty() {
            self.stash_reading(self.active, cx);
        }

        let title = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        let lang = Self::language_for(path).to_string();
        let mtime = io::modified(path);

        if Self::is_pdf(path) {
            let saved_scroll = self
                .reading
                .get(path)
                .map_or(0.0, |spot| spot.scroll_y.max(0.0));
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
                clean_text: SharedString::default(),
                dirty: false,
                encoding: Encoding::Utf8,
                eol: Eol::Lf,
                read_only: true,
                stale: false,
                zoom: 1.0,
                selection: 0..0,
                scroll_x: 0.0,
                scroll_y: saved_scroll as f32,
                image_size: None,
                pdf_pages: Vec::new(),
                pdf_note: "正在渲染 PDF…".to_string(),
                chars: 0,
                lines: 0,
                outline: Vec::new(),
                preview: None,
                mtime,
                recovery_id: format!("file:{key}"),
                disk_stamp: io::DiskStamp::read(path),
                find_marks: None,
                find_ruler: None,
            });
            self.active = self.docs.len() - 1;
            self.reveal_active_tab = true;
            self.reading.active = Some(path.to_path_buf());
            let _ = self.reading.save();
            self.pdf_jobs.push((key, receiver));
            self.session.push_recent(path);
            self.sync_session();
            self.notify_message(format!("正在渲染 PDF：{}", path.display()), cx);
            return;
        }

        if Self::is_image(path) {
            let bytes = std::fs::read(path).unwrap_or_default();
            let saved_scroll = self
                .reading
                .get(path)
                .map_or(0.0, |spot| spot.scroll_y.max(0.0));
            self.docs.push(Doc {
                path: Some(path.to_path_buf()),
                recovery_id: format!("file:{key}"),
                key,
                title,
                kind: DocKind::Image,
                lang,
                editor: None,
                text: SharedString::default(),
                clean_text: SharedString::default(),
                dirty: false,
                encoding: Encoding::Utf8,
                eol: Eol::Lf,
                read_only: true,
                stale: false,
                zoom: 1.0,
                selection: 0..0,
                scroll_x: 0.0,
                scroll_y: saved_scroll as f32,
                pdf_pages: Vec::new(),
                pdf_note: String::new(),
                image_size: io::image_dimensions(&bytes),
                chars: 0,
                lines: 0,
                outline: Vec::new(),
                preview: None,
                mtime,
                disk_stamp: io::DiskStamp::read(path),
                find_marks: None,
                find_ruler: None,
            });
            self.active = self.docs.len() - 1;
            self.reveal_active_tab = true;
            self.reading.active = Some(path.to_path_buf());
            let _ = self.reading.save();
            self.session.push_recent(path);
            self.sync_session();
            window.focus(&self.focus, cx);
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
            recovery_id: format!("file:{key}"),
            key,
            title,
            kind,
            lang,
            editor: Some(editor.clone()),
            text: SharedString::from(decoded.text.clone()),
            clean_text: SharedString::from(decoded.text),
            dirty: false,
            encoding: decoded.encoding,
            eol: decoded.eol,
            read_only,
            stale: false,
            zoom: 1.0,
            selection: 0..0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            pdf_pages: Vec::new(),
            pdf_note: String::new(),
            image_size: None,
            chars,
            lines,
            outline,
            preview: None,
            mtime,
            disk_stamp: io::DiskStamp::read(path),
            find_marks: None,
            find_ruler: None,
        });
        if let Some(spot) = self.reading.get(path).cloned() {
            let cursor = workspace::clamp_cursor(&self.docs[self.docs.len() - 1].text, spot.cursor);
            editor.update(cx, |state, cx| {
                state.set_selected_range(cursor..cursor, cx);
                state.set_scroll_y_f64(spot.scroll_y.max(0.0), cx);
            });
            if let Some(doc) = self.docs.last_mut() {
                doc.selection = cursor..cursor;
                doc.scroll_y = spot.scroll_y.max(0.0) as f32;
            }
        }
        self.reading.active = Some(path.to_path_buf());
        let _ = self.reading.save();
        self.active = self.docs.len() - 1;
        self.reveal_active_tab = true;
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
        let chars = snapshot.chars().count();
        let lines = snapshot.lines().count().max(1);
        let doc = &mut self.docs[index];
        // Ctrl+Z 撤销回上次保存的内容后，文档应重新变成“未修改”。
        doc.dirty = snapshot != doc.clean_text;
        doc.text = snapshot;
        doc.chars = chars;
        doc.lines = lines;
        if self.outline_open {
            let lang = doc.lang.clone();
            doc.outline = outline::outline_for(&lang, &doc.text);
        }
        self.recovery_dirty = true;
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
        self.save_doc_checked(index, false, cx)
    }

    fn save_doc_checked(&mut self, index: usize, force: bool, cx: &mut Context<Self>) -> bool {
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
        if !force {
            if self.save_conflict == Some(index) {
                return false;
            }
            if doc
                .disk_stamp
                .is_some_and(|baseline| !baseline.still_matches(&path))
            {
                self.save_conflict = Some(index);
                self.notify_message(
                    format!(
                        "「{}」已被其他程序修改；请选择重新载入、另存为或覆盖",
                        doc.title
                    ),
                    cx,
                );
                cx.notify();
                return false;
            }
        }

        let bytes = io::encode(&doc.text, doc.encoding, doc.eol);
        match io::atomic_write(&path, &bytes) {
            Ok(()) => {
                let mtime = io::modified(&path);
                if let Some(doc) = self.docs.get_mut(index) {
                    doc.dirty = false;
                    doc.stale = false;
                    doc.mtime = mtime;
                    doc.disk_stamp = io::DiskStamp::read(&path);
                    doc.clean_text = doc.text.clone();
                }
                if let Some(id) = self.docs.get(index).map(|doc| doc.recovery_id.clone()) {
                    self.recovery.remove(&id);
                    let _ = self.recovery.save();
                }
                if self.save_conflict == Some(index) {
                    self.save_conflict = None;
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
                    DialogKind::OpenFile | DialogKind::CompareFiles => dialog.pick_file(),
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
        let previous_recovery = self.docs[index].recovery_id.clone();
        {
            let doc = &mut self.docs[index];
            doc.path = Some(path.clone());
            doc.key = key;
            doc.title = title;
            doc.lang = new_lang.clone();
            doc.dirty = false;
            doc.recovery_id = format!("file:{}", doc.key);
            doc.stale = false;
            doc.mtime = mtime;
            doc.clean_text = SharedString::from(text.clone());
            doc.disk_stamp = io::DiskStamp::read(&path);
            doc.kind = if new_lang == "markdown" {
                DocKind::Markdown
            } else {
                DocKind::Code
            };
        }
        self.recovery.remove(&previous_recovery);
        let _ = self.recovery.save();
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
        if self.save_conflict == Some(index) {
            self.save_conflict = None;
        }
        self.session.push_recent(&path);
        self.sync_session();
        self.notify_message(format!("已保存 {}", path.display()), cx);
        self.finish_pending_tab(index, cx);
        self.focus_active(window, cx);
    }

    fn reload_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        self.reload_index(index, window, cx, false);
    }

    fn reload_index(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        force: bool,
    ) {
        let Some(doc) = self.docs.get(index) else {
            return;
        };
        let Some(path) = doc.path.clone() else { return };
        if doc.dirty && !force {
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
        doc.text = SharedString::from(decoded.text.clone());
        doc.clean_text = SharedString::from(decoded.text);
        doc.dirty = false;
        doc.encoding = decoded.encoding;
        doc.eol = decoded.eol;
        doc.read_only = read_only;
        doc.stale = false;
        doc.mtime = mtime;
        doc.disk_stamp = io::DiskStamp::read(&path);
        doc.chars = chars;
        doc.lines = lines;
        doc.outline = outline;
        self.notify_message("已重新载入".to_string(), cx);
        self.focus_active(window, cx);
    }

    fn request_close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        self.request_close_tabs([index], cx);
    }

    /// 复制标签对应文档的完整路径；未保存的空白标签没有路径可复制。
    fn copy_tab_path(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(path) = self
            .docs
            .get(index)
            .and_then(|doc| doc.path.as_ref())
            .map(|path| path.display().to_string())
        else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
        self.notify_message(format!("已复制路径：{path}"), cx);
    }

    /// 关闭一批标签。待确认项按升序入栈、从最大的下标开始处理：
    /// 删除高位标签不会改变其余目标的下标，已保存的连续关掉，脏文档逐份确认。
    fn request_close_tabs(
        &mut self,
        indices: impl IntoIterator<Item = usize>,
        cx: &mut Context<Self>,
    ) {
        if self.pending_close || !self.pending_close_tabs.is_empty() {
            return;
        }
        let mut targets: Vec<usize> = indices
            .into_iter()
            .filter(|&index| index < self.docs.len())
            .collect();
        if targets.is_empty() {
            return;
        }
        targets.sort_unstable();
        targets.dedup();
        self.pending_close_tabs = targets;
        self.close_pending_tabs(cx);
    }

    fn close_pending_tabs(&mut self, cx: &mut Context<Self>) {
        while let Some(index) = self.pending_close_tabs.pop() {
            let Some(doc) = self.docs.get(index) else {
                continue;
            };
            if doc.dirty {
                self.pending_close_tabs.push(index);
                cx.notify();
                return;
            }
            self.close_tab_now(index, cx);
        }
    }

    fn discard_pending_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get_mut(index) else {
            return;
        };
        doc.dirty = false;
        let id = doc.recovery_id.clone();
        self.recovery.remove(&id);
        let _ = self.recovery.save();
        self.close_tab_now(index, cx);
        self.close_pending_tabs(cx);
    }

    /// 保存或重新载入解决了当前待关闭项的脏状态后，继续处理批次里的其余标签。
    fn finish_pending_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.pending_close_tabs.last() != Some(&index) {
            return;
        }
        let Some(doc) = self.docs.get(index) else {
            return;
        };
        if doc.dirty {
            return;
        }
        let id = doc.recovery_id.clone();
        self.recovery.remove(&id);
        let _ = self.recovery.save();
        self.pending_close_tabs.pop();
        self.close_tab_now(index, cx);
        self.close_pending_tabs(cx);
    }

    fn close_tab_now(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.docs.len() {
            return;
        }
        self.stash_reading(index, cx);
        self.docs.remove(index);
        if self.docs.is_empty() {
            self.active = 0;
            self.tabs_overflow = false;
            self.reveal_active_tab = false;
            self.session.clear_open();
            let _ = self.session.save();
            self.reading.active = None;
            let _ = self.reading.save();
            cx.notify();
            return;
        }
        if self.active >= self.docs.len() {
            self.active = self.docs.len() - 1;
        } else if index < self.active {
            self.active -= 1;
        }
        self.reveal_active_tab = true;
        // 命中列表属于被关掉的那份文档，换个标签重新算。
        if self.find.open {
            self.refresh_find(cx);
        }
        self.reading.active = self.docs.get(self.active).and_then(|doc| doc.path.clone());
        let _ = self.reading.save();
        self.sync_session();
        cx.notify();
    }

    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.quitting && self.settings.run_in_background && !self.settings.tray_close_ack {
            self.close_hint = true;
            cx.notify();
            return false;
        }
        self.stash_reading(self.active, cx);
        self.flush_recovery();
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
        self.recovery.entries.clear();
        let _ = self.recovery.save();
        self.sync_session();
        let _ = self.session.save();
        let _ = cx;
        window.remove_window();
    }

    // ---------------------------------------------------------------- 查找

    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette_mode(PaletteMode::Commands, window, cx);
    }

    fn open_palette_mode(
        &mut self,
        mode: PaletteMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.show_settings = false;
        self.folder_keyboard = false;
        self.palette_open = true;
        self.palette_mode = mode;
        self.palette_query.clear();
        self.palette_selected = 0;
        self.sync_readonly_mode(cx);
        cx.defer_in(window, move |this, window, cx| {
            let input = this.command_input.clone();
            input.update(cx, |state, cx| {
                state.set_value("", window, cx);
                state.focus(window, cx);
            });
            cx.notify();
        });
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette_open = false;
        self.sync_readonly_mode(cx);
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

    /// 命令以目录顺序排列；已打开标签按关键词匹配追加在后，支持“文件名 + 扩展名”多词筛选。
    fn palette_entries(&self) -> Vec<PaletteEntry> {
        if self.palette_mode == PaletteMode::Goto {
            return Vec::new();
        }
        if self.palette_mode == PaletteMode::QuickOpen {
            let mut candidates: Vec<(String, String, PathBuf)> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            let mut push = |path: &Path| {
                if seen.insert(Self::canonical_key(path)) {
                    let title = path.file_name().map_or(path.display().to_string(), |name| {
                        name.to_string_lossy().to_string()
                    });
                    candidates.push((title, path.display().to_string(), path.to_path_buf()));
                }
            };
            for doc in &self.docs {
                if let Some(path) = &doc.path {
                    push(path);
                }
            }
            for path in &self.session.recent {
                if path.is_file() {
                    push(path);
                }
            }
            if let Some(folder) = &self.folder {
                for entry in folder.entries.iter().filter(|entry| !entry.dir) {
                    push(&entry.path);
                }
            }
            let keyed: Vec<(String, String)> = candidates
                .iter()
                .map(|(title, path, _)| (title.clone(), path.clone()))
                .collect();
            return workspace::rank_files(&self.palette_query, &keyed)
                .into_iter()
                .map(|index| PaletteEntry::File(candidates[index].2.clone()))
                .collect();
        }
        if self.palette_mode == PaletteMode::Outline {
            return self
                .docs
                .get(self.active)
                .map(|doc| {
                    doc.outline
                        .iter()
                        .enumerate()
                        .filter(|(_, item)| {
                            self.palette_query.trim().is_empty()
                                || item
                                    .title
                                    .to_lowercase()
                                    .contains(&self.palette_query.trim().to_lowercase())
                        })
                        .map(|(index, _)| PaletteEntry::Outline(index))
                        .collect()
                })
                .unwrap_or_default();
        }
        let command_query = self
            .palette_query
            .trim_start()
            .strip_prefix('>')
            .unwrap_or(&self.palette_query)
            .trim_start();
        let mut entries: Vec<_> = commands::filter_commands(command_query)
            .into_iter()
            .map(PaletteEntry::Command)
            .collect();
        let terms: Vec<_> = self
            .palette_query
            .to_lowercase()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        if self.palette_query.trim_start().starts_with('>') {
            return entries;
        }
        for (index, doc) in self.docs.iter().enumerate() {
            let key = format!(
                "{} {}",
                doc.title,
                doc.path
                    .as_deref()
                    .map_or(String::new(), |p| p.display().to_string())
            )
            .to_lowercase();
            if terms.iter().all(|term| key.contains(term)) {
                entries.push(PaletteEntry::Tab(index));
            }
        }
        entries
    }

    fn execute_palette_entry(
        &mut self,
        entry: PaletteEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match entry {
            PaletteEntry::Tab(index) => {
                if index < self.docs.len() {
                    self.activate_tab(index, true, window, cx);
                    self.close_palette(window, cx);
                }
            }
            PaletteEntry::Command(index) => {
                if let Some(command) = commands::COMMANDS.get(index) {
                    self.close_palette(window, cx);
                    self.run_command(command.id, window, cx);
                }
            }
            PaletteEntry::File(path) => {
                self.close_palette(window, cx);
                self.open_path(&path, window, cx);
            }
            PaletteEntry::Outline(index) => {
                self.close_palette(window, cx);
                if let Some(item) = self
                    .docs
                    .get(self.active)
                    .and_then(|doc| doc.outline.get(index))
                    .cloned()
                {
                    self.jump_to(item.offset..item.offset, window, cx);
                }
            }
        }
    }

    fn execute_palette_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette_mode == PaletteMode::Goto {
            let query = self.palette_query.clone();
            let Some((line, column)) = workspace::parse_goto(&query) else {
                self.notify_message(
                    "转到行：请输入 行号 或 行号:列号，例如 42 或 42:8".to_string(),
                    cx,
                );
                return;
            };
            if self.goto_line(line, column, window, cx) {
                self.close_palette(window, cx);
            }
            return;
        }
        let entries = self.palette_entries();
        if let Some(entry) = entries.get(self.palette_selected).cloned() {
            self.execute_palette_entry(entry, window, cx);
        }
    }

    /// 命令目录的单一执行入口。菜单与快捷键仍保留各自现有行为，新入口不修改它们的语义。
    fn run_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match id {
            "file.new" => self.new_blank(window, cx),
            "file.open" => self.choose_open(cx),
            "file.open_folder" => self.choose_folder(cx),
            "file.compare" => self.open_compare_config(window, cx),
            "file.save" => self.save_active(window, cx),
            "file.save_as" => self.save_as(self.active, window, cx),
            "file.close_tab" => self.request_close_tab(self.active, cx),
            "file.reload" => self.reload_active(window, cx),
            "file.quick_open" => self.open_palette_mode(PaletteMode::QuickOpen, window, cx),
            "goto.line" => self.open_palette_mode(PaletteMode::Goto, window, cx),
            "view.outline_list" => self.open_palette_mode(PaletteMode::Outline, window, cx),
            "edit.find" => self.open_find(false, window, cx),
            "edit.replace" => self.open_find(true, window, cx),
            "edit.format" => self.format_active(window, cx),
            "view.outline" => {
                self.outline_open = !self.outline_open;
                self.settings.outline_open = self.outline_open;
                self.rebuild_outline(cx);
                let _ = self.settings.save();
            }
            "view.preview" => {
                self.preview_open = !self.preview_open;
                self.settings.preview_open = self.preview_open;
                let _ = self.settings.save();
                cx.notify();
            }
            "view.settings" => self.open_settings(cx),
            "view.next_tab" => self.cycle_tab(true, window, cx),
            "view.prev_tab" => self.cycle_tab(false, window, cx),
            "view.back_tab" => self.back_to_previous_tab(window, cx),
            "view.activity" => {
                self.show_activity = true;
                cx.notify();
            }
            "app.quit" => {
                self.quitting = true;
                if self.request_close(window, cx) {
                    window.remove_window();
                }
            }
            _ => {}
        }
    }

    fn palette_overlay(&mut self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let entries = self.palette_entries();
        let selected = self.palette_selected.min(entries.len().saturating_sub(1));
        let rows = entries
            .iter()
            .take(14)
            .enumerate()
            .map(|(row_index, entry)| {
                let (label, detail) = match entry {
                    PaletteEntry::Command(index) => {
                        let command = &commands::COMMANDS[*index];
                        (
                            format!("{} · {}", command.category, command.label),
                            command.shortcut.to_string(),
                        )
                    }
                    PaletteEntry::Tab(index) => {
                        let doc = &self.docs[*index];
                        (
                            format!("切换到标签 · {}", doc.title),
                            if doc.dirty {
                                "未保存".to_string()
                            } else {
                                String::new()
                            },
                        )
                    }
                    PaletteEntry::File(path) => (
                        format!(
                            "打开文件 · {}",
                            path.file_name().map_or(path.display().to_string(), |n| n
                                .to_string_lossy()
                                .to_string())
                        ),
                        path.display().to_string(),
                    ),
                    PaletteEntry::Outline(index) => {
                        let title = self
                            .docs
                            .get(self.active)
                            .and_then(|doc| doc.outline.get(*index))
                            .map(|item| item.title.clone())
                            .unwrap_or_default();
                        (format!("转到大纲 · {title}"), String::new())
                    }
                };
                let entry = entry.clone();
                let target = entity.clone();
                div()
                    .id(("palette-row", row_index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .when(row_index == selected, |row| {
                        row.bg(theme.colors.accent.opacity(0.16))
                    })
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.colors.accent.opacity(0.12)))
                    .on_click(move |_, window, cx| {
                        target.update(cx, |app, cx| {
                            app.execute_palette_entry(entry.clone(), window, cx)
                        });
                    })
                    .child(div().text_sm().child(label))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child(detail),
                    )
            })
            .collect::<Vec<_>>();
        let empty = rows.is_empty();
        let placeholder = match self.palette_mode {
            PaletteMode::Commands => "输入命令名称，或按 > 仅搜索命令",
            PaletteMode::QuickOpen => "输入文件名或路径关键字，快速打开最近访问或目录树中的文件",
            PaletteMode::Goto => "输入行号或 行号:列号（列按字符计，从 1 开始），Enter 跳转",
            PaletteMode::Outline => "输入符号或标题关键字筛选当前文件大纲",
        };
        let empty_text = match self.palette_mode {
            PaletteMode::Commands => "没有匹配的命令或已打开标签",
            PaletteMode::QuickOpen => "没有匹配的已打开文件或目录树文件",
            PaletteMode::Goto => "输入 42 或 42:8 后按 Enter；Esc 取消",
            PaletteMode::Outline => "没有匹配的大纲条目；当前文件可能没有可识别的符号",
        };
        let footer = match self.palette_mode {
            PaletteMode::Commands => "↑↓ 选择 · Enter 执行 · Esc 关闭 · > 仅搜索命令",
            PaletteMode::QuickOpen => "↑↓ 选择 · Enter 打开 · Esc 关闭",
            PaletteMode::Goto => "Enter 跳转 · Esc 取消",
            PaletteMode::Outline => "↑↓ 选择 · Enter 跳转 · Esc 关闭",
        };
        let badge = match self.palette_mode {
            PaletteMode::Commands => "Ctrl+Shift+P",
            PaletteMode::QuickOpen => "Ctrl+P",
            PaletteMode::Goto => "Ctrl+G",
            PaletteMode::Outline => "Ctrl+Shift+O",
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(56.0))
            .bg(theme.colors.overlay)
            .child(
                div()
                    .w(px(600.0))
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .rounded_lg()
                    .bg(theme.colors.popover)
                    .border_1()
                    .border_color(theme.colors.border)
                    .child(
                        div().px_1().child(
                            Editor::new(&self.command_input)
                                .with_size(Size::Small)
                                .h(px(34.0)),
                        ),
                    )
                    .child(
                        div()
                            .px_2()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child(placeholder),
                    )
                    .child(div().h(px(1.0)).bg(theme.colors.border))
                    .children(rows)
                    .when(empty, |list| {
                        list.child(
                            div()
                                .px_3()
                                .py_6()
                                .text_sm()
                                .text_color(theme.colors.muted_foreground)
                                .child(empty_text),
                        )
                    })
                    .child(
                        div()
                            .px_2()
                            .pt_1()
                            .flex()
                            .justify_between()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child(footer)
                            .child(badge),
                    ),
            )
            .into_any_element()
    }

    fn active_text(&self) -> Option<String> {
        self.docs.get(self.active).map(|d| d.text.to_string())
    }

    fn activity_overlay(&mut self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let now = Instant::now();
        let rows = self
            .activity
            .iter()
            .take(24)
            .map(|(at, text)| {
                let seconds = now.duration_since(*at).as_secs();
                let age = if seconds < 5 {
                    "刚刚".to_string()
                } else if seconds < 60 {
                    format!("{seconds} 秒前")
                } else {
                    format!("{} 分钟前", seconds / 60)
                };
                div()
                    .flex()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .items_start()
                    .border_b_1()
                    .border_color(theme.colors.border.opacity(0.55))
                    .child(
                        div()
                            .w(px(64.0))
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .child(age),
                    )
                    .child(div().min_w_0().text_sm().child(text.clone()))
            })
            .collect::<Vec<_>>();
        let empty = rows.is_empty();
        let clear = entity.clone();
        let close = entity.clone();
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
                    .max_h(px(480.0))
                    .flex()
                    .flex_col()
                    .rounded_lg()
                    .bg(theme.colors.popover)
                    .border_1()
                    .border_color(theme.colors.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_4()
                            .py_3()
                            .child(div().text_lg().child("本次操作记录"))
                            .child(Button::new("activity-clear").label("清空记录").small().ghost().on_click(move |_, _, cx| {
                                clear.update(cx, |app, cx| {
                                    app.activity.clear();
                                    cx.notify();
                                });
                            })),
                    )
                    .child(div().h(px(1.0)).bg(theme.colors.border))
                    .child(
                        div()
                            .id("activity-scroll")
                            .overflow_y_scroll()
                            .max_h(px(350.0))
                            .when(empty, |list| list.child(div().p_5().text_sm().text_color(theme.colors.muted_foreground).child("还没有操作反馈。保存、打开、格式化和失败原因都会记录在这里。")))
                            .children(rows),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .px_4()
                            .py_3()
                            .child(Button::new("activity-close").label("关闭").small().primary().on_click(move |_, _, cx| {
                                close.update(cx, |app, cx| {
                                    app.show_activity = false;
                                    cx.notify();
                                });
                            })),
                    ),
            )
            .into_any_element()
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
        let read_only = doc.read_only || self.find.open || self.palette_open;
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

    fn goto_line(
        &mut self,
        line: u32,
        column: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(doc) = self.docs.get(self.active) else {
            self.notify_message("转到行失败：当前没有打开的文本文件".to_string(), cx);
            return false;
        };
        if doc.editor.is_none() {
            self.notify_message("转到行失败：当前标签不是可编辑文本".to_string(), cx);
            return false;
        }
        match workspace::locate_line(&doc.text, line, column) {
            Ok(offset) => {
                let title = doc.title.clone();
                self.jump_to(offset..offset, window, cx);
                self.notify_message(
                    format!(
                        "已转到 {title} 第 {line} 行{}",
                        column.map_or(String::new(), |c| format!("第 {c} 列"))
                    ),
                    cx,
                );
                true
            }
            Err(err) => {
                let message = format!("转到行失败：{}", err.message());
                self.notify_message(message, cx);
                false
            }
        }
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
        match self.find.replace_all(&hay) {
            Ok(Some((next, count))) => {
                self.apply_text(next, format!("已替换 {count} 处"), window, cx);
            }
            Ok(None) => self.notify_message("没有可替换的匹配".to_string(), cx),
            Err(shown) => {
                // 不拿预览列表改写文档：先保存完整原文，等用户明确确认全量规划。
                self.replace_confirm = Some(hay);
                self.notify_message(
                    format!("已找到至少 {shown} 处匹配，超过单次预览上限；尚未修改任何文本"),
                    cx,
                );
                let _ = window;
            }
        }
    }

    fn confirm_replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hay) = self.replace_confirm.take() else {
            return;
        };
        // 确认框打开期间正文与查询字段都未改动；再次核对，避免把旧结果写进新正文。
        if self.active_text().as_deref() != Some(hay.as_str()) {
            self.notify_message("确认期间正文已变化，请重新执行全部替换".to_string(), cx);
            return;
        }
        let Some((next, count)) = self.find.replace_all_confirmed(&hay) else {
            self.notify_message("没有可替换的匹配".to_string(), cx);
            return;
        };
        self.apply_text(next, format!("已全量替换 {count} 处"), window, cx);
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
            doc.text = next.clone().into();
            doc.dirty = doc.text != doc.clean_text;
            doc.editor.clone()
        };
        if let Some(editor) = editor {
            let payload = next.clone();
            editor.update(cx, |state, cx| {
                // `replace_all` 写入同一个撤销栈；`set_value` 会清空历史。
                // 它临时解除 readonly，写入后自动还原。
                state.replace_all(payload, window, cx);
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
            self.notify_message("「格式化」目前支持 JSON / JSONC 文件".to_string(), cx);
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
        self.refresh_tray_tip();
    }

    /// 切换前记录当前选区；用于标签切换和 Alt+Left 返回，不读盘也不重置撤销栈。
    fn activate_tab(
        &mut self,
        index: usize,
        record_history: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.docs.len() || index == self.active && !record_history {
            return;
        }
        self.folder_keyboard = false;
        self.compare.reset();
        self.stash_reading(self.active, cx);
        if record_history && index != self.active {
            self.tab_back.push(self.active);
            let overflow = self.tab_back.len().saturating_sub(32);
            self.tab_back.drain(..overflow);
        }
        self.active = index;
        self.reveal_active_tab = true;
        if let Some(path) = self.docs[index].path.clone() {
            self.reading.active = Some(path);
            let _ = self.reading.save();
        }
        if let Some((editor, selection, scroll_y)) = self.docs.get(index).and_then(|doc| {
            doc.editor
                .clone()
                .map(|editor| (editor, doc.selection.clone(), doc.scroll_y))
        }) {
            editor.update(cx, |state, cx| {
                state.set_selected_range(selection, cx);
                state.set_scroll_y_f64(scroll_y as f64, cx);
            });
            let handle = editor.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        } else if self.docs[index].kind == DocKind::Image {
            window.focus(&self.focus, cx);
        }
        self.sync_readonly_mode(cx);
        if self.find.open {
            self.refresh_find(cx);
        }
        self.sync_session();
        cx.notify();
    }

    /// 离开文本标签时同时记住选区与滚动位置，并落盘；图片/PDF 只保存滚动位置。
    fn stash_reading(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(index) else {
            return;
        };
        let Some(path) = doc.path.clone() else { return };
        let (cursor, scroll_y) = if let Some(editor) = &doc.editor {
            let range = editor.read(cx).selected_range();
            let scroll_y = editor.read(cx).scroll_y_f64();
            if let Some(doc) = self.docs.get_mut(index) {
                doc.selection = range.clone();
                doc.scroll_y = scroll_y as f32;
            }
            (range.start, scroll_y)
        } else {
            (0, doc.scroll_y.max(0.0) as f64)
        };
        self.reading.upsert(workspace::ReadingSpot {
            path: path.clone(),
            cursor,
            scroll_y,
        });
        self.reading.active = Some(path);
        let _ = self.reading.save();
    }

    /// 立即把当前所有未保存文本写入独立恢复副本；正常保存或主动放弃后清除。
    fn flush_recovery(&mut self) {
        self.last_recovery_at = Instant::now();
        self.recovery_dirty = false;
        for doc in &self.docs {
            if doc.editor.is_some() {
                if doc.dirty && !doc.text.is_empty() {
                    self.recovery.upsert(workspace::RecoveryEntry {
                        id: doc.recovery_id.clone(),
                        path: doc.path.clone(),
                        title: doc.title.clone(),
                        text: doc.text.to_string(),
                        saved_at: workspace::now_epoch(),
                    });
                } else {
                    self.recovery.remove(&doc.recovery_id);
                }
            }
        }
        let _ = self.recovery.save();
    }

    fn cycle_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.docs.len();
        if count < 2 {
            return;
        }
        let next = if forward {
            (self.active + 1) % count
        } else {
            (self.active + count - 1) % count
        };
        self.activate_tab(next, true, window, cx);
    }

    fn back_to_previous_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(index) = self.tab_back.pop() {
            if index < self.docs.len() && index != self.active {
                self.activate_tab(index, false, window, cx);
                break;
            }
        }
    }

    /// 托盘的生命周期跟随「保留在后台」：同一时间只有一个独立 UI 线程。
    fn sync_tray(&mut self) {
        if self.settings.run_in_background {
            if self.tray.is_none() && self.hwnd != 0 {
                let started = crate::tray::Tray::start(self.hwnd);
                if let Some(tray) = &started {
                    if self.tray_tip.is_empty() {
                        self.tray_tip = "RustOpen".to_string();
                    }
                    tray.set_tip(&self.tray_tip);
                } else {
                    crate::logging::info("系统托盘启动失败，窗口与其他功能继续可用");
                }
                self.tray = started;
            }
        } else if self.tray.take().is_some() {
            self.tray_tip.clear();
        }
    }

    /// 工具提示只在可见状态变化时发 NIM_MODIFY，不在每帧刷托盘线程。
    fn refresh_tray_tip(&mut self) {
        let tip = if self.settings.run_in_background {
            let dirty = self.docs.iter().filter(|doc| doc.dirty).count();
            format!("RustOpen · {} 个文档 · {} 未保存", self.docs.len(), dirty)
        } else {
            String::new()
        };
        if tip == self.tray_tip {
            return;
        }
        self.tray_tip = tip;
        if let Some(tray) = &self.tray {
            tray.set_tip(&self.tray_tip);
        }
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
        // 安装新字体或往字体目录放入文件后，再次打开设置即可发现新家族，
        // 无需重启应用。
        self.apply_font_dir(cx);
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
        if self.palette_open {
            match key {
                "escape" => self.close_palette(window, cx),
                "enter" => {
                    self.palette_confirm = false;
                    self.execute_palette_selection(window, cx);
                }
                "up" => {
                    let count = self.palette_entries().len();
                    if count > 0 {
                        self.palette_selected = (self.palette_selected + count - 1) % count;
                    }
                    cx.notify();
                }
                "down" => {
                    let count = self.palette_entries().len();
                    if count > 0 {
                        self.palette_selected = (self.palette_selected + 1) % count;
                    }
                    cx.notify();
                }
                _ => {}
            }
            return;
        }
        if self.show_activity {
            if key == "escape" {
                self.show_activity = false;
                cx.notify();
            }
            return;
        }
        if self.capturing_hotkey {
            self.capture_hotkey(event, cx);
            return;
        }
        // 模态确认期间不让快捷键穿透到正文，避免在询问时改动被保护的内容。
        if self.replace_confirm.is_some() {
            if key == "escape" {
                self.replace_confirm = None;
                cx.notify();
            }
            return;
        }
        if self.close_hint {
            if key == "escape" {
                self.close_hint = false;
                cx.notify();
            }
            return;
        }
        if self.save_conflict.is_some() {
            if key == "escape" || (control && key == "s") {
                self.save_conflict = None;
                cx.notify();
            }
            return;
        }
        if self.menu.is_some() && key == "escape" {
            self.menu = None;
            cx.notify();
            return;
        }
        let alt = event.keystroke.modifiers.alt;
        if control && alt && key == "d" && !self.compare.is_overlay_open() {
            self.open_compare_config(window, cx);
            return;
        }
        if self.compare.is_viewing() {
            if control && shift && key == "p" {
                self.open_palette(window, cx);
            } else if !control && !alt && key == "escape" {
                self.compare_close(window, cx);
            } else if !control && !alt && key == "f8" {
                self.compare_step(!shift, cx);
            }
            return;
        }
        if self.compare.is_overlay_open() {
            if !control && !alt && key == "escape" {
                self.compare_close(window, cx);
            }
            return;
        }
        if !control && !event.keystroke.modifiers.alt && key == "f6" && self.folder.is_some() {
            self.folder_keyboard = true;
            window.focus(&self.focus, cx);
            self.notify_message(
                "目录键盘导航：↑↓ 选择 · ←→ 折叠/展开 · Enter 打开 · F5 刷新 · Esc 返回正文"
                    .to_string(),
                cx,
            );
            cx.notify();
            return;
        }
        if self.folder_keyboard {
            if key == "escape" {
                self.folder_keyboard = false;
                self.focus_active(window, cx);
                cx.notify();
                return;
            }
            if !control && !event.keystroke.modifiers.alt && self.handle_folder_key(key, window, cx)
            {
                return;
            }
        }
        if self.find.open && self.find_key(event, window, cx) {
            return;
        }
        // 设置窗口打开时：Ctrl+1..7 直达分页，↑/↓ 顺序切换，Tab 不再逃到编辑器。
        // 外观页只有一组配色选项：方向键直接轮换高亮方案，无需先把焦点移到列表里。
        if self.show_settings {
            if self.settings_page == SettingsPage::Appearance
                && !control
                && !shift
                && !event.keystroke.modifiers.alt
                && matches!(key, "up" | "down" | "left" | "right")
            {
                let themes = CodeTheme::all();
                let current = themes
                    .iter()
                    .position(|theme| *theme == self.settings.code_theme)
                    .unwrap_or(0);
                let next = if matches!(key, "up" | "left") {
                    (current + themes.len() - 1) % themes.len()
                } else {
                    (current + 1) % themes.len()
                };
                self.settings.code_theme = themes[next];
                self.update_settings(window, cx);
                return;
            }
            let here = SettingsPage::ALL
                .iter()
                .position(|page| *page == self.settings_page)
                .unwrap_or(0);
            let total = SettingsPage::ALL.len();
            let target = match key {
                "1" | "2" | "3" | "4" | "5" | "6" | "7" if control => SettingsPage::ALL
                    .get((key.as_bytes()[0] - b'1') as usize)
                    .copied(),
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
        if control && key == "tab" {
            self.cycle_tab(!shift, window, cx);
            return;
        }
        if event.keystroke.modifiers.alt && !control && key == "left" {
            self.back_to_previous_tab(window, cx);
            return;
        }
        if !control && !shift && !alt && matches!(key, "left" | "right") && !self.show_settings {
            let active_image = self
                .docs
                .get(self.active)
                .filter(|doc| doc.kind == DocKind::Image)
                .and_then(|doc| doc.path.as_deref());
            if let Some(path) = active_image {
                if let Some(target) = adjacent_image(path, key == "right") {
                    self.open_path(&target, window, cx);
                }
                return;
            }
        }
        match (control, shift, key) {
            (true, true, "p" | "P") => self.open_palette(window, cx),
            (true, false, "p") => self.open_palette_mode(PaletteMode::QuickOpen, window, cx),
            (true, false, "g") => self.open_palette_mode(PaletteMode::Goto, window, cx),
            (true, true, "o") => self.open_palette_mode(PaletteMode::Outline, window, cx),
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
            (true, true, "v") => {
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
                    .fold(None, |acc: Option<f32>, w| {
                        Some(acc.map_or(w, |a| a.max(w)))
                    }),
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

    /// 标题栏空白处：单击拖动窗口，双击在最大化与还原之间切换。
    fn drag_title_bar(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        self.focus.focus(window, cx);
        self.menu = None;
        if event.click_count >= 2 {
            toggle_window_maximize(window);
        } else {
            let _ = begin_window_drag(window);
        }
        cx.notify();
    }

    /// 自绘关闭键沿用原生关闭流程：后台驻留、未保存确认和真正退出都由它决定。
    fn close_from_title_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        if self.request_close(window, cx) {
            window.remove_window();
        } else {
            cx.notify();
        }
    }

    /// SpaceX 式整高标题栏：品牌 / 工作区菜单 / 运行读显，右侧胶囊与圆窗控。
    fn title_bar(
        &mut self,
        entity: &Entity<Self>,
        available_width: f32,
        window: &mut Window,
    ) -> AnyElement {
        let white = rgb(look::ON_PRIMARY);
        let cool_white = rgb(look::ON_PRIMARY_MUTE);
        let hairline = rgb(look::HAIRLINE_ON_DARK);
        let open = self.menu;

        let brand = div()
            .flex()
            .flex_row()
            .items_start()
            .justify_center()
            .flex_none()
            .w(px(TITLE_BAR_BRAND_WIDTH))
            .child(
                img(TITLE_BAR_LOGO.clone())
                    .flex_none()
                    .w(px(TITLE_BAR_LOGO_SIZE))
                    .h(px(TITLE_BAR_LOGO_SIZE))
                    .object_fit(ObjectFit::Contain),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .ml(px(TITLE_BAR_LOGO_GAP))
                    .child(
                        div()
                            .font_family(look::FONT_DISPLAY)
                            .text_size(px(TITLE_BAR_WORDMARK_HEIGHT))
                            .line_height(px(TITLE_BAR_WORDMARK_HEIGHT))
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .text_color(white)
                            .whitespace_nowrap()
                            .child("RUSTOPEN"),
                    )
                    .child(
                        div()
                            .font_family(look::FONT_DISPLAY)
                            .text_size(px(9.0))
                            .line_height(px(TITLE_BAR_SUBTITLE_HEIGHT))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cool_white)
                            .whitespace_nowrap()
                            .child("FILE WORKSPACE  /  DESKTOP"),
                    ),
            );

        let divider = div().flex_none().w(px(1.0)).h(px(28.0)).bg(hairline);

        let mut menus = div().flex().flex_row().items_center().flex_none().gap(px(2.0));
        for (menu, label) in [
            (Menu::File, "文件"),
            (Menu::Edit, "编辑"),
            (Menu::View, "视图"),
        ] {
            let is_open = open == Some(menu);
            let menu_entity = entity.clone();
            menus = menus.child(
                div()
                    .id(label)
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(24.0))
                    .px(px(7.0))
                    .rounded_full()
                    .cursor_pointer()
                    .font_family(look::FONT_DISPLAY)
                    .text_size(px(14.0))
                    .line_height(px(18.0))
                    .font_weight(FontWeight::BOLD)
                    .when(is_open, |el| el.bg(rgb(look::CANVAS_COOL)).text_color(rgb(look::INK)))
                    .when(!is_open, |el| {
                        el.text_color(white)
                            .hover(|style| style.bg(rgb(0x151515)).text_color(white))
                    })
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                        menu_entity.update(cx, |app, cx| {
                            app.menu = if app.menu == Some(menu) {
                                None
                            } else {
                                Some(menu)
                            };
                            cx.notify();
                        });
                    })
                    .child(label),
            );
        }
        let menu_block = div()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(2.0))
            .flex_none()
            .child(
                div()
                    .pl(px(7.0))
                    .font_family(look::FONT_DISPLAY)
                    .text_size(px(9.0))
                    .line_height(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cool_white)
                    .whitespace_nowrap()
                    .child("WORKSPACE"),
            )
            .child(menus);

        let show_search = available_width >= TITLE_BAR_SEARCH_MIN_WIDTH;

        let drag_entity = entity.clone();
        let drag_surface = div()
            .id("titlebar-drag")
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w_0()
            .h_full()
            .pl(px(30.0))
            .pr(px(18.0))
            .gap(px(20.0))
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                drag_entity.update(cx, |app, cx| app.drag_title_bar(event, window, cx));
            })
            .child(brand)
            .child(divider)
            .child(menu_block)
            .child(div().flex_1().h_full());

        // 查找是 RustOpen 原有的标题栏入口，收成一枚与窗口键同族的描边圆钮。
        let search_entity = entity.clone();
        let search_button = div()
            .id("quick-find")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(34.0))
            .h(px(34.0))
            .rounded(px(999.0))
            .border_1()
            .border_color(hairline)
            .bg(rgb(look::CANVAS_NIGHT))
            .hover(|style| style.bg(rgb(0x151515)).border_color(cool_white))
            .active(|style| style.bg(rgb(0x2A2A30)).border_color(rgb(look::ON_PRIMARY)))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                search_entity.update(cx, |app, cx| {
                    app.menu = None;
                    app.open_find(false, window, cx);
                });
            })
            .child(
                Icon::new(IconName::Search)
                    .with_size(Size::Small)
                    .text_color(rgb(look::ON_PRIMARY)),
            );

        let settings_entity = entity.clone();
        let settings_open = self.show_settings;
        let settings_button = div()
            .id("quick-settings")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(34.0))
            .h(px(34.0))
            .ml(px(8.0))
            .mr(px(8.0))
            .rounded(px(999.0))
            .border_1()
            .border_color(hairline)
            .bg(rgb(look::CANVAS_NIGHT))
            .cursor_pointer()
            .when(!settings_open, |el| {
                el.hover(|style| style.bg(rgb(0x151515)).border_color(cool_white))
                    .active(|style| style.bg(rgb(0x2A2A30)).border_color(white))
            })
            .when(settings_open, |el| {
                el.bg(rgb(0x2A2A30)).border_color(white)
            })
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                settings_entity.update(cx, |app, cx| {
                    app.menu = None;
                    app.show_settings = !app.show_settings;
                    cx.notify();
                });
            })
            .child(
                Icon::new(IconName::Settings)
                    .with_size(Size::Small)
                    .text_color(white),
            );

        let minimize_entity = entity.clone();
        let minimize = div()
            .id("window-minimize")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(34.0))
            .h(px(34.0))
            .rounded(px(999.0))
            .border_1()
            .border_color(hairline)
            .bg(rgb(look::CANVAS_NIGHT))
            .hover(|style| style.bg(rgb(0x151515)).border_color(cool_white))
            .active(|style| style.bg(rgb(0x2A2A30)).border_color(white))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                window.minimize_window();
                minimize_entity.update(cx, |app, cx| {
                    app.menu = None;
                    cx.notify();
                });
            })
            .child(div().w(px(11.0)).h(px(1.0)).bg(white));

        let maximize_glyph = if window.is_maximized() {
            div()
                .relative()
                .w(px(12.0))
                .h(px(11.0))
                .child(
                    div()
                        .absolute()
                        .top(px(0.0))
                        .right(px(0.0))
                        .w(px(9.0))
                        .h(px(8.0))
                        .border_1()
                        .border_color(white),
                )
                .child(
                    div()
                        .absolute()
                        .bottom(px(0.0))
                        .left(px(0.0))
                        .w(px(9.0))
                        .h(px(8.0))
                        .border_1()
                        .border_color(white)
                        .bg(rgb(look::CANVAS_NIGHT)),
                )
        } else {
            div()
                .w(px(10.0))
                .h(px(9.0))
                .border_1()
                .border_color(white)
        };
        let maximize_entity = entity.clone();
        let maximize = div()
            .id("window-maximize")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(34.0))
            .h(px(34.0))
            .rounded(px(999.0))
            .border_1()
            .border_color(hairline)
            .bg(rgb(look::CANVAS_NIGHT))
            .hover(|style| style.bg(rgb(0x151515)).border_color(cool_white))
            .active(|style| style.bg(rgb(0x2A2A30)).border_color(white))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                maximize_entity.update(cx, |app, cx| {
                    app.menu = None;
                    toggle_window_maximize(window);
                    cx.notify();
                });
            })
            .child(maximize_glyph);

        let close_entity = entity.clone();
        let close = div()
            .id("window-close")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(34.0))
            .h(px(34.0))
            .rounded(px(999.0))
            .border_1()
            .border_color(hairline)
            .bg(rgb(look::CANVAS_NIGHT))
            .hover(|style| style.bg(rgb(0x151515)).border_color(cool_white))
            .active(|style| style.bg(rgb(0x2A2A30)).border_color(white))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                close_entity.update(cx, |app, cx| app.close_from_title_bar(window, cx));
            })
            .child(
                div()
                    .font_family(look::FONT_DISPLAY)
                    .text_size(px(21.0))
                    .line_height(px(22.0))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(white)
                    .child("×"),
            );

        let window_controls = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_none()
            .gap(px(8.0))
            .pr(px(24.0))
            .child(minimize)
            .child(maximize)
            .child(close);

        div()
            .id("rustopen-titlebar")
            .flex()
            .flex_row()
            .items_center()
            .flex_none()
            .w_full()
            .h(px(TITLE_BAR_HEIGHT))
            .bg(rgb(look::CANVAS_NIGHT))
            .border_b_1()
            .border_color(hairline)
            .child(drag_surface)
            .when(show_search, |el| el.child(search_button))
            .child(settings_button)
            .child(window_controls)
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
                items.push(Self::menu_item(
                    &theme,
                    entity,
                    "menu-compare",
                    IconName::ReplaceAll,
                    "比较文件…",
                    "Ctrl+Alt+D",
                    |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        app.open_compare_config(window, cx)
                    },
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
                        |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                            app.close_folder(cx)
                        },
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
                    |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| app.open_settings(cx),
                ));
                96.0
            }
        };

        div()
            .absolute()
            .top(px(TITLE_BAR_HEIGHT - 1.0))
            .left(px(TITLE_BAR_MENU_LEFT + left - 8.0))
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
                div().w(px(18.0)).flex().items_center().child(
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
                div().w(px(18.0)).flex().items_center().child(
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

    fn tabs(
        &mut self,
        entity: &Entity<Self>,
        available_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let accent = theme.colors.accent;
        let max_tab_width = (available_width - 16.0).clamp(96.0, TAB_MAX_WIDTH);
        let tab_count = self.docs.len();
        let tabs = self
            .docs
            .iter()
            .enumerate()
            .map(|(index, doc)| {
                let active = index == self.active;
                let close_entity = entity.clone();
                let middle_entity = entity.clone();
                let pick_entity = entity.clone();
                let menu_entity = entity.clone();
                let label = doc.display_name();
                let has_path = doc.path.is_some();
                let tooltip = doc
                    .path
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| doc.title.clone());
                div()
                    .id(("tab", index))
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(TAB_ROW_HEIGHT))
                    .px_3()
                    .max_w(px(max_tab_width))
                    .flex_shrink_0()
                    .cursor_pointer()
                    // 2px 顶部指示条：活动标签唯一的强调，不加边框。
                    .border_t_2()
                    .border_color(if active { accent } else { theme.colors.tab })
                    .when(active, |el| {
                        el.bg(theme.colors.tab_active)
                            .text_color(theme.colors.tab_active_foreground)
                    })
                    .when(!active, |el| {
                        el.bg(theme.colors.tab)
                            .text_color(theme.colors.tab_foreground)
                    })
                    .hover(|style| style.bg(theme.colors.list_hover))
                    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                    .on_click(move |_, window, cx| {
                        pick_entity.update(cx, |app, cx| {
                            app.activate_tab(index, true, window, cx);
                        });
                    })
                    .on_mouse_down(MouseButton::Middle, move |_, _, cx| {
                        middle_entity.update(cx, |app, cx| app.request_close_tab(index, cx));
                    })
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_sm()
                            .child(label),
                    )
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
                    .context_menu(move |menu: PopupMenu, _, _| {
                        let copy_path = menu_entity.clone();
                        let close_one = menu_entity.clone();
                        let close_others = menu_entity.clone();
                        let close_left = menu_entity.clone();
                        let close_right = menu_entity.clone();
                        menu.item(PopupMenuItem::new("复制路径").disabled(!has_path).on_click(
                            move |_, _, cx| {
                                copy_path.update(cx, |app, cx| app.copy_tab_path(index, cx));
                            },
                        ))
                        .separator()
                        .item(PopupMenuItem::new("关闭").on_click(move |_, _, cx| {
                            close_one.update(cx, |app, cx| {
                                let targets =
                                    tab_close_targets(app.docs.len(), index, TabCloseAction::One);
                                app.request_close_tabs(targets, cx);
                            });
                        }))
                        .separator()
                        .item(
                            PopupMenuItem::new("关闭其他")
                                .disabled(tab_count <= 1)
                                .on_click(move |_, _, cx| {
                                    close_others.update(cx, |app, cx| {
                                        let targets = tab_close_targets(
                                            app.docs.len(),
                                            index,
                                            TabCloseAction::Others,
                                        );
                                        app.request_close_tabs(targets, cx);
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new("关闭左侧")
                                .disabled(index == 0)
                                .on_click(move |_, _, cx| {
                                    close_left.update(cx, |app, cx| {
                                        let targets = tab_close_targets(
                                            app.docs.len(),
                                            index,
                                            TabCloseAction::Left,
                                        );
                                        app.request_close_tabs(targets, cx);
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new("关闭右侧")
                                .disabled(index + 1 >= tab_count)
                                .on_click(move |_, _, cx| {
                                    close_right.update(cx, |app, cx| {
                                        let targets = tab_close_targets(
                                            app.docs.len(),
                                            index,
                                            TabCloseAction::Right,
                                        );
                                        app.request_close_tabs(targets, cx);
                                    });
                                }),
                        )
                    })
            })
            .collect::<Vec<_>>();

        // scroll_to_item 只登记目标；GPUI 在下一帧按最小位移把它完整露出，
        // 所以可以连续打开很多文件，而不会在这一帧被同步布局打断。
        if std::mem::take(&mut self.reveal_active_tab) && !self.docs.is_empty() {
            self.tab_scroll.scroll_to_item(self.active);
        }

        // 与标签行分开布局的细滚动条：只占底部自己的高度，永远不压住文字。
        // Always 指“溢出期间始终可见”，不随鼠标移开而淡出；没有溢出时整条不渲染。
        let scrollbar = Scrollbar::horizontal(&self.tab_scroll)
            .id("tabs-scrollbar")
            .mode(ScrollbarMode::Always)
            .viewport_from_layout()
            .styles(|styles| {
                let track = theme.colors.border.opacity(0.4);
                let track_hover = theme.colors.border.opacity(0.65);
                let track_active = theme.colors.border.opacity(0.8);
                let thumb = theme.colors.muted_foreground.opacity(0.55);
                let thumb_hover = theme.colors.muted_foreground.opacity(0.8);
                let track_width = px(TAB_SCROLLBAR_HEIGHT);
                styles
                    .track(|style| style.bg(track).width(track_width))
                    .track_hover(|style| style.bg(track_hover).width(track_width))
                    .track_active(|style| style.bg(track_active).width(track_width))
                    .thumb(|style| {
                        style
                            .bg(thumb)
                            .width(px(6.0))
                            .inset(px(3.0))
                            .radius(px(3.0))
                            .min_length(px(28.0))
                    })
                    .thumb_hover(|style| {
                        style
                            .bg(thumb_hover)
                            .width(px(8.0))
                            .inset(px(2.0))
                            .radius(px(4.0))
                            .min_length(px(28.0))
                    })
                    .thumb_active(|style| {
                        style
                            .bg(theme.colors.accent.opacity(0.9))
                            .width(px(8.0))
                            .inset(px(2.0))
                            .radius(px(4.0))
                            .min_length(px(28.0))
                    })
            });

        let overflow_entity = entity.downgrade();
        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_shrink_0()
            .bg(theme.colors.tab_bar)
            .border_b_1()
            .border_color(theme.colors.border)
            .child(
                div()
                    .id("tabs-viewport")
                    .relative()
                    .flex()
                    .flex_row()
                    .flex_nowrap()
                    .items_center()
                    .w_full()
                    .min_w_0()
                    .h(px(TAB_ROW_HEIGHT))
                    .flex_shrink_0()
                    .overflow_x_hidden()
                    .child(
                        div()
                            .id("tabs-row")
                            .relative()
                            .flex()
                            .flex_row()
                            .flex_nowrap()
                            .items_center()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            // 只允许横向滚动；外层滚轮竖向滚动由此处的 mask 转成横向。
                            .overflow_x_scroll()
                            .track_scroll(&self.tab_scroll)
                            .lock_scroll_axis()
                            .children(tabs),
                    )
                    // 不放进被跟踪的标签子节点，滚动条自身不占标签编号。
                    .child(ScrollableMask::vertical_wheel(&self.tab_scroll)),
            )
            .when(self.tabs_overflow, |el| {
                el.child(
                    div()
                        .relative()
                        .flex()
                        .w_full()
                        .h(px(TAB_SCROLLBAR_HEIGHT))
                        .flex_shrink_0()
                        .child(scrollbar),
                )
            })
            .on_children_prepainted(move |_bounds, window, _cx| {
                let weak = overflow_entity.clone();
                let viewport_width = f32::from(window.viewport_size().width);
                // prepaint 阶段不直接改状态：下一帧同步溢出，变化时再触发一次布局。
                window.on_next_frame(move |_, cx| {
                    weak.update(cx, |app, cx| {
                        let overflow = app.tab_scroll.max_offset().x > px(0.5);
                        let mut relayout = false;
                        if app.tabs_overflow != overflow {
                            app.tabs_overflow = overflow;
                            relayout = true;
                        }
                        if app.tab_viewport_width != viewport_width {
                            app.tab_viewport_width = viewport_width;
                            if !app.docs.is_empty() {
                                app.reveal_active_tab = true;
                                relayout = true;
                            }
                        }
                        if relayout {
                            cx.notify();
                        }
                    })
                    .ok();
                });
            })
            .into_any_element()
    }

    /// 标签条总高度：单行 + 溢出时的独立滚动条 + 底部 1px 分隔线。
    fn tab_bar_height(&self) -> f32 {
        TAB_ROW_HEIGHT
            + 1.0
            + if self.tabs_overflow {
                TAB_SCROLLBAR_HEIGHT
            } else {
                0.0
            }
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
        let rows = match self.docs.get(self.active) {
            Some(doc) => {
                let text_len = doc.text.len();
                doc.outline
                    .iter()
                    .enumerate()
                    .map(|(ix, item)| {
                        let entity = entity.clone();
                        let offset = item.offset.min(text_len);
                        let end = offset.saturating_add(item.title.len()).min(text_len);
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
                            .child(item.title.clone())
                    })
                    .collect::<Vec<_>>()
            }
            None => Vec::new(),
        };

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
        if dy == 0.0 {
            return;
        }
        let (vw, vh) = self.viewport();
        if let Some(doc) = self.docs.get_mut(self.active) {
            let target = zoom_by_wheel(doc.zoom, dy);
            if doc.kind == DocKind::Image {
                let (w, h) = doc.image_size.unwrap_or((960, 640));
                let (zoom, sx, sy) = zoom_at_viewport_center(
                    doc.zoom,
                    doc.scroll_x,
                    doc.scroll_y,
                    target,
                    w as f32,
                    h as f32,
                    vw,
                    vh,
                );
                doc.zoom = zoom;
                doc.scroll_x = sx;
                doc.scroll_y = sy;
            } else {
                doc.zoom = target;
            }
        }
        self.image_scroll_drag = None;
        cx.notify();
    }

    fn image_scroll_geometry(&self, axis: ScrollAxis) -> Option<ThumbGeometry> {
        let doc = self.docs.get(self.active)?;
        if doc.kind != DocKind::Image {
            return None;
        }
        let (vw, vh) = self.viewport();
        let (w, h) = doc.image_size.unwrap_or((960, 640));
        let (_, _, cw, ch, _, _) = image_layout(
            doc.zoom.clamp(MIN_ZOOM, MAX_ZOOM),
            w as f32,
            h as f32,
            vw,
            vh,
        );
        match axis {
            ScrollAxis::Horizontal => thumb_geometry(vw, cw, doc.scroll_x, (vw - 16.0).max(24.0)),
            ScrollAxis::Vertical => thumb_geometry(vh, ch, doc.scroll_y, (vh - 16.0).max(24.0)),
        }
    }

    /// 鼠标按在图片滚动条上：从当前偏移与指针位置开始拖动。
    fn begin_image_drag(&mut self, axis: ScrollAxis, pointer: f32, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        let scroll = match axis {
            ScrollAxis::Horizontal => doc.scroll_x,
            ScrollAxis::Vertical => doc.scroll_y,
        };
        self.image_scroll_drag = self
            .image_scroll_geometry(axis)
            .map(|thumb| ScrollDrag::new(axis, pointer, scroll, thumb));
        cx.notify();
    }

    fn drag_image_to(
        &mut self,
        pointer_x: f32,
        pointer_y: f32,
        held: bool,
        cx: &mut Context<Self>,
    ) {
        if !held {
            if self.image_scroll_drag.take().is_some() {
                cx.notify();
            }
            return;
        }
        let Some(drag) = self.image_scroll_drag else {
            return;
        };
        let Some(doc) = self.docs.get_mut(self.active) else {
            self.image_scroll_drag = None;
            return;
        };
        if doc.kind != DocKind::Image {
            self.image_scroll_drag = None;
            return;
        }
        match drag.axis {
            ScrollAxis::Horizontal => doc.scroll_x = drag.scroll_at(pointer_x),
            ScrollAxis::Vertical => doc.scroll_y = drag.scroll_at(pointer_y),
        }
        cx.notify();
    }

    fn image_view(&self, entity: &Entity<Self>, cx: &mut Context<Self>, doc: &Doc) -> AnyElement {
        let theme = cx.theme().clone();
        let backdrop = self.settings.image_backdrop;
        let (w, h) = doc.image_size.unwrap_or((960, 640));
        let zoom = doc.zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let path = doc.path.clone().unwrap_or_default();

        let (vw, vh) = self.viewport();
        let (width, height, content_w, content_h, _, _) =
            image_layout(zoom, w as f32, h as f32, vw, vh);
        let max_x = max_scroll(content_w, vw);
        let max_y = max_scroll(content_h, vh);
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

        // 横向和纵向滚动条叠在画布边缘；仅在内容确实超出视口时出现。
        // 轨道给拖动留出 12px 命中宽度，滑块跟随内容比例。
        let mut bars = div().absolute().top_0().left_0().size_full();
        let vertical_track = (vh - 16.0).max(24.0);
        if let Some(thumb) = thumb_geometry(vh, content_h, sy, vertical_track) {
            let on_down = {
                let entity = entity.clone();
                move |ev: &MouseDownEvent, _window: &mut Window, cx: &mut App| {
                    let pointer = f32::from(ev.position.y);
                    entity.update(cx, |app, cx| {
                        app.begin_image_drag(ScrollAxis::Vertical, pointer, cx)
                    });
                }
            };
            bars = bars.child(
                div()
                    .id("image-vscroll-track")
                    .absolute()
                    .right(px(2.0))
                    .top(px(8.0))
                    .w(px(12.0))
                    .h(px(vertical_track))
                    .rounded_full()
                    .bg(theme.colors.border)
                    .child(
                        div()
                            .id("image-vscroll-thumb")
                            .absolute()
                            .left(px(2.0))
                            .top(px(thumb.offset))
                            .w(px(8.0))
                            .h(px(thumb.len))
                            .rounded_full()
                            .bg(theme.colors.muted_foreground)
                            .hover(|style| style.bg(theme.colors.foreground))
                            .on_mouse_down(MouseButton::Left, on_down),
                    ),
            );
        }
        let horizontal_track = (vw - 16.0).max(24.0);
        if let Some(thumb) = thumb_geometry(vw, content_w, sx, horizontal_track) {
            let on_down = {
                let entity = entity.clone();
                move |ev: &MouseDownEvent, _window: &mut Window, cx: &mut App| {
                    let pointer = f32::from(ev.position.x);
                    entity.update(cx, |app, cx| {
                        app.begin_image_drag(ScrollAxis::Horizontal, pointer, cx)
                    });
                }
            };
            bars = bars.child(
                div()
                    .id("image-hscroll-track")
                    .absolute()
                    .left(px(8.0))
                    .bottom(px(2.0))
                    .w(px(horizontal_track))
                    .h(px(12.0))
                    .rounded_full()
                    .bg(theme.colors.border)
                    .child(
                        div()
                            .id("image-hscroll-thumb")
                            .absolute()
                            .left(px(thumb.offset))
                            .top(px(2.0))
                            .w(px(thumb.len))
                            .h(px(8.0))
                            .rounded_full()
                            .bg(theme.colors.muted_foreground)
                            .hover(|style| style.bg(theme.colors.foreground))
                            .on_mouse_down(MouseButton::Left, on_down),
                    ),
            );
        }

        let mut stage = div()
            .id("image-stage")
            .relative()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .on_scroll({
                let entity = entity.clone();
                move |ev: &ScrollEvent, _window, cx| {
                    let (mut dx, mut dy) = wheel_delta(ev);
                    if ev.modifiers.shift && dx.abs() < f32::EPSILON {
                        dx = dy;
                        dy = 0.0;
                    }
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
            .on_mouse_move({
                let entity = entity.clone();
                move |ev: &MouseMoveEvent, _window, cx| {
                    let (x, y) = (f32::from(ev.position.x), f32::from(ev.position.y));
                    entity.update(cx, |app, cx| app.drag_image_to(x, y, ev.dragging(), cx));
                }
            })
            .on_mouse_up(MouseButton::Left, {
                let entity = entity.clone();
                move |_, _, cx| {
                    entity.update(cx, |app, _cx| app.image_scroll_drag = None);
                }
            })
            .on_mouse_up_out(MouseButton::Left, {
                let entity = entity.clone();
                move |_, _, cx| {
                    entity.update(cx, |app, _cx| app.image_scroll_drag = None);
                }
            });

        stage = match backdrop {
            ImageBackdrop::Plain => stage.bg(theme.colors.background),
            ImageBackdrop::Dark => stage.bg(rgb(0x1B1D21)),
            ImageBackdrop::Checker => stage.child(checkerboard()),
        };

        stage.child(content).child(bars).into_any_element()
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

    fn open_folder(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        // 目录扫描放到工作线程；结果由 tick 取回，主线程在此之间仍可编辑和切标签。
        let root = path.to_path_buf();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(FolderTree::new(&root));
        });
        self.folder_scan = Some(rx);
        let input = self.folder_input.clone();
        input.update(cx, |state, cx| state.set_value("", window, cx));
        self.notify_message(format!("正在后台读取目录 {}…", path.display()), cx);
        cx.notify();
    }

    fn close_folder(&mut self, cx: &mut Context<Self>) {
        self.folder = None;
        self.folder_scan = None;
        self.folder_keyboard = false;
        cx.notify();
    }

    fn toggle_folder_entry(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(folder) = &mut self.folder {
            folder.toggle(&path);
        }
        cx.notify();
    }

    fn refresh_folder(&mut self, cx: &mut Context<Self>) {
        if let Some(folder) = self.folder.as_mut() {
            folder.refresh();
            let count = folder.entries.len();
            let truncated = folder.truncated();
            self.notify_message(
                if truncated {
                    format!("目录已刷新：前 {count} 项，超出深度或数量上限未完全显示")
                } else {
                    format!("目录已刷新：{count} 项")
                },
                cx,
            );
        }
        cx.notify();
    }

    fn handle_folder_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(folder) = self.folder.as_mut() else {
            return false;
        };
        let Some(entry) = folder.visible_entry(folder.selected).cloned() else {
            if key == "f5" {
                self.refresh_folder(cx);
                return true;
            }
            return false;
        };
        match key {
            "up" | "down" => {
                folder.move_selection(key == "down");
                self.folder_scroll
                    .scroll_to_item(folder.selected, ScrollStrategy::Center);
                cx.notify();
                true
            }
            "left" => {
                if entry.dir && !folder.collapsed.contains(&entry.path) {
                    folder.toggle(&entry.path);
                } else if let Some(parent) = entry.path.parent() {
                    if parent != folder.root {
                        if let Some(pos) = folder.visible_pos(parent) {
                            folder.selected = pos;
                            self.folder_scroll
                                .scroll_to_item(pos, ScrollStrategy::Center);
                        }
                    }
                }
                cx.notify();
                true
            }
            "right" => {
                if entry.dir && folder.collapsed.contains(&entry.path) {
                    folder.expand(&entry.path);
                }
                cx.notify();
                true
            }
            "enter" => {
                if entry.dir {
                    if let Some(folder) = self.folder.as_mut() {
                        folder.toggle(&entry.path);
                    }
                } else {
                    self.open_path(&entry.path, window, cx);
                }
                cx.notify();
                true
            }
            "f5" => {
                self.refresh_folder(cx);
                true
            }
            _ => false,
        }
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
        let mono_font = self.settings.mono_font.clone();
        let folder_keyboard = self.folder_keyboard;
        let row_sizes = std::rc::Rc::new(vec![
            size(px(self.folder_width), px(22.0));
            folder.visible_len()
        ]);
        let row_entity = entity.clone();
        let list = v_virtual_list(
            entity.clone(),
            "folder-list",
            row_sizes,
            move |app, range, _window, _cx| {
                let Some(folder) = app.folder.as_ref() else {
                    return Vec::new();
                };
                range
                    .filter_map(|index| {
                        let entry = folder.visible_entry(index)?;
                        let is_active = !active_key.is_empty() && entry.key == active_key;
                        let is_selected = folder_keyboard && folder.selected == index;
                        let collapsed = entry.dir && folder.collapsed.contains(&entry.path);
                        let indent = px(8.0 + entry.depth as f32 * 12.0);
                        let icon = if entry.dir {
                            if collapsed {
                                "\u{f07b}"
                            } else {
                                "\u{f07c}"
                            }
                        } else {
                            crate::fileicon::glyph(&entry.name)
                        };
                        let color = if is_active || is_selected {
                            theme.colors.accent
                        } else if entry.dir {
                            theme.colors.foreground
                        } else {
                            theme.colors.muted_foreground
                        };
                        let icon_color: Hsla = if is_active {
                            theme.colors.accent
                        } else if entry.dir {
                            rgb(0x8FA6C8).into()
                        } else {
                            rgb(crate::fileicon::color(&entry.name)).into()
                        };
                        let path = entry.path.clone();
                        let name = entry.name.clone();
                        let is_dir = entry.dir;
                        let entity = row_entity.clone();
                        Some(
                            div()
                                .id(("folder-row", index))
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
                                .when(is_active || is_selected, |el| {
                                    el.bg(theme.colors.list_hover)
                                })
                                .hover(|style| style.bg(theme.colors.list_hover))
                                .child(
                                    div()
                                        .w(px(15.0))
                                        .flex()
                                        .justify_center()
                                        .text_sm()
                                        .text_color(icon_color)
                                        .font_family(mono_font.clone())
                                        .child(icon),
                                )
                                .child(div().overflow_hidden().whitespace_nowrap().child(name))
                                .on_click(move |_, window, cx| {
                                    entity.update(cx, |app, cx| {
                                        if is_dir {
                                            app.toggle_folder_entry(path.clone(), cx);
                                        } else {
                                            app.open_path(&path, window, cx);
                                        }
                                    });
                                }),
                        )
                    })
                    .collect()
            },
        )
        .track_scroll(&self.folder_scroll)
        .flex_1()
        .min_h_0()
        .w_full();

        div()
            .w(px(self.folder_width))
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
                            .id("folder-refresh")
                            .cursor_pointer()
                            .text_xs()
                            .text_color(theme.colors.muted_foreground)
                            .hover(|style| style.text_color(theme.colors.foreground))
                            .child("↻")
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |app, cx| app.refresh_folder(cx));
                                }
                            }),
                    )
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
            .child(
                div()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(theme.colors.border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                Editor::new(&self.folder_input)
                                    .with_size(Size::Small)
                                    .h(px(26.0)),
                            )
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(theme.colors.muted_foreground)
                                    .child(if folder_keyboard {
                                        "键盘选择：↑↓ 移动 · Enter 打开 · ←→ 折叠/展开 · F5 刷新 · Esc 返回输入"
                                    } else {
                                        "输入即筛选 · F6 聚焦目录 · F5 刷新"
                                    }),
                            ),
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
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .py_1()
                    .child(list)
                    .child(Scrollbar::vertical(&self.folder_scroll)),
            )
            .into_any_element()
    }

    fn preview_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let width = self.settings.preview_width;
        let Some(doc) = self.docs.get_mut(self.active) else {
            return div().into_any_element();
        };
        let base = doc.path.as_deref().and_then(|p| p.parent());
        let cached = doc
            .preview
            .as_ref()
            .filter(|cache| cache.source == doc.text && cache.base.as_deref() == base)
            .map(|cache| cache.body.clone());
        let body = match cached {
            Some(body) => body,
            None => {
                let body: SharedString =
                    crate::mdpaths::rewrite_image_paths(&doc.text, base).into();
                doc.preview = Some(PreviewCache {
                    source: doc.text.clone(),
                    base: base.map(Path::to_path_buf),
                    body: body.clone(),
                });
                body
            }
        };
        let (inline_foreground, inline_background) = look::inline_code_colors();
        let inline_code = StyleRefinement::default()
            .text_color(inline_foreground)
            .bg(inline_background);
        div()
            .w(px(width))
            .h_full()
            .border_l_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.background)
            .overflow_y_scrollbar()
            .child(
                div()
                    .p_4()
                    .child(markdown(body).inline_code_style(inline_code)),
            )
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
            // 未保存只在状态栏留一个冷白小点，不用文字吵闹。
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

    /// 设置窗口：SpaceX 夜间双栏面板，取自 `DESIGN-spacex.md` 与 RustShell 参考实现。
    ///
    /// - 窗口铺满纯黑遮罩，中央是 904×720 上限的描边面板；左栏固定品牌与竖排分页；
    /// - 右栏是 56px Inter ExtraBold 全大写标题 + 冷白中文说明，关闭是幽灵胶囊；
    /// - 外观页左列是可选项，右列是占据剩余空间的实时高亮编辑器预览；
    /// - 底栏用发丝线与正文分开，重置是安静的文字操作，完成是白描边幽灵胶囊；
    /// - 小窗口只受屏幕尺寸限制，正文始终可以独立纵向滚动。
    fn settings_panel(&mut self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let page = self.settings_page;
        let night = rgb(look::CANVAS_NIGHT);
        let hairline = rgb(look::HAIRLINE_ON_DARK);
        let white = rgb(look::ON_PRIMARY);
        let cool_white = rgb(look::ON_PRIMARY_MUTE);
        let display_index = SettingsPage::ALL
            .iter()
            .position(|item| *item == page)
            .unwrap_or(0);
        let rail = settings_rail(entity, page);

        let masthead = div()
            .flex()
            .items_start()
            .justify_between()
            .gap_4()
            .flex_shrink_0()
            .px(px(28.0))
            .pt(px(24.0))
            .pb(px(16.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(10.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(cool_white)
                            .whitespace_nowrap()
                            .child(format!(
                                "RUSTOPEN  /  SETTINGS  /  {:02}",
                                display_index + 1
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(52.0))
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .line_height(px(56.0))
                            .text_color(white)
                            .whitespace_nowrap()
                            .child(settings_title_en(page)),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .line_height(px(18.0))
                            .text_color(cool_white)
                            .child(page.hint()),
                    ),
            )
            .child({
                let entity = entity.clone();
                spacex_pill("settings-close", "关闭 · ESC", move |_, cx| {
                    entity.update(cx, |app, cx| {
                        app.show_settings = false;
                        cx.notify();
                    });
                })
            });

        let body = self.settings_page_body(entity, cx);
        let content = if page == SettingsPage::Appearance {
            div().flex_1().min_h_0().child(body).into_any_element()
        } else {
            div()
                .id("settings-form-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .px(px(28.0))
                .pb(px(24.0))
                .child(body)
                .into_any_element()
        };

        let footer = div()
            .h(px(64.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .px(px(28.0))
            .border_t_1()
            .border_color(hairline)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().size(px(6.0)).rounded_full().bg(white))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(cool_white)
                            .whitespace_nowrap()
                            .child("改动即时生效 · 自动保存"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .when(page == SettingsPage::Appearance, |this| {
                        this.child(
                            div()
                                .text_size(px(10.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(cool_white)
                                .whitespace_nowrap()
                                .mr(px(8.0))
                                .child("↑ ↓  切换配色"),
                        )
                    })
                    .when(page != SettingsPage::Keys, |this| {
                        let entity = entity.clone();
                        this.child(spacex_text_action(
                            "settings-reset",
                            "恢复本页默认",
                            move |window, cx| {
                                entity.update(cx, |app, cx| app.reset_settings_page(window, cx));
                            },
                        ))
                    })
                    .child({
                        let entity = entity.clone();
                        spacex_pill("settings-done", "完成", move |_, cx| {
                            entity.update(cx, |app, cx| {
                                app.show_settings = false;
                                cx.notify();
                            });
                        })
                    }),
            );

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(night)
            .font_family(look::FONT_DISPLAY)
            .text_color(white)
            .child(
                div()
                    .id("settings-sheet")
                    .w_full()
                    .max_w(px(904.0))
                    .h_full()
                    .max_h(px(720.0))
                    .flex()
                    .flex_col()
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(hairline)
                    .bg(night)
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .child(rail)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .flex()
                                    .flex_col()
                                    .bg(night)
                                    .child(masthead)
                                    .child(content),
                            ),
                    )
                    .child(footer),
            )
            .into_any_element()
    }
    /// 只构建当前页的表单内容。
    fn settings_page_body(&self, entity: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let s = &self.settings;
        let mut groups: Vec<AnyElement> = Vec::new();

        match self.settings_page {
            SettingsPage::Appearance => {
                // 主题模式已经取消。这里不构建通用表单，而是把整块右栏交给
                // 「选项列表 + 实时语法高亮预览」，让配色本身成为页面的主体。
                return appearance_settings_body(&theme, entity, s.code_theme);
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
                    None => div().text_sm().child(s.ui_font.clone()).into_any_element(),
                };

                groups.push(settings_group(
                    &theme,
                    Some("字体"),
                    vec![
                        settings_row(
                            &theme,
                            "代码字体",
                            Some(format!("可用字体共 {} 个，可搜索", self.mono_fonts.len()).into()),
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
                                    Button::new("font-dir-rescan")
                                        .label("重新扫描")
                                        .small()
                                        .ghost()
                                        .on_click(move |_, _, cx| {
                                            entity.update(cx, |app, cx| {
                                                app.apply_font_dir(cx);
                                                app.notify_message(
                                                    "已重新扫描字体目录".to_string(),
                                                    cx,
                                                );
                                            });
                                        })
                                })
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
                            settings_switch(
                                "set-gutter",
                                entity,
                                s.show_line_numbers,
                                |app, on| app.settings.show_line_numbers = on,
                            ),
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
                            settings_switch(
                                "set-whitespace",
                                entity,
                                s.show_whitespace,
                                |app, on| app.settings.show_whitespace = on,
                            ),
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
                let backdrop_labels: Vec<&'static str> = ImageBackdrop::all()
                    .iter()
                    .map(|mode| mode.label())
                    .collect();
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
                            |app, index| {
                                app.settings.preview_width = [480.0, 560.0, 720.0, 900.0][index]
                            },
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
                                    app.settings.autosave_seconds = [0u32, 10, 30, 60][index]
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
                        .label(if busy {
                            "检查中…"
                        } else {
                            "检查并下载"
                        })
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
                                .label(if skipped {
                                    "取消跳过"
                                } else {
                                    "跳过这个版本"
                                })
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
                let rows = commands::COMMANDS
                    .iter()
                    .map(|command| {
                        let keys: Vec<&'static str> = if command.shortcut.is_empty() {
                            vec!["无默认快捷键"]
                        } else {
                            command.shortcut.split('+').collect()
                        };
                        shortcut_row(&theme, command.label, &keys)
                    })
                    .collect::<Vec<_>>();
                groups.push(settings_group(
                    &theme,
                    Some("全部快捷键（Ctrl+Shift+P 打开命令与已打开标签）"),
                    rows,
                ));
            }
        }

        div()
            .flex()
            .flex_col()
            .gap_6()
            .children(groups)
            .into_any_element()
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
            let index = self.pending_close_tabs.last().copied().unwrap_or(0);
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
                                        app.pending_close_tabs.clear();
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
                                        } else if let Some(index) = app.pending_close_tabs.pop() {
                                            app.discard_pending_tab(index, cx);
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
                                                } else if let Some(index) =
                                                    app.pending_close_tabs.last().copied()
                                                {
                                                    // 未命名文档先走另存为；对话框确认后，
                                                    // save_doc_to 会接着关闭这一项和队列余下的标签。
                                                    if app
                                                        .docs
                                                        .get(index)
                                                        .is_some_and(|doc| doc.path.is_none())
                                                    {
                                                        app.save_as(index, window, cx);
                                                    } else if app.save_doc(index, cx) {
                                                        app.finish_pending_tab(index, cx);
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

    fn close_behavior_dialog(
        &mut self,
        entity: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let minimize = entity.clone();
        let quit = entity.clone();
        let cancel = entity.clone();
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
                    .w(px(470.0))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded_lg()
                    .bg(theme.colors.popover)
                    .border_1()
                    .border_color(theme.colors.border)
                    .child(div().text_lg().child("关闭窗口时怎么处理？"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.colors.muted_foreground)
                            .child("最小化到托盘会保留标签、未保存内容和全局热键；彻底退出仍会先保护未保存文档。可在设置中随时更改。"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(Button::new("close-hint-cancel").label("取消").small().on_click({
                                move |_, _, cx| {
                                    cancel.update(cx, |app, cx| {
                                        app.close_hint = false;
                                        cx.notify();
                                    });
                                }
                            }))
                            .child(Button::new("close-hint-quit").label("彻底退出").small().on_click({
                                move |_, window, cx| {
                                    quit.update(cx, |app, cx| {
                                        app.close_hint = false;
                                        app.settings.run_in_background = false;
                                        app.settings.tray_close_ack = true;
                                        let _ = app.settings.save();
                                        app.sync_tray();
                                        if app.request_close(window, cx) {
                                            window.remove_window();
                                        }
                                    });
                                }
                            }))
                            .child(Button::new("close-hint-tray").label("最小化到托盘（记住）").small().primary().on_click({
                                move |_, window, cx| {
                                    minimize.update(cx, |app, cx| {
                                        app.close_hint = false;
                                        app.settings.tray_close_ack = true;
                                        let _ = app.settings.save();
                                        app.sync_session();
                                        let _ = app.session.save();
                                        window.minimize_window();
                                        cx.notify();
                                    });
                                }
                            })),
                    ),
            )
            .into_any_element()
    }

    fn save_conflict_dialog(
        &mut self,
        entity: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(index) = self.save_conflict else {
            return div().into_any_element();
        };
        let title = self
            .docs
            .get(index)
            .map(|doc| doc.title.clone())
            .unwrap_or_default();
        let conflict_entity = entity.clone();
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
                    .w(px(520.0))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded_lg()
                    .bg(theme.colors.popover)
                    .border_1()
                    .border_color(theme.colors.border)
                    .child(div().text_lg().child(format!("「{title}」在磁盘上已变更")))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.colors.muted_foreground)
                            .child("本次保存已暂停，原文件和你的内存修改都还在。重新载入会丢弃内存中的修改；另存为会保留当前内容到新文件。"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(Button::new("conflict-cancel").label("稍后处理").small().on_click({
                                let entity = cancel_entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |app, cx| {
                                        app.save_conflict = None;
                                        cx.notify();
                                    });
                                }
                            }))
                            .child(Button::new("conflict-reload").label("重新载入磁盘版本").small().on_click({
                                let entity = conflict_entity.clone();
                                move |_, window, cx| {
                                    entity.update(cx, |app, cx| {
                                        app.save_conflict = None;
                                        app.reload_index(index, window, cx, true);
                                        app.finish_pending_tab(index, cx);
                                        cx.notify();
                                    });
                                }
                            }))
                            .child(Button::new("conflict-save-as").label("另存为…").small().on_click({
                                let entity = conflict_entity.clone();
                                move |_, window, cx| {
                                    entity.update(cx, |app, cx| {
                                        app.save_conflict = None;
                                        app.save_as(index, window, cx);
                                    });
                                }
                            }))
                            .child(Button::new("conflict-overwrite").label("覆盖磁盘版本").small().primary().on_click({
                                let entity = conflict_entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |app, cx| {
                                        if app.save_doc_checked(index, true, cx) {
                                            app.finish_pending_tab(index, cx);
                                        }
                                        cx.notify();
                                    });
                                }
                            })),
                    ),
            )
            .into_any_element()
    }

    fn replace_limit_dialog(
        &mut self,
        entity: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(_) = self.replace_confirm else {
            return div().into_any_element();
        };
        let shown = self.find.matches.len();
        let cancel_entity = entity.clone();
        let confirm_entity = entity.clone();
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
                    .w(px(500.0))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded_lg()
                    .bg(theme.colors.popover)
                    .border_1()
                    .border_color(theme.colors.border)
                    .child(div().text_lg().child("全部替换范围较大"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.colors.muted_foreground)
                            .child(format!("当前只是预览上限（至少 {shown} 处），尚未改动正文。继续会扫描整篇文档并一次替换所有匹配，可用 Ctrl+Z 一步撤销。")),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(Button::new("replace-limit-cancel").label("取消").small().on_click({
                                let entity = cancel_entity.clone();
                                move |_, window, cx| {
                                    entity.update(cx, |app, cx| {
                                        app.replace_confirm = None;
                                        app.focus_find_field(true, window, cx);
                                        cx.notify();
                                    });
                                }
                            }))
                            .child(Button::new("replace-limit-confirm").label("全量替换").small().primary().on_click({
                                let entity = confirm_entity.clone();
                                move |_, window, cx| {
                                    entity.update(cx, |app, cx| app.confirm_replace_all(window, cx));
                                }
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for RustOpenApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.hwnd = window_hwnd(window).unwrap_or(self.hwnd);
        if self.palette_confirm && self.palette_open {
            self.palette_confirm = false;
            self.execute_palette_selection(window, cx);
        }
        self.sync_tray();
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
                    PendingAction::CompareFile(path) => self.compare_file_picked(path, cx),
                }
            }
        }
        if self.pending_quit_from_tray {
            self.pending_quit_from_tray = false;
            self.quitting = true;
            if self.request_close(window, cx) {
                window.remove_window();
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
        let compare_active = self.compare.is_viewing();

        // 记录内容区可视尺寸：图片 / PDF 的滚动范围与「适应」都靠它。
        let viewport = window.viewport_size();
        let window_width = f32::from(viewport.width);
        let mut vw = window_width - 24.0;
        if self.folder.is_some() {
            vw -= 280.0;
        }
        if self.outline_open && !image_active && !compare_active {
            vw -= 220.0;
        }
        self.viewport_w = vw.max(160.0);
        self.viewport_h = (f32::from(viewport.height)
            - TITLE_BAR_HEIGHT
            - self.tab_bar_height()
            - 26.0)
            .max(160.0);

        let body: AnyElement = if compare_active {
            self.compare_workspace(&entity, cx)
        } else if self.docs.is_empty() {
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
                Some(self.preview_view(cx))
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
            .child(self.title_bar(&entity, window_width, window))
            .child(self.tabs(&entity, window_width, cx))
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
                    .when(
                        self.outline_open && !image_active && !compare_active,
                        |el| el.child(self.outline_panel(&entity, cx)),
                    )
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
                                        .id("message-toast")
                                        .px_3()
                                        .py_1()
                                        .rounded_md()
                                        .bg(theme.colors.popover)
                                        .border_1()
                                        .border_color(theme.colors.border)
                                        .text_xs()
                                        .text_color(theme.colors.foreground)
                                        .cursor_pointer()
                                        .hover(|style| style.border_color(theme.colors.accent))
                                        .on_click({
                                            let entity = entity.clone();
                                            move |_, _, cx| {
                                                entity.update(cx, |app, cx| {
                                                    app.show_activity = true;
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .child(format!("{}  ·  查看记录", self.message)),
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
        if self.pending_close || !self.pending_close_tabs.is_empty() {
            root = root.child(self.confirm_dialog(&entity, cx));
        }
        if self.encoding_menu {
            root = root.child(self.encoding_popup(&entity, cx));
        }
        if self.pending_binary.is_some() {
            root = root.child(self.binary_dialog(&entity, cx));
        }
        if self.save_conflict.is_some() {
            root = root.child(self.save_conflict_dialog(&entity, cx));
        }
        if self.replace_confirm.is_some() {
            root = root.child(self.replace_limit_dialog(&entity, cx));
        }
        if self.close_hint {
            root = root.child(self.close_behavior_dialog(&entity, cx));
        }
        if self.compare.is_overlay_open() {
            root = root.child(self.compare_overlay(&entity, cx));
        }
        if self.palette_open {
            root = root.child(self.palette_overlay(&entity, cx));
        }
        if self.show_activity && !self.palette_open {
            root = root.child(self.activity_overlay(&entity, cx));
        }
        root
    }
}

// -------------------------------------------------------------------- 小组件

/// 同级目录中的上一张 / 下一张图片，按文件名不区分大小写排序，到两端即停。
fn adjacent_image(path: &Path, forward: bool) -> Option<PathBuf> {
    let dir = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut images: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|entry| entry.is_file() && RustOpenApp::is_image(entry))
        .collect();
    images.sort_by_cached_key(|entry| {
        let name = entry.file_name().unwrap_or_default().to_os_string();
        (name.to_string_lossy().to_lowercase(), name)
    });
    let index = images
        .iter()
        .position(|entry| entry.as_path() == path)
        .or_else(|| {
            let current = crate::folder::path_key(path);
            images
                .iter()
                .position(|entry| crate::folder::path_key(entry) == current)
        })?;
    let target = if forward {
        index + 1
    } else {
        index.checked_sub(1)?
    };
    images.get(target).cloned()
}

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

/// 最大化 / 还原。GPUI 的 `zoom_window` 只负责最大化，已最大化的窗口要由
/// Windows 的 `SW_RESTORE` 还原；异步投递让本次 GPUI 鼠标派发先结束。
#[cfg(target_os = "windows")]
fn toggle_window_maximize(window: &mut Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    const SW_MAXIMIZE: i32 = 3;
    const SW_RESTORE: i32 = 9;
    unsafe extern "system" {
        fn ShowWindowAsync(hwnd: *mut core::ffi::c_void, command: i32) -> i32;
    }
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let command = if window.is_maximized() {
        SW_RESTORE
    } else {
        SW_MAXIMIZE
    };
    // SAFETY: hwnd 来自当前存活的 GPUI 窗口；ShowWindowAsync 只投递状态切换。
    unsafe {
        let _ = ShowWindowAsync(win32.hwnd.get() as *mut core::ffi::c_void, command);
    }
}

#[cfg(not(target_os = "windows"))]
fn toggle_window_maximize(window: &mut Window) {
    if !window.is_maximized() {
        window.zoom_window();
    }
}

/// 从自绘标题栏空白处发起原生拖动。GPUI 的 Windows 平台层没有接管
/// `start_window_move`，这里释放鼠标捕获后把 `SC_MOVE | HTCAPTION` 交给系统；
/// 最大化状态下系统也会按标题栏手势自动还原并继续拖动。
#[cfg(target_os = "windows")]
fn begin_window_drag(window: &mut Window) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    const WM_SYSCOMMAND: u32 = 0x0112;
    const SC_MOVE: usize = 0xF010;
    const HTCAPTION: usize = 0x0002;
    unsafe extern "system" {
        fn ReleaseCapture() -> i32;
        fn PostMessageW(
            hwnd: *mut core::ffi::c_void,
            msg: u32,
            wparam: usize,
            lparam: isize,
        ) -> i32;
    }
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return false;
    };
    let hwnd = win32.hwnd.get() as *mut core::ffi::c_void;
    // SAFETY: hwnd 属于当前窗口；先释放上游鼠标处理器的捕获，再异步进入系统移动循环。
    unsafe {
        ReleaseCapture();
        PostMessageW(hwnd, WM_SYSCOMMAND, SC_MOVE | HTCAPTION, 0) != 0
    }
}

#[cfg(not(target_os = "windows"))]
fn begin_window_drag(window: &mut Window) -> bool {
    window.start_window_move();
    true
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
        let hwnd = std::num::NonZeroIsize::new(self.0)
            .ok_or(raw_window_handle::HandleError::Unavailable)?;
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
        let raw = raw_window_handle::RawDisplayHandle::Windows(
            raw_window_handle::WindowsDisplayHandle::new(),
        );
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

/// 让 Windows 自绘的标题栏与 SpaceX 夜间画布连成一体。
///
/// GPUI 只画客户区，标题栏由 DWM 画，默认跟随系统浅色；这里恒设为沉浸式
/// 深色，并把标题栏底色、边框、标题文字分别钉成画布黑、发丝线、纯白。
/// `DWMWA_USE_IMMERSIVE_DARK_MODE` 在 Win10 1903+ 可用，老系统上调用
/// 失败也没有副作用，直接忽略。
fn sync_native_chrome(window: &mut Window) {
    let Some(hwnd) = window_hwnd(window) else {
        return;
    };

    let hwnd = hwnd as windows_sys::Win32::Foundation::HWND;
    let (caption, border, text) = look::window_frame();
    let dark = true;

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

/// 设置标题沿用参考稿的英文全大写大字，右侧副标题仍是中文。
fn settings_title_en(page: SettingsPage) -> &'static str {
    match page {
        SettingsPage::Appearance => "APPEARANCE",
        SettingsPage::Typography => "TYPOGRAPHY",
        SettingsPage::Editor => "EDITOR",
        SettingsPage::Preview => "PREVIEW",
        SettingsPage::Files => "FILES",
        SettingsPage::Update => "UPDATES",
        SettingsPage::Keys => "SHORTCUTS",
    }
}

/// SpaceX 幽灵胶囊：40px 高、全圆角、12px 加粗；近黑底 + 1px 纯白描边。
/// 悬停反白为冷白底黑字。面板里不再使用实心主按钮。
fn spacex_pill(
    id: &'static str,
    label: &'static str,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .h(px(40.0))
        .px(px(20.0))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded_full()
        .border_1()
        .cursor_pointer()
        .text_size(px(12.0))
        .font_weight(FontWeight::BOLD)
        .bg(rgb(look::CANVAS_NIGHT_SOFT))
        .border_color(rgb(look::ON_PRIMARY))
        .text_color(rgb(look::ON_PRIMARY))
        .hover(|this| {
            this.bg(rgb(look::CANVAS_COOL))
                .border_color(rgb(look::CANVAS_COOL))
            .text_color(rgb(look::INK))
        })
        .active(|this| {
            this.bg(rgb(look::HAIRLINE_ON_LIGHT))
                .border_color(rgb(look::HAIRLINE_ON_LIGHT))
                .text_color(rgb(look::INK))
        })
        .child(label)
        .on_click(move |_, window, cx| on_click(window, cx))
        .into_any_element()
}

/// 次要操作：无填充、无描边的文字按钮，悬停时才浮出近黑底。
fn spacex_text_action(
    id: &'static str,
    label: &'static str,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .h(px(36.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(px(4.0))
        .cursor_pointer()
        .text_size(px(12.0))
        .text_color(rgb(look::ON_PRIMARY_MUTE))
        .hover(|this| {
            this.bg(rgb(look::ROW_HOVER))
                .text_color(rgb(look::ON_PRIMARY))
        })
        .child(label)
        .on_click(move |_, window, cx| on_click(window, cx))
        .into_any_element()
}

/// 左栏：小号字标 + 一条短白线 + 竖排编号分页。没有胶囊描边，选中项整行反白。
fn settings_rail(entity: &Entity<RustOpenApp>, page: SettingsPage) -> AnyElement {
    let hairline = rgb(look::HAIRLINE_ON_DARK);
    let white = rgb(look::ON_PRIMARY);
    let cool_white = rgb(look::ON_PRIMARY_MUTE);
    div()
        .w(px(216.0))
        .flex_shrink_0()
        .h_full()
        .flex()
        .flex_col()
        .bg(rgb(look::CANVAS_NIGHT_SOFT))
        .border_r_1()
        .border_color(hairline)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .px(px(24.0))
                .pt(px(26.0))
                .child(
                    div()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .text_color(white)
                        .whitespace_nowrap()
                        .child("RUSTOPEN"),
                )
                .child(
                    div()
                        .text_size(px(9.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(cool_white)
                        .whitespace_nowrap()
                        .child("DESKTOP EDITOR"),
                )
                .child(div().mt(px(16.0)).w(px(24.0)).h(px(2.0)).bg(white)),
        )
        .child(
            div()
                .id("settings-rail-scroll")
                .mt(px(28.0))
                .px(px(12.0))
                .flex()
                .flex_col()
                .gap(px(3.0))
                .children(
                    SettingsPage::ALL
                        .iter()
                        .map(|item| settings_nav_item(entity, *item, *item == page)),
                ),
        )
        .child(
            div()
                .mt_auto()
                .px(px(24.0))
                .pb(px(22.0))
                .flex()
                .items_center()
                .gap(px(7.0))
                .child(div().size(px(5.0)).rounded_full().bg(white))
                .child(
                    div()
                        .text_size(px(9.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(cool_white)
                        .whitespace_nowrap()
                        .child("SPACEX NIGHT"),
                ),
        )
        .into_any_element()
}

/// 设置分页：44px 整行点击区，编号靠左、名称紧随其后；选中反白为冷白底黑字。
fn settings_nav_item(entity: &Entity<RustOpenApp>, page: SettingsPage, active: bool) -> AnyElement {
    let entity = entity.clone();
    let index = SettingsPage::ALL
        .iter()
        .position(|item| *item == page)
        .unwrap_or(0)
        + 1;
    div()
        .id(format!("settings-tab-{}", page.label()))
        .w_full()
        .h(px(44.0))
        .px(px(14.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .rounded(px(4.0))
        .cursor_pointer()
        .bg(if active {
            rgb(look::CANVAS_COOL)
        } else {
            rgb(look::CANVAS_NIGHT_SOFT)
        })
        .text_color(if active {
            rgb(look::INK)
        } else {
            rgb(look::ON_PRIMARY_MUTE)
        })
        .hover(move |this| {
            if active {
                this
            } else {
                this.bg(rgb(look::ROW_HOVER))
                    .text_color(rgb(look::ON_PRIMARY))
            }
        })
        .child(
            div()
                .text_size(px(10.0))
                .font_weight(FontWeight::BOLD)
                .opacity(0.58)
                .child(format!("{:02}", index)),
        )
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(if active {
                    FontWeight::BOLD
                } else {
                    FontWeight::MEDIUM
                })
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

/// 一组设置：小号加粗的分组眉题 + 一块近黑薄片，行与行之间插一条发丝线。
///
/// 眉题不再铺灰底：SpaceX 只让文字自己站住，容器用 1px 发丝线和 4px 圆角。
fn settings_group(
    _theme: &Theme,
    title: Option<&'static str>,
    rows: Vec<AnyElement>,
) -> AnyElement {
    let hairline = rgb(look::HAIRLINE_ON_DARK);
    let mut sheet = div()
        .flex()
        .flex_col()
        .rounded(px(4.0))
        .border_1()
        .border_color(hairline)
        .bg(rgb(look::CANVAS_NIGHT_SOFT))
        .overflow_hidden();

    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            sheet = sheet.child(div().h(px(1.0)).flex_shrink_0().bg(hairline));
        }
        sheet = sheet.child(row);
    }

    let mut group = div().flex().flex_col().gap(px(10.0));
    if let Some(title) = title {
        group = group.child(
            div()
                .px(px(2.0))
                .text_size(px(11.0))
                .font_weight(FontWeight::BOLD)
                .line_height(px(16.0))
                .text_color(rgb(look::ON_PRIMARY_MUTE))
                .child(title),
        );
    }
    group.child(sheet).into_any_element()
}

/// 一行设置：左边「标签 + 一句解释」，右边控件。
fn settings_row(
    _theme: &Theme,
    label: &'static str,
    desc: Option<SharedString>,
    control: impl IntoElement,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .min_h(px(50.0))
        .pl(px(14.0))
        .pr(px(10.0))
        .py(px(10.0))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap(px(3.0))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::BOLD)
                        .line_height(px(20.0))
                        .text_color(rgb(look::ON_PRIMARY))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(label),
                )
                .when_some(desc, |this, desc| {
                    this.child(
                        div()
                            .text_size(px(12.0))
                            .line_height(px(17.0))
                            .text_color(rgb(look::ON_PRIMARY_MUTE))
                            .max_w(px(420.0))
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
    _theme: &Theme,
    id: &'static str,
    entity: &Entity<RustOpenApp>,
    labels: &[&'static str],
    selected: usize,
    apply: F,
) -> AnyElement
where
    F: Fn(&mut RustOpenApp, usize) + 'static,
{
    // 分段控件自己画：纯黑轨道 + 发丝描边；选中项是冷白胶囊压黑字，
    // 未选中项是冷白字，悬停提亮到纯白。ButtonGroup 的选中态没有视觉差异。
    let entity = entity.clone();
    let apply = std::rc::Rc::new(apply);
    let mut track = div()
        .flex()
        .items_center()
        .gap(px(2.0))
        .p(px(2.0))
        .flex_shrink_0()
        .rounded_full()
        .border_1()
        .border_color(rgb(look::HAIRLINE_ON_DARK))
        .bg(rgb(look::CANVAS_NIGHT));
    for (index, label) in labels.iter().enumerate() {
        let is_on = selected == index;
        let entity = entity.clone();
        let apply = apply.clone();
        track = track.child(
            div()
                .id(format!("{id}-{index}"))
                .h(px(28.0))
                .px_3()
                .min_w(px(40.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .text_size(px(12.0))
                .when(is_on, |this| {
                    this.bg(rgb(look::CANVAS_COOL))
                        .text_color(rgb(look::INK))
                        .font_weight(FontWeight::BOLD)
                })
                .when(!is_on, |this| {
                    this.text_color(rgb(look::ON_PRIMARY_MUTE))
                        .font_weight(FontWeight::NORMAL)
                        .hover(|this| {
                            this.bg(rgb(look::ROW_HOVER))
                                .text_color(rgb(look::ON_PRIMARY))
                        })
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

/// 外观页正文：左列选代码配色，右列是一块会随选择即时换色的真实编辑器预览。
///
/// 这是整页唯一的功能区。界面自身固定为 SpaceX Night，不再出现主题模式、深浅分段
/// 或第二组「设置外观」控件；静态界面色板退到预览下方，只作一句说明的注脚。
fn appearance_settings_body(
    theme: &Theme,
    entity: &Entity<RustOpenApp>,
    selected: CodeTheme,
) -> AnyElement {
    let hairline = rgb(look::HAIRLINE_ON_DARK);
    let white = rgb(look::ON_PRIMARY);
    let cool_white = rgb(look::ON_PRIMARY_MUTE);

    let rows = CodeTheme::all()
        .iter()
        .enumerate()
        .map(|(index, scheme)| {
            let scheme = *scheme;
            settings_choice(
                entity,
                format!("code-theme-{}", scheme.label()),
                index + 1,
                scheme.label(),
                selected == scheme,
                code_swatch(codetheme::swatches(scheme, true)),
                move |app| app.settings.code_theme = scheme,
            )
        })
        .collect::<Vec<_>>();

    let options = div()
        .w(px(272.0))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(white)
                        .child("代码配色"),
                )
                .child(
                    div()
                        .text_size(px(9.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(cool_white)
                        .child(format!("{:02} OPTIONS", CodeTheme::all().len())),
                ),
        )
        .child(
            div()
                .mt(px(5.0))
                .text_size(px(11.0))
                .line_height(px(16.0))
                .text_color(cool_white)
                .child("选择语法高亮，编辑器即时生效。"),
        )
        .child(
            div()
                .mt(px(13.0))
                .flex()
                .flex_col()
                .rounded(px(4.0))
                .border_1()
                .border_color(hairline)
                .bg(rgb(look::CANVAS_NIGHT_SOFT))
                .overflow_hidden()
                .children(rows),
        )
        .child(
            div()
                .mt(px(12.0))
                .flex()
                .items_center()
                .gap(px(7.0))
                .child(div().size(px(4.0)).rounded_full().bg(cool_white))
                .child(
                    div()
                        .text_size(px(10.0))
                        .line_height(px(16.0))
                        .text_color(cool_white)
                        .child("仅影响代码高亮，界面外观保持固定。"),
                ),
        );

    let preview = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(9.0))
                .font_weight(FontWeight::BOLD)
                .text_color(cool_white)
                .child("LIVE PREVIEW"),
        )
        .child(
            div()
                .mt(px(5.0))
                .flex_shrink_0()
                .text_size(px(23.0))
                .font_weight(FontWeight::EXTRA_BOLD)
                .line_height(px(28.0))
                .text_color(white)
                .whitespace_nowrap()
                .child(selected.label()),
        )
        .child(
            div()
                .mt(px(2.0))
                .flex_shrink_0()
                .text_size(px(10.0))
                .text_color(cool_white)
                .child("Rust · 当前配色实景"),
        )
        .child(div().mt(px(12.0)).flex_1().min_h(px(216.0)).child(code_preview(theme, selected)))
        .child(
            div()
                .mt(px(13.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(10.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(white)
                                .child("界面外观固定 · SpaceX Night"),
                        )
                        .child(
                            div()
                                .text_size(px(9.0))
                                .text_color(cool_white)
                                .child("不随上方代码配色改变"),
                        ),
                )
                .child(fixed_style_swatch()),
        );

    div()
        .id("settings-appearance-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .px(px(28.0))
        .pb(px(22.0))
        .flex()
        .gap(px(20.0))
        .child(options)
        .child(preview)
        .into_any_element()
}

/// 编辑器里实际运行的 Tree-sitter 高亮器给预览源码着色。
///
/// 返回每一行的若干 `(行内字节范围, 生效样式)`；未命中的标识符、空白与标点用
/// `editor.foreground`。每次只算八行示例，不触碰打开文档的编辑器状态。
fn syntax_runs(code: &'static str, scheme: CodeTheme) -> Vec<Vec<(Range<usize>, HighlightStyle)>> {
    let mut highlighter = SyntaxHighlighter::new("rust");
    let rope = Rope::from_str(code);
    highlighter.update(None, &rope, None);
    let theme: HighlightTheme = serde_json::from_str(&codetheme::theme_json(scheme, true))
        .expect("codetheme::theme_json 必须可反序列化为 HighlightTheme");
    let fallback_fg: Hsla = rgb(codetheme::swatches(scheme, true)[1]).into();
    let foreground = theme.style.editor_foreground.unwrap_or(fallback_fg);
    let raw = highlighter.styles(&(0..code.len()), &theme);
    let mut cells: Vec<Option<HighlightStyle>> = vec![None; code.len()];
    for (range, style) in raw {
        for slot in &mut cells[range] {
            if slot.is_none() {
                *slot = Some(style);
            }
        }
    }

    let mut lines = Vec::new();
    let mut line_start = 0;
    for line in code.split('\n') {
        let line_end = line_start + line.len();
        let mut runs = Vec::new();
        let mut at = line_start;
        while at < line_end {
            let mut style = cells[at].unwrap_or_default();
            if style.color.is_none() {
                style.color = Some(foreground);
            }
            let mut until = at + 1;
            while until < line_end && cells[until] == cells[at] {
                until += 1;
            }
            runs.push((at - line_start..until - line_start, style));
            at = until;
        }
        lines.push(runs);
        line_start = line_end + 1;
    }
    lines
}

/// 配色单选项：SpaceX 列表行。选中行反白为冷白底黑字，其余是近黑薄片。
fn settings_choice(
    entity: &Entity<RustOpenApp>,
    id: String,
    index: usize,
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
        .gap_4()
        .h(px(44.0))
        .pl(px(12.0))
        .pr(px(10.0))
        .cursor_pointer()
        .bg(if selected {
            rgb(look::CANVAS_COOL)
        } else {
            rgb(look::CANVAS_NIGHT_SOFT)
        })
        .hover(move |this| {
            if selected {
                this
            } else {
                this.bg(rgb(look::ROW_HOVER))
            }
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .min_w_0()
                .child(
                    div()
                        .w(px(20.0))
                        .flex_shrink_0()
                        .text_size(px(10.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(if selected {
                            rgb(look::INK_MUTE)
                        } else {
                            rgb(look::ON_PRIMARY_MUTE)
                        })
                        .child(format!("{:02}", index)),
                )
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(if selected {
                            FontWeight::BOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if selected {
                            rgb(look::INK)
                        } else {
                            rgb(look::ON_PRIMARY)
                        })
                        .whitespace_nowrap()
                        .child(label),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_3()
                .child(preview)
                .child(
                    div()
                        .w(px(13.0))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(look::INK))
                        .child(if selected { "✓" } else { "" }),
                ),
        )
        .on_click(move |_, window, cx| {
            entity.update(cx, |app, cx| {
                apply(app);
                app.update_settings(window, cx);
            });
        })
        .into_any_element()
}

/// 固定界面外观的四枚注脚色样：画布黑 / 薄片近黑 / 冷白 / 发丝线。
/// 它们只是静态说明，不是按钮、选项或主题开关。
fn fixed_style_swatch() -> AnyElement {
    let hairline = rgb(look::HAIRLINE_ON_DARK);
    let tiles = [
        look::CANVAS_NIGHT,
        look::CANVAS_NIGHT_SOFT,
        look::CANVAS_COOL,
        look::HAIRLINE_ON_DARK,
    ];
    div()
        .flex()
        .items_center()
        .gap(px(3.0))
        .flex_shrink_0()
        .children(tiles.into_iter().map(|hex| {
            div()
                .size(px(10.0))
                .rounded(px(2.0))
                .border_1()
                .border_color(hairline)
                .bg(rgb(hex))
        }))
        .into_any_element()
}
/// 与编辑器同源的 Rust 示例：关键字、宏、函数、变量、字符串与标点都交给
/// `SyntaxHighlighter` 实际着色，不再由界面手写某几个 token 的颜色。
const APPEARANCE_SAMPLE: &str = "fn main() {
    let language = \"Rust\";
    let greeting = \"Hello, world!\";

    for ch in greeting.chars() {
        print!(\"{ch}\");
    }

    let ready = true;
    let count: usize = 100;
    if ready && count > 0 {
        println!(\"Ready to write.\");
    }
}";

/// 当前代码配色的实景预览：真正的编辑器画布 + Tree-sitter 高亮结果。
/// 选定方案后整块画布、正文、关键字、字符串与字重即时切换。
fn code_preview(theme: &Theme, scheme: CodeTheme) -> AnyElement {
    let [canvas, fg, _, _] = codetheme::swatches(scheme, true);
    let hairline = rgb(look::HAIRLINE_ON_DARK);
    let mono = theme.mono_font_family.clone();
    let highlighted = syntax_runs(APPEARANCE_SAMPLE, scheme);
    let lines: Vec<&'static str> = APPEARANCE_SAMPLE.lines().collect();

    div()
        .size_full()
        .flex()
        .flex_col()
        .rounded(px(4.0))
        .border_1()
        .border_color(hairline)
        .bg(rgb(canvas))
        .overflow_hidden()
        .child(
            div()
                .h(px(36.0))
                .flex_shrink_0()
                .px(px(14.0))
                .flex()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(hairline)
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_size(px(11.0))
                        .text_color(rgb(fg))
                        .child("main.rs"),
                )
                .child(
                    div()
                        .text_size(px(9.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(fg))
                        .opacity(0.54)
                        .child("RUST  /  UTF-8"),
                ),
        )
        .child(
            div()
                .p(px(14.0))
                .flex()
                .flex_col()
                .children(highlighted.into_iter().enumerate().map(|(line_index, runs)| {
                    let source = lines.get(line_index).copied().unwrap_or("");
                    div()
                        .h(px(21.0))
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .w(px(23.0))
                                .flex_shrink_0()
                                .text_size(px(10.0))
                                .text_color(rgb(fg))
                                .opacity(0.30)
                                .child(format!("{:02}", line_index + 1)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .whitespace_nowrap()
                                .font_family(mono.clone())
                                .text_size(px(12.0))
                                .line_height(px(21.0))
                                .children(runs.into_iter().map(|(range, style)| {
                                    let mut span =
                                        div().child(source[range].to_string());
                                    if let Some(color) = style.color {
                                        span = span.text_color(color);
                                    }
                                    if let Some(weight) = style.font_weight {
                                        span = span.font_weight(weight);
                                    }
                                    if style.font_style == Some(FontStyle::Italic) {
                                        span = span.italic();
                                    }
                                    span
                                })),
                        )
                })),
        )
        .into_any_element()
}

/// 代码配色的色板：底色 / 正文 / 关键字 / 字符串。
fn code_swatch(colors: [u32; 4]) -> AnyElement {
    div()
        .w(px(48.0))
        .h(px(22.0))
        .flex_shrink_0()
        .flex()
        .rounded(px(3.0))
        .overflow_hidden()
        .border_1()
        .border_color(rgb(look::HAIRLINE_ON_DARK))
        .child(div().flex_1().bg(rgb(colors[0])))
        .child(div().w(px(8.0)).bg(rgb(colors[1])))
        .child(div().w(px(8.0)).bg(rgb(colors[2])))
        .child(div().w(px(8.0)).bg(rgb(colors[3])))
        .into_any_element()
}

/// 快捷键表的一行：动作名在左，键帽在右。
fn shortcut_row(theme: &Theme, label: &'static str, keys: &[&str]) -> AnyElement {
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
                .children(keys.iter().map(|key| keycap(theme, key))),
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
        let rest = match title
            .strip_prefix("空白-")
            .or_else(|| title.strip_prefix("未命名-"))
        {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TabCloseAction {
    One,
    Others,
    Left,
    Right,
}

/// 右键菜单的关闭范围。只返回原始下标；实际删除从最大的下标往前进行。
fn tab_close_targets(tab_count: usize, index: usize, action: TabCloseAction) -> Vec<usize> {
    if index >= tab_count {
        return Vec::new();
    }
    match action {
        TabCloseAction::One => vec![index],
        TabCloseAction::Others => (0..tab_count).filter(|&i| i != index).collect(),
        TabCloseAction::Left => (0..index).collect(),
        TabCloseAction::Right => (index + 1..tab_count).collect(),
    }
}

#[cfg(test)]
mod language_tests {
    use super::{adjacent_image, tab_close_targets, trailing_letters, TabCloseAction};

    #[test]
    fn arrows_move_to_adjacent_images_in_the_same_folder() {
        let root = std::env::temp_dir().join(format!(
            "rustopen-adjacent-images-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock")
                .as_nanos()
        ));
        let album = root.join("album");
        std::fs::create_dir_all(&album).expect("create temp dir");
        for name in ["B.PNG", "a.jpg", "c.webp", "notes.txt"] {
            std::fs::write(album.join(name), []).expect("write fixture");
        }
        std::fs::create_dir(album.join("folder.png")).expect("create folder fixture");
        std::fs::create_dir(album.join("sub")).expect("create subdir fixture");
        std::fs::write(root.join("outside.png"), []).expect("write outside fixture");

        let first = album.join("a.jpg");
        let second = album.join("B.PNG");
        let third = album.join("c.webp");
        // 不区分大小写排序：a.jpg < B.PNG < c.webp；文本、目录和父目录图片不参与。
        assert_eq!(adjacent_image(&first, false), None);
        assert_eq!(adjacent_image(&first, true), Some(second.clone()));
        assert_eq!(adjacent_image(&second, true), Some(third.clone()));
        assert_eq!(adjacent_image(&second, false), Some(first.clone()));
        assert_eq!(adjacent_image(&third, true), None);
        assert_eq!(adjacent_image(&third, false), Some(second));
        // 带 . / .. 的非规范路径也能定位当前图片。
        let non_canonical = album.join("sub").join("..").join("a.jpg");
        assert_eq!(
            adjacent_image(&non_canonical, true),
            Some(album.join("sub").join("..").join("B.PNG"))
        );

        std::fs::remove_dir_all(root).expect("cleanup temp dir");
    }

    #[test]
    fn compare_source_change_cancel_restores_existing_result() {
        super::compare_ui::regression_checks();
    }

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
        assert_eq!(
            next_untitled_title(["空白-1", "空白-3"].into_iter()),
            "空白-4"
        );
        // 兼容旧版本留下的名字。
        assert_eq!(next_untitled_title(["未命名-1"].into_iter()), "空白-2");
    }

    #[test]
    fn tab_context_menu_targets_the_requested_scope() {
        assert_eq!(tab_close_targets(5, 2, TabCloseAction::One), vec![2]);
        assert_eq!(
            tab_close_targets(5, 2, TabCloseAction::Others),
            vec![0, 1, 3, 4]
        );
        assert_eq!(tab_close_targets(5, 2, TabCloseAction::Left), vec![0, 1]);
        assert_eq!(tab_close_targets(5, 2, TabCloseAction::Right), vec![3, 4]);
    }

    #[test]
    fn tab_context_menu_handles_edges_and_invalid_targets() {
        assert!(tab_close_targets(1, 0, TabCloseAction::Others).is_empty());
        assert!(tab_close_targets(3, 0, TabCloseAction::Left).is_empty());
        assert_eq!(tab_close_targets(3, 0, TabCloseAction::Right), vec![1, 2]);
        assert_eq!(tab_close_targets(3, 2, TabCloseAction::Left), vec![0, 1]);
        assert!(tab_close_targets(3, 2, TabCloseAction::Right).is_empty());
        for action in [
            TabCloseAction::One,
            TabCloseAction::Others,
            TabCloseAction::Left,
            TabCloseAction::Right,
        ] {
            assert!(tab_close_targets(0, 0, action).is_empty());
            assert!(tab_close_targets(3, 3, action).is_empty());
            assert!(tab_close_targets(3, usize::MAX, action).is_empty());
        }
    }

    #[test]
    fn descending_removal_preserves_the_intended_survivors() {
        let remove = |action| {
            let mut tabs = vec!['a', 'b', 'c', 'd', 'e'];
            for index in tab_close_targets(tabs.len(), 2, action).into_iter().rev() {
                tabs.remove(index);
            }
            tabs
        };
        assert_eq!(remove(TabCloseAction::One), vec!['a', 'b', 'd', 'e']);
        assert_eq!(remove(TabCloseAction::Others), vec!['c']);
        assert_eq!(remove(TabCloseAction::Left), vec!['c', 'd', 'e']);
        assert_eq!(remove(TabCloseAction::Right), vec!['a', 'b', 'c']);
    }

    #[test]
    fn closing_the_window_only_minimizes() {
        use super::{close_action, CloseAction};
        // 默认设置：点关闭按钮只收起，热键继续活着。
        assert_eq!(close_action(false, true), CloseAction::Minimize);
        // 菜单「退出」/ Ctrl+Q 才是真退出。
        assert_eq!(close_action(true, true), CloseAction::Quit);
        // 用户明确关掉后台常驻，就照旧关窗即退。
        assert_eq!(close_action(false, false), CloseAction::Quit);
        assert_eq!(close_action(true, false), CloseAction::Quit);
    }

    #[test]
    fn appearance_preview_uses_real_rust_highlighting_for_every_scheme() {
        use super::{syntax_runs, APPEARANCE_SAMPLE};
        use crate::settings::CodeTheme;

        let lines: Vec<&str> = APPEARANCE_SAMPLE.lines().collect();
        assert_eq!(lines.len(), 14);
        for scheme in CodeTheme::all() {
            let runs = syntax_runs(APPEARANCE_SAMPLE, *scheme);
            assert_eq!(runs.len(), lines.len(), "{scheme:?} 行数应保持不变");
            for (line, spans) in lines.iter().zip(&runs) {
                let mut at = 0;
                for (range, style) in spans {
                    assert_eq!(range.start, at, "{scheme:?} 的样式区间不能留缝或重叠");
                    assert!(range.end > range.start);
                    assert!(style.color.is_some(), "{scheme:?} 每个片段必须有生效前景色");
                    at = range.end;
                }
                assert_eq!(at, line.len(), "{scheme:?} 的样式必须覆盖整行文字");
            }

            // `fn` 应被识别为关键字，`"Rust"` 应被识别为字符串；两者与正文有区分。
            let plain = syntax_runs("plain", *scheme)
                .remove(0)
                .first()
                .and_then(|(_, style)| style.color)
                .expect("正文必须有前景色");
            let fn_color = runs[0]
                .iter()
                .find(|(range, _)| &lines[0][range.clone()] == "fn")
                .and_then(|(_, style)| style.color);
            let string_color = runs[1]
                .iter()
                .find(|(range, _)| &lines[1][range.clone()] == "\"Rust\"")
                .and_then(|(_, style)| style.color);
            assert!(fn_color.is_some(), "{scheme:?} 应能给 fn 关键字着色");
            assert!(string_color.is_some(), "{scheme:?} 应能给字符串着色");
            assert_ne!(fn_color, Some(plain), "{scheme:?} 关键字应与正文有区分");
            assert_ne!(string_color, Some(plain), "{scheme:?} 字符串应与正文有区分");
        }
    }
}
