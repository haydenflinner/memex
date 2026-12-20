//! Loopback end-to-end tests for ephemeral per-session page tunnels in `keeper`.
//!
//! Drives both `World` `iroh` frame dispatch (`Frame::TunnelRegister`,
//! `Frame::TunnelClose`, `World::on_leave` teardown) and a real loopback TCP
//! HTTP server delegating to `World::tunnel_http`.

use super::*;
use literate_seal::keycard::{mint, Grant};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

const SECRET: &str = "keeper-e2e-tunnel-root-secret";

fn mint_tunnel_key(id: &str, scope: &str, fx: &str, exp: u64) -> String {
    let now = now_ms().max(0) as u64;
    mint(
        SECRET,
        &Grant {
            id: id.into(),
            parent: String::new(),
            label: "loopback-tunnel".into(),
            scope: scope.into(),
            powers: "read".into(),
            delegate: false,
            ttl: "24h".into(),
            exp,
            fx: fx.into(),
            budget: 0,
            guard: String::new(),
            iat: now,
        },
    )
    .expect("mint keycard")
}

async fn start_loopback_tunnel_server(world: Arc<Mutex<World>>) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let world = world.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let n = match sock.read(&mut tmp).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    raw.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let head_s = String::from_utf8_lossy(&raw[..pos + 4]);
                            content_len = http::content_length(&head_s).unwrap_or(0);
                        }
                    }
                    if let Some(end) = header_end {
                        if raw.len() >= end + content_len {
                            break;
                        }
                    }
                }
                let Some(end) = header_end else { return; };
                let head = String::from_utf8_lossy(&raw[..end]).into_owned();
                let body = &raw[end..raw.len().min(end + content_len)];
                let mut parts = head.split_whitespace();
                let method = parts.next().unwrap_or("");
                let full_path = parts.next().unwrap_or("/");
                let route = full_path.split('?').next().unwrap_or("/");
                let query = full_path.split_once('?').map(|(_, q)| q).unwrap_or("");
                if let Some(resp) = world
                    .lock()
                    .await
                    .tunnel_http(method, route, query, &head, body)
                {
                    let _ = sock.write_all(&resp.to_wire_bytes()).await;
                } else {
                    let _ = sock
                        .write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n")
                        .await;
                }
            });
        }
    });
    addr
}

async fn send_http(
    addr: std::net::SocketAddr,
    method: &str,
    path: &str,
    extra_headers: &[(&str, &str)],
    body: &str,
) -> (u16, String, String) {
    let mut sock = TcpStream::connect(addr).await.unwrap();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(body);
    sock.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    sock.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).into_owned();
    let (head, resp_body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    (status, head.to_string(), resp_body.to_string())
}

// r[verify tunnel.ephemeral.keycard]
// r[verify tunnel.ephemeral.routing]
// r[verify tunnel.ephemeral.invite]
// r[verify tunnel.ephemeral.teardown]
#[tokio::test(flavor = "multi_thread")]
async fn loopback_http_tunnel_round_trip_webhook_preview_invite_rebind_and_teardown() {
    let (_tmp, mut w) = host();
    w.set_tunnel_keycard_secret(SECRET);
    let world = Arc::new(Mutex::new(w));
    let addr = start_loopback_tunnel_server(world.clone()).await;

    let future_exp = (now_ms().max(0) as u64) + 3_600_000;
    let good_kc = mint_tunnel_key("k-e2e-ok", "page:parts/tunnel", "net", future_exp);
    let no_net_kc = mint_tunnel_key("k-e2e-nonet", "page:parts/tunnel", "", future_exp);

    // 1. Missing or non-+net Keycard is refused on registration.
    let (st, _, _) = send_http(
        addr,
        "POST",
        "/v1/tunnel/register",
        &[("Content-Type", "application/json")],
        r#"{"page":"parts/tunnel","slug":"denied-1"}"#,
    )
    .await;
    assert_eq!(st, 401);

    let (st, _, _) = send_http(
        addr,
        "POST",
        "/v1/tunnel/register",
        &[
            ("Content-Type", "application/json"),
            ("X-Memex-Keycard", &no_net_kc),
        ],
        r#"{"page":"parts/tunnel","slug":"denied-2"}"#,
    )
    .await;
    assert_eq!(st, 403);

    // 2. Register live ephemeral webhook + preview tunnel with valid Keycard.
    let reg_body = serde_json::json!({
        "page": "parts/tunnel",
        "slug": "live-demo",
        "mode": "preview",
        "preview_html": "<!doctype html><h1>Live Memex Preview</h1>"
    })
    .to_string();
    let (st, _, resp) = send_http(
        addr,
        "POST",
        "/v1/tunnel/register",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &format!("Bearer {good_kc}")),
        ],
        &reg_body,
    )
    .await;
    assert_eq!(st, 200, "register failed: {resp}");
    let reg_json: serde_json::Value = serde_json::from_str(&resp).unwrap();
    let rebind_secret = reg_json["rebind_secret"].as_str().unwrap().to_string();

    // 3. Deliver a real webhook POST and a WebSocket frame to `/t/live-demo/...`.
    let (st, _, hook_resp) = send_http(
        addr,
        "POST",
        "/t/live-demo/github?branch=main",
        &[
            ("Content-Type", "application/json"),
            ("X-Webhook-Event", "push"),
        ],
        r#"{"repo":"memex","commits":3}"#,
    )
    .await;
    assert_eq!(st, 200, "webhook post failed: {hook_resp}");

    let (st, _, _) = send_http(
        addr,
        "POST",
        "/t/live-demo/ws",
        &[
            ("Content-Type", "application/json"),
            ("X-Tunnel-Kind", "ws_frame"),
        ],
        r#"{"op":"ping"}"#,
    )
    .await;
    assert_eq!(st, 200);

    // 4. GET `/t/live-demo` returns live preview HTML with strict sandbox CSP.
    let (st, preview_head, preview_body) =
        send_http(addr, "GET", "/t/live-demo", &[], "").await;
    assert_eq!(st, 200);
    assert!(preview_head
        .to_ascii_lowercase()
        .contains("content-security-policy: default-src 'none'"));
    assert!(preview_body.contains("Live Memex Preview"));

    // 5. Poll `/v1/tunnel/events` and confirm all three deliveries arrived in order.
    let (st, _, ev_resp) = send_http(
        addr,
        "GET",
        "/v1/tunnel/events?slug=live-demo&since=0",
        &[],
        "",
    )
    .await;
    assert_eq!(st, 200);
    let ev_json: serde_json::Value = serde_json::from_str(&ev_resp).unwrap();
    let events = ev_json["events"].as_array().unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["method"], "POST");
    assert_eq!(events[0]["path"], "/github");
    assert_eq!(events[0]["kind"], "webhook");
    assert_eq!(events[1]["kind"], "ws_frame");
    assert_eq!(events[2]["kind"], "preview");

    // 6. Reverse pre-naming invite (`--as worker-ci`) + 5-minute one-time QR claim + sleep/wake rebind.
    let inv_body = serde_json::json!({
        "as": "worker-ci",
        "page": "parts/tunnel",
        "ttl_sec": 300
    })
    .to_string();
    let (st, _, inv_resp) = send_http(
        addr,
        "POST",
        "/v1/tunnel/invite",
        &[
            ("Content-Type", "application/json"),
            ("X-Memex-Keycard", &good_kc),
        ],
        &inv_body,
    )
    .await;
    assert_eq!(st, 200, "invite failed: {inv_resp}");
    let inv_json: serde_json::Value = serde_json::from_str(&inv_resp).unwrap();
    let qr_tok = inv_json["invite"]["token"].as_str().unwrap().to_string();

    let claim_body = serde_json::json!({
        "token": qr_tok,
        "owner_peer": "worker-boot-1",
        "mode": "webhook"
    })
    .to_string();
    let (st, _, claim_resp) = send_http(
        addr,
        "POST",
        "/v1/tunnel/claim",
        &[("Content-Type", "application/json")],
        &claim_body,
    )
    .await;
    assert_eq!(st, 200, "claim failed: {claim_resp}");
    let claim_json: serde_json::Value = serde_json::from_str(&claim_resp).unwrap();
    let worker_rebind = claim_json["rebind_secret"].as_str().unwrap().to_string();

    // Replay of the one-time QR token fails with 409 Conflict.
    let (st, _, _) = send_http(
        addr,
        "POST",
        "/v1/tunnel/claim",
        &[("Content-Type", "application/json")],
        &claim_body,
    )
    .await;
    assert_eq!(st, 409);

    // Sleep/wake rebind keeps `/t/worker-ci` live under a fresh endpoint.
    let rebind_body = serde_json::json!({
        "slug": "worker-ci",
        "rebind_secret": worker_rebind,
        "owner_peer": "worker-wake-2"
    })
    .to_string();
    let (st, _, reb_resp) = send_http(
        addr,
        "POST",
        "/v1/tunnel/rebind",
        &[("Content-Type", "application/json")],
        &rebind_body,
    )
    .await;
    assert_eq!(st, 200, "rebind failed: {reb_resp}");

    // 7. 1-click teardown returns 200, and subsequent inbound POST returns 410 Gone.
    let close_body = serde_json::json!({
        "slug": "live-demo",
        "rebind_secret": rebind_secret
    })
    .to_string();
    let (st, _, _) = send_http(
        addr,
        "POST",
        "/v1/tunnel/close",
        &[("Content-Type", "application/json")],
        &close_body,
    )
    .await;
    assert_eq!(st, 200);

    let (st, _, _) = send_http(
        addr,
        "POST",
        "/t/live-demo/after-close",
        &[("Content-Type", "application/json")],
        "{}",
    )
    .await;
    assert_eq!(st, 410);
}

// r[verify tunnel.ephemeral.keycard]
// r[verify tunnel.ephemeral.teardown]
#[test]
fn iroh_frame_tunnel_register_and_disconnect_teardown() {
    let (_tmp, mut w) = host();
    w.set_tunnel_keycard_secret(SECRET);
    let future_exp = (now_ms().max(0) as u64) + 3_600_000;
    let kc = mint_tunnel_key("k-iroh-1", "page:parts/tunnel", "net", future_exp);
    w.on_hi(
        "peer-iroh-1",
        Who {
            tab: "t1".into(),
            name: "tunnel-peer".into(),
            hue: 0.0,
        },
    );

    let out = w.on_frame(
        "peer-iroh-1",
        Frame::TunnelRegister {
            keycard: kc,
            page: "parts/tunnel".into(),
            slug: Some("iroh-session".into()),
            mode: Some("webhook".into()),
            ttl_ms: Some(120_000),
            preview_html: None,
            tag: Some("t1".into()),
        },
    );
    assert_eq!(out.len(), 1);
    assert!(matches!(
        &out[0].frame,
        Frame::TunnelRegistered { session, .. } if session.slug == "iroh-session"
    ));

    // Peer disconnecting automatically tears down its ephemeral tunnel.
    w.on_leave("peer-iroh-1");
    let now = now_ms().max(0) as u64;
    let err = w
        .page_tunnels
        .poll_events("iroh-session", 0, now)
        .expect_err("peer disconnect must close session");
    assert_eq!(err, crate::page_tunnel::TunnelError::Closed("iroh-session".into()));
}
