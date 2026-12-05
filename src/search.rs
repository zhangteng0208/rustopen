//! 查找 / 替换的纯逻辑：给一段文本和一个模式，返回所有匹配区间。
//!
//! 与 UI 解耦（不依赖 gpui），因此可以密集单测；`RustOpenApp` 只负责把
//! `current_range()` 塞给编辑器并滚动过去。

use std::ops::Range;

/// 匹配数量上限，避免在超大文件里对每个字符都做一次分配。
pub const MAX_MATCHES: usize = 10_000;

#[derive(Debug, Default, Clone)]
pub struct SearchState {
    pub open: bool,
    pub replace_visible: bool,
    pub query: String,
    pub replacement: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub matches: Vec<Range<usize>>,
    pub current: usize,
    pub status: String,
}

impl SearchState {
    pub fn close(&mut self) {
        self.open = false;
        self.matches.clear();
        self.current = 0;
        self.status.clear();
    }

    pub fn set_query(&mut self, query: String, hay: &str) {
        self.query = query;
        self.refresh(hay);
    }

    /// 重新计算匹配。查询为空时清空状态，不报错。
    pub fn refresh(&mut self, hay: &str) {
        self.matches = find_all(hay, &self.query, self.case_sensitive, self.whole_word);
        if self.matches.is_empty() {
            self.current = 0;
            self.status = if self.query.is_empty() {
                String::new()
            } else {
                "无匹配".to_string()
            };
        } else {
            self.current = self.current.min(self.matches.len() - 1);
            self.status = format!("{} / {}", self.current + 1, self.matches.len());
        }
    }

    pub fn current_range(&self) -> Option<Range<usize>> {
        self.matches.get(self.current).cloned()
    }

    /// 跳到下一处 / 上一处，末尾循环。
    pub fn step(&mut self, forward: bool) -> Option<Range<usize>> {
        if self.matches.is_empty() {
            return None;
        }
        let len = self.matches.len();
        self.current = if forward {
            (self.current + 1) % len
        } else {
            (self.current + len - 1) % len
        };
        self.status = format!("{} / {}", self.current + 1, len);
        self.current_range()
    }

    /// 把当前匹配替换成替换文本，返回替换后的整篇文本。
    pub fn replace_current(&mut self, hay: &str) -> Option<String> {
        let range = self.current_range()?;
        let mut out = String::with_capacity(hay.len() + self.replacement.len());
        out.push_str(&hay[..range.start]);
        out.push_str(&self.replacement);
        out.push_str(&hay[range.end..]);
        self.refresh(&out);
        Some(out)
    }

    /// 全部替换；返回新文本和替换次数。
    pub fn replace_all(&mut self, hay: &str) -> Option<(String, usize)> {
        if self.matches.is_empty() {
            return None;
        }
        let count = self.matches.len();
        let mut out = String::with_capacity(hay.len());
        let mut cursor = 0;
        for range in &self.matches {
            out.push_str(&hay[cursor..range.start]);
            out.push_str(&self.replacement);
            cursor = range.end;
        }
        out.push_str(&hay[cursor..]);
        self.refresh(&out);
        Some((out, count))
    }
}

/// 在 `hay` 中找出 `needle` 的所有出现位置（字节区间）。
///
/// 大小写不敏感仅对 ASCII 生效——与编辑器自身的搜索行为一致，也避免
/// `to_lowercase()` 改变字节长度导致区间错位。
pub fn find_all(
    hay: &str,
    needle: &str,
    case_sensitive: bool,
    whole_word: bool,
) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    if needle.is_empty() || hay.is_empty() || needle.len() > hay.len() {
        return out;
    }
    for (offset, _) in hay.char_indices() {
        if out.len() >= MAX_MATCHES {
            break;
        }
        let end = offset + needle.len();
        if end > hay.len() || !hay.is_char_boundary(end) {
            continue;
        }
        let candidate = &hay[offset..end];
        let hit = if case_sensitive {
            candidate == needle
        } else {
            candidate.eq_ignore_ascii_case(needle)
        };
        if !hit {
            continue;
        }
        if whole_word && !is_word_boundary(hay, offset, end) {
            continue;
        }
        out.push(offset..end);
    }
    out
}

fn is_word_boundary(hay: &str, start: usize, end: usize) -> bool {
    let before = hay[..start].chars().next_back();
    let after = hay[end..].chars().next();
    !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_occurrence() {
        let hits = find_all("abc abc abc", "abc", true, false);
        assert_eq!(hits, vec![0..3, 4..7, 8..11]);
    }

    #[test]
    fn case_insensitive_by_default_style() {
        assert_eq!(find_all("Foo foo FOO", "foo", false, false).len(), 3);
        assert_eq!(find_all("Foo foo FOO", "foo", true, false).len(), 1);
    }

    #[test]
    fn whole_word_skips_embedded_hits() {
        assert_eq!(
            find_all("cat concatenate cat", "cat", true, true),
            vec![0..3, 16..19]
        );
    }

    #[test]
    fn empty_query_matches_nothing() {
        assert!(find_all("anything", "", true, false).is_empty());
    }

    #[test]
    fn unicode_offsets_stay_on_char_boundaries() {
        let hay = "中文 abc 中文";
        let hits = find_all(hay, "中文", true, false);
        assert_eq!(hits.len(), 2);
        for range in hits {
            assert!(hay.is_char_boundary(range.start));
            assert!(hay.is_char_boundary(range.end));
        }
    }

    #[test]
    fn step_wraps_in_both_directions() {
        let mut state = SearchState::default();
        state.open = true;
        state.query = "a".into();
        state.refresh("a a a");
        assert_eq!(state.current, 0);
        state.step(true);
        assert_eq!(state.current, 1);
        state.step(false);
        state.step(false);
        assert_eq!(state.current, 2);
        assert_eq!(state.status, "3 / 3");
    }

    #[test]
    fn replace_current_rewrites_one_hit() {
        let mut state = SearchState::default();
        state.query = "cat".into();
        state.replacement = "dog".into();
        state.refresh("cat and cat");
        let out = state.replace_current("cat and cat").unwrap();
        assert_eq!(out, "dog and cat");
        assert_eq!(state.matches.len(), 1);
    }

    #[test]
    fn replace_all_counts_and_rewrites() {
        let mut state = SearchState::default();
        state.query = "x".into();
        state.replacement = "yy".into();
        state.refresh("x-x-x");
        let (out, count) = state.replace_all("x-x-x").unwrap();
        assert_eq!(out, "yy-yy-yy");
        assert_eq!(count, 3);
        assert!(state.matches.is_empty());
    }

    #[test]
    fn status_reports_no_match() {
        let mut state = SearchState::default();
        state.query = "zzz".into();
        state.refresh("abc");
        assert_eq!(state.status, "无匹配");
        assert!(state.current_range().is_none());
    }
}
