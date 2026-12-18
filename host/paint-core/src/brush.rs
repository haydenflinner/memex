//! Brush engine: all built-in presets, stabilizer, arc-length resampler,
//! pressure/velocity/tilt dynamics, symmetry, wet/smudge/blur/liquify/eraser modes,
//! deterministic PCG32 scatter, and dab SDF + 10 procedural pattern masks matching `dab.bento`.

use crate::blend::{pack_rgba8, unpack_rgba8};
use crate::io::encode_png;
use crate::tiles::{DirtyTileRecorder, TileStore, TILE_SIZE};

pub mod input_value {
    /// Dynamic input value for brush parameter overrides (`brush_graph_set_input`).
    #[derive(Debug, Clone, PartialEq)]
    pub enum InputValue {
        Scalar(f32),
        Bool(bool),
        Int(i32),
        String(String),
        Color([f32; 4]),
    }
}

/// Base brush diameter reference (1.0 size = 512 px; matches `host/app` `SIZE_DEFAULT = 0.05` ≈ 25 px -> radius ~12 px, or scaled cleanly).
/// Note: `host/app/src/tools.rs` uses `SIZE_DEFAULT = 0.05` ("5px" badge = `size * 100.0`).
/// A reference diameter of 100.0 makes `size = 0.05` paint a clean 5 px stroke, and `size = 0.12` a 12 px marker.
pub const BRUSH_SIZE_REFERENCE_PX: f32 = 100.0;

/// Procedural dab pattern kinds matching `host/web/memex/paint/shaders/dab.bento`.
pub const PATTERN_NONE: u32 = 0;
pub const PATTERN_CHECKER: u32 = 1;
pub const PATTERN_DASHES: u32 = 2;
pub const PATTERN_DIAGONALS: u32 = 3;
pub const PATTERN_BAYER: u32 = 4;
pub const PATTERN_DOT_GRID: u32 = 5;
pub const PATTERN_GRID: u32 = 6;
pub const PATTERN_SCANLINES: u32 = 7;
pub const PATTERN_SPECKLE: u32 = 8;
pub const PATTERN_CROSSHATCH: u32 = 9;
pub const PATTERN_HALFTONE: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BrushMode {
    #[default]
    Paint,
    Erase,
    Smudge,
    Blur,
    Liquify,
    Wet,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum SymmetryMode {
    #[default]
    None,
    Horizontal(f32),
    Vertical(f32),
    Quadrant(f32, f32),
    Radial {
        cx: f32,
        cy: f32,
        count: u32,
    },
}

#[derive(Debug, Clone)]
pub struct BrushPreset {
    pub name: &'static str,
    pub default_size: f32,
    pub softness: f32,
    pub flow: f32,
    pub spacing: f32,
    pub aspect: f32,
    pub angle: f32,
    pub scatter: f32,
    pub stabilize: f32,
    pub pressure_size: f32,
    pub pressure_flow: f32,
    pub velocity_thin: f32,
    pub tilt_elongate: f32,
    pub pattern: u32,
    pub mode: BrushMode,
    pub wet_mix: f32,
    pub paper_grain: Option<u32>,
}

impl BrushPreset {
    pub fn by_name(name: &str) -> Self {
        let key = name.trim().to_ascii_lowercase();
        let mut p = Self {
            name: "Ink Pen",
            default_size: 0.05,
            softness: 0.12,
            flow: 0.96,
            spacing: 0.16,
            aspect: 1.0,
            angle: 0.0,
            scatter: 0.0,
            stabilize: 0.25,
            pressure_size: 0.35,
            pressure_flow: 0.15,
            velocity_thin: 0.08,
            tilt_elongate: 0.15,
            pattern: PATTERN_NONE,
            mode: BrushMode::Paint,
            wet_mix: 0.0,
            paper_grain: None,
        };
        match key.as_str() {
            "ink pen" | "ink_pen" | "fine ink" => {
                p.name = "Ink Pen";
                p.softness = 0.08;
                p.flow = 0.98;
                p.spacing = 0.14;
            }
            "charcoal" => {
                p.name = "Charcoal";
                p.default_size = 0.16;
                p.softness = 0.35;
                p.flow = 0.72;
                p.spacing = 0.18;
                p.scatter = 0.18;
                p.pattern = PATTERN_SPECKLE;
                p.paper_grain = Some(1);
            }
            "airbrush" => {
                p.name = "Airbrush";
                p.default_size = 0.28;
                p.softness = 0.95;
                p.flow = 0.22;
                p.spacing = 0.15;
                p.pressure_flow = 0.75;
            }
            "highlighter" => {
                p.name = "Highlighter";
                p.default_size = 0.22;
                p.softness = 0.05;
                p.flow = 0.32;
                p.aspect = 0.32;
                p.angle = 0.55;
                p.spacing = 0.12;
            }
            "calligraphy" => {
                p.name = "Calligraphy";
                p.default_size = 0.12;
                p.softness = 0.06;
                p.flow = 0.98;
                p.aspect = 0.24;
                p.angle = 0.65;
                p.spacing = 0.10;
                p.tilt_elongate = 0.5;
            }
            "rough ink" | "rough_ink" => {
                p.name = "Rough Ink";
                p.default_size = 0.09;
                p.softness = 0.15;
                p.flow = 0.92;
                p.scatter = 0.12;
                p.pattern = PATTERN_SPECKLE;
                p.paper_grain = Some(0);
            }
            "hair" => {
                p.name = "Hair";
                p.default_size = 0.10;
                p.softness = 0.15;
                p.flow = 0.78;
                p.aspect = 0.35;
                p.spacing = 0.14;
                p.scatter = 0.22;
            }
            "sponge" => {
                p.name = "Sponge";
                p.default_size = 0.24;
                p.softness = 0.45;
                p.flow = 0.55;
                p.spacing = 0.28;
                p.scatter = 0.32;
                p.pattern = PATTERN_SPECKLE;
            }
            "smooth watercolor" | "smooth_watercolor" => {
                p.name = "Smooth Watercolor";
                p.default_size = 0.22;
                p.softness = 0.72;
                p.flow = 0.36;
                p.spacing = 0.18;
                p.mode = BrushMode::Wet;
                p.wet_mix = 0.45;
                p.paper_grain = Some(2);
            }
            "rough watercolor" | "rough_watercolor" => {
                p.name = "Rough Watercolor";
                p.default_size = 0.24;
                p.softness = 0.62;
                p.flow = 0.42;
                p.spacing = 0.20;
                p.scatter = 0.14;
                p.mode = BrushMode::Wet;
                p.wet_mix = 0.55;
                p.paper_grain = Some(2);
            }
            "pencil" => {
                p.name = "Pencil";
                p.default_size = 0.06;
                p.softness = 0.25;
                p.flow = 0.78;
                p.spacing = 0.15;
                p.paper_grain = Some(0);
            }
            "crosshatch" => {
                p.name = "Crosshatch";
                p.default_size = 0.18;
                p.softness = 0.2;
                p.flow = 0.85;
                p.pattern = PATTERN_CROSSHATCH;
            }
            "halftone" => {
                p.name = "Halftone";
                p.default_size = 0.20;
                p.softness = 0.35;
                p.flow = 0.88;
                p.pattern = PATTERN_HALFTONE;
            }
            "dither" => {
                p.name = "Dither";
                p.default_size = 0.18;
                p.softness = 0.45;
                p.flow = 0.90;
                p.pattern = PATTERN_BAYER;
            }
            "checker" => {
                p.name = "Checker";
                p.default_size = 0.18;
                p.softness = 0.15;
                p.flow = 0.92;
                p.pattern = PATTERN_CHECKER;
            }
            "scanlines" => {
                p.name = "Scanlines";
                p.default_size = 0.18;
                p.softness = 0.15;
                p.flow = 0.90;
                p.pattern = PATTERN_SCANLINES;
            }
            "diagonals" => {
                p.name = "Diagonals";
                p.default_size = 0.18;
                p.softness = 0.15;
                p.flow = 0.90;
                p.pattern = PATTERN_DIAGONALS;
            }
            "dot grid" | "dot_grid" => {
                p.name = "Dot Grid";
                p.default_size = 0.18;
                p.softness = 0.15;
                p.flow = 0.90;
                p.pattern = PATTERN_DOT_GRID;
            }
            "dashes" => {
                p.name = "Dashes";
                p.default_size = 0.18;
                p.softness = 0.15;
                p.flow = 0.90;
                p.pattern = PATTERN_DASHES;
            }
            "grid" => {
                p.name = "Grid";
                p.default_size = 0.18;
                p.softness = 0.15;
                p.flow = 0.90;
                p.pattern = PATTERN_GRID;
            }
            "speckle" => {
                p.name = "Speckle";
                p.default_size = 0.20;
                p.softness = 0.25;
                p.flow = 0.88;
                p.pattern = PATTERN_SPECKLE;
            }
            "smudge" => {
                p.name = "Smudge";
                p.default_size = 0.18;
                p.softness = 0.65;
                p.flow = 0.65;
                p.spacing = 0.15;
                p.mode = BrushMode::Smudge;
                p.wet_mix = 0.85;
            }
            "blur" => {
                p.name = "Blur";
                p.default_size = 0.20;
                p.softness = 0.70;
                p.flow = 0.50;
                p.spacing = 0.25;
                p.mode = BrushMode::Blur;
            }
            "liquify" => {
                p.name = "Liquify";
                p.default_size = 0.24;
                p.softness = 0.75;
                p.flow = 0.60;
                p.spacing = 0.18;
                p.mode = BrushMode::Liquify;
            }
            "eraser" => {
                p.name = "Eraser";
                p.default_size = 0.14;
                p.softness = 0.15;
                p.flow = 1.0;
                p.mode = BrushMode::Erase;
            }
            _ => {}
        }
        p
    }
}

#[derive(Debug, Clone)]
pub struct BrushState {
    pub preset: BrushPreset,
    pub size: f32,
    pub stabilize: f32,
    pub flow_override: Option<f32>,
    pub erase_override: bool,
    pub color: [f32; 4],
    pub symmetry: SymmetryMode,
    pub seed: u32,
}

impl Default for BrushState {
    fn default() -> Self {
        let preset = BrushPreset::by_name("Ink Pen");
        Self {
            size: preset.default_size,
            stabilize: preset.stabilize,
            preset,
            flow_override: None,
            erase_override: false,
            color: [0.95, 0.42, 0.18, 1.0],
            symmetry: SymmetryMode::None,
            seed: 42,
        }
    }
}

impl BrushState {
    pub fn load(&mut self, name: &str) {
        self.preset = BrushPreset::by_name(name);
        self.size = self.preset.default_size;
        self.stabilize = self.preset.stabilize;
        self.flow_override = None;
    }

    pub fn effective_mode(&self) -> BrushMode {
        if self.erase_override {
            BrushMode::Erase
        } else {
            self.preset.mode
        }
    }

    pub fn base_radius_px(&self) -> f32 {
        (self.size * BRUSH_SIZE_REFERENCE_PX * 0.5).max(0.75)
    }

    pub fn effective_flow(&self) -> f32 {
        self.flow_override.unwrap_or(self.preset.flow).clamp(0.01, 1.0)
    }
}

/// Deterministic PCG32 hash matching `dab.bento::pcg_u32`.
#[inline]
pub fn pcg_u32(v_in: u32) -> u32 {
    let state = v_in.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let shift = (state >> 28).wrapping_add(4);
    let word = ((state >> shift) ^ state).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

#[inline]
pub fn bayer4(x: u32, y: u32) -> f32 {
    const TABLE: [f32; 16] = [
        0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0,
    ];
    let idx = (((y & 3) << 2) | (x & 3)) as usize;
    (TABLE[idx] + 0.5) / 16.0
}

/// Circle / calligraphic ellipse SDF mask in `[0, 1]`, matching `dab.bento::dab_sdf_mask`.
#[inline]
pub fn dab_sdf_mask(dx: f32, dy: f32, radius: f32, softness: f32, aspect: f32, angle: f32) -> f32 {
    let r = radius.max(0.25);
    let c = angle.cos();
    let s = angle.sin();
    let rx = dx * c + dy * s;
    let ry = (-dx * s + dy * c) / aspect.max(0.08);
    let dist = (rx * rx + ry * ry).sqrt() / r;
    if dist >= 1.0 {
        return 0.0;
    }
    let inner = (1.0 - softness.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    if dist <= inner {
        return 1.0;
    }
    let t = ((1.0 - dist) / (1.0 - inner).max(1e-4)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Procedural dab pattern mask matching `dab.bento::dab_pattern_mask`.
#[inline]
pub fn dab_pattern_mask(wx: i32, wy: i32, base_cov: f32, pattern: u32, seed: u32) -> f32 {
    if pattern == PATTERN_NONE {
        return base_cov;
    }
    let ux = (wx & 65535) as u32;
    let uy = (wy & 65535) as u32;
    match pattern {
        PATTERN_CHECKER => {
            if (((ux >> 1) ^ (uy >> 1)) & 1) == 0 {
                base_cov
            } else {
                0.0
            }
        }
        PATTERN_DASHES => {
            if ((ux & 3) < 3) && ((uy & 1) == 0) {
                base_cov
            } else {
                0.0
            }
        }
        PATTERN_DIAGONALS => {
            if (ux + uy).is_multiple_of(3) {
                base_cov
            } else {
                0.0
            }
        }
        PATTERN_BAYER => {
            if base_cov * 0.78 > bayer4(ux, uy) {
                1.0
            } else {
                0.0
            }
        }
        PATTERN_DOT_GRID => {
            if ux.is_multiple_of(3) && uy.is_multiple_of(3) {
                base_cov
            } else {
                0.0
            }
        }
        PATTERN_GRID => {
            if ((ux & 3) == 0) || ((uy & 3) == 0) {
                base_cov
            } else {
                0.0
            }
        }
        PATTERN_SCANLINES => {
            if (uy & 1) == 0 {
                base_cov
            } else {
                0.0
            }
        }
        PATTERN_SPECKLE => {
            let h = pcg_u32(ux ^ pcg_u32(uy ^ pcg_u32(seed.wrapping_add(13))));
            let r = (h & 65535) as f32 / 65536.0;
            if r < base_cov * 0.65 {
                1.0
            } else {
                0.0
            }
        }
        PATTERN_CROSSHATCH => {
            let d1 = (ux + uy).is_multiple_of(4);
            let d2 = (ux + 65536 - uy).is_multiple_of(4) && (base_cov > 0.35);
            if d1 || d2 {
                base_cov
            } else {
                0.0
            }
        }
        _ => {
            // Halftone
            let hx = (ux % 4) as f32 - 1.5;
            let hy = (uy % 4) as f32 - 1.5;
            let r = (hx * hx + hy * hy).sqrt() / 2.2;
            if r <= base_cov.clamp(0.0, 1.0).sqrt() {
                1.0
            } else {
                0.0
            }
        }
    }
}

/// Parameters for a single dab stamp (mirrors `dab.bento::DabParams`).
#[derive(Debug, Clone, Copy)]
pub struct DabStamp {
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub softness: f32,
    pub aspect: f32,
    pub angle: f32,
    pub flow: f32,
    pub erase: bool,
    pub pattern: u32,
    pub seed: u32,
    pub color: [f32; 4],
}

/// Stamp a single dab onto a flat premultiplied RGBA8 buffer `(w × h)` at world origin `(ox, oy)`
/// with exact parity to `dab.bento::stamp_dab`.
pub fn stamp_dab_buffer(buf: &mut [u8], w: u32, h: u32, ox: i32, oy: i32, dab: &DabStamp) {
    let wi = w as usize;
    let hi = h as usize;
    for ly in 0..hi {
        let wy = oy + ly as i32;
        let dy = wy as f32 + 0.5 - dab.cy;
        for lx in 0..wi {
            let wx = ox + lx as i32;
            let dx = wx as f32 + 0.5 - dab.cx;
            let m0 = dab_sdf_mask(dx, dy, dab.radius, dab.softness, dab.aspect, dab.angle);
            if m0 > 1e-5 {
                let m = dab_pattern_mask(wx, wy, m0, dab.pattern, dab.seed);
                let sa = (m * dab.flow * dab.color[3]).clamp(0.0, 1.0);
                if sa > 1e-5 {
                    let o = (ly * wi + lx) * 4;
                    let dst = unpack_rgba8([buf[o], buf[o + 1], buf[o + 2], buf[o + 3]]);
                    let keep = 1.0 - sa;
                    let out = if dab.erase {
                        [dst[0] * keep, dst[1] * keep, dst[2] * keep, dst[3] * keep]
                    } else {
                        [
                            dab.color[0] * sa + dst[0] * keep,
                            dab.color[1] * sa + dst[1] * keep,
                            dab.color[2] * sa + dst[2] * keep,
                            sa + dst[3] * keep,
                        ]
                    };
                    buf[o..o + 4].copy_from_slice(&pack_rgba8(out));
                }
            }
        }
    }
}

/// Active stroke interpolation state (stabilizer, arc-length spacing accumulator, wet pickup color).
#[derive(Debug, Clone)]
pub struct StrokeSession {
    pub last_x: f32,
    pub last_y: f32,
    pub last_pressure: f32,
    pub last_time_ms: f64,
    pub smooth_x: f32,
    pub smooth_y: f32,
    pub carry_dist: f32,
    pub started: bool,
    pub dab_index: u32,
    pub pickup_color: [f32; 4],
}

impl Default for StrokeSession {
    fn default() -> Self {
        Self {
            last_x: 0.0,
            last_y: 0.0,
            last_pressure: 0.5,
            last_time_ms: 0.0,
            smooth_x: 0.0,
            smooth_y: 0.0,
            carry_dist: 0.0,
            started: false,
            dab_index: 0,
            pickup_color: [0.0; 4],
        }
    }
}

impl StrokeSession {
    /// Process an incoming stroke point, rasterizing interpolated dabs into `tiles`
    /// (recording dirty tiles in `recorder` and respecting optional `selection`).
    #[allow(clippy::too_many_arguments)]
    pub fn stroke_to(
        &mut self,
        tiles: &mut TileStore,
        selection: Option<&TileStore>,
        mut recorder: Option<&mut DirtyTileRecorder>,
        brush: &BrushState,
        x: f32,
        y: f32,
        pressure: f32,
        x_tilt: f32,
        y_tilt: f32,
        rotation: f32,
        time_ms: f64,
    ) {
        let p = if pressure > 0.0 {
            pressure.clamp(0.05, 1.0)
        } else {
            0.5
        };

        if !self.started {
            self.started = true;
            self.last_x = x;
            self.last_y = y;
            self.smooth_x = x;
            self.smooth_y = y;
            self.last_pressure = p;
            self.last_time_ms = time_ms;
            self.carry_dist = 0.0;
            self.pickup_color = sample_rgba_at(tiles, x, y, brush.color);
            self.stamp_with_symmetry(
                tiles,
                selection,
                recorder.as_deref_mut(),
                brush,
                x,
                y,
                0.0,
                0.0,
                p,
                0.0,
                x_tilt,
                y_tilt,
                rotation,
            );
            return;
        }

        // Exponential moving-average stabilizer
        let stab = brush.stabilize.clamp(0.0, 0.92);
        let alpha = 1.0 - stab * 0.75;
        let nx = self.smooth_x + (x - self.smooth_x) * alpha;
        let ny = self.smooth_y + (y - self.smooth_y) * alpha;
        let dx = nx - self.last_x;
        let dy = ny - self.last_y;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist < 1e-4 {
            return;
        }
        let dt = (time_ms - self.last_time_ms).max(1.0) as f32;
        let velocity = (dist / dt).clamp(0.0, 4.0);

        let base_r = brush.base_radius_px();
        let step = (base_r * 2.0 * brush.preset.spacing).max(0.75);
        let mut t_dist = step - self.carry_dist;
        while t_dist <= dist {
            let u = (t_dist / dist).clamp(0.0, 1.0);
            let px = self.last_x + dx * u;
            let py = self.last_y + dy * u;
            let pp = self.last_pressure + (p - self.last_pressure) * u;
            self.stamp_with_symmetry(
                tiles,
                selection,
                recorder.as_deref_mut(),
                brush,
                px,
                py,
                dx / dist,
                dy / dist,
                pp,
                velocity,
                x_tilt,
                y_tilt,
                rotation,
            );
            t_dist += step;
        }
        self.carry_dist = (self.carry_dist + dist) % step;
        self.last_x = nx;
        self.last_y = ny;
        self.smooth_x = nx;
        self.smooth_y = ny;
        self.last_pressure = p;
        self.last_time_ms = time_ms;
    }

    #[allow(clippy::too_many_arguments)]
    fn stamp_with_symmetry(
        &mut self,
        tiles: &mut TileStore,
        selection: Option<&TileStore>,
        mut recorder: Option<&mut DirtyTileRecorder>,
        brush: &BrushState,
        cx: f32,
        cy: f32,
        dir_x: f32,
        dir_y: f32,
        pressure: f32,
        velocity: f32,
        x_tilt: f32,
        y_tilt: f32,
        rotation: f32,
    ) {
        let mut pts = Vec::with_capacity(8);
        pts.push((cx, cy, dir_x, dir_y));
        match brush.symmetry {
            SymmetryMode::None => {}
            SymmetryMode::Horizontal(axis_x) => {
                pts.push((2.0 * axis_x - cx, cy, -dir_x, dir_y));
            }
            SymmetryMode::Vertical(axis_y) => {
                pts.push((cx, 2.0 * axis_y - cy, dir_x, -dir_y));
            }
            SymmetryMode::Quadrant(ax, ay) => {
                pts.push((2.0 * ax - cx, cy, -dir_x, dir_y));
                pts.push((cx, 2.0 * ay - cy, dir_x, -dir_y));
                pts.push((2.0 * ax - cx, 2.0 * ay - cy, -dir_x, -dir_y));
            }
            SymmetryMode::Radial {
                cx: ox,
                cy: oy,
                count,
            } => {
                let n = count.clamp(2, 16);
                let rx = cx - ox;
                let ry = cy - oy;
                for k in 1..n {
                    let a = std::f32::consts::TAU * (k as f32) / (n as f32);
                    let (s, c) = a.sin_cos();
                    pts.push((
                        ox + rx * c - ry * s,
                        oy + rx * s + ry * c,
                        dir_x * c - dir_y * s,
                        dir_x * s + dir_y * c,
                    ));
                }
            }
        }

        for (px, py, dx, dy) in pts {
            self.stamp_single(
                tiles,
                selection,
                recorder.as_deref_mut(),
                brush,
                px,
                py,
                dx,
                dy,
                pressure,
                velocity,
                x_tilt,
                y_tilt,
                rotation,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn stamp_single(
        &mut self,
        tiles: &mut TileStore,
        selection: Option<&TileStore>,
        recorder: Option<&mut DirtyTileRecorder>,
        brush: &BrushState,
        cx: f32,
        cy: f32,
        dir_x: f32,
        dir_y: f32,
        pressure: f32,
        velocity: f32,
        x_tilt: f32,
        y_tilt: f32,
        rotation: f32,
    ) {
        self.dab_index = self.dab_index.wrapping_add(1);
        let seed = brush.seed.wrapping_add(self.dab_index);

        let p_scale = 1.0 - brush.preset.pressure_size + brush.preset.pressure_size * pressure;
        let v_scale = (1.0 - brush.preset.velocity_thin * (velocity * 0.25)).clamp(0.4, 1.0);
        let radius = (brush.base_radius_px() * p_scale * v_scale).max(0.6);

        let p_flow = 1.0 - brush.preset.pressure_flow + brush.preset.pressure_flow * pressure;
        let flow = (brush.effective_flow() * p_flow).clamp(0.01, 1.0);

        let tilt_mag = (x_tilt * x_tilt + y_tilt * y_tilt).sqrt().clamp(0.0, 1.0);
        let aspect = (brush.preset.aspect * (1.0 - brush.preset.tilt_elongate * tilt_mag * 0.5))
            .clamp(0.12, 1.0);
        let angle = brush.preset.angle + rotation;

        // Optional deterministic scatter
        let (sx, sy) = if brush.preset.scatter > 0.0 {
            let h1 = (pcg_u32(seed ^ 0x9e37_79b9) & 0xffff) as f32 / 32768.0 - 1.0;
            let h2 = (pcg_u32(seed ^ 0x7f4a_7c15) & 0xffff) as f32 / 32768.0 - 1.0;
            (
                cx + h1 * radius * brush.preset.scatter,
                cy + h2 * radius * brush.preset.scatter,
            )
        } else {
            (cx, cy)
        };

        let extent = (radius / aspect.min(1.0)).ceil() as i32 + 2;
        let x0 = sx.floor() as i32 - extent;
        let y0 = sy.floor() as i32 - extent;
        let x1 = sx.ceil() as i32 + extent;
        let y1 = sy.ceil() as i32 + extent;
        let bw = (x1 - x0 + 1).max(0) as u32;
        let bh = (y1 - y0 + 1).max(0) as u32;
        if bw == 0 || bh == 0 {
            return;
        }

        if let Some(rec) = recorder {
            rec.touch_rect(tiles, x0, y0, bw, bh);
        }

        let mode = brush.effective_mode();
        if tiles.bpp == 1 {
            // Painting directly onto an R8 mask layer (luminance of color or erase)
            let target_val = if mode == BrushMode::Erase {
                0.0
            } else {
                (0.299 * brush.color[0] + 0.587 * brush.color[1] + 0.114 * brush.color[2])
                    .clamp(0.0, 1.0)
            };
            for wy in y0..=y1 {
                let dy = wy as f32 + 0.5 - sy;
                for wx in x0..=x1 {
                    if let Some(sel) = selection {
                        if sel.get_mask(wx, wy) == 0 {
                            continue;
                        }
                    }
                    let dx = wx as f32 + 0.5 - sx;
                    let m0 = dab_sdf_mask(dx, dy, radius, brush.preset.softness, aspect, angle);
                    if m0 <= 1e-5 {
                        continue;
                    }
                    let m = dab_pattern_mask(wx, wy, m0, brush.preset.pattern, seed);
                    let sa = (m * flow).clamp(0.0, 1.0);
                    if sa <= 1e-5 {
                        continue;
                    }
                    let old = tiles.get_mask(wx, wy) as f32 / 255.0;
                    let next = old + (target_val - old) * sa;
                    tiles.set_mask(wx, wy, (next.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                }
            }
            return;
        }

        match mode {
            BrushMode::Paint | BrushMode::Erase | BrushMode::Wet => {
                let mut color = brush.color;
                if mode == BrushMode::Wet {
                    let under = sample_rgba_at(tiles, sx, sy, color);
                    let mix = brush.preset.wet_mix.clamp(0.0, 0.9);
                    if under[3] > 0.05 {
                        for c in 0..3 {
                            self.pickup_color[c] =
                                self.pickup_color[c] * (1.0 - mix) + under[c] * mix;
                            color[c] = color[c] * (1.0 - mix * 0.6) + self.pickup_color[c] * (mix * 0.6);
                        }
                    }
                }
                let erase = mode == BrushMode::Erase;
                for wy in y0..=y1 {
                    let dy = wy as f32 + 0.5 - sy;
                    for wx in x0..=x1 {
                        let sel_m = selection
                            .map(|sel| sel.get_mask(wx, wy) as f32 / 255.0)
                            .unwrap_or(1.0);
                        if sel_m <= 0.0 {
                            continue;
                        }
                        let dx = wx as f32 + 0.5 - sx;
                        let m0 = dab_sdf_mask(dx, dy, radius, brush.preset.softness, aspect, angle);
                        if m0 <= 1e-5 {
                            continue;
                        }
                        let mut m = dab_pattern_mask(wx, wy, m0, brush.preset.pattern, seed);
                        if let Some(variant) = brush.preset.paper_grain {
                            let u = (wx.rem_euclid(TILE_SIZE as i32) as f32) / TILE_SIZE as f32;
                            let v = (wy.rem_euclid(TILE_SIZE as i32) as f32) / TILE_SIZE as f32;
                            let grain = crate::filters::paper_grain_sample(u, v, variant);
                            m *= 0.45 + 0.55 * grain;
                        }
                        let sa = (m * flow * color[3] * sel_m).clamp(0.0, 1.0);
                        if sa <= 1e-5 {
                            continue;
                        }
                        let dst = unpack_rgba8(tiles.get_pixel_rgba(wx, wy));
                        let keep = 1.0 - sa;
                        let out = if erase {
                            [dst[0] * keep, dst[1] * keep, dst[2] * keep, dst[3] * keep]
                        } else {
                            [
                                color[0] * sa + dst[0] * keep,
                                color[1] * sa + dst[1] * keep,
                                color[2] * sa + dst[2] * keep,
                                sa + dst[3] * keep,
                            ]
                        };
                        tiles.set_pixel_rgba(wx, wy, pack_rgba8(out));
                    }
                }
            }
            BrushMode::Smudge => {
                let under = sample_rgba_at(tiles, sx, sy, self.pickup_color);
                for wy in y0..=y1 {
                    let dy = wy as f32 + 0.5 - sy;
                    for wx in x0..=x1 {
                        let sel_m = selection
                            .map(|sel| sel.get_mask(wx, wy) as f32 / 255.0)
                            .unwrap_or(1.0);
                        if sel_m <= 0.0 {
                            continue;
                        }
                        let dx = wx as f32 + 0.5 - sx;
                        let m = dab_sdf_mask(dx, dy, radius, brush.preset.softness, aspect, angle);
                        let sa = (m * flow * sel_m).clamp(0.0, 1.0);
                        if sa <= 1e-5 {
                            continue;
                        }
                        let dst = unpack_rgba8(tiles.get_pixel_rgba(wx, wy));
                        let out = [
                            dst[0] + (self.pickup_color[0] * self.pickup_color[3] - dst[0]) * sa,
                            dst[1] + (self.pickup_color[1] * self.pickup_color[3] - dst[1]) * sa,
                            dst[2] + (self.pickup_color[2] * self.pickup_color[3] - dst[2]) * sa,
                            dst[3] + (self.pickup_color[3] - dst[3]) * sa,
                        ];
                        tiles.set_pixel_rgba(wx, wy, pack_rgba8(out));
                    }
                }
                let mix = 1.0 - brush.preset.wet_mix.clamp(0.1, 0.95);
                for (channel, sample) in self.pickup_color.iter_mut().zip(under) {
                    *channel = *channel * (1.0 - mix) + sample * mix;
                }
            }
            BrushMode::Blur => {
                let snap = tiles.read_rect(x0 - 1, y0 - 1, bw + 2, bh + 2);
                let sw = (bw + 2) as usize;
                for ly in 0..bh as usize {
                    let wy = y0 + ly as i32;
                    let dy = wy as f32 + 0.5 - sy;
                    for lx in 0..bw as usize {
                        let wx = x0 + lx as i32;
                        let sel_m = selection
                            .map(|sel| sel.get_mask(wx, wy) as f32 / 255.0)
                            .unwrap_or(1.0);
                        if sel_m <= 0.0 {
                            continue;
                        }
                        let dx = wx as f32 + 0.5 - sx;
                        let m = dab_sdf_mask(dx, dy, radius, brush.preset.softness, aspect, angle);
                        let sa = (m * flow * sel_m).clamp(0.0, 1.0);
                        if sa <= 1e-5 {
                            continue;
                        }
                        let mut acc = [0.0f32; 4];
                        for ky in 0..=2usize {
                            for kx in 0..=2usize {
                                let o = ((ly + ky) * sw + (lx + kx)) * 4;
                                let p = unpack_rgba8([snap[o], snap[o + 1], snap[o + 2], snap[o + 3]]);
                                for c in 0..4 {
                                    acc[c] += p[c] / 9.0;
                                }
                            }
                        }
                        let cur = unpack_rgba8(tiles.get_pixel_rgba(wx, wy));
                        let out = [
                            cur[0] + (acc[0] - cur[0]) * sa,
                            cur[1] + (acc[1] - cur[1]) * sa,
                            cur[2] + (acc[2] - cur[2]) * sa,
                            cur[3] + (acc[3] - cur[3]) * sa,
                        ];
                        tiles.set_pixel_rgba(wx, wy, pack_rgba8(out));
                    }
                }
            }
            BrushMode::Liquify => {
                let pad = (radius * 0.5).ceil() as i32 + 2;
                let snap = tiles.read_rect(
                    x0 - pad,
                    y0 - pad,
                    bw + (pad * 2) as u32,
                    bh + (pad * 2) as u32,
                );
                let sw = (bw + (pad * 2) as u32) as i32;
                let sh = (bh + (pad * 2) as u32) as i32;
                let push = (radius * 0.35 * flow).clamp(0.5, pad as f32);
                for ly in 0..bh as i32 {
                    let wy = y0 + ly;
                    let dy = wy as f32 + 0.5 - sy;
                    for lx in 0..bw as i32 {
                        let wx = x0 + lx;
                        let sel_m = selection
                            .map(|sel| sel.get_mask(wx, wy) as f32 / 255.0)
                            .unwrap_or(1.0);
                        if sel_m <= 0.0 {
                            continue;
                        }
                        let dx = wx as f32 + 0.5 - sx;
                        let m = dab_sdf_mask(dx, dy, radius, brush.preset.softness, aspect, angle);
                        if m <= 1e-5 {
                            continue;
                        }
                        let src_lx = (lx + pad - (dir_x * push * m * sel_m).round() as i32)
                            .clamp(0, sw - 1);
                        let src_ly = (ly + pad - (dir_y * push * m * sel_m).round() as i32)
                            .clamp(0, sh - 1);
                        let o = (src_ly * sw + src_lx) as usize * 4;
                        tiles.set_pixel_rgba(wx, wy, [snap[o], snap[o + 1], snap[o + 2], snap[o + 3]]);
                    }
                }
            }
        }
    }
}

fn sample_rgba_at(tiles: &TileStore, x: f32, y: f32, fallback: [f32; 4]) -> [f32; 4] {
    if tiles.bpp != 4 {
        return fallback;
    }
    let px = tiles.get_pixel_rgba(x.floor() as i32, y.floor() as i32);
    if px[3] == 0 {
        return fallback;
    }
    let u = unpack_rgba8(px);
    let a = u[3].max(1e-6);
    [(u[0] / a).clamp(0.0, 1.0), (u[1] / a).clamp(0.0, 1.0), (u[2] / a).clamp(0.0, 1.0), u[3]]
}

/// Render a 48×48 PNG preview of a brush dab.
pub fn render_dab_preview_png(preset: &BrushPreset, color: [f32; 4]) -> Vec<u8> {
    let sz = 48u32;
    let mut buf = vec![0u8; (sz * sz * 4) as usize];
    let dab = DabStamp {
        cx: sz as f32 * 0.5,
        cy: sz as f32 * 0.5,
        radius: sz as f32 * 0.36,
        softness: preset.softness,
        aspect: preset.aspect,
        angle: preset.angle,
        flow: preset.flow.max(0.4),
        erase: false,
        pattern: preset.pattern,
        seed: 17,
        color,
    };
    stamp_dab_buffer(&mut buf, sz, sz, 0, 0, &dab);
    let straight = crate::io::straight_from_premul(&buf);
    encode_png(sz, sz, &straight).unwrap_or_default()
}

/// Render a 128×48 S-curve PNG stroke preview for a brush preset.
pub fn render_stroke_preview_png(preset: &BrushPreset, color: [f32; 4]) -> Vec<u8> {
    let w = 128u32;
    let h = 48u32;
    let mut tiles = TileStore::new_rgba();
    let brush = BrushState {
        preset: preset.clone(),
        size: (preset.default_size * 0.9).clamp(0.06, 0.22),
        color,
        erase_override: false,
        ..Default::default()
    };
    let mut sess = StrokeSession::default();
    for i in 0..32 {
        let t = i as f32 / 31.0;
        let x = 14.0 + t * (w as f32 - 28.0);
        let y = h as f32 * 0.5 + (t * std::f32::consts::TAU).sin() * (h as f32 * 0.26);
        let p = 0.25 + 0.75 * (t * std::f32::consts::PI).sin();
        sess.stroke_to(
            &mut tiles,
            None,
            None,
            &brush,
            x,
            y,
            p,
            0.0,
            0.0,
            0.0,
            i as f64 * 12.0,
        );
    }
    let premul = tiles.read_rect(0, 0, w, h);
    let straight = crate::io::straight_from_premul(&premul);
    encode_png(w, h, &straight).unwrap_or_default()
}
