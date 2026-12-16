//! 资源管理器集成：右键菜单、ProgID、打开方式。
//!
//! 全部写 `HKCU\Software\Classes`，不需要管理员权限：
//!
//! * `*\shell\RustOpen`            —— 任意文件右键里的「用 RustOpen 打开」
//! * `RustOpen.Document`           —— ProgID，供「打开方式」与默认应用使用
//! * `Applications\<exe>`          —— 加入「打开方式 → 选择其他应用」候选
//!
//! 历史教训（0.1 的真实故障）：注册表里存的是**注册当时的绝对路径**。程序从
//! `E:\RustNote\...` 挪到 `E:\RustOpen\...` 之后，右键项和默认打开都指向一个
//! 已经不存在的 exe，点下去毫无反应。所以这里：
//!
//! 1. 每次安装都用**当前** exe 路径重写；
//! 2. 启动时检查已注册路径，陈旧就静默自愈（[`heal_if_stale`]）；
//! 3. `--doctor` 能把状态打出来，而不是让用户对着「点了没反应」猜。
//!
//! 写入方式是把整份 `.reg`（UTF-16LE + BOM）交给 `reg import` 一次执行，
//! 而不是像 0.1 那样每个键 fork 一次 `reg.exe`（约 30 次进程创建）。

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const VERB_NAME: &str = "RustOpen";
pub const PROGID: &str = "RustOpen.Document";
pub const MENU_LABEL: &str = "用 RustOpen 打开";

/// Windows 10/11「默认应用」列表只认 `Capabilities` + `RegisteredApplications`。
/// 少了这两块，即使用户想手动指定 RustOpen，在设置界面里也找不到它。
/// （`.reg` 文本里根键必须写全 `HKEY_CURRENT_USER`，所以这里只留相对路径。）
pub const CAP_PATH: &str = r"Software\RustOpen\Capabilities";
pub const REGISTERED_APPS_VALUE: &str = "RustOpen";

const LEGACY_VERB_NAME: &str = "RustNote";
const LEGACY_PROGID: &str = "RustNote.Document";

/// 在「打开方式」里声明支持的扩展名。
pub const SUPPORTED: &[&str] = &[
    ".rs",
    ".toml",
    ".json",
    ".jsonc",
    ".md",
    ".markdown",
    ".txt",
    ".log",
    ".ini",
    ".cfg",
    ".conf",
    ".env",
    ".yaml",
    ".yml",
    ".py",
    ".js",
    ".mjs",
    ".cjs",
    ".ts",
    ".tsx",
    ".jsx",
    ".c",
    ".h",
    ".cpp",
    ".hpp",
    ".cc",
    ".cs",
    ".java",
    ".go",
    ".lua",
    ".sql",
    ".html",
    ".htm",
    ".css",
    ".xml",
    ".sh",
    ".bat",
    ".cmd",
    ".ps1",
    ".diff",
    ".patch",
    ".dockerfile",
    ".makefile",
];

pub fn verb_key() -> String {
    format!(r"HKCU\Software\Classes\*\shell\{VERB_NAME}")
}

/// 文件夹（选中目录，右键）上的菜单项。
pub fn dir_verb_key() -> String {
    format!(r"HKCU\Software\Classes\Directory\shell\{VERB_NAME}")
}

/// 文件夹空白处（背景）右键的菜单项。
pub fn dir_background_key() -> String {
    format!(r"HKCU\Software\Classes\Directory\Background\shell\{VERB_NAME}")
}

pub fn progid_key() -> String {
    format!(r"HKCU\Software\Classes\{PROGID}")
}

pub fn app_key() -> String {
    format!(r"HKCU\Software\Classes\Applications\{}", exe_file_name())
}

/// 当前可执行文件路径。
pub fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("rustopen.exe"))
}

fn exe_str() -> String {
    exe_path().to_string_lossy().into_owned()
}

/// `Applications` 子键必须和真实文件名一致，否则资源管理器查不到。
fn exe_file_name() -> String {
    exe_path()
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|| "rustopen.exe".to_string())
}

fn command_line() -> String {
    format!("\"{}\" \"%1\"", exe_str())
}

fn icon_line() -> String {
    format!("\"{}\",0", exe_str())
}

/// 把一条命令藏起来跑（GUI 子系统不能弹黑框）。
fn run(args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("reg");
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().map_err(|e| format!("无法执行 reg.exe：{e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(if msg.is_empty() {
        format!(
            "reg {} 失败（退出码 {:?}）",
            args.first().unwrap_or(&""),
            out.status.code()
        )
    } else {
        msg
    })
}

/// `.reg` 里的字符串值：反斜杠双写、引号转义。
fn reg_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn header() -> String {
    String::from("Windows Registry Editor Version 5.00\r\n\r\n")
}

/// 完整注册内容（右键项 + ProgID + 打开方式 + 支持类型）。
pub fn reg_text() -> String {
    let verb = format!(r"HKEY_CURRENT_USER\Software\Classes\*\shell\{VERB_NAME}");
    let progid = format!("HKEY_CURRENT_USER\\Software\\Classes\\{PROGID}");
    let app = format!(
        "HKEY_CURRENT_USER\\Software\\Classes\\Applications\\{}",
        exe_file_name()
    );
    let open = reg_escape(&command_line());
    let icon = reg_escape(&icon_line());

    let mut s = header();
    s.push_str(&format!("[{verb}]\r\n@=\"{MENU_LABEL}\"\r\n"));
    s.push_str(&format!("\"Icon\"=\"{icon}\"\r\n"));
    s.push_str("\"MultiSelectModel\"=\"Document\"\r\n\r\n");
    s.push_str(&format!("[{verb}\\command]\r\n@=\"{open}\"\r\n\r\n"));

    // 文件夹：选中目录右键 → 用 RustOpen 打开目录树
    let dir = format!(r"HKEY_CURRENT_USER\Software\Classes\Directory\shell\{VERB_NAME}");
    let dir_open = reg_escape(&format!("\"{}\" \"%1\"", exe_str()));
    s.push_str(&format!("[{dir}]\r\n@=\"在 RustOpen 中打开\"\r\n"));
    s.push_str(&format!("\"Icon\"=\"{icon}\"\r\n\r\n"));
    s.push_str(&format!("[{dir}\\command]\r\n@=\"{dir_open}\"\r\n\r\n"));

    // 文件夹背景空白处右键 → 用 %V（当前目录）打开
    let bg = format!(r"HKEY_CURRENT_USER\Software\Classes\Directory\Background\shell\{VERB_NAME}");
    let bg_open = reg_escape(&format!("\"{}\" \"%V\"", exe_str()));
    s.push_str(&format!("[{bg}]\r\n@=\"在此用 RustOpen 打开\"\r\n"));
    s.push_str(&format!("\"Icon\"=\"{icon}\"\r\n\r\n"));
    s.push_str(&format!("[{bg}\\command]\r\n@=\"{bg_open}\"\r\n\r\n"));

    s.push_str(&format!("[{progid}]\r\n@=\"RustOpen 文档\"\r\n"));
    s.push_str("\"FriendlyTypeName\"=\"RustOpen 文档\"\r\n\r\n");
    s.push_str(&format!("[{progid}\\DefaultIcon]\r\n@=\"{icon}\"\r\n\r\n"));
    s.push_str(&format!(
        "[{progid}\\shell\\open\\command]\r\n@=\"{open}\"\r\n\r\n"
    ));

    s.push_str(&format!(
        "[{app}]\r\n\"FriendlyAppName\"=\"RustOpen\"\r\n\r\n"
    ));
    s.push_str(&format!(
        "[{app}\\shell\\open\\command]\r\n@=\"{open}\"\r\n\r\n"
    ));
    s.push_str(&format!("[{app}\\SupportedTypes]\r\n"));
    for ext in SUPPORTED {
        s.push_str(&format!("\"{ext}\"=\"\"\r\n"));
    }
    s.push_str("\r\n");

    // 「打开方式」里任何类型的候选
    s.push_str("[HKEY_CURRENT_USER\\Software\\Classes\\*\\OpenWithProgids]\r\n");
    s.push_str(&format!("\"{PROGID}\"=hex(0):\r\n"));

    // 每个支持的类型也登记一次：资源管理器的「打开方式」列表按扩展名查这里，
    // 只写 `*` 时经常看不到 RustOpen。
    for ext in SUPPORTED {
        s.push_str(&format!(
            "\r\n[HKEY_CURRENT_USER\\Software\\Classes\\{ext}\\OpenWithProgids]\r\n\"{PROGID}\"=hex(0):\r\n"
        ));
    }

    // Capabilities + RegisteredApplications：让 RustOpen 出现在
    // 「设置 → 应用 → 默认应用」的候选列表里。缺这两块时，用户连手动
    // 指定它的入口都找不到，只能看着「默认程序」按钮点了没反应。
    //
    // 注意：`.reg` 文件里的根键必须写全 `HKEY_CURRENT_USER`，`HKCU` 缩写
    // 只对 `reg.exe` 命令行有效，写进文件会被当成普通键名。
    s.push_str(&format!(
        "\r\n[HKEY_CURRENT_USER\\{CAP_PATH}]\r\n\"ApplicationName\"=\"RustOpen\"\r\n"
    ));
    s.push_str("\"ApplicationDescription\"=\"打开日常文件的原生阅读器：编码无损、免安装、不联网\"\r\n");
    s.push_str("\"ApplicationIcon\"=");
    s.push_str(&format!("\"{icon}\"\r\n"));
    s.push_str(&format!(
        "[HKEY_CURRENT_USER\\{CAP_PATH}\\FileAssociations]\r\n"
    ));
    for ext in SUPPORTED {
        s.push_str(&format!("\"{ext}\"=\"{PROGID}\"\r\n"));
    }
    s.push_str(&format!(
        "\r\n[HKEY_CURRENT_USER\\Software\\RegisteredApplications]\r\n\"{REGISTERED_APPS_VALUE}\"=\"{}\"\r\n",
        reg_escape(CAP_PATH)
    ));
    s
}

fn deletion_text(include_legacy: bool) -> String {
    let mut s = header();
    for key in [
        format!(r"HKEY_CURRENT_USER\Software\Classes\*\shell\{VERB_NAME}"),
        format!(r"HKEY_CURRENT_USER\Software\Classes\Directory\shell\{VERB_NAME}"),
        format!(r"HKEY_CURRENT_USER\Software\Classes\Directory\Background\shell\{VERB_NAME}"),
        format!("HKEY_CURRENT_USER\\Software\\Classes\\{PROGID}"),
        format!(
            "HKEY_CURRENT_USER\\Software\\Classes\\Applications\\{}",
            exe_file_name()
        ),
    ] {
        s.push_str(&format!("[-{key}]\r\n"));
    }
    if include_legacy {
        for key in [
            format!(r"HKEY_CURRENT_USER\Software\Classes\*\shell\{LEGACY_VERB_NAME}"),
            format!("HKEY_CURRENT_USER\\Software\\Classes\\{LEGACY_PROGID}"),
            r"HKEY_CURRENT_USER\Software\Classes\Applications\rustnote.exe".to_string(),
        ] {
            s.push_str(&format!("[-{key}]\r\n"));
        }
    }
    // OpenWithProgids 这个键本身别人也在用，只删我们的值
    s.push_str("\r\n[HKEY_CURRENT_USER\\Software\\Classes\\*\\OpenWithProgids]\r\n");
    s.push_str(&format!("\"{PROGID}\"=-\r\n"));
    for ext in SUPPORTED {
        s.push_str(&format!(
            "\r\n[HKEY_CURRENT_USER\\Software\\Classes\\{ext}\\OpenWithProgids]\r\n\"{PROGID}\"=-\r\n"
        ));
    }
    if include_legacy {
        s.push_str(&format!("\"{LEGACY_PROGID}\"=-\r\n"));
    }
    // Capabilities 是我们自己建的键，可以整体删除；`RegisteredApplications`
    // 是共享键，只删自己那一个值。`.reg` 里根键须写全 `HKEY_CURRENT_USER`。
    s.push_str(&format!(
        "\r\n[-HKEY_CURRENT_USER\\{CAP_PATH}]\r\n"
    ));
    s.push_str(&format!(
        "\r\n[HKEY_CURRENT_USER\\Software\\RegisteredApplications]\r\n\"{REGISTERED_APPS_VALUE}\"=-\r\n"
    ));
    s
}

/// 把完整注册文本写到指定路径（UTF-16LE + BOM），供手动合并或审阅。
pub fn write_reg_file_to(path: &Path) -> Result<(), String> {
    write_reg_contents(path, &reg_text()).map(|_| ())
}

/// 写成 UTF-16LE + BOM，`reg import` 才能正确处理中文菜单名。
fn write_reg_contents(path: &Path, contents: &str) -> Result<PathBuf, String> {
    let mut bytes: Vec<u8> = vec![0xFF, 0xFE];
    for unit in contents.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(path, &bytes).map_err(|e| format!("无法写入注册文件：{e}"))?;
    Ok(path.to_path_buf())
}

fn write_reg_file(contents: &str) -> Result<PathBuf, String> {
    let path = std::env::temp_dir().join(format!("rustopen-{}.reg", std::process::id()));
    write_reg_contents(&path, contents)
}

fn import(contents: &str) -> Result<(), String> {
    let path = write_reg_file(contents)?;
    let result = run(&["import", &path.to_string_lossy()]);
    let _ = std::fs::remove_file(&path);
    result.map(|_| ())
}

/// 注册右键菜单 + 打开方式。可重复调用，总是用当前 exe 路径覆盖。
pub fn install() -> Result<(), String> {
    let mut text = deletion_text(true);
    text.push_str("\r\n");
    text.push_str(&reg_text().replace(&header(), ""));
    import(&text)
}

/// 移除注册时写入的全部键（含旧名字残留）。
pub fn uninstall() -> Result<(), String> {
    import(&deletion_text(true))
}

/// 把某个扩展名默认关联到 RustOpen。
///
/// Windows 10/11 会用 `UserChoice`（带哈希）覆盖这里的设置；当系统已经记录过
/// 用户选择时，本函数只能让 RustOpen 出现在「打开方式」里，无法强改默认程序。
pub fn associate_extension(ext: &str) -> Result<(), String> {
    let contents = associate_reg_text(ext)?;
    import(&contents)
}

/// 单个扩展名的注册表文本。
///
/// 危险扩展名（`.bat` / `.ps1` / `.html` …）只登记「打开方式」候选，
/// **不动默认值，也不挂命令**——把 `.bat` 的默认值改成编辑器，等于双击脚本不再执行。
fn associate_reg_text(ext: &str) -> Result<String, String> {
    let ext = normalize_ext(ext)?;
    let key = format!("HKEY_CURRENT_USER\\Software\\Classes\\{ext}");
    let mut s = header();
    if !RISKY.contains(&ext.as_str()) {
        s.push_str(&format!("[{key}]\r\n@=\"{PROGID}\"\r\n\r\n"));
        if let Ok(exe) = std::env::current_exe() {
            s.push_str(&format!(
                "[{key}\\shell\\open\\command]\r\n@=\"\\\"{}\\\" \\\"%1\\\"\"\r\n\r\n",
                reg_escape(&exe.to_string_lossy())
            ));
        }
    }
    s.push_str(&format!(
        "[{key}\\OpenWithProgids]\r\n\"{PROGID}\"=hex(0):\r\n"
    ));
    Ok(s)
}

/// 解除我们对某个扩展名的接管：只把「默认值」清掉，让它回落到系统原来的
/// 处理器；`OpenWithProgids` 这类候选登记留着，「打开方式」里仍能选 RustOpen。
///
/// 返回是否真的改了什么（默认值本来就不是我们时返回 `false`）。
pub fn release_extension(ext: &str) -> Result<bool, String> {
    let ext = normalize_ext(ext)?;
    let key = format!(r"HKCU\Software\Classes\{ext}");
    let mut changed = false;
    let current = run(&["query", &key, "/ve"]).unwrap_or_default();
    if current.contains(PROGID) {
        run(&["delete", &key, "/ve", "/f"])?;
        changed = true;
    }
    // 挂在扩展名键里的命令行也要撤——只清默认值，它照样会把文件抢过去。
    if run(&["delete", &format!(r"{key}\shell\open\command"), "/f"]).is_ok() {
        changed = true;
    }
    Ok(changed)
}

/// 把危险扩展名里被占掉的默认值还回去。历史版本（`--associate`）可能给它们
/// 写过默认值，一旦 `.bat` 被指向编辑器，双击就没法执行脚本了。
pub fn release_risky() -> Vec<String> {
    let mut released = Vec::new();
    for ext in RISKY {
        if matches!(release_extension(ext), Ok(true)) {
            released.push((*ext).to_string());
        }
    }
    if !released.is_empty() {
        refresh_shell();
    }
    released
}

/// 不建议接管的扩展名：双击它们本来有别的含义（开网页、跑脚本），
/// 抢过来会让「双击 .bat 应该执行」和「双击 .html 应该开浏览器」断掉。
pub const RISKY: &[&str] = &[".html", ".htm", ".sh", ".bat", ".cmd", ".ps1"];

/// 一次接管的结果。
#[derive(Debug, Default, Clone)]
pub struct TakeOver {
    pub ok: Vec<String>,
    pub failed: Vec<(String, String)>,
}

impl TakeOver {
    pub fn summary(&self) -> String {
        let mut text = format!("已接管 {} 个扩展名", self.ok.len());
        if !self.failed.is_empty() {
            let names: Vec<&str> = self.failed.iter().map(|(ext, _)| ext.as_str()).collect();
            text.push_str(&format!(
                "，{} 个失败（{}）",
                self.failed.len(),
                names.join(" ")
            ));
        }
        text
    }
}

/// 规整扩展名：补点、拒绝路径符号。
fn normalize_ext(ext: &str) -> Result<String, String> {
    let ext = if ext.starts_with('.') {
        ext.to_string()
    } else {
        format!(".{ext}")
    };
    if ext.len() < 2 || ext.contains('\\') || ext.contains('/') {
        return Err(format!("无效扩展名：{ext}"));
    }
    Ok(ext)
}

/// 让某个扩展名双击时落到 RustOpen。
///
/// 四层都要写，缺任何一层都会有一批扩展名「双击没反应」：
/// 1. 删 `FileExts\.ext\UserChoice` / `UserChoiceLatest`——Win8 以后它们优先级
///    最高，只要在，`HKCU\Software\Classes\.ext` 就被完全盖住。
/// 2. 写 `HKCU\Software\Classes\.ext` 默认值 = `RustOpen.Document`。
/// 3. 直接在 `.ext` 键里挂 `shell\open\command`——对本机 HKLM 没有登记的
///    扩展名（`.rs`、`.toml`、`.conf` …），Windows 会忽略第 2 步那条「默认值
///    → ProgID」的间接引用，只有键内的命令行才被采纳。
/// 4. 把 `FileExts\.ext\OpenWithList` 的 MRU 指到 `rustopen.exe`。
///    这是 `.log`/`.ini`/`.csv` 归属别的程序（或归属 AppX 记事本）之后，
///    资源管理器记住的「上次用它打开」——它的优先级高于第 2、3 步。实测只做
///    1~3 时 `AssocQueryString` 明明返回 rustopen.exe，双击却仍然弹
///    「选取应用」或开记事本；补上第 4 步立刻生效。
pub fn take_over_extension(ext: &str) -> Result<(), String> {
    let ext = normalize_ext(ext)?;
    let key = format!(r"HKCU\Software\Classes\{ext}");
    let exe = std::env::current_exe().map_err(|e| format!("无法定位自身：{e}"))?;
    run(&["add", &key, "/ve", "/d", PROGID, "/f"])?;
    let command = format!("\"{}\" \"%1\"", exe.to_string_lossy());
    run(&[
        "add",
        &format!(r"{key}\shell\open\command"),
        "/ve",
        "/d",
        &command,
        "/f",
    ])?;
    let exts_key = format!(
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}"
    );
    for choice in ["UserChoice", "UserChoiceLatest"] {
        let _ = run(&["delete", &format!(r"{exts_key}\{choice}"), "/f"]);
    }
    let open_with = format!(r"{key}\OpenWithProgids");
    let _ = run(&["add", &open_with, "/v", PROGID, "/t", "REG_NONE", "/f"]);

    // 第 4 层：资源管理器自己的「上次使用」记录。
    let list_key = format!(r"{exts_key}\OpenWithList");
    let _ = run(&["add", &list_key, "/v", "a", "/d", &exe_file_name(), "/f"]);
    let _ = run(&["add", &list_key, "/v", "MRUList", "/d", "a", "/f"]);
    let _ = run(&[
        "add",
        &format!(r"{exts_key}\OpenWithProgids"),
        "/v",
        PROGID,
        "/t",
        "REG_NONE",
        "/f",
    ]);
    Ok(())
}

/// 批量接管。返回成功与失败的清单，调用方负责提示。
pub fn take_over(exts: &[&str]) -> TakeOver {
    let mut report = TakeOver::default();
    for ext in exts {
        match take_over_extension(ext) {
            Ok(()) => report.ok.push(ext.to_string()),
            Err(err) => report.failed.push((ext.to_string(), err)),
        }
    }
    refresh_shell();
    report
}

/// 让资源管理器立刻刷新图标与双击行为，不然要等下一次登录。
fn refresh_shell() {
    #[cfg(windows)]
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED,
            SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
}

/// 统计：多少个声明过的扩展名当前真的指向自己。
pub fn own_count() -> (usize, usize) {
    let own = SUPPORTED
        .iter()
        .filter(|ext| default_handler(ext).map(|exe| is_own_exe(&exe)).unwrap_or(false))
        .count();
    (own, SUPPORTED.len())
}

/// 声明了、也没被列入 `RISKY`，但系统仍不给我们的扩展名。
///
/// 典型是 `.log` / `.ini`：Windows 把它们归在「文本」类别下，由记事本这类
/// 系统应用占着，`HKCU` 里写什么默认值和命令行都会被 AppResolver 忽略，
/// 只能在「打开方式 → 选择其他应用 → 始终使用」里手动指定一次。
pub fn stuck_extensions() -> Vec<String> {
    SUPPORTED
        .iter()
        .filter(|ext| !RISKY.contains(ext))
        .filter(|ext| !default_handler(ext).map(|exe| is_own_exe(&exe)).unwrap_or(false))
        .map(|ext| (*ext).to_string())
        .collect()
}

/// 逐个扩展名报当前默认程序，设置页用来显示明细。
#[allow(dead_code)]
pub fn default_targets() -> Vec<(String, Option<PathBuf>)> {
    SUPPORTED
        .iter()
        .map(|ext| ((*ext).to_string(), default_handler(ext)))
        .collect()
}

/// 读取右键项里登记的命令行。
fn verb_command() -> Option<String> {
    let out = run(&["query", &format!("{}\\command", verb_key()), "/ve"]).ok()?;
    for line in out.lines() {
        if let Some((_, value)) = line.split_once("REG_SZ") {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

fn first_quoted(command: &str) -> Option<&str> {
    let start = command.find('"')?;
    let rest = &command[start + 1..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

/// 这个路径是否就是当前运行的 RustOpen。
pub fn is_own_exe(path: &Path) -> bool {
    same_path(path, &exe_path())
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    };
    norm(a) == norm(b)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegState {
    /// 没有注册。
    Missing,
    /// 已注册，且指向当前 exe。
    Current,
    /// 已注册，但指向别的路径（改名/移动/换构建后的典型症状）。
    Stale(String),
}

pub fn registration_state() -> RegState {
    if !key_exists(&verb_key()) || !key_exists(&dir_verb_key()) {
        return RegState::Missing;
    }
    let Some(command) = verb_command() else {
        return RegState::Missing;
    };
    let Some(path) = first_quoted(&command) else {
        return RegState::Stale(command);
    };
    if same_path(Path::new(path), &exe_path()) {
        RegState::Current
    } else {
        RegState::Stale(path.to_string())
    }
}

fn key_exists(key: &str) -> bool {
    let mut cmd = Command::new("reg");
    cmd.args(["query", key, "/ve"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.output().map(|o| o.status.success()).unwrap_or(false)
}

pub fn is_registered() -> bool {
    registration_state() == RegState::Current
}

/// 启动时调用：注册过但路径已经失效，就用当前 exe 静默重写。
///
/// 这正是「右键 / 双击打不开」的根因修复；没有注册过则什么都不做（不打扰用户）。
pub fn heal_if_stale() -> Option<String> {
    match registration_state() {
        RegState::Stale(old) => match install() {
            Ok(()) => Some(format!("已修复过期注册：{old} → {}", exe_str())),
            Err(err) => Some(format!("注册路径已过期（{old}），自动修复失败：{err}")),
        },
        _ => None,
    }
}

/// `--doctor` 的输出：一眼看出关联为什么失效。
pub fn doctor_report() -> String {
    let exe = exe_path();
    let state = registration_state();
    let mut lines = Vec::new();
    lines.push(format!("RustOpen {}", env!("CARGO_PKG_VERSION")));
    lines.push(format!("当前程序：{}", exe.display()));
    lines.push(format!("程序存在：{}", exe.exists()));
    lines.push(match &state {
        RegState::Current => "右键菜单：已注册，指向当前程序".to_string(),
        RegState::Missing => "右键菜单：未注册（运行 --register-shell）".to_string(),
        RegState::Stale(path) => {
            format!("右键菜单：指向 {path}（该路径已失效，运行 --register-shell 修复）")
        }
    });
    lines.push(format!(
        "文件夹右键：{}",
        if key_exists(&dir_verb_key()) {
            "已注册（选中目录）"
        } else {
            "未注册（运行 --register-shell）"
        }
    ));
    lines.push(format!(
        "文件夹背景右键：{}",
        if key_exists(&dir_background_key()) {
            "已注册（目录空白处）"
        } else {
            "未注册（运行 --register-shell）"
        }
    ));
    lines.push(format!(
        "ProgID：{}",
        if key_exists(&progid_key()) {
            "已注册"
        } else {
            "未注册"
        }
    ));
    lines.push(format!(
        "打开方式条目：{}",
        if key_exists(&app_key()) {
            "已注册"
        } else {
            "未注册"
        }
    ));
    let data = crate::paths::data_dir();
    lines.push(format!("配置目录：{}", data.display()));
    lines.push(format!(
        "配置文件：{}",
        data.join("settings.json").display()
    ));
    // 默认程序的实际生效值：读系统句柄，而不是去猜 UserChoice 哈希。
    lines.push(format!(
        "默认 .md：{}",
        match default_handler(".md") {
            Some(exe) if same_path(&exe, &exe_path()) => "RustOpen（就是本程序）".to_string(),
            Some(exe) => format!("{}（未设为 RustOpen）", exe.display()),
            None => "未设置".to_string(),
        }
    ));
    lines.join("\n")
}

/// 查询某个扩展名**实际生效**的打开程序。
///
/// 走 `AssocQueryStringW`，让系统自己解开 `UserChoice` 的哈希——我们去读那份
/// 二进制只会解出一堆看不懂的东西，而且篡改它会让 Windows 判定为关联劫持。
pub fn default_handler(ext: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;

        let wide_ext: Vec<u16> = ext.encode_utf16().chain(std::iter::once(0)).collect();
        let verb: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        let mut size: u32 = 1024;
        let mut buf = vec![0u16; size as usize];
        let flags = ASSOCF_NONE;
        let rc = unsafe {
            AssocQueryStringW(
                flags,
                ASSOCSTR_EXECUTABLE,
                wide_ext.as_ptr(),
                verb.as_ptr(),
                buf.as_mut_ptr(),
                &mut size,
            )
        };
        if rc != S_OK {
            return None;
        }
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        let path = PathBuf::from(OsString::from_wide(&buf[..end]));
        // 系统常用 `%SystemRoot%\system32\NOTEPAD.EXE` 这类全路径返回。
        return if path.as_os_str().is_empty() {
            None
        } else {
            Some(path)
        };
    }
    #[cfg(not(windows))]
    {
        let _ = ext;
        None
    }
}

/// 打开「默认应用」设置界面，并尽量定位到 RustOpen 自己那一格。
///
/// 三级回退：Win11 的深链 → 控制面板的默认程序页 → 老式关联界面。
/// 无论哪一级，最后都需要用户点一次「确定」——这是 Windows 的设计，
/// 我们不绕过它（绕过就得改 `UserChoice` 哈希，会被判成关联劫持）。
pub fn open_default_apps() -> Result<(), String> {
    let deep_link = "ms-settings:defaultapps?registeredAppUser=RustOpen";
    if spawn_detached("rundll32.exe", &["url.dll,FileProtocolHandler", deep_link]) {
        return Ok(());
    }
    if spawn_detached(
        "control.exe",
        &["/name", "Microsoft.DefaultPrograms", "/page", "pageDefaultProgram"],
    ) {
        return Ok(());
    }
    Err("无法打开系统设置，请手动到「设置 → 应用 → 默认应用」中指定 RustOpen".to_string())
}

/// 启动一个不等待的 GUI 程序（不弹控制台窗口）。
fn spawn_detached(exe: &str, args: &[&str]) -> bool {
    let mut cmd = Command::new(exe);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn().is_ok()
}

#[cfg(windows)]
const ASSOCF_NONE: u32 = 0;
#[cfg(windows)]
const ASSOCSTR_EXECUTABLE: u32 = 2;
#[cfg(windows)]
const S_OK: i32 = 0;
#[cfg(windows)]
const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
#[cfg(windows)]
const SHCNF_IDLIST: u32 = 0;

#[cfg(windows)]
#[link(name = "shell32")]
extern "system" {
    fn SHChangeNotify(event: i32, flags: u32, item1: *const c_void, item2: *const c_void);
}

#[cfg(windows)]
#[link(name = "shlwapi")]
extern "system" {
    fn AssocQueryStringW(
        flags: u32,
        string: u32,
        assoc: *const u16,
        extra: *const u16,
        out: *mut u16,
        out_len: *mut u32,
    ) -> i32;
}

/// 简单的系统消息框（GUI 子系统下 `println!` 没人看得见）。
pub fn message_box(text: &str) {
    #[cfg(windows)]
    {
        use std::iter::once;
        let mut wide: Vec<u16> = text.encode_utf16().chain(once(0)).collect();
        let mut title: Vec<u16> = "RustOpen".encode_utf16().chain(once(0)).collect();
        const MB_OK: u32 = 0x0000_0000;
        const MB_ICONINFORMATION: u32 = 0x0000_0040;
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                wide.as_mut_ptr(),
                title.as_mut_ptr(),
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }
    #[cfg(not(windows))]
    {
        println!("{text}");
    }
}

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(
        hwnd: *mut core::ffi::c_void,
        text: *const u16,
        caption: *const u16,
        utype: u32,
    ) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 接管是照着 SUPPORTED 迭代的，RISKY 里若写了没声明过的扩展名，
    /// 那条排除规则就是死的，用户点「设为默认」时也看不出异常。
    #[test]
    fn risky_extensions_are_declared() {
        for ext in RISKY {
            assert!(SUPPORTED.contains(ext), "{ext} 不在 SUPPORTED 里");
        }
        assert!(RISKY.len() < SUPPORTED.len(), "不能把全部都划成危险项");
    }

    /// `.bat` 的默认值一旦指向编辑器，双击脚本就不再执行了——危险扩展名
    /// 只能进「打开方式」列表，不能写默认值。
    #[test]
    fn associate_text_skips_default_value_for_risky_extensions() {
        let risky = associate_reg_text(".bat").unwrap();
        assert!(
            !risky.contains(".bat]\r\n@=\""),
            "危险扩展名不该写默认值：{risky}"
        );
        assert!(risky.contains(r"OpenWithProgids]"), "{risky}");
        let safe = associate_reg_text(".md").unwrap();
        assert!(safe.contains(&format!("@=\"{PROGID}\"")), "{safe}");
    }

    #[test]
    fn normalize_ext_adds_dot_and_rejects_paths() {
        assert_eq!(normalize_ext("md").unwrap(), ".md");
        assert_eq!(normalize_ext(".md").unwrap(), ".md");
        assert!(normalize_ext("a/b").is_err());
        assert!(normalize_ext("a\\b").is_err());
        assert!(normalize_ext("").is_err());
    }

    #[test]
    fn take_over_summary_counts_both_sides() {
        let report = TakeOver {
            ok: vec![".md".to_string(), ".txt".to_string()],
            failed: vec![(".rs".to_string(), "权限不足".to_string())],
        };
        let text = report.summary();
        assert!(text.contains("已接管 2 个"), "{text}");
        assert!(text.contains("1 个失败"), "{text}");
        assert!(text.contains(".rs"), "{text}");
    }

    #[test]
    fn reg_text_covers_every_component() {
        let t = reg_text();
        assert!(t.starts_with("Windows Registry Editor Version 5.00"));
        assert!(t.contains(r"[HKEY_CURRENT_USER\Software\Classes\*\shell\RustOpen]"));
        assert!(t.contains(r"RustOpen\command]"));
        assert!(t.contains(r"Software\Classes\RustOpen.Document]"));
        assert!(t.contains(r"RustOpen.Document\shell\open\command]"));
        assert!(t.contains("Applications\\"));
        assert!(t.contains(r"SupportedTypes]"));
        assert!(t.contains(&format!("\"{PROGID}\"=hex(0):\r\n")));
        assert!(
            t.contains(r"Software\Classes\.md\OpenWithProgids]"),
            "per-extension OpenWithProgids missing"
        );
        assert!(t.contains(r"Software\Classes\.rs\OpenWithProgids]"));
    }

    /// 没有 Capabilities + RegisteredApplications，RustOpen 不会出现在
    /// 「设置 → 默认应用」的候选列表里，用户连手动指定的入口都找不到。
    #[test]
    fn reg_text_registers_capabilities_for_default_apps() {
        let t = reg_text();
        assert!(
            t.contains(r"[HKEY_CURRENT_USER\Software\RustOpen\Capabilities]"),
            "缺少 Capabilities 键"
        );
        assert!(t.contains("\"ApplicationName\"=\"RustOpen\""));
        assert!(t.contains(r"Capabilities\FileAssociations]"));
        assert!(t.contains("\".md\"=\"RustOpen.Document\""));
        assert!(
            t.contains(r"[HKEY_CURRENT_USER\Software\RegisteredApplications]"),
            "缺少 RegisteredApplications 键"
        );
        assert!(t.contains("\"RustOpen\"=\"Software\\\\RustOpen\\\\Capabilities\""));
    }

    #[test]
    fn deletion_text_removes_capabilities() {
        let t = deletion_text(false);
        assert!(t.contains(r"[-HKEY_CURRENT_USER\Software\RustOpen\Capabilities]"));
        assert!(t.contains("\"RustOpen\"=-"), "共享键只能删自己的值");
    }

    #[test]
    fn reg_text_also_covers_folders() {
        let t = reg_text();
        assert!(
            t.contains(r"[HKEY_CURRENT_USER\Software\Classes\Directory\shell\RustOpen]"),
            "选中文件夹的右键项缺失"
        );
        assert!(t.contains(r"Directory\shell\RustOpen\command]"));
        assert!(
            t.contains(r"[HKEY_CURRENT_USER\Software\Classes\Directory\Background\shell\RustOpen]"),
            "文件夹背景右键项缺失"
        );
        assert!(t.contains("\\\"%V\\\""), "背景菜单应使用 %V");
        let d = deletion_text(false);
        assert!(d.contains(r"[-HKEY_CURRENT_USER\Software\Classes\Directory\shell\RustOpen]"));
        assert!(d.contains(
            r"[-HKEY_CURRENT_USER\Software\Classes\Directory\Background\shell\RustOpen]"
        ));
    }

    #[test]
    fn reg_text_points_at_this_exe_and_escapes_it() {
        let t = reg_text();
        let exe = exe_str().replace('\\', "\\\\");
        assert!(t.contains(&exe), "exe path not escaped: {t}");
        assert!(t.contains("\\\"%1\\\""));
    }

    #[test]
    fn supported_types_include_the_ones_we_actually_highlight() {
        for ext in [".rs", ".md", ".json", ".toml", ".py", ".cpp", ".sql"] {
            assert!(SUPPORTED.contains(&ext), "missing {ext}");
        }
    }

    #[test]
    fn deletion_text_removes_legacy_and_current() {
        let d = deletion_text(true);
        assert!(d.contains(r"[-HKEY_CURRENT_USER\Software\Classes\*\shell\RustOpen]"));
        assert!(d.contains(r"[-HKEY_CURRENT_USER\Software\Classes\RustOpen.Document]"));
        assert!(d.contains(r"[-HKEY_CURRENT_USER\Software\Classes\*\shell\RustNote]"));
        assert!(d.contains("\"RustNote.Document\"=-"));
    }

    #[test]
    fn first_quoted_picks_the_exe_from_a_command_line() {
        assert_eq!(
            first_quoted(r#""C:\Program Files\RustOpen\rustopen.exe" "%1""#),
            Some(r"C:\Program Files\RustOpen\rustopen.exe")
        );
        assert_eq!(first_quoted("no quotes"), None);
    }

    #[test]
    fn same_path_ignores_case_and_separators() {
        assert!(same_path(
            Path::new(r"C:\Tools\rustopen.exe"),
            Path::new(r"c:/tools/RustOpen.exe")
        ));
        assert!(!same_path(Path::new(r"C:\a.exe"), Path::new(r"D:\a.exe")));
    }

    #[test]
    fn associate_rejects_obviously_wrong_extensions() {
        // 只测非法输入：合法扩展名会真的改注册表，测试不碰系统状态。
        assert!(associate_extension(".a\\b").is_err());
        assert!(associate_extension(".").is_err());
        assert!(associate_extension("").is_err());
    }
}
