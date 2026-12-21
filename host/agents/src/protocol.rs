//! Wire types matching `host/web/memex/agents-kit.lina` (`memex.agents.v1`).
//!
//! Control calls serialize as `human` JSON; streaming `AgentEvent` payloads
//! serialize as canonical RFC 8949 CBOR (`binary` flavor) via `ciborium 0.2.2`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const AGENTS_PROTOCOL: &str = "memex.agents.v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HarnessKind {
    Claude,
    Codex,
    Antigravity,
    DevinLocal,
    DevinCloud,
    Acp { command: String },
}

impl HarnessKind {
    pub fn slug(&self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::DevinLocal | Self::DevinCloud => "devin",
            Self::Acp { .. } => "acp",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
            Self::DevinLocal => "Devin (Local ACP)",
            Self::DevinCloud => "Devin (Cloud)",
            Self::Acp { .. } => "ACP",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewMode {
    Chat,
    Terminal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    Ask,
    Auto,
    Bypass,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AgentState {
    Starting,
    Idle,
    Working { turn: u64 },
    WaitingApproval { ask_id: String },
    WaitingInput { ask_id: String },
    Waking,
    Sleeping { acu_paused: bool },
    RateLimited { retry_after_ms: Option<u64> },
    SignedOut,
    Failed { code: String, message: String },
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountRef {
    pub id: String,
    pub harness: HarnessKind,
    pub label: String,
    pub org_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageWindow {
    pub scope: Option<String>,
    pub label: String,
    pub used_percent: f64,
    pub resets_at_ms: Option<u64>,
    pub window_minutes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountQuota {
    pub account: AccountRef,
    pub plan: Option<String>,
    pub unit: String,
    pub windows: Vec<UsageWindow>,
    pub burn_per_min: Option<f64>,
    pub read_at_ms: u64,
    pub unavailable_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentHandle {
    pub agent_id: String,
    pub host_id: String,
    pub harness: HarnessKind,
    pub account: AccountRef,
    pub session_id: String,
    pub cwd: String,
    pub worktree_branch: Option<String>,
    pub view_mode: ViewMode,
    pub permission_mode: PermissionMode,
    pub state: AgentState,
    pub model: String,
    pub effort: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchSpec {
    pub harness: HarnessKind,
    pub account_id: String,
    pub cwd: String,
    pub create_worktree: bool,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: PermissionMode,
    pub resume_session_id: Option<String>,
    pub brief_page: Option<String>,
    pub brief_prefix_hash: Option<String>,
    pub keycard: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentRef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
    #[serde(default)]
    pub mime: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub byte_len: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptPayload {
    pub message_id: String,
    pub text: String,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub context_pages: Vec<String>,
    #[serde(default)]
    pub attachments: Vec<AttachmentRef>,
    #[serde(default)]
    pub from_agent: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SteerOutcome {
    Injected,
    PromptRequired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalOption {
    pub id: String,
    pub label: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub ask_id: String,
    pub agent_id: String,
    pub tool_name: String,
    pub summary: String,
    pub locations: Vec<String>,
    pub options: Vec<ApprovalOption>,
    pub if_user_seq: Option<u64>,
    pub expires_at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentEvent {
    pub seq: u64,
    pub agent_id: String,
    pub ts_ms: u64,
    pub kind: String,
    pub payload_cbor: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffSpec {
    pub from_agent_id: String,
    pub to_harness: HarnessKind,
    pub to_account_id: String,
    pub to_model: Option<String>,
    pub include_transcript: bool,
    pub keep_worktree: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnchorCheck {
    pub page: String,
    pub anchor_path: String,
    pub symbol: Option<String>,
    pub last_def_hash: Option<String>,
    pub stale_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuotaSeries {
    pub account_id: String,
    pub timestamps_ms: Vec<u64>,
    pub used_values: Vec<f64>,
    pub unit: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcRequest {
    pub id: String,
    pub protocol: String,
    pub method: String,
    #[serde(default)]
    pub keycard: String,
    #[serde(default)]
    pub params: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub traceparent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcResponse {
    pub id: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
}

impl RpcResponse {
    pub fn ok(id: impl Into<String>, result: Value) -> Self {
        Self {
            id: id.into(),
            ok: true,
            code: None,
            error: None,
            result: Some(result),
        }
    }

    pub fn err(id: impl Into<String>, code: impl Into<String>, error: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            ok: false,
            code: Some(code.into()),
            error: Some(error.into()),
            result: None,
        }
    }
}

/// Encode a serializable event payload to RFC 8949 CBOR (`binary` flavor).
pub fn encode_cbor<T: Serialize>(
    value: &T,
) -> Result<Vec<u8>, ciborium::ser::Error<std::io::Error>> {
    let mut out = Vec::new();
    ciborium::into_writer(value, &mut out)?;
    Ok(out)
}

/// Decode an RFC 8949 CBOR payload back to a typed struct.
pub fn decode_cbor<T: for<'de> Deserialize<'de>>(
    bytes: &[u8],
) -> Result<T, ciborium::de::Error<std::io::Error>> {
    ciborium::from_reader(bytes)
}

/// Current wall-clock time in Unix milliseconds.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
