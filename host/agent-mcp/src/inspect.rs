//! `GET /agent/inspect` — 📡/inspect-tree: every /agent/health field
//! plus the hierarchy a `body:path:prop` selector walks. `pages` and
//! `person` come from the app itself; `tabs` counts `?agent=` tabs
//! across every body Chrome (ps argv, then DevToolsActivePort files).

use crate::state::Bridge;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// The full inspect report for one bridge.
pub async fn report(b: &Bridge, port: u16, version: &str) -> Value {
    let (pages, self_) = tokio::join!(
        b.issue("pages", json!({}), Some(15_000)),
        b.issue("self", json!({"op": "status"}), Some(15_000)),
    );
    let pages = pages.ok();
    let me = self_.ok();
    let tabs = agent_tabs(port).await;
    let health = b.health(port, version).await;
    let page_list = pages.as_ref().and_then(Value::as_array);
    let current = page_list.and_then(|l| {
        l.iter().find(|p| p.get("current").and_then(Value::as_bool).unwrap_or(false))
    });
    json!({
        "ok": true,
        "schema": "nina.inspect/1",
        "name": me.as_ref().and_then(|m| m.get("name")).cloned().unwrap_or(Value::Null),
        "kind": "browser",
        "version": health.get("version").cloned().unwrap_or(Value::Null),
        "pid": health.get("pid").cloned().unwrap_or(Value::Null),
        "port": port,
        "started": health.get("started").cloned().unwrap_or(Value::Null),
        "uptimeS": health.get("uptimeS").cloned().unwrap_or(Value::Null),
        "connected": health.get("connected").cloned().unwrap_or(Value::Null),
        "session": health.get("session").cloned().unwrap_or(Value::Null),
        "queued": health.get("queued").cloned().unwrap_or(Value::Null),
        "inflight": health.get("inflight").cloned().unwrap_or(Value::Null),
        "pollAgeMs": health.get("pollAgeMs").cloned().unwrap_or(Value::Null),
        "link": health.get("link").cloned().unwrap_or(Value::Null),
        "link_change_age_ms": health.get("link_change_age_ms").cloned().unwrap_or(Value::Null),
        "down_reason": health.get("down_reason").cloned().unwrap_or(Value::Null),
        "down_age_s": health.get("down_age_s").cloned().unwrap_or(Value::Null),
        "person": me.as_ref().and_then(|m| m.get("person")).cloned().unwrap_or(Value::Null),
        "page": current.and_then(|p| p.get("name")).cloned().unwrap_or(Value::Null),
        "connection": {
            "up": health.get("connected").cloned().unwrap_or(Value::Null),
            "session": health.get("session").cloned().unwrap_or(Value::Null),
            "poll_age_ms": health.get("pollAgeMs").cloned().unwrap_or(Value::Null),
            "queued": health.get("queued").cloned().unwrap_or(Value::Null),
            "inflight": health.get("inflight").cloned().unwrap_or(Value::Null),
            "link": health.get("link").cloned().unwrap_or(Value::Null),
            "link_change_age_ms": health.get("link_change_age_ms").cloned().unwrap_or(Value::Null),
            "down_reason": health.get("down_reason").cloned().unwrap_or(Value::Null),
            "down_age_s": health.get("down_age_s").cloned().unwrap_or(Value::Null),
        },
        "pages": {
            "count": page_list.map(|l| l.len()),
            "current": current.and_then(|p| p.get("name")).cloned().unwrap_or(Value::Null),
            "names": page_list.map(|l| l.iter().filter_map(|p| p.get("name").cloned()).collect::<Vec<_>>()),
        },
        "debt": {
            "queued": health.get("queued").cloned().unwrap_or(Value::Null),
            "inflight": health.get("inflight").cloned().unwrap_or(Value::Null),
        },
        "tabs": tabs,
    })
}

/// Every body Chrome's CDP port under bots/society — `ps` argv first
/// (`--remote-debugging-port` + `--user-data-dir`), DevToolsActivePort
/// files as a fallback.
fn body_chromes(soc: &std::path::Path) -> BTreeMap<String, u16> {
    let mut out = BTreeMap::new();
    if let Ok(ps) = std::process::Command::new("ps")
        .args(["-axo", "command"])
        .output()
    {
        let text = String::from_utf8_lossy(&ps.stdout).to_string();
        for line in text.lines() {
            if !line.contains("--remote-debugging-port") || !line.contains(soc.to_string_lossy().as_ref()) {
                continue;
            }
            let dir = line
                .split("--user-data-dir=")
                .nth(1)
                .and_then(|s| s.split_whitespace().next());
            let port = line
                .split("--remote-debugging-port=")
                .nth(1)
                .and_then(|s| s.split_whitespace().next())
                .and_then(|s| s.parse::<u16>().ok());
            let (Some(dir), Some(port)) = (dir, port) else { continue };
            let rel = dir.strip_prefix(&format!("{}/", soc.display())).unwrap_or(dir);
            let mut parts = rel.split('/');
            let name = parts.next().unwrap_or("");
            if parts.next() == Some("chrome") && !name.is_empty() {
                out.insert(name.to_string(), port);
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(soc) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let f = e.path().join("chrome").join("DevToolsActivePort");
            if let Ok(text) = std::fs::read_to_string(&f) {
                if let Ok(port) = text.lines().next().unwrap_or("").parse::<u16>() {
                    out.entry(name).or_insert(port);
                }
            }
        }
    }
    out
}

/// One HTTP request for JSON — loopback only, used for CDP /json/list
/// and proxy-mode calls into a bound bridge. Answers (status, body);
/// the caller needs the status — a 404 on /agent/issue means the port
/// is held by a stale bridge, not a dead one.
pub async fn req_json(method: &str, url: &str, body: Option<&Value>, timeout_ms: u64) -> Result<(u16, Value), String> {
    let rest = url.strip_prefix("http://").ok_or("only http:// urls")?;
    let (hostport, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, "/".into()));
    let payload = body.map(serde_json::to_vec).transpose().map_err(|e| e.to_string())?.unwrap_or_default();
    let tok = format!("{}{}", bridge_token_header(hostport), keycard_header(&path));
    let head = match body {
        Some(_) => format!(
            "{method} {path} HTTP/1.1\r\nhost: {hostport}\r\ncontent-type: application/json\r\n{tok}content-length: {}\r\nconnection: close\r\n\r\n",
            payload.len()
        ),
        None => format!("{method} {path} HTTP/1.1\r\nhost: {hostport}\r\n{tok}connection: close\r\n\r\n"),
    };
    let io = async {
        let mut s = TcpStream::connect(hostport).await.map_err(|e| e.to_string())?;
        s.write_all(head.as_bytes()).await.map_err(|e| e.to_string())?;
        s.write_all(&payload).await.map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).await.map_err(|e| e.to_string())?;
        Ok::<Vec<u8>, String>(buf)
    };
    let buf = tokio::time::timeout(Duration::from_millis(timeout_ms), io)
        .await
        .map_err(|_| "timeout".to_string())??;
    let text = String::from_utf8_lossy(&buf).to_string();
    let status: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let (head, body) = match text.split_once("\r\n\r\n") {
        Some((h, b)) => (h.to_string(), b.to_string()),
        None => (text.clone(), String::new()),
    };
    // node answers chunked when no Content-Length is set (agent-mcp.ts's
    // json() does exactly that); decode the framing before the parse.
    let chunked = head
        .split("\r\n")
        .any(|l| l.to_ascii_lowercase().starts_with("transfer-encoding:") && l.to_ascii_lowercase().contains("chunked"));
    let body = if chunked { dechunk(&body) } else { body };
    let v = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    Ok((status, v))
}

/// 🔒/bridge-auth: a thin bridge wants its token, which the thin writes
/// to `$NINA_BRIDGE_DIR/<port>.token` (default `~/.nina/bridge`). The
/// proxy may be bound behind a thin, so send it when one is there; a
/// browser bridge ignores the header. Empty, or one header line.
pub fn bridge_token_header(hostport: &str) -> String {
    let Some(port) = hostport.rsplit_once(':').and_then(|(_, p)| p.parse::<u16>().ok()) else {
        return String::new();
    };
    let dir = match std::env::var_os("NINA_BRIDGE_DIR") {
        Some(d) => std::path::PathBuf::from(d),
        None => match std::env::var_os("HOME") {
            Some(h) => std::path::PathBuf::from(h).join(".nina").join("bridge"),
            None => return String::new(),
        },
    };
    let tok = std::fs::read_to_string(dir.join(format!("{port}.token")))
        .ok()
        .or_else(|| std::env::var("NINA_BRIDGE_TOKEN").ok())
        .unwrap_or_default();
    let tok = tok.trim();
    if tok.is_empty() || !tok.bytes().all(|b| b.is_ascii_hexdigit()) {
        return String::new();
    }
    format!("x-nina-bridge-token: {tok}\r\n")
}

/// The keycard this process holds (`$MEMEX_KEY`), as one header line for
/// a request to a bound bridge's `/agent/` surface. Empty for any other
/// path: `req_json` also reads Chrome's `/json/list`, which must not see
/// the key.
pub fn keycard_header(path: &str) -> String {
    if !path.starts_with("/agent/") {
        return String::new();
    }
    let key = std::env::var(crate::auth::KEY_ENV).unwrap_or_default();
    let key = key.trim();
    let safe = key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if key.is_empty() || !safe {
        return String::new();
    }
    format!("authorization: Bearer {key}\r\n")
}

/// Undo HTTP/1.1 chunked framing: `hex\r\n<data>\r\n` runs ended by a
/// zero-size chunk (trailers after it are dropped).
fn dechunk(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    loop {
        let Some(eol) = b[i..].windows(2).position(|w| w == b"\r\n").map(|p| i + p) else {
            break;
        };
        let Ok(size) = usize::from_str_radix(s[i..eol].trim(), 16) else {
            break;
        };
        i = eol + 2;
        if size == 0 {
            break;
        }
        if i + size > b.len() {
            break;
        }
        out.extend_from_slice(&b[i..i + size]);
        i += size + 2; // skip the chunk's trailing \r\n
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One HTTP GET for JSON — loopback only, used for CDP /json/list and
/// proxy-mode calls into a bound bridge.
pub async fn get_json(url: &str, timeout_ms: u64) -> Result<Value, String> {
    req_json("GET", url, None, timeout_ms).await.map(|(_, v)| v)
}

/// POST JSON, read the JSON answer — the proxy mode's whole client.
pub async fn post_json(url: &str, body: &Value, timeout_ms: u64) -> Result<Value, String> {
    req_json("POST", url, Some(body), timeout_ms).await.map(|(_, v)| v)
}

/// Count `?agent=` tabs across every body Chrome — the tab-crowd gauge.
async fn agent_tabs(my_port: u16) -> Value {
    let soc = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../bots/society");
    let soc = match soc.canonicalize() {
        Ok(p) => p,
        Err(_) => soc,
    };
    let mut out = json!({
        "mine": 0,
        "mine_urls": [],
        "cdp_port": Value::Null,
        "pages": 0,
        "by_profile": {},
    });
    let chromes = body_chromes(&soc);
    if chromes.is_empty() {
        out["error"] = json!(format!("no body Chromes found under {}", soc.display()));
        return out;
    }
    let mut mine = 0usize;
    let mut mine_urls = Vec::new();
    let mut cdp_port = Value::Null;
    let mut pages_total = 0usize;
    let mut by_profile = serde_json::Map::new();
    for (name, cdp) in chromes {
        let url = format!("http://127.0.0.1:{cdp}/json/list");
        let Ok(list) = get_json(&url, 2_000).await else { continue };
        let Some(tabs) = list.as_array() else { continue };
        let pages: Vec<&Value> = tabs
            .iter()
            .filter(|t| t.get("type").and_then(Value::as_str) == Some("page"))
            .collect();
        let agents = pages
            .iter()
            .filter(|t| {
                t.get("url")
                    .and_then(Value::as_str)
                    .map(|u| u.contains("?agent=") || u.contains("&agent="))
                    .unwrap_or(false)
            })
            .count();
        let mine_here: Vec<&Value> = pages
            .iter()
            .filter(|t| {
                t.get("url")
                    .and_then(Value::as_str)
                    .map(|u| u.contains(&format!("agent={my_port}")))
                    .unwrap_or(false)
            })
            .copied()
            .collect();
        by_profile.insert(name.clone(), json!(agents));
        pages_total += pages.len();
        if !mine_here.is_empty() {
            cdp_port = json!(cdp);
            for t in mine_here {
                mine_urls.push(json!(format!(
                    "{name}: {}",
                    t.get("url").and_then(Value::as_str).unwrap_or("").chars().take(120).collect::<String>()
                )));
            }
        }
        mine = mine_urls.len();
    }
    out["mine"] = json!(mine);
    out["mine_urls"] = json!(mine_urls);
    out["cdp_port"] = cdp_port;
    out["pages"] = json!(pages_total);
    out["by_profile"] = Value::Object(by_profile);
    out
}
