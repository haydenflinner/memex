//! Analytic Gaussian-feathered fills and strokes.
//!
//! Ported from Makepad `draw/src/vector/feather.rs` (MIT License, Copyright
//! (c) 2023 Makepad B.V.). `host/web/memex/slug-feather-kit.lina` holds the
//! same contracts in Lina.
//!
//! A blur pass renders the shape to a texture and blurs it in two or more
//! passes, with a cost that grows with the radius. The feather reads the
//! signed distance to the path once and maps it through the Gaussian's
//! integral, so a soft shadow, a glow or a feathered cut-out costs one pass
//! at any radius.

use crate::slug::{
    band_list, band_of, build_bands, pack_curves, unpack_curve, BandMode, BandOptions, Curve,
};
use bytemuck::{Pod, Zeroable};

/// Which side of the edge receives the Gaussian ramp.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FeatherSide {
    /// Zero at the edge, full deep inside: feathered cut-outs, inner glows.
    Inside,
    /// Half coverage on the edge: soft shadows.
    #[default]
    Both,
    /// Full at the edge, fading outside: outer glows.
    Outside,
}

impl FeatherSide {
    /// The shader's encoding: -1 inside, 0 both, 1 outside.
    pub fn as_float(self) -> f32 {
        match self {
            Self::Inside => -1.0,
            Self::Both => 0.0,
            Self::Outside => 1.0,
        }
    }

    pub fn from_float(v: f32) -> Self {
        if v < -0.5 {
            Self::Inside
        } else if v > 0.5 {
            Self::Outside
        } else {
            Self::Both
        }
    }
}

/// The coverage of a Gaussian-blurred edge at signed distance `sd`
/// (positive inside) for blur radius `sigma`, through the shader's
/// closed-form erf. Below `sigma` 0.01 it is a one-unit anti-alias ramp.
// r[impl render.feather.cover]
// r[impl render.feather.radius]
pub fn feather_cover(sd: f32, sigma: f32, side: FeatherSide) -> f32 {
    if sigma <= 0.01 {
        return (0.5 + sd).clamp(0.0, 1.0);
    }
    let x = (sd * (std::f32::consts::FRAC_1_SQRT_2 / sigma)).clamp(-6.0, 6.0);
    let s = x * std::f32::consts::FRAC_2_SQRT_PI;
    let ss = s * s;
    let t = s + (0.24295 + (0.03395 + 0.0104 * ss) * ss) * (s * ss);
    let g = 0.5 + 0.5 * t / (1.0 + t * t).sqrt();
    match side {
        FeatherSide::Both => g,
        FeatherSide::Inside => (2.0 * g - 1.0).max(0.0),
        FeatherSide::Outside => (2.0 * g).min(1.0),
    }
}

/// The third header texel of a packed shape, as a uniform block:
/// `sigma`, side (-1, 0 or 1), non-zero flag and half width (negative for
/// a fill).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct FeatherUniform {
    pub sigma: f32,
    pub side: f32,
    pub nonzero: f32,
    pub half_width: f32,
}

impl FeatherUniform {
    pub fn new(sigma: f32, side: FeatherSide, nonzero: bool, half_width: Option<f32>) -> Self {
        Self {
            sigma: sigma.max(0.0),
            side: side.as_float(),
            nonzero: if nonzero { 1.0 } else { 0.0 },
            half_width: half_width.map_or(-1.0, |w| w.max(0.0)),
        }
    }
}

/// A straight piece of a flattened path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub a: [f32; 2],
    pub b: [f32; 2],
}

/// The segments of a closed polygon.
pub fn polygon_segments(points: &[[f32; 2]]) -> Vec<Segment> {
    let n = points.len();
    (0..n)
        .map(|i| Segment {
            a: points[i],
            b: points[(i + 1) % n],
        })
        .collect()
}

/// The distance from `p` to the segment.
pub fn segment_distance(s: &Segment, p: [f32; 2]) -> f32 {
    let d = [s.b[0] - s.a[0], s.b[1] - s.a[1]];
    let r = [p[0] - s.a[0], p[1] - s.a[1]];
    let t = ((r[0] * d[0] + r[1] * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-12)).clamp(0.0, 1.0);
    let n = [r[0] - d[0] * t, r[1] - d[1] * t];
    (n[0] * n[0] + n[1] * n[1]).sqrt()
}

/// The winding of a segment for the ray from `p` to +x, half-open in y.
pub fn segment_winding(s: &Segment, p: [f32; 2]) -> i32 {
    let d = [s.b[0] - s.a[0], s.b[1] - s.a[1]];
    let crosses_right = || s.a[0] + (p[1] - s.a[1]) * d[0] / d[1] > p[0];
    if s.a[1] <= p[1] && s.b[1] > p[1] {
        if crosses_right() {
            return 1;
        }
    } else if s.b[1] <= p[1] && s.a[1] > p[1] && crosses_right() {
        return -1;
    }
    0
}

fn inside_rule(w: i32, nonzero: bool) -> bool {
    if nonzero {
        w != 0
    } else {
        w % 2 != 0
    }
}

/// The signed distance from `p` to a filled path, positive inside.
// r[impl render.feather.distance]
pub fn fill_signed_distance(segments: &[Segment], nonzero: bool, p: [f32; 2]) -> f32 {
    let mut d = f32::MAX;
    let mut w = 0;
    for s in segments {
        d = d.min(segment_distance(s, p));
        w += segment_winding(s, p);
    }
    if inside_rule(w, nonzero) {
        d
    } else {
        -d
    }
}

/// The signed distance to a stroke of half width `half_width`.
pub fn stroke_signed_distance(segments: &[Segment], half_width: f32, p: [f32; 2]) -> f32 {
    let d = segments
        .iter()
        .map(|s| segment_distance(s, p))
        .fold(f32::MAX, f32::min);
    half_width - d
}

/// The exact signed distance to a rounded rectangle, positive inside.
pub fn rounded_rect_signed_distance(
    p: [f32; 2],
    center: [f32; 2],
    half: [f32; 2],
    radius: f32,
) -> f32 {
    let r = radius.min(half[0]).min(half[1]);
    let q = [
        (p[0] - center[0]).abs() - (half[0] - r),
        (p[1] - center[1]).abs() - (half[1] - r),
    ];
    let o = [q[0].max(0.0), q[1].max(0.0)];
    r - (o[0] * o[0] + o[1] * o[1]).sqrt() - q[0].max(q[1]).min(0.0)
}

/// A feathered shape packed for the GPU: segments as straight curves, and
/// bands that start with three header texels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeatherPack {
    pub curves: Vec<f32>,
    pub bands: Vec<f32>,
}

/// Pack `segments` with the feather's uniforms. The hull grows by
/// `3 sigma + half width + aa`, the farthest a pixel can be and still be
/// touched.
// r[impl render.feather.pack]
pub fn pack_feather(segments: &[Segment], uniform: FeatherUniform, aa: f32) -> FeatherPack {
    let curves: Vec<Curve> = segments.iter().map(|s| Curve::line(s.a, s.b)).collect();
    let mut data = Vec::with_capacity(curves.len() * 8);
    pack_curves(&mut data, &curves);
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for c in &curves {
        b[0] = b[0].min(c.min_x());
        b[1] = b[1].min(c.min_y());
        b[2] = b[2].max(c.max_x());
        b[3] = b[3].max(c.max_y());
    }
    let aa = if aa > 0.0 { aa } else { 1.0 };
    let reach = 3.0 * uniform.sigma + uniform.half_width.max(0.0) + aa;
    let bounds = [b[0] - reach, b[1] - reach, b[2] + reach, b[3] + reach];
    let mut bands = vec![0.0f32; 12];
    let (band_offset, band_count) = build_bands(
        0,
        &curves,
        &mut bands,
        BandOptions {
            bounds,
            count: (curves.len() / 8).clamp(1, 64),
            reach,
            mode: BandMode::Distance,
        },
    );
    bands[..12].copy_from_slice(&[
        0.0,
        curves.len() as f32,
        band_offset as f32,
        band_count as f32,
        bounds[0],
        bounds[1],
        bounds[2],
        bounds[3],
        uniform.sigma,
        uniform.side,
        uniform.nonzero,
        uniform.half_width,
    ]);
    FeatherPack {
        curves: data,
        bands,
    }
}

/// The signed distance at `p` read from the packed shape the way the
/// shader reads it: one horizontal band, its segments for both distance and
/// winding.
// r[impl render.feather.banded]
pub fn banded_signed_distance(pack: &FeatherPack, p: [f32; 2]) -> f32 {
    let b = &pack.bands;
    let count = b[3] as usize;
    if count == 0 {
        return -f32::MAX;
    }
    let band = b[2] as usize + band_of(p[1], b[5], b[7], count);
    let mut d = f32::MAX;
    let mut w = 0;
    for ci in band_list(b, band) {
        let c = unpack_curve(&pack.curves, ci);
        let s = Segment { a: c.p0, b: c.p2 };
        d = d.min(segment_distance(&s, p));
        w += segment_winding(&s, p);
    }
    if b[11] >= 0.0 {
        return b[11] - d;
    }
    if inside_rule(w, b[10] >= 0.5) {
        d
    } else {
        -d
    }
}

/// Feathered coverage from the packed shape, with its own sigma and side.
pub fn banded_cover(pack: &FeatherPack, p: [f32; 2]) -> f32 {
    feather_cover(
        banded_signed_distance(pack, p),
        pack.bands[8],
        FeatherSide::from_float(pack.bands[9]),
    )
}
