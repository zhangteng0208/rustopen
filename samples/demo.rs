//! RustOpen 演示文件 —— 语法高亮 / 折叠 / 大纲示例
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct Task {
    pub id: u64,
    pub title: String,
    pub done: bool,
}

impl Task {
    pub fn new(id: u64, title: impl Into<String>) -> Self {
        Self {
            id,
            title: title.into(),
            done: false,
        }
    }

    /// 切换完成状态
    pub fn toggle(&mut self) -> bool {
        self.done = !self.done;
        self.done
    }
}

/// 简单的任务清单
pub struct TaskBoard {
    tasks: HashMap<u64, Task>,
    next_id: u64,
}

impl TaskBoard {
    pub fn new() -> Self {
        Self {
            tasks: HashMap::new(),
            next_id: 1,
        }
    }

    pub fn add(&mut self, title: &str) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.tasks.insert(id, Task::new(id, title));
        id
    }

    pub fn complete(&mut self, id: u64) {
        if let Some(t) = self.tasks.get_mut(&id) {
            t.toggle();
        }
    }

    pub fn pending(&self) -> Vec<&Task> {
        let mut v: Vec<&Task> = self.tasks.values().filter(|t| !t.done).collect();
        v.sort_by_key(|t| t.id);
        v
    }
}

fn main() {
    let mut board = TaskBoard::new();
    board.add("读懂 RustOpen 的折叠实现");
    board.add("打开一个 JSON 配置文件看看高亮");
    board.add("把 Markdown 预览分割窗口拉宽一点");

    for t in board.pending() {
        println!("#{} {}", t.id, t.title);
    }

    let raw = r#"原始字符串里的 "引号" 不会打断高亮"#;
    let bytes = b"byte string";
    println!("{raw} {:?} {}", bytes, '字');

    let closures: Vec<i32> = (0..5).map(|n| n * n).collect();
    println!("{closures:?}");
}