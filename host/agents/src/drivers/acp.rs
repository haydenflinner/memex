//! Generic ACP (Agent Client Protocol) JSON-RPC 2.0 stdio driver.
//!
//! Powers `HarnessKind::Acp { command }`, Antigravity (`agy acp`), and
//! Local Devin (`devin acp`). Handles `initialize`, `session/new`,
//! `session/prompt`, streaming `session/update` deltas,
//! `session/request_permission` allow/deny, `session/cancel`, clean EOF, and
//! outbound secret redaction.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{json, Value};

use crate::driver::{Backend, DriverError, EventSink, SpawnContext};
use crate::drivers::prepare_driver_prompt;
use crate::guard::redact_secrets;
use crate::protocol::{
    AccountQuota, AgentState, ApprovalOption, ApprovalRequest, HarnessKind, PermissionMode,
    PromptPayload, SteerOutcome,
};

struct AcpShared {
    session_id: String,
    state: AgentState,
    turn: u64,
    next_rpc_id: u64,
    permission_mode: PermissionMode,
    pending_asks: HashMap<String, Value>,
}

/// Reusable stdio JSON-RPC 2.0 ACP session backend.
pub struct AcpDriver {
    agent_id: String,
    harness: HarnessKind,
    account_id: String,
    cwd: String,
    sink: Arc<dyn EventSink>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    child: Mutex<Option<Child>>,
    shared: Arc<Mutex<AcpShared>>,
}

impl AcpDriver {
    pub fn spawn_with_command(ctx: SpawnContext, command: &str) -> Result<Self, DriverError> {
        Self::spawn_configured(ctx, command, &[], &[], &[])
    }

    pub fn spawn_configured(
        ctx: SpawnContext,
        default_command: &str,
        default_args: &[&str],
        extra_env_set: &[(&str, &str)],
        extra_env_remove: &[&str],
    ) -> Result<Self, DriverError> {
        let program = ctx
            .command_override
            .clone()
            .unwrap_or_else(|| default_command.to_owned());
        let mut cmd = Command::new(&program);
        cmd.args(default_args)
            .args(&ctx.extra_args)
            .current_dir(&ctx.spec.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        for key in extra_env_remove {
            cmd.env_remove(key);
        }
        for key in &ctx.env_remove {
            cmd.env_remove(key);
        }
        for (k, v) in extra_env_set {
            cmd.env(k, v);
        }
        for (k, v) in &ctx.env_set {
            cmd.env(k, v);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| DriverError::Process(format!("failed to spawn '{program}': {e}")))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| DriverError::Process("child stdin unavailable".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| DriverError::Process("child stdout unavailable".into()))?;

        let session_id = ctx
            .spec
            .resume_session_id
            .clone()
            .unwrap_or_else(|| format!("acp-{}", uuid::Uuid::new_v4().simple()));

        let shared = Arc::new(Mutex::new(AcpShared {
            session_id: session_id.clone(),
            state: AgentState::Starting,
            turn: 0,
            next_rpc_id: 1,
            permission_mode: ctx.spec.permission_mode,
            pending_asks: HashMap::new(),
        }));
        let stdin_arc = Arc::new(Mutex::new(Some(stdin)));

        // Start stdout JSON-RPC reader thread.
        let r_agent_id = ctx.agent_id.clone();
        let r_sink = Arc::clone(&ctx.sink);
        let r_shared = Arc::clone(&shared);
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(raw) = line else {
                    break;
                };
                if raw.trim().is_empty() {
                    continue;
                }
                let Ok(msg) = serde_json::from_str::<Value>(&raw) else {
                    r_sink.emit(
                        &r_agent_id,
                        "text_delta",
                        &json!({ "text": redact_secrets(&raw) }),
                    );
                    continue;
                };
                handle_acp_message(&r_agent_id, &msg, &r_shared, &r_sink);
            }
            if let Ok(mut guard) = r_shared.lock() {
                if !matches!(guard.state, AgentState::Stopped | AgentState::Failed { .. }) {
                    guard.state = AgentState::Idle;
                    r_sink.state(&r_agent_id, AgentState::Idle);
                }
            }
            r_sink.emit(&r_agent_id, "turn_end", &json!({ "eof": true }));
        });

        let driver = Self {
            agent_id: ctx.agent_id,
            harness: ctx.spec.harness,
            account_id: ctx.spec.account_id,
            cwd: ctx.spec.cwd.clone(),
            sink: ctx.sink,
            stdin: stdin_arc,
            child: Mutex::new(Some(child)),
            shared,
        };

        // Send ACP handshake: initialize + session/new.
        driver.send_request(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientInfo": { "name": "memex-agentsd", "version": "0.1.0" },
            }),
        )?;
        driver.send_request(
            "session/new",
            json!({
                "cwd": ctx.spec.cwd,
                "sessionId": session_id,
                "model": ctx.spec.model,
            }),
        )?;
        driver.set_state(AgentState::Idle);
        Ok(driver)
    }

    fn set_state(&self, state: AgentState) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.state = state.clone();
        }
        self.sink.state(&self.agent_id, state);
    }

    fn write_json(&self, value: &Value) -> Result<(), DriverError> {
        let line = serde_json::to_string(value)
            .map_err(|e| DriverError::Protocol(format!("encode json-rpc: {e}")))?;
        let mut guard = self
            .stdin
            .lock()
            .map_err(|_| DriverError::Process("stdin lock poisoned".into()))?;
        let Some(stdin) = guard.as_mut() else {
            return Err(DriverError::Process("agent stdin closed".into()));
        };
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()?;
        Ok(())
    }

    fn send_request(&self, method: &str, params: Value) -> Result<u64, DriverError> {
        let id = {
            let mut guard = self
                .shared
                .lock()
                .map_err(|_| DriverError::Process("state lock poisoned".into()))?;
            let id = guard.next_rpc_id;
            guard.next_rpc_id += 1;
            id
        };
        self.write_json(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))?;
        Ok(id)
    }

    fn send_notification(&self, method: &str, params: Value) -> Result<(), DriverError> {
        self.write_json(&json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        }))
    }
}

fn handle_acp_message(
    agent_id: &str,
    msg: &Value,
    shared: &Arc<Mutex<AcpShared>>,
    sink: &Arc<dyn EventSink>,
) {
    let method = msg.get("method").and_then(Value::as_str);
    let rpc_id = msg.get("id").cloned();
    let params = msg.get("params").cloned().unwrap_or(Value::Null);

    match (method, rpc_id) {
        (Some("session/update"), None) => {
            let update = params.get("update").unwrap_or(&params);
            let kind = update
                .get("sessionUpdate")
                .or_else(|| update.get("kind"))
                .and_then(Value::as_str)
                .unwrap_or("text_delta");
            let event_kind = match kind {
                "agent_message_chunk" | "text_delta" => "text_delta",
                "agent_thought_chunk" | "thought" => "thought",
                "tool_call" => "tool_call",
                "tool_call_update" | "tool_update" => "tool_update",
                "plan" => "plan",
                "turn_end" => "turn_end",
                _ => "text_delta",
            };
            let text = update
                .pointer("/content/text")
                .or_else(|| update.get("text"))
                .and_then(Value::as_str)
                .map(redact_secrets);
            let payload = match text {
                Some(t) => json!({ "text": t, "raw_kind": kind }),
                None => redact_json_value(update),
            };
            sink.emit(agent_id, event_kind, &payload);
            if event_kind == "turn_end" {
                if let Ok(mut guard) = shared.lock() {
                    guard.state = AgentState::Idle;
                }
                sink.state(agent_id, AgentState::Idle);
            }
        }
        (Some("session/request_permission"), Some(id)) => {
            let ask_id = format!("ask-{}", uuid::Uuid::new_v4().simple());
            let tool_name = params
                .pointer("/toolCall/title")
                .or_else(|| params.pointer("/toolCall/name"))
                .and_then(Value::as_str)
                .unwrap_or("tool")
                .to_owned();
            let summary = redact_secrets(
                params
                    .pointer("/toolCall/summary")
                    .or_else(|| params.get("summary"))
                    .and_then(Value::as_str)
                    .unwrap_or(&tool_name),
            );
            let options = params
                .get("options")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|o| {
                            Some(ApprovalOption {
                                id: o.get("optionId")?.as_str()?.to_owned(),
                                label: o
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .unwrap_or("Option")
                                    .to_owned(),
                                kind: o
                                    .get("kind")
                                    .and_then(Value::as_str)
                                    .unwrap_or("choice")
                                    .to_owned(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_else(default_approval_options);
            let req = ApprovalRequest {
                ask_id: ask_id.clone(),
                agent_id: agent_id.to_owned(),
                tool_name,
                summary,
                locations: Vec::new(),
                options,
                if_user_seq: None,
                expires_at_ms: None,
            };
            if let Ok(mut guard) = shared.lock() {
                guard.pending_asks.insert(ask_id.clone(), id);
                guard.state = AgentState::WaitingApproval { ask_id };
            }
            sink.ask(req);
        }
        (None, Some(_)) => {
            if let Some(sid) = msg.pointer("/result/sessionId").and_then(Value::as_str) {
                if let Ok(mut guard) = shared.lock() {
                    guard.session_id = sid.to_owned();
                }
            }
        }
        _ => {}
    }
}

fn default_approval_options() -> Vec<ApprovalOption> {
    vec![
        ApprovalOption {
            id: "allow_once".into(),
            label: "Allow once".into(),
            kind: "allow_once".into(),
        },
        ApprovalOption {
            id: "reject".into(),
            label: "Reject".into(),
            kind: "reject".into(),
        },
    ]
}

fn redact_json_value(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(redact_secrets(s)),
        Value::Array(arr) => Value::Array(arr.iter().map(redact_json_value).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, val)| (k.clone(), redact_json_value(val)))
                .collect(),
        ),
        other => other.clone(),
    }
}

impl Backend for AcpDriver {
    fn harness(&self) -> HarnessKind {
        self.harness.clone()
    }

    fn session_id(&self) -> &str {
        &self.agent_id
    }

    fn state(&self) -> AgentState {
        self.shared
            .lock()
            .map(|g| g.state.clone())
            .unwrap_or(AgentState::Stopped)
    }

    fn send_prompt(&self, payload: &PromptPayload) -> Result<u64, DriverError> {
        let (session_id, turn) = {
            let mut guard = self
                .shared
                .lock()
                .map_err(|_| DriverError::Process("state lock poisoned".into()))?;
            guard.turn += 1;
            guard.state = AgentState::Working { turn: guard.turn };
            (guard.session_id.clone(), guard.turn)
        };
        self.sink
            .state(&self.agent_id, AgentState::Working { turn });
        let blocks = build_acp_prompt_blocks(&self.cwd, payload);
        self.send_request(
            "session/prompt",
            json!({
                "sessionId": session_id,
                "prompt": blocks,
            }),
        )?;
        Ok(turn)
    }

    fn steer(&self, payload: &PromptPayload) -> Result<SteerOutcome, DriverError> {
        let working = self
            .shared
            .lock()
            .is_ok_and(|g| matches!(g.state, AgentState::Working { .. }));
        if !working {
            return Ok(SteerOutcome::PromptRequired);
        }
        let session_id = self
            .shared
            .lock()
            .map(|g| g.session_id.clone())
            .unwrap_or_default();
        self.send_notification(
            "session/steer",
            json!({
                "sessionId": session_id,
                "text": redact_secrets(&payload.text),
            }),
        )?;
        Ok(SteerOutcome::Injected)
    }

    fn cancel(&self) -> Result<(), DriverError> {
        let session_id = self
            .shared
            .lock()
            .map(|g| g.session_id.clone())
            .unwrap_or_default();
        self.send_notification("session/cancel", json!({ "sessionId": session_id }))?;
        self.set_state(AgentState::Idle);
        Ok(())
    }

    fn answer_approval(&self, ask_id: &str, option_id: Option<&str>) -> Result<(), DriverError> {
        let rpc_id = self
            .shared
            .lock()
            .map_err(|_| DriverError::Process("state lock poisoned".into()))?
            .pending_asks
            .remove(ask_id)
            .ok_or_else(|| DriverError::Protocol(format!("unknown approval '{ask_id}'")))?;
        let outcome = match option_id {
            Some(opt) => json!({ "outcome": "selected", "optionId": opt }),
            None => json!({ "outcome": "cancelled" }),
        };
        self.write_json(&json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "result": { "outcome": outcome },
        }))?;
        self.set_state(AgentState::Idle);
        Ok(())
    }

    fn set_permission_mode(&self, mode: PermissionMode) -> Result<(), DriverError> {
        if let Ok(mut guard) = self.shared.lock() {
            guard.permission_mode = mode;
        }
        Ok(())
    }

    fn read_quota(&self) -> Result<AccountQuota, DriverError> {
        Ok(AccountQuota {
            account: crate::protocol::AccountRef {
                id: self.account_id.clone(),
                harness: self.harness.clone(),
                label: format!("{} · {}", self.harness.display_name(), self.account_id),
                org_id: None,
            },
            plan: None,
            unit: "percent".into(),
            windows: Vec::new(),
            burn_per_min: None,
            read_at_ms: crate::protocol::now_ms(),
            unavailable_reason: Some(
                "Generic ACP driver does not advertise quota telemetry".into(),
            ),
        })
    }

    fn stop(&self) -> Result<(), DriverError> {
        self.set_state(AgentState::Stopped);
        if let Ok(mut guard) = self.stdin.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        Ok(())
    }
}

impl Drop for AcpDriver {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Build ACP `session/prompt` content blocks forwarding images, resource links, and context pages.
pub fn build_acp_prompt_blocks(cwd: &str, payload: &PromptPayload) -> Vec<Value> {
    let (full_text, attachments, resolved_paths) = prepare_driver_prompt(cwd, payload, &[]);
    let mut blocks = vec![json!({ "type": "text", "text": full_text })];
    for p in &resolved_paths {
        let name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("file")
            .to_owned();
        blocks.push(json!({
            "type": "resource_link",
            "uri": format!("file://{}", p.display()),
            "name": name,
        }));
    }
    for att in &attachments {
        if att.mime.starts_with("image/") {
            if let Some(ref bytes) = att.bytes {
                blocks.push(json!({
                    "type": "image",
                    "mimeType": att.mime,
                    "data": data_encoding::BASE64.encode(bytes),
                }));
                continue;
            }
        }
        let uri = if let Some(ref p) = att.resolved_path {
            format!("file://{}", p.display())
        } else if let Some(ref h) = att.blob_hash {
            format!("blob:{h}")
        } else {
            continue;
        };
        blocks.push(json!({
            "type": "resource_link",
            "uri": uri,
            "name": att.name,
            "mimeType": att.mime,
        }));
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::AttachmentRef;

    #[test]
    fn builds_acp_prompt_blocks_with_image_and_blob_link() {
        let dir = std::env::temp_dir().join(format!("memex-acp-att-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let img = dir.join("snap.png");
        std::fs::write(&img, b"png").expect("img");
        let payload = PromptPayload {
            message_id: "m1".into(),
            text: "Analyze".into(),
            paths: Vec::new(),
            context_pages: Vec::new(),
            attachments: vec![
                AttachmentRef {
                    blob_hash: None,
                    local_path: Some("snap.png".into()),
                    mime: "image/png".into(),
                    name: "snap.png".into(),
                    byte_len: 3,
                },
                AttachmentRef {
                    blob_hash: Some("blob:abcdef0123456789abcdef0123456789".into()),
                    local_path: None,
                    mime: "application/pdf".into(),
                    name: "spec.pdf".into(),
                    byte_len: 42,
                },
            ],
            from_agent: None,
        };
        let blocks = build_acp_prompt_blocks(dir.to_str().expect("utf8"), &payload);
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[1]["type"], "image");
        assert_eq!(blocks[2]["type"], "resource_link");
        assert_eq!(blocks[2]["uri"], "blob:abcdef0123456789abcdef0123456789");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
