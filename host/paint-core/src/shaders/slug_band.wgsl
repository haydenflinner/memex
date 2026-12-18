// Slug curve-band glyph coverage and the Gaussian feather, one pass each.
//
// Ported from Makepad `draw/src/text/slug_atlas.rs`, `draw/src/vector/bands.rs`
// and `draw/src/vector/feather.rs` (MIT License, Copyright (c) 2023 Makepad B.V.).
// The Slug method and its root code are by Eric Lengyel. He dedicated US patent
// 10,373,352 to the public domain on 2026-03-17, and his reference shaders
// (EricLengyel/Slug) carry the MIT License.
//
// The CPU references are `slug_coverage`, `SlugAtlas::coverage_banded` and
// `banded_signed_distance` in `host/paint-core/src`, and the same functions in
// `host/web/memex/slug-feather-kit.lina`.
//
// Texture layout (RGBA f32, row by row):
//   curve i: texel 2i = p0.xy p1.xy, texel 2i+1 = p2.xy meta.zw
//   band header: (list texel, count, 0, 0); lists hold four curve indices a texel
//   feather header: (curve offset, count, band offset, band count),
//                   (x0, y0, x1, y1), (sigma, side, nonzero, half width)

struct Params {
    // band offset, band count, unused, unused
    glyph: vec4<u32>,
    // glyph band bounds in em units: x0, y0, x1, y1
    bounds: vec4<f32>,
    color: vec4<f32>,
    // feather header texel, unused x3
    feather: vec4<u32>,
}

@group(0) @binding(0) var curve_tex: texture_2d<f32>;
@group(0) @binding(1) var band_tex: texture_2d<f32>;
@group(0) @binding(2) var<uniform> params: Params;

struct VsIn {
    // clip-space corner of the quad
    @location(0) pos: vec2<f32>,
    // the same corner in glyph em units or path units
    @location(1) local: vec2<f32>,
}

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
}

@vertex
fn vs_quad(v: VsIn) -> VsOut {
    var out: VsOut;
    out.pos = vec4<f32>(v.pos, 0.0, 1.0);
    out.local = v.local;
    return out;
}

fn texel_of(tex: texture_2d<f32>, index: u32) -> vec4<f32> {
    let w = textureDimensions(tex, 0).x;
    return textureLoad(tex, vec2<u32>(index % w, index / w), 0);
}

// Which roots count, from the sign bits of the three control values.
fn root_code(a: f32, b: f32, c: f32) -> u32 {
    let shift = (bitcast<u32>(a) >> 31u) | ((bitcast<u32>(b) >> 30u) & 2u) | ((bitcast<u32>(c) >> 29u) & 4u);
    return (0x2E74u >> shift) & 0x0101u;
}

// x offsets of the crossings with the horizontal line through the origin.
fn solve_horiz(p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>) -> vec2<f32> {
    let a = p0 - p1 * 2.0 + p2;
    let b = p0 - p1;
    var t1: f32;
    var t2: f32;
    if (abs(a.y) < 1.0 / 65536.0) {
        t1 = p0.y * 0.5 / b.y;
        t2 = t1;
    } else {
        let d = sqrt(max(b.y * b.y - a.y * p0.y, 0.0));
        t1 = (b.y - d) / a.y;
        t2 = (b.y + d) / a.y;
    }
    return vec2<f32>((a.x * t1 - b.x * 2.0) * t1 + p0.x, (a.x * t2 - b.x * 2.0) * t2 + p0.x);
}

fn band_of(v: f32, lo: f32, hi: f32, count: u32) -> u32 {
    let b = floor((v - lo) / max(hi - lo, 0.000001) * f32(count));
    return min(u32(max(b, 0.0)), count - 1u);
}

// One index of a band list.
fn list_index(tex: texture_2d<f32>, start: u32, j: u32) -> u32 {
    let t = texel_of(tex, start + j / 4u);
    return u32(t[j % 4u]);
}

// Slug coverage of the glyph at `em`, for `ppe` pixels per em on each axis.
fn slug_coverage(em: vec2<f32>, ppe: vec2<f32>) -> f32 {
    let count = params.glyph.y;
    if (count == 0u) {
        return 0.0;
    }
    let hb = texel_of(curve_tex, params.glyph.x + band_of(em.y, params.bounds.y, params.bounds.w, count));
    let vb = texel_of(curve_tex, params.glyph.x + count + band_of(em.x, params.bounds.x, params.bounds.z, count));
    var xcov = 0.0;
    var xwgt = 0.0;
    var ycov = 0.0;
    var ywgt = 0.0;
    for (var j = 0u; j < u32(hb.y); j = j + 1u) {
        let ci = list_index(curve_tex, u32(hb.x), j);
        let t0 = texel_of(curve_tex, ci * 2u);
        let t1 = texel_of(curve_tex, ci * 2u + 1u);
        let p0 = t0.xy - em;
        let p1 = t0.zw - em;
        let p2 = t1.xy - em;
        // The list runs from the far right back: stop at the first curve
        // wholly left of the pixel.
        if (max(max(p0.x, p1.x), p2.x) * ppe.x < -0.5) {
            break;
        }
        let code = root_code(p0.y, p1.y, p2.y);
        if (code != 0u) {
            let r = solve_horiz(p0, p1, p2) * ppe.x;
            if ((code & 1u) != 0u) {
                xcov = xcov + saturate(r.x + 0.5);
                xwgt = max(xwgt, saturate(1.0 - abs(r.x) * 2.0));
            }
            if (code > 1u) {
                xcov = xcov - saturate(r.y + 0.5);
                xwgt = max(xwgt, saturate(1.0 - abs(r.y) * 2.0));
            }
        }
    }
    for (var j = 0u; j < u32(vb.y); j = j + 1u) {
        let ci = list_index(curve_tex, u32(vb.x), j);
        let t0 = texel_of(curve_tex, ci * 2u);
        let t1 = texel_of(curve_tex, ci * 2u + 1u);
        let p0 = t0.xy - em;
        let p1 = t0.zw - em;
        let p2 = t1.xy - em;
        if (max(max(p0.y, p1.y), p2.y) * ppe.y < -0.5) {
            break;
        }
        let code = root_code(p0.x, p1.x, p2.x);
        if (code != 0u) {
            let r = solve_horiz(p0.yx, p1.yx, p2.yx) * ppe.y;
            if ((code & 1u) != 0u) {
                ycov = ycov - saturate(r.x + 0.5);
                ywgt = max(ywgt, saturate(1.0 - abs(r.x) * 2.0));
            }
            if (code > 1u) {
                ycov = ycov + saturate(r.y + 0.5);
                ywgt = max(ywgt, saturate(1.0 - abs(r.y) * 2.0));
            }
        }
    }
    let mixed = abs(xcov * xwgt + ycov * ywgt) / max(xwgt + ywgt, 1.0 / 65536.0);
    return saturate(max(mixed, min(abs(xcov), abs(ycov))));
}

@fragment
fn fs_slug(in: VsOut) -> @location(0) vec4<f32> {
    let ppe = 1.0 / max(fwidth(in.local), vec2<f32>(1e-12, 1e-12));
    let a = slug_coverage(in.local, ppe);
    return vec4<f32>(params.color.rgb * params.color.a * a, params.color.a * a);
}

// The Gaussian edge through a closed-form erf. side: -1 inside, 0 both,
// 1 outside. Below sigma 0.01 it is a one-unit anti-alias ramp.
fn feather_cover(sd: f32, sigma: f32, side: f32) -> f32 {
    if (sigma <= 0.01) {
        return clamp(0.5 + sd, 0.0, 1.0);
    }
    let x = clamp(sd * (0.70710678 / sigma), -6.0, 6.0);
    let s = x * 1.1283791671;
    let ss = s * s;
    let t = s + (0.24295 + (0.03395 + 0.0104 * ss) * ss) * (s * ss);
    let g = 0.5 + 0.5 * t / sqrt(1.0 + t * t);
    if (side < -0.5) {
        return max(2.0 * g - 1.0, 0.0);
    }
    if (side > 0.5) {
        return min(2.0 * g, 1.0);
    }
    return g;
}

// The signed distance at `p` from one horizontal band of the packed shape.
fn feather_distance(p: vec2<f32>, h0: vec4<f32>, h1: vec4<f32>, h2: vec4<f32>) -> f32 {
    let count = u32(h0.w);
    if (count == 0u) {
        return -1e30;
    }
    let band = texel_of(band_tex, u32(h0.z) + band_of(p.y, h1.y, h1.w, count));
    var d2 = 1e30;
    var winding = 0;
    for (var j = 0u; j < u32(band.y); j = j + 1u) {
        let ci = list_index(band_tex, u32(band.x), j);
        let p0 = texel_of(curve_tex, ci * 2u).xy;
        let p2 = texel_of(curve_tex, ci * 2u + 1u).xy;
        let delta = p2 - p0;
        let rel = p - p0;
        let t = clamp(dot(rel, delta) / max(dot(delta, delta), 1e-12), 0.0, 1.0);
        let n = rel - delta * t;
        d2 = min(d2, dot(n, n));
        if (p0.y <= p.y && p2.y > p.y) {
            if (p0.x + (p.y - p0.y) * delta.x / delta.y > p.x) {
                winding = winding + 1;
            }
        } else if (p2.y <= p.y && p0.y > p.y) {
            if (p0.x + (p.y - p0.y) * delta.x / delta.y > p.x) {
                winding = winding - 1;
            }
        }
    }
    let d = sqrt(d2);
    if (h2.w >= 0.0) {
        return h2.w - d;
    }
    var inside = (winding % 2) != 0;
    if (h2.z >= 0.5) {
        inside = winding != 0;
    }
    return select(-d, d, inside);
}

@fragment
fn fs_feather(in: VsOut) -> @location(0) vec4<f32> {
    let header = params.feather.x;
    let h0 = texel_of(band_tex, header);
    let h1 = texel_of(band_tex, header + 1u);
    let h2 = texel_of(band_tex, header + 2u);
    let a = feather_cover(feather_distance(in.local, h0, h1, h2), h2.x, h2.y);
    return vec4<f32>(params.color.rgb * params.color.a * a, params.color.a * a);
}
