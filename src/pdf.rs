//! PDF 预览：调用 Windows 自带的 `Windows.Data.Pdf` 把页面渲染成 PNG。
//!
//! 为什么不引入 PDF 库：本项目离线构建，registry 里没有 pdfium/lopdf 之类的可用 crate；
//! Windows 10+ 自带的 WinRT PDF 渲染器质量足够，而且零额外体积。
//!
//! 渲染是 IO + CPU 密集的，调用方必须在后台线程里跑（见 `render`），渲染结果落到
//! `%APPDATA%\RustOpen\pdf-cache\<key>\page-001.png`，同一文件第二次打开直接复用缓存。

use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use windows::core::HSTRING;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

/// 每页渲染的目标宽度（像素）。1400 足够 150% 缩放下仍然清晰。
const RENDER_WIDTH: u32 = 1400;
/// 单个 PDF 最多渲染多少页，避免 1000 页文档把磁盘写满。
const MAX_PAGES: u32 = 60;

#[derive(Clone, Debug)]
pub struct RenderedPdf {
    /// (页面 PNG 路径, 宽, 高)
    pub pages: Vec<(PathBuf, u32, u32)>,
    pub page_count: u32,
}

impl RenderedPdf {
    pub fn truncated(&self) -> bool {
        self.page_count > self.pages.len() as u32
    }
}

/// 缓存键：路径 + 文件长度 + 修改时间。文件一变，缓存自然失效。
pub fn cache_key(path: &Path) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.to_string_lossy().to_lowercase().hash(&mut hasher);
    if let Ok(meta) = fs::metadata(path) {
        meta.len().hash(&mut hasher);
        if let Ok(modified) = meta.modified() {
            if let Ok(since) = modified.duration_since(UNIX_EPOCH) {
                since.as_secs().hash(&mut hasher);
            }
        }
    }
    format!("{:016x}", hasher.finish())
}

pub fn cache_dir(path: &Path) -> PathBuf {
    crate::paths::data_dir()
        .join("pdf-cache")
        .join(cache_key(path))
}

/// WinRT 的 `StorageFile` 不接受 `\\?\` 前缀（会报“指定的路径过长”），
/// 而 `canonicalize()` 在 Windows 上恰好会加上这个前缀，所以送进去之前要剥掉。
pub fn winrt_path(path: &Path) -> String {
    let text = path.to_string_lossy().to_string();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
}

/// 同步渲染（内部起线程初始化 COM，调用方应放在自己的后台线程里）。
pub fn render(path: &Path) -> Result<RenderedPdf, String> {
    let dir = cache_dir(path);
    let marker = dir.join("ok");
    if let Ok(text) = fs::read_to_string(&marker) {
        if let Ok(page_count) = text.trim().parse::<u32>() {
            let pages = collect_pages(&dir);
            if !pages.is_empty() {
                return Ok(RenderedPdf { pages, page_count });
            }
        }
    }

    let result = render_inner(path, &dir);
    match &result {
        Ok(rendered) => {
            let _ = fs::write(&marker, rendered.page_count.to_string());
        }
        Err(_) => {
            let _ = fs::remove_dir_all(&dir);
        }
    }
    result
}

fn collect_pages(dir: &Path) -> Vec<(PathBuf, u32, u32)> {
    let mut pages = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return pages;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        })
        .collect();
    files.sort();
    for file in files {
        let bytes = fs::read(&file).unwrap_or_default();
        let (w, h) = crate::io::image_dimensions(&bytes).unwrap_or((RENDER_WIDTH, RENDER_WIDTH));
        pages.push((file, w, h));
    }
    pages
}

fn render_inner(path: &Path, dir: &Path) -> Result<RenderedPdf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("创建缓存目录失败：{e}"))?;

    // 后台线程默认没有初始化 COM，WinRT 调用会返回 CO_E_NOTINITIALIZED。
    // WinRT 需要公寓初始化；CoInitializeEx 与 RoInitialize(RO_INIT_MULTITHREADED) 等价，
    // 但 ole32 的导入库由 windows-sys 自动链接，不依赖 SDK 里并不存在的 combase.lib。
    unsafe {
        let _ = CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32);
    }

    let result = render_pages(path, dir);
    unsafe { CoUninitialize() };
    result
}

fn render_pages(path: &Path, dir: &Path) -> Result<RenderedPdf, String> {
    let hpath = HSTRING::from(winrt_path(path));
    let file = StorageFile::GetFileFromPathAsync(&hpath)
        .and_then(|op| op.get())
        .map_err(|e| format!("打开 PDF 失败：{}", e.message()))?;
    let document = PdfDocument::LoadFromFileAsync(&file)
        .and_then(|op| op.get())
        .map_err(|e| format!("解析 PDF 失败：{}", e.message()))?;

    let page_count = document.PageCount().map_err(|e| e.message())?;
    if page_count == 0 {
        return Err("这个 PDF 没有任何页面".to_string());
    }

    let mut pages = Vec::new();
    for index in 0..page_count.min(MAX_PAGES) {
        let page = document.GetPage(index).map_err(|e| e.message())?;
        let stream = InMemoryRandomAccessStream::new().map_err(|e| e.message())?;
        let options = PdfPageRenderOptions::new().map_err(|e| e.message())?;
        let _ = options.SetDestinationWidth(RENDER_WIDTH);

        page.RenderWithOptionsToStreamAsync(&stream, &options)
            .and_then(|action| action.get())
            .map_err(|e| format!("渲染第 {} 页失败：{}", index + 1, e.message()))?;

        let size = stream.Size().map_err(|e| e.message())? as usize;
        if size == 0 {
            continue;
        }
        stream.Seek(0).map_err(|e| e.message())?;
        let input = stream.GetInputStreamAt(0).map_err(|e| e.message())?;
        let reader = DataReader::CreateDataReader(&input).map_err(|e| e.message())?;
        reader
            .LoadAsync(size as u32)
            .and_then(|op| op.get())
            .map_err(|e| e.message())?;
        let mut buffer = vec![0u8; size];
        reader.ReadBytes(&mut buffer).map_err(|e| e.message())?;

        let out = dir.join(format!("page-{:03}.png", index + 1));
        fs::write(&out, &buffer).map_err(|e| format!("写入页面缓存失败：{e}"))?;
        let (w, h) = crate::io::image_dimensions(&buffer).unwrap_or((RENDER_WIDTH, RENDER_WIDTH));
        pages.push((out, w, h));
    }

    if pages.is_empty() {
        return Err("PDF 渲染没有产出任何页面".to_string());
    }
    Ok(RenderedPdf { pages, page_count })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_key_changes_with_path() {
        let a = cache_key(Path::new("C:/docs/a.pdf"));
        let b = cache_key(Path::new("C:/docs/b.pdf"));
        assert_ne!(a, b);
        assert_eq!(a.len(), 16);
    }

    #[test]
    fn cache_key_is_stable_for_missing_file() {
        let key = cache_key(Path::new("C:/definitely/not/here.pdf"));
        assert_eq!(key, cache_key(Path::new("C:/DEFINITELY/not/here.pdf")));
    }

    #[test]
    fn winrt_path_strips_extended_prefix() {
        assert_eq!(
            winrt_path(Path::new(r"\\?\E:\docs\a.pdf")),
            r"E:\docs\a.pdf"
        );
        assert_eq!(
            winrt_path(Path::new(r"\\?\UNC\server\share\a.pdf")),
            r"\\server\share\a.pdf"
        );
        assert_eq!(winrt_path(Path::new(r"E:\docs\a.pdf")), r"E:\docs\a.pdf");
    }
}
