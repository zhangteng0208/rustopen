//! 阅读现场、崩溃恢复与快速定位的纯数据层。
//! 不依赖窗口系统，所有持久化都走原子写入，便于在单元测试中隔离验证。

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::paths;

const MAX_SPOTS: usize = 64;
const MAX_RECOVERY: usize = 32;
const MAX_RECOVERY_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GotoError {
    OutOfRange { line: u32, total: u32 },
}

impl GotoError {
    pub fn message(&self) -> String {
        match self {
            Self::OutOfRange { line, total } => {
                format!("第 {line} 行超出范围：当前文档共 {total} 行，正文与光标未改变")
            }
        }
    }
}

/// 解析 1 起的行号/列号；不静默夹到末尾。列号省略时为该行第一个字符。
pub fn parse_goto(query: &str) -> Option<(u32, Option<u32>)> {
    let query = query.trim();
    let (line, column) = match query.split_once([':', ',']) {
        Some((line, column)) => (line.trim(), Some(column.trim())),
        None => (query, None),
    };
    let line: u32 = line.parse().ok().filter(|n| *n > 0)?;
    let column = match column {
        Some(text) => Some(text.parse::<u32>().ok().filter(|n| *n > 0)?),
        None => None,
    };
    Some((line, column))
}

/// UTF-8 字节偏移；行号和列号均按 1 起计算的字符位置。
pub fn locate_line(text: &str, line: u32, column: Option<u32>) -> Result<usize, GotoError> {
    let total = if text.is_empty() {
        1
    } else {
        text.split_inclusive('\n').count() + usize::from(text.ends_with('\n'))
    } as u32;
    if line == 0 || line > total.max(1) {
        return Err(GotoError::OutOfRange { line, total });
    }
    if text.is_empty() {
        return Ok(0);
    }
    // 末尾换行之后还有一条合法的空行，光标位于文档末尾。
    if text.ends_with('\n') && line == total {
        return Ok(text.len());
    }
    let Some(source_line) = text.split_inclusive('\n').nth(line as usize - 1) else {
        return Err(GotoError::OutOfRange { line, total });
    };
    let body = source_line.trim_end_matches(['\r', '\n']);
    let char_count = body.chars().count();
    let column = column.unwrap_or(1).max(1);
    // 列越界夹到行尾符合多数编辑器行为；行越界则明确报错且不移动。
    let target_col = (column as usize).min(char_count + 1);
    let byte_in_line: usize = body.chars().take(target_col - 1).map(char::len_utf8).sum();
    Ok(source_line.as_ptr() as usize - text.as_ptr() as usize + byte_in_line)
}

/// 恢复的字节偏移若超出文件或落在多字节字符中间，就向最近的合法边界收缩。
pub fn clamp_cursor(text: &str, cursor: usize) -> usize {
    let mut at = cursor.min(text.len());
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ReadingSpot {
    pub path: PathBuf,
    pub cursor: usize,
    pub scroll_y: f64,
}

impl Default for ReadingSpot {
    fn default() -> Self {
        Self { path: PathBuf::new(), cursor: 0, scroll_y: 0.0 }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ReadingStore {
    pub active: Option<PathBuf>,
    pub spots: Vec<ReadingSpot>,
}

impl ReadingStore {
    pub fn load() -> Self {
        let mut store: Self = std::fs::read_to_string(paths::reading_path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        store.spots.retain(|spot| !spot.path.as_os_str().is_empty() && spot.scroll_y.is_finite());
        store.spots.truncate(MAX_SPOTS);
        store
    }

    pub fn save(&self) -> std::io::Result<()> {
        let bytes = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        crate::io::atomic_write(&paths::reading_path(), &bytes)
    }

    pub fn upsert(&mut self, spot: ReadingSpot) {
        self.spots.retain(|item| item.path != spot.path);
        self.spots.insert(0, spot);
        self.spots.truncate(MAX_SPOTS);
    }

    pub fn get(&self, path: &Path) -> Option<&ReadingSpot> {
        self.spots.iter().find(|spot| spot.path == path)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RecoveryEntry {
    /// 已命名文件使用规范路径；未命名草稿使用 `untitled:<时间>-<序号>`。
    pub id: String,
    pub path: Option<PathBuf>,
    pub title: String,
    pub text: String,
    pub saved_at: u64,
}

impl Default for RecoveryEntry {
    fn default() -> Self {
        Self { id: String::new(), path: None, title: String::new(), text: String::new(), saved_at: 0 }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RecoveryStore {
    pub entries: Vec<RecoveryEntry>,
}

impl RecoveryStore {
    pub fn load() -> Self {
        let mut store: Self = std::fs::read_to_string(paths::recovery_path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        store.sanitize();
        store
    }

    fn sanitize(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.entries.retain(|entry| {
            !entry.id.is_empty() && !entry.text.is_empty() && seen.insert(entry.id.clone())
        });
        self.entries.truncate(MAX_RECOVERY);
        while self.entries.len() > 1
            && self.entries.iter().map(|item| item.text.len()).sum::<usize>() > MAX_RECOVERY_BYTES
        {
            self.entries.pop();
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let bytes = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        crate::io::atomic_write(&paths::recovery_path(), &bytes)
    }

    /// 同一文档只留最新快照；超预算时优先淘汰最旧的非当前草稿。
    pub fn upsert(&mut self, entry: RecoveryEntry) {
        self.entries.retain(|item| item.id != entry.id);
        if entry.text.is_empty() {
            return;
        }
        self.entries.insert(0, entry);
        self.entries.truncate(MAX_RECOVERY);
        while self.entries.len() > 1
            && self.entries.iter().map(|item| item.text.len()).sum::<usize>() > MAX_RECOVERY_BYTES
        {
            self.entries.pop();
        }
    }

    pub fn remove(&mut self, id: &str) {
        self.entries.retain(|item| item.id != id);
    }
}

pub fn now_epoch() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

static DRAFT_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn draft_id() -> String {
    format!("untitled:{}-{}", now_epoch(), DRAFT_SEQ.fetch_add(1, Ordering::Relaxed))
}

/// 快速打开排名：文件名精确前缀优先，其次文件名包含，再其次路径命中；
/// 多个词以 AND 匹配路径。空查询按传入顺序返回（已打开标签/最近文件优先）。
pub fn rank_files(query: &str, candidates: &[(String, String)]) -> Vec<usize> {
    let terms: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let mut hits: Vec<(u8, usize, usize)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(index, (name, path))| {
            let name = name.to_lowercase();
            let path = format!("{name} {}", path.to_lowercase());
            if !terms.iter().all(|term| path.contains(term)) {
                return None;
            }
            if terms.is_empty() {
                return Some((2, 0, index));
            }
            let first = &terms[0];
            let score = if name == *first {
                0
            } else if name.starts_with(first) {
                1
            } else if name.contains(first) {
                2
            } else {
                3
            };
            Some((score, name.len(), index))
        })
        .collect();
    hits.sort();
    hits.into_iter().map(|(_, _, index)| index).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goto_handles_unicode_and_reports_bad_lines() {
        let text = "a\n你好\r\nz";
        assert_eq!(locate_line(text, 2, None).unwrap(), 2);
        assert_eq!(locate_line(text, 2, Some(2)).unwrap(), 5);
        assert_eq!(locate_line(text, 3, Some(99)).unwrap(), 11);
        assert!(matches!(locate_line(text, 0, None), Err(GotoError::OutOfRange { .. })));
        assert!(matches!(locate_line(text, 4, None), Err(GotoError::OutOfRange { line: 4, total: 3 })));
        assert_eq!(parse_goto(" 42:8 "), Some((42, Some(8))));
        assert_eq!(parse_goto("7"), Some((7, None)));
        assert_eq!(parse_goto("0"), None);
        assert_eq!(parse_goto("x"), None);
        assert_eq!(locate_line("", 1, Some(9)), Ok(0));
        assert_eq!(locate_line("a\n", 2, None), Ok(2));
        assert_eq!(locate_line("a\n", 3, None), Err(GotoError::OutOfRange { line: 3, total: 2 }));
        assert_eq!(locate_line("\n", 2, None), Ok(1));
        assert_eq!(clamp_cursor("你a", 2), 0);
        assert_eq!(clamp_cursor("你a", 99), 4);
    }

    #[test]
    fn reading_store_is_bounded_and_sanitizes() {
        let mut store = ReadingStore::default();
        for i in 0..70 {
            store.upsert(ReadingSpot { path: PathBuf::from(format!("{i}.txt")), cursor: i, scroll_y: i as f64 });
        }
        assert_eq!(store.spots.len(), MAX_SPOTS);
        assert_eq!(store.get(Path::new("69.txt")).unwrap().cursor, 69);
        assert_eq!(store.get(Path::new("0.txt")), None);
        store.upsert(ReadingSpot { path: PathBuf::from("69.txt"), cursor: 1, scroll_y: 2.0 });
        assert_eq!(store.spots.iter().filter(|s| s.path == Path::new("69.txt")).count(), 1);
    }

    #[test]
    fn recovery_replaces_same_id_and_removes_empty() {
        let mut store = RecoveryStore::default();
        store.upsert(RecoveryEntry { id: "a".into(), title: "a.txt".into(), text: "one".into(), ..Default::default() });
        store.upsert(RecoveryEntry { id: "b".into(), title: "b.txt".into(), text: "two".into(), ..Default::default() });
        store.upsert(RecoveryEntry { id: "a".into(), title: "a.txt".into(), text: "new".into(), ..Default::default() });
        assert_eq!(store.entries.len(), 2);
        assert_eq!(store.entries[0].text, "new");
        store.upsert(RecoveryEntry { id: "a".into(), ..Default::default() });
        assert_eq!(store.entries.len(), 1);
        store.remove("b");
        assert!(store.entries.is_empty());
    }

    #[test]
    fn recovery_is_bounded_even_from_corrupt_or_duplicate_input() {
        let mut store = RecoveryStore {
            entries: (0..50)
                .map(|i| RecoveryEntry {
                    id: format!("id-{}", i % 40),
                    title: format!("{i}.txt"),
                    text: format!("draft {i}"),
                    ..Default::default()
                })
                .collect(),
        };
        store.entries.push(RecoveryEntry { id: String::new(), text: "bad".into(), ..Default::default() });
        store.entries.push(RecoveryEntry { id: "empty".into(), text: String::new(), ..Default::default() });
        store.sanitize();
        assert!(store.entries.len() <= MAX_RECOVERY);
        let ids: std::collections::HashSet<_> = store.entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids.len(), store.entries.len());
        assert!(store.entries.iter().all(|e| !e.id.is_empty() && !e.text.is_empty()));
        let mut oversized = RecoveryStore::default();
        for i in 0..4 {
            oversized.upsert(RecoveryEntry {
                id: format!("large-{i}"),
                text: "x".repeat(MAX_RECOVERY_BYTES / 2),
                ..Default::default()
            });
        }
        assert!(oversized.entries.len() <= 2);
        assert!(oversized.entries.iter().map(|e| e.text.len()).sum::<usize>() <= MAX_RECOVERY_BYTES);
    }

    #[test]
    fn quick_open_ranks_name_before_path() {
        let files = vec![
            ("other.rs".into(), "src/other.rs".into()),
            ("main.rs".into(), "src/main.rs".into()),
            ("domain.rs".into(), "tests/main/domain.rs".into()),
        ];
        assert_eq!(rank_files("main", &files)[0], 1);
        assert_eq!(rank_files("rs main", &files).len(), 2);
        assert!(rank_files("zzz", &files).is_empty());
    }
}
