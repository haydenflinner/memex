//! Generic external-daemon adapter contract (`memex.ext_adapter.v1`).
//!
//! Defines a loopback-only HTTP/SSE trait and normalized DTOs covering all four
//! daily workspace pillars without naming or linking any specific external
//! daemon:
//! 1. Bots, chats, streaming turns, Markdown blocks, and tool-call cards.
//! 2. Work items, `Needs you` quick-reply decisions, attachments, and version guards.
//! 3. Workers, worktrees, docked `host/tty` terminal frames, and git diffs.
//! 4. Automations, global quick-jump index entries, and health/reconnect status.
//!
//! Optional daemon-specific CLI adapters live outside public-mirrored paths so
//! the core crate stays self-contained with zero new external dependencies.

use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::guard::redact_secrets;

pub const EXT_ADAPTER_PROTOCOL: &str = "memex.ext_adapter.v1";
pub const MAX_WAIT_NOTE_CHARS: usize = 200;
pub const MAX_ASK_QUESTION_CHARS: usize = 140;
pub const MAX_BACKOFF_MS: u64 = 15_000;

/// Errors returned by an external-daemon adapter implementation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum AdapterError {
    #[error("external daemon offline: {message}")]
    Offline { message: String },
    #[error("unauthorized: {message}")]
    Unauthorized { message: String },
    #[error("not found: {message}")]
    NotFound { message: String },
    #[error("version conflict: expected {expected}, actual {actual}")]
    VersionConflict { expected: u64, actual: u64 },
    #[error("validation failed: {message}")]
    Validation { message: String },
    #[error("backend error: {message}")]
    Backend { message: String },
}

/// Reject any non-loopback HTTP/SSE bind address so adapters never expose
/// unproxied local workspaces onto LAN or WAN interfaces.
pub fn validate_loopback_bind(addr: SocketAddr) -> Result<(), AdapterError> {
    if !addr.ip().is_loopback() {
        return Err(AdapterError::Validation {
            message: format!("refusing non-loopback adapter bind address: {addr}"),
        });
    }
    Ok(())
}

/// Constant-time shared-token check for loopback bridge requests.
/// Accepts `X-Memex-Token`, `Authorization: Bearer <token>`, or query token.
pub fn authorize_token(expected: Option<&str>, presented: Option<&str>) -> bool {
    let Some(want) = expected.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let Some(got) = presented.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let got_token = got.strip_prefix("Bearer ").map(str::trim).unwrap_or(got);
    let wb = want.as_bytes();
    let gb = got_token.as_bytes();
    if wb.len() != gb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in wb.iter().zip(gb.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

/// Deterministically scrub outbound text through the shared `guard` redactor.
pub fn redact_outbound(text: &str) -> String {
    redact_secrets(text)
}

/// Exponential reconnect backoff capped at `MAX_BACKOFF_MS`.
pub fn reconnect_backoff_ms(attempt: u32) -> u64 {
    let shift = attempt.min(5);
    let ms = 1_000u64.saturating_mul(1u64 << shift);
    ms.min(MAX_BACKOFF_MS)
}

// ---------------------------------------------------------------- health & scope

/// Connection health reported by `/v1/ext/health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterHealth {
    pub ok: bool,
    pub protocol: String,
    pub adapter_kind: String,
    pub online: bool,
    pub detail: String,
    pub covered_hosts: Vec<String>,
    pub uncovered_hosts: Vec<String>,
    pub checked_at_ms: u64,
}

/// Explicit multi-host coverage banner so empty remote lanes are never misread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostScope {
    pub covered: Vec<String>,
    pub not_covered: Vec<String>,
}

// ---------------------------------------------------------------- pillar 1: chats & streaming

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalBot {
    pub id: String,
    pub name: String,
    pub role_summary: String,
    pub host: String,
    pub online: bool,
    pub unread_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalChat {
    pub id: String,
    pub bot_name: String,
    pub title: String,
    pub is_home: bool,
    pub archived: bool,
    pub last_activity_ms: u64,
    pub last_asked: String,
    pub last_said: String,
    pub latest_seq: u64,
    pub last_seen_seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallCard {
    pub id: String,
    pub name: String,
    pub args_summary: String,
    pub status: String,
    pub elapsed_ms: Option<u64>,
    pub output_preview: String,
    pub collapsed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub chat_id: String,
    pub role: String,
    pub markdown: String,
    pub ts_ms: u64,
    pub streaming: bool,
    pub tool_calls: Vec<ToolCallCard>,
    pub attachments: Vec<ItemAttachment>,
}

/// Origin of a returned chat transcript so UIs never confuse a preview or
/// unavailable transcript with a real full multi-turn session log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptSource {
    SessionJournalDb,
    JsonlTranscript,
    LiveStream,
    Unavailable,
}

/// Default local SQLite journal DB candidates:
/// `agent-session-domain.db` (current) then `agent-session-journal.db` (legacy).
pub fn session_journal_db_candidates(state_dir: &Path) -> [PathBuf; 2] {
    [
        state_dir.join("agent-session-domain.db"),
        state_dir.join("agent-session-journal.db"),
    ]
}

/// Validate a `session_id` before passing it to SQLite queries or file
/// lookups so SQL injection and path traversal are impossible.
pub fn validate_session_id(session_id: &str) -> Result<String, AdapterError> {
    let trimmed = session_id.trim();
    if trimmed.is_empty() {
        return Err(AdapterError::Validation {
            message: "session_id is required".into(),
        });
    }
    if trimmed.starts_with('-')
        || trimmed.contains("..")
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
    {
        return Err(AdapterError::Validation {
            message: format!("invalid session_id: {trimmed}"),
        });
    }
    Ok(trimmed.to_owned())
}

/// Build the read-only SQLite query for the `agent-session-journal` schema
/// (`journal_chat_state`, `journal_items`, `journal_removed_turns`,
/// `journal_item_tombstones`).
pub fn session_journal_messages_sql(validated_session_id: &str) -> String {
    format!(
        "SELECT i.item_id, i.ordinal, i.sequence, i.sequence_index, i.message_role, i.kind, i.payload_json \
         FROM journal_items i \
         JOIN journal_chat_state s ON s.session_id = i.session_id AND s.epoch = i.epoch \
         LEFT JOIN journal_removed_turns r ON r.session_id = i.session_id AND r.epoch = i.epoch AND r.turn_id = i.turn_id \
         LEFT JOIN journal_item_tombstones t ON t.session_id = i.session_id AND t.epoch = i.epoch AND t.item_id = i.item_id \
         WHERE i.session_id = '{validated_session_id}' \
           AND i.hidden = 0 \
           AND i.root = 1 \
           AND i.kind = 'message' \
           AND i.message_role IN ('user', 'assistant') \
           AND r.turn_id IS NULL \
           AND t.item_id IS NULL \
         ORDER BY i.ordinal ASC, i.sequence ASC, i.sequence_index ASC;"
    )
}

fn extract_journal_blocks_text(blocks: &Value) -> String {
    let Some(arr) = blocks.as_array() else {
        return String::new();
    };
    let mut parts = Vec::new();
    for block in arr {
        if let Some(s) = block.as_str() {
            if !s.is_empty() {
                parts.push(s.to_owned());
            }
            continue;
        }
        if block.get("type").and_then(Value::as_str) == Some("text") {
            if let Some(t) = block.get("text").and_then(Value::as_str) {
                if !t.is_empty() {
                    parts.push(t.to_owned());
                }
            }
        }
    }
    parts.join("\n")
}

/// Parse rows emitted by `sqlite3 -readonly -json` using the
/// `payload_json.body.blocks[].text` journal item layout.
// r[impl memex.agents.full-transcript]
pub fn parse_journal_rows(
    rows_json: &str,
    chat_id: &str,
) -> Result<Vec<ChatMessage>, AdapterError> {
    let trimmed = rows_json.trim();
    if trimmed.is_empty() {
        return Err(AdapterError::NotFound {
            message: format!("no journal messages found for chat '{chat_id}'"),
        });
    }
    let rows: Vec<Value> = serde_json::from_str(trimmed).map_err(|e| AdapterError::Backend {
        message: format!("failed to parse journal SQLite JSON output: {e}"),
    })?;
    let mut messages = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        let raw_role = row
            .get("message_role")
            .and_then(Value::as_str)
            .unwrap_or("");
        let role = match raw_role {
            "user" => "user",
            "assistant" => "agent",
            _ => continue,
        };
        let payload_str = row
            .get("payload_json")
            .and_then(Value::as_str)
            .unwrap_or("");
        let Ok(payload) = serde_json::from_str::<Value>(payload_str) else {
            continue;
        };
        let body = payload
            .get("body")
            .and_then(|b| b.get("blocks"))
            .map(extract_journal_blocks_text)
            .unwrap_or_default();
        if body.trim().is_empty() {
            continue;
        }
        let id = row
            .get("item_id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{chat_id}-j{}", idx + 1));
        let ts_ms = payload
            .get("observedAt")
            .and_then(Value::as_u64)
            .or_else(|| {
                payload
                    .get("observedAt")
                    .and_then(Value::as_f64)
                    .map(|n| n.max(0.0) as u64)
            })
            .unwrap_or_else(|| (idx as u64 + 1) * 1_000);
        messages.push(ChatMessage {
            id,
            chat_id: chat_id.to_owned(),
            role: role.to_owned(),
            markdown: redact_outbound(&body),
            ts_ms,
            streaming: false,
            tool_calls: Vec::new(),
            attachments: Vec::new(),
        });
    }
    if messages.is_empty() {
        return Err(AdapterError::NotFound {
            message: format!("journal returned zero visible messages for chat '{chat_id}'"),
        });
    }
    Ok(messages)
}

/// Read a real multi-turn conversation directly from a local SQLite session
/// journal database (`agent-session-domain.db` or legacy
/// `agent-session-journal.db`) strictly read-only via `sqlite3 -readonly -json`.
/// Never mutates the DB and never synthesizes a truncated `last_asked` stub.
// r[impl memex.agents.full-transcript]
pub fn read_journal_messages(
    db_path: &Path,
    session_id: &str,
    chat_id: &str,
) -> Result<Vec<ChatMessage>, AdapterError> {
    let valid_sid = validate_session_id(session_id)?;
    if !db_path.is_file() {
        return Err(AdapterError::NotFound {
            message: format!("session journal DB not found: {}", db_path.display()),
        });
    }
    let sql = session_journal_messages_sql(&valid_sid);
    let out = Command::new("sqlite3")
        .arg("-readonly")
        .arg("-json")
        .arg(db_path)
        .arg(sql)
        .output()
        .map_err(|e| AdapterError::Backend {
            message: format!("failed to run sqlite3 on {}: {e}", db_path.display()),
        })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(AdapterError::Backend {
            message: format!("sqlite3 query failed on {}: {stderr}", db_path.display()),
        });
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_journal_rows(&stdout, chat_id)
}

/// Typed response for `/v1/ext/chats/:id/messages`.
/// Never fabricates a 1-message truncated `last_asked` stub when a real
/// transcript file exists or is missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTranscriptResponse {
    pub chat_id: String,
    pub source: TranscriptSource,
    pub messages: Vec<ChatMessage>,
    pub unavailable_reason: Option<String>,
}

/// Resolve a session JSONL path safely inside `transcript_dir`, rejecting any
/// path traversal characters (`..`, `/`, `\`, leading `-`).
// r[impl memex.agents.full-transcript]
pub fn resolve_transcript_path(
    transcript_dir: &Path,
    session_id: &str,
) -> Result<PathBuf, AdapterError> {
    let trimmed = session_id.trim();
    if trimmed.is_empty() {
        return Err(AdapterError::Validation {
            message: "session_id is required to resolve transcript path".into(),
        });
    }
    if trimmed.starts_with('-')
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
    {
        return Err(AdapterError::Validation {
            message: format!("invalid session_id for transcript lookup: {trimmed}"),
        });
    }
    let file_name = if trimmed.ends_with(".jsonl") {
        trimmed.to_owned()
    } else {
        format!("{trimmed}.jsonl")
    };
    Ok(transcript_dir.join(file_name))
}

fn extract_transcript_text(val: &Value) -> String {
    if let Some(s) = val.as_str() {
        return s.to_owned();
    }
    if let Some(arr) = val.as_array() {
        let mut parts = Vec::new();
        for item in arr {
            if let Some(s) = item.as_str() {
                parts.push(s.to_owned());
            } else if item.get("type").and_then(Value::as_str) == Some("text") {
                if let Some(t) = item.get("text").and_then(Value::as_str) {
                    parts.push(t.to_owned());
                }
            }
        }
        return parts.join("\n");
    }
    String::new()
}

/// Parse a real multi-turn transcript JSONL file into normalized `ChatMessage`
/// entries. Returns `AdapterError::NotFound` if the file does not exist and
/// `AdapterError::Validation` if it yields zero valid messages.
// r[impl memex.agents.full-transcript]
pub fn read_transcript_jsonl(path: &Path, chat_id: &str) -> Result<Vec<ChatMessage>, AdapterError> {
    if path.as_os_str().is_empty() {
        return Err(AdapterError::Validation {
            message: "transcript path must not be empty".into(),
        });
    }
    if !path.exists() {
        return Err(AdapterError::NotFound {
            message: format!("transcript file not found: {}", path.display()),
        });
    }
    if !path.is_file() {
        return Err(AdapterError::Validation {
            message: format!("transcript path is not a regular file: {}", path.display()),
        });
    }
    let raw = fs::read_to_string(path).map_err(|e| AdapterError::Backend {
        message: format!("failed to read transcript {}: {e}", path.display()),
    })?;

    let mut messages = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let nested_msg = entry.get("message");
        let raw_role = entry
            .get("role")
            .and_then(Value::as_str)
            .or_else(|| {
                nested_msg
                    .and_then(|m| m.get("role"))
                    .and_then(Value::as_str)
            })
            .or_else(|| entry.get("type").and_then(Value::as_str))
            .unwrap_or("");
        let role = match raw_role {
            "user" | "human" => "user",
            "assistant" | "agent" | "model" => "agent",
            "tool" | "tool_result" => "tool",
            "system" => "system",
            _ => continue,
        };
        let content_val = entry
            .get("markdown")
            .or_else(|| entry.get("text"))
            .or_else(|| entry.get("content"))
            .or_else(|| nested_msg.and_then(|m| m.get("content")));
        let body = content_val.map(extract_transcript_text).unwrap_or_default();
        if body.trim().is_empty() {
            continue;
        }
        let id = entry
            .get("id")
            .or_else(|| entry.get("uuid"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{chat_id}-t{}", idx + 1));
        let ts_ms = entry
            .get("ts_ms")
            .and_then(Value::as_u64)
            .unwrap_or_else(|| (idx as u64 + 1) * 1_000);
        let streaming = entry
            .get("streaming")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        messages.push(ChatMessage {
            id,
            chat_id: chat_id.to_owned(),
            role: role.to_owned(),
            markdown: redact_outbound(&body),
            ts_ms,
            streaming,
            tool_calls: Vec::new(),
            attachments: Vec::new(),
        });
    }

    if messages.is_empty() {
        return Err(AdapterError::Validation {
            message: format!(
                "transcript {} contained zero readable turns",
                path.display()
            ),
        });
    }
    Ok(messages)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamEventKind {
    TurnStarted,
    TextDelta,
    ToolCallUpdated,
    TurnCompleted,
    ItemUpdated,
    WorkerUpdated,
    AutomationUpdated,
    Heartbeat,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamEvent {
    pub seq: u64,
    pub kind: StreamEventKind,
    pub entity_id: String,
    pub ts_ms: u64,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatCreateRequest {
    pub bot_name: String,
    pub title: String,
    pub initial_prompt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatRenameRequest {
    pub chat_id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendMessageRequest {
    pub chat_id: String,
    pub text: String,
    pub attachments: Vec<String>,
    pub client_msg_id: String,
}

// ---------------------------------------------------------------- pillar 2: items & Needs you

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ItemStatus {
    NeedsYou,
    InProgress,
    Waiting,
    Planned,
    Done,
    Canceled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskOption {
    pub label: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskQuestion {
    pub id: String,
    pub prompt: String,
    pub options: Vec<AskOption>,
    pub recommended_index: Option<usize>,
    pub multi_select: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemAttachment {
    pub name: String,
    pub path: String,
    pub mime_type: String,
    pub is_image: bool,
    pub byte_len: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemLink {
    pub kind: String,
    pub label: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemTimelineEvent {
    pub event_id: String,
    pub actor: String,
    pub kind: String,
    pub body: String,
    pub ts_ms: u64,
    pub attachments: Vec<ItemAttachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalItem {
    pub id: u64,
    pub version: u64,
    pub bot_name: String,
    pub chat_id: Option<String>,
    pub title: String,
    pub description: String,
    pub done_means: String,
    pub status: ItemStatus,
    pub waiting_note: Option<String>,
    pub updated_at_ms: u64,
    pub pending_asks: Vec<AskQuestion>,
    pub links: Vec<ItemLink>,
    pub attachments: Vec<ItemAttachment>,
    pub timeline: Vec<ItemTimelineEvent>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemFilter {
    pub bot_name: Option<String>,
    pub statuses: Vec<ItemStatus>,
    pub include_closed: bool,
    pub link_ref: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemUpdateRequest {
    pub id: u64,
    pub expected_version: u64,
    pub status: Option<ItemStatus>,
    pub comment: Option<String>,
    pub waiting_note: Option<String>,
    pub cancel_reason: Option<String>,
    pub selected_options: Vec<String>,
    pub attachments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemCommentRequest {
    pub id: u64,
    pub text: String,
    pub attachments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemCloseRequest {
    pub id: u64,
    pub expected_version: u64,
    pub note: Option<String>,
    pub force: bool,
    pub force_reason: Option<String>,
}

/// Validate state-transition invariants shared with `memex.bots.items-needs-you`.
pub fn validate_item_update(req: &ItemUpdateRequest) -> Result<(), AdapterError> {
    if req.expected_version == 0 {
        return Err(AdapterError::Validation {
            message: "expected_version must be >= 1".into(),
        });
    }
    if req.status == Some(ItemStatus::Waiting) {
        let note = req.waiting_note.as_deref().unwrap_or("").trim();
        if note.is_empty() {
            return Err(AdapterError::Validation {
                message: "waiting status requires a note".into(),
            });
        }
        if note.chars().count() > MAX_WAIT_NOTE_CHARS {
            return Err(AdapterError::Validation {
                message: format!("waiting note exceeds {MAX_WAIT_NOTE_CHARS} characters"),
            });
        }
    }
    if req.status == Some(ItemStatus::Canceled)
        && req.cancel_reason.as_deref().unwrap_or("").trim().is_empty()
    {
        return Err(AdapterError::Validation {
            message: "canceled status requires a reason".into(),
        });
    }
    Ok(())
}

// ---------------------------------------------------------------- pillar 3: workers, terminal & diffs

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerState {
    Starting,
    Working,
    Idle,
    Stuck,
    Settled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalWorker {
    pub id: String,
    pub dispatch_id: Option<String>,
    pub host: String,
    pub worktree_id: String,
    pub worktree_path: String,
    pub branch: String,
    pub project: String,
    pub bot_name: Option<String>,
    pub task_title: String,
    pub pr_url: Option<String>,
    pub terminal_handle: Option<String>,
    pub state: WorkerState,
    pub elapsed_secs: u64,
    pub last_asked: String,
    pub last_said: String,
    pub wait_verdict: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TerminalFrameSource {
    Stream,
    Screen,
    ScreenUnavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalPaneDesc {
    pub handle: String,
    pub host: String,
    pub worktree_id: String,
    pub title: String,
    pub cols: u16,
    pub rows: u16,
    pub tty_session_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalFrame {
    pub handle: String,
    pub source: TerminalFrameSource,
    pub cursor: u64,
    pub text: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffHunk {
    pub header: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffFile {
    pub path: String,
    pub status: String,
    pub additions: u32,
    pub deletions: u32,
    pub hunks: Vec<DiffHunk>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeDiff {
    pub worktree_id: String,
    pub branch: String,
    pub base_ref: String,
    pub files: Vec<DiffFile>,
    pub total_additions: u32,
    pub total_deletions: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerActionRequest {
    pub worker_id: String,
    pub action: String,
    pub message: Option<String>,
    pub interrupt: bool,
}

// ---------------------------------------------------------------- pillar 4: automations & quick-jump

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalAutomation {
    pub id: String,
    pub name: String,
    pub schedule: String,
    pub trigger_kind: String,
    pub target_chat_id: Option<String>,
    pub enabled: bool,
    pub next_run_ms: Option<u64>,
    pub last_status: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationRun {
    pub run_id: String,
    pub automation_id: String,
    pub status: String,
    pub started_at_ms: u64,
    pub finished_at_ms: Option<u64>,
    pub summary: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickJumpKind {
    Chat,
    Item,
    Worker,
    Automation,
    Page,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickJumpEntry {
    pub kind: QuickJumpKind,
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub badge: Option<String>,
}

// ---------------------------------------------------------------- adapter trait

/// Generic contract implemented by any optional local external-daemon adapter
/// and, in Phase 3, directly by self-hosted `memex-agentsd` + `botd.lina`.
pub trait ExternalDaemonAdapter: Send + Sync {
    fn protocol(&self) -> &'static str {
        EXT_ADAPTER_PROTOCOL
    }

    fn health(&self) -> Result<AdapterHealth, AdapterError>;

    // Pillar 1: Bots, chats, streaming
    fn list_bots(&self) -> Result<Vec<ExternalBot>, AdapterError>;
    fn list_chats(
        &self,
        bot_name: Option<&str>,
        include_closed: bool,
    ) -> Result<Vec<ExternalChat>, AdapterError>;
    fn create_chat(&self, req: &ChatCreateRequest) -> Result<ExternalChat, AdapterError>;
    fn rename_chat(&self, req: &ChatRenameRequest) -> Result<ExternalChat, AdapterError>;
    fn send_message(&self, req: &SendMessageRequest) -> Result<ChatMessage, AdapterError>;
    fn chat_messages(
        &self,
        chat_id: &str,
        _bot_name: Option<&str>,
    ) -> Result<ChatTranscriptResponse, AdapterError> {
        Err(AdapterError::NotFound {
            message: format!("no full transcript source registered for chat '{chat_id}'"),
        })
    }
    fn poll_events(&self, after_seq: u64, limit: usize) -> Result<Vec<StreamEvent>, AdapterError>;

    // Pillar 2: Items & Needs you
    fn list_items(&self, filter: &ItemFilter) -> Result<Vec<ExternalItem>, AdapterError>;
    fn show_item(&self, id: u64, after_event: Option<&str>) -> Result<ExternalItem, AdapterError>;
    fn update_item(&self, req: &ItemUpdateRequest) -> Result<ExternalItem, AdapterError>;
    fn comment_item(&self, req: &ItemCommentRequest) -> Result<ExternalItem, AdapterError>;
    fn close_item(&self, req: &ItemCloseRequest) -> Result<ExternalItem, AdapterError>;

    // Pillar 3: Workers, worktrees, terminal & diffs
    fn list_workers(&self) -> Result<(Vec<ExternalWorker>, HostScope), AdapterError>;
    fn terminal_read(
        &self,
        handle: &str,
        cursor: Option<u64>,
        screen: bool,
    ) -> Result<TerminalFrame, AdapterError>;
    fn terminal_send(&self, handle: &str, text: &str) -> Result<(), AdapterError>;
    fn worktree_diff(&self, worktree_id: &str) -> Result<WorktreeDiff, AdapterError>;
    fn worker_action(&self, req: &WorkerActionRequest) -> Result<(), AdapterError>;

    // Pillar 4: Automations
    fn list_automations(&self) -> Result<Vec<ExternalAutomation>, AdapterError>;
    fn automation_runs(&self, automation_id: &str) -> Result<Vec<AutomationRun>, AdapterError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_loopback_only_bind() {
        let ok: SocketAddr = "127.0.0.1:8793".parse().expect("loopback");
        let ok6: SocketAddr = "[::1]:8793".parse().expect("ipv6 loopback");
        let bad: SocketAddr = "0.0.0.0:8793".parse().expect("wildcard");
        assert!(validate_loopback_bind(ok).is_ok());
        assert!(validate_loopback_bind(ok6).is_ok());
        assert!(validate_loopback_bind(bad).is_err());
    }

    #[test]
    fn authorizes_token_without_leaks() {
        assert!(authorize_token(None, None));
        assert!(!authorize_token(Some("secret-tok"), None));
        assert!(authorize_token(Some("secret-tok"), Some("secret-tok")));
        assert!(authorize_token(
            Some("secret-tok"),
            Some("Bearer secret-tok")
        ));
        assert!(!authorize_token(Some("secret-tok"), Some("wrong-tok")));
        let sample = format!("token={}-ant-{}", "sk", "000000000000");
        let scrubbed = redact_outbound(&sample);
        assert!(!scrubbed.contains("000000000000"));
    }

    #[test]
    fn validates_item_transitions() {
        let ok = ItemUpdateRequest {
            id: 42,
            expected_version: 3,
            status: Some(ItemStatus::InProgress),
            comment: Some("Approved option 2".into()),
            waiting_note: None,
            cancel_reason: None,
            selected_options: vec!["Wait for review".into()],
            attachments: vec![],
        };
        assert!(validate_item_update(&ok).is_ok());

        let missing_wait = ItemUpdateRequest {
            status: Some(ItemStatus::Waiting),
            waiting_note: Some("   ".into()),
            ..ok.clone()
        };
        assert!(validate_item_update(&missing_wait).is_err());

        let long_wait = ItemUpdateRequest {
            status: Some(ItemStatus::Waiting),
            waiting_note: Some("x".repeat(MAX_WAIT_NOTE_CHARS + 1)),
            ..ok.clone()
        };
        assert!(validate_item_update(&long_wait).is_err());

        let missing_cancel = ItemUpdateRequest {
            status: Some(ItemStatus::Canceled),
            cancel_reason: None,
            ..ok
        };
        assert!(validate_item_update(&missing_cancel).is_err());
    }

    #[test]
    fn computes_capped_exponential_backoff() {
        assert_eq!(reconnect_backoff_ms(0), 1_000);
        assert_eq!(reconnect_backoff_ms(1), 2_000);
        assert_eq!(reconnect_backoff_ms(2), 4_000);
        assert_eq!(reconnect_backoff_ms(3), 8_000);
        assert_eq!(reconnect_backoff_ms(4), 15_000);
        assert_eq!(reconnect_backoff_ms(20), 15_000);
    }

    #[test]
    fn round_trips_core_dtos_as_json() {
        let item = ExternalItem {
            id: 373,
            version: 2,
            bot_name: "scout".into(),
            chat_id: Some("chat-home".into()),
            title: "Ship adapter".into(),
            description: "Check parity".into(),
            done_means: "All gates green".into(),
            status: ItemStatus::NeedsYou,
            waiting_note: None,
            updated_at_ms: 1_700_000_000_000,
            pending_asks: vec![AskQuestion {
                id: "q1".into(),
                prompt: "Proceed with option 1?".into(),
                options: vec![
                    AskOption {
                        label: "Proceed".into(),
                        detail: Some("Low risk".into()),
                    },
                    AskOption {
                        label: "Hold".into(),
                        detail: None,
                    },
                ],
                recommended_index: Some(0),
                multi_select: false,
            }],
            links: vec![],
            attachments: vec![],
            timeline: vec![],
        };
        let json = serde_json::to_string(&item).expect("serialize");
        let back: ExternalItem = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(item, back);
    }

    // r[verify memex.agents.full-transcript]
    #[test]
    fn resolves_transcript_path_and_rejects_traversal() {
        let dir = Path::new("/tmp/memex-transcripts");
        assert_eq!(
            resolve_transcript_path(dir, "sess-123").expect("valid"),
            dir.join("sess-123.jsonl")
        );
        assert_eq!(
            resolve_transcript_path(dir, "sess-123.jsonl").expect("with ext"),
            dir.join("sess-123.jsonl")
        );
        assert!(resolve_transcript_path(dir, "").is_err());
        assert!(resolve_transcript_path(dir, "../etc/passwd").is_err());
        assert!(resolve_transcript_path(dir, "a/b").is_err());
        assert!(resolve_transcript_path(dir, "--flag").is_err());
    }

    #[test]
    fn reads_real_multi_turn_jsonl_and_refuses_missing_file() {
        let missing = std::env::temp_dir().join("memex-does-not-exist-transcript.jsonl");
        assert!(matches!(
            read_transcript_jsonl(&missing, "c1"),
            Err(AdapterError::NotFound { .. })
        ));

        let path = std::env::temp_dir().join(format!(
            "memex-transcript-test-{}.jsonl",
            std::process::id()
        ));
        let secret_token = format!("{}-ant-{}", "sk", "000000000000");
        let content = format!(
            "{{\"id\":\"m1\",\"role\":\"user\",\"text\":\"Show me Lina syntax\",\"ts_ms\":10}}\n\
             {{\"id\":\"m2\",\"type\":\"assistant\",\"message\":{{\"role\":\"assistant\",\"content\":[{{\"type\":\"text\",\"text\":\"Here is `fn main()` token={secret_token}\"}}]}},\"ts_ms\":20}}\n\
             {{\"id\":\"m3\",\"role\":\"user\",\"content\":\"Check the table too\",\"ts_ms\":30}}\n"
        );
        fs::write(&path, content).expect("write fixture");
        let msgs = read_transcript_jsonl(&path, "chat-42").expect("parse transcript");
        let _ = fs::remove_file(&path);

        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[1].role, "agent");
        assert_eq!(msgs[2].role, "user");
        assert!(!msgs[1].markdown.contains("000000000000"));
    }

    #[test]
    fn validates_session_id_and_parses_journal_rows() {
        assert_eq!(
            validate_session_id("32884c03-1876-46aa-8617-6577e91a9300").expect("uuid"),
            "32884c03-1876-46aa-8617-6577e91a9300"
        );
        assert!(validate_session_id("abc' OR 1=1--").is_err());
        assert!(validate_session_id("../db").is_err());
        assert!(validate_session_id("--flag").is_err());

        let sql = session_journal_messages_sql("32884c03-1876-46aa-8617-6577e91a9300");
        assert!(sql.contains("journal_removed_turns"));
        assert!(sql.contains("journal_item_tombstones"));
        assert!(sql.contains("i.hidden = 0"));
        assert!(sql.contains("i.root = 1"));

        let secret_token = format!("{}-ant-{}", "sk", "999999999999");
        let rows = format!(
            r#"[
                {{"item_id":"item:1","ordinal":1,"message_role":"user","kind":"message","payload_json":"{{\"observedAt\":1700000001000,\"body\":{{\"kind\":\"message\",\"role\":\"user\",\"blocks\":[{{\"type\":\"text\",\"text\":\"Hello\"}}]}}}}"}},
                {{"item_id":"legacy:2","ordinal":2,"message_role":"assistant","kind":"message","payload_json":"{{\"observedAt\":1700000002000,\"body\":{{\"kind\":\"message\",\"role\":\"assistant\",\"blocks\":[{{\"type\":\"text\",\"text\":\"Reply token={secret_token}\"}}]}}}}"}}
            ]"#
        );
        let msgs = parse_journal_rows(&rows, "chat-1").expect("parse journal rows");
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[0].markdown, "Hello");
        assert_eq!(msgs[1].role, "agent");
        assert!(!msgs[1].markdown.contains("999999999999"));
        assert!(matches!(
            parse_journal_rows("", "chat-1"),
            Err(AdapterError::NotFound { .. })
        ));
    }
}
