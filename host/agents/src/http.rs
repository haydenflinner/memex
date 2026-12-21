//! Loopback HTTP/JSON + SSE dev bridge for `memex-agentsd` (`memex.agents.v1`).
//!
//! Runs strictly on loopback (`127.0.0.1` or `[::1]`) alongside the `0600`
//! Unix domain socket with zero additional Cargo dependencies. Supports
//! optional shared-secret token authentication (`X-Memex-Token`,
//! `Authorization: Bearer <token>`, or `?token=<token>` for `EventSource`).

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast::error::RecvError;

use crate::coordinator::{CoordinatorError, CronClock};
use crate::ext_adapter::{ItemUpdateRequest, EXT_ADAPTER_PROTOCOL};
use crate::ipc::DaemonState;
use crate::pairing::{DEFAULT_PAIR_TTL_MS, PAIR_PROTOCOL};
use crate::protocol::{now_ms, RpcRequest, RpcResponse, AGENTS_PROTOCOL};

const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

/// Serve loopback HTTP/JSON and SSE endpoints until shutdown.
pub async fn serve_http(
    state: Arc<DaemonState>,
    addr: SocketAddr,
    token: Option<String>,
) -> io::Result<()> {
    if !addr.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("refusing non-loopback HTTP bind address: {addr}"),
        ));
    }
    let listener = TcpListener::bind(addr).await?;
    let token_arc = Arc::new(token.filter(|t| !t.trim().is_empty()));
    loop {
        let (stream, _) = listener.accept().await?;
        let st = Arc::clone(&state);
        let tok = Arc::clone(&token_arc);
        tokio::spawn(async move {
            let _ = handle_http_conn(st, stream, tok.as_deref()).await;
        });
    }
}

struct ParsedRequest {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

async fn read_request(stream: &mut TcpStream) -> io::Result<Option<ParsedRequest>> {
    let mut reader = BufReader::new(stream);
    let mut req_line = String::new();
    let n = reader.read_line(&mut req_line).await?;
    if n == 0 {
        return Ok(None);
    }
    let mut parts = req_line.trim_end_matches(['\r', '\n']).split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let target = parts.next().unwrap_or("/");
    let (path, query) = split_path_query(target);

    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).await?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }

    let content_len = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    if content_len > MAX_BODY_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "request body exceeds limit",
        ));
    }
    let mut body = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut body).await?;
    }

    Ok(Some(ParsedRequest {
        method,
        path,
        query,
        headers,
        body,
    }))
}

fn split_path_query(target: &str) -> (String, HashMap<String, String>) {
    let mut map = HashMap::new();
    let Some((path, qs)) = target.split_once('?') else {
        return (target.to_owned(), map);
    };
    for pair in qs.split('&') {
        if pair.is_empty() {
            continue;
        }
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(percent_decode(k), percent_decode(v));
        } else {
            map.insert(percent_decode(pair), String::new());
        }
    }
    (path.to_owned(), map)
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn token_authorized(req: &ParsedRequest, expected: Option<&str>) -> bool {
    let Some(want) = expected else {
        return true;
    };
    if let Some(hdr) = req.headers.get("x-memex-token") {
        if hdr == want {
            return true;
        }
    }
    if let Some(auth) = req.headers.get("authorization") {
        if let Some(bearer) = auth.strip_prefix("Bearer ") {
            if bearer.trim() == want {
                return true;
            }
        }
    }
    if let Some(qtok) = req.query.get("token") {
        if qtok == want {
            return true;
        }
    }
    false
}

fn token_authorized_with_pairing(
    req: &ParsedRequest,
    expected: Option<&str>,
    state: &DaemonState,
) -> bool {
    if token_authorized(req, expected) {
        return true;
    }
    if let Some(hdr) = req.headers.get("x-memex-token") {
        if state.pairing().is_active_secret(hdr) {
            return true;
        }
    }
    if let Some(auth) = req.headers.get("authorization") {
        if let Some(bearer) = auth.strip_prefix("Bearer ") {
            if state.pairing().is_active_secret(bearer.trim()) {
                return true;
            }
        }
    }
    if let Some(qtok) = req.query.get("token") {
        if state.pairing().is_active_secret(qtok) {
            return true;
        }
    }
    false
}

fn cors_origin(req: &ParsedRequest) -> &str {
    if let Some(origin) = req.headers.get("origin") {
        if origin.starts_with("http://127.0.0.1:")
            || origin.starts_with("http://localhost:")
            || origin == "http://127.0.0.1"
            || origin == "http://localhost"
        {
            return origin.as_str();
        }
    }
    "*"
}

async fn write_json(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    origin: &str,
    body: &Value,
) -> io::Result<()> {
    let payload = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Access-Control-Allow-Origin: {origin}\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type, Authorization, X-Memex-Token\r\n\
         Connection: close\r\n\r\n",
        payload.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&payload).await?;
    stream.flush().await
}

async fn handle_http_conn(
    state: Arc<DaemonState>,
    mut stream: TcpStream,
    expected_token: Option<&str>,
) -> io::Result<()> {
    let Some(req) = read_request(&mut stream).await? else {
        return Ok(());
    };
    let origin = cors_origin(&req).to_owned();

    if req.method == "OPTIONS" {
        let head = format!(
            "HTTP/1.1 204 No Content\r\n\
             Access-Control-Allow-Origin: {origin}\r\n\
             Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
             Access-Control-Allow-Headers: Content-Type, Authorization, X-Memex-Token\r\n\
             Access-Control-Max-Age: 600\r\n\
             Connection: close\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).await?;
        return stream.flush().await;
    }

    if !token_authorized_with_pairing(&req, expected_token, &state) {
        return write_json(
            &mut stream,
            401,
            "Unauthorized",
            &origin,
            &json!({ "ok": false, "code": "unauthorized", "error": "missing or invalid bridge token" }),
        )
        .await;
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/health") => {
            write_json(
                &mut stream,
                200,
                "OK",
                &origin,
                &json!({
                    "ok": true,
                    "protocol": AGENTS_PROTOCOL,
                    "host_id": state.host_id,
                    "live": state.live_drivers_enabled(),
                    "agents": state.roster().len(),
                    "next_seq": state.next_seq(),
                }),
            )
            .await
        }
        ("GET", "/roster") => {
            write_json(
                &mut stream,
                200,
                "OK",
                &origin,
                &json!({
                    "ok": true,
                    "protocol": AGENTS_PROTOCOL,
                    "host_id": state.host_id,
                    "agents": state.roster(),
                    "quotas": state.quotas(),
                    "approvals": state.approvals(),
                    "next_seq": state.next_seq(),
                    "user_seq": state.user_seq(),
                }),
            )
            .await
        }
        ("GET", "/events") => {
            let after_seq = req
                .query
                .get("after_seq")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let agent_id = req
                .query
                .get("agent_id")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let events: Vec<Value> = state
                .events_after(agent_id, after_seq)
                .iter()
                .map(DaemonState::event_to_json)
                .collect();
            write_json(
                &mut stream,
                200,
                "OK",
                &origin,
                &json!({ "ok": true, "events": events }),
            )
            .await
        }
        ("GET", "/stream") => {
            let after_seq = req
                .query
                .get("after_seq")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let agent_id = req
                .query
                .get("agent_id")
                .filter(|s| !s.is_empty())
                .cloned();
            serve_sse(state, stream, &origin, agent_id, after_seq).await
        }
        ("POST", "/rpc") => {
            let resp = match serde_json::from_slice::<RpcRequest>(&req.body) {
                Ok(rpc) => state.handle_rpc(rpc),
                Err(e) => RpcResponse::err("?", "parse_error", e.to_string()),
            };
            let val = serde_json::to_value(resp).unwrap_or_else(|_| json!({ "ok": false }));
            write_json(&mut stream, 200, "OK", &origin, &val).await
        }
        // r[impl android.iroh.qr-pairing]
        ("GET", "/v1/pair/ticket") | ("POST", "/v1/pair/ticket") => {
            let body_val = serde_json::from_slice::<Value>(&req.body).unwrap_or(Value::Null);
            let peer_ticket = body_val
                .get("peer_ticket")
                .and_then(Value::as_str)
                .or_else(|| req.query.get("peer_ticket").map(String::as_str));
            let relay_url = body_val
                .get("relay_url")
                .and_then(Value::as_str)
                .or_else(|| req.query.get("relay_url").map(String::as_str));
            let ttl_ms = body_val
                .get("ttl_ms")
                .and_then(Value::as_u64)
                .or_else(|| {
                    req.query
                        .get("ttl_ms")
                        .and_then(|s| s.parse::<u64>().ok())
                })
                .unwrap_or(DEFAULT_PAIR_TTL_MS);
            match state
                .pairing()
                .mint(&state.host_id, peer_ticket, relay_url, Some(ttl_ms), now_ms())
            {
                Ok(minted) => {
                    write_json(
                        &mut stream,
                        200,
                        "OK",
                        &origin,
                        &json!({
                            "ok": true,
                            "protocol": PAIR_PROTOCOL,
                            "uri": minted.uri,
                            "share_url": minted.share_url,
                            "ticket_id": minted.payload.ticket_id,
                            "host_id": minted.payload.host_id,
                            "device_id": minted.payload.device_id,
                            "peer_ticket": minted.payload.peer_ticket,
                            "relay_url": minted.payload.relay_url,
                            "expires_at_ms": minted.payload.expires_at_ms,
                            "secret_commitment": minted.secret_commitment,
                        }),
                    )
                    .await
                }
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &origin,
                        &json!({ "ok": false, "error": err }),
                    )
                    .await
                }
            }
        }
        ("POST", "/v1/pair/verify") => {
            let body_val = serde_json::from_slice::<Value>(&req.body).unwrap_or(Value::Null);
            let raw_ticket = body_val
                .get("ticket")
                .or_else(|| body_val.get("uri"))
                .and_then(Value::as_str)
                .unwrap_or("");
            match state.pairing().verify_and_redeem(raw_ticket, now_ms()) {
                Ok(verified) => {
                    write_json(
                        &mut stream,
                        200,
                        "OK",
                        &origin,
                        &json!({
                            "ok": true,
                            "protocol": PAIR_PROTOCOL,
                            "ticket_id": verified.payload.ticket_id,
                            "host_id": verified.payload.host_id,
                            "device_id": verified.payload.device_id,
                            "peer_ticket": verified.payload.peer_ticket,
                            "relay_url": verified.payload.relay_url,
                            "expires_at_ms": verified.payload.expires_at_ms,
                            "secret_commitment": verified.secret_commitment,
                        }),
                    )
                    .await
                }
                Err(err) => {
                    let (status, reason) = match &err {
                        crate::pairing::PairingTicketError::Expired { .. } => (410, "Gone"),
                        crate::pairing::PairingTicketError::AlreadyRedeemed { .. } => {
                            (409, "Conflict")
                        }
                        crate::pairing::PairingTicketError::InvalidSignature => {
                            (401, "Unauthorized")
                        }
                        _ => (400, "Bad Request"),
                    };
                    write_json(
                        &mut stream,
                        status,
                        reason,
                        &origin,
                        &json!({ "ok": false, "error": err }),
                    )
                    .await
                }
            }
        }
        // r[impl agents.coordinator.reactive-loop]
        ("GET", "/v1/ext/health") => {
            write_json(
                &mut stream,
                200,
                "OK",
                &origin,
                &json!({
                    "ok": true,
                    "protocol": EXT_ADAPTER_PROTOCOL,
                    "adapter_kind": "memex-agentsd",
                    "online": true,
                    "detail": format!("native coordinator ready on {}", state.host_id),
                    "checked_at_ms": now_ms(),
                }),
            )
            .await
        }
        ("GET", "/v1/ext/items") => {
            let needs_you_only = req
                .query
                .get("status")
                .is_some_and(|s| s.eq_ignore_ascii_case("needs-you"));
            let items = state.coordinator_list_items(needs_you_only);
            write_json(&mut stream, 200, "OK", &origin, &json!({ "items": items })).await
        }
        ("POST", path) if path.starts_with("/v1/ext/items/") && path.ends_with("/reply") => {
            let id_str = path
                .trim_start_matches("/v1/ext/items/")
                .trim_end_matches("/reply");
            let parsed_id = id_str.parse::<u64>().ok();
            let mut update: ItemUpdateRequest = match serde_json::from_slice(&req.body) {
                Ok(u) => u,
                Err(e) => {
                    return write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &origin,
                        &json!({ "code": "validation", "message": e.to_string() }),
                    )
                    .await;
                }
            };
            if let Some(id) = parsed_id {
                update.id = id;
            }
            match state.coordinator_reply_item(&update) {
                Ok((item, wakeup)) => {
                    write_json(
                        &mut stream,
                        200,
                        "OK",
                        &origin,
                        &json!({ "ok": true, "item": item, "wakeup": wakeup }),
                    )
                    .await
                }
                Err(CoordinatorError::VersionConflict { expected, actual }) => {
                    write_json(
                        &mut stream,
                        409,
                        "Conflict",
                        &origin,
                        &json!({
                            "code": "version_conflict",
                            "expected": expected,
                            "actual": actual,
                            "message": format!("Version conflict: expected {expected}, actual {actual}"),
                        }),
                    )
                    .await
                }
                Err(CoordinatorError::ItemNotFound { id }) => {
                    write_json(
                        &mut stream,
                        404,
                        "Not Found",
                        &origin,
                        &json!({ "code": "not_found", "message": format!("item {id} not found") }),
                    )
                    .await
                }
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &origin,
                        &json!({ "code": "validation", "message": err.to_string() }),
                    )
                    .await
                }
            }
        }
        ("GET", "/v1/ext/stream") => {
            let after_seq = req
                .query
                .get("after_seq")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let once = req.query.get("once").is_some_and(|v| v == "1" || v == "true");
            if once {
                let mut body = String::new();
                for ev in state.events_after(None, after_seq) {
                    body.push_str(&format!(
                        "id: {}\nevent: agent_event\ndata: {}\n\n",
                        ev.seq,
                        DaemonState::event_to_json(&ev)
                    ));
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\n\
                     Content-Type: text/event-stream; charset=utf-8\r\n\
                     Content-Length: {}\r\n\
                     Cache-Control: no-cache\r\n\
                     Access-Control-Allow-Origin: {origin}\r\n\
                     Connection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(head.as_bytes()).await?;
                stream.write_all(body.as_bytes()).await?;
                stream.flush().await
            } else {
                serve_sse(state, stream, &origin, None, after_seq).await
            }
        }
        ("POST", "/v1/coordinator/worker_done") => {
            let v = serde_json::from_slice::<Value>(&req.body).unwrap_or(Value::Null);
            let agent_id = v.get("agent_id").and_then(Value::as_str).unwrap_or("");
            let item_id = v.get("item_id").and_then(Value::as_u64);
            let outcome = v
                .get("outcome")
                .and_then(Value::as_str)
                .unwrap_or("succeeded");
            let summary = v.get("summary").and_then(Value::as_str).unwrap_or("");
            match state.coordinator_record_worker_done(agent_id, item_id, outcome, summary) {
                Ok(res) => {
                    write_json(
                        &mut stream,
                        200,
                        "OK",
                        &origin,
                        &json!({ "ok": true, "result": res }),
                    )
                    .await
                }
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &origin,
                        &json!({ "ok": false, "error": err }),
                    )
                    .await
                }
            }
        }
        ("POST", "/v1/coordinator/mail") => {
            let v = serde_json::from_slice::<Value>(&req.body).unwrap_or(Value::Null);
            let kind = v.get("kind").and_then(Value::as_str).unwrap_or("question");
            let from_agent = v
                .get("from_agent")
                .and_then(Value::as_str)
                .unwrap_or("worker");
            let to_agent = v
                .get("to_agent")
                .and_then(Value::as_str)
                .unwrap_or("coordinator");
            let item_id = v.get("item_id").and_then(Value::as_u64);
            let subject = v.get("subject").and_then(Value::as_str).unwrap_or("");
            let body = v.get("body").and_then(Value::as_str).unwrap_or("");
            let severity = v.get("severity").and_then(Value::as_str).unwrap_or("");
            match state
                .coordinator_record_mail(kind, from_agent, to_agent, item_id, subject, body, severity)
            {
                Ok(res) => {
                    write_json(
                        &mut stream,
                        200,
                        "OK",
                        &origin,
                        &json!({ "ok": true, "result": res }),
                    )
                    .await
                }
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &origin,
                        &json!({ "ok": false, "error": err }),
                    )
                    .await
                }
            }
        }
        ("GET", "/v1/coordinator/wakeups") => {
            let after_seq = req
                .query
                .get("after_seq")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            write_json(
                &mut stream,
                200,
                "OK",
                &origin,
                &json!({ "ok": true, "wakeups": state.coordinator_wakeups_after(after_seq) }),
            )
            .await
        }
        ("POST", "/v1/coordinator/cron") => {
            let v = serde_json::from_slice::<Value>(&req.body).unwrap_or(Value::Null);
            let name = v.get("name").and_then(Value::as_str).unwrap_or("");
            let schedule = v.get("schedule").and_then(Value::as_str).unwrap_or("");
            let target_bot = v
                .get("target_bot")
                .and_then(Value::as_str)
                .unwrap_or("coordinator");
            let prompt = v.get("prompt").and_then(Value::as_str).unwrap_or("");
            match state.coordinator_register_cron(name, schedule, target_bot, prompt) {
                Ok(job) => {
                    write_json(
                        &mut stream,
                        200,
                        "OK",
                        &origin,
                        &json!({ "ok": true, "cron": job }),
                    )
                    .await
                }
                Err(err) => {
                    write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &origin,
                        &json!({ "ok": false, "error": err }),
                    )
                    .await
                }
            }
        }
        ("POST", "/v1/coordinator/cron/tick") => {
            let clock: CronClock = match serde_json::from_slice(&req.body) {
                Ok(c) => c,
                Err(e) => {
                    return write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &origin,
                        &json!({ "ok": false, "error": e.to_string() }),
                    )
                    .await;
                }
            };
            let fired = state.coordinator_tick_crons(clock);
            write_json(
                &mut stream,
                200,
                "OK",
                &origin,
                &json!({ "ok": true, "fired": fired }),
            )
            .await
        }
        _ => {
            write_json(
                &mut stream,
                404,
                "Not Found",
                &origin,
                &json!({ "ok": false, "code": "not_found", "error": format!("unknown route {} {}", req.method, req.path) }),
            )
            .await
        }
    }
}

async fn serve_sse(
    state: Arc<DaemonState>,
    mut stream: TcpStream,
    origin: &str,
    agent_filter: Option<String>,
    after_seq: u64,
) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: text/event-stream; charset=utf-8\r\n\
         Cache-Control: no-cache\r\n\
         Connection: keep-alive\r\n\
         Access-Control-Allow-Origin: {origin}\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await?;
    stream.flush().await?;

    let mut rx = state.subscribe_broadcast();
    let mut last_seq = after_seq;

    for ev in state.events_after(agent_filter.as_deref(), after_seq) {
        last_seq = last_seq.max(ev.seq);
        let frame = format!(
            "id: {}\nevent: agent_event\ndata: {}\n\n",
            ev.seq,
            DaemonState::event_to_json(&ev)
        );
        stream.write_all(frame.as_bytes()).await?;
    }
    stream.flush().await?;

    let mut ping = tokio::time::interval(Duration::from_secs(15));
    ping.tick().await;
    loop {
        tokio::select! {
            _ = ping.tick() => {
                stream.write_all(b": keepalive\n\n").await?;
                stream.flush().await?;
            }
            recv = rx.recv() => {
                match recv {
                    Ok(ev) => {
                        if ev.seq <= last_seq {
                            continue;
                        }
                        if let Some(ref want) = agent_filter {
                            if &ev.agent_id != want {
                                continue;
                            }
                        }
                        last_seq = ev.seq;
                        let frame = format!(
                            "id: {}\nevent: agent_event\ndata: {}\n\n",
                            ev.seq,
                            DaemonState::event_to_json(&ev)
                        );
                        stream.write_all(frame.as_bytes()).await?;
                        stream.flush().await?;
                    }
                    Err(RecvError::Lagged(_)) => {
                        for ev in state.events_after(agent_filter.as_deref(), last_seq) {
                            last_seq = last_seq.max(ev.seq);
                            let frame = format!(
                                "id: {}\nevent: agent_event\ndata: {}\n\n",
                                ev.seq,
                                DaemonState::event_to_json(&ev)
                            );
                            stream.write_all(frame.as_bytes()).await?;
                        }
                        stream.flush().await?;
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::AccountStore;
    use crate::auth::GateConfig;

    #[tokio::test]
    async fn refuses_non_loopback_bind_address() {
        let dir = std::env::temp_dir().join(format!("memex-http-test-{}", uuid::Uuid::new_v4()));
        let store = AccountStore::open(dir.clone()).expect("store");
        let st = DaemonState::new("test", GateConfig::dev_loopback("secret"), store);
        let addr: SocketAddr = "0.0.0.0:0".parse().expect("addr");
        let err = serve_http(st, addr, None).await.expect_err("must reject");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn token_auth_checks_header_bearer_and_query() {
        let mut req = ParsedRequest {
            method: "GET".into(),
            path: "/health".into(),
            query: HashMap::new(),
            headers: HashMap::new(),
            body: Vec::new(),
        };
        assert!(token_authorized(&req, None));
        assert!(!token_authorized(&req, Some("tok123")));
        req.headers.insert("x-memex-token".into(), "tok123".into());
        assert!(token_authorized(&req, Some("tok123")));
        req.headers.clear();
        req.headers
            .insert("authorization".into(), "Bearer tok123".into());
        assert!(token_authorized(&req, Some("tok123")));
        req.headers.clear();
        req.query.insert("token".into(), "tok123".into());
        assert!(token_authorized(&req, Some("tok123")));
    }
}
