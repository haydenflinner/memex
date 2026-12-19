//! Loopback JSON bridge for tty sessions. HTTP/1.0-close, deliberately small:
//! POST spawns/input/resize/close, GET long-polls frames and downloads the
//! recording. The vite dev proxy injects the per-devnet token; the daemon
//! itself binds only loopback.

use crate::session::{Session, SessionConfig};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const MAX_REQ: usize = 1024 * 1024;

pub struct State {
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    agent_map: Mutex<HashMap<String, String>>,
    token: String,
}

struct Req {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

impl Req {
    fn json(&self) -> Result<Value, String> {
        serde_json::from_slice(&self.body).map_err(|e| e.to_string())
    }
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_ascii_lowercase()).map(String::as_str)
    }
}

pub async fn serve(port: u16, token: String) -> std::io::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    let port = listener.local_addr()?.port();
    eprintln!("[ttyd] :{port} bound — Nina tty sessions");
    let state = Arc::new(State {
        sessions: Mutex::new(HashMap::new()),
        agent_map: Mutex::new(HashMap::new()),
        token,
    });
    loop {
        let (sock, _) = listener.accept().await?;
        let state = state.clone();
        tokio::spawn(async move {
            if let Err(e) = handle(sock, state).await {
                eprintln!("[ttyd] conn: {e}");
            }
        });
    }
}

async fn handle(mut sock: TcpStream, state: Arc<State>) -> std::io::Result<()> {
    let Some(req) = read_req(&mut sock).await? else { return Ok(()) };
    if req.method == "OPTIONS" {
        return write_json(&mut sock, 204, &Value::Null).await;
    }
    let out = route(&state, &req).await;
    write_json(&mut sock, 200, &out).await
}

async fn route(state: &Arc<State>, req: &Req) -> Value {
    if req.method == "GET" && req.path == "/__tty/health" {
        return json!({"ok": true, "version": "nina-tty/0.1", "sessions": state.sessions.lock().unwrap().len()});
    }
    let tok = req.header("x-memex-tty-token").or_else(|| req.header("x-nina-tty-token"));
    if tok != Some(state.token.as_str()) {
        return json!({"ok": false, "error": "tty token refused"});
    }
    match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/__tty/spawn") => {
            let body = match req.json() { Ok(v) => v, Err(e) => return err(e) };
            let command = body.get("command").and_then(Value::as_str).unwrap_or("").to_string();
            let agent_id = body.get("agent_id").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
            let cwd = body.get("cwd").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
            let cols = body.get("cols").and_then(Value::as_u64).unwrap_or(80) as u16;
            let rows = body.get("rows").and_then(Value::as_u64).unwrap_or(24) as u16;
            if state.sessions.lock().unwrap().len() >= 16 {
                return err("at most 16 tty sessions per devnet");
            }
            match Session::spawn(SessionConfig { command: command.clone(), cwd, cols, rows }) {
                Ok(session) => {
                    let id = session.id.clone();
                    state.sessions.lock().unwrap().insert(id.clone(), session);
                    if let Some(ref aid) = agent_id {
                        state.agent_map.lock().unwrap().insert(aid.clone(), id.clone());
                    }
                    json!({"ok": true, "id": id, "agent_id": agent_id, "cols": cols, "rows": rows, "command": command})
                },
                Err(e) => err(e),
            }
        },
        ("GET", "/__tty/frame") => {
            let Some(session) = find(state, req) else { return err("unknown tty session") };
            let after = req.query.get("after").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            let ms = req.query.get("ms").and_then(|s| s.parse::<u64>().ok()).unwrap_or(20_000);
            session.frame_after(after, ms).await.json
        },
        ("POST", "/__tty/input") => {
            let Some(session) = find(state, req) else { return err("unknown tty session") };
            let body = match req.json() { Ok(v) => v, Err(e) => return err(e) };
            let data = body.get("data").and_then(Value::as_str).unwrap_or("");
            let bytes = match data_encoding::BASE64.decode(data.as_bytes()) {
                Ok(v) => v,
                Err(e) => return err(format!("input base64: {e}")),
            };
            match session.input(&bytes) { Ok(_) => json!({"ok": true}), Err(e) => err(e) }
        },
        ("POST", "/__tty/resize") => {
            let Some(session) = find(state, req) else { return err("unknown tty session") };
            let body = match req.json() { Ok(v) => v, Err(e) => return err(e) };
            let cols = body.get("cols").and_then(Value::as_u64).unwrap_or(80) as u16;
            let rows = body.get("rows").and_then(Value::as_u64).unwrap_or(24) as u16;
            match session.resize(cols, rows) { Ok(_) => json!({"ok": true}), Err(e) => err(e) }
        },
        ("POST", "/__tty/close") => {
            let Some(session) = find(state, req) else { return err("unknown tty session") };
            session.close();
            state.sessions.lock().unwrap().remove(&session.id);
            state.agent_map.lock().unwrap().retain(|_, sid| sid != &session.id);
            json!({"ok": true})
        },
        ("GET", "/__tty/sessions") => {
            let map = state.agent_map.lock().unwrap().clone();
            let ids: Vec<String> = state.sessions.lock().unwrap().keys().cloned().collect();
            json!({"ok": true, "sessions": ids, "agents": map})
        },
        ("GET", "/__tty/recording") => {
            let Some(session) = find(state, req) else { return err("unknown tty session") };
            session.recording()
        },
        _ => err("not found"),
    }
}

fn find(state: &Arc<State>, req: &Req) -> Option<Arc<Session>> {
    let id = req.query.get("id").cloned().or_else(|| req.json().ok()?.get("id")?.as_str().map(str::to_string))?;
    state.sessions.lock().unwrap().get(&id).cloned()
}

fn err(e: impl Into<String>) -> Value {
    json!({"ok": false, "error": e.into()})
}

async fn read_req(sock: &mut TcpStream) -> std::io::Result<Option<Req>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        let n = sock.read(&mut chunk).await?;
        if n == 0 {
            if buf.is_empty() { return Ok(None) }
            return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "eof mid-head"));
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") { break p + 4 }
        if buf.len() > MAX_REQ { return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "head too large")) }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut it = lines.next().unwrap_or("").split_whitespace();
    let method = it.next().unwrap_or("").to_string();
    let target = it.next().unwrap_or("/").to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let len = headers.get("content-length").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    if head_end + len > MAX_REQ { return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "request too large")) }
    while buf.len() < head_end + len {
        let n = sock.read(&mut chunk).await?;
        if n == 0 { return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "eof mid-body")) }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = buf[head_end..head_end + len].to_vec();
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), parse_query(q)),
        None => (target, HashMap::new()),
    };
    Ok(Some(Req { method, path, query, headers, body }))
}

fn parse_query(q: &str) -> HashMap<String, String> {
    q.split('&').filter(|s| !s.is_empty()).map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (pct(k), pct(v))
    }).collect()
}

fn pct(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

async fn write_json(sock: &mut TcpStream, code: u16, body: &Value) -> std::io::Result<()> {
    let text = serde_json::to_string(body).unwrap_or_else(|_| "null".into());
    let status = match code { 200 => "200 OK", 204 => "204 No Content", _ => "500 Internal Server Error" };
    let head = format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", text.len());
    sock.write_all(head.as_bytes()).await?;
    sock.write_all(text.as_bytes()).await?;
    sock.flush().await
}
