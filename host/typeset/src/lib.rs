//! Typeset prose/math for the literate page: Typst markup in, RGBA pixels
//! out. Ported from `hwr-app`'s `typst_preview.rs`. A minimal `World`
//! (one in-memory source file, embedded fonts), `typst::compile` to a
//! `PagedDocument`, `typst_render` to a pixmap.
//!
//! Rendering is synchronous and CPU-only, so the same code runs native and
//! wasm32. Compiles take ~100ms warm (font loading dominates the first
//! call), so callers should memoize on the markup string rather than render
//! per frame.

use std::collections::{HashMap, HashSet};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::sync::Mutex;

use typst::diag::{FileError, FileResult, PackageError, Warned};
use typst::foundations::{Bytes, Datetime, Duration, Label};
use typst::introspection::{Introspector, MetadataElem};
use typst::utils::PicoStr;
use typst::layout::{Abs, Frame, FrameItem, GroupItem, Point, Rect, Size, Transform};
use typst::model::Destination;
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_layout::{Page, PagedDocument};

mod fonts;
pub mod memex;
pub mod metrics;
mod packages;

pub use fonts::inject_font;
#[cfg(not(target_arch = "wasm32"))]
pub use fonts::set_system_fonts;
pub use metrics::{extract_metrics, font_metrics_json, normalize, FontMetrics, Normalization};
pub use packages::{has_injected_package, inject_package_file, inject_package_files, PackageStore};
pub mod wire;

/// Largest pixmap edge we'll hand back; bigger renders are downscaled so a
/// runaway equation can't blow the layer texture budget. 16K keeps a deep
/// zoom's ppp-8 bake at full density for cells up to ~2000pt wide. Canvas
/// elements (not textures) composite these, and every browser in the matrix
/// takes a 16K canvas.
const MAX_EDGE: u32 = 16384;

/// Render scale shared by every host: prose rasters at 4 px per page unit,
/// displayed back at 1/4. Crisp under camera zoom without huge bitmaps.
pub const PIXELS_PER_UNIT: f32 = 4.0;

/// A `#link()` destination plus its hit region, in *bitmap pixels*. The
/// same coordinate space as `Render`'s `width`/`height`, so a host scales
/// it exactly like the image. `typst_render` discards link metadata when
/// it rasterizes; we walk the compiled frame ourselves before that.
///
/// For a *sliced* render (`Render::y0 > 0` or `height < doc_h`) the
/// coordinates are **document-space** (measured from the document's top,
/// not the pixmap's) so a host positions them identically for both kinds.
#[derive(Debug)]
pub struct RenderLink {
    pub dest: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// One rendered page of typeset output as SVG text. The glyph runs are
/// path outlines, so the result scales losslessly under a host's view
/// transform. All geometry (`w_pt`/`h_pt`, `links`, `baseline`) is in
/// *document points*; a host maps pt to its own units once and never
/// re-typesets for zoom.
pub struct SvgRender {
    /// `<svg …>` with `viewBox="0 0 w_pt h_pt"`, standalone document.
    pub svg: String,
    pub w_pt: f64,
    pub h_pt: f64,
    /// `#link()` hit regions in document pt, typst-svg drops link
    /// metadata from the markup, so the host overlays them itself.
    pub links: Vec<RenderLink>,
    /// First line's baseline in document pt from the frame top, see
    /// `Render::baseline`.
    pub baseline: Option<f32>,
    /// The label probe as JSON, see `Render::labels`.
    pub labels: Option<String>,
}

/// One rendered page of typeset output, straight-alpha RGBA.
pub struct Render {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// The pixels-per-point actually rendered, the request when it fits
    /// the pixel budget and edge cap, lower when the document was
    /// downscaled by either.
    pub ppp: f32,
    /// `#link()` hit regions, empty when the markup has no links.
    pub links: Vec<RenderLink>,
    /// Y of the first line's text baseline, in *bitmap pixels* like
    /// `links`. `FrameItem::Text` positions sit on the baseline, so a
    /// host anchoring a render at a baseline (canvas texts' `y` origin)
    /// reads it instead of estimating a descent. `None` for a page with
    /// no text (an image-only render). Document-space bitmap pixels, so
    /// a sliced render reports the same value as a full one.
    pub baseline: Option<f32>,
    /// Document top covered by this pixmap, in bitmap pixels: `0` for a
    /// full render, `>0` for a `render_slice` window. The pixmap's own
    /// row 0 sits at `y0` in the document.
    pub y0: u32,
    /// The document's full height in effective bitmap pixels, `height`
    /// for a full render, larger for a slice. Lets a host size the cell
    /// from a partial bake exactly like a whole one.
    pub doc_h: u32,
    /// What this bake numbers, as JSON: `labels` (name, kind,
    /// supplement, number), `counts` (numbered equations and figures
    /// by kind) and `heads` (heading levels in order). A host chains
    /// the counts across cards so numbering runs page-wide, and hands
    /// each card the other cards' labels (`LABEL_PROBE`).
    pub labels: Option<String>,
}

/// Font bundle + entry point. `Fonts` is cheap to share (`FontBook` clones
/// are refcounted) but the initial search is the expensive step, so callers
/// create one `Typesetter` and keep it.
pub struct Typesetter {
    fonts: fonts::FontSet,
    /// The `inject_font` generation `fonts` was built at, a host pushing
    /// faces in after this typesetter exists (the full-font pack) bumps
    /// the generation, and the next render rebuilds the book.
    font_gen: u64,
    /// Instance-local runtime Typst packages (e.g. loaded from disk on native).
    packages: PackageStore,
    /// Snapshot of thread-local `inject_package_*` packages.
    injected_packages: PackageStore,
    pkg_gen: u64,
    /// Parsed `Source` cache for package files so multi-pass introspection
    /// (`pinit`) and repeat edits do not re-parse hundreds of package `.typ`
    /// files on every compile.
    source_cache: Mutex<HashMap<FileId, Source>>,
}

impl Default for Typesetter {
    fn default() -> Self {
        Self::new()
    }
}

impl Typesetter {
    pub fn new() -> Self {
        let (fonts, font_gen) = fonts::build();
        let (injected_packages, pkg_gen) = packages::snapshot();
        Self {
            fonts,
            font_gen,
            packages: PackageStore::new(),
            injected_packages,
            pkg_gen,
            source_cache: Mutex::new(HashMap::new()),
        }
    }

    fn sync_runtime(&mut self) {
        if self.font_gen != fonts::generation() {
            let (fonts, gen) = fonts::build();
            self.fonts = fonts;
            self.font_gen = gen;
        }
        if self.pkg_gen != packages::generation() {
            let (injected, gen) = packages::snapshot();
            self.injected_packages = injected;
            self.pkg_gen = gen;
            self.source_cache.lock().unwrap().clear();
        }
    }

    /// Register one package file on this `Typesetter` instance.
    // r[impl app.prose.packages]
    pub fn add_package_file(&mut self, spec: &str, rel_path: &str, data: Vec<u8>) {
        self.packages.insert_file(spec, rel_path, Bytes::new(data));
        self.source_cache.lock().unwrap().clear();
    }

    /// Register all files of a package (`{rel_path: bytes}`) on this `Typesetter`.
    // r[impl app.prose.packages]
    pub fn add_package_files(&mut self, spec: &str, files: HashMap<String, Vec<u8>>) -> usize {
        let n = self.packages.insert_files(spec, files);
        self.source_cache.lock().unwrap().clear();
        n
    }

    /// Load every `<root>/<namespace>/<name>/<version>/...` package tree from
    /// disk into this `Typesetter`. Packages remain separate runtime assets
    /// and are never statically embedded in the binary.
    // r[impl app.prose.packages]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn add_package_dir(&mut self, root: &Path) -> Result<usize, String> {
        let n = self.packages.load_dir(root)?;
        self.source_cache.lock().unwrap().clear();
        Ok(n)
    }

    /// Whether `spec` (e.g. `@preview/gribouille:0.11.0`) is available in
    /// either this `Typesetter`'s store or the thread-local injected store.
    pub fn has_package(&mut self, spec: &str) -> bool {
        self.sync_runtime();
        self.packages.has_package(spec) || self.injected_packages.has_package(spec)
    }

    /// Render `markup` as a self-sizing Typst document: the page grows to fit
    /// the content, wrapped at `wrap_pt` points. `pixel_per_pt` is the render
    /// scale (higher = sharper at zoom, larger bitmaps). `ink` is the default
    /// text fill (hex like `#1b1b1b`), display chrome, not document data:
    /// hosts pass their theme's ink so the bake stays legible on it.
    /// Returns `Ok(None)` for empty markup so callers can skip degenerate
    /// prims.
    pub fn render(
        &mut self,
        markup: &str,
        wrap_pt: f64,
        pixel_per_pt: f32,
        ink: &str,
    ) -> Result<Option<Render>, String> {
        self.render_with(markup, wrap_pt, pixel_per_pt, ink, None)
    }

    /// `render` plus a file map for `#read`/`#plugin`/`#image` paths:
    /// the host maps doc-relative names (`/seed.wasm` → `seed.wasm`) to
    /// bytes, typically a page's named blob cells. `None` keeps the
    /// old sealed world, every file misses.
    pub fn render_with(
        &mut self,
        markup: &str,
        wrap_pt: f64,
        pixel_per_pt: f32,
        ink: &str,
        files: Option<&HashMap<String, Vec<u8>>>,
    ) -> Result<Option<Render>, String> {
        let Some(doc) = self.compile(markup, wrap_pt, ink, files)? else {
            return Ok(None);
        };
        rasterize(&doc, pixel_per_pt.clamp(1.0, 8.0), None).map(Some)
    }

    /// The laid-out size of `markup` in points, `(w, h)`, without a
    /// raster. A host checks it before a bake whose bitmap could be too
    /// large to send, such as a wide table. The compile is memoized, so
    /// a `render` after it lays out nothing twice. `None` for empty
    /// markup.
    pub fn measure(
        &mut self,
        markup: &str,
        wrap_pt: f64,
        ink: &str,
    ) -> Result<Option<(f64, f64)>, String> {
        let Some(doc) = self.compile(markup, wrap_pt, ink, None)? else {
            return Ok(None);
        };
        let page = doc
            .pages()
            .first()
            .ok_or_else(|| "Typst produced no pages".to_string())?;
        let fitted = expand_auto_page_bounds(page);
        let size = fitted.frame.size();
        Ok(Some((size.x.to_pt(), size.y.to_pt())))
    }

    /// `render_with` restricted to a vertical window of the laid-out page:
    /// `view` is `(y0_pt, y1_pt)` in document points, clamped to the page.
    /// The returned pixmap covers only that window (row 0 = `y0_pt`), but
    /// `links`, `baseline`, `y0`, and `doc_h` all stay in document space,
    /// so a host positions a slice exactly like a full bake plus the `y0`
    /// offset. Memory scales with the window, not the document, this is
    /// the escape hatch for cells too tall to bake whole at deep zoom.
    /// Layout still runs on the full document (it has to, positions come
    /// from it); only rasterization is clipped.
    pub fn render_slice(
        &mut self,
        markup: &str,
        wrap_pt: f64,
        pixel_per_pt: f32,
        ink: &str,
        files: Option<&HashMap<String, Vec<u8>>>,
        view: (f64, f64),
    ) -> Result<Option<Render>, String> {
        let Some(doc) = self.compile(markup, wrap_pt, ink, files)? else {
            return Ok(None);
        };
        rasterize(&doc, pixel_per_pt.clamp(1.0, 8.0), Some(view)).map(Some)
    }

    /// `render_with` as a vector bake: the same compile, serialized to
    /// SVG instead of a pixmap. No render scale, no pixel budget, no
    /// slicing, one bake serves every zoom, so hosts rebake on content
    /// or wrap-width changes only.
    pub fn render_svg(
        &mut self,
        markup: &str,
        wrap_pt: f64,
        ink: &str,
        files: Option<&HashMap<String, Vec<u8>>>,
    ) -> Result<Option<SvgRender>, String> {
        let Some(doc) = self.compile(markup, wrap_pt, ink, files)? else {
            return Ok(None);
        };
        let page = doc
            .pages()
            .first()
            .ok_or_else(|| "Typst produced no pages".to_string())?;
        let fitted = expand_auto_page_bounds(page);
        Ok(Some(svg_page(&fitted, probe_labels(&doc))))
    }

    /// Compile one complete Typst document and serialize every fixed-size
    /// page as SVG. Unlike `render_svg`, the source is not wrapped or
    /// rewritten as Nina prose: the caller owns the whole document,
    /// including `#set page`, margins, headers and footers. This is the
    /// print projection's proof path — a live edit recompiles the same
    /// document shape the batch pipeline compiles, without a shell out.
    pub fn render_document_svg_pages(
        &mut self,
        source: &str,
        files: Option<&HashMap<String, Vec<u8>>>,
    ) -> Result<Vec<SvgRender>, String> {
        self.sync_runtime();
        if source.trim().is_empty() {
            return Ok(Vec::new());
        }
        let world = TypstWorld::new(
            &self.fonts,
            source.to_string(),
            files,
            &self.packages,
            &self.injected_packages,
            &self.source_cache,
        );
        let Warned {
            output,
            warnings: _,
        } = typst::compile::<PagedDocument>(&world);
        comemo::evict(10);
        let doc = output.map_err(|errors| {
            let msg = errors
                .iter()
                .map(|e| e.message.to_string())
                .collect::<Vec<_>>()
                .join("\n");
            if msg.is_empty() {
                "Typst failed to compile this document".to_string()
            } else {
                msg
            }
        })?;
        let labels = probe_labels(&doc);
        Ok(doc.pages().iter().map(|page| svg_page(page, labels.clone())).collect())
    }

    /// Compile one complete caller-owned document once and return both
    /// browser proof pages and the PDF artifact. The pair is deliberately
    /// one compile so the SVG shown in Nina cannot drift from the PDF a
    /// reader downloads.
    pub fn render_document_print(
        &mut self,
        source: &str,
        files: Option<&HashMap<String, Vec<u8>>>,
    ) -> Result<(Vec<SvgRender>, Vec<u8>), String> {
        self.sync_runtime();
        if source.trim().is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        let world = TypstWorld::new(
            &self.fonts,
            source.to_string(),
            files,
            &self.packages,
            &self.injected_packages,
            &self.source_cache,
        );
        let Warned {
            output,
            warnings: _,
        } = typst::compile::<PagedDocument>(&world);
        comemo::evict(10);
        let doc = output.map_err(|errors| {
            let msg = errors
                .iter()
                .map(|e| e.message.to_string())
                .collect::<Vec<_>>()
                .join("\n");
            if msg.is_empty() {
                "Typst failed to compile this document".to_string()
            } else {
                msg
            }
        })?;
        let labels = probe_labels(&doc);
        let pages = doc.pages().iter().map(|page| svg_page(page, labels.clone())).collect();
        let pdf = typst_pdf::pdf(&doc, &typst_pdf::PdfOptions::default()).map_err(|errors| {
            errors
                .iter()
                .map(|e| e.message.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        })?;
        Ok((pages, pdf))
    }

    /// Compile one complete caller-owned Typst document and emit its PDF
    /// bytes in-process. This is the browser print artifact path: the same
    /// `PagedDocument` that supplies SVG proof pages is serialized by
    /// Typst's own PDF exporter, not by a shell command or a parallel
    /// typesetting engine.
    pub fn render_document_pdf(
        &mut self,
        source: &str,
        files: Option<&HashMap<String, Vec<u8>>>,
    ) -> Result<Vec<u8>, String> {
        self.sync_runtime();
        if source.trim().is_empty() {
            return Ok(Vec::new());
        }
        let world = TypstWorld::new(
            &self.fonts,
            source.to_string(),
            files,
            &self.packages,
            &self.injected_packages,
            &self.source_cache,
        );
        let Warned {
            output,
            warnings: _,
        } = typst::compile::<PagedDocument>(&world);
        comemo::evict(10);
        let doc = output.map_err(|errors| {
            let msg = errors
                .iter()
                .map(|e| e.message.to_string())
                .collect::<Vec<_>>()
                .join("\n");
            if msg.is_empty() {
                "Typst failed to compile this document".to_string()
            } else {
                msg
            }
        })?;
        typst_pdf::pdf(&doc, &typst_pdf::PdfOptions::default()).map_err(|errors| {
            errors
                .iter()
                .map(|e| e.message.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    /// Shared compile step for `render_with`/`render_slice`/`render_svg`:
    /// markup → `PagedDocument`, or `None` for empty markup.
    fn compile(
        &mut self,
        markup: &str,
        wrap_pt: f64,
        ink: &str,
        files: Option<&HashMap<String, Vec<u8>>>,
    ) -> Result<Option<PagedDocument>, String> {
        self.sync_runtime();
        let trimmed = nina_markup(markup.trim());
        if trimmed.is_empty() {
            return Ok(None);
        }
        let world = TypstWorld::new(
            &self.fonts,
            wrap_document(&trimmed, wrap_pt, ink),
            files,
            &self.packages,
            &self.injected_packages,
            &self.source_cache,
        );
        let Warned {
            output,
            warnings: _,
        } = typst::compile::<PagedDocument>(&world);
        // comemo's memo cache is global and never evicts on its own,
        // unbounded, ~90+ bakes in one wasm instance capacity-overflows.
        // Ageing 10 renders back keeps shaping cache warm while bounding
        // the growth (hosts also memoize on the markup string).
        comemo::evict(10);
        let doc = output.map_err(|errors| {
            let msg = errors
                .iter()
                .map(|e| e.message.to_string())
                .collect::<Vec<_>>()
                .join("\n");
            if msg.is_empty() {
                "Typst failed to compile this snippet".to_string()
            } else {
                msg
            }
        })?;
        Ok(Some(doc))
    }
}

/// One Typst error in a prose card, placed in the card's own text.
/// `line` and `col` count from 1 (`col` in characters). Line 0 means the
/// error is in the prelude a host put before the card, not in the card.
/// `syntax` is true for a parse error: those depend on the card's text
/// alone, never on the page around it.
#[derive(Debug, Clone, PartialEq)]
pub struct Diag {
    pub message: String,
    pub line: usize,
    pub col: usize,
    pub hints: Vec<String>,
    pub syntax: bool,
}

/// The source `check` parses, and how to map a byte in it back to the
/// card's own line and column.
struct CheckSource {
    source: Source,
    /// where the prelude starts, and where the card starts
    pre_at: usize,
    at: usize,
    card: String,
    /// lines `trim` dropped from the top of the card
    lead: usize,
    /// characters `trim` dropped from the front of the first kept line
    indent: usize,
}

impl CheckSource {
    fn new(prelude: &str, markup: &str) -> Option<Self> {
        let trimmed = markup.trim();
        if trimmed.is_empty() {
            return None;
        }
        let dropped = &markup[..markup.len() - markup.trim_start().len()];
        let lead = dropped.matches('\n').count();
        let indent = dropped.rsplit('\n').next().unwrap_or("").chars().count();
        let card = nina_markup(trimmed);
        let header = wrap_header(420.0, "#1b1b1b");
        let pre = if prelude.is_empty() || prelude.ends_with('\n') {
            prelude.to_string()
        } else {
            format!("{prelude}\n")
        };
        let vpath = VirtualPath::new("/prose.typ").expect("a fixed, valid path");
        let id = FileId::new(RootedPath::new(VirtualRoot::Project, vpath));
        let source = Source::new(id, format!("{header}{pre}{card}\n{LABEL_PROBE}\n"));
        Some(Self { source, pre_at: header.len(), at: header.len() + pre.len(), card, lead, indent })
    }

    /// `(line, col)` in the card for a byte range of the source; `(0, 0)`
    /// for a span in the prelude or one that points nowhere.
    fn place(&self, range: Option<std::ops::Range<usize>>) -> (usize, usize) {
        let Some(r) = range else { return (0, 0) };
        if r.start < self.at && r.start >= self.pre_at {
            return (0, 0);
        }
        // an error past the card's end (an unclosed delimiter runs into
        // the probe) belongs to the card's last character
        let b = r.start.saturating_sub(self.at).min(self.card.len());
        let b = (0..=b).rev().find(|&i| self.card.is_char_boundary(i)).unwrap_or(0);
        let head = &self.card[..b];
        let line = self.lead + head.matches('\n').count() + 1;
        let mut col = head.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        // the first kept line lost its indent to `trim`
        if !head.contains('\n') {
            col += self.indent;
        }
        (line, col)
    }

    fn range(&self, span: typst::syntax::DiagSpan) -> Option<std::ops::Range<usize>> {
        match span.get() {
            typst::syntax::DiagSpanKind::Number { id, num, sub_range } if id == self.source.id() => {
                self.source.range(num, sub_range)
            }
            typst::syntax::DiagSpanKind::Range { range, .. } => Some(range),
            _ => None,
        }
    }

    fn syntax(&self) -> Vec<Diag> {
        let (errors, _) = self.source.root().errors_and_warnings();
        errors
            .into_iter()
            .map(|e| {
                let (line, col) = self.place(self.range(e.span));
                Diag {
                    message: e.message.to_string(),
                    line,
                    col,
                    hints: e.hints.iter().map(|h| h.v.to_string()).collect(),
                    syntax: true,
                }
            })
            .collect()
    }
}

/// The parse errors of prose `markup`, each at its line and column in
/// `markup`. They need no fonts and no page context, so a write receipt
/// can trust them; `Typesetter::check` with `full` finds more.
// r[impl app.prose.check]
pub fn check_syntax(prelude: &str, markup: &str) -> Vec<Diag> {
    CheckSource::new(prelude, markup).map(|c| c.syntax()).unwrap_or_default()
}

impl Typesetter {
    /// Typst's errors for prose `markup`, each at its line and column in
    /// `markup`. `prelude` is what the host typesets before the card
    /// (shared `#let`s, set rules); an error in it gets line 0. With
    /// `full` false only parse errors come back (`check_syntax`). With
    /// `full` the markup is also compiled and laid out, which finds
    /// unknown names and bad arguments too. Columns count in the markup
    /// after the Nina rewrites (`# ` headings, stray `#`, `@` mentions),
    /// so on a line with an escaped `#` they can sit one or two to the
    /// right.
    // r[impl app.prose.check]
    pub fn check(&mut self, prelude: &str, markup: &str, full: bool) -> Vec<Diag> {
        let Some(cs) = CheckSource::new(prelude, markup) else {
            return Vec::new();
        };
        let mut out = cs.syntax();
        if !full || !out.is_empty() {
            return out;
        }
        self.sync_runtime();
        let world = TypstWorld::new(
            &self.fonts,
            cs.source.text().to_string(),
            None,
            &self.packages,
            &self.injected_packages,
            &self.source_cache,
        );
        let Warned { output, .. } = typst::compile::<PagedDocument>(&world);
        comemo::evict(10);
        if let Err(errors) = output {
            out.extend(errors.iter().map(|e| {
                let (line, col) = cs.place(cs.range(e.span));
                Diag {
                    message: e.message.to_string(),
                    line,
                    col,
                    hints: e.hints.iter().map(|h| h.v.to_string()).collect(),
                    syntax: false,
                }
            }));
        }
        out
    }
}

/// The output format of [`Typesetter::export_project`].
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ProjectFormat {
    /// One PDF file.
    Pdf,
    /// One PNG per page at this many pixels per inch.
    Png { ppi: f32 },
    /// One HTML file (Typst's in-development HTML export).
    Html,
}

/// What [`Typesetter::export_project`] made.
#[cfg(not(target_arch = "wasm32"))]
pub struct ProjectExport {
    /// The file bytes: one entry for PDF and HTML, one per page for PNG.
    pub outputs: Vec<Vec<u8>>,
    /// The compiler's warnings, each as `warning: path:line:col: message`.
    pub warnings: Vec<String>,
}

/// One diagnostic as `label: path:line:col: message`, with its hints on
/// the lines after it. A span that points nowhere gives no place.
#[cfg(not(target_arch = "wasm32"))]
fn describe_diag(
    world: &TypstWorld<'_>,
    label: &str,
    diag: &typst::diag::SourceDiagnostic,
) -> String {
    let place = match diag.span.get() {
        typst::syntax::DiagSpanKind::Number { id, num, sub_range } => {
            let start = world
                .source(id)
                .ok()
                .and_then(|src| src.range(num, sub_range).map(|r| (src, r.start)));
            Some((id, start))
        }
        typst::syntax::DiagSpanKind::Range { id, range } => {
            Some((id, world.source(id).ok().map(|src| (src, range.start))))
        }
        _ => None,
    };
    let mut out = match place {
        Some((id, Some((src, start)))) => {
            let text = src.text();
            let at = start.min(text.len());
            let at = (0..=at)
                .rev()
                .find(|&i| text.is_char_boundary(i))
                .unwrap_or(0);
            let head = &text[..at];
            let line = head.matches('\n').count() + 1;
            let col = head.rsplit('\n').next().unwrap_or("").chars().count() + 1;
            format!(
                "{label}: {}:{line}:{col}: {}",
                id.vpath().get_without_slash(),
                diag.message
            )
        }
        Some((id, None)) => {
            format!(
                "{label}: {}: {}",
                id.vpath().get_without_slash(),
                diag.message
            )
        }
        None => format!("{label}: {}", diag.message),
    };
    for hint in diag.hints.iter() {
        out.push_str("\n  hint: ");
        out.push_str(&hint.v);
    }
    out
}

#[cfg(not(target_arch = "wasm32"))]
impl Typesetter {
    /// Compile a whole Typst project and export it: what the `typst
    /// compile` command does, with the engine this crate already links.
    /// `main_path` is the main file's path under the project root and
    /// `source` is its text. `files` holds every other file of the
    /// project by its path under the root, so `#include` and `image`
    /// resolve the way they do on disk. Fonts come from this
    /// typesetter's font set ([`inject_font`], [`set_system_fonts`]).
    /// `memex_kinds` lists the card kinds of a `.memex` page. If it is
    /// not empty, each `.memex` file is read as its Typst prose with the
    /// cards blanked ([`memex::prose_of`]), so a project can `#include`
    /// a page with no generated file on disk.
    /// On failure the errors come back, one string for each.
    pub fn export_project(
        &mut self,
        main_path: &str,
        source: &str,
        files: &HashMap<String, Vec<u8>>,
        format: ProjectFormat,
        memex_kinds: &[String],
    ) -> Result<ProjectExport, Vec<String>> {
        self.sync_runtime();
        let vpath = VirtualPath::new(format!("/{}", main_path.trim_start_matches('/')))
            .map_err(|e| vec![format!("error: main file path {main_path:?}: {e}")])?;
        let main_id = FileId::new(RootedPath::new(VirtualRoot::Project, vpath));
        let mut world = TypstWorld::new(
            &self.fonts,
            String::new(),
            Some(files),
            &self.packages,
            &self.injected_packages,
            &self.source_cache,
        );
        let mut main_text = source.to_string();
        if !memex_kinds.is_empty() {
            world.memex_kinds = Some(memex_kinds);
            if memex::is_memex_path(main_path) {
                let (prose, unclosed) = memex::prose_of(source, memex_kinds);
                if !unclosed.is_empty() {
                    return Err(vec![format!(
                        "error: {main_path}: the `{unclosed}` card fence has no closing fence"
                    )]);
                }
                main_text = prose;
            }
        }
        world.source = Source::new(main_id, main_text);
        if format == ProjectFormat::Html {
            let features: typst::Features = [typst::Feature::Html].into_iter().collect();
            world.library = LazyHash::new(Library::builder().with_features(features).build());
        }
        if format == ProjectFormat::Html {
            let Warned { output, warnings } = typst::compile::<typst_html::HtmlDocument>(&world);
            comemo::evict(10);
            let warnings: Vec<String> = warnings
                .iter()
                .map(|w| describe_diag(&world, "warning", w))
                .collect();
            let doc = output.map_err(|errors| {
                errors
                    .iter()
                    .map(|e| describe_diag(&world, "error", e))
                    .collect::<Vec<_>>()
            })?;
            let options = typst_html::HtmlOptions { pretty: true };
            let html = typst_html::html(&doc, &options).map_err(|errors| {
                errors
                    .iter()
                    .map(|e| describe_diag(&world, "error", e))
                    .collect::<Vec<_>>()
            })?;
            return Ok(ProjectExport {
                outputs: vec![html.into_bytes()],
                warnings,
            });
        }
        let Warned { output, warnings } = typst::compile::<PagedDocument>(&world);
        comemo::evict(10);
        let warnings: Vec<String> = warnings
            .iter()
            .map(|w| describe_diag(&world, "warning", w))
            .collect();
        let doc = output.map_err(|errors| {
            errors
                .iter()
                .map(|e| describe_diag(&world, "error", e))
                .collect::<Vec<_>>()
        })?;
        let outputs = match format {
            ProjectFormat::Png { ppi } => {
                let opts = typst_render::RenderOptions {
                    pixel_per_pt: typst::utils::Scalar::new(ppi as f64 / 72.0),
                    render_bleed: false,
                };
                let mut pages = Vec::new();
                for page in doc.pages().iter() {
                    let pixmap = typst_render::render(page, &opts);
                    let png = pixmap
                        .encode_png()
                        .map_err(|e| vec![format!("error: PNG encoding failed: {e}")])?;
                    pages.push(png);
                }
                pages
            }
            _ => {
                let pdf =
                    typst_pdf::pdf(&doc, &typst_pdf::PdfOptions::default()).map_err(|errors| {
                        errors
                            .iter()
                            .map(|e| describe_diag(&world, "error", e))
                            .collect::<Vec<_>>()
                    })?;
                vec![pdf]
            }
        };
        Ok(ProjectExport { outputs, warnings })
    }
}

/// Walk `frame` and compute the visual bounding box of its visible items
/// (text, shapes, images) in page points, respecting group transforms and
/// clip paths. Returns `(min_x, min_y, max_x, max_y)` when at least one
/// visible item exists.
fn include_rect(bounds: &mut Option<(f64, f64, f64, f64)>, rect: Rect, tr: Transform) {
    if !rect.min.x.to_pt().is_finite()
        || !rect.min.y.to_pt().is_finite()
        || !rect.max.x.to_pt().is_finite()
        || !rect.max.y.to_pt().is_finite()
    {
        return;
    }
    for p in [
        Point::new(rect.min.x, rect.min.y),
        Point::new(rect.max.x, rect.min.y),
        Point::new(rect.min.x, rect.max.y),
        Point::new(rect.max.x, rect.max.y),
    ] {
        let q = p.transform(tr);
        let (x, y) = (q.x.to_pt(), q.y.to_pt());
        *bounds = Some(match *bounds {
            Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
            None => (x, y, x, y),
        });
    }
}

fn frame_visual_bounds(frame: &Frame, t: Transform) -> Option<(f64, f64, f64, f64)> {
    let mut bounds: Option<(f64, f64, f64, f64)> = None;

    for (pos, item) in frame.items() {
        match item {
            FrameItem::Group(group) => {
                let next = t
                    .pre_concat(Transform::translate(pos.x, pos.y))
                    .pre_concat(group.transform);
                if let Some((mut gx0, mut gy0, mut gx1, mut gy1)) =
                    frame_visual_bounds(&group.frame, next)
                {
                    if let Some(clip) = &group.clip {
                        let cr = clip.bbox(None);
                        let mut c_bounds: Option<(f64, f64, f64, f64)> = None;
                        include_rect(&mut c_bounds, cr, next);
                        if let Some((cx0, cy0, cx1, cy1)) = c_bounds {
                            gx0 = gx0.max(cx0);
                            gy0 = gy0.max(cy0);
                            gx1 = gx1.min(cx1);
                            gy1 = gy1.min(cy1);
                        }
                    }
                    if gx0 <= gx1 && gy0 <= gy1 {
                        bounds = Some(match bounds {
                            Some((x0, y0, x1, y1)) => (x0.min(gx0), y0.min(gy0), x1.max(gx1), y1.max(gy1)),
                            None => (gx0, gy0, gx1, gy1),
                        });
                    }
                }
            }
            FrameItem::Text(text) => {
                let tr = t.pre_concat(Transform::translate(pos.x, pos.y));
                include_rect(&mut bounds, text.bbox(), tr);
            }
            FrameItem::Shape(shape, _) => {
                let tr = t.pre_concat(Transform::translate(pos.x, pos.y));
                include_rect(&mut bounds, shape.bbox(true), tr);
            }
            FrameItem::Image(_, size, _) => {
                include_rect(&mut bounds, Rect::from_pos_size(*pos, *size), t);
            }
            _ => {}
        }
    }
    bounds
}

/// Self-sizing prose cards (`height: auto`) can carry out-of-flow `place()`
/// overlays (such as `@preview/pinit` callouts and arrows) that extend past
/// the nominal in-flow `page.frame.size()`. Expand and shift the frame only
/// when visible ink genuinely overflows past a small tolerance, so normal
/// prose geometry stays bit-for-bit unchanged while pinned overlays never clip.
// r[impl app.prose.pinit-bounds]
fn expand_auto_page_bounds(page: &Page) -> Page {
    let size = page.frame.size();
    let (w_pt, h_pt) = (size.x.to_pt(), size.y.to_pt());
    let Some((min_x, min_y, max_x, max_y)) =
        frame_visual_bounds(&page.frame, Transform::identity())
    else {
        return page.clone();
    };
    // 1.5pt tolerance absorbs ordinary glyph side-bearing/italic overhangs so
    // non-pinned cards keep their exact nominal dimensions.
    const TOL: f64 = 1.5;
    const PAD: f64 = 4.0;
    let over_left = min_x < -TOL;
    let over_top = min_y < -TOL;
    let over_right = max_x > w_pt + TOL;
    let over_bottom = max_y > h_pt + TOL;
    if !(over_left || over_top || over_right || over_bottom) {
        return page.clone();
    }
    let shift_x = if over_left { -min_x + PAD } else { 0.0 };
    let shift_y = if over_top { -min_y + PAD } else { 0.0 };
    let new_w = (if over_right { max_x + PAD } else { w_pt }) + shift_x;
    let new_h = (if over_bottom { max_y + PAD } else { h_pt }) + shift_y;
    let mut inner = page.frame.clone();
    inner.set_kind(typst::layout::FrameKind::Soft);
    let mut frame = Frame::soft(Size::new(Abs::pt(new_w), Abs::pt(new_h)));
    let mut group = GroupItem::new(inner);
    group.transform = Transform::translate(Abs::pt(shift_x), Abs::pt(shift_y));
    frame.push(Point::zero(), FrameItem::Group(group));
    Page {
        frame,
        ..page.clone()
    }
}

/// Serialize one laid-out Typst page and its host-facing geometry as an
/// SVG bake. `labels` belongs to the whole document and rides the first
/// API's single-page contract; multipage callers use it for provenance,
/// not page-local numbering.
fn svg_page(page: &Page, labels: Option<String>) -> SvgRender {
    let mut link_rects = Vec::new();
    collect_links(&page.frame, Transform::identity(), &mut link_rects);
    let mut baseline_pt = None;
    collect_baseline(&page.frame, Transform::identity(), &mut baseline_pt);
    let size = page.frame.size();
    SvgRender {
        svg: typst_svg::svg(page, &typst_svg::SvgOptions::default()),
        w_pt: size.x.to_pt(),
        h_pt: size.y.to_pt(),
        links: link_rects
            .into_iter()
            .map(|(dest, lo, hi)| RenderLink {
                dest,
                x: lo.x.to_pt() as f32,
                y: lo.y.to_pt() as f32,
                w: (hi.x - lo.x).to_pt() as f32,
                h: (hi.y - lo.y).to_pt() as f32,
            })
            .collect(),
        baseline: baseline_pt.map(|y| y as f32),
        labels,
    }
}

/// Walk the frame for `FrameItem::Link` regions. A stack of `(dest,
/// lo, hi)` corner pairs in page points. Groups nest with a transform
/// applied to their contents (`t ∘ T(pos) ∘ G`, same accumulation
/// `typst_render` uses); only `Url` destinations matter to a host,
/// in-document positions and locations have nothing to open.
fn collect_links(frame: &Frame, t: Transform, out: &mut Vec<(String, Point, Point)>) {
    for (pos, item) in frame.items() {
        match item {
            FrameItem::Group(group) => {
                let next = t
                    .pre_concat(Transform::translate(pos.x, pos.y))
                    .pre_concat(group.transform);
                collect_links(&group.frame, next, out);
            }
            FrameItem::Link(Destination::Url(url), size) => {
                let (x0, y0) = (pos.x, pos.y);
                let (x1, y1) = (pos.x + size.x, pos.y + size.y);
                let mut lo = Point::new(x0, y0).transform(t);
                let mut hi = lo;
                for p in [Point::new(x1, y0), Point::new(x0, y1), Point::new(x1, y1)] {
                    let p = p.transform(t);
                    lo = Point::new(lo.x.min(p.x), lo.y.min(p.y));
                    hi = Point::new(hi.x.max(p.x), hi.y.max(p.y));
                }
                out.push((url.to_string(), lo, hi));
            }
            _ => {}
        }
    }
}

/// Walk the frame for the topmost `FrameItem::Text` baseline. Its
/// `pos.y` IS the baseline (glyph offsets ride above it), in page points
/// after the same transform accumulation `collect_links` uses. The
/// minimum wins so multi-line text anchors on its first line.
fn collect_baseline(frame: &Frame, t: Transform, out: &mut Option<f64>) {
    for (pos, item) in frame.items() {
        match item {
            FrameItem::Group(group) => {
                let next = t
                    .pre_concat(Transform::translate(pos.x, pos.y))
                    .pre_concat(group.transform);
                collect_baseline(&group.frame, next, out);
            }
            FrameItem::Text(_) => {
                let y = Point::new(pos.x, pos.y).transform(t).y.to_pt();
                if out.map_or(true, |b| y < b) {
                    *out = Some(y);
                }
            }
            _ => {}
        }
    }
}

/// `[[to|label]]` is host markup, not typst's, this show rule bakes it
/// as a real `#link`, so the region comes back clickable in `Render::links`.
/// `lit-page:` is the host's page-hop scheme (`Destination::Url` carries
/// the string verbatim, no URL parsing). Regex show rules only fire on
/// text in markup flow, so `[[x]]` inside code, math and raw keeps its
/// old literal bake. Typst renders links unstyled, so the `show link`
/// rule dresses every link, wikilink and author `#link()` alike, in the
/// canvas-link blue with an underline: blue alone never says "clickable",
/// underline does. `wrap_header` swaps the blue for a lighter one when
/// the ink is light (the dark theme), see `link_fill`.
// `\\[` in the source reaches the engine as `\[`, typst collapses the
// `\\` escape and passes the rest through. Inside a class a literal `]`
// needs `\\]` *plus* the class's own `]` (`[^\[\]]`), which is what the
// inner `[^\\[\\]]` is.
const LINK_SHOW: &str = r##"#show link: it => underline(text(fill: rgb("#2966cc"), it))
#show regex("\\[\\[([^\\[\\]|]+)(?:\\|([^\\[\\]]*))?\\]\\]"): it => {
    let m = it.text.match(regex("\\[\\[([^\\[\\]|]+)(?:\\|([^\\[\\]]*))?\\]\\]"))
    if m == none { it } else {
        let to = m.captures.at(0).trim()
        let label = m.captures.at(1)
        if label == none or label == "" { label = to }
        // A scheme/path/query can't be a page name (the canon charset
        // is alnum + `._~'-`), bake the real URL so the host's link
        // exit handles it, instead of a `lit-page:` hop that would
        // mint a junk page on click.
        if to.match(regex("^([a-zA-Z][a-zA-Z0-9+.-]*:|/|\\.)|[:?#]")) != none {
            link(to)[#label]
        } else {
            link("lit-page:" + to)[#label]
        }
    }
}
"##;

/// Appended after every body: records what the bake numbers, for
/// page-wide labels (`Render::labels`). Equations, figures (by kind)
/// and headings that carry a numbering count (inline math carries the
/// numbering too but Typst never numbers it); labelled ones are
/// listed with the number the reader sees. Metadata is invisible, so
/// the bake's geometry does not change.
const LABEL_PROBE: &str = r##"#context {
  let plain(c) = if type(c) == str { c } else if type(c) != content { "" } else if c.has("text") { c.text } else if c.has("children") { c.children.map(plain).join("") } else if c.has("body") { plain(c.body) } else { "" }
  let kind(e) = if e.func() == figure { "fig:" + if type(e.kind) == str { e.kind } else { repr(e.kind) } } else if e.func() == heading { "heading" } else { "eq" }
  let els = query(selector.or(heading, figure, math.equation)).filter(e => e.numbering != none and (e.func() != math.equation or e.block))
  let labels = els.filter(e => e.has("label")).map(e => {
    let c = if e.func() == figure { counter(figure.where(kind: e.kind)) } else { counter(e.func()) }
    let n = c.at(e.location())
    let shown = if type(e.numbering) == str { numbering(e.numbering, ..n) } else { n.map(str).join(".") }
    (name: str(e.label), kind: kind(e), sup: plain(e.supplement), num: n.map(str).join("."), shown: plain(shown))
  })
  let counts = (:)
  for e in els.filter(e => e.func() != heading) { counts.insert(kind(e), counts.at(kind(e), default: 0) + 1) }
  [#metadata((labels: labels, counts: counts, heads: els.filter(e => e.func() == heading).map(e => e.level))) <nina-labels>]
}"##;

/// The fixed lines every bake puts before the markup: page and text
/// set-rules and the link show rule. `check` measures its length to map
/// an error back to the markup's own line.
/// The link blue for light paper. `link_fill` picks it, and the link
/// test reads it back from the raster.
const LINK_BLUE: &str = "#2966cc";
/// The link blue for dark paper, the chrome's dark-theme accent. On the
/// dark paper (`#26211c`) it reaches 6:1, the light blue only 2.9:1.
const LINK_BLUE_DARK: &str = "#7aa2f7";

/// The link colour for a bake's ink. A light ink means the bake sits on
/// dark paper (the host passes the dark theme's ink), so the links get
/// the light blue. Anything that does not parse keeps the dark blue.
// r[impl app.theme.prose-links]
fn link_fill(ink: &str) -> &'static str {
    let hex = ink.trim_start_matches('#');
    let ch = |i: usize| hex.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok());
    let (Some(r), Some(g), Some(b)) = (ch(0), ch(2), ch(4)) else {
        return LINK_BLUE;
    };
    let lin = |c: u8| {
        let c = c as f64 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let lum = 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
    if lum > 0.4 { LINK_BLUE_DARK } else { LINK_BLUE }
}

fn wrap_header(wrap_pt: f64, ink: &str) -> String {
    // `ink` interpolates into the source, keep it hex-only so a stray
    // string can never inject markup.
    let ink: String = ink
        .chars()
        .filter(|c| c.is_ascii_hexdigit() || *c == '#')
        .take(7)
        .collect();
    let links = LINK_SHOW.replacen(LINK_BLUE, link_fill(&ink), 1);
    format!(
        "#set page(width: {wrap_pt}pt, height: auto, margin: 8pt, fill: none)\n\
         #set text(size: 13pt, fill: rgb(\"{ink}\"))\n\
         {links}\n"
    )
}

fn wrap_document(body: &str, wrap_pt: f64, ink: &str) -> String {
    format!("{}{body}\n{LABEL_PROBE}\n", wrap_header(wrap_pt, ink))
}

/// A `$` that opens a currency amount, not math: an ASCII digit right
/// after it, the numeric run `[0-9][0-9,.]*` ending before a letterless
/// terminator. `$5`, `$5,000`, `$5.99` and `($5)` are currency; `$5x$`
/// (the run ends at a letter) and `$2+3$` (it ends at an operator)
/// stay math.
fn currency_shaped(cs: &[char], at: usize) -> bool {
    if cs.get(at + 1).is_none_or(|c| !c.is_ascii_digit()) {
        return false;
    }
    let mut e = at + 1;
    while e < cs.len() && (cs[e].is_ascii_digit() || cs[e] == ',' || cs[e] == '.') {
        e += 1;
    }
    match cs.get(e) {
        None => true,
        Some(&c) if c.is_alphabetic() || c == '_' => false,
        Some(&c) if matches!(c, '+' | '-' | '*' | '/' | '=' | '^' | '<' | '>' | '|' | '~') => false,
        Some(_) => true,
    }
}

/// Cash signs that do not close were never math. A normie writes
/// "costs $5 a month", an agent forgets it is writing Typst, and the
/// card errors "unclosed delimiter" — the error teaches the rule but
/// breaks the page. The recovery: when the card's math dollars are odd
/// in count (so the last one never closes and Typst errors), every
/// currency-shaped dollar is escaped instead, because a dollar sign
/// followed by a price is not how math starts. Documents whose dollars
/// pair off are untouched — the recovery never changes what already
/// typesets. The escape is visible on purpose: each recovered sign
/// typesets with a faint dotted underline, the raise-don't-clamp answer
/// to silent semantics-changing magic — the reader sees that a repair
/// happened where it happened. Unclosed dollars without the currency
/// shape keep their honest error.
// r[impl app.prose.cash-recovery]
fn cash_dollars(body: &str) -> String {
    // pass 1: the unescaped math dollars, line by line, raw strings and
    // code spans aside — the same scan `math_dollars` performs, keeping
    // char positions for the rewrite.
    let mut dollars: Vec<(usize, usize)> = Vec::new(); // (line, char at)
    let mut shaped: Vec<bool> = Vec::new();
    let mut fenced = false;
    for (li, line) in body.split_inclusive('\n').enumerate() {
        let t = line.trim_start();
        if t.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let cs: Vec<char> = line.chars().collect();
        let mut raw = false;
        for (i, &c) in cs.iter().enumerate() {
            if c == '`' {
                raw = !raw;
            } else if c == '$' && !raw && (i == 0 || cs[i - 1] != '\\') && !in_code(line, i) {
                dollars.push((li, i));
                shaped.push(currency_shaped(&cs, i));
            }
        }
    }
    // even count: the dollars pair off and Typst is happy — nothing to
    // recover, whatever they meant.
    if dollars.len() % 2 == 0 {
        return body.to_string();
    }
    // odd: the last one never closes. Escape the currency-shaped ones —
    // recovery only stands when that is what balances the count.
    let currency = shaped.iter().filter(|&&b| b).count();
    // the recovery stands exactly when the currency-shaped dollars are
    // what unbalances the count: escaping them leaves pairs behind.
    let escaping = currency > 0 && (dollars.len() - currency) % 2 == 0;
    if !escaping {
        return body.to_string();
    }
    // pass 2: rebuild, the currency-shaped dollars escaped and marked.
    let escape_at: std::collections::HashSet<(usize, usize)> = dollars
        .iter()
        .zip(shaped.iter())
        .filter(|(_, &b)| b)
        .map(|(&pos, _)| pos)
        .collect();
    let mut out = String::with_capacity(body.len() + 64 * escape_at.len());
    for (li, line) in body.split_inclusive('\n').enumerate() {
        if !(0..line.chars().count()).any(|i| escape_at.contains(&(li, i))) {
            out.push_str(line);
            continue;
        }
        for (i, c) in line.chars().enumerate() {
            if escape_at.contains(&(li, i)) {
                // the literal sign, dotted-underlined: correct text, and
                // the repair visible exactly where it happened.
                out.push_str("#underline(offset: 2pt, stroke: (paint: rgb(\"999999\"), thickness: 0.4pt, dash: \"dotted\"))[\\$]");
            } else {
                out.push(c);
            }
        }
    }
    out
}

/// The markup rewrites that make prose feel like Nina prose rather
/// than raw Typst: Markdown `# ` headings and `**bold**`, stray `#`
/// characters, `@handle` mentions, cash `$` signs that never meant math.
fn nina_markup(body: &str) -> String {
    mentions(&stray_hashes(&markdown_bold(&markdown_headings(&cash_dollars(body)))))
}

/// True when the character after a `#` can start Typst code: a name,
/// a number, a group, a block, content or a string. Anything else (a
/// space, the line's end, another `#`, punctuation) is a Typst error.
fn hash_starts_code(next: Option<char>) -> bool {
    next.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '(' | '[' | '{' | '"'))
}

/// A `#` that cannot start code was meant as the character itself:
/// "C#", "F#.", a mid-line `## heading` a bot wrote in Markdown (the
/// commons journal card 352a3096). Typst rejects each, and the card
/// shows an error. Escape it. A `#` in a string, a code group, inline
/// raw or a fence stays as written, and so does one already escaped.
// r[impl app.prose.stray-hash]
fn stray_hashes(body: &str) -> String {
    let mut fenced = false;
    let mut out = String::with_capacity(body.len() + 8);
    for line in body.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            out.push_str(line);
            continue;
        }
        if fenced {
            out.push_str(line);
            continue;
        }
        let cs: Vec<char> = line.chars().collect();
        let mut raw = false;
        for (i, &c) in cs.iter().enumerate() {
            if c == '`' {
                raw = !raw;
            }
            if c == '#'
                && !raw
                && (i == 0 || cs[i - 1] != '\\')
                && !hash_starts_code(cs.get(i + 1).copied())
                && !in_code(line, i)
            {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out
}

/// Ident chars for labels and refs: Typst labels take alnum plus
/// `_ - . :`.
fn mark_ident(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':')
}

/// True when char position `at` on `line` sits inside a `"` string or
/// a `#(…)`/`#{…}` code group — regions where `<`/`@` are code, not
/// refs. `#[…]` is markup-in-code, so it does not count. Per-line: a
/// region that spans lines scans each line on its own, matching how
/// `markdown_headings` treats the file.
fn in_code(line: &str, at: usize) -> bool {
    let cs: Vec<char> = line.chars().collect();
    let mut s = 0usize;
    let mut parens = 0usize;
    let mut braces = 0usize;
    let mut in_str = false;
    while s < at.min(cs.len()) {
        let c = cs[s];
        if in_str {
            if c == '\\' {
                s += 1;
            } else if c == '"' {
                in_str = false;
            }
        } else if parens > 0 || braces > 0 {
            match c {
                '(' => parens += 1,
                ')' => parens = parens.saturating_sub(1),
                '{' => braces += 1,
                '}' => braces = braces.saturating_sub(1),
                '"' => {
                    s += 1;
                    while s < cs.len() && cs[s] != '"' {
                        s += if cs[s] == '\\' { 2 } else { 1 };
                    }
                }
                _ => {}
            }
        } else if c == '"' {
            in_str = true;
        } else if c == '#' {
            // `#ident…` starts code; when a paren or brace group
            // follows, its contents are code too. `#[` is markup — the
            // ident run simply ends there.
            let mut j = s + 1;
            while j < cs.len() && mark_ident(cs[j]) {
                j += 1;
            }
            match cs.get(j) {
                Some('(') => {
                    parens = 1;
                    s = j + 1;
                }
                Some('{') => {
                    braces = 1;
                    s = j + 1;
                }
                _ => s = j,
            }
            continue;
        }
        s += 1;
    }
    in_str || parens > 0 || braces > 0
}

/// `@handle` is Typst's label-reference syntax; a ref that names no
/// `<label>` in the document bakes the red "label does not exist"
/// diagnostic into the card — Devon's journal mentions read as broken
/// refs. Escape refs that resolve to nothing so a handle is just text.
/// Refs to labels that do exist still resolve, and refs inside fenced
/// code, strings, and `#(…)`/`#{…}` code are left alone.
fn mentions(body: &str) -> String {
    let labels = collect_labels(body);
    let mut fenced = false;
    let mut out = String::with_capacity(body.len());
    for line in body.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with("```") {
            fenced = !fenced;
            out.push_str(line);
            continue;
        }
        if fenced {
            out.push_str(line);
        } else {
            out.push_str(&escape_refs(line, &labels));
        }
    }
    out
}

/// Every `<name>` label the document defines, outside fenced code and
/// `#(…)`/`#{…}`/string regions.
fn collect_labels(body: &str) -> HashSet<String> {
    let mut labels = HashSet::new();
    let mut fenced = false;
    for line in body.lines() {
        let t = line.trim_start();
        if t.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let cs: Vec<char> = line.chars().collect();
        for i in 0..cs.len() {
            if cs[i] != '<' || in_code(line, i) {
                continue;
            }
            let mut j = i + 1;
            while j < cs.len() && mark_ident(cs[j]) {
                j += 1;
            }
            if j > i + 1
                && cs.get(j) == Some(&'>')
                && (cs[i + 1].is_alphanumeric() || cs[i + 1] == '_')
            {
                labels.insert(cs[i + 1..j].iter().collect());
            }
        }
    }
    labels
}

/// One line of markup: prepend `\` to each `@name` that names no
/// defined label and is not already escaped.
fn escape_refs(line: &str, labels: &HashSet<String>) -> String {
    let cs: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len() + 4);
    let mut i = 0usize;
    while i < cs.len() {
        let c = cs[i];
        if c == '@' && (i == 0 || cs[i - 1] != '\\') && !in_code(line, i) {
            let mut j = i + 1;
            while j < cs.len() && mark_ident(cs[j]) {
                j += 1;
            }
            // Typst leaves a trailing `.` or `:` out of a ref (it ends
            // the sentence), so `see @eq-a.` refs `eq-a`.
            while j > i + 1 && matches!(cs[j - 1], '.' | ':') {
                j -= 1;
            }
            if j > i + 1 && (cs[i + 1].is_alphanumeric() || cs[i + 1] == '_') {
                let name: String = cs[i + 1..j].iter().collect();
                if !labels.contains(&name) {
                    out.push('\\');
                }
                out.push('@');
                out.push_str(&name);
                i = j;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}
/// Markdown-shaped heading lines become Typst headings before compile:
/// `# ` … `###### ` at the start of a line (after any indent) turn into
/// `= ` … `====== `. This is safe because Typst code never writes a `#`
/// followed by a space: `#name`, `#(`, `#[`, `#{` and `#m.x` holes all
/// start with something else, so they stay as written. Each `#` becomes
/// one `=` and the indent stays, so an error's line and column in the
/// card do not move. A closing run (`## Title ##`) becomes spaces, which
/// Typst trims. Lines inside a ``` fence or inside `$…$` math pass
/// through. Seven or more hashes are not a heading; `stray_hashes` then
/// makes them characters.
// r[impl app.prose.md-heading]
fn markdown_headings(body: &str) -> String {
    let mut fenced = false;
    let mut math = false;
    let mut out = String::with_capacity(body.len());
    for line in body.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with("```") {
            fenced = !fenced;
            out.push_str(line);
            continue;
        }
        if fenced {
            out.push_str(line);
            continue;
        }
        let at_math = math;
        if math_dollars(line) % 2 == 1 {
            math = !math;
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if at_math || hashes == 0 || hashes > 6 || !t[hashes..].starts_with(' ') {
            out.push_str(line);
            continue;
        }
        let indent = &line[..line.len() - t.len()];
        let (text, eol) = match t.strip_suffix('\n') {
            Some(x) => (x, "\n"),
            None => (t, ""),
        };
        let (text, cr) = match text.strip_suffix('\r') {
            Some(x) => (x, "\r"),
            None => (text, ""),
        };
        out.push_str(indent);
        out.push_str(&"=".repeat(hashes));
        out.push_str(&drop_closing_hashes(&text[hashes..]));
        out.push_str(cr);
        out.push_str(eol);
    }
    out
}

/// A Markdown heading's optional closing run (`## Title ##`): hashes
/// after a space at the line's end become spaces, so columns hold.
fn drop_closing_hashes(rest: &str) -> String {
    let trimmed = rest.trim_end();
    let run = trimmed.len() - trimmed.trim_end_matches('#').len();
    let before = &trimmed[..trimmed.len() - run];
    if run == 0 || !before.ends_with(' ') || before.trim().is_empty() {
        return rest.to_string();
    }
    format!("{before}{}{}", " ".repeat(run), &rest[trimmed.len()..])
}

/// The `$` signs on a line that open or close math: not escaped, not in
/// inline raw, not in a string or code group. An odd count leaves the
/// line inside math for the lines after it.
fn math_dollars(line: &str) -> usize {
    let cs: Vec<char> = line.chars().collect();
    let mut raw = false;
    let mut n = 0;
    for (i, &c) in cs.iter().enumerate() {
        if c == '`' {
            raw = !raw;
        } else if c == '$' && !raw && (i == 0 || cs[i - 1] != '\\') && !in_code(line, i) {
            n += 1;
        }
    }
    n
}

/// Markdown bold, `**words**`, becomes Typst strong, `*words*`. In Typst
/// `**` is an empty strong toggle, so the Markdown spelling typesets the
/// words plain, and no author writes an empty strong on purpose. The
/// rewrite fires only where the reading is certain: a pair of exactly two
/// stars on one line, the opener not after a letter or digit and followed
/// by a non-space, the closer after a non-space and not before a letter
/// or digit, outside raw text, fences, math, strings and code. Anything
/// else (`2**10`, `***`, a lone `**`) stays as written. Each converted
/// pair moves the columns after it on that line one or two to the left.
// r[impl app.prose.md-bold]
fn markdown_bold(body: &str) -> String {
    let mut fenced = false;
    let mut math = false;
    let mut out = String::with_capacity(body.len());
    for line in body.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            out.push_str(line);
            continue;
        }
        let at_math = math;
        if math_dollars(line) % 2 == 1 {
            math = !math;
        }
        if fenced || at_math || !line.contains("**") {
            out.push_str(line);
            continue;
        }
        out.push_str(&bold_line(line));
    }
    out
}

/// One line of `markdown_bold`.
fn bold_line(line: &str) -> String {
    let cs: Vec<char> = line.chars().collect();
    // where a `**` run of exactly two may stand, outside raw/math/code
    let mut free = vec![false; cs.len()];
    let (mut raw, mut dollar) = (false, false);
    for (i, &c) in cs.iter().enumerate() {
        if c == '`' {
            raw = !raw;
        } else if c == '$' && !raw && (i == 0 || cs[i - 1] != '\\') && !in_code(line, i) {
            dollar = !dollar;
        }
        free[i] = !raw && !dollar && c == '*' && !in_code(line, i);
    }
    let star = |i: usize| cs.get(i) == Some(&'*');
    let pair_at = |i: usize| {
        free[i]
            && i + 1 < cs.len()
            && free[i + 1]
            && (i == 0 || (!star(i - 1) && cs[i - 1] != '\\'))
            && !star(i + 2)
    };
    let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric());
    let mut drop = vec![false; cs.len()];
    let mut i = 0;
    while i < cs.len() {
        let opens = pair_at(i)
            && !word(i.checked_sub(1).and_then(|j| cs.get(j)))
            && cs.get(i + 2).is_some_and(|c| !c.is_whitespace());
        if !opens {
            i += 1;
            continue;
        }
        let close = (i + 3..cs.len().saturating_sub(1)).find(|&j| {
            pair_at(j) && !cs[j - 1].is_whitespace() && !word(cs.get(j + 2))
        });
        match close {
            Some(j) => {
                drop[i] = true;
                drop[j] = true;
                i = j + 2;
            }
            None => i += 2,
        }
    }
    cs.iter().zip(drop).filter(|(_, d)| !d).map(|(c, _)| *c).collect()
}

fn rasterize(
    doc: &PagedDocument,
    pixel_per_pt: f32,
    view: Option<(f64, f64)>,
) -> Result<Render, String> {
    let raw_page = doc
        .pages()
        .first()
        .ok_or_else(|| "Typst produced no pages".to_string())?;
    let fitted_page = expand_auto_page_bounds(raw_page);
    let page = &fitted_page;
    let mut link_rects = Vec::new();
    collect_links(&page.frame, Transform::identity(), &mut link_rects);
    let doc_size = page.frame.size();
    let doc_h_pt = doc_size.y.to_pt();
    // The raster window: the whole frame, or the requested y-slice of it.
    // `y0_pt` is where the pixmap's row 0 sits in document points.
    let (y0_pt, win_size) = match view {
        Some((y0, y1)) => {
            let y0 = y0.clamp(0.0, doc_h_pt);
            let y1 = y1.clamp(y0, doc_h_pt);
            if y1 <= y0 {
                return Err("typeset slice outside the document".to_string());
            }
            (y0, Size::new(doc_size.x, Abs::pt(y1 - y0)))
        }
        None => (0.0, doc_size),
    };
    // A page's height is unbounded (`height: auto`) — a giant document
    // rasterized at full ppp can exceed wasm32's ~2GB Vec ceiling. Scale
    // the *render* down to a pixel budget before the pixmap exists; the
    // post-clamp below still caps either edge at MAX_EDGE.
    // Also never render past what MAX_EDGE keeps: a deep zoom asks for
    // ppp 8, and a tall cell at 8 was a ~400MB pixmap (plus copies) only
    // to be nearest-downscaled to MAX_EDGE, enough to OOM or time out
    // the eval worker, which re-bakes on restart and fails again. The
    // window (not the document) is what counts: a slice's memory is
    // bounded by the viewport, so tall docs stop tripping this at all.
    const MAX_PIXELS: f32 = (4096.0 * 4096.0) * 6.0; // ≈380MB of RGBA
    let (w_pt, h_pt) = (win_size.x.to_pt() as f32, win_size.y.to_pt() as f32);
    let full_px = (w_pt * pixel_per_pt) * (h_pt * pixel_per_pt);
    let mut scale = if full_px > MAX_PIXELS {
        pixel_per_pt * (MAX_PIXELS / full_px).sqrt()
    } else {
        pixel_per_pt
    };
    let edge_pt = w_pt.max(h_pt);
    if edge_pt > 0.0 {
        scale = scale.min(MAX_EDGE as f32 / edge_pt);
    }
    // A slice rasterizes the full frame inside a group shifted so `y0_pt`
    // lands on row 0, the pixmap's own bounds clip everything outside
    // the window, so no clip curve is needed (one would also push every
    // glyph through typst_render's slower mask path and invite
    // off-by-transform bugs). The inner frame is forced `Soft` so the
    // group takes the plain translate branch rather than the hard-frame
    // container juggling; layout is long done, kind only steers the
    // renderer now.
    let win_page;
    let render_page = if y0_pt > 0.0 || win_size.y < doc_size.y {
        let mut inner = page.frame.clone();
        inner.set_kind(typst::layout::FrameKind::Soft);
        let mut frame = Frame::soft(win_size);
        let mut group = GroupItem::new(inner);
        group.transform = Transform::translate(Abs::zero(), Abs::pt(-y0_pt));
        frame.push(Point::zero(), FrameItem::Group(group));
        win_page = Page {
            frame,
            ..page.clone()
        };
        &win_page
    } else {
        page
    };
    let opts = typst_render::RenderOptions {
        pixel_per_pt: typst::utils::Scalar::new(scale as f64),
        render_bleed: false,
    };
    let pixmap = typst_render::render(render_page, &opts);
    let mut width = pixmap.width();
    let mut height = pixmap.height();
    if width == 0 || height == 0 {
        return Err("Typst produced an empty page".to_string());
    }
    let mut rgba = unpremultiply(pixmap.data());
    if width.max(height) > MAX_EDGE {
        let scale = MAX_EDGE as f32 / width.max(height) as f32;
        width = ((width as f32) * scale).max(1.0).round() as u32;
        height = ((height as f32) * scale).max(1.0).round() as u32;
        rgba = nearest_resize(
            pixmap.data(),
            pixmap.width(),
            pixmap.height(),
            width,
            height,
        );
        rgba = unpremultiply(&rgba);
    }
    // Link rects and the baseline come back in page points; fold them
    // into bitmap pixels through the *effective* scale (render scale ×
    // any MAX_EDGE downscale) so the regions track the actual pixels
    // they overlay. Everything is *document-space* (measured from the
    // document top, not the pixmap's) so a slice positions identically
    // to a full bake.
    let k = width as f64 / doc_size.x.to_pt();
    let mut baseline_pt = None;
    collect_baseline(&page.frame, Transform::identity(), &mut baseline_pt);
    // A slice drops links fully outside its window, their hit regions
    // can't be seen, let alone clicked.
    let y1_pt = y0_pt + win_size.y.to_pt();
    let links = link_rects
        .into_iter()
        .filter(|(_, lo, hi)| hi.y.to_pt() > y0_pt && lo.y.to_pt() < y1_pt)
        .map(|(dest, lo, hi)| RenderLink {
            dest,
            x: (lo.x.to_pt() * k) as f32,
            y: (lo.y.to_pt() * k) as f32,
            w: ((hi.x - lo.x).to_pt() * k) as f32,
            h: ((hi.y - lo.y).to_pt() * k) as f32,
        })
        .collect();
    Ok(Render {
        width,
        height,
        rgba,
        // Effective px/pt, `k`, not `scale`, so callers that divide the
        // pixel dims by `ppp` also see through any MAX_EDGE downscale.
        ppp: k as f32,
        links,
        baseline: baseline_pt.map(|y| (y * k) as f32),
        y0: (y0_pt * k).round() as u32,
        doc_h: (doc_h_pt * k).round() as u32,
        labels: probe_labels(doc),
    })
}

/// Read back what `LABEL_PROBE` recorded. `None` when the document
/// numbers nothing.
fn probe_labels(doc: &PagedDocument) -> Option<String> {
    let label = Label::new(PicoStr::intern("nina-labels"))?;
    let elem = doc.introspector().query_label(label).ok()?;
    let meta = elem.to_packed::<MetadataElem>()?;
    let json = serde_json::to_string(&meta.value).ok()?;
    (json != r#"{"labels":[],"counts":{},"heads":[]}"#).then_some(json)
}

/// `typst_render` returns premultiplied RGBA; the page's image path wants
/// straight alpha.
fn unpremultiply(data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    for px in out.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            px[0] = ((px[0] as u32 * 255) / a).min(255) as u8;
            px[1] = ((px[1] as u32 * 255) / a).min(255) as u8;
            px[2] = ((px[2] as u32 * 255) / a).min(255) as u8;
        }
    }
    out
}

fn nearest_resize(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut out = vec![0; (dw * dh * 4) as usize];
    for y in 0..dh {
        let sy = y * sh / dh;
        for x in 0..dw {
            let sx = x * sw / dw;
            let si = ((sy * sw + sx) * 4) as usize;
            let di = ((y * dw + x) * 4) as usize;
            out[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    out
}

/// A `World` that sees one in-memory source, caller-provided project files
/// (a page's named blob cells), and runtime-loaded Typst `@namespace/name:ver`
/// packages, with nothing embedded statically in the binary.
struct TypstWorld<'a> {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: &'a fonts::FontSet,
    source: Source,
    files: Option<&'a HashMap<String, Vec<u8>>>,
    packages: &'a PackageStore,
    injected_packages: &'a PackageStore,
    source_cache: &'a Mutex<HashMap<FileId, Source>>,
    /// Per-compile cache for project files (`self.files`) so Typst does not
    /// re-run `prose_of` and re-parse `.memex`/`.typ` sources on every `World::source`
    /// lookup during layout and cross-referencing. Dropped when this compile ends.
    local_source_cache: Mutex<HashMap<FileId, Source>>,
    /// Per-compile cache for project file bytes so `World::file` avoids repeated clones.
    local_file_cache: Mutex<HashMap<FileId, Bytes>>,
    /// Card kinds to strip from `.memex` sources, or `None` to read
    /// each source as it is. Only [`Typesetter::export_project`] sets it.
    memex_kinds: Option<&'a [String]>,
}

impl<'a> TypstWorld<'a> {
    fn new(
        fonts: &'a fonts::FontSet,
        source: String,
        files: Option<&'a HashMap<String, Vec<u8>>>,
        packages: &'a PackageStore,
        injected_packages: &'a PackageStore,
        source_cache: &'a Mutex<HashMap<FileId, Source>>,
    ) -> Self {
        let vpath = VirtualPath::new("/prose.typ").expect("a fixed, valid path");
        let id = FileId::new(RootedPath::new(VirtualRoot::Project, vpath));
        Self {
            library: LazyHash::new(Library::default()),
            book: LazyHash::new(fonts.book.clone()),
            fonts,
            source: Source::new(id, source),
            files,
            packages,
            injected_packages,
            source_cache,
            local_source_cache: Mutex::new(HashMap::new()),
            local_file_cache: Mutex::new(HashMap::new()),
            memex_kinds: None,
        }
    }

    /// Resolve raw bytes for `id`, returning `(bytes, cacheable)` where
    /// `cacheable` is true for persistent store packages (safe to memoize
    /// across compiles in `source_cache`).
    // r[impl app.prose.packages]
    fn resolve_bytes(&self, id: FileId) -> FileResult<(Bytes, bool)> {
        let rel = id.vpath().get_without_slash();
        match id.root() {
            VirtualRoot::Project => {
                if let Some(bytes) = self.files.and_then(|f| f.get(rel)) {
                    return Ok((Bytes::new(bytes.clone()), false));
                }
                Err(FileError::NotFound(id.vpath().get_with_slash().into()))
            }
            VirtualRoot::Package(spec) => {
                let spec_key = packages::spec_key(spec);
                // Per-call override map (`@namespace/name:version/rel`) wins
                // over persistent stores so callers can inject ephemeral files.
                if let Some(files) = self.files {
                    let full_key = format!("{spec_key}/{rel}");
                    if let Some(bytes) = files.get(&full_key) {
                        return Ok((Bytes::new(bytes.clone()), false));
                    }
                }
                if let Some(bytes) = self.packages.get(&spec_key, rel) {
                    return Ok((bytes, true));
                }
                if let Some(bytes) = self.injected_packages.get(&spec_key, rel) {
                    return Ok((bytes, true));
                }
                let prefix = format!("{spec_key}/");
                let pkg_present = self.packages.has_package(&spec_key)
                    || self.injected_packages.has_package(&spec_key)
                    || self
                        .files
                        .is_some_and(|f| f.keys().any(|k| k.starts_with(&prefix)));
                if pkg_present {
                    Err(FileError::NotFound(id.vpath().get_with_slash().into()))
                } else {
                    Err(FileError::Package(PackageError::NotFound(spec.clone())))
                }
            }
        }
    }
}

impl World for TypstWorld<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }

    fn main(&self) -> FileId {
        self.source.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.source.id() {
            return Ok(self.source.clone());
        }
        if let Some(cached) = self.local_source_cache.lock().unwrap().get(&id).cloned() {
            return Ok(cached);
        }
        if let Some(cached) = self.source_cache.lock().unwrap().get(&id).cloned() {
            return Ok(cached);
        }
        let (bytes, cacheable) = self.resolve_bytes(id)?;
        let text = std::str::from_utf8(bytes.as_slice()).map_err(|_| FileError::InvalidUtf8)?;
        let src = match self.memex_kinds {
            Some(kinds) if memex::is_memex_path(id.vpath().get_without_slash()) => {
                let (prose, unclosed) = memex::prose_of(text, kinds);
                if !unclosed.is_empty() {
                    let why = format!("the `{unclosed}` card fence has no closing fence");
                    return Err(FileError::Other(Some(why.into())));
                }
                Source::new(id, prose)
            }
            _ => Source::new(id, text.to_string()),
        };
        if cacheable {
            self.source_cache.lock().unwrap().insert(id, src.clone());
        } else {
            self.local_source_cache
                .lock()
                .unwrap()
                .insert(id, src.clone());
        }
        Ok(src)
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if let Some(cached) = self.local_file_cache.lock().unwrap().get(&id).cloned() {
            return Ok(cached);
        }
        let (bytes, cacheable) = self.resolve_bytes(id)?;
        if !cacheable {
            self.local_file_cache
                .lock()
                .unwrap()
                .insert(id, bytes.clone());
        }
        Ok(bytes)
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.get(index)
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fontnorm_doc(family: &str, size: f64, leading: f64, auto: bool) -> String {
        let height = if auto { "auto" } else { "841.89pt" };
        let body = "Nina pages mix ordinary prose, numbers, inline code and references. Invoices total 1,234.50, measurements span 18-42 mm, and readers scan headings before paragraphs. Typography is the rhythm of lines, the length of a measure, and the number of page turns a reader must make. ".repeat(18);
        format!(
            "#set page(width: 595.28pt, height: {height}, margin: (x: 54pt, y: 54pt))\n#set text(font: \"{family}\", size: {size:.3}pt)\n#set par(leading: {leading:.3}em, justify: true)\n= Font normalization corpus\n\n{body}"
        )
    }

    fn fontnorm_measure(ts: &mut Typesetter, family: &str, size: f64, leading: f64) -> (usize, f64) {
        let fixed = fontnorm_doc(family, size, leading, false);
        let pages = ts.render_document_svg_pages(&fixed, None).unwrap().len();
        let auto = fontnorm_doc(family, size, leading, true);
        let auto_pages = ts.render_document_svg_pages(&auto, None).unwrap();
        (pages, auto_pages.first().map(|p| p.h_pt).unwrap_or(0.0))
    }

    /// Serif reference to monospace stress corpus. This is automated even
    /// though the wider catalog report needs downloaded fonts: these two
    /// faces are already embedded test fixtures.
    #[test]
    fn corpus_normalization_bounds_serif_to_mono_height_drift() {
        let reference = extract_metrics(include_bytes!("../fonts/LibertinusSerif-Regular.otf")).unwrap();
        let mono = extract_metrics(include_bytes!("../fonts/DejaVuSansMono.ttf")).unwrap();
        let norm = normalize(&reference, &mono, 0.65);
        let mut ts = Typesetter::new();
        let (ref_pages, ref_height) = fontnorm_measure(&mut ts, &reference.family, 13.0, 0.65);
        let (raw_pages, raw_height) = fontnorm_measure(&mut ts, &mono.family, 13.0, 0.65);
        let (norm_pages, norm_height) = fontnorm_measure(&mut ts, &mono.family, 13.0 * norm.scale, norm.leading_em);
        assert!(ref_pages > 0 && raw_pages > 0 && norm_pages > 0);
        let raw_ratio = raw_height / ref_height;
        let norm_ratio = norm_height / ref_height;
        assert!(
            (norm_ratio - 1.0).abs() < (raw_ratio - 1.0).abs() * 0.75,
            "normalization should move mono height closer to reference: raw {raw_height:.1}pt ({raw_ratio:.3}x), normalized {norm_height:.1}pt ({norm_ratio:.3}x), scale {:.3}, leading {:.3}",
            norm.scale,
            norm.leading_em,
        );
    }

    // r[verify app.prose.check]
    #[test]
    fn check_places_a_parse_error_on_the_card_line() {
        let mut ts = Typesetter::new();
        // the market ledger card d99174e7: code in Typst prose
        let d = ts.check("", "\n\nfirst line\nbeval(\"(i+1)*2%8<4\",1)\nlast", false);
        assert!(!d.is_empty(), "the stray `<` opens a label that never closes");
        assert!(d.iter().all(|e| e.syntax));
        let label = d.iter().find(|e| e.message.contains("unclosed label")).expect("unclosed label");
        // two blank lines the trim drops still count: the code is line 4
        assert_eq!(label.line, 4, "{d:?}");
        assert_eq!(label.col, 17, "{d:?}");
        assert!(ts.check("", "Plain *prose* with `code`.", true).is_empty());
        assert!(ts.check("", "   ", true).is_empty());
    }

    #[test]
    fn check_full_finds_names_and_skips_the_prelude() {
        let mut ts = Typesetter::new();
        let d = ts.check("", "ok\n#nosuchfn(1)", false);
        assert!(d.is_empty(), "an unknown name is not a parse error: {d:?}");
        let d = ts.check("", "ok\n#nosuchfn(1)", true);
        assert_eq!(d.len(), 1, "{d:?}");
        assert!(!d[0].syntax && d[0].message.contains("unknown variable"), "{d:?}");
        assert_eq!((d[0].line, d[0].col), (2, 2), "{d:?}");
        // a name the prelude defines is fine, and an error inside the
        // prelude is line 0, not a line of the card
        assert!(ts.check("#let nosuchfn(x) = x\n", "ok\n#nosuchfn(1)", true).is_empty());
        let d = ts.check("#let a = (\n", "fine", false);
        assert!(d.iter().any(|e| e.line == 0), "{d:?}");
    }

    #[test]
    fn renders_prose_to_rgba() {
        let mut ts = Typesetter::new();
        let r = ts
            .render("= Hello\n\nSome *typeset* prose.", 200.0, 2.0, "#1b1b1b")
            .unwrap()
            .expect("non-empty markup renders");
        assert!(r.width > 0 && r.height > 0);
        assert_eq!(r.rgba.len(), (r.width * r.height * 4) as usize);
        // Text must land somewhere: at least one pixel is dark-ish.
        assert!(
            r.rgba.chunks(4).any(|px| px[0] < 128 && px[3] > 128),
            "expected typeset ink in the pixmap"
        );
    }

    #[test]
    fn deep_zoom_renders_at_the_edge_cap_not_past_it() {
        // a tall cell at the max ppp: the bake comes back at MAX_EDGE
        // with an honest effective ppp, never a giant intermediate.
        let mut ts = Typesetter::new();
        let tall = "Line of prose.\n\n".repeat(120);
        let r = ts
            .render(&tall, 400.0, 8.0, "#1b1b1b")
            .unwrap()
            .expect("renders");
        assert!(
            r.width.max(r.height) <= MAX_EDGE,
            "{}x{}",
            r.width,
            r.height
        );
        assert!(r.height > MAX_EDGE / 2, "{}x{}", r.width, r.height);
        assert!(r.ppp < 8.0 && r.ppp > 0.0);
        assert!(r.rgba.chunks(4).any(|px| px[0] < 128 && px[3] > 128));
    }

    // r[verify app.prose.cash-recovery]
    #[test]
    fn cash_dollars_recover_visibly() {
        // the normie case: one unclosed currency dollar recovers, and
        // the recovery carries the visible marker
        let r = cash_dollars("the birth costs $5,000 out of pocket");
        assert!(r.contains("#underline("), "{r}");
        assert!(r.contains("[\\$]"), "{r}");
        assert!(!r.replace("\\$", "").contains('$'), "no bare dollar survives: {r}");
        // real math is untouched: letters end the numeric run
        assert_eq!(cash_dollars("$x^2$ alone"), "$x^2$ alone");
        assert_eq!(cash_dollars("the ratio $5x$ holds"), "the ratio $5x$ holds");
        // arithmetic openers stay math: an operator ends the run
        assert_eq!(cash_dollars("see $2+3=5$ here"), "see $2+3=5$ here");
        // paired dollars never change, even currency-shaped ones
        assert_eq!(cash_dollars("$5 and $10"), "$5 and $10");
        // mixed: the currency dollar was the unclosed one, math survives
        let r = cash_dollars("math $x^2$ costs $5");
        assert_eq!(r.matches("#underline(").count(), 1, "{r}");
        assert!(r.contains("$x^2$"), "{r}");
        // several currency signs: all of them were the imbalance
        let r = cash_dollars("pays $5 or $10 or $15 monthly");
        assert_eq!(r.matches("#underline(").count(), 3, "{r}");
        // an unclosed non-currency dollar keeps its honest error
        assert_eq!(cash_dollars("math $x never"), "math $x never");
        // already-escaped dollars are not positions at all
        assert_eq!(cash_dollars("costs \\$5 fine"), "costs \\$5 fine");
        // currency inside a fence stays as written
        assert_eq!(cash_dollars("```\ncosts $5\n```"), "```\ncosts $5\n```");
    }

    // r[verify app.prose.stray-hash]
    #[test]
    fn stray_hashes_become_characters() {
        assert_eq!(stray_hashes("see C# and F#."), "see C\\# and F\\#.");
        assert_eq!(stray_hashes("DONE. ## our protocol"), "DONE. \\#\\# our protocol");
        // code, strings, raw, fences and escapes stay as written
        for keep in [
            "#text(fill: red)[a]",
            "#let x = 1",
            "#{ 1 }",
            "#(1 + 1) and #[x] and #\"s\"",
            "a #1 b",
            "#text(fill: rgb(\"#c00\"))[a]",
            "inline `C#` raw",
            "already \\# escaped",
            // an atom in backticks is raw, and a `#m.` hole is code
            // (r[verify lina.atom.literal])
            "raise `#EmptyList` or `#ParseError(line: 3)`",
            "the total is #m.total today",
        ] {
            assert_eq!(stray_hashes(keep), keep, "{keep}");
        }
        assert_eq!(stray_hashes("```\nC# in a fence\n```\n"), "```\nC# in a fence\n```\n");
        // and the whole card now typesets
        let mut ts = Typesetter::new();
        let r = ts.render_svg("Experiment status: DONE, stable. ## our protocol FINAL\n\nC# and F#.", 300.0, "#1b1b1b", None);
        assert!(matches!(r, Ok(Some(_))), "{:?}", r.err());
    }

    // r[verify app.prose.md-heading]
    #[test]
    fn markdown_headings_every_level() {
        for n in 1..=6 {
            let md = format!("{} Title {n}\n\nbody", "#".repeat(n));
            assert_eq!(markdown_headings(&md), format!("{} Title {n}\n\nbody", "=".repeat(n)));
        }
        // seven hashes are not a heading; the indent and the line ends stay
        assert_eq!(markdown_headings("####### no"), "####### no");
        assert_eq!(markdown_headings("  ## In\r\nx"), "  == In\r\nx");
        // a closing run becomes spaces, a C# at the end stays
        assert_eq!(markdown_headings("## Title ##"), "== Title   ");
        assert_eq!(markdown_headings("## Learn C#"), "== Learn C#");
        // Typst reads each level as that heading level
        let mut ts = Typesetter::new();
        let src = "#set heading(numbering: \"1.\")\n# A\n\n## B\n\n### C\n\n#### D\n\n##### E\n\n###### F\n\nbody";
        assert!(check_syntax("", src).is_empty(), "{:?}", check_syntax("", src));
        let r = ts.render_svg(src, 300.0, "#1b1b1b", None).unwrap().unwrap();
        let j: serde_json::Value = serde_json::from_str(r.labels.as_deref().unwrap()).unwrap();
        assert_eq!(j["heads"], serde_json::json!([1, 2, 3, 4, 5, 6]));
        // an indented one is still a heading
        let src = "#set heading(numbering: \"1.\")\nx\n\n  ## B\n\ny";
        let r = ts.render_svg(src, 300.0, "#1b1b1b", None).unwrap().unwrap();
        let j: serde_json::Value = serde_json::from_str(r.labels.as_deref().unwrap()).unwrap();
        assert_eq!(j["heads"], serde_json::json!([2]));
    }

    // r[verify app.prose.md-heading]
    #[test]
    fn markdown_headings_leave_code_raw_and_math() {
        for keep in [
            "#let x = 1",
            "#m.total is the total",
            "#[content] and #(1 + 1) and #{ 2 }",
            "#text(fill: red)[a]",
            "a line with # mid-line",
            "```\n# not a heading\n## nor this\n```",
            "$\n# x\n$",
        ] {
            assert_eq!(markdown_headings(keep), keep, "{keep}");
        }
        // after the math closes, headings work again
        assert_eq!(markdown_headings("$ a $\n# H"), "$ a $\n= H");
        // a heading with inline code typesets, and the code stays raw
        let md = "## The `#memo` field\n\nIt holds `#{x}`.";
        assert_eq!(nina_markup(md), "== The `#memo` field\n\nIt holds `#{x}`.");
        let mut ts = Typesetter::new();
        assert!(matches!(ts.render_svg(md, 300.0, "#1b1b1b", None), Ok(Some(_))));
        assert!(check_syntax("", md).is_empty());
    }

    // r[verify app.prose.md-heading]
    #[test]
    fn markdown_heading_keeps_error_positions() {
        // an unclosed delimiter on the line after a heading, and one on
        // the heading line itself: line and column as the author typed
        let md = "## Heading\nok then #f(1 more";
        let d = check_syntax("", md);
        assert!(!d.is_empty(), "expected an error");
        assert_eq!((d[0].line, d[0].col), (2, 11), "{d:?}");
        // an indented heading keeps its indent, on the first line too
        for (md, line) in [("  ### See #f(", 1), ("x\n  ### See #f(", 2)] {
            let d = check_syntax("", md);
            assert!(!d.is_empty(), "expected an error");
            assert_eq!((d[0].line, d[0].col), (line, 13), "{md:?}: {d:?}");
        }
    }

    // r[verify app.prose.md-bold]
    #[test]
    fn markdown_bold_maps_only_certain_pairs() {
        assert_eq!(markdown_bold("a **bold** word"), "a *bold* word");
        assert_eq!(markdown_bold("**two** and **three words**"), "*two* and *three words*");
        for keep in [
            "2**10 and 3**4",
            "***both***",
            "a lone ** here",
            "** spaced **",
            "`**raw**`",
            "$a ** b$ and $**x**$",
            "#text(\"**s**\")",
            "```\n**fenced**\n```",
            "*typst strong*",
        ] {
            assert_eq!(markdown_bold(keep), keep, "{keep}");
        }
        let mut ts = Typesetter::new();
        assert!(matches!(ts.render_svg("Markdown **bold** works.", 300.0, "#1b1b1b", None), Ok(Some(_))));
    }

    // r[verify app.prose.labels]
    #[test]
    fn label_probe_reports_numbers_and_counts() {
        let mut ts = Typesetter::new();
        let src = "#set math.equation(numbering: \"(1)\")\n\
                   #counter(math.equation).update(4)\n\
                   $ a = b $ <eq-a>\n\n$ c = d $ and inline $e$ is not numbered.\n\n\
                   #figure(kind: \"theorem\", supplement: [Theorem], numbering: \"1\")[x] <thm-x>";
        let r = ts.render_svg(src, 300.0, "#1b1b1b", None).unwrap().unwrap();
        let j: serde_json::Value = serde_json::from_str(r.labels.as_deref().unwrap()).unwrap();
        let labels = j["labels"].as_array().unwrap();
        let eq = labels.iter().find(|l| l["name"] == "eq-a").unwrap();
        assert_eq!(eq["num"], "5", "the seeded counter carries into the number");
        assert_eq!(eq["shown"], "(5)");
        assert_eq!(eq["kind"], "eq");
        let th = labels.iter().find(|l| l["name"] == "thm-x").unwrap();
        assert_eq!(th["sup"], "Theorem");
        assert_eq!(th["kind"], "fig:theorem");
        assert_eq!(j["counts"]["eq"], 2, "unlabelled numbered displays count too");
        assert_eq!(j["counts"]["fig:theorem"], 1);
        // Plain prose numbers nothing: no probe payload.
        let plain = ts.render_svg("Just *words*.", 300.0, "#1b1b1b", None).unwrap().unwrap();
        assert!(plain.labels.is_none());
    }

    // r[verify app.prose.labels]
    #[test]
    fn foreign_label_stands_in_and_resolves() {
        // What prose.ts prepends for a label defined on another card: a
        // stand-in so the ref is not escaped as a mention, and a show
        // rule that prints the other card's number.
        let mut ts = Typesetter::new();
        let src = "#let nina-refs = (\"eq-w\": (\"(3)\", \"c1\"))\n\
                   #show ref: it => { let t = nina-refs.at(str(it.target), default: none); if t == none { it } else { link(\"lit-card:\" + t.at(1), t.at(0)) } }\n\
                   #metadata(none) <eq-w>\n\
                   By @eq-w we are done; ask @devon.";
        let r = ts.render_svg(src, 300.0, "#1b1b1b", None).unwrap().unwrap();
        assert!(r.links.iter().any(|l| l.dest == "lit-card:c1"), "{:?}", r.links);
        assert!(nina_markup("ask @devon").contains("\\@devon"));
        // A ref that ends a sentence still names its label.
        let end = "$ x $ <eq-x>\n\nSee @eq-x.";
        assert!(!nina_markup(end).contains("\\@eq-x"), "{}", nina_markup(end));
    }

    #[test]
    fn label_probe_keeps_geometry() {
        // The probe is invisible: one line of prose stays one line high.
        let mut ts = Typesetter::new();
        let one = ts.render_svg("one line", 300.0, "#1b1b1b", None).unwrap().unwrap();
        assert!(one.h_pt < 30.0, "h = {}", one.h_pt);
    }

    #[test]
    fn svg_bake_carries_geometry_and_links() {
        let mut ts = Typesetter::new();
        let r = ts
            .render_svg(
                "= Title\n\nSee [[Some Page|the link]] here.",
                200.0,
                "#1b1b1b",
                None,
            )
            .unwrap()
            .expect("non-empty markup renders");
        assert!(r.svg.contains("<svg") && r.svg.contains("viewBox"));
        assert!(r.w_pt > 0.0 && r.h_pt > 0.0);
        assert_eq!(r.links.len(), 1);
        assert_eq!(r.links[0].dest, "lit-page:Some Page");
        assert!(r.baseline.is_some());
        // Empty markup is a skip, not an error.
        assert!(ts.render_svg("", 200.0, "#1b1b1b", None).unwrap().is_none());
    }

    /// `measure` gives the size a `render` bakes, at one pixel per point.
    #[test]
    fn measure_matches_the_render_size() {
        let mut ts = Typesetter::new();
        let md = "A line of prose.\n\nAnother line.";
        let (w, h) = ts.measure(md, 300.0, "#1b1b1b").unwrap().expect("measures");
        let r = ts.render(md, 300.0, 1.0, "#1b1b1b").unwrap().expect("renders");
        assert!((w - r.width as f64).abs() <= 1.0, "w {w} vs {}", r.width);
        assert!((h - r.height as f64).abs() <= 1.0, "h {h} vs {}", r.height);
        assert!(ts.measure("", 300.0, "#1b1b1b").unwrap().is_none());
    }

    /// The viewport-sliced path: a tall doc bakes only the requested
    /// y-window. The slice must be pixel-identical to the same rows of
    /// the full bake, same ink, shifted and clipped, not re-laid-out,
    /// and report its placement (`y0`/`doc_h`) in document space.
    #[test]
    fn slice_renders_only_the_window_at_full_density() {
        let mut ts = Typesetter::new();
        // ~200 lines tall at 400pt, beyond a full bake's pixel budget
        // at ppp 8, so the whole-render path must downscale.
        let tall = "Line of sliced prose.\n\n".repeat(200);
        let full = ts
            .render(&tall, 400.0, 8.0, "#1b1b1b")
            .unwrap()
            .expect("renders");
        assert!(full.ppp < 8.0, "full bake must downscale: {}", full.ppp);
        // Whole-bake metadata: the pixmap IS the document (rounding at
        // the edge-cap downscale can drift a few px on huge docs).
        assert_eq!(full.y0, 0);
        assert!((full.doc_h as i32 - full.height as i32).abs() <= 8);

        // A window well inside the doc, at an offset that lands on whole
        // pixels at BOTH densities (100pt·2 = 200px, 100pt·8 = 800px).
        let s8 = ts
            .render_slice(&tall, 400.0, 8.0, "#1b1b1b", None, (100.0, 220.0))
            .unwrap()
            .expect("slice renders");
        // Deep zoom keeps full density now, the window, not the doc, is
        // what the pixel budget sees. This is the entire point of the
        // slice path.
        assert!((s8.ppp - 8.0).abs() < 0.01, "slice ppp {}", s8.ppp);
        assert!((s8.height as i32 - 120 * 8).abs() <= 1, "h {}", s8.height);
        assert!((s8.y0 as i32 - 800).abs() <= 1, "y0 {}", s8.y0);
        assert!(s8.doc_h > s8.height + 800, "doc_h {}", s8.doc_h);
        assert!(s8.rgba.chunks(4).any(|px| px[0] < 128 && px[3] > 128));

        // Same window at ppp 2 must equal the same rows of a ppp-2 full
        // bake, proving the offset math puts real pixels, not guesses.
        let f2 = ts.render(&tall, 400.0, 2.0, "#1b1b1b").unwrap().unwrap();
        let s2 = ts
            .render_slice(&tall, 400.0, 2.0, "#1b1b1b", None, (100.0, 220.0))
            .unwrap()
            .unwrap();
        assert_eq!(s2.width, f2.width, "same wrap ⇒ same width");
        let (w, y0, h) = (s2.width as usize, s2.y0 as usize, s2.height as usize);
        let crop = &f2.rgba[(y0 * w * 4)..((y0 + h) * w * 4)];
        let diffs: Vec<usize> = s2
            .rgba
            .iter()
            .zip(crop)
            .enumerate()
            .filter_map(|(i, (a, b))| (a != b).then_some(i))
            .collect();
        if !diffs.is_empty() {
            let rows: Vec<usize> = diffs
                .iter()
                .map(|i| i / (w * 4))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            panic!(
                "{} byte diffs in rows {:?} (h={}): first at px {} slice={:?} full={:?}",
                diffs.len(),
                &rows[..rows.len().min(20)],
                h,
                diffs[0] / 4,
                &s2.rgba[diffs[0] / 4 * 4..diffs[0] / 4 * 4 + 4],
                &crop[diffs[0] / 4 * 4..diffs[0] / 4 * 4 + 4],
            );
        }
        assert!((s2.doc_h as i32 - f2.height as i32).abs() <= 1);
    }

    /// Slice link metadata: regions outside the window drop, regions
    /// inside keep *document-space* coordinates (so the host's `l.y·k`
    /// maps them onto the cell without a second coordinate system).
    #[test]
    fn slice_keeps_only_window_links_in_doc_space() {
        let mut ts = Typesetter::new();
        // One link early (inside the window), one near the end (outside).
        let mut markup = "Line.\n\n".repeat(8);
        markup.push_str("See #link(\"lit-page:in\")[inside].\n\n");
        markup.push_str(&"Line.\n\n".repeat(40));
        markup.push_str("See #link(\"lit-page:out\")[outside].\n\n");
        markup.push_str(&"Line.\n\n".repeat(8));
        // Locate `in` from a full bake, then take a window around it.
        let full = ts.render(&markup, 400.0, 2.0, "#1b1b1b").unwrap().unwrap();
        let in_link = full
            .links
            .iter()
            .find(|l| l.dest == "lit-page:in")
            .expect("inside link exists");
        let k = 2.0; // requested ppp, and nothing here trips the budgets
        let (y0_pt, y1_pt) = (in_link.y as f64 / k - 30.0, in_link.y as f64 / k + 30.0);
        assert!(full.links.iter().any(|l| l.dest == "lit-page:out"));

        let s = ts
            .render_slice(&markup, 400.0, 2.0, "#1b1b1b", None, (y0_pt, y1_pt))
            .unwrap()
            .unwrap();
        assert_eq!(s.links.len(), 1);
        assert_eq!(s.links[0].dest, "lit-page:in");
        // Doc-space: the y matches the full bake's region, not a
        // pixmap-local one (which would be ~30pt·2 = 60px).
        assert!((s.links[0].y - in_link.y).abs() < 1.0);
        assert!(s.links[0].y as f64 > y0_pt * k, "y stays doc-space");
        // A window beyond the document's end is an error, not a bake.
        assert!(ts
            .render_slice(&markup, 400.0, 2.0, "#1b1b1b", None, (99999.0, 100001.0))
            .is_err());
    }

    // r[verify app.theme.prose-links]
    #[test]
    fn links_bake_light_blue_under_a_light_ink() {
        assert_eq!(link_fill("#1b1b1b"), LINK_BLUE);
        assert_eq!(link_fill("#e4e4e4"), LINK_BLUE_DARK);
        assert_eq!(link_fill("nope"), LINK_BLUE);
        let mut ts = Typesetter::new();
        let r = ts
            .render("#link(\"https://mim.as\")[a link]", 200.0, 2.0, "#e4e4e4")
            .unwrap()
            .expect("non-empty markup renders");
        // Some opaque pixel in the link region is the dark-paper blue.
        let l = &r.links[0];
        let w = r.width as usize;
        let hit = (l.y as usize..(l.y + l.h) as usize + 4).any(|y| {
            (l.x as usize..(l.x + l.w) as usize).any(|x| {
                let i = (y * w + x) * 4;
                let px = r.rgba.get(i..i + 4).unwrap_or(&[0; 4]);
                px[3] > 200
                    && (px[0] as i32 - 0x7a).abs() < 24
                    && (px[1] as i32 - 0xa2).abs() < 24
                    && (px[2] as i32 - 0xf7).abs() < 24
            })
        });
        assert!(hit, "the link under a light ink bakes in {LINK_BLUE_DARK}");
    }

    #[test]
    fn links_come_back_with_hit_regions() {
        let mut ts = Typesetter::new();
        let r = ts
            .render(
                "See #link(\"https://mim.as\")[the site] and\n\
                 #link(\"docs.html?doc=tour\")[the docs].",
                200.0,
                2.0,
                "#1b1b1b",
            )
            .unwrap()
            .expect("non-empty markup renders");
        assert_eq!(r.links.len(), 2);
        // Destinations round-trip verbatim; regions are sane bitmap-px
        // rects inside the render bounds.
        let dests: Vec<&str> = r.links.iter().map(|l| l.dest.as_str()).collect();
        assert!(dests.contains(&"https://mim.as"));
        assert!(dests.contains(&"docs.html?doc=tour"));
        for l in &r.links {
            assert!(l.w > 0.0 && l.h > 0.0, "link has a real rect: {l:?}");
            assert!(
                l.x >= 0.0
                    && l.y >= 0.0
                    && l.x + l.w <= r.width as f32
                    && l.y + l.h <= r.height as f32,
                "link rect inside the bake: {l:?} vs {}x{}",
                r.width,
                r.height
            );
            // Link ink is blue AND underlined, the underline is what
            // marks it clickable vs merely-blue prose. It lands just
            // under the frame's link rect and a 1-px stroke antialiases,
            // so the test window reaches below the region and reads
            // partial alpha: some row near the bottom is mostly
            // link-blue (glyph descenders alone never fill a row).
            let (x0, x1) = (l.x as usize, (l.x + l.w) as usize);
            let underlined = ((l.y + l.h * 0.5) as usize..(l.y + l.h) as usize + 8)
                .take_while(|&y| y < r.height as usize)
                .any(|y| {
                    let row =
                        &r.rgba[(y * r.width as usize + x0) * 4..(y * r.width as usize + x1) * 4];
                    let blue = row
                        .chunks_exact(4)
                        .filter(|px| {
                            px[3] > 128
                                && (px[0] as i32 - 0x29).abs() < 64
                                && (px[1] as i32 - 0x66).abs() < 64
                                && (px[2] as i32 - 0xcc).abs() < 64
                        })
                        .count();
                    blue * 2 > x1 - x0
                });
            assert!(underlined, "link region has no underline: {l:?}");
        }
    }

    #[test]
    fn wikilinks_bake_as_page_links() {
        let mut ts = Typesetter::new();
        let r = ts
            .render(
                "Bare [[help-portals]] and labelled [[help-menu|the menu]].",
                200.0,
                2.0,
                "#1b1b1b",
            )
            .unwrap()
            .unwrap();
        let dests: Vec<&str> = r.links.iter().map(|l| l.dest.as_str()).collect();
        assert!(dests.contains(&"lit-page:help-portals"), "{dests:?}");
        assert!(dests.contains(&"lit-page:help-menu"), "{dests:?}");
    }

    #[test]
    fn wikilinks_to_urls_stay_external() {
        let mut ts = Typesetter::new();
        let r = ts
            .render(
                "Out: [[https://nina.family|the commons]], [[/docs/tour|docs]], [[file:/etc/passwd|nope]].",
                200.0,
                2.0,
                "#1b1b1b",
            )
            .unwrap()
            .unwrap();
        let dests: Vec<&str> = r.links.iter().map(|l| l.dest.as_str()).collect();
        assert_eq!(
            dests,
            ["https://nina.family", "/docs/tour", "file:/etc/passwd"],
            "{dests:?}"
        );
    }

    #[test]
    fn markup_without_links_yields_none() {
        let mut ts = Typesetter::new();
        let r = ts
            .render("Plain prose, no links.", 200.0, 2.0, "#1b1b1b")
            .unwrap()
            .unwrap();
        assert!(r.links.is_empty());
    }

    #[test]
    fn empty_markup_renders_nothing() {
        let mut ts = Typesetter::new();
        assert!(ts.render("   ", 200.0, 2.0, "#1b1b1b").unwrap().is_none());
    }

    #[test]
    fn bad_markup_is_an_error_not_a_panic() {
        let mut ts = Typesetter::new();
        assert!(ts.render("#let x =", 200.0, 2.0, "#1b1b1b").is_err());
    }

    #[test]
    fn files_resolver_serves_read_paths() {
        let mut ts = Typesetter::new();
        // no resolver. `#read` fails closed, exactly the old world
        assert!(ts
            .render("#read(\"x.txt\")", 200.0, 2.0, "#1b1b1b")
            .is_err());
        // the file map hands back the bytes; the doc typesets them
        let files = HashMap::from([("x.txt".to_string(), b"payload bytes".to_vec())]);
        let r = ts
            .render_with("#read(\"x.txt\")", 200.0, 2.0, "#1b1b1b", Some(&files))
            .unwrap()
            .expect("resolved file renders");
        assert!(r.width > 0 && r.height > 0);
    }

    /// A real wasm module through the resolver: `#plugin` instantiates it
    /// under wasmi, `ping()` answers, and the page typesets the result.
    /// This is the `seed.wasm` path end to end, minus the page.
    #[test]
    fn plugin_module_loads_and_calls() {
        let wat = r#"(module
            (import "typst_env" "wasm_minimal_protocol_send_result_to_host"
                (func $send (param i32 i32)))
            (memory (export "memory") 1)
            (data (i32.const 16) "pong, from the data segment")
            (func (export "ping") (result i32)
                (call $send (i32.const 16) (i32.const 27))
                (i32.const 0))
        )"#;
        let bytes = wat::parse_str(wat).unwrap();
        let mut ts = Typesetter::new();
        let files = HashMap::from([("seed.wasm".to_string(), bytes)]);
        let r = ts
            .render_with(
                "#let p = plugin(\"seed.wasm\")\nseal: #str(p.ping())",
                200.0,
                2.0,
                "#1b1b1b",
                Some(&files),
            )
            .unwrap()
            .expect("plugin markup renders");
        assert!(r.width > 0);
        // an unresolved path still fails closed, the file miss surfaces
        // as a compile error, not a wrong render
        assert!(ts
            .render_with(
                "#plugin(\"nope.wasm\")",
                200.0,
                2.0,
                "#1b1b1b",
                Some(&files)
            )
            .is_err());
    }


    /// `@handle` is Typst's ref syntax: undefined, it fails the whole
    /// bake. `mentions` escapes it so a handle renders as plain text.
    #[test]
    fn undefined_ref_renders_as_text() {
        let mut ts = Typesetter::new();
        assert!(mentions("hi @devon").contains("\\@devon"));
        let r = ts
            .render("hi @devon", 200.0, 2.0, "#1b1b1b")
            .unwrap()
            .expect("escaped mention renders");
        assert!(r.width > 0);
    }

    /// A ref to a label that exists still resolves — mentions only
    /// escapes what would have failed.
    #[test]
    fn defined_label_refs_still_resolve() {
        let mut ts = Typesetter::new();
        let src = "#set heading(numbering: \"1.\")\n= A <sec>\nsee @sec and @devon";
        assert!(mentions(src).contains("see @sec"));
        assert!(mentions(src).contains("\\@devon"));
        ts.render(src, 200.0, 2.0, "#1b1b1b").unwrap();
    }

    /// Refs inside code and strings are not mentions.
    #[test]
    fn code_and_string_refs_untouched() {
        let src = "#let a = (\"@devon\") \n```\n@devon\n```\n\\@devon";
        assert!(mentions(src).contains("\"@devon\""));
        assert_eq!(mentions(src).matches("@devon").count(), 3);
        assert!(mentions(src).contains("\\@devon"));
    }

    fn staged_packages_dir() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../web/public/typst-packages")
    }

    // r[verify app.prose.packages]
    #[test]
    fn virtual_root_package_resolves_entrypoint_and_relative_imports() {
        let mut ts = Typesetter::new();
        // Zero-package fast path: unloaded package fails with package-not-found.
        let err = ts
            .render_svg("#import \"@local/demo:0.1.0\": greet\n#greet()", 300.0, "#1b1b1b", None)
            .err()
            .expect("missing package must error");
        assert!(err.contains("package not found"), "unexpected err: {err}");

        // Register a multi-file package with non-default entrypoint `src/entry.typ`
        // and a relative helper import `helpers/msg.typ`.
        ts.add_package_file(
            "@local/demo:0.1.0",
            "typst.toml",
            b"[package]\nname = \"demo\"\nversion = \"0.1.0\"\nentrypoint = \"src/entry.typ\"\n"
                .to_vec(),
        );
        ts.add_package_file(
            "@local/demo:0.1.0",
            "src/entry.typ",
            b"#import \"helpers/msg.typ\": msg\n#let greet() = [Hello, #msg!]\n".to_vec(),
        );
        ts.add_package_file(
            "@local/demo:0.1.0",
            "src/helpers/msg.typ",
            b"#let msg = [Typst packages]\n".to_vec(),
        );
        assert!(ts.has_package("@local/demo:0.1.0"));
        let r = ts
            .render_svg("#import \"@local/demo:0.1.0\": greet\n#greet()", 300.0, "#1b1b1b", None)
            .unwrap()
            .expect("package renders");
        assert!(r.svg.contains("<svg") && r.w_pt > 0.0 && r.h_pt > 0.0);
        // `nina_markup` must never escape `"@preview/..."` inside `#import`.
        assert!(nina_markup("#import \"@preview/pinit:0.2.2\": *").contains("\"@preview/pinit:0.2.2\""));
    }

    // r[verify app.prose.pinit-bounds]
    #[test]
    fn pinit_multi_pass_and_auto_page_bounds_never_clip() {
        let mut ts = Typesetter::new();
        let loaded = ts.add_package_dir(&staged_packages_dir()).expect("load runtime packages");
        assert!(loaded > 10, "expected staged runtime package files, got {loaded}");

        let plain = ts
            .render_svg("Hello world!", 360.0, "#1b1b1b", None)
            .unwrap()
            .unwrap();
        let pinned_src = r#"#import "@preview/pinit:0.2.2": *
Hello #pin(1)world#pin(2)!
#pinit-highlight(1, 2)
#pinit-point-from(2, offset-dx: 12pt, offset-dy: 48pt)[Pinned callout below]
"#;
        let pinned = ts
            .render_svg(pinned_src, 360.0, "#1b1b1b", None)
            .unwrap()
            .expect("pinit renders");
        // Out-of-flow pinit callout 48pt below the line must expand the
        // self-sizing prose card height instead of clipping at plain.h_pt.
        assert!(
            pinned.h_pt > plain.h_pt + 35.0,
            "expected expanded height for pinit callout: pinned={}pt vs plain={}pt",
            pinned.h_pt,
            plain.h_pt
        );
        // Fixed-page print & PDF path also succeeds cleanly with pinit.
        let doc = format!(
            "#set page(width: 420pt, height: 220pt, margin: 24pt)\n{pinned_src}"
        );
        let (pages, pdf) = ts.render_document_print(&doc, None).expect("pinit print");
        assert_eq!(pages.len(), 1);
        assert!((pages[0].h_pt - 220.0).abs() < 0.5);
        assert!(pdf.starts_with(b"%PDF-"));
    }

    // r[verify app.prose.packages]
    #[test]
    fn wrap_it_renders_across_canvas_phone_and_print_widths() {
        let mut ts = Typesetter::new();
        ts.add_package_dir(&staged_packages_dir()).expect("load runtime packages");

        let markup = r#"#import "@preview/wrap-it:0.1.1": wrap-content
#wrap-content(
  rect(width: 72pt, height: 48pt, fill: luma(230))[Figure],
  [Wrap-it flows body prose cleanly around an inset figure across canvas cards, phone columns, and printed pages without manual line breaks or fixed column tables.],
)"#;
        // Canvas width (420pt) and narrow phone width (260pt): narrower wrap
        // must flow taller without failing.
        let canvas = ts.render_svg(markup, 420.0, "#1b1b1b", None).unwrap().unwrap();
        let phone = ts.render_svg(markup, 260.0, "#1b1b1b", None).unwrap().unwrap();
        assert!(canvas.svg.contains("<svg") && phone.svg.contains("<svg"));
        assert!(
            phone.h_pt > canvas.h_pt,
            "narrow phone wrap should flow taller: phone={}pt vs canvas={}pt",
            phone.h_pt,
            canvas.h_pt
        );
        // 1:1 print document path.
        let doc = format!("#set page(paper: \"us-letter\", margin: 54pt)\n{markup}");
        let (pages, pdf) = ts.render_document_print(&doc, None).expect("wrap-it print");
        assert_eq!(pages.len(), 1);
        assert!(pdf.starts_with(b"%PDF-"));
    }

    // r[verify app.prose.gribouille]
    #[test]
    fn gribouille_renders_chart_through_cetz_and_oxifmt() {
        let mut ts = Typesetter::new();
        ts.add_package_dir(&staged_packages_dir()).expect("load runtime packages");

        let markup = r#"#import "@preview/gribouille:0.11.0": *
#let m = (
  harvest: (
    (fruit: "apple", count: 3),
    (fruit: "pear", count: 5),
    (fruit: "plum", count: 2),
  ),
)
#plot(
  data: m.harvest,
  mapping: aes(x: "fruit", y: "count"),
  layers: (geom-col(),),
  width: 320pt,
  height: 160pt,
)"#;
        let svg = ts
            .render_svg(markup, 420.0, "#1b1b1b", None)
            .expect("gribouille render_svg")
            .expect("non-empty gribouille svg");
        assert!(svg.svg.contains("<svg") && svg.w_pt > 200.0 && svg.h_pt > 120.0);
        let doc = format!("#set page(width: 420pt, height: 260pt, margin: 20pt)\n{markup}");
        let (pages, pdf) = ts.render_document_print(&doc, None).expect("gribouille print");
        assert_eq!(pages.len(), 1);
        assert!(pdf.starts_with(b"%PDF-"));
    }

    // r[verify app.prose.packages-lgpl-separate]
    #[test]
    fn lgpl_packages_are_never_statically_embedded_in_typeset_sources() {
        let src_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
        for entry in std::fs::read_dir(&src_dir).expect("read src dir").flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("read rs");
            // Never embed any Typst package (especially LGPL cetz) via include_* macros.
            assert!(
                !text.contains("typst-packages") || path.file_name().unwrap() == "lib.rs",
                "unexpected package path reference in {}",
                path.display()
            );
            for line in text.lines() {
                let t = line.trim();
                if t.starts_with("//") {
                    continue;
                }
                assert!(
                    !(t.contains("include_str!") || t.contains("include_bytes!") || t.contains("include_dir!"))
                        || !(t.contains("cetz") || t.contains("gribouille") || t.contains("pinit") || t.contains("wrap-it") || t.contains("oxifmt")),
                    "static embedding of Typst package forbidden in {}: {t}",
                    path.display()
                );
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn export_project_caches_memex_sources_per_compile_without_cross_call_leak() {
        let mut ts = Typesetter::new();
        let kinds = vec!["lina".to_string()];
        let mut files = HashMap::new();
        files.insert(
            "ch.memex".to_string(),
            b"= First\n```lina\nlet x = 1\n```\nBody.\n".to_vec(),
        );
        let first = ts
            .export_project(
                "main.typ",
                "#include \"ch.memex\"\n",
                &files,
                ProjectFormat::Pdf,
                &kinds,
            )
            .expect("first export");
        assert_eq!(first.outputs.len(), 1);
        assert!(first.outputs[0].starts_with(b"%PDF-"));

        // Updating the in-memory chapter must take effect on the next compile
        // (no cross-compile stale cache), while staying cached within one compile.
        files.insert(
            "ch.memex".to_string(),
            b"= Second\n```lina\nlet y = 2\n```\nUpdated body with more text.\n".to_vec(),
        );
        let second = ts
            .export_project(
                "main.typ",
                "#include \"ch.memex\"\n",
                &files,
                ProjectFormat::Pdf,
                &kinds,
            )
            .expect("second export");
        assert_eq!(second.outputs.len(), 1);
        assert!(second.outputs[0].starts_with(b"%PDF-"));
        assert_ne!(first.outputs[0], second.outputs[0]);
    }
}
