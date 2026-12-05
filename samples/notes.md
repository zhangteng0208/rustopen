# RustOpen 演示文档

RustOpen 是一个用 **Rust + GPUI Kit** 写的 Windows 桌面文本 / 代码阅读器，主打轻、快、无 Electron。

## 主要能力

- 打开代码、配置、JSON、Markdown、YAML、TOML、INI、HTML、SQL、Shell 等文本文件，也能直接看图片
- 语法高亮：由 tree-sitter 解析，关键字、类型、字符串、数字、注释、函数各有配色
- 代码折叠：花括号区域、Markdown 标题、缩进块，菜单「编辑 → 折叠全部 / 展开全部」一键折叠
- Markdown 双栏：左边源码，右边实时渲染，支持表格、代码块、引用
- 设置面板：界面主题、代码字体、字号、行号、代码配色、图片背景都能即时改
- 资源管理器右键「用 RustOpen 打开」

## 几个可以试的动作

| 功能 | 位置 | 说明 |
| --- | --- | --- |
| 折叠全部 | 菜单「编辑 → 折叠全部」 | 只折叠有折叠点的区域，再点「展开全部」还原 |
| 设置 | 菜单「视图 → 设置…」或 `Ctrl+,` | 改完即时生效，写入 `%APPDATA%\RustOpen\settings.json` |
| 图片预览 | 打开 png / jpg | 背景可换成棋盘格或深色画布 |
| 另存为 | `Ctrl+Shift+S` | 写盘后自动换语言高亮 |

## 代码块渲染

```rust
fn main() {
    let board = TaskBoard::new();
    println!("{} 个待办", board.pending().len());
}
```

```json
{ "theme": "light", "accent": "vermilion", "folds": true }
```

## 一段较长的引用

> 把复杂留在实现里，把简单留给使用者。

- 字体默认 Consolas 13px，可在设置里换成本机任意等宽字体
- 代码配色有四套：暖白、Solarized Light、GitHub Light、高对比
- 深色界面下会自动切到深色变体

