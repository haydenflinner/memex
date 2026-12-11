//! Tool overlay primitives (selection outlines, resize handles, text caret, lined-paper rules).

use crate::coord::CanvasRect;

pub const KIND_RECT: u32 = 0;
pub const KIND_FILLED_RECT: u32 = 1;
pub const KIND_LINE: u32 = 2;
pub const KIND_CIRCLE: u32 = 3;

pub const FLAG_CANVAS_SPACE: u32 = 1;
pub const FLAG_INVERT_COLOR: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayPrimitive {
    pub kind: u32,
    pub flags: u32,
    pub p0: [f32; 2],
    pub p1: [f32; 2],
    pub color: [f32; 4],
    pub thickness: f32,
}

impl OverlayPrimitive {
    pub const fn new(kind: u32, flags: u32, p0: [f32; 2], p1: [f32; 2]) -> Self {
        Self {
            kind,
            flags,
            p0,
            p1,
            color: [1.0, 1.0, 1.0, 1.0],
            thickness: 1.0,
        }
    }
}

/// Rasterize canvas-space overlay primitives directly into a premultiplied RGBA8 buffer.
pub fn draw_overlays_rgba(prims: &[OverlayPrimitive], canvas: CanvasRect, buf: &mut [u8]) {
    if canvas.is_empty() || prims.is_empty() {
        return;
    }
    let w = canvas.width as i32;
    let h = canvas.height as i32;
    let ox = canvas.x0() as f32;
    let oy = canvas.y0() as f32;

    let mut plot = |x: i32, y: i32, color: [f32; 4], invert: bool| {
        if x < 0 || y < 0 || x >= w || y >= h {
            return;
        }
        let off = (y as usize * w as usize + x as usize) * 4;
        if invert {
            buf[off] = 255u8.saturating_sub(buf[off]);
            buf[off + 1] = 255u8.saturating_sub(buf[off + 1]);
            buf[off + 2] = 255u8.saturating_sub(buf[off + 2]);
            buf[off + 3] = 255;
        } else {
            let a = color[3].clamp(0.0, 1.0);
            if a <= 1e-4 {
                return;
            }
            let keep = 1.0 - a;
            let dr = buf[off] as f32 / 255.0;
            let dg = buf[off + 1] as f32 / 255.0;
            let db = buf[off + 2] as f32 / 255.0;
            let da = buf[off + 3] as f32 / 255.0;
            buf[off] = ((color[0] * a + dr * keep).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            buf[off + 1] = ((color[1] * a + dg * keep).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            buf[off + 2] = ((color[2] * a + db * keep).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            buf[off + 3] = ((a + da * keep).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    };

    for prim in prims {
        let invert = (prim.flags & FLAG_INVERT_COLOR) != 0;
        let x0 = (prim.p0[0] - ox).min(prim.p1[0] - ox);
        let y0 = (prim.p0[1] - oy).min(prim.p1[1] - oy);
        let x1 = (prim.p0[0] - ox).max(prim.p1[0] - ox);
        let y1 = (prim.p0[1] - oy).max(prim.p1[1] - oy);

        match prim.kind {
            KIND_FILLED_RECT => {
                let ix0 = (x0.floor() as i32).max(0);
                let iy0 = (y0.floor() as i32).max(0);
                let ix1 = (x1.ceil() as i32).min(w);
                let iy1 = (y1.ceil() as i32).min(h);
                for y in iy0..iy1 {
                    for x in ix0..ix1 {
                        plot(x, y, prim.color, invert);
                    }
                }
            }
            KIND_RECT => {
                let t = prim.thickness.max(1.0).ceil() as i32;
                let ix0 = x0.floor() as i32;
                let iy0 = y0.floor() as i32;
                let ix1 = x1.ceil() as i32;
                let iy1 = y1.ceil() as i32;
                for y in iy0.max(0)..iy1.min(h) {
                    for x in ix0.max(0)..ix1.min(w) {
                        if x < ix0 + t || x >= ix1 - t || y < iy0 + t || y >= iy1 - t {
                            plot(x, y, prim.color, invert);
                        }
                    }
                }
            }
            KIND_LINE => {
                let ax = prim.p0[0] - ox;
                let ay = prim.p0[1] - oy;
                let bx = prim.p1[0] - ox;
                let by = prim.p1[1] - oy;
                let steps = (bx - ax).abs().max((by - ay).abs()).ceil().max(1.0) as i32;
                for i in 0..=steps {
                    let u = i as f32 / steps as f32;
                    let px = (ax + (bx - ax) * u).round() as i32;
                    let py = (ay + (by - ay) * u).round() as i32;
                    plot(px, py, prim.color, invert);
                }
            }
            KIND_CIRCLE => {
                let cx = (x0 + x1) * 0.5;
                let cy = (y0 + y1) * 0.5;
                let r = ((x1 - x0) * 0.5).max(1.0);
                let t = prim.thickness.max(1.0);
                let ix0 = ((cx - r - t).floor() as i32).max(0);
                let iy0 = ((cy - r - t).floor() as i32).max(0);
                let ix1 = ((cx + r + t).ceil() as i32).min(w);
                let iy1 = ((cy + r + t).ceil() as i32).min(h);
                for y in iy0..iy1 {
                    for x in ix0..ix1 {
                        let d = ((x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy) - r).abs();
                        if d <= t * 0.5 {
                            plot(x, y, prim.color, invert);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
