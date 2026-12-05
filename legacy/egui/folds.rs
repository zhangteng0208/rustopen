use crate::lang::Language;
use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoldKind {
    Braces,
    Indent,
    Heading,
    Section,
}

#[derive(Clone, Debug)]
pub struct FoldRegion {
    pub open_line: usize,
    pub close_line: usize,
    pub sig: u64,
    pub kind: FoldKind,
    pub level: usize,
}

#[derive(Default, Clone, Debug)]
pub struct FoldState {
    pub collapsed: BTreeSet<u64>,
    pub regions: Vec<FoldRegion>,
}

impl FoldState {
    pub fn recompute(&mut self, text: &str, lang: Language) {
        self.regions = compute(text, lang);
        let live: BTreeSet<u64> = self.regions.iter().map(|r| r.sig).collect();
        self.collapsed.retain(|s| live.contains(s));
    }

    pub fn toggle(&mut self, sig: u64) {
        if !self.collapsed.remove(&sig) {
            self.collapsed.insert(sig);
        }
    }

    pub fn is_collapsed(&self, sig: u64) -> bool {
        self.collapsed.contains(&sig)
    }

    pub fn collapse_all(&mut self) {
        for r in &self.regions {
            self.collapsed.insert(r.sig);
        }
    }

    pub fn expand_all(&mut self) {
        self.collapsed.clear();
    }

    pub fn region_on_line(&self, line: usize) -> Option<&FoldRegion> {
        self.regions.iter().find(|r| r.open_line == line)
    }

    pub fn collapsed_count(&self) -> usize {
        self.regions
            .iter()
            .filter(|r| self.collapsed.contains(&r.sig))
            .count()
    }
}

fn hash_sig(kind: FoldKind, text: &str, dup: usize) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{:?}", kind).hash(&mut h);
    text.trim_end().hash(&mut h);
    dup.hash(&mut h);
    h.finish()
}

fn assign_sigs(regions: &mut [FoldRegion], line_texts: &[&str]) {
    let mut seen: HashMap<u64, usize> = HashMap::new();
    for r in regions.iter_mut() {
        let base = {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            format!("{:?}", r.kind).hash(&mut h);
            line_texts
                .get(r.open_line)
                .copied()
                .unwrap_or("")
                .trim_end()
                .hash(&mut h);
            h.finish()
        };
        let dup = seen.entry(base).or_insert(0);
        r.sig = hash_sig(r.kind, line_texts.get(r.open_line).copied().unwrap_or(""), *dup);
        *dup += 1;
    }
}

pub fn line_starts(text: &str) -> Vec<usize> {
    let mut v = Vec::with_capacity(text.len() / 32 + 2);
    v.push(0usize);
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' && i + 1 < text.len() {
            v.push(i + 1);
        }
    }
    v
}

pub fn line_slice<'a>(text: &'a str, starts: &[usize], idx: usize) -> &'a str {
    let s = *starts.get(idx).unwrap_or(&text.len());
    let e = starts.get(idx + 1).copied().unwrap_or(text.len());
    if s <= e && e <= text.len() {
        &text[s..e]
    } else {
        ""
    }
}

pub fn compute(text: &str, lang: Language) -> Vec<FoldRegion> {
    let starts = line_starts(text);
    let mut line_texts: Vec<&str> = Vec::with_capacity(starts.len());
    for i in 0..starts.len() {
        line_texts.push(line_slice(text, &starts, i));
    }

    let mut regions: Vec<FoldRegion> = Vec::new();
    if text.is_empty() {
        return regions;
    }

    match lang {
        Language::Plain => {}
        Language::Markdown => heading_regions(&line_texts, &mut regions),
        Language::Python | Language::Yaml => indent_regions(&line_texts, &mut regions),
        Language::Ini | Language::Toml => {
            section_regions(&line_texts, &mut regions);
        }
        _ => brace_regions(text, lang, &mut regions),
    }

    regions.sort_by_key(|r| (r.open_line, r.close_line));
    assign_sigs(&mut regions, &line_texts);
    regions
}

fn brace_regions(text: &str, lang: Language, out: &mut Vec<FoldRegion>) {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut line = 0usize;
    let mut i = 0usize;
    let mut stack: Vec<usize> = Vec::new();
    let mut in_str: Option<u8> = None;
    let mut line_comment = false;
    let mut block_comment = false;

    while i < n {
        let b = bytes[i];
        if b == b'\n' {
            line += 1;
            line_comment = false;
            i += 1;
            continue;
        }
        if line_comment {
            i += 1;
            continue;
        }
        if block_comment {
            if b == b'*' && i + 1 < n && bytes[i + 1] == b'/' {
                block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if let Some(q) = in_str {
            if b == b'\\' && q != b'\'' {
                i += 2;
                continue;
            }
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                in_str = None;
            }
            i += 1;
            continue;
        }

        match b {
            b'"' => {
                in_str = Some(b'"');
                i += 1;
            }
            b'\'' => {
                let treat_as_char = if lang == Language::Rust {
                    let mut j = i + 1;
                    let mut found = false;
                    while j < n && j < i + 6 && bytes[j] != b'\n' {
                        if bytes[j] == b'\'' {
                            found = true;
                            break;
                        }
                        j += 1;
                    }
                    found
                } else {
                    true
                };
                if treat_as_char {
                    in_str = Some(b'\'');
                }
                i += 1;
            }
            b'/' if i + 1 < n && bytes[i + 1] == b'/' => {
                line_comment = true;
                i += 2;
            }
            b'/' if i + 1 < n && bytes[i + 1] == b'*' => {
                block_comment = true;
                i += 2;
            }
            b'{' => {
                stack.push(line);
                i += 1;
            }
            b'}' => {
                if let Some(open) = stack.pop() {
                    let close = line;
                    if close > open + 1 {
                        out.push(FoldRegion {
                            open_line: open,
                            close_line: close - 1,
                            sig: 0,
                            kind: FoldKind::Braces,
                            level: stack.len(),
                        });
                    }
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
}

fn indent_of(line: &str) -> usize {
    let mut n = 0;
    for c in line.chars() {
        match c {
            ' ' => n += 1,
            '\t' => n += 4,
            _ => break,
        }
    }
    n
}

fn indent_regions(line_texts: &[&str], out: &mut Vec<FoldRegion>) {
    let n = line_texts.len();
    let mut i = 0usize;
    while i < n {
        let line = line_texts[i].trim_end_matches(['\r', '\n']);
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        let ind = indent_of(line);
        let mut j = i + 1;
        let mut last = i;
        while j < n {
            let l = line_texts[j].trim_end_matches(['\r', '\n']);
            if l.trim().is_empty() {
                j += 1;
                continue;
            }
            if indent_of(l) > ind {
                last = j;
                j += 1;
            } else {
                break;
            }
        }
        if last > i {
            out.push(FoldRegion {
                open_line: i,
                close_line: last,
                sig: 0,
                kind: FoldKind::Indent,
                level: ind,
            });
            i += 1;
        } else {
            i += 1;
        }
    }
}

fn heading_regions(line_texts: &[&str], out: &mut Vec<FoldRegion>) {
    let n = line_texts.len();
    let mut in_fence = false;
    let mut headings: Vec<(usize, usize)> = Vec::new();
    for (i, raw) in line_texts.iter().enumerate() {
        let line = raw.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let hashes = trimmed.chars().take_while(|c| *c == '#').count();
        if hashes >= 1 && hashes <= 6 && trimmed.chars().nth(hashes) == Some(' ') {
            headings.push((i, hashes));
        }
    }
    for (idx, &(open, level)) in headings.iter().enumerate() {
        let mut close = n.saturating_sub(1);
        for &(next_line, next_level) in headings.iter().skip(idx + 1) {
            if next_level <= level {
                close = next_line.saturating_sub(1);
                break;
            }
        }
        if close > open {
            out.push(FoldRegion {
                open_line: open,
                close_line: close,
                sig: 0,
                kind: FoldKind::Heading,
                level,
            });
        }
    }
}

fn section_regions(line_texts: &[&str], out: &mut Vec<FoldRegion>) {
    let n = line_texts.len();
    let mut sections: Vec<usize> = Vec::new();
    for (i, raw) in line_texts.iter().enumerate() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') && !line.starts_with("[[" ) {
            sections.push(i);
        }
    }
    for (idx, &open) in sections.iter().enumerate() {
        let close = sections
            .get(idx + 1)
            .map(|s| s.saturating_sub(1))
            .unwrap_or(n.saturating_sub(1));
        if close > open {
            out.push(FoldRegion {
                open_line: open,
                close_line: close,
                sig: 0,
                kind: FoldKind::Section,
                level: 0,
            });
        }
    }
}

#[derive(Default, Clone, Debug)]
pub struct DocMap {
    /// (display_start, original_start) per visible line
    pub segs: Vec<(usize, usize)>,
    pub hidden: usize,
    pub disp_len: usize,
}

impl DocMap {
    pub fn to_orig(&self, display_offset: usize) -> usize {
        if self.segs.is_empty() {
            return 0;
        }
        match self.segs.binary_search_by_key(&display_offset, |s| s.0) {
            Ok(i) => self.segs[i].1,
            Err(0) => self.segs[0].1,
            Err(i) => {
                let (ds, os) = self.segs[i - 1];
                os + (display_offset.saturating_sub(ds))
            }
        }
    }

    /// Map a byte offset in the original document to one in the display text.
    pub fn to_disp(&self, orig_offset: usize) -> usize {
        if self.segs.is_empty() {
            return 0;
        }
        match self.segs.binary_search_by_key(&orig_offset, |s| s.1) {
            Ok(i) => self.segs[i].0,
            Err(0) => self.segs[0].0,
            Err(i) => {
                let (ds, os) = self.segs[i - 1];
                let limit = self.disp_len.saturating_sub(ds);
                ds + (orig_offset.saturating_sub(os)).min(limit)
            }
        }
    }

    pub fn disp_line_of(&self, display_offset: usize) -> usize {
        let mut found = 0usize;
        for (idx, (ds, _)) in self.segs.iter().enumerate() {
            if *ds <= display_offset {
                found = idx;
            } else {
                break;
            }
        }
        found
    }
}

/// Rebuild an edited display text into the original document text, putting the
/// hidden (collapsed) chunks back in place.
pub fn restore(orig: &str, map: &DocMap, disp_new: &str) -> String {
    if map.segs.is_empty() {
        return disp_new.to_string();
    }
    let ostarts = line_starts(orig);
    let mut visible = vec![false; ostarts.len()];
    for &(_, os) in &map.segs {
        if let Ok(i) = ostarts.binary_search(&os) {
            visible[i] = true;
        }
    }
    let dstarts = line_starts(disp_new);
    let disp_line = |i: usize| -> &str {
        let s = *dstarts.get(i).unwrap_or(&disp_new.len());
        let e = dstarts.get(i + 1).copied().unwrap_or(disp_new.len());
        if s <= e && e <= disp_new.len() {
            &disp_new[s..e]
        } else {
            ""
        }
    };

    let mut out = String::with_capacity(orig.len() + 16);
    let mut di = 0usize;
    for (i, &s) in ostarts.iter().enumerate() {
        let e = ostarts.get(i + 1).copied().unwrap_or(orig.len());
        if visible[i] {
            out.push_str(disp_line(di));
            di += 1;
        } else {
            out.push_str(&orig[s..e]);
        }
    }
    // Lines the user added beyond the visible ones go to the end.
    while di < dstarts.len() {
        out.push_str(disp_line(di));
        di += 1;
    }
    out
}

/// Build the text shown in the editor (with collapsed regions removed) plus a
/// mapping back to original byte offsets. Visible lines are copied verbatim, so
/// display-to-original mapping stays exact within every visible line.
pub fn build_display(
    text: &str,
    state: &FoldState,
    enabled: bool,
) -> (String, DocMap) {
    let starts = line_starts(text);
    let n_lines = starts.len();

    let mut hidden = vec![false; n_lines];
    let mut hidden_count = 0usize;
    if enabled {
        for region in &state.regions {
            if !state.collapsed.contains(&region.sig) {
                continue;
            }
            let from = region.open_line + 1;
            let to = region.close_line;
            if from > to {
                continue;
            }
            for l in from..=to.min(n_lines.saturating_sub(1)) {
                if !hidden[l] {
                    hidden[l] = true;
                    hidden_count += 1;
                }
            }
        }
    }

    let mut disp = String::with_capacity(text.len());
    let mut map = DocMap {
        segs: Vec::with_capacity(n_lines),
        hidden: hidden_count,
        disp_len: 0,
    };

    for i in 0..n_lines {
        if hidden[i] {
            continue;
        }
        let s = starts[i];
        let e = starts.get(i + 1).copied().unwrap_or(text.len());
        map.segs.push((disp.len(), s));
        disp.push_str(&text[s..e]);
    }
    map.disp_len = disp.len();

    (disp, map)
}

pub fn display_line_count(map: &DocMap) -> usize {
    map.segs.len()
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Language;

    const SRC: &str = "fn main() {\n    let a = 1;\n    println!(\"{a}\");\n}\n";

    fn regions(text: &str, lang: Language) -> FoldState {
        let mut st = FoldState::default();
        st.recompute(text, lang);
        st
    }

    #[test]
    fn no_collapse_keeps_text_identical() {
        let st = regions(SRC, Language::Rust);
        let (disp, map) = build_display(SRC, &st, true);
        assert_eq!(disp, SRC);
        assert_eq!(map.hidden, 0);
        assert_eq!(restore(SRC, &map, &disp), SRC);
    }

    #[test]
    fn collapse_hides_inner_lines() {
        let mut st = regions(SRC, Language::Rust);
        assert!(!st.regions.is_empty(), "rust braces should produce a region");
        let region = st.regions[0].clone();
        st.toggle(region.sig);
        let (disp, map) = build_display(SRC, &st, true);
        assert_eq!(disp, "fn main() {\n}\n");
        assert_eq!(map.hidden, 2);
        assert_eq!(map.disp_len, disp.len());
    }

    #[test]
    fn restore_keeps_hidden_lines_after_visible_edit() {
        let mut st = regions(SRC, Language::Rust);
        let sig = st.regions[0].sig;
        st.toggle(sig);
        let (disp, map) = build_display(SRC, &st, true);
        let edited = disp.replace("main", "entry");
        let back = restore(SRC, &map, &edited);
        assert_eq!(back, SRC.replace("main", "entry"));
    }

    #[test]
    fn offset_mapping_roundtrips_on_visible_lines() {
        let st = regions(SRC, Language::Rust);
        let (_disp, map) = build_display(SRC, &st, false);
        for off in 0..SRC.len() {
            if !SRC.is_char_boundary(off) {
                continue;
            }
            let d = map.to_disp(off);
            assert_eq!(map.to_orig(d), off, "offset {off} did not roundtrip");
        }
    }

    #[test]
    fn markdown_headings_and_code_fence() {
        let md = "# Title\n\n## Sub\n\nbody\n\n```rust\nfn x() {}\n```\n";
        let st = regions(md, Language::Markdown);
        assert!(st.regions.iter().any(|r| r.kind == FoldKind::Heading));
        let (disp, _map) = build_display(md, &st, true);
        assert_eq!(disp, md, "nothing is collapsed yet");
    }

    #[test]
    fn python_indent_regions_exist() {
        let py = "def f():\n    if True:\n        return 1\n    return 0\n\nx = 1\n";
        let st = regions(py, Language::Python);
        assert!(st
            .regions
            .iter()
            .any(|r| r.kind == FoldKind::Indent && r.open_line == 0));
    }

    #[test]
    fn json_sections_produce_regions() {
        let json = "{\n  \"a\": {\n    \"b\": 1\n  }\n}\n";
        let st = regions(json, Language::Json);
        assert!(!st.regions.is_empty());
    }
}
