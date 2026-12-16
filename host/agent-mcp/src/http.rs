//! Hand-rolled HTTP/1.1 — same shape as thin's httpd: one request per
//! conn, no keep-alive (a cancelled watch can't strand a half-read
//! body). Every answer carries ACAO:* for the dev-origin app; an
//! Origin header must name our own loopback/prod origins (the
//! agent-mcp.ts gate, including the `*.localhost` one-chrome rule).

use serde_json::{json, Value};
use std::collections::HashMap;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Max request head + body (matches thin's MAX_REQ; an eval `src`
/// still fits well inside 16 MiB).
const MAX_REQ: usize = 16 * 1024 * 1024;

pub struct Req {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Req {
    pub fn header(&self, name: &str) -> Option<&str> {
        let want = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| k.to_ascii_lowercase() == want)
            .map(|(_, v)| v.as_str())
    }
    pub fn json(&self) -> Result<Value, String> {
        serde_json::from_slice(&self.body).map_err(|e| e.to_string())
    }
    /// The keycard a request carries: `authorization: Bearer <key>`, or
    /// `x-memex-key: <key>`. Never a query parameter: a URL reaches logs.
    pub fn key(&self) -> Option<&str> {
        let bearer = self.header("authorization").and_then(|v| {
            let (scheme, rest) = v.split_once(' ')?;
            scheme.eq_ignore_ascii_case("bearer").then(|| rest.trim())
        });
        bearer.or_else(|| self.header("x-memex-key")).map(str::trim).filter(|k| !k.is_empty())
    }
}

/// Read one request. `None` on a clean close before any bytes.
pub async fn read_req(r: &mut (impl AsyncRead + Unpin)) -> std::io::Result<Option<Req>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    // Head: up to \r\n\r\n.
    let head_end = loop {
        let n = r.read(&mut chunk).await?;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "eof mid-head"));
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(p) = find_seq(&buf, b"\r\n\r\n") {
            break p + 4;
        }
        if buf.len() > MAX_REQ {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "head too large"));
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut it = lines.next().unwrap_or("").split_whitespace();
    let method = it.next().unwrap_or("").to_string();
    let target = it.next().unwrap_or("/").to_string();
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let len: usize = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    if head_end + len > MAX_REQ {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "request too large"));
    }
    while buf.len() < head_end + len {
        let n = r.read(&mut chunk).await?;
        if n == 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "eof mid-body"));
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_REQ {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "request too large"));
        }
    }
    let body = buf[head_end..head_end + len].to_vec();
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), parse_query(q)),
        None => (target, HashMap::new()),
    };
    Ok(Some(Req { method, path: percent_decode(&path), query, headers, body }))
}

fn find_seq(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn parse_query(q: &str) -> HashMap<String, String> {
    q.split('&')
        .filter(|s| !s.is_empty())
        .map(|kv| match kv.split_once('=') {
            Some((k, v)) => (percent_decode(k), percent_decode(v)),
            None => (percent_decode(kv), String::new()),
        })
        .collect()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// JSON response + the agent bridge's CORS triplet.
pub async fn write_json(
    w: &mut (impl AsyncWrite + Unpin),
    code: u16,
    body: &Value,
) -> std::io::Result<()> {
    let text = serde_json::to_string(body).unwrap_or_else(|_| "null".into());
    write_body(w, code, text.as_bytes(), "application/json").await
}

pub async fn write_body(
    w: &mut (impl AsyncWrite + Unpin),
    code: u16,
    body: &[u8],
    content_type: &str,
) -> std::io::Result<()> {
    let status = match code {
        200 => "200 OK",
        201 => "201 Created",
        409 => "409 Conflict",
        204 => "204 No Content",
        400 => "400 Bad Request",
        401 => "401 Unauthorized",
        403 => "403 Forbidden",
        404 => "404 Not Found",
        _ => "500 Internal Server Error",
    };
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\n\
         cache-control: no-store\r\naccess-control-allow-origin: *\r\naccess-control-allow-methods: GET, POST, OPTIONS\r\n\
         access-control-allow-headers: content-type, authorization, x-memex-key\r\nconnection: close\r\n\r\n",
        body.len()
    );
    w.write_all(head.as_bytes()).await?;
    w.write_all(body).await?;
    w.flush().await
}

/// The hosts that serve the app to the public. A page from one of them
/// may drive the bridge only over https: on a hostile network, an http
/// page under a public name can come from anyone.
pub const APP_HOSTS: &[&str] = &["app.vannevar.tech", "nina.family", "vannevar.tech"];

/// The Origin gate (agent-mcp.ts): no header → stdio client or curl,
/// allowed. A header must parse and name localhost, `*.localhost`
/// (one-chrome bodies ride `moose.localhost` etc.), 127.0.0.1, or one of
/// APP_HOSTS over https. Anything else gets 403: a hostile page must not
/// drain the queue or supersede the app's poll.
// r[impl app.agent-mcp.origin]
pub fn origin_ok(origin: Option<&str>) -> bool {
    let Some(o) = origin else { return true };
    let (https, rest) = match o.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None => (false, o.strip_prefix("http://").unwrap_or(o)),
    };
    let host = rest.split('/').next().unwrap_or("").split(':').next().unwrap_or("");
    let loopback = host == "localhost" || host.ends_with(".localhost") || host == "127.0.0.1";
    !host.is_empty() && (loopback || (https && APP_HOSTS.contains(&host)))
}

/// The whole gate for one request. A request that names its origin goes
/// to `origin_ok`. A browser leaves `Origin` off a plain GET for an image
/// or a frame, so another site's `<img src="http://127.0.0.1:4311/agent/cmd">`
/// would pass as curl and take the tab's next command. Such a request
/// carries `Sec-Fetch-Site: cross-site` (or `same-site`), and gets 403.
/// MCP clients, curl, node's fetch and the society's tools send no
/// `Sec-Fetch-Site`. A URL typed into the address bar sends `none`.
// r[impl app.agent-mcp.origin]
pub fn request_ok(origin: Option<&str>, fetch_site: Option<&str>) -> bool {
    match origin {
        Some(_) => origin_ok(origin),
        None => !fetch_site
            .map(|s| s.trim().eq_ignore_ascii_case("cross-site") || s.trim().eq_ignore_ascii_case("same-site"))
            .unwrap_or(false),
    }
}

pub fn err_json(msg: impl std::fmt::Display) -> Value {
    json!({"error": msg.to_string()})
}

/// encodeURIComponent for a path segment — nina://page/{name}.
pub fn percent_encode_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::origin_ok;

    // r[verify app.agent-mcp.origin]
    #[test]
    fn the_app_and_loopback_pass_the_gate() {
        for o in [
            "https://app.vannevar.tech",
            "https://nina.family",
            "https://vannevar.tech",
            "http://localhost:5173",
            "http://127.0.0.1:5191",
            "http://moose.localhost:5173",
        ] {
            assert!(origin_ok(Some(o)), "{o} must pass");
        }
        assert!(origin_ok(None), "no Origin header: an MCP client or curl");
    }

    // r[verify app.agent-mcp.origin]
    #[test]
    fn every_other_origin_is_refused() {
        for o in [
            "https://evil.example",
            // the static site and its other names are not the app
            "https://vannevar.tech",
            "https://www.vannevar.tech",
            // look-alikes of the app's host
            "https://app.vannevar.tech.evil.example",
            "https://evil-app.vannevar.tech",
            "https://appvannevar.tech",
            // a public name over plain http can be anyone's page
            "http://app.vannevar.tech",
            "http://nina.family",
            // sandboxed frames and file pages
            "null",
            "",
        ] {
            assert!(!origin_ok(Some(o)), "{o} must be refused");
        }
    }

    // r[verify app.agent-mcp.origin]
    #[test]
    fn another_sites_image_or_frame_is_refused() {
        use super::request_ok;
        // `<img>` or `<iframe>` on another site: no Origin, marked cross-site
        assert!(!request_ok(None, Some("cross-site")));
        assert!(!request_ok(None, Some("same-site")));
        // MCP clients, curl, node's fetch: no Sec-Fetch-Site at all
        assert!(request_ok(None, None));
        // a URL typed into the address bar
        assert!(request_ok(None, Some("none")));
        // a fetch that names its origin is judged by that origin
        assert!(request_ok(Some("https://app.vannevar.tech"), Some("cross-site")));
        assert!(!request_ok(Some("https://evil.example"), Some("cross-site")));
    }
}
