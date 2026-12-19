//! Loopback `llama-server` sidecar and OpenAI-compatible HTTP/SSE client.
//!
//! Uses `std::net::TcpStream` directly so `host/mac/Cargo.toml` stays free of
//! heavy HTTP/TLS crates. Local sidecars always bind to `127.0.0.1:<ephemeral>`.

use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Default idle timeout before unloading the ~18 GB Metal sidecar (10 min).
pub const DEFAULT_IDLE_UNLOAD: Duration = Duration::from_secs(600);

/// Lifecycle state for a model backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidecarState {
    Cold,
    Loading,
    Ready,
    Evicted,
    Error,
}

impl SidecarState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cold => "cold",
            Self::Loading => "loading",
            Self::Ready => "ready",
            Self::Evicted => "evicted",
            Self::Error => "error",
        }
    }
}

/// Pure idle-eviction check used by the timer and unit tests.
pub fn should_idle_unload(last_used: Instant, now: Instant, limit: Duration) -> bool {
    now.checked_duration_since(last_used)
        .is_some_and(|elapsed| elapsed >= limit)
}

/// Ordered candidate locations for `llama-server`.
pub fn candidate_server_paths(
    env_bin: Option<&str>,
    path_env: Option<&str>,
    home: Option<&Path>,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(explicit) = env_bin.map(str::trim).filter(|s| !s.is_empty()) {
        out.push(PathBuf::from(explicit));
    }
    if let Some(paths) = path_env {
        for dir in std::env::split_paths(paths) {
            out.push(dir.join("llama-server"));
        }
    }
    out.push(PathBuf::from("/opt/homebrew/bin/llama-server"));
    if let Some(home) = home {
        out.push(home.join("Library/Application Support/Memex/bin/llama-server"));
    }
    out
}

/// Discover the first existing `llama-server` executable.
pub fn discover_llama_server(
    env_bin: Option<&str>,
    path_env: Option<&str>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    candidate_server_paths(env_bin, path_env, home)
        .into_iter()
        .find(|p| p.is_file())
}

/// Reserve an unused ephemeral port strictly on loopback (`127.0.0.1`).
pub fn pick_loopback_port() -> io::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    Ok(listener.local_addr()?.port())
}

/// Parsed HTTP endpoint for loopback sidecar or optional LAN peer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    pub base_path: String,
}

impl Endpoint {
    pub fn parse_http(raw: &str) -> io::Result<Self> {
        let trimmed = raw.trim().trim_end_matches('/');
        let rest = trimmed.strip_prefix("http://").ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("only http:// endpoints are supported by the raw TCP client: {raw}"),
            )
        })?;
        let (authority, path_part) = match rest.split_once('/') {
            Some((a, p)) => (a, format!("/{}", p.trim_end_matches('/'))),
            None => (rest, String::new()),
        };
        if authority.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("missing host in endpoint: {raw}"),
            ));
        }
        let (host, port) = if let Some((h, p)) = authority.rsplit_once(':') {
            let port = p.parse::<u16>().map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, format!("invalid port: {p}"))
            })?;
            (h.to_string(), port)
        } else {
            (authority.to_string(), 80)
        };
        Ok(Self {
            host,
            port,
            base_path: path_part,
        })
    }

    pub fn loopback(port: u16) -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port,
            base_path: String::new(),
        }
    }

    pub fn full_path(&self, suffix: &str) -> String {
        let normalized = if suffix.starts_with('/') {
            suffix.to_string()
        } else {
            format!("/{suffix}")
        };
        format!("{}{normalized}", self.base_path)
    }

    pub fn host_header(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    fn connect(&self, timeout: Duration) -> io::Result<TcpStream> {
        let addr = (self.host.as_str(), self.port)
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "endpoint did not resolve"))?;
        let stream = TcpStream::connect_timeout(&addr, timeout)?;
        stream.set_read_timeout(Some(Duration::from_secs(120)))?;
        stream.set_write_timeout(Some(Duration::from_secs(15)))?;
        Ok(stream)
    }
}

/// Request parameters for OpenAI-compatible `/v1/chat/completions`.
#[derive(Clone, Debug)]
pub struct ChatRequest {
    pub model: String,
    pub prompt: String,
    pub system: Option<String>,
    pub images: Vec<String>,
    pub max_tokens: u32,
    pub json_schema: Option<Value>,
}

/// Build the OpenAI-compatible JSON body (text + vision `image_url` data URIs
/// + optional JSON schema `response_format`).
pub fn build_chat_payload(req: &ChatRequest) -> Value {
    let mut messages = Vec::new();
    if let Some(sys) = req
        .system
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        messages.push(json!({ "role": "system", "content": sys }));
    }
    if req.images.is_empty() {
        messages.push(json!({ "role": "user", "content": req.prompt }));
    } else {
        let mut parts = vec![json!({ "type": "text", "text": req.prompt })];
        for img in &req.images {
            let url = img.trim();
            if !url.is_empty() {
                parts.push(json!({
                    "type": "image_url",
                    "image_url": { "url": url },
                }));
            }
        }
        messages.push(json!({ "role": "user", "content": parts }));
    }

    let mut body = json!({
        "model": req.model,
        "messages": messages,
        "max_tokens": req.max_tokens,
        "stream": true,
    });
    if let Some(schema) = &req.json_schema {
        body["response_format"] = json!({
            "type": "json_schema",
            "json_schema": { "name": "memex_output", "schema": schema },
        });
    }
    body
}

/// Incremental SSE event parsed from OpenAI-compatible `data: ...` lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SseDelta {
    Token(String),
    Done(Option<String>),
    Ignore,
}

/// Parse a single SSE line from `/v1/chat/completions`.
pub fn parse_sse_line(line: &str) -> SseDelta {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(':') {
        return SseDelta::Ignore;
    }
    let Some(payload) = trimmed.strip_prefix("data:") else {
        return SseDelta::Ignore;
    };
    let data = payload.trim();
    if data == "[DONE]" {
        return SseDelta::Done(None);
    }
    let Ok(val) = serde_json::from_str::<Value>(data) else {
        return SseDelta::Ignore;
    };
    if let Some(choice) = val["choices"].as_array().and_then(|c| c.first()) {
        if let Some(content) = choice["delta"]["content"].as_str() {
            if !content.is_empty() {
                return SseDelta::Token(content.to_string());
            }
        }
        if let Some(text) = choice["text"].as_str() {
            if !text.is_empty() {
                return SseDelta::Token(text.to_string());
            }
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            return SseDelta::Done(Some(reason.to_string()));
        }
    }
    SseDelta::Ignore
}

/// Check `GET /health` against a loopback sidecar or optional LAN peer.
pub fn health_check(endpoint: &Endpoint, timeout: Duration) -> bool {
    let Ok(mut stream) = endpoint.connect(timeout) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let req = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        endpoint.full_path("/health"),
        endpoint.host_header()
    );
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut status_line = String::new();
    let mut reader = BufReader::new(stream);
    if reader.read_line(&mut status_line).is_err() {
        return false;
    }
    status_line.contains(" 200 ") || status_line.contains(" 204 ")
}

/// Read a line while polling `cancel` on read timeouts.
fn read_line_cancellable<R: BufRead>(
    reader: &mut R,
    buf: &mut String,
    cancel: &AtomicBool,
) -> io::Result<usize> {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "aborted"));
        }
        match reader.read_line(buf) {
            Ok(n) => return Ok(n),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                if cancel.load(Ordering::Relaxed) {
                    return Err(io::Error::new(io::ErrorKind::Interrupted, "aborted"));
                }
            }
            Err(e) => return Err(e),
        }
    }
}

/// Read exact bytes while polling `cancel` on read timeouts.
fn read_exact_cancellable<R: BufRead>(
    reader: &mut R,
    buf: &mut [u8],
    cancel: &AtomicBool,
) -> io::Result<()> {
    let mut filled = 0;
    while filled < buf.len() {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "aborted"));
        }
        match reader.read(&mut buf[filled..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "unexpected EOF in chunked body",
                ));
            }
            Ok(n) => filled += n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                if cancel.load(Ordering::Relaxed) {
                    return Err(io::Error::new(io::ErrorKind::Interrupted, "aborted"));
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Read an HTTP chunked or raw body line-by-line and emit SSE deltas.
fn stream_sse_body<R: BufRead>(
    reader: &mut R,
    chunked: bool,
    cancel: &AtomicBool,
    mut on_token: impl FnMut(&str),
) -> io::Result<(String, Option<String>)> {
    let mut full = String::new();
    let mut finish = None;
    let mut line_buf = String::new();
    let mut raw_bytes: Vec<u8> = Vec::new();

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "aborted"));
        }
        if chunked {
            line_buf.clear();
            let n = read_line_cancellable(reader, &mut line_buf, cancel)?;
            if n == 0 {
                break;
            }
            let size_str = line_buf.trim().split(';').next().unwrap_or_default().trim();
            if size_str.is_empty() {
                continue;
            }
            let size = usize::from_str_radix(size_str, 16).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid chunk size: {size_str}"),
                )
            })?;
            if size == 0 {
                break;
            }
            let mut buf = vec![0u8; size];
            read_exact_cancellable(reader, &mut buf, cancel)?;
            // Consume trailing CRLF after chunk payload.
            line_buf.clear();
            let _ = read_line_cancellable(reader, &mut line_buf, cancel)?;
            raw_bytes.extend_from_slice(&buf);
        } else {
            line_buf.clear();
            let n = read_line_cancellable(reader, &mut line_buf, cancel)?;
            if n == 0 {
                break;
            }
            raw_bytes.extend_from_slice(line_buf.as_bytes());
        }

        while let Some(pos) = raw_bytes.iter().position(|&b| b == b'\n') {
            let line = String::from_utf8_lossy(&raw_bytes[..pos]).into_owned();
            raw_bytes.drain(..=pos);
            if cancel.load(Ordering::Relaxed) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "aborted"));
            }
            match parse_sse_line(&line) {
                SseDelta::Token(tok) => {
                    full.push_str(&tok);
                    on_token(&tok);
                }
                SseDelta::Done(reason) => {
                    if finish.is_none() {
                        finish = reason;
                    }
                    return Ok((full, finish));
                }
                SseDelta::Ignore => {}
            }
        }
    }

    if !raw_bytes.is_empty() {
        let tail = String::from_utf8_lossy(&raw_bytes);
        if !tail.trim().is_empty() {
            if let SseDelta::Token(tok) = parse_sse_line(&tail) {
                full.push_str(&tok);
                on_token(&tok);
            }
        }
    }
    Ok((full, finish))
}

/// Stream a chat completion from an OpenAI-compatible `/v1/chat/completions` endpoint.
pub fn stream_chat_completion(
    endpoint: &Endpoint,
    req: &ChatRequest,
    cancel: &Arc<AtomicBool>,
    on_token: impl FnMut(&str),
) -> io::Result<(String, Option<String>)> {
    let mut stream = endpoint.connect(Duration::from_secs(5))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let body = build_chat_payload(req).to_string();
    let http = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        endpoint.full_path("/v1/chat/completions"),
        endpoint.host_header(),
        body.len(),
        body
    );
    stream.write_all(http.as_bytes())?;

    let mut reader = BufReader::new(stream);
    let mut status = String::new();
    read_line_cancellable(&mut reader, &mut status, cancel)?;
    if !status.contains(" 200 ") {
        return Err(io::Error::other(format!(
            "upstream HTTP error: {}",
            status.trim()
        )));
    }
    let mut chunked = false;
    loop {
        let mut header = String::new();
        let n = read_line_cancellable(&mut reader, &mut header, cancel)?;
        if n == 0 || header == "\r\n" || header == "\n" {
            break;
        }
        let lower = header.to_ascii_lowercase();
        if lower.starts_with("transfer-encoding:") && lower.contains("chunked") {
            chunked = true;
        }
    }
    stream_sse_body(&mut reader, chunked, cancel, on_token)
}

/// Managed lazy-spawned `llama-server` process bound to `127.0.0.1`.
pub struct LlamaSidecar {
    child: Option<Child>,
    endpoint: Option<Endpoint>,
    model_id: Option<String>,
    state: SidecarState,
    last_used: Instant,
    last_error: Option<String>,
}

impl Default for LlamaSidecar {
    fn default() -> Self {
        Self::new()
    }
}

impl LlamaSidecar {
    pub fn new() -> Self {
        Self {
            child: None,
            endpoint: None,
            model_id: None,
            state: SidecarState::Cold,
            last_used: Instant::now(),
            last_error: None,
        }
    }

    pub fn state(&self) -> SidecarState {
        self.state
    }

    pub fn endpoint(&self) -> Option<&Endpoint> {
        self.endpoint.as_ref()
    }

    pub fn model_id(&self) -> Option<&str> {
        self.model_id.as_deref()
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn touch(&mut self) {
        self.last_used = Instant::now();
    }

    /// Spawn `llama-server` on an ephemeral loopback port if not already warm.
    pub fn ensure_started(
        &mut self,
        server_bin: &Path,
        model_id: &str,
        model_path: &Path,
        ctx_tokens: u32,
    ) -> io::Result<Endpoint> {
        if self.state == SidecarState::Ready && self.model_id.as_deref() == Some(model_id) {
            if let Some(ep) = self.endpoint.clone() {
                self.touch();
                return Ok(ep);
            }
        }
        self.stop(SidecarState::Cold);
        self.state = SidecarState::Loading;
        let port = pick_loopback_port()?;
        let child = Command::new(server_bin)
            .args([
                "-m",
                &model_path.to_string_lossy(),
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "-c",
                &ctx_tokens.to_string(),
                "-ngl",
                "99",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .inspect_err(|e| {
                self.state = SidecarState::Error;
                self.last_error = Some(e.to_string());
            })?;
        let ep = Endpoint::loopback(port);
        self.child = Some(child);
        self.endpoint = Some(ep.clone());
        self.model_id = Some(model_id.to_string());
        self.last_used = Instant::now();
        self.last_error = None;

        // Wait up to 30s for `/health` on loopback.
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if health_check(&ep, Duration::from_millis(250)) {
                self.state = SidecarState::Ready;
                return Ok(ep);
            }
            if let Some(child) = self.child.as_mut() {
                if let Some(status) = child.try_wait()? {
                    self.stop(SidecarState::Error);
                    let msg = format!("llama-server exited during startup: {status}");
                    self.last_error = Some(msg.clone());
                    return Err(io::Error::other(msg));
                }
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        self.stop(SidecarState::Error);
        let msg = "llama-server health check timed out".to_string();
        self.last_error = Some(msg.clone());
        Err(io::Error::new(io::ErrorKind::TimedOut, msg))
    }

    /// Stop the sidecar immediately and record the target state (`Cold` or `Evicted`).
    pub fn stop(&mut self, next_state: SidecarState) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.endpoint = None;
        self.model_id = None;
        self.state = next_state;
    }

    /// Unload the sidecar if it has exceeded `limit` since its last request.
    pub fn maybe_idle_unload(&mut self, now: Instant, limit: Duration) -> bool {
        if self.child.is_some() && should_idle_unload(self.last_used, now, limit) {
            self.stop(SidecarState::Cold);
            return true;
        }
        false
    }
}

impl Drop for LlamaSidecar {
    fn drop(&mut self) {
        self.stop(SidecarState::Cold);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_line_parser_extracts_tokens_and_done() {
        assert_eq!(parse_sse_line(""), SseDelta::Ignore);
        assert_eq!(parse_sse_line(": keep-alive"), SseDelta::Ignore);
        assert_eq!(
            parse_sse_line(r#"data: {"choices":[{"delta":{"content":"Hel"}}]}"#),
            SseDelta::Token("Hel".to_string())
        );
        assert_eq!(
            parse_sse_line(r#"data: {"choices":[{"delta":{},"finish_reason":"stop"}]}"#),
            SseDelta::Done(Some("stop".to_string()))
        );
        assert_eq!(parse_sse_line("data: [DONE]"), SseDelta::Done(None));
    }

    fn encode_chunk(payload: &str) -> String {
        format!("{:x}\r\n{}\r\n", payload.len(), payload)
    }

    #[test]
    fn stream_sse_body_handles_chunked_and_abort() {
        let raw = format!(
            "{}{}{}0\r\n\r\n",
            encode_chunk("data: {\"choices\":[{\"delta\":{\"content\":\"Hi \"}}]}\n\n"),
            encode_chunk("data: {\"choices\":[{\"delta\":{\"content\":\"there\"}}]}\n\n"),
            encode_chunk("data: [DONE]\n\n"),
        );
        let mut cursor = BufReader::new(raw.as_bytes());
        let cancel = AtomicBool::new(false);
        let mut tokens = Vec::new();
        let (full, _) = stream_sse_body(&mut cursor, true, &cancel, |t| {
            tokens.push(t.to_string());
        })
        .unwrap();
        assert_eq!(full, "Hi there");
        assert_eq!(tokens, vec!["Hi ", "there"]);

        let mut cursor2 = BufReader::new(raw.as_bytes());
        let cancelled = AtomicBool::new(true);
        let err = stream_sse_body(&mut cursor2, true, &cancelled, |_| {}).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn loopback_mock_openai_sse_streams_vision_schema_cancel_and_idle_unload() {
        use std::io::Read;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = std::thread::spawn(move || {
            for idx in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                reader.read_line(&mut req_line).unwrap();
                assert!(req_line.starts_with("POST /v1/chat/completions "));
                let mut content_len = 0usize;
                loop {
                    let mut hdr = String::new();
                    reader.read_line(&mut hdr).unwrap();
                    if hdr == "\r\n" || hdr == "\n" || hdr.is_empty() {
                        break;
                    }
                    let lower = hdr.to_ascii_lowercase();
                    if let Some(rest) = lower.strip_prefix("content-length:") {
                        content_len = rest.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0u8; content_len];
                reader.read_exact(&mut body).unwrap();
                let parsed: Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(parsed["stream"], true);
                assert_eq!(parsed["messages"][1]["content"][1]["type"], "image_url");
                assert_eq!(parsed["response_format"]["type"], "json_schema");

                let hdrs = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                stream.write_all(hdrs.as_bytes()).unwrap();
                if idx == 0 {
                    let c1 = encode_chunk(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"{\\\"ok\\\":\"}}]}\n\n",
                    );
                    let c2 = encode_chunk(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"true}\"}}]}\n\n",
                    );
                    let c3 = encode_chunk("data: [DONE]\n\n");
                    stream.write_all(c1.as_bytes()).unwrap();
                    stream.flush().unwrap();
                    stream.write_all(c2.as_bytes()).unwrap();
                    stream.flush().unwrap();
                    stream.write_all(c3.as_bytes()).unwrap();
                    stream.write_all(b"0\r\n\r\n").unwrap();
                    stream.flush().unwrap();
                } else {
                    let c1 = encode_chunk(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"first\"}}]}\n\n",
                    );
                    let _ = stream.write_all(c1.as_bytes());
                    let _ = stream.flush();
                    // Hold the socket open briefly so the client mid-stream cancel fires.
                    std::thread::sleep(Duration::from_millis(600));
                }
            }
        });

        let ep = Endpoint::loopback(port);
        let req = ChatRequest {
            model: "muse-glimmer-30b-q4".into(),
            prompt: "Return JSON".into(),
            system: Some("Strict JSON".into()),
            images: vec!["data:image/png;base64,iVBORw0KGgo=".into()],
            max_tokens: 64,
            json_schema: Some(
                json!({ "type": "object", "properties": { "ok": { "type": "boolean" } } }),
            ),
        };

        // 1. Full chunked SSE stream with vision + JSON schema.
        let cancel = Arc::new(AtomicBool::new(false));
        let mut tokens = Vec::new();
        let (full, _) = stream_chat_completion(&ep, &req, &cancel, |tok| {
            tokens.push(tok.to_string());
        })
        .unwrap();
        assert_eq!(tokens, vec!["{\"ok\":", "true}"]);
        assert_eq!(full, "{\"ok\":true}");

        // 2. Mid-stream cancel after receiving the first token.
        let cancel2 = Arc::new(AtomicBool::new(false));
        let cancel2_cb = Arc::clone(&cancel2);
        let mut seen = Vec::new();
        let err = stream_chat_completion(&ep, &req, &cancel2, |tok| {
            seen.push(tok.to_string());
            cancel2_cb.store(true, Ordering::Relaxed);
        })
        .unwrap_err();
        assert_eq!(seen, vec!["first"]);
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);

        server.join().unwrap();

        // 3. Idle unload stops a live child process and transitions to Cold.
        let mut sidecar = LlamaSidecar::new();
        let child = Command::new("/bin/sleep")
            .arg("60")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        sidecar.child = Some(child);
        sidecar.state = SidecarState::Ready;
        sidecar.last_used = Instant::now() - Duration::from_secs(601);
        assert!(sidecar.maybe_idle_unload(Instant::now(), DEFAULT_IDLE_UNLOAD));
        assert_eq!(sidecar.state(), SidecarState::Cold);
        assert!(sidecar.child.is_none());
    }

    #[test]
    fn chat_payload_supports_vision_and_json_schema() {
        let req = ChatRequest {
            model: "muse-glimmer-30b-q4".into(),
            prompt: "Describe this sketch".into(),
            system: Some("Be brief".into()),
            images: vec!["data:image/png;base64,AAAA".into()],
            max_tokens: 128,
            json_schema: Some(json!({ "type": "object" })),
        };
        let body = build_chat_payload(&req);
        assert_eq!(body["stream"], true);
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][1]["content"][1]["type"], "image_url");
        assert_eq!(
            body["messages"][1]["content"][1]["image_url"]["url"],
            "data:image/png;base64,AAAA"
        );
        assert_eq!(body["response_format"]["type"], "json_schema");
    }

    #[test]
    fn idle_unload_triggers_at_limit() {
        let t0 = Instant::now();
        assert!(!should_idle_unload(
            t0,
            t0 + Duration::from_secs(599),
            DEFAULT_IDLE_UNLOAD
        ));
        assert!(should_idle_unload(
            t0,
            t0 + Duration::from_secs(600),
            DEFAULT_IDLE_UNLOAD
        ));
    }

    #[test]
    fn endpoint_parse_and_discovery_order() {
        let ep = Endpoint::parse_http("http://192.0.2.9:8080/api/").unwrap();
        assert_eq!(ep.host, "192.0.2.9");
        assert_eq!(ep.port, 8080);
        assert_eq!(
            ep.full_path("/v1/chat/completions"),
            "/api/v1/chat/completions"
        );

        let list = candidate_server_paths(
            Some("/custom/llama-server"),
            Some("/usr/local/bin"),
            Some(Path::new("/Users/test")),
        );
        assert_eq!(list[0], PathBuf::from("/custom/llama-server"));
        assert!(
            list.iter()
                .any(|p| p == Path::new("/opt/homebrew/bin/llama-server"))
        );
        assert!(list.iter().any(|p| {
            p.to_string_lossy()
                .contains("Application Support/Memex/bin/llama-server")
        }));
    }

    #[test]
    fn loopback_port_is_ephemeral_and_available() {
        let port = pick_loopback_port().unwrap();
        assert!(port > 0);
    }
}
