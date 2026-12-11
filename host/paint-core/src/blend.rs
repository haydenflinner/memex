//! W3C Compositing and Blending Level 1 implementation.
//! Specification: <https://www.w3.org/TR/compositing-1/>
//!
//! Matches `host/web/memex/paint/shaders/compose.bento` across all W3C modes
//! (plus `Exclusion` and `LinearDodge`) in premultiplied RGBA8/f32.

use serde::{Deserialize, Serialize};

/// All 16 W3C Compositing & Blending Level 1 blend modes (plus `LinearDodge`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Darken,
    ColorBurn,
    Screen,
    Lighten,
    ColorDodge,
    LinearDodge,
    Overlay,
    SoftLight,
    HardLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    /// All 16 W3C Compositing & Blending Level 1 modes.
    pub const ALL_W3C: [BlendMode; 16] = [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::HardLight,
        BlendMode::SoftLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
    ];

    /// Mode index matching `compose.bento::compose_tile` where supported on GPU.
    /// Returns `None` for `Exclusion` (composited directly on CPU).
    pub const fn shader_mode_id(self) -> Option<u32> {
        match self {
            BlendMode::Normal => Some(0),
            BlendMode::Multiply => Some(1),
            BlendMode::Darken => Some(2),
            BlendMode::ColorBurn => Some(3),
            BlendMode::Screen => Some(4),
            BlendMode::Lighten => Some(5),
            BlendMode::ColorDodge => Some(6),
            BlendMode::LinearDodge => Some(7),
            BlendMode::Overlay => Some(8),
            BlendMode::SoftLight => Some(9),
            BlendMode::HardLight => Some(10),
            BlendMode::Difference => Some(11),
            BlendMode::Hue => Some(12),
            BlendMode::Saturation => Some(13),
            BlendMode::Color => Some(14),
            BlendMode::Luminosity => Some(15),
            BlendMode::Exclusion => None,
        }
    }

    pub fn from_name(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "multiply" => BlendMode::Multiply,
            "darken" => BlendMode::Darken,
            "color_burn" | "color-burn" | "colorburn" => BlendMode::ColorBurn,
            "screen" => BlendMode::Screen,
            "lighten" => BlendMode::Lighten,
            "color_dodge" | "color-dodge" | "colordodge" => BlendMode::ColorDodge,
            "linear_dodge" | "linear-dodge" | "add" => BlendMode::LinearDodge,
            "overlay" => BlendMode::Overlay,
            "soft_light" | "soft-light" | "softlight" => BlendMode::SoftLight,
            "hard_light" | "hard-light" | "hardlight" => BlendMode::HardLight,
            "difference" => BlendMode::Difference,
            "exclusion" => BlendMode::Exclusion,
            "hue" => BlendMode::Hue,
            "saturation" => BlendMode::Saturation,
            "color" => BlendMode::Color,
            "luminosity" => BlendMode::Luminosity,
            _ => BlendMode::Normal,
        }
    }

    pub const fn as_name(self) -> &'static str {
        match self {
            BlendMode::Normal => "normal",
            BlendMode::Multiply => "multiply",
            BlendMode::Darken => "darken",
            BlendMode::ColorBurn => "color_burn",
            BlendMode::Screen => "screen",
            BlendMode::Lighten => "lighten",
            BlendMode::ColorDodge => "color_dodge",
            BlendMode::LinearDodge => "linear_dodge",
            BlendMode::Overlay => "overlay",
            BlendMode::SoftLight => "soft_light",
            BlendMode::HardLight => "hard_light",
            BlendMode::Difference => "difference",
            BlendMode::Exclusion => "exclusion",
            BlendMode::Hue => "hue",
            BlendMode::Saturation => "saturation",
            BlendMode::Color => "color",
            BlendMode::Luminosity => "luminosity",
        }
    }
}

#[inline]
fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

#[inline]
fn clamp01_3(c: [f32; 3]) -> [f32; 3] {
    [clamp01(c[0]), clamp01(c[1]), clamp01(c[2])]
}

#[inline]
fn w3c_lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

#[inline]
fn w3c_sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1].max(c[2])) - c[0].min(c[1].min(c[2]))
}

#[inline]
fn w3c_clip_color(mut c: [f32; 3]) -> [f32; 3] {
    let l = w3c_lum(c);
    let n = c[0].min(c[1].min(c[2]));
    let x = c[0].max(c[1].max(c[2]));
    if n < 0.0 {
        let denom = (l - n).max(1e-6);
        c = [
            l + ((c[0] - l) * l) / denom,
            l + ((c[1] - l) * l) / denom,
            l + ((c[2] - l) * l) / denom,
        ];
    }
    if x > 1.0 {
        let denom = (x - l).max(1e-6);
        c = [
            l + ((c[0] - l) * (1.0 - l)) / denom,
            l + ((c[1] - l) * (1.0 - l)) / denom,
            l + ((c[2] - l) * (1.0 - l)) / denom,
        ];
    }
    clamp01_3(c)
}

#[inline]
fn w3c_set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - w3c_lum(c);
    w3c_clip_color([c[0] + d, c[1] + d, c[2] + d])
}

#[inline]
fn w3c_set_sat_sorted(cmin: f32, cmid: f32, cmax: f32, s: f32) -> [f32; 3] {
    if cmax > cmin {
        [0.0, ((cmid - cmin) * s) / (cmax - cmin), s]
    } else {
        [0.0, 0.0, 0.0]
    }
}

#[inline]
fn w3c_set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let [r, g, b] = c;
    if r <= g && r <= b {
        if g <= b {
            w3c_set_sat_sorted(r, g, b, s)
        } else {
            let v = w3c_set_sat_sorted(r, b, g, s);
            [v[0], v[2], v[1]]
        }
    } else if g <= r && g <= b {
        if r <= b {
            let v = w3c_set_sat_sorted(g, r, b, s);
            [v[1], v[0], v[2]]
        } else {
            let v = w3c_set_sat_sorted(g, b, r, s);
            [v[2], v[0], v[1]]
        }
    } else if r <= g {
        let v = w3c_set_sat_sorted(b, r, g, s);
        [v[1], v[2], v[0]]
    } else {
        let v = w3c_set_sat_sorted(b, g, r, s);
        [v[2], v[1], v[0]]
    }
}

#[inline]
fn blend_color_burn_ch(cb: f32, cs: f32) -> f32 {
    if cb >= 1.0 {
        1.0
    } else if cs <= 0.0 {
        0.0
    } else {
        1.0 - ((1.0 - cb) / cs).min(1.0)
    }
}

#[inline]
fn blend_color_dodge_ch(cb: f32, cs: f32) -> f32 {
    if cb <= 0.0 {
        0.0
    } else if cs >= 1.0 {
        1.0
    } else {
        (cb / (1.0 - cs)).min(1.0)
    }
}

#[inline]
fn blend_hard_light_ch(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        2.0 * cb * cs
    } else {
        let s2 = 2.0 * cs - 1.0;
        cb + s2 - cb * s2
    }
}

#[inline]
fn blend_soft_light_ch(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        cb - (1.0 - 2.0 * cs) * cb * (1.0 - cb)
    } else {
        let d = if cb <= 0.25 {
            ((16.0 * cb - 12.0) * cb + 4.0) * cb
        } else {
            cb.max(0.0).sqrt()
        };
        cb + (2.0 * cs - 1.0) * (d - cb)
    }
}

/// Evaluate any W3C blend mode on unpremultiplied `[0, 1]` RGB triples.
#[inline]
pub fn blend_rgb(cb: [f32; 3], cs: [f32; 3], mode: BlendMode) -> [f32; 3] {
    match mode {
        BlendMode::Normal => cs,
        BlendMode::Multiply => [cb[0] * cs[0], cb[1] * cs[1], cb[2] * cs[2]],
        BlendMode::Darken => [cb[0].min(cs[0]), cb[1].min(cs[1]), cb[2].min(cs[2])],
        BlendMode::ColorBurn => [
            blend_color_burn_ch(cb[0], cs[0]),
            blend_color_burn_ch(cb[1], cs[1]),
            blend_color_burn_ch(cb[2], cs[2]),
        ],
        BlendMode::Screen => [
            cb[0] + cs[0] - cb[0] * cs[0],
            cb[1] + cs[1] - cb[1] * cs[1],
            cb[2] + cs[2] - cb[2] * cs[2],
        ],
        BlendMode::Lighten => [cb[0].max(cs[0]), cb[1].max(cs[1]), cb[2].max(cs[2])],
        BlendMode::ColorDodge => [
            blend_color_dodge_ch(cb[0], cs[0]),
            blend_color_dodge_ch(cb[1], cs[1]),
            blend_color_dodge_ch(cb[2], cs[2]),
        ],
        BlendMode::LinearDodge => [
            (cb[0] + cs[0]).min(1.0),
            (cb[1] + cs[1]).min(1.0),
            (cb[2] + cs[2]).min(1.0),
        ],
        BlendMode::Overlay => [
            blend_hard_light_ch(cs[0], cb[0]),
            blend_hard_light_ch(cs[1], cb[1]),
            blend_hard_light_ch(cs[2], cb[2]),
        ],
        BlendMode::SoftLight => [
            blend_soft_light_ch(cb[0], cs[0]),
            blend_soft_light_ch(cb[1], cs[1]),
            blend_soft_light_ch(cb[2], cs[2]),
        ],
        BlendMode::HardLight => [
            blend_hard_light_ch(cb[0], cs[0]),
            blend_hard_light_ch(cb[1], cs[1]),
            blend_hard_light_ch(cb[2], cs[2]),
        ],
        BlendMode::Difference => [
            (cb[0] - cs[0]).abs(),
            (cb[1] - cs[1]).abs(),
            (cb[2] - cs[2]).abs(),
        ],
        BlendMode::Exclusion => [
            cb[0] + cs[0] - 2.0 * cb[0] * cs[0],
            cb[1] + cs[1] - 2.0 * cb[1] * cs[1],
            cb[2] + cs[2] - 2.0 * cb[2] * cs[2],
        ],
        BlendMode::Hue => w3c_set_lum(w3c_set_sat(cs, w3c_sat(cb)), w3c_lum(cb)),
        BlendMode::Saturation => w3c_set_lum(w3c_set_sat(cb, w3c_sat(cs)), w3c_lum(cb)),
        BlendMode::Color => w3c_set_lum(cs, w3c_lum(cb)),
        BlendMode::Luminosity => w3c_set_lum(cb, w3c_lum(cs)),
    }
}

/// Premultiplied source-over composite with W3C blend mode, opacity, and mask.
#[inline]
pub fn composite_premul(
    dst: [f32; 4],
    src_in: [f32; 4],
    opacity: f32,
    mask: f32,
    mode: BlendMode,
) -> [f32; 4] {
    let eff = clamp01(opacity) * clamp01(mask);
    let src = [
        src_in[0] * eff,
        src_in[1] * eff,
        src_in[2] * eff,
        src_in[3] * eff,
    ];
    let sa = clamp01(src[3]);
    let da = clamp01(dst[3]);
    if sa <= 1e-6 {
        return dst;
    }
    if mode == BlendMode::Normal {
        let keep = 1.0 - sa;
        return [
            clamp01(src[0] + dst[0] * keep),
            clamp01(src[1] + dst[1] * keep),
            clamp01(src[2] + dst[2] * keep),
            clamp01(sa + da * keep),
        ];
    }
    let inv_sa = 1.0 / sa.max(1e-6);
    let cs = clamp01_3([src[0] * inv_sa, src[1] * inv_sa, src[2] * inv_sa]);
    let cb = if da > 1e-6 {
        let inv_da = 1.0 / da;
        clamp01_3([dst[0] * inv_da, dst[1] * inv_da, dst[2] * inv_da])
    } else {
        [0.0; 3]
    };
    let cr = blend_rgb(cb, cs, mode);
    let out_rgb = [
        clamp01((1.0 - da) * src[0] + (1.0 - sa) * dst[0] + sa * da * cr[0]),
        clamp01((1.0 - da) * src[1] + (1.0 - sa) * dst[1] + sa * da * cr[1]),
        clamp01((1.0 - da) * src[2] + (1.0 - sa) * dst[2] + sa * da * cr[2]),
    ];
    let out_a = clamp01(sa + da * (1.0 - sa));
    [out_rgb[0], out_rgb[1], out_rgb[2], out_a]
}

#[inline]
pub fn unpack_rgba8(p: [u8; 4]) -> [f32; 4] {
    [
        p[0] as f32 / 255.0,
        p[1] as f32 / 255.0,
        p[2] as f32 / 255.0,
        p[3] as f32 / 255.0,
    ]
}

#[inline]
pub fn pack_rgba8(c: [f32; 4]) -> [u8; 4] {
    [
        (clamp01(c[0]) * 255.0 + 0.5) as u8,
        (clamp01(c[1]) * 255.0 + 0.5) as u8,
        (clamp01(c[2]) * 255.0 + 0.5) as u8,
        (clamp01(c[3]) * 255.0 + 0.5) as u8,
    ]
}

#[inline]
pub fn premul_rgba8(straight: [u8; 4]) -> [u8; 4] {
    let a = straight[3];
    if a == 255 {
        straight
    } else if a == 0 {
        [0, 0, 0, 0]
    } else {
        let af = a as f32 / 255.0;
        [
            (straight[0] as f32 * af + 0.5) as u8,
            (straight[1] as f32 * af + 0.5) as u8,
            (straight[2] as f32 * af + 0.5) as u8,
            a,
        ]
    }
}

#[inline]
pub fn unpremul_rgba8(premul: [u8; 4]) -> [u8; 4] {
    let a = premul[3];
    if a == 255 {
        premul
    } else if a == 0 {
        [0, 0, 0, 0]
    } else {
        let inv = 255.0 / a as f32;
        [
            (premul[0] as f32 * inv + 0.5).min(255.0) as u8,
            (premul[1] as f32 * inv + 0.5).min(255.0) as u8,
            (premul[2] as f32 * inv + 0.5).min(255.0) as u8,
            a,
        ]
    }
}

/// Composite `src` premultiplied RGBA8 slice over `dst` in-place.
pub fn composite_slice(
    dst: &mut [u8],
    src: &[u8],
    mask: Option<&[u8]>,
    opacity: f32,
    mode: BlendMode,
) {
    let count = (dst.len() / 4).min(src.len() / 4);
    for i in 0..count {
        let off = i * 4;
        let m = mask.map(|mb| mb[i] as f32 / 255.0).unwrap_or(1.0);
        if m <= 0.0 || src[off + 3] == 0 {
            continue;
        }
        let d = unpack_rgba8([dst[off], dst[off + 1], dst[off + 2], dst[off + 3]]);
        let s = unpack_rgba8([src[off], src[off + 1], src[off + 2], src[off + 3]]);
        let out = pack_rgba8(composite_premul(d, s, opacity, m, mode));
        dst[off..off + 4].copy_from_slice(&out);
    }
}
