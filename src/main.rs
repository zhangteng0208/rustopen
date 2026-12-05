#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! RustOpen — 一个窗口打开所有日常文件：代码 / 配置 / JSON / Markdown / 图片。
//!
//! 用 GPUI Kit 原生绘制：tree-sitter 高亮、代码折叠、Markdown 渲染、图片预览，
//! 以及可调的字体 / 配色 / 主题设置。

mod codetheme;
mod folder;
mod fonts;
mod fmt;
mod hotkey;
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

use std::path::PathBuf;

use gpui_kit::*;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn help_text() -> String {
    format!(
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
    for (index, arg) in args.iter().enumerate() {
        match arg.as_str() {
            "--register-shell" | "--install-shell" => {
                let report = match shellmenu::install() {
                    Ok(()) => format!("已注册右键菜单。\n\n{}", shellmenu::doctor_report()),
                    Err(err) => format!("注册失败：{err}"),
                };
                logging::info(&report);
                shellmenu::message_box(&report);
                return true;
            }
            "--unregister-shell" | "--uninstall-shell" => {
                let report = match shellmenu::uninstall() {
                    Ok(()) => "已移除 RustOpen 的右键菜单与文件关联。".to_string(),
                    Err(err) => format!("移除失败：{err}"),
                };
                logging::info(&report);
                shellmenu::message_box(&report);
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
                shellmenu::message_box(&report);
                return true;
            }
            "--associate" => {
                let ext = args.get(index + 1).cloned().unwrap_or_default();
                let report = match shellmenu::associate_extension(&ext) {
                    Ok(()) => format!("已关联 {}：{}", ext, shellmenu::doctor_report()),
                    Err(err) => format!("关联失败：{err}"),
                };
                logging::info(&report);
                shellmenu::message_box(&report);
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
                    println!("{report}");
                    logging::info(&report);
                }
                return true;
            }
            "--doctor" => {
                let report = shellmenu::doctor_report();
                logging::info(&report);
                shellmenu::message_box(&report);
                return true;
            }
            "--version" | "-V" => {
                shellmenu::message_box(&format!("RustOpen {VERSION}"));
                return true;
            }
            "--help" | "-h" => show_help = true,
            _ => {}
        }
    }
    if show_help {
        shellmenu::message_box(&help_text());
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

    // 图标来自 gpui-kit-assets 的 Lucide 目录，必须显式挂上资源源，否则 Icon 画不出字形。
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
        gpui_kit::init(cx);

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(120.0), px(80.0)),
                size: size(px(1280.0), px(840.0)),
            })),
            titlebar: Some(TitlebarOptions {
                title: Some("RustOpen".into()),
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




