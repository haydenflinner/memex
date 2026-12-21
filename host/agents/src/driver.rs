//! Shared `Backend` and `EventSink` trait adapted from `nodelike/sikemux`.
//!
//! All 4 required harnesses (Claude Code, Codex, Antigravity, Devin Local) and
//! generic ACP implement this single contract.

use std::sync::Arc;

use serde_json::Value;

use crate::protocol::{
    AccountQuota, AgentEvent, AgentState, ApprovalRequest, HarnessKind, LaunchSpec, PermissionMode,
    PromptPayload, SteerOutcome,
};

#[derive(Debug, thiserror::Error)]
pub enum DriverError {
    #[error("wrong token store: {0}")]
    WrongStore(String),
    #[error("quota exceeded: {0}")]
    QuotaExceeded(String),
    #[error("signed out: {0}")]
    SignedOut(String),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("process error: {0}")]
    Process(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// Sink receiving normalized session updates from any harness backend.
pub trait EventSink: Send + Sync {
    fn emit(&self, agent_id: &str, kind: &str, payload: &Value);
    fn state(&self, agent_id: &str, state: AgentState);
    fn ask(&self, request: ApprovalRequest);
    fn quota(&self, quota: AccountQuota);
    fn raw_event(&self, event: AgentEvent);
}

/// Shared headless session backend implemented by every harness driver.
pub trait Backend: Send + Sync {
    fn harness(&self) -> HarnessKind;
    fn session_id(&self) -> &str;
    fn state(&self) -> AgentState;
    fn send_prompt(&self, payload: &PromptPayload) -> Result<u64, DriverError>;
    fn steer(&self, payload: &PromptPayload) -> Result<SteerOutcome, DriverError>;
    fn cancel(&self) -> Result<(), DriverError>;
    fn answer_approval(&self, ask_id: &str, option_id: Option<&str>) -> Result<(), DriverError>;
    fn set_permission_mode(&self, mode: PermissionMode) -> Result<(), DriverError>;
    fn set_model(&self, _model: &str) -> Result<(), DriverError> {
        Err(DriverError::Unsupported(format!(
            "{} does not support live model switching",
            self.harness().display_name()
        )))
    }
    fn read_quota(&self) -> Result<AccountQuota, DriverError>;
    fn stop(&self) -> Result<(), DriverError>;
}

/// Launch request passed to driver constructors.
#[derive(Clone)]
pub struct SpawnContext {
    pub agent_id: String,
    pub spec: LaunchSpec,
    pub sink: Arc<dyn EventSink>,
    pub command_override: Option<String>,
    pub extra_args: Vec<String>,
    pub env_set: Vec<(String, String)>,
    pub env_remove: Vec<String>,
}
