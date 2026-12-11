//! Font metric extraction and Nina's visual-size normalization.
//!
//! The normalization is deliberately simple and inspectable. It does not
//! claim typographic equality: glyph shapes, orthography, hinting, variable
//! font instances, math, and fallback runs can still move a layout. The
//! scale balances vertical visual size against horizontal occupation, and
//! the leading correction targets the reference font's baseline pitch under
//! Typst's ascender/descender text edges.

use ttf_parser::Face;

/// The deterministic mixed-English probe used for average advance width.
/// Kerning and contextual shaping are intentionally excluded: this is a
/// stable metric probe, not a claim that one pangram models every language.
pub const METRIC_SAMPLE: &str =
    "the quick brown fox jumps over the lazy dog. Ordinary mixed text, 1234567890; line-length measurement. ";

#[derive(Debug, Clone, PartialEq)]
pub struct FontMetrics {
    pub family: String,
    pub units_per_em: u16,
    pub x_height_em: f64,
    pub cap_height_em: f64,
    pub ascent_em: f64,
    pub descent_em: f64,
    pub line_gap_em: f64,
    /// ascender - descender, the em height Typst's default ascender/
    /// descender text edges occupy before paragraph leading.
    pub text_height_em: f64,
    /// ascender - descender + line gap, the font's own nominal line height.
    pub line_height_em: f64,
    pub avg_advance_em: f64,
    pub variable: bool,
    pub x_height_estimated: bool,
    pub cap_height_estimated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Normalization {
    pub scale: f64,
    pub leading_em: f64,
    pub vertical_factor: f64,
    pub horizontal_factor: f64,
    pub reference_pitch_em: f64,
    pub unclamped_scale: f64,
    pub unclamped_leading_em: f64,
}

fn em(v: impl Into<f64>, upem: u16) -> f64 {
    v.into() / f64::from(upem)
}

fn glyph_top_em(face: &Face, ch: char, upem: u16) -> Option<f64> {
    let glyph = face.glyph_index(ch)?;
    let bb = face.glyph_bounding_box(glyph)?;
    Some(em(f64::from(bb.y_max), upem))
}

/// Extract first-face metrics from one TTF/OTF/TTC blob. Variable fonts are
/// measured at their default instance. `METRIC_SAMPLE` advances are raw cmap
/// advances, without kerning, ligature substitution, or script shaping.
pub fn extract_metrics(data: &[u8]) -> Result<FontMetrics, String> {
    let face = Face::parse(data, 0).map_err(|e| format!("font parse failed: {e}"))?;
    let upem = face.units_per_em();
    if upem == 0 {
        return Err("font has zero units-per-em".to_string());
    }
    let family = face
        .names()
        .into_iter()
        .find(|n| n.name_id == ttf_parser::name_id::FAMILY && n.is_unicode())
        .and_then(|n| n.to_string())
        .or_else(|| {
            face.names()
                .into_iter()
                .find(|n| n.name_id == ttf_parser::name_id::FULL_NAME && n.is_unicode())
                .and_then(|n| n.to_string())
        })
        .unwrap_or_else(|| "unknown".to_string());

    let mut advance_total = 0.0;
    let mut advance_count = 0usize;
    let mut missing = 0usize;
    for ch in METRIC_SAMPLE.chars() {
        let Some(glyph) = face.glyph_index(ch) else {
            missing += 1;
            continue;
        };
        let Some(advance) = face.glyph_hor_advance(glyph) else {
            missing += 1;
            continue;
        };
        advance_total += f64::from(advance);
        advance_count += 1;
    }
    if advance_count < 24 {
        return Err(format!(
            "font has too little Latin coverage for normalization ({advance_count} usable probe glyphs, {missing} missing)"
        ));
    }
    let avg_advance_em = advance_total / advance_count as f64 / f64::from(upem);

    let x_est = face.x_height().is_none();
    let cap_est = face.capital_height().is_none();
    let x_height_em = face
        .x_height()
        .map(|v| em(v, upem))
        .or_else(|| glyph_top_em(&face, 'x', upem))
        .unwrap_or(0.5);
    let cap_height_em = face
        .capital_height()
        .map(|v| em(v, upem))
        .or_else(|| glyph_top_em(&face, 'H', upem))
        .unwrap_or(0.7);
    let ascent_em = em(face.ascender(), upem);
    let descent_em = em(face.descender(), upem);
    let line_gap_em = em(face.line_gap(), upem);
    let text_height_em = ascent_em - descent_em;
    if x_height_em <= 0.0 || avg_advance_em <= 0.0 || text_height_em <= 0.0 {
        return Err("font metrics are not positive enough for normalization".to_string());
    }
    Ok(FontMetrics {
        family,
        units_per_em: upem,
        x_height_em,
        cap_height_em,
        ascent_em,
        descent_em,
        line_gap_em,
        text_height_em,
        line_height_em: text_height_em + line_gap_em,
        avg_advance_em,
        variable: face.is_variable(),
        x_height_estimated: x_est,
        cap_height_estimated: cap_est,
    })
}

/// Balance x-height against horizontal occupation.
///
/// Formula:
///
/// ```text
/// vertical   = reference.x_height / font.x_height
/// horizontal = reference.avg_advance / font.avg_advance
/// scale      = vertical^0.65 × horizontal^0.35, clamped to 0.55..1.45
/// pitch_ref  = reference.text_height + base_leading
/// leading    = pitch_ref / scale - font.text_height, clamped to 0.05..2.0
/// ```
///
/// The 0.65/0.35 weighting makes perceived lowercase size dominate while
/// still pulling wide fonts down and narrow fonts up. The clamps keep
/// display/pixel stress faces usable instead of allowing mathematically
/// extreme sizes. Kerning, scripts outside the Latin probe, fallback glyphs,
/// weight instances, and shaping are outside the model.
pub fn normalize(reference: &FontMetrics, font: &FontMetrics, base_leading_em: f64) -> Normalization {
    let vertical_factor = reference.x_height_em / font.x_height_em;
    let horizontal_factor = reference.avg_advance_em / font.avg_advance_em;
    let unclamped_scale = vertical_factor.powf(0.65) * horizontal_factor.powf(0.35);
    let scale = unclamped_scale.clamp(0.55, 1.45);
    let reference_pitch_em = reference.text_height_em + base_leading_em;
    let unclamped_leading_em = reference_pitch_em / scale - font.text_height_em;
    let leading_em = unclamped_leading_em.clamp(0.05, 2.0);
    Normalization {
        scale,
        leading_em,
        vertical_factor,
        horizontal_factor,
        reference_pitch_em,
        unclamped_scale,
        unclamped_leading_em,
    }
}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

impl FontMetrics {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"family\":\"{}\",\"unitsPerEm\":{},\"xHeightEm\":{:.6},\"capHeightEm\":{:.6},\"ascentEm\":{:.6},\"descentEm\":{:.6},\"lineGapEm\":{:.6},\"textHeightEm\":{:.6},\"lineHeightEm\":{:.6},\"avgAdvanceEm\":{:.6},\"variable\":{},\"xHeightEstimated\":{},\"capHeightEstimated\":{}}}",
            json_escape(&self.family),
            self.units_per_em,
            self.x_height_em,
            self.cap_height_em,
            self.ascent_em,
            self.descent_em,
            self.line_gap_em,
            self.text_height_em,
            self.line_height_em,
            self.avg_advance_em,
            self.variable,
            self.x_height_estimated,
            self.cap_height_estimated,
        )
    }
}

/// First-face metrics as a compact JSON object. This is the browser-facing
/// wasm contract; malformed or metric-poor fonts return an error string.
pub fn font_metrics_json(data: &[u8]) -> Result<String, String> {
    extract_metrics(data).map(|m| m.to_json())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn libertinus() -> FontMetrics {
        extract_metrics(include_bytes!("../fonts/LibertinusSerif-Regular.otf")).unwrap()
    }

    #[test]
    fn extracts_reference_font_metrics() {
        let m = libertinus();
        assert_eq!(m.family, "Libertinus Serif");
        assert!(m.units_per_em >= 1000);
        assert!(m.x_height_em > 0.35 && m.x_height_em < 0.65, "{}", m.x_height_em);
        assert!(m.cap_height_em > m.x_height_em);
        assert!(m.text_height_em > 0.8 && m.text_height_em < 1.6, "{}", m.text_height_em);
        assert!(m.avg_advance_em > 0.3 && m.avg_advance_em < 0.7, "{}", m.avg_advance_em);
        assert!(!m.x_height_estimated);
    }

    #[test]
    fn metrics_json_contains_the_contract_fields() {
        let j = font_metrics_json(include_bytes!("../fonts/LibertinusSerif-Regular.otf")).unwrap();
        for key in ["xHeightEm", "capHeightEm", "textHeightEm", "lineHeightEm", "avgAdvanceEm"] {
            assert!(j.contains(key), "{key} missing from {j}");
        }
    }

    #[test]
    fn normalization_is_identity_for_the_reference_font() {
        let r = libertinus();
        let n = normalize(&r, &r, 0.65);
        assert!((n.scale - 1.0).abs() < 1e-9);
        assert!((n.leading_em - 0.65).abs() < 1e-9);
    }

    #[test]
    fn normalization_balances_xheight_and_width() {
        let r = libertinus();
        let mut wide_small = r.clone();
        wide_small.x_height_em *= 0.85;
        wide_small.avg_advance_em *= 1.25;
        let n = normalize(&r, &wide_small, 0.65);
        let vertical_only = (r.x_height_em / wide_small.x_height_em).powf(0.65);
        let horizontal_only = (r.avg_advance_em / wide_small.avg_advance_em).powf(0.35);
        assert!(n.scale < vertical_only);
        assert!(n.scale > horizontal_only - 0.001, "{} vs {horizontal_only}", n.scale);
        assert!(n.scale > 1.0, "small x-height still pulls upward: {}", n.scale);
    }

    #[test]
    fn leading_targets_reference_pitch_before_clamping() {
        let r = libertinus();
        let mut tall = r.clone();
        tall.text_height_em *= 1.2;
        let n = normalize(&r, &tall, 0.65);
        let pitch = n.scale * (tall.text_height_em + n.unclamped_leading_em);
        assert!((pitch - n.reference_pitch_em).abs() < 1e-9);
    }
}
