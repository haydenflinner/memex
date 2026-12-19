//! Zero-LLM Keycard authorization gate for `memex-agentsd`.
//!
//! Verifies every incoming `memex.agents.v1` request using
//! `literate_seal::keycard` outside model context. Enforces explicit scopes
//! (`agent:*`, `harness:*`, `worktree:*`), explicit powers
//! (`agent.{read,approve,steer,spawn,bypass}`), expiry, revocation, and
//! spend budgets. `agent.bypass` is never implied by `agent.steer`.

use std::collections::BTreeSet;

use literate_seal::keycard::{self, Keycard, KeycardError};

use crate::protocol::{HarnessKind, PermissionMode};

pub const POWER_READ: &str = "agent.read";
pub const POWER_APPROVE: &str = "agent.approve";
pub const POWER_STEER: &str = "agent.steer";
pub const POWER_SPAWN: &str = "agent.spawn";
pub const POWER_BYPASS: &str = "agent.bypass";

#[derive(Debug, Clone)]
pub struct GateConfig {
    pub root_secret: String,
    pub revoked: BTreeSet<String>,
    /// When true, unsigned local loopback calls without a keycard string are
    /// accepted for development smoke checks. Production runs keep this false.
    pub allow_dev_loopback: bool,
}

impl GateConfig {
    pub fn strict(root_secret: impl Into<String>) -> Self {
        Self {
            root_secret: root_secret.into(),
            revoked: BTreeSet::new(),
            allow_dev_loopback: false,
        }
    }

    pub fn dev_loopback(root_secret: impl Into<String>) -> Self {
        Self {
            root_secret: root_secret.into(),
            revoked: BTreeSet::new(),
            allow_dev_loopback: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    #[error("missing keycard")]
    Missing,
    #[error("invalid keycard: {0}")]
    Invalid(String),
    #[error("forbidden: keycard lacks power '{power}' for target '{target}'")]
    Forbidden { power: String, target: String },
    #[error("budget exhausted: requested {requested_cents}c exceeds cap {cap_cents}c")]
    BudgetExceeded {
        requested_cents: u64,
        cap_cents: u64,
    },
    #[error("keycard carries unexecuted Lina guard; refusing outside Lina VM")]
    UnsupportedGuard,
}

impl From<KeycardError> for AuthError {
    fn from(value: KeycardError) -> Self {
        Self::Invalid(value.0)
    }
}

/// Target descriptor checked against a Keycard grant.
#[derive(Debug, Clone)]
pub struct AgentTarget<'a> {
    pub agent_id: &'a str,
    pub harness: &'a HarnessKind,
    pub worktree: Option<(&'a str, &'a str)>,
}

/// Verify a Keycard token for one requested power and target.
// r[impl memex.agents.keycard-scope]
pub fn authorize(
    cfg: &GateConfig,
    token: &str,
    power: &str,
    target: &AgentTarget<'_>,
    requested_cents: u64,
    now_ms: u64,
) -> Result<Option<Keycard>, AuthError> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        if cfg.allow_dev_loopback {
            return Ok(None);
        }
        return Err(AuthError::Missing);
    }

    let kc = keycard::verify(trimmed, &cfg.root_secret, &cfg.revoked, now_ms)?;
    if !kc.guards().is_empty() {
        return Err(AuthError::UnsupportedGuard);
    }

    let agent_target = format!("agent:{}", target.agent_id);
    let harness_target = format!("harness:{}", harness_scope_name(target.harness));
    let wt_target = target
        .worktree
        .map(|(repo, branch)| format!("worktree:{repo}:{branch}"));

    let allowed = keycard::allows(&kc, power, &agent_target)
        || keycard::allows(&kc, power, &harness_target)
        || wt_target
            .as_deref()
            .is_some_and(|wt| keycard::allows(&kc, power, wt));

    if !allowed {
        return Err(AuthError::Forbidden {
            power: power.to_owned(),
            target: agent_target,
        });
    }

    let cap = kc.effective().budget;
    if cap > 0 && requested_cents > cap {
        return Err(AuthError::BudgetExceeded {
            requested_cents,
            cap_cents: cap,
        });
    }

    Ok(Some(kc))
}

/// Enforce that `PermissionMode::Bypass` always requires explicit `agent.bypass`.
pub fn authorize_permission_mode(
    cfg: &GateConfig,
    token: &str,
    mode: PermissionMode,
    target: &AgentTarget<'_>,
    now_ms: u64,
) -> Result<Option<Keycard>, AuthError> {
    let need = match mode {
        PermissionMode::Bypass => POWER_BYPASS,
        PermissionMode::Ask | PermissionMode::Auto => POWER_STEER,
    };
    authorize(cfg, token, need, target, 0, now_ms)
}

fn harness_scope_name(h: &HarnessKind) -> &'static str {
    match h {
        HarnessKind::Claude => "claude",
        HarnessKind::Codex => "codex",
        HarnessKind::Antigravity => "antigravity",
        HarnessKind::DevinLocal | HarnessKind::DevinCloud => "devin",
        HarnessKind::Acp { .. } => "acp",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use literate_seal::keycard::{mint, Grant};

    const SECRET: &str = "agentsd-test-secret";
    const NOW: u64 = 1_765_400_000_000;

    fn make_grant(scope: &str, powers: &str, budget: u64) -> Grant {
        Grant {
            id: "k_test".into(),
            parent: String::new(),
            label: "test".into(),
            scope: scope.into(),
            powers: powers.into(),
            delegate: true,
            ttl: "24h".into(),
            exp: NOW + 86_400_000,
            fx: if budget > 0 {
                "inference".into()
            } else {
                String::new()
            },
            budget,
            guard: String::new(),
            iat: NOW,
        }
    }

    #[test]
    fn bypass_requires_explicit_power() {
        let cfg = GateConfig::strict(SECRET);
        let tok = mint(
            SECRET,
            &make_grant("agent:*", "agent.read,agent.steer,agent.spawn", 500),
        )
        .expect("mint");
        let target = AgentTarget {
            agent_id: "ag-1",
            harness: &HarnessKind::Claude,
            worktree: Some(("dsa", "feat/p1a")),
        };
        assert!(authorize(&cfg, &tok, POWER_STEER, &target, 100, NOW).is_ok());
        assert!(matches!(
            authorize_permission_mode(&cfg, &tok, PermissionMode::Bypass, &target, NOW),
            Err(AuthError::Forbidden { .. })
        ));
        assert!(matches!(
            authorize(&cfg, &tok, POWER_STEER, &target, 900, NOW),
            Err(AuthError::BudgetExceeded { .. })
        ));
    }

    #[test]
    fn expired_or_missing_token_denied_in_strict_mode() {
        let cfg = GateConfig::strict(SECRET);
        let tok = mint(SECRET, &make_grant("harness:devin", "agent.read", 0)).expect("mint");
        let target = AgentTarget {
            agent_id: "ag-d",
            harness: &HarnessKind::DevinLocal,
            worktree: None,
        };
        assert!(matches!(
            authorize(&cfg, "", POWER_READ, &target, 0, NOW),
            Err(AuthError::Missing)
        ));
        assert!(matches!(
            authorize(&cfg, &tok, POWER_READ, &target, 0, NOW + 90_000_000),
            Err(AuthError::Invalid(_))
        ));
    }
}
