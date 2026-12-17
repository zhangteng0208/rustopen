//! 文件对比的数据边界：把编辑器缓冲或磁盘文件取成不可变快照，再做预算检查。
//! 读取与解码复用 `io` 的无损路径；有损文本、二进制、图片、PDF 不进入比较。

use std::fs;
use std::path::Path;

use crate::diff::{self, DiffResult, MAX_COMPARE_LINES};
use crate::io::{self, Encoding, Eol};

/// 单侧快照的字节上限。比编辑器 32 MiB 的打开上限更保守，保证后台比较与结果内存可控。
pub const MAX_SIDE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceOrigin {
    /// 编辑器中的当前文本（可能尚未保存）。
    Buffer,
    /// 从磁盘读取的当时版本。
    Disk,
}

#[derive(Debug, Clone)]
pub struct SourceSnapshot {
    pub title: String,
    pub detail: String,
    pub origin: SourceOrigin,
    pub text: String,
    pub eol: Eol,
    pub encoding: Encoding,
}

impl SourceSnapshot {
    pub fn from_buffer(
        title: impl Into<String>,
        detail: impl Into<String>,
        text: String,
        eol: Eol,
        encoding: Encoding,
    ) -> Result<Self, String> {
        if text.len() > MAX_SIDE_BYTES {
            return Err(format!(
                "一侧文本为 {}，超过对比单侧 {} MiB 上限；仍可在编辑器中查看",
                io::human_size(text.len() as u64),
                MAX_SIDE_BYTES / (1024 * 1024)
            ));
        }
        Ok(Self {
            title: title.into(),
            detail: detail.into(),
            origin: SourceOrigin::Buffer,
            text,
            eol,
            encoding,
        })
    }

    pub fn from_disk(path: &Path) -> Result<Self, String> {
        let meta = fs::metadata(path).map_err(|err| format!("读取失败：{err}"))?;
        if !meta.is_file() {
            return Err("请选择文本文件，而不是文件夹".to_string());
        }
        if meta.len() > MAX_SIDE_BYTES as u64 {
            return Err(format!(
                "磁盘文件为 {}，超过对比单侧 {} MiB 上限；仍可在编辑器中查看",
                io::human_size(meta.len()),
                MAX_SIDE_BYTES / (1024 * 1024)
            ));
        }
        let bytes = fs::read(path).map_err(|err| format!("读取失败：{err}"))?;
        if bytes.len() > MAX_SIDE_BYTES {
            return Err(format!(
                "读取到 {}，超过对比单侧 {} MiB 上限",
                io::human_size(bytes.len() as u64),
                MAX_SIDE_BYTES / (1024 * 1024)
            ));
        }
        if io::binary_note(path).is_some() {
            return Err("这是二进制、图片或文档文件；文件对比仅支持无损文本".to_string());
        }
        let decoded = io::decode(&bytes);
        if decoded.lossy {
            return Err("包含无法按文本无损解码的内容；为避免乱码误判，不参与对比".to_string());
        }
        let title = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        Ok(Self {
            title,
            detail: path.display().to_string(),
            origin: SourceOrigin::Disk,
            text: decoded.text,
            eol: decoded.eol,
            encoding: decoded.encoding,
        })
    }

    #[cfg(test)]
    pub fn is_dirty_buffer(&self) -> bool {
        self.origin == SourceOrigin::Buffer
    }
}

#[derive(Debug, Clone)]
pub struct CompareOutput {
    pub a: SourceSnapshot,
    pub b: SourceSnapshot,
    pub diff: DiffResult,
    /// 与被替换行一一计算的字符级强调区间（A 的区间、B 的区间）。
    /// 与行差异一起在后台生成，滚动时不再重复计算。
    pub inline: Vec<Option<(std::ops::Range<usize>, std::ops::Range<usize>)>>,
}

impl CompareOutput {
    /// 行文本完全相同，只因原始换行风格不同（CRLF/LF/CR）而在字节上不同。
    #[cfg(test)]
    pub fn only_eol_differs(&self) -> bool {
        self.diff.is_identical() && self.a.eol != self.b.eol
    }

    pub fn encoding_note(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.a.encoding != self.b.encoding {
            parts.push(format!(
                "编码不同：{} ↔ {}",
                self.a.encoding.label(),
                self.b.encoding.label()
            ));
        }
        if self.a.eol != self.b.eol {
            parts.push(format!(
                "原始换行不同：{} ↔ {}",
                self.a.eol.label(),
                self.b.eol.label()
            ));
        }
        (!parts.is_empty()).then(|| parts.join("；"))
    }
}

pub fn logical_line_count(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    text.bytes().filter(|byte| *byte == b'\n').count() + usize::from(!text.ends_with('\n'))
}

/// 完整执行一次比较。调用方负责把它放到工作线程，避免大文本阻塞界面。
pub fn run(a: SourceSnapshot, b: SourceSnapshot) -> Result<CompareOutput, String> {
    let total_lines = logical_line_count(&a.text) + logical_line_count(&b.text);
    if total_lines > MAX_COMPARE_LINES {
        return Err(format!(
            "两侧合计 {total_lines} 行，超过 {MAX_COMPARE_LINES} 行对比上限；可先缩小要核对的文件"
        ));
    }
    let diff = diff::compare(&a.text, &b.text);
    let inline = diff
        .rows
        .iter()
        .map(|row| {
            if row.kind != crate::diff::RowKind::Replace {
                return None;
            }
            let a_line = &diff.a_lines[row.a? as usize];
            let b_line = &diff.b_lines[row.b? as usize];
            Some(diff::inline_changes(a_line, b_line))
        })
        .collect();
    Ok(CompareOutput { a, b, diff, inline })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::RowKind;

    fn buffer(name: &str, text: &str, eol: Eol) -> SourceSnapshot {
        SourceSnapshot::from_buffer(name, "内存快照", text.to_string(), eol, Encoding::Utf8)
            .unwrap()
    }

    #[test]
    fn buffer_vs_disk_same_path_keeps_unsaved_content_distinct() {
        let dir = std::env::temp_dir().join(format!(
            "rustopen-compare-test-{}-{}",
            std::process::id(),
            crate::workspace::draft_id().replace(':', "-")
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("notes.txt");
        fs::write(&path, "line one\r\nline two\r\n").unwrap();
        let disk = SourceSnapshot::from_disk(&path).unwrap();
        let unsaved = buffer("notes.txt", "line one\nline two changed\n", disk.eol);
        let out = run(unsaved, disk).unwrap();
        assert_eq!(out.diff.changed_blocks, 1);
        assert_eq!(out.diff.insertions, 1);
        assert_eq!(out.diff.deletions, 1);
        assert_eq!(out.a.origin, SourceOrigin::Buffer);
        assert_eq!(out.b.origin, SourceOrigin::Disk);
        assert!(out.a.is_dirty_buffer());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn crlf_lf_only_is_reported_as_eol_difference_not_content_difference() {
        let dir = std::env::temp_dir().join(format!(
            "rustopen-compare-eol-{}-{}",
            std::process::id(),
            crate::workspace::draft_id().replace(':', "-")
        ));
        fs::create_dir_all(&dir).unwrap();
        let a_path = dir.join("a.txt");
        let b_path = dir.join("b.txt");
        fs::write(&a_path, "甲\r\n乙\r\n").unwrap();
        fs::write(&b_path, "甲\n乙\n").unwrap();
        let out = run(
            SourceSnapshot::from_disk(&a_path).unwrap(),
            SourceSnapshot::from_disk(&b_path).unwrap(),
        )
        .unwrap();
        assert!(out.only_eol_differs());
        assert_eq!(out.a.eol, Eol::Crlf);
        assert_eq!(out.b.eol, Eol::Lf);
        assert!(out.encoding_note().unwrap().contains("CRLF"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lossy_and_binary_inputs_are_rejected() {
        let dir = std::env::temp_dir().join(format!(
            "rustopen-compare-bad-{}-{}",
            std::process::id(),
            crate::workspace::draft_id().replace(':', "-")
        ));
        fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("bad.bin");
        fs::write(&bad, [0u8, 1, 2, 0, 0, 3, 0, 4]).unwrap();
        let err = SourceSnapshot::from_disk(&bad).unwrap_err();
        assert!(err.contains("二进制") || err.contains("无损"), "{err}");
        let missing = dir.join("missing.txt");
        assert!(SourceSnapshot::from_disk(&missing)
            .unwrap_err()
            .contains("读取失败"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn size_and_line_budgets_are_enforced() {
        let huge = "x".repeat(MAX_SIDE_BYTES + 1);
        let err = SourceSnapshot::from_buffer("huge", "memory", huge, Eol::Lf, Encoding::Utf8)
            .unwrap_err();
        assert!(err.contains("上限"), "{err}");

        let many = "row\n".repeat(MAX_COMPARE_LINES / 2 + 1);
        let a = buffer("a", &many, Eol::Lf);
        let b = buffer("b", &many, Eol::Lf);
        let err = run(a, b).unwrap_err();
        assert!(err.contains("对比上限"), "{err}");
    }

    #[test]
    fn changed_line_pairs_keep_golden_counts() {
        let out = run(
            buffer("a", "alpha\nbeta\ngamma\ndelta\n", Eol::Lf),
            buffer("b", "alpha\nbeta changed\ngamma\nepsilon\ndelta\n", Eol::Lf),
        )
        .unwrap();
        assert_eq!(out.diff.changed_blocks, 2);
        assert_eq!(out.diff.insertions, 2);
        assert_eq!(out.diff.deletions, 1);
        assert_eq!(
            out.diff
                .rows
                .iter()
                .filter(|r| r.kind == RowKind::Replace)
                .count(),
            1
        );
        assert!(out.encoding_note().is_none());
    }
}
