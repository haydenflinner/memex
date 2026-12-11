//! Publish each capture's stage clocks and measured spans to the Nina page
//! `capture-latency`, as rows of its `captures` data table.
//!
//! The router owns the finished notices (`<key>.sent`), so it publishes
//! after each drain. One row is one interval: a stage of the chain
//! (`nina-insert`) or a measured part of one (`nina-insert/http/thin/push`).
//! `start` is milliseconds after Enter, `dur` the interval's length in
//! milliseconds. A `<key>.published` sidecar lists the names already sent,
//! so the table stays append-only: a stage that settles later (the render
//! proof) adds its rows on a later pass. The page must exist; the router
//! never creates it (`tools/latency-page.mjs` plants it from the repo).
//! Rows carry timing metadata only, never capture text.

use crate::timing::Stages;
use serde_json::{json, Value};
use std::path::Path;

pub const PAGE: &str = "capture-latency";

/// The thin the router publishes through: `NINA_QUICK_PORT`, else Quick's
/// default port.
pub fn thin_port() -> u16 {
    std::env::var("NINA_QUICK_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(4464)
}
pub const TABLE: &str = "captures";

/// The stage intervals of the chain, in order, from the stage clocks.
pub fn stage_intervals(s: &Stages) -> Vec<(&'static str, Option<u128>, Option<u128>)> {
    vec![
        ("typing", s.typing_started_ms, s.enter_pressed_ms),
        ("journal", s.enter_pressed_ms, s.journal_written_ms),
        ("nina-insert", s.journal_written_ms, s.nina_insert_acknowledged_ms),
        ("outbox", s.nina_insert_acknowledged_ms, s.outbox_written_ms),
        ("router-pickup", s.outbox_written_ms, s.router_pickup_ms),
        ("orca-send", s.router_pickup_ms, s.orca_send_acknowledged_ms),
        ("render", s.preview_requested_ms, s.user_visible_render_ms),
    ]
}

/// `(name, csv row)` for every interval this capture has measured.
/// A reversed clock pair is not a latency and makes no row.
pub fn rows(key: &str, s: &Stages) -> Vec<(String, String)> {
    let Some(enter) = s.enter_pressed_ms else { return Vec::new() };
    let enter_us = enter as i128 * 1000;
    let ms = |us: i128| format!("{:.1}", us as f64 / 1000.0);
    let mut out = Vec::new();
    for (name, from, to) in stage_intervals(s) {
        if let (Some(from), Some(to)) = (from, to) {
            if to >= from {
                let start = from as i128 * 1000 - enter_us;
                out.push((name.to_string(), format!("{key},{name},{},{}", ms(start), ms((to - from) as i128 * 1000))));
            }
        }
    }
    for span in &s.spans {
        if span.name.contains(',') { continue; }
        let start = span.start_us as i128 - enter_us;
        out.push((span.name.clone(), format!("{key},{},{},{}", span.name, ms(start), ms(span.us as i128))));
    }
    out
}

/// The `captures` data card on the page, by its name line.
fn table_card(thin: &crate::bridge::Thin) -> Result<String, String> {
    let page = thin.op("readpage", json!({"page": PAGE, "mode": "full"}))?;
    page["cards"].as_array().into_iter().flatten()
        .find(|c| c["kind"] == "data" && c["text"].as_str().is_some_and(|t| t.lines().next().map(str::trim) == Some(TABLE)))
        .and_then(|c| c["id"].as_str().map(str::to_string))
        .ok_or_else(|| format!("page {PAGE} has no `{TABLE}` data card"))
}

/// Send the rows no earlier pass sent, for every finished notice in `dir`.
/// Returns how many rows were appended.
pub fn publish(dir: &Path, thin: &crate::bridge::Thin) -> Result<usize, String> {
    let mut pending = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("sent") { continue; }
        let Ok(notice) = serde_json::from_slice::<Value>(&std::fs::read(&path).map_err(|e| e.to_string())?) else { continue };
        let Some(key) = notice["key"].as_str().filter(|k| uuid::Uuid::parse_str(k).is_ok()) else { continue };
        let Ok(stages) = serde_json::from_value::<Stages>(notice["stages"].clone()) else { continue };
        let side = path.with_extension("published");
        let done: Vec<String> = std::fs::read(&side).ok()
            .and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let fresh: Vec<(String, String)> = rows(key, &stages).into_iter().filter(|(n, _)| !done.contains(n)).collect();
        if !fresh.is_empty() { pending.push((key.to_string(), side, done, fresh)); }
    }
    if pending.is_empty() { return Ok(0); }
    pending.sort_by(|a, b| a.0.cmp(&b.0));
    let card = table_card(thin)?;
    let mut sent = 0;
    for (_, side, mut done, fresh) in pending {
        let lines: Vec<&str> = fresh.iter().map(|(_, r)| r.as_str()).collect();
        thin.op("table_append", json!({"page": PAGE, "card": card, "rows": lines}))?;
        sent += lines.len();
        done.extend(fresh.into_iter().map(|(n, _)| n));
        std::fs::write(&side, serde_json::to_vec(&done).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timing::Span;

    #[test]
    fn rows_name_stages_and_spans_relative_to_enter() {
        let s = Stages {
            typing_started_ms: Some(1_000), enter_pressed_ms: Some(5_000), journal_written_ms: Some(5_002),
            nina_insert_acknowledged_ms: Some(6_000), outbox_written_ms: Some(5_990),
            spans: vec![Span { name: "nina-insert/http/thin/push/keeper_ack".into(), start_us: 5_100_000, us: 12_345 }],
            ..Default::default()
        };
        let rows = rows("k", &s);
        let names: Vec<&str> = rows.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["typing", "journal", "nina-insert", "nina-insert/http/thin/push/keeper_ack"]);
        assert_eq!(rows[0].1, "k,typing,-4000.0,4000.0");
        assert_eq!(rows[2].1, "k,nina-insert,2.0,998.0");
        assert_eq!(rows[3].1, "k,nina-insert/http/thin/push/keeper_ack,100.0,12.3");
        // the reversed outbox clock (5990 < 6000) is not a latency
        assert!(!names.contains(&"outbox"));
    }

    #[test]
    fn a_capture_without_enter_has_no_rows() {
        assert!(rows("k", &Stages::default()).is_empty());
    }
}
