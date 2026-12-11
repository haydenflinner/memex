//! A small HTTP/1.1, by hand, as the thin bridge does it: one request
//! for each connection and no keep-alive. The edge needs four POST
//! doors and two GETs, and a client for a body's bridge on loopback.
//!
//! A read here is never one branch of a `select!`. A request that takes
//! too long loses its connection, and nothing reads that socket again
//! (AGENTS.md, "Async stream cancel-safety").

use serde_json::Value;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// The most a request may carry. A mail with its text fits; a file does
/// not, and the edge takes no files.
pub const MAX_BODY: usize = 1 << 20;
const MAX_HEAD: usize = 16 * 1024;
const READ_LIMIT: Duration = Duration::from_secs(10);

pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// True when the peer is this machine.
    pub local: bool,
}

impl Request {
    pub fn header(&self, name: &str) -> &str {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map_or("", |(_, v)| v.as_str())
    }

    /// The token of `authorization: Bearer <token>`, or "".
    pub fn bearer(&self) -> &str {
        self.header("authorization")
            .strip_prefix("Bearer ")
            .unwrap_or("")
    }

    pub fn json(&self) -> Option<Value> {
        serde_json::from_slice(&self.body).ok()
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

async fn read_request_inner(
    sock: &mut TcpStream,
    local: bool,
) -> Result<Request, (u16, &'static str)> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = find(&buf, b"\r\n\r\n") {
            break i;
        }
        if buf.len() > MAX_HEAD {
            return Err((431, "head too large"));
        }
        let n = sock.read(&mut chunk).await.map_err(|_| (400, "read"))?;
        if n == 0 {
            return Err((400, "closed"));
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = std::str::from_utf8(&buf[..head_end]).map_err(|_| (400, "head"))?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_string();
    let path = first.next().unwrap_or("").to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let len: usize = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    if len > MAX_BODY {
        return Err((413, "body too large"));
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = sock.read(&mut chunk).await.map_err(|_| (400, "read"))?;
        if n == 0 {
            return Err((400, "closed"));
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(len);
    Ok(Request {
        method,
        path,
        headers,
        body,
        local,
    })
}

/// Read one request. On a timeout the caller drops the socket.
pub async fn read_request(sock: &mut TcpStream) -> Result<Request, (u16, &'static str)> {
    let local = sock
        .peer_addr()
        .map(|a| a.ip().is_loopback())
        .unwrap_or(false);
    match tokio::time::timeout(READ_LIMIT, read_request_inner(sock, local)).await {
        Ok(r) => r,
        Err(_) => Err((408, "slow")),
    }
}

pub async fn respond(sock: &mut TcpStream, status: u16, body: &str) {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Error",
    };
    let msg = format!(
        "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = sock.write_all(msg.as_bytes()).await;
    let _ = sock.shutdown().await;
}

/// POST `body` as JSON to `http://<addr><path>` and read the JSON
/// answer. For a body's bridge on loopback: plain HTTP, the answer ends
/// when the peer closes.
pub async fn post_json(
    addr: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &Value,
    limit: Duration,
) -> Result<Value, String> {
    let run = async {
        let mut sock = TcpStream::connect(addr)
            .await
            .map_err(|e| format!("connect {addr}: {e}"))?;
        let _ = sock.set_nodelay(true);
        let text = body.to_string();
        let mut req = format!("POST {path} HTTP/1.1\r\nhost: {addr}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n", text.len());
        for (k, v) in headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str("\r\n");
        req.push_str(&text);
        sock.write_all(req.as_bytes())
            .await
            .map_err(|e| format!("write {addr}: {e}"))?;
        let mut out = Vec::new();
        sock.read_to_end(&mut out)
            .await
            .map_err(|e| format!("read {addr}: {e}"))?;
        let at =
            find(&out, b"\r\n\r\n").ok_or_else(|| format!("{addr}: no HTTP head in the answer"))?;
        let status = std::str::from_utf8(&out[..at])
            .unwrap_or("")
            .split(' ')
            .nth(1)
            .unwrap_or("")
            .to_string();
        let val: Value = serde_json::from_slice(&out[at + 4..])
            .map_err(|e| format!("{addr}{path}: answer is not JSON ({status}): {e}"))?;
        if !status.starts_with('2') {
            return Err(format!("{addr}{path}: {status}: {val}"));
        }
        Ok(val)
    };
    // The whole exchange is under one limit, and a late one loses its
    // socket: nothing reads it again.
    tokio::time::timeout(limit, run)
        .await
        .unwrap_or_else(|_| Err(format!("{addr}{path}: no answer in {limit:?}")))
}

/// GET `http://<addr><path>` and read the JSON answer.
pub async fn get_json(
    addr: &str,
    path: &str,
    headers: &[(&str, &str)],
    limit: Duration,
) -> Result<Value, String> {
    let run = async {
        let mut sock = TcpStream::connect(addr)
            .await
            .map_err(|e| format!("connect {addr}: {e}"))?;
        let mut req = format!("GET {path} HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n");
        for (k, v) in headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str("\r\n");
        sock.write_all(req.as_bytes())
            .await
            .map_err(|e| format!("write {addr}: {e}"))?;
        let mut out = Vec::new();
        sock.read_to_end(&mut out)
            .await
            .map_err(|e| format!("read {addr}: {e}"))?;
        let at =
            find(&out, b"\r\n\r\n").ok_or_else(|| format!("{addr}: no HTTP head in the answer"))?;
        serde_json::from_slice::<Value>(&out[at + 4..])
            .map_err(|e| format!("{addr}{path}: answer is not JSON: {e}"))
    };
    tokio::time::timeout(limit, run)
        .await
        .unwrap_or_else(|_| Err(format!("{addr}{path}: no answer in {limit:?}")))
}
