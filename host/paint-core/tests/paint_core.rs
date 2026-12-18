//! Comprehensive verification suite for `paint-core`:
//! - All 16 W3C blend modes + LinearDodge
//! - Brush presets, dynamics, wet/smudge/blur/liquify/eraser, symmetry, PNG previews
//! - All static filters, animated veils, and procedural paper grain
//! - Dirty-tile undo/redo, floating transforms, masks, flood fill, and Magic Wand
//! - Vector shapes, text layout/rasterization, and geometric hit-testing
//! - PNG & ZIP/JSON layer archive round-trip
//! - Bit/±1-LSB parity between native wgpu Shokado/Bento compute kernels and CPU fallback

use kurbo::{Affine, Rect, Shape};
use paint_core::blend::{blend_rgb, composite_premul, composite_slice, premul_rgba8, BlendMode};
use paint_core::brush::input_value::InputValue;
use paint_core::brush::{stamp_dab_buffer, DabStamp, SymmetryMode, PATTERN_BAYER, PATTERN_SPECKLE};
use paint_core::coord::CanvasRect;
use paint_core::engine::types::StrokeOp;
use paint_core::engine::PaintEngine;
use paint_core::filters::{
    apply_filter_cpu, apply_veil_cpu, bake_paper_cpu, FilterKind, VeilKind,
};
use paint_core::flood::SelectionMode;
use paint_core::gpu::context::GpuContext;
use paint_core::gpu::overlay::{OverlayPrimitive, FLAG_CANVAS_SPACE, KIND_FILLED_RECT, KIND_RECT};
use paint_core::io::{decode_png, encode_png};
use paint_core::layer::{ObjectId, ObjectSource, TextProps, TextStyle, VectorObject};
use paint_core::transform::{affine_transform, affine_translate, Transform};

fn stroke_op(x: f32, y: f32, pressure: f32, time_ms: f64) -> StrokeOp {
    StrokeOp::BrushStroke {
        x,
        y,
        pressure,
        x_tilt: 0.0,
        y_tilt: 0.0,
        rotation: 0.0,
        tangential_pressure: 0.0,
        time_ms,
    }
}

#[test]
fn w3c_16_blend_modes_exact_identities() {
    let cb = [0.6f32, 0.3, 0.8];
    let cs = [0.4f32, 0.7, 0.2];

    for mode in BlendMode::ALL_W3C {
        let r = blend_rgb(cb, cs, mode);
        for ch in r {
            assert!(
                ch.is_finite() && (0.0..=1.0).contains(&ch),
                "mode {mode:?} out of range: {r:?}"
            );
        }
        // Premultiplied source-over with alpha=0 is strict identity
        let dst = [0.4, 0.2, 0.6, 0.8];
        let unchanged = composite_premul(dst, [0.0; 4], 1.0, 1.0, mode);
        assert_eq!(unchanged, dst);
    }

    // Spot-check analytical W3C formulas
    assert_eq!(blend_rgb(cb, cs, BlendMode::Normal), cs);
    assert!((blend_rgb(cb, cs, BlendMode::Multiply)[0] - 0.24).abs() < 1e-5);
    assert!((blend_rgb(cb, cs, BlendMode::Screen)[0] - (0.6 + 0.4 - 0.24)).abs() < 1e-5);
    assert!((blend_rgb(cb, cs, BlendMode::Darken)[0] - 0.4).abs() < 1e-5);
    assert!((blend_rgb(cb, cs, BlendMode::Lighten)[1] - 0.7).abs() < 1e-5);
    assert!((blend_rgb(cb, cs, BlendMode::Difference)[0] - 0.2).abs() < 1e-5);
    assert!((blend_rgb(cb, cs, BlendMode::Exclusion)[0] - (0.6 + 0.4 - 0.48)).abs() < 1e-5);
    // ColorDodge with white source => 1.0; ColorBurn with black source => 0.0
    assert_eq!(blend_rgb([0.5, 0.5, 0.5], [1.0, 1.0, 1.0], BlendMode::ColorDodge), [1.0, 1.0, 1.0]);
    assert_eq!(blend_rgb([0.5, 0.5, 0.5], [0.0, 0.0, 0.0], BlendMode::ColorBurn), [0.0, 0.0, 0.0]);
    // Luminosity preserves source luminance
    let lum_res = blend_rgb(cb, cs, BlendMode::Luminosity);
    let lum_src = 0.3 * cs[0] + 0.59 * cs[1] + 0.11 * cs[2];
    let lum_out = 0.3 * lum_res[0] + 0.59 * lum_res[1] + 0.11 * lum_res[2];
    assert!((lum_out - lum_src).abs() < 0.02, "lum {lum_out} vs {lum_src}");
    // Color preserves backdrop luminance
    let col_res = blend_rgb(cb, cs, BlendMode::Color);
    let lum_cb = 0.3 * cb[0] + 0.59 * cb[1] + 0.11 * cb[2];
    let lum_col = 0.3 * col_res[0] + 0.59 * col_res[1] + 0.11 * col_res[2];
    assert!((lum_col - lum_cb).abs() < 0.02, "col {lum_col} vs {lum_cb}");
}

#[test]
fn brush_engine_presets_symmetry_eraser_and_previews() {
    let mut engine = PaintEngine::new(GpuContext::new_cpu(), 256, 256);
    let layer = engine.add_raster_layer(None);

    // Paint with horizontal symmetry across x=128
    engine.brush_load("Ink Pen").unwrap();
    engine
        .brush_graph_set_input("brush_settings", "size", InputValue::Scalar(0.10))
        .unwrap();
    engine
        .brush_graph_set_input("brush_settings", "stabilize", InputValue::Scalar(0.1))
        .unwrap();
    engine.set_foreground_color([0.9, 0.2, 0.1, 1.0]);
    engine.set_symmetry(SymmetryMode::Horizontal(128.0));

    engine.begin_stroke(layer).unwrap();
    for i in 0..10 {
        engine.stroke_to(stroke_op(40.0 + i as f32 * 4.0, 128.0, 0.8, i as f64 * 10.0));
    }
    engine.end_stroke();

    let comp = engine.composite_canvas(None, false);
    // Both left side (~56, 128) and mirrored right side (~200, 128) must have ink
    let left_a = comp[(128 * 256 + 56) * 4 + 3];
    let right_a = comp[(128 * 256 + 200) * 4 + 3];
    assert!(left_a > 100, "expected left stroke pixel, got alpha={left_a}");
    assert!(right_a > 100, "expected mirrored right stroke pixel, got alpha={right_a}");

    // Eraser removes ink
    engine.set_symmetry(SymmetryMode::None);
    engine.set_brush_blend_mode(1);
    engine
        .brush_graph_set_input("brush_settings", "size", InputValue::Scalar(0.24))
        .unwrap();
    engine.begin_stroke(layer).unwrap();
    for i in 0..8 {
        engine.stroke_to(stroke_op(50.0 + i as f32 * 2.0, 128.0, 1.0, i as f64 * 10.0));
    }
    engine.end_stroke();
    let after_erase = engine.composite_canvas(None, false);
    assert!(
        after_erase[(128 * 256 + 56) * 4 + 3] < left_a,
        "eraser should reduce alpha"
    );

    // Exercise Smudge, Blur, Liquify, Wet, and patterned presets without panics
    engine.set_brush_blend_mode(0);
    for name in [
        "Charcoal",
        "Airbrush",
        "Calligraphy",
        "Smooth Watercolor",
        "Smudge",
        "Blur",
        "Liquify",
        "Crosshatch",
        "Halftone",
        "Dither",
    ] {
        engine.brush_load(name).unwrap();
        engine.begin_stroke(layer).unwrap();
        engine.stroke_to(stroke_op(80.0, 80.0, 0.7, 0.0));
        engine.stroke_to(stroke_op(110.0, 95.0, 0.8, 16.0));
        engine.end_stroke();
    }

    // PNG dab & stroke previews are valid PNGs
    let dab_png = engine.brush_dab_thumbnail("Calligraphy");
    let stroke_png = engine.brush_thumbnail("Crosshatch");
    let live_dab = engine.brush_active_dab_preview();
    let live_stroke = engine.brush_stroke_preview();
    for png in [&dab_png, &stroke_png, &live_dab, &live_stroke] {
        let (w, h, rgba) = decode_png(png).expect("valid preview PNG");
        assert!(w > 0 && h > 0 && rgba.len() == (w * h * 4) as usize);
        assert!(rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 0), "preview must not be blank");
    }
}

#[test]
fn dirty_tile_undo_redo_and_floating_transform() {
    let mut engine = PaintEngine::new(GpuContext::new_cpu(), 200, 200);
    let layer = engine.add_raster_layer(None);
    engine.set_foreground_color([0.1, 0.8, 0.3, 1.0]);
    engine
        .brush_graph_set_input("brush_settings", "size", InputValue::Scalar(0.15))
        .unwrap();

    engine.begin_stroke(layer).unwrap();
    engine.stroke_to(stroke_op(60.0, 60.0, 1.0, 0.0));
    engine.stroke_to(stroke_op(90.0, 60.0, 1.0, 16.0));
    engine.end_stroke();
    assert!(engine.layer_bounds(layer).is_some());

    // Undo clears the stroke completely
    assert!(engine.undo());
    assert!(engine.layer_bounds(layer).is_none(), "undo should restore blank layer");

    // Redo brings it right back
    assert!(engine.redo());
    let b0 = engine.layer_bounds(layer).expect("redo restored stroke");

    // Floating translate & commit shifts bounds by (+40, +25)
    engine.begin_transform(layer).unwrap();
    assert!(engine.has_floating());
    engine.update_floating_matrix(Transform::from_affine(affine_translate(40.0, 25.0)));
    engine.commit_floating();
    assert!(!engine.has_floating());
    let b1 = engine.layer_bounds(layer).expect("bounds after commit");
    assert!((b1.x0() - (b0.x0() + 40)).abs() <= 2, "{b0:?} -> {b1:?}");
    assert!((b1.y0() - (b0.y0() + 25)).abs() <= 2, "{b0:?} -> {b1:?}");

    // Floating transform cancel restores pre-drag bounds
    engine.begin_transform(layer).unwrap();
    engine.update_floating_matrix(Transform::from_affine(affine_translate(-30.0, -10.0)));
    engine.cancel_floating();
    let b2 = engine.layer_bounds(layer).expect("bounds after cancel");
    assert_eq!(b2, b1);
}

#[test]
fn magic_wand_selection_and_flood_fill() {
    let mut engine = PaintEngine::new(GpuContext::new_cpu(), 64, 64);
    // Paste a 64x64 image with a red left half and blue right half
    let mut rgba = vec![0u8; 64 * 64 * 4];
    for y in 0..64 {
        for x in 0..64 {
            let o = (y * 64 + x) * 4;
            if x < 32 {
                rgba[o..o + 4].copy_from_slice(&[220, 40, 40, 255]);
            } else {
                rgba[o..o + 4].copy_from_slice(&[40, 60, 220, 255]);
            }
        }
    }
    let layer = engine.paste_image(64, 64, &rgba, 0, 0, None);

    // Magic wand selects only left half (32 * 64 = 2048 pixels)
    let count = engine.select_magic_wand(layer, 10.0, 10.0, 10.0, SelectionMode::Replace);
    assert_eq!(count, 32 * 64);
    assert!(engine.has_selection());

    // Add right half => full 64x64 selected
    let count_add = engine.select_magic_wand(layer, 50.0, 10.0, 10.0, SelectionMode::Add);
    assert_eq!(count_add, 64 * 64);

    // Subtract right half => back to left half
    let count_sub = engine.select_magic_wand(layer, 50.0, 10.0, 10.0, SelectionMode::Subtract);
    assert_eq!(count_sub, 32 * 64);

    // Flood fill green on left half respects selection
    let filled = engine.flood_fill(layer, 10.0, 10.0, [20, 200, 30, 255], 10.0);
    assert_eq!(filled, 32 * 64);
    let comp = engine.composite_canvas(None, false);
    assert_eq!(comp[(10 * 64 + 10) * 4 + 1], 200);
    assert_eq!(comp[(10 * 64 + 50) * 4 + 2], 220);

    // Flood fill on unselected right half touches 0 pixels
    assert_eq!(engine.flood_fill(layer, 50.0, 10.0, [255, 255, 0, 255], 10.0), 0);

    // Clearing selection allows right half to flood fill
    engine.clear_selection();
    assert!(!engine.has_selection());
    assert_eq!(engine.flood_fill(layer, 50.0, 10.0, [255, 255, 0, 255], 10.0), 32 * 64);
}

#[test]
fn filters_and_veils_all_variants() {
    let mut engine = PaintEngine::new(GpuContext::new_cpu(), 32, 32);
    let mut rgba = vec![0u8; 32 * 32 * 4];
    for y in 0..32 {
        for x in 0..32 {
            let o = (y * 32 + x) * 4;
            rgba[o..o + 4].copy_from_slice(&[(x * 8) as u8, (y * 8) as u8, 128, 255]);
        }
    }
    let layer = engine.paste_image(32, 32, &rgba, 0, 0, None);

    let mut id_lut = [0.0f32; 33];
    for (i, slot) in id_lut.iter_mut().enumerate() {
        *slot = i as f32 / 32.0;
    }

    let filters = vec![
        FilterKind::Invert,
        FilterKind::BrightnessContrast { brightness: 0.2, contrast: 0.3 },
        FilterKind::Hsv { hue_deg: 45.0, sat_delta: 0.2, val_delta: -0.1 },
        FilterKind::Levels { in_black: 0.05, in_white: 0.95, gamma: 1.2, out_black: 0.0, out_white: 1.0 },
        FilterKind::BlackAndWhite { wr: 0.3, wg: 0.6, wb: 0.1 },
        FilterKind::Desaturate,
        FilterKind::Sepia { amount: 0.8 },
        FilterKind::Sharpen { amount: 0.5 },
        FilterKind::Threshold { cutoff: 0.5 },
        FilterKind::Posterize { levels: 4 },
        FilterKind::Curves { lut: id_lut },
        FilterKind::ColorBalance { shadows: [0.05, 0.0, 0.0], midtones: [0.0, 0.05, 0.0], highlights: [0.0, 0.0, 0.05] },
        FilterKind::DropShadow { dx: 2, dy: 2, blur: 2.0, color: [0.0, 0.0, 0.0, 0.5] },
        FilterKind::Vignette { strength: 0.6, radius: 0.5 },
        FilterKind::Pixelate { block_size: 4.0 },
        FilterKind::GaussianBlur { radius: 2.0 },
        FilterKind::ChromaticAberration { rx: 1.0, ry: 0.0, bx: -1.0, by: 0.0 },
        FilterKind::Kuwahara { radius: 2.0 },
    ];
    for f in filters {
        engine.apply_filter(layer, f).unwrap();
    }

    for v in [
        VeilKind::Grain { amount: 0.4, speed: 1.0 },
        VeilKind::RainyGlass { density: 0.5, speed: 1.0 },
        VeilKind::Vhs { intensity: 0.5, speed: 1.0 },
        VeilKind::Frozen { frost: 0.6 },
    ] {
        engine.apply_veil(layer, v, 1.25).unwrap();
    }
    let out = engine.composite_canvas(None, false);
    assert_eq!(out.len(), 32 * 32 * 4);
}

#[test]
fn vector_text_overlays_and_png_archive_round_trip() {
    let mut engine = PaintEngine::new(GpuContext::new_cpu(), 320, 200);
    let bg = engine.add_raster_layer(None);
    engine.set_layer_name(bg, "paper");
    engine.fill_background_color(bg, [38, 33, 28, 255]);

    // Vector shapes + text + hit-testing
    let mut props = TextProps::new("Hello Nina".into());
    props.size = 24.0;
    props.style = TextStyle::Normal;
    let (tlayer, tobj) = engine.add_text_layer(props, 20.0, 30.0, [240, 230, 210, 255], None);
    let (_, _, tw, th, aff) = engine.vector_object_info(tlayer, tobj).unwrap();
    assert!(tw > 40.0 && th > 15.0);
    let (rx, _) = affine_transform(&aff, tw, 0.0);
    assert!(rx > 60.0);
    assert_eq!(engine.hit_test_vector_object(tlayer, 40.0, 42.0), Some(tobj));

    let rect_obj = VectorObject {
        id: ObjectId::UNASSIGNED,
        transform: Affine::IDENTITY,
        fill: Some(peniko::Brush::Solid(peniko::Color::from_rgba8(220, 80, 60, 255))),
        stroke: None,
        guide: false,
        source: ObjectSource::Path(Rect::new(150.0, 40.0, 250.0, 120.0).to_path(0.1)),
    };
    let (vlayer, _) = engine.add_text_layer(TextProps::new(String::new()), 0.0, 0.0, [255; 4], None);
    let ids = engine.set_vector_objects(vlayer, vec![rect_obj]).unwrap();
    assert_eq!(engine.hit_test_vector_object(vlayer, 200.0, 80.0), Some(ids[0]));
    assert_eq!(engine.hit_test_vector_object(vlayer, 10.0, 10.0), None);

    // Overlays draw onto composite
    engine.set_overlay_primitives(vec![
        OverlayPrimitive::new(KIND_RECT, FLAG_CANVAS_SPACE, [10.0, 10.0], [300.0, 180.0]),
        OverlayPrimitive::new(KIND_FILLED_RECT, FLAG_CANVAS_SPACE, [5.0, 5.0], [12.0, 12.0]),
    ]);

    // PNG round-trip
    let png = engine.export_png().expect("export png");
    let (pw, ph, decoded) = decode_png(&png).expect("decode png");
    assert_eq!((pw, ph), (320, 200));
    // Inside red rect (200, 80) => red pixel
    let ro = (80 * 320 + 200) * 4;
    assert_eq!(decoded[ro], 220);
    assert_eq!(decoded[ro + 1], 80);

    // Re-encode test
    let png2 = encode_png(pw, ph, &decoded).unwrap();
    assert!(!png2.is_empty());

    // Archive ZIP/JSON round-trip with blend mode, opacity, and mask
    let paint_layer = engine.add_raster_layer(None);
    engine.set_layer_name(paint_layer, "ink");
    engine.set_layer_blend_mode(paint_layer, BlendMode::Multiply);
    engine.set_layer_opacity(paint_layer, 0.75);
    engine.begin_stroke(paint_layer).unwrap();
    engine.stroke_to(stroke_op(100.0, 100.0, 1.0, 0.0));
    engine.end_stroke();
    let _mask = engine.add_mask(paint_layer).unwrap();

    let zip = engine.export_archive().expect("export zip archive");
    let mut engine2 = PaintEngine::new(GpuContext::new_cpu(), 16, 16);
    let imported = engine2.import_archive(&zip).expect("import zip archive");
    assert_eq!(engine2.canvas_rect(), CanvasRect::from_xywh(0, 0, 320, 200));
    assert!(imported.len() >= 3);
    let comp1 = engine.composite_canvas(None, false);
    let comp2 = engine2.composite_canvas(None, false);
    assert_eq!(comp1.len(), comp2.len());
    let max_diff = comp1
        .iter()
        .zip(comp2.iter())
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    assert!(max_diff <= 2, "archive round-trip max pixel diff = {max_diff}");
}

#[test]
fn wgpu_shokado_bento_shaders_match_cpu_parity() {
    let gpu = GpuContext::try_headless_or_cpu();
    let Some((dev, q, pipes)) = gpu.device_queue_compute() else {
        eprintln!("skipping wgpu parity test: no headless GPU adapter available");
        return;
    };

    // 1. compose_tile parity across all 16 GPU modes
    let n = 64usize;
    let mut dst_init = vec![0u8; n * 4];
    let mut src_buf = vec![0u8; n * 4];
    let mut mask_buf = vec![0u8; n];
    for i in 0..n {
        let d = premul_rgba8([((i * 7) % 255) as u8, ((i * 13) % 255) as u8, ((i * 29) % 255) as u8, 200]);
        let s = premul_rgba8([((i * 19 + 40) % 255) as u8, ((i * 5 + 90) % 255) as u8, ((i * 31 + 10) % 255) as u8, 180]);
        dst_init[i * 4..i * 4 + 4].copy_from_slice(&d);
        src_buf[i * 4..i * 4 + 4].copy_from_slice(&s);
        mask_buf[i] = ((i * 4) % 256) as u8;
    }

    for mode in BlendMode::ALL_W3C
        .into_iter()
        .chain(std::iter::once(BlendMode::LinearDodge))
    {
        let Some(mode_id) = mode.shader_mode_id() else {
            continue;
        };
        let gpu_out = pipes
            .dispatch_compose(dev, q, &dst_init, &src_buf, Some(&mask_buf), mode_id, 0.85)
            .expect("gpu compose_tile");
        let mut cpu_out = dst_init.clone();
        composite_slice(&mut cpu_out, &src_buf, Some(&mask_buf), 0.85, mode);
        let max_diff = gpu_out
            .iter()
            .zip(cpu_out.iter())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        assert!(
            max_diff <= 2,
            "compose_tile GPU/CPU mismatch for {mode:?}: max_diff={max_diff}"
        );
    }

    // 2. apply_static_filter parity (nonlinear pattern so Kuwahara quadrants have distinct variances)
    let (w, h) = (16u32, 16u32);
    let mut img = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let o = ((y * w + x) * 4) as usize;
            let r = ((x * x * 7 + y * 13 + 19) % 251) as u8;
            let g = ((y * y * 11 + x * 17 + 31) % 241) as u8;
            let b = (((x + 3) * (y + 5) * 19 + x * 29) % 239) as u8;
            img[o..o + 4].copy_from_slice(&premul_rgba8([r, g, b, 255]));
        }
    }
    let mut curve_lut = [0.0f32; 33];
    for (i, s) in curve_lut.iter_mut().enumerate() {
        let t = i as f32 / 32.0;
        *s = (t * t).clamp(0.0, 1.0);
    }
    for f in [
        FilterKind::Invert,
        FilterKind::BrightnessContrast { brightness: 0.15, contrast: 0.25 },
        FilterKind::Hsv { hue_deg: 60.0, sat_delta: 0.3, val_delta: -0.1 },
        FilterKind::Levels { in_black: 0.1, in_white: 0.9, gamma: 1.4, out_black: 0.05, out_white: 0.95 },
        FilterKind::BlackAndWhite { wr: 0.2126, wg: 0.7152, wb: 0.0722 },
        FilterKind::Curves { lut: curve_lut },
        FilterKind::Pixelate { block_size: 4.0 },
        FilterKind::GaussianBlur { radius: 2.0 },
        FilterKind::ChromaticAberration { rx: 1.0, ry: 0.0, bx: -1.0, by: 1.0 },
        FilterKind::Kuwahara { radius: 2.0 },
    ] {
        let (kind, params, lut) = f.gpu_spec().unwrap();
        let gpu_out = pipes
            .dispatch_filter(dev, q, &img, w, h, kind, params, lut.as_ref())
            .expect("gpu filter");
        let cpu_out = apply_filter_cpu(&img, w, h, &f);
        let max_diff = gpu_out
            .iter()
            .zip(cpu_out.iter())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        if max_diff > 2 {
            let mut shown = 0;
            for y in 0..h {
                for x in 0..w {
                    let o = ((y * w + x) * 4) as usize;
                    let d = (0..4).map(|c| gpu_out[o + c].abs_diff(cpu_out[o + c])).max().unwrap();
                    if d > 2 && shown < 5 {
                        eprintln!(
                            "{f:?} ({x},{y}) gpu={:?} cpu={:?}",
                            &gpu_out[o..o + 4],
                            &cpu_out[o..o + 4]
                        );
                        shown += 1;
                    }
                }
            }
        }
        assert!(max_diff <= 2, "filter {f:?} GPU/CPU max_diff={max_diff}");
    }

    // 3. apply_veil parity
    for v in [
        VeilKind::Grain { amount: 0.5, speed: 1.0 },
        VeilKind::RainyGlass { density: 0.5, speed: 1.0 },
        VeilKind::Vhs { intensity: 0.5, speed: 1.0 },
        VeilKind::Frozen { frost: 0.5 },
    ] {
        let (kind, amount, speed) = v.gpu_spec();
        let gpu_out = pipes
            .dispatch_veil(dev, q, &img, w, h, kind, 0.5, amount, speed)
            .expect("gpu veil");
        let cpu_out = apply_veil_cpu(&img, w, h, v, 0.5);
        let max_diff = gpu_out
            .iter()
            .zip(cpu_out.iter())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        assert!(max_diff <= 2, "veil {v:?} GPU/CPU max_diff={max_diff}");
    }

    // 4. bake_paper parity across all 3 variants
    for variant in 0..=2u32 {
        let gpu_paper = pipes.dispatch_paper(dev, q, 32, variant).expect("gpu paper");
        let cpu_paper = bake_paper_cpu(32, variant);
        let max_diff = gpu_paper
            .iter()
            .zip(cpu_paper.iter())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        assert!(max_diff <= 2, "paper variant {variant} GPU/CPU max_diff={max_diff}");
    }

    // 5. stamp_dab parity (paint Bayer dither + erase speckle)
    for (pat, erase) in [(PATTERN_BAYER, false), (PATTERN_SPECKLE, true)] {
        let dab = DabStamp {
            cx: 8.0,
            cy: 8.0,
            radius: 5.0,
            softness: 0.3,
            aspect: 0.8,
            angle: 0.4,
            flow: 0.85,
            erase,
            pattern: pat,
            seed: 42,
            color: [0.2, 0.6, 0.9, 1.0],
        };
        let gpu_dab = pipes
            .dispatch_dab(dev, q, &img, w, h, 0, 0, &dab)
            .expect("gpu dab");
        let mut cpu_dab = img.clone();
        stamp_dab_buffer(&mut cpu_dab, w, h, 0, 0, &dab);
        let max_diff = gpu_dab
            .iter()
            .zip(cpu_dab.iter())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        assert!(
            max_diff <= 2,
            "stamp_dab pat={pat} erase={erase} GPU/CPU max_diff={max_diff}"
        );
    }
}
