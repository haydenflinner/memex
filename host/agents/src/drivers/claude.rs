//! Claude Code driver (`stream-json` control protocol).
//!
//! Adapted from `nodelike/sikemux` `claude/mod.rs` + `permission.rs` + `usage.rs`.
//! Preserves the `CLAUDE_AI_ARTIFACT_TOOLS` guard so Claude Code does not inject
//! ~13K tokens of unwanted artifact tools on non-SDK invocations.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{json, Value};

use crate::driver::{Backend, DriverError, EventSink, SpawnContext};
use crate::drivers::{prepare_driver_prompt, MAX_INLINE_TEXT_ATTACHMENT_BYTES};
use crate::guard::redact_secrets;
use crate::protocol::{
    now_ms, AccountQuota, AccountRef, AgentState, ApprovalOption, ApprovalRequest, HarnessKind,
    PermissionMode, PromptPayload, SteerOutcome, UsageWindow,
};

/// Prevents Claude Code from injecting ~13K tokens of claude.ai Artifact tools.
pub const CLAUDE_AI_ARTIFACT_TOOLS: &str = "Artifact,ArtifactComments,ArtifactData,ArtifactCheck";

struct ClaudeShared {
    state: AgentState,
    turn: u64,
    permission_mode: PermissionMode,
    pending_asks: HashMap<String, String>,
    last_quota: Option<AccountQuota>,
}

pub struct ClaudeDriver {
    agent_id: String,
    session_id: String,
    account_id: String,
    cwd: String,
    sink: Arc<dyn EventSink>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    child: Mutex<Option<Child>>,
    shared: Arc<Mutex<ClaudeShared>>,
}

impl ClaudeDriver {
    pub fn spawn(ctx: SpawnContext) -> Result<Self, DriverError> {
        let program = ctx
            .command_override
            .clone()
            .unwrap_or_else(|| "claude".to_owned());
        let mut cmd = Command::new(&program);
        cmd.args([
            "--output-format",
            "stream-json",
            "--input-format",
            "stream-json",
            "--disallowedTools",
            CLAUDE_AI_ARTIFACT_TOOLS,
        ])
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
            .ok_or_else(|| DriverError::Process("claude stdin unavailable".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| DriverError::Process("claude stdout unavailable".into()))?;

        let session_id = ctx
            .spec
            .resume_session_id
            .clone()
            .unwrap_or_else(|| format!("claude-{}", uuid::Uuid::new_v4().simple()));
        let shared = Arc::new(Mutex::new(ClaudeShared {
            state: AgentState::Idle,
            turn: 0,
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
                handle_claude_line(&r_agent_id, &r_account_id, &msg, &r_shared, &r_sink);
            }
            if let Ok(mut guard) = r_shared.lock() {
                if !matches!(guard.state, AgentState::Stopped) {
                    guard.state = AgentState::Idle;
                    r_sink.state(&r_agent_id, AgentState::Idle);
                }
            }
        });

        Ok(Self {
            agent_id: ctx.agent_id,
            session_id,
            account_id: ctx.spec.account_id,
            cwd: ctx.spec.cwd,
            sink: ctx.sink,
            stdin: Arc::new(Mutex::new(Some(stdin))),
            child: Mutex::new(Some(child)),
            shared,
        })
    }

    fn write_json(&self, value: &Value) -> Result<(), DriverError> {
        let line = serde_json::to_string(value)
            .map_err(|e| DriverError::Protocol(format!("claude encode: {e}")))?;
        let mut guard = self
            .stdin
            .lock()
            .map_err(|_| DriverError::Process("stdin lock poisoned".into()))?;
        let Some(stdin) = guard.as_mut() else {
            return Err(DriverError::Process("claude stdin closed".into()));
        };
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()?;
        Ok(())
    }
}

/// Parse Claude `unifiedWindows` JSON into standardized `UsageWindow` entries.
pub fn parse_unified_windows(account_id: &str, payload: &Value) -> AccountQuota {
    let mut windows = Vec::new();
    let specs = [
        ("five_hour", "5h rolling", 300_u64),
        ("seven_day", "7d rolling", 10_080_u64),
        ("seven_day_opus", "7d Opus", 10_080_u64),
        ("seven_day_sonnet", "7d Sonnet", 10_080_u64),
    ];
    let root = payload.get("unifiedWindows").unwrap_or(payload);
    for (key, label, mins) in specs {
        if let Some(win) = root.get(key) {
            let used = win
                .get("utilization")
                .or_else(|| win.get("used_percent"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let resets = win.get("resets_at_ms").and_then(Value::as_u64);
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
            harness: HarnessKind::Claude,
            label: format!("Claude Code · {account_id}"),
            org_id: None,
        },
        plan: payload
            .get("plan")
            .and_then(Value::as_str)
            .map(str::to_owned),
        unit: "percent".into(),
        windows,
        burn_per_min: None,
        read_at_ms: now_ms(),
        unavailable_reason: None,
    }
}

fn handle_claude_line(
    agent_id: &str,
    account_id: &str,
    msg: &Value,
    shared: &Arc<Mutex<ClaudeShared>>,
    sink: &Arc<dyn EventSink>,
) {
    let msg_type = msg.get("type").and_then(Value::as_str).unwrap_or("");
    match msg_type {
        "assistant" => {
            if let Some(text) = msg
                .pointer("/message/content/0/text")
                .or_else(|| msg.get("text"))
                .and_then(Value::as_str)
            {
                sink.emit(
                    agent_id,
                    "text_delta",
                    &json!({ "text": redact_secrets(text) }),
                );
            }
        }
        "control_request" => {
            let subtype = msg
                .pointer("/request/subtype")
                .and_then(Value::as_str)
                .unwrap_or("");
            if subtype == "can_use_tool" {
                let req_id = msg
                    .get("request_id")
                    .and_then(Value::as_str)
                    .unwrap_or("req")
                    .to_owned();
                let tool_name = msg
                    .pointer("/request/tool_name")
                    .and_then(Value::as_str)
                    .unwrap_or("tool")
                    .to_owned();
                let ask_id = format!("ask-{req_id}");
                let req = ApprovalRequest {
                    ask_id: ask_id.clone(),
                    agent_id: agent_id.to_owned(),
                    tool_name: tool_name.clone(),
                    summary: redact_secrets(&format!("Claude requests permission for {tool_name}")),
                    locations: Vec::new(),
                    options: vec![
                        ApprovalOption {
                            id: "allow_once".into(),
                            label: "Allow once".into(),
                            kind: "allow_once".into(),
                        },
                        ApprovalOption {
                            id: "allow_always".into(),
                            label: "Allow rule".into(),
                            kind: "allow_always".into(),
                        },
                        ApprovalOption {
                            id: "reject".into(),
                            label: "Reject".into(),
                            kind: "reject".into(),
                        },
                    ],
                    if_user_seq: None,
                    expires_at_ms: None,
                };
                if let Ok(mut guard) = shared.lock() {
                    guard.pending_asks.insert(ask_id.clone(), req_id);
                    guard.state = AgentState::WaitingApproval { ask_id };
                }
                sink.ask(req);
            }
        }
        "rate_limit_event" | "usage" => {
            let quota = parse_unified_windows(account_id, msg);
            if let Ok(mut guard) = shared.lock() {
                guard.last_quota = Some(quota.clone());
            }
            sink.quota(quota);
        }
        "result" => {
            if let Ok(mut guard) = shared.lock() {
                guard.state = AgentState::Idle;
            }
            sink.state(agent_id, AgentState::Idle);
            sink.emit(agent_id, "turn_end", &json!({ "ok": true }));
        }
        _ => {}
    }
}

impl Backend for ClaudeDriver {
    fn harness(&self) -> HarnessKind {
        HarnessKind::Claude
    }

    fn session_id(&self) -> &str {
        &self.session_id
    }

    fn state(&self) -> AgentState {
        self.shared
            .lock()
            .map(|g| g.state.clone())
            .unwrap_or(AgentState::Stopped)
    }

    fn send_prompt(&self, payload: &PromptPayload) -> Result<u64, DriverError> {
        let turn = {
            let mut guard = self
                .shared
                .lock()
                .map_err(|_| DriverError::Process("state lock poisoned".into()))?;
            guard.turn += 1;
            guard.state = AgentState::Working { turn: guard.turn };
            guard.turn
        };
        self.sink
            .state(&self.agent_id, AgentState::Working { turn });
        let content = build_claude_content(&self.cwd, payload);
        self.write_json(&json!({
            "type": "user",
            "message": {
                "role": "user",
                "content": content,
            },
        }))?;
        Ok(turn)
    }

    fn steer(&self, _payload: &PromptPayload) -> Result<SteerOutcome, DriverError> {
        Ok(SteerOutcome::PromptRequired)
    }

    fn cancel(&self) -> Result<(), DriverError> {
        self.write_json(&json!({
            "type": "control_request",
            "request_id": format!("cancel-{}", uuid::Uuid::new_v4().simple()),
            "request": { "subtype": "interrupt" },
        }))?;
        if let Ok(mut guard) = self.shared.lock() {
            guard.state = AgentState::Idle;
        }
        self.sink.state(&self.agent_id, AgentState::Idle);
        Ok(())
    }

    fn answer_approval(&self, ask_id: &str, option_id: Option<&str>) -> Result<(), DriverError> {
        let req_id = self
            .shared
            .lock()
            .map_err(|_| DriverError::Process("state lock poisoned".into()))?
            .pending_asks
            .remove(ask_id)
            .ok_or_else(|| DriverError::Protocol(format!("unknown approval '{ask_id}'")))?;
        let behavior = match option_id {
            Some("allow_once") | Some("allow_always") => "allow",
            _ => "deny",
        };
        self.write_json(&json!({
            "type": "control_response",
            "response": {
                "subtype": "success",
                "request_id": req_id,
                "response": { "behavior": behavior, "optionId": option_id },
            },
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
        Ok(parse_unified_windows(&self.account_id, &json!({})))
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

impl Drop for ClaudeDriver {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Build Claude `stream-json` `message.content` preserving attachments, paths, and context pages.
pub fn build_claude_content(cwd: &str, payload: &PromptPayload) -> Value {
    let (full_text, attachments, resolved_paths) = prepare_driver_prompt(cwd, payload, &[]);
    if attachments.is_empty() && resolved_paths.is_empty() && payload.context_pages.is_empty() {
        return Value::String(full_text);
    }
    let mut blocks = vec![json!({ "type": "text", "text": full_text })];
    for att in &attachments {
        if let Some(ref bytes) = att.bytes {
            if att.mime.starts_with("image/") {
                blocks.push(json!({
                    "type": "image",
                    "source": {
                        "type": "base64",
                        "media_type": att.mime,
                        "data": data_encoding::BASE64.encode(bytes),
                    },
                }));
            } else if (att.mime.starts_with("text/") || att.mime == "application/json")
                && bytes.len() <= MAX_INLINE_TEXT_ATTACHMENT_BYTES
            {
                let snippet = redact_secrets(&String::from_utf8_lossy(bytes));
                blocks.push(json!({
                    "type": "text",
                    "text": format!("[file: {}]\n{}", att.name, snippet),
                }));
            }
        }
    }
    Value::Array(blocks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::AttachmentRef;

    #[test]
    fn builds_multimodal_content_blocks_for_claude() {
        let dir = std::env::temp_dir().join(format!("memex-claude-att-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let img = dir.join("diagram.png");
        std::fs::write(&img, b"\x89PNG\r\n\x1a\n").expect("img");
        let payload = PromptPayload {
            message_id: "m1".into(),
            text: "Review this screenshot".into(),
            paths: vec!["diagram.png".into()],
            context_pages: vec!["agents/fleet".into()],
            attachments: vec![AttachmentRef {
                blob_hash: None,
                local_path: Some("diagram.png".into()),
                mime: "image/png".into(),
                name: "diagram.png".into(),
                byte_len: 8,
            }],
            from_agent: None,
        };
        let content = build_claude_content(dir.to_str().expect("utf8"), &payload);
        let arr = content.as_array().expect("content array");
        assert_eq!(arr.len(), 2);
        assert!(arr[0]["text"]
            .as_str()
            .expect("text")
            .contains("[context-page: agents/fleet]"));
        assert_eq!(arr[1]["type"], "image");
        assert_eq!(arr[1]["source"]["media_type"], "image/png");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
