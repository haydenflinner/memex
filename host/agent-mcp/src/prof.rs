//! The profile tools: `memex_prof_query` and `memex_prof_diff`.
//!
//! A profile trace is the `prof-kit` stream: a prelude, then records of
//! a tag, a byte length and a payload. The live stream and the file are
//! the same bytes, so a file that a crash cut short reads to its last
//! whole record. The codec and the text queries are Lina, in
//! `host/web/memex/prof-kit.lina`; the tab runs them (`app/prof.lina`).
//!
//! This module works at the bridge's edge. It checks a call's arguments
//! before the call reaches the tab, so a bad query kind, sort, count or
//! trace fails at once with the reason. It also shapes the tab's answer:
//! the first line of the text is the finding, and the bridge copies it
//! to `finding` so an agent can read it without the tables. The name
//! lists below are held equal to the kit's own lists by
//! `the_lists_match_the_lina_kit`.
//!
//! The design follows Makepad's `libs/prof_stream` (its `ask` engine and
//! its text answers), `libs/gpu_trace` and `libs/prof_view` (Makepad
//! B.V., MIT License).
// r[impl prof.agent-tools]

use serde_json::{json, Value};

/// The query kinds (`QUERY_KINDS` in the kit).
pub const KINDS: &[&str] = &["frames", "hitches", "top", "jit", "util", "timeline"];

/// The app ops the tools route to (`PROF_OPS` in the kit).
pub const OPS: &[&str] = &["prof_query", "prof_diff"];

/// The built-in traces (`SAMPLE_TRACES` in the kit).
pub const TRACES: &[&str] = &["sample", "sample-base"];

/// How `top` sorts.
pub const SORTS: &[&str] = &["self", "total"];

/// The categories `top` can keep (`SPAN_CATS` in the kit, and `shader`).
pub const CATS: &[&str] = &["cpu", "vm", "gpu", "pass", "owner", "shader"];

/// The longest base64 trace the bridge sends on: 8 MiB of text.
pub const MAX_B64: usize = 8 << 20;
/// The most rows an answer shows.
pub const MAX_ROWS: u64 = 100;
/// The widest sparkline or timeline.
pub const MAX_WIDTH: u64 = 200;
/// The longest time argument, in ms (an hour).
pub const MAX_MS: f64 = 3_600_000.0;

/// The two tools' MCP entries.
pub fn tools() -> Vec<Value> {
    let page = json!({ "type": "string", "description": "the page by name; the tab opens it first. Default: the open page" });
    let trace = json!({ "type": "string", "enum": TRACES, "description": "a built-in trace: sample (a game with three hitches) or sample-base (the same game without them)" });
    let b64 = json!({ "type": "string", "description": "a whole .mxpf trace file in base64, instead of a built-in trace" });
    let cut = json!({ "type": "integer", "minimum": 0, "description": "read only the first N bytes, as a crash at byte N leaves them" });
    let n = json!({ "type": "integer", "minimum": 1, "maximum": MAX_ROWS, "description": "rows to show (default 8)" });
    vec![
        json!({
            "name": "memex_prof_query",
            "description": "Ask a profile trace one question and get a compact text answer: the finding on line 1, a Markdown table with units in its header, then `more:` with the next queries. `frames`: p50/p95/max and a sparkline. `hitches`: frames over `ms` (default twice the median, at least 25 ms) and what cost each one. `top`: hot spans, GPU passes and shaders by self or total time. `jit`: compiles by tier, tier-ups, deopts and compile time. `util`: busy, wait and idle time per lane. `timeline`: one text row per lane. A trace cut by a crash reads to its last whole record; `status` says how many bytes it dropped and how many unknown records it skipped.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": KINDS, "description": "the question (default frames)" },
                    "trace": trace.clone(),
                    "mxpf_b64": b64.clone(),
                    "cut": cut.clone(),
                    "ms": { "type": "number", "exclusiveMinimum": 0, "description": "hitches: the threshold in ms" },
                    "by": { "type": "string", "enum": SORTS, "description": "top: sort by self (default) or total time" },
                    "cat": { "type": "string", "enum": CATS, "description": "top: only this category" },
                    "from": { "type": "number", "minimum": 0, "description": "timeline: start, in ms from the first record" },
                    "to": { "type": "number", "exclusiveMinimum": 0, "description": "timeline: end, in ms from the first record" },
                    "width": { "type": "integer", "minimum": 10, "maximum": MAX_WIDTH, "description": "frames and timeline: columns (default 60)" },
                    "n": n.clone(),
                    "page": page.clone(),
                },
            },
            "annotations": { "readOnlyHint": true },
        }),
        json!({
            "name": "memex_prof_diff",
            "description": "Compare a baseline trace with a candidate. Line 1 is the verdict (regression, improvement or no change) with p95, hitches and deopts; then a table of p50, p95, max, hitches, JIT compile time and deopts with signed changes; then the spans whose self time per frame moved most. Default: sample-base against sample.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "base_trace": trace.clone(),
                    "base_b64": b64.clone(),
                    "cand_trace": trace,
                    "cand_b64": b64,
                    "n": n,
                    "page": page,
                },
            },
            "annotations": { "readOnlyHint": true },
        }),
    ]
}

/// Is `name` a profile tool of this module?
pub fn is_prof_tool(name: &str) -> bool {
    matches!(name, "memex_prof_query" | "memex_prof_diff")
}

/// The op a tool routes to.
pub fn op_of(name: &str) -> Option<&'static str> {
    let short = name.strip_prefix("memex_")?;
    OPS.iter().copied().find(|op| *op == short)
}

fn text_arg(a: &Value, key: &str) -> Result<Option<String>, String> {
    match a.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim().to_string())),
        Some(v) => Err(format!("{key}: a string (got {v})")),
    }
}

/// A name from `names`, lower-cased; `what` names the list in the error.
fn pick(a: &Value, key: &str, names: &[&str]) -> Result<Option<String>, String> {
    match text_arg(a, key)? {
        None => Ok(None),
        Some(v) => {
            let v = v.to_ascii_lowercase();
            if names.contains(&v.as_str()) {
                Ok(Some(v))
            } else {
                Err(format!("{key}: {} (got {})", names.join("|"), json!(v)))
            }
        }
    }
}

/// A whole number in `lo..=hi`, when sent.
fn count(a: &Value, key: &str, lo: u64, hi: u64) -> Result<Option<u64>, String> {
    match a.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .filter(|n| (lo..=hi).contains(n))
            .map(Some)
            .ok_or_else(|| format!("{key}: a whole number from {lo} to {hi} (got {v})")),
    }
}

/// A time in ms, when sent: a number, more than 0 unless `zero` allows it.
fn millis(a: &Value, key: &str, zero: bool) -> Result<Option<f64>, String> {
    match a.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            let ok = v
                .as_f64()
                .filter(|x| x.is_finite() && *x <= MAX_MS && (*x > 0.0 || (zero && *x == 0.0)));
            ok.map(Some).ok_or_else(|| {
                let floor = if zero { "from 0" } else { "above 0" };
                format!("{key}: a time in ms {floor} to {MAX_MS} (got {v})")
            })
        }
    }
}

/// Is `s` base64 text: the 64 letters, `=` at the end, and line breaks?
pub fn is_b64(s: &str) -> bool {
    let body = s.trim_end_matches(['=', '\n', '\r']);
    !body.is_empty()
        && body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'\n' | b'\r'))
}

/// One trace source: a built-in name or base64 bytes, not both.
fn source(
    a: &Value,
    trace_key: &str,
    b64_key: &str,
    out: &mut serde_json::Map<String, Value>,
) -> Result<(), String> {
    let name = pick(a, trace_key, TRACES)?;
    let bytes = text_arg(a, b64_key)?;
    match (name, bytes) {
        (Some(_), Some(_)) => Err(format!("send {trace_key} or {b64_key}, not both")),
        (Some(n), None) => {
            out.insert(trace_key.into(), json!(n));
            Ok(())
        }
        (None, Some(b)) => {
            if b.len() > MAX_B64 {
                return Err(format!(
                    "{b64_key} is {} bytes; the most is {MAX_B64}",
                    b.len()
                ));
            }
            if !is_b64(&b) {
                return Err(format!("{b64_key}: base64 text of a .mxpf file"));
            }
            out.insert(b64_key.into(), json!(b));
            Ok(())
        }
        (None, None) => Ok(()),
    }
}

fn place(a: &Value, out: &mut serde_json::Map<String, Value>) -> Result<(), String> {
    if let Some(v) = text_arg(a, "page")? {
        if !v.is_empty() {
            out.insert("page".into(), json!(v));
        }
    }
    Ok(())
}

/// `memex_prof_query` → the app's `prof_query` args.
// r[impl prof.query]
pub fn query_args(a: &Value) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    let kind = pick(a, "kind", KINDS)?.unwrap_or_else(|| "frames".into());
    out.insert("kind".into(), json!(kind));
    source(a, "trace", "mxpf_b64", &mut out)?;
    if let Some(c) = count(a, "cut", 0, u64::from(u32::MAX))? {
        out.insert("cut".into(), json!(c));
    }
    if let Some(ms) = millis(a, "ms", false)? {
        out.insert("ms".into(), json!(ms));
    }
    if let Some(by) = pick(a, "by", SORTS)? {
        out.insert("by".into(), json!(by));
    }
    if let Some(cat) = pick(a, "cat", CATS)? {
        out.insert("cat".into(), json!(cat));
    }
    let from = millis(a, "from", true)?;
    let to = millis(a, "to", false)?;
    if let (Some(f), Some(t)) = (from, to) {
        if t <= f {
            return Err(format!("to: after from (got from {f}, to {t})"));
        }
    }
    if let Some(f) = from {
        out.insert("from".into(), json!(f));
    }
    if let Some(t) = to {
        out.insert("to".into(), json!(t));
    }
    if let Some(w) = count(a, "width", 10, MAX_WIDTH)? {
        out.insert("width".into(), json!(w));
    }
    if let Some(n) = count(a, "n", 1, MAX_ROWS)? {
        out.insert("n".into(), json!(n));
    }
    place(a, &mut out)?;
    Ok(Value::Object(out))
}

/// `memex_prof_diff` → the app's `prof_diff` args.
// r[impl prof.diff]
pub fn diff_args(a: &Value) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    source(a, "base_trace", "base_b64", &mut out)?;
    source(a, "cand_trace", "cand_b64", &mut out)?;
    if let Some(n) = count(a, "n", 1, MAX_ROWS)? {
        out.insert("n".into(), json!(n));
    }
    place(a, &mut out)?;
    Ok(Value::Object(out))
}

/// The tab's answer as the tool returns it. An answer with `text` gets
/// `finding`, its first line. The answer itself is kept whole.
pub fn shape(_tool: &str, mut answer: Value) -> Value {
    if !answer.is_object() {
        return answer;
    }
    let first = answer
        .get("text")
        .and_then(Value::as_str)
        .map(|t| t.lines().next().unwrap_or("").to_string());
    if let Some(f) = first {
        answer["finding"] = json!(f);
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The quoted strings in `src` between `start` and the next `end`.
    fn quoted_between(src: &str, start: &str, end: &str) -> Vec<String> {
        let at = src
            .find(start)
            .unwrap_or_else(|| panic!("the kit has no `{start}`"));
        let body = &src[at + start.len()..];
        let body = &body[..body
            .find(end)
            .unwrap_or_else(|| panic!("`{start}` has no `{end}`"))];
        body.split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_string)
            .collect()
    }

    fn kit() -> String {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/memex/prof-kit.lina");
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"))
    }

    // The bridge checks names against the kit's own lists, read from the
    // kit's source, so a query kind or trace added there cannot be
    // refused here.
    // r[verify prof.agent-tools]
    #[test]
    fn the_lists_match_the_lina_kit() {
        let src = kit();
        assert_eq!(
            quoted_between(&src, "const QUERY_KINDS: [str] = [", "];"),
            KINDS
        );
        assert_eq!(quoted_between(&src, "const PROF_OPS: [str] = [", "];"), OPS);
        assert_eq!(
            quoted_between(&src, "const SAMPLE_TRACES: [str] = [", "];"),
            TRACES
        );
        let mut cats = quoted_between(&src, "const SPAN_CATS: [str] = [", "];");
        cats.push("shader".into());
        assert_eq!(cats, CATS);
        // The kit's `top` reads the same two sorts.
        assert!(src.contains("if by != \"self\" and by != \"total\" {"));
    }

    // r[verify prof.query]
    #[test]
    fn query_args_default_to_frames_on_the_sample() {
        assert_eq!(query_args(&json!({})).unwrap(), json!({"kind": "frames"}));
        assert_eq!(
            query_args(&json!({"kind": "Top", "by": "TOTAL", "cat": "pass", "n": 3, "trace": "sample-base", "page": " lab "})).unwrap(),
            json!({"kind": "top", "by": "total", "cat": "pass", "n": 3, "trace": "sample-base", "page": "lab"})
        );
        assert_eq!(
            query_args(&json!({"kind": "hitches", "ms": 25, "cut": 4000})).unwrap(),
            json!({"kind": "hitches", "ms": 25.0, "cut": 4000})
        );
        assert_eq!(
            query_args(&json!({"kind": "timeline", "from": 0, "to": 50.5, "width": 80})).unwrap(),
            json!({"kind": "timeline", "from": 0.0, "to": 50.5, "width": 80})
        );
        let refusals = [
            (json!({"kind": "flames"}), "kind: frames|hitches"),
            (json!({"kind": 3}), "kind: a string"),
            (json!({"by": "wall"}), "by: self|total"),
            (json!({"cat": "disk"}), "cat: cpu|vm"),
            (json!({"trace": "prod"}), "trace: sample|sample-base"),
            (json!({"ms": 0}), "ms: a time in ms above 0"),
            (json!({"ms": "25"}), "ms: a time in ms above 0"),
            (json!({"from": -1}), "from: a time in ms from 0"),
            (json!({"from": 30, "to": 20}), "to: after from"),
            (json!({"width": 5}), "width: a whole number from 10 to 200"),
            (json!({"n": 0}), "n: a whole number from 1 to 100"),
            (json!({"n": 2.5}), "n: a whole number from 1 to 100"),
            (json!({"cut": -3}), "cut: a whole number from 0"),
            (json!({"mxpf_b64": "not base64!"}), "mxpf_b64: base64 text"),
            (
                json!({"trace": "sample", "mxpf_b64": "TVhQRg=="}),
                "send trace or mxpf_b64, not both",
            ),
        ];
        for (args, want) in refusals {
            let e = query_args(&args).unwrap_err();
            assert!(e.starts_with(want), "{args}: {e}");
        }
        assert_eq!(
            query_args(&json!({"mxpf_b64": "TVhQRgEA\n"})).unwrap()["mxpf_b64"],
            "TVhQRgEA"
        );
        let long = "A".repeat(MAX_B64 + 1);
        assert!(query_args(&json!({ "mxpf_b64": long }))
            .unwrap_err()
            .contains("the most is"));
    }

    // r[verify prof.diff]
    #[test]
    fn diff_args_take_two_sources() {
        assert_eq!(diff_args(&json!({})).unwrap(), json!({}));
        assert_eq!(
            diff_args(&json!({"base_trace": "sample", "cand_b64": "TVhQRg==", "n": 4})).unwrap(),
            json!({"base_trace": "sample", "cand_b64": "TVhQRg==", "n": 4})
        );
        assert!(
            diff_args(&json!({"base_trace": "sample", "base_b64": "TVhQRg=="}))
                .unwrap_err()
                .starts_with("send base_trace or base_b64")
        );
        assert!(diff_args(&json!({"cand_trace": "live"}))
            .unwrap_err()
            .starts_with("cand_trace: sample|sample-base"));
        assert!(diff_args(&json!({"n": 101})).is_err());
    }

    #[test]
    fn base64_is_checked_before_it_leaves() {
        for ok in ["TVhQRg==", "TVhQ", "ab+/\ncd==", "QQ=\n"] {
            assert!(is_b64(ok), "{ok}");
        }
        for bad in ["", "====", "TVhQ RG", "TVhQ!", "é"] {
            assert!(!is_b64(bad), "{bad}");
        }
    }

    #[test]
    fn an_answer_gets_its_finding() {
        let answer =
            json!({"ok": true, "text": "5 hitches over 25ms\n| frame |", "status": {"records": 3}});
        let shaped = shape("memex_prof_query", answer);
        assert_eq!(shaped["finding"], "5 hitches over 25ms");
        assert_eq!(shaped["status"]["records"], 3, "the answer stays whole");
        assert!(
            shape("memex_prof_diff", json!({"ok": false, "err": "unreadable"}))
                .get("finding")
                .is_none()
        );
        assert_eq!(shape("memex_prof_diff", json!("x")), json!("x"));
    }

    // r[verify prof.agent-tools]
    #[test]
    fn the_schemas_offer_what_the_checks_take() {
        let list = tools();
        let names: Vec<&str> = list.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["memex_prof_query", "memex_prof_diff"]);
        for (name, op) in names.iter().zip(OPS) {
            assert_eq!(op_of(name), Some(*op));
            assert!(is_prof_tool(name));
        }
        // Both read a trace and change nothing.
        for t in &list {
            assert_eq!(t["annotations"]["readOnlyHint"], true, "{}", t["name"]);
        }
        let q = &list[0]["inputSchema"]["properties"];
        assert_eq!(q["kind"]["enum"], json!(KINDS));
        assert_eq!(q["by"]["enum"], json!(SORTS));
        assert_eq!(q["cat"]["enum"], json!(CATS));
        assert_eq!(q["trace"]["enum"], json!(TRACES));
        // Every property a schema lists is one its check reads.
        let all = json!({"kind": "timeline", "trace": "sample", "cut": 10, "ms": 30, "by": "self", "cat": "vm", "from": 1, "to": 2, "width": 20, "n": 2, "page": "p"});
        let routed = query_args(&all).unwrap();
        for key in q.as_object().unwrap().keys() {
            if key != "mxpf_b64" {
                assert!(routed.get(key).is_some(), "query_args drops {key}");
            }
        }
        let d = &list[1]["inputSchema"]["properties"];
        let all = json!({"base_trace": "sample-base", "cand_b64": "TVhQRg==", "n": 3, "page": "p"});
        let routed = diff_args(&all).unwrap();
        for key in ["base_trace", "cand_b64", "n", "page"] {
            assert!(d.get(key).is_some() && routed.get(key).is_some(), "{key}");
        }
        assert!(op_of("memex_prof").is_none() && !is_prof_tool("prof_query"));
    }
}
