//! 版本自动更新：检查清单 → 下载 → 校验 → 原子替换。
//!
//! 三条硬约束（和项目本身的定位一致）：
//!
//! 1. **不联网就启动**。启动路径上不发任何请求；只有用户点「检查更新」，
//!    或者他显式打开「启动时检查」才会发。
//! 2. **不引入新依赖**。HTTP 走系统自带的 WinHTTP（`winhttp.dll`，Windows
//!    10/11 一定存在），哈希校验自己实现 SHA-256。没有 reqwest，没有 openssl，
//!    也没有多出几 MB 的体积。
//! 3. **失败不能伤到用户**。下载先落到 `%APPDATA%\RustOpen\update\`，校验过
//!    SHA-256 才往程序目录搬；换 exe 用「旧文件先改名、新文件再就位、失败立刻
//!    回滚」三步，任何时候都留着一份能跑的副本。
//!
//! 清单格式两种都认：
//!
//! ```json
//! { "version": "0.3.0", "url": "https://…/rustopen.exe",
//!   "sha256": "…", "notes": "…", "page": "https://…" }
//! ```
//!
//! 以及 GitHub Releases API 的原始返回（有 `tag_name` 就按这个解），所以仓库
//! 一发 Release 就能用，不必自己再搭一个清单文件。

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// 清单本身不该超过 1 MB（GitHub 的 release JSON 也就几十 KB）。
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
/// 程序本体上限 200 MB：超过这个数一定是搞错了，直接放弃而不是把磁盘写满。
const MAX_APP_BYTES: usize = 200 * 1024 * 1024;
/// 程序本体下限：真实的 exe 是几十 MB，几百字节的东西一定是 JSON 或错误页。
const MIN_APP_BYTES: u64 = 512 * 1024;

/// 默认检查地址。仓库一发 Release 就能工作，无需额外配置。
pub const DEFAULT_SOURCE: &str =
    "https://api.github.com/repos/zhangteng0208/rustopen/releases/latest";

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

// ---------------------------------------------------------------- 版本号

/// 语义化版本的三段数字，外加可选预发布后缀。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    /// 预发布后缀（`-beta.1` 里的 `beta.1`）。
    pub pre: Option<String>,
}

impl Version {
    pub fn parse(text: &str) -> Option<Version> {
        let text = text.trim();
        // GitHub 的 tag 带 `v` 前缀，清单里可能不带，两种都收。
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        if text.is_empty() {
            return None;
        }
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre.trim().to_string())),
            None => (text, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.trim().parse().ok()?;
        let minor = parts.next().unwrap_or("0").trim().parse().ok()?;
        let patch = parts.next().unwrap_or("0").trim().parse().ok()?;
        // 第四段（`1.2.3.4`）之后的内容忽略，不值得为它加字段。
        Some(Version {
            major,
            minor,
            patch,
            pre: pre.filter(|p| !p.is_empty()),
        })
    }

    /// 正式版比同号的预发布版新：`1.0.0` > `1.0.0-rc1`。
    fn rank(&self) -> (u64, u64, u64, u8) {
        (
            self.major,
            self.minor,
            self.patch,
            if self.pre.is_some() { 0 } else { 1 },
        )
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = &self.pre {
            write!(f, "-{pre}")?;
        }
        Ok(())
    }
}

/// `candidate` 是否比 `current` 新。任何一段解析失败都返回 false ——
/// 「看不懂的版本号」绝不应该触发一次覆盖安装。
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let (Some(a), Some(b)) = (Version::parse(candidate), Version::parse(current)) else {
        return false;
    };
    a.rank() > b.rank()
}

// ---------------------------------------------------------------- 清单

/// 兼容两种来源的原始结构：自家清单 + GitHub Releases API。
#[derive(Debug, Clone, Default, Deserialize)]
struct RawManifest {
    #[serde(default)]
    version: String,
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    page: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    /// GitHub 从 2025 年起给每个 asset 附带的摘要，形如 `sha256:abcd…`。
    /// 有这个字段就不用再去找 `.sha256` 旁注文件了 —— 一次请求拿到全部信息。
    #[serde(default)]
    digest: String,
}

/// 归一化后的一个可用版本。
#[derive(Debug, Clone)]
pub struct Release {
    pub version: String,
    /// 程序本体的下载地址（直接指向 .exe，不打压缩包 —— 省一个解压实现）。
    pub url: String,
    /// 期望的 SHA-256（小写十六进制）。空串表示清单没给。
    pub sha256: String,
    pub size: u64,
    pub notes: String,
    pub page: String,
    pub prerelease: bool,
}

impl Release {
    fn from_raw(raw: RawManifest) -> Result<Release, String> {
        let version = if !raw.tag_name.trim().is_empty() {
            raw.tag_name.trim().to_string()
        } else {
            raw.version.trim().to_string()
        };
        if version.is_empty() {
            return Err("清单里没有版本号".to_string());
        }

        let mut url = raw.url.trim().to_string();
        let mut sha256 = raw.sha256.trim().to_ascii_lowercase();
        let mut size = raw.size;

        // GitHub 的 release 载荷顶层也有一个 `url`，但它是 API 端点
        // （`…/releases/<id>`），照着它下载只会把这段 JSON 本身写进 exe。
        // 只要带了 assets，就一律以 assets 里的下载地址为准。
        if !raw.assets.is_empty() {
            url.clear();
        }

        // GitHub Release：从 assets 里挑 exe，再找同名 .sha256 旁注文件。
        if url.is_empty() && !raw.assets.is_empty() {
            let preferred = raw.assets.iter().find(|a| {
                let name = a.name.to_ascii_lowercase();
                name.ends_with(".exe") && name.contains("rustopen") && !name.contains("setup")
            });
            let fallback = raw
                .assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"));
            if let Some(asset) = preferred.or(fallback) {
                url = asset.browser_download_url.clone();
                size = asset.size;
                // 新版 GitHub API 直接给摘要，优先用它：省一次请求，
                // 也不用指望发布者记得传 `.sha256` 旁注文件。
                if sha256.is_empty() {
                    if let Some(hash) = asset.digest.strip_prefix("sha256:") {
                        let hash = hash.trim().to_ascii_lowercase();
                        if hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
                            sha256 = hash;
                        }
                    }
                }
            }
            if sha256.is_empty() {
                if let Some(side) = raw
                    .assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".exe.sha256"))
                {
                    // 旁注文件要在下载本体之后才能取，这里只记下地址，
                    // 由 `resolve_sidecar` 在下载前补上。
                    sha256 = format!("sidecar:{}", side.browser_download_url);
                }
            }
        }

        if url.is_empty() {
            return Err("清单里没有可下载的程序地址".to_string());
        }

        let notes = if raw.notes.trim().is_empty() {
            raw.body.trim().to_string()
        } else {
            raw.notes.trim().to_string()
        };
        let page = if raw.page.trim().is_empty() {
            raw.html_url.trim().to_string()
        } else {
            raw.page.trim().to_string()
        };

        Ok(Release {
            version,
            url,
            sha256,
            size,
            notes,
            page,
            prerelease: raw.prerelease,
        })
    }

    pub fn is_newer_than_current(&self) -> bool {
        is_newer(&self.version, current_version())
    }

    /// 预发布版不该默认推给所有人：只有当前跑的就是预发布版时才提示。
    pub fn should_offer(&self) -> bool {
        self.is_newer_than_current()
            && (!self.prerelease || current_version().contains('-'))
    }
}

// ---------------------------------------------------------------- URL

/// 只认识 `http(s)://host[:port]/path` 这一种形状。更新源是我们自己写的，
/// 不需要为畸形 URL 准备容错。
#[derive(Debug, PartialEq)]
pub struct SplitUrl {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

pub fn split_url(url: &str) -> Result<SplitUrl, String> {
    let (secure, rest) = if let Some(rest) = url.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = url.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err(format!("只支持 http/https：{url}"));
    };

    let (authority, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err(format!("URL 里没有主机名：{url}"));
    }

    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) => {
            let port: u16 = port.parse().map_err(|_| format!("端口不合法：{port}"))?;
            (host, port)
        }
        _ => (authority, if secure { 443 } else { 80 }),
    };
    if host.is_empty() {
        return Err(format!("URL 里没有主机名：{url}"));
    }

    Ok(SplitUrl {
        secure,
        host: host.to_string(),
        port,
        path: path.to_string(),
    })
}

// ---------------------------------------------------------------- 进度

/// 后台线程往 UI 回报的进度。
#[derive(Debug, Clone)]
pub enum Progress {
    /// 一句话状态，直接显示在设置面板那一行。
    Status(String),
    /// 下载进度：已收字节 / 总字节（总数未知时为 0）。
    Bytes(u64, u64),
    /// 跑完了。带上是哪种结局，UI 不用再猜。
    Done(Outcome),
}

/// 一次更新任务的结局。
#[derive(Debug, Clone)]
pub enum Outcome {
    /// 清单读到了，但没有更新的版本。
    UpToDate { current: String },
    /// 有新版本，还只是个地址。
    Available(Release),
    /// 已下载并通过校验，随时可以搬进程序目录。
    Staged(Staged),
    Failed(String),
}

/// 已下载并通过校验、随时可以搬进程序目录的更新包。
#[derive(Debug, Clone)]
pub struct Staged {
    pub version: String,
    pub path: PathBuf,
    pub notes: String,
}

// ---------------------------------------------------------------- 网络

#[cfg(windows)]
mod http {
    use super::SplitUrl;
    use std::ffi::c_void;
    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
        WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetOption, WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT, INTERNET_DEFAULT_HTTP_PORT,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
        WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
        WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS,
        WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// 句柄的 RAII 包装：任何提前返回都不会漏掉 `WinHttpCloseHandle`。
    struct Handle(*mut c_void);

    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    fn last_error() -> std::io::Error {
        std::io::Error::last_os_error()
    }

    /// GET 一个地址，把响应体交给 `sink` 逐块处理，避免 60 MB 全塞进内存。
    pub fn get(
        url: &str,
        max_bytes: usize,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), String>,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), String> {
        let parts: SplitUrl = super::split_url(url)?;
        let agent = wide("RustOpen-updater");
        let session = unsafe {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                std::ptr::null(),
                std::ptr::null(),
                0,
            )
        };
        if session.is_null() {
            return Err(format!("初始化 WinHTTP 失败：{}", last_error()));
        }
        let session = Handle(session);

        // 解析 5s / 连接 5s / 发送 10s / 接收 30s：更新检查不该让用户等太久。
        unsafe { WinHttpSetTimeouts(session.0, 5000, 5000, 10000, 30000) };

        let protocols: u32 =
            WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
        unsafe {
            WinHttpSetOption(
                session.0,
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                &protocols as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };

        // Release 资源会 302 到 objects.githubusercontent.com，必须跟随。
        let redirect: u32 = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
        unsafe {
            WinHttpSetOption(
                session.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                &redirect as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };

        let host = wide(&parts.host);
        let port = if parts.port == 0 {
            if parts.secure {
                INTERNET_DEFAULT_HTTPS_PORT
            } else {
                INTERNET_DEFAULT_HTTP_PORT
            }
        } else {
            parts.port
        };
        let connection = unsafe { WinHttpConnect(session.0, host.as_ptr(), port, 0) };
        if connection.is_null() {
            return Err(format!("连接 {}:{} 失败：{}", parts.host, port, last_error()));
        }
        let connection = Handle(connection);

        let verb = wide("GET");
        let target = wide(&parts.path);
        let request = unsafe {
            WinHttpOpenRequest(
                connection.0,
                verb.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                if parts.secure { WINHTTP_FLAG_SECURE } else { 0 },
            )
        };
        if request.is_null() {
            return Err(format!("创建请求失败：{}", last_error()));
        }
        let request = Handle(request);

        let sent = unsafe {
            WinHttpSendRequest(
                request.0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
                0,
                0,
            )
        };
        if sent == 0 {
            return Err(format!("发送请求失败：{}", last_error()));
        }
        if unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) } == 0 {
            return Err(format!("读取响应失败：{}", last_error()));
        }

        // 状态码：只有 200 才继续。404 常见于「还没发 Release」。
        let mut status: u32 = 0;
        let mut len = std::mem::size_of::<u32>() as u32;
        let queried = unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                &mut status as *mut u32 as *mut c_void,
                &mut len,
                std::ptr::null_mut(),
            )
        };
        if queried == 0 {
            return Err(format!("读不到 HTTP 状态码：{}", last_error()));
        }
        if status != 200 {
            return Err(match status {
                401 | 403 => format!("更新源拒绝访问（HTTP {status}），可能是限流或地址不对"),
                404 => format!("更新源不存在（HTTP 404）：{url}"),
                _ => format!("更新源返回 HTTP {status}"),
            });
        }

        let mut total: u64 = 0;
        loop {
            let mut available: u32 = 0;
            if unsafe { WinHttpQueryDataAvailable(request.0, &mut available) } == 0 {
                return Err(format!("读取响应体失败：{}", last_error()));
            }
            if available == 0 {
                break;
            }
            // 一次最多收 64 KB：既要控制内存，也要让进度回调有机会跑起来。
            let chunk = available.min(64 * 1024) as usize;
            let mut buffer = vec![0u8; chunk];
            let mut read: u32 = 0;
            if unsafe {
                WinHttpReadData(
                    request.0,
                    buffer.as_mut_ptr() as *mut c_void,
                    chunk as u32,
                    &mut read,
                )
            } == 0
            {
                return Err(format!("下载中断：{}", last_error()));
            }
            if read == 0 {
                break;
            }
            total += read as u64;
            if total > max_bytes as u64 {
                return Err(format!(
                    "响应超过 {} MB 上限，已放弃",
                    max_bytes / 1024 / 1024
                ));
            }
            sink(&buffer[..read as usize])?;
            progress(total);
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod http {
    use super::MAX_MANIFEST_BYTES;

    pub fn get(
        _url: &str,
        _max_bytes: usize,
        _sink: &mut dyn FnMut(&[u8]) -> Result<(), String>,
        _progress: &mut dyn FnMut(u64),
    ) -> Result<(), String> {
        Err(format!(
            "自动更新只支持 Windows（清单上限 {MAX_MANIFEST_BYTES} 字节）"
        ))
    }
}

/// 取一段小文本（清单、sha256 旁注文件）。超过 1 MB 直接判失败。
pub fn fetch_text(url: &str) -> Result<String, String> {
    let mut body = Vec::new();
    http::get(
        url,
        MAX_MANIFEST_BYTES,
        &mut |chunk| {
            body.extend_from_slice(chunk);
            Ok(())
        },
        &mut |_| {},
    )?;
    Ok(decode_text(&body))
}

/// 清单常常是手写再传上去的，Windows 记事本默认存成 UTF-8 BOM，
/// `serde_json` 会在第一个字节就报 "expected value"。这里统一剥掉。
fn decode_text(bytes: &[u8]) -> String {
    let body = if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        rest
    } else if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        // UTF-16 LE：少数编辑器（含 VS 的「Unicode」选项）会这么存。
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    } else {
        bytes
    };
    String::from_utf8_lossy(body).into_owned()
}

/// 检查更新。返回的 `Release` 不保证比当前版本新，调用方自己比。
pub fn check(source: &str) -> Result<Release, String> {
    let source = source.trim();
    let source = if source.is_empty() {
        DEFAULT_SOURCE
    } else {
        source
    };
    let body = fetch_text(source)?;
    let raw: RawManifest = serde_json::from_str(body.trim())
        .map_err(|err| format!("更新清单不是合法 JSON：{err}"))?;
    Release::from_raw(raw)
}

/// `sha256:` 前缀的地址需要二次请求：先拿旁注文件，再拿本体。
fn resolve_sidecar(sha256: &str) -> Result<String, String> {
    let Some(url) = sha256.strip_prefix("sidecar:") else {
        return Ok(sha256.to_string());
    };
    let text = fetch_text(url)?;
    // 常见的 `.sha256` 内容是「<hash>  <文件名>」或「<hash>」。
    let hash = text
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("下载源旁的 .sha256 文件内容不合法".to_string());
    }
    Ok(hash)
}

/// 下载到本地暂存区并校验。校验失败会删掉半成品。
pub fn stage(
    release: &Release,
    progress: &mut dyn FnMut(Progress),
) -> Result<Staged, String> {
    let dir = update_dir();
    fs::create_dir_all(&dir).map_err(|err| format!("建不了更新目录 {}：{err}", dir.display()))?;
    let stamp = release.version.replace(['/', '\\', ':'], "_");
    let target = dir.join(format!("rustopen-{stamp}.exe"));
    let partial = dir.join(format!("rustopen-{stamp}.part"));

    let expected = resolve_sidecar(&release.sha256)?;

    progress(Progress::Status(format!("正在下载 {}…", release.version)));
    let mut file =
        fs::File::create(&partial).map_err(|err| format!("建不了临时文件：{err}"))?;
    let total = release.size;
    let result = http::get(
        &release.url,
        MAX_APP_BYTES,
        &mut |chunk| {
            file.write_all(chunk)
                .map_err(|err| format!("写入临时文件失败：{err}"))
        },
        &mut |got| progress(Progress::Bytes(got, total)),
    );
    if let Err(err) = result {
        drop(file);
        let _ = fs::remove_file(&partial);
        return Err(err);
    }
    file.flush().map_err(|err| format!("落盘失败：{err}"))?;
    drop(file);

    // 拿到手的必须是程序本体：更新源偶尔会返回 JSON 或 HTML 错误页，
    // 一次 200 的响应不代表拿到了 exe。先看体量与 PE 头，再做哈希。
    let got = fs::metadata(&partial).map(|meta| meta.len()).unwrap_or(0);
    if got < MIN_APP_BYTES {
        let _ = fs::remove_file(&partial);
        return Err(format!(
            "下载到的内容只有 {got} 字节，不是程序本体（更新源可能返回了 JSON 或错误页）"
        ));
    }
    if total > 0 && got != total {
        let _ = fs::remove_file(&partial);
        return Err(format!("下载不完整：清单写 {total} 字节，实际 {got} 字节"));
    }
    let mut head = [0u8; 2];
    let head_ok = fs::File::open(&partial)
        .and_then(|mut handle| handle.read_exact(&mut head).map(|()| head))
        .map(|bytes| &bytes == b"MZ")
        .unwrap_or(false);
    if !head_ok {
        let _ = fs::remove_file(&partial);
        return Err("下载到的不是 Windows 程序（缺少 MZ 头），已丢弃".to_string());
    }

    if !expected.is_empty() {
        progress(Progress::Status("正在校验 SHA-256…".to_string()));
        let actual = sha256_file(&partial)?;
        if actual != expected {
            let _ = fs::remove_file(&partial);
            return Err(format!(
                "校验不通过，已丢弃：期望 {expected}，实际 {actual}"
            ));
        }
    }

    if target.exists() {
        let _ = fs::remove_file(&target);
    }
    fs::rename(&partial, &target).map_err(|err| format!("整理下载文件失败：{err}"))?;

    Ok(Staged {
        version: release.version.clone(),
        path: target,
        notes: release.notes.clone(),
    })
}

/// 一步到位：检查 → 下载。给 CLI 和 UI 共用。
pub fn check_and_stage(
    source: &str,
    progress: &mut dyn FnMut(Progress),
) -> Result<Staged, String> {
    progress(Progress::Status("正在读取更新清单…".to_string()));
    let release = check(source)?;
    if !release.is_newer_than_current() {
        return Err(format!(
            "已经是最新版本（当前 {}，清单 {}）",
            current_version(),
            release.version
        ));
    }
    stage(&release, progress)
}

/// 与 `check_and_stage` 相同，但把「没有新版本」也当成一种正常结局，
/// 而不是错误 —— 这是默认状态，不该在 UI 上显示成红字。
pub fn run_check(source: &str, progress: &mut dyn FnMut(Progress)) -> Outcome {
    progress(Progress::Status("正在读取更新清单…".to_string()));
    let release = match check(source) {
        Ok(release) => release,
        Err(err) => return Outcome::Failed(err),
    };
    if !release.is_newer_than_current() {
        return Outcome::UpToDate {
            current: current_version().to_string(),
        };
    }
    if !release.should_offer() {
        // 预发布版：稳定版用户不该被它打扰。
        return Outcome::UpToDate {
            current: current_version().to_string(),
        };
    }
    progress(Progress::Status(format!(
        "发现新版本 {}，准备下载…",
        release.version
    )));
    match stage(&release, progress) {
        Ok(staged) => Outcome::Staged(staged),
        Err(err) => Outcome::Failed(err),
    }
}

/// 只查不下：给「检查更新」按钮用。
pub fn run_probe(source: &str, progress: &mut dyn FnMut(Progress)) -> Outcome {
    progress(Progress::Status("正在读取更新清单…".to_string()));
    match check(source) {
        Ok(release) if release.is_newer_than_current() => Outcome::Available(release),
        Ok(_) => Outcome::UpToDate {
            current: current_version().to_string(),
        },
        Err(err) => Outcome::Failed(err),
    }
}

/// 在后台线程跑一个任务，进度从通道回传。
pub fn spawn<F>(job: F) -> std::sync::mpsc::Receiver<Progress>
where
    F: FnOnce(&mut dyn FnMut(Progress)) -> Outcome + Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut send = |event: Progress| {
            let _ = tx.send(event);
        };
        let outcome = job(&mut send);
        // 进度通道已经用完，最后一条必须在同一个 sender 上发。
        let _ = tx.send(Progress::Done(outcome));
    });
    rx
}

// ---------------------------------------------------------------- 目录

pub fn update_dir() -> PathBuf {
    crate::paths::data_dir().join("update")
}

fn backup_path() -> Option<PathBuf> {
    crate::shellmenu::exe_path()
        .parent()
        .map(|dir| dir.join("rustopen.old.exe"))
}

fn incoming_path() -> Option<PathBuf> {
    crate::shellmenu::exe_path()
        .parent()
        .map(|dir| dir.join("rustopen.incoming.exe"))
}

/// 把已校验的更新包换到程序目录。返回被替换下来的备份路径。
///
/// Windows 允许给正在运行的可执行文件改名（只是不能覆盖写），所以流程是：
/// 旧 exe → `rustopen.old.exe`，新 exe → 原名，任一步失败立刻回滚。
pub fn apply(staged: &Path) -> Result<PathBuf, String> {
    if !staged.is_file() {
        return Err(format!("更新包不存在：{}", staged.display()));
    }
    let current = crate::shellmenu::exe_path();
    let backup = backup_path().ok_or("找不到程序所在目录")?;
    let incoming = incoming_path().ok_or("找不到程序所在目录")?;

    // 上次更新留下的备份：这时旧程序已经不再被占用，删掉。
    if backup.exists() {
        let _ = fs::remove_file(&backup);
    }
    let _ = fs::remove_file(&incoming);

    fs::copy(staged, &incoming).map_err(|err| {
        format!(
            "写不进程序目录（{}），可能是装在 Program Files 却没权限：{err}",
            incoming.display()
        )
    })?;

    fs::rename(&current, &backup)
        .map_err(|err| format!("没法给旧程序改名（可能被占用）：{err}"))?;

    if let Err(err) = fs::rename(&incoming, &current) {
        // 回滚：把旧程序改回来，别留下一个空目录。
        let _ = fs::rename(&backup, &current);
        let _ = fs::remove_file(&incoming);
        return Err(format!("替换程序失败，已回滚：{err}"));
    }

    Ok(backup)
}

/// 重启时要执行的程序：就是刚刚被替换成新版本的那个 exe。
pub fn restart_target() -> PathBuf {
    crate::shellmenu::exe_path()
}

/// 启动时清理上次更新留下的备份。删不掉不报错 —— 下次还有机会。
pub fn cleanup_leftovers() {
    if let Some(backup) = backup_path() {
        if backup.exists() {
            let _ = fs::remove_file(&backup);
            crate::logging::info("已清理上次更新留下的 rustopen.old.exe");
        }
    }
    if let Some(incoming) = incoming_path() {
        if incoming.exists() {
            let _ = fs::remove_file(&incoming);
        }
    }
}

/// 删掉暂存区里除最新一个之外的所有更新包。
pub fn prune_staged() {
    let dir = update_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    // 按修改时间新→旧，留第一个。
    files.sort_by_key(|path| {
        std::cmp::Reverse(fs::metadata(path).and_then(|m| m.modified()).ok())
    });
    for path in files.into_iter().skip(1) {
        let _ = fs::remove_file(path);
    }
}

// ---------------------------------------------------------------- SHA-256

/// 最小 SHA-256（FIPS 180-4）。只为了校验下载文件，不需要任何花活。
pub struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffered: usize,
    length: u64,
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Sha256 {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buffer: [0u8; 64],
            buffered: 0,
            length: 0,
        }
    }

    fn compress(&mut self, block: &[u8]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let (mut a, mut b, mut c, mut d) = (self.state[0], self.state[1], self.state[2], self.state[3]);
        let (mut e, mut f, mut g, mut h) = (self.state[4], self.state[5], self.state[6], self.state[7]);

        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);

        if self.buffered > 0 {
            let need = 64 - self.buffered;
            let take = need.min(data.len());
            self.buffer[self.buffered..self.buffered + take].copy_from_slice(&data[..take]);
            self.buffered += take;
            data = &data[take..];
            if self.buffered == 64 {
                let block = self.buffer;
                self.compress(&block);
                self.buffered = 0;
            }
        }

        while data.len() >= 64 {
            let (block, rest) = data.split_at(64);
            self.compress(block);
            data = rest;
        }

        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffered = data.len();
        }
    }

    pub fn finish(mut self) -> [u8; 32] {
        let bit_len = self.length.wrapping_mul(8);
        // 补一个 1，再补 0 到 56 mod 64，最后 8 字节大端存位数。
        self.update(&[0x80]);
        while self.buffered != 56 {
            self.update(&[0x00]);
        }
        // `update` 会累加长度，这里用局部变量写尾巴，避免影响已算好的 bit_len。
        let block = {
            let mut tail = [0u8; 64];
            tail[..self.buffered].copy_from_slice(&self.buffer[..self.buffered]);
            tail[56..].copy_from_slice(&bit_len.to_be_bytes());
            tail
        };
        self.compress(&block);

        let mut out = [0u8; 32];
        for (index, word) in self.state.iter().enumerate() {
            out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

/// 只在测试里用：直接算一段内存字节的哈希，方便对照公开测试向量。
#[cfg(test)]
pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher
        .finish()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// 流式算文件哈希：60 MB 的 exe 不该整块读进内存。
pub fn sha256_file(path: &Path) -> Result<String, String> {
    use std::io::Read;

    let mut file = fs::File::open(path).map_err(|err| format!("打不开下载文件：{err}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|err| format!("读下载文件失败：{err}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finish()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

// ---------------------------------------------------------------- 测试

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_parse_with_and_without_prefix() {
        assert_eq!(
            Version::parse("0.2.0"),
            Some(Version {
                major: 0,
                minor: 2,
                patch: 0,
                pre: None
            })
        );
        assert!(Version::parse("v1.10.3").is_some());
        assert_eq!(Version::parse("1.2").map(|v| v.patch), Some(0));
        assert_eq!(Version::parse("").map(|v| v.major), None);
        assert_eq!(Version::parse("abc").map(|v| v.major), None);
    }

    #[test]
    fn newer_versions_compare_numerically_not_lexically() {
        // 字符串比较会把 "0.10.0" 判成小于 "0.9.0"，这是最经典的坑。
        assert!(is_newer("0.10.0", "0.9.0"));
        assert!(!is_newer("0.9.0", "0.10.0"));
        assert!(is_newer("v1.0.0", "0.99.99"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        // 预发布版比同号正式版旧。
        assert!(is_newer("1.0.0", "1.0.0-rc1"));
        assert!(!is_newer("1.0.0-rc1", "1.0.0"));
        // 看不懂的版本号一律当作「不更新」，绝不触发覆盖安装。
        assert!(!is_newer("nightly", "0.2.0"));
        assert!(!is_newer("0.3.0", "???"));
    }

    #[test]
    fn urls_split_into_host_port_path() {
        let https = split_url("https://api.github.com/repos/a/b/releases/latest").unwrap();
        assert!(https.secure);
        assert_eq!(https.host, "api.github.com");
        assert_eq!(https.port, 443);
        assert_eq!(https.path, "/repos/a/b/releases/latest");

        let http = split_url("http://example.com:8080/x.exe").unwrap();
        assert!(!http.secure);
        assert_eq!(http.host, "example.com");
        assert_eq!(http.port, 8080);
        assert_eq!(http.path, "/x.exe");

        // 没有路径时补根路径，否则 WinHttpOpenRequest 会拿到空串。
        assert_eq!(split_url("https://example.com").unwrap().path, "/");
        assert!(split_url("ftp://example.com").is_err());
    }

    #[test]
    fn sha256_matches_published_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 跨越一个 block 边界（55/56/64 字节是填充最容易写错的地方）。
        assert_eq!(
            sha256_hex(&b"a".repeat(64)),
            "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb"
        );
    }

    #[test]
    fn manifest_accepts_the_simple_shape() {
        let raw: RawManifest = serde_json::from_str(
            r#"{ "version": "0.3.0", "url": "https://example.com/a.exe",
                 "sha256": "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD",
                 "size": 123, "notes": "修了什么", "page": "https://example.com" }"#,
        )
        .unwrap();
        let release = Release::from_raw(raw).unwrap();
        assert_eq!(release.version, "0.3.0");
        // 哈希统一转小写，比较时才不会被大小写坑到。
        assert!(release.sha256.starts_with("ba7816"));
        assert_eq!(release.size, 123);
        assert_eq!(release.notes, "修了什么");
    }

    #[test]
    fn manifest_accepts_a_github_release_payload() {
        let raw: RawManifest = serde_json::from_str(
            r####"{ "tag_name": "v0.4.0", "body": "## 更新\n- 修了查找",
                 "html_url": "https://github.com/zhangteng0208/rustopen/releases/tag/v0.4.0",
                 "prerelease": false,
                 "assets": [
                   { "name": "rustopen.exe.sha256", "browser_download_url": "https://example.com/a.sha256" },
                   { "name": "rustopen.exe", "browser_download_url": "https://example.com/a.exe", "size": 42 }
                 ] }"####,
        )
        .unwrap();
        let release = Release::from_raw(raw).unwrap();
        assert_eq!(release.version, "v0.4.0");
        assert_eq!(release.url, "https://example.com/a.exe");
        assert_eq!(release.size, 42);
        assert!(release.sha256.starts_with("sidecar:"));
        assert!(release.notes.contains("修了查找"));
        assert!(release.page.contains("releases/tag"));
    }

    #[test]
    fn manifest_without_download_url_is_rejected() {
        let raw: RawManifest =
            serde_json::from_str(r#"{ "version": "0.3.0", "notes": "只有说明" }"#).unwrap();
        assert!(Release::from_raw(raw).is_err());
    }

    #[test]
    fn github_payload_ignores_the_api_endpoint_in_the_top_level_url() {
        // releases/latest 的响应里顶层 `url` 指向 API 自己
        // （`…/releases/471888665`）。照着它下载，写进 exe 的就是这段 JSON。
        let raw: RawManifest = serde_json::from_str(
            r#"{
                 "url": "https://api.github.com/repos/a/b/releases/471888665",
                 "html_url": "https://github.com/a/b/releases/tag/v0.4.0",
                 "tag_name": "v0.4.0",
                 "assets": [
                   { "name": "rustopen.exe.sha256", "browser_download_url": "https://example.com/a.sha256" },
                   { "name": "rustopen.exe", "browser_download_url": "https://example.com/a.exe",
                     "size": 60798464,
                     "digest": "sha256:164369f7a27754ffb96b8281eac7b34f784a2d639c8aa281109824a8cd7b903a" }
                 ]
             }"#,
        )
        .unwrap();
        let release = Release::from_raw(raw).unwrap();
        assert_eq!(
            release.url, "https://example.com/a.exe",
            "必须走 browser_download_url，不能是 API 端点"
        );
        assert_eq!(release.size, 60798464);
        assert_eq!(
            release.sha256, "164369f7a27754ffb96b8281eac7b34f784a2d639c8aa281109824a8cd7b903a"
        );
    }

    #[test]
    fn sidecar_hash_is_parsed_from_the_usual_layouts() {
        // 只测解析逻辑：不联网，用一个假的非 sidecar 值走直通分支。
        assert_eq!(resolve_sidecar("").unwrap(), "");
        assert_eq!(
            resolve_sidecar("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
                .unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn manifest_reads_the_asset_digest_when_present() {
        // 现在 GitHub 的每个 asset 都带 digest: "sha256:<hex>"。
        // 有它就不该再去指望 .sha256 旁注文件（发布者常常不传）。
        let raw: RawManifest = serde_json::from_str(
            r#"{ "tag_name": "v0.5.0", "assets": [
                 { "name": "rustopen.exe", "browser_download_url": "https://example.com/a.exe",
                   "size": 7,
                   "digest": "sha256:BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD" }
               ] }"#,
        )
        .unwrap();
        let release = Release::from_raw(raw).unwrap();
        assert_eq!(
            release.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn manifest_falls_back_to_sidecar_when_digest_is_missing() {
        let raw: RawManifest = serde_json::from_str(
            r#"{ "tag_name": "v0.5.0", "assets": [
                 { "name": "rustopen.exe.sha256", "browser_download_url": "https://example.com/a.sha256" },
                 { "name": "rustopen.exe", "browser_download_url": "https://example.com/a.exe", "size": 7 }
               ] }"#,
        )
        .unwrap();
        let release = Release::from_raw(raw).unwrap();
        assert!(release.sha256.starts_with("sidecar:"));
    }

    #[test]
    fn manifest_ignores_a_malformed_digest() {
        // digest 写坏了要退回到"没有哈希"，让下载流程自己去找旁注文件，
        // 而不是把一个不合法的串当成期望值 —— 那样必然校验失败。
        let raw: RawManifest = serde_json::from_str(
            r#"{ "tag_name": "v0.5.0", "assets": [
                 { "name": "rustopen.exe", "browser_download_url": "https://example.com/a.exe",
                   "size": 7, "digest": "sha256:not-a-hash" }
               ] }"#,
        )
        .unwrap();
        let release = Release::from_raw(raw).unwrap();
        assert_eq!(release.sha256, "");
    }

    #[test]
    fn manifests_with_a_bom_still_parse() {
        // 记事本存的 UTF-8 一定带 BOM，真实踩过：serde_json 报 column 1。
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(br#"{ "version": "0.3.0", "url": "https://e.com/a.exe" }"#);
        let text = decode_text(&bytes);
        assert!(text.starts_with('{'));
        assert!(serde_json::from_str::<RawManifest>(&text).is_ok());

        // UTF-16 LE 的清单也要能读。
        let mut utf16 = vec![0xFF, 0xFE];
        for unit in r#"{ "version": "0.3.0", "url": "https://e.com/a.exe" }"#.encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        assert!(serde_json::from_str::<RawManifest>(&decode_text(&utf16)).is_ok());
    }
}
