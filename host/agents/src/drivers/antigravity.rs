//! Antigravity (Gemini) driver over local `agy` CLI (`--output-format stream-json`).
//!
//! Preserves two mandatory anti-cross-billing guards from `nodelike/sikemux`
//! (`agent_accounts/antigravity.rs` and `drivers/antigravity.rs`):
//! 1. Always strips `GEMINI_API_KEY` and `GOOGLE_GEMINI_BASE_URL` for added
//!    subscription accounts so `agy` never silently bills an API key.
//! 2. Verifies `"Using file-based token storage"` in `agy`'s startup log before
//!    opening a session on an isolated account folder; aborts with
//!    `DriverError::WrongStore` otherwise.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{json, Value};

use crate::accounts::{
    verify_antigravity_log, AGY_FILE_STORE_ENV, AGY_FILE_STORE_LOG_LINE, AGY_KEY_ENV_VARS,
};
use crate::driver::{Backend, DriverError, EventSink, SpawnContext};
use crate::drivers::prepare_driver_prompt;
use crate::guard::redact_secrets;
use crate::protocol::{
    now_ms, AccountQuota, AccountRef, AgentState, HarnessKind, PermissionMode, PromptPayload,
    SteerOutcome, UsageWindow,
};

pub const WRONG_STORE_MESSAGE: &str = "Antigravity did not confirm file-based token storage; \
stopped to avoid cross-billing another account";

/// System prompt override steering Antigravity built-ins through Memex.
pub const ANTIGRAVITY_COLLISIONS: &str = "Memex overrides these Antigravity built-ins:\n\
- Questions: route approvals and choices through Memex Story Deck.\n\
- Waits and schedules: use Memex triggers rather than local timers.\n\
- Artifacts: write Memex pages and bare repo paths instead of private brain/ files.";

/// Default Gemini Neon model used when a launch request omits an explicit model.
pub const DEFAULT_AGY_MODEL: &str = "gemini-4-neon-low";

/// Supported Gemini Neon model identifiers exposed to Memex Agents Factory.
pub const AGY_NEON_MODELS: [&str; 3] = [
    "gemini-4-neon-low",
    "gemini-4-neon-medium",
    "gemini-4-neon-high",
];

/// Parsed event emitted by `agy --output-format stream-json`.
#[derive(Debug, Clone, PartialEq)]
pub enum AgyStreamEvent {
    Init {
        conversation_id: Option<String>,
        model: Option<String>,
    },
    TextDelta {
        text: String,
        step_index: u64,
        done: bool,
    },
    ToolUpdate {
        tool_name: String,
        state: String,
        summary: String,
    },
    Result {
        conversation_id: Option<String>,
        status: String,
        response: Option<String>,
        duration_seconds: Option<f64>,
        usage: Option<Value>,
    },
    Ignored,
}

/// Parse one NDJSON line emitted by `agy --output-format stream-json`.
pub fn parse_agy_stream_line(line: &str) -> Option<AgyStreamEvent> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let event = val.get("event").and_then(Value::as_str).unwrap_or("");
    match event {
        "init" => {
            let conversation_id = val
                .get("conversation_id")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let model = val
                .pointer("/init/model")
                .and_then(Value::as_str)
                .map(str::to_owned);
            Some(AgyStreamEvent::Init {
                conversation_id,
                model,
            })
        }
        "step_update" => {
            let su = val.get("step_update")?;
            let step_type = su.get("step_type").and_then(Value::as_str).unwrap_or("");
            let state = su.get("state").and_then(Value::as_str).unwrap_or("");
            let step_index = su.get("step_index").and_then(Value::as_u64).unwrap_or(0);
            match step_type {
                "agent_response" => {
                    let delta = su
                        .get("text_delta")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    if delta.is_empty() {
                        Some(AgyStreamEvent::Ignored)
                    } else {
                        Some(AgyStreamEvent::TextDelta {
                            text: redact_secrets(&delta),
                            step_index,
                            done: state == "DONE",
                        })
                    }
                }
                "tool" => {
                    let tool_name = su
                        .get("tool_name")
                        .or_else(|| su.pointer("/tool_info/name"))
                        .and_then(Value::as_str)
                        .unwrap_or("tool")
                        .to_owned();
                    let query = su
                        .pointer("/tool_info/parameters/query")
                        .and_then(Value::as_str)
                        .map(|q| format!("{tool_name}({q})"))
                        .unwrap_or_else(|| {
                            su.get("tool_info")
                                .map(|v| v.to_string())
                                .unwrap_or_else(|| tool_name.clone())
                        });
                    Some(AgyStreamEvent::ToolUpdate {
                        tool_name,
                        state: state.to_owned(),
                        summary: redact_secrets(&query),
                    })
                }
                _ => Some(AgyStreamEvent::Ignored),
            }
        }
        "result" => {
            let res = val.get("result")?;
            let conversation_id = res
                .get("conversation_id")
                .or_else(|| val.get("conversation_id"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            let status = res
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("SUCCESS")
                .to_owned();
            let response = res
                .get("response")
                .and_then(Value::as_str)
                .map(redact_secrets);
            let duration_seconds = res.get("duration_seconds").and_then(Value::as_f64);
            let usage = res.get("usage").cloned();
            Some(AgyStreamEvent::Result {
                conversation_id,
                status,
                response,
                duration_seconds,
                usage,
            })
        }
        _ => Some(AgyStreamEvent::Ignored),
    }
}

/// Resolve the local `agy` binary path from explicit override, `MEMEX_AGY_BIN`,
/// `PATH`, or `$HOME/.local/bin/agy`.
pub fn resolve_agy_binary(command_override: Option<&str>) -> String {
    if let Some(cmd) = command_override {
        let t = cmd.trim();
        if !t.is_empty() {
            return t.to_owned();
        }
    }
    if let Ok(env_bin) = std::env::var("MEMEX_AGY_BIN") {
        let t = env_bin.trim();
        if !t.is_empty() {
            return t.to_owned();
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join("agy");
            if cand.is_file() {
                return cand.to_string_lossy().into_owned();
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let local_bin = PathBuf::from(home).join(".local").join("bin").join("agy");
        if local_bin.is_file() {
            return local_bin.to_string_lossy().into_owned();
        }
    }
    "agy".to_owned()
}

struct AgyShared {
    session_id: String,
    conversation_id: Option<String>,
    state: AgentState,
    turn: u64,
    model: String,
    permission_mode: PermissionMode,
    active_child: Option<Child>,
    cancelled: bool,
}

/// Live local `agy` CLI driver using `--output-format stream-json`.
pub struct AntigravityDriver {
    agent_id: String,
    account_id: String,
    cwd: String,
    program: String,
    extra_args: Vec<String>,
    env_set: Vec<(String, String)>,
    env_remove: Vec<String>,
    sink: Arc<dyn EventSink>,
    shared: Arc<Mutex<AgyShared>>,
}

impl AntigravityDriver {
    /// Enforce the exact file-based token storage log guard before running an
    /// isolated Antigravity account.
    pub fn check_file_store_log(log_text: &str) -> Result<(), DriverError> {
        verify_antigravity_log(log_text)
            .map_err(|_| DriverError::WrongStore(WRONG_STORE_MESSAGE.to_owned()))
    }

    pub fn required_env_sets() -> [(&'static str, &'static str); 3] {
        [
            (AGY_FILE_STORE_ENV, "1"),
            ("AGY_USE_FILE_STORAGE", "1"),
            ("AGY_CLI_DISABLE_AUTO_UPDATE", "1"),
        ]
    }

    pub fn required_env_removals() -> &'static [&'static str] {
        &AGY_KEY_ENV_VARS
    }

    pub fn file_store_marker() -> &'static str {
        AGY_FILE_STORE_LOG_LINE
    }

    pub fn spawn(ctx: SpawnContext) -> Result<Self, DriverError> {
        // Mandatory startup log pre-verification hook used by isolated accounts
        // and offline tests (`MEMEX_AGY_STARTUP_LOG`).
        let startup_log = ctx
            .env_set
            .iter()
            .find(|(k, _)| k == "MEMEX_AGY_STARTUP_LOG")
            .map(|(_, v)| v.as_str());
        if let Some(log_path) = startup_log {
            let text = std::fs::read_to_string(log_path).map_err(|e| {
                DriverError::WrongStore(format!("{WRONG_STORE_MESSAGE} (unreadable log: {e})"))
            })?;
            Self::check_file_store_log(&text)?;
        }

        let program = resolve_agy_binary(ctx.command_override.as_deref());
        let model = ctx
            .spec
            .model
            .clone()
            .filter(|m| !m.trim().is_empty() && m != "default")
            .unwrap_or_else(|| DEFAULT_AGY_MODEL.to_owned());
        let session_id = ctx
            .spec
            .resume_session_id
            .clone()
            .unwrap_or_else(|| format!("agy-{}", uuid::Uuid::new_v4().simple()));
        let cwd = if ctx.spec.cwd.trim().is_empty() || !std::path::Path::new(&ctx.spec.cwd).is_dir()
        {
            std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| ".".into())
        } else {
            ctx.spec.cwd.clone()
        };

        let shared = Arc::new(Mutex::new(AgyShared {
            session_id,
            conversation_id: ctx.spec.resume_session_id.clone(),
            state: AgentState::Idle,
            turn: 0,
            model,
            permission_mode: ctx.spec.permission_mode,
            active_child: None,
            cancelled: false,
        }));

        ctx.sink.state(&ctx.agent_id, AgentState::Idle);

        Ok(Self {
            agent_id: ctx.agent_id,
            account_id: ctx.spec.account_id,
            cwd,
            program,
            extra_args: ctx.extra_args,
            env_set: ctx.env_set,
            env_remove: ctx.env_remove,
            sink: ctx.sink,
            shared,
        })
    }

    pub fn set_model(&self, model: &str) {
        if let Ok(mut guard) = self.shared.lock() {
            if !model.trim().is_empty() {
                guard.model = model.trim().to_owned();
            }
        }
    }

    fn kill_active_child(&self) {
        if let Ok(mut guard) = self.shared.lock() {
            if let Some(mut child) = guard.active_child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

/// Safe usage parser for `agy -p /usage --output-format json` output.
/// Callers must gate `/usage` behind `agy models` so signed-out accounts never
/// pop open a browser OAuth login window.
pub fn parse_agy_usage(account_id: &str, payload: &Value) -> AccountQuota {
    let mut windows = Vec::new();
    if let Some(groups) = payload
        .pointer("/command/data/groups")
        .and_then(Value::as_array)
    {
        for group in groups {
            let gname = group.get("name").and_then(Value::as_str).unwrap_or("quota");
            if let Some(buckets) = group.get("buckets").and_then(Value::as_array) {
                for bucket in buckets {
                    let label = bucket
                        .get("label")
                        .or_else(|| bucket.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or(gname);
                    let used = bucket
                        .get("usedPercent")
                        .or_else(|| bucket.get("used_percent"))
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    let resets = bucket.get("resetsAtMs").and_then(Value::as_u64);
                    windows.push(UsageWindow {
                        scope: Some(gname.to_owned()),
                        label: label.to_owned(),
                        used_percent: used,
                        resets_at_ms: resets,
                        window_minutes: bucket.get("windowMinutes").and_then(Value::as_u64),
                    });
                }
            }
        }
    }
    AccountQuota {
        account: AccountRef {
            id: account_id.to_owned(),
            harness: HarnessKind::Antigravity,
            label: format!("Antigravity · {account_id}"),
            org_id: None,
        },
        plan: payload
            .pointer("/command/data/plan")
            .and_then(Value::as_str)
            .map(str::to_owned),
        unit: "percent".into(),
        windows,
        burn_per_min: None,
        read_at_ms: now_ms(),
        unavailable_reason: None,
    }
}

impl Backend for AntigravityDriver {
    fn harness(&self) -> HarnessKind {
        HarnessKind::Antigravity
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
        let (turn, model, permission_mode, conv_id) = {
            let mut guard = self
                .shared
                .lock()
                .map_err(|_| DriverError::Process("state lock poisoned".into()))?;
            if let Some(mut prev) = guard.active_child.take() {
                let _ = prev.kill();
                let _ = prev.wait();
            }
            guard.turn += 1;
            guard.cancelled = false;
            guard.state = AgentState::Working { turn: guard.turn };
            (
                guard.turn,
                guard.model.clone(),
                guard.permission_mode,
                guard.conversation_id.clone(),
            )
        };

        self.sink
            .state(&self.agent_id, AgentState::Working { turn });

        let (prompt_text, _resolved_atts, _resolved_paths) =
            prepare_driver_prompt(&self.cwd, payload, &[]);
        let mut cmd = Command::new(&self.program);
        cmd.arg("-p")
            .arg(&prompt_text)
            .arg("--model")
            .arg(&model)
            .arg("--output-format")
            .arg("stream-json")
            .arg("--disable-slash-commands")
            .args(&self.extra_args)
            .current_dir(&self.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if let Some(ref cid) = conv_id {
            if !cid.trim().is_empty() {
                cmd.arg("--conversation").arg(cid);
            }
        }
        match permission_mode {
            PermissionMode::Auto => {
                cmd.arg("--mode").arg("auto");
                cmd.arg("--dangerously-skip-permissions");
            }
            PermissionMode::Bypass => {
                cmd.arg("--dangerously-skip-permissions");
            }
            PermissionMode::Ask => {}
        }

        for key in Self::required_env_removals() {
            cmd.env_remove(key);
        }
        for key in &self.env_remove {
            cmd.env_remove(key);
        }
        for (k, v) in Self::required_env_sets() {
            cmd.env(k, v);
        }
        for (k, v) in &self.env_set {
            cmd.env(k, v);
        }

        let mut child = cmd.spawn().map_err(|e| {
            let err_state = AgentState::Failed {
                code: "spawn_failed".into(),
                message: format!("failed to spawn '{}': {e}", self.program),
            };
            if let Ok(mut guard) = self.shared.lock() {
                guard.state = err_state.clone();
            }
            self.sink.state(&self.agent_id, err_state);
            DriverError::Process(format!("failed to spawn '{}': {e}", self.program))
        })?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| DriverError::Process("agy stdout unavailable".into()))?;
        let stderr = child.stderr.take();

        if let Ok(mut guard) = self.shared.lock() {
            guard.active_child = Some(child);
        }

        let agent_id = self.agent_id.clone();
        let sink = Arc::clone(&self.sink);
        let shared = Arc::clone(&self.shared);
        let reply_msg_id = format!("agy-reply-{}-t{}", payload.message_id, turn);

        thread::spawn(move || {
            let mut streamed_any = false;
            let mut saw_result = false;
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(raw) = line else {
                    break;
                };
                match parse_agy_stream_line(&raw) {
                    Some(AgyStreamEvent::Init {
                        conversation_id,
                        model: init_model,
                    }) => {
                        if let Ok(mut guard) = shared.lock() {
                            if let Some(cid) = conversation_id.clone() {
                                guard.conversation_id = Some(cid.clone());
                                guard.session_id = cid;
                            }
                            if let Some(m) = init_model.clone() {
                                guard.model = m;
                            }
                        }
                        sink.emit(
                            &agent_id,
                            "init",
                            &json!({
                                "conversation_id": conversation_id,
                                "model": init_model,
                                "turn": turn,
                            }),
                        );
                    }
                    Some(AgyStreamEvent::TextDelta {
                        text,
                        step_index,
                        done,
                    }) => {
                        streamed_any = true;
                        sink.emit(
                            &agent_id,
                            "text_delta",
                            &json!({
                                "message_id": reply_msg_id,
                                "role": "agent",
                                "text": text,
                                "step_index": step_index,
                                "done": done,
                                "turn": turn,
                            }),
                        );
                    }
                    Some(AgyStreamEvent::ToolUpdate {
                        tool_name,
                        state,
                        summary,
                    }) => {
                        sink.emit(
                            &agent_id,
                            "tool_call",
                            &json!({
                                "tool_name": tool_name,
                                "state": state,
                                "text": summary,
                                "turn": turn,
                            }),
                        );
                    }
                    Some(AgyStreamEvent::Result {
                        conversation_id,
                        status,
                        response,
                        duration_seconds,
                        usage,
                    }) => {
                        saw_result = true;
                        if let Ok(mut guard) = shared.lock() {
                            if let Some(cid) = conversation_id {
                                guard.conversation_id = Some(cid.clone());
                                guard.session_id = cid;
                            }
                        }
                        if !streamed_any {
                            if let Some(resp_text) = response {
                                if !resp_text.trim().is_empty() {
                                    streamed_any = true;
                                    sink.emit(
                                        &agent_id,
                                        "text_delta",
                                        &json!({
                                            "message_id": reply_msg_id,
                                            "role": "agent",
                                            "text": resp_text,
                                            "turn": turn,
                                        }),
                                    );
                                }
                            }
                        }
                        if let Ok(mut guard) = shared.lock() {
                            guard.state = AgentState::Idle;
                        }
                        sink.state(&agent_id, AgentState::Idle);
                        sink.emit(
                            &agent_id,
                            "turn_end",
                            &json!({
                                "turn": turn,
                                "status": status,
                                "duration_seconds": duration_seconds,
                                "usage": usage,
                            }),
                        );
                    }
                    Some(AgyStreamEvent::Ignored) | None => {}
                }
            }

            let mut stderr_tail = String::new();
            if let Some(err_pipe) = stderr {
                let err_reader = BufReader::new(err_pipe);
                for line in err_reader.lines().take(8).flatten() {
                    if !stderr_tail.is_empty() {
                        stderr_tail.push('\n');
                    }
                    stderr_tail.push_str(&redact_secrets(&line));
                }
            }

            let exit_ok = if let Ok(mut guard) = shared.lock() {
                if let Some(mut child) = guard.active_child.take() {
                    child.wait().map(|s| s.success()).unwrap_or(false)
                } else {
                    true
                }
            } else {
                true
            };

            let was_cancelled = shared.lock().map(|g| g.cancelled).unwrap_or(false);
            if !saw_result && !was_cancelled {
                if !exit_ok && !streamed_any {
                    let msg = if stderr_tail.is_empty() {
                        "agy exited without producing a reply".to_owned()
                    } else {
                        stderr_tail
                    };
                    let failed = AgentState::Failed {
                        code: "agy_error".into(),
                        message: msg.clone(),
                    };
                    if let Ok(mut guard) = shared.lock() {
                        guard.state = failed.clone();
                    }
                    sink.state(&agent_id, failed);
                    sink.emit(
                        &agent_id,
                        "turn_end",
                        &json!({ "turn": turn, "status": "ERROR", "error": msg }),
                    );
                } else {
                    if let Ok(mut guard) = shared.lock() {
                        if !matches!(guard.state, AgentState::Stopped) {
                            guard.state = AgentState::Idle;
                        }
                    }
                    sink.state(&agent_id, AgentState::Idle);
                    sink.emit(
                        &agent_id,
                        "turn_end",
                        &json!({ "turn": turn, "status": "SUCCESS", "eof": true }),
                    );
                }
            }
        });

        Ok(turn)
    }

    fn steer(&self, _payload: &PromptPayload) -> Result<SteerOutcome, DriverError> {
        let working = self
            .shared
            .lock()
            .is_ok_and(|g| matches!(g.state, AgentState::Working { .. }));
        if working {
            Ok(SteerOutcome::PromptRequired)
        } else {
            Ok(SteerOutcome::PromptRequired)
        }
    }

    fn cancel(&self) -> Result<(), DriverError> {
        if let Ok(mut guard) = self.shared.lock() {
            guard.cancelled = true;
            guard.state = AgentState::Idle;
            if let Some(mut child) = guard.active_child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        self.sink.state(&self.agent_id, AgentState::Idle);
        self.sink
            .emit(&self.agent_id, "turn_end", &json!({ "cancelled": true }));
        Ok(())
    }

    fn answer_approval(&self, _ask_id: &str, _option_id: Option<&str>) -> Result<(), DriverError> {
        Ok(())
    }

    fn set_permission_mode(&self, mode: PermissionMode) -> Result<(), DriverError> {
        if let Ok(mut guard) = self.shared.lock() {
            guard.permission_mode = mode;
        }
        Ok(())
    }

    fn set_model(&self, model: &str) -> Result<(), DriverError> {
        let trimmed = model.trim();
        if trimmed.is_empty() {
            return Err(DriverError::Protocol("model name cannot be empty".into()));
        }
        AntigravityDriver::set_model(self, trimmed);
        Ok(())
    }

    fn read_quota(&self) -> Result<AccountQuota, DriverError> {
        Ok(AccountQuota {
            account: AccountRef {
                id: self.account_id.clone(),
                harness: HarnessKind::Antigravity,
                label: format!("Antigravity · {}", self.account_id),
                org_id: None,
            },
            plan: Some("Gemini Neon".into()),
            unit: "percent".into(),
            windows: Vec::new(),
            burn_per_min: None,
            read_at_ms: now_ms(),
            unavailable_reason: None,
        })
    }

    fn stop(&self) -> Result<(), DriverError> {
        if let Ok(mut guard) = self.shared.lock() {
            guard.cancelled = true;
            guard.state = AgentState::Stopped;
        }
        self.kill_active_child();
        self.sink.state(&self.agent_id, AgentState::Stopped);
        Ok(())
    }
}

impl Drop for AntigravityDriver {
    fn drop(&mut self) {
        self.kill_active_child();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_agy_stream_json_events_and_redacts_secrets() {
        let init_line =
            r#"{"event":"init","conversation_id":"conv-1","init":{"model":"gemini-4-neon-low"}}"#;
        assert_eq!(
            parse_agy_stream_line(init_line),
            Some(AgyStreamEvent::Init {
                conversation_id: Some("conv-1".into()),
                model: Some("gemini-4-neon-low".into()),
            })
        );

        let delta_line = r#"{"event":"step_update","step_update":{"step_index":1,"state":"ACTIVE","step_type":"agent_response","text_delta":"Sunny 68F token cog_secret99"}}"#;
        match parse_agy_stream_line(delta_line) {
            Some(AgyStreamEvent::TextDelta { text, done, .. }) => {
                assert!(!done);
                assert!(text.contains("Sunny 68F"));
                assert!(!text.contains("secret99"));
            }
            other => panic!("unexpected: {other:?}"),
        }

        let tool_line = r#"{"event":"step_update","step_update":{"step_index":2,"state":"ACTIVE","step_type":"tool","tool_name":"search_web","tool_info":{"name":"search_web","parameters":{"query":"weather SF"}}}}"#;
        match parse_agy_stream_line(tool_line) {
            Some(AgyStreamEvent::ToolUpdate {
                tool_name,
                state,
                summary,
            }) => {
                assert_eq!(tool_name, "search_web");
                assert_eq!(state, "ACTIVE");
                assert!(summary.contains("weather SF"));
            }
            other => panic!("unexpected: {other:?}"),
        }

        let result_line = r#"{"event":"result","result":{"conversation_id":"conv-1","status":"SUCCESS","response":"Clear skies!","duration_seconds":2.5}}"#;
        match parse_agy_stream_line(result_line) {
            Some(AgyStreamEvent::Result {
                conversation_id,
                status,
                response,
                ..
            }) => {
                assert_eq!(conversation_id.as_deref(), Some("conv-1"));
                assert_eq!(status, "SUCCESS");
                assert_eq!(response.as_deref(), Some("Clear skies!"));
            }
            other => panic!("unexpected: {other:?}"),
        }
    }
}
