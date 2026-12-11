//! Collaboration rooms on the web host stay hardy: what a room's page
//! keeps survives a restart, concurrent writers lose nothing, a client
//! can never join another route's room, and an oversized or malformed
//! frame is refused without harming the room.
//!
//! `cargo test -p literate-webhost --test collab_durability_ws`

use futures_util::{SinkExt as _, StreamExt as _};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::Message;
use webhost::routing::{interpolate_template, match_sse_route, match_ws_route};
use webhost::{LocalRequest, PageSseRoute, PageWsRoute, WebHost, WebHostConfig};

/// A shared-notes room: every message is stored in SQLite and passed to
/// the room; a client that connects first receives the room's history
/// as one `hist:` frame (ops joined by newlines).
const COLLAB_APP: &str = r#"
use "web-kit";

fn web_manifest() -> str {
    """{
        "app_name": "collab-durability",
        "migrations": [
            {
                "version": "0001_collab_ops",
                "sql": "CREATE TABLE IF NOT EXISTS collab_ops (id INTEGER PRIMARY KEY AUTOINCREMENT, room TEXT NOT NULL, op TEXT NOT NULL);"
            }
        ],
        "routes": [
            { "method": "POST", "pattern": "/login", "name": "login" }
        ],
        "ws": [
            { "path": "/ws/:room", "room": "{room}" },
            { "path": "/ws-auth/:room", "room": "auth:{room}", "middleware": ["auth"] }
        ]
    }"""
}

fn handle_req(req_json: str) -> WebTurn {
    let ctx = json_doc(req_json);
    if req_route(ctx) == "login" {
        return with_effects(ok_json("{\"ok\":true}"), [eff_auth_login("ada", "member")]);
    }
    not_found_json("not found")
}

fn handle_ws(ws_json: str) -> WebTurn {
    let ctx = json_doc(ws_json);
    let ev = ctx.get("event").str_or("");
    let room = ctx.get("room").str_or("");
    let conn_id = ctx.get("conn_id").str_or("");
    let msg = ctx.get("message").str_or("");
    let step = req_step(ctx);
    if ev == "connect" {
        if step == 0 {
            return need_host("h", [eff_db_query("h", "SELECT group_concat(op, char(10)) AS ops FROM (SELECT op FROM collab_ops WHERE room = ? ORDER BY id)", sql_params([room]))]);
        }
        let ops = req_result(ctx, "h").get("rows").at(0).get("ops").str_or("");
        return with_effects(ok_text(""), [eff_ws_send(conn_id, f"hist:{ops}")]);
    }
    if ev == "message" {
        if step == 0 {
            return need_host("m", [eff_db_exec("w", "INSERT INTO collab_ops (room, op) VALUES (?, ?)", sql_params([room, msg]))]);
        }
        return with_effects(ok_text(""), [eff_ws_broadcast(room, msg, conn_id)]);
    }
    ok_text("")
}
"#;

async fn host_at(db: &str) -> WebHost {
    WebHost::build(WebHostConfig {
        page_source: COLLAB_APP.to_owned(),
        sqlite_path: db.to_owned(),
        enable_background_workers: false,
        ..WebHostConfig::default()
    })
    .await
    .expect("build collab host")
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

async fn connect(addr: std::net::SocketAddr, path: &str, cookie: Option<&str>) -> Ws {
    let mut req = format!("ws://{addr}{path}").into_client_request().unwrap();
    if let Some(c) = cookie {
        req.headers_mut().insert("Cookie", format!("nina_session={c}").parse().unwrap());
        req.headers_mut().insert("Origin", format!("http://{addr}").parse().unwrap());
    }
    let (ws, _) = tokio_tungstenite::connect_async(req).await.expect("ws connect");
    ws
}

/// The next text frame within `ms`, or None.
async fn next_text(ws: &mut Ws, ms: u64) -> Option<String> {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(left, ws.next()).await {
            Ok(Some(Ok(Message::Text(t)))) => return Some(t.to_string()),
            Ok(Some(Ok(_))) => continue,
            _ => return None,
        }
    }
}

async fn history(ws: &mut Ws) -> Vec<String> {
    let h = next_text(ws, 5000).await.expect("history frame on connect");
    let ops = h.strip_prefix("hist:").expect("history frame first");
    if ops.is_empty() {
        Vec::new()
    } else {
        ops.split('\n').map(str::to_owned).collect()
    }
}

/// `sub` appears in `all` in order (other items may sit between).
fn in_order(sub: &[String], all: &[String]) -> bool {
    let mut it = all.iter();
    sub.iter().all(|s| it.any(|x| x == s))
}

// r[verify webhost.ws.room-durable]
#[tokio::test]
async fn a_rooms_history_survives_restart_and_concurrent_writers() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("collab.sqlite").to_string_lossy().into_owned();
    let host = host_at(&db).await;
    let server = host.clone().serve("127.0.0.1:0".parse().unwrap()).await.unwrap();

    let mut alice = connect(server.addr, "/ws/notes", None).await;
    let mut bob = connect(server.addr, "/ws/notes", None).await;
    assert!(history(&mut alice).await.is_empty());
    assert!(history(&mut bob).await.is_empty());
    let mut other = connect(server.addr, "/ws/elsewhere", None).await;
    assert!(history(&mut other).await.is_empty());

    const N: usize = 40;
    let a_ops: Vec<String> = (0..N).map(|i| format!("alice-{i}")).collect();
    let b_ops: Vec<String> = (0..N).map(|i| format!("bob-{i}")).collect();
    let (mut a_tx, a_rx) = alice.split();
    let (mut b_tx, b_rx) = bob.split();
    let (ao, bo) = (a_ops.clone(), b_ops.clone());
    let send_a = tokio::spawn(async move {
        for op in ao {
            a_tx.send(Message::Text(op.into())).await.unwrap();
        }
        a_tx
    });
    let send_b = tokio::spawn(async move {
        for op in bo {
            b_tx.send(Message::Text(op.into())).await.unwrap();
        }
        b_tx
    });
    let read = |mut rx: futures_util::stream::SplitStream<Ws>| async move {
        let mut got = Vec::new();
        while got.len() < N {
            match tokio::time::timeout(Duration::from_secs(10), rx.next()).await {
                Ok(Some(Ok(Message::Text(t)))) => got.push(t.to_string()),
                Ok(Some(Ok(_))) => {}
                _ => break,
            }
        }
        got
    };
    let (a_got, b_got) = tokio::join!(read(a_rx), read(b_rx));
    let _a_tx = send_a.await.unwrap();
    let _b_tx = send_b.await.unwrap();
    assert_eq!(a_got, b_ops, "alice receives every one of bob's ops, in order, once");
    assert_eq!(b_got, a_ops, "bob receives every one of alice's ops, in order, once");
    assert!(next_text(&mut other, 300).await.is_none(), "another room hears nothing");

    // a late joiner gets everything, each author's ops in order
    let mut carol = connect(server.addr, "/ws/notes", None).await;
    let h = history(&mut carol).await;
    assert_eq!(h.len(), 2 * N);
    assert!(in_order(&a_ops, &h) && in_order(&b_ops, &h));
    server.stop().await;
    drop(host);

    // the host restarts on the same database: the room is still there
    let host = host_at(&db).await;
    let server = host.clone().serve("127.0.0.1:0".parse().unwrap()).await.unwrap();
    let mut dave = connect(server.addr, "/ws/notes", None).await;
    let h2 = history(&mut dave).await;
    assert_eq!(h2, h, "after a restart the room's history is exactly what it was");
    let mut eve = connect(server.addr, "/ws/elsewhere", None).await;
    assert!(history(&mut eve).await.is_empty(), "rooms stay separate after a restart");
    // frank listens first: the host stores a message before it passes
    // it on, so once frank hears it a new joiner's history holds it
    let mut frank = connect(server.addr, "/ws/notes", None).await;
    assert_eq!(history(&mut frank).await, h);
    dave.send(Message::Text("dave-after-restart".into())).await.unwrap();
    assert_eq!(next_text(&mut frank, 5000).await.as_deref(), Some("dave-after-restart"));
    let mut gina = connect(server.addr, "/ws/notes", None).await;
    let last = history(&mut gina).await;
    assert_eq!(last.last().map(String::as_str), Some("dave-after-restart"));
    assert_eq!(last.len(), 2 * N + 1);
    server.stop().await;
}

// r[verify webhost.ws.room-namespace]
#[test]
fn a_room_name_cannot_reach_another_routes_room() {
    let routes = vec![
        PageWsRoute { path: "/ws/:room".into(), room: "{room}".into(), middleware: vec![] },
        PageWsRoute { path: "/ws-auth/:room".into(), room: "auth:{room}".into(), middleware: vec!["auth".into()] },
    ];
    let room = |p: &str| match_ws_route(&routes, p).unwrap().1;
    assert_eq!(room("/ws-auth/secret"), "auth:secret");
    assert_ne!(room("/ws/auth:secret"), "auth:secret", "an open route forged the guarded room");
    assert_ne!(room("/ws/auth%3Asecret"), "auth:secret", "an encoded colon forged the guarded room");
    assert_ne!(room("/ws/auth%253Asecret"), room("/ws/auth%3Asecret"));
    assert_eq!(room("/ws/plain"), "plain", "an ordinary name is unchanged");

    // a value is placed once and never read as a template again
    let mut p = BTreeMap::new();
    p.insert("channel".to_owned(), "channel".to_owned());
    assert_eq!(interpolate_template("t:{channel}", &p), "t:channel");
    let mut p = BTreeMap::new();
    p.insert("a".to_owned(), "{b}".to_owned());
    p.insert("b".to_owned(), "x".to_owned());
    assert_eq!(interpolate_template("{a}-{b}", &p), "{b}-x");
    let mut p = BTreeMap::new();
    p.insert("room".to_owned(), "r".to_owned());
    p.insert("roomy".to_owned(), "R".to_owned());
    assert_eq!(interpolate_template(":room/:roomy", &p), "r/R", "a longer name is not cut by a shorter one");

    let sse = vec![PageSseRoute { path: "/events/:channel".into(), channel: "t:{channel}".into(), middleware: vec![] }];
    assert_eq!(match_sse_route(&sse, "/events/channel").unwrap().1, "t:channel");
}

// r[verify webhost.ws.room-namespace]
#[tokio::test]
async fn an_open_route_cannot_eavesdrop_on_a_guarded_room() {
    let host = host_at(":memory:").await;
    let login = host.send(LocalRequest::post_json("/login", "{}")).await;
    let cookie = login.cookie_value("nina_session").unwrap();
    let server = host.clone().serve("127.0.0.1:0".parse().unwrap()).await.unwrap();

    let mut member = connect(server.addr, "/ws-auth/secret", Some(&cookie)).await;
    let mut member2 = connect(server.addr, "/ws-auth/secret", Some(&cookie)).await;
    let mut spy = connect(server.addr, "/ws/auth:secret", None).await;
    let mut spy2 = connect(server.addr, "/ws/auth%3Asecret", None).await;
    for ws in [&mut member, &mut member2, &mut spy, &mut spy2] {
        let _ = history(ws).await;
    }
    member.send(Message::Text("classified".into())).await.unwrap();
    assert_eq!(next_text(&mut member2, 3000).await.as_deref(), Some("classified"));
    assert!(next_text(&mut spy, 500).await.is_none(), "the open route heard the guarded room");
    assert!(next_text(&mut spy2, 300).await.is_none(), "the encoded open route heard the guarded room");
    spy.send(Message::Text("injected".into())).await.unwrap();
    assert!(next_text(&mut member, 500).await.is_none(), "the open route wrote into the guarded room");
    server.stop().await;
}

/// A raw upgraded socket, for frames tungstenite will not send.
async fn raw_ws(addr: std::net::SocketAddr, path: &str) -> TcpStream {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut buf = [0u8; 1024];
    let n = s.read(&mut buf).await.unwrap();
    assert!(String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 101"));
    s
}

/// One masked client frame.
fn frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut f = vec![0x80 | opcode];
    let len = payload.len();
    if len < 126 {
        f.push(0x80 | len as u8);
    } else if len < 65536 {
        f.push(0x80 | 126);
        f.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        f.push(0x80 | 127);
        f.extend_from_slice(&(len as u64).to_be_bytes());
    }
    let mask = [1u8, 2, 3, 4];
    f.extend_from_slice(&mask);
    f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    f
}

/// The server dropped `s` within `ms`: the read reaches EOF or fails.
/// Frames it sent first (the history frame) are skipped.
async fn closed(s: &mut TcpStream, ms: u64) -> bool {
    let mut buf = vec![0u8; 64 * 1024];
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(left, s.read(&mut buf)).await {
            Ok(Ok(0)) | Ok(Err(_)) => return true,
            Ok(Ok(_)) => continue,
            Err(_) => return false,
        }
    }
}

// r[verify webhost.ws.frame-limits]
#[tokio::test]
async fn oversized_and_malformed_frames_are_refused_and_the_room_lives_on() {
    let host = host_at(":memory:").await;
    let server = host.clone().serve("127.0.0.1:0".parse().unwrap()).await.unwrap();
    let mut watcher = connect(server.addr, "/ws/room", None).await;
    let _ = history(&mut watcher).await;

    // a 2 MiB text message: refused, the sender is closed, nothing is passed on
    let mut big = raw_ws(server.addr, "/ws/room").await;
    let huge = "x".repeat(2 * 1024 * 1024);
    let _ = big.write_all(&frame(0x1, huge.as_bytes())).await;
    assert!(closed(&mut big, 5000).await, "a 2 MiB message must close the sender");
    assert!(next_text(&mut watcher, 500).await.is_none(), "the oversized message reached the room");

    // a frame header that claims an absurd length is refused at once
    let mut liar = raw_ws(server.addr, "/ws/room").await;
    let mut hdr = vec![0x81, 0x80 | 127];
    hdr.extend_from_slice(&(1u64 << 40).to_be_bytes());
    hdr.extend_from_slice(&[1, 2, 3, 4]);
    liar.write_all(&hdr).await.unwrap();
    assert!(closed(&mut liar, 5000).await, "a 1 TiB frame header must close the sender");

    // text that is not UTF-8
    let mut bad = raw_ws(server.addr, "/ws/room").await;
    bad.write_all(&frame(0x1, &[0x66, 0xff, 0xfe, 0x67])).await.unwrap();
    assert!(closed(&mut bad, 5000).await, "invalid UTF-8 text must close the sender");
    assert!(next_text(&mut watcher, 300).await.is_none());

    // a binary frame is not passed on and does not break the sender
    let mut writer = connect(server.addr, "/ws/room", None).await;
    let _ = history(&mut writer).await;
    writer.send(Message::Binary(vec![0u8, 1, 2].into())).await.unwrap();
    assert!(next_text(&mut watcher, 300).await.is_none());

    // a message just under the limit still works, and the room still works
    let ok = "y".repeat(64 * 1024);
    writer.send(Message::Text(ok.clone().into())).await.unwrap();
    assert_eq!(next_text(&mut watcher, 5000).await.as_deref(), Some(ok.as_str()));
    writer.send(Message::Text("still here".into())).await.unwrap();
    assert_eq!(next_text(&mut watcher, 5000).await.as_deref(), Some("still here"));

    // closed senders are gone from the hub
    for _ in 0..50 {
        if host.ws_stats().live_connections == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(host.ws_stats().live_connections, 2, "refused senders must leave the room");
    server.stop().await;
}
