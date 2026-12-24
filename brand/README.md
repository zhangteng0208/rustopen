# RustOpen 标识 · Rust Signal v1.0

![RustOpen 品牌展示](rustopen-brand.png)

## 当前主稿

RustOpen 使用 **Rust Signal v1.0** 图标系统（2026-12-24）：深炭色**仪器面板**上，冷银色花括号界定代码作用域，中间一根 Signal Orange 插入光标标记正在阅读或写入的位置，右上方独立的橙色圆点代表常亮的信号。图标内不使用文字、字母缩写或拟物终端窗口。

- **标准母版** `masters/rustopen.svg`：1024 × 1024，透明画布。面板位于 `(64, 64)`、尺寸 `896 × 896`、圆角 `224`；面板由 `#24262C → #1C1E23 → #16171B` 垂直渐变，内缘有 8px 冷白细高光；四个外角完全透明。
- **小尺寸光学母版** `masters/rustopen-small.svg`：用于 16 / 20 / 24px，保持同一配色与焦点位置，花括号笔画从 88 加粗到 104、留白放宽，橙色光标从 88×376 加宽到 112×384，信号圆点半径从 42 增至 56，让小尺寸仍能辨清轮廓与焦点。
- **32px 及以上**取标准母版；**16 / 20 / 24px**取光学补偿母版。两套均由同一份 Rust Signal v1.0 交付资产导入。

## 文件

| 文件 | 用途 |
| --- | --- |
| `masters/rustopen.svg` / `masters/rustopen-small.svg` | 可编辑矢量母版：标准稿与小尺寸光学稿，与 Rust Signal v1.0 原包逐字节一致 |
| `png/rustopen-{16,20,24,32,38,40,48,64,96,128,256,512,1024}.png` | 13 张 RGBA PNG；外侧四角 alpha=0，抗锯齿边平滑过渡，主体不透明 |
| `rustopen.ico` | Windows 可执行文件图标，9 帧：16 / 20 / 24 / 32 / 40 / 48 / 64 / 128 / 256；每帧为 32-bit RGBA PNG 压缩帧 |
| `rustopen-logo.png` | 1024 × 1024 RGBA 参考主稿，是 `png/rustopen-1024.png` 的同字节副本，保留给展示板、社交预览与外部文档引用；独立导出均从矢量母版生成 |
| `rustopen-brand.png` | 1600 × 980 品牌展示板，由 `compose_sheet.py` 从当前导出重新生成 |
| `make_logo.py` | 唯一图标构建入口：写出两份 SVG、13 张 PNG、9 帧 ICO 与 1024 参考稿；需 Pillow 与 ImageMagick 7（librsvg） |
| `compose_sheet.py` | 生成品牌展示板；需 Pillow 与 Windows Consolas 字体 |
| `../tools/make_social_preview.py` | 生成 `docs/social-preview.png`；使用 512px 图标，版本号读取自 `Cargo.toml` |
| `alternates/` | 更早的 AI 候选图与 `vector-amber/` 旧花括号矢量稿，仅作历史归档，不是当前图标 |

`src/ui.rs` 直接内嵌 `png/rustopen-38.png` 作为 64px 标题栏左侧的 38×38 品牌图标；`build.rs` 将 `rustopen.ico` 嵌入可执行文件资源段。资源管理器、任务栏、GPUI 窗口类与系统托盘均读取这一份多尺寸 ICO，其中托盘按系统当前小图标尺寸选帧。`rustopen-brand.png` 是展示板素材，不作为程序图标内嵌。

## 重新生成

在仓库根目录执行；`MAGICK` 未设置时脚本会在 PATH 与常见安装位置寻找 `magick.exe`：

```powershell
python brand/make_logo.py
python brand/compose_sheet.py
python tools/make_social_preview.py
```

`make_logo.py` 先写出两份可编辑 SVG 母版，再用 ImageMagick 以 4× 超采样（4096 × 4096）栅格化到透明画布，使用预乘 alpha 的 Lanczos 缩到各档尺寸，并显式提供每一帧写出 ICO。不要用旧的压平 RGB 稿替代母版，也不要单独手改 PNG / ICO；改稿时同步更新脚本中的令牌与几何，再重建全套。此次接入的 13 张 PNG、两份 SVG、ICO 与参考稿均与 Rust Signal v1.0 交付包逐字节一致。

## 用色

| 名称 | 色值 | 用途 |
| --- | --- | --- |
| Signal Orange | `#FE7715` | 插入光标、右上独立信号圆点；不做装饰性渐变，统一原图标旧橙 `#F77528` |
| Cool Silver | `#D8D9DD` | 花括号与主体冷银高光 |
| Graphite Top | `#24262C` | 仪器面板垂直渐变起点 |
| Graphite Mid | `#1C1E23` | 面板渐变中段（48%） |
| Graphite Bottom | `#16171B` | 面板渐变终点 |
| Inner Light | `#FFFFFF`，14% → 3.5% → 2% | 沿面板内缘的 8px 冷调细高光，随圆角裁切 |

这里的橙色属于图标品牌资产；应用界面仍按固定的 SpaceX 夜间色板绘制（纯黑画布、冷白文字与控件），不因图标更新切换界面主题或强调色。旧图标文件已替换，应用与发行包重建后生效；Windows 若仍显示已缓存的任务栏或快捷方式旧图，重新固定快捷方式或刷新图标缓存即可。
