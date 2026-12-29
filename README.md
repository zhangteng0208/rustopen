<p align="center">
  <img src="brand/png/rustopen-128.png" width="96" height="96" alt="RustOpen">
</p>

<h1 align="center">RustOpen</h1>

<p align="center">
  打开所有日常文件：代码、配置、JSON、Markdown、图片 —— 一个窗口看完。
</p>

<p align="center">
  <a href="https://github.com/zhangteng0208/rustopen/releases/latest"><img src="https://img.shields.io/github/v/release/zhangteng0208/rustopen?color=D1441A&label=release" alt="release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/zhangteng0208/rustopen?color=D1441A" alt="license"></a>
  <a href="https://github.com/zhangteng0208/rustopen/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/zhangteng0208/rustopen/ci.yml?branch=main&label=build" alt="build"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-1E1F22" alt="platform">
  <img src="https://img.shields.io/badge/Rust-2021-1E1F22?logo=rust&logoColor=white" alt="rust">
  <img src="https://img.shields.io/badge/GPUI%20Kit-0.12-1E1F22" alt="gpui-kit">
</p>

## 下载

[**Releases →**](https://github.com/zhangteng0208/rustopen/releases/latest) 取 `rustopen.exe`（约 60 MB，Windows 10 / 11 x64）与同名 `.sha256` 校验文件，下载后双击即用：免安装、不依赖运行库、不联网。

想自己编也行，见 [构建与运行](#构建与运行)。

用 Rust + [GPUI Kit](https://gpui-kit.com) 写的 Windows 桌面文本 / 代码阅读器。打开代码、配置、JSON、Markdown、图片，都能高亮、折叠、预览，并有一套即时生效的设置面板。

![主界面](docs/ui-light.png)

> **改名说明（RustNote → RustOpen）**：程序名、exe 文件名、窗口标题、`%APPDATA%` 配置目录、资源管理器右键菜单、注册表键（`RustOpen.Document` / `Applications\rustopen.exe`）与图标资源已全部统一为 RustOpen。旧版写下的 `RustNote*` 注册表键在首次运行 `--register-shell` 或启动时会被自动清理；`%APPDATA%\RustNote\settings.json` 会在首次启动时自动搬到 `%APPDATA%\RustOpen\`。

## 功能

| 能力 | 说明 |
| --- | --- |
| 多格式打开 | 命令行参数、菜单「文件 → 打开文件…」、拖放文件进窗口、资源管理器右键「用 RustOpen 打开」 |
| 编码无损 | 识别 UTF-8 / UTF-8 BOM / UTF-16 LE / UTF-16 BE / GBK，按原编码与原换行符写回；解不出的字节按只读打开，不会写坏原文件 |
| 二进制拦截 | `.xlsx` / `.docx` / `.pptx` / 压缩包 / 可执行文件这类打开必是乱码的文件，先弹一句「无法以文本打开」：可以直接交给系统默认程序打开，也可以坚持「仍然以文本打开」按只读看内容 |
| 语法高亮 | tree-sitter：Rust / Python / JS / TS / HTML / CSS / Bash / TOML / YAML / Markdown / Json / C / C++ / C# / Go / Java / Lua / SQL / Make / CMake / Diff / Protobuf；文件名没有点扩展名时按结尾字母推断（`xxx通用版json` 也能高亮） |
| 自定义字体 | 设置 → 「字体目录」：选一个装着 .ttf/.otf 的文件夹（如 D:\MapleMono-NF-CN-unhinted），列出目录中的全部字体家族，每个家族选一个代表字重，不必把字体装进系统。可搜索并分别选择代码字体、界面字体；新增字体后打开设置或点「重新扫描」即可发现，重扫复用已载入文件，总预算 64 MiB |
| 代码折叠 | 花括号区域、Markdown 标题、缩进块；菜单「编辑 → 折叠全部 / 展开全部」 |
| 一键格式化 | 菜单「编辑 → 格式化」或 `Ctrl+Shift+F`（或 `Shift+Alt+F`）：把压成一行的 JSON / JSONC 重新缩进成多行，键顺序、数值、转义与注释原样保留，缩进宽度跟随设置里的 Tab 宽度；文件没有点扩展名（如 `xxx通用版json`）时按内容判断，`{` / `[` 开头即可格式化 |
| 查找替换 | `Ctrl+F` / `Ctrl+H` 面板：区分大小写、全词、上下跳转、单次替换与全部替换，状态显示第几行第几列 |
| 大纲侧栏 | 按语言抽取 Markdown 标题与代码符号，点击跳转 |
| Markdown 双栏 | 左源码右渲染，相对路径图片按文档所在目录解析，预览宽度可调、预览区有独立底色 |
| 图片预览 | png / jpg / jpeg / gif / webp / bmp / ico；`←/→` 切换同级目录下的上一张 / 下一张图片；滚轮上下滚动，`Shift+滚轮` 或触控板横向滚动，内容超出视口时显示可拖动的横向 / 纵向滚动条；`Ctrl+滚轮` 以视口中心为锚点连续缩放（10%–800%，向上滚放大），也支持菜单「视图 → 放大 / 缩小」、适应宽度与 1:1 重置；状态栏显示缩放比例与原始像素尺寸 |
| PDF 预览 | 用系统 `Windows.Data.Pdf` 在后台线程渲染，逐页纵向排列、滚轮滚动、Ctrl+滚轮缩放；结果缓存在 `%APPDATA%\RustOpen\pdf-cache`，二次打开秒开 |
| 文件夹浏览 | 拖一个目录进窗口或用「文件夹」按钮选择，左侧生成目录树（后台扫描、虚拟列表、可折叠、可按名称筛选，跳过 `target`/`.git`/`node_modules`）；`F5` 刷新，`F6` 聚焦目录后用方向键移动、`Enter` 打开、`←/→` 折叠展开、`Esc` 返回筛选框 |
| 文件对比 | `Ctrl+Alt+D`、命令面板「比较文件」或菜单「文件 → 比较文件…」：任一侧可选已打开标签的当前缓冲（含未保存修改）或磁盘文件，支持未保存缓冲对照同路径磁盘版本。独立只读工作区展示两侧行号与行内差异、增删统计及相同行数，可切换并排 / 统一 / 仅看差异；`F8` / `Shift+F8` 在差异间跳转，`Esc` 或「关闭对比」返回编辑。快照与源标签隔离，不会写回或改动任何源文档；单侧上限 8 MiB、两侧合计最多 200,000 行，结果完整计算后才显示 |
| 多标签 | 单行横向滚动，溢出时在标签下方显示独立滚动条（支持滚轮和拖动）；当前标签自动完整滚入视野；超长文件名省略并悬停显示完整路径；中键关闭、`Ctrl+W` 关闭、未保存标签带圆点；右键标签可复制已保存文档的完整路径（未命名空白标签置灰），或关闭当前、左侧、右侧及其他标签 |
| 键盘导航与命令面板 | `Ctrl+Shift+P` 搜索并执行命令或切换已打开标签；`Ctrl+Tab` / `Ctrl+Shift+Tab` 循环切换，`Alt+Left` 返回上一个访问的标签；切换时恢复各标签的选区。设置里的快捷键表与命令目录共用一份数据 |
| 操作反馈 | 保存、打开、格式化等反馈显示在右下角；点击浮条可查看本次运行的操作记录（含失败原因），记录跨提示自动消失保留 |
| 系统托盘 | 开启「关闭窗口时保留后台」后左键托盘图标显示/隐藏主窗口，右键可打开文件、进入设置或彻底退出；首次点击关闭按钮会提供取消 / 最小化到托盘 / 彻底退出三选并记住选择；退出前仍检查未保存内容 |
| 文档安全 | 关闭标签（包括右键批量关闭）/ 关闭窗口 / 退出时对未保存内容逐个确认（保存 / 不保存 / 取消）；批量关闭遇到未保存文件会暂停，取消后保留尚未关闭的标签；保存前检测磁盘是否被外部改动，避免静默覆盖；全部替换超量时先给出确认；批量替换保留在同一撤销栈中 |
| 会话恢复 | 记住上次打开的文件、活动标签、最近 12 个文件；文本标签恢复选区与滚动位置，图片和 PDF 恢复滚动位置；有改动的文本标签每两秒写入有界恢复副本，正常保存或主动放弃后清理；单实例运行，重复启动会把文件转发到已有窗口 |
| 外部修改 | 文件在别处被改动时标记「已在磁盘上修改」；有未保存修改时先提示保存或另存为，避免重新载入冲掉修改 |
| 自动保存 | 可配置间隔（默认关闭），只写已命名且有改动的文件 |
| 全局热键 | 设置里录制一个组合键（如 `Ctrl+Alt+R`），在文件管理器里选中文件后按下，直接用 RustOpen 打开；资源管理器优先走 `ShellWindows`，失败时回退 UI Automation；Arke 等第三方管理器靠地址栏面包屑 + 列表选中项识别 |
| 设为默认程序 | 设置 → 「文件与会话 → 默认程序」的「设为默认」（或 `Ctrl+Shift+D`）：把 `.rs` / `.md` / `.json` / `.toml` 等 37 个文本扩展名一次性关联到 RustOpen，双击即用本程序打开。`.html` / `.bat` / `.cmd` / `.ps1` 这类扩展名**不动**——双击脚本该执行、双击网页该开浏览器；想连它们一起接管用「含脚本/网页」按钮。执行时会顺手把历史版本可能占掉的这些默认值还原回去 |
| 设置面板 | 固定界面外观（SpaceX 夜间设计，无主题模式）、代码字体、字号、行号、自动换行、空白符、Tab 宽度、八套代码配色（带实景色板预览）、并排预览、大纲、图片背景、预览宽度、自动保存、会话恢复、全局热键、默认程序，改完即时生效 |
| 自动更新 | 设置 → 「更新」页手动检查并下载新版：直连 GitHub Releases（也可填自己的更新源），下载完校验 SHA-256 再落盘，替换前先把旧版存成 `rustopen.old.exe`，装失败可改回来。启动路径不发任何请求，默认关闭「启动时检查」，不破坏「不联网也能用」 |

### 界面

界面固定走 SpaceX 设计语言（`DESIGN-spacex.md`）：纯黑画布 `#000000`、微微抬起的近黑薄片 `#0A0A0A`、冷白 `#F0F0FA` 反白选中块（压黑字）、1px 发丝线 `#3A3A3F`、4px 圆角；不画阴影、不用模糊与渐变，强调色就是白本身。**界面主题模式已取消**：设置 →「外观」不再提供浅色 / 深色 / 品牌主题切换，只保留代码语法高亮配色；旧配置里残留的 `ui_theme` 会被忽略，也不再写回。

| 令牌 | 色值 | 用途 |
|---|---|---|
| `CANVAS_NIGHT` | `#000000` | 窗口画布、设置页底色与预览区外底色 |
| `CANVAS_NIGHT_SOFT` | `#0A0A0A` | 从画布上抬起的薄片：设置分组、列表行、幽灵胶囊 |
| `CANVAS_COOL` | `#F0F0FA` | 选中 / 反白控件底色，前景换 `INK` |
| `INK` / `INK_MUTE` | `#000000` / `#5A5A5F` | 冷白底上的主 / 次文字与勾选标记 |
| `ON_PRIMARY` / `ON_PRIMARY_MUTE` | `#FFFFFF` / `#F0F0FA` | 深色面上的主 / 次要文字与描边 |
| `HAIRLINE_ON_DARK` | `#3A3A3F` | 所有 1px 描边、分组分割线 |
| `ACCENT` / `ACCENT_FOREGROUND` | `#FFFFFF` / `#000000` | 全局强调色令牌；设置面板内的按钮改用描边幽灵胶囊 |

设置页版式：纯黑画布上居中一块最多 `904×720px`、4px 圆角、1px 发丝线描边的双栏面板。左栏宽 `216px`、底色 `#0A0A0A`，右侧用发丝线与正文隔开：顶部是 `RUSTOPEN / DESKTOP EDITOR` 字标与一条短白线，下方是 `01–07` 竖排编号导航，每项 44px 高；选中项整行冷白反白、黑字加粗，悬停的非选中项只提亮底色，栏底标有白点与 `SPACEX NIGHT`。右栏顶部报头由 10px 加粗面包屑 `RUSTOPEN / SETTINGS / 序号`、52px 英文大写标题（行高 56px）与冷白中文副标题组成，右上角是描边的「关闭 · ESC」幽灵胶囊。正文只构建当前页，非外观页在底栏上方独立滚动；分组仍是小号加粗眉题加近黑薄片，行间以发丝线分隔。

外观页为「左选色、右实景」双栏：左侧「代码配色 / 08 OPTIONS」列出八套 `CodeTheme`（暖白（默认）、Claude、Apple、SpaceX、DeepSeek、Solarized Light、GitHub Light、Dracula），每行带四色色条，选中整行反白并打勾；右侧 `LIVE PREVIEW` 显示当前配色名与一张 `main.rs` 代码卡片，关键字、字符串、数字、类型等由该套真实高亮主题着色，界面外壳和其余控件保持固定的 SpaceX 夜间配色。底栏高 64px，上沿发丝线：左边是白点与「改动即时生效 · 自动保存」，右边是「↑ ↓ 切换配色」提示、「恢复本页默认」文字按钮和描边的「完成」胶囊，悬停时才反白。整个设置面板不使用常驻的实心主按钮。

代码配色 `CodeTheme` 共八套，每套一份 `Palette`，始终按深色界面生成高亮主题。在外观页用方向键（↑ ↓ ← →）可循环切换配色并立即保存；其他页保留快捷键切页。切换只影响代码高亮与预览，不改界面主题、字体或原生窗口外框。

- **标题栏与菜单**：64px 自绘 SpaceX 夜间标题栏，取代原生标题栏。左侧是顶对齐的品牌锁定组合：38×38 的 **Rust Signal v1.0** 图标与右侧两行文本总高相等；文本内嵌 Inter 可变字体，首行 `RUSTOPEN` 为 27px / 27px 行高、800 ExtraBold 纯白，次行 `FILE WORKSPACE  /  DESKTOP` 为 9px / 11px 行高、600 SemiBold 冷白，两行左对齐、不依赖系统字体。品牌右侧是 `WORKSPACE` 分组下的「文件 / 编辑 / 视图」；菜单展开时整枚文字反白为冷白胶囊，下拉面板直接从对应菜单下方展开，每项左边是图标、右边是快捷键。右侧依次是 Lucide 放大镜圆钮（打开查找）、仅标 `SETTINGS` 的白描边胶囊和最小化 / 最大化·还原 / 关闭三枚圆形窗控；悬停时胶囊冷白反黑、圆钮提亮。空白处按住可拖动，双击在最大化与还原间切换，三个窗控沿用原生最小化、最大化/还原和关闭确认流程。窄窗口会按可用宽度收起搜索入口。
- **标签**：活动标签用 2px 纯白顶边表示，其余标签只靠底色深浅区分；关闭按钮 18×18，悬停才显底。新建的空白标签按 `空白-1`、`空白-2` 递增，关掉一个再新建不会重号。
- **状态栏**：左侧路径可截断，右侧用同一行的次要文字排 Ln/Col、行数、大小、编码、换行符、语言；未保存只在标签上留一个 6px 冷白圆点。
- **提示**：打开、保存、格式化的结果以右下角小浮层出现，6 秒后自动消失，不再挤占正文行高。
- **空状态**：没有打开任何文件时给出拖放提示与三个键帽（`Ctrl O` / `Ctrl N` / `Ctrl F`）。
- **自绘窗控**：标题栏使用透明扩展客户区，不显示系统标题文字和旧按钮；最大化后还原图标自动变为叠放双框，圆角与纯黑画布保持一致。
- **查找栏**：`Ctrl+F` 拉出的横向面板，输入框在左、`Aa` / `全词` / `上一个` / `下一个` / `替换` / `关闭` 在右，中间留白不堆控件。

固定的色板与窗口外框颜色都写在 `src/look.rs`，集中一处维护；界面外观不再随用户设置切换。

### 应用图标 · Rust Signal v1.0

![RustOpen · Rust Signal v1.0](brand/png/rustopen-128.png)

新图标采用深炭仪器面板、冷银花括号与 Signal Orange `#FE7715` 插入光标和右上信号点。面板四角透明，取代旧稿的不透明黑角；16 / 20 / 24px 使用加粗笔画、放宽留白的光学补偿母版。标题栏内嵌 38px RGBA PNG，任务栏、资源管理器、窗口与系统托盘共用内嵌的多尺寸 ICO（9 帧：16–256px）。全套 13 档 RGBA PNG、两份 SVG 母版、构建脚本与配色规范见 [brand/README.md](brand/README.md)。橙色只用于图标品牌资产，界面仍保持固定的 SpaceX 夜间色板。

### SpaceX 标题栏

![SpaceX 标题栏](docs/titlebar-spacex.png)

### Markdown 双栏

![Markdown](docs/ui-markdown.png)

### 图片预览

![图片预览](docs/ui-image.png)

### 设置面板

外观页固定为 SpaceX 夜间设计，只选代码语法高亮配色：

![设置 · 外观](docs/settings-appearance.png)

切到 Dracula 后，左侧选中行、右侧方案名、四色色样与 `main.rs` 实景预览一起更新，界面外壳仍是 SpaceX 夜间配色：

![设置 · 外观（Dracula 实景预览）](docs/settings-appearance-preview.png)

### 更新

设置 → 「更新」页：检查更新、下载、校验、重启安装一条龙，默认不联网。

![更新](docs/ui-update.png)

### 深色界面

![深色](docs/ui-dark.png)

## 快捷键

| 操作 | 快捷键 |
| --- | --- |
| 新建 | `Ctrl+N` |
| 打开 | `Ctrl+O` |
| 保存 | `Ctrl+S` |
| 另存为 | `Ctrl+Shift+S` |
| 关闭当前标签 | `Ctrl+W` |
| 查找 | `Ctrl+F` |
| 替换 | `Ctrl+H` |
| 查找框内跳下一个 / 上一个 | `Enter` / `Shift+Enter` |
| 查找框切到替换输入框 | `Ctrl+E` |
| 替换当前 / 全部替换 | `Ctrl+Enter` / `Ctrl+Shift+Enter` |
| 格式化（JSON / JSONC） | `Ctrl+Shift+F` / `Shift+Alt+F` |
| 重新载入 | `Ctrl+R` |
| 大纲 | `Ctrl+B` |
| 全局热键（在资源管理器里选中文件后按） | 设置面板里自定义，默认未启用 |
| Markdown 预览 | `Ctrl+Shift+V` |
| 文件对比 | `Ctrl+Alt+D`；对比中 `F8` / `Shift+F8` 跳转下一处 / 上一处 |
| 设为默认程序（接管文本扩展名） | `Ctrl+Shift+D` |
| 设置 | `Ctrl+,` |
| 命令与已打开标签 | `Ctrl+Shift+P`（输入 `>` 只搜索命令） |
| 下一个 / 上一个标签 | `Ctrl+Tab` / `Ctrl+Shift+Tab` |
| 返回上一个访问的标签 | `Alt+Left` |
| 关闭面板 / 取消对话框 | `Esc` |

## 命令

```powershell
rustopen [文件...]           # 打开文件；已有窗口时转发过去
rustopen --register-shell    # 注册右键菜单 + 打开方式 + 支持的类型
rustopen --unregister-shell  # 全部移除
rustopen --write-reg [路径]  # 只导出可合并的 .reg（UTF-16LE）
rustopen --associate .md     # 只关联一个扩展名
rustopen --doctor            # 打印注册状态与诊断
rustopen --dump-selection    # 打印资源管理器当前选中项（排查热键用）
rustopen --settings          # 启动后直接打开设置面板
rustopen --check-update      # 检查是否有新版本（只查不下）
rustopen --update            # 检查并安装新版本，成功后自动重启
rustopen --update-source URL # 临时指定更新源（也可在设置里改）
rustopen --version / --help
```

启动时会检查注册表里的 exe 路径：如果程序被移动过（旧路径已不存在），自动重写为当前路径，右键菜单不会静默失效。

## 设置

设置写在 `%APPDATA%\RustOpen\settings.json`（原子写入，写入前保留 `.bak`），也可以在界面里改：

```json
{
  "code_theme": "warm",
  "mono_font": "Consolas",
  "mono_size": 13.0,
  "ui_font": "Segoe UI",
  "ui_size": 14.0,
  "show_line_numbers": true,
  "tab_size": 4,
  "wrap": false,
  "show_whitespace": false,
  "image_backdrop": "plain",
  "outline_open": false,
  "preview_open": true,
  "preview_width": 560.0,
  "autosave_seconds": 0,
  "restore_session": true,
  "auto_reload": true,
  "hotkey": "ctrl+alt+r",
  "font_dir": "",
  "update_source": "",
  "update_on_start": false,
  "update_skipped": ""
}
```

- 界面外观固定，不再有 `ui_theme` 设置项；旧配置里残留的 `ui_theme` 会被忽略，下次保存时不再写回
- `code_theme`：`warm`（暖白，默认）/ `claude` / `apple` / `spacex` / `deepseek` / `solarized` / `git-hub`（GitHub Light）/ `dracula`；旧配置里的 `contrast` 按 `warm` 读回
- `mono_font`：本机任意等宽字体（设置面板列出等宽族，手改 JSON 可写任意已安装字体）
- `mono_size`：9–32，步进 0.5
- `image_backdrop`：`plain`（跟随编辑器底色）/ `checker` / `dark`
- `autosave_seconds`：0 关闭，最大 600
- `hotkey`：全局热键，写法如 `ctrl+alt+r`（必须含 ctrl / alt / win 之一），留空表示关闭；在设置面板里点「全局热键」按钮直接按键录制
- `update_source`：更新源的 URL，留空用内置的 GitHub Releases 地址；也可以指向自己的 `manifest.json`，字段见下
- `update_on_start`：启动时自动检查更新，默认 `false`（保持「不联网也能用」）
- `update_skipped`：你选择跳过的版本号，不再提示

### 更新源格式

内置地址返回 GitHub Releases API 的标准响应；自定义源只要给出这几项即可：

```json
{
  "version": "0.3.0",
  "url": "https://example.com/rustopen.exe",
  "sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
  "size": 60422656,
  "notes": "修了什么",
  "page": "https://example.com/releases/0.3.0"
}
```

`sha256` 也可以写成 `sidecar:<url>`，指向一个只放哈希的文本文件（GitHub Release 的 `*.exe.sha256` 就是这种）。版本号按语义比较，正式版高于同号预发布版；任何解析不出的版本号一律不触发安装。

配置文件坏了也不会启动失败：字段缺失走默认值，数值越界会被 `sanitize()` 夹紧，未知枚举回落到默认项，解析失败的原文件会备份成 `settings.json.bak`。

## 目录结构

```
src/
  main.rs            入口、命令行、单实例转发、窗口创建
  ui.rs              界面 chrome：菜单栏 / 标签 / 编辑器 / 预览 / 查找 / 大纲 / 状态栏 / 设置面板
  io.rs              编码与换行识别、原子写入、图片尺寸、二进制嗅探
  settings.rs        设置模型、读写、字体枚举
  codetheme.rs       八套代码配色，生成 Zed 兼容的 HighlightTheme JSON
  look.rs            固定的 SpaceX 界面色板（无主题模式）与原生窗口配色
  shellmenu.rs       右键菜单 / ProgID / 打开方式的注册、注销、导出 .reg、自愈
  search.rs          查找替换的纯逻辑（匹配、定位、替换全部）
  commands.rs        命令目录、搜索排序与可配置快捷键
  compare.rs         对比来源快照、无损解码与资源预算
  compare_ui.rs      只读对比工作区、来源选择、虚拟差异列表与差异导航
  diff.rs            行级 Myers 差异、公共前后缀裁剪与字符级强调
  workspace.rs       换行索引、编辑后行列定位、阅读位置与崩溃恢复草稿
  outline.rs         大纲抽取与行列换算
  folder.rs          目录树扫描、折叠状态与可见索引
  fileicon.rs        侧栏文件图标映射
  fonts.rs           从自定义目录加载字体
  image_view.rs      图片缩放、中心锚定、滚动范围与滚动条滑块几何
  hotkey.rs          全局热键与前台选中项获取
  pdf.rs             PDF 后台渲染与页面缓存
  tray.rs            系统托盘图标与菜单
  wake.rs            将已有窗口唤回前台
  session.rs         会话与最近文件
  single_instance.rs 单实例锁与文件转发队列
  update.rs          版本比较、更新源解析、WinHTTP 下载、SHA-256 校验、替换与回滚
  console.rs         CLI 输出（附到父控制台，避免 GUI 子系统丢 stdout）
  mdpaths.rs         Markdown 相对图片路径改写
  paths.rs / logging.rs  数据目录与文件日志（含 panic 记录）
legacy/
  egui/              早期 egui 版本源码（保留存档，不参与编译）
samples/             demo.rs / notes.md / config.json / script.py / app.toml
brand/               Rust Signal v1.0 图标：SVG 母版、PNG 各档导出、ICO、构建脚本与展示板
tools/               截图脚本（user32 合成窗口截图，开发时用）
docs/                界面截图
```

## 技术要点

- **编辑器**：`gpui_component::input::EditorState` + `Editor` 元素，语言通过 `.language("rust")` 交给 tree-sitter；文本变化走 `cx.subscribe(&editor, ...)` 监听 `InputEvent::Change`。
- **写盘安全**：先用 `io::decode` 判定编码与换行，保存时按同一组合 `io::encode` 回去；写盘走同目录临时文件 + 备份 + rename，失败回滚。任何解不出的内容都置只读，图片文档没有「保存」路径。
- **代码配色**：不是逐 token 手写颜色，而是生成一份 Zed 格式的 `HighlightTheme` JSON（`name / appearance / style.syntax.*`），反序列化后替换 `Theme::global_mut(cx).highlight_theme`，编辑器立即换色。
- **主题**：界面固定为深色 + SpaceX 色板，启动时由 `look::apply` 写入 GPUI 的 `Theme`；`Theme` 分 `colors` 与 `tokens` 两层，`Button::primary()` 读的是 `tokens.button_primary`，强调色要两层同时写。用户可选的只有 `code_theme`，只替换 `highlight_theme`。
- **设置面板**：`Label::new()` 的默认 id 是调用点位置（`CodeLocation`），同一处循环创建多个 Label 会撞 a11y id 直接 panic —— 循环里必须显式 `.id(ElementId::Name(...))`。
- **单实例**：`instance.lock` 以 `share_mode(0)` 打开，第二个进程打不开即判定已有实例；文件列表写入 `instance.inbox`，主窗口每 700ms 取走并打开。
- **折叠 / 高亮**：全部由 GPUI Kit 的编辑器组件承担，RustOpen 只负责按扩展名给语言名、按设置给字体与配色。
- **预览缓存**：Markdown 相对图片路径按字节线性扫描；改写后的预览正文按“原文 + 文档目录”缓存，正文或目录变化时才重建，避免每次重绘都改写并解析整篇文档。
- **大纲与目录树**：大纲项在解析时记录字节偏移，渲染时借用当前大纲直接读取，不再逐项重扫原文；目录树缓存规范化路径键和可见索引，界面用虚拟列表只构建视区内的行。
- **只读文件对比**：从编辑器或磁盘取得独立文本快照，纯 Rust 后台线程计算行差异与字符级强调，过期结果丢弃；行式虚拟列表只构建视区，源文档的编辑、保存状态和撤销栈不受影响。
- **字体目录**：只读字体头和名称表，按家族列出候选，选中时才载入完整字体；目录重扫时增量注册并复用已载入文件，不截断候选列表，也不会重复占用字体内存预算。

## 构建与运行

```powershell
cargo build --release
.\target\release\rustopen.exe                # 空窗口
.\target\release\rustopen.exe .\samples\demo.rs .\samples\notes.md
```

资源管理器右键菜单（写入 HKCU，不需要管理员权限）：

```powershell
.\target\release\rustopen.exe --register-shell     # 注册
.\target\release\rustopen.exe --unregister-shell   # 注销
.\target\release\rustopen.exe --write-reg          # 只导出 .reg 文件
```

## 测试

```powershell
cargo test
```

172 个单元测试，覆盖：编码往返（UTF-8 / BOM / UTF-16 / GBK）、按指定编码重解码、换行符还原、原子写入与回滚、二进制嗅探与打开前的类型识别（xlsx/docx/pptx 等）与图片尺寸、查找替换（含重叠匹配）、JSON / JSONC 重排版、大纲抽取、预计算偏移与行列换算、目录树折叠与可见条目、选区与阅读位置恢复、恢复草稿的容量边界与损坏数据清理、跳转行列、快速打开排序与命令检索、会话与最近文件、单实例锁与转发队列、Markdown 相对路径改写、标签右键关闭范围与逆序删除、只读文件对比的完整差异、行内强调、换行与编码提示、限额和来源取消恢复、图片缩放边界与中心锚定、滚动条滑块定位与拖动比例、设置序列化容错与字体保留（含旧 `ui_theme` 不再写回）、八套代码配色往返与真实 Rust 高亮覆盖、字体家族目录解析与候选去重、八套配色 JSON 的可解析性与各套品牌色落地（奶油底、纯白纸、纯黑画布、雾蓝面板）、版本号比较、更新源解析（自家清单、GitHub Releases 两种载荷、asset digest 与 `.sha256` 旁注）、URL 拆分、SHA-256 已知向量、带 BOM 的清单解码。

## 已知限制

- 未接 LSP / 补全 / 诊断（引擎具备，界面未渲染）
- 二进制文件先提示再决定，但只有只读文本视图，没有十六进制视图
- 超过 32 MB 的文本直接拒绝打开，避免一次性解析卡死
- 查找做跳转与高亮块（当前命中更重、其余更淡），但只在可见区内绘制
- 查找框是 1 行 `Editor`（自带输入法支持），粘贴多行时只按单行匹配
- 文件对比为只读核对：首版不编辑合并结果、不同步滚动；对比时按逻辑 LF 换行和精确文本比较，原始换行或编码不同但文本相同会显示为一致并注明格式差异
- Windows 10/11 的「默认应用」由 `UserChoice` 哈希保护，程序不能静默改；右键菜单与「打开方式」列表已注册，双击默认打开仍需在系统设置里选一次 RustOpen
- PDF 仅渲染前 60 页，超过部分不显示（避免一次性占用大量磁盘）
- 目录树只看 6 层、最多 4000 项，超出会截断提示
- 图片可拖动横 / 纵滚动条平移，尚未做按住图片内容直接拖拽；PDF 仍主要用滚轮滚动
- 全局热键依赖前台窗口的可访问性信息：资源管理器读窗口标题 / 地址栏，Arke 等第三方管理器读地址栏面包屑与列表选中项；窗口必须在前台，且文件管理器需暴露 UI Automation 树
- 自动更新不验签（只校验 SHA-256），因此更新源必须是 HTTPS；装在 `Program Files` 下时替换 exe 需要管理员权限，失败会明确报错
- 只在 Windows 上验证过（GPUI 本身跨平台）

## 参与

Issue 和 PR 都欢迎。想改之前先跑 `cargo test`（当前 172 个用例应全绿），界面改动请附一张截图。提问题时附上 Windows 版本、RustOpen 版本和 `%APPDATA%\RustOpen\logs` 里的日志片段。

## 许可

[MIT](LICENSE) © 2026 RustOpen contributors
