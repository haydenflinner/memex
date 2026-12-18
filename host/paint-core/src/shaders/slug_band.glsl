#version 300 es
// Slug curve-band glyph coverage and the Gaussian feather for WebGL 2.
//
// The fragment twin of slug_band.wgsl; the vertex stage passes `v_local`.
// Ported from Makepad `draw/src/text/slug_atlas.rs`, `draw/src/vector/bands.rs`
// and `draw/src/vector/feather.rs` (MIT License, Copyright (c) 2023 Makepad B.V.).
// The Slug method and its root code are by Eric Lengyel. He dedicated US patent
// 10,373,352 to the public domain on 2026-03-17, and his reference shaders
// (EricLengyel/Slug) carry the MIT License.
//
// `u_mode` 0 draws a glyph from `u_curves`; 1 draws a feathered shape whose
// segments are in `u_curves` and whose header and bands are in `u_bands`.
precision highp float;
precision highp int;
precision highp sampler2D;

uniform sampler2D u_curves;
uniform sampler2D u_bands;
// band offset, band count, feather header texel, mode
uniform ivec4 u_glyph;
// glyph band bounds in em units: x0, y0, x1, y1
uniform vec4 u_bounds;
uniform vec4 u_color;

in vec2 v_local;
out vec4 o_color;

// One texel of each texture by its index, row by row. WebGL 2 drivers
// differ on sampler parameters, so each texture has its own function.
vec4 curve_texel(int index) {
    int w = textureSize(u_curves, 0).x;
    return texelFetch(u_curves, ivec2(index % w, index / w), 0);
}

vec4 band_texel(int index) {
    int w = textureSize(u_bands, 0).x;
    return texelFetch(u_bands, ivec2(index % w, index / w), 0);
}

float lane(vec4 t, int k) {
    return k == 0 ? t.x : (k == 1 ? t.y : (k == 2 ? t.z : t.w));
}

// Which roots count, from the sign bits of the three control values.
int root_code(float a, float b, float c) {
    int shift = (a < 0.0 ? 1 : 0) | (b < 0.0 ? 2 : 0) | (c < 0.0 ? 4 : 0);
    return (0x2E74 >> shift) & 0x0101;
}

vec2 solve_horiz(vec2 p0, vec2 p1, vec2 p2) {
    vec2 a = p0 - p1 * 2.0 + p2;
    vec2 b = p0 - p1;
    float t1;
    float t2;
    if (abs(a.y) < 1.0 / 65536.0) {
        t1 = p0.y * 0.5 / b.y;
        t2 = t1;
    } else {
        float d = sqrt(max(b.y * b.y - a.y * p0.y, 0.0));
        t1 = (b.y - d) / a.y;
        t2 = (b.y + d) / a.y;
    }
    return vec2((a.x * t1 - b.x * 2.0) * t1 + p0.x, (a.x * t2 - b.x * 2.0) * t2 + p0.x);
}

int band_of(float v, float lo, float hi, int count) {
    float b = floor((v - lo) / max(hi - lo, 0.000001) * float(count));
    return min(int(max(b, 0.0)), count - 1);
}


float slug_coverage(vec2 em, vec2 ppe) {
    int count = u_glyph.y;
    if (count == 0) {
        return 0.0;
    }
    vec4 hb = curve_texel(u_glyph.x + band_of(em.y, u_bounds.y, u_bounds.w, count));
    vec4 vb = curve_texel(u_glyph.x + count + band_of(em.x, u_bounds.x, u_bounds.z, count));
    float xcov = 0.0;
    float xwgt = 0.0;
    float ycov = 0.0;
    float ywgt = 0.0;
    for (int j = 0; j < int(hb.y); j++) {
        int ci = int(lane(curve_texel(int(hb.x) + j / 4), j % 4));
        vec4 t0 = curve_texel(ci * 2);
        vec4 t1 = curve_texel(ci * 2 + 1);
        vec2 p0 = t0.xy - em;
        vec2 p1 = t0.zw - em;
        vec2 p2 = t1.xy - em;
        if (max(max(p0.x, p1.x), p2.x) * ppe.x < -0.5) {
            break;
        }
        int code = root_code(p0.y, p1.y, p2.y);
        if (code != 0) {
            vec2 r = solve_horiz(p0, p1, p2) * ppe.x;
            if ((code & 1) != 0) {
                xcov += clamp(r.x + 0.5, 0.0, 1.0);
                xwgt = max(xwgt, clamp(1.0 - abs(r.x) * 2.0, 0.0, 1.0));
            }
            if (code > 1) {
                xcov -= clamp(r.y + 0.5, 0.0, 1.0);
                xwgt = max(xwgt, clamp(1.0 - abs(r.y) * 2.0, 0.0, 1.0));
            }
        }
    }
    for (int j = 0; j < int(vb.y); j++) {
        int ci = int(lane(curve_texel(int(vb.x) + j / 4), j % 4));
        vec4 t0 = curve_texel(ci * 2);
        vec4 t1 = curve_texel(ci * 2 + 1);
        vec2 p0 = t0.xy - em;
        vec2 p1 = t0.zw - em;
        vec2 p2 = t1.xy - em;
        if (max(max(p0.y, p1.y), p2.y) * ppe.y < -0.5) {
            break;
        }
        int code = root_code(p0.x, p1.x, p2.x);
        if (code != 0) {
            vec2 r = solve_horiz(p0.yx, p1.yx, p2.yx) * ppe.y;
            if ((code & 1) != 0) {
                ycov -= clamp(r.x + 0.5, 0.0, 1.0);
                ywgt = max(ywgt, clamp(1.0 - abs(r.x) * 2.0, 0.0, 1.0));
            }
            if (code > 1) {
                ycov += clamp(r.y + 0.5, 0.0, 1.0);
                ywgt = max(ywgt, clamp(1.0 - abs(r.y) * 2.0, 0.0, 1.0));
            }
        }
    }
    float mixed = abs(xcov * xwgt + ycov * ywgt) / max(xwgt + ywgt, 1.0 / 65536.0);
    return clamp(max(mixed, min(abs(xcov), abs(ycov))), 0.0, 1.0);
}

float feather_cover(float sd, float sigma, float side) {
    if (sigma <= 0.01) {
        return clamp(0.5 + sd, 0.0, 1.0);
    }
    float x = clamp(sd * (0.70710678 / sigma), -6.0, 6.0);
    float s = x * 1.1283791671;
    float ss = s * s;
    float t = s + (0.24295 + (0.03395 + 0.0104 * ss) * ss) * (s * ss);
    float g = 0.5 + 0.5 * t / sqrt(1.0 + t * t);
    if (side < -0.5) {
        return max(2.0 * g - 1.0, 0.0);
    }
    if (side > 0.5) {
        return min(2.0 * g, 1.0);
    }
    return g;
}

float feather_distance(vec2 p, vec4 h0, vec4 h1, vec4 h2) {
    int count = int(h0.w);
    if (count == 0) {
        return -1e30;
    }
    vec4 band = band_texel(int(h0.z) + band_of(p.y, h1.y, h1.w, count));
    float d2 = 1e30;
    int winding = 0;
    for (int j = 0; j < int(band.y); j++) {
        int ci = int(lane(band_texel(int(band.x) + j / 4), j % 4));
        vec2 p0 = curve_texel(ci * 2).xy;
        vec2 p2 = curve_texel(ci * 2 + 1).xy;
        vec2 delta = p2 - p0;
        vec2 rel = p - p0;
        float t = clamp(dot(rel, delta) / max(dot(delta, delta), 1e-12), 0.0, 1.0);
        vec2 n = rel - delta * t;
        d2 = min(d2, dot(n, n));
        if (p0.y <= p.y && p2.y > p.y) {
            if (p0.x + (p.y - p0.y) * delta.x / delta.y > p.x) {
                winding += 1;
            }
        } else if (p2.y <= p.y && p0.y > p.y) {
            if (p0.x + (p.y - p0.y) * delta.x / delta.y > p.x) {
                winding -= 1;
            }
        }
    }
    float d = sqrt(d2);
    if (h2.w >= 0.0) {
        return h2.w - d;
    }
    bool inside = h2.z >= 0.5 ? winding != 0 : (winding % 2) != 0;
    return inside ? d : -d;
}

void main() {
    float a;
    if (u_glyph.w == 0) {
        vec2 ppe = 1.0 / max(fwidth(v_local), vec2(1e-12));
        a = slug_coverage(v_local, ppe);
    } else {
        int header = u_glyph.z;
        vec4 h0 = band_texel(header);
        vec4 h1 = band_texel(header + 1);
        vec4 h2 = band_texel(header + 2);
        a = feather_cover(feather_distance(v_local, h0, h1, h2), h2.x, h2.y);
    }
    o_color = vec4(u_color.rgb * u_color.a * a, u_color.a * a);
}
