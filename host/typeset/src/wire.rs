//! The JSON wire shapes a web host reads from a typeset: `typesetMarkup`
//! (raster) and `typesetSvg` (vector). One definition, so the standalone
//! typeset module (`host/typeset-wasm`) and the full module answer with
//! the same fields.

use crate::{Diag, Render, SvgRender};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::collections::HashMap;

fn links(l: &[crate::RenderLink]) -> Vec<serde_json::Value> {
    l.iter()
        .map(|l| serde_json::json!({ "dest": l.dest, "x": l.x, "y": l.y, "w": l.w, "h": l.h }))
        .collect()
}

fn labels(l: Option<&str>) -> Option<serde_json::Value> {
    l.and_then(|j| serde_json::from_str(j).ok())
}

/// A raster typeset as JSON: `{data, px_w, px_h, ppp, baseline, y0,
/// doc_h, links, labels}` (`data` is base64 RGBA), or `{error}`.
pub fn raster_json(out: Result<Option<Render>, String>) -> String {
    let v = match out {
        Ok(Some(r)) => serde_json::json!({
            "data": STANDARD.encode(&r.rgba),
            "px_w": r.width,
            "px_h": r.height,
            "ppp": r.ppp as f64,
            "baseline": r.baseline.map(|b| b as f64),
            // document-space bitmap px: where row 0 sits, and the full height
            "y0": r.y0 as f64,
            "doc_h": r.doc_h as f64,
            "links": links(&r.links),
            "labels": labels(r.labels.as_deref()),
        }),
        Ok(None) => serde_json::json!({ "error": "empty typeset output" }),
        Err(e) => serde_json::json!({ "error": e }),
    };
    serde_json::to_string(&v).unwrap_or_else(|_| "{}".into())
}

/// A vector typeset as JSON: `{svg, w, h, baseline, links, labels}` in
/// document pt, or `{error}`.
pub fn svg_json(out: Result<Option<SvgRender>, String>) -> String {
    let v = match out {
        Ok(Some(r)) => serde_json::json!({
            "svg": r.svg,
            "w": r.w_pt,
            "h": r.h_pt,
            "baseline": r.baseline.map(|b| b as f64),
            "links": links(&r.links),
            "labels": labels(r.labels.as_deref()),
        }),
        Ok(None) => serde_json::json!({ "error": "empty typeset output" }),
        Err(e) => serde_json::json!({ "error": e }),
    };
    serde_json::to_string(&v).unwrap_or_else(|_| "{}".into())
}

/// A complete document as vector pages: `{pages: [{svg, w, h, baseline,
/// links, labels}]}`, or `{error}`. Each page has its own fixed dimensions,
/// unlike the prose bake's single self-sizing page.
pub fn svg_pages_json(out: Result<Vec<SvgRender>, String>) -> String {
    let v = match out {
        Ok(pages) => serde_json::json!({
            "pages": pages.iter().map(|r| serde_json::json!({
                "svg": r.svg,
                "w": r.w_pt,
                "h": r.h_pt,
                "baseline": r.baseline.map(|b| b as f64),
                "links": links(&r.links),
                "labels": labels(r.labels.as_deref()),
            })).collect::<Vec<_>>()
        }),
        Err(e) => serde_json::json!({ "error": e }),
    };
    serde_json::to_string(&v).unwrap_or_else(|_| "{}".into())
}

/// A complete document print bake: vector proof pages plus PDF bytes from
/// the same compile. `{pages, pdf, bytes}` or `{error}`.
pub fn print_json(out: Result<(Vec<SvgRender>, Vec<u8>), String>) -> String {
    let v = match out {
        Ok((pages, pdf)) => serde_json::json!({
            "pages": pages.iter().map(|r| serde_json::json!({
                "svg": r.svg,
                "w": r.w_pt,
                "h": r.h_pt,
                "baseline": r.baseline.map(|b| b as f64),
                "links": links(&r.links),
                "labels": labels(r.labels.as_deref()),
            })).collect::<Vec<_>>(),
            "pdf": STANDARD.encode(&pdf),
            "bytes": pdf.len(),
        }),
        Err(e) => serde_json::json!({ "error": e }),
    };
    serde_json::to_string(&v).unwrap_or_else(|_| "{}".into())
}

/// A complete document as PDF bytes: `{pdf, bytes}` where `pdf` is
/// base64, or `{error}`. Byte emission stays inside the typeset module.
pub fn pdf_json(out: Result<Vec<u8>, String>) -> String {
    let v = match out {
        Ok(bytes) => serde_json::json!({ "pdf": STANDARD.encode(&bytes), "bytes": bytes.len() }),
        Err(e) => serde_json::json!({ "error": e }),
    };
    serde_json::to_string(&v).unwrap_or_else(|_| "{}".into())
}

/// `Typesetter::check` as JSON: `{errors: [{line, col, message, hints,
/// syntax}]}`. An empty list means Typst accepts the markup.
pub fn diags_json(d: &[Diag]) -> String {
    let errors: Vec<serde_json::Value> = d
        .iter()
        .map(|e| {
            serde_json::json!({
                "line": e.line, "col": e.col, "message": e.message,
                "hints": e.hints, "syntax": e.syntax,
            })
        })
        .collect();
    serde_json::json!({ "errors": errors }).to_string()
}

/// A `{name: base64}` file map (what `filesForMarkup` produces) as
/// bytes. Entries that do not decode are dropped; malformed JSON is an
/// error.
pub fn files_from_json(json: &str) -> Result<HashMap<String, Vec<u8>>, String> {
    let names: HashMap<String, String> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(names
        .into_iter()
        .filter_map(|(k, v)| STANDARD.decode(v).ok().map(|b| (k, b)))
        .collect())
}
