//! Uniform thin-host capability manifest (`memex.host.v1`) for macOS.
//!
//! Exposes a strict, origin-gated JSON protocol alongside `memexProject` and
//! `memexLlm` over `WKScriptMessageHandlerWithReply`. Uses zero external
//! Cargo dependencies beyond `serde_json` already in `host/mac/Cargo.toml`.

use crate::agents_sock::AgentsSupervisor;
use serde_json::{Value, json};
use std::io;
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
            name: "panel.quick_summon",
            scope: "panel",
            params_schema: r#"{"shortcut":"Option-Space"}"#,
            description: "Summon the Memex quick panel at its saved WindowHome.",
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
            params_schema: r#"{"title":"str","body":"str"}"#,
            description: "Send a macOS notification.",
            available: true,
        },
        CapDesc {
            name: "fs.project",
            scope: "fs",
            params_schema: r#"{"op":"str"}"#,
            description: "Read and write files in the active project folder.",
            available: true,
        },
        CapDesc {
            name: "llm.status",
            scope: "llm",
            params_schema: "{}",
            description: "Inspect native ANE/Metal/LAN LLM bridge status.",
            available: true,
        },
        CapDesc {
            name: "llm.generate",
            scope: "llm",
            params_schema: r#"{"prompt":"str","tier":"str"}"#,
            description: "Stream tokens from the native memexLlm bridge.",
            available: true,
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
        }
    }
}

/// Thread-safe coordinator for `memex.host.v1` requests on macOS.
pub struct HostBridge {
    state: Mutex<HostState>,
    agents: Arc<AgentsSupervisor>,
}

impl Default for HostBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl HostBridge {
    pub fn new() -> Self {
        Self::with_agents(Arc::new(AgentsSupervisor::default()))
    }

    pub fn with_agents(agents: Arc<AgentsSupervisor>) -> Self {
        Self {
            state: Mutex::new(HostState::default()),
            agents,
        }
    }

    pub fn agents(&self) -> &Arc<AgentsSupervisor> {
        &self.agents
    }

    pub fn manifest_json(&self) -> Value {
        let st = self.state.lock().expect("host bridge lock");
        let caps: Vec<Value> = mac_capabilities().iter().map(CapDesc::to_json).collect();
        json!({
            "protocol": HOST_PROTOCOL,
            "host_kind": "mac_main",
            "window_id": st.window_id,
            "label": st.label,
            "quick_panel_title": st.quick_title,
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
                let mut st = self.state.lock().expect("host bridge lock");
                if let Some(b) = &next.bounds {
                    st.bounds = b.clone();
                }
                st.home = next.clone();
                Ok(json!({ "ok": true, "home": next.to_json() }))
            }
            "window.bounds" => {
                let mut st = self.state.lock().expect("host bridge lock");
                if let Some(b) = req.get("bounds").and_then(WindowBounds::from_json) {
                    st.bounds = b;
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
            "panel.quick_summon" => {
                let mut st = self.state.lock().expect("host bridge lock");
                st.visible = true;
                st.focused = true;
                Ok(json!({
                    "ok": true,
                    "title": st.quick_title,
                    "shortcut": "Option-Space",
                    "home": st.home.to_json(),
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
                    "window.state" | "window.set_home" | "window.bounds" | "window.show"
                    | "window.hide" | "window.focus" | "panel.quick_summon" => {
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
                        "ok": true,
                        "code": "dispatched",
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
            "panel.quick_summon",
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
        let bridge = HostBridge::new();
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
        let summon = bridge
            .handle(&json!({ "op": "panel.quick_summon" }))
            .unwrap();
        assert_eq!(summon["ok"], true);
        assert_eq!(summon["title"], "Memex");
        assert_eq!(summon["home"]["page"], "inbox");
        assert_eq!(summon["home"]["bounds"]["w"], 800.0);
    }

    #[test]
    fn cap_invoke_gates_unknown_capability() {
        let bridge = HostBridge::new();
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

        let ok = bridge
            .handle(&json!({
                "op": "cap.invoke",
                "cap": "ocr.recognize",
                "args_json": "{}",
                "req_id": "r2"
            }))
            .unwrap();
        assert_eq!(ok["ok"], true);
        assert_eq!(ok["req_id"], "r2");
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
}
