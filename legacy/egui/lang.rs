use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    Plain,
    Rust,
    Python,
    JavaScript,
    TypeScript,
    C,
    Cpp,
    Json,
    Toml,
    Yaml,
    Ini,
    Markdown,
    Html,
    Css,
    Shell,
    Sql,
    Xml,
    Batch,
}

impl Language {
    pub fn from_path(path: &Path) -> Self {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let ext = path
            .extension()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "rs" => Self::Rust,
            "py" | "pyw" | "pyi" => Self::Python,
            "js" | "mjs" | "cjs" | "jsx" => Self::JavaScript,
            "ts" | "tsx" | "mts" | "cts" => Self::TypeScript,
            "c" | "h" => Self::C,
            "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => Self::Cpp,
            "json" | "jsonc" | "json5" => Self::Json,
            "toml" => Self::Toml,
            "yaml" | "yml" => Self::Yaml,
            "ini" | "cfg" | "conf" | "properties" | "editorconfig" => Self::Ini,
            "md" | "markdown" | "mdown" | "mkd" => Self::Markdown,
            "html" | "htm" => Self::Html,
            "css" | "scss" | "less" => Self::Css,
            "sh" | "bash" | "zsh" | "fish" => Self::Shell,
            "sql" => Self::Sql,
            "xml" | "svg" | "xaml" | "plist" => Self::Xml,
            "bat" | "cmd" => Self::Batch,
            _ => {
                if name == "dockerfile" || name == "makefile" || name == "cmakelists.txt" {
                    Self::Shell
                } else if name.starts_with(".env") || name == ".gitignore" || name == ".gitattributes" {
                    Self::Ini
                } else {
                    Self::Plain
                }
            }
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "纯文本",
            Self::Rust => "Rust",
            Self::Python => "Python",
            Self::JavaScript => "JavaScript",
            Self::TypeScript => "TypeScript",
            Self::C => "C",
            Self::Cpp => "C++",
            Self::Json => "JSON",
            Self::Toml => "TOML",
            Self::Yaml => "YAML",
            Self::Ini => "INI / 配置",
            Self::Markdown => "Markdown",
            Self::Html => "HTML",
            Self::Css => "CSS",
            Self::Shell => "Shell",
            Self::Sql => "SQL",
            Self::Xml => "XML",
            Self::Batch => "Batch",
        }
    }

    pub fn is_markdown(self) -> bool {
        matches!(self, Self::Markdown)
    }

    pub fn is_code(self) -> bool {
        matches!(
            self,
            Self::Rust
                | Self::Python
                | Self::JavaScript
                | Self::TypeScript
                | Self::C
                | Self::Cpp
                | Self::Html
                | Self::Css
                | Self::Shell
                | Self::Sql
                | Self::Xml
                | Self::Batch
        )
    }

    pub fn has_braces(self) -> bool {
        matches!(
            self,
            Self::Rust
                | Self::Python
                | Self::JavaScript
                | Self::TypeScript
                | Self::C
                | Self::Cpp
                | Self::Json
                | Self::Css
                | Self::Shell
                | Self::Sql
        )
    }

    pub fn all() -> &'static [Language] {
        &[
            Self::Rust,
            Self::Python,
            Self::JavaScript,
            Self::TypeScript,
            Self::C,
            Self::Cpp,
            Self::Json,
            Self::Toml,
            Self::Yaml,
            Self::Ini,
            Self::Markdown,
            Self::Html,
            Self::Css,
            Self::Shell,
            Self::Sql,
            Self::Xml,
            Self::Batch,
            Self::Plain,
        ]
    }
}

pub fn keywords(lang: Language) -> &'static [&'static str] {
    match lang {
        Language::Rust => &[
            "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
            "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod",
            "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super",
            "trait", "true", "type", "unsafe", "use", "where", "while", "yield", "macro_rules",
        ],
        Language::Python => &[
            "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
            "elif", "else", "except", "False", "finally", "for", "from", "global", "if", "import",
            "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return",
            "True", "try", "while", "with", "yield", "self", "match", "case",
        ],
        Language::JavaScript | Language::TypeScript => &[
            "async", "await", "break", "case", "catch", "class", "const", "continue", "debugger",
            "default", "delete", "do", "else", "enum", "export", "extends", "false", "finally",
            "for", "from", "function", "get", "if", "implements", "import", "in", "instanceof",
            "interface", "let", "new", "null", "of", "return", "set", "static", "super", "switch",
            "this", "throw", "true", "try", "type", "typeof", "undefined", "var", "void", "while",
            "with", "yield", "namespace", "declare", "readonly", "public", "private", "protected",
            "abstract",
        ],
        Language::C | Language::Cpp => &[
            "auto", "break", "case", "catch", "char", "class", "const", "constexpr", "continue",
            "default", "delete", "do", "double", "else", "enum", "explicit", "extern", "false",
            "float", "for", "friend", "goto", "if", "inline", "int", "long", "namespace", "new",
            "noexcept", "nullptr", "operator", "private", "protected", "public", "register",
            "return", "short", "signed", "sizeof", "static", "struct", "switch", "template",
            "this", "throw", "true", "try", "typedef", "typename", "union", "unsigned", "using",
            "virtual", "void", "volatile", "while", "override", "final",
        ],
        Language::Shell => &[
            "if", "then", "else", "elif", "fi", "for", "while", "do", "done", "case", "esac",
            "function", "in", "select", "until", "time", "coproc", "return", "exit", "export",
            "local", "readonly", "declare", "unset", "shift", "source", "alias", "echo", "cd",
            "set", "trap", "eval", "exec", "test",
        ],
        Language::Sql => &[
            "select", "from", "where", "insert", "into", "values", "update", "set", "delete",
            "create", "table", "alter", "drop", "index", "view", "join", "left", "right",
            "inner", "outer", "on", "group", "by", "order", "having", "limit", "offset", "as",
            "and", "or", "not", "null", "is", "in", "between", "like", "distinct", "union",
            "all", "case", "when", "then", "else", "end", "primary", "key", "foreign",
            "references", "default", "unique", "check", "constraint", "begin", "commit",
            "rollback", "with", "returning", "exists", "asc", "desc",
        ],
        Language::Css => &[
            "important", "media", "supports", "keyframes", "font-face", "import", "charset",
            "root", "not", "and", "or", "only", "screen", "print", "hover", "focus", "active",
            "before", "after", "nth-child", "not", "is", "where", "has", "var", "calc",
        ],
        Language::Batch => &[
            "echo", "set", "if", "else", "for", "in", "do", "goto", "call", "exit", "rem",
            "shift", "pushd", "popd", "cd", "md", "rd", "del", "copy", "move", "ren", "start",
            "setlocal", "endlocal", "enabledelayedexpansion",
        ],
        _ => &[],
    }
}

pub fn types(lang: Language) -> &'static [&'static str] {
    match lang {
        Language::Rust => &[
            "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128",
            "usize", "f32", "f64", "bool", "char", "str", "String", "Vec", "Option", "Result",
            "Box", "Rc", "Arc", "Cell", "RefCell", "HashMap", "HashSet", "BTreeMap", "BTreeSet",
            "Path", "PathBuf", "Cow", "Some", "None", "Ok", "Err",
        ],
        Language::Python => &[
            "str", "int", "float", "bool", "list", "dict", "set", "tuple", "bytes", "object",
            "Exception", "ValueError", "TypeError", "KeyError", "IndexError", "Any", "Optional",
            "List", "Dict", "Tuple", "Set",
        ],
        Language::JavaScript | Language::TypeScript => &[
            "string", "number", "boolean", "any", "unknown", "never", "void", "object", "bigint",
            "symbol", "Array", "Promise", "Map", "Set", "Date", "RegExp", "Error", "Record",
            "Partial", "Readonly",
        ],
        Language::C | Language::Cpp => &[
            "int", "char", "short", "long", "float", "double", "void", "bool", "size_t", "ssize_t",
            "uint8_t", "uint16_t", "uint32_t", "uint64_t", "int8_t", "int16_t", "int32_t",
            "int64_t", "string", "vector", "map", "unordered_map", "unique_ptr", "shared_ptr",
        ],
        _ => &[],
    }
}

pub fn line_comment(lang: Language) -> &'static str {
    match lang {
        Language::Rust
        | Language::JavaScript
        | Language::TypeScript
        | Language::C
        | Language::Cpp
        | Language::Css => "//",
        Language::Python | Language::Toml | Language::Yaml | Language::Shell | Language::Ini => "#",
        Language::Sql => "--",
        Language::Batch => "::",
        _ => "",
    }
}

pub fn code_fence_language(tag: &str) -> Language {
    let tag = tag.trim().to_ascii_lowercase();
    match tag.as_str() {
        "rust" | "rs" => Language::Rust,
        "python" | "py" => Language::Python,
        "js" | "javascript" => Language::JavaScript,
        "ts" | "typescript" => Language::TypeScript,
        "c" => Language::C,
        "cpp" | "c++" => Language::Cpp,
        "json" | "jsonc" => Language::Json,
        "toml" => Language::Toml,
        "yaml" | "yml" => Language::Yaml,
        "ini" | "conf" => Language::Ini,
        "html" => Language::Html,
        "css" => Language::Css,
        "sh" | "bash" | "shell" => Language::Shell,
        "sql" => Language::Sql,
        "xml" => Language::Xml,
        "bat" | "batch" => Language::Batch,
        _ => Language::Plain,
    }
}