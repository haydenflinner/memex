//! Draft-preserving Chat <-> `host/tty` PTY session adapter.
//!
//! Connects `memex-agentsd` sessions to the existing `literate-ttyd` loopback
//! HTTP/1.0 JSON bridge (`/__tty/spawn`, `/__tty/frame`, `/__tty/input`,
//! `/__tty/resize`, `/__tty/close`) without adding any Cargo dependencies.
//!
//! Guarantees:
//! - Every agent session toggles cleanly between structured `ViewMode::Chat`
//!   (default) and raw `ViewMode::Terminal` (`host/tty`).
//! - The user's unsent composer draft is preserved per `agent_id` across
//!   Chat <-> PTY toggles and across harness switches.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::protocol::ViewMode;

const TTY_IO_TIMEOUT: Duration = Duration::from_secs(5);

/// Per-agent binding between a structured chat session and a `host/tty` PTY.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PtyAttachment {
    pub agent_id: String,
    pub tty_session_id: String,
    pub cols: u16,
    pub rows: u16,
    pub command: String,
    pub last_frame_seq: u64,
    pub active_view: ViewMode,
    pub saved_draft: String,
}

/// Result of toggling between Chat and raw `host/tty` PTY view modes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewToggleOutcome {
    pub agent_id: String,
    pub view_mode: ViewMode,
    pub restored_draft: String,
    pub tty_session_id: Option<String>,
}

/// Tracks PTY session bindings and unsent composer drafts across view toggles.
#[derive(Clone, Debug, Default)]
pub struct PtySessionMap {
    sessions: BTreeMap<String, PtyAttachment>,
    drafts: BTreeMap<String, String>,
}

impl PtySessionMap {
    pub fn new() -> Self {
        Self::default()
    }

    /// Save the user's unsent composer draft for `agent_id`.
    pub fn save_draft(&mut self, agent_id: &str, draft: &str) {
        self.drafts.insert(agent_id.to_owned(), draft.to_owned());
        if let Some(att) = self.sessions.get_mut(agent_id) {
            att.saved_draft = draft.to_owned();
        }
    }

    /// Read the preserved unsent composer draft for `agent_id`.
    pub fn draft(&self, agent_id: &str) -> String {
        self.drafts.get(agent_id).cloned().unwrap_or_default()
    }

    /// Bind an agent session to a live `literate-ttyd` session id.
    pub fn attach(
        &mut self,
        agent_id: &str,
        tty_session_id: &str,
        command: &str,
        cols: u16,
        rows: u16,
    ) -> PtyAttachment {
        let saved_draft = self.draft(agent_id);
        let att = PtyAttachment {
            agent_id: agent_id.to_owned(),
            tty_session_id: tty_session_id.to_owned(),
            cols,
            rows,
            command: command.to_owned(),
            last_frame_seq: 0,
            active_view: ViewMode::Terminal,
            saved_draft,
        };
        self.sessions.insert(agent_id.to_owned(), att.clone());
        att
    }

    /// Detach the PTY session while keeping the user's unsent draft intact.
    pub fn detach(&mut self, agent_id: &str) -> Option<PtyAttachment> {
        self.sessions.remove(agent_id)
    }

    pub fn get(&self, agent_id: &str) -> Option<&PtyAttachment> {
        self.sessions.get(agent_id)
    }

    /// Toggle an agent's view mode while preserving the unsent composer draft.
    pub fn toggle_view(
        &mut self,
        agent_id: &str,
        target: ViewMode,
        incoming_draft: Option<&str>,
    ) -> ViewToggleOutcome {
        if let Some(d) = incoming_draft {
            self.save_draft(agent_id, d);
        }
        let restored_draft = self.draft(agent_id);
        let tty_session_id = if let Some(att) = self.sessions.get_mut(agent_id) {
            att.active_view = target;
            att.saved_draft = restored_draft.clone();
            Some(att.tty_session_id.clone())
        } else {
            None
        };
        ViewToggleOutcome {
            agent_id: agent_id.to_owned(),
            view_mode: target,
            restored_draft,
            tty_session_id,
        }
    }

    /// Transfer a preserved draft to a handoff target agent without losing text.
    pub fn copy_draft_for_handoff(&mut self, from_agent_id: &str, to_agent_id: &str) -> String {
        let text = self.draft(from_agent_id);
        self.save_draft(to_agent_id, &text);
        text
    }
}

/// Minimal loopback HTTP/1.1 client for `literate-ttyd` (`127.0.0.1:<port>`).
#[derive(Clone, Debug)]
pub struct TtyClient {
    pub port: u16,
    pub token: String,
}

impl TtyClient {
    pub fn new(port: u16, token: impl Into<String>) -> Self {
        Self {
            port,
            token: token.into(),
        }
    }

    pub fn spawn(
        &self,
        agent_id: &str,
        command: &str,
        cwd: Option<&str>,
        cols: u16,
        rows: u16,
    ) -> io::Result<Value> {
        let body = json!({
            "agent_id": agent_id,
            "command": command,
            "cwd": cwd,
            "cols": cols,
            "rows": rows,
        });
        self.request("POST", "/__tty/spawn", Some(&body))
    }

    pub fn close(&self, tty_session_id: &str) -> io::Result<Value> {
        let body = json!({ "id": tty_session_id });
        self.request("POST", "/__tty/close", Some(&body))
    }

    pub fn health(&self) -> io::Result<Value> {
        self.request("GET", "/__tty/health", None)
    }

    fn request(&self, method: &str, path: &str, body: Option<&Value>) -> io::Result<Value> {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port))?;
        stream.set_read_timeout(Some(TTY_IO_TIMEOUT))?;
        stream.set_write_timeout(Some(TTY_IO_TIMEOUT))?;
        let payload = body
            .map(|v| serde_json::to_string(v).unwrap_or_else(|_| "{}".to_owned()))
            .unwrap_or_default();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nhost: 127.0.0.1:{}\r\nx-memex-tty-token: {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            self.port,
            self.token,
            payload.len(),
            payload
        );
        stream.write_all(req.as_bytes())?;
        stream.flush()?;

        let mut raw = String::new();
        stream.read_to_string(&mut raw)?;
        let json_body = raw
            .split_once("\r\n\r\n")
            .map(|(_, b)| b)
            .unwrap_or(raw.as_str());
        serde_json::from_str(json_body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify memex.agents.pty-toggle]
    #[test]
    fn toggle_chat_and_pty_preserves_unsent_draft_and_handoff() {
        let mut map = PtySessionMap::new();
        let draft = "Run offline checks and keep diff tight.";

        // Save draft in Chat, attach PTY, toggle to Terminal, then back to Chat.
        let to_pty = map.toggle_view("ag-claude-1", ViewMode::Terminal, Some(draft));
        assert_eq!(to_pty.view_mode, ViewMode::Terminal);
        assert_eq!(to_pty.restored_draft, draft);

        let att = map.attach("ag-claude-1", "tty-101", "claude", 120, 36);
        assert_eq!(att.saved_draft, draft);

        let back = map.toggle_view("ag-claude-1", ViewMode::Chat, None);
        assert_eq!(back.view_mode, ViewMode::Chat);
        assert_eq!(back.restored_draft, draft);
        assert_eq!(back.tty_session_id.as_deref(), Some("tty-101"));

        // Detaching PTY never drops the composer draft.
        assert!(map.detach("ag-claude-1").is_some());
        assert_eq!(map.draft("ag-claude-1"), draft);

        // Handoff copies the preserved draft cleanly.
        assert_eq!(
            map.copy_draft_for_handoff("ag-claude-1", "ag-devin-2"),
            draft
        );
        assert_eq!(map.draft("ag-devin-2"), draft);
    }
}
