//! Generic `IRenderTree@1` + `FaceLocal` page evaluator for Android.
//!
//! Loads `.memex` pages (such as `fleet.memex` and `daily-note.memex`) through
//! `literate-eval`, exports typed `IRenderTree@1` JSON snapshots, keeps each
//! viewer's `FaceLocal` state isolated in a [`LocalStore`] with zero CRDT
//! writes on viewer-local UI actions, and dispatches generic `ui::Face` events
//! back into Lina with explicit typed errors and zero sentinels.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

use literate_eval::facelocal::{LocalStore, LocalWrite, Locals};
use literate_eval::pagemod::{dispatch_local, faces_local, Card, Msg, PageEv};
use serde::{Deserialize, Serialize};
use serde_json::Value;

// r[impl android.rendertree.jni-bridge]
/// Explicit typed error reported across the Android JNI boundary.
/// Never smuggled as `-1`, empty string, or `Value::Null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum BridgeError {
    InvalidRequest { message: String },
    SessionNotFound { session_id: String },
    PageParseError { message: String },
    MissingIncludes { missing: Vec<String> },
    EvalFault { message: String },
    DispatchRejected { message: String },
    SerializationError { message: String },
}

/// Explicit typed JSON envelope returned by every RenderTree JNI entry point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum BridgeResponse<T> {
    Ok { data: T },
    Err { error: BridgeError },
}

impl<T: Serialize> BridgeResponse<T> {
    pub fn from_result(res: Result<T, BridgeError>) -> Self {
        match res {
            Ok(data) => Self::Ok { data },
            Err(error) => Self::Err { error },
        }
    }

    pub fn to_json_string(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|e| {
            let fallback: BridgeResponse<Value> = BridgeResponse::Err {
                error: BridgeError::SerializationError {
                    message: e.to_string(),
                },
            };
            serde_json::to_string(&fallback).unwrap_or_else(|_| {
                r#"{"status":"err","error":{"code":"serialization_error","message":"failed to encode bridge response"}}"#
                    .to_string()
            })
        })
    }
}

/// Input event commit phase for text fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputPhase {
    #[default]
    Input,
    Change,
}

/// Generic `ui::Face` interaction dispatched from `RenderTreeCompose.kt`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiFaceEvent {
    Click {
        target: String,
        action: String,
        #[serde(default)]
        payload: Option<String>,
    },
    Input {
        target: String,
        field: String,
        value: String,
        #[serde(default)]
        phase: InputPhase,
    },
    Select {
        target: String,
        field: String,
        value: String,
    },
    Checkbox {
        target: String,
        field: String,
        checked: bool,
    },
    Toggle {
        target: String,
        field: String,
        checked: bool,
    },
    Action {
        target: String,
        action: String,
        #[serde(default)]
        data_action: Option<String>,
        #[serde(default)]
        payload: Option<String>,
    },
    Scroll {
        target: String,
        field: String,
        offset_y: f64,
        #[serde(default)]
        max_offset_y: Option<f64>,
    },
    Expand {
        target: String,
        field: String,
        expanded: bool,
    },
}

impl UiFaceEvent {
    pub fn target(&self) -> &str {
        match self {
            Self::Click { target, .. }
            | Self::Input { target, .. }
            | Self::Select { target, .. }
            | Self::Checkbox { target, .. }
            | Self::Toggle { target, .. }
            | Self::Action { target, .. }
            | Self::Scroll { target, .. }
            | Self::Expand { target, .. } => target,
        }
    }

    /// Translate the typed Android event into a `literate_eval::pagemod::Msg`.
    pub fn to_page_msg(&self) -> Result<Msg, BridgeError> {
        let target = self.target().trim();
        if target.is_empty() {
            return Err(BridgeError::InvalidRequest {
                message: "event target card id must not be empty".to_string(),
            });
        }
        match self {
            Self::Click {
                action, payload, ..
            } => {
                if action.trim().is_empty() {
                    return Err(BridgeError::InvalidRequest {
                        message: "click event requires a non-empty action".to_string(),
                    });
                }
                let val = payload.clone().unwrap_or_default();
                Ok(Msg {
                    name: action.clone(),
                    target: target.to_string(),
                    ev: Some(PageEv {
                        kind: "click".to_string(),
                        key: val.clone(),
                        value: val,
                        ..PageEv::default()
                    }),
                })
            }
            Self::Input {
                field,
                value,
                phase,
                ..
            } => {
                if field.trim().is_empty() {
                    return Err(BridgeError::InvalidRequest {
                        message: "input event requires a non-empty field".to_string(),
                    });
                }
                let kind = match phase {
                    InputPhase::Input => "input",
                    InputPhase::Change => "change",
                };
                Ok(Msg {
                    name: "input".to_string(),
                    target: target.to_string(),
                    ev: Some(PageEv {
                        kind: kind.to_string(),
                        key: field.clone(),
                        value: value.clone(),
                        ..PageEv::default()
                    }),
                })
            }
            Self::Select { field, value, .. } => {
                if field.trim().is_empty() {
                    return Err(BridgeError::InvalidRequest {
                        message: "select event requires a non-empty field".to_string(),
                    });
                }
                Ok(Msg {
                    name: "input".to_string(),
                    target: target.to_string(),
                    ev: Some(PageEv {
                        kind: "select".to_string(),
                        key: field.clone(),
                        value: value.clone(),
                        ..PageEv::default()
                    }),
                })
            }
            Self::Checkbox { field, checked, .. } => {
                if field.trim().is_empty() {
                    return Err(BridgeError::InvalidRequest {
                        message: "checkbox event requires a non-empty field".to_string(),
                    });
                }
                Ok(Msg {
                    name: "input".to_string(),
                    target: target.to_string(),
                    ev: Some(PageEv {
                        kind: "checkbox".to_string(),
                        key: field.clone(),
                        value: if *checked { "true" } else { "false" }.to_string(),
                        ..PageEv::default()
                    }),
                })
            }
            Self::Toggle { field, checked, .. } => {
                if field.trim().is_empty() {
                    return Err(BridgeError::InvalidRequest {
                        message: "toggle event requires a non-empty field".to_string(),
                    });
                }
                Ok(Msg {
                    name: "input".to_string(),
                    target: target.to_string(),
                    ev: Some(PageEv {
                        kind: "toggle".to_string(),
                        key: field.clone(),
                        value: if *checked { "true" } else { "false" }.to_string(),
                        ..PageEv::default()
                    }),
                })
            }
            Self::Action {
                action,
                data_action,
                payload,
                ..
            } => {
                if action.trim().is_empty() {
                    return Err(BridgeError::InvalidRequest {
                        message: "action event requires a non-empty action".to_string(),
                    });
                }
                let hit = data_action
                    .clone()
                    .filter(|s| !s.is_empty())
                    .or_else(|| payload.clone())
                    .unwrap_or_default();
                Ok(Msg {
                    name: action.clone(),
                    target: target.to_string(),
                    ev: Some(PageEv {
                        kind: "action".to_string(),
                        key: hit.clone(),
                        value: hit,
                        ..PageEv::default()
                    }),
                })
            }
            Self::Scroll {
                field,
                offset_y,
                max_offset_y,
                ..
            } => {
                if field.trim().is_empty() {
                    return Err(BridgeError::InvalidRequest {
                        message: "scroll event requires a non-empty field".to_string(),
                    });
                }
                if !offset_y.is_finite() {
                    return Err(BridgeError::InvalidRequest {
                        message: "scroll offset_y must be finite".to_string(),
                    });
                }
                let encoded = match max_offset_y {
                    Some(max_y) if max_y.is_finite() => format!("scroll:{offset_y:.2}/{max_y:.2}"),
                    _ => format!("scroll:{offset_y:.2}"),
                };
                Ok(Msg {
                    name: "input".to_string(),
                    target: target.to_string(),
                    ev: Some(PageEv {
                        kind: "scroll".to_string(),
                        key: field.clone(),
                        value: encoded,
                        ..PageEv::default()
                    }),
                })
            }
            Self::Expand {
                field, expanded, ..
            } => {
                if field.trim().is_empty() {
                    return Err(BridgeError::InvalidRequest {
                        message: "expand event requires a non-empty field".to_string(),
                    });
                }
                Ok(Msg {
                    name: "input".to_string(),
                    target: target.to_string(),
                    ev: Some(PageEv {
                        kind: "expand".to_string(),
                        key: field.clone(),
                        value: if *expanded { "true" } else { "false" }.to_string(),
                        ..PageEv::default()
                    }),
                })
            }
        }
    }
}

/// Request to load a `.memex` page into a live Android `IRenderTree@1` session.
#[derive(Debug, Clone, Deserialize)]
pub struct LoadPageRequest {
    pub page_id: String,
    pub viewer_id: String,
    /// Raw `.memex` document text (fenced code/card blocks + Typst prose).
    #[serde(default)]
    pub memex_text: Option<String>,
    /// Optional pre-extracted Lina source (used when `memex_text` is omitted).
    #[serde(default)]
    pub source: Option<String>,
    /// Optional explicit card list (used when `memex_text` is omitted).
    #[serde(default)]
    pub cards: Vec<Card>,
    /// Optional kit sources keyed by `use "kit-name";` name.
    #[serde(default)]
    pub kits: BTreeMap<String, String>,
    /// Optional initial viewer-local `FaceLocal` values restored from device storage.
    #[serde(default)]
    pub initial_locals: Locals,
}

/// Request to dispatch one generic `ui::Face` event against an active session.
#[derive(Debug, Clone, Deserialize)]
pub struct DispatchEventRequest {
    pub session_id: String,
    #[serde(default)]
    pub viewer_id: Option<String>,
    pub event: UiFaceEvent,
}

/// Request to apply viewer-local `FaceLocal` values without emitting any CRDT op.
#[derive(Debug, Clone, Deserialize)]
pub struct UpdateLocalsRequest {
    pub session_id: String,
    #[serde(default)]
    pub viewer_id: Option<String>,
    pub writes: Vec<LocalWrite>,
}

/// Confirmation returned when a session is closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloseSessionResult {
    pub session_id: String,
    pub closed: bool,
}

/// Typed `IRenderTree@1` + `FaceLocal` snapshot returned to Android Compose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderTreeSnapshot {
    pub session_id: String,
    pub page_id: String,
    pub viewer_id: String,
    pub trees: BTreeMap<String, Value>,
    pub kinds: Vec<String>,
    pub local_state: Locals,
    pub shared_ops: Vec<Value>,
    pub local_writes: Vec<LocalWrite>,
    pub shared_write_count: usize,
    pub local_write_count: usize,
    pub handled: Option<String>,
}

/// Parsed `.memex` source cards and joined Lina source in reading order.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedMemex {
    pub source: String,
    pub cards: Vec<Card>,
}

/// Parse plain `.memex` text into ordered [`Card`] entries and spliced Lina source.
pub fn parse_memex_page(
    memex_text: &str,
    kits: &BTreeMap<String, String>,
) -> Result<ParsedMemex, BridgeError> {
    let mut cards: Vec<Card> = Vec::new();
    let mut code_parts: Vec<String> = Vec::new();
    let mut prose_lines: Vec<&str> = Vec::new();
    let mut active_fence: Option<(String, Vec<&str>)> = None;
    let mut next_card_idx: usize = 1;

    let flush_prose = |prose_lines: &mut Vec<&str>, cards: &mut Vec<Card>, idx: &mut usize| {
        let joined = prose_lines.join("\n");
        prose_lines.clear();
        if !joined.trim().is_empty() {
            let id = format!("c{}", *idx);
            *idx += 1;
            cards.push(Card {
                id,
                kind: "prose".to_string(),
                text: joined,
                h: 80.0,
                ..Card::default()
            });
        }
    };

    for raw_line in memex_text.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some((fence_kind, mut body)) = active_fence.take() {
            if line.trim() == "```" {
                let text = body.join("\n");
                let normalized_kind = match fence_kind.as_str() {
                    "" | "lina" | "mimas" | "nina" | "code" => {
                        code_parts.push(text.clone());
                        "code".to_string()
                    }
                    other => other.to_string(),
                };
                let id = format!("c{next_card_idx}");
                next_card_idx += 1;
                cards.push(Card {
                    id,
                    kind: normalized_kind,
                    text,
                    h: 80.0,
                    ..Card::default()
                });
            } else {
                body.push(line);
                active_fence = Some((fence_kind, body));
            }
            continue;
        }

        if let Some(rest) = line.strip_prefix("```") {
            flush_prose(&mut prose_lines, &mut cards, &mut next_card_idx);
            let kind = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            active_fence = Some((kind, Vec::new()));
        } else {
            prose_lines.push(line);
        }
    }

    if let Some((fence_kind, _)) = active_fence {
        return Err(BridgeError::PageParseError {
            message: format!("unclosed ```{fence_kind} fence in .memex document"),
        });
    }
    flush_prose(&mut prose_lines, &mut cards, &mut next_card_idx);

    let joined_code = code_parts.join("\n\n");
    let spliced = splice_kits(&joined_code, kits)?;
    Ok(ParsedMemex {
        source: spliced,
        cards,
    })
}

fn splice_kits(source: &str, kits: &BTreeMap<String, String>) -> Result<String, BridgeError> {
    if kits.is_empty() {
        return Ok(source.to_string());
    }
    literate_eval::splice_includes(source, |name| {
        kits.get(name)
            .or_else(|| {
                kits.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(name))
                    .map(|(_, v)| v)
            })
            .cloned()
    })
    .map_err(|missing| BridgeError::MissingIncludes { missing })
}

struct PageSession {
    page_id: String,
    default_viewer_id: String,
    source: String,
    cards: Vec<Card>,
    local_store: LocalStore,
}

impl PageSession {
    fn evaluate(
        &self,
        session_id: &str,
        viewer_id: &str,
        shared_ops: Vec<Value>,
        local_writes: Vec<LocalWrite>,
        handled: Option<String>,
    ) -> Result<RenderTreeSnapshot, BridgeError> {
        let locals = self.local_store.locals(&self.page_id, viewer_id);
        let evaluated = faces_local(&self.source, self.cards.clone(), &locals);
        if let Some(fault) = evaluated.fault {
            return Err(BridgeError::EvalFault { message: fault });
        }
        let shared_write_count = shared_ops.len();
        let local_write_count = local_writes.len();
        Ok(RenderTreeSnapshot {
            session_id: session_id.to_string(),
            page_id: self.page_id.clone(),
            viewer_id: viewer_id.to_string(),
            trees: evaluated.trees,
            kinds: evaluated.kinds.into_iter().map(|k| k.kind).collect(),
            local_state: locals,
            shared_ops,
            local_writes,
            shared_write_count,
            local_write_count,
            handled,
        })
    }

    fn apply_shared_ops(&mut self, ops: &[Value]) {
        for op in ops {
            match op.get("op").and_then(Value::as_str) {
                Some("prop") => {
                    let card_id = op.get("card").and_then(Value::as_str).unwrap_or_default();
                    let key = op.get("key").and_then(Value::as_str).unwrap_or_default();
                    let value = op.get("value").and_then(Value::as_str).unwrap_or_default();
                    if let Some(card) = self.cards.iter_mut().find(|c| c.id == card_id) {
                        card.props.insert(key.to_string(), value.to_string());
                    }
                }
                Some("write") => {
                    let card_id = op.get("card").and_then(Value::as_str).unwrap_or_default();
                    let text = op.get("text").and_then(Value::as_str).unwrap_or_default();
                    if let Some(card) = self.cards.iter_mut().find(|c| c.id == card_id) {
                        card.text = text.to_string();
                    }
                }
                Some("rekind") => {
                    let card_id = op.get("card").and_then(Value::as_str).unwrap_or_default();
                    let kind = op.get("kind").and_then(Value::as_str).unwrap_or_default();
                    if let Some(card) = self.cards.iter_mut().find(|c| c.id == card_id) {
                        card.kind = kind.to_string();
                    }
                }
                Some("delete") => {
                    let card_id = op.get("card").and_then(Value::as_str).unwrap_or_default();
                    self.cards.retain(|c| c.id != card_id);
                }
                Some("insert") => {
                    let id = op
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("c{}", self.cards.len() + 1));
                    let kind = op
                        .get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("prose")
                        .to_string();
                    let text = op
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    self.cards.push(Card {
                        id,
                        kind,
                        text,
                        h: 80.0,
                        ..Card::default()
                    });
                }
                _ => {}
            }
        }
    }
}

/// Multi-session Android `IRenderTree@1` runtime with per-viewer [`LocalStore`].
#[derive(Default)]
pub struct RenderTreeEngine {
    next_id: u64,
    sessions: HashMap<String, PageSession>,
}

impl RenderTreeEngine {
    pub fn load_page(&mut self, req: LoadPageRequest) -> Result<RenderTreeSnapshot, BridgeError> {
        let page_id = req.page_id.trim();
        let viewer_id = req.viewer_id.trim();
        if page_id.is_empty() {
            return Err(BridgeError::InvalidRequest {
                message: "page_id must not be empty".to_string(),
            });
        }
        if viewer_id.is_empty() {
            return Err(BridgeError::InvalidRequest {
                message: "viewer_id must not be empty".to_string(),
            });
        }

        let (source, cards) = match (req.memex_text, req.source) {
            (Some(memex), _) => {
                let parsed = parse_memex_page(&memex, &req.kits)?;
                (parsed.source, parsed.cards)
            }
            (None, Some(src)) => {
                let spliced = splice_kits(&src, &req.kits)?;
                let cards = if req.cards.is_empty() {
                    vec![Card {
                        id: "c1".to_string(),
                        kind: "code".to_string(),
                        text: spliced.clone(),
                        h: 80.0,
                        ..Card::default()
                    }]
                } else {
                    req.cards
                };
                (spliced, cards)
            }
            (None, None) => {
                return Err(BridgeError::InvalidRequest {
                    message: "either memex_text or source must be provided".to_string(),
                });
            }
        };

        let mut local_store = LocalStore::default();
        let initial_writes: Vec<LocalWrite> = req
            .initial_locals
            .into_iter()
            .flat_map(|(card, entries)| {
                entries.into_iter().map(move |(key, value)| LocalWrite {
                    card: card.clone(),
                    key,
                    value,
                })
            })
            .collect();
        local_store.apply(page_id, viewer_id, &initial_writes);

        self.next_id += 1;
        let session_id = format!("rt-{}", self.next_id);
        let session = PageSession {
            page_id: page_id.to_string(),
            default_viewer_id: viewer_id.to_string(),
            source,
            cards,
            local_store,
        };
        let snapshot = session.evaluate(&session_id, viewer_id, Vec::new(), Vec::new(), None)?;
        self.sessions.insert(session_id, session);
        Ok(snapshot)
    }

    pub fn snapshot(
        &self,
        session_id: &str,
        viewer_override: Option<&str>,
    ) -> Result<RenderTreeSnapshot, BridgeError> {
        let session =
            self.sessions
                .get(session_id)
                .ok_or_else(|| BridgeError::SessionNotFound {
                    session_id: session_id.to_string(),
                })?;
        let viewer_id = viewer_override
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(&session.default_viewer_id);
        session.evaluate(session_id, viewer_id, Vec::new(), Vec::new(), None)
    }

    pub fn dispatch(
        &mut self,
        req: DispatchEventRequest,
    ) -> Result<RenderTreeSnapshot, BridgeError> {
        let msg = req.event.to_page_msg()?;
        let session =
            self.sessions
                .get_mut(&req.session_id)
                .ok_or_else(|| BridgeError::SessionNotFound {
                    session_id: req.session_id.clone(),
                })?;
        let viewer_id = req
            .viewer_id
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(&session.default_viewer_id)
            .to_string();

        let locals = session.local_store.locals(&session.page_id, &viewer_id);
        let dispatched = dispatch_local(&session.source, session.cards.clone(), &msg, &locals);
        if let Some(fault) = dispatched.fault {
            return Err(BridgeError::EvalFault { message: fault });
        }
        if !dispatched.ops.is_empty() {
            session.apply_shared_ops(&dispatched.ops);
        }
        if !dispatched.local.is_empty() {
            session
                .local_store
                .apply(&session.page_id, &viewer_id, &dispatched.local);
        }
        let handled = if dispatched.handled.is_empty() {
            None
        } else {
            Some(dispatched.handled)
        };
        session.evaluate(
            &req.session_id,
            &viewer_id,
            dispatched.ops,
            dispatched.local,
            handled,
        )
    }

    pub fn update_locals(
        &mut self,
        req: UpdateLocalsRequest,
    ) -> Result<RenderTreeSnapshot, BridgeError> {
        let session =
            self.sessions
                .get_mut(&req.session_id)
                .ok_or_else(|| BridgeError::SessionNotFound {
                    session_id: req.session_id.clone(),
                })?;
        let viewer_id = req
            .viewer_id
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(&session.default_viewer_id)
            .to_string();
        session
            .local_store
            .apply(&session.page_id, &viewer_id, &req.writes);
        session.evaluate(&req.session_id, &viewer_id, Vec::new(), req.writes, None)
    }

    pub fn close_session(&mut self, session_id: &str) -> Result<CloseSessionResult, BridgeError> {
        if self.sessions.remove(session_id).is_some() {
            Ok(CloseSessionResult {
                session_id: session_id.to_string(),
                closed: true,
            })
        } else {
            Err(BridgeError::SessionNotFound {
                session_id: session_id.to_string(),
            })
        }
    }
}

static ENGINE: OnceLock<Mutex<RenderTreeEngine>> = OnceLock::new();

fn with_engine<T>(
    f: impl FnOnce(&mut RenderTreeEngine) -> Result<T, BridgeError>,
) -> BridgeResponse<T>
where
    T: Serialize,
{
    let mutex = ENGINE.get_or_init(|| Mutex::new(RenderTreeEngine::default()));
    match mutex.lock() {
        Ok(mut guard) => BridgeResponse::from_result(f(&mut guard)),
        Err(poisoned) => {
            let mut guard = poisoned.into_inner();
            BridgeResponse::from_result(f(&mut guard))
        }
    }
}

pub fn handle_load_page_json(request_json: &str) -> String {
    match serde_json::from_str::<LoadPageRequest>(request_json) {
        Ok(req) => with_engine(|eng| eng.load_page(req)).to_json_string(),
        Err(e) => BridgeResponse::<RenderTreeSnapshot>::Err {
            error: BridgeError::InvalidRequest {
                message: e.to_string(),
            },
        }
        .to_json_string(),
    }
}

pub fn handle_snapshot_json(session_id: &str, viewer_id: Option<&str>) -> String {
    with_engine(|eng| eng.snapshot(session_id, viewer_id)).to_json_string()
}

pub fn handle_dispatch_event_json(request_json: &str) -> String {
    match serde_json::from_str::<DispatchEventRequest>(request_json) {
        Ok(req) => with_engine(|eng| eng.dispatch(req)).to_json_string(),
        Err(e) => BridgeResponse::<RenderTreeSnapshot>::Err {
            error: BridgeError::InvalidRequest {
                message: e.to_string(),
            },
        }
        .to_json_string(),
    }
}

pub fn handle_update_locals_json(request_json: &str) -> String {
    match serde_json::from_str::<UpdateLocalsRequest>(request_json) {
        Ok(req) => with_engine(|eng| eng.update_locals(req)).to_json_string(),
        Err(e) => BridgeResponse::<RenderTreeSnapshot>::Err {
            error: BridgeError::InvalidRequest {
                message: e.to_string(),
            },
        }
        .to_json_string(),
    }
}

pub fn handle_close_session_json(session_id: &str) -> String {
    with_engine(|eng| eng.close_session(session_id)).to_json_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SPLIT_FLEET_MEMEX: &str = r#"```agentsfactory
Memex Agents Factory
```

```lina
use ui;

struct Seat {
    tab: str = "chat",
    draft: str = "",
    selected_model: str = "gemini-neon",
    voice_enabled: bool = false,
    scroll_note: str = "",
    expanded: bool = false,
    last_hit: str = "",
}

struct MiniFleet @card(agentsfactory) {
    messages: [str],
    seat: Seat,
}

impl MiniFleet {
    fn from_text(_text: str) -> MiniFleet {
        MiniFleet { messages = ["Welcome"], seat = Seat { } }
    }
    fn local(self) -> Seat { self.seat }
    fn with_local(self, mine: Seat) -> MiniFleet { MiniFleet { seat = mine, ..self } }
}

fn pick_tab(f: MiniFleet, tab: str) -> MiniFleet { f.seat.tab = tab; f }
fn edit_draft(f: MiniFleet, v: str) -> MiniFleet { f.seat.draft = v; f }
fn pick_model(f: MiniFleet, m: str) -> MiniFleet { f.seat.selected_model = m; f }
fn toggle_voice(f: MiniFleet, on: bool) -> MiniFleet { f.seat.voice_enabled = on; f }
fn hit_svg(f: MiniFleet, hit: str) -> MiniFleet { f.seat.last_hit = hit; f }
fn note_scroll(f: MiniFleet, pos: str) -> MiniFleet { f.seat.scroll_note = pos; f }
fn set_expanded(f: MiniFleet, v: str) -> MiniFleet { f.seat.expanded = v == "true"; f }
fn send_msg(f: MiniFleet) -> MiniFleet {
    if f.seat.draft == "" { return f }
    f.messages.push(f.seat.draft);
    f.seat.draft = "";
    f
}

impl ui::Face for MiniFleet {
    fn view(self) -> ui::View<MiniFleet> {
        ui::vstack([
            ui::hstack([
                ui::button("Chat", |f| pick_tab(f, "chat")),
                ui::button("Needs you", |f| pick_tab(f, "needs-you")),
            ]),
            ui::input(self.seat.draft, edit_draft, false, "Draft", "Ask anything"),
            ui::select(self.seat.selected_model, ["gemini-neon", "claude-opus"], pick_model),
            ui::checkbox(self.seat.voice_enabled, "Voice", toggle_voice),
            ui::svg("<svg viewBox=\"0 0 24 24\"><rect data-action=\"item:42\" width=\"24\" height=\"24\"/></svg>", hit_svg),
            ui::input(self.seat.scroll_note, note_scroll),
            ui::input(if self.seat.expanded { "true" } else { "false" }, set_expanded),
            ui::button("Send", send_msg),
            ui::text(f"tab={self.seat.tab} msgs={self.messages.len()} model={self.seat.selected_model} voice={self.seat.voice_enabled} hit={self.seat.last_hit} scroll={self.seat.scroll_note} exp={self.seat.expanded}"),
        ])
    }
}
```
"#;

    const DAILY_NOTE_MEMEX: &str = r#"= Daily Note

```dailynote
Daily Note
```

```lina
use ui;

struct DailyLocal { folded: bool = false, draft: str = "" }
struct MiniDaily @card(dailynote) { entries: [str], mine: DailyLocal }

impl MiniDaily {
    fn from_text(_t: str) -> MiniDaily { MiniDaily { entries = ["Standup"], mine = DailyLocal { } } }
    fn local(self) -> DailyLocal { self.mine }
    fn with_local(self, mine: DailyLocal) -> MiniDaily { MiniDaily { mine, ..self } }
}

impl ui::Face for MiniDaily {
    fn view(self) -> ui::View<MiniDaily> {
        ui::vstack([
            ui::button("Fold", |d: MiniDaily| { d.mine.folded = !d.mine.folded; d }),
            ui::text(f"entries={self.entries.len()} folded={self.mine.folded}"),
        ])
    }
}
```
"#;

    fn summary_text(snap: &RenderTreeSnapshot, card_id: &str) -> String {
        snap.trees[card_id]["kids"][0]["kids"]
            .as_array()
            .and_then(|kids| kids.last())
            .and_then(|n| n["text"].as_str())
            .unwrap_or_default()
            .to_string()
    }

    // r[verify android.rendertree.jni-bridge]
    #[test]
    fn parse_memex_extracts_cards_and_rejects_unclosed_fence() {
        let parsed = parse_memex_page(DAILY_NOTE_MEMEX, &BTreeMap::new()).expect("valid memex");
        assert_eq!(parsed.cards.len(), 3);
        assert_eq!(parsed.cards[0].kind, "prose");
        assert_eq!(parsed.cards[1].kind, "dailynote");
        assert_eq!(parsed.cards[2].kind, "code");
        assert!(parsed.source.contains("struct MiniDaily"));

        let broken = "```lina\nlet x = 1\n";
        let err = parse_memex_page(broken, &BTreeMap::new()).unwrap_err();
        assert!(matches!(err, BridgeError::PageParseError { .. }));
    }

    // r[verify android.rendertree.jni-bridge]
    #[test]
    fn facelocal_events_emit_zero_crdt_writes_and_shared_send_writes_once() {
        let mut eng = RenderTreeEngine::default();
        let initial = eng
            .load_page(LoadPageRequest {
                page_id: "agents/fleet".to_string(),
                viewer_id: "android-a".to_string(),
                memex_text: Some(SPLIT_FLEET_MEMEX.to_string()),
                source: None,
                cards: Vec::new(),
                kits: BTreeMap::new(),
                initial_locals: Locals::new(),
            })
            .expect("load fleet");

        assert!(initial.trees.contains_key("c1"));
        assert_eq!(initial.trees["c1"]["local"], json!(true));
        assert_eq!(initial.shared_write_count, 0);

        // Switch tab (click): strictly viewer-local, 0 CRDT ops.
        let s1 = eng
            .dispatch(DispatchEventRequest {
                session_id: initial.session_id.clone(),
                viewer_id: None,
                event: UiFaceEvent::Click {
                    target: "c1".to_string(),
                    action: "ui:0/0/1".to_string(),
                    payload: None,
                },
            })
            .expect("click needs-you tab");
        assert_eq!(s1.shared_write_count, 0);
        assert!(s1.shared_ops.is_empty());
        assert_eq!(s1.local_write_count, 1);

        // Type draft (input): strictly viewer-local, 0 CRDT ops.
        let s2 = eng
            .dispatch(DispatchEventRequest {
                session_id: initial.session_id.clone(),
                viewer_id: None,
                event: UiFaceEvent::Input {
                    target: "c1".to_string(),
                    field: "ui:0/1".to_string(),
                    value: "ship phase 1".to_string(),
                    phase: InputPhase::Input,
                },
            })
            .expect("input draft");
        assert_eq!(s2.shared_write_count, 0);
        assert_eq!(s2.local_write_count, 1);

        // Select model, toggle checkbox, svg data-action, scroll, expand: all 0 CRDT ops.
        let s3 = eng
            .dispatch(DispatchEventRequest {
                session_id: initial.session_id.clone(),
                viewer_id: None,
                event: UiFaceEvent::Select {
                    target: "c1".to_string(),
                    field: "ui:0/2".to_string(),
                    value: "claude-opus".to_string(),
                },
            })
            .expect("select model");
        assert_eq!(s3.shared_write_count, 0);

        let s4 = eng
            .dispatch(DispatchEventRequest {
                session_id: initial.session_id.clone(),
                viewer_id: None,
                event: UiFaceEvent::Checkbox {
                    target: "c1".to_string(),
                    field: "ui:0/3".to_string(),
                    checked: true,
                },
            })
            .expect("checkbox voice");
        assert_eq!(s4.shared_write_count, 0);

        let s5 = eng
            .dispatch(DispatchEventRequest {
                session_id: initial.session_id.clone(),
                viewer_id: None,
                event: UiFaceEvent::Action {
                    target: "c1".to_string(),
                    action: "ui:0/4".to_string(),
                    data_action: Some("item:42".to_string()),
                    payload: None,
                },
            })
            .expect("svg data-action");
        assert_eq!(s5.shared_write_count, 0);

        let s6 = eng
            .dispatch(DispatchEventRequest {
                session_id: initial.session_id.clone(),
                viewer_id: None,
                event: UiFaceEvent::Scroll {
                    target: "c1".to_string(),
                    field: "ui:0/5".to_string(),
                    offset_y: 120.5,
                    max_offset_y: Some(400.0),
                },
            })
            .expect("scroll event");
        assert_eq!(s6.shared_write_count, 0);

        let s7 = eng
            .dispatch(DispatchEventRequest {
                session_id: initial.session_id.clone(),
                viewer_id: None,
                event: UiFaceEvent::Expand {
                    target: "c1".to_string(),
                    field: "ui:0/6".to_string(),
                    expanded: true,
                },
            })
            .expect("expand event");
        assert_eq!(s7.shared_write_count, 0);
        assert_eq!(
            summary_text(&s7, "c1"),
            "tab=needs-you msgs=1 model=claude-opus voice=true hit=item:42 scroll=scroll:120.50/400.00 exp=true"
        );

        // Toggle back off: 0 CRDT ops.
        let s8 = eng
            .dispatch(DispatchEventRequest {
                session_id: initial.session_id.clone(),
                viewer_id: None,
                event: UiFaceEvent::Toggle {
                    target: "c1".to_string(),
                    field: "ui:0/3".to_string(),
                    checked: false,
                },
            })
            .expect("toggle voice off");
        assert_eq!(s8.shared_write_count, 0);

        // Shared send emits 1 CRDT op and clears local draft.
        let sent = eng
            .dispatch(DispatchEventRequest {
                session_id: initial.session_id.clone(),
                viewer_id: None,
                event: UiFaceEvent::Click {
                    target: "c1".to_string(),
                    action: "ui:0/7".to_string(),
                    payload: None,
                },
            })
            .expect("send message");
        assert_eq!(sent.shared_write_count, 1);
        assert!(summary_text(&sent, "c1").contains("msgs=2"));

        // Viewer B sees shared message count (2) with fresh isolated local state.
        let viewer_b = eng
            .snapshot(&initial.session_id, Some("android-b"))
            .expect("viewer b snapshot");
        assert_eq!(
            summary_text(&viewer_b, "c1"),
            "tab=chat msgs=2 model=gemini-neon voice=false hit= scroll= exp=false"
        );
    }

    // r[verify android.rendertree.jni-bridge]
    #[test]
    fn daily_note_and_structured_errors_use_zero_sentinels() {
        let mut eng = RenderTreeEngine::default();
        let daily = eng
            .load_page(LoadPageRequest {
                page_id: "daily-note".to_string(),
                viewer_id: "phone".to_string(),
                memex_text: Some(DAILY_NOTE_MEMEX.to_string()),
                source: None,
                cards: Vec::new(),
                kits: BTreeMap::new(),
                initial_locals: Locals::new(),
            })
            .expect("load daily note");
        assert_eq!(summary_text(&daily, "c2"), "entries=1 folded=false");

        let folded = eng
            .dispatch(DispatchEventRequest {
                session_id: daily.session_id.clone(),
                viewer_id: None,
                event: UiFaceEvent::Click {
                    target: "c2".to_string(),
                    action: "ui:0/0".to_string(),
                    payload: None,
                },
            })
            .expect("fold daily heading");
        assert_eq!(folded.shared_write_count, 0);
        assert_eq!(summary_text(&folded, "c2"), "entries=1 folded=true");

        let missing = eng.snapshot("rt-9999", None).unwrap_err();
        assert!(matches!(missing, BridgeError::SessionNotFound { .. }));

        let json_err = handle_dispatch_event_json("{not valid json");
        let parsed: BridgeResponse<RenderTreeSnapshot> =
            serde_json::from_str(&json_err).expect("parse structured error");
        assert!(matches!(
            parsed,
            BridgeResponse::Err {
                error: BridgeError::InvalidRequest { .. }
            }
        ));

        let closed = eng.close_session(&daily.session_id).expect("close session");
        assert!(closed.closed);
    }
}
