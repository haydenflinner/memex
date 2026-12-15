//! Reusable deterministic torture & load-testing suite for `literate-webhost`.
//!
//! Invoked directly via `tools/nina torture` (or `cargo test -p literate-webhost --test torture -- --nocapture`).
//! Emits structured `TORTURE_METRIC { ... }` JSON lines for automated reporting and timing.

use futures_util::StreamExt as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use webhost::{query_ro_mount, LocalRequest, RoMountConfig, TlsConfig, WebHost, WebHostConfig};

fn emit_metric(scenario: &str, elapsed_ms: u128, details: serde_json::Value) {
    let line = serde_json::json!({
        "suite": "webhost",
        "scenario": scenario,
        "status": "pass",
        "elapsed_ms": elapsed_ms,
        "metrics": details,
    });
    println!("TORTURE_METRIC {line}");
}

const TORTURE_APP_MIMAS: &str = r#"
use "web-kit";

fn web_manifest() -> str {
    """{
        "app_name": "nina-torture-app",
        "migrations": [
            {
                "version": "0001_torture_init",
                "sql": "CREATE TABLE IF NOT EXISTS torture_items (id INTEGER PRIMARY KEY AUTOINCREMENT, tag TEXT NOT NULL); CREATE INDEX IF NOT EXISTS idx_torture_tag ON torture_items(tag);"
            }
        ],
        "routes": [
            { "method": "POST", "pattern": "/login", "name": "login" },
            { "method": "POST", "pattern": "/logout", "name": "logout" },
            { "method": "GET", "pattern": "/me", "name": "me", "middleware": ["auth"] },
            { "method": "GET", "pattern": "/limited", "name": "limited", "middleware": ["throttle:3,60"] }
        ],
        "sse": [
            { "path": "/events/:channel", "channel": "t:{channel}" }
        ],
        "ws": [
            { "path": "/ws/:room", "room": "{room}" },
            { "path": "/ws-auth/:room", "room": "auth:{room}", "middleware": ["auth"] }
        ]
    }"""
}

fn handle_req(req_json: str) -> WebTurn {
    let ctx = json_doc(req_json);
    let route = req_route(ctx);

    if route == "login" {
        return with_effects(
            ok_json("{\"logged_in\":true}"),
            [eff_auth_login("alice", "member")],
        );
    }

    if route == "logout" {
        return with_effects(
            ok_json("{\"logged_out\":true}"),
            [eff_auth_logout()],
        );
    }

    if route == "me" {
        let uid = req_user_id(ctx);
        return ok_json(f"{{\"user_id\":{json_str(uid)}}}");
    }

    if route == "limited" {
        return ok_json("{\"ok\":true}");
    }

    not_found_json("not found")
}

fn handle_job(job_json: str) -> WebTurn {
    let ctx = json_doc(job_json);
    let kind = ctx.get("kind").str_or("");
    if kind == "always_fail" {
        return status_json(500, "intentional job failure");
    }
    ok_json("{\"done\":true}")
}
"#;

#[tokio::test]
async fn torture_ws_slow_consumer_broadcast_flood() {
    let started = Instant::now();
    let cfg = WebHostConfig {
        page_source: TORTURE_APP_MIMAS.to_owned(),
        ws_outbound_capacity: 32,
        enable_background_workers: false,
        ..WebHostConfig::default()
    };
    let host = WebHost::build(cfg).await.expect("build ws torture host");
    let server = host
        .clone()
        .serve("127.0.0.1:0".parse().unwrap())
        .await
        .expect("serve ws torture host");

    let ws_url = format!("ws://{}/ws/flood", server.addr);

    // 1 fast consumer that continuously drains frames.
    let (mut fast_ws, _) = tokio_tungstenite::connect_async(&ws_url)
        .await
        .expect("connect fast consumer");
    let fast_received = Arc::new(AtomicUsize::new(0));
    let fast_rx_cnt = Arc::clone(&fast_received);
    let fast_reader = tokio::spawn(async move {
        while let Some(Ok(_frame)) = fast_ws.next().await {
            fast_rx_cnt.fetch_add(1, Ordering::Relaxed);
        }
    });

    // 4 slow/stalled consumers: complete WS handshake, then deliberately NEVER read from TCP!
    let mut stalled_clients = Vec::new();
    for _ in 0..4 {
        let (ws, _) = tokio_tungstenite::connect_async(&ws_url)
            .await
            .expect("connect stalled consumer");
        stalled_clients.push(ws);
    }

    // Wait for all 5 connections to register.
    for _ in 0..40 {
        if host.ws_stats().live_connections == 5 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(host.ws_stats().live_connections, 5);

    // Flood 1,500 x 8 KiB messages (~12 MiB fan-out) into the room.
    // Slow consumers' OS TCP receive buffers + bounded 32-slot queues fill and trigger eviction,
    // while the actively-draining fast consumer stays connected and receives frames.
    let payload = "M".repeat(8 * 1024);
    let total_msgs = 1_500usize;
    for i in 0..total_msgs {
        host.broadcast_ws("flood", &format!("{i}:{payload}"), None);
        if i % 8 == 7 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    // Wait briefly for evicted server tasks to finish teardown.
    let mut stats = host.ws_stats();
    for _ in 0..100 {
        stats = host.ws_stats();
        if stats.evicted_slow_consumers == 4 && stats.live_connections == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }

    assert_eq!(
        stats.evicted_slow_consumers, 4,
        "all 4 slow consumers must be evicted under flood (and fast consumer spared); stats={stats:?}"
    );
    assert_eq!(
        stats.live_connections, 1,
        "only the fast consumer should remain connected; stats={stats:?}"
    );
    assert!(
        fast_received.load(Ordering::Relaxed) >= total_msgs / 2,
        "fast consumer must drain frames during flood; got {}",
        fast_received.load(Ordering::Relaxed)
    );

    drop(stalled_clients);
    fast_reader.abort();
    server.stop().await;

    emit_metric(
        "ws_slow_consumer_broadcast_flood",
        started.elapsed().as_millis(),
        serde_json::json!({
            "messages_broadcast": total_msgs,
            "payload_bytes": payload.len(),
            "outbound_capacity": stats.outbound_capacity,
            "slow_consumers_evicted": stats.evicted_slow_consumers,
            "fast_consumer_received": fast_received.load(Ordering::Relaxed),
            "remaining_live_conns": stats.live_connections,
        }),
    );
}

#[tokio::test]
async fn torture_sse_high_churn_storm_and_channel_cap() {
    let started = Instant::now();
    let cap_limit = 12usize;
    let cfg = WebHostConfig {
        page_source: TORTURE_APP_MIMAS.to_owned(),
        max_sse_channels: cap_limit,
        enable_background_workers: false,
        ..WebHostConfig::default()
    };
    let host = WebHost::build(cfg).await.expect("build sse torture host");
    let server = host
        .clone()
        .serve("127.0.0.1:0".parse().unwrap())
        .await
        .expect("serve sse torture host");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();

    // Wave 1: High-churn storm — open and immediately drop 72 distinct SSE channels.
    let churn_count = 72usize;
    for batch in 0..9 {
        let mut futs = Vec::new();
        for j in 0..8 {
            let idx = batch * 8 + j;
            let url = format!("http://{}/events/churn-{idx}", server.addr);
            let c = client.clone();
            futs.push(tokio::spawn(async move {
                let mut resp = c.get(&url).send().await.expect("sse connect");
                assert_eq!(resp.status().as_u16(), 200);
                // Read initial `connected` event, then drop response stream immediately.
                let first = tokio::time::timeout(Duration::from_secs(2), resp.chunk())
                    .await
                    .expect("sse connected chunk timeout")
                    .expect("sse chunk ok")
                    .expect("sse chunk bytes");
                assert!(String::from_utf8_lossy(&first).contains("connected"));
            }));
        }
        for f in futs {
            f.await.unwrap();
        }
    }

    // Wait for dropped TCP streams to release RAII SseSubscription guards -> zero leaked channels!
    for _ in 0..100 {
        if host.sse_stats().live_channels == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        host.sse_stats().live_channels,
        0,
        "all churned SSE channels must be retired on disconnect"
    );

    // Wave 2: Hold `cap_limit` live distinct channels open and hammer overflow requests.
    let mut held_streams = Vec::new();
    for i in 0..cap_limit {
        let url = format!("http://{}/events/held-{i}", server.addr);
        let mut resp = client.get(&url).send().await.expect("open held sse");
        assert_eq!(resp.status().as_u16(), 200);
        let _ = tokio::time::timeout(Duration::from_secs(2), resp.chunk())
            .await
            .unwrap();
        held_streams.push(resp);
    }
    assert_eq!(host.sse_stats().live_channels, cap_limit);

    let overflow_attempts = 8usize;
    for i in 0..overflow_attempts {
        let url = format!("http://{}/events/overflow-{i}", server.addr);
        let resp = client.get(&url).send().await.expect("overflow sse req");
        assert_eq!(
            resp.status().as_u16(),
            503,
            "new SSE channel beyond cap must return 503 Service Unavailable"
        );
    }
    let stats_at_cap = host.sse_stats();
    assert_eq!(stats_at_cap.live_channels, cap_limit);
    assert!(stats_at_cap.rejected_at_cap >= overflow_attempts as u64);

    // Drop held streams and prove live_channels returns to 0.
    drop(held_streams);
    for _ in 0..100 {
        if host.sse_stats().live_channels == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let final_stats = host.sse_stats();
    assert_eq!(final_stats.live_channels, 0);

    server.stop().await;

    emit_metric(
        "sse_high_churn_storm_and_channel_cap",
        started.elapsed().as_millis(),
        serde_json::json!({
            "churned_channels": churn_count,
            "max_channels": cap_limit,
            "overflow_503s": stats_at_cap.rejected_at_cap,
            "leaked_channels_after_drop": final_stats.live_channels,
        }),
    );
}

#[tokio::test]
async fn torture_queue_crash_reclaim_and_concurrent_migration_race() {
    let started = Instant::now();
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("shared-webhost.sqlite");
    let db_str = db_path.to_string_lossy().into_owned();

    // Part A1: 8 concurrent WebHost startups racing on the exact same SQLite migration file!
    let mut boot_tasks = Vec::new();
    for _ in 0..8 {
        let p = db_str.clone();
        boot_tasks.push(tokio::spawn(async move {
            WebHost::build(WebHostConfig {
                page_source: TORTURE_APP_MIMAS.to_owned(),
                sqlite_path: p,
                enable_background_workers: false,
                queue_lease_ms: 80,
                ..WebHostConfig::default()
            })
            .await
        }));
    }
    let mut first_host = None;
    for t in boot_tasks {
        let h = t
            .await
            .unwrap()
            .expect("concurrent migration startup must succeed cleanly");
        if first_host.is_none() {
            first_host = Some(h);
        }
    }
    let host = first_host.unwrap();
    let mig_rows = host
        .sql_scalar_i64("SELECT count(*) FROM nina_migrations WHERE version = '0001_torture_init'")
        .await
        .unwrap()
        .unwrap_or(0);
    assert_eq!(mig_rows, 1);

    // Part A2: Failing multi-statement migration rolls back completely (no partial DDL left behind).
    let broken_page = r#"
use "web-kit";
fn web_manifest() -> str {
    """{
        "app_name": "broken-mig",
        "migrations": [
            {
                "version": "0001_torture_init",
                "sql": "CREATE TABLE IF NOT EXISTS torture_items (id INTEGER PRIMARY KEY AUTOINCREMENT, tag TEXT NOT NULL); CREATE INDEX IF NOT EXISTS idx_torture_tag ON torture_items(tag);"
            },
            {
                "version": "0002_half_broken",
                "sql": "CREATE TABLE should_not_exist (id INTEGER PRIMARY KEY); THIS IS NOT VALID SQL;"
            }
        ],
        "routes": []
    }"""
}
fn handle_req(req_json: str) -> WebTurn { ok_json("{}") }
"#;
    let broken_err = WebHost::build(WebHostConfig {
        page_source: broken_page.to_owned(),
        sqlite_path: db_str.clone(),
        enable_background_workers: false,
        ..WebHostConfig::default()
    })
    .await;
    assert!(broken_err.is_err(), "broken migration must fail startup");
    let partial_tbl = host
        .sql_scalar_i64(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='should_not_exist'",
        )
        .await
        .unwrap()
        .unwrap_or(0);
    assert_eq!(
        partial_tbl, 0,
        "transactional migration rollback must leave zero partial tables"
    );

    // Part A3: Tampered SQL for an already-applied migration fails checksum verification.
    let tampered_page = r#"
use "web-kit";
fn web_manifest() -> str {
    """{
        "app_name": "tampered-mig",
        "migrations": [
            {
                "version": "0001_torture_init",
                "sql": "CREATE TABLE IF NOT EXISTS torture_items (id INTEGER PRIMARY KEY, tampered TEXT);"
            }
        ],
        "routes": []
    }"""
}
fn handle_req(req_json: str) -> WebTurn { ok_json("{}") }
"#;
    let tamper_err = WebHost::build(WebHostConfig {
        page_source: tampered_page.to_owned(),
        sqlite_path: db_str.clone(),
        enable_background_workers: false,
        ..WebHostConfig::default()
    })
    .await
    .err()
    .expect("tampered migration checksum must be rejected");
    assert!(
        tamper_err.to_string().contains("checksum mismatch"),
        "expected checksum mismatch error, got {tamper_err}"
    );

    // Part B: Queue worker crash & expired lease reclaim + dead-letter stress.
    for i in 0..10 {
        host.enqueue_job("default", "work", &format!("k-{i}"), "ok", 2)
            .await
            .unwrap();
    }
    // Simulate 10 crashed workers holding expired leases on attempt 1 of 2.
    host.sql_exec(
        "UPDATE nina_jobs
         SET status = 'running', attempts = 1, reserved_at = 1,
             lease_token = 'crashed-worker-token', lease_expires_at = 1
         WHERE job_kind = 'work'",
    )
    .await
    .unwrap();

    let mut reclaimed = 0usize;
    while host.process_one_queued_job().await.unwrap() {
        reclaimed += 1;
    }
    assert_eq!(reclaimed, 10, "all 10 crashed-lease jobs must be reclaimed");
    let done_cnt = host
        .sql_scalar_i64("SELECT count(*) FROM nina_jobs WHERE job_kind = 'work' AND status = 'done'")
        .await
        .unwrap()
        .unwrap_or(0);
    assert_eq!(done_cnt, 10);

    // Simulate 5 crashed workers already at max_attempts (2/2) with expired leases -> dead-lettered!
    for i in 0..5 {
        host.enqueue_job("default", "exhausted", &format!("dead-{i}"), "p", 2)
            .await
            .unwrap();
    }
    host.sql_exec(
        "UPDATE nina_jobs
         SET status = 'running', attempts = 2, reserved_at = 1,
             lease_token = 'dead-worker-token', lease_expires_at = 1
         WHERE job_kind = 'exhausted'",
    )
    .await
    .unwrap();

    // Triggering a poll cycle dead-letters expired max-attempt rows cleanly.
    let _ = host.process_one_queued_job().await.unwrap();
    let failed_cnt = host
        .sql_scalar_i64(
            "SELECT count(*) FROM nina_jobs WHERE job_kind = 'exhausted' AND status = 'failed'",
        )
        .await
        .unwrap()
        .unwrap_or(0);
    let dlq_cnt = host
        .sql_scalar_i64("SELECT count(*) FROM nina_failed_jobs WHERE job_kind = 'exhausted'")
        .await
        .unwrap()
        .unwrap_or(0);
    assert_eq!(failed_cnt, 5);
    assert_eq!(dlq_cnt, 5);

    emit_metric(
        "queue_crash_reclaim_and_migration_race",
        started.elapsed().as_millis(),
        serde_json::json!({
            "concurrent_migration_boots": 8,
            "rollback_verified": true,
            "checksum_mismatch_rejected": true,
            "crashed_jobs_reclaimed": reclaimed,
            "expired_max_attempt_dead_lettered": dlq_cnt,
        }),
    );
}

async fn raw_ws_upgrade_status(addr: std::net::SocketAddr, path: &str, extra_headers: &str) -> u16 {
    let mut stream = TcpStream::connect(addr).await.expect("tcp connect");
    let req = format!(
        "GET {path} HTTP/1.1\r\n\
         Host: {addr}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\
         {extra_headers}\r\n"
    );
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut buf = [0u8; 1024];
    let n = stream.read(&mut buf).await.unwrap();
    let head = String::from_utf8_lossy(&buf[..n]);
    head.lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0)
}

#[tokio::test]
async fn torture_spoofed_xff_ws_origin_tls_secure_and_logout_replay() {
    let started = Instant::now();
    let host = WebHost::build(WebHostConfig {
        page_source: TORTURE_APP_MIMAS.to_owned(),
        enable_background_workers: false,
        ..WebHostConfig::default()
    })
    .await
    .expect("build auth/rate-limit torture host");

    // 1. Spoofed X-Forwarded-For / CF-Connecting-IP burst MUST NOT bypass rate limit!
    let mut ok_hits = 0usize;
    let mut throttled_hits = 0usize;
    for i in 0..20 {
        let spoof = format!("203.0.113.{}", (i % 200) + 1);
        let resp = host
            .send(
                LocalRequest::get("/limited")
                    .with_remote_ip("198.51.100.77")
                    .with_header("x-forwarded-for", &spoof)
                    .with_header("cf-connecting-ip", &spoof),
            )
            .await;
        if resp.status == 200 {
            ok_hits += 1;
        } else if resp.status == 429 {
            throttled_hits += 1;
        } else {
            panic!("unexpected status {} on /limited", resp.status);
        }
    }
    assert_eq!(ok_hits, 3, "throttle:3,60 must admit exactly 3 hits");
    assert_eq!(throttled_hits, 17, "spoofed IP headers must still hit 429");

    // When trusted_proxies is configured, ONLY that proxy CIDR's forwarded header is honored.
    let proxy_host = WebHost::build(WebHostConfig {
        page_source: TORTURE_APP_MIMAS.to_owned(),
        trusted_proxies: vec!["10.0.0.0/8".into()],
        enable_background_workers: false,
        ..WebHostConfig::default()
    })
    .await
    .expect("build trusted-proxy torture host");
    for i in 1..=5 {
        let resp = proxy_host
            .send(
                LocalRequest::get("/limited")
                    .with_remote_ip("10.1.2.3")
                    .with_header("x-forwarded-for", format!("192.0.2.{i}")),
            )
            .await;
        assert_eq!(
            resp.status, 200,
            "trusted proxy forwarding distinct client IPs must have distinct buckets"
        );
    }
    // Untrusted peer on the same host STILL cannot spoof X-Forwarded-For!
    let mut untrusted_429 = 0usize;
    for i in 1..=6 {
        let resp = proxy_host
            .send(
                LocalRequest::get("/limited")
                    .with_remote_ip("198.51.100.88")
                    .with_header("x-forwarded-for", format!("203.0.113.{i}")),
            )
            .await;
        if resp.status == 429 {
            untrusted_429 += 1;
        }
    }
    assert_eq!(untrusted_429, 3, "untrusted peer must still be throttled after 3 hits");

    // 2. Post-logout session cookie replay MUST be rejected via server-side revocation table.
    let login_resp = host.send(LocalRequest::post_json("/login", "{}")).await;
    assert_eq!(login_resp.status, 200);
    let auth_cookie = login_resp
        .cookie_value("nina_session")
        .expect("login must set nina_session cookie");
    let me_ok = host
        .send(LocalRequest::get("/me").with_cookie("nina_session", &auth_cookie))
        .await;
    assert_eq!(me_ok.status, 200);

    let logout_resp = host
        .send(LocalRequest::post_json("/logout", "{}").with_cookie("nina_session", &auth_cookie))
        .await;
    assert_eq!(logout_resp.status, 200);

    let replay = host
        .send(LocalRequest::get("/me").with_cookie("nina_session", &auth_cookie))
        .await;
    assert_eq!(
        replay.status, 401,
        "replaying a pre-logout nina_session cookie must be rejected with 401"
    );

    // 3. Server-side session expiration rejects expired cookies even with valid encryption key.
    let short_ttl_host = WebHost::build(WebHostConfig {
        page_source: TORTURE_APP_MIMAS.to_owned(),
        session_ttl_secs: 1,
        enable_background_workers: false,
        ..WebHostConfig::default()
    })
    .await
    .unwrap();
    let short_login = short_ttl_host
        .send(LocalRequest::post_json("/login", "{}"))
        .await;
    let short_cookie = short_login.cookie_value("nina_session").unwrap();
    assert_eq!(
        short_ttl_host
            .send(LocalRequest::get("/me").with_cookie("nina_session", &short_cookie))
            .await
            .status,
        200
    );
    tokio::time::sleep(Duration::from_millis(1_150)).await;
    assert_eq!(
        short_ttl_host
            .send(LocalRequest::get("/me").with_cookie("nina_session", &short_cookie))
            .await
            .status,
        401,
        "expired session cookie must be rejected server-side"
    );

    // 4. WebSocket browser Origin validation (cross-origin, untrusted same-site, missing Origin with cookie).
    let fresh_login = host.send(LocalRequest::post_json("/login", "{}")).await;
    let ws_cookie = fresh_login.cookie_value("nina_session").unwrap();
    let server = host
        .clone()
        .serve("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();

    let bad_cross = raw_ws_upgrade_status(
        server.addr,
        "/ws-auth/room1",
        &format!("Cookie: nina_session={ws_cookie}\r\nOrigin: https://evil.example\r\n"),
    )
    .await;
    assert_eq!(bad_cross, 403, "cross-origin WS upgrade must be 403");

    let bad_same_site = raw_ws_upgrade_status(
        server.addr,
        "/ws-auth/room1",
        &format!(
            "Cookie: nina_session={ws_cookie}\r\nOrigin: http://sub.127.0.0.1:{}\r\nSec-Fetch-Site: same-site\r\n",
            server.addr.port()
        ),
    )
    .await;
    assert_eq!(
        bad_same_site, 403,
        "untrusted same-site WS upgrade with session cookie must be 403"
    );

    let missing_origin = raw_ws_upgrade_status(
        server.addr,
        "/ws-auth/room1",
        &format!("Cookie: nina_session={ws_cookie}\r\n"),
    )
    .await;
    assert_eq!(
        missing_origin, 403,
        "cookie-bearing WS upgrade missing Origin must be 403"
    );

    // Matching same-origin WS upgrade with valid session cookie succeeds (101).
    let mut req = format!("ws://{}/ws-auth/room1", server.addr)
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("Cookie", format!("nina_session={ws_cookie}").parse().unwrap());
    req.headers_mut()
        .insert("Origin", format!("http://{}", server.addr).parse().unwrap());
    let (_ws_ok, resp_ok) = tokio_tungstenite::connect_async(req)
        .await
        .expect("same-origin authenticated WS upgrade must succeed");
    assert_eq!(resp_ok.status().as_u16(), 101);
    server.stop().await;

    // 5. TLS server MUST set `Secure` flag on `nina_session` cookie.
    let tls_host = WebHost::build(WebHostConfig {
        page_source: TORTURE_APP_MIMAS.to_owned(),
        enable_background_workers: false,
        ..WebHostConfig::default()
    })
    .await
    .unwrap();
    let tls_server = tls_host
        .serve_tls(
            "127.0.0.1:0".parse().unwrap(),
            TlsConfig::SelfSigned {
                extra_sans: vec!["127.0.0.1".into(), "localhost".into()],
            },
        )
        .await
        .expect("bind TLS server");
    let cert = reqwest::Certificate::from_pem(tls_server.tls_cert_pem.as_deref().unwrap().as_bytes())
        .unwrap();
    let tls_client = reqwest::Client::builder()
        .add_root_certificate(cert)
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let https_login = tls_client
        .post(format!("https://{}/login", tls_server.addr))
        .header("content-type", "application/json")
        .body("{}")
        .send()
        .await
        .expect("HTTPS login");
    assert_eq!(https_login.status().as_u16(), 200);
    let set_cookie = https_login
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        set_cookie.contains("nina_session=")
            && set_cookie.contains("Secure")
            && set_cookie.contains("HttpOnly"),
        "HTTPS session cookie must carry Secure + HttpOnly; got {set_cookie:?}"
    );
    tls_server.stop().await;

    emit_metric(
        "spoofed_xff_ws_origin_tls_secure_and_logout_replay",
        started.elapsed().as_millis(),
        serde_json::json!({
            "spoofed_xff_429s": throttled_hits,
            "logout_replay_blocked": true,
            "server_side_expiry_enforced": true,
            "ws_origin_denials": 3,
            "tls_secure_cookie_verified": true,
        }),
    );
}

#[tokio::test]
async fn torture_ro_mount_concurrency_bytes_and_deadline() {
    let started = Instant::now();
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("ro-torture.sqlite");
    {
        let c = rusqlite::Connection::open(&db_path).unwrap();
        c.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE items (id INTEGER PRIMARY KEY, body TEXT NOT NULL);",
        )
        .unwrap();
        let mut stmt = c.prepare("INSERT INTO items VALUES (?1, ?2)").unwrap();
        let pad = "B".repeat(2_048);
        for i in 0..160 {
            stmt.execute((i, &pad)).unwrap();
        }
    }

    let cfg = RoMountConfig::new("ro-torture", &db_path)
        .with_allowed_tables(["items"])
        .with_max_bytes(16_384)
        .with_timeout_ms(25);

    let mut tasks = Vec::new();
    for tid in 0..20usize {
        let c = cfg.clone();
        tasks.push(tokio::spawn(async move {
            match tid % 4 {
                0 => {
                    let rows = query_ro_mount(c, "SELECT id FROM items WHERE id < 5".into(), vec![])
                        .await
                        .expect("small valid ro_mount query must succeed");
                    assert_eq!(rows.len(), 5);
                    "ok"
                }
                1 => {
                    let err = query_ro_mount(c, "SELECT id, body FROM items".into(), vec![])
                        .await
                        .expect_err("oversized result must trip byte budget");
                    assert!(err.contains("byte budget") || err.contains("size budget"));
                    "byte_cap"
                }
                2 => {
                    let err = query_ro_mount(
                        c,
                        "SELECT replace(replace(replace(replace('aaaaaaaaaa', 'a', 'bbbbbbbbbb'), 'b', 'cccccccccc'), 'c', 'dddddddddd'), 'd', 'eeeeeeeeee')".into(),
                        vec![],
                    )
                    .await
                    .expect_err("100 KiB replace allocation bomb must fail under 16 KiB SQLITE_LIMIT_LENGTH");
                    assert!(err.contains("size budget") || err.contains("too big"));
                    "alloc_bomb"
                }
                _ => {
                    let err = query_ro_mount(
                        c,
                        "SELECT count(*) FROM items a, items b, items c, items d".into(),
                        vec![],
                    )
                    .await
                    .expect_err("runaway cross-join must time out");
                    assert!(err.contains("timed out") || err.contains("deadline") || err.contains("concurrency"));
                    "timeout"
                }
            }
        }));
    }

    let mut counts = std::collections::BTreeMap::new();
    for t in tasks {
        let label = t.await.unwrap();
        *counts.entry(label).or_insert(0usize) += 1;
    }

    emit_metric(
        "ro_mount_concurrency_bytes_and_deadline",
        started.elapsed().as_millis(),
        serde_json::json!({
            "concurrent_tasks": 20,
            "outcomes": counts,
        }),
    );
}

/// A job whose lease another worker takes while it runs. The page's own
/// `db_exec` hands the lease to "other-worker", as a reclaim would.
const FENCE_PAGE: &str = r#"
use "web-kit";
fn web_manifest() -> str {
    """{ "app_name": "fence", "routes": [] }"""
}
fn handle_req(_req_json: str) -> WebTurn { ok_text("") }
fn handle_job(job_json: str) -> WebTurn {
    let ctx = json_doc(job_json)
    if req_step(ctx) == 0 {
        return need_host("stolen", [eff_db_exec("x", "UPDATE nina_jobs SET lease_token = 'other-worker', lease_expires_at = 9999999999999 WHERE job_key = 'fence'", "[]")])
    }
    ok_json("{\"done\":true}")
}
"#;

// A worker that lost its lease MUST NOT write its outcome: the row stays
// with the new owner, and no job log row records a run.
#[tokio::test]
async fn torture_queue_lease_fencing_after_a_reclaim() {
    let host = WebHost::build(WebHostConfig {
        page_source: FENCE_PAGE.to_owned(),
        enable_background_workers: false,
        ..WebHostConfig::default()
    })
    .await
    .expect("fence page mounts");
    host.enqueue_job("default", "work", "fence", "p", 3).await.unwrap();
    assert!(host.process_one_queued_job().await.unwrap(), "the job is claimed and run");
    let status = host
        .sql_scalar_str("SELECT status FROM nina_jobs WHERE job_key = 'fence'")
        .await
        .unwrap();
    assert_eq!(status.as_deref(), Some("running"), "the old worker must not mark the job done");
    let owner = host
        .sql_scalar_str("SELECT lease_token FROM nina_jobs WHERE job_key = 'fence'")
        .await
        .unwrap();
    assert_eq!(owner.as_deref(), Some("other-worker"), "the new owner keeps its lease");
    let logged = host
        .sql_scalar_i64("SELECT count(*) FROM nina_job_log WHERE job_key = 'fence'")
        .await
        .unwrap()
        .unwrap_or(0);
    assert_eq!(logged, 0, "a fenced-out worker writes no job log row");
}
