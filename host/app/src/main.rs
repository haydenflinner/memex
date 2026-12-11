//! Native literate host: Loro page + paint-core canvas + Lina eval.

mod checkpoints;
mod cmds;
mod edit;
mod hotpatch;
mod keys;
mod media;
mod ocr;
mod paint;
mod serve;
mod sidecars;
mod theme;
mod tools;
mod view;
mod voice;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use log::{error, info};
use paint::Paint;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
#[cfg(not(feature = "gpui"))]
use winit::event_loop::EventLoop;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{CursorIcon, Window, WindowAttributes, WindowId};

use literate_eval::{dataflow_with_counts, run_source, run_source_at, run_source_named, Session};
use literate_page::{
    History, ItemPtr, Media, Page, PageText, Pen, Point, RasterTile, StrokeHandle,
};
use literate_store::{
    apply_item_span, at_byte, at_line, callers, callers_counts_overlay, callers_overlay,
    callers_page_overlay, extract, fn_count, fn_counts_overlay, is_blob_hash, named, rename_fn,
    short_hash, unique_copy_name, InstanceEntry, Item, Namespace, PageEntry, Workspace,
    NAMESPACE_KIND, WORKSPACE_KIND,
};
use sidecars::Sidecars;

const AUTOSAVE: Duration = Duration::from_secs(2);

/// User events that wake the winit loop from worker threads.
pub(crate) enum Event {
    Voice(voice::Event),
    /// Doorbell only, OCR results sit in the worker's channel; the host
    /// drains them with `poll_ocr`.
    Ocr,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Gesture {
    Type,
    Stroke,
    Pen,
}

#[derive(Clone)]
enum LastRun {
    All,
    Line(usize),
    Named(String),
}

impl LastRun {
    fn overlay(&self) -> String {
        match self {
            LastRun::All => "all".into(),
            LastRun::Line(n) => format!("line {n}"),
            LastRun::Named(n) => format!("named {n}"),
        }
    }
}

#[derive(Clone)]
enum UpdateStep {
    /// A name bound to more than one hash; `cand` is the picked index.
    Conflict {
        name: String,
        hashes: Vec<String>,
        cand: usize,
    },
    /// A caller of a just-changed callee; accepting re-runs its checks.
    Caller { callee: String, name: String },
}

struct UpdateWalk {
    steps: Vec<UpdateStep>,
    idx: usize,
}

/// Steps for a `P` walk: namespace conflicts first, then the callers of
/// every item the last publish marked changed. Pure so tests can drive it.
fn update_steps(
    conflicts: Vec<literate_store::Binding>,
    report: Option<&literate_store::PublishReport>,
) -> Vec<UpdateStep> {
    let mut steps: Vec<UpdateStep> = conflicts
        .into_iter()
        .map(|c| {
            // Only the owner's hashes are pick candidates, merged-in
            // squat claims stay quarantined out of the walk.
            let hashes = c.owned().iter().map(|h| h.to_string()).collect();
            UpdateStep::Conflict {
                name: c.name,
                hashes,
                cand: 0,
            }
        })
        .collect();
    if let Some(report) = report {
        for p in &report.items {
            if p.needs_update() {
                steps.extend(p.callers.iter().map(|caller| UpdateStep::Caller {
                    callee: p.name.clone(),
                    name: caller.clone(),
                }));
            }
        }
    }
    steps
}

#[cfg(feature = "gpui")]
mod ui;

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    // Hot-patching: listens on the devserver websocket when run under
    // `dx serve --hotpatch`; a no-op otherwise.
    hotpatch::connect();

    // `literate --serve [port]`, headless OCR companion for the web host.
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("--serve") {
        let port = args
            .next()
            .and_then(|s| s.parse().ok())
            .unwrap_or(serve::PORT);
        return serve::run(port);
    }

    #[cfg(feature = "gpui")]
    {
        ui::run();
        return ExitCode::SUCCESS;
    }

    #[cfg(not(feature = "gpui"))]
    {
        run_winit();
        ExitCode::SUCCESS
    }
}

#[cfg(not(feature = "gpui"))]
fn run_winit() {
    let save_path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("page.loro"));

    let page = if save_path.exists() {
        info!("loading {}", save_path.display());
        Page::load_file(&save_path).expect("load page")
    } else {
        info!("new page (will save to {})", save_path.display());
        Page::new().expect("new page")
    };

    let event_loop = EventLoop::<Event>::with_user_event()
        .build()
        .expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = Host::new(page, save_path, Some(event_loop.create_proxy()));
    event_loop.run_app(&mut app).expect("run");
}

pub(crate) struct Host {
    page: Page,
    save_path: PathBuf,
    window: Option<Arc<Window>>,
    paint: Option<Paint>,
    mouse_down: bool,
    typing: bool,
    cursor: usize,
    stroke: Option<StrokeHandle>,
    modifiers: ModifiersState,
    session: Option<Session>,
    status: String,
    start: Instant,
    screen: (u32, u32),
    history: History,
    last_gesture: Option<Gesture>,
    last_pos: (f64, f64),
    pressure: f64,
    dirty: bool,
    last_edit: Instant,
    sidecars: Sidecars,
    panning: bool,
    instance_id: Option<String>,
    fail_lines: Vec<usize>,
    fail_idx: usize,
    find: Option<String>,
    select: Option<usize>,
    yank: String,
    caller_idx: usize,
    caller_of: String,
    result_lines: Vec<usize>,
    last_run: Option<LastRun>,
    last_report: Option<literate_eval::RunReport>,
    last_publish: Option<literate_store::PublishReport>,
    /// `P` walk over conflicts and update-callers; `None` when idle.
    update_walk: Option<UpdateWalk>,
    last_dataflow: Option<String>,
    inspect_lines: Vec<Option<usize>>,
    inspect_below: bool,
    tools: tools::Tools,
    proxy: Option<EventLoopProxy<Event>>,
    mic: Option<voice::Mic>,
    /// Handwriting OCR worker; spawned on first `Q`.
    ocr: Option<ocr::Ocr>,
    /// Recognized text waiting for Enter; painted at `ocr_anchor`.
    ocr_reply: Option<String>,
    ocr_anchor: (f64, f64),
    /// Auto-read results that arrived while another read awaited review,
    /// (text, anchor x, anchor y, lasso rect if it was a Shift-drag read).
    ocr_queue: std::collections::VecDeque<(String, f64, f64, Option<(f64, f64, f64, f64)>)>,
    /// Lasso rect of the in-flight OCR job; moves to the reply or queue
    /// entry when the job finishes.
    ocr_lasso_job: Option<(f64, f64, f64, f64)>,
    /// Lasso rect of the pending reply: accept lands the text in the code
    /// card under it (or a new card there) instead of the anchor line.
    ocr_reply_lasso: Option<(f64, f64, f64, f64)>,
    /// Lined paper: the pitch band the current code-ink line is writing in,
    /// and when the last stroke in it ended (idle triggers the read).
    line_band: Option<i64>,
    line_dirty: bool,
    line_idle: Instant,
    /// The in-flight stroke's layer and plane-y extent, for banding at
    /// pen-up. Erase strokes mark a band dirty too, the image has changed.
    ink_band: Option<(String, f64, f64)>,
    /// Shift-drag is out a lasso rect, not ink: release OCRs the code
    /// strokes inside it (`ocr::code_ink_rect`).
    lassoing: bool,
    /// Pen is down, the OCR worker yields the GPU while this is set.
    writing: Arc<std::sync::atomic::AtomicBool>,
    source_rev: u64,
    /// Source changed since the last `live*` eval; the source text it ran on.
    live_dirty: bool,
    live_src: String,
    type_scale: f32,
    checkpoints: checkpoints::Store,
    checkpoint_hits: Vec<Option<String>>,
}

fn item_at_cursor<'a>(src: &str, cursor: usize, items: &'a [Item]) -> Option<&'a Item> {
    at_byte(items, edit::byte_of_char(src, cursor))
}

fn append_section(text: &mut String, title: &str, body: &str) {
    if body.is_empty() {
        return;
    }
    if !text.is_empty() {
        text.push_str("\n\n");
    }
    text.push_str(title);
    text.push('\n');
    text.push_str(body);
}

fn path_name(path: &Path) -> &str {
    path.file_name().and_then(|s| s.to_str()).unwrap_or("")
}

fn path_stem(path: &Path) -> &str {
    path.file_stem().and_then(|s| s.to_str()).unwrap_or("page")
}

fn path_ext(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn path_parent(path: &Path) -> PathBuf {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn first_status_line<'a>(text: &'a str, fallback: &'a str) -> &'a str {
    text.lines().next().unwrap_or(fallback)
}

impl Host {
    pub(crate) fn new(
        page: Page,
        save_path: PathBuf,
        proxy: Option<EventLoopProxy<Event>>,
    ) -> Self {
        let cursor = page.source_len().unwrap_or(0);
        let sidecars = Sidecars::open(&save_path, &page);
        let checkpoints = checkpoints::Store::open(&save_path);
        Self {
            page,
            save_path,
            window: None,
            paint: None,
            mouse_down: false,
            typing: false,
            cursor,
            stroke: None,
            modifiers: ModifiersState::empty(),
            session: None,
            status: "Tab to type · Space to run checks · Z undo".into(),
            start: Instant::now(),
            screen: (literate_page::WIDTH, literate_page::HEIGHT),
            history: History::new(),
            last_gesture: None,
            last_pos: (0.0, 0.0),
            pressure: 1.0,
            dirty: false,
            last_edit: Instant::now(),
            sidecars,
            panning: false,
            instance_id: None,
            fail_lines: Vec::new(),
            fail_idx: 0,
            find: None,
            select: None,
            yank: String::new(),
            caller_idx: 0,
            caller_of: String::new(),
            result_lines: Vec::new(),
            last_run: None,
            last_report: None,
            last_publish: None,
            update_walk: None,
            last_dataflow: None,
            inspect_lines: Vec::new(),
            inspect_below: false,
            tools: tools::Tools::default(),
            proxy,
            mic: None,
            ocr: None,
            ocr_reply: None,
            ocr_anchor: (0.0, 0.0),
            ocr_queue: std::collections::VecDeque::new(),
            ocr_lasso_job: None,
            ocr_reply_lasso: None,
            line_band: None,
            line_dirty: false,
            line_idle: Instant::now(),
            ink_band: None,
            lassoing: false,
            writing: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            source_rev: 0,
            live_dirty: true,
            live_src: String::new(),
            type_scale: theme::load_type_scale(),
            checkpoints,
            checkpoint_hits: Vec::new(),
        }
    }

    fn mark_dirty(&mut self) {
        self.note_change();
        self.session = None;
    }

    fn note_change(&mut self) {
        self.dirty = true;
        self.last_edit = Instant::now();
    }

    fn checkpoint(&mut self, gesture: Gesture) {
        // Typing coalesces into one undo step. Strokes and pen changes don't.
        let coalesce = gesture == Gesture::Type && self.last_gesture == Some(Gesture::Type);
        if !coalesce {
            self.history.checkpoint(&mut self.page);
        }
        self.last_gesture = Some(gesture);
    }

    fn save(&mut self) {
        self.write_view();
        if let Err(e) = save_page(&mut self.page, &self.save_path) {
            self.status = format!("save failed: {e}");
            error!("{}", self.status);
        } else {
            self.status = format!("saved {}", self.save_path.display());
            info!("{}", self.status);
            self.dirty = false;
        }
        if let Err(e) = self.sidecars.save() {
            self.status = format!("namespace save: {e}");
            error!("{}", self.status);
        }
        self.sync_status();
    }

    fn autosave(&mut self) {
        if !self.dirty {
            return;
        }
        self.write_view();
        if let Err(e) = save_page(&mut self.page, &self.save_path) {
            self.status = format!("autosave failed: {e}");
            error!("{}", self.status);
            self.sync_status();
        } else {
            self.dirty = false;
            info!("autosaved {}", self.save_path.display());
            let _ = self.sidecars.save();
        }
    }

    fn export_mim(&mut self) {
        let path = self.save_path.with_extension("mim");
        match self.page.export_mim() {
            Ok(src) => match std::fs::write(&path, src) {
                Ok(()) => {
                    self.status = format!("exported {}", path.display());
                    info!("{}", self.status);
                }
                Err(e) => self.status = format!("export: {e}"),
            },
            Err(e) => self.status = format!("export: {e}"),
        }
        self.sync_status();
    }

    fn export_item(&mut self) {
        let Some((_, item)) = self.extracted_item() else {
            return;
        };
        let path = self.page_dir().join(format!("{}.mim", item.name));
        match std::fs::write(&path, edit::ensure_newline(&item.source)) {
            Ok(()) => {
                self.status = format!("exported {}", path.display());
                info!("{}", self.status);
            }
            Err(e) => self.status = format!("export: {e}"),
        }
        self.sync_status();
    }

    fn yank_item(&mut self) {
        let Some((_, item)) = self.extracted_item() else {
            return;
        };
        self.yank = item.source;
        self.status = format!("yanked {}", item.name);
        self.sync_status();
    }

    fn select_item(&mut self) {
        let Some((src, item)) = self.extracted_item() else {
            return;
        };
        self.select_extracted(&src, &item);
    }

    fn select_item_on_line(&mut self, src: &str, line: usize) {
        let extracted = extract(src);
        let Some(item) = at_line(&extracted, src, line).cloned() else {
            self.status = format!("no fn on L{line}");
            self.sync_status();
            return;
        };
        self.select_extracted(src, &item);
    }

    fn select_extracted(&mut self, src: &str, item: &literate_store::Item) {
        let (lo, hi) = item.char_span(src);
        self.select = Some(lo);
        self.cursor = hi;
        self.typing = true;
        self.status = format!("selected {}", item.name);
        self.sync_source();
        self.sync_status();
    }

    fn duplicate_item(&mut self) {
        let Some((src, item)) = self.extracted_item() else {
            return;
        };
        let extracted = extract(&src);
        let new_name = unique_copy_name(&extracted, &item.name);
        let body = rename_fn(&item.source, &item.name, &new_name);
        let (_, hi) = item.char_span(&src);
        self.checkpoint(Gesture::Type);
        let insert = format!("\n\n{body}");
        let _ = self.page.splice_source(hi, 0, &insert);
        self.cursor = hi + insert.chars().count();
        self.select = None;
        self.typing = true;
        self.mark_dirty();
        self.status = format!("duplicated {} as {new_name}", item.name);
        self.sync_source();
        self.sync_status();
    }

    fn hashed_item(&mut self, word: &str) -> Option<ItemPtr> {
        match self.page.item(word) {
            Ok(Some(ptr)) => Some(ptr),
            _ => {
                self.status = format!("no hashed item {word}  (H to hash)");
                self.sync_status();
                None
            }
        }
    }

    fn hashed_at_cursor(&mut self) -> Option<(String, ItemPtr)> {
        let src = self.page_source()?;
        let byte = edit::byte_of_char(&src, self.cursor) as i64;
        if let Ok(Some(ptr)) = self.page.item_at_byte(byte) {
            return Some((src, ptr));
        }
        let word = edit::word_at(&src, self.cursor);
        if word.is_empty() {
            self.status = "no name under cursor".into();
            self.sync_status();
            return None;
        }
        let ptr = self.hashed_item(&word)?;
        Some((src, ptr))
    }

    fn extracted_item(&mut self) -> Option<(String, literate_store::Item)> {
        let (src, extracted) = self.extract_source()?;
        if let Some(item) = item_at_cursor(&src, self.cursor, &extracted).cloned() {
            return Some((src, item));
        }
        let word = edit::word_at(&src, self.cursor);
        if word.is_empty() {
            self.status = "no name under cursor".into();
            self.sync_status();
            return None;
        }
        match named(&extracted, &word).cloned() {
            Some(item) => Some((src, item)),
            None => {
                self.status = format!("{word} is not a hashed item on this page");
                self.sync_status();
                None
            }
        }
    }

    fn apply_history(&mut self, status: impl Into<String>) {
        self.last_gesture = None;
        self.mark_dirty();
        self.clamp_cursor();
        self.relayout_paint();
        self.status = status.into();
        self.sync_source();
        self.sync_status();
    }

    fn undo(&mut self) {
        self.end_ink();
        match self.history.undo(&mut self.page) {
            Ok(true) => self.apply_history(self.history.undo_status()),
            Ok(false) => {
                self.status = "nothing to undo".into();
                self.sync_status();
            }
            Err(e) => {
                self.status = format!("undo: {e}");
                self.sync_status();
            }
        }
    }

    fn redo(&mut self) {
        self.end_ink();
        match self.history.redo(&mut self.page) {
            Ok(true) => self.apply_history(self.history.redo_status()),
            Ok(false) => {
                self.status = "nothing to redo".into();
                self.sync_status();
            }
            Err(e) => {
                self.status = format!("redo: {e}");
                self.sync_status();
            }
        }
    }

    fn take_checkpoint(&mut self) {
        self.end_ink();
        let hash = self.page.heads_key();
        let snap = self.page.snapshot();
        let title = self.page.title();
        let strokes = self.page.stroke_count();
        let thumb = self.paint.as_mut().and_then(|p| p.thumb_png(160, 100));
        match self
            .checkpoints
            .add(hash, title, strokes, &snap, thumb.as_deref())
        {
            Ok(entry) => {
                self.status = format!("checkpoint {}", entry.short_hash());
                self.show_checkpoints();
            }
            Err(e) => {
                self.status = e;
                self.sync_status();
            }
        }
    }

    fn restore_checkpoint(&mut self, hash: &str) {
        self.end_ink();
        if self.page.heads_key() == hash {
            self.status = "already at this checkpoint".into();
            self.sync_status();
            return;
        }
        let bytes = match self.checkpoints.snapshot(hash) {
            Ok(b) => b,
            Err(e) => {
                self.status = e;
                self.sync_status();
                return;
            }
        };
        let was = self.page.save();
        match self.page.restore(&bytes) {
            Ok(()) => {
                self.history.push_swap(was, bytes);
                self.apply_history(format!("restored {}", hash.get(..10).unwrap_or(hash)));
                if let Some(paint) = self.paint.as_mut() {
                    paint.apply_page_view(&self.page);
                }
                self.show_checkpoints();
            }
            Err(e) => {
                self.status = format!("restore: {e}");
                self.sync_status();
            }
        }
    }

    fn show_checkpoints(&mut self) {
        if self.checkpoints.list().is_empty() {
            self.set_inspect("checkpoints\n⌘K to snapshot this page");
            self.status = "no checkpoints".into();
            self.sync_status();
            return;
        }
        let mut lines = vec![
            "checkpoints".into(),
            "click a row to restore · ⌘K to add".into(),
        ];
        let mut hits = vec![None, None];
        for e in self.checkpoints.list() {
            lines.push(e.overlay_line());
            hits.push(Some(e.hash.clone()));
        }
        self.set_inspect(&lines.join("\n"));
        self.checkpoint_hits = hits;
        self.status = format!("{} checkpoints", self.checkpoints.list().len());
        self.sync_status();
    }

    fn page_source(&mut self) -> Option<String> {
        match self.page.source() {
            Ok(s) => Some(s),
            Err(e) => {
                self.status = format!("source: {e}");
                self.sync_status();
                None
            }
        }
    }

    fn run_checks(&mut self) {
        if self.page.source_is_blank() {
            self.status = "empty page".into();
            self.sync_status();
            return;
        }
        let Some(src) = self.page_source() else {
            return;
        };
        self.last_run = Some(LastRun::All);
        self.apply_run_report(&src, run_source(&src));
    }

    fn run_check_at_cursor(&mut self) {
        let Some(src) = self.page_source() else {
            return;
        };
        let line = edit::line_number(&src, self.cursor);
        if self.apply_run_or_empty(
            &src,
            run_source_at(&src, Some(line)),
            format!("no check on L{line}"),
        ) {
            self.last_run = Some(LastRun::Line(line));
        }
    }

    fn run_checks_for_item(&mut self) {
        let Some((src, item)) = self.extracted_item() else {
            return;
        };
        let word = item.name;
        if self.apply_run_or_empty(
            &src,
            run_source_named(&src, &word),
            format!("no checks for {word}"),
        ) {
            self.last_run = Some(LastRun::Named(word));
        }
    }

    fn rerun(&mut self) {
        match self.last_run.clone() {
            None | Some(LastRun::All) => self.run_checks(),
            Some(LastRun::Line(line)) => {
                let Some(src) = self.page_source() else {
                    return;
                };
                self.apply_run_or_empty(
                    &src,
                    run_source_at(&src, Some(line)),
                    format!("no check on L{line}"),
                );
            }
            Some(LastRun::Named(word)) => {
                let Some(src) = self.page_source() else {
                    return;
                };
                self.apply_run_or_empty(
                    &src,
                    run_source_named(&src, &word),
                    format!("no checks for {word}"),
                );
            }
        }
    }

    fn show_checks(&mut self, named_only: bool) {
        let only = if named_only {
            let Some((_, item)) = self.extracted_item() else {
                return;
            };
            Some(item.name)
        } else {
            None
        };
        let text = self.page.checks_overlay_for(only.as_deref());
        let mut jumps = vec![None];
        for e in self.page.checks_for(only.as_deref()) {
            jumps.push(Some(e.line));
        }
        self.set_inspect_jumps(&text, jumps);
        self.status_from(&text, "checks");
    }

    fn apply_run_report(&mut self, src: &str, report: literate_eval::RunReport) {
        self.status = report.summary();
        info!("{}", self.status);
        if let Some(paint) = self.paint.as_mut() {
            paint.set_result_lines(&report.overlay_lines());
        }
        self.fail_lines = report.fail_lines();
        self.fail_idx = 0;
        self.result_lines = report.results.iter().map(|r| r.check.line).collect();
        self.session = Session::compile(src).ok();
        self.publish_hashes();
        let status = if report.ok() { "ok" } else { "fail" };
        self.remember_instance("run", status);
        self.last_report = Some(report);
        self.set_inspect("");
        self.sync_status();
        self.request_redraw();
    }

    fn apply_run_or_empty(
        &mut self,
        src: &str,
        report: literate_eval::RunReport,
        empty: String,
    ) -> bool {
        if report.is_empty() {
            self.status = empty;
            self.sync_status();
            return false;
        }
        self.apply_run_report(src, report);
        true
    }

    fn goto_fail(&mut self) {
        if self.fail_lines.is_empty() {
            self.status = "no failing check".into();
            self.sync_status();
            return;
        }
        let total = self.fail_lines.len();
        let i = self.fail_idx % total;
        let line = self.fail_lines[i];
        self.fail_idx = i + 1;
        self.goto_line(line, format!("FAIL L{line}  {}/{total}", i + 1));
    }

    fn goto_step_line(&mut self) {
        let Some((name, line)) = self.session.as_mut().and_then(|s| s.current_loc()) else {
            self.status = "no step location".into();
            self.sync_status();
            return;
        };
        self.goto_line(line, format!("step {name}  L{line}"));
    }

    fn goto_line(&mut self, line: usize, status: impl Into<String>) {
        let Ok(src) = self.page.source() else {
            return;
        };
        self.cursor = edit::cursor_at_line(&src, edit::clamp_line(&src, line));
        self.select = None;
        self.typing = true;
        self.find = None;
        self.status = status.into();
        self.sync_source();
        self.sync_status();
    }

    fn start_find(&mut self) {
        self.find = Some(String::new());
        self.typing = false;
        self.status = "find: ".into();
        self.sync_status();
    }

    fn jump_find(&mut self) {
        self.jump_find_dir(false);
    }

    fn jump_find_prev(&mut self) {
        self.jump_find_dir(true);
    }

    fn jump_find_dir(&mut self, prev: bool) {
        let Some(query) = self.find.clone() else {
            return;
        };
        let Ok(src) = self.page.source() else {
            return;
        };
        let at = if prev {
            edit::prev_match(&src, &query, self.cursor)
        } else {
            let from = if edit::match_at(&src, &query, self.cursor) {
                self.cursor + 1
            } else {
                self.cursor
            };
            edit::next_match(&src, &query, from)
        };
        match at {
            Some(at) => {
                self.cursor = at;
                self.status = match edit::match_nth(&src, &query, at) {
                    Some((n, total)) => format!("find: {query}  {n}/{total}"),
                    None => format!("find: {query}"),
                };
                self.sync_source();
                self.sync_status();
            }
            None => {
                self.status = format!("find: {query}  (none)");
                self.sync_status();
            }
        }
    }

    fn source_word(&mut self) -> Option<(String, String)> {
        let src = self.page_source()?;
        let word = edit::word_at(&src, self.cursor);
        if word.is_empty() {
            self.status = "no name under cursor".into();
            self.sync_status();
            None
        } else {
            Some((src, word))
        }
    }

    fn show_dataflow(&mut self) {
        let Some((src, item)) = self.extracted_item() else {
            return;
        };
        let word = item.name;
        match dataflow_with_counts(&src, &word) {
            Ok((overlay, counts)) => {
                self.set_inspect(&overlay);
                self.last_dataflow = Some(counts);
                self.status_from(&overlay, "dataflow");
            }
            Err(e) => {
                let msg = first_status_line(&e, e.as_str());
                self.status = format!("dataflow {word}: {msg}");
                self.set_inspect(format!("dataflow {word}\n{e}"));
                self.sync_status();
            }
        }
    }

    fn jump_item(&mut self) {
        let Some((src, word)) = self.source_word() else {
            return;
        };
        self.jump_to_name(&src, &word);
    }

    fn extract_source(&mut self) -> Option<(String, Vec<Item>)> {
        let src = self.page_source()?;
        let extracted = extract(&src);
        Some((src, extracted))
    }

    fn jump_caller(&mut self) {
        let Some((src, extracted)) = self.extract_source() else {
            return;
        };
        let Some(word) = self.callee_name(&src, &extracted) else {
            self.status = "no fn under cursor".into();
            self.sync_status();
            return;
        };
        let found = callers(&extracted, &word);
        if found.is_empty() {
            self.status = format!("no callers of {word}");
            self.sync_status();
            return;
        }
        if self.caller_of != word {
            self.caller_of = word.clone();
            self.caller_idx = 0;
        }
        let total = found.len();
        let i = self.caller_idx % total;
        let name = found[i];
        self.caller_idx = i + 1;
        self.jump_to_name(&src, name);
        self.append_status(format!("{}/{}", i + 1, total));
        self.sync_status();
    }

    fn show_callers(&mut self) {
        let Some((src, extracted)) = self.extract_source() else {
            return;
        };
        let Some(word) = self.callee_name(&src, &extracted) else {
            let text = callers_page_overlay(&src);
            self.inspect_status(&text, "callers");
            return;
        };
        let found = callers(&extracted, &word);
        let text = format!(
            "{}\n\n{}",
            callers_overlay(&src, &word),
            callers_counts_overlay(&src, &word)
        );
        let mut jumps = vec![None];
        for c in &found {
            jumps.push(named(&extracted, c).map(|item| item.line(&src)));
        }
        self.set_inspect_jumps(&text, jumps);
        self.status_from(&text, "callers");
    }

    fn callee_name(&self, src: &str, extracted: &[Item]) -> Option<String> {
        let word = edit::word_at(src, self.cursor);
        if named(extracted, &word).is_some() {
            return Some(word);
        }
        item_at_cursor(src, self.cursor, extracted).map(|item| item.name.clone())
    }

    fn jump_to_name(&mut self, src: &str, word: &str) {
        let extracted = extract(src);
        let callers = literate_store::callers(&extracted, word);
        let caller_note = if callers.is_empty() {
            String::new()
        } else {
            format!("  <- {}", callers.join(", "))
        };
        if let Some(ptr) = self.page.item(word).ok().flatten() {
            self.goto_line(
                ptr.line as usize,
                format!(
                    "{}  L{}  {}{caller_note}",
                    ptr.name,
                    ptr.line,
                    ptr.short_hash()
                ),
            );
            return;
        }
        if let Some(item) = named(&extracted, word) {
            let line = item.line(src);
            self.goto_line(line, format!("{}  L{line}{caller_note}", item.name));
            return;
        }
        self.status = format!("no item {word}");
        self.sync_status();
    }

    fn blob_source(&mut self, hash: &str) -> Option<String> {
        match self.sidecars.blobs.get_text(hash) {
            Ok(s) => Some(s),
            Err(e) => {
                self.status = format!("blob {}: {e}", short_hash(hash));
                self.sync_status();
                None
            }
        }
    }

    fn show_blob(&mut self) {
        let Some((_, item)) = self.extracted_item() else {
            return;
        };
        let Some(ptr) = self.hashed_item(&item.name) else {
            return;
        };
        let Some(body) = self.blob_source(&ptr.hash) else {
            return;
        };
        let drifted = item.canonical_source() != body;
        let drift = if drifted { "  (page ≠ blob)" } else { "" };
        // Blobs store the name-erased canonical form (`fn _ …`); splice the
        // bound name back in for display.
        let body = rename_fn(&body, "_", &ptr.name);
        self.set_inspect(format!("{}  {}{drift}\n{body}", ptr.name, ptr.short_hash()));
        self.status = format!("{}  {}{drift}", ptr.name, ptr.short_hash());
        self.sync_status();
    }

    fn splice_item(&mut self, src: &str, item: &Item) -> usize {
        let (lo, del, ins) = apply_item_span(src, item);
        self.checkpoint(Gesture::Type);
        let _ = self.page.splice_source(lo, del, &ins);
        self.cursor = lo;
        self.select = None;
        self.mark_dirty();
        lo
    }

    fn restore_blob(&mut self) {
        let Some((src, item)) = self.extracted_item() else {
            return;
        };
        let word = item.name.clone();
        let Some(ptr) = self.hashed_item(&word) else {
            return;
        };
        let Some(body) = self.blob_source(&ptr.hash) else {
            return;
        };
        if item.canonical_source() == body {
            self.status = format!("{} already matches {}", word, ptr.short_hash());
            self.sync_status();
            return;
        }
        // The blob holds `fn _ …` (name-erased canonical text); re-inject the
        // bound name so the restored item reads like its neighbors.
        let restored = rename_fn(&body, "_", &word);
        self.splice_item(&src, &Item::named(word.clone(), restored));
        self.status = format!("restored {} from {}", word, ptr.short_hash());
        self.typing = true;
        self.sync_source();
        self.sync_status();
    }

    fn handle_find(&mut self, event: &winit::event::KeyEvent, shift: bool) -> bool {
        if self.find.is_none() {
            return false;
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                self.find = None;
                self.status = "find off".into();
                self.sync_source();
                self.sync_status();
            }
            Key::Named(NamedKey::Enter) => {
                if shift {
                    self.jump_find_prev();
                } else {
                    self.jump_find();
                }
            }
            Key::Named(NamedKey::Backspace) => {
                if let Some(q) = self.find.as_mut() {
                    q.pop();
                    self.status = format!("find: {q}");
                }
                self.sync_status();
            }
            _ => {
                if let Some(text) = event.text.as_ref() {
                    if !text.chars().any(char::is_control) {
                        if let Some(q) = self.find.as_mut() {
                            q.push_str(text);
                            self.status = format!("find: {q}");
                        }
                        self.sync_status();
                    }
                }
            }
        }
        true
    }

    fn show_map(&mut self) {
        let current = self.page_file();
        let mut text = self
            .sidecars
            .workspace
            .overlay_ex(current, self.instance_id.as_deref());
        if let Some(page) = self.current_page_entry() {
            text.push_str("\n\n");
            text.push_str(&page.counts_overlay());
        }
        if let Some(id) = &self.instance_id {
            if let Ok(Some(entry)) = self.sidecars.workspace.instance(id) {
                text.push_str("\n\n");
                text.push_str(&entry.counts_overlay());
            }
        }
        self.set_inspect(&text);
        let pages = self.sidecars.workspace.page_count();
        let inst = self.sidecars.workspace.instance_count();
        let name = self.sidecars.workspace.name();
        self.status = format!("map  {name}  {pages} page(s)  {inst} instance(s)  [ ] to switch");
        self.sync_status();
    }

    fn prune_instances(&mut self) {
        match self.sidecars.workspace.prune_finished() {
            Ok(0) => {
                self.status = "no finished instances".into();
                self.sync_status();
            }
            Ok(n) => {
                if let Some(id) = &self.instance_id {
                    if !self.sidecars.workspace.has_instance(id) {
                        self.instance_id = None;
                    }
                }
                let _ = self.sidecars.save();
                self.status = format!("pruned {n} finished instance(s)");
                self.show_map();
            }
            Err(e) => {
                self.status = format!("prune: {e}");
                self.sync_status();
            }
        }
    }

    fn set_inspect(&mut self, text: impl AsRef<str>) {
        self.set_inspect_jumps(text.as_ref(), Vec::new());
    }

    fn set_inspect_jumps(&mut self, text: &str, jumps: Vec<Option<usize>>) {
        let below = !self.result_lines.is_empty();
        if let Some(paint) = self.paint.as_mut() {
            paint.set_inspect(text, below);
        }
        self.inspect_below = below && !text.trim().is_empty();
        self.inspect_lines = jumps;
        self.checkpoint_hits.clear();
    }

    fn status_from(&mut self, text: &str, fallback: &str) {
        self.status = first_status_line(text, fallback).to_string();
        self.sync_status();
    }

    fn inspect_status(&mut self, text: &str, fallback: &str) {
        self.set_inspect(text);
        self.status_from(text, fallback);
    }

    fn show_keys(&mut self) {
        if let Some(paint) = self.paint.as_mut() {
            paint.set_result_lines(&[]);
        }
        self.result_lines.clear();
        self.set_inspect(keys::overlay());
        self.status = "keys  ·  ? again to keep this overlay".into();
        self.sync_status();
    }

    fn show_counts(&mut self) {
        let mut text = self.sidecars.counts_overlay(&self.page);
        if let Some(report) = &self.last_report {
            append_section(&mut text, "last run", &report.counts_overlay());
            if let Some(run) = &self.last_run {
                append_section(&mut text, "last run kind", &run.overlay());
            }
            if let Some(fail) = report.first_fail() {
                append_section(&mut text, "first fail", &fail.counts_overlay());
            }
        }
        if let Some(session) = &self.session {
            append_section(&mut text, "session", &session.counts_overlay());
        }
        append_section(&mut text, "history", &self.history.counts_overlay());
        if let Ok(src) = self.page.source() {
            append_section(&mut text, "source", &fn_counts_overlay(&src));
        }
        if let Some(report) = &self.last_publish {
            append_section(&mut text, "last hash", &report.counts_overlay());
        }
        if let Some(paint) = &self.paint {
            append_section(&mut text, "view", &paint.view_counts());
        }
        if let Some(flow) = &self.last_dataflow {
            append_section(&mut text, "dataflow", flow);
        }
        append_section(&mut text, "caret", &self.selection_counts());
        append_section(
            &mut text,
            "disk",
            &format!(
                "dirty     {}\nfile      {}",
                self.dirty,
                path_name(&self.save_path)
            ),
        );
        self.set_inspect(&text);
        self.status = self.counts_status();
        self.sync_status();
    }

    fn counts_status(&self) -> String {
        let mut status = format!(
            "counts  {}  {} page(s)  {} name(s)  {} blob(s)",
            self.page_name(),
            self.sidecars.workspace.page_count(),
            self.sidecars.ns.name_count(),
            self.sidecars.blob_count()
        );
        if let Some(report) = &self.last_report {
            status.push_str(&format!(
                "  last run {}/{}",
                report.passed(),
                report.check_count()
            ));
        }
        status
    }

    fn clear_overlays(&mut self) {
        self.set_inspect("");
        if let Some(paint) = self.paint.as_mut() {
            paint.set_result_lines(&[]);
            paint.clear_ocr();
        }
        self.ocr_reply = None;
        self.ocr_reply_lasso = None;
        self.ocr_lasso_job = None;
        self.ocr_queue.clear();
        if let Some(ocr) = self.ocr.as_mut() {
            ocr.cancel();
        }
        self.result_lines.clear();
        self.fail_lines.clear();
        self.fail_idx = 0;
        self.status = "overlays cleared".into();
        self.sync_status();
    }

    fn unbind_name(&mut self) {
        let Some((_, item)) = self.extracted_item() else {
            return;
        };
        let word = item.name;
        match self.sidecars.ns.unbind(&word) {
            Ok(true) => {
                let dropped = self.page.remove_item(&word).unwrap_or(false);
                if dropped {
                    self.note_change();
                }
                let _ = self.sidecars.save();
                self.status = if dropped {
                    format!("unbound {word}  (page pointer dropped)")
                } else {
                    format!("unbound {word}")
                };
                self.show_namespace();
            }
            Ok(false) => {
                self.status = format!("{word} is not bound");
                self.sync_status();
            }
            Err(e) => {
                self.status = format!("unbind: {e}");
                self.sync_status();
            }
        }
    }

    fn show_one_binding(&mut self) {
        let Some((_, item)) = self.extracted_item() else {
            return;
        };
        let word = item.name;
        let text = self.sidecars.ns.binding_overlay(&word);
        self.inspect_status(&text, "namespace");
    }

    fn show_namespace(&mut self) {
        let text = self.sidecars.disk_overlay();
        self.set_inspect(&text);
        let n = self.sidecars.ns.name_count();
        let conflicts = self.sidecars.ns.conflict_count();
        let missing = self.sidecars.missing_count();
        let orphans = self.sidecars.orphan_count();
        let blobs = self.sidecars.blob_count();
        self.status = format!(
            "namespace  {n} name(s)  {conflicts} conflict(s)  {missing} missing  {orphans} orphan(s)  {blobs} blob(s)"
        );
        self.sync_status();
    }

    fn show_items(&mut self) {
        let mut text = self.page.items_overlay();
        let mut jumps = vec![None];
        let items = self.page.items().unwrap_or_default();
        for ptr in &items {
            jumps.push(Some(ptr.line as usize));
        }
        if let Ok(src) = self.page.source() {
            let extracted = extract(&src);
            for ptr in &items {
                if let Some(msg) = self.sidecars.item_drift(ptr, &extracted) {
                    let label = if msg == "not on page" {
                        "(not on page)"
                    } else {
                        msg
                    };
                    text.push_str(&format!("\n  {}  {label}", ptr.name));
                    if msg == "missing blob" || msg == "not on page" {
                        jumps.push(None);
                    } else {
                        jumps.push(Some(ptr.line as usize));
                    }
                }
            }
        }
        self.set_inspect_jumps(&text, jumps);
        let n = self.page.item_count();
        let on_page = self
            .page
            .source()
            .ok()
            .map(|src| fn_count(&src))
            .unwrap_or(0);
        let drifted = self.sidecars.drift_count(&self.page);
        self.status = format!("items  {n} hashed  {on_page} on page  {drifted} drifted");
        self.sync_status();
    }

    fn show_one_item(&mut self) {
        let Some((src, ptr)) = self.hashed_at_cursor() else {
            return;
        };
        let extracted = extract(&src);
        let mut text = format!("{}\n{}", ptr.overlay_line(), ptr.counts_overlay());
        let mut extra = String::new();
        if let Some(msg) = self.sidecars.item_drift(&ptr, &extracted) {
            let label = if msg == "not on page" {
                "(not on page)"
            } else {
                msg
            };
            text.push_str(&format!("\n  {label}"));
            extra = format!("  {msg}");
        }
        if let Some(item) = named(&extracted, &ptr.name) {
            text.push('\n');
            text.push_str(&item.counts_overlay(&src));
        }
        self.set_inspect_jumps(&text, vec![Some(ptr.line as usize), None]);
        self.status = format!("{}  {}{extra}", ptr.name, ptr.short_hash());
        self.sync_status();
    }

    fn cycle_page(&mut self, delta: isize) {
        let current = self.page_file();
        match self.sidecars.workspace.cycle_file(current, delta) {
            Ok(None) => {
                self.status = "map  only one page".into();
                self.sync_status();
            }
            Ok(Some((file, next, total))) => {
                self.open_page_file(&file);
                self.append_status(format!("{}/{}", next + 1, total));
                self.sync_status();
            }
            Err(e) => {
                self.status = format!("map: {e}");
                self.sync_status();
            }
        }
    }

    fn page_dir(&self) -> PathBuf {
        path_parent(&self.save_path)
    }

    fn unique_page_file(stem: &str) -> String {
        format!("{stem}-{}.loro", Self::unix_secs())
    }

    fn open_page_file(&mut self, file: &str) {
        // `file` is workspace-doc content; only bare filenames may join.
        if Path::new(file).file_name().and_then(|s| s.to_str()) != Some(file) {
            self.status = format!("map  bad page file: {file}");
            self.sync_status();
            return;
        }
        self.open_page_path(self.page_dir().join(file));
    }

    fn open_dropped(&mut self, path: PathBuf) {
        let ext = path_ext(&path);
        match ext.as_str() {
            "loro" => self.open_loro(path),
            "mim" => self.import_mim(&path),
            ext if media::is_picture(ext) => match media::load_path(&path) {
                Ok(raster) => self.paste_picture(raster, path_name(&path)),
                Err(e) => {
                    self.status = format!("picture {}: {e}", path.display());
                    self.sync_status();
                }
            },
            _ => {
                let name = path_name(&path);
                if is_blob_hash(name) {
                    self.import_dropped_blob(&path);
                } else {
                    self.status = format!("drop ignored ({ext}): {}", path.display());
                    self.sync_status();
                }
            }
        }
    }

    fn import_dropped_blob(&mut self, path: &Path) {
        match self.sidecars.blobs.import_file(path) {
            Ok(hash) => {
                self.status = format!("imported blob {}", short_hash(&hash));
                let missing = self.sidecars.missing_count();
                if missing == 0 {
                    self.append_status("namespace complete");
                } else {
                    self.append_status(format!("{missing} still missing"));
                }
                self.sync_status();
            }
            Err(e) => {
                self.status = format!("blob {}: {e}", path.display());
                self.sync_status();
            }
        }
    }

    fn open_loro(&mut self, path: PathBuf) {
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                self.status = format!("drop {}: {e}", path.display());
                self.sync_status();
                return;
            }
        };
        match Page::peek_kind(&bytes).as_deref() {
            Some(NAMESPACE_KIND) => self.merge_namespace_bytes(&path, &bytes),
            Some(WORKSPACE_KIND) => self.merge_workspace_bytes(&path, &bytes),
            _ => self.open_page_path(path),
        }
    }

    fn merge_namespace_bytes(&mut self, path: &Path, bytes: &[u8]) {
        match Namespace::load(bytes) {
            Ok(mut other) => {
                if let Err(e) = self.sidecars.ns.merge(&mut other) {
                    self.status = format!("merge namespace: {e}");
                    self.sync_status();
                    return;
                }
                let copied = self.sidecars.import_blobs_from(path);
                let _ = self.sidecars.save();
                let missing = self.sidecars.missing_count();
                let contested = self.sidecars.ns.contested_count();
                let contested_note = if contested > 0 {
                    format!("  ·  {contested} contested name(s)")
                } else {
                    String::new()
                };
                if missing == 0 {
                    self.status = format!(
                        "merged namespace {}  ·  {copied} blob(s) copied{contested_note}",
                        path.display()
                    );
                } else {
                    self.status = format!(
                        "merged namespace {}  ·  {copied} copied  ·  {missing} blob(s) missing{contested_note}",
                        path.display()
                    );
                }
                self.publish_hashes();
                self.sync_status();
            }
            Err(e) => {
                self.status = format!("namespace {}: {e}", path.display());
                self.sync_status();
            }
        }
    }

    fn merge_workspace_bytes(&mut self, path: &Path, bytes: &[u8]) {
        match Workspace::load(bytes) {
            Ok(mut other) => {
                if let Err(e) = self.sidecars.workspace.merge(&mut other) {
                    self.status = format!("merge workspace: {e}");
                    self.sync_status();
                    return;
                }
                let _ = self.sidecars.save();
                self.status = format!("merged workspace {}", path.display());
                self.show_map();
            }
            Err(e) => {
                self.status = format!("workspace {}: {e}", path.display());
                self.sync_status();
            }
        }
    }

    fn import_mim(&mut self, path: &Path) {
        match std::fs::read_to_string(path) {
            Ok(incoming) => {
                if self.merge_dropped_fns(&incoming) {
                    self.status = format!("merged {}", path.display());
                    self.sync_source();
                    self.sync_status();
                    return;
                }
                self.checkpoint(Gesture::Type);
                let _ = self.page.replace_source(&incoming);
                self.cursor = self.page.source_len().unwrap_or(0);
                self.select = None;
                self.mark_dirty();
                self.status = format!("imported {}", path.display());
                self.sync_source();
                self.sync_status();
            }
            Err(e) => {
                self.status = format!("import {}: {e}", path.display());
                self.sync_status();
            }
        }
    }

    /// One-function `.mim` files splice into the matching item (or append).
    /// A whole page still replaces the source.
    fn merge_dropped_fns(&mut self, incoming: &str) -> bool {
        let dropped = extract(incoming);
        if dropped.len() != 1 {
            return false;
        }
        let item = &dropped[0];
        let Ok(src) = self.page.source() else {
            return false;
        };
        self.splice_item(&src, item);
        self.typing = true;
        true
    }

    fn open_page_path(&mut self, path: PathBuf) {
        self.save();
        match Page::load_file(&path) {
            Ok(page) => {
                let status = format!("opened {}", path.display());
                self.replace_page(page, path, status);
            }
            Err(e) => {
                self.status = format!("open: {e}");
                self.sync_status();
            }
        }
    }

    fn unix_secs() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    fn replace_page(&mut self, page: Page, path: PathBuf, status: String) {
        self.page = page;
        self.bind_path(path, true, status);
    }

    fn bind_path(&mut self, path: PathBuf, rematerialize: bool, status: String) {
        self.save_path = path;
        self.sidecars = Sidecars::open(&self.save_path, &self.page);
        self.checkpoints = checkpoints::Store::open(&self.save_path);
        self.checkpoint_hits.clear();
        self.history = History::new();
        self.session = None;
        self.instance_id = None;
        self.fail_lines.clear();
        self.fail_idx = 0;
        self.result_lines.clear();
        self.find = None;
        self.select = None;
        self.clamp_cursor();
        if rematerialize {
            if let Some(paint) = self.paint.as_mut() {
                paint.rematerialize(&self.page);
            }
        }
        self.status = status;
        self.sync_source();
        self.sync_status();
        let _ = self.sidecars.save();
    }

    fn new_page(&mut self) {
        self.save();
        let file = Self::unique_page_file("page");
        let path = self.page_dir().join(&file);
        let mut page = match Page::with_name(&file) {
            Ok(p) => p,
            Err(e) => {
                self.status = format!("new page: {e}");
                self.sync_status();
                return;
            }
        };
        if let Err(e) = save_page(&mut page, &path) {
            self.status = format!("new page: {e}");
            self.sync_status();
            return;
        }
        let status = format!("new {}", path.display());
        self.replace_page(page, path, status);
    }

    fn duplicate_page(&mut self) {
        self.save();
        let stem = path_stem(&self.save_path);
        let file = Self::unique_page_file(&format!("{stem}-copy"));
        let path = self.page_dir().join(&file);
        let _ = self.page.set_name(&file);
        if let Err(e) = save_page(&mut self.page, &path) {
            self.status = format!("duplicate: {e}");
            self.sync_status();
            return;
        }
        let status = format!("duplicated {}", path.display());
        self.bind_path(path, false, status);
    }

    fn append_status(&mut self, extra: impl Into<String>) {
        let extra = extra.into();
        if self.status.is_empty() {
            self.status = extra;
        } else {
            self.status = format!("{}  ·  {extra}", self.status);
        }
    }

    fn publish_hashes(&mut self) {
        let Ok(src) = self.page.source() else {
            return;
        };
        match self.sidecars.publish_source(&src) {
            Ok(report) => self.apply_publish_report(&src, report),
            Err(e) => self.append_status(format!("hash: {e}")),
        }
    }

    fn publish_one(&mut self) {
        let Some((src, item)) = self.extracted_item() else {
            return;
        };
        let word = item.name.clone();
        self.status.clear();
        match self.sidecars.publish_name(&src, &word) {
            Ok(report) => self.apply_publish_report(&src, report),
            Err(e) => self.append_status(format!("hash: {e}")),
        }
        if self.status.is_empty() {
            self.status = format!("hashed {word}");
        }
        self.sync_status();
    }

    fn apply_publish_report(&mut self, src: &str, report: literate_store::PublishReport) {
        let extracted = extract(src);
        for p in &report.items {
            let ptr = match named(&extracted, &p.name) {
                Some(item) => item_ptr(item, &p.hash, src),
                None => ItemPtr::new(&p.name, &p.hash, 0),
            };
            let _ = self.page.upsert_item(&ptr);
        }
        if !report.items.is_empty() {
            self.note_change();
        }
        self.last_publish = Some(report.clone());
        self.set_inspect(&format!(
            "{}\n\n{}",
            report.overlay(),
            report.counts_overlay()
        ));
        if report.conflict_count() > 0 {
            self.append_status(format!("{} name conflict(s)", report.conflict_count()));
        }
        if report.refused_count() > 0 {
            self.append_status(format!(
                "{} name(s) claimed elsewhere",
                report.refused_count()
            ));
        }
        if report.update_count() > 0 {
            self.append_status("callers to update");
        }
    }

    /// `Shift+P`: resolve every conflict to its first hash at once, the
    /// blunt escape hatch next to `P`'s interactive walk.
    fn pick_conflicts(&mut self) {
        match self.sidecars.resolve_conflicts(false) {
            Ok(0) => {
                self.status = "no name conflicts".into();
            }
            Ok(n) => {
                self.status = format!("resolved {n} conflict(s) to the first hash");
                let _ = self.sidecars.save();
                self.publish_hashes();
            }
            Err(e) => self.status = format!("resolve: {e}"),
        }
        self.sync_status();
    }

    /// `P`: walk each conflicted name and each caller of a changed item,
    /// spatially, jump to the fn, pick a hash, accept or skip.
    fn start_update_walk(&mut self) {
        let conflicts = self.sidecars.ns.conflicts().unwrap_or_default();
        let steps = update_steps(conflicts, self.last_publish.as_ref());
        if steps.is_empty() {
            self.status = "no conflicts or callers to update".into();
            self.sync_status();
            return;
        }
        self.update_walk = Some(UpdateWalk { steps, idx: 0 });
        self.show_update_step();
    }

    fn show_update_step(&mut self) {
        let Some(walk) = &self.update_walk else {
            return;
        };
        let (i, total) = (walk.idx, walk.steps.len());
        let Some(step) = walk.steps.get(i).cloned() else {
            self.update_walk = None;
            self.status = "update walk done".into();
            self.set_inspect("");
            self.sync_status();
            return;
        };
        let Ok(src) = self.page.source() else {
            return;
        };
        match step {
            UpdateStep::Conflict { name, hashes, cand } => {
                self.jump_to_name(&src, &name);
                let mut lines = vec![format!(
                    "conflict {name} — {} hashes  {}/{total}",
                    hashes.len(),
                    i + 1
                )];
                for (j, h) in hashes.iter().enumerate() {
                    let mark = if j == cand { ">" } else { " " };
                    lines.push(format!("{mark} {}", literate_store::short_hash(h)));
                    if let Some(blob) = self.blob_source(h) {
                        // `fn _ …` blob text gets the conflicted name back for
                        // readability, same re-injection as show_blob.
                        let blob = rename_fn(&blob, "_", &name);
                        lines.extend(blob.lines().take(6).map(|l| format!("   {l}")));
                    }
                }
                self.set_inspect(&lines.join("\n"));
                self.status =
                    format!("conflict {name} — [ ] pick · Enter take · X skip · Esc quit");
            }
            UpdateStep::Caller { callee, name } => {
                self.jump_to_name(&src, &name);
                self.set_inspect(&format!(
                    "{name} calls {callee} (changed)  {}/{total}",
                    i + 1
                ));
                self.status = format!(
                    "{name} calls changed {callee} — Enter re-run checks · X skip · Esc quit"
                );
            }
        }
        self.sync_status();
    }

    fn advance_update_step(&mut self) {
        if let Some(walk) = &mut self.update_walk {
            walk.idx += 1;
        }
        self.show_update_step();
    }

    fn cycle_update_candidate(&mut self, dir: isize) {
        let Some(walk) = &mut self.update_walk else {
            return;
        };
        if let Some(UpdateStep::Conflict { hashes, cand, .. }) = walk.steps.get_mut(walk.idx) {
            *cand = (*cand as isize + dir).rem_euclid(hashes.len() as isize) as usize;
        }
        self.show_update_step();
    }

    fn accept_update_step(&mut self) {
        let Some(walk) = &mut self.update_walk else {
            return;
        };
        let Some(step) = walk.steps.get_mut(walk.idx) else {
            self.update_walk = None;
            return;
        };
        match step {
            UpdateStep::Conflict { name, hashes, cand } => {
                let (name, hash) = (name.clone(), hashes[*cand].clone());
                match self.sidecars.ns.resolve(&name, &hash) {
                    Ok(()) => {
                        let _ = self.sidecars.save();
                        self.append_status(format!(
                            "{name} -> {}",
                            literate_store::short_hash(&hash)
                        ));
                    }
                    Err(e) => self.append_status(format!("resolve {name}: {e}")),
                }
            }
            UpdateStep::Caller { callee, name } => {
                let (callee, name) = (callee.clone(), name.clone());
                if let Ok(src) = self.page.source() {
                    if self.apply_run_or_empty(
                        &src,
                        run_source_named(&src, &name),
                        format!("no checks for {name}"),
                    ) {
                        self.last_run = Some(LastRun::Named(name.clone()));
                        self.append_status(format!("{name} checked against {callee}"));
                    }
                }
            }
        }
        self.advance_update_step();
    }

    fn step(&mut self) {
        if self.session.is_none() {
            if let Ok(src) = self.page.source() {
                match Session::compile(&src) {
                    Ok(s) => self.session = Some(s),
                    Err(e) => {
                        self.status = format!("compile: {e}");
                        self.sync_status();
                        return;
                    }
                }
            }
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let stepped = session.step();
        let (status, inspect, arrow) = match stepped {
            Ok(_) => (
                session.describe_top(),
                session.inspect_overlay(),
                session.current_line(),
            ),
            Err(e) => {
                self.status = format!("step: {e}");
                self.sync_status();
                return;
            }
        };
        self.status = status;
        self.set_inspect(&inspect);
        self.render_cards(arrow);
        let inst_status = if self.session.as_ref().is_some_and(Session::is_live) {
            "live"
        } else {
            "done"
        };
        self.remember_instance("step", inst_status);
        self.sync_status();
        self.request_redraw();
    }

    fn page_id(&self) -> String {
        path_stem(&self.save_path).to_string()
    }

    /// Record a handle in the workspace. The VM heap stays in `self.session`.
    fn remember_instance(&mut self, kind: &str, status: &str) {
        let page = self.page_id();
        let listed = self.sidecars.workspace.instances().unwrap_or_default();
        let existing = self
            .instance_id
            .as_ref()
            .and_then(|id| listed.into_iter().find(|e| e.id == *id));
        if let Some(e) = &existing {
            if e.page == page && e.kind == kind && e.status == status {
                return;
            }
        }
        let mut entry = existing
            .unwrap_or_else(|| InstanceEntry::new(&page, kind, status, Self::unix_secs() as i64));
        self.instance_id = Some(entry.id.clone());
        entry.page = page;
        entry.kind = kind.into();
        entry.status = status.into();
        if let Err(e) = self.sidecars.workspace.upsert_instance(&entry) {
            self.append_status(format!("instance: {e}"));
            return;
        }
        if status != "live" {
            let _ = self.sidecars.save();
        }
    }

    fn clamp_cursor(&mut self) {
        if let Ok(src) = self.page.source() {
            self.cursor = edit::clamp_cursor(&src, self.cursor);
        }
    }

    fn sync_source(&mut self) {
        self.render_cards(None);
        self.source_rev = self.source_rev.wrapping_add(1);
        self.live_dirty = true;
        self.request_redraw();
    }

    /// Paint every card: code cards get gutter-numbered text (caret/find
    /// decorations land in whichever card holds the cursor), prose cards
    /// hand raw markup to the typesetter. `arrow` is the debugger's
    /// current line (global, 1-based) drawn as a `»` gutter mark.
    fn render_cards(&mut self, arrow: Option<usize>) {
        let Ok(src) = self.page.source() else {
            return;
        };
        let mark = {
            let items = extract(&src);
            item_at_cursor(&src, self.cursor, &items).map(|item| item.line_span(&src))
        };
        let cards = self.page.cards();
        let layout = edit::CardsLayout::of(&cards, self.type_scale);
        let cursor_at = layout.local(self.cursor);
        let select_at = self.select.and_then(|s| layout.local(s));
        let mut renders = Vec::with_capacity(cards.len());
        let mut code_i = 0usize;
        for card in &cards {
            let body = if card.is_code() {
                let i = code_i;
                code_i += 1;
                let Some(v) = layout.views.get(i) else {
                    continue;
                };
                let local_cursor = cursor_at.filter(|(vi, _)| *vi == i).map(|(_, o)| o);
                let local_select = select_at.filter(|(vi, _)| *vi == i).map(|(_, o)| o);
                let painted = match (self.typing || self.find.is_some(), local_cursor) {
                    (true, Some(c)) => {
                        edit::decorate_find(&v.text, c, local_select, self.find.as_deref())
                    }
                    _ => v.text.clone(),
                };
                paint::CardBody::Text(edit::numbered_source_from(
                    &painted,
                    v.first_line,
                    mark,
                    arrow,
                ))
            } else {
                paint::CardBody::Prose(card.text.clone())
            };
            renders.push(paint::CardRender {
                x: card.x,
                y: card.y,
                w: card.w,
                body,
            });
        }
        let band = mark.and_then(|(lo, hi)| layout.band(lo, hi.saturating_sub(lo) + 1));
        if let Some(paint) = self.paint.as_mut() {
            paint.set_cards(renders);
            paint.set_fn_band(band);
        }
    }

    fn sync_status(&mut self) {
        let pen = self.pen_name();
        let mode = self.edit_mode();
        let name = self.page_name();
        let loc = format!("{}    {}", self.caret_loc(), self.tools.badge());
        let title = theme::painted_title(&name, self.dirty);
        let line = theme::status_overlay(pen, mode, &loc, &self.status);
        if let Some(paint) = self.paint.as_mut() {
            paint.set_title(&title);
            paint.set_status(&line);
            let layers = paint.layer_list();
            paint.set_tools_overlay(&self.tools.overlay(&layers));
            paint.sync_layer_panel();
        }
        if let Some(window) = &self.window {
            window.set_title(&format!("literate — {title}"));
        }
        self.request_redraw();
    }

    fn edit_mode(&self) -> &'static str {
        if self.find.is_some() {
            "find"
        } else if self.tools.moving() {
            "move"
        } else if self.typing {
            "type"
        } else {
            "draw"
        }
    }

    fn page_name(&self) -> String {
        self.page.title()
    }

    fn page_file(&self) -> &str {
        path_name(&self.save_path)
    }

    fn current_page_entry(&self) -> Option<PageEntry> {
        let file = self.page_file();
        self.sidecars
            .workspace
            .page_by_file(file)
            .ok()
            .flatten()
            .or_else(|| {
                self.sidecars
                    .workspace
                    .page_by_id(&self.page_id())
                    .ok()
                    .flatten()
            })
            .or_else(|| {
                self.sidecars
                    .workspace
                    .page_by_name(&self.page_name())
                    .ok()
                    .flatten()
            })
    }

    fn pen_name(&self) -> &'static str {
        self.page.pen().unwrap_or(Pen::Comment).as_str()
    }

    fn caret_loc(&self) -> String {
        let Ok(src) = self.page.source() else {
            return "L?:?".into();
        };
        let loc = edit::loc_label(&src, self.cursor);
        let items = extract(&src);
        match item_at_cursor(&src, self.cursor, &items) {
            Some(item) => format!("{loc}  {}", item.name),
            None => loc,
        }
    }

    fn selection_counts(&self) -> String {
        let mut text = format!(
            "mode      {}\nloc       {}\nselected  {}",
            self.edit_mode(),
            self.caret_loc(),
            edit::selection_len(self.select, self.cursor)
        );
        text.push_str(&format!("\nyank      {}", self.yank.chars().count()));
        if let Some(q) = &self.find {
            if let Ok(src) = self.page.source() {
                text.push_str(&format!(
                    "\nfind      {}\nhits      {}",
                    q,
                    edit::match_count(&src, q)
                ));
            }
        }
        text
    }

    fn request_redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Pointer position in plane coords, what content ops (ink, media,
    /// transforms, page-anchored hit tests) consume. Chrome hit-testing
    /// converts back to window-local inside `Paint::hit_chrome`.
    fn canvas_point(&self, x: f64, y: f64) -> Point {
        let (x, y) = if let Some(paint) = &self.paint {
            paint.pointer_plane(x, y)
        } else {
            (x, y)
        };
        Point {
            x,
            y,
            pressure: self.pressure,
            time_ms: self.start.elapsed().as_secs_f64() * 1000.0,
            ..Point::default()
        }
    }

    fn start_ink(&mut self, x: f64, y: f64) {
        let point = self.canvas_point(x, y);
        if self.click_tools(point.x, point.y) {
            return;
        }
        if self.tools.tool == tools::Tool::Paint {
            if self.click_source(point.x, point.y) {
                return;
            }
            if self.click_results(point.x, point.y) {
                return;
            }
            if self.click_inspect(point.x, point.y) {
                return;
            }
            if self.click_live(point.x, point.y) {
                return;
            }
            if self.modifiers.shift_key() {
                // Shift-drag lassos a recognition card (release OCRs the
                // code ink inside); a bare shift-click paints nothing.
                self.mouse_down = true;
                self.lassoing = true;
                if let Some(paint) = self.paint.as_mut() {
                    paint.begin_rect(point.x, point.y);
                }
                self.status = "lasso — drag over code ink to read it".into();
                self.sync_status();
                self.request_redraw();
                return;
            }
        }
        if self.tools.texting() {
            self.finish_text_edit();
            let color = self.tools.color;
            if let Some(paint) = self.paint.as_mut() {
                let fresh = PageText::new("", point.x, point.y, 0.0, color);
                match paint.begin_text(point.x, point.y, color, &fresh.id) {
                    Some(_) => self.status = "text — type, Enter commits, Esc drops".into(),
                    None => self.status = "text: no layer".into(),
                }
            }
            self.sync_status();
            self.request_redraw();
            return;
        }
        self.typing = false;
        self.writing
            .store(true, std::sync::atomic::Ordering::Release);
        if self.tools.moving() {
            self.mouse_down = true;
            if let Some(paint) = self.paint.as_mut() {
                match paint.begin_move(point.x, point.y) {
                    Ok(()) => self.status = "move".into(),
                    Err(e) => {
                        self.mouse_down = false;
                        self.status = e;
                    }
                }
            }
            self.sync_status();
            self.request_redraw();
            return;
        }
        if self.tools.tool == tools::Tool::Rect {
            self.mouse_down = true;
            if let Some(paint) = self.paint.as_mut() {
                paint.begin_rect(point.x, point.y);
            }
            self.status = "rect".into();
            self.sync_status();
            self.request_redraw();
            return;
        }
        self.mouse_down = true;
        let ink = self.paint.as_ref().map(|p| p.records_ink()).unwrap_or(true);
        let raster = self
            .paint
            .as_ref()
            .map(|p| p.records_raster())
            .unwrap_or(false);
        if ink || raster {
            self.checkpoint(Gesture::Stroke);
        }
        let color = self.tools.color;
        if let Some(paint) = self.paint.as_mut() {
            if let Err(e) = paint.begin() {
                self.status = e;
                self.sync_status();
                return;
            }
            paint.move_to(&point, color);
        }
        if ink {
            let layer = self.ink_layer_id();
            self.ink_band = Some((layer.clone(), point.y, point.y));
            match self.page.start_stroke_on(&layer, &self.tools.ink()) {
                Ok(handle) => {
                    let _ = self.page.push_point(&handle, self.ink_point(&point));
                    self.stroke = Some(handle);
                    self.mark_dirty();
                }
                Err(e) => {
                    self.status = format!("stroke: {e}");
                    self.sync_status();
                }
            }
        }
        self.request_redraw();
    }

    fn click_source(&mut self, canvas_x: f64, canvas_y: f64) -> bool {
        let Ok(src) = self.page.source() else {
            return false;
        };
        let cmd = self.modifiers.super_key() || self.modifiers.control_key();
        let cards = self.cards_layout();
        if !tools::would_select(self.typing, cmd, canvas_x, canvas_y, &cards) {
            return false;
        }
        if !cards.hit(canvas_x, canvas_y) {
            return false;
        }
        self.move_caret(
            cards.cursor_at(canvas_x, canvas_y),
            self.modifiers.shift_key(),
        );
        self.sync_cursor();
        if cards.in_gutter(canvas_x, canvas_y) {
            let line = edit::line_number(&src, self.cursor);
            self.select_item_on_line(&src, line);
            return true;
        }
        if self.modifiers.super_key() || self.modifiers.control_key() {
            self.jump_item();
            return true;
        }
        self.typing = true;
        self.status = "type".into();
        self.sync_status();
        true
    }

    fn click_results(&mut self, canvas_x: f64, canvas_y: f64) -> bool {
        let n = self.result_lines.len();
        let Some(i) = edit::ResultsLayout::PAGE
            .scaled(self.type_scale)
            .hit_index(canvas_x, canvas_y, n)
        else {
            return false;
        };
        let line = self.result_lines[i];
        self.goto_line(line, format!("check L{line}"));
        true
    }

    fn click_inspect(&mut self, canvas_x: f64, canvas_y: f64) -> bool {
        let n = self.inspect_lines.len();
        let Some(i) = edit::ResultsLayout::for_inspect(self.inspect_below)
            .scaled(self.type_scale)
            .hit_index(canvas_x, canvas_y, n.max(self.checkpoint_hits.len()))
        else {
            return false;
        };
        if let Some(hash) = self.checkpoint_hits.get(i).cloned().flatten() {
            self.restore_checkpoint(&hash);
            return true;
        }
        let Some(line) = self.inspect_lines.get(i).copied().flatten() else {
            return false;
        };
        self.goto_line(line, format!("inspect L{line}"));
        true
    }

    /// Click a live-drawn object → jump the caret to the `live*` fn that
    /// produced it (object → source, the shallow end of click → heap node).
    fn click_live(&mut self, canvas_x: f64, canvas_y: f64) -> bool {
        let Some((name, node)) = self
            .paint
            .as_mut()
            .and_then(|paint| paint.live_hit(canvas_x, canvas_y))
        else {
            return false;
        };
        let Ok(src) = self.page.source() else {
            return false;
        };
        let items = extract(&src);
        let Some(item) = items.iter().find(|i| i.name == name) else {
            return false;
        };
        // Status carries the producing node's label, the object→value end
        // of the click story (which heap value drew this shape).
        let status = if node.is_empty() {
            format!("live {name}")
        } else {
            format!("live {name} · {node}")
        };
        self.goto_line(item.line_span(&src).0, status);
        true
    }

    fn continue_ink(&mut self, x: f64, y: f64) {
        if !self.mouse_down {
            return;
        }
        let point = self.canvas_point(x, y);
        if self.tools.moving() {
            if let Some(paint) = self.paint.as_mut() {
                paint.drag_move(point.x, point.y);
            }
            self.track_window(point.x, point.y, point.x, point.y);
            self.request_redraw();
            return;
        }
        if self.tools.tool == tools::Tool::Rect || self.lassoing {
            if let Some(paint) = self.paint.as_mut() {
                paint.drag_rect(point.x, point.y);
            }
            self.track_window(point.x, point.y, point.x, point.y);
            self.request_redraw();
            return;
        }
        if let Some(handle) = self.stroke.as_ref() {
            let _ = self.page.push_point(handle, self.ink_point(&point));
        }
        if let Some((_, lo, hi)) = self.ink_band.as_mut() {
            *lo = lo.min(point.y);
            *hi = hi.max(point.y);
        }
        if let Some(paint) = self.paint.as_mut() {
            paint.move_to(&point, self.tools.color);
            self.track_window(point.x, point.y, point.x, point.y);
        }
        self.request_redraw();
    }

    fn end_ink(&mut self) {
        self.writing
            .store(false, std::sync::atomic::Ordering::Release);
        if self.tools.moving() {
            if self.mouse_down {
                self.finish_move();
            }
            self.mouse_down = false;
            self.request_redraw();
            return;
        }
        if self.tools.tool == tools::Tool::Rect {
            if self.mouse_down {
                self.finish_rect();
            }
            self.mouse_down = false;
            self.request_redraw();
            return;
        }
        if self.lassoing {
            self.lassoing = false;
            self.mouse_down = false;
            if let Some(rect) = self.paint.as_mut().and_then(|p| p.end_rect()) {
                self.submit_ocr_rect(rect);
            }
            self.request_redraw();
            return;
        }
        if !self.mouse_down && self.stroke.is_none() {
            return;
        }
        self.mouse_down = false;
        self.stroke = None;
        if let Some((layer, lo, hi)) = self.ink_band.take() {
            self.note_ink_line(&layer, lo, hi);
        }
        if let Some(paint) = self.paint.as_mut() {
            paint.end();
            paint.snapshot_active();
            paint.note_ink(&self.page);
        }
        self.last_gesture = Some(Gesture::Stroke);
        self.request_redraw();
    }

    /// Lined-paper bookkeeping: a stroke that ends in a different pitch band
    /// submits the finished band for reading; same-band strokes just mark it
    /// dirty, and an idle pause flushes it.
    fn note_ink_line(&mut self, layer: &str, y0: f64, y1: f64) {
        if !self.tools.lined || layer != Pen::Code.layer_id() {
            return;
        }
        let band = (((y0 + y1) * 0.5) / tools::LINE_PITCH).floor() as i64;
        if self.line_band == Some(band) {
            self.line_dirty = true;
        } else {
            if self.line_dirty {
                self.submit_line_read();
            }
            self.line_band = Some(band);
            self.line_dirty = true;
        }
        self.line_idle = Instant::now();
    }

    /// OCR just the ink in the finished pitch band, a line at a time beats
    /// re-reading the whole page on every stroke.
    fn submit_line_read(&mut self) {
        let Some(band) = self.line_band.take() else {
            return;
        };
        self.line_dirty = false;
        if !ocr::available() {
            return;
        }
        let y0 = band as f64 * tools::LINE_PITCH;
        let Some((image, ax, ay)) = ocr::code_ink_band(&self.page, y0, y0 + tools::LINE_PITCH)
        else {
            return;
        };
        if self.ocr.is_none() {
            self.ocr = Some(ocr::Ocr::start(self.proxy.clone(), self.writing.clone()));
        }
        match self.ocr.as_mut().unwrap().submit(image) {
            Ok(_) => {
                self.ocr_anchor = (ax, ay);
                self.status = format!("reading line {}…", band + 1);
            }
            Err(e) => self.status = e,
        }
        self.sync_status();
        self.request_redraw();
    }

    /// The pause after the last stroke of a line: flush the pending read.
    /// Called from the winit idle hook and the GPUI frame pump.
    fn pump_line_read(&mut self) {
        if !self.line_dirty
            || self.line_idle.elapsed().as_millis() < tools::LINE_READ_DELAY_MS as u128
        {
            return;
        }
        if self.ocr.as_ref().map(|o| o.inflight()).unwrap_or(false) {
            // Keep it dirty; a tick after the in-flight read lands retries.
            return;
        }
        self.submit_line_read();
    }

    /// Enter with a pending text edit, persist to the page doc.
    fn finish_text_edit(&mut self) {
        let Some(paint) = self.paint.as_mut() else {
            return;
        };
        match paint.commit_text() {
            Some(paint::TextCommit::Upsert {
                id,
                x,
                y,
                size,
                color,
                content,
            }) => {
                self.checkpoint(Gesture::Type);
                // this editor sets no turn or direction: keep the stored
                // ones, as the web upsert does when it names neither
                let (rot, vertical) = self.page.text_style(&id).unwrap_or((0.0, false));
                let _ = self.page.upsert_text(&PageText {
                    id,
                    content,
                    x,
                    y,
                    size,
                    color,
                    rot,
                    vertical,
                });
                self.mark_dirty();
                self.status = "text placed".into();
            }
            Some(paint::TextCommit::Delete(id)) => {
                self.checkpoint(Gesture::Type);
                let _ = self.page.remove_text(&id);
                self.mark_dirty();
                self.status = "text removed".into();
            }
            None => {}
        }
        self.sync_status();
    }

    /// Keep the canvas window covering what the pointer is doing: a drag
    /// past the window's edge grows (or moves) it so content stays visible.
    fn track_window(&mut self, x0: f64, y0: f64, x1: f64, y1: f64) {
        if let Some(paint) = self.paint.as_mut() {
            if paint.ensure_window(x0, y0, x1, y1) {
                self.persist_canvas();
            }
        }
    }

    /// After a camera move (pan/zoom/fit), slide the canvas window under
    /// the viewport when it nears the edge, content outside the window
    /// is clipped, so this is what keeps far-flung ink reachable.
    fn track_viewport(&mut self) {
        if let Some(paint) = self.paint.as_mut() {
            if paint.follow_viewport() {
                self.persist_canvas();
            }
        }
    }

    /// The window rect the page persists: the plane-space origin plus the
    /// current window size.
    fn persist_canvas(&mut self) {
        if let Some(paint) = self.paint.as_mut() {
            let (ox, oy) = paint.canvas_origin();
            let (w, h) = (paint.canvas_w(), paint.canvas_h());
            let _ = self.page.set_canvas_rect(
                ox,
                oy,
                w.round().max(1.0) as u32,
                h.round().max(1.0) as u32,
            );
            self.mark_dirty();
        }
    }

    /// Rectangle-tool release: bake the drag into a solid-color media clip.
    fn finish_rect(&mut self) {
        let Some((x0, y0, x1, y1)) = self.paint.as_mut().and_then(|paint| paint.end_rect()) else {
            return;
        };
        self.checkpoint(Gesture::Stroke);
        let w = (x1 - x0).round().max(1.0) as u32;
        let h = (y1 - y0).round().max(1.0) as u32;
        let [r, g, b, a] = self.tools.color;
        let rgba = [
            (r * 255.0).round() as u8,
            (g * 255.0).round() as u8,
            (b * 255.0).round() as u8,
            (a * 255.0).round() as u8,
        ];
        let raster = tools::fill_raster(w, h, rgba);
        let png = match media::encode_png(w, h, &raster.rgba) {
            Ok(p) => p,
            Err(e) => {
                self.status = format!("rect: {e}");
                self.sync_status();
                return;
            }
        };
        let hash = match self.sidecars.blobs.put(&png) {
            Ok(h) => h,
            Err(e) => {
                self.status = format!("rect blob: {e}");
                self.sync_status();
                return;
            }
        };
        let n = self.page.media().map(|m| m.len()).unwrap_or(0) + 1;
        let clip = Media::new(format!("rect {n}"), hash, x0, y0, w, h);
        if let Err(e) = self.page.upsert_media(&clip) {
            self.status = format!("rect: {e}");
            self.sync_status();
            return;
        }
        self.mark_dirty();
        if let Some(paint) = self.paint.as_mut() {
            let name = paint.paste_raster(&raster, &clip);
            self.status = format!("{name}  {w}×{h}");
            if paint.ensure_window(x0, y0, x1, y1) {
                self.persist_canvas();
            }
        }
        self.sync_status();
    }

    fn insert_newline(&mut self) {
        let src = self.page.source().unwrap_or_default();
        let indent = edit::line_indent(&src, self.cursor);
        self.insert_text(&format!("\n{indent}"));
    }

    fn toggle_comment(&mut self) {
        let Ok(src) = self.page.source() else {
            return;
        };
        let (lo, hi) = match self
            .select
            .and_then(|a| edit::selection_range(a, self.cursor))
        {
            Some(range) => range,
            None => (self.cursor, self.cursor),
        };
        let (home, del, ins) = edit::toggle_block_comment(&src, lo, hi);
        self.checkpoint(Gesture::Type);
        let _ = self.page.splice_source(home, del, &ins);
        let new_end = home + ins.chars().count();
        if self.select.is_some() && lo != hi {
            self.select = Some(home);
            self.cursor = new_end;
        } else {
            self.cursor = home + ins.chars().count();
        }
        self.mark_dirty();
        self.sync_source();
    }

    fn insert_text(&mut self, text: &str) {
        let _ = self.delete_sel();
        self.checkpoint(Gesture::Type);
        let _ = self.page.splice_source(self.cursor, 0, text);
        self.cursor += text.chars().count();
        self.mark_dirty();
        self.sync_source();
    }

    fn move_caret(&mut self, pos: usize, shift: bool) {
        if shift {
            if self.select.is_none() {
                self.select = Some(self.cursor);
            }
        } else {
            self.select = None;
        }
        self.cursor = pos;
        self.sync_source();
    }

    fn jump_brace(&mut self, shift: bool) {
        let Ok(src) = self.page.source() else {
            return;
        };
        match edit::matching_brace(&src, self.cursor) {
            Some(at) => {
                self.typing = true;
                self.move_caret(at, shift);
                self.status = format!("match  {}", edit::loc_label(&src, at));
                self.sync_status();
            }
            None => {
                self.status = "no matching brace".into();
                self.sync_status();
            }
        }
    }

    fn delete_sel(&mut self) -> bool {
        let Some(anchor) = self.select else {
            return false;
        };
        let Some((lo, hi)) = edit::selection_range(anchor, self.cursor) else {
            self.select = None;
            return false;
        };
        self.checkpoint(Gesture::Type);
        let _ = self.page.splice_source(lo, hi - lo, "");
        self.cursor = lo;
        self.select = None;
        self.mark_dirty();
        true
    }

    fn copy_sel(&mut self) {
        let Ok(src) = self.page.source() else {
            return;
        };
        let Some(text) = edit::selected(&src, self.select, self.cursor) else {
            self.status = "nothing selected".into();
            self.sync_status();
            return;
        };
        self.yank = text;
        self.status = format!(
            "copied {} chars",
            edit::selection_len(self.select, self.cursor)
        );
        self.sync_status();
    }

    fn paste_yank(&mut self) {
        if self.yank.is_empty() {
            self.status = "clipboard empty".into();
            self.sync_status();
            return;
        }
        self.typing = true;
        self.insert_text(&self.yank.clone());
        self.status = "pasted".into();
        self.sync_status();
    }

    fn select_all(&mut self) {
        let Ok(src) = self.page.source() else {
            return;
        };
        self.typing = true;
        self.select = Some(0);
        self.cursor = src.chars().count();
        self.status = "select all".into();
        self.sync_source();
        self.sync_status();
    }

    fn indent_sel(&mut self, add: bool) {
        let Ok(src) = self.page.source() else {
            return;
        };
        let (lo, hi) = match self
            .select
            .and_then(|a| edit::selection_range(a, self.cursor))
        {
            Some(range) => range,
            None => (self.cursor, self.cursor),
        };
        let (home, del, ins) = edit::indent_block(&src, lo, hi, add);
        self.checkpoint(Gesture::Type);
        let _ = self.page.splice_source(home, del, &ins);
        let new_end = home + ins.chars().count();
        if self.select.is_some() {
            self.select = Some(home);
            self.cursor = new_end;
        } else {
            let delta: isize = if add { 4 } else { -1 };
            let next = self.cursor as isize + delta;
            self.cursor = (next.max(home as isize) as usize).min(new_end);
        }
        self.mark_dirty();
        self.typing = true;
        self.sync_source();
    }

    fn backspace_word(&mut self) {
        if self.delete_sel() {
            self.sync_source();
            return;
        }
        let Ok(src) = self.page.source() else {
            return;
        };
        let start = edit::word_left(&src, self.cursor);
        if start >= self.cursor {
            return;
        }
        self.checkpoint(Gesture::Type);
        let del = self.cursor - start;
        let _ = self.page.splice_source(start, del, "");
        self.cursor = start;
        self.mark_dirty();
        self.sync_source();
    }

    fn backspace(&mut self) {
        if self.delete_sel() {
            self.sync_source();
            return;
        }
        if self.cursor == 0 {
            return;
        }
        self.checkpoint(Gesture::Type);
        let _ = self.page.splice_source(self.cursor - 1, 1, "");
        self.cursor -= 1;
        self.mark_dirty();
        self.sync_source();
    }

    fn delete_forward(&mut self) {
        if self.delete_sel() {
            self.sync_source();
            return;
        }
        let len = self.page.source_len().unwrap_or(0);
        if self.cursor >= len {
            return;
        }
        self.checkpoint(Gesture::Type);
        let _ = self.page.splice_source(self.cursor, 1, "");
        self.mark_dirty();
        self.sync_source();
    }

    fn set_pen(&mut self, pen: Pen) {
        self.checkpoint(Gesture::Pen);
        let _ = self.page.set_pen(pen);
        self.tools.set_color(pen.color());
        if let Some(paint) = self.paint.as_mut() {
            paint.set_role_target(pen);
            paint.apply_tools(&self.tools);
        }
        self.mark_dirty();
        self.sync_status();
    }

    fn toggle_role_layer(&mut self, pen: Pen) {
        self.checkpoint(Gesture::Pen);
        if let Some(paint) = self.paint.as_mut() {
            let on = paint.toggle_role(pen);
            let _ = self.page.set_layer_visible(pen.layer_id(), on);
            let name = match pen {
                Pen::Comment => "comment",
                Pen::Code => "code",
            };
            self.status = format!("{name} layer {}", if on { "on" } else { "off" });
            self.sync_status();
        }
        self.mark_dirty();
    }

    fn set_layer_visible_named(&mut self, name: &str, on: bool) {
        let Some(i) = self.paint.as_ref().and_then(|p| {
            p.layers()
                .into_iter()
                .position(|row| layer_name_matches(&row.name, name))
        }) else {
            self.status = format!("no layer {name}");
            self.sync_status();
            return;
        };
        self.set_layer_visible_index(i, on);
    }

    fn set_layer_visible_index(&mut self, index: usize, on: bool) {
        self.checkpoint(Gesture::Pen);
        let Some(paint) = self.paint.as_mut() else {
            return;
        };
        let Some(name) = paint.set_index_visible(index, on) else {
            return;
        };
        if let Some(id) = paint.extra_clip_id(index) {
            let _ = self.page.set_media_visible(&id, on);
        } else if index == 0 {
            let _ = self.page.set_layer_visible("comment", on);
        } else if index == 1 {
            let _ = self.page.set_layer_visible("code", on);
        }
        self.status = format!("{name} {}", if on { "shown" } else { "hidden" });
        self.mark_dirty();
        self.sync_status();
    }

    fn apply_tools(&mut self) {
        if let Some(paint) = self.paint.as_mut() {
            paint.apply_tools(&self.tools);
        }
        self.sync_status();
    }

    fn cards_layout(&self) -> edit::CardsLayout {
        edit::CardsLayout::of(&self.page.cards(), self.type_scale)
    }

    fn apply_type_scale(&mut self) {
        self.type_scale = theme::clamp_type(self.type_scale);
        theme::save_type_scale(self.type_scale);
        if let Some(paint) = self.paint.as_mut() {
            paint.set_type_scale(self.type_scale);
            paint.apply_tools(&self.tools);
        }
        self.request_redraw();
    }

    fn bump_type_scale(&mut self, dir: i32) {
        self.type_scale = if dir == 0 {
            1.0
        } else {
            theme::clamp_type(self.type_scale + dir as f32 * theme::TYPE_STEP)
        };
        self.apply_type_scale();
        self.status = format!("type {}%", (self.type_scale * 100.0).round());
        self.sync_status();
    }

    fn sync_cursor(&self) {
        let Some(window) = &self.window else {
            return;
        };
        let icon = if self.pointer_selects() || self.tools.texting() {
            CursorIcon::Text
        } else if self.tools.moving() {
            CursorIcon::Grab
        } else {
            CursorIcon::Crosshair
        };
        window.set_cursor(icon);
    }

    fn pointer_selects(&self) -> bool {
        let (x, y) = if let Some(paint) = &self.paint {
            paint.canvas_from_screen(self.last_pos.0, self.last_pos.1)
        } else {
            (self.last_pos.0, self.last_pos.1)
        };
        let cmd = self.modifiers.super_key() || self.modifiers.control_key();
        tools::would_select(self.typing, cmd, x, y, &self.cards_layout())
    }

    fn paste_picture(&mut self, raster: media::Raster, label: &str) {
        self.checkpoint(Gesture::Stroke);
        let at = self.canvas_point(self.last_pos.0, self.last_pos.1);
        let png = match crate::media::encode_png(raster.width, raster.height, &raster.rgba) {
            Ok(p) => p,
            Err(e) => {
                self.status = format!("paste: {e}");
                self.sync_status();
                return;
            }
        };
        let hash = match self.sidecars.blobs.put(&png) {
            Ok(h) => h,
            Err(e) => {
                self.status = format!("paste blob: {e}");
                self.sync_status();
                return;
            }
        };
        let n = self.page.media().map(|m| m.len()).unwrap_or(0) + 1;
        let clip = Media::new(
            format!("paste {n}"),
            hash,
            at.x,
            at.y,
            raster.width,
            raster.height,
        );
        if let Err(e) = self.page.upsert_media(&clip) {
            self.status = format!("paste: {e}");
            self.sync_status();
            return;
        }
        self.mark_dirty();
        if let Some(paint) = self.paint.as_mut() {
            let name = paint.paste_raster(&raster, &clip);
            self.status = format!("{label} {name}  {}×{}", raster.width, raster.height);
            if paint.ensure_window(
                at.x,
                at.y,
                at.x + raster.width as f64,
                at.y + raster.height as f64,
            ) {
                self.persist_canvas();
            }
        }
        self.sync_status();
        self.request_redraw();
    }

    fn paste_os_image(&mut self) -> bool {
        let mut clip = match arboard::Clipboard::new() {
            Ok(c) => c,
            Err(_) => return false,
        };
        let Ok(img) = clip.get_image() else {
            return false;
        };
        match media::decode_raw(img.width as u32, img.height as u32, &img.bytes) {
            Ok(raster) => {
                self.paste_picture(raster, "pasted");
                true
            }
            Err(e) => {
                self.status = format!("paste image: {e}");
                self.sync_status();
                true
            }
        }
    }

    fn paste(&mut self) {
        if self.typing {
            self.paste_yank();
            return;
        }
        if self.paste_os_image() {
            return;
        }
        self.paste_yank();
    }

    fn set_tool(&mut self, tool: tools::Tool) {
        if tool != tools::Tool::Move {
            self.finish_move();
        }
        if tool != tools::Tool::Rect {
            if let Some(paint) = self.paint.as_mut() {
                let _ = paint.end_rect();
            }
        }
        if tool != tools::Tool::Text {
            self.finish_text_edit();
        }
        self.tools.tool = tool;
        self.status = match tool {
            tools::Tool::Move => "move  ·  drag a layer · handles resize".into(),
            tools::Tool::Rect => "rect  ·  drag a box".into(),
            tools::Tool::Text => "text  ·  click to place, type, Enter commits".into(),
            tools::Tool::Paint => "draw".into(),
        };
        self.apply_tools();
        self.sync_cursor();
    }

    /// Lined paper: ruled guides on the canvas + per-line auto-read of code
    /// ink. `Backquote` toggles.
    fn toggle_lined(&mut self) {
        self.tools.lined = !self.tools.lined;
        let on = self.tools.lined;
        if let Some(paint) = self.paint.as_mut() {
            paint.set_lined(on);
        }
        self.line_band = None;
        self.line_dirty = false;
        self.status = if on {
            "lined paper — each code line reads as you leave it".into()
        } else {
            "plain paper".into()
        };
        self.sync_status();
        self.request_redraw();
    }

    fn pick_swatch(&mut self, i: usize) {
        self.tools.set_swatch(i);
        self.apply_tools();
    }

    fn add_paint_layer(&mut self) {
        self.checkpoint(Gesture::Stroke);
        let n = self.page.media().map(|m| m.len()).unwrap_or(0) + 1;
        let clip = Media::layer(format!("layer {n}"));
        if let Err(e) = self.page.upsert_media(&clip) {
            self.status = format!("layer: {e}");
            self.sync_status();
            return;
        }
        if let Some(paint) = self.paint.as_mut() {
            let name = paint.add_layer(&clip);
            self.status = format!("layer {name}");
        }
        self.mark_dirty();
        self.sync_status();
    }

    fn toggle_mask(&mut self) {
        if let Some(paint) = self.paint.as_mut() {
            match paint.mask_active() {
                Ok(msg) => self.status = msg,
                Err(e) => self.status = format!("mask: {e}"),
            }
        }
        self.sync_status();
    }

    fn cycle_paint_target(&mut self, dir: i32) {
        if let Some(paint) = self.paint.as_mut() {
            let name = paint.cycle_target(dir);
            if name == "comments" {
                let _ = self.page.set_pen(Pen::Comment);
            } else if name == "code" {
                let _ = self.page.set_pen(Pen::Code);
            }
            self.status = format!("layer {name}");
        }
        self.sync_status();
    }

    fn click_tools(&mut self, canvas_x: f64, canvas_y: f64) -> bool {
        let Some(hit) = self
            .paint
            .as_ref()
            .and_then(|p| p.hit_chrome(canvas_x, canvas_y))
        else {
            return false;
        };
        match hit {
            paint::ChromeHit::Layer { index, vis } => {
                if vis {
                    let on = self
                        .paint
                        .as_ref()
                        .and_then(|p| p.layers().get(index).map(|row| !row.visible))
                        .unwrap_or(true);
                    self.set_layer_visible_index(index, on);
                } else {
                    self.select_layer_index(index);
                }
            }
            paint::ChromeHit::Picker(hit) => {
                match hit {
                    tools::PickerHit::Sv { s, v } => {
                        let h = self.tools.hsv[0];
                        self.tools.set_hsv([h, s, v]);
                    }
                    tools::PickerHit::Hue(hue) => {
                        let s = self.tools.hsv[1];
                        let v = self.tools.hsv[2];
                        self.tools.set_hsv([hue, s, v]);
                    }
                }
                self.apply_tools();
            }
            paint::ChromeHit::Brush(i) => {
                self.tools.brush = i;
                self.apply_tools();
            }
            paint::ChromeHit::Swatch(i) => self.pick_swatch(i),
        }
        true
    }

    fn finish_move(&mut self) {
        let Some(paint) = self.paint.as_mut() else {
            return;
        };
        match paint.end_move() {
            paint::MoveCommit::None => {}
            paint::MoveCommit::Ink { layer, dx, dy } => {
                self.checkpoint(Gesture::Stroke);
                match self.page.nudge_layer(&layer, dx, dy) {
                    Ok(()) => {
                        self.status = format!("moved {layer}");
                        self.mark_dirty();
                        self.relayout_paint();
                        if let Some(b) = self.paint.as_ref().and_then(|paint| paint.target_rect()) {
                            self.track_window(b.0, b.1, b.2, b.3);
                        }
                    }
                    Err(e) => self.status = format!("move: {e}"),
                }
                self.sync_status();
            }
            paint::MoveCommit::Media { id, x, y } => {
                self.checkpoint(Gesture::Stroke);
                if let Err(e) = self.page.set_media_pos(&id, x, y) {
                    self.status = format!("move: {e}");
                } else {
                    self.mark_dirty();
                    let b = self
                        .page
                        .media()
                        .ok()
                        .and_then(|ms| ms.into_iter().find(|m| m.id == id))
                        .map(|m| (x, y, x + m.w as f64, y + m.h as f64));
                    if let Some((x0, y0, x1, y1)) = b {
                        self.track_window(x0, y0, x1, y1);
                    }
                }
                self.sync_status();
            }
            paint::MoveCommit::ResizedMedia {
                id,
                x,
                y,
                w,
                h,
                sx,
                sy,
            } => {
                self.checkpoint(Gesture::Stroke);
                let result = self
                    .page
                    .set_media_rect(&id, x, y, w, h)
                    .and_then(|_| self.page.scale_layer_ink(&id, sx, sy).map(|_| ()));
                match result {
                    Ok(()) => {
                        self.status = format!("resized {w}×{h}");
                        self.mark_dirty();
                        self.relayout_paint();
                        self.track_window(x, y, x + w as f64, y + h as f64);
                    }
                    Err(e) => self.status = format!("resize: {e}"),
                }
                self.sync_status();
            }
            paint::MoveCommit::ResizedInk {
                layer,
                sx,
                sy,
                ax,
                ay,
            } => {
                self.checkpoint(Gesture::Stroke);
                let (ox, oy) = self.page.layer_offset(&layer);
                let result = self.page.scale_layer_ink(&layer, sx, sy).and_then(|_| {
                    self.page.nudge_layer(
                        &layer,
                        ax + sx * (ox - ax) - ox,
                        ay + sy * (oy - ay) - oy,
                    )
                });
                match result {
                    Ok(_) => {
                        self.status = format!("resized {layer} ink");
                        self.mark_dirty();
                        self.relayout_paint();
                        if let Some(b) = self.paint.as_ref().and_then(|paint| paint.target_rect()) {
                            self.track_window(b.0, b.1, b.2, b.3);
                        }
                    }
                    Err(e) => self.status = format!("resize: {e}"),
                }
                self.sync_status();
            }
        }
    }

    fn relayout_paint(&mut self) {
        let clips = self.media_clips();
        if let Some(paint) = self.paint.as_mut() {
            paint.rematerialize(&self.page);
            paint.load_media(&self.page, &clips);
            paint.apply_page_layers(&self.page);
            paint.apply_tools(&self.tools);
        }
        self.queue_page_masks();
    }

    fn write_view(&mut self) {
        if let Some(paint) = &self.paint {
            let (x, y, z) = paint.camera();
            let _ = self.page.set_view(x, y, z);
        }
    }

    fn persist_view(&mut self) {
        self.write_view();
        self.mark_dirty();
    }

    fn pump_persist(&mut self) {
        self.pump_live();
        self.persist_snaps();
        if self.dirty && self.last_edit.elapsed() >= AUTOSAVE {
            self.autosave();
        }
    }

    /// Regenerate the live void when the source changed under us. Runs at
    /// frame-pump time (flag-gated, source-compared) so typing bursts eval
    /// once, and a compile error keeps the last good render on the page.
    fn pump_live(&mut self) {
        if !self.live_dirty {
            return;
        }
        let Ok(src) = self.page.source() else {
            return;
        };
        if src == self.live_src {
            self.live_dirty = false;
            return;
        }
        let Some(paint) = self.paint.as_mut() else {
            return;
        };
        match literate_eval::live_draws(&src) {
            Ok(scenes) => {
                paint.set_live(&scenes);
                self.live_src = src;
                self.live_dirty = false;
            }
            // Mid-edit the page rarely compiles; keep the last good scene.
            Err(_) => self.live_dirty = false,
        }
    }

    fn persist_snaps(&mut self) {
        let snaps = match self.paint.as_mut() {
            Some(paint) => paint.take_snaps(),
            None => return,
        };
        for snap in snaps {
            if let Err(e) = self.commit_snap(snap) {
                self.status = format!("layer snap: {e}");
                self.sync_status();
            }
        }
        if self.paint.as_ref().is_some_and(|p| p.snaps_pending()) {
            self.request_redraw();
        }
    }

    fn commit_snap(&mut self, snap: paint::LayerSnap) -> Result<(), String> {
        let tile = self.put_tile(&snap.raster, snap.x, snap.y)?;
        match snap.target {
            paint::SnapTarget::MediaMask(id) => {
                self.page
                    .set_media_mask(&id, &tile)
                    .map_err(|e| e.to_string())?;
            }
            paint::SnapTarget::RoleMask(role) => {
                self.page
                    .set_layer_mask(&role, &tile)
                    .map_err(|e| e.to_string())?;
            }
        }
        self.mark_dirty();
        Ok(())
    }

    fn put_tile(&mut self, raster: &media::Raster, x: f64, y: f64) -> Result<RasterTile, String> {
        let png = media::encode_png(raster.width, raster.height, &raster.rgba)?;
        let hash = self.sidecars.blobs.put(&png).map_err(|e| e.to_string())?;
        Ok(RasterTile::new(hash, x, y, raster.width, raster.height))
    }

    fn decode_tile(&self, tile: &RasterTile) -> Option<media::Raster> {
        if tile.is_empty() {
            return None;
        }
        let bytes = self.sidecars.blobs.get(&tile.hash).ok()?;
        media::decode_bytes(&bytes).ok()
    }

    fn queue_page_masks(&mut self) {
        let comment = self.page.layer_mask("comment");
        let code = self.page.layer_mask("code");
        let comment_r = self.decode_tile(&comment);
        let code_r = self.decode_tile(&code);
        let extras: Vec<(String, RasterTile, media::Raster)> = self
            .page
            .media()
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|clip| {
                let raster = self.decode_tile(&clip.mask)?;
                Some((clip.id, clip.mask, raster))
            })
            .collect();
        let Some(paint) = self.paint.as_mut() else {
            return;
        };
        if let Some(r) = comment_r {
            paint.queue_mask(paint.role_host("comment"), r, comment.x, comment.y);
        }
        if let Some(r) = code_r {
            paint.queue_mask(paint.role_host("code"), r, code.x, code.y);
        }
        for (id, tile, raster) in extras {
            if let Some(host) = paint.extra_host(&id) {
                paint.queue_mask(host, raster, tile.x, tile.y);
            }
        }
    }

    fn media_clips(&self) -> Vec<(Media, media::Raster)> {
        let Ok(clips) = self.page.media() else {
            return Vec::new();
        };
        clips
            .into_iter()
            .filter_map(|clip| {
                if clip.hash.is_empty() {
                    return Some((clip, media::Raster::blank()));
                }
                let bytes = self.sidecars.blobs.get(&clip.hash).ok()?;
                let raster = media::decode_bytes(&bytes).ok()?;
                // The blob keeps the source pixels; a persisted resize
                // shows at the clip's display size.
                let raster = if clip.w > 0
                    && clip.h > 0
                    && (raster.width != clip.w || raster.height != clip.h)
                {
                    media::resize_raster(&raster, clip.w, clip.h)
                } else {
                    raster
                };
                Some((clip, raster))
            })
            .collect()
    }

    fn ink_layer_id(&self) -> String {
        if let Some(id) = self.paint.as_ref().and_then(|p| p.ink_doc_id()) {
            return id;
        }
        self.page
            .pen()
            .map(|pen| pen.layer_id().to_string())
            .unwrap_or_else(|_| Pen::Comment.layer_id().into())
    }

    fn ink_point(&self, point: &Point) -> Point {
        let (ox, oy) = self.page.stroke_offset(&self.ink_layer_id());
        point.clone().shifted(-ox, -oy)
    }

    fn select_layer_index(&mut self, i: usize) {
        let Some(paint) = self.paint.as_mut() else {
            return;
        };
        let Some(name) = paint.select_index(i) else {
            return;
        };
        if name == "comments" {
            let _ = self.page.set_pen(Pen::Comment);
        } else if name == "code" {
            let _ = self.page.set_pen(Pen::Code);
        }
        self.status = format!("layer {name}");
    }

    fn replace_source_text(&mut self, text: &str) {
        let len = self.page.source_len().unwrap_or(0);
        self.checkpoint(Gesture::Type);
        let _ = self.page.splice_source(0, len, text);
        self.cursor = text.chars().count();
        self.mark_dirty();
        self.sync_source();
        self.sync_status();
    }

    #[cfg(feature = "voice")]
    fn voice_down(&mut self) {
        if self.mic.is_some() {
            return;
        }
        match voice::start_mic() {
            Ok(mic) => {
                self.mic = Some(mic);
                self.status = "listening — release V".into();
                self.sync_status();
            }
            Err(e) => {
                self.status = e;
                self.sync_status();
            }
        }
    }

    #[cfg(feature = "voice")]
    fn voice_up(&mut self) {
        let Some(mic) = self.mic.take() else {
            return;
        };
        self.status = "transcribing…".into();
        self.sync_status();
        let Some(proxy) = self.proxy.clone() else {
            self.status = "voice needs the winit window for now".into();
            self.sync_status();
            return;
        };
        voice::finish(mic, proxy);
    }

    fn on_voice(&mut self, event: voice::Event) {
        match event {
            voice::Event::Status(msg) => {
                self.status = msg;
                self.sync_status();
            }
            voice::Event::Fail(e) => {
                self.status = e;
                self.sync_status();
            }
            voice::Event::Heard { text, via, calls } => {
                if calls.is_empty() {
                    self.status = format!("heard “{text}” ({via}) — no tool");
                    self.sync_status();
                    return;
                }
                let names: Vec<_> = calls.iter().map(|c| c.name.as_str()).collect();
                self.apply_calls(&calls);
                self.status = format!("heard “{text}” → {} ({via})", names.join(", "));
                self.sync_status();
            }
        }
    }

    /// The OCR worker holds the GPU, skip a paint frame rather than fight
    /// it on Metal (`hwr-app` GpuGate lesson).
    fn ocr_busy(&self) -> bool {
        self.ocr.as_ref().map(|o| o.on_gpu()).unwrap_or(false)
    }

    /// Q, read the code layer's ink with HunyuanOCR on the worker thread.
    fn recognize_ink(&mut self, whole_layer: bool) {
        if !ocr::available() {
            self.status = "rebuild with the `vlm` feature for handwriting OCR".into();
            self.sync_status();
            return;
        }
        if self.ocr.as_ref().map(|o| o.inflight()).unwrap_or(false) {
            self.status = "still reading…".into();
            self.sync_status();
            return;
        }
        let found = if whole_layer {
            ocr::code_ink_image(&self.page)
        } else {
            // The card is the latest writing burst (time-gap/vertical group);
            // fall back to the whole layer when grouping yields nothing.
            ocr::code_ink_group(&self.page).or_else(|| ocr::code_ink_image(&self.page))
        };
        let Some((image, ax, ay)) = found else {
            self.status = "no code ink to read".into();
            self.sync_status();
            return;
        };
        self.ocr_lasso_job = None;
        self.submit_ocr(image, ax, ay);
    }

    /// The Shift-drag lasso card: read only the code strokes inside the
    /// dragged rect.
    fn submit_ocr_rect(&mut self, (x0, y0, x1, y1): (f64, f64, f64, f64)) {
        if !ocr::available() {
            self.status = "rebuild with the `vlm` feature for handwriting OCR".into();
            self.sync_status();
            return;
        }
        if self.ocr.as_ref().map(|o| o.inflight()).unwrap_or(false) {
            self.status = "still reading…".into();
            self.sync_status();
            return;
        }
        match ocr::code_ink_rect(&self.page, x0, y0, x1, y1) {
            Some((image, ax, ay)) => {
                self.ocr_lasso_job = Some((x0, y0, x1, y1));
                self.submit_ocr(image, ax, ay);
            }
            None => {
                self.status = "lasso: no code ink inside".into();
                self.sync_status();
            }
        }
    }

    /// Hand a raster to the OCR worker (spawned lazily) and park its
    /// page-space anchor for the result overlay.
    fn submit_ocr(&mut self, image: image::RgbImage, ax: f64, ay: f64) {
        if self.ocr.is_none() {
            self.ocr = Some(ocr::Ocr::start(self.proxy.clone(), self.writing.clone()));
        }
        let ocr = self.ocr.as_mut().unwrap();
        match ocr.submit(image) {
            Ok(_) => {
                self.ocr_anchor = (ax, ay);
                self.ocr_reply = None;
                if let Some(paint) = self.paint.as_mut() {
                    paint.clear_ocr();
                }
                self.status = "reading ink…".into();
            }
            Err(e) => self.status = e,
        }
        self.sync_status();
        self.request_redraw();
    }

    /// Drain OCR worker messages: status lines, and a done job whose text
    /// becomes the provisional overlay at `ocr_anchor`.
    fn poll_ocr(&mut self) {
        while let Some(msg) = self.ocr.as_mut().and_then(|o| o.poll()) {
            match msg {
                ocr::Msg::Status(text) => self.status = text,
                ocr::Msg::Done { result, .. } => match result {
                    Ok(text) if !text.is_empty() => {
                        let lasso = self.ocr_lasso_job.take();
                        if self.ocr_reply.is_some() {
                            // A read is already awaiting review, queue this
                            // line so accept/discard shows the next one.
                            self.ocr_queue.push_back((
                                text,
                                self.ocr_anchor.0,
                                self.ocr_anchor.1,
                                lasso,
                            ));
                            self.status = format!("read — {} line(s) queued", self.ocr_queue.len());
                        } else {
                            if let (Some(paint), anchor) = (self.paint.as_mut(), self.ocr_anchor) {
                                paint.set_ocr(&text, anchor.0, anchor.1);
                            }
                            self.ocr_reply = Some(text);
                            self.ocr_reply_lasso = lasso;
                            self.status = "read — Enter splices into source · X drops".into();
                        }
                    }
                    Ok(_) => {
                        self.ocr_lasso_job = None;
                        self.status = "read: nothing there".into();
                    }
                    Err(e) => {
                        self.ocr_lasso_job = None;
                        self.status = format!("ocr: {e}");
                    }
                },
            }
            self.sync_status();
            self.request_redraw();
        }
    }

    /// Enter with a pending read: append the text to the page source, then
    /// let the user fix it, the caret lands right after the block.
    fn accept_ocr(&mut self) {
        let Some(text) = self.ocr_reply.take() else {
            return;
        };
        let lasso = self.ocr_reply_lasso.take();
        self.checkpoint(Gesture::Type);
        if let Some(rect) = lasso {
            self.accept_ocr_card(text.trim(), rect);
            return;
        }
        let src = self.page.source().unwrap_or_default();
        let len = src.chars().count();
        let at = if self.typing {
            // Already editing: splice at the caret.
            self.cursor.min(len)
        } else {
            // Land near the ink, the source line the read's anchor sits
            // beside (below/above the source clamps to the ends).
            self.cards_layout().anchor_insert(self.ocr_anchor.1)
        };
        let mut insert = String::new();
        let before = src.chars().take(at).collect::<String>();
        let after = src.chars().skip(at).collect::<String>();
        if !before.is_empty() {
            insert.push_str(if before.ends_with('\n') { "\n" } else { "\n\n" });
        }
        insert.push_str(text.trim());
        insert.push('\n');
        if !after.is_empty() && !after.starts_with('\n') {
            insert.push('\n');
        }
        let _ = self.page.splice_source(at, 0, &insert);
        self.cursor = at + insert.chars().count();
        self.typing = true;
        self.mark_dirty();
        self.sync_source();
        if let Some(paint) = self.paint.as_mut() {
            paint.clear_ocr();
        }
        self.status = format!("accepted {} chars — editing", text.trim().chars().count());
        self.show_next_ocr();
        self.sync_status();
    }

    /// Lasso accept: land the read at the end of the code card the dragged
    /// rect overlaps, or open a new code card at the rect when the ink
    /// sits off every card.
    fn accept_ocr_card(&mut self, text: &str, (x0, y0, x1, y1): (f64, f64, f64, f64)) {
        let hit = self
            .cards_layout()
            .view_overlapping(x0, y0, x1, y1)
            .map(|v| (v.id.clone(), v.len, v.text.ends_with('\n')));
        match hit {
            Some((id, len, nl)) => {
                let mut insert = String::new();
                if len > 0 && !nl {
                    insert.push('\n');
                }
                insert.push_str(text);
                insert.push('\n');
                if let Err(e) = self.page.splice_card(&id, len, 0, &insert) {
                    self.status = format!("ocr: {e}");
                    self.sync_status();
                    return;
                }
                self.cursor = self
                    .cards_layout()
                    .views
                    .iter()
                    .find(|v| v.id == id)
                    .map(|v| v.start + v.len)
                    .unwrap_or(0);
                self.status = format!("accepted {} chars into the card", text.chars().count());
            }
            None => {
                let w = (x1 - x0).max(240.0);
                match self.page.add_card(
                    x0,
                    y0,
                    w,
                    literate_page::CELL_KIND_CODE,
                    &format!("{text}\n"),
                ) {
                    Ok(id) => {
                        self.cursor = self
                            .cards_layout()
                            .views
                            .iter()
                            .find(|v| v.id == id)
                            .map(|v| v.start + v.len)
                            .unwrap_or(0);
                        self.status = format!("new card — accepted {} chars", text.chars().count());
                    }
                    Err(e) => {
                        self.status = format!("ocr: {e}");
                        self.sync_status();
                        return;
                    }
                }
            }
        }
        self.typing = true;
        self.mark_dirty();
        self.sync_source();
        if let Some(paint) = self.paint.as_mut() {
            paint.clear_ocr();
        }
        self.show_next_ocr();
        self.sync_status();
    }

    /// After accept/discard: if queued line reads are waiting, show the
    /// next under its own ink band.
    fn show_next_ocr(&mut self) {
        if self.ocr_reply.is_some() {
            return;
        }
        let Some((text, ax, ay, lasso)) = self.ocr_queue.pop_front() else {
            return;
        };
        self.ocr_anchor = (ax, ay);
        self.ocr_reply_lasso = lasso;
        if let Some(paint) = self.paint.as_mut() {
            paint.set_ocr(&text, ax, ay);
        }
        self.ocr_reply = Some(text);
        self.status = format!(
            "read — Enter splices · X drops · {} queued",
            self.ocr_queue.len()
        );
    }

    fn apply_calls(&mut self, calls: &[cmds::Call]) {
        for call in calls {
            self.apply_call(call);
        }
    }

    fn apply_call(&mut self, call: &cmds::Call) {
        match call.name.as_str() {
            "set_color" => {
                if let Some(name) = cmds::arg_str(call, "color") {
                    if cmds::set_color_named(&mut self.tools, &name) {
                        self.apply_tools();
                    }
                }
            }
            "set_brush" => {
                if let Some(name) = cmds::arg_str(call, "brush") {
                    if cmds::set_brush_named(&mut self.tools, &name) {
                        self.apply_tools();
                    }
                }
            }
            "set_size" => {
                if let Some(px) = cmds::arg_i32(call, "px") {
                    self.tools.set_size_px(px);
                    self.apply_tools();
                }
            }
            "bump_size" => {
                self.tools
                    .bump_size(cmds::arg_i32(call, "dir").unwrap_or(1));
                self.apply_tools();
            }
            "set_erase" => {
                self.tools.erase = cmds::arg_bool(call, "on").unwrap_or(true);
                self.apply_tools();
            }
            "add_layer" => self.add_paint_layer(),
            "cycle_layer" => self.cycle_paint_target(cmds::arg_i32(call, "dir").unwrap_or(1)),
            "toggle_mask" => self.toggle_mask(),
            "fit_view" => {
                if let Some(paint) = self.paint.as_mut() {
                    paint.fit();
                }
                self.persist_view();
                self.status = "fit view".into();
                self.sync_status();
            }
            "type_mode" => {
                self.typing = true;
                self.sync_source();
                self.sync_status();
                self.sync_cursor();
            }
            "draw_mode" => {
                self.typing = false;
                self.set_tool(tools::Tool::Paint);
                self.sync_source();
            }
            "move_mode" => {
                self.typing = false;
                self.set_tool(tools::Tool::Move);
                self.sync_source();
            }
            "rect_mode" => {
                self.typing = false;
                self.set_tool(tools::Tool::Rect);
                self.sync_source();
            }
            "text_mode" => {
                self.typing = false;
                self.set_tool(tools::Tool::Text);
                self.sync_source();
            }
            "lined_mode" => {
                if let Some(on) = cmds::arg_bool(call, "on") {
                    if self.tools.lined != on {
                        self.toggle_lined();
                    }
                } else {
                    self.toggle_lined();
                }
            }
            "run_checks" => self.run_checks(),
            "undo" => self.undo(),
            "redo" => self.redo(),
            "save" => self.save(),
            "checkpoint" => self.take_checkpoint(),
            "show_checkpoints" => self.show_checkpoints(),
            "restore_checkpoint" => {
                if let Some(hash) = cmds::arg_str(call, "hash") {
                    self.restore_checkpoint(&hash);
                } else if let Some(first) = self.checkpoints.list().first() {
                    self.restore_checkpoint(&first.hash.clone());
                } else {
                    self.status = "no checkpoints".into();
                    self.sync_status();
                }
            }
            "set_pen" => {
                if let Some(name) = cmds::arg_str(call, "pen") {
                    if let Some(pen) = pen_named(&name) {
                        self.set_pen(pen);
                    }
                }
            }
            "set_layer_visible" => {
                if let Some(name) = cmds::arg_str(call, "layer") {
                    let on = cmds::arg_bool(call, "visible").unwrap_or(true);
                    self.set_layer_visible_named(&name, on);
                }
            }
            "recognize_ink" => self.recognize_ink(false),
            _ => {}
        }
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn boot_headless(&mut self) {
        if self.paint.is_some() {
            return;
        }
        let w = self.page.width().unwrap_or(literate_page::WIDTH);
        let h = self.page.height().unwrap_or(literate_page::HEIGHT);
        self.screen = (w, h);
        let gpu = paint::headless_gpu();
        let mut paint = Paint::new(gpu, &self.page);
        paint.set_flat();
        paint.load_media(&self.page, &self.media_clips());
        paint.apply_tools(&self.tools);
        self.paint = Some(paint);
        self.queue_page_masks();
        self.apply_type_scale();
        self.sync_source();
        self.sync_status();
        info!("gpui canvas {w}x{h}");
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_pointer_down(&mut self, x: f64, y: f64) {
        self.last_pos = (x, y);
        self.start_ink(x, y);
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_pointer_move(&mut self, x: f64, y: f64) {
        self.last_pos = (x, y);
        self.continue_ink(x, y);
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_pointer_up(&mut self) {
        self.end_ink();
    }

    // The GPUI canvas is a flat export, there is no view to pan or zoom,
    // so middle-drag and scroll are inert rather than desyncing the
    // pointer mapping.
    #[cfg(feature = "gpui")]
    pub(crate) fn ui_middle_down(&mut self, _x: f64, _y: f64) {}

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_middle_up(&mut self) {}

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_zoom(&mut self, _x: f64, _y: f64, _dy: f32) {}

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_frame(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        self.poll_ocr();
        self.pump_line_read();
        if self.ocr_busy() {
            return None;
        }
        let t = self.start.elapsed().as_secs_f32();
        let frame = self.paint.as_mut()?.present_rgba(t);
        self.pump_persist();
        frame
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_recognize(&mut self) {
        self.recognize_ink(false);
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_ocr_pending(&self) -> bool {
        self.ocr_reply.is_some()
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_ocr_text(&self) -> String {
        self.ocr_reply.clone().unwrap_or_default()
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_accept_ocr(&mut self) {
        self.accept_ocr();
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_discard_ocr(&mut self) {
        if self.ocr_reply.take().is_none() {
            return;
        }
        self.ocr_reply_lasso = None;
        if let Some(paint) = self.paint.as_mut() {
            paint.clear_ocr();
        }
        self.status = "dropped read".into();
        self.show_next_ocr();
        self.sync_status();
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_set_color(&mut self, rgba: [f32; 4]) {
        self.tools.set_color(rgba);
        self.apply_tools();
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_color(&self) -> [f32; 4] {
        self.tools.color
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_toggle_move(&mut self) {
        self.set_tool(if self.tools.moving() {
            tools::Tool::Paint
        } else {
            tools::Tool::Move
        });
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_moving(&self) -> bool {
        self.tools.moving()
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_toggle_rect(&mut self) {
        self.set_tool(if self.tools.tool == tools::Tool::Rect {
            tools::Tool::Paint
        } else {
            tools::Tool::Rect
        });
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_recting(&self) -> bool {
        self.tools.tool == tools::Tool::Rect
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_toggle_text(&mut self) {
        self.set_tool(if self.tools.texting() {
            tools::Tool::Paint
        } else {
            tools::Tool::Text
        });
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_texting(&self) -> bool {
        self.tools.texting()
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_lined(&self) -> bool {
        self.tools.lined
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_toggle_lined(&mut self) {
        self.toggle_lined();
    }

    /// A canvas text edit is live, GPUI routes keystrokes through
    /// `ui_text_key` while this holds.
    #[cfg(feature = "gpui")]
    pub(crate) fn ui_text_editing(&self) -> bool {
        self.paint
            .as_ref()
            .map(|p| p.text_editing())
            .unwrap_or(false)
    }

    /// Keystroke while the canvas text tool is editing. `key` is the
    /// logical name ("enter", "backspace", "escape"), `key_char` the text
    /// the key produces (shift-aware). Returns true when consumed.
    #[cfg(feature = "gpui")]
    pub(crate) fn ui_text_key(&mut self, key: &str, key_char: Option<&str>) -> bool {
        if !self.ui_text_editing() {
            return false;
        }
        match key {
            "enter" => self.finish_text_edit(),
            "escape" => {
                if let Some(paint) = self.paint.as_mut() {
                    paint.cancel_text();
                }
                self.status = "text dropped".into();
                self.sync_status();
            }
            "backspace" => {
                if let Some(paint) = self.paint.as_mut() {
                    paint.text_backspace();
                }
            }
            _ => {
                if let Some(text) = key_char {
                    if !text.chars().any(char::is_control) {
                        if let Some(paint) = self.paint.as_mut() {
                            paint.text_append(text);
                        }
                    }
                }
            }
        }
        self.request_redraw();
        true
    }

    /// Palette swatch click: set the tool color and report it so the color
    /// picker entity can be synced to match.
    #[cfg(feature = "gpui")]
    pub(crate) fn ui_pick_swatch(&mut self, i: usize) -> [f32; 4] {
        self.pick_swatch(i);
        self.tools.color
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_set_size_px(&mut self, px: i32) {
        self.tools.set_size_px(px);
        self.apply_tools();
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_set_erase(&mut self, on: bool) {
        self.tools.erase = on;
        self.apply_tools();
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_set_brush(&mut self, i: usize) {
        if i < tools::BRUSHES.len() {
            self.tools.brush = i;
            self.apply_tools();
        }
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_add_layer(&mut self) {
        self.add_paint_layer();
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_cycle_layer(&mut self, dir: i32) {
        self.cycle_paint_target(dir);
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_toggle_mask(&mut self) {
        self.toggle_mask();
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_toggle_type(&mut self) {
        self.typing = !self.typing;
        self.sync_source();
        self.sync_status();
        self.sync_cursor();
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_run(&mut self) {
        self.run_checks();
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_undo(&mut self) {
        self.undo();
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_redo(&mut self) {
        self.redo();
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_save(&mut self) {
        self.save();
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_checkpoint(&mut self) {
        self.take_checkpoint();
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_restore_checkpoint(&mut self, hash: &str) {
        self.restore_checkpoint(hash);
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_checkpoints(&self) -> Vec<checkpoints::Row> {
        self.checkpoints.rows()
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_set_pen(&mut self, pen: Pen) {
        self.set_pen(pen);
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_pen(&self) -> Pen {
        self.page.pen().unwrap_or(Pen::Comment)
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_layer_rows(&self) -> Vec<paint::LayerRow> {
        self.paint.as_ref().map(|p| p.layers()).unwrap_or_default()
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_select_layer(&mut self, i: usize) {
        if let Some(paint) = self.paint.as_mut() {
            if let Some(name) = paint.select_index(i) {
                self.status = format!("layer {name}");
                self.sync_status();
            }
        }
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_set_layer_visible(&mut self, i: usize, on: bool) {
        self.set_layer_visible_index(i, on);
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_status(&self) -> String {
        self.status.clone()
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_badge(&self) -> String {
        self.tools.badge()
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_erase(&self) -> bool {
        self.tools.erase
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_brush(&self) -> usize {
        self.tools.brush
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_brush_previews(&self) -> Vec<paint::BrushPreview> {
        self.paint
            .as_ref()
            .map(|p| p.brush_previews())
            .unwrap_or_default()
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_live_brush(&self) -> (Vec<u8>, Vec<u8>) {
        self.paint
            .as_ref()
            .map(|p| p.live_brush())
            .unwrap_or_default()
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_source(&self) -> String {
        self.page.source().unwrap_or_default()
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_source_rev(&self) -> u64 {
        self.source_rev
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_replace_source(&mut self, text: &str) {
        self.replace_source_text(text);
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_canvas_size(&self) -> (u32, u32) {
        (
            self.page.width().unwrap_or(literate_page::WIDTH),
            self.page.height().unwrap_or(literate_page::HEIGHT),
        )
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_type_scale(&self) -> f32 {
        self.type_scale
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_set_type_scale(&mut self, scale: f32) {
        self.type_scale = theme::clamp_type(scale);
        self.apply_type_scale();
        self.status = format!("type {}%", (self.type_scale * 100.0).round());
        self.sync_status();
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn ui_bump_type(&mut self, dir: i32) {
        self.bump_type_scale(dir);
    }
}

impl ApplicationHandler<Event> for Host {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let w = self.page.width().unwrap_or(literate_page::WIDTH);
        let h = self.page.height().unwrap_or(literate_page::HEIGHT);
        let window = Arc::new(
            event_loop
                .create_window(
                    WindowAttributes::default()
                        .with_title("literate")
                        .with_inner_size(winit::dpi::PhysicalSize::new(w, h)),
                )
                .expect("window"),
        );
        let size = window.inner_size();
        self.screen = (size.width.max(1), size.height.max(1));

        let instance = wgpu::Instance::default();
        let surface = instance
            .create_surface(window.clone())
            .expect("wgpu surface");
        let gpu = pollster::block_on(paint_core::gpu::context::GpuContext::new(
            instance,
            surface,
            wgpu::Limits::default(),
            self.screen.0,
            self.screen.1,
        ));
        let mut paint = Paint::new(gpu, &self.page);
        paint.resize(self.screen.0, self.screen.1);
        paint.load_media(&self.page, &self.media_clips());
        paint.apply_tools(&self.tools);
        self.paint = Some(paint);
        self.window = Some(window);
        self.queue_page_masks();
        self.apply_type_scale();
        self.sync_source();
        self.sync_status();
        self.sync_cursor();
        info!(
            "canvas {}x{} — Tab types, Space runs, S steps, Z undo, ⌘E export .mim",
            w, h
        );
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: Event) {
        match event {
            Event::Voice(event) => self.on_voice(event),
            Event::Ocr => self.poll_ocr(),
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        subsecond::call(|| self.about_to_wait_body(event_loop));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // Hot-point for `dx serve --hotpatch`: everything below this call
        // (input handling, redraw → paint) patches live.
        let event = &event;
        subsecond::call(|| self.handle_window_event(event_loop, _id, event));
    }
}

impl Host {
    fn about_to_wait_body(&mut self, event_loop: &ActiveEventLoop) {
        if self.dirty && self.last_edit.elapsed() >= AUTOSAVE {
            self.autosave();
        }
        self.pump_line_read();
        let wake = if self.line_dirty {
            // The lined-paper read fires after the pause, not per event.
            let remain = Duration::from_millis(tools::LINE_READ_DELAY_MS)
                .saturating_sub(self.line_idle.elapsed());
            AUTOSAVE.min(remain.max(Duration::from_millis(10)))
        } else {
            AUTOSAVE
        };
        if self.dirty || self.line_dirty {
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + wake));
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }

    fn handle_window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _id: WindowId,
        event: &WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.save();
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                self.screen = (size.width.max(1), size.height.max(1));
                if let Some(paint) = self.paint.as_mut() {
                    paint.resize(self.screen.0, self.screen.1);
                }
                self.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                let t = self.start.elapsed().as_secs_f32();
                let busy = self.ocr_busy();
                if let Some(paint) = self.paint.as_mut() {
                    if !busy {
                        paint.render(t);
                    }
                }
                self.pump_persist();
            }
            WindowEvent::DroppedFile(path) => {
                self.open_dropped(path.clone());
            }
            WindowEvent::Focused(true) | WindowEvent::Occluded(false) => {
                self.request_redraw();
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods.state();
                self.sync_cursor();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let dx = position.x - self.last_pos.0;
                let dy = position.y - self.last_pos.1;
                self.last_pos = (position.x, position.y);
                if self.panning {
                    if let Some(paint) = self.paint.as_mut() {
                        paint.pan(dx as f32, dy as f32);
                        paint.sync_chrome(&self.tools);
                    }
                    self.track_viewport();
                    self.request_redraw();
                } else {
                    self.continue_ink(position.x, position.y);
                    self.sync_cursor();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let factor: f32 = match *delta {
                    MouseScrollDelta::LineDelta(_, y) => {
                        if y > 0.0 {
                            1.1
                        } else if y < 0.0 {
                            0.9
                        } else {
                            1.0
                        }
                    }
                    MouseScrollDelta::PixelDelta(p) => {
                        if p.y > 0.0 {
                            1.05
                        } else if p.y < 0.0 {
                            0.95
                        } else {
                            1.0
                        }
                    }
                };
                if (factor - 1.0).abs() > f32::EPSILON {
                    if let Some(paint) = self.paint.as_mut() {
                        paint.zoom_at(self.last_pos.0 as f32, self.last_pos.1 as f32, factor);
                    }
                    self.track_viewport();
                    self.persist_view();
                    self.request_redraw();
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match state {
                ElementState::Pressed => {
                    self.pressure = 1.0;
                    self.start_ink(self.last_pos.0, self.last_pos.1);
                }
                ElementState::Released => self.end_ink(),
            },
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Middle,
                ..
            } => {
                let was = self.panning;
                self.panning = *state == ElementState::Pressed;
                if self.panning {
                    self.typing = false;
                } else if was {
                    self.persist_view();
                }
            }
            WindowEvent::Touch(touch) => {
                self.last_pos = (touch.location.x, touch.location.y);
                if let Some(force) = touch.force {
                    self.pressure = force.normalized().clamp(0.05, 1.0);
                } else {
                    self.pressure = 1.0;
                }
                match touch.phase {
                    TouchPhase::Started => {
                        self.start_ink(touch.location.x, touch.location.y);
                    }
                    TouchPhase::Moved => {
                        self.continue_ink(touch.location.x, touch.location.y);
                    }
                    TouchPhase::Ended | TouchPhase::Cancelled => self.end_ink(),
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                #[cfg(feature = "voice")]
                {
                    let cmd = self.modifiers.super_key() || self.modifiers.control_key();
                    if !cmd
                        && !self.typing
                        && matches!(event.physical_key, PhysicalKey::Code(KeyCode::KeyV))
                    {
                        match event.state {
                            ElementState::Pressed if !event.repeat => self.voice_down(),
                            ElementState::Released => self.voice_up(),
                            _ => {}
                        }
                        return;
                    }
                }
                if event.state != ElementState::Pressed {
                    return;
                }
                if event.repeat
                    && matches!(
                        event.physical_key,
                        PhysicalKey::Code(KeyCode::KeyZ) | PhysicalKey::Code(KeyCode::KeyY)
                    )
                {
                    return;
                }
                let cmd = self.modifiers.super_key() || self.modifiers.control_key();
                let shift = self.modifiers.shift_key();
                let alt = self.modifiers.alt_key();
                if cmd {
                    match event.physical_key {
                        PhysicalKey::Code(KeyCode::Equal)
                        | PhysicalKey::Code(KeyCode::NumpadAdd) => {
                            self.bump_type_scale(1);
                            return;
                        }
                        PhysicalKey::Code(KeyCode::Minus)
                        | PhysicalKey::Code(KeyCode::NumpadSubtract) => {
                            self.bump_type_scale(-1);
                            return;
                        }
                        PhysicalKey::Code(KeyCode::Digit0)
                        | PhysicalKey::Code(KeyCode::Numpad0) => {
                            self.bump_type_scale(0);
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyS) => {
                            self.save();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyK) => {
                            self.take_checkpoint();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyR) => {
                            self.run_checks();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyE) if shift => {
                            self.export_item();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyE) => {
                            self.export_mim();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyZ) if shift => {
                            self.redo();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyZ) => {
                            self.undo();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyY) => {
                            self.redo();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyN) => {
                            self.new_page();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyD) => {
                            self.duplicate_page();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::Slash) => {
                            self.toggle_comment();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyF) => {
                            self.start_find();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyA) => {
                            self.select_all();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyC) => {
                            self.copy_sel();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyV) => {
                            self.paste();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::BracketRight) => {
                            self.indent_sel(true);
                            return;
                        }
                        PhysicalKey::Code(KeyCode::BracketLeft) => {
                            self.indent_sel(false);
                            return;
                        }
                        PhysicalKey::Code(KeyCode::Backslash) if shift => {
                            self.jump_brace(shift);
                            return;
                        }
                        _ => {}
                    }
                }
                if !self.typing
                    && !cmd
                    && self.find.is_none()
                    && event.physical_key == PhysicalKey::Code(KeyCode::Slash)
                {
                    if shift {
                        self.show_keys();
                    } else {
                        self.start_find();
                    }
                    return;
                }
                if self.handle_find(event, shift) {
                    return;
                }
                // A live canvas-text edit is modal: it eats keys until
                // Enter (commit) or Escape (drop).
                if self
                    .paint
                    .as_ref()
                    .map(|p| p.text_editing())
                    .unwrap_or(false)
                {
                    match &event.logical_key {
                        Key::Named(NamedKey::Enter) => self.finish_text_edit(),
                        Key::Named(NamedKey::Escape) => {
                            if let Some(paint) = self.paint.as_mut() {
                                paint.cancel_text();
                            }
                            self.status = "text dropped".into();
                            self.sync_status();
                        }
                        Key::Named(NamedKey::Backspace) => {
                            if let Some(paint) = self.paint.as_mut() {
                                paint.text_backspace();
                            }
                        }
                        _ => {
                            if let Some(text) = event.text.as_ref() {
                                if !text.chars().any(char::is_control) {
                                    if let Some(paint) = self.paint.as_mut() {
                                        paint.text_append(text);
                                    }
                                }
                            }
                        }
                    }
                    self.request_redraw();
                    return;
                }
                match &event.logical_key {
                    Key::Named(NamedKey::Tab) => {
                        self.typing = !self.typing;
                        self.last_gesture = None;
                        self.sync_source();
                        self.sync_status();
                        self.sync_cursor();
                        return;
                    }
                    Key::Named(NamedKey::Escape) => {
                        self.typing = false;
                        self.set_tool(tools::Tool::Paint);
                        self.select = None;
                        self.find = None;
                        self.update_walk = None;
                        self.last_gesture = None;
                        self.clear_overlays();
                        self.sync_source();
                        self.sync_cursor();
                        return;
                    }
                    _ => {}
                }
                // A pending OCR read steals Enter before draw-mode keys.
                if !self.typing
                    && self.ocr_reply.is_some()
                    && matches!(
                        event.physical_key,
                        PhysicalKey::Code(KeyCode::Enter) | PhysicalKey::Code(KeyCode::NumpadEnter)
                    )
                {
                    self.accept_ocr();
                    return;
                }
                // An update walk steals its keys before draw-mode keys.
                if self.update_walk.is_some() && !self.typing {
                    match event.physical_key {
                        PhysicalKey::Code(KeyCode::BracketLeft) => {
                            self.cycle_update_candidate(-1);
                            return;
                        }
                        PhysicalKey::Code(KeyCode::BracketRight) => {
                            self.cycle_update_candidate(1);
                            return;
                        }
                        PhysicalKey::Code(KeyCode::Enter)
                        | PhysicalKey::Code(KeyCode::NumpadEnter) => {
                            self.accept_update_step();
                            return;
                        }
                        PhysicalKey::Code(KeyCode::KeyX) => {
                            self.advance_update_step();
                            return;
                        }
                        _ => {}
                    }
                }
                if self.typing {
                    let Ok(src) = self.page.source() else { return };
                    match &event.logical_key {
                        Key::Named(NamedKey::Backspace) if alt => self.backspace_word(),
                        Key::Named(NamedKey::Backspace) => self.backspace(),
                        Key::Named(NamedKey::Delete) if alt => {
                            if self.delete_sel() {
                                self.sync_source();
                            } else {
                                let end = edit::word_right(&src, self.cursor);
                                if end > self.cursor {
                                    self.checkpoint(Gesture::Type);
                                    let _ =
                                        self.page.splice_source(self.cursor, end - self.cursor, "");
                                    self.mark_dirty();
                                    self.sync_source();
                                }
                            }
                        }
                        Key::Named(NamedKey::Delete) => self.delete_forward(),
                        Key::Named(NamedKey::Enter) => self.insert_newline(),
                        Key::Named(NamedKey::Home) => {
                            self.move_caret(edit::line_home(&src, self.cursor), shift);
                        }
                        Key::Named(NamedKey::End) => {
                            self.move_caret(edit::line_end(&src, self.cursor), shift);
                        }
                        Key::Named(NamedKey::ArrowLeft) if cmd => {
                            self.move_caret(edit::line_home(&src, self.cursor), shift);
                        }
                        Key::Named(NamedKey::ArrowRight) if cmd => {
                            self.move_caret(edit::line_end(&src, self.cursor), shift);
                        }
                        Key::Named(NamedKey::ArrowLeft) => {
                            let pos = if alt {
                                edit::word_left(&src, self.cursor)
                            } else {
                                self.cursor.saturating_sub(1)
                            };
                            self.move_caret(pos, shift);
                        }
                        Key::Named(NamedKey::ArrowRight) => {
                            let pos = if alt {
                                edit::word_right(&src, self.cursor)
                            } else {
                                let len = src.chars().count();
                                (self.cursor + 1).min(len)
                            };
                            self.move_caret(pos, shift);
                        }
                        Key::Named(NamedKey::ArrowUp) => {
                            self.move_caret(edit::move_vertical(&src, self.cursor, -1), shift);
                        }
                        Key::Named(NamedKey::ArrowDown) => {
                            self.move_caret(edit::move_vertical(&src, self.cursor, 1), shift);
                        }
                        _ => {
                            if let Some(text) = event.text.as_ref() {
                                if !text.chars().any(char::is_control) {
                                    self.insert_text(text);
                                }
                            }
                        }
                    }
                    return;
                }
                match event.physical_key {
                    PhysicalKey::Code(KeyCode::Digit1) => self.set_pen(Pen::Comment),
                    PhysicalKey::Code(KeyCode::Digit2) => self.set_pen(Pen::Code),
                    PhysicalKey::Code(KeyCode::Digit3) => self.toggle_role_layer(Pen::Comment),
                    PhysicalKey::Code(KeyCode::Digit4) => self.toggle_role_layer(Pen::Code),
                    PhysicalKey::Code(KeyCode::Digit5) if shift => self.pick_swatch(5),
                    PhysicalKey::Code(KeyCode::Digit6) if shift => self.pick_swatch(6),
                    PhysicalKey::Code(KeyCode::Digit7) if shift => self.pick_swatch(7),
                    PhysicalKey::Code(KeyCode::Digit5) => self.pick_swatch(0),
                    PhysicalKey::Code(KeyCode::Digit6) => self.pick_swatch(1),
                    PhysicalKey::Code(KeyCode::Digit7) => self.pick_swatch(2),
                    PhysicalKey::Code(KeyCode::Digit8) => self.pick_swatch(3),
                    PhysicalKey::Code(KeyCode::Digit9) => self.pick_swatch(4),
                    PhysicalKey::Code(KeyCode::Comma) => {
                        self.tools.cycle_brush(-1);
                        self.apply_tools();
                    }
                    PhysicalKey::Code(KeyCode::Period) => {
                        self.tools.cycle_brush(1);
                        self.apply_tools();
                    }
                    PhysicalKey::Code(KeyCode::Minus) => {
                        self.tools.bump_size(-1);
                        self.apply_tools();
                    }
                    PhysicalKey::Code(KeyCode::Equal) => {
                        self.tools.bump_size(1);
                        self.apply_tools();
                    }
                    PhysicalKey::Code(KeyCode::Semicolon) => {
                        self.tools.toggle_erase();
                        self.apply_tools();
                    }
                    PhysicalKey::Code(KeyCode::KeyW) => {
                        self.set_tool(if self.tools.moving() {
                            tools::Tool::Paint
                        } else {
                            tools::Tool::Move
                        });
                    }
                    PhysicalKey::Code(KeyCode::KeyF) => {
                        self.set_tool(if self.tools.tool == tools::Tool::Rect {
                            tools::Tool::Paint
                        } else {
                            tools::Tool::Rect
                        });
                    }
                    PhysicalKey::Code(KeyCode::KeyQ) if shift => self.recognize_ink(true),
                    PhysicalKey::Code(KeyCode::KeyQ) => self.recognize_ink(false),
                    PhysicalKey::Code(KeyCode::KeyK) => self.toggle_mask(),
                    PhysicalKey::Code(KeyCode::Quote) => self.add_paint_layer(),
                    PhysicalKey::Code(KeyCode::KeyO) if shift => self.cycle_paint_target(-1),
                    PhysicalKey::Code(KeyCode::KeyO) => self.cycle_paint_target(1),
                    PhysicalKey::Code(KeyCode::Digit0) => {
                        if let Some(paint) = self.paint.as_mut() {
                            paint.fit();
                        }
                        self.persist_view();
                        self.status = "fit view".into();
                        self.sync_status();
                    }
                    PhysicalKey::Code(KeyCode::KeyT) if shift => self.show_counts(),
                    PhysicalKey::Code(KeyCode::KeyT) => self.set_tool(tools::Tool::Text),
                    PhysicalKey::Code(KeyCode::Backquote) => self.toggle_lined(),
                    PhysicalKey::Code(KeyCode::KeyR) => self.rerun(),
                    PhysicalKey::Code(KeyCode::Space) => self.run_checks(),
                    PhysicalKey::Code(KeyCode::KeyL) if shift => self.show_checks(true),
                    PhysicalKey::Code(KeyCode::KeyL) => self.show_checks(false),
                    PhysicalKey::Code(KeyCode::KeyE) if shift => self.run_checks_for_item(),
                    PhysicalKey::Code(KeyCode::KeyE) => self.run_check_at_cursor(),
                    PhysicalKey::Code(KeyCode::KeyS) => self.step(),
                    PhysicalKey::Code(KeyCode::KeyH) if shift => self.publish_one(),
                    PhysicalKey::Code(KeyCode::KeyH) => {
                        self.status.clear();
                        self.publish_hashes();
                        if self.status.is_empty() {
                            self.status = "hashed functions".into();
                        }
                        self.sync_status();
                    }
                    PhysicalKey::Code(KeyCode::KeyP) if shift => self.pick_conflicts(),
                    PhysicalKey::Code(KeyCode::KeyP) => self.start_update_walk(),
                    PhysicalKey::Code(KeyCode::KeyU) => self.unbind_name(),
                    PhysicalKey::Code(KeyCode::KeyN) if shift => self.show_one_binding(),
                    PhysicalKey::Code(KeyCode::KeyN) => self.show_namespace(),
                    PhysicalKey::Code(KeyCode::KeyI) if shift => self.show_one_item(),
                    PhysicalKey::Code(KeyCode::KeyI) => self.show_items(),
                    PhysicalKey::Code(KeyCode::KeyM) if shift => self.prune_instances(),
                    PhysicalKey::Code(KeyCode::KeyM) => self.show_map(),
                    PhysicalKey::Code(KeyCode::KeyB) if shift => self.restore_blob(),
                    PhysicalKey::Code(KeyCode::KeyB) => self.show_blob(),
                    PhysicalKey::Code(KeyCode::KeyC) => self.show_callers(),
                    PhysicalKey::Code(KeyCode::KeyJ) if shift => self.jump_caller(),
                    PhysicalKey::Code(KeyCode::KeyJ) => self.jump_item(),
                    PhysicalKey::Code(KeyCode::KeyY) if shift => self.duplicate_item(),
                    PhysicalKey::Code(KeyCode::KeyY) => self.yank_item(),
                    PhysicalKey::Code(KeyCode::KeyA) => self.select_item(),
                    PhysicalKey::Code(KeyCode::KeyD) => self.show_dataflow(),
                    PhysicalKey::Code(KeyCode::KeyX) => self.clear_overlays(),
                    PhysicalKey::Code(KeyCode::F1) => self.show_keys(),
                    PhysicalKey::Code(KeyCode::F2) => self.show_checkpoints(),
                    PhysicalKey::Code(KeyCode::KeyG) if shift => self.goto_step_line(),
                    PhysicalKey::Code(KeyCode::KeyG) => self.goto_fail(),
                    PhysicalKey::Code(KeyCode::BracketLeft) => self.cycle_page(-1),
                    PhysicalKey::Code(KeyCode::BracketRight) => self.cycle_page(1),
                    PhysicalKey::Code(KeyCode::KeyZ) if shift => self.redo(),
                    PhysicalKey::Code(KeyCode::KeyZ) => self.undo(),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

fn item_ptr(item: &Item, hash: &str, src: &str) -> ItemPtr {
    ItemPtr::new(&item.name, hash, item.line(src) as i64)
        .with_span(item.start as i64, item.end as i64)
}

fn layer_name_matches(row: &str, want: &str) -> bool {
    let a = row.to_ascii_lowercase();
    let b = want.to_ascii_lowercase();
    a == b || (a == "comments" && b == "comment") || (a == "comment" && b == "comments")
}

fn save_page(page: &mut Page, path: &Path) -> Result<(), String> {
    page.save_file(path).map_err(|e| e.to_string())
}

fn pen_named(name: &str) -> Option<Pen> {
    match name.trim().to_ascii_lowercase().as_str() {
        "comment" | "comments" => Some(Pen::Comment),
        "code" => Some(Pen::Code),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host() -> Host {
        let dir =
            std::env::temp_dir().join(format!("literate-test-{}-{}", std::process::id(), line!()));
        Host::new(Page::new().unwrap(), dir.join("page.loro"), None)
    }

    /// Strokes in one pitch band mark it dirty; moving to the next band
    /// submits the finished line. Comment ink never triggers a read.
    #[test]
    fn ink_line_bands_submit_on_band_change() {
        let mut host = host();
        host.tools.lined = true;
        let code = Pen::Code.layer_id();
        host.note_ink_line(&code, 10.0, 30.0);
        host.note_ink_line(&code, 20.0, 40.0);
        assert_eq!(host.line_band, Some(0));
        assert!(host.line_dirty);
        host.note_ink_line(&code, 80.0, 100.0);
        assert_eq!(host.line_band, Some(1));
        assert!(host.line_dirty);
        host.note_ink_line(&Pen::Comment.layer_id(), 90.0, 110.0);
        assert_eq!(host.line_band, Some(1));
    }

    /// The idle pump only flushes after the pause, and leaves the line
    /// dirty (for a later retry) while another read is in flight.
    #[test]
    fn line_read_waits_for_the_pause() {
        let mut host = host();
        host.tools.lined = true;
        host.line_band = Some(2);
        host.line_dirty = true;
        host.line_idle = Instant::now();
        host.pump_line_read();
        assert_eq!(host.line_band, Some(2), "flushed too early");
        host.line_idle = Instant::now() - Duration::from_millis(tools::LINE_READ_DELAY_MS + 50);
        host.pump_line_read();
        // No OCR worker in the test build: the band is consumed, nothing
        // submitted, the point is the timing gate, not the image.
        assert_eq!(host.line_band, None);
        assert!(!host.line_dirty);
    }

    /// Lined mode off → no band tracking at all.
    #[test]
    fn unlined_paper_never_queues_a_read() {
        let mut host = host();
        host.note_ink_line(&Pen::Code.layer_id(), 10.0, 30.0);
        assert_eq!(host.line_band, None);
        assert!(!host.line_dirty);
    }

    /// `update_steps`: conflicts first, then callers of changed items,
    /// unchanged callees and callerless items add no steps.
    #[test]
    fn update_steps_conflicts_then_callers() {
        let conflicts = vec![literate_store::Binding {
            name: "square".into(),
            hashes: vec!["aaa".into(), "bbb".into()],
            owner: None,
            claims: vec![
                literate_store::namespace::Claim {
                    hash: "aaa".into(),
                    author: None,
                    valid: true,
                },
                literate_store::namespace::Claim {
                    hash: "bbb".into(),
                    author: None,
                    valid: true,
                },
            ],
        }];
        let report = literate_store::PublishReport {
            items: vec![
                literate_store::Published {
                    name: "square".into(),
                    hash: "h1".into(),
                    scoped_hash: "s1".into(),
                    changed: true,
                    callers: vec!["twice".into(), "thrice".into()],
                },
                literate_store::Published {
                    name: "untouched".into(),
                    hash: "h2".into(),
                    scoped_hash: "s2".into(),
                    changed: false,
                    callers: vec!["twice".into()],
                },
            ],
            refused: vec![],
            conflicts: vec![],
        };
        let steps = update_steps(conflicts, Some(&report));
        assert_eq!(steps.len(), 3);
        assert!(matches!(steps[0], UpdateStep::Conflict { .. }));
        assert!(matches!(
            steps[1],
            UpdateStep::Caller { ref name, .. } if name == "twice"
        ));
        assert!(matches!(
            steps[2],
            UpdateStep::Caller { ref name, .. } if name == "thrice"
        ));
        assert!(update_steps(vec![], Some(&report)).len() == 2);
        assert!(update_steps(vec![], None).is_empty());
    }

    /// The walk end to end: pick a conflict hash with `[`/`]` + Enter,
    /// then accepting the caller step re-runs its `check`s. (Names
    /// are fresh, `square`/`live` are already bound from DEFAULT_SOURCE.)
    #[test]
    fn update_walk_resolves_and_rechecks() {
        let mut host = host();
        host.page
            .splice_source(
                0,
                0,
                "fn quad(n: int) -> int { n * n }\n\n\
                 fn twice(n: int) -> int { quad(quad(n)) }\n\n\
                 check twice(2) == 16\n",
            )
            .unwrap();
        host.sidecars.ns.bind("quad", "aaa").unwrap();
        host.sidecars.ns.bind("quad", "bbb").unwrap();
        host.last_publish = Some(literate_store::PublishReport {
            items: vec![literate_store::Published {
                name: "quad".into(),
                hash: "h1".into(),
                scoped_hash: "s1".into(),
                changed: true,
                callers: vec!["twice".into()],
            }],
            refused: vec![],
            conflicts: vec![],
        });
        host.start_update_walk();
        assert_eq!(host.update_walk.as_ref().unwrap().steps.len(), 2);
        host.cycle_update_candidate(1);
        host.accept_update_step();
        assert_eq!(
            host.sidecars.ns.binding("quad").unwrap().current(),
            Some("bbb")
        );
        host.accept_update_step();
        assert!(host.update_walk.is_none());
    }
}
