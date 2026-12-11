//! Host paint tools: palette, paint-core brushes, size, erase.
//! Session chrome. Strokes still store color in the page doc.

use crate::edit::SourceLayout;
use crate::media::Raster;
use crate::theme;

/// Built-in paint-core brushes that paint without a set-source / liquify gesture.
pub const BRUSHES: &[&str] = &[
    "Ink Pen",
    "Charcoal",
    "Airbrush",
    "Highlighter",
    "Calligraphy",
    "Rough Ink",
    "Hair",
    "Sponge",
    "Smooth Watercolor",
    "Rough Watercolor",
    "Pencil",
    "Crosshatch",
    "Halftone",
    "Dither",
    "Checker",
    "Scanlines",
    "Diagonals",
    "Dot Grid",
    "Dashes",
    "Grid",
    "Speckle",
];

/// Ink pen stabilization default for native host handwriting.
pub const STABILIZE: f32 = 0.18;
pub const SIZE_MIN: f32 = 0.03;
pub const SIZE_MAX: f32 = 0.7;
pub const SIZE_STEP: f32 = 0.04;
/// Ballpoint default, was 0.12 when Ink Pen scaled size by pressure
/// (light writing landed thinner). Constant-width ink at 0.12 reads as
/// a marker; 0.05 matches the old light handwriting weight.
pub const SIZE_DEFAULT: f32 = 0.05;

pub const CHIP: f64 = 28.0;
pub const CHIP_GAP: f64 = 8.0;
pub const THUMB: f64 = 36.0;
pub const PICKER: f64 = 88.0;
pub const HUE_BAR: f64 = 14.0;
pub const PANEL_W: f64 = 176.0;
pub const ROW_H: f64 = 26.0;
pub const BACK_ALPHA: u8 = 168;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Paint,
    Move,
    /// Drag out a filled rectangle; lands as a media layer.
    Rect,
    /// Click to stamp a canvas text object; typing edits it live.
    Text,
}

/// Lined-paper rule spacing in plane pixels. The handwriting line pitch.
pub const LINE_PITCH: f64 = 72.0;
/// Idle pause after the last stroke before a finished line is auto-read.
pub const LINE_READ_DELAY_MS: u64 = 1200;

pub const PALETTE: &[([f32; 4], &str)] = &[
    ([0.95, 0.42, 0.18, 1.0], "orange"),
    ([0.18, 0.72, 0.55, 1.0], "teal"),
    ([0.93, 0.89, 0.84, 1.0], "ivory"),
    ([0.82, 0.22, 0.20, 1.0], "red"),
    ([0.20, 0.42, 0.86, 1.0], "blue"),
    ([0.95, 0.78, 0.22, 1.0], "gold"),
    ([0.14, 0.13, 0.12, 1.0], "ink"),
    ([0.96, 0.96, 0.94, 1.0], "white"),
];

#[derive(Debug, Clone)]
pub struct Tools {
    pub color: [f32; 4],
    pub hsv: [f32; 3],
    pub size: f32,
    pub erase: bool,
    pub brush: usize,
    pub tool: Tool,
    /// Lined paper: ruled guides + per-line auto-OCR of code ink.
    pub lined: bool,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            color: PALETTE[0].0,
            hsv: rgb_to_hsv(PALETTE[0].0),
            size: SIZE_DEFAULT,
            erase: false,
            brush: 0,
            tool: Tool::Paint,
            lined: false,
        }
    }
}

impl Tools {
    pub fn brush_name(&self) -> &'static str {
        BRUSHES.get(self.brush).copied().unwrap_or("Ink Pen")
    }

    pub fn color_name(&self) -> &'static str {
        PALETTE
            .iter()
            .find(|(c, _)| approx_color(*c, self.color))
            .map(|(_, n)| *n)
            .unwrap_or("custom")
    }

    pub fn cycle_brush(&mut self, dir: i32) {
        let n = BRUSHES.len() as i32;
        self.brush = (self.brush as i32 + dir).rem_euclid(n) as usize;
    }

    pub fn set_swatch(&mut self, i: usize) {
        if let Some((c, _)) = PALETTE.get(i) {
            self.set_color(*c);
        }
    }

    pub fn set_color(&mut self, color: [f32; 4]) {
        self.color = color;
        self.hsv = rgb_to_hsv_keep(color, self.hsv[0]);
        self.erase = false;
    }

    pub fn set_hsv(&mut self, hsv: [f32; 3]) {
        self.hsv = [
            hsv[0].rem_euclid(1.0),
            hsv[1].clamp(0.0, 1.0),
            hsv[2].clamp(0.0, 1.0),
        ];
        let [r, g, b] = hsv_to_rgb(self.hsv[0], self.hsv[1], self.hsv[2]);
        self.color = [r, g, b, 1.0];
        self.erase = false;
    }

    #[allow(dead_code)]
    pub fn toggle_move(&mut self) {
        self.tool = if self.tool == Tool::Move {
            Tool::Paint
        } else {
            Tool::Move
        };
    }

    pub fn moving(&self) -> bool {
        self.tool == Tool::Move
    }

    pub fn texting(&self) -> bool {
        self.tool == Tool::Text
    }

    pub fn swatch_index(&self) -> Option<usize> {
        if self.erase {
            return None;
        }
        PALETTE
            .iter()
            .position(|(c, _)| approx_color(*c, self.color))
    }

    pub fn set_size_px(&mut self, px: i32) {
        self.size = (px as f32 / 100.0).clamp(SIZE_MIN, SIZE_MAX);
    }

    pub fn bump_size(&mut self, dir: i32) {
        let next = self.size + dir as f32 * SIZE_STEP;
        self.size = next.clamp(SIZE_MIN, SIZE_MAX);
    }

    pub fn toggle_erase(&mut self) {
        self.erase = !self.erase;
    }

    pub fn ink(&self) -> literate_page::Ink {
        literate_page::Ink {
            color: self.color,
            brush: self.brush_name().to_string(),
            size: self.size,
            erase: self.erase,
        }
    }

    pub fn badge(&self) -> String {
        let px = (self.size * 100.0).round() as i32;
        if self.erase {
            format!("erase {}px  {}", px, self.brush_name())
        } else {
            format!("{}  {}px  {}", self.color_name(), px, self.brush_name())
        }
    }

    pub fn overlay(&self, layers: &str) -> String {
        let voice = if cfg!(feature = "voice") {
            "  hold V talk"
        } else {
            ""
        };
        let mode = match self.tool {
            Tool::Move => "MOVE",
            Tool::Rect => "RECT",
            Tool::Text => "TEXT",
            Tool::Paint => "draw",
        };
        let lined = if self.lined { "  ` lines" } else { "" };
        format!(
            "brush    {}   size {}   {}\nlayers   {}\n{}  {}  click chip/picker{}  W move  F box  T text  , . brush  - = size  ; erase  O layer  K mask{}",
            self.brush_name(),
            (self.size * 100.0).round() as i32,
            if self.erase { "ERASE" } else { "paint" },
            layers,
            self.badge(),
            mode,
            voice,
            lined
        )
    }
}

fn approx_color(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 0.02)
}

/// Whether a canvas click on a code card would move the caret (type mode)
/// instead of painting.
pub fn would_select(
    typing: bool,
    cmd: bool,
    canvas_x: f64,
    canvas_y: f64,
    cards: &crate::edit::CardsLayout,
) -> bool {
    if !cards.hit(canvas_x, canvas_y) {
        return false;
    }
    typing || cmd
}

/// Bottom-of-canvas chrome, stacked from the floor so type scale
/// opens gaps the same way source line-height does.
pub struct BottomBar {
    pub x: f64,
    pub status_y: f64,
    pub tools_y: f64,
    pub palette_y: f64,
    pub brush_y: f64,
    pub floor: f64,
    /// Effective canvas-space scale (type scale ÷ zoom): chrome dims are
    /// multiplied by it so the HUD holds a constant size on screen.
    pub s: f64,
}

const STATUS_LINES: f64 = 2.0;
const TOOLS_LINES: f64 = 3.0;

pub fn bottom_bar(canvas_h: f64, scale: f32) -> BottomBar {
    bottom_bar_at(SourceLayout::PAGE.x, canvas_h, scale)
}

pub fn bottom_bar_at(x: f64, floor: f64, scale: f32) -> BottomBar {
    let s = theme::clamp_chrome(scale) as f64;
    let gap = 10.0 * s;
    let pad = 14.0 * s;
    let status_h = theme::status_line_h(scale) * STATUS_LINES;
    let tools_h = theme::overlay_line_h(scale) * TOOLS_LINES;
    let status_y = floor - pad - status_h;
    let tools_y = status_y - gap - tools_h;
    let palette_y = tools_y - gap - CHIP * s;
    let brush_y = palette_y - CHIP_GAP * s - THUMB * s;
    BottomBar {
        x,
        status_y,
        tools_y,
        palette_y,
        brush_y,
        floor,
        s,
    }
}

#[allow(dead_code)]
pub fn palette_origin(canvas_h: f64, scale: f32) -> (f64, f64) {
    let bar = bottom_bar(canvas_h, scale);
    (bar.x, bar.palette_y)
}

#[allow(dead_code)]
pub fn picker_origin(canvas_h: f64, scale: f32) -> (f64, f64) {
    picker_origin_from(&bottom_bar(canvas_h, scale))
}

pub fn picker_origin_from(bar: &BottomBar) -> (f64, f64) {
    let chips = PALETTE.len() as f64 * (CHIP + CHIP_GAP) * bar.s;
    (
        bar.x + chips + 16.0 * bar.s,
        bar.palette_y + (CHIP - PICKER) * bar.s,
    )
}

#[allow(dead_code)]
pub fn picker_sv_rect(canvas_h: f64, scale: f32) -> (f64, f64, f64, f64) {
    picker_sv_rect_from(&bottom_bar(canvas_h, scale))
}

pub fn picker_sv_rect_from(bar: &BottomBar) -> (f64, f64, f64, f64) {
    let (x, y) = picker_origin_from(bar);
    (x, y, PICKER * bar.s, PICKER * bar.s)
}

#[allow(dead_code)]
pub fn picker_hue_rect(canvas_h: f64, scale: f32) -> (f64, f64, f64, f64) {
    picker_hue_rect_from(&bottom_bar(canvas_h, scale))
}

pub fn picker_hue_rect_from(bar: &BottomBar) -> (f64, f64, f64, f64) {
    let (x, y) = picker_origin_from(bar);
    (
        x + (PICKER + CHIP_GAP) * bar.s,
        y,
        HUE_BAR * bar.s,
        PICKER * bar.s,
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PickerHit {
    Sv { s: f32, v: f32 },
    Hue(f32),
}

#[allow(dead_code)]
pub fn hit_picker(canvas_x: f64, canvas_y: f64, canvas_h: f64, scale: f32) -> Option<PickerHit> {
    hit_picker_at(canvas_x, canvas_y, &bottom_bar(canvas_h, scale))
}

pub fn hit_picker_at(canvas_x: f64, canvas_y: f64, bar: &BottomBar) -> Option<PickerHit> {
    let (sx, sy, sw, sh) = picker_sv_rect_from(bar);
    if inside(canvas_x, canvas_y, sx, sy, sw, sh) {
        return Some(PickerHit::Sv {
            s: ((canvas_x - sx) / sw).clamp(0.0, 1.0) as f32,
            v: (1.0 - (canvas_y - sy) / sh).clamp(0.0, 1.0) as f32,
        });
    }
    let (hx, hy, hw, hh) = picker_hue_rect_from(bar);
    if inside(canvas_x, canvas_y, hx, hy, hw, hh) {
        return Some(PickerHit::Hue(((canvas_y - hy) / hh).clamp(0.0, 1.0) as f32));
    }
    None
}

pub fn layer_panel_origin(canvas_w: f64, _canvas_h: f64, scale: f32) -> (f64, f64) {
    let s = theme::clamp_chrome(scale) as f64;
    (canvas_w - PANEL_W * s - 20.0 * s, SourceLayout::PAGE.y)
}

pub fn layer_panel_size(n: usize, scale: f32) -> (f64, f64) {
    let s = theme::clamp_chrome(scale) as f64;
    let row = ROW_H * s;
    (PANEL_W * s, row * (n + 1) as f64 + 12.0 * s)
}

/// Header is row 0; layer rows are 1..n.
#[allow(dead_code)]
pub fn hit_layer_row(
    canvas_x: f64,
    canvas_y: f64,
    canvas_w: f64,
    canvas_h: f64,
    n: usize,
    scale: f32,
) -> Option<usize> {
    if n == 0 {
        return None;
    }
    let (ox, oy) = layer_panel_origin(canvas_w, canvas_h, scale);
    let (w, h) = layer_panel_size(n, scale);
    if !inside(canvas_x, canvas_y, ox, oy, w, h) {
        return None;
    }
    let s = theme::clamp_chrome(scale) as f64;
    let row = ROW_H * s;
    let i = ((canvas_y - oy - 6.0 * s) / row).floor() as i32 - 1;
    if i < 0 || i as usize >= n {
        return None;
    }
    Some(i as usize)
}

#[allow(dead_code)]
pub fn layer_row_toggles_vis(canvas_x: f64, canvas_w: f64, canvas_h: f64, scale: f32) -> bool {
    let (ox, _) = layer_panel_origin(canvas_w, canvas_h, scale);
    canvas_x < ox + 28.0 * theme::clamp_chrome(scale) as f64
}

#[allow(dead_code)]
pub fn chrome_back_rect(canvas_h: f64, scale: f32) -> (f64, f64, f64, f64) {
    chrome_back_from(&bottom_bar(canvas_h, scale))
}

pub fn chrome_back_from(bar: &BottomBar) -> (f64, f64, f64, f64) {
    let pad = 10.0 * bar.s;
    let x = (bar.x - pad).max(8.0 * bar.s);
    let y = bar.tools_y - pad;
    let w = SourceLayout::PAGE.max_w * bar.s + pad * 2.0;
    let h = (bar.floor - y - 8.0 * bar.s).max(40.0 * bar.s);
    (x, y, w, h)
}

#[allow(dead_code)]
pub fn layer_back_rect(canvas_w: f64, canvas_h: f64, n: usize, scale: f32) -> (f64, f64, f64, f64) {
    let s = theme::clamp_chrome(scale) as f64;
    let (x, y) = layer_panel_origin(canvas_w, canvas_h, scale);
    let (w, h) = layer_panel_size(n, scale);
    (x - 8.0 * s, y - 8.0 * s, w + 16.0 * s, h + 8.0 * s)
}

fn inside(x: f64, y: f64, ox: f64, oy: f64, w: f64, h: f64) -> bool {
    x >= ox && x <= ox + w && y >= oy && y <= oy + h
}

#[allow(dead_code)]
pub fn brush_origin(canvas_h: f64, scale: f32) -> (f64, f64) {
    let bar = bottom_bar(canvas_h, scale);
    (bar.x, bar.brush_y)
}

#[allow(dead_code)]
pub fn hit_brush(canvas_x: f64, canvas_y: f64, canvas_h: f64, scale: f32) -> Option<usize> {
    let bar = bottom_bar(canvas_h, scale);
    hit_row_at(
        canvas_x,
        canvas_y,
        (bar.x, bar.brush_y),
        THUMB * bar.s,
        CHIP_GAP * bar.s,
        BRUSHES.len(),
    )
}

#[allow(dead_code)]
pub fn hit_swatch(canvas_x: f64, canvas_y: f64, canvas_h: f64, scale: f32) -> Option<usize> {
    let bar = bottom_bar(canvas_h, scale);
    hit_row_at(
        canvas_x,
        canvas_y,
        (bar.x, bar.palette_y),
        CHIP * bar.s,
        CHIP_GAP * bar.s,
        PALETTE.len(),
    )
}

pub fn hit_row_at(
    canvas_x: f64,
    canvas_y: f64,
    origin: (f64, f64),
    size: f64,
    gap: f64,
    n: usize,
) -> Option<usize> {
    let (ox, oy) = origin;
    if canvas_y < oy || canvas_y > oy + size {
        return None;
    }
    let rel = canvas_x - ox;
    if rel < 0.0 {
        return None;
    }
    let stride = size + gap;
    let i = (rel / stride).floor() as usize;
    let within = rel - i as f64 * stride;
    if within > size || i >= n {
        return None;
    }
    Some(i)
}

pub fn strip_raster(selected: Option<usize>, scale: f32) -> Raster {
    let s = theme::clamp_chrome(scale) as f64;
    let n = PALETTE.len() as u32;
    let chip = (CHIP * s).round().max(1.0) as u32;
    let gap = (CHIP_GAP * s).round() as u32;
    let ring_w = (2.0 * s).round().max(1.0) as u32;
    let w = n * chip + n.saturating_sub(1) * gap;
    let h = chip;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for (i, (color, _)) in PALETTE.iter().enumerate() {
        let x0 = i as u32 * (chip + gap);
        let [r, g, b, a] = to_u8(*color);
        let ring = selected == Some(i);
        for y in 0..h {
            for x in 0..chip {
                let edge = x < ring_w || y < ring_w || x + ring_w >= chip || y + ring_w >= chip;
                let (pr, pg, pb, pa) = if ring && edge {
                    (236, 228, 214, 255)
                } else {
                    (r, g, b, a)
                };
                let idx = ((y * w + x0 + x) * 4) as usize;
                rgba[idx] = pr;
                rgba[idx + 1] = pg;
                rgba[idx + 2] = pb;
                rgba[idx + 3] = pa;
            }
        }
    }
    Raster {
        width: w,
        height: h,
        rgba,
    }
}

fn to_u8(c: [f32; 4]) -> [u8; 4] {
    [
        (c[0] * 255.0).round() as u8,
        (c[1] * 255.0).round() as u8,
        (c[2] * 255.0).round() as u8,
        (c[3] * 255.0).round() as u8,
    ]
}

pub fn rgb_to_hsv(c: [f32; 4]) -> [f32; 3] {
    rgb_to_hsv_keep(c, 0.0)
}

fn rgb_to_hsv_keep(c: [f32; 4], last_h: f32) -> [f32; 3] {
    let (r, g, b) = (c[0], c[1], c[2]);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d < 1e-6 {
        last_h
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    let s = if max < 1e-6 { 0.0 } else { d / max };
    [h.clamp(0.0, 1.0), s.clamp(0.0, 1.0), max.clamp(0.0, 1.0)]
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor();
    let f = h - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    match i as i32 % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

pub fn fill_raster(width: u32, height: u32, rgba: [u8; 4]) -> Raster {
    let mut buf = vec![0u8; width as usize * height as usize * 4];
    for px in buf.chunks_exact_mut(4) {
        px.copy_from_slice(&rgba);
    }
    Raster {
        width,
        height,
        rgba: buf,
    }
}

pub fn picker_sv_raster(hsv: [f32; 3], scale: f32) -> Raster {
    let s = theme::clamp_chrome(scale) as f64;
    let n = (PICKER * s).round().max(2.0) as u32;
    let mut rgba = vec![0u8; (n * n * 4) as usize];
    let [h, s0, v0] = hsv;
    for y in 0..n {
        let v = 1.0 - y as f32 / (n - 1).max(1) as f32;
        for x in 0..n {
            let s = x as f32 / (n - 1).max(1) as f32;
            let [r, g, b] = hsv_to_rgb(h, s, v);
            let i = ((y * n + x) * 4) as usize;
            rgba[i] = (r * 255.0).round() as u8;
            rgba[i + 1] = (g * 255.0).round() as u8;
            rgba[i + 2] = (b * 255.0).round() as u8;
            rgba[i + 3] = 255;
        }
    }
    mark_picker(
        &mut rgba,
        n,
        n,
        (s0 * (n - 1) as f32).round() as i32,
        ((1.0 - v0) * (n - 1) as f32).round() as i32,
    );
    Raster {
        width: n,
        height: n,
        rgba,
    }
}

pub fn picker_hue_raster(hsv: [f32; 3], scale: f32) -> Raster {
    let s = theme::clamp_chrome(scale) as f64;
    let w = (HUE_BAR * s).round().max(1.0) as u32;
    let h = (PICKER * s).round().max(2.0) as u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let hue = y as f32 / (h - 1).max(1) as f32;
        let [r, g, b] = hsv_to_rgb(hue, 1.0, 1.0);
        let ru = (r * 255.0).round() as u8;
        let gu = (g * 255.0).round() as u8;
        let bu = (b * 255.0).round() as u8;
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            rgba[i] = ru;
            rgba[i + 1] = gu;
            rgba[i + 2] = bu;
            rgba[i + 3] = 255;
        }
    }
    let y = (hsv[0] * (h - 1) as f32).round() as i32;
    mark_picker(&mut rgba, w, h, (w / 2) as i32, y);
    Raster {
        width: w,
        height: h,
        rgba,
    }
}

fn mark_picker(rgba: &mut [u8], w: u32, h: u32, cx: i32, cy: i32) {
    for (dx, dy) in [
        (-3, 0),
        (3, 0),
        (0, -3),
        (0, 3),
        (-2, -2),
        (2, -2),
        (-2, 2),
        (2, 2),
    ] {
        let x = cx + dx;
        let y = cy + dy;
        if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
            continue;
        }
        let i = ((y as u32 * w + x as u32) * 4) as usize;
        rgba[i] = 255;
        rgba[i + 1] = 255;
        rgba[i + 2] = 255;
        rgba[i + 3] = 255;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brush_cycle_wraps() {
        let mut t = Tools::default();
        assert_eq!(t.brush_name(), "Ink Pen");
        t.cycle_brush(-1);
        assert_eq!(t.brush_name(), BRUSHES[BRUSHES.len() - 1]);
        t.cycle_brush(1);
        assert_eq!(t.brush_name(), "Ink Pen");
    }

    #[test]
    fn size_stays_in_range() {
        let mut t = Tools::default();
        for _ in 0..40 {
            t.bump_size(-1);
        }
        assert!((t.size - SIZE_MIN).abs() < 0.001);
        for _ in 0..80 {
            t.bump_size(1);
        }
        assert!((t.size - SIZE_MAX).abs() < 0.001);
    }

    #[test]
    fn draw_mode_does_not_select_source() {
        let cards = crate::edit::CardsLayout::of(
            &[literate_page::Card {
                id: "c".into(),
                x: SourceLayout::PAGE.x,
                y: SourceLayout::PAGE.y,
                w: SourceLayout::PAGE.max_w,
                h: 0.0,
                kind: literate_page::CELL_KIND_CODE.into(),
                text: "fn square() {}\n".into(),
                rot: 0.0,
                m: None,
                crop: None,
                hidden: false,
                opacity: 1.0,
                internal: false,
                script: String::new(),
                props: std::collections::BTreeMap::new(),
            }],
            1.0,
        );
        let (x, y) = (SourceLayout::PAGE.x + 80.0, SourceLayout::PAGE.y + 4.0);
        assert!(!would_select(false, false, x, y, &cards));
        assert!(would_select(true, false, x, y, &cards));
        assert!(would_select(false, true, x, y, &cards));
    }

    #[test]
    fn chips_are_hit_by_color_not_by_name() {
        let h = 900.0;
        let (ox, oy) = palette_origin(h, 1.0);
        assert_eq!(hit_swatch(ox + 4.0, oy + 4.0, h, 1.0), Some(0));
        assert_eq!(
            hit_swatch(ox + CHIP + CHIP_GAP + 4.0, oy + 4.0, h, 1.0),
            Some(1)
        );
        assert_eq!(hit_swatch(ox + 4.0, 10.0, h, 1.0), None);
        let strip = strip_raster(Some(0), 1.0);
        assert_eq!(strip.height, CHIP as u32);
        assert!(strip.rgba.len() >= 16);
        assert_eq!(strip.rgba[0], 236);
        let (bx, by) = brush_origin(h, 1.0);
        assert_eq!(hit_brush(bx + 4.0, by + 4.0, h, 1.0), Some(0));
        assert_eq!(hit_brush(bx + 4.0, oy + 4.0, h, 1.0), None);
    }

    #[test]
    fn bottom_bar_keeps_gaps_when_type_grows() {
        let h = 900.0;
        for scale in [1.0, 1.3, 2.0] {
            let bar = bottom_bar(h, scale);
            let tools_h = theme::overlay_line_h(scale) * TOOLS_LINES;
            let status_h = theme::status_line_h(scale) * STATUS_LINES;
            assert!(bar.brush_y + THUMB <= bar.palette_y, "scale {scale}");
            assert!(bar.palette_y + CHIP <= bar.tools_y, "scale {scale}");
            assert!(bar.tools_y + tools_h <= bar.status_y, "scale {scale}");
            assert!(bar.status_y + status_h <= h, "scale {scale}");
            assert!(bar.brush_y > 0.0, "scale {scale}");
        }
        let tight = bottom_bar(h, 1.0);
        let roomy = bottom_bar(h, 1.3);
        assert!(roomy.tools_y < tight.tools_y);
        assert!(roomy.status_y < tight.status_y);
    }

    #[test]
    fn overlay_hides_voice_unless_built() {
        let t = Tools::default().overlay("paper");
        assert_eq!(t.contains("hold V talk"), cfg!(feature = "voice"), "{t}");
        assert!(t.contains("W move"), "{t}");
    }

    #[test]
    fn hsv_round_trips_primary_colors() {
        for (c, _) in PALETTE {
            let hsv = rgb_to_hsv(*c);
            let [r, g, b] = hsv_to_rgb(hsv[0], hsv[1], hsv[2]);
            assert!((r - c[0]).abs() < 0.02, "{c:?} -> {hsv:?}");
            assert!((g - c[1]).abs() < 0.02, "{c:?}");
            assert!((b - c[2]).abs() < 0.02, "{c:?}");
        }
        let mut t = Tools::default();
        t.set_hsv([0.6, 0.8, 0.9]);
        assert!(!t.erase);
        assert!(t.color_name() == "custom" || t.color[2] > 0.5);
    }

    #[test]
    fn picker_and_layer_panel_have_hit_targets() {
        let h = 900.0;
        let w = 1440.0;
        let (sx, sy, _, _) = picker_sv_rect(h, 1.0);
        assert!(matches!(
            hit_picker(sx + 4.0, sy + 4.0, h, 1.0),
            Some(PickerHit::Sv { .. })
        ));
        let (hx, hy, _, hh) = picker_hue_rect(h, 1.0);
        assert!(matches!(
            hit_picker(hx + 2.0, hy + hh * 0.5, h, 1.0),
            Some(PickerHit::Hue(_))
        ));
        let (ox, oy) = layer_panel_origin(w, h, 1.0);
        assert_eq!(
            hit_layer_row(ox + 40.0, oy + 6.0 + ROW_H * 1.5, w, h, 3, 1.0),
            Some(0)
        );
        let (bx, by, bw, bh) = chrome_back_rect(h, 1.3);
        assert!(bw > 100.0 && bh > 40.0, "{bx} {by} {bw} {bh}");
        let bar = bottom_bar(h, 1.3);
        assert!(by <= bar.tools_y);
        assert!(by + bh >= bar.status_y);
    }
}
