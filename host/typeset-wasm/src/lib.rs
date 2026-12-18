//! The standalone typeset module (⚡/typeset-module). Prose cards bake
//! here, in their own small wasm, so a text page typesets before the full
//! `literate-wasm` module (eval, tapes, dataframes) has downloaded. The
//! entry points and their JSON match the eval worker's `typeset` and
//! `typesetsvg` ops (`literate_typeset::wire`).

// r[impl app.prose.typeset-module]

use literate_typeset::{wire, Typesetter, PIXELS_PER_UNIT};
use std::cell::RefCell;
use std::collections::HashMap;
use wasm_bindgen::prelude::*;

thread_local! {
    /// One typesetter per instance: its font book and comemo caches are
    /// what make the second bake fast.
    static TS: RefCell<Option<Typesetter>> = const { RefCell::new(None) };
}

fn with_ts<R>(f: impl FnOnce(&mut Typesetter) -> R) -> R {
    TS.with(|c| {
        let mut slot = c.borrow_mut();
        f(slot.get_or_insert_with(Typesetter::new))
    })
}

fn files(json: Option<String>) -> Result<Option<HashMap<String, Vec<u8>>>, JsError> {
    match json {
        Some(j) if !j.is_empty() => wire::files_from_json(&j).map(Some).map_err(|e| JsError::new(&e)),
        _ => Ok(None),
    }
}

/// Raster bake: `markup` wrapped at `w` page units, `ppp` px per unit
/// (clamped 1..8), `ink` the default text fill. `files_json` is the
/// `{name: base64}` map from `filesForMarkup`, or nothing. A
/// `view_y0`/`view_y1` pair (document pt) rasterizes only that window.
/// Returns the `typesetMarkup` JSON.
#[wasm_bindgen(js_name = typeset)]
pub fn typeset(
    markup: &str,
    w: f64,
    ink: Option<String>,
    ppp: Option<f64>,
    files_json: Option<String>,
    view_y0: Option<f64>,
    view_y1: Option<f64>,
) -> Result<String, JsError> {
    let ppp = (ppp.unwrap_or(PIXELS_PER_UNIT as f64) as f32).clamp(1.0, 8.0);
    let ink = ink.unwrap_or_else(|| "#1b1b1b".to_string());
    let files = files(files_json)?;
    let out = with_ts(|ts| match (view_y0, view_y1) {
        (Some(y0), Some(y1)) => ts.render_slice(markup, w, ppp, &ink, files.as_ref(), (y0, y1)),
        _ => ts.render_with(markup, w, ppp, &ink, files.as_ref()),
    });
    Ok(wire::raster_json(out))
}

/// Vector bake: the `typesetSvg` JSON for `markup` at width `w`.
#[wasm_bindgen(js_name = typesetSvg)]
pub fn typeset_svg(
    markup: &str,
    w: f64,
    ink: Option<String>,
    files_json: Option<String>,
) -> Result<String, JsError> {
    let ink = ink.unwrap_or_else(|| "#1b1b1b".to_string());
    let files = files(files_json)?;
    Ok(wire::svg_json(with_ts(|ts| ts.render_svg(markup, w, &ink, files.as_ref()))))
}

/// Vector bake of a complete Typst document, one SVG per fixed page.
/// Unlike `typesetSvg`, no Nina prose wrapper or rewrite is applied: the
/// caller owns the whole document (`#set page`, margins, headers, footers).
/// Returns the `typesetPages` JSON.
#[wasm_bindgen(js_name = typesetPages)]
pub fn typeset_pages(source: &str, files_json: Option<String>) -> Result<String, JsError> {
    let files = files(files_json)?;
    Ok(wire::svg_pages_json(with_ts(|ts| ts.render_document_svg_pages(source, files.as_ref()))))
}

/// Vector proof pages plus PDF bytes for a complete caller-owned Typst
/// document, emitted from one compile. Returns the `typesetPrint` JSON.
#[wasm_bindgen(js_name = typesetPrint)]
pub fn typeset_print(source: &str, files_json: Option<String>) -> Result<String, JsError> {
    let files = files(files_json)?;
    Ok(wire::print_json(with_ts(|ts| ts.render_document_print(source, files.as_ref()))))
}

/// PDF bytes for a complete caller-owned Typst document. Same source and
/// file map as `typesetPages`; the JSON answer is `{pdf, bytes}` with the
/// payload base64-encoded.
#[wasm_bindgen(js_name = typesetPdf)]
pub fn typeset_pdf(source: &str, files_json: Option<String>) -> Result<String, JsError> {
    let files = files(files_json)?;
    Ok(wire::pdf_json(with_ts(|ts| ts.render_document_pdf(source, files.as_ref()))))
}

/// Typst's errors for prose `markup`, each at its line and column in the
/// markup: the `diags_json` shape. `prelude` is typeset before the card
/// (errors there get line 0). `full` false checks the parse only; true
/// also compiles and lays out.
// r[impl app.prose.check]
#[wasm_bindgen(js_name = typesetCheck)]
pub fn typeset_check(prelude: &str, markup: &str, full: bool) -> String {
    wire::diags_json(&with_ts(|ts| ts.check(prelude, markup, full)))
}


/// Current wasm linear memory in bytes. Browser print probes use this to
/// separate comemo/cache memory growth from worker message serialization
/// when a dense fixed-page compile fails to settle.
#[cfg(target_family = "wasm")]
#[wasm_bindgen(js_name = typesetMemoryBytes)]
pub fn typeset_memory_bytes() -> usize {
    core::arch::wasm32::memory_size::<0>() * 65536
}

/// Non-wasm build convenience for shared type generation; native callers do
/// not use this probe.
#[cfg(not(target_family = "wasm"))]
#[allow(dead_code)]
pub fn typeset_memory_bytes() -> usize {
    0
}

/// Push a font blob (TTF/OTF/TTC) into this module's typesetter, present
/// and future. Returns the number of faces parsed.
#[wasm_bindgen(js_name = typesetAddFont)]
pub fn typeset_add_font(data: &[u8]) -> u32 {
    literate_typeset::inject_font(data.to_vec()) as u32
}

/// Register all files of a runtime Typst package (`spec` like
/// `@preview/gribouille:0.11.0`, `files_json` as `{relPath: base64}`).
/// Packages are fetched lazily on demand from separate user-replaceable
/// assets and never statically embedded in the WASM binary.
// r[impl app.prose.packages]
#[wasm_bindgen(js_name = typesetAddPackage)]
pub fn typeset_add_package(spec: &str, files_json: &str) -> Result<u32, JsError> {
    let map = wire::files_from_json(files_json).map_err(|e| JsError::new(&e))?;
    Ok(literate_typeset::inject_package_files(spec, map) as u32)
}

/// Register a single raw binary/text file of a runtime Typst package without
/// base64 overhead (ideal for package WASM plugins like `cetz_core.wasm`).
#[wasm_bindgen(js_name = typesetAddPackageFile)]
pub fn typeset_add_package_file(spec: &str, rel_path: &str, data: &[u8]) -> u32 {
    literate_typeset::inject_package_file(spec, rel_path, data.to_vec());
    1
}

/// Whether a runtime Typst package is already registered in this module.
#[wasm_bindgen(js_name = typesetHasPackage)]
pub fn typeset_has_package(spec: &str) -> bool {
    literate_typeset::has_injected_package(spec)
}

/// Extract Nina's normalization metrics for one font blob as JSON. The
/// first face is measured at its default variable-font instance.
#[wasm_bindgen(js_name = typesetFontMetrics)]
pub fn typeset_font_metrics(data: &[u8]) -> Result<String, JsError> {
    literate_typeset::font_metrics_json(data).map_err(|e| JsError::new(&e))
}
