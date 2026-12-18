//! Slug curve-band glyph coverage with no bitmap atlas.
//!
//! Ported from Makepad `draw/src/text/slug_atlas.rs` and
//! `draw/src/vector/bands.rs` (MIT License, Copyright (c) 2023 Makepad B.V.).
//! The Slug method is by Eric Lengyel: he dedicated US patent 10,373,352 to
//! the public domain on 2026-03-17, and his reference shaders carry the MIT
//! License. `host/web/memex/slug-feather-kit.lina` holds the same contracts
//! in Lina, and `shaders/slug_band.wgsl` is the fragment shader.
//!
//! A bitmap or SDF atlas stores a glyph at one size, so a magnified glyph
//! blurs over many screen pixels. Slug stores the quadratic curves. The
//! shader solves each curve for the pixel's own ray, so the edge ramp is one
//! screen pixel wide at any zoom. Bands keep the cost low: each band lists
//! only the curves that cross it, sorted so a scan can stop early.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// Floats in one RGBA f32 texel.
pub const TEXEL_FLOATS: usize = 4;
/// Floats for one curve: two texels, `p0.xy p1.xy | p2.xy meta.zw`.
pub const CURVE_FLOATS: usize = 8;
/// Texels in one row of the curve texture.
pub const SLUG_ROW_TEXELS: usize = 4096;
/// The soft cap of the append-only curve buffer: 1 << 20 floats.
pub const SLUG_CAP_FLOATS: usize = 1 << 20;
/// The soft cap in bytes: 4 MiB.
pub const SLUG_CAP_BYTES: usize = SLUG_CAP_FLOATS * 4;
/// The tolerance that widens each band range, in band units.
const BAND_EPSILON: f32 = 1.0 / 1024.0;
/// Below this, a curve's quadratic term counts as zero (`1 / 65536`).
const LINEAR_EPSILON: f32 = 1.0 / 65536.0;

/// The curve-band fragment shader (WGSL).
// r[impl render.slug.shader]
pub const SLUG_BAND_WGSL: &str = include_str!("shaders/slug_band.wgsl");
/// The same shader for WebGL 2 (GLSL ES 3.00).
pub const SLUG_BAND_GLSL: &str = include_str!("shaders/slug_band.glsl");

/// Lengyel's root code, indexed by the signs of the three control values:
/// bit 0 says root 1 counts, a value over 1 says root 2 counts. This is
/// `(0x2E74 >> shift) & 0x0101`, written out.
pub const ROOT_CODES: [u32; 8] = [0, 256, 257, 256, 1, 257, 1, 0];

/// A quadratic Bézier curve from `p0` to `p2` with control point `p1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    pub p0: [f32; 2],
    pub p1: [f32; 2],
    pub p2: [f32; 2],
}

impl Curve {
    pub fn quad(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2]) -> Self {
        Self { p0, p1, p2 }
    }

    /// A straight line as a quadratic curve with its midpoint as control.
    pub fn line(a: [f32; 2], b: [f32; 2]) -> Self {
        Self {
            p0: a,
            p1: [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5],
            p2: b,
        }
    }

    pub fn max_x(&self) -> f32 {
        self.p0[0].max(self.p1[0]).max(self.p2[0])
    }

    pub fn max_y(&self) -> f32 {
        self.p0[1].max(self.p1[1]).max(self.p2[1])
    }

    pub fn min_x(&self) -> f32 {
        self.p0[0].min(self.p1[0]).min(self.p2[0])
    }

    pub fn min_y(&self) -> f32 {
        self.p0[1].min(self.p1[1]).min(self.p2[1])
    }

    fn is_horizontal(&self) -> bool {
        (self.p0[1] - self.p1[1]).abs() <= 0.000001 && (self.p0[1] - self.p2[1]).abs() <= 0.000001
    }

    fn is_vertical(&self) -> bool {
        (self.p0[0] - self.p1[0]).abs() <= 0.000001 && (self.p0[0] - self.p2[0]).abs() <= 0.000001
    }

    /// The two texels of this curve: `p0.xy p1.xy | p2.xy meta 0`.
    pub fn texels(&self, meta: f32) -> [f32; CURVE_FLOATS] {
        [
            self.p0[0], self.p0[1], self.p1[0], self.p1[1], self.p2[0], self.p2[1], meta, 0.0,
        ]
    }
}

/// Append each curve's two texels to `data`.
// r[impl render.slug.texels]
pub fn pack_curves(data: &mut Vec<f32>, curves: &[Curve]) {
    for curve in curves {
        data.extend_from_slice(&curve.texels(0.0));
    }
}

/// The curve at absolute curve index `index` of `data`.
pub fn unpack_curve(data: &[f32], index: usize) -> Curve {
    let b = index * CURVE_FLOATS;
    Curve {
        p0: [data[b], data[b + 1]],
        p1: [data[b + 2], data[b + 3]],
        p2: [data[b + 4], data[b + 5]],
    }
}

/// Coverage builds both axes and leaves out curves that run along the ray.
/// Distance builds horizontal bands only and keeps every curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandMode {
    Coverage,
    Distance,
}

/// How to band a list of curves.
#[derive(Clone, Copy, Debug)]
pub struct BandOptions {
    /// `[x0, y0, x1, y1]` in the curves' units.
    pub bounds: [f32; 4],
    /// Bands on each axis.
    pub count: usize,
    /// Padding of each curve's range, in the curves' units.
    pub reach: f32,
    pub mode: BandMode,
}

fn band_range(lo: f32, hi: f32, count: usize) -> (usize, usize) {
    let n = count as f32;
    let a = ((lo.clamp(0.0, 1.0) * n).floor() as usize).min(count - 1);
    let b = ((hi.clamp(0.0, 1.0) * n).floor() as usize).min(count - 1);
    (a.min(b), a.max(b))
}

/// The band of one coordinate, as the shader finds it.
pub fn band_of(v: f32, lo: f32, hi: f32, count: usize) -> usize {
    let size = (hi - lo).max(0.000001);
    let b = ((v - lo) / size * count as f32).floor().max(0.0) as usize;
    b.min(count.max(1) - 1)
}

/// Append the band layout of `curves` to `band_data`: one header texel
/// `(list texel, count, 0, 0)` per horizontal band, then per vertical band,
/// then the curve index lists four to a texel. Offsets are absolute texels
/// and indices are absolute curves. Returns (first header texel, bands per
/// axis).
// r[impl render.slug.bands]
pub fn build_bands(
    curve_offset: usize,
    curves: &[Curve],
    band_data: &mut Vec<f32>,
    options: BandOptions,
) -> (usize, usize) {
    let count = options.count;
    if curves.is_empty() || count == 0 {
        return (0, 0);
    }
    debug_assert_eq!(band_data.len() % TEXEL_FLOATS, 0);
    let both = options.mode == BandMode::Coverage;
    let offset = band_data.len() / TEXEL_FLOATS;
    let reach = options.reach.max(0.0);
    let [x0, y0, x1, y1] = options.bounds;
    let width = (x1 - x0).max(0.000001);
    let height = (y1 - y0).max(0.000001);
    let mut horizontal = vec![Vec::<usize>::new(); count];
    let mut vertical = vec![Vec::<usize>::new(); if both { count } else { 0 }];
    for (i, c) in curves.iter().enumerate() {
        if !both || reach > 0.0 || !c.is_horizontal() {
            let (lo, hi) = band_range(
                (c.min_y() - y0 - reach) / height - BAND_EPSILON,
                (c.max_y() - y0 + reach) / height + BAND_EPSILON,
                count,
            );
            for band in &mut horizontal[lo..=hi] {
                band.push(i);
            }
        }
        if both && (reach > 0.0 || !c.is_vertical()) {
            let (lo, hi) = band_range(
                (c.min_x() - x0 - reach) / width - BAND_EPSILON,
                (c.max_x() - x0 + reach) / width + BAND_EPSILON,
                count,
            );
            for band in &mut vertical[lo..=hi] {
                band.push(i);
            }
        }
    }
    if both {
        // A coverage scan stops at the first curve wholly behind the pixel,
        // so each list runs from the far end back. Ties keep curve order.
        for list in &mut horizontal {
            list.sort_by(|a, b| {
                curves[*b]
                    .max_x()
                    .partial_cmp(&curves[*a].max_x())
                    .unwrap_or(Ordering::Equal)
                    .then_with(|| a.cmp(b))
            });
        }
        for list in &mut vertical {
            list.sort_by(|a, b| {
                curves[*b]
                    .max_y()
                    .partial_cmp(&curves[*a].max_y())
                    .unwrap_or(Ordering::Equal)
                    .then_with(|| a.cmp(b))
            });
        }
    }
    let lists: Vec<&Vec<usize>> = horizontal.iter().chain(vertical.iter()).collect();
    let mut at = offset + lists.len();
    for list in &lists {
        band_data.extend_from_slice(&[at as f32, list.len() as f32, 0.0, 0.0]);
        at += list.len().div_ceil(4);
    }
    for list in &lists {
        for chunk in list.chunks(4) {
            let mut texel = [0.0f32; TEXEL_FLOATS];
            for (k, id) in chunk.iter().enumerate() {
                texel[k] = (curve_offset + id) as f32;
            }
            band_data.extend_from_slice(&texel);
        }
    }
    (offset, count)
}

/// The curve indices of the band whose header is texel `band` of `data`.
pub fn band_list(data: &[f32], band: usize) -> Vec<usize> {
    let start = data[band * 4] as usize * 4;
    let n = data[band * 4 + 1] as usize;
    (0..n).map(|j| data[start + j] as usize).collect()
}

/// Which roots of a curve cross the ray, from its control values relative
/// to the ray.
// r[impl render.slug.root-code]
pub fn root_code(a: f32, b: f32, c: f32) -> u32 {
    let s = usize::from(a < 0.0) + 2 * usize::from(b < 0.0) + 4 * usize::from(c < 0.0);
    ROOT_CODES[s]
}

/// The x offsets from `sample` where the curve crosses the horizontal line
/// through it, for the parameters `t1 <= t2`.
pub fn horiz_roots(c: &Curve, sample: [f32; 2]) -> (f32, f32) {
    let p0 = [c.p0[0] - sample[0], c.p0[1] - sample[1]];
    let p1 = [c.p1[0] - sample[0], c.p1[1] - sample[1]];
    let p2 = [c.p2[0] - sample[0], c.p2[1] - sample[1]];
    let a = [p0[0] - p1[0] * 2.0 + p2[0], p0[1] - p1[1] * 2.0 + p2[1]];
    let b = [p0[0] - p1[0], p0[1] - p1[1]];
    let x_at = |t: f32| (a[0] * t - b[0] * 2.0) * t + p0[0];
    if a[1].abs() < LINEAR_EPSILON {
        if b[1].abs() < 1e-12 {
            return (p0[0], p0[0]);
        }
        let t = p0[1] * (0.5 / b[1]);
        return (x_at(t), x_at(t));
    }
    let d = (b[1] * b[1] - a[1] * p0[1]).max(0.0).sqrt();
    (x_at((b[1] - d) / a[1]), x_at((b[1] + d) / a[1]))
}

/// The y offsets where the curve crosses the vertical line through `sample`.
pub fn vert_roots(c: &Curve, sample: [f32; 2]) -> (f32, f32) {
    let swapped = Curve {
        p0: [c.p0[1], c.p0[0]],
        p1: [c.p1[1], c.p1[0]],
        p2: [c.p2[1], c.p2[0]],
    };
    horiz_roots(&swapped, [sample[1], sample[0]])
}

fn saturate(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// The winding number at `sample`: the signed count of crossings of the
/// ray to +x, the limit of Slug coverage as the pixel shrinks to a point.
// r[impl render.slug.winding]
pub fn winding_at(curves: &[Curve], sample: [f32; 2]) -> i32 {
    let mut w = 0;
    for c in curves {
        let code = root_code(
            c.p0[1] - sample[1],
            c.p1[1] - sample[1],
            c.p2[1] - sample[1],
        );
        if code != 0 {
            let (r0, r1) = horiz_roots(c, sample);
            if code & 1 != 0 && r0 > 0.0 {
                w += 1;
            }
            if code > 1 && r1 > 0.0 {
                w -= 1;
            }
        }
    }
    w
}

/// Running coverage of one axis.
#[derive(Clone, Copy, Debug, Default)]
struct AxisCover {
    cov: f32,
    wgt: f32,
}

impl AxisCover {
    /// Divide by the pixel size, so the ramp is one screen pixel at any zoom.
    // r[impl render.slug.magnify]
    fn add_horiz(&mut self, c: &Curve, sample: [f32; 2], px: f32) {
        let code = root_code(
            c.p0[1] - sample[1],
            c.p1[1] - sample[1],
            c.p2[1] - sample[1],
        );
        if code == 0 {
            return;
        }
        let (r0, r1) = horiz_roots(c, sample);
        let (r0, r1) = (r0 / px, r1 / px);
        if code & 1 != 0 {
            self.cov += saturate(r0 + 0.5);
            self.wgt = self.wgt.max(saturate(1.0 - r0.abs() * 2.0));
        }
        if code > 1 {
            self.cov -= saturate(r1 + 0.5);
            self.wgt = self.wgt.max(saturate(1.0 - r1.abs() * 2.0));
        }
    }

    fn add_vert(&mut self, c: &Curve, sample: [f32; 2], py: f32) {
        let code = root_code(
            c.p0[0] - sample[0],
            c.p1[0] - sample[0],
            c.p2[0] - sample[0],
        );
        if code == 0 {
            return;
        }
        let (r0, r1) = vert_roots(c, sample);
        let (r0, r1) = (r0 / py, r1 / py);
        if code & 1 != 0 {
            self.cov -= saturate(r0 + 0.5);
            self.wgt = self.wgt.max(saturate(1.0 - r0.abs() * 2.0));
        }
        if code > 1 {
            self.cov += saturate(r1 + 0.5);
            self.wgt = self.wgt.max(saturate(1.0 - r1.abs() * 2.0));
        }
    }
}

fn mix_cover(h: AxisCover, v: AxisCover) -> f32 {
    let both = (h.cov * h.wgt + v.cov * v.wgt).abs() / (h.wgt + v.wgt).max(LINEAR_EPSILON);
    saturate(both.max(h.cov.abs().min(v.cov.abs())))
}

/// Slug coverage of `curves` for the pixel centred on `sample` that is
/// `px` by `py` curve units: every curve, no bands.
// r[impl render.slug.coverage]
pub fn slug_coverage(curves: &[Curve], sample: [f32; 2], px: f32, py: f32) -> f32 {
    let mut h = AxisCover::default();
    let mut v = AxisCover::default();
    for c in curves {
        h.add_horiz(c, sample, px);
        v.add_vert(c, sample, py);
    }
    mix_cover(h, v)
}

/// One glyph in the atlas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlugGlyph {
    pub curve_offset: usize,
    pub curve_count: usize,
    pub band_offset: usize,
    pub band_count: usize,
    /// Band bounds `[x0, y0, x1, y1]` in em units.
    pub bounds: [f32; 4],
    /// The atlas generation the glyph was built in.
    pub generation: u64,
}

/// The answer of [`SlugAtlas::glyph`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SlugLookup {
    /// In the atlas and on the GPU.
    Ready(SlugGlyph),
    /// In the atlas; the GPU does not have its texels yet.
    NeedsUpload(SlugGlyph),
    /// No outline (a space): nothing to draw.
    Empty,
}

/// A rectangle of texels to upload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexRect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// The texels from `old_texels` to `new_texels` as one rectangle: part of
/// one row, or whole rows when the tail crosses a row.
pub fn appended_dirty_rect(width: usize, old_texels: usize, new_texels: usize) -> Option<TexRect> {
    if width == 0 || new_texels <= old_texels {
        return None;
    }
    let start_row = old_texels / width;
    let end_row = (new_texels - 1) / width;
    if start_row == end_row {
        return Some(TexRect {
            x: old_texels % width,
            y: start_row,
            w: new_texels - old_texels,
            h: 1,
        });
    }
    Some(TexRect {
        x: 0,
        y: start_row,
        w: width,
        h: end_row - start_row + 1,
    })
}

/// Bands on each axis for a glyph of `n` curves: one per four, 1 to 16.
pub fn slug_band_count(n: usize) -> usize {
    (n / 4).clamp(1, 16)
}

fn curve_bounds(curves: &[Curve]) -> [f32; 4] {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for c in curves {
        b[0] = b[0].min(c.min_x());
        b[1] = b[1].min(c.min_y());
        b[2] = b[2].max(c.max_x());
        b[3] = b[3].max(c.max_y());
    }
    b
}

/// The append-only atlas of glyph blocks in one RGBA f32 texture.
#[derive(Debug)]
pub struct SlugAtlas {
    data: Vec<f32>,
    row_texels: usize,
    cap_floats: usize,
    generation: u64,
    uploaded_generation: u64,
    uploaded_floats: usize,
    glyphs: HashMap<u64, SlugGlyph>,
    empty: HashSet<u64>,
    needs_reset: bool,
    dirty: bool,
}

impl Default for SlugAtlas {
    fn default() -> Self {
        Self::new(SLUG_ROW_TEXELS, SLUG_CAP_FLOATS)
    }
}

impl SlugAtlas {
    pub fn new(row_texels: usize, cap_floats: usize) -> Self {
        Self {
            data: Vec::new(),
            row_texels: row_texels.max(2),
            cap_floats,
            generation: 0,
            uploaded_generation: 0,
            uploaded_floats: 0,
            glyphs: HashMap::new(),
            empty: HashSet::new(),
            needs_reset: false,
            dirty: false,
        }
    }

    /// The texture data, row by row.
    pub fn data(&self) -> &[f32] {
        &self.data
    }

    pub fn bytes(&self) -> usize {
        self.data.len() * 4
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn needs_reset(&self) -> bool {
        self.needs_reset
    }

    /// Look up glyph `key`, and build it from `curves` on a miss.
    // r[impl render.slug.atlas]
    pub fn glyph(&mut self, key: u64, curves: &[Curve]) -> SlugLookup {
        if let Some(g) = self.glyphs.get(&key) {
            return if g.generation <= self.uploaded_generation {
                SlugLookup::Ready(*g)
            } else {
                SlugLookup::NeedsUpload(*g)
            };
        }
        if self.empty.contains(&key) || curves.is_empty() {
            self.empty.insert(key);
            return SlugLookup::Empty;
        }
        let bounds = curve_bounds(curves);
        let options = BandOptions {
            bounds,
            count: slug_band_count(curves.len()),
            reach: 0.0,
            mode: BandMode::Coverage,
        };
        let mut probe = Vec::new();
        build_bands(0, curves, &mut probe, options);
        let block = curves.len() * 2 + probe.len() / TEXEL_FLOATS;
        // Curves sit on whole curve slots of two texels.
        if (self.data.len() / TEXEL_FLOATS) % 2 == 1 {
            self.data.extend_from_slice(&[0.0; TEXEL_FLOATS]);
        }
        // The shader reads a glyph's bands along one row, so a block that
        // does not fit in the rest of this row starts the next one.
        let left = self.row_texels - (self.data.len() / TEXEL_FLOATS) % self.row_texels;
        if block > left && left < self.row_texels {
            self.data.resize(self.data.len() + left * TEXEL_FLOATS, 0.0);
        }
        let curve_offset = self.data.len() / CURVE_FLOATS;
        pack_curves(&mut self.data, curves);
        let (band_offset, band_count) = build_bands(curve_offset, curves, &mut self.data, options);
        self.generation += 1;
        self.dirty = true;
        // Good for this frame; the reset waits for the frame boundary.
        if self.data.len() > self.cap_floats {
            self.needs_reset = true;
        }
        let g = SlugGlyph {
            curve_offset,
            curve_count: curves.len(),
            band_offset,
            band_count,
            bounds,
            generation: self.generation,
        };
        self.glyphs.insert(key, g);
        SlugLookup::NeedsUpload(g)
    }

    /// At a frame boundary: past the cap, drop every glyph and start the
    /// buffer again. The caller redraws, so visible glyphs build again.
    // r[impl render.slug.reset]
    pub fn reset_if_needed(&mut self) -> bool {
        if !self.needs_reset {
            return false;
        }
        self.needs_reset = false;
        self.data.clear();
        self.glyphs.clear();
        self.empty.clear();
        self.uploaded_floats = 0;
        self.dirty = true;
        self.generation += 1;
        true
    }

    /// The texels to upload since the last call, or `None`.
    pub fn prepare(&mut self) -> Option<TexRect> {
        if !self.dirty {
            return None;
        }
        self.dirty = false;
        let total = self.data.len().div_ceil(TEXEL_FLOATS);
        let rect = if self.uploaded_floats == 0 {
            Some(TexRect {
                x: 0,
                y: 0,
                w: self.row_texels,
                h: total.div_ceil(self.row_texels).max(1),
            })
        } else {
            appended_dirty_rect(self.row_texels, self.uploaded_floats / TEXEL_FLOATS, total)
        };
        self.uploaded_floats = self.data.len();
        self.uploaded_generation = self.generation;
        rect
    }

    /// Coverage of glyph `g` read from the packed texels the way the
    /// fragment shader reads them.
    // r[impl render.slug.banded]
    pub fn coverage_banded(&self, g: &SlugGlyph, sample: [f32; 2], px: f32, py: f32) -> f32 {
        if g.band_count == 0 {
            return 0.0;
        }
        let [x0, y0, x1, y1] = g.bounds;
        let hb = g.band_offset + band_of(sample[1], y0, y1, g.band_count);
        let vb = g.band_offset + g.band_count + band_of(sample[0], x0, x1, g.band_count);
        let mut h = AxisCover::default();
        let mut v = AxisCover::default();
        for ci in band_list(&self.data, hb) {
            let c = unpack_curve(&self.data, ci);
            if (c.max_x() - sample[0]) / px < -0.5 {
                break;
            }
            h.add_horiz(&c, sample, px);
        }
        for ci in band_list(&self.data, vb) {
            let c = unpack_curve(&self.data, ci);
            if (c.max_y() - sample[1]) / py < -0.5 {
                break;
            }
            v.add_vert(&c, sample, py);
        }
        mix_cover(h, v)
    }
}
