//! WASM bridge for a literate page: CRDT document authority + Mimas eval.
//!
//! The relationship mirrors `darkly-wasm`: the page is the authoritative
//! document (a Loro doc inside `Page`), the engine is a dumb compositor. Unlike
//! the engine bridge there is no GPU re-entrancy hazard here, `Page` is plain data, so
//! calls are direct methods on [`PageHandle`], not a deferred FIFO.
//!
//! Structured payloads cross as JSON strings (the frontend `JSON.parse`s):
//! strokes for replay into `darkly-wasm`, layers/texts for the sidebar, and
//! check results for overlays.

use std::collections::{HashMap, HashSet};
#[cfg(target_family = "wasm")]
use std::sync::atomic::{AtomicBool, Ordering};

use literate_page::{History, Ink, Page, PageText, Point, StrokeHandle};
use wasm_bindgen::prelude::*;

#[cfg(feature = "eval")]
mod live;

#[cfg(feature = "tape")]
mod tape;

mod streamtab;

#[cfg(feature = "eval")]
#[wasm_bindgen(js_name = shelfFields)]
pub fn shelf_fields(source: &str) -> String {
    literate_eval::shelf::shelf_fields(source)
}

pub use streamtab::{StreamCircuit, StreamTable, StreamTableLoader};

#[cfg(target_family = "wasm")]
extern "C" {
    fn __wasm_call_ctors();
}

#[cfg(target_family = "wasm")]
static CTORS_RAN: AtomicBool = AtomicBool::new(false);

// Without this a Rust panic surfaces only as `RuntimeError: unreachable`,
// with polars in the tree that hides the actual failure site.
#[wasm_bindgen(start)]
fn install_panic_hook() {
    #[cfg(target_family = "wasm")]
    if !CTORS_RAN.swap(true, Ordering::SeqCst) {
        unsafe {
            __wasm_call_ctors();
        }
    }
    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = console)]
        fn error(s: &str);
    }
    std::panic::set_hook(Box::new(|info| {
        error(&format!("rust panic: {info}"));
    }));
}

/// FNV-1a over a wire frame. The `chan_seen` dedup key. Byte-identical
/// frames carry identical ops, so collapsing them is always safe.
fn chan_frame_key(frame: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for &b in frame {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h
}

fn err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

/// A stroke's brush style as JS writes it: `{settings: {"<node>.<port>":
/// value}, clone: [x, y]}`, both optional. Absent or empty JSON is the
/// brush's own settings.
// r[impl ink.brush-settings]
#[derive(serde::Deserialize, Default)]
struct StyleJs {
    #[serde(default)]
    settings: std::collections::BTreeMap<String, f64>,
    #[serde(default)]
    clone: Option<[f64; 2]>,
    #[serde(default)]
    cmap: Option<ColorMapJs>,
    /// darkly's stroke seed, for random brush nodes and the colour jitter
    #[serde(default)]
    seed: Option<f64>,
    /// the colour jitter as `[hue°, saturation, value]`
    #[serde(default)]
    jitter: Option<[f64; 3]>,
    /// the comic panel the stroke paints inside, layer-local points
    #[serde(default)]
    panel: Option<Vec<[f64; 2]>>,
}

/// A gradient stroke's stops as JS writes them: `{stops: [[place, r, g,
/// b, a], ...], by, period, mirror, space}`, the shape `strokesJson`
/// gives back.
// r[impl ink.gradient-stroke]
#[derive(serde::Deserialize, serde::Serialize, Clone)]
struct ColorMapJs {
    stops: Vec<[f64; 5]>,
    #[serde(default = "ColorMapJs::distance")]
    by: String,
    #[serde(default = "ColorMapJs::period")]
    period: f64,
    #[serde(default)]
    mirror: bool,
    #[serde(default = "ColorMapJs::srgb")]
    space: String,
}

impl ColorMapJs {
    fn distance() -> String {
        "distance".into()
    }
    fn period() -> f64 {
        600.0
    }
    fn srgb() -> String {
        "srgb".into()
    }

    /// The page's form, `None` with no whole, finite stop.
    fn page(self) -> Option<literate_page::ColorMap> {
        let stops: Vec<(f64, [f32; 4])> = self
            .stops
            .iter()
            .filter(|s| s.iter().all(|v| v.is_finite()))
            .map(|s| (s[0], [s[1] as f32, s[2] as f32, s[3] as f32, s[4] as f32]))
            .collect();
        (!stops.is_empty()).then(|| literate_page::ColorMap {
            stops,
            by: self.by,
            period: if self.period.is_finite() && self.period > 0.0 { self.period } else { 600.0 },
            mirror: self.mirror,
            space: self.space,
        })
    }

    fn from_page(c: &literate_page::ColorMap) -> Self {
        Self {
            stops: c.stops.iter().map(|(p, [r, g, b, a])| [*p, *r as f64, *g as f64, *b as f64, *a as f64]).collect(),
            by: c.by.clone(),
            period: c.period,
            mirror: c.mirror,
            space: c.space.clone(),
        }
    }
}

impl StyleJs {
    fn style(self) -> literate_page::BrushStyle {
        literate_page::BrushStyle {
            settings: self.settings.into_iter().filter(|(_, v)| v.is_finite()).collect(),
            clone_source: self.clone.filter(|c| c.iter().all(|v| v.is_finite())),
            color_map: self.cmap.and_then(ColorMapJs::page),
            // r[impl ink.seed]
            seed: self.seed.filter(|s| s.is_finite() && *s >= 0.0 && *s <= u32::MAX as f64).map(|s| s as u32),
            jitter: self.jitter.filter(|j| j.iter().all(|v| v.is_finite()) && j.iter().any(|v| *v != 0.0)),
            panel: self.panel.filter(|c| c.len() >= 3 && c.iter().all(|p| p.iter().all(|v| v.is_finite()))),
        }
    }
}

fn parse_style(json: Option<String>) -> Result<literate_page::BrushStyle, JsError> {
    match json.as_deref().map(str::trim) {
        None | Some("") => Ok(literate_page::BrushStyle::default()),
        Some(s) => Ok(serde_json::from_str::<StyleJs>(s).map_err(err)?.style()),
    }
}

/// The keys `strokesJson` adds for a stroke's style, none when it has none.
fn style_into(out: &mut serde_json::Value, style: &literate_page::BrushStyle) {
    if !style.settings.is_empty() {
        out["settings"] = serde_json::Value::Object(
            style.settings.iter().map(|(k, v)| (k.clone(), serde_json::json!(v))).collect(),
        );
    }
    if let Some(c) = style.clone_source {
        out["clone"] = serde_json::json!(c);
    }
    if let Some(c) = &style.color_map {
        out["cmap"] = serde_json::json!(ColorMapJs::from_page(c));
    }
    if let Some(s) = style.seed {
        out["seed"] = serde_json::json!(s);
    }
    if let Some(j) = style.jitter {
        out["jitter"] = serde_json::json!(j);
    }
    if let Some(c) = &style.panel {
        out["panel"] = serde_json::json!(c);
    }
}

/// Wall clock for cap-lease checks, `until` fields lapse against it.
fn now_ms() -> i64 {
    js_sys::Date::now() as i64
}

/// The union of two encoded version vectors (empty = nothing).
/// The Loro peer id `device` authors under for nonce `n` (hex), as a
/// decimal string. Docs/crdt-trust.md.
#[wasm_bindgen(js_name = peerOf)]
pub fn peer_of(device: &str, n_hex: &str) -> Result<String, JsError> {
    let n = (0..n_hex.len())
        .step_by(2)
        .map(|i| {
            n_hex
                .get(i..i + 2)
                .and_then(|b| u8::from_str_radix(b, 16).ok())
        })
        .collect::<Option<Vec<u8>>>()
        .ok_or_else(|| JsError::new("nonce must be hex"))?;
    Ok(literate_page::peer_of(device, &n).to_string())
}

#[wasm_bindgen(js_name = vvMerge)]
pub fn vv_merge(a: &[u8], b: &[u8]) -> Result<Vec<u8>, JsError> {
    literate_page::Page::vv_merge(a, b).ok_or_else(|| JsError::new("bad version vector"))
}

/// The per-peer minimum of two version vectors: what a known version is
/// trimmed to (`known` meet the copy), so a trim never marks a local op
/// the host lacks as sent.
#[wasm_bindgen(js_name = vvMeet)]
pub fn vv_meet(a: &[u8], b: &[u8]) -> Result<Vec<u8>, JsError> {
    literate_page::Page::vv_meet(a, b).ok_or_else(|| JsError::new("bad version vector"))
}

/// The peers `want` is ahead of `have` on: JSON `[[peer, have, want], …]`,
/// peer as a decimal string, counters end-exclusive. `[]` when `have`
/// covers `want`. The session compares a doc's version with what the
/// keeper already served it, so ops that parked and were lost show up.
#[wasm_bindgen(js_name = vvMissing)]
pub fn vv_missing(have: &[u8], want: &[u8]) -> Result<String, JsError> {
    let rows = literate_page::Page::vv_missing(have, want).ok_or_else(|| JsError::new("bad version vector"))?;
    let rows: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|(p, a, b)| serde_json::json!([p.to_string(), a, b]))
        .collect();
    Ok(serde_json::Value::Array(rows).to_string())
}

/// The version an update blob brings its ops up to (per peer it touches).
#[wasm_bindgen(js_name = updateEndVv)]
pub fn update_end_vv(bytes: &[u8]) -> Result<Vec<u8>, JsError> {
    literate_page::Page::update_end_vv(bytes).ok_or_else(|| JsError::new("bad update"))
}

/// Encode per-frame input JSON strings (`string[]` as JSON) into a
/// compressed Vortex tape blob.
#[cfg(feature = "tape")]
#[wasm_bindgen(js_name = tapeEncode)]
pub fn tape_encode(frames_json: &str) -> Result<Vec<u8>, JsError> {
    let frames: Vec<String> = serde_json::from_str(frames_json).map_err(err)?;
    tape::encode(&frames).map_err(err)
}

/// Decode a tape blob back into per-frame input JSON strings (`string[]` as
/// JSON).
#[cfg(feature = "tape")]
#[wasm_bindgen(js_name = tapeDecode)]
pub fn tape_decode(bytes: &[u8]) -> Result<String, JsError> {
    let frames = tape::decode(bytes).map_err(err)?;
    serde_json::to_string(&frames).map_err(err)
}

// r[impl tape.keys]
/// Expand a tape card's `keys:` line (`right@5 up@2`) into per-frame
/// input JSON strings. The shape a recorded tape decodes to, `held`
/// plus the key edges between frames, so a hand-written tape plays
/// through the ordinary replay path. `dt` is the frame step. Returns
/// `{"frames": [json…], "n": frames_per_cycle}` or `{"error": "…"}`.
#[cfg(feature = "eval")]
#[wasm_bindgen(js_name = keysExpand)]
pub fn keys_expand(spec: &str, dt: f64) -> Result<String, JsError> {
    use serde_json::json;
    let (n, frames) = match literate_eval::pat::keys_frames(spec) {
        Ok(x) => x,
        Err(e) => return serde_json::to_string(&json!({ "error": e })).map_err(err),
    };
    let mut prev: Vec<String> = Vec::new();
    let out: Vec<String> = frames
        .into_iter()
        .map(|held| {
            let mut events = Vec::new();
            for k in &held {
                if !prev.contains(k) {
                    events.push(json!({"kind": "key_down", "key": k, "player": 0}));
                }
            }
            for k in &prev {
                if !held.contains(k) {
                    events.push(json!({"kind": "key_up", "key": k, "player": 0}));
                }
            }
            prev = held.clone();
            json!({
                "held": held, "mouseX": -1e4, "mouseY": -1e4, "mouseDown": false,
                "dt": dt, "events": events,
            })
            .to_string()
        })
        .collect();
    serde_json::to_string(&json!({ "frames": out, "n": n })).map_err(err)
}

/// Check a trophy claim (`web/src/trophies.ts`): the claim JSON and the
/// three blobs it names. The game's source, its env JSON, the encoded
/// input tape. Decodes the tape and hands everything to
/// [`literate_eval::trophy::verify`], the same check a native tool runs.
/// Returns `{"s":"ok"}` or `{"s":"bad","why":…}`.
#[cfg(all(feature = "tape", feature = "eval"))]
#[wasm_bindgen(js_name = trophyVerify)]
pub fn trophy_verify(
    claim_json: &str,
    code: &[u8],
    env: &[u8],
    tape: &[u8],
    max_frames: u32,
) -> String {
    let verdict = (|| {
        let claim = literate_eval::trophy::Claim::parse(claim_json)?;
        let frames = tape::decode(tape).map_err(|e| format!("the tape doesn't decode: {e}"))?;
        literate_eval::trophy::verify(&claim, code, env, tape, &frames, max_frames as usize)
    })();
    literate_eval::trophy::verdict_json(&verdict).to_string()
}

/// CSV text → parquet bytes for the page's ␣ *export parquet* command,
/// the same `from_csv` the `data()` path uses, so column dtypes match what a
/// `data` card's frame would infer. Full module only: `pl` pulls polars,
/// which the lite boot build stays free of.
#[cfg(feature = "pl")]
#[wasm_bindgen(js_name = parquetEncode)]
pub fn parquet_encode(csv: &str) -> Result<Vec<u8>, JsError> {
    let df = literate_eval::pl::from_csv(csv).map_err(err)?;
    literate_eval::pl::to_parquet_bytes(&df).map_err(err)
}

/// A store table's rows (newline-joined, no header) → one Parquet segment of
/// string columns, the same codec the thin's `table_append` seals with, so a
/// segment either body writes the other reads (📒/table-store).
#[cfg(feature = "pl")]
#[wasm_bindgen(js_name = tableRowsToParquet)]
pub fn table_rows_to_parquet(header: &str, rows: &str) -> Result<Vec<u8>, JsError> {
    let rows: Vec<String> = rows.split('\n').map(str::to_string).collect();
    literate_eval::pl::rows_to_parquet(header, &rows).map_err(err)
}

/// One Parquet segment → its rows joined with `sep`, newline-joined.
#[cfg(feature = "pl")]
#[wasm_bindgen(js_name = tableParquetToRows)]
pub fn table_parquet_to_rows(bytes: &[u8], sep: &str) -> Result<String, JsError> {
    let sep = sep.chars().next().unwrap_or(',');
    Ok(literate_eval::pl::parquet_to_rows(bytes, sep).map_err(err)?.join("\n"))
}

/// Flat reference for every std/game native the page environment installs,
/// signatures with real parameter names plus doc comments. What `pair docs`
/// hands an agent asking "what can this page call?".
#[cfg(feature = "eval")]
#[wasm_bindgen(js_name = apiDocs)]
pub fn api_docs() -> String {
    literate_eval::api_reference()
}

/// The interpreter's callable surface as one blake3 hash, moves iff any
/// native fn/method/constant/ADT signature moves. Pages stamp
/// `meta.mimas_spec` with it so a host upgrade that broke their builtins
/// reports *which* symbol moved, not "the page broke".
#[cfg(feature = "eval")]
#[wasm_bindgen(js_name = specId)]
pub fn spec_id() -> String {
    literate_eval::spec::spec_id()
}

/// A splice with its used pages cut to what `use` imports: their
/// definitions, the `let`s the page reaches, and code that waits for the
/// page's names. Their checks and examples are blanked, byte for byte,
/// so every line map still holds (`literate_eval::imports`, `use.defs`).
/// The web host's `compileSourceFor` calls it on every compile.
#[wasm_bindgen(js_name = sliceImports)]
pub fn slice_imports(source: &str) -> String {
    literate_page::splice::slice(source)
}

/// `{key → {sig, line}}` for every builtin `source` resolves. The
/// snapshot `meta.mimas_spec` stores. `Err` when the page doesn't solve.
#[cfg(feature = "eval")]
#[wasm_bindgen(js_name = usedSurface)]
pub fn used_surface(source: &str) -> Result<String, JsError> {
    literate_eval::spec::used_surface(source).map_err(err)
}

/// `[{key, was, now|null, line}]`. A stored used-surface diffed against
/// this build's surface. `now: null` = the builtin is gone entirely.
#[cfg(feature = "eval")]
#[wasm_bindgen(js_name = specDiff)]
pub fn spec_diff(used_json: &str) -> String {
    literate_eval::spec::spec_diff(used_json)
}

/// The source stamp this module compiled from: HEAD plus a hash of the
/// uncommitted state in the wasm-input trees (`build.rs`). The web bundle
/// stamps itself the same way; a mismatch means the pkg predates the
/// source — rebuild `npm run wasm:*` — rather than a missing export
/// surfacing as `X is not a function` mid-session. `unstamped` outside a
/// git checkout, and every check passes.
#[wasm_bindgen(js_name = buildStamp)]
pub fn build_stamp() -> String {
    option_env!("NINA_SRCSTAMP").unwrap_or("unstamped").to_string()
}

/// The feature set this module compiled with. The boot module
/// (pkg-lite, `--no-default-features`) is document ops only, and a
/// caller that needs one (`eval`, `tape`, `pl`, `typeset`, …) checks
/// here before dispatch instead of meeting the VM's unknown-op fault
/// mid-run. `page` is the floor every build carries.
#[wasm_bindgen(js_name = capabilities)]
pub fn capabilities() -> Vec<String> {
    #[allow(unused_mut)] // lite: every push below is feature-gated
    let mut caps = vec!["page"].into_iter().map(str::to_string).collect::<Vec<_>>();
    #[cfg(feature = "eval")]
    caps.extend(["eval", "gen"].into_iter().map(str::to_string));
    #[cfg(feature = "tape")]
    caps.push("tape".to_string());
    #[cfg(feature = "pl")]
    caps.push("pl".to_string());
    #[cfg(feature = "tensor")]
    caps.push("tensor".to_string());
    #[cfg(feature = "squish")]
    caps.push("squish".to_string());
    #[cfg(feature = "cad")]
    caps.push("cad".to_string());
    #[cfg(feature = "typeset")]
    caps.push("typeset".to_string());
    caps
}

#[wasm_bindgen(js_name = directiveImportTarget)]
pub fn directive_import_target(name: &str) -> String {
    let target = literate_page::splice::ImportTarget::new(name);
    serde_json::json!({ "stem": target.stem, "files": target.files, "page": target.page }).to_string()
}

/// `[name, …]`: the pages `src` includes (`use "name";` lines, a
/// `granting { … }` clause allowed, prose islands skipped). The web's
/// `includeNames` reads this; the parser is
/// `literate_page::directives`, which eval and the thin body read too.
// r[impl include.syntax]
#[wasm_bindgen(js_name = directiveIncludeNames)]
pub fn directive_include_names(src: &str, parent: Option<String>) -> Vec<String> {
    literate_page::directives::include_lines(src)
        .into_iter()
        .map(|i| match parent.as_deref() {
            Some(p) => literate_page::splice::child_name(p, &i.name),
            None => i.name,
        })
        .collect()
}

/// `src` minus its top-level `check` statements — the module form of a
/// page's program, for `use "page:<name>"` imports that should not carry
/// the page's own tests.
// r[impl lina.use.memex.module]
#[wasm_bindgen(js_name = directiveStripChecks)]
pub fn directive_strip_checks(src: &str) -> String {
    literate_page::checks::strip(src)
}

/// `[{name, alias, start, end, head, embed}]` as JSON: the include sites of
/// `src`, offsets in UTF-16 units (JavaScript string indices). `from`
/// (also UTF-16) is the length of the generated card block `src` starts
/// with. `head` is a `use` line (an import), `embed` an `embed` line.
// r[impl program.assembly.head]
#[wasm_bindgen(js_name = directiveIncludeSites)]
pub fn directive_include_sites(src: &str, from: usize) -> String {
    use literate_page::directives::{byte_index, include_sites, utf16_index};
    let sites: Vec<serde_json::Value> = include_sites(src, byte_index(src, from))
        .into_iter()
        .map(|s| {
            serde_json::json!({
                "name": s.name,
                "alias": s.alias,
                "start": utf16_index(src, s.start),
                "end": utf16_index(src, s.end),
                "head": s.head,
                "embed": s.embed,
            })
        })
        .collect();
    serde_json::Value::Array(sites).to_string()
}

/// Byte offsets of `text` as UTF-16 indices, in one pass. `offs` in any
/// order; the result keeps it.
fn utf16_of(text: &str, offs: &[usize]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..offs.len()).collect();
    order.sort_by_key(|&k| offs[k]);
    let mut out = vec![0; offs.len()];
    let mut unit = 0usize;
    let mut chars = text.char_indices().peekable();
    for k in order {
        let want = offs[k].min(text.len());
        while let Some(&(b, c)) = chars.peek() {
            if b >= want {
                break;
            }
            unit += c.len_utf16();
            chars.next();
        }
        out[k] = unit;
    }
    out
}

/// The splice every host shares (`literate_page::splice`), for the web's
/// `spliceIncludes`. `pages_json` maps each lowercase page name the walk
/// may reach to its text (or `null`: a page that does not resolve);
/// `deps_json` is a list of extra imports; `cuts` are the UTF-16 ends of
/// the code cards in `text`; `pre_len` (UTF-16) the generated card block.
/// Returns JSON `{src, includes: [{name, at, from, to, embed}],
/// segments: [{from, to, at}], ownAt, missing, errors}`, every offset a
/// UTF-16 index: `at` into `src`, a segment's `from`/`to` into `text`,
/// an include's `from`/`to` into that page's text.
// r[impl include.twin]
#[wasm_bindgen(js_name = directiveSplice)]
pub fn directive_splice(
    text: &str,
    pages_json: &str,
    deps_json: &str,
    selfname: &str,
    cuts: Vec<u32>,
    pre_len: usize,
) -> Result<String, JsError> {
    use literate_page::directives::byte_index;
    use literate_page::splice::{splice, SpliceInput};
    let pages: std::collections::HashMap<String, Option<String>> =
        serde_json::from_str(pages_json).map_err(|e| JsError::new(&format!("splice pages: {e}")))?;
    let deps: Vec<String> =
        serde_json::from_str(deps_json).map_err(|e| JsError::new(&format!("splice deps: {e}")))?;
    let cuts: Vec<usize> = cuts.iter().map(|&c| byte_index(text, c as usize)).collect();
    let sp = splice(
        SpliceInput {
            text,
            pre_len: byte_index(text, pre_len),
            selfname,
            deps: &deps,
            cuts: &cuts,
        },
        |n| pages.get(&n.to_lowercase()).cloned().flatten(),
    );
    let mut src_offs: Vec<usize> = sp.includes.iter().map(|r| r.at).collect();
    src_offs.extend(sp.segments.iter().map(|g| g.at));
    src_offs.push(sp.own_at);
    let src_u = utf16_of(&sp.src, &src_offs);
    let seg_offs: Vec<usize> = sp.segments.iter().flat_map(|g| [g.from, g.to]).collect();
    let seg_u = utf16_of(text, &seg_offs);
    let n = sp.includes.len();
    let includes: Vec<serde_json::Value> = sp
        .includes
        .iter()
        .enumerate()
        .map(|(k, r)| {
            let page = pages.get(&r.name.to_lowercase()).cloned().flatten().unwrap_or_default();
            let ft = utf16_of(&page, &[r.from, r.to]);
            serde_json::json!({ "name": r.name, "at": src_u[k], "from": ft[0], "to": ft[1], "embed": r.embed })
        })
        .collect();
    let segments: Vec<serde_json::Value> = sp
        .segments
        .iter()
        .enumerate()
        .map(|(k, _)| serde_json::json!({ "from": seg_u[2 * k], "to": seg_u[2 * k + 1], "at": src_u[n + k] }))
        .collect();
    Ok(serde_json::json!({
        "src": sp.src,
        "includes": includes,
        "segments": segments,
        "ownAt": src_u[src_u.len() - 1],
        "missing": sp.missing,
        "errors": sp.errors,
    })
    .to_string())
}

fn paper_json(p: &literate_page::papersize::Paper) -> serde_json::Value {
    let mut o = serde_json::json!({
        "size": p.size,
        "wMm": p.w_mm,
        "hMm": p.h_mm,
        "landscape": p.landscape,
        "flip": p.flip,
        "flipTop": p.flip_top,
    });
    if let Some((w, h)) = p.px {
        o["px"] = serde_json::json!([w, h]);
    }
    if let Some(l) = &p.label {
        o["label"] = serde_json::json!(l);
    }
    o
}

fn paper_from_json(json: &str) -> literate_page::papersize::Paper {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let px = v["px"].as_array().and_then(|a| Some((a.first()?.as_f64()? as u32, a.get(1)?.as_f64()? as u32)));
    literate_page::papersize::Paper {
        size: v["size"].as_str().unwrap_or("a4").to_string(),
        w_mm: v["wMm"].as_f64().unwrap_or(210.0),
        h_mm: v["hMm"].as_f64().unwrap_or(297.0),
        landscape: v["landscape"].as_bool().unwrap_or(false),
        flip: v["flip"].as_bool().unwrap_or(false),
        flip_top: v["flipTop"].as_bool().unwrap_or(false),
        px,
        label: v["label"].as_str().map(str::to_string),
    }
}

/// The `paper` marker parsed (`literate_page::papersize`), as the web's
/// `Paper` JSON: `{size, wMm, hMm, landscape, flip, flipTop, px?, label?}`.
// r[impl page.directives]
#[wasm_bindgen(js_name = directivePaper)]
pub fn directive_paper(text: &str) -> String {
    paper_json(&literate_page::papersize::parse_paper(text)).to_string()
}

/// Why `text` is not a paper marker, or `undefined` when it is one.
#[wasm_bindgen(js_name = directivePaperProblem)]
pub fn directive_paper_problem(text: &str) -> Option<String> {
    literate_page::papersize::paper_problem(text)
}

/// The canonical marker for a `Paper` JSON (the web's `paperText`).
#[wasm_bindgen(js_name = directivePaperText)]
pub fn directive_paper_text(paper_json: &str) -> String {
    literate_page::papersize::paper_text(&paper_from_json(paper_json))
}

/// `[w, h]`: a `Paper` JSON's sheet in page units (the web's `paperUnits`).
#[wasm_bindgen(js_name = directivePaperUnits)]
pub fn directive_paper_units(paper_json: &str) -> Vec<u32> {
    let (w, h) = literate_page::papersize::paper_units(&paper_from_json(paper_json));
    vec![w, h]
}

fn widget_field_json(f: &literate_page::widgets::WidgetField) -> serde_json::Value {
    let mut o = serde_json::json!({
        "name": f.name, "kind": f.kind, "value": f.value, "options": f.options, "line": f.line,
    });
    if f.required {
        o["required"] = serde_json::json!(true);
    }
    for (k, v) in [("min", f.min), ("max", f.max), ("step", f.step)] {
        if let Some(v) = v {
            o[k] = serde_json::json!(v);
        }
    }
    o
}

/// A widget card's spec as the web's `WidgetSpec` JSON, or `null`
/// (`literate_page::widgets::widget_spec`).
// r[impl page.directives]
#[wasm_bindgen(js_name = directiveWidgetSpec)]
pub fn directive_widget_spec(text: &str) -> String {
    match literate_page::widgets::widget_spec(text) {
        None => "null".into(),
        Some(s) => serde_json::json!({
            "name": s.name,
            "kind": s.kind,
            "field": s.field.as_ref().map(widget_field_json),
            "fields": s.fields.iter().map(widget_field_json).collect::<Vec<_>>(),
            "target": s.target,
        })
        .to_string(),
    }
}

/// The `let`s a page's widget cards compile to. `cards_json` is
/// `[{kind, text}]` in card order.
#[wasm_bindgen(js_name = directiveWidgetLets)]
pub fn directive_widget_lets(cards_json: &str, own: &str) -> String {
    let cards: Vec<serde_json::Value> = serde_json::from_str(cards_json).unwrap_or_default();
    literate_page::widgets::widget_lets(
        cards.iter().map(|c| (c["kind"].as_str().unwrap_or(""), c["text"].as_str().unwrap_or(""))),
        own,
    )
}

/// `[{start, end, name, label?}]` as JSON: every `[[link]]` in `text`
/// (`literate_page::directives::page_links`), offsets in UTF-16 units.
// r[impl page.directives]
#[wasm_bindgen(js_name = directivePageLinks)]
pub fn directive_page_links(text: &str) -> String {
    use literate_page::directives::{page_links, utf16_index};
    let links: Vec<serde_json::Value> = page_links(text)
        .into_iter()
        .map(|l| {
            let mut o = serde_json::json!({
                "start": utf16_index(text, l.start),
                "end": utf16_index(text, l.end),
                "name": l.name,
            });
            if let Some(lb) = l.label {
                o["label"] = serde_json::json!(lb);
            }
            o
        })
        .collect();
    serde_json::Value::Array(links).to_string()
}

/// The BLAKE3 hex of `text`. The same digest `host::hash` gives Mimas
/// code and the blob store keys content by. Pair/agent callers use it
/// to fingerprint sources without opening a page.
#[wasm_bindgen(js_name = hashText)]
pub fn hash_text(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

/// `[{name, addr, token, start, end}]`. The content address of every
/// top-level `fn` in `source` (scoped hash, or `G:i` inside a dependency
/// cycle), with spans as *char* offsets to match `sourceMap`'s contract.
/// `includes_json` is `{page-name: source}`. The map `use "…"` names
/// resolve against; gathering it breadth-first is the host's job
/// (`fnlinks.ts` does the walk).
#[cfg(feature = "eval")]
#[wasm_bindgen(js_name = fnLinks)]
pub fn fn_links(source: &str, includes_json: &str) -> Result<String, JsError> {
    let includes: HashMap<String, String> = serde_json::from_str(includes_json).unwrap_or_default();
    let globals = hash::Globals::for_page(source, |n| includes.get(&n.to_lowercase()).cloned());
    let chars = |byte: usize| source[..byte.min(source.len())].chars().count();
    let out: Vec<_> = globals
        .own_items()
        .iter()
        .enumerate()
        .map(|(i, item)| {
            serde_json::json!({
                "name": item.name,
                "addr": globals.address(i),
                "token": item.hash(),
                "start": chars(item.start),
                "end": chars(item.end),
            })
        })
        .collect();
    serde_json::to_string(&out).map_err(err)
}

/// `{hash, source}`. The page's fns linked into ONE self-contained
/// module (own names preserved, its `use` graph frozen at today's
/// addresses) and the module's content hash. `use "page@hash"` resolves
/// to exactly this source. The pin is a fetch, not a re-link.
/// `includes_json` is the same `{page-name: source}` map `fnLinks`
/// takes; a pinned `page@H` include in the dep's source resolves from
/// the module store the host folds into the map.
#[cfg(feature = "eval")]
#[wasm_bindgen(js_name = pinPage)]
pub fn pin_page(source: &str, includes_json: &str) -> Result<String, JsError> {
    let includes: HashMap<String, String> = serde_json::from_str(includes_json).unwrap_or_default();
    let globals = hash::Globals::for_page(source, |n| includes.get(&n.to_lowercase()).cloned());
    // The in-memory `blobs-scoped/`, every decl in the page's closure,
    // own and included, keyed by blob key so `@dep:` edges fetch.
    let mut blobs = HashMap::new();
    for i in 0..globals.items().len() {
        blobs.insert(
            hash::Globals::blob_key(globals.address(i)).to_string(),
            globals.blob_text(i),
        );
    }
    let entries: Vec<(String, String)> = globals
        .own_items()
        .iter()
        .enumerate()
        .map(|(i, it)| (it.name.clone(), globals.address(i).to_string()))
        .collect();
    let pairs: Vec<(&str, &str)> = entries
        .iter()
        .map(|(n, a)| (n.as_str(), a.as_str()))
        .collect();
    let linked = hash::link::link_named(&pairs, |k| blobs.get(k).cloned()).map_err(err)?;
    let module_hash = blake3::hash(linked.source.as_bytes()).to_hex().to_string();
    serde_json::to_string(&serde_json::json!({
        "hash": module_hash,
        "source": linked.source,
    }))
    .map_err(err)
}

fn cap_json(c: &literate_page::caps::Cap) -> serde_json::Value {
    serde_json::json!({
        "id": c.id,
        "right": c.right,
        "target": c.target,
        "holder": c.holder,
        "state": c.state.as_str(),
        "until": c.until,
        "uses": c.uses,
        "burned": c.burned,
        "rev": c.rev,
        "iss": c.iss,
        "sig": c.sig,
    })
}

/// `// msg cap:cN — …` → `"cN"`, else `null` — which cap a reply used.
#[wasm_bindgen(js_name = capsMsgCapId)]
pub fn caps_msg_cap_id(text: &str) -> Option<String> {
    literate_page::caps::msg_cap_id(text)
}

/// The per-instance typesetter slot. `typeset` builds carry Typst; the
/// lite boot module (no `typeset`) makes it `()`. Prose prims then emit
/// the markup passthrough (`kind: "prose"`, the `PROBE` shape) and the
/// JS side bakes through the eval worker's full module instead.
#[cfg(feature = "typeset")]
type TypesetSlot = std::cell::RefCell<Option<literate_typeset::Typesetter>>;
#[cfg(all(any(feature = "eval", feature = "typeset"), not(feature = "typeset")))]
type TypesetSlot = ();

/// Run `f` on the slot's Typesetter with no RefCell borrow held across
/// it: under wasm's panic=abort a trapped render (an OOM on a big bake,
/// a Typst panic) never drops the `RefMut`, so every later typeset then
/// fails "already mutably borrowed". A bake that breaks once would
/// break forever. A trap leaves the slot `None` instead, and the next
/// call builds a fresh Typesetter. Self-healing.
#[cfg(feature = "typeset")]
fn with_typesetter<R>(
    slot: &TypesetSlot,
    f: impl FnOnce(&mut literate_typeset::Typesetter) -> R,
) -> R {
    let mut ts = slot
        .borrow_mut()
        .take()
        .unwrap_or_else(literate_typeset::Typesetter::new);
    let r = f(&mut ts);
    *slot.borrow_mut() = Some(ts);
    r
}

/// A live fuzz slot's campaign. Single-node `Game` tapes or
/// multi-node `TapeEv` schedules (`spec.nodes >= 2`), same step/dump/
/// absorb surface either way.
#[cfg(feature = "eval")]
enum Fz {
    Game(literate_eval::fuzz::GameFuzzer),
    Sim(literate_eval::simfuzz::SimFuzzer),
}

#[wasm_bindgen]
pub struct PageHandle {
    page: Page,
    /// In-flight strokes: id → handle until `end_stroke` drops it.
    open: HashMap<String, StrokeHandle>,
    /// Lazily-created Typst renderer for `prose` prims; RefCell because
    /// `live_draws` takes `&self`. wasm is single-threaded.
    #[cfg(any(feature = "eval", feature = "typeset"))]
    typesetter: TypesetSlot,
    /// Snapshot-undo stack (same `History` the native host uses).
    history: History,
    /// Gesture kind of the last mutation, consecutive `type`/`move`
    /// gestures on the same card coalesce into one undo step, like the
    /// native host. The kind string carries the card id (`type:<id>`), so
    /// moving between cards breaks the run rather than merging two
    /// unrelated bursts into one undo step.
    last_gesture: Option<String>,
    /// Open `batchBegin` calls: while above 0, mutations join the one
    /// undo step the outer `batchBegin` opened (a handler's ops).
    batch_depth: u32,
    /// Running interactive programs keyed by slot (see `gameStart`/
    /// `gameFrame`). Slot 0 is the slot-less API's session; the host's
    /// tiled display multiplexes several slots over one LittleJS canvas.
    #[cfg(feature = "eval")]
    games: HashMap<u32, literate_eval::game::Game>,
    /// Running `use world` programs keyed by world-card id (see
    /// `worldStart`/`worldFrame`). A world card is a document entity,
    /// not a display slot, one room, one program.
    #[cfg(feature = "eval")]
    worlds: HashMap<String, literate_eval::world::World>,
    /// Replay checkpoints: id → (slot, snap). A snap belongs to the slot's
    /// *current* program — `gameStartAt`/`gameStopAt` clear the slot's ring
    /// so a stale id can never write another program's `BodyId`s into it.
    #[cfg(feature = "eval")]
    snaps: HashMap<u32, (u32, literate_eval::game::GameSnap)>,
    #[cfg(feature = "eval")]
    next_snap: u32,
    /// Wire frames already fed into each game's embedded docs, keyed
    /// `(slot, channel)`, content hashes, not positions: a CRDT merge
    /// can land remote list elements anywhere in `chan:<name>`, so a
    /// tail index would skip frames that sort early. `import_batch`
    /// makes refeeding idempotent; the set only saves the decode.
    chan_seen: HashMap<(u32, String), HashSet<u64>>,
    /// Rollback controllers keyed by slot, `gameRbEnable` starts one
    /// around the slot's `Game` (the session itself stays in `games`),
    /// `gameRbFrame` steps it, `gameRbConfirm` feeds remote frames.
    #[cfg(feature = "eval")]
    rbs: HashMap<u32, literate_eval::rollback::Rollback>,
    /// Live fuzz campaigns keyed by slot, `fuzzStart` plants a
    /// `Fuzzer`, `fuzzStep` burns a slice of evals, `fuzzDump`/
    /// `fuzzResume`/`fuzzAbsorb` carry the campaign across a worker
    /// recycle and sync per-lane worker corpora.
    #[cfg(feature = "eval")]
    fzs: HashMap<u32, Fz>,
    /// The tape scrubber's replay session. `(Source, tape_json,
    /// scrubber)` keyed on the exact bytes, so an edit or a different
    /// run rebuilds the session while any scrub on the same tape
    /// resumes the drive or hits the scrubber's shot cache.
    #[cfg(feature = "eval")]
    scrub: Option<(String, String, literate_eval::sim::Scrubber)>,
    /// Last sweep chunk's compiled program — `(source hash, parts)`.
    /// A hunt's chunks all carry the same source; compile once, keep
    /// the parts for `sweep_prebuilt`.
    #[cfg(feature = "eval")]
    sweep_parts: Option<(u64, std::rc::Rc<literate_eval::game::Parts>)>,
}

// The page is its own filesystem: a card whose first line is a name is
// a file, and its payload lines carry the bytes, `blob:<hash>`
// (`putBlob`) or `<mime> <b64>` inline. `page_files` returns the subset
// `markup` actually quotes (`plugin("seed.wasm")` ⇒ `seed.wasm`), so a
// page holding large blobs only pays a copy for the ones a typeset
// asks for. A computed path that isn't quoted literally resolves
// nothing. The render then fails closed, same as a missing card.
thread_local! {
    /// Pointer blobs the host handed in (docs/warc.md D9): bytes a page
    /// names by `blob:<hash>` but doesn't hold — they live out of the doc,
    /// in the browser's blob store. Content-addressed, so one map serves
    /// every page; capped, oldest-first.
    static INJECTED: std::cell::RefCell<(std::collections::VecDeque<String>, HashMap<String, Vec<u8>>, usize)> =
        std::cell::RefCell::new(Default::default());
}
const INJECTED_CAP: usize = 64 << 20;

/// Warm the eval runtime's content-addressed computation cache.
/// `entries` is `[ [key, artifactJson], … ]`; bad entries are ignored.
#[cfg(feature = "eval")]
#[wasm_bindgen(js_name = cacheSeed)]
pub fn cache_seed(entries: &str) {
    literate_eval::cache::seed_json(entries);
}

/// Clear the runtime cache for a verification pass. Not part of Nina's
/// own module surface; the host controls it.
#[cfg(feature = "eval")]
#[wasm_bindgen(js_name = cacheReset)]
pub fn cache_reset() {
    literate_eval::cache::reset();
}

/// Hand the module a pointer blob's bytes so Typst file lookups
/// (`page_files`) resolve it, `blob()` stays the doc's own map, which
/// export uses to tell what lives outside. Ignored unless the bytes hash
/// to `hash`.
#[wasm_bindgen(js_name = injectBlob)]
pub fn inject_blob(hash: &str, bytes: &[u8]) {
    let hash = hash.strip_prefix("blob:").unwrap_or(hash);
    if blake3::hash(bytes).to_hex().as_str() != hash {
        return;
    }
    INJECTED.with(|c| {
        let (order, map, size) = &mut *c.borrow_mut();
        if map.contains_key(hash) {
            return;
        }
        *size += bytes.len();
        order.push_back(hash.to_string());
        map.insert(hash.to_string(), bytes.to_vec());
        while *size > INJECTED_CAP && order.len() > 1 {
            if let Some(old) = order.pop_front() {
                if let Some(b) = map.remove(&old) {
                    *size -= b.len();
                }
            }
        }
    });
}

fn injected_blob(token: &str) -> Option<Vec<u8>> {
    let hash = token.strip_prefix("blob:").unwrap_or(token);
    INJECTED.with(|c| c.borrow().1.get(hash).cloned())
}

fn page_files(page: &Page, markup: &str) -> HashMap<String, Vec<u8>> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let mut files = HashMap::new();
    for card in page.cards() {
        let mut lines = card.text.lines();
        let Some(name) = lines.next().map(str::trim) else {
            continue;
        };
        if name.is_empty() || !markup.contains(&format!("\"{name}\"")) {
            continue;
        }
        'payload: for line in lines {
            for word in line.split_whitespace() {
                if word.starts_with("blob:") {
                    if let Some(b) = page.blob(word).or_else(|| injected_blob(word)) {
                        files.insert(name.to_string(), b);
                        break 'payload;
                    }
                }
            }
            // inline `<mime> <b64>` payloads (the `image` card idiom)
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() == 3 {
                if let Ok(b) = STANDARD.decode(parts[2]) {
                    files.insert(name.to_string(), b);
                    break 'payload;
                }
            }
        }
    }
    files
}

/// A typeset result as the `typesetMarkup` JSON wire shape. Shared by
/// the page-filesystem and explicit-map entry points, and by the
/// standalone typeset module (`literate_typeset::wire`).
#[cfg(feature = "typeset")]
fn typeset_json(out: Result<Option<literate_typeset::Render>, String>) -> String {
    literate_typeset::wire::raster_json(out)
}

/// A vector typeset result as the `typesetSvg` JSON wire shape (document
/// pt; a host's page unit *is* a pt). See `typeset_json`.
#[cfg(feature = "typeset")]
fn svg_typeset_json(out: Result<Option<literate_typeset::SvgRender>, String>) -> String {
    literate_typeset::wire::svg_json(out)
}

#[wasm_bindgen]
impl PageHandle {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Result<PageHandle, JsError> {
        Ok(PageHandle {
            page: Page::new().map_err(err)?,
            open: HashMap::new(),
            #[cfg(any(feature = "eval", feature = "typeset"))]
            typesetter: TypesetSlot::default(),
            history: History::new(),
            last_gesture: None,
            batch_depth: 0,
            #[cfg(feature = "eval")]
            games: HashMap::new(),
            #[cfg(feature = "eval")]
            worlds: HashMap::new(),
            #[cfg(feature = "eval")]
            #[cfg(feature = "eval")]
            snaps: HashMap::new(),
            #[cfg(feature = "eval")]
            next_snap: 0,
            chan_seen: HashMap::new(),
            #[cfg(feature = "eval")]
            rbs: HashMap::new(),
            #[cfg(feature = "eval")]
            fzs: HashMap::new(),
            #[cfg(feature = "eval")]
            scrub: None,
            #[cfg(feature = "eval")]
            sweep_parts: None,
        })
    }

    /// No ops at all (not even `meta.kind`): a room visitor's copy of a
    /// host page, so anything it holds beyond the host is a real edit.
    /// Persist only after the first sync, `load` rejects kind-less.
    #[wasm_bindgen(js_name = bare)]
    pub fn bare() -> PageHandle {
        PageHandle {
            page: Page::bare(),
            open: HashMap::new(),
            #[cfg(any(feature = "eval", feature = "typeset"))]
            typesetter: TypesetSlot::default(),
            history: History::new(),
            last_gesture: None,
            batch_depth: 0,
            #[cfg(feature = "eval")]
            games: HashMap::new(),
            #[cfg(feature = "eval")]
            worlds: HashMap::new(),
            #[cfg(feature = "eval")]
            #[cfg(feature = "eval")]
            snaps: HashMap::new(),
            #[cfg(feature = "eval")]
            next_snap: 0,
            chan_seen: HashMap::new(),
            #[cfg(feature = "eval")]
            rbs: HashMap::new(),
            #[cfg(feature = "eval")]
            fzs: HashMap::new(),
            #[cfg(feature = "eval")]
            scrub: None,
            #[cfg(feature = "eval")]
            sweep_parts: None,
        }
    }

    /// A bare page, `meta.kind` only. The multiplayer join side:
    /// everything (layers, cards, source) arrives over the wire, and a
    /// local template would duplicate on merge.
    #[wasm_bindgen(js_name = empty)]
    pub fn empty() -> Result<PageHandle, JsError> {
        Ok(PageHandle {
            page: Page::empty().map_err(err)?,
            open: HashMap::new(),
            #[cfg(any(feature = "eval", feature = "typeset"))]
            typesetter: TypesetSlot::default(),
            history: History::new(),
            last_gesture: None,
            batch_depth: 0,
            #[cfg(feature = "eval")]
            games: HashMap::new(),
            #[cfg(feature = "eval")]
            worlds: HashMap::new(),
            #[cfg(feature = "eval")]
            #[cfg(feature = "eval")]
            snaps: HashMap::new(),
            #[cfg(feature = "eval")]
            next_snap: 0,
            chan_seen: HashMap::new(),
            #[cfg(feature = "eval")]
            rbs: HashMap::new(),
            #[cfg(feature = "eval")]
            fzs: HashMap::new(),
            #[cfg(feature = "eval")]
            scrub: None,
            #[cfg(feature = "eval")]
            sweep_parts: None,
        })
    }

    /// Load a saved page document (the bytes `save` produced).
    #[wasm_bindgen(js_name = load)]
    pub fn load(bytes: &[u8]) -> Result<PageHandle, JsError> {
        Ok(PageHandle {
            page: Page::load(bytes).map_err(err)?,
            open: HashMap::new(),
            #[cfg(any(feature = "eval", feature = "typeset"))]
            typesetter: TypesetSlot::default(),
            history: History::new(),
            last_gesture: None,
            batch_depth: 0,
            #[cfg(feature = "eval")]
            games: HashMap::new(),
            #[cfg(feature = "eval")]
            worlds: HashMap::new(),
            #[cfg(feature = "eval")]
            #[cfg(feature = "eval")]
            snaps: HashMap::new(),
            #[cfg(feature = "eval")]
            next_snap: 0,
            chan_seen: HashMap::new(),
            #[cfg(feature = "eval")]
            rbs: HashMap::new(),
            #[cfg(feature = "eval")]
            fzs: HashMap::new(),
            #[cfg(feature = "eval")]
            scrub: None,
            #[cfg(feature = "eval")]
            sweep_parts: None,
        })
    }

    /// Snapshot the page before a mutating gesture. Called inside every
    /// mutating method; `type`/`move` runs coalesce so a typing burst or
    /// a card drag is one undo step (native `Host::checkpoint` semantics).
    fn gesture(&mut self, kind: impl Into<String>) {
        // inside a batch every mutation is part of the step it opened
        if self.batch_depth > 0 {
            return;
        }
        let kind = kind.into();
        let coalesce = (kind.starts_with("type:") || kind.starts_with("move:") || kind.starts_with("restyle:"))
            && self.last_gesture.as_deref() == Some(kind.as_str());
        if !coalesce {
            self.history.checkpoint(&mut self.page);
        }
        self.last_gesture = Some(kind);
    }

    /// Open a batch: one undo step for every mutation until the matching
    /// `batchEnd`, and one commit at its end, so peers import the batch
    /// as one change. Nested calls join the outer batch. A handler's
    /// `page::` ops apply inside one (r[impl page.mod.batch]).
    #[wasm_bindgen(js_name = batchBegin)]
    pub fn batch_begin(&mut self) {
        if self.batch_depth == 0 {
            self.history.checkpoint(&mut self.page);
        }
        self.batch_depth += 1;
    }

    /// Close a batch opened by `batchBegin`; the outermost close commits.
    #[wasm_bindgen(js_name = batchEnd)]
    pub fn batch_end(&mut self) {
        if self.batch_depth == 0 {
            return;
        }
        self.batch_depth -= 1;
        if self.batch_depth == 0 {
            self.page.commit();
            self.last_gesture = None;
        }
    }

    // ----- undo -----

    /// Restore the checkpoint before the last gesture. Also drops any
    /// in-flight stroke, a two-finger tap mid-draw undoes that draw.
    /// Returns `false` when the stack is empty.
    pub fn undo(&mut self) -> Result<bool, JsError> {
        self.open.clear();
        self.last_gesture = None;
        self.history.undo(&mut self.page).map_err(err)
    }

    /// Forget every undo and redo step: called once a new page has its
    /// name and blank source, so undo cannot reach the template under it.
    #[wasm_bindgen(js_name = sealHistory)]
    pub fn seal_history(&mut self) {
        self.open.clear();
        self.last_gesture = None;
        self.history.seal(&mut self.page);
    }

    pub fn redo(&mut self) -> Result<bool, JsError> {
        self.open.clear();
        self.last_gesture = None;
        self.history.redo(&mut self.page).map_err(err)
    }

    #[wasm_bindgen(js_name = undoLen)]
    pub fn undo_len(&self) -> usize {
        self.history.undo_len()
    }

    #[wasm_bindgen(js_name = redoLen)]
    pub fn redo_len(&self) -> usize {
        self.history.redo_len()
    }

    /// Break the coalescing run: the next `move:`/`type:` gesture
    /// checkpoints instead of folding into the last one. Drag tools
    /// call this at pointer-down so each pointer gesture is its own
    /// undo step rather than merging into the previous drag's.
    #[wasm_bindgen(js_name = breakGesture)]
    pub fn break_gesture(&mut self) {
        self.last_gesture = None;
    }

    /// Autosave base: a snapshot that resets the persist baseline.
    #[wasm_bindgen(js_name = persistFull)]
    pub fn persist_full(&mut self) -> Vec<u8> {
        self.page.persist_full()
    }

    /// Autosave delta: ops since the last persist, one update frame.
    /// `undefined` when only a full persist is correct.
    #[wasm_bindgen(js_name = persistDelta)]
    pub fn persist_delta(&mut self) -> Option<Vec<u8>> {
        self.page.persist_delta()
    }

    /// Serialize the whole document, persist to IndexedDB/OPFS, or ship to
    /// a peer.
    pub fn save(&mut self) -> Vec<u8> {
        self.page.save()
    }

    /// Replace this page wholesale with checkpoint bytes (e.g. an
    /// auto-checkpoint restore). A swap step goes onto the undo stack
    /// first, so a restore can itself be undone.
    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), JsError> {
        self.open.clear();
        self.last_gesture = None;
        let was = self.page.save();
        self.page.restore(bytes).map_err(err)?;
        self.history.push_swap(was, bytes.to_vec());
        Ok(())
    }

    /// Merge a remote page document into this one (CRDT merge). The merge
    /// goes on the undo stack as a transition, undo appends the inverse
    /// ops (revert to pre-merge heads), so a patchset merge or file
    /// import can be undone without discarding anyone else's edits.
    pub fn merge(&mut self, bytes: &[u8]) -> Result<(), JsError> {
        self.open.clear();
        self.last_gesture = None;
        let pre = self.page.oplog_vv();
        self.page
            .merge(&mut Page::load(bytes).map_err(err)?)
            .map_err(err)?;
        self.history.push_transition(&mut self.page, &pre);
        Ok(())
    }

    /// CRDT frontier hash, cheap change token for "did the doc move".
    #[wasm_bindgen(js_name = headsKey)]
    pub fn heads_key(&mut self) -> String {
        self.page.heads_key()
    }

    // ----- peer-to-peer wire sync -----
    //
    // The incremental cousins of `merge`/`bytes`: a live session ships
    // version vectors up front, then small updates on every edit. Bytes
    // are opaque to JS, encode/decode lives behind the bindings so a
    // malformed frame from the network returns an error, never a trap.

    /// This doc's version vector, encoded. "I have everything up to
    /// here". `null`/`empty` means "I have nothing, send it all".
    #[wasm_bindgen(js_name = vvBytes)]
    pub fn vv_bytes(&mut self) -> Vec<u8> {
        self.page.vv_bytes()
    }

    /// All ops the peer at `vv` is missing; `vv` empty → whole history.
    /// Small after the handshake, this is the steady-state frame.
    #[wasm_bindgen(js_name = exportSince)]
    pub fn export_since(&mut self, vv: &[u8]) -> Result<Vec<u8>, JsError> {
        let from = match vv.is_empty() {
            true => None,
            false => Some(Page::vv_from_bytes(vv).ok_or_else(|| err("bad version vector"))?),
        };
        self.page.export_since(from).map_err(err)
    }

    /// Ops the peer at `vv` is missing, under the peers in `own` only
    /// (JSON array of decimal strings), a non-admin's push.
    #[wasm_bindgen(js_name = exportOwnSince)]
    pub fn export_own_since(&mut self, vv: &[u8], own: &str) -> Result<Vec<u8>, JsError> {
        let own: Vec<String> = serde_json::from_str(own).map_err(|e| err(e.to_string()))?;
        let own = own
            .iter()
            .map(|p| {
                p.parse::<u64>()
                    .map_err(|_| err("peer must be a u64 decimal"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.page.export_own_since(vv, &own).map_err(err)
    }

    /// Import a peer's update frame — live sync from another tab, a
    /// peer, or the library. Not an undo step: undo reverts only this
    /// user's own work, never a collaborator's. An in-flight stroke and
    /// a typing run survive the import (their handles stay valid), so a
    /// sync tick mid-draw no longer cuts the stroke short. Explicit
    /// merges that should be undoable go through `merge`.
    #[wasm_bindgen(js_name = importUpdate)]
    pub fn import_update(&mut self, bytes: &[u8]) -> Result<(), JsError> {
        self.page.import_update(bytes).map_err(err)?;
        self.history.after_import(&mut self.page);
        Ok(())
    }

    /// `importUpdate`, answering the ranges Loro parked: JSON
    /// `[[peer, start, end], …]`, peer as a decimal string, end exclusive.
    /// A parked range waits on ops of that peer this doc lacks
    /// (spec `sync.fork.detect`); `[]` when everything applied.
    #[wasm_bindgen(js_name = importUpdatePending)]
    pub fn import_update_pending(&mut self, bytes: &[u8]) -> Result<String, JsError> {
        let st = self.page.import_update_status(bytes).map_err(err)?;
        self.history.after_import(&mut self.page);
        let rows: Vec<serde_json::Value> = st
            .pending
            .map(|p| {
                p.iter()
                    .map(|(peer, (s, e))| serde_json::json!([peer.to_string(), s, e]))
                    .collect()
            })
            .unwrap_or_default();
        Ok(serde_json::Value::Array(rows).to_string())
    }

    /// The current state with (almost) no history, for new room
    /// visitors and published snapshots, so deleted or reverted content
    /// doesn't travel.
    #[wasm_bindgen(js_name = exportStateOnly)]
    pub fn export_state_only(&mut self) -> Result<Vec<u8>, JsError> {
        self.page.export_state_only().map_err(err)
    }

    /// The page's recorded history as timed update chunks,
    /// `[[dtMs, updateBytes], …]` oldest→newest. Commits more than
    /// `burst_gap_ms` apart start a new blob. The retroactive creation
    /// tape: commit timestamps supply the pacing the old live recorder
    /// had to poll for.
    #[wasm_bindgen(js_name = tapeChunks)]
    pub fn tape_chunks(&mut self, burst_gap_ms: f64) -> Result<js_sys::Array, JsError> {
        let out = js_sys::Array::new();
        for (dt, bytes) in self.page.tape_chunks(burst_gap_ms as i64).map_err(err)? {
            let pair = js_sys::Array::new();
            pair.push(&JsValue::from_f64(dt as f64));
            pair.push(&js_sys::Uint8Array::from(bytes.as_slice()));
            out.push(&pair);
        }
        Ok(out)
    }

    /// Timed chunks of just the ops past `vv` — `[[dtMs, updateBytes], …]`.
    /// Chunk 0 is the state at `vv` (the shallow base a bare page builds
    /// from); the rest are the new commits burst-grouped like
    /// `tapeChunks`. The fork tape a share carries, commit timestamps
    /// supply the pacing a live recorder used to poll for.
    #[wasm_bindgen(js_name = tapeChunksSince)]
    pub fn tape_chunks_since(
        &mut self,
        vv: &[u8],
        burst_gap_ms: f64,
    ) -> Result<js_sys::Array, JsError> {
        let out = js_sys::Array::new();
        for (dt, bytes) in self
            .page
            .tape_chunks_since(vv, burst_gap_ms as i64)
            .map_err(err)?
        {
            let pair = js_sys::Array::new();
            pair.push(&JsValue::from_f64(dt as f64));
            pair.push(&js_sys::Uint8Array::from(bytes.as_slice()));
            out.push(&pair);
        }
        Ok(out)
    }

    /// Delete this page's history (keep only its current state). The undo
    /// stack goes too, it holds the old history.
    #[wasm_bindgen(js_name = trimHistory)]
    pub fn trim_history(&mut self) -> Result<(), JsError> {
        self.page.trim_history().map_err(err)?;
        self.open.clear();
        self.last_gesture = None;
        self.history = History::new();
        Ok(())
    }

    /// Rewind the doc to version `vv` by appending inverse ops (history
    /// is kept, so the revert syncs like any edit). The room host's
    /// kick: everything a presenter did inside the broadcast delay
    /// window is undone before viewers ever receive it.
    #[wasm_bindgen(js_name = revertToVv)]
    pub fn revert_to_vv(&mut self, vv: &[u8]) -> Result<(), JsError> {
        self.open.clear();
        self.last_gesture = None;
        let pre = self.page.oplog_vv();
        self.page.revert_to_vv(vv).map_err(err)?;
        self.history.push_transition(&mut self.page, &pre);
        Ok(())
    }

    /// `revertToVv` without an undo step, for a host that refuses ops
    /// it just imported (a hostile ledger write, a kicked presenter's
    /// tail). An undo step there would let one undo replay the refused
    /// ops under the host's own peer id.
    #[wasm_bindgen(js_name = rollbackToVv)]
    pub fn rollback_to_vv(&mut self, vv: &[u8]) -> Result<(), JsError> {
        self.page.revert_to_vv(vv).map_err(err)?;
        self.history.after_import(&mut self.page);
        Ok(())
    }

    /// A copy of this doc whose history *ends* at `vv`. `Page::fork_to_vv`.
    /// Share review replays a sharer's `export_since(vv)` delta onto it to
    /// reconstruct their replica: unlike `revertToVv`, the forked doc has
    /// never seen post-`vv` ops, so ops it already merged (yours or theirs)
    /// can't dedupe out of the replay.
    #[wasm_bindgen(js_name = forkToVv)]
    pub fn fork_to_vv(&self, vv: &[u8]) -> Result<PageHandle, JsError> {
        Ok(PageHandle {
            page: self.page.fork_to_vv(vv).map_err(err)?,
            open: HashMap::new(),
            #[cfg(any(feature = "eval", feature = "typeset"))]
            typesetter: TypesetSlot::default(),
            history: History::new(),
            last_gesture: None,
            batch_depth: 0,
            #[cfg(feature = "eval")]
            games: HashMap::new(),
            #[cfg(feature = "eval")]
            worlds: HashMap::new(),
            #[cfg(feature = "eval")]
            #[cfg(feature = "eval")]
            snaps: HashMap::new(),
            #[cfg(feature = "eval")]
            next_snap: 0,
            chan_seen: HashMap::new(),
            #[cfg(feature = "eval")]
            rbs: HashMap::new(),
            #[cfg(feature = "eval")]
            fzs: HashMap::new(),
            #[cfg(feature = "eval")]
            scrub: None,
            #[cfg(feature = "eval")]
            sweep_parts: None,
        })
    }

    /// Any op the peer at `vv` lacks? The cheap "anything to send" gate.
    #[wasm_bindgen(js_name = hasOpsBeyond)]
    pub fn has_ops_beyond(&mut self, vv: &[u8]) -> bool {
        self.page.has_ops_beyond(vv)
    }

    /// The peers an update blob carries ops for, without importing it:
    /// JSON `[[peer, start, end], …]`, peer as a decimal string (u64 does
    /// not survive a JS number), end exclusive.
    #[wasm_bindgen(js_name = blobPeers)]
    pub fn blob_peers(bytes: &[u8]) -> Result<String, JsError> {
        let peers = Page::blob_peers(bytes).map_err(err)?;
        let rows: Vec<serde_json::Value> = peers
            .into_iter()
            .map(|(p, a, b)| serde_json::json!([p.to_string(), a, b]))
            .collect();
        Ok(serde_json::Value::Array(rows).to_string())
    }

    /// This replica's peer id as a decimal string (u64 doesn't survive
    /// a JS number), the author stamp on ops it writes.
    #[wasm_bindgen(js_name = peerId)]
    pub fn peer_id(&self) -> String {
        self.page.peer_id().to_string()
    }

    /// Pin the peer id ops are authored under, the app passes one
    /// persisted per-device id so authorship (and undo attribution)
    /// survives reloads instead of re-randomizing on every load.
    #[wasm_bindgen(js_name = setPeerId)]
    pub fn set_peer_id(&mut self, id: &str) -> Result<(), JsError> {
        let id: u64 = id
            .parse()
            .map_err(|_| JsError::new("peer id must be a u64 decimal"))?;
        self.page.set_peer_id(id).map_err(err)
    }

    /// How far this doc has seen each peer: JSON `{peer: counter}`.
    #[wasm_bindgen(js_name = vvJson)]
    pub fn vv_json(&mut self) -> String {
        let map: serde_json::Map<String, serde_json::Value> = self
            .page
            .vv_counters()
            .into_iter()
            .map(|(p, c)| (p.to_string(), serde_json::json!(c)))
            .collect();
        serde_json::Value::Object(map).to_string()
    }

    /// Debug dump of the ops this doc holds beyond `vv`.
    #[wasm_bindgen(js_name = debugOpsSince)]
    pub fn debug_ops_since(&mut self, vv: &[u8]) -> String {
        self.page.debug_ops_since(vv)
    }

    // ----- `chan` embedded-CRDT wire -----
    //
    // Opaque transport for channel frames (see `literate_eval::chan`):
    // the page's `chan:<name>` list carries `export(updates)` bytes it
    // can't interpret — a program's only door out of its VM. These two
    // bindings let JS glue ship frames outside the page too (a relay, a
    // second tab's doc), in addition to the per-frame pump `gameFrame`
    // already runs.

    /// Feed a wire frame received from outside into `name`'s list,
    /// open games import it on the next frame pump.
    #[wasm_bindgen(js_name = chanPush)]
    pub fn chan_push(&mut self, name: &str, frame: &[u8]) -> Result<(), JsError> {
        self.page.chan_push(name, frame).map_err(err)
    }

    /// Every `chan:*` wire list's name, without the prefix, the frame
    /// bridge enumerates these on both the synced doc and the game
    /// host's private page.
    #[wasm_bindgen(js_name = chanNames)]
    pub fn chan_names_js(&mut self) -> js_sys::Array {
        let out = js_sys::Array::new();
        for name in self.page.chan_names() {
            out.push(&JsValue::from_str(&name));
        }
        out
    }

    /// Every wire frame in `name`'s list, as `Uint8Array[]`, ship them
    /// to a peer however you like; the far side's `import_batch` dedups.
    #[wasm_bindgen(js_name = chanFrames)]
    pub fn chan_frames_js(&mut self, name: &str) -> js_sys::Array {
        let out = js_sys::Array::new();
        for frame in self.page.chan_frames(name) {
            out.push(&js_sys::Uint8Array::from(frame.as_slice()));
        }
        out
    }

    /// Fold `name`'s wire list into a checkpoint frame covering the
    /// given `frames`, the compacting half of the chan pump. Every
    /// frame is imported into the channel's inner doc first (idempotent
    /// merge), then a full `Snapshot` export comes back; the caller
    /// (`chanCompact` on the synced doc) may drop what it replaces.
    /// `undefined` when no running game has the channel open, nothing
    /// authoritative to checkpoint from.
    #[wasm_bindgen(js_name = chanCompactFrame)]
    pub fn chan_compact_frame(
        &mut self,
        name: &str,
        frames: js_sys::Array,
    ) -> Result<Option<js_sys::Uint8Array>, JsError> {
        let frames: Vec<Vec<u8>> = frames
            .iter()
            .map(|v| js_sys::Uint8Array::new(&v).to_vec())
            .collect();
        #[cfg(feature = "eval")]
        for g in self.games.values_mut() {
            if g.chan_names().iter().any(|n| n == name) {
                return Ok(g
                    .chan_compact(name, frames)
                    .map(|b| js_sys::Uint8Array::from(b.as_slice())));
            }
        }
        #[cfg(not(feature = "eval"))]
        let _ = (name, frames);
        Ok(None)
    }

    /// Swap `name`'s whole wire list for one checkpoint frame,
    /// `Page::chan_compact`; concurrent pushes merge around the delete.
    /// Also drops the dropped frames' `chan_seen` marks: list deletes
    /// merge element-wise, so a folded frame can never re-present (a
    /// stale peer's copy is the same element, already deleted), without
    /// this the dedup set still grows one hash per frame forever.
    #[wasm_bindgen(js_name = chanCompact)]
    pub fn chan_compact(&mut self, name: &str, snap: &[u8]) -> Result<(), JsError> {
        self.page.chan_compact(name, snap).map_err(err)?;
        // Keep marks for what survived, the checkpoint element too: a
        // node whose inner doc never imported the folded prefix still
        // needs it delivered (it's not in `chan_seen`, so it will be).
        let keep: HashSet<u64> = self
            .page
            .chan_frames(name)
            .iter()
            .map(|f| chan_frame_key(f))
            .collect();
        self.chan_seen.retain(|(_, n), seen| {
            if n.as_str() == name {
                seen.retain(|h| keep.contains(h));
            }
            !seen.is_empty()
        });
        Ok(())
    }

    // ----- media blobs -----

    /// Store media bytes in the page (once per distinct content) and
    /// return the `blob:<hash>` token a payload line carries, audio,
    /// images, tapes. One CRDT `Binary` value, not base64 text.
    #[wasm_bindgen(js_name = putBlob)]
    pub fn put_blob(&mut self, bytes: &[u8]) -> Result<String, JsError> {
        self.page.put_blob(bytes).map_err(err)
    }

    /// The bytes behind a `blob:<hash>` token, if this page holds them.
    pub fn blob(&self, token: &str) -> Option<Vec<u8>> {
        self.page.blob(token)
    }

    /// Delete media no card (or other doc string) names any more,
    /// returns how many blobs went. `deleteCard` and `trimHistory`
    /// already prune; this is for removals that bypass them.
    #[wasm_bindgen(js_name = pruneBlobs)]
    pub fn prune_blobs(&mut self) -> Result<usize, JsError> {
        self.gesture("edit");
        self.page.prune_blobs().map_err(err)
    }

    /// Keep the WARC record-head block for a fetched blob (`hash` or
    /// `blob:<hash>`), status, headers, target URI, fetch date. The
    /// receipt a fetch otherwise throws away; `exportWarc` joins it
    /// back to the bytes.
    #[wasm_bindgen(js_name = putFetchRecord)]
    pub fn put_fetch_record(&mut self, hash: &str, headers: &str) -> Result<(), JsError> {
        self.page.put_fetch_record(hash, headers).map_err(err)
    }

    /// The stored WARC record head for a blob hash, if the page holds one.
    #[wasm_bindgen(js_name = fetchRecord)]
    pub fn fetch_record(&self, hash: &str) -> Option<String> {
        self.page.fetch_record(hash)
    }

    /// Every receipt as one gzip'd WARC stream, a `warcinfo` member
    /// first, then one member per live blob's record.
    #[wasm_bindgen(js_name = exportWarc)]
    pub fn export_warc(&mut self) -> Vec<u8> {
        self.page.export_warc()
    }

    // ----- document metadata -----

    pub fn name(&self) -> Result<String, JsError> {
        self.page.name().map_err(err)
    }

    #[wasm_bindgen(js_name = setName)]
    pub fn set_name(&mut self, name: &str) -> Result<(), JsError> {
        self.page.set_name(name).map_err(err)
    }

    /// Generic `meta` string slot, JSON values keyed by name
    /// (`mimas_spec`, …). Syncs with the doc like every meta key.
    #[wasm_bindgen(js_name = metaGet)]
    pub fn meta_get(&self, key: &str) -> Result<Option<String>, JsError> {
        self.page.meta_get(key).map_err(err)
    }

    #[wasm_bindgen(js_name = metaSet)]
    pub fn meta_set(&mut self, key: &str, value: &str) -> Result<(), JsError> {
        self.page.meta_set(key, value).map_err(err)
    }

    /// Several meta keys changed as one undo step: `{"set": {key: value},
    /// "delete": [key]}`. A comic panel cut drops one panel and adds two.
    // r[impl comic.panels.undo]
    #[wasm_bindgen(js_name = metaEdit)]
    pub fn meta_edit(&mut self, json: &str) -> Result<(), JsError> {
        #[derive(serde::Deserialize)]
        struct Edit {
            #[serde(default)]
            set: std::collections::BTreeMap<String, String>,
            #[serde(default)]
            delete: Vec<String>,
        }
        let e: Edit = serde_json::from_str(json).map_err(|e| JsError::new(&e.to_string()))?;
        self.gesture("meta");
        for k in &e.delete {
            self.page.meta_delete(k).map_err(err)?;
        }
        for (k, v) in &e.set {
            self.page.meta_set(k, v).map_err(err)?;
        }
        Ok(())
    }

    /// Drop a meta key (a comic panel a cut replaced). No-op when absent.
    #[wasm_bindgen(js_name = metaDelete)]
    pub fn meta_delete(&mut self, key: &str) -> Result<(), JsError> {
        self.page.meta_delete(key).map_err(err)
    }

    #[wasm_bindgen(js_name = metaKeys)]
    pub fn meta_keys(&self) -> js_sys::Array {
        let out = js_sys::Array::new();
        for k in self.page.meta_keys() {
            out.push(&k.into());
        }
        out
    }

    // ----- camera / canvas -----

    /// `[pan_x, pan_y, zoom]`
    pub fn view(&self) -> Vec<f64> {
        let (x, y, z) = self.page.view();
        vec![x, y, z]
    }

    #[wasm_bindgen(js_name = setView)]
    pub fn set_view(&mut self, pan_x: f64, pan_y: f64, zoom: f64) -> Result<(), JsError> {
        self.page.set_view(pan_x, pan_y, zoom).map_err(err)
    }

    /// `[origin_x, origin_y, width, height]`, the compositor window in the
    /// unbounded plane.
    #[wasm_bindgen(js_name = canvasRect)]
    pub fn canvas_rect(&self) -> Vec<f64> {
        let (ox, oy, w, h) = self.page.canvas_rect();
        vec![ox, oy, w as f64, h as f64]
    }

    #[wasm_bindgen(js_name = setCanvasRect)]
    pub fn set_canvas_rect(&mut self, ox: f64, oy: f64, w: u32, h: u32) -> Result<(), JsError> {
        self.page.set_canvas_rect(ox, oy, w, h).map_err(err)
    }

    // ----- source text (the Mimas program) -----

    pub fn source(&self) -> Result<String, JsError> {
        self.page.source().map_err(err)
    }

    /// Splice `text` into the source at `index`, deleting `del` chars,
    /// the shape a CodeMirror/CRDT binding drives on each edit.
    #[wasm_bindgen(js_name = spliceSource)]
    pub fn splice_source(&mut self, index: usize, del: usize, text: &str) -> Result<(), JsError> {
        self.gesture("type:src");
        self.page.splice_source(index, del, text).map_err(err)
    }

    #[wasm_bindgen(js_name = replaceSource)]
    pub fn replace_source(&mut self, text: &str) -> Result<(), JsError> {
        self.gesture("type:src");
        self.page.replace_source(text).map_err(err)
    }

    #[wasm_bindgen(js_name = sourceLen)]
    pub fn source_len(&self) -> Result<usize, JsError> {
        self.page.source_len().map_err(err)
    }

    /// `[{id, start, len}]`, where each code card's text sits in
    /// `source()`'s concat, for mapping a `DebugSession` position back to
    /// its card. NOTE: `start`/`len` are *char* offsets, while
    /// `DebugSession.currentPos()` is a *byte* offset into the compiled
    /// source (`compiledSource()`), convert through the text itself
    /// (they coincide for ASCII sources with no bare `where` headers).
    #[wasm_bindgen(js_name = sourceMap)]
    pub fn source_map(&self) -> Result<String, JsError> {
        let map: Vec<_> = self
            .page
            .source_map()
            .iter()
            .map(|(id, start, len)| serde_json::json!({"id": id, "start": start, "len": len}))
            .collect();
        serde_json::to_string(&map).map_err(err)
    }

    // ----- cards -----

    /// Every card as JSON: `[{id, x, y, w, h, kind, text}]` in spatial
    /// reading order. Code cards concatenate into `source()`; prose cards
    /// typeset in place.
    #[wasm_bindgen(js_name = cardsJson)]
    pub fn cards_json(&self) -> Result<String, JsError> {
        let cards: Vec<serde_json::Value> = self
            .page
            .cards()
            .into_iter()
            .map(|c| {
                serde_json::json!({
                    "id": c.id, "x": c.x, "y": c.y, "w": c.w, "h": c.h,
                    "kind": c.kind, "text": c.text, "rot": c.rot,
                    "m": c.m.map(|m| m.to_vec()),
                    "crop": c.crop.map(|c| c.to_vec()), "hidden": c.hidden,
                    "opacity": c.opacity,
                    "internal": c.internal,
                    "script": c.script, "props": c.props,
                })
            })
            .collect();
        serde_json::to_string(&cards).map_err(err)
    }

    #[wasm_bindgen(js_name = addCard)]
    pub fn add_card(
        &mut self,
        x: f64,
        y: f64,
        w: f64,
        kind: &str,
        text: &str,
    ) -> Result<String, JsError> {
        self.gesture("edit");
        self.page.add_card(x, y, w, kind, text).map_err(err)
    }

    /// Thin's `insert_once` on a browser replica: add a card under a
    /// durable per-page idempotency key, or answer the card that key
    /// already made. The receipt lives in the page's `insert-receipts`
    /// map and the card id derives from the key, so a replay after a
    /// lost acknowledgement, a reload, an edit or a deletion, and a
    /// concurrent insert on another replica all name one card. Returns
    /// `{"id": …, "created": bool}` as JSON. The Android capture outbox
    /// delivers through this.
    // r[impl durable.key.receiver]
    #[wasm_bindgen(js_name = addCardOnce)]
    pub fn add_card_once(
        &mut self,
        key: &str,
        x: f64,
        y: f64,
        w: f64,
        kind: &str,
        text: &str,
    ) -> Result<String, JsError> {
        if key.is_empty() || key.len() > 200 {
            return Err(JsError::new("idempotency key must be a nonempty string of at most 200 bytes"));
        }
        self.gesture("edit");
        let (id, created) = self.page.add_card_idempotent(key, x, y, w, kind, text).map_err(err)?;
        Ok(serde_json::json!({"id": id, "created": created}).to_string())
    }

    /// The card an `addCardOnce` key made, if any.
    #[wasm_bindgen(js_name = cardForInsertKey)]
    pub fn card_for_insert_key(&self, key: &str) -> Option<String> {
        self.page.card_for_insert_key(key)
    }

    /// Splice `text` into one card's content, deleting `del` chars at
    /// `index`, offsets are local to the card, not the concat source.
    #[wasm_bindgen(js_name = spliceCard)]
    pub fn splice_card(
        &mut self,
        id: &str,
        index: usize,
        del: usize,
        text: &str,
    ) -> Result<(), JsError> {
        self.gesture(format!("type:{id}"));
        self.page.splice_card(id, index, del, text).map_err(err)
    }

    /// Commit pending ops stamped `ms` (Unix ms) instead of now. Stamps
    /// never go below the newest change the doc already holds, so dated
    /// history is built on a `bare()` handle and imported.
    #[wasm_bindgen(js_name = commitAt)]
    pub fn commit_at(&mut self, ms: f64) {
        self.page.commit_at(ms as i64);
    }

    /// Which change wrote each part of a card's text, for the age view:
    /// `{newest, oldest, pending, runs: [{s, e, ts, peer, ctr, pending}]}`.
    /// `s`/`e` are UTF-16 offsets into the card text, `ts` is Unix ms or
    /// null when the doc has no time for it, `peer` is a decimal string
    /// (a u64 doesn't fit a JS number). Read-only, cached per version.
    // r[impl app.view.age.runs]
    #[wasm_bindgen(js_name = cardAges)]
    pub fn card_ages(&self, id: &str) -> Result<String, JsError> {
        let a = self.page.text_ages(id).map_err(err)?;
        let runs: Vec<serde_json::Value> = a
            .runs
            .iter()
            .map(|r| {
                serde_json::json!({
                    "s": r.start, "e": r.end, "ts": r.ts,
                    "peer": r.peer.to_string(), "ctr": r.ctr, "pending": r.pending,
                })
            })
            .collect();
        serde_json::to_string(&serde_json::json!({
            "newest": a.newest, "oldest": a.oldest, "pending": a.pending, "runs": runs,
        }))
        .map_err(err)
    }

    /// What the page's content collections dropped on read: a JSON
    /// `[{list, key, reason}]`. Readers degrade (a malformed entry costs
    /// itself, not the list); this is how the loss is told. Call it on
    /// load and after merges — a non-empty report names the entries.
    #[wasm_bindgen(js_name = admit)]
    pub fn admit(&self) -> String {
        let notes: Vec<serde_json::Value> = self
            .page
            .admit()
            .into_iter()
            .map(|n| {
                serde_json::json!({"list": n.list, "key": n.key, "reason": n.reason})
            })
            .collect();
        serde_json::to_string(&notes).unwrap_or_else(|_| "[]".to_string())
    }

    #[wasm_bindgen(js_name = setCardRect)]
    pub fn set_card_rect(
        &mut self,
        id: &str,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    ) -> Result<(), JsError> {
        self.gesture(format!("move:{id}"));
        self.page.set_card_rect(id, x, y, w, h).map_err(err)
    }

    // r[impl page.flow.undo]
    /// Several card rects in one write, opening no gesture of its own: a
    /// reflow is the consequence of an edit (typing grew a card, a drop
    /// landed on another), so its moves join that edit's undo step. One
    /// undo puts back the edit and every card the reflow moved, and a
    /// typing burst stays one step however many reflows it caused.
    /// `rects` is flat, `[x, y, w, h]` per id.
    #[wasm_bindgen(js_name = setCardRects)]
    pub fn set_card_rects(&mut self, ids: Vec<String>, rects: Vec<f64>) -> Result<(), JsError> {
        if rects.len() != ids.len() * 4 {
            return Err(JsError::new("setCardRects wants 4 numbers per id"));
        }
        if ids.is_empty() {
            return Ok(());
        }
        for (i, id) in ids.iter().enumerate() {
            let r = &rects[i * 4..i * 4 + 4];
            self.page.set_card_rect(id, r[0], r[1], r[2], r[3]).map_err(err)?;
        }
        Ok(())
    }

    /// Card display rotation, degrees about the card's center.
    #[wasm_bindgen(js_name = setCardRot)]
    pub fn set_card_rot(&mut self, id: &str, deg: f64) -> Result<(), JsError> {
        self.gesture(format!("move:{id}"));
        self.page.set_card_rot(id, deg).map_err(err)
    }

    /// A card's place in `source()`, write `ord` directly for a
    /// deliberate reorder (drags never touch it).
    #[wasm_bindgen(js_name = setCardOrd)]
    pub fn set_card_ord(&mut self, id: &str, ord: f64) -> Result<(), JsError> {
        self.gesture(format!("move:{id}"));
        self.page.set_card_ord(id, ord).map_err(err)
    }

    /// Stamp every card's `ord` from its current y, the "program order
    /// = visual order" gesture.
    #[wasm_bindgen(js_name = resetCardOrder)]
    pub fn reset_card_order(&mut self) -> Result<(), JsError> {
        self.gesture("move:*");
        self.page.reset_card_order().map_err(err)
    }

    /// Card display transform, `[a,b,c,d]` CSS order about the center,
    /// the skew path's write (rotation alone keeps using `setCardRot`).
    #[wasm_bindgen(js_name = setCardXf)]
    pub fn set_card_xf(&mut self, id: &str, m: Vec<f64>) -> Result<(), JsError> {
        self.gesture(format!("move:{id}"));
        let m: [f64; 4] = m
            .try_into()
            .map_err(|_| JsError::new("setCardXf wants [a,b,c,d]"))?;
        self.page.set_card_xf(id, m).map_err(err)
    }

    #[wasm_bindgen(js_name = setCardKind)]
    pub fn set_card_kind(&mut self, id: &str, kind: &str) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.set_card_kind(id, kind).map_err(err)
    }

    /// Panel eyeball, hidden cards stay in the doc (still eval);
    /// they just don't paint.
    #[wasm_bindgen(js_name = setCardHidden)]
    pub fn set_card_hidden(&mut self, id: &str, hidden: bool) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.set_card_hidden(id, hidden).map_err(err)
    }

    /// How strongly a card paints, 0..1. A slider drag is one undo step.
    // r[impl ink.reference.fade]
    #[wasm_bindgen(js_name = setCardOpacity)]
    pub fn set_card_opacity(&mut self, id: &str, opacity: f64) -> Result<(), JsError> {
        self.gesture(format!("move:opacity:card:{id}"));
        self.page.set_card_opacity(id, opacity).map_err(err)
    }

    /// Set a card's own script (HC2); `""` removes it.
    // r[impl page.card.script]
    #[wasm_bindgen(js_name = setCardScript)]
    pub fn set_card_script(&mut self, id: &str, script: &str) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.set_card_script(id, script).map_err(err)
    }

    /// Set one of a card's properties; `null` removes it.
    // r[impl page.card.props]
    #[wasm_bindgen(js_name = setCardProp)]
    pub fn set_card_prop(&mut self, id: &str, key: &str, value: Option<String>) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.set_card_prop(id, key, value.as_deref()).map_err(err)
    }

    /// Internal: left out of exports, still synced to every reader.
    #[wasm_bindgen(js_name = setCardInternal)]
    pub fn set_card_internal(&mut self, id: &str, internal: bool) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.set_card_internal(id, internal).map_err(err)
    }

    /// A raster card's source crop, `[cx0, cy0, cx1, cy1]` fractions of
    /// the source image, null restores the whole frame. The transform
    /// tool's crop write; only `image`/`plate` renderers read it.
    #[wasm_bindgen(js_name = setCardCrop)]
    pub fn set_card_crop(&mut self, id: &str, crop: Option<Vec<f64>>) -> Result<(), JsError> {
        self.gesture(format!("move:{id}"));
        let crop = crop
            .map(|c| {
                <[f64; 4]>::try_from(c.as_slice())
                    .map_err(|_| JsError::new("setCardCrop wants [x0,y0,x1,y1]"))
            })
            .transpose()?;
        self.page.set_card_crop(id, crop).map_err(err)
    }

    #[wasm_bindgen(js_name = deleteCard)]
    pub fn delete_card(&mut self, id: &str) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.delete_card(id).map_err(err)
    }

    /// Typeset Typst `markup` wrapped at `w` page units →
    /// `{data, px_w, px_h, links}` (base64 RGBA at 4 px/unit) for a DOM
    /// `<img>` or a darkly `image` spec. `links` is the markup's
    /// `#link()`s as `[{dest, x, y, w, h}]` in bitmap px, the same space
    /// as `px_w`/`px_h`, so a host scales them with the image and can
    /// overlay real hit regions. `ink` is the default text fill (hex),
    /// the theme's display ink, so baked prose stays legible in both
    /// themes. Errors return `{error}`.
    #[cfg(feature = "typeset")]
    #[wasm_bindgen(js_name = typesetMarkup)]
    pub fn typeset_markup(
        &self,
        markup: &str,
        w: f64,
        ink: Option<String>,
        ppp: Option<f64>,
        view_y0: Option<f64>,
        view_y1: Option<f64>,
    ) -> Result<String, JsError> {
        // px per page unit, the overlay rescales the bake by zoom·dpr,
        // so the caller asks for the resolution the camera needs. The
        // typesetter clamps the scale (see `render`), so report the
        // *effective* ppp: callers must divide pixel dims by this, not
        // by their request, or the bake reads smaller than intended.
        let ppp = ppp.unwrap_or(literate_typeset::PIXELS_PER_UNIT as f64);
        let ppp_eff = (ppp as f32).clamp(1.0, 8.0);
        let ink = ink.unwrap_or_else(|| "#1b1b1b".to_string());
        let files = page_files(&self.page, markup);
        let files = Some(&files);
        let out = with_typesetter(&self.typesetter, |ts| match (view_y0, view_y1) {
            (Some(y0), Some(y1)) => ts.render_slice(markup, w, ppp_eff, &ink, files, (y0, y1)),
            _ => ts.render_with(markup, w, ppp_eff, &ink, files),
        });
        Ok(typeset_json(out))
    }

    /// `typesetMarkup` with an explicit file map instead of the page's
    /// own cards, the eval worker's scratch page calls this with the
    /// `{name: base64}` map `filesForMarkup` produced on the document's
    /// handle, so a `#plugin`/`#read`/`#image` bake gets exactly the
    /// bytes the page decided to share and nothing else.
    ///
    /// `view_y0`/`view_y1` (document pt) rasterize only that vertical
    /// window, a card too tall to bake whole at the requested `ppp`
    /// slices to the visible region. The pixmap covers just the window;
    /// `y0`/`doc_h` in the JSON tell the host where it lands.
    #[cfg(feature = "typeset")]
    #[wasm_bindgen(js_name = typesetWithFiles)]
    pub fn typeset_with_files(
        &self,
        markup: &str,
        w: f64,
        ink: Option<String>,
        ppp: Option<f64>,
        files_json: &str,
        view_y0: Option<f64>,
        view_y1: Option<f64>,
    ) -> Result<String, JsError> {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        let ppp = ppp.unwrap_or(literate_typeset::PIXELS_PER_UNIT as f64);
        let ppp_eff = (ppp as f32).clamp(1.0, 8.0);
        let ink = ink.unwrap_or_else(|| "#1b1b1b".to_string());
        let names: HashMap<String, String> = serde_json::from_str(files_json).map_err(err)?;
        let files: HashMap<String, Vec<u8>> = names
            .iter()
            .filter_map(|(k, v)| STANDARD.decode(v).ok().map(|b| (k.clone(), b)))
            .collect();
        let files = Some(&files);
        let out = with_typesetter(&self.typesetter, |ts| match (view_y0, view_y1) {
            (Some(y0), Some(y1)) => ts.render_slice(markup, w, ppp_eff, &ink, files, (y0, y1)),
            _ => ts.render_with(markup, w, ppp_eff, &ink, files),
        });
        Ok(typeset_json(out))
    }

    /// `typesetMarkup` as a vector bake: SVG, keyed by (markup, width,
    /// ink) alone, no `ppp`, no view window. The overlay scales it with
    /// the view affine, so zoom never re-typesets.
    #[cfg(feature = "typeset")]
    #[wasm_bindgen(js_name = typesetSvg)]
    pub fn typeset_svg(
        &self,
        markup: &str,
        w: f64,
        ink: Option<String>,
    ) -> Result<String, JsError> {
        let ink = ink.unwrap_or_else(|| "#1b1b1b".to_string());
        let files = page_files(&self.page, markup);
        let out = with_typesetter(&self.typesetter, |ts| {
            ts.render_svg(markup, w, &ink, Some(&files))
        });
        Ok(svg_typeset_json(out))
    }

    /// `typesetSvg` with an explicit file map, see `typesetWithFiles`.
    #[cfg(feature = "typeset")]
    #[wasm_bindgen(js_name = typesetSvgWithFiles)]
    pub fn typeset_svg_with_files(
        &self,
        markup: &str,
        w: f64,
        ink: Option<String>,
        files_json: &str,
    ) -> Result<String, JsError> {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        let ink = ink.unwrap_or_else(|| "#1b1b1b".to_string());
        let names: HashMap<String, String> = serde_json::from_str(files_json).map_err(err)?;
        let files: HashMap<String, Vec<u8>> = names
            .iter()
            .filter_map(|(k, v)| STANDARD.decode(v).ok().map(|b| (k.clone(), b)))
            .collect();
        let out = with_typesetter(&self.typesetter, |ts| {
            ts.render_svg(markup, w, &ink, Some(&files))
        });
        Ok(svg_typeset_json(out))
    }

    /// The page-owned files `markup` could reference (`plugin("seed.wasm")`
    /// ⇒ `seed.wasm`), as JSON `{name: base64}`, feed to the eval
    /// worker's `typesetWithFiles` so off-thread bakes see the page's
    /// filesystem without the worker holding the document.
    #[wasm_bindgen(js_name = filesForMarkup)]
    pub fn files_for_markup(&self, markup: &str) -> String {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        let files = page_files(&self.page, markup);
        let map: serde_json::Map<String, serde_json::Value> = files
            .iter()
            .map(|(k, v)| (k.clone(), serde_json::Value::String(STANDARD.encode(v))))
            .collect();
        serde_json::Value::Object(map).to_string()
    }

    // ----- ink strokes -----

    /// Begin a stroke on `layer` (a layer id from `layersJson`). Returns the
    /// stroke id; feed it `push_point`s, then `end_stroke`. `style` is the
    /// brush settings and clone source as JSON (see `StyleJs`), left out
    /// for the brush's own settings.
    #[wasm_bindgen(js_name = beginStroke)]
    #[allow(clippy::too_many_arguments)]
    pub fn begin_stroke(
        &mut self,
        layer: &str,
        r: f32,
        g: f32,
        b: f32,
        a: f32,
        size: f32,
        brush: &str,
        erase: bool,
        style: Option<String>,
        join: Option<bool>,
    ) -> Result<String, JsError> {
        let ink = Ink {
            color: [r, g, b, a],
            brush: brush.to_string(),
            size,
            erase,
        };
        let style = parse_style(style)?;
        // `join`: a copy drawn by the same gesture (a symmetry copy),
        // so it opens no undo step of its own and one undo takes the
        // stroke and all its copies.
        // r[impl ink.symmetry.one-undo]
        if !join.unwrap_or(false) {
            self.gesture("stroke");
        }
        let handle = self.page.start_stroke_on(layer, &ink).map_err(err)?;
        let id = handle.id.clone();
        if !style.is_empty() {
            self.page.set_stroke_style(&id, &style).map_err(err)?;
        }
        self.open.insert(id.clone(), handle);
        Ok(id)
    }

    /// Redraw stroke `id` with a new colour, brush, size, eraser and style
    /// (JSON as `beginStroke` takes it), keeping its points: the stroke
    /// edit. Edits of the same stroke in a row are one undo step. False
    /// when no stroke has that id.
    // r[impl ink.stroke-edit]
    #[wasm_bindgen(js_name = restyleStroke)]
    #[allow(clippy::too_many_arguments)]
    pub fn restyle_stroke(
        &mut self,
        id: &str,
        r: f32,
        g: f32,
        b: f32,
        a: f32,
        size: f32,
        brush: &str,
        erase: bool,
        style: Option<String>,
    ) -> Result<bool, JsError> {
        let ink = Ink {
            color: [r, g, b, a],
            brush: brush.to_string(),
            size,
            erase,
        };
        let style = parse_style(style)?;
        self.gesture(format!("restyle:{id}"));
        self.page.restyle_stroke(id, &ink, &style).map_err(err)
    }

    /// One pen sample. `tilt_x`/`tilt_y` are -1..1 (`tiltX / 90`) and
    /// `twist` is 0..1 of a turn, each zero when left out. The point takes
    /// the stroke's colour.
    // r[impl ink.pen-data]
    #[wasm_bindgen(js_name = pushPoint)]
    #[allow(clippy::too_many_arguments)]
    pub fn push_point(
        &mut self,
        stroke: &str,
        x: f64,
        y: f64,
        pressure: f64,
        time_ms: f64,
        tilt_x: Option<f64>,
        tilt_y: Option<f64>,
        twist: Option<f64>,
    ) -> Result<(), JsError> {
        let handle = self
            .open
            .get(stroke)
            .ok_or_else(|| JsError::new("unknown stroke id"))?;
        self.page
            .push_point(
                handle,
                Point {
                    x,
                    y,
                    pressure,
                    time_ms,
                    tilt_x: tilt_x.unwrap_or(0.0),
                    tilt_y: tilt_y.unwrap_or(0.0),
                    twist: twist.unwrap_or(0.0),
                },
            )
            .map_err(err)
    }

    #[wasm_bindgen(js_name = endStroke)]
    pub fn end_stroke(&mut self, stroke: &str) {
        self.open.remove(stroke);
    }

    /// Begin a fill on `layer` in the colour `rgba`, flooding the region
    /// its one point (push it next) lands in. `tolerance` is 0..255.
    /// Returns the entry's id; close it with `endStroke` like a stroke.
    // r[impl ink.paint-op]
    #[wasm_bindgen(js_name = beginFill)]
    pub fn begin_fill(&mut self, layer: &str, r: f32, g: f32, b: f32, a: f32, tolerance: u8) -> Result<String, JsError> {
        self.begin_paint(layer, [r, g, b, a], literate_page::PaintKind::Fill { tolerance })
    }

    /// Begin a linear gradient on `layer` from `rgba` at its first point
    /// to `to` (four numbers 0..1) at its second.
    #[wasm_bindgen(js_name = beginGradient)]
    pub fn begin_gradient(&mut self, layer: &str, r: f32, g: f32, b: f32, a: f32, to: Vec<f32>) -> Result<String, JsError> {
        let to = <[f32; 4]>::try_from(to.as_slice()).map_err(|_| JsError::new("beginGradient wants four end channels"))?;
        self.begin_paint(layer, [r, g, b, a], literate_page::PaintKind::Gradient { to })
    }

    fn begin_paint(&mut self, layer: &str, color: [f32; 4], kind: literate_page::PaintKind) -> Result<String, JsError> {
        let ink = Ink { color, brush: "Ink Pen".into(), size: 0.0, erase: false };
        self.gesture("stroke");
        let handle = self.page.start_paint_on(layer, &ink, &kind).map_err(err)?;
        let id = handle.id.clone();
        self.open.insert(id.clone(), handle);
        Ok(id)
    }

    /// Change a fill's tolerance, the colour drop's slide. It belongs to
    /// the gesture that laid the fill, so one undo takes both.
    // r[impl ink.colour-drop]
    #[wasm_bindgen(js_name = setFillTolerance)]
    pub fn set_fill_tolerance(&mut self, id: &str, tolerance: u8) -> Result<bool, JsError> {
        self.page.set_fill_tolerance(id, tolerance).map_err(err)
    }

    /// Replace an open stroke's points, QuickShape's snap: `points` is
    /// `[[x, y, pressure, time_ms, tilt_x, tilt_y, twist], …]`, layer-local.
    #[wasm_bindgen(js_name = setStrokePoints)]
    pub fn set_stroke_points(&mut self, stroke: &str, points: &str) -> Result<(), JsError> {
        let handle = self
            .open
            .get(stroke)
            .ok_or_else(|| JsError::new("unknown stroke id"))?;
        let rows: Vec<Vec<f64>> = serde_json::from_str(points).map_err(|e| JsError::new(&e.to_string()))?;
        let pts: Vec<Point> = rows
            .iter()
            .map(|v| {
                let at = |i: usize| v.get(i).copied().unwrap_or(0.0);
                let mut p = Point { x: at(0), y: at(1), pressure: at(2), time_ms: at(3), ..Point::default() };
                (p.tilt_x, p.tilt_y, p.twist) = (at(4), at(5), at(6));
                p
            })
            .collect();
        self.page.set_points(handle, &pts).map_err(err)
    }

    /// Cancel an in-flight stroke: drop the handle, delete its partial
    /// entry (`start_stroke_on` inserts eagerly), and discard the
    /// checkpoint `beginStroke` pushed, the next `undo` then lands on
    /// the gesture *before* the stroke, which is what a two-finger tap
    /// mid-draw should revert.
    /// `join` cancels a copy that `beginStroke(…, join)` opened: its
    /// entry goes, the gesture's checkpoint stays for the stroke it
    /// copied, which the caller cancels after it.
    #[wasm_bindgen(js_name = cancelStroke)]
    pub fn cancel_stroke(&mut self, stroke: &str, join: Option<bool>) -> Result<(), JsError> {
        self.open.remove(stroke);
        self.page.delete_stroke(stroke).map_err(err)?;
        if !join.unwrap_or(false) {
            self.history.discard(&mut self.page);
            self.last_gesture = None;
        }
        Ok(())
    }

    /// Remove persisted strokes by id, the generated-content cleanup
    /// path (atlas refresh). One undo gesture for the whole batch, so
    /// a refresh is one Ctrl-Z; unlike `cancelStroke` these strokes are
    /// no longer in flight.
    #[wasm_bindgen(js_name = deleteStrokes)]
    pub fn delete_strokes(&mut self, ids: &str) -> Result<(), JsError> {
        let ids: Vec<String> =
            serde_json::from_str(ids).map_err(|e| JsError::new(&e.to_string()))?;
        self.gesture("edit");
        for id in ids {
            self.page.delete_stroke(&id).map_err(err)?;
        }
        Ok(())
    }

    /// Bulk-append persisted strokes (generated content, atlas edges).
    /// One undo gesture for the batch; `specs` is
    /// `[{r,g,b,a,size,brush,erase,points:[[x,y,p,t],…]},…]` in
    /// layer-local coords. Returns the new stroke ids as JSON.
    #[wasm_bindgen(js_name = addStrokes)]
    pub fn add_strokes(&mut self, layer: &str, specs: &str) -> Result<String, JsError> {
        #[derive(serde::Deserialize)]
        struct Spec {
            r: f32,
            g: f32,
            b: f32,
            a: f32,
            size: f32,
            brush: String,
            erase: bool,
            /// `[x, y, pressure, time_ms]`, optionally then tilt_x, tilt_y
            /// and twist, the shape `strokesJson` writes.
            points: Vec<Vec<f64>>,
            /// the brush settings and clone source, as `strokesJson` writes them
            #[serde(default)]
            settings: std::collections::BTreeMap<String, f64>,
            #[serde(default)]
            clone: Option<[f64; 2]>,
            /// a gradient stroke's stops, as `strokesJson` writes them
            #[serde(default)]
            cmap: Option<ColorMapJs>,
            /// the stroke seed and colour jitter, as `strokesJson` writes them
            #[serde(default)]
            seed: Option<f64>,
            #[serde(default)]
            jitter: Option<[f64; 3]>,
            #[serde(default)]
            panel: Option<Vec<[f64; 2]>>,
        }
        let specs: Vec<Spec> =
            serde_json::from_str(specs).map_err(|e| JsError::new(&e.to_string()))?;
        self.gesture("edit");
        let mut ids = Vec::with_capacity(specs.len());
        for s in specs {
            let ink = Ink {
                color: [s.r, s.g, s.b, s.a],
                brush: s.brush,
                size: s.size,
                erase: s.erase,
            };
            let handle = self.page.start_stroke_on(layer, &ink).map_err(err)?;
            let style = StyleJs { settings: s.settings, clone: s.clone, cmap: s.cmap, seed: s.seed, jitter: s.jitter, panel: s.panel }.style();
            if !style.is_empty() {
                self.page.set_stroke_style(&handle.id, &style).map_err(err)?;
            }
            for v in s.points {
                let at = |i: usize| v.get(i).copied().unwrap_or(0.0);
                self.page
                    .push_point(
                        &handle,
                        Point {
                            x: at(0),
                            y: at(1),
                            pressure: v.get(2).copied().unwrap_or(0.5),
                            time_ms: at(3),
                            tilt_x: at(4),
                            tilt_y: at(5),
                            twist: at(6),
                        },
                    )
                    .map_err(err)?;
            }
            ids.push(handle.id.clone());
        }
        serde_json::to_string(&ids).map_err(|e| JsError::new(&e.to_string()))
    }

    /// All persisted strokes as JSON:
    /// `[{id, layer, color:[r,g,b,a], brush, size, erase, peer, points:[[x,y,p,t],…]}]`
    ///, the replay list the frontend feeds into `darkly-wasm` on load.
    /// `peer` is the authoring peer (the decimal string JS's `peerOf`
    /// names), so an ink read can name the stroke's author.
    #[wasm_bindgen(js_name = strokesJson)]
    pub fn strokes_json(&self) -> Result<String, JsError> {
        let strokes = self.page.strokes().map_err(err)?;
        let authors: std::collections::HashMap<String, u64> =
            self.page.stroke_authors().into_iter().collect();
        serde_json::to_string(
            &strokes
                .iter()
                .map(|s| {
                    let mut row = serde_json::json!({
                        "id": s.id,
                        "layer": s.layer,
                        "color": s.color,
                        "brush": s.brush,
                        "size": s.size,
                        "erase": s.erase,
                        "peer": authors.get(&s.id).map(u64::to_string),
                        // `[x, y, pressure, time_ms, tilt_x, tilt_y, twist]`
                        "points": s.points.iter()
                            .map(|p| vec![p.x, p.y, p.pressure, p.time_ms, p.tilt_x, p.tilt_y, p.twist])
                            .collect::<Vec<_>>(),
                    });
                    // A fill or gradient: `op`, then `tol` or `to`, and
                    // `clip` when a crop cut it.
                    if let Some(p) = &s.paint {
                        match p.kind {
                            literate_page::PaintKind::Fill { tolerance } => {
                                row["op"] = "fill".into();
                                row["tol"] = tolerance.into();
                            }
                            literate_page::PaintKind::Gradient { to } => {
                                row["op"] = "gradient".into();
                                row["to"] = serde_json::json!(to);
                            }
                        }
                        if let Some(k) = p.clip {
                            row["clip"] = serde_json::json!(k);
                        }
                    }
                    // the brush settings and clone source, when it has them
                    style_into(&mut row, &s.style);
                    row
                })
                .collect::<Vec<_>>(),
        )
        .map_err(err)
    }

    // ----- layers -----

    /// `[{id, offset:[x,y], visible, role}]`, roles are the Pen names
    /// (`code`, `comment`, …) or `"layer"` for user layers.
    #[wasm_bindgen(js_name = layersJson)]
    pub fn layers_json(&self) -> Result<String, JsError> {
        let ids = self.page.layer_ids().map_err(err)?;
        let layers: Vec<_> = ids
            .iter()
            .map(|id| {
                serde_json::json!({
                    "id": id,
                    "offset": self.page.layer_offset(id),
                    "rot": self.page.layer_rot(id),
                    "m": self.page.layer_m(id),
                    "visible": self.page.layer_visible(id),
                    "internal": self.page.layer_internal(id),
                    "role": self.page.layer_role(id).map(|p| p.as_str()).unwrap_or("layer"),
                    "blend": self.page.layer_blend(id),
                    "opacity": self.page.layer_opacity(id),
                    // `true` on, `false` kept but off, `null` no mask
                    "mask": self.page.layer_mask_on(id),
                    "kind": self.page.layer_kind(id),
                    "filter": self.page.layer_filter(id).map(|(p, _)| p),
                    "params": self.page.layer_filter(id).map(|(_, j)| j),
                })
            })
            .collect();
        serde_json::to_string(&layers).map_err(err)
    }

    #[wasm_bindgen(js_name = setLayerVisible)]
    pub fn set_layer_visible(&mut self, id: &str, visible: bool) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.set_layer_visible(id, visible).map_err(err)
    }

    #[wasm_bindgen(js_name = setLayerInternal)]
    pub fn set_layer_internal(&mut self, id: &str, internal: bool) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.set_layer_internal(id, internal).map_err(err)
    }

    /// A darkly blend-mode id (`normal`, `multiply`, …) for the layer.
    // r[impl ink.layer.blend]
    #[wasm_bindgen(js_name = setLayerBlend)]
    pub fn set_layer_blend(&mut self, id: &str, mode: &str) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.set_layer_blend(id, mode).map_err(err)
    }

    /// Layer opacity 0..1. A slider drag is one undo step.
    #[wasm_bindgen(js_name = setLayerOpacity)]
    pub fn set_layer_opacity(&mut self, id: &str, opacity: f64) -> Result<(), JsError> {
        self.gesture(format!("move:opacity:{id}"));
        self.page.set_layer_opacity(id, opacity).map_err(err)
    }

    /// `"on"`, `"off"` (kept, not applied) or `""` (remove the mask and
    /// its strokes).
    // r[impl ink.layer.mask]
    #[wasm_bindgen(js_name = setLayerMask)]
    pub fn set_layer_mask(&mut self, id: &str, mode: &str) -> Result<(), JsError> {
        self.gesture("edit");
        let on = match mode {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        };
        self.page.set_layer_mask_on(id, on).map_err(err)
    }

    /// Bake the mask into eraser strokes on the layer and drop it.
    #[wasm_bindgen(js_name = applyLayerMask)]
    pub fn apply_layer_mask(&mut self, id: &str) -> Result<usize, JsError> {
        self.gesture("edit");
        self.page.apply_layer_mask(id).map_err(err)
    }

    /// Register a filter layer, `params` a JSON object by param name.
    // r[impl ink.layer.filter]
    #[wasm_bindgen(js_name = addFilterLayer)]
    pub fn add_filter_layer(&mut self, id: &str, name: &str, pipeline: &str, params: &str) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.add_filter_layer(id, name, pipeline, params).map_err(err)
    }

    /// A filter layer's params, a JSON object. A slider drag is one undo step.
    #[wasm_bindgen(js_name = setFilterParams)]
    pub fn set_filter_params(&mut self, id: &str, params: &str) -> Result<(), JsError> {
        self.gesture(format!("move:params:{id}"));
        self.page.set_filter_params(id, params).map_err(err)
    }

    /// Delete a layer with its strokes and mask strokes.
    #[wasm_bindgen(js_name = removeLayer)]
    pub fn remove_layer(&mut self, id: &str) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.remove_layer(id).map_err(err)
    }

    /// Map the strokes `ids` (a JSON array) through the layer-local
    /// affine `m` = `[a,b,c,d,e,f]`. The stroke lasso's move, scale and
    /// rotate.
    // r[impl ink.lasso]
    #[wasm_bindgen(js_name = xfStrokes)]
    pub fn xf_strokes(&mut self, ids: &str, m: Vec<f64>) -> Result<usize, JsError> {
        let ids: Vec<String> = serde_json::from_str(ids).map_err(|e| JsError::new(&e.to_string()))?;
        let m: [f64; 6] = m
            .try_into()
            .map_err(|_| JsError::new("xfStrokes wants [a,b,c,d,e,f]"))?;
        self.gesture("edit");
        self.page.xf_strokes(&ids, m).map_err(err)
    }

    /// Copy the strokes `ids` (a JSON array) under fresh ids, every field
    /// kept, mapped through `m`. Returns the new ids as JSON.
    #[wasm_bindgen(js_name = duplicateStrokes)]
    pub fn duplicate_strokes(&mut self, ids: &str, m: Vec<f64>) -> Result<String, JsError> {
        let ids: Vec<String> = serde_json::from_str(ids).map_err(|e| JsError::new(&e.to_string()))?;
        let m: [f64; 6] = m
            .try_into()
            .map_err(|_| JsError::new("duplicateStrokes wants [a,b,c,d,e,f]"))?;
        self.gesture("edit");
        let out = self.page.duplicate_strokes(&ids, m).map_err(err)?;
        serde_json::to_string(&out).map_err(|e| JsError::new(&e.to_string()))
    }

    /// One colour for the strokes `ids` (a JSON array).
    #[wasm_bindgen(js_name = recolorStrokes)]
    pub fn recolor_strokes(&mut self, ids: &str, r: f32, g: f32, b: f32, a: f32) -> Result<usize, JsError> {
        let ids: Vec<String> = serde_json::from_str(ids).map_err(|e| JsError::new(&e.to_string()))?;
        self.gesture("edit");
        self.page.recolor_strokes(&ids, [r, g, b, a]).map_err(err)
    }

    /// Register a fresh ink layer (no `Pen` role). Errors if `id` exists.
    #[wasm_bindgen(js_name = addLayer)]
    pub fn add_layer(&mut self, id: &str, name: &str) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.add_ink_layer(id, name).map_err(err)
    }

    /// Translate a layer's display offset, strokes stay layer-local.
    #[wasm_bindgen(js_name = nudgeLayer)]
    pub fn nudge_layer(&mut self, id: &str, dx: f64, dy: f64) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.nudge_layer(id, dx, dy).map_err(err)
    }

    /// Rotate a layer `deg` degrees about the page-space pivot
    /// `(cx, cy)`, one map write like `nudgeLayer`.
    #[wasm_bindgen(js_name = rotateLayer)]
    pub fn rotate_layer(&mut self, id: &str, deg: f64, cx: f64, cy: f64) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.rotate_layer(id, deg, cx, cy).map_err(err)
    }

    /// Compose the page-space affine `m` (`[a,b,c,d]` CSS order) onto a
    /// layer about the pivot. `M' = Δ·M`, `off' = C + Δ(off − C)`. The
    /// skew gesture's write; rotation alone stays on `rotateLayer`.
    #[wasm_bindgen(js_name = xfLayer)]
    pub fn xf_layer(&mut self, id: &str, m: Vec<f64>, cx: f64, cy: f64) -> Result<(), JsError> {
        self.gesture(format!("move:{id}"));
        let m: [f64; 4] = m
            .try_into()
            .map_err(|_| JsError::new("xfLayer wants [a,b,c,d]"))?;
        self.page.xf_layer(id, m, cx, cy).map_err(err)
    }

    /// Scale an ink layer's strokes (points and brush sizes) about the
    /// page-space anchor, the transform tool's conserve-contents
    /// resize. A layer already carrying `m` scales in its own axes; for
    /// an exact page-space stretch prefer `xfLayer` with a diagonal.
    #[wasm_bindgen(js_name = resizeLayerInk)]
    pub fn resize_layer_ink(
        &mut self,
        id: &str,
        sx: f64,
        sy: f64,
        ax: f64,
        ay: f64,
    ) -> Result<usize, JsError> {
        self.gesture(format!("move:{id}"));
        self.page.resize_layer_ink(id, sx, sy, ax, ay).map_err(err)
    }

    /// Crop an ink layer's strokes to the page-space rect — the
    /// transform tool's contents-cutting resize. Strokes split where
    /// they leave and re-enter; ink outside the box is gone (undoable).
    #[wasm_bindgen(js_name = cropLayerInk)]
    pub fn crop_layer_ink(
        &mut self,
        id: &str,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
    ) -> Result<usize, JsError> {
        self.gesture("edit");
        self.page.crop_layer_ink(id, x0, y0, x1, y1).map_err(err)
    }

    /// The z-stack, topmost first: `["code","plate:<card>",…]`. See
    /// `Page::layer_order`.
    #[wasm_bindgen(js_name = layerOrderJson)]
    pub fn layer_order_json(&self) -> Result<String, JsError> {
        serde_json::to_string(&self.page.layer_order()).map_err(err)
    }

    /// Store a fresh stack, topmost first. Hosts include their own
    /// pseudo-ids (`plate:<card>`) beside real layer ids.
    #[wasm_bindgen(js_name = setLayerOrder)]
    pub fn set_layer_order(&mut self, ids_json: &str) -> Result<(), JsError> {
        self.gesture("edit");
        let ids: Vec<String> = serde_json::from_str(ids_json).map_err(err)?;
        self.page.set_layer_order(&ids).map_err(err)
    }

    // ----- caps: the capability ledger -----

    /// `[{id, right, target, holder, state}]`, every grant in mint
    /// order. The ledger is a doc-level list of maps; the renderer
    /// shows dense icons, not the records.
    #[wasm_bindgen(js_name = capsJson)]
    pub fn caps_json(&self) -> Result<String, JsError> {
        let out: Vec<_> = self.page.caps().iter().map(cap_json).collect();
        serde_json::to_string(&out).map_err(err)
    }

    /// Mint an `open` grant, returns its id (`cN`, page-local).
    #[wasm_bindgen(js_name = capsAdd)]
    pub fn caps_add(&mut self, right: &str, target: &str, holder: &str) -> Result<String, JsError> {
        self.gesture("edit");
        self.page.caps_add(right, target, holder).map_err(err)
    }

    /// Flip a grant's state, `false` when `id` isn't in the ledger.
    #[wasm_bindgen(js_name = capsSetState)]
    pub fn caps_set_state(&mut self, id: &str, state: &str) -> Result<bool, JsError> {
        let st = literate_page::caps::CapState::from_str(state)
            .ok_or_else(|| JsError::new(&format!("bad cap state {state:?}")))?;
        self.gesture("edit");
        self.page.caps_set_state(id, st).map_err(err)
    }

    /// A `// vm` greeting's clip changed: withdraw the previous
    /// recording's open deposit (`prev_data`, empty when first record),
    /// mint the new invite. Returns the fresh cap's id.
    #[wasm_bindgen(js_name = capsMintDeposit)]
    pub fn caps_mint_deposit(
        &mut self,
        data: &str,
        prev_data: Option<String>,
    ) -> Result<String, JsError> {
        self.gesture("edit");
        self.page
            .caps_mint_deposit(data, prev_data.as_deref())
            .map_err(err)
    }

    /// The open `deposit` cap a `// vm` greeting offers, as a
    /// `capsJson` row or `null`, the ✉ reply affordance's gate.
    #[wasm_bindgen(js_name = capsDepositFor)]
    pub fn caps_deposit_for(&self, payload_data: &str) -> Result<String, JsError> {
        serde_json::to_string(
            &self
                .page
                .caps_deposit_for(payload_data)
                .map(|c| cap_json(&c)),
        )
        .map_err(err)
    }

    /// The ledger's page layer exists, every page carries one
    /// (`id: "caps"`, show/hide via the same eyeball as any layer).
    /// No-op when already registered.
    #[wasm_bindgen(js_name = capsEnsure)]
    pub fn caps_ensure(&mut self) -> Result<(), JsError> {
        if self
            .page
            .layer_ids()
            .map_err(err)?
            .iter()
            .all(|id| id != "caps")
        {
            self.gesture("edit");
            self.page
                .add_ink_layer("caps", "capabilities")
                .map_err(err)?;
        }
        Ok(())
    }

    /// Flip a grant's `until` lease, unix ms deadline, `null` clears.
    /// Expiry is a read-time predicate: the grant stays `open` in the
    /// record and stops satisfying once the clock passes.
    #[wasm_bindgen(js_name = capsSetUntil)]
    pub fn caps_set_until(&mut self, id: &str, until: Option<f64>) -> Result<bool, JsError> {
        self.gesture("edit");
        self.page
            .caps_set_until(id, until.map(|ms| ms as i64))
            .map_err(err)
    }

    /// Punch-card grants: set the exercises remaining (`null` →
    /// standing grant).
    #[wasm_bindgen(js_name = capsSetUses)]
    pub fn caps_set_uses(&mut self, id: &str, uses: Option<f64>) -> Result<bool, JsError> {
        self.gesture("edit");
        self.page
            .caps_set_uses(id, uses.map(|n| n as i64))
            .map_err(err)
    }

    /// Spend one exercise of a punch-card grant, flips to `consumed`
    /// at zero. Owner-side only: replica ledger writes don't travel
    /// upstream, so the served doc is the count's home.
    #[wasm_bindgen(js_name = capsConsume)]
    pub fn caps_consume(&mut self, id: &str) -> Result<bool, JsError> {
        self.gesture("edit");
        self.page.caps_consume(id).map_err(err)
    }

    /// The id of the open, unlapsed, unspent grant that would satisfy
    /// `right`/`target` for `peer`+`key`, so the owner can consume
    /// exactly the grant an exercise was admitted under.
    #[wasm_bindgen(js_name = capsPermitGrant)]
    pub fn caps_permit_grant(
        &self,
        right: &str,
        target: &str,
        peer: &str,
        key: Option<String>,
    ) -> Result<Option<String>, JsError> {
        Ok(self
            .page
            .caps_permits(right, target, peer, key.as_deref(), now_ms())
            .map(|c| c.id))
    }

    /// May `peer` (a wire endpoint id) read this doc? The `publish
    /// self` rule, the gate a room checks before serving this page
    /// to a link or listing it for that peer.
    #[wasm_bindgen(js_name = capsPublishAllows)]
    pub fn caps_publish_allows(&self, peer: &str, key: Option<String>) -> Result<bool, JsError> {
        Ok(self
            .page
            .caps_publish_allows(peer, key.as_deref(), now_ms()))
    }

    #[wasm_bindgen(js_name = capsPublishAnyOpen)]
    pub fn caps_publish_any_open(&self) -> Result<bool, JsError> {
        Ok(self.page.caps_publish_any_open(now_ms()))
    }

    /// `true` when the ledger holds an open, unlapsed `right`/`target`
    /// grant whose holder covers `peer`.
    #[wasm_bindgen(js_name = capsPermits)]
    pub fn caps_permits(
        &self,
        right: &str,
        target: &str,
        peer: &str,
        key: Option<String>,
    ) -> Result<bool, JsError> {
        Ok(self
            .page
            .caps_permits(right, target, peer, key.as_deref(), now_ms())
            .is_some())
    }

    // ----- signed ledger -----

    /// The ledger's pinned issuer (`meta.owner`), or `null` while the
    /// ledger is unsigned-by-construction, the legacy contract where
    /// unsigned records still satisfy.
    #[wasm_bindgen(js_name = capsOwner)]
    pub fn caps_owner(&self) -> Option<String> {
        self.page.caps_owner()
    }

    /// The canonical bytes `iss` signs to attest grant `id`, sign
    /// them with the issuer key (`Endpoint.sign`), then hand the
    /// base64 signature to `capsStamp`. Throws when `id` isn't in the
    /// ledger.
    #[wasm_bindgen(js_name = capsSignPayload)]
    pub fn caps_sign_payload(&self, id: &str, iss: &str) -> Result<Vec<u8>, JsError> {
        self.page.caps_sign_payload(id, iss).map_err(err)
    }

    /// Attest grant `id`: `sig` must be `iss`'s base64 ed25519
    /// signature over `capsSignPayload`, and `iss` must equal the
    /// pinned owner once one exists, the first stamp writes
    /// `meta.owner` and turns the ledger signed-by-construction (every
    /// unsigned record left behind stops satisfying, so sweep
    /// `capsUnsigned` first). `false` when the signature doesn't
    /// verify.
    #[wasm_bindgen(js_name = capsStamp)]
    pub fn caps_stamp(&mut self, id: &str, iss: &str, sig: &str) -> Result<bool, JsError> {
        self.gesture("edit");
        self.page.caps_stamp(id, iss, sig).map_err(err)
    }

    /// `[id, …]`, records carrying no `iss`/`sig`: a restamp sweep's
    /// worklist. (Half-signed records aren't unsigned; they're forged.)
    #[wasm_bindgen(js_name = capsUnsigned)]
    pub fn caps_unsigned(&self) -> Result<String, JsError> {
        serde_json::to_string(&self.page.caps_unsigned()).map_err(err)
    }

    /// `[id, …]`, records that fail verification under the pinned
    /// owner: tampered, mis-issued, half-signed, or unsigned on a
    /// stamped ledger. They satisfy nothing; the list exists so
    /// callers can *log* the forgery.
    #[wasm_bindgen(js_name = capsForged)]
    pub fn caps_forged(&self) -> Result<String, JsError> {
        serde_json::to_string(&self.page.caps_forged()).map_err(err)
    }

    // ----- text objects -----

    /// `[{id, content, x, y, size, color:[r,g,b,a], rot, vertical}]`
    #[wasm_bindgen(js_name = textsJson)]
    pub fn texts_json(&self) -> Result<String, JsError> {
        let texts = self.page.texts().map_err(err)?;
        serde_json::to_string(
            &texts
                .iter()
                .map(|t| {
                    serde_json::json!({
                        "id": t.id, "content": t.content,
                        "x": t.x, "y": t.y, "size": t.size, "color": t.color,
                        "rot": t.rot, "vertical": t.vertical,
                    })
                })
                .collect::<Vec<_>>(),
        )
        .map_err(err)
    }

    /// Create or update a canvas text object. Returns its id. `rot`
    /// (degrees about the baseline origin) and `vertical` are optional;
    /// an update that passes neither keeps the stored style.
    // r[impl draw.text.style]
    #[wasm_bindgen(js_name = upsertText)]
    pub fn upsert_text(
        &mut self,
        id: &str,
        content: &str,
        x: f64,
        y: f64,
        size: f32,
        r: f32,
        g: f32,
        b: f32,
        a: f32,
        rot: Option<f64>,
        vertical: Option<bool>,
    ) -> Result<String, JsError> {
        let mut text = PageText::new(content, x, y, size, [r, g, b, a]);
        if !id.is_empty() {
            text.id = id.to_string();
            if rot.is_none() || vertical.is_none() {
                if let Some((r0, v0)) = self.page.text_style(&text.id) {
                    text.rot = rot.unwrap_or(r0);
                    text.vertical = vertical.unwrap_or(v0);
                }
            }
        }
        text.rot = rot.unwrap_or(text.rot);
        text.vertical = vertical.unwrap_or(text.vertical);
        let out = text.id.clone();
        self.gesture("edit");
        self.page.upsert_text(&text).map_err(err)?;
        Ok(out)
    }

    /// Restyle a placed text: rotation in degrees and the vertical
    /// (one character per line) direction. One undo gesture.
    #[wasm_bindgen(js_name = setTextStyle)]
    pub fn set_text_style(&mut self, id: &str, rot: f64, vertical: bool) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.set_text_style(id, rot, vertical).map_err(err)
    }

    #[wasm_bindgen(js_name = removeText)]
    pub fn remove_text(&mut self, id: &str) -> Result<(), JsError> {
        self.gesture("edit");
        self.page.remove_text(id).map_err(err)
    }

    /// Bulk-upsert canvas texts (generated content, atlas nodes).
    /// `specs` is `[{id, content, x, y, size, color:[r,g,b,a], rot?,
    /// vertical?},…]`; an empty `id` mints one, and a spec that leaves
    /// the style out keeps what the text had. One undo gesture for the
    /// batch. Returns the text ids in push order as JSON.
    #[wasm_bindgen(js_name = upsertTexts)]
    pub fn upsert_texts(&mut self, specs: &str) -> Result<String, JsError> {
        #[derive(serde::Deserialize)]
        struct Spec {
            id: String,
            content: String,
            x: f64,
            y: f64,
            size: f32,
            color: [f32; 4],
            rot: Option<f64>,
            vertical: Option<bool>,
        }
        let specs: Vec<Spec> =
            serde_json::from_str(specs).map_err(|e| JsError::new(&e.to_string()))?;
        self.gesture("edit");
        let mut ids = Vec::with_capacity(specs.len());
        for s in specs {
            let mut text = PageText::new(s.content, s.x, s.y, s.size, s.color);
            if !s.id.is_empty() {
                text.id = s.id;
            }
            if let Some((r0, v0)) = self.page.text_style(&text.id) {
                text.rot = s.rot.unwrap_or(r0);
                text.vertical = s.vertical.unwrap_or(v0);
            } else {
                text.rot = s.rot.unwrap_or(0.0);
                text.vertical = s.vertical.unwrap_or(false);
            }
            ids.push(text.id.clone());
            self.page.upsert_text(&text).map_err(err)?;
        }
        serde_json::to_string(&ids).map_err(|e| JsError::new(&e.to_string()))
    }

    /// Bulk-remove canvas texts by id, one undo gesture for the batch.
    #[wasm_bindgen(js_name = removeTexts)]
    pub fn remove_texts(&mut self, ids: &str) -> Result<(), JsError> {
        let ids: Vec<String> =
            serde_json::from_str(ids).map_err(|e| JsError::new(&e.to_string()))?;
        self.gesture("edit");
        for id in ids {
            self.page.remove_text(&id).map_err(err)?;
        }
        Ok(())
    }
}

// ----- Mimas -----
//
// The eval surface: checks, live draws, drags, games/worlds,
// sweeps, fuzzing, snaps. `eval` is the whole interpreter — the
// doc-only boot module (pkg-lite) compiles this block out.
#[cfg(feature = "eval")]
#[wasm_bindgen]
impl PageHandle {

    /// Compile the page source and run every `check <expr>` line. Returns
    /// `{compileError?, results: [{name, line, left, right, ok, message,
    /// fx, sandbox, operands, draws, tape}]}` — `operands` are the values the
    /// check compared, `draws` each operand's own `draw` picture, `tape`
    /// a failed check's recorded rerun (statement spans and values,
    /// `null` when the check passed or couldn't replay).
    #[wasm_bindgen(js_name = runChecks)]
    pub fn run_checks(&self) -> Result<String, JsError> {
        let source = self.page.source().map_err(err)?;
        self.run_checks_source(&source)
    }

    /// [`run_checks`] on an explicit source, the web app splices
    /// `[[page]]` includes together and compiles the result.
    #[wasm_bindgen(js_name = runChecksSource)]
    pub fn run_checks_source(&self, source: &str) -> Result<String, JsError> {
        check_report_json(&literate_eval::run_source(source))
    }
}

/// A check run's report as the `runChecks` JSON.
#[cfg(feature = "eval")]
fn check_report_json(report: &literate_eval::RunReport) -> Result<String, JsError> {
    {
        serde_json::to_string(&serde_json::json!({
            "compileError": report.compile_error,
            "summary": report.summary(),
            "compileWarnings": report.compile_warnings,
            "fx": report.fx,
            "results": report.results.iter().map(|r| serde_json::json!({
                "name": r.check.name,
                "line": r.check.line,
                "left": r.check.left,
                "right": r.check.right,
                "ok": r.ok,
                "message": r.message,
                // a block check no run reached: neither pass nor fail
                // (r[impl check.block.unreached])
                "notReached": r.not_reached,
                "fx": r.fx,
                "sandbox": r.sandbox,
                // the values the check compared — the example a host
                // opens, `draws` each operand's own `draw` output
                // (`null` when a value draws nothing)
                "operands": r.operands.iter().map(inspect_json).collect::<Vec<_>>(),
                "draws": r.draws.iter().map(|d| {
                    d.as_ref().map(|ps| literate_eval::live_prims_json(ps))
                }).collect::<Vec<_>>(),
                // the failed check's recorded rerun — `{entries: [{start,
                // end, line, col, len, text, value}], dropped}`, `null`
                // for a pass or a check that can't replay (check.tape)
                "tape": r.tape.as_ref().map(literate_eval::tape_json),
                // ops the check's own call consumed — deterministic, so a
                // reader compares programs on work, not wall time
                // (r[impl check.ops])
                "ops": r.ops,
            })).collect::<Vec<_>>(),
            // the whole run's spend: top level + checks + draws + tapes
            "ops": report.ops,
        }))
        .map_err(err)
    }
}

#[cfg(feature = "eval")]
#[wasm_bindgen]
impl PageHandle {
    /// Effect audit of `own` and its `use`-closure without running
    /// anything: `{pages: [{name, fx: [flag…], unaudited}], warnings:
    /// [ProgDiag]}` — the report a share/review surface renders. `includes`
    /// is JSON `[{name, src}]`, the transitive sources the host already
    /// fetched (splice order dedupes and caps inside).
    #[wasm_bindgen(js_name = auditPage)]
    pub fn audit_page(&self, name: &str, own: &str, includes: &str) -> Result<String, JsError> {
        #[derive(serde::Deserialize)]
        struct Include {
            name: String,
            src: String,
        }
        let found: Vec<Include> = serde_json::from_str(includes).map_err(err)?;
        let mut resolve = |n: &str| {
            found
                .iter()
                .find(|i| i.name.eq_ignore_ascii_case(n))
                .map(|i| i.src.clone())
        };
        let audit = literate_eval::fx::audit_includes(name, own, &mut resolve).map_err(err)?;
        serde_json::to_string(&serde_json::json!({
            "pages": audit.effects.iter().map(|(name, fx)| serde_json::json!({
                "name": name,
                "fx": literate_eval::diag::fx_names(*fx),
                "unaudited": fx.contains(literate_eval::Fx::UNAUDITED),
            })).collect::<Vec<_>>(),
            "segments": audit.segments.iter().map(|(name, start, end, fx)| serde_json::json!({
                "page": name,
                "start": start,
                "end": end,
                "fx": literate_eval::diag::fx_names(*fx),
            })).collect::<Vec<_>>(),
            "warnings": audit.diags,
        }))
        .map_err(err)
    }

    /// The page manifest of a spliced `source`, from the solved program:
    /// `{uses, modules, natives, entries, game_impl, yields, driver, live,
    /// marks: [{name, marks, doc}], fx}`, or `{error}` when it does not
    /// compile. The web reads this instead of scanning the text.
    // r[impl page.manifest]
    #[wasm_bindgen(js_name = pageManifest)]
    pub fn page_manifest(&self, source: &str) -> Result<String, JsError> {
        let v = match literate_eval::manifest::manifest(source) {
            Ok(m) => serde_json::to_value(m).map_err(err)?,
            Err(e) => serde_json::json!({ "error": e }),
        };
        serde_json::to_string(&v).map_err(err)
    }

    /// Dispatch a message over a spliced `source` with the page's cards
    /// (`[{id, kind, text, x, y, w, h}]`): `msg` is `{name, target, ev?}`.
    /// Answers `{handled, region, passed, ops, local, fault}`; the web
    /// applies `ops` through the agent op dispatcher (`app/pageops.ts`)
    /// and keeps `local` in the viewer's store. A card may carry the
    /// viewer's `local` values beside its fields.
    // r[impl page.on.run]
    #[wasm_bindgen(js_name = pageDispatch)]
    pub fn page_dispatch(&self, source: &str, cards_json: &str, msg_json: &str) -> Result<String, JsError> {
        // r[impl ui.face.local.store]
        let cards: Vec<literate_eval::facelocal::CardIn> =
            serde_json::from_str(cards_json).map_err(err)?;
        let (cards, locals) = literate_eval::facelocal::split_locals(cards);
        let msg: literate_eval::pagemod::Msg = serde_json::from_str(msg_json).map_err(err)?;
        let out = literate_eval::pagemod::dispatch_local(source, cards, &msg, &locals);
        serde_json::to_string(&out).map_err(err)
    }

    /// The kinds a spliced `source` defines and each card's face (H10):
    /// `{kinds: [{kind, face, region, clicks}], faces: {cardId: [spec]},
    /// fault}`.
    // r[impl page.kind.defined]
    #[wasm_bindgen(js_name = pageFaces)]
    pub fn page_faces(&self, source: &str, cards_json: &str) -> Result<String, JsError> {
        // r[impl ui.face.local.store]
        let cards: Vec<literate_eval::facelocal::CardIn> =
            serde_json::from_str(cards_json).map_err(err)?;
        let (cards, locals) = literate_eval::facelocal::split_locals(cards);
        let out = literate_eval::pagemod::faces_local(source, cards, &locals);
        serde_json::to_string(&out).map_err(err)
    }

    /// Run a spliced `source`'s top level over the page's cards and
    /// answer the `page::` ops it made, `{ops, fault}`.
    // r[impl page.mod.ops]
    #[wasm_bindgen(js_name = pageRun)]
    pub fn page_run(&self, source: &str, cards_json: &str) -> Result<String, JsError> {
        let cards: Vec<literate_eval::pagemod::Card> = serde_json::from_str(cards_json).map_err(err)?;
        let out = literate_eval::pagemod::run(source, cards);
        serde_json::to_string(&out).map_err(err)
    }

    /// What a double-click on the name at UTF-16 index `offset` of `source`
    /// can offer: `{name, kind, ty, actions, declaration?, occurrences}`
    /// (offsets in UTF-16 units), `null` when the spot names nothing, or
    /// `{error}` when the page doesn't compile.
    #[wasm_bindgen(js_name = symbolAtSource)]
    pub fn symbol_at_source(&self, source: &str, offset: usize) -> Result<String, JsError> {
        let occ = |o: &literate_eval::symbols::Occurrence| {
            serde_json::json!({
                "start": o.start, "end": o.end, "line": o.line,
                "text": o.text, "isDeclaration": o.is_declaration,
            })
        };
        let value = match literate_eval::symbols::symbol_at_utf16(source, offset) {
            Err(error) => serde_json::json!({ "error": error }),
            Ok(None) => serde_json::Value::Null,
            Ok(Some(info)) => serde_json::json!({
                "name": info.name,
                "kind": info.kind.as_str(),
                "ty": info.ty,
                "actions": info.actions(),
                "declaration": info.declaration.as_ref().map(occ),
                "occurrences": info.occurrences.iter().map(occ).collect::<Vec<_>>(),
                "value": info.value,
                "src": info.src.as_ref().map(|s| serde_json::json!({
                    "url": s.url, "file": s.file, "line": s.line,
                })),
                "doc": info.doc,
            }),
        };
        serde_json::to_string(&value).map_err(err)
    }

    /// Every axis-tagged expr in `source`: `{hints: [{line, col, len,
    /// dim, tag}]}` in `<compile>`-space coordinates (1-based `line`,
    /// UTF-16 `col`/`len` — the `compileWarnings` convention). `dim` is
    /// the canonical annotation (`px↔`, `float@snorm`); `tag` the axis
    /// suffix an inlay ghost-writes (`↔`, `@snorm`). `{error}` when the
    /// page doesn't compile.
    #[wasm_bindgen(js_name = dimsSource)]
    pub fn dims_source(&self, source: &str) -> Result<String, JsError> {
        let value = match literate_eval::symbols::dims_at(source) {
            Err(error) => serde_json::json!({ "error": error }),
            Ok(hints) => serde_json::json!({
                "hints": hints.iter().map(|h| serde_json::json!({
                    "line": h.line, "col": h.col, "len": h.len,
                    "dim": h.dim, "tag": h.tag,
                })).collect::<Vec<_>>()
            }),
        };
        serde_json::to_string(&value).map_err(err)
    }

    /// "Simplify" a UTF-16 selection: `{name, summary, insertAt, fnText,
    /// calls:[{start,end,text}], params:[{name,ty,args}]}` (all offsets
    /// UTF-16), `null` when the range names nothing simplifiable, or
    /// `{error}` when the page doesn't compile.
    #[wasm_bindgen(js_name = simplifySource)]
    pub fn simplify_source(
        &self,
        source: &str,
        start: usize,
        end: usize,
        name: &str,
    ) -> Result<String, JsError> {
        let value = match literate_eval::refactor::simplify_utf16(source, start, end, name) {
            Err(error) => serde_json::json!({ "error": error }),
            Ok(None) => serde_json::Value::Null,
            Ok(Some(p)) => serde_json::json!({
                "name": p.name,
                "summary": p.summary,
                "insertAt": p.insert_at,
                "fnText": p.fn_text,
                "calls": p.calls.iter().map(|e| serde_json::json!({
                    "start": e.start, "end": e.end, "text": e.text,
                })).collect::<Vec<_>>(),
                "params": p.params.iter().map(|(n, ty, args)| serde_json::json!({
                    "name": n, "ty": ty, "args": args,
                })).collect::<Vec<_>>(),
            }),
        };
        serde_json::to_string(&value).map_err(err)
    }

    /// `bool` → enum refactor for the param at UTF-16 `offset`:
    /// `{edits:[{start,end,text}], callers, skipped, summary}`, `null` when
    /// `offset` isn't a `bool` param decl, or `{error}`.
    #[wasm_bindgen(js_name = boolToEnumSource)]
    pub fn bool_to_enum_source(
        &self,
        source: &str,
        offset: usize,
        ename: &str,
        v_true: &str,
        v_false: &str,
        pname: &str,
    ) -> Result<String, JsError> {
        let value = match literate_eval::refactor::bool_to_enum_utf16(
            source, offset, ename, v_true, v_false, pname,
        ) {
            Err(error) => serde_json::json!({ "error": error }),
            Ok(None) => serde_json::Value::Null,
            Ok(Some(p)) => serde_json::json!({
                "callers": p.callers,
                "skipped": p.skipped,
                "summary": p.summary,
                "edits": p.edits.iter().map(|e| serde_json::json!({
                    "start": e.start, "end": e.end, "text": e.text,
                })).collect::<Vec<_>>(),
            }),
        };
        serde_json::to_string(&value).map_err(err)
    }

    /// "Fill match arms" for the match containing UTF-16 `offset`:
    /// `{from, to, text, cursorAt, count}`, the splice and where the
    /// caret lands. `null` when `offset` isn't inside a fillable match,
    /// or `{error}`.
    #[wasm_bindgen(js_name = matchArmsSource)]
    pub fn match_arms_source(&self, source: &str, offset: usize) -> Result<String, JsError> {
        let value = match literate_eval::refactor::match_arms_utf16(source, offset) {
            Err(error) => serde_json::json!({ "error": error }),
            Ok(None) => serde_json::Value::Null,
            Ok(Some(p)) => serde_json::json!({
                "from": p.from,
                "to": p.to,
                "text": p.text,
                "cursorAt": p.cursor_at,
                "count": p.count,
            }),
        };
        serde_json::to_string(&value).map_err(err)
    }

    /// Rewrite a `while` loop or self-tail-recursive `fn` at UTF-16 `offset`
    /// into `tail_recurse(seed, |__st| ...)`:
    /// `{edits:[{start,end,text}], kind, stateVars, invariants, summary}`,
    /// `null` when nothing at `offset` converts, or `{error}`.
    #[wasm_bindgen(js_name = loopToTailRecurseSource)]
    pub fn loop_to_tail_recurse_source(
        &self,
        source: &str,
        offset: usize,
    ) -> Result<String, JsError> {
        let value = match literate_eval::refactor::loop_to_tail_recurse_utf16(source, offset) {
            Err(error) => serde_json::json!({ "error": error }),
            Ok(None) => serde_json::Value::Null,
            Ok(Some(p)) => serde_json::json!({
                "kind": p.kind,
                "stateVars": p.state_vars,
                "invariants": p.invariants,
                "summary": p.summary,
                "edits": p.edits.iter().map(|e| serde_json::json!({
                    "start": e.start, "end": e.end, "text": e.text,
                })).collect::<Vec<_>>(),
            }),
        };
        serde_json::to_string(&value).map_err(err)
    }

    /// Run every `live*`/`live_*` fn and return the scenes as JSON:
    /// `{scenes: [{name, error?, prims: [spec…]}]}` where each `spec` is a
    /// `VectorObjectSpec` for darkly's `set_vector_objects` (`kind`, `x`, `y`,
    /// `w`, `h`, `x2`, `y2`, `text`, `size`, `fill`, `stroke`, `stroke_w`)
    /// plus a `node` label naming the producing value. A top-level compile
    /// error returns `{compileError}` with no scenes.
    #[wasm_bindgen(js_name = liveDraws)]
    pub fn live_draws(&self) -> Result<String, JsError> {
        let source = self.page.source().map_err(err)?;
        self.live_draws_source(&source, None, None, None, None)
    }

    /// [`live_draws`] on an explicit source, see [`run_checks_source`].
    /// `prose_ink` is the display-time text fill for `Prose{}` bakes (hex)
    /// so the host's theme keeps them legible.
    #[wasm_bindgen(js_name = liveProbeSource)]
    pub fn live_probe_source(&self, source: &str) -> Result<String, JsError> {
        // same scenes, but `Prose` prims stay as their Typst markup instead of being
        // typeset to pixels, for callers that only compare what a program draws
        // env on: a `let` that draws beside itself is an output too (`envDraw`)
        PROBE.with(|p| p.set(true));
        // a probe's modules and pictures stay out of the page's own store
        // r[impl page.jit.cache.background]
        literate_eval::jit::set_background(true);
        let out = self.live_draws_source(source, None, None, Some(true), None);
        literate_eval::jit::set_background(false);
        PROBE.with(|p| p.set(false));
        out
    }

    /// [`live_draws`] on an explicit source, see [`run_checks_source`].
    /// `want_env` also snapshots the page's top-level bindings (run to a
    /// sentinel, see [`literate_eval::live_draws_env`]) into `"env"`, a
    /// prose card splices them in as `#m.name`. `env_expand` is a JSON array
    /// of the collapsed-pointer keys (`w.steps[3].a`) the host has opened,
    /// `envDraw` diagrams re-render with just those edges' referents placed.
    #[wasm_bindgen(js_name = liveDrawsSource)]
    pub fn live_draws_source(
        &self,
        source: &str,
        prose_ink: Option<String>,
        tables_as_data: Option<bool>,
        want_env: Option<bool>,
        env_expand: Option<String>,
    ) -> Result<String, JsError> {
        use serde_json::json;
        TABLES.with(|t| t.set(tables_as_data.unwrap_or(false)));
        let prose_ink = prose_ink.unwrap_or_else(|| "#1b1b1b".to_string());
        let want_env = want_env.unwrap_or(false);
        let env_open: Option<std::collections::HashSet<String>> = env_expand
            .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
            .map(|v| v.into_iter().collect());
        let out = match literate_eval::live_draws_diag(source, want_env, env_open.as_ref()) {
            Ok(o) => o,
            Err(e) => return serde_json::to_string(&json!({ "compileError": e })).map_err(err),
        };
        let encode_at = literate_eval::clock_ms();
        let env = if want_env { Some(out.env) } else { None };
        let (scenes, prints, compile_warnings, fx, env_draws, env_draw_auto) = (
            out.scenes,
            out.prints,
            out.warnings,
            out.fx,
            out.env_draws,
            out.env_draw_auto,
        );
        let field_names = out.field_names;
        let raster_slots = out.raster_slots;
        let env_draw_costs = out.env_draw_costs;
        // `echoes`, every top-level expression statement's value at its
        // line: text for the line end, the Inspect tree for a richer view.
        // `binding` names the `let` a value echo came from (shown always,
        // not just as a card's last line).
        let echoes: Vec<serde_json::Value> = out
            .echoes
            .iter()
            .map(|e| json!({"line": e.line, "col": e.col, "len": e.len, "text": e.text, "value": inspect_json(&e.value), "binding": e.binding}))
            .collect();
        // `envDraw`, the auto boxes-and-arrows per heap-valued binding, for
        // hovers and pinned pictures (same spec JSON as `scenes[].prims`).
        let env_draw: serde_json::Map<String, serde_json::Value> = env_draws
            .iter()
            .map(|(name, prims)| {
                (
                    name.clone(),
                    json!(live_specs_json(&self.typesetter, prims, &prose_ink)),
                )
            })
            .collect();
        let out: Vec<_> = scenes
            .iter()
            .map(|s| {
                let prims = live_specs_json(&self.typesetter, &s.prims, &prose_ink);
                json!({"name": s.name, "error": s.error, "prims": prims})
            })
            .collect();
        // `prints`, every `print`/`dbg`/`warn` line with its `<compile>`-space
        // call site; the host hovers the statement to show them. `warn`
        // flags a non-fatal diagnostic (the run skipped something) rather
        // than program output.
        let prints: Vec<_> = prints
            .iter()
            .map(|p| {
                json!({"line": p.line, "col": p.col, "len": p.len, "text": p.text, "warn": p.warn})
            })
            .collect();
        // `env` for `#m` prose (plain JSON), `envText` for hovers,
        // `fmt_inspect` keeps type names the JSON marshal drops
        // (`Vec2 { x: 1 }` reads better than `{"x":1}` on a popover).
        let env_text = env.as_ref().map(|env| {
            env.iter()
                .map(|(name, v)| {
                    (
                        name.clone(),
                        serde_json::Value::String(literate_eval::fmt_inspect(v)),
                    )
                })
                .collect::<serde_json::Map<String, serde_json::Value>>()
        });
        let env = env.map(|env| {
            env.iter()
                .map(|(name, v)| (name.clone(), inspect_json(v)))
                .collect::<serde_json::Map<String, serde_json::Value>>()
        });
        // r[impl app.field-names]
        let field_names: Vec<serde_json::Value> =
            field_names.into_iter().map(|(line, col, name)| json!({"line": line, "col": col, "name": name})).collect();
        let draw_costs: serde_json::Map<String, serde_json::Value> = env_draw_costs
            .into_iter()
            .map(|(name, ms)| (name, json!(ms)))
            .collect();
        let mut report = json!({ "scenes": out, "prints": prints, "echoes": echoes, "env": env, "envText": env_text, "envDraw": env_draw, "envDrawAuto": env_draw_auto, "envDrawCosts": draw_costs, "compileWarnings": compile_warnings, "fx": fx, "fieldNames": field_names });
        // Artifacts the pass stored through `cache::put`. The host moves
        // them into the shared persistent layer; the key alone is the
        // correctness contract, so a dropped artifact is only a miss.
        // r[impl page.cache.writeback]
        if let Ok(writes) = serde_json::from_str::<serde_json::Value>(&literate_eval::cache::take_writes_json()) {
            if writes.as_array().is_some_and(|w| !w.is_empty()) {
                report["cacheWrites"] = writes;
            }
        }
        if let Ok(reads) = serde_json::from_str::<serde_json::Value>(&literate_eval::cache::take_reads_json()) {
            if reads.as_array().is_some_and(|r| !r.is_empty()) {
                report["cacheReads"] = reads;
            }
        }
        // `rasterSlots`, only on a page that calls `jit::raster` from a
        // `draw`: `{binding: [prim index per call]}`, which the host
        // reads to place the next pass's pixels while their rays run.
        // r[impl page.jit.progressive.slot]
        if !raster_slots.is_empty() {
            let slots: serde_json::Map<String, serde_json::Value> =
                raster_slots.into_iter().map(|(name, at)| (name, json!(at))).collect();
            report["rasterSlots"] = serde_json::Value::Object(slots);
        }
        let json = serde_json::to_string(&report).map_err(err);
        literate_eval::note_live_encode(literate_eval::clock_ms() - encode_at);
        json
    }

    /// What the last live pass on this thread cost, in ms by phase:
    /// `{compile, run, pictures, scenes, encode}`. For benchmarks; no
    /// report carries it.
    #[wasm_bindgen(js_name = lastLiveCost)]
    pub fn last_live_cost(&self) -> Result<String, JsError> {
        serde_json::to_string(&literate_eval::last_live_cost()).map_err(err)
    }

    /// This wasm instance's metrics registry as JSON. The registry is
    /// thread- and instance-local: the eval worker, the game host and a
    /// test each answer for their own work.
    #[wasm_bindgen(js_name = metricsSnapshot)]
    pub fn metrics_snapshot(&self) -> Result<String, JsError> {
        serde_json::to_string(&literate_eval::metrics::snapshot()).map_err(err)
    }

    /// One `respond` call on a top-level binding, the write-back half
    /// of a `Poke` region. `ev` is a JSON object of scalar fields
    /// (`{"on": "c0", "kind": "down", "x": …, "y": …, "dx": …, "dy": …}`);
    /// it becomes the callee's declared event parameter (a struct fills
    /// its fields by name; anything else gets a dict). Returns
    /// `{text, start, end}`, the new value's literal and the `let`-RHS
    /// span it rewrites, in UTF-16 units over `source`, or `{error}`
    /// when the binding can't respond.
    #[wasm_bindgen(js_name = liveRespond)]
    pub fn live_respond(&self, source: &str, name: &str, ev: &str) -> Result<String, JsError> {
        let fields = ev_fields(ev);
        match literate_eval::respond_source(source, name, &fields) {
            Ok(out) => {
                // `span` is byte offsets in `source`; JS strings measure
                // UTF-16 units, convert over the same text.
                let u16 = |b: usize| literate_eval::symbols::utf16_at(source, b);
                let fx: Vec<_> = out.fx.iter().map(literate_eval::game::out_json).collect();
                serde_json::to_string(&serde_json::json!({
                    "text": out.text,
                    "start": u16(out.span.0),
                    "end": u16(out.span.1),
                    "fx": fx,
                }))
                .map_err(err)
            }
            Err(e) => serde_json::to_string(&serde_json::json!({ "error": e })).map_err(err),
        }
    }

    /// Open a declarative drag on `name`'s region: recompile `source` with
    /// the session's `let`s, draw every state `name.drag(ev)` names, and
    /// measure the grabbed region in each. `ev` is the pointer-down `LitEv`
    /// JSON (plus `bake`). Returns `{spec, leaves, start, end, tok}`, `spec` the
    /// `{op, …}` tree whose leaves index `leaves`, each leaf `{prims, poke,
    /// text, vary?}` (prims in the `envDraw` spec JSON), `start`/`end` the
    /// `let`-RHS span in UTF-16, or `{error}`. The session stays open for
    /// `dragVary`/`dragEnd`/`dragCancel`, which must pass `tok` back: one
    /// drag is open at a time and a stale gesture's cancel must not close a
    /// newer press's session.
    #[wasm_bindgen(js_name = dragStart)]
    pub fn drag_start(&self, source: &str, name: &str, ev: &str) -> Result<String, JsError> {
        let fields = ev_fields(ev);
        DRAG.with(|d| d.borrow_mut().take());
        match literate_eval::drag::drag_start(source, name, &fields) {
            Ok((session, out)) => {
                let leaves: Vec<_> = out.leaves.iter().map(|l| self.drag_leaf_json(l)).collect();
                let tok = DRAG_TOK.with(|t| {
                    let n = t.get() + 1;
                    t.set(n);
                    n
                });
                DRAG.with(|d| *d.borrow_mut() = Some((tok, session)));
                let u16 = |b: usize| literate_eval::symbols::utf16_at(source, b);
                serde_json::to_string(&serde_json::json!({
                    "spec": out.spec,
                    "leaves": leaves,
                    "start": u16(out.span.0),
                    "end": u16(out.span.1),
                    "tok": tok,
                }))
                .map_err(err)
            }
            Err(e) => serde_json::to_string(&serde_json::json!({ "error": e })).map_err(err),
        }
    }

    /// A pointer frame of the open drag on `Vary` leaf `leaf`: steer its
    /// numbers so the grabbed region's centre lands at `(tx, ty)` in the
    /// picture's coordinates. Returns `{p, prims, poke}` or `{error}`.
    #[wasm_bindgen(js_name = dragVary)]
    pub fn drag_vary(&self, tok: f64, leaf: usize, tx: f64, ty: f64) -> Result<String, JsError> {
        let out = DRAG.with(|d| match d.borrow_mut().as_mut() {
            Some((t, s)) if *t as f64 == tok => s.vary(leaf, tx, ty),
            Some(_) => Err("stale drag".into()),
            None => Err("no drag is open".into()),
        });
        match out {
            Ok(v) => serde_json::to_string(&serde_json::json!({
                "p": v.p,
                "prims": self.drag_prims_json(&v.prims),
                "poke": v.poke.as_ref().map(poke_json),
            }))
            .map_err(err),
            Err(e) => serde_json::to_string(&serde_json::json!({ "error": e })).map_err(err),
        }
    }

    /// Drop the open drag on `leaf`: `{text, start, end}`, the state's
    /// literal and the `let`-RHS span it rewrites (UTF-16 over `source`),
    /// or `{error}`. Closes the session either way when `tok` matches; a
    /// stale drop leaves the open drag alone.
    // r[impl program.livelit.drag.drop]
    #[wasm_bindgen(js_name = dragEnd)]
    pub fn drag_end(&self, tok: f64, source: &str, leaf: usize) -> Result<String, JsError> {
        let out = DRAG.with(|d| {
            let mut d = d.borrow_mut();
            match d.as_ref() {
                Some((t, _)) if *t as f64 != tok => return Err("stale drag".into()),
                _ => {}
            }
            match d.take() {
                Some((_, mut s)) => s.drop(leaf),
                None => Err("no drag is open".into()),
            }
        });
        match out {
            Ok(out) => {
                let u16 = |b: usize| literate_eval::symbols::utf16_at(source, b);
                serde_json::to_string(&serde_json::json!({
                    "text": out.text,
                    "start": u16(out.span.0),
                    "end": u16(out.span.1),
                }))
                .map_err(err)
            }
            Err(e) => serde_json::to_string(&serde_json::json!({ "error": e })).map_err(err),
        }
    }

    /// The drags available for the code at UTF-16 `offset` of `source`: a
    /// statement to another slot of its block, an argument or parameter to
    /// another position (parameters rewire every call), an expression to a
    /// `let` above an enclosing statement, each only when the result still
    /// solves. `{grab: {start, end}, what, cands: [{label, kind, lands,
    /// edits: [{start, end, text}]}]}` (offsets UTF-16), `null` when nothing
    /// draggable sits there, `{error}` when the page doesn't solve as it is.
    #[wasm_bindgen(js_name = codeDrags)]
    pub fn code_drags(&self, source: &str, offset: usize) -> Result<String, JsError> {
        let value = match literate_eval::refactor::code_drags_utf16(source, offset) {
            Err(error) => serde_json::json!({ "error": error }),
            Ok(None) => serde_json::Value::Null,
            Ok(Some(d)) => serde_json::json!({
                "grab": { "start": d.grab.start, "end": d.grab.end },
                "what": d.what,
                "cands": d.cands.iter().map(|c| serde_json::json!({
                    "label": c.label,
                    "kind": c.kind,
                    "lands": c.lands,
                    "edits": c.edits.iter().map(|e| serde_json::json!({
                        "start": e.start, "end": e.end, "text": e.text,
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            }),
        };
        serde_json::to_string(&value).map_err(err)
    }

    /// Abandon the open drag, if any, only when `tok` is its own. A
    /// gesture's trailing cancel can arrive after a newer press opened the
    /// next session; without the check it would eat that drag's drop.
    #[wasm_bindgen(js_name = dragCancel)]
    pub fn drag_cancel(&self, tok: f64) {
        DRAG.with(|d| {
            let mut d = d.borrow_mut();
            if let Some((t, _)) = d.as_ref() {
                if *t as f64 == tok {
                    d.take();
                }
            }
        });
    }

    fn drag_prims_json(&self, prims: &[literate_eval::LivePrim]) -> Vec<serde_json::Value> {
        live_specs_json(&self.typesetter, prims, "#1b1b1b")
    }

    fn drag_leaf_json(&self, l: &literate_eval::drag::DragLeaf) -> serde_json::Value {
        serde_json::json!({
            "prims": self.drag_prims_json(&l.prims),
            "poke": l.poke.as_ref().map(poke_json),
            "text": l.text,
            "vary": l.vary.as_ref().map(|v| serde_json::json!({
                "index": v.index, "at": v.at, "lo": v.lo, "hi": v.hi,
            })),
        })
    }

    // ----- interactive games -----

    /// Compile `source` (include-spliced by the host, like `runChecksSource`)
    /// and start a persistent game session in slot 0, replacing any session
    /// already there. `env` is the optional surroundings JSON `game_start_at`
    /// documents.
    #[wasm_bindgen(js_name = gameStart)]
    pub fn game_start(&mut self, source: &str, env: Option<String>) -> Result<String, JsError> {
        self.game_start_at(0, source, env)
    }

    /// `gameStart` at an explicit slot, the tiled display runs one session
    /// per tile. A compile error leaves the slot's old session untouched.
    /// `env` is a JSON object describing what the session was born into,
    /// `{"context": str|null, "links": [{name,label,x,y}…], "book":
    /// [page…], "page": name}`, the program reads it back through
    /// `game::context()`/`links()`/`book()`/`page()`.
    #[wasm_bindgen(js_name = gameStartAt)]
    pub fn game_start_at(
        &mut self,
        slot: u32,
        source: &str,
        env: Option<String>,
    ) -> Result<String, JsError> {
        let mut game = literate_eval::game::Game::compile(source).map_err(err)?;
        // The compile's lint warnings + effect footprint, the host draws
        // them on cards / badges the page. They live on the session Vm.
        let compile_warnings = literate_eval::diag::warnings_of(&game.vm);
        let fx = literate_eval::diag::fx_of(&game.vm);
        if let Some(env) = env {
            game.set_env(game_env(&env)?);
        }
        self.games.insert(slot, game);
        // Snapshots name this program's `BodyId`s, a new session in the
        // slot retires every checkpoint taken against the old one. The
        // channel dedup goes too: the fresh inner doc wants the page's
        // wire history fed in again.
        self.snaps.retain(|_, (s, _)| *s != slot);
        self.chan_seen.retain(|(s, _), _| *s != slot);
        self.rbs.remove(&slot);
        serde_json::to_string(&serde_json::json!({
            "compileWarnings": compile_warnings,
            "fx": fx,
        }))
        .map_err(err)
    }

    /// `gameStartAt` that spares checkpoint `keep`, the replay panel's
    /// pinned in-point. With `resume` the new program starts *from* that
    /// checkpoint: the world a snapshot lead-in pinned, now run by the
    /// edited code. Given `was` (the source that built the checkpoint) the
    /// state is rebound by name ([`Game::rebind`](literate_eval::game::Game::rebind))
    /// (locals by name, struct fields by field name, functions by item
    /// name) so an edit that moves code or registers still carries. Errs
    /// when the state can't be matched (the paused call site changed, a
    /// struct or function vanished); the host then replays from frame 0.
    /// Returns `{"carried":n,"fresh":[..]}`, how many locals came across
    /// and which locals/fields the edit introduced.
    #[wasm_bindgen(js_name = gameStartKeeping)]
    pub fn game_start_keeping(
        &mut self,
        slot: u32,
        source: &str,
        env: Option<String>,
        keep: u32,
        resume: bool,
        was: Option<String>,
    ) -> Result<String, JsError> {
        match self.snaps.get(&keep) {
            Some((s, _)) if *s == slot => {}
            _ => return Err(err(format!("no checkpoint {keep} in slot {slot}"))),
        }
        let env = env.map(|e| game_env(&e)).transpose()?;
        let start = |src: &str| -> Result<literate_eval::game::Game, JsError> {
            let mut game = literate_eval::game::Game::compile(src).map_err(err)?;
            if let Some(env) = &env {
                game.set_env(env.clone());
            }
            Ok(game)
        };
        let mut game = start(source)?;
        let mut report = serde_json::json!({ "carried": 0, "fresh": [] });
        if resume {
            if let Some((_, stored)) = self.snaps.get(&keep) {
                match &was {
                    Some(was) => {
                        let mut old = start(was)?;
                        let r = game.rebind(&mut old, stored).map_err(err)?;
                        report = serde_json::json!({ "carried": r.carried, "fresh": r.fresh });
                    }
                    None => game.restore(stored).map_err(err)?,
                }
            }
        } else {
            self.chan_seen.retain(|(s, _), _| *s != slot);
        }
        self.games.insert(slot, game);
        self.snaps.retain(|id, (s, _)| *s != slot || *id == keep);
        Ok(report.to_string())
    }

    /// One number per dotted path in the JSON array `paths` (`["w.py"]`),
    /// read from the slot's live locals. `NaN` where nothing numeric is
    /// bound. The per-frame feed for plotted tape values.
    #[wasm_bindgen(js_name = gameSample)]
    pub fn game_sample(&mut self, slot: u32, paths: &str) -> Result<Vec<f64>, JsError> {
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!("no game running in slot {slot}")));
        };
        let paths: Vec<String> = serde_json::from_str(paths).map_err(err)?;
        Ok(game
            .sample(&paths)
            .into_iter()
            .map(|v| v.unwrap_or(f64::NAN))
            .collect())
    }

    /// Slots with a session still running.
    #[wasm_bindgen(js_name = gameSlots)]
    pub fn game_slots(&self) -> Vec<u32> {
        let mut slots: Vec<u32> = self
            .games
            .iter()
            .filter(|(_, g)| !g.finished)
            .map(|(s, _)| *s)
            .collect();
        slots.sort_unstable();
        slots
    }

    /// Advance the running game one frame. `input_json` is
    /// `{"held": [key…], "mouseX", "mouseY", "mouseDown",
    ///   "dt" (a duration: seconds as a number, or "<n><unit>" like "16.7ms"),
    ///   "pads": [{"lx","ly","rx","ry","lt","rt","buttons":[name…]}],
    ///   "events": [{"kind": "key_down"|"key_up"|"mouse_move"|"mouse_down"|"mouse_up"|"wheel"|"js_note"|"midi", …}]}`.
    ///   Live MIDI frames normally use the binary `gameMidiFeedAt` side
    ///   feed rather than this JSON event list.
    /// Returns `{"prims": [spec…], "out": [fx…], "finished", "steps",
    /// "error"}` — runtime faults ride in `error` (with `finished: true`)
    /// rather than throwing, so the host can draw the failure in-page.
    /// `out` entries are one-shot effects drained this frame,
    /// `{"kind":"sfx","params":[…]}`,
    /// `{"kind":"sample","name":"…","rate":…,"amp":…}`,
    /// `{"kind":"sample_note","page":"…","midi":…,"amp":…}`,
    /// `{"kind":"burst","x","y","count","speed","size","life","gravity",
    /// "colors":[[r,g,b,a]…]}` — the host plays/spawns each exactly once,
    /// `{"kind":"link","page":"…","ctx":…}` — the program asked the host
    /// to open `page` and start its game in this session's place.
    #[wasm_bindgen(js_name = gameFrame)]
    pub fn game_frame(
        &mut self,
        input_json: &str,
        prose_ink: Option<String>,
    ) -> Result<String, JsError> {
        self.game_frame_at(0, input_json, prose_ink)
    }

    /// Open or close the frame inspector for a slot's game: while open,
    /// each frame's rep carries `src`, the call-site line of each prim.
    // r[impl page.scene.inspect]
    #[wasm_bindgen(js_name = gameInspectAt)]
    pub fn game_inspect_at(&mut self, slot: u32, on: bool) -> Result<(), JsError> {
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!("no game running in slot {slot}")));
        };
        game.set_inspect(on);
        Ok(())
    }

    /// Feed a slot's game the page's cards for `page::cards()` (H7), as
    /// `[{id, kind, text, x, y, w, h, props}]`.
    #[wasm_bindgen(js_name = gamePageCardsAt)]
    pub fn game_page_cards_at(&mut self, slot: u32, cards_json: &str) -> Result<(), JsError> {
        let cards: Vec<literate_eval::pagemod::Card> = serde_json::from_str(cards_json).map_err(err)?;
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!("no game running in slot {slot}")));
        };
        game.set_page_cards(cards);
        Ok(())
    }

    /// Ask for bulk feeds on the calls that follow, until `bulkTake`:
    /// a spec then names its bulk data by index (`"bin": 3`) and the
    /// bytes wait here, where it would have carried them as base64
    /// (`literate_eval::bulk`). The sink belongs to the wasm instance,
    /// not to this handle. A host calls `bulkOpen`, one eval call, then
    /// `bulkTake`, with nothing between (`bulkCall` in `src/bulk.ts`).
    // r[impl page.bulk.opt-in]
    #[wasm_bindgen(js_name = bulkOpen)]
    pub fn bulk_open(&self) {
        literate_eval::bulk::open();
    }

    /// The bulk feeds the calls since `bulkOpen` wrote, in index order,
    /// each as the typed array of its element type (`Uint8Array`,
    /// `Int32Array`, `Float32Array`, `Float64Array`). Each is one copy
    /// out of wasm memory into a buffer of its own, which the host may
    /// keep or transfer to another thread. Ends the asking: later calls
    /// write text again.
    // r[impl page.bulk.elem]
    #[wasm_bindgen(js_name = bulkTake)]
    pub fn bulk_take(&self) -> js_sys::Array {
        use literate_eval::bulk::Elem;
        let out = js_sys::Array::new();
        for b in literate_eval::bulk::take() {
            // one copy: `From<&[u8]>` makes a new array from a view
            let bytes = js_sys::Uint8Array::from(&b.bytes[..]);
            let v: JsValue = match b.elem {
                Elem::U8 => bytes.into(),
                // a fresh buffer starts at offset 0, so every view is aligned
                Elem::I32 => js_sys::Int32Array::new(&bytes.buffer()).into(),
                Elem::F32 => js_sys::Float32Array::new(&bytes.buffer()).into(),
                Elem::F64 => js_sys::Float64Array::new(&bytes.buffer()).into(),
            };
            out.push(&v);
        }
        out
    }

    /// Feed MIDI input frames into a slot as one binary batch. Layout:
    /// `u32 count`, then per frame `u16 port_len`, `u16 byte_len`,
    /// `f64 at_seconds`, the port key's UTF-8 bytes, then the MIDI
    /// frame's bytes. The JSON input never carries these bytes; this is
    /// the host→wasm half of the bulk-feed discipline.
    // r[impl device.midi.input-feed]
    #[wasm_bindgen(js_name = gameMidiFeedAt)]
    pub fn game_midi_feed_at(&mut self, slot: u32, batch: &[u8]) -> Result<(), JsError> {
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!("no game running in slot {slot}")));
        };
        let mut at = 0usize;
        let take = |n: usize, at: &mut usize| -> Result<&[u8], JsError> {
            if batch.len().saturating_sub(*at) < n {
                return Err(err("midi input batch: truncated"));
            }
            let out = &batch[*at..*at + n];
            *at += n;
            Ok(out)
        };
        let count = u32::from_le_bytes(take(4, &mut at)?.try_into().map_err(|_| err("midi input batch: count"))?) as usize;
        let mut events = Vec::with_capacity(count.min(1024));
        if count > 1024 {
            return Err(err("midi input batch: more than 1024 frames"));
        }
        for _ in 0..count {
            let plen = u16::from_le_bytes(take(2, &mut at)?.try_into().map_err(|_| err("midi input batch: port len"))?) as usize;
            let blen = u16::from_le_bytes(take(2, &mut at)?.try_into().map_err(|_| err("midi input batch: byte len"))?) as usize;
            let secs = f64::from_le_bytes(take(8, &mut at)?.try_into().map_err(|_| err("midi input batch: time"))?);
            let port = std::str::from_utf8(take(plen, &mut at)?).map_err(|_| err("midi input batch: port is not utf-8"))?.to_string();
            let bytes = take(blen, &mut at)?.iter().map(|b| *b as i64).collect();
            events.push(literate_eval::game::Ev::Midi { port, bytes, at: secs, player: 0 });
        }
        if at != batch.len() {
            return Err(err("midi input batch: trailing bytes"));
        }
        game.queue_events(events);
        Ok(())
    }

    /// Feed a slot's game the bake of sprite `name` for `ink::` reads:
    /// `w`×`h` RGBA bytes, rows top-down (`getImageData` order). The
    /// host answers a frame's `want_ink_bakes` with this, and again whenever
    /// the bake changes (an ink edit re-bakes the frame).
    // r[impl game.ink.feed]
    #[wasm_bindgen(js_name = gameInkAt)]
    pub fn game_ink_at(&mut self, slot: u32, name: &str, w: u32, h: u32, rgba: &[u8]) -> Result<(), JsError> {
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!("no game running in slot {slot}")));
        };
        game.set_ink(name, w as usize, h as usize, rgba.to_vec()).map_err(err)
    }

    /// `gameFrame` for an explicit slot, one call per tile per step.
    #[wasm_bindgen(js_name = gameFrameAt)]
    pub fn game_frame_at(
        &mut self,
        slot: u32,
        input_json: &str,
        prose_ink: Option<String>,
    ) -> Result<String, JsError> {
        use serde_json::json;
        let v: serde_json::Value = serde_json::from_str(input_json).map_err(err)?;
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!(
                "no game running in slot {slot} — call gameStartAt first"
            )));
        };
        // The frame-0 input carries the session's seed, a tape refed
        // verbatim (replay, live portal, seeded bundler) re-pins the
        // stream so the run reproduces without the host threading the
        // seed through env.
        if let Some(s) = v["seed"].as_u64() {
            game.set_rng_seed(s);
        }
        let (input, events) = literate_eval::game::input_from_json(&v);
        game.scene_feed(&v);
        // Deliver wire frames to each open channel's embedded doc,
        // import merges, so only elements past this game's mark are fed.
        for name in game.chan_names() {
            let frames = self.page.chan_frames(&name);
            let seen = self.chan_seen.entry((slot, name.clone())).or_default();
            let pending: Vec<Vec<u8>> = frames
                .into_iter()
                .filter(|f| seen.insert(chan_frame_key(f)))
                .collect();
            if !pending.is_empty() {
                game.chan_feed(&name, pending).map_err(err)?;
            }
        }
        let result = game.feed_and_frame(input, events);
        // The program's channel writes → the page's wire lists (one
        // outer op per frame); hashing them into `chan_seen` keeps the
        // next feed from echoing a frame back to its author.
        for (name, frame) in game.chan_take().map_err(err)? {
            self.page.chan_push(&name, &frame).map_err(err)?;
            self.chan_seen
                .entry((slot, name))
                .or_default()
                .insert(chan_frame_key(&frame));
        }
        let finished = game.finished;
        let steps = game.steps;
        // The session's declared cadence, `game::set_fps` can change it
        // mid-run, so the rep carries it every frame for the host's pump
        // divider (0 = host's own rate).
        let fps = game.declared_fps();
        // One-shot effects drain once per frame, the host plays/spawns
        // each exactly once, unlike prims which repaint every display.
        let mut out = game
            .take_out()
            .iter()
            .map(literate_eval::game::out_json)
            .collect::<Vec<_>>();
        // `page::` in a game session (H7): the ops its frames made, for the
        // web to apply, and whether it reads its page (the web feeds the
        // cards through `gamePageCardsAt` then).
        // r[impl page.mod.session]
        let page_ops = game.take_page_ops();
        if !page_ops.is_empty() {
            out.push(json!({"kind": "page_ops", "ops": page_ops}));
        }
        if game.page_wanted() {
            out.push(json!({"kind": "want_page"}));
        }
        // `ink::` reads: the sprite names whose bakes the host keeps fed
        // (`gameInkAt`), every frame, so a re-bake after an ink edit
        // reaches the session without the program asking again.
        // r[impl game.ink.feed]
        let ink_names = game.ink_wanted();
        if !ink_names.is_empty() {
            out.push(json!({"kind": "want_ink_bakes", "names": ink_names}));
        }
        // `scene::` commands this frame, the 3D view's changes in call order.
        // r[impl scene.wire]
        let scene = game.take_scene();
        // the frame inspector's call-site lines, one per prim, while open
        let src_lines = game.prim_lines();
        // `print`/`warn` lines since the last frame, same shape as
        // `live_draws`' `prints`; a warn marks the span, not a log entry.
        let lines: Vec<_> = game
            .take_lines()
            .iter()
            .map(|p| {
                json!({"line": p.line, "col": p.col, "len": p.len, "text": p.text, "warn": p.warn})
            })
            .collect();
        let ink = prose_ink.unwrap_or_else(|| "#1b1b1b".to_string());
        match result {
            Ok(prims) => {
                let mut rep = json!({
                    "prims": prims_specs_json(&self.typesetter, &prims, &ink),
                    "out": out,
                    "lines": lines,
                    "finished": finished,
                    "steps": steps,
                    "fps": fps,
                });
                if !src_lines.is_empty() {
                    rep["src"] = json!(src_lines);
                }
                if !scene.is_empty() {
                    rep["scene"] = json!(scene);
                }
                serde_json::to_string(&rep).map_err(err)
            }
            Err(e) => serde_json::to_string(&json!({
                "prims": [],
                "out": out,
                "lines": lines,
                "finished": finished,
                "steps": steps,
                "fps": fps,
                "error": e,
            }))
            .map_err(err),
        }
    }

    /// Start a rollback session around the slot's running game, `me`
    /// is this peer's rank in the sorted author set, `players` its
    /// size, `horizon` the rewind depth, `delay` the input delay in
    /// frames. Once enabled, `gameRbFrame` steps the session instead of
    /// `gameFrameAt`.
    #[wasm_bindgen(js_name = gameRbEnable)]
    pub fn game_rb_enable(
        &mut self,
        slot: u32,
        me: u32,
        players: u32,
        horizon: u32,
        delay: u32,
    ) -> Result<(), JsError> {
        if !self.games.contains_key(&slot) {
            return Err(err(format!("no game running in slot {slot}")));
        }
        self.rbs.insert(
            slot,
            literate_eval::rollback::Rollback::new(
                me as usize,
                players as usize,
                horizon as usize,
                delay as u64,
            ),
        );
        Ok(())
    }

    /// End the slot's rollback session: the game keeps its state and
    /// steps through `gameFrameAt` again, the local player back at rank 0.
    /// (A change of players is a new session at a shared genesis, never
    /// a rerank in place: ranks would shift under the history.)
    #[wasm_bindgen(js_name = gameRbDisable)]
    pub fn game_rb_disable(&mut self, slot: u32) {
        if self.rbs.remove(&slot).is_some() {
            if let Some(game) = self.games.get_mut(&slot) {
                game.set_player_idx(0);
            }
        }
    }

    /// A remote author's frame landed, `frame_json` is the wire atom
    /// `{"f", "held", "mouseX", …, "events": […]}` (the host has
    /// already mapped `f` onto this session's frame axis). Returns
    /// `{"resim": true}` when the frame rewrote a prediction and the
    /// session resimulated to the present.
    #[wasm_bindgen(js_name = gameRbConfirm)]
    pub fn game_rb_confirm(
        &mut self,
        slot: u32,
        player: u32,
        frame_json: &str,
    ) -> Result<String, JsError> {
        use serde_json::json;
        let v: serde_json::Value = serde_json::from_str(frame_json).map_err(err)?;
        let (f, pf) = literate_eval::rollback::player_frame_from_json(&v);
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!("no game running in slot {slot}")));
        };
        let Some(rb) = self.rbs.get_mut(&slot) else {
            return Err(err(format!("no rollback session in slot {slot}")));
        };
        let resim = rb.confirm(game, player as usize, f, pf).map_err(err)?;
        serde_json::to_string(&json!({
            "resim": resim,
            "frame": rb.frame(),
        }))
        .map_err(err)
    }

    /// `gameFrameAt` through the rollback session: `input_json` is the
    /// local player's frame (same shape); the rep gains `rb` —
    /// `{frame, sig, depth}` — the session's frame counter, the
    /// signature of the frame just completed, and the rewind window.
    /// The host broadcasts `frame`+input as its `{t:'ginput'}` packet.
    #[wasm_bindgen(js_name = gameRbFrame)]
    pub fn game_rb_frame(
        &mut self,
        slot: u32,
        input_json: &str,
        prose_ink: Option<String>,
    ) -> Result<String, JsError> {
        use serde_json::json;
        let v: serde_json::Value = serde_json::from_str(input_json).map_err(err)?;
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!(
                "no game running in slot {slot} — call gameStartAt first"
            )));
        };
        let Some(rb) = self.rbs.get_mut(&slot) else {
            return Err(err(format!(
                "no rollback session in slot {slot} — call gameRbEnable first"
            )));
        };
        if let Some(s) = v["seed"].as_u64() {
            game.set_rng_seed(s);
        }
        let (input, events) = literate_eval::game::input_from_json(&v);
        for name in game.chan_names() {
            let frames = self.page.chan_frames(&name);
            let seen = self.chan_seen.entry((slot, name.clone())).or_default();
            let pending: Vec<Vec<u8>> = frames
                .into_iter()
                .filter(|f| seen.insert(chan_frame_key(f)))
                .collect();
            if !pending.is_empty() {
                game.chan_feed(&name, pending).map_err(err)?;
            }
        }
        let local = literate_eval::rollback::PlayerFrame {
            surf: input
                .players
                .first()
                .cloned()
                .unwrap_or_else(|| literate_eval::game::PlayerIn::of(&input)),
            evs: events,
        };
        game.scene_feed(&v);
        let result = rb.advance(game, local, input.dt);
        let scene = game.take_scene();
        for (name, frame) in game.chan_take().map_err(err)? {
            self.page.chan_push(&name, &frame).map_err(err)?;
            self.chan_seen
                .entry((slot, name))
                .or_default()
                .insert(chan_frame_key(&frame));
        }
        let finished = game.finished;
        let steps = game.steps;
        let fps = game.declared_fps();
        let out = game
            .take_out()
            .iter()
            .map(literate_eval::game::out_json)
            .collect::<Vec<_>>();
        let lines: Vec<_> = game
            .take_lines()
            .iter()
            .map(|p| {
                json!({"line": p.line, "col": p.col, "len": p.len, "text": p.text, "warn": p.warn})
            })
            .collect();
        let ink = prose_ink.unwrap_or_else(|| "#1b1b1b".to_string());
        let rb_info = json!({
            "frame": rb.frame(),
            "confirmed": rb.confirmed(),
            "depth": rb.history_depth(),
        });
        match result {
            Ok(prims) => {
                let mut rep = json!({
                    "prims": prims_specs_json(&self.typesetter, &prims, &ink),
                    "out": out,
                    "lines": lines,
                    "finished": finished,
                    "steps": steps,
                    "fps": fps,
                    "rb": rb_info,
                });
                if !scene.is_empty() {
                    rep["scene"] = json!(scene);
                }
                serde_json::to_string(&rep).map_err(err)
            }
            Err(e) => serde_json::to_string(&json!({
                "prims": [],
                "out": out,
                "lines": lines,
                "finished": finished,
                "steps": steps,
                "fps": fps,
                "rb": rb_info,
                "error": e,
            }))
            .map_err(err),
        }
    }

    /// The session's signature at `frame`, null outside the rewind
    /// window. Peers comparing sigs prove identical sims.
    #[wasm_bindgen(js_name = gameRbSig)]
    pub fn game_rb_sig(&self, slot: u32, frame: f64) -> Option<String> {
        self.rbs
            .get(&slot)
            .and_then(|rb| rb.sig_at(frame as u64))
            .map(|s| format!("{s:016x}"))
    }

    /// The state hash at `frame` once every player's input up to it is
    /// confirmed, final, so peers compare these to catch a desync.
    /// None before then, or once the frame left the history.
    #[wasm_bindgen(js_name = gameRbCheck)]
    pub fn game_rb_check(&self, slot: u32, frame: f64) -> Option<String> {
        let rb = self.rbs.get(&slot)?;
        if rb.confirmed()? < frame as u64 {
            return None;
        }
        rb.sig_at(frame as u64).map(|s| format!("{s:016x}"))
    }

    /// One chunk of an input-fuzz sweep, the `sim` card's engine. Runs
    /// `spec.from .. from+count` seeds against `source`, each a
    /// `spec.nodes`-node `Sim` (default 1) fed the seeded key/pointer
    /// driver. Per run: `{seed, ticks, finished, error?, sig}` plus
    /// `detail` (per-node last-frame `prims` in `gameFrameAt` shape,
    /// node 0's per-tick `frames` input JSON, and the `sim::tape`
    /// lines), `detail` is absent for clean repeats of a `seen` sig.
    /// A compile fault fails the call.
    #[wasm_bindgen(js_name = simSweep)]
    pub fn sim_sweep(
        &mut self,
        source: &str,
        spec_json: &str,
        env: Option<String>,
    ) -> Result<String, JsError> {
        let spec: literate_eval::sim::SweepSpec = serde_json::from_str(spec_json).map_err(err)?;
        let env = env.map(|e| game_env(&e)).transpose()?;
        // Chunks of one hunt carry the same source, memo the compile.
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        source.hash(&mut h);
        let key = h.finish();
        let parts = match &self.sweep_parts {
            Some((k, p)) if *k == key => std::rc::Rc::clone(p),
            _ => {
                let p = std::rc::Rc::new(
                    literate_eval::game::Game::compile_parts(source).map_err(err)?,
                );
                self.sweep_parts = Some((key, std::rc::Rc::clone(&p)));
                p
            }
        };
        let runs = literate_eval::sim::sweep_prebuilt(&parts, &spec, env.as_ref()).map_err(err)?;
        let ink = "#1b1b1b".to_string();
        let prims = |d: &literate_eval::sim::SweepDetail| {
            d.prims
                .iter()
                .map(|node| prims_specs_json(&self.typesetter, node, &ink))
                .collect::<Vec<_>>()
        };
        let runs: Vec<serde_json::Value> = runs
            .iter()
            .map(|r| {
                let detail = r.detail.as_ref().map(|d| {
                    serde_json::json!({
                        "prims": prims(d),
                        "frames": d.frames,
                        "tape": d.tape,
                    })
                });
                serde_json::json!({
                    "seed": r.seed,
                    "ticks": r.ticks,
                    "finished": r.finished,
                    "error": r.error,
                    "sig": r.sig,
                    "reads": r.reads,
                    "settled": r.settled,
                    "detail": detail,
                })
            })
            .collect();
        serde_json::to_string(&serde_json::json!({ "runs": runs })).map_err(err)
    }

    /// Scrub a tape: replay `tape_json` (a `sim::tape` line list)
    /// through `tick` ticks against `source` and report every node's
    /// last-drawn frame — `{nodes, labels, tick, error?, prims}` with
    /// `prims` per node in `gameFrameAt` shape. A run that raised at or
    /// before the position reports `error` and the frames it reached;
    /// page labels resolve to `source` (a `sim` card's tape is
    /// same-page by construction).
    #[wasm_bindgen(js_name = simScrub)]
    pub fn sim_scrub(
        &mut self,
        source: &str,
        tape_json: &str,
        tick: u32,
    ) -> Result<String, JsError> {
        // The session is keyed on the exact source+tape bytes: an edit
        // or a different run rebuilds it, while any scrub on the same
        // tape goes through `at`, forward resumes the drive, a repeat
        // position hits its shot cache, the rest replays fresh.
        let upto = tick as usize;
        let shot = match &mut self.scrub {
            Some((src, tj, s)) if src == source && tj == tape_json => {
                let src = src.clone();
                s.at(upto, &mut |_| Some(src.clone())).map_err(err)?
            }
            _ => {
                let lines: Vec<String> = serde_json::from_str(tape_json).map_err(err)?;
                let tape = literate_eval::sim::Tape::from_lines(&lines).map_err(err)?;
                let src = source.to_string();
                let mut s = literate_eval::sim::Scrubber::new(tape, &mut |_| Some(src.clone()))
                    .map_err(err)?;
                let shot = s.at(upto, &mut |_| Some(src.clone())).map_err(err)?;
                self.scrub = Some((src, tape_json.to_string(), s));
                shot
            }
        };
        let ink = "#1b1b1b".to_string();
        let prims: Vec<Vec<_>> = shot
            .prims
            .iter()
            .map(|node| prims_specs_json(&self.typesetter, node, &ink))
            .collect();
        serde_json::to_string(&serde_json::json!({
            "nodes": shot.nodes,
            "labels": shot.labels,
            "tick": shot.tick,
            "error": shot.error,
            "prims": prims,
        }))
        .map_err(err)
    }

    /// Greedy line-deletion shrink of `tape_json` under `goal`
    /// (`"error"` default, `"exit"`, or `"err:<substr>"`), resolving
    /// page labels to `source`. Returns `{tape}` (the shortened line
    /// list) or errors when the tape never satisfied `goal`.
    #[wasm_bindgen(js_name = simShrink)]
    pub fn sim_shrink(
        &mut self,
        source: &str,
        tape_json: &str,
        goal: Option<String>,
    ) -> Result<String, JsError> {
        let lines: Vec<String> = serde_json::from_str(tape_json).map_err(err)?;
        let src = source.to_string();
        let out = literate_eval::sim::shrink_tape(
            &lines,
            goal.as_deref().unwrap_or("error"),
            move |_| Some(src.clone()),
        )
        .map_err(err)?;
        serde_json::to_string(&serde_json::json!({ "tape": out })).map_err(err)
    }

    /// Directed exploration of a `use game` page: coverage-instrument
    /// `source`, then search input tapes (novelty beam over snapshots,
    /// then branch-distance best-first toward open outcomes or
    /// `spec.target`). Returns `explore::Explored`, the coverage report
    /// (lines, decisions with MC/DC rows, coupling, DAL summary) plus a
    /// replayable witness per newly reached item and per fault.
    /// `on_event` (optional) receives each FUZZ_WATCH JSONL line as it
    /// happens (node/commit/pick/find) so the page can paint the
    /// search's paths live while the call is still running.
    #[wasm_bindgen(js_name = exploreCov)]
    pub fn explore_cov(
        &mut self,
        source: &str,
        spec_json: &str,
        on_event: Option<js_sys::Function>,
    ) -> Result<String, JsError> {
        let spec: literate_eval::explore::Spec = serde_json::from_str(spec_json).map_err(err)?;
        let ex = match on_event {
            Some(f) => literate_eval::explore::explore_watch(
                source,
                None,
                &spec,
                Box::new(move |line: &str| {
                    let _ = f.call1(&JsValue::NULL, &JsValue::from_str(line));
                }),
            ),
            None => literate_eval::explore::explore(source, None, &spec),
        }
        .map_err(err)?;
        serde_json::to_string(&ex).map_err(err)
    }

    /// Gumbel-MCTS play of a `use game` page: sequential-halving +
    /// Gumbel-top-k root selection over `spec.actions`, deterministic
    /// rollout value from `spec.score` sample paths, `spec.terminal`
    /// paths end a rollout. Returns `mcts::Played`, the committed
    /// tape, per-move distillation targets (`pi`/`q`/`visits`), and
    /// the replayable per-frame input JSON.
    #[wasm_bindgen(js_name = mctsPlay)]
    pub fn mcts_play(&mut self, source: &str, spec_json: &str) -> Result<String, JsError> {
        let spec: literate_eval::mcts::MctsSpec = serde_json::from_str(spec_json).map_err(err)?;
        let p = literate_eval::mcts::play(source, &spec).map_err(err)?;
        serde_json::to_string(&p).map_err(err)
    }

    /// AFL++-style fuzzing of a `use game` page: coverage-instrument
    /// `source`, then run the det/havoc/splice loop over gene tapes,
    /// snapshot prefix-caching instead of a forkserver, `cov::cmp`
    /// operands as cmplog, state-signature + card + bucket oracles
    /// instead of a bare bitmap. Returns `fuzz::Fuzzed`, finds with
    /// replayable witnesses, the fault list, and a coverage report.
    #[wasm_bindgen(js_name = fuzzRun)]
    pub fn fuzz_run(&mut self, source: &str, spec_json: &str) -> Result<String, JsError> {
        let spec: literate_eval::fuzz::FuzzSpec = serde_json::from_str(spec_json).map_err(err)?;
        let z = literate_eval::fuzz::fuzz(source, None, &spec).map_err(err)?;
        serde_json::to_string(&z).map_err(err)
    }

    /// Start a resumable fuzz campaign in `slot`, the chunked sibling
    /// of `fuzzRun`: the `Fuzzer` lives in the worker and `fuzzStep`
    /// burns slices of its budget without blocking the page.
    /// `on_event` (optional) is the campaign's live `Watch` sink, it
    /// fires during this call *and* during later `fuzzStep`s, so the
    /// worker must post under whichever call is in flight.
    #[wasm_bindgen(js_name = fuzzStart)]
    pub fn fuzz_start(
        &mut self,
        slot: u32,
        source: &str,
        spec_json: &str,
        on_event: Option<js_sys::Function>,
    ) -> Result<(), JsError> {
        let spec: literate_eval::fuzz::FuzzSpec = serde_json::from_str(spec_json).map_err(err)?;
        let mut fz = if spec.nodes >= 2 {
            Fz::Sim(literate_eval::simfuzz::SimFuzzer::new(source, None, &spec).map_err(err)?)
        } else {
            Fz::Game(literate_eval::fuzz::GameFuzzer::new(source, None, &spec).map_err(err)?)
        };
        if let Some(f) = on_event {
            let sink: Box<dyn FnMut(&str)> = Box::new(move |line: &str| {
                let _ = f.call1(&JsValue::NULL, &JsValue::from_str(line));
            });
            match &mut fz {
                Fz::Sim(x) => x.watch_to(sink),
                Fz::Game(x) => x.watch_to(sink),
            }
        }
        self.fzs.insert(slot, fz);
        Ok(())
    }

    /// `fuzzStart` from a `fuzzDump` export, the corpus re-enters
    /// through deterministic replay, restoring the oracle.
    #[wasm_bindgen(js_name = fuzzResume)]
    pub fn fuzz_resume(
        &mut self,
        slot: u32,
        source: &str,
        spec_json: &str,
        export_json: &str,
        on_event: Option<js_sys::Function>,
    ) -> Result<(), JsError> {
        let spec: literate_eval::fuzz::FuzzSpec = serde_json::from_str(spec_json).map_err(err)?;
        let mut fz = if spec.nodes >= 2 {
            let x: literate_eval::fuzz::FuzzExport<String> =
                serde_json::from_str(export_json).map_err(err)?;
            Fz::Sim(
                literate_eval::simfuzz::SimFuzzer::resume(source, None, &spec, &x).map_err(err)?,
            )
        } else {
            let x: literate_eval::fuzz::FuzzExport<literate_eval::fuzz::Gene> =
                serde_json::from_str(export_json).map_err(err)?;
            Fz::Game(literate_eval::fuzz::GameFuzzer::resume(source, None, &spec, &x).map_err(err)?)
        };
        if let Some(f) = on_event {
            let sink: Box<dyn FnMut(&str)> = Box::new(move |line: &str| {
                let _ = f.call1(&JsValue::NULL, &JsValue::from_str(line));
            });
            match &mut fz {
                Fz::Sim(x) => x.watch_to(sink),
                Fz::Game(x) => x.watch_to(sink),
            }
        }
        self.fzs.insert(slot, fz);
        Ok(())
    }

    /// Run up to `evals` candidate evaluations on the slot's campaign,
    /// returns `fuzz::Chunk` (fresh finds, evals, coverage report).
    #[wasm_bindgen(js_name = fuzzStep)]
    pub fn fuzz_step(&mut self, slot: u32, evals: u32) -> Result<String, JsError> {
        let Some(f) = self.fzs.get_mut(&slot) else {
            return Err(err(format!(
                "no fuzzer in slot {slot} — call fuzzStart first"
            )));
        };
        let c = match f {
            Fz::Game(f) => f.step(evals as usize),
            Fz::Sim(f) => f.step(evals as usize),
        };
        serde_json::to_string(&c).map_err(err)
    }

    /// Serialize the slot's campaign, a `FuzzExport` that `fuzzResume`
    /// (or a fresh worker) can continue and `fuzzAbsorb` can merge
    /// into a sibling lane.
    #[wasm_bindgen(js_name = fuzzDump)]
    pub fn fuzz_dump(&mut self, slot: u32) -> Result<String, JsError> {
        let Some(f) = self.fzs.get(&slot) else {
            return Err(err(format!("no fuzzer in slot {slot}")));
        };
        match f {
            Fz::Game(f) => serde_json::to_string(&f.export()),
            Fz::Sim(f) => serde_json::to_string(&f.export()),
        }
        .map_err(err)
    }

    /// Merge a sibling lane's `fuzzDump` corpus into the slot's
    /// campaign, dedup'd silent evals, the per-lane-worker sync the
    /// sweep host drives every K evals (AFL `-M`/`-S` style).
    #[wasm_bindgen(js_name = fuzzAbsorb)]
    pub fn fuzz_absorb(&mut self, slot: u32, export_json: &str) -> Result<(), JsError> {
        let Some(f) = self.fzs.get_mut(&slot) else {
            return Err(err(format!("no fuzzer in slot {slot}")));
        };
        match f {
            Fz::Game(f) => {
                let x: literate_eval::fuzz::FuzzExport<literate_eval::fuzz::Gene> =
                    serde_json::from_str(export_json).map_err(err)?;
                f.absorb_export(&x);
            }
            Fz::Sim(f) => {
                let x: literate_eval::fuzz::FuzzExport<String> =
                    serde_json::from_str(export_json).map_err(err)?;
                f.absorb_export(&x);
            }
        }
        Ok(())
    }

    /// Drop the slot's campaign.
    #[wasm_bindgen(js_name = fuzzStop)]
    pub fn fuzz_stop(&mut self, slot: u32) {
        self.fzs.remove(&slot);
    }

    /// Coverage of the page's `check`s alone, `coverage::CovReport`.
    #[wasm_bindgen(js_name = coverageChecks)]
    pub fn coverage_checks(&mut self, source: &str) -> Result<String, JsError> {
        let (report, _) = literate_eval::coverage::run_checks(source).map_err(err)?;
        serde_json::to_string(&report).map_err(err)
    }

    /// Set the flag `game::quitting()` reports on every running session,
    /// the games' own loops decide how to exit.
    #[wasm_bindgen(js_name = gameQuit)]
    pub fn game_quit(&mut self) {
        for game in self.games.values_mut() {
            game.request_quit();
        }
    }

    /// `gameQuit` for one slot.
    #[wasm_bindgen(js_name = gameQuitAt)]
    pub fn game_quit_at(&mut self, slot: u32) {
        if let Some(game) = self.games.get_mut(&slot) {
            game.request_quit();
        }
    }

    /// Drop all running game sessions.
    #[wasm_bindgen(js_name = gameStop)]
    pub fn game_stop(&mut self) {
        self.games.clear();
        self.snaps.clear();
        self.chan_seen.clear();
    }

    /// Drop one session.
    #[wasm_bindgen(js_name = gameStopAt)]
    pub fn game_stop_at(&mut self, slot: u32) {
        self.games.remove(&slot);
        self.snaps.retain(|_, (s, _)| *s != slot);
        self.chan_seen.retain(|(s, _), _| *s != slot);
        self.rbs.remove(&slot);
    }

    // ----- world cards (3D room programs) -----

    /// Compile `source` with std + `use world` and start a persistent
    /// session for the world card, the same shape as `gameStart`, keyed
    /// by card id instead of a display slot.
    #[wasm_bindgen(js_name = worldStart)]
    pub fn world_start(&mut self, card: &str, source: &str) -> Result<String, JsError> {
        let world = literate_eval::world::World::compile(source).map_err(err)?;
        let compile_warnings = world.prog_diags();
        let fx = world.fx();
        self.worlds.insert(card.to_string(), world);
        serde_json::to_string(&serde_json::json!({
            "compileWarnings": compile_warnings,
            "fx": fx,
        }))
        .map_err(err)
    }

    /// One frame of a world card's program. `input_json` is the frame
    /// snapshot `{"dt", "px"…, "peers":…, "events":[Wv]}`; the response is
    /// `{"cmds":[WorldCmd], "lines", "finished", "steps", "error"?}`,
    /// cmds are tagged host actions (`{"kind":"spawn", "id":…}`…).
    #[wasm_bindgen(js_name = worldFrame)]
    pub fn world_frame(&mut self, card: &str, input_json: &str) -> Result<String, JsError> {
        use serde_json::json;
        let v: serde_json::Value = serde_json::from_str(input_json).map_err(err)?;
        let (input, events) = literate_eval::world::input_from_json(&v);
        let Some(world) = self.worlds.get_mut(card) else {
            return Err(err(format!(
                "no world program running for card {card} — call worldStart first"
            )));
        };
        let result = world.feed_and_frame(input, events);
        let finished = world.finished;
        let steps = world.steps;
        let lines: Vec<_> = world
            .take_lines()
            .iter()
            .map(|p| {
                json!({"line": p.line, "col": p.col, "len": p.len, "text": p.text, "warn": p.warn})
            })
            .collect();
        match result {
            Ok(cmds) => serde_json::to_string(&json!({
                "cmds": cmds,
                "lines": lines,
                "finished": finished,
                "steps": steps,
            }))
            .map_err(err),
            Err(e) => serde_json::to_string(&json!({
                "cmds": [],
                "lines": lines,
                "finished": finished,
                "steps": steps,
                "error": e,
            }))
            .map_err(err),
        }
    }

    /// `world::quitting()` goes true for one card's program.
    #[wasm_bindgen(js_name = worldQuit)]
    pub fn world_quit(&mut self, card: &str) {
        if let Some(world) = self.worlds.get_mut(card) {
            world.request_quit();
        }
    }

    /// Drop one world program (card deleted / remounted).
    #[wasm_bindgen(js_name = worldStop)]
    pub fn world_stop(&mut self, card: &str) {
        self.worlds.remove(card);
    }

    /// Checkpoint the slot's session, clone its whole state (registers,
    /// frames, the reachable heap) out of the GC arena. Returns an id for
    /// [`gameRestoreAt`]/[`gameSnapDrop`]; the host's replay panel keeps a
    /// ring of them so scrubbing backward lands on the nearest checkpoint
    /// instead of replaying the tape's prefix. Fails if a live value can't
    /// leave the heap (a `DataFrame` held mid-game).
    #[wasm_bindgen(js_name = gameSnapAt)]
    pub fn game_snap_at(&mut self, slot: u32) -> Result<u32, JsError> {
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!("no game running in slot {slot}")));
        };
        let snap = game.snapshot().map_err(err)?;
        let id = self.next_snap;
        self.next_snap += 1;
        self.snaps.insert(id, (slot, snap));
        Ok(id)
    }

    /// Rewind the slot's session to a `gameSnapAt` checkpoint, meaningful
    /// only at a frame boundary, which is where the host calls it.
    #[wasm_bindgen(js_name = gameRestoreAt)]
    pub fn game_restore_at(&mut self, slot: u32, snap: u32) -> Result<(), JsError> {
        let Some((snap_slot, stored)) = self.snaps.get(&snap) else {
            return Err(err(format!(
                "no snapshot {snap} — the session was restarted"
            )));
        };
        if *snap_slot != slot {
            return Err(err(format!(
                "snapshot {snap} belongs to slot {snap_slot}, not {slot}"
            )));
        }
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!("no game running in slot {slot}")));
        };
        game.restore(stored).map_err(err)
    }

    /// Drop a checkpoint the ring has thinned out.
    #[wasm_bindgen(js_name = gameSnapDrop)]
    pub fn game_snap_drop(&mut self, snap: u32) {
        self.snaps.remove(&snap);
    }

    /// Any session is compiled and its program hasn't ended/faulted.
    #[wasm_bindgen(js_name = gameRunning)]
    pub fn game_running(&self) -> bool {
        self.games.values().any(|g| !g.finished)
    }

    /// `DebugSession::resolve` for a running (or finished) game slot,
    /// same `{found, inspect, draw?}` JSON. A run's entry frame stays
    /// live while the game loops and survives `finished`, so a script's
    /// top-level `let`s inspect mid-game and post-mortem: `g`, then
    /// hover or double-click the name.
    #[wasm_bindgen(js_name = gameResolveAt)]
    pub fn game_resolve_at(
        &mut self,
        slot: u32,
        name: &str,
        prose_ink: Option<String>,
    ) -> Result<String, JsError> {
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!("no game running in slot {slot}")));
        };
        resolve_json(game.resolve_for_host(name), &self.typesetter, prose_ink)
    }

    /// The slot's `pc → (fn, loc)` site table — `{chunks: [{body, name,
    /// offset, locs: [[rel_ip, file, span_start, span_end]…]}]}` — fetched
    /// once per game start by the sonifier; `gameTakeTrace` ips resolve
    /// against it (owning chunk = last offset ≤ ip, then `loc_at`).
    #[wasm_bindgen(js_name = gameTraceMap)]
    pub fn game_trace_map(&mut self, slot: u32) -> Result<String, JsError> {
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!("no game running in slot {slot}")));
        };
        let chunks: Vec<_> = game
            .vm
            .trace_map()
            .iter()
            .map(|c| {
                serde_json::json!({
                    "body": c.body,
                    "name": c.name,
                    "offset": c.offset,
                    "locs": c.locs,
                })
            })
            .collect();
        // `next` is the op-fallthrough table a host needs to expand the
        // ordered paths `gameTakeTrace` returns — ops are variable
        // length, so "the op after ip" is a decode, not ip + 1.
        let next = game.vm.trace_path_next();
        serde_json::to_string(&serde_json::json!({ "chunks": chunks, "next": next })).map_err(err)
    }

    /// Start or stop the slot's ordered path recorder
    /// (`Vm::trace_path_enable`). The listen toggle turns it on; with it
    /// on, `gameTakeTrace` payloads carry the path section.
    #[wasm_bindgen(js_name = gamePathEnable)]
    pub fn game_path_enable(&mut self, slot: u32, on: bool) -> Result<(), JsError> {
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!("no game running in slot {slot}")));
        };
        game.vm.trace_path_enable(on);
        Ok(())
    }

    /// Drain the slot's execution trace since the last call, flat u32s:
    /// `[n_hits, (ip, count) × n_hits, n_calls, (caller, callee, count) ×
    /// n_calls, n_path, (path record) × n_path]`. The path is the ordered
    /// jump stream (empty until `gamePathEnable` and a drain). The
    /// sonifier feeds these per frame; drained counts are gone, so
    /// only one listener can own a slot's stream.
    #[wasm_bindgen(js_name = gameTakeTrace)]
    pub fn game_take_trace(&mut self, slot: u32) -> Result<Vec<u32>, JsError> {
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!("no game running in slot {slot}")));
        };
        let (hits, calls) = game.vm.trace_take();
        let path = game.vm.trace_path_take();
        let mut out = Vec::with_capacity(hits.len() + calls.len() + path.len() + 3);
        out.push(hits.len() as u32 / 2);
        out.extend(hits);
        out.push(calls.len() as u32 / 3);
        out.extend(calls);
        out.push(path.len() as u32);
        out.extend(path);
        Ok(out)
    }

    /// Start or stop the slot's frame-span recorder
    /// (`Vm::trace_spans_enable`), off by default: a wall-clock read
    /// per call edge is real noise. `gameTakeSpans` drains it.
    #[wasm_bindgen(js_name = gameSpansEnable)]
    pub fn game_spans_enable(&mut self, slot: u32, on: bool) -> Result<(), JsError> {
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!("no game running in slot {slot}")));
        };
        game.vm.trace_spans_enable(on);
        Ok(())
    }

    /// Drain the slot's frame spans since the last call: JSON
    /// `{dropped, spans: [[body, name, t0, dur], …]}` — `t0`/`dur` in
    /// µs on the `Instant` `gameSpansEnable` captured (the
    /// `performance.now` clock on wasm, so a host adds the
    /// `performance.now()` it read at enable and the spans align with
    /// its own timeline). `name` is the chunk's declared name.
    // r[impl app.perf.trace.eval]
    #[wasm_bindgen(js_name = gameTakeSpans)]
    pub fn game_take_spans(&mut self, slot: u32) -> Result<String, JsError> {
        let Some(game) = self.games.get_mut(&slot) else {
            return Err(err(format!("no game running in slot {slot}")));
        };
        let flat = game.vm.trace_spans_take();
        let names: HashMap<usize, String> = game
            .vm
            .trace_map()
            .into_iter()
            .map(|c| (c.body, c.name))
            .collect();
        let dropped = flat.first().copied().unwrap_or(0.0);
        let spans: Vec<_> = flat[1..]
            .chunks_exact(3)
            .map(|t| {
                let body = t[0] as usize;
                serde_json::json!([body, names.get(&body).cloned().unwrap_or_default(), t[1], t[2]])
            })
            .collect();
        serde_json::to_string(&serde_json::json!({ "dropped": dropped, "spans": spans }))
            .map_err(err)
    }
}

/// A step-through debug session over one compiled source. The wasm face
/// of [`literate_eval::Session`], which wraps `lina::Vm`'s `debug_step`
/// machinery. Structured payloads cross as JSON strings like the rest of
/// the bridge. Level 1 (replay): edits recompile and replay, not hot-swap.
///
/// `use game` sources compile fine here (the `game` library installs on
/// every eval-path compile): `feedInput` scripts what `game::input()`
/// returns, `stepFrame` runs to the next `game::yield_frame()`, and
/// `prims`/`takePrims`/`takeOut` read back what the program drew and
/// emitted, so the UI can show the world while stepping a game.
#[cfg(feature = "eval")]
#[wasm_bindgen]
pub struct DebugSession {
    session: literate_eval::Session,
    /// Lazily-created Typst renderer for `prose` prims, same lazy pattern
    /// as `PageHandle::typesetter`; wasm is single-threaded.
    typesetter: TypesetSlot,
}

#[cfg(feature = "eval")]
#[wasm_bindgen]
impl DebugSession {
    /// Compile `source` for stepping, std + `game` libs, `check` lines
    /// compile in as tests but never run on the main path. Throws a
    /// `JsError` on compile error.
    #[wasm_bindgen(constructor)]
    pub fn new(source: &str) -> Result<DebugSession, JsError> {
        Ok(DebugSession {
            session: literate_eval::Session::compile(source).map_err(err)?,
            typesetter: TypesetSlot::default(),
        })
    }

    /// The compile's lint warnings + effect footprint — `[{file, line,
    /// col, len, severity, text}]` and `[flag…]` — from the session Vm.
    #[wasm_bindgen(js_name = compileInfo)]
    pub fn compile_info(&self) -> Result<String, JsError> {
        serde_json::to_string(&serde_json::json!({
            "compileWarnings": self.session.prog_diags(),
            "fx": self.session.fx(),
        }))
        .map_err(err)
    }

    /// One bytecode op. Returns `finished`.
    pub fn step(&mut self) -> Result<bool, JsError> {
        self.session.step().map_err(err)
    }

    /// Step until the innermost frame's source line changes or the
    /// program ends, the "next line" step. Returns `finished`. Bounded
    /// (1M ops); a game loop may return `false` without having visibly
    /// moved.
    #[wasm_bindgen(js_name = stepLine)]
    pub fn step_line(&mut self) -> Result<bool, JsError> {
        self.session.step_line().map_err(err)
    }

    /// Step until the call depth drops below where it started (the callee
    /// the debugger is sitting in returned) or the program ends. At the
    /// top level there's nothing to step out of, so this runs to
    /// `finished` (bounded).
    #[wasm_bindgen(js_name = stepOut)]
    pub fn step_out(&mut self) -> Result<bool, JsError> {
        self.session.step_out().map_err(err)
    }

    /// Step until `game::yield_frame()` fires (one frame of a `use game`
    /// program) or the program ends. Non-game sources just run to
    /// `finished` (bounded).
    #[wasm_bindgen(js_name = stepFrame)]
    pub fn step_frame(&mut self) -> Result<bool, JsError> {
        self.session.step_frame().map_err(err)
    }

    /// The session's `pc → (fn, loc)` site table, same shape as
    /// `gameTraceMap`, fetched once after `new DebugSession(src)`.
    #[wasm_bindgen(js_name = traceMap)]
    pub fn trace_map(&mut self) -> Result<String, JsError> {
        let chunks: Vec<_> = self
            .session
            .trace_map()
            .iter()
            .map(|c| {
                serde_json::json!({
                    "body": c.body,
                    "name": c.name,
                    "offset": c.offset,
                    "locs": c.locs,
                })
            })
            .collect();
        let next = self.session.trace_path_next();
        serde_json::to_string(&serde_json::json!({ "chunks": chunks, "next": next })).map_err(err)
    }

    /// Start or stop the session's ordered path recorder, see
    /// `gamePathEnable`.
    #[wasm_bindgen(js_name = pathEnable)]
    pub fn path_enable(&mut self, on: bool) {
        self.session.trace_path_enable(on);
    }

    /// Drain op-hit + call-edge + ordered-path deltas since the last
    /// call, the same packed `[n_hits, …, n_calls, …, n_path, …]` u32
    /// shape as `gameTakeTrace`. Call after every step family to sonify
    /// stepping.
    #[wasm_bindgen(js_name = takeTrace)]
    pub fn take_trace(&mut self) -> Vec<u32> {
        let (hits, calls) = self.session.trace_take();
        let path = self.session.trace_path_take();
        let mut out = Vec::with_capacity(hits.len() + calls.len() + path.len() + 3);
        out.push(hits.len() as u32 / 2);
        out.extend(hits);
        out.push(calls.len() as u32 / 3);
        out.extend(calls);
        out.push(path.len() as u32);
        out.extend(path);
        out
    }

    /// Continue until the current line lands on one of `lines`,
    /// breakpoint continue, the program ends, or `budget` ops run
    /// (default 2M). Returns `{hit: number|null, finished, steps}`,
    /// `steps` is the ops *this call* burned; `hit: null` with
    /// `finished: false` means the budget bounded out, which is the
    /// normal outcome for a game loop, not an error. Steps at least one
    /// op, so continuing off a breakpoint line doesn't wedge.
    #[wasm_bindgen(js_name = runToLines)]
    pub fn run_to_lines(
        &mut self,
        lines: js_sys::Array,
        budget: Option<u32>,
    ) -> Result<String, JsError> {
        let lines: Vec<usize> = lines
            .iter()
            .filter_map(|v| v.as_f64().map(|f| f as usize))
            .collect();
        let r = self
            .session
            .run_to_lines(&lines, budget.unwrap_or(2_000_000) as u64)
            .map_err(err)?;
        serde_json::to_string(&serde_json::json!({
            "hit": r.hit,
            "finished": r.finished,
            "steps": r.ops,
        }))
        .map_err(err)
    }

    /// `runToLines` that also stops at `game::yield_frame()` boundaries
    /// — `{hit, finished, yielded, steps}` with `yielded: true` marking
    /// a frame edge: feed the next tape input there, then resume. This
    /// is the continue primitive for `use game` sessions under replay.
    #[wasm_bindgen(js_name = runToLinesYield)]
    pub fn run_to_lines_yield(
        &mut self,
        lines: js_sys::Array,
        budget: Option<u32>,
    ) -> Result<String, JsError> {
        let lines: Vec<usize> = lines
            .iter()
            .filter_map(|v| v.as_f64().map(|f| f as usize))
            .collect();
        let r = self
            .session
            .run_to_lines_yield(&lines, budget.unwrap_or(2_000_000) as u64)
            .map_err(err)?;
        serde_json::to_string(&serde_json::json!({
            "hit": r.hit,
            "finished": r.finished,
            "yielded": r.yielded,
            "steps": r.ops,
        }))
        .map_err(err)
    }

    /// 1-based source line of the top frame, `undefined` when finished
    /// or on a synthetic span.
    #[wasm_bindgen(js_name = currentLine)]
    pub fn current_line(&mut self) -> Option<u32> {
        self.session.current_line().map(|l| l as u32)
    }

    /// `{fn, line}` of the top frame, `undefined` when finished.
    #[wasm_bindgen(js_name = currentLoc)]
    pub fn current_loc(&mut self) -> Option<String> {
        let (f, line) = self.session.current_loc()?;
        serde_json::to_string(&serde_json::json!({"fn": f, "line": line})).ok()
    }

    /// Byte offset of the top frame's active op into `compiledSource()`,
    /// `undefined` when finished or synthetic. Cheap (no register
    /// capture); safe to call once per op.
    #[wasm_bindgen(js_name = currentPos)]
    pub fn current_pos(&mut self) -> Option<u32> {
        self.session.current_pos().map(|p| p as u32)
    }

    /// The source as actually compiled, what `currentPos` indexes into.
    /// Identical to the input source.
    #[wasm_bindgen(js_name = compiledSource)]
    pub fn compiled_source(&self) -> String {
        self.session.compiled().to_string()
    }

    /// `[{name, value, inspect}]`, the top frame's named locals:
    /// `value` the flat `Captured` display form, `inspect` the structural
    /// name-labeled form (struct names and fields spelled out).
    pub fn locals(&mut self) -> Result<String, JsError> {
        let locals: Vec<_> = self
            .session
            .top_locals()
            .iter()
            .map(|(name, value, inspect)| {
                serde_json::json!({"name": name, "value": value, "inspect": inspect})
            })
            .collect();
        serde_json::to_string(&locals).map_err(err)
    }

    /// `[{fn, line}]` per live call frame, entry frame first, `line` is
    /// `null` for synthetic spans.
    pub fn frames(&mut self) -> Result<String, JsError> {
        let frames: Vec<_> = self
            .session
            .stack()
            .iter()
            .map(|(f, line)| serde_json::json!({"fn": f, "line": line}))
            .collect();
        serde_json::to_string(&frames).map_err(err)
    }

    /// Hover/inspect for a top-level local:
    /// `{found: false}` or `{found: true, inspect, draw?}`, `inspect` is
    /// the `draw`-method result's inspect text when the value drew itself
    /// (with `draw` carrying the same `VectorObjectSpec` JSON `liveDraws`
    /// emits, each with a `node` label), else the plain to-string
    /// fallback. `prose_ink` is the hex fill for `prose` prims, as in
    /// `liveDrawsSource`.
    pub fn resolve(&mut self, name: &str, prose_ink: Option<String>) -> Result<String, JsError> {
        resolve_json(
            self.session.resolve_for_host(name),
            &self.typesetter,
            prose_ink,
        )
    }

    /// Set the `game` fixture's input, a `use game` source under the
    /// debugger sees it on its next `game::input()`/`game::events()` call.
    /// `input_json` is the same shape `gameFrame` takes:
    /// `{held: [key…], mouseX, mouseY, mouseDown, dt, events: […], pads: […]}`.
    /// Doesn't clear pending `out` effects, `takeOut` drains those.
    #[wasm_bindgen(js_name = feedInput)]
    pub fn feed_input(&mut self, input_json: &str) -> Result<(), JsError> {
        let v: serde_json::Value = serde_json::from_str(input_json).map_err(err)?;
        let (input, events) = literate_eval::game::input_from_json(&v);
        self.session.feed_input(input, events);
        Ok(())
    }

    /// `[spec…]` — the `DrawPrim`s buffered since the last `takePrims`,
    /// in the same spec shape as `gameFrame`'s `prims`. Peek; doesn't
    /// drain. `prose_ink` is the hex fill for `prose` prims.
    pub fn prims(&mut self, prose_ink: Option<String>) -> Result<String, JsError> {
        let ink = prose_ink.unwrap_or_else(|| "#1b1b1b".to_string());
        let prims = prims_specs_json(&self.typesetter, &self.session.prims(), &ink);
        serde_json::to_string(&prims).map_err(err)
    }

    /// [`prims`] but drains the buffer, call once per rendered frame so
    /// the world can't accumulate stale draws.
    #[wasm_bindgen(js_name = takePrims)]
    pub fn take_prims(&mut self, prose_ink: Option<String>) -> Result<String, JsError> {
        let ink = prose_ink.unwrap_or_else(|| "#1b1b1b".to_string());
        let prims = prims_specs_json(&self.typesetter, &self.session.take_prims(), &ink);
        serde_json::to_string(&prims).map_err(err)
    }

    /// One-shot effects emitted since the last drain, same JSON shape as
    /// `gameFrame`'s `out` (`{kind: "sfx"|"sample"|"sample_note"|"burst"|
    /// "link"|"back", …}`).
    #[wasm_bindgen(js_name = takeOut)]
    pub fn take_out(&mut self) -> Result<String, JsError> {
        let out: Vec<_> = self
            .session
            .take_out()
            .iter()
            .map(literate_eval::game::out_json)
            .collect();
        serde_json::to_string(&out).map_err(err)
    }

    /// Set the flag `game::quitting()` reports, a `use game` program's
    /// own loop decides whether to exit (same as `gameQuit`).
    #[wasm_bindgen(js_name = gameQuit)]
    pub fn game_quit(&mut self) {
        self.session.request_quit();
    }

    /// Whether the program hit `game::yield_frame()` since `stepFrame`
    /// last cleared it, a `use game` session paused at a frame boundary.
    #[wasm_bindgen(getter, js_name = gameYielded)]
    pub fn game_yielded(&mut self) -> bool {
        self.session.game_yielded()
    }

    /// The program ran to completion (or faulted mid-step, the `step`
    /// that raised throws, then `finished` reads true).
    #[wasm_bindgen(getter)]
    pub fn finished(&self) -> bool {
        self.session.finished
    }

    /// Total bytecode ops executed.
    #[wasm_bindgen(getter)]
    pub fn steps(&self) -> f64 {
        self.session.steps as f64
    }

    /// Source-level summary of what the last `step` did,
    /// `"call f · x=1 · return"` style, `""` when nothing changed.
    #[wasm_bindgen(getter, js_name = lastEvents)]
    pub fn last_events(&self) -> String {
        self.session.last_events.clone()
    }

    /// One-line status: `step N  fn:line  x=1 …` plus last events.
    #[wasm_bindgen(js_name = describeTop)]
    pub fn describe_top(&mut self) -> String {
        self.session.describe_top()
    }

    /// Multi-line panel text: step/fn/line, named locals, then each
    /// local's `.draw` scene line when it has one.
    #[wasm_bindgen(js_name = inspectOverlay)]
    pub fn inspect_overlay(&mut self) -> String {
        self.session.inspect_overlay()
    }

    /// The display source with the current line prefixed `>>> `.
    #[wasm_bindgen(js_name = sourceWithHighlight)]
    pub fn source_with_highlight(&mut self) -> String {
        self.session.source_with_highlight()
    }
}

/// Push a font blob (TTF/OTF/TTC) into this instance's typesetters,
/// present and future. Returns the number of faces parsed. The web host
/// uses it for the on-demand full-font pack: the binary ships only the
/// faces prose defaults can select, the rest fetch+inject on a checkbox.
#[cfg(feature = "typeset")]
#[wasm_bindgen(js_name = typesetAddFont)]
pub fn typeset_add_font(data: &[u8]) -> u32 {
    let n = literate_typeset::inject_font(data.to_vec()) as u32;
    if n > 0 {
        // New faces change what `prose_spec` bakes for the same key,
        // the memo can't tell, so it has to go.
        PROSE_CACHE.with(|c| c.borrow_mut().clear());
    }
    n
}

/// Register a runtime Typst package (`spec` like `@preview/gribouille:0.11.0`,
/// `files_json` as `{relPath: base64}`) into this module's typesetter.
#[cfg(feature = "typeset")]
#[wasm_bindgen(js_name = typesetAddPackage)]
pub fn typeset_add_package(spec: &str, files_json: &str) -> Result<u32, JsError> {
    let map = literate_typeset::wire::files_from_json(files_json).map_err(|e| JsError::new(&e))?;
    let n = literate_typeset::inject_package_files(spec, map) as u32;
    if n > 0 {
        PROSE_CACHE.with(|c| c.borrow_mut().clear());
    }
    Ok(n)
}

/// Register a single file of a runtime Typst package into this module's typesetter.
#[cfg(feature = "typeset")]
#[wasm_bindgen(js_name = typesetAddPackageFile)]
pub fn typeset_add_package_file(spec: &str, rel_path: &str, data: &[u8]) -> u32 {
    literate_typeset::inject_package_file(spec, rel_path, data.to_vec());
    PROSE_CACHE.with(|c| c.borrow_mut().clear());
    1
}

/// The wasm face of [`literate_eval::repl::Repl`]. The persistent
/// scratch session behind a `repl` card. `eval` returns JSON
/// `{out, err, committed}`; the card stores only the inputs and re-feeds
/// them into a fresh session if the worker restarts.
#[cfg(feature = "eval")]
#[wasm_bindgen]
pub struct ReplSession {
    repl: literate_eval::repl::Repl,
    /// An eval parked on a `ws::call` request: `eval_begin` leaves it
    /// here when it returns `{pending}` and `eval_fulfill` resumes it
    /// with the body's dispatch answer.
    pump: Option<literate_eval::repl::EvalPump>,
}

#[cfg(feature = "eval")]
#[wasm_bindgen]
impl ReplSession {
    #[wasm_bindgen(constructor)]
    pub fn new() -> ReplSession {
        ReplSession {
            repl: literate_eval::repl::Repl::new(),
            pump: None,
        }
    }

    /// Eval one input line: `{out, err, committed}`, `out` is just this
    /// input's prints + value echo, `err` a rendered diagnostic when the
    /// input didn't take.
    pub fn eval(&mut self, input: &str) -> Result<String, JsError> {
        let r = self.repl.eval(input);
        serde_json::to_string(&serde_json::json!({
            "out": r.out,
            "err": r.err,
            "committed": r.committed,
            // ops this input cost past the transcript replay (check.ops)
            "ops": r.ops,
        }))
        .map_err(err)
    }

    /// `eval` with `game::quitting()` pre-set, for replaying a game
    /// page's concat (`model-gen` cards): its `game_loop` tail exits
    /// immediately instead of suspending the session at a yield.
    pub fn eval_quiet_game(&mut self, input: &str) -> Result<String, JsError> {
        let r = self.repl.eval_quiet_game(input);
        serde_json::to_string(&serde_json::json!({
            "out": r.out,
            "err": r.err,
            "committed": r.committed,
            "ops": r.ops,
        }))
        .map_err(err)
    }

    /// The inputs that ran clean, what a UI replays into a new session
    /// to rebuild state.
    #[wasm_bindgen(getter)]
    pub fn transcript(&self) -> String {
        self.repl.transcript().to_string()
    }

    // r[impl app.console.ws]
    // r[impl app.console.caps]
    /// `eval` split at the `ws::call` boundary: returns the same
    /// `{out, err, committed, ops}` result when the input finishes, or
    /// `{pending: {op, args}}` when a ws request parks the program.
    /// The host dispatches `pending` under its own session and resumes
    /// the eval with `eval_fulfill`. A parked pump left over from an
    /// abandoned call is dropped — its transcript never committed, so
    /// the new input begins on clean state.
    pub fn eval_begin(&mut self, input: &str) -> Result<String, JsError> {
        self.pump = None;
        match self.repl.begin(input, false) {
            Err(out) => out_json(&out),
            Ok(pump) => {
                self.pump = Some(pump);
                self.pump_step_json()
            }
        }
    }

    /// Resume the parked eval with the body's answer to its request,
    /// then the same contract as `eval_begin` — another `{pending}`
    /// when the program's next `ws::call` parks.
    pub fn eval_fulfill(&mut self, receipt_json: &str) -> Result<String, JsError> {
        let receipt: serde_json::Value = serde_json::from_str(receipt_json).map_err(err)?;
        let Some(pump) = &mut self.pump else {
            return out_json(&literate_eval::repl::ReplOut {
                out: String::new(),
                err: Some("no ws request is parked".to_string()),
                committed: false,
                ops: 0,
            });
        };
        pump.fulfill_ws(receipt);
        self.pump_step_json()
    }
}

#[cfg(feature = "eval")]
impl ReplSession {
    /// Drive the parked pump to done, fault, or the next ws request.
    /// A non-ws pause (`yield_frame`) steps straight through.
    fn pump_step_json(&mut self) -> Result<String, JsError> {
        loop {
            let pump = self.pump.as_mut().expect("pump parked");
            match pump.step() {
                Err(e) => {
                    let pump = self.pump.take().expect("pump parked");
                    return out_json(&self.repl.finish(pump, Err(e)));
                }
                Ok(true) => {
                    let pump = self.pump.take().expect("pump parked");
                    return out_json(&self.repl.finish(pump, Ok(())));
                }
                Ok(false) => {
                    if let Some(request) = pump.take_ws() {
                        return serde_json::to_string(&serde_json::json!({
                            "pending": request,
                        }))
                        .map_err(err);
                    }
                }
            }
        }
    }
}

/// A `ReplOut` as the `eval` JSON shape.
#[cfg(feature = "eval")]
fn out_json(r: &literate_eval::repl::ReplOut) -> Result<String, JsError> {
    serde_json::to_string(&serde_json::json!({
        "out": r.out,
        "err": r.err,
        "committed": r.committed,
        "ops": r.ops,
    }))
    .map_err(err)
}

/// Parse the input JSON `gameFrame`/`feedInput` share,
/// `{held, mouseX, mouseY, mouseDown, dt, events, pads}`. Into
/// `Input` + `Vec<Ev>`. Hand-rolled: the eval types derive `LinaStruct`,
/// not serde.
/// One `GameOut` as the JSON `gameFrame`'s `out` array carries.
/// The `{found, inspect, draw?}` JSON a `resolve`/`gameResolveAt` call
/// returns, `draw` carries the same `VectorObjectSpec` shape
/// `liveDraws` emits, each spec with a `node` label.
#[cfg(feature = "eval")]
fn resolve_json(
    resolved: Option<(String, Vec<literate_eval::LivePrim>)>,
    typesetter: &TypesetSlot,
    prose_ink: Option<String>,
) -> Result<String, JsError> {
    use serde_json::json;
    let Some((inspect, prims)) = resolved else {
        return serde_json::to_string(&json!({"found": false})).map_err(err);
    };
    let mut out = json!({"found": true, "inspect": inspect});
    if !prims.is_empty() {
        let ink = prose_ink.unwrap_or_else(|| "#1b1b1b".to_string());
        out["draw"] = json!(live_specs_json(typesetter, &prims, &ink));
    }
    serde_json::to_string(&out).map_err(err)
}

/// Marshal an [`Inspect`] env value to plain JSON — env values for the
/// Typst prelude splice, check operands for `runChecks`. The mapping
/// itself lives in [`literate_eval::inspect_json`] so `host::report`
/// and the page emit the identical shape.
#[cfg(feature = "eval")]
fn inspect_json(v: &literate_eval::Inspect) -> serde_json::Value {
    literate_eval::inspect_json(v)
}

#[cfg(feature = "eval")]
thread_local! {
    /// The one open declarative drag (wasm is single-threaded; a page drags
    /// one region at a time), `dragStart` opens it with a fresh `tok`,
    /// `dragEnd`/`dragCancel` close it only for that `tok`, so a stale
    /// gesture's late cancel can't kill a newer press's session.
    static DRAG: std::cell::RefCell<Option<(u64, literate_eval::drag::DragSession)>> =
        const { std::cell::RefCell::new(None) };
    static DRAG_TOK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// A `LitEv` JSON object (`{on, kind, x, y, dx, dy, bake?}`) as the scalar
/// field bag `respond_source`/`drag_start` take.
#[cfg(feature = "eval")]
fn ev_fields(ev: &str) -> Vec<(String, literate_eval::ArgVal)> {
    use literate_eval::ArgVal;
    serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(ev)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(k, v)| {
            let v = match v {
                serde_json::Value::Null => ArgVal::Null,
                serde_json::Value::Bool(b) => ArgVal::Bool(b),
                serde_json::Value::Number(n) => n
                    .as_i64()
                    .map(ArgVal::Int)
                    .or_else(|| n.as_f64().map(ArgVal::Float))?,
                serde_json::Value::String(s) => ArgVal::Str(s),
                _ => return None,
            };
            Some((k, v))
        })
        .collect()
}

#[cfg(feature = "eval")]
fn poke_json(h: &literate_eval::drag::PokeRect) -> serde_json::Value {
    let mut j = serde_json::json!({ "x": h.x, "y": h.y, "w": h.w, "h": h.h, "at": h.at, "n": h.n });
    if let Some(m) = h.tf {
        j["transform"] = serde_json::json!(m);
    }
    j
}

/// A `DrawPrim` run as spec JSON with `tf` brackets stamped onto their
/// covered specs' `transform` — see [`literate_eval::stamp_tfs`].
#[cfg(feature = "eval")]
fn prims_specs_json(
    typesetter: &TypesetSlot,
    prims: &[literate_eval::DrawPrim],
    prose_ink: &str,
) -> Vec<serde_json::Value> {
    let mut specs: Vec<_> = prims
        .iter()
        .map(|p| prim_spec(typesetter, p, prose_ink))
        .collect();
    literate_eval::stamp_tfs(&mut specs);
    specs
}

/// [`prims_specs_json`] for `LivePrim`s, each spec also carrying the
/// producing node's `node` label.
#[cfg(feature = "eval")]
fn live_specs_json(
    typesetter: &TypesetSlot,
    prims: &[literate_eval::LivePrim],
    prose_ink: &str,
) -> Vec<serde_json::Value> {
    let mut specs: Vec<_> = prims
        .iter()
        .map(|lp| {
            let mut spec = prim_spec(typesetter, &lp.prim, prose_ink);
            spec["node"] = serde_json::json!(lp.node);
            spec
        })
        .collect();
    literate_eval::stamp_tfs(&mut specs);
    specs
}

/// Map one [`literate_eval::DrawPrim`] to a `VectorObjectSpec` JSON for darkly's
/// `set_vector_objects`. Shared by `liveDraws*` scenes, `gameFrame`, and
/// `DebugSession`'s prim views — `typesetter` is the caller's lazily-created
/// Typst renderer (only `Prose` prims touch it). `Prose`/`Table` are the
/// host-typeset kinds handled here; every other prim goes through
/// [`literate_eval::game::prim_json`] so a native session's `frame_json`
/// emits the identical wire shape.
#[cfg(feature = "eval")]
fn prim_spec(
    typesetter: &TypesetSlot,
    prim: &literate_eval::DrawPrim,
    prose_ink: &str,
) -> serde_json::Value {
    use literate_eval::DrawPrim;
    use serde_json::json;
    match prim {
        DrawPrim::Prose {
            x,
            y,
            w,
            markup,
            alpha,
        } => {
            let mut v = prose_spec(typesetter, *x, *y, *w, markup, prose_ink);
            if let Some(a) = alpha {
                v["alpha"] = json!(a);
            }
            v
        }
        DrawPrim::Table {
            markup,
            w,
            cols,
            rows,
            dropped,
        } => {
            // a document page takes the rows as data; a probe run does too (it only compares);
            // everything else gets the typeset bitmap, as before
            let as_rows = json!({"kind": "table", "x": 0.0, "y": 0.0, "w": w, "cols": cols, "rows": rows, "dropped": dropped});
            if TABLES.with(|t| t.get()) || PROBE.with(|p| p.get()) || table_too_big(typesetter, *w, markup, prose_ink) {
                as_rows
            } else {
                prose_spec(typesetter, 0.0, 0.0, *w, markup, prose_ink)
            }
        }
        _ => literate_eval::game::prim_json(prim),
    }
}

/// The most pixels a table's bitmap may have: 4M, a 16 MB RGBA bake
/// and about 21 MB of base64 in the report.
#[cfg(feature = "eval")]
const TABLE_MAX_PX: f64 = 4_000_000.0;

/// True when a table's bitmap would pass `TABLE_MAX_PX`; the table then
/// goes out as rows, which a pinned picture draws as an HTML table.
/// A wide frame with long cells baked at the full supersample came to
/// hundreds of MB of report per table. Six of them on one page passed
/// the eval worker's wasm memory and the browser's longest string.
// r[impl program.picture.table-budget]
#[cfg(all(feature = "eval", feature = "typeset"))]
fn table_too_big(typesetter: &TypesetSlot, w: Option<f64>, markup: &str, ink: &str) -> bool {
    let ppp = literate_typeset::PIXELS_PER_UNIT as f64;
    match with_typesetter(typesetter, |ts| ts.measure(markup, w.unwrap_or(280.0), ink)) {
        Ok(Some((w_pt, h_pt))) => w_pt * ppp * h_pt * ppp > TABLE_MAX_PX,
        _ => false,
    }
}

#[cfg(all(feature = "eval", not(feature = "typeset")))]
fn table_too_big(_typesetter: &TypesetSlot, _w: Option<f64>, _markup: &str, _ink: &str) -> bool {
    false
}

thread_local! {
    /// While set, prose prims are reported as markup, not typeset (see `liveProbeSource`).
    #[cfg(feature = "eval")]
    static PROBE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// While set, dataframe tables are reported as rows (see `liveDrawsSource`'s third argument).
    #[cfg(feature = "eval")]
    static TABLES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Typeset results by (width, ink, markup): a table that didn't change between two live
    /// runs (most of them, on a tweak) is not laid out again.
    #[cfg(any(feature = "eval", feature = "typeset"))]
    static PROSE_CACHE: std::cell::RefCell<HashMap<String, serde_json::Value>> =
        std::cell::RefCell::new(HashMap::new());
}

/// Rasterize a `prose` prim's markup into an `image` spec. The same
/// supersample the native host uses, so both draw the block at the same
/// display size. A Typst error becomes a small `text` spec instead, so
/// a broken block still lands on the page.
/// Lite build, no Typst in this module. The spec carries the markup
/// the DOM overlay already re-bakes at display resolution; canvas-only
/// consumers (bot overlay, portal paint) pull a `proseBake` bitmap.
#[cfg(all(feature = "eval", not(feature = "typeset")))]
fn prose_spec_uncached(
    _typesetter: &TypesetSlot,
    x: f64,
    y: f64,
    w: Option<f64>,
    markup: &str,
    _ink: &str,
) -> serde_json::Value {
    serde_json::json!({"kind": "prose", "x": x, "y": y, "w": w, "markup": markup})
}

#[cfg(feature = "eval")]
fn prose_spec(
    typesetter: &TypesetSlot,
    x: f64,
    y: f64,
    w: Option<f64>,
    markup: &str,
    ink: &str,
) -> serde_json::Value {
    use serde_json::json;
    if PROBE.with(|p| p.get()) {
        return json!({"kind": "prose", "x": x, "y": y, "w": w, "markup": markup});
    }
    let key = format!("{:?}|{ink}|{markup}", w);
    if let Some(hit) = PROSE_CACHE.with(|c| c.borrow().get(&key).cloned()) {
        let mut hit = hit;
        hit["x"] = json!(x);
        hit["y"] = json!(y);
        return hit;
    }
    let spec = prose_spec_uncached(typesetter, x, y, w, markup, ink);
    // Clone before the borrow: under panic=abort an allocation that
    // traps while the `RefMut` is held leaves the cache borrowed, and
    // every later bake fails "already borrowed".
    let kept = spec.clone();
    PROSE_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 48 {
            c.clear();
        }
        c.insert(key, kept);
    });
    spec
}

#[cfg(all(feature = "eval", feature = "typeset"))]
fn prose_spec_uncached(
    typesetter: &TypesetSlot,
    x: f64,
    y: f64,
    w: Option<f64>,
    markup: &str,
    ink: &str,
) -> serde_json::Value {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use serde_json::json;
    let ppp = literate_typeset::PIXELS_PER_UNIT as f64;
    match with_typesetter(typesetter, |ts| {
        ts.render(markup, w.unwrap_or(280.0), ppp as f32, ink)
    }) {
        Ok(Some(r)) => json!({
            "kind": "image",
            "x": x, "y": y,
            "w": r.width as f64 / r.ppp as f64, "h": r.height as f64 / r.ppp as f64,
            "px_w": r.width, "px_h": r.height,
            "data": STANDARD.encode(&r.rgba),
            // The source markup rides along so a caller that can typeset
            // at display resolution (the web host's DOM overlay) can
            // carve the prim off the layer's fixed raster; consumers
            // that can't (bake, game canvas) draw `data` as always.
            "markup": markup,
        }),
        // Typst error or empty output: a quiet label where it would be.
        other => {
            let msg = match other {
                Ok(None) => "empty typeset output".to_string(),
                Err(e) => e,
                Ok(Some(_)) => unreachable!(),
            };
            json!({
                "kind": "text", "x": x, "y": y,
                "text": format!("typst: {}", msg.lines().next().unwrap_or(&msg)),
                "size": 11, "fill": [200, 80, 80, 255],
            })
        }
    }
}

/// Parse the surroundings JSON `gameStartAt` takes into a [`GameEnv`]
/// — hand-rolled like the `gameFrame` input parse, no serde on the
/// eval types.
#[cfg(feature = "eval")]
fn game_env(env_json: &str) -> Result<literate_eval::game::GameEnv, JsError> {
    let v: serde_json::Value = serde_json::from_str(env_json).map_err(err)?;
    Ok(literate_eval::game::GameEnv::from_json(&v))
}

impl Default for PageHandle {
    fn default() -> Self {
        Self::new().expect("Page::new")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tiled display multiplexes sessions over slots: each compiles
    /// and steps independently, `gameStop` drains them all.
    #[cfg(feature = "eval")]
    #[test]
    fn game_slots() -> Result<(), JsError> {
        let mut h = PageHandle::new()?;
        let src = r##"use game;
while !game::quitting() {
    let inp = game::input();
    game::rect(60.0px, 60.0px, 120.0px, 80.0px, "#3388ff", "", 0.0px);
    game::yield_frame();
}"##;
        h.game_start_at(0, src, None)?;
        h.game_start_at(3, src, None)?;
        assert_eq!(h.game_slots().as_slice(), &[0, 3]);
        let input =
            r#"{"held":[],"mouseX":0.0,"mouseY":0.0,"mouseDown":false,"dt":0.016,"events":[]}"#;
        let rep: serde_json::Value =
            serde_json::from_str(&h.game_frame_at(3, input, None)?).map_err(err)?;
        assert_eq!(rep["finished"], false);
        assert!(!rep["prims"].as_array().is_none_or(|a| a.is_empty()));
        h.game_stop_at(3);
        assert_eq!(h.game_slots().as_slice(), &[0]);
        h.game_stop();
        assert!(!h.game_running());
        Ok(())
    }

    /// `game_env` lifts `fps`/`pack` off the surroundings JSON and the
    /// frame rep reports the declared cadence. 0 when undeclared.
    #[cfg(feature = "eval")]
    #[test]
    fn game_env_fps_pack_and_frame_rep() -> Result<(), JsError> {
        let env = game_env(r#"{"fps":30,"pack":{"name":"maze","lv":[1,2]}}"#)?;
        assert_eq!(env.fps, Some(30.0));
        assert!(env.pack.is_some());
        // nonpositive/zero fps isn't a declaration
        assert_eq!(game_env(r#"{"fps":0}"#)?.fps, None);

        let mut h = PageHandle::new()?;
        h.game_start_at(
            0,
            "use game;\nwhile !game::quitting() { game::yield_frame(); }",
            Some(r#"{"fps":30}"#.into()),
        )?;
        let rep: serde_json::Value =
            serde_json::from_str(&h.game_frame_at(0, r#"{"events":[]}"#, None)?).map_err(err)?;
        assert_eq!(rep["fps"], 30.0);
        Ok(())
    }

    /// `use host` drivers: the `host` input block feeds `host::*`
    /// queries, and `host::*` commands serialize onto `out`.
    #[cfg(feature = "eval")]
    #[test]
    fn game_host_roundtrip() -> Result<(), JsError> {
        let mut h = PageHandle::new()?;
        let src = r#"use game;
use host;
while !game::quitting() {
    if host::page() == "help" && host::game_on() {
        host::say("on help");
        host::press("escape");
        host::go("keys");
        host::focus(2);
        host::spot(-1);
        host::insert("x");
        game::quit();
    }
    game::yield_frame();
}"#;
        h.game_start_at(0, src, None)?;
        let input = r#"{"held":[],"mouseX":0.0,"mouseY":0.0,"mouseDown":false,"dt":0.016,"events":[],"host":{"page":"help","mode":"edit","cards":3,"focused":2,"gameOn":true}}"#;
        let rep: serde_json::Value =
            serde_json::from_str(&h.game_frame_at(0, input, None)?).map_err(err)?;
        let kinds: Vec<&str> = rep["out"]
            .as_array()
            .unwrap()
            .iter()
            .map(|fx| fx["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["say", "press", "go", "focus", "spot", "insert"]);
        assert_eq!(rep["out"][2]["page"], "keys");
        assert_eq!(rep["out"][3]["index"], 2);
        // A missing `host` block reads as empty strings / -1 / false.
        let rep: serde_json::Value =
            serde_json::from_str(&h.game_frame_at(0, r#"{"held":[],"dt":0.016}"#, None)?)
                .map_err(err)?;
        assert_eq!(rep["out"].as_array().map(|a| a.len()), Some(0));
        Ok(())
    }

    /// A trapped render must not wedge the typesetter slot: under wasm's
    /// panic=abort the `RefMut` never drops and every later typeset fails
    /// "already mutably borrowed", prose broken for the worker's life.
    /// `with_typesetter` takes the value out before rendering, so a panic
    /// leaves `None` and the next call rebuilds, self-healing.
    #[cfg(feature = "typeset")]
    #[test]
    fn trapped_typeset_render_self_heals() {
        let slot: TypesetSlot = std::cell::RefCell::new(None);
        with_typesetter(&slot, |_| {});
        assert!(slot.borrow().is_some());
        let trapped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            with_typesetter(&slot, |_| panic!("render trapped"));
        }));
        assert!(trapped.is_err());
        assert!(slot.borrow().is_none());
        with_typesetter(&slot, |_| {});
        assert!(slot.borrow().is_some());
    }
}

// r[impl lina.array.resident]
#[cfg(feature = "eval")]
#[wasm_bindgen]
pub struct ColumnVm(literate_eval::repl::ColumnVm);

#[cfg(feature = "eval")]
#[wasm_bindgen]
impl ColumnVm {
    #[wasm_bindgen(constructor)]
    pub fn new(source: &str) -> Result<ColumnVm, JsError> {
        literate_eval::repl::column_vm(source).map(ColumnVm).map_err(err)
    }

    pub fn invoke(&mut self, name: &str) -> Result<(), JsError> {
        self.0.invoke(name).map_err(err)
    }

    pub fn snapshot(&mut self, name: &str, kind: &str) -> Result<String, JsError> {
        let (id, length) = self.0.snapshot(name, kind).map_err(err)?;
        Ok(serde_json::json!({"id": id.to_string(), "length": length}).to_string())
    }

    pub fn bytes(&self, id: &str) -> Result<Vec<u8>, JsError> {
        self.0.bytes(id.parse::<u64>().map_err(err)?)
            .map(<[u8]>::to_vec).ok_or_else(|| err("unknown column generation"))
    }
}
