//! 大纲：从正文里抽出可跳转的条目（Markdown 标题、代码里的符号）。
//!
//! 不做语法树级解析——文件名、行号、层级够用来导航即可；Markdown 代码块
//! 里的 `#` 必须忽略，这是最容易出错的一点。

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineItem {
    /// 0 是最外层。
    pub depth: u8,
    pub title: String,
    /// 1 起的行号。
    pub line: u32,
    /// 行首在正文中的字节偏移，供界面直接定位，无需每次从文件头重新数行。
    pub offset: usize,
}

const MAX_SYMBOLS: usize = 600;

/// 代码里认作「一个定义」的首词。
const SYMBOL_KEYWORDS: &[&str] = &[
    "fn",
    "struct",
    "enum",
    "impl",
    "trait",
    "mod",
    "class",
    "def",
    "function",
    "func",
    "interface",
    "namespace",
    "type",
    "const",
    "static",
    "macro_rules!",
    "template",
    "section",
    "#define",
    "record",
    "object",
    "protocol",
    "extension",
];

/// 修饰词后才是真正的定义关键字。
const MODIFIERS: &[&str] = &[
    "pub",
    "pub(crate)",
    "pub(super)",
    "async",
    "unsafe",
    "export",
    "default",
    "public",
    "private",
    "protected",
    "static",
    "final",
    "abstract",
    "override",
    "synchronized",
    "internal",
    "sealed",
    "extern",
    "const",
];

pub fn outline_for(lang: &str, text: &str) -> Vec<OutlineItem> {
    if lang == "markdown" {
        markdown_outline(text)
    } else {
        symbol_outline(text)
    }
}

fn markdown_outline(text: &str) -> Vec<OutlineItem> {
    let mut out = Vec::new();
    let mut in_fence = false;
    let bytes = text.as_bytes();
    let mut line_start = 0;
    for (index, line) in text.lines().enumerate() {
        let offset = line_start;
        line_start = next_line_start(bytes, offset, line.len());
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let hashes = line.chars().take_while(|c| *c == '#').count();
        if !(1..=6).contains(&hashes) {
            continue;
        }
        let rest = &line[hashes..];
        if !rest.starts_with(' ') {
            continue;
        }
        let title = rest.trim().trim_end_matches('#').trim();
        if title.is_empty() {
            continue;
        }
        out.push(OutlineItem {
            depth: (hashes - 1) as u8,
            title: title.to_string(),
            line: index as u32 + 1,
            offset,
        });
        if out.len() >= MAX_SYMBOLS {
            break;
        }
    }
    out
}

fn symbol_outline(text: &str) -> Vec<OutlineItem> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut line_start = 0;
    for (index, line) in text.lines().enumerate() {
        let offset = line_start;
        line_start = next_line_start(bytes, offset, line.len());
        if out.len() >= MAX_SYMBOLS {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') {
            // `#define` / `# section` 例外，交给 keyword 判定
            if !trimmed.starts_with("#define") && !trimmed.starts_with("# section") {
                continue;
            }
        }
        let mut tokens = trimmed.split_whitespace();
        let Some(first) = tokens.next() else {
            continue;
        };
        let mut head = first;
        if MODIFIERS.contains(&head) {
            let Some(next) = tokens.next() else {
                continue;
            };
            head = next;
        }
        let is_keyword = SYMBOL_KEYWORDS.iter().any(|k| {
            head == *k
                || head
                    .strip_prefix(k)
                    .is_some_and(|rest| rest.starts_with(':'))
        });
        if !is_keyword {
            continue;
        }
        let title: String = trimmed
            .split('{')
            .next()
            .unwrap_or(trimmed)
            .trim()
            .chars()
            .take(80)
            .collect();
        if title.len() <= head.len() {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        out.push(OutlineItem {
            depth: ((indent / 4).min(3)) as u8,
            title,
            line: index as u32 + 1,
            offset,
        });
    }
    out
}

/// `str::lines` 会去掉 `\n` 或 `\r\n`；补回原始终止符长度即为下一行的字节起点。
fn next_line_start(bytes: &[u8], start: usize, line_len: usize) -> usize {
    let mut next = start + line_len;
    if bytes.get(next) == Some(&b'\r') {
        next += 1;
    }
    if bytes.get(next) == Some(&b'\n') {
        next += 1;
    }
    next
}

/// 1 起行号 → 字节偏移。
#[cfg(test)]
pub fn offset_of_line(text: &str, line: u32) -> Option<usize> {
    let line = line.max(1) as usize;
    let mut current = 1;
    if line == 1 {
        return Some(0);
    }
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            current += 1;
            if current == line {
                return Some(index + 1);
            }
        }
    }
    None
}

/// 字节偏移 → (1 起行号, 1 起列号，按字符计)。
pub fn line_col_at(text: &str, offset: usize) -> (u32, u32) {
    let offset = offset.min(text.len());
    let before = &text[..offset];
    let line = before.bytes().filter(|b| *b == b'\n').count() as u32 + 1;
    let line_start = before.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let col = before[line_start..].chars().count() as u32 + 1;
    (line, col)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_headings_are_nested() {
        let text = "# 一级\n\n正文\n\n## 二级\n### 三级\n";
        let items = outline_for("markdown", text);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].depth, 0);
        assert_eq!(items[1].depth, 1);
        assert_eq!(items[2].line, 6);
        assert_eq!(items[2].title, "三级");
    }

    #[test]
    fn markdown_ignores_headings_inside_fences() {
        let text = "# 真标题\n```\n# 假标题\n```\n## 真二级\n";
        let items = outline_for("markdown", text);
        assert_eq!(items.len(), 2);
        assert_eq!(items[1].title, "真二级");
    }

    #[test]
    fn rust_symbols_are_found() {
        let text = "pub fn main() {\n}\n\nstruct Point {\n    x: f64,\n}\n\nimpl Point {\n}\n";
        let items = outline_for("rust", text);
        let titles: Vec<_> = items.iter().map(|i| i.title.as_str()).collect();
        assert!(titles.iter().any(|t| t.starts_with("pub fn main")));
        assert!(titles.iter().any(|t| t.starts_with("struct Point")));
        assert!(titles.iter().any(|t| t.starts_with("impl Point")));
    }

    #[test]
    fn python_def_and_class_are_found() {
        let items = outline_for("python", "class A:\n    def run(self):\n        pass\n");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].depth, 0);
        assert_eq!(items[1].depth, 1);
    }

    #[test]
    fn outline_offsets_point_at_original_lines() {
        let markdown = "# 标题\r\n\r\n正文\r\n## 二级\r\n";
        let items = outline_for("markdown", markdown);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].offset, markdown.find("# 标题").unwrap());
        assert_eq!(items[1].offset, markdown.find("## 二级").unwrap());

        let code = "// 注释\r\n\r\npub fn main() {\r\n    let x = 1;\r\n}\r\n";
        let items = outline_for("rust", code);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].offset, code.find("pub fn main").unwrap());
    }

    #[test]
    fn line_offsets_round_trip() {
        let text = "a\nbb\nccc";
        assert_eq!(offset_of_line(text, 1), Some(0));
        assert_eq!(offset_of_line(text, 2), Some(2));
        assert_eq!(offset_of_line(text, 3), Some(5));
        assert_eq!(offset_of_line(text, 9), None);
    }

    #[test]
    fn line_col_is_one_based_in_chars() {
        let text = "abc\ndefg";
        assert_eq!(line_col_at(text, 0), (1, 1));
        assert_eq!(line_col_at(text, 2), (1, 3));
        assert_eq!(line_col_at(text, 4), (2, 1));
        assert_eq!(line_col_at(text, text.len()), (2, 5));
    }
}
