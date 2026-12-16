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
    /// 匹配数被 `MAX_MATCHES` 截断时为 true，状态栏据此提示「还有更多」。
    pub truncated: bool,
}

impl SearchState {
    pub fn close(&mut self) {
        self.open = false;
        self.matches.clear();
        self.current = 0;
        self.status.clear();
        self.truncated = false;
    }

    pub fn set_query(&mut self, query: String, hay: &str) {
        self.query = query;
        self.refresh(hay);
    }

    /// 重新计算匹配。查询为空时清空状态，不报错。
    pub fn refresh(&mut self, hay: &str) {
        let (matches, more) = find_all_with_truncation(
            hay,
            &self.query,
            self.case_sensitive,
            self.whole_word,
        );
        self.matches = matches;
        self.truncated = more;
        if self.matches.is_empty() {
            self.current = 0;
            self.status = if self.query.is_empty() {
                String::new()
            } else {
                "无匹配".to_string()
            };
        } else {
            self.current = self.current.min(self.matches.len() - 1);
            self.status = self.status_text();
        }
    }

    fn status_text(&self) -> String {
        let base = format!("{} / {}", self.current + 1, self.matches.len());
        if self.truncated {
            format!("{base}+")
        } else {
            base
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
        self.status = self.status_text();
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

    /// 全部替换；匹配被安全上限截断时返回 `Err(已显示数量)`，此时原文不变。
    pub fn replace_all(&mut self, hay: &str) -> Result<Option<(String, usize)>, usize> {
        if self.matches.is_empty() {
            return Ok(None);
        }
        if self.truncated {
            return Err(self.matches.len());
        }
        let (out, count) = self.rewrite_matches(hay, &self.matches);
        self.refresh(&out);
        Ok(Some((out, count)))
    }

    /// 用户明确确认后扫描全部匹配（不受预览上限影响），一次完成替换。
    pub fn replace_all_confirmed(&mut self, hay: &str) -> Option<(String, usize)> {
        let all = find_all_complete(hay, &self.query, self.case_sensitive, self.whole_word);
        if all.is_empty() {
            return None;
        }
        let (out, count) = self.rewrite_matches(hay, &all);
        self.refresh(&out);
        Some((out, count))
    }

    fn rewrite_matches(&self, hay: &str, ranges: &[Range<usize>]) -> (String, usize) {
        let mut out = String::with_capacity(hay.len());
        if self.replacement.len() > self.query.len() {
            let extra = (self.replacement.len() - self.query.len()).saturating_mul(ranges.len());
            out.reserve(extra);
        }
        let mut cursor = 0;
        let mut count = 0;
        for range in ranges {
            // `find_all` 已保证区间不重叠；这里再挡一次，避免任何来源的
            // 逆序区间让 `hay[cursor..range.start]` 直接 panic。
            if range.start < cursor || range.end > hay.len() {
                continue;
            }
            out.push_str(&hay[cursor..range.start]);
            out.push_str(&self.replacement);
            cursor = range.end;
            count += 1;
        }
        out.push_str(&hay[cursor..]);
        (out, count)
    }
}

/// 在 `hay` 中找出 `needle` 的所有出现位置（字节区间）。
///
/// 大小写不敏感仅对 ASCII 生效——与编辑器自身的搜索行为一致，也避免
/// `to_lowercase()` 改变字节长度导致区间错位。
///
/// 返回的区间**互不重叠**：命中一次后从该次匹配的末尾继续扫描，
/// 因此 `"aaa"` 搜 `"aa"` 只得到 `0..2` 一个结果（旧实现会给出
/// `0..2` 与 `1..3`，随后 `replace_all` 拼接待会 panic）。
#[allow(dead_code)]
pub fn find_all(
    hay: &str,
    needle: &str,
    case_sensitive: bool,
    whole_word: bool,
) -> Vec<Range<usize>> {
    find_all_with_truncation(hay, needle, case_sensitive, whole_word).0
}

/// 与 [`find_all`] 相同，同时返回是否存在第 `MAX_MATCHES + 1` 个命中。
fn find_all_with_truncation(
    hay: &str,
    needle: &str,
    case_sensitive: bool,
    whole_word: bool,
) -> (Vec<Range<usize>>, bool) {
    let mut out = Vec::new();
    let mut truncated = false;
    if needle.is_empty() || hay.is_empty() || needle.len() > hay.len() {
        return (out, false);
    }
    let mut resume_at = 0;
    for (offset, _) in hay.char_indices() {
        if offset < resume_at {
            continue;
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
        if out.len() >= MAX_MATCHES {
            truncated = true;
            break;
        }
        out.push(offset..end);
        resume_at = end;
    }
    (out, truncated)
}

fn find_all_complete(
    hay: &str,
    needle: &str,
    case_sensitive: bool,
    whole_word: bool,
) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    if needle.is_empty() || hay.is_empty() || needle.len() > hay.len() {
        return out;
    }
    let mut resume_at = 0;
    for (offset, _) in hay.char_indices() {
        if offset < resume_at {
            continue;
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
        if hit && (!whole_word || is_word_boundary(hay, offset, end)) {
            out.push(offset..end);
            resume_at = end;
        }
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
        let (out, count) = state.replace_all("x-x-x").unwrap().unwrap();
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

    /// 回归：重叠匹配曾让 `replace_all` 在 `hay[cursor..range.start]` 上 panic
    /// （`byte range starts at 2 but ends at 1`）。
    #[test]
    fn overlapping_hits_do_not_overlap_and_replace_all_is_safe() {
        let hits = find_all("aaa", "aa", true, false);
        assert_eq!(hits, vec![0..2], "命中后必须从匹配末尾继续扫");
        for pair in hits.windows(2) {
            assert!(pair[0].end <= pair[1].start);
        }

        let mut state = SearchState::default();
        state.query = "aa".into();
        state.replacement = "b".into();
        state.refresh("aaa");
        let (out, count) = state.replace_all("aaa").unwrap().unwrap();
        assert_eq!(out, "ba");
        assert_eq!(count, 1);
    }

    /// 同一个字符被重叠命中时也不能 panic（`"abababa"` 搜 `"aba"`）。
    #[test]
    fn adjacent_overlap_under_cursor_stays_consistent() {
        let mut state = SearchState::default();
        state.query = "aba".into();
        state.replacement = "X".into();
        state.refresh("abababa");
        assert_eq!(state.matches, vec![0..3, 4..7]);
        let (out, count) = state.replace_all("abababa").unwrap().unwrap();
        assert_eq!(out, "XbX");
        assert_eq!(count, 2);
    }

    #[test]
    fn truncation_is_flagged_in_status() {
        let mut state = SearchState::default();
        state.query = "a".into();
        let hay = "a".repeat(MAX_MATCHES + 50);
        state.refresh(&hay);
        assert_eq!(state.matches.len(), MAX_MATCHES);
        assert!(state.truncated);
        assert!(state.status.ends_with('+'), "状态栏应提示还有更多：{}", state.status);
    }
}

#[cfg(test)]
mod replacement_guard_tests {
    use super::*;

    #[test]
    fn exact_limit_is_not_marked_truncated() {
        let mut state = SearchState::default();
        state.query = "a".into();
        state.replacement = "b".into();
        let exact = "a".repeat(MAX_MATCHES);
        state.refresh(&exact);
        assert!(!state.truncated);
        let (out, count) = state.replace_all(&exact).unwrap().unwrap();
        assert_eq!(count, MAX_MATCHES);
        assert!(!out.contains('a'));
    }

    #[test]
    fn truncated_replace_is_blocked_and_confirmed_path_is_complete() {
        let hay = "a".repeat(MAX_MATCHES + 37);
        let mut state = SearchState::default();
        state.query = "a".into();
        state.replacement = "bb".into();
        state.refresh(&hay);
        assert!(state.truncated);
        assert_eq!(state.replace_all(&hay), Err(MAX_MATCHES));
        // 被拒绝的预览路径不能修改状态，也不能悄悄产出部分结果。
        assert_eq!(state.matches.len(), MAX_MATCHES);
        let (out, count) = state.replace_all_confirmed(&hay).unwrap();
        assert_eq!(count, MAX_MATCHES + 37);
        assert_eq!(out.len(), (MAX_MATCHES + 37) * 2);
        assert!(!out.contains('a'));
    }
}
