# RustOpen 标识

![RustOpen 品牌展示](rustopen-brand.png)

## 当前主稿

唯一主稿是 `rustopen-logo.png`（1024 × 1024）：深炭色圆角方块、浅银花括号、橙色光标与右上方独立圆点。圆点像尚未写完的下一个标记；深色底与像素边缘直接来自提供的图形稿。

本次只把橙色从 `#E39D3E` 换为 **`#F77528`**，花括号、光标、圆点、背景、留白与比例均保留。边缘的少量混合色是原有抗锯齿在新旧橙色之间过渡，不是额外着色。

## 文件

| 文件 | 用途 |
| --- | --- |
| `rustopen-logo.png` | 唯一主稿；换色、导出均以此为准 |
| `rustopen.ico` | Windows 可执行文件图标，6 帧：16 / 32 / 48 / 64 / 128 / 256 |
| `png/rustopen-{16,32,38,48,64,128,256,512,1024}.png` | 由主稿用 Lanczos 直接缩放得到的透明通道 PNG；38px 专供标题栏，高度等于 27px 主字标行高与 11px 副标题行高之和 |
| `rustopen-brand.png` | 品牌展示板，由 `compose_sheet.py` 生成 |
| `make_logo.py` | 从主稿导出全部 PNG 与 ICO；需 Pillow |
| `compose_sheet.py` | 生成品牌展示板；需 Pillow |
| `../tools/make_social_preview.py` | 生成 `docs/social-preview.png`；版本号读取自 `Cargo.toml` |
| `alternates/` | 更早的 AI 候选图，以及 `vector-amber/` 中归档的旧花括号矢量稿与衍生切图；都不是当前图标 |

主稿自带不透明深色背景与黑色圆角外角，导出保留这层外观，没有另行抠图或改成透明轮廓。小尺寸直接从同一主稿降采样，保证轮廓与光点位置一致。

## 重新生成

在仓库根目录执行：

```powershell
python brand/make_logo.py
python brand/compose_sheet.py
python tools/make_social_preview.py
```

`make_logo.py` 会检查主稿尺寸以及中心光标像素是否为 `#F77528`。修改配色时先保存新的主稿，再重建导出和展示图。

## 用色

| 名称 | 代表值 | 用途 |
| --- | --- | --- |
| charcoal | `#191A1E` | 主稿的深炭底色，带原始细微明暗变化 |
| silver | `#D8D9DD` | 花括号与主体高光 |
| signal orange | `#F77528` | 光标、独立圆点及换色后的品牌强调色 |
| black | `#000000` | 圆角方块外的原始背景 |

## 使用

- 保持等比缩放，不给主稿拉伸、加阴影或另行重排花括号、光标、圆点。
- 16 px 仍保留新橙色；界面上尽量使用导出的整档尺寸。
- Windows 可执行文件图标由 `build.rs` 从 `rustopen.ico` 嵌入，重新构建后生效。资源管理器、任务栏、GPUI 窗口类和系统托盘都读取这一份资源；托盘在 `src/tray.rs` 中按当前小图标尺寸选帧，不再使用系统通用应用图标。
