//! Handwriting OCR for the code layer: page ink → raster → HunyuanOCR on a
//! worker thread, so the VLM cannot stall input or painting.
//!
//! Only an image crosses into the worker; only a string (or an error) comes
//! back. With `--no-default-features` (no `vlm`) the entry points degrade to
//! a status message, the way `voice` does without its feature.
//!
//! GPU sharing: paint-core (wgpu/Metal) and Hunyuan (Candle/Metal) cannot submit
//! overlapping command buffers without hitching. The lesson `hwr-app` keeps
//! in `gpu_gate.rs`. This host renders only on demand, so `busy` marks the
//! worker's hold on the GPU and the render path skips frames while it is
//! set; `generate_with_step` drops it between tokens so a queued frame can
//! still land.

#[cfg(feature = "vlm")]
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
#[cfg(feature = "vlm")]
use std::thread;
#[cfg(feature = "vlm")]
use std::time::Duration;

use image::RgbImage;
use winit::event_loop::EventLoopProxy;

/// Worker → host messages. `Done` carries the job id so a superseded result
/// can be dropped.
#[cfg_attr(not(feature = "vlm"), allow(dead_code))]
pub enum Msg {
    /// Progress worth mirroring in the status line ("loading …", "ready …").
    Status(String),
    /// A recognize call finished: `Ok` is the model's text, trimmed.
    Done {
        id: u64,
        result: Result<String, String>,
    },
}

#[cfg_attr(not(feature = "vlm"), allow(dead_code))]
struct Job {
    id: u64,
    image: RgbImage,
}

/// Main-thread handle to the OCR worker. Only the newest submit is kept,
/// older images are discarded before they burn GPU.
#[cfg_attr(not(feature = "vlm"), allow(dead_code))]
pub struct Ocr {
    req: Sender<Job>,
    res: Receiver<Msg>,
    busy: Arc<AtomicBool>,
    next_id: u64,
    inflight: Option<u64>,
}

impl Ocr {
    /// Spawn the worker. `proxy` doorbells the winit loop on each message
    /// (absent under GPUI, which polls `ui_frame`); `writing` pauses the
    /// worker while the user is mid-gesture.
    pub fn start(proxy: Option<EventLoopProxy<crate::Event>>, writing: Arc<AtomicBool>) -> Self {
        let (req, req_rx) = mpsc::channel::<Job>();
        let (res, res_rx) = mpsc::channel::<Msg>();
        let busy = Arc::new(AtomicBool::new(false));
        #[cfg(feature = "vlm")]
        {
            let busy = busy.clone();
            let writing = writing.clone();
            thread::Builder::new()
                .name("literate-ocr".into())
                .spawn(move || worker(req_rx, res, busy, writing, proxy))
                .expect("failed to spawn OCR worker");
        }
        #[cfg(not(feature = "vlm"))]
        {
            let _ = (req_rx, res, proxy, writing);
        }
        Self {
            req,
            res: res_rx,
            busy,
            next_id: 0,
            inflight: None,
        }
    }

    /// The worker holds the GPU. The render path should skip frames.
    pub fn on_gpu(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }

    /// A recognize call is queued or running.
    pub fn inflight(&self) -> bool {
        self.inflight.is_some()
    }

    /// Queue a raster. Returns Err immediately when built without `vlm`.
    pub fn submit(&mut self, image: RgbImage) -> Result<u64, String> {
        #[cfg(feature = "vlm")]
        {
            self.next_id = self.next_id.wrapping_add(1).max(1);
            let id = self.next_id;
            self.req
                .send(Job { id, image })
                .map_err(|_| "OCR worker died".to_string())?;
            self.inflight = Some(id);
            Ok(id)
        }
        #[cfg(not(feature = "vlm"))]
        {
            let _ = image;
            Err("rebuild with the default `vlm` feature for handwriting OCR".to_string())
        }
    }

    /// Drop a queued/running job; the late result is discarded.
    pub fn cancel(&mut self) {
        self.inflight = None;
    }

    /// One pending message. Stale `Done`s (cancelled/superseded) are eaten.
    pub fn poll(&mut self) -> Option<Msg> {
        let msg = self.res.try_recv().ok()?;
        if let Msg::Done { id, .. } = &msg {
            if self.inflight == Some(*id) {
                self.inflight = None;
            } else {
                return self.poll();
            }
        }
        Some(msg)
    }
}

/// Is this build able to run the VLM?
pub fn available() -> bool {
    cfg!(feature = "vlm")
}

/// Collect the code layer's strokes into an `Ink` plus per-eraser parts.
/// `keep` selects which non-erase strokes count (band/cluster filters);
/// erasers are kept when their bbox intersects the kept ink's.
#[cfg(feature = "vlm")]
fn collect_code_ink(
    page: &literate_page::Page,
    strokes: &[literate_page::Stroke],
    keep: impl Fn(usize, &literate_page::Stroke) -> bool,
) -> Option<hwr_ink::ink::Ink> {
    use hwr_ink::ink::Ink;
    use literate_page::Pen;

    let (ox, oy) = page.stroke_offset(Pen::Code.layer_id());
    let mut ink = Ink::new();
    let mut erasers: Vec<(Ink, f32)> = Vec::new();
    for (i, stroke) in strokes.iter().enumerate() {
        if stroke.layer != Pen::Code.layer_id() {
            continue;
        }
        let mut part = Ink::new();
        for p in &stroke.points {
            part.push((p.x + ox) as f32, (p.y + oy) as f32, p.time_ms as f32);
        }
        part.pen_up();
        if stroke.erase {
            erasers.push((part, erase_radius(stroke.size)));
        } else if keep(i, stroke) {
            ink.append(part, 0.0);
        }
    }
    if ink.is_empty() {
        return None;
    }
    // Clip erasers to the kept ink's bbox, a stray erase elsewhere on the
    // page can't cut this read's strokes.
    let (x0, y0, x1, y1) = (
        ink.x_range.min,
        ink.y_range.min,
        ink.x_range.max,
        ink.y_range.max,
    );
    for (eraser, radius) in erasers {
        let overlaps = eraser.x_range.min - radius <= x1
            && eraser.x_range.max + radius >= x0
            && eraser.y_range.min - radius <= y1
            && eraser.y_range.max + radius >= y0;
        if overlaps {
            ink.erase(&eraser, radius);
        }
    }
    Some(ink)
}

/// Rasterize the code layer's non-erase ink. Returns the image and a
/// page-space anchor (below the ink, left-aligned) for the result overlay.
#[cfg(feature = "vlm")]
pub fn code_ink_image(page: &literate_page::Page) -> Option<(RgbImage, f64, f64)> {
    let strokes = page.strokes().ok()?;
    let ink = collect_code_ink(page, &strokes, |_, _| true)?;
    let image = rasterize(&ink)?;
    Some((image, ink.x_range.min as f64, ink.y_range.max as f64 + 18.0))
}

#[cfg(not(feature = "vlm"))]
pub fn code_ink_image(_page: &literate_page::Page) -> Option<(RgbImage, f64, f64)> {
    None
}

/// Rasterize only the code ink inside a horizontal plane-space band. The
/// lined-paper per-line read. Erasers are clipped to the kept ink's bbox so
/// a stray erase elsewhere on the page can't cut this line's strokes.
/// Returns the image and an anchor at the band's ink.
#[cfg(feature = "vlm")]
pub fn code_ink_band(page: &literate_page::Page, y0: f64, y1: f64) -> Option<(RgbImage, f64, f64)> {
    use literate_page::Pen;
    let oy = page.stroke_offset(Pen::Code.layer_id()).1;
    let strokes = page.strokes().ok()?;
    let ink = collect_code_ink(page, &strokes, |_, stroke| {
        stroke.points.iter().any(|p| {
            let y = p.y + oy;
            y >= y0 && y < y1
        })
    })?;
    let image = rasterize(&ink)?;
    Some((image, ink.x_range.min as f64, ink.y_range.max as f64 + 18.0))
}

/// Rasterize only the code ink inside a plane-space rect. The Shift-drag
/// lasso card. A stroke counts when any of its points land in the rect;
/// erasers still clip to the kept ink's bbox.
#[cfg(feature = "vlm")]
pub fn code_ink_rect(
    page: &literate_page::Page,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) -> Option<(RgbImage, f64, f64)> {
    use literate_page::Pen;
    let (ox, oy) = page.stroke_offset(Pen::Code.layer_id());
    let strokes = page.strokes().ok()?;
    let ink = collect_code_ink(page, &strokes, |_, stroke| {
        stroke.points.iter().any(|p| {
            let (px, py) = (p.x + ox, p.y + oy);
            px >= x0 && px <= x1 && py >= y0 && py <= y1
        })
    })?;
    let image = rasterize(&ink)?;
    Some((image, ink.x_range.min as f64, ink.y_range.max as f64 + 18.0))
}

#[cfg(not(feature = "vlm"))]
pub fn code_ink_rect(
    _page: &literate_page::Page,
    _x0: f64,
    _y0: f64,
    _x1: f64,
    _y1: f64,
) -> Option<(RgbImage, f64, f64)> {
    None
}

/// A writing burst on the code layer: strokes separated from the previous one
/// by more than this gap start a new group.
#[cfg(feature = "vlm")]
const GROUP_GAP_MS: f64 = 2000.0;
/// … or when the stroke lands more than this far outside the running group's
/// vertical span (about two ruled lines of drift at the default pitch).
#[cfg(feature = "vlm")]
const GROUP_DRIFT: f64 = 144.0;

/// Rasterize the *latest* writing burst. The group of code strokes ending at
/// the last-drawn stroke, broken on time gaps and vertical jumps. This is the
/// unlined `Q` card: what you just wrote, not the whole layer.
#[cfg(feature = "vlm")]
pub fn code_ink_group(page: &literate_page::Page) -> Option<(RgbImage, f64, f64)> {
    use literate_page::Pen;

    let strokes = page.strokes().ok()?;
    let (_, oy) = page.stroke_offset(Pen::Code.layer_id());
    // Indices of non-erase code strokes, in document (≈ time) order.
    let code: Vec<usize> = strokes
        .iter()
        .enumerate()
        .filter(|(_, s)| s.layer == Pen::Code.layer_id() && !s.erase && !s.points.is_empty())
        .map(|(i, _)| i)
        .collect();
    if code.is_empty() {
        return None;
    }
    // Walk back from the last stroke, absorbing into the group until a time
    // gap or a vertical jump ends it.
    let mut first = code.len() - 1;
    let (mut gy0, mut gy1) = (f64::INFINITY, f64::NEG_INFINITY);
    while first > 0 {
        let s = &strokes[code[first]];
        let sy0 = s.points.iter().map(|p| p.y).fold(f64::INFINITY, f64::min) + oy;
        let sy1 = s
            .points
            .iter()
            .map(|p| p.y)
            .fold(f64::NEG_INFINITY, f64::max)
            + oy;
        let st = s.points.first().map(|p| p.time_ms).unwrap_or(0.0);
        gy0 = gy0.min(sy0);
        gy1 = gy1.max(sy1);
        let prev = &strokes[code[first - 1]];
        let prev_end = prev.points.last().map(|p| p.time_ms).unwrap_or(st);
        if st - prev_end > GROUP_GAP_MS || sy0 > gy1 + GROUP_DRIFT || sy1 < gy0 - GROUP_DRIFT {
            break;
        }
        first -= 1;
    }
    let group: std::collections::HashSet<usize> = code[first..].iter().copied().collect();
    let ink = collect_code_ink(page, &strokes, |i, _| group.contains(&i))?;
    let image = rasterize(&ink)?;
    Some((image, ink.x_range.min as f64, ink.y_range.max as f64 + 18.0))
}

#[cfg(not(feature = "vlm"))]
pub fn code_ink_band(
    _page: &literate_page::Page,
    _y0: f64,
    _y1: f64,
) -> Option<(RgbImage, f64, f64)> {
    None
}

#[cfg(not(feature = "vlm"))]
pub fn code_ink_group(_page: &literate_page::Page) -> Option<(RgbImage, f64, f64)> {
    None
}

/// Eraser half-width in raster pixels from a `Stroke.size` preset (0.12 → 6).
#[cfg(feature = "vlm")]
fn erase_radius(size: f32) -> f32 {
    (size * 50.0).max(4.0)
}

// ---------- ink → image ----------
//
// Ported from `hwr-app/src/ink_image.rs` (a binary crate, so it cannot be
// linked directly). Dark ink on a light ground, anti-aliased stamp; the VLM
// read OCR pixels best when it looks like print.

// Letterboxed like `hwr-app/src/ink_image.rs`: content always fills a
// ~768px frame regardless of page-space size, so the VLM sees consistent
// stroke weight whether the user wrote at zoom 0.5 or 4.
#[cfg(feature = "vlm")]
const LONG_SIDE: u32 = 768;
#[cfg(feature = "vlm")]
const MARGIN: f32 = 48.0;
#[cfg(feature = "vlm")]
const MIN_SHORT_SIDE: f32 = 96.0;
#[cfg(feature = "vlm")]
const STAMP_GAIN: u8 = 220;
#[cfg(feature = "vlm")]
const INK_RGB: [u8; 3] = [16, 18, 22];

#[cfg(feature = "vlm")]
pub(crate) fn rasterize(ink: &hwr_ink::ink::Ink) -> Option<RgbImage> {
    if ink.is_empty() {
        return None;
    }
    let min_x = ink.x_range.min;
    let min_y = ink.y_range.min;
    let dx = (ink.x_range.max - min_x).max(1.0);
    let dy = (ink.y_range.max - min_y).max(1.0);

    let usable = LONG_SIDE as f32 - 2.0 * MARGIN;
    let scale = usable / dx.max(dy);
    let content_w = dx * scale;
    let content_h = dy * scale;
    let width = (content_w + 2.0 * MARGIN)
        .max(MIN_SHORT_SIDE)
        .round()
        .clamp(32.0, LONG_SIDE as f32) as u32;
    let height = (content_h + 2.0 * MARGIN)
        .max(MIN_SHORT_SIDE)
        .round()
        .clamp(32.0, LONG_SIDE as f32) as u32;
    let origin_x = (width as f32 - content_w) * 0.5;
    let origin_y = (height as f32 - content_h) * 0.5;

    let mut buf = image::GrayImage::new(width, height);
    buf.fill(0);
    let radius = ((scale * 1.25).round() as i32).clamp(2, 6);
    for stroke in ink.strokes() {
        let mut prev: Option<(i32, i32)> = None;
        for p in stroke {
            let x = (origin_x + (p.x - min_x) * scale).round() as i32;
            let y = (origin_y + (p.y - min_y) * scale).round() as i32;
            match prev {
                Some((px, py)) => draw_line(&mut buf, px, py, x, y, radius),
                None => stamp(&mut buf, x, y, radius),
            }
            prev = Some((x, y));
        }
    }
    Some(to_rgb(&buf))
}

#[cfg(feature = "vlm")]
fn stamp(img: &mut image::GrayImage, cx: i32, cy: i32, radius: i32) {
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let dist = ((dx * dx + dy * dy) as f32).sqrt();
            let cover = (radius as f32 + 0.5 - dist).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            let x = cx + dx;
            let y = cy + dy;
            if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
                continue;
            }
            let add = (cover * STAMP_GAIN as f32) as u8;
            let p = img.get_pixel_mut(x as u32, y as u32);
            p.0[0] = p.0[0].saturating_add(add);
        }
    }
}

#[cfg(feature = "vlm")]
fn draw_line(img: &mut image::GrayImage, x0: i32, y0: i32, x1: i32, y1: i32, radius: i32) {
    let dx = (x1 - x0).abs();
    let dy = (y1 - y0).abs();
    let steps = dx.max(dy).max(1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = x0 + ((x1 - x0) as f32 * t).round() as i32;
        let y = y0 + ((y1 - y0) as f32 * t).round() as i32;
        stamp(img, x, y, radius);
    }
}

#[cfg(feature = "vlm")]
fn to_rgb(mask: &image::GrayImage) -> RgbImage {
    let mut out = RgbImage::new(mask.width(), mask.height());
    for (x, y, p) in mask.enumerate_pixels() {
        let a = p.0[0] as u32;
        let px = [
            (INK_RGB[0] as u32 * a + 255 * (255 - a)) / 255,
            (INK_RGB[1] as u32 * a + 255 * (255 - a)) / 255,
            (INK_RGB[2] as u32 * a + 255 * (255 - a)) / 255,
        ];
        out.put_pixel(x, y, image::Rgb([px[0] as u8, px[1] as u8, px[2] as u8]));
    }
    out
}

// ---------- worker ----------

#[cfg(feature = "vlm")]
fn worker(
    rx: Receiver<Job>,
    tx: Sender<Msg>,
    busy: Arc<AtomicBool>,
    writing: Arc<AtomicBool>,
    proxy: Option<EventLoopProxy<crate::Event>>,
) {
    demote_worker_qos();
    let notify = |msg: Msg| {
        let _ = tx.send(msg);
        if let Some(proxy) = &proxy {
            let _ = proxy.send_event(crate::Event::Ocr);
        }
    };
    let mut model: Option<oar_ocr_vl::HunyuanOcr> = None;
    while let Ok(mut job) = rx.recv() {
        // Latest wins: a queued image is already stale ink.
        while let Ok(next) = rx.try_recv() {
            job = next;
        }
        wait_while_writing(&writing);
        busy.store(true, Ordering::Release);
        if model.is_none() {
            notify(Msg::Status("loading HunyuanOCR…".into()));
            match load_model() {
                Ok((m, label)) => {
                    notify(Msg::Status(label));
                    model = Some(m);
                }
                Err(e) => {
                    busy.store(false, Ordering::Release);
                    notify(Msg::Done {
                        id: job.id,
                        result: Err(e),
                    });
                    continue;
                }
            }
        }
        let model = model.as_ref().unwrap();
        let prompt = prompt();
        let out =
            model.generate_with_step(&[job.image], &[prompt.as_str()], max_new_tokens(), || {
                let _ = model.device().synchronize();
                busy.store(false, Ordering::Release);
                thread::yield_now();
                wait_while_writing(&writing);
                busy.store(true, Ordering::Release);
            });
        busy.store(false, Ordering::Release);
        let result = match out {
            Ok(outputs) => match outputs.into_iter().next() {
                Some(Ok(text)) => Ok(text.trim().to_string()),
                Some(Err(e)) => Err(e.to_string()),
                None => Err("HunyuanOCR returned nothing".into()),
            },
            Err(e) => Err(e.to_string()),
        };
        notify(Msg::Done { id: job.id, result });
    }
}

/// The user's pen is down. Let the paint path keep the GPU.
#[cfg(feature = "vlm")]
fn wait_while_writing(writing: &AtomicBool) {
    while writing.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(4));
    }
}

/// Drop below the UI thread so macOS prefers interactive cores / GPU for
/// painting (same call as `hwr-app`'s worker).
#[cfg(feature = "vlm")]
fn demote_worker_qos() {
    #[cfg(target_os = "macos")]
    unsafe {
        extern "C" {
            fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        }
        const QOS_CLASS_UTILITY: u32 = 0x11;
        pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0);
    }
}

#[cfg(feature = "vlm")]
pub(crate) fn prompt() -> String {
    for var in ["LITERATE_OCR_PROMPT", "HWR_VL_PROMPT"] {
        if let Ok(p) = std::env::var(var) {
            if !p.trim().is_empty() {
                return p;
            }
        }
    }
    "提取图中的文字。".into()
}

#[cfg(feature = "vlm")]
pub(crate) fn max_new_tokens() -> usize {
    std::env::var("LITERATE_OCR_MAX_TOKENS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(192)
}

/// Load HunyuanOCR once, on the worker. Model discovery mirrors
/// `hwr-app`: env vars first, then a `models/` walk-up from cwd, then the
/// legacy local model checkout. OCR source is vendored; only the large
/// model weights still live outside git.
#[cfg(feature = "vlm")]
pub(crate) fn load_model() -> Result<(oar_ocr_vl::HunyuanOcr, String), String> {
    use oar_ocr_vl::HunyuanOcr;

    let Some(dir) = model_dir() else {
        return Err(
            "no HunyuanOCR checkpoint — set LITERATE_OCR_MODEL_DIR or HWR_VL_MODEL_DIR \
             (a models/HunyuanOCR dir with config.json, preprocessor_config.json, \
             tokenizer.json, and safetensors)"
                .into(),
        );
    };
    let default_device = if cfg!(target_os = "macos") { "metal" } else { "cpu" };
    let device_name = env_nonempty("LITERATE_OCR_DEVICE")
        .or_else(|| env_nonempty("HWR_VL_DEVICE"))
        .unwrap_or_else(|| default_device.to_owned());
    if std::env::var("OAR_VL_DTYPE").is_err() {
        let dtype = if device_name == "cpu" { "f32" } else { "f16" };
        std::env::set_var("OAR_VL_DTYPE", dtype);
    }
    let device = oar_ocr_vl::utils::parse_device(&device_name).map_err(|e| e.to_string())?;
    let want_dflash = !env_set("LITERATE_OCR_NO_DFLASH")
        && !env_set("HWR_VL_NO_DFLASH")
        && looks_like_dflash_dir(&dir.join("dflash"));
    let model = if want_dflash {
        match HunyuanOcr::from_dir_with_dflash(&dir, device.clone()) {
            Ok(m) => m,
            Err(e) => {
                log::warn!("dflash init failed ({e}); loading base model");
                HunyuanOcr::from_dir(&dir, device).map_err(|e| e.to_string())?
            }
        }
    } else {
        HunyuanOcr::from_dir(&dir, device).map_err(|e| e.to_string())?
    };
    let label = format!(
        "HunyuanOCR {} ({} {}{})",
        model.version(),
        dir.display(),
        device_name,
        match model.dflash_num_speculative_tokens() {
            Some(n) => format!(" dflash×{n}"),
            None => String::new(),
        }
    );
    Ok((model, label))
}

#[cfg(feature = "vlm")]
fn env_nonempty(var: &str) -> Option<String> {
    std::env::var(var)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

#[cfg(feature = "vlm")]
fn env_set(var: &str) -> bool {
    env_nonempty(var).is_some()
}

#[cfg(feature = "vlm")]
fn model_dir() -> Option<PathBuf> {
    for var in ["LITERATE_OCR_MODEL_DIR", "HWR_VL_MODEL_DIR"] {
        if let Some(v) = env_nonempty(var) {
            let path = PathBuf::from(v);
            if looks_like_vlm_dir(&path) {
                return Some(path);
            }
            eprintln!(
                "literate: {var} points at an incomplete model dir: {}",
                path.display()
            );
        }
    }
    if let Ok(mut dir) = std::env::current_dir() {
        for _ in 0..8 {
            for name in [
                "models/HunyuanOCR",
                "models/HunyuanOCR-1.5",
                "deps/rust-handwriting/models/HunyuanOCR",
                "deps/rust-handwriting/models/HunyuanOCR-1.5",
            ] {
                let candidate = dir.join(name);
                if looks_like_vlm_dir(&candidate) {
                    return Some(candidate);
                }
            }
            if !dir.pop() {
                break;
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        for name in ["HunyuanOCR", "HunyuanOCR-1.5"] {
            let candidate = PathBuf::from(&home)
                .join("code/handwriting/rust-handwriting/models")
                .join(name);
            if looks_like_vlm_dir(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(feature = "vlm")]
fn looks_like_vlm_dir(dir: &Path) -> bool {
    dir.join("config.json").is_file()
        && dir.join("preprocessor_config.json").is_file()
        && dir.join("tokenizer.json").is_file()
        && (dir.join("model.safetensors").is_file()
            || dir.join("model.safetensors.index.json").is_file())
}

#[cfg(feature = "vlm")]
fn looks_like_dflash_dir(dir: &Path) -> bool {
    dir.join("config.json").is_file()
        && (dir.join("model.safetensors").is_file()
            || dir.join("model.safetensors.index.json").is_file())
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(feature = "vlm")]
    fn rasterize_rejects_empty() {
        assert!(super::rasterize(&hwr_ink::ink::Ink::new()).is_none());
    }

    #[test]
    #[cfg(feature = "vlm")]
    fn rasterize_dark_ink_on_light() {
        use hwr_ink::ink::Ink;
        let mut ink = Ink::new();
        for i in 0..20 {
            ink.push(10.0 + i as f32, 10.0, i as f32);
        }
        ink.pen_up();
        let img = super::rasterize(&ink).unwrap();
        assert!(img.width() >= super::MIN_SHORT_SIDE as u32);
        let dark = img.pixels().filter(|p| p.0[0] < 100).count();
        assert!(dark > 10, "line should be stamped dark, got {dark}");
        let light = img.pixels().filter(|p| p.0[0] > 200).count();
        assert!(light > dark);
    }

    #[test]
    #[cfg(feature = "vlm")]
    fn code_ink_skips_comment_strokes() {
        use literate_page::{Ink, Page, Pen, Point};
        let mut page = Page::new().unwrap();
        let s = page
            .start_stroke(Pen::Comment, &Ink::from_pen(Pen::Comment))
            .unwrap();
        for i in 0..5 {
            page.push_point(
                &s,
                Point {
                    x: i as f64,
                    y: 0.0,
                    pressure: 0.5,
                    time_ms: i as f64,
                    ..Default::default()
                },
            )
            .unwrap();
        }
        drop(s);
        assert!(super::code_ink_image(&page).is_none());
    }

    #[test]
    #[cfg(feature = "vlm")]
    fn code_ink_rasterizes_with_anchor_below() {
        use literate_page::{Ink, Page, Pen, Point};
        let mut page = Page::new().unwrap();
        let s = page
            .start_stroke(Pen::Code, &Ink::from_pen(Pen::Code))
            .unwrap();
        for i in 0..20 {
            page.push_point(
                &s,
                Point {
                    x: 100.0 + i as f64,
                    y: 200.0 + (i % 3) as f64,
                    pressure: 0.5,
                    time_ms: i as f64,
                    ..Default::default()
                },
            )
            .unwrap();
        }
        drop(s);
        let (image, ax, ay) = super::code_ink_image(&page).unwrap();
        assert!(image.width() > 0 && image.height() > 0);
        assert!(ay > 200.0 && ax <= 100.0);
    }

    #[test]
    #[cfg(feature = "vlm")]
    fn code_ink_group_picks_latest_burst() {
        use literate_page::{Ink, Page, Pen, Point};
        let mut page = Page::new().unwrap();
        // First burst at y≈100, times 0..500ms.
        let s = page
            .start_stroke(Pen::Code, &Ink::from_pen(Pen::Code))
            .unwrap();
        for i in 0..10 {
            page.push_point(
                &s,
                Point {
                    x: 50.0 + i as f64,
                    y: 100.0,
                    pressure: 0.5,
                    time_ms: i as f64 * 50.0,
                    ..Default::default()
                },
            )
            .unwrap();
        }
        drop(s);
        // Second burst at y≈600 after a 10s pause, a new group.
        let s = page
            .start_stroke(Pen::Code, &Ink::from_pen(Pen::Code))
            .unwrap();
        for i in 0..10 {
            page.push_point(
                &s,
                Point {
                    x: 300.0 + i as f64,
                    y: 600.0,
                    pressure: 0.5,
                    time_ms: 10_000.0 + i as f64 * 50.0,
                    ..Default::default()
                },
            )
            .unwrap();
        }
        drop(s);
        let (_img, ax, ay) = super::code_ink_group(&page).unwrap();
        // The anchor must sit on the second burst, not the first.
        assert!(ay > 600.0 && ax >= 290.0 && ax <= 300.0, "anchor {ax},{ay}");
    }

    #[test]
    #[cfg(feature = "vlm")]
    fn code_ink_group_time_gap_only_splits() {
        use literate_page::{Ink, Page, Pen, Point};
        let mut page = Page::new().unwrap();
        // Same vertical band, but a >2s pause, still two groups.
        for (t0, x0) in [(0.0, 50.0), (8_000.0, 300.0)] {
            let s = page
                .start_stroke(Pen::Code, &Ink::from_pen(Pen::Code))
                .unwrap();
            for i in 0..10 {
                page.push_point(
                    &s,
                    Point {
                        x: x0 + i as f64,
                        y: 100.0,
                        pressure: 0.5,
                        time_ms: t0 + i as f64 * 50.0,
                        ..Default::default()
                    },
                )
                .unwrap();
            }
            drop(s);
        }
        let (_img, ax, _ay) = super::code_ink_group(&page).unwrap();
        assert!(
            ax >= 290.0,
            "group anchor should start at the later burst, got {ax}"
        );
    }

    #[test]
    #[cfg(feature = "vlm")]
    fn code_ink_rect_keeps_only_strokes_inside() {
        use literate_page::{Ink, Page, Pen, Point};
        let mut page = Page::new().unwrap();
        // Two strokes far apart: one near (100,100), one near (500,500).
        for (x0, y0) in [(100.0, 100.0), (500.0, 500.0)] {
            let s = page
                .start_stroke(Pen::Code, &Ink::from_pen(Pen::Code))
                .unwrap();
            for i in 0..10 {
                page.push_point(
                    &s,
                    Point {
                        x: x0 + i as f64,
                        y: y0,
                        pressure: 0.5,
                        time_ms: i as f64 * 50.0,
                        ..Default::default()
                    },
                )
                .unwrap();
            }
            drop(s);
        }
        // A rect around the first stroke reads it alone; a miss is empty.
        let (_img, ax, ay) = super::code_ink_rect(&page, 80.0, 80.0, 200.0, 200.0).unwrap();
        assert!(ax <= 100.0 && ay < 200.0, "anchor {ax},{ay}");
        assert!(super::code_ink_rect(&page, 300.0, 300.0, 400.0, 400.0).is_none());
    }

    /// Real ink → text: replay recorded handwriting strokes through a Page,
    /// rasterize the code layer exactly like `Q` does, and ask HunyuanOCR to
    /// read it. Strokes come from the `synthetic/` word files in the armrest
    /// corpus format, `label<TAB>x y t,x y t;x y t,…` (strokes `;`-separated,
    /// points `,`-separated, parsed by `hwr_ink::Ink::from_string`). Prints a
    /// `label → read` report per prompt so prompt changes are comparable.
    ///
    /// `cargo test -p literate --features vlm -- --ignored --nocapture ocr_`
    /// Path via `LITERATE_OCR_STROKES`, else a walk-up for the vendored
    /// `deps/rust-handwriting/synthetic/glyphs.txt`. `LITERATE_OCR_WORDS` caps the
    /// word count (default 8).
    #[test]
    #[cfg(feature = "vlm")]
    #[ignore = "loads HunyuanOCR on Metal — run explicitly"]
    fn ocr_reads_recorded_handwriting() {
        use literate_page::{Ink, Page, Pen, Point};
        use std::io::BufRead;

        let path = std::env::var("LITERATE_OCR_STROKES")
            .map(std::path::PathBuf::from)
            .ok()
            .or_else(find_strokes_file)
            .expect("no strokes file — set LITERATE_OCR_STROKES");
        eprintln!("strokes: {}", path.display());
        let file = std::fs::File::open(&path).unwrap();
        let limit = std::env::var("LITERATE_OCR_WORDS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(8);

        let mut words: Vec<(String, hwr_ink::ink::Ink)> = Vec::new();
        for line in std::io::BufReader::new(file).lines().map_while(Result::ok) {
            let Some((label, strokes)) = line.split_once('\t') else {
                continue;
            };
            if label.len() < 3 {
                continue;
            }
            // armrest corpus format: strokes `;`-separated, points `,`-separated
            let ink = hwr_ink::ink::Ink::from_string(strokes);
            if !ink.is_empty() {
                words.push((label.to_string(), ink));
            }
            if words.len() >= limit {
                break;
            }
        }
        assert!(!words.is_empty(), "no usable strokes in {}", path.display());

        let (model, label) = super::load_model().expect("HunyuanOCR loads");
        eprintln!("model: {label}");

        // Rasterize letterboxes to ~768px, so dataset coordinate scale
        // (normalized 0..1 vs raw device pixels) doesn't matter.
        let prompts = [
            super::prompt(),
            "Read the handwritten code.".to_string(),
            "提取图中的代码文字，包括符号。".to_string(),
        ];
        let mut reads = 0usize;
        for prompt in prompts {
            eprintln!("── prompt: {prompt}");
            for (label, ink) in &words {
                let mut page = Page::new().unwrap();
                for stroke in ink.strokes() {
                    let pen_ink = Ink::from_pen(Pen::Code);
                    let s = page.start_stroke(Pen::Code, &pen_ink).unwrap();
                    for p in stroke {
                        page.push_point(
                            &s,
                            Point {
                                x: p.x as f64,
                                y: p.y as f64,
                                pressure: 0.5,
                                time_ms: p.z as f64,
                                ..Default::default()
                            },
                        )
                        .unwrap();
                    }
                }
                let Some((img, _, _)) = super::code_ink_image(&page) else {
                    eprintln!("{label} → (no ink)");
                    continue;
                };
                // `LITERATE_OCR_DUMP=dir` writes the letterboxed rasters so
                // you can see exactly what the model was shown.
                if let Ok(dir) = std::env::var("LITERATE_OCR_DUMP") {
                    let dir = std::path::PathBuf::from(dir);
                    std::fs::create_dir_all(&dir).ok();
                    img.save(dir.join(format!("{label}.png"))).ok();
                }
                let out = match model.generate_with_step(&[img], &[prompt.as_str()], 96, || {}) {
                    Ok(mut outs) => outs
                        .drain(..)
                        .next()
                        .map(|r| r.map_err(|e| e.to_string()))
                        .unwrap_or_else(|| Err("empty".into())),
                    Err(e) => Err(e.to_string()),
                };
                match out {
                    Ok(text) => {
                        // Hunyuan inserts spurious spaces between glyphs
                        // ("l o d g e"); compare on collapsed lowercase.
                        let norm =
                            |s: &str| s.split_whitespace().collect::<String>().to_lowercase();
                        let close = norm(text.trim()) == norm(label);
                        reads += close as usize;
                        eprintln!(
                            "{label} → {:?}{}",
                            text.trim(),
                            if close { " ✓" } else { "" }
                        );
                    }
                    Err(e) => eprintln!("{label} → ERR {e}"),
                }
            }
        }
        assert!(
            reads > 0,
            "no word read matched its label — see report above"
        );
    }

    /// `LITERATE_OCR_STROKES` fallback: walk up from cwd for a generated
    /// handwriting `synthetic/glyphs.txt` corpus (large local test data).
    #[cfg(feature = "vlm")]
    fn find_strokes_file() -> Option<std::path::PathBuf> {
        let mut dir = std::env::current_dir().ok()?;
        for _ in 0..8 {
            for name in [
                "synthetic/glyphs.txt",
                "deps/rust-handwriting/synthetic/glyphs.txt",
            ] {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
            if !dir.pop() {
                break;
            }
        }
        None
    }
}
