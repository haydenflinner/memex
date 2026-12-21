//! `memex-gpui` — native 1-frame GPUI desktop shell (Full-App Mode).
//!
//! CLI flags:
//! - `--bench` — run the 4-workload `p50`/`p95`/`p99` latency harness
//! - `--samples N` — sample count per workload (default `500`)
//! - `--json` — emit benchmark report as JSON (default prints Markdown + JSON)
//! - `--markdown` — emit benchmark report as Markdown only
//! - `--daemon HOST:PORT` — loopback `ExternalDaemonAdapter` / `memex-agentsd`
//! - `--token TOKEN` — bearer token for daemon requests
//! - `--capture-scene <derby|surf3d|voxelroyale|blender-live-game>` — render
//!   headless native `wgpu 30` frames and write PNG + JSON telemetry
//! - `--out DIR` — output directory for `--capture-scene` (default `scene3d-capture`)
//! - `--width N` / `--height N` — capture resolution (default `1280x720`)
//! - `--frames N` — number of frames to simulate & render (default `4`)
//! - `--glb PATH` — optional `.glb` asset to hot-swap onto `hero-kart` (repeatable)
//! - `--post PRESET` — optional post-pass override (`none|bloom|comic|halftone`)
//! - `--save-all-frames` — save every rendered frame PNG in addition to the final frame

use memex_gpui::bench::run_bench;
#[cfg(not(feature = "gpui"))]
use memex_gpui::ext_client::ExternalDaemonClient;
use memex_gpui::ext_client::DEFAULT_DAEMON_ADDR;
use memex_gpui::scene3d::{run_headless_capture, CaptureConfig, ScenePreset};
#[cfg(not(feature = "gpui"))]
use memex_gpui::shell::FullAppState;
use std::env;
use std::path::PathBuf;

struct CliArgs {
    bench: bool,
    samples: usize,
    json_only: bool,
    markdown_only: bool,
    daemon: String,
    token: Option<String>,
    capture_scene: Option<String>,
    out_dir: PathBuf,
    width: u32,
    height: u32,
    frames: u32,
    glb_paths: Vec<PathBuf>,
    post_override: Option<String>,
    save_all_frames: bool,
}

fn parse_args(args: &[String]) -> CliArgs {
    let mut out = CliArgs {
        bench: false,
        samples: 500,
        json_only: false,
        markdown_only: false,
        daemon: DEFAULT_DAEMON_ADDR.to_owned(),
        token: None,
        capture_scene: None,
        out_dir: PathBuf::from("scene3d-capture"),
        width: 1280,
        height: 720,
        frames: 4,
        glb_paths: Vec::new(),
        post_override: None,
        save_all_frames: false,
    };
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--bench" => out.bench = true,
            "--json" => out.json_only = true,
            "--markdown" => out.markdown_only = true,
            "--save-all-frames" => out.save_all_frames = true,
            "--samples" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<usize>().ok()) {
                    out.samples = v.max(16);
                    i += 1;
                }
            }
            "--daemon" => {
                if let Some(v) = args.get(i + 1) {
                    out.daemon = v.clone();
                    i += 1;
                }
            }
            "--token" => {
                if let Some(v) = args.get(i + 1) {
                    out.token = Some(v.clone());
                    i += 1;
                }
            }
            "--capture-scene" => {
                if let Some(v) = args.get(i + 1) {
                    out.capture_scene = Some(v.clone());
                    i += 1;
                }
            }
            "--out" => {
                if let Some(v) = args.get(i + 1) {
                    out.out_dir = PathBuf::from(v);
                    i += 1;
                }
            }
            "--width" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<u32>().ok()) {
                    out.width = v.max(64);
                    i += 1;
                }
            }
            "--height" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<u32>().ok()) {
                    out.height = v.max(64);
                    i += 1;
                }
            }
            "--frames" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<u32>().ok()) {
                    out.frames = v.max(1);
                    i += 1;
                }
            }
            "--glb" => {
                if let Some(v) = args.get(i + 1) {
                    out.glb_paths.push(PathBuf::from(v));
                    i += 1;
                }
            }
            "--post" => {
                if let Some(v) = args.get(i + 1) {
                    out.post_override = Some(v.clone());
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn main() {
    let raw: Vec<String> = env::args().collect();
    let cfg = parse_args(&raw);

    if let Some(scene_name) = cfg.capture_scene {
        let preset = match ScenePreset::parse(&scene_name) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("memex-gpui --capture-scene error: {e}");
                std::process::exit(2);
            }
        };
        let cap = CaptureConfig {
            scene: preset,
            out_dir: cfg.out_dir,
            width: cfg.width,
            height: cfg.height,
            frames: cfg.frames,
            glb_paths: cfg.glb_paths,
            post_override: cfg.post_override,
            save_all_frames: cfg.save_all_frames,
        };
        match run_headless_capture(&cap) {
            Ok(report) => {
                let json =
                    serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_owned());
                println!("{json}");
                return;
            }
            Err(e) => {
                eprintln!("memex-gpui --capture-scene failed: {e}");
                std::process::exit(1);
            }
        }
    }

    if cfg.bench {
        let report = run_bench(cfg.samples);
        if cfg.json_only {
            println!("{}", report.to_json());
        } else if cfg.markdown_only {
            println!("{}", report.to_markdown());
        } else {
            println!("{}", report.to_markdown());
            println!("```json\n{}\n```", report.to_json());
        }
        if !report.all_passed {
            std::process::exit(1);
        }
        return;
    }

    #[cfg(feature = "gpui")]
    {
        gpui_shell::run(cfg.daemon, cfg.token);
    }

    #[cfg(not(feature = "gpui"))]
    {
        let mut client = ExternalDaemonClient::new(cfg.daemon, cfg.token);
        let mut state = FullAppState::new();
        if client.get_json("/health").is_ok() {
            state.daemon_state = client.state;
        }
        println!(
            "memex-gpui headless ready (backend: {}, reader_chrome: {}, view: {}, daemon: {}, theme: {})",
            state.shokado.backend.label(),
            state.reader_chrome,
            state.view.title(),
            state.daemon_state.label(),
            state.theme.label()
        );
        println!(
            "Build with `--features gpui` to launch the native 120 Hz window, or pass `--bench` to run latency gates."
        );
    }
}

#[cfg(feature = "gpui")]
mod gpui_shell {
    use gpui::{
        div, px, rgb, size, App, AppContext, Bounds, Context, FocusHandle, InteractiveElement,
        IntoElement, KeyDownEvent, MouseButton, ParentElement, Render, Styled, Task, Window,
        WindowBounds, WindowOptions,
    };
    use memex_gpui::doc_worker::{DocWorker, WorkerJob};
    use memex_gpui::ext_client::{DaemonPoller, DaemonState, ExternalDaemonClient};
    use memex_gpui::rendertree::{render_tree_gpui, RtEvent};
    use memex_gpui::rope_card::{CardDelta, RopeCard, VimMode};
    use memex_gpui::shell::{ActiveView, FullAppState};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    struct ShellWindow {
        state: FullAppState,
        poller: DaemonPoller,
        daemon_client: ExternalDaemonClient,
        doc_worker: DocWorker,
        delta_rx: mpsc::Receiver<CardDelta>,
        composer_focus: FocusHandle,
        rope_focus: FocusHandle,
        _poll_task: Task<()>,
    }

    fn keystroke_to_rope_key(ev: &KeyDownEvent) -> Option<String> {
        let k = ev.keystroke.key.as_str();
        match k {
            "escape" => Some("Escape".to_owned()),
            "backspace" => Some("Backspace".to_owned()),
            "enter" => Some("Enter".to_owned()),
            _ => ev
                .keystroke
                .key_char
                .clone()
                .filter(|s| s.chars().count() == 1)
                .or_else(|| {
                    if k.chars().count() == 1 {
                        Some(k.to_owned())
                    } else {
                        None
                    }
                }),
        }
    }

    impl ShellWindow {
        fn new(daemon_addr: String, token: Option<String>, cx: &mut Context<Self>) -> Self {
            let poller = DaemonPoller::spawn(daemon_addr.clone(), token.clone());
            let daemon_client = ExternalDaemonClient::new(daemon_addr, token);
            let doc_worker = DocWorker::spawn(64);
            let (delta_tx, delta_rx) = mpsc::sync_channel::<CardDelta>(64);

            let mut state = FullAppState::new();
            state.daemon_state = poller.state();
            state.rope_card = RopeCard::new("card-main", "").with_delta_sender(delta_tx);

            let composer_focus = cx.focus_handle();
            let rope_focus = cx.focus_handle();

            let weak = cx.weak_entity();
            let mut async_app = cx.to_async();
            let _poll_task = cx.foreground_executor().spawn(async move {
                loop {
                    async_app
                        .background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                    let alive = weak
                        .update(&mut async_app, |this: &mut ShellWindow, cx| {
                            if this.pump_background_events() {
                                cx.notify();
                            }
                        })
                        .is_ok();
                    if !alive {
                        break;
                    }
                }
            });

            Self {
                state,
                poller,
                daemon_client,
                doc_worker,
                delta_rx,
                composer_focus,
                rope_focus,
                _poll_task,
            }
        }

        fn pump_background_events(&mut self) -> bool {
            let mut changed = false;
            for update in self.poller.drain_updates() {
                if self.state.apply_daemon_update(update) {
                    changed = true;
                }
            }
            while let Ok(delta) = self.delta_rx.try_recv() {
                let _ = self.doc_worker.try_submit(WorkerJob::ApplyDelta(delta));
            }
            for ev in self.doc_worker.drain_events() {
                if self.state.apply_worker_event(ev) {
                    changed = true;
                }
            }
            changed
        }

        fn render_header(&self, cx: &mut Context<Self>) -> gpui::Div {
            let p = self.state.theme.palette();
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(14.0))
                .py(px(10.0))
                .border_b_1()
                .border_color(rgb(p.border))
                .child(
                    div()
                        .bg(rgb(p.surface))
                        .text_color(rgb(p.fg))
                        .rounded(px(999.0))
                        .px(px(10.0))
                        .py(px(4.0))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.state.view = this.state.view.prev();
                                cx.notify();
                            }),
                        )
                        .child("<"),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.state.view = this.state.view.next();
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .text_color(rgb(p.fg))
                                .font_weight(gpui::FontWeight::BOLD)
                                .child(self.state.view.title()),
                        )
                        .child(div().text_color(rgb(p.fg_muted)).child(
                            if self.state.view == ActiveView::NeedsYou {
                                self.state.header_badge_text()
                            } else {
                                self.state.daemon_state.label().to_owned()
                            },
                        )),
                )
                .child(
                    div()
                        .bg(rgb(p.surface))
                        .text_color(rgb(p.fg))
                        .rounded(px(999.0))
                        .px(px(10.0))
                        .py(px(4.0))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.state.view = ActiveView::NeedsYou;
                                cx.notify();
                            }),
                        )
                        .child(format!("{}", self.state.inbox_count)),
                )
        }

        fn render_chat(&self, cx: &mut Context<Self>) -> gpui::Div {
            let p = self.state.theme.palette();
            let connected = self.state.daemon_state == DaemonState::Connected;
            let mut body = div().flex().flex_col().flex_1().gap(px(8.0)).p(px(14.0));

            if !connected {
                body = body.child(
                    div()
                        .bg(rgb(p.surface_raised))
                        .border_1()
                        .border_color(rgb(p.warn_fg))
                        .rounded(px(10.0))
                        .px(px(12.0))
                        .py(px(8.0))
                        .text_color(rgb(p.warn_fg))
                        .child(
                            "DISCONNECTED — start local memex-agentsd or pass --daemon HOST:PORT.",
                        ),
                );
            }
            if let Some(ref notice) = self.state.status_notice {
                body = body.child(
                    div()
                        .bg(rgb(p.surface))
                        .border_1()
                        .border_color(rgb(p.border))
                        .rounded(px(8.0))
                        .px(px(10.0))
                        .py(px(6.0))
                        .text_color(rgb(p.fg_muted))
                        .child(notice.clone()),
                );
            }
            if self.state.timeline.is_empty() {
                body = body.child(
                    div()
                        .bg(rgb(p.surface))
                        .border_1()
                        .border_color(rgb(p.border))
                        .rounded(px(10.0))
                        .px(px(12.0))
                        .py(px(10.0))
                        .text_color(rgb(p.fg_muted))
                        .child(if connected {
                            "Connected. No messages yet."
                        } else {
                            "No live timeline events while disconnected."
                        }),
                );
            } else {
                for (idx, row) in self.state.timeline.iter().enumerate() {
                    let mut card = div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .bg(rgb(p.surface))
                        .border_1()
                        .border_color(rgb(p.border))
                        .rounded(px(10.0))
                        .px(px(12.0))
                        .py(px(8.0))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.state.toggle_row(idx);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .child(div().text_color(rgb(p.fg)).child(row.summary.clone()))
                                .child(
                                    div()
                                        .text_color(rgb(p.fg_muted))
                                        .child(row.timestamp.clone()),
                                ),
                        );
                    if !row.collapsed {
                        if let Some(ref detail) = row.detail {
                            card =
                                card.child(div().text_color(rgb(p.fg_muted)).child(detail.clone()));
                        }
                    }
                    body = body.child(card);
                }
            }

            let mut tasks_pill = div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(rgb(p.border))
                .rounded(px(12.0))
                .px(px(12.0))
                .py(px(8.0))
                .text_color(rgb(p.fg))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.state.tasks_expanded = !this.state.tasks_expanded;
                        cx.notify();
                    }),
                )
                .child(format!(
                    "Tasks {}/{}",
                    self.state.tasks_done, self.state.tasks_total
                ));
            if self.state.tasks_expanded {
                tasks_pill = tasks_pill.child(div().text_color(rgb(p.fg_muted)).child(
                    if self.state.tasks_total == 0 {
                        "No live tasks reported by daemon.".to_owned()
                    } else {
                        format!(
                            "{} completed of {} active tasks",
                            self.state.tasks_done, self.state.tasks_total
                        )
                    },
                ));
            }

            let composer_row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .track_focus(&self.composer_focus)
                        .bg(rgb(p.surface_raised))
                        .border_1()
                        .border_color(rgb(p.border))
                        .rounded(px(16.0))
                        .px(px(14.0))
                        .py(px(12.0))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                window.focus(&this.composer_focus, cx);
                                cx.notify();
                            }),
                        )
                        .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                            match ev.keystroke.key.as_str() {
                                "enter" => {
                                    let _ = this.state.submit_composer_to(&mut this.daemon_client);
                                    cx.notify();
                                }
                                "backspace" => {
                                    if this.state.pop_composer_char() {
                                        cx.notify();
                                    }
                                }
                                _ => {
                                    if let Some(ch) = ev.keystroke.key_char.as_deref() {
                                        if !ev.keystroke.modifiers.platform
                                            && !ev.keystroke.modifiers.control
                                        {
                                            this.state.push_composer_text(ch);
                                            cx.notify();
                                        }
                                    }
                                }
                            }
                        }))
                        .text_color(rgb(if self.state.composer_text.is_empty() {
                            p.fg_muted
                        } else {
                            p.fg
                        }))
                        .child(if self.state.composer_text.is_empty() {
                            if connected {
                                "Ask anything (click to type, Enter to send)".to_owned()
                            } else {
                                "Connect daemon to send messages".to_owned()
                            }
                        } else {
                            self.state.composer_text.clone()
                        }),
                )
                .child(
                    div()
                        .bg(rgb(if connected {
                            p.accent
                        } else {
                            p.surface_raised
                        }))
                        .text_color(rgb(if connected { p.fg } else { p.fg_muted }))
                        .rounded(px(12.0))
                        .px(px(14.0))
                        .py(px(10.0))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let _ = this.state.submit_composer_to(&mut this.daemon_client);
                                cx.notify();
                            }),
                        )
                        .child("Send"),
                );

            body.child(
                div()
                    .mt_auto()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(tasks_pill)
                    .child(
                        div()
                            .bg(rgb(p.surface))
                            .border_1()
                            .border_color(rgb(p.border))
                            .rounded(px(12.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .text_color(rgb(p.warn_fg))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.state.view = ActiveView::WorkspaceSplit;
                                    cx.notify();
                                }),
                            )
                            .child(format!("{} workers >", self.state.active_workers)),
                    )
                    .child(composer_row),
            )
        }

        fn render_needs_you(&self, cx: &mut Context<Self>) -> gpui::Div {
            let p = self.state.theme.palette();
            let mut body = div().flex().flex_col().flex_1().gap(px(12.0)).p(px(16.0));
            if let Some(ref notice) = self.state.status_notice {
                body = body.child(
                    div()
                        .bg(rgb(p.surface))
                        .border_1()
                        .border_color(rgb(p.border))
                        .rounded(px(8.0))
                        .px(px(10.0))
                        .py(px(6.0))
                        .text_color(rgb(p.fg_muted))
                        .child(notice.clone()),
                );
            }
            if let Some(dec) = self.state.active_decision() {
                body = body
                    .child(
                        div()
                            .text_color(rgb(p.fg))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(dec.title.clone()),
                    )
                    .child(
                        div()
                            .text_color(rgb(p.fg_muted))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.state.toggle_description();
                                    cx.notify();
                                }),
                            )
                            .child(if self.state.description_expanded {
                                dec.description.clone()
                            } else {
                                format!("{} (click to toggle)", dec.description)
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .bg(rgb(p.surface))
                            .border_1()
                            .border_color(rgb(p.border))
                            .rounded(px(12.0))
                            .p(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .justify_between()
                                    .child(div().text_color(rgb(p.fg_muted)).child("Status"))
                                    .child(
                                        div().text_color(rgb(p.warn_fg)).child(dec.status.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .justify_between()
                                    .child(div().text_color(rgb(p.fg_muted)).child("Chat"))
                                    .child(
                                        div().text_color(rgb(p.fg)).child(dec.chat_label.clone()),
                                    ),
                            ),
                    );

                if dec.steps.len() > 1 {
                    let mut tabs = div().flex().flex_row().gap(px(6.0));
                    for (idx, step) in dec.steps.iter().enumerate() {
                        let active = idx == self.state.step_idx;
                        tabs = tabs.child(
                            div()
                                .bg(rgb(if active { p.accent } else { p.surface }))
                                .text_color(rgb(p.fg))
                                .rounded(px(8.0))
                                .px(px(10.0))
                                .py(px(4.0))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.state.select_step(idx);
                                        cx.notify();
                                    }),
                                )
                                .child(step.tab_label.clone()),
                        );
                    }
                    body = body.child(tabs);
                }

                if let Some(step) = dec.steps.get(self.state.step_idx) {
                    let mut card = div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .bg(rgb(p.surface))
                        .border_1()
                        .border_color(rgb(p.border))
                        .rounded(px(14.0))
                        .p(px(14.0))
                        .child(
                            div()
                                .text_color(rgb(p.fg))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(step.question.clone()),
                        );
                    for (opt_idx, opt) in step.options.iter().enumerate() {
                        let selected = step.selected_option == Some(opt_idx);
                        let mut row = div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .bg(rgb(p.surface_raised))
                            .border_1()
                            .border_color(rgb(if selected { p.accent } else { p.border }))
                            .rounded(px(10.0))
                            .p(px(10.0))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.state.select_option(opt_idx);
                                    cx.notify();
                                }),
                            )
                            .child(div().text_color(rgb(p.fg)).child(opt.label.clone()));
                        if opt.recommended {
                            row = row.child(
                                div()
                                    .bg(rgb(p.ok_bg))
                                    .text_color(rgb(p.ok_fg))
                                    .rounded(px(999.0))
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .child("Recommended"),
                            );
                        }
                        card = card.child(row);
                    }
                    card = card.child(
                        div()
                            .bg(rgb(p.accent))
                            .text_color(rgb(p.fg))
                            .rounded(px(10.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    let _ = this
                                        .state
                                        .submit_active_decision_to(&mut this.daemon_client);
                                    cx.notify();
                                }),
                            )
                            .child("Submit answer"),
                    );
                    body = body.child(card);
                }
            } else {
                body = body.child(
                    div()
                        .bg(rgb(p.surface))
                        .border_1()
                        .border_color(rgb(p.border))
                        .rounded(px(12.0))
                        .p(px(16.0))
                        .text_color(rgb(p.fg_muted))
                        .child(if self.state.daemon_state == DaemonState::Connected {
                            "No decisions pending."
                        } else {
                            "DISCONNECTED — connect to local daemon to load pending decisions."
                        }),
                );
            }

            body.child(
                div()
                    .mt_auto()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .child(
                        div()
                            .text_color(rgb(p.fg_muted))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.state.view = ActiveView::AgentChat;
                                    cx.notify();
                                }),
                            )
                            .child("Not now"),
                    )
                    .child(div().text_color(rgb(p.fg_muted)).child(format!(
                        "{}/{}",
                        self.state.step_idx + 1,
                        self.state
                            .active_decision()
                            .map(|d| d.steps.len().max(1))
                            .unwrap_or(1)
                    )))
                    .child(
                        div()
                            .text_color(rgb(p.fg))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.state.skip_decision();
                                    cx.notify();
                                }),
                            )
                            .child("Skip"),
                    ),
            )
        }

        fn render_workspace(&self, cx: &mut Context<Self>) -> gpui::Div {
            let p = self.state.theme.palette();
            let entity = cx.entity().downgrade();
            let on_rt_event: Arc<dyn Fn(RtEvent, &mut Window, &mut App)> =
                Arc::new(move |ev: RtEvent, _window: &mut Window, app: &mut App| {
                    let _ = entity.update(app, |this, cx| {
                        this.state.handle_rt_event(ev.clone());
                        cx.notify();
                    });
                });

            let mode_label = match self.state.rope_card.mode {
                VimMode::Normal => "NORMAL",
                VimMode::Insert => "INSERT",
                VimMode::VisualLine => "VISUAL",
            };
            let (line, col) = self.state.rope_card.line_col();
            let rope_text = self.state.rope_card.text();

            let mut tty_box = div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .bg(rgb(p.bg))
                .border_1()
                .border_color(rgb(p.border))
                .rounded(px(8.0))
                .p(px(8.0))
                .child(div().text_color(rgb(p.fg_muted)).child(format!(
                    "PTY {}x{} | seq={}",
                    self.state.tty_pane.cols,
                    self.state.tty_pane.rows,
                    self.state.tty_pane.last_seq
                )));
            if self.state.tty_pane.has_live_output() {
                for row_text in self.state.tty_pane.render_lines() {
                    if !row_text.is_empty() {
                        tty_box = tty_box.child(div().text_color(rgb(p.fg)).child(row_text));
                    }
                }
            } else {
                tty_box = tty_box.child(div().text_color(rgb(p.fg_muted)).child(
                    "PTY disconnected — attach a live tty session to stream terminal cells.",
                ));
            }

            div()
                .flex()
                .flex_row()
                .flex_1()
                .gap(px(10.0))
                .p(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap(px(8.0))
                        .bg(rgb(p.surface))
                        .border_1()
                        .border_color(rgb(p.border))
                        .rounded(px(12.0))
                        .p(px(12.0))
                        .child(render_tree_gpui(&self.state.render_tree, p, on_rt_event))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .track_focus(&self.rope_focus)
                                .bg(rgb(p.bg))
                                .border_1()
                                .border_color(rgb(p.border))
                                .rounded(px(8.0))
                                .p(px(10.0))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        window.focus(&this.rope_focus, cx);
                                        cx.notify();
                                    }),
                                )
                                .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                                    if let Some(key) = keystroke_to_rope_key(ev) {
                                        if this.state.rope_card.handle_key(&key) {
                                            let _ = this.pump_background_events();
                                            cx.notify();
                                        }
                                    }
                                }))
                                .child(div().text_color(rgb(p.fg_muted)).child(format!(
                                    "RopeCard [{}] {}:{} (rev {}, committed {})",
                                    mode_label,
                                    line + 1,
                                    col + 1,
                                    self.state.rope_card.rev,
                                    self.state.committed_rev
                                )))
                                .child(div().text_color(rgb(p.fg)).child(
                                    if rope_text.is_empty() {
                                        "Click to focus RopeCard (press 'i' to insert text)"
                                            .to_owned()
                                    } else {
                                        rope_text
                                    },
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap(px(8.0))
                        .bg(rgb(p.surface))
                        .border_1()
                        .border_color(rgb(p.border))
                        .rounded(px(12.0))
                        .p(px(12.0))
                        .child(
                            div()
                                .text_color(rgb(p.ok_fg))
                                .child(self.state.shokado.backend.label()),
                        )
                        .child(div().text_color(rgb(p.fg_muted)).child(format!(
                            "Shokado frames={} | scenes={} | readback={} B",
                            self.state.shokado.frames_presented,
                            self.state.shokado.scene_frames_ingested,
                            self.state.shokado.cpu_readback_bytes
                        )))
                        .child(tty_box),
                )
        }
    }

    impl Render for ShellWindow {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let _ = self.pump_background_events();
            let p = self.state.theme.palette();
            let content = match self.state.view {
                ActiveView::AgentChat => self.render_chat(cx),
                ActiveView::NeedsYou => self.render_needs_you(cx),
                ActiveView::WorkspaceSplit => self.render_workspace(cx),
            };
            div()
                .flex()
                .flex_col()
                .size_full()
                .bg(rgb(p.bg))
                .text_color(rgb(p.fg))
                .child(self.render_header(cx))
                .child(content)
        }
    }

    pub fn run(daemon_addr: String, token: Option<String>) {
        gpui_platform::application().run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
            let addr = daemon_addr.clone();
            let tok = token.clone();
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| cx.new(|cx| ShellWindow::new(addr, tok, cx)),
            )
            .expect("open memex-gpui window");
        });
    }
}
