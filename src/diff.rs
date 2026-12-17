//! 纯文本行差异引擎。这里不接触 GPUI 或文件系统，便于做边界测试和后台计算。
//!
//! 目标不是生成可应用的补丁，而是稳定、可读地核对两份文本：
//! - 保留重复行的顺序，最小编辑脚本优先；
//! - 对很大的“完全不同”区域及时降级为粗粒度替换，绝不无限展开 O(ND) 搜索；
//! - 相同行、删除/插入配对、块与增删行统计都有确定语义。

use std::collections::HashMap;
use std::ops::Range;

pub const MAX_COMPARE_LINES: usize = 200_000;
const LCS_CELL_LIMIT: usize = 1_000_000;
const ANCHOR_WORK_LIMIT: usize = 24_000_000;
const MAX_RECURSION: usize = 64;
const MYERS_LINE_LIMIT: usize = 24_000;
const MYERS_D_LIMIT: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Equal,
    Delete,
    Insert,
    Replace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffRow {
    pub kind: RowKind,
    /// 0 基行号，指向 A 文本。
    pub a: Option<u32>,
    /// 0 基行号，指向 B 文本。
    pub b: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct DiffResult {
    pub a_lines: Vec<String>,
    pub b_lines: Vec<String>,
    /// 已经对齐的展示行。并排视图一行对应这里的一项；统一视图把 Replace 拆成删/增两行。
    pub rows: Vec<DiffRow>,
    /// 每个差异块的起始展示行，供“上一处/下一处”定位。
    pub hunk_starts: Vec<usize>,
    /// 右侧新增或改写的行数（改写的行也计入新增）。
    pub insertions: usize,
    /// 左侧删除或被改写的行数。
    pub deletions: usize,
    pub equal_lines: usize,
    /// 连续非相同区域算一个块；相邻的纯删除与纯插入合并在同一块。
    pub changed_blocks: usize,
    /// 只差文件末尾有没有换行符。它不属于某个行差异块，但必须明确提示。
    pub trailing_newline_diff: bool,
    pub coarse_regions: usize,
}

impl DiffResult {
    pub fn is_identical(&self) -> bool {
        self.changed_blocks == 0 && !self.trailing_newline_diff
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RawOp {
    Equal(u32, u32),
    Delete(u32),
    Insert(u32),
}

struct DiffCtx {
    budget: usize,
    coarse_regions: usize,
}

impl DiffCtx {
    fn spend(&mut self, amount: usize) -> bool {
        if amount > self.budget {
            self.budget = 0;
            false
        } else {
            self.budget -= amount;
            true
        }
    }
}

/// 把已经统一成 `\n` 的字符串拆成逻辑行，并记录末尾换行是否存在。
/// 空文本是 0 行；`"\n"` 是一行空文本且带末尾换行。
pub fn split_lines(text: &str) -> (Vec<String>, bool) {
    if text.is_empty() {
        return (Vec::new(), false);
    }
    let final_newline = text.ends_with('\n');
    let body = if final_newline {
        &text[..text.len() - 1]
    } else {
        text
    };
    (body.split('\n').map(str::to_owned).collect(), final_newline)
}

pub fn compare(a: &str, b: &str) -> DiffResult {
    let (a_lines, a_final) = split_lines(a);
    let (b_lines, b_final) = split_lines(b);
    let trailing_newline_diff = a_final != b_final;

    if a_lines == b_lines {
        let rows = (0..a_lines.len())
            .map(|i| DiffRow {
                kind: RowKind::Equal,
                a: Some(i as u32),
                b: Some(i as u32),
            })
            .collect::<Vec<_>>();
        return DiffResult {
            equal_lines: rows.len(),
            a_lines,
            b_lines,
            rows,
            hunk_starts: Vec::new(),
            insertions: 0,
            deletions: 0,
            changed_blocks: 0,
            trailing_newline_diff,
            coarse_regions: 0,
        };
    }

    // 共用一张字符串驻留表：逐行比较 u32，避免反复扫描大行内容。
    let mut table: HashMap<&str, u32> = HashMap::with_capacity(a_lines.len() + b_lines.len());
    let mut a_ids = Vec::with_capacity(a_lines.len());
    for line in &a_lines {
        let next_id = table.len() as u32;
        a_ids.push(*table.entry(line.as_str()).or_insert(next_id));
    }
    let mut b_ids = Vec::with_capacity(b_lines.len());
    for line in &b_lines {
        let next_id = table.len() as u32;
        b_ids.push(*table.entry(line.as_str()).or_insert(next_id));
    }

    let mut raw = Vec::with_capacity(a_ids.len() + b_ids.len());
    let mut ctx = DiffCtx {
        budget: ANCHOR_WORK_LIMIT,
        coarse_regions: 0,
    };
    diff_range(&a_ids, 0, &b_ids, 0, 0, &mut raw, &mut ctx);

    let mut rows = Vec::with_capacity(raw.len());
    let mut hunk_starts = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        if let RawOp::Equal(a, b) = raw[i] {
            rows.push(DiffRow {
                kind: RowKind::Equal,
                a: Some(a),
                b: Some(b),
            });
            i += 1;
            continue;
        }
        let starts_at = rows.len();
        let mut deletes = Vec::new();
        let mut inserts = Vec::new();
        while i < raw.len() {
            match raw[i] {
                RawOp::Equal(_, _) => break,
                RawOp::Delete(a) => deletes.push(a),
                RawOp::Insert(b) => inserts.push(b),
            }
            i += 1;
        }
        if !deletes.is_empty() || !inserts.is_empty() {
            hunk_starts.push(starts_at);
        }
        let paired = deletes.len().min(inserts.len());
        for k in 0..paired {
            rows.push(DiffRow {
                kind: RowKind::Replace,
                a: Some(deletes[k]),
                b: Some(inserts[k]),
            });
        }
        for &a in &deletes[paired..] {
            rows.push(DiffRow {
                kind: RowKind::Delete,
                a: Some(a),
                b: None,
            });
        }
        for &b in &inserts[paired..] {
            rows.push(DiffRow {
                kind: RowKind::Insert,
                a: None,
                b: Some(b),
            });
        }
    }

    let insertions = rows
        .iter()
        .filter(|row| row.b.is_some() && row.kind != RowKind::Equal)
        .count();
    let deletions = rows
        .iter()
        .filter(|row| row.a.is_some() && row.kind != RowKind::Equal)
        .count();
    let equal_lines = rows.iter().filter(|row| row.kind == RowKind::Equal).count();

    DiffResult {
        a_lines,
        b_lines,
        rows,
        changed_blocks: hunk_starts.len(),
        hunk_starts,
        insertions,
        deletions,
        equal_lines,
        trailing_newline_diff,
        coarse_regions: ctx.coarse_regions,
    }
}

fn emit_coarse(
    a: &[u32],
    a_off: usize,
    b: &[u32],
    b_off: usize,
    out: &mut Vec<RawOp>,
    ctx: &mut DiffCtx,
) {
    if a.is_empty() && b.is_empty() {
        return;
    }
    ctx.coarse_regions += 1;
    out.extend((0..a.len()).map(|i| RawOp::Delete((a_off + i) as u32)));
    out.extend((0..b.len()).map(|j| RawOp::Insert((b_off + j) as u32)));
}

fn diff_range(
    a: &[u32],
    a_off: usize,
    b: &[u32],
    b_off: usize,
    depth: usize,
    out: &mut Vec<RawOp>,
    ctx: &mut DiffCtx,
) {
    if a.is_empty() && b.is_empty() {
        return;
    }
    if a.is_empty() {
        out.extend((0..b.len()).map(|j| RawOp::Insert((b_off + j) as u32)));
        return;
    }
    if b.is_empty() {
        out.extend((0..a.len()).map(|i| RawOp::Delete((a_off + i) as u32)));
        return;
    }
    if depth > MAX_RECURSION || !ctx.spend(a.len() + b.len()) {
        emit_coarse(a, a_off, b, b_off, out, ctx);
        return;
    }

    let mut prefix = 0;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        out.push(RawOp::Equal(
            (a_off + prefix) as u32,
            (b_off + prefix) as u32,
        ));
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < a.len().saturating_sub(prefix)
        && suffix < b.len().saturating_sub(prefix)
        && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let am = &a[prefix..a.len() - suffix];
    let bm = &b[prefix..b.len() - suffix];
    let ao = a_off + prefix;
    let bo = b_off + prefix;

    if am.is_empty() {
        out.extend((0..bm.len()).map(|j| RawOp::Insert((bo + j) as u32)));
    } else if bm.is_empty() {
        out.extend((0..am.len()).map(|i| RawOp::Delete((ao + i) as u32)));
    } else if am.len().saturating_mul(bm.len()) <= LCS_CELL_LIMIT {
        lcs_small(am, ao, bm, bo, out);
    } else if !ctx.spend(am.len() + bm.len()) {
        emit_coarse(am, ao, bm, bo, out, ctx);
    } else {
        let anchors = unique_anchors(am, bm);
        if anchors.is_empty() {
            // 大量重复行或两段交错排列时没有唯一锚点。若总行数适中，用有界 Myers
            // 搜索小编辑距离（例如把开头一行移到末尾）；超过上限立刻降级，内存有硬顶。
            let mut candidate = Vec::new();
            if am.len() + bm.len() <= MYERS_LINE_LIMIT
                && myers_bounded(am, ao, bm, bo, MYERS_D_LIMIT, &mut candidate)
            {
                out.extend(candidate);
            } else {
                emit_coarse(am, ao, bm, bo, out, ctx);
            }
        } else {
            // 选中间锚点，使两侧规模尽量均衡；锚点本身一定相同。
            let (ai, bj) = anchors[anchors.len() / 2];
            diff_range(&am[..ai], ao, &bm[..bj], bo, depth + 1, out, ctx);
            out.push(RawOp::Equal((ao + ai) as u32, (bo + bj) as u32));
            diff_range(
                &am[ai + 1..],
                ao + ai + 1,
                &bm[bj + 1..],
                bo + bj + 1,
                depth + 1,
                out,
                ctx,
            );
        }
    }

    for s in (0..suffix).rev() {
        out.push(RawOp::Equal(
            (a_off + a.len() - 1 - s) as u32,
            (b_off + b.len() - 1 - s) as u32,
        ));
    }
}

/// 有界 Myers 搜索，返回 `Some` 时把最短编辑脚本按 A/B 顺序写进 `out`。
/// `trace` 最多保存 `MYERS_D_LIMIT + 1` 个前沿快照，因此不会随文件行数平方增长。
fn myers_bounded(
    a: &[u32],
    a_off: usize,
    b: &[u32],
    b_off: usize,
    d_limit: usize,
    out: &mut Vec<RawOp>,
) -> bool {
    let n = a.len() as isize;
    let m = b.len() as isize;
    let max_d = d_limit.min((n + m) as usize);
    let offset = max_d as isize + 1;
    let size = 2 * max_d + 3;
    let mut v = vec![0isize; size];
    let mut trace: Vec<Vec<isize>> = Vec::with_capacity(max_d + 1);
    let mut final_d = None;
    'search: for d in 0..=max_d {
        trace.push(v.clone());
        let d = d as isize;
        let mut k = -d;
        while k <= d {
            let idx = (offset + k) as usize;
            let mut x = if k == -d || (k != d && v[idx - 1] < v[idx + 1]) {
                v[idx + 1]
            } else {
                v[idx - 1] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[idx] = x;
            if x >= n && y >= m {
                final_d = Some(d as usize);
                break 'search;
            }
            k += 2;
        }
    }
    let Some(final_d) = final_d else {
        return false;
    };

    let mut rev = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (1..=final_d).rev() {
        let prev = &trace[d];
        let d = d as isize;
        let k = x - y;
        let prev_k = if k == -d
            || (k != d && prev[(offset + k - 1) as usize] < prev[(offset + k + 1) as usize])
        {
            k + 1
        } else {
            k - 1
        };
        let prev_x = prev[(offset + prev_k) as usize];
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            rev.push(RawOp::Equal(
                (a_off + x as usize) as u32,
                (b_off + y as usize) as u32,
            ));
        }
        if x == prev_x {
            y -= 1;
            rev.push(RawOp::Insert((b_off + y as usize) as u32));
        } else {
            x -= 1;
            rev.push(RawOp::Delete((a_off + x as usize) as u32));
        }
    }
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        rev.push(RawOp::Equal(
            (a_off + x as usize) as u32,
            (b_off + y as usize) as u32,
        ));
    }
    while x > 0 {
        x -= 1;
        rev.push(RawOp::Delete((a_off + x as usize) as u32));
    }
    while y > 0 {
        y -= 1;
        rev.push(RawOp::Insert((b_off + y as usize) as u32));
    }
    out.extend(rev.into_iter().rev());
    true
}

/// 小段中间区域用经典 LCS DP，保证最短编辑脚本；单元测试会随机对拍。
fn lcs_small(a: &[u32], a_off: usize, b: &[u32], b_off: usize, out: &mut Vec<RawOp>) {
    let (n, m) = (a.len(), b.len());
    let stride = m + 1;
    let mut dp = vec![0u32; (n + 1) * stride];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i * stride + j] = if a[i] == b[j] {
                dp[(i + 1) * stride + j + 1] + 1
            } else {
                dp[(i + 1) * stride + j].max(dp[i * stride + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            out.push(RawOp::Equal((a_off + i) as u32, (b_off + j) as u32));
            i += 1;
            j += 1;
        } else if dp[(i + 1) * stride + j] >= dp[i * stride + j + 1] {
            out.push(RawOp::Delete((a_off + i) as u32));
            i += 1;
        } else {
            out.push(RawOp::Insert((b_off + j) as u32));
            j += 1;
        }
    }
    while i < n {
        out.push(RawOp::Delete((a_off + i) as u32));
        i += 1;
    }
    while j < m {
        out.push(RawOp::Insert((b_off + j) as u32));
        j += 1;
    }
}

/// Patience 风格的唯一行锚点；返回按两侧位置递增的最长递增子序列。
fn unique_anchors(a: &[u32], b: &[u32]) -> Vec<(usize, usize)> {
    let mut counts_a: HashMap<u32, (u32, usize)> = HashMap::with_capacity(a.len());
    for (i, &id) in a.iter().enumerate() {
        let entry = counts_a.entry(id).or_insert((0, i));
        entry.0 = entry.0.saturating_add(1);
        entry.1 = i;
    }
    let mut counts_b: HashMap<u32, (u32, usize)> = HashMap::with_capacity(b.len());
    for (j, &id) in b.iter().enumerate() {
        let entry = counts_b.entry(id).or_insert((0, j));
        entry.0 = entry.0.saturating_add(1);
        entry.1 = j;
    }
    let mut candidates: Vec<(usize, usize)> = Vec::new();
    for (i, &id) in a.iter().enumerate() {
        if let (Some(&(1, ai)), Some(&(1, bj))) = (counts_a.get(&id), counts_b.get(&id)) {
            if ai == i {
                candidates.push((i, bj));
            }
        }
    }
    if candidates.is_empty() {
        return candidates;
    }

    // tails[k] = 长度 k+1 的递增序列里，最小结尾 b 位置对应的 candidates 下标。
    let mut tails: Vec<usize> = Vec::new();
    let mut parent: Vec<Option<usize>> = vec![None; candidates.len()];
    for (idx, &(_, bj)) in candidates.iter().enumerate() {
        let pos = tails.partition_point(|&tail| candidates[tail].1 < bj);
        if pos > 0 {
            parent[idx] = Some(tails[pos - 1]);
        }
        if pos == tails.len() {
            tails.push(idx);
        } else {
            tails[pos] = idx;
        }
    }
    let mut anchors = Vec::with_capacity(tails.len());
    let mut at = tails.last().copied();
    while let Some(idx) = at {
        anchors.push(candidates[idx]);
        at = parent[idx];
    }
    anchors.reverse();
    anchors
}

/// 为配对改写的两行找共同前缀/后缀，返回需要着色的字节范围（始终在 UTF-8 字符边界）。
pub fn inline_changes(a: &str, b: &str) -> (Range<usize>, Range<usize>) {
    if a == b {
        return (a.len()..a.len(), b.len()..b.len());
    }
    let mut prefix = 0usize;
    let mut ac = a[prefix..].chars();
    let mut bc = b[prefix..].chars();
    loop {
        match (ac.next(), bc.next()) {
            (Some(x), Some(y)) if x == y => prefix += x.len_utf8(),
            _ => break,
        }
    }
    let a_tail = &a[prefix..];
    let b_tail = &b[prefix..];
    let mut a_rev = a_tail.chars().rev();
    let mut b_rev = b_tail.chars().rev();
    let mut suffix = 0usize;
    loop {
        match (a_rev.next(), b_rev.next()) {
            (Some(x), Some(y)) if x == y => suffix += x.len_utf8(),
            _ => break,
        }
    }
    let a_end = a.len() - suffix;
    let b_end = b.len() - suffix;
    (prefix..a_end, prefix..b_end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn validate(result: &DiffResult, a: &[String], b: &[String]) {
        let (mut ia, mut ib) = (0usize, 0usize);
        let mut expected_hunks = 0usize;
        let mut in_hunk = false;
        let mut adds = 0usize;
        let mut dels = 0usize;
        for (index, row) in result.rows.iter().enumerate() {
            match row.kind {
                RowKind::Equal => {
                    assert!(!in_hunk || !result.hunk_starts.contains(&index));
                    in_hunk = false;
                    assert_eq!(row.a, Some(ia as u32));
                    assert_eq!(row.b, Some(ib as u32));
                    assert_eq!(&a[ia], &b[ib]);
                    ia += 1;
                    ib += 1;
                }
                RowKind::Delete => {
                    if !in_hunk {
                        expected_hunks += 1;
                        in_hunk = true;
                    }
                    assert_eq!(row.a, Some(ia as u32));
                    assert!(row.b.is_none());
                    ia += 1;
                    dels += 1;
                }
                RowKind::Insert => {
                    if !in_hunk {
                        expected_hunks += 1;
                        in_hunk = true;
                    }
                    assert!(row.a.is_none());
                    assert_eq!(row.b, Some(ib as u32));
                    ib += 1;
                    adds += 1;
                }
                RowKind::Replace => {
                    if !in_hunk {
                        expected_hunks += 1;
                        in_hunk = true;
                    }
                    assert_eq!(row.a, Some(ia as u32));
                    assert_eq!(row.b, Some(ib as u32));
                    assert_ne!(&a[ia], &b[ib], "相同行应配对为 Equal");
                    ia += 1;
                    ib += 1;
                    adds += 1;
                    dels += 1;
                }
            }
        }
        assert_eq!(ia, a.len(), "A 行没有完整、按序消费");
        assert_eq!(ib, b.len(), "B 行没有完整、按序消费");
        assert_eq!(result.hunk_starts.len(), expected_hunks);
        assert_eq!(result.changed_blocks, expected_hunks);
        assert_eq!(result.insertions, adds);
        assert_eq!(result.deletions, dels);
        assert_eq!(
            result.equal_lines,
            result
                .rows
                .iter()
                .filter(|r| r.kind == RowKind::Equal)
                .count()
        );
        // 每个块起始必须指向一个非 Equal 行。
        for &start in &result.hunk_starts {
            assert_ne!(result.rows[start].kind, RowKind::Equal);
            if start > 0 {
                assert_eq!(result.rows[start - 1].kind, RowKind::Equal);
            }
        }
    }

    #[test]
    fn identical_and_empty_texts() {
        for text in ["", "one line", "a\nb\n", "\n"] {
            let r = compare(text, text);
            assert!(r.is_identical());
            assert_eq!(r.insertions, 0);
            assert_eq!(r.deletions, 0);
            assert!(r.hunk_starts.is_empty());
            let (lines, _) = split_lines(text);
            validate(&r, &lines, &lines);
        }
        let (lines, final_nl) = split_lines("\n");
        assert_eq!(lines, vec![String::new()]);
        assert!(final_nl);
        assert_eq!(split_lines(""), (vec![], false));
    }

    #[test]
    fn adjacent_insert_and_delete_are_one_block() {
        let r = compare("a\nb\nc\n", "a\nx\ny\nc\n");
        assert_eq!(r.changed_blocks, 1);
        assert_eq!(r.insertions, 2);
        assert_eq!(r.deletions, 1);
        assert_eq!(
            r.rows.iter().filter(|r| r.kind == RowKind::Replace).count(),
            1
        );
        assert_eq!(
            r.rows.iter().filter(|r| r.kind == RowKind::Insert).count(),
            1
        );
        assert_eq!(r.hunk_starts, vec![1]);
        validate(&r, &r.a_lines, &r.b_lines);
    }

    #[test]
    fn separate_edit_blocks_and_counts() {
        let r = compare(
            "alpha\nbeta\ngamma\ndelta\n",
            "alpha\nbeta changed\ngamma\nepsilon\ndelta\n",
        );
        assert_eq!(r.changed_blocks, 2);
        assert_eq!(r.insertions, 2);
        assert_eq!(r.deletions, 1);
        assert_eq!(r.equal_lines, 3);
        assert_eq!(r.hunk_starts, vec![1, 3]);
        validate(&r, &r.a_lines, &r.b_lines);
    }

    #[test]
    fn only_trailing_newline_is_not_identical() {
        let r = compare("a\nb\n", "a\nb");
        assert!(!r.is_identical());
        assert_eq!(r.insertions, 0);
        assert_eq!(r.deletions, 0);
        assert_eq!(r.changed_blocks, 0);
        assert!(r.trailing_newline_diff);
        validate(&r, &r.a_lines, &r.b_lines);
        assert!(!compare("a\n", "a\n").trailing_newline_diff);
    }

    #[test]
    fn pure_deletions_and_insertions() {
        let deleted = compare("a\nb\nc\nd\n", "a\nd\n");
        assert_eq!(deleted.changed_blocks, 1);
        assert_eq!(deleted.deletions, 2);
        assert_eq!(deleted.insertions, 0);
        validate(&deleted, &deleted.a_lines, &deleted.b_lines);
        let inserted = compare("a\nd\n", "x\na\ny\nz\nd\n");
        assert_eq!(inserted.insertions, 3);
        assert_eq!(inserted.deletions, 0);
        validate(&inserted, &inserted.a_lines, &inserted.b_lines);
    }

    #[test]
    fn repeated_lines_keep_duplicates_aligned() {
        let a = "x\nx\nleft\nx\nx\nleft\nx\n";
        let b = "x\nx\nright\nx\nx\nright\nx\n";
        let r = compare(a, b);
        validate(&r, &r.a_lines, &r.b_lines);
        let changed = r.rows.iter().filter(|r| r.kind != RowKind::Equal).count();
        assert_eq!(changed, 2);
        assert_eq!(r.changed_blocks, 2);
    }

    #[test]
    fn unicode_inline_ranges_are_char_boundaries() {
        let (a, b) = inline_changes("你好世界", "你好，世界");
        assert_eq!(&"你好世界"[a.clone()], "");
        assert_eq!(&"你好，世界"[b.clone()], "，");
        let (a, b) = inline_changes("café", "caffè");
        assert_eq!(&"café"[a.clone()], "é");
        assert_eq!(&"caffè"[b.clone()], "fè");
        for (a, b) in [
            inline_changes(
                "alpha {}".repeat(100).as_str(),
                "alpha {}".repeat(101).as_str(),
            ),
            inline_changes("😀旧😀中间不同😀尾", "😀新😀一样的小尾巴"),
            inline_changes("", "abc"),
            inline_changes("abc", ""),
        ] {
            assert!(a.start <= a.end);
            assert!(b.start <= b.end);
        }
        let (ra, rb) = inline_changes("😀旧😀中间不同😀尾", "😀新😀一样的小尾巴");
        let left = "😀旧😀中间不同😀尾";
        let right = "😀新😀一样的小尾巴";
        assert!(left.is_char_boundary(ra.start) && left.is_char_boundary(ra.end));
        assert!(right.is_char_boundary(rb.start) && right.is_char_boundary(rb.end));
    }

    #[test]
    fn fallback_on_large_disjoint_input() {
        let a = (0..1200)
            .map(|i| format!("old line {i}\n"))
            .collect::<String>();
        let b = (0..1200)
            .map(|i| format!("new line {i}\n"))
            .collect::<String>();
        let r = compare(&a, &b);
        assert_eq!(r.changed_blocks, 1);
        assert_eq!(r.insertions, 1200);
        assert_eq!(r.deletions, 1200);
        assert!(r.coarse_regions >= 1);
        validate(&r, &r.a_lines, &r.b_lines);
    }

    #[test]
    fn repeated_crossed_lines_avoid_quadratic_dp() {
        let a = "aa\nbb\n".repeat(800);
        let b = "bb\naa\n".repeat(800);
        let r = compare(&a, &b);
        validate(&r, &r.a_lines, &r.b_lines);
        assert!(r.equal_lines >= 1598, "应保留绝大多数相同行");
    }

    #[test]
    fn common_prefix_and_suffix_large_input() {
        let middle_a = (0..700).map(|i| format!("A{i}\n")).collect::<String>();
        let middle_b = (0..700).map(|i| format!("B{i}\n")).collect::<String>();
        let prefix = (0..50_000)
            .map(|i| format!("same prefix {i}\n"))
            .collect::<String>();
        let suffix = (0..50_000)
            .map(|i| format!("same suffix {i}\n"))
            .collect::<String>();
        let r = compare(
            &format!("{prefix}{middle_a}{suffix}"),
            &format!("{prefix}{middle_b}{suffix}"),
        );
        assert_eq!(r.equal_lines, 100_000);
        assert_eq!(r.insertions, 700);
        assert_eq!(r.deletions, 700);
        assert_eq!(r.changed_blocks, 1);
        validate(&r, &r.a_lines, &r.b_lines);
    }

    #[test]
    fn random_generated_edits_preserve_all_lines_in_order() {
        let mut seed = 0x5eed_cafe_u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        for case in 0..120 {
            // 小字母表故意制造重复行；不同长度/编辑距离覆盖纯增删与改写。
            let alphabet = 2 + case % 5;
            let n = next() % 32;
            let mut a = (0..n)
                .map(|_| format!("{}", next() % alphabet))
                .collect::<Vec<_>>();
            let mut b = Vec::new();
            let mut i = 0;
            while i < a.len() {
                match next() % 8 {
                    0 => {
                        i += 1;
                    } // 删除
                    1..=2 => {
                        b.push(format!("{}", next() % alphabet));
                        b.push(format!("n{}", next() % 3)); // 复制/新行
                        i += 1;
                    }
                    3 => {
                        b.push(format!("r{}", next() % 4));
                        i += 1;
                    } // 改写
                    _ => {
                        b.push(a[i].clone());
                        i += 1;
                    }
                }
            }
            for _ in 0..(next() % 4) {
                b.insert(next() % (b.len() + 1), format!("i{}", next() % 5));
            }
            if next() % 3 == 0 {
                a.truncate(next() % (a.len() + 1));
            }
            let at = a.join("\n");
            let bt = b.join("\n");
            let r = compare(&at, &bt);
            validate(&r, &a, &b);
            // 小输入的 DP 分支应得到最短插入删除量：增删总和 = n + m - 2*LCS。
            if n * b.len() <= LCS_CELL_LIMIT {
                let mut prev = vec![0usize; b.len() + 1];
                for x in &a {
                    let mut cur = vec![0usize; b.len() + 1];
                    for (j, y) in b.iter().enumerate() {
                        cur[j + 1] = if x == y {
                            prev[j] + 1
                        } else {
                            cur[j].max(prev[j + 1])
                        };
                    }
                    prev = cur;
                }
                let lcs = prev[b.len()];
                assert_eq!(
                    r.insertions + r.deletions,
                    a.len() + b.len() - 2 * lcs,
                    "case {case}"
                );
            }
        }
    }
}
