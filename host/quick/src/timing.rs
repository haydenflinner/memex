use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Stages {
    pub typing_started_ms: Option<u128>,
    pub enter_pressed_ms: Option<u128>,
    pub journal_written_ms: Option<u128>,
    pub nina_insert_acknowledged_ms: Option<u128>,
    pub outbox_written_ms: Option<u128>,
    pub router_pickup_ms: Option<u128>,
    pub orca_send_acknowledged_ms: Option<u128>,
    pub preview_requested_ms: Option<u128>,
    pub user_visible_render_ms: Option<u128>,
    /// Measured parts of the stages above. A name is a path,
    /// `stage/part/subpart`; the parts of a span need not cover it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<Span>,
}

/// One measured interval inside a stage: start in Unix microseconds and
/// length in microseconds.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Span {
    pub name: String,
    pub start_us: u64,
    pub us: u64,
}

impl Stages {
    /// Record `name` from `start_us` to now.
    pub fn span_since(&mut self, name: &str, start_us: u64) {
        let us = now_us().saturating_sub(start_us);
        self.spans.push(Span { name: name.into(), start_us, us });
    }

    /// Fold a thin `timing` object (`{start_unix_us, total_us, spans}`)
    /// in under `prefix`: `push.keeper_ack` becomes `prefix/push/keeper_ack`.
    pub fn absorb_thin(&mut self, prefix: &str, timing: &serde_json::Value) {
        let Some(t0) = timing["start_unix_us"].as_u64() else { return };
        if let Some(total) = timing["total_us"].as_u64() {
            self.spans.push(Span { name: prefix.into(), start_us: t0, us: total });
        }
        for row in timing["spans"].as_array().into_iter().flatten() {
            let (Some(name), Some(at), Some(us)) = (row["name"].as_str(), row["at_us"].as_u64(), row["us"].as_u64())
            else { continue };
            self.spans.push(Span { name: format!("{prefix}/{}", name.replace('.', "/")), start_us: t0 + at, us });
        }
    }

    /// Spans the other copy holds that this one lacks, by name.
    pub fn merge_spans(&mut self, other: &[Span]) -> bool {
        let mut changed = false;
        for span in other {
            if !self.spans.iter().any(|s| s.name == span.name && s.start_us == span.start_us) {
                self.spans.push(span.clone());
                changed = true;
            }
        }
        changed
    }
}

pub fn now_us() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_micros() as u64
}

impl Stages {
    pub fn rows(&self) -> [(&'static str, Option<u128>); 9] {
        [("typing-started", self.typing_started_ms), ("enter-pressed", self.enter_pressed_ms),
         ("journal-written", self.journal_written_ms), ("nina-insert-acknowledged", self.nina_insert_acknowledged_ms),
         ("outbox-written", self.outbox_written_ms), ("router-pickup", self.router_pickup_ms),
         ("orca-send-acknowledged", self.orca_send_acknowledged_ms), ("preview-requested", self.preview_requested_ms),
         ("user-visible-render", self.user_visible_render_ms)]
    }

    pub fn table(&self) -> Vec<String> {
        let start = self.typing_started_ms.or(self.enter_pressed_ms);
        self.rows().into_iter().map(|(label, at)| match at {
            Some(at) => match start.and_then(|start| at.checked_sub(start)) {
                Some(delta) => format!("{label}: {at} (+{delta} ms)"),
                None => format!("{label}: {at} (clock order unknown)"),
            },
            None => format!("{label}: not measured / not reached"),
        }).collect()
    }
}

pub fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis()
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Trace {
    pub key: String,
    pub page: String,
    pub card: String,
    pub orca_target: Option<String>,
    #[serde(default)]
    pub stages: Stages,
}

impl Trace {
    pub fn mark_visible(&mut self, shown_target: &str, visible: bool) -> bool {
        if !visible || shown_target != format!("{}#{}", self.page, self.card) || self.stages.user_visible_render_ms.is_some() { return false; }
        self.stages.user_visible_render_ms = Some(now_ms());
        true
    }
}

pub fn key_time_ms(key: &str) -> Option<u128> {
    let id = uuid::Uuid::parse_str(key).ok()?;
    if id.get_version_num() != 7 { return None; }
    let (seconds, nanos) = id.get_timestamp()?.to_unix();
    Some(u128::from(seconds) * 1000 + u128::from(nanos) / 1_000_000)
}

pub fn path(queue: &Path) -> PathBuf { queue.with_file_name("quick-last-capture.json") }

pub fn load(path: &Path) -> Option<Trace> {
    let mut trace: Trace = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    uuid::Uuid::parse_str(&trace.key).ok()?;
    if let Ok(dir) = crate::orca_route::directory() { refresh_router(&mut trace, &dir); }
    Some(trace)
}

pub fn save(path: &Path, trace: &Trace) -> Result<(), String> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let temp = path.with_extension("tmp");
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600)
        .open(&temp).map_err(|e| e.to_string())?;
    file.write_all(&serde_json::to_vec(trace).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    std::fs::rename(temp, path).map_err(|e| e.to_string())
}

pub fn refresh_router(trace: &mut Trace, dir: &Path) -> bool {
    if trace.orca_target.is_none() || (trace.stages.orca_send_acknowledged_ms.is_some() && trace.stages.user_visible_render_ms.is_some()) { return false; }
    let pending = dir.join(format!("{}.json", trace.key));
    let sent = pending.with_extension("sent");
    #[derive(Deserialize)]
    struct Metadata { #[serde(default)] stages: Stages }
    let metadata = std::fs::read(if sent.exists() { sent } else { pending }).ok()
        .and_then(|bytes| serde_json::from_slice::<Metadata>(&bytes).ok());
    let before = trace.stages.clone();
    if let Some(metadata) = metadata {
        trace.stages.outbox_written_ms = trace.stages.outbox_written_ms.or(metadata.stages.outbox_written_ms);
        trace.stages.router_pickup_ms = trace.stages.router_pickup_ms.or(metadata.stages.router_pickup_ms);
        trace.stages.orca_send_acknowledged_ms = trace.stages.orca_send_acknowledged_ms.or(metadata.stages.orca_send_acknowledged_ms);
        trace.stages.preview_requested_ms = trace.stages.preview_requested_ms.or(metadata.stages.preview_requested_ms);
        trace.stages.user_visible_render_ms = trace.stages.user_visible_render_ms.or(metadata.stages.user_visible_render_ms);
        trace.stages.merge_spans(&metadata.stages.spans);
    }
    if let Some(visible) = std::fs::read(dir.join(format!("{}.visible", trace.key))).ok()
        .and_then(|bytes| serde_json::from_slice::<Stages>(&bytes).ok()) {
        trace.stages.preview_requested_ms = trace.stages.preview_requested_ms.or(visible.preview_requested_ms);
        trace.stages.user_visible_render_ms = trace.stages.user_visible_render_ms.or(visible.user_visible_render_ms);
    }
    before != trace.stages
}

pub fn print_latest() -> Result<(), String> {
    let home = std::env::var_os("HOME").map(PathBuf::from).ok_or("HOME is missing")?;
    let mut trace = load(&home.join(".nina/quick-last-capture.json"));
    #[derive(Deserialize)]
    struct Queue { captures: Vec<crate::QueuedCapture> }
    let pending = std::fs::read(home.join(".nina/quick-queue.json")).ok()
        .and_then(|bytes| serde_json::from_slice::<Queue>(&bytes).ok()).and_then(|mut q| q.captures.pop());
    let queued = pending.is_some();
    if let Some(pending) = pending {
        if trace.as_ref().is_none_or(|trace| trace.key != pending.idempotency_key) {
            trace = Some(Trace { key: pending.idempotency_key, page: pending.page.unwrap_or_else(|| "(not pinned)".into()),
                card: String::new(), orca_target: pending.orca_target, stages: pending.stages });
        }
    }
    let mut trace = trace.ok_or("no measured capture yet")?;
    if uuid::Uuid::parse_str(&trace.key).is_ok() {
        if let Ok(dir) = crate::orca_route::directory() { refresh_router(&mut trace, &dir); }
    }
    if std::env::args().any(|arg| arg == "--json") {
        let mut result = serde_json::to_value(&trace).map_err(|e| e.to_string())?;
        result["id_created_ms"] = serde_json::json!(key_time_ms(&trace.key));
        result["queued"] = serde_json::json!(queued);
        if trace.card.is_empty() { result["card"] = serde_json::Value::Null; }
        println!("{}", serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?);
    } else {
        println!("capture {}\n{}#{}\nid time: {:?} Unix ms", trace.key, trace.page, trace.card, key_time_ms(&trace.key));
        for row in trace.stages.table() { println!("{row}"); }
        let lag = trace.stages.user_visible_render_ms.zip(trace.stages.preview_requested_ms)
            .and_then(|(shown, requested)| shown.checked_sub(requested));
        println!("preview-request to visible-render: {lag:?} ms");
        let mut spans = trace.stages.spans.clone();
        spans.sort_by(|a, b| a.name.cmp(&b.name));
        for span in spans {
            let depth = span.name.matches('/').count();
            println!("{:width$}{} {:.1} ms", "", span.name.rsplit('/').next().unwrap_or(&span.name),
                span.us as f64 / 1000.0, width = depth * 2);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_keys_expose_time_without_rekeying_legacy_ids() {
        let keys: Vec<_> = (0..32).map(|_| uuid::Uuid::now_v7().to_string()).collect();
        assert!(keys.windows(2).all(|w| w[0] < w[1]));
        assert!(keys.iter().all(|key| key_time_ms(key).is_some()));
        assert!(key_time_ms(&uuid::Uuid::new_v4().to_string()).is_none());
    }

    #[test]
    fn only_the_exact_acknowledged_card_in_a_visible_frame_counts_once() {
        let mut trace = Trace { key: uuid::Uuid::now_v7().to_string(), page: "inbox".into(), card: "saved".into(),
            orca_target: None, stages: Stages::default() };
        assert!(!trace.mark_visible("inbox#old", true));
        assert!(!trace.mark_visible("inbox#saved", false));
        assert!(trace.stages.user_visible_render_ms.is_none());
        assert!(trace.mark_visible("inbox#saved", true));
        let first = trace.stages.user_visible_render_ms;
        assert!(!trace.mark_visible("inbox#saved", true));
        assert_eq!(trace.stages.user_visible_render_ms, first);
    }

    #[test]
    fn legacy_stages_stay_unknown_and_clock_reversal_is_not_a_latency() {
        let mut stages: Stages = serde_json::from_str("{}").unwrap();
        assert!(stages.rows().iter().all(|(_, at)| at.is_none()));
        stages.enter_pressed_ms = Some(200);
        stages.journal_written_ms = Some(190);
        assert!(stages.table()[2].contains("clock order unknown"));
        assert!(!stages.table()[2].contains("+0 ms"));
    }
}
