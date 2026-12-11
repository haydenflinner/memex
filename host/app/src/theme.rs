//! Overlay palette and type. Chrome is paint-core text, never page ink.

use std::collections::BTreeMap;

use paint_core::layer::TextProps;

use crate::edit::SourceLayout;

// The Vannevar Memex studio palette: the web editor's light chrome
// (`host/web/src/app/styles/theme.css`) and Quick (`host/quick/src/vtheme.rs`)
// wear the same family. Crisp white paper, near-black ink, one hue
// (Redbud `#9f0f80`) for the accent. Never beige.

/// Opaque canvas fill. The present shader checkers transparent pixels, so
/// this has to live on a raster layer, not only `set_viewport_bg`.
pub const PAPER_RGBA: [u8; 4] = [255, 255, 255, 255];
pub const PAPER: [f32; 4] = [
    PAPER_RGBA[0] as f32 / 255.0,
    PAPER_RGBA[1] as f32 / 255.0,
    PAPER_RGBA[2] as f32 / 255.0,
    1.0,
];
/// Desk around the canvas rectangle (`#f8f7fb`, the raised-paper tone).
/// Viewport uses `PAPER` so pan/zoom looks like one infinite sheet
/// instead of a page on a desk.
#[allow(dead_code)]
pub const DESK: [f32; 4] = [0.973, 0.969, 0.984, 1.0];

/// Ink `#18141f`.
pub const INK: [u8; 4] = [24, 20, 31, 255];
/// `INK` as a hex string. The typeset ink the prose bake defaults to.
pub const INK_HEX: &str = "#18141f";
pub const TITLE: [u8; 4] = [24, 20, 31, 255];
/// Secondary text `#5d5768`: 4.5:1 or better on white (WCAG AA).
pub const MUTE: [u8; 4] = [93, 87, 104, 255];
pub const LABEL: [u8; 4] = [93, 87, 104, 255];
/// The current-line band: Redbud, translucent.
pub const BAND: [u8; 4] = [159, 15, 128, 150];
pub const NOTE: [u8; 4] = [70, 62, 92, 255];
/// Provisional OCR text. Teal-adjacent to the code pen it feeds,
/// deepened to read on white.
pub const OCR: [u8; 4] = [0, 122, 108, 255];
pub const OK: [u8; 4] = [0, 125, 80, 255];
pub const FAIL: [u8; 4] = [199, 56, 49, 255];

/// Lined-paper rules. A whisper over the ink, not under it (overlay
/// primitives draw on top, so they stay quiet enough to ignore).
/// Cool lavender grey, not warm.
pub const RULE: [f32; 4] = [0.36, 0.33, 0.45, 0.14];
/// `INK` as floats for overlay primitives (caret).
pub const INK_F: [f32; 4] = [
    INK[0] as f32 / 255.0,
    INK[1] as f32 / 255.0,
    INK[2] as f32 / 255.0,
    1.0,
];

pub const TITLE_SIZE: f32 = 26.0;
pub const STATUS_SIZE: f32 = 16.0;
pub const OVERLAY_SIZE: f32 = 17.0;
pub const OVERLAY_LEADING: f32 = 1.45;
pub const LABEL_SIZE: f32 = 15.0;

pub const TYPE_MIN: f32 = 0.8;
pub const TYPE_MAX: f32 = 2.0;
pub const TYPE_STEP: f32 = 0.1;

pub fn clamp_type(scale: f32) -> f32 {
    ((scale * 20.0).round() / 20.0).clamp(TYPE_MIN, TYPE_MAX)
}

/// Chrome is sized in zoom-compensated canvas units, so its scale ranges
/// far wider than the user-facing type scale.
pub fn clamp_chrome(scale: f32) -> f32 {
    scale.clamp(0.05, 24.0)
}

pub fn load_type_scale() -> f32 {
    std::fs::read_to_string(type_scale_path())
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .map(clamp_type)
        .unwrap_or(1.0)
}

pub fn save_type_scale(scale: f32) {
    let path = type_scale_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, format!("{:.2}\n", clamp_type(scale)));
}

fn type_scale_path() -> std::path::PathBuf {
    crate::cmds::cache_dir().join("type-scale")
}

pub const TITLE_Y: f64 = 36.0;
#[allow(dead_code)]
pub const STATUS_PAD: f64 = 56.0;
pub const LABEL_ABOVE: f64 = 36.0;
pub const STATUS_LEADING: f32 = 1.45;

pub fn overlay_line_h(scale: f32) -> f64 {
    OVERLAY_SIZE as f64 * clamp_chrome(scale) as f64 * OVERLAY_LEADING as f64
}

pub fn status_line_h(scale: f32) -> f64 {
    STATUS_SIZE as f64 * clamp_chrome(scale) as f64 * STATUS_LEADING as f64
}

fn wght(w: f32) -> BTreeMap<String, f32> {
    BTreeMap::from([("wght".to_string(), w)])
}

pub fn source_props(text: String, layout: SourceLayout) -> TextProps {
    let mut props = TextProps::new(text);
    props.size = layout.size as f32;
    props.line_height = layout.line_height as f32;
    props.letter_spacing = 0.2;
    props.variations = wght(430.0);
    props
}

pub fn overlay_props() -> TextProps {
    overlay_props_scaled(1.0)
}

pub fn overlay_props_scaled(scale: f32) -> TextProps {
    let mut props = TextProps::new(String::new());
    props.size = OVERLAY_SIZE * clamp_type(scale);
    props.line_height = OVERLAY_LEADING;
    props.letter_spacing = 0.15;
    props.variations = wght(400.0);
    props
}

pub fn title_props(text: String) -> TextProps {
    let mut props = TextProps::new(text);
    props.size = TITLE_SIZE;
    props.line_height = 1.1;
    props.letter_spacing = 0.45;
    props.variations = wght(520.0);
    props
}

pub fn label_props(text: String) -> TextProps {
    let mut props = TextProps::new(text);
    props.size = LABEL_SIZE;
    props.line_height = 1.2;
    props.letter_spacing = 1.1;
    props.variations = wght(500.0);
    props
}

pub fn status_props(text: String) -> TextProps {
    let mut props = TextProps::new(text);
    props.size = STATUS_SIZE;
    props.line_height = STATUS_LEADING;
    props.letter_spacing = 0.3;
    props.variations = wght(400.0);
    props
}

pub fn status_overlay(pen: &str, mode: &str, loc: &str, msg: &str) -> String {
    format!("{pen} · {mode}    {loc}\n{msg}")
}

pub fn painted_title(name: &str, dirty: bool) -> String {
    if dirty {
        format!("{name}  ·")
    } else {
        name.to_string()
    }
}

pub fn inspect_label(text: &str) -> &'static str {
    let first = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    if first.is_empty() {
        return "";
    }
    if first.starts_with("pens") || first.starts_with("keys") {
        return "keys";
    }
    match first_token(first) {
        "checks" => "checks",
        "items" => "items",
        "callers" | "callee" => "callers",
        "dataflow" => "dataflow",
        "fns" => "fns",
        "page" => "counts",
        "workspace" => "workspace",
        "namespace" => "namespace",
        _ => "notes",
    }
}

fn first_token(line: &str) -> &str {
    line.split(|c: char| !c.is_ascii_alphabetic() && c != '_')
        .next()
        .unwrap_or("")
}

pub fn results_label(lines: &[(String, bool)]) -> &'static str {
    if lines.iter().any(|(t, _)| !t.is_empty()) {
        "checks"
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_is_two_quiet_lines() {
        let s = status_overlay("comment", "type", "L2:1", "ran 2/2");
        assert_eq!(s, "comment · type    L2:1\nran 2/2");
        assert_eq!(
            (PAPER[0] * 255.0).round() as u8,
            PAPER_RGBA[0],
            "desk and paper share one sRGB"
        );
        // Studio light: white paper, dark ink, never the old warm ground.
        assert_eq!(PAPER_RGBA, [255, 255, 255, 255]);
        assert!(INK.iter().take(3).all(|&c| c < 40));
        assert_ne!(INK_HEX, "#ece4d6");
        assert_eq!(painted_title("square", true), "square  ·");
    }

    #[test]
    fn column_labels_follow_content() {
        assert_eq!(inspect_label(""), "");
        assert_eq!(inspect_label("pens     1/2 pens"), "keys");
        assert_eq!(inspect_label("checks (2)\n  square(0) == 0"), "checks");
        assert_eq!(inspect_label("page\nname      square"), "counts");
        assert_eq!(inspect_label("square  <-  1 caller(s)"), "notes");
        assert_eq!(results_label(&[]), "");
        assert_eq!(results_label(&[("".into(), true)]), "");
        assert_eq!(
            results_label(&[("·  square(0) is 0".into(), true)]),
            "checks"
        );
    }

    #[test]
    fn type_scale_snaps_to_readable_steps() {
        assert_eq!(clamp_type(1.0), 1.0);
        assert_eq!(clamp_type(1.05), 1.05);
        assert_eq!(clamp_type(0.5), TYPE_MIN);
        assert_eq!(clamp_type(9.0), TYPE_MAX);
        assert!((overlay_props_scaled(2.0).size - OVERLAY_SIZE * TYPE_MAX).abs() < 0.01);
        assert!(overlay_line_h(1.3) > overlay_line_h(1.0));
        assert!(status_line_h(1.3) > status_line_h(1.0));
    }
}
