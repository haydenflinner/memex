//! Codex driver (`codex app-server` line-delimited JSON-RPC).
//!
//! Adapted from `nodelike/sikemux` `codex/mod.rs` + `approvals.rs` + `usage.rs`.
//! Always passes `-c allow_login_shell=false` so Codex cannot bypass git guard
//! shims through login shells, and ingests push `account/rateLimits/updated`
//! quota notifications.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{json, Value};

use crate::driver::{Backend, DriverError, EventSink, SpawnContext};
use crate::drivers::prepare_driver_prompt;
use crate::guard::{git_guard_args, redact_secrets};
use crate::protocol::{
    now_ms, AccountQuota, AccountRef, AgentState, ApprovalOption, ApprovalRequest, HarnessKind,
    PermissionMode, PromptPayload, SteerOutcome, UsageWindow,
};

struct CodexShared {
    thread_id: String,
    state: AgentState,
    turn: u64,
    next_id: u64,
    permission_mode: PermissionMode,
    pending_asks: HashMap<String, Value>,
    last_quota: Option<AccountQuota>,
}

pub struct CodexDriver {
    agent_id: String,
    account_id: String,
    cwd: String,
    sink: Arc<dyn EventSink>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    child: Mutex<Option<Child>>,
    shared: Arc<Mutex<CodexShared>>,
}

impl CodexDriver {
    pub fn spawn(ctx: SpawnContext) -> Result<Self, DriverError> {
        let program = ctx
            .command_override
            .clone()
            .unwrap_or_else(|| "codex".to_owned());
        let mut cmd = Command::new(&program);
        cmd.arg("app-server")
            .args(git_guard_args())
            .args(&ctx.extra_args)
            .current_dir(&ctx.spec.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        for key in &ctx.env_remove {
            cmd.env_remove(key);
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
            .ok_or_else(|| DriverError::Process("codex stdin unavailable".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| DriverError::Process("codex stdout unavailable".into()))?;

        let thread_id = ctx
            .spec
            .resume_session_id
            .clone()
            .unwrap_or_else(|| format!("thread-{}", uuid::Uuid::new_v4().simple()));
        let shared = Arc::new(Mutex::new(CodexShared {
            thread_id: thread_id.clone(),
            state: AgentState::Idle,
            turn: 0,
            next_id: 1,
            permission_mode: ctx.spec.permission_mode,
            pending_asks: HashMap::new(),
            last_quota: None,
        }));

        let r_agent_id = ctx.agent_id.clone();
        let r_account_id = ctx.spec.account_id.clone();
        let r_sink = Arc::clone(&ctx.sink);
        let r_shared = Arc::clone(&shared);
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().flatten() {
                if line.trim().is_empty() {
                    continue;
                }
                let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                handle_codex_message(&r_agent_id, &r_account_id, &msg, &r_shared, &r_sink);
            }
            if let Ok(mut guard) = r_shared.lock() {
                if !matches!(guard.state, AgentState::Stopped) {
                    guard.state = AgentState::Idle;
                    r_sink.state(&r_agent_id, AgentState::Idle);
                }
            }
        });

        let driver = Self {
            agent_id: ctx.agent_id,
            account_id: ctx.spec.account_id,
            cwd: ctx.spec.cwd,
            sink: ctx.sink,
            stdin: Arc::new(Mutex::new(Some(stdin))),
            child: Mutex::new(Some(child)),
            shared,
        };
        driver.send_rpc(
            "initialize",
            json!({ "clientInfo": { "name": "memex-agentsd", "version": "0.1.0" } }),
        )?;
        Ok(driver)
    }

    fn write_json(&self, value: &Value) -> Result<(), DriverError> {
        let line = serde_json::to_string(value)
            .map_err(|e| DriverError::Protocol(format!("codex encode: {e}")))?;
        let mut guard = self
            .stdin
            .lock()
            .map_err(|_| DriverError::Process("stdin lock poisoned".into()))?;
        let Some(stdin) = guard.as_mut() else {
            return Err(DriverError::Process("codex stdin closed".into()));
        };
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()?;
        Ok(())
    }

    fn send_rpc(&self, method: &str, params: Value) -> Result<u64, DriverError> {
        let id = {
            let mut guard = self
                .shared
                .lock()
                .map_err(|_| DriverError::Process("state lock poisoned".into()))?;
            let id = guard.next_id;
            guard.next_id += 1;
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
}

/// Parse Codex push `account/rateLimits/updated` notifications into `AccountQuota`.
pub fn parse_rate_limits(account_id: &str, params: &Value) -> AccountQuota {
    let mut windows = Vec::new();
    let root = params.get("rateLimits").unwrap_or(params);
    for (key, label, mins) in [
        ("primary", "5h rate", 300_u64),
        ("secondary", "7d rate", 10_080_u64),
    ] {
        if let Some(w) = root.get(key) {
            let used = w
                .get("usedPercent")
                .or_else(|| w.get("used_percent"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let resets = w.get("resetsAtMs").and_then(Value::as_u64);
            windows.push(UsageWindow {
                scope: Some(key.to_owned()),
                label: label.to_owned(),
                used_percent: used,
                resets_at_ms: resets,
                window_minutes: Some(mins),
            });
        }
    }
    AccountQuota {
        account: AccountRef {
            id: account_id.to_owned(),
            harness: HarnessKind::Codex,
            label: format!("Codex · {account_id}"),
            org_id: None,
        },
        plan: root.get("plan").and_then(Value::as_str).map(str::to_owned),
        unit: "percent".into(),
        windows,
        burn_per_min: None,
        read_at_ms: now_ms(),
        unavailable_reason: None,
    }
}

fn handle_codex_message(
    agent_id: &str,
    account_id: &str,
    msg: &Value,
    shared: &Arc<Mutex<CodexShared>>,
    sink: &Arc<dyn EventSink>,
) {
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let rpc_id = msg.get("id").cloned();
    let params = msg.get("params").cloned().unwrap_or(Value::Null);

    match (method, rpc_id) {
        ("account/rateLimits/updated", None) => {
            let quota = parse_rate_limits(account_id, &params);
            if let Ok(mut guard) = shared.lock() {
                guard.last_quota = Some(quota.clone());
            }
            sink.quota(quota);
        }
        ("item/agentMessage/delta", None) | ("text_delta", None) => {
            let text = params
                .get("delta")
                .or_else(|| params.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("");
            sink.emit(
                agent_id,
                "text_delta",
                &json!({ "text": redact_secrets(text) }),
            );
        }
        ("turn/completed", None) => {
            if let Ok(mut guard) = shared.lock() {
                guard.state = AgentState::Idle;
            }
            sink.state(agent_id, AgentState::Idle);
            sink.emit(agent_id, "turn_end", &json!({ "ok": true }));
        }
        ("item/commandExecution/requestApproval", Some(id))
        | ("item/fileChange/requestApproval", Some(id)) => {
            let ask_id = format!("ask-{}", uuid::Uuid::new_v4().simple());
            let req = ApprovalRequest {
                ask_id: ask_id.clone(),
                agent_id: agent_id.to_owned(),
                tool_name: method.to_owned(),
                summary: redact_secrets(
                    params
                        .get("reason")
                        .and_then(Value::as_str)
                        .unwrap_or("Codex requests approval"),
                ),
                locations: Vec::new(),
                options: vec![
                    ApprovalOption {
                        id: "accept".into(),
                        label: "Allow once".into(),
                        kind: "allow_once".into(),
                    },
                    ApprovalOption {
                        id: "decline".into(),
                        label: "Reject".into(),
                        kind: "reject".into(),
                    },
                ],
                if_user_seq: None,
                expires_at_ms: None,
            };
            if let Ok(mut guard) = shared.lock() {
                guard.pending_asks.insert(ask_id.clone(), id);
                guard.state = AgentState::WaitingApproval { ask_id };
            }
            sink.ask(req);
        }
        _ => {}
    }
}

impl Backend for CodexDriver {
    fn harness(&self) -> HarnessKind {
        HarnessKind::Codex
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
        let (thread_id, turn) = {
            let mut guard = self
                .shared
                .lock()
                .map_err(|_| DriverError::Process("state lock poisoned".into()))?;
            guard.turn += 1;
            guard.state = AgentState::Working { turn: guard.turn };
            (guard.thread_id.clone(), guard.turn)
        };
        self.sink
            .state(&self.agent_id, AgentState::Working { turn });
        let input = build_codex_input(&self.cwd, payload);
        self.send_rpc(
            "turn/start",
            json!({
                "threadId": thread_id,
                "input": input,
            }),
        )?;
        Ok(turn)
    }

    fn steer(&self, _payload: &PromptPayload) -> Result<SteerOutcome, DriverError> {
        Ok(SteerOutcome::PromptRequired)
    }

    fn cancel(&self) -> Result<(), DriverError> {
        let thread_id = self
            .shared
            .lock()
            .map(|g| g.thread_id.clone())
            .unwrap_or_default();
        self.send_rpc("turn/interrupt", json!({ "threadId": thread_id }))?;
        if let Ok(mut guard) = self.shared.lock() {
            guard.state = AgentState::Idle;
        }
        self.sink.state(&self.agent_id, AgentState::Idle);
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
        let decision = match option_id {
            Some("accept") | Some("allow_once") => "accept",
            _ => "decline",
        };
        self.write_json(&json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "result": { "decision": decision },
        }))?;
        if let Ok(mut guard) = self.shared.lock() {
            guard.state = AgentState::Idle;
        }
        self.sink.state(&self.agent_id, AgentState::Idle);
        Ok(())
    }

    fn set_permission_mode(&self, mode: PermissionMode) -> Result<(), DriverError> {
        if let Ok(mut guard) = self.shared.lock() {
            guard.permission_mode = mode;
        }
        Ok(())
    }

    fn read_quota(&self) -> Result<AccountQuota, DriverError> {
        if let Ok(guard) = self.shared.lock() {
            if let Some(q) = guard.last_quota.clone() {
                return Ok(q);
            }
        }
        Ok(parse_rate_limits(&self.account_id, &json!({})))
    }

    fn stop(&self) -> Result<(), DriverError> {
        if let Ok(mut guard) = self.shared.lock() {
            guard.state = AgentState::Stopped;
        }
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

impl Drop for CodexDriver {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Build Codex `turn/start` `input` array forwarding local images, paths, and context pages.
pub fn build_codex_input(cwd: &str, payload: &PromptPayload) -> Vec<Value> {
    let (full_text, attachments, _resolved_paths) = prepare_driver_prompt(cwd, payload, &[]);
    let mut input = vec![json!({ "type": "text", "text": full_text })];
    for att in &attachments {
        if att.mime.starts_with("image/") {
            if let Some(ref p) = att.resolved_path {
                input.push(json!({
                    "type": "localImage",
                    "path": p.to_string_lossy(),
                }));
            }
        }
    }
    input
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::AttachmentRef;

    #[test]
    fn builds_codex_input_with_local_image_and_paths() {
        let dir = std::env::temp_dir().join(format!("memex-codex-att-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let img = dir.join("ui.webp");
        std::fs::write(&img, b"RIFF0000WEBP").expect("img");
        let payload = PromptPayload {
            message_id: "m1".into(),
            text: "Check layout".into(),
            paths: vec!["ui.webp".into()],
            context_pages: Vec::new(),
            attachments: vec![AttachmentRef {
                blob_hash: None,
                local_path: Some("ui.webp".into()),
                mime: "image/webp".into(),
                name: "ui.webp".into(),
                byte_len: 12,
            }],
            from_agent: None,
        };
        let input = build_codex_input(dir.to_str().expect("utf8"), &payload);
        assert_eq!(input.len(), 2);
        assert_eq!(input[1]["type"], "localImage");
        assert!(input[1]["path"]
            .as_str()
            .expect("path")
            .ends_with("ui.webp"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
