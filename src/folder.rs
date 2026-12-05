//! 目录树：把磁盘目录摊平成一串带缩进的行，交给界面直接渲染。
//!
//! 这里刻意不依赖 GPUI：扫描与折叠是纯逻辑，方便单测，也方便以后换成后台扫描。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 6;
const MAX_ENTRIES: usize = 4000;
const SKIP: [&str; 6] = ["target", ".git", "node_modules", ".idea", "dist", ".next"];

/// 目录树里的一行。`depth` 决定缩进，`dir` 决定点下去是展开还是打开。
#[derive(Clone, Debug)]
pub struct FolderEntry {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub dir: bool,
}

/// 一个已展开的目录。`collapsed` 记录被收起的子目录。
#[derive(Debug)]
pub struct FolderTree {
    pub root: PathBuf,
    pub name: String,
    pub entries: Vec<FolderEntry>,
    pub collapsed: HashSet<PathBuf>,
}

impl FolderTree {
    pub fn new(root: &Path) -> Self {
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| root.display().to_string());
        let entries = build_entries(&root);
        Self {
            root,
            name,
            entries,
            collapsed: HashSet::new(),
        }
    }

    /// 折叠/展开一个子目录，返回操作后它是否处于折叠状态。
    pub fn toggle(&mut self, path: &Path) -> bool {
        if self.collapsed.remove(path) {
            false
        } else {
            self.collapsed.insert(path.to_path_buf());
            true
        }
    }

    /// 当前应该显示的行：折叠目录的子项被跳过。
    pub fn visible(&self) -> Vec<FolderEntry> {
        let mut out = Vec::new();
        let mut hidden_below: Option<usize> = None;
        for entry in &self.entries {
            if let Some(depth) = hidden_below {
                if entry.depth > depth {
                    continue;
                }
                hidden_below = None;
            }
            if entry.dir && self.collapsed.contains(&entry.path) {
                hidden_below = Some(entry.depth);
            }
            out.push(entry.clone());
        }
        out
    }

    pub fn truncated(&self) -> bool {
        self.entries.len() >= MAX_ENTRIES
    }
}

/// 深度优先展开：目录在前、同层按名称排序。
pub fn build_entries(root: &Path) -> Vec<FolderEntry> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<FolderEntry>) {
        if depth > MAX_DEPTH || out.len() >= MAX_ENTRIES {
            return;
        }
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        let mut items: Vec<_> = read.flatten().collect();
        items.sort_by_key(|item| {
            let is_dir = item.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
            (!is_dir, item.file_name().to_string_lossy().to_lowercase())
        });
        for item in items {
            if out.len() >= MAX_ENTRIES {
                return;
            }
            let name = item.file_name().to_string_lossy().to_string();
            let is_dir = item.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
            if is_dir && SKIP.contains(&name.as_str()) {
                continue;
            }
            let path = item.path();
            out.push(FolderEntry {
                path: path.clone(),
                name,
                depth,
                dir: is_dir,
            });
            if is_dir {
                walk(&path, depth + 1, out);
            }
        }
    }

    let mut out = Vec::new();
    walk(root, 0, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(tag: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        std::env::temp_dir().join(format!("rustopen-folder-{tag}-{stamp}"))
    }

    #[test]
    fn skips_heavy_dirs_and_orders_dirs_first() {
        let root = temp_root("scan");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("target")).unwrap();
        std::fs::write(root.join("a.txt"), "a").unwrap();
        std::fs::write(root.join("src").join("main.rs"), "fn main() {}").unwrap();
        std::fs::write(root.join("target").join("junk.bin"), "x").unwrap();

        let entries = build_entries(&root);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"src"));
        assert!(names.contains(&"main.rs"));
        assert!(!names.contains(&"target"));

        let src = names.iter().position(|n| *n == "src").unwrap();
        let file = names.iter().position(|n| *n == "a.txt").unwrap();
        assert!(src < file);
        assert_eq!(
            entries.iter().find(|e| e.name == "main.rs").unwrap().depth,
            1
        );

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn collapse_hides_children_only() {
        let root = temp_root("fold");
        std::fs::create_dir_all(root.join("src").join("inner")).unwrap();
        std::fs::write(root.join("src").join("inner").join("deep.rs"), "").unwrap();
        std::fs::write(root.join("top.txt"), "").unwrap();

        let mut tree = FolderTree::new(&root);
        let src = tree
            .entries
            .iter()
            .find(|e| e.name == "src")
            .map(|e| e.path.clone())
            .unwrap();
        assert!(tree.toggle(&src));
        let names: Vec<String> = tree.visible().into_iter().map(|e| e.name).collect();
        assert!(names.contains(&"src".to_string()));
        assert!(!names.contains(&"inner".to_string()));
        assert!(names.contains(&"top.txt".to_string()));

        assert!(!tree.toggle(&src));
        assert!(tree.visible().iter().any(|e| e.name == "inner"));

        std::fs::remove_dir_all(&root).unwrap();
    }
}
