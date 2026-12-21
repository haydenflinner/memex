//! Uniform thin-host capability manifest (`memex.host.v1`) for macOS.
//!
//! Exposes a strict, origin-gated JSON protocol alongside `memexProject` and
//! `memexLlm` over `WKScriptMessageHandlerWithReply`. Uses zero external
//! Cargo dependencies beyond `serde_json` already in `host/mac/Cargo.toml`.

use crate::agents_sock::AgentsSupervisor;
use crate::notify::MacNeedsYouNotifier;
use crate::quick_panel::{
    check_surface_keycard, clamp_bounds_to_screen, clipboard_read, clipboard_write,
    dictation_focus_status, format_daily_append_line, frontmost_url, notify_send_with_options,
    ocr_recognize, scrub_secret_text, surface_clipboard_read_write, surface_frontmost_context,
    surface_ocr_image, surface_screenshot_region, surface_selection_text, validate_daily_date,
    PanelShapeConfig, PanelSlotKind, PanelSlotSpec, QuickPanelState, ScreenFrame, CAP_CLIPBOARD,
    CAP_DAILY, CAP_FRONTMOST, CAP_OCR, CAP_SCREEN,
};
use serde_json::{json, Value};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

// r[impl host.window.cap-manifest]
// r[impl host.window.home-landing]
// r[impl host.window.origin-gate]
// r[impl memex.agents.mac-supervision]

pub const HOST_PROTOCOL: &str = "memex.host.v1";
pub const QUICK_PANEL_TITLE: &str = "Memex";

#[derive(Clone, Debug, PartialEq)]
pub struct WindowBounds {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl WindowBounds {
    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            x: v.get("x")?.as_f64()?,
            y: v.get("y")?.as_f64()?,
            w: v.get("w")?.as_f64()?.max(120.0),
            h: v.get("h")?.as_f64()?.max(80.0),
        })
    }

    pub fn to_json(&self) -> Value {
        json!({ "x": self.x, "y": self.y, "w": self.w, "h": self.h })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowHome {
    pub page: String,
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
    pub mode: String,
    pub bounds: Option<WindowBounds>,
}

impl Default for WindowHome {
    fn default() -> Self {
        Self {
            page: "welcome".to_string(),
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
            mode: "canvas".to_string(),
            bounds: Some(WindowBounds {
                x: 80.0,
                y: 60.0,
                w: 1280.0,
                h: 840.0,
            }),
        }
    }
}

impl WindowHome {
    pub fn from_json(v: &Value) -> Option<Self> {
        let page = v.get("page").and_then(Value::as_str)?.trim();
        if page.is_empty() {
            return None;
        }
        let zoom = v
            .get("zoom")
            .and_then(Value::as_f64)
            .unwrap_or(1.0)
            .clamp(0.25, 4.0);
        let mode = v
            .get("mode")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("document")
            .to_string();
        let bounds = v.get("bounds").and_then(WindowBounds::from_json);
        Some(Self {
            page: page.to_string(),
            x: v.get("x").and_then(Value::as_f64).unwrap_or(0.0),
            y: v.get("y").and_then(Value::as_f64).unwrap_or(0.0),
            zoom,
            mode,
            bounds,
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "page": self.page,
            "x": self.x,
            "y": self.y,
            "zoom": self.zoom,
            "mode": self.mode,
            "bounds": self.bounds.as_ref().map(WindowBounds::to_json),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CapDesc {
    pub name: &'static str,
    pub scope: &'static str,
    pub params_schema: &'static str,
    pub description: &'static str,
    pub available: bool,
}

impl CapDesc {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "scope": self.scope,
            "params_schema": self.params_schema,
            "description": self.description,
            "available": self.available,
        })
    }
}

/// Complete thin-host capability manifest for macOS (`MacMain` / `MacQuick`).
pub fn mac_capabilities() -> Vec<CapDesc> {
    vec![
        CapDesc {
            name: "window.state",
            scope: "window",
            params_schema: "{}",
            description: "Read current page, viewport, bounds, and focus state.",
            available: true,
        },
        CapDesc {
            name: "window.set_home",
            scope: "window",
            params_schema: r#"{"page":"str","x":"f64","y":"f64","zoom":"f64","mode":"str","bounds":"WindowBounds?"}"#,
            description: "Persist durable landing frame for boot and Option-Space summon.",
            available: true,
        },
        CapDesc {
            name: "window.bounds",
            scope: "window",
            params_schema: r#"{"x":"f64","y":"f64","w":"f64","h":"f64"}"#,
            description: "Read or update the NSWindow frame.",
            available: true,
        },
        CapDesc {
            name: "window.show",
            scope: "window",
            params_schema: "{}",
            description: "Show the Memex window.",
            available: true,
        },
        CapDesc {
            name: "window.hide",
            scope: "window",
            params_schema: "{}",
            description: "Hide the Memex window.",
            available: true,
        },
        CapDesc {
            name: "window.focus",
            scope: "window",
            params_schema: "{}",
            description: "Bring the Memex window to the front.",
            available: true,
        },
        CapDesc {
            name: "window.list_displays",
            scope: "window",
            params_schema: r#"{"displays":"DisplayInfo[]?","keycard":"object"}"#,
            description: "List connected display frames/work-areas (Keycard cap.window).",
            available: true,
        },
        CapDesc {
            name: "window.tile_active",
            scope: "window",
            params_schema: r#"{"preset":"str","display_id":"str?","gap_px":"f64?","app":"str?","dry_run":"bool?","keycard":"object"}"#,
            description: "Tile the active or named app window using deterministic presets (Keycard cap.window).",
            available: true,
        },
        CapDesc {
            name: "window.apply_workspace",
            scope: "window",
            params_schema: r#"{"name":"str","gap_px":"f64?","zones":"Zone[]","dry_run":"bool?","keycard":"object"}"#,
            description: "Position named multi-app windows and Floating Daily Note (win-mac-daily) (Keycard cap.window).",
            available: true,
        },
        CapDesc {
            name: "window.list_apps",
            scope: "window",
            params_schema: r#"{"dry_run":"bool?","keycard":"object"}"#,
            description: "List running visible app bundle identifiers and names fail-closed (Keycard cap.window).",
            available: true,
        },
        CapDesc {
            name: "panel.quick_summon",
            scope: "panel",
            params_schema: r#"{"shortcut":"Option-Space"}"#,
            description: "Summon the Memex quick panel at its saved WindowHome.",
            available: true,
        },
        CapDesc {
            name: "panel.quick_hide",
            scope: "panel",
            params_schema: "{}",
            description: "Hide the Memex quick panel without dropping its session.",
            available: true,
        },
        CapDesc {
            name: "panel.quick_toggle",
            scope: "panel",
            params_schema: "{}",
            description: "Toggle the Memex quick panel visibility.",
            available: true,
        },
        CapDesc {
            name: "panel.daily_summon",
            scope: "panel",
            params_schema: r#"{"screen":"WindowBounds?"}"#,
            description: "Summon the Floating Daily Note sticky panel (win-mac-daily).",
            available: true,
        },
        CapDesc {
            name: "panel.daily_hide",
            scope: "panel",
            params_schema: "{}",
            description: "Hide the Floating Daily Note panel without dropping its session.",
            available: true,
        },
        CapDesc {
            name: "panel.daily_toggle",
            scope: "panel",
            params_schema: r#"{"screen":"WindowBounds?"}"#,
            description: "Toggle the Floating Daily Note panel visibility.",
            available: true,
        },
        CapDesc {
            name: "panel.daily_pin",
            scope: "panel",
            params_schema: r#"{"pinned":"bool?"}"#,
            description: "Set or toggle always-on-top pin state for Floating Daily Note.",
            available: true,
        },
        CapDesc {
            name: "panel.daily_hotkey",
            scope: "panel",
            params_schema: r#"{"shortcut":"str"}"#,
            description: "Configure Floating Daily Note hotkey (rejects Option+Space and Option+A).",
            available: true,
        },
        CapDesc {
            name: "panel.daily_open_full",
            scope: "panel",
            params_schema: r#"{"page":"str"}"#,
            description: "Focus the full Memex window and open a daily/YYYY-MM-DD page.",
            available: true,
        },
        CapDesc {
            name: "panel.shaped_summon",
            scope: "panel",
            params_schema: r#"{"screen":"WindowBounds?","shape":"PanelShapeConfig?"}"#,
            description: "Summon the opt-in shaped transparent NSPanel (setOpaque:NO, NSColor.clearColor, setHasShadow:NO).",
            available: true,
        },
        CapDesc {
            name: "panel.shaped_hide",
            scope: "panel",
            params_schema: "{}",
            description: "Hide the shaped transparent NSPanel without dropping its web session.",
            available: true,
        },
        CapDesc {
            name: "panel.shaped_toggle",
            scope: "panel",
            params_schema: r#"{"screen":"WindowBounds?"}"#,
            description: "Toggle the shaped transparent NSPanel visibility.",
            available: true,
        },
        CapDesc {
            name: "panel.shaped_config",
            scope: "panel",
            params_schema: r#"{"transparent":"bool","has_shadow":"bool?","click_through_clear":"bool?","movable_by_background":"bool?","silhouette_svg":"str?"}"#,
            description: "Update shaped transparent NSPanel opacity, shadow, and silhouette hit-through options.",
            available: true,
        },
        CapDesc {
            name: "panel.slot_register",
            scope: "panel",
            params_schema: r#"{"window_id":"str","kind":"str","title":"str","home":"WindowHome?"}"#,
            description: "Register a sibling floating panel slot (for example Daily Note).",
            available: true,
        },
        CapDesc {
            name: "panel.slot_list",
            scope: "panel",
            params_schema: "{}",
            description: "List registered floating panel slots and their WindowHome state.",
            available: true,
        },
        CapDesc {
            name: "dictation.focus",
            scope: "context",
            params_schema: r#"{"role":"str?"}"#,
            description: "Check whether the focused element is a dictation-ready text target.",
            available: true,
        },
        CapDesc {
            name: "clipboard.read",
            scope: "clipboard",
            params_schema: "{}",
            description: "Read plain text from NSPasteboard.",
            available: true,
        },
        CapDesc {
            name: "clipboard.write",
            scope: "clipboard",
            params_schema: r#"{"text":"str"}"#,
            description: "Write plain text to NSPasteboard.",
            available: true,
        },
        CapDesc {
            name: "screenshot.region",
            scope: "capture",
            params_schema: r#"{"x":"f64","y":"f64","w":"f64","h":"f64"}"#,
            description: "Capture a screen region image.",
            available: true,
        },
        CapDesc {
            name: "ocr.recognize",
            scope: "capture",
            params_schema: r#"{"image_b64":"str"}"#,
            description: "Recognize text using Apple Vision OCR.",
            available: true,
        },
        CapDesc {
            name: "frontmost.url",
            scope: "context",
            params_schema: "{}",
            description: "Read the active browser tab URL.",
            available: true,
        },
        CapDesc {
            name: "notify.send",
            scope: "notify",
            params_schema: r#"{"title":"str","body":"str","dry_run":"bool?"}"#,
            description: "Send a macOS notification.",
            available: cfg!(target_os = "macos"),
        },
        CapDesc {
            name: "notify.needs_you",
            scope: "notify",
            params_schema: r#"{"event":"object","dry_run":"bool?"}"#,
            description: "Filter and deliver high-signal Needs-You asks, [HIGH] escalations, and direct replies (background chatter muted).",
            available: true,
        },
        CapDesc {
            name: "fs.project",
            scope: "fs",
            params_schema: r#"{"op":"str"}"#,
            description: "Served on the dedicated memexProject channel (not memexHost cap.invoke).",
            available: false,
        },
        CapDesc {
            name: "llm.status",
            scope: "llm",
            params_schema: "{}",
            description: "Served on the dedicated memexLlm channel (not memexHost cap.invoke).",
            available: false,
        },
        CapDesc {
            name: "llm.generate",
            scope: "llm",
            params_schema: r#"{"prompt":"str","tier":"str"}"#,
            description: "Served on the dedicated memexLlm channel (not memexHost cap.invoke).",
            available: false,
        },
        CapDesc {
            name: "agents.roster",
            scope: "agents",
            params_schema: "{}",
            description: "List live supervised agent handles over ~/.memex/agents.sock.",
            available: true,
        },
        CapDesc {
            name: "agents.invoke",
            scope: "agents",
            params_schema: r#"{"method":"str","args_json":"str","keycard":"str"}"#,
            description: "Forward a Keycard-scoped memex.agents.v1 RPC to memex-agentsd.",
            available: true,
        },
        CapDesc {
            name: "agents.stream.subscribe",
            scope: "agents",
            params_schema: r#"{"agent_id":"str?","after_seq":"int?"}"#,
            description: "Replay deterministic RFC 8949 CBOR AgentEvent envelopes after after_seq.",
            available: true,
        },
        CapDesc {
            name: "surface.screenshot_region",
            scope: "surface",
            params_schema: r#"{"interactive":"bool?","bounds":"WindowBounds?","dry_run":"bool?","keycard":"object"}"#,
            description: "Capture a local region screenshot via screencapture (Keycard cap.screen, zero upload).",
            available: true,
        },
        CapDesc {
            name: "surface.ocr_image",
            scope: "surface",
            params_schema: r#"{"local_path":"str?","image_b64":"str?","engine":"str?","loopback_url":"str?","keycard":"object"}"#,
            description: "Run local Vision or tesseract OCR with cloud_egress=false (Keycard cap.ocr).",
            available: true,
        },
        CapDesc {
            name: "surface.frontmost_context",
            scope: "surface",
            params_schema: r#"{"include_url":"bool?","dry_run":"bool?","keycard":"object"}"#,
            description: "Read frontmost app name and active browser tab URL fail-closed (Keycard cap.frontmost).",
            available: true,
        },
        CapDesc {
            name: "surface.selection_text",
            scope: "surface",
            params_schema: r#"{"use_clipboard_fallback":"bool?","dry_run":"bool?","keycard":"object"}"#,
            description: "Read selected text safely via Accessibility or scrubbed clipboard fallback (Keycard cap.frontmost).",
            available: true,
        },
        CapDesc {
            name: "surface.clipboard_read_write",
            scope: "surface",
            params_schema: r#"{"action":"read|write","text":"str?","scrub_guard":"bool?","keycard":"object"}"#,
            description: "Read or write pasteboard honoring concealed markers and secret scrubbing (Keycard cap.clipboard).",
            available: true,
        },
        CapDesc {
            name: "surface.daily_append",
            scope: "surface",
            params_schema: r#"{"date":"YYYY-MM-DD","line":"str","as_todo":"bool?","timestamp":"str?","keycard":"object"}"#,
            description: "Append a scrubbed line or checklist item to daily/YYYY-MM-DD (Keycard cap.daily).",
            available: true,
        },
    ]
}

#[derive(Clone, Debug)]
struct HostState {
    window_id: String,
    label: String,
    visible: bool,
    focused: bool,
    bounds: WindowBounds,
    home: WindowHome,
    quick_title: String,
    quick: QuickPanelState,
    daily_appends: Vec<(String, String)>,
}

impl Default for HostState {
    fn default() -> Self {
        let home = WindowHome::default();
        let bounds = home.bounds.clone().unwrap_or(WindowBounds {
            x: 80.0,
            y: 60.0,
            w: 1280.0,
            h: 840.0,
        });
        Self {
            window_id: "win-mac-main".to_string(),
            label: "Mac Main".to_string(),
            visible: true,
            focused: true,
            bounds,
            home,
            quick_title: QUICK_PANEL_TITLE.to_string(),
            quick: QuickPanelState::default(),
            daily_appends: Vec::new(),
        }
    }
}

fn default_host_storage_dir() -> PathBuf {
    if let Ok(home) = std::env::var("HOME") {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed)
                .join("Library")
                .join("Application Support")
                .join("Memex");
        }
    }
    std::env::temp_dir().join("memex-mac-host")
}

fn load_persisted_home(storage_dir: &Path) -> Option<WindowHome> {
    let path = storage_dir.join("window-home.json");
    let raw = std::fs::read_to_string(path).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    WindowHome::from_json(&val)
}

fn persist_window_home(
    storage_dir: &Path,
    target: Option<&str>,
    home: &WindowHome,
) -> io::Result<PathBuf> {
    std::fs::create_dir_all(storage_dir)?;
    let filename = match target {
        Some("win-mac-daily") => "window-home-daily.json",
        _ => "window-home.json",
    };
    let path = storage_dir.join(filename);
    let payload = serde_json::to_string_pretty(&home.to_json())
        .map_err(|e| io::Error::other(format!("serialize WindowHome: {e}")))?;
    std::fs::write(&path, payload)?;
    Ok(path)
}

fn persist_daily_line(storage_dir: &Path, page: &str, formatted_line: &str) -> io::Result<PathBuf> {
    let date_slug = page.strip_prefix("daily/").unwrap_or(page);
    let daily_dir = storage_dir.join("daily");
    std::fs::create_dir_all(&daily_dir)?;
    let path = daily_dir.join(format!("{date_slug}.md"));
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    writeln!(file, "{formatted_line}")?;
    file.flush()?;
    Ok(path)
}

/// Thread-safe coordinator for `memex.host.v1` requests on macOS.
pub struct HostBridge {
    state: Mutex<HostState>,
    agents: Arc<AgentsSupervisor>,
    notifier: Mutex<MacNeedsYouNotifier>,
    storage_dir: PathBuf,
}

impl Default for HostBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl HostBridge {
    pub fn new() -> Self {
        Self::with_agents_and_storage(
            Arc::new(AgentsSupervisor::default()),
            default_host_storage_dir(),
        )
    }

    pub fn with_storage_dir(storage_dir: PathBuf) -> Self {
        Self::with_agents_and_storage(Arc::new(AgentsSupervisor::default()), storage_dir)
    }

    pub fn with_agents(agents: Arc<AgentsSupervisor>) -> Self {
        Self::with_agents_and_storage(agents, default_host_storage_dir())
    }

    pub fn with_agents_and_storage(agents: Arc<AgentsSupervisor>, storage_dir: PathBuf) -> Self {
        let mut state = HostState::default();
        if let Some(saved_home) = load_persisted_home(&storage_dir) {
            if let Some(ref b) = saved_home.bounds {
                state.bounds = b.clone();
            }
            state.home = saved_home.clone();
            state.quick.set_home(saved_home, None);
        }
        Self {
            state: Mutex::new(state),
            agents,
            notifier: Mutex::new(MacNeedsYouNotifier::new()),
            storage_dir,
        }
    }

    pub fn agents(&self) -> &Arc<AgentsSupervisor> {
        &self.agents
    }

    pub fn manifest_json(&self) -> Value {
        let st = self.state.lock().expect("host bridge lock");
        let caps: Vec<Value> = mac_capabilities().iter().map(CapDesc::to_json).collect();
        let panel_slots: Vec<Value> = st
            .quick
            .slots()
            .iter()
            .map(PanelSlotSpec::to_json)
            .collect();
        json!({
            "protocol": HOST_PROTOCOL,
            "host_kind": "mac_main",
            "window_id": st.window_id,
            "label": st.label,
            "quick_panel_title": st.quick_title,
            "panel_slots": panel_slots,
            "caps": caps,
        })
    }

    fn state_json(st: &HostState) -> Value {
        json!({
            "protocol": HOST_PROTOCOL,
            "host_kind": "mac_main",
            "window_id": st.window_id,
            "label": st.label,
            "visible": st.visible,
            "focused": st.focused,
            "bounds": st.bounds.to_json(),
            "home": st.home.to_json(),
            "quick_panel_title": st.quick_title,
            "quick_panel": st.quick.to_json(),
        })
    }

    pub fn handle(&self, req: &Value) -> io::Result<Value> {
        let op = req
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| io::Error::other("Missing memexHost op"))?;
        match op {
            "manifest" => Ok(self.manifest_json()),
            "window.state" => {
                let st = self.state.lock().expect("host bridge lock");
                Ok(Self::state_json(&st))
            }
            "window.get_home" => {
                let st = self.state.lock().expect("host bridge lock");
                Ok(json!({ "ok": true, "home": st.home.to_json() }))
            }
            "window.set_home" => {
                let raw = req.get("home").unwrap_or(req);
                let next = WindowHome::from_json(raw)
                    .ok_or_else(|| io::Error::other("Invalid WindowHome payload"))?;
                let target = req.get("target").and_then(Value::as_str);
                let screen = req
                    .get("screen")
                    .and_then(WindowBounds::from_json)
                    .map(|s| ScreenFrame {
                        x: s.x,
                        y: s.y,
                        w: s.w,
                        h: s.h,
                    });
                let mut st = self.state.lock().expect("host bridge lock");
                let applied = if let Some(ref b) = next.bounds {
                    let clamped = screen
                        .as_ref()
                        .map(|s| clamp_bounds_to_screen(b, s))
                        .unwrap_or_else(|| b.clone());
                    let mut next_home = next.clone();
                    next_home.bounds = Some(clamped);
                    next_home
                } else {
                    next.clone()
                };
                if target == Some("win-mac-daily") {
                    let persisted_path =
                        match persist_window_home(&self.storage_dir, target, &applied) {
                            Ok(p) => p,
                            Err(err) => {
                                return Ok(json!({
                                    "ok": false,
                                    "code": "home_persist_failed",
                                    "error": err.to_string(),
                                }));
                            }
                        };
                    let daily = st
                        .quick
                        .set_daily_home(applied.clone(), screen.as_ref())
                        .clone();
                    return Ok(json!({
                        "ok": true,
                        "window_id": daily.id,
                        "home": daily.home.to_json(),
                        "persisted": true,
                        "path": persisted_path.to_string_lossy(),
                    }));
                }
                let persisted_path = match persist_window_home(&self.storage_dir, target, &applied)
                {
                    Ok(p) => p,
                    Err(err) => {
                        return Ok(json!({
                            "ok": false,
                            "code": "home_persist_failed",
                            "error": err.to_string(),
                        }));
                    }
                };
                if let Some(ref clamped) = applied.bounds {
                    st.bounds = clamped.clone();
                }
                st.home = applied.clone();
                st.quick.set_home(applied.clone(), screen.as_ref());
                Ok(json!({
                    "ok": true,
                    "home": applied.to_json(),
                    "persisted": true,
                    "path": persisted_path.to_string_lossy(),
                }))
            }
            "window.bounds" => {
                let mut st = self.state.lock().expect("host bridge lock");
                if let Some(b) = req.get("bounds").and_then(WindowBounds::from_json) {
                    let target = req.get("target").and_then(Value::as_str);
                    if target == Some("win-mac-daily") {
                        let daily = st.quick.set_daily_bounds(b, None).clone();
                        return Ok(json!({
                            "ok": true,
                            "window_id": daily.id,
                            "bounds": daily.bounds.to_json(),
                        }));
                    }
                    st.bounds = b.clone();
                    if target == Some("win-mac-quick") {
                        st.quick.set_bounds(b, None);
                    }
                }
                Ok(json!({ "ok": true, "bounds": st.bounds.to_json() }))
            }
            "window.show" => {
                let mut st = self.state.lock().expect("host bridge lock");
                st.visible = true;
                Ok(json!({ "ok": true, "visible": true }))
            }
            "window.hide" => {
                let mut st = self.state.lock().expect("host bridge lock");
                st.visible = false;
                st.focused = false;
                Ok(json!({ "ok": true, "visible": false }))
            }
            "window.focus" => {
                let mut st = self.state.lock().expect("host bridge lock");
                st.visible = true;
                st.focused = true;
                Ok(json!({ "ok": true, "focused": true }))
            }
            "window.list_displays" => Ok(crate::window_mgmt::handle_list_displays(req)),
            "window.tile_active" => Ok(crate::window_mgmt::handle_tile_active(req)),
            "window.apply_workspace" => {
                let mut st = self.state.lock().expect("host bridge lock");
                Ok(crate::window_mgmt::handle_apply_workspace(
                    req,
                    &mut st.quick,
                ))
            }
            "window.list_apps" => Ok(crate::window_mgmt::handle_list_apps(req)),
            "panel.quick_summon" => {
                let screen = req
                    .get("screen")
                    .and_then(WindowBounds::from_json)
                    .map(|s| ScreenFrame {
                        x: s.x,
                        y: s.y,
                        w: s.w,
                        h: s.h,
                    });
                let mut st = self.state.lock().expect("host bridge lock");
                let quick = st.quick.summon(screen.as_ref()).clone();
                st.visible = true;
                st.focused = true;
                Ok(json!({
                    "ok": true,
                    "window_id": quick.id,
                    "title": quick.title,
                    "shortcut": "Option-Space",
                    "floating": quick.floating,
                    "all_spaces": quick.all_spaces,
                    "fullscreen_auxiliary": quick.fullscreen_auxiliary,
                    "visible": quick.visible,
                    "focused": quick.focused,
                    "bounds": quick.bounds.to_json(),
                    "home": quick.home.to_json(),
                }))
            }
            "panel.quick_hide" => {
                let mut st = self.state.lock().expect("host bridge lock");
                let quick = st.quick.hide().clone();
                Ok(json!({
                    "ok": true,
                    "window_id": quick.id,
                    "title": quick.title,
                    "visible": quick.visible,
                    "focused": quick.focused,
                }))
            }
            "panel.quick_toggle" => {
                let screen = req
                    .get("screen")
                    .and_then(WindowBounds::from_json)
                    .map(|s| ScreenFrame {
                        x: s.x,
                        y: s.y,
                        w: s.w,
                        h: s.h,
                    });
                let mut st = self.state.lock().expect("host bridge lock");
                let quick = st.quick.toggle(screen.as_ref()).clone();
                Ok(json!({
                    "ok": true,
                    "window_id": quick.id,
                    "title": quick.title,
                    "visible": quick.visible,
                    "focused": quick.focused,
                    "bounds": quick.bounds.to_json(),
                    "home": quick.home.to_json(),
                }))
            }
            "panel.quick_state" => {
                let st = self.state.lock().expect("host bridge lock");
                Ok(json!({ "ok": true, "quick_panel": st.quick.to_json() }))
            }
            "panel.daily_summon" => {
                let screen = req
                    .get("screen")
                    .and_then(WindowBounds::from_json)
                    .map(|s| ScreenFrame {
                        x: s.x,
                        y: s.y,
                        w: s.w,
                        h: s.h,
                    });
                let mut st = self.state.lock().expect("host bridge lock");
                let daily = st.quick.summon_daily(screen.as_ref()).clone();
                let shortcut = st.quick.daily_hotkey.label.clone();
                Ok(json!({
                    "ok": true,
                    "window_id": daily.id,
                    "title": daily.title,
                    "shortcut": shortcut,
                    "pinned": daily.pinned,
                    "floating": daily.floating,
                    "all_spaces": daily.all_spaces,
                    "fullscreen_auxiliary": daily.fullscreen_auxiliary,
                    "visible": daily.visible,
                    "focused": daily.focused,
                    "bounds": daily.bounds.to_json(),
                    "home": daily.home.to_json(),
                }))
            }
            "panel.daily_hide" => {
                let mut st = self.state.lock().expect("host bridge lock");
                let daily = st.quick.hide_daily().clone();
                Ok(json!({
                    "ok": true,
                    "window_id": daily.id,
                    "title": daily.title,
                    "visible": daily.visible,
                    "focused": daily.focused,
                    "pinned": daily.pinned,
                }))
            }
            "panel.daily_toggle" => {
                let screen = req
                    .get("screen")
                    .and_then(WindowBounds::from_json)
                    .map(|s| ScreenFrame {
                        x: s.x,
                        y: s.y,
                        w: s.w,
                        h: s.h,
                    });
                let mut st = self.state.lock().expect("host bridge lock");
                let daily = st.quick.toggle_daily(screen.as_ref()).clone();
                Ok(json!({
                    "ok": true,
                    "window_id": daily.id,
                    "title": daily.title,
                    "pinned": daily.pinned,
                    "floating": daily.floating,
                    "visible": daily.visible,
                    "focused": daily.focused,
                    "bounds": daily.bounds.to_json(),
                    "home": daily.home.to_json(),
                }))
            }
            "panel.daily_pin" => {
                let pinned = req.get("pinned").and_then(Value::as_bool);
                let mut st = self.state.lock().expect("host bridge lock");
                let daily = st.quick.set_daily_pinned(pinned).clone();
                Ok(json!({
                    "ok": true,
                    "window_id": daily.id,
                    "pinned": daily.pinned,
                    "floating": daily.floating,
                    "window_level": crate::quick_panel::daily_window_level(daily.pinned),
                }))
            }
            "panel.daily_hotkey" => {
                let shortcut = req
                    .get("shortcut")
                    .and_then(Value::as_str)
                    .ok_or_else(|| io::Error::other("Missing shortcut"))?;
                let mut st = self.state.lock().expect("host bridge lock");
                match st.quick.set_daily_hotkey(shortcut) {
                    Ok(binding) => Ok(json!({
                        "ok": true,
                        "shortcut": binding.label,
                        "binding": binding.to_json(),
                    })),
                    Err(reason) => Ok(json!({
                        "ok": false,
                        "code": "hotkey_conflict",
                        "error": reason,
                        "shortcut": st.quick.daily_hotkey.label,
                    })),
                }
            }
            "panel.daily_open_full" => {
                let raw_page = req
                    .get("page")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                if !raw_page.starts_with("daily/")
                    || raw_page.contains("..")
                    || raw_page.chars().any(char::is_whitespace)
                    || raw_page.len() <= "daily/".len()
                {
                    return Ok(json!({
                        "ok": false,
                        "code": "invalid_daily_page",
                        "error": "panel.daily_open_full requires a valid daily/YYYY-MM-DD page path",
                        "page": raw_page,
                    }));
                }
                let mut st = self.state.lock().expect("host bridge lock");
                st.visible = true;
                st.focused = true;
                Ok(json!({
                    "ok": true,
                    "window_id": st.window_id,
                    "page": raw_page,
                    "visible": st.visible,
                    "focused": st.focused,
                }))
            }
            "panel.shaped_summon" => {
                let screen = req
                    .get("screen")
                    .and_then(WindowBounds::from_json)
                    .map(|s| ScreenFrame {
                        x: s.x,
                        y: s.y,
                        w: s.w,
                        h: s.h,
                    });
                let mut st = self.state.lock().expect("host bridge lock");
                if let Some(shape_val) = req.get("shape") {
                    let cfg = PanelShapeConfig::from_json(shape_val);
                    st.quick.set_shaped_config(cfg);
                }
                let shaped = st.quick.summon_shaped(screen.as_ref()).clone();
                Ok(json!({
                    "ok": true,
                    "window_id": shaped.id,
                    "title": shaped.title,
                    "pinned": shaped.pinned,
                    "floating": shaped.floating,
                    "visible": shaped.visible,
                    "focused": shaped.focused,
                    "shape": shaped.shape.to_json(),
                    "bounds": shaped.bounds.to_json(),
                    "home": shaped.home.to_json(),
                }))
            }
            "panel.shaped_hide" => {
                let mut st = self.state.lock().expect("host bridge lock");
                let shaped = st.quick.hide_shaped().clone();
                Ok(json!({
                    "ok": true,
                    "window_id": shaped.id,
                    "title": shaped.title,
                    "visible": shaped.visible,
                    "focused": shaped.focused,
                    "shape": shaped.shape.to_json(),
                }))
            }
            "panel.shaped_toggle" => {
                let screen = req
                    .get("screen")
                    .and_then(WindowBounds::from_json)
                    .map(|s| ScreenFrame {
                        x: s.x,
                        y: s.y,
                        w: s.w,
                        h: s.h,
                    });
                let mut st = self.state.lock().expect("host bridge lock");
                let shaped = st.quick.toggle_shaped(screen.as_ref()).clone();
                Ok(json!({
                    "ok": true,
                    "window_id": shaped.id,
                    "title": shaped.title,
                    "pinned": shaped.pinned,
                    "floating": shaped.floating,
                    "visible": shaped.visible,
                    "focused": shaped.focused,
                    "shape": shaped.shape.to_json(),
                    "bounds": shaped.bounds.to_json(),
                    "home": shaped.home.to_json(),
                }))
            }
            "panel.shaped_config" => {
                let cfg = PanelShapeConfig::from_json(req.get("shape").unwrap_or(req));
                let mut st = self.state.lock().expect("host bridge lock");
                let shaped = st.quick.set_shaped_config(cfg).clone();
                Ok(json!({
                    "ok": true,
                    "window_id": shaped.id,
                    "shape": shaped.shape.to_json(),
                }))
            }
            "panel.slot_register" => {
                let id = req
                    .get("window_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| io::Error::other("Missing window_id"))?;
                let kind_label = req.get("kind").and_then(Value::as_str).unwrap_or("custom");
                let kind = PanelSlotKind::from_label(kind_label);
                let home = req.get("home").and_then(WindowHome::from_json);
                let shape = req.get("shape").map(PanelShapeConfig::from_json);
                let mut st = self.state.lock().expect("host bridge lock");
                let slot = if kind == PanelSlotKind::DailyNote || id == "win-mac-daily" {
                    st.quick.register_daily_slot(home, None).clone()
                } else if kind == PanelSlotKind::ShapedPlayer || id == "win-mac-shaped" {
                    st.quick.register_shaped_slot(home, shape, None).clone()
                } else {
                    let title = req
                        .get("title")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Memex")
                        .to_string();
                    let slot_home = home.unwrap_or_default();
                    let bounds = slot_home.bounds.clone().unwrap_or(WindowBounds {
                        x: 240.0,
                        y: 160.0,
                        w: 640.0,
                        h: 420.0,
                    });
                    let spec = PanelSlotSpec {
                        id: id.to_string(),
                        kind,
                        title,
                        autosave_name: format!("MemexPanel_{id}"),
                        floating: true,
                        pinned: true,
                        all_spaces: true,
                        fullscreen_auxiliary: true,
                        shape: shape.unwrap_or_default(),
                        home: slot_home,
                        bounds,
                        visible: false,
                        focused: false,
                    };
                    st.quick.register_slot(spec.clone());
                    st.quick.slot(id).cloned().unwrap_or(spec)
                };
                Ok(json!({ "ok": true, "slot": slot.to_json() }))
            }
            "panel.slot_list" => {
                let st = self.state.lock().expect("host bridge lock");
                let slots: Vec<Value> = st
                    .quick
                    .slots()
                    .iter()
                    .map(PanelSlotSpec::to_json)
                    .collect();
                Ok(json!({ "ok": true, "slots": slots }))
            }
            "clipboard.read" => clipboard_read(),
            "clipboard.write" => {
                let text = req.get("text").and_then(Value::as_str).unwrap_or("");
                clipboard_write(text)
            }
            "frontmost.url" => Ok(frontmost_url()),
            "ocr.recognize" => {
                let image_b64 = req.get("image_b64").and_then(Value::as_str).unwrap_or("");
                ocr_recognize(image_b64)
            }
            "screenshot.region" => Ok(surface_screenshot_region(req)),
            "notify.send" => {
                let title = req.get("title").and_then(Value::as_str).unwrap_or("");
                let body = req.get("body").and_then(Value::as_str).unwrap_or("");
                let dry_run = req.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
                notify_send_with_options(title, body, dry_run)
            }
            "notify.needs_you" => {
                let event = req.get("event").unwrap_or(req);
                let dry_run = req.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
                let mut notifier = self.notifier.lock().expect("notifier lock");
                notifier.dispatch(event, dry_run)
            }
            "dictation.focus" => {
                let role = req
                    .get("role")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty());
                Ok(dictation_focus_status(role))
            }
            "surface.screenshot_region" => {
                if let Err(denied) = check_surface_keycard(req, CAP_SCREEN) {
                    return Ok(denied);
                }
                Ok(surface_screenshot_region(req))
            }
            "surface.ocr_image" => {
                if let Err(denied) = check_surface_keycard(req, CAP_OCR) {
                    return Ok(denied);
                }
                Ok(surface_ocr_image(req))
            }
            "surface.frontmost_context" => {
                if let Err(denied) = check_surface_keycard(req, CAP_FRONTMOST) {
                    return Ok(denied);
                }
                Ok(surface_frontmost_context(req))
            }
            "surface.selection_text" => {
                if let Err(denied) = check_surface_keycard(req, CAP_FRONTMOST) {
                    return Ok(denied);
                }
                Ok(surface_selection_text(req))
            }
            "surface.clipboard_read_write" => {
                if let Err(denied) = check_surface_keycard(req, CAP_CLIPBOARD) {
                    return Ok(denied);
                }
                surface_clipboard_read_write(req)
            }
            "surface.daily_append" => {
                if let Err(denied) = check_surface_keycard(req, CAP_DAILY) {
                    return Ok(denied);
                }
                let raw_date = req.get("date").and_then(Value::as_str).unwrap_or("");
                let Some(page) = validate_daily_date(raw_date) else {
                    return Ok(json!({
                        "ok": false,
                        "code": "invalid_daily_date",
                        "error": "surface.daily_append requires date in YYYY-MM-DD format",
                    }));
                };
                let raw_line = req.get("line").and_then(Value::as_str).unwrap_or("");
                let scrub = scrub_secret_text(raw_line, &[]);
                if scrub.scrubbed {
                    return Ok(json!({
                        "ok": false,
                        "code": "scrubbed_secret_refused",
                        "scrubbed": true,
                        "scrub_rule_id": scrub.rule_id,
                        "scrub_reason": scrub.reason,
                    }));
                }
                let as_todo = req.get("as_todo").and_then(Value::as_bool).unwrap_or(false);
                let ts = req.get("timestamp").and_then(Value::as_str);
                let formatted = format_daily_append_line(raw_line, as_todo, ts)?;
                let persisted_path = match persist_daily_line(&self.storage_dir, &page, &formatted)
                {
                    Ok(p) => p,
                    Err(err) => {
                        return Ok(json!({
                            "ok": false,
                            "code": "daily_write_failed",
                            "error": err.to_string(),
                        }));
                    }
                };
                let mut st = self.state.lock().expect("host bridge lock");
                st.daily_appends.push((page.clone(), formatted.clone()));
                let count = st.daily_appends.iter().filter(|(p, _)| p == &page).count();
                Ok(json!({
                    "ok": true,
                    "page": page,
                    "line": formatted,
                    "scrubbed": false,
                    "appended": true,
                    "persisted": true,
                    "path": persisted_path.to_string_lossy(),
                    "day_entry_count": count,
                }))
            }
            "cap.invoke" => {
                let cap = req
                    .get("cap")
                    .and_then(Value::as_str)
                    .ok_or_else(|| io::Error::other("Missing cap name"))?;
                let req_id = req.get("req_id").and_then(Value::as_str).unwrap_or("");
                let known = mac_capabilities()
                    .into_iter()
                    .any(|c| c.name == cap && c.available);
                if !known {
                    return Ok(json!({
                        "ok": false,
                        "code": "cap_unavailable",
                        "cap": cap,
                        "req_id": req_id,
                    }));
                }
                match cap {
                    "window.state"
                    | "window.set_home"
                    | "window.bounds"
                    | "window.show"
                    | "window.hide"
                    | "window.focus"
                    | "window.list_displays"
                    | "window.tile_active"
                    | "window.apply_workspace"
                    | "window.list_apps"
                    | "panel.quick_summon"
                    | "panel.quick_hide"
                    | "panel.quick_toggle"
                    | "panel.daily_summon"
                    | "panel.daily_hide"
                    | "panel.daily_toggle"
                    | "panel.daily_pin"
                    | "panel.daily_hotkey"
                    | "panel.daily_open_full"
                    | "panel.shaped_summon"
                    | "panel.shaped_hide"
                    | "panel.shaped_toggle"
                    | "panel.shaped_config"
                    | "panel.slot_register"
                    | "panel.slot_list"
                    | "clipboard.read"
                    | "clipboard.write"
                    | "frontmost.url"
                    | "ocr.recognize"
                    | "screenshot.region"
                    | "notify.send"
                    | "notify.needs_you"
                    | "dictation.focus"
                    | "surface.screenshot_region"
                    | "surface.ocr_image"
                    | "surface.frontmost_context"
                    | "surface.selection_text"
                    | "surface.clipboard_read_write"
                    | "surface.daily_append" => {
                        let args = req
                            .get("args_json")
                            .and_then(Value::as_str)
                            .and_then(|s| serde_json::from_str::<Value>(s).ok())
                            .unwrap_or(Value::Null);
                        let mut forward = if args.is_object() { args } else { json!({}) };
                        forward["op"] = json!(cap);
                        let mut res = self.handle(&forward)?;
                        if let Some(obj) = res.as_object_mut() {
                            obj.insert("req_id".to_string(), json!(req_id));
                            obj.insert("cap".to_string(), json!(cap));
                        }
                        Ok(res)
                    }
                    "agents.roster" | "agents.invoke" | "agents.stream.subscribe" => {
                        let args = req
                            .get("args_json")
                            .and_then(Value::as_str)
                            .and_then(|s| serde_json::from_str::<Value>(s).ok())
                            .unwrap_or(json!({}));
                        let keycard = args.get("keycard").and_then(Value::as_str).unwrap_or("");
                        let daemon_reply = match cap {
                            "agents.roster" => self.agents.roster(req_id, keycard),
                            "agents.invoke" => {
                                let method = args
                                    .get("method")
                                    .and_then(Value::as_str)
                                    .unwrap_or("health");
                                let params = args
                                    .get("args_json")
                                    .and_then(Value::as_str)
                                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
                                    .or_else(|| args.get("params").cloned())
                                    .unwrap_or(json!({}));
                                self.agents.invoke(req_id, method, params, keycard)
                            }
                            _ => {
                                let agent_id = args.get("agent_id").and_then(Value::as_str);
                                let after_seq = args.get("after_seq").and_then(Value::as_u64);
                                self.agents.subscribe(req_id, agent_id, after_seq, keycard)
                            }
                        };
                        match daemon_reply {
                            Ok(reply) => Ok(json!({
                                "ok": reply.get("ok").and_then(Value::as_bool).unwrap_or(true),
                                "cap": cap,
                                "req_id": req_id,
                                "data_json": reply.to_string(),
                                "after_seq": self.agents.last_seq(),
                            })),
                            Err(err) => Ok(json!({
                                "ok": false,
                                "code": "daemon_unavailable",
                                "error": err.to_string(),
                                "cap": cap,
                                "req_id": req_id,
                                "after_seq": self.agents.last_seq(),
                            })),
                        }
                    }
                    _ => Ok(json!({
                        "ok": false,
                        "code": "unsupported_capability",
                        "cap": cap,
                        "req_id": req_id,
                        "platform": "macos",
                    })),
                }
            }
            other => Err(io::Error::other(format!("Unknown memexHost op: {other}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify host.window.cap-manifest]
    #[test]
    fn manifest_exposes_all_mac_thin_host_caps() {
        let bridge = HostBridge::new();
        let manifest = bridge.manifest_json();
        assert_eq!(manifest["protocol"], HOST_PROTOCOL);
        assert_eq!(manifest["quick_panel_title"], "Memex");
        let names: Vec<&str> = manifest["caps"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["name"].as_str())
            .collect();
        for expected in [
            "window.state",
            "window.set_home",
            "window.bounds",
            "window.show",
            "window.hide",
            "window.focus",
            "window.list_displays",
            "window.tile_active",
            "window.apply_workspace",
            "window.list_apps",
            "panel.quick_summon",
            "panel.quick_hide",
            "panel.quick_toggle",
            "panel.daily_summon",
            "panel.daily_hide",
            "panel.daily_toggle",
            "panel.daily_pin",
            "panel.daily_hotkey",
            "panel.daily_open_full",
            "panel.slot_register",
            "panel.slot_list",
            "dictation.focus",
            "clipboard.read",
            "clipboard.write",
            "screenshot.region",
            "ocr.recognize",
            "frontmost.url",
            "notify.send",
            "fs.project",
            "llm.status",
            "llm.generate",
            "agents.roster",
            "agents.invoke",
            "agents.stream.subscribe",
            "surface.screenshot_region",
            "surface.ocr_image",
            "surface.frontmost_context",
            "surface.selection_text",
            "surface.clipboard_read_write",
            "surface.daily_append",
        ] {
            assert!(names.contains(&expected), "missing cap: {expected}");
        }
    }

    // r[verify memex.agents.mac-supervision]
    #[test]
    fn cap_invoke_routes_agents_calls_with_after_seq() {
        use crate::agents_sock::AgentsConfig;
        let dir = std::env::temp_dir().join(format!("memex-mac-hb-{}", uuid::Uuid::new_v4()));
        let agents = Arc::new(AgentsSupervisor::new(AgentsConfig {
            socket_path: dir.join("missing.sock"),
            state_dir: dir.join("accounts"),
            cursor_path: dir.join("replay.seq"),
            daemon_bin: None,
        }));
        let bridge = HostBridge::with_agents(agents);
        let res = bridge
            .handle(&json!({
                "op": "cap.invoke",
                "cap": "agents.stream.subscribe",
                "args_json": r#"{"agent_id":"ag-1"}"#,
                "req_id": "r-ag-1"
            }))
            .unwrap();
        assert_eq!(res["ok"], false);
        assert_eq!(res["code"], "daemon_unavailable");
        assert_eq!(res["cap"], "agents.stream.subscribe");
        assert_eq!(res["after_seq"], 0);
        assert_eq!(res["req_id"], "r-ag-1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // r[verify host.window.home-landing]
    #[test]
    fn set_home_persists_and_guides_quick_summon() {
        let dir = std::env::temp_dir().join(format!("memex-mac-home-{}", uuid::Uuid::new_v4()));
        let bridge = HostBridge::with_storage_dir(dir.clone());
        let save = bridge
            .handle(&json!({
                "op": "window.set_home",
                "home": {
                    "page": "inbox",
                    "x": 150.0,
                    "y": 42.0,
                    "zoom": 1.2,
                    "mode": "canvas",
                    "bounds": { "x": 10.0, "y": 20.0, "w": 800.0, "h": 600.0 }
                }
            }))
            .unwrap();
        assert_eq!(save["ok"], true);
        assert_eq!(save["persisted"], true);

        // Fresh bridge reloads persisted WindowHome from disk.
        let reloaded = HostBridge::with_storage_dir(dir.clone());
        let summon = reloaded
            .handle(&json!({ "op": "panel.quick_summon" }))
            .unwrap();
        assert_eq!(summon["ok"], true);
        assert_eq!(summon["title"], "Memex");
        assert_eq!(summon["home"]["page"], "inbox");
        assert_eq!(summon["home"]["bounds"]["w"], 800.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cap_invoke_gates_unknown_and_unavailable_capabilities_and_has_no_wildcard() {
        let dir = std::env::temp_dir().join(format!("memex-mac-caps-{}", uuid::Uuid::new_v4()));
        let bridge = HostBridge::with_storage_dir(dir.clone());
        let bad = bridge
            .handle(&json!({
                "op": "cap.invoke",
                "cap": "hud.display",
                "args_json": "{}",
                "req_id": "r1"
            }))
            .unwrap();
        assert_eq!(bad["ok"], false);
        assert_eq!(bad["code"], "cap_unavailable");

        for gated in ["fs.project", "llm.status", "llm.generate"] {
            let cap_desc = mac_capabilities()
                .into_iter()
                .find(|c| c.name == gated)
                .expect("cap listed in manifest");
            assert!(!cap_desc.available, "{gated} must be available: false");
            let denied = bridge
                .handle(&json!({
                    "op": "cap.invoke",
                    "cap": gated,
                    "args_json": "{}",
                    "req_id": "r-gated"
                }))
                .unwrap();
            assert_eq!(denied["ok"], false);
            assert_eq!(denied["code"], "cap_unavailable");
        }

        // Every advertised available: true capability must resolve to an explicit
        // match arm rather than unsupported_capability (skip clipboard.write to
        // avoid mutating the host pasteboard during tests).
        for cap in mac_capabilities()
            .into_iter()
            .filter(|c| c.available && c.name != "clipboard.write")
        {
            let args = match cap.name {
                "window.set_home" => {
                    r#"{"home":{"page":"welcome","x":0,"y":0,"zoom":1,"mode":"canvas"}}"#
                }
                "panel.daily_hotkey" => r#"{"shortcut":"Option+Shift+J"}"#,
                "panel.slot_register" => r#"{"window_id":"win-test","kind":"custom"}"#,
                "screenshot.region" => r#"{"interactive":true,"dry_run":true}"#,
                "notify.send" => r#"{"title":"Test","body":"Check","dry_run":true}"#,
                "dictation.focus" => r#"{"role":"AXTextArea"}"#,
                _ => "{}",
            };
            let res = bridge.handle(&json!({
                "op": "cap.invoke",
                "cap": cap.name,
                "args_json": args,
                "req_id": format!("r-{}", cap.name)
            }));
            if let Ok(val) = res {
                assert_ne!(
                    val["code"], "unsupported_capability",
                    "available cap {} fell through to unsupported_capability",
                    cap.name
                );
                assert_ne!(
                    val["code"], "dispatched",
                    "available cap {} returned fake dispatched wildcard",
                    cap.name
                );
            }
        }

        let empty_ocr = bridge
            .handle(&json!({
                "op": "cap.invoke",
                "cap": "ocr.recognize",
                "args_json": "{}",
                "req_id": "r3"
            }))
            .unwrap();
        assert_eq!(empty_ocr["ok"], false);
        assert_eq!(empty_ocr["code"], "empty_image");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // r[verify host.mac.quick-panel]
    #[test]
    fn quick_panel_actions_and_daily_slot_route_cleanly() {
        let bridge = HostBridge::new();
        let summoned = bridge
            .handle(&json!({
                "op": "panel.quick_summon",
                "screen": { "x": 0.0, "y": 0.0, "w": 1280.0, "h": 800.0 }
            }))
            .unwrap();
        assert_eq!(summoned["ok"], true);
        assert_eq!(summoned["title"], "Memex");
        assert_eq!(summoned["window_id"], "win-mac-quick");
        assert_eq!(summoned["floating"], true);
        assert_eq!(summoned["all_spaces"], true);
        assert_eq!(summoned["fullscreen_auxiliary"], true);
        assert_eq!(summoned["visible"], true);

        let toggled = bridge
            .handle(&json!({ "op": "panel.quick_toggle" }))
            .unwrap();
        assert_eq!(toggled["visible"], false);

        let hidden = bridge.handle(&json!({ "op": "panel.quick_hide" })).unwrap();
        assert_eq!(hidden["visible"], false);

        let daily = bridge
            .handle(&json!({
                "op": "panel.slot_register",
                "window_id": "win-mac-daily",
                "kind": "daily_note",
                "home": { "page": "daily", "x": 0.0, "y": 0.0, "zoom": 1.0, "mode": "sticky" }
            }))
            .unwrap();
        assert_eq!(daily["ok"], true);
        assert_eq!(daily["slot"]["kind"], "daily_note");
        assert_eq!(daily["slot"]["window_id"], "win-mac-daily");

        let list = bridge.handle(&json!({ "op": "panel.slot_list" })).unwrap();
        assert_eq!(list["slots"].as_array().unwrap().len(), 2);

        let focus = bridge
            .handle(&json!({ "op": "dictation.focus", "role": "AXTextArea" }))
            .unwrap();
        assert_eq!(focus["is_text_target"], true);

        let shot = bridge
            .handle(&json!({
                "op": "screenshot.region",
                "dry_run": true,
                "bounds": { "x": 10.0, "y": 10.0, "w": 200.0, "h": 150.0 }
            }))
            .unwrap();
        assert_eq!(shot["ok"], true);
        assert_eq!(shot["dry_run"], true);
        assert_eq!(shot["cloud_egress"], false);

        let notify = bridge
            .handle(&json!({
                "op": "notify.send",
                "title": "Memex",
                "body": "Captured",
                "dry_run": true
            }))
            .unwrap();
        assert_eq!(notify["ok"], true);
        assert_eq!(notify["dry_run"], true);
        assert_eq!(notify["delivered"], false);
    }

    // r[verify daily.mac-panel]
    #[test]
    fn daily_note_bridge_ops_pin_hotkey_and_home_work() {
        let dir = std::env::temp_dir().join(format!("memex-mac-daily-{}", uuid::Uuid::new_v4()));
        let bridge = HostBridge::with_storage_dir(dir.clone());
        let home_res = bridge
            .handle(&json!({
                "op": "window.set_home",
                "target": "win-mac-daily",
                "home": {
                    "page": "parts/daily-note",
                    "x": 0.0,
                    "y": 0.0,
                    "zoom": 1.0,
                    "mode": "sticky",
                    "bounds": { "x": 960.0, "y": 100.0, "w": 400.0, "h": 540.0 }
                }
            }))
            .unwrap();
        assert_eq!(home_res["ok"], true);
        assert_eq!(home_res["window_id"], "win-mac-daily");

        let shown = bridge
            .handle(&json!({
                "op": "panel.daily_summon",
                "screen": { "x": 0.0, "y": 0.0, "w": 1440.0, "h": 900.0 }
            }))
            .unwrap();
        assert_eq!(shown["ok"], true);
        assert_eq!(shown["title"], "Daily Note");
        assert_eq!(shown["shortcut"], "Option+N");
        assert_eq!(shown["pinned"], true);
        assert_eq!(shown["visible"], true);
        assert_eq!(shown["bounds"]["w"], 400.0);

        let unpinned = bridge.handle(&json!({ "op": "panel.daily_pin" })).unwrap();
        assert_eq!(unpinned["pinned"], false);
        assert_eq!(unpinned["window_level"], 0);

        let conflict_space = bridge
            .handle(&json!({ "op": "panel.daily_hotkey", "shortcut": "Option+Space" }))
            .unwrap();
        assert_eq!(conflict_space["ok"], false);
        assert_eq!(conflict_space["code"], "hotkey_conflict");

        let conflict_a = bridge
            .handle(&json!({ "op": "panel.daily_hotkey", "shortcut": "Option+A" }))
            .unwrap();
        assert_eq!(conflict_a["ok"], false);
        assert_eq!(conflict_a["code"], "hotkey_conflict");

        let ok_hotkey = bridge
            .handle(&json!({ "op": "panel.daily_hotkey", "shortcut": "Option+Shift+J" }))
            .unwrap();
        assert_eq!(ok_hotkey["ok"], true);
        assert_eq!(ok_hotkey["shortcut"], "Option+Shift+J");

        let alt_n = bridge
            .handle(&json!({ "op": "panel.daily_hotkey", "shortcut": "Alt+N" }))
            .unwrap();
        assert_eq!(alt_n["ok"], true);
        assert_eq!(alt_n["shortcut"], "Option+N");

        let hidden = bridge.handle(&json!({ "op": "panel.daily_hide" })).unwrap();
        assert_eq!(hidden["visible"], false);

        let bad_open = bridge
            .handle(&json!({ "op": "panel.daily_open_full", "page": "../secrets" }))
            .unwrap();
        assert_eq!(bad_open["ok"], false);
        assert_eq!(bad_open["code"], "invalid_daily_page");

        let ok_open = bridge
            .handle(&json!({ "op": "panel.daily_open_full", "page": "daily/2026-12-19" }))
            .unwrap();
        assert_eq!(ok_open["ok"], true);
        assert_eq!(ok_open["window_id"], "win-mac-main");
        assert_eq!(ok_open["page"], "daily/2026-12-19");
        assert_eq!(ok_open["focused"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // r[verify host.window.origin-gate]
    #[test]
    fn origin_gate_matches_llm_allowlist() {
        use crate::llm::is_frame_origin_allowed;
        assert!(is_frame_origin_allowed(
            true,
            "https",
            "app.vannevar.tech",
            "https://app.vannevar.tech:0",
            "https://app.vannevar.tech:0"
        ));
        assert!(!is_frame_origin_allowed(
            false,
            "https",
            "app.vannevar.tech",
            "https://app.vannevar.tech:0",
            "https://app.vannevar.tech:0"
        ));
        assert!(!is_frame_origin_allowed(
            true,
            "https",
            "evil.example",
            "https://app.vannevar.tech:0",
            "https://evil.example:0"
        ));
    }

    // r[verify quick.cmd.surface-hooks]
    // r[verify quick.cmd.keycard-gate]
    #[test]
    fn surface_hooks_enforce_keycards_validate_args_and_scrub_secrets() {
        let dir = std::env::temp_dir().join(format!("memex-mac-surf-{}", uuid::Uuid::new_v4()));
        let bridge = HostBridge::with_storage_dir(dir.clone());

        // Missing keycard fails closed on every surface hook.
        for op in [
            "surface.screenshot_region",
            "surface.ocr_image",
            "surface.frontmost_context",
            "surface.selection_text",
            "surface.clipboard_read_write",
            "surface.daily_append",
        ] {
            let denied = bridge.handle(&json!({ "op": op })).unwrap();
            assert_eq!(denied["ok"], false, "expected fail-closed for {op}");
            assert_eq!(denied["code"], "keycard_missing");
        }

        let kc = json!({
            "caps": [CAP_SCREEN, CAP_OCR, CAP_FRONTMOST, CAP_CLIPBOARD, CAP_DAILY],
            "revoked": false,
        });

        // 1. screenshot_region validates bounds and supports dry-run local capture.
        let bad_shot = bridge
            .handle(&json!({
                "op": "surface.screenshot_region",
                "keycard": kc,
                "bounds": { "x": 0.0, "y": 0.0, "w": 0.0, "h": 100.0 }
            }))
            .unwrap();
        assert_eq!(bad_shot["ok"], false);
        assert_eq!(bad_shot["code"], "invalid_bounds");

        let ok_shot = bridge
            .handle(&json!({
                "op": "surface.screenshot_region",
                "keycard": kc,
                "interactive": true,
                "dry_run": true
            }))
            .unwrap();
        assert_eq!(ok_shot["ok"], true);
        assert_eq!(ok_shot["cloud_egress"], false);
        assert_eq!(ok_shot["png_digest"].as_str().unwrap().len(), 64);

        // 2. ocr_image blocks non-loopback URLs and runs dry-run Vision contract.
        let blocked_ocr = bridge
            .handle(&json!({
                "op": "surface.ocr_image",
                "keycard": kc,
                "local_path": "/tmp/shot.png",
                "loopback_url": "https://cloud.example.com/ocr"
            }))
            .unwrap();
        assert_eq!(blocked_ocr["ok"], false);
        assert_eq!(blocked_ocr["code"], "cloud_egress_blocked");

        let ok_ocr = bridge
            .handle(&json!({
                "op": "surface.ocr_image",
                "keycard": kc,
                "local_path": "/tmp/shot.png",
                "dry_run": true,
                "dry_run_text": "Ship sprint checklist"
            }))
            .unwrap();
        assert_eq!(ok_ocr["ok"], true);
        assert_eq!(ok_ocr["cloud_egress"], false);
        assert_eq!(ok_ocr["text"], "Ship sprint checklist");

        // 3. frontmost_context and selection_text work with cap.frontmost and scrub secrets.
        let ctx = bridge
            .handle(&json!({
                "op": "surface.frontmost_context",
                "keycard": kc,
                "dry_run": true
            }))
            .unwrap();
        assert_eq!(ctx["ok"], true);

        let api_tok = ["s", "k", "-", "demo", "0123456789abcdef"].concat();
        let scrubbed_sel = bridge
            .handle(&json!({
                "op": "surface.selection_text",
                "keycard": kc,
                "dry_run": true,
                "dry_run_text": api_tok
            }))
            .unwrap();
        assert_eq!(scrubbed_sel["ok"], true);
        assert_eq!(scrubbed_sel["scrubbed"], true);
        assert_eq!(scrubbed_sel["text"], "");

        // 4. clipboard_read_write refuses secret writes when scrub_guard is enabled.
        let bad_clip = bridge
            .handle(&json!({
                "op": "surface.clipboard_read_write",
                "keycard": kc,
                "action": "write",
                "text": api_tok
            }))
            .unwrap();
        assert_eq!(bad_clip["ok"], false);
        assert_eq!(bad_clip["code"], "scrubbed_secret_refused");

        let bad_action = bridge
            .handle(&json!({
                "op": "surface.clipboard_read_write",
                "keycard": kc,
                "action": "wipe"
            }))
            .unwrap();
        assert_eq!(bad_action["ok"], false);
        assert_eq!(bad_action["code"], "invalid_clipboard_action");

        // 5. daily_append validates YYYY-MM-DD, scrubs secrets, and appends clean lines.
        let bad_date = bridge
            .handle(&json!({
                "op": "surface.daily_append",
                "keycard": kc,
                "date": "../bad",
                "line": "hello"
            }))
            .unwrap();
        assert_eq!(bad_date["ok"], false);
        assert_eq!(bad_date["code"], "invalid_daily_date");

        let secret_daily = bridge
            .handle(&json!({
                "op": "surface.daily_append",
                "keycard": kc,
                "date": "2026-12-19",
                "line": api_tok
            }))
            .unwrap();
        assert_eq!(secret_daily["ok"], false);
        assert_eq!(secret_daily["code"], "scrubbed_secret_refused");

        let ok_daily = bridge
            .handle(&json!({
                "op": "cap.invoke",
                "cap": "surface.daily_append",
                "req_id": "r-daily-1",
                "args_json": r#"{"date":"2026-12-19","line":"OCR note","as_todo":true,"timestamp":"14:30","keycard":{"caps":["cap.daily"]}}"#
            }))
            .unwrap();
        assert_eq!(ok_daily["ok"], true);
        assert_eq!(ok_daily["page"], "daily/2026-12-19");
        assert_eq!(ok_daily["line"], "- [ ] [14:30] OCR note");
        assert_eq!(ok_daily["persisted"], true);
        assert_eq!(ok_daily["day_entry_count"], 1);
        let saved_md = std::fs::read_to_string(dir.join("daily/2026-12-19.md")).unwrap();
        assert!(saved_md.contains("- [ ] [14:30] OCR note"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // r[verify window.mgmt.native-edge]
    // r[verify window.mgmt.keycard-gate]
    #[test]
    fn window_mgmt_ops_gate_cap_window_and_place_daily_note() {
        let bridge = HostBridge::new();
        for op in [
            "window.list_displays",
            "window.tile_active",
            "window.apply_workspace",
            "window.list_apps",
        ] {
            let denied = bridge.handle(&json!({ "op": op })).unwrap();
            assert_eq!(denied["ok"], false, "expected fail-closed for {op}");
            assert_eq!(denied["code"], "keycard_missing");
        }

        let kc = json!({ "caps": [crate::window_mgmt::CAP_WINDOW], "revoked": false });
        let displays = bridge
            .handle(&json!({
                "op": "window.list_displays",
                "keycard": kc,
                "displays": [{ "id": "d1", "x": 0.0, "y": 0.0, "w": 1440.0, "h": 900.0, "primary": true }]
            }))
            .unwrap();
        assert_eq!(displays["ok"], true);
        assert_eq!(displays["count"], 1);

        let tile = bridge
            .handle(&json!({
                "op": "cap.invoke",
                "cap": "window.tile_active",
                "req_id": "r-tile-1",
                "args_json": r#"{"preset":"left_half","gap_px":8,"dry_run":true,"displays":[{"id":"d1","x":0.0,"y":0.0,"w":1440.0,"h":900.0,"primary":true}],"keycard":{"caps":["cap.window"]}}"#
            }))
            .unwrap();
        assert_eq!(tile["ok"], true);
        assert_eq!(tile["rect"]["w"], 708.0);
        assert_eq!(tile["req_id"], "r-tile-1");

        let ws = bridge
            .handle(&json!({
                "op": "window.apply_workspace",
                "keycard": kc,
                "name": "Reading + Research",
                "gap_px": 8.0,
                "dry_run": true,
                "displays": [{ "id": "d1", "x": 0.0, "y": 0.0, "w": 1440.0, "h": 900.0, "primary": true }],
                "zones": [
                    { "app": "Browser", "preset": "left_half" },
                    { "app": "Editor", "preset": "right_half" },
                    { "app": "Daily Note", "window_id": "win-mac-daily", "is_daily_note": true, "preset": "right_third", "pinned": true }
                ]
            }))
            .unwrap();
        assert_eq!(ws["ok"], true);
        assert_eq!(ws["applied_count"], 3);
        assert_eq!(ws["daily_note"]["window_id"], "win-mac-daily");
        assert_eq!(ws["daily_note"]["visible"], true);
    }
}
