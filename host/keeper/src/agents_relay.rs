//! `iroh` 1.6.0 mobile Story Deck approval relay for `memex.agents.v1`.
//!
//! Forwards live agent status summaries and Story Deck approval prompts over
//! `host/keeper`'s existing `iroh` bidirectional stream (`Frame::Agent*`) so
//! iPad, Android, and glasses peers holding a valid Keycard can inspect status
//! and approve, deny, or answer prompts remotely.
//!
//! Zero new crates: reuses `literate_seal::keycard` directly.
//! Security & correctness invariants:
//! - Reading status or pending prompts requires `agent.read`.
//! - Answering prompts requires `agent.approve` (`agent.read` never suffices).
//! - Publishing live status/prompts requires `agent.steer` or `agent.spawn`.
//! - Keycards with unexecuted Lina guards are refused outside the Lina VM.
//! - Duplicate `approval_id` replies with the same `option_id` are idempotent
//!   (`deduplicated: true`) without bumping `user_seq`; conflicting replies fail
//!   with `already_resolved`.
//! - Stale `if_user_seq` replies fail with `stale_user_seq` without mutating state.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use literate_seal::keycard::{self, Keycard};
use serde::{Deserialize, Serialize};

pub const POWER_READ: &str = "agent.read";
pub const POWER_APPROVE: &str = "agent.approve";
pub const POWER_STEER: &str = "agent.steer";
pub const POWER_SPAWN: &str = "agent.spawn";
const MAX_APPROVAL_HISTORY: usize = 512;

/// Compact live status snapshot relayed to mobile peers over `iroh`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStatusSummary {
    pub agent_id: String,
    pub host_id: String,
    pub harness: String,
    pub model: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_branch: Option<String>,
    pub updated_at_ms: u64,
}

/// Option displayed on a mobile Story Deck approval card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalChoice {
    pub id: String,
    pub label: String,
    pub kind: String,
}

/// Pending Story Deck approval prompt relayed over `iroh`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentApprovalPrompt {
    pub approval_id: String,
    pub agent_id: String,
    pub harness: String,
    pub tool_name: String,
    pub summary: String,
    #[serde(default)]
    pub locations: Vec<String>,
    #[serde(default)]
    pub options: Vec<ApprovalChoice>,
    pub user_seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_ms: Option<u64>,
}

/// Idempotent receipt recorded when a peer answers an `approval_id`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalReceipt {
    pub approval_id: String,
    pub agent_id: String,
    pub option_id: String,
    pub decided_by: String,
    pub decided_at_ms: u64,
    pub user_seq: u64,
    pub deduplicated: bool,
}

/// Error codes returned over `Frame::AgentReplyOk` / `Frame::Deny`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelayError {
    Unconfigured,
    MissingKeycard,
    InvalidKeycard(String),
    UnsupportedGuard,
    Forbidden {
        power: &'static str,
        target: String,
    },
    NotFound(String),
    Expired(String),
    StaleUserSeq {
        expected: u64,
        got: u64,
    },
    AlreadyResolved {
        approval_id: String,
        option_id: String,
    },
}

impl RelayError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unconfigured => "relay_unconfigured",
            Self::MissingKeycard => "missing_keycard",
            Self::InvalidKeycard(_) => "invalid_keycard",
            Self::UnsupportedGuard => "unsupported_guard",
            Self::Forbidden { .. } => "forbidden",
            Self::NotFound(_) => "not_found",
            Self::Expired(_) => "expired",
            Self::StaleUserSeq { .. } => "stale_user_seq",
            Self::AlreadyResolved { .. } => "already_resolved",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::Unconfigured => "agent relay keycard secret is not configured".to_string(),
            Self::MissingKeycard => "missing keycard".to_string(),
            Self::InvalidKeycard(e) => format!("invalid keycard: {e}"),
            Self::UnsupportedGuard => {
                "keycard carries an unexecuted Lina guard; refusing outside Lina VM".to_string()
            }
            Self::Forbidden { power, target } => {
                format!("keycard lacks power '{power}' for '{target}'")
            }
            Self::NotFound(id) => format!("approval '{id}' not found"),
            Self::Expired(id) => format!("approval '{id}' expired"),
            Self::StaleUserSeq { expected, got } => {
                format!("stale user_seq: expected {expected}, got {got}")
            }
            Self::AlreadyResolved {
                approval_id,
                option_id,
            } => format!("approval '{approval_id}' already resolved with '{option_id}'"),
        }
    }
}

/// Bounded in-memory relay holding active agent statuses, pending prompts, and
/// idempotent `approval_id` receipts.
#[derive(Debug, Default)]
pub struct AgentRelay {
    keycard_secret: Option<String>,
    revoked: BTreeSet<String>,
    user_seq: u64,
    statuses: BTreeMap<String, AgentStatusSummary>,
    pending: BTreeMap<String, AgentApprovalPrompt>,
    receipts: BTreeMap<String, ApprovalReceipt>,
    receipt_order: VecDeque<String>,
}

impl AgentRelay {
    pub fn new() -> Self {
        Self {
            user_seq: 1,
            ..Self::default()
        }
    }

    /// Configure the Keycard root secret used to verify mobile/desktop grants.
    pub fn set_keycard_secret(&mut self, secret: impl Into<String>) {
        let trimmed = secret.into().trim().to_string();
        self.keycard_secret = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
    }

    /// Mark a Keycard ID as revoked so future reads and approvals fail closed.
    pub fn revoke_keycard(&mut self, id: impl Into<String>) {
        self.revoked.insert(id.into());
    }

    pub fn user_seq(&self) -> u64 {
        self.user_seq
    }

    /// Verify a Keycard grants `power` on `agent:<agent_id>` or `harness:<harness>`.
    pub fn authorize(
        &self,
        token: &str,
        power: &'static str,
        agent_id: &str,
        harness: Option<&str>,
        now_ms: u64,
    ) -> Result<Keycard, RelayError> {
        let Some(secret) = self.keycard_secret.as_deref() else {
            return Err(RelayError::Unconfigured);
        };
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return Err(RelayError::MissingKeycard);
        }
        let kc = keycard::verify(trimmed, secret, &self.revoked, now_ms)
            .map_err(|e| RelayError::InvalidKeycard(e.0))?;
        if !kc.guards().is_empty() {
            return Err(RelayError::UnsupportedGuard);
        }
        let agent_target = format!("agent:{agent_id}");
        let harness_ok =
            harness.is_some_and(|h| keycard::allows(&kc, power, &format!("harness:{h}")));
        if keycard::allows(&kc, power, &agent_target) || harness_ok {
            Ok(kc)
        } else {
            Err(RelayError::Forbidden {
                power,
                target: agent_target,
            })
        }
    }

    /// Authorize `agent.read` for a peer subscribing or querying snapshots.
    pub fn authorize_read(
        &self,
        token: &str,
        agent_id: Option<&str>,
        now_ms: u64,
    ) -> Result<Keycard, RelayError> {
        self.authorize(token, POWER_READ, agent_id.unwrap_or("*"), None, now_ms)
    }

    /// Publish an agent status update and/or new Story Deck prompt into the relay.
    pub fn publish(
        &mut self,
        keycard_tok: &str,
        status: Option<AgentStatusSummary>,
        prompt: Option<AgentApprovalPrompt>,
        now_ms: u64,
    ) -> Result<Option<AgentApprovalPrompt>, RelayError> {
        let target_id = prompt
            .as_ref()
            .map(|p| p.agent_id.as_str())
            .or_else(|| status.as_ref().map(|s| s.agent_id.as_str()))
            .unwrap_or("*");
        let target_harness = prompt
            .as_ref()
            .map(|p| p.harness.as_str())
            .or_else(|| status.as_ref().map(|s| s.harness.as_str()));
        let steer_ok = self
            .authorize(keycard_tok, POWER_STEER, target_id, target_harness, now_ms)
            .is_ok();
        if !steer_ok {
            self.authorize(keycard_tok, POWER_SPAWN, target_id, target_harness, now_ms)?;
        }
        if let Some(st) = status {
            self.statuses.insert(st.agent_id.clone(), st);
        }
        if let Some(mut p) = prompt {
            if self.receipts.contains_key(&p.approval_id) {
                return Ok(None);
            }
            p.user_seq = self.user_seq;
            self.pending.insert(p.approval_id.clone(), p.clone());
            return Ok(Some(p));
        }
        Ok(None)
    }

    /// Return authorized agent status snapshots and pending approval prompts.
    pub fn snapshot(
        &mut self,
        keycard_tok: &str,
        agent_id: Option<&str>,
        now_ms: u64,
    ) -> Result<(Vec<AgentStatusSummary>, Vec<AgentApprovalPrompt>, u64), RelayError> {
        let kc = self.authorize_read(keycard_tok, agent_id, now_ms)?;
        self.prune_expired(now_ms);
        let agents = self
            .statuses
            .values()
            .filter(|s| {
                agent_id.is_none_or(|id| s.agent_id == id)
                    && (keycard::allows(&kc, POWER_READ, &format!("agent:{}", s.agent_id))
                        || keycard::allows(&kc, POWER_READ, &format!("harness:{}", s.harness)))
            })
            .cloned()
            .collect();
        let approvals = self
            .pending
            .values()
            .filter(|p| {
                agent_id.is_none_or(|id| p.agent_id == id)
                    && (keycard::allows(&kc, POWER_READ, &format!("agent:{}", p.agent_id))
                        || keycard::allows(&kc, POWER_READ, &format!("harness:{}", p.harness)))
            })
            .cloned()
            .collect();
        Ok((agents, approvals, self.user_seq))
    }

    /// Answer a Story Deck approval prompt with idempotent `approval_id`
    /// deduplication and `if_user_seq` anti-fight protection.
    pub fn answer(
        &mut self,
        keycard_tok: &str,
        approval_id: &str,
        option_id: &str,
        if_user_seq: Option<u64>,
        decided_by: &str,
        now_ms: u64,
    ) -> Result<ApprovalReceipt, RelayError> {
        self.prune_expired(now_ms);

        // Idempotent replay check before consuming pending prompt.
        if let Some(existing) = self.receipts.get(approval_id).cloned() {
            self.authorize(keycard_tok, POWER_APPROVE, &existing.agent_id, None, now_ms)?;
            if existing.option_id == option_id {
                let mut replay = existing;
                replay.deduplicated = true;
                return Ok(replay);
            }
            return Err(RelayError::AlreadyResolved {
                approval_id: approval_id.to_string(),
                option_id: existing.option_id,
            });
        }

        let Some(prompt) = self.pending.get(approval_id).cloned() else {
            return Err(RelayError::NotFound(approval_id.to_string()));
        };
        if prompt.expires_at_ms.is_some_and(|exp| now_ms >= exp) {
            self.pending.remove(approval_id);
            return Err(RelayError::Expired(approval_id.to_string()));
        }

        self.authorize(
            keycard_tok,
            POWER_APPROVE,
            &prompt.agent_id,
            Some(&prompt.harness),
            now_ms,
        )?;

        if let Some(want) = if_user_seq {
            if want != self.user_seq {
                return Err(RelayError::StaleUserSeq {
                    expected: self.user_seq,
                    got: want,
                });
            }
        }

        self.pending.remove(approval_id);
        self.user_seq += 1;
        let receipt = ApprovalReceipt {
            approval_id: approval_id.to_string(),
            agent_id: prompt.agent_id,
            option_id: option_id.to_string(),
            decided_by: decided_by.to_string(),
            decided_at_ms: now_ms,
            user_seq: self.user_seq,
            deduplicated: false,
        };
        self.receipts
            .insert(approval_id.to_string(), receipt.clone());
        self.receipt_order.push_back(approval_id.to_string());
        while self.receipt_order.len() > MAX_APPROVAL_HISTORY {
            if let Some(old) = self.receipt_order.pop_front() {
                self.receipts.remove(&old);
            }
        }
        Ok(receipt)
    }

    fn prune_expired(&mut self, now_ms: u64) {
        self.pending
            .retain(|_, p| p.expires_at_ms.is_none_or(|exp| now_ms < exp));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use literate_seal::keycard::{mint, Grant};

    const SECRET: &str = "keeper-agent-relay-secret";
    const NOW: u64 = 1_765_500_000_000;

    fn grant(id: &str, scope: &str, powers: &str, exp: u64) -> Grant {
        Grant {
            id: id.to_string(),
            parent: String::new(),
            label: "mobile".to_string(),
            scope: scope.to_string(),
            powers: powers.to_string(),
            delegate: false,
            ttl: "24h".to_string(),
            exp,
            fx: String::new(),
            budget: 0,
            guard: String::new(),
            iat: NOW,
        }
    }

    fn sample_prompt(approval_id: &str) -> AgentApprovalPrompt {
        AgentApprovalPrompt {
            approval_id: approval_id.to_string(),
            agent_id: "ag-claude-1".to_string(),
            harness: "claude".to_string(),
            tool_name: "shell".to_string(),
            summary: "Run offline check suite".to_string(),
            locations: vec!["host/mac/src/agents_sock.rs".to_string()],
            options: vec![
                ApprovalChoice {
                    id: "allow_once".to_string(),
                    label: "Allow once".to_string(),
                    kind: "allow_once".to_string(),
                },
                ApprovalChoice {
                    id: "reject".to_string(),
                    label: "Reject".to_string(),
                    kind: "reject".to_string(),
                },
            ],
            user_seq: 0,
            expires_at_ms: Some(NOW + 60_000),
        }
    }

    // r[verify memex.agents.iroh-relay]
    #[test]
    fn keycard_scopes_gate_read_publish_and_approve() {
        let mut relay = AgentRelay::new();
        relay.set_keycard_secret(SECRET);
        let pub_tok = mint(
            SECRET,
            &grant("k-pub", "agent:*", "agent.steer", NOW + 60_000),
        )
        .expect("mint pub");
        let read_tok = mint(
            SECRET,
            &grant("k-rd", "agent:*", "agent.read", NOW + 60_000),
        )
        .expect("mint read");
        let approve_tok = mint(
            SECRET,
            &grant("k-ap", "agent:ag-claude-1", "agent.approve", NOW + 60_000),
        )
        .expect("mint approve");

        assert!(matches!(
            relay.publish(&read_tok, None, Some(sample_prompt("ask-1")), NOW),
            Err(RelayError::Forbidden { .. })
        ));
        let pushed = relay
            .publish(&pub_tok, None, Some(sample_prompt("ask-1")), NOW)
            .expect("publish");
        assert!(pushed.is_some());

        let (_, pending, seq) = relay.snapshot(&read_tok, None, NOW).expect("snapshot");
        assert_eq!(pending.len(), 1);
        assert_eq!(seq, 1);

        // Read-only Keycard cannot approve.
        assert!(matches!(
            relay.answer(&read_tok, "ask-1", "allow_once", Some(1), "ipad", NOW),
            Err(RelayError::Forbidden {
                power: POWER_APPROVE,
                ..
            })
        ));
        // Wrong if_user_seq fails without mutating state.
        assert!(matches!(
            relay.answer(&approve_tok, "ask-1", "allow_once", Some(99), "ipad", NOW),
            Err(RelayError::StaleUserSeq {
                expected: 1,
                got: 99
            })
        ));
        assert_eq!(relay.user_seq(), 1);

        // Matching approval succeeds and bumps user_seq.
        let r1 = relay
            .answer(&approve_tok, "ask-1", "allow_once", Some(1), "ipad", NOW)
            .expect("approve");
        assert!(!r1.deduplicated);
        assert_eq!(r1.user_seq, 2);

        // Duplicate same answer is idempotent and does not bump user_seq.
        let r2 = relay
            .answer(
                &approve_tok,
                "ask-1",
                "allow_once",
                Some(99),
                "glasses",
                NOW,
            )
            .expect("dedup replay");
        assert!(r2.deduplicated);
        assert_eq!(r2.user_seq, 2);

        // Conflicting answer after resolution is rejected.
        assert!(matches!(
            relay.answer(&approve_tok, "ask-1", "reject", Some(2), "android", NOW),
            Err(RelayError::AlreadyResolved { .. })
        ));
    }
}
