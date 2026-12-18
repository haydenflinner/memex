//! Layer/object identifiers, vector objects, text properties, `ab_glyph` text rendering
//! (using our OFL Atkinson Hyperlegible Mono variable fonts), `tiny-skia` vector path/image
//! rasterization, and geometric hit-testing.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape};
use peniko::{Brush, Color};
use serde::{Deserialize, Serialize};
use tiny_skia::{
    FillRule, FilterQuality, LineCap, LineJoin, Paint, PathBuilder, Pattern, PixmapMut, PixmapRef,
    SpreadMode, Stroke, StrokeDash, Transform as SkTransform,
};

use crate::coord::CanvasRect;
use crate::transform::Transform;

static FONT_REGULAR_BYTES: &[u8] =
    include_bytes!("../../web/public/fonts/ahm/AtkinsonHyperlegibleMono-VF.ttf");
static FONT_ITALIC_BYTES: &[u8] =
    include_bytes!("../../web/public/fonts/ahm/AtkinsonHyperlegibleMono-Italic-VF.ttf");

fn font_regular() -> &'static FontRef<'static> {
    static FONT: OnceLock<FontRef<'static>> = OnceLock::new();
    FONT.get_or_init(|| FontRef::try_from_slice(FONT_REGULAR_BYTES).expect("embedded OFL font"))
}

fn font_italic() -> &'static FontRef<'static> {
    static FONT: OnceLock<FontRef<'static>> = OnceLock::new();
    FONT.get_or_init(|| FontRef::try_from_slice(FONT_ITALIC_BYTES).expect("embedded italic font"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub struct LayerId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub struct ObjectId(pub u64);

impl ObjectId {
    pub const UNASSIGNED: ObjectId = ObjectId(0);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TextStyle {
    #[default]
    Normal,
    Italic,
    Oblique,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextProps {
    pub content: String,
    pub font_family: String,
    pub size: f32,
    pub line_height: f32,
    pub letter_spacing: f32,
    pub style: TextStyle,
    pub variations: BTreeMap<String, f32>,
}

impl TextProps {
    pub fn new(content: String) -> Self {
        Self {
            content,
            font_family: "Atkinson Hyperlegible Mono".into(),
            size: 16.0,
            line_height: 1.25,
            letter_spacing: 0.0,
            style: TextStyle::Normal,
            variations: BTreeMap::new(),
        }
    }
}

/// Summary of a text object returned by `PaintEngine::text_objects`.
#[derive(Debug, Clone)]
pub struct TextObjectInfo {
    pub object: ObjectId,
    pub content: String,
    pub size: f32,
    pub color: [u8; 4],
}

#[derive(Debug, Clone)]
pub enum ObjectSource {
    Path(BezPath),
    Text(TextProps),
}

#[derive(Debug, Clone)]
pub struct VectorObject {
    pub id: ObjectId,
    pub transform: Affine,
    pub fill: Option<Brush>,
    pub stroke: Option<(kurbo::Stroke, Brush)>,
    pub guide: bool,
    pub source: ObjectSource,
}

impl VectorObject {
    pub fn text(props: TextProps, transform: Affine, fill: Brush) -> Self {
        Self {
            id: ObjectId::UNASSIGNED,
            transform,
            fill: Some(fill),
            stroke: None,
            guide: false,
            source: ObjectSource::Text(props),
        }
    }

    pub fn fill_rgba8(&self) -> [u8; 4] {
        match &self.fill {
            Some(Brush::Solid(c)) => color_to_rgba8(*c),
            _ => [236, 228, 214, 255],
        }
    }

    /// Local (untransformed) bounding box `(x, y, w, h)` in object coordinates.
    pub fn local_bounds(&self) -> (f32, f32, f32, f32) {
        match &self.source {
            ObjectSource::Path(path) => {
                let bb = path.bounding_box();
                if bb.is_zero_area() && path.elements().is_empty() {
                    (0.0, 0.0, 0.0, 0.0)
                } else {
                    (
                        bb.x0 as f32,
                        bb.y0 as f32,
                        (bb.x1 - bb.x0).max(0.0) as f32,
                        (bb.y1 - bb.y0).max(0.0) as f32,
                    )
                }
            }
            ObjectSource::Text(props) => measure_text_bounds(props),
        }
    }

    /// World-space bounding box after applying `self.transform`.
    pub fn world_bounds(&self) -> Option<CanvasRect> {
        let (x, y, w, h) = self.local_bounds();
        if w <= 0.0 && h <= 0.0 {
            return None;
        }
        let corners = [
            self.transform * Point::new(x as f64, y as f64),
            self.transform * Point::new((x + w) as f64, y as f64),
            self.transform * Point::new(x as f64, (y + h) as f64),
            self.transform * Point::new((x + w) as f64, (y + h) as f64),
        ];
        let min_x = corners.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
        let min_y = corners.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
        let max_x = corners.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
        let max_y = corners.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
        Some(CanvasRect::from_xywh(
            min_x.floor() as i32,
            min_y.floor() as i32,
            (max_x - min_x).ceil().max(1.0) as u32,
            (max_y - min_y).ceil().max(1.0) as u32,
        ))
    }

    /// Geometric hit-test in plane coordinates.
    pub fn hit_test(&self, world_x: f64, world_y: f64) -> bool {
        let inv = self.transform.inverse();
        let lp = inv * Point::new(world_x, world_y);
        match &self.source {
            ObjectSource::Text(props) => {
                if props.content.is_empty() {
                    return false;
                }
                let (x, y, w, h) = measure_text_bounds(props);
                lp.x >= x as f64 - 2.0
                    && lp.x <= (x + w) as f64 + 2.0
                    && lp.y >= y as f64 - 2.0
                    && lp.y <= (y + h) as f64 + 2.0
            }
            ObjectSource::Path(path) => {
                if path.elements().is_empty() {
                    return false;
                }
                let stroke_pad = self
                    .stroke
                    .as_ref()
                    .map(|(s, _)| (s.width * 0.5).max(3.0))
                    .unwrap_or(0.0);
                let bb: Rect = path.bounding_box();
                if lp.x < bb.x0 - stroke_pad
                    || lp.x > bb.x1 + stroke_pad
                    || lp.y < bb.y0 - stroke_pad
                    || lp.y > bb.y1 + stroke_pad
                {
                    return false;
                }
                if self.fill.is_some() && path.winding(lp) != 0 {
                    return true;
                }
                if self.stroke.is_some() {
                    return point_near_path(path, lp, stroke_pad);
                }
                false
            }
        }
    }
}

fn point_near_path(path: &BezPath, pt: Point, tol: f64) -> bool {
    let tol2 = tol * tol;
    let mut cur = Point::ZERO;
    let mut start = Point::ZERO;
    let mut hit = false;
    kurbo::flatten(path.iter(), 0.25, |el| {
        if hit {
            return;
        }
        match el {
            PathEl::MoveTo(p) => {
                cur = p;
                start = p;
            }
            PathEl::LineTo(p) => {
                if dist_sq_segment(pt, cur, p) <= tol2 {
                    hit = true;
                }
                cur = p;
            }
            PathEl::ClosePath => {
                if dist_sq_segment(pt, cur, start) <= tol2 {
                    hit = true;
                }
                cur = start;
            }
            _ => {}
        }
    });
    hit
}

fn dist_sq_segment(p: Point, a: Point, b: Point) -> f64 {
    let vx = b.x - a.x;
    let vy = b.y - a.y;
    let l2 = vx * vx + vy * vy;
    if l2 <= 1e-12 {
        return (p.x - a.x).powi(2) + (p.y - a.y).powi(2);
    }
    let t = (((p.x - a.x) * vx + (p.y - a.y) * vy) / l2).clamp(0.0, 1.0);
    let px = a.x + t * vx;
    let py = a.y + t * vy;
    (p.x - px).powi(2) + (p.y - py).powi(2)
}

pub fn color_to_rgba8(c: Color) -> [u8; 4] {
    let rgba = c.to_rgba8();
    [rgba.r, rgba.g, rgba.b, rgba.a]
}

/// Measure text local bounds `(0.0, 0.0, width, height)` using `ab_glyph`.
pub fn measure_text_bounds(props: &TextProps) -> (f32, f32, f32, f32) {
    if props.content.is_empty() {
        return (0.0, 0.0, 0.0, props.size.max(1.0) * props.line_height.max(1.0));
    }
    let font = match props.style {
        TextStyle::Italic | TextStyle::Oblique => font_italic(),
        TextStyle::Normal => font_regular(),
    };
    let size = props.size.max(1.0);
    let scaled = font.as_scaled(PxScale::from(size));
    let line_step = size * props.line_height.max(0.8);
    let mut max_w = 0.0f32;
    let mut lines = 0usize;
    for line in props.content.split('\n') {
        lines += 1;
        let mut pen_x = 0.0f32;
        let mut prev = None;
        for ch in line.chars() {
            let gid = font.glyph_id(ch);
            if let Some(pg) = prev {
                pen_x += scaled.kern(pg, gid);
            }
            pen_x += scaled.h_advance(gid) + props.letter_spacing;
            prev = Some(gid);
        }
        max_w = max_w.max(pen_x);
    }
    let h = (lines.max(1) as f32) * line_step;
    (0.0, 0.0, max_w, h)
}

/// Rasterize a slice of `VectorObject`s into a premultiplied RGBA8 target buffer covering `canvas`.
pub fn rasterize_vector_objects(
    objects: &[VectorObject],
    canvas: CanvasRect,
    dst_premul: &mut [u8],
) {
    if canvas.is_empty() || objects.is_empty() {
        return;
    }
    let w = canvas.width;
    let h = canvas.height;
    let ox = canvas.x0() as f32;
    let oy = canvas.y0() as f32;

    for obj in objects {
        match &obj.source {
            ObjectSource::Text(props) => {
                rasterize_text_object(props, obj.transform, obj.fill_rgba8(), canvas, dst_premul);
            }
            ObjectSource::Path(bez) => {
                rasterize_path_object(obj, bez, ox, oy, w, h, dst_premul);
            }
        }
    }
}

fn rasterize_text_object(
    props: &TextProps,
    transform: Affine,
    rgba: [u8; 4],
    canvas: CanvasRect,
    dst_premul: &mut [u8],
) {
    if props.content.is_empty() || rgba[3] == 0 {
        return;
    }
    let font = match props.style {
        TextStyle::Italic | TextStyle::Oblique => font_italic(),
        TextStyle::Normal => font_regular(),
    };
    let tf = Transform::from_kurbo(transform).affine();
    let scale_x = (tf[0] * tf[0] + tf[3] * tf[3]).sqrt().max(0.01);
    let px_size = (props.size.max(1.0) * scale_x).clamp(1.0, 512.0);
    let scaled = font.as_scaled(PxScale::from(px_size));
    let ascent = scaled.ascent();
    let line_step = px_size * props.line_height.max(0.8);

    let origin_x = tf[2] - canvas.x0() as f32;
    let origin_y = tf[5] - canvas.y0() as f32;
    let cw = canvas.width as i32;
    let ch = canvas.height as i32;

    let sr = rgba[0] as f32 / 255.0;
    let sg = rgba[1] as f32 / 255.0;
    let sb = rgba[2] as f32 / 255.0;
    let sa_base = rgba[3] as f32 / 255.0;

    for (line_idx, line) in props.content.split('\n').enumerate() {
        let baseline_y = origin_y + ascent + line_idx as f32 * line_step;
        if baseline_y - ascent > ch as f32 + 4.0 || baseline_y + line_step < -4.0 {
            continue;
        }
        let mut pen_x = origin_x;
        let mut prev = None;
        for ch_val in line.chars() {
            let gid = font.glyph_id(ch_val);
            if let Some(pg) = prev {
                pen_x += scaled.kern(pg, gid);
            }
            let glyph = gid.with_scale_and_position(PxScale::from(px_size), ab_glyph::point(pen_x, baseline_y));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bb = outlined.px_bounds();
                let gx0 = bb.min.x.floor() as i32;
                let gy0 = bb.min.y.floor() as i32;
                outlined.draw(|lx, ly, cov| {
                    let px = gx0 + lx as i32;
                    let py = gy0 + ly as i32;
                    if px < 0 || py < 0 || px >= cw || py >= ch {
                        return;
                    }
                    let a = (cov * sa_base).clamp(0.0, 1.0);
                    if a <= 1e-4 {
                        return;
                    }
                    let off = (py as usize * cw as usize + px as usize) * 4;
                    let keep = 1.0 - a;
                    let dr = dst_premul[off] as f32 / 255.0;
                    let dg = dst_premul[off + 1] as f32 / 255.0;
                    let db = dst_premul[off + 2] as f32 / 255.0;
                    let da = dst_premul[off + 3] as f32 / 255.0;
                    dst_premul[off] = ((sr * a + dr * keep).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    dst_premul[off + 1] =
                        ((sg * a + dg * keep).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    dst_premul[off + 2] =
                        ((sb * a + db * keep).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    dst_premul[off + 3] =
                        ((a + da * keep).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                });
            }
            pen_x += scaled.h_advance(gid) + props.letter_spacing * scale_x;
            prev = Some(gid);
        }
    }
}

fn bez_to_skia(bez: &BezPath) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for el in bez.elements() {
        match *el {
            PathEl::MoveTo(p) => pb.move_to(p.x as f32, p.y as f32),
            PathEl::LineTo(p) => pb.line_to(p.x as f32, p.y as f32),
            PathEl::QuadTo(p1, p2) => pb.quad_to(p1.x as f32, p1.y as f32, p2.x as f32, p2.y as f32),
            PathEl::CurveTo(p1, p2, p3) => pb.cubic_to(
                p1.x as f32,
                p1.y as f32,
                p2.x as f32,
                p2.y as f32,
                p3.x as f32,
                p3.y as f32,
            ),
            PathEl::ClosePath => pb.close(),
        }
    }
    pb.finish()
}

fn affine_to_skia(a: Affine, ox: f32, oy: f32) -> SkTransform {
    let c = a.as_coeffs();
    // tiny-skia Transform: sx, ky, kx, sy, tx, ty where
    // x' = sx*x + kx*y + tx, y' = ky*x + sy*y + ty
    SkTransform::from_row(
        c[0] as f32,
        c[1] as f32,
        c[2] as f32,
        c[3] as f32,
        c[4] as f32 - ox,
        c[5] as f32 - oy,
    )
}

fn rasterize_path_object(
    obj: &VectorObject,
    bez: &BezPath,
    ox: f32,
    oy: f32,
    w: u32,
    h: u32,
    dst_premul: &mut [u8],
) {
    let Some(path) = bez_to_skia(bez) else {
        return;
    };
    let Some(mut pixmap) = PixmapMut::from_bytes(dst_premul, w, h) else {
        return;
    };
    let ts = affine_to_skia(obj.transform, ox, oy);

    if let Some(fill) = &obj.fill {
        match fill {
            Brush::Solid(c) => {
                let rgba = color_to_rgba8(*c);
                let mut paint = Paint::default();
                paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
                paint.anti_alias = true;
                pixmap.fill_path(&path, &paint, FillRule::Winding, ts, None);
            }
            Brush::Image(img_brush) => {
                let img = &img_brush.image;
                let data = img.data.data();
                if img.width > 0 && img.height > 0 && data.len() >= (img.width * img.height * 4) as usize {
                    // Convert straight RGBA8 to premultiplied RGBA8 for tiny-skia PixmapRef
                    let mut premul = crate::io::premul_from_straight(
                        &data[..(img.width * img.height * 4) as usize],
                    );
                    if img_brush.sampler.alpha < 1.0 {
                        let a = img_brush.sampler.alpha.clamp(0.0, 1.0);
                        for px in premul.as_chunks_mut::<4>().0 {
                            px[0] = (px[0] as f32 * a + 0.5) as u8;
                            px[1] = (px[1] as f32 * a + 0.5) as u8;
                            px[2] = (px[2] as f32 * a + 0.5) as u8;
                            px[3] = (px[3] as f32 * a + 0.5) as u8;
                        }
                    }
                    if let Some(src_pm) = PixmapRef::from_bytes(&premul, img.width, img.height) {
                        let quality = match img_brush.sampler.quality {
                            peniko::ImageQuality::Low => FilterQuality::Nearest,
                            _ => FilterQuality::Bilinear,
                        };
                        let paint = Paint {
                            shader: Pattern::new(
                                src_pm,
                                SpreadMode::Pad,
                                quality,
                                1.0,
                                SkTransform::identity(),
                            ),
                            anti_alias: true,
                            ..Default::default()
                        };
                        pixmap.fill_path(&path, &paint, FillRule::Winding, ts, None);
                    }
                }
            }
            Brush::Gradient(_) => {
                let mut paint = Paint::default();
                paint.set_color_rgba8(200, 200, 200, 255);
                paint.anti_alias = true;
                pixmap.fill_path(&path, &paint, FillRule::Winding, ts, None);
            }
        }
    }

    if let Some((kstroke, brush)) = &obj.stroke {
        let rgba = match brush {
            Brush::Solid(c) => color_to_rgba8(*c),
            _ => [236, 228, 214, 255],
        };
        let mut paint = Paint::default();
        paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        paint.anti_alias = true;
        let mut st = Stroke {
            width: kstroke.width.max(0.1) as f32,
            line_cap: match kstroke.start_cap {
                kurbo::Cap::Butt => LineCap::Butt,
                kurbo::Cap::Round => LineCap::Round,
                kurbo::Cap::Square => LineCap::Square,
            },
            line_join: match kstroke.join {
                kurbo::Join::Bevel => LineJoin::Bevel,
                kurbo::Join::Miter => LineJoin::Miter,
                kurbo::Join::Round => LineJoin::Round,
            },
            miter_limit: kstroke.miter_limit as f32,
            dash: if !kstroke.dash_pattern.is_empty() {
                let vals: Vec<f32> = kstroke.dash_pattern.iter().map(|&d| d as f32).collect();
                StrokeDash::new(vals, kstroke.dash_offset as f32)
            } else {
                None
            },
        };
        if st.width < 0.5 {
            st.width = 0.5;
        }
        pixmap.stroke_path(&path, &paint, &st, ts, None);
    }
}
