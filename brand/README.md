# RustOpen 标识

## 概念

```
{  |  }
```

- **一对花括号** = 代码/文本本身。Rust 里 `{}` 是作用域，也是这个编辑器折叠的那一层结构。
- **中间的琥珀竖条** = 光标，即「正在写的那一行」。呼应界面里未保存的琥珀圆点。
- **两者围合成一个方框** = 一页纸。所以这个标记同时读作「代码」「一页笔记」「编辑器窗口」。
- 只有三笔、两个颜色，1024 网格上按整数比例给出，缩到 32 px 仍是 `{ | }` 三个可分辨的形状。

不做 Rust 齿轮螃蟹、不做齿轮、不做渐变——和界面一样是中性深灰 + 一条强调色。

## 文件

| 文件 | 用途 |
| --- | --- |
| `rustopen-icon.svg` | 主图标，512 圆角方块 + 标记，1024 基准网格 |
| `rustopen-icon-small.svg` | 小尺寸专用切版：笔画加粗（80 vs 54）、钩更长、光标更宽，用于 32 px 及以下 |
| `rustopen-mark.svg` | 只保留标记（透明底），用于状态栏、工具栏、favicon、深色面板 |
| `rustopen-mark-dark.svg` | 单色深墨版（`#1E1F22` + `#C97A14`），用于浅色/纸张/打印 |
| `rustopen-lockup.svg` | 横版锁定：标记 + Consolas 字标，`Rust` 取正文色、`Open` 取琥珀色 |
| `rustopen-lockup-plain.svg` | 同上，透明底 |
| `rustopen.ico` | Windows 图标，6 帧：16/32 用 small 切版，48/64/128/256 用主版 |
| `png/` | 各尺寸位图导出（16–1024）、mark、lockup、放大校验图 |
| `rustopen-brand.png` | 一页式使用说明（上方这张） |
| `make_logo.py` | 由几何参数生成全部 SVG，改数即改形 |
| `compose_sheet.py` | 排版生成 `rustopen-brand.png` |
| `alternates/` | 早期 AI 生成的三版候选（花括号、R 字标、纸张版），仅存档 |

重新生成：

```powershell
python brand/make_logo.py
magick -background none brand/rustopen-icon.svg -resize 512x512 brand/png/rustopen-512.png
magick -background none brand/rustopen-icon-small.svg -resize 256x256 brand/png/rustopen-small-256.png
# ico：小尺寸帧用切版，大尺寸帧用主版（中间几档靠 Windows 自己缩）
magick brand/png/rustopen-small-16.png brand/png/rustopen-small-32.png `
       brand/png/rustopen-48.png brand/png/rustopen-64.png `
       brand/png/rustopen-128.png brand/png/rustopen-256.png brand/rustopen.ico
python brand/compose_sheet.py
```

## 用色

| 名称 | 值 | 出处 |
| --- | --- | --- |
| ink | `#1E1F22` | 正文底色（`theme.rs`） |
| panel | `#24262A` | 面板色，图标放面板上时用 |
| text | `#D4D6DA` | 正文前景，标记主色 |
| caret | `#E9A13B` | 光标 / 未保存点的琥珀 |
| paper | `#F2F0EC` | 浅色场景 |

## 规矩

- **最小尺寸**：16 px。≤32 px 换 `rustopen-icon-small.svg`，别把主版硬缩。
- **留白**：标记外沿到方块边至少留 1/2 个字宽（1024 网格里 ≥110 px）。
- **不要**：拉伸、加投影、加渐变、给花括号换色、把光标改成圆点、在标记外面再加一个圆环。
- **深浅切换**：深色底用 `#D4D6DA` 花括号；浅色底换成单色深墨版，别直接把浅色标记放白底上。

## 接进程序

两处图标各走各的路，互不影响：

**1. exe 文件图标** —— `build.rs` 把 `brand/rustopen.ico` 编进资源表（编号 `1`），资源管理器、任务栏、快捷方式都读这一份：

```rust
// build.rs
fn main() {
    #[cfg(target_os = "windows")]
    {
        let ico = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("brand").join("rustopen.ico");
        let rc = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("rustopen.rc");
        // 反斜杠必须双写，否则 rc.exe 把 \b \r 当转义
        let body = format!("1 ICON \"{}\"\r\n", ico.display().to_string().replace('\\', "\\\\"));
        std::fs::write(&rc, body).unwrap();
        if let Err(e) = embed_resource::compile(&rc, embed_resource::NONE).manifest_optional() {
            println!("cargo:warning=图标资源编译失败: {e}");
        }
    }
}
```

依赖：`[build-dependencies] embed-resource = "3"`。

**2. 窗口图标（标题栏 + 任务栏）** —— `src/main.rs` 的 `app_icon()` 喂 `brand/png/rustopen-small-256.png`（加了描边的小尺寸切版）。窗口只显示 16 px 和 32 px，直接缩主版会让 1 px 宽的琥珀光标在 16 px 糊掉；实测换切版后 16 px 仍有 4 个暖色像素、32 px 有 12 个。

```rust
fn app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../brand/png/rustopen-small-256.png"))
        .expect("brand/png/rustopen-small-256.png 应当是一张合法的 PNG")
}
```

验证方法：`WM_GETICON`（`0x007F`）取窗口的 `ICON_BIG`/`ICON_SMALL` 句柄，存 PNG 后数像素——深色占比 ~85%、暖色像素 >0 就说明图标真的挂上去了，比截标题栏可靠。