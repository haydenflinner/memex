//! Harness driver registry and dispatch (`memex.agents.v1`).
//!
//! Phase 1A covers all 4 required local harnesses plus generic ACP:
//! - Claude Code (`stream-json` control protocol)
//! - Codex (`app-server` JSON-RPC)
//! - Antigravity (`agy acp` with file-store log guard and env stripping)
//! - Devin Local (`devin acp`; Cloud WebSocket deferred to a later slice)
//! - Generic `HarnessKind::Acp { command }`

pub mod acp;
pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod devin;

use crate::driver::{Backend, DriverError, SpawnContext};
use crate::protocol::HarnessKind;

/// Instantiate and spawn the backend driver matching `ctx.spec.harness`.
pub fn spawn_driver(ctx: SpawnContext) -> Result<Box<dyn Backend>, DriverError> {
    match ctx.spec.harness.clone() {
        HarnessKind::Claude => Ok(Box::new(claude::ClaudeDriver::spawn(ctx)?)),
        HarnessKind::Codex => Ok(Box::new(codex::CodexDriver::spawn(ctx)?)),
        HarnessKind::Antigravity => Ok(Box::new(antigravity::AntigravityDriver::spawn(ctx)?)),
        HarnessKind::DevinLocal => Ok(Box::new(devin::DevinLocalDriver::spawn(ctx)?)),
        HarnessKind::DevinCloud => Err(DriverError::Unsupported(
            "Devin Cloud WebSocket transport is deferred to a later phase; use devin_local".into(),
        )),
        HarnessKind::Acp { command } => {
            Ok(Box::new(acp::AcpDriver::spawn_with_command(ctx, &command)?))
        }
    }
}
