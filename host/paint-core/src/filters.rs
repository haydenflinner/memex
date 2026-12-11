//! Static image filters, animated veils, and procedural seamless paper grain.
//! Matches `host/web/memex/paint/shaders/{filters,veils,paper}.bento` for bit-level GPU/CPU parity,
//! plus additional native filters (`desaturate`, `sepia`, `sharpen`, `threshold`, `posterize`,
//! `color_balance`, `drop_shadow`, `vignette`).

use crate::blend::{pack_rgba8, unpack_rgba8};

#[inline]
fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

#[inline]
fn clamp01_3(c: [f32; 3]) -> [f32; 3] {
    [clamp01(c[0]), clamp01(c[1]), clamp01(c[2])]
}

#[inline]
fn pcg_u32(v_in: u32) -> u32 {
    let state = v_in.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let shift = (state >> 28).wrapping_add(4);
    let word = ((state >> shift) ^ state).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

#[inline]
fn hash21(ix: u32, iy: u32, seed: u32) -> f32 {
    let h = pcg_u32(ix ^ pcg_u32(iy ^ pcg_u32(seed)));
    (h & 0x00ff_ffff) as f32 / 16_777_216.0
}

pub fn rgb_to_hsv(c: [f32; 3]) -> [f32; 3] {
    let cmax = c[0].max(c[1].max(c[2]));
    let cmin = c[0].min(c[1].min(c[2]));
    let d = cmax - cmin;
    let mut h = 0.0f32;
    if d > 1e-6 {
        if cmax == c[0] {
            h = (c[1] - c[2]) / d;
            if h < 0.0 {
                h += 6.0;
            }
        } else if cmax == c[1] {
            h = (c[2] - c[0]) / d + 2.0;
        } else {
            h = (c[0] - c[1]) / d + 4.0;
        }
        h /= 6.0;
    }
    let s = if cmax > 1e-6 { d / cmax } else { 0.0 };
    [h, s, cmax]
}

pub fn hsv_to_rgb(hsv: [f32; 3]) -> [f32; 3] {
    let h = hsv[0] - hsv[0].floor();
    let s = clamp01(hsv[1]);
    let v = clamp01(hsv[2]);
    let h6 = h * 6.0;
    let sector = h6.floor();
    let f = h6 - sector;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    let mut si = sector as i32;
    if si < 0 {
        si += 6;
    }
    if si >= 6 {
        si -= 6;
    }
    match si {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// Static filter variants supported by `PaintEngine::apply_filter`.
#[derive(Debug, Clone)]
pub enum FilterKind {
    Invert,
    BrightnessContrast {
        brightness: f32,
        contrast: f32,
    },
    Hsv {
        hue_deg: f32,
        sat_delta: f32,
        val_delta: f32,
    },
    Levels {
        in_black: f32,
        in_white: f32,
        gamma: f32,
        out_black: f32,
        out_white: f32,
    },
    BlackAndWhite {
        wr: f32,
        wg: f32,
        wb: f32,
    },
    Curves {
        lut: [f32; 33],
    },
    Pixelate {
        block_size: f32,
    },
    GaussianBlur {
        radius: f32,
    },
    ChromaticAberration {
        rx: f32,
        ry: f32,
        bx: f32,
        by: f32,
    },
    Kuwahara {
        radius: f32,
    },
    Desaturate,
    Sepia {
        amount: f32,
    },
    Sharpen {
        amount: f32,
    },
    Threshold {
        cutoff: f32,
    },
    Posterize {
        levels: u32,
    },
    ColorBalance {
        shadows: [f32; 3],
        midtones: [f32; 3],
        highlights: [f32; 3],
    },
    DropShadow {
        dx: i32,
        dy: i32,
        blur: f32,
        color: [f32; 4],
    },
    Vignette {
        strength: f32,
        radius: f32,
    },
}

impl FilterKind {
    /// Returns `(shader_kind, params8, optional_lut)` if this filter maps directly to
    /// `filters.bento::apply_static_filter` on GPU.
    pub fn gpu_spec(&self) -> Option<(u32, [f32; 8], Option<[f32; 33]>)> {
        match *self {
            FilterKind::Invert => Some((0, [0.0; 8], None)),
            FilterKind::BrightnessContrast {
                brightness,
                contrast,
            } => Some((1, [brightness, contrast, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], None)),
            FilterKind::Hsv {
                hue_deg,
                sat_delta,
                val_delta,
            } => Some((2, [hue_deg, sat_delta, val_delta, 0.0, 0.0, 0.0, 0.0, 0.0], None)),
            FilterKind::Levels {
                in_black,
                in_white,
                gamma,
                out_black,
                out_white,
            } => Some((
                3,
                [in_black, in_white, gamma, out_black, out_white, 0.0, 0.0, 0.0],
                None,
            )),
            FilterKind::BlackAndWhite { wr, wg, wb } => {
                Some((4, [wr, wg, wb, 0.0, 0.0, 0.0, 0.0, 0.0], None))
            }
            FilterKind::Desaturate => Some((4, [0.2126, 0.7152, 0.0722, 0.0, 0.0, 0.0, 0.0, 0.0], None)),
            FilterKind::Curves { lut } => Some((5, [0.0; 8], Some(lut))),
            FilterKind::Pixelate { block_size } => {
                Some((6, [block_size, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], None))
            }
            FilterKind::GaussianBlur { radius } => {
                Some((7, [radius, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], None))
            }
            FilterKind::ChromaticAberration { rx, ry, bx, by } => {
                Some((8, [rx, ry, bx, by, 0.0, 0.0, 0.0, 0.0], None))
            }
            FilterKind::Kuwahara { radius } => {
                Some((9, [radius, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], None))
            }
            _ => None,
        }
    }
}

/// Animated procedural veils matching `veils.bento::apply_veil`.
#[derive(Debug, Clone, Copy)]
pub enum VeilKind {
    Grain { amount: f32, speed: f32 },
    RainyGlass { density: f32, speed: f32 },
    Vhs { intensity: f32, speed: f32 },
    Frozen { frost: f32 },
}

impl VeilKind {
    pub fn gpu_spec(self) -> (u32, f32, f32) {
        match self {
            VeilKind::Grain { amount, speed } => (0, amount, speed),
            VeilKind::RainyGlass { density, speed } => (1, density, speed),
            VeilKind::Vhs { intensity, speed } => (2, intensity, speed),
            VeilKind::Frozen { frost } => (3, frost, 0.0),
        }
    }
}

#[inline]
fn gaussian_weight(dist: f32, sigma: f32) -> f32 {
    let s = sigma.max(1e-4);
    let q = dist / s;
    (-0.5 * q * q).exp()
}

fn filter_levels_ch(x: f32, ib: f32, iw: f32, gamma: f32, ob: f32, ow: f32) -> f32 {
    if ib == 0.0 && iw == 1.0 && gamma == 1.0 && ob == 0.0 && ow == 1.0 {
        return x;
    }
    if x <= ib {
        return ob;
    }
    if x >= iw {
        return ow;
    }
    let span = (iw - ib).max(1e-6);
    let n = clamp01((x - ib) / span);
    let g = gamma.max(1e-4);
    clamp01(ob + (ow - ob) * n.powf(1.0 / g))
}

/// Apply a static filter on a premultiplied RGBA8 buffer `(w × h)` on CPU.
pub fn apply_filter_cpu(src: &[u8], w: u32, h: u32, filter: &FilterKind) -> Vec<u8> {
    let wi = w as usize;
    let hi = h as usize;
    let total = wi * hi;
    let mut dst = vec![0u8; total * 4];
    if total == 0 {
        return dst;
    }

    let sample = |x: i32, y: i32| -> [f32; 4] {
        let sx = x.clamp(0, wi as i32 - 1) as usize;
        let sy = y.clamp(0, hi as i32 - 1) as usize;
        let o = (sy * wi + sx) * 4;
        unpack_rgba8([src[o], src[o + 1], src[o + 2], src[o + 3]])
    };

    if let FilterKind::DropShadow {
        dx,
        dy,
        blur,
        color,
    } = *filter
    {
        let mut alpha_map = vec![0.0f32; total];
        for py in 0..hi {
            for px in 0..wi {
                let sx = px as i32 - dx;
                let sy = py as i32 - dy;
                if sx >= 0 && sy >= 0 && sx < wi as i32 && sy < hi as i32 {
                    alpha_map[py * wi + px] = src[(sy as usize * wi + sx as usize) * 4 + 3] as f32 / 255.0;
                }
            }
        }
        let rad = (blur + 0.5).clamp(0.0, 8.0) as i32;
        let sigma = (blur * 0.5).max(0.5);
        for py in 0..hi {
            for px in 0..wi {
                let mut acc = 0.0f32;
                let mut wsum = 0.0f32;
                if rad > 0 {
                    for ky in -rad..=rad {
                        for kx in -rad..=rad {
                            let sx = (px as i32 + kx).clamp(0, wi as i32 - 1) as usize;
                            let sy = (py as i32 + ky).clamp(0, hi as i32 - 1) as usize;
                            let wt = gaussian_weight(((kx * kx + ky * ky) as f32).sqrt(), sigma);
                            acc += alpha_map[sy * wi + sx] * wt;
                            wsum += wt;
                        }
                    }
                } else {
                    acc = alpha_map[py * wi + px];
                    wsum = 1.0;
                }
                let sh_a = clamp01((acc / wsum.max(1e-6)) * color[3]);
                let sh = [color[0] * sh_a, color[1] * sh_a, color[2] * sh_a, sh_a];
                let fg = sample(px as i32, py as i32);
                // Composite original foreground OVER drop shadow
                let keep = 1.0 - fg[3];
                let out = [
                    clamp01(fg[0] + sh[0] * keep),
                    clamp01(fg[1] + sh[1] * keep),
                    clamp01(fg[2] + sh[2] * keep),
                    clamp01(fg[3] + sh[3] * keep),
                ];
                let o = (py * wi + px) * 4;
                dst[o..o + 4].copy_from_slice(&pack_rgba8(out));
            }
        }
        return dst;
    }

    for py in 0..hi {
        for px in 0..wi {
            let i = py * wi + px;
            let o = i * 4;
            let base = unpack_rgba8([src[o], src[o + 1], src[o + 2], src[o + 3]]);
            let a = base[3];
            let rgb = if a > 1e-6 {
                clamp01_3([base[0] / a, base[1] / a, base[2] / a])
            } else {
                [base[0], base[1], base[2]]
            };
            let mut out_rgb = rgb;
            let mut out_a = a;

            match *filter {
                FilterKind::Invert => {
                    out_rgb = [1.0 - rgb[0], 1.0 - rgb[1], 1.0 - rgb[2]];
                }
                FilterKind::BrightnessContrast {
                    brightness,
                    contrast,
                } => {
                    if brightness != 0.0 || contrast != 0.0 {
                        let factor = (1.0 + contrast * 0.45).max(0.0);
                        let shift = brightness * 0.35;
                        out_rgb = clamp01_3([
                            (rgb[0] - 0.5) * factor + 0.5 + shift,
                            (rgb[1] - 0.5) * factor + 0.5 + shift,
                            (rgb[2] - 0.5) * factor + 0.5 + shift,
                        ]);
                    }
                }
                FilterKind::Hsv {
                    hue_deg,
                    sat_delta,
                    val_delta,
                } => {
                    if hue_deg != 0.0 || sat_delta != 0.0 || val_delta != 0.0 {
                        let hsv = rgb_to_hsv(rgb);
                        let nh = hsv[0] + hue_deg / 360.0;
                        let ns = if sat_delta > 0.0 {
                            clamp01(hsv[1] + (1.0 - hsv[1]) * sat_delta * 0.4)
                        } else if sat_delta < 0.0 {
                            clamp01(hsv[1] * (1.0 + sat_delta))
                        } else {
                            hsv[1]
                        };
                        let nv = if val_delta > 0.0 {
                            clamp01(hsv[2] + (1.0 - hsv[2]) * val_delta * 0.5)
                        } else if val_delta < 0.0 {
                            clamp01(hsv[2] * (1.0 + val_delta))
                        } else {
                            hsv[2]
                        };
                        out_rgb = hsv_to_rgb([nh, ns, nv]);
                    }
                }
                FilterKind::Levels {
                    in_black,
                    in_white,
                    gamma,
                    out_black,
                    out_white,
                } => {
                    out_rgb = [
                        filter_levels_ch(rgb[0], in_black, in_white, gamma, out_black, out_white),
                        filter_levels_ch(rgb[1], in_black, in_white, gamma, out_black, out_white),
                        filter_levels_ch(rgb[2], in_black, in_white, gamma, out_black, out_white),
                    ];
                }
                FilterKind::BlackAndWhite { wr, wg, wb } => {
                    let wsum = wr + wg + wb;
                    let l = if wsum.abs() > 1e-6 {
                        clamp01((rgb[0] * wr + rgb[1] * wg + rgb[2] * wb) / wsum)
                    } else {
                        clamp01(0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2])
                    };
                    out_rgb = [l, l, l];
                }
                FilterKind::Desaturate => {
                    let l = clamp01(0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]);
                    out_rgb = [l, l, l];
                }
                FilterKind::Sepia { amount } => {
                    let t = clamp01(amount);
                    let sr = clamp01(0.393 * rgb[0] + 0.769 * rgb[1] + 0.189 * rgb[2]);
                    let sg = clamp01(0.349 * rgb[0] + 0.686 * rgb[1] + 0.168 * rgb[2]);
                    let sb = clamp01(0.272 * rgb[0] + 0.534 * rgb[1] + 0.131 * rgb[2]);
                    out_rgb = [
                        rgb[0] + (sr - rgb[0]) * t,
                        rgb[1] + (sg - rgb[1]) * t,
                        rgb[2] + (sb - rgb[2]) * t,
                    ];
                }
                FilterKind::Threshold { cutoff } => {
                    let l = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
                    let v = if l >= cutoff { 1.0 } else { 0.0 };
                    out_rgb = [v, v, v];
                }
                FilterKind::Posterize { levels } => {
                    let n = levels.max(2) as f32 - 1.0;
                    out_rgb = [
                        (rgb[0] * n).round() / n,
                        (rgb[1] * n).round() / n,
                        (rgb[2] * n).round() / n,
                    ];
                }
                FilterKind::Curves { lut } => {
                    let eval_lut = |x: f32| {
                        let f = clamp01(x) * 32.0;
                        let i0 = (f as usize).min(31);
                        let frac = clamp01(f - i0 as f32);
                        clamp01(lut[i0] + (lut[i0 + 1] - lut[i0]) * frac)
                    };
                    out_rgb = [eval_lut(rgb[0]), eval_lut(rgb[1]), eval_lut(rgb[2])];
                }
                FilterKind::ColorBalance {
                    shadows,
                    midtones,
                    highlights,
                } => {
                    let l = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
                    let sw = clamp01(1.0 - l * 2.0);
                    let hw = clamp01((l - 0.5) * 2.0);
                    let mw = clamp01(1.0 - (l - 0.5).abs() * 2.0);
                    out_rgb = clamp01_3([
                        rgb[0] + shadows[0] * sw + midtones[0] * mw + highlights[0] * hw,
                        rgb[1] + shadows[1] * sw + midtones[1] * mw + highlights[1] * hw,
                        rgb[2] + shadows[2] * sw + midtones[2] * mw + highlights[2] * hw,
                    ]);
                }
                FilterKind::Vignette { strength, radius } => {
                    let u = (px as f32 + 0.5) / wi as f32 - 0.5;
                    let v = (py as f32 + 0.5) / hi as f32 - 0.5;
                    let dist = (u * u + v * v).sqrt() * 2.0;
                    let r = radius.max(0.05);
                    let t = clamp01((dist - r) / (1.42 - r).max(0.05));
                    let dim = clamp01(1.0 - t * t * clamp01(strength));
                    out_rgb = [rgb[0] * dim, rgb[1] * dim, rgb[2] * dim];
                }
                FilterKind::Pixelate { block_size } => {
                    let bs = ((block_size + 0.5) as i32).max(1);
                    let bx = ((px as i32 / bs) * bs).clamp(0, wi as i32 - 1);
                    let by = ((py as i32 / bs) * bs).clamp(0, hi as i32 - 1);
                    let lim = bs.min(16);
                    let mut acc = [0.0f32; 4];
                    let mut cnt = 0.0f32;
                    for dy in 0..lim {
                        for dx in 0..lim {
                            let s = sample(bx + dx, by + dy);
                            for c in 0..4 {
                                acc[c] += s[c];
                            }
                            cnt += 1.0;
                        }
                    }
                    let inv = 1.0 / cnt.max(1.0);
                    out_a = acc[3] * inv;
                    out_rgb = if out_a > 1e-6 {
                        clamp01_3([
                            acc[0] * inv / out_a,
                            acc[1] * inv / out_a,
                            acc[2] * inv / out_a,
                        ])
                    } else {
                        [0.0; 3]
                    };
                }
                FilterKind::GaussianBlur { radius } => {
                    let rad = ((radius + 0.5) as i32).clamp(0, 6);
                    let sigma = (radius * 0.5).max(0.5);
                    if rad > 0 {
                        let mut acc = [0.0f32; 4];
                        let mut wsum = 0.0f32;
                        for dy in -rad..=rad {
                            for dx in -rad..=rad {
                                let wt =
                                    gaussian_weight(((dx * dx + dy * dy) as f32).sqrt(), sigma);
                                let s = sample(px as i32 + dx, py as i32 + dy);
                                for c in 0..4 {
                                    acc[c] += s[c] * wt;
                                }
                                wsum += wt;
                            }
                        }
                        let inv = 1.0 / wsum.max(1e-6);
                        out_a = acc[3] * inv;
                        let div = out_a.max(1e-6);
                        out_rgb = clamp01_3([
                            acc[0] * inv / div,
                            acc[1] * inv / div,
                            acc[2] * inv / div,
                        ]);
                    }
                }
                FilterKind::Sharpen { amount } => {
                    let k = amount.clamp(0.0, 4.0);
                    let n = sample(px as i32, py as i32 - 1);
                    let s = sample(px as i32, py as i32 + 1);
                    let e = sample(px as i32 + 1, py as i32);
                    let w_px = sample(px as i32 - 1, py as i32);
                    let avg = [
                        (n[0] + s[0] + e[0] + w_px[0]) * 0.25,
                        (n[1] + s[1] + e[1] + w_px[1]) * 0.25,
                        (n[2] + s[2] + e[2] + w_px[2]) * 0.25,
                    ];
                    let div = a.max(1e-6);
                    out_rgb = clamp01_3([
                        rgb[0] + (rgb[0] - avg[0] / div) * k,
                        rgb[1] + (rgb[1] - avg[1] / div) * k,
                        rgb[2] + (rgb[2] - avg[2] / div) * k,
                    ]);
                }
                FilterKind::ChromaticAberration { rx, ry, bx, by } => {
                    let pr = sample(px as i32 + rx as i32, py as i32 + ry as i32);
                    let pb = sample(px as i32 + bx as i32, py as i32 + by as i32);
                    out_rgb = [
                        clamp01(pr[0] / pr[3].max(1e-6)),
                        rgb[1],
                        clamp01(pb[2] / pb[3].max(1e-6)),
                    ];
                    out_a = a.max(pr[3].max(pb[3]));
                }
                FilterKind::Kuwahara { radius } => {
                    let rad = ((radius + 0.5) as i32).clamp(1, 4);
                    let mut best_var = 1e9f32;
                    let mut best_mean = rgb;
                    for q in 0..4 {
                        let (x0, y0) = match q {
                            0 => (-rad, -rad),
                            1 => (0, -rad),
                            2 => (-rad, 0),
                            _ => (0, 0),
                        };
                        let mut sum = [0.0f32; 3];
                        let mut sum2 = [0.0f32; 3];
                        let mut cnt = 0.0f32;
                        for dy in 0..=rad {
                            for dx in 0..=rad {
                                let sp = sample(px as i32 + x0 + dx, py as i32 + y0 + dy);
                                let d = sp[3].max(1e-6);
                                let sc = [sp[0] / d, sp[1] / d, sp[2] / d];
                                for c in 0..3 {
                                    sum[c] += sc[c];
                                    sum2[c] += sc[c] * sc[c];
                                }
                                cnt += 1.0;
                            }
                        }
                        let denom = cnt.max(1.0);
                        let mean = [sum[0] / denom, sum[1] / denom, sum[2] / denom];
                        let var = (sum2[0] / denom - mean[0] * mean[0]).max(0.0)
                            + (sum2[1] / denom - mean[1] * mean[1]).max(0.0)
                            + (sum2[2] / denom - mean[2] * mean[2]).max(0.0);
                        if var < best_var {
                            best_var = var;
                            best_mean = mean;
                        }
                    }
                    out_rgb = clamp01_3(best_mean);
                }
                FilterKind::DropShadow { .. } => unreachable!(),
            }

            let premul = [out_rgb[0] * out_a, out_rgb[1] * out_a, out_rgb[2] * out_a, out_a];
            dst[o..o + 4].copy_from_slice(&pack_rgba8(premul));
        }
    }
    dst
}

fn worley_f1(px: f32, py: f32) -> f32 {
    let bx = px.floor();
    let by = py.floor();
    let fx = px - bx;
    let fy = py - by;
    let mut min_d = 4.0f32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let nx = ((bx as i32 + dx) & 1023) as u32;
            let ny = ((by as i32 + dy) & 1023) as u32;
            let ox = hash21(nx, ny, 311);
            let oy = hash21(nx, ny, 521);
            let rx = dx as f32 + ox - fx;
            let ry = dy as f32 + oy - fy;
            let d = rx * rx + ry * ry;
            if d < min_d {
                min_d = d;
            }
        }
    }
    min_d.sqrt()
}

/// Apply an animated procedural veil on premultiplied RGBA8 `(w × h)` matching `veils.bento`.
pub fn apply_veil_cpu(src: &[u8], w: u32, h: u32, veil: VeilKind, time_s: f32) -> Vec<u8> {
    let wi = w as usize;
    let hi = h as usize;
    let total = wi * hi;
    let mut dst = vec![0u8; total * 4];
    if total == 0 {
        return dst;
    }
    let inv_w = 1.0 / (w.max(1) as f32);
    let inv_h = 1.0 / (h.max(1) as f32);

    for py in 0..hi {
        for px in 0..wi {
            let o = (py * wi + px) * 4;
            let base = unpack_rgba8([src[o], src[o + 1], src[o + 2], src[o + 3]]);
            let a = base[3];
            let rgb = if a > 1e-6 {
                clamp01_3([base[0] / a, base[1] / a, base[2] / a])
            } else {
                [base[0], base[1], base[2]]
            };
            let uvx = px as f32 * inv_w;
            let uvy = py as f32 * inv_h;
            let out = match veil {
                VeilKind::Grain { amount, speed } => {
                    let frame_seed = (time_s * speed.max(0.0) * 60.0) as u32 + 17;
                    let n = hash21(px as u32, py as u32, frame_seed) * 2.0 - 1.0;
                    let d = n * amount * 0.25;
                    clamp01_3([rgb[0] + d, rgb[1] + d, rgb[2] + d])
                }
                VeilKind::RainyGlass { density, speed } => {
                    let scale = (density * 18.0).max(4.0);
                    let qx = uvx * scale;
                    let qy = uvy * scale - time_s * speed * 1.4;
                    let cell_x = qx.floor();
                    let cell_y = qy.floor();
                    let fx = qx - cell_x;
                    let fy = qy - cell_y;
                    let cx = (cell_x as i32 & 1023) as u32;
                    let cy = (cell_y as i32 & 1023) as u32;
                    let rx = 0.25 + 0.5 * hash21(cx, cy, 101);
                    let ry = 0.25 + 0.5 * hash21(cx, cy, 203);
                    let dx = fx - rx;
                    let dy = fy - ry;
                    let r2 = dx * dx + dy * dy;
                    let (ox, oy) = if r2 < 0.14 {
                        let s = (0.14 - r2) * 3.5;
                        (dx * s, dy * s)
                    } else {
                        (0.0, 0.0)
                    };
                    let spec = clamp01((ox * ox + oy * oy).sqrt() * 1.8) * 0.18;
                    clamp01_3([rgb[0] * 0.94 + spec, rgb[1] * 0.97 + spec, rgb[2] + spec])
                }
                VeilKind::Vhs { intensity, speed } => {
                    let scan = 0.5 + 0.5 * (uvy * 420.0 + time_s * speed * 12.0).sin();
                    let line_dim = 1.0 - intensity * 0.18 * (1.0 - scan);
                    let y = 0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2];
                    let i_ch = 0.596 * rgb[0] - 0.274 * rgb[1] - 0.322 * rgb[2];
                    let q_ch = 0.211 * rgb[0] - 0.523 * rgb[1] + 0.312 * rgb[2];
                    let jitter = (uvy * 47.0 + time_s * speed * 19.0).sin() * intensity * 0.08;
                    let ni = i_ch + jitter;
                    let nq = q_ch - jitter * 0.5;
                    clamp01_3([
                        (y + 0.956 * ni + 0.621 * nq) * line_dim,
                        (y - 0.272 * ni - 0.647 * nq) * line_dim,
                        (y - 1.106 * ni + 1.703 * nq) * line_dim,
                    ])
                }
                VeilKind::Frozen { frost } => {
                    let crystal = worley_f1(uvx * 22.0, uvy * 22.0);
                    let f = clamp01(frost);
                    let ice = [0.82, 0.93, 1.0];
                    let rim = clamp01(1.0 - crystal) * 0.35 * f;
                    let t = f * 0.28;
                    clamp01_3([
                        rgb[0] + (ice[0] - rgb[0]) * t + rim,
                        rgb[1] + (ice[1] - rgb[1]) * t + rim,
                        rgb[2] + (ice[2] - rgb[2]) * t + rim,
                    ])
                }
            };
            dst[o..o + 4].copy_from_slice(&pack_rgba8([out[0] * a, out[1] * a, out[2] * a, a]));
        }
    }
    dst
}

// ---- Seamless procedural paper grain matching `paper.bento` -------------

fn tile_hash(ix: i32, iy: i32, period: i32, seed: u32) -> f32 {
    let p = period.max(1);
    let wx = ix.rem_euclid(p) as u32;
    let wy = iy.rem_euclid(p) as u32;
    let h = pcg_u32(wx ^ pcg_u32(wy ^ pcg_u32(seed)));
    (h & 0x00ff_ffff) as f32 / 16_777_216.0
}

fn tile_value_noise(u: f32, v: f32, period: i32, seed: u32) -> f32 {
    let pf = period as f32;
    let px = u * pf;
    let py = v * pf;
    let ix = px.floor();
    let iy = py.floor();
    let fx = px - ix;
    let fy = py - iy;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let ixi = ix as i32;
    let iyi = iy as i32;
    let a = tile_hash(ixi, iyi, period, seed);
    let b = tile_hash(ixi + 1, iyi, period, seed);
    let c = tile_hash(ixi, iyi + 1, period, seed);
    let d = tile_hash(ixi + 1, iyi + 1, period, seed);
    let top = a + (b - a) * ux;
    let bot = c + (d - c) * ux;
    top + (bot - top) * uy
}

fn tile_worley(u: f32, v: f32, period: i32, seed: u32) -> f32 {
    let pf = period as f32;
    let px = u * pf;
    let py = v * pf;
    let bx = px.floor();
    let by = py.floor();
    let fx = px - bx;
    let fy = py - by;
    let bxi = bx as i32;
    let byi = by as i32;
    let mut best = 4.0f32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let ox = tile_hash(bxi + dx, byi + dy, period, seed + 13);
            let oy = tile_hash(bxi + dx, byi + dy, period, seed + 97);
            let rx = dx as f32 + ox - fx;
            let ry = dy as f32 + oy - fy;
            let d = rx * rx + ry * ry;
            if d < best {
                best = d;
            }
        }
    }
    clamp01(best.sqrt())
}

/// Seamless procedural paper grain sample in `[0, 1]`, matching `paper.bento`.
pub fn paper_grain_sample(u: f32, v: f32, variant: u32) -> f32 {
    match variant {
        0 => {
            let n1 = tile_value_noise(u, v, 16, 11);
            let n2 = tile_value_noise(u, v, 32, 29);
            let n3 = tile_value_noise(u, v, 64, 53);
            let tooth = tile_worley(u, v, 24, 71);
            clamp01(0.42 * n1 + 0.28 * n2 + 0.15 * n3 + 0.15 * tooth)
        }
        1 => {
            let laid = 0.5 + 0.5 * (v * std::f32::consts::TAU * 48.0).sin();
            let n1 = tile_value_noise(u, v, 20, 131);
            let n2 = tile_value_noise(u, v, 60, 173);
            let fibers = tile_worley(u, v, 32, 211);
            clamp01(0.25 * laid + 0.35 * n1 + 0.20 * n2 + 0.20 * (1.0 - fibers))
        }
        _ => {
            let w1 = tile_worley(u, v, 14, 307);
            let w2 = tile_worley(u, v, 28, 353);
            let n1 = tile_value_noise(u, v, 48, 401);
            clamp01(0.45 * w1 + 0.35 * w2 + 0.20 * n1)
        }
    }
}

/// Bake a `size × size` R8 seamless paper grain texture on CPU (matching `paper.bento::bake_paper`).
pub fn bake_paper_cpu(size: u32, variant: u32) -> Vec<u8> {
    let sz = size.max(1);
    let inv = 1.0 / sz as f32;
    let mut out = vec![0u8; (sz * sz) as usize];
    for y in 0..sz {
        let v = y as f32 * inv;
        for x in 0..sz {
            let u = x as f32 * inv;
            let g = paper_grain_sample(u, v, variant);
            out[(y * sz + x) as usize] = (clamp01(g) * 255.0 + 0.5) as u8;
        }
    }
    out
}
