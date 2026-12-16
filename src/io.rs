//! 文件读写层：编码探测、换行风格、原子写入。
//!
//! 这一层的存在只有一个理由：**保存时绝不能让原文件变得更糟**。
//! 老版本无条件 `from_utf8_lossy`，GBK / UTF-16 文件一保存就被写成一堆 `U+FFFD`；
//! 这里把编码记住、把换行记住，保存时按原样写回。

use std::fs;
use std::io::{self, Read as _, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// 超过这个大小的文本文件不走编辑器（否则同步读取 + 每帧统计会把界面拖死）。
pub const MAX_TEXT_BYTES: u64 = 32 * 1024 * 1024;

/// 编辑器里统一用 `\n`，保存时再还原成原来的换行风格。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eol {
    Lf,
    Crlf,
    Cr,
}

impl Default for Eol {
    fn default() -> Self {
        Eol::Lf
    }
}

impl Eol {
    pub fn label(self) -> &'static str {
        match self {
            Eol::Lf => "LF",
            Eol::Crlf => "CRLF",
            Eol::Cr => "CR",
        }
    }

    pub fn detect(text: &str) -> Eol {
        if text.contains("\r\n") {
            Eol::Crlf
        } else if text.contains('\r') {
            Eol::Cr
        } else {
            Eol::Lf
        }
    }

    /// 把内部统一使用的 `\n` 还原成目标风格。
    pub fn restore(self, text: &str) -> String {
        match self {
            Eol::Lf => text.to_string(),
            Eol::Crlf => text.replace('\n', "\r\n"),
            Eol::Cr => text.replace('\n', "\r"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Encoding {
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// 系统代码页 936：中文 Windows 上绝大多数老 `.txt` / `.ini` 是它。
    Gbk,
}

impl Encoding {
    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Gbk => "GBK",
        }
    }
}

/// 解码结果。`lossy` 为真表示「按任何已知编码都解不干净」，这份内容只读。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedText {
    pub text: String,
    pub encoding: Encoding,
    pub eol: Eol,
    pub lossy: bool,
}

impl DecodedText {
    pub fn read_only(&self) -> bool {
        self.lossy
    }
}

const BOM_UTF8: [u8; 3] = [0xEF, 0xBB, 0xBF];
const BOM_UTF16LE: [u8; 2] = [0xFF, 0xFE];
const BOM_UTF16BE: [u8; 2] = [0xFE, 0xFF];

/// 解码一段字节。顺序：BOM → 严格 UTF-8 → GBK → 有损 UTF-8。
pub fn decode(bytes: &[u8]) -> DecodedText {
    // UTF-32 起步的 BOM（FF FE 00 00）在文本编辑器里没有意义，按只读处理。
    if bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) || bytes.starts_with(&[0x00, 0x00, 0xFE, 0xFF])
    {
        return DecodedText {
            text: String::from_utf8_lossy(bytes).into_owned(),
            encoding: Encoding::Utf8,
            eol: Eol::Lf,
            lossy: true,
        };
    }

    let (raw, encoding) = if let Some(rest) = bytes.strip_prefix(&BOM_UTF8) {
        (rest, Encoding::Utf8Bom)
    } else if let Some(rest) = bytes.strip_prefix(&BOM_UTF16LE) {
        return decode_utf16(rest, Encoding::Utf16Le, true);
    } else if let Some(rest) = bytes.strip_prefix(&BOM_UTF16BE) {
        return decode_utf16(rest, Encoding::Utf16Be, false);
    } else {
        (bytes, Encoding::Utf8)
    };

    if let Ok(text) = std::str::from_utf8(raw) {
        let eol = Eol::detect(text);
        return DecodedText {
            text: text.replace("\r\n", "\n").replace('\r', "\n"),
            encoding,
            eol,
            lossy: false,
        };
    }

    if let Some(text) = gbk_to_string(raw) {
        let eol = Eol::detect(&text);
        return DecodedText {
            text: text.replace("\r\n", "\n").replace('\r', "\n"),
            encoding: Encoding::Gbk,
            eol,
            lossy: false,
        };
    }

    let text = String::from_utf8_lossy(raw).into_owned();
    let eol = Eol::detect(&text);
    DecodedText {
        text: text.replace("\r\n", "\n").replace('\r', "\n"),
        encoding: Encoding::Utf8,
        eol,
        lossy: true,
    }
}

/// 按用户指定的编码强制解码。
///
/// 自动探测靠 BOM + 「先试 UTF-8 再试 GBK」，遇到没有 BOM 的 UTF-16 或者
/// 混编文件会猜错。这条路径让用户从状态栏自己指定一次，规则只有一条：
/// **指定了就按它解，解不干净就返回只读结果**，绝不悄悄换成别的编码。
pub fn decode_as(bytes: &[u8], encoding: Encoding) -> DecodedText {
    match encoding {
        Encoding::Utf8Bom => {
            let rest = bytes.strip_prefix(&BOM_UTF8).unwrap_or(bytes);
            strict_utf8(rest, Encoding::Utf8Bom).unwrap_or_else(|| lossy_utf8(rest, Encoding::Utf8Bom))
        }
        Encoding::Utf16Le => {
            let rest = bytes.strip_prefix(&BOM_UTF16LE).unwrap_or(bytes);
            decode_utf16(rest, Encoding::Utf16Le, true)
        }
        Encoding::Utf16Be => {
            let rest = bytes.strip_prefix(&BOM_UTF16BE).unwrap_or(bytes);
            decode_utf16(rest, Encoding::Utf16Be, false)
        }
        Encoding::Gbk => match gbk_to_string(bytes) {
            Some(text) => {
                let eol = Eol::detect(&text);
                DecodedText {
                    text: text.replace("\r\n", "\n").replace('\r', "\n"),
                    encoding: Encoding::Gbk,
                    eol,
                    lossy: false,
                }
            }
            None => lossy_utf8(bytes, Encoding::Gbk),
        },
        Encoding::Utf8 => match bytes.strip_prefix(&BOM_UTF8) {
            // 用户选了「UTF-8」而文件带 BOM：BOM 是这份文件编码的一部分，
            // 记成 Utf8Bom，保存时才会原样写回去（否则就是一次静默降级）。
            Some(rest) => strict_utf8(rest, Encoding::Utf8Bom)
                .unwrap_or_else(|| lossy_utf8(rest, Encoding::Utf8Bom)),
            None => strict_utf8(bytes, Encoding::Utf8)
                .unwrap_or_else(|| lossy_utf8(bytes, Encoding::Utf8)),
        },
    }
}

fn strict_utf8(bytes: &[u8], encoding: Encoding) -> Option<DecodedText> {
    let text = std::str::from_utf8(bytes).ok()?;
    let eol = Eol::detect(text);
    Some(DecodedText {
        text: text.replace("\r\n", "\n").replace('\r', "\n"),
        encoding,
        eol,
        lossy: false,
    })
}

fn lossy_utf8(bytes: &[u8], encoding: Encoding) -> DecodedText {
    let text = String::from_utf8_lossy(bytes).into_owned();
    let eol = Eol::detect(&text);
    DecodedText {
        text: text.replace("\r\n", "\n").replace('\r', "\n"),
        encoding,
        eol,
        lossy: true,
    }
}

fn decode_utf16(bytes: &[u8], encoding: Encoding, little_endian: bool) -> DecodedText {
    let odd = bytes.len() % 2 != 0;
    let mut units: Vec<u16> = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        units.push(if little_endian {
            u16::from_le_bytes([pair[0], pair[1]])
        } else {
            u16::from_be_bytes([pair[0], pair[1]])
        });
    }
    let mut text = String::from_utf16_lossy(&units);
    let lossy = odd || text.contains('\u{FFFD}');
    text = text.replace("\r\n", "\n").replace('\r', "\n");
    let eol = if lossy { Eol::Lf } else { Eol::detect(&text) };
    DecodedText {
        text,
        encoding,
        eol,
        lossy,
    }
}

/// 按原始编码把文本编码回字节。
pub fn encode(text: &str, encoding: Encoding, eol: Eol) -> Vec<u8> {
    let text = eol.restore(text);
    match encoding {
        Encoding::Utf8 => text.into_bytes(),
        Encoding::Utf8Bom => {
            let mut out = Vec::with_capacity(text.len() + 3);
            out.extend_from_slice(&BOM_UTF8);
            out.extend_from_slice(text.as_bytes());
            out
        }
        Encoding::Utf16Le => {
            let mut out = Vec::with_capacity(text.len() * 2 + 2);
            out.extend_from_slice(&BOM_UTF16LE);
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_le_bytes());
            }
            out
        }
        Encoding::Utf16Be => {
            let mut out = Vec::with_capacity(text.len() * 2 + 2);
            out.extend_from_slice(&BOM_UTF16BE);
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_be_bytes());
            }
            out
        }
        Encoding::Gbk => gbk_from_string(&text).unwrap_or_else(|| text.into_bytes()),
    }
}

/// 原始字节里混入 NUL 的密度高到一定程度，就当二进制，不去猜编码。
pub fn looks_binary(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    let sample = &bytes[..bytes.len().min(8192)];
    let nul = sample.iter().filter(|b| **b == 0).count();
    nul * 100 > sample.len() * 2
}

/// 已知是二进制容器、用文本方式打开必然乱码的扩展名，返回给用户看的说明。
///
/// 只列用户容易误点的那些：PDF 与图片各有专门的预览通道，不在这里。
pub fn binary_kind(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "xlsx" | "xlsm" | "xlsb" => "Excel 工作簿",
        "xls" => "旧版 Excel 工作簿",
        "docx" | "docm" => "Word 文档",
        "doc" => "旧版 Word 文档",
        "pptx" | "pptm" => "PowerPoint 演示文稿",
        "ppt" => "旧版 PowerPoint 演示文稿",
        "zip" | "7z" | "rar" | "gz" | "bz2" | "xz" | "tar" => "压缩包",
        "exe" | "dll" | "msi" | "sys" | "so" | "dylib" => "可执行文件",
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "flv" => "视频文件",
        "mp3" | "flac" | "wav" | "m4a" | "ogg" | "aac" => "音频文件",
        "psd" | "ai" | "sketch" | "fig" | "blend" => "设计文件",
        "ttf" | "otf" | "woff" | "woff2" => "字体文件",
        "db" | "sqlite" | "sqlite3" | "mdb" => "数据库文件",
        "class" | "jar" | "o" | "obj" | "lib" | "pdb" | "pak" | "iso" | "bin" | "dat" => "二进制文件",
        _ => return None,
    })
}

/// 打开前的判断：这个文件能不能当文本看。
///
/// 先看扩展名（不读盘），再抽头 8KB 看 NUL 密度；带 UTF-16 BOM 的按文本放行。
/// 返回 `Some(说明)` 表示「用文本打开只会看到乱码」，调用方应该先问用户。
pub fn binary_note(path: &Path) -> Option<String> {
    if let Some(kind) = binary_kind(path) {
        return Some(kind.to_string());
    }
    let mut buf = [0u8; 8192];
    let read = fs::File::open(path).ok()?.read(&mut buf).ok()?;
    let head = &buf[..read];
    let utf16 = head.len() >= 2
        && ((head[0] == 0xFF && head[1] == 0xFE) || (head[0] == 0xFE && head[1] == 0xFF));
    if !utf16 && looks_binary(head) {
        return Some("二进制数据".to_string());
    }
    None
}

/// 读取文本文件：先看大小，再解码。
pub fn read_text(path: &Path) -> io::Result<DecodedText> {
    let meta = fs::metadata(path)?;
    if meta.len() > MAX_TEXT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("文件过大（{}），请用专用工具打开", human_size(meta.len())),
        ));
    }
    let bytes = fs::read(path)?;
    Ok(decode(&bytes))
}

pub fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// 本文档上次读/写时的磁盘快照。仅比较 mtime 会漏掉同一时间粒度内的覆盖，
/// 所以同时核对长度与内容指纹；该值只用于乐观并发检查，不承担密码学用途。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskStamp {
    pub modified: Option<SystemTime>,
    pub len: u64,
    pub hash: u64,
}

impl DiskStamp {
    pub fn read(path: &Path) -> Option<Self> {
        let bytes = fs::read(path).ok()?;
        let modified = fs::metadata(path).and_then(|m| m.modified()).ok();
        Some(Self::from_bytes(&bytes, modified))
    }

    pub fn from_bytes(bytes: &[u8], modified: Option<SystemTime>) -> Self {
        // FNV-1a 64-bit：不引入依赖，且能识别同长度、同时间戳的内容变化。
        let mut hash = 0xcbf29ce484222325u64;
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        Self {
            modified,
            len: bytes.len() as u64,
            hash,
        }
    }

    pub fn still_matches(&self, path: &Path) -> bool {
        Self::read(path).is_some_and(|current| current == *self)
    }
}

pub fn file_size(path: &Path) -> u64 {
    fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// 人类可读的大小，状态栏和错误提示共用。
pub fn human_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    let b = bytes as f64;
    if b < KIB {
        format!("{bytes} B")
    } else if b < KIB * KIB {
        format!("{:.1} KB", b / KIB)
    } else {
        format!("{:.1} MB", b / (KIB * KIB))
    }
}

/// 原子写：先写同目录临时文件，再用重命名替换。
///
/// 崩溃时最坏留下一个 `.tmp`，原文件保持完整；这是设置文件和用户文档共同的要求。
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "rustopen.tmp".to_string());
    let tmp = unique_sibling(dir, &file_name, "tmp");
    let backup = unique_sibling(dir, &file_name, "bak");

    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }

    let had_original = path.exists();
    if had_original {
        // 先挪走原件：Windows 上 rename 不覆盖已有文件。
        if fs::rename(path, &backup).is_err() {
            let _ = fs::remove_file(&tmp);
            return Err(io::Error::other("无法替换原文件：可能被其他程序占用"));
        }
    }

    match fs::rename(&tmp, path) {
        Ok(()) => {
            if had_original {
                let _ = fs::remove_file(&backup);
            }
            Ok(())
        }
        Err(err) => {
            // 回滚，别把用户的文件弄丢。
            let _ = fs::rename(&backup, path);
            let _ = fs::remove_file(&tmp);
            Err(err)
        }
    }
}

fn unique_sibling(dir: &Path, file_name: &str, ext: &str) -> PathBuf {
    for attempt in 0..64u32 {
        let candidate = dir.join(format!(
            ".{file_name}.{}.{}.{ext}",
            std::process::id(),
            attempt
        ));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!(".{file_name}.{}.{ext}", std::process::id()))
}

/// 把系统代码页 936 转成 UTF-8 字符串；解不干净时返回 None。
#[cfg(windows)]
fn gbk_to_string(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, MB_ERR_INVALID_CHARS};

    if bytes.is_empty() {
        return Some(String::new());
    }
    let len = unsafe {
        MultiByteToWideChar(
            936,
            MB_ERR_INVALID_CHARS,
            bytes.as_ptr(),
            bytes.len() as i32,
            std::ptr::null_mut(),
            0,
        )
    };
    if len <= 0 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    let written = unsafe {
        MultiByteToWideChar(
            936,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            buf.as_mut_ptr(),
            len,
        )
    };
    if written <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..written as usize]))
}

#[cfg(not(windows))]
fn gbk_to_string(_bytes: &[u8]) -> Option<String> {
    None
}

#[cfg(windows)]
fn gbk_from_string(text: &str) -> Option<Vec<u8>> {
    use windows_sys::Win32::Globalization::WideCharToMultiByte;

    let units: Vec<u16> = text.encode_utf16().collect();
    if units.is_empty() {
        return Some(Vec::new());
    }
    let len = unsafe {
        WideCharToMultiByte(
            936,
            0,
            units.as_ptr(),
            units.len() as i32,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            std::ptr::null_mut(),
        )
    };
    if len <= 0 {
        return None;
    }
    let mut buf = vec![0u8; len as usize];
    let written = unsafe {
        WideCharToMultiByte(
            936,
            0,
            units.as_ptr(),
            units.len() as i32,
            buf.as_mut_ptr(),
            len,
            std::ptr::null(),
            std::ptr::null_mut(),
        )
    };
    if written <= 0 {
        return None;
    }
    buf.truncate(written as usize);
    Some(buf)
}

#[cfg(not(windows))]
fn gbk_from_string(_text: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_roundtrips_and_keeps_crlf() {
        let src = "第一行\r\nsecond\r\n";
        let d = decode(src.as_bytes());
        assert_eq!(d.encoding, Encoding::Utf8);
        assert_eq!(d.eol, Eol::Crlf);
        assert!(!d.lossy);
        assert_eq!(d.text, "第一行\nsecond\n");
        assert_eq!(encode(&d.text, d.encoding, d.eol), src.as_bytes());
    }

    #[test]
    fn utf8_bom_is_stripped_and_restored() {
        let mut bytes = BOM_UTF8.to_vec();
        bytes.extend_from_slice(b"hello\n");
        let d = decode(&bytes);
        assert_eq!(d.encoding, Encoding::Utf8Bom);
        assert_eq!(d.text, "hello\n");
        assert_eq!(encode(&d.text, d.encoding, d.eol), bytes);
    }

    #[test]
    fn utf16le_with_bom_decodes_and_roundtrips() {
        let mut bytes = BOM_UTF16LE.to_vec();
        for unit in "中文\n".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let d = decode(&bytes);
        assert_eq!(d.encoding, Encoding::Utf16Le);
        assert_eq!(d.text, "中文\n");
        assert!(!d.lossy);
        assert_eq!(encode(&d.text, d.encoding, d.eol), bytes);
    }

    #[cfg(windows)]
    #[test]
    fn gbk_decodes_and_roundtrips() {
        // "中文测试" 的 GBK 字节
        let bytes = [0xD6, 0xD0, 0xCE, 0xC4, 0xB2, 0xE2, 0xCA, 0xD4];
        let d = decode(&bytes);
        assert_eq!(d.encoding, Encoding::Gbk, "should detect GBK, got {:?}", d);
        assert_eq!(d.text, "中文测试");
        assert!(!d.lossy);
        assert_eq!(encode(&d.text, d.encoding, d.eol), bytes);
    }

    #[test]
    fn invalid_bytes_become_read_only_lossy_text() {
        // 0xFF 0xFE 之后跟奇数个字节：UTF-16 主体长度不合法
        let d = decode(&[0xFF, 0xFE, 0x41]);
        assert!(d.lossy);
        assert!(d.read_only());
    }

    #[test]
    fn binary_detection_catches_nul_heavy_files() {
        let mut bytes = vec![0u8; 64];
        bytes.extend_from_slice(b"abc");
        assert!(looks_binary(&bytes));
        assert!(!looks_binary(b"plain text\n"));
    }

    #[test]
    fn office_documents_are_named_before_opening() {
        assert_eq!(binary_kind(Path::new("报表.xlsx")), Some("Excel 工作簿"));
        assert_eq!(binary_kind(Path::new("a.DOCX")), Some("Word 文档"));
        assert_eq!(binary_kind(Path::new("slides.pptx")), Some("PowerPoint 演示文稿"));
        assert_eq!(binary_kind(Path::new("pack.zip")), Some("压缩包"));
        assert_eq!(binary_kind(Path::new("app.exe")), Some("可执行文件"));
        assert_eq!(binary_kind(Path::new("src/main.rs")), None);
        assert_eq!(binary_kind(Path::new("notes.md")), None);
    }

    #[test]
    fn plain_text_and_utf16_files_are_not_flagged() {
        let dir = std::env::temp_dir().join("rustopen-binary-note-test");
        std::fs::create_dir_all(&dir).unwrap();

        let text = dir.join("a.txt");
        std::fs::write(&text, b"hello\nworld\n").unwrap();
        assert_eq!(binary_note(&text), None);

        // UTF-16 的 NUL 密度很高，但它还是文本，不该拦。
        let utf16 = dir.join("b.txt");
        let mut bytes = vec![0xFF, 0xFE];
        for unit in "hi".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        std::fs::write(&utf16, &bytes).unwrap();
        assert_eq!(binary_note(&utf16), None);

        // 没有可辨识扩展名、但里面全是 NUL 的，按二进制处理。
        let blob = dir.join("c.unknown");
        std::fs::write(&blob, vec![0u8; 256]).unwrap();
        assert_eq!(binary_note(&blob).as_deref(), Some("二进制数据"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn eol_restore_switches_back() {
        assert_eq!(Eol::Crlf.restore("a\nb"), "a\r\nb");
        assert_eq!(Eol::Cr.restore("a\nb"), "a\rb");
        assert_eq!(Eol::Lf.restore("a\nb"), "a\nb");
    }

    #[test]
    fn atomic_write_replaces_existing_file() {
        let dir = std::env::temp_dir().join(format!("rustopen-io-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, b"old").unwrap();
        atomic_write(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert!(std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn human_size_uses_binary_units() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(2048), "2.0 KB");
    }

    /// 用户从状态栏指定编码重开：指定了就按它解，不再走自动探测。
    #[test]
    fn decode_as_honours_the_requested_encoding() {
        // 同一份字节：自动探测当 UTF-8/GBK 都解不出干净文本，指定 GBK 才行。
        let bytes = [0xD6, 0xD0, 0xCE, 0xC4, 0xB2, 0xE2, 0xCA, 0xD4];
        let d = decode_as(&bytes, Encoding::Gbk);
        assert_eq!(d.encoding, Encoding::Gbk);
        assert_eq!(d.text, "中文测试");
        assert!(!d.lossy);

        // 没有 BOM 的 UTF-16LE：自动探测会误判成二进制，指定后能读对。
        let utf16: Vec<u8> = "ab".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let d = decode_as(&utf16, Encoding::Utf16Le);
        assert_eq!(d.text, "ab");
        assert!(!d.lossy);

        // 指定 UTF-8 但内容不是合法 UTF-8：给只读结果，不悄悄换成 GBK。
        let d = decode_as(&bytes, Encoding::Utf8);
        assert!(d.lossy);
        assert!(d.read_only());
        assert_eq!(d.encoding, Encoding::Utf8);
    }

    /// 带 BOM 的文件按不带 BOM 的编码打开时，BOM 会被当成正文留在开头。
    #[test]
    fn decode_as_strips_a_bom_that_matches_the_choice() {
        let bom_utf8 = b"\xEF\xBB\xBFhi";
        assert_eq!(decode_as(bom_utf8, Encoding::Utf8Bom).text, "hi");
        assert_eq!(decode_as(bom_utf8, Encoding::Utf8Bom).encoding, Encoding::Utf8Bom);
        // 选「UTF-8」而文件有 BOM：仍按 UTF-8 BOM 记录，保存时才不会掉 BOM。
        let d = decode_as(bom_utf8, Encoding::Utf8);
        assert_eq!(d.text, "hi");
        assert_eq!(d.encoding, Encoding::Utf8Bom);
        let bom_le: Vec<u8> = [
            &[0xFFu8, 0xFE][..],
            &"hi".encode_utf16().flat_map(|u| u.to_le_bytes()).collect::<Vec<u8>>(),
        ]
        .concat();
        assert_eq!(decode_as(&bom_le, Encoding::Utf16Le).text, "hi");
        // 明确选 GBK 时不剥 BOM：这三字节在 GBK 里是合法汉字（或半汉字），
        // 剥掉就是丢数据，宁可让用户看到偏移的头三个字节。
        let gbk = decode_as(b"\xEF\xBB\xBFhi", Encoding::Gbk);
        assert_ne!(gbk.text, "hi");
    }
}

/// 从文件头读出图片的像素尺寸。只认常见的五种光栅格式；判断不出来时返回
/// `None`，界面回落到默认显示尺寸，不影响预览本身。
pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 {
        return None;
    }

    // PNG：8 字节签名 + IHDR，宽高是大端 u32。
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR" {
        return Some((be_u32(&bytes[16..20]), be_u32(&bytes[20..24])));
    }

    // GIF：逻辑屏幕宽高是小端 u16。
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        let w = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
        let h = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
        return Some((w, h));
    }

    // BMP：BITMAPINFOHEADER 的宽高是小端 i32（高度为负表示自上而下）。
    if bytes.starts_with(b"BM") && bytes.len() >= 26 {
        let w = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]).unsigned_abs();
        let h = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).unsigned_abs();
        return Some((w, h));
    }

    // WEBP：RIFF....WEBP，再按 VP8 / VP8L / VP8X 三种块头解析。
    if bytes.len() >= 30 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        match &bytes[12..16] {
            b"VP8X" => {
                let w = 1 + le_u24(&bytes[24..27]);
                let h = 1 + le_u24(&bytes[27..30]);
                return Some((w, h));
            }
            b"VP8L" => {
                let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
                return Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1));
            }
            b"VP8 " => {
                // 关键帧头：3 字节帧标记 + 3 字节起始码，然后是 14 位宽高。
                if bytes.len() >= 30 && bytes[23..26] == [0x9D, 0x01, 0x2A] {
                    let w = u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF;
                    let h = u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF;
                    return Some((w as u32, h as u32));
                }
            }
            _ => {}
        }
    }

    // JPEG：扫描段，SOFn 里带尺寸。
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = bytes[i + 1];
            if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
                i += 2;
                continue;
            }
            let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            let is_sof = matches!(
                marker,
                0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
            );
            if is_sof {
                let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
                return Some((w, h));
            }
            if len < 2 {
                break;
            }
            i += 2 + len;
        }
    }

    None
}

fn be_u32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn le_u24(bytes: &[u8]) -> u32 {
    bytes[0] as u32 | (bytes[1] as u32) << 8 | (bytes[2] as u32) << 16
}
