//! Native standalone reactive coordinator store inside `memex-agentsd`.
//!
//! Unifies work items (`Needs you` optimistic-version queue), typed agent mail
//! (`worker_done`, `question`, `reply`, `handoff`, `escalation`), monotonic
//! reactive wakeups, and deterministic 5-field cron automation ticks so
//! `botd.lina` and mobile/desktop shells run end-to-end without an external orchestrator.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ext_adapter::{
    validate_item_update, AdapterError, AskQuestion, ExternalItem, ItemStatus, ItemTimelineEvent,
    ItemUpdateRequest,
};
use crate::guard::redact_secrets;

/// Typed error for native coordinator operations (zero sentinels).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum CoordinatorError {
    #[error("item {id} not found")]
    ItemNotFound { id: u64 },
    #[error("version conflict: expected {expected}, actual {actual}")]
    VersionConflict { expected: u64, actual: u64 },
    #[error("validation failed: {message}")]
    Validation { message: String },
    #[error("invalid cron expression '{expr}': {message}")]
    InvalidCron { expr: String, message: String },
}

impl From<AdapterError> for CoordinatorError {
    fn from(value: AdapterError) -> Self {
        match value {
            AdapterError::VersionConflict { expected, actual } => {
                Self::VersionConflict { expected, actual }
            }
            AdapterError::Validation { message } => Self::Validation { message },
            other => Self::Validation {
                message: other.to_string(),
            },
        }
    }
}

/// Typed mail record shared between workers, `memex-agentsd`, and `botd.lina`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailMessage {
    pub mail_id: String,
    pub kind: String,
    pub from_agent: String,
    pub to_agent: String,
    pub item_id: Option<u64>,
    pub subject: String,
    pub body: String,
    pub severity: String,
    pub outcome: Option<String>,
    pub ts_ms: u64,
}

/// Monotonic reactive wakeup consumed by `botd.lina` or desktop/mobile hosts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WakeupEvent {
    pub seq: u64,
    pub kind: String,
    pub agent_id: String,
    pub item_id: Option<u64>,
    pub summary: String,
    pub payload: Value,
    pub ts_ms: u64,
}

/// Registered 5-field cron automation job (`minute hour dom month dow`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CronJob {
    pub id: String,
    pub name: String,
    pub schedule: String,
    pub target_bot: String,
    pub prompt: String,
    pub enabled: bool,
    pub last_fired_minute: Option<i64>,
}

/// Calendar tuple passed into deterministic `tick_crons` evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CronClock {
    pub minute: u32,
    pub hour: u32,
    pub dom: u32,
    pub month: u32,
    pub dow: u32,
    pub epoch_minute: i64,
    pub now_ms: u64,
}

/// Outcome of recording a `worker_done` completion hook.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkerDoneResult {
    pub mail: MailMessage,
    pub wakeup: WakeupEvent,
    pub notify_event_kind: Option<String>,
}

/// Outcome of recording general typed mail (`question`, `reply`, `escalation`, etc.).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MailRecordResult {
    pub mail: MailMessage,
    pub wakeup: Option<WakeupEvent>,
    pub notify_event_kind: Option<String>,
}

/// Validate and evaluate one field of a 5-field cron expression (`*`, `*/n`,
/// `a`, `a-b`, `a,b`).
pub fn cron_field_matches(
    field: &str,
    value: u32,
    min: u32,
    max: u32,
) -> Result<bool, CoordinatorError> {
    let trimmed = field.trim();
    if trimmed.is_empty() {
        return Err(CoordinatorError::InvalidCron {
            expr: field.to_owned(),
            message: "empty cron field".into(),
        });
    }
    let mut matched = false;
    for part in trimmed.split(',') {
        let p = part.trim();
        if p == "*" {
            matched = true;
            continue;
        }
        if let Some(step_str) = p.strip_prefix("*/") {
            let step: u32 = step_str
                .parse()
                .map_err(|_| CoordinatorError::InvalidCron {
                    expr: field.to_owned(),
                    message: format!("invalid step '{step_str}'"),
                })?;
            if step == 0 {
                return Err(CoordinatorError::InvalidCron {
                    expr: field.to_owned(),
                    message: "cron step must be >= 1".into(),
                });
            }
            if value >= min && value <= max && (value - min) % step == 0 {
                matched = true;
            }
            continue;
        }
        if let Some((a_str, b_str)) = p.split_once('-') {
            let a: u32 = a_str.parse().map_err(|_| CoordinatorError::InvalidCron {
                expr: field.to_owned(),
                message: format!("invalid range start '{a_str}'"),
            })?;
            let b: u32 = b_str.parse().map_err(|_| CoordinatorError::InvalidCron {
                expr: field.to_owned(),
                message: format!("invalid range end '{b_str}'"),
            })?;
            if a < min || b > max || a > b {
                return Err(CoordinatorError::InvalidCron {
                    expr: field.to_owned(),
                    message: format!("range {a}-{b} out of bounds {min}..={max}"),
                });
            }
            if value >= a && value <= b {
                matched = true;
            }
            continue;
        }
        let exact: u32 = p.parse().map_err(|_| CoordinatorError::InvalidCron {
            expr: field.to_owned(),
            message: format!("invalid cron token '{p}'"),
        })?;
        if exact < min || exact > max {
            return Err(CoordinatorError::InvalidCron {
                expr: field.to_owned(),
                message: format!("value {exact} out of bounds {min}..={max}"),
            });
        }
        if value == exact {
            matched = true;
        }
    }
    Ok(matched)
}

/// Evaluate a standard 5-field cron schedule (`minute hour dom month dow`).
// r[impl agents.coordinator.reactive-loop]
pub fn cron_matches(expr: &str, clock: CronClock) -> Result<bool, CoordinatorError> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(CoordinatorError::InvalidCron {
            expr: expr.to_owned(),
            message: format!("expected 5 fields, got {}", fields.len()),
        });
    }
    Ok(cron_field_matches(fields[0], clock.minute, 0, 59)?
        && cron_field_matches(fields[1], clock.hour, 0, 23)?
        && cron_field_matches(fields[2], clock.dom, 1, 31)?
        && cron_field_matches(fields[3], clock.month, 1, 12)?
        && cron_field_matches(fields[4], clock.dow, 0, 6)?)
}

/// Validate a 5-field cron expression syntactically without relying on clock state.
pub fn validate_cron_expr(expr: &str) -> Result<(), CoordinatorError> {
    let probe = CronClock {
        minute: 0,
        hour: 0,
        dom: 1,
        month: 1,
        dow: 0,
        epoch_minute: 0,
        now_ms: 0,
    };
    let _ = cron_matches(expr, probe)?;
    Ok(())
}

/// In-daemon reactive coordinator state shared by Unix IPC, loopback HTTP/SSE,
/// Android iroh clients, and `botd.lina`.
#[derive(Debug, Default)]
pub struct CoordinatorStore {
    next_item_id: u64,
    next_wakeup_seq: u64,
    next_mail_seq: u64,
    next_cron_seq: u64,
    items: BTreeMap<u64, ExternalItem>,
    mail: Vec<MailMessage>,
    wakeups: Vec<WakeupEvent>,
    crons: BTreeMap<String, CronJob>,
}

impl CoordinatorStore {
    pub fn new() -> Self {
        Self {
            next_item_id: 1,
            next_wakeup_seq: 1,
            next_mail_seq: 1,
            next_cron_seq: 1,
            items: BTreeMap::new(),
            mail: Vec::new(),
            wakeups: Vec::new(),
            crons: BTreeMap::new(),
        }
    }

    /// Create a tracked work item (optionally starting in `NeedsYou` with asks).
    // r[impl agents.coordinator.reactive-loop]
    pub fn create_item(
        &mut self,
        bot_name: &str,
        title: &str,
        description: &str,
        status: ItemStatus,
        pending_asks: Vec<AskQuestion>,
        now_ms: u64,
    ) -> Result<ExternalItem, CoordinatorError> {
        let clean_title = redact_secrets(title.trim());
        if clean_title.is_empty() {
            return Err(CoordinatorError::Validation {
                message: "item title must not be empty".into(),
            });
        }
        let id = self.next_item_id;
        self.next_item_id += 1;
        let item = ExternalItem {
            id,
            version: 1,
            bot_name: if bot_name.trim().is_empty() {
                "coordinator".to_owned()
            } else {
                bot_name.trim().to_owned()
            },
            chat_id: Some("home".to_owned()),
            title: clean_title,
            description: redact_secrets(description),
            done_means: String::new(),
            status,
            waiting_note: None,
            updated_at_ms: now_ms,
            pending_asks,
            links: Vec::new(),
            attachments: Vec::new(),
            timeline: Vec::new(),
        };
        self.items.insert(id, item.clone());
        Ok(item)
    }

    pub fn list_items(&self, needs_you_only: bool) -> Vec<ExternalItem> {
        let mut out: Vec<ExternalItem> = self
            .items
            .values()
            .filter(|it| !needs_you_only || it.status == ItemStatus::NeedsYou)
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            let a_urgent = u8::from(a.status != ItemStatus::NeedsYou);
            let b_urgent = u8::from(b.status != ItemStatus::NeedsYou);
            a_urgent
                .cmp(&b_urgent)
                .then_with(|| b.updated_at_ms.cmp(&a.updated_at_ms))
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    /// Answer or update an item using optimistic `expected_version` locking.
    /// Answering a `NeedsYou` item clears its pending asks, transitions it to
    /// `InProgress` (unless another status is specified), increments `version`,
    /// and enqueues a `needs_you_reply` wakeup.
    // r[impl agents.coordinator.reactive-loop]
    pub fn reply_item(
        &mut self,
        req: &ItemUpdateRequest,
        now_ms: u64,
    ) -> Result<(ExternalItem, WakeupEvent), CoordinatorError> {
        validate_item_update(req)?;
        let Some(item) = self.items.get_mut(&req.id) else {
            return Err(CoordinatorError::ItemNotFound { id: req.id });
        };
        if item.version != req.expected_version {
            return Err(CoordinatorError::VersionConflict {
                expected: req.expected_version,
                actual: item.version,
            });
        }
        let next_status = req.status.unwrap_or_else(|| {
            if item.status == ItemStatus::NeedsYou {
                ItemStatus::InProgress
            } else {
                item.status
            }
        });
        item.status = next_status;
        item.version += 1;
        item.updated_at_ms = now_ms;
        if let Some(ref note) = req.waiting_note {
            item.waiting_note = Some(redact_secrets(note.trim()));
        }
        if next_status == ItemStatus::InProgress {
            item.pending_asks.clear();
        }
        let reply_body = req
            .comment
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(redact_secrets)
            .unwrap_or_else(|| {
                if !req.selected_options.is_empty() {
                    req.selected_options.join(", ")
                } else {
                    format!("status -> {next_status:?}")
                }
            });
        let ev_id = format!("ev-{}-{}", item.id, item.version);
        item.timeline.push(ItemTimelineEvent {
            event_id: ev_id,
            actor: "owner".to_owned(),
            kind: "reply".to_owned(),
            body: reply_body.clone(),
            ts_ms: now_ms,
            attachments: Vec::new(),
        });
        let updated = item.clone();

        let wakeup = self.push_wakeup(
            "needs_you_reply",
            &updated.bot_name,
            Some(updated.id),
            format!("Owner replied to item #{}: {}", updated.id, reply_body),
            json!({
                "item_id": updated.id,
                "version": updated.version,
                "status": updated.status,
                "reply": reply_body,
                "selected_options": req.selected_options,
            }),
            now_ms,
        );
        Ok((updated, wakeup))
    }

    /// Record a `worker_done` completion event and enqueue an immediate
    /// coordinator wakeup (plus `[HIGH]` escalation notice if outcome failed).
    // r[impl agents.coordinator.reactive-loop]
    pub fn record_worker_done(
        &mut self,
        agent_id: &str,
        item_id: Option<u64>,
        outcome: &str,
        summary: &str,
        now_ms: u64,
    ) -> Result<WorkerDoneResult, CoordinatorError> {
        let from = agent_id.trim();
        if from.is_empty() {
            return Err(CoordinatorError::Validation {
                message: "agent_id is required for worker_done".into(),
            });
        }
        let norm_outcome = outcome.trim().to_ascii_lowercase();
        if !matches!(norm_outcome.as_str(), "succeeded" | "failed" | "abandoned") {
            return Err(CoordinatorError::Validation {
                message: format!("invalid worker_done outcome '{outcome}'"),
            });
        }
        let safe_summary = redact_secrets(summary.trim());
        let severity = if norm_outcome == "succeeded" {
            "normal"
        } else {
            "high"
        };
        let mail_id = format!("mail-{}", self.next_mail_seq);
        self.next_mail_seq += 1;
        let mail = MailMessage {
            mail_id,
            kind: "worker_done".to_owned(),
            from_agent: from.to_owned(),
            to_agent: "coordinator".to_owned(),
            item_id,
            subject: if norm_outcome == "succeeded" {
                format!("worker_done: {from}")
            } else {
                format!("[HIGH] worker_done ({norm_outcome}): {from}")
            },
            body: safe_summary.clone(),
            severity: severity.to_owned(),
            outcome: Some(norm_outcome.clone()),
            ts_ms: now_ms,
        };
        self.mail.push(mail.clone());

        let wakeup = self.push_wakeup(
            "worker_done",
            from,
            item_id,
            format!("{from} finished ({norm_outcome}): {safe_summary}"),
            json!({
                "mail_id": mail.mail_id,
                "agent_id": from,
                "item_id": item_id,
                "outcome": norm_outcome,
                "summary": safe_summary,
            }),
            now_ms,
        );
        let notify_event_kind = if norm_outcome == "succeeded" {
            None
        } else {
            Some("escalation".to_owned())
        };
        Ok(WorkerDoneResult {
            mail,
            wakeup,
            notify_event_kind,
        })
    }

    /// Record typed coordinator mail (`question`, `reply`, `handoff`,
    /// `escalation`, `direct_reply`) with outbound secret redaction.
    #[allow(clippy::too_many_arguments)]
    pub fn record_mail(
        &mut self,
        kind: &str,
        from_agent: &str,
        to_agent: &str,
        item_id: Option<u64>,
        subject: &str,
        body: &str,
        severity: &str,
        now_ms: u64,
    ) -> Result<MailRecordResult, CoordinatorError> {
        let norm_kind = kind.trim().to_ascii_lowercase();
        if !matches!(
            norm_kind.as_str(),
            "question" | "reply" | "handoff" | "escalation" | "direct_reply" | "needs_you"
        ) {
            return Err(CoordinatorError::Validation {
                message: format!("unsupported mail kind '{kind}'"),
            });
        }
        let mail_id = format!("mail-{}", self.next_mail_seq);
        self.next_mail_seq += 1;
        let safe_subject = redact_secrets(subject.trim());
        let safe_body = redact_secrets(body.trim());
        let norm_sev = if severity.trim().is_empty() {
            if safe_subject.contains("[HIGH]") || safe_body.contains("[HIGH]") {
                "high".to_owned()
            } else {
                "normal".to_owned()
            }
        } else {
            severity.trim().to_ascii_lowercase()
        };
        let mail = MailMessage {
            mail_id: mail_id.clone(),
            kind: norm_kind.clone(),
            from_agent: from_agent.trim().to_owned(),
            to_agent: to_agent.trim().to_owned(),
            item_id,
            subject: safe_subject.clone(),
            body: safe_body.clone(),
            severity: norm_sev.clone(),
            outcome: None,
            ts_ms: now_ms,
        };
        self.mail.push(mail.clone());

        let wakeup = if matches!(
            norm_kind.as_str(),
            "question" | "escalation" | "handoff" | "needs_you" | "direct_reply"
        ) {
            Some(self.push_wakeup(
                &norm_kind,
                from_agent.trim(),
                item_id,
                format!("{safe_subject}: {safe_body}"),
                json!({
                    "mail_id": mail_id,
                    "kind": norm_kind,
                    "severity": norm_sev,
                    "subject": safe_subject,
                    "body": safe_body,
                    "item_id": item_id,
                }),
                now_ms,
            ))
        } else {
            None
        };

        let notify_event_kind = match norm_kind.as_str() {
            "needs_you" | "question" => Some("needs_you".to_owned()),
            "direct_reply" => Some("direct_reply".to_owned()),
            "escalation" if norm_sev == "high" => Some("escalation".to_owned()),
            _ => None,
        };

        Ok(MailRecordResult {
            mail,
            wakeup,
            notify_event_kind,
        })
    }

    /// Register a 5-field cron automation job (`minute hour dom month dow`).
    pub fn register_cron(
        &mut self,
        name: &str,
        schedule: &str,
        target_bot: &str,
        prompt: &str,
    ) -> Result<CronJob, CoordinatorError> {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return Err(CoordinatorError::Validation {
                message: "cron job name must not be empty".into(),
            });
        }
        validate_cron_expr(schedule)?;
        let id = format!("cron-{}", self.next_cron_seq);
        self.next_cron_seq += 1;
        let job = CronJob {
            id: id.clone(),
            name: clean_name.to_owned(),
            schedule: schedule.trim().to_owned(),
            target_bot: if target_bot.trim().is_empty() {
                "coordinator".to_owned()
            } else {
                target_bot.trim().to_owned()
            },
            prompt: redact_secrets(prompt.trim()),
            enabled: true,
            last_fired_minute: None,
        };
        self.crons.insert(id, job.clone());
        Ok(job)
    }

    pub fn list_crons(&self) -> Vec<CronJob> {
        self.crons.values().cloned().collect()
    }

    /// Evaluate all enabled cron jobs for `clock`, firing each matching job at
    /// most once per `clock.epoch_minute` and returning the enqueued wakeups.
    // r[impl agents.coordinator.reactive-loop]
    pub fn tick_crons(&mut self, clock: CronClock) -> Vec<WakeupEvent> {
        let matching_ids: Vec<String> = self
            .crons
            .values()
            .filter(|job| {
                job.enabled
                    && job.last_fired_minute != Some(clock.epoch_minute)
                    && cron_matches(&job.schedule, clock).unwrap_or(false)
            })
            .map(|job| job.id.clone())
            .collect();

        let mut fired = Vec::new();
        for id in matching_ids {
            if let Some(job) = self.crons.get_mut(&id) {
                job.last_fired_minute = Some(clock.epoch_minute);
                let job_snap = job.clone();
                let wakeup = self.push_wakeup(
                    "cron_fired",
                    &job_snap.target_bot,
                    None,
                    format!("Cron '{}' fired ({})", job_snap.name, job_snap.schedule),
                    json!({
                        "cron_id": job_snap.id,
                        "name": job_snap.name,
                        "schedule": job_snap.schedule,
                        "target_bot": job_snap.target_bot,
                        "prompt": job_snap.prompt,
                        "epoch_minute": clock.epoch_minute,
                    }),
                    clock.now_ms,
                );
                fired.push(wakeup);
            }
        }
        fired
    }

    pub fn wakeups_after(&self, after_seq: u64) -> Vec<WakeupEvent> {
        self.wakeups
            .iter()
            .filter(|w| w.seq > after_seq)
            .cloned()
            .collect()
    }

    pub fn mail_log(&self) -> &[MailMessage] {
        &self.mail
    }

    fn push_wakeup(
        &mut self,
        kind: &str,
        agent_id: &str,
        item_id: Option<u64>,
        summary: String,
        payload: Value,
        ts_ms: u64,
    ) -> WakeupEvent {
        let seq = self.next_wakeup_seq;
        self.next_wakeup_seq += 1;
        let ev = WakeupEvent {
            seq,
            kind: kind.to_owned(),
            agent_id: agent_id.to_owned(),
            item_id,
            summary,
            payload,
            ts_ms,
        };
        self.wakeups.push(ev.clone());
        ev
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext_adapter::AskOption;

    const NOW: u64 = 1_780_000_000_000;

    // r[verify agents.coordinator.reactive-loop]
    #[test]
    fn full_standalone_worker_done_needs_you_reply_and_cron_cycle() {
        let mut store = CoordinatorStore::new();

        // 1. Create a Needs-You item with an ask question.
        let item = store
            .create_item(
                "release-bot",
                "Approve production cutover",
                "Verify checks and approve.",
                ItemStatus::NeedsYou,
                vec![AskQuestion {
                    id: "q1".into(),
                    prompt: "Ship Android iroh cutover?".into(),
                    options: vec![
                        AskOption {
                            label: "Approve".into(),
                            detail: None,
                        },
                        AskOption {
                            label: "Hold".into(),
                            detail: None,
                        },
                    ],
                    recommended_index: Some(0),
                    multi_select: false,
                }],
                NOW,
            )
            .expect("create item");
        assert_eq!(item.version, 1);
        assert_eq!(store.list_items(true).len(), 1);

        // 2. Stale version reply fails closed with VersionConflict.
        let conflict = store.reply_item(
            &ItemUpdateRequest {
                id: item.id,
                expected_version: 99,
                status: None,
                comment: Some("Approve".into()),
                waiting_note: None,
                cancel_reason: None,
                selected_options: vec!["Approve".into()],
                attachments: Vec::new(),
            },
            NOW + 1_000,
        );
        assert_eq!(
            conflict,
            Err(CoordinatorError::VersionConflict {
                expected: 99,
                actual: 1
            })
        );

        // 3. Valid quick-reply transitions NeedsYou -> InProgress & enqueues wakeup.
        let (updated, reply_wakeup) = store
            .reply_item(
                &ItemUpdateRequest {
                    id: item.id,
                    expected_version: 1,
                    status: None,
                    comment: Some("Approved from Android Quick-Reply".into()),
                    waiting_note: None,
                    cancel_reason: None,
                    selected_options: vec!["Approve".into()],
                    attachments: Vec::new(),
                },
                NOW + 2_000,
            )
            .expect("reply");
        assert_eq!(updated.version, 2);
        assert_eq!(updated.status, ItemStatus::InProgress);
        assert!(updated.pending_asks.is_empty());
        assert_eq!(reply_wakeup.kind, "needs_you_reply");

        // 4. Worker emits worker_done -> reactive coordinator wakeup enqueued.
        let done = store
            .record_worker_done(
                "worker-android-1",
                Some(item.id),
                "succeeded",
                "All 3 commits verified cleanly.",
                NOW + 3_000,
            )
            .expect("worker_done");
        assert_eq!(done.wakeup.kind, "worker_done");
        assert!(done.notify_event_kind.is_none());

        // 5. Register 5-field cron and verify matching tick + same-minute dedup.
        let cron = store
            .register_cron(
                "watchdog-5m",
                "*/5 9 * * 1-5",
                "release-bot",
                "Check open items",
            )
            .expect("cron");
        assert_eq!(cron.schedule, "*/5 9 * * 1-5");
        assert!(store
            .register_cron("bad", "*/5 9 *", "bot", "invalid")
            .is_err());

        let clock_match = CronClock {
            minute: 15,
            hour: 9,
            dom: 21,
            month: 12,
            dow: 1,
            epoch_minute: 29_666_655,
            now_ms: NOW + 4_000,
        };
        let fired1 = store.tick_crons(clock_match);
        assert_eq!(fired1.len(), 1);
        assert_eq!(fired1[0].kind, "cron_fired");

        // Same minute never double-fires.
        assert!(store.tick_crons(clock_match).is_empty());

        // Non-matching minute does not fire.
        let clock_miss = CronClock {
            minute: 16,
            epoch_minute: 29_666_656,
            ..clock_match
        };
        assert!(store.tick_crons(clock_miss).is_empty());

        // Monotonic wakeups preserve full reactive trace: reply -> worker_done -> cron.
        let wakeups = store.wakeups_after(0);
        let kinds: Vec<&str> = wakeups.iter().map(|w| w.kind.as_str()).collect();
        assert_eq!(kinds, vec!["needs_you_reply", "worker_done", "cron_fired"]);
    }
}
