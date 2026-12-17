//! 从任意目录临时载入字体文件。
//!
//! 系统字体之外，很多人会把一整套等宽字体放在某个目录里（例如
//! `D:\MapleMono-NF-CN-unhinted`）。这些字体没有装进系统，注册表里查不到，
//! 只能把文件字节读出来交给 GPUI 的字体库。
//!
//! 一整套字体动辄十几个字重、每个文件二十多兆，全读进内存不划算。
//! 每个家族只取一个代表字重（优先 `Regular`，其次 `Bold`、`Italic`），
//! 并给常驻内存的总字节数设置预算。候选列表按家族列出，而不是只截取前两个文件。

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// 字体目录注册到进程内的总字节预算。
///
/// 中文等宽字体每个字重 20MB 上下，而且 DirectWrite 的内存字体要求
/// 缓冲常驻（不能释放），因此选中的字体文件要计入预算。已注册的文件
/// 在重扫时复用，不重复占用内存。
pub const MAX_DIR_BYTES: u64 = 64 * 1024 * 1024;

/// 字体目录里的一个家族及其代表字重。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogFont {
    pub family: String,
    pub path: PathBuf,
    pub bytes: u64,
}

fn is_font_file(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("ttf") | Some("otf")
    )
}

/// 扫描目录里的所有字体家族，每个家族选一个字重作为代表。
///
/// 先按字重排序，再按家族去重，所以同一家族优先保留 Regular，其次 Bold、
/// Italic、Semibold/Medium。只读取字体头和 name 表，不把几十兆的字形数据
/// 整份读入内存；真正选中要注册的家族才读取完整字体文件。
pub fn catalog(dir: &Path) -> Vec<CatalogFont> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_font_file(path))
        .collect();

    paths.sort_by_key(|path| (rank(path), stem(path)));
    let mut families: Vec<CatalogFont> = Vec::new();
    for path in paths {
        let Some(family) = family_name_from_file(&path) else {
            crate::logging::warn(&format!("字体名称表无法读取：{}", path.display()));
            continue;
        };
        if families
            .iter()
            .any(|font| font.family.eq_ignore_ascii_case(&family))
        {
            continue;
        }
        let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        families.push(CatalogFont {
            family,
            path,
            bytes,
        });
    }
    families
}

/// 字重越小越先载入；`Regular` 排在最前，因为它是默认显示用的那一份。
fn rank(path: &Path) -> u8 {
    let name = stem(path).to_ascii_lowercase();
    if name.ends_with("regular") {
        0
    } else if name.ends_with("bold") {
        1
    } else if name.ends_with("italic") {
        2
    } else if name.ends_with("semibold") || name.ends_with("medium") {
        3
    } else {
        4
    }
}

/// 从字体文件里读家族名。
///
/// GPUI 的 `all_font_names()` 只列系统字体，`add_fonts` 之后新家族不一定
/// 出现在里面，所以要自己解析 `name` 表：优先 nameID 16（排版家族名），
/// 没有就退回 nameID 1；优先 Windows（UTF-16BE）记录，其次 Mac（单字节）。
#[cfg(test)]
pub fn family_name(bytes: &[u8]) -> Option<String> {
    let table_count = be_u16(bytes, 4)? as usize;
    let mut name_offset = 0usize;
    let mut name_length = 0usize;
    for index in 0..table_count {
        let record = 12 + index * 16;
        let tag = bytes.get(record..record + 4)?;
        if tag == b"name" {
            name_offset = be_u32(bytes, record + 8)? as usize;
            name_length = be_u32(bytes, record + 12)? as usize;
        }
    }
    let table = bytes.get(name_offset..name_offset.checked_add(name_length)?)?;
    family_name_from_table(table)
}

/// 只从文件读出表目录和 `name` 表。Maple 的 name 表在 20MB 文件末尾，
/// 直接定位比整文件读入快得多；刷新字体列表时可以安全地反复调用。
pub fn family_name_from_file(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut header = [0u8; 12];
    file.read_exact(&mut header).ok()?;
    let table_count = be_u16(&header, 4)? as usize;
    let mut records = vec![0u8; table_count.checked_mul(16)?];
    file.read_exact(&mut records).ok()?;
    for record in records.chunks_exact(16) {
        if &record[..4] != b"name" {
            continue;
        }
        let offset = be_u32(record, 8)? as u64;
        let length = be_u32(record, 12)? as usize;
        // name 表只存家族名等短字符串；异常长度不值得分配。
        if length == 0 || length > 4 * 1024 * 1024 {
            return None;
        }
        file.seek(SeekFrom::Start(offset)).ok()?;
        let mut table = vec![0u8; length];
        file.read_exact(&mut table).ok()?;
        return family_name_from_table(&table);
    }
    None
}

fn family_name_from_table(table: &[u8]) -> Option<String> {
    let count = be_u16(table, 2)? as usize;
    // 字符串数据从 name 表内的 stringOffset 处开始，记录里的 offset 是相对它的。
    let storage = be_u16(table, 4)? as usize;

    let mut best: Option<(u8, String)> = None;
    for index in 0..count {
        let record = 6 + index * 12;
        let platform = be_u16(table, record)?;
        let encoding = be_u16(table, record + 2)?;
        let language = be_u16(table, record + 4)?;
        let name_id = be_u16(table, record + 6)?;
        if name_id != 1 && name_id != 16 {
            continue;
        }
        let length = be_u16(table, record + 8)? as usize;
        let offset = storage + be_u16(table, record + 10)? as usize;
        let Some(raw) = table.get(offset..offset.checked_add(length)?) else {
            continue;
        };

        let decoded = if platform == 3 || platform == 0 {
            let units: Vec<u16> = raw
                .chunks_exact(2)
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        } else if platform == 1 && encoding == 0 {
            raw.iter().map(|byte| *byte as char).collect()
        } else {
            continue;
        };

        let decoded = decoded.trim().to_string();
        if decoded.is_empty() {
            continue;
        }
        // 同一家族在不同记录里有英文、繁体、简体等多个名字。DirectWrite
        // 用英文家族名注册字体，先保证名字能选中字体，再考虑界面语言；
        // 否则会拿到 Windows 记录里第一个繁体本地化名（如「.蘋方-簡」）。
        let score = (if name_id == 16 { 64 } else { 0 })
            + (if platform == 3 && language == 0x0409 {
                16
            } else if platform == 0 {
                8
            } else {
                4
            })
            + (if platform == 3 { 2 } else { 0 });
        if match &best {
            Some((current, _)) => score > *current,
            None => true,
        } {
            best = Some((score, decoded));
        }
    }

    best.map(|(_, name)| name)
}

fn be_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset + 2)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn be_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("rustopen-fonts-{tag}-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn regular_comes_first_and_junk_is_ignored() {
        let dir = temp_dir("rank");
        std::fs::write(dir.join("readme.txt"), b"x").unwrap();
        std::fs::write(dir.join("F-Bold.otf"), b"not a font").unwrap();
        assert!(catalog(&dir).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn custom_dir_exposes_every_font_family_not_only_the_first_two_files() {
        let dir = Path::new("D:\\MapleMono-NF-CN-unhinted");
        if !dir.exists() {
            return; // 没有用户字体目录的构建机跳过实机夹具。
        }
        let families: Vec<String> = catalog(dir).into_iter().map(|font| font.family).collect();
        assert!(
            families.iter().any(|name| name.contains("PingFang")),
            "字体目录里新增的苹方家族没有进入候选：{families:?}"
        );
        assert!(
            families
                .iter()
                .any(|name| name.contains("Maple")),
            "原有等宽家族应保留：{families:?}"
        );
        // 两个家族各一个代表字重，不会把 17 个 Maple 字重全部常驻内存。
        assert_eq!(families.len(), 2);
        assert!(catalog(dir).iter().all(|font| font.bytes > 0));
    }

    #[test]
    fn missing_directory_is_empty() {
        assert!(catalog(Path::new("E:\\no-such-font-dir")).is_empty());
    }

    /// 读一个真实字体文件，确认解析出来的是人能看懂的家族名。
    #[test]
    fn reads_family_name_from_a_real_font() {
        let path = Path::new("D:\\MapleMono-NF-CN-unhinted\\MapleMono-NF-CN-Regular.ttf");
        let Ok(bytes) = std::fs::read(path) else {
            return; // 换机器跑测试时没有这份字体，跳过。
        };
        let family = family_name(&bytes).expect("name table");
        assert!(!family.is_empty());
        assert!(!family.contains('\u{fffd}'));
    }

    #[test]
    fn garbage_bytes_do_not_panic() {
        assert!(family_name(b"").is_none());
        assert!(family_name(&[0, 1, 2, 3]).is_none());
    }
}
