//! Zero-dependency W3C `traceparent` propagation and append-only JSONL span sink.
//!
//! Uses only `std`, `serde`, and `serde_json` (already in `host/agents/Cargo.toml`).
//! Silent no-op with zero heap overhead when `MEMEX_TRACE_OUT` is unset.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::guard::redact_secrets;

const VERSION_00: &str = "00";
const FLAG_SAMPLED: &str = "01";
const REDACTED: &str = "[REDACTED]";
const SECRET_KEYS: [&str; 11] = [
    "token",
    "secret",
    "password",
    "passwd",
    "keycard",
    "authorization",
    "api_key",
    "apikey",
    "private_key",
    "cookie",
    "bearer",
];

static ID_SEQ: AtomicU64 = AtomicU64::new(1);
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// Parsed W3C `traceparent` context (`00-<32hex>-<16hex>-<2hex>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceContext {
    pub version: String,
    pub trace_id: String,
    pub span_id: String,
    pub flags: String,
}

/// Flat JSONL span record shared with `host/web/memex/otel-kit.lina`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpanRecord {
    pub trace_id: String,
    pub span_id: String,
    pub parent_span_id: String,
    pub service: String,
    pub op: String,
    pub start_ns: u64,
    pub end_ns: u64,
    pub status: String,
    pub error_msg: String,
    pub attrs: BTreeMap<String, String>,
}

fn is_lower_hex(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_all_zero(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b == b'0')
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn next_nonzero_u64() -> u64 {
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = now_unix_ns();
    let v = splitmix64(nanos ^ seq.wrapping_mul(0x517c_c1b7_2722_0a95));
    if v == 0 {
        1
    } else {
        v
    }
}

fn mint_trace_id() -> String {
    let hi = next_nonzero_u64();
    let lo = next_nonzero_u64();
    format!("{hi:016x}{lo:016x}")
}

fn mint_span_id(exclude: &str) -> String {
    let mut id = format!("{:016x}", next_nonzero_u64());
    if id == exclude {
        id = format!("{:016x}", next_nonzero_u64().wrapping_add(1).max(1));
    }
    if id == exclude || is_all_zero(&id) {
        if exclude == "0000000000000001" {
            return "0000000000000002".to_owned();
        }
        return "0000000000000001".to_owned();
    }
    id
}

/// Current Unix timestamp in nanoseconds (clamped to `i64::MAX` for Lina parity).
pub fn now_unix_ns() -> u64 {
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let cap = i64::MAX as u128;
    ns.min(cap) as u64
}

/// Strictly parse a W3C `traceparent` header (`00-<32hex>-<16hex>-<2hex>`).
// r[impl otel.traceparent]
pub fn parse_traceparent(raw: &str) -> Option<TraceContext> {
    if raw.len() != 55 {
        return None;
    }
    let mut parts = raw.split('-');
    let version = parts.next()?;
    let trace_id = parts.next()?;
    let span_id = parts.next()?;
    let flags = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if version != VERSION_00 {
        return None;
    }
    if trace_id.len() != 32 || !is_lower_hex(trace_id) || is_all_zero(trace_id) {
        return None;
    }
    if span_id.len() != 16 || !is_lower_hex(span_id) || is_all_zero(span_id) {
        return None;
    }
    if flags.len() != 2 || !is_lower_hex(flags) {
        return None;
    }
    Some(TraceContext {
        version: version.to_owned(),
        trace_id: trace_id.to_owned(),
        span_id: span_id.to_owned(),
        flags: flags.to_owned(),
    })
}

/// Format a `TraceContext` as a W3C `traceparent` header string.
pub fn format_traceparent(ctx: &TraceContext) -> String {
    format!(
        "{}-{}-{}-{}",
        ctx.version, ctx.trace_id, ctx.span_id, ctx.flags
    )
}

/// Mint a fresh sampled root `traceparent` header string.
pub fn new_traceparent() -> String {
    let ctx = TraceContext {
        version: VERSION_00.to_owned(),
        trace_id: mint_trace_id(),
        span_id: mint_span_id(""),
        flags: FLAG_SAMPLED.to_owned(),
    };
    format_traceparent(&ctx)
}

/// Derive a child `TraceContext` keeping `version`, `trace_id`, and `flags`.
pub fn child_context(parent: &TraceContext) -> TraceContext {
    TraceContext {
        version: parent.version.clone(),
        trace_id: parent.trace_id.clone(),
        span_id: mint_span_id(&parent.span_id),
        flags: parent.flags.clone(),
    }
}

/// Parse `parent_raw` and emit a child `traceparent` with a distinct `span_id`.
pub fn child_traceparent(parent_raw: &str) -> Option<String> {
    let parent = parse_traceparent(parent_raw)?;
    Some(format_traceparent(&child_context(&parent)))
}

/// Return true if `key` names a credential or authorization attribute.
// r[impl otel.redact-attrs]
pub fn is_secret_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    SECRET_KEYS.iter().any(|needle| lower.contains(needle))
}

/// Redact secret-named attribute keys and obvious token prefixes in values.
pub fn redact_attrs(attrs: BTreeMap<String, String>) -> BTreeMap<String, String> {
    attrs
        .into_iter()
        .map(|(k, v)| {
            let clean = if is_secret_key(&k) {
                REDACTED.to_owned()
            } else {
                redact_secrets(&v)
            };
            (k, clean)
        })
        .collect()
}

/// Return the JSONL trace sink path when `MEMEX_TRACE_OUT` is set and non-empty.
pub fn trace_out_path() -> Option<PathBuf> {
    let raw = std::env::var_os("MEMEX_TRACE_OUT")?;
    let path = PathBuf::from(raw);
    if path.as_os_str().is_empty() {
        return None;
    }
    Some(path)
}

/// Append one redacted span line to `path` under a process-wide write mutex.
// r[impl otel.otlp-jsonl]
pub fn append_span_to(path: &Path, span: &SpanRecord) -> io::Result<()> {
    let clean = SpanRecord {
        trace_id: span.trace_id.to_ascii_lowercase(),
        span_id: span.span_id.to_ascii_lowercase(),
        parent_span_id: span.parent_span_id.to_ascii_lowercase(),
        service: span.service.clone(),
        op: span.op.clone(),
        start_ns: span.start_ns,
        end_ns: span.end_ns.max(span.start_ns),
        status: if span.status == "error" {
            "error".to_owned()
        } else {
            "ok".to_owned()
        },
        error_msg: if span.status == "error" {
            redact_secrets(&span.error_msg)
        } else {
            String::new()
        },
        attrs: redact_attrs(span.attrs.clone()),
    };
    let line =
        serde_json::to_string(&clean).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(line.as_bytes())?;
    file.write_all(b"\n")?;
    Ok(())
}

/// Emit a span to `MEMEX_TRACE_OUT` if configured; silent no-op otherwise.
pub fn emit_span_if_enabled(span: &SpanRecord) {
    if let Some(path) = trace_out_path() {
        let _ = append_span_to(&path, span);
    }
}

/// Emit one server span for a handled `memex.agents.v1` RPC call into `path`.
// r[impl otel.agents-rpc]
#[allow(clippy::too_many_arguments)]
pub fn emit_rpc_span_to(
    path: &Path,
    traceparent: Option<&str>,
    method: &str,
    request_id: &str,
    host_id: &str,
    start_ns: u64,
    ok: bool,
    err_code: Option<&str>,
    err_msg: Option<&str>,
) {
    let (trace_id, span_id, parent_span_id) = match traceparent.and_then(parse_traceparent) {
        Some(parent) => {
            let child = child_context(&parent);
            (child.trace_id, child.span_id, parent.span_id)
        }
        None => (mint_trace_id(), mint_span_id(""), String::new()),
    };
    let mut attrs = BTreeMap::new();
    attrs.insert("rpc.system".to_owned(), "memex.agents.v1".to_owned());
    attrs.insert("rpc.method".to_owned(), method.to_owned());
    attrs.insert("rpc.request_id".to_owned(), request_id.to_owned());
    attrs.insert("memex.host_id".to_owned(), host_id.to_owned());
    if let Some(code) = err_code {
        attrs.insert("rpc.error_code".to_owned(), code.to_owned());
    }
    let span = SpanRecord {
        trace_id,
        span_id,
        parent_span_id,
        service: "memex-agentsd".to_owned(),
        op: format!("rpc.{method}"),
        start_ns,
        end_ns: now_unix_ns().max(start_ns),
        status: if ok {
            "ok".to_owned()
        } else {
            "error".to_owned()
        },
        error_msg: if ok {
            String::new()
        } else {
            err_msg.unwrap_or_default().to_owned()
        },
        attrs,
    };
    let _ = append_span_to(path, &span);
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify otel.traceparent]
    #[test]
    fn parse_traceparent_accepts_valid_and_rejects_invalid() {
        let valid = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
        let ctx = parse_traceparent(valid).expect("valid traceparent");
        assert_eq!(ctx.version, "00");
        assert_eq!(ctx.trace_id, "4bf92f3577b34da6a3ce929d0e0e4736");
        assert_eq!(ctx.span_id, "00f067aa0ba902b7");
        assert_eq!(ctx.flags, "01");
        assert_eq!(format_traceparent(&ctx), valid);

        for bad in [
            "",
            "01-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
            "00-00000000000000000000000000000000-00f067aa0ba902b7-01",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-0000000000000000-01",
            "00-4BF92F3577B34DA6A3CE929D0E0E4736-00f067aa0ba902b7-01",
            "00-4bf92f3577b34da6a3ce929d0e0e473g-00f067aa0ba902b7-01",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b-01",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-1",
            " 00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
        ] {
            assert!(parse_traceparent(bad).is_none(), "expected reject: {bad}");
        }
    }

    #[test]
    fn new_and_child_traceparent_propagate_trace_id_and_flags() {
        let root_raw = new_traceparent();
        let root = parse_traceparent(&root_raw).expect("root traceparent");
        assert_eq!(root.flags, "01");

        let child_raw = child_traceparent(&root_raw).expect("child traceparent");
        let child = parse_traceparent(&child_raw).expect("parse child");
        assert_eq!(child.trace_id, root.trace_id);
        assert_eq!(child.flags, root.flags);
        assert_ne!(child.span_id, root.span_id);
        assert!(child_traceparent("invalid").is_none());
    }

    // r[verify otel.redact-attrs]
    #[test]
    fn redact_attrs_scrubs_secret_keys_and_token_prefixes() {
        let mut attrs = BTreeMap::new();
        attrs.insert("rpc.method".to_owned(), "prompt".to_owned());
        attrs.insert("token".to_owned(), "raw-token".to_owned());
        attrs.insert("client_secret".to_owned(), "raw-secret".to_owned());
        attrs.insert("password".to_owned(), "raw-pass".to_owned());
        attrs.insert("keycard".to_owned(), "kc_live_1".to_owned());
        attrs.insert("Authorization".to_owned(), "Bearer xyz".to_owned());
        attrs.insert("api_key".to_owned(), "sk-ant-123".to_owned());
        attrs.insert("note".to_owned(), "seen cog_hidden999".to_owned());

        let clean = redact_attrs(attrs);
        assert_eq!(clean["rpc.method"], "prompt");
        assert_eq!(clean["token"], REDACTED);
        assert_eq!(clean["client_secret"], REDACTED);
        assert_eq!(clean["password"], REDACTED);
        assert_eq!(clean["keycard"], REDACTED);
        assert_eq!(clean["Authorization"], REDACTED);
        assert_eq!(clean["api_key"], REDACTED);
        assert_eq!(clean["note"], "seen cog_[REDACTED]");
    }

    // r[verify otel.otlp-jsonl]
    // r[verify otel.agents-rpc]
    #[test]
    fn append_span_round_trips_jsonl_and_redacts_secrets() {
        let path =
            std::env::temp_dir().join(format!("memex-agents-otel-{}.jsonl", next_nonzero_u64()));
        let parent_raw = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
        emit_rpc_span_to(
            &path,
            Some(parent_raw),
            "prompt",
            "req-1",
            "mac-test",
            1_000,
            false,
            Some("forbidden"),
            Some("denied for ghp_secret123"),
        );

        let content = fs::read_to_string(&path).expect("read trace jsonl");
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 1);
        assert!(!lines[0].contains("secret123"));

        let parsed: SpanRecord = serde_json::from_str(lines[0]).expect("parse span jsonl");
        assert_eq!(parsed.trace_id, "4bf92f3577b34da6a3ce929d0e0e4736");
        assert_eq!(parsed.parent_span_id, "00f067aa0ba902b7");
        assert_ne!(parsed.span_id, parsed.parent_span_id);
        assert_eq!(parsed.service, "memex-agentsd");
        assert_eq!(parsed.op, "rpc.prompt");
        assert_eq!(parsed.status, "error");
        assert_eq!(parsed.error_msg, "denied for ghp_[REDACTED]");
        assert_eq!(parsed.attrs["rpc.method"], "prompt");
        assert_eq!(parsed.attrs["rpc.error_code"], "forbidden");
        let _ = fs::remove_file(&path);
    }
}
