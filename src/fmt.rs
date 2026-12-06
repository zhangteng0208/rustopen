//! 一键格式化：把压缩成一行的 JSON / JSONC 重新缩进成可读的多行结构。
//!
//! 这里不做「解析再序列化」，而是按字符重新排版：键顺序、数值写法、
//! 字符串转义、注释都原样保留，只重写括号、逗号、冒号周围的空白。

/// 支持格式化的语言标识（与 `Language::name()` 一致）。
pub fn supports(lang: &str) -> bool {
    matches!(lang, "json")
}

/// 把 JSON 文本重排成多行；`indent_width` 为每一级的空格数。
///
/// 注释（`//`、`/* */`，即 JSONC）会被保留，此时跳过 `serde_json` 校验；
/// 无注释的文本会做一次语法校验，出错时返回可直接展示给用户的说明。
pub fn format_json(text: &str, indent_width: usize) -> Result<String, String> {
    let unit = " ".repeat(indent_width.clamp(1, 8));
    let mut out = String::with_capacity(text.len() + text.len() / 2);
    let mut depth: usize = 0;
    let mut chars = text.chars().peekable();
    let mut has_comment = false;
    let mut in_string = false;

    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            match c {
                '\\' => {
                    if let Some(escaped) = chars.next() {
                        out.push(escaped);
                    }
                }
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }

        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '/' if matches!(chars.peek(), Some('/')) => {
                has_comment = true;
                // 行注释独占一行：先确保已经在新行的缩进位置上，
                // 否则 `1 // note` 会被拼成 `1// note`。
                new_line(&mut out, depth, &unit);
                out.push('/');
                if let Some(second) = chars.next() {
                    out.push(second);
                }
                while let Some(&next) = chars.peek() {
                    if next == '\n' {
                        break;
                    }
                    out.push(next);
                    chars.next();
                }
                // 注释之后也换行：无论后面跟的是 `,`、`}` 还是下一个键，
                // 都不该粘在注释尾巴上。
                new_line(&mut out, depth, &unit);
            }
            '/' if matches!(chars.peek(), Some('*')) => {
                has_comment = true;
                out.push('/');
                if let Some(second) = chars.next() {
                    out.push(second);
                }
                let mut previous = '\0';
                for next in chars.by_ref() {
                    out.push(next);
                    if previous == '*' && next == '/' {
                        break;
                    }
                    previous = next;
                }
            }
            '{' | '[' => {
                let close = if c == '{' { '}' } else { ']' };
                out.push(c);
                while matches!(chars.peek(), Some(next) if next.is_whitespace()) {
                    chars.next();
                }
                if matches!(chars.peek(), Some(&next) if next == close) {
                    chars.next();
                    out.push(close);
                } else {
                    depth += 1;
                    out.push('\n');
                    push_indent(&mut out, depth, &unit);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                trim_end_spaces(&mut out);
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                push_indent(&mut out, depth, &unit);
                out.push(c);
            }
            ',' => {
                trim_end_spaces(&mut out);
                out.push(',');
                // 逗号永远开启新的一行。旧实现在行注释后跳过这次换行，
                // 会把下一个键粘到同一行（`"b": 2,"c": 3`）。
                out.push('\n');
                push_indent(&mut out, depth, &unit);
            }
            ':' => {
                trim_end_spaces(&mut out);
                out.push(':');
                out.push(' ');
            }
            other if other.is_whitespace() => {}
            other => out.push(other),
        }
    }

    if in_string {
        return Err("字符串没有闭合".to_string());
    }
    if depth != 0 {
        return Err("括号不匹配".to_string());
    }

    let mut formatted = out.trim_end().to_string();
    if text.ends_with('\n') {
        formatted.push('\n');
    }

    if !has_comment {
        if let Err(error) = serde_json::from_str::<serde_json::Value>(&formatted) {
            return Err(format!("JSON 语法错误：{error}"));
        }
    }
    Ok(formatted)
}

fn push_indent(out: &mut String, depth: usize, unit: &str) {
    for _ in 0..depth {
        out.push_str(unit);
    }
}

fn trim_end_spaces(out: &mut String) {
    while out.ends_with(' ') || out.ends_with('\t') {
        out.pop();
    }
}

/// 保证接下来的内容落在新行的缩进位置上。
///
/// 已经是行首（刚刚由 `,` 或 `{` 换过行）就不再补空行，避免格式化结果里
/// 出现连续空行。
fn new_line(out: &mut String, depth: usize, unit: &str) {
    trim_end_spaces(out);
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    for _ in 0..depth {
        out.push_str(unit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_minified_object_and_keeps_key_order() {
        let source = r#"{"name":"rustopen","version":2,"nested":{"a":1,"b":[1,2]}}"#;
        let formatted = format_json(source, 2).unwrap();
        assert_eq!(
            formatted,
            "{\n  \"name\": \"rustopen\",\n  \"version\": 2,\n  \"nested\": {\n    \"a\": 1,\n    \"b\": [\n      1,\n      2\n    ]\n  }\n}"
        );
        // 再次格式化应当不再变化（幂等）。
        assert_eq!(format_json(&formatted, 2).unwrap(), formatted);
    }

    #[test]
    fn leaves_string_contents_alone() {
        let source = r#"{"text":"a, {b}: [c]","quote":"say \"hi\"","path":"C:\\temp"}"#;
        let formatted = format_json(source, 2).unwrap();
        assert!(formatted.contains(r#""text": "a, {b}: [c]""#));
        assert!(formatted.contains(r#""quote": "say \"hi\"""#));
        assert!(formatted.contains(r#""path": "C:\\temp""#));
    }

    #[test]
    fn keeps_empty_containers_compact() {
        assert_eq!(format_json(r#"{"a":{},"b":[]}"#, 2).unwrap(), "{\n  \"a\": {},\n  \"b\": []\n}");
    }

    #[test]
    fn honours_indent_width() {
        let formatted = format_json(r#"{"a":{"b":1}}"#, 4).unwrap();
        assert_eq!(formatted, "{\n    \"a\": {\n        \"b\": 1\n    }\n}");
    }

    #[test]
    fn jsonc_comments_are_preserved() {
        let source = "{\n// 说明\n\"a\": 1, /* 行内 */ \"b\": 2\n}";
        let formatted = format_json(source, 2).unwrap();
        assert!(formatted.contains("// 说明"));
        assert!(formatted.contains("/* 行内 */"));
        assert!(formatted.contains("\"a\": 1"));
        assert!(formatted.contains("\"b\": 2"));
    }

    /// 回归：行注释后紧跟逗号时，旧实现跳过换行，把下一个键粘到同一行，
    /// 产出 `"b": 2,"c": 3` 这种半格式化结果。
    #[test]
    fn line_comment_before_comma_still_breaks_the_next_key() {
        let source = "{\n  \"a\": 1, // note\n  \"b\": 2,\n  \"c\": 3\n}";
        let formatted = format_json(source, 2).unwrap();
        assert_eq!(
            formatted,
            "{\n  \"a\": 1,\n  // note\n  \"b\": 2,\n  \"c\": 3\n}"
        );
        assert!(!formatted.contains("2,\"c\""));
        // 再格式化一次必须稳定。
        assert_eq!(format_json(&formatted, 2).unwrap(), formatted);
    }

    /// 行注释出现在最后一个键之后（无逗号）也不能多打空行。
    #[test]
    fn trailing_line_comment_does_not_add_a_blank_line() {
        let source = "{\n  \"a\": 1 // end\n}";
        let formatted = format_json(source, 2).unwrap();
        assert!(!formatted.contains("\n\n"), "不该出现空行：{formatted:?}");
        assert_eq!(formatted, "{\n  \"a\": 1\n  // end\n}");
    }

    #[test]
    fn reports_broken_json() {
        assert!(format_json(r#"{"a": }"#, 2).is_err());
        assert!(format_json(r#"{"a": 1"#, 2).is_err());
        assert!(format_json(r#"{"a": "x}"#, 2).is_err());
    }

    #[test]
    fn trailing_newline_is_kept() {
        assert!(format_json("{\"a\":1}\n", 2).unwrap().ends_with("}\n"));
        assert!(!format_json("{\"a\":1}", 2).unwrap().ends_with('\n'));
    }
}