//! The agent bridge: the same HTTP surface `agent-mcp.ts` serves in
//! front of the browser app — `POST /agent/issue`, `GET /agent/watch`,
//! `GET /agent/health`, `POST /agent/event` — so `tools/memex-society/driver.lina`
//! points at a thin client with `BOT_BRIDGE` unchanged. Hand-rolled
//! HTTP/1.1: one request per conn, no keep-alive (urllib copes, and a
//! cancelled watch can't strand a half-read body).
//!
//! 🔒/bridge-auth (open-door T4, T5): the bridge is for local
//! processes, never for web pages. Every request except
//! `GET /agent/health` must carry the body's bridge token, either as
//! `authorization: Bearer <token>` or as `x-nina-bridge-token: <token>`.
//! The token is derived from the device secret in the state file, so
//! it stays the same across restarts, and the thin writes it to
//! `$NINA_BRIDGE_DIR/<port>.token` (default `~/.nina/bridge`, mode
//! 0600) for callers to read. A request with an `Origin` header, a
//! cross-site `sec-fetch-site`, or a `host` that is not loopback is
//! refused: those come from a browser, and a hostile page must not
//! drive a body. A POST body must say `content-type: application/json`,
//! so a page cannot send one as a CORS "simple request". The bridge
//! sends no `access-control-allow-origin` header.

use crate::ops::{self, Ops};
use crate::sqlite::SqliteBridge;
use crate::Core;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Notify};

const VERSION: &str = "thin-0.1";
/// Ring depth, matches agent-mcp's EV_MAX.
const EV_MAX: usize = 500;
/// Max request head + body we read (`MAX_FRAME` is a wire thing, an
/// HTTP eval `src` still fits well inside 16 MiB).
const MAX_REQ: usize = 16 * 1024 * 1024;

/// The event ring `/agent/watch` long-polls against.
struct Events {
    seq: AtomicU64,
    buf: Mutex<VecDeque<Value>>,
    wake: Notify,
}

impl Events {
    async fn post(&self, ev: Value) {
        let n = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let mut e = match ev {
            Value::Object(mut m) => {
                m.insert("n".into(), json!(n));
                m.insert("at".into(), json!(at));
                Value::Object(m)
            }
            other => json!({"n": n, "at": at, "type": "raw", "data": other}),
        };
        if e.get("type").is_none() {
            e["type"] = json!("doc");
        }
        let mut buf = self.buf.lock().await;
        buf.push_back(e);
        while buf.len() > EV_MAX {
            buf.pop_front();
        }
        drop(buf);
        self.wake.notify_waiters();
    }

    /// `watchEvents(after, ms, kinds, card)`: matching events newer
    /// than `after`, or `[]` after `ms`.
    async fn watch(&self, after: u64, ms: u64, kinds: Option<Vec<String>>, card: Option<String>) -> Value {
        let matches = |e: &Value| {
            e.get("n").and_then(Value::as_u64).unwrap_or(0) > after
                && kinds
                    .as_ref()
                    .map(|ks| ks.iter().any(|k| e.get("type").and_then(Value::as_str) == Some(k)))
                    .unwrap_or(true)
                && card
                    .as_ref()
                    .map(|c| e.get("card").and_then(Value::as_str) == Some(c.as_str()))
                    .unwrap_or(true)
        };
        let deadline = Instant::now() + std::time::Duration::from_millis(ms.clamp(100, 60_000));
        loop {
            {
                let buf = self.buf.lock().await;
                let out: Vec<Value> =
                    buf.iter().filter(|e| matches(e)).cloned().collect();
                if !out.is_empty() {
                    return json!({"cursor": self.seq.load(Ordering::SeqCst), "events": out});
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return json!({"cursor": self.seq.load(Ordering::SeqCst), "events": []});
            }
            if tokio::time::timeout(left, self.wake.notified()).await.is_err() {
                return json!({"cursor": self.seq.load(Ordering::SeqCst), "events": []});
            }
        }
    }
}

/// The bridge token for a device secret: a keyed BLAKE3 of the secret,
/// so it lives in the state file with the secret and never changes
/// while the device does. Hex, 64 chars.
pub fn bridge_token(device_secret: &str) -> String {
    let key = blake3::derive_key("nina bridge token v1", device_secret.as_bytes());
    literate_seal::hex_lower(&key)
}

/// Where callers find a port's token: `$NINA_BRIDGE_DIR/<port>.token`,
/// default `~/.nina/bridge/<port>.token`.
pub fn token_path(port: u16) -> Option<std::path::PathBuf> {
    let dir = match std::env::var_os("NINA_BRIDGE_DIR") {
        Some(d) => std::path::PathBuf::from(d),
        None => std::path::PathBuf::from(std::env::var_os("HOME")?).join(".nina").join("bridge"),
    };
    Some(dir.join(format!("{port}.token")))
}

/// Write the token file, owner-only. Written after the bind succeeds,
/// so a second thin that fails to bind the port never replaces the
/// token of the thin that holds it.
fn write_token(port: u16, token: &str) {
    let Some(path) = token_path(port) else { return };
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
            }
        }
        let tmp = path.with_extension("token.tmp");
        {
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                o.mode(0o600);
            }
            use std::io::Write;
            o.open(&tmp)?.write_all(token.as_bytes())?;
        }
        std::fs::rename(&tmp, &path)
    };
    match write() {
        Ok(()) => eprintln!("thin: bridge token in {}", path.display()),
        Err(e) => eprintln!("thin: bridge token {}: {e}", path.display()),
    }
}

/// The request head fields the gate reads.
#[derive(Default, Debug)]
pub(crate) struct Head {
    pub method: String,
    pub path: String,
    pub clen: usize,
    pub origin: Option<String>,
    pub fetch_site: Option<String>,
    pub host: Option<String>,
    pub ctype: Option<String>,
    pub token: Option<String>,
}

pub(crate) fn parse_head(head: &str) -> Head {
    let mut lines = head.lines();
    let mut req = lines.next().unwrap_or("").split_whitespace();
    let mut h = Head {
        method: req.next().unwrap_or("").to_string(),
        path: req.next().unwrap_or("").to_string(),
        ..Head::default()
    };
    for l in lines {
        let Some((k, v)) = l.split_once(':') else { continue };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_string());
        match k.as_str() {
            "content-length" => h.clen = v.parse().unwrap_or(0),
            "origin" => h.origin = Some(v),
            "sec-fetch-site" => h.fetch_site = Some(v),
            "host" => h.host = Some(v),
            "content-type" => h.ctype = Some(v),
            "x-nina-bridge-token" => h.token = Some(v),
            "authorization" => {
                if let Some(t) = v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")) {
                    h.token.get_or_insert(t.trim().to_string());
                }
            }
            _ => {}
        }
    }
    h
}

/// Constant-time string compare, so the token cannot be guessed one
/// byte at a time from response timing.
fn ct_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// 🔒/bridge-auth: may this request reach `route`? `Err` carries the
/// status and the reason the caller gets back.
// r[impl privacy.bridge.browser]
// r[impl privacy.bridge.token]
// r[impl privacy.bridge.json]
pub(crate) fn gate(h: &Head, port: u16, token: &str) -> Result<(), (u16, String)> {
    if let Some(o) = &h.origin {
        return Err((403, format!("browser-originated request refused (origin {o}): the bridge is for local processes only")));
    }
    if let Some(s) = &h.fetch_site {
        if s != "none" {
            return Err((403, format!("browser-originated request refused (sec-fetch-site {s})")));
        }
    }
    if let Some(host) = &h.host {
        // `name[:port]`, where an IPv6 name is bracketed.
        let (name, hport) = match host.rfind(':') {
            Some(i) if !host[i..].contains(']') => (&host[..i], Some(&host[i + 1..])),
            _ => (host.as_str(), None),
        };
        let port_ok = hport.map(|p| p == port.to_string()).unwrap_or(true);
        if !(matches!(name, "127.0.0.1" | "localhost" | "[::1]") && port_ok) {
            return Err((403, format!("host {host} refused: the bridge answers only 127.0.0.1:{port}")));
        }
    }
    let path = h.path.split_once('?').map(|(p, _)| p).unwrap_or(&h.path);
    if !(h.method == "GET" && path == "/agent/health") {
        let tp = token_path(port).map(|p| p.display().to_string()).unwrap_or_else(|| format!("$NINA_BRIDGE_DIR/{port}.token"));
        match &h.token {
            None => return Err((401, format!("bridge token required: send `x-nina-bridge-token` (or `authorization: Bearer`) with the token in {tp}"))),
            Some(t) if !ct_eq(t, token) => return Err((401, format!("bridge token does not match; read it again from {tp}"))),
            Some(_) => {}
        }
    }
    if h.method == "POST" {
        let json = h
            .ctype
            .as_deref()
            .map(|c| c.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json"))
            .unwrap_or(false);
        if !json {
            return Err((415, "POST needs `content-type: application/json`".into()));
        }
    }
    Ok(())
}

/// `serve` runs the bridge until the process dies.
pub async fn serve(
    core: Arc<Mutex<Core>>,
    port: u16,
    eyes: Option<String>,
    token: String,
    sqlite: Arc<SqliteBridge>,
) {
    let ops = Arc::new(ops::new(core.clone(), eyes));
    let events = Arc::new(Events { seq: AtomicU64::new(0), buf: Mutex::new(VecDeque::new()), wake: Notify::new() });
    // The core's broadcast event feed → the watch ring.
    {
        let events = events.clone();
        let mut rx = core.lock().await.events.subscribe();
        // A burst past the channel's capacity answers `Lagged`, not an
        // event. Ending the loop there killed the ring for good: on
        // 2026-11-20 a 151-event doc burst left every waiter deaf to
        // notes until the thin restarted. Skip the lost events, say so,
        // and keep forwarding; only a closed channel ends it.
        tokio::spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            loop {
                match rx.recv().await {
                    Ok(ev) => events.post(ev).await,
                    Err(RecvError::Lagged(n)) => {
                        events.post(json!({"type": "lagged", "missed": n})).await;
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        });
    }
    // P-032: a second subscriber is the projection driver. An upstream
    // `changed` marks its roster dirty; a settle tick folds each dirty
    // roster once — a bulk import's hundred envelopes coalesce into
    // one refold, not a hundred, and a sustained write stream costs at
    // most a fold per window. The boot pass runs first: `changed`s a
    // restart skipped land in it, not in a backlog; a `Lagged` gap
    // refolds everything, since a missed `changed` is a missed fold.
    {
        let ops = ops.clone();
        let mut rx = core.lock().await.events.subscribe();
        tokio::spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            ops::project_refold_all(&ops).await;
            let mut pending = std::collections::HashSet::<String>::new();
            let mut settle = tokio::time::interval(std::time::Duration::from_millis(150));
            settle.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    ev = rx.recv() => match ev {
                        Ok(ev) => {
                            if ev.get("kind").and_then(Value::as_str) == Some("changed") {
                                if let Some(roster) = ev.get("page").and_then(Value::as_str) {
                                    pending.insert(roster.to_string());
                                }
                            }
                        }
                        Err(RecvError::Lagged(_)) => {
                            pending.clear();
                            ops::project_refold_all(&ops).await;
                        }
                        Err(RecvError::Closed) => break,
                    },
                    _ = settle.tick() => {
                        for roster in std::mem::take(&mut pending) {
                            ops::project_on_changed(&ops, &roster).await;
                        }
                    }
                }
            }
        });
    }
    let started = Instant::now();
    let listener = match TcpListener::bind(("127.0.0.1", port)).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("thin: bridge :{port} bind: {e}");
            std::process::exit(1);
        }
    };
    eprintln!("thin: agent bridge on http://127.0.0.1:{port} (/agent/issue)");
    write_token(port, &token);
    let token = Arc::new(token);
    loop {
        let Ok((sock, _)) = listener.accept().await else { continue };
        let ops = ops.clone();
        let events = events.clone();
        let core = core.clone();
        let token = token.clone();
        let sqlite = sqlite.clone();
        tokio::spawn(async move {
            let _ = handle(sock, ops, events, core, sqlite, port, started, &token).await;
        });
    }
}

/// One request: read head + body, route, write, close.
async fn handle(
    mut sock: TcpStream,
    ops: Arc<Ops>,
    events: Arc<Events>,
    core: Arc<Mutex<Core>>,
    sqlite: Arc<SqliteBridge>,
    port: u16,
    started: Instant,
    token: &str,
) -> Result<(), String> {
    // Head.
    let mut buf = Vec::with_capacity(8192);
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        if buf.len() > MAX_REQ {
            return write_response(&mut sock, 413, br#"{"ok":false,"error":"request too large"}"#.to_vec()).await;
        }
        let n = sock.read(&mut chunk).await.map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(p) = find(&buf, b"\r\n\r\n") {
            break p + 4;
        }
    };
    let head = parse_head(&String::from_utf8_lossy(&buf[..head_end]));
    // The gate runs before the body is read: a refused caller never
    // gets a body parsed.
    if let Err((code, why)) = gate(&head, port, token) {
        return write_response(&mut sock, code, json!({"ok": false, "error": why}).to_string().into_bytes()).await;
    }
    let (method, path, clen) = (head.method, head.path, head.clen);
    // Body.
    while buf.len() < head_end + clen {
        let n = sock.read(&mut chunk).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_REQ {
            return write_response(&mut sock, 413, br#"{"ok":false,"error":"request too large"}"#.to_vec()).await;
        }
    }
    let body: Value = serde_json::from_slice(&buf[head_end..(head_end + clen).min(buf.len())])
        .unwrap_or(Value::Null);

    let (code, resp) = route(&method, &path, &body, &ops, &events, &core, &sqlite, port, started).await;
    write_response(&mut sock, code, resp.to_string().into_bytes()).await
}

#[cfg(test)]
pub(crate) async fn handle_for_test(
    sock: TcpStream,
    core: Arc<Mutex<Core>>,
    sqlite: Arc<SqliteBridge>,
    port: u16,
    token: &str,
) -> Result<(), String> {
    let ops = Arc::new(ops::new(core.clone(), None));
    let events = Arc::new(Events {
        seq: AtomicU64::new(0),
        buf: Mutex::new(VecDeque::new()),
        wake: Notify::new(),
    });
    handle(sock, ops, events, core, sqlite, port, Instant::now(), token).await
}

/// Run one bridge op and append the whole exchange to the body's memory.
/// The stored event is the request envelope plus the exact receipt or
/// error the caller was given; memory never writes before the op's own
/// outcome is known, so the log is a record of experience, not intent.
async fn issue_logged(ops: &Arc<Ops>, op: &str, args: &Value, envelope: &Value) -> Result<Value, String> {
    let started = Instant::now();
    let out = ops::issue(ops, op, args).await;
    let memory = ops.core.lock().await.memory.clone();
    if let Some(mem) = memory {
        let mut event = json!({
            "type": "op",
            "op": op,
            "request": envelope,
            "ms": started.elapsed().as_millis() as u64,
        });
        match &out {
            Ok(result) => {
                event["ok"] = json!(true);
                event["result"] = result.clone();
            }
            Err(error) => {
                event["ok"] = json!(false);
                event["error"] = json!(error);
            }
        }
        let name = if op.is_empty() { "unknown" } else { op };
        if let Err(e) = mem.append("op", name, event) {
            eprintln!("memory: op event not appended: {e}");
        }
    }
    out
}

/// Append one watch completion. Timer wakes matter as much as note
/// wakes: they are what the resident actually experienced while it
/// waited, and they let a later session reconstruct its rhythm.
async fn watch_logged(ops: &Arc<Ops>, events: &Arc<Events>, after: u64, ms: u64, kinds: Option<Vec<String>>, card: Option<String>) -> Value {
    let request = json!({"after": after, "ms": ms, "kinds": kinds.clone(), "card": card.clone()});
    let response = events.watch(after, ms, kinds, card).await;
    let memory = ops.core.lock().await.memory.clone();
    if let Some(mem) = memory {
        let body = json!({"type": "wake", "watch": request, "response": response.clone()});
        if let Err(e) = mem.append("wake", "watch", body) {
            eprintln!("memory: watch event not appended: {e}");
        }
    }
    response
}

async fn route(
    method: &str,
    path: &str,
    body: &Value,
    ops: &Arc<Ops>,
    events: &Arc<Events>,
    core: &Arc<Mutex<Core>>,
    sqlite: &Arc<SqliteBridge>,
    port: u16,
    started: Instant,
) -> (u16, Value) {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let q = |k: &str| -> Option<String> {
        query.split('&').find_map(|p| {
            let (a, b) = p.split_once('=')?;
            (a == k).then(|| pct_decode(b))
        })
    };
    match (method, path) {
        ("POST", "/agent/issue") => {
            let op = body.get("op").and_then(Value::as_str).unwrap_or("");
            let mut args = body.get("args").cloned().unwrap_or(json!({}));
            // The envelope's `by` (the issuer's self-declared name) and
            // `mode` (🧾/agent-mode: agent|full) ride into args the way
            // the browser bridge injects them — an args-level mode wins.
            if let Value::Object(ref mut o) = args {
                if let Some(by) = body.get("by").and_then(Value::as_str) {
                    o.entry("__by".to_string()).or_insert(json!(by));
                }
                if let Some(m) = body.get("mode").and_then(Value::as_str) {
                    o.entry("mode".to_string()).or_insert(json!(m));
                }
            }
            // `ms` is the app's queue deadline — ops here run inline,
            // serial under the core lock, so it isn't needed.
            // `timing: true` asks for the call's sub-stage spans
            // (`spans.rs`), answered beside `result`.
            if body.get("timing").and_then(Value::as_bool) == Some(true) {
                let (out, timing) = crate::spans::timed(issue_logged(ops, op, &args, body)).await;
                return match out {
                    Ok(result) => (200, json!({"ok": true, "result": result, "timing": timing})),
                    Err(error) => (200, json!({"ok": false, "error": error, "timing": timing})),
                };
            }
            match issue_logged(ops, op, &args, body).await {
                Ok(result) => (200, json!({"ok": true, "result": result})),
                Err(error) => (200, json!({"ok": false, "error": error})),
            }
        }
        ("GET", "/agent/watch") => {
            let after = q("after").and_then(|s| s.parse().ok()).unwrap_or(0);
            let ms = q("ms").and_then(|s| s.parse().ok()).unwrap_or(30_000u64);
            let kinds = q("kinds").map(|k| k.split(',').map(str::to_string).collect());
            let card = q("card").or_else(|| q("cell"));
            (200, watch_logged(ops, events, after, ms, kinds, card).await)
        }
        ("GET", "/agent/health") => {
            let mut c = core.lock().await;
            // `connected` stays for old readers; `link` says more:
            // up, down or hydrating, with the last frame's age and the
            // last drop's reason (📡/steady-links part 3).
            let mut out = json!({
                "ok": true, "version": VERSION, "thin": true,
                "pid": std::process::id(), "port": port,
                "uptimeS": started.elapsed().as_secs(),
                "connected": c.link_up,
                "person": c.person, "page": c.st.current,
                // docs holding writes the keeper has not acked yet
                "session": 0, "queued": c.st.unsynced.len(),
            });
            if let (Some(o), Value::Object(l)) = (out.as_object_mut(), c.link_report()) {
                o.extend(l);
            }
            (200, out)
        }
        ("GET", "/agent/inspect") => {
            // 📡/inspect-tree: every /agent/health field at top level,
            // plus the hierarchy a `body:path:prop` selector walks —
            // connection, pages, debt (fork stalls included), inbox.
            // Browser bodies add `tabs`; a thin has none.
            let mut c = core.lock().await;
            let pending_ops: usize = c.pending_ops.values().map(|v| v.len()).sum();
            let link = c.link_report();
            let mut connection = json!({
                "up": c.link_up,
                "queued": c.st.unsynced.len(),
            });
            if let (Some(o), Value::Object(l)) = (connection.as_object_mut(), link.clone()) {
                o.extend(l);
            }
            let mut out = json!({
                "ok": true,
                "schema": "nina.inspect/1",
                "name": c.who.name,
                "kind": "thin",
                "version": VERSION, "thin": true,
                "pid": std::process::id(), "port": port,
                "uptimeS": started.elapsed().as_secs(),
                "connected": c.link_up,
                "person": c.person, "page": c.st.current,
                "session": 0, "queued": c.st.unsynced.len(),
                "connection": connection,
                "pages": {
                    "count": c.docs.len(),
                    "current": c.st.current,
                },
                "debt": {
                    "unsynced": c.st.unsynced.len(),
                    "watch_pending": c.watch_pending.len(),
                    "pending_rosters": c.pending_ops.len(),
                    "pending_ops": pending_ops,
                    "pending_soc": c.pending_soc.len(),
                    "fork_stalls": c.stalls.len(),
                },
                "inbox": c.inbox.len(),
                "subs": c.subs.len(),
            });
            if let (Some(o), Value::Object(l)) = (out.as_object_mut(), link) {
                o.extend(l);
            }
            (200, out)
        }
        ("POST", "/agent/event") => {
            let list: Vec<Value> = match body {
                Value::Array(a) => a.clone(),
                other => other
                    .get("events")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_else(|| vec![other.clone()]),
            };
            for ev in list {
                let memory = ops.core.lock().await.memory.clone();
                if let Some(mem) = memory {
                    let name = ev
                        .get("type")
                        .and_then(Value::as_str)
                        .or_else(|| ev.get("kind").and_then(Value::as_str))
                        .unwrap_or("external");
                    if let Err(e) = mem.append("external", name, json!({"type": "external", "event": ev.clone()})) {
                        eprintln!("memory: external event not appended: {e}");
                    }
                }
                events.post(ev).await;
            }
            (200, json!({"ok": true}))
        }
        ("GET", "/__sqlite/mounts") => sqlite.handle_http_mounts(),
        ("POST", "/__sqlite/query") => {
            let (self_devices, issuers) = sqlite.identity_sets(core).await;
            sqlite
                .handle_http_query(body, issuers, self_devices, literate_sqlite_repo::now_ms())
                .await
        }
        _ => (404, json!({"error": "not found"})),
    }
}

async fn write_response(sock: &mut TcpStream, code: u16, body: Vec<u8>) -> Result<(), String> {
    let reason = match code {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        408 => "Request Timeout",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "OK",
    };
    // No `access-control-allow-origin`: a web page must not read a
    // bridge answer (🔒/bridge-auth).
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    sock.write_all(head.as_bytes()).await.map_err(|e| e.to_string())?;
    sock.write_all(&body).await.map_err(|e| e.to_string())?;
    Ok(())
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn pct_decode(s: &str) -> String {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Minimal HTTP client for the `--eyes` proxy: `POST url {json}` →
/// parsed body. HTTP/1.0-close only, `http://` only — eyes targets are
/// localhost bridges, never TLS.
pub async fn post_json(url: &str, body: &str) -> Result<Value, String> {
    let u = url.strip_prefix("http://").ok_or("eyes proxy: http:// urls only")?;
    let (hostport, path) = u.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((u, "/".into()));
    let host = hostport.split(':').next().unwrap_or("localhost");
    let mut sock = TcpStream::connect(hostport)
        .await
        .map_err(|e| format!("connect {hostport}: {e}"))?;
    let req = format!(
        "POST {path} HTTP/1.1\r\nhost: {host}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    sock.write_all(req.as_bytes()).await.map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    sock.read_to_end(&mut buf).await.map_err(|e| e.to_string())?;
    let head_end = find(&buf, b"\r\n\r\n").ok_or("eyes: bad http reply")? + 4;
    let status = String::from_utf8_lossy(&buf[..head_end])
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1).map(str::to_string))
        .unwrap_or_default();
    if status != "200" {
        return Err(format!("eyes http {status}"));
    }
    serde_json::from_slice(&buf[head_end..]).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOK: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn req(lines: &[&str]) -> Head {
        parse_head(&(lines.join("\r\n") + "\r\n\r\n"))
    }

    // r[verify privacy.bridge.browser]
    #[test]
    fn a_web_page_request_is_refused() {
        // The request a hostile page could send before 🔒/bridge-auth:
        // a CORS "simple request" (text/plain, no preflight) with the
        // page's Origin. The old handler parsed its body as JSON and ran
        // the op. Now it is refused before the body is read.
        let h = req(&[
            "POST /agent/issue HTTP/1.1",
            "host: 127.0.0.1:4414",
            "origin: https://evil.example",
            "content-type: text/plain;charset=UTF-8",
            "content-length: 40",
        ]);
        let e = gate(&h, 4414, TOK).unwrap_err();
        assert_eq!(e.0, 403, "{e:?}");
        // The Origin gate holds even with a stolen token.
        let h = req(&[
            "POST /agent/issue HTTP/1.1",
            "origin: http://localhost:5173",
            &format!("x-nina-bridge-token: {TOK}"),
            "content-type: application/json",
        ]);
        assert_eq!(gate(&h, 4414, TOK).unwrap_err().0, 403);
        // A navigation or <img> GET carries sec-fetch-site, not Origin.
        let h = req(&["GET /agent/watch HTTP/1.1", "sec-fetch-site: cross-site"]);
        assert_eq!(gate(&h, 4414, TOK).unwrap_err().0, 403);
        // DNS rebinding: a page on evil.example resolved to 127.0.0.1.
        let h = req(&["GET /agent/health HTTP/1.1", "host: evil.example:4414"]);
        assert_eq!(gate(&h, 4414, TOK).unwrap_err().0, 403);
    }

    // r[verify privacy.bridge.token]
    #[test]
    fn token_is_required_except_for_health() {
        let no_tok = req(&["POST /agent/issue HTTP/1.1", "host: 127.0.0.1:4414", "content-type: application/json"]);
        assert_eq!(gate(&no_tok, 4414, TOK).unwrap_err().0, 401);
        let bad = req(&["GET /agent/watch?after=0 HTTP/1.1", "x-nina-bridge-token: nope"]);
        assert_eq!(gate(&bad, 4414, TOK).unwrap_err().0, 401);
        for path in ["/agent/watch?after=0", "/agent/inspect"] {
            let h = req(&[&format!("GET {path} HTTP/1.1"), "host: localhost:4414"]);
            assert_eq!(gate(&h, 4414, TOK).unwrap_err().0, 401, "{path}");
        }
        // Control: the local caller with the token gets through, by
        // either header.
        let ok = req(&[
            "POST /agent/issue HTTP/1.1",
            "host: 127.0.0.1:4414",
            "content-type: application/json; charset=utf-8",
            &format!("x-nina-bridge-token: {TOK}"),
        ]);
        assert!(gate(&ok, 4414, TOK).is_ok());
        let ok = req(&["GET /agent/inspect HTTP/1.1", "host: [::1]:4414", &format!("authorization: Bearer {TOK}")]);
        assert!(gate(&ok, 4414, TOK).is_ok());
        // Health stays a token-free liveness probe.
        let h = req(&["GET /agent/health HTTP/1.1", "host: 127.0.0.1:4414"]);
        assert!(gate(&h, 4414, TOK).is_ok());
    }

    // r[verify privacy.bridge.json]
    #[test]
    fn post_needs_json_content_type() {
        let t = format!("x-nina-bridge-token: {TOK}");
        for ct in [None, Some("text/plain"), Some("application/x-www-form-urlencoded"), Some("multipart/form-data; boundary=x")] {
            let mut l = vec!["POST /agent/event HTTP/1.1", t.as_str()];
            let c;
            if let Some(ct) = ct {
                c = format!("content-type: {ct}");
                l.push(&c);
            }
            assert_eq!(gate(&req(&l), 4414, TOK).unwrap_err().0, 415, "{ct:?}");
        }
    }

    #[test]
    fn token_is_stable_and_secret_derived() {
        let a = bridge_token(&"11".repeat(32));
        assert_eq!(a, bridge_token(&"11".repeat(32)));
        assert_ne!(a, bridge_token(&"22".repeat(32)));
        assert_eq!(a.len(), 64);
        assert!(!a.contains("1111"));
    }
}
