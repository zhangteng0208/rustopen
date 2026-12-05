# 参与 RustOpen

欢迎 issue 和 PR。这个项目的目标是「安静的工具」：界面只有一套中性灰加一个朱红强调色，不画阴影、不用渐变，功能想清楚再加，不加进来就不留半成品。

## 开发环境

- Windows 10 / 11
- Rust stable（`rustup default stable`，edition 2021）

```powershell
cargo test                                    # 85 个单元测试，应全绿
cargo build --release                         # 产物：target\release\rustopen.exe
.\target\release\rustopen.exe .\samples\demo.rs
```

`cargo run` 也可以，但单实例锁会让第二次 `cargo run` 把文件转发给已经在跑的窗口，调试时留意。

## 改动前先看一眼

| 想改的地方 | 先读 |
| --- | --- |
| 颜色、间距、窗口外框 | `src/look.rs`（色板集中在这里，改一处整体换肤） |
| 代码配色 | `src/codetheme.rs`（生成 Zed 兼容的 HighlightTheme JSON） |
| 编码 / 写盘 / 二进制嗅探 | `src/io.rs`（同目录临时文件 + 备份 + rename，失败要回滚） |
| 设置项 | `src/settings.rs`（新字段要有默认值和反序列化容错） |
| 右键菜单 / ProgID | `src/shellmenu.rs`（只写 HKCU，不碰 HKLM） |

## 提交约定

- 一个 PR 一件事。顺手重构单独开一个。
- commit message 用中文或英文都行，第一行说清「改了什么」，正文说「为什么」。
- 界面改动请附截图（浅色 / 深色各一张），截图脚本在 `tools\`：先 `target\release\rustopen.exe 文件`，再 `tools\shot.ps1 -Out 输出.png -PrintWindow`。
- 新依赖请说明为什么标准库或现有依赖做不到。

## 会被拒的情况

- 引入 Electron / WebView 之类的运行时，或把 exe 体积翻倍的重依赖
- 不跟随现有色板和排版的自定义样式
- 没有测试也没有说明的编码 / 写盘逻辑改动（这块坏一次就是用户文件丢失）