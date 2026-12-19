#![recursion_limit = "256"]
//! literate-agent-mcp — the live-app agent bridge in Rust.
//!
//! The app can't listen (browsers only dial out), so the direction is
//! inverted: the app long-polls `GET /agent/cmd` and answers through
//! `POST /agent/res`; `POST /agent/issue` and the MCP stdio half queue
//! commands and collect results. Port of `host/web/scripts/agent-mcp.ts`
//! — 🖥️/console/mcp-rust.

pub mod auth;
pub mod sso;
pub mod code_graph;
pub mod http;
pub mod inspect;
pub mod mcp;
pub mod pair;
pub mod prof;
pub mod state;
pub mod tools;
pub mod tweak;
pub mod ui;

pub use auth::Auth;
pub use state::Bridge;

use serde_json::{json, Value};
use tokio::net::TcpListener;

pub const VERSION: &str = "0.3";

/// The port the bridge serves without `--port` or `$NINA_AGENT_PORT`.
/// A production build of the app dials only this port (`AGENT_PORT` in
/// host/web/src/agent.ts), and its CSP opens only this one.
/// host/web/test/csp.test.ts reads this line and checks that they agree.
pub const DEFAULT_PORT: u16 = 4311;

/// Serve the bridge on a bound listener until it dies. `auth` is the
/// keycard gate: [`Auth::from_env`] outside tests.
pub async fn serve(listener: TcpListener, bridge: Bridge, auth: Auth) -> std::io::Result<()> {
    let port = listener.local_addr()?.port();
    eprintln!("[agent-mcp] :{port} bound — serving as bridge");
    if let Auth::Keyed { store } = &auth {
        // The code is as secret as root.key: show it only on a terminal.
        use std::io::IsTerminal;
        match pair::code(store) {
            Ok(c) if std::io::stderr().is_terminal() => {
                eprintln!("[agent-mcp] keycard pairing code: {c} (type it in the app: Agent keycards, Pair this computer)")
            }
            Ok(_) => eprintln!("[agent-mcp] keycard pairing code: in {}", store.join(pair::CODE_FILE).display()),
            Err(e) => eprintln!("[agent-mcp] no keycard pairing code: {e}"),
        }
    }
    if auth.is_open() {
        eprintln!(
            "[agent-mcp] {} is set: this bridge takes requests without a keycard. Development and tests only.",
            auth::DEV_ENV
        );
    }
    loop {
        let (sock, _) = listener.accept().await?;
        let b = bridge.clone();
        let a = auth.clone();
        tokio::spawn(async move {
            if let Err(e) = handle(sock, b, port, a).await {
                eprintln!("[agent-mcp] conn: {e}");
            }
        });
    }
}

async fn refuse(wr: &mut (impl tokio::io::AsyncWrite + Unpin), r: &auth::Refusal) -> std::io::Result<()> {
    http::write_json(wr, r.status, &r.json()).await
}

async fn handle(sock: tokio::net::TcpStream, bridge: Bridge, port: u16, auth: Auth) -> std::io::Result<()> {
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
    if let Auth::Keyed { store } = &auth {
        if req.path.starts_with("/sso/") || req.path.starts_with("/scim/v2/") {
            let (code,value) = sso::handle(store,&req).await;
            let mime = if req.path.starts_with("/scim/") {"application/scim+json"} else {"application/json"};
            let body = if code == 204 { Vec::new() } else { serde_json::to_vec(&value)? };
            return http::write_body(&mut wr, code, &body, mime).await;
        }
    }
    let b = &bridge;
    // The app's side of the bridge. A tab names its origin, and the gate
    // above already checked it. A local process that names no origin
    // could take the tab's next command or forge its answer, so it shows
    // a key like any other caller.
    // r[impl app.agent-mcp.keycard]
    let tab_side = matches!(
        (req.method.as_str(), req.path.as_str()),
        ("GET", "/agent/cmd") | ("POST", "/agent/res") | ("POST", "/agent/event")
    );
    if tab_side && (req.header("origin").is_none() || req.key().is_some()) {
        match auth.verify(req.key()) {
            Err(r) => return refuse(&mut wr, &r).await,
            Ok(pass) if pass.sso => {
                return http::write_json(&mut wr, 403, &http::err_json("a session cannot act as the tab")).await;
            }
            Ok(_) => {}
        }
    }
    match (req.method.as_str(), req.path.as_str()) {
        // Health is the one open answer: a client finds the bridge and
        // learns which gate it serves with before it has a key to show.
        ("GET", "/agent/health") => {
            let mut h = b.health(port, VERSION).await;
            h["auth"] = json!(auth.mode());
            http::write_json(&mut wr, 200, &h).await
        }
        // The bench on this machine copies the person's synced keycard
        // roots and revocations here. The pairing proof is the gate.
        ("POST", "/keycards/pair") => {
            let Auth::Keyed { store } = &auth else {
                return http::write_json(&mut wr, 404, &http::err_json("this bridge runs without keycards")).await;
            };
            let body = match req.json() {
                Ok(v) => v,
                Err(e) => return http::write_json(&mut wr, 400, &http::err_json(e)).await,
            };
            match pair::accept(store, &body) {
                Ok(v) => http::write_json(&mut wr, 200, &v).await,
                Err((code, msg)) => http::write_json(&mut wr, code, &http::err_json(msg)).await,
            }
        }
        ("GET", "/agent/inspect") => {
            // The report lists the person's pages: a read of the account.
            if let Err(r) = auth.authorize(req.key(), "inspect", &json!({})) {
                return refuse(&mut wr, &r).await;
            }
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
            // r[impl app.agent-mcp.keycard]
            let pass = match auth.authorize(req.key(), &op, &args) {
                Ok(p) => p,
                Err(r) => return refuse(&mut wr, &r).await,
            };
            auth::stamp_args(&mut args, &pass);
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
            // Any live key may follow the feed. A key scoped below `all`
            // gets only the events of pages it can read.
            let pass = match auth.verify(req.key()) {
                Ok(p) => p,
                Err(r) => return refuse(&mut wr, &r).await,
            };
            let mut r = b.watch(after, ms, kinds, card).await;
            if pass.sso {
                if let Err(reason) = auth.verify(req.key()) {
                    return refuse(&mut wr, &reason).await;
                }
            }
            if let Some(evs) = r.get_mut("events").and_then(Value::as_array_mut) {
                evs.retain(|e| pass.sees_event(e));
            }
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
        tokio::spawn(serve(listener, Bridge::new(port), Auth::Open));
        let ok = "HTTP/1.1 200 OK";
        let refused = "HTTP/1.1 403 Forbidden";
        assert_eq!(status(port, "origin: https://app.vannevar.tech\r\nsec-fetch-site: cross-site\r\n").await, ok);
        assert_eq!(status(port, "").await, ok, "curl or an MCP client");
        assert_eq!(status(port, "origin: https://evil.example\r\n").await, refused);
        assert_eq!(status(port, "origin: http://app.vannevar.tech\r\n").await, refused);
        assert_eq!(status(port, "sec-fetch-site: cross-site\r\n").await, refused, "another site's <img>");
    }

    /// One request to a served bridge: `(status code, JSON body)`.
    pub(crate) async fn call(port: u16, method: &str, path: &str, headers: &str, body: Option<&Value>) -> (u16, Value) {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\ncontent-type: application/json\r\n\
             content-length: {}\r\n{headers}connection: close\r\n\r\n{body}",
            body.len()
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut answer = String::new();
        s.read_to_string(&mut answer).await.unwrap();
        let code = answer.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        let json = answer.split_once("\r\n\r\n").and_then(|(_, b)| serde_json::from_str(b).ok()).unwrap_or(Value::Null);
        (code, json)
    }

    /// A stand-in for the app tab: answers every command with its own
    /// op and args, so a test sees exactly what crossed the gate.
    pub(crate) fn echo_app(b: Bridge) {
        tokio::spawn(async move {
            loop {
                let cmd = b.poll_cmd("test-tab", None).await;
                if cmd.op != "noop" {
                    b.post_res(cmd.seq, true, json!({"op": cmd.op, "args": cmd.args})).await;
                }
            }
        });
    }

    // r[verify app.agent-mcp.keycard.delegate]
    #[test]
    fn the_app_reads_the_key_from_the_envelope_and_never_from_the_args() {
        let keyed = state::Cmd {
            seq: 7,
            op: "share".into(),
            args: json!({"op": "link", "page": "garden", "__key": {"id": "k1", "delegate": true}}),
        };
        let j = keyed.json();
        assert_eq!(j["key"], json!({"id": "k1", "delegate": true}));
        assert!(j["args"].get("__key").is_none(), "{j}");
        assert_eq!(j["args"]["page"], "garden");
        let bare = state::Cmd { seq: 8, op: "read".into(), args: json!({"page": "garden"}) };
        assert!(bare.json().get("key").is_none());
    }

    // r[verify app.agent-mcp.keycard]
    #[tokio::test]
    async fn the_served_bridge_asks_every_issuer_for_a_keycard() {
        use auth::testkit::{mint, store};
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let bridge = Bridge::new(port);
        echo_app(bridge.clone());
        tokio::spawn(serve(listener, bridge, Auth::Keyed { store: store("served") }));

        // Health stays open and names the gate.
        let (code, h) = call(port, "GET", "/agent/health", "", None).await;
        assert_eq!((code, &h["auth"]), (200, &json!("keycard")));

        // No key: nothing is queued for the app.
        let write = json!({"op": "write", "args": {"page": "garden", "card": 0, "text": "x"}});
        let (code, r) = call(port, "POST", "/agent/issue", "", Some(&write)).await;
        assert_eq!((code, &r["code"], &r["ok"]), (401, &json!("key_required"), &json!(false)));
        for path in ["/agent/inspect", "/agent/watch?after=0&ms=100", "/agent/cmd?s=thief"] {
            let (code, r) = call(port, "GET", path, "", None).await;
            assert_eq!((code, &r["code"]), (401, &json!("key_required")), "{path}");
        }
        let (code, _) = call(port, "POST", "/agent/res", "", Some(&json!({"seq": 1, "ok": true}))).await;
        assert_eq!(code, 401, "a local process cannot forge the tab's answer");

        // A page key: its page passes, with the key's public face stamped on.
        let key = mint("ks1", "page:garden", "read,edit");
        let bearer = format!("authorization: Bearer {key}\r\n");
        let forged = json!({"op": "write", "args": {"page": "garden", "card": 0, "text": "x", "__key": {"id": "root"}}});
        let (code, r) = call(port, "POST", "/agent/issue", &bearer, Some(&forged)).await;
        assert_eq!((code, &r["ok"]), (200, &json!(true)), "{r}");
        assert_eq!(r["result"]["args"]["__key"]["id"], "ks1");
        assert_eq!(r["result"]["args"]["__key"]["scope"], "page:garden");
        // The other header spelling works too.
        let (code, r) = call(port, "POST", "/agent/issue", &format!("x-memex-key: {key}\r\n"), Some(&write)).await;
        assert_eq!((code, &r["ok"]), (200, &json!(true)), "{r}");

        // Out of scope: refused at the bridge, and the app never hears of it.
        let other = json!({"op": "write", "args": {"page": "diary", "card": 0, "text": "x"}});
        let (code, r) = call(port, "POST", "/agent/issue", &bearer, Some(&other)).await;
        assert_eq!((code, &r["code"]), (403, &json!("key_scope")), "{r}");
        let eval = json!({"op": "eval", "args": {"src": "ws::call(\"write\", ...)"}});
        let (code, r) = call(port, "POST", "/agent/issue", &bearer, Some(&eval)).await;
        assert_eq!((code, &r["code"]), (403, &json!("key_scope")), "{r}");

        // A tab names its origin and needs no key.
        let (code, _) = call(port, "POST", "/agent/event", "origin: http://localhost:5173\r\n", Some(&json!([]))).await;
        assert_eq!(code, 200);
    }

    // r[verify app.agent-mcp.keycard]
    #[tokio::test]
    async fn a_scoped_key_follows_only_its_own_pages() {
        use auth::testkit::{mint, store};
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let bridge = Bridge::new(port);
        bridge
            .post_events(vec![
                json!({"type": "edit", "page": "garden", "text": "tomatoes"}),
                json!({"type": "edit", "page": "diary", "text": "secret"}),
                json!({"type": "chat", "thread": "t1", "text": "secret"}),
            ])
            .await;
        tokio::spawn(serve(listener, bridge, Auth::Keyed { store: store("watch") }));
        let key = mint("ks2", "page:garden", "read");
        let (code, r) = call(port, "GET", "/agent/watch?after=0&ms=100", &format!("authorization: Bearer {key}\r\n"), None).await;
        assert_eq!(code, 200);
        let evs = r["events"].as_array().unwrap();
        assert_eq!(evs.len(), 1, "{r}");
        assert_eq!(evs[0]["page"], "garden");
        let all = mint("ks3", "all", "read");
        let (_, r) = call(port, "GET", "/agent/watch?after=0&ms=100", &format!("authorization: Bearer {all}\r\n"), None).await;
        assert_eq!(r["events"].as_array().unwrap().len(), 3);
    }

    // The dev flag is the only way to serve without keys.
    // r[verify app.agent-mcp.keycard]
    #[tokio::test]
    async fn dev_mode_serves_without_a_key_and_says_so() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let bridge = Bridge::new(port);
        echo_app(bridge.clone());
        tokio::spawn(serve(listener, bridge, Auth::Open));
        let (_, h) = call(port, "GET", "/agent/health", "", None).await;
        assert_eq!(h["auth"], "open");
        let forged = json!({"op": "write", "args": {"page": "garden", "__key": {"id": "root"}}});
        let (code, r) = call(port, "POST", "/agent/issue", "", Some(&forged)).await;
        assert_eq!((code, &r["ok"]), (200, &json!(true)));
        assert!(r["result"]["args"].get("__key").is_none(), "an unkeyed call carries no key stamp: {r}");
    }
}
