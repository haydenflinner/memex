//! literate-pad. The iPad front-end's Rust core, behind a C FFI.
//!
//! One `Pad` owns a [`literate_page::Page`] (the Loro doc is the file) plus
//! an optional [`PaintEngine`] bound to a `CAMetalLayer` the Swift shell
//! hands over as a raw pointer. The doc stays authoritative; paint-core only
//! paints. The same rule `host/app`'s `paint.rs` follows, scoped down to
//! what a consumption-and-ink client needs: cards (code text, typeset
//! prose, framed placeholders for kinds we don't render), ink layers, and
//! canvas text. Pencil strokes write into the doc as they draw, so a sync
//! peer sees ink mid-stroke, matching the web host's behavior.
//!
//! All calls are main-thread; the engine is single-threaded everywhere
//! paint-core runs (the JS event loop on web, main here).

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::ffi::{c_char, c_double, c_int, c_uchar, c_void, CStr, CString};

use kurbo::{Affine, Shape};
use literate_page::{Ink, Page, Pen, Point, Stroke, StrokeHandle};
use paint_core::coord::CanvasRect;
use paint_core::document::MoveTarget;
use paint_core::engine::types::StrokeOp;
use paint_core::engine::PaintEngine;
use paint_core::gpu::context::GpuContext;
use paint_core::layer::{LayerId, ObjectId, ObjectSource, TextProps, TextStyle, VectorObject};

// ---- palette: same paper/ink as the native host's theme ---------------

const PAPER_RGBA: [u8; 4] = [38, 33, 28, 255];
const PAPER: [f32; 4] = [
    PAPER_RGBA[0] as f32 / 255.0,
    PAPER_RGBA[1] as f32 / 255.0,
    PAPER_RGBA[2] as f32 / 255.0,
    1.0,
];
const INK: [u8; 4] = [236, 228, 214, 255];
const INK_HEX: &str = "#ece4d6";
const TITLE: [u8; 4] = [220, 210, 196, 255];
const MUTE: [u8; 4] = [150, 142, 130, 255];
const FAIL: [u8; 4] = [226, 126, 112, 255];
const FRAME: [u8; 4] = [96, 88, 78, 160];

/// Source text block layout, matching `host/app` `SourceLayout::PAGE`.
const SRC_SIZE: f64 = 22.0;
const SRC_LEADING: f64 = 1.42;
const TITLE_Y: f64 = 36.0;
const TITLE_SIZE: f32 = 26.0;
const OVERLAY_SIZE: f32 = 17.0;

// ---- view: screen(px) ↔ plane, port of host/app/src/view.rs -----------

#[derive(Debug, Clone, Copy)]
struct View {
    pan_x: f32,
    pan_y: f32,
    zoom: f32,
    canvas_w: f32,
    canvas_h: f32,
    origin_x: f32,
    origin_y: f32,
    screen_w: f32,
    screen_h: f32,
}

impl View {
    const ZOOM_MIN: f32 = 0.05;
    const ZOOM_MAX: f32 = 16.0;

    fn new(canvas_w: f32, canvas_h: f32) -> Self {
        Self {
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            canvas_w,
            canvas_h,
            origin_x: 0.0,
            origin_y: 0.0,
            screen_w: canvas_w,
            screen_h: canvas_h,
        }
    }

    fn clamp_zoom(z: f32) -> f32 {
        z.clamp(Self::ZOOM_MIN, Self::ZOOM_MAX)
    }

    fn canvas_from_screen(&self, x: f64, y: f64) -> (f64, f64) {
        let zoom = Self::clamp_zoom(self.zoom) as f64;
        let sx = self.screen_w as f64 / 2.0 + self.pan_x as f64;
        let sy = self.screen_h as f64 / 2.0 + self.pan_y as f64;
        (
            (x - sx) / zoom + self.canvas_w as f64 / 2.0,
            (y - sy) / zoom + self.canvas_h as f64 / 2.0,
        )
    }

    fn plane_from_screen(&self, x: f64, y: f64) -> (f64, f64) {
        let (x, y) = self.canvas_from_screen(x, y);
        (x + self.origin_x as f64, y + self.origin_y as f64)
    }

    fn pan(&mut self, dx: f32, dy: f32) {
        self.pan_x += dx;
        self.pan_y += dy;
    }

    /// Keep the plane point under `(screen_x, screen_y)` fixed while scaling.
    fn zoom_at(&mut self, screen_x: f32, screen_y: f32, factor: f32) {
        let new_zoom = Self::clamp_zoom(self.zoom * factor);
        let off_x = screen_x - self.screen_w / 2.0;
        let off_y = screen_y - self.screen_h / 2.0;
        self.pan_x = off_x - (off_x - self.pan_x) * new_zoom / self.zoom;
        self.pan_y = off_y - (off_y - self.pan_y) * new_zoom / self.zoom;
        self.zoom = new_zoom;
    }
}

// ---- Pad ---------------------------------------------------------------

pub struct Pad {
    page: Page,
    engine: Option<PaintEngine>,
    view: View,
    /// Every paint-core layer this host created, in z order (bottom → top).
    mounted: Vec<LayerId>,
    /// Page ink-layer id → paint-core raster layer.
    hosts: HashMap<String, LayerId>,
    cards_layer: Option<LayerId>,
    texts_layer: Option<LayerId>,
    /// In-flight doc stroke.
    stroke: Option<StrokeHandle>,
    pen: Pen,
    typesetter: Option<literate_typeset::Typesetter>,
    /// `(markup, wrap.to_bits())` → rasterized typst output, memoized.
    prose_cache: HashMap<(String, u64), Result<(peniko::ImageData, f32), String>>,
    /// Undo as whole-doc snapshots, cheap and correct for ink-scale edits.
    undo_stack: Vec<Vec<u8>>,
    redo_stack: Vec<Vec<u8>>,
}

impl Pad {
    fn new(page: Page) -> Self {
        let (cw, ch) = page_size(&page);
        Self {
            page,
            engine: None,
            view: View::new(cw, ch),
            mounted: Vec::new(),
            hosts: HashMap::new(),
            cards_layer: None,
            texts_layer: None,
            stroke: None,
            pen: Pen::Comment,
            typesetter: None,
            prose_cache: HashMap::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    /// Build the GPU stack on a Swift-provided `CAMetalLayer`. wgpu's Metal
    /// backend sets `drawableSize` at configure time from the surface
    /// config, so the layer only needs a pointer + a size in pixels.
    fn attach(&mut self, layer: *mut c_void, w_px: u32, h_px: u32) -> Result<(), String> {
        let instance = wgpu::Instance::default();
        let surface = unsafe {
            instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer))
                .map_err(|e| format!("surface: {e}"))?
        };
        let gpu = pollster::block_on(GpuContext::new(
            instance,
            surface,
            wgpu::Limits::default(),
            w_px,
            h_px,
        ));
        self.view.screen_w = w_px as f32;
        self.view.screen_h = h_px as f32;
        let (cw, ch) = page_size(&self.page);
        let mut engine = PaintEngine::new(gpu, cw as u32, ch as u32);
        engine.set_viewport_bg(PAPER);
        self.engine = Some(engine);
        self.apply_page_view();
        self.materialize();
        if let Some(engine) = self.engine.as_mut() {
            // Materialization is host setup, not artist history.
            engine.clear_history();
        }
        Ok(())
    }

    /// Read the page's persisted view + canvas window, once per load.
    fn apply_page_view(&mut self) {
        let (px, py, z) = self.page.view();
        self.view.pan_x = px as f32;
        self.view.pan_y = py as f32;
        self.view.zoom = View::clamp_zoom(z as f32);
        let (ox, oy, w, h) = self.page.canvas_rect();
        self.view.origin_x = ox as f32;
        self.view.origin_y = oy as f32;
        self.view.canvas_w = w as f32;
        self.view.canvas_h = h as f32;
        if let Some(engine) = self.engine.as_mut() {
            engine.resize_canvas(CanvasRect::from_xywh(
                ox.round() as i32,
                oy.round() as i32,
                w,
                h,
            ));
        }
        self.apply_view();
    }

    fn apply_view(&mut self) {
        let v = self.view;
        if let Some(engine) = self.engine.as_mut() {
            engine.set_view_transform(
                v.pan_x,
                v.pan_y,
                View::clamp_zoom(v.zoom),
                0.0,
                false,
                v.screen_w,
                v.screen_h,
                // Device pixels per point: every current iPad is 2x. The
                // stabiliser measures pen speed in points through this.
                2.0,
            );
        }
    }

    /// Rebuild every paint-core layer from the doc. Load/merge/undo path,
    /// strokes re-materialize, card + text objects get rebuilt wholesale.
    /// Careful with borrows: `engine` is only held inside single calls, so
    /// `&mut self` helpers (`ensure_host`, `build_*_objects`) stay legal.
    fn materialize(&mut self) {
        if let Some(engine) = self.engine.as_mut() {
            for id in self.mounted.drain(..) {
                let _ = engine.remove_layer(id);
            }
        }
        self.hosts.clear();
        self.cards_layer = None;
        self.texts_layer = None;
        if self.engine.is_none() {
            return;
        }

        // Host chrome: opaque paper under everything (the present shader
        // checkers transparent pixels, so bg can't live on viewport alone).
        if let Some(engine) = self.engine.as_mut() {
            let paper = engine.add_raster_layer(None);
            engine.set_layer_name(paper, "paper");
            engine.fill_background_color(paper, PAPER_RGBA);
            self.mounted.push(paper);
        }

        // Ink hosts in doc order: the two pen roles first, then whatever
        // layer_order lists (named layers from the web host).
        self.ensure_host("comment");
        self.ensure_host("code");
        for id in self.page.layer_order() {
            if id != "comment" && id != "code" {
                self.ensure_host(&id);
            }
        }
        self.replay_strokes();

        // Cards + canvas text live on vector layers above the ink. A vector
        // layer is born via `add_text_layer` (engine has no bare vector
        // constructor); `set_vector_objects` then swaps the seed object out
        // for the real list.
        if let Some(engine) = self.engine.as_mut() {
            let props = text_props(self.page.title(), TITLE_SIZE, 1.1, 0.45, 520.0);
            let (layer, _) = engine.add_text_layer(props, 48.0, TITLE_Y, TITLE, None);
            self.mounted.push(layer);
        }

        let cards = self.build_card_objects();
        let texts = self.build_text_objects();
        if let Some(engine) = self.engine.as_mut() {
            if !cards.is_empty() {
                let (layer, _) = engine.add_text_layer(empty_props(), 0.0, 0.0, INK, None);
                engine.set_layer_name(layer, "cards");
                if let Err(e) = engine.set_vector_objects(layer, cards) {
                    log::warn!("cards: {e}");
                }
                self.mounted.push(layer);
                self.cards_layer = Some(layer);
            }
            if !texts.is_empty() {
                let (layer, _) = engine.add_text_layer(empty_props(), 0.0, 0.0, INK, None);
                engine.set_layer_name(layer, "texts");
                if let Err(e) = engine.set_vector_objects(layer, texts) {
                    log::warn!("texts: {e}");
                }
                self.mounted.push(layer);
                self.texts_layer = Some(layer);
            }
        }
    }

    /// A raster host for page ink-layer `id`, inserted under the cards/text
    /// chrome when created late. Layer offset is baked into stroke points
    /// (the doc stores layer-local coords), never into the paint-core layer.
    fn ensure_host(&mut self, doc_id: &str) -> Option<LayerId> {
        if let Some(id) = self.hosts.get(doc_id) {
            return Some(*id);
        }
        let engine = self.engine.as_mut()?;
        let id = engine.add_raster_layer(None);
        engine.set_layer_name(id, doc_id);
        engine.set_layer_visible(id, self.page.layer_visible(doc_id));
        // Keep ink under card text if that chrome already exists.
        if let Some(top) = self.cards_layer.or(self.texts_layer) {
            let _ = engine.move_layer(id, MoveTarget::Before(top));
        }
        self.mounted.push(id);
        self.hosts.insert(doc_id.to_string(), id);
        Some(id)
    }

    fn replay_strokes(&mut self) {
        if !self.page.has_ink() {
            return;
        }
        let Ok(strokes) = self.page.strokes() else {
            return;
        };
        for stroke in strokes {
            self.paint_stroke(&stroke);
        }
    }

    /// `move_layer` isn't enough for late hosts (they land above chrome);
    /// drop `mounted`'s tracking entry when the move retargets order.
    fn paint_stroke(&mut self, stroke: &Stroke) {
        if stroke.points.is_empty() {
            return;
        }
        let Some(layer) = self.ensure_host(&stroke.layer) else {
            return;
        };
        let (ox, oy) = self.page.stroke_offset(&stroke.layer);
        let engine = self.engine.as_mut().unwrap();
        load_ink(engine, &stroke.brush, stroke.size, stroke.erase);
        engine.set_foreground_color(stroke.color);
        if engine.begin_stroke(layer).is_err() {
            return;
        }
        for p in &stroke.points {
            engine.stroke_to(point_op(&p.clone().shifted(ox, oy)));
        }
        engine.end_stroke();
    }

    /// One card → vector objects: a frame, then content (numbered code
    /// text, typeset prose, or a `kind` placeholder for unrendered kinds).
    fn build_card_objects(&mut self) -> Vec<VectorObject> {
        let mut objects = Vec::new();
        let mut first_line = 1usize;
        for card in self.page.cards() {
            if card.hidden {
                continue;
            }
            objects.push(frame_object(&card));
            match card.kind.as_str() {
                "code" => {
                    let text = numbered_source(&card.text, first_line);
                    first_line += card.text.lines().count() + 1;
                    let props = text_props(text, SRC_SIZE as f32, SRC_LEADING as f32, 0.2, 430.0);
                    objects.push(VectorObject::text(
                        props,
                        Affine::translate((card.x, card.y)),
                        solid(INK),
                    ));
                }
                "prose" => objects.push(self.prose_object(&card.text, card.x, card.y, card.w)),
                other => {
                    let mut props =
                        text_props(format!("[{other} card]"), OVERLAY_SIZE, 1.45, 0.15, 400.0);
                    props.style = TextStyle::Italic;
                    objects.push(VectorObject::text(
                        props,
                        Affine::translate((card.x + 8.0, card.y + 8.0)),
                        solid(MUTE),
                    ));
                }
            }
        }
        objects
    }

    fn build_text_objects(&mut self) -> Vec<VectorObject> {
        let Ok(texts) = self.page.texts() else {
            return Vec::new();
        };
        texts
            .iter()
            .map(|t| {
                let [r, g, b, a] = t.color;
                let props = text_props(t.content.clone(), t.size, 1.2, 0.15, 400.0);
                VectorObject::text(
                    props,
                    Affine::translate((t.x, t.y)),
                    solid([
                        (r * 255.0) as u8,
                        (g * 255.0) as u8,
                        (b * 255.0) as u8,
                        (a * 255.0) as u8,
                    ]),
                )
            })
            .collect()
    }

    /// Rasterize prose markup through typst, memoized (same shape as the
    /// host app's `prose_object`: image fill on a natural-size rect).
    fn prose_object(&mut self, markup: &str, x: f64, y: f64, wrap: f64) -> VectorObject {
        let wrap = if wrap > 8.0 { wrap } else { 280.0 };
        let key = (markup.to_string(), wrap.to_bits());
        if !self.prose_cache.contains_key(&key) {
            let ts = self
                .typesetter
                .get_or_insert_with(literate_typeset::Typesetter::new);
            let img = ts
                .render(markup, wrap, literate_typeset::PIXELS_PER_UNIT, INK_HEX)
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
            self.prose_cache.insert(key.clone(), img);
        }
        match self.prose_cache.get(&key).unwrap() {
            Ok((img, ppp)) => VectorObject {
                id: ObjectId::UNASSIGNED,
                transform: Affine::translate((x, y)) * Affine::scale(1.0 / *ppp as f64),
                fill: Some(peniko::Brush::Image(peniko::ImageBrush::new(img.clone()))),
                stroke: None,
                guide: false,
                source: ObjectSource::Path(
                    kurbo::Rect::new(0.0, 0.0, img.width as f64, img.height as f64).to_path(0.1),
                ),
            },
            Err(msg) => {
                let mut props = text_props(
                    format!("typst: {}", msg.lines().next().unwrap_or(msg)),
                    OVERLAY_SIZE,
                    1.45,
                    0.15,
                    400.0,
                );
                props.letter_spacing = 0.15;
                VectorObject::text(props, Affine::translate((x, y)), solid(FAIL))
            }
        }
    }
}

fn page_size(page: &Page) -> (f32, f32) {
    (
        page.width().unwrap_or(literate_page::WIDTH) as f32,
        page.height().unwrap_or(literate_page::HEIGHT) as f32,
    )
}

fn text_props(text: String, size: f32, leading: f32, tracking: f32, wght: f32) -> TextProps {
    let mut props = TextProps::new(text);
    props.size = size;
    props.line_height = leading;
    props.letter_spacing = tracking;
    props.variations = BTreeMap::from([("wght".to_string(), wght)]);
    props
}

/// Seed for `add_text_layer` when the real objects come from
/// `set_vector_objects` right after. Invisible empty text.
fn empty_props() -> TextProps {
    TextProps::new(String::new())
}

fn solid(color: [u8; 4]) -> peniko::Brush {
    peniko::Brush::Solid(peniko::Color::from_rgba8(
        color[0], color[1], color[2], color[3],
    ))
}

fn frame_object(card: &literate_page::Card) -> VectorObject {
    let stroke = kurbo::Stroke::new(1.25);
    VectorObject {
        id: ObjectId::UNASSIGNED,
        transform: Affine::IDENTITY,
        fill: None,
        stroke: Some((stroke, solid(FRAME))),
        guide: false,
        source: ObjectSource::Path(
            kurbo::Rect::new(
                card.x - 12.0,
                card.y - 24.0,
                card.x + card.w + 12.0,
                card.y + card.h,
            )
            .to_path(1.5),
        ),
    }
}

/// `{n:>3} · {line}` gutter numbering. The host app's numbered source,
/// minus the check-mark and debugger-arrow decorations the pad can't run.
fn numbered_source(s: &str, first_line: usize) -> String {
    let mut lines: Vec<String> = s
        .lines()
        .enumerate()
        .map(|(i, line)| format!("{:>3} · {line}", first_line + i))
        .collect();
    if s.ends_with('\n') {
        lines.push(format!("{:>3} · ", first_line + lines.len()));
    }
    lines.join("\n")
}

fn load_ink(engine: &mut PaintEngine, brush: &str, size: f32, erase: bool) {
    let _ = engine.brush_load(brush);
    let _ = engine.brush_graph_set_input(
        "brush_settings",
        "stabilize",
        paint_core::brush::input_value::InputValue::Scalar(0.55),
    );
    let _ = engine.brush_graph_set_input(
        "brush_settings",
        "size",
        paint_core::brush::input_value::InputValue::Scalar(size),
    );
    engine.set_brush_blend_mode(if erase { 1 } else { 0 });
}

/// One stored point as paint-core's op. The colour is the engine's foreground,
/// set once per stroke (`set_foreground_color`) before `begin_stroke`.
fn point_op(p: &Point) -> StrokeOp {
    StrokeOp::BrushStroke {
        x: p.x as f32,
        y: p.y as f32,
        pressure: p.pressure as f32,
        x_tilt: p.tilt_x as f32,
        y_tilt: p.tilt_y as f32,
        rotation: p.twist as f32,
        tangential_pressure: 0.0,
        time_ms: p.time_ms,
    }
}

// ---- FFI ---------------------------------------------------------------

thread_local! {
    static LAST_ERROR: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn set_error(msg: impl Into<String>) {
    let mut bytes = msg.into().into_bytes();
    bytes.retain(|b| *b != 0);
    bytes.push(0);
    LAST_ERROR.with(|e| *e.borrow_mut() = bytes);
}

/// Last error as a borrowed C string (valid until the next failing call).
#[no_mangle]
pub extern "C" fn ninapad_last_error() -> *const c_char {
    LAST_ERROR.with(|e| e.borrow().as_ptr() as *const c_char)
}

#[no_mangle]
pub extern "C" fn ninapad_new() -> *mut Pad {
    match Page::new() {
        Ok(page) => Box::into_raw(Box::new(Pad::new(page))),
        Err(e) => {
            set_error(e.to_string());
            std::ptr::null_mut()
        }
    }
}

/// Load a `.loro` document. Returns NULL on failure (`ninapad_last_error`).
#[no_mangle]
pub extern "C" fn ninapad_load(bytes: *const c_uchar, len: usize) -> *mut Pad {
    if bytes.is_null() {
        set_error("null bytes");
        return std::ptr::null_mut();
    }
    let bytes = unsafe { std::slice::from_raw_parts(bytes, len) };
    match Page::load(bytes) {
        Ok(page) => Box::into_raw(Box::new(Pad::new(page))),
        Err(e) => {
            set_error(e.to_string());
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn ninapad_free(pad: *mut Pad) {
    if !pad.is_null() {
        drop(unsafe { Box::from_raw(pad) });
    }
}

/// Full `.loro` export (snapshot + pending ops). Free with `ninapad_free_bytes`.
#[no_mangle]
pub extern "C" fn ninapad_save(pad: *mut Pad, out_len: *mut usize) -> *mut c_uchar {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        set_error("null pad");
        return std::ptr::null_mut();
    };
    let bytes = pad.page.save();
    let len = bytes.len();
    let ptr = Box::into_raw(bytes.into_boxed_slice()) as *mut c_uchar;
    unsafe { *out_len = len };
    ptr
}

#[no_mangle]
pub extern "C" fn ninapad_free_bytes(ptr: *mut c_uchar, len: usize) {
    if !ptr.is_null() {
        drop(unsafe { Box::from_raw(std::slice::from_raw_parts_mut(ptr, len)) });
    }
}

/// Merge another `.loro` into the open doc (CRDT merge, the equivalent
/// of dropping a page file onto the native window). Returns 0 on success.
#[no_mangle]
pub extern "C" fn ninapad_merge(pad: *mut Pad, bytes: *const c_uchar, len: usize) -> c_int {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        set_error("null pad");
        return -1;
    };
    let bytes = unsafe { std::slice::from_raw_parts(bytes, len) };
    match Page::load(bytes).and_then(|mut other| pad.page.merge(&mut other)) {
        Ok(()) => {
            pad.materialize();
            0
        }
        Err(e) => {
            set_error(e.to_string());
            -1
        }
    }
}

/// `{"title":…, "cards":n, "strokes":n, "layers":n, "undo":n}`. The shell's
/// status line. Free with `ninapad_free_str`.
#[no_mangle]
pub extern "C" fn ninapad_info_json(pad: *mut Pad) -> *mut c_char {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        return std::ptr::null_mut();
    };
    let strokes = pad.page.strokes().map(|s| s.len()).unwrap_or(0);
    let info = serde_json::json!({
        "title": pad.page.title(),
        "cards": pad.page.cards().len(),
        "strokes": strokes,
        "layers": pad.page.layer_ids().map(|l| l.len()).unwrap_or(0),
        "undo": pad.undo_stack.len(),
    });
    match CString::new(info.to_string()) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn ninapad_free_str(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) });
    }
}

// ---- GPU / view ---------------------------------------------------------

/// Attach the engine to a `CAMetalLayer`. `w`/`h` are the view's size in
/// *points*, `scale` the contents scale. Pixels are computed internally.
/// Returns 0 on success. Call again only after `ninapad_free`.
#[no_mangle]
pub extern "C" fn ninapad_gpu_attach(
    pad: *mut Pad,
    metal_layer: *mut c_void,
    w: c_double,
    h: c_double,
    scale: c_double,
) -> c_int {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        set_error("null pad");
        return -1;
    };
    if pad.engine.is_some() {
        return 0;
    }
    let (wp, hp) = ((w * scale).max(1.0) as u32, (h * scale).max(1.0) as u32);
    match pad.attach(metal_layer, wp, hp) {
        Ok(()) => 0,
        Err(e) => {
            set_error(e);
            -1
        }
    }
}

/// View resize (points + scale, same convention as `ninapad_gpu_attach`).
#[no_mangle]
pub extern "C" fn ninapad_resize(pad: *mut Pad, w: c_double, h: c_double, scale: c_double) {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        return;
    };
    let (wp, hp) = ((w * scale).max(1.0) as u32, (h * scale).max(1.0) as u32);
    pad.view.screen_w = wp as f32;
    pad.view.screen_h = hp as f32;
    if let Some(engine) = pad.engine.as_mut() {
        engine.resize(wp, hp);
    }
    pad.apply_view();
}

/// Render one frame. Returns nonzero while the engine wants more frames
/// (animations/pending readbacks); the shell can pause its display link.
#[no_mangle]
pub extern "C" fn ninapad_render(pad: *mut Pad, time_secs: c_double) -> c_int {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        return 0;
    };
    match pad.engine.as_mut() {
        Some(engine) => engine.render(time_secs as f32) as c_int,
        None => 0,
    }
}

/// Screen-space pan delta, in pixels.
#[no_mangle]
pub extern "C" fn ninapad_pan(pad: *mut Pad, dx: c_double, dy: c_double) {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        return;
    };
    pad.view.pan(dx as f32, dy as f32);
    pad.apply_view();
}

/// Zoom about a screen point (pixels), keeping it fixed.
#[no_mangle]
pub extern "C" fn ninapad_zoom(pad: *mut Pad, sx: c_double, sy: c_double, factor: c_double) {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        return;
    };
    pad.view.zoom_at(sx as f32, sy as f32, factor as f32);
    pad.apply_view();
}

/// Persist the camera into the doc (`meta` pan/zoom, the same fields the
/// other hosts read on open).
#[no_mangle]
pub extern "C" fn ninapad_set_view(pad: *mut Pad) {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        return;
    };
    let v = pad.view;
    let _ = pad
        .page
        .set_view(v.pan_x as f64, v.pan_y as f64, v.zoom as f64);
}

// ---- ink ----------------------------------------------------------------

/// Pick the pen: `"comment"` (orange) or `"code"` (teal).
#[no_mangle]
pub extern "C" fn ninapad_set_pen(pad: *mut Pad, name: *const c_char) {
    let (Some(pad), Some(name)) = (unsafe { pad.as_mut() }, cstr(name)) else {
        return;
    };
    if let Some(pen) = Pen::from_str(&name) {
        pad.pen = pen;
    }
}

/// Pencil down, screen pixels. The point goes to the doc immediately
/// (layer-local coords) and to the engine's live stroke (plane coords).
#[no_mangle]
pub extern "C" fn ninapad_ink_begin(
    pad: *mut Pad,
    sx: c_double,
    sy: c_double,
    pressure: c_double,
    time_ms: c_double,
) {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        return;
    };
    let (px, py) = pad.view.plane_from_screen(sx, sy);
    let layer = pad.pen.layer_id();
    let (ox, oy) = pad.page.stroke_offset(layer);

    // Whole-doc snapshot undo: ink-scale edits make this cheap enough.
    if let Ok(snap) = snapshot(&mut pad.page) {
        pad.undo_stack.push(snap);
        pad.redo_stack.clear();
    }

    let ink = Ink::from_pen(pad.pen);
    match pad.page.start_stroke_on(layer, &ink) {
        Ok(handle) => {
            let _ = pad.page.push_point(
                &handle,
                Point {
                    x: px - ox,
                    y: py - oy,
                    pressure,
                    time_ms,
                    ..Point::default()
                },
            );
            pad.stroke = Some(handle);
        }
        Err(e) => {
            set_error(format!("stroke: {e}"));
            return;
        }
    }
    let host = pad.ensure_host(layer);
    if let (Some(engine), Some(host)) = (pad.engine.as_mut(), host) {
        // begin_stroke commits a floating paste itself (commit_pending_edits)
        load_ink(engine, &ink.brush, ink.size, ink.erase);
        engine.set_foreground_color(pad.pen.color());
        if engine.begin_stroke(host).is_ok() {
            engine.stroke_to(point_op(&Point {
                x: px,
                y: py,
                pressure,
                time_ms,
                ..Point::default()
            }));
        }
    }
}

#[no_mangle]
pub extern "C" fn ninapad_ink_move(
    pad: *mut Pad,
    sx: c_double,
    sy: c_double,
    pressure: c_double,
    time_ms: c_double,
) {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        return;
    };
    let (px, py) = pad.view.plane_from_screen(sx, sy);
    let layer = pad.pen.layer_id();
    let (ox, oy) = pad.page.stroke_offset(layer);
    if let Some(handle) = pad.stroke.as_ref() {
        let _ = pad.page.push_point(
            handle,
            Point {
                x: px - ox,
                y: py - oy,
                pressure,
                time_ms,
                ..Point::default()
            },
        );
    }
    if let Some(engine) = pad.engine.as_mut() {
        engine.stroke_to(point_op(&Point {
            x: px,
            y: py,
            pressure,
            time_ms,
            ..Point::default()
        }));
    }
}

#[no_mangle]
pub extern "C" fn ninapad_ink_end(pad: *mut Pad) {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        return;
    };
    pad.stroke = None;
    if let Some(engine) = pad.engine.as_mut() {
        engine.end_stroke();
    }
}

/// Cancel the in-flight stroke: drop the handle and delete its partial
/// doc entry, matching the web host's `cancelStroke` semantics.
#[no_mangle]
pub extern "C" fn ninapad_ink_cancel(pad: *mut Pad) {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        return;
    };
    if let Some(handle) = pad.stroke.take() {
        let _ = pad.page.delete_stroke(&handle.id);
        let _ = pad.undo_stack.pop();
    }
    if let Some(engine) = pad.engine.as_mut() {
        // No engine-level abort: commit then roll the painted pixels back
        // through paint-core's own stroke undo.
        engine.end_stroke();
        engine.undo();
    }
}

/// Snapshot-restore undo (strokes are the pad's only edits for now).
/// Returns nonzero when something was undone. The shell should re-render.
#[no_mangle]
pub extern "C" fn ninapad_undo(pad: *mut Pad) -> c_int {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        return 0;
    };
    let Some(snap) = pad.undo_stack.pop() else {
        return 0;
    };
    if let Ok(now) = snapshot(&mut pad.page) {
        pad.redo_stack.push(now);
    }
    if pad.page.restore(&snap).is_err() {
        return 0;
    }
    pad.materialize();
    1
}

#[no_mangle]
pub extern "C" fn ninapad_redo(pad: *mut Pad) -> c_int {
    let Some(pad) = (unsafe { pad.as_mut() }) else {
        return 0;
    };
    let Some(snap) = pad.redo_stack.pop() else {
        return 0;
    };
    if let Ok(now) = snapshot(&mut pad.page) {
        pad.undo_stack.push(now);
    }
    if pad.page.restore(&snap).is_err() {
        return 0;
    }
    pad.materialize();
    1
}

fn snapshot(page: &mut Page) -> Result<Vec<u8>, String> {
    page.export_state_only().map_err(|e| e.to_string())
}

fn cstr(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    Some(
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_materializes_and_paints_strokes_with_paint_core() {
        let page = Page::new().expect("new page");
        let mut pad = Pad::new(page);
        let (cw, ch) = page_size(&pad.page);
        let mut engine = PaintEngine::new(GpuContext::new_cpu(), cw as u32, ch as u32);
        engine.set_viewport_bg(PAPER);
        pad.engine = Some(engine);
        pad.apply_page_view();
        pad.materialize();
        assert!(!pad.mounted.is_empty(), "expected mounted paint-core layers");

        // Paint a live stroke through FFI entrypoints and verify doc + undo/redo
        let ptr: *mut Pad = &mut pad;
        ninapad_ink_begin(ptr, 120.0, 120.0, 0.8, 0.0);
        ninapad_ink_move(ptr, 180.0, 140.0, 0.9, 16.0);
        ninapad_ink_end(ptr);
        assert_eq!(pad.page.strokes().unwrap().len(), 1);

        let engine = pad.engine.as_mut().unwrap();
        let comp = engine.composite_canvas(None, false);
        assert!(
            comp.chunks_exact(4)
                .any(|p| p[0].abs_diff(PAPER_RGBA[0]) > 10 || p[1].abs_diff(PAPER_RGBA[1]) > 10),
            "expected non-paper ink/title pixels on pad canvas"
        );

        assert_eq!(ninapad_undo(ptr), 1);
        assert_eq!(pad.page.strokes().unwrap().len(), 0);
        assert_eq!(ninapad_redo(ptr), 1);
        assert_eq!(pad.page.strokes().unwrap().len(), 1);
    }
}
