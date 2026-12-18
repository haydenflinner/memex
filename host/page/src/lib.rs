//! Loro document for one literate page.
//!
//! The CRDT holds mutable, mergeable state: layer metadata, an append-only ink
//! list, and source text. Hashed function bodies and raster tiles are
//! *not* in this document. See `docs/memex-environment.memex`.
//!
//! Chosen for ranged splices: a `LoroText` delete is one op, not one op
//! per char (the "delete a chunk is slow" bug cost ~25s on an 8k card).

pub mod ages;
mod blobs;
pub mod caps;
pub mod checks;
pub mod directives;
pub mod history;
pub mod papersize;
pub mod splice;
pub mod table;
pub mod widgets;
pub use blobs::BLOB_REF;

pub use checks::Check;
pub use history::History;

use loro::event::DiffBatch;
use loro::{
    ChangeMeta, Container, ContainerID, ContainerTrait, ExportMode, Frontiers, IdSpan, LoroDoc,
    LoroList, LoroMap, LoroText, LoroValue, UndoItemMeta, UndoManager, ValueOrContainer,
    VersionVector,
};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

pub const KIND: &str = "literate.page";
const VERSION: i64 = 1;

/// Compact the on-disk page once it grows past this. Smaller saves append
/// framed update blobs so we don't rewrite the whole file on every stroke.
pub const COMPACT_AFTER: u64 = 16 * 1024 * 1024;

pub const WIDTH: u32 = 1440;
pub const HEIGHT: u32 = 900;
pub const DEFAULT_NAME: &str = "square";
const UNTITLED: &str = "untitled";

const DEFAULT_SOURCE: &str = r##"// square

fn square(n: int) -> int {
    n * n
}

check square(0) == 0
check square(4) == 16

// live, `live*` fns draw into the page (struct name is the shape kind;
// `use "img";` imports the checked Img enum covering every kind)

struct Rect { x: float, y: float, w: float, h: float, fill: str }

fn live() -> Rect {
    let side = square(4) * 1.0
    Rect { x = 740.0, y = 150.0, w = side, h = side, fill = "#7aa2f7" }
}

// prose. A `prose` node typesets its `text` as Typst markup

struct Prose { kind: str, x: float, y: float, w: float, text: str }

fn live_notes() -> Prose {
    Prose { kind = "prose", x = 740.0, y = 200.0, w = 260.0,
            text = "= Notes\n\nProse is *typeset* by Typst — $x^2$ too." }
}
"##;

/// Which pen is writing. Comment ink is never parsed. Code ink is the
/// handwriting layer; the compiler reads [`Page::source`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pen {
    Comment,
    Code,
}

impl Pen {
    pub fn as_str(self) -> &'static str {
        match self {
            Pen::Comment => "comment",
            Pen::Code => "code",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "comment" => Some(Pen::Comment),
            "code" => Some(Pen::Code),
            _ => None,
        }
    }

    /// Linear sRGB brush color for this pen.
    pub fn color(self) -> [f32; 4] {
        match self {
            Pen::Comment => [0.95, 0.42, 0.18, 1.0],
            Pen::Code => [0.18, 0.72, 0.55, 1.0],
        }
    }

    pub fn layer_id(self) -> &'static str {
        self.as_str()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PageError {
    #[error("loro: {0}")]
    Loro(#[from] loro::LoroError),
    #[error("loro encode: {0}")]
    LoroEncode(#[from] loro::LoroEncodeError),
    #[error("{0}")]
    Message(String),
}

pub type Result<T> = std::result::Result<T, PageError>;

/// One sample on a stroke.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
    pub pressure: f64,
    pub time_ms: f64,
    /// Pen tilt as the browser reports it, normalised to -1..1 per axis
    /// (`tiltX / 90`). Zero for a mouse or finger, and then not stored.
    pub tilt_x: f64,
    pub tilt_y: f64,
    /// Barrel rotation, 0..1 for a full turn (`twist / 360`).
    pub twist: f64,
}

/// One ink stroke, append-only in the CRDT list.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub id: String,
    pub layer: String,
    pub color: [f32; 4],
    pub brush: String,
    pub size: f32,
    pub erase: bool,
    /// The brush settings and clone source the stroke was drawn with.
    pub style: BrushStyle,
    pub points: Vec<Point>,
    /// A fill or a gradient in place of a pen stroke, `None` for ink
    /// the pen drew. See [`Paint`].
    pub paint: Option<Paint>,
}

/// A paint operation stored in the strokes list, so it replays in order
/// with the pen strokes around it. A fill keeps one point, the seed it
/// floods from. A gradient keeps two, its start and its end. The stroke's
/// own colour is the fill colour or the gradient's start colour.
// r[impl ink.paint-op]
#[derive(Debug, Clone, PartialEq)]
pub struct Paint {
    pub kind: PaintKind,
    /// A layer-local box `[x0, y0, x1, y1]` the paint stays inside. A
    /// crop sets it: the fill or gradient then never paints past the cut.
    pub clip: Option<[f64; 4]>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PaintKind {
    /// Flood the seed's region on its layer. `tolerance` is the colour
    /// distance, 0 (exact) to 255 (anything), the region still takes.
    Fill { tolerance: u8 },
    /// A linear gradient from the stroke colour at the first point to
    /// `to` at the second.
    Gradient { to: [f32; 4] },
}

/// What the host actually painted. Stored on the stroke so undo can
/// rematerialize the same color/brush, not the pen's default.
#[derive(Debug, Clone, PartialEq)]
pub struct Ink {
    pub color: [f32; 4],
    pub brush: String,
    pub size: f32,
    pub erase: bool,
}

impl Ink {
    pub fn from_pen(pen: Pen) -> Self {
        Self {
            color: pen.color(),
            brush: "Ink Pen".into(),
            size: 0.12,
            erase: false,
        }
    }
}

/// What a brush stroke keeps beyond its [`Ink`], so a replay draws it as
/// it was drawn. Empty for a stroke drawn with the brush's own settings.
// r[impl ink.brush-settings]
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BrushStyle {
    /// The brush's exposed settings the pen changed, as darkly's
    /// `"<node>.<port>"` key and the value the brush bar shows (a toggle
    /// is 0 or 1, a choice its index). A setting left out keeps the
    /// brush's default.
    pub settings: Vec<(String, f64)>,
    /// Where a source-sampling brush (Clone) copies from, in the stroke's
    /// layer-local coordinates.
    // r[impl ink.clone-source]
    pub clone_source: Option<[f64; 2]>,
    /// A gradient stroke's stops and what moves along them. `None` paints
    /// the stroke's one colour.
    pub color_map: Option<ColorMap>,
    /// The seed darkly drew the stroke's random brush nodes and its colour
    /// jitter from. A replay sets it, so the stroke lands pixel for pixel.
    // r[impl ink.seed]
    pub seed: Option<u32>,
    /// The colour jitter the stroke was drawn with: hue in degrees,
    /// saturation and value as deltas. darkly jitters the stroke's colour
    /// by it from `seed`.
    // r[impl ink.jitter]
    pub jitter: Option<[f64; 3]>,
    /// A polygon the stroke paints inside, layer-local: the comic panel
    /// the pen went down in. Paint past its edge never shows, live or on
    /// replay. `None` paints anywhere.
    // r[impl comic.panels.clip]
    pub panel: Option<Vec<[f64; 2]>>,
}

impl BrushStyle {
    pub fn is_empty(&self) -> bool {
        self.settings.is_empty()
            && self.clone_source.is_none()
            && self.color_map.is_none()
            && self.seed.is_none()
            && self.jitter.is_none()
            && self.panel.is_none()
    }
}

/// The colours a gradient stroke runs through: darkly's colour map
/// (`brush::color_map`) as the page keeps it. darkly gives each dab the
/// colour at its place on the stops. A progress map keeps no length:
/// a replay measures the stroke from its points.
// r[impl ink.gradient-stroke]
#[derive(Debug, Clone, PartialEq)]
pub struct ColorMap {
    /// `(place 0..1, straight RGBA)` pairs, in order of place.
    pub stops: Vec<(f64, [f32; 4])>,
    /// What sets a dab's place: `distance`, `progress`, `pressure`,
    /// `speed` or `tilt`.
    pub by: String,
    /// For `distance`, the layer-local length of one pass of the stops.
    pub period: f64,
    /// For `distance`, every other pass runs back from the last stop.
    pub mirror: bool,
    /// The blend between stops: `srgb`, `linear` or `oklab`.
    pub space: String,
}

/// Handle for appending points to an in-flight stroke without re-scanning
/// the strokes list on every pointer move.
#[derive(Debug, Clone)]
pub struct StrokeHandle {
    pub id: String,
    points: LoroList,
}

/// A hashed function this page currently points at. The body lives in blobs.
/// `start`/`end` are UTF-8 byte offsets in the page source. The spatial extent
/// of the function on this page, not a heap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemPtr {
    pub name: String,
    pub hash: String,
    pub line: i64,
    pub start: i64,
    pub end: i64,
}

impl ItemPtr {
    pub fn new(name: impl Into<String>, hash: impl Into<String>, line: i64) -> Self {
        Self {
            name: name.into(),
            hash: hash.into(),
            line,
            start: 0,
            end: 0,
        }
    }

    pub fn with_span(mut self, start: i64, end: i64) -> Self {
        self.start = start;
        self.end = end;
        self
    }

    pub fn has_span(&self) -> bool {
        self.end > self.start
    }

    pub fn byte_len(&self) -> i64 {
        if self.has_span() {
            self.end - self.start
        } else {
            0
        }
    }

    pub fn overlay_line(&self) -> String {
        format!(
            "{}  L{}  [{}..{}]  {}",
            self.name,
            self.line,
            self.start,
            self.end,
            self.short_hash()
        )
    }

    pub fn counts_overlay(&self) -> String {
        format!(
            "name      {}\nline      {}\nbytes     {}\nspan      {}",
            self.name,
            self.line,
            self.byte_len(),
            self.has_span()
        )
    }

    pub fn short_hash(&self) -> &str {
        self.hash.get(..10).unwrap_or(&self.hash)
    }

    pub fn contains_byte(&self, byte: i64) -> bool {
        self.has_span() && byte >= self.start && byte < self.end
    }
}

impl Point {
    pub fn shifted(self, dx: f64, dy: f64) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
    }
}

/// A blob-backed raster: paste pixels or a mask.
/// Loro keeps the hash and where it sits; bytes live in the blob store.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RasterTile {
    pub hash: String,
    pub x: f64,
    pub y: f64,
    pub w: u32,
    pub h: u32,
}

impl RasterTile {
    pub fn new(hash: impl Into<String>, x: f64, y: f64, w: u32, h: u32) -> Self {
        Self {
            hash: hash.into(),
            x,
            y,
            w,
            h,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.hash.is_empty() || self.w == 0 || self.h == 0
    }
}

/// A raster pasted onto the page. Pixels live in the blob store; Loro
/// keeps the hash and where it sits.
#[derive(Debug, Clone, PartialEq)]
pub struct Media {
    pub id: String,
    pub name: String,
    pub hash: String,
    pub x: f64,
    pub y: f64,
    pub w: u32,
    pub h: u32,
    pub visible: bool,
    pub mask: RasterTile,
}

impl Media {
    pub fn new(
        name: impl Into<String>,
        hash: impl Into<String>,
        x: f64,
        y: f64,
        w: u32,
        h: u32,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            hash: hash.into(),
            x,
            y,
            w,
            h,
            visible: true,
            mask: RasterTile::default(),
        }
    }

    pub fn layer(name: impl Into<String>) -> Self {
        Self::new(name, String::new(), 0.0, 0.0, 0, 0)
    }
}

/// Text typed directly onto the picture (Darkly text objects). The engine
/// reshapes glyphs from `content` + `size`; `(x, y)` is the plane-space
/// baseline origin. One entry per text object, keyed by a stable id.
/// `rot` is a display rotation in degrees about the baseline origin;
/// `vertical` sets the text one character under the next (manga
/// lettering). Both are optional keys — pages written before them
/// decode upright and horizontal.
// r[impl draw.text] r[impl draw.text.style]
#[derive(Debug, Clone, PartialEq)]
pub struct PageText {
    pub id: String,
    pub content: String,
    pub x: f64,
    pub y: f64,
    /// Font size in canvas pixels (rasterization size, like Darkly).
    pub size: f32,
    pub color: [f32; 4],
    pub rot: f64,
    pub vertical: bool,
}

impl PageText {
    pub fn new(content: impl Into<String>, x: f64, y: f64, size: f32, color: [f32; 4]) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            content: content.into(),
            x,
            y,
            size,
            color,
            rot: 0.0,
            vertical: false,
        }
    }
}

/// Card kinds. Code cards concatenate (in spatial reading order) into the
/// Mimas source the compiler sees; prose cards typeset in place and never
/// reach the compiler.
pub const CELL_KIND_CODE: &str = "code";
pub const CELL_KIND_PROSE: &str = "prose";

/// Default size for a new card (the source column's spot).
pub const CELL_X: f64 = 48.0;
pub const CELL_Y: f64 = 72.0;
pub const CELL_W: f64 = 720.0;

/// One editable text box on the page: a Loro text object plus a
/// spatial rect. `h == 0` means "derive height from content" (code cards);
/// prose cards store their typeset display height. `rot` is a display
/// rotation in degrees about the card's center. Layout and `x`/`y`
/// stay axis-aligned, the turn is a render-time transform. A skewed
/// card also carries `m`. The full `[a,b,c,d]` CSS-order affine about
/// its center (then `rot` is the polar angle, not the whole story).
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub kind: String,
    pub text: String,
    pub rot: f64,
    pub m: Option<[f64; 4]>,
    /// Source-rect crop for raster cards, `[cx0, cy0, cx1, cy1]` as
    /// fractions of the source image, the transform tool's crop write.
    /// `None` shows the whole frame. Only `image`/`plate` cards read it.
    pub crop: Option<[f64; 4]>,
    /// Panel eyeball, hidden cards still live in the doc (and still
    /// eval); they just don't paint.
    pub hidden: bool,
    /// How strongly the card paints, 0..1. Absent is 1. A faded picture
    /// under the ink is a reference to trace: the ink keeps its own
    /// strength.
    pub opacity: f64,
    /// Left out of every export (print, book, bake, reader view,
    /// present) while it shows to the author. Not private: it syncs
    /// to every reader like the rest of the page.
    pub internal: bool,
    /// The card's own script (HyperCard bar, HC2): Nina source compiled
    /// in its own region with the page's program in scope. `""` when
    /// the card has none. A copied card keeps it.
    pub script: String,
    /// The card's properties, `key -> value`, read and set by a program
    /// through `page::` (`props`, `set_prop`). Empty when it has none.
    pub props: std::collections::BTreeMap<String, String>,
}

impl Card {
    pub fn is_code(&self) -> bool {
        self.kind == CELL_KIND_CODE
    }
}

/// One entry a read path dropped: the collection it sat in, the key or
/// index it sat under, and why it did not decode. [`Page::admit`] is the
/// report; the readers themselves degrade — a foreign write's malformed
/// entry costs that entry, never the whole collection.
#[derive(Debug, Clone, PartialEq)]
pub struct DropNote {
    pub list: &'static str,
    pub key: String,
    pub reason: String,
}

impl std::fmt::Display for DropNote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}: {}", self.list, self.key, self.reason)
    }
}

/// One `cards` map entry as a `(ord, Card)` pair — `Err` names why the
/// entry does not admit, for [`Page::admit`]. Scalars read with their
/// defaults; the entry's own shape is what can fail.
fn decode_card(key: &str, v: &ValueOrContainer) -> std::result::Result<(f64, Card), String> {
    let ValueOrContainer::Container(Container::Map(obj)) = v else {
        return Err(format!("expected map, got {v:?}"));
    };
    let Some(ValueOrContainer::Container(Container::Text(text))) = obj.get("text") else {
        return Err("no text object".to_string());
    };
    let y = f64_or(obj, "y", 0.0);
    // `ord` pins program order: written at insert (=y). A card's place
    // in `source()` never changes just because it was dragged.
    let ord = f64_or(obj, "ord", y);
    Ok((
        ord,
        Card {
            id: key.to_string(),
            x: f64_or(obj, "x", 0.0),
            y,
            w: f64_or(obj, "w", CELL_W),
            h: f64_or(obj, "h", 0.0),
            kind: str_or(obj, "kind", CELL_KIND_CODE),
            text: text.to_string(),
            rot: mat_of(obj)
                .map(mat_angle)
                .unwrap_or_else(|| f64_or(obj, "rot", 0.0)),
            m: mat_of(obj),
            crop: {
                let c = [
                    f64_or(obj, "cx0", f64::NAN),
                    f64_or(obj, "cy0", f64::NAN),
                    f64_or(obj, "cx1", f64::NAN),
                    f64_or(obj, "cy1", f64::NAN),
                ];
                c.iter().all(|v| v.is_finite()).then_some(c)
            },
            hidden: bool_or(obj, "hidden", false),
            opacity: f64_or(obj, "opacity", 1.0).clamp(0.0, 1.0),
            internal: bool_or(obj, "internal", false),
            script: str_or(obj, "script", ""),
            props: card_props(obj),
        },
    ))
}

/// A literate page: the Loro document is the file.
///
/// Root containers (lazily materialized, no ops until written):
/// `meta` map (kind/name/view/pen scalars), `cards`/`layers`/`items`/
/// `media`/`texts`/`blobs` maps, `strokes`/`layer_order` lists.
pub struct Page {
    doc: LoroDoc,
    /// Op-level undo: records this peer's commits as invertible steps so
    /// undo emits counter-ops instead of swapping in a snapshot, remote
    /// edits survive an undo, and the undo itself merges like any edit.
    /// Bound to `doc`; a fresh one comes with every `from_doc`.
    undo: UndoManager,
    /// The gesture id stamped on each undo item (see `build_undo`).
    undo_tag: Arc<AtomicI64>,
    /// Ops flushed at the last `save`/`save_incremental`, the base version
    /// for the next incremental export.
    saved_vv: VersionVector,
    /// Next `save_file` rewrites the file instead of appending, set on
    /// `restore`: appending to a file whose frames describe a divergent
    /// branch would merge the discarded state back on load.
    rewrite: bool,
    /// The browser's autosave baseline, kept apart from `saved_vv` so a
    /// `save()` for export or a patchset copy never moves it: the ops
    /// already in the persisted base + tail (`persist_delta`).
    persisted_vv: VersionVector,
    /// The persisted bytes no longer describe this doc's history
    /// (`restore`, `trim_history`), so the next persist must be full.
    persist_full_next: bool,
    /// `text_ages` answers for the current version (see `ages`).
    ages: ages::AgeCache,
}

/// Page docs keep per-commit millisecond timestamps and never merge
/// consecutive commits. The oplog IS the creation tape (`tape_chunks`),
/// and merging would collapse distinct edits under one timestamp.
/// Move a grant record to its next signed revision. Any change to a
/// `lit/cap/2` field does this, so the stale signature no longer
/// verifies until the owner restamps (see `caps` module docs).
fn bump_rev(m: &LoroMap) -> Result<()> {
    let rev = caps::cap_from_map(m).and_then(|c| c.rev).unwrap_or(0);
    m.insert("rev", rev + 1)?;
    Ok(())
}

// r[impl edittape.stamps]
fn new_doc() -> LoroDoc {
    let doc = LoroDoc::new();
    doc.set_record_timestamp(true);
    doc.set_change_merge_interval(0);
    doc
}

/// The undo manager bound to a fresh doc. 64 gesture-depth, matching the
/// old snapshot `History`. `origin: "undo"` commits (from `undo_span` and
/// the manager's own undos) are composed into the stacks for position
/// transforms but never recorded as steps. Transition reverts track
/// themselves in `History`.
///
/// Every item the manager pushes (undo or redo) carries `tag`. The id
/// of the gesture `History` has open. A remote import that touches the
/// gesture's containers ends Loro's group, so one gesture can span
/// several items; the tag lets `History` undo them as one step.
fn build_undo(doc: &LoroDoc, tag: &Arc<AtomicI64>) -> UndoManager {
    let mut m = UndoManager::new(doc);
    m.set_max_undo_steps(256);
    let t = tag.clone();
    m.set_on_push(Some(Box::new(move |_, _, _| UndoItemMeta {
        value: LoroValue::I64(t.load(Ordering::Relaxed)),
        cursors: Vec::new(),
    })));
    m.add_exclude_origin_prefix("undo");
    // `chan` commits are embedded-CRDT wire frames (see `chan_push`),
    // a shared oplog, never gesture work.
    m.add_exclude_origin_prefix("chan");
    // `merge` commits are merge-fixups (`dedup_verbatim_twins`), never
    // gesture work — an undo must not resurrect an absorbed twin.
    m.add_exclude_origin_prefix("merge");
    m
}

impl Page {
    fn meta(&self) -> LoroMap {
        self.doc.get_map("meta")
    }

    fn cards_map(&self) -> LoroMap {
        self.doc.get_map("cards")
    }

    fn strokes_list(&self) -> LoroList {
        self.doc.get_list("strokes")
    }

    fn layers_map(&self) -> LoroMap {
        self.doc.get_map("layers")
    }

    fn layer_order_list(&self) -> LoroList {
        self.doc.get_list("layer_order")
    }

    fn items_map(&self) -> LoroMap {
        self.doc.get_map("items")
    }

    /// `chan:<name>`, the wire list of an embedded channel doc's update
    /// frames (opaque bytes; see `literate_eval::chan`). List appends
    /// merge, so concurrent sends from different peers just interleave;
    /// the inner CRDT resolves the actual conflict.
    fn chan_list(&self, name: &str) -> LoroList {
        self.doc.get_list(format!("chan:{name}"))
    }

    fn media_map(&self) -> LoroMap {
        self.doc.get_map("media")
    }

    fn texts_map(&self) -> LoroMap {
        self.doc.get_map("texts")
    }

    /// The capability ledger, one `LoroMap` per grant, mint order.
    /// See [`caps`].
    fn caps_list(&self) -> LoroList {
        self.doc.get_list("caps")
    }

    pub fn new() -> Result<Self> {
        Self::with_name(DEFAULT_NAME)
    }

    pub fn with_name(name: &str) -> Result<Self> {
        let doc = new_doc();
        let meta = doc.get_map("meta");
        meta.insert("kind", KIND)?;
        meta.insert("version", VERSION)?;
        meta.insert("name", name)?;
        meta.insert("width", WIDTH as i64)?;
        meta.insert("height", HEIGHT as i64)?;
        meta.insert("pan_x", 0.0)?;
        meta.insert("pan_y", 0.0)?;
        meta.insert("zoom", 1.0)?;
        meta.insert("pen", Pen::Comment.as_str())?;

        // One ink layer, `canvas`, not the old code/comment pen pair.
        // Role-less (`role: "layer"`): ink is ink, the pen split is gone.
        seed_canvas(&doc)?;
        let order = doc.get_list("layer_order");
        order.push("canvas")?;

        let undo_tag = Arc::new(AtomicI64::new(0));
        let mut page = Self {
            // paused while seeding below, the initial card/layer ops
            // shouldn't be an undo step.
            undo: build_undo(&doc, &undo_tag),
            undo_tag,
            doc,
            saved_vv: VersionVector::default(),
            rewrite: false,
            persisted_vv: VersionVector::default(),
            persist_full_next: true,
            ages: Default::default(),
        };
        page.undo.pause();
        page.add_card(CELL_X, CELL_Y, CELL_W, CELL_KIND_CODE, DEFAULT_SOURCE)?;
        page.doc.commit();
        page.undo.resume();
        Ok(page)
    }

    /// A bare document, `meta.kind` only. The multiplayer join side:
    /// every other bit of structure (meta, layers, cards) arrives by
    /// CRDT sync, and local seed ops would duplicate on merge. Loads
    /// and saves fine even if the sync never lands, an empty page.
    pub fn empty() -> Result<Self> {
        let doc = new_doc();
        doc.get_map("meta").insert("kind", KIND)?;
        let undo_tag = Arc::new(AtomicI64::new(0));
        Ok(Self {
            undo: build_undo(&doc, &undo_tag),
            undo_tag,
            doc,
            saved_vv: VersionVector::default(),
            rewrite: false,
            persisted_vv: VersionVector::default(),
            persist_full_next: true,
            ages: Default::default(),
        })
    }

    /// A doc with no ops at all, not even `meta.kind`. A room visitor's
    /// copy of a host page starts here, so every op it later holds beyond
    /// the host's frontier is a genuine edit (its fork). Don't persist it
    /// before the first sync lands: `load` rejects a kind-less doc.
    pub fn bare() -> Self {
        let doc = new_doc();
        let undo_tag = Arc::new(AtomicI64::new(0));
        Self {
            undo: build_undo(&doc, &undo_tag),
            undo_tag,
            doc,
            saved_vv: VersionVector::default(),
            rewrite: false,
            persisted_vv: VersionVector::default(),
            persist_full_next: true,
            ages: Default::default(),
        }
    }

    /// Doc flavors that share the literate-page card layout — `meta.kind`
    /// doubles as a content tag on these (papers.ts stamps rank/venue/year
    /// alongside `kind="paper"`). File-type discrimination stays strict:
    /// `peek_kind`/`is_page` still tell `literate.page` from workspace/
    /// namespace/other docs by exact match.
    const FLAVOR_KINDS: &[&str] = &[KIND, "paper", "kit"];

    /// Build a page on a loaded doc, validates `kind`, notes the saved
    /// version as the incremental base.
    fn from_doc(doc: LoroDoc) -> Result<Self> {
        let kind = str_at(&doc.get_map("meta"), "kind").unwrap_or_default();
        if !Self::FLAVOR_KINDS.contains(&kind.as_str()) {
            return Err(PageError::Message(format!(
                "not a literate page (kind={kind})"
            )));
        }
        migrate_cells_map(&doc)?;
        let saved_vv = doc.oplog_vv();
        let undo_tag = Arc::new(AtomicI64::new(0));
        Ok(Self {
            undo: build_undo(&doc, &undo_tag),
            undo_tag,
            doc,
            persisted_vv: saved_vv.clone(),
            saved_vv,
            rewrite: false,
            persist_full_next: false,
            ages: Default::default(),
        })
    }

    pub fn load(bytes: &[u8]) -> Result<Self> {
        let blobs = unframe(bytes)?;
        let (base, rest) = blobs
            .split_first()
            .ok_or_else(|| PageError::Message("empty page bytes".into()))?;
        // r[impl edittape.forget]
        // The base first, on its own. `import_batch` orders the blobs
        // itself, and a shallow base (a page whose history was trimmed)
        // batched with its tail frames came back as a kind-less doc,
        // every page left after "forget history" read as unparseable.
        // Later frames are best-effort: a tail frame the base can't take
        // (one left behind when a trim or restore rewrote the base and
        // the tail clear never landed) must not make the page unreadable.
        let doc = new_doc();
        doc.import(base)
            .map_err(|e| PageError::Message(format!("loro import: {e}")))?;
        for f in rest {
            let _ = doc.import(f);
        }
        Self::from_doc(doc)
    }

    pub fn save(&mut self) -> Vec<u8> {
        let bytes = self
            .doc
            .export(ExportMode::Snapshot)
            .expect("snapshot export");
        self.saved_vv = self.doc.oplog_vv();
        bytes
    }

    /// Compact bytes for the undo stack, full snapshot, history included,
    /// so a restored page merges back with nothing lost.
    pub fn snapshot(&mut self) -> Vec<u8> {
        self.doc
            .export(ExportMode::Snapshot)
            .expect("snapshot export")
    }

    /// Update bytes since the last `save`/`save_incremental`, the framed
    /// append `save_file` writes. Empty when nothing moved.
    pub fn save_incremental(&mut self) -> Vec<u8> {
        self.doc.commit();
        let vv = self.doc.oplog_vv();
        if vv == self.saved_vv {
            return Vec::new();
        }
        let bytes = self
            .doc
            .export(ExportMode::updates(&self.saved_vv))
            .expect("updates export");
        self.saved_vv = vv;
        bytes
    }

    /// Autosave, full form: a snapshot that becomes the new persisted
    /// base. The caller drops every tail frame written before it.
    pub fn persist_full(&mut self) -> Vec<u8> {
        self.doc.commit();
        let bytes = self
            .doc
            .export(ExportMode::Snapshot)
            .expect("snapshot export");
        self.persisted_vv = self.doc.oplog_vv();
        self.persist_full_next = false;
        bytes
    }

    /// Autosave, delta form: the ops since the last persist, as one
    /// update frame to append after the base. `None` when only a full
    /// persist is correct (fresh doc, or `restore`/`trim_history`
    /// replaced the history); empty when nothing moved. If the caller's
    /// write fails it must persist full next time, this has already
    /// moved the baseline.
    pub fn persist_delta(&mut self) -> Option<Vec<u8>> {
        if self.persist_full_next {
            return None;
        }
        self.doc.commit();
        let vv = self.doc.oplog_vv();
        if vv == self.persisted_vv {
            return Some(Vec::new());
        }
        let bytes = self
            .doc
            .export(ExportMode::updates(&self.persisted_vv))
            .ok()?;
        self.persisted_vv = vv;
        Some(bytes)
    }

    /// The framed form `load` reads: a base followed by update frames,
    /// how the browser hands back a persisted base plus its tail.
    pub fn frame_all(parts: &[&[u8]]) -> Vec<u8> {
        parts.iter().flat_map(|p| frame(p)).collect()
    }

    /// Load a page file. An append that a crash cut short leaves a torn
    /// last frame. The good frames before it still load, and the file
    /// is truncated back to them so the next append lands on a clean
    /// boundary. When the truncate fails, the next `save_file`
    /// rewrites the whole file instead of appending.
    pub fn load_file(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let bytes = std::fs::read(path)
            .map_err(|e| PageError::Message(format!("{}: {e}", path.display())))?;
        let (blobs, good) = unframe_prefix(&bytes)?;
        let doc = new_doc();
        doc.import_batch(&blobs)
            .map_err(|e| PageError::Message(format!("loro import: {e}")))?;
        let mut page = Self::from_doc(doc)?;
        if good != bytes.len() {
            let cut = std::fs::OpenOptions::new()
                .write(true)
                .open(path)
                .and_then(|f| f.set_len(good as u64));
            if cut.is_err() {
                page.rewrite = true;
            }
        }
        Ok(page)
    }

    /// File form: a snapshot frame followed by appended update frames,
    /// `[u32 len][loro blob]` each, so a stroke burst appends ~a change
    /// instead of rewriting the whole document. `load` reads either a
    /// bare blob (web/IDB writes raw `save()` bytes) or the framed file.
    pub fn save_file(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| PageError::Message(format!("{}: {e}", parent.display())))?;
            }
        }
        let existing = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        self.doc.commit();
        let vv = self.doc.oplog_vv();
        let mut rewrite = self.rewrite || existing == 0 || existing >= COMPACT_AFTER;
        if !rewrite && vv == self.saved_vv {
            return Ok(());
        }
        let inc = if rewrite {
            Vec::new()
        } else {
            self.doc
                .export(ExportMode::updates(&self.saved_vv))
                .map_err(|e| PageError::Message(format!("updates export: {e}")))?
        };
        if !rewrite && existing.saturating_add(4 + inc.len() as u64) >= COMPACT_AFTER {
            rewrite = true;
        }
        // `saved_vv` (and `rewrite`) change only after the write lands:
        // a failed write must leave the next save to send the same ops.
        if rewrite {
            let snap = self
                .doc
                .export(ExportMode::Snapshot)
                .map_err(|e| PageError::Message(format!("snapshot export: {e}")))?;
            write_all(path, &frame(&snap))?;
            self.rewrite = false;
        } else {
            let appended = std::fs::OpenOptions::new()
                .append(true)
                .open(path)
                .and_then(|mut f| f.write_all(&frame(&inc)).and_then(|()| f.sync_data()));
            if let Err(e) = appended {
                // Part of the frame may be on disk. Rewrite the whole
                // file next time, so a torn tail never sits mid-file.
                self.rewrite = true;
                return Err(PageError::Message(format!("{}: {e}", path.display())));
            }
        }
        self.saved_vv = vv;
        Ok(())
    }

    /// `kind` field of a saved doc, page, namespace, workspace alike,
    /// used to tell the file types apart. Reads either encoding.
    pub fn peek_kind(bytes: &[u8]) -> Option<String> {
        let doc = new_doc();
        doc.import_batch(&unframe(bytes).ok()?).ok()?;
        match doc.get_map("meta").get("kind") {
            Some(ValueOrContainer::Value(LoroValue::String(s))) => Some(s.to_string()),
            _ => None,
        }
    }

    pub fn peek_kind_file(path: impl AsRef<Path>) -> Option<String> {
        let bytes = std::fs::read(path).ok()?;
        Self::peek_kind(&bytes)
    }

    pub fn is_page(bytes: &[u8]) -> bool {
        Self::peek_kind(bytes).as_deref() == Some(KIND)
    }

    pub fn is_page_file(path: impl AsRef<Path>) -> bool {
        Self::peek_kind_file(path).as_deref() == Some(KIND)
    }

    /// Source from a `.mim` file or a literate page (loro bytes,
    /// sniffed, so either file extension works).
    pub fn source_from_path(path: impl AsRef<Path>) -> Result<String> {
        let path = path.as_ref();
        let bytes = std::fs::read(path)
            .map_err(|e| PageError::Message(format!("{}: {e}", path.display())))?;
        let as_page = matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("loro") | Some("memex") | Some("lit")
        ) || Self::is_page(&bytes);
        if as_page {
            Self::load(&bytes)?.source()
        } else {
            String::from_utf8(bytes)
                .map_err(|e| PageError::Message(format!("{}: {e}", path.display())))
        }
    }

    /// Replace this page with a previously saved document (undo / load).
    /// The undo manager rebinds to the swapped-in doc automatically,
    /// wholesale replacement is level-triggered by nature; gesture undo
    /// and `revert_to` are the edge-triggered paths.
    pub fn restore(&mut self, bytes: &[u8]) -> Result<()> {
        *self = Self::load(bytes)?;
        self.rewrite = true;
        self.persist_full_next = true;
        Ok(())
    }

    /// Flush pending ops into a commit, closes the undo step the open
    /// gesture group is accumulating. `History` calls this at gesture
    /// boundaries; commits also happen implicitly on export/`heads`.
    pub fn commit(&mut self) {
        self.doc.commit();
    }

    /// `commit`, stamped `ms` (Unix ms) instead of the clock. Loro keeps
    /// stamps non-decreasing along the history a commit sees, so a stamp
    /// older than the newest change already in the doc lands at that
    /// change's time. A bare doc takes any stamp: build dated history
    /// there and import it (the age view's e2e does).
    pub fn commit_at(&mut self, ms: i64) {
        self.doc.set_next_commit_timestamp(ms);
        self.doc.commit();
    }

    /// Append one embedded-CRDT update frame to `name`'s wire list.
    /// Commits under the `"chan"` origin, excluded from undo recording,
    /// so a gesture undo can never erase frames peers may already have
    /// imported.
    pub fn chan_push(&mut self, name: &str, frame: &[u8]) -> Result<()> {
        self.commit(); // flush unrelated pending ops under their own origin
        self.doc.set_next_commit_origin("chan");
        self.chan_list(name)
            .push(LoroValue::Binary(frame.to_vec().into()))?;
        self.commit();
        Ok(())
    }

    /// Names of every `chan:<name>` wire list present, the host's
    /// frame bridge enumerates these to feed each open channel doc.
    ///
    /// Shallow: root names only. This runs per frame on multiplayer
    /// pages, and a deep read would clone every blob on the page.
    pub fn chan_names(&self) -> Vec<String> {
        let LoroValue::Map(root) = self.doc.get_value() else {
            return Vec::new();
        };
        root.keys()
            .filter_map(|k| k.strip_prefix("chan:").map(|s| s.to_string()))
            .collect()
    }

    /// Fold `name`'s wire list into a single checkpoint frame: every
    /// element at this doc's frontier is deleted and `snap` is pushed,
    /// one commit under the `"chan"` origin like [`chan_push`].
    /// `snap` must cover all the dropped frames' ops (the
    /// feed-then-snapshot export `chan_compact_frame` produces, never a
    /// state-only export, a peer that missed history must be able to
    /// re-export the prefix from it). List deletes merge element-wise,
    /// so a *concurrent* `chan_push` from a peer (an element this doc
    /// hadn't seen) survives alongside the checkpoint.
    pub fn chan_compact(&mut self, name: &str, snap: &[u8]) -> Result<()> {
        self.commit(); // flush unrelated pending ops under their own origin
        self.doc.set_next_commit_origin("chan");
        let list = self.chan_list(name);
        let n = list.len();
        if n > 0 {
            list.delete(0, n)?;
        }
        list.push(LoroValue::Binary(snap.to_vec().into()))?;
        self.commit();
        Ok(())
    }

    /// The wire frames currently in `name`'s list, in list order. Order
    /// is not meaningful to a CRDT, callers must merge, not replay.
    pub fn chan_frames(&self, name: &str) -> Vec<Vec<u8>> {
        let list = self.chan_list(name);
        let mut out = Vec::with_capacity(list.len());
        for i in 0..list.len() {
            if let Some(ValueOrContainer::Value(LoroValue::Binary(b))) = list.get(i) {
                out.push((*b).clone());
            }
        }
        out
    }

    /// The undo manager bound to this document.
    pub(crate) fn undo_mgr(&mut self) -> &mut UndoManager {
        &mut self.undo
    }

    /// Set the gesture id that the next undo/redo items carry.
    pub(crate) fn set_undo_tag(&self, tag: i64) {
        self.undo_tag.store(tag, Ordering::Relaxed);
    }

    pub(crate) fn undo_tag(&self) -> i64 {
        self.undo_tag.load(Ordering::Relaxed)
    }

    /// Frontiers of the current document, the merge heads.
    pub fn heads(&mut self) -> Frontiers {
        self.doc.commit();
        self.doc.oplog_frontiers()
    }

    /// `heads()` as portable bytes (`Frontiers::encode`), the machine
    /// form of `heads_key`, for `revert_to_bytes`.
    pub fn heads_bytes(&mut self) -> Vec<u8> {
        self.heads().encode()
    }

    /// Decode `heads_bytes` back into frontiers. `None` on bad bytes.
    pub fn frontiers_from_bytes(bytes: &[u8]) -> Option<Frontiers> {
        Frontiers::decode(bytes).ok()
    }

    /// Rewind to a previous version by *appending the inverse ops*, the
    /// edge-triggered restore: the revert is itself a transition, so it
    /// merges to peers like any edit and never discards their work
    /// (unlike `restore`, which swaps the whole document). The revert ops
    /// run with the undo manager paused so they don't register as an
    /// undo step. `History` tracks them as transitions instead.
    pub fn revert_to(&mut self, heads: &Frontiers) -> Result<()> {
        self.undo.group_end();
        self.undo.pause();
        let r = self.doc.revert_to(heads).map_err(PageError::from);
        self.doc.commit();
        self.undo.resume();
        r
    }

    /// The transition between two versions, `apply_diff(diff(a, b))`
    /// moves a doc at `a` to `b`, and `diff(b, a)` is its inverse. Both
    /// endpoints' frontiers must exist in this doc's history.
    pub fn diff(&self, a: &Frontiers, b: &Frontiers) -> Result<DiffBatch> {
        Ok(self.doc.diff(a, b)?)
    }

    /// Apply a transition produced by `diff` to the current state.
    pub fn apply_diff(&mut self, diff: DiffBatch) -> Result<()> {
        self.doc.apply_diff(diff)?;
        self.doc.commit();
        Ok(())
    }

    /// Oplog version vector, the per-peer high-water marks. `vv` is the
    /// currency for "which ops arrived between two points": the ops a
    /// merge imported are `pre.diff(&post).forward`.
    pub fn oplog_vv(&mut self) -> VersionVector {
        self.doc.commit();
        self.doc.oplog_vv()
    }

    /// The op spans appended since `from`, the set a `revert_spans`
    /// undoes. Empty `Vec` means nothing arrived.
    pub fn spans_since(&mut self, from: &VersionVector) -> Vec<IdSpan> {
        self.doc.commit();
        from.diff(&self.doc.oplog_vv())
            .get_id_spans_right()
            .collect()
    }

    /// Invert exactly these op spans, the op-level revert: counter-ops
    /// are appended for *those ops only*, so concurrent edits and later
    /// merges survive (unlike `revert_to`, which rewinds state to a
    /// frontier and eats whatever isn't in it). Returns the spans of the
    /// inverse ops this emitted, inverting *those* is the redo.
    pub fn revert_spans(&mut self, spans: &[IdSpan]) -> Result<Vec<IdSpan>> {
        self.doc.commit();
        let from = self.doc.oplog_vv();
        self.undo.group_end();
        self.undo.pause();
        let r = (|| {
            for &span in spans {
                self.doc.undo_span(span)?;
            }
            self.doc.commit();
            Ok::<_, PageError>(())
        })();
        self.undo.resume();
        r?;
        Ok(from
            .diff(&self.doc.oplog_vv())
            .get_id_spans_right()
            .collect())
    }

    /// Stable id for the current frontiers (sorted `counter@peer`, joined).
    pub fn heads_key(&mut self) -> String {
        let mut keys: Vec<String> = self.heads().iter().map(|id| id.to_string()).collect();
        keys.sort();
        keys.join("+")
    }

    pub fn merge(&mut self, other: &mut Page) -> Result<()> {
        self.doc.commit();
        let updates = other.doc.export(ExportMode::all_updates())?;
        self.doc.import(&updates)?;
        Ok(())
    }

    // ----- wire sync (peer-to-peer) -----

    /// The oplog version vector as portable bytes, "send me everything
    /// since this" on the wire. The machine form of a sync handshake.
    pub fn vv_bytes(&mut self) -> Vec<u8> {
        self.oplog_vv().encode()
    }

    /// Decode `vv_bytes`; `None` on bad input (never panics the caller).
    pub fn vv_from_bytes(bytes: &[u8]) -> Option<VersionVector> {
        VersionVector::decode(bytes).ok()
    }

    /// The union of two encoded version vectors (empty = nothing).
    /// "a peer has everything either says". `None` on bad input.
    pub fn vv_merge(a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
        let dec = |x: &[u8]| {
            if x.is_empty() {
                Some(VersionVector::default())
            } else {
                VersionVector::decode(x).ok()
            }
        };
        let mut v = dec(a)?;
        v.merge(&dec(b)?);
        Some(v.encode())
    }

    /// The per-peer minimum of two encoded version vectors (empty =
    /// nothing): a peer either one lacks is absent. A known version
    /// trimmed to a copy is `vv_meet(known, copy)`: it drops what the log
    /// cannot back, and it never takes in an op the copy holds beyond
    /// the known version, which is a local op the host has not received.
    /// `None` on bad input.
    // r[impl sync.fork.trim]
    pub fn vv_meet(a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
        let dec = |x: &[u8]| {
            if x.is_empty() {
                Some(VersionVector::default())
            } else {
                VersionVector::decode(x).ok()
            }
        };
        let (a, b) = (dec(a)?, dec(b)?);
        let mut v = VersionVector::default();
        for (p, &c) in a.iter() {
            if let Some(&d) = b.get(p) {
                v.insert(*p, c.min(d));
            }
        }
        Some(v.encode())
    }

    // r[impl sync.fork.behind]
    /// The peers `want` is ahead of `have` on, as `(peer, have, want)`
    /// counters sorted by peer, end exclusive. Empty when `have` already
    /// covers `want`. Both are encoded version vectors (empty = nothing).
    /// A browser compares its doc's oplog version with what the keeper
    /// already served it: a row means ops were served but never applied,
    /// so they parked and were lost. `None` on bad input.
    pub fn vv_missing(have: &[u8], want: &[u8]) -> Option<Vec<(u64, i32, i32)>> {
        let dec = |x: &[u8]| {
            if x.is_empty() {
                Some(VersionVector::default())
            } else {
                VersionVector::decode(x).ok()
            }
        };
        let (h, w) = (dec(have)?, dec(want)?);
        let mut out: Vec<(u64, i32, i32)> = w
            .iter()
            .filter_map(|(p, &c)| {
                let got = h.get(p).copied().unwrap_or(0);
                (c > got).then_some((*p, got, c))
            })
            .collect();
        out.sort();
        Some(out)
    }

    /// The version an update blob brings its ops up to, per peer it
    /// touches, merge it into a peer's known version after the peer
    /// has the blob. `None` on bad input.
    pub fn update_end_vv(bytes: &[u8]) -> Option<Vec<u8>> {
        loro::LoroDoc::decode_import_blob_meta(bytes, false)
            .ok()
            .map(|m| m.partial_end_vv.encode())
    }

    /// Everything the peer at `from` is missing, the incremental update
    /// for their version vector. `None` exports the whole history.
    pub fn export_since(&mut self, from: Option<VersionVector>) -> Result<Vec<u8>> {
        self.doc.commit();
        let mode = match from {
            Some(vv) => ExportMode::updates_owned(vv),
            None => ExportMode::all_updates(),
        };
        Ok(self.doc.export(mode)?)
    }

    /// What the peer at `from` is missing of *these* peers' ops only,
    /// a non-admin's push, which may carry nothing it can't claim
    /// (docs/crdt-trust.md). Other peers count as fully held, so their
    /// ops stay out; empty `from` means nothing held.
    pub fn export_own_since(&mut self, from: &[u8], own: &[u64]) -> Result<Vec<u8>> {
        self.doc.commit();
        let mut vv = if from.is_empty() {
            VersionVector::default()
        } else {
            Self::vv_from_bytes(from)
                .ok_or_else(|| PageError::Message("bad version vector".into()))?
        };
        for (p, c) in self.doc.oplog_vv().iter() {
            if !own.contains(p) && vv.get(p).is_none_or(|have| have < c) {
                vv.insert(*p, *c);
            }
        }
        Ok(self.doc.export(ExportMode::updates_owned(vv))?)
    }

    /// Import remote update bytes (incremental or full). CRDT import is
    /// atomic and dedups already-seen ops, so the wire protocol can be
    /// sloppy about resends. Bad bytes → `Err`, doc untouched.
    ///
    /// Silences `ImportStatus.pending`: ops whose causal deps the doc
    /// lacks are parked, not applied. Callers that must know use
    /// `import_update_status`.
    pub fn import_update(&mut self, bytes: &[u8]) -> Result<()> {
        self.import_update_status(bytes)?;
        Ok(())
    }

    /// `import_update` returning Loro's status — `pending` ranges are
    /// ops held for causal deps this doc doesn't have (they never show
    /// until the dep lands). A parked range means the delta assumed
    /// state that never reached this replica.
    /// `import_update` returning Loro's status — `pending` ranges are
    /// ops held for causal deps this doc doesn't have (they never show
    /// until the dep lands). A parked range means the delta assumed
    /// state that never reached this replica.
    pub fn import_update_status(&mut self, bytes: &[u8]) -> Result<loro::ImportStatus> {
        self.doc.commit();
        Ok(self.doc.import(bytes)?)
    }

    /// Merge-fixup for fork twins: a `cards` entry whose mint op rides
    /// in `arrivals` (`(peer, start, end)` counter ranges, end
    /// exclusive — the shape [`Self::blob_peers`] answers) with the
    /// same non-empty kind+text as a held card minted by the same
    /// *person* is one write committed on both sides of a replica
    /// split, not a second card. `author_of` maps a minting peer to
    /// its person (the seal layer knows; a page does not); a peer it
    /// can't attribute groups under itself — peer is device-derived,
    /// so same peer is still same person.
    ///
    /// The earliest mint (lowest counter, ties broken by peer)
    /// survives, records the absorbed card ids in its `fork-twin`
    /// field, and the twins are deleted — flag and delete are ordinary
    /// ops under the undo-excluded `merge` origin, so every replica
    /// running this after import converges on the same survivor. A
    /// group whose twins all predate `arrivals` is left alone: the
    /// fix rewrites what this merge brought, not history it
    /// inherited. Returns `(survivor, absorbed)` pairs; empty when
    /// nothing doubled.
    pub fn dedup_verbatim_twins(
        &mut self,
        arrivals: &[(u64, i32, i32)],
        author_of: impl Fn(u64) -> Option<String>,
    ) -> Result<Vec<(String, Vec<String>)>> {
        let arrived = |peer: u64, counter: i32| {
            arrivals
                .iter()
                .any(|&(p, s, e)| p == peer && counter >= s && counter < e)
        };
        // (key, counter) bucketed by (author, kind, body).
        let mut groups: HashMap<(String, String, String), Vec<(String, i32, bool)>> =
            HashMap::new();
        self.cards_map().for_each(|key, v| {
            let ValueOrContainer::Container(Container::Map(obj)) = &v else {
                return;
            };
            let ContainerID::Normal { peer, counter, .. } = obj.id() else {
                return;
            };
            let Some(ValueOrContainer::Container(Container::Text(text))) = obj.get("text") else {
                return;
            };
            let body = text.to_string();
            if body.is_empty() {
                return;
            }
            let who = author_of(peer).unwrap_or_else(|| format!("peer:{peer}"));
            groups
                .entry((who, str_or(obj, "kind", CELL_KIND_CODE), body))
                .or_default()
                .push((key.to_string(), counter, arrived(peer, counter)));
        });
        let mut out = Vec::new();
        let mut flags: Vec<(String, String)> = Vec::new();
        let mut kills = Vec::new();
        for mut twins in groups.into_values() {
            if twins.len() < 2 || !twins.iter().any(|(_, _, arrived)| *arrived) {
                continue;
            }
            // Lowest counter wins; ties across peers break on the card
            // key — a total order every replica computes alike.
            twins.sort_by_key(|(k, c, _)| (*c, k.clone()));
            let winner = twins[0].0.clone();
            let absorbed: Vec<String> = twins[1..].iter().map(|(k, _, _)| k.clone()).collect();
            let mut ids = absorbed.clone();
            if let Some(ValueOrContainer::Container(Container::Map(obj))) =
                self.cards_map().get(&winner)
            {
                if let Some(prev) = str_at(&obj, "fork-twin").ok().filter(|s| !s.is_empty()) {
                    ids = prev.split(',').map(str::to_string).chain(ids).collect();
                }
            }
            flags.push((winner.clone(), ids.join(",")));
            kills.extend(absorbed.iter().cloned());
            out.push((winner, absorbed));
        }
        if kills.is_empty() {
            return Ok(out);
        }
        self.commit(); // flush unrelated pending ops under their own origin
        self.doc.set_next_commit_origin("merge");
        for (k, joined) in &flags {
            if let Some(ValueOrContainer::Container(Container::Map(obj))) =
                self.cards_map().get(k)
            {
                obj.insert("fork-twin", joined.as_str())?;
            }
        }
        for k in &kills {
            self.cards_map().delete(k)?;
        }
        self.commit();
        Ok(out)
    }

    /// Rewind the doc's *state* to the version `vv` by appending inverse
    /// ops, history keeps everything, so peers converge on the revert
    /// like any other edit. A room host's kick uses this to erase a
    /// presenter's last few seconds before the broadcast delay lets
    /// them out. `vv` must be a version this doc already contains.
    pub fn revert_to_vv(&mut self, vv: &[u8]) -> Result<()> {
        self.doc.commit();
        let vv = Self::vv_from_bytes(vv)
            .ok_or_else(|| PageError::Message("bad version vector".into()))?;
        let frontiers = self.doc.vv_to_frontiers(&vv);
        // Not a gesture: the caller records it (a `Transition`) or, for a
        // host refusing ops, deliberately leaves it off the undo stack.
        // Recorded here it would merge into the open gesture's item, and
        // undoing that gesture would replay the reverted ops.
        self.undo.group_end();
        self.undo.pause();
        let r = self.doc.revert_to(&frontiers).map_err(PageError::from);
        self.doc.commit();
        self.undo.resume();
        r
    }

    /// A copy of this doc whose history *ends* at `vv`, unlike
    /// `revert_to_vv`, which keeps every op and lets them dedupe on
    /// re-import, the forked doc has never seen post-`vv` ops, so an
    /// `export_since(vv)` delta replays onto it wholesale. That's the
    /// only way to reconstruct a sharer's replica: a share carries ops
    /// the sharer already had (theirs *and* the host's), and against a
    /// reverted host copy the host's own ops dedupe and never re-apply.
    /// `vv` must be a version this doc already contains.
    pub fn fork_to_vv(&self, vv: &[u8]) -> Result<Page> {
        self.doc.commit();
        let vv = Self::vv_from_bytes(vv)
            .ok_or_else(|| PageError::Message("bad version vector".into()))?;
        let frontiers = self.doc.vv_to_frontiers(&vv);
        let doc = self.doc.fork_at(&frontiers)?;
        Self::from_doc(doc)
    }

    /// Does this doc hold any op the peer at `vv` lacks? (An empty
    /// `export_since` still encodes a header, so byte length can't tell.)
    pub fn has_ops_beyond(&mut self, vv: &[u8]) -> bool {
        self.doc.commit();
        let Some(vv) = Self::vv_from_bytes(vv) else {
            return true;
        };
        !vv.includes_vv(&self.doc.oplog_vv())
    }

    /// Which peers an update blob carries ops for, and the counter range
    /// per peer: `(peer, start, end)`, end exclusive. Read from the blob's
    /// header without importing it, the room host checks authorship
    /// (docs/crdt-trust.md) before letting untrusted ops in.
    pub fn blob_peers(bytes: &[u8]) -> Result<Vec<(u64, i32, i32)>> {
        let meta = LoroDoc::decode_import_blob_meta(bytes, false)?;
        let mut out: Vec<(u64, i32, i32)> = meta
            .partial_end_vv
            .iter()
            .map(|(peer, end)| {
                let start = meta.partial_start_vv.get(peer).copied().unwrap_or(0);
                (*peer, start, *end)
            })
            .collect();
        out.sort();
        Ok(out)
    }

    /// The ops an update blob builds on that it does not carry: its
    /// start frontier, as `(peer, counter)` op ids. A doc lacking one
    /// parks every op that depends on it. Unlike `blob_peers`, this
    /// names the *missing* op's peer, which may be a peer the blob
    /// carries nothing of (a birth op under a peer no body owns).
    pub fn blob_deps(bytes: &[u8]) -> Result<Vec<(u64, i32)>> {
        let meta = LoroDoc::decode_import_blob_meta(bytes, false)?;
        let mut out: Vec<(u64, i32)> = meta.start_frontiers.iter().map(|id| (id.peer, id.counter)).collect();
        out.sort();
        out.dedup();
        Ok(out)
    }

    /// This doc's version vector as `(peer, counter)` pairs, how far it
    /// has seen each peer's ops (exclusive).
    pub fn vv_counters(&mut self) -> Vec<(u64, i32)> {
        let mut out: Vec<(u64, i32)> = self.oplog_vv().iter().map(|(p, c)| (*p, *c)).collect();
        out.sort();
        out
    }

    /// This replica's peer id, the author stamp on ops it writes. Used
    /// by the history explorer to label "you" vs foreign authors.
    pub fn peer_id(&self) -> u64 {
        self.doc.peer_id()
    }

    /// Pin this replica's peer id. Concurrent inserts at one spot order
    /// by peer id, tests and replay harnesses need deterministic ids to
    /// compare runs; production keeps the random default.
    pub fn set_peer_id(&self, id: u64) -> Result<()> {
        Ok(self.doc.set_peer_id(id)?)
    }

    /// Human-readable dump of the ops after `vv` (Loro's JSON update
    /// schema, Debug-printed). Diagnostics: "what is this doc holding
    /// that the peer at `vv` isn't?"
    pub fn debug_ops_since(&mut self, vv: &[u8]) -> String {
        self.doc.commit();
        let from = Self::vv_from_bytes(vv).unwrap_or_default();
        format!(
            "{:#?}",
            self.doc.export_json_updates(&from, &self.doc.oplog_vv())
        )
    }

    /// The current state with (almost) no history, loro's state-only
    /// snapshot. What a new room visitor or a published snapshot gets:
    /// deleted text, reverted edits and removed images don't travel.
    pub fn export_state_only(&mut self) -> Result<Vec<u8>> {
        self.doc.commit();
        Ok(self.doc.export(ExportMode::state_only(None))?)
    }

    /// Timed chunks of this page's recorded history, the retroactive
    /// creation tape. Changes are visited oldest→newest; commits more
    /// than `burst_gap_ms` apart start a new `updates_in_range` blob, and
    /// a chunk's `dt` is the gap since the previous chunk's last change.
    /// Pages written before timestamp recording have every change at 0,
    /// they're sliced into fixed windows with synthetic pacing. For a
    /// shallow doc (a state-only load) chunk 0 is the shallow base,
    /// since the history under it is gone.
    // r[impl edittape.card]
    pub fn tape_chunks(&mut self, burst_gap_ms: i64) -> Result<Vec<(i64, Vec<u8>)>> {
        let metas = self.change_metas()?;
        let base = if self.doc.is_shallow() {
            Some(self.doc.export(ExportMode::state_only(Some(
                &self.doc.shallow_since_frontiers(),
            )))?)
        } else {
            None
        };
        self.tape_pack(metas, base, burst_gap_ms)
    }

    /// Timed chunks of just the ops past `vv`, a share's replay tape.
    /// Chunk 0 is the state at `vv` (the shallow base a bare page builds
    /// from); the rest are the new changes burst-grouped by commit gap,
    /// same pacing as `tape_chunks`. Replaces the live recorder the
    /// fork tape used to need, commit timestamps carry the timing.
    /// `vv` must be a version this doc already contains.
    pub fn tape_chunks_since(
        &mut self,
        vv: &[u8],
        burst_gap_ms: i64,
    ) -> Result<Vec<(i64, Vec<u8>)>> {
        self.doc.commit();
        let vv = Self::vv_from_bytes(vv)
            .ok_or_else(|| PageError::Message("bad version vector".into()))?;
        let base = self
            .doc
            .export(ExportMode::state_only(Some(&self.doc.vv_to_frontiers(&vv))))?;
        let seen: HashMap<u64, i32> = vv.iter().map(|(p, c)| (*p, *c)).collect();
        let mut metas = self.change_metas()?;
        metas.retain(|m| m.id.counter + m.len as i32 > seen.get(&m.id.peer).copied().unwrap_or(0));
        self.tape_pack(metas, Some(base), burst_gap_ms)
    }

    /// Every change in the oplog, lamport-sorted, a valid causal order
    /// (a change's deps always carry smaller lamports).
    fn change_metas(&mut self) -> Result<Vec<ChangeMeta>> {
        self.doc.commit();
        let ids: Vec<_> = self.doc.oplog_frontiers().iter().collect();
        let mut metas = Vec::new();
        if !ids.is_empty() {
            self.doc
                .travel_change_ancestors(&ids, &mut |m| {
                    metas.push(m);
                    std::ops::ControlFlow::Continue(())
                })
                .map_err(|e| PageError::Message(format!("history walk: {e}")))?;
        }
        metas.sort_unstable_by_key(|m| (m.lamport, m.id.peer));
        Ok(metas)
    }

    /// Burst-pack `metas` (oldest→newest) into `(dt, updates_in_range)`
    /// chunks, `base`, when given, is chunk 0.
    fn tape_pack(
        &self,
        metas: Vec<ChangeMeta>,
        base: Option<Vec<u8>>,
        burst_gap_ms: i64,
    ) -> Result<Vec<(i64, Vec<u8>)>> {
        /// Changes per chunk when the oplog has no real timing, keeps
        /// the replay animated instead of dumping the page in one step.
        const UNTIMED_WINDOW: usize = 24;
        const UNTIMED_DT: i64 = 100;

        let mut out: Vec<(i64, Vec<u8>)> = Vec::new();
        if let Some(base) = base {
            out.push((0, base));
        }

        let gap = burst_gap_ms.max(0);
        let timed = metas.iter().any(|m| m.timestamp != 0);
        let mut spans: Vec<IdSpan> = Vec::new();
        let mut burst_first = 0i64;
        let mut last_ts = 0i64;
        let mut prev_end: Option<i64> = None;
        let mut in_burst = 0usize;
        for m in metas {
            let cut = if timed {
                !spans.is_empty() && m.timestamp - last_ts > gap
            } else {
                in_burst >= UNTIMED_WINDOW
            };
            if cut {
                let dt = match prev_end {
                    None => 0,
                    Some(end) if timed => (burst_first - end).max(0),
                    Some(_) => UNTIMED_DT,
                };
                let bytes = self
                    .doc
                    .export(ExportMode::updates_in_range(std::mem::take(&mut spans)))?;
                out.push((dt, bytes));
                prev_end = Some(last_ts);
                in_burst = 0;
            }
            if spans.is_empty() {
                burst_first = m.timestamp;
            }
            last_ts = m.timestamp;
            spans.push(IdSpan::new(
                m.id.peer,
                m.id.counter,
                m.id.counter + m.len as i32,
            ));
            in_burst += 1;
        }
        if !spans.is_empty() {
            let dt = match prev_end {
                None => 0,
                Some(end) if timed => (burst_first - end).max(0),
                Some(_) => UNTIMED_DT,
            };
            let bytes = self
                .doc
                .export(ExportMode::updates_in_range(std::mem::take(&mut spans)))?;
            out.push((dt, bytes));
        }
        Ok(out)
    }

    /// Delete this page's history: rebuild it from a state-only snapshot,
    /// so everything ever deleted or reverted is gone from this copy.
    /// Peers that already synced keep what they have; later syncs with
    /// them still work (their new ops build on versions we still hold).
    /// Media no card names any more is deleted first, so "delete
    /// history" also drops removed images, audio and video bytes.
    pub fn trim_history(&mut self) -> Result<()> {
        self.prune_blobs()?;
        let bytes = self.export_state_only()?;
        let doc = new_doc();
        doc.import(&bytes)?;
        let mut fresh = Self::from_doc(doc)?;
        fresh.rewrite = true; // a framed file must not append to old bytes
        *self = fresh;
        self.persist_full_next = true;
        Ok(())
    }

    /// Source as a `.mim` file would contain it, no CRDT envelope.
    pub fn export_mim(&self) -> Result<String> {
        Ok(ensure_newline(self.source()?))
    }

    pub fn name(&self) -> Result<String> {
        str_at(&self.meta(), "name")
    }

    pub fn set_name(&mut self, name: &str) -> Result<()> {
        self.meta().insert("name", name)?;
        Ok(())
    }

    pub fn view(&self) -> (f64, f64, f64) {
        let meta = self.meta();
        (
            f64_or(&meta, "pan_x", 0.0),
            f64_or(&meta, "pan_y", 0.0),
            f64_or(&meta, "zoom", 1.0),
        )
    }

    pub fn set_view(&mut self, pan_x: f64, pan_y: f64, zoom: f64) -> Result<()> {
        let meta = self.meta();
        meta.insert("pan_x", pan_x)?;
        meta.insert("pan_y", pan_y)?;
        meta.insert("zoom", zoom)?;
        Ok(())
    }

    /// Painted title: the stored name, or the first `//` heading on an untitled page.
    pub fn title(&self) -> String {
        match self.name() {
            Ok(name) if is_given_name(&name) => name,
            _ => self
                .source()
                .ok()
                .as_deref()
                .and_then(source_heading)
                .unwrap_or(UNTITLED)
                .to_string(),
        }
    }

    pub fn width(&self) -> Result<u32> {
        Ok(i64_at(&self.meta(), "width")? as u32)
    }

    pub fn height(&self) -> Result<u32> {
        Ok(i64_at(&self.meta(), "height")? as u32)
    }

    /// The visible canvas window in plane coords. Content lives in the
    /// unbounded plane; `(origin_x, origin_y, width, height)` is only where
    /// the window sits on it. Older docs without an origin read as (0, 0).
    pub fn canvas_rect(&self) -> (f64, f64, u32, u32) {
        let meta = self.meta();
        (
            f64_or(&meta, "origin_x", 0.0),
            f64_or(&meta, "origin_y", 0.0),
            self.width().unwrap_or(WIDTH),
            self.height().unwrap_or(HEIGHT),
        )
    }

    pub fn set_canvas_rect(&mut self, ox: f64, oy: f64, w: u32, h: u32) -> Result<()> {
        let meta = self.meta();
        // Every mount calls this, writing unchanged values would mint
        // ops each time (a room visitor's copy would "fork" by opening).
        let same = matches!(val_at(&meta, "origin_x"), Some(LoroValue::Double(v)) if v == ox)
            && matches!(val_at(&meta, "origin_y"), Some(LoroValue::Double(v)) if v == oy)
            && matches!(val_at(&meta, "width"), Some(LoroValue::I64(v)) if v == w as i64)
            && matches!(val_at(&meta, "height"), Some(LoroValue::I64(v)) if v == h as i64);
        if same {
            return Ok(());
        }
        meta.insert("origin_x", ox)?;
        meta.insert("origin_y", oy)?;
        meta.insert("width", w as i64)?;
        meta.insert("height", h as i64)?;
        Ok(())
    }

    /// Generic `meta` string slot, for keys without a named accessor
    /// yet (e.g. `mimas_spec`, the interpreter-compat stamp). `None`
    /// when unset; a non-string value is a doc bug, not a missing key.
    pub fn meta_get(&self, key: &str) -> Result<Option<String>> {
        match val_at(&self.meta(), key) {
            Some(LoroValue::String(s)) => Ok(Some(s.to_string())),
            Some(other) => Err(PageError::Message(format!(
                "meta.{key} holds {other:?}, expected str"
            ))),
            None => Ok(None),
        }
    }

    pub fn meta_set(&mut self, key: &str, value: &str) -> Result<()> {
        self.meta().insert(key, value)?;
        Ok(())
    }

    /// Drop a meta key; a missing one is not an error.
    pub fn meta_delete(&mut self, key: &str) -> Result<()> {
        if self.meta().get(key).is_some() {
            self.meta().delete(key)?;
        }
        Ok(())
    }

    /// Meta keys, sorted, the carry manifest enumerates its per-key
    /// record fields (`meta.carry.names.<id>` …) this way; flat keys
    /// merge per key, no index list to tear.
    pub fn meta_keys(&self) -> Vec<String> {
        let mut ks: Vec<String> = self.meta().keys().map(|k| k.to_string()).collect();
        ks.sort();
        ks
    }

    /// Copy `src`'s `meta` scalars and `layer_order` verbatim, keeping
    /// value types, `meta_set` can't express the numeric fields, and a
    /// fresh-authored republish needs the whole header, not just the
    /// string keys. `kind`/`version`/`owner` are skipped: doc identity
    /// (`empty` writes its own) and the ledger pin, not content.
    pub fn copy_meta_from(&mut self, src: &Page) -> Result<()> {
        let dm = self.meta();
        for k in src.meta().keys() {
            if matches!(k.as_str(), "kind" | "version" | "owner") {
                continue;
            }
            if let Some(ValueOrContainer::Value(v)) = src.meta().get(&k) {
                dm.insert(&k, v)?;
            }
        }
        self.set_layer_order(&src.layer_order())
    }

    pub fn pen(&self) -> Result<Pen> {
        let s = str_at(&self.meta(), "pen")?;
        Pen::from_str(&s).ok_or_else(|| PageError::Message(format!("unknown pen {s}")))
    }

    pub fn set_pen(&mut self, pen: Pen) -> Result<()> {
        self.meta().insert("pen", pen.as_str())?;
        Ok(())
    }

    /// Every card in program order: `ord` ascending (a card's y when it
    /// was inserted), then x, then id. Drags move the picture, never
    /// the program; reorder deliberately with [`Self::set_card_ord`] or
    /// [`Self::reset_card_order`]. Prose cards ride along; see
    /// [`Self::code_cards`].
    pub fn cards(&self) -> Vec<Card> {
        let (cards, _) = self.admit_cards();
        cards
    }

    /// `cards` split into kept entries and what did not admit. Scalar
    /// fields still read with their defaults (`f64_or`/`str_or`); only
    /// the entry's own shape (not a map, no text object) drops it.
    fn admit_cards(&self) -> (Vec<Card>, Vec<DropNote>) {
        let mut cards = Vec::new();
        let mut dropped = Vec::new();
        // r[impl edittape.stage.cells]
        // A bare stage imports updates without loading a snapshot. Subsequent
        // splices still address the text containers under the original root.
        let mut root = self.cards_map();
        if root.is_empty() {
            root = self.doc.try_get_map("cells").unwrap_or(root);
        }
        root.for_each(|key, v| {
            match decode_card(key, &v) {
                Ok(pair) => cards.push(pair),
                Err(reason) => dropped.push(DropNote {
                    list: "cards",
                    key: key.to_string(),
                    reason,
                }),
            }
        });
        cards.sort_by(|(a_ord, a), (b_ord, b)| {
            a_ord
                .partial_cmp(b_ord)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
                .then(a.id.cmp(&b.id))
        });
        (cards.into_iter().map(|(_, c)| c).collect(), dropped)
    }

    /// Everything the page's content collections would drop on a read
    /// right now — cards, strokes, texts, items — each with the key it
    /// sat under and the reason it did not admit. Readers degrade (the
    /// kept entries are what they already return); `admit` is how the
    /// loss gets told. Call it on load and after merges: an empty
    /// report is the schema-compat contract holding.
    pub fn admit(&self) -> Vec<DropNote> {
        let mut notes = self.admit_cards().1;
        notes.extend(self.admit_strokes().1);
        notes.extend(self.admit_texts().1);
        notes.extend(self.admit_items().1);
        notes
    }

    /// Just the code cards, in the order [`Self::source`] concatenates them.
    pub fn code_cards(&self) -> Vec<Card> {
        self.cards().into_iter().filter(Card::is_code).collect()
    }

    /// Add a card at `(x, y)`; `w` is the wrap/edit width, `h` a display
    /// height hint (`0` = derive from content). Returns the card's id.
    pub fn add_card(&mut self, x: f64, y: f64, w: f64, kind: &str, text: &str) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        self.insert_card(&id, x, y, w, kind, text)?;
        Ok(id)
    }

    pub fn card_for_insert_key(&self, key: &str) -> Option<String> {
        str_at(&self.doc.get_map("insert-receipts"), key).ok()
    }

    /// The key receipt of one write of a keyed agent `batch`
    /// (`durable.batch.key`): `{op, args, id}` as JSON, under `K#i`.
    pub fn op_receipt(&self, key: &str) -> Option<String> {
        str_at(&self.doc.get_map("op-receipts"), key).ok()
    }

    /// Store a key receipt. The caller writes it in the same change as
    /// the effect it records, so a crash keeps both or neither
    /// (`durable.key.together`).
    pub fn set_op_receipt(&mut self, key: &str, value: &str) -> Result<()> {
        self.doc.get_map("op-receipts").insert(key, value)?;
        Ok(())
    }

    pub fn add_card_idempotent(
        &mut self,
        key: &str,
        x: f64,
        y: f64,
        w: f64,
        kind: &str,
        text: &str,
    ) -> Result<(String, bool)> {
        if let Some(id) = self.card_for_insert_key(key) {
            return Ok((id, false));
        }
        let id = blake3::hash(format!("nina:insert-once:{key}").as_bytes()).to_hex().to_string();
        self.insert_card(&id, x, y, w, kind, text)?;
        self.doc.get_map("insert-receipts").insert(key, id.as_str())?;
        Ok((id, true))
    }

    /// Insert a card under a given id, importers can keep the
    /// stored ids (`plate:<id>` layer entries name them).
    fn insert_card(
        &mut self,
        id: &str,
        x: f64,
        y: f64,
        w: f64,
        kind: &str,
        text: &str,
    ) -> Result<()> {
        let card = self.cards_map().insert_container(id, LoroMap::new())?;
        card.insert("x", x)?;
        card.insert("y", y)?;
        card.insert("ord", y)?;
        card.insert("w", w)?;
        card.insert("h", 0.0)?;
        card.insert("kind", kind)?;
        let text_obj = card.insert_container("text", LoroText::new())?;
        text_obj.insert(0, text)?;
        Ok(())
    }

    /// Splice `text` into one card's content, deleting `del` chars at `index`.
    ///
    /// `index`/`del` are UTF-16 units, every caller is JS-side, where a
    /// string position IS a UTF-16 index. `LoroText::splice` takes unicode
    /// scalar positions instead, which misaligns the splice by one per
    /// astral-plane char in the text (an OOB crash on an over-range `del`,
    /// silent corruption on a mid-text `index`).
    ///
    /// A ranged `LoroText` splice is one delete op + one insert op no matter
    /// how big the chunk, the per-char delete ops that made block deletes
    /// crawl under the old per-char ops are gone, along with the text-object swap that
    /// dodged them (which orphaned concurrent edits).
    ///
    /// A splice that replaces the whole text (`index` 0, `del` the full
    /// length) is narrowed to the part that changed. Most of the app's
    /// writers (a widget toggle, a sheet cell, a data row) rewrite the
    /// whole card. As one delete and one insert, two people doing that
    /// at the same time both kept their full text after the merge, and
    /// the card read twice over (`done\ncheck = truedone\ncheck = true`).
    /// Narrowed, edits to different parts of the card merge cleanly.
    // r[impl page.splice.narrow]
    pub fn splice_card(&mut self, id: &str, index: usize, del: usize, text: &str) -> Result<()> {
        let card = map_at(&self.cards_map(), id)?;
        let text_obj = text_at(&card, "text")?;
        if index == 0 && del > 0 && del == text_obj.len_utf16() {
            let cur = text_obj.to_string();
            let (head, tail) = common_affixes(&cur, text);
            let old_mid = &cur[head..cur.len() - tail];
            let new_mid = &text[head..text.len() - tail];
            if old_mid.is_empty() && new_mid.is_empty() {
                return Ok(());
            }
            let at = cur[..head].encode_utf16().count();
            text_obj.splice_utf16(at, old_mid.encode_utf16().count(), new_mid)?;
            return Ok(());
        }
        text_obj.splice_utf16(index, del, text)?;
        Ok(())
    }

    pub fn set_card_rect(&mut self, id: &str, x: f64, y: f64, w: f64, h: f64) -> Result<()> {
        let obj = map_at(&self.cards_map(), id)?;
        obj.insert("x", x)?;
        obj.insert("y", y)?;
        obj.insert("w", w)?;
        obj.insert("h", h)?;
        Ok(())
    }

    /// A card's place in `source()`, the `ord` key a drag never
    /// touches. Write it directly for a deliberate reorder gesture
    /// (e.g. a gutter handle); position stays where it is.
    pub fn set_card_ord(&mut self, id: &str, ord: f64) -> Result<()> {
        map_at(&self.cards_map(), id)?.insert("ord", ord)?;
        Ok(())
    }

    /// Make program order match the visual layout again: stamp every
    /// card's `ord` from its current y. The "reorder by position"
    /// gesture — the only one, now that drags don't move a card in
    /// `source()`.
    pub fn reset_card_order(&mut self) -> Result<()> {
        let cards = self.cards_map();
        let mut moves: Vec<(String, f64)> = Vec::new();
        cards.for_each(|key, v| {
            if let ValueOrContainer::Container(Container::Map(obj)) = v {
                moves.push((key.to_string(), f64_or(&obj, "y", 0.0)));
            }
        });
        for (id, y) in moves {
            map_at(&cards, &id)?.insert("ord", y)?;
        }
        Ok(())
    }

    /// Display rotation for a card, degrees about its center. The rect
    /// stays axis-aligned, hit tests undo the turn on the fly. A card
    /// carrying a `m*` matrix gets the new absolute angle composed into
    /// it, preserving any shear.
    pub fn set_card_rot(&mut self, id: &str, deg: f64) -> Result<()> {
        let obj = map_at(&self.cards_map(), id)?;
        if let Some(m) = mat_of(&obj) {
            return self.set_card_xf(id, mat_mul(mat_rot(deg - mat_angle(m)), m));
        }
        obj.insert("rot", deg)?;
        Ok(())
    }

    /// The card's display transform, `[a,b,c,d]` CSS order applied about
    /// its center, `transform: matrix(a,b,c,d,0,0)` with the default
    /// `transform-origin` reproduces it verbatim. `m*` keys win over
    /// `rot`; `rot` always mirrors the matrix's polar angle so readers
    /// that only know degrees stay honest.
    pub fn set_card_xf(&mut self, id: &str, m: [f64; 4]) -> Result<()> {
        let obj = map_at(&self.cards_map(), id)?;
        obj.insert("m11", m[0])?;
        obj.insert("m12", m[1])?;
        obj.insert("m21", m[2])?;
        obj.insert("m22", m[3])?;
        obj.insert("rot", mat_angle(m))?;
        Ok(())
    }

    pub fn set_card_kind(&mut self, id: &str, kind: &str) -> Result<()> {
        map_at(&self.cards_map(), id)?.insert("kind", kind)?;
        Ok(())
    }

    /// Panel eyeball for the layer stack, a hidden card stays in the
    /// doc (still evals, still syncs); it just doesn't paint.
    pub fn set_card_hidden(&mut self, id: &str, hidden: bool) -> Result<()> {
        map_at(&self.cards_map(), id)?.insert("hidden", hidden)?;
        Ok(())
    }

    /// How strongly the card paints, 0..1. Full strength removes the
    /// key, so an untouched card and a card set back to 1 are the same
    /// document.
    // r[impl ink.reference.fade]
    pub fn set_card_opacity(&mut self, id: &str, opacity: f64) -> Result<()> {
        let card = map_at(&self.cards_map(), id)?;
        let opacity = if opacity.is_finite() { opacity.clamp(0.0, 1.0) } else { 1.0 };
        if opacity >= 1.0 {
            if val_at(&card, "opacity").is_some() {
                card.delete("opacity")?;
            }
        } else {
            card.insert("opacity", opacity)?;
        }
        Ok(())
    }

    /// Set the card's own script (HC2). `""` removes it.
    // r[impl page.card.script]
    pub fn set_card_script(&mut self, id: &str, script: &str) -> Result<()> {
        let card = map_at(&self.cards_map(), id)?;
        if script.is_empty() {
            card.delete("script")?;
        } else {
            card.insert("script", script)?;
        }
        Ok(())
    }

    /// Set one of the card's properties; `None` removes it. Each key is
    /// its own entry in the card's `props` map, so two peers setting two
    /// keys both land.
    // r[impl page.card.props]
    pub fn set_card_prop(&mut self, id: &str, key: &str, value: Option<&str>) -> Result<()> {
        let card = map_at(&self.cards_map(), id)?;
        let props = card.get_or_create_container("props", LoroMap::new())?;
        match value {
            Some(v) => props.insert(key, v)?,
            None => props.delete(key)?,
        }
        Ok(())
    }

    /// Mark a card internal: exports leave it out and keep its space.
    /// It stays in the doc and syncs to every reader.
    // r[impl app.internal]
    pub fn set_card_internal(&mut self, id: &str, internal: bool) -> Result<()> {
        map_at(&self.cards_map(), id)?.insert("internal", internal)?;
        Ok(())
    }

    /// A raster card's source crop. `Some([cx0, cy0, cx1, cy1])`
    /// fractions of the source image, `None` to show the whole frame.
    /// The transform tool's crop write; only `image`/`plate` renderers
    /// read it.
    pub fn set_card_crop(&mut self, id: &str, crop: Option<[f64; 4]>) -> Result<()> {
        let obj = map_at(&self.cards_map(), id)?;
        match crop {
            Some([x0, y0, x1, y1]) => {
                obj.insert("cx0", x0)?;
                obj.insert("cy0", y0)?;
                obj.insert("cx1", x1)?;
                obj.insert("cy1", y1)?;
            }
            None => {
                for key in ["cx0", "cy0", "cx1", "cy1"] {
                    if val_at(&obj, key).is_some() {
                        obj.delete(key)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Delete a card. Media only this card named goes with it (same
    /// transaction, so one undo brings both back), otherwise a deleted
    /// image would still ride `export_state_only` to every new joiner.
    pub fn delete_card(&mut self, id: &str) -> Result<()> {
        let named_media = self.blob_count() > 0
            && self
                .cards()
                .iter()
                .any(|c| c.id == id && blobs::names_a_hash(&c.text));
        self.cards_map().delete(id)?;
        if named_media {
            self.prune_blobs()?;
        }
        Ok(())
    }

    /// The Mimas program: every code card's text, concatenated in program
    /// order (the `ord` key, spatial at insert, stable under drags) with
    /// a blank line between cards. This is what the compiler, the store's
    /// item extractor, and the web editor see, none of them need to know
    /// cards exist.
    pub fn source(&self) -> Result<String> {
        Ok(self
            .code_cards()
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n"))
    }

    /// UTF-16 offset where each code card starts inside [`Self::source`]'s
    /// concat — `(id, start, len)`. The app maps clicks/caret through this.
    pub fn source_map(&self) -> Vec<(String, usize, usize)> {
        let mut out = Vec::new();
        let mut at = 0;
        for card in self.code_cards() {
            // UTF-16 units, splice_source's callers hand it JS string
            // offsets, so the map measures cards the way JS measures
            // the concat view.
            let len = card.text.encode_utf16().count();
            out.push((card.id, at, len));
            at += len + 2; // the "\n\n" separator
        }
        out
    }

    /// Insert `text` at `index`, deleting `del` chars, `index`/`del` are
    /// UTF-16 offsets in the concatenated [`Self::source`] view (what a
    /// JS caller's caret position means), so existing
    /// caret/OCR/editor code keeps working over cards. Use this (not a whole
    /// string replace) so concurrent typing merges.
    pub fn splice_source(&mut self, index: usize, del: usize, text: &str) -> Result<()> {
        let map = self.source_map();
        if map.is_empty() {
            // No code cards at all, the splice becomes a new card.
            let id = self.add_card(CELL_X, CELL_Y, CELL_W, CELL_KIND_CODE, "")?;
            return self.splice_card(&id, 0, 0, text);
        }
        // Resolve `index` to (card position in `map`, local char offset).
        // An index inside a separator resolves to the following card's
        // offset 0; past the end clamps to the last card's end.
        let total = map.last().map(|(_, s, l)| s + l).unwrap_or(0);
        let index = index.min(total);
        let (mut card_i, mut local) = (map.len() - 1, map[map.len() - 1].2);
        for (i, (_, start, len)) in map.iter().enumerate() {
            if index < *start {
                card_i = i;
                local = 0;
                break;
            }
            if index <= start + len {
                card_i = i;
                local = index - start;
                break;
            }
        }
        // Distribute `del` across cards: separators are virtual concat
        // chars, so they consume `del` without touching a card. `gap` is
        // how much of `del` the gap before a card eats, for the resolved
        // card it's `start - index` when `index` sat inside that gap. The
        // gap only gates the delete; the insert lands regardless.
        let mut remaining = del;
        for j in card_i..map.len() {
            let (id, start, len) = &map[j];
            let gap = if j == card_i {
                start.saturating_sub(index)
            } else {
                2
            };
            let from = if j == card_i { local } else { 0 };
            let avail = if remaining >= gap {
                len.saturating_sub(from).min(remaining - gap)
            } else {
                0
            };
            let insert = if j == card_i { text } else { "" };
            if avail > 0 || !insert.is_empty() {
                let id = id.clone();
                self.splice_card(&id, from, avail, insert)?;
            }
            remaining = remaining.saturating_sub(gap + avail);
            if remaining == 0 {
                break;
            }
        }
        Ok(())
    }

    /// Replace the whole program in one shot (`.mim` drop): the first code
    /// card keeps its rect and gets the new text; other code cards go away.
    /// Prefer [`Self::splice_source`] for typing so concurrent edits merge.
    pub fn replace_source(&mut self, text: &str) -> Result<()> {
        let cards = self.code_cards();
        match cards.first() {
            Some(first) => {
                let len = first.text.encode_utf16().count();
                self.splice_card(&first.id, 0, len, text)?;
                for card in cards.iter().skip(1) {
                    self.delete_card(&card.id)?;
                }
            }
            None => {
                self.add_card(CELL_X, CELL_Y, CELL_W, CELL_KIND_CODE, text)?;
            }
        }
        Ok(())
    }

    /// UTF-16 length of the concatenated [`Self::source`] view.
    pub fn source_len(&self) -> Result<usize> {
        Ok(self.source_map().last().map(|(_, s, l)| s + l).unwrap_or(0))
    }

    pub fn source_line_count(&self) -> usize {
        match self.source() {
            Ok(s) if s.is_empty() => 1,
            Ok(s) => s.chars().filter(|&c| c == '\n').count() + 1,
            Err(_) => 0,
        }
    }

    pub fn source_is_blank(&self) -> bool {
        self.source().map(|s| s.trim().is_empty()).unwrap_or(true)
    }

    pub fn checks(&self) -> Result<Vec<Check>> {
        Ok(self.checks_for(None))
    }

    pub fn checks_for(&self, only_name: Option<&str>) -> Vec<Check> {
        self.source()
            .ok()
            .map(|src| checks::for_name(&src, only_name))
            .unwrap_or_default()
    }

    pub fn check_count(&self) -> usize {
        self.source().ok().map(|s| checks::count(&s)).unwrap_or(0)
    }

    pub fn has_checks(&self) -> bool {
        self.check_count() > 0
    }

    pub fn counts_overlay(&self) -> String {
        format!(
            "name      {}\nchecks    {}\nitems     {}\nstrokes   {}\nlayers    {}\nlines     {}\nblank     {}\nink       {}",
            self.title(),
            self.check_count(),
            self.item_count(),
            self.stroke_count(),
            self.layer_count(),
            self.source_line_count(),
            self.source_is_blank(),
            self.has_ink()
        )
    }

    pub fn checks_overlay(&self) -> String {
        self.checks_overlay_for(None)
    }

    pub fn checks_overlay_for(&self, only_name: Option<&str>) -> String {
        match self.source() {
            Ok(src) => checks::list_overlay(&src, only_name),
            Err(e) => format!("checks: {e}"),
        }
    }

    pub fn start_stroke(&mut self, pen: Pen, ink: &Ink) -> Result<StrokeHandle> {
        self.start_stroke_on(pen.layer_id(), ink)
    }

    /// Append a stroke on any page layer: `"comment"` / `"code"` or a media id.
    pub fn start_stroke_on(&mut self, layer: &str, ink: &Ink) -> Result<StrokeHandle> {
        let id = uuid::Uuid::new_v4().to_string();
        let stroke = self.strokes_list().push_container(LoroMap::new())?;
        stroke.insert("id", id.as_str())?;
        stroke.insert("layer", layer)?;
        let [r, g, b, a] = ink.color;
        stroke.insert("cr", r as f64)?;
        stroke.insert("cg", g as f64)?;
        stroke.insert("cb", b as f64)?;
        stroke.insert("ca", a as f64)?;
        stroke.insert("brush", ink.brush.as_str())?;
        stroke.insert("size", ink.size as f64)?;
        stroke.insert("erase", ink.erase)?;
        let points = stroke.insert_container("points", LoroList::new())?;
        Ok(StrokeHandle { id, points })
    }

    pub fn push_point(&mut self, handle: &StrokeHandle, point: Point) -> Result<()> {
        let obj = handle.points.push_container(LoroMap::new())?;
        write_point(&obj, &point)
    }

    /// Begin a fill or a gradient on `layer`: a strokes-list entry like
    /// [`Self::start_stroke_on`]'s, marked with the paint kind. Push its
    /// points through the same handle (one for a fill, two for a
    /// gradient), so it rides the one stroke path.
    pub fn start_paint_on(&mut self, layer: &str, ink: &Ink, kind: &PaintKind) -> Result<StrokeHandle> {
        let handle = self.start_stroke_on(layer, ink)?;
        let list = self.strokes_list();
        let entry = list_map_at(&list, list.len() - 1)?;
        write_paint_kind(&entry, kind)?;
        Ok(handle)
    }

    /// Change a stored fill's tolerance (the colour drop's slide while
    /// the pen still holds). False when no fill has that id.
    pub fn set_fill_tolerance(&mut self, id: &str, tolerance: u8) -> Result<bool> {
        let strokes = self.strokes_list();
        for i in (0..strokes.len()).rev() {
            let stroke = list_map_at(&strokes, i)?;
            if str_or(&stroke, "id", "") == id && str_or(&stroke, "op", "") == "fill" {
                stroke.insert("tol", tolerance as i64)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Replace an in-flight stroke's points (QuickShape's snap and the
    /// scale and turn that follow it while the pen holds).
    pub fn set_points(&mut self, handle: &StrokeHandle, points: &[Point]) -> Result<()> {
        rewrite_points(&handle.points, points)
    }

    /// The ink a stroke replay paints. Entries that fail to decode
    /// (a foreign write's bad map, a malformed point) drop rather than
    /// fail the whole list — the loss is what [`Self::admit`] reports.
    pub fn strokes(&self) -> Result<Vec<Stroke>> {
        Ok(self.admit_strokes().0)
    }

    /// `strokes` split into kept entries and what did not admit.
    fn admit_strokes(&self) -> (Vec<Stroke>, Vec<DropNote>) {
        let strokes = self.strokes_list();
        let n = strokes.len();
        let mut out = Vec::with_capacity(n);
        let mut dropped = Vec::new();
        for i in 0..n {
            let key = i.to_string();
            let stroke = match list_map_at(&strokes, i) {
                Ok(m) => m,
                Err(e) => {
                    dropped.push(DropNote { list: "strokes", key, reason: e.to_string() });
                    continue;
                }
            };
            match read_stroke(&stroke) {
                Ok(s) => out.push(s),
                Err(e) => dropped.push(DropNote { list: "strokes", key, reason: e.to_string() }),
            }
        }
        (out, dropped)
    }

    pub fn stroke_count(&self) -> usize {
        self.strokes_list().len()
    }

    /// `(stroke id, authoring peer)` for every stroke: the peer that
    /// minted a stroke's entry is its author (docs/crdt-trust.md), so a
    /// `strokes` read names who drew and `delete_strokes` can gate on it.
    // r[impl ink.delete-authz]
    pub fn stroke_authors(&self) -> Vec<(String, u64)> {
        let strokes = self.strokes_list();
        let mut out = Vec::with_capacity(strokes.len());
        for i in 0..strokes.len() {
            let Ok(entry) = list_map_at(&strokes, i) else {
                continue;
            };
            let ContainerID::Normal { peer, .. } = entry.id() else {
                continue;
            };
            out.push((str_or(&entry, "id", ""), peer));
        }
        out
    }

    /// Remove a stroke by id, the cancel path for an in-flight stroke
    /// (`start_stroke_on` inserts eagerly, so cancelling deletes the entry).
    pub fn delete_stroke(&mut self, id: &str) -> Result<bool> {
        let strokes = self.strokes_list();
        for i in 0..strokes.len() {
            let stroke = list_map_at(&strokes, i)?;
            if str_or(&stroke, "id", "") == id {
                strokes.delete(i, 1)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Set the brush settings and clone source of stroke `id`, the write a
    /// stroke's start makes when the pen carries more than the brush's
    /// defaults. False when no stroke has that id.
    pub fn set_stroke_style(&mut self, id: &str, style: &BrushStyle) -> Result<bool> {
        let Some(stroke) = self.stroke_entry(id)? else { return Ok(false) };
        write_style(&stroke, style)?;
        Ok(true)
    }

    /// Give stroke `id` a new ink and style and keep its points: the
    /// stroke edit, which redraws the last stroke with the pen as it is now.
    /// False when no stroke has that id.
    // r[impl ink.stroke-edit]
    pub fn restyle_stroke(&mut self, id: &str, ink: &Ink, style: &BrushStyle) -> Result<bool> {
        let Some(stroke) = self.stroke_entry(id)? else { return Ok(false) };
        let [r, g, b, a] = ink.color;
        stroke.insert("cr", r as f64)?;
        stroke.insert("cg", g as f64)?;
        stroke.insert("cb", b as f64)?;
        stroke.insert("ca", a as f64)?;
        stroke.insert("brush", ink.brush.as_str())?;
        stroke.insert("size", ink.size as f64)?;
        stroke.insert("erase", ink.erase)?;
        write_style(&stroke, style)?;
        Ok(true)
    }


    fn stroke_entry(&self, id: &str) -> Result<Option<LoroMap>> {
        let strokes = self.strokes_list();
        for i in (0..strokes.len()).rev() {
            let stroke = list_map_at(&strokes, i)?;
            if str_or(&stroke, "id", "") == id {
                return Ok(Some(stroke));
            }
        }
        Ok(None)
    }

    pub fn has_ink(&self) -> bool {
        self.stroke_count() > 0
    }

    pub fn layer_ids(&self) -> Result<Vec<String>> {
        Ok(self.layers_map().keys().map(|k| k.to_string()).collect())
    }

    /// The z-stack of reorderable members, panel order, topmost first.
    /// Entries are ink layer ids plus host-side pseudo-ids like
    /// `plate:<card>`; the page stores them opaquely. A member absent
    /// from the list sorts above it; entries naming nothing are dropped
    /// on the next `set_layer_order`. Legacy pages have no list, fall
    /// back to the (arbitrary) map order.
    pub fn layer_order(&self) -> Vec<String> {
        let order = self.layer_order_list();
        if order.len() == 0 {
            return self.layers_map().keys().map(|k| k.to_string()).collect();
        }
        // Concurrent `set_layer_order`s merge as both peers' pushes (a
        // list CRDT has no "replace"), keep each member's first slot.
        let mut out: Vec<String> = Vec::with_capacity(order.len());
        order.for_each(|v| {
            if let ValueOrContainer::Value(LoroValue::String(s)) = v {
                if !out.iter().any(|o| o.as_str() == s.as_str()) {
                    out.push(s.to_string());
                }
            }
        });
        out
    }

    /// Replace the stack wholesale, the panel computes the new row
    /// order and hands it down rather than nudging one member at a time.
    pub fn set_layer_order(&mut self, ids: &[String]) -> Result<()> {
        let list = self.layer_order_list();
        let n = list.len();
        if n > 0 {
            list.delete(0, n)?;
        }
        for id in ids {
            list.push(id.as_str())?;
        }
        Ok(())
    }

    pub fn layer_count(&self) -> usize {
        self.layers_map().len()
    }

    /// Display offset for a role layer. Strokes stay in layer-local coords;
    /// replay adds this. A move is one map write, not rewriting points.
    pub fn layer_offset(&self, id: &str) -> (f64, f64) {
        match map_at(&self.layers_map(), id) {
            Ok(layer) => (f64_or(&layer, "ox", 0.0), f64_or(&layer, "oy", 0.0)),
            Err(_) => (0.0, 0.0),
        }
    }

    /// Origin added back on replay. Role layers use `ox`/`oy`; extra layers
    /// use the media clip's `x`/`y` so ink rides with the paste, not a blob.
    pub fn stroke_offset(&self, id: &str) -> (f64, f64) {
        if map_at(&self.layers_map(), id).is_ok() {
            return self.layer_offset(id);
        }
        match map_at(&self.media_map(), id) {
            Ok(obj) => (f64_or(&obj, "x", 0.0), f64_or(&obj, "y", 0.0)),
            Err(_) => (0.0, 0.0),
        }
    }

    pub fn nudge_layer(&mut self, id: &str, dx: f64, dy: f64) -> Result<()> {
        let layer = map_at(&self.layers_map(), id)
            .map_err(|_| PageError::Message(format!("no layer {id}")))?;
        let (ox, oy) = self.layer_offset(id);
        layer.insert("ox", ox + dx)?;
        layer.insert("oy", oy + dy)?;
        Ok(())
    }

    /// Display rotation for a role layer, degrees. Like `ox`/`oy` it
    /// folds into the page-space mapping at replay. `M(local) + off`,
    /// so stored stroke points stay layer-local. On a skewed layer (an
    /// `m*` block) this is the matrix's polar angle, not raw `rot`.
    pub fn layer_rot(&self, id: &str) -> f64 {
        match map_at(&self.layers_map(), id) {
            Ok(layer) => match mat_of(&layer) {
                Some(m) => mat_angle(m),
                None => f64_or(&layer, "rot", 0.0),
            },
            Err(_) => 0.0,
        }
    }

    /// The stored `m*` block if the layer has one, the raw option, for
    /// surfaces that distinguish "skewed" from "rotated".
    pub fn layer_m(&self, id: &str) -> Option<[f64; 4]> {
        map_at(&self.layers_map(), id).ok().and_then(|l| mat_of(&l))
    }

    /// The layer's full linear transform, `[a,b,c,d]` CSS order. The
    /// `m11..m22` keys win when present (a skewed layer); otherwise the
    /// `rot` scalar alone. `page = M·local + off`.
    pub fn layer_xf(&self, id: &str) -> [f64; 4] {
        match map_at(&self.layers_map(), id) {
            Ok(layer) => match mat_of(&layer) {
                Some(m) => m,
                None => mat_rot(f64_or(&layer, "rot", 0.0)),
            },
            Err(_) => [1.0, 0.0, 0.0, 1.0],
        }
    }

    /// Compose the page-space transform `Δ` onto a layer about the pivot
    /// `(cx, cy)`: `M' = Δ·M`, `off' = C + Δ(off − C)`, every stored
    /// point keeps `page' = Δ(page − C) + C`. Rotation, shear and any
    /// future affine gesture are all one write through here; `rot`
    /// keeps mirroring the polar angle for readers that only know it.
    pub fn xf_layer(&mut self, id: &str, dm: [f64; 4], cx: f64, cy: f64) -> Result<()> {
        let layer = map_at(&self.layers_map(), id)
            .map_err(|_| PageError::Message(format!("no layer {id}")))?;
        let m2 = mat_mul(dm, self.layer_xf(id));
        let (ox, oy) = self.layer_offset(id);
        let (dx, dy) = (ox - cx, oy - cy);
        layer.insert("m11", m2[0])?;
        layer.insert("m12", m2[1])?;
        layer.insert("m21", m2[2])?;
        layer.insert("m22", m2[3])?;
        layer.insert("rot", mat_angle(m2))?;
        layer.insert("ox", dm[0] * dx + dm[2] * dy + cx)?;
        layer.insert("oy", dm[1] * dx + dm[3] * dy + cy)?;
        Ok(())
    }

    /// Rotate a role layer `deg` degrees about the page-space pivot
    /// `(cx, cy)`. The turn is one map write like `nudge_layer`:
    /// `page = R_{θ+Δ}(local) + off'` with `off' = R_Δ(off − C) + C`
    /// keeps `R_Δ(page − C) + C` true for every stored point. A layer
    /// already carrying a skew matrix composes through `xf_layer`.
    pub fn rotate_layer(&mut self, id: &str, deg: f64, cx: f64, cy: f64) -> Result<()> {
        if let Ok(layer) = map_at(&self.layers_map(), id) {
            if mat_of(&layer).is_some() {
                return self.xf_layer(id, mat_rot(deg), cx, cy);
            }
            let (ox, oy) = self.layer_offset(id);
            let th = deg.to_radians();
            let (c, s) = (th.cos(), th.sin());
            let (dx, dy) = (ox - cx, oy - cy);
            layer.insert("rot", self.layer_rot(id) + deg)?;
            layer.insert("ox", c * dx - s * dy + cx)?;
            layer.insert("oy", s * dx + c * dy + cy)?;
            return Ok(());
        }
        Err(PageError::Message(format!("no layer {id}")))
    }

    /// Shear a role layer `sx`/`sy` degrees about the page-space pivot
    /// `(cx, cy)`, `x'` shifts by `tan(sx)·(y − cy)`, `y'` by
    /// `tan(sy)·(x − cx)`.
    pub fn skew_layer(
        &mut self,
        id: &str,
        sx_deg: f64,
        sy_deg: f64,
        cx: f64,
        cy: f64,
    ) -> Result<()> {
        self.xf_layer(
            id,
            [
                1.0,
                sy_deg.to_radians().tan(),
                sx_deg.to_radians().tan(),
                1.0,
            ],
            cx,
            cy,
        )
    }

    pub fn layer_visible(&self, id: &str) -> bool {
        match map_at(&self.layers_map(), id) {
            Ok(layer) => bool_or(&layer, "visible", true),
            Err(_) => true,
        }
    }

    pub fn set_layer_visible(&mut self, id: &str, visible: bool) -> Result<()> {
        map_at(&self.layers_map(), id)?.insert("visible", visible)?;
        Ok(())
    }

    /// An internal ink layer: exports leave its strokes out. Absent
    /// is `false`.
    pub fn layer_internal(&self, id: &str) -> bool {
        match map_at(&self.layers_map(), id) {
            Ok(layer) => bool_or(&layer, "internal", false),
            Err(_) => false,
        }
    }

    pub fn set_layer_internal(&mut self, id: &str, internal: bool) -> Result<()> {
        map_at(&self.layers_map(), id)?.insert("internal", internal)?;
        Ok(())
    }

    // ----- layer compositing: blend, opacity, mask, filter layers -----
    // r[impl ink.layer.blend] r[impl ink.layer.mask] r[impl ink.layer.filter]

    /// How the layer mixes with what is under it, a darkly blend-mode
    /// id (`normal`, `multiply`, …). Absent is `normal`.
    pub fn layer_blend(&self, id: &str) -> String {
        match map_at(&self.layers_map(), id) {
            Ok(layer) => str_or(&layer, "blend", "normal"),
            Err(_) => "normal".into(),
        }
    }

    pub fn set_layer_blend(&mut self, id: &str, mode: &str) -> Result<()> {
        map_at(&self.layers_map(), id)?.insert("blend", mode)?;
        Ok(())
    }

    /// The layer's opacity, 0..1. Absent is 1.
    pub fn layer_opacity(&self, id: &str) -> f64 {
        match map_at(&self.layers_map(), id) {
            Ok(layer) => f64_or(&layer, "opacity", 1.0).clamp(0.0, 1.0),
            Err(_) => 1.0,
        }
    }

    pub fn set_layer_opacity(&mut self, id: &str, opacity: f64) -> Result<()> {
        map_at(&self.layers_map(), id)?.insert("opacity", opacity.clamp(0.0, 1.0))?;
        Ok(())
    }

    /// The stroke-list layer key a layer's mask strokes carry. Mask
    /// strokes sit in the one strokes list beside ink, layer-local to
    /// the host, so every filter on `layer == id` leaves them out.
    pub fn mask_key(id: &str) -> String {
        format!("mask:{id}")
    }

    /// The layer's mask: `Some(true)` on, `Some(false)` kept but off,
    /// `None` no mask.
    pub fn layer_mask_on(&self, id: &str) -> Option<bool> {
        let layer = map_at(&self.layers_map(), id).ok()?;
        match str_or(&layer, "mask_mode", "").as_str() {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        }
    }

    /// Give the layer a mask (`Some`), turn it on or off, or remove it
    /// (`None`, which also deletes the mask's strokes).
    pub fn set_layer_mask_on(&mut self, id: &str, on: Option<bool>) -> Result<()> {
        let layer = map_at(&self.layers_map(), id)?;
        match on {
            Some(on) => {
                layer.insert("mask_mode", if on { "on" } else { "off" })?;
            }
            None => {
                layer.delete("mask_mode")?;
                self.delete_layer_strokes(&Self::mask_key(id))?;
            }
        }
        Ok(())
    }

    /// Bake the mask into the layer and drop it. Ink has no pixels to
    /// cut, so each dark mask stroke becomes an eraser stroke on the
    /// layer, moved to the end of the list so it erases all the ink
    /// before it. Light (reveal) strokes have no eraser form and drop.
    /// Returns the number of eraser strokes written.
    pub fn apply_layer_mask(&mut self, id: &str) -> Result<usize> {
        let key = Self::mask_key(id);
        let mask: Vec<Stroke> = self.strokes()?.into_iter().filter(|s| s.layer == key).collect();
        self.delete_layer_strokes(&key)?;
        let mut n = 0;
        for s in mask {
            let [r, g, b, a] = s.color;
            let dark = 1.0 - (0.2126 * r + 0.7152 * g + 0.0722 * b);
            if s.erase || dark < 0.5 {
                continue;
            }
            let ink = Ink { color: [0.0, 0.0, 0.0, a * dark], brush: s.brush.clone(), size: s.size, erase: true };
            let h = self.start_stroke_on(id, &ink)?;
            for p in s.points {
                self.push_point(&h, p)?;
            }
            n += 1;
        }
        if let Ok(layer) = map_at(&self.layers_map(), id) {
            layer.delete("mask_mode")?;
        }
        Ok(n)
    }

    /// Delete every stroke whose layer key is `key`.
    fn delete_layer_strokes(&mut self, key: &str) -> Result<usize> {
        let strokes = self.strokes_list();
        let mut n = 0;
        for i in (0..strokes.len()).rev() {
            let stroke = list_map_at(&strokes, i)?;
            if str_or(&stroke, "layer", "") == key {
                strokes.delete(i, 1)?;
                n += 1;
            }
        }
        Ok(n)
    }

    /// Register a filter layer: a darkly effect (`pipeline`, a filter
    /// `type_id` such as `lens_blur`) over everything under it in the
    /// stack, `params` a JSON object of its parameters by name. It has
    /// no strokes of its own.
    pub fn add_filter_layer(&mut self, id: &str, name: &str, pipeline: &str, params: &str) -> Result<()> {
        self.add_ink_layer(id, name)?;
        let layer = map_at(&self.layers_map(), id)?;
        layer.insert("kind", "filter")?;
        layer.insert("filter", pipeline)?;
        layer.insert("params", params)?;
        Ok(())
    }

    /// `raster` for ink layers, `filter` for filter layers.
    pub fn layer_kind(&self, id: &str) -> String {
        match map_at(&self.layers_map(), id) {
            Ok(layer) => str_or(&layer, "kind", "raster"),
            Err(_) => "raster".into(),
        }
    }

    /// A filter layer's `(pipeline, params JSON)`.
    pub fn layer_filter(&self, id: &str) -> Option<(String, String)> {
        let layer = map_at(&self.layers_map(), id).ok()?;
        if str_or(&layer, "kind", "") != "filter" {
            return None;
        }
        Some((str_or(&layer, "filter", ""), str_or(&layer, "params", "{}")))
    }

    pub fn set_filter_params(&mut self, id: &str, params: &str) -> Result<()> {
        let layer = map_at(&self.layers_map(), id)?;
        if str_or(&layer, "kind", "") != "filter" {
            return Err(PageError::Message(format!("{id} is not a filter layer")));
        }
        layer.insert("params", params)?;
        Ok(())
    }

    /// Remove a layer and its strokes, mask strokes too, and its
    /// `layer_order` entry.
    pub fn remove_layer(&mut self, id: &str) -> Result<()> {
        self.delete_layer_strokes(id)?;
        self.delete_layer_strokes(&Self::mask_key(id))?;
        self.layers_map().delete(id)?;
        let order: Vec<String> = self.layer_order().into_iter().filter(|o| o != id).collect();
        if self.layer_order_list().len() > 0 {
            self.set_layer_order(&order)?;
        }
        Ok(())
    }

    // ----- stroke selections (the stroke lasso) -----
    // r[impl ink.lasso]

    /// Map the strokes `ids` through the layer-local affine `m`
    /// (`[a,b,c,d,e,f]`, CSS order: `x' = a·x + c·y + e`). Brush sizes
    /// scale by the affine's area scale. Returns how many moved.
    pub fn xf_strokes(&mut self, ids: &[String], m: [f64; 6]) -> Result<usize> {
        let k = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
        let strokes = self.strokes_list();
        let mut n = 0;
        for i in 0..strokes.len() {
            let stroke = list_map_at(&strokes, i)?;
            if !ids.iter().any(|id| *id == str_or(&stroke, "id", "")) {
                continue;
            }
            n += 1;
            if (k - 1.0).abs() > 1e-9 {
                stroke.insert("size", f64_or(&stroke, "size", 0.12) * k)?;
            }
            // a panel clip moves with its stroke
            map_panel(&stroke, |x, y| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]))?;
            let points = list_at(&stroke, "points")?;
            for j in 0..points.len() {
                let p = list_map_at(&points, j)?;
                let (x, y) = (f64_or(&p, "x", 0.0), f64_or(&p, "y", 0.0));
                p.insert("x", m[0] * x + m[2] * y + m[4])?;
                p.insert("y", m[1] * x + m[3] * y + m[5])?;
            }
        }
        Ok(n)
    }

    /// Copy the strokes `ids` to the end of the list under fresh ids,
    /// every field kept (brush settings, a fill's op), then map the
    /// copies through `m` like [`Self::xf_strokes`]. Returns the new ids.
    pub fn duplicate_strokes(&mut self, ids: &[String], m: [f64; 6]) -> Result<Vec<String>> {
        let strokes = self.strokes_list();
        let n = strokes.len();
        let mut out = Vec::new();
        for i in 0..n {
            let src = list_map_at(&strokes, i)?;
            if !ids.iter().any(|id| *id == str_or(&src, "id", "")) {
                continue;
            }
            let dst = strokes.push_container(LoroMap::new())?;
            copy_map(&src, &dst)?;
            let id = uuid::Uuid::new_v4().to_string();
            dst.insert("id", id.as_str())?;
            out.push(id);
        }
        self.xf_strokes(&out, m)?;
        Ok(out)
    }

    /// Give the strokes `ids` one colour, dropping any per-point colour.
    pub fn recolor_strokes(&mut self, ids: &[String], color: [f32; 4]) -> Result<usize> {
        let strokes = self.strokes_list();
        let mut n = 0;
        for i in 0..strokes.len() {
            let stroke = list_map_at(&strokes, i)?;
            if !ids.iter().any(|id| *id == str_or(&stroke, "id", "")) {
                continue;
            }
            n += 1;
            let [r, g, b, a] = color;
            stroke.insert("cr", r as f64)?;
            stroke.insert("cg", g as f64)?;
            stroke.insert("cb", b as f64)?;
            stroke.insert("ca", a as f64)?;
            let points = list_at(&stroke, "points")?;
            for j in 0..points.len() {
                let p = list_map_at(&points, j)?;
                if p.get("cr").is_some() {
                    for key in ["cr", "cg", "cb", "ca"] {
                        p.delete(key)?;
                    }
                }
            }
        }
        Ok(n)
    }

    // ----- caps: the capability ledger (one map per grant) -----
    // r[impl caps.ledger]

    /// Every grant in mint order. Malformed records are skipped, the
    /// list is page content a peer could hand-edit.
    pub fn caps(&self) -> Vec<caps::Cap> {
        let mut out = Vec::new();
        self.caps_list().for_each(|v| {
            let ValueOrContainer::Container(Container::Map(m)) = v else {
                return;
            };
            if let Some(c) = caps::cap_from_map(&m) {
                out.push(c);
            }
        });
        out
    }

    /// Append an `open` grant, returns its minted id (`cN`,
    /// page-local).
    pub fn caps_add(&mut self, right: &str, target: &str, holder: &str) -> Result<String> {
        let id = caps::next_id(&self.caps());
        let m = self.caps_list().push_container(LoroMap::new())?;
        m.insert("id", id.as_str())?;
        m.insert("right", right)?;
        m.insert("target", target)?;
        m.insert("holder", holder)?;
        m.insert("state", caps::CapState::Open.as_str())?;
        m.insert("rev", 1i64)?;
        Ok(id)
    }

    /// Insert a grant record verbatim, the replay path for copying an
    /// existing (possibly signed) ledger into a fresh doc. `iss`/`sig`
    /// copy as-is; a record verifies only while the doc's `meta.owner`
    /// matches its issuer.
    pub fn caps_put(&mut self, cap: &caps::Cap) -> Result<()> {
        let m = self.caps_list().push_container(LoroMap::new())?;
        m.insert("id", cap.id.as_str())?;
        m.insert("right", cap.right.as_str())?;
        m.insert("target", cap.target.as_str())?;
        m.insert("holder", cap.holder.as_str())?;
        m.insert("state", cap.state.as_str())?;
        if let Some(u) = cap.until {
            m.insert("until", u)?;
        }
        if let Some(u) = cap.uses {
            m.insert("uses", u)?;
        }
        if let Some(b) = cap.burned {
            m.insert("burned", b)?;
        }
        if let Some(r) = cap.rev {
            m.insert("rev", r)?;
        }
        if let Some(iss) = &cap.iss {
            m.insert("iss", iss.as_str())?;
        }
        if let Some(sig) = &cap.sig {
            m.insert("sig", sig.as_str())?;
        }
        Ok(())
    }

    /// Flip a grant's state — `false` when `id` isn't in the ledger.
    pub fn caps_set_state(&mut self, id: &str, state: caps::CapState) -> Result<bool> {
        let list = self.caps_list();
        for i in 0..list.len() {
            let Some(ValueOrContainer::Container(Container::Map(m))) = list.get(i) else {
                continue;
            };
            if caps::field(&m, "id").as_deref() != Some(id) {
                continue;
            }
            m.insert("state", state.as_str())?;
            bump_rev(&m)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Set/clear a grant's `uses` punch-card budget. `None` makes it
    /// a standing grant. `false` when `id` isn't in the ledger.
    /// `uses` is a signed field: on a stamped record this write breaks
    /// the signature, restamp ([`Self::caps_stamp`]) before the grant
    /// can satisfy again.
    pub fn caps_set_uses(&mut self, id: &str, uses: Option<i64>) -> Result<bool> {
        let list = self.caps_list();
        for i in 0..list.len() {
            let Some(ValueOrContainer::Container(Container::Map(m))) = list.get(i) else {
                continue;
            };
            if caps::field(&m, "id").as_deref() != Some(id) {
                continue;
            }
            match uses {
                Some(n) => m.insert("uses", n)?,
                None => m.delete("uses")?,
            }
            bump_rev(&m)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Exercise a punch-card grant once: bump `burned`, and at zero
    /// remaining mark it `consumed`, `false` when `id` isn't in the
    /// ledger or carries no `uses`. `burned` is signed (`lit/cap/2`):
    /// the spend bumps `rev`, and the authority — the owner's serving
    /// doc — restamps, so a replica can't refill a card.
    /// Only the authority calls this (the serving doc on each admitted
    /// delegated write): ledger records don't propagate upstream from a
    /// replica, so consumption must be a write on the owner's doc or
    /// the count never comes back.
    pub fn caps_consume(&mut self, id: &str) -> Result<bool> {
        let list = self.caps_list();
        for i in 0..list.len() {
            let Some(ValueOrContainer::Container(Container::Map(m))) = list.get(i) else {
                continue;
            };
            if caps::field(&m, "id").as_deref() != Some(id) {
                continue;
            }
            let Some(c) = caps::cap_from_map(&m) else {
                return Ok(false);
            };
            // Only a live grant exercises, spending a `consumed` or
            // `revoked` record, or an already-empty card, isn't a use.
            if c.state != caps::CapState::Open {
                return Ok(false);
            }
            let Some(left) = caps::uses_left(&c) else {
                return Ok(false);
            };
            if left <= 0 {
                return Ok(false);
            }
            m.insert("burned", c.burned.unwrap_or(0) + 1)?;
            if left - 1 <= 0 {
                m.insert("state", caps::CapState::Consumed.as_str())?;
            }
            bump_rev(&m)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Set/clear a grant's `until` lease (unix ms). `None` removes the
    /// deadline. `false` when `id` isn't in the ledger.
    /// `until` is a signed field: on a stamped record this write breaks
    /// the signature, restamp ([`Self::caps_stamp`]) before the grant
    /// can satisfy again.
    pub fn caps_set_until(&mut self, id: &str, until: Option<i64>) -> Result<bool> {
        let list = self.caps_list();
        for i in 0..list.len() {
            let Some(ValueOrContainer::Container(Container::Map(m))) = list.get(i) else {
                continue;
            };
            if caps::field(&m, "id").as_deref() != Some(id) {
                continue;
            }
            match until {
                Some(ms) => m.insert("until", ms)?,
                None => m.delete("until")?,
            }
            bump_rev(&m)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// A `// vm` greeting's clip changed, withdraw the previous
    /// recording's open deposit (the invite was for *that* clip), then
    /// mint the new one. Returns the fresh cap's id.
    pub fn caps_mint_deposit(&mut self, data: &str, prev_data: Option<&str>) -> Result<String> {
        if let Some(prev_t) = prev_data.map(caps::vm_target) {
            for c in self.caps() {
                if c.right == "deposit" && c.state == caps::CapState::Open && c.target == prev_t {
                    self.caps_set_state(&c.id, caps::CapState::Revoked)?;
                }
            }
        }
        self.caps_add("deposit", &caps::vm_target(data), "any")
    }

    /// The outstanding deposit cap for a greeting clip, if the ledger
    /// holds one, the reply affordance's gate.
    pub fn caps_deposit_for(&self, payload_data: &str) -> Option<caps::Cap> {
        caps::deposit_for(&self.caps(), self.caps_owner().as_deref(), payload_data).cloned()
    }

    /// May `peer` read this doc? The ledger's `publish self` rule,
    /// the gate a room applies before serving this page to a link.
    /// `now` (unix ms) decides whether a leased grant still stands.
    pub fn caps_publish_allows(&self, peer: &str, key: Option<&str>, now: i64) -> bool {
        caps::publish_allows(&self.caps(), self.caps_owner().as_deref(), peer, key, now)
    }

    pub fn caps_publish_any_open(&self, now: i64) -> bool {
        caps::publish_any_open(&self.caps(), self.caps_owner().as_deref(), now)
    }

    /// The open, unlapsed `right`/`target` grant `peer` may exercise,
    /// if any. `now` is unix ms.
    pub fn caps_permits(
        &self,
        right: &str,
        target: &str,
        peer: &str,
        key: Option<&str>,
        now: i64,
    ) -> Option<caps::Cap> {
        caps::permits(
            &self.caps(),
            self.caps_owner().as_deref(),
            right,
            target,
            peer,
            key,
            now,
        )
        .cloned()
    }

    // ----- signed ledger (see the `caps` module docs) -----

    /// The ledger's pinned issuer, `meta.owner`, set by the first
    /// [`Self::caps_stamp`]. `None` means no stamp has landed yet: the
    /// ledger is signed-by-construction, so its unsigned records
    /// satisfy nothing until their owner stamps them.
    pub fn caps_owner(&self) -> Option<String> {
        str_at(&self.meta(), "owner").ok().filter(|s| !s.is_empty())
    }

    /// The canonical bytes `iss` signs to attest grant `id`, see
    /// [`caps::payload`]. Errors when `id` isn't in the ledger.
    pub fn caps_sign_payload(&self, id: &str, iss: &str) -> Result<Vec<u8>> {
        let c = self
            .caps()
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| PageError::Message(format!("no cap {id}")))?;
        Ok(caps::payload(&c, iss))
    }

    /// Attest a grant: `sig` must be `iss`'s ed25519 signature (base64)
    /// over [`Self::caps_sign_payload`], and `iss` must equal the
    /// ledger's owner once one is pinned, the first stamp writes
    /// `meta.owner` (unsigned records never satisfy, so a record waits
    /// on its stamp to hold; sweep with [`Self::caps_unsigned`]).
    /// `false` when `id` is unknown or the signature doesn't verify.
    pub fn caps_stamp(&mut self, id: &str, iss: &str, sig: &str) -> Result<bool> {
        if let Some(owner) = self.caps_owner() {
            if owner != iss {
                return Err(PageError::Message(format!(
                    "cap issuer {iss} isn't the ledger's owner"
                )));
            }
        }
        let payload = self.caps_sign_payload(id, iss)?;
        if !caps::verify_signature(iss, &payload, sig) {
            return Ok(false);
        }
        let list = self.caps_list();
        for i in 0..list.len() {
            let Some(ValueOrContainer::Container(Container::Map(m))) = list.get(i) else {
                continue;
            };
            if caps::field(&m, "id").as_deref() != Some(id) {
                continue;
            }
            m.insert("iss", iss)?;
            m.insert("sig", sig)?;
            if self.caps_owner().is_none() {
                self.meta().insert("owner", iss)?;
            }
            return Ok(true);
        }
        Ok(false)
    }

    /// Ids of records carrying no `iss`/`sig`, what a restamp sweep
    /// covers. (Half-signed records aren't unsigned; they're forged,
    /// see [`Self::caps_forged`].)
    pub fn caps_unsigned(&self) -> Vec<String> {
        self.caps()
            .iter()
            .filter(|c| c.iss.is_none() && c.sig.is_none())
            .map(|c| c.id.clone())
            .collect()
    }

    /// Ids of records that fail signature verification under the
    /// ledger's owner, tampered, mis-issued, half-signed, or
    /// unsigned on a stamped ledger. They never satisfy a gate; this
    /// list exists so callers can *log* the forgery rather than
    /// swallow it silently.
    pub fn caps_forged(&self) -> Vec<String> {
        let owner = self.caps_owner();
        caps::forged(&self.caps(), owner.as_deref())
            .into_iter()
            .map(|c| c.id.clone())
            .collect()
    }

    /// Register a role-less ink layer (`role: "layer"`, not a `Pen`
    /// semantic target). Errors if `id` is already taken.
    pub fn add_ink_layer(&mut self, id: &str, name: &str) -> Result<()> {
        let layers = self.layers_map();
        if layers.get(id).is_some() {
            return Err(PageError::Message(format!("layer {id} exists")));
        }
        let layer = layers.insert_container(id, LoroMap::new())?;
        layer.insert("id", id)?;
        layer.insert("name", name)?;
        layer.insert("role", "layer")?;
        layer.insert("kind", "raster")?;
        layer.insert("ox", 0.0)?;
        layer.insert("oy", 0.0)?;
        layer.insert("visible", true)?;
        Ok(())
    }

    pub fn layer_mask(&self, id: &str) -> RasterTile {
        match map_at(&self.layers_map(), id) {
            Ok(layer) => read_tile(&layer, "mask"),
            Err(_) => RasterTile::default(),
        }
    }

    pub fn set_layer_mask(&mut self, id: &str, tile: &RasterTile) -> Result<()> {
        write_tile(&map_at(&self.layers_map(), id)?, "mask", tile)
    }

    pub fn upsert_media(&mut self, clip: &Media) -> Result<()> {
        let obj = self.media_map().ensure_mergeable_map(&clip.id)?;
        obj.insert("id", clip.id.as_str())?;
        obj.insert("name", clip.name.as_str())?;
        obj.insert("hash", clip.hash.as_str())?;
        obj.insert("x", clip.x)?;
        obj.insert("y", clip.y)?;
        obj.insert("w", clip.w as i64)?;
        obj.insert("h", clip.h as i64)?;
        obj.insert("visible", clip.visible)?;
        write_tile(&obj, "mask", &clip.mask)?;
        Ok(())
    }

    pub fn set_media_tile(
        &mut self,
        id: &str,
        hash: &str,
        x: f64,
        y: f64,
        w: u32,
        h: u32,
    ) -> Result<()> {
        let obj = map_at(&self.media_map(), id)?;
        obj.insert("hash", hash)?;
        obj.insert("x", x)?;
        obj.insert("y", y)?;
        obj.insert("w", w as i64)?;
        obj.insert("h", h as i64)?;
        Ok(())
    }

    pub fn set_media_mask(&mut self, id: &str, tile: &RasterTile) -> Result<()> {
        write_tile(&map_at(&self.media_map(), id)?, "mask", tile)
    }

    pub fn set_media_pos(&mut self, id: &str, x: f64, y: f64) -> Result<()> {
        let obj = map_at(&self.media_map(), id)?;
        obj.insert("x", x)?;
        obj.insert("y", y)?;
        Ok(())
    }

    pub fn set_media_visible(&mut self, id: &str, visible: bool) -> Result<()> {
        map_at(&self.media_map(), id)?.insert("visible", visible)?;
        Ok(())
    }

    /// Position and size after a resize. The blob keeps the source pixels;
    /// `w`/`h` are the display size.
    pub fn set_media_rect(&mut self, id: &str, x: f64, y: f64, w: u32, h: u32) -> Result<()> {
        let obj = map_at(&self.media_map(), id)?;
        obj.insert("x", x)?;
        obj.insert("y", y)?;
        obj.insert("w", w as i64)?;
        obj.insert("h", h as i64)?;
        Ok(())
    }

    /// Scale every stroke on `layer` (a role id or a media id) about that
    /// layer's own coordinate origin: `point * (sx, sy)`, `size` by the
    /// average. Layer/media anchors are moved by their own callers.
    /// Returns the number of strokes touched.
    pub fn scale_layer_ink(&mut self, layer: &str, sx: f64, sy: f64) -> Result<usize> {
        let s = (sx.abs() + sy.abs()) / 2.0;
        let strokes = self.strokes_list();
        let mut scaled = 0usize;
        // the layer's mask scales with its ink
        let mask = Self::mask_key(layer);
        for i in 0..strokes.len() {
            let stroke = list_map_at(&strokes, i)?;
            let key = str_or(&stroke, "layer", "");
            if key != layer && key != mask {
                continue;
            }
            scaled += 1;
            stroke.insert("size", f64_or(&stroke, "size", 0.12) * s)?;
            scale_paint_clip(&stroke, sx, sy)?;
            map_panel(&stroke, |x, y| (x * sx, y * sy))?;
            if let Some([cx, cy]) = read_style(&stroke).clone_source {
                stroke.insert("sx", cx * sx)?;
                stroke.insert("sy", cy * sy)?;
            }
            // a gradient stroke's pass length scales with its points
            if let Ok(m) = map_at(&stroke, "cmap") {
                m.insert("period", f64_or(&m, "period", 600.0) * s)?;
            }
            let points = list_at(&stroke, "points")?;
            for j in 0..points.len() {
                let p = list_map_at(&points, j)?;
                p.insert("x", f64_or(&p, "x", 0.0) * sx)?;
                p.insert("y", f64_or(&p, "y", 0.0) * sy)?;
            }
        }
        Ok(scaled)
    }

    /// Resize a layer's ink about the page-space anchor `(ax, ay)` —
    /// the transform tool's contents-conserving resize. Points and
    /// brush sizes scale like [`Self::scale_layer_ink`], then the layer
    /// origin moves so the anchor's content stays exactly under it. The
    /// fix is computed under the layer's own transform, so a rotated or
    /// skewed layer still pins the anchor (the scale itself happens in
    /// the layer's axes, the drag reads as a stretch in its frame).
    /// Media clips pin through their caller-written rect instead.
    /// Returns the number of strokes touched.
    pub fn resize_layer_ink(
        &mut self,
        layer: &str,
        sx: f64,
        sy: f64,
        ax: f64,
        ay: f64,
    ) -> Result<usize> {
        let role = map_at(&self.layers_map(), layer);
        let m = if role.is_ok() {
            self.layer_xf(layer)
        } else {
            [1.0, 0.0, 0.0, 1.0]
        };
        let (ox, oy) = self.stroke_offset(layer);
        let scaled = self.scale_layer_ink(layer, sx, sy)?;
        if let Ok(obj) = role {
            // l_A = M⁻¹(A − off); pin it: off' = A − (M·S)·l_A.
            let inv = mat_inv(m);
            let lx = inv[0] * (ax - ox) + inv[2] * (ay - oy);
            let ly = inv[1] * (ax - ox) + inv[3] * (ay - oy);
            let ms = mat_mul(m, [sx, 0.0, 0.0, sy]);
            obj.insert("ox", ax - (ms[0] * lx + ms[2] * ly))?;
            obj.insert("oy", ay - (ms[1] * lx + ms[3] * ly))?;
        }
        Ok(scaled)
    }

    /// Crop a layer's ink to the page-space rect `(x0, y0, x1, y1)` —
    /// the transform tool's contents-cutting resize. Every stroke's
    /// points clip to the box; a stroke that leaves and re-enters
    /// splits into runs (each keeps its color/brush/size under a fresh
    /// id), and strokes fully outside drop. The box maps through the
    /// layer's inverse transform into a local clip, exact on an
    /// unrotated layer, the mapped box's local bounds on a skewed one.
    /// Returns the number of strokes remaining on the layer.
    pub fn crop_layer_ink(
        &mut self,
        layer: &str,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
    ) -> Result<usize> {
        let inv = mat_inv(self.layer_xf(layer));
        let (ox, oy) = self.stroke_offset(layer);
        let to_local = |px: f64, py: f64| {
            let dx = px - ox;
            let dy = py - oy;
            (inv[0] * dx + inv[2] * dy, inv[1] * dx + inv[3] * dy)
        };
        let mut lx0 = f64::INFINITY;
        let mut ly0 = f64::INFINITY;
        let mut lx1 = f64::NEG_INFINITY;
        let mut ly1 = f64::NEG_INFINITY;
        for (px, py) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            let (lx, ly) = to_local(px, py);
            lx0 = lx0.min(lx);
            ly0 = ly0.min(ly);
            lx1 = lx1.max(lx);
            ly1 = ly1.max(ly);
        }
        let strokes = self.strokes_list();
        let mut kept = 0usize;
        // Back-to-front: inserts and deletes don't shift the indices
        // still ahead of the cursor.
        for i in (0..strokes.len()).rev() {
            let stroke = list_map_at(&strokes, i)?;
            if str_or(&stroke, "layer", "") != layer {
                continue;
            }
            let list = list_at(&stroke, "points")?;
            // A fill or gradient keeps its points (a seed, a gradient's
            // ends) and takes the box as its clip instead.
            if read_paint(&stroke).is_some() {
                if crop_paint(&stroke, &list, lx0, ly0, lx1, ly1)? {
                    kept += 1;
                } else {
                    strokes.delete(i, 1)?;
                }
                continue;
            }
            let mut pts = Vec::with_capacity(list.len());
            for j in 0..list.len() {
                let p = list_map_at(&list, j)?;
                pts.push(read_point_extra(
                    &p,
                    Point {
                        x: f64_or(&p, "x", 0.0),
                        y: f64_or(&p, "y", 0.0),
                        pressure: f64_or(&p, "pressure", 0.5),
                        time_ms: f64_or(&p, "time_ms", 0.0),
                        ..Point::default()
                    },
                ));
            }
            let runs = clip_polyline(&pts, lx0, ly0, lx1, ly1);
            let Some((first, rest)) = runs.split_first() else {
                strokes.delete(i, 1)?;
                continue;
            };
            kept += runs.len();
            // The first run rewrites the stroke in place; later runs
            // clone it under fresh ids, stacked in order right after.
            rewrite_points(&list, first)?;
            for (j, run) in rest.iter().enumerate() {
                let clone = strokes.insert_container(i + 1 + j, LoroMap::new())?;
                clone.insert("id", uuid::Uuid::new_v4().to_string())?;
                clone.insert("layer", layer)?;
                for (key, val) in [
                    ("cr", stroke.get("cr")),
                    ("cg", stroke.get("cg")),
                    ("cb", stroke.get("cb")),
                    ("ca", stroke.get("ca")),
                ] {
                    if let Some(ValueOrContainer::Value(v)) = val {
                        clone.insert(key, v)?;
                    }
                }
                clone.insert("brush", str_or(&stroke, "brush", "Ink Pen"))?;
                clone.insert("size", f64_or(&stroke, "size", 0.12))?;
                clone.insert("erase", bool_or(&stroke, "erase", false))?;
                write_style(&clone, &read_style(&stroke))?;
                let plist = clone.insert_container("points", LoroList::new())?;
                rewrite_points(&plist, run)?;
            }
        }
        Ok(kept)
    }

    pub fn media(&self) -> Result<Vec<Media>> {
        let mut ids: Vec<String> = self.media_map().keys().map(|k| k.to_string()).collect();
        ids.sort();
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let obj = map_at(&self.media_map(), &id)?;
            out.push(Media {
                id: str_or(&obj, "id", &id),
                name: str_or(&obj, "name", "paste"),
                hash: str_or(&obj, "hash", ""),
                x: f64_or(&obj, "x", 0.0),
                y: f64_or(&obj, "y", 0.0),
                w: i64_or(&obj, "w", 0) as u32,
                h: i64_or(&obj, "h", 0) as u32,
                visible: bool_or(&obj, "visible", true),
                mask: read_tile(&obj, "mask"),
            });
        }
        Ok(out)
    }

    /// Text objects typed onto the picture (the `texts` map). One entry per
    /// placed text; the engine reshapes glyphs from content + size.
    pub fn upsert_text(&mut self, text: &PageText) -> Result<()> {
        let obj = self.texts_map().ensure_mergeable_map(&text.id)?;
        obj.insert("id", text.id.as_str())?;
        obj.insert("content", text.content.as_str())?;
        obj.insert("x", text.x)?;
        obj.insert("y", text.y)?;
        obj.insert("size", text.size as f64)?;
        obj.insert("r", text.color[0] as f64)?;
        obj.insert("g", text.color[1] as f64)?;
        obj.insert("b", text.color[2] as f64)?;
        obj.insert("a", text.color[3] as f64)?;
        obj.insert("rot", text.rot)?;
        obj.insert("vertical", text.vertical)?;
        Ok(())
    }

    /// Rewrite just the content of a placed text (live typing commits).
    pub fn set_text_content(&mut self, id: &str, content: &str) -> Result<()> {
        map_at(&self.texts_map(), id)?.insert("content", content)?;
        Ok(())
    }

    pub fn set_text_pos(&mut self, id: &str, x: f64, y: f64) -> Result<()> {
        let obj = map_at(&self.texts_map(), id)?;
        obj.insert("x", x)?;
        obj.insert("y", y)?;
        Ok(())
    }

    /// Restyle a placed text: `rot` is the display rotation in degrees
    /// about the baseline origin, `vertical` the one-character-per-line
    /// direction. The narrow setter for what `upsert_text` would
    /// otherwise rewrite.
    // r[impl draw.text.style]
    pub fn set_text_style(&mut self, id: &str, rot: f64, vertical: bool) -> Result<()> {
        let obj = map_at(&self.texts_map(), id)?;
        obj.insert("rot", rot)?;
        obj.insert("vertical", vertical)?;
        Ok(())
    }

    /// The stored `rot`/`vertical` pair (`None` when the text is not
    /// placed) — an upsert that carries no style keeps it.
    pub fn text_style(&self, id: &str) -> Option<(f64, bool)> {
        let obj = map_at(&self.texts_map(), id).ok()?;
        Some((f64_or(&obj, "rot", 0.0), bool_or(&obj, "vertical", false)))
    }

    pub fn remove_text(&mut self, id: &str) -> Result<()> {
        self.texts_map().delete(id)?;
        Ok(())
    }

    /// Texts that did not decode drop rather than fail the list —
    /// the loss is what [`Self::admit`] reports.
    pub fn texts(&self) -> Result<Vec<PageText>> {
        Ok(self.admit_texts().0)
    }

    /// `texts` split into kept entries and what did not admit.
    fn admit_texts(&self) -> (Vec<PageText>, Vec<DropNote>) {
        let mut ids: Vec<String> = self.texts_map().keys().map(|k| k.to_string()).collect();
        ids.sort();
        let mut out = Vec::with_capacity(ids.len());
        let mut dropped = Vec::new();
        for id in ids {
            let obj = match map_at(&self.texts_map(), &id) {
                Ok(m) => m,
                Err(e) => {
                    dropped.push(DropNote { list: "texts", key: id, reason: e.to_string() });
                    continue;
                }
            };
            out.push(PageText {
                id: str_or(&obj, "id", &id),
                content: str_or(&obj, "content", ""),
                x: f64_or(&obj, "x", 0.0),
                y: f64_or(&obj, "y", 0.0),
                size: f64_or(&obj, "size", 32.0) as f32,
                color: [
                    f64_or(&obj, "r", 0.1) as f32,
                    f64_or(&obj, "g", 0.1) as f32,
                    f64_or(&obj, "b", 0.1) as f32,
                    f64_or(&obj, "a", 1.0) as f32,
                ],
                rot: f64_or(&obj, "rot", 0.0),
                vertical: bool_or(&obj, "vertical", false),
            });
        }
        (out, dropped)
    }

    /// Layer role for a stable layer id (`"comment"` / `"code"`).
    pub fn layer_role(&self, id: &str) -> Result<Pen> {
        let role = str_at(&map_at(&self.layers_map(), id)?, "role")?;
        Pen::from_str(&role).ok_or_else(|| PageError::Message(format!("unknown role {role}")))
    }

    pub fn upsert_item(&mut self, ptr: &ItemPtr) -> Result<()> {
        let obj = self.items_map().ensure_mergeable_map(&ptr.name)?;
        obj.insert("name", ptr.name.as_str())?;
        obj.insert("hash", ptr.hash.as_str())?;
        obj.insert("line", ptr.line)?;
        obj.insert("start", ptr.start)?;
        obj.insert("end", ptr.end)?;
        Ok(())
    }

    /// Items whose maps are not maps drop rather than fail the list —
    /// the loss is what [`Self::admit`] reports.
    pub fn items(&self) -> Result<Vec<ItemPtr>> {
        Ok(self.admit_items().0)
    }

    /// `items` split into kept entries and what did not admit.
    fn admit_items(&self) -> (Vec<ItemPtr>, Vec<DropNote>) {
        let mut names = self.item_names();
        names.sort();
        let mut out = Vec::with_capacity(names.len());
        let mut dropped = Vec::new();
        for name in names {
            match map_at(&self.items_map(), &name) {
                Ok(obj) => out.push(read_item(&obj, name)),
                Err(e) => dropped.push(DropNote {
                    list: "items",
                    key: name,
                    reason: e.to_string(),
                }),
            }
        }
        (out, dropped)
    }

    pub fn item(&self, name: &str) -> Result<Option<ItemPtr>> {
        match map_at(&self.items_map(), name) {
            Ok(obj) => Ok(Some(read_item(&obj, name.to_string()))),
            Err(_) => Ok(None),
        }
    }

    pub fn item_at_byte(&self, byte: i64) -> Result<Option<ItemPtr>> {
        Ok(self.items()?.into_iter().find(|i| i.contains_byte(byte)))
    }

    pub fn has_item(&self, name: &str) -> bool {
        self.item(name).ok().flatten().is_some()
    }

    pub fn item_count(&self) -> usize {
        self.items_map().len()
    }

    pub fn has_items(&self) -> bool {
        self.item_count() > 0
    }

    pub fn item_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.items_map().keys().map(|k| k.to_string()).collect();
        names.sort();
        names
    }

    pub fn remove_item(&mut self, name: &str) -> Result<bool> {
        if self.items_map().get(name).is_some() {
            self.items_map().delete(name)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn items_overlay(&self) -> String {
        if !self.has_items() {
            return "items: (none hashed yet)".into();
        }
        let items = self.items().unwrap_or_default();
        let mut lines = vec![format!("items ({})", self.item_count())];
        for i in items {
            lines.push(format!("  {}", i.overlay_line()));
        }
        lines.join("\n")
    }

    pub fn item_overlay(&self, name: &str) -> String {
        match self.item(name) {
            Ok(Some(i)) => i.overlay_line(),
            Ok(None) => format!("items: no {name}"),
            Err(e) => format!("items: {e}"),
        }
    }
}

/// A Loro-encoded blob (every export mode shares the `loro` magic).
fn is_loro(bytes: &[u8]) -> bool {
    bytes.starts_with(b"loro")
}

/// `[u32 len][loro blob]`. The file form `save_file` appends.
fn frame(blob: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + blob.len());
    out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
    out.extend_from_slice(blob);
    out
}

/// Split persisted bytes into their loro blobs: either one bare blob
/// (a raw `save()`/snapshot) or a sequence of frames (`save_file`).
fn unframe(bytes: &[u8]) -> Result<Vec<Vec<u8>>> {
    let (out, good) = unframe_prefix(bytes)?;
    if good != bytes.len() {
        return Err(PageError::Message(
            "trailing garbage after last frame".into(),
        ));
    }
    Ok(out)
}

/// The good frames at the front of `bytes`, and the byte length they
/// cover. Stops at the first frame that is short or not loro. An
/// interrupted append leaves exactly that kind of tail. Errors only
/// when no whole frame parses. Lengths come from the bytes, so every
/// offset sum is checked: `at + 4 + len` can overflow `usize` on
/// wasm32.
fn unframe_prefix(bytes: &[u8]) -> Result<(Vec<Vec<u8>>, usize)> {
    if is_loro(bytes) {
        return Ok((vec![bytes.to_vec()], bytes.len()));
    }
    let mut out = Vec::new();
    let mut at = 0usize;
    while let Some(body) = at.checked_add(4).filter(|&b| b <= bytes.len()) {
        let len = u32::from_le_bytes(bytes[at..body].try_into().unwrap()) as usize;
        let Some(end) = body.checked_add(len).filter(|&e| e <= bytes.len()) else {
            break;
        };
        if !is_loro(&bytes[body..end]) {
            break;
        }
        out.push(bytes[body..end].to_vec());
        at = end;
    }
    if out.is_empty() {
        return Err(PageError::Message("not a loro doc or framed stream".into()));
    }
    Ok((out, at))
}

/// Map child that's a `LoroMap`.
fn map_at(map: &LoroMap, key: &str) -> Result<LoroMap> {
    match map.get(key) {
        Some(ValueOrContainer::Container(Container::Map(m))) => Ok(m),
        Some(other) => Err(PageError::Message(format!(
            "expected map at {key}, got {other:?}"
        ))),
        None => Err(PageError::Message(format!("missing map {key}"))),
    }
}

/// Map child that's a `LoroText`.
/// The byte lengths of the longest common prefix and suffix of `a` and
/// `b`, on char boundaries, never overlapping in either string.
fn common_affixes(a: &str, b: &str) -> (usize, usize) {
    let head: usize = a
        .chars()
        .zip(b.chars())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .sum();
    let room = a.len().min(b.len()) - head;
    let mut tail = 0;
    for (x, y) in a[head..].chars().rev().zip(b[head..].chars().rev()) {
        if x != y || tail + x.len_utf8() > room {
            break;
        }
        tail += x.len_utf8();
    }
    (head, tail)
}

fn text_at(map: &LoroMap, key: &str) -> Result<LoroText> {
    match map.get(key) {
        Some(ValueOrContainer::Container(Container::Text(t))) => Ok(t),
        Some(other) => Err(PageError::Message(format!(
            "expected text at {key}, got {other:?}"
        ))),
        None => Err(PageError::Message(format!("missing text {key}"))),
    }
}

/// Map child that's a `LoroList`.
fn list_at(map: &LoroMap, key: &str) -> Result<LoroList> {
    match map.get(key) {
        Some(ValueOrContainer::Container(Container::List(l))) => Ok(l),
        Some(other) => Err(PageError::Message(format!(
            "expected list at {key}, got {other:?}"
        ))),
        None => Err(PageError::Message(format!("missing list {key}"))),
    }
}

/// List element that's a `LoroMap`.
/// Deep-copy a map's entries into `dst`, nested maps and lists as fresh
/// containers (the stroke lasso's duplicate).
fn copy_map(src: &LoroMap, dst: &LoroMap) -> Result<()> {
    for key in src.keys() {
        let key = key.to_string();
        match src.get(&key) {
            Some(ValueOrContainer::Value(v)) => {
                dst.insert(&key, v)?;
            }
            Some(ValueOrContainer::Container(Container::Map(m))) => {
                copy_map(&m, &dst.insert_container(&key, LoroMap::new())?)?;
            }
            Some(ValueOrContainer::Container(Container::List(l))) => {
                copy_list(&l, &dst.insert_container(&key, LoroList::new())?)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn copy_list(src: &LoroList, dst: &LoroList) -> Result<()> {
    for i in 0..src.len() {
        match src.get(i) {
            Some(ValueOrContainer::Value(v)) => {
                dst.push(v)?;
            }
            Some(ValueOrContainer::Container(Container::Map(m))) => {
                copy_map(&m, &dst.push_container(LoroMap::new())?)?;
            }
            Some(ValueOrContainer::Container(Container::List(l))) => {
                copy_list(&l, &dst.push_container(LoroList::new())?)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn list_map_at(list: &LoroList, i: usize) -> Result<LoroMap> {
    match list.get(i) {
        Some(ValueOrContainer::Container(Container::Map(m))) => Ok(m),
        Some(other) => Err(PageError::Message(format!(
            "expected map at {i}, got {other:?}"
        ))),
        None => Err(PageError::Message(format!("missing element {i}"))),
    }
}

/// `canvas`. The single ink layer every fresh page seeds. Role-less
/// (`role: "layer"`): ink is ink; the code/comment pen split is gone.
/// Old docs keep their pair, `code_ink`/world strokes still resolve
/// those roles.
fn seed_canvas(doc: &LoroDoc) -> Result<()> {
    let layer = doc
        .get_map("layers")
        .insert_container("canvas", LoroMap::new())?;
    layer.insert("id", "canvas")?;
    layer.insert("name", "canvas")?;
    layer.insert("role", "layer")?;
    layer.insert("kind", "raster")?;
    layer.insert("ox", 0.0)?;
    layer.insert("oy", 0.0)?;
    layer.insert("visible", true)?;
    Ok(())
}

fn read_tile(obj: &LoroMap, prefix: &str) -> RasterTile {
    RasterTile {
        hash: str_or(obj, &format!("{prefix}_hash"), ""),
        x: f64_or(obj, &format!("{prefix}_x"), 0.0),
        y: f64_or(obj, &format!("{prefix}_y"), 0.0),
        w: i64_or(obj, &format!("{prefix}_w"), 0) as u32,
        h: i64_or(obj, &format!("{prefix}_h"), 0) as u32,
    }
}

fn write_tile(obj: &LoroMap, prefix: &str, tile: &RasterTile) -> Result<()> {
    obj.insert(&format!("{prefix}_hash"), tile.hash.as_str())?;
    obj.insert(&format!("{prefix}_x"), tile.x)?;
    obj.insert(&format!("{prefix}_y"), tile.y)?;
    obj.insert(&format!("{prefix}_w"), tile.w as i64)?;
    obj.insert(&format!("{prefix}_h"), tile.h as i64)?;
    Ok(())
}

/// Replace a stroke's point list wholesale — the crop's in-place
/// rewrite for a surviving run.
fn rewrite_points(list: &LoroList, points: &[Point]) -> Result<()> {
    let n = list.len();
    if n > 0 {
        list.delete(0, n)?;
    }
    for p in points {
        let obj = list.push_container(LoroMap::new())?;
        write_point(&obj, p)?;
    }
    Ok(())
}

/// One point into its map. Tilt and twist are written only when the pen
/// gave them, so a mouse stroke stores what it always did. A point has
/// no colour of its own: the stroke's colour paints all of it.
fn write_point(obj: &LoroMap, p: &Point) -> Result<()> {
    obj.insert("x", p.x)?;
    obj.insert("y", p.y)?;
    obj.insert("pressure", p.pressure)?;
    obj.insert("time_ms", p.time_ms)?;
    if p.tilt_x != 0.0 {
        obj.insert("tx", p.tilt_x)?;
    }
    if p.tilt_y != 0.0 {
        obj.insert("ty", p.tilt_y)?;
    }
    if p.twist != 0.0 {
        obj.insert("tw", p.twist)?;
    }
    Ok(())
}

/// The optional half of a point: tilt and twist, absent as zero.
fn read_point_extra(p: &LoroMap, mut pt: Point) -> Point {
    pt.tilt_x = f64_or(p, "tx", 0.0);
    pt.tilt_y = f64_or(p, "ty", 0.0);
    pt.twist = f64_or(p, "tw", 0.0);
    pt
}

/// The parameter range `[t0, t1]` of `a→b` inside the box (Liang–
/// Barsky). `None` when the whole segment misses.
fn clip_seg(
    ax: f64,
    ay: f64,
    bx: f64,
    by: f64,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) -> Option<(f64, f64)> {
    let (dx, dy) = (bx - ax, by - ay);
    let mut t0: f64 = 0.0;
    let mut t1: f64 = 1.0;
    for (p, q) in [(-dx, ax - x0), (dx, x1 - ax), (-dy, ay - y0), (dy, y1 - ay)] {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return None;
            }
            continue;
        }
        let r = q / p;
        if p < 0.0 {
            if r > t1 {
                return None;
            }
            t0 = t0.max(r);
        } else {
            if r < t0 {
                return None;
            }
            t1 = t1.min(r);
        }
    }
    Some((t0, t1))
}

/// Clip a polyline to the box, segment-wise. Runs of surviving points
/// come out in draw order. A stroke that leaves and re-enters splits
/// into several, and interpolated cut points lerp pressure/time so a
/// seam doesn't read as a dab.
fn clip_polyline(points: &[Point], x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Vec<Point>> {
    let inside = |p: &Point| p.x >= x0 && p.x <= x1 && p.y >= y0 && p.y <= y1;
    let mut runs: Vec<Vec<Point>> = Vec::new();
    if points.len() == 1 {
        if inside(&points[0]) {
            runs.push(vec![points[0].clone()]);
        }
        return runs;
    }
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let lerp_pt = |a: &Point, b: &Point, t: f64| Point {
        x: lerp(a.x, b.x, t),
        y: lerp(a.y, b.y, t),
        pressure: lerp(a.pressure, b.pressure, t),
        time_ms: lerp(a.time_ms, b.time_ms, t),
        tilt_x: lerp(a.tilt_x, b.tilt_x, t),
        tilt_y: lerp(a.tilt_y, b.tilt_y, t),
        twist: lerp(a.twist, b.twist, t),
    };
    let mut cur: Vec<Point> = Vec::new();
    for w in points.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        match clip_seg(a.x, a.y, b.x, b.y, x0, y0, x1, y1) {
            Some((t0, t1)) => {
                let (pa, pb) = (lerp_pt(a, b, t0), lerp_pt(a, b, t1));
                let joins = cur.last().is_some_and(|last| {
                    (last.x - pa.x).abs() <= 1e-9 && (last.y - pa.y).abs() <= 1e-9
                });
                if !joins {
                    // A visible gap separates this from the prior run,
                    // close it and start the next.
                    if !cur.is_empty() {
                        runs.push(std::mem::take(&mut cur));
                    }
                    cur.push(pa);
                }
                cur.push(pb);
            }
            None => {
                if !cur.is_empty() {
                    runs.push(std::mem::take(&mut cur));
                }
            }
        }
    }
    if !cur.is_empty() {
        runs.push(cur);
    }
    runs
}

fn read_stroke(stroke: &LoroMap) -> Result<Stroke> {
    let id = str_at(stroke, "id")?;
    let layer = str_at(stroke, "layer")?;
    let color = [
        f64_at(stroke, "cr")? as f32,
        f64_at(stroke, "cg")? as f32,
        f64_at(stroke, "cb")? as f32,
        f64_at(stroke, "ca")? as f32,
    ];
    let points_list = list_at(stroke, "points")?;
    let mut points = Vec::with_capacity(points_list.len());
    for i in 0..points_list.len() {
        let p = list_map_at(&points_list, i)?;
        points.push(read_point_extra(
            &p,
            Point {
                x: f64_at(&p, "x")?,
                y: f64_at(&p, "y")?,
                pressure: f64_at(&p, "pressure")?,
                time_ms: f64_at(&p, "time_ms")?,
                ..Point::default()
            },
        ));
    }
    Ok(Stroke {
        id,
        layer,
        color,
        brush: str_or(stroke, "brush", "Ink Pen"),
        size: f64_or(stroke, "size", 0.12) as f32,
        erase: bool_or(stroke, "erase", false),
        style: read_style(stroke),
        points,
        paint: read_paint(stroke),
    })
}

/// A stroke's [`BrushStyle`]: the `settings` map of exposed-port values
/// and the `sx`/`sy` clone source. Both are absent on a stroke drawn with
/// the brush's own settings, and a value that isn't a number drops.
fn read_style(stroke: &LoroMap) -> BrushStyle {
    let mut settings = Vec::new();
    if let Ok(m) = map_at(stroke, "settings") {
        for key in m.keys() {
            if let Ok(v) = f64_at(&m, &key) {
                settings.push((key.to_string(), v));
            }
        }
        settings.sort_by(|a, b| a.0.cmp(&b.0));
    }
    let clone_source = match (f64_at(stroke, "sx"), f64_at(stroke, "sy")) {
        (Ok(x), Ok(y)) => Some([x, y]),
        _ => None,
    };
    let seed = f64_at(stroke, "seed").ok().filter(|s| s.is_finite() && *s >= 0.0).map(|s| s as u32);
    let jitter = match (f64_at(stroke, "jh"), f64_at(stroke, "js"), f64_at(stroke, "jv")) {
        (Ok(h), Ok(s), Ok(v)) => Some([h, s, v]),
        _ => None,
    };
    BrushStyle { settings, clone_source, color_map: read_color_map(stroke), seed, jitter, panel: read_panel(stroke) }
}

/// A stroke's `panel` entry: a flat list `x0, y0, x1, y1, …` of at least
/// three finite points, else none.
fn read_panel(stroke: &LoroMap) -> Option<Vec<[f64; 2]>> {
    let flat = list_at(stroke, "panel").ok()?;
    let nums: Vec<f64> = (0..flat.len())
        .filter_map(|i| match flat.get(i) {
            Some(ValueOrContainer::Value(LoroValue::Double(v))) => Some(v),
            Some(ValueOrContainer::Value(LoroValue::I64(v))) => Some(v as f64),
            _ => None,
        })
        .collect();
    let pts: Vec<[f64; 2]> = nums.chunks_exact(2).map(|c| [c[0], c[1]]).collect();
    (pts.len() >= 3 && pts.iter().all(|p| p[0].is_finite() && p[1].is_finite())).then_some(pts)
}

/// Rewrite a stroke's `panel` list through `f`, when it has one.
fn map_panel(stroke: &LoroMap, f: impl Fn(f64, f64) -> (f64, f64)) -> Result<()> {
    if let Some(pts) = read_panel(stroke) {
        let flat = stroke.insert_container("panel", LoroList::new())?;
        for [x, y] in pts {
            let (a, b) = f(x, y);
            flat.push(a)?;
            flat.push(b)?;
        }
    }
    Ok(())
}

/// A gradient stroke's `cmap` entry: `by`, `period`, `mirror`, `space`
/// and `stops`, a flat list of `place, r, g, b, a` per stop. `None` when
/// the stroke has no entry or the entry has no whole stop.
fn read_color_map(stroke: &LoroMap) -> Option<ColorMap> {
    let m = map_at(stroke, "cmap").ok()?;
    let flat = list_at(&m, "stops").ok()?;
    let nums: Vec<f64> = (0..flat.len())
        .filter_map(|i| match flat.get(i) {
            Some(ValueOrContainer::Value(LoroValue::Double(v))) => Some(v),
            Some(ValueOrContainer::Value(LoroValue::I64(v))) => Some(v as f64),
            _ => None,
        })
        .collect();
    let stops: Vec<(f64, [f32; 4])> = nums
        .chunks_exact(5)
        .map(|c| (c[0], [c[1] as f32, c[2] as f32, c[3] as f32, c[4] as f32]))
        .collect();
    if stops.is_empty() {
        return None;
    }
    Some(ColorMap {
        stops,
        by: str_or(&m, "by", "distance"),
        period: f64_or(&m, "period", 600.0),
        mirror: bool_or(&m, "mirror", false),
        space: str_or(&m, "space", "srgb"),
    })
}

/// Write `style` onto a strokes-list entry, replacing what it had. An
/// empty style removes the keys, so the entry reads as a default stroke.
fn write_style(stroke: &LoroMap, style: &BrushStyle) -> Result<()> {
    if style.settings.is_empty() {
        if stroke.get("settings").is_some() {
            stroke.delete("settings")?;
        }
    } else {
        let m = stroke.insert_container("settings", LoroMap::new())?;
        for (k, v) in &style.settings {
            m.insert(k, *v)?;
        }
    }
    match style.clone_source {
        Some([x, y]) => {
            stroke.insert("sx", x)?;
            stroke.insert("sy", y)?;
        }
        None => {
            for k in ["sx", "sy"] {
                if stroke.get(k).is_some() {
                    stroke.delete(k)?;
                }
            }
        }
    }
    match &style.color_map {
        Some(cm) => {
            let m = stroke.insert_container("cmap", LoroMap::new())?;
            m.insert("by", cm.by.as_str())?;
            m.insert("period", cm.period)?;
            m.insert("mirror", cm.mirror)?;
            m.insert("space", cm.space.as_str())?;
            let flat = m.insert_container("stops", LoroList::new())?;
            for (pos, [r, g, b, a]) in &cm.stops {
                for v in [*pos, *r as f64, *g as f64, *b as f64, *a as f64] {
                    flat.push(v)?;
                }
            }
        }
        None => {
            if stroke.get("cmap").is_some() {
                stroke.delete("cmap")?;
            }
        }
    }
    match style.seed {
        Some(s) => stroke.insert("seed", s as f64)?,
        None if stroke.get("seed").is_some() => stroke.delete("seed")?,
        None => {}
    }
    match style.jitter {
        Some([h, s, v]) => {
            stroke.insert("jh", h)?;
            stroke.insert("js", s)?;
            stroke.insert("jv", v)?;
        }
        None => {
            for k in ["jh", "js", "jv"] {
                if stroke.get(k).is_some() {
                    stroke.delete(k)?;
                }
            }
        }
    }
    match &style.panel {
        Some(pts) if pts.len() >= 3 => {
            let flat = stroke.insert_container("panel", LoroList::new())?;
            for [x, y] in pts {
                flat.push(*x)?;
                flat.push(*y)?;
            }
        }
        _ => {
            if stroke.get("panel").is_some() {
                stroke.delete("panel")?;
            }
        }
    }
    Ok(())
}

/// The `op` keys of a strokes-list entry: `op` names the kind, `tol`
/// is a fill's tolerance, `er`/`eg`/`eb`/`ea` a gradient's end colour,
/// and `kx0`..`ky1` the crop box. An entry without `op` is a pen stroke,
/// and an `op` this build doesn't know reads as one too.
fn read_paint(stroke: &LoroMap) -> Option<Paint> {
    let kind = match str_or(stroke, "op", "").as_str() {
        "fill" => PaintKind::Fill { tolerance: i64_or(stroke, "tol", 32).clamp(0, 255) as u8 },
        "gradient" => PaintKind::Gradient {
            to: [
                f64_or(stroke, "er", 0.0) as f32,
                f64_or(stroke, "eg", 0.0) as f32,
                f64_or(stroke, "eb", 0.0) as f32,
                f64_or(stroke, "ea", 0.0) as f32,
            ],
        },
        _ => return None,
    };
    let clip = match (f64_at(stroke, "kx0"), f64_at(stroke, "ky0"), f64_at(stroke, "kx1"), f64_at(stroke, "ky1")) {
        (Ok(a), Ok(b), Ok(c), Ok(d)) => Some([a, b, c, d]),
        _ => None,
    };
    Some(Paint { kind, clip })
}

// r[impl ink.paint-op.crop]
/// A crop's cut on a fill or gradient: the clip narrows to the box. A
/// fill whose seed falls outside the box has no region left in it and
/// goes (false), as does paint whose clip and box don't meet.
fn crop_paint(entry: &LoroMap, points: &LoroList, x0: f64, y0: f64, x1: f64, y1: f64) -> Result<bool> {
    let paint = read_paint(entry);
    if let Some(Paint { kind: PaintKind::Fill { .. }, .. }) = paint {
        let seed = list_map_at(points, 0)?;
        let (sx, sy) = (f64_or(&seed, "x", 0.0), f64_or(&seed, "y", 0.0));
        if sx < x0 || sx > x1 || sy < y0 || sy > y1 {
            return Ok(false);
        }
    }
    let [a, b, c, d] = paint.and_then(|p| p.clip).unwrap_or([x0, y0, x1, y1]);
    let k = [a.max(x0), b.max(y0), c.min(x1), d.min(y1)];
    if k[0] >= k[2] || k[1] >= k[3] {
        return Ok(false);
    }
    for (key, v) in ["kx0", "ky0", "kx1", "ky1"].iter().zip(k) {
        entry.insert(key, v)?;
    }
    Ok(true)
}

/// Scale a paint entry's clip box with its layer (see `scale_layer_ink`).
fn scale_paint_clip(entry: &LoroMap, sx: f64, sy: f64) -> Result<()> {
    let Some(Paint { clip: Some([a, b, c, d]), .. }) = read_paint(entry) else {
        return Ok(());
    };
    let (xa, xb) = (a * sx, c * sx);
    let (ya, yb) = (b * sy, d * sy);
    for (key, v) in ["kx0", "ky0", "kx1", "ky1"].iter().zip([xa.min(xb), ya.min(yb), xa.max(xb), ya.max(yb)]) {
        entry.insert(key, v)?;
    }
    Ok(())
}

fn write_paint_kind(entry: &LoroMap, kind: &PaintKind) -> Result<()> {
    match kind {
        PaintKind::Fill { tolerance } => {
            entry.insert("op", "fill")?;
            entry.insert("tol", *tolerance as i64)?;
        }
        PaintKind::Gradient { to } => {
            entry.insert("op", "gradient")?;
            for (key, v) in ["er", "eg", "eb", "ea"].iter().zip(to) {
                entry.insert(key, *v as f64)?;
            }
        }
    }
    Ok(())
}

fn read_item(obj: &LoroMap, fallback_name: String) -> ItemPtr {
    ItemPtr {
        name: str_at(obj, "name").unwrap_or(fallback_name),
        hash: str_at(obj, "hash").unwrap_or_default(),
        line: i64_at(obj, "line").unwrap_or(0),
        start: i64_at(obj, "start").unwrap_or(0),
        end: i64_at(obj, "end").unwrap_or(0),
    }
}

fn val_at(map: &LoroMap, key: &str) -> Option<LoroValue> {
    match map.get(key) {
        Some(ValueOrContainer::Value(v)) => Some(v),
        _ => None,
    }
}

fn str_at(map: &LoroMap, key: &str) -> Result<String> {
    match val_at(map, key) {
        Some(LoroValue::String(s)) => Ok(s.to_string()),
        Some(other) => Err(PageError::Message(format!(
            "expected str at {key}, got {other:?}"
        ))),
        None => Err(PageError::Message(format!("missing str {key}"))),
    }
}

fn i64_at(map: &LoroMap, key: &str) -> Result<i64> {
    match val_at(map, key) {
        Some(LoroValue::I64(i)) => Ok(i),
        Some(other) => Err(PageError::Message(format!(
            "expected int at {key}, got {other:?}"
        ))),
        None => Err(PageError::Message(format!("missing int {key}"))),
    }
}

fn f64_at(map: &LoroMap, key: &str) -> Result<f64> {
    match val_at(map, key) {
        Some(LoroValue::Double(f)) => Ok(f),
        Some(LoroValue::I64(i)) => Ok(i as f64),
        Some(other) => Err(PageError::Message(format!(
            "expected float at {key}, got {other:?}"
        ))),
        None => Err(PageError::Message(format!("missing float {key}"))),
    }
}

fn f64_or(map: &LoroMap, key: &str, default: f64) -> f64 {
    f64_at(map, key).unwrap_or(default)
}

/// `[a,b,c,d]` CSS-order 2×2. Point (x,y) → (a·x + c·y, b·x + d·y), so
/// `transform: matrix(a,b,c,d,tx,ty)` reproduces it on the DOM verbatim.
/// Cards and skewed layers store it as `m11`,`m12`,`m21`,`m22` keys.
fn mat_mul(l: [f64; 4], r: [f64; 4]) -> [f64; 4] {
    [
        l[0] * r[0] + l[2] * r[1],
        l[1] * r[0] + l[3] * r[1],
        l[0] * r[2] + l[2] * r[3],
        l[1] * r[2] + l[3] * r[3],
    ]
}

fn mat_rot(deg: f64) -> [f64; 4] {
    let (s, c) = deg.to_radians().sin_cos();
    [c, s, -s, c]
}

fn mat_inv(m: [f64; 4]) -> [f64; 4] {
    let det = m[0] * m[3] - m[1] * m[2];
    [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det]
}

/// The polar rotation of an affine, `atan2` of the antisymmetric part.
/// Exact for `R·K` (rotate-then-shear) compositions; approximate enough
/// to label a general skew.
fn mat_angle(m: [f64; 4]) -> f64 {
    (m[1] - m[2]).atan2(m[0] + m[3]).to_degrees()
}

/// Pre-`cards` docs kept their card objects under a `"cells"` root
/// map. Fold those forward on load: each entry deep-copies into
/// `"cards"` (scalar fields as-is, the `text` container as a fresh
/// `LoroText` with the same string), then the old key is deleted.
/// Idempotent (an already-present card id wins) so a peer's
/// un-migrated updates can still land in `"cells"` and fold on the
/// next load.
// r[impl model.card-migration]
fn migrate_cells_map(doc: &LoroDoc) -> Result<()> {
    let cells = doc.get_map("cells");
    let cards = doc.get_map("cards");
    let mut ids = Vec::new();
    cells.for_each(|id, _| ids.push(id.to_string()));
    for id in ids {
        if cards.get(&id).is_some() {
            cells.delete(&id)?;
            continue;
        }
        let Some(ValueOrContainer::Container(Container::Map(obj))) = cells.get(&id) else {
            cells.delete(&id)?;
            continue;
        };
        let card = cards.insert_container(&id, LoroMap::new())?;
        let mut fields = Vec::new();
        obj.for_each(|k, v| fields.push((k.to_string(), v)));
        for (k, v) in fields {
            match v {
                ValueOrContainer::Value(v) => {
                    card.insert(&k, v)?;
                }
                ValueOrContainer::Container(Container::Text(t)) => {
                    card.insert_container(&k, LoroText::new())?
                        .insert(0, &t.to_string())?;
                }
                _ => {}
            }
        }
        cells.delete(&id)?;
    }
    Ok(())
}

/// The stored `m11..m22` block, if the map carries one (all four are
/// written together, `m11`'s presence stands for the set).
fn mat_of(map: &LoroMap) -> Option<[f64; 4]> {
    if val_at(map, "m11").is_none() {
        return None;
    }
    Some([
        f64_or(map, "m11", 1.0),
        f64_or(map, "m12", 0.0),
        f64_or(map, "m21", 0.0),
        f64_or(map, "m22", 1.0),
    ])
}

fn i64_or(map: &LoroMap, key: &str, default: i64) -> i64 {
    i64_at(map, key).unwrap_or(default)
}

fn str_or(map: &LoroMap, key: &str, default: &str) -> String {
    str_at(map, key).unwrap_or_else(|_| default.to_string())
}

/// A card's `props` map as `key -> value`; a non-string value reads as
/// its JSON text.
fn card_props(obj: &LoroMap) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    if let Some(loro::ValueOrContainer::Container(loro::Container::Map(m))) = obj.get("props") {
        m.for_each(|k, v| {
            if let loro::ValueOrContainer::Value(v) = v {
                let s = match v {
                    LoroValue::String(s) => s.to_string(),
                    other => format!("{other:?}"),
                };
                out.insert(k.to_string(), s);
            }
        });
    }
    out
}

fn bool_or(map: &LoroMap, key: &str, default: bool) -> bool {
    match val_at(map, key) {
        Some(LoroValue::Bool(b)) => b,
        _ => default,
    }
}

/// Replace `path` with `bytes` atomically: a sibling temp file, fsync,
/// then rename. A crash leaves the old file or the new one, never a
/// truncated mix.
fn write_all(path: &Path, bytes: &[u8]) -> Result<()> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.tmp-{}", uuid::Uuid::new_v4().simple()));
    let res = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res.map_err(|e| PageError::Message(format!("{}: {e}", path.display())))
}

/// First non-empty `//` line, if the page opens with a comment heading.
pub fn source_heading(src: &str) -> Option<&str> {
    for line in src.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let rest = t.strip_prefix("//")?.trim();
        if rest.is_empty() {
            return None;
        }
        return Some(rest);
    }
    None
}

fn is_given_name(name: &str) -> bool {
    !name.is_empty() && name != UNTITLED
}

impl Default for Page {
    fn default() -> Self {
        Self::new().expect("empty page")
    }
}

pub fn ensure_newline(s: String) -> String {
    if s.ends_with('\n') {
        s
    } else {
        format!("{s}\n")
    }
}

/// The Loro peer id `device` authors under for nonce `n`
/// (docs/crdt-trust.md): `H64("lit/peer/1" ‖ device ‖ n)`, never
/// `u64::MAX`. The same function as `literate_seal::authorship::peer_of`
/// — a page needs its peer synchronously, before the keyring loads;
/// both crates pin one test vector.
pub fn peer_of(device: &str, n: &[u8]) -> u64 {
    let mut h = blake3::Hasher::new();
    h.update(b"lit/peer/1\0");
    h.update(device.as_bytes());
    h.update(b"\0");
    h.update(n);
    let p = u64::from_le_bytes(h.finalize().as_bytes()[..8].try_into().expect("8 bytes"));
    if p == u64::MAX {
        p - 1
    } else {
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// HC2: a card's `script` and `props` round-trip through the doc and
    /// a save; two peers setting two keys both land.
    // r[verify page.card.script]
    // r[verify page.card.props]
    #[test]
    fn card_script_and_props_round_trip() {
        let mut a = Page::new().unwrap();
        let id = a.add_card(0.0, 0.0, 200.0, "button", "next").unwrap();
        a.set_card_script(&id, "fn click(me) @on {}").unwrap();
        a.set_card_prop(&id, "name", Some("next")).unwrap();
        let mut b = Page::load(&a.save()).unwrap();
        a.set_card_prop(&id, "x", Some("1")).unwrap();
        b.set_card_prop(&id, "y", Some("2")).unwrap();
        b.merge(&mut a).unwrap();
        let c = b.cards().into_iter().find(|c| c.id == id).unwrap();
        assert_eq!(c.script, "fn click(me) @on {}");
        assert_eq!(c.props.get("name").map(String::as_str), Some("next"));
        assert_eq!(c.props.get("x").map(String::as_str), Some("1"));
        assert_eq!(c.props.get("y").map(String::as_str), Some("2"));
        b.set_card_script(&id, "").unwrap();
        b.set_card_prop(&id, "x", None).unwrap();
        let c = b.cards().into_iter().find(|c| c.id == id).unwrap();
        assert_eq!(c.script, "");
        assert!(!c.props.contains_key("x"));
    }

    /// The browser half of the 2026-11-20 market fork. A reader imports
    /// a writer's later ops whose earlier ops it never got: they park.
    /// The app learns the write's end version anyway (the keeper served
    /// it), so `vv_missing(doc, known)` names the writer's peer. The
    /// parked ops do not survive a save and reload, so only a replay
    /// of the whole log (early ops, then the tail again) heals the doc.
    // r[verify sync.fork.behind]
    #[test]
    fn parked_ops_show_as_missing_and_a_replay_heals_them() {
        const P: u64 = 17225276133342644732;
        // both replicas start from one saved page, as a market does
        let base = Page::new().unwrap().save();
        let mut writer = Page::load(&base).unwrap();
        writer.set_peer_id(P).unwrap();
        let start = writer.vv_bytes();
        for i in 0..20 {
            writer.add_card(0.0, i as f64 * 10.0, 100.0, "md", &format!("early {i}")).unwrap();
        }
        let early = writer.export_since(Page::vv_from_bytes(&start)).unwrap();
        let gap = writer.vv_bytes();
        for i in 0..5 {
            writer.add_card(200.0, i as f64 * 10.0, 100.0, "md", &format!("late {i}")).unwrap();
        }
        let tail = writer.export_since(Page::vv_from_bytes(&gap)).unwrap();

        let mut reader = Page::load(&base).unwrap();
        reader.set_peer_id(7).unwrap();
        let st = reader.import_update_status(&tail).unwrap();
        let parked = st.pending.expect("the tail parks");
        assert!(parked.iter().any(|(p, _)| *p == P), "the parked range names the writer: {parked:?}");
        let known = Page::update_end_vv(&tail).unwrap();
        let miss = Page::vv_missing(&reader.vv_bytes(), &known).unwrap();
        assert_eq!(miss.len(), 1, "the writer's peer is missing: {miss:?}");
        assert_eq!(miss[0].0, P);
        assert!(miss[0].1 < miss[0].2);

        // a reload loses the parked tail: the early ops alone do not heal
        let mut reloaded = Page::load(&reader.save()).unwrap();
        reloaded.import_update(&early).unwrap();
        let n0 = Page::load(&base).unwrap().cards().len();
        assert_eq!(reloaded.cards().len(), n0 + 20, "the parked tail did not survive the reload");
        assert!(!Page::vv_missing(&reloaded.vv_bytes(), &known).unwrap().is_empty());

        // a replay from the start of the log serves the tail again
        reloaded.import_update(&tail).unwrap();
        assert_eq!(reloaded.cards().len(), n0 + 25);
        assert!(Page::vv_missing(&reloaded.vv_bytes(), &known).unwrap().is_empty());
        assert!(Page::vv_missing(&[], &[]).unwrap().is_empty());
    }

    // The first 20 chunks of the original making-of-pong recording.
    fn legacy_chunks() -> Vec<Vec<u8>> {
        include_str!("../tests/fixtures/pong-cells.edittape")
            .lines()
            .skip(1)
            .map(|line| {
                let data = line.split_whitespace().nth(2).unwrap();
                data_encoding::BASE64.decode(data.as_bytes()).unwrap()
            })
            .collect()
    }

    // r[verify edittape.stage.cells]
    #[test]
    fn legacy_stage_keeps_typing_after_import_and_seek() {
        let chunks = legacy_chunks();
        let mut stage = Page::bare();
        let mut prior = String::new();
        for (i, chunk) in chunks.iter().enumerate() {
            stage.import_update(chunk).unwrap();
            if i < 3 {
                continue;
            }
            let vv = stage.doc.oplog_vv();
            let code = stage.source().unwrap();
            assert!(
                code.starts_with(&prior) && code.len() > prior.len(),
                "chunk {i}"
            );
            assert_eq!(stage.doc.oplog_vv(), vv);
            assert!(stage.cards_map().is_empty());
            prior = code;
        }
        assert!(prior.starts_with("use game;") && prior.len() > 150);
        let mut seek = Page::bare();
        for chunk in &chunks[..6] {
            seek.import_update(chunk).unwrap();
        }
        assert!(prior.starts_with(&seek.source().unwrap()));
        assert!(seek.source().unwrap().len() < prior.len());
        for chunk in &chunks[6..] {
            seek.import_update(chunk).unwrap();
        }
        assert_eq!(seek.source().unwrap(), prior);
    }

    #[test]
    fn legacy_stage_prefers_current_cards() {
        let mut stage = Page::bare();
        stage
            .add_card(0.0, 0.0, 300.0, "code", "current")
            .unwrap();
        for chunk in legacy_chunks() {
            stage.import_update(&chunk).unwrap();
        }
        assert_eq!(stage.source().unwrap(), "current");
    }

    /// Pre-rename docs stored cards under `"cells"`. Loading one must
    /// fold them into `"cards"`, and a re-save must round-trip through
    /// the new map.
    // r[verify model.card-migration]
    #[test]
    fn load_folds_old_cells_map_into_cards() {
        let doc = new_doc();
        doc.get_map("meta").insert("kind", KIND).unwrap();
        let cells = doc.get_map("cells");
        let c = cells.insert_container("c1", LoroMap::new()).unwrap();
        c.insert("x", 10.0).unwrap();
        c.insert("y", 20.0).unwrap();
        c.insert("ord", 20.0).unwrap();
        c.insert("w", 300.0).unwrap();
        c.insert("kind", "code").unwrap();
        c.insert_container("text", LoroText::new())
            .unwrap()
            .insert(0, "fn t() {}\n")
            .unwrap();
        let bytes = doc.export(ExportMode::Snapshot).unwrap();

        let mut page = Page::load(&bytes).unwrap();
        let cards = page.cards();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].id, "c1");
        assert_eq!(cards[0].kind, "code");
        assert_eq!(cards[0].text, "fn t() {}\n");
        assert!(page.source().unwrap().contains("fn t()"));

        let mut page2 = Page::load(&page.save()).unwrap();
        assert_eq!(page2.cards().len(), 1);
    }

    /// Two peers re-stacking concurrently merge into both peers' pushes
    ///, the list carries duplicates; `layer_order` must not.
    #[test]
    fn concurrent_set_layer_order_reads_back_unique() {
        let mut a = Page::new().unwrap();
        let mut b = Page::load(&a.save()).unwrap();
        a.set_layer_order(&["canvas".into(), "plate:x".into()])
            .unwrap();
        b.set_layer_order(&["plate:x".into(), "canvas".into()])
            .unwrap();
        a.import_update(&b.export_since(None).unwrap()).unwrap();
        let order = a.layer_order();
        let mut uniq = order.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(order.len(), uniq.len(), "{order:?}");
        assert_eq!(uniq, ["canvas", "plate:x"]);
    }

    /// A room kick: the host imports a presenter's edit, then reverts to
    /// the pre-import version. A viewer that receives the edit and the
    /// revert in one update never shows the edit, and later syncs stay
    /// incremental on top of it.
    #[test]
    fn revert_to_vv_erases_a_presenter_edit_for_everyone() {
        let mut host = Page::new().unwrap();
        let mut viewer = Page::empty().unwrap();
        viewer
            .import_update(&host.export_since(None).unwrap())
            .unwrap();
        let safe = host.vv_bytes();
        let before = host.cards().len();

        let mut presenter = Page::load(&host.save()).unwrap();
        presenter
            .add_card(10.0, 10.0, 200.0, "code", "something awful")
            .unwrap();
        let theirs = presenter.export_since(Page::vv_from_bytes(&safe)).unwrap();
        host.import_update(&theirs).unwrap();
        assert_eq!(host.cards().len(), before + 1);

        assert!(host.has_ops_beyond(&safe));
        let now = host.vv_bytes();
        assert!(!host.has_ops_beyond(&now));
        host.revert_to_vv(&safe).unwrap();
        assert_eq!(host.cards().len(), before);

        // The broadcast delay's catch-up: edit + inverse in one frame.
        let vv = viewer.vv_bytes();
        viewer
            .import_update(&host.export_since(Page::vv_from_bytes(&vv)).unwrap())
            .unwrap();
        assert_eq!(viewer.cards().len(), before);
        assert!(!viewer.cards().iter().any(|c| c.text.contains("awful")));

        // The presenter merging back also converges on the revert.
        let vv = presenter.vv_bytes();
        presenter
            .import_update(&host.export_since(Page::vv_from_bytes(&vv)).unwrap())
            .unwrap();
        assert_eq!(presenter.cards().len(), before);
    }

    /// "Delete history": text that was written and then deleted is in the
    /// full history but absent after a trim (and from a state-only
    /// export); the page's current content survives, and a peer holding
    /// the old full history still syncs both ways afterwards.
    #[test]
    fn trim_history_forgets_deleted_text_and_keeps_syncing() {
        let mut page = Page::new().unwrap();
        let id = page
            .add_card(0.0, 0.0, 200.0, "code", "let password = \"hunter2\";")
            .unwrap();
        page.add_card(0.0, 100.0, 200.0, "code", "fn keep() {}")
            .unwrap();
        let mut old_peer = Page::load(&page.save()).unwrap();
        page.delete_card(&id).unwrap();
        let everything = |p: &mut Page| p.debug_ops_since(&[]);
        assert!(
            everything(&mut page).contains("hunter2"),
            "full history still has it"
        );
        let state_only = page.export_state_only().unwrap();
        let mut visitor = Page::bare();
        visitor.import_update(&state_only).unwrap();
        assert!(
            !everything(&mut visitor).contains("hunter2"),
            "a state-only visitor never gets it"
        );
        page.trim_history().unwrap();
        assert!(
            !everything(&mut page).contains("hunter2"),
            "trimmed history forgets it"
        );
        assert!(page.cards().iter().any(|c| c.text.contains("keep")));
        assert!(!page.cards().iter().any(|c| c.text.contains("hunter2")));
        // Syncing with a peer that has the old history, both directions.
        let vv = old_peer.vv_bytes();
        old_peer
            .import_update(&page.export_since(Page::vv_from_bytes(&vv)).unwrap())
            .unwrap();
        assert!(
            !old_peer.cards().iter().any(|c| c.text.contains("hunter2")),
            "the delete reaches them"
        );
        old_peer
            .add_card(0.0, 200.0, 200.0, "code", "fn from_old_peer() {}")
            .unwrap();
        let mine = page.vv_bytes();
        page.import_update(&old_peer.export_since(Page::vv_from_bytes(&mine)).unwrap())
            .unwrap();
        assert!(page
            .cards()
            .iter()
            .any(|c| c.text.contains("from_old_peer")));
        // A save after trimming holds no trace either.
        let reloaded = Page::load(&page.save()).unwrap();
        let mut reloaded = reloaded;
        assert!(!everything(&mut reloaded).contains("hunter2"));
    }

    /// `literate_seal::authorship::peer_of` pins the same vector.
    #[test]
    fn peer_of_matches_the_seal_crate() {
        assert_eq!(super::peer_of("device", b"nonce"), 16550616655178471620);
    }

    /// A push of one's own peers leaves a collaborator's ops out, even
    /// ones the host hasn't seen.
    #[test]
    fn export_own_since_carries_only_own_peers() {
        let mut a = Page::new().unwrap();
        a.set_peer_id(11).unwrap();
        a.add_card(0.0, 0.0, 100.0, "code", "a's card").unwrap();
        let mut b = Page::new().unwrap();
        b.set_peer_id(22).unwrap();
        b.import_update(&a.export_since(None).unwrap()).unwrap();
        b.add_card(0.0, 50.0, 100.0, "code", "b's card").unwrap();
        let mine = b.export_own_since(&[], &[22]).unwrap();
        let peers: Vec<u64> = Page::blob_peers(&mine)
            .unwrap()
            .iter()
            .map(|(p, _, _)| *p)
            .collect();
        assert_eq!(peers, vec![22]);
    }

    /// The per-peer minimum: a peer one side lacks is absent.
    #[test]
    fn vv_meet_takes_the_lower_counter_of_each_peer() {
        let mut a = Page::new().unwrap();
        a.set_peer_id(11).unwrap();
        for i in 0..3 {
            a.add_card(0.0, 40.0 * i as f64, 100.0, "code", "a").unwrap();
        }
        let a3 = a.vv_bytes();
        a.add_card(0.0, 200.0, 100.0, "code", "a").unwrap();
        let mut b = Page::new().unwrap();
        b.set_peer_id(22).unwrap();
        b.import_update(&a.export_since(None).unwrap()).unwrap();
        b.add_card(0.0, 0.0, 100.0, "code", "b").unwrap();
        let both = b.vv_bytes();
        let meet = Page::vv_meet(&a3, &both).unwrap();
        assert_eq!(meet, Page::vv_meet(&both, &a3).unwrap());
        // peer 11 at a3's counter, peer 22 absent (a3 lacks it)
        assert!(Page::vv_missing(&meet, &a3).unwrap().is_empty());
        assert!(Page::vv_missing(&a3, &meet).unwrap().is_empty());
        assert!(Page::vv_meet(&[], &both).unwrap() == Page::vv_meet(&[], &[]).unwrap());
    }

    /// The trim after a rebuild (chaos run 25, devlog-durability-2026-12-09).
    /// The known version names ops of peer 11 that the rebuilt copy lacks,
    /// and the copy holds ops of its own peer 33 that were never pushed.
    /// Setting known to the copy's version took those in as sent, so
    /// every later push started past them and the host never got them.
    /// The meet keeps them out of known, and the next push carries them.
    // r[verify sync.fork.trim]
    #[test]
    fn a_trimmed_known_never_takes_in_unpushed_local_ops() {
        let mut writer = Page::new().unwrap();
        writer.set_peer_id(11).unwrap();
        writer.add_card(0.0, 0.0, 100.0, "code", "kept in the log").unwrap();
        let log = writer.export_since(None).unwrap();
        writer.add_card(0.0, 50.0, 100.0, "code", "compacted away").unwrap();
        let known = writer.vv_bytes(); // names both of peer 11's cards
        let mut copy = Page::bare();
        copy.set_peer_id(33).unwrap();
        copy.import_update(&log).unwrap();
        copy.add_card(0.0, 100.0, 100.0, "code", "local, not pushed").unwrap();
        assert!(!Page::vv_missing(&copy.vv_bytes(), &known).unwrap().is_empty(), "the copy is behind known");
        let pushed = |k: &[u8], copy: &mut Page| {
            let d = copy.export_own_since(k, &[33]).unwrap();
            Page::blob_peers(&d).unwrap().iter().any(|(p, _, _)| *p == 33)
        };
        // the old trim: known := the copy's version
        assert!(!pushed(&copy.vv_bytes(), &mut copy), "the old trim pushes nothing of peer 33");
        // the trim now: the meet
        let trimmed = Page::vv_meet(&known, &copy.vv_bytes()).unwrap();
        assert!(Page::vv_missing(&copy.vv_bytes(), &trimmed).unwrap().is_empty(), "no longer behind");
        assert!(pushed(&trimmed, &mut copy), "the next push carries peer 33's op");
    }

    /// A member doc pinned before its first commit converges: every op
    /// it authors is claimable, so its own-peers-only delta's deps are
    /// all in the delta or already on the owner.
    #[test]
    fn member_delta_pinned_before_seed_converges() {
        let mut owner = Page::new().unwrap();
        owner.set_peer_id(11).unwrap();
        owner.add_card(0.0, 0.0, 100.0, "code", "owner's card").unwrap();
        let boot = owner.export_since(None).unwrap();

        let mut member = Page::bare();
        member.set_peer_id(22).unwrap();
        member.import_update(&boot).unwrap();
        member
            .add_card(0.0, 50.0, 100.0, "code", "member's card")
            .unwrap();
        let d = member.export_own_since(&[], &[22]).unwrap();
        let st = owner.import_update_status(&d).unwrap();
        assert!(st.pending.is_none(), "member delta must not pend: {st:?}");
        assert_eq!(owner.cards().len(), member.cards().len());
    }

    /// The seeded-before-pin path `Page::new` forces: ~750 seed ops
    /// commit under a random peer `pin_author` never records, the next
    /// write deps on them, and the member's delta parks pending on every
    /// replica — the market-page fork.
    #[test]
    fn member_delta_seeded_before_pin_stalls() {
        let mut owner = Page::new().unwrap();
        owner.set_peer_id(11).unwrap();
        owner.add_card(0.0, 0.0, 100.0, "code", "owner's card").unwrap();
        let boot = owner.export_since(None).unwrap();

        let mut member = Page::new().unwrap();
        member.set_peer_id(22).unwrap();
        member.import_update(&boot).unwrap();
        member
            .add_card(0.0, 50.0, 100.0, "code", "member's card")
            .unwrap();
        let d = member.export_own_since(&[], &[22]).unwrap();
        let st = owner.import_update_status(&d).unwrap();
        assert!(
            st.pending.is_some(),
            "a delta depending on unclaimable seed ops must stall"
        );
    }

    /// A presenter's update names exactly its own peer and op range, and
    /// a doc's vv reports how far it has seen each peer.
    #[test]
    fn blob_peers_reads_an_updates_authors() {
        let mut host = Page::new().unwrap();
        let host_peers = host.vv_counters();
        let mut presenter = Page::load(&host.save()).unwrap();
        presenter
            .add_card(0.0, 0.0, 100.0, "code", "fn x() {}")
            .unwrap();
        let base = host.vv_bytes();
        let upd = presenter.export_since(Page::vv_from_bytes(&base)).unwrap();
        let peers = Page::blob_peers(&upd).unwrap();
        assert_eq!(peers.len(), 1, "{peers:?}");
        let (peer, start, end) = peers[0];
        assert!(
            !host_peers.iter().any(|(p, _)| *p == peer),
            "the presenter's peer is new to the host"
        );
        assert_eq!(start, 0);
        assert!(end > 0);
        host.import_update(&upd).unwrap();
        assert!(host
            .vv_counters()
            .iter()
            .any(|(p, c)| *p == peer && *c == end));
    }

    /// The oplog IS the tape: commits past the burst gap start a new
    /// chunk with the real time delta, and replaying the chunks in order
    /// rebuilds the same cards on a bare doc.
    #[test]
    fn tape_chunks_group_by_commit_gap_and_replay() {
        let mut page = Page::bare();
        page.doc.get_map("meta").insert("kind", KIND).unwrap();
        page.doc.commit();
        // Read the real wall timestamp of the first commit, injected
        // timestamps clamp non-decreasing, so the test's clock starts here.
        let t0 = page
            .doc
            .oplog_frontiers()
            .iter()
            .next()
            .and_then(|id| page.doc.get_change(id))
            .map(|m| m.timestamp)
            .unwrap_or(0);
        for (ts, y, src) in [
            (t0 + 600, 100.0, "fn a() {}"),
            (t0 + 700, 200.0, "fn b() {}"),
            (t0 + 3000, 300.0, "fn c() {}"),
        ] {
            page.doc.set_next_commit_timestamp(ts);
            page.add_card(0.0, y, 100.0, "code", src).unwrap();
            page.doc.commit();
        }

        // gap=300 → [meta commit] [a,b] [c]
        let chunks = page.tape_chunks(300).unwrap();
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].0, 0);
        assert_eq!(chunks[1].0, 600);
        assert_eq!(chunks[2].0, 2300);

        let mut replay = Page::bare();
        for (_, bytes) in &chunks {
            replay.import_update(bytes).unwrap();
        }
        for t in ["fn a() {}", "fn b() {}", "fn c() {}"] {
            assert!(
                replay.cards().iter().any(|c| c.text.contains(t)),
                "missing {t}"
            );
        }
    }

    /// Pages written before timestamp recording (every change at ts 0)
    /// still produce a tape, fixed windows with synthetic pacing.
    #[test]
    fn tape_chunks_untimed_history_gets_synthetic_pacing() {
        let mut page = Page::bare();
        page.doc.set_record_timestamp(false);
        // ts=0 everywhere merges every consecutive commit even at
        // interval 0 (0-0<=0), a fully negative interval keeps the
        // changes distinct like an imported multi-peer history would.
        page.doc.set_change_merge_interval(-1);
        for i in 0..30 {
            page.add_card(0.0, i as f64, 100.0, "code", "fn x() {}")
                .unwrap();
            page.doc.commit();
        }
        let chunks = page.tape_chunks(300).unwrap();
        // 31 untimed changes / 24 per window → 2 chunks.
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].0, 0);
        assert_eq!(chunks[1].0, 100);
        let mut replay = Page::bare();
        for (_, bytes) in &chunks {
            replay.import_update(bytes).unwrap();
        }
        assert_eq!(replay.cards().len(), 30);
    }

    /// A share tape shallow-bases at `vv`: chunk 0 rebuilds the state at
    /// the fork point on a bare doc, later chunks carry only the ops
    /// past it, still burst-timed by commit gaps.
    #[test]
    fn tape_chunks_since_bases_at_vv_and_paces_new_ops() {
        let mut page = Page::bare();
        page.doc.get_map("meta").insert("kind", KIND).unwrap();
        page.doc.commit();
        let t0 = page
            .doc
            .oplog_frontiers()
            .iter()
            .next()
            .and_then(|id| page.doc.get_change(id))
            .map(|m| m.timestamp)
            .unwrap_or(0);
        page.doc.set_next_commit_timestamp(t0 + 100);
        page.add_card(0.0, 10.0, 100.0, "code", "fn old() {}")
            .unwrap();
        page.doc.commit();
        let vv = page.vv_bytes();

        // Edits past the fork point, a quick pair in one burst, then a
        // lone straggler.
        for (ts, src) in [
            (t0 + 800, "fn new_a() {}"),
            (t0 + 900, "fn new_b() {}"),
            (t0 + 4000, "fn new_c() {}"),
        ] {
            page.doc.set_next_commit_timestamp(ts);
            page.add_card(0.0, 60.0, 100.0, "code", src).unwrap();
            page.doc.commit();
        }

        // [state at vv] [new_a, new_b] [new_c]
        let chunks = page.tape_chunks_since(&vv, 300).unwrap();
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].0, 0);
        // The straggler's dt is the gap since the pair's burst. 3100
        // or 3200 depending on whether the pair merged into one change.
        assert!(chunks[2].0 >= 3000, "{}", chunks[2].0);

        // The base alone lands the old card but none of the new work.
        let mut base = Page::bare();
        base.import_update(&chunks[0].1).unwrap();
        assert!(base.cards().iter().any(|c| c.text.contains("fn old()")));
        assert!(!base.cards().iter().any(|c| c.text.contains("fn new")));

        let mut replay = Page::bare();
        for (_, bytes) in &chunks {
            replay.import_update(bytes).unwrap();
        }
        for t in [
            "fn old() {}",
            "fn new_a() {}",
            "fn new_b() {}",
            "fn new_c() {}",
        ] {
            assert!(
                replay.cards().iter().any(|c| c.text.contains(t)),
                "missing {t}"
            );
        }
    }

    #[test]
    fn new_page_has_canvas_and_default_source() {
        let mut page = Page::new().unwrap();
        let mut ids = page.layer_ids().unwrap();
        ids.sort();
        assert_eq!(ids, vec!["canvas".to_string()]);
        assert_eq!(page.layer_count(), 1);
        assert!(page.layer_role("canvas").is_err()); // role-less ink
        assert!(page.source().unwrap().contains("fn square"));
        assert_eq!(page.name().unwrap(), DEFAULT_NAME);
        assert_eq!(page.title(), "square");
        assert_eq!(source_heading("// square\n\nfn x() {}\n"), Some("square"));
        assert_eq!(source_heading("fn x() {}\n"), None);
        assert!(!page.source_is_blank());
        assert!(!page.has_ink());
        assert_eq!(page.checks().unwrap().len(), 2);
        assert_eq!(page.checks_for(Some("twice")).len(), 0);
        assert_eq!(page.check_count(), 2);
        assert!(page.has_checks());
        assert!(page.counts_overlay().contains("checks    2"));
        assert!(page.counts_overlay().contains("lines     "));
        assert!(page.source_line_count() > 1);
        assert!(page.checks_overlay().contains("square(0)"));
        assert!(page.checks_overlay_for(Some("twice")).contains("none"));
        assert_eq!(page.pen().unwrap(), Pen::Comment);
        assert_eq!(Page::peek_kind(&page.save()).as_deref(), Some(KIND));
        assert!(Page::is_page(&page.save()));
        let dir = std::env::temp_dir().join(format!("lit-kind-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("page.loro");
        page.save_file(&path).unwrap();
        assert_eq!(Page::peek_kind_file(&path).as_deref(), Some(KIND));
        std::fs::remove_dir_all(dir).ok();
        assert_eq!(Page::peek_kind(&[0, 1, 2, 3]), None);
    }

    #[test]
    fn save_load_round_trips_source_and_strokes() {
        let mut page = Page::new().unwrap();
        page.set_pen(Pen::Code).unwrap();
        let handle = page
            .start_stroke(Pen::Code, &Ink::from_pen(Pen::Code))
            .unwrap();
        page.push_point(
            &handle,
            Point {
                x: 10.0,
                y: 20.0,
                pressure: 0.5,
                time_ms: 16.0,
                ..Point::default()
            },
        )
        .unwrap();
        page.splice_source(page.source_len().unwrap(), 0, "\n// hi\n")
            .unwrap();

        let bytes = page.save();
        let loaded = Page::load(&bytes).unwrap();
        assert_eq!(loaded.pen().unwrap(), Pen::Code);
        assert!(loaded.source().unwrap().contains("// hi"));
        let strokes = loaded.strokes().unwrap();
        assert_eq!(strokes.len(), 1);
        assert_eq!(loaded.stroke_count(), 1);
        assert!(loaded.has_ink());
        assert_eq!(strokes[0].layer, "code");
        assert_eq!(strokes[0].color, Pen::Code.color());
        assert_eq!(strokes[0].brush, "Ink Pen");
        assert!(!strokes[0].erase);
        assert_eq!(strokes[0].points[0].x, 10.0);
        assert_eq!(strokes[0].points[0].pressure, 0.5);
    }

    #[test]
    fn stroke_keeps_the_painted_color_not_the_pen_default() {
        let mut page = Page::new().unwrap();
        let gold = [0.95, 0.78, 0.22, 1.0];
        let ink = Ink {
            color: gold,
            brush: "Charcoal".into(),
            size: 0.4,
            erase: false,
        };
        page.start_stroke(Pen::Comment, &ink).unwrap();
        let stroke = &page.strokes().unwrap()[0];
        assert_eq!(stroke.color, gold);
        assert_eq!(stroke.brush, "Charcoal");
        assert!((stroke.size - 0.4).abs() < 0.001);
        assert_ne!(stroke.color, Pen::Comment.color());
    }

    // r[verify ink.brush-settings]
    // r[verify ink.clone-source]
    // r[verify ink.stroke-edit]
    // r[verify ink.seed]
    #[test]
    fn stroke_keeps_its_brush_settings_and_an_edit_replaces_them() {
        let mut page = Page::new().unwrap();
        let h = page.start_stroke_on("canvas", &Ink::from_pen(Pen::Comment)).unwrap();
        page.push_point(&h, Point { x: 1.0, y: 2.0, pressure: 0.5, ..Point::default() }).unwrap();
        // a stroke without settings reads back with none
        assert!(page.strokes().unwrap()[0].style.is_empty());
        let style = BrushStyle {
            settings: vec![("cycle.value".into(), 120.0), ("paint.opacity".into(), 0.5)],
            clone_source: Some([30.0, 40.0]),
            color_map: None,
            seed: Some(0xDEAD_BEEF),
            jitter: Some([30.0, 0.1, 0.2]),
            panel: Some(vec![[0.0, 0.0], [100.0, 0.0], [100.0, 50.0], [0.0, 50.0]]),
        };
        assert!(page.set_stroke_style(&h.id, &style).unwrap());
        assert_eq!(page.strokes().unwrap()[0].style, style);
        // the layer scale moves the clone source with the points
        page.scale_layer_ink("canvas", 2.0, 0.5).unwrap();
        assert_eq!(page.strokes().unwrap()[0].style.clone_source, Some([60.0, 20.0]));
        // r[verify comic.panels.clip] and the panel clip with them
        assert_eq!(page.strokes().unwrap()[0].style.panel, Some(vec![[0.0, 0.0], [200.0, 0.0], [200.0, 25.0], [0.0, 25.0]]));
        let id = page.strokes().unwrap()[0].id.clone();
        page.xf_strokes(&[id], [1.0, 0.0, 0.0, 1.0, 10.0, 5.0]).unwrap();
        assert_eq!(page.strokes().unwrap()[0].style.panel.as_ref().unwrap()[1], [210.0, 5.0]);
        // an edit gives the stroke the pen as it is now and keeps its points
        let ink = Ink { color: [0.1, 0.2, 0.3, 1.0], brush: "Rainbow".into(), size: 0.3, erase: false };
        let plain = BrushStyle { settings: vec![("paint.opacity".into(), 0.25)], ..BrushStyle::default() };
        assert!(page.restyle_stroke(&h.id, &ink, &plain).unwrap());
        let s = &page.strokes().unwrap()[0];
        assert_eq!((s.brush.as_str(), s.color, s.style.clone()), ("Rainbow", ink.color, plain.clone()));
        assert_eq!(s.points.len(), 1);
        // back to the defaults: nothing left to read
        assert!(page.set_stroke_style(&h.id, &BrushStyle::default()).unwrap());
        assert!(page.strokes().unwrap()[0].style.is_empty());
        assert!(!page.restyle_stroke("nope", &ink, &plain).unwrap());
    }

    // r[verify ink.gradient-stroke]
    #[test]
    fn a_gradient_stroke_keeps_its_stops_through_save_scale_and_restyle() {
        let mut page = Page::new().unwrap();
        let h = page.start_stroke_on("canvas", &Ink::from_pen(Pen::Comment)).unwrap();
        page.push_point(&h, Point { x: 1.0, y: 2.0, pressure: 0.5, ..Point::default() }).unwrap();
        let cm = ColorMap {
            stops: vec![(0.0, [1.0, 0.0, 0.0, 1.0]), (0.5, [0.0, 1.0, 0.0, 1.0]), (1.0, [0.0, 0.0, 1.0, 1.0])],
            by: "distance".into(),
            period: 300.0,
            mirror: true,
            space: "oklab".into(),
        };
        let style = BrushStyle { color_map: Some(cm.clone()), ..BrushStyle::default() };
        assert!(!style.is_empty());
        assert!(page.set_stroke_style(&h.id, &style).unwrap());
        let loaded = Page::load(&page.save()).unwrap();
        assert_eq!(loaded.strokes().unwrap()[0].style.color_map, Some(cm.clone()));
        // a layer scale scales the pass length with the points
        page.scale_layer_ink("canvas", 2.0, 2.0).unwrap();
        assert_eq!(page.strokes().unwrap()[0].style.color_map.as_ref().map(|c| c.period), Some(600.0));
        // a restyle to one colour drops the stops
        let ink = Ink::from_pen(Pen::Comment);
        assert!(page.restyle_stroke(&h.id, &ink, &BrushStyle::default()).unwrap());
        assert_eq!(page.strokes().unwrap()[0].style.color_map, None);
    }

    #[test]
    fn save_file_appends_until_compact() {
        let dir = std::env::temp_dir().join(format!("lit-inc-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("page.loro");
        let mut page = Page::new().unwrap();
        page.save_file(&path).unwrap();
        let first = std::fs::metadata(&path).unwrap().len();
        page.splice_source(page.source_len().unwrap(), 0, "\n// kept\n")
            .unwrap();
        page.save_file(&path).unwrap();
        let second = std::fs::metadata(&path).unwrap().len();
        assert!(second > first, "incremental save should grow the file");
        let loaded = Page::load_file(&path).unwrap();
        assert!(loaded.source().unwrap().contains("// kept"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    /// A page whose history was trimmed persists a shallow base; the
    /// autosave tail then appends update frames. Loading base + tail
    /// must give the page back (it came back as a kind-less doc:
    /// `import_batch` with a shallow snapshot first lost the state).
    // r[verify edittape.forget]
    #[test]
    fn trimmed_base_plus_tail_frames_load() {
        let mut page = Page::empty().unwrap();
        page.set_name("trimmed").unwrap();
        let id = page
            .add_card(48.0, 72.0, 720.0, "code", "fn f() -> int { 1 }")
            .unwrap();
        page.delete_card(&id).unwrap();
        page.trim_history().unwrap();
        let base = page.persist_full();
        assert!(Page::load(&base).is_ok(), "the shallow base alone loads");
        page.add_card(48.0, 72.0, 720.0, "prose", "hello").unwrap();
        let tail = page
            .persist_delta()
            .expect("a delta after the full persist");
        let bytes = Page::frame_all(&[&base, &tail]);
        let back = Page::load(&bytes).unwrap_or_else(|e| panic!("base + tail: {e}"));
        assert_eq!(back.name().unwrap(), "trimmed");
        assert_eq!(back.cards().len(), 1, "the tail frame's card is there");
    }

    fn unframe_tolerates_only_a_torn_tail_and_load_file_truncates_it() {
        let dir = std::env::temp_dir().join(format!("lit-torn-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("page.loro");
        let mut page = Page::new().unwrap();
        page.save_file(&path).unwrap();
        page.splice_source(page.source_len().unwrap(), 0, "\n// second\n")
            .unwrap();
        page.save_file(&path).unwrap();
        let good = std::fs::read(&path).unwrap();
        // a crash mid-append: a frame header claiming more than follows
        let mut torn = good.clone();
        torn.extend_from_slice(&(1_000u32).to_le_bytes());
        torn.extend_from_slice(b"loro-partial");
        assert!(Page::load(&torn).is_err(), "in-memory bytes stay strict");
        std::fs::write(&path, &torn).unwrap();
        let mut back = Page::load_file(&path).unwrap();
        assert!(back.source().unwrap().contains("// second"));
        assert_eq!(std::fs::read(&path).unwrap(), good, "torn tail truncated");
        // appends after the repair land on a clean boundary
        back.splice_source(back.source_len().unwrap(), 0, "// third\n")
            .unwrap();
        back.save_file(&path).unwrap();
        assert!(Page::load_file(&path)
            .unwrap()
            .source()
            .unwrap()
            .contains("// third"));
        // a header whose length overflows any offset sum is just a torn tail
        let mut huge = good.clone();
        huge.extend_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(unframe_prefix(&huge).unwrap().1, good.len());
        assert!(unframe(&huge).is_err());
        assert!(unframe(&u32::MAX.to_le_bytes()).is_err());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_failed_append_keeps_its_ops_for_the_next_save() {
        let dir = std::env::temp_dir().join(format!("lit-fail-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("page.loro");
        let mut page = Page::new().unwrap();
        page.save_file(&path).unwrap();
        page.splice_source(page.source_len().unwrap(), 0, "\n// lost?\n")
            .unwrap();
        // Root can write a read-only file. A directory refuses an append
        // even for root. Restore the original snapshot before retrying.
        let original = dir.join("original");
        std::fs::rename(&path, &original).unwrap();
        std::fs::create_dir(&path).unwrap();
        let saved = page.saved_vv.clone();
        assert!(page.save_file(&path).is_err());
        assert_eq!(page.saved_vv, saved);
        std::fs::remove_dir(&path).unwrap();
        std::fs::rename(&original, &path).unwrap();
        page.save_file(&path).unwrap();
        assert!(Page::load_file(&path)
            .unwrap()
            .source()
            .unwrap()
            .contains("// lost?"));
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "no temp files left: {names:?}");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn undo_save_rewrites_the_file_without_the_undone_stroke() {
        let dir = std::env::temp_dir().join(format!("lit-undo-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("page.loro");
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        page.save_file(&path).unwrap();
        hist.checkpoint(&mut page);
        page.start_stroke(Pen::Comment, &Ink::from_pen(Pen::Comment))
            .unwrap();
        page.save_file(&path).unwrap();
        assert_eq!(Page::load_file(&path).unwrap().stroke_count(), 1);
        hist.undo(&mut page).unwrap();
        page.save_file(&path).unwrap();
        assert_eq!(Page::load_file(&path).unwrap().stroke_count(), 0);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn concurrent_source_edits_merge() {
        let mut a = Page::new().unwrap();
        let len = a.source_len().unwrap();
        let mut b = Page::load(&a.save()).unwrap();
        a.splice_source(len, 0, "\n// from a\n").unwrap();
        b.splice_source(b.source_len().unwrap(), 0, "\n// from b\n")
            .unwrap();
        a.merge(&mut b).unwrap();
        let src = a.source().unwrap();
        assert!(src.contains("// from a"), "{src}");
        assert!(src.contains("// from b"), "{src}");
    }

    #[test]
    fn concurrent_strokes_append() {
        let mut a = Page::new().unwrap();
        let mut b = Page::load(&a.save()).unwrap();
        a.start_stroke(Pen::Comment, &Ink::from_pen(Pen::Comment))
            .unwrap();
        b.start_stroke(Pen::Code, &Ink::from_pen(Pen::Code))
            .unwrap();
        a.merge(&mut b).unwrap();
        assert_eq!(a.strokes().unwrap().len(), 2);
        assert_eq!(a.stroke_count(), 2);
    }

    #[test]
    fn export_mim_is_the_source_without_the_envelope() {
        let page = Page::new().unwrap();
        let mim = page.export_mim().unwrap();
        assert!(mim.contains("fn square"));
        assert!(mim.starts_with("// square"));
        assert!(mim.contains("check square(0) == 0"));
        assert!(mim.ends_with('\n'));
        let mut page = Page::new().unwrap();
        page.replace_source("fn cube() { 1 }").unwrap();
        assert!(!page.source_is_blank());
        page.replace_source("  \n").unwrap();
        assert!(page.source_is_blank());
        page.replace_source("fn cube() { 1 }").unwrap();
        assert!(page.export_mim().unwrap().ends_with('\n'));
        let dir = std::env::temp_dir().join(format!("lit-srcpath-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mim = dir.join("x.mim");
        std::fs::write(&mim, "fn cube() {}\n").unwrap();
        assert!(Page::source_from_path(&mim).unwrap().contains("fn cube"));
        let am = dir.join("p.loro");
        page.save_file(&am).unwrap();
        assert!(Page::source_from_path(&am).unwrap().contains("fn cube"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn untitled_page_takes_its_title_from_the_first_comment() {
        let mut page = Page::with_name("untitled").unwrap();
        page.replace_source("// hello\nfn x() {}\n").unwrap();
        assert_eq!(page.name().unwrap(), "untitled");
        assert_eq!(page.title(), "hello");
        page.set_name("cube").unwrap();
        assert_eq!(page.title(), "cube");
    }

    #[test]
    fn heads_key_changes_after_an_edit() {
        let mut page = Page::new().unwrap();
        let a = page.heads_key();
        assert!(!a.is_empty());
        assert_eq!(a, page.heads_key());
        page.splice_source(page.source_len().unwrap(), 0, "nope")
            .unwrap();
        let b = page.heads_key();
        assert_ne!(a, b);
        assert!(!b.contains('/'));
    }

    fn ink_on(page: &mut Page, layer: &str, color: [f32; 4], pts: &[(f64, f64)]) -> String {
        let ink = Ink { color, brush: "Ink Pen".into(), size: 0.1, erase: false };
        let h = page.start_stroke_on(layer, &ink).unwrap();
        for &(x, y) in pts {
            page.push_point(&h, Point { x, y, pressure: 0.5, ..Point::default() }).unwrap();
        }
        h.id
    }

    // r[verify ink.layer.blend]
    #[test]
    fn layer_blend_and_opacity_are_stored_on_the_layer() {
        let mut page = Page::new().unwrap();
        assert_eq!(page.layer_blend("canvas"), "normal");
        assert_eq!(page.layer_opacity("canvas"), 1.0);
        page.set_layer_blend("canvas", "multiply").unwrap();
        page.set_layer_opacity("canvas", 1.7).unwrap();
        let loaded = Page::load(&page.save()).unwrap();
        assert_eq!(loaded.layer_blend("canvas"), "multiply");
        assert_eq!(loaded.layer_opacity("canvas"), 1.0, "opacity clamps to 0..1");
        page.set_layer_opacity("canvas", 0.4).unwrap();
        assert!((page.layer_opacity("canvas") - 0.4).abs() < 1e-9);
    }

    // r[verify ink.reference.fade]
    #[test]
    fn card_opacity_is_stored_on_the_card_and_full_strength_is_no_key() {
        let mut page = Page::new().unwrap();
        let id = page.add_card(40.0, 40.0, 480.0, "image", "ref\n").unwrap();
        assert_eq!(page.cards()[0].opacity, 1.0, "absent is full strength");
        page.set_card_opacity(&id, 0.35).unwrap();
        let loaded = Page::load(&page.save()).unwrap();
        assert!((loaded.cards()[0].opacity - 0.35).abs() < 1e-9);
        page.set_card_opacity(&id, -2.0).unwrap();
        assert_eq!(page.cards()[0].opacity, 0.0, "opacity clamps to 0..1");
        // back to full strength leaves the card as it was before any fade
        page.set_card_opacity(&id, 1.0).unwrap();
        assert_eq!(page.cards()[0].opacity, 1.0);
        assert!(val_at(&map_at(&page.cards_map(), &id).unwrap(), "opacity").is_none());
    }

    // r[verify ink.layer.mask]
    #[test]
    fn mask_strokes_live_beside_the_ink_and_bake_to_erasers() {
        let mut page = Page::new().unwrap();
        ink_on(&mut page, "canvas", [0.1, 0.1, 0.1, 1.0], &[(0.0, 0.0), (10.0, 0.0)]);
        assert_eq!(page.layer_mask_on("canvas"), None);
        page.set_layer_mask_on("canvas", Some(true)).unwrap();
        let key = Page::mask_key("canvas");
        ink_on(&mut page, &key, [0.0, 0.0, 0.0, 1.0], &[(5.0, 0.0)]);
        ink_on(&mut page, &key, [1.0, 1.0, 1.0, 1.0], &[(6.0, 0.0)]);
        // a later ink stroke: the baked eraser must still cover it
        ink_on(&mut page, "canvas", [0.1, 0.1, 0.1, 1.0], &[(5.0, 1.0)]);
        assert_eq!(page.layer_mask_on("canvas"), Some(true));
        page.scale_layer_ink("canvas", 2.0, 2.0).unwrap();
        let ss = page.strokes().unwrap();
        let mask: Vec<_> = ss.iter().filter(|s| s.layer == key).collect();
        assert_eq!(mask.len(), 2);
        assert_eq!(mask[0].points[0].x, 10.0, "the mask scales with its layer");
        let n = page.apply_layer_mask("canvas").unwrap();
        assert_eq!(n, 1, "only the dark stroke has an eraser form");
        assert_eq!(page.layer_mask_on("canvas"), None);
        let ss = page.strokes().unwrap();
        assert!(ss.iter().all(|s| s.layer == "canvas"));
        let last = ss.last().unwrap();
        assert!(last.erase && last.points[0].x == 10.0, "the eraser lands after all the ink");
        // removing a mask drops its strokes
        page.set_layer_mask_on("canvas", Some(false)).unwrap();
        ink_on(&mut page, &key, [0.0, 0.0, 0.0, 1.0], &[(1.0, 1.0)]);
        page.set_layer_mask_on("canvas", None).unwrap();
        assert!(page.strokes().unwrap().iter().all(|s| s.layer != key));
    }

    // r[verify ink.layer.filter]
    #[test]
    fn filter_layers_keep_their_pipeline_and_params() {
        let mut page = Page::new().unwrap();
        page.add_filter_layer("fx-1", "blur", "lens_blur", r#"{"radius":0.2}"#).unwrap();
        assert_eq!(page.layer_kind("fx-1"), "filter");
        assert_eq!(page.layer_kind("canvas"), "raster");
        page.set_filter_params("fx-1", r#"{"radius":0.5}"#).unwrap();
        assert!(page.set_filter_params("canvas", "{}").is_err());
        let loaded = Page::load(&page.save()).unwrap();
        assert_eq!(
            loaded.layer_filter("fx-1"),
            Some(("lens_blur".into(), r#"{"radius":0.5}"#.into()))
        );
        page.set_layer_order(&["fx-1".into(), "canvas".into()]).unwrap();
        page.remove_layer("fx-1").unwrap();
        assert!(page.layer_filter("fx-1").is_none());
        assert_eq!(page.layer_order(), vec!["canvas".to_string()]);
    }

    // r[verify ink.lasso]
    #[test]
    fn selected_strokes_move_scale_and_recolour() {
        let mut page = Page::new().unwrap();
        let a = ink_on(&mut page, "canvas", [0.1, 0.1, 0.1, 1.0], &[(1.0, 2.0), (3.0, 4.0)]);
        let b = ink_on(&mut page, "canvas", [0.1, 0.1, 0.1, 1.0], &[(9.0, 9.0)]);
        // scale ×2 then shift (5, 0)
        let n = page.xf_strokes(&[a.clone()], [2.0, 0.0, 0.0, 2.0, 5.0, 0.0]).unwrap();
        assert_eq!(n, 1);
        page.recolor_strokes(&[a.clone()], [1.0, 0.0, 0.0, 1.0]).unwrap();
        let ss = page.strokes().unwrap();
        let sa = ss.iter().find(|s| s.id == a).unwrap();
        let sb = ss.iter().find(|s| s.id == b).unwrap();
        assert_eq!((sa.points[0].x, sa.points[0].y), (7.0, 4.0));
        assert!((sa.size - 0.2).abs() < 1e-6, "size scales with the area");
        assert_eq!(sa.color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!((sb.points[0].x, sb.points[0].y), (9.0, 9.0), "unselected ink stays");
        let dup = page.duplicate_strokes(&[b.clone()], [1.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        let ss = page.strokes().unwrap();
        assert_eq!(ss.len(), 3);
        let sd = ss.last().unwrap();
        assert_eq!(sd.id, dup[0]);
        assert_ne!(sd.id, b);
        assert_eq!((sd.points[0].x, sd.points[0].y), (10.0, 10.0));
        assert_eq!(sd.color, sb.color);
    }

    #[test]
    fn layer_nudge_is_an_offset_not_rewritten_points() {
        let mut page = Page::new().unwrap();
        page.add_ink_layer("ink-2", "ink 2").unwrap();
        assert_eq!(page.layer_offset("canvas"), (0.0, 0.0));
        page.nudge_layer("canvas", 12.0, -4.0).unwrap();
        page.nudge_layer("canvas", 3.0, 1.0).unwrap();
        assert_eq!(page.layer_offset("canvas"), (15.0, -3.0));
        let loaded = Page::load(&page.save()).unwrap();
        assert_eq!(loaded.layer_offset("canvas"), (15.0, -3.0));
        assert_eq!(loaded.layer_offset("ink-2"), (0.0, 0.0));
    }

    #[test]
    fn layer_rotate_turns_the_offset_too() {
        let mut page = Page::new().unwrap();
        page.nudge_layer("canvas", 10.0, 0.0).unwrap();
        // A quarter-turn about the origin carries the offset (10, 0)
        // to (0, 10), the local→page map stays `R(p) + off`.
        page.rotate_layer("canvas", 90.0, 0.0, 0.0).unwrap();
        assert_eq!(page.layer_rot("canvas"), 90.0);
        let (ox, oy) = page.layer_offset("canvas");
        assert!((ox).abs() < 1e-9, "ox {ox}");
        assert!((oy - 10.0).abs() < 1e-9, "oy {oy}");
        // And a second turn lands at 180°, offset back at (-10, 0).
        page.rotate_layer("canvas", 90.0, 0.0, 0.0).unwrap();
        assert_eq!(page.layer_rot("canvas"), 180.0);
        let (ox, oy) = page.layer_offset("canvas");
        assert!((ox + 10.0).abs() < 1e-9, "ox {ox}");
        assert!((oy).abs() < 1e-9, "oy {oy}");
        let loaded = Page::load(&page.save()).unwrap();
        assert_eq!(loaded.layer_rot("canvas"), 180.0);
        assert!(page.rotate_layer("nope", 90.0, 0.0, 0.0).is_err());
    }

    #[test]
    fn card_rot_round_trips() {
        let mut page = Page::new().unwrap();
        let id = page.add_card(48.0, 72.0, 720.0, "code", "1").unwrap();
        assert_eq!(page.cards().iter().find(|c| c.id == id).unwrap().rot, 0.0);
        page.set_card_rot(&id, 15.0).unwrap();
        let loaded = Page::load(&page.save()).unwrap();
        assert_eq!(
            loaded.cards().iter().find(|c| c.id == id).unwrap().rot,
            15.0
        );
    }

    #[test]
    fn card_xf_round_trips_and_mirrors_rot() {
        let mut page = Page::new().unwrap();
        let id = page.add_card(48.0, 72.0, 720.0, "code", "1").unwrap();
        // Pure horizontal shear 30°: x' = x + tan30·y. `rot` mirrors the
        // polar angle, `atan2(b−c, a+d)`, which for a shear is
        // −atan(k/2), not 0 (the decomposition carries a real spin).
        let k = 30.0f64.to_radians().tan();
        let polar = (-k).atan2(2.0).to_degrees();
        page.set_card_xf(&id, [1.0, 0.0, k, 1.0]).unwrap();
        let c = page.cards().into_iter().find(|c| c.id == id).unwrap();
        assert_eq!(c.m, Some([1.0, 0.0, k, 1.0]));
        assert!(
            (c.rot - polar).abs() < 1e-9,
            "polar angle of a shear: {}",
            c.rot
        );
        let loaded = Page::load(&page.save()).unwrap();
        assert_eq!(
            loaded.cards().into_iter().find(|c| c.id == id).unwrap().m,
            Some([1.0, 0.0, k, 1.0])
        );
        // Rotating a skewed card composes the new angle into the matrix.
        page.set_card_rot(&id, 45.0).unwrap();
        let c = page.cards().into_iter().find(|c| c.id == id).unwrap();
        assert!((c.rot - 45.0).abs() < 1e-9, "rot {}", c.rot);
        let m = c.m.unwrap();
        assert!(
            (m[2] - k).abs() > 1e-9 || (m[0] - 1.0).abs() > 1e-9,
            "shear kept through rotate"
        );
    }

    #[test]
    fn skew_layer_shears_the_offset_too() {
        let mut page = Page::new().unwrap();
        page.nudge_layer("canvas", 10.0, 0.0).unwrap();
        // Shear 30° on x about the origin: the offset (10,0) sits on the
        // pivot row, so it stays; the matrix gains tan(30°).
        page.skew_layer("canvas", 30.0, 0.0, 0.0, 0.0).unwrap();
        let m = page.layer_xf("canvas");
        let k = 30.0f64.to_radians().tan();
        assert!((m[2] - k).abs() < 1e-9, "m21 {m:?}");
        let (ox, oy) = page.layer_offset("canvas");
        assert!((ox - 10.0).abs() < 1e-9 && oy.abs() < 1e-9, "off {ox},{oy}");
        // A second shear composes into the same matrix (K·K. 2k on
        // the off-diagonal).
        page.skew_layer("canvas", 30.0, 0.0, 0.0, 0.0).unwrap();
        let m = page.layer_xf("canvas");
        assert!((m[2] - 2.0 * k).abs() < 1e-9, "m21 {m:?}");
        // …rotate on top of the skew composes through the matrix path.
        // The offset rotates like a point; `layer_rot` stays the polar
        // angle of the resulting affine (rotation isn't additive under
        // shear, the mirror is `mat_angle`, not θ + Δ).
        page.rotate_layer("canvas", 90.0, 0.0, 0.0).unwrap();
        let m = page.layer_xf("canvas");
        let want = (m[1] - m[2]).atan2(m[0] + m[3]).to_degrees();
        assert!(
            (page.layer_rot("canvas") - want).abs() < 1e-9,
            "rot {}",
            page.layer_rot("canvas")
        );
        let (ox, oy) = page.layer_offset("canvas");
        assert!(
            ox.abs() < 1e-9 && (oy - 10.0).abs() < 1e-9,
            "off {ox},{oy} after rotate"
        );
        let loaded = Page::load(&page.save()).unwrap();
        assert!((loaded.layer_rot("canvas") - want).abs() < 1e-9);
        assert_eq!(loaded.layer_xf("canvas"), m);
    }

    #[test]
    fn add_ink_layer_registers_a_role_less_layer() {
        let mut page = Page::new().unwrap();
        page.add_ink_layer("ink-1", "ink 1").unwrap();
        assert!(page.add_ink_layer("ink-1", "dup").is_err());
        assert!(page.layer_ids().unwrap().contains(&"ink-1".to_string()));
        assert_eq!(page.layer_offset("ink-1"), (0.0, 0.0));
        assert!(page.layer_visible("ink-1"));
        assert!(page.layer_role("ink-1").is_err()); // not a Pen semantic
        let loaded = Page::load(&page.save()).unwrap();
        assert!(loaded.layer_ids().unwrap().contains(&"ink-1".to_string()));
    }

    #[test]
    fn view_and_layer_visible_round_trip() {
        let mut page = Page::new().unwrap();
        assert_eq!(page.view(), (0.0, 0.0, 1.0));
        page.add_ink_layer("ink-2", "ink 2").unwrap();
        assert!(page.layer_visible("canvas"));
        page.set_view(12.0, -40.0, 1.5).unwrap();
        page.set_layer_visible("canvas", false).unwrap();
        page.set_layer_mask("ink-2", &RasterTile::new("maskhash", 4.0, 8.0, 16, 16))
            .unwrap();
        let loaded = Page::load(&page.save()).unwrap();
        assert_eq!(loaded.view(), (12.0, -40.0, 1.5));
        assert!(!loaded.layer_visible("canvas"));
        assert!(loaded.layer_visible("ink-2"));
        let mask = loaded.layer_mask("ink-2");
        assert_eq!(mask.hash, "maskhash");
        assert_eq!(mask.w, 16);
    }

    #[test]
    fn media_clip_round_trips() {
        let mut page = Page::new().unwrap();
        let clip = Media::new("paste 1", "abc123", 40.0, 80.0, 16, 9);
        page.upsert_media(&clip).unwrap();
        page.set_media_pos(&clip.id, 100.0, 120.0).unwrap();
        page.set_media_visible(&clip.id, false).unwrap();
        let list = page.media().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].hash, "abc123");
        assert_eq!(list[0].x, 100.0);
        assert_eq!(list[0].y, 120.0);
        assert!(!list[0].visible);
        let blank = Media::layer("layer 1");
        page.upsert_media(&blank).unwrap();
        let loaded = Page::load(&page.save()).unwrap();
        let clips = loaded.media().unwrap();
        assert_eq!(clips.len(), 2);
        assert!(
            clips
                .iter()
                .any(|m| m.name == "layer 1" && m.hash.is_empty()),
            "{clips:?}"
        );
        assert!(
            clips
                .iter()
                .any(|m| m.name == "paste 1" && m.hash == "abc123" && !m.visible),
            "{clips:?}"
        );
        page.set_media_mask(&clip.id, &RasterTile::new("mh", 1.0, 2.0, 8, 8))
            .unwrap();
        assert_eq!(
            page.media()
                .unwrap()
                .iter()
                .find(|m| m.id == clip.id)
                .unwrap()
                .mask
                .hash,
            "mh"
        );
    }

    #[test]
    fn extra_layer_ink_is_strokes_not_a_new_blob() {
        let mut page = Page::new().unwrap();
        let clip = Media::new("paste 1", "abc123", 40.0, 80.0, 16, 9);
        page.upsert_media(&clip).unwrap();
        let handle = page
            .start_stroke_on(&clip.id, &Ink::from_pen(Pen::Comment))
            .unwrap();
        page.push_point(
            &handle,
            Point {
                x: 1.0,
                y: 2.0,
                pressure: 0.5,
                time_ms: 0.0,
                ..Point::default()
            },
        )
        .unwrap();
        assert_eq!(page.stroke_offset(&clip.id), (40.0, 80.0));
        page.set_media_pos(&clip.id, 100.0, 120.0).unwrap();
        let loaded = Page::load(&page.save()).unwrap();
        assert_eq!(loaded.stroke_offset(&clip.id), (100.0, 120.0));
        let strokes = loaded.strokes().unwrap();
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0].layer, clip.id);
        assert_eq!(strokes[0].points[0].x, 1.0);
        assert_eq!(strokes[0].points[0].y, 2.0);
        assert_eq!(loaded.media().unwrap()[0].hash, "abc123");
    }

    #[test]
    fn restore_replaces_the_live_document() {
        let mut page = Page::new().unwrap();
        let snap = page.save();
        page.splice_source(page.source_len().unwrap(), 0, "nope")
            .unwrap();
        page.restore(&snap).unwrap();
        assert!(!page.source().unwrap().contains("nope"));
        assert!(page.source().unwrap().contains("fn square"));
    }

    #[test]
    fn replace_source_swaps_the_whole_card() {
        let mut page = Page::new().unwrap();
        page.replace_source("fn cube(n: int) -> int { n * n * n }\n")
            .unwrap();
        assert!(page.source().unwrap().starts_with("fn cube"));
        assert!(!page.source().unwrap().contains("fn square"));
    }

    #[test]
    fn new_page_is_one_code_card_holding_the_source() {
        let page = Page::new().unwrap();
        let cards = page.cards();
        assert_eq!(cards.len(), 1);
        assert!(cards[0].is_code());
        assert_eq!(cards[0].x, CELL_X);
        assert_eq!(cards[0].text, DEFAULT_SOURCE);
        assert_eq!(page.source().unwrap(), DEFAULT_SOURCE);
    }

    #[test]
    fn source_concats_code_cards_in_spatial_order() {
        let mut page = Page::new().unwrap();
        page.replace_source("fn a() -> int { 1 }").unwrap();
        // Same y, further right → reads second.
        page.add_card(800.0, 72.0, 400.0, CELL_KIND_CODE, "fn b() -> int { 2 }")
            .unwrap();
        // Lower on the page → reads last even though it was added first.
        page.add_card(48.0, 900.0, 400.0, CELL_KIND_CODE, "fn c() -> int { 3 }")
            .unwrap();
        let src = page.source().unwrap();
        let a = src.find("fn a").unwrap();
        let b = src.find("fn b").unwrap();
        let c = src.find("fn c").unwrap();
        assert!(a < b && b < c, "{src}");
        assert!(src.contains("\n\nfn b"), "cards separated by a blank line");
    }

    #[test]
    fn prose_cards_never_reach_the_source() {
        let mut page = Page::new().unwrap();
        page.replace_source("fn a() -> int { 1 }").unwrap();
        page.add_card(800.0, 72.0, 300.0, CELL_KIND_PROSE, "= Notes\n*hi*")
            .unwrap();
        assert_eq!(page.cards().len(), 2);
        assert_eq!(page.code_cards().len(), 1);
        assert!(!page.source().unwrap().contains("Notes"));
    }

    #[test]
    fn splice_source_maps_concat_offsets_into_cards() {
        let mut page = Page::new().unwrap();
        page.replace_source("abc").unwrap();
        let id = page
            .add_card(48.0, 300.0, 400.0, CELL_KIND_CODE, "def")
            .unwrap();
        // concat: "abc" + "\n\n" + "def", splice at the last char of card 1.
        page.splice_source(3, 0, "X").unwrap();
        assert_eq!(page.source().unwrap(), "abcX\n\ndef");
        // Insert into card 2 via its global offset (start = 3 + 2).
        page.splice_source(6, 0, "Y").unwrap();
        assert_eq!(page.source().unwrap(), "abcX\n\nYdef");
        // Splice directly on a card by id.
        page.splice_card(&id, 0, 0, "Z").unwrap();
        assert_eq!(page.source().unwrap(), "abcX\n\nZYdef");
    }

    #[test]
    fn splice_source_delete_spans_the_separator() {
        let mut page = Page::new().unwrap();
        page.replace_source("abc").unwrap();
        page.add_card(48.0, 300.0, 400.0, CELL_KIND_CODE, "def")
            .unwrap();
        // concat "abc\n\ndef": delete "c\n\nde", last char of card 0, the
        // virtual separator, and the first two of card 1.
        page.splice_source(2, 5, "").unwrap();
        assert_eq!(page.source().unwrap(), "ab\n\nf");
        // Typing in the gap lands at the start of the following card.
        page.splice_source(3, 0, "!").unwrap();
        assert_eq!(page.source().unwrap(), "ab\n\n!f");
    }

    #[test]
    fn splice_card_full_rewrite_is_one_ranged_splice() {
        // A per-char splice path once cost ~25s to clear an ~8k-char
        // card and wedged the web e2e; the dodge was swapping the whole
        // text object. Loro's ranged splice is one delete op; the
        // wall-clock assert would catch a regression to per-char.
        let mut page = Page::new().unwrap();
        let id = page
            .add_card(48.0, 72.0, 720.0, CELL_KIND_CODE, &"x".repeat(8000))
            .unwrap();
        let t = std::time::Instant::now();
        page.splice_card(&id, 0, 8000, "// brand new\n").unwrap();
        assert!(
            t.elapsed().as_secs() < 10,
            "full rewrite took {:?}",
            t.elapsed()
        );
        let card = page.cards().into_iter().find(|c| c.id == id).unwrap();
        assert_eq!(card.text, "// brand new\n");
        // The splice round-trips through save/load.
        let loaded = Page::load(&page.save()).unwrap();
        assert_eq!(
            loaded
                .cards()
                .into_iter()
                .find(|c| c.id == id)
                .unwrap()
                .text,
            "// brand new\n"
        );
        // And a partial splice still edits in place.
        page.splice_card(&id, 0, 0, "!!").unwrap();
        assert_eq!(
            page.cards().into_iter().find(|c| c.id == id).unwrap().text,
            "!!// brand new\n"
        );
    }

    /// Two people rewrite the same card at once (a widget toggle, two
    /// sheet cells). The merge keeps both changes and never repeats the
    /// card's text.
    // r[verify page.splice.narrow]
    #[test]
    fn concurrent_whole_card_rewrites_do_not_double_the_text() {
        let text = |p: &Page, id: &str| p.cards().into_iter().find(|c| c.id == id).unwrap().text;
        let pair = |body: &str| {
            let mut a = Page::new().unwrap();
            a.set_peer_id(11).unwrap();
            let id = a.add_card(0.0, 0.0, 200.0, "widget", body).unwrap();
            let mut b = Page::load(&a.save()).unwrap();
            b.set_peer_id(22).unwrap();
            (a, b, id)
        };
        let sync = |a: &mut Page, b: &mut Page| {
            a.import_update(&b.export_since(None).unwrap()).unwrap();
            b.import_update(&a.export_since(None).unwrap()).unwrap();
        };
        let n = |s: &str| s.encode_utf16().count();

        // both tick the same box
        let body = "done\ncheck = false";
        let (mut a, mut b, id) = pair(body);
        a.splice_card(&id, 0, n(body), "done\ncheck = true").unwrap();
        b.splice_card(&id, 0, n(body), "done\ncheck = true").unwrap();
        sync(&mut a, &mut b);
        assert_eq!(text(&a, &id), text(&b, &id));
        assert_eq!(text(&a, &id).matches("done").count(), 1, "{:?}", text(&a, &id));
        assert!(text(&a, &id).starts_with("done\ncheck = "));
        let checkbox = crate::widgets::widget_spec(&text(&a, &id)).unwrap();
        assert_eq!(checkbox.field.unwrap().value, "true");

        // two fields of one form, one each: both land
        let form = "order\nform → orders\n  item: text = \"\"\n  qty: number 1..20 = 1";
        let (mut a, mut b, id) = pair(form);
        a.splice_card(&id, 0, n(form), &form.replace("text = \"\"", "text = \"tea\"")).unwrap();
        b.splice_card(&id, 0, n(form), &form.replace("= 1", "= 4")).unwrap();
        sync(&mut a, &mut b);
        let want = form.replace("text = \"\"", "text = \"tea\"").replace("= 1", "= 4");
        assert_eq!(text(&a, &id), want);
        assert_eq!(text(&b, &id), want);

        // one rewrites while the other types: the typing survives
        let code = "fn main() {\n    1\n}\n";
        let (mut a, mut b, id) = pair(code);
        a.splice_card(&id, 0, n(code), "fn main() {\n    2\n}\n").unwrap();
        b.splice_card(&id, n(code), 0, "// note\n").unwrap();
        sync(&mut a, &mut b);
        assert_eq!(text(&a, &id), "fn main() {\n    2\n}\n// note\n");

        // a rewrite to the same text writes nothing
        let (mut a, _b, id) = pair(body);
        let before = a.export_since(None).unwrap().len();
        a.splice_card(&id, 0, n(body), body).unwrap();
        assert_eq!(a.export_since(None).unwrap().len(), before);

        // astral chars and shared affixes keep the cut on char edges
        let s0 = "a\u{1F600}\u{1F600}b";
        let (mut a, _b, id) = pair(s0);
        a.splice_card(&id, 0, n(s0), "a\u{1F600}b").unwrap();
        assert_eq!(text(&a, &id), "a\u{1F600}b");
        a.splice_card(&id, 0, n("a\u{1F600}b"), "").unwrap();
        assert_eq!(text(&a, &id), "");
        assert_eq!(common_affixes("aaa", "aa"), (2, 0));
        assert_eq!(common_affixes("abcab", "ab"), (2, 0));
        assert_eq!(common_affixes("xab", "yab"), (0, 2));
    }

    #[test]
    fn splice_card_positions_are_utf16() {
        // "a😀b": 4 UTF-16 units, 3 scalars. A JS caller's
        // `card.text.length` (4) as `del` must delete the whole text,
        // under unicode positions it overshoots len and the splice
        // throws out-of-bounds (the seed-upgrade boot crash this guards).
        let mut page = Page::new().unwrap();
        let id = page
            .add_card(48.0, 72.0, 720.0, CELL_KIND_CODE, "a\u{1F600}b")
            .unwrap();
        page.splice_card(&id, 0, 4, "x").unwrap();
        let text = |p: &Page| p.cards().into_iter().find(|c| c.id == id).unwrap().text;
        assert_eq!(text(&page), "x");
        // A mid-text utf16 index counts the astral char as two units,
        // index 4 lands at the end of "a😀b", not before 'b'.
        page.splice_card(&id, 0, 1, "a\u{1F600}b").unwrap();
        page.splice_card(&id, 4, 0, "!").unwrap();
        assert_eq!(text(&page), "a\u{1F600}b!");
    }

    #[test]
    fn idempotent_insert_converges_across_replicas_and_state_only_export() {
        let mut seed = Page::empty().unwrap();
        let base = seed.snapshot();
        let mut left = Page::load(&base).unwrap();
        let mut right = Page::load(&base).unwrap();
        let a = left.add_card_idempotent("same:note", 0.0, 0.0, 520.0, "md", "first").unwrap();
        let b = right.add_card_idempotent("same:note", 0.0, 0.0, 520.0, "md", "first").unwrap();
        assert_eq!(a.0, b.0);
        let l = left.snapshot();
        let r = right.snapshot();
        left.import_update(&r).unwrap();
        right.import_update(&l).unwrap();
        assert_eq!(left.cards().len(), 1);
        assert_eq!(right.cards().len(), 1);
        let mut compact = Page::load(&left.export_state_only().unwrap()).unwrap();
        assert_eq!(compact.add_card_idempotent("same:note", 9.0, 9.0, 1.0, "md", "again").unwrap(), (a.0, false));
        assert_eq!(compact.cards().len(), 1);
        assert_eq!(compact.cards()[0].text, "first");
    }

    #[test]
    fn idempotent_insert_survives_lost_ack_reload_edits_and_deletion() {
        let mut page = Page::empty().unwrap();
        let (id, created) = page.add_card_idempotent("retry:note", 1.0, 2.0, 520.0, "md", "first").unwrap();
        assert!(created);
        let mut restarted = Page::load(&page.snapshot()).unwrap();
        assert_eq!(restarted.add_card_idempotent("retry:note", 9.0, 9.0, 520.0, "md", "retry").unwrap(), (id.clone(), false));
        assert_eq!(restarted.cards().len(), 1);
        assert_eq!(restarted.cards()[0].text, "first");
        restarted.splice_card(&id, 0, 5, "edited").unwrap();
        assert_eq!(restarted.add_card_idempotent("retry:note", 0.0, 0.0, 1.0, "md", "retry").unwrap(), (id.clone(), false));
        assert_eq!(restarted.cards()[0].text, "edited");
        restarted.delete_card(&id).unwrap();
        let mut restarted = Page::load(&restarted.snapshot()).unwrap();
        assert_eq!(restarted.add_card_idempotent("retry:note", 0.0, 0.0, 1.0, "md", "retry").unwrap(), (id, false));
        assert!(restarted.cards().is_empty());
        assert!(restarted.add_card_idempotent("another:note", 0.0, 0.0, 1.0, "md", "new").unwrap().1);
    }

    #[test]
    fn cards_round_trip_through_save_load() {
        let mut page = Page::new().unwrap();
        let id = page
            .add_card(100.0, 500.0, 250.0, CELL_KIND_CODE, "fn z() -> int { 9 }")
            .unwrap();
        let loaded = Page::load(&page.save()).unwrap();
        let card = loaded.cards().into_iter().find(|c| c.id == id).unwrap();
        assert_eq!(card.x, 100.0);
        assert_eq!(card.text, "fn z() -> int { 9 }");
        assert!(loaded.source().unwrap().contains("fn z"));
    }

    #[test]
    fn delete_card_removes_it_from_the_source() {
        let mut page = Page::new().unwrap();
        let id = page
            .add_card(
                48.0,
                500.0,
                250.0,
                CELL_KIND_CODE,
                "fn doomed() -> int { 0 }",
            )
            .unwrap();
        assert!(page.source().unwrap().contains("doomed"));
        page.delete_card(&id).unwrap();
        assert!(!page.source().unwrap().contains("doomed"));
        assert_eq!(page.cards().len(), 1);
    }

    #[test]
    fn item_pointers_round_trip() {
        let mut page = Page::new().unwrap();
        page.upsert_item(&ItemPtr::new("square", "abc", 1).with_span(0, 40))
            .unwrap();
        let mut loaded = Page::load(&page.save()).unwrap();
        let items = loaded.items().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "square");
        assert_eq!(items[0].hash, "abc");
        assert_eq!(items[0].short_hash(), "abc");
        assert_eq!(items[0].line, 1);
        assert_eq!(items[0].start, 0);
        assert_eq!(items[0].end, 40);
        assert!(items[0].has_span());
        assert_eq!(items[0].byte_len(), 40);
        assert!(
            items[0].counts_overlay().contains("bytes     40"),
            "{}",
            items[0].counts_overlay()
        );
        assert!(!ItemPtr::new("square", "abc", 1).has_span());
        assert_eq!(ItemPtr::new("square", "abc", 1).byte_len(), 0);
        assert!(items[0].contains_byte(0));
        assert!(items[0].contains_byte(39));
        assert!(!items[0].contains_byte(40));
        assert_eq!(loaded.item_at_byte(10).unwrap().unwrap().name, "square");
        assert!(loaded.item_at_byte(40).unwrap().is_none());
        assert_eq!(loaded.item("square").unwrap().unwrap().hash, "abc");
        assert!(loaded.has_item("square"));
        assert_eq!(loaded.item_count(), 1);
        assert!(loaded.has_items());
        assert_eq!(loaded.item_names(), vec!["square".to_string()]);
        assert!(loaded.item("nope").unwrap().is_none());
        assert!(!loaded.has_item("nope"));
        assert!(
            loaded.items_overlay().contains("square"),
            "{}",
            loaded.items_overlay()
        );
        assert!(loaded.item_overlay("square").contains("square"));
        assert!(loaded.item_overlay("nope").contains("no nope"));
        assert!(loaded.remove_item("square").unwrap());
        assert!(loaded.item("square").unwrap().is_none());
        assert!(!loaded.remove_item("square").unwrap());
    }

    #[test]
    fn concurrent_item_pointers_merge() {
        let mut a = Page::new().unwrap();
        let mut b = Page::load(&a.save()).unwrap();
        a.upsert_item(&ItemPtr::new("square", "aa", 1)).unwrap();
        b.upsert_item(&ItemPtr::new("twice", "bb", 5)).unwrap();
        a.merge(&mut b).unwrap();
        let mut names: Vec<_> = a.items().unwrap().into_iter().map(|i| i.name).collect();
        names.sort();
        assert_eq!(names, vec!["square", "twice"]);
    }

    #[test]
    fn chan_frames_merge_across_pages() {
        let mut a = Page::new().unwrap();
        a.chan_push("pong", b"frame-a").unwrap();
        let mut b = Page::load(&a.save()).unwrap();
        b.chan_push("pong", b"frame-b").unwrap();
        a.chan_push("pong", b"frame-a2").unwrap();
        a.merge(&mut b).unwrap();
        let mut frames = a.chan_frames("pong");
        frames.sort();
        assert_eq!(
            frames,
            vec![
                b"frame-a".to_vec(),
                b"frame-a2".to_vec(),
                b"frame-b".to_vec()
            ]
        );
        // Channels namespace independently; a non-binary foreign element
        // would be skipped by the reader (not possible via chan_push).
        a.chan_push("other", b"x").unwrap();
        assert_eq!(a.chan_frames("other"), vec![b"x".to_vec()]);
        assert_eq!(a.chan_frames("pong").len(), 3);
    }

    /// `chan_compact` folds a wire list to one checkpoint, and a
    /// peer's *concurrent* push survives the rewrite, because list
    /// deletes merge element-wise.
    #[test]
    fn chan_compact_keeps_concurrent_pushes() {
        let mut a = Page::new().unwrap();
        a.chan_push("pong", b"f1").unwrap();
        a.chan_push("pong", b"f2").unwrap();
        let mut b = Page::load(&a.save()).unwrap();
        // a compacts while b pushes unseen.
        a.chan_compact("pong", b"snap").unwrap();
        b.chan_push("pong", b"f3").unwrap();
        a.merge(&mut b).unwrap();
        let mut frames = a.chan_frames("pong");
        frames.sort();
        assert_eq!(frames, vec![b"f3".to_vec(), b"snap".to_vec()]);
        // The other side converges to the same list.
        b.merge(&mut a).unwrap();
        let mut frames_b = b.chan_frames("pong");
        frames_b.sort();
        assert_eq!(frames_b, frames);
        // Compact is origin-tagged "chan", undo can't touch it. And a
        // second compact replaces every element at the frontier,
        // checkpoint and stragglers alike, not appends.
        a.chan_compact("pong", b"snap2").unwrap();
        assert_eq!(a.chan_frames("pong"), vec![b"snap2".to_vec()]);
    }

    #[test]
    fn wire_sync_incremental_roundtrip() {
        // The net.ts protocol's primitives: vv → export_since →
        // import_update. A hosts a page, B joins bare and catches up,
        // then edits flow incrementally both directions.
        let mut a = Page::new().unwrap();
        let mut b = Page::empty().unwrap();
        a.splice_source(a.source_len().unwrap(), 0, "\n// shared\n")
            .unwrap();

        // Handshake: B knows nothing, empty vv → full export.
        let all = a.export_since(None).unwrap();
        b.import_update(&all).unwrap();
        assert!(b.source().unwrap().contains("// shared"));

        // Incremental: an edit on B crosses to A via export_since(B's vv).
        let vv_a = a.vv_bytes();
        b.splice_source(b.source_len().unwrap(), 0, "\n// from b\n")
            .unwrap();
        let delta = b.export_since(Page::vv_from_bytes(&vv_a)).unwrap();
        a.import_update(&delta).unwrap();
        assert!(a.source().unwrap().contains("// from b"));

        // Dedup: re-importing the same update is a no-op.
        a.import_update(&delta).unwrap();
        let src = a.source().unwrap();
        assert_eq!(src.matches("// from b").count(), 1, "{src}");

        // Nothing new → nothing to send.
        let vv_now = a.vv_bytes();
        let noop = a.export_since(Page::vv_from_bytes(&vv_now)).unwrap();
        let mut c = Page::empty().unwrap();
        c.import_update(&noop).unwrap(); // empty export still imports

        // Garbage on the wire: Err, not panic, doc untouched.
        let before = a.source().unwrap();
        assert!(a.import_update(b"not-a-crdt-frame").is_err());
        assert_eq!(a.source().unwrap(), before);
        assert!(Page::vv_from_bytes(b"junk").is_none());
    }

    #[test]
    fn merge_two_saved_files() {
        let dir = std::env::temp_dir().join(format!("lit-merge-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let a_path = dir.join("a.loro");
        let b_path = dir.join("b.loro");
        let out_path = dir.join("out.loro");

        let mut a = Page::new().unwrap();
        let mut b = Page::load(&a.save()).unwrap();
        a.splice_source(a.source_len().unwrap(), 0, "\n// from a\n")
            .unwrap();
        b.splice_source(b.source_len().unwrap(), 0, "\n// from b\n")
            .unwrap();
        a.save_file(&a_path).unwrap();
        b.save_file(&b_path).unwrap();

        let mut loaded_a = Page::load_file(&a_path).unwrap();
        let mut loaded_b = Page::load_file(&b_path).unwrap();
        loaded_a.merge(&mut loaded_b).unwrap();
        loaded_a.save_file(&out_path).unwrap();
        let out = Page::load_file(&out_path).unwrap();
        let src = out.source().unwrap();
        assert!(src.contains("// from a"), "{src}");
        assert!(src.contains("// from b"), "{src}");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn canvas_rect_round_trips_and_defaults_to_zero() {
        let mut page = Page::new().unwrap();
        assert_eq!(page.canvas_rect(), (0.0, 0.0, WIDTH, HEIGHT));
        page.set_canvas_rect(-400.0, 150.0, 2048, 1200).unwrap();
        let loaded = Page::load(&page.save()).unwrap();
        assert_eq!(loaded.canvas_rect(), (-400.0, 150.0, 2048, 1200));
        assert_eq!(loaded.width().unwrap(), 2048);
    }

    #[test]
    fn media_rect_round_trips() {
        let mut page = Page::new().unwrap();
        let clip = Media::new("rect 1", "abc123", 40.0, 80.0, 16, 9);
        page.upsert_media(&clip).unwrap();
        page.set_media_rect(&clip.id, 12.0, -8.0, 48, 27).unwrap();
        let loaded = Page::load(&page.save()).unwrap();
        let m = &loaded.media().unwrap()[0];
        assert_eq!((m.x, m.y, m.w, m.h), (12.0, -8.0, 48, 27));
    }

    #[test]
    fn page_texts_upsert_edit_delete_round_trip() {
        let mut page = Page::new().unwrap();
        assert!(page.texts().unwrap().is_empty());
        let text = PageText::new("hello", 120.0, -40.0, 28.0, [0.6, 0.1, 0.1, 1.0]);
        let id = text.id.clone();
        page.upsert_text(&text).unwrap();
        page.set_text_content(&id, "hello world").unwrap();
        page.set_text_pos(&id, 122.0, -38.0).unwrap();
        let loaded = Page::load(&page.save()).unwrap();
        let texts = loaded.texts().unwrap();
        assert_eq!(texts.len(), 1);
        assert_eq!(texts[0].content, "hello world");
        assert_eq!((texts[0].x, texts[0].y), (122.0, -38.0));
        assert_eq!(texts[0].size, 28.0);
        let mut loaded = loaded;
        loaded.remove_text(&id).unwrap();
        assert!(loaded.texts().unwrap().is_empty());
    }

    #[test]
    fn scale_layer_ink_scales_points_and_size_not_other_layers() {
        let mut page = Page::new().unwrap();
        let mut ink = Ink::from_pen(Pen::Comment);
        ink.size = 0.2;
        let a = page.start_stroke(Pen::Comment, &ink).unwrap();
        page.push_point(
            &a,
            Point {
                x: 10.0,
                y: -4.0,
                pressure: 0.5,
                time_ms: 0.0,
                ..Point::default()
            },
        )
        .unwrap();
        let b = page
            .start_stroke(Pen::Code, &Ink::from_pen(Pen::Code))
            .unwrap();
        page.push_point(
            &b,
            Point {
                x: 6.0,
                y: 6.0,
                pressure: 0.5,
                time_ms: 0.0,
                ..Point::default()
            },
        )
        .unwrap();
        assert_eq!(page.scale_layer_ink("comment", 2.0, 3.0).unwrap(), 1);
        let strokes = page.strokes().unwrap();
        assert_eq!(strokes[0].points[0].x, 20.0);
        assert_eq!(strokes[0].points[0].y, -12.0);
        assert!((strokes[0].size - 0.5).abs() < 1e-5, "{}", strokes[0].size);
        assert_eq!(strokes[1].points[0].x, 6.0);
        assert_eq!(strokes[1].points[0].y, 6.0);
        let loaded = Page::load(&page.save()).unwrap();
        assert_eq!(loaded.strokes().unwrap()[0].points[0].x, 20.0);
    }

    // r[verify ink.pen-data]
    #[test]
    fn pen_tilt_and_twist_round_trip() {
        let mut page = Page::new().unwrap();
        let layer = page.layer_ids().unwrap()[0].clone();
        let ink = Ink { color: [0.0, 0.0, 0.0, 1.0], brush: "Calligraphy".into(), size: 0.05, erase: false };
        let h = page.start_stroke_on(&layer, &ink).unwrap();
        // a mouse sample: no tilt, no twist
        page.push_point(&h, Point { x: 1.0, y: 2.0, pressure: 0.5, time_ms: 0.0, ..Point::default() }).unwrap();
        // a pencil sample
        let pen = Point {
            x: 3.0,
            y: 4.0,
            pressure: 0.8,
            time_ms: 16.0,
            tilt_x: 0.25,
            tilt_y: -0.5,
            twist: 0.125,
        };
        page.push_point(&h, pen.clone()).unwrap();
        let loaded = Page::load(&page.save()).unwrap();
        let pts = &loaded.strokes().unwrap()[0].points;
        assert_eq!(pts[0], Point { x: 1.0, y: 2.0, pressure: 0.5, time_ms: 0.0, ..Point::default() });
        assert_eq!(pts[1], pen);
    }

    fn stroke_on(page: &mut Page, layer: &str, pts: &[(f64, f64)]) -> StrokeHandle {
        let ink = Ink {
            color: [0.1, 0.2, 0.3, 1.0],
            brush: "Ink Pen".into(),
            size: 0.1,
            erase: false,
        };
        let h = page.start_stroke_on(layer, &ink).unwrap();
        for &(x, y) in pts {
            page.push_point(
                &h,
                Point {
                    x,
                    y,
                    pressure: 0.5,
                    time_ms: 0.0,
                    ..Point::default()
                },
            )
            .unwrap();
        }
        h
    }

    #[test]
    fn resize_layer_ink_pins_the_anchor() {
        let mut page = Page::new().unwrap();
        stroke_on(&mut page, "canvas", &[(10.0, 10.0), (20.0, 30.0)]);
        page.nudge_layer("canvas", 40.0, 8.0).unwrap();
        // Grab the SE corner of the ink's page bounds (60, 38) and halve
        // both axes about the NW anchor (50, 18).
        page.resize_layer_ink("canvas", 0.5, 0.5, 50.0, 18.0)
            .unwrap();
        let strokes = page.strokes().unwrap();
        // Points halve in local coords; the offset then re-pins (50, 18):
        // local (10,10) is the anchor's point, it must land back on it.
        let (ox, oy) = page.layer_offset("canvas");
        assert!((strokes[0].points[0].x + ox - 50.0).abs() < 1e-9);
        assert!((strokes[0].points[0].y + oy - 18.0).abs() < 1e-9);
        assert!((strokes[0].points[1].x + ox - 55.0).abs() < 1e-9);
        assert!((strokes[0].points[1].y + oy - 28.0).abs() < 1e-9);
    }

    #[test]
    fn crop_layer_ink_clips_splits_and_drops() {
        let mut page = Page::new().unwrap();
        // A wave crossing x=50 twice: inside, outside, back inside.
        stroke_on(
            &mut page,
            "canvas",
            &[(10.0, 10.0), (60.0, 10.0), (10.0, 20.0)],
        );
        // Fully outside, drops.
        stroke_on(&mut page, "canvas", &[(200.0, 10.0), (300.0, 20.0)]);
        // Another layer's ink rides through untouched.
        stroke_on(&mut page, "code", &[(200.0, 10.0), (300.0, 20.0)]);
        assert_eq!(
            page.crop_layer_ink("canvas", 0.0, 0.0, 50.0, 40.0).unwrap(),
            2
        );
        let mine: Vec<Stroke> = page
            .strokes()
            .unwrap()
            .into_iter()
            .filter(|s| s.layer == "canvas")
            .collect();
        assert_eq!(mine.len(), 2);
        // Run 1: (10,10) → boundary (50,10); run 2: re-entry (50,12) → (10,20).
        assert_eq!(mine[0].points.len(), 2);
        assert!((mine[0].points[1].x - 50.0).abs() < 1e-9);
        assert_eq!(mine[1].points.len(), 2);
        assert!(
            (mine[1].points[0].x - 50.0).abs() < 1e-9,
            "{:?}",
            mine[1].points
        );
        assert!((mine[1].points[0].y - 12.0).abs() < 1e-9);
        assert!(mine
            .iter()
            .all(|s| s.points.iter().all(|p| p.x <= 50.0 + 1e-9)));
        // Split clones keep the paint, under a fresh id.
        assert_ne!(mine[0].id, mine[1].id);
        assert_eq!(mine[0].color, mine[1].color);
        assert_eq!(page.strokes().unwrap().len(), 3);
    }

    #[test]
    fn crop_layer_ink_respects_layer_offset() {
        let mut page = Page::new().unwrap();
        stroke_on(&mut page, "canvas", &[(0.0, 0.0), (100.0, 0.0)]);
        page.nudge_layer("canvas", 200.0, 0.0).unwrap();
        // Page-space crop [210, 260], a window the stroke crosses.
        page.crop_layer_ink("canvas", 210.0, -5.0, 260.0, 5.0)
            .unwrap();
        let pts = &page.strokes().unwrap()[0].points;
        assert_eq!(pts.len(), 2);
        // Local x lands 10..60, the page window minus the offset.
        assert!((pts[0].x - 10.0).abs() < 1e-9, "{}", pts[0].x);
        assert!((pts[1].x - 60.0).abs() < 1e-9, "{}", pts[1].x);
    }

    fn paint_on(page: &mut Page, layer: &str, kind: PaintKind, pts: &[(f64, f64)]) -> StrokeHandle {
        let ink = Ink { color: [0.9, 0.1, 0.1, 1.0], brush: "Ink Pen".into(), size: 0.1, erase: false };
        let h = page.start_paint_on(layer, &ink, &kind).unwrap();
        for &(x, y) in pts {
            page.push_point(&h, Point { x, y, pressure: 1.0, ..Point::default() }).unwrap();
        }
        h
    }

    // r[verify ink.paint-op]
    #[test]
    fn fills_and_gradients_replay_in_order_with_strokes() {
        let mut page = Page::new().unwrap();
        stroke_on(&mut page, "canvas", &[(0.0, 0.0), (10.0, 10.0)]);
        let fill = paint_on(&mut page, "canvas", PaintKind::Fill { tolerance: 40 }, &[(5.0, 5.0)]);
        paint_on(&mut page, "canvas", PaintKind::Gradient { to: [0.0, 0.0, 1.0, 0.5] }, &[(0.0, 0.0), (50.0, 0.0)]);
        stroke_on(&mut page, "canvas", &[(1.0, 1.0), (2.0, 2.0)]);
        assert!(page.set_fill_tolerance(&fill.id, 90).unwrap());
        let loaded = Page::load(&page.save()).unwrap();
        let s = loaded.strokes().unwrap();
        assert_eq!(s.len(), 4);
        assert_eq!(s[0].paint, None);
        assert_eq!(s[1].paint, Some(Paint { kind: PaintKind::Fill { tolerance: 90 }, clip: None }));
        assert_eq!(s[1].points.len(), 1);
        assert_eq!(s[1].color, [0.9, 0.1, 0.1, 1.0]);
        assert_eq!(s[2].paint, Some(Paint { kind: PaintKind::Gradient { to: [0.0, 0.0, 1.0, 0.5] }, clip: None }));
        assert_eq!(s[2].points.len(), 2);
        assert_eq!(s[3].paint, None);
    }

    // r[verify ink.paint-op.crop]
    #[test]
    fn a_crop_clips_paint_and_drops_a_fill_cut_off() {
        let mut page = Page::new().unwrap();
        paint_on(&mut page, "canvas", PaintKind::Fill { tolerance: 0 }, &[(5.0, 5.0)]);
        paint_on(&mut page, "canvas", PaintKind::Fill { tolerance: 0 }, &[(500.0, 5.0)]);
        paint_on(&mut page, "canvas", PaintKind::Gradient { to: [1.0; 4] }, &[(-100.0, 0.0), (900.0, 0.0)]);
        assert_eq!(page.crop_layer_ink("canvas", 0.0, 0.0, 100.0, 50.0).unwrap(), 2);
        let s = page.strokes().unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].paint.as_ref().unwrap().clip, Some([0.0, 0.0, 100.0, 50.0]));
        // the gradient keeps its ends, only the clip narrows
        assert_eq!(s[1].points[0].x, -100.0);
        assert_eq!(s[1].points[1].x, 900.0);
        assert_eq!(s[1].paint.as_ref().unwrap().clip, Some([0.0, 0.0, 100.0, 50.0]));
        page.scale_layer_ink("canvas", 2.0, 1.0).unwrap();
        assert_eq!(page.strokes().unwrap()[0].paint.as_ref().unwrap().clip, Some([0.0, 0.0, 200.0, 50.0]));
    }

    #[test]
    fn a_fill_undoes_like_a_stroke() {
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        hist.checkpoint(&mut page);
        paint_on(&mut page, "canvas", PaintKind::Fill { tolerance: 10 }, &[(5.0, 5.0)]);
        assert_eq!(page.strokes().unwrap().len(), 1);
        hist.undo(&mut page).unwrap();
        assert_eq!(page.strokes().unwrap().len(), 0);
    }

    #[test]
    fn set_points_replaces_an_open_stroke() {
        let mut page = Page::new().unwrap();
        let h = stroke_on(&mut page, "canvas", &[(0.0, 0.0), (3.0, 1.0), (10.0, 0.0)]);
        let line: Vec<Point> = [0.0, 5.0, 10.0].iter().map(|&x| Point { x, pressure: 0.5, ..Point::default() }).collect();
        page.set_points(&h, &line).unwrap();
        let s = page.strokes().unwrap();
        assert_eq!(s[0].points, line);
    }

    #[test]
    fn card_crop_round_trips_and_clears() {
        let mut page = Page::new().unwrap();
        let id = page
            .add_card(0.0, 0.0, 200.0, "image", "pic\nimage png blob:x")
            .unwrap();
        assert_eq!(page.cards()[0].crop, None);
        page.set_card_crop(&id, Some([0.1, 0.2, 0.8, 0.9])).unwrap();
        let loaded = Page::load(&page.save()).unwrap();
        assert_eq!(loaded.cards()[0].crop, Some([0.1, 0.2, 0.8, 0.9]));
        let mut loaded = loaded;
        loaded.set_card_crop(&id, None).unwrap();
        assert_eq!(loaded.cards()[0].crop, None);
    }

    #[test]
    fn fork_to_vv_replays_share_ops_wholesale() {
        // Room share review builds the sharer's replica as base + their
        // export_since(hvv) delta. Rewinding by revert keeps every op in
        // the oplog, so ops the sharer had already merged (the host's
        // own among them) dedupe out of the replay and "their text"
        // comes out an interleave. A truncated fork has never seen them.
        let mut host = Page::new().unwrap();
        let card = host
            .add_card(48.0, 72.0, 400.0, CELL_KIND_CODE, "host v1")
            .unwrap();
        let hvv = host.vv_bytes();

        // B's replica: edits, shares; the host edits the same card and
        // merges B's first share; B converges on the interleave.
        let mut b = Page::load(&host.save()).unwrap();
        b.splice_card(&card, 0, "host v1".len(), "B rewrote it")
            .unwrap();
        let share1 = b
            .export_since(Some(Page::vv_from_bytes(&hvv).unwrap()))
            .unwrap();
        host.splice_card(&card, 0, "host v1".len(), "host rewrote it")
            .unwrap();
        host.import_update(&share1).unwrap();
        b.import_update(
            &host
                .export_since(Some(Page::vv_from_bytes(&hvv).unwrap()))
                .unwrap(),
        )
        .unwrap();

        // B iterates once more, then shares again (cumulative delta).
        let text = b.cards().into_iter().find(|c| c.id == card).unwrap().text;
        b.splice_card(&card, 0, text.len(), "B wins 0").unwrap();
        let share2 = b
            .export_since(Some(Page::vv_from_bytes(&hvv).unwrap()))
            .unwrap();

        // The share carries ops the host already merged: replaying it on
        // a truncated fork still lands B's true text, not an interleave.
        let mut fork = host.fork_to_vv(&hvv).unwrap();
        fork.import_update(&share2).unwrap();
        assert_eq!(
            fork.cards()
                .into_iter()
                .find(|c| c.id == card)
                .unwrap()
                .text,
            "B wins 0"
        );

        // The base side of the same review sits at the fork point.
        assert_eq!(
            host.fork_to_vv(&hvv)
                .unwrap()
                .cards()
                .into_iter()
                .find(|c| c.id == card)
                .unwrap()
                .text,
            "host v1"
        );
    }

    /// Merge fuzz: two forks take random divergent edits, sync both
    /// directions, and the schema's invariants must hold, identical
    /// `source()` on both sides, no card's text or position lost, texts
    /// and layer order converged. Splices, card adds/deletes/drags,
    /// `ord` writes, view moves and canvas texts all go through the
    /// generator, so a schema change that breaks merge-correctness
    /// fails here first.
    #[test]
    fn merge_fuzz_converges() {
        struct Rng(u64);
        impl Rng {
            fn next(&mut self) -> u64 {
                let mut x = self.0;
                x ^= x >> 12;
                x ^= x << 25;
                x ^= x >> 27;
                self.0 = x;
                x.wrapping_mul(0x2545f4914f6cdd1d)
            }
            fn below(&mut self, n: usize) -> usize {
                (self.next() % n.max(1) as u64) as usize
            }
            fn f(&mut self) -> f64 {
                (self.next() % 4000) as f64
            }
        }
        fn fuzz_op(p: &mut Page, r: &mut Rng, tag: &str) {
            let cards = p.cards();
            let pick = r.below(10);
            match pick {
                0..=3 => {
                    let Some(c) = cards.get(r.below(cards.len().max(1))) else {
                        return;
                    };
                    let u16len = c.text.encode_utf16().count();
                    let idx = r.below(u16len + 1);
                    let del = r.below(u16len.saturating_sub(idx) + 1);
                    let _ = p.splice_card(&c.id, idx, del, &format!("{tag}{}", r.below(97)));
                }
                4 => {
                    let _ = p.add_card(
                        r.f(),
                        r.f(),
                        200.0,
                        "code",
                        &format!("fn {tag}{}() {{}}", r.below(97)),
                    );
                }
                5 => {
                    if cards.len() > 1 {
                        let _ = p.delete_card(&cards[r.below(cards.len())].id);
                    }
                }
                6 => {
                    if let Some(c) = cards.get(r.below(cards.len().max(1))) {
                        let _ = p.set_card_rect(&c.id, r.f(), r.f(), 200.0, 0.0);
                    }
                }
                7 => {
                    let _ = p.set_view(r.f(), r.f(), 1.0 + r.f() / 100.0);
                }
                8 => {
                    let _ = p.upsert_text(&PageText::new(
                        format!("[[t{tag}{}]]", r.below(10)),
                        r.f(),
                        r.f(),
                        20.0,
                        [0.0; 4],
                    ));
                }
                _ => {
                    if let Some(c) = cards.get(r.below(cards.len().max(1))) {
                        let _ = p.set_card_ord(&c.id, r.f());
                    }
                }
            }
        }
        fn sync(a: &mut Page, b: &mut Page) {
            let ua = a.export_since(None).unwrap();
            let ub = b.export_since(None).unwrap();
            a.import_update(&ub).unwrap();
            b.import_update(&ua).unwrap();
        }
        fn assert_converged(a: &mut Page, b: &mut Page, seed: u64, round: usize) {
            assert_eq!(
                a.source().unwrap(),
                b.source().unwrap(),
                "source diverged (seed {seed} round {round})"
            );
            let (ca, cb) = (a.cards(), b.cards());
            assert_eq!(ca.len(), cb.len(), "card sets diverged ({seed}/{round})");
            for (x, y) in ca.iter().zip(&cb) {
                assert_eq!(x.id, y.id);
                assert_eq!(
                    x.text, y.text,
                    "card {} text diverged ({seed}/{round})",
                    x.id
                );
                assert_eq!(x.x, y.x, "card {} x diverged ({seed}/{round})", x.id);
                assert_eq!(x.y, y.y, "card {} y diverged ({seed}/{round})", x.id);
            }
            let ta = a.texts().unwrap();
            let tb = b.texts().unwrap();
            assert_eq!(ta.len(), tb.len(), "texts diverged ({seed}/{round})");
            for (x, y) in ta.iter().zip(&tb) {
                assert_eq!(
                    x.content, y.content,
                    "text {} diverged ({seed}/{round})",
                    x.id
                );
                assert_eq!(x.x, y.x, "text {} x diverged ({seed}/{round})", x.id);
            }
        }
        for seed in 0..24u64 {
            let mut a = Page::new().unwrap();
            let base_id = a.code_cards()[0].id.clone();
            // splice positions are utf16 units, the bundled text has
            // non-ASCII, so bytes undercount.
            let base_len = a
                .cards()
                .iter()
                .find(|c| c.id == base_id)
                .unwrap()
                .text
                .encode_utf16()
                .count();
            a.splice_card(&base_id, 0, base_len, &format!("fn base() {{ {seed} }}"))
                .unwrap();
            a.add_card(400.0, 400.0, 300.0, "code", "fn second() { 2 }")
                .unwrap();
            let mut b = Page::load(&a.save()).unwrap();
            let mut ra = Rng(seed | 0x9e3779b97f4a7c15);
            let mut rb = Rng(seed.rotate_left(31) ^ 0x2545f4914f6cdd1d);
            for round in 0..4 {
                for _ in 0..8 {
                    fuzz_op(&mut a, &mut ra, "a");
                    fuzz_op(&mut b, &mut rb, "b");
                }
                sync(&mut a, &mut b);
                assert_converged(&mut a, &mut b, seed, round);
            }
        }
    }
    #[test]
    fn persist_delta_is_small_and_reloads_with_its_base() {
        let mut p = Page::new().unwrap();
        let id = p
            .add_card(0.0, 0.0, 200.0, "code", "fn main() {}\n")
            .unwrap();
        let bytes: Vec<u8> = (0..512 * 1024u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 11) as u8)
            .collect();
        let tok = p.put_blob(&bytes).unwrap();
        p.add_card(
            0.0,
            300.0,
            200.0,
            "image",
            &format!("pic\nimage image/png {tok}\n"),
        )
        .unwrap();
        assert!(
            p.persist_delta().is_none(),
            "a fresh page must persist full first"
        );
        let base = p.persist_full();
        assert_eq!(p.persist_delta(), Some(Vec::new()), "nothing moved");
        let mut frames = Vec::new();
        for i in 0..20 {
            p.splice_card(&id, 0, 0, &format!("// {i}\n")).unwrap();
            let d = p.persist_delta().unwrap();
            assert!(d.len() < 2048, "delta {i} is {} bytes", d.len());
            frames.push(d);
        }
        // an export-style save() must not move the persist baseline
        let _ = p.save();
        p.splice_card(&id, 0, 0, "// after save\n").unwrap();
        frames.push(p.persist_delta().unwrap());
        let mut parts: Vec<&[u8]> = vec![&base];
        parts.extend(frames.iter().map(|f| f.as_slice()));
        let q = Page::load(&Page::frame_all(&parts)).unwrap();
        let src = q.cards().into_iter().find(|c| c.id == id).unwrap().text;
        assert!(src.starts_with("// after save\n// 19\n"), "{src:?}");
        assert_eq!(q.blob(&tok).as_deref(), Some(bytes.as_slice()));
    }

    #[test]
    fn restore_and_trim_force_a_full_persist() {
        let mut p = Page::new().unwrap();
        p.add_card(0.0, 0.0, 200.0, "code", "a\n").unwrap();
        let snap = p.persist_full();
        p.restore(&snap).unwrap();
        assert!(p.persist_delta().is_none());
        p.persist_full();
        p.trim_history().unwrap();
        assert!(p.persist_delta().is_none());
        // a loaded page starts persisted
        let mut q = Page::load(&snap).unwrap();
        assert_eq!(q.persist_delta(), Some(Vec::new()));
    }

    #[test]
    fn a_tail_frame_the_base_rejects_is_skipped() {
        let mut p = Page::new().unwrap();
        let id = p.add_card(0.0, 0.0, 200.0, "code", "keep\n").unwrap();
        let base = p.persist_full();
        let junk = b"loro-not-really-an-update";
        let q = Page::load(&Page::frame_all(&[&base, junk])).unwrap();
        assert_eq!(
            q.cards().into_iter().find(|c| c.id == id).unwrap().text,
            "keep\n"
        );
    }

    #[test]
    fn a_wellformed_page_admits_nothing() {
        let mut p = Page::new().unwrap();
        p.add_card(0.0, 0.0, 200.0, "code", "a\n").unwrap();
        p.start_stroke_on("canvas", &Ink::from_pen(Pen::Comment))
            .unwrap();
        p.upsert_item(&ItemPtr::new("square", "abc", 1).with_span(0, 40))
            .unwrap();
        assert_eq!(p.admit(), Vec::<DropNote>::new());
    }

    #[test]
    fn a_card_without_text_drops_with_a_note_not_the_list() {
        let mut p = Page::new().unwrap();
        let keep = p.add_card(0.0, 0.0, 200.0, "code", "keep\n").unwrap();
        // A foreign write's malformed entries: a scalar under cards, and
        // a card map with no text object.
        p.doc.get_map("cards").insert("junk-scalar", 42.0).unwrap();
        p.doc
            .get_map("cards")
            .insert_container("junk-map", LoroMap::new())
            .unwrap();
        let cards = p.cards();
        assert_eq!(cards.len(), 1 + 1); // seed card + keep
        assert!(cards.iter().any(|c| c.id == keep));
        let notes = p.admit();
        assert_eq!(notes.len(), 2);
        assert!(notes.iter().all(|n| n.list == "cards"));
        assert!(notes.iter().any(|n| n.key == "junk-scalar"));
        assert_eq!(
            notes.iter().find(|n| n.key == "junk-map").unwrap().reason,
            "no text object"
        );
    }

    #[test]
    fn a_bad_stroke_drops_but_the_ink_around_it_stays() {
        let mut p = Page::new().unwrap();
        let handle = p
            .start_stroke_on("canvas", &Ink::from_pen(Pen::Comment))
            .unwrap();
        p.push_point(
            &handle,
            Point { x: 1.0, y: 2.0, pressure: 0.5, time_ms: 0.0, ..Point::default() },
        )
        .unwrap();
        // A stroke map missing every field read_stroke wants.
        p.doc
            .get_list("strokes")
            .push_container(LoroMap::new())
            .unwrap();
        let strokes = p.strokes().unwrap();
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0].points[0].x, 1.0);
        let notes = p.admit();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].list, "strokes");
        assert_eq!(notes[0].key, "1");
    }

    #[test]
    fn admit_survives_the_round_trip_through_save_load() {
        let mut p = Page::new().unwrap();
        p.add_card(0.0, 0.0, 200.0, "code", "keep\n").unwrap();
        p.doc.get_map("cards").insert("junk", 1.0).unwrap();
        let loaded = Page::load(&p.save()).unwrap();
        // The malformed entry persists in the doc (admit drops on read,
        // not on the data), and the same note comes back after load.
        let notes = loaded.admit();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].key, "junk");
    }

    // r[verify page.merge.fork-twin]
    /// The same person's write re-minted on a fork (a different peer —
    /// peers are device+nonce derived, so every replica mints its own)
    /// dedups to one flagged survivor, and the flag + delete converge
    /// on both replicas.
    #[test]
    fn merge_dedups_verbatim_fork_twins() {
        let person = "aa".repeat(32);
        let author_of = |p: u64| matches!(p, 11 | 22).then(|| person.clone());
        let mut a = Page::empty().unwrap();
        a.set_peer_id(11).unwrap();
        a.add_card(0.0, 0.0, 200.0, "prose", "## contract C-9\nwant: twins")
            .unwrap();
        let mut b = Page::empty().unwrap();
        b.set_peer_id(22).unwrap();
        b.add_card(0.0, 100.0, 200.0, "prose", "## contract C-9\nwant: twins")
            .unwrap();
        let b_delta = b.export_since(None).unwrap();
        let a_delta = a.export_since(None).unwrap();

        a.import_update(&b_delta).unwrap();
        let arrived = Page::blob_peers(&b_delta).unwrap();
        let pairs = a.dedup_verbatim_twins(&arrived, &author_of).unwrap();
        assert_eq!(pairs.len(), 1);
        let c9 = a
            .cards()
            .into_iter()
            .filter(|c| c.text.contains("C-9"))
            .collect::<Vec<_>>();
        assert_eq!(c9.len(), 1);
        let winner = &c9[0];
        assert_eq!(pairs[0].0, winner.id);
        let fork_twin = match a.cards_map().get(&winner.id) {
            Some(ValueOrContainer::Container(Container::Map(m))) => str_at(&m, "fork-twin").ok(),
            _ => None,
        };
        // The flag names the absorbed twin's card id.
        let loser = pairs[0].1[0].clone();
        assert_eq!(fork_twin.as_deref(), Some(loser.as_str()));

        // The reverse import converges: b picks the same survivor and
        // drops the same twin.
        b.import_update(&a_delta).unwrap();
        let arrived = Page::blob_peers(&a_delta).unwrap();
        b.dedup_verbatim_twins(&arrived, &author_of).unwrap();
        let c9 = b
            .cards()
            .into_iter()
            .filter(|c| c.text.contains("C-9"))
            .collect::<Vec<_>>();
        assert_eq!(c9.len(), 1);
        assert_eq!(c9[0].id, winner.id);
        assert!(!b.cards().iter().any(|c| c.id == loser));
    }

    // r[verify page.merge.fork-twin]
    /// Same text from different *people* is two voices, not a fork
    /// artifact — the merge keeps both cards.
    #[test]
    fn merge_keeps_same_text_from_different_people() {
        let author_of = |p: u64| Some(if p == 11 { "aa".repeat(32) } else { "bb".repeat(32) });
        let mut a = Page::empty().unwrap();
        a.set_peer_id(11).unwrap();
        a.add_card(0.0, 0.0, 200.0, "prose", "## hold S-001\nsame words")
            .unwrap();
        let mut b = Page::empty().unwrap();
        b.set_peer_id(22).unwrap();
        b.add_card(0.0, 100.0, 200.0, "prose", "## hold S-001\nsame words")
            .unwrap();
        let delta = b.export_since(None).unwrap();
        a.import_update(&delta).unwrap();
        let arrived = Page::blob_peers(&delta).unwrap();
        assert!(a.dedup_verbatim_twins(&arrived, &author_of).unwrap().is_empty());
        assert_eq!(a.cards().len(), 2);
    }

    // r[verify page.merge.fork-twin]
    /// Twins that predate the merge (the healed-fork artifacts this
    /// fix was born from) are not rewritten by a later unrelated
    /// import — only arrivals dedup.
    #[test]
    fn merge_leaves_predating_twins_alone() {
        let author_of = |_: u64| Some("aa".repeat(32));
        let mut a = Page::empty().unwrap();
        a.set_peer_id(11).unwrap();
        a.add_card(0.0, 0.0, 200.0, "prose", "## twin\nold double")
            .unwrap();
        a.add_card(0.0, 100.0, 200.0, "prose", "## twin\nold double")
            .unwrap();
        let mut b = Page::empty().unwrap();
        b.set_peer_id(22).unwrap();
        b.add_card(0.0, 200.0, 200.0, "prose", "## unrelated").unwrap();
        let delta = b.export_since(None).unwrap();
        a.import_update(&delta).unwrap();
        let arrived = Page::blob_peers(&delta).unwrap();
        assert!(a.dedup_verbatim_twins(&arrived, &author_of).unwrap().is_empty());
        assert_eq!(a.cards().len(), 3);
    }

    // 🎨/ink-size-guard: a stroke's authoring peer survives sync — the
    // reader can tell apart strokes minted by different writers, which
    // is what the ink read's `author` and the delete gate consume.
    // r[verify ink.read] r[verify ink.delete-authz]
    #[test]
    fn stroke_authors_track_the_minting_peer() {
        let ink = Ink {
            color: [1.0, 0.0, 0.0, 1.0],
            brush: "Ink Pen".into(),
            size: 0.05,
            erase: false,
        };
        let pt = |x| Point { x, y: x, pressure: 0.5, time_ms: x, tilt_x: 0.0, tilt_y: 0.0, twist: 0.0 };
        let base = Page::new().unwrap().save();

        let mut a = Page::load(&base).unwrap();
        a.set_peer_id(11).unwrap();
        let ha = a.start_stroke_on("canvas", &ink).unwrap();
        a.push_point(&ha, pt(1.0)).unwrap();
        a.push_point(&ha, pt(2.0)).unwrap();
        let id_a = ha.id.clone();

        let mut b = Page::load(&base).unwrap();
        b.set_peer_id(22).unwrap();
        let hb = b.start_stroke_on("canvas", &ink).unwrap();
        b.push_point(&hb, pt(3.0)).unwrap();
        let id_b = hb.id.clone();

        let delta = b.export_since(None).unwrap();
        a.import_update(&delta).unwrap();

        let authors: std::collections::HashMap<String, u64> =
            a.stroke_authors().into_iter().collect();
        assert_eq!(authors.get(&id_a), Some(&11), "a's stroke stays a's");
        assert_eq!(authors.get(&id_b), Some(&22), "b's stroke imports with b's peer");
        assert_eq!(a.strokes().unwrap().len(), 2);

        // delete removes the row and its authorship with it
        assert!(a.delete_stroke(&id_b).unwrap());
        let authors: std::collections::HashMap<String, u64> =
            a.stroke_authors().into_iter().collect();
        assert!(!authors.contains_key(&id_b));
        assert_eq!(a.strokes().unwrap().len(), 1);
    }
}
