//! PaintEngine as a materialization of a [`literate_page::Page`].
//! The page doc stays authoritative; this module only paints.

use std::collections::VecDeque;

use kurbo::{Affine, Shape};
use literate_eval::{DrawPrim, LiveScene};
use literate_page::{Page, Pen, Point, Stroke};
use paint_core::coord::CanvasRect;
use paint_core::document::MoveTarget;
use paint_core::engine::types::StrokeOp;
use paint_core::engine::PaintEngine;
use paint_core::gpu::context::GpuContext;
use paint_core::gpu::overlay::{
    OverlayPrimitive, FLAG_CANVAS_SPACE, FLAG_INVERT_COLOR, KIND_FILLED_RECT, KIND_RECT,
};
use paint_core::layer::{LayerId, ObjectId, ObjectSource, TextProps, VectorObject};
use paint_core::transform::{affine_translate, Transform};

use crate::media::Raster;
use crate::theme;
use crate::tools::{self, Tools};
use crate::view::View;

struct Extra {
    name: String,
    id: LayerId,
    visible: bool,
    doc_id: String,
    #[allow(dead_code)]
    hash: String,
    x: f64,
    y: f64,
}

/// Result of finishing a move: the doc records an offset or a new paste origin.
#[derive(Debug, Clone)]
pub enum MoveCommit {
    None,
    Ink {
        layer: String,
        dx: f64,
        dy: f64,
    },
    Media {
        id: String,
        x: f64,
        y: f64,
    },
    /// A handle drag resized a raster extra: new plane bounds, plus the
    /// scale factors so ink stored media-locally gets scaled to match.
    ResizedMedia {
        id: String,
        x: f64,
        y: f64,
        w: u32,
        h: u32,
        sx: f64,
        sy: f64,
    },
    /// A handle drag resized an ink layer: stored points scale by (sx, sy)
    /// and the layer offset remaps about the plane anchor (ax, ay).
    ResizedInk {
        layer: String,
        sx: f64,
        sy: f64,
        ax: f64,
        ay: f64,
    },
}

/// One of the eight resize handles on a selection: corners scale both
/// axes, edge middles one. The opposite handle is the fixed point.
#[derive(Clone, Copy)]
enum Handle {
    NW,
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
}

impl Handle {
    const ALL: [Handle; 8] = [
        Handle::NW,
        Handle::N,
        Handle::NE,
        Handle::E,
        Handle::SE,
        Handle::S,
        Handle::SW,
        Handle::W,
    ];

    /// Handle center on bounds `(x0, y0, x1, y1)`, plane coords.
    fn point(&self, b: (f64, f64, f64, f64)) -> (f64, f64) {
        let (x0, y0, x1, y1) = b;
        let (xm, ym) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        match self {
            Handle::NW => (x0, y0),
            Handle::N => (xm, y0),
            Handle::NE => (x1, y0),
            Handle::E => (x1, ym),
            Handle::SE => (x1, y1),
            Handle::S => (xm, y1),
            Handle::SW => (x0, y1),
            Handle::W => (x0, ym),
        }
    }

    /// The point that stays put while dragging this handle.
    fn fixed(&self, b: (f64, f64, f64, f64)) -> (f64, f64) {
        match self {
            Handle::NW => Handle::SE.point(b),
            Handle::N => Handle::S.point(b),
            Handle::NE => Handle::SW.point(b),
            Handle::E => Handle::W.point(b),
            Handle::SE => Handle::NW.point(b),
            Handle::S => Handle::N.point(b),
            Handle::SW => Handle::NE.point(b),
            Handle::W => Handle::E.point(b),
        }
    }

    fn scales_x(&self) -> bool {
        !matches!(self, Handle::N | Handle::S)
    }

    fn scales_y(&self) -> bool {
        !matches!(self, Handle::E | Handle::W)
    }
}

/// In-flight handle drag: the grab, the bounds it started from, and the
/// latest scale factors (plane coords throughout).
struct Resize {
    handle: Handle,
    bounds: (f64, f64, f64, f64),
    sx: f64,
    sy: f64,
}

#[derive(Debug, Clone)]
pub enum SnapTarget {
    MediaMask(String),
    RoleMask(String),
}

pub struct LayerSnap {
    pub target: SnapTarget,
    pub raster: Raster,
    pub x: f64,
    pub y: f64,
}

struct SnapJob {
    target: SnapTarget,
    node: LayerId,
}

struct MaskJob {
    host: LayerId,
    raster: Raster,
    x: i32,
    y: i32,
}

/// A live typing session on the user-text vector layer. `saved` is the
/// content to restore on cancel (empty for a freshly stamped object).
struct TextEdit {
    /// Page `texts` id, minted by the host for new objects, looked up
    /// from `text_objs` when resuming an existing one.
    doc_id: String,
    obj: ObjectId,
    /// Plane-space baseline origin.
    x: f64,
    y: f64,
    size: f32,
    color: [f32; 4],
    content: String,
    saved: String,
}

/// What a committed text edit becomes in the doc (host writes `PageText`
/// for `Upsert`, drops the `texts` entry for `Delete`).
#[derive(Debug)]
pub enum TextCommit {
    Upsert {
        id: String,
        x: f64,
        y: f64,
        size: f32,
        color: [f32; 4],
        content: String,
    },
    /// A resumed text emptied to nothing, remove it from the page.
    Delete(String),
}

enum MaskRestore {
    Idle,
    Wait { host: LayerId, temp: LayerId },
}

#[derive(Debug, Clone)]
pub enum ChromeHit {
    Brush(usize),
    Swatch(usize),
    Picker(tools::PickerHit),
    Layer { index: usize, vis: bool },
}

/// One row in the host layer list (comments, code, extra rasters).
#[derive(Clone, Debug)]
pub struct LayerRow {
    pub name: String,
    pub active: bool,
    pub visible: bool,
    /// Doc strokes recorded on this layer.
    pub ink: usize,
}

/// Dab + S-curve PNG bytes for a library brush.
#[derive(Clone, Debug, Default)]
pub struct BrushPreview {
    pub dab: Vec<u8>,
    pub stroke: Vec<u8>,
}

/// One card as rendered on the source layer: code carries pre-rendered
/// (numbered/decorated) text; prose carries raw Typst markup that
/// [`Paint::prose_object`] rasterizes into an image object.
#[derive(Debug, Clone)]
pub enum CardBody {
    Text(String),
    Prose(String),
}

#[derive(Debug, Clone)]
pub struct CardRender {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub body: CardBody,
}

pub struct Paint {
    engine: PaintEngine,
    paper: LayerId,
    comment: LayerId,
    code: LayerId,
    target: LayerId,
    on_mask: bool,
    extras: Vec<Extra>,
    source_layer: LayerId,
    /// The page's cards as last rendered on `source_layer`, cached so the
    /// fn-extent band and type-scale rebuilds don't need a page borrow.
    source_cards: Vec<CardRender>,
    /// `(x, y, band_text)`, the `▌` extent bar left of the caret's fn.
    band: Option<(f64, f64, String)>,
    title_layer: LayerId,
    title_obj: ObjectId,
    status_layer: LayerId,
    status_obj: ObjectId,
    results_layer: LayerId,
    results_label_obj: Option<ObjectId>,
    result_objs: Vec<ObjectId>,
    inspect_layer: LayerId,
    inspect_top_obj: ObjectId,
    inspect_top_label: Option<ObjectId>,
    inspect_label_obj: Option<ObjectId>,
    inspect_obj: ObjectId,
    tools_layer: LayerId,
    tools_obj: ObjectId,
    layers_layer: LayerId,
    layers_obj: ObjectId,
    ocr_layer: LayerId,
    ocr_obj: ObjectId,
    /// One vector layer holding every user-typed text object.
    user_text: LayerId,
    /// The "live void": `live*` fns' DrawPrim output, regenerated on eval.
    /// Page content, not chrome, the doc never sees it.
    live: LayerId,
    /// ObjectId → (producing fn name, producing node's label), aligned with
    /// the last `set_vector_objects` stamp order. Click → who drew this.
    live_scenes: Vec<(ObjectId, String, String)>,
    /// Lazily-created Typst renderer for `prose` prims, the first prose
    /// block pays the font-search cost; later renders reuse it.
    typesetter: Option<literate_typeset::Typesetter>,
    /// (markup, wrap-pt bits) → rasterized image or the Typst error.
    /// `set_live` re-runs on every source change; unchanged prose must not
    /// re-pay the ~100ms compile.
    prose_cache: std::collections::HashMap<(String, u64), Result<(peniko::ImageData, f32), String>>,
    /// Persisted `texts` doc id → engine object on `user_text`.
    text_objs: Vec<(String, ObjectId)>,
    text_edit: Option<TextEdit>,
    /// Lined-paper guide overlay for handwriting lines.
    lined: bool,
    /// Stroke counts per doc layer id, for the layer panel.
    ink_counts: std::collections::HashMap<String, usize>,
    palette: Option<LayerId>,
    brush_strip: Option<LayerId>,
    chrome_back: Option<LayerId>,
    picker_sv: Option<LayerId>,
    picker_hue: Option<LayerId>,
    layer_back: Option<LayerId>,
    grab: Option<(f64, f64)>,
    delta: (f64, f64),
    /// Rectangle-tool drag: anchor + current point, plane coords.
    rect_drag: Option<(f64, f64, f64, f64)>,
    /// In-flight resize-handle drag on the move target.
    resizing: Option<Resize>,
    previews: Vec<BrushPreview>,
    live_dab: Vec<u8>,
    live_stroke: Vec<u8>,
    brush_sel: usize,
    view: View,
    comment_visible: bool,
    code_visible: bool,
    type_scale: f32,
    last_tools: Tools,
    snap_queue: VecDeque<SnapJob>,
    waiting_snap: Option<SnapJob>,
    ready_snaps: Vec<LayerSnap>,
    pending_masks: Vec<MaskJob>,
    mask_restore: MaskRestore,
}

impl Paint {
    pub fn new(gpu: GpuContext, page: &Page) -> Self {
        let canvas_w = page.width().unwrap_or(literate_page::WIDTH) as f32;
        let canvas_h = page.height().unwrap_or(literate_page::HEIGHT) as f32;
        let mut engine = PaintEngine::new(gpu, canvas_w as u32, canvas_h as u32);
        engine.set_viewport_bg(theme::PAPER);
        let view = View::new(canvas_w, canvas_h);

        let comment = add_role_layer(&mut engine, Pen::Comment);
        let code = add_role_layer(&mut engine, Pen::Code);
        let paper = add_paper_layer(&mut engine, comment);

        let layout = crate::edit::SourceLayout::PAGE;
        let (source_layer, _) = engine.add_text_layer(
            theme::source_props(String::new(), layout),
            layout.x,
            layout.y,
            theme::INK,
            None,
        );

        let title = page.title();
        let (title_layer, title_obj) = engine.add_text_layer(
            theme::title_props(title),
            layout.x,
            theme::TITLE_Y,
            theme::TITLE,
            None,
        );

        let bar = tools::bottom_bar(canvas_h as f64, 1.0);
        let (status_layer, status_obj) = engine.add_text_layer(
            theme::status_props(String::new()),
            bar.x,
            bar.status_y,
            theme::MUTE,
            None,
        );

        let results_layout = crate::edit::ResultsLayout::PAGE;
        let (results_layer, results_obj) = engine.add_text_layer(
            theme::overlay_props(),
            results_layout.x,
            results_layout.y,
            theme::OK,
            None,
        );
        let results_label_obj = engine.add_text_object(
            results_layer,
            theme::label_props(String::new()),
            results_layout.x,
            results_layout.y - theme::LABEL_ABOVE,
            theme::LABEL,
        );

        let inspect_top = crate::edit::ResultsLayout::PAGE;
        let inspect_layout = crate::edit::ResultsLayout::INSPECT;
        let (inspect_layer, inspect_obj) = engine.add_text_layer(
            theme::overlay_props(),
            inspect_layout.x,
            inspect_layout.y,
            theme::NOTE,
            None,
        );
        let inspect_label_obj = engine.add_text_object(
            inspect_layer,
            theme::label_props(String::new()),
            inspect_layout.x,
            inspect_layout.y - theme::LABEL_ABOVE,
            theme::LABEL,
        );
        let inspect_top_obj = engine
            .add_text_object(
                inspect_layer,
                theme::overlay_props(),
                inspect_top.x,
                inspect_top.y,
                theme::NOTE,
            )
            .unwrap_or(inspect_obj);
        let inspect_top_label = engine.add_text_object(
            inspect_layer,
            theme::label_props(String::new()),
            inspect_top.x,
            inspect_top.y - theme::LABEL_ABOVE,
            theme::LABEL,
        );

        let (tools_layer, tools_obj) = engine.add_text_layer(
            theme::overlay_props(),
            bar.x,
            bar.tools_y,
            theme::MUTE,
            None,
        );
        let (lx, ly) = tools::layer_panel_origin(canvas_w as f64, canvas_h as f64, 1.0);
        let (layers_layer, layers_obj) =
            engine.add_text_layer(theme::overlay_props(), lx, ly, theme::INK, None);

        // Provisional OCR result, anchored under the code ink it read.
        let (ocr_layer, ocr_obj) =
            engine.add_text_layer(theme::overlay_props(), 0.0, 0.0, theme::OCR, None);

        // The live void: Mimas `live*` fns' DrawPrim output as one vector
        // layer. Content (sits with the page layers), derived (regenerated
        // from source, never persisted, never user-edited).
        let (live, _) = engine.add_text_layer(theme::overlay_props(), 0.0, 0.0, theme::INK, None);
        engine.set_layer_name(live, "live");
        let _ = engine.move_layer(live, MoveTarget::Before(source_layer));

        // User text sits above ink/paper but under the chrome text layers
        // (everything added after it draws on top). The seeded empty object
        // is invisible and just gives the vector layer something to hold.
        let (user_text, _) =
            engine.add_text_layer(theme::overlay_props(), 0.0, 0.0, theme::INK, None);
        engine.set_layer_name(user_text, "text");
        let _ = engine.move_layer(user_text, MoveTarget::Before(source_layer));

        let mut paint = Self {
            engine,
            paper,
            comment,
            code,
            target: comment,
            on_mask: false,
            extras: Vec::new(),
            source_layer,
            source_cards: Vec::new(),
            band: None,
            title_layer,
            title_obj,
            status_layer,
            status_obj,
            results_layer,
            results_label_obj,
            result_objs: vec![results_obj],
            inspect_layer,
            inspect_top_obj,
            inspect_top_label,
            inspect_label_obj,
            inspect_obj,
            tools_layer,
            tools_obj,
            layers_layer,
            layers_obj,
            ocr_layer,
            ocr_obj,
            user_text,
            live,
            live_scenes: Vec::new(),
            typesetter: None,
            prose_cache: std::collections::HashMap::new(),
            text_objs: Vec::new(),
            text_edit: None,
            lined: false,
            ink_counts: std::collections::HashMap::new(),
            palette: None,
            brush_strip: None,
            chrome_back: None,
            picker_sv: None,
            picker_hue: None,
            layer_back: None,
            grab: None,
            delta: (0.0, 0.0),
            rect_drag: None,
            resizing: None,
            previews: vec![BrushPreview::default(); tools::BRUSHES.len()],
            live_dab: Vec::new(),
            live_stroke: Vec::new(),
            brush_sel: 0,
            view,
            comment_visible: true,
            code_visible: true,
            type_scale: 1.0,
            last_tools: Tools::default(),
            snap_queue: VecDeque::new(),
            waiting_snap: None,
            ready_snaps: Vec::new(),
            pending_masks: Vec::new(),
            mask_restore: MaskRestore::Idle,
        };
        paint.replay(page);
        paint.apply_page_view(page);
        paint.apply_tools(&Tools::default());
        paint.sync_palette(&Tools::default());
        paint
    }

    fn layer_for(&self, layer: &str) -> LayerId {
        if layer == Pen::Code.layer_id() {
            self.code
        } else {
            self.comment
        }
    }

    fn host_for(&self, layer: &str) -> Option<LayerId> {
        if layer == Pen::Code.layer_id() {
            Some(self.code)
        } else if layer == Pen::Comment.layer_id() {
            Some(self.comment)
        } else {
            self.extras
                .iter()
                .find(|extra| extra.doc_id == layer)
                .map(|extra| extra.id)
        }
    }

    pub fn replay(&mut self, page: &Page) {
        self.replay_strokes(page);
        let layout = crate::edit::CardsLayout::of(&page.cards(), 1.0);
        let cards = page.cards();
        self.set_cards(
            layout
                .views
                .iter()
                .map(|v| CardRender {
                    x: v.layout.x,
                    y: v.layout.y,
                    w: v.layout.max_w,
                    body: CardBody::Text(crate::edit::numbered_source_from(
                        &v.text,
                        v.first_line,
                        None,
                        None,
                    )),
                })
                .chain(cards.iter().filter(|c| !c.is_code()).map(|c| CardRender {
                    x: c.x,
                    y: c.y,
                    w: c.w,
                    body: CardBody::Prose(c.text.clone()),
                }))
                .collect(),
        );
        self.engine.render(0.0);
    }

    fn replay_strokes(&mut self, page: &Page) {
        self.replay_strokes_where(page, false);
    }

    fn replay_extra_strokes(&mut self, page: &Page) {
        self.replay_strokes_where(page, true);
    }

    fn replay_strokes_where(&mut self, page: &Page, extras: bool) {
        if !page.has_ink() {
            return;
        }
        let Ok(strokes) = page.strokes() else {
            return;
        };
        for stroke in strokes {
            if Pen::from_str(&stroke.layer).is_none() != extras {
                continue;
            }
            let (ox, oy) = page.stroke_offset(&stroke.layer);
            self.paint_stroke(&stroke, ox, oy);
        }
    }

    /// Throw away raster layers and paint doc ink again. Host undo is
    /// doc snapshots; PaintEngine's UndoStack is not the history.
    pub fn rematerialize(&mut self, page: &Page) {
        self.cancel_snaps();
        let old_comment = self.comment;
        let old_code = self.code;
        self.comment = add_role_layer(&mut self.engine, Pen::Comment);
        self.code = add_role_layer(&mut self.engine, Pen::Code);
        let _ = self
            .engine
            .move_layer(self.comment, MoveTarget::Before(self.source_layer));
        let _ = self
            .engine
            .move_layer(self.code, MoveTarget::Before(self.source_layer));
        let _ = self
            .engine
            .move_layer(self.paper, MoveTarget::Before(self.comment));
        let _ = self.engine.remove_layer(old_comment);
        let _ = self.engine.remove_layer(old_code);
        if self.target == old_comment {
            self.target = self.comment;
        } else if self.target == old_code {
            self.target = self.code;
        }
        self.clear_extras();
        self.replay(page);
        self.replay_texts(page);
        self.apply_visibility();
        self.sync_overlay();
    }

    pub fn load_media(&mut self, page: &Page, clips: &[(literate_page::Media, Raster)]) {
        let keep = self.target;
        self.clear_extras();
        for (clip, raster) in clips {
            self.spawn_media(raster, clip, false);
        }
        self.replay_extra_strokes(page);
        self.replay_texts(page);
        if self.extras.iter().any(|e| e.id == keep) || keep == self.comment || keep == self.code {
            self.target = keep;
        } else {
            self.target = self.comment;
        }
        self.sync_overlay();
    }

    fn clear_extras(&mut self) {
        for extra in self.extras.drain(..) {
            let _ = self.engine.remove_layer(extra.id);
        }
    }

    fn paint_stroke(&mut self, stroke: &Stroke, ox: f64, oy: f64) {
        if stroke.points.is_empty() {
            return;
        }
        self.load_ink(&stroke.brush, stroke.size, stroke.erase);
        let Some(layer) = self.host_for(&stroke.layer) else {
            return;
        };
        if self.engine.begin_stroke(layer).is_err() {
            return;
        }
        self.engine.set_foreground_color(stroke.color);
        for p in &stroke.points {
            let world = p.clone().shifted(ox, oy);
            self.engine.stroke_to(point_op(&world));
        }
        self.engine.end_stroke();
    }

    fn load_ink(&mut self, brush: &str, size: f32, erase: bool) {
        let _ = self.engine.brush_load(brush);
        let _ = self.engine.brush_graph_set_input(
            "brush_settings",
            "stabilize",
            paint_core::brush::input_value::InputValue::Scalar(tools::STABILIZE),
        );
        let _ = self.engine.brush_graph_set_input(
            "brush_settings",
            "size",
            paint_core::brush::input_value::InputValue::Scalar(size),
        );
        self.engine.set_brush_blend_mode(if erase { 1 } else { 0 });
    }

    pub fn begin(&mut self) -> Result<(), String> {
        self.engine.commit_floating();
        self.engine.begin_stroke(self.stroke_layer())
    }

    pub fn move_to(&mut self, point: &Point, color: [f32; 4]) {
        self.engine.set_foreground_color(color);
        self.engine.stroke_to(point_op(point));
    }

    pub fn end(&mut self) {
        self.engine.end_stroke();
    }

    /// Re-render the page's cards: code cards are pre-rendered text (the
    /// host numbers/decorates them), prose cards carry raw Typst markup
    /// that rasterizes here into an image object.
    pub fn set_cards(&mut self, cards: Vec<CardRender>) {
        self.source_cards = cards;
        self.refresh_source_objects();
    }

    /// Rebuild `source_layer`'s object list from the cached cards + band.
    fn refresh_source_objects(&mut self) {
        let layout = crate::edit::SourceLayout::PAGE.scaled(self.type_scale);
        let cards = std::mem::take(&mut self.source_cards);
        let mut objects = Vec::with_capacity(cards.len() + 1);
        for card in &cards {
            let obj = match &card.body {
                CardBody::Text(text) => VectorObject::text(
                    theme::source_props(text.clone(), layout),
                    Affine::translate((card.x, card.y)),
                    solid(theme::INK),
                ),
                CardBody::Prose(markup) => self.prose_object(markup, card.x, card.y, card.w),
            };
            objects.push(obj);
        }
        self.source_cards = cards;
        if let Some((bx, by, text)) = &self.band {
            objects.push(VectorObject::text(
                theme::source_props(text.clone(), layout),
                Affine::translate((*bx, *by)),
                solid(theme::BAND),
            ));
        }
        if let Err(e) = self.engine.set_vector_objects(self.source_layer, objects) {
            log::warn!("source cards: {e}");
        }
    }

    /// Move the fn-extent band to `(x, y)` with pre-built `band_text`, or
    /// `None` to hide it.
    pub fn set_fn_band(&mut self, band: Option<(f64, f64, String)>) {
        self.band = band;
        self.refresh_source_objects();
    }

    /// Swap the live void's contents for the latest eval. Prims land as
    /// vector objects (paths/text, hit-testable, composited by the same
    /// vello path as every other vector layer); a scene that raised draws a
    /// quiet label under the results column instead.
    pub fn set_live(&mut self, scenes: &[LiveScene]) {
        let mut objects = Vec::new();
        // Parallel to `objects`: (scene fn, producing node's label).
        let mut owners: Vec<(String, String)> = Vec::new();
        let mut err_y = crate::edit::ResultsLayout::INSPECT.y;
        for scene in scenes {
            // `Tf` brackets: (exclusive end index, composed affine) —
            // a covered object's transform is `composed · its own`.
            let mut tfs: Vec<(usize, kurbo::Affine)> = Vec::new();
            for (i, lp) in scene.prims.iter().enumerate() {
                while tfs.last().is_some_and(|(end, _)| i >= *end) {
                    tfs.pop();
                }
                // A hatch is one prim in the scene walk, but this vector
                // layer has no clip+pattern object. Expand it to ordinary
                // vector lines here, the same resolution-independent form
                // the web print path uses. `Tf` bracket indices still count
                // scene prims; the expansion happens after that numbering.
                for expanded in literate_eval::expand_hatch_prim(&lp.prim) {
                    let mut object = self.draw_prim_object(&expanded);
                    if let DrawPrim::Tf { m, n } = &lp.prim {
                        let cur = tfs
                            .last()
                            .map(|(_, a)| *a)
                            .unwrap_or(kurbo::Affine::IDENTITY);
                        tfs.push((i + n + 1, cur * kurbo::Affine::new(*m)));
                    } else if let Some((_, m)) = tfs.last() {
                        object.transform = *m * object.transform;
                    }
                    objects.push(object);
                    owners.push((scene.name.clone(), lp.node.clone()));
                }
            }
            if let Some(err) = &scene.error {
                let mut props = theme::overlay_props();
                props.content = format!("{}: {err}", scene.name);
                objects.push(VectorObject::text(
                    props,
                    Affine::translate((crate::edit::ResultsLayout::INSPECT.x, err_y)),
                    solid(theme::FAIL),
                ));
                owners.push((scene.name.clone(), format!("raise {err}")));
                err_y += crate::edit::ResultsLayout::INSPECT.line_h;
            }
        }
        match self.engine.set_vector_objects(self.live, objects) {
            Ok(ids) => {
                self.live_scenes = ids
                    .into_iter()
                    .zip(owners)
                    .map(|(id, (name, node))| (id, name, node))
                    .collect();
            }
            Err(e) => log::warn!("live layer: {e}"),
        }
    }

    /// Plane-space click on the live void → `(live* fn, producing node)`.
    pub fn live_hit(&mut self, x: f64, y: f64) -> Option<(String, String)> {
        let obj = self.engine.hit_test_vector_object(self.live, x, y)?;
        self.live_scenes
            .iter()
            .find(|(id, _, _)| *id == obj)
            .map(|(_, name, node)| (name.clone(), node.clone()))
    }

    pub fn set_title(&mut self, text: &str) {
        self.engine
            .set_text_content(self.title_layer, self.title_obj, text.to_string());
    }

    pub fn set_status(&mut self, text: &str) {
        self.engine
            .set_text_content(self.status_layer, self.status_obj, text.to_string());
    }

    pub fn set_tools_overlay(&mut self, text: &str) {
        self.engine
            .set_text_content(self.tools_layer, self.tools_obj, text.to_string());
    }

    pub fn set_type_scale(&mut self, scale: f32) {
        self.type_scale = theme::clamp_type(scale);
        // Card text sizes are baked into each object's props, rebuild.
        self.refresh_source_objects();
        set_text_size(
            &mut self.engine,
            self.title_layer,
            self.title_obj,
            theme::TITLE_SIZE * self.type_scale,
        );
        set_text_size(
            &mut self.engine,
            self.ocr_layer,
            self.ocr_obj,
            theme::OVERLAY_SIZE * self.type_scale,
        );
        if let Some(obj) = self.results_label_obj {
            set_text_size(
                &mut self.engine,
                self.results_layer,
                obj,
                theme::LABEL_SIZE * self.type_scale,
            );
        }
        for obj in self.result_objs.clone() {
            set_text_size(
                &mut self.engine,
                self.results_layer,
                obj,
                theme::OVERLAY_SIZE * self.type_scale,
            );
        }
        set_text_size(
            &mut self.engine,
            self.inspect_layer,
            self.inspect_obj,
            theme::OVERLAY_SIZE * self.type_scale,
        );
        set_text_size(
            &mut self.engine,
            self.inspect_layer,
            self.inspect_top_obj,
            theme::OVERLAY_SIZE * self.type_scale,
        );
        if let Some(obj) = self.inspect_label_obj {
            set_text_size(
                &mut self.engine,
                self.inspect_layer,
                obj,
                theme::LABEL_SIZE * self.type_scale,
            );
        }
        if let Some(obj) = self.inspect_top_label {
            set_text_size(
                &mut self.engine,
                self.inspect_layer,
                obj,
                theme::LABEL_SIZE * self.type_scale,
            );
        }
        self.place_chrome();
    }

    fn place_chrome(&mut self) {
        let chrome = self.chrome_scale();
        set_text_size(
            &mut self.engine,
            self.status_layer,
            self.status_obj,
            theme::STATUS_SIZE * chrome,
        );
        set_text_size(
            &mut self.engine,
            self.tools_layer,
            self.tools_obj,
            theme::OVERLAY_SIZE * chrome,
        );
        set_text_size(
            &mut self.engine,
            self.layers_layer,
            self.layers_obj,
            theme::OVERLAY_SIZE * chrome,
        );
        let (ox, oy) = self.canvas_origin();
        let bar = self.hud_bar();
        set_text_xy(
            &mut self.engine,
            self.status_layer,
            self.status_obj,
            bar.x + ox,
            bar.status_y + oy,
        );
        set_text_xy(
            &mut self.engine,
            self.tools_layer,
            self.tools_obj,
            bar.x + ox,
            bar.tools_y + oy,
        );
        let (lx, ly) = self.hud_panel();
        set_text_xy(
            &mut self.engine,
            self.layers_layer,
            self.layers_obj,
            lx + ox,
            ly + oy,
        );
        let results = crate::edit::ResultsLayout::PAGE.scaled(self.type_scale);
        let above = theme::LABEL_ABOVE * self.type_scale as f64;
        if let Some(obj) = self.results_label_obj {
            set_text_xy(
                &mut self.engine,
                self.results_layer,
                obj,
                results.x,
                results.y - above,
            );
        }
        for (i, obj) in self.result_objs.clone().into_iter().enumerate() {
            set_text_xy(
                &mut self.engine,
                self.results_layer,
                obj,
                results.x,
                results.y + i as f64 * results.line_h,
            );
        }
        let inspect = crate::edit::ResultsLayout::INSPECT.scaled(self.type_scale);
        let top = crate::edit::ResultsLayout::PAGE.scaled(self.type_scale);
        set_text_xy(
            &mut self.engine,
            self.inspect_layer,
            self.inspect_obj,
            inspect.x,
            inspect.y,
        );
        set_text_xy(
            &mut self.engine,
            self.inspect_layer,
            self.inspect_top_obj,
            top.x,
            top.y,
        );
        if let Some(obj) = self.inspect_label_obj {
            set_text_xy(
                &mut self.engine,
                self.inspect_layer,
                obj,
                inspect.x,
                inspect.y - above,
            );
        }
        if let Some(obj) = self.inspect_top_label {
            set_text_xy(
                &mut self.engine,
                self.inspect_layer,
                obj,
                top.x,
                top.y - above,
            );
        }
    }

    pub fn apply_tools(&mut self, tools: &Tools) {
        self.last_tools = tools.clone();
        self.load_ink(tools.brush_name(), tools.size, tools.erase);
        self.sync_overlay();
        self.brush_sel = tools.brush;
        self.sync_chrome(tools);
        self.poll_brush_previews();
        if self.previews.iter().any(|p| !p.dab.is_empty()) {
            self.sync_brush_strip();
        }
    }

    pub fn brush_previews(&self) -> Vec<BrushPreview> {
        self.previews.clone()
    }

    pub fn live_brush(&self) -> (Vec<u8>, Vec<u8>) {
        (self.live_dab.clone(), self.live_stroke.clone())
    }

    pub fn poll_brush_previews(&mut self) {
        let mut changed = false;
        for (i, name) in tools::BRUSHES.iter().enumerate() {
            let dab = self.engine.brush_dab_thumbnail(name);
            if !dab.is_empty() && dab != self.previews[i].dab {
                self.previews[i].dab = dab;
                changed = true;
            }
            let stroke = self.engine.brush_thumbnail(name);
            if !stroke.is_empty() && stroke != self.previews[i].stroke {
                self.previews[i].stroke = stroke;
                changed = true;
            }
        }
        let live_dab = self.engine.brush_active_dab_preview();
        if !live_dab.is_empty() {
            self.live_dab = live_dab;
        }
        let live_stroke = self.engine.brush_stroke_preview();
        if !live_stroke.is_empty() {
            self.live_stroke = live_stroke;
        }
        if changed {
            self.sync_brush_strip();
        }
    }

    fn sync_brush_strip(&mut self) {
        if let Some(id) = self.brush_strip.take() {
            let _ = self.engine.remove_layer(id);
        }
        let Some(raster) = dab_strip(&self.previews, self.brush_sel, self.chrome_scale()) else {
            return;
        };
        let bar = self.hud_bar();
        let mut slot = self.brush_strip.take();
        self.paste_chrome(&mut slot, "brushes", raster, bar.x, bar.brush_y);
        self.brush_strip = slot;
    }

    pub fn snapshot_active(&mut self) {
        let Some(target) = self.snap_target() else {
            return;
        };
        let node = self.stroke_layer();
        self.snap_queue.push_back(SnapJob { target, node });
    }

    fn snap_target(&self) -> Option<SnapTarget> {
        if !self.on_mask {
            return None;
        }
        if let Some(extra) = self.extras.iter().find(|e| e.id == self.target) {
            if extra.doc_id.is_empty() {
                return None;
            }
            return Some(SnapTarget::MediaMask(extra.doc_id.clone()));
        }
        if self.target == self.comment {
            return Some(SnapTarget::RoleMask("comment".into()));
        }
        if self.target == self.code {
            return Some(SnapTarget::RoleMask("code".into()));
        }
        None
    }

    pub fn take_snaps(&mut self) -> Vec<LayerSnap> {
        self.pump_snaps();
        std::mem::take(&mut self.ready_snaps)
    }

    pub fn queue_mask(&mut self, host: LayerId, raster: Raster, x: f64, y: f64) {
        if raster.is_empty() {
            return;
        }
        self.pending_masks.push(MaskJob {
            host,
            raster,
            x: x.round() as i32,
            y: y.round() as i32,
        });
    }

    pub fn snaps_pending(&self) -> bool {
        self.waiting_snap.is_some()
            || !self.snap_queue.is_empty()
            || !self.pending_masks.is_empty()
            || !matches!(self.mask_restore, MaskRestore::Idle)
    }

    pub fn extra_host(&self, doc_id: &str) -> Option<LayerId> {
        self.extras
            .iter()
            .find(|e| e.doc_id == doc_id)
            .map(|e| e.id)
    }

    pub fn role_host(&self, role: &str) -> LayerId {
        self.layer_for(role)
    }

    pub fn apply_page_view(&mut self, page: &Page) {
        let (px, py, z) = page.view();
        if !self.view.flat {
            self.view.pan_x = px as f32;
            self.view.pan_y = py as f32;
            self.view.zoom = View::clamp_zoom(z as f32);
        }
        let (ox, oy, w, h) = page.canvas_rect();
        self.engine.resize_canvas(CanvasRect::from_xywh(
            ox.round() as i32,
            oy.round() as i32,
            w,
            h,
        ));
        self.sync_view_window();
        self.apply_page_layers(page);
        self.apply_view();
    }

    /// Flat-export mode for the GPUI canvas: the presented image is the
    /// whole canvas, so the view transform stays identity. The shell has
    /// real widgets for palette/brush/layers/status, so the in-canvas
    /// chrome is hidden too (and `hit_chrome`/`paste_chrome` no-op).
    #[cfg(feature = "gpui")]
    pub fn set_flat(&mut self) {
        self.view.flat = true;
        self.view.pan_x = 0.0;
        self.view.pan_y = 0.0;
        self.view.zoom = 1.0;
        for id in [self.status_layer, self.tools_layer, self.layers_layer]
            .into_iter()
            .chain(
                [
                    self.palette,
                    self.brush_strip,
                    self.chrome_back,
                    self.picker_sv,
                    self.picker_hue,
                    self.layer_back,
                ]
                .into_iter()
                .flatten(),
            )
        {
            self.engine.set_layer_visible(id, false);
        }
        self.apply_view();
    }

    pub fn apply_page_layers(&mut self, page: &Page) {
        self.comment_visible = page.layer_visible("comment");
        self.code_visible = page.layer_visible("code");
        self.apply_visibility();
        self.note_ink(page);
    }

    /// Recount doc strokes per layer for the panel's `·N` badges.
    /// Called on load and after each finished stroke.
    pub fn note_ink(&mut self, page: &Page) {
        self.ink_counts.clear();
        if let Ok(strokes) = page.strokes() {
            for stroke in strokes {
                *self.ink_counts.entry(stroke.layer).or_default() += 1;
            }
        }
    }

    /// Provisional OCR text under the ink it came from. Not doc state,
    /// the host holds the pending string and writes it on accept.
    pub fn set_ocr(&mut self, text: &str, x: f64, y: f64) {
        self.engine
            .set_text_content(self.ocr_layer, self.ocr_obj, text.to_string());
        set_text_xy(&mut self.engine, self.ocr_layer, self.ocr_obj, x, y);
    }

    pub fn clear_ocr(&mut self) {
        self.engine
            .set_text_content(self.ocr_layer, self.ocr_obj, String::new());
    }

    /// Stamp a new text object at the plane point, or resume editing the one
    /// already there. `new_id` is a fresh texts id the host minted,
    /// ignored when a persisted object is hit. Returns the doc id being
    /// edited; the object list and caret overlay update immediately.
    pub fn begin_text(&mut self, x: f64, y: f64, color: [f32; 4], new_id: &str) -> Option<String> {
        if let Some(obj) = self.engine.hit_test_vector_object(self.user_text, x, y) {
            if let Some((doc_id, _)) = self.text_objs.iter().find(|(_, o)| *o == obj) {
                let doc_id = doc_id.clone();
                let entry = self
                    .engine
                    .text_objects(self.user_text)
                    .into_iter()
                    .find(|e| e.object == obj);
                // Resume at the object's own geometry, the click only picks
                // *which* text, it must not move or restyle it.
                let (x, y) = self
                    .engine
                    .vector_object_info(self.user_text, obj)
                    .map(|(_, _, _, _, m)| (m[2] as f64, m[5] as f64))
                    .unwrap_or((x, y));
                let saved = entry
                    .as_ref()
                    .map(|e| e.content.clone())
                    .unwrap_or_default();
                let size = entry
                    .as_ref()
                    .map(|e| e.size)
                    .unwrap_or(theme::OVERLAY_SIZE * self.type_scale);
                let color = entry
                    .as_ref()
                    .map(|e| {
                        let [r, g, b, a] = e.color;
                        [
                            r as f32 / 255.0,
                            g as f32 / 255.0,
                            b as f32 / 255.0,
                            a as f32 / 255.0,
                        ]
                    })
                    .unwrap_or(color);
                self.text_edit = Some(TextEdit {
                    doc_id: doc_id.clone(),
                    obj,
                    x,
                    y,
                    size,
                    color,
                    content: saved.clone(),
                    saved,
                });
                self.sync_overlay();
                return Some(doc_id);
            }
        }
        let mut props = theme::overlay_props_scaled(self.type_scale);
        props.content = String::new();
        let [r, g, b, a] = color;
        let color8 = [
            (r * 255.0) as u8,
            (g * 255.0) as u8,
            (b * 255.0) as u8,
            (a * 255.0) as u8,
        ];
        let obj = self
            .engine
            .add_text_object(self.user_text, props, x, y, color8)?;
        let doc_id = new_id.to_string();
        self.text_objs.push((doc_id.clone(), obj));
        self.text_edit = Some(TextEdit {
            doc_id: doc_id.clone(),
            obj,
            x,
            y,
            size: theme::OVERLAY_SIZE * self.type_scale,
            color,
            content: String::new(),
            saved: String::new(),
        });
        self.sync_overlay();
        Some(doc_id)
    }

    pub fn text_editing(&self) -> bool {
        self.text_edit.is_some()
    }

    /// Append typed text to the live object; PaintEngine reshapes per keystroke
    /// and coalesces the run into one undo step.
    pub fn text_append(&mut self, s: &str) {
        let Some(edit) = self.text_edit.as_mut() else {
            return;
        };
        edit.content.push_str(s);
        let (layer, obj, content) = (self.user_text, edit.obj, edit.content.clone());
        self.engine.set_text_content(layer, obj, content);
        self.sync_overlay();
    }

    pub fn text_backspace(&mut self) {
        let Some(edit) = self.text_edit.as_mut() else {
            return;
        };
        edit.content.pop();
        let (layer, obj, content) = (self.user_text, edit.obj, edit.content.clone());
        self.engine.set_text_content(layer, obj, content);
        self.sync_overlay();
    }

    /// Finish editing. A new object left empty abandons without a commit;
    /// a resumed one emptied to nothing commits as a delete; otherwise the
    /// host persists the returned record.
    pub fn commit_text(&mut self) -> Option<TextCommit> {
        let edit = self.text_edit.take()?;
        self.sync_overlay();
        if edit.content.trim().is_empty() {
            self.engine
                .set_text_content(self.user_text, edit.obj, String::new());
            return if edit.saved.is_empty() {
                None
            } else {
                self.text_objs.retain(|(_, o)| *o != edit.obj);
                Some(TextCommit::Delete(edit.doc_id))
            };
        }
        Some(TextCommit::Upsert {
            id: edit.doc_id,
            x: edit.x,
            y: edit.y,
            size: edit.size,
            color: edit.color,
            content: edit.content,
        })
    }

    /// Escape: restore the pre-edit content, drop the session, persist
    /// nothing. An abandoned empty object is invisible and vanishes on the
    /// next rematerialize.
    pub fn cancel_text(&mut self) {
        if let Some(edit) = self.text_edit.take() {
            self.engine
                .set_text_content(self.user_text, edit.obj, edit.saved);
            self.sync_overlay();
        }
    }

    /// Rebuild the user-text layer from `page.texts()`, called wherever the
    /// extras rebuild (`load_media`, which `rematerialize` flows through on
    /// undo/restore/checkpoint).
    fn replay_texts(&mut self, page: &Page) {
        let _ = self.engine.remove_layer(self.user_text);
        let (layer, _) =
            self.engine
                .add_text_layer(theme::overlay_props(), 0.0, 0.0, theme::INK, None);
        self.engine.set_layer_name(layer, "text");
        let _ = self
            .engine
            .move_layer(layer, MoveTarget::Before(self.source_layer));
        self.user_text = layer;
        self.text_objs.clear();
        self.text_edit = None;
        let Ok(texts) = page.texts() else {
            return;
        };
        for text in texts {
            let mut props = theme::overlay_props_scaled(self.type_scale);
            props.content = text.content;
            props.size = text.size;
            let [r, g, b, a] = text.color;
            let color8 = [
                (r * 255.0) as u8,
                (g * 255.0) as u8,
                (b * 255.0) as u8,
                (a * 255.0) as u8,
            ];
            if let Some(obj) =
                self.engine
                    .add_text_object(self.user_text, props, text.x, text.y, color8)
            {
                self.text_objs.push((text.id, obj));
            }
        }
    }

    /// Lined-paper guides on/off; redrawn by `sync_overlay`.
    pub fn set_lined(&mut self, lined: bool) {
        self.lined = lined;
        self.sync_overlay();
    }

    #[allow(dead_code)]
    pub fn lined(&self) -> bool {
        self.lined
    }

    pub fn camera(&self) -> (f64, f64, f64) {
        (
            self.view.pan_x as f64,
            self.view.pan_y as f64,
            View::clamp_zoom(self.view.zoom) as f64,
        )
    }

    fn cancel_snaps(&mut self) {
        self.snap_queue.clear();
        self.waiting_snap = None;
        self.ready_snaps.clear();
        self.pending_masks.clear();
        self.mask_restore = MaskRestore::Idle;
        self.engine.set_isolated_node(None);
        let _ = self.engine.poll_export_result();
    }

    fn pump_snaps(&mut self) {
        self.pump_export_snap();
        self.pump_mask_restore();
        if self.waiting_snap.is_none() {
            if let Some(job) = self.snap_queue.pop_front() {
                self.engine.set_isolated_node(Some(job.node));
                self.engine.start_export();
                self.engine.set_isolated_node(None);
                self.waiting_snap = Some(job);
            }
        }
    }

    fn pump_export_snap(&mut self) {
        if self.waiting_snap.is_none() {
            return;
        }
        let Some(img) = self.engine.poll_export_result() else {
            return;
        };
        let job = self.waiting_snap.take().unwrap();
        let mut rgba = img.rgba;
        if matches!(
            job.target,
            SnapTarget::MediaMask(_) | SnapTarget::RoleMask(_)
        ) {
            crate::media::luma_to_alpha(&mut rgba);
        }
        let Some((w, h, dx, dy, out)) = crate::media::trim_rgba(img.width, img.height, &rgba)
        else {
            return;
        };
        self.ready_snaps.push(LayerSnap {
            target: job.target,
            raster: Raster {
                width: w,
                height: h,
                rgba: out,
            },
            x: dx as f64,
            y: dy as f64,
        });
    }

    fn pump_mask_restore(&mut self) {
        match self.mask_restore {
            MaskRestore::Idle => {
                let Some(job) = self.pending_masks.pop() else {
                    return;
                };
                let temp = self.engine.paste_image(
                    job.raster.width,
                    job.raster.height,
                    &job.raster.rgba,
                    job.x,
                    job.y,
                    None,
                );
                self.engine.set_layer_visible(temp, false);
                self.engine.set_layer_name(temp, "mask-restore");
                self.engine.alpha_to_selection(temp);
                self.mask_restore = MaskRestore::Wait {
                    host: job.host,
                    temp,
                };
            }
            MaskRestore::Wait { host, temp } => {
                if !self.engine.has_selection() {
                    return;
                }
                let _ = self.engine.add_mask(host);
                let _ = self.engine.remove_layer(temp);
                self.engine.clear_selection();
                self.mask_restore = MaskRestore::Idle;
            }
        }
    }

    pub fn canvas_h(&self) -> f64 {
        self.view.canvas_h as f64
    }

    pub fn canvas_w(&self) -> f64 {
        self.view.canvas_w as f64
    }

    /// Canvas-space scale for chrome: counteracts view zoom so the HUD
    /// holds a constant size on screen.
    fn chrome_scale(&self) -> f32 {
        theme::clamp_type(self.type_scale) / View::clamp_zoom(self.view.zoom)
    }

    /// The canvas rect as it appears on screen, clipped to the window.
    /// PaintEngine composites only the canvas window, so chrome anchored to a
    /// screen edge outside it is clipped away; anchoring inside this rect
    /// keeps it visible whether the window is larger or smaller than the
    /// canvas.
    fn canvas_screen_rect(&self) -> (f64, f64, f64, f64) {
        let (x0, y0) = self.view.screen_from_canvas(0.0, 0.0);
        let (x1, y1) = self
            .view
            .screen_from_canvas(self.view.canvas_w as f64, self.view.canvas_h as f64);
        (
            x0.max(0.0),
            y0.max(0.0),
            x1.min(self.view.screen_w as f64),
            y1.min(self.view.screen_h as f64),
        )
    }

    fn hud_bar(&self) -> tools::BottomBar {
        let (x0, _, _, y1) = self.canvas_screen_rect();
        let (x, floor) = self.view.canvas_from_screen(x0 + 16.0, (y1 - 8.0).max(8.0));
        tools::bottom_bar_at(x, floor, self.chrome_scale())
    }

    fn hud_panel(&self) -> (f64, f64) {
        let s = crate::theme::clamp_type(self.type_scale) as f64;
        let w = tools::PANEL_W * s.max(1.0);
        let (x0, y0, x1, _) = self.canvas_screen_rect();
        self.view
            .canvas_from_screen((x1 - w - 20.0).max(x0 + 8.0), y0 + 48.0)
    }

    /// `x`/`y` are plane coords; chrome geometry is window-local, so the
    /// window origin comes back out before hit-testing.
    pub fn hit_chrome(&self, x: f64, y: f64) -> Option<ChromeHit> {
        if self.view.flat {
            return None;
        }
        let (wox, woy) = self.canvas_origin();
        let (x, y) = (x - wox, y - woy);
        let n = self.layers().len();
        let s = self.chrome_scale() as f64;
        let (ox, oy) = self.hud_panel();
        let (pw, ph) = tools::layer_panel_size(n, self.chrome_scale());
        if n > 0 && x >= ox && x <= ox + pw && y >= oy && y <= oy + ph {
            let row = tools::ROW_H * s;
            let i = ((y - oy - 6.0 * s) / row).floor() as i32 - 1;
            if i >= 0 && (i as usize) < n {
                return Some(ChromeHit::Layer {
                    index: i as usize,
                    vis: x < ox + 28.0 * s,
                });
            }
        }
        let bar = self.hud_bar();
        if let Some(hit) = tools::hit_picker_at(x, y, &bar) {
            return Some(ChromeHit::Picker(hit));
        }
        if let Some(i) = tools::hit_row_at(
            x,
            y,
            (bar.x, bar.brush_y),
            tools::THUMB * bar.s,
            tools::CHIP_GAP * bar.s,
            tools::BRUSHES.len(),
        ) {
            return Some(ChromeHit::Brush(i));
        }
        if let Some(i) = tools::hit_row_at(
            x,
            y,
            (bar.x, bar.palette_y),
            tools::CHIP * bar.s,
            tools::CHIP_GAP * bar.s,
            tools::PALETTE.len(),
        ) {
            return Some(ChromeHit::Swatch(i));
        }
        None
    }

    fn paste_chrome(
        &mut self,
        slot: &mut Option<LayerId>,
        name: &str,
        raster: Raster,
        x: f64,
        y: f64,
    ) {
        if let Some(id) = slot.take() {
            let _ = self.engine.remove_layer(id);
        }
        if self.view.flat || raster.width == 0 || raster.height == 0 || raster.rgba.is_empty() {
            return;
        }
        let (ox, oy) = self.canvas_origin();
        let id = self.engine.paste_image(
            raster.width,
            raster.height,
            &raster.rgba,
            (x + ox) as i32,
            (y + oy) as i32,
            None,
        );
        self.engine.set_layer_name(id, name);
        *slot = Some(id);
    }

    pub fn sync_chrome(&mut self, tools: &Tools) {
        self.place_chrome();
        self.sync_palette(tools);
        self.sync_picker(tools);
        self.sync_help_back();
        self.sync_layer_panel();
    }

    fn sync_help_back(&mut self) {
        let bar = self.hud_bar();
        let (x, y, w, h) = tools::chrome_back_from(&bar);
        let raster = tools::fill_raster(
            w.max(1.0) as u32,
            h.max(1.0) as u32,
            [0, 0, 0, tools::BACK_ALPHA],
        );
        let mut slot = self.chrome_back.take();
        self.paste_chrome(&mut slot, "help-back", raster, x, y);
        self.chrome_back = slot;
    }

    fn sync_picker(&mut self, tools: &Tools) {
        let bar = self.hud_bar();
        let (sx, sy, _, _) = tools::picker_sv_rect_from(&bar);
        let (hx, hy, _, _) = tools::picker_hue_rect_from(&bar);
        let mut sv = self.picker_sv.take();
        self.paste_chrome(
            &mut sv,
            "picker-sv",
            tools::picker_sv_raster(tools.hsv, self.chrome_scale()),
            sx,
            sy,
        );
        self.picker_sv = sv;
        let mut hue = self.picker_hue.take();
        self.paste_chrome(
            &mut hue,
            "picker-hue",
            tools::picker_hue_raster(tools.hsv, self.chrome_scale()),
            hx,
            hy,
        );
        self.picker_hue = hue;
    }

    pub fn sync_layer_panel(&mut self) {
        let rows = self.layers();
        let n = rows.len();
        let s = self.chrome_scale() as f64;
        let (ox, oy) = self.hud_panel();
        let (w, h) = tools::layer_panel_size(n, self.chrome_scale());
        let raster = tools::fill_raster(
            (w + 16.0 * s).max(1.0) as u32,
            (h + 8.0 * s).max(1.0) as u32,
            [0, 0, 0, tools::BACK_ALPHA],
        );
        let mut slot = self.layer_back.take();
        self.paste_chrome(&mut slot, "layer-back", raster, ox - 8.0 * s, oy - 8.0 * s);
        self.layer_back = slot;
        let mut lines = vec!["layers".to_string()];
        for row in rows {
            let eye = if row.visible { "●" } else { "○" };
            let mark = if row.active { ">" } else { " " };
            let count = if row.ink > 0 {
                format!("  ·{}", row.ink)
            } else {
                String::new()
            };
            lines.push(format!("{eye} {mark} {}{count}", row.name));
        }
        self.engine
            .set_text_content(self.layers_layer, self.layers_obj, lines.join("\n"));
        let (wox, woy) = self.canvas_origin();
        set_text_xy(
            &mut self.engine,
            self.layers_layer,
            self.layers_obj,
            ox + wox,
            oy + woy,
        );
    }

    pub fn sync_palette(&mut self, tools: &Tools) {
        let bar = self.hud_bar();
        let raster = tools::strip_raster(tools.swatch_index(), self.chrome_scale());
        let mut slot = self.palette.take();
        self.paste_chrome(&mut slot, "palette", raster, bar.x, bar.palette_y);
        self.palette = slot;
    }

    pub fn set_role_target(&mut self, pen: Pen) {
        self.target = self.layer_for(pen.layer_id());
        self.on_mask = false;
    }

    pub fn records_ink(&self) -> bool {
        self.ink_doc_id().is_some()
    }

    pub fn records_raster(&self) -> bool {
        self.on_mask
    }

    pub fn ink_doc_id(&self) -> Option<String> {
        if self.on_mask {
            return None;
        }
        if self.target == self.comment {
            return Some(Pen::Comment.layer_id().into());
        }
        if self.target == self.code {
            return Some(Pen::Code.layer_id().into());
        }
        self.extras
            .iter()
            .find(|e| e.id == self.target)
            .and_then(|e| {
                if e.doc_id.is_empty() {
                    None
                } else {
                    Some(e.doc_id.clone())
                }
            })
    }

    fn stroke_layer(&self) -> LayerId {
        if self.on_mask {
            self.engine.host_mask_id(self.target).unwrap_or(self.target)
        } else {
            self.target
        }
    }

    pub fn layer_list(&self) -> String {
        let mut parts: Vec<String> = self
            .layers()
            .into_iter()
            .map(|row| {
                let mark = mark_layer(&row.name, row.active);
                if row.visible {
                    mark
                } else {
                    format!("{mark} (hidden)")
                }
            })
            .collect();
        if self.on_mask {
            parts.push("mask*".into());
        }
        parts.join("  ")
    }

    pub fn layers(&self) -> Vec<LayerRow> {
        let ink_of = |id: &str| self.ink_counts.get(id).copied().unwrap_or(0);
        let mut rows = vec![
            LayerRow {
                name: "comments".into(),
                active: self.target == self.comment && !self.on_mask,
                visible: self.comment_visible,
                ink: ink_of(Pen::Comment.layer_id()),
            },
            LayerRow {
                name: "code".into(),
                active: self.target == self.code && !self.on_mask,
                visible: self.code_visible,
                ink: ink_of(Pen::Code.layer_id()),
            },
        ];
        for extra in &self.extras {
            rows.push(LayerRow {
                name: extra.name.clone(),
                active: extra.id == self.target && !self.on_mask,
                visible: extra.visible,
                ink: ink_of(&extra.doc_id),
            });
        }
        rows
    }

    pub fn select_index(&mut self, i: usize) -> Option<String> {
        let (name, id) = self.layer_at(i)?;
        self.target = id;
        self.on_mask = false;
        Some(name)
    }

    pub fn set_index_visible(&mut self, i: usize, on: bool) -> Option<String> {
        let name = match i {
            0 => {
                self.comment_visible = on;
                "comments".into()
            }
            1 => {
                self.code_visible = on;
                "code".into()
            }
            _ => {
                let extra = self.extras.get_mut(i.checked_sub(2)?)?;
                extra.visible = on;
                extra.name.clone()
            }
        };
        self.apply_visibility();
        Some(name)
    }

    #[allow(dead_code)]
    pub fn set_named_visible(&mut self, name: &str, on: bool) -> Option<String> {
        let want = fold_name(name);
        let i = self
            .layers()
            .into_iter()
            .position(|row| fold_name(&row.name) == want)?;
        self.set_index_visible(i, on)
    }

    fn layer_at(&self, i: usize) -> Option<(String, LayerId)> {
        match i {
            0 => Some(("comments".into(), self.comment)),
            1 => Some(("code".into(), self.code)),
            _ => self
                .extras
                .get(i - 2)
                .map(|extra| (extra.name.clone(), extra.id)),
        }
    }

    pub fn add_layer(&mut self, clip: &literate_page::Media) -> String {
        self.spawn_media(&Raster::blank(), clip, true)
    }

    pub fn extra_clip_id(&self, index: usize) -> Option<String> {
        let extra = self.extras.get(index.checked_sub(2)?)?;
        if extra.doc_id.is_empty() {
            None
        } else {
            Some(extra.doc_id.clone())
        }
    }

    pub fn cycle_target(&mut self, dir: i32) -> String {
        let n = 2 + self.extras.len();
        let cur = if self.target == self.comment {
            0
        } else if self.target == self.code {
            1
        } else {
            self.extras
                .iter()
                .position(|extra| extra.id == self.target)
                .map(|i| i + 2)
                .unwrap_or(0)
        };
        let next = (cur as i32 + dir).rem_euclid(n as i32) as usize;
        self.select_index(next).unwrap_or_else(|| "comments".into())
    }

    pub fn mask_active(&mut self) -> Result<String, String> {
        if self.engine.host_mask_id(self.target).is_none() {
            self.engine.add_mask(self.target)?;
        }
        self.on_mask = !self.on_mask;
        if self.on_mask {
            Ok("painting the mask".into())
        } else {
            Ok("painting the layer".into())
        }
    }

    pub fn paste_raster(&mut self, raster: &Raster, clip: &literate_page::Media) -> String {
        self.spawn_media(raster, clip, true)
    }

    fn spawn_media(
        &mut self,
        raster: &Raster,
        clip: &literate_page::Media,
        select: bool,
    ) -> String {
        self.engine.commit_floating();
        let id = if clip.hash.is_empty() || raster.rgba.is_empty() {
            self.engine.add_raster_layer(None)
        } else {
            self.engine.paste_image(
                raster.width,
                raster.height,
                &raster.rgba,
                clip.x.round() as i32,
                clip.y.round() as i32,
                None,
            )
        };
        self.engine.set_layer_name(id, &clip.name);
        self.engine.set_layer_visible(id, clip.visible);
        let _ = self
            .engine
            .move_layer(id, MoveTarget::Before(self.source_layer));
        self.extras.push(Extra {
            name: clip.name.clone(),
            id,
            visible: clip.visible,
            doc_id: clip.id.clone(),
            hash: clip.hash.clone(),
            x: clip.x,
            y: clip.y,
        });
        if select {
            self.target = id;
            self.on_mask = false;
        }
        self.sync_layer_panel();
        clip.name.clone()
    }

    pub fn begin_move(&mut self, x: f64, y: f64) -> Result<(), String> {
        if let Some(handle) = self.handle_at(x, y) {
            if !self.engine.has_floating() {
                // May stay pending until the GPU resolves the layer's
                // content bounds, it activates on the next render poll,
                // and `drag_move` applies the stored scale once it does.
                let _ = self.engine.begin_transform(self.target);
            }
            if let Some(b) = self.target_bounds() {
                self.resizing = Some(Resize {
                    handle,
                    bounds: b,
                    sx: 1.0,
                    sy: 1.0,
                });
                self.grab = None;
                self.sync_overlay();
                return Ok(());
            }
        }
        if let Some(id) = self.extra_at(x, y) {
            self.target = id;
            self.on_mask = false;
        }
        if self.records_ink() || self.extras.iter().any(|e| e.id == self.target) {
            if !self.engine.has_floating() {
                let _ = self.engine.begin_transform(self.target);
            }
            self.grab = Some((x, y));
            self.delta = (0.0, 0.0);
            self.sync_overlay();
            return Ok(());
        }
        Err("select a layer to move".into())
    }

    pub fn drag_move(&mut self, x: f64, y: f64) {
        if let Some(rs) = &mut self.resizing {
            let (fx, fy) = rs.handle.fixed(rs.bounds);
            let (hx, hy) = rs.handle.point(rs.bounds);
            let mut sx = if rs.handle.scales_x() && hx != fx {
                (x - fx) / (hx - fx)
            } else {
                1.0
            };
            let mut sy = if rs.handle.scales_y() && hy != fy {
                (y - fy) / (hy - fy)
            } else {
                1.0
            };
            // Keep the result drawable: at least ~2 plane px on the scaled
            // axis, and don't flip through the fixed point.
            let (x0, y0, x1, y1) = rs.bounds;
            if (x1 - x0) * sx.abs() < 2.0 {
                sx = 2.0 / (x1 - x0).max(1.0);
            }
            if (y1 - y0) * sy.abs() < 2.0 {
                sy = 2.0 / (y1 - y0).max(1.0);
            }
            sx = sx.clamp(0.01, 64.0);
            sy = sy.clamp(0.01, 64.0);
            rs.sx = sx;
            rs.sy = sy;
            // The transform session can still be pending while the GPU
            // resolves content bounds; the stored scale is applied to the
            // preview the moment it activates.
            if self.engine.has_floating() {
                self.engine
                    .update_floating_matrix(Transform::from_affine(scale_about(fx, fy, sx, sy)));
            }
            self.sync_overlay();
            return;
        }
        let Some((ox, oy)) = self.grab else {
            return;
        };
        self.delta = (x - ox, y - oy);
        if !self.engine.has_floating() {
            return;
        }
        let dx = self.delta.0 as f32;
        let dy = self.delta.1 as f32;
        self.engine
            .update_floating_matrix(Transform::from_affine(affine_translate(dx, dy)));
    }

    pub fn end_move(&mut self) -> MoveCommit {
        if let Some(rs) = self.resizing.take() {
            self.delta = (0.0, 0.0);
            let (fx, fy) = rs.handle.fixed(rs.bounds);
            if (rs.sx - 1.0).abs() < 0.01 && (rs.sy - 1.0).abs() < 0.01 {
                self.engine.cancel_floating();
                self.sync_overlay();
                return MoveCommit::None;
            }
            if let Some(layer) = self.ink_layer_name() {
                self.engine.cancel_floating();
                self.sync_overlay();
                return MoveCommit::ResizedInk {
                    layer: layer.into(),
                    sx: rs.sx,
                    sy: rs.sy,
                    ax: fx,
                    ay: fy,
                };
            }
            // A session that activated after the last drag event still
            // holds identity, give it the final scale before committing.
            if self.engine.has_floating() {
                self.engine
                    .update_floating_matrix(Transform::from_affine(scale_about(
                        fx, fy, rs.sx, rs.sy,
                    )));
            }
            self.engine.commit_floating();
            self.sync_overlay();
            if let Some(extra) = self.extras.iter_mut().find(|e| e.id == self.target) {
                if extra.doc_id.is_empty() {
                    return MoveCommit::None;
                }
                // The committed rect is what the preview showed, the drag
                // math, not a GPU readback (which may lag the pointer).
                let (x0, y0, x1, y1) = rs.bounds;
                let (nx0, nx1) = (fx + (x0 - fx) * rs.sx, fx + (x1 - fx) * rs.sx);
                let (ny0, ny1) = (fy + (y0 - fy) * rs.sy, fy + (y1 - fy) * rs.sy);
                let (nx0, nx1) = (nx0.min(nx1), nx0.max(nx1));
                let (ny0, ny1) = (ny0.min(ny1), ny0.max(ny1));
                extra.x = nx0;
                extra.y = ny0;
                return MoveCommit::ResizedMedia {
                    id: extra.doc_id.clone(),
                    x: extra.x,
                    y: extra.y,
                    w: (nx1 - nx0).round().max(1.0) as u32,
                    h: (ny1 - ny0).round().max(1.0) as u32,
                    sx: rs.sx,
                    sy: rs.sy,
                };
            }
            return MoveCommit::None;
        }
        let (dx, dy) = self.delta;
        self.grab = None;
        self.delta = (0.0, 0.0);
        if dx.abs() < 0.5 && dy.abs() < 0.5 {
            self.engine.cancel_floating();
            self.sync_overlay();
            return MoveCommit::None;
        }
        if let Some(layer) = self.ink_layer_name() {
            self.engine.cancel_floating();
            self.sync_overlay();
            return MoveCommit::Ink {
                layer: layer.into(),
                dx,
                dy,
            };
        }
        self.engine.commit_floating();
        self.sync_overlay();
        if let Some(extra) = self.extras.iter_mut().find(|e| e.id == self.target) {
            extra.x += dx;
            extra.y += dy;
            if extra.doc_id.is_empty() {
                return MoveCommit::None;
            }
            return MoveCommit::Media {
                id: extra.doc_id.clone(),
                x: extra.x,
                y: extra.y,
            };
        }
        MoveCommit::None
    }

    /// Rectangle-tool drag, plane coords. The overlay shows a live preview;
    /// `end_rect` returns the normalized plane rect when it has real area.
    pub fn begin_rect(&mut self, x: f64, y: f64) {
        self.resizing = None;
        self.rect_drag = Some((x, y, x, y));
        self.sync_overlay();
    }

    pub fn drag_rect(&mut self, x: f64, y: f64) {
        if let Some((ax, ay, _, _)) = self.rect_drag {
            self.rect_drag = Some((ax, ay, x, y));
            self.sync_overlay();
        }
    }

    pub fn end_rect(&mut self) -> Option<(f64, f64, f64, f64)> {
        let (ax, ay, bx, by) = self.rect_drag.take()?;
        self.sync_overlay();
        let (x0, x1) = (ax.min(bx), ax.max(bx));
        let (y0, y1) = (ay.min(by), ay.max(by));
        (x1 - x0 >= 2.0 && y1 - y0 >= 2.0).then_some((x0, y0, x1, y1))
    }

    /// Plane-space bounds the move tool shows handles on.
    fn target_bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let b = self.engine.layer_bounds(self.target)?;
        Some((b.x0() as f64, b.y0() as f64, b.x1() as f64, b.y1() as f64))
    }

    /// Plane bounds of the current move-tool target, for window tracking
    /// after a move or resize.
    pub fn target_rect(&self) -> Option<(f64, f64, f64, f64)> {
        self.target_bounds()
    }

    /// Is a resize handle of the current target under the plane point?
    fn handle_at(&self, x: f64, y: f64) -> Option<Handle> {
        if !self.last_tools.moving() {
            return None;
        }
        let b = self.target_bounds()?;
        let h = 8.0 / View::clamp_zoom(self.view.zoom) as f64;
        Handle::ALL.into_iter().find(|handle| {
            let (cx, cy) = handle.point(b);
            (x - cx).abs() <= h && (y - cy).abs() <= h
        })
    }

    /// Selection outline + resize handles, the rect-tool preview, the text
    /// caret, and the lined-paper rules, all in plane coords on the tool
    /// overlay channel.
    fn sync_overlay(&mut self) {
        let mut prims = Vec::new();
        let z = View::clamp_zoom(self.view.zoom) as f64;
        if self.lined {
            let (ox, oy) = self.canvas_origin();
            let (cw, ch) = self.engine.canvas_dimensions();
            let pitch = tools::LINE_PITCH;
            // Rules sit on the pitch grid aligned to plane y=0.
            let mut y = (oy / pitch).floor() * pitch;
            while y < oy + ch as f64 {
                let mut rule = OverlayPrimitive::new(
                    KIND_FILLED_RECT,
                    FLAG_CANVAS_SPACE,
                    [ox as f32, (y - 0.5) as f32],
                    [(ox + cw as f64) as f32, (y + 0.5) as f32],
                );
                rule.color = theme::RULE;
                prims.push(rule);
                y += pitch;
            }
        }
        if let Some(edit) = &self.text_edit {
            // Caret at the text's shaped right edge (origin when empty).
            let mut cx = edit.x;
            let mut cy = edit.y;
            let mut ch = edit.size as f64 * 1.25;
            if let Some((_, _, w, h, affine)) =
                self.engine.vector_object_info(self.user_text, edit.obj)
            {
                let (px, py) = paint_core::transform::affine_transform(&affine, w, 0.0);
                cx = px as f64;
                cy = py as f64;
                ch = (h as f64).max(edit.size as f64 * 1.25);
            }
            let w2 = (1.2 / z).max(0.5);
            let mut caret = OverlayPrimitive::new(
                KIND_FILLED_RECT,
                FLAG_CANVAS_SPACE,
                [(cx + 1.0) as f32, cy as f32],
                [(cx + 1.0 + w2) as f32, (cy + ch) as f32],
            );
            caret.color = theme::INK_F;
            prims.push(caret);
        }
        if self.last_tools.moving() {
            let mut b = self.target_bounds();
            if let (Some(rs), Some(bounds)) = (self.resizing.as_ref(), b) {
                let (fx, fy) = rs.handle.fixed(bounds);
                b = Some((
                    fx + (bounds.0 - fx) * rs.sx,
                    fy + (bounds.1 - fy) * rs.sy,
                    fx + (bounds.2 - fx) * rs.sx,
                    fy + (bounds.3 - fy) * rs.sy,
                ));
            }
            if let Some(b) = b {
                let mut outline = OverlayPrimitive::new(
                    KIND_RECT,
                    FLAG_CANVAS_SPACE | FLAG_INVERT_COLOR,
                    [b.0 as f32, b.1 as f32],
                    [b.2 as f32, b.3 as f32],
                );
                outline.thickness = (1.5 / z).max(0.4) as f32;
                prims.push(outline);
                let h = 5.0 / z;
                for handle in Handle::ALL {
                    let (cx, cy) = handle.point(b);
                    prims.push(OverlayPrimitive::new(
                        KIND_FILLED_RECT,
                        FLAG_CANVAS_SPACE | FLAG_INVERT_COLOR,
                        [(cx - h) as f32, (cy - h) as f32],
                        [(cx + h) as f32, (cy + h) as f32],
                    ));
                }
            }
        }
        if let Some((ax, ay, bx, by)) = self.rect_drag {
            let (x0, x1) = (ax.min(bx), ax.max(bx));
            let (y0, y1) = (ay.min(by), ay.max(by));
            let mut fill = OverlayPrimitive::new(
                KIND_FILLED_RECT,
                FLAG_CANVAS_SPACE,
                [x0 as f32, y0 as f32],
                [x1 as f32, y1 as f32],
            );
            let [r, g, b, a] = self.last_tools.color;
            fill.color = [r, g, b, a * 0.75];
            prims.push(fill);
            let mut edge = OverlayPrimitive::new(
                KIND_RECT,
                FLAG_CANVAS_SPACE | FLAG_INVERT_COLOR,
                [x0 as f32, y0 as f32],
                [x1 as f32, y1 as f32],
            );
            edge.thickness = (1.0 / z).max(0.4) as f32;
            prims.push(edge);
        }
        self.engine.set_overlay_primitives(prims);
    }

    fn ink_layer_name(&self) -> Option<&'static str> {
        if self.target == self.comment {
            Some("comment")
        } else if self.target == self.code {
            Some("code")
        } else {
            None
        }
    }

    fn extra_at(&self, x: f64, y: f64) -> Option<LayerId> {
        for extra in self.extras.iter().rev() {
            let Some(b) = self.engine.layer_bounds(extra.id) else {
                continue;
            };
            if x >= b.x0() as f64 && x < b.x1() as f64 && y >= b.y0() as f64 && y < b.y1() as f64 {
                return Some(extra.id);
            }
        }
        None
    }

    /// Each example is its own text object so a FAIL can be red next to an ok.
    pub fn set_result_lines(&mut self, lines: &[(String, bool)]) {
        self.set_label(
            self.results_layer,
            self.results_label_obj,
            theme::results_label(lines),
        );
        self.ensure_result_objs(lines.len().max(1));
        for (i, obj) in self.result_objs.clone().into_iter().enumerate() {
            let (text, ok) = lines
                .get(i)
                .map(|(t, ok)| (t.as_str(), *ok))
                .unwrap_or(("", true));
            self.engine
                .set_text_content(self.results_layer, obj, text.to_string());
            if !text.is_empty() {
                set_fill(self, self.results_layer, obj, result_color(ok));
            }
        }
    }

    fn ensure_result_objs(&mut self, n: usize) {
        while self.result_objs.len() < n {
            let i = self.result_objs.len();
            let layout = crate::edit::ResultsLayout::PAGE.scaled(self.type_scale);
            let y = layout.y + (i as f64) * layout.line_h;
            match self.engine.add_text_object(
                self.results_layer,
                theme::overlay_props_scaled(self.type_scale),
                layout.x,
                y,
                result_color(true),
            ) {
                Some(id) => self.result_objs.push(id),
                None => break,
            }
        }
    }

    /// `below` sits under example results; otherwise the notes take the top of
    /// the right-hand column.
    pub fn set_inspect(&mut self, text: &str, below: bool) {
        if text.is_empty() {
            self.write_inspect_slot(false, "", "");
            self.write_inspect_slot(true, "", "");
            return;
        }
        let label = theme::inspect_label(text);
        self.write_inspect_slot(below, text, label);
        self.write_inspect_slot(!below, "", "");
    }

    fn write_inspect_slot(&mut self, below: bool, text: &str, label: &str) {
        let (obj, lab) = if below {
            (self.inspect_obj, self.inspect_label_obj)
        } else {
            (self.inspect_top_obj, self.inspect_top_label)
        };
        self.engine
            .set_text_content(self.inspect_layer, obj, text.to_string());
        self.set_label(self.inspect_layer, lab, label);
    }

    fn set_label(&mut self, layer: LayerId, obj: Option<ObjectId>, text: &str) {
        let Some(obj) = obj else {
            return;
        };
        self.engine.set_text_content(layer, obj, text.to_string());
    }

    pub fn render(&mut self, time_secs: f32) {
        self.engine.render(time_secs);
        self.poll_brush_previews();
        self.pump_snaps();
    }

    #[cfg(any(test, feature = "gpui"))]
    pub fn present_rgba(&mut self, time_secs: f32) -> Option<(u32, u32, Vec<u8>)> {
        self.engine.render(time_secs);
        self.poll_brush_previews();
        self.pump_export_snap();
        self.pump_mask_restore();
        if self.waiting_snap.is_some() {
            return None;
        }
        if !self.snap_queue.is_empty() {
            let _ = self.engine.poll_export_result();
            self.pump_snaps();
            return None;
        }
        let frame = self
            .engine
            .poll_export_result()
            .map(|img| (img.width, img.height, img.rgba));
        self.engine.start_export();
        frame
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.engine.resize(width, height);
        self.view.resize(width, height);
        self.apply_view();
    }

    pub fn zoom_at(&mut self, screen_x: f32, screen_y: f32, factor: f32) {
        self.view.zoom_at(screen_x, screen_y, factor);
        self.apply_view();
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.view.pan(dx, dy);
        self.apply_view();
    }

    pub fn fit(&mut self) {
        self.view.fit();
        self.apply_view();
    }

    pub fn toggle_role(&mut self, pen: Pen) -> bool {
        match pen {
            Pen::Comment => self.comment_visible = !self.comment_visible,
            Pen::Code => self.code_visible = !self.code_visible,
        }
        self.apply_visibility();
        match pen {
            Pen::Comment => self.comment_visible,
            Pen::Code => self.code_visible,
        }
    }

    fn apply_visibility(&mut self) {
        self.engine
            .set_layer_visible(self.comment, self.comment_visible);
        self.engine.set_layer_visible(self.code, self.code_visible);
        for extra in &self.extras {
            self.engine.set_layer_visible(extra.id, extra.visible);
        }
    }

    fn apply_view(&mut self) {
        let v = self.view;
        self.engine.set_view_transform(
            v.pan_x,
            v.pan_y,
            View::clamp_zoom(v.zoom),
            0.0,
            false,
            v.screen_w,
            v.screen_h,
            // Physical-pixel surface: css == physical here, dpr stays 1.
            1.0,
        );
        let tools = self.last_tools.clone();
        self.sync_chrome(&tools);
        if self.previews.iter().any(|p| !p.dab.is_empty()) {
            self.sync_brush_strip();
        }
    }

    pub fn thumb_png(&mut self, max_w: u32, max_h: u32) -> Option<Vec<u8>> {
        self.engine.start_export();
        self.engine.render(0.0);
        let img = self.engine.poll_export_result().or_else(|| {
            self.engine.start_export();
            self.engine.render(0.0);
            self.engine.poll_export_result()
        })?;
        let (tw, th) = fit_thumb(img.width, img.height, max_w, max_h);
        let raster = Raster {
            width: img.width,
            height: img.height,
            rgba: img.rgba,
        };
        let rgba = scale_nearest(&raster, tw, th);
        crate::media::encode_png(tw, th, &rgba).ok()
    }

    pub fn canvas_from_screen(&self, x: f64, y: f64) -> (f64, f64) {
        self.view.canvas_from_screen(x, y)
    }

    /// The canvas window's plane-space top-left.
    pub fn canvas_origin(&self) -> (f64, f64) {
        let r = self.engine.canvas_rect();
        (r.origin.x as f64, r.origin.y as f64)
    }

    /// Screen → plane coords for content ops (ink, media, transforms).
    /// `plane = window_local + canvas_origin`.
    pub fn plane_from_screen(&self, x: f64, y: f64) -> (f64, f64) {
        self.view.plane_from_screen(x, y)
    }

    /// Pointer input → plane. Winit sends screen coords; the GPUI canvas
    /// already contain-fit-maps into window-local pixels, so flat mode
    /// only needs the origin offset.
    pub fn pointer_plane(&self, x: f64, y: f64) -> (f64, f64) {
        if self.view.flat {
            let (ox, oy) = self.canvas_origin();
            (x + ox, y + oy)
        } else {
            self.plane_from_screen(x, y)
        }
    }

    /// Grow/move the canvas window so it covers the plane rect, with
    /// margin. Content anywhere in the plane stays in its layers; only the
    /// window moves. Returns true when the window changed, the caller
    /// persists the new rect to the doc.
    pub fn ensure_window(&mut self, x0: f64, y0: f64, x1: f64, y1: f64) -> bool {
        const PAD: i32 = 160;
        // paint_core::coord::MAX_CANVAS_DIM.
        const MAX: i64 = paint_core::coord::MAX_CANVAS_DIM as i64;
        let (x0, x1) = (x0.min(x1), x0.max(x1));
        let (y0, y1) = (y0.min(y1), y0.max(y1));
        let need = CanvasRect::from_xywh(
            x0.floor() as i32 - PAD,
            y0.floor() as i32 - PAD,
            ((x1 - x0).ceil() as i32 + 2 * PAD).max(1) as u32,
            ((y1 - y0).ceil() as i32 + 2 * PAD).max(1) as u32,
        );
        let win = self.engine.canvas_rect();
        if win.contains(need) {
            return false;
        }
        let mut u = win.union(need);
        if u.width as i64 > MAX {
            if need.x0() < win.x0() && need.x1() <= win.x1() {
                u.width = MAX as u32;
            } else {
                u.origin.x = u.x1() - MAX as i32;
                u.width = MAX as u32;
            }
        }
        if u.height as i64 > MAX {
            if need.y0() < win.y0() && need.y1() <= win.y1() {
                u.height = MAX as u32;
            } else {
                u.origin.y = u.y1() - MAX as i32;
                u.height = MAX as u32;
            }
        }
        self.engine.resize_canvas(u);
        self.sync_view_window();
        self.apply_view();
        true
    }

    /// Infinite canvas for the *camera*, not just the pen: when the
    /// visible screen rect (in plane coords) nears the window edge, slide
    /// the window so it covers the viewport and compensate pan so the
    /// same plane point stays under screen center, the move is invisible.
    /// Without this, content past the 8192 window cap is stored but can
    /// never be looked at again. Recenters on the viewport for hysteresis,
    /// so continuous panning doesn't spam a `resize_canvas` undo per frame.
    /// Returns true when the window moved, the caller persists the rect.
    pub fn follow_viewport(&mut self) -> bool {
        const PAD: f64 = 64.0;
        // paint_core::coord::MAX_CANVAS_DIM.
        const MAX: i64 = paint_core::coord::MAX_CANVAS_DIM as i64;
        if self.view.flat {
            return false;
        }
        let (vx0, vy0) = self.plane_from_screen(0.0, 0.0);
        let (vx1, vy1) =
            self.plane_from_screen(self.view.screen_w as f64, self.view.screen_h as f64);
        let (vx0, vx1) = (vx0.min(vx1), vx0.max(vx1));
        let (vy0, vy1) = (vy0.min(vy1), vy0.max(vy1));
        let need = CanvasRect::from_xywh(
            (vx0 - PAD).floor() as i32,
            (vy0 - PAD).floor() as i32,
            ((vx1 - vx0) + 2.0 * PAD).ceil() as u32,
            ((vy1 - vy0) + 2.0 * PAD).ceil() as u32,
        );
        let win = self.engine.canvas_rect();
        if win.contains(need) {
            return false;
        }
        // Recenter the window on the viewport, growing an axis only when
        // the viewport (plus margin) is wider than it, capped at 8192.
        let w = (win.width as i64).max(need.width as i64).min(MAX) as u32;
        let h = (win.height as i64).max(need.height as i64).min(MAX) as u32;
        let ncx = need.origin.x as i64 + need.width as i64 / 2;
        let ncy = need.origin.y as i64 + need.height as i64 / 2;
        let new = CanvasRect::from_xywh(
            (ncx - w as i64 / 2) as i32,
            (ncy - h as i64 / 2) as i32,
            w,
            h,
        );
        if new == win {
            return false;
        }
        // Hold the plane point under screen center fixed: pan compensates
        // for the window's move so the camera doesn't visually jump.
        let zoom = View::clamp_zoom(self.view.zoom) as f64;
        let (pcx, pcy) = self.plane_from_screen(
            self.view.screen_w as f64 / 2.0,
            self.view.screen_h as f64 / 2.0,
        );
        self.engine.resize_canvas(new);
        self.sync_view_window();
        self.view.pan_x =
            ((self.view.origin_x as f64 + self.view.canvas_w as f64 / 2.0 - pcx) * zoom) as f32;
        self.view.pan_y =
            ((self.view.origin_y as f64 + self.view.canvas_h as f64 / 2.0 - pcy) * zoom) as f32;
        self.apply_view();
        true
    }

    /// Copy the engine's window into the view so screen↔plane math stays
    /// honest after any canvas move or resize.
    fn sync_view_window(&mut self) {
        let r = self.engine.canvas_rect();
        self.view.canvas_w = r.width as f32;
        self.view.canvas_h = r.height as f32;
        self.view.origin_x = r.origin.x as f32;
        self.view.origin_y = r.origin.y as f32;
    }

    pub fn view_counts(&self) -> String {
        format!(
            "{}\ncomment   {}\ncode      {}",
            self.view.counts_overlay(),
            self.comment_visible,
            self.code_visible
        )
    }
}

fn mark_layer(name: &str, active: bool) -> String {
    if active {
        format!("{name}*")
    } else {
        name.to_string()
    }
}

#[allow(dead_code)]
fn fold_name(name: &str) -> String {
    name.to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn dab_strip(previews: &[BrushPreview], selected: usize, scale: f32) -> Option<Raster> {
    let n = previews.len() as u32;
    if n == 0 {
        return None;
    }
    let s = theme::clamp_chrome(scale) as f64;
    let thumb = (tools::THUMB * s).round().max(1.0) as u32;
    let gap = (tools::CHIP_GAP * s).round() as u32;
    let ring_w = (2.0 * s).round().max(1.0) as u32;
    let w = n * thumb + n.saturating_sub(1) * gap;
    let mut rgba = vec![0u8; (w * thumb * 4) as usize];
    let mut any = false;
    for (i, preview) in previews.iter().enumerate() {
        let slot = scaled_png(&preview.dab, thumb).unwrap_or_else(|| blank_thumb(thumb));
        if !preview.dab.is_empty() {
            any = true;
        }
        let x0 = i as u32 * (thumb + gap);
        let ring = i == selected;
        for y in 0..thumb {
            for x in 0..thumb {
                let edge = x < ring_w || y < ring_w || x + ring_w >= thumb || y + ring_w >= thumb;
                let src = ((y * thumb + x) * 4) as usize;
                let dst = ((y * w + x0 + x) * 4) as usize;
                if ring && edge {
                    rgba[dst] = 236;
                    rgba[dst + 1] = 228;
                    rgba[dst + 2] = 214;
                    rgba[dst + 3] = 255;
                } else {
                    rgba[dst..dst + 4].copy_from_slice(&slot[src..src + 4]);
                }
            }
        }
    }
    any.then_some(Raster {
        width: w,
        height: thumb,
        rgba,
    })
}

fn blank_thumb(thumb: u32) -> Vec<u8> {
    vec![48u8; (thumb * thumb * 4) as usize]
}

fn scaled_png(png: &[u8], thumb: u32) -> Option<Vec<u8>> {
    if png.is_empty() {
        return None;
    }
    let raster = crate::media::decode_bytes(png).ok()?;
    Some(scale_nearest(&raster, thumb, thumb))
}

fn fit_thumb(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (1, 1);
    }
    let scale = (max_w as f32 / src_w as f32)
        .min(max_h as f32 / src_h as f32)
        .min(1.0);
    (
        ((src_w as f32 * scale).round() as u32).max(1),
        ((src_h as f32 * scale).round() as u32).max(1),
    )
}

fn scale_nearest(src: &Raster, dw: u32, dh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (dw * dh * 4) as usize];
    if src.width == 0 || src.height == 0 {
        return out;
    }
    for y in 0..dh {
        let sy = y * src.height / dh;
        for x in 0..dw {
            let sx = x * src.width / dw;
            let si = ((sy * src.width + sx) * 4) as usize;
            let di = ((y * dw + x) * 4) as usize;
            out[di..di + 4].copy_from_slice(&src.rgba[si..si + 4]);
        }
    }
    out
}

fn add_role_layer(engine: &mut PaintEngine, pen: Pen) -> LayerId {
    let id = engine.add_raster_layer(None);
    engine.set_layer_name(id, pen.layer_id());
    id
}

/// Host chrome: opaque paper under the ink. Not a page layer; not in the doc.
fn add_paper_layer(engine: &mut PaintEngine, behind: LayerId) -> LayerId {
    let id = engine.add_raster_layer(None);
    engine.set_layer_name(id, "paper");
    engine.fill_background_color(id, theme::PAPER_RGBA);
    let _ = engine.move_layer(id, MoveTarget::Before(behind));
    id
}

fn result_color(ok: bool) -> [u8; 4] {
    if ok {
        theme::OK
    } else {
        theme::FAIL
    }
}

fn solid(color: [u8; 4]) -> peniko::Brush {
    peniko::Brush::Solid(peniko::Color::from_rgba8(
        color[0], color[1], color[2], color[3],
    ))
}

/// Supersample for prose rasterization: 4× page units keeps typeset text
/// crisp when the camera zooms in.
const PROSE_PPP: f32 = literate_typeset::PIXELS_PER_UNIT;
/// Wrap width for a `prose` prim that doesn't carry `w`.
const PROSE_DEFAULT_W: f64 = 280.0;

impl Paint {
    /// Rasterize `markup` at `wrap` page-units, memoized, a `set_live`
    /// re-eval must not re-pay the Typst compile for unchanged prose.
    /// Errors are cached too (a broken block shows its message once, not
    /// every pump).
    fn prose_render(
        &mut self,
        markup: &str,
        wrap: f64,
    ) -> Result<(peniko::ImageData, f32), String> {
        let key = (markup.to_string(), wrap.to_bits());
        if let Some(hit) = self.prose_cache.get(&key) {
            return hit.clone();
        }
        let ts = self
            .typesetter
            .get_or_insert_with(literate_typeset::Typesetter::new);
        let img = ts
            .render(markup, wrap, PROSE_PPP, theme::INK_HEX)
            .and_then(|r| r.ok_or_else(|| "empty typeset output".to_string()))
            .map(|r| {
                (
                    peniko::ImageData {
                        data: peniko::Blob::from(r.rgba),
                        format: peniko::ImageFormat::Rgba8,
                        alpha_type: peniko::ImageAlphaType::Alpha,
                        width: r.width,
                        height: r.height,
                    },
                    r.ppp,
                )
            });
        self.prose_cache.insert(key, img.clone());
        img
    }

    /// Rasterized Typst markup as a [`VectorObject`]: image fill on a
    /// natural-size rect, scaled to display units by the transform, the
    /// object hit-tests on its rect like every other prim. Shared by
    /// `prose` live prims and prose cards.
    fn prose_object(&mut self, markup: &str, x: f64, y: f64, wrap: f64) -> VectorObject {
        match self.prose_render(markup, wrap) {
            Ok((img, ppp)) => {
                let (pw, ph) = (img.width as f64, img.height as f64);
                VectorObject {
                    id: ObjectId::UNASSIGNED,
                    transform: Affine::translate((x, y)) * Affine::scale(1.0 / ppp as f64),
                    fill: Some(peniko::Brush::Image(peniko::ImageBrush::new(img))),
                    stroke: None,
                    guide: false,
                    source: ObjectSource::Path(kurbo::Rect::new(0.0, 0.0, pw, ph).to_path(0.1)),
                }
            }
            // A Typst error draws its message where the block would be.
            Err(msg) => {
                let mut props = theme::overlay_props();
                props.content = format!("typst: {}", msg.lines().next().unwrap_or(&msg));
                VectorObject::text(props, Affine::translate((x, y)), solid(theme::FAIL))
            }
        }
    }

    /// One eval [`DrawPrim`] as a [`VectorObject`]. Path prims bake their
    /// position into the geometry (identity transform); text and prose carry
    /// it in the transform like every other text object.
    fn draw_prim_object(&mut self, prim: &DrawPrim) -> VectorObject {
        let (path, fill, stroke, dash) = match prim {
            DrawPrim::Rect {
                x,
                y,
                w,
                h,
                fill,
                stroke,
                hatch: _,
            } => (
                kurbo::Rect::new(*x, *y, *x + *w, *y + *h).to_path(0.1),
                *fill,
                *stroke,
                None,
            ),
            DrawPrim::Ellipse {
                x,
                y,
                w,
                h,
                fill,
                stroke,
                hatch: _,
            } => (
                kurbo::Ellipse::new((*x + *w / 2.0, *y + *h / 2.0), (*w / 2.0, *h / 2.0), 0.0)
                    .to_path(0.1),
                *fill,
                *stroke,
                None,
            ),
            DrawPrim::Line {
                x,
                y,
                x2,
                y2,
                stroke,
                dash,
                head,
            } => {
                let mut path = kurbo::Line::new((*x, *y), (*x2, *y2)).to_path(0.1);
                if *head > 0.0 {
                    // Arrowhead: two `head`-long wings at ±~29° off the line's
                    // direction, stroked with the same brush as the shaft.
                    let (dx, dy) = (x2 - x, y2 - y);
                    let len = dx.hypot(dy);
                    if len > 0.0 {
                        let (ux, uy) = (dx / len, dy / len);
                        for sign in [-0.5f64, 0.5] {
                            let (s, c) = sign.sin_cos();
                            let (wx, wy) = (ux * c - uy * s, ux * s + uy * c);
                            path.move_to((*x2, *y2));
                            path.line_to((x2 - head * wx, y2 - head * wy));
                        }
                    }
                }
                (path, None, *stroke, *dash)
            }
            DrawPrim::Path {
                points,
                closed,
                fill,
                stroke,
                dash,
                hatch: _,
            } => {
                let mut path = kurbo::BezPath::new();
                if let Some(first) = points.first() {
                    path.move_to(*first);
                    for p in &points[1..] {
                        path.line_to(*p);
                    }
                    if *closed {
                        path.close_path();
                    }
                }
                (path, *fill, *stroke, *dash)
            }
            DrawPrim::Text {
                x,
                y,
                text,
                size,
                fill,
                align,
                weight,
                family,
                stretch,
            } => {
                let mut props = TextProps::new(text.clone());
                props.size = (*size).max(1.0) as f32;
                if let Some(f) = family {
                    props.font_family = f.clone();
                }
                if let Some(w) = weight {
                    props.variations.insert("wght".into(), *w as f32);
                }
                if let Some(w) = stretch {
                    props.variations.insert("wdth".into(), *w as f32);
                }
                // No shaper handle here to measure with, approximate the
                // run width for center/right anchors (sans ≈ 0.5em/char).
                let shift = match align.as_deref() {
                    Some("center") => text.chars().count() as f64 * *size * 0.26,
                    Some("right") | Some("end") => text.chars().count() as f64 * *size * 0.52,
                    _ => 0.0,
                };
                return VectorObject::text(
                    props,
                    Affine::translate((*x - shift, *y)),
                    fill.map(solid).unwrap_or_else(|| solid(theme::INK)),
                );
            }
            DrawPrim::Prose {
                x,
                y,
                w,
                markup,
                alpha,
            } => {
                let wrap = w.unwrap_or(PROSE_DEFAULT_W);
                let mut object = self.prose_object(markup, *x, *y, wrap);
                if let Some(a) = alpha {
                    object.fill = object.fill.map(|b| b.with_alpha(*a as f32));
                }
                return object;
            }
            // Tables ship their Typst form for bitmap hosts, the native
            // draw has no real table widget, so it typesets the same way
            // prose does. No x/y: the prim renders at the origin like the
            // eval-side default.
            DrawPrim::Table { markup, w, .. } => {
                let wrap = w.unwrap_or(PROSE_DEFAULT_W);
                return self.prose_object(markup, 0.0, 0.0, wrap);
            }
            // Asset prims rasterize host-side (the web client bakes a
            // page's content into a bitmap); natively a label marks the
            // spot so the prim stays inspectable.
            DrawPrim::Sprite { name, x, y, .. } => {
                let mut props = TextProps::new(format!("⧉ {name}"));
                props.size = 12.0;
                return VectorObject::text(props, Affine::translate((*x, *y)), solid(theme::INK));
            }
            DrawPrim::Tile { name, x, y, .. } => {
                let mut props = TextProps::new(format!("▦ {name}"));
                props.size = 12.0;
                return VectorObject::text(props, Affine::translate((*x, *y)), solid(theme::INK));
            }
            DrawPrim::Raster {
                x,
                y,
                w,
                h,
                px_w,
                px_h,
                rgba,
                smooth,
            } => {
                let img = peniko::ImageData {
                    data: peniko::Blob::from(rgba.to_vec()),
                    format: peniko::ImageFormat::Rgba8,
                    alpha_type: peniko::ImageAlphaType::Alpha,
                    width: *px_w,
                    height: *px_h,
                };
                let quality = if *smooth {
                    peniko::ImageQuality::Medium
                } else {
                    peniko::ImageQuality::Low
                };
                let dw = if *w > 0.0 { *w } else { *px_w as f64 };
                let dh = if *h > 0.0 { *h } else { *px_h as f64 };
                return VectorObject {
                    id: ObjectId::UNASSIGNED,
                    transform: Affine::translate((*x, *y))
                        * Affine::scale_non_uniform(
                            dw / (*px_w).max(1) as f64,
                            dh / (*px_h).max(1) as f64,
                        ),
                    fill: Some(peniko::Brush::Image(
                        peniko::ImageBrush::new(img).with_quality(quality),
                    )),
                    stroke: None,
                    guide: false,
                    source: ObjectSource::Path(
                        kurbo::Rect::new(0.0, 0.0, *px_w as f64, *px_h as f64).to_path(0.1),
                    ),
                };
            }
            // Host-drawn payloads (`uchart` JSON and friends) have no
            // geometry here; a label keeps the prim inspectable.
            DrawPrim::Opaque { kind, .. } => {
                let mut props = TextProps::new(format!("◈ {kind}"));
                props.size = 12.0;
                return VectorObject::text(props, Affine::translate((0.0, 0.0)), solid(theme::INK));
            }
            // The game camera directive is a viewport hint, the
            // autodiagram expand stub / `Poke` image regions are click
            // affordances, and `Tf` is a scope marker — its matrix
            // composes onto covered objects in `set_live`, it draws
            // nothing itself.
            DrawPrim::Cam { .. }
            | DrawPrim::Expand { .. }
            | DrawPrim::Tf { .. }
            | DrawPrim::Layer { .. }
            | DrawPrim::View { .. }
            | DrawPrim::Poke { .. } => (kurbo::BezPath::new(), None, None, None),
        };
        VectorObject {
            id: ObjectId::UNASSIGNED,
            transform: Affine::IDENTITY,
            fill: fill.map(solid),
            stroke: stroke.map(|(c, w)| {
                let mut s = kurbo::Stroke::new(w.max(0.1));
                if let Some((on, off)) = dash {
                    s = s.with_dashes(0.0, [on, off]);
                }
                (s, solid(c))
            }),
            guide: false,
            source: ObjectSource::Path(path),
        }
    }
}

fn set_text_size(engine: &mut PaintEngine, layer: LayerId, object: ObjectId, size: f32) {
    engine.set_text_style(
        layer,
        object,
        None,
        Some(size),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    );
}

fn set_text_xy(engine: &mut PaintEngine, layer: LayerId, object: ObjectId, x: f64, y: f64) {
    engine.set_vector_object_transform(
        layer,
        object,
        paint_core::transform::Transform::from_affine([1.0, 0.0, x as f32, 0.0, 1.0, y as f32]),
    );
}

fn set_fill(paint: &mut Paint, layer: LayerId, obj: ObjectId, color: [u8; 4]) {
    paint.engine.set_text_style(
        layer,
        obj,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(color),
    );
}

/// Affine scaling about a fixed plane point: `p' = f + s·(p - f)`.
fn scale_about(fx: f64, fy: f64, sx: f64, sy: f64) -> [f32; 6] {
    [
        sx as f32,
        0.0,
        (fx - sx * fx) as f32,
        0.0,
        sy as f32,
        (fy - sy * fy) as f32,
    ]
}

fn point_op(p: &Point) -> StrokeOp {
    StrokeOp::BrushStroke {
        x: p.x as f32,
        y: p.y as f32,
        pressure: p.pressure as f32,
        x_tilt: 0.0,
        y_tilt: 0.0,
        rotation: 0.0,
        tangential_pressure: 0.0,
        time_ms: p.time_ms,
    }
}

#[cfg(any(test, feature = "gpui"))]
pub fn headless_gpu() -> GpuContext {
    pollster::block_on(async {
        let instance = wgpu::Instance::default();
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                ..Default::default()
            })
            .await
            .expect("gpu adapter");
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("literate-headless"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .expect("gpu device");
        GpuContext::new_headless(device, queue)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PaintEngine composites only the canvas window, so chrome anchored to a
    /// screen edge outside it is clipped away. Regression: a window larger
    /// than the canvas (maximized, or zoomed out) used to hide the HUD,
    /// the anchors must land inside the canvas and actually paint pixels.
    #[test]
    fn hud_paints_inside_canvas_in_a_large_window() {
        let page = Page::new().unwrap();
        let mut paint = Paint::new(headless_gpu(), &page);
        paint.resize(2400, 1600);
        paint.set_status("hud");

        let (cw, ch) = (paint.canvas_w(), paint.canvas_h());
        let bar = paint.hud_bar();
        assert!(
            bar.x >= 0.0 && bar.floor > 0.0 && bar.floor <= ch,
            "bar anchor off-canvas: x={} floor={} of {cw}x{ch}",
            bar.x,
            bar.floor
        );
        let (px, py) = paint.hud_panel();
        assert!(
            (0.0..cw).contains(&px) && (0.0..ch).contains(&py),
            "panel anchor off-canvas: {px},{py} of {cw}x{ch}"
        );

        let mut frame = None;
        for _ in 0..300 {
            if let Some(f) = paint.present_rgba(0.0) {
                frame = Some(f);
                break;
            }
            // The export readback is async, under parallel test load the
            // GPU needs wall-clock time, not just more iterations.
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let (w, h, rgba) = frame.expect("export frame");
        let has_ink = |x0: u32, y0: u32, x1: u32, y1: u32| {
            (y0..y1.min(h)).any(|y| {
                (x0..x1.min(w)).any(|x| {
                    let i = ((y * w + x) * 4) as usize;
                    rgba[i].abs_diff(theme::PAPER_RGBA[0]) > 8
                        || rgba[i + 1].abs_diff(theme::PAPER_RGBA[1]) > 8
                })
            })
        };
        assert!(
            has_ink(0, h.saturating_sub(180), 320, h.saturating_sub(10)),
            "bottom bar painted no pixels"
        );
        assert!(
            has_ink(w.saturating_sub(280), 0, w, 200),
            "layer panel painted no pixels"
        );
    }

    /// The live void: `set_live` swaps the derived layer's objects, which
    /// hit-test like any vector content, drawPrim lands as real geometry,
    /// not a baked texture.
    #[test]
    fn set_live_lands_hit_testable_prims() {
        let page = Page::new().unwrap();
        let mut paint = Paint::new(headless_gpu(), &page);
        let scenes = vec![LiveScene {
            name: "live".into(),
            prims: vec![
                literate_eval::LivePrim {
                    prim: DrawPrim::Rect {
                        x: 100.0,
                        y: 100.0,
                        w: 40.0,
                        h: 40.0,
                        fill: Some([255, 0, 0, 255]),
                        stroke: None,
                        hatch: None,
                    },
                    node: "Rect {x: 100, y: 100}".into(),
                },
                literate_eval::LivePrim {
                    prim: DrawPrim::Path {
                        points: vec![(200.0, 100.0), (260.0, 100.0), (230.0, 160.0)],
                        closed: true,
                        fill: Some([0, 255, 0, 255]),
                        stroke: None,
                        dash: None,
                        hatch: None,
                    },
                    node: "Poly {points: [[200, 100], …]}".into(),
                },
                literate_eval::LivePrim {
                    prim: DrawPrim::Prose {
                        x: 300.0,
                        y: 100.0,
                        w: Some(160.0),
                        markup: "Some *typeset* prose.".into(),
                        alpha: None,
                    },
                    node: "Prose {text: \"Some *typeset* prose.\"}".into(),
                },
            ],
            error: None,
        }];
        paint.set_live(&scenes);
        assert!(
            paint
                .engine
                .hit_test_vector_object(paint.live, 120.0, 120.0)
                .is_some(),
            "live rect should hit-test"
        );
        // Click → (producing fn, producing node).
        assert_eq!(
            paint.live_hit(120.0, 120.0),
            Some(("live".to_string(), "Rect {x: 100, y: 100}".to_string()))
        );
        // The closed triangle hit-tests inside its fill and carries its node.
        assert_eq!(
            paint.live_hit(230.0, 115.0),
            Some((
                "live".to_string(),
                "Poly {points: [[200, 100], …]}".to_string()
            ))
        );
        // The prose prim typeset to an image object, a click inside its
        // block names the producing node.
        assert_eq!(
            paint.live_hit(310.0, 110.0),
            Some((
                "live".to_string(),
                "Prose {text: \"Some *typeset* prose.\"}".to_string()
            ))
        );
        assert!(
            paint
                .engine
                .hit_test_vector_object(paint.live, 10.0, 10.0)
                .is_none(),
            "outside the prim misses"
        );
        // A second eval replaces rather than appends.
        paint.set_live(&[]);
        assert!(
            paint
                .engine
                .hit_test_vector_object(paint.live, 120.0, 120.0)
                .is_none(),
            "empty eval clears the void"
        );
    }

    /// Chrome is zoom-compensated: its canvas-space span must shrink as
    /// zoom grows so the on-screen size stays constant.
    #[test]
    fn hud_holds_constant_screen_size_across_zoom() {
        let page = Page::new().unwrap();
        let mut paint = Paint::new(headless_gpu(), &page);
        paint.resize(1440, 900);

        let span = |paint: &Paint| {
            let bar = paint.hud_bar();
            bar.floor - bar.brush_y
        };
        let at_1 = span(&paint);
        paint.view.zoom = 2.0;
        let at_2 = span(&paint);
        paint.view.zoom = 0.5;
        let at_half = span(&paint);
        assert!(
            (at_1 / at_2 - 2.0).abs() < 0.05,
            "zoom 2 should halve canvas span: {at_1} vs {at_2}"
        );
        assert!(
            (at_half / at_1 - 2.0).abs() < 0.05,
            "zoom 0.5 should double canvas span: {at_1} vs {at_half}"
        );

        // Still anchored inside the canvas while zoomed in.
        paint.view.zoom = 2.0;
        let bar = paint.hud_bar();
        let ch = paint.canvas_h();
        assert!(
            bar.x >= 0.0 && bar.floor > 0.0 && bar.floor <= ch,
            "zoomed-in bar anchor off-canvas: x={} floor={} h={ch}",
            bar.x,
            bar.floor
        );
    }

    /// Flat-export mode (the GPUI canvas) hides in-canvas chrome: no raster
    /// chrome layers are pasted and no chrome hit regions answer.
    #[test]
    fn flat_mode_paints_no_chrome() {
        let page = Page::new().unwrap();
        let mut paint = Paint::new(headless_gpu(), &page);
        paint.resize(1440, 900);

        let bar = paint.hud_bar();
        let (px, py) = (bar.x + 8.0, bar.palette_y + 4.0);
        assert!(
            paint.hit_chrome(px, py).is_some(),
            "sanity: palette hits before flat"
        );

        paint.view.flat = true;
        paint.apply_view();
        assert!(paint.hit_chrome(px, py).is_none());
        for slot in [
            paint.palette,
            paint.picker_sv,
            paint.picker_hue,
            paint.layer_back,
            paint.chrome_back,
            paint.brush_strip,
        ] {
            assert!(slot.is_none(), "chrome raster left behind under flat");
        }
    }

    /// Infinite canvas: `ensure_window` grows and re-anchors the plane
    /// window to cover content outside it, including negative origins,
    /// and caps each dimension at paint-core's 8192 limit.
    #[test]
    fn ensure_window_grows_reanchors_and_caps() {
        let mut page = Page::new().unwrap();
        page.set_canvas_rect(0.0, 0.0, 800, 600).unwrap();
        let mut paint = Paint::new(headless_gpu(), &page);
        paint.resize(800, 600);

        // Inside the window (with margin): no-op.
        assert!(!paint.ensure_window(300.0, 200.0, 320.0, 220.0));

        // South-east content grows the window.
        assert!(paint.ensure_window(900.0, 700.0, 950.0, 750.0));
        let r = paint.engine.canvas_rect();
        assert!(r.x1() >= 950 && r.y1() >= 750, "{r:?}");

        // North-west content moves the origin negative, the non-zero
        // canvas_origin case the coordinate docs warn about.
        assert!(paint.ensure_window(-500.0, -300.0, -400.0, -250.0));
        let r = paint.engine.canvas_rect();
        assert!(r.x0() <= -500 && r.y0() <= -300, "{r:?}");
        // View origin follows the window so plane_from_screen stays honest.
        assert_eq!(paint.view.origin_x, r.origin.x as f32);
        assert_eq!(paint.view.origin_y, r.origin.y as f32);

        // Beyond 8192 the window re-anchors at the far edge instead of
        // overflowing the dimension cap.
        assert!(paint.ensure_window(20_000.0, 0.0, 20_100.0, 10.0));
        let r = paint.engine.canvas_rect();
        assert!(r.width <= 8192 && r.x1() >= 20_100, "{r:?}");
    }

    /// The rect drag normalizes either drag direction and rejects
    /// degenerate slivers.
    #[test]
    fn rect_drag_normalizes_and_rejects_tiny() {
        let page = Page::new().unwrap();
        let mut paint = Paint::new(headless_gpu(), &page);
        paint.resize(1440, 900);

        paint.begin_rect(100.0, 100.0);
        paint.drag_rect(60.0, 40.0); // up-left drag
        assert_eq!(paint.end_rect(), Some((60.0, 40.0, 100.0, 100.0)));

        paint.begin_rect(50.0, 50.0);
        paint.drag_rect(51.0, 51.0);
        assert_eq!(paint.end_rect(), None);

        // Plane coords can be negative, the rect survives.
        paint.begin_rect(-30.0, -20.0);
        paint.drag_rect(-10.0, 30.0);
        assert_eq!(paint.end_rect(), Some((-30.0, -20.0, -10.0, 30.0)));
    }

    /// `scale_about` is the affine `p' = f + s·(p - f)`: the fixed point
    /// never moves and other points scale away from it.
    #[test]
    fn scale_about_keeps_the_fixed_point() {
        let m = scale_about(200.0, 100.0, 2.0, 3.0);
        let apply = |x: f32, y: f32| (m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5]);
        let (fx, fy) = apply(200.0, 100.0);
        assert!((fx - 200.0).abs() < 0.01 && (fy - 100.0).abs() < 0.01);
        let (x, y) = apply(300.0, 150.0);
        assert!((x - 400.0).abs() < 0.01 && (y - 250.0).abs() < 0.01);
    }

    /// Dragging a media layer's SE handle scales it about the fixed NW
    /// corner and commits the new plane rect, the tldraw resize path.
    #[test]
    fn move_tool_corner_handle_resizes_media() {
        let page = Page::new().unwrap();
        let mut paint = Paint::new(headless_gpu(), &page);
        paint.resize(1440, 900);
        let mut tools = Tools::default();
        tools.tool = crate::tools::Tool::Move;
        paint.apply_tools(&tools);

        let raster = crate::media::Raster {
            width: 100,
            height: 50,
            rgba: vec![255u8; 100 * 50 * 4],
        };
        let clip = literate_page::Media::new("box", "hash", 200.0, 100.0, 100, 50);
        paint.paste_raster(&raster, &clip);
        let doc_id = clip.id.clone();

        // The SE handle sits at the layer's far corner (300, 150).
        paint.begin_move(300.0, 150.0).expect("grab SE handle");
        paint.drag_move(400.0, 250.0); // 2× wide, 3× tall about (200,100)
        match paint.end_move() {
            MoveCommit::ResizedMedia {
                id,
                x,
                y,
                w,
                h,
                sx,
                sy,
            } => {
                assert_eq!(id, doc_id);
                assert!((x - 200.0).abs() < 1.0, "fixed corner moved: x={x}");
                assert!((y - 100.0).abs() < 1.0, "fixed corner moved: y={y}");
                assert!((w as f64 - 200.0).abs() <= 2.0, "w={w}");
                assert!((h as f64 - 150.0).abs() <= 2.0, "h={h}");
                assert!((sx - 2.0).abs() < 0.05 && (sy - 3.0).abs() < 0.05);
            }
            other => panic!("expected ResizedMedia, got {other:?}"),
        }

        // A body drag (not a handle) still translates.
        paint.begin_move(250.0, 125.0).expect("grab body");
        paint.drag_move(270.0, 145.0);
        match paint.end_move() {
            MoveCommit::Media { id, x, y } => {
                assert_eq!(id, doc_id);
                assert!((x - 220.0).abs() < 1.5 && (y - 120.0).abs() < 1.5);
            }
            other => panic!("expected Media move, got {other:?}"),
        }
    }

    /// Viewport-following: panning past the window edge slides the window
    /// under the camera (invisibly (the plane point under screen center
    /// doesn't move)) so content beyond the 8192 cap stays reachable.
    #[test]
    fn follow_viewport_slides_window_without_a_jump() {
        let mut page = Page::new().unwrap();
        page.set_canvas_rect(0.0, 0.0, 800, 600).unwrap();
        let mut paint = Paint::new(headless_gpu(), &page);
        paint.resize(800, 600);

        // Resting view (viewport ≈ window): one margin grow, then stable.
        assert!(paint.follow_viewport());
        let r = paint.engine.canvas_rect();
        assert!(r.width <= 8192 && r.height <= 8192);
        assert!(!paint.follow_viewport(), "second call must be a no-op");

        // Pan far right (pan is screen-space; -20_000 puts the viewport
        // at plane x ≈ 20_400, far past the 8192 cap's reach from 0).
        paint.view.pan_x = -20_000.0;
        let (bx, by) = paint.plane_from_screen(400.0, 300.0);
        assert!(paint.follow_viewport());
        let r = paint.engine.canvas_rect();
        assert!(r.x1() as f64 >= bx && r.x0() as f64 > 19_000.0, "{r:?}");
        let (ax, ay) = paint.plane_from_screen(400.0, 300.0);
        assert!(
            (ax - bx).abs() < 0.5 && (ay - by).abs() < 0.5,
            "camera jumped: ({bx},{by}) → ({ax},{ay})"
        );
        // Window now covers the viewport: another call is a no-op, so
        // continued panning only pays for a shift on each edge crossing.
        assert!(!paint.follow_viewport());
    }

    /// Flat (GPUI) mode never moves the window under the camera, there
    /// is no camera.
    #[test]
    fn follow_viewport_noops_when_flat() {
        let page = Page::new().unwrap();
        let mut paint = Paint::new(headless_gpu(), &page);
        paint.resize(1440, 900);
        paint.view.flat = true;
        paint.view.pan_x = -99_000.0;
        assert!(!paint.follow_viewport());
    }

    /// After a canvas re-origin (non-zero `canvas_origin`), strokes still
    /// land where the pointer is: screen→plane conversion includes the
    /// origin offset.
    #[test]
    fn plane_from_screen_includes_canvas_origin() {
        let mut page = Page::new().unwrap();
        page.set_canvas_rect(-400.0, 200.0, 800, 600).unwrap();
        let mut paint = Paint::new(headless_gpu(), &page);
        paint.resize(800, 600);
        paint.view.zoom = 1.0;
        paint.view.pan_x = 0.0;
        paint.view.pan_y = 0.0;
        let (x, y) = paint.plane_from_screen(100.0, 50.0);
        assert!((x - -300.0).abs() < 1e-3, "{x}");
        assert!((y - 250.0).abs() < 1e-3, "{y}");
    }

    // --- Visual harness ---------------------------------------------------
    //
    // `cargo test -p literate visual` renders real frames and writes PNGs to
    // `target/visual/`, open them to eyeball what the GPU drew. The
    // directory lives under target/, so nothing generated gets committed.

    /// Poll the async readback until a frame lands, under parallel test
    /// load the GPU needs wall-clock time, not just more iterations.
    fn render_frame(paint: &mut Paint) -> (u32, u32, Vec<u8>) {
        for _ in 0..300 {
            if let Some(f) = paint.present_rgba(0.0) {
                return f;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("export frame never arrived");
    }

    fn dump_frame(name: &str, w: u32, h: u32, rgba: &[u8]) -> std::path::PathBuf {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/visual");
        std::fs::create_dir_all(&dir).expect("mkdir target/visual");
        let path = dir.join(format!("{name}.png"));
        let png = crate::media::encode_png(w, h, rgba).expect("encode png");
        std::fs::write(&path, png).expect("write png");
        path
    }

    fn ink_stroke(paint: &mut Paint, x: f64, y: f64, len: usize, color: [f32; 4]) {
        paint.begin().expect("begin stroke");
        for i in 0..len {
            paint.move_to(
                &Point {
                    x: x + i as f64 * 6.0,
                    y: y + (i as f64 * 0.5).sin() * 14.0,
                    pressure: 0.5,
                    time_ms: i as f64 * 8.0,
                    ..Point::default()
                },
                color,
            );
        }
        paint.end();
    }

    /// Exercises the pieces that can't be unit-asserted by geometry alone:
    /// ruled lines, a paint-core text object mid-edit (caret), and ink. Asserts
    /// the frame actually carries non-paper pixels; the PNG is the real
    /// artifact.
    #[test]
    fn visual_scene_writes_inspectable_pngs() {
        let page = Page::new().unwrap();
        let mut paint = Paint::new(headless_gpu(), &page);
        paint.resize(960, 640);
        paint.set_status("visual");
        paint.set_lined(true);

        ink_stroke(&mut paint, 120.0, 150.0, 24, [0.20, 0.14, 0.08, 1.0]);
        ink_stroke(&mut paint, 120.0, 222.0, 24, [0.20, 0.14, 0.08, 1.0]);

        paint
            .begin_text(120.0, 340.0, [0.65, 0.15, 0.10, 1.0], "visual-t1")
            .expect("text layer");
        paint.text_append("canvas text");
        assert!(paint.text_editing());
        let (w, h, rgba) = render_frame(&mut paint);
        let editing = dump_frame("text-editing", w, h, &rgba);

        match paint.commit_text() {
            Some(TextCommit::Upsert { content, .. }) => {
                assert_eq!(content, "canvas text");
            }
            other => panic!("expected upsert, got {other:?}"),
        }
        let (w, h, rgba) = render_frame(&mut paint);
        let committed = dump_frame("text-committed", w, h, &rgba);

        // Sanity: the frame isn't blank paper.
        let paper = theme::PAPER_RGBA;
        let inked = rgba
            .chunks_exact(4)
            .filter(|p| {
                p[0].abs_diff(paper[0]) > 12
                    || p[1].abs_diff(paper[1]) > 12
                    || p[2].abs_diff(paper[2]) > 12
            })
            .count();
        assert!(inked > 200, "scene rendered {inked} non-paper pixels");
        eprintln!("wrote {} and {}", editing.display(), committed.display());
    }
}
