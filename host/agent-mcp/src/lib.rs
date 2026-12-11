#![recursion_limit = "256"]
//! literate-agent-mcp — the live-app agent bridge in Rust.
//!
//! The app can't listen (browsers only dial out), so the direction is
//! inverted: the app long-polls `GET /agent/cmd` and answers through
//! `POST /agent/res`; `POST /agent/issue` and the MCP stdio half queue
//! commands and collect results. Port of `host/web/scripts/agent-mcp.ts`
//! — 🖥️/console/mcp-rust.

pub mod code_graph;
pub mod http;
pub mod inspect;
pub mod mcp;
pub mod state;
pub mod tools;

pub use state::Bridge;

use serde_json::{json, Value};
use tokio::net::TcpListener;

pub const VERSION: &str = "0.3";

/// The port the bridge serves without `--port` or `$NINA_AGENT_PORT`.
/// A production build of the app dials only this port (`AGENT_PORT` in
/// host/web/src/agent.ts), and its CSP opens only this one.
/// host/web/test/csp.test.ts reads this line and checks that they agree.
pub const DEFAULT_PORT: u16 = 4311;

/// Serve the bridge on a bound listener until it dies.
pub async fn serve(listener: TcpListener, bridge: Bridge) -> std::io::Result<()> {
    let port = listener.local_addr()?.port();
    eprintln!("[agent-mcp] :{port} bound — serving as bridge");
    loop {
        let (sock, _) = listener.accept().await?;
        let b = bridge.clone();
        tokio::spawn(async move {
            if let Err(e) = handle(sock, b, port).await {
                eprintln!("[agent-mcp] conn: {e}");
            }
        });
    }
}

async fn handle(sock: tokio::net::TcpStream, bridge: Bridge, port: u16) -> std::io::Result<()> {
    let (mut rd, mut wr) = sock.into_split();
    let req = match http::read_req(&mut rd).await? {
        Some(r) => r,
        None => return Ok(()),
    };
    if !http::request_ok(req.header("origin"), req.header("sec-fetch-site")) {
        return http::write_json(&mut wr, 403, &http::err_json("origin refused")).await;
    }
    if req.method == "OPTIONS" {
        return http::write_json(&mut wr, 204, &Value::Null).await;
    }
    let b = &bridge;
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/agent/health") => {
            http::write_json(&mut wr, 200, &b.health(port, VERSION).await).await
        }
        ("GET", "/agent/inspect") => {
            let body = inspect::report(b, port, VERSION).await;
            http::write_json(&mut wr, 200, &body).await
        }
        ("GET", "/agent/cmd") => {
            let link = match req.query.get("link").map(String::as_str) {
                Some("up") => Some(true),
                Some("down") => Some(false),
                _ => None,
            };
            let session = req.query.get("s").cloned().unwrap_or_else(|| "anon".into());
            let cmd = b.poll_cmd_io(&session, link, Some(&mut rd)).await;
            http::write_json(&mut wr, 200, &cmd.json()).await
        }
        ("POST", "/agent/issue") => {
            let body = match req.json() {
                Ok(v) => v,
                Err(e) => return http::write_json(&mut wr, 200, &json!({"ok": false, "error": e})).await,
            };
            let op = body.get("op").and_then(Value::as_str).unwrap_or("").to_string();
            let mut args = body.get("args").cloned().unwrap_or_else(|| json!({}));
            // `by` self-declares the issuer; the app stamps it into
            // emitted events. `mode` is the agent-mode output gate; an
            // args-level mode wins over the envelope's.
            if let Some(by) = body.get("by").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                args["__by"] = json!(by);
            }
            if let Some(mode) = body.get("mode").and_then(Value::as_str) {
                if args.get("mode").is_none() {
                    args["mode"] = json!(mode);
                }
            }
            let ms = body.get("ms").and_then(Value::as_u64);
            match b.issue(&op, args, ms).await {
                Ok(result) => http::write_json(&mut wr, 200, &json!({"ok": true, "result": result})).await,
                Err(e) => http::write_json(&mut wr, 200, &json!({"ok": false, "error": e})).await,
            }
        }
        ("POST", "/agent/res") => {
            let body = match req.json() {
                Ok(v) => v,
                Err(e) => return http::write_json(&mut wr, 400, &http::err_json(e)).await,
            };
            let seq = body.get("seq").and_then(Value::as_u64).unwrap_or(0);
            let ok = body.get("ok").and_then(Value::as_bool).unwrap_or(false);
            let data = if ok {
                body.get("result").cloned().unwrap_or(Value::Null)
            } else {
                body.get("error").cloned().unwrap_or(Value::Null)
            };
            b.post_res(seq, ok, data).await;
            http::write_json(&mut wr, 200, &json!({"ok": true})).await
        }
        ("POST", "/agent/event") => {
            let body = match req.json() {
                Ok(v) => v,
                Err(e) => return http::write_json(&mut wr, 400, &http::err_json(e)).await,
            };
            let list = match body {
                Value::Array(a) => a,
                Value::Object(ref m) => match m.get("events") {
                    Some(Value::Array(a)) => a.clone(),
                    _ => vec![body.clone()],
                },
                other => vec![other],
            };
            b.post_events(list).await;
            http::write_json(&mut wr, 200, &json!({"ok": true})).await
        }
        ("GET", "/agent/watch") => {
            let after = req
                .query
                .get("after")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let ms = req
                .query
                .get("ms")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(30_000);
            let kinds = req.query.get("kinds").map(|k| {
                k.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect::<Vec<_>>()
            });
            let card = req
                .query
                .get("card")
                .or_else(|| req.query.get("cell"))
                .cloned();
            let r = b.watch(after, ms, kinds, card).await;
            http::write_json(&mut wr, 200, &r).await
        }
        _ => http::write_json(&mut wr, 404, &http::err_json("not found")).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// The status line the served bridge answers to `GET /agent/health`
    /// with these extra header lines (each ending in `\r\n`).
    async fn status(port: u16, headers: &str) -> String {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let req = format!("GET /agent/health HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\n{headers}connection: close\r\n\r\n");
        s.write_all(req.as_bytes()).await.unwrap();
        let mut answer = String::new();
        s.read_to_string(&mut answer).await.unwrap();
        answer.lines().next().unwrap_or("").to_string()
    }

    // r[verify app.agent-mcp.origin]
    #[tokio::test]
    async fn the_served_bridge_refuses_a_foreign_origin() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(serve(listener, Bridge::new(port)));
        let ok = "HTTP/1.1 200 OK";
        let refused = "HTTP/1.1 403 Forbidden";
        assert_eq!(status(port, "origin: https://app.vannevar.tech\r\nsec-fetch-site: cross-site\r\n").await, ok);
        assert_eq!(status(port, "").await, ok, "curl or an MCP client");
        assert_eq!(status(port, "origin: https://evil.example\r\n").await, refused);
        assert_eq!(status(port, "origin: http://app.vannevar.tech\r\n").await, refused);
        assert_eq!(status(port, "sec-fetch-site: cross-site\r\n").await, refused, "another site's <img>");
    }
}
