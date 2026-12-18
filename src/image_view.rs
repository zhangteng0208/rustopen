//! 图片画布的几何：以视口中心缩放、平移边界、滚动条滑块。
//!
//! 这里保持纯计算，实际绘制与鼠标事件由 `ui.rs` 的图片视图负责。缩放使用乘性步进，
//! 因此从 10% 到 800% 时每一个滚轮刻度的手感一致；放大时锁住视口中心对应的图像位置。

pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 8.0;
/// 一格鼠标滚轮约产生的像素滚动量（与 `wheel_delta` 的行高一致）。
const ZOOM_NOTCH: f32 = 144.0;
const ZOOM_PER_NOTCH: f32 = 1.16;
const MAX_WHEEL_STEP: f32 = 216.0;
const IMAGE_MARGIN: f32 = 48.0;
const MIN_IMAGE_EDGE: f32 = 32.0;
const MIN_THUMB: f32 = 24.0;

pub fn clamp_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        1.0
    }
}

pub fn zoom_by_wheel(zoom: f32, delta_y: f32) -> f32 {
    let zoom = clamp_zoom(zoom);
    if !delta_y.is_finite() || delta_y == 0.0 {
        return zoom;
    }
    // 向上滚（Windows 上报正值）放大；高精度触摸板的小增量则平滑变化。
    let step = delta_y.clamp(-MAX_WHEEL_STEP, MAX_WHEEL_STEP) / ZOOM_NOTCH;
    clamp_zoom(zoom * ZOOM_PER_NOTCH.powf(step))
}

/// 内容尺寸与图片在内容里的左上留白。小于视口时内容盒填满视口并居中图片。
/// 返回 (图片宽, 图片高, 内容宽, 内容高, 图片左边距, 图片上边距)。
/// 内容至少覆盖整个视口，因此小图、缩小后的图都能居中显示。
pub fn image_layout(zoom: f32, raw_w: f32, raw_h: f32, vw: f32, vh: f32) -> (f32, f32, f32, f32, f32, f32) {
    let width = (raw_w.max(1.0) * zoom).max(MIN_IMAGE_EDGE);
    let height = (raw_h.max(1.0) * zoom).max(MIN_IMAGE_EDGE);
    let content_w = (width + IMAGE_MARGIN).max(vw);
    let content_h = (height + IMAGE_MARGIN).max(vh);
    let pad_x = (content_w - width) / 2.0;
    let pad_y = (content_h - height) / 2.0;
    (width, height, content_w, content_h, pad_x, pad_y)
}

pub fn max_scroll(content: f32, viewport: f32) -> f32 {
    (content - viewport).max(0.0)
}

/// 缩放到 `target_zoom`，尽量让缩放前处于视口中心的同一块画面仍留在中心。
/// 返回实际采用的缩放值及夹在可滚动范围内的横、纵偏移。
#[allow(clippy::too_many_arguments)]
pub fn zoom_at_viewport_center(
    zoom: f32,
    scroll_x: f32,
    scroll_y: f32,
    target_zoom: f32,
    raw_w: f32,
    raw_h: f32,
    vw: f32,
    vh: f32,
) -> (f32, f32, f32) {
    let old_zoom = clamp_zoom(zoom);
    let new_zoom = clamp_zoom(target_zoom);
    let vw = vw.max(1.0);
    let vh = vh.max(1.0);
    let (old_w, old_h, old_cw, old_ch, old_px, old_py) =
        image_layout(old_zoom, raw_w, raw_h, vw, vh);
    let (new_w, new_h, new_cw, new_ch, new_px, new_py) =
        image_layout(new_zoom, raw_w, raw_h, vw, vh);
    let sx = scroll_x.clamp(0.0, max_scroll(old_cw, vw));
    let sy = scroll_y.clamp(0.0, max_scroll(old_ch, vh));
    // 中心处的画面在图片内部的像素坐标；放大后把它反推回新的滚动偏移。
    let anchor_x = ((sx + vw / 2.0 - old_px) / old_w).clamp(0.0, 1.0);
    let anchor_y = ((sy + vh / 2.0 - old_py) / old_h).clamp(0.0, 1.0);
    let next_x = (new_px + anchor_x * new_w - vw / 2.0)
        .clamp(0.0, max_scroll(new_cw, vw));
    let next_y = (new_py + anchor_y * new_h - vh / 2.0)
        .clamp(0.0, max_scroll(new_ch, vh));
    (new_zoom, next_x, next_y)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumbGeometry {
    /// 滑块相对轨道起点的像素偏移。
    pub offset: f32,
    /// 滑块长度（也是可点击区域的长度）。
    pub len: f32,
    /// 轨道总长。
    pub track: f32,
    /// 对应方向的最大滚动距离。
    pub max_scroll: f32,
}

/// 计算滚动条滑块。视口足够容纳全部内容时返回 `None`，不占用画面。
pub fn thumb_geometry(
    viewport: f32,
    content: f32,
    scroll: f32,
    track: f32,
) -> Option<ThumbGeometry> {
    let max = max_scroll(content, viewport);
    if max <= 1.0 || track <= 0.0 || viewport <= 0.0 || content <= 0.0 {
        return None;
    }
    let len = (track * viewport / content).clamp(MIN_THUMB.min(track), track);
    let travel = (track - len).max(0.0);
    let offset = travel * (scroll.clamp(0.0, max) / max);
    Some(ThumbGeometry {
        offset,
        len,
        track,
        max_scroll: max,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollAxis {
    Horizontal,
    Vertical,
}

/// 按住滑块拖动时的起始几何；`scroll_at` 把当前指针位置换成新的滚动量。
#[derive(Clone, Copy, Debug)]
pub struct ScrollDrag {
    pub axis: ScrollAxis,
    start_pointer: f32,
    start_scroll: f32,
    travel: f32,
    max_scroll: f32,
}

impl ScrollDrag {
    pub fn new(axis: ScrollAxis, start_pointer: f32, start_scroll: f32, thumb: ThumbGeometry) -> Self {
        Self {
            axis,
            start_pointer,
            start_scroll,
            travel: (thumb.track - thumb.len).max(0.0),
            max_scroll: thumb.max_scroll,
        }
    }

    /// 指针移动多少像素，滑块就移动多少像素；再把滑块位移等比映射回内容偏移。
    pub fn scroll_at(&self, pointer: f32) -> f32 {
        if self.travel <= 0.0 || !pointer.is_finite() {
            return self.start_scroll.clamp(0.0, self.max_scroll);
        }
        let travel = (pointer - self.start_pointer).clamp(-self.start_scroll.clamp(0.0, self.max_scroll), self.max_scroll - self.start_scroll.clamp(0.0, self.max_scroll));
        (self.start_scroll.clamp(0.0, self.max_scroll) + travel * self.max_scroll / self.travel)
            .clamp(0.0, self.max_scroll)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_up_enlarges_and_wheel_down_shrinks() {
        let larger = zoom_by_wheel(1.0, 144.0);
        let smaller = zoom_by_wheel(1.0, -144.0);
        assert!(larger > 1.0);
        assert!(smaller < 1.0);
        assert!((larger - 1.16).abs() < 1e-5);
        assert!((larger * smaller - 1.0).abs() < 1e-5);
        assert_eq!(zoom_by_wheel(1.0, 0.0), 1.0);
        assert_eq!(zoom_by_wheel(f32::NAN, 0.0), 1.0);
        assert!((zoom_by_wheel(f32::NAN, 144.0) - 1.16).abs() < 1e-5);
    }

    #[test]
    fn zoom_is_bounded_and_wheel_events_have_a_step_limit() {
        let one = zoom_by_wheel(1.0, 216.0);
        let huge = zoom_by_wheel(1.0, 100_000.0);
        assert_eq!(one, huge, "异常大的单次增量按最大刻度处理，不直接跳到上限");
        assert!(huge < MAX_ZOOM);
        let mut large = 1.0;
        let mut small = 1.0;
        for _ in 0..80 {
            large = zoom_by_wheel(large, 100_000.0);
            small = zoom_by_wheel(small, -100_000.0);
        }
        assert_eq!(large, MAX_ZOOM);
        assert_eq!(small, MIN_ZOOM);
    }

    #[test]
    fn center_point_stays_fixed_while_zooming_in_and_back() {
        let (zoom, sx, sy) = zoom_at_viewport_center(1.0, 300.0, 100.0, 2.0, 2000.0, 1200.0, 800.0, 600.0);
        assert_eq!(zoom, 2.0);
        let before_x = (300.0 + 400.0 - 24.0) / 2000.0;
        let after_x = (sx + 400.0 - 24.0) / 4000.0;
        let before_y = (100.0 + 300.0 - 24.0) / 1200.0;
        let after_y = (sy + 300.0 - 24.0) / 2400.0;
        assert!((before_x - after_x).abs() < 1e-5);
        assert!((before_y - after_y).abs() < 1e-5);

        let (back, bx, by) = zoom_at_viewport_center(zoom, sx, sy, 1.0, 2000.0, 1200.0, 800.0, 600.0);
        assert!((back - 1.0).abs() < 1e-6);
        assert!((bx - 300.0).abs() < 0.01, "放回原比例回到原位置: {bx}");
        assert!((by - 100.0).abs() < 0.01, "放回原比例回到原位置: {by}");
    }

    #[test]
    fn zooming_out_stops_at_zero_when_the_whole_image_fits() {
        let (zoom, sx, sy) = zoom_at_viewport_center(1.0, 800.0, 500.0, 0.25, 2000.0, 1200.0, 1000.0, 800.0);
        assert_eq!(zoom, 0.25);
        assert_eq!((sx, sy), (0.0, 0.0));
        // 居中显示：图片两侧都保留画布留白。
        let (w, h, cw, ch, px, py) = image_layout(zoom, 2000.0, 1200.0, 1000.0, 800.0);
        assert_eq!((cw, ch), (1000.0, 800.0));
        assert!((px - (1000.0 - w) / 2.0).abs() < 1e-4);
        assert!((py - (800.0 - h) / 2.0).abs() < 1e-4);
    }

    #[test]
    fn thumb_tracks_both_ends_of_the_scroll_range() {
        let start = thumb_geometry(800.0, 2048.0, 0.0, 580.0).unwrap();
        let middle = thumb_geometry(800.0, 2048.0, 624.0, 580.0).unwrap();
        let end = thumb_geometry(800.0, 2048.0, 2000.0, 580.0).unwrap();
        assert_eq!(start.offset, 0.0);
        assert_eq!(end.offset, start.track - start.len);
        assert!((middle.offset - (start.track - start.len) / 2.0).abs() < 0.01);
        assert!(start.len >= MIN_THUMB);
        assert_eq!(start.max_scroll, 1248.0);
        assert!(thumb_geometry(1000.0, 800.0, 0.0, 580.0).is_none());
    }

    #[test]
    fn dragging_a_thumb_moves_by_the_same_ratio_and_clamps() {
        let thumb = thumb_geometry(800.0, 2048.0, 300.0, 580.0).unwrap();
        let drag = ScrollDrag::new(ScrollAxis::Horizontal, 120.0, 300.0, thumb);
        let expected = 300.0 + 50.0 * thumb.max_scroll / (thumb.track - thumb.len);
        assert!((drag.scroll_at(170.0) - expected).abs() < 1e-3);
        assert_eq!(drag.scroll_at(-10_000.0), 0.0);
        assert_eq!(drag.scroll_at(10_000.0), thumb.max_scroll);
    }
}
