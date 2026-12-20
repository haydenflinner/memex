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

use crate::ipc::DaemonState;
use crate::protocol::{RpcRequest, RpcResponse, AGENTS_PROTOCOL};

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

    if !token_authorized(&req, expected_token) {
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
