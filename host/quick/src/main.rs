//! Nina Quick — a Mac-native capture launcher.
//!
//! Option-Space summons one small GPUI surface. Enter captures into a
//! user-selected Nina page, command words act on Nina targets, and Escape
//! puts the surface away. Page writes go through a real `literate-thin`
//! body attached to the local devnet hub.

mod attach;
mod bridge;
mod cmd;
mod config;
mod feed;
mod focus;
mod install;
mod journal;
mod latency_page;
use memex_mac as memexwin;
mod orca_route;
mod hotkeys;
mod pagewin;
mod panel;
mod reply;
mod timing;
mod vtheme;

use attach::{PendingFile, DOWNLOAD_SUGGESTION_WINDOW, MAX_ATTACHMENT_BYTES};
use base64::Engine as _;
use bridge::{Hub, Thin};
use cmd::Command;
use config::{QuickConfig, CONFIG_HEADING, CONFIG_PAGE};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};
use gpui_kit::component::{
    button::Button,
    input::{InputEvent, Textarea, TextareaState},
    scroll::ScrollableElement as _,
    v_flex, ActiveTheme as _, Root, Sizable as _,
};
use gpui_kit::{
    div, prelude::FluentBuilder as _, px, size, ActivationPolicy, AppContext as _, Context, Entity,
    FocusHandle, InteractiveElement as _, StatefulInteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions,
    Render, SharedString, Styled as _, Subscription, Window, WindowBounds, WindowDecorations,
    WindowKind, WindowOptions,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read as _, Write as _};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const DEFAULT_PORT: u16 = 4464;
const NEEDS_IDENTITY: &str = "nina-quick-needs-identity";
const CONFIG_REFRESH: Duration = Duration::from_secs(10);
const COMMAND_PLACEHOLDER: &str = "Type a command — ⇥ Tab writes a note";
const NOTE_PLACEHOLDER: &str = "Write a note — Enter sends it · Esc back to commands";

/// What Enter does with the composer's text. Commands come first; a note
/// is a separate, explicit act (Tab, `note`, or Enter on "write as note").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Compose { Command, Note }

type ThinSlot = Arc<Mutex<Option<Result<Arc<Thin>, SharedString>>>>;

struct Args {
    thin: PathBuf,
    hub: PathBuf,
    state: PathBuf,
    port: u16,
    person: String,
    person_id: Option<String>,
    keycard_file: Option<PathBuf>,
    shot_dir: Option<PathBuf>,
    web: Option<String>,
    allow_become: bool,
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn truthy(text: Option<String>) -> bool {
    text.is_some_and(|v| matches!(v.as_str(), "1" | "true" | "yes" | "on"))
}

fn parse_args() -> Args {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        eprintln!("nina-quick [--thin <literate-thin path>] [--hub <hub.json>] [--state <thin-state.json>] [--port n] [--person name] [--person-id rosterhex] [--keycard-file path] [--web base-url] [--become] [--shot-dir path]\nnina-quick install|update --thin <literate-thin path> [--keeper <literate-keeper path>] [--relay-bin <iroh-relay path>] | uninstall | status\n\nOption-Space summons capture. Enter captures; Shift-Enter makes a newline; Escape hides. Commands include fs/full/fullscreen, summon, capture-page, attach, config, retry, capture, and help.");
        std::process::exit(0);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    Args {
        thin: arg_value(&args, "--thin")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("LITERATE_THIN").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("literate-thin")),
        hub: arg_value(&args, "--hub")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("NINA_QUICK_HUB").map(PathBuf::from))
            .or_else(Hub::default_path)
            .unwrap_or_else(|| home.join(".devnet-hub").join("hub.json")),
        state: arg_value(&args, "--state")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("NINA_QUICK_STATE").map(PathBuf::from))
            .unwrap_or_else(|| home.join(".nina").join("quick-thin-state.json")),
        port: arg_value(&args, "--port")
            .and_then(|p| p.parse().ok())
            .or_else(|| {
                std::env::var("NINA_QUICK_PORT")
                    .ok()
                    .and_then(|p| p.parse().ok())
            })
            .unwrap_or(DEFAULT_PORT),
        person: arg_value(&args, "--person")
            .or_else(|| std::env::var("NINA_QUICK_PERSON").ok())
            .unwrap_or_else(|| "macnative".into()),
        person_id: arg_value(&args, "--person-id")
            .or_else(|| std::env::var("NINA_QUICK_PERSON_ID").ok()),
        keycard_file: arg_value(&args, "--keycard-file")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("NINA_QUICK_KEYCARD").map(PathBuf::from)),
        shot_dir: arg_value(&args, "--shot-dir")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("NINA_QUICK_SHOT_DIR").map(PathBuf::from)),
        web: arg_value(&args, "--web").or_else(|| std::env::var("NINA_QUICK_WEB").ok()),
        allow_become: args.iter().any(|a| a == "--become")
            || truthy(std::env::var("NINA_QUICK_BECOME").ok()),
    }
}

/// Everything needed to (re)start or re-attach the thin client. Kept in the
/// view so a failed boot can be retried on a later summon instead of
/// freezing the surface on the first attempt's error.
#[derive(Clone)]
struct ThinBoot {
    thin: PathBuf,
    hub: PathBuf,
    state: PathBuf,
    port: u16,
    person: String,
}

fn boot_thin(boot: &ThinBoot) -> ThinSlot {
    let slot: ThinSlot = Arc::new(Mutex::new(None));
    let out = slot.clone();
    let boot = boot.clone();
    std::thread::spawn(move || {
        let result = Hub::ensure(&boot.hub, &boot.thin)
            .and_then(|hub| Thin::start(&hub, &boot.thin, &boot.state, boot.port, &boot.person))
            .map(Arc::new)
            .map_err(SharedString::from);
        *out.lock().unwrap() = Some(result);
    });
    slot
}

fn local_relay(relay: &str) -> bool {
    relay.contains("localhost") || relay.contains("127.0.0.1") || relay.contains("[::1]")
}

fn web_base(args: &Args) -> String {
    if let Some(web) = &args.web {
        return web.clone();
    }
    let local = Hub::load(&args.hub)
        .map(|hub| local_relay(&hub.relay))
        .unwrap_or(false);
    if local {
        "http://localhost:5173/".into()
    } else {
        "https://nina.family/".into()
    }
}

#[cfg(unix)]
fn single_instance() -> Result<Option<std::fs::File>, String> {
    use std::os::unix::io::AsRawFd;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set".to_string())?;
    let dir = home.join(".nina");
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let path = dir.join("quick-instance.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        Ok(Some(file))
    } else {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
            Ok(None)
        } else {
            Err(format!("flock {}: {err}", path.display()))
        }
    }
}

#[cfg(not(unix))]
fn single_instance() -> Result<Option<std::fs::File>, String> {
    Ok(None)
}

fn capture_file_command() -> Option<Result<(PathBuf, String, String), String>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_none_or(|a| a != "capture-file") {
        return None;
    }
    let file = arg_value(&args, "--file").map(PathBuf::from);
    let text = arg_value(&args, "--text").unwrap_or_default();
    let page = arg_value(&args, "--page").unwrap_or_else(|| "quick-attach-proof".into());
    Some(file.map(|file| (file, text, page)).ok_or_else(|| {
        "usage: nina-quick capture-file --file PATH [--text TEXT] [--page PAGE]".to_string()
    }))
}

/// Non-interactive proof entry point: the same `send_capture` path the
/// panel uses, with the file passed as an explicit user choice. It prints
/// the ids and blob token a second thin can verify through the keeper.
fn run_capture_file(
    args: &Args,
    file: PathBuf,
    text: String,
    page: String,
) -> Result<Value, String> {
    let hub = Hub::ensure(&args.hub, &args.thin)?;
    let thin = Thin::start(&hub, &args.thin, &args.state, args.port, &args.person)?;
    // Identity recovery uses the same keycard escrow rules as the panel.
    let boot = bootstrap_payload(
        &thin,
        &args.person,
        args.person_id.clone(),
        effective_keycard_file(args),
        args.allow_become,
    )?;
    thin.op("create", json!({"name": page.clone()}))?;
    let file = PendingFile::from_path(file)?;
    let sent = send_capture(
        &thin,
        &page,
        &text,
        &uuid::Uuid::now_v7().to_string(),
        Some(&file),
        boot.config.remote_file_trust,
        &mut timing::Stages::default(),
    )?;
    Ok(json!({
        "ok": true,
        "page": page,
        "capture": sent.receipt.get("id").and_then(Value::as_str),
        "file": sent.file_id,
        "token": sent.file_token,
        "name": sent.file_name,
        "bytes": sent.file_bytes,
        "insertMs": sent.insert_ms,
    }))
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("timings") {
        if std::env::args().any(|a| a == "--publish") {
            let result = orca_route::directory().and_then(|dir| {
                let thin = bridge::Thin::attach(latency_page::thin_port())
                    .ok_or_else(|| format!("no thin answers on port {}", latency_page::thin_port()))?;
                latency_page::publish(&dir, &thin)
            });
            match result {
                Ok(n) => { println!("published {n} rows to {}", latency_page::PAGE); return; }
                Err(error) => { eprintln!("nina-quick: {error}"); std::process::exit(1); }
            }
        }
        if let Err(error) = timing::print_latest() { eprintln!("nina-quick: {error}"); std::process::exit(1); }
        if !std::env::args().any(|a| a == "--json") {
            if let Some(trace) = std::env::var_os("HOME").and_then(|h| timing::load(&PathBuf::from(h).join(".nina/quick-last-capture.json"))) {
                reply::print_for(&trace.key);
            }
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--orca-router") {
        if let Err(error) = orca_route::run() {
            eprintln!("nina-quick router: {error}");
            std::process::exit(1);
        }
        return;
    }
    if let Some((command, thin, keeper, relay)) = install::take_command() {
        match install::run_command(&command, thin, keeper, relay) {
            Ok(text) => {
                println!("{text}");
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("nina-quick {command}: {e}");
                std::process::exit(1);
            }
        }
    }

    if let Some(command) = capture_file_command() {
        let args = parse_args();
        let result =
            command.and_then(|(file, text, page)| run_capture_file(&args, file, text, page));
        match result {
            Ok(out) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&out).unwrap_or_else(|_| out.to_string())
                );
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("nina-quick capture-file: {e}");
                std::process::exit(1);
            }
        }
    }

    let _instance = match single_instance() {
        Ok(Some(file)) => file,
        Ok(None) => {
            eprintln!("nina-quick: another Nina Quick instance already runs; leaving it in charge");
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("nina-quick: instance lock: {e}");
            std::process::exit(1);
        }
    };

    let args = parse_args();
    let boot = ThinBoot {
        thin: args.thin.clone(),
        hub: args.hub.clone(),
        state: args.state.clone(),
        port: args.port,
        person: args.person.clone(),
    };
    let thin_slot = boot_thin(&boot);
    let web_base = web_base(&args);

    let app = gpui_kit::application().with_assets(gpui_kit::assets::Assets);
    app.run(move |cx| {
        gpui_kit::init(cx);
        vtheme::install(cx);
        cx.set_activation_policy(ActivationPolicy::Accessory);
        let manager = match GlobalHotKeyManager::new() {
            Ok(m) => m,
            Err(e) => {
                eprintln!("nina-quick: global hotkey manager: {e}");
                std::process::exit(1);
            }
        };
        let hotkey = hotkeys::summon();
        if no_global_hotkeys() {
            eprintln!("nina-quick: NINA_QUICK_NO_HOTKEY: no global Option-Space or Escape for this evidence run");
        } else if let Err(e) = manager.register(hotkey) {
            // An evidence run opens its surface directly, so it can run
            // beside the user's installed Quick, which holds the chord.
            if std::env::var_os("NINA_QUICK_SHOW").is_none() {
                eprintln!("nina-quick: Option-Space is not available: {e}");
                std::process::exit(1);
            }
            eprintln!("nina-quick: Option-Space is held by another Quick; evidence run continues without it");
        } else {
            mark_hotkey_ready();
        }
        // The manager must outlive the registration. Leaking one per process
        // is intentional: the hotkey is the process's reason to exist.
        let manager: &'static GlobalHotKeyManager = Box::leak(Box::new(manager));

        // Evidence runs may open the surface directly; production launchd and
        // manual use still keep it hidden until the global hotkey summons it.
        let show_for_evidence = std::env::var_os("NINA_QUICK_SHOW").is_some();
        let options = WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::centered(size(px(720.), px(430.)), cx)),
            window_decorations: Some(WindowDecorations::Client),
            kind: WindowKind::PopUp,
            focus: false,
            show: show_for_evidence,
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        };
        let slot = thin_slot.clone();
        let view_boot = boot.clone();
        let args_person = args.person.clone();
        let args_person_id = args.person_id.clone();
        let args_keycard = effective_keycard_file(&args);
        let args_allow_become = args.allow_become;
        let args_shot_dir = args.shot_dir.clone();
        let args_web = web_base.clone();
        let args_queue = queue_path(&args);
        cx.spawn(async move |cx| {
            cx.open_window(options, |window, cx| {
                let view = cx.new(|cx| {
                    CaptureView::new(
                        slot,
                        view_boot.clone(),
                        args_person.clone(),
                        args_person_id.clone(),
                        args_keycard.clone(),
                        args_allow_become,
                        args_shot_dir.clone(),
                        args_web.clone(),
                        args_queue.clone(),
                        manager,
                        window,
                        cx,
                    )
                });
                if show_for_evidence {
                    view.update(cx, |this, cx| this.present_for_evidence(window, cx));
                } else {
                    view.update(cx, |this, cx| this.schedule_render_copy(window, cx));
                }
                cx.new(|cx| {
                    Root::new(view, window, cx)
                        .bordered(false)
                        .bg(cx.theme().background)
                })
            })
            .expect("open quick capture window");
        })
        .detach();
    });
}

#[derive(Clone)]
struct SummonData {
    target: String,
    title: String,
    lines: Vec<String>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct QueuedCapture {
    #[serde(default, deserialize_with = "capture_key")]
    pub idempotency_key: String,
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub orca_target: Option<String>,
    #[serde(default)]
    pub stages: timing::Stages,
    pub text: String,
    pub attachment: Option<PendingFile>,
    pub remote_file_trust: bool,
}

fn capture_key<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let value = <Value as serde::Deserialize>::deserialize(d)?;
    Ok(value.as_str().filter(|s| uuid::Uuid::parse_str(s).is_ok())
        .unwrap_or_default().to_string())
}

struct BootData {
    config: QuickConfig,
    summon: SummonData,
}

/// Terminal states belong to the attempt that produced them. When the
/// surface opens again they are stale: an old capture failure is not the
/// current status, so the opening shows the honest in-flight state instead.
/// Returns `None` for in-flight states that are still true right now.
fn fresh_open_state(state: &CaptureState, page_ready: bool) -> Option<CaptureState> {
    match state {
        CaptureState::Error(_) | CaptureState::Info(_) | CaptureState::Captured(_) => Some(
            if page_ready {
                CaptureState::Ready
            } else {
                CaptureState::Connecting
            },
        ),
        _ => None,
    }
}

enum CaptureState {
    Connecting,
    NeedsIdentity,
    RecoveringIdentity,
    Ready,
    Capturing,
    Error(SharedString),
    Attaching,
    Captured(SharedString),
    Info(SharedString),
}

struct CaptureView {
    thin_slot: ThinSlot,
    boot: ThinBoot,
    person: String,
    person_id: Option<String>,
    keycard_file: Option<PathBuf>,
    allow_become: bool,
    shot_dir: Option<PathBuf>,
    web_base: String,
    thin: Option<Arc<Thin>>,
    input: Entity<TextareaState>,
    state: CaptureState,
    config: QuickConfig,
    page_ready: bool,
    preparing_page: bool,
    refreshing: bool,
    last_refresh: Option<Instant>,
    pending_captures: VecDeque<QueuedCapture>,
    queue_path: PathBuf,
    capture_in_flight: bool,
    file_picker_open: bool,
    hotkeys: &'static GlobalHotKeyManager,
    escape_scope: hotkeys::EscapeScope,
    attachment: Option<PendingFile>,
    download_suggestion: Option<PendingFile>,
    download_scan: u64,
    summon_visible: bool,
    summon_data: Option<SummonData>,
    last_capture: Option<SummonData>,
    last_trace: Option<timing::Trace>,
    panel_opened_ms: Option<u128>,
    last_timing_refresh: Option<Instant>,
    focus: FocusHandle,
    opened_at: Option<Instant>,
    process_started: Instant,
    warm_open_ms: Option<u128>,
    sync_ready_ms: Option<u128>,
    tab: panel::Tab,
    compose: Compose,
    /// The highlighted row of the command list.
    selected: usize,
    page_window: Option<pagewin::PageWindow>,
    /// Feed rows opened to their whole text.
    expanded: HashSet<String>,
    feed: Option<feed::Feed>,
    /// Capture card id to its capture key and local stage table.
    outbox: HashMap<String, (String, timing::Stages)>,
    feed_loading: bool,
    feed_dirty: bool,
    last_feed_refresh: Option<Instant>,
    /// The reply inbox's state when the feed was last read.
    replies_stamp: u64,
    /// Replies unread when this opening saw them: highlighted, and counted
    /// on the rail, until the panel hides.
    fresh_replies: HashSet<String>,
    /// Cards whose first visible frame is already recorded.
    measured: HashSet<String>,
    _subscriptions: Vec<Subscription>,
}

impl CaptureView {
    fn new(
        thin_slot: ThinSlot,
        boot: ThinBoot,
        person: String,
        person_id: Option<String>,
        keycard_file: Option<PathBuf>,
        allow_become: bool,
        shot_dir: Option<PathBuf>,
        web_base: String,
        queue_path: PathBuf,
        hotkeys: &'static GlobalHotKeyManager,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        window.set_window_title("Nina Quick");
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 4)
                .submit_on_enter(true)
                .placeholder(COMMAND_PLACEHOLDER)
        });
        let mut subscriptions = Vec::new();
        subscriptions.push(
            cx.subscribe_in(
                &input,
                window,
                |this, input, event, window, cx| match event {
                    InputEvent::PressEnter { shift: false, .. } => {
                        let text = input.read(cx).value().to_string();
                        this.capture(text, window, cx);
                    }
                    InputEvent::Change => { this.selected = 0; cx.notify() }
                    _ => {}
                },
            ),
        );

        let weak = cx.weak_entity();
        subscriptions.push(
            window.observe_window_visibility(move |visibility, window, cx| {
                if visibility.is_visible() {
                    _ = weak.update(cx, |this, cx| {
                        if let Some(started) = this.opened_at.take() {
                            let ms = started.elapsed().as_millis();
                            this.warm_open_ms = Some(ms);
                            logline(&format!("summon-visible-ms={ms}"));
                        }
                        this.schedule_render_copy(window, cx);
                    });
                } else {
                    _ = weak.update(cx, |this, _cx| {
                        this.summon_visible = false;
                        this.summon_data = None;
                        this.end_session();
                    });
                }
            }),
        );

        // Click outside dismisses, as in Raycast: when the panel loses key
        // status to another window, it hides. The file picker is a sheet of
        // this panel and keeps it open.
        // Click outside dismisses, as in Raycast. Only a click: a window
        // that takes key status by itself (a dictation overlay, an input
        // method's candidates) must not hide the field it is about to type
        // into (`focus::dismiss_on_blur`).
        // Light by default, dark when the Mac is dark: the panel follows a
        // switch while it runs, as the web editor does.
        subscriptions.push(cx.observe_window_appearance(window, |_, window, cx| {
            vtheme::follow(window.appearance(), cx);
        }));
        subscriptions.push(cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() || !window_visible(window) { return; }
            if focus::dismiss_on_blur(focus::mouse_down(), this.file_picker_open) {
                logline("blur-dismiss");
                this.hide(window, cx);
            } else {
                logline(&format!("blur-kept front={}", focus::frontmost().1));
            }
        }));

        // The window never dies when hidden, so this cheap poll is also the
        // global-hotkey pump. Carbon delivers to the process event loop;
        // crossbeam hands the event to this view.
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(25))
                .await;
            let events: Vec<_> = GlobalHotKeyEvent::receiver().try_iter().collect();
            _ = this.update_in(cx, |this, window, cx| {
                for event in events {
                    let enabled = this.escape_scope.registered && window_visible(window) && !this.file_picker_open;
                    match hotkeys::action(&event, enabled) {
                        hotkeys::Action::Summon => this.summon(window, cx),
                        hotkeys::Action::Hide => this.hide(window, cx),
                        hotkeys::Action::Ignore => {}
                    }
                }
                this.sync_escape(window_visible(window) && !this.file_picker_open, cx);
                this.refresh_timing_metadata(visible_frame(window), cx);
                if window_visible(window) { this.poll_feed(window, cx); }
                if this.last_trace.as_ref().is_some_and(|trace| trace.stages.user_visible_render_ms.is_none())
                    && this.last_capture.is_some() && this.summon_data.is_none() && visible_frame(window) { cx.notify(); }
                this.poll_thin(window, cx);
                memexwin::settle_activation();
            });
        })
        .detach();

        let focus = cx.focus_handle();
        let last_trace = timing::load(&timing::path(&queue_path));
        Self {
            thin_slot,
            boot,
            person,
            person_id,
            keycard_file,
            allow_become,
            shot_dir,
            web_base,
            thin: None,
            input,
            state: CaptureState::Connecting,
            config: QuickConfig::default(),
            page_ready: false,
            preparing_page: false,
            refreshing: false,
            last_refresh: None,
            pending_captures: journal::load(&queue_path),
            queue_path,
            capture_in_flight: false,
            file_picker_open: false,
            hotkeys,
            escape_scope: hotkeys::EscapeScope::default(),
            attachment: None,
            download_suggestion: None,
            download_scan: 0,
            summon_visible: false,
            summon_data: None,
            last_capture: None,
            last_trace,
            panel_opened_ms: None,
            last_timing_refresh: None,
            focus,
            opened_at: None,
            process_started: Instant::now(),
            warm_open_ms: None,
            sync_ready_ms: None,
            tab: panel::Tab::Chat,
            compose: Compose::Command,
            selected: 0,
            page_window: None,
            expanded: HashSet::new(),
            feed: None,
            outbox: HashMap::new(),
            feed_loading: false,
            feed_dirty: false,
            last_feed_refresh: None,
            replies_stamp: 0,
            fresh_replies: HashSet::new(),
            measured: HashSet::new(),
            _subscriptions: subscriptions,
        }
    }

    fn poll_thin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.thin.is_some() || matches!(self.state, CaptureState::Error(_)) {
            return;
        }
        let ready = self.thin_slot.lock().unwrap().as_ref().cloned();
        match ready {
            Some(Ok(thin)) => {
                self.thin = Some(thin);
                self.state = CaptureState::Ready;
                self.sync_ready_ms = Some(self.process_started.elapsed().as_millis());
                logline(&format!(
                    "sync-ready-ms={}",
                    self.process_started.elapsed().as_millis()
                ));
                self.prepare_page(window, cx);
            }
            Some(Err(e)) => self.state = CaptureState::Error(e),
            None => {}
        }
        cx.notify();
    }

    fn prepare_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preparing_page || self.page_ready {
            return;
        }
        let Some(thin) = self.thin.clone() else {
            return;
        };
        self.preparing_page = true;
        let person = self.person.clone();
        let person_id = self.person_id.clone();
        let keycard_file = self.keycard_file.clone();
        let allow_become = self.allow_become;
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    bootstrap_payload(&thin, &person, person_id, keycard_file, allow_become)
                })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                this.preparing_page = false;
                match result {
                    Ok(boot) => {
                        this.apply_boot(boot, window, cx);
                    }
                    Err(e) if e == NEEDS_IDENTITY => this.enter_needs_identity(window, cx),
                    Err(e) => this.state = CaptureState::Error(e.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn restore_last_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.last_capture.is_some() { return; }
        let (Some(trace), Some(thin)) = (self.last_trace.clone(), self.thin.clone()) else { return; };
        cx.spawn_in(window, async move |this, cx| {
            let key = trace.key.clone();
            let result = cx.background_executor().spawn(async move {
                let page = thin.op("readpage", json!({"page": trace.page, "ids": trace.card, "mode": "full"}))?;
                capture_proof(&page, &trace.page, &trace.card)
            }).await;
            _ = this.update_in(cx, |this, _window, cx| {
                if this.last_trace.as_ref().is_some_and(|trace| trace.key == key) && this.last_capture.is_none() {
                    if let Ok(proof) = result { this.last_capture = Some(proof); cx.notify(); }
                }
            });
        }).detach();
    }

    fn apply_boot(&mut self, boot: BootData, window: &mut Window, cx: &mut Context<Self>) {
        self.config = boot.config;
        self.summon_data = if self.summon_visible {
            Some(boot.summon)
        } else {
            None
        };
        self.page_ready = true;
        self.restore_last_preview(window, cx);
        self.refresh_feed(window, cx, false);
        self.last_refresh = Some(Instant::now());
        self.set_capture_placeholder(window, cx);
        self.schedule_render_copy(window, cx);
        if !self.pending_captures.is_empty() && !self.capture_in_flight {
            self.start_next_capture(window, cx);
        } else if matches!(
            self.state,
            CaptureState::Connecting
                | CaptureState::RecoveringIdentity
                | CaptureState::NeedsIdentity
        ) {
            self.state = CaptureState::Ready;
        }
    }

    fn enter_needs_identity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state = CaptureState::NeedsIdentity;
        self.input.update(cx, |input, cx| {
            input.set_placeholder("Paste your keycard link, or type: new Ada", window, cx);
        });
    }

    fn set_capture_placeholder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = if self.compose == Compose::Note { NOTE_PLACEHOLDER } else { COMMAND_PLACEHOLDER };
        self.input.update(cx, |input, cx| {
            input.set_placeholder(text, window, cx);
        });
    }

    fn set_compose(&mut self, compose: Compose, window: &mut Window, cx: &mut Context<Self>) {
        self.compose = compose;
        self.selected = 0;
        self.set_capture_placeholder(window, cx);
        cx.notify();
    }

    fn recover_identity(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thin) = self.thin.clone() else {
            self.state = CaptureState::Error("the sync client is still starting".into());
            cx.notify();
            return;
        };
        let submission = keycard_submission(&text);
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.state = CaptureState::RecoveringIdentity;
        cx.notify();
        let person_id = self.person_id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(name) = submission.strip_prefix("new ") {
                        let name = name.trim();
                        if name.is_empty() {
                            return Err("new needs a name, for example: new Ada".into());
                        }
                        thin.op("self", json!({"op":"become","name":name}))?;
                    } else {
                        recover_keycard(&thin, &submission, person_id)?;
                    }
                    if let Err(e) = ensure_identity_escrow(&thin) {
                        logline(&format!("identity-escrow-error={e}"));
                    }
                    load_boot(&thin)
                })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(boot) => {
                        logline("identity-ready");
                        this.apply_boot(boot, window, cx);
                        this.state = if this.pending_captures.is_empty() {
                            CaptureState::Info("identity recovered — Nina Quick is yours".into())
                        } else {
                            CaptureState::Capturing
                        };
                    }
                    Err(e) => {
                        this.state = CaptureState::Error(e.into());
                        this.enter_error_keep_identity(window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn enter_error_keep_identity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.state, CaptureState::Error(_)) && !self.page_ready {
            self.input.update(cx, |input, cx| {
                input.set_placeholder("Paste your keycard link, or type: new Ada", window, cx);
            });
        }
    }

    fn refresh_nina(&mut self, window: &mut Window, cx: &mut Context<Self>, force: bool) {
        if self.refreshing || self.preparing_page || !self.page_ready {
            return;
        }
        if !force
            && self
                .last_refresh
                .is_some_and(|at| at.elapsed() < CONFIG_REFRESH)
        {
            return;
        }
        let Some(thin) = self.thin.clone() else {
            return;
        };
        self.refreshing = true;
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { load_boot(&thin) })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                this.refreshing = false;
                match result {
                    Ok(boot) => this.apply_boot(boot, window, cx),
                    Err(e) => this.state = CaptureState::Error(e.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(feature = "render-evidence")]
    fn schedule_render_copy(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = self.shot_dir.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            _ = this.update_in(cx, |_, window, _cx| {
                if std::fs::create_dir_all(&dir).is_err() {
                    return;
                }
                match window.render_to_image() {
                    Ok(image) => {
                        let stamp = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis())
                            .unwrap_or(0);
                        let path = dir.join(format!("quick-shot-{stamp}.png"));
                        match image.save(&path) {
                            Ok(()) => logline(&format!("render-shot={}", path.display())),
                            Err(e) => logline(&format!("render-shot-error={e}")),
                        }
                    }
                    Err(e) => logline(&format!("render-shot-error={e}")),
                }
            });
        })
        .detach();
    }

    #[cfg(not(feature = "render-evidence"))]
    fn schedule_render_copy(&self, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// Open the real surface for render evidence without activating the app
    /// or stealing keyboard focus. This exercises the same boot, refresh, and
    /// Downloads-scan paths as a hotkey summon, but not input delivery.
    fn present_for_evidence(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_fresh(window, cx);
        // `NINA_QUICK_OPEN_MEMEX=1` (or `=<page>`): open the full Memex
        // window a moment after the panel, by the same path as ⌘⏎.
        if let Some(value) = std::env::var("NINA_QUICK_OPEN_MEMEX").ok().filter(|v| !v.is_empty()) {
            let page = (value != "1").then_some(value);
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(1500)).await;
                _ = this.update_in(cx, |this, window, cx| this.open_memex(page, window, cx));
            })
            .detach();
        }
        // `NINA_QUICK_A11Y_PROBE=1`: what a dictation app is told, asked the
        // way it asks (first query cold), then again after the tree settled.
        if std::env::var_os("NINA_QUICK_A11Y_PROBE").is_some() {
            let input = self.input.clone();
            // Key, as the real panel is when someone dictates into it.
            window.activate_window();
            input.update(cx, |input, cx| input.focus(window, cx));
            cx.spawn_in(window, async move |_, cx| {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                _ = cx.update(|window, cx| {
                    let cold = focus::a11y_focus(ns_window_of(window));
                    logline(&format!("a11y-probe key={} cold=[{cold}] text_target={}", window.is_window_active(), focus::is_text_target(&cold)));
                    let _ = cx;
                });
                cx.background_executor().timer(Duration::from_millis(400)).await;
                _ = cx.update(|window, cx| {
                    let warm = focus::a11y_focus(ns_window_of(window));
                    logline(&format!("a11y-probe warm=[{warm}] text_target={}", focus::is_text_target(&warm)));
                    logline(&format!("a11y-probe tree={}", focus::a11y_tree(ns_window_of(window))));
                    cx.quit();
                });
            }).detach();
        }
    }

    /// A summon is a new attempt. Errors, receipts, and info messages left
    /// over from earlier attempts are stale the moment the surface opens, so
    /// they are replaced by the honest in-flight state; a failed thin boot is
    /// retried once more instead of being replayed as current status. The
    /// summoned Nina target is shown by default so the surface is a doorway
    /// to recent and pending items, not only a text box.
    fn open_fresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.opened_at = Some(Instant::now());
        self.panel_opened_ms = Some(timing::now_ms());
        if let Some(trace) = &mut self.last_trace {
            if trace.stages.user_visible_render_ms.is_none() && trace.stages.preview_requested_ms.is_none() {
                trace.stages.preview_requested_ms = Some(timing::now_ms());
                self.persist_trace();
            }
        }
        self.summon_visible = self.last_capture.is_none() && self.last_trace.is_none();
        if !self.summon_visible { self.summon_data = None; }
        if let Some(state) = fresh_open_state(&self.state, self.page_ready) {
            self.state = state;
        }
        self.ensure_boot_running();
        if self.page_ready {
            self.refresh_nina(window, cx, false);
        } else {
            self.prepare_page(window, cx);
        }
        self.refresh_download_suggestion(window, cx);
        self.refresh_feed(window, cx, true);
        cx.notify();
    }

    /// When the sync client has not started because the boot itself failed,
    /// start it again. `Thin::start` attaches to a daemon already answering
    /// on the port, so a retry never doubles a live thin.
    fn ensure_boot_running(&mut self) {
        let failed = matches!(self.thin_slot.lock().unwrap().as_ref(), Some(Err(_)));
        if self.thin.is_none() && failed {
            self.thin_slot = boot_thin(&self.boot);
        }
    }

    fn summon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Quick must be the frontmost app, not only the key window: a
        // dictation app types into the frontmost app's focused field.
        focus::activate_app();
        window.activate_window();
        // Wake the accessibility tree now, so a dictation app that asks
        // for the focused field sees the text area, not gpui's cold
        // window-only tree (`focus::a11y_focus`).
        let cold = focus::a11y_focus(ns_window_of(window));
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            _ = cx.update(|window, _| {
                let (mine, name) = focus::frontmost();
                let warm = focus::a11y_focus(ns_window_of(window));
                logline(&format!("summon-front self={mine} front={name} a11y-cold=[{cold}] a11y-warm=[{warm}]"));
            });
        }).detach();
        let input = self.input.clone();
        window.defer(cx, move |window, cx| {
            input.update(cx, |input, cx| input.focus(window, cx));
        });
        self.open_fresh(window, cx);
    }

    fn capture(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() && self.attachment.is_none() {
            return;
        }
        if matches!(self.state, CaptureState::NeedsIdentity)
            || (!self.page_ready
                && matches!(self.state, CaptureState::Error(_))
                && looks_like_identity(&trimmed))
        {
            self.recover_identity(trimmed, window, cx);
            return;
        }
        if self.compose == Compose::Note || (trimmed.is_empty() && self.attachment.is_some()) {
            self.accept_capture(trimmed, window, cx);
            return;
        }
        // Row 0 is "Write as a note" when the input names no command
        // exactly; the near misses follow and run only when chosen.
        let list = cmd::matches(&trimmed);
        let note_row = cmd::note_first(&list) as usize;
        let pick = self.selected.min(list.len() + note_row - 1);
        if pick >= note_row {
            if let Some(command) = list.get(pick - note_row).and_then(|row| cmd::parse_command(&row.line)) {
                self.execute_command(command, window, cx);
            }
            return;
        }
        // "Write as a note" is the only row: nothing else could be meant,
        // so this Enter sends it. With near misses listed, the row only
        // moves to note mode, and the next Enter sends.
        if list.is_empty() {
            self.accept_capture(trimmed, window, cx);
            return;
        }
        self.set_compose(Compose::Note, window, cx);
        self.state = CaptureState::Info("no command by that name — it is a note now; Enter sends it, Esc goes back".into());
        cx.notify();
    }

    fn accept_capture(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        // Taking the file here is the explicit confirmation boundary: the
        // panel may stat and display files locally, but nothing about one
        // enters a Nina write before this capture is accepted.
        let attachment = self.attachment.take();
        self.pending_captures.push_back(QueuedCapture {
            idempotency_key: uuid::Uuid::now_v7().to_string(),
            page: Some(self.config.capture_page.clone()),
            orca_target: self.config.orca_target.clone(),
            stages: timing::Stages { typing_started_ms: self.panel_opened_ms, enter_pressed_ms: Some(timing::now_ms()), ..Default::default() },
            text,
            attachment,
            remote_file_trust: self.config.remote_file_trust,
        });
        let journal_us = timing::now_us();
        if self.save_queue() {
            if let Some(capture) = self.pending_captures.back_mut() {
                capture.stages.journal_written_ms = Some(timing::now_ms());
                capture.stages.span_since("journal/fsync", journal_us);
            }
            self.save_queue();
        }
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.set_compose(Compose::Command, window, cx);
        self.start_next_capture(window, cx);
        cx.notify();
    }

    /// Every queue mutation is durable: the journal is the user's text and
    /// must survive the panel dying before the write reaches Nina.
    fn save_queue(&self) -> bool {
        match journal::save(&self.queue_path, &self.pending_captures) {
            Ok(()) => true,
            Err(e) => { logline(&format!("queue-save-error={e}")); false }
        }
    }

    fn finish_delivery(&mut self, sent: &CaptureSend) -> Result<(), String> {
        let capture = self.pending_captures.front().ok_or("capture queue changed during delivery")?;
        let page = capture.page.clone().unwrap_or_else(|| self.config.capture_page.clone());
        let card = sent.receipt.get("id").and_then(Value::as_str).ok_or("Nina returned no capture card")?;
        let mut trace = timing::Trace { key: capture.idempotency_key.clone(), page: page.clone(), card: card.into(),
            orca_target: capture.orca_target.clone(), stages: capture.stages.clone() };
        if let Some(target) = capture.orca_target.as_deref() {
            let dir = orca_route::directory()?;
            orca_route::enqueue(&dir, &capture.idempotency_key, target, &page, card, &capture.text, &capture.stages)
                .map_err(|e| format!("Saved in Nina; Orca outbox could not be saved: {e}"))?;
            timing::refresh_router(&mut trace, &dir);
        }
        self.last_trace = Some(trace);
        self.persist_trace();
        Ok(())
    }

    fn persist_trace(&self) {
        if let Some(trace) = &self.last_trace {
            if trace.orca_target.is_some() {
                if let (Some(at), Ok(dir)) = (trace.stages.user_visible_render_ms, orca_route::directory()) {
                    if let Err(error) = orca_route::record_visible(&dir, &trace.key, trace.stages.preview_requested_ms, at) {
                        logline(&format!("capture-visible-receipt-error={error}"));
                    }
                }
            }
            if let Err(error) = timing::save(&timing::path(&self.queue_path), trace) {
                logline(&format!("capture-timing-save-error={error}"));
            }
        }
    }

    fn refresh_timing_metadata(&mut self, visible: bool, cx: &mut Context<Self>) {
        if !visible && self.last_trace.as_ref().is_some_and(|trace| trace.stages.orca_send_acknowledged_ms.is_some()) { return; }
        if self.last_timing_refresh.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) { return; }
        self.last_timing_refresh = Some(Instant::now());
        if let (Some(trace), Ok(dir)) = (&mut self.last_trace, orca_route::directory()) {
            if timing::refresh_router(trace, &dir) { self.persist_trace(); cx.notify(); }
        }
    }

    fn start_next_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.capture_in_flight || self.pending_captures.is_empty() {
            return;
        }
        if self.thin.is_none() {
            self.ensure_boot_running();
            self.state = CaptureState::Connecting;
            return;
        }
        if !self.page_ready {
            self.state = CaptureState::Capturing;
            self.prepare_page(window, cx);
            return;
        }
        // The front entry stays in the durable journal until its send is
        // acknowledged; a crash mid-send replays it after restart.
        let Some(thin) = self.thin.clone() else {
            self.state = CaptureState::Connecting;
            return;
        };
        if let Some(front) = self.pending_captures.front_mut() {
            front.page.get_or_insert_with(|| self.config.capture_page.clone());
        }
        if let Err(e) = journal::save(&self.queue_path, &self.pending_captures) {
            self.state = CaptureState::Error(format!("Capture not sent: {e}").into());
            cx.notify();
            return;
        }
        let Some(queued) = self.pending_captures.front().cloned() else {
            return;
        };
        self.capture_in_flight = true;
        self.state = CaptureState::Capturing;
        cx.notify();
        let page_name = queued.page.clone().unwrap_or_else(|| self.config.capture_page.clone());
        let started = Instant::now();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut stages = queued.stages;
                    if stages.nina_insert_acknowledged_ms.is_none() {
                        if let Some(at) = stages.journal_written_ms {
                            // Journal written to send start: the queue's
                            // rewrites, page preparation, executor hop.
                            stages.spans.retain(|s| s.name != "nina-insert/dispatch");
                            stages.span_since("nina-insert/dispatch", (at * 1000) as u64);
                        }
                    }
                    let result = send_capture(
                        &thin,
                        &page_name,
                        &queued.text,
                        &queued.idempotency_key,
                        queued.attachment.as_ref(),
                        queued.remote_file_trust,
                        &mut stages,
                    );
                    (result, stages)
                })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                this.capture_in_flight = false;
                let (result, stages) = result;
                if let Some(capture) = this.pending_captures.front_mut() { capture.stages = stages; }
                let result = journal::save(&this.queue_path, &this.pending_captures)
                    .map_err(|e| format!("Could not persist capture progress: {e}"))
                    .and(result).and_then(|sent| { this.finish_delivery(&sent)?; Ok(sent) });
                match result {
                    Ok(sent) => {
                        this.last_capture = Some(sent.proof.clone());
                        this.pending_captures.pop_front();
                        this.save_queue();
                        let ms = started.elapsed().as_millis();
                        let id = sent
                            .receipt
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("card");
                        let file = sent
                            .file_id
                            .as_deref()
                            .map(|id| format!(" file={id}"))
                            .unwrap_or_default();
                        logline(&format!(
                            "capture-ms={ms} insert-ms={} card={id}{file}",
                            sent.insert_ms
                        ));
                        if this.pending_captures.is_empty() {
                            this.state = CaptureState::Captured(
                                format!("Captured in {ms} ms as {id}").into(),
                            );
                            this.summon_visible = false;
                            this.summon_data = None;
                            this.sync_escape(false, cx);
                            this.end_session();
                            hide_window(window);
                        } else {
                            this.start_next_capture(window, cx);
                        }
                    }
                    Err(e) => {
                        this.state = CaptureState::Error(
                            format!("{e}; the capture is queued, type retry to send it again")
                                .into(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_download_suggestion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.download_scan += 1;
        let scan = self.download_scan;
        cx.spawn_in(window, async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    attach::downloads_dir().and_then(|dir| {
                        attach::recent_download(&dir, SystemTime::now(), DOWNLOAD_SUGGESTION_WINDOW)
                    })
                })
                .await;
            _ = this.update_in(cx, |this, _window, cx| {
                if this.download_scan == scan {
                    this.download_suggestion = found;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn attach_pending(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        match PendingFile::from_path(path) {
            Ok(file) => {
                if self
                    .download_suggestion
                    .as_ref()
                    .is_some_and(|suggestion| suggestion.path == file.path)
                {
                    self.download_suggestion = None;
                }
                self.state = CaptureState::Info(
                    format!(
                        "{} attached locally · Enter sends it with this capture",
                        file.name
                    )
                    .into(),
                );
                self.attachment = Some(file);
            }
            Err(e) => self.state = CaptureState::Error(e.into()),
        }
        self.schedule_render_copy(window, cx);
        cx.notify();
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_picker_open {
            self.state = CaptureState::Attaching;
            cx.notify();
            return;
        }
        self.file_picker_open = true;
        self.state = CaptureState::Attaching;
        cx.notify();
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose a file to attach".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = match picked.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => {
                    _ = this.update_in(cx, |this, _window, cx| {
                        this.file_picker_open = false;
                        this.state = CaptureState::Info(
                            "file picker cancelled — nothing about a file was sent".into(),
                        );
                        cx.notify();
                    });
                    None
                }
                Ok(Err(e)) => {
                    _ = this.update_in(cx, |this, _window, cx| {
                        this.file_picker_open = false;
                        this.state =
                            CaptureState::Error(format!("the file picker failed: {e}").into());
                        cx.notify();
                    });
                    None
                }
                Err(_) => {
                    _ = this.update_in(cx, |this, _window, cx| {
                        this.file_picker_open = false;
                        this.state = CaptureState::Info(
                            "file picker closed — nothing about a file was sent".into(),
                        );
                        cx.notify();
                    });
                    None
                }
            };
            if let Some(path) = chosen {
                _ = this.update_in(cx, |this, window, cx| {
                    this.file_picker_open = false;
                    this.attach_pending(path, window, cx);
                });
            }
        })
        .detach();
    }

    fn use_download_suggestion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(file) = self.download_suggestion.clone() {
            self.attach_pending(file.path, window, cx);
        }
    }

    fn clear_attachment(&mut self, cx: &mut Context<Self>) {
        self.attachment = None;
        self.state = CaptureState::Info("attachment removed — nothing about it was sent".into());
        cx.notify();
    }

    fn execute_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        match command {
            Command::Fullscreen { target } => {
                let open_target = target
                    .clone()
                    .unwrap_or_else(|| self.config.fullscreen.clone());
                self.open_nina_target(&open_target, window, cx);
                if let Some(target) = target {
                    self.save_config_value("fullscreen", &target, window, cx);
                }
                logline(&format!("fullscreen-request target={open_target}"));
            }
            Command::Memex { page } => {
                logline(&format!("memex-request page={}", page.as_deref().unwrap_or("")));
                self.open_memex(page, window, cx);
            }
            Command::Summon { target } => {
                self.summon_visible = true;
                self.tab = panel::Tab::Page;
                if let Some(target) = target {
                    self.save_config_value("summon", &target, window, cx);
                } else {
                    self.refresh_nina(window, cx, true);
                    self.state = CaptureState::Info("refreshing the summoned Nina target…".into());
                }
            }
            Command::CapturePage { page } => {
                self.save_config_value("capture-page", &page, window, cx);
            }
            Command::Attach => {
                self.choose_file(window, cx);
            }
            Command::OpenConfig => {
                self.open_nina_target(CONFIG_PAGE, window, cx);
                logline("fullscreen-request target=nina-quick");
            }
            Command::Retry => {
                self.state = CaptureState::Info("retrying the queued capture…".into());
                self.start_next_capture(window, cx);
            }
            Command::Note { text } => {
                if text.trim().is_empty() {
                    self.set_compose(Compose::Note, window, cx);
                } else {
                    self.accept_capture(text, window, cx);
                }
            }
            Command::Home => {
                let page = self.config.home_page.clone();
                self.open_page_window(page, true, window, cx);
            }
            Command::Open { page } => {
                let (page, home) = match page { Some(p) => (p, false), None => (self.config.home_page.clone(), true) };
                self.open_page_window(page, home, window, cx);
            }
            Command::Lock { target } => self.lock_target(target, window, cx),
            Command::Replies => {
                self.tab = panel::Tab::Replies;
                self.refresh_feed(window, cx, true);
            }
            Command::Chat => {
                self.tab = panel::Tab::Chat;
                self.refresh_feed(window, cx, true);
            }
            Command::Help => {
                self.state = CaptureState::Info(cmd::help_text(&self.config).into());
            }
            Command::Capture { text } => {
                if text.trim().is_empty() {
                    self.state = CaptureState::Error("capture needs text after the command".into());
                } else {
                    self.accept_capture(text, window, cx);
                }
            }
            Command::Invalid { usage } => {
                self.state = CaptureState::Error(format!("usage: {usage}").into());
            }
        }
        self.schedule_render_copy(window, cx);
        cx.notify();
    }

    /// Open the full Memex window, or bring it forward. With a page the
    /// window goes there; without one an open window keeps its page and a
    /// new window starts on the editor's own start page.
    fn open_memex(&mut self, page: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let page = page.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
        if let Some(base) = memexwin::chosen_base() {
            self.show_memex(&base, page, None, window, cx);
            return;
        }
        let source = memexwin::source(&self.web_base, web_was_named(), |k| std::env::var(k).ok());
        let probe = source.fallback.is_some() && loopback_http_endpoint(&source.base).is_some();
        if !probe {
            self.show_memex(&source.base, page, None, window, cx);
            return;
        }
        // Probe the local editor off the UI thread, so a wedged dev server
        // costs a status line, not a frozen panel.
        self.state = CaptureState::Info("opening the full Memex…".into());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let base = source.base.clone();
            let result = cx.background_executor().spawn(async move { probe_loopback_http(&base) }).await;
            _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) => this.show_memex(&source.base, page, None, window, cx),
                    Err(reason) => {
                        let hosted = source.fallback.clone().unwrap_or_else(|| memexwin::HOSTED.into());
                        let note = format!("local Memex at {} is not answering ({reason}); opened {hosted}", source.base);
                        logline(&format!("memex-fallback {note}"));
                        this.show_memex(&hosted, page, Some(note), window, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn show_memex(&mut self, base: &str, page: Option<String>, note: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let url = memexwin::url_for(base, page.as_deref());
        let title = memexwin::title_for(page.as_deref());
        let dark = cx.theme().is_dark();
        // Put the panel away first so the Memex window takes key status.
        self.hide(window, cx);
        memexwin::choose_base(base);
        match memexwin::show(&url, page.is_some(), &title, vtheme::window_ground(dark)) {
            Ok(shown) => {
                logline(&format!("memex-window {shown:?} url={url}"));
                let what = match shown {
                    memexwin::Shown::Opened => "opened the full Memex",
                    memexwin::Shown::Raised => "brought the full Memex forward",
                    memexwin::Shown::Navigated => "opened the page in the full Memex",
                };
                self.state = CaptureState::Info(match note {
                    Some(note) => format!("{what} — {note}"),
                    None => format!("{what} · {url}"),
                }.into());
            }
            Err(e) => {
                // Show the panel again: a failure must not vanish with it.
                self.summon(window, cx);
                self.state = CaptureState::Error(format!("the full Memex did not open: {e}").into());
            }
        }
        cx.notify();
    }

    fn open_nina_target(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        let url = fullscreen_url(&self.web_base, target);
        // Fullscreen means the containing page in the Nina web app. Neither
        // the thin body nor the hub relay is a user interface, so opening them
        // would be wrong; the local web endpoint is the right target. Probe
        // loopback HTTP before hiding the panel because vite can be down or
        // wedged while `open_url` still succeeds silently in the browser.
        if loopback_http_endpoint(&url).is_none() {
            cx.open_url(&url);
            self.state = CaptureState::Info(format!("opened {target}").into());
            self.summon_visible = false;
            self.summon_data = None;
            hide_window(window);
            return;
        }
        self.state = CaptureState::Info("checking the Nina app before fullscreen…".into());
        let base = self.web_base.clone();
        let target = target.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let checked_url = url.clone();
            let result = cx
                .background_executor()
                .spawn(async move { probe_loopback_http(&checked_url) })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) => {
                        cx.open_url(&url);
                        this.state = CaptureState::Info(format!("opened {target}").into());
                        this.summon_visible = false;
                        this.summon_data = None;
                        hide_window(window);
                    }
                    Err(reason) => {
                        this.state = CaptureState::Error(
                            format!(
                                "the Nina app is not answering at {base} ({reason}); fullscreen did not open — start the local Nina app or set --web/NINA_QUICK_WEB; captures still queue here"
                            )
                            .into(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_config_value(
        &mut self,
        key: &str,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thin) = self.thin.clone() else {
            self.state = CaptureState::Error("the sync client is still starting".into());
            return;
        };
        let key = key.to_string();
        let value = value.to_string();
        self.state = CaptureState::Info(format!("saving {key} in Nina…").into());
        cx.spawn_in(window, async move |this, cx| {
            let op_key = key.clone();
            let result = cx
                .background_executor()
                .spawn(async move { update_config_and_boot(&thin, &op_key, &value) })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(boot) => {
                        let message = match key.as_str() {
                            "capture-page" => {
                                format!("saved — captures land in {}", boot.config.capture_page)
                            }
                            "summon" => {
                                format!("saved — summoned target is {}", boot.config.summon)
                            }
                            "fullscreen" => {
                                format!("saved — fullscreen opens {}", boot.config.fullscreen)
                            }
                            _ => format!("saved {key}"),
                        };
                        this.apply_boot(boot, window, cx);
                        this.state = CaptureState::Info(message.into());
                        logline(&format!("config-saved key={key}"));
                    }
                    Err(e) => this.state = CaptureState::Error(e.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Read captures and replies from Nina in the background. `force`
    /// skips the five-second gate an open panel polls with.
    fn refresh_feed(&mut self, window: &mut Window, cx: &mut Context<Self>, force: bool) {
        // A forced read during a read in flight is not dropped: the result
        // in flight may predate the newest card, so a second read follows.
        if self.feed_loading { if force { self.feed_dirty = true; } return; }
        if !self.page_ready { return; }
        if !force && self.last_feed_refresh.is_some_and(|at| at.elapsed() < Duration::from_secs(5)) { return; }
        let Some(thin) = self.thin.clone() else { return };
        self.feed_loading = true;
        self.last_feed_refresh = Some(Instant::now());
        self.replies_stamp = replies_stamp();
        let capture_page = self.config.capture_page.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_executor().spawn(async move { load_feed(&thin, &capture_page) }).await;
            _ = this.update_in(cx, |this, window, cx| {
                this.feed_loading = false;
                if std::mem::take(&mut this.feed_dirty) { this.refresh_feed(window, cx, true); }
                match result {
                    Ok((feed, outbox)) => {
                        for reply in &feed.replies {
                            if reply.seen_ms.is_none() && !this.measured.contains(&reply.id) {
                                this.fresh_replies.insert(reply.id.clone());
                            }
                        }
                        this.feed = Some(feed);
                        this.outbox = outbox;
                    }
                    Err(error) => logline(&format!("feed-read-error={error}")),
                }
                cx.notify();
            });
        }).detach();
    }

    /// While the panel is open, a change in the router's reply inbox reads
    /// the feed at once; otherwise it is read every five seconds.
    fn poll_feed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.feed_loading { return; }
        let changed = self.last_feed_refresh.is_some_and(|at| at.elapsed() > Duration::from_millis(250))
            && replies_stamp() != self.replies_stamp;
        self.refresh_feed(window, cx, changed);
    }

    /// The panel hid: this opening's unread highlights are spent.
    fn end_session(&mut self) {
        self.fresh_replies.clear();
    }

    /// After a visible frame, record the first sighting of every reply and
    /// capture the active tab drew. Reply cards get `visible-ms` and the
    /// round-trip table in Nina; captures get the router's `.visible`
    /// receipt, which completes their stage table.
    fn record_sightings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let replies: Vec<String> = self.shown_replies().into_iter()
            .filter(|id| !self.measured.contains(id)
                && self.feed.as_ref().is_some_and(|f| f.replies.iter().any(|r| &r.id == id && r.seen_ms.is_none() && r.settled())))
            .collect();
        let captures: Vec<String> = self.shown_captures().into_iter()
            .filter(|id| !self.measured.contains(id)
                && self.outbox.get(id).is_some_and(|(_, s)| s.user_visible_render_ms.is_none()))
            .collect();
        if replies.is_empty() && captures.is_empty() { return; }
        let weak = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            _ = weak.update(cx, |this, cx| {
                if !visible_frame(window) { return; }
                let now = timing::now_ms();
                let opened = this.panel_opened_ms;
                let outbox_dir = orca_route::directory().ok();
                for card in &captures {
                    if !this.measured.insert(card.clone()) { continue; }
                    if let (Some((key, stages)), Some(dir)) = (this.outbox.get_mut(card), outbox_dir.as_ref()) {
                        stages.preview_requested_ms = stages.preview_requested_ms.or(opened);
                        stages.user_visible_render_ms = Some(now);
                        if let Err(error) = orca_route::record_visible(dir, key, stages.preview_requested_ms, now) {
                            logline(&format!("capture-visible-receipt-error={error}"));
                        }
                        logline(&format!("capture-visible-render key={key} card={card}"));
                    }
                }
                let mut writes = Vec::new();
                if let Some(feed) = &mut this.feed {
                    for item in feed.replies.iter_mut().filter(|r| replies.contains(&r.id)) {
                        if !this.measured.insert(item.id.clone()) { continue; }
                        item.seen_ms = Some(now);
                        let capture = item.reply_to.as_ref().and_then(|c| this.outbox.get(c));
                        let trip = round_trip(item, capture, now);
                        if let Some(message) = item.props.get("orca-message") {
                            reply::record_visible(message, now);
                        }
                        logline(&format!("reply-visible-render card={} ms={now}", item.id));
                        writes.push((item.id.clone(), now, trip));
                    }
                }
                if let (false, Some(thin)) = (writes.is_empty(), this.thin.clone()) {
                    cx.background_executor().spawn(async move {
                        for (card, at, trip) in writes {
                            for (key, value) in [("visible-ms", at.to_string()), ("round-trip", trip.to_string())] {
                                if let Err(error) = thin.op("prop", json!({"page": reply::PAGE, "card": card, "key": key, "value": value})) {
                                    logline(&format!("reply-visible-prop-error={error}"));
                                }
                            }
                        }
                    }).detach();
                }
                cx.notify();
            });
        });
    }

    fn sync_escape(&mut self, visible: bool, cx: &mut Context<Self>) {
        if no_global_hotkeys() { return; }
        let failed = self.escape_scope.failed;
        let manager = self.hotkeys;
        if let Some(error) = self.escape_scope.sync(visible, |enabled| {
            if enabled { manager.register(hotkeys::escape()) } else { manager.unregister(hotkeys::escape()) }
                .map_err(|e| e.to_string())
        }) {
            logline(&format!("global-escape-unavailable: {error}"));
        }
        if failed != self.escape_scope.failed { cx.notify(); }
    }

    fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_escape(false, cx);
        self.summon_visible = false;
        self.summon_data = None;
        self.end_session();
        hide_window(window);
        cx.notify();
    }

    fn render_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let queued = self.pending_captures.len();
        let queued_text = if queued == 0 {
            String::new()
        } else {
            format!(" · {queued} queued")
        };
        let (text, error) = match &self.state {
            CaptureState::Connecting => (
                format!("starting the Nina sync client…{queued_text}"),
                false,
            ),
            CaptureState::NeedsIdentity => (
                "paste your keycard link and Enter to recover you — or type: new Ada".to_string(),
                false,
            ),
            CaptureState::RecoveringIdentity => ("recovering your Nina person…".to_string(), false),
            CaptureState::Ready => {
                let warm = match (self.warm_open_ms, self.sync_ready_ms) {
                    (Some(open), Some(sync)) => format!("summon {open} ms · sync ready {sync} ms"),
                    (Some(open), None) => format!("summon {open} ms"),
                    (None, Some(sync)) => format!("sync ready {sync} ms"),
                    (None, None) => "ready".into(),
                };
                (format!("ready · {warm}{queued_text}"), false)
            }
            CaptureState::Capturing => (format!("capturing…{queued_text}"), false),
            CaptureState::Attaching => (
                "file picker is open — choose a file or cancel; nothing has been sent".into(),
                false,
            ),
            CaptureState::Captured(s) => (format!("{s}{queued_text}"), false),
            CaptureState::Info(s) => (format!("{s}{queued_text}"), false),
            CaptureState::Error(s) if queued > 0 => (format!("Saved on this Mac, not in Nina yet: {s}{queued_text}"), true),
            CaptureState::Error(s) => (s.to_string(), true),
        };
        let text = if self.escape_scope.failed {
            format!("{text} · Global Esc unavailable; refocus Quick or use Hide")
        } else { text };
        div()
            .text_xs()
            .when(error, |d| d.text_color(cx.theme().danger))
            .when(!error, |d| d.text_color(cx.theme().muted_foreground))
            .child(text)
    }
}

fn loopback_http_endpoint(url: &str) -> Option<(String, u16)> {
    let rest = url.strip_prefix("http://")?;
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() {
        return None;
    }
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, rest) = bracketed.split_once(']')?;
        let port = rest
            .strip_prefix(':')
            .and_then(|port| port.parse::<u16>().ok())
            .unwrap_or(80);
        (host.to_string(), port)
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        (host.to_string(), port.parse::<u16>().unwrap_or(80))
    } else {
        (authority.to_string(), 80)
    };
    matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1").then_some((host, port))
}

fn probe_loopback_http(url: &str) -> Result<(), String> {
    let Some((host, port)) = loopback_http_endpoint(url) else {
        return Ok(());
    };
    let addrs = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("cannot resolve {host}:{port}: {e}"))?;
    let mut last = "no loopback address resolved".to_string();
    for addr in addrs {
        let connect = TcpStream::connect_timeout(&addr, Duration::from_millis(600));
        let mut stream = match connect {
            Ok(stream) => stream,
            Err(e) => {
                last = format!("connect {addr}: {e}");
                continue;
            }
        };
        _ = stream.set_read_timeout(Some(Duration::from_millis(900)));
        _ = stream.set_write_timeout(Some(Duration::from_millis(600)));
        let request = format!("GET / HTTP/1.0\r\nHost: {host}\r\nConnection: close\r\n\r\n");
        if let Err(e) = stream.write_all(request.as_bytes()) {
            last = format!("write {addr}: {e}");
            continue;
        }
        let mut head = [0_u8; 256];
        match stream.read(&mut head) {
            Ok(0) => last = format!("{addr} closed without an HTTP reply"),
            Ok(n) => {
                let head = String::from_utf8_lossy(&head[..n]);
                let status = head
                    .split_whitespace()
                    .nth(1)
                    .and_then(|code| code.parse::<u16>().ok());
                return match status {
                    Some(200..=399) => Ok(()),
                    Some(code) => Err(format!("HTTP {code} from {addr}")),
                    None => Err(format!("a non-HTTP service answered at {addr}")),
                };
            }
            Err(e) => last = format!("read {addr}: {e}"),
        }
    }
    Err(last)
}

fn compact_file_name(name: &str) -> String {
    const MAX: usize = 44;
    if name.chars().count() <= MAX {
        return name.to_string();
    }
    let head: String = name.chars().take(MAX - 1).collect();
    format!("{head}…")
}

impl Render for CaptureView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input_text = self.input.read(cx).value().to_string();
        let trace_target = self.last_trace.as_ref().map(|t| (format!("{}#{}", t.page, t.card), t.card.clone()));
        let in_feed = trace_target.as_ref().is_some_and(|(_, card)| self.feed.as_ref().is_some_and(|f| f.contains_card(card)));
        let provisional = if self.tab == panel::Tab::Chat && !in_feed { self.last_capture.clone() } else { None };
        let shows_trace = self.tab == panel::Tab::Chat && trace_target.as_ref().is_some_and(|(target, _)|
            in_feed || provisional.as_ref().is_some_and(|p| &p.target == target));
        if shows_trace && visible_frame(window) {
            if let (Some((target, card)), Some(trace)) = (trace_target.clone(), &self.last_trace) {
                if trace.stages.user_visible_render_ms.is_none() {
                    let key = trace.key.clone();
                    let weak = cx.weak_entity();
                    window.on_next_frame(move |window, cx| {
                        _ = weak.update(cx, |this, cx| {
                            let showing = this.tab == panel::Tab::Chat
                                && (this.feed.as_ref().is_some_and(|f| f.contains_card(&card))
                                    || this.last_capture.as_ref().is_some_and(|p| p.target == target));
                            if let Some(trace) = &mut this.last_trace {
                                if trace.key == key && trace.mark_visible(&target, showing && visible_frame(window)) {
                                    this.persist_trace();
                                    logline(&format!("capture-visible-render key={key}"));
                                    cx.notify();
                                }
                            }
                        });
                    });
                }
            }
        }
        if visible_frame(window) { self.record_sightings(window, cx); }
        let attached_file = self.attachment.clone();
        let suggested_file = if self.attachment.is_none() {
            self.download_suggestion.clone()
        } else {
            None
        };
        let route = match &self.config.orca_target {
            Some(target) => format!("→ {} · {}", self.config.capture_page,
                target.strip_prefix("run:").map(|r| format!("coordinator {}", r.chars().take(12).collect::<String>())).unwrap_or_else(|| target.clone())),
            None => format!("→ {} · Orca route off", self.config.capture_page),
        };
        let typed = input_text.trim().to_string();
        let rows = if self.compose == Compose::Command && !typed.is_empty()
            && !matches!(self.state, CaptureState::NeedsIdentity | CaptureState::RecoveringIdentity) {
            self.render_commands(&typed, cx)
        } else {
            self.render_tab(provisional.as_ref(), cx)
        };
        let note_mode = self.compose == Compose::Note;
        let muted = cx.theme().muted_foreground;
        let dark = cx.theme().is_dark();
        gpui_kit::component::h_flex()
            .size_full()
            .bg(cx.theme().background)
            .track_focus(&self.focus)
            .capture_key_down(
                cx.listener(|this, ev: &gpui_kit::KeyDownEvent, window, cx| {
                    let key = ev.keystroke.key.as_str();
                    let typed = !this.input.read(cx).value().trim().is_empty();
                    let listing = this.compose == Compose::Command && typed;
                    if key == "escape" {
                        if this.compose == Compose::Note {
                            this.set_compose(Compose::Command, window, cx);
                        } else if typed {
                            this.input.update(cx, |input, cx| input.set_value("", window, cx));
                            this.selected = 0;
                        } else {
                            this.hide(window, cx);
                        }
                        cx.stop_propagation();
                    } else if key == "tab" && !ev.keystroke.modifiers.shift {
                        let next = if this.compose == Compose::Note { Compose::Command } else { Compose::Note };
                        this.set_compose(next, window, cx);
                        cx.stop_propagation();
                    } else if listing && matches!(key, "up" | "down") {
                        let list = cmd::matches(this.input.read(cx).value().trim());
                        let n = (list.len() + cmd::note_first(&list) as usize).max(1);
                        this.selected = if key == "down" { (this.selected + 1) % n } else { (this.selected + n - 1) % n };
                        cx.notify();
                        cx.stop_propagation();
                    } else if ev.keystroke.modifiers.platform && matches!(key, "enter" | "o") {
                        // ⌘⏎ / ⌘O: the full Memex window. Typed text that
                        // is not a command names the page to open there.
                        let typed = this.input.read(cx).value().trim().to_string();
                        let page = memex_page_from_typed(&typed);
                        this.input.update(cx, |input, cx| input.set_value("", window, cx));
                        this.open_memex(page, window, cx);
                        cx.stop_propagation();
                    } else if ev.keystroke.modifiers.platform && matches!(key, "1" | "2" | "3") {
                        let tab = match key { "1" => panel::Tab::Chat, "2" => panel::Tab::Replies, _ => panel::Tab::Page };
                        this.set_tab(tab, cx);
                        this.refresh_feed(window, cx, false);
                        cx.stop_propagation();
                    }
                }),
            )
            .child(self.render_rail(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px_3()
                    .pt_2p5()
                    .pb_2()
                    .gap_1p5()
                    // Anything that can be mistaken for the user's own Quick
                    // wears a costume: an evidence run says so on its face.
                    .when(std::env::var_os("NINA_QUICK_SHOW").is_some(), |d| d.child(
                        div().w_full().px_2().py_0p5().rounded_md().bg(cx.theme().danger)
                            .text_xs().font_weight(gpui_kit::FontWeight::BOLD).text_color(gpui_kit::white())
                            .child(format!("EVIDENCE RUN — scratch person {}, not your Nina Quick. Notes typed here do not reach your agent.", self.person))))
                    .child(
                        gpui_kit::component::h_flex()
                            .gap_2()
                            .items_center()
                            .child(panel::brand_mark(dark))
                            .child(div().text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).child("Memex Quick"))
                            .child(div().text_xs().text_color(muted).child(match self.tab {
                                panel::Tab::Chat => "· chat", panel::Tab::Replies => "· replies", panel::Tab::Page => "· page" }))
                            // Render-then-reconcile, visibly: the rows may be
                            // the last read until this mark goes away.
                            .when(self.feed_loading, |d| d.child(div().text_xs().text_color(muted).child("↻ syncing")))
                            .child(div().flex_1().min_w_0().text_xs().text_color(muted).text_right()
                                .whitespace_nowrap().text_ellipsis().child(route))
                            // The full editor, one press away: the same as
                            // ⌘⏎ and the `memex` command.
                            .child(
                                div()
                                    .id("open-memex")
                                    .role(gpui_kit::accesskit::Role::Button)
                                    .aria_label("Open Full Memex")
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .h(px(24.))
                                    .pl_2()
                                    .pr_1()
                                    .rounded_md()
                                    .bg(vtheme::accent_fill(dark))
                                    .text_color(vtheme::on_accent(dark))
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .shadow_sm()
                                    .cursor_pointer()
                                    .hover(|d| d.opacity(0.92))
                                    .active(|d| d.opacity(0.82))
                                    .child("Open Full Memex")
                                    .child(panel::keycap_on_accent("⌘⏎", dark))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        logline("open-memex-button");
                                        this.open_memex(None, window, cx);
                                    })),
                            )
                            // A close control in the corner, the same path as
                            // Escape and Hide. It never takes keyboard focus, so
                            // the text area stays the focused field for typing,
                            // dictation and assistive apps, and a press inside
                            // the panel does not touch the click-out rule.
                            .child(
                                div()
                                    .id("close-panel")
                                    .role(gpui_kit::accesskit::Role::Button)
                                    .aria_label("Close Nina Quick")
                                    .flex_none()
                                    .w(px(20.))
                                    .h(px(20.))
                                    .rounded_md()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_sm()
                                    .text_color(muted)
                                    .hover(|d| d.bg(cx.theme().muted).text_color(cx.theme().foreground))
                                    .child("×")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        logline("close-control");
                                        this.hide(window, cx);
                                    })),
                            ),
                    )
                    // The composer sits on its own raised card, so the field
                    // reads as the one place to type.
                    .child(
                        gpui_kit::component::h_flex()
                            .gap_2()
                            .items_start()
                            .p_1()
                            .rounded_lg()
                            .border_1()
                            .border_color(if note_mode { vtheme::accent(dark).opacity(0.55) } else { cx.theme().border })
                            .bg(cx.theme().background)
                            .shadow_sm()
                            .child(
                                div()
                                    .mt(px(6.))
                                    .ml(px(2.))
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_md()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .when(note_mode, |d| d.bg(vtheme::accent_fill(dark)).text_color(vtheme::on_accent(dark)))
                                    .when(!note_mode, |d| d.bg(cx.theme().muted).text_color(muted))
                                    .child(if note_mode { "✎ note" } else { "⌘ cmd" }),
                            )
                            .child(div().flex_1().min_w_0().child(Textarea::new(&self.input).bordered(false).aria_label("Quick capture text"))),
                    )
                    .when_some(suggested_file, |d, file| {
                        let label = compact_file_name(&file.name);
                        d.child(
                            gpui_kit::component::h_flex()
                                .gap_2()
                                .items_center()
                                .child(div().flex_1().text_xs().text_color(muted).child(format!(
                                    "Recent download — {label} · {} · checked on this Mac only",
                                    attach::display_size(file.bytes)
                                )))
                                .child(Button::new("attach-download").outline().xsmall().label("Attach")
                                    .on_click(cx.listener(|this, _, window, cx| this.use_download_suggestion(window, cx)))),
                        )
                    })
                    .when_some(attached_file, |d, file| {
                        d.child(
                            gpui_kit::component::h_flex()
                                .gap_2()
                                .items_center()
                                .child(div().flex_1().text_xs().text_color(cx.theme().accent_foreground).child(format!(
                                    "Attached — {} · {} · Enter sends it with this capture",
                                    compact_file_name(&file.name),
                                    attach::display_size(file.bytes)
                                )))
                                .child(Button::new("remove-attachment").outline().xsmall().label("Remove")
                                    .on_click(cx.listener(|this, _, _window, cx| this.clear_attachment(cx)))),
                        )
                    })
                    .child(self.render_status(cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scrollbar()
                            .children(rows),
                    )
                    .child(
                        gpui_kit::component::h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(gpui_kit::component::h_flex().flex_1().min_w_0().gap_2().overflow_hidden()
                                .children(panel::hints(if note_mode {
                                    &[("⏎", "send"), ("⇧⏎", "newline"), ("⇥", "commands"), ("⌘⏎", "Memex"), ("esc", "back")][..]
                                } else {
                                    &[("⏎", "run"), ("↑↓", "choose"), ("⇥", "note"), ("⌘⏎", "Memex"), ("⌘1–3", "tabs"), ("esc", "hide")][..]
                                }, cx)))
                            .child(Button::new("attach").outline().xsmall().label("Attach…")
                                .on_click(cx.listener(|this, _, window, cx| this.choose_file(window, cx))))
                            .child(Button::new("hide").xsmall().label("Hide")
                                .on_click(cx.listener(|this, _, window, cx| this.hide(window, cx)))),
                    ),
            )
    }
}

/// The durable capture queue lives beside the thin state so a panel or
/// process restart can replay captures that never reached Nina.
fn queue_path(args: &Args) -> PathBuf {
    args.state
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("quick-queue.json")
}

fn effective_keycard_file(args: &Args) -> Option<PathBuf> {
    if let Some(path) = &args.keycard_file {
        return Some(path.clone());
    }
    let path = args
        .state
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("self")
        .join("keycard");
    path.exists().then_some(path)
}

fn looks_like_identity(text: &str) -> bool {
    text.starts_with("new ")
        || text.contains("keycard.")
        || text.chars().all(|c| c.is_ascii_hexdigit()) && text.len() == 64
}

fn keycard_submission(text: &str) -> String {
    if text.trim_start().starts_with("new ") {
        return text.trim().to_string();
    }
    text.split_whitespace()
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

fn recover_keycard(thin: &Thin, keycard: &str, person_id: Option<String>) -> Result<(), String> {
    let keycard = keycard_submission(keycard);
    if keycard.is_empty() {
        return Err("paste a keycard link, or type: new Ada".into());
    }
    let mut recover = json!({"op":"recover","keycard":keycard});
    let bare = recover["keycard"].as_str().is_some_and(|k| {
        !k.contains('.') && k.len() == 64 && k.chars().all(|c| c.is_ascii_hexdigit())
    });
    if bare {
        let Some(id) = person_id else {
            return Err(
                "a bare keycard hex needs --person-id, or paste the whole keycard link".into(),
            );
        };
        recover["person"] = json!(id);
    }
    thin.op("self", recover)?;
    Ok(())
}

fn keycard_person_id(keycard_path: &Path) -> Option<String> {
    let path = keycard_path.with_extension("person");
    std::fs::read_to_string(path)
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| text.len() == 64 && text.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Escrow the secret through the thin (`save` never returns the secret over
/// HTTP), then keep the person roster id beside it. Together those two
/// owner-only files are enough for this launcher to recover after its thin
/// state is lost; the keycard secret itself still never crosses the bridge.
fn ensure_identity_escrow(thin: &Thin) -> Result<(), String> {
    let saved = thin.op("self", json!({"op":"keycard","save":true}))?;
    let Some(path) = saved.get("saved").and_then(Value::as_str) else {
        return Ok(());
    };
    if saved.get("fresh").and_then(Value::as_bool) == Some(false)
        && saved.get("same").and_then(Value::as_bool) != Some(true)
    {
        return Err(format!(
            "{path} already holds a different keycard; not writing a person hint beside it"
        ));
    }
    let status = thin.op("self", json!({"op":"status"}))?;
    let Some(person) = status.get("person").and_then(Value::as_str) else {
        return Ok(());
    };
    let person_path = Path::new(path).with_extension("person");
    std::fs::write(&person_path, format!("{person}\n"))
        .map_err(|e| format!("write {}: {e}", person_path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&person_path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("chmod {}: {e}", person_path.display()))?;
    }
    Ok(())
}

fn bootstrap_payload(
    thin: &Thin,
    person: &str,
    person_id: Option<String>,
    keycard_file: Option<PathBuf>,
    allow_become: bool,
) -> Result<BootData, String> {
    let status = thin.op("self", json!({"op":"status"}))?;
    if status.get("person").is_none_or(Value::is_null) {
        if let Some(path) = keycard_file {
            let keycard = std::fs::read_to_string(&path)
                .map_err(|e| format!("read keycard {}: {e}", path.display()))?;
            let companion = person_id.or_else(|| keycard_person_id(&path));
            recover_keycard(thin, keycard.trim(), companion)?;
            if let Err(e) = ensure_identity_escrow(thin) {
                logline(&format!("identity-escrow-error={e}"));
            }
        } else if allow_become {
            thin.op("self", json!({"op":"become","name":person}))?;
            if let Err(e) = ensure_identity_escrow(thin) {
                logline(&format!("identity-escrow-error={e}"));
            }
        } else {
            return Err(NEEDS_IDENTITY.into());
        }
    } else if let Err(e) = ensure_identity_escrow(thin) {
        logline(&format!("identity-escrow-error={e}"));
    }
    load_boot(thin)
}

fn ensure_config(thin: &Thin) -> Result<(QuickConfig, String, String), String> {
    thin.op("create", json!({"name": CONFIG_PAGE}))?;
    let page = thin.op("readpage", json!({"page": CONFIG_PAGE}))?;
    if let Some((id, text)) = config::find_config_card(&page) {
        // Existing installs predate the file privacy key. Append the closed
        // default once so the setting is visible where quick config lives;
        // this writes no file fact, only the zero-leak gate itself.
        if !config::has_config_key(&text, "file-privacy") {
            let next = config::set_config_value(&text, "file-privacy", "zero-leak");
            thin.op(
                "write",
                json!({"page": CONFIG_PAGE, "card": id.clone(), "kind": "md", "text": next.clone()}),
            )?;
            return Ok((config::parse_config_text(&next), id, next));
        }
        return Ok((config::parse_config_text(&text), id, text));
    }
    let text = config::config_text(&QuickConfig::default());
    thin.op(
        "insert",
        json!({"page": CONFIG_PAGE, "kind": "md", "text": text}),
    )?;
    let page = thin.op("readpage", json!({"page": CONFIG_PAGE}))?;
    let (id, text) = config::find_config_card(&page)
        .ok_or_else(|| format!("{CONFIG_HEADING} was inserted but did not read back"))?;
    Ok((config::parse_config_text(&text), id, text))
}

fn load_boot(thin: &Thin) -> Result<BootData, String> {
    let (config, _, _) = ensure_config(thin)?;
    thin.op("create", json!({"name": config.capture_page.clone()}))?;
    thin.op("readpage", json!({"page": config.capture_page.clone()}))?;
    let summon = match read_summon(thin, &config) {
        Ok(summon) => summon,
        Err(e) => SummonData {
            target: config.summon.clone(),
            title: "target needs attention".into(),
            lines: vec![
                e,
                format!("edit the summon value on the {CONFIG_PAGE} page"),
            ],
        },
    };
    Ok(BootData { config, summon })
}

fn update_config_and_boot(thin: &Thin, key: &str, value: &str) -> Result<BootData, String> {
    let (_, card_id, text) = ensure_config(thin)?;
    let next = config::set_config_value(&text, key, value);
    let candidate = config::parse_config_text(&next);
    // A typo must not become the persistent config. Read the Nina target
    // before writing it; `capture-page` may create a new owned page, while
    // summon and fullscreen must already name something readable.
    if key == "capture-page" {
        thin.op("create", json!({"name": candidate.capture_page.clone()}))?;
        thin.op("readpage", json!({"page": candidate.capture_page.clone()}))?;
    }
    if key == "summon" {
        read_summon(thin, &candidate)?;
    }
    if key == "fullscreen"
        && !candidate.fullscreen.starts_with("http://")
        && !candidate.fullscreen.starts_with("https://")
    {
        let (page, _) = config::split_summon_target(&candidate.fullscreen);
        thin.op("readpage", json!({"page": page}))?;
    }
    if next != text {
        thin.op(
            "write",
            json!({"page": CONFIG_PAGE, "card": card_id, "kind": "md", "text": next}),
        )?;
    }
    load_boot(thin)
}

fn read_summon(thin: &Thin, config: &QuickConfig) -> Result<SummonData, String> {
    let raw = if config.summon.trim().is_empty() {
        config.capture_page.clone()
    } else {
        config.summon.clone()
    };
    let (page_name, selector) = config::split_summon_target(&raw);
    let page = thin.op("readpage", json!({"page": page_name.clone(), "mode": "full"}))?;
    let Some(selector) = selector else {
        let rows: Vec<String> = recent_rows(&page).into_iter().take(4).collect();
        return Ok(SummonData {
            target: raw,
            title: format!("page {page_name}"),
            lines: if rows.is_empty() {
                vec!["No cards on this page yet.".into()]
            } else {
                rows
            },
        });
    };
    let cards = page
        .get("cards")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let card = select_card(&cards, &selector)?;
    let text = card
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let id = card.get("id").and_then(Value::as_str).unwrap_or("");
    let chars = text.chars().count();
    let line_count = text.lines().count();
    Ok(SummonData {
        target: raw,
        title: format!(
            "card {} · {chars} chars · {line_count} lines",
            id.chars().take(8).collect::<String>()
        ),
        lines: display_lines(&text),
    })
}

/// An evidence run beside the user's installed Quick must not take its
/// global chords: `NINA_QUICK_NO_HOTKEY=1` (only with `NINA_QUICK_SHOW`).
fn no_global_hotkeys() -> bool {
    std::env::var_os("NINA_QUICK_SHOW").is_some() && std::env::var_os("NINA_QUICK_NO_HOTKEY").is_some()
}

/// The conversation: the capture page, the replies page, and the router's
/// local capture receipts. A replies page that does not exist yet reads
/// as empty.
fn load_feed(thin: &Thin, capture_page: &str) -> Result<(feed::Feed, HashMap<String, (String, timing::Stages)>), String> {
    let notes = thin.op("readpage", json!({"page": capture_page, "mode": "full"}))?;
    let replies = thin.op("readpage", json!({"page": reply::PAGE, "mode": "full"})).unwrap_or_else(|_| json!({"cards": []}));
    let outbox = orca_route::directory().map(|dir| feed::outbox_index(&dir)).unwrap_or_default();
    let mut captures = feed::items(&notes, capture_page);
    feed::exact_times(&mut captures, &outbox);
    Ok((feed::build(captures, feed::reply_items(&replies)), outbox))
}

/// The reply inbox directory's modification time: it changes when the
/// router saves or delivers a reply.
fn replies_stamp() -> u64 {
    reply::directory().ok().and_then(|dir| std::fs::metadata(dir).ok()).and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos() as u64).unwrap_or(0)
}

/// The whole loop for one reply: the capture's nine stages and the reply's
/// four, all Unix ms. Written to the reply card as `round-trip`.
fn round_trip(reply: &feed::Item, capture: Option<&(String, timing::Stages)>, visible_ms: u128) -> Value {
    let num = |key: &str| reply.props.get(key).and_then(|v| v.parse::<u128>().ok());
    let mut stages = capture.map(|(_, s)| s.clone()).unwrap_or_default();
    stages.user_visible_render_ms = stages.user_visible_render_ms.or(capture.map(|_| visible_ms));
    let mut table = serde_json::to_value(&stages).unwrap_or(Value::Null);
    if let Some(obj) = table.as_object_mut() { obj.remove("spans"); }
    json!({
        "capture_key": capture.map(|(k, _)| k.clone()),
        "capture": table,
        "reply": {
            "sent_ms": num("sent-ms"),
            "received_ms": num("received-ms"),
            "nina_acknowledged_ms": num("nina-acknowledged-ms"),
            "visible_render_ms": visible_ms,
        },
        "enter_to_reply_visible_ms": stages.enter_pressed_ms.and_then(|e| visible_ms.checked_sub(e)),
    })
}

fn select_card(cards: &[Value], selector: &str) -> Result<Value, String> {
    let selector = selector.trim();
    if selector.is_empty() {
        return Err("the card selector is empty".into());
    }
    if let Ok(index) = selector.parse::<usize>() {
        if index == 0 || index > cards.len() {
            return Err(format!("card index {index} is outside 1…{}", cards.len()));
        }
        return Ok(cards[index - 1].clone());
    }
    let lower = selector.to_lowercase();
    if let Some(card) = cards.iter().find(|card| {
        card.get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| id.eq_ignore_ascii_case(selector))
    }) {
        return Ok(card.clone());
    }
    let prefix: Vec<&Value> = cards
        .iter()
        .filter(|card| {
            card.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| id.to_lowercase().starts_with(&lower))
        })
        .collect();
    match prefix.len() {
        1 => return Ok(prefix[0].clone()),
        n if n > 1 => return Err(format!("card selector '{selector}' matches {n} card ids")),
        _ => {}
    }
    let text_hits: Vec<&Value> = cards
        .iter()
        .filter(|card| {
            card.get("text")
                .and_then(Value::as_str)
                .is_some_and(|text| text.to_lowercase().contains(&lower))
        })
        .collect();
    match text_hits.len() {
        0 => Err(format!("no card matches '{selector}'")),
        1 => Ok(text_hits[0].clone()),
        n => Err(format!(
            "card selector '{selector}' matches {n} cards; use more words or an id prefix"
        )),
    }
}

fn display_lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .lines()
        .take(8)
        .map(|line| {
            let taken: String = line.chars().take(140).collect();
            if line.chars().count() > 140 {
                format!("{taken}…")
            } else {
                taken
            }
        })
        .collect();
    let total = text.lines().count();
    if total > 8 {
        out.push(format!("… {} more lines", total - 8));
    }
    if out.is_empty() {
        out.push("(empty card)".into());
    }
    out
}

/// Whether `--web` or `NINA_QUICK_WEB` named the web base. A named base is
/// used as-is; only the implicit local default falls back to the hosted
/// editor when the dev server is down.
fn web_was_named() -> bool {
    arg_value(&std::env::args().collect::<Vec<_>>(), "--web").is_some()
        || std::env::var_os("NINA_QUICK_WEB").is_some()
}

/// The page ⌘⏎ opens from what is typed: plain text names a page, a
/// command line (`memex home`, `open home`) gives its argument, and empty
/// text opens or raises the window as it is.
fn memex_page_from_typed(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() { return None; }
    match cmd::parse_command(typed) {
        Some(Command::Memex { page }) => page,
        Some(Command::Open { page }) => page,
        Some(Command::Fullscreen { target }) => target,
        Some(Command::Summon { target }) => target,
        _ => Some(typed.lines().next().unwrap_or(typed).trim().to_string()),
    }
}

fn fullscreen_url(base: &str, target: &str) -> String {
    let target = target.trim();
    if target.starts_with("http://") || target.starts_with("https://") {
        return target.to_string();
    }
    let (page, _) = config::split_summon_target(target);
    config::page_url(base, &page)
}

fn recent_rows(page: &Value) -> Vec<String> {
    let mut cards: Vec<&Value> = page
        .get("cards")
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    fn capture_stamp(card: &Value) -> Option<&str> {
        card.get("text")?.as_str()?.lines().next()?.strip_prefix("## capture · ")
    }
    cards.sort_by(|a, b| {
        capture_stamp(b).cmp(&capture_stamp(a)).then_with(|| {
            let ay = a.get("y").and_then(Value::as_f64).unwrap_or(0.0);
            let by = b.get("y").and_then(Value::as_f64).unwrap_or(0.0);
            by.partial_cmp(&ay).unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    cards
        .into_iter()
        .filter_map(|c| card_summary(c.get("text").and_then(Value::as_str)?))
        .collect()
}

pub fn card_summary(text: &str) -> Option<String> {
    let body_lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let first = body_lines.first()?;
    let body = body_lines.join("\n");
    let chars = body.chars().count();
    let lines = body_lines.len();
    let shown: String = first.chars().take(88).collect();
    let truncated = first.chars().count() > 88 || lines > 1;
    Some(format!(
        "{chars} chars · {lines} lines · {shown}{}",
        if truncated { "…" } else { "" }
    ))
}

fn capture_proof(page: &Value, page_name: &str, id: &str) -> Result<SummonData, String> {
    let card = page.get("cards").and_then(Value::as_array)
        .and_then(|cards| cards.iter().find(|card| card["id"].as_str() == Some(id)))
        .ok_or("capture readback did not contain the acknowledged card")?;
    let text = card.get("text").and_then(Value::as_str).ok_or("capture readback omitted its text")?;
    Ok(SummonData {
        target: format!("{page_name}#{id}"),
        title: "saved card readback".into(),
        lines: display_lines(text),
    })
}

struct CaptureSend {
    receipt: Value,
    proof: SummonData,
    insert_ms: u128,
    file_id: Option<String>,
    file_token: Option<String>,
    file_name: Option<String>,
    file_bytes: Option<u64>,
}

/// The capture write path used by the panel and by the attachment proof
/// CLI. `file` is already the user's explicit choice; the consent token is
/// constructed here, at the send boundary, never during scanning or display.
fn send_capture(
    thin: &Thin,
    page_name: &str,
    text: &str,
    idempotency_key: &str,
    file: Option<&PendingFile>,
    remote_file_trust: bool,
    stages: &mut timing::Stages,
) -> Result<CaptureSend, String> {
    // Validate and read the file locally before the first Nina write. A
    // missing, empty, or oversize file must not leave a note behind and then
    // duplicate that note on retry.
    let prepared_file = if let Some(selected) = file {
        let fresh = PendingFile::from_path(selected.path.clone())?;
        let bytes = std::fs::read(&fresh.path)
            .map_err(|e| format!("read attachment {}: {e}", fresh.name))?;
        if bytes.is_empty() {
            return Err(format!("attachment {} is empty", fresh.name));
        }
        if bytes.len() as u64 > MAX_ATTACHMENT_BYTES {
            return Err(format!(
                "attachment {} is {}; Nina Quick attachments are capped at {} for now",
                fresh.name,
                attach::display_size(bytes.len() as u64),
                attach::display_size(MAX_ATTACHMENT_BYTES)
            ));
        }
        let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
        Some((fresh, data, bytes.len() as u64))
    } else {
        None
    };

    let card = capture_text(text);
    let insert_started = Instant::now();
    let http_us = timing::now_us();
    let (receipt, thin_timing) = thin.op_timed(
        "insert_once",
        json!({"page": page_name, "kind": "md", "text": card, "idempotency_key": format!("{idempotency_key}:note")}),
    );
    let first_ack = stages.nina_insert_acknowledged_ms.is_none();
    if first_ack {
        // Only the attempt that produces the acknowledgement owns the
        // insert's breakdown; a failed attempt's spans would mislead.
        stages.spans.retain(|s| !s.name.starts_with("nina-insert/http"));
        stages.span_since("nina-insert/http", http_us);
        stages.absorb_thin("nina-insert/http/thin", &thin_timing);
        if let (Some(http), Some(thin_us)) = (stages.spans.iter().find(|s| s.name == "nina-insert/http").map(|s| s.us),
                                               thin_timing["total_us"].as_u64()) {
            // Client wall time the thin did not account for: connect,
            // request and response bytes, JSON, and the loopback hop.
            stages.spans.push(timing::Span { name: "nina-insert/http/transport".into(),
                start_us: http_us, us: http.saturating_sub(thin_us) });
        }
    }
    let receipt = receipt?;
    stages.nina_insert_acknowledged_ms.get_or_insert_with(timing::now_ms);
    let capture_id = receipt
        .get("id")
        .and_then(Value::as_str)
        .ok_or("insert receipt did not name the capture card")?
        .to_string();
    let mut file_id = None;
    let mut file_token = None;
    let mut file_name = None;
    let mut file_bytes = None;
    if let Some((fresh, data, byte_len)) = prepared_file {
        let blob = thin.op("putblob", json!({"page": page_name, "data": data}))?;
        let token = blob
            .get("token")
            .and_then(Value::as_str)
            .ok_or("putblob receipt did not name the blob token")?;
        let consent = attach::consent_for(
            attach::FileDisclosure::ExplicitAttachment,
            remote_file_trust,
        )
        .ok_or("file attachment consent was not established")?;
        let file_text = attach::file_card_text(&fresh, token, consent);
        let file_receipt = thin.op(
            "insert_once",
            json!({"page": page_name, "kind": "file", "text": file_text, "after": capture_id.clone(), "idempotency_key": format!("{idempotency_key}:file")}),
        )?;
        let fid = file_receipt
            .get("id")
            .and_then(Value::as_str)
            .ok_or("file insert receipt did not name the file card")?
            .to_string();
        let byte_text = byte_len.to_string();
        for (card, key, value) in [
            (fid.as_str(), "attachment-of", capture_id.as_str()),
            (fid.as_str(), "source", "nina-quick"),
            (fid.as_str(), "bytes", byte_text.as_str()),
            (capture_id.as_str(), "attachments", fid.as_str()),
        ] {
            thin.op(
                "prop",
                json!({"page": page_name, "card": card, "key": key, "value": value}),
            )?;
        }
        file_token = Some(token.to_string());
        file_name = Some(fresh.name.clone());
        file_bytes = Some(byte_len);
        file_id = Some(fid);
    }
    let read_us = timing::now_us();
    let (saved, read_timing) = thin.op_timed("readpage", json!({"page": page_name, "ids": capture_id, "mode": "full"}));
    if first_ack && file.is_none() {
        stages.span_since("outbox/readpage", read_us);
        stages.absorb_thin("outbox/readpage/thin", &read_timing);
    }
    let saved = saved?;
    let proof = capture_proof(&saved, page_name, &capture_id)?;
    Ok(CaptureSend {
        receipt,
        proof,
        insert_ms: insert_started.elapsed().as_millis(),
        file_id,
        file_token,
        file_name,
        file_bytes,
    })
}

pub fn capture_text(body: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("## capture · {}\n\n{body}", utc_stamp(now))
}

fn mark_hotkey_ready() {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    let dir = home.join(".nina");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let _ = std::fs::write(
        dir.join("quick-hotkey-ready"),
        format!("{}\n", std::process::id()),
    );
    logline("hotkey-ready");
}

fn logline(line: &str) {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    let dir = home.join(".nina");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("quick.log"))
    {
        use std::io::Write as _;
        let _ = writeln!(f, "{} {line}", utc_stamp(now));
    }
}

pub fn utc_stamp(epoch_secs: u64) -> String {
    let days = (epoch_secs / 86_400) as i64;
    let secs = epoch_secs % 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = y + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        secs / 3600,
        (secs / 60) % 60
    )
}

#[cfg(target_os = "macos")]
fn visible_frame(window: &Window) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if !window_visible(window) { return false; }
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return false; };
    if let RawWindowHandle::AppKit(appkit) = handle.as_raw() {
        unsafe {
            let view = appkit.ns_view.as_ptr() as *mut objc2::runtime::AnyObject;
            let ns_window: *mut objc2::runtime::AnyObject = objc2::msg_send![view, window];
            if ns_window.is_null() { return false; }
            let state: usize = objc2::msg_send![ns_window, occlusionState];
            return state & 2 != 0;
        }
    }
    false
}

#[cfg(not(target_os = "macos"))]
fn visible_frame(window: &Window) -> bool { window.is_active() }

#[cfg(not(target_os = "macos"))]
fn ns_window_of(_window: &Window) -> *mut std::ffi::c_void { std::ptr::null_mut() }

/// The panel's `NSWindow`, or null.
#[cfg(target_os = "macos")]
fn ns_window_of(window: &Window) -> *mut objc2::runtime::AnyObject {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return std::ptr::null_mut() };
    if let RawWindowHandle::AppKit(appkit) = handle.as_raw() {
        unsafe {
            let view = appkit.ns_view.as_ptr() as *mut objc2::runtime::AnyObject;
            return objc2::msg_send![view, window];
        }
    }
    std::ptr::null_mut()
}

#[cfg(target_os = "macos")]
fn window_visible(window: &Window) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return false; };
    if let RawWindowHandle::AppKit(appkit) = handle.as_raw() {
        unsafe {
            let view = appkit.ns_view.as_ptr() as *mut objc2::runtime::AnyObject;
            let ns_window: *mut objc2::runtime::AnyObject = objc2::msg_send![view, window];
            if ns_window.is_null() { return false; }
            let visible: bool = objc2::msg_send![ns_window, isVisible];
            let app: *mut objc2::runtime::AnyObject = objc2::msg_send![objc2::class!(NSApplication), sharedApplication];
            let hidden: bool = objc2::msg_send![app, isHidden];
            return visible && !hidden;
        }
    }
    false
}

#[cfg(not(target_os = "macos"))]
fn window_visible(window: &Window) -> bool { window.is_active() }

#[cfg(target_os = "macos")]
fn hide_window(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    if let RawWindowHandle::AppKit(appkit) = handle.as_raw() {
        unsafe {
            let view = appkit.ns_view.as_ptr() as *mut objc2::runtime::AnyObject;
            let ns_window: *mut objc2::runtime::AnyObject = objc2::msg_send![view, window];
            if !ns_window.is_null() {
                let _: () = objc2::msg_send![ns_window, orderOut: std::ptr::null_mut::<objc2::runtime::AnyObject>()];
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn hide_window(window: &mut Window) {
    window.minimize_window();
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn saved_capture_preview_uses_receipt_identity_not_spatial_order() {
        let page = json!({"cards": [
            {"id": "old", "y": 900, "text": "old card"},
            {"id": "saved", "y": 0, "text": "the acknowledged text"}
        ]});
        let proof = super::capture_proof(&page, "pinned-destination", "saved").unwrap();
        assert_eq!(proof.target, "pinned-destination#saved");
        assert_eq!(proof.lines, ["the acknowledged text"]);
        assert!(super::capture_proof(&page, "pinned-destination", "missing").is_err());
    }

    #[test]
    fn recent_captures_use_capture_time_not_canvas_position() {
        let page = json!({"cards": [
            {"y": 900, "text": "## capture · 2026-12-02 17:00 UTC\n\nold"},
            {"y": 0, "text": "## capture · 2026-12-04 17:00 UTC\n\nnew"}
        ]});
        let rows = super::recent_rows(&page);
        assert!(rows[0].ends_with("new"));
        assert!(rows[1].ends_with("old"));
    }

    #[test]
    fn capture_card_keeps_body_verbatim() {
        let card = super::capture_text("hello\n\nworld");
        assert!(card.ends_with("hello\n\nworld"));
        assert!(card.starts_with("## capture · 20"));
        assert_eq!(super::utc_stamp(0), "1970-01-01 00:00 UTC");
        assert_eq!(super::utc_stamp(1_764_633_600), "2025-12-02 00:00 UTC");
    }

    #[test]
    fn retrieval_summary_carries_length_confidence() {
        let long = "x".repeat(832);
        let summary = super::card_summary(&format!("## capture · x\n\n{long}")).unwrap();
        assert!(summary.starts_with("832 chars · 1 lines · "), "{summary}");
        assert!(summary.ends_with('…'), "{summary}");
        assert_eq!(
            super::card_summary("## capture · x\n\nfirst\nsecond").as_deref(),
            Some("12 chars · 2 lines · first…")
        );
    }

    #[test]
    fn selector_picks_index_id_prefix_or_unique_text() {
        let cards = vec![
            json!({"id":"aaaaaaaa-1","text":"alpha"}),
            json!({"id":"bbbbbbbb-2","text":"the designated idea"}),
        ];
        assert_eq!(super::select_card(&cards, "2").unwrap()["id"], "bbbbbbbb-2");
        assert_eq!(
            super::select_card(&cards, "bbbb").unwrap()["id"],
            "bbbbbbbb-2"
        );
        assert_eq!(
            super::select_card(&cards, "designated").unwrap()["id"],
            "bbbbbbbb-2"
        );
        assert!(super::select_card(&cards, "missing").is_err());
    }

    #[test]
    fn opening_scopes_terminal_states_to_their_attempt() {
        use super::CaptureState;
        // A stale fullscreen or capture failure must not render as current.
        assert!(matches!(
            super::fresh_open_state(&CaptureState::Error("old failure".into()), true),
            Some(CaptureState::Ready)
        ));
        assert!(matches!(
            super::fresh_open_state(&CaptureState::Error("old failure".into()), false),
            Some(CaptureState::Connecting)
        ));
        assert!(matches!(
            super::fresh_open_state(&CaptureState::Captured("done".into()), true),
            Some(CaptureState::Ready)
        ));
        assert!(matches!(
            super::fresh_open_state(&CaptureState::Info("opened x".into()), false),
            Some(CaptureState::Connecting)
        ));
        // In-flight states are still true; leave them alone.
        assert!(super::fresh_open_state(&CaptureState::Connecting, false).is_none());
        assert!(super::fresh_open_state(&CaptureState::Ready, true).is_none());
        assert!(super::fresh_open_state(&CaptureState::NeedsIdentity, false).is_none());
        assert!(super::fresh_open_state(&CaptureState::Capturing, true).is_none());
    }

    #[test]
    fn fullscreen_target_uses_hash_page_form() {
        assert_eq!(
            super::fullscreen_url("http://localhost:5173/", "quick-notes#abc"),
            "http://localhost:5173/#/quick-notes"
        );
        assert_eq!(
            super::fullscreen_url("http://localhost:5173/", "https://example.test/x"),
            "https://example.test/x"
        );
    }

    #[test]
    fn loopback_endpoint_detection_covers_only_local_http() {
        assert_eq!(
            super::loopback_http_endpoint("http://localhost:5173/#/quick-notes"),
            Some(("localhost".into(), 5173))
        );
        assert_eq!(
            super::loopback_http_endpoint("http://127.0.0.1:5199/"),
            Some(("127.0.0.1".into(), 5199))
        );
        assert_eq!(
            super::loopback_http_endpoint("http://[::1]:5199/"),
            Some(("::1".into(), 5199))
        );
        assert_eq!(
            super::loopback_http_endpoint("https://localhost:5173/"),
            None
        );
        assert_eq!(
            super::loopback_http_endpoint("http://example.test:5173/"),
            None
        );
    }

    #[test]
    fn loopback_probe_accepts_an_http_web_app() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0_u8; 128];
            _ = stream.read(&mut buf);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                .unwrap();
        });
        assert_eq!(
            super::probe_loopback_http(&format!("http://127.0.0.1:{port}/")),
            Ok(())
        );
    }
}
