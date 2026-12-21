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
        div, px, rgb, size, App, AppContext, Bounds, Context, IntoElement, ParentElement, Render,
        Styled, Window, WindowBounds, WindowOptions,
    };
    use memex_gpui::ext_client::{DaemonPoller, DaemonUpdate};
    use memex_gpui::rendertree::render_tree_gpui;
    use memex_gpui::shell::{ActiveView, FullAppState};

    struct ShellWindow {
        state: FullAppState,
        poller: DaemonPoller,
    }

    impl ShellWindow {
        fn render_header(&self) -> gpui::Div {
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
                        .child("<"),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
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
                        .child(format!("{}", self.state.inbox_count)),
                )
        }

        fn render_chat(&self) -> gpui::Div {
            let p = self.state.theme.palette();
            let mut body = div().flex().flex_col().flex_1().gap(px(8.0)).p(px(14.0));
            for row in &self.state.timeline {
                body = body.child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .bg(rgb(p.surface))
                        .border_1()
                        .border_color(rgb(p.border))
                        .rounded(px(10.0))
                        .px(px(12.0))
                        .py(px(8.0))
                        .child(div().text_color(rgb(p.fg)).child(row.summary.clone()))
                        .child(
                            div()
                                .text_color(rgb(p.fg_muted))
                                .child(row.timestamp.clone()),
                        ),
                );
            }
            body.child(
                div()
                    .mt_auto()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .bg(rgb(p.surface))
                            .border_1()
                            .border_color(rgb(p.border))
                            .rounded(px(12.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .text_color(rgb(p.fg))
                            .child(format!(
                                "Tasks {}/{}",
                                self.state.tasks_done, self.state.tasks_total
                            )),
                    )
                    .child(
                        div()
                            .bg(rgb(p.surface))
                            .border_1()
                            .border_color(rgb(p.border))
                            .rounded(px(12.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .text_color(rgb(p.warn_fg))
                            .child(format!("{} workers >", self.state.active_workers)),
                    )
                    .child(
                        div()
                            .bg(rgb(p.surface_raised))
                            .border_1()
                            .border_color(rgb(p.border))
                            .rounded(px(16.0))
                            .px(px(14.0))
                            .py(px(12.0))
                            .text_color(rgb(p.fg_muted))
                            .child(if self.state.composer_text.is_empty() {
                                "Ask anything".to_owned()
                            } else {
                                self.state.composer_text.clone()
                            }),
                    ),
            )
        }

        fn render_needs_you(&self) -> gpui::Div {
            let p = self.state.theme.palette();
            let mut body = div().flex().flex_col().flex_1().gap(px(12.0)).p(px(16.0));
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
                            .child(dec.description.clone()),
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
                    for opt in &step.options {
                        let mut row = div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .bg(rgb(p.surface_raised))
                            .border_1()
                            .border_color(rgb(p.border))
                            .rounded(px(10.0))
                            .p(px(10.0))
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
                    body = body.child(card);
                }
            }
            body.child(
                div()
                    .mt_auto()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .child(div().text_color(rgb(p.fg_muted)).child("Not now"))
                    .child(div().text_color(rgb(p.fg_muted)).child(format!(
                        "{}/{}",
                        self.state.step_idx + 1,
                        self.state
                            .active_decision()
                            .map(|d| d.steps.len().max(1))
                            .unwrap_or(1)
                    )))
                    .child(div().text_color(rgb(p.fg)).child("Skip")),
            )
        }

        fn render_workspace(&self) -> gpui::Div {
            let p = self.state.theme.palette();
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
                        .child(render_tree_gpui(&self.state.render_tree, p))
                        .child(
                            div()
                                .text_color(rgb(p.fg))
                                .child(self.state.rope_card.text()),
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
                            "PTY {}x{} | readback={} B",
                            self.state.tty_pane.cols,
                            self.state.tty_pane.rows,
                            self.state.shokado.cpu_readback_bytes
                        ))),
                )
        }
    }

    impl Render for ShellWindow {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            for update in self.poller.drain_updates() {
                if let DaemonUpdate::StateChanged(next) = update {
                    self.state.daemon_state = next;
                }
            }
            let p = self.state.theme.palette();
            let content = match self.state.view {
                ActiveView::AgentChat => self.render_chat(),
                ActiveView::NeedsYou => self.render_needs_you(),
                ActiveView::WorkspaceSplit => self.render_workspace(),
            };
            div()
                .flex()
                .flex_col()
                .size_full()
                .bg(rgb(p.bg))
                .text_color(rgb(p.fg))
                .child(self.render_header())
                .child(content)
        }
    }

    pub fn run(daemon_addr: String, token: Option<String>) {
        gpui_platform::application().run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
            let poller = DaemonPoller::spawn(daemon_addr.clone(), token.clone());
            let mut state = FullAppState::new();
            state.daemon_state = poller.state();
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| ShellWindow { state, poller }),
            )
            .expect("open memex-gpui window");
        });
    }
}
