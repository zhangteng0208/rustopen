use crate::lang::Language;
use eframe::egui::text::LayoutJob;
use eframe::egui::{Color32, FontId, TextFormat};

// 白底配色：每个色都在白纸上做过对比度检查（注释刻意压到 ~4:1，避免抢正文）；
// 橘红留给界面强调（页签/按钮/指示条），语法里不再出现同族橙色，免得两种“重点”打架。
pub const KEYWORD: Color32 = Color32::from_rgb(0x8B, 0x3A, 0xB8);
pub const TYPE: Color32 = Color32::from_rgb(0x1F, 0x6F, 0xB2);
pub const STRING: Color32 = Color32::from_rgb(0x2E, 0x7D, 0x32);
pub const NUMBER: Color32 = Color32::from_rgb(0xB4, 0x53, 0x09);
pub const COMMENT: Color32 = Color32::from_rgb(0x76, 0x7E, 0x89);
pub const FUNCTION: Color32 = Color32::from_rgb(0x00, 0x69, 0x5C);
pub const MACRO: Color32 = Color32::from_rgb(0x9C, 0x42, 0x14);
pub const OPERATOR: Color32 = Color32::from_rgb(0x4B, 0x55, 0x63);
pub const KEY: Color32 = Color32::from_rgb(0x1F, 0x6F, 0xB2);
pub const HEADER: Color32 = Color32::from_rgb(0x0B, 0x5C, 0x8A);

const MAX_HIGHLIGHT_BYTES: usize = 600_000;

fn fmt(font: &FontId, color: Color32) -> TextFormat {
    TextFormat {
        font_id: font.clone(),
        color,
        italics: false,
        ..Default::default()
    }
}

fn fmti(font: &FontId, color: Color32) -> TextFormat {
    TextFormat {
        font_id: font.clone(),
        color,
        italics: true,
        ..Default::default()
    }
}

pub fn layout_job(text: &str, lang: Language, font: &FontId, base: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    job.wrap.max_rows = usize::MAX;

    if text.len() > MAX_HIGHLIGHT_BYTES || lang == Language::Plain {
        job.append(text, 0.0, fmt(font, base));
        return job;
    }

    match lang {
        Language::Markdown => markdown(&mut job, text, font, base),
        Language::Json => json(&mut job, text, font, base),
        Language::Toml | Language::Ini => config(&mut job, text, font, base, lang),
        Language::Yaml => yaml(&mut job, text, font, base),
        Language::Html | Language::Xml => markup(&mut job, text, font, base),
        _ => code(&mut job, text, font, base, lang),
    }
    job
}

fn push(job: &mut LayoutJob, s: &str, f: TextFormat) {
    if !s.is_empty() {
        job.append(s, 0.0, f);
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn next_char(s: &str, i: usize) -> Option<(char, usize)> {
    s[i..].chars().next().map(|c| (c, c.len_utf8()))
}

fn code(job: &mut LayoutJob, text: &str, font: &FontId, base: Color32, lang: Language) {
    let kws = crate::lang::keywords(lang);
    let tys = crate::lang::types(lang);
    let lc = crate::lang::line_comment(lang);
    let block_comments = matches!(
        lang,
        Language::Rust | Language::JavaScript | Language::TypeScript | Language::C | Language::Cpp | Language::Css
    );
    let char_quotes = !matches!(lang, Language::Shell | Language::Batch);
    let mut i = 0usize;
    let n = text.len();
    let mut plain_start = i;

    macro_rules! flush {
        ($upto:expr) => {
            if plain_start < $upto {
                push(job, &text[plain_start..$upto], fmt(font, base));
            }
        };
    }

    while i < n {
        let Some((ch, clen)) = next_char(text, i) else { break };

        // line comment
        if !lc.is_empty() && text[i..].starts_with(lc) {
            flush!(i);
            let end = text[i..].find('\n').map(|p| i + p).unwrap_or(n);
            let color = if text[i..end].starts_with(&format!("{lc}!")) || text[i..end].starts_with(&format!("{lc}/")) {
                Color32::from_rgb(0x3A, 0x6B, 0x3A)
            } else {
                COMMENT
            };
            push(job, &text[i..end], fmti(font, color));
            i = end;
            plain_start = i;
            continue;
        }

        // block comment
        if block_comments && text[i..].starts_with("/*") {
            flush!(i);
            let mut depth = 0i32;
            let mut j = i;
            while j < n {
                if text[j..].starts_with("/*") && lang == Language::Rust {
                    depth += 1;
                    j += 2;
                    continue;
                }
                if text[j..].starts_with("*/") {
                    depth -= 1;
                    j += 2;
                    if depth <= 0 {
                        break;
                    }
                    continue;
                }
                if depth == 0 {
                    j += 2;
                    break;
                }
                let (_, l) = next_char(text, j).unwrap();
                j += l;
            }
            let end = j.min(n);
            push(job, &text[i..end], fmti(font, COMMENT));
            i = end;
            plain_start = i;
            continue;
        }

        // strings
        if ch == '"' || (ch == '\'' && char_quotes) {
            flush!(i);
            let quote = ch;
            let mut j = i + clen;
            while j < n {
                let Some((c2, l2)) = next_char(text, j) else { break };
                if c2 == '\\' {
                    j += l2;
                    if let Some((_, l3)) = next_char(text, j) {
                        j += l3;
                    }
                    continue;
                }
                j += l2;
                if c2 == quote {
                    break;
                }
                if c2 == '\n' && quote == '\'' {
                    break;
                }
            }
            let end = j.min(n);
            push(job, &text[i..end], fmt(font, STRING));
            i = end;
            plain_start = i;
            continue;
        }

        // rust raw string / byte string prefix
        if matches!(lang, Language::Rust)
            && (ch == 'r' || ch == 'b')
            && (text[i..].starts_with("r#\"") || text[i..].starts_with("r\""))
        {
            flush!(i);
            let mut hashes = 0usize;
            let mut j = i;
            while text[j..].starts_with("r#") {
                hashes += 1;
                j += 2;
            }
            let mut close = String::from("\"");
            for _ in 0..hashes {
                close.push('#');
            }
            let end = text[i..]
                .find(&close)
                .map(|p| i + p + close.len())
                .unwrap_or(n);
            push(job, &text[i..end], fmt(font, STRING));
            i = end;
            plain_start = i;
            continue;
        }

        // numbers
        if ch.is_ascii_digit() {
            flush!(i);
            let mut j = i;
            while j < n {
                let Some((c2, l2)) = next_char(text, j) else { break };
                if c2.is_ascii_alphanumeric() || c2 == '.' || c2 == '_' {
                    j += l2;
                } else {
                    break;
                }
            }
            push(job, &text[i..j], fmt(font, NUMBER));
            i = j;
            plain_start = i;
            continue;
        }

        // identifiers
        if is_ident_start(ch) {
            flush!(i);
            let mut j = i;
            while j < n {
                let Some((c2, l2)) = next_char(text, j) else { break };
                if is_ident(c2) {
                    j += l2;
                } else {
                    break;
                }
            }
            let word = &text[i..j];
            let color = if kws.contains(&word) {
                Some(KEYWORD)
            } else if tys.contains(&word) {
                Some(TYPE)
            } else if matches!(word, "true" | "false" | "null" | "None" | "True" | "False" | "nil" | "undefined") {
                Some(NUMBER)
            } else if text[j..].starts_with('!') && matches!(lang, Language::Rust) {
                Some(MACRO)
            } else if text[j..].starts_with('(') {
                Some(FUNCTION)
            } else {
                None
            };
            match color {
                Some(c) => push(job, word, fmt(font, c)),
                None => push(job, word, fmt(font, base)),
            }
            i = j;
            plain_start = i;
            continue;
        }

        if "{}()[]<>=+-*/%&|^!~?:;,.@#".contains(ch) {
            flush!(i);
            let color = if "{}()[];,.".contains(ch) { base } else { OPERATOR };
            push(job, &text[i..i + clen], fmt(font, color));
            i += clen;
            plain_start = i;
            continue;
        }

        i += clen;
    }
    if plain_start < n {
        push(job, &text[plain_start..n], fmt(font, base));
    }
}

fn json(job: &mut LayoutJob, text: &str, font: &FontId, base: Color32) {
    let mut i = 0usize;
    let n = text.len();
    let mut plain_start = 0usize;
    while i < n {
        let Some((ch, clen)) = next_char(text, i) else { break };
        if ch == '"' {
            if plain_start < i {
                push(job, &text[plain_start..i], fmt(font, base));
            }
            let mut j = i + clen;
            while j < n {
                let Some((c2, l2)) = next_char(text, j) else { break };
                if c2 == '\\' {
                    j += l2;
                    if let Some((_, l3)) = next_char(text, j) {
                        j += l3;
                    }
                    continue;
                }
                j += l2;
                if c2 == '"' {
                    break;
                }
            }
            let end = j.min(n);
            let rest = text[end..].trim_start();
            let is_key = rest.starts_with(':');
            push(job, &text[i..end], fmt(font, if is_key { KEY } else { STRING }));
            i = end;
            plain_start = i;
            continue;
        }
        if ch.is_ascii_digit() || ch == '-' {
            if plain_start < i {
                push(job, &text[plain_start..i], fmt(font, base));
            }
            let mut j = i;
            while j < n {
                let Some((c2, l2)) = next_char(text, j) else { break };
                if c2.is_ascii_alphanumeric() || c2 == '.' || c2 == '-' || c2 == '+' || c2 == '_' {
                    j += l2;
                } else {
                    break;
                }
            }
            push(job, &text[i..j], fmt(font, NUMBER));
            i = j;
            plain_start = i;
            continue;
        }
        if ch.is_alphabetic() {
            if plain_start < i {
                push(job, &text[plain_start..i], fmt(font, base));
            }
            let mut j = i;
            while j < n {
                let Some((c2, l2)) = next_char(text, j) else { break };
                if is_ident(c2) {
                    j += l2;
                } else {
                    break;
                }
            }
            let word = &text[i..j];
            let c = match word {
                "true" | "false" | "null" => NUMBER,
                _ => base,
            };
            push(job, word, fmt(font, c));
            i = j;
            plain_start = i;
            continue;
        }
        i += clen;
    }
    if plain_start < n {
        push(job, &text[plain_start..n], fmt(font, base));
    }
}

fn config(job: &mut LayoutJob, text: &str, font: &FontId, base: Color32, lang: Language) {
    let multi = text.contains("'''") || text.contains("\"\"\"");
    for (idx, line) in text.split('\n').enumerate() {
        if idx > 0 {
            push(job, "\n", fmt(font, base));
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') || trimmed.starts_with(';') {
            push(job, line, fmti(font, COMMENT));
        } else if (lang == Language::Ini && trimmed.starts_with('[')) || (lang == Language::Toml && trimmed.starts_with('[')) {
            push(job, line, fmt(font, HEADER));
        } else if let Some(eq) = line
            .find('=')
            .or_else(|| if lang == Language::Toml { line.find(':') } else { None })
        {
            let (k, rest) = line.split_at(eq);
            push(job, k, fmt(font, KEY));
            push(job, &rest[..1], fmt(font, OPERATOR));
            let v = &rest[1..];
            let vt = v.trim_start();
            let val_color = if vt.starts_with('"') || vt.starts_with('\'') || multi {
                STRING
            } else if vt.parse::<f64>().is_ok() || matches!(vt, "true" | "false") {
                NUMBER
            } else {
                base
            };
            push(job, v, fmt(font, val_color));
        } else {
            push(job, line, fmt(font, base));
        }
    }
}

fn yaml(job: &mut LayoutJob, text: &str, font: &FontId, base: Color32) {
    for (idx, line) in text.split('\n').enumerate() {
        if idx > 0 {
            push(job, "\n", fmt(font, base));
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            push(job, line, fmti(font, COMMENT));
        } else if trimmed == "---" || trimmed == "..." {
            push(job, line, fmt(font, HEADER));
        } else if let Some(colon) = line.find(':') {
            let after = &line[colon + 1..];
            if after.is_empty() || after.starts_with(' ') || after.starts_with('\t') {
                let (k, rest) = line.split_at(colon + 1);
                push(job, k, fmt(font, KEY));
                let vt = rest.trim_start();
                let v = &rest[rest.len() - vt.len()..];
                let c = if vt.starts_with('"') || vt.starts_with('\'') {
                    STRING
                } else if vt.parse::<f64>().is_ok() || matches!(vt, "true" | "false" | "null" | "~") {
                    NUMBER
                } else {
                    STRING
                };
                push(job, v, fmt(font, c));
            } else {
                push(job, line, fmt(font, base));
            }
        } else if let Some(rest) = trimmed.strip_prefix("- ") {
            let dash_pos = line.len() - trimmed.len();
            push(job, &line[..dash_pos + 2], fmt(font, OPERATOR));
            let val = rest;
            let c = if val.starts_with('"') || val.starts_with('\'') {
                STRING
            } else if val.parse::<f64>().is_ok() {
                NUMBER
            } else {
                base
            };
            push(job, val, fmt(font, c));
        } else {
            push(job, line, fmt(font, base));
        }
    }
}

fn markup(job: &mut LayoutJob, text: &str, font: &FontId, base: Color32) {
    let n = text.len();
    let mut i = 0usize;
    let mut plain_start = 0usize;
    while i < n {
        if text[i..].starts_with("<!--") {
            if plain_start < i {
                push(job, &text[plain_start..i], fmt(font, base));
            }
            let end = text[i..].find("-->").map(|p| i + p + 3).unwrap_or(n);
            push(job, &text[i..end], fmti(font, COMMENT));
            i = end;
            plain_start = i;
            continue;
        }
        let Some((ch, clen)) = next_char(text, i) else { break };
        if ch == '<' {
            if plain_start < i {
                push(job, &text[plain_start..i], fmt(font, base));
            }
            let end = text[i..].find('>').map(|p| i + p + 1).unwrap_or(n);
            let inner = &text[i..end];
            if let Some((p, _)) = inner[..].match_indices('"').next() {
                push(job, &inner[..p], fmt(font, HEADER));
                push(job, &inner[p..], fmt(font, STRING));
            } else {
                push(job, inner, fmt(font, HEADER));
            }
            i = end;
            plain_start = i;
            continue;
        }
        i += clen;
    }
    if plain_start < n {
        push(job, &text[plain_start..n], fmt(font, base));
    }
}

fn markdown(job: &mut LayoutJob, text: &str, font: &FontId, base: Color32) {
    fn sep(job: &mut LayoutJob, nl: &mut bool, font: &FontId, base: Color32) {
        if *nl {
            push(job, "\n", fmt(font, base));
        }
        *nl = true;
    }

    let lines: Vec<&str> = text.split('\n').collect();
    let mut nl = false;
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();
        let is_fence = trimmed.starts_with("```") || trimmed.starts_with("~~~");
        if is_fence {
            sep(job, &mut nl, font, base);
            push(job, line, fmt(font, MACRO));

            let mut j = i + 1;
            while j < lines.len() {
                let t2 = lines[j].trim_start();
                if t2.starts_with("```") || t2.starts_with("~~~") {
                    break;
                }
                j += 1;
            }
            if j > i + 1 {
                let body = lines[i + 1..j].join("\n");
                sep(job, &mut nl, font, base);
                let tag = trimmed
                    .trim_start_matches('`')
                    .trim_start_matches('~')
                    .trim();
                let lang = crate::lang::code_fence_language(tag);
                if lang == Language::Plain {
                    push(job, &body, fmt(font, STRING));
                } else {
                    code(job, &body, font, base, lang);
                }
            }
            if j < lines.len() {
                sep(job, &mut nl, font, base);
                push(job, lines[j], fmt(font, MACRO));
            }
            i = j + 1;
            continue;
        }

        sep(job, &mut nl, font, base);
        if trimmed.starts_with('#') {
            push(job, line, fmt(font, HEADER));
        } else if trimmed.starts_with('>') {
            push(job, line, fmti(font, COMMENT));
        } else if trimmed.starts_with("- ")
            || trimmed.starts_with("* ")
            || trimmed.starts_with("+ ")
            || trimmed.starts_with("|")
            || trimmed.starts_with("---")
        {
            push(job, line, fmt(font, OPERATOR));
        } else if let Some(hash) = inline_link_start(line) {
            push(job, &line[..hash], fmt(font, base));
            push(job, &line[hash..], fmt(font, FUNCTION));
        } else {
            push(job, line, fmt(font, base));
        }
        i += 1;
    }
}

/// byte index of the first `[` or `<` that opens an inline link, if any
fn inline_link_start(line: &str) -> Option<usize> {
    let br = line.find('[');
    let lt = line.find('<');
    match (br, lt) {
        (Some(b), Some(l)) => Some(b.min(l)),
        (Some(b), None) => Some(b),
        (None, Some(l)) => Some(l),
        (None, None) => None,
    }
}

pub fn highlight_is_safe(text: &str) -> bool {
    text.len() <= MAX_HIGHLIGHT_BYTES
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Language;

    fn colors_of(job: &LayoutJob) -> Vec<Color32> {
        job.sections.iter().map(|s| s.format.color).collect()
    }

    #[test]
    fn rust_keyword_gets_keyword_color() {
        let font = FontId::monospace(14.0);
        let job = layout_job("fn main() { let x = 1; }\n", Language::Rust, &font, Color32::WHITE);
        let colors = colors_of(&job);
        assert!(colors.contains(&KEYWORD), "keyword color missing: {colors:?}");
        assert!(colors.contains(&FUNCTION), "function color missing: {colors:?}");
    }

    #[test]
    fn rust_string_and_comment() {
        let font = FontId::monospace(14.0);
        let job = layout_job("let s = \"hi\"; // note\n", Language::Rust, &font, Color32::WHITE);
        let colors = colors_of(&job);
        assert!(colors.contains(&STRING));
        assert!(colors.contains(&COMMENT));
    }

    #[test]
    fn json_keys_and_numbers() {
        let font = FontId::monospace(14.0);
        let job = layout_job("{\n  \"a\": 12,\n  \"b\": true\n}\n", Language::Json, &font, Color32::WHITE);
        let colors = colors_of(&job);
        assert!(colors.contains(&KEY), "json key color missing");
        assert!(colors.contains(&NUMBER), "json number color missing");
    }

    #[test]
    fn markdown_heading_and_code_block() {
        let font = FontId::monospace(14.0);
        let text = "# Title\n\n```rust\nfn x() {}\n```\n";
        let job = layout_job(text, Language::Markdown, &font, Color32::WHITE);
        let colors = colors_of(&job);
        assert!(colors.contains(&HEADER));
        assert!(colors.contains(&KEYWORD), "fenced rust code should be highlighted");
    }

    #[test]
    fn layout_job_covers_whole_text() {
        let font = FontId::monospace(14.0);
        let text = "fn main() {}\n// tail\n";
        let job = layout_job(text, Language::Rust, &font, Color32::WHITE);
        let total: usize = job
            .sections
            .iter()
            .map(|s| s.byte_range.end.saturating_sub(s.byte_range.start))
            .sum();
        assert_eq!(total, text.len());
    }

    #[test]
    fn plain_text_single_section() {
        let font = FontId::monospace(14.0);
        let job = layout_job("hello\nworld\n", Language::Plain, &font, Color32::WHITE);
        assert_eq!(job.sections.len(), 1);
    }
}
