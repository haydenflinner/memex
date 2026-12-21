//! Generic loopback HTTP+SSE client for `ExternalDaemonAdapter` / `memex-agentsd`.
//!
//! Connects strictly to loopback (`127.0.0.1` / `localhost` / `[::1]`) using
//! bearer token auth and exponential backoff starting from `DISCONNECTED`.

use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Default loopback endpoint for the local agent daemon.
pub const DEFAULT_DAEMON_ADDR: &str = "127.0.0.1:8793";

/// Connection health state shown in the Full-App Mode header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DaemonState {
    Disconnected,
    Connecting,
    Connected,
}

impl DaemonState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Disconnected => "DISCONNECTED",
            Self::Connecting => "Connecting",
            Self::Connected => "Working",
        }
    }
}

/// Exponential reconnect backoff tracker.
#[derive(Clone, Debug)]
pub struct ReconnectBackoff {
    attempt: u32,
    base_ms: u64,
    cap_ms: u64,
}

impl ReconnectBackoff {
    pub fn new(base_ms: u64, cap_ms: u64) -> Self {
        Self {
            attempt: 0,
            base_ms: base_ms.max(50),
            cap_ms: cap_ms.max(base_ms.max(50)),
        }
    }

    pub fn next_delay(&mut self) -> Duration {
        let shift = self.attempt.min(10);
        let mult = 1u64 << shift;
        let ms = self.base_ms.saturating_mul(mult).min(self.cap_ms);
        self.attempt = self.attempt.saturating_add(1);
        Duration::from_millis(ms)
    }

    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    pub fn attempts(&self) -> u32 {
        self.attempt
    }
}

/// Compact event row rendered inside View 1 (Agent Chat timeline).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineRow {
    pub id: String,
    pub kind: String,
    pub summary: String,
    pub detail: Option<String>,
    pub timestamp: String,
    pub collapsed: bool,
}

/// One radio option inside a `Needs you` decision step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionOption {
    pub id: String,
    pub label: String,
    pub recommended: bool,
    pub is_other: bool,
}

/// One tabbed step inside a `Needs you` decision card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionStep {
    pub tab_label: String,
    pub question: String,
    pub options: Vec<DecisionOption>,
    pub selected_option: Option<usize>,
}

/// Full-screen `Needs you` decision item rendered in View 2.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionItem {
    pub number: u32,
    pub title: String,
    pub description: String,
    pub status: String,
    pub chat_label: String,
    pub steps: Vec<DecisionStep>,
}

/// Minimal parsed SSE frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SseFrame {
    pub id: Option<String>,
    pub event: Option<String>,
    pub data: String,
}

/// Parse one SSE message block separated by blank lines.
pub fn parse_sse_block(block: &str) -> Option<SseFrame> {
    let mut id = None;
    let mut event = None;
    let mut data_lines = Vec::new();
    for line in block.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() || trimmed.starts_with(':') {
            continue;
        }
        if let Some(v) = trimmed.strip_prefix("id:") {
            id = Some(v.trim().to_owned());
        } else if let Some(v) = trimmed.strip_prefix("event:") {
            event = Some(v.trim().to_owned());
        } else if let Some(v) = trimmed.strip_prefix("data:") {
            data_lines.push(v.trim_start().to_owned());
        }
    }
    if data_lines.is_empty() {
        return None;
    }
    Some(SseFrame {
        id,
        event,
        data: data_lines.join("\n"),
    })
}

/// Loopback-only HTTP+SSE adapter client.
pub struct ExternalDaemonClient {
    pub addr: String,
    pub token: Option<String>,
    pub state: DaemonState,
    pub backoff: ReconnectBackoff,
    pub last_seq: u64,
}

impl ExternalDaemonClient {
    pub fn new(addr: impl Into<String>, token: Option<String>) -> Self {
        Self {
            addr: addr.into(),
            token,
            state: DaemonState::Disconnected,
            backoff: ReconnectBackoff::new(250, 15_000),
            last_seq: 0,
        }
    }

    pub fn is_loopback_target(&self) -> bool {
        let stripped = self
            .addr
            .strip_prefix("http://")
            .unwrap_or(self.addr.as_str());
        let host = stripped.split('/').next().unwrap_or("");
        host.starts_with("127.0.0.1") || host.starts_with("localhost") || host.starts_with("[::1]")
    }

    /// Perform a loopback GET request with short timeout so callers can probe
    /// daemon availability without blocking UI frames.
    pub fn get_json(&mut self, path: &str) -> Result<serde_json::Value, String> {
        if !self.is_loopback_target() {
            self.state = DaemonState::Disconnected;
            return Err(format!(
                "refusing non-loopback daemon address: {}",
                self.addr
            ));
        }
        let host_port = self
            .addr
            .strip_prefix("http://")
            .unwrap_or(self.addr.as_str())
            .split('/')
            .next()
            .unwrap_or(DEFAULT_DAEMON_ADDR);

        self.state = DaemonState::Connecting;
        let mut stream = TcpStream::connect(host_port).map_err(|e| {
            self.state = DaemonState::Disconnected;
            let _ = self.backoff.next_delay();
            format!("daemon connect {host_port}: {e}")
        })?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));

        let auth_hdr = self
            .token
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {host_port}\r\n{auth_hdr}Connection: close\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).map_err(|e| {
            self.state = DaemonState::Disconnected;
            format!("daemon write: {e}")
        })?;

        let mut reader = BufReader::new(stream);
        let mut status_line = String::new();
        reader
            .read_line(&mut status_line)
            .map_err(|e| format!("daemon read status: {e}"))?;
        let mut header_line = String::new();
        loop {
            header_line.clear();
            let n = reader
                .read_line(&mut header_line)
                .map_err(|e| format!("daemon read header: {e}"))?;
            if n == 0 || header_line == "\r\n" || header_line == "\n" {
                break;
            }
        }
        let mut body = String::new();
        reader
            .read_to_string(&mut body)
            .map_err(|e| format!("daemon read body: {e}"))?;

        if !status_line.contains(" 200 ") {
            self.state = DaemonState::Disconnected;
            return Err(format!("daemon status: {}", status_line.trim()));
        }
        let parsed: serde_json::Value =
            serde_json::from_str(&body).map_err(|e| format!("daemon json: {e}"))?;
        self.state = DaemonState::Connected;
        self.backoff.reset();
        Ok(parsed)
    }

    /// Perform a loopback HTTP POST with a JSON body and parse the JSON reply.
    pub fn post_json(
        &mut self,
        path: &str,
        payload: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        if !self.is_loopback_target() {
            self.state = DaemonState::Disconnected;
            return Err(format!(
                "refusing non-loopback daemon address: {}",
                self.addr
            ));
        }
        let host_port = self
            .addr
            .strip_prefix("http://")
            .unwrap_or(self.addr.as_str())
            .split('/')
            .next()
            .unwrap_or(DEFAULT_DAEMON_ADDR);

        let payload_bytes =
            serde_json::to_vec(payload).map_err(|e| format!("daemon encode json: {e}"))?;
        let mut stream = TcpStream::connect(host_port).map_err(|e| {
            self.state = DaemonState::Disconnected;
            let _ = self.backoff.next_delay();
            format!("daemon connect {host_port}: {e}")
        })?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(1200)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(600)));

        let auth_hdr = self
            .token
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();
        let req_head = format!(
            "POST {path} HTTP/1.1\r\nHost: {host_port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{auth_hdr}Connection: close\r\n\r\n",
            payload_bytes.len()
        );
        let mut req_buf = Vec::with_capacity(req_head.len() + payload_bytes.len());
        req_buf.extend_from_slice(req_head.as_bytes());
        req_buf.extend_from_slice(&payload_bytes);
        stream.write_all(&req_buf).map_err(|e| {
            self.state = DaemonState::Disconnected;
            format!("daemon write: {e}")
        })?;

        let mut reader = BufReader::new(stream);
        let mut status_line = String::new();
        reader
            .read_line(&mut status_line)
            .map_err(|e| format!("daemon read status: {e}"))?;
        let mut header_line = String::new();
        loop {
            header_line.clear();
            let n = reader
                .read_line(&mut header_line)
                .map_err(|e| format!("daemon read header: {e}"))?;
            if n == 0 || header_line == "\r\n" || header_line == "\n" {
                break;
            }
        }
        let mut body = String::new();
        reader
            .read_to_string(&mut body)
            .map_err(|e| format!("daemon read body: {e}"))?;

        let ok_2xx = status_line.contains(" 200 ")
            || status_line.contains(" 201 ")
            || status_line.contains(" 202 ");
        if !ok_2xx {
            return Err(format!("daemon status: {}", status_line.trim()));
        }
        let parsed: serde_json::Value = if body.trim().is_empty() {
            serde_json::json!({ "ok": true })
        } else {
            serde_json::from_str(&body).map_err(|e| format!("daemon json: {e}"))?
        };
        self.state = DaemonState::Connected;
        self.backoff.reset();
        Ok(parsed)
    }

    /// Submit a chat message to the loopback adapter (`POST /v1/ext/messages`).
    pub fn send_message(&mut self, chat_id: &str, text: &str) -> Result<serde_json::Value, String> {
        let payload = serde_json::json!({
            "chat_id": chat_id,
            "text": text,
        });
        self.post_json("/v1/ext/messages", &payload)
    }

    /// Submit a decision reply to the loopback adapter (`POST /v1/ext/items/{id}/reply`).
    pub fn reply_decision(
        &mut self,
        item_number: u32,
        option_id: &str,
    ) -> Result<serde_json::Value, String> {
        let path = format!("/v1/ext/items/{item_number}/reply");
        let payload = serde_json::json!({
            "id": item_number,
            "selected_options": [option_id],
        });
        self.post_json(&path, &payload)
    }

    /// Open a loopback SSE stream (e.g. `/events`) and invoke `on_frame` for
    /// each parsed SSE block until EOF, error, or `stop` becomes true.
    pub fn stream_sse<F>(
        &mut self,
        path: &str,
        stop: &AtomicBool,
        mut on_frame: F,
    ) -> Result<(), String>
    where
        F: FnMut(SseFrame),
    {
        if !self.is_loopback_target() {
            self.state = DaemonState::Disconnected;
            return Err(format!(
                "refusing non-loopback daemon address: {}",
                self.addr
            ));
        }
        let host_port = self
            .addr
            .strip_prefix("http://")
            .unwrap_or(self.addr.as_str())
            .split('/')
            .next()
            .unwrap_or(DEFAULT_DAEMON_ADDR);

        self.state = DaemonState::Connecting;
        let mut stream = TcpStream::connect(host_port).map_err(|e| {
            self.state = DaemonState::Disconnected;
            let _ = self.backoff.next_delay();
            format!("daemon sse connect {host_port}: {e}")
        })?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));

        let auth_hdr = self
            .token
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {host_port}\r\nAccept: text/event-stream\r\n{auth_hdr}Connection: keep-alive\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).map_err(|e| {
            self.state = DaemonState::Disconnected;
            format!("daemon sse write: {e}")
        })?;

        let mut reader = BufReader::new(stream);
        let mut status_line = String::new();
        reader
            .read_line(&mut status_line)
            .map_err(|e| format!("daemon sse status: {e}"))?;
        if !status_line.contains(" 200 ") {
            self.state = DaemonState::Disconnected;
            return Err(format!("daemon sse status: {}", status_line.trim()));
        }
        let mut header_line = String::new();
        loop {
            header_line.clear();
            let n = reader
                .read_line(&mut header_line)
                .map_err(|e| format!("daemon sse header: {e}"))?;
            if n == 0 || header_line == "\r\n" || header_line == "\n" {
                break;
            }
        }

        self.state = DaemonState::Connected;
        self.backoff.reset();

        let mut block = String::new();
        let mut line = String::new();
        while !stop.load(Ordering::Relaxed) {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    if line == "\n" || line == "\r\n" {
                        if let Some(frame) = parse_sse_block(&block) {
                            if let Some(id_num) =
                                frame.id.as_deref().and_then(|s| s.parse::<u64>().ok())
                            {
                                self.last_seq = self.last_seq.max(id_num);
                            }
                            on_frame(frame);
                        }
                        block.clear();
                    } else {
                        block.push_str(&line);
                    }
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut =>
                {
                    continue;
                }
                Err(e) => {
                    self.state = DaemonState::Disconnected;
                    return Err(format!("daemon sse read: {e}"));
                }
            }
        }
        if !block.is_empty() {
            if let Some(frame) = parse_sse_block(&block) {
                on_frame(frame);
            }
        }
        Ok(())
    }
}

/// Non-blocking update published by [`DaemonPoller`] to the UI thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DaemonUpdate {
    StateChanged(DaemonState),
    SseEvent(SseFrame),
}

/// Background SSE + health poll worker that keeps all socket I/O off the UI thread.
pub struct DaemonPoller {
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<DaemonState>>,
    rx: mpsc::Receiver<DaemonUpdate>,
    join: Option<JoinHandle<()>>,
}

impl DaemonPoller {
    pub fn spawn(addr: impl Into<String>, token: Option<String>) -> Self {
        Self::spawn_with_paths(addr, token, "/health", "/events")
    }

    pub fn spawn_with_paths(
        addr: impl Into<String>,
        token: Option<String>,
        health_path: impl Into<String>,
        sse_path: impl Into<String>,
    ) -> Self {
        let addr = addr.into();
        let health_path = health_path.into();
        let sse_path = sse_path.into();
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(DaemonState::Disconnected));
        let (tx, rx) = mpsc::sync_channel::<DaemonUpdate>(256);

        let stop_bg = Arc::clone(&stop);
        let state_bg = Arc::clone(&state);
        let join = thread::Builder::new()
            .name("memex-gpui-daemon-poller".into())
            .spawn(move || {
                let mut client = ExternalDaemonClient::new(addr, token);
                let set_state = |next: DaemonState| {
                    if let Ok(mut guard) = state_bg.lock() {
                        if *guard != next {
                            *guard = next;
                            let _ = tx.try_send(DaemonUpdate::StateChanged(next));
                        }
                    }
                };
                if !client.is_loopback_target() {
                    set_state(DaemonState::Disconnected);
                    return;
                }
                while !stop_bg.load(Ordering::Relaxed) {
                    set_state(DaemonState::Connecting);
                    let healthy = client.get_json(&health_path).is_ok();
                    if healthy {
                        set_state(DaemonState::Connected);
                        let _ = client.stream_sse(&sse_path, &stop_bg, |frame| {
                            let _ = tx.try_send(DaemonUpdate::SseEvent(frame));
                        });
                    }
                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    set_state(DaemonState::Disconnected);
                    let wait = client.backoff.next_delay();
                    let deadline = Instant::now() + wait;
                    while !stop_bg.load(Ordering::Relaxed) && Instant::now() < deadline {
                        thread::sleep(Duration::from_millis(25));
                    }
                }
            })
            .ok();

        Self {
            stop,
            state,
            rx,
            join,
        }
    }

    /// Current daemon state without blocking.
    pub fn state(&self) -> DaemonState {
        self.state
            .lock()
            .map(|g| *g)
            .unwrap_or(DaemonState::Disconnected)
    }

    /// Drain pending updates without blocking the UI thread.
    pub fn drain_updates(&self) -> Vec<DaemonUpdate> {
        let mut out = Vec::new();
        while let Ok(u) = self.rx.try_recv() {
            out.push(u);
        }
        out
    }

    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for DaemonPoller {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn backoff_doubles_and_caps() {
        let mut b = ReconnectBackoff::new(200, 1000);
        assert_eq!(b.next_delay(), Duration::from_millis(200));
        assert_eq!(b.next_delay(), Duration::from_millis(400));
        assert_eq!(b.next_delay(), Duration::from_millis(800));
        assert_eq!(b.next_delay(), Duration::from_millis(1000));
        b.reset();
        assert_eq!(b.attempts(), 0);
        assert_eq!(b.next_delay(), Duration::from_millis(200));
    }

    #[test]
    fn sse_parser_ignores_comments_and_joins_data() {
        let raw = ": keepalive\nid: 42\nevent: agent_event\ndata: {\"ok\":true}\ndata: line2\n";
        let frame = parse_sse_block(raw).expect("sse frame");
        assert_eq!(frame.id.as_deref(), Some("42"));
        assert_eq!(frame.event.as_deref(), Some("agent_event"));
        assert_eq!(frame.data, "{\"ok\":true}\nline2");
        assert!(parse_sse_block(": ping only\n").is_none());
    }

    #[test]
    fn rejects_non_loopback_target() {
        let mut client = ExternalDaemonClient::new("10.0.0.5:8793", None);
        assert!(!client.is_loopback_target());
        let err = client.get_json("/health").expect_err("must reject");
        assert!(err.contains("non-loopback"));
        assert_eq!(client.state, DaemonState::Disconnected);
    }

    #[test]
    fn background_poller_streams_health_and_sse_over_loopback() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr").to_string();
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0u8; 512];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.starts_with("GET /health ") {
                    let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"ok\":true}";
                    let _ = stream.write_all(resp.as_bytes());
                } else if req.starts_with("GET /events ") {
                    let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\nid: 7\nevent: ping\ndata: {\"seq\":7}\n\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });

        let mut poller = DaemonPoller::spawn(addr, Some("secret-tok".into()));
        let mut saw_connected = false;
        let mut saw_sse = false;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !(saw_connected && saw_sse) {
            for u in poller.drain_updates() {
                match u {
                    DaemonUpdate::StateChanged(DaemonState::Connected) => saw_connected = true,
                    DaemonUpdate::SseEvent(f) if f.id.as_deref() == Some("7") => saw_sse = true,
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(15));
        }
        poller.shutdown();
        let _ = server.join();
        assert!(
            saw_connected,
            "expected connected state from loopback /health"
        );
        assert!(saw_sse, "expected SSE frame id=7 from loopback /events");
    }

    #[test]
    fn post_json_sends_payload_over_loopback_and_rejects_remote() {
        let mut remote = ExternalDaemonClient::new("10.0.0.5:8793", None);
        let err = remote
            .post_json("/v1/ext/messages", &serde_json::json!({ "text": "hi" }))
            .expect_err("must reject non-loopback POST");
        assert!(err.contains("non-loopback"));

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr").to_string();
        let server = thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return String::new();
            };
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"ok\":true,\"id\":\"m-1\"}";
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Write);
            req
        });

        let mut client = ExternalDaemonClient::new(addr, Some("tok-123".into()));
        let reply = client
            .send_message("home", "hello daemon")
            .expect("loopback POST succeeds");
        let captured = server.join().expect("server thread");
        assert!(captured.starts_with("POST /v1/ext/messages HTTP/1.1"));
        assert!(captured.contains("Authorization: Bearer tok-123"));
        assert!(captured.contains("\"hello daemon\""));
        assert_eq!(reply["ok"], serde_json::json!(true));
        assert_eq!(client.state, DaemonState::Connected);
    }
}
