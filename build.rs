//! 把 brand/rustopen.ico 编译进 exe 的资源段，资源管理器 / 任务栏 / 快捷方式
//! 显示的就是这个图标。GPUI 的 Windows 窗口类直接加载资源 1；系统托盘的
//! `tray.rs` 也按小图标尺寸从同一资源取帧，三处不再各自维护一份图案。
//!
//! .rc 里写绝对路径，避免 rc.exe 去 OUT_DIR 里找相对路径；路径里的 `\` 必须转义成
//! `\\`，否则 `\b`、`\r` 会被 rc 当成转义字符：`...\brand\rustopen.ico` 会变成
//! `...\brandustopen.ico`，rc 报「file not found」。

fn main() {
    println!("cargo:rerun-if-changed=brand/rustopen.ico");
    println!("cargo:rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon = manifest.join("brand").join("rustopen.ico");
    if !icon.exists() {
        // 没有图标也要能编过，只是 exe 用系统默认图标。
        println!("cargo:warning=brand/rustopen.ico 不存在，跳过资源段图标");
        return;
    }

    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc = out.join("rustopen.rc");
    let path = icon.display().to_string().replace('\\', "\\\\");
    std::fs::write(&rc, format!("1 ICON \"{path}\"\n")).unwrap();

    if let Err(e) = embed_resource::compile(&rc, embed_resource::NONE).manifest_optional() {
        println!("cargo:warning=图标资源编译失败：{e}");
    }
}
