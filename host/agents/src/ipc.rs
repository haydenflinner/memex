//! Private `0600` Unix domain socket loopback IPC server (`memex.agents.v1`).
//!
//! - Control plane: line-delimited `human` JSON (`RpcRequest` / `RpcResponse`).
//! - Event stream: bounded `after_seq` ring buffer storing `AgentEvent` records
//!   whose payloads are deterministic RFC 8949 CBOR (`ciborium 0.2.2`).

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast;

use crate::accounts::AccountStore;
use crate::auth::{self, AgentTarget, GateConfig};
use crate::coordinator::{
    CoordinatorError, CoordinatorStore, CronClock, CronJob, MailRecordResult, WakeupEvent,
    WorkerDoneResult,
};
use crate::driver::{Backend, DriverError, EventSink, SpawnContext};
use crate::drivers::spawn_driver;
use crate::ext_adapter::{AskQuestion, ExternalItem, ItemStatus, ItemUpdateRequest};
use crate::guard::redact_secrets;
use crate::pairing::PairingManager;
use crate::protocol::{
    decode_cbor, encode_cbor, now_ms, AccountQuota, AgentEvent, AgentHandle, AgentState,
    ApprovalRequest, HandoffSpec, HarnessKind, LaunchSpec, PermissionMode, PromptPayload,
    RpcRequest, RpcResponse, SteerOutcome, ViewMode, AGENTS_PROTOCOL,
};
use crate::pty_bridge::{PtySessionMap, TtyClient};

const MAX_EVENT_RING: usize = 4096;

/// Shared daemon state served over the `0600` Unix domain socket and optional loopback HTTP bridge.
pub struct DaemonState {
    pub host_id: String,
    pub gate: GateConfig,
    pub accounts: AccountStore,
    pairing: PairingManager,
    live_drivers: bool,
    self_weak: Weak<DaemonState>,
    events_tx: broadcast::Sender<AgentEvent>,
    inner: Mutex<Inner>,
}

struct Inner {
    next_seq: u64,
    user_seq: u64,
    agents: BTreeMap<String, AgentHandle>,
    backends: BTreeMap<String, Arc<dyn Backend>>,
    approvals: BTreeMap<String, ApprovalRequest>,
    quotas: BTreeMap<String, AccountQuota>,
    events: VecDeque<AgentEvent>,
    pty_sessions: PtySessionMap,
    coordinator: CoordinatorStore,
}

impl DaemonState {
    pub fn new(host_id: impl Into<String>, gate: GateConfig, accounts: AccountStore) -> Arc<Self> {
        Self::build(host_id, gate, accounts, false)
    }

    pub fn new_live(
        host_id: impl Into<String>,
        gate: GateConfig,
        accounts: AccountStore,
    ) -> Arc<Self> {
        Self::build(host_id, gate, accounts, true)
    }

    fn build(
        host_id: impl Into<String>,
        gate: GateConfig,
        accounts: AccountStore,
        live_drivers: bool,
    ) -> Arc<Self> {
        let host_id = host_id.into();
        let (events_tx, _) = broadcast::channel(512);
        Arc::new_cyclic(|weak| Self {
            host_id,
            gate,
            accounts,
            pairing: PairingManager::ephemeral(),
            live_drivers,
            self_weak: weak.clone(),
            events_tx,
            inner: Mutex::new(Inner {
                next_seq: 1,
                user_seq: 1,
                agents: BTreeMap::new(),
                backends: BTreeMap::new(),
                approvals: BTreeMap::new(),
                quotas: BTreeMap::new(),
                events: VecDeque::with_capacity(256),
                pty_sessions: PtySessionMap::new(),
                coordinator: CoordinatorStore::new(),
            }),
        })
    }

    pub fn subscribe_broadcast(&self) -> broadcast::Receiver<AgentEvent> {
        self.events_tx.subscribe()
    }

    pub fn pairing(&self) -> &PairingManager {
        &self.pairing
    }

    pub fn live_drivers_enabled(&self) -> bool {
        self.live_drivers
    }

    pub fn approvals(&self) -> Vec<ApprovalRequest> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.approvals.values().cloned().collect()
    }

    pub fn next_seq(&self) -> u64 {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.next_seq
    }

    /// Encode one `AgentEvent` as a JSON envelope carrying both canonical
    /// `payload_cbor_b64` and decoded `payload` for loopback HTTP/SSE bridges.
    pub fn event_to_json(ev: &AgentEvent) -> Value {
        let payload = decode_cbor::<Value>(&ev.payload_cbor).unwrap_or(Value::Null);
        json!({
            "seq": ev.seq,
            "agent_id": ev.agent_id,
            "ts_ms": ev.ts_ms,
            "kind": ev.kind,
            "payload": payload,
            "payload_cbor_b64": data_encoding::BASE64URL_NOPAD.encode(&ev.payload_cbor),
        })
    }

    /// Cleanly stop every active live backend child process on daemon exit.
    pub fn shutdown_all(&self) {
        let backends: Vec<Arc<dyn Backend>> = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut guard.backends).into_values().collect()
        };
        for backend in backends {
            let _ = backend.stop();
        }
    }

    /// Push a CBOR-encoded event into the bounded `after_seq` ring buffer.
    pub fn push_event(&self, agent_id: &str, kind: &str, payload: &Value) -> AgentEvent {
        let safe_payload = redact_value(payload);
        let payload_cbor = encode_cbor(&safe_payload).unwrap_or_default();
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let seq = guard.next_seq;
        guard.next_seq += 1;
        let ev = AgentEvent {
            seq,
            agent_id: agent_id.to_owned(),
            ts_ms: now_ms(),
            kind: kind.to_owned(),
            payload_cbor,
        };
        if guard.events.len() >= MAX_EVENT_RING {
            guard.events.pop_front();
        }
        guard.events.push_back(ev.clone());
        drop(guard);
        let _ = self.events_tx.send(ev.clone());
        ev
    }

    /// Replay events strictly after `after_seq`, optionally filtered by `agent_id`.
    pub fn events_after(&self, agent_id: Option<&str>, after_seq: u64) -> Vec<AgentEvent> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .events
            .iter()
            .filter(|ev| ev.seq > after_seq && agent_id.is_none_or(|id| ev.agent_id == id))
            .cloned()
            .collect()
    }

    pub fn roster(&self) -> Vec<AgentHandle> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.agents.values().cloned().collect()
    }

    pub fn quotas(&self) -> Vec<AccountQuota> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.quotas.values().cloned().collect()
    }

    pub fn user_seq(&self) -> u64 {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.user_seq
    }

    pub fn coordinator_list_items(&self, needs_you_only: bool) -> Vec<ExternalItem> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.coordinator.list_items(needs_you_only)
    }

    pub fn coordinator_create_item(
        &self,
        bot_name: &str,
        title: &str,
        description: &str,
        status: ItemStatus,
        pending_asks: Vec<AskQuestion>,
    ) -> Result<ExternalItem, CoordinatorError> {
        let now = now_ms();
        let item = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.coordinator.create_item(
                bot_name,
                title,
                description,
                status,
                pending_asks,
                now,
            )?
        };
        let ev_kind = if item.status == ItemStatus::NeedsYou {
            "needs_you"
        } else {
            "item_updated"
        };
        let _ = self.push_event(
            &item.bot_name,
            ev_kind,
            &json!({
                "item_id": item.id,
                "version": item.version,
                "title": item.title,
                "body": item.description,
                "status": item.status,
                "deep_link": format!("memex-app://needs-you?item_id={}", item.id),
            }),
        );
        Ok(item)
    }

    pub fn coordinator_reply_item(
        &self,
        req: &ItemUpdateRequest,
    ) -> Result<(ExternalItem, WakeupEvent), CoordinatorError> {
        let now = now_ms();
        let (updated, wakeup) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.coordinator.reply_item(req, now)?
        };
        let _ = self.push_event(
            &updated.bot_name,
            "item_updated",
            &json!({
                "item_id": updated.id,
                "version": updated.version,
                "status": updated.status,
                "wakeup_seq": wakeup.seq,
            }),
        );
        Ok((updated, wakeup))
    }

    pub fn coordinator_record_worker_done(
        &self,
        agent_id: &str,
        item_id: Option<u64>,
        outcome: &str,
        summary: &str,
    ) -> Result<WorkerDoneResult, CoordinatorError> {
        let now = now_ms();
        let res = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .coordinator
                .record_worker_done(agent_id, item_id, outcome, summary, now)?
        };
        let _ = self.push_event(
            agent_id,
            "worker_done",
            &json!({
                "mail_id": res.mail.mail_id,
                "wakeup_seq": res.wakeup.seq,
                "item_id": item_id,
                "outcome": res.mail.outcome,
                "summary": res.mail.body,
            }),
        );
        if let Some(ref notify_kind) = res.notify_event_kind {
            let _ = self.push_event(
                agent_id,
                notify_kind,
                &json!({
                    "mail_id": res.mail.mail_id,
                    "item_id": item_id,
                    "severity": res.mail.severity,
                    "subject": res.mail.subject,
                    "body": res.mail.body,
                }),
            );
        }
        Ok(res)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn coordinator_record_mail(
        &self,
        kind: &str,
        from_agent: &str,
        to_agent: &str,
        item_id: Option<u64>,
        subject: &str,
        body: &str,
        severity: &str,
    ) -> Result<MailRecordResult, CoordinatorError> {
        let now = now_ms();
        let res = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.coordinator.record_mail(
                kind, from_agent, to_agent, item_id, subject, body, severity, now,
            )?
        };
        let event_kind = res.notify_event_kind.as_deref().unwrap_or(&res.mail.kind);
        let _ = self.push_event(
            &res.mail.from_agent,
            event_kind,
            &json!({
                "mail_id": res.mail.mail_id,
                "item_id": item_id,
                "severity": res.mail.severity,
                "subject": res.mail.subject,
                "body": res.mail.body,
                "wakeup_seq": res.wakeup.as_ref().map(|w| w.seq),
            }),
        );
        Ok(res)
    }

    pub fn coordinator_wakeups_after(&self, after_seq: u64) -> Vec<WakeupEvent> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.coordinator.wakeups_after(after_seq)
    }

    pub fn coordinator_register_cron(
        &self,
        name: &str,
        schedule: &str,
        target_bot: &str,
        prompt: &str,
    ) -> Result<CronJob, CoordinatorError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .coordinator
            .register_cron(name, schedule, target_bot, prompt)
    }

    pub fn coordinator_list_crons(&self) -> Vec<CronJob> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.coordinator.list_crons()
    }

    pub fn coordinator_tick_crons(&self, clock: CronClock) -> Vec<WakeupEvent> {
        let fired = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.coordinator.tick_crons(clock)
        };
        for wakeup in &fired {
            let _ = self.push_event(&wakeup.agent_id, "cron_fired", &wakeup.payload);
        }
        fired
    }

    /// Handle a single `human` JSON control-plane RPC request.
    // r[impl otel.agents-rpc]
    pub fn handle_rpc(&self, req: RpcRequest) -> RpcResponse {
        let Some(trace_path) = crate::otel::trace_out_path() else {
            return self.dispatch_rpc(req);
        };
        let start_ns = crate::otel::now_unix_ns();
        let method = req.method.clone();
        let req_id = req.id.clone();
        let traceparent = req.traceparent.clone();
        let resp = self.dispatch_rpc(req);
        crate::otel::emit_rpc_span_to(
            &trace_path,
            traceparent.as_deref(),
            &method,
            &req_id,
            &self.host_id,
            start_ns,
            resp.ok,
            resp.code.as_deref(),
            resp.error.as_deref(),
        );
        resp
    }

    fn dispatch_rpc(&self, req: RpcRequest) -> RpcResponse {
        if req.protocol != AGENTS_PROTOCOL {
            return RpcResponse::err(
                req.id,
                "bad_protocol",
                format!("expected protocol '{AGENTS_PROTOCOL}'"),
            );
        }
        let now = now_ms();
        match req.method.as_str() {
            "health" => RpcResponse::ok(
                req.id,
                json!({
                    "ok": true,
                    "protocol": AGENTS_PROTOCOL,
                    "host_id": self.host_id,
                    "agents": self.roster().len(),
                }),
            ),
            "roster" => {
                let target = AgentTarget {
                    agent_id: "*",
                    harness: &HarnessKind::Claude,
                    worktree: None,
                };
                if let Err(e) =
                    auth::authorize(&self.gate, &req.keycard, auth::POWER_READ, &target, 0, now)
                {
                    return RpcResponse::err(req.id, "forbidden", e.to_string());
                }
                RpcResponse::ok(req.id, json!({ "agents": self.roster() }))
            }
            "quotas" => {
                let target = AgentTarget {
                    agent_id: "*",
                    harness: &HarnessKind::Claude,
                    worktree: None,
                };
                if let Err(e) =
                    auth::authorize(&self.gate, &req.keycard, auth::POWER_READ, &target, 0, now)
                {
                    return RpcResponse::err(req.id, "forbidden", e.to_string());
                }
                RpcResponse::ok(req.id, json!({ "quotas": self.quotas() }))
            }
            "subscribe" => {
                let agent_id = req.params.get("agent_id").and_then(Value::as_str);
                let after_seq = req
                    .params
                    .get("after_seq")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let target = AgentTarget {
                    agent_id: agent_id.unwrap_or("*"),
                    harness: &HarnessKind::Claude,
                    worktree: None,
                };
                if let Err(e) =
                    auth::authorize(&self.gate, &req.keycard, auth::POWER_READ, &target, 0, now)
                {
                    return RpcResponse::err(req.id, "forbidden", e.to_string());
                }
                let events = self.events_after(agent_id, after_seq);
                let encoded: Vec<Value> = events
                    .into_iter()
                    .map(|ev| {
                        json!({
                            "seq": ev.seq,
                            "agent_id": ev.agent_id,
                            "ts_ms": ev.ts_ms,
                            "kind": ev.kind,
                            "payload_cbor_b64": data_encoding::BASE64URL_NOPAD.encode(&ev.payload_cbor),
                        })
                    })
                    .collect();
                RpcResponse::ok(req.id, json!({ "events": encoded }))
            }
            "spawn" => self.rpc_spawn(req, now),
            "prompt" => self.rpc_prompt(req, now),
            "steer" => self.rpc_steer(req, now),
            "cancel" => self.rpc_cancel(req, now),
            "stop" => self.rpc_stop(req, now),
            "freeze_all" => self.rpc_freeze_all(req, now),
            "set_model" => self.rpc_set_model(req, now),
            "answer_approval" => self.rpc_answer_approval(req, now),
            "set_permission_mode" => self.rpc_set_permission_mode(req, now),
            "toggle_view" => self.rpc_toggle_view(req, now),
            "handoff" => self.rpc_handoff(req, now),
            "tty_attach" => self.rpc_tty_attach(req, now),
            "tty_detach" => self.rpc_tty_detach(req, now),
            "item_create" => self.rpc_item_create(req, now),
            "item_list" => self.rpc_item_list(req, now),
            "item_reply" => self.rpc_item_reply(req, now),
            "mail_send" => self.rpc_mail_send(req, now),
            "worker_done" => self.rpc_worker_done(req, now),
            "wakeups" => self.rpc_wakeups(req, now),
            "cron_register" => self.rpc_cron_register(req, now),
            "cron_list" => self.rpc_cron_list(req, now),
            "cron_tick" => self.rpc_cron_tick(req, now),
            other => RpcResponse::err(
                req.id,
                "unknown_method",
                format!("unknown method '{other}'"),
            ),
        }
    }

    fn rpc_spawn(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let spec: LaunchSpec = match serde_json::from_value(req.params) {
            Ok(s) => s,
            Err(e) => return RpcResponse::err(req.id, "bad_params", e.to_string()),
        };
        let keycard = if spec.keycard.is_empty() {
            &req.keycard
        } else {
            &spec.keycard
        };
        let agent_id = format!("ag-{}", uuid::Uuid::new_v4().simple());
        let target = AgentTarget {
            agent_id: &agent_id,
            harness: &spec.harness,
            worktree: None,
        };
        if let Err(e) = auth::authorize(&self.gate, keycard, auth::POWER_SPAWN, &target, 0, now) {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        if spec.permission_mode == PermissionMode::Bypass {
            if let Err(e) =
                auth::authorize(&self.gate, keycard, auth::POWER_BYPASS, &target, 0, now)
            {
                return RpcResponse::err(req.id, "forbidden", e.to_string());
            }
        }
        let default_model = match spec.harness {
            HarnessKind::Antigravity => crate::drivers::antigravity::DEFAULT_AGY_MODEL.to_owned(),
            _ => "default".to_owned(),
        };
        let resolved_model = spec
            .model
            .clone()
            .filter(|m| !m.trim().is_empty() && m != "default")
            .unwrap_or(default_model);
        let resolved_cwd = if spec.cwd.trim().is_empty() {
            std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| ".".into())
        } else {
            spec.cwd.clone()
        };
        let account = crate::protocol::AccountRef {
            id: spec.account_id.clone(),
            harness: spec.harness.clone(),
            label: format!("{} · {}", spec.harness.display_name(), spec.account_id),
            org_id: None,
        };
        let handle = AgentHandle {
            agent_id: agent_id.clone(),
            host_id: self.host_id.clone(),
            harness: spec.harness.clone(),
            account,
            session_id: spec
                .resume_session_id
                .clone()
                .unwrap_or_else(|| format!("sess-{}", uuid::Uuid::new_v4().simple())),
            cwd: resolved_cwd.clone(),
            worktree_branch: None,
            view_mode: ViewMode::Chat,
            permission_mode: spec.permission_mode,
            state: AgentState::Idle,
            model: resolved_model.clone(),
            effort: spec.effort.clone(),
        };
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.agents.insert(agent_id.clone(), handle.clone());
        }
        if self.live_drivers {
            if let Some(sink_arc) = self.self_weak.upgrade() {
                let (env_set, env_remove) = match self
                    .accounts
                    .env_for_account(&spec.harness, &spec.account_id)
                {
                    Ok((set, rem)) => (
                        set.into_iter().collect::<Vec<_>>(),
                        rem.into_iter().map(str::to_owned).collect::<Vec<_>>(),
                    ),
                    Err(_) => (Vec::new(), Vec::new()),
                };
                let mut launch_spec = spec.clone();
                launch_spec.cwd = resolved_cwd;
                launch_spec.model = Some(resolved_model);
                let ctx = SpawnContext {
                    agent_id: agent_id.clone(),
                    spec: launch_spec,
                    sink: sink_arc as Arc<dyn EventSink>,
                    command_override: None,
                    extra_args: Vec::new(),
                    env_set,
                    env_remove,
                };
                match spawn_driver(ctx) {
                    Ok(backend) => {
                        let backend_arc: Arc<dyn Backend> = Arc::from(backend);
                        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                        guard.backends.insert(agent_id.clone(), backend_arc);
                    }
                    Err(e) => {
                        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                        guard.agents.remove(&agent_id);
                        return RpcResponse::err(req.id, "spawn_failed", e.to_string());
                    }
                }
            }
        } else {
            self.push_event(&agent_id, "state", &json!({ "state": "idle" }));
        }
        RpcResponse::ok(req.id, json!({ "agent": handle }))
    }

    fn rpc_prompt(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let Some(agent_id) = req.params.get("agent_id").and_then(Value::as_str) else {
            return RpcResponse::err(req.id, "bad_params", "missing agent_id");
        };
        let payload: PromptPayload = match req.params.get("payload") {
            Some(v) => match serde_json::from_value(v.clone()) {
                Ok(p) => p,
                Err(e) => return RpcResponse::err(req.id, "bad_params", e.to_string()),
            },
            None => return RpcResponse::err(req.id, "bad_params", "missing payload"),
        };
        let optional_model = req
            .params
            .get("model")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_owned);
        let (backend_opt, next_turn, model_changed) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(handle) = guard.agents.get_mut(agent_id) else {
                return RpcResponse::err(
                    req.id,
                    "not_found",
                    format!("agent '{agent_id}' not found"),
                );
            };
            let target = AgentTarget {
                agent_id,
                harness: &handle.harness,
                worktree: None,
            };
            if let Err(e) =
                auth::authorize(&self.gate, &req.keycard, auth::POWER_STEER, &target, 0, now)
            {
                return RpcResponse::err(req.id, "forbidden", e.to_string());
            }
            let model_changed = optional_model
                .as_ref()
                .is_some_and(|m| m.as_str() != handle.model.as_str());
            if let Some(ref m) = optional_model {
                handle.model = m.clone();
            }
            let next_turn = match handle.state {
                AgentState::Working { turn } => turn + 1,
                _ => 1,
            };
            handle.state = AgentState::Working { turn: next_turn };
            let backend_opt = guard.backends.get(agent_id).cloned();
            (backend_opt, next_turn, model_changed)
        };

        if let Some(backend) = backend_opt {
            if model_changed {
                if let Some(ref m) = optional_model {
                    if let Err(e) = backend.set_model(m) {
                        return RpcResponse::err(req.id, "driver_error", e.to_string());
                    }
                }
            }
            self.push_event(
                agent_id,
                "user_message",
                &json!({
                    "message_id": payload.message_id,
                    "role": "user",
                    "text": redact_secrets(&payload.text),
                    "turn": next_turn,
                }),
            );
            match backend.send_prompt(&payload) {
                Ok(turn) => RpcResponse::ok(req.id, json!({ "turn": turn })),
                Err(e) => RpcResponse::err(req.id, "driver_error", e.to_string()),
            }
        } else {
            self.push_event(
                agent_id,
                "text_delta",
                &json!({
                    "message_id": payload.message_id,
                    "text": redact_secrets(&payload.text),
                    "turn": next_turn,
                }),
            );
            RpcResponse::ok(req.id, json!({ "turn": next_turn }))
        }
    }

    // r[impl memex.agents.honest-rpc]
    fn rpc_steer(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let Some(agent_id) = req.params.get("agent_id").and_then(Value::as_str) else {
            return RpcResponse::err(req.id, "bad_params", "missing agent_id");
        };
        let payload: PromptPayload = if let Some(v) = req.params.get("payload") {
            match serde_json::from_value(v.clone()) {
                Ok(p) => p,
                Err(e) => return RpcResponse::err(req.id, "bad_params", e.to_string()),
            }
        } else if let Some(text) = req.params.get("text").and_then(Value::as_str) {
            PromptPayload {
                message_id: req
                    .params
                    .get("message_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("steer-{}", uuid::Uuid::new_v4().simple())),
                text: text.to_owned(),
                paths: Vec::new(),
                context_pages: Vec::new(),
                attachments: Vec::new(),
                from_agent: None,
            }
        } else {
            return RpcResponse::err(req.id, "bad_params", "missing payload or text");
        };

        let backend_opt = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(handle) = guard.agents.get(agent_id) else {
                return RpcResponse::err(
                    req.id,
                    "not_found",
                    format!("agent '{agent_id}' not found"),
                );
            };
            let target = AgentTarget {
                agent_id,
                harness: &handle.harness,
                worktree: None,
            };
            if let Err(e) =
                auth::authorize(&self.gate, &req.keycard, auth::POWER_STEER, &target, 0, now)
            {
                return RpcResponse::err(req.id, "forbidden", e.to_string());
            }
            guard.backends.get(agent_id).cloned()
        };

        if let Some(backend) = backend_opt {
            match backend.steer(&payload) {
                Ok(outcome) => RpcResponse::ok(req.id, json!({ "outcome": outcome })),
                Err(e) => RpcResponse::err(req.id, "driver_error", e.to_string()),
            }
        } else {
            RpcResponse::ok(req.id, json!({ "outcome": SteerOutcome::PromptRequired }))
        }
    }

    fn rpc_cancel(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let Some(agent_id) = req.params.get("agent_id").and_then(Value::as_str) else {
            return RpcResponse::err(req.id, "bad_params", "missing agent_id");
        };
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(handle) = guard.agents.get_mut(agent_id) else {
            return RpcResponse::err(req.id, "not_found", format!("agent '{agent_id}' not found"));
        };
        let target = AgentTarget {
            agent_id,
            harness: &handle.harness,
            worktree: None,
        };
        if let Err(e) =
            auth::authorize(&self.gate, &req.keycard, auth::POWER_STEER, &target, 0, now)
        {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        handle.state = AgentState::Idle;
        let backend_opt = guard.backends.get(agent_id).cloned();
        drop(guard);
        if let Some(backend) = backend_opt {
            let _ = backend.cancel();
        } else {
            self.push_event(agent_id, "turn_end", &json!({ "cancelled": true }));
        }
        RpcResponse::ok(req.id, json!({ "cancelled": true }))
    }

    fn rpc_stop(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let Some(agent_id) = req.params.get("agent_id").and_then(Value::as_str) else {
            return RpcResponse::err(req.id, "bad_params", "missing agent_id");
        };
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(handle) = guard.agents.get_mut(agent_id) else {
            return RpcResponse::err(req.id, "not_found", format!("agent '{agent_id}' not found"));
        };
        let target = AgentTarget {
            agent_id,
            harness: &handle.harness,
            worktree: None,
        };
        if let Err(e) =
            auth::authorize(&self.gate, &req.keycard, auth::POWER_STEER, &target, 0, now)
        {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        handle.state = AgentState::Stopped;
        let backend_opt = guard.backends.remove(agent_id);
        drop(guard);
        if let Some(backend) = backend_opt {
            let _ = backend.stop();
        } else {
            self.push_event(agent_id, "state", &json!({ "state": "stopped" }));
        }
        RpcResponse::ok(req.id, json!({ "stopped": true }))
    }

    fn rpc_freeze_all(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let target = AgentTarget {
            agent_id: "*",
            harness: &HarnessKind::Claude,
            worktree: None,
        };
        if let Err(e) =
            auth::authorize(&self.gate, &req.keycard, auth::POWER_STEER, &target, 0, now)
        {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        let mut frozen = 0usize;
        let mut to_cancel: Vec<Arc<dyn Backend>> = Vec::new();
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let mut ids = Vec::new();
            for (id, handle) in guard.agents.iter_mut() {
                if matches!(
                    handle.state,
                    AgentState::Starting
                        | AgentState::Working { .. }
                        | AgentState::WaitingApproval { .. }
                        | AgentState::WaitingInput { .. }
                ) {
                    frozen += 1;
                    handle.state = AgentState::Sleeping { acu_paused: true };
                    ids.push(id.clone());
                }
            }
            for id in ids {
                if let Some(b) = guard.backends.get(&id).cloned() {
                    to_cancel.push(b);
                }
            }
        }
        for b in to_cancel {
            let _ = b.cancel();
        }
        self.push_event("*", "freeze_all", &json!({ "frozen": frozen }));
        RpcResponse::ok(req.id, json!({ "frozen": frozen }))
    }

    fn rpc_set_model(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let Some(agent_id) = req.params.get("agent_id").and_then(Value::as_str) else {
            return RpcResponse::err(req.id, "bad_params", "missing agent_id");
        };
        let Some(model) = req.params.get("model").and_then(Value::as_str) else {
            return RpcResponse::err(req.id, "bad_params", "missing model");
        };
        let backend_opt = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(handle) = guard.agents.get(agent_id) else {
                return RpcResponse::err(
                    req.id,
                    "not_found",
                    format!("agent '{agent_id}' not found"),
                );
            };
            let target = AgentTarget {
                agent_id,
                harness: &handle.harness,
                worktree: None,
            };
            if let Err(e) =
                auth::authorize(&self.gate, &req.keycard, auth::POWER_STEER, &target, 0, now)
            {
                return RpcResponse::err(req.id, "forbidden", e.to_string());
            }
            guard.backends.get(agent_id).cloned()
        };

        if let Some(backend) = backend_opt {
            if let Err(e) = backend.set_model(model) {
                let code = match e {
                    DriverError::Unsupported(_) => "unsupported",
                    _ => "driver_error",
                };
                return RpcResponse::err(req.id, code, e.to_string());
            }
        }
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(handle) = guard.agents.get_mut(agent_id) {
                handle.model = model.to_owned();
            }
        }
        self.push_event(agent_id, "state", &json!({ "model": model }));
        RpcResponse::ok(req.id, json!({ "model": model }))
    }

    fn rpc_answer_approval(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let Some(ask_id) = req.params.get("ask_id").and_then(Value::as_str) else {
            return RpcResponse::err(req.id, "bad_params", "missing ask_id");
        };
        let option_id = req.params.get("option_id").and_then(Value::as_str);
        let if_user_seq = req.params.get("if_user_seq").and_then(Value::as_u64);
        let (ask, backend_opt) = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(ask) = guard.approvals.get(ask_id).cloned() else {
                return RpcResponse::err(
                    req.id,
                    "not_found",
                    format!("approval '{ask_id}' not found"),
                );
            };
            let Some(harness) = guard.agents.get(&ask.agent_id).map(|h| h.harness.clone()) else {
                return RpcResponse::err(req.id, "not_found", "agent not found");
            };
            let target = AgentTarget {
                agent_id: &ask.agent_id,
                harness: &harness,
                worktree: None,
            };
            if let Err(e) = auth::authorize(
                &self.gate,
                &req.keycard,
                auth::POWER_APPROVE,
                &target,
                0,
                now,
            ) {
                return RpcResponse::err(req.id, "forbidden", e.to_string());
            }
            if let Some(want) = if_user_seq {
                if want != guard.user_seq {
                    return RpcResponse::err(
                        req.id,
                        "stale_user_seq",
                        format!("expected user_seq={}, got {want}", guard.user_seq),
                    );
                }
            }
            let backend_opt = guard.backends.get(&ask.agent_id).cloned();
            (ask, backend_opt)
        };

        // Forward approval decision to the live backend BEFORE removing from pending approvals.
        if let Some(backend) = backend_opt {
            if let Err(e) = backend.answer_approval(ask_id, option_id) {
                return RpcResponse::err(req.id, "driver_error", e.to_string());
            }
        }

        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(want) = if_user_seq {
                if want != guard.user_seq {
                    return RpcResponse::err(
                        req.id,
                        "stale_user_seq",
                        format!("expected user_seq={}, got {want}", guard.user_seq),
                    );
                }
            }
            if guard.approvals.remove(ask_id).is_none() {
                return RpcResponse::err(
                    req.id,
                    "not_found",
                    format!("approval '{ask_id}' already settled"),
                );
            }
            guard.user_seq += 1;
            if let Some(handle) = guard.agents.get_mut(&ask.agent_id) {
                handle.state = AgentState::Idle;
            }
        }
        self.push_event(
            &ask.agent_id,
            "approval",
            &json!({ "ask_id": ask_id, "option_id": option_id }),
        );
        RpcResponse::ok(req.id, json!({ "answered": true }))
    }

    fn rpc_set_permission_mode(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let Some(agent_id) = req.params.get("agent_id").and_then(Value::as_str) else {
            return RpcResponse::err(req.id, "bad_params", "missing agent_id");
        };
        let mode: PermissionMode = match req.params.get("mode") {
            Some(v) => match serde_json::from_value(v.clone()) {
                Ok(m) => m,
                Err(e) => return RpcResponse::err(req.id, "bad_params", e.to_string()),
            },
            None => return RpcResponse::err(req.id, "bad_params", "missing mode"),
        };
        let backend_opt = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(handle) = guard.agents.get(agent_id) else {
                return RpcResponse::err(
                    req.id,
                    "not_found",
                    format!("agent '{agent_id}' not found"),
                );
            };
            let target = AgentTarget {
                agent_id,
                harness: &handle.harness,
                worktree: None,
            };
            if let Err(e) =
                auth::authorize_permission_mode(&self.gate, &req.keycard, mode, &target, now)
            {
                return RpcResponse::err(req.id, "forbidden", e.to_string());
            }
            guard.backends.get(agent_id).cloned()
        };

        if let Some(backend) = backend_opt {
            if let Err(e) = backend.set_permission_mode(mode) {
                return RpcResponse::err(req.id, "driver_error", e.to_string());
            }
        }
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(handle) = guard.agents.get_mut(agent_id) {
                handle.permission_mode = mode;
            }
        }
        self.push_event(agent_id, "state", &json!({ "permission_mode": mode }));
        RpcResponse::ok(req.id, json!({ "ok": true, "mode": mode }))
    }

    // r[impl memex.agents.pty-toggle]
    fn rpc_toggle_view(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let Some(agent_id) = req.params.get("agent_id").and_then(Value::as_str) else {
            return RpcResponse::err(req.id, "bad_params", "missing agent_id");
        };
        let target_mode: ViewMode = match req.params.get("view_mode") {
            Some(v) => match serde_json::from_value(v.clone()) {
                Ok(m) => m,
                Err(e) => return RpcResponse::err(req.id, "bad_params", e.to_string()),
            },
            None => return RpcResponse::err(req.id, "bad_params", "missing view_mode"),
        };
        let draft = req.params.get("draft").and_then(Value::as_str);
        let cols = req
            .params
            .get("cols")
            .and_then(Value::as_u64)
            .unwrap_or(120) as u16;
        let rows = req.params.get("rows").and_then(Value::as_u64).unwrap_or(36) as u16;

        let (harness, cwd, already_attached) = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(handle) = guard.agents.get(agent_id) else {
                return RpcResponse::err(
                    req.id,
                    "not_found",
                    format!("agent '{agent_id}' not found"),
                );
            };
            let target = AgentTarget {
                agent_id,
                harness: &handle.harness,
                worktree: None,
            };
            if let Err(e) =
                auth::authorize(&self.gate, &req.keycard, auth::POWER_STEER, &target, 0, now)
            {
                return RpcResponse::err(req.id, "forbidden", e.to_string());
            }
            (
                handle.harness.clone(),
                handle.cwd.clone(),
                guard.pty_sessions.get(agent_id).is_some(),
            )
        };

        if target_mode == ViewMode::Terminal && !already_attached {
            let tty_port = req
                .params
                .get("tty_port")
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .or_else(|| {
                    std::env::var("MEMEX_TTY_PORT")
                        .ok()
                        .and_then(|s| s.parse::<u16>().ok())
                });
            let tty_token = req
                .params
                .get("tty_token")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| std::env::var("MEMEX_TTY_TOKEN").ok())
                .or_else(|| std::env::var("NINA_TTY_TOKEN").ok())
                .unwrap_or_default();
            let Some(port) = tty_port else {
                return RpcResponse::err(
                    req.id,
                    "tty_unavailable",
                    "literate-ttyd is not configured (set MEMEX_TTY_PORT or pass tty_port)",
                );
            };
            let client = TtyClient::new(port, tty_token);
            let spawned = match client.spawn(agent_id, harness.slug(), Some(&cwd), cols, rows) {
                Ok(v) => v,
                Err(e) => {
                    return RpcResponse::err(
                        req.id,
                        "tty_unavailable",
                        format!("literate-ttyd unavailable on 127.0.0.1:{port}: {e}"),
                    );
                }
            };
            let Some(tty_sid) = spawned
                .get("id")
                .or_else(|| spawned.get("session_id"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            else {
                return RpcResponse::err(
                    req.id,
                    "tty_unavailable",
                    "literate-ttyd spawn response omitted session id",
                );
            };
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .pty_sessions
                .attach(agent_id, tty_sid, harness.slug(), cols, rows);
        }

        let outcome = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let outcome = guard.pty_sessions.toggle_view(agent_id, target_mode, draft);
            if let Some(handle) = guard.agents.get_mut(agent_id) {
                handle.view_mode = target_mode;
            }
            outcome
        };
        self.push_event(
            agent_id,
            "state",
            &json!({ "view_mode": target_mode, "tty_session_id": outcome.tty_session_id }),
        );
        RpcResponse::ok(req.id, serde_json::to_value(outcome).unwrap_or(json!({})))
    }

    fn rpc_handoff(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let spec: HandoffSpec = match serde_json::from_value(req.params) {
            Ok(s) => s,
            Err(e) => return RpcResponse::err(req.id, "bad_params", e.to_string()),
        };
        {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if !guard.agents.contains_key(&spec.from_agent_id) {
                return RpcResponse::err(
                    req.id,
                    "not_found",
                    format!("agent '{}' not found", spec.from_agent_id),
                );
            }
        }
        let target = AgentTarget {
            agent_id: &spec.from_agent_id,
            harness: &spec.to_harness,
            worktree: None,
        };
        if let Err(e) =
            auth::authorize(&self.gate, &req.keycard, auth::POWER_SPAWN, &target, 0, now)
        {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        RpcResponse::err(
            req.id,
            "handoff_unavailable",
            format!(
                "cross-harness handoff to {} is unavailable on this daemon",
                spec.to_harness.display_name()
            ),
        )
    }

    fn rpc_tty_attach(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let Some(agent_id) = req.params.get("agent_id").and_then(Value::as_str) else {
            return RpcResponse::err(req.id, "bad_params", "missing agent_id");
        };
        let Some(tty_session_id) = req.params.get("tty_session_id").and_then(Value::as_str) else {
            return RpcResponse::err(req.id, "bad_params", "missing tty_session_id");
        };
        let command = req
            .params
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("");
        let cols = req.params.get("cols").and_then(Value::as_u64).unwrap_or(80) as u16;
        let rows = req.params.get("rows").and_then(Value::as_u64).unwrap_or(24) as u16;
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(harness) = guard.agents.get(agent_id).map(|h| h.harness.clone()) else {
            return RpcResponse::err(req.id, "not_found", format!("agent '{agent_id}' not found"));
        };
        let target = AgentTarget {
            agent_id,
            harness: &harness,
            worktree: None,
        };
        if let Err(e) =
            auth::authorize(&self.gate, &req.keycard, auth::POWER_STEER, &target, 0, now)
        {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        let att = guard
            .pty_sessions
            .attach(agent_id, tty_session_id, command, cols, rows);
        if let Some(handle) = guard.agents.get_mut(agent_id) {
            handle.view_mode = ViewMode::Terminal;
        }
        drop(guard);
        self.push_event(
            agent_id,
            "state",
            &json!({ "view_mode": "terminal", "tty_session_id": tty_session_id }),
        );
        RpcResponse::ok(req.id, serde_json::to_value(att).unwrap_or(json!({})))
    }

    fn rpc_tty_detach(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let Some(agent_id) = req.params.get("agent_id").and_then(Value::as_str) else {
            return RpcResponse::err(req.id, "bad_params", "missing agent_id");
        };
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(harness) = guard.agents.get(agent_id).map(|h| h.harness.clone()) else {
            return RpcResponse::err(req.id, "not_found", format!("agent '{agent_id}' not found"));
        };
        let target = AgentTarget {
            agent_id,
            harness: &harness,
            worktree: None,
        };
        if let Err(e) =
            auth::authorize(&self.gate, &req.keycard, auth::POWER_STEER, &target, 0, now)
        {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        let removed = guard.pty_sessions.detach(agent_id);
        let draft = guard.pty_sessions.draft(agent_id);
        if let Some(handle) = guard.agents.get_mut(agent_id) {
            handle.view_mode = ViewMode::Chat;
        }
        drop(guard);
        self.push_event(agent_id, "state", &json!({ "view_mode": "chat" }));
        RpcResponse::ok(
            req.id,
            json!({
                "detached": removed.is_some(),
                "restored_draft": draft,
            }),
        )
    }

    // r[impl agents.coordinator.reactive-loop]
    fn rpc_item_create(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let target = AgentTarget {
            agent_id: "*",
            harness: &HarnessKind::Claude,
            worktree: None,
        };
        if let Err(e) =
            auth::authorize(&self.gate, &req.keycard, auth::POWER_STEER, &target, 0, now)
        {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        let bot_name = req
            .params
            .get("bot_name")
            .and_then(Value::as_str)
            .unwrap_or("coordinator");
        let title = req
            .params
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("");
        let description = req
            .params
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("");
        let status: ItemStatus = req
            .params
            .get("status")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or(ItemStatus::NeedsYou);
        let pending_asks: Vec<AskQuestion> = req
            .params
            .get("pending_asks")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        match self.coordinator_create_item(bot_name, title, description, status, pending_asks) {
            Ok(item) => RpcResponse::ok(req.id, json!({ "item": item })),
            Err(err) => RpcResponse::err(req.id, "bad_params", err.to_string()),
        }
    }

    fn rpc_item_list(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let target = AgentTarget {
            agent_id: "*",
            harness: &HarnessKind::Claude,
            worktree: None,
        };
        if let Err(e) = auth::authorize(&self.gate, &req.keycard, auth::POWER_READ, &target, 0, now)
        {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        let needs_you_only = req
            .params
            .get("needs_you_only")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        RpcResponse::ok(
            req.id,
            json!({ "items": self.coordinator_list_items(needs_you_only) }),
        )
    }

    fn rpc_item_reply(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let target = AgentTarget {
            agent_id: "*",
            harness: &HarnessKind::Claude,
            worktree: None,
        };
        if let Err(e) = auth::authorize(
            &self.gate,
            &req.keycard,
            auth::POWER_APPROVE,
            &target,
            0,
            now,
        ) {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        let update: ItemUpdateRequest = match serde_json::from_value(req.params) {
            Ok(u) => u,
            Err(e) => return RpcResponse::err(req.id, "bad_params", e.to_string()),
        };
        match self.coordinator_reply_item(&update) {
            Ok((item, wakeup)) => {
                RpcResponse::ok(req.id, json!({ "item": item, "wakeup": wakeup }))
            }
            Err(CoordinatorError::VersionConflict { expected, actual }) => RpcResponse::err(
                req.id,
                "version_conflict",
                format!("expected {expected}, actual {actual}"),
            ),
            Err(CoordinatorError::ItemNotFound { id }) => {
                RpcResponse::err(req.id, "not_found", format!("item {id} not found"))
            }
            Err(err) => RpcResponse::err(req.id, "bad_params", err.to_string()),
        }
    }

    fn rpc_mail_send(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let target = AgentTarget {
            agent_id: "*",
            harness: &HarnessKind::Claude,
            worktree: None,
        };
        if let Err(e) =
            auth::authorize(&self.gate, &req.keycard, auth::POWER_STEER, &target, 0, now)
        {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        let kind = req
            .params
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("question");
        let from_agent = req
            .params
            .get("from_agent")
            .and_then(Value::as_str)
            .unwrap_or("worker");
        let to_agent = req
            .params
            .get("to_agent")
            .and_then(Value::as_str)
            .unwrap_or("coordinator");
        let item_id = req.params.get("item_id").and_then(Value::as_u64);
        let subject = req
            .params
            .get("subject")
            .and_then(Value::as_str)
            .unwrap_or("");
        let body = req.params.get("body").and_then(Value::as_str).unwrap_or("");
        let severity = req
            .params
            .get("severity")
            .and_then(Value::as_str)
            .unwrap_or("");
        match self
            .coordinator_record_mail(kind, from_agent, to_agent, item_id, subject, body, severity)
        {
            Ok(res) => RpcResponse::ok(req.id, serde_json::to_value(res).unwrap_or(json!({}))),
            Err(err) => RpcResponse::err(req.id, "bad_params", err.to_string()),
        }
    }

    fn rpc_worker_done(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let target = AgentTarget {
            agent_id: "*",
            harness: &HarnessKind::Claude,
            worktree: None,
        };
        if let Err(e) =
            auth::authorize(&self.gate, &req.keycard, auth::POWER_STEER, &target, 0, now)
        {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        let agent_id = req
            .params
            .get("agent_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        let item_id = req.params.get("item_id").and_then(Value::as_u64);
        let outcome = req
            .params
            .get("outcome")
            .and_then(Value::as_str)
            .unwrap_or("succeeded");
        let summary = req
            .params
            .get("summary")
            .and_then(Value::as_str)
            .unwrap_or("");
        match self.coordinator_record_worker_done(agent_id, item_id, outcome, summary) {
            Ok(res) => RpcResponse::ok(req.id, serde_json::to_value(res).unwrap_or(json!({}))),
            Err(err) => RpcResponse::err(req.id, "bad_params", err.to_string()),
        }
    }

    fn rpc_wakeups(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let target = AgentTarget {
            agent_id: "*",
            harness: &HarnessKind::Claude,
            worktree: None,
        };
        if let Err(e) = auth::authorize(&self.gate, &req.keycard, auth::POWER_READ, &target, 0, now)
        {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        let after_seq = req
            .params
            .get("after_seq")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        RpcResponse::ok(
            req.id,
            json!({ "wakeups": self.coordinator_wakeups_after(after_seq) }),
        )
    }

    fn rpc_cron_register(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let target = AgentTarget {
            agent_id: "*",
            harness: &HarnessKind::Claude,
            worktree: None,
        };
        if let Err(e) =
            auth::authorize(&self.gate, &req.keycard, auth::POWER_STEER, &target, 0, now)
        {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        let name = req.params.get("name").and_then(Value::as_str).unwrap_or("");
        let schedule = req
            .params
            .get("schedule")
            .and_then(Value::as_str)
            .unwrap_or("");
        let target_bot = req
            .params
            .get("target_bot")
            .and_then(Value::as_str)
            .unwrap_or("coordinator");
        let prompt = req
            .params
            .get("prompt")
            .and_then(Value::as_str)
            .unwrap_or("");
        match self.coordinator_register_cron(name, schedule, target_bot, prompt) {
            Ok(job) => RpcResponse::ok(req.id, json!({ "cron": job })),
            Err(err) => RpcResponse::err(req.id, "bad_params", err.to_string()),
        }
    }

    fn rpc_cron_list(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let target = AgentTarget {
            agent_id: "*",
            harness: &HarnessKind::Claude,
            worktree: None,
        };
        if let Err(e) = auth::authorize(&self.gate, &req.keycard, auth::POWER_READ, &target, 0, now)
        {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        RpcResponse::ok(req.id, json!({ "crons": self.coordinator_list_crons() }))
    }

    fn rpc_cron_tick(&self, req: RpcRequest, now: u64) -> RpcResponse {
        let target = AgentTarget {
            agent_id: "*",
            harness: &HarnessKind::Claude,
            worktree: None,
        };
        if let Err(e) =
            auth::authorize(&self.gate, &req.keycard, auth::POWER_STEER, &target, 0, now)
        {
            return RpcResponse::err(req.id, "forbidden", e.to_string());
        }
        let clock: CronClock = match serde_json::from_value(req.params) {
            Ok(c) => c,
            Err(e) => return RpcResponse::err(req.id, "bad_params", e.to_string()),
        };
        let fired = self.coordinator_tick_crons(clock);
        RpcResponse::ok(req.id, json!({ "fired": fired }))
    }
}

impl EventSink for DaemonState {
    fn emit(&self, agent_id: &str, kind: &str, payload: &Value) {
        let _ = self.push_event(agent_id, kind, payload);
    }

    fn state(&self, agent_id: &str, state: AgentState) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(handle) = guard.agents.get_mut(agent_id) {
                handle.state = state.clone();
            }
        }
        let _ = self.push_event(agent_id, "state", &json!({ "state": state }));
    }

    fn ask(&self, request: ApprovalRequest) {
        let agent_id = request.agent_id.clone();
        if let Ok(mut guard) = self.inner.lock() {
            guard
                .approvals
                .insert(request.ask_id.clone(), request.clone());
        }
        let _ = self.push_event(&agent_id, "approval", &json!({ "request": request }));
    }

    fn quota(&self, quota: AccountQuota) {
        let key = quota.account.id.clone();
        if let Ok(mut guard) = self.inner.lock() {
            guard.quotas.insert(key.clone(), quota.clone());
        }
        let _ = self.push_event(&key, "quota", &json!({ "quota": quota }));
    }

    fn raw_event(&self, event: AgentEvent) {
        if let Ok(mut guard) = self.inner.lock() {
            if guard.events.len() >= MAX_EVENT_RING {
                guard.events.pop_front();
            }
            guard.events.push_back(event.clone());
        }
        let _ = self.events_tx.send(event);
    }
}

fn redact_value(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(redact_secrets(s)),
        Value::Array(arr) => Value::Array(arr.iter().map(redact_value).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, val)| (k.clone(), redact_value(val)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Bind a private `0600` Unix domain socket listener.
pub fn bind_private_socket(path: &Path) -> io::Result<UnixListener> {
    if let Some(parent) = path.parent() {
        crate::accounts::ensure_private_dir(parent)?;
    }
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    let listener = UnixListener::bind(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(listener)
}

/// Serve line-delimited JSON RPC calls on `socket_path` until shutdown.
pub async fn serve_unix(state: Arc<DaemonState>, socket_path: PathBuf) -> io::Result<()> {
    let listener = bind_private_socket(&socket_path)?;
    loop {
        let (stream, _) = listener.accept().await?;
        let st = Arc::clone(&state);
        tokio::spawn(async move {
            let _ = handle_conn(st, stream).await;
        });
    }
}

async fn handle_conn(state: Arc<DaemonState>, stream: UnixStream) -> io::Result<()> {
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<RpcRequest>(&line) {
            Ok(req) => state.handle_rpc(req),
            Err(e) => RpcResponse::err("?", "parse_error", e.to_string()),
        };
        let encoded = serde_json::to_string(&resp).unwrap_or_else(|_| {
            "{\"id\":\"?\",\"ok\":false,\"code\":\"encode_error\",\"error\":\"failed to serialize\"}".into()
        });
        writer.write_all(encoded.as_bytes()).await?;
        writer.write_all(b"\n").await?;
        writer.flush().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{decode_cbor, AccountRef, ApprovalOption};

    struct RecordingBackend {
        harness: HarnessKind,
        fail_approval: bool,
        fail_perm: bool,
        steer_outcome: SteerOutcome,
        answered: Mutex<Vec<(String, Option<String>)>>,
        steered: Mutex<Vec<String>>,
        modes: Mutex<Vec<PermissionMode>>,
    }

    impl RecordingBackend {
        fn new(harness: HarnessKind) -> Arc<Self> {
            Arc::new(Self {
                harness,
                fail_approval: false,
                fail_perm: false,
                steer_outcome: SteerOutcome::Injected,
                answered: Mutex::new(Vec::new()),
                steered: Mutex::new(Vec::new()),
                modes: Mutex::new(Vec::new()),
            })
        }
    }

    impl Backend for RecordingBackend {
        fn harness(&self) -> HarnessKind {
            self.harness.clone()
        }
        fn session_id(&self) -> &str {
            "rec-sess"
        }
        fn state(&self) -> AgentState {
            AgentState::Working { turn: 1 }
        }
        fn send_prompt(&self, _payload: &PromptPayload) -> Result<u64, DriverError> {
            Ok(1)
        }
        fn steer(&self, payload: &PromptPayload) -> Result<SteerOutcome, DriverError> {
            self.steered
                .lock()
                .expect("lock")
                .push(payload.text.clone());
            Ok(self.steer_outcome)
        }
        fn cancel(&self) -> Result<(), DriverError> {
            Ok(())
        }
        fn answer_approval(
            &self,
            ask_id: &str,
            option_id: Option<&str>,
        ) -> Result<(), DriverError> {
            if self.fail_approval {
                return Err(DriverError::Process("child pipe broken".into()));
            }
            self.answered
                .lock()
                .expect("lock")
                .push((ask_id.to_owned(), option_id.map(str::to_owned)));
            Ok(())
        }
        fn set_permission_mode(&self, mode: PermissionMode) -> Result<(), DriverError> {
            if self.fail_perm {
                return Err(DriverError::Protocol("permission rejected".into()));
            }
            self.modes.lock().expect("lock").push(mode);
            Ok(())
        }
        fn read_quota(&self) -> Result<AccountQuota, DriverError> {
            Ok(AccountQuota {
                account: AccountRef {
                    id: "acct".into(),
                    harness: self.harness.clone(),
                    label: "acct".into(),
                    org_id: None,
                },
                plan: None,
                unit: "percent".into(),
                windows: Vec::new(),
                burn_per_min: None,
                read_at_ms: 0,
                unavailable_reason: None,
            })
        }
        fn stop(&self) -> Result<(), DriverError> {
            Ok(())
        }
    }

    fn seed_agent_with_backend(st: &DaemonState, agent_id: &str, backend: Arc<RecordingBackend>) {
        let mut guard = st.inner.lock().expect("lock");
        guard.agents.insert(
            agent_id.to_owned(),
            AgentHandle {
                agent_id: agent_id.to_owned(),
                host_id: st.host_id.clone(),
                harness: backend.harness(),
                account: AccountRef {
                    id: "acct".into(),
                    harness: backend.harness(),
                    label: "acct".into(),
                    org_id: None,
                },
                session_id: "sess-1".into(),
                cwd: ".".into(),
                worktree_branch: None,
                view_mode: ViewMode::Chat,
                permission_mode: PermissionMode::Ask,
                state: AgentState::Working { turn: 1 },
                model: "default".into(),
                effort: None,
            },
        );
        guard
            .backends
            .insert(agent_id.to_owned(), backend as Arc<dyn Backend>);
    }

    // r[verify memex.agents.honest-rpc]
    #[test]
    fn rpc_answer_approval_forwards_to_backend_and_preserves_on_error() {
        let dir = std::env::temp_dir().join(format!("memex-agents-appr-{}", uuid::Uuid::new_v4()));
        let store = AccountStore::open(dir.clone()).expect("store");
        let st = DaemonState::new("mac-test", GateConfig::dev_loopback("secret"), store);

        let failing = Arc::new(RecordingBackend {
            harness: HarnessKind::Claude,
            fail_approval: true,
            fail_perm: false,
            steer_outcome: SteerOutcome::Injected,
            answered: Mutex::new(Vec::new()),
            steered: Mutex::new(Vec::new()),
            modes: Mutex::new(Vec::new()),
        });
        seed_agent_with_backend(&st, "ag-fail", failing);
        st.ask(ApprovalRequest {
            ask_id: "ask-1".into(),
            agent_id: "ag-fail".into(),
            tool_name: "Bash".into(),
            summary: "run tests".into(),
            locations: Vec::new(),
            options: vec![ApprovalOption {
                id: "allow_once".into(),
                label: "Allow once".into(),
                kind: "allow_once".into(),
            }],
            if_user_seq: None,
            expires_at_ms: None,
        });

        let resp_err = st.handle_rpc(RpcRequest {
            id: "r-err".into(),
            protocol: AGENTS_PROTOCOL.into(),
            method: "answer_approval".into(),
            keycard: String::new(),
            params: json!({ "ask_id": "ask-1", "option_id": "allow_once" }),
            traceparent: None,
        });
        assert!(!resp_err.ok);
        assert_eq!(resp_err.code.as_deref(), Some("driver_error"));
        assert_eq!(st.approvals().len(), 1);

        let ok_backend = RecordingBackend::new(HarnessKind::Claude);
        {
            let mut guard = st.inner.lock().expect("lock");
            guard.backends.insert(
                "ag-fail".into(),
                Arc::clone(&ok_backend) as Arc<dyn Backend>,
            );
        }
        let resp_ok = st.handle_rpc(RpcRequest {
            id: "r-ok".into(),
            protocol: AGENTS_PROTOCOL.into(),
            method: "answer_approval".into(),
            keycard: String::new(),
            params: json!({ "ask_id": "ask-1", "option_id": "allow_once" }),
            traceparent: None,
        });
        assert!(resp_ok.ok);
        assert!(st.approvals().is_empty());
        assert_eq!(
            ok_backend.answered.lock().expect("lock").as_slice(),
            &[("ask-1".to_owned(), Some("allow_once".to_owned()))]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rpc_steer_permission_model_tty_and_handoff_are_honest() {
        let dir = std::env::temp_dir().join(format!("memex-agents-ctrl-{}", uuid::Uuid::new_v4()));
        let store = AccountStore::open(dir.clone()).expect("store");
        let st = DaemonState::new("mac-test", GateConfig::dev_loopback("secret"), store);
        let backend = RecordingBackend::new(HarnessKind::Claude);
        seed_agent_with_backend(&st, "ag-1", Arc::clone(&backend));

        let steer_resp = st.handle_rpc(RpcRequest {
            id: "s1".into(),
            protocol: AGENTS_PROTOCOL.into(),
            method: "steer".into(),
            keycard: String::new(),
            params: json!({ "agent_id": "ag-1", "text": "focus on parser" }),
            traceparent: None,
        });
        assert!(steer_resp.ok);
        assert_eq!(
            backend.steered.lock().expect("lock").as_slice(),
            &["focus on parser".to_owned()]
        );

        let perm_resp = st.handle_rpc(RpcRequest {
            id: "p1".into(),
            protocol: AGENTS_PROTOCOL.into(),
            method: "set_permission_mode".into(),
            keycard: String::new(),
            params: json!({ "agent_id": "ag-1", "mode": "auto" }),
            traceparent: None,
        });
        assert!(perm_resp.ok);
        assert_eq!(
            backend.modes.lock().expect("lock").as_slice(),
            &[PermissionMode::Auto]
        );

        // Claude backend uses default Backend::set_model -> Unsupported
        let model_resp = st.handle_rpc(RpcRequest {
            id: "m1".into(),
            protocol: AGENTS_PROTOCOL.into(),
            method: "set_model".into(),
            keycard: String::new(),
            params: json!({ "agent_id": "ag-1", "model": "opus-9" }),
            traceparent: None,
        });
        assert!(!model_resp.ok);
        assert_eq!(model_resp.code.as_deref(), Some("unsupported"));

        // toggle_view to terminal without literate-ttyd fails honestly with tty_unavailable
        let tty_resp = st.handle_rpc(RpcRequest {
            id: "t1".into(),
            protocol: AGENTS_PROTOCOL.into(),
            method: "toggle_view".into(),
            keycard: String::new(),
            params: json!({ "agent_id": "ag-1", "view_mode": "terminal" }),
            traceparent: None,
        });
        assert!(!tty_resp.ok);
        assert_eq!(tty_resp.code.as_deref(), Some("tty_unavailable"));

        // handoff returns explicit handoff_unavailable instead of fake success
        let handoff_resp = st.handle_rpc(RpcRequest {
            id: "h1".into(),
            protocol: AGENTS_PROTOCOL.into(),
            method: "handoff".into(),
            keycard: String::new(),
            params: json!({
                "from_agent_id": "ag-1",
                "to_harness": { "kind": "devin_local" },
                "to_account_id": "devin-1",
                "to_model": null,
                "include_transcript": true,
                "keep_worktree": true
            }),
            traceparent: None,
        });
        assert!(!handoff_resp.ok);
        assert_eq!(handoff_resp.code.as_deref(), Some("handoff_unavailable"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cbor_event_ring_and_after_seq_replay() {
        let dir = std::env::temp_dir().join(format!("memex-agents-ipc-{}", uuid::Uuid::new_v4()));
        let store = AccountStore::open(dir.clone()).expect("store");
        let st = DaemonState::new("mac-test", GateConfig::dev_loopback("secret"), store);
        let ev1 = st.push_event("ag-1", "text_delta", &json!({ "text": "hello cog_secret" }));
        let ev2 = st.push_event("ag-2", "state", &json!({ "state": "idle" }));
        assert_eq!(ev1.seq, 1);
        assert_eq!(ev2.seq, 2);

        let decoded: Value = decode_cbor(&ev1.payload_cbor).expect("cbor decode");
        assert_eq!(decoded["text"], "hello cog_[REDACTED]");
        assert_eq!(st.events_after(None, 1).len(), 1);
        assert_eq!(st.events_after(Some("ag-1"), 0).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // r[verify otel.agents-rpc]
    #[test]
    fn rpc_request_traceparent_is_optional_and_backward_compatible() {
        let legacy_json = json!({
            "id": "r1",
            "protocol": AGENTS_PROTOCOL,
            "method": "health",
        })
        .to_string();
        let legacy: RpcRequest = serde_json::from_str(&legacy_json).expect("legacy rpc");
        assert!(legacy.traceparent.is_none());

        let tp = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
        let traced_json = json!({
            "id": "r2",
            "protocol": AGENTS_PROTOCOL,
            "method": "health",
            "traceparent": tp,
        })
        .to_string();
        let traced: RpcRequest = serde_json::from_str(&traced_json).expect("traced rpc");
        assert_eq!(traced.traceparent.as_deref(), Some(tp));
    }
}
