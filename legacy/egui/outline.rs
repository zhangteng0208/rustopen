use crate::folds::line_starts;
use crate::lang::Language;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymKind {
    Heading,
    Function,
    Struct,
    Enum,
    Trait,
    Impl,
    Module,
    Class,
    Section,
    Key,
}

impl SymKind {
    pub fn color(self) -> eframe::egui::Color32 {
        use eframe::egui::Color32 as C;
        match self {
            SymKind::Heading => C::from_rgb(0x8C, 0xB6, 0xFF),
            SymKind::Function => C::from_rgb(0x82, 0xAA, 0xFF),
            SymKind::Struct => C::from_rgb(0x7F, 0xD1, 0xC1),
            SymKind::Enum => C::from_rgb(0xC9, 0x8B, 0xDB),
            SymKind::Trait => C::from_rgb(0xF2, 0xB3, 0x6D),
            SymKind::Impl => C::from_rgb(0x9E, 0xCE, 0x6A),
            SymKind::Module => C::from_rgb(0xE5, 0xB4, 0x67),
            SymKind::Class => C::from_rgb(0xC9, 0x8B, 0xDB),
            SymKind::Section => C::from_rgb(0x7F, 0xD1, 0xC1),
            SymKind::Key => C::from_rgb(0x9E, 0xCE, 0x6A),
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            SymKind::Heading => "H",
            SymKind::Function => "ƒ",
            SymKind::Struct => "S",
            SymKind::Enum => "E",
            SymKind::Trait => "T",
            SymKind::Impl => "I",
            SymKind::Module => "M",
            SymKind::Class => "C",
            SymKind::Section => "§",
            SymKind::Key => "K",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Symbol {
    pub text: String,
    pub line: usize,
    pub level: usize,
    pub kind: SymKind,
}

fn ident_before(s: &str, open: char) -> String {
    let head = s.split(open).next().unwrap_or("");
    let mut word: String = String::new();
    for c in head.chars().rev() {
        if c.is_alphanumeric() || c == '_' || c == ':' || c == '!' {
            word.insert(0, c);
        } else if !word.is_empty() {
            break;
        }
    }
    word
}

fn leading_indent(s: &str) -> usize {
    let mut n = 0;
    for c in s.chars() {
        match c {
            ' ' => n += 1,
            '\t' => n += 4,
            _ => break,
        }
    }
    n
}

pub fn extract(text: &str, lang: Language) -> Vec<Symbol> {
    let mut out = Vec::new();
    let starts = line_starts(text);
    let mut fence = false;

    for (i, start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(text.len());
        let raw = &text[*start..end];
        let line = raw.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        let indent = leading_indent(line);
        let level = indent / 2;

        if lang == Language::Markdown {
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                fence = !fence;
                continue;
            }
            if fence {
                continue;
            }
            let hashes = trimmed.chars().take_while(|c| *c == '#').count();
            if hashes >= 1 && hashes <= 6 && trimmed.chars().nth(hashes) == Some(' ') {
                let title = trimmed[hashes..].trim().trim_end_matches('#').trim();
                out.push(Symbol {
                    text: title.to_string(),
                    line: i,
                    level: hashes - 1,
                    kind: SymKind::Heading,
                });
            }
            continue;
        }

        match lang {
            Language::Rust => {
                if trimmed.starts_with("//") || trimmed.starts_with("#[") || trimmed.starts_with("#!") {
                    continue;
                }
                let body = trimmed.strip_prefix("pub(crate) ").or_else(|| trimmed.strip_prefix("pub ")).unwrap_or(trimmed);
                let body = body.strip_prefix("const ").or_else(|| body.strip_prefix("async ")).unwrap_or(body);
                let body = body.strip_prefix("unsafe ").or_else(|| body.strip_prefix("extern ")).unwrap_or(body);
                let (kind, rest) = if let Some(r) = body.strip_prefix("fn ") {
                    (Some(SymKind::Function), r)
                } else if let Some(r) = body.strip_prefix("struct ") {
                    (Some(SymKind::Struct), r)
                } else if let Some(r) = body.strip_prefix("enum ") {
                    (Some(SymKind::Enum), r)
                } else if let Some(r) = body.strip_prefix("trait ") {
                    (Some(SymKind::Trait), r)
                } else if let Some(r) = body.strip_prefix("impl") {
                    (Some(SymKind::Impl), r.trim_start())
                } else if let Some(r) = body.strip_prefix("mod ") {
                    (Some(SymKind::Module), r)
                } else if let Some(r) = body.strip_prefix("macro_rules! ") {
                    (Some(SymKind::Module), r)
                } else {
                    (None, "")
                };
                if let Some(kind) = kind {
                    let name = ident_before(rest, '(');
                    let name = if name.is_empty() {
                        rest.split(['{', '<', ';']).next().unwrap_or("").trim().to_string()
                    } else {
                        name
                    };
                    if !name.is_empty() {
                        out.push(Symbol {
                            text: name,
                            line: i,
                            level: level.min(3),
                            kind,
                        });
                    }
                }
            }
            Language::Python => {
                let body = trimmed.strip_prefix("async ").unwrap_or(trimmed);
                for (kw, kind) in [("def ", SymKind::Function), ("class ", SymKind::Class)] {
                    if let Some(rest) = body.strip_prefix(kw) {
                        let name = ident_before(rest, '(');
                        out.push(Symbol {
                            text: name,
                            line: i,
                            level: level.min(6),
                            kind,
                        });
                        break;
                    }
                }
            }
            Language::JavaScript | Language::TypeScript => {
                let body = trimmed
                    .strip_prefix("export default ")
                    .or_else(|| trimmed.strip_prefix("export "))
                    .unwrap_or(trimmed);
                let body = body.strip_prefix("async ").unwrap_or(body);
                let mut found = None;
                if let Some(r) = body.strip_prefix("function ") {
                    found = Some((SymKind::Function, ident_before(r, '(')));
                } else if let Some(r) = body.strip_prefix("class ") {
                    found = Some((SymKind::Class, ident_before(r, ' ')));
                } else if let Some(r) = body.strip_prefix("interface ") {
                    found = Some((SymKind::Trait, ident_before(r, ' ')));
                } else if let Some(r) = body.strip_prefix("type ") {
                    found = Some((SymKind::Trait, ident_before(r, '=')));
                } else if let Some(r) = body.strip_prefix("const ") {
                    let name = ident_before(r, '=');
                    if body.contains("=>") || body.contains("function") {
                        found = Some((SymKind::Function, name));
                    }
                }
                if let Some((kind, name)) = found {
                    if !name.is_empty() {
                        out.push(Symbol {
                            text: name,
                            line: i,
                            level: (level + 1).min(4),
                            kind,
                        });
                    }
                }
            }
            Language::C | Language::Cpp => {
                let skip = ["if", "for", "while", "switch", "return", "else", "do", "case", "catch"];
                if line.contains('(') && (line.ends_with('{') || line.contains(") {")) {
                    let name = ident_before(trimmed, '(');
                    let name = name.rsplit("::").next().unwrap_or("").to_string();
                    if !name.is_empty() && !skip.contains(&name.as_str()) {
                        out.push(Symbol {
                            text: name,
                            line: i,
                            level: level.min(3),
                            kind: SymKind::Function,
                        });
                    }
                } else if let Some(r) = trimmed.strip_prefix("class ").or_else(|| trimmed.strip_prefix("struct ")) {
                    let name = ident_before(r, ' ');
                    out.push(Symbol {
                        text: name,
                        line: i,
                        level: level.min(3),
                        kind: SymKind::Class,
                    });
                }
            }
            Language::Toml | Language::Ini => {
                if trimmed.starts_with('[') && trimmed.ends_with(']') {
                    out.push(Symbol {
                        text: trimmed.trim_matches(['[', ']']).to_string(),
                        line: i,
                        level: 0,
                        kind: SymKind::Section,
                    });
                }
            }
            Language::Yaml => {
                if indent == 0 && !trimmed.starts_with('#') && !trimmed.starts_with('-') {
                    if let Some(colon) = trimmed.find(':') {
                        out.push(Symbol {
                            text: trimmed[..colon].trim().to_string(),
                            line: i,
                            level: 0,
                            kind: SymKind::Key,
                        });
                    }
                }
            }
            Language::Json => {
                if trimmed.starts_with('"') && trimmed.contains("\":") {
                    let key = trimmed
                        .trim_start_matches('"')
                        .split("\":")
                        .next()
                        .unwrap_or("")
                        .to_string();
                    if indent <= 4 {
                        out.push(Symbol {
                            text: key,
                            line: i,
                            level: indent / 2,
                            kind: SymKind::Key,
                        });
                    }
                }
            }
            Language::Shell | Language::Batch => {
                if (line.contains("() {") || trimmed.starts_with("function ")) && !trimmed.starts_with('#') {
                    let name = ident_before(trimmed.trim_start_matches("function "), '(');
                    if !name.is_empty() {
                        out.push(Symbol {
                            text: name,
                            line: i,
                            level: 0,
                            kind: SymKind::Function,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    // Rust/JS nesting: bump level by brace depth of the declaration line
    if matches!(lang, Language::Rust | Language::JavaScript | Language::TypeScript) {
        let mut depth = 0i32;
        let mut sym_iter = out.iter_mut().peekable();
        let mut next_line = sym_iter.peek().map(|s| s.line);
        for (i, start) in starts.iter().enumerate() {
            let end = starts.get(i + 1).copied().unwrap_or(text.len());
            let line = &text[*start..end];
            if next_line == Some(i) {
                if let Some(sym) = sym_iter.next() {
                    sym.level = (depth.max(0) as usize + if sym.kind == SymKind::Function { 1 } else { 0 }).min(5);
                }
                next_line = sym_iter.peek().map(|s| s.line);
            }
            for c in line.chars() {
                if c == '{' {
                    depth += 1;
                } else if c == '}' {
                    depth = (depth - 1).max(0);
                }
            }
        }
    }

    out
}