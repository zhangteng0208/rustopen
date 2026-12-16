//! Markdown 相对图片路径重写。
//!
//! GPUI Kit 的 Markdown 渲染器把 `![alt](img/a.png)` 里的路径当成相对于进程
//! 当前目录的路径去加载，于是「打开 D:\notes\x.md，里面的图全裂」成为默认行为。
//! 这里在把文本交给渲染器之前，把**存在的**相对路径改写成绝对路径；网络图片、
//! data URI、已经是绝对路径的条目原样保留。
//!
//! 只做字符串层面的最小改写，不引入 Markdown 解析器：图片语法只有两种写法
//! （`![alt](src)` 与 `<img src="...">`），逐行扫描足够可靠，也不会破坏代码围栏。

use std::path::{Path, PathBuf};

/// 把 `text` 中所有可解析的相对图片路径改成绝对路径。
pub fn rewrite_image_paths(text: &str, base_dir: Option<&Path>) -> String {
    let Some(base) = base_dir else {
        return text.to_string();
    };
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    for line in text.split_inclusive('\n') {
        rewrite_line_into(line, base, &mut out);
    }
    out
}

fn rewrite_line_into(line: &str, base: &Path, out: &mut String) {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut copied = 0;
    // `](` 的位置只向后搜索。没有配对的 `![` 再多也不重复扫描整段余串。
    let mut next_md_close = line.find("](");

    while i < bytes.len() {
        // Markdown 图片： ![alt](src)
        if bytes[i] == b'!' && bytes.get(i + 1) == Some(&b'[') {
            while next_md_close.is_some_and(|close| close < i) {
                next_md_close = line[i..].find("](").map(|p| i + p);
            }
            if let Some(close) = next_md_close {
                let start = close + 2;
                if let Some((src, end)) = read_destination(line, start) {
                    if let Some(replacement) = resolve(src, base) {
                        out.push_str(&line[copied..start]);
                        out.push_str(&replacement);
                        copied = end;
                        i = end;
                        continue;
                    }
                    i = end;
                    continue;
                }
            }
        }

        // HTML 图片： <img src="...">
        if bytes[i] == b'<'
            && bytes
                .get(i..i + 4)
                .is_some_and(|tag| tag.eq_ignore_ascii_case(b"<img"))
        {
            if let Some(src_start) = find_src_attr(line, i) {
                if let Some((src, end)) = read_quoted(line, src_start) {
                    if let Some(replacement) = resolve(src, base) {
                        out.push_str(&line[copied..src_start]);
                        out.push_str(&replacement);
                        copied = end;
                        i = end;
                        continue;
                    }
                    i = end;
                    continue;
                }
            }
        }

        i += 1;
    }

    out.push_str(&line[copied..]);
}

/// 读取 `](` 之后的目标，允许 `<...>` 包裹；返回 (目标, 结束位置)。
fn read_destination(line: &str, start: usize) -> Option<(&str, usize)> {
    let rest = &line[start..];
    if let Some(stripped) = rest.strip_prefix('<') {
        let close = stripped.find('>')?;
        let value = &stripped[..close];
        let end = start + 1 + close + 1;
        return Some((value, end));
    }
    // 标题写法 `![a](img.png "title")`：目标到第一个空白或右括号为止。
    let end_rel = rest
        .find(|c: char| c == ')' || c.is_whitespace())
        .unwrap_or(rest.len());
    Some((&rest[..end_rel], start + end_rel))
}

fn find_src_attr(line: &str, from: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    // 只在当前标签内查找，避免大量未闭合的 `<img>` 退化成平方扫描。
    let tag_end = bytes[from..]
        .iter()
        .position(|&b| b == b'>')
        .map(|offset| from + offset)
        .unwrap_or(bytes.len());
    let mut pos = from + 4;
    while pos + 3 <= tag_end && !bytes[pos..pos + 3].eq_ignore_ascii_case(b"src") {
        pos += 1;
    }
    if pos + 3 > tag_end {
        return None;
    }
    pos += 3;
    while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
        pos += 1;
    }
    if bytes.get(pos) != Some(&b'=') {
        return None;
    }
    pos += 1;
    while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
        pos += 1;
    }
    Some(pos)
}

fn read_quoted(line: &str, start: usize) -> Option<(&str, usize)> {
    let bytes = line.as_bytes();
    let quote = *bytes.get(start)?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    let rest = &line[start + 1..];
    let close = rest.find(quote as char)?;
    Some((&rest[..close], start + 1 + close + 1))
}

/// 只改写「确实存在」的相对路径；其余一律返回 `None`，保持原文。
fn resolve(src: &str, base: &Path) -> Option<String> {
    let trimmed = src.trim();
    if trimmed.is_empty() || is_remote(trimmed) {
        return None;
    }
    let candidate = PathBuf::from(trimmed);
    let joined = if candidate.is_absolute() {
        candidate
    } else {
        base.join(&candidate)
    };
    if !joined.is_file() {
        return None;
    }
    Some(encode_path(&joined))
}

fn is_remote(src: &str) -> bool {
    let bytes = src.as_bytes();
    let starts_with_ignore_ascii_case = |prefix: &[u8]| {
        bytes
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    };
    starts_with_ignore_ascii_case(b"http://")
        || starts_with_ignore_ascii_case(b"https://")
        || starts_with_ignore_ascii_case(b"data:")
        || starts_with_ignore_ascii_case(b"mailto:")
        || starts_with_ignore_ascii_case(b"//")
        || src.starts_with('#')
        || src.starts_with('/')
        || src.starts_with('\\')
        || src.starts_with('~')
        // `C:\...` / `E:/...`
        || (src.len() > 1 && src.as_bytes()[1] == b':')
}

/// 用正斜杠输出，并转义会让 Markdown 目标提前结束的字符。
fn encode_path(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(tag: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "rustopen-mdpaths-{tag}-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rewrites_existing_relative_image() {
        let dir = temp_dir("rel");
        fs::write(dir.join("shot.png"), b"x").unwrap();
        let out = rewrite_image_paths("![a](shot.png)\n", Some(&dir));
        assert!(out.contains("![a]("), "{out}");
        assert!(out.contains("shot.png"), "{out}");
        assert!(
            out.contains(&dir.to_string_lossy().replace('\\', "/")),
            "{out}"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn keeps_remote_and_missing_targets() {
        let dir = temp_dir("keep");
        let src = "![a](https://example.com/x.png) ![b](missing.png)";
        assert_eq!(rewrite_image_paths(src, Some(&dir)), src);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rewrites_html_img_and_angle_targets() {
        let dir = temp_dir("html");
        fs::write(dir.join("a b.png"), b"x").unwrap();
        let html = r#"<img src="a b.png" width="20">"#;
        let out = rewrite_image_paths(html, Some(&dir));
        assert!(out.contains("%20"), "{out}");
        assert!(!out.contains("src=\"a b.png\""), "{out}");

        let angle = "![x](<a b.png>)";
        let out = rewrite_image_paths(angle, Some(&dir));
        assert!(out.contains("%20"), "{out}");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn leaves_code_fences_alone_when_path_missing() {
        let dir = temp_dir("fence");
        let src = "```\n![a](not-there.png)\n```\n";
        assert_eq!(rewrite_image_paths(src, Some(&dir)), src);
        fs::remove_dir_all(&dir).ok();
    }
}
