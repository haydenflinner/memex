//! 🖥️/console/mcp-rust acceptance shape: a fake app on the long-poll
//! side, scripted command/response sequences, timeouts and reconnects —
//! no real time (tokio test time) except where marked.

use literate_agent_mcp::state::{Bridge, Cmd, ATTACH_MS, CMD_MS, POLL_MS};
use literate_agent_mcp::{serve, Auth};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Duration;

/// Start a bridge on an ephemeral port; returns (port, bridge, join).
async fn up() -> (u16, Bridge, tokio::task::JoinHandle<std::io::Result<()>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let b = Bridge::new(port);
    let b2 = b.clone();
    // The gate has its own tests (src/auth.rs, src/lib.rs); these drive
    // the long-poll protocol, so the bridge serves in development mode.
    let j = tokio::spawn(async move { serve(listener, b2, Auth::Open).await });
    (port, b, j)
}

/// One HTTP request; returns (status, body).
async fn req(port: u16, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let payload = body.map(|b| serde_json::to_vec(b).unwrap()).unwrap_or_default();
    let head = match body {
        Some(_) => format!(
            "{method} {path} HTTP/1.1\r\nhost: x\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
            payload.len()
        ),
        None => format!("{method} {path} HTTP/1.1\r\nhost: x\r\n\r\n"),
    };
    s.write_all(head.as_bytes()).await.unwrap();
    s.write_all(&payload).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).to_string();
    let status: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("null").to_string();
    (status, serde_json::from_str(&body).unwrap_or(Value::Null))
}

/// A fake app: one long-poll loop that answers every command with
/// `{echo: cmd}` until told to stop.
struct FakeApp {
    #[allow(dead_code)]
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[allow(dead_code)]
    session: String,
}

impl FakeApp {
    fn start(port: u16, session: &str) -> Self {
        Self::answering(port, session, |cmd| json!({"echo": cmd}))
    }

    /// A fake app whose result for each command is `answer(cmd)`.
    fn answering(port: u16, session: &str, answer: impl Fn(&Value) -> Value + Send + Sync + 'static) -> Self {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let st = stop.clone();
        let s = session.to_string();
        let s2 = s.clone();
        tokio::spawn(async move {
            loop {
                if st.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                let Ok(mut sock) = TcpStream::connect(("127.0.0.1", port)).await else {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    continue;
                };
                let head = format!("GET /agent/cmd?link=up&s={s2} HTTP/1.1\r\nhost: x\r\n\r\n");
                if sock.write_all(head.as_bytes()).await.is_err() {
                    continue;
                }
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                // read the whole held poll's answer (conn closes)
                loop {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&buf).to_string();
                let Some(body) = text.split("\r\n\r\n").nth(1) else { continue };
                let Ok(cmd) = serde_json::from_str::<Value>(body) else { continue };
                if cmd.get("op").and_then(Value::as_str) == Some("noop") {
                    continue;
                }
                let seq = cmd.get("seq").and_then(Value::as_u64).unwrap_or(0);
                let res = json!({"seq": seq, "ok": true, "result": answer(&cmd)});
                let _ = req0(port, "POST", "/agent/res", &res).await;
            }
        });
        FakeApp { stop, session: s }
    }
}

async fn req0(port: u16, method: &str, path: &str, body: &Value) -> Value {
    req(port, method, path, Some(body)).await.1
}

#[tokio::test]
async fn issue_round_trip() {
    let (port, _b, _j) = up().await;
    let _app = FakeApp::start(port, "t1");
    // let the app's first poll land
    tokio::time::sleep(Duration::from_millis(20)).await;
    let r = req(
        port,
        "POST",
        "/agent/issue",
        Some(&json!({"op": "status", "args": {}, "by": "test"})),
    )
    .await;
    assert_eq!(r.0, 200);
    assert_eq!(r.1["ok"], true);
    assert_eq!(r.1["result"]["echo"]["op"], "status");
    assert_eq!(r.1["result"]["echo"]["args"]["__by"], "test");
}

#[tokio::test(start_paused = true)]
async fn noop_after_poll_ms() {
    let (port, _b, _j) = up().await;
    let (status, body) = req(port, "GET", "/agent/cmd?s=p1", None).await;
    assert_eq!(status, 200);
    assert_eq!(body["op"], "noop");
}

#[tokio::test]
async fn held_poll_receives_queued_cmd() {
    let (port, _b, _j) = up().await;
    // a held poll on a real socket; issue after it lands
    let poll = tokio::spawn(async move { req(port, "GET", "/agent/cmd?s=held", None).await });
    tokio::time::sleep(Duration::from_millis(10)).await;
    let r = req(
        port,
        "POST",
        "/agent/issue",
        Some(&json!({"op": "draw", "args": {"strokes": []}, "ms": 200})),
    )
    .await;
    let (status, cmd) = poll.await.unwrap();
    assert_eq!(status, 200);
    assert_eq!(cmd["op"], "draw");
    // the issue call times out (the held poll's client never answers) —
    // the error names the op it held
    assert_eq!(r.1["ok"], false);
    assert!(r.1["error"].as_str().unwrap().contains("held draw"), "{}", r.1);
}

#[tokio::test(start_paused = true)]
async fn issue_refuses_when_no_app() {
    let (_port, b, _j) = up().await;
    // no app at all: ATTACH_MS passes, issue fails naming ?agent
    let err = b.issue("readpage", json!({}), None).await.unwrap_err();
    assert!(err.contains("no app connected"), "{err}");
    assert!(err.contains("no app has polled this bridge yet"), "{err}");
}

/// The refusal tells a tab that never came from one that went away.
#[tokio::test(start_paused = true)]
async fn no_app_error_says_when_the_app_last_polled() {
    let (_port, b, _j) = up().await;
    // one poll (it parks, then answers a noop), then the tab is gone
    let _ = b.poll_cmd("tab", None).await;
    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    let err = b.issue("readpage", json!({}), None).await.unwrap_err();
    assert!(err.contains("no app connected (the app last polled"), "{err}");
    assert!(err.contains("s ago)"), "{err}");
}

#[tokio::test(start_paused = true)]
async fn superseded_poll_gets_noop() {
    let (_port, b, _j) = up().await;
    let b2 = b.clone();
    let first = tokio::spawn(async move { b2.poll_cmd("s1", None).await });
    tokio::task::yield_now().await;
    tokio::task::yield_now().await;
    let second = b.poll_cmd("s2", None).await;
    let first_ans = first.await.unwrap();
    assert_eq!(first_ans.op, "noop");
    assert_eq!(second.op, "noop"); // second also timed out — no queue
}

#[tokio::test(start_paused = true)]
async fn watch_returns_matching_and_cursor() {
    let (_port, b, _j) = up().await;
    b.post_events(vec![
        json!({"type": "edit", "card": "c1", "text": "hi"}),
        json!({"type": "caret", "caret": 4}),
    ])
    .await;
    let r = b.watch(0, 1_000, Some(vec!["caret".into()]), None).await;
    assert_eq!(r["events"].as_array().unwrap().len(), 1);
    assert_eq!(r["events"][0]["type"], "caret");
    assert_eq!(r["cursor"], 2);
    // next watch resumes after the cursor
    let r2 = b.watch(2, 1_000, None, None).await;
    assert_eq!(r2["events"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn health_reports_connection() {
    let (port, b, _j) = up().await;
    let (_s, h0) = req(port, "GET", "/agent/health", None).await;
    assert_eq!(h0["connected"], false);
    assert_eq!(h0["version"], "0.3");
    let _app = FakeApp::start(port, "t2");
    tokio::time::sleep(Duration::from_millis(20)).await;
    let (_s, h1) = req(port, "GET", "/agent/health", None).await;
    assert_eq!(h1["connected"], true, "{}", h1);
    assert_eq!(h1["session"], "t2");
    assert_eq!(h1["link"], "up");
    assert!(b.app_live().await);
}

#[tokio::test]
async fn origin_gate_refuses_foreign() {
    let (port, _b, _j) = up().await;
    let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    s.write_all(
        b"GET /agent/health HTTP/1.1\r\nhost: x\r\norigin: https://evil.example\r\n\r\n",
    )
    .await
    .unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).to_string();
    assert!(text.starts_with("HTTP/1.1 403"), "{text}");
    assert!(text.contains("origin refused"));
}

#[tokio::test]
async fn sub_localhost_origin_allowed() {
    let (port, _b, _j) = up().await;
    let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    s.write_all(
        b"GET /agent/health HTTP/1.1\r\nhost: x\r\norigin: http://georgie.localhost:5173\r\n\r\n",
    )
    .await
    .unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).to_string();
    assert!(text.starts_with("HTTP/1.1 200"), "{text}");
}

#[tokio::test]
async fn event_watch_http_round_trip() {
    let (port, b, _j) = up().await;
    let watch = tokio::spawn(async move { req(port, "GET", "/agent/watch?after=0&ms=60000&kinds=doc", None).await });
    tokio::time::sleep(Duration::from_millis(10)).await;
    b.post_events(vec![json!({"type": "doc", "card": "abc"})]).await;
    let (_s, r) = watch.await.unwrap();
    assert_eq!(r["events"][0]["type"], "doc");
    assert_eq!(r["events"][0]["n"], 1);
}

/// A held poll whose conn dies frees the waiter at once — a command
/// issued into the gap must stay queued for the next poll, not write
/// to a dead socket and vanish (agent-mcp.ts `req.on('close')`).
///
/// The test waits on the bridge's state, never on a fixed sleep. It slept
/// 80 ms for the bridge to read the close; under load the read came later,
/// the command went to the dead conn, and the fresh poll sat out POLL_MS
/// for a noop (two failed runs on 2026-12-03 while other lanes compiled).
#[tokio::test]
async fn dead_poll_frees_its_waiter() {
    let (port, b, _j) = up().await;
    let deadline = || std::time::Instant::now() + Duration::from_secs(10);
    {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(b"GET /agent/cmd?s=doomed HTTP/1.1\r\nhost: x\r\n\r\n")
            .await
            .unwrap();
        // The poll parks before its conn dies.
        let t = deadline();
        while !b.holds_poll().await {
            assert!(std::time::Instant::now() < t, "the poll never parked");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    // The conn is closed: the bridge frees the slot when it reads that.
    let t = deadline();
    while b.holds_poll().await {
        assert!(std::time::Instant::now() < t, "the dead poll still holds the slot");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let b2 = b.clone();
    let iss = tokio::spawn(async move { b2.issue("draw", json!({}), Some(5_000)).await });
    let t = deadline();
    while b.queued().await == 0 {
        assert!(std::time::Instant::now() < t, "the command never queued");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // the cmd must still be queued — a fresh poll picks it up
    let cmd = b.poll_cmd("s2", None).await;
    assert_eq!(cmd.op, "draw");
    b.post_res(cmd.seq, true, json!("delivered")).await;
    assert_eq!(iss.await.unwrap().unwrap(), json!("delivered"));
}

/// A command queued before any poll is delivered to the first one —
/// a poll must never park while its command waits in the queue.
#[tokio::test(start_paused = true)]
async fn queued_cmd_reaches_later_poll() {
    let (_p, b, _j) = up().await;
    let b2 = b.clone();
    let iss = tokio::spawn(async move { b2.issue("draw", json!({}), Some(5_000)).await });
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    let cmd = b.poll_cmd("s1", None).await;
    assert_eq!(cmd.op, "draw");
    b.post_res(cmd.seq, true, json!("ok")).await;
    assert_eq!(iss.await.unwrap().unwrap(), json!("ok"));
}

/// Malformed bodies get a 400, not a hung conn (agent-mcp.ts's catch).
#[tokio::test]
async fn bad_json_answers_400() {
    let (port, _b, _j) = up().await;
    for path in ["/agent/res", "/agent/event"] {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let body = b"not json";
        let head = format!(
            "POST {path} HTTP/1.1\r\nhost: x\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
            body.len()
        );
        s.write_all(head.as_bytes()).await.unwrap();
        s.write_all(body).await.unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).await.unwrap();
        let text = String::from_utf8_lossy(&buf).to_string();
        assert!(text.starts_with("HTTP/1.1 400"), "{path}: {text}");
    }
}

/// node answers chunked when no Content-Length is set — the proxy
/// read path (req_json) must dechunk before the JSON parse, or every
/// bound bridge looks "unreachable".
#[tokio::test]
async fn proxy_reads_chunked_answers() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut s, _) = l.accept().await.unwrap();
        let mut head = [0u8; 512];
        let _ = s.read(&mut head).await; // swallow the request first
        s.write_all(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n12\r\n{\"ok\":true,\"n\":42}\r\n0\r\n\r\n")
            .await
            .unwrap();
    });
    let (st, v) = literate_agent_mcp::inspect::req_json(
        "GET",
        &format!("http://127.0.0.1:{port}/x"),
        None,
        2_000,
    )
    .await
    .unwrap();
    assert_eq!(st, 200);
    assert_eq!(v["n"], 42);
}

/// Bound mode (not proxy): a resources/subscribe on stdio pushes
/// notifications/resources/updated when the app's event feed moves —
/// the whole point of the subscription half. Spawns the real binary.
#[tokio::test]
async fn bound_subscription_pushes_notifications() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_literate-agent-mcp"))
        .args(["--port", &port.to_string()])
        // These tests drive ops, not the gate: serve without keycards.
        .env("MEMEX_DEV_NO_AUTH", "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    // wait for the httpd to come up (conn refused until it binds)
    let mut up = false;
    for _ in 0..100 {
        if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)).await {
            let _ = s
                .write_all(b"GET /agent/health HTTP/1.1\r\nhost: x\r\n\r\n")
                .await;
            let mut buf = Vec::new();
            let _ = s.read_to_end(&mut buf).await;
            if String::from_utf8_lossy(&buf).contains("\"ok\":true") {
                up = true;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(up, "binary never served :{port}");
    async fn send(stdin: &mut tokio::process::ChildStdin, v: Value) {
        stdin.write_all(v.to_string().as_bytes()).await.unwrap();
        stdin.write_all(b"\n").await.unwrap();
    }
    send(
        &mut stdin,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
    )
    .await;
    let init = lines.next_line().await.unwrap().unwrap();
    assert!(init.contains("\"name\":\"memex\""), "{init}");
    send(
        &mut stdin,
        json!({"jsonrpc":"2.0","id":2,"method":"resources/subscribe","params":{"uri":"nina://pages"}}),
    )
    .await;
    let sub = lines.next_line().await.unwrap().unwrap();
    assert!(sub.contains("\"id\":2"), "{sub}");
    req0(port, "POST", "/agent/event", &json!({"type": "pages"})).await;
    // coalesced at 250 ms — a notification must arrive well under 5 s
    let got = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let line = lines.next_line().await.unwrap().unwrap();
            if line.contains("resources/updated") {
                return line;
            }
        }
    })
    .await;
    let line = got.expect("no resources/updated within 5s");
    let v: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["params"]["uri"], "nina://pages");
    child.kill().await.unwrap();
}

/// `memex_status` over stdio, through the real binary: the app's whole
/// page list (2,150 names on a dev tab, 112 KB) reaches the agent as a
/// count, the first 20 names and a pointer to the rest.
#[tokio::test]
async fn memex_status_cuts_the_page_list() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_literate-agent-mcp"))
        .args(["--port", &port.to_string()])
        // These tests drive ops, not the gate: serve without keycards.
        .env("MEMEX_DEV_NO_AUTH", "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let names: Vec<String> = (0..2150).map(|i| format!("nina/library/page-{i}")).collect();
    let _app = FakeApp::answering(port, "status-cut", move |cmd| {
        if cmd["op"] == "status" {
            json!({"page": "p", "mode": "edit", "cards": 3, "pages": names, "self": {"own": false}})
        } else {
            json!({"echo": cmd})
        }
    });
    // The fake app's held poll makes the bridge count a tab as attached.
    let mut connected = false;
    for _ in 0..200 {
        if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)).await {
            let _ = s.write_all(b"GET /agent/health HTTP/1.1\r\nhost: x\r\n\r\n").await;
            let mut buf = Vec::new();
            let _ = s.read_to_end(&mut buf).await;
            if String::from_utf8_lossy(&buf).contains("\"connected\":true") {
                connected = true;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(connected, "the fake app never attached to :{port}");
    for msg in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"memex_status","arguments":{}}}),
    ] {
        stdin.write_all(format!("{msg}\n").as_bytes()).await.unwrap();
    }
    let reply = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let line = lines.next_line().await.unwrap().expect("stdout closed");
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == 2 {
                return v;
            }
        }
    })
    .await
    .expect("no memex_status reply within 20 s");
    let text = reply["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{reply}"));
    let status: Value = serde_json::from_str(text).unwrap();
    assert_eq!(status["connected"], true, "{status}");
    let app = &status["app"];
    assert_eq!(app["pageCount"], 2150, "{app}");
    assert_eq!(app["pages"].as_array().map(Vec::len), Some(literate_agent_mcp::tools::STATUS_PAGES), "{app}");
    assert!(app["pagesMore"].as_str().unwrap_or("").contains("nina://pages"), "{app}");
    assert_eq!(app["self"]["own"], false);
    assert!(text.len() < 4_000, "memex_status answered {} bytes", text.len());
    child.kill().await.unwrap();
}

/// A bridge under nohup reads EOF on stdin at once. agent-mcp.ts kept
/// serving the port anyway (the society bodies run it exactly that
/// way); the port must still answer after the stdio loop ends.
#[tokio::test]
async fn bridge_outlives_stdin_eof() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_literate-agent-mcp"))
        .args(["--port", &port.to_string()])
        // These tests drive ops, not the gate: serve without keycards.
        .env("MEMEX_DEV_NO_AUTH", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let health_ok = |port: u16| async move {
        let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)).await else {
            return false;
        };
        let _ = s.write_all(b"GET /agent/health HTTP/1.1\r\nhost: x\r\n\r\n").await;
        let mut buf = Vec::new();
        let _ = s.read_to_end(&mut buf).await;
        String::from_utf8_lossy(&buf).contains(" 200")
    };
    let mut up = false;
    for _ in 0..100 {
        if health_ok(port).await {
            up = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(up, "binary never served :{port}");
    // Settle past any EOF-reactive exit, then it must STILL answer.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(health_ok(port).await, "bridge died on stdin EOF");
    child.kill().await.unwrap();
}

/// Started with no flag and no dev variable, the binary serves keyed: it
/// says so on health, and it queues nothing for a caller without a key.
// r[verify app.agent-mcp.keycard]
#[tokio::test]
async fn the_binary_asks_for_a_keycard_unless_started_for_development() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let store = std::env::temp_dir().join(format!("memex-bridge-binary-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&store);
    std::fs::create_dir_all(&store).unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_literate-agent-mcp"))
        .args(["--port", &port.to_string()])
        .env_remove("MEMEX_DEV_NO_AUTH")
        .env_remove("MEMEX_KEY")
        .env("MEMEX_KEYCARDS_DIR", &store)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut health = Value::Null;
    for _ in 0..100 {
        if TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            let (code, h) = req(port, "GET", "/agent/health", None).await;
            if code == 200 {
                health = h;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(health["auth"], "keycard", "{health}");
    let (code, r) = req(port, "POST", "/agent/issue", Some(&json!({"op": "status", "args": {}}))).await;
    assert_eq!((code, &r["code"]), (401, &json!("key_required")), "{r}");
    let (code, r) = req(port, "GET", "/agent/cmd?s=thief", None).await;
    assert_eq!((code, &r["code"]), (401, &json!("key_required")), "{r}");
    child.kill().await.unwrap();
    let _ = std::fs::remove_dir_all(&store);
}

/// `--help` prints usage and exits; it must never fall through to a
/// server (fieldguide papercut 10: it bound 4311, the production pin).
/// An unknown flag exits 2 with the usage on stderr. NINA_AGENT_PORT
/// points the would-be server at a port this test holds free, so a
/// regression shows as that port taken, not as a clash on 4311.
// r[verify app.agent-mcp.help]
#[tokio::test]
async fn help_prints_usage_and_never_serves() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    for (args, code, stream_has_usage) in [
        (vec!["--help"], 0, "stdout"),
        (vec!["-h"], 0, "stdout"),
        (vec!["--bogus"], 2, "stderr"),
    ] {
        let out = tokio::time::timeout(
            Duration::from_secs(10),
            tokio::process::Command::new(env!("CARGO_BIN_EXE_literate-agent-mcp"))
                .args(&args)
                .env("NINA_AGENT_PORT", port.to_string())
                .stdin(std::process::Stdio::null())
                .output(),
        )
        .await
        .unwrap_or_else(|_| panic!("{args:?} did not exit: it is serving"))
        .unwrap();
        assert_eq!(out.status.code(), Some(code), "{args:?}");
        let text = String::from_utf8_lossy(if stream_has_usage == "stdout" { &out.stdout } else { &out.stderr }).to_string();
        assert!(text.contains("usage: literate-agent-mcp [--port N]"), "{args:?}: {text}");
        assert!(std::net::TcpListener::bind(("127.0.0.1", port)).is_ok(), "{args:?} bound :{port}");
    }
}

// Keep the unused-import warnings honest about what this file will grow.
#[allow(unused)]
const _TIMING: (u64, u64, u64) = (POLL_MS, ATTACH_MS, CMD_MS);
#[allow(unused)]
fn _noop(cmd: &Cmd) {}
