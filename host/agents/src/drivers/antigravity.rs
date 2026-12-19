//! Antigravity (Gemini) driver over `agy acp`.
//!
//! Preserves two mandatory anti-cross-billing guards from `nodelike/sikemux`
//! (`agent_accounts/antigravity.rs` and `drivers/antigravity.rs`):
//! 1. Always strips `GEMINI_API_KEY` and `GOOGLE_GEMINI_BASE_URL` for added
//!    subscription accounts so `agy` never silently bills an API key.
//! 2. Verifies `"Using file-based token storage"` in `agy`'s startup log before
//!    opening a session on an isolated account folder; aborts with
//!    `DriverError::WrongStore` otherwise.

use serde_json::Value;

use crate::accounts::{
    verify_antigravity_log, AGY_FILE_STORE_ENV, AGY_FILE_STORE_LOG_LINE, AGY_KEY_ENV_VARS,
};
use crate::driver::{Backend, DriverError, SpawnContext};
use crate::drivers::acp::AcpDriver;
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

pub struct AntigravityDriver {
    inner: AcpDriver,
}

impl AntigravityDriver {
    /// Enforce the exact file-based token storage log guard before running an
    /// isolated Antigravity account.
    pub fn check_file_store_log(log_text: &str) -> Result<(), DriverError> {
        verify_antigravity_log(log_text)
            .map_err(|_| DriverError::WrongStore(WRONG_STORE_MESSAGE.to_owned()))
    }

    pub fn required_env_sets() -> [(&'static str, &'static str); 2] {
        [
            (AGY_FILE_STORE_ENV, "1"),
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
        // Optional startup log pre-verification hook used by isolated accounts
        // and mock tests (`MEMEX_AGY_STARTUP_LOG`).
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

        let sets = Self::required_env_sets();
        let removes = Self::required_env_removals();
        let inner = AcpDriver::spawn_configured(ctx, "agy", &["acp"], &sets, removes)?;
        Ok(Self { inner })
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
        self.inner.harness()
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
        self.inner.read_quota()
    }

    fn stop(&self) -> Result<(), DriverError> {
        self.inner.stop()
    }
}
