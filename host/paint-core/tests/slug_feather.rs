//! Slug curve bands, the Gaussian feather and the visible-pinned layout
//! cache: the Rust side of `host/web/test/slug_feather.test.lina`.
//!
//!     cargo test --locked -p paint-core --test slug_feather

use paint_core::feather::{
    banded_cover, banded_signed_distance, feather_cover, fill_signed_distance, pack_feather,
    polygon_segments, rounded_rect_signed_distance, stroke_signed_distance, FeatherSide,
    FeatherUniform, Segment,
};
use paint_core::layout_cache::{
    layout_weight, LayoutCache, ENTRY_BYTES, GLYPH_BYTES, LAYOUT_CACHE_MAX_BYTES, ROW_BYTES,
};
use paint_core::slug::{
    appended_dirty_rect, band_list, build_bands, pack_curves, root_code, slug_coverage,
    unpack_curve, winding_at, BandMode, BandOptions, Curve, SlugAtlas, SlugLookup, TexRect,
    CURVE_FLOATS, SLUG_BAND_GLSL, SLUG_BAND_WGSL, SLUG_CAP_BYTES, SLUG_CAP_FLOATS, SLUG_ROW_TEXELS,
    TEXEL_FLOATS,
};

fn polygon(points: &[[f32; 2]]) -> Vec<Curve> {
    let n = points.len();
    (0..n)
        .map(|i| Curve::line(points[i], points[(i + 1) % n]))
        .collect()
}

fn unit_square() -> Vec<Curve> {
    polygon(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]])
}

fn box_glyph() -> Vec<Curve> {
    polygon(&[[0.2, 0.2], [0.8, 0.2], [0.8, 0.8], [0.2, 0.8]])
}

/// A circle of eight quadratic arcs whose ends meet bit for bit.
fn circle(c: [f32; 2], r: f32, ccw: bool) -> Vec<Curve> {
    let step = std::f32::consts::FRAC_PI_4;
    let k = r / (std::f32::consts::PI / 8.0).cos();
    let at = |j: usize, rad: f32, half: f32| {
        let a = (j as f32 + half) * step;
        [c[0] + rad * a.cos(), c[1] + rad * a.sin()]
    };
    (0..8)
        .map(|i| {
            if ccw {
                Curve::quad(at(i, r, 0.0), at(i, k, 0.5), at((i + 1) % 8, r, 0.0))
            } else {
                Curve::quad(
                    at((8 - i) % 8, r, 0.0),
                    at(7 - i, k, 0.5),
                    at(7 - i, r, 0.0),
                )
            }
        })
        .collect()
}

fn ring_glyph() -> Vec<Curve> {
    let mut curves = circle([0.5, 0.5], 0.42, true);
    curves.extend(circle([0.5, 0.5], 0.24, false));
    curves
}

// r[verify render.slug.texels]
#[test]
fn curves_pack_into_two_texels() {
    assert_eq!(CURVE_FLOATS, 2 * TEXEL_FLOATS);
    let mut data = vec![0.0; 8];
    pack_curves(
        &mut data,
        &[
            Curve::quad([1.0, 2.0], [3.0, 4.0], [5.0, 6.0]),
            Curve::line([7.0, 9.0], [11.0, 13.0]),
        ],
    );
    assert_eq!(
        &data[8..],
        &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 0.0, 0.0, 7.0, 9.0, 9.0, 11.0, 11.0, 13.0, 0.0, 0.0]
    );
    assert_eq!(
        unpack_curve(&data, 2),
        Curve::line([7.0, 9.0], [11.0, 13.0])
    );
}

// r[verify render.slug.bands]
#[test]
fn square_bands_match_makepad_bytes() {
    let mut data = vec![17.0, 18.0, 19.0, 20.0];
    let options = BandOptions {
        bounds: [0.0, 0.0, 1.0, 1.0],
        count: 2,
        reach: 0.0,
        mode: BandMode::Coverage,
    };
    assert_eq!(build_bands(7, &unit_square(), &mut data, options), (1, 2));
    let expected: [f32; 36] = [
        17.0, 18.0, 19.0, 20.0, 5.0, 2.0, 0.0, 0.0, 6.0, 2.0, 0.0, 0.0, 7.0, 2.0, 0.0, 0.0, 8.0,
        2.0, 0.0, 0.0, 8.0, 10.0, 0.0, 0.0, 8.0, 10.0, 0.0, 0.0, 9.0, 7.0, 0.0, 0.0, 9.0, 7.0, 0.0,
        0.0,
    ];
    assert_eq!(data, expected);
}

#[test]
fn distance_bands_keep_horizontal_edges_within_reach() {
    let curve = [Curve::line([0.0, 3.5], [10.0, 3.5])];
    let mut options = BandOptions {
        bounds: [0.0, 0.0, 10.0, 10.0],
        count: 4,
        reach: 0.0,
        mode: BandMode::Distance,
    };
    let mut data = Vec::new();
    build_bands(9, &curve, &mut data, options);
    assert_eq!(data.len(), 20);
    assert!(band_list(&data, 0).is_empty());
    assert_eq!(band_list(&data, 1), vec![9]);
    options.reach = 3.0;
    data.clear();
    build_bands(9, &curve, &mut data, options);
    for band in 0..3 {
        assert_eq!(band_list(&data, band), vec![9]);
    }
    assert!(band_list(&data, 3).is_empty());
}

// r[verify render.slug.root-code]
#[test]
fn root_codes_follow_lengyels_constant() {
    for s in 0..8u32 {
        let sign = |bit: u32| if s & bit != 0 { -1.0 } else { 1.0 };
        assert_eq!(root_code(sign(1), sign(2), sign(4)), (0x2E74 >> s) & 0x0101);
    }
}

// r[verify render.slug.winding]
#[test]
fn ring_has_a_hole() {
    let ring = ring_glyph();
    assert_eq!(winding_at(&ring, [0.5, 0.5]), 0);
    assert_ne!(winding_at(&ring, [0.5, 0.15]), 0);
    assert_ne!(winding_at(&ring, [0.85, 0.5]), 0);
    assert_eq!(winding_at(&ring, [0.02, 0.5]), 0);
    assert_eq!(winding_at(&box_glyph(), [0.5, 0.5]), -1);
}

// r[verify render.slug.coverage]
#[test]
fn edge_ramp_is_one_pixel_at_every_zoom() {
    let g = box_glyph();
    for zoom in [1.0f32, 10.0, 100.0] {
        let px = 1.0 / (16.0 * zoom);
        let at = |x: f32| slug_coverage(&g, [x, 0.5], px, px);
        assert!((at(0.8 - 0.5 * px) - 1.0).abs() < 1e-3, "zoom {zoom}");
        assert!((at(0.8) - 0.5).abs() < 1e-3, "zoom {zoom}");
        assert!(at(0.8 + 0.5 * px) < 1e-3, "zoom {zoom}");
        assert!((at(0.2) - 0.5).abs() < 1e-3, "zoom {zoom}");
    }
}

// r[verify render.slug.banded]
#[test]
fn banded_read_equals_full_scan() {
    let mut atlas = SlugAtlas::new(64, SLUG_CAP_FLOATS);
    atlas.glyph(1, &box_glyph());
    let ring = ring_glyph();
    let SlugLookup::NeedsUpload(g) = atlas.glyph(2, &ring) else {
        panic!("a new glyph needs an upload");
    };
    for px in [0.03f32, 0.002] {
        for i in 0..=20 {
            for j in 0..=20 {
                let p = [i as f32 / 20.0, j as f32 / 20.0];
                let full = slug_coverage(&ring, p, px, px);
                let banded = atlas.coverage_banded(&g, p, px, px);
                assert!((full - banded).abs() < 1e-5, "{p:?}: {full} vs {banded}");
            }
        }
    }
}

// r[verify render.slug.atlas]
#[test]
fn atlas_lookups_and_uploads() {
    let mut atlas = SlugAtlas::new(SLUG_ROW_TEXELS, SLUG_CAP_FLOATS);
    assert!(matches!(
        atlas.glyph(7, &box_glyph()),
        SlugLookup::NeedsUpload(_)
    ));
    assert!(atlas.prepare().is_some());
    assert!(matches!(atlas.glyph(7, &box_glyph()), SlugLookup::Ready(_)));
    assert_eq!(atlas.prepare(), None);
    assert_eq!(atlas.glyph(8, &[]), SlugLookup::Empty);
    assert_eq!(
        appended_dirty_rect(8, 3, 6),
        Some(TexRect {
            x: 3,
            y: 0,
            w: 3,
            h: 1
        })
    );
    assert_eq!(
        appended_dirty_rect(8, 6, 11),
        Some(TexRect {
            x: 0,
            y: 0,
            w: 8,
            h: 2
        })
    );
}

// r[verify render.slug.reset]
#[test]
fn atlas_resets_past_four_mib_at_the_frame_boundary() {
    assert_eq!(SLUG_CAP_BYTES, 4 * 1024 * 1024);
    let mut atlas = SlugAtlas::new(SLUG_ROW_TEXELS, 200);
    atlas.glyph(1, &box_glyph());
    assert!(!atlas.needs_reset());
    assert!(!atlas.reset_if_needed());
    atlas.glyph(2, &ring_glyph());
    assert!(atlas.needs_reset());
    assert!(matches!(
        atlas.glyph(2, &ring_glyph()),
        SlugLookup::NeedsUpload(_)
    ));
    assert!(atlas.reset_if_needed());
    assert!(atlas.data().is_empty());
    assert!(matches!(
        atlas.glyph(2, &ring_glyph()),
        SlugLookup::NeedsUpload(_)
    ));
    assert!(!atlas.data().is_empty());
}

// r[verify render.slug.shader]
#[test]
fn shaders_carry_the_curve_band_entry_points() {
    for name in [
        "fs_slug",
        "fs_feather",
        "root_code",
        "0x2E74",
        "Makepad B.V.",
        "Lengyel",
    ] {
        assert!(SLUG_BAND_WGSL.contains(name), "wgsl lacks {name}");
    }
    for name in [
        "#version 300 es",
        "slug_coverage",
        "feather_cover",
        "Lengyel",
    ] {
        assert!(SLUG_BAND_GLSL.contains(name), "glsl lacks {name}");
    }
}

// r[verify render.feather.cover]
#[test]
fn feather_sides_mirror_each_other() {
    assert_eq!(feather_cover(0.0, 2.0, FeatherSide::Both), 0.5);
    assert_eq!(feather_cover(0.0, 2.0, FeatherSide::Inside), 0.0);
    assert_eq!(feather_cover(0.0, 2.0, FeatherSide::Outside), 1.0);
    for k in -60..=60 {
        let sd = k as f32 * 0.25;
        let b = feather_cover(sd, 2.0, FeatherSide::Both);
        assert!((b + feather_cover(-sd, 2.0, FeatherSide::Both) - 1.0).abs() < 1e-6);
        let inside = feather_cover(sd, 2.0, FeatherSide::Inside);
        assert!((inside + feather_cover(-sd, 2.0, FeatherSide::Outside) - 1.0).abs() < 1e-6);
    }
    let uniform = FeatherUniform::new(2.0, FeatherSide::Outside, true, None);
    assert_eq!(bytemuck::bytes_of(&uniform).len(), 16);
    assert_eq!(uniform.half_width, -1.0);
}

// r[verify render.feather.radius]
#[test]
fn wider_radius_moves_toward_half() {
    for k in -40..=40 {
        let sd = k as f32 * 0.25;
        for side in [FeatherSide::Both, FeatherSide::Inside, FeatherSide::Outside] {
            assert!(feather_cover(sd + 0.25, 2.0, side) >= feather_cover(sd, 2.0, side) - 1e-6);
        }
        let narrow = feather_cover(sd, 1.0, FeatherSide::Both);
        let wide = feather_cover(sd, 3.0, FeatherSide::Both);
        assert!((wide - 0.5).abs() <= (narrow - 0.5).abs() + 1e-6);
    }
}

fn rounded_rect(steps: usize) -> Vec<Segment> {
    let (hw, hh, r) = (10.0f32, 6.0f32, 3.0f32);
    let corners = [
        [hw - r, -hh + r, -std::f32::consts::FRAC_PI_2],
        [hw - r, hh - r, 0.0],
        [-hw + r, hh - r, std::f32::consts::FRAC_PI_2],
        [-hw + r, -hh + r, std::f32::consts::PI],
    ];
    let mut points = Vec::new();
    for c in corners {
        for s in 0..=steps {
            let a = c[2] + std::f32::consts::FRAC_PI_2 * s as f32 / steps as f32;
            points.push([c[0] + r * a.cos(), c[1] + r * a.sin()]);
        }
    }
    polygon_segments(&points)
}

// r[verify render.feather.distance]
#[test]
fn distances_of_fills_and_strokes() {
    let segs = rounded_rect(16);
    for i in -14..=14 {
        for j in -10..=10 {
            let p = [i as f32, j as f32];
            let exact = rounded_rect_signed_distance(p, [0.0, 0.0], [10.0, 6.0], 3.0);
            assert!((fill_signed_distance(&segs, true, p) - exact).abs() < 0.01);
        }
    }
    let a = polygon_segments(&[[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]]);
    let b = polygon_segments(&[[10.0, 10.0], [30.0, 10.0], [30.0, 30.0], [10.0, 30.0]]);
    let both: Vec<Segment> = a.iter().chain(b.iter()).copied().collect();
    assert!(fill_signed_distance(&both, true, [15.0, 15.0]) > 0.0);
    assert!(fill_signed_distance(&both, false, [15.0, 15.0]) < 0.0);
    let seg = polygon_segments(&[[0.0, 0.0], [10.0, 0.0]]);
    assert_eq!(stroke_signed_distance(&seg, 2.0, [5.0, 5.0]), -3.0);
}

// r[verify render.feather.pack]
// r[verify render.feather.banded]
#[test]
fn packed_shape_reads_like_the_path() {
    let segs = rounded_rect(16);
    let pack = pack_feather(
        &segs,
        FeatherUniform::new(2.0, FeatherSide::Both, true, None),
        1.0,
    );
    assert_eq!(pack.bands[1], segs.len() as f32);
    assert_eq!(pack.bands[2], 3.0);
    assert!(pack.bands[3] > 1.0);
    assert_eq!(pack.bands[4], -17.0);
    for i in -20..=20 {
        for j in -15..=15 {
            let p = [i as f32, j as f32];
            let brute = fill_signed_distance(&segs, true, p);
            if brute.abs() <= 6.0 {
                assert!(
                    (brute - banded_signed_distance(&pack, p)).abs() < 1e-5,
                    "{p:?}"
                );
            }
        }
    }
    assert!(banded_cover(&pack, [0.0, 0.0]) > 0.99);
}

// r[verify render.layout-cache.weight]
#[test]
fn weights_count_text_rows_and_glyphs() {
    assert_eq!(LAYOUT_CACHE_MAX_BYTES, 16 * 1024 * 1024);
    assert_eq!(
        layout_weight(100, 2, 50),
        100 + ENTRY_BYTES + 2 * ROW_BYTES + 50 * GLYPH_BYTES
    );
}

// r[verify render.layout-cache.bytes]
#[test]
fn bytes_follow_inserts_and_replacements() {
    let mut c = LayoutCache::new(1000, 100, true);
    c.insert("a", (), 100);
    c.insert("b", (), 200);
    c.insert("a", (), 150);
    assert_eq!(c.bytes(), 350);
    assert_eq!(c.counted_bytes(), 350);
    assert_eq!(c.len(), 2);
}

// r[verify render.layout-cache.lru]
#[test]
fn a_hit_moves_to_the_newest_end() {
    let mut c = LayoutCache::new(300, 100, true);
    for k in ["a", "b", "c"] {
        c.get_or_insert_with(k, || ((), 100));
    }
    c.end_frame();
    c.get_or_insert_with("a", || ((), 100));
    c.get_or_insert_with("d", || ((), 100));
    c.end_frame();
    assert!(!c.contains(&"b"));
    assert_eq!(c.keys_oldest_first(), vec!["c", "a", "d"]);
    assert_eq!(c.stats().2, 1);
}

fn thrash_misses(pin: bool) -> u64 {
    let mut c = LayoutCache::new(100, 1000, pin);
    for _ in 0..6 {
        for k in ["a", "b", "c", "d"] {
            c.get_or_insert_with(k, || ((), 30));
        }
        c.end_frame();
    }
    c.stats().1
}

// r[verify render.layout-cache.pin]
#[test]
fn visible_set_is_never_evicted() {
    assert_eq!(thrash_misses(true), 4);
    assert_eq!(thrash_misses(false), 24);
    let mut c = LayoutCache::new(100, 1000, true);
    for k in ["a", "b", "c", "d"] {
        c.get_or_insert_with(k, || ((), 30));
    }
    c.end_frame();
    assert_eq!(c.bytes(), 120);
    c.get_or_insert_with("e", || ((), 30));
    c.end_frame();
    assert!(c.bytes() <= 100);
    let mut one = LayoutCache::new(100, 1000, false);
    one.insert("wall", (), 5000);
    assert!(one.contains(&"wall"));
}
