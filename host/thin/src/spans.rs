//! Opt-in sub-stage timing for one `/agent/issue` call.
//!
//! A caller that sends `"timing": true` beside `op` and `args` gets a
//! `timing` object beside `result`: the call's start as Unix
//! microseconds, its total, and one row per measured span. The rows are
//! recorded through a task-local, so `insert` and `Core::push` mark
//! their parts without new parameters, and a call outside a timed
//! request (a retry task, a test) records nothing.
//!
//! A span name is dotted: `push.keeper_ack` is a part of `push`. The
//! parts of a span need not add up to it; the gap is unmeasured work.
//! `*.lock` spans are waits for the core mutex, not work.

use serde_json::{json, Value};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Instant;

struct Spans {
    t0: Instant,
    rows: Vec<(&'static str, u128, u128)>,
}

tokio::task_local! {
    static SPANS: Arc<Mutex<Spans>>;
}

/// Record span `name` from `start` to now, if this task is timed.
pub fn mark(name: &'static str, start: Instant) {
    let end = Instant::now();
    let _ = SPANS.try_with(|s| {
        if let Ok(mut s) = s.lock() {
            let at = start.saturating_duration_since(s.t0).as_micros();
            s.rows.push((name, at, end.saturating_duration_since(start).as_micros()));
        }
    });
}

/// Run `f` with span recording on. Returns its output and the timing
/// object: `{start_unix_us, total_us, spans: [{name, at_us, us}]}`.
pub async fn timed<F: Future>(f: F) -> (F::Output, Value) {
    let unix_us = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros())
        .unwrap_or(0);
    let t0 = Instant::now();
    let cell = Arc::new(Mutex::new(Spans { t0, rows: Vec::new() }));
    let out = SPANS.scope(cell.clone(), f).await;
    let total = t0.elapsed().as_micros();
    let rows = cell.lock().map(|s| s.rows.clone()).unwrap_or_default();
    let spans: Vec<Value> = rows
        .into_iter()
        .map(|(name, at, us)| json!({"name": name, "at_us": at as u64, "us": us as u64}))
        .collect();
    (out, json!({"start_unix_us": unix_us as u64, "total_us": total as u64, "spans": spans}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn spans_record_inside_a_timed_call_and_nowhere_else() {
        mark("outside", Instant::now());
        let ((), t) = timed(async {
            let s = Instant::now();
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            mark("push.keeper_ack", s);
        })
        .await;
        let spans = t["spans"].as_array().unwrap();
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0]["name"], "push.keeper_ack");
        assert!(spans[0]["us"].as_u64().unwrap() >= 5_000);
        assert!(t["total_us"].as_u64().unwrap() >= spans[0]["us"].as_u64().unwrap());
    }
}
