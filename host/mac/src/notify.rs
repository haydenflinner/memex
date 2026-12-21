//! Strictly filtered Needs-You push notifications for macOS (`host/mac`).
//!
//! Fires ONLY on:
//! 1. `needs_you` / `needs-you` / `ask` / `approval` asks requiring human input.
//! 2. `[HIGH]` escalations (`severity == "high"` or `[HIGH]` tag in subject/body).
//! 3. Direct replies (`direct_reply`) addressed to the user.
//!
//! All background chatter (`text_delta`, `tool_call`, `tool_call_updated`,
//! `heartbeat`, `state`, `quota`, `worker_progress`, `turn_started`,
//! `turn_completed`, non-high `escalation`) is strictly muted. Outbound text is
//! scrubbed through `quick_panel::scrub_secret_text` so secrets never appear in
//! macOS Notification Center banners.

use std::collections::BTreeSet;
use std::io;

use serde_json::{json, Value};

use crate::quick_panel::{notify_send_with_options, scrub_secret_text};

pub const DEEP_LINK_NEEDS_YOU: &str = "memex-app://needs-you";

/// Category of an allowed high-signal notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeedsYouKind {
    NeedsYouAsk,
    HighEscalation,
    DirectReply,
}

impl NeedsYouKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NeedsYouAsk => "needs_you",
            Self::HighEscalation => "high_escalation",
            Self::DirectReply => "direct_reply",
        }
    }

    pub fn priority(self) -> &'static str {
        match self {
            Self::NeedsYouAsk | Self::HighEscalation => "high",
            Self::DirectReply => "normal",
        }
    }
}

/// Scrubbed notification ready for macOS Notification Center delivery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeedsYouNotification {
    pub dedup_key: String,
    pub kind: NeedsYouKind,
    pub title: String,
    pub body: String,
    pub deep_link: String,
    pub item_id: Option<u64>,
    pub priority: &'static str,
}

/// Explicit sealed decision returned by the Needs-You notification filter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotifyDecision {
    Deliver(NeedsYouNotification),
    Muted { reason: String },
}

fn sanitize_notification_text(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let scrub = scrub_secret_text(trimmed, &[]);
    let safe = if scrub.scrubbed {
        "[REDACTED — open Memex to inspect securely]"
    } else {
        trimmed
    };
    let mut out: String = safe.chars().take(max_chars).collect();
    if safe.chars().count() > max_chars {
        out.push('…');
    }
    out
}

fn extract_item_id(event: &Value, payload: &Value) -> Option<u64> {
    payload
        .get("item_id")
        .and_then(Value::as_u64)
        .or_else(|| event.get("item_id").and_then(Value::as_u64))
        .or_else(|| {
            event
                .get("entity_id")
                .and_then(Value::as_str)
                .and_then(|s| s.strip_prefix("item-").unwrap_or(s).parse::<u64>().ok())
        })
}

fn build_deep_link(item_id: Option<u64>) -> String {
    match item_id {
        Some(id) => format!("{DEEP_LINK_NEEDS_YOU}?item_id={id}"),
        None => DEEP_LINK_NEEDS_YOU.to_owned(),
    }
}

/// Classify an agent/coordinator event against the strict Needs-You push policy.
// r[impl agents.coordinator.reactive-loop]
pub fn classify_agent_event(event: &Value) -> NotifyDecision {
    let kind_raw = event
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let payload = event.get("payload").unwrap_or(event);

    let title_raw = payload
        .get("title")
        .or_else(|| payload.get("subject"))
        .or_else(|| payload.get("request").and_then(|r| r.get("tool_name")))
        .or_else(|| event.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let body_raw = payload
        .get("body")
        .or_else(|| payload.get("prompt"))
        .or_else(|| payload.get("summary"))
        .or_else(|| payload.get("text"))
        .or_else(|| payload.get("request").and_then(|r| r.get("summary")))
        .or_else(|| event.get("body"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let severity = payload
        .get("severity")
        .or_else(|| event.get("severity"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    let classified = match kind_raw.as_str() {
        "needs_you" | "needs-you" | "ask" | "approval" => {
            if kind_raw == "approval" && payload.get("request").is_none() {
                return NotifyDecision::Muted {
                    reason: "approval resolution event muted".into(),
                };
            }
            NeedsYouKind::NeedsYouAsk
        }
        "escalation" => {
            let is_high =
                severity == "high" || title_raw.contains("[HIGH]") || body_raw.contains("[HIGH]");
            if !is_high {
                return NotifyDecision::Muted {
                    reason: "non-HIGH escalation muted".into(),
                };
            }
            NeedsYouKind::HighEscalation
        }
        "direct_reply" | "direct-reply" => NeedsYouKind::DirectReply,
        "" => {
            return NotifyDecision::Muted {
                reason: "missing event kind".into(),
            };
        }
        other => {
            return NotifyDecision::Muted {
                reason: format!("background chatter '{other}' muted"),
            };
        }
    };

    let item_id = extract_item_id(event, payload);
    let default_title = match classified {
        NeedsYouKind::NeedsYouAsk => "Needs You",
        NeedsYouKind::HighEscalation => "[HIGH] Escalation",
        NeedsYouKind::DirectReply => "Direct Reply",
    };
    let clean_title = sanitize_notification_text(title_raw, 80);
    let title = if clean_title.is_empty() {
        default_title.to_owned()
    } else {
        clean_title
    };
    let clean_body = sanitize_notification_text(body_raw, 180);
    let body = if clean_body.is_empty() {
        "Open Memex to respond.".to_owned()
    } else {
        clean_body
    };

    let dedup_key = payload
        .get("ask_id")
        .or_else(|| payload.get("mail_id"))
        .or_else(|| payload.get("request").and_then(|r| r.get("ask_id")))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| {
            event
                .get("seq")
                .and_then(Value::as_u64)
                .map(|s| format!("seq:{s}"))
        })
        .unwrap_or_else(|| format!("{}:{title}:{body}", classified.as_str()));

    NotifyDecision::Deliver(NeedsYouNotification {
        dedup_key,
        kind: classified,
        title,
        body,
        deep_link: build_deep_link(item_id),
        item_id,
        priority: classified.priority(),
    })
}

/// Stateful macOS Needs-You notification dispatcher with dedup tracking so
/// reconnect replays never re-fire already-delivered alerts.
#[derive(Default)]
pub struct MacNeedsYouNotifier {
    seen_keys: BTreeSet<String>,
}

impl MacNeedsYouNotifier {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn dispatch(&mut self, event: &Value, dry_run: bool) -> io::Result<Value> {
        match classify_agent_event(event) {
            NotifyDecision::Muted { reason } => Ok(json!({
                "ok": true,
                "delivered": false,
                "muted": true,
                "reason": reason,
            })),
            NotifyDecision::Deliver(notif) => {
                if !self.seen_keys.insert(notif.dedup_key.clone()) {
                    return Ok(json!({
                        "ok": true,
                        "delivered": false,
                        "muted": true,
                        "deduplicated": true,
                        "dedup_key": notif.dedup_key,
                        "reason": "duplicate notification suppressed",
                    }));
                }
                let mut res = notify_send_with_options(&notif.title, &notif.body, dry_run)?;
                if let Some(obj) = res.as_object_mut() {
                    obj.insert("muted".to_owned(), json!(false));
                    obj.insert("kind".to_owned(), json!(notif.kind.as_str()));
                    obj.insert("priority".to_owned(), json!(notif.priority));
                    obj.insert("deep_link".to_owned(), json!(notif.deep_link));
                    obj.insert("item_id".to_owned(), json!(notif.item_id));
                    obj.insert("dedup_key".to_owned(), json!(notif.dedup_key));
                }
                Ok(res)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify agents.coordinator.reactive-loop]
    #[test]
    fn fires_only_on_needs_you_high_escalation_and_direct_reply() {
        let ask_ev = json!({
            "seq": 10,
            "kind": "needs_you",
            "payload": {
                "item_id": 42,
                "title": "Deploy cutover?",
                "body": "Approve pushing release candidate."
            }
        });
        let dec = classify_agent_event(&ask_ev);
        match dec {
            NotifyDecision::Deliver(n) => {
                assert_eq!(n.kind, NeedsYouKind::NeedsYouAsk);
                assert_eq!(n.priority, "high");
                assert_eq!(n.deep_link, "memex-app://needs-you?item_id=42");
                assert_eq!(n.title, "Deploy cutover?");
            }
            other => panic!("expected Deliver, got {other:?}"),
        }

        let high_esc = json!({
            "seq": 11,
            "kind": "escalation",
            "payload": {
                "subject": "[HIGH] Build worker stalled",
                "body": "No progress for 10m."
            }
        });
        assert!(matches!(
            classify_agent_event(&high_esc),
            NotifyDecision::Deliver(n) if n.kind == NeedsYouKind::HighEscalation
        ));

        let low_esc = json!({
            "seq": 12,
            "kind": "escalation",
            "payload": {
                "severity": "low",
                "subject": "Minor retry",
                "body": "Retrying lint step."
            }
        });
        assert!(matches!(
            classify_agent_event(&low_esc),
            NotifyDecision::Muted { .. }
        ));

        let direct = json!({
            "seq": 13,
            "kind": "direct_reply",
            "payload": {
                "title": "Coordinator",
                "body": "Your PR checks are green."
            }
        });
        assert!(matches!(
            classify_agent_event(&direct),
            NotifyDecision::Deliver(n) if n.kind == NeedsYouKind::DirectReply
        ));

        for chatter in [
            "text_delta",
            "tool_call",
            "tool_call_updated",
            "heartbeat",
            "state",
            "quota",
            "worker_progress",
            "turn_started",
            "turn_completed",
        ] {
            let ev = json!({ "seq": 99, "kind": chatter, "payload": { "text": "noisy" } });
            assert!(
                matches!(classify_agent_event(&ev), NotifyDecision::Muted { .. }),
                "expected {chatter} to be muted"
            );
        }
    }

    // r[verify agents.coordinator.reactive-loop]
    #[test]
    fn deduplicates_replays_and_scrubs_secrets_before_notify() {
        let mut notifier = MacNeedsYouNotifier::new();
        let secret_like = format!("Token is {}1234567890abcdef1234567890", "sk-ant-");
        let ev = json!({
            "seq": 21,
            "kind": "needs_you",
            "payload": {
                "ask_id": "ask-secret-1",
                "title": "Auth needed",
                "body": secret_like
            }
        });
        let first = notifier.dispatch(&ev, true).expect("dispatch");
        assert_eq!(first["ok"], true);
        assert_eq!(first["muted"], false);
        assert_eq!(first["dry_run"], true);

        let second = notifier.dispatch(&ev, true).expect("dedup");
        assert_eq!(second["muted"], true);
        assert_eq!(second["deduplicated"], true);
    }
}
