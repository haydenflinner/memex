//! Native paint engine (`PaintEngine`): sparse 256×256 tile layers,
//! 16 W3C blend modes, Shokado/Bento WGSL compute acceleration with CPU parity fallback,
//! vector/text layers, brush engine, floating transforms, masks, selection, and archive I/O.

pub mod types;

use std::collections::HashMap;

use kurbo::Affine;
use peniko::{Brush, Color};

use crate::blend::{composite_slice, premul_rgba8, unpack_rgba8, BlendMode};
use crate::brush::input_value::InputValue;
use crate::brush::{
    render_dab_preview_png, render_stroke_preview_png, BrushPreset, BrushState, StrokeSession,
    SymmetryMode,
};
use crate::coord::{CanvasRect, MAX_CANVAS_DIM};
use crate::document::{LayerContent, LayerNode, MaskData, MoveTarget};
use crate::engine::types::{ExportImage, StrokeOp};
use crate::filters::{apply_filter_cpu, apply_veil_cpu, FilterKind, VeilKind};
use crate::flood::{combine_selection_masks, scanline_contiguous_mask, SelectionMode};
use crate::gpu::context::GpuContext;
use crate::gpu::overlay::{draw_overlays_rgba, OverlayPrimitive};
use crate::io::{
    encode_png, pack_archive, premul_from_straight, straight_from_premul, unpack_archive,
};
use crate::layer::{
    rasterize_vector_objects, LayerId, ObjectId, ObjectSource, TextObjectInfo, TextProps,
    TextStyle, VectorObject,
};
use crate::tiles::{DirtyTileRecorder, HistoryStack, TileStore};
use crate::transform::Transform;

struct ActiveStroke {
    layer_id: LayerId,
    is_mask: bool,
    session: StrokeSession,
    recorder: DirtyTileRecorder,
}

struct FloatingTransform {
    layer_id: LayerId,
    orig_bounds: CanvasRect,
    /// Premultiplied RGBA8 snapshot of `orig_bounds` lifted out of `layer_id`.
    orig_premul: Vec<u8>,
    transform: Transform,
}

#[derive(Debug, Clone, Copy)]
struct ViewState {
    pan_x: f32,
    pan_y: f32,
    zoom: f32,
    rotation: f32,
    flip_x: bool,
    screen_w: f32,
    screen_h: f32,
    #[allow(dead_code)]
    dpr: f32,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            rotation: 0.0,
            flip_x: false,
            screen_w: 1280.0,
            screen_h: 800.0,
            dpr: 1.0,
        }
    }
}

/// Native GPU/CPU paint engine shared by `host/app` (macOS/desktop) and `host/pad` (iPad).
pub struct PaintEngine {
    gpu: GpuContext,
    canvas: CanvasRect,
    viewport_bg: [f32; 4],
    view: ViewState,
    next_layer_id: u64,
    next_object_id: u64,
    /// Ordered bottom → top.
    layers: Vec<LayerNode>,
    /// Layers that requested `fill_background_color` auto-refill on canvas resize.
    bg_fills: HashMap<LayerId, [u8; 4]>,
    masks: HashMap<LayerId, MaskData>,
    selection: Option<TileStore>,
    has_selection: bool,
    brush: BrushState,
    active_stroke: Option<ActiveStroke>,
    floating: Option<FloatingTransform>,
    overlays: Vec<OverlayPrimitive>,
    isolated_node: Option<LayerId>,
    pending_export: Option<Option<LayerId>>,
    ready_export: Option<ExportImage>,
    history: HistoryStack,
    dirty: bool,
    cached_composite: Vec<u8>,
    dab_thumb_cache: HashMap<String, Vec<u8>>,
    stroke_thumb_cache: HashMap<String, Vec<u8>>,
}

impl PaintEngine {
    pub fn new(gpu: GpuContext, width: u32, height: u32) -> Self {
        let w = width.clamp(1, MAX_CANVAS_DIM);
        let h = height.clamp(1, MAX_CANVAS_DIM);
        Self {
            gpu,
            canvas: CanvasRect::from_xywh(0, 0, w, h),
            viewport_bg: [0.15, 0.13, 0.11, 1.0],
            view: ViewState {
                screen_w: w as f32,
                screen_h: h as f32,
                ..ViewState::default()
            },
            next_layer_id: 1,
            next_object_id: 1,
            layers: Vec::new(),
            bg_fills: HashMap::new(),
            masks: HashMap::new(),
            selection: None,
            has_selection: false,
            brush: BrushState::default(),
            active_stroke: None,
            floating: None,
            overlays: Vec::new(),
            isolated_node: None,
            pending_export: None,
            ready_export: None,
            history: HistoryStack::new(64),
            dirty: true,
            cached_composite: Vec::new(),
            dab_thumb_cache: HashMap::new(),
            stroke_thumb_cache: HashMap::new(),
        }
    }

    fn alloc_layer_id(&mut self) -> LayerId {
        let id = LayerId(self.next_layer_id);
        self.next_layer_id += 1;
        id
    }

    fn alloc_object_id(&mut self) -> ObjectId {
        let id = ObjectId(self.next_object_id);
        self.next_object_id += 1;
        id
    }

    pub fn gpu(&self) -> &GpuContext {
        &self.gpu
    }

    pub fn set_viewport_bg(&mut self, color: [f32; 4]) {
        self.viewport_bg = color;
        self.dirty = true;
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.view.screen_w = width.max(1) as f32;
        self.view.screen_h = height.max(1) as f32;
        self.gpu.resize(width, height);
        self.dirty = true;
    }

    pub fn resize_canvas(&mut self, rect: CanvasRect) {
        let clamped = CanvasRect::from_xywh(
            rect.x0(),
            rect.y0(),
            rect.width.clamp(1, MAX_CANVAS_DIM),
            rect.height.clamp(1, MAX_CANVAS_DIM),
        );
        self.canvas = clamped;
        // Keep background-filled paper layers covering the updated canvas window.
        let fills: Vec<(LayerId, [u8; 4])> = self.bg_fills.iter().map(|(&k, &v)| (k, v)).collect();
        for (id, rgba) in fills {
            if let Some(layer) = self.layers.iter_mut().find(|l| l.id == id) {
                if let LayerContent::Raster(tiles) = &mut layer.content {
                    tiles.fill_rect_rgba(
                        clamped.x0(),
                        clamped.y0(),
                        clamped.width,
                        clamped.height,
                        premul_rgba8(rgba),
                    );
                }
            }
        }
        self.dirty = true;
    }

    pub fn canvas_rect(&self) -> CanvasRect {
        self.canvas
    }

    pub fn canvas_dimensions(&self) -> (u32, u32) {
        (self.canvas.width, self.canvas.height)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_view_transform(
        &mut self,
        pan_x: f32,
        pan_y: f32,
        zoom: f32,
        rotation: f32,
        flip_x: bool,
        screen_w: f32,
        screen_h: f32,
        dpr: f32,
    ) {
        self.view = ViewState {
            pan_x,
            pan_y,
            zoom: zoom.max(0.01),
            rotation,
            flip_x,
            screen_w: screen_w.max(1.0),
            screen_h: screen_h.max(1.0),
            dpr: dpr.max(0.5),
        };
        self.dirty = true;
    }

    // ---- Layers ---------------------------------------------------------

    pub fn add_raster_layer(&mut self, _parent: Option<LayerId>) -> LayerId {
        let id = self.alloc_layer_id();
        let name = format!("Layer {}", id.0);
        self.layers.push(LayerNode::new_raster(id, name));
        self.dirty = true;
        id
    }

    pub fn remove_layer(&mut self, id: LayerId) -> Result<(), String> {
        if self.floating.as_ref().is_some_and(|f| f.layer_id == id) {
            self.floating = None;
        }
        if let Some(pos) = self.layers.iter().position(|l| l.id == id) {
            let removed = self.layers.remove(pos);
            self.bg_fills.remove(&id);
            if let Some(mid) = removed.mask_id {
                self.masks.remove(&mid);
            }
            self.dirty = true;
            return Ok(());
        }
        if let Some(mask) = self.masks.remove(&id) {
            if let Some(host) = self.layers.iter_mut().find(|l| l.id == mask.host) {
                host.mask_id = None;
            }
            self.dirty = true;
            return Ok(());
        }
        Err(format!("layer {id:?} not found"))
    }

    pub fn set_layer_name(&mut self, id: LayerId, name: &str) {
        if let Some(layer) = self.layers.iter_mut().find(|l| l.id == id) {
            layer.name = name.to_string();
        } else if let Some(mask) = self.masks.get_mut(&id) {
            mask.name = name.to_string();
        }
    }

    pub fn set_layer_visible(&mut self, id: LayerId, visible: bool) {
        if let Some(layer) = self.layers.iter_mut().find(|l| l.id == id) {
            layer.visible = visible;
            self.dirty = true;
        } else if let Some(mask) = self.masks.get_mut(&id) {
            mask.visible = visible;
            self.dirty = true;
        }
    }

    pub fn set_layer_opacity(&mut self, id: LayerId, opacity: f32) {
        if let Some(layer) = self.layers.iter_mut().find(|l| l.id == id) {
            layer.opacity = opacity.clamp(0.0, 1.0);
            self.dirty = true;
        }
    }

    pub fn set_layer_blend_mode(&mut self, id: LayerId, mode: BlendMode) {
        if let Some(layer) = self.layers.iter_mut().find(|l| l.id == id) {
            layer.blend_mode = mode;
            self.dirty = true;
        }
    }

    pub fn move_layer(&mut self, id: LayerId, target: MoveTarget) -> Result<(), String> {
        let Some(from_idx) = self.layers.iter().position(|l| l.id == id) else {
            return Err(format!("layer {id:?} not found"));
        };
        let target_id = match target {
            MoveTarget::Before(t) | MoveTarget::After(t) | MoveTarget::Into(t) => t,
        };
        if id == target_id {
            return Ok(());
        }
        let node = self.layers.remove(from_idx);
        let Some(target_idx) = self.layers.iter().position(|l| l.id == target_id) else {
            self.layers.insert(from_idx.min(self.layers.len()), node);
            return Err(format!("target layer {target_id:?} not found"));
        };
        let insert_idx = match target {
            MoveTarget::Before(_) => target_idx,
            MoveTarget::After(_) | MoveTarget::Into(_) => target_idx + 1,
        };
        self.layers.insert(insert_idx, node);
        self.dirty = true;
        Ok(())
    }

    pub fn fill_background_color(&mut self, id: LayerId, rgba: [u8; 4]) {
        self.bg_fills.insert(id, rgba);
        let c = self.canvas;
        if let Some(layer) = self.layers.iter_mut().find(|l| l.id == id) {
            if let LayerContent::Raster(tiles) = &mut layer.content {
                tiles.fill_rect_rgba(c.x0(), c.y0(), c.width, c.height, premul_rgba8(rgba));
                self.dirty = true;
            }
        }
    }

    /// Paste a straight RGBA8 raster image as a new raster layer positioned at `(x, y)`.
    pub fn paste_image(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
        x: i32,
        y: i32,
        parent: Option<LayerId>,
    ) -> LayerId {
        let id = self.add_raster_layer(parent);
        let expected = (width as usize) * (height as usize) * 4;
        if width > 0 && height > 0 && rgba.len() >= expected {
            let premul = premul_from_straight(&rgba[..expected]);
            if let Some(layer) = self.layers.iter_mut().find(|l| l.id == id) {
                if let LayerContent::Raster(tiles) = &mut layer.content {
                    tiles.write_rect(x, y, width, height, &premul);
                }
            }
        }
        self.dirty = true;
        id
    }

    pub fn layer_bounds(&self, id: LayerId) -> Option<CanvasRect> {
        if let Some(flt) = &self.floating {
            if flt.layer_id == id {
                return Some(transformed_rect(flt.orig_bounds, flt.transform));
            }
        }
        if let Some(layer) = self.layers.iter().find(|l| l.id == id) {
            return match &layer.content {
                LayerContent::Raster(tiles) => tiles.content_bounds(),
                LayerContent::Vector(objs) => {
                    let mut acc: Option<CanvasRect> = None;
                    for o in objs {
                        if let Some(b) = o.world_bounds() {
                            acc = Some(match acc {
                                Some(cur) => cur.union(b),
                                None => b,
                            });
                        }
                    }
                    acc
                }
                LayerContent::Group => None,
            };
        }
        if let Some(mask) = self.masks.get(&id) {
            return mask.tiles.content_bounds();
        }
        None
    }

    // ---- Masks & Selection ----------------------------------------------

    pub fn add_mask(&mut self, host: LayerId) -> Result<LayerId, String> {
        let Some(idx) = self.layers.iter().position(|l| l.id == host) else {
            return Err(format!("host layer {host:?} not found"));
        };
        if let Some(existing) = self.layers[idx].mask_id {
            return Ok(existing);
        }
        let mid = self.alloc_layer_id();
        let tiles = if self.has_selection {
            self.selection
                .clone()
                .unwrap_or_else(|| TileStore::new_mask(0))
        } else {
            TileStore::new_mask(255)
        };
        self.masks.insert(
            mid,
            MaskData {
                id: mid,
                host,
                name: "Mask".into(),
                visible: true,
                tiles,
            },
        );
        self.layers[idx].mask_id = Some(mid);
        self.dirty = true;
        Ok(mid)
    }

    pub fn host_mask_id(&self, host: LayerId) -> Option<LayerId> {
        self.layers
            .iter()
            .find(|l| l.id == host)
            .and_then(|l| l.mask_id)
    }

    pub fn alpha_to_selection(&mut self, id: LayerId) {
        let Some(layer) = self.layers.iter().find(|l| l.id == id) else {
            return;
        };
        let LayerContent::Raster(tiles) = &layer.content else {
            return;
        };
        let Some(bounds) = tiles.content_bounds() else {
            self.clear_selection();
            return;
        };
        let rgba = tiles.read_rect(bounds.x0(), bounds.y0(), bounds.width, bounds.height);
        let mut mask = vec![0u8; (bounds.width * bounds.height) as usize];
        let mut any = false;
        for (i, px) in rgba.as_chunks::<4>().0.iter().enumerate() {
            mask[i] = px[3];
            if px[3] > 0 {
                any = true;
            }
        }
        if any {
            let mut sel = TileStore::new_mask(0);
            sel.write_rect(bounds.x0(), bounds.y0(), bounds.width, bounds.height, &mask);
            self.selection = Some(sel);
            self.has_selection = true;
        } else {
            self.clear_selection();
        }
        self.dirty = true;
    }

    pub fn has_selection(&self) -> bool {
        self.has_selection
    }

    pub fn clear_selection(&mut self) {
        self.selection = None;
        self.has_selection = false;
        self.dirty = true;
    }

    /// Contiguous Magic Wand selection over a raster layer within the canvas window.
    pub fn select_magic_wand(
        &mut self,
        layer_id: LayerId,
        seed_x: f32,
        seed_y: f32,
        tolerance: f32,
        mode: SelectionMode,
    ) -> usize {
        let Some(layer) = self.layers.iter().find(|l| l.id == layer_id) else {
            return 0;
        };
        let LayerContent::Raster(tiles) = &layer.content else {
            return 0;
        };
        let c = self.canvas;
        let lx = (seed_x - c.x0() as f32).floor() as i32;
        let ly = (seed_y - c.y0() as f32).floor() as i32;
        let buf = tiles.read_rect(c.x0(), c.y0(), c.width, c.height);
        let wand = scanline_contiguous_mask(&buf, c.width, c.height, lx, ly, tolerance, None);
        let prev = if self.has_selection {
            self.selection
                .as_ref()
                .map(|s| s.read_rect(c.x0(), c.y0(), c.width, c.height))
        } else {
            None
        };
        let (combined, count) = combine_selection_masks(&wand, prev.as_deref(), mode);
        if count == 0 {
            self.clear_selection();
        } else {
            let mut sel = TileStore::new_mask(0);
            sel.write_rect(c.x0(), c.y0(), c.width, c.height, &combined);
            self.selection = Some(sel);
            self.has_selection = true;
            self.dirty = true;
        }
        count
    }

    /// Contiguous scanline flood fill on a raster layer (respects active selection, records undo).
    pub fn flood_fill(
        &mut self,
        layer_id: LayerId,
        x: f32,
        y: f32,
        rgba: [u8; 4],
        tolerance: f32,
    ) -> usize {
        let c = self.canvas;
        let lx = (x - c.x0() as f32).floor() as i32;
        let ly = (y - c.y0() as f32).floor() as i32;
        if lx < 0 || ly < 0 || lx >= c.width as i32 || ly >= c.height as i32 {
            return 0;
        }
        let clip = if self.has_selection {
            self.selection
                .as_ref()
                .map(|s| s.read_rect(c.x0(), c.y0(), c.width, c.height))
        } else {
            None
        };
        let Some(idx) = self.layers.iter().position(|l| l.id == layer_id) else {
            return 0;
        };
        let LayerContent::Raster(tiles) = &mut self.layers[idx].content else {
            return 0;
        };
        let mut buf = tiles.read_rect(c.x0(), c.y0(), c.width, c.height);
        let mask =
            scanline_contiguous_mask(&buf, c.width, c.height, lx, ly, tolerance, clip.as_deref());
        let premul = premul_rgba8(rgba);
        let mut filled = 0usize;
        for (i, &m) in mask.iter().enumerate() {
            if m != 0 {
                let o = i * 4;
                buf[o..o + 4].copy_from_slice(&premul);
                filled += 1;
            }
        }
        if filled > 0 {
            let mut rec = DirtyTileRecorder::new(layer_id, false);
            rec.touch_rect(tiles, c.x0(), c.y0(), c.width, c.height);
            tiles.write_rect(c.x0(), c.y0(), c.width, c.height, &buf);
            if let Some(entry) = rec.finish(tiles) {
                self.history.push(entry);
            }
            self.dirty = true;
        }
        filled
    }

    // ---- Vector & Text Layers -------------------------------------------

    pub fn add_text_layer(
        &mut self,
        props: TextProps,
        x: f64,
        y: f64,
        color: [u8; 4],
        _parent: Option<LayerId>,
    ) -> (LayerId, ObjectId) {
        let lid = self.alloc_layer_id();
        let oid = self.alloc_object_id();
        let mut obj = VectorObject::text(
            props,
            Affine::translate((x, y)),
            Brush::Solid(Color::from_rgba8(color[0], color[1], color[2], color[3])),
        );
        obj.id = oid;
        self.layers
            .push(LayerNode::new_vector(lid, format!("Text {}", lid.0), vec![obj]));
        self.dirty = true;
        (lid, oid)
    }

    pub fn add_text_object(
        &mut self,
        layer: LayerId,
        props: TextProps,
        x: f64,
        y: f64,
        color: [u8; 4],
    ) -> Option<ObjectId> {
        let oid = self.alloc_object_id();
        let node = self.layers.iter_mut().find(|l| l.id == layer)?;
        let LayerContent::Vector(objs) = &mut node.content else {
            return None;
        };
        let mut obj = VectorObject::text(
            props,
            Affine::translate((x, y)),
            Brush::Solid(Color::from_rgba8(color[0], color[1], color[2], color[3])),
        );
        obj.id = oid;
        objs.push(obj);
        self.dirty = true;
        Some(oid)
    }

    pub fn set_text_content(&mut self, layer: LayerId, obj: ObjectId, content: String) {
        if let Some(node) = self.layers.iter_mut().find(|l| l.id == layer) {
            if let LayerContent::Vector(objs) = &mut node.content {
                if let Some(o) = objs.iter_mut().find(|o| o.id == obj) {
                    if let ObjectSource::Text(props) = &mut o.source {
                        props.content = content;
                        self.dirty = true;
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_text_style(
        &mut self,
        layer: LayerId,
        obj: ObjectId,
        font_family: Option<String>,
        size: Option<f32>,
        line_height: Option<f32>,
        letter_spacing: Option<f32>,
        style: Option<TextStyle>,
        weight: Option<f32>,
        italic: Option<bool>,
        _underline: Option<bool>,
        _align: Option<u32>,
        color: Option<[u8; 4]>,
    ) {
        if let Some(node) = self.layers.iter_mut().find(|l| l.id == layer) {
            if let LayerContent::Vector(objs) = &mut node.content {
                if let Some(o) = objs.iter_mut().find(|o| o.id == obj) {
                    if let Some(c) = color {
                        o.fill = Some(Brush::Solid(Color::from_rgba8(c[0], c[1], c[2], c[3])));
                    }
                    if let ObjectSource::Text(props) = &mut o.source {
                        if let Some(f) = font_family {
                            props.font_family = f;
                        }
                        if let Some(s) = size {
                            props.size = s;
                        }
                        if let Some(lh) = line_height {
                            props.line_height = lh;
                        }
                        if let Some(ls) = letter_spacing {
                            props.letter_spacing = ls;
                        }
                        if let Some(st) = style {
                            props.style = st;
                        }
                        if let Some(w) = weight {
                            props.variations.insert("wght".into(), w);
                        }
                        if let Some(it) = italic {
                            props.style = if it {
                                TextStyle::Italic
                            } else {
                                TextStyle::Normal
                            };
                        }
                    }
                    self.dirty = true;
                }
            }
        }
    }

    pub fn text_objects(&self, layer: LayerId) -> Vec<TextObjectInfo> {
        let Some(node) = self.layers.iter().find(|l| l.id == layer) else {
            return Vec::new();
        };
        let LayerContent::Vector(objs) = &node.content else {
            return Vec::new();
        };
        objs.iter()
            .filter_map(|o| {
                let ObjectSource::Text(props) = &o.source else {
                    return None;
                };
                Some(TextObjectInfo {
                    object: o.id,
                    content: props.content.clone(),
                    size: props.size,
                    color: o.fill_rgba8(),
                })
            })
            .collect()
    }

    pub fn set_vector_objects(
        &mut self,
        layer: LayerId,
        mut objects: Vec<VectorObject>,
    ) -> Result<Vec<ObjectId>, String> {
        let mut ids = Vec::with_capacity(objects.len());
        for obj in &mut objects {
            if obj.id == ObjectId::UNASSIGNED {
                obj.id = self.alloc_object_id();
            }
            ids.push(obj.id);
        }
        let Some(node) = self.layers.iter_mut().find(|l| l.id == layer) else {
            return Err(format!("layer {layer:?} not found"));
        };
        node.content = LayerContent::Vector(objects);
        self.dirty = true;
        Ok(ids)
    }

    pub fn set_vector_object_transform(
        &mut self,
        layer: LayerId,
        obj: ObjectId,
        transform: Transform,
    ) {
        if let Some(node) = self.layers.iter_mut().find(|l| l.id == layer) {
            if let LayerContent::Vector(objs) = &mut node.content {
                if let Some(o) = objs.iter_mut().find(|o| o.id == obj) {
                    o.transform = transform.to_kurbo();
                    self.dirty = true;
                }
            }
        }
    }

    pub fn vector_object_info(
        &self,
        layer: LayerId,
        obj: ObjectId,
    ) -> Option<(f32, f32, f32, f32, [f32; 6])> {
        let node = self.layers.iter().find(|l| l.id == layer)?;
        let LayerContent::Vector(objs) = &node.content else {
            return None;
        };
        let o = objs.iter().find(|o| o.id == obj)?;
        let (x, y, w, h) = o.local_bounds();
        let affine = Transform::from_kurbo(o.transform).affine();
        Some((x, y, w, h, affine))
    }

    pub fn hit_test_vector_object(&self, layer: LayerId, x: f64, y: f64) -> Option<ObjectId> {
        let node = self.layers.iter().find(|l| l.id == layer)?;
        let LayerContent::Vector(objs) = &node.content else {
            return None;
        };
        objs.iter()
            .rev()
            .find(|o| o.hit_test(x, y))
            .map(|o| o.id)
    }

    // ---- Brushes & Strokes ----------------------------------------------

    pub fn brush_load(&mut self, name: &str) -> Result<(), String> {
        self.brush.load(name);
        Ok(())
    }

    pub fn brush_graph_set_input(
        &mut self,
        _node: &str,
        key: &str,
        value: InputValue,
    ) -> Result<(), String> {
        if let InputValue::Scalar(v) = value {
            match key {
                "size" => self.brush.size = v.clamp(0.005, 4.0),
                "stabilize" => self.brush.stabilize = v.clamp(0.0, 0.98),
                "flow" => self.brush.flow_override = Some(v.clamp(0.01, 1.0)),
                "softness" => self.brush.preset.softness = v.clamp(0.0, 1.0),
                "spacing" => self.brush.preset.spacing = v.clamp(0.04, 2.0),
                "scatter" => self.brush.preset.scatter = v.clamp(0.0, 2.0),
                _ => {}
            }
        }
        Ok(())
    }

    pub fn set_brush_blend_mode(&mut self, mode: u32) {
        self.brush.erase_override = mode != 0;
    }

    pub fn set_foreground_color(&mut self, color: [f32; 4]) {
        self.brush.color = color;
    }

    pub fn set_symmetry(&mut self, symmetry: SymmetryMode) {
        self.brush.symmetry = symmetry;
    }

    pub fn begin_stroke(&mut self, layer: LayerId) -> Result<(), String> {
        self.commit_floating();
        if self.masks.contains_key(&layer) {
            self.active_stroke = Some(ActiveStroke {
                layer_id: layer,
                is_mask: true,
                session: StrokeSession::default(),
                recorder: DirtyTileRecorder::new(layer, true),
            });
            return Ok(());
        }
        let Some(node) = self.layers.iter().find(|l| l.id == layer) else {
            return Err(format!("layer {layer:?} not found"));
        };
        if !matches!(node.content, LayerContent::Raster(_)) {
            return Err("cannot paint stroke onto non-raster layer".into());
        }
        self.active_stroke = Some(ActiveStroke {
            layer_id: layer,
            is_mask: false,
            session: StrokeSession::default(),
            recorder: DirtyTileRecorder::new(layer, false),
        });
        Ok(())
    }

    pub fn stroke_to(&mut self, op: StrokeOp) {
        let Some(mut active) = self.active_stroke.take() else {
            return;
        };
        let StrokeOp::BrushStroke {
            x,
            y,
            pressure,
            x_tilt,
            y_tilt,
            rotation,
            tangential_pressure: _,
            time_ms,
        } = op;
        let sel = if self.has_selection {
            self.selection.as_ref()
        } else {
            None
        };

        if active.is_mask {
            if let Some(mask) = self.masks.get_mut(&active.layer_id) {
                active.session.stroke_to(
                    &mut mask.tiles,
                    sel,
                    Some(&mut active.recorder),
                    &self.brush,
                    x,
                    y,
                    pressure,
                    x_tilt,
                    y_tilt,
                    rotation,
                    time_ms,
                );
                self.dirty = true;
            }
        } else if let Some(node) = self.layers.iter_mut().find(|l| l.id == active.layer_id) {
            if let LayerContent::Raster(tiles) = &mut node.content {
                active.session.stroke_to(
                    tiles,
                    sel,
                    Some(&mut active.recorder),
                    &self.brush,
                    x,
                    y,
                    pressure,
                    x_tilt,
                    y_tilt,
                    rotation,
                    time_ms,
                );
                self.dirty = true;
            }
        }
        self.active_stroke = Some(active);
    }

    pub fn end_stroke(&mut self) {
        let Some(active) = self.active_stroke.take() else {
            return;
        };
        let entry = if active.is_mask {
            self.masks
                .get(&active.layer_id)
                .and_then(|m| active.recorder.finish(&m.tiles))
        } else {
            self.layers
                .iter()
                .find(|l| l.id == active.layer_id)
                .and_then(|l| match &l.content {
                    LayerContent::Raster(tiles) => active.recorder.finish(tiles),
                    _ => None,
                })
        };
        if let Some(diff) = entry {
            self.history.push(diff);
        }
        self.dirty = true;
    }

    pub fn brush_dab_thumbnail(&mut self, name: &str) -> Vec<u8> {
        if let Some(cached) = self.dab_thumb_cache.get(name) {
            return cached.clone();
        }
        let preset = BrushPreset::by_name(name);
        let png = render_dab_preview_png(&preset, [0.92, 0.89, 0.84, 1.0]);
        self.dab_thumb_cache.insert(name.to_string(), png.clone());
        png
    }

    pub fn brush_thumbnail(&mut self, name: &str) -> Vec<u8> {
        if let Some(cached) = self.stroke_thumb_cache.get(name) {
            return cached.clone();
        }
        let preset = BrushPreset::by_name(name);
        let png = render_stroke_preview_png(&preset, [0.92, 0.89, 0.84, 1.0]);
        self.stroke_thumb_cache
            .insert(name.to_string(), png.clone());
        png
    }

    pub fn brush_active_dab_preview(&mut self) -> Vec<u8> {
        render_dab_preview_png(&self.brush.preset, self.brush.color)
    }

    pub fn brush_stroke_preview(&mut self) -> Vec<u8> {
        render_stroke_preview_png(&self.brush.preset, self.brush.color)
    }

    // ---- Floating Transforms --------------------------------------------

    pub fn begin_transform(&mut self, layer: LayerId) -> Result<(), String> {
        self.commit_floating();
        let Some(idx) = self.layers.iter().position(|l| l.id == layer) else {
            return Err(format!("layer {layer:?} not found"));
        };
        let LayerContent::Raster(tiles) = &mut self.layers[idx].content else {
            return Err("transform only supported on raster layers".into());
        };
        let Some(bounds) = tiles.content_bounds() else {
            return Err("layer is empty".into());
        };
        let orig_premul = tiles.read_rect(bounds.x0(), bounds.y0(), bounds.width, bounds.height);
        tiles.clear();
        self.floating = Some(FloatingTransform {
            layer_id: layer,
            orig_bounds: bounds,
            orig_premul,
            transform: Transform::identity(),
        });
        self.dirty = true;
        Ok(())
    }

    pub fn has_floating(&self) -> bool {
        self.floating.is_some()
    }

    pub fn update_floating_matrix(&mut self, transform: Transform) {
        if let Some(flt) = &mut self.floating {
            flt.transform = transform;
            self.dirty = true;
        }
    }

    pub fn commit_floating(&mut self) {
        let Some(flt) = self.floating.take() else {
            return;
        };
        let Some(idx) = self.layers.iter().position(|l| l.id == flt.layer_id) else {
            return;
        };
        let LayerContent::Raster(tiles) = &mut self.layers[idx].content else {
            return;
        };
        let dst_bounds = transformed_rect(flt.orig_bounds, flt.transform);
        if dst_bounds.is_empty() {
            return;
        }
        let mut rec = DirtyTileRecorder::new(flt.layer_id, false);
        rec.touch_rect(
            tiles,
            flt.orig_bounds.x0(),
            flt.orig_bounds.y0(),
            flt.orig_bounds.width,
            flt.orig_bounds.height,
        );
        rec.touch_rect(
            tiles,
            dst_bounds.x0(),
            dst_bounds.y0(),
            dst_bounds.width,
            dst_bounds.height,
        );
        let resampled = resample_premul(&flt.orig_premul, flt.orig_bounds, flt.transform, dst_bounds);
        tiles.write_rect(
            dst_bounds.x0(),
            dst_bounds.y0(),
            dst_bounds.width,
            dst_bounds.height,
            &resampled,
        );
        if let Some(entry) = rec.finish(tiles) {
            self.history.push(entry);
        }
        self.dirty = true;
    }

    pub fn cancel_floating(&mut self) {
        let Some(flt) = self.floating.take() else {
            return;
        };
        if let Some(node) = self.layers.iter_mut().find(|l| l.id == flt.layer_id) {
            if let LayerContent::Raster(tiles) = &mut node.content {
                tiles.write_rect(
                    flt.orig_bounds.x0(),
                    flt.orig_bounds.y0(),
                    flt.orig_bounds.width,
                    flt.orig_bounds.height,
                    &flt.orig_premul,
                );
            }
        }
        self.dirty = true;
    }

    // ---- Undo / Redo ----------------------------------------------------

    pub fn undo(&mut self) -> bool {
        let Some(entry) = self.history.pop_undo() else {
            return false;
        };
        self.apply_tile_snapshot(entry.layer_id, entry.is_mask, &entry.before);
        self.dirty = true;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(entry) = self.history.pop_redo() else {
            return false;
        };
        self.apply_tile_snapshot(entry.layer_id, entry.is_mask, &entry.after);
        self.dirty = true;
        true
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
    }

    fn apply_tile_snapshot(
        &mut self,
        layer_id: LayerId,
        is_mask: bool,
        snap: &HashMap<(i32, i32), Option<Vec<u8>>>,
    ) {
        if is_mask {
            if let Some(mask) = self.masks.get_mut(&layer_id) {
                for (&(tx, ty), data) in snap {
                    mask.tiles.set_tile(tx, ty, data.clone());
                }
            }
        } else if let Some(node) = self.layers.iter_mut().find(|l| l.id == layer_id) {
            if let LayerContent::Raster(tiles) = &mut node.content {
                for (&(tx, ty), data) in snap {
                    tiles.set_tile(tx, ty, data.clone());
                }
            }
        }
    }

    // ---- Filters & Veils (GPU Shokado/Bento + CPU fallback) -------------

    pub fn apply_filter(&mut self, layer_id: LayerId, filter: FilterKind) -> Result<(), String> {
        let c = self.canvas;
        let Some(idx) = self.layers.iter().position(|l| l.id == layer_id) else {
            return Err(format!("layer {layer_id:?} not found"));
        };
        let LayerContent::Raster(tiles) = &self.layers[idx].content else {
            return Err("filters apply to raster layers".into());
        };
        let src = tiles.read_rect(c.x0(), c.y0(), c.width, c.height);

        let out = if let (Some((dev, q, pipes)), Some((kind, params, lut))) =
            (self.gpu.device_queue_compute(), filter.gpu_spec())
        {
            pipes
                .dispatch_filter(dev, q, &src, c.width, c.height, kind, params, lut.as_ref())
                .unwrap_or_else(|_| apply_filter_cpu(&src, c.width, c.height, &filter))
        } else {
            apply_filter_cpu(&src, c.width, c.height, &filter)
        };

        let LayerContent::Raster(tiles) = &mut self.layers[idx].content else {
            unreachable!();
        };
        let mut rec = DirtyTileRecorder::new(layer_id, false);
        rec.touch_rect(tiles, c.x0(), c.y0(), c.width, c.height);
        tiles.write_rect(c.x0(), c.y0(), c.width, c.height, &out);
        if let Some(entry) = rec.finish(tiles) {
            self.history.push(entry);
        }
        self.dirty = true;
        Ok(())
    }

    pub fn apply_veil(
        &mut self,
        layer_id: LayerId,
        veil: VeilKind,
        time_secs: f32,
    ) -> Result<(), String> {
        let c = self.canvas;
        let Some(idx) = self.layers.iter().position(|l| l.id == layer_id) else {
            return Err(format!("layer {layer_id:?} not found"));
        };
        let LayerContent::Raster(tiles) = &self.layers[idx].content else {
            return Err("veils apply to raster layers".into());
        };
        let src = tiles.read_rect(c.x0(), c.y0(), c.width, c.height);

        let out = if let Some((dev, q, pipes)) = self.gpu.device_queue_compute() {
            let (kind, amount, speed) = veil.gpu_spec();
            pipes
                .dispatch_veil(dev, q, &src, c.width, c.height, kind, time_secs, amount, speed)
                .unwrap_or_else(|_| apply_veil_cpu(&src, c.width, c.height, veil, time_secs))
        } else {
            apply_veil_cpu(&src, c.width, c.height, veil, time_secs)
        };

        let LayerContent::Raster(tiles) = &mut self.layers[idx].content else {
            unreachable!();
        };
        let mut rec = DirtyTileRecorder::new(layer_id, false);
        rec.touch_rect(tiles, c.x0(), c.y0(), c.width, c.height);
        tiles.write_rect(c.x0(), c.y0(), c.width, c.height, &out);
        if let Some(entry) = rec.finish(tiles) {
            self.history.push(entry);
        }
        self.dirty = true;
        Ok(())
    }

    // ---- Overlays, Export, Archive & Render -----------------------------

    pub fn set_overlay_primitives(&mut self, prims: Vec<OverlayPrimitive>) {
        self.overlays = prims;
        self.dirty = true;
    }

    pub fn set_isolated_node(&mut self, node: Option<LayerId>) {
        self.isolated_node = node;
    }

    pub fn start_export(&mut self) {
        self.pending_export = Some(self.isolated_node);
    }

    pub fn poll_export_result(&mut self) -> Option<ExportImage> {
        self.ready_export.take()
    }

    /// Composite the document and present to the GPU surface if attached.
    /// Returns `true` if a pending export was completed or more work remains.
    pub fn render(&mut self, _time_secs: f32) -> bool {
        let mut produced_export = false;
        if let Some(iso) = self.pending_export.take() {
            let premul = self.composite_canvas(iso, iso.is_none());
            let straight = straight_from_premul(&premul);
            self.ready_export = Some(ExportImage {
                width: self.canvas.width,
                height: self.canvas.height,
                rgba: straight,
            });
            produced_export = true;
        }

        if self.gpu.has_surface() {
            if self.dirty || self.cached_composite.len() != (self.canvas.width * self.canvas.height * 4) as usize {
                self.cached_composite = self.composite_canvas(self.isolated_node, true);
                self.dirty = false;
            }
            self.gpu.present_canvas(
                self.canvas.width,
                self.canvas.height,
                &self.cached_composite,
                self.view.pan_x,
                self.view.pan_y,
                self.view.zoom,
                self.view.rotation,
                self.view.flip_x,
                self.viewport_bg,
            );
        }

        produced_export
    }

    /// Composite the visible layer stack over `self.canvas` into premultiplied RGBA8.
    pub fn composite_canvas(&self, isolated: Option<LayerId>, include_overlays: bool) -> Vec<u8> {
        let c = self.canvas;
        let len = (c.width as usize) * (c.height as usize) * 4;
        let mut dst = vec![0u8; len];
        if c.is_empty() {
            return dst;
        }

        if let Some(iso_id) = isolated {
            if let Some(mask) = self.masks.get(&iso_id) {
                let m = mask.tiles.read_rect(c.x0(), c.y0(), c.width, c.height);
                for (i, &v) in m.iter().enumerate() {
                    let o = i * 4;
                    dst[o] = v;
                    dst[o + 1] = v;
                    dst[o + 2] = v;
                    dst[o + 3] = 255;
                }
                return dst;
            }
            if let Some(layer) = self.layers.iter().find(|l| l.id == iso_id) {
                self.composite_single_layer(layer, c, &mut dst);
            }
            return dst;
        }

        for layer in &self.layers {
            if !layer.visible || layer.opacity <= 0.0 {
                continue;
            }
            self.composite_single_layer(layer, c, &mut dst);
        }

        if include_overlays && !self.overlays.is_empty() {
            draw_overlays_rgba(&self.overlays, c, &mut dst);
        }
        dst
    }

    fn composite_single_layer(&self, layer: &LayerNode, c: CanvasRect, dst: &mut [u8]) {
        let mask_buf = layer
            .mask_id
            .and_then(|mid| self.masks.get(&mid))
            .filter(|m| m.visible)
            .map(|m| m.tiles.read_rect(c.x0(), c.y0(), c.width, c.height));

        let mut src = match &layer.content {
            LayerContent::Raster(tiles) => {
                if tiles.is_empty() && !self.floating.as_ref().is_some_and(|f| f.layer_id == layer.id) {
                    return;
                }
                tiles.read_rect(c.x0(), c.y0(), c.width, c.height)
            }
            LayerContent::Vector(objs) => {
                if objs.is_empty() {
                    return;
                }
                let mut vbuf = vec![0u8; (c.width as usize) * (c.height as usize) * 4];
                rasterize_vector_objects(objs, c, &mut vbuf);
                vbuf
            }
            LayerContent::Group => return,
        };

        if let Some(flt) = &self.floating {
            if flt.layer_id == layer.id {
                let flt_buf = resample_premul(&flt.orig_premul, flt.orig_bounds, flt.transform, c);
                composite_slice(&mut src, &flt_buf, None, 1.0, BlendMode::Normal);
            }
        }

        // Fast path: use CPU compositor for Normal/Exclusion or when GPU is absent;
        // for GPU-backed non-trivial blends we can dispatch through `compose.bento::compose_tile`.
        if layer.blend_mode != BlendMode::Normal {
            if let (Some((dev, q, pipes)), Some(mode_id)) = (
                self.gpu.device_queue_compute(),
                layer.blend_mode.shader_mode_id(),
            ) {
                if let Ok(blended) = pipes.dispatch_compose(
                    dev,
                    q,
                    dst,
                    &src,
                    mask_buf.as_deref(),
                    mode_id,
                    layer.opacity,
                ) {
                    dst.copy_from_slice(&blended);
                    return;
                }
            }
        }

        composite_slice(dst, &src, mask_buf.as_deref(), layer.opacity, layer.blend_mode);
    }

    /// Export the flattened canvas directly as PNG bytes.
    pub fn export_png(&mut self) -> Result<Vec<u8>, String> {
        let premul = self.composite_canvas(None, false);
        let straight = straight_from_premul(&premul);
        encode_png(self.canvas.width, self.canvas.height, &straight)
    }

    /// Export all raster layers + masks + composite preview into a portable ZIP/JSON archive.
    pub fn export_archive(&self) -> Result<Vec<u8>, String> {
        let c = self.canvas;
        let mut packed = Vec::new();
        for layer in &self.layers {
            let premul = match &layer.content {
                LayerContent::Raster(tiles) => tiles.read_rect(c.x0(), c.y0(), c.width, c.height),
                LayerContent::Vector(objs) => {
                    let mut v = vec![0u8; (c.width as usize) * (c.height as usize) * 4];
                    rasterize_vector_objects(objs, c, &mut v);
                    v
                }
                LayerContent::Group => continue,
            };
            let mask_opt = layer
                .mask_id
                .and_then(|mid| self.masks.get(&mid))
                .map(|m| m.tiles.read_rect(c.x0(), c.y0(), c.width, c.height));
            packed.push((
                layer.id.0,
                layer.name.clone(),
                layer.visible,
                layer.opacity,
                layer.blend_mode,
                premul,
                mask_opt,
            ));
        }
        let comp = straight_from_premul(&self.composite_canvas(None, false));
        pack_archive(c, &packed, &comp)
    }

    /// Import a ZIP/JSON archive, replacing current layers and canvas bounds.
    pub fn import_archive(&mut self, zip_bytes: &[u8]) -> Result<Vec<LayerId>, String> {
        let decoded = unpack_archive(zip_bytes)?;
        self.layers.clear();
        self.masks.clear();
        self.bg_fills.clear();
        self.floating = None;
        self.active_stroke = None;
        self.clear_selection();
        self.clear_history();
        self.canvas = decoded.canvas;

        let mut ids = Vec::with_capacity(decoded.layers.len());
        for dl in decoded.layers {
            let id = self.add_raster_layer(None);
            self.set_layer_name(id, &dl.name);
            self.set_layer_visible(id, dl.visible);
            self.set_layer_opacity(id, dl.opacity);
            self.set_layer_blend_mode(id, dl.blend_mode);
            if let Some(node) = self.layers.iter_mut().find(|l| l.id == id) {
                if let LayerContent::Raster(tiles) = &mut node.content {
                    tiles.write_rect(
                        dl.bounds.x0(),
                        dl.bounds.y0(),
                        dl.bounds.width,
                        dl.bounds.height,
                        &dl.premul_rgba,
                    );
                }
            }
            if let Some((mbounds, mbytes)) = dl.mask {
                let mid = self.alloc_layer_id();
                let mut mtiles = TileStore::new_mask(0);
                mtiles.write_rect(mbounds.x0(), mbounds.y0(), mbounds.width, mbounds.height, &mbytes);
                self.masks.insert(
                    mid,
                    MaskData {
                        id: mid,
                        host: id,
                        name: "Mask".into(),
                        visible: true,
                        tiles: mtiles,
                    },
                );
                if let Some(node) = self.layers.iter_mut().find(|l| l.id == id) {
                    node.mask_id = Some(mid);
                }
            }
            ids.push(id);
        }
        self.dirty = true;
        Ok(ids)
    }
}

fn transformed_rect(src: CanvasRect, tf: Transform) -> CanvasRect {
    if src.is_empty() {
        return src;
    }
    let corners = [
        tf.apply(src.x0() as f32, src.y0() as f32),
        tf.apply(src.x1() as f32, src.y0() as f32),
        tf.apply(src.x0() as f32, src.y1() as f32),
        tf.apply(src.x1() as f32, src.y1() as f32),
    ];
    let min_x = corners.iter().map(|c| c.0).fold(f32::INFINITY, f32::min);
    let min_y = corners.iter().map(|c| c.1).fold(f32::INFINITY, f32::min);
    let max_x = corners.iter().map(|c| c.0).fold(f32::NEG_INFINITY, f32::max);
    let max_y = corners.iter().map(|c| c.1).fold(f32::NEG_INFINITY, f32::max);
    CanvasRect::from_xywh(
        min_x.floor() as i32,
        min_y.floor() as i32,
        (max_x - min_x).ceil().max(1.0) as u32,
        (max_y - min_y).ceil().max(1.0) as u32,
    )
}

fn resample_premul(
    src: &[u8],
    src_bounds: CanvasRect,
    tf: Transform,
    dst_bounds: CanvasRect,
) -> Vec<u8> {
    let dw = dst_bounds.width as usize;
    let dh = dst_bounds.height as usize;
    let mut out = vec![0u8; dw * dh * 4];
    let Some(inv) = tf.invert() else {
        return out;
    };
    let sw = src_bounds.width as i32;
    let sh = src_bounds.height as i32;
    if sw <= 0 || sh <= 0 {
        return out;
    }

    let sample = |ix: i32, iy: i32| -> [f32; 4] {
        if ix < 0 || iy < 0 || ix >= sw || iy >= sh {
            return [0.0; 4];
        }
        let o = (iy as usize * sw as usize + ix as usize) * 4;
        unpack_rgba8([src[o], src[o + 1], src[o + 2], src[o + 3]])
    };

    for dy in 0..dh {
        let wy = dst_bounds.y0() as f32 + dy as f32 + 0.5;
        for dx in 0..dw {
            let wx = dst_bounds.x0() as f32 + dx as f32 + 0.5;
            let (sx, sy) = inv.apply(wx, wy);
            let lx = sx - src_bounds.x0() as f32 - 0.5;
            let ly = sy - src_bounds.y0() as f32 - 0.5;
            if lx < -1.0 || ly < -1.0 || lx > sw as f32 || ly > sh as f32 {
                continue;
            }
            let x0 = lx.floor() as i32;
            let y0 = ly.floor() as i32;
            let fx = (lx - x0 as f32).clamp(0.0, 1.0);
            let fy = (ly - y0 as f32).clamp(0.0, 1.0);
            let c00 = sample(x0, y0);
            let c10 = sample(x0 + 1, y0);
            let c01 = sample(x0, y0 + 1);
            let c11 = sample(x0 + 1, y0 + 1);
            let mut res = [0.0f32; 4];
            for ch in 0..4 {
                let top = c00[ch] + (c10[ch] - c00[ch]) * fx;
                let bot = c01[ch] + (c11[ch] - c01[ch]) * fx;
                res[ch] = top + (bot - top) * fy;
            }
            let o = (dy * dw + dx) * 4;
            out[o] = (res[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            out[o + 1] = (res[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            out[o + 2] = (res[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            out[o + 3] = (res[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
    out
}
