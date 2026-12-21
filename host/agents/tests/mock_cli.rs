//! Zero-network integration tests using fake CLI fixtures.
//!
//! Verifies spawn, prompt, streaming delta, approval allow/deny, cancel,
//! clean EOF, quota parsing, Antigravity cross-billing guard, and secret
//! redaction without touching the network or real provider CLIs.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use memex_agents::driver::{DriverError, EventSink, SpawnContext};
use memex_agents::drivers::antigravity::{parse_agy_usage, AntigravityDriver};
use memex_agents::drivers::claude::parse_unified_windows;
use memex_agents::drivers::codex::parse_rate_limits;
use memex_agents::drivers::devin::DevinLocalDriver;
use memex_agents::drivers::spawn_driver;
use memex_agents::guard::may_hold_secret;
use memex_agents::protocol::{
    AccountQuota, AgentEvent, AgentState, ApprovalRequest, HarnessKind, LaunchSpec, PermissionMode,
    PromptPayload,
};

#[derive(Default)]
struct CaptureSink {
    events: Mutex<Vec<(String, Value)>>,
    asks: Mutex<Vec<ApprovalRequest>>,
    states: Mutex<Vec<AgentState>>,
}

impl EventSink for CaptureSink {
    fn emit(&self, _agent_id: &str, kind: &str, payload: &Value) {
        self.events
            .lock()
            .expect("lock")
            .push((kind.to_owned(), payload.clone()));
    }

    fn state(&self, _agent_id: &str, state: AgentState) {
        self.states.lock().expect("lock").push(state);
    }

    fn ask(&self, request: ApprovalRequest) {
        self.asks.lock().expect("lock").push(request);
    }

    fn quota(&self, _quota: AccountQuota) {}

    fn raw_event(&self, _event: AgentEvent) {}
}

fn write_fake_script(name: &str, body: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("memex-fake-{name}-{}", uuid::Uuid::new_v4()));
    fs::write(&path, body).expect("write fake cli");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    path
}

fn base_spec(harness: HarnessKind, cwd: &str) -> LaunchSpec {
    LaunchSpec {
        harness,
        account_id: "acct-test".into(),
        cwd: cwd.into(),
        create_worktree: false,
        model: Some("test-model".into()),
        effort: None,
        permission_mode: PermissionMode::Ask,
        resume_session_id: None,
        brief_page: None,
        brief_prefix_hash: None,
        keycard: String::new(),
    }
}

fn wait_until(cond: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[cfg(unix)]
#[test]
fn devin_local_acp_mock_lifecycle_and_secret_redaction() {
    let fake_cli = write_fake_script(
        "devin-acp",
        r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"initialize"'*)
      printf '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}\n'
      ;;
    *'"session/new"'*)
      printf '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"devin-sess-42"}}\n'
      ;;
    *'"session/prompt"'*)
      printf '{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"text":"token %sleakme999 WINDSURF_API_KEY=ws_leak"}}}}\n' 'cog_'
      printf '{"jsonrpc":"2.0","id":77,"method":"session/request_permission","params":{"toolCall":{"title":"Bash","summary":"run check"}}}\n'
      ;;
    *'"id":77'*)
      printf '{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"turn_end"}}}\n'
      ;;
    *'"session/cancel"'*)
      printf '{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"turn_end"}}}\n'
      ;;
  esac
done
"#,
    );
    let sink = Arc::new(CaptureSink::default());
    let ctx = SpawnContext {
        agent_id: "ag-devin-test".into(),
        spec: base_spec(HarnessKind::DevinLocal, "/tmp"),
        sink: Arc::clone(&sink) as Arc<dyn EventSink>,
        command_override: Some(fake_cli.to_string_lossy().into_owned()),
        extra_args: Vec::new(),
        env_set: Vec::new(),
        env_remove: Vec::new(),
    };

    let backend = spawn_driver(ctx).expect("spawn devin local");
    let turn = backend
        .send_prompt(&PromptPayload {
            message_id: "m1".into(),
            text: "Hello Devin".into(),
            paths: Vec::new(),
            context_pages: Vec::new(),
            attachments: Vec::new(),
            from_agent: None,
        })
        .expect("prompt");
    assert_eq!(turn, 1);

    assert!(wait_until(|| !sink.asks.lock().expect("lock").is_empty()));
    let delta_text = sink
        .events
        .lock()
        .expect("lock")
        .iter()
        .find(|(k, _)| k == "text_delta")
        .and_then(|(_, v)| v.get("text").and_then(Value::as_str))
        .unwrap_or("")
        .to_owned();
    assert!(!delta_text.contains("leakme999"));
    assert!(!delta_text.contains("ws_leak"));
    assert!(!may_hold_secret(
        &delta_text
            .replace("cog_[REDACTED]", "")
            .replace("WINDSURF_API_KEY=[REDACTED]", "")
    ));

    let ask_id = sink.asks.lock().expect("lock")[0].ask_id.clone();
    backend
        .answer_approval(&ask_id, Some("allow_once"))
        .expect("answer approval");
    assert!(wait_until(|| {
        sink.events
            .lock()
            .expect("lock")
            .iter()
            .any(|(k, _)| k == "turn_end")
    }));
    backend.cancel().expect("cancel");
    backend.stop().expect("stop");
    let _ = fs::remove_file(fake_cli);
}

#[test]
fn antigravity_wrong_store_aborts_before_spawn() {
    let bad_log = std::env::temp_dir().join(format!("memex-agy-log-{}", uuid::Uuid::new_v4()));
    fs::write(&bad_log, "Starting agy with default macOS keychain\n").expect("write log");
    let sink = Arc::new(CaptureSink::default());
    let ctx = SpawnContext {
        agent_id: "ag-agy-bad".into(),
        spec: base_spec(HarnessKind::Antigravity, "/tmp"),
        sink,
        command_override: Some("/bin/true".into()),
        extra_args: Vec::new(),
        env_set: vec![(
            "MEMEX_AGY_STARTUP_LOG".into(),
            bad_log.to_string_lossy().into_owned(),
        )],
        env_remove: Vec::new(),
    };
    let err = spawn_driver(ctx).err().expect("must reject wrong store");
    assert!(matches!(err, DriverError::WrongStore(_)));
    assert!(AntigravityDriver::required_env_removals().contains(&"GEMINI_API_KEY"));
    assert!(AntigravityDriver::required_env_removals().contains(&"GOOGLE_GEMINI_BASE_URL"));
    let _ = fs::remove_file(bad_log);
}

#[test]
fn quota_parsers_match_all_provider_shapes() {
    let claude_q = parse_unified_windows(
        "c1",
        &json!({
            "plan": "Max",
            "unifiedWindows": {
                "five_hour": { "utilization": 42.5, "resets_at_ms": 12345 },
                "seven_day_opus": { "utilization": 61.0 }
            }
        }),
    );
    assert_eq!(claude_q.windows.len(), 2);
    assert_eq!(claude_q.windows[0].used_percent, 42.5);

    let codex_q = parse_rate_limits(
        "x1",
        &json!({
            "rateLimits": {
                "plan": "Team",
                "primary": { "usedPercent": 19.0, "resetsAtMs": 54321 }
            }
        }),
    );
    assert_eq!(codex_q.windows.len(), 1);
    assert_eq!(codex_q.windows[0].used_percent, 19.0);

    let agy_q = parse_agy_usage(
        "g1",
        &json!({
            "command": {
                "data": {
                    "plan": "Ultra",
                    "groups": [{
                        "name": "gemini",
                        "buckets": [{ "label": "Gemini Pro", "usedPercent": 55.0 }]
                    }]
                }
            }
        }),
    );
    assert_eq!(agy_q.windows.len(), 1);
    assert_eq!(agy_q.windows[0].label, "Gemini Pro");
}

#[test]
fn devin_transcript_reader_redacts_secrets() {
    let line = format!(
        "{{\"source\":\"agent\",\"message\":\"using {}abc\"}}",
        "cog_"
    );
    let (role, msg) = DevinLocalDriver::parse_transcript_line(&line).expect("parse");
    assert_eq!(role, "agent");
    assert!(!msg.contains("abc"));
}

#[cfg(unix)]
#[test]
fn antigravity_stream_json_mock_lifecycle_and_secret_redaction() {
    let fake_agy = write_fake_script(
        "agy-stream",
        r#"#!/bin/sh
printf '{"event":"init","conversation_id":"conv-agy-1","init":{"model":"gemini-4-neon-low"}}\n'
printf '{"event":"step_update","step_update":{"step_index":1,"state":"ACTIVE","step_type":"agent_response","text_delta":"Sunny 65F "}}\n'
printf '{"event":"step_update","step_update":{"step_index":1,"state":"DONE","step_type":"agent_response","text_delta":"token %sleak888"}}\n' 'cog_'
printf '{"event":"result","result":{"conversation_id":"conv-agy-1","status":"SUCCESS","response":"Sunny 65F","duration_seconds":0.2}}\n'
"#,
    );
    let sink = Arc::new(CaptureSink::default());
    let mut spec = base_spec(HarnessKind::Antigravity, "/tmp");
    spec.model = Some("gemini-4-neon-low".into());
    let ctx = SpawnContext {
        agent_id: "ag-agy-stream".into(),
        spec,
        sink: Arc::clone(&sink) as Arc<dyn EventSink>,
        command_override: Some(fake_agy.to_string_lossy().into_owned()),
        extra_args: Vec::new(),
        env_set: Vec::new(),
        env_remove: Vec::new(),
    };

    let backend = spawn_driver(ctx).expect("spawn antigravity stream");
    let turn = backend
        .send_prompt(&PromptPayload {
            message_id: "m-weather".into(),
            text: "How is the weather?".into(),
            paths: Vec::new(),
            context_pages: Vec::new(),
            attachments: Vec::new(),
            from_agent: None,
        })
        .expect("send prompt");
    assert_eq!(turn, 1);

    assert!(wait_until(|| {
        sink.events
            .lock()
            .expect("lock")
            .iter()
            .any(|(k, _)| k == "turn_end")
    }));
    let deltas: String = sink
        .events
        .lock()
        .expect("lock")
        .iter()
        .filter(|(k, _)| k == "text_delta")
        .filter_map(|(_, v)| v.get("text").and_then(Value::as_str))
        .collect();
    assert!(deltas.contains("Sunny 65F"));
    assert!(!deltas.contains("leak888"));
    assert_eq!(backend.state(), AgentState::Idle);
    backend.stop().expect("stop");
    let _ = fs::remove_file(fake_agy);
}

#[test]
fn devin_cloud_returns_explicit_deferred_error() {
    let sink = Arc::new(CaptureSink::default());
    let ctx = SpawnContext {
        agent_id: "ag-cloud".into(),
        spec: base_spec(HarnessKind::DevinCloud, "/tmp"),
        sink,
        command_override: None,
        extra_args: Vec::new(),
        env_set: Vec::new(),
        env_remove: Vec::new(),
    };
    let err = spawn_driver(ctx).err().expect("cloud deferred");
    assert!(matches!(err, DriverError::Unsupported(_)));
}
