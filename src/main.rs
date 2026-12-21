#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! RustOpen — 一个窗口打开所有日常文件：代码 / 配置 / JSON / Markdown / 图片。
//!
//! 用 GPUI Kit 原生绘制：tree-sitter 高亮、代码折叠、Markdown 渲染、图片预览，
//! 以及可调的字体 / 配色 / 主题设置。

mod codetheme;
mod commands;
mod compare;
mod console;
mod diff;
mod fileicon;
mod folder;
mod fonts;
mod fmt;
mod hotkey;
mod image_view;
mod io;
mod logging;
mod look;
mod mdpaths;
mod outline;
mod paths;
mod pdf;
mod search;
mod session;
mod settings;
mod shellmenu;
mod single_instance;
mod ui;
mod update;
mod tray;
mod wake;
mod workspace;

use std::path::PathBuf;

use gpui_kit::*;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 更新源优先级：`--update-source` 命令行 > 设置里的 `update_source` > 内置地址。
/// 设置文件读不出来时用默认值，不影响 CLI。
fn update_source() -> String {
    if let Ok(url) = std::env::var("RUSTOPEN_UPDATE_SOURCE") {
        if !url.trim().is_empty() {
            return url;
        }
    }
    settings::Settings::load().update_source
}

fn help_text() -> String {    format!(
        "RustOpen {VERSION}\n\
         \n\
         用法：rustopen [选项] [文件...]\n\
         \n\
         选项：\n\
         \x20 --register-shell      注册资源管理器右键「用 RustOpen 打开」\n\
         \x20 --unregister-shell    移除右键菜单与文件关联\n\
         \x20 --write-reg [路径]    导出可合并的 .reg 文本（默认到临时目录）\n\
         \x20 --doctor              打印注册状态与诊断信息\n\
         \x20 --associate <扩展名>  只把某个扩展名关联到 RustOpen\n\
         \x20 --check-update        检查是否有新版本（不下载）\n\
         \x20 --update              检查并安装更新，成功后可重启生效\n\
         \x20 --update-source <URL> 临时指定更新清单地址（覆盖设置里的）\n\
         \x20 --settings            启动后直接打开设置面板\n\
         \x20 --help                显示本帮助\n\
         \x20 --version             显示版本\n\
         \n\
         已打开的窗口存在时，新传入的文件会转发给那个窗口，不会重复启动。"
    )
}

/// 命令行入口。返回 `true` 表示已经处理完，不再创建窗口。
fn handle_cli(args: &[String]) -> bool {
    let mut show_help = false;

    // `--update-source URL` 可以和 `--check-update` / `--update` 同时出现，
    // 所以先扫一遍把它择出来，后面的分支只看它有没有值。
    if let Some(at) = args.iter().position(|a| a == "--update-source") {
        if let Some(url) = args.get(at + 1).filter(|next| !next.starts_with("--")) {
            std::env::set_var("RUSTOPEN_UPDATE_SOURCE", url);
        }
    }

    for (index, arg) in args.iter().enumerate() {
        match arg.as_str() {
            "--register-shell" | "--install-shell" => {
                let report = match shellmenu::install() {
                    Ok(()) => format!("已注册右键菜单。\n\n{}", shellmenu::doctor_report()),
                    Err(err) => format!("注册失败：{err}"),
                };
                logging::info(&report);
                console::report(&report);
                return true;
            }
            "--unregister-shell" | "--uninstall-shell" => {
                let report = match shellmenu::uninstall() {
                    Ok(()) => "已移除 RustOpen 的右键菜单与文件关联。".to_string(),
                    Err(err) => format!("移除失败：{err}"),
                };
                logging::info(&report);
                console::report(&report);
                return true;
            }
            "--write-reg" => {
                let target = args
                    .get(index + 1)
                    .filter(|next| !next.starts_with("--"))
                    .map(PathBuf::from)
                    .unwrap_or_else(|| std::env::temp_dir().join("RustOpen-shell.reg"));
                let report = match shellmenu::write_reg_file_to(&target) {
                    Ok(()) => format!("已导出：{}", target.display()),
                    Err(err) => format!("导出失败：{err}"),
                };
                logging::info(&report);
                console::report(&report);
                return true;
            }
            "--associate" => {
                let ext = args.get(index + 1).cloned().unwrap_or_default();
                let report = match shellmenu::associate_extension(&ext) {
                    Ok(()) => format!("已关联 {}：{}", ext, shellmenu::doctor_report()),
                    Err(err) => format!("关联失败：{err}"),
                };
                logging::info(&report);
                console::report(&report);
                return true;
            }
            "--dump-selection" => {
                unsafe {
                    use windows::Win32::System::Com::{
                        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
                    };
                    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                    let paths = hotkey::explorer_selection();
                    CoUninitialize();
                    let mut report = format!("选中 {} 项", paths.len());
                    for path in &paths {
                        report.push_str(&format!("\n{}", path.display()));
                    }
                    console::report(&report);
                    logging::info(&report);
                }
                return true;
            }
            "--check-update" => {
                let source = update_source();
                let report = match update::check(&source) {
                    Ok(release) => {
                        let mut text = format!(
                            "RustOpen {}\n当前版本：{}\n最新版本：{}",
                            update::current_version(),
                            update::current_version(),
                            release.version
                        );
                        if release.is_newer_than_current() {
                            text.push_str("\n结论：有新版本，可用 --update 安装");
                        } else {
                            text.push_str("\n结论：已是最新");
                        }
                        // 下载地址单独列一行：指向 API 端点而不是 download 链接时，
                        // 下载到的会是 JSON，这是排查更新问题最快的一条线索。
                        text.push_str(&format!(
                            "\n下载地址：{}（{} 字节）",
                            release.url, release.size
                        ));
                        if !release.notes.is_empty() {
                            text.push_str(&format!("\n\n更新说明：\n{}", release.notes));
                        }
                        if !release.page.is_empty() {
                            text.push_str(&format!("\n\n详情：{}", release.page));
                        }
                        text
                    }
                    Err(err) => format!("检查更新失败：{err}"),
                };
                logging::info(&report);
                console::report(&report);
                return true;
            }
            "--update" => {
                let source = update_source();
                let report = match update::check_and_stage(&source, &mut |event| {
                    if let update::Progress::Status(text) = event {
                        // CLI 下把过程打出来，用户才知道卡在哪一步。
                        console::write(&format!("… {text}"));
                    }
                }) {
                    Ok(staged) => match update::apply(&staged.path) {
                        Ok(backup) => format!(
                            "已更新到 {}。\n旧版本备份：{}\n重启 RustOpen 后生效。",
                            staged.version,
                            backup.display()
                        ),
                        Err(err) => format!("下载完成但替换失败：{err}"),
                    },
                    Err(err) => format!("更新失败：{err}"),
                };
                logging::info(&report);
                console::report(&report);
                return true;
            }
            "--doctor" => {
                let report = shellmenu::doctor_report();
                logging::info(&report);
                console::report(&report);
                return true;
            }
            "--version" | "-V" => {
                console::report(&format!("RustOpen {VERSION}"));
                return true;
            }
            "--help" | "-h" => show_help = true,
            _ => {}
        }
    }
    if show_help {
        console::report(&help_text());
        return true;
    }
    false
}

fn main() {
    logging::install_panic_hook();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if handle_cli(&args) {
        return;
    }

    let want_settings = args.iter().any(|a| a == "--settings");
    let mut files: Vec<PathBuf> = args
        .iter()
        .filter(|arg| !arg.starts_with("--"))
        .map(PathBuf::from)
        .collect();

    // 没有任何参数时（开始菜单 / 任务栏 / 快捷方式启动），把资源管理器当前选中的文件带进来。
    if files.is_empty() {
        // COM 没初始化时 ShellWindows 一定失败，先初始化再读选中项。
        let selected = unsafe {
            use windows::Win32::System::Com::{
                CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
            };
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let selected = hotkey::explorer_selection();
            if init {
                CoUninitialize();
            }
            selected
        };
        if !selected.is_empty() {
            logging::info(&format!("从资源管理器选中项打开 {} 个路径", selected.len()));
            files = selected;
        }
    }

    // 单实例：已有窗口在跑就把文件转过去，自己退出。锁随句柄释放，崩溃不会留死锁。
    let Some(instance) = single_instance::Instance::acquire() else {
        if files.is_empty() {
            logging::info("已有实例在运行，未传入文件，直接退出");
        } else if let Err(err) = single_instance::forward(&files) {
            logging::error(&format!("转发文件失败：{err}"));
            shellmenu::message_box(&format!("已有 RustOpen 窗口，但转发失败：{err}"));
        }
        return;
    };

    // 安装路径变了（目录搬家、改名、AppData 漫游）时自动修正右键菜单指向。
    if let Some(note) = shellmenu::heal_if_stale() {
        logging::info(&note);
    }

    // 上次更新留下的 rustopen.old.exe 现在没被占用，可以清掉；
    // 暂存区里也只留最新的一个包，免得每版都攒一份 60MB。
    update::cleanup_leftovers();
    update::prune_staged();

    // 图标来自 gpui-kit-assets 的 Lucide 目录，必须显式挂上资源源，否则 Icon 画不出字形。
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
        // 标题栏与界面显式请求 Inter；可变字体必须在本进程注册后才会生效。
        // 与 RustShell 一样内嵌字体字节，避免依赖系统恰好安装同名字体。
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(include_bytes!(
                "../assets/fonts/Inter-opsz-wght.ttf"
            ))])
            .expect("register the bundled Inter interface font");
        gpui_kit::init(cx);

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(120.0), px(80.0)),
                size: size(px(1280.0), px(840.0)),
            })),
            titlebar: Some(TitlebarOptions {
                title: Some("RustOpen".into()),
                // 自绘标题栏：GPUI 的 Windows 后端会去掉原生标题栏，
                // 保留系统缩放边框、任务栏标题和窗口动画。
                appears_transparent: true,
                ..Default::default()
            }),
            ..Default::default()
        };

        let files = files.clone();
        let instance = instance;
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let app = cx.new(|cx| ui::RustOpenApp::new(window, cx, files.clone(), Some(instance)));
            if want_settings {
                app.update(cx, |app, cx| app.open_settings(cx));
            }
            app
        });
        if let Err(err) = opened {
            logging::error(&format!("窗口创建失败：{err}"));
            shellmenu::message_box(&format!("无法创建窗口：{err}"));
        }
    });
}
