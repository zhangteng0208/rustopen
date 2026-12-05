use crate::folds::FoldState;
use crate::lang::Language;
use crate::outline::Symbol;
use std::path::PathBuf;

/// 保存时使用的编码。读取时由 BOM / 内容判定，状态栏与「格式」菜单都读这个字段。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

impl Encoding {
    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
        }
    }

    pub fn encode(self, text: &str) -> Vec<u8> {
        match self {
            Encoding::Utf8 => text.as_bytes().to_vec(),
            Encoding::Utf8Bom => {
                let mut v = vec![0xEF, 0xBB, 0xBF];
                v.extend_from_slice(text.as_bytes());
                v
            }
            Encoding::Utf16Le => {
                let mut v = vec![0xFF, 0xFE];
                for u in text.encode_utf16() {
                    v.extend_from_slice(&u.to_le_bytes());
                }
                v
            }
            Encoding::Utf16Be => {
                let mut v = vec![0xFE, 0xFF];
                for u in text.encode_utf16() {
                    v.extend_from_slice(&u.to_be_bytes());
                }
                v
            }
        }
    }
}

/// 换行符。状态栏显示，也用于「格式 → 换行符」转换。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Eol {
    Crlf,
    Lf,
    Cr,
}

impl Eol {
    pub fn label(self) -> &'static str {
        match self {
            Eol::Crlf => "CRLF",
            Eol::Lf => "LF",
            Eol::Cr => "CR",
        }
    }

    /// 状态栏里 Notepad3 风格的全称。
    pub fn describe(self) -> &'static str {
        match self {
            Eol::Crlf => "Windows (CRLF)",
            Eol::Lf => "Unix (LF)",
            Eol::Cr => "Macintosh (CR)",
        }
    }

    /// 只看第一个换行符就能判定，O(1) 起步、最多扫一遍。
    pub fn detect(text: &str) -> Self {
        let b = text.as_bytes();
        for i in 0..b.len() {
            match b[i] {
                b'\r' => {
                    return if b.get(i + 1) == Some(&b'\n') {
                        Eol::Crlf
                    } else {
                        Eol::Cr
                    }
                }
                b'\n' => return Eol::Lf,
                _ => {}
            }
        }
        Eol::Lf
    }

    /// 一次性把全文换成目标换行符（先归一化到 LF 再展开）。
    pub fn apply(self, text: &str) -> String {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        match self {
            Eol::Lf => normalized,
            Eol::Crlf => normalized.replace('\n', "\r\n"),
            Eol::Cr => normalized.replace('\n', "\r"),
        }
    }
}

pub struct Document {
    pub path: Option<PathBuf>,
    pub title: String,
    pub text: String,
    pub lang: Language,
    pub revision: u64,
    pub folds: FoldState,
    pub outline: Vec<Symbol>,
    pub dirty: bool,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub preview: bool,
    pub goto: Option<usize>,
    pub note: Option<String>,
    pub encoding: Encoding,
    pub eol: Eol,
}

impl Document {
    pub fn untitled(n: usize) -> Self {
        Self {
            path: None,
            title: format!("未命名-{n}"),
            text: String::new(),
            lang: Language::Plain,
            revision: 1,
            folds: FoldState::default(),
            outline: Vec::new(),
            dirty: false,
            cursor_line: 0,
            cursor_col: 0,
            preview: false,
            goto: None,
            note: None,
            encoding: Encoding::Utf8,
            eol: Eol::Lf,
        }
    }

    pub fn open(path: PathBuf) -> std::io::Result<Self> {
        let bytes = std::fs::read(&path)?;
        if bytes.iter().take(8192).any(|b| *b == 0) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "这是二进制文件，未以文本方式打开",
            ));
        }
        let mut note = None;
        let (text, encoding) = decode(&bytes);
        if encoding != Encoding::Utf8 {
            note = Some(format!("以 {} 编码读取", encoding.label()));
        }
        let lang = Language::from_path(&path);
        let eol = Eol::detect(&text);
        let title = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string());
        let mut doc = Self {
            path: Some(path),
            title,
            text,
            lang,
            revision: 1,
            folds: FoldState::default(),
            outline: Vec::new(),
            dirty: false,
            cursor_line: 0,
            cursor_col: 0,
            preview: lang.is_markdown(),
            goto: None,
            note,
            encoding,
            eol,
        };
        doc.folds.recompute(&doc.text, doc.lang);
        doc.outline = crate::outline::extract(&doc.text, doc.lang);
        Ok(doc)
    }

    pub fn blank_with(lang: Language) -> Self {
        let mut d = Self::untitled(1);
        d.lang = lang;
        d.preview = lang.is_markdown();
        d
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        match &self.path {
            Some(p) => {
                let bytes = self.encoding.encode(&self.text);
                std::fs::write(p, bytes)?;
                self.dirty = false;
                Ok(())
            }
            None => Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "还没有选择保存位置",
            )),
        }
    }

    pub fn save_to(&mut self, path: PathBuf) -> std::io::Result<()> {
        let bytes = self.encoding.encode(&self.text);
        std::fs::write(&path, bytes)?;
        self.title = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string());
        self.lang = Language::from_path(&path);
        self.path = Some(path);
        self.dirty = false;
        self.note = None;
        self.folds.recompute(&self.text, self.lang);
        Ok(())
    }

    pub fn reload(&mut self) -> std::io::Result<()> {
        if let Some(p) = self.path.clone() {
            let fresh = Self::open(p)?;
            let cursor = self.goto;
            *self = fresh;
            self.goto = cursor;
        }
        Ok(())
    }

    pub fn set_language(&mut self, lang: Language) {
        self.lang = lang;
        self.preview = lang.is_markdown();
        self.folds.recompute(&self.text, self.lang);
        self.outline = crate::outline::extract(&self.text, self.lang);
        self.revision += 1;
    }

    pub fn on_text_changed(&mut self) {
        self.dirty = true;
        self.revision = self.revision.wrapping_add(1);
        self.eol = Eol::detect(&self.text);
        self.folds.recompute(&self.text, self.lang);
        self.outline = crate::outline::extract(&self.text, self.lang);
    }

    pub fn line_start_offset(&self, line: usize) -> usize {
        let starts = crate::folds::line_starts(&self.text);
        starts.get(line).copied().unwrap_or(self.text.len())
    }

    pub fn line_of_offset(&self, offset: usize) -> usize {
        crate::folds::line_starts(&self.text)
            .partition_point(|s| *s <= offset)
            .saturating_sub(1)
    }

    pub fn display_name(&self) -> String {
        if self.dirty {
            format!("● {}", self.title)
        } else {
            self.title.clone()
        }
    }

    pub fn path_label(&self) -> String {
        self.path
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| "尚未保存".to_string())
    }

    pub fn line_count(&self) -> usize {
        if self.text.is_empty() {
            1
        } else {
            self.text.matches('\n').count() + usize::from(!self.text.ends_with('\n'))
        }
    }

    pub fn char_count(&self) -> usize {
        self.text.chars().count()
    }

    pub fn byte_len(&self) -> usize {
        self.text.len()
    }

    pub fn outline(&self) -> Vec<crate::outline::Symbol> {
        crate::outline::extract(&self.text, self.lang)
    }

    /// 「格式 → 换行符」：把全文换成目标换行符，并记为脏。
    pub fn convert_eol(&mut self, eol: Eol) {
        if eol == self.eol {
            return;
        }
        self.text = eol.apply(&self.text);
        self.eol = eol;
        self.dirty = true;
        self.revision = self.revision.wrapping_add(1);
        self.folds.recompute(&self.text, self.lang);
        self.outline = crate::outline::extract(&self.text, self.lang);
    }

    /// 「格式 → 编码」：切换保存时写出的编码（UTF-8 与 UTF-8 BOM 互切）。
    pub fn set_encoding(&mut self, encoding: Encoding) {
        if encoding == self.encoding {
            return;
        }
        self.encoding = encoding;
        self.dirty = true;
    }
}

fn decode(bytes: &[u8]) -> (String, Encoding) {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return (
            String::from_utf8_lossy(&bytes[3..]).to_string(),
            Encoding::Utf8Bom,
        );
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return (String::from_utf16_lossy(&units), Encoding::Utf16Le);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return (String::from_utf16_lossy(&units), Encoding::Utf16Be);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => (s.to_string(), Encoding::Utf8),
        Err(_) => (String::from_utf8_lossy(bytes).to_string(), Encoding::Utf8),
    }
}