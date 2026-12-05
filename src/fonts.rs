//! 从任意目录临时载入字体文件。
//!
//! 系统字体之外，很多人会把一整套等宽字体放在某个目录里（例如
//! `D:\MapleMono-NF-CN-unhinted`）。这些字体没有装进系统，注册表里查不到，
//! 只能把文件字节读出来交给 GPUI 的字体库。
//!
//! 一整套字体动辄十几个字重、每个文件二十多兆，全读进内存不划算，
//! 所以只取最常用的几个：优先 `Regular`，其次 `Bold` / `Italic`。

use std::path::{Path, PathBuf};

/// 一次最多载入几个文件。
///
/// 中文等宽字体每个字重 20MB 上下，而且 DirectWrite 的内存字体要求
/// 缓冲常驻（不能释放），所以只取 Regular + Bold 两份，常规排版够用。
const MAX_FILES: usize = 2;

fn is_font_file(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("ttf") | Some("otf")
    )
}

/// 目录里值得载入的字体文件，按「常规 → 粗体 → 斜体 → 其它」排序。
pub fn files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_font_file(path))
        .collect();

    paths.sort_by_key(|path| (rank(path), stem(path)));
    paths.truncate(MAX_FILES);
    paths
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
    let count = be_u16(table, 2)? as usize;
    // 字符串数据从 name 表内的 stringOffset 处开始，记录里的 offset 是相对它的。
    let storage = name_offset + be_u16(table, 4)? as usize;

    let mut best: Option<(u8, String)> = None;
    for index in 0..count {
        let record = 6 + index * 12;
        let platform = be_u16(table, record)?;
        let encoding = be_u16(table, record + 2)?;
        let name_id = be_u16(table, record + 6)?;
        if name_id != 1 && name_id != 16 {
            continue;
        }
        let length = be_u16(table, record + 8)? as usize;
        let offset = storage + be_u16(table, record + 10)? as usize;
        let Some(raw) = bytes.get(offset..offset.checked_add(length)?) else {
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
        let score = (if name_id == 16 { 2 } else { 0 }) + (if platform == 3 { 1 } else { 0 });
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
        for name in [
            "MapleMono-NF-CN-Bold.ttf",
            "MapleMono-NF-CN-Italic.ttf",
            "MapleMono-NF-CN-Regular.ttf",
            "readme.txt",
        ] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }

        let picked: Vec<String> = files(&dir)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();

        assert_eq!(
            picked.first().map(String::as_str),
            Some("MapleMono-NF-CN-Regular.ttf")
        );
        assert!(!picked.iter().any(|n| n.ends_with(".txt")));
        assert_eq!(picked.len(), MAX_FILES);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn caps_the_number_of_files() {
        let dir = temp_dir("cap");
        for index in 0..10 {
            std::fs::write(dir.join(format!("F{index}.otf")), b"x").unwrap();
        }
        assert_eq!(files(&dir).len(), MAX_FILES);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_directory_is_empty() {
        assert!(files(Path::new("E:\\no-such-font-dir")).is_empty());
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
