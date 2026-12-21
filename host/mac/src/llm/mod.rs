//! Native macOS local LLM bridge (`memexLlm`).
//!
//! Exposes a strict, origin-gated JSON protocol over `WKScriptMessageHandlerWithReply`
//! supporting:
//! - `status`
//! - `catalog`
//! - `generate` (returns `{ ok, reqId }`, streams events to `window.__memexNativeLlmEvent`)
//! - `cancel`
//! - `download`
//! - `unload`
//! - `delete`
//! - `setLanPeer`

pub mod catalog;
pub mod download;
pub mod litert;
pub mod memory_pressure;
pub mod sidecar;

use catalog::{
    catalog_entries, fallback_for_lan_peer, find_entry, select_for_tier, Backend, ModelTier,
    GEMMA_4_E2B_ID, LAN_PEER_ID, MUSE_GLIMMER_30B_Q4_ID,
};
use memory_pressure::PressureLevel;
use serde_json::{json, Value};
use sidecar::{ChatRequest, Endpoint, LlamaSidecar, SidecarState, DEFAULT_IDLE_UNLOAD};
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// r[impl host.native.llm-origin-gate]
/// Strict main-frame origin allowlist shared between `memexProject` and `memexLlm`.
pub fn is_allowed_origin(scheme: &str, host: &str) -> bool {
    (scheme == "https" && host == "app.vannevar.tech")
        || (scheme == "http" && matches!(host, "localhost" | "127.0.0.1"))
}

/// Full script-message frame gate: requires `isMainFrame == true`, allowlisted
/// `(scheme, host)`, and exact match against the editor's registered origin key.
pub fn is_frame_origin_allowed(
    is_main_frame: bool,
    scheme: &str,
    host: &str,
    expected_origin_key: &str,
    actual_origin_key: &str,
) -> bool {
    is_main_frame
        && is_allowed_origin(scheme, host)
        && !expected_origin_key.is_empty()
        && expected_origin_key == actual_origin_key
}

pub type EventSink = Arc<dyn Fn(Value) + Send + Sync + 'static>;

/// Thread-safe coordinator for native model state, active streams, and fallback routing.
pub struct LlmManager {
    models_root: PathBuf,
    sidecar: Arc<Mutex<LlamaSidecar>>,
    lan_peer: Arc<Mutex<Option<String>>>,
    active: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    last_eviction: Arc<Mutex<Option<String>>>,
    idle_stop: Arc<AtomicBool>,
}

impl Drop for LlmManager {
    fn drop(&mut self) {
        self.idle_stop.store(true, Ordering::Relaxed);
    }
}

impl Default for LlmManager {
    fn default() -> Self {
        Self::new(
            download::default_models_root()
                .unwrap_or_else(|_| PathBuf::from("Library/Application Support/Memex/models")),
        )
    }
}

impl LlmManager {
    pub fn new(models_root: PathBuf) -> Self {
        let sidecar = Arc::new(Mutex::new(LlamaSidecar::new()));
        let idle_stop = Arc::new(AtomicBool::new(false));
        let sc_bg = Arc::clone(&sidecar);
        let stop_bg = Arc::clone(&idle_stop);
        let _ = std::thread::Builder::new()
            .name("memex-llm-idle-reaper".into())
            .spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    for _ in 0..30 {
                        if stop_bg.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(500));
                    }
                    if let Ok(mut guard) = sc_bg.lock() {
                        let _ = guard.maybe_idle_unload(Instant::now(), DEFAULT_IDLE_UNLOAD);
                    }
                }
            });
        Self {
            models_root,
            sidecar,
            lan_peer: Arc::new(Mutex::new(
                std::env::var("MEMEX_LAN_PEER_URL")
                    .ok()
                    .filter(|s| !s.trim().is_empty()),
            )),
            active: Arc::new(Mutex::new(HashMap::new())),
            last_eviction: Arc::new(Mutex::new(None)),
            idle_stop,
        }
    }

    pub fn lan_peer_url(&self) -> Option<String> {
        self.lan_peer.lock().ok().and_then(|g| g.clone())
    }

    pub fn set_lan_peer_url(&self, raw: Option<&str>) -> io::Result<Option<String>> {
        let cleaned = raw.map(str::trim).filter(|s| !s.is_empty());
        if let Some(url) = cleaned {
            let _ = Endpoint::parse_http(url)?;
        }
        let next = cleaned.map(ToOwned::to_owned);
        if let Ok(mut guard) = self.lan_peer.lock() {
            *guard = next.clone();
        }
        Ok(next)
    }

    pub fn lan_peer_healthy(&self) -> bool {
        let Some(url) = self.lan_peer_url() else {
            return false;
        };
        let Ok(ep) = Endpoint::parse_http(&url) else {
            return false;
        };
        sidecar::health_check(&ep, Duration::from_millis(600))
    }

    /// Immediately unload the Metal sidecar and mark eviction reason.
    // r[impl host.native.llm-memory-pressure]
    pub fn handle_memory_pressure(&self, level: PressureLevel, sink: Option<&EventSink>) {
        if !memory_pressure::should_evict(level) {
            return;
        }
        if let Ok(mut sc) = self.sidecar.lock() {
            sc.stop(SidecarState::Evicted);
        }
        if let Ok(mut note) = self.last_eviction.lock() {
            *note = Some(format!("OS memory pressure ({})", level.as_str()));
        }
        if let Some(emit) = sink {
            emit(json!({
                "kind": "pressure_evict",
                "level": level.as_str(),
                "modelId": MUSE_GLIMMER_30B_Q4_ID,
            }));
        }
    }

    pub fn cancel(&self, req_id: &str) -> bool {
        if let Ok(map) = self.active.lock() {
            if let Some(flag) = map.get(req_id) {
                flag.store(true, Ordering::Relaxed);
                return true;
            }
        }
        false
    }

    pub fn unload(&self, model_id: Option<&str>) -> Value {
        let mut unloaded = false;
        if model_id.is_none() || model_id == Some(MUSE_GLIMMER_30B_Q4_ID) {
            if let Ok(mut sc) = self.sidecar.lock() {
                if sc.state() != SidecarState::Cold {
                    sc.stop(SidecarState::Cold);
                    unloaded = true;
                }
            }
        }
        json!({ "ok": true, "unloaded": unloaded, "modelId": model_id })
    }

    pub fn status(&self) -> Value {
        let litert_status = litert::probe().to_status_json();
        let llama_bin = sidecar::discover_llama_server(
            std::env::var("MEMEX_LLAMA_SERVER").ok().as_deref(),
            std::env::var("PATH").ok().as_deref(),
            std::env::home_dir().as_deref(),
        );
        let (metal_state, metal_model, metal_error) = self
            .sidecar
            .lock()
            .map(|sc| {
                (
                    sc.state().as_str().to_string(),
                    sc.model_id().map(ToOwned::to_owned),
                    sc.last_error().map(ToOwned::to_owned),
                )
            })
            .unwrap_or_else(|_| {
                (
                    "error".to_string(),
                    None,
                    Some("sidecar lock poisoned".into()),
                )
            });
        let lan_url = self.lan_peer_url();
        let lan_ok = self.lan_peer_healthy();
        let eviction = self.last_eviction.lock().ok().and_then(|g| g.clone());

        json!({
            "ok": true,
            "platform": std::env::consts::OS,
            "modelsRoot": self.models_root.to_string_lossy(),
            "idleUnloadSec": DEFAULT_IDLE_UNLOAD.as_secs(),
            "llamaServer": llama_bin.map(|p| p.to_string_lossy().into_owned()),
            "litert": litert_status,
            "metal": {
                "state": metal_state,
                "modelId": metal_model,
                "error": metal_error,
            },
            "lanPeer": {
                "url": lan_url,
                "healthy": lan_ok,
            },
            "lastEviction": eviction,
            "installed": {
                GEMMA_4_E2B_ID: find_entry(GEMMA_4_E2B_ID).and_then(|e| download::installed_bytes(&self.models_root, e)),
                MUSE_GLIMMER_30B_Q4_ID: find_entry(MUSE_GLIMMER_30B_Q4_ID).and_then(|e| download::installed_bytes(&self.models_root, e)),
            },
        })
    }

    pub fn catalog(&self) -> Value {
        let lan_ok = self.lan_peer_healthy();
        let items: Vec<Value> = catalog_entries()
            .iter()
            .map(|entry| {
                let mut obj = entry.to_json();
                obj["installedBytes"] = json!(download::installed_bytes(&self.models_root, entry));
                if entry.id == LAN_PEER_ID {
                    obj["healthy"] = json!(lan_ok);
                    obj["url"] = json!(self.lan_peer_url());
                }
                if entry.backend == Backend::LiteRtAne {
                    obj["available"] = json!(false);
                    obj["unavailableReason"] = json!(litert::RUNTIME_UNWIRED_ERROR);
                }
                obj
            })
            .collect();
        json!({ "ok": true, "models": items })
    }

    /// Dispatch one JSON message from the `memexLlm` WKScriptMessageHandler.
    // r[impl host.native.llm-bridge]
    pub fn handle(&self, req: &Value, sink: EventSink) -> io::Result<Value> {
        match req["op"].as_str() {
            Some("status") => Ok(self.status()),
            Some("catalog") => Ok(self.catalog()),
            Some("cancel") => {
                let req_id = req["reqId"].as_str().unwrap_or_default();
                Ok(json!({ "ok": self.cancel(req_id), "reqId": req_id }))
            }
            Some("unload") => Ok(self.unload(req["modelId"].as_str())),
            Some("delete") => {
                let id = req["modelId"].as_str().unwrap_or_default();
                let deleted = download::delete_model(&self.models_root, id)?;
                Ok(json!({ "ok": true, "deleted": deleted, "modelId": id }))
            }
            Some("setLanPeer") => {
                let next = self.set_lan_peer_url(req["url"].as_str())?;
                Ok(json!({
                    "ok": true,
                    "url": next,
                    "healthy": self.lan_peer_healthy(),
                }))
            }
            Some("download") => {
                let id = req["modelId"].as_str().unwrap_or_default().to_string();
                let entry = find_entry(&id).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotFound, format!("unknown model: {id}"))
                })?;
                let sha = req["sha256"].as_str().map(ToOwned::to_owned);
                let root = self.models_root.clone();
                let req_id = uuid::Uuid::new_v4().to_string();
                let job_id = req_id.clone();
                std::thread::spawn(move || {
                    let res =
                        download::download_model(&root, entry, sha.as_deref(), |done, total| {
                            sink(json!({
                                "kind": "download_progress",
                                "reqId": job_id,
                                "modelId": entry.id,
                                "bytes": done,
                                "totalBytes": total,
                            }));
                        });
                    match res {
                        Ok(manifest) => sink(json!({
                            "kind": "download_done",
                            "reqId": job_id,
                            "modelId": entry.id,
                            "manifest": manifest,
                        })),
                        Err(err) => sink(json!({
                            "kind": "error",
                            "reqId": job_id,
                            "modelId": entry.id,
                            "error": err.to_string(),
                        })),
                    }
                });
                Ok(json!({ "ok": true, "reqId": req_id, "modelId": id }))
            }
            Some("generate") => self.start_generate(req, sink),
            Some(other) => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unknown memexLlm op: {other}"),
            )),
            None => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "missing memexLlm op",
            )),
        }
    }

    fn start_generate(&self, req: &Value, sink: EventSink) -> io::Result<Value> {
        let prompt = req["prompt"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_string();
        if prompt.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty prompt"));
        }
        let tier = ModelTier::parse(req["tier"].as_str());
        let requested_model = req["modelId"].as_str().and_then(find_entry);
        if requested_model.is_some_and(|m| m.backend == Backend::LiteRtAne)
            || (requested_model.is_none()
                && select_for_tier(tier, false).backend == Backend::LiteRtAne)
        {
            let probe = litert::probe();
            let msg = if probe.detected() {
                litert::RUNTIME_UNWIRED_ERROR
            } else {
                litert::INSTALL_INSTRUCTIONS
            };
            return Err(io::Error::new(io::ErrorKind::Unsupported, msg));
        }
        let req_id = uuid::Uuid::new_v4().to_string();
        let cancel_flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = self.active.lock() {
            map.insert(req_id.clone(), Arc::clone(&cancel_flag));
        }

        let chat = ChatRequest {
            model: requested_model
                .map(|m| m.id.to_string())
                .unwrap_or_else(|| select_for_tier(tier, false).id.to_string()),
            prompt,
            system: req["system"].as_str().map(ToOwned::to_owned),
            images: req["images"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            max_tokens: req["maxTokens"].as_u64().unwrap_or(512).min(8192) as u32,
            json_schema: req.get("jsonSchema").filter(|v| !v.is_null()).cloned(),
        };

        let sidecar = Arc::clone(&self.sidecar);
        let active = Arc::clone(&self.active);
        let models_root = self.models_root.clone();
        let lan_url = self.lan_peer_url();
        let job_id = req_id.clone();

        std::thread::spawn(move || {
            let started = Instant::now();
            let lan_ok = lan_url
                .as_deref()
                .and_then(|u| Endpoint::parse_http(u).ok())
                .is_some_and(|ep| sidecar::health_check(&ep, Duration::from_millis(500)));

            let target = requested_model.unwrap_or_else(|| select_for_tier(tier, lan_ok));
            let emit_tok = |backend: &str, model_id: &str, tok: &str| {
                sink(json!({
                    "kind": "token",
                    "reqId": job_id,
                    "backend": backend,
                    "modelId": model_id,
                    "text": tok,
                }));
            };

            let outcome: io::Result<(String, String, Option<String>)> = match target.backend {
                Backend::LiteRtAne => {
                    let probe = litert::probe();
                    let msg = if probe.detected() {
                        litert::RUNTIME_UNWIRED_ERROR
                    } else {
                        litert::INSTALL_INSTRUCTIONS
                    };
                    Err(io::Error::new(io::ErrorKind::Unsupported, msg))
                }
                Backend::LanPeer => {
                    let mut ran_remote = false;
                    let mut remote_result = None;
                    if let Some(url) = lan_url.as_deref() {
                        if let Ok(ep) = Endpoint::parse_http(url) {
                            if sidecar::health_check(&ep, Duration::from_millis(500)) {
                                ran_remote = true;
                                match sidecar::stream_chat_completion(
                                    &ep,
                                    &chat,
                                    &cancel_flag,
                                    |t| {
                                        emit_tok(Backend::LanPeer.as_str(), target.id, t);
                                    },
                                ) {
                                    Ok((text, reason)) => {
                                        remote_result = Some(Ok((
                                            Backend::LanPeer.as_str().to_string(),
                                            text,
                                            reason,
                                        )));
                                    }
                                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                                        remote_result = Some(Err(e));
                                    }
                                    Err(_) => {
                                        // Seamless fallback to local Metal below.
                                        ran_remote = false;
                                    }
                                }
                            }
                        }
                    }
                    if let Some(res) = remote_result {
                        res
                    } else {
                        let _ = ran_remote;
                        let local = fallback_for_lan_peer();
                        sink(json!({
                            "kind": "fallback",
                            "reqId": job_id,
                            "fromBackend": Backend::LanPeer.as_str(),
                            "toBackend": Backend::LlamaMetal.as_str(),
                            "modelId": local.id,
                        }));
                        run_local_metal(&sidecar, &models_root, local, &chat, &cancel_flag, |t| {
                            emit_tok(Backend::LlamaMetal.as_str(), local.id, t);
                        })
                        .map(|(text, reason)| {
                            (Backend::LlamaMetal.as_str().to_string(), text, reason)
                        })
                    }
                }
                Backend::LlamaMetal => {
                    run_local_metal(&sidecar, &models_root, target, &chat, &cancel_flag, |t| {
                        emit_tok(Backend::LlamaMetal.as_str(), target.id, t);
                    })
                    .map(|(text, reason)| (Backend::LlamaMetal.as_str().to_string(), text, reason))
                }
            };

            if let Ok(mut map) = active.lock() {
                map.remove(&job_id);
            }
            let ms = started.elapsed().as_millis() as u64;
            match outcome {
                Ok((backend, text, finish_reason)) => sink(json!({
                    "kind": "done",
                    "reqId": job_id,
                    "backend": backend,
                    "text": text,
                    "ms": ms,
                    "finishReason": finish_reason,
                })),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => sink(json!({
                    "kind": "aborted",
                    "reqId": job_id,
                    "ms": ms,
                })),
                Err(err) => sink(json!({
                    "kind": "error",
                    "reqId": job_id,
                    "error": err.to_string(),
                    "ms": ms,
                })),
            }
        });

        Ok(json!({ "ok": true, "reqId": req_id }))
    }
}

fn run_local_metal(
    sidecar: &Arc<Mutex<LlamaSidecar>>,
    models_root: &PathBuf,
    entry: &'static catalog::CatalogEntry,
    chat: &ChatRequest,
    cancel_flag: &Arc<AtomicBool>,
    on_token: impl FnMut(&str),
) -> io::Result<(String, Option<String>)> {
    let model_path = download::model_file_path(models_root, entry)?;
    if !model_path.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "model {} is not downloaded yet ({})",
                entry.id,
                model_path.display()
            ),
        ));
    }
    let bin = sidecar::discover_llama_server(
        std::env::var("MEMEX_LLAMA_SERVER").ok().as_deref(),
        std::env::var("PATH").ok().as_deref(),
        std::env::home_dir().as_deref(),
    )
    .ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "llama-server not found (set MEMEX_LLAMA_SERVER or install via Homebrew)",
        )
    })?;
    let ep = {
        let mut sc = sidecar
            .lock()
            .map_err(|_| io::Error::other("sidecar lock poisoned"))?;
        sc.ensure_started(&bin, entry.id, &model_path, entry.context_tokens)?
    };
    let result = sidecar::stream_chat_completion(&ep, chat, cancel_flag, on_token);
    if let Ok(mut sc) = sidecar.lock() {
        sc.touch();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify host.native.llm-origin-gate]
    #[test]
    fn origin_gate_matches_strict_memex_allowlist() {
        assert!(is_allowed_origin("https", "app.vannevar.tech"));
        assert!(is_allowed_origin("http", "localhost"));
        assert!(is_allowed_origin("http", "127.0.0.1"));
        assert!(!is_allowed_origin("http", "app.vannevar.tech"));
        assert!(!is_allowed_origin("https", "evil.example"));
        assert!(!is_allowed_origin(
            "https",
            "app.vannevar.tech.evil.example"
        ));
        assert!(!is_allowed_origin("file", ""));

        // Frame gate requires isMainFrame + allowlisted origin + exact key match.
        assert!(is_frame_origin_allowed(
            true,
            "https",
            "app.vannevar.tech",
            "https://app.vannevar.tech:0",
            "https://app.vannevar.tech:0"
        ));
        assert!(is_frame_origin_allowed(
            true,
            "http",
            "127.0.0.1",
            "http://127.0.0.1:5173",
            "http://127.0.0.1:5173"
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
            "https://evil.example:0",
            "https://evil.example:0"
        ));
        assert!(!is_frame_origin_allowed(
            true,
            "https",
            "app.vannevar.tech",
            "https://app.vannevar.tech:0",
            "http://127.0.0.1:5173"
        ));
    }

    // r[verify host.native.llm-bridge]
    #[test]
    fn manager_handles_catalog_status_lan_peer_and_cancel() {
        let root = std::env::temp_dir().join(format!(
            "memex-llm-mgr-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let mgr = LlmManager::new(root);
        let sink: EventSink = Arc::new(|_| {});

        let cat = mgr
            .handle(&json!({ "op": "catalog" }), Arc::clone(&sink))
            .unwrap();
        assert_eq!(cat["ok"], true);
        assert_eq!(cat["models"].as_array().unwrap().len(), 3);

        let st = mgr
            .handle(&json!({ "op": "status" }), Arc::clone(&sink))
            .unwrap();
        assert_eq!(st["ok"], true);
        assert_eq!(st["idleUnloadSec"], 600);

        let set = mgr
            .handle(
                &json!({ "op": "setLanPeer", "url": "http://127.0.0.1:9999" }),
                Arc::clone(&sink),
            )
            .unwrap();
        assert_eq!(set["ok"], true);
        assert_eq!(set["healthy"], false);
        assert!(mgr
            .set_lan_peer_url(Some("https://unsupported.example"))
            .is_err());

        let events = Arc::new(Mutex::new(Vec::new()));
        let ev_sink: EventSink = {
            let events = Arc::clone(&events);
            Arc::new(move |v| {
                events.lock().unwrap().push(v);
            })
        };
        mgr.handle_memory_pressure(PressureLevel::Warn, Some(&ev_sink));
        let got = events.lock().unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0]["kind"], "pressure_evict");
        assert_eq!(got[0]["level"], "warn");
        drop(got);
        let st_after = mgr
            .handle(&json!({ "op": "status" }), Arc::clone(&sink))
            .unwrap();
        assert_eq!(st_after["metal"]["state"], "evicted");
        assert_eq!(st_after["lastEviction"], "OS memory pressure (warn)");

        assert!(!mgr.cancel("nonexistent-req-id"));

        // LiteRT ANE must report available: false and fail fast before returning ok: true.
        assert_eq!(st["litert"]["available"], false);
        let litert_err = mgr
            .handle(
                &json!({
                    "op": "generate",
                    "modelId": GEMMA_4_E2B_ID,
                    "prompt": "hello"
                }),
                Arc::clone(&sink),
            )
            .expect_err("LiteRT ANE must fail closed synchronously");
        assert_eq!(litert_err.kind(), io::ErrorKind::Unsupported);
    }

    #[test]
    fn lan_peer_falls_back_gracefully_when_offline() {
        let root = std::env::temp_dir().join(format!(
            "memex-llm-fb-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let mgr = LlmManager::new(root);
        mgr.set_lan_peer_url(Some("http://127.0.0.1:1")).unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink: EventSink = {
            let events = Arc::clone(&events);
            Arc::new(move |v| {
                events.lock().unwrap().push(v);
            })
        };
        let resp = mgr
            .handle(
                &json!({
                    "op": "generate",
                    "tier": "deep",
                    "modelId": LAN_PEER_ID,
                    "prompt": "hello"
                }),
                sink,
            )
            .unwrap();
        assert_eq!(resp["ok"], true);
        assert!(resp["reqId"].as_str().is_some());

        // Wait briefly for the background worker to emit fallback + error (no local model file).
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let guard = events.lock().unwrap();
            if guard
                .iter()
                .any(|e| e["kind"] == "error" || e["kind"] == "done")
            {
                assert!(guard.iter().any(|e| e["kind"] == "fallback"));
                return;
            }
            drop(guard);
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("timed out waiting for fallback event");
    }
}
