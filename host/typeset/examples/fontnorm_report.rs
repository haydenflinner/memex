//! Corpus comparison for curated-font normalization. Reads the catalog and a
//! content-addressed local font cache, typesets one fixed-A4 corpus and one
//! auto-height corpus in each face, then prints one JSON object per font.
//!
//! Usage:
//!   cargo run -p literate-typeset --example fontnorm_report -- \
//!     host/web/public/fonts/catalog.json ~/.cache/nina-curated-fonts

use std::fs;
use std::path::{Path, PathBuf};

use literate_typeset::{extract_metrics, inject_font, normalize, FontMetrics, Typesetter};

const CORPUS: &str = "= Font normalization corpus\n\nNina pages mix ordinary prose, numbers, inline code and references. The quick brown fox jumps over the lazy dog, but ordinary office text is a better probe than a pangram: invoices total 1,234.50, measurements span 18-42 mm, and readers scan headings before paragraphs.\n\nA second paragraph gives the layout engine enough ordinary lowercase text to expose x-height, advance width and line pitch differences. Typography is not only glyph shape: it is the rhythm of lines, the length of a measure, and the number of page turns a reader must make.\n\n== A representative subsection\n\nNina cards often carry compact implementation prose. A font that silently expands the measure can move a card onto another sheet; a font that silently compresses it can make a print claim more space than it honestly has. This corpus is deliberately plain because decorative display text would hide the ordinary failure mode.\n\n#raw(\"fn layout(width, height) = width * height\"); is representative inline code. Math and non-Latin fallback are intentionally absent: they are separate normalization failure modes, not part of this first slice.\n\nThe final paragraph repeats the reading pattern with enough words to cross several lines in every catalog face. Bounded drift means a reviewer can inspect real page-count and content-height numbers, not a claim that every font has become interchangeable.";

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn corpus_doc(family: &str, size_pt: f64, leading_em: f64, auto_height: bool) -> String {
    let height = if auto_height { "auto".to_string() } else { "841.89pt".to_string() };
    format!(
        "#set page(width: 595.28pt, height: {height}, margin: (x: 54pt, y: 54pt))\n#set text(font: \"{}\", size: {:.3}pt)\n#set par(leading: {:.3}em, justify: true)\n{}\n",
        escape(family),
        size_pt,
        leading_em,
        CORPUS,
    )
}

fn measure(ts: &mut Typesetter, family: &str, size_pt: f64, leading_em: f64) -> Result<(usize, f64), String> {
    let fixed = corpus_doc(family, size_pt, leading_em, false);
    let fixed_pages = ts.render_document_svg_pages(&fixed, None)?.len();
    let auto = corpus_doc(family, size_pt, leading_em, true);
    let auto_pages = ts.render_document_svg_pages(&auto, None)?;
    let height = auto_pages.first().map(|p| p.h_pt).unwrap_or(0.0);
    Ok((fixed_pages, height))
}

fn metrics_json_value(m: &FontMetrics) -> serde_json::Value {
    serde_json::from_str(&m.to_json()).unwrap_or_else(|_| serde_json::json!({}))
}

fn cache_file(cache: &Path, sha: &str) -> PathBuf {
    cache.join(sha)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: fontnorm_report CATALOG_JSON FONT_CACHE_DIR");
        std::process::exit(2);
    }
    let catalog_text = fs::read_to_string(&args[1]).expect("read catalog");
    let catalog: serde_json::Value = serde_json::from_str(&catalog_text).expect("parse catalog");
    let cache = PathBuf::from(&args[2]);
    let fonts = catalog["fonts"].as_array().expect("catalog fonts array");
    let reference_id = catalog["referenceFont"].as_str().expect("reference id");
    let reference_entry = fonts
        .iter()
        .find(|f| f["id"].as_str() == Some(reference_id))
        .expect("reference entry");
    let reference_sha = reference_entry["sha256"].as_str().unwrap();
    let reference_bytes = fs::read(cache_file(&cache, reference_sha))
        .or_else(|_| fs::read("host/web/public/fonts/typst/LibertinusSerif-Regular.otf"))
        .expect("reference bytes");
    let reference = extract_metrics(&reference_bytes).expect("reference metrics");
    let mut reference_ts = Typesetter::new();
    let reference_measure = measure(&mut reference_ts, &reference.family, 13.0, 0.65);
    let reference_height = reference_measure.as_ref().map(|v| v.1).unwrap_or(1.0);

    let mut rows = Vec::new();
    for entry in fonts {
        let id = entry["id"].as_str().unwrap_or("").to_string();
        let family = entry["family"].as_str().unwrap_or("").to_string();
        let sha = entry["sha256"].as_str().unwrap_or("");
        let bytes = if sha == reference_sha {
            reference_bytes.clone()
        } else {
            match fs::read(cache_file(&cache, sha)) {
                Ok(b) => b,
                Err(e) => {
                    rows.push(serde_json::json!({"id": id, "family": family, "error": format!("cache read failed: {e}")}));
                    continue;
                }
            }
        };
        let parsed = extract_metrics(&bytes);
        let Ok(metrics) = parsed else {
            rows.push(serde_json::json!({"id": id, "family": family, "error": parsed.err()}));
            continue;
        };
        if sha != reference_sha {
            inject_font(bytes.clone());
        }
        let norm = normalize(&reference, &metrics, 0.65);
        let mut ts = Typesetter::new();
        let raw = measure(&mut ts, &family, 13.0, 0.65);
        let normalized = measure(&mut ts, &family, 13.0 * norm.scale, norm.leading_em);
        let row = match (raw, normalized) {
            (Ok((raw_pages, raw_height)), Ok((norm_pages, norm_height))) => serde_json::json!({
                "id": id,
                "family": family,
                "metrics": metrics_json_value(&metrics),
                "normalization": {
                    "scale": norm.scale,
                    "leadingEm": norm.leading_em,
                    "verticalFactor": norm.vertical_factor,
                    "horizontalFactor": norm.horizontal_factor,
                    "unclampedScale": norm.unclamped_scale,
                    "unclampedLeadingEm": norm.unclamped_leading_em,
                },
                "raw": {"pages": raw_pages, "autoHeightPt": raw_height},
                "normalized": {"pages": norm_pages, "autoHeightPt": norm_height},
                "drift": {
                    "rawHeightRatio": raw_height / reference_height,
                    "normalizedHeightRatio": norm_height / reference_height,
                    "rawHeightDeltaPct": (raw_height / reference_height - 1.0) * 100.0,
                    "normalizedHeightDeltaPct": (norm_height / reference_height - 1.0) * 100.0,
                }
            }),
            (r, n) => serde_json::json!({
                "id": id,
                "family": family,
                "metrics": metrics_json_value(&metrics),
                "error": format!("raw={} normalized={}", r.err().unwrap_or_default(), n.err().unwrap_or_default())
            }),
        };
        rows.push(row);
    }

    println!("{}", serde_json::to_string_pretty(&serde_json::json!({
        "reference": metrics_json_value(&reference),
        "referenceMeasure": reference_measure.map(|(pages, height)| serde_json::json!({"pages": pages, "autoHeightPt": height})).unwrap_or_else(|e| serde_json::json!({"error": e})),
        "rows": rows,
    })).unwrap());
}
