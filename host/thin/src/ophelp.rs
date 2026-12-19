//! `help` + agent mode (🧾/agent-mode), the thin twin of
//! `host/web/src/app/agenthelp.ts` + `agentmode.ts`. Both embed the
//! one table `host/optable.json` (here via `include_str!`), so `help`
//! answers identically on a thin and a tab. The drift check that the
//! table names every dispatched op lives in ops.rs's tests.
// r[impl app.agent-help]
// r[impl app.agent-mode]

use serde_json::{json, Value};
use std::sync::OnceLock;

const TABLE_SRC: &str = include_str!("../../optable.json");

const AGENT_ROW_CAP: i64 = 40;
const AGENT_TEXT_CAP: usize = 4000;

/// Ops whose payload IS the content — compacting would corrupt it
/// (the same set `agentmode.ts` carries).
const FULL_OPS: &[&str] = &[
    "peek", "source", "export", "see", "flip", "record", "eval", "typeset", "check", "checksrc",
    "env", "live", "hash", "resource", "help", "undo", "redo",
];

fn table() -> &'static Value {
    static T: OnceLock<Value> = OnceLock::new();
    T.get_or_init(|| serde_json::from_str(TABLE_SRC).expect("optable.json parses"))
}

fn specs() -> &'static [Value] {
    table()["ops"].as_array().expect("optable ops")
}

fn find_spec(name: &str) -> Option<&'static Value> {
    let low = name.to_lowercase();
    specs().iter().find(|o| {
        o["op"].as_str() == Some(low.as_str())
            || o["also"]
                .as_array()
                .is_some_and(|als| als.iter().any(|a| a.as_str() == Some(low.as_str())))
    })
}

/// A request's arguments in their canonical names, from the op's
/// `params` and `defaults` in the table: each canonical name missing
/// from the request takes the first of its aliases that is present, the
/// alias keys go, and a default fills what is still missing. The browser
/// runs the same rule (`normalizeArgs`, app/agenthelp.ts), and both read
/// one fixture in their tests, so alias precedence cannot drift.
// r[impl app.agent-args]
pub fn normalize_args(op: &str, a: &Value) -> Value {
    let Some(spec) = find_spec(op) else {
        return a.clone();
    };
    let Value::Object(map) = a else {
        return a.clone();
    };
    let mut out = map.clone();
    let present = |m: &serde_json::Map<String, Value>, k: &str| m.get(k).is_some_and(|v| !v.is_null());
    if let Some(params) = spec["params"].as_object() {
        for (canon, aliases) in params {
            let aliases: Vec<&str> = aliases
                .as_array()
                .map(|v| v.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            if !present(&out, canon) {
                if let Some(v) = aliases.iter().find(|al| present(&out, al)).and_then(|al| out.get(*al).cloned()) {
                    out.insert(canon.clone(), v);
                }
            }
            for al in aliases {
                out.remove(al);
            }
        }
    }
    if let Some(defaults) = spec["defaults"].as_object() {
        for (k, v) in defaults {
            if !present(&out, k) {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(out)
}

/// Every name the surface answers to (ops + aliases).
fn op_names() -> Vec<&'static str> {
    let mut out = Vec::new();
    for o in specs() {
        if let Some(n) = o["op"].as_str() {
            out.push(n);
        }
        if let Some(als) = o["also"].as_array() {
            out.extend(als.iter().filter_map(Value::as_str));
        }
    }
    out
}

fn edit_dist(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i];
        for j in 1..=b.len() {
            cur.push(
                (prev[j] + 1)
                    .min(cur[j - 1] + 1)
                    .min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1])),
            );
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Up to `n` op names closest to a misspelling (prefix > substring >
/// edit distance) — the same scoring `agenthelp.ts` runs.
pub fn closest_ops(name: &str, n: usize) -> Vec<String> {
    let low = name.to_lowercase();
    let mut scored: Vec<(i64, &str)> = op_names()
        .into_iter()
        .map(|op| {
            let s: i64 = if op == low {
                -2
            } else if op.starts_with(&low) || low.starts_with(op) {
                -1
            } else if op.contains(&low) || low.contains(op) {
                0
            } else {
                edit_dist(&low, op) as i64
            };
            (s, op)
        })
        .filter(|(s, _)| *s <= 2 || *s <= (low.chars().count().saturating_sub(1)) as i64)
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    scored
        .into_iter()
        .take(n)
        .map(|(_, o)| o.to_string())
        .collect()
}

/// True at level `n`: the op was added at or before it and not yet removed.
fn live_at(o: &Value, n: i64) -> bool {
    o["level"].as_i64().unwrap_or(0) <= n
        && o["removed"].as_i64().is_none_or(|r| r > n)
}

/// The stamps `help` reports on a row or entry (🧾/op-levels).
fn insert_stamps(o: &mut serde_json::Map<String, Value>, spec: &Value) {
    for k in ["level", "deprecated", "removed"] {
        if let Some(v) = spec.get(k) {
            o.insert(k.into(), v.clone());
        }
    }
}

/// `help` — no `op` lists every op; `op:<name>` the full entry.
/// `level:<n>` narrows the list to the surface a level-n body sees.
pub fn help_op(a: &Value) -> Result<Value, String> {
    let want = a
        .get("op")
        .or_else(|| a.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let lvl = a
        .get("level")
        .and_then(Value::as_i64)
        .unwrap_or_else(|| table()["level"].as_i64().unwrap_or(0));
    if want.is_empty() {
        let ops: Vec<Value> = specs()
            .iter()
            .filter(|o| live_at(o, lvl))
            .map(|o| {
                let mut row = json!({
                    "op": o["op"], "args": o["args"], "returns": o["returns"],
                    "eg": o["eg"], "bodies": o["bodies"],
                });
                insert_stamps(row.as_object_mut().unwrap(), o);
                row
            })
            .collect();
        return Ok(json!({
            "level": table()["level"],
            "atLevel": lvl,
            "agentMode": table()["agentMode"],
            "paging": table()["paging"],
            "ops": ops,
            "hint": "help {op:\"<name>\"} the full entry with refusal wordings; mode:\"full\" on any call for un-cut output",
        }));
    }
    let spec = find_spec(&want).ok_or_else(|| {
        let near = closest_ops(&want, 3);
        format!(
            "no op '{want}'{}; help lists every op",
            if near.is_empty() {
                String::new()
            } else {
                format!(" — closest: {}", near.join(", "))
            }
        )
    })?;
    let mut out = json!({
        "op": spec["op"],
        "also": spec["also"].as_array().cloned().unwrap_or_default(),
        "what": spec["what"],
        "args": spec["args"],
        "returns": spec["returns"],
        "eg": {"op": spec["op"], "args": spec["eg"]},
        "bodies": spec["bodies"],
    });
    let o = out.as_object_mut().unwrap();
    insert_stamps(o, spec);
    if let Some(r) = spec.get("refusal") {
        o.insert("otherBody".into(), r.clone());
    }
    if let Some(r) = spec.get("refusals") {
        o.insert("refusals".into(), r.clone());
    }
    if let Some(n) = spec.get("notes") {
        o.insert("notes".into(), n.clone());
    }
    if let Some(s) = spec.get("subs") {
        o.insert("subs".into(), s.clone());
    }
    Ok(out)
}

/// A request's own level (`a.level`, defaulting to the table's) gates
/// the ops it may call — a downlevel caller sees only its level's ops.
/// Answers the refusal string, or None when the call may proceed.
// r[impl app.op-levels]
pub fn level_gate(op: &str, a: &Value) -> Option<String> {
    let lvl = a.get("level").and_then(Value::as_i64)?;
    let spec = find_spec(&op.to_lowercase())?;
    if let Some(r) = spec["removed"].as_i64() {
        if lvl >= r {
            return Some(format!("op '{}' was removed at level {r}", spec["op"].as_str().unwrap_or(op)));
        }
    }
    let l = spec["level"].as_i64().unwrap_or(0);
    if l > lvl {
        return Some(format!(
            "op '{}' is level {l} — a level-{lvl} request cannot call it",
            spec["op"].as_str().unwrap_or(op)
        ));
    }
    None
}

/// The P-037 unknown-op error: name what it might have meant — or which
/// body serves it — and point at `help`.
// r[impl app.agent-op-unknown]
pub fn unknown_op_error(op: &str) -> String {
    if let Some(spec) = find_spec(op) {
        if let Some(r) = spec["removed"].as_i64() {
            return format!("op '{}' was removed at level {r}", spec["op"].as_str().unwrap_or(op));
        }
        match spec["bodies"].as_str() {
            Some("browser") => {
                if op.starts_with("tweak_") || op.starts_with("prof_") {
                    if let Some(reason) = spec["refusal"].as_str() {
                        return reason.to_owned();
                    }
                }
                return format!("unknown op '{op}' — a browser tab serves it (a thin does not); help {{op:\"{}\"}} for its args", spec["op"].as_str().unwrap_or(op));
            }
            Some("thin") => {
                return format!("unknown op '{op}' — a thin serves it (the browser does not); help {{op:\"{}\"}} for its args", spec["op"].as_str().unwrap_or(op));
            }
            _ => {}
        }
    }
    let near = closest_ops(op, 3);
    format!(
        "unknown op '{op}'{}; `help` lists every op",
        if near.is_empty() {
            String::new()
        } else {
            format!(" — closest: {}", near.join(", "))
        }
    )
}

/// True when the request asked for compact output: an envelope `by`
/// (injected as `__by`) or `mode:"agent"`; `mode:"full"` opts out.
pub fn agent_mode(a: &Value) -> bool {
    if a.get("mode").and_then(Value::as_str) == Some("full") {
        return false;
    }
    a.get("mode").and_then(Value::as_str) == Some("agent")
        || a.get("__by").and_then(Value::as_str).is_some()
}

fn head_row(c: &Value, i: usize) -> Value {
    let text = c["text"].as_str().unwrap_or("");
    let id = c["id"].as_str().unwrap_or("");
    let id8: String = id.chars().take(8).collect();
    json!({
        "index": c["index"].as_i64().unwrap_or(i as i64),
        "id": id8,
        "kind": c["kind"],
        "head": super::ops::card_head(text).0,
        "status": super::ops::card_status(text),
    })
}

fn is_card(v: &Value) -> bool {
    v["id"].is_string() && v["kind"].is_string() && v["text"].is_string()
}

fn cursor_for(op: &str, row: &Value) -> Option<(&'static str, Value)> {
    match op {
        "readpage" | "read_page" | "read" => row["id"]
            .as_str()
            .map(|id| ("after", Value::String(id.to_string()))),
        "inbox" => row["at"].as_i64().map(|at| ("since", json!(at))),
        _ => None,
    }
}

fn clamp_limit(a: &Value) -> usize {
    a.get("limit")
        .and_then(Value::as_i64)
        .map(|n| n.clamp(1, 500) as usize)
        .unwrap_or(AGENT_ROW_CAP as usize)
}

/// Compact an op's result in agent mode — the twin of
/// `compactResult` in `agentmode.ts`.
pub fn compact(op: &str, res: &mut Value, a: &Value) {
    if !agent_mode(a) || FULL_OPS.contains(&op) || !res.is_object() && !res.is_array() {
        return;
    }
    let mut mores: Vec<String> = Vec::new();
    walk(op, res, a, &mut mores);
    if !mores.is_empty() {
        let line = mores.join("; ");
        if let Some(o) = res.as_object_mut() {
            o.insert("more".into(), Value::String(line));
        } else if let Value::Array(rows) = res.clone() {
            *res = json!({"rows": rows, "more": line});
        }
    }
}

fn walk(op: &str, v: &mut Value, a: &Value, mores: &mut Vec<String>) {
    match v {
        Value::String(s) => {
            if s.len() > AGENT_TEXT_CAP {
                let keep = s
                    .char_indices()
                    .nth(AGENT_TEXT_CAP)
                    .map(|(i, _)| i)
                    .unwrap_or(s.len());
                *s = format!(
                    "{}…[+{} chars — mode:\"full\" returns all]",
                    &s[..keep],
                    s.len() - keep
                );
            }
        }
        Value::Array(items) => {
            let cardish = !items.is_empty() && items.iter().all(is_card);
            let mut rows: Vec<Value> = if cardish {
                items
                    .iter()
                    .enumerate()
                    .map(|(i, c)| head_row(c, i))
                    .collect()
            } else {
                items
                    .iter_mut()
                    .map(|x| {
                        walk(op, x, a, mores);
                        x.clone()
                    })
                    .collect()
            };
            let limit = clamp_limit(a);
            if rows.len() > limit {
                let left = rows.split_off(limit);
                let cur = cursor_for(op, rows.last().unwrap_or(&Value::Null));
                mores.push(match cur {
                    Some((arg, val)) => {
                        format!(
                        "{} more {} — same call with {}:{} (limit {}; mode:\"full\" returns all)",
                        left.len(), if cardish { "cards" } else { "rows" }, arg, val, limit
                    )
                    }
                    None => format!(
                        "{} more {} — pass a larger `limit` or mode:\"full\"",
                        left.len(),
                        if cardish { "cards" } else { "rows" }
                    ),
                });
            }
            *items = rows;
        }
        Value::Object(map) => {
            let has_cards = map.get("cards").is_some_and(Value::is_array);
            if has_cards {
                // A cards-bearing result never carries the page source
                // in agent mode (same drop fields:"head" makes).
                for k in ["own", "canonical", "ink"] {
                    map.remove(k);
                }
            }
            for (_, x) in map.iter_mut() {
                walk(op, x, a, mores);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The browser's `normalizeArgsWith` (web/src/opargs.ts) reads the
    /// same fixture, so alias precedence and defaults agree.
    // r[verify app.agent-args]
    #[test]
    fn normalize_args_matches_the_shared_fixture() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/test/fixtures/op-args-twin.json");
        let fx: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let cases = fx["cases"].as_array().unwrap();
        assert!(cases.len() >= 20);
        for c in cases {
            let op = c["op"].as_str().unwrap();
            let got = normalize_args(op, &c["args"]);
            assert_eq!(got, c["want"], "{op} {}", c["args"]);
        }
    }
}
