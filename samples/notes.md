# RustOpen 演示文档

RustOpen 是一个用 **Rust + GPUI Kit** 写的 Windows 桌面文本 / 代码阅读器。

## 主要能力

- 打开常见代码、配置、JSON、Markdown、YAML、TOML 与 SQL 等文本文件
- 直接预览图片与 PDF，支持缩放、滚动和同级图片切换
- 语法高亮：由 tree-sitter 解析，关键字、类型、字符串与注释各有配色
- 代码折叠：花括号区域、Markdown 标题与缩进块，可一键折叠 / 展开
- Markdown 双栏：左边源码，右边实时渲染，支持表格与代码块
- 设置面板：代码字体、字号、行号、代码配色与图片背景即时生效
- 资源管理器右键「用 RustOpen 打开」

## 几个可以试的动作

| 功能 | 位置 | 说明 |
| --- | --- | --- |
| 折叠全部 | 编辑 → 折叠全部 | 只折叠有折叠点的区域 |
| 设置 | 视图 → 设置… 或 `Ctrl+,` | 改完即时生效，自动保存 |
| 图片预览 | 打开 png / jpg | 可选棋盘格或深色画布 |
| 另存为 | `Ctrl+Shift+S` | 写盘后自动换语言高亮 |

## 代码块渲染

```rust
fn main() {
    let board = TaskBoard::new();
    println!("{} 个待办", board.pending().len());
}
```

```json
{ "code_theme": "dracula", "wrap": false }
```

## 一段较长的引用

> 把复杂留在实现里，把简单留给使用者。

- 默认代码字体 Consolas 13.5px，可换成任意本机等宽字体
- 提供八套代码配色，从暖白到 Dracula，随时切换
- 界面固定为 SpaceX 夜间设计，切换配色只影响代码高亮
