//! Native Local Devin ACP driver (`devin acp [--model <model>]`).
//!
//! Cloud WebSocket transport (`wss://api.devin.ai/acp/live`) is intentionally
//! deferred to a later slice. This Phase 1A driver covers full local ACP
//! stdio lifecycle (`initialize`, `session/new`, streaming deltas,
//! `session/request_permission`, `session/cancel`, clean EOF), strict secret
//! redaction (`cog_...`, `WINDSURF_API_KEY`), and local JSONL transcript replay.

use serde_json::Value;

use crate::driver::{Backend, DriverError, SpawnContext};
use crate::drivers::acp::AcpDriver;
use crate::guard::redact_secrets;
use crate::protocol::{
    now_ms, AccountQuota, AccountRef, AgentState, HarnessKind, PermissionMode, PromptPayload,
    SteerOutcome,
};

/// System prompt override steering Devin prompts/artifacts into Memex surfaces.
pub const DEVIN_COLLISIONS: &str = "Memex overrides these built-in interactions:\n\
- Approvals and questions: route through Memex Story Deck.\n\
- Shared memory: store durable facts in Memex pages, never raw API secrets.";

pub struct DevinLocalDriver {
    inner: AcpDriver,
    account_id: String,
}

impl DevinLocalDriver {
    pub fn spawn(mut ctx: SpawnContext) -> Result<Self, DriverError> {
        let args: [&str; 1] = ["acp"];
        if let Some(model) = ctx.spec.model.as_deref() {
            if !model.trim().is_empty() && model != "default" {
                let model_owned = model.to_owned();
                ctx.extra_args.insert(0, model_owned);
                ctx.extra_args.insert(0, "--model".into());
            }
        }
        // Never leak WINDSURF_API_KEY into child shell environments.
        let removes: [&str; 1] = ["WINDSURF_API_KEY"];
        let account_id = ctx.spec.account_id.clone();
        let inner = AcpDriver::spawn_configured(ctx, "devin", &args, &[], &removes)?;
        Ok(Self { inner, account_id })
    }

    /// Parse one line from `~/.local/share/devin/cli/transcripts/*.jsonl`
    /// (`{ "source": "agent" | "user", "message": "...", "timestamp": ... }`).
    pub fn parse_transcript_line(line: &str) -> Option<(String, String)> {
        let v: Value = serde_json::from_str(line).ok()?;
        let role = v
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("agent")
            .to_owned();
        let msg = v.get("message").and_then(Value::as_str)?;
        Some((role, redact_secrets(msg)))
    }
}

impl Backend for DevinLocalDriver {
    fn harness(&self) -> HarnessKind {
        HarnessKind::DevinLocal
    }

    fn session_id(&self) -> &str {
        self.inner.session_id()
    }

    fn state(&self) -> AgentState {
        self.inner.state()
    }

    fn send_prompt(&self, payload: &PromptPayload) -> Result<u64, DriverError> {
        self.inner.send_prompt(payload)
    }

    fn steer(&self, payload: &PromptPayload) -> Result<SteerOutcome, DriverError> {
        self.inner.steer(payload)
    }

    fn cancel(&self) -> Result<(), DriverError> {
        self.inner.cancel()
    }

    fn answer_approval(&self, ask_id: &str, option_id: Option<&str>) -> Result<(), DriverError> {
        self.inner.answer_approval(ask_id, option_id)
    }

    fn set_permission_mode(&self, mode: PermissionMode) -> Result<(), DriverError> {
        self.inner.set_permission_mode(mode)
    }

    fn read_quota(&self) -> Result<AccountQuota, DriverError> {
        Ok(AccountQuota {
            account: AccountRef {
                id: self.account_id.clone(),
                harness: HarnessKind::DevinLocal,
                label: format!("Devin (Local ACP) · {}", self.account_id),
                org_id: None,
            },
            plan: Some("Local ACP".into()),
            unit: "acu".into(),
            windows: Vec::new(),
            burn_per_min: None,
            read_at_ms: now_ms(),
            unavailable_reason: Some(
                "Configure a Devin Analytics token for live ACU telemetry".into(),
            ),
        })
    }

    fn stop(&self) -> Result<(), DriverError> {
        self.inner.stop()
    }
}
