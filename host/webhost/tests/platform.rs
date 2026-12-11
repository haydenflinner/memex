//! End-to-end integration tests for Full Laravel Platform Semantics on `literate-webhost`.

use futures_util::{SinkExt as _, StreamExt as _};
use std::collections::BTreeMap;
use std::time::Duration;
use webhost::{LocalRequest, RoMountConfig, TlsConfig, WebHost, WebHostConfig};

const PHASE1_APP_MIMAS: &str = r#"
use "web-kit";

fn web_manifest() -> str {
    """{
        "app_name": "phase1-test-app",
        "migrations": [
            {
                "version": "0001_create_notes",
                "sql": "CREATE TABLE IF NOT EXISTS notes (id INTEGER PRIMARY KEY AUTOINCREMENT, slug TEXT UNIQUE NOT NULL, title TEXT NOT NULL, author TEXT NOT NULL);"
            },
            {
                "version": "0002_seed_meta",
                "sql": "CREATE TABLE IF NOT EXISTS app_meta (k TEXT PRIMARY KEY, v TEXT NOT NULL); INSERT OR IGNORE INTO app_meta (k, v) VALUES ('version', '1');"
            }
        ],
        "routes": [
            { "method": "GET", "pattern": "/csrf", "name": "csrf" },
            { "method": "POST", "pattern": "/login", "name": "login" },
            { "method": "GET", "pattern": "/me", "name": "me", "middleware": ["auth"] },
            { "method": "GET", "pattern": "/notes/:slug", "name": "notes.show" },
            { "method": "POST", "pattern": "/notes", "name": "notes.create", "middleware": ["auth", "csrf"] },
            { "method": "GET", "pattern": "/kv/{key}", "name": "kv.get" },
            { "method": "POST", "pattern": "/kv/{key}", "name": "kv.set" },
            { "method": "DELETE", "pattern": "/kv/{key}", "name": "kv.del" },
            { "method": "GET", "pattern": "/kv-list/:prefix", "name": "kv.list" },
            { "method": "GET", "pattern": "/files/*rest", "name": "files.show" },
            { "method": "GET", "pattern": "/repo/items", "name": "repo.items" },
            { "method": "GET", "pattern": "/repo/secret", "name": "repo.secret" },
            { "method": "GET", "pattern": "/limited", "name": "limited", "middleware": ["throttle:2,60"] }
        ]
    }"""
}

fn handle_req(req_json: str) -> WebTurn {
    let ctx = json_doc(req_json);
    let route = req_route(ctx);
    let step = req_step(ctx);

    if route == "csrf" {
        let tok = req_csrf_token(ctx);
        let theme = req_cookie(ctx, "theme");
        let resp = ok_json(f"{{\"csrf_token\":{json_str(tok)},\"theme\":{json_str(theme)}}}");
        return with_cookie(
            with_header(resp, "X-App-Name", "phase1-test-app"),
            "theme",
            "nord",
            3600,
            "httponly,samesite=lax,signed",
        );
    }

    if route == "login" {
        let body = req_json_body(ctx);
        let uid = body.get("user_id").str_or("");
        if uid == "" {
            return bad_request_json("missing user_id");
        }
        return with_effects(
            ok_json(f"{{\"logged_in\":true,\"user_id\":{json_str(uid)}}}"),
            [
                eff_auth_login(uid, "member"),
                eff_session_set("greeting", f"hi-{uid}"),
            ],
        );
    }

    if route == "me" {
        let uid = req_user_id(ctx);
        let role = req_user_role(ctx);
        let greeting = req_session_get(ctx, "greeting");
        let theme = req_cookie(ctx, "theme");
        return ok_json(
            f"{{\"user_id\":{json_str(uid)},\"role\":{json_str(role)},\"greeting\":{json_str(greeting)},\"theme\":{json_str(theme)}}}"
        );
    }

    if route == "notes.create" {
        if step == 0 {
            let body = req_json_body(ctx);
            let slug = body.get("slug").str_or("");
            let title = body.get("title").str_or("");
            let author = req_user_id(ctx);
            return need_host(
                slug,
                [eff_db_exec(
                    "ins",
                    "INSERT INTO notes (slug, title, author) VALUES (?, ?, ?)",
                    sql_params([slug, title, author]),
                )],
            );
        }
        let ins = req_result(ctx, "ins");
        let ok = ins.get("ok").bool_or(false);
        let row_id = ins.get("last_insert_rowid").int_or(0);
        if !ok {
            let err_msg = ins.get("error").str_or("insert failed");
            return status_json(409, f"{{\"error\":{json_str(err_msg)}}}");
        }
        return with_header(
            created_json(f"{{\"id\":{row_id},\"slug\":{json_str(req_state(ctx))}}}"),
            "X-Note-Slug",
            req_state(ctx),
        );
    }

    if route == "notes.show" {
        if step == 0 {
            let slug = req_param(ctx, "slug");
            return need_host(
                slug,
                [
                    eff_db_query("note", "SELECT id, slug, title, author FROM notes WHERE slug = ?", sql_params([slug])),
                    eff_db_query("meta", "SELECT v FROM app_meta WHERE k = 'version'", "[]"),
                ],
            );
        }
        let rows = req_result(ctx, "note").get("rows");
        let first = rows.at(0);
        let found_slug = first.get("slug").str_or("");
        if found_slug == "" {
            return not_found_json("note not found");
        }
        let title = first.get("title").str_or("");
        let author = first.get("author").str_or("");
        let ver = req_result(ctx, "meta").get("rows").at(0).get("v").str_or("0");
        return ok_json(
            f"{{\"slug\":{json_str(found_slug)},\"title\":{json_str(title)},\"author\":{json_str(author)},\"schema_v\":{json_str(ver)}}}"
        );
    }

    if route == "kv.set" {
        let key = req_param(ctx, "key");
        let val = req_json_body(ctx).get("value").str_or("");
        return with_effects(ok_json(f"{{\"saved\":true,\"key\":{json_str(key)}}}"), [eff_kv_set(key, val)]);
    }

    if route == "kv.get" {
        if step == 0 {
            return need_host("r", [eff_kv_get("item", req_param(ctx, "key"))]);
        }
        let res = req_result(ctx, "item");
        let found = res.get("found").bool_or(false);
        let val = res.get("value").str_or("");
        return ok_json(f"{{\"found\":{found},\"value\":{json_str(val)}}}");
    }

    if route == "kv.del" {
        if step == 0 {
            return need_host("d", [eff_kv_del(req_param(ctx, "key"))]);
        }
        return ok_json("""{"deleted":true}""");
    }

    if route == "kv.list" {
        if step == 0 {
            return need_host("l", [eff_kv_list("items", req_param(ctx, "prefix"))]);
        }
        let cnt = req_result(ctx, "items").get("count").int_or(0);
        let first_k = req_result(ctx, "items").get("entries").at(0).get("key").str_or("");
        return ok_json(f"{{\"count\":{cnt},\"first\":{json_str(first_k)}}}");
    }

    if route == "files.show" {
        let rest = req_param(ctx, "rest");
        let dl = req_query(ctx, "download");
        return ok_json(f"{{\"rest\":{json_str(rest)},\"download\":{json_str(dl)}}}");
    }

    if route == "repo.items" {
        if step == 0 {
            return need_host("ro", [eff_mount_query("q", "external", "SELECT id, name FROM items ORDER BY id ASC", "[]")]);
        }
        let res = req_result(ctx, "q");
        let cnt = res.get("count").int_or(0);
        let first = res.get("rows").at(0).get("name").str_or("");
        let ok = res.get("ok").bool_or(false);
        return ok_json(f"{{\"ok\":{ok},\"count\":{cnt},\"first\":{json_str(first)}}}");
    }

    if route == "repo.secret" {
        if step == 0 {
            return need_host("sec", [eff_mount_query("q", "external", "SELECT token FROM secrets", "[]")]);
        }
        let res = req_result(ctx, "q");
        let ok = res.get("ok").bool_or(false);
        let err = res.get("error").str_or("");
        return ok_json(f"{{\"ok\":{ok},\"error\":{json_str(err)}}}");
    }

    if route == "limited" {
        return ok_json("""{"ok":true}""");
    }

    pass()
}
"#;

#[tokio::test]
async fn phase1_routing_headers_cookies_sessions_csrf_sqlite_kv_and_ro_mount() {
    // Prepare an external WAL-mode SQLite DB for read-only mount testing.
    let dir = tempfile::tempdir().unwrap();
    let ext_db = dir.path().join("external.sqlite");
    {
        let c = rusqlite::Connection::open(&ext_db).unwrap();
        c.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
             CREATE TABLE secrets (id INTEGER PRIMARY KEY, token TEXT NOT NULL);
             INSERT INTO items (name) VALUES ('widget-a'), ('widget-b');
             INSERT INTO secrets (token) VALUES ('never-expose');",
        )
        .unwrap();
    }

    let host = WebHost::build(WebHostConfig {
        page_source: PHASE1_APP_MIMAS.to_owned(),
        ro_mounts: vec![RoMountConfig::new("external", &ext_db).with_allowed_tables(["items"])],
        ..WebHostConfig::default()
    })
    .await
    .expect("build Phase 1 WebHost");

    // 1. Migrations applied idempotently (2 rows in nina_migrations).
    assert_eq!(
        host.sql_scalar_i64("SELECT count(*) FROM nina_migrations")
            .await
            .unwrap(),
        Some(2)
    );
    // Reloading the exact same page must NOT re-fail migrations!
    host.reload_page(PHASE1_APP_MIMAS, BTreeMap::new())
        .await
        .expect("idempotent reload with migrations");
    assert_eq!(
        host.sql_scalar_i64("SELECT count(*) FROM nina_migrations")
            .await
            .unwrap(),
        Some(2)
    );

    // 2. Arbitrary headers + signed cookie + wildcard route + query param + 405 Method Not Allowed.
    let csrf_resp = host.send(LocalRequest::get("/csrf")).await;
    assert_eq!(csrf_resp.status, 200);
    assert_eq!(csrf_resp.header("x-app-name"), Some("phase1-test-app"));
    let theme_cookie = csrf_resp
        .cookie_value("theme")
        .expect("signed theme cookie set");
    assert!(
        !theme_cookie.contains("nord"),
        "signed cookie must be encrypted on the wire"
    );

    let files = host
        .send(LocalRequest::get("/files/docs/2026/guide.pdf?download=1"))
        .await;
    assert_eq!(files.status, 200);
    let fj: serde_json::Value = serde_json::from_str(&files.text()).unwrap();
    assert_eq!(fj["rest"], "docs/2026/guide.pdf");
    assert_eq!(fj["download"], "1");

    let wrong_method = host.send(LocalRequest::delete("/csrf")).await;
    assert_eq!(wrong_method.status, 405);
    assert_eq!(wrong_method.header("allow"), Some("GET"));

    // 3. Auth middleware blocks unauthenticated GET /me (401).
    let unauth = host.send(LocalRequest::get("/me")).await;
    assert_eq!(unauth.status, 401);

    // 4. Login mints encrypted signed session cookie + rotates CSRF token.
    let login = host
        .send(LocalRequest::post_json("/login", r#"{"user_id":"ada"}"#))
        .await;
    assert_eq!(login.status, 200);
    let sess_cookie = login
        .cookie_value("nina_session")
        .expect("nina_session cookie set");

    // Authenticated GET /me sees user_id, role, session data, and verified signed `theme` cookie.
    let me = host
        .send(
            LocalRequest::get("/me")
                .with_cookie("nina_session", &sess_cookie)
                .with_cookie("theme", &theme_cookie),
        )
        .await;
    assert_eq!(me.status, 200);
    let mj: serde_json::Value = serde_json::from_str(&me.text()).unwrap();
    assert_eq!(mj["user_id"], "ada");
    assert_eq!(mj["role"], "member");
    assert_eq!(mj["greeting"], "hi-ada");
    assert_eq!(mj["theme"], "nord");

    // Tampered signed cookie is silently dropped!
    let me_tampered = host
        .send(
            LocalRequest::get("/me")
                .with_cookie("nina_session", &sess_cookie)
                .with_cookie("theme", "signed:corrupted-payload"),
        )
        .await;
    let mtj: serde_json::Value = serde_json::from_str(&me_tampered.text()).unwrap();
    assert_eq!(mtj["theme"], "");

    // Fetch current session's CSRF token via GET /csrf with session cookie.
    let csrf_with_sess = host
        .send(LocalRequest::get("/csrf").with_cookie("nina_session", &sess_cookie))
        .await;
    let csrf_json: serde_json::Value = serde_json::from_str(&csrf_with_sess.text()).unwrap();
    let csrf_token = csrf_json["csrf_token"].as_str().unwrap().to_owned();
    assert!(!csrf_token.is_empty());

    // 5. CSRF enforcement: missing token -> 419; cross-site Sec-Fetch-Site -> 403; valid token -> 201!
    let no_csrf = host
        .send(
            LocalRequest::post_json("/notes", r#"{"slug":"hello","title":"First Note"}"#)
                .with_cookie("nina_session", &sess_cookie),
        )
        .await;
    assert_eq!(no_csrf.status, 419);

    let cross_site = host
        .send(
            LocalRequest::post_json("/notes", r#"{"slug":"hello","title":"First Note"}"#)
                .with_cookie("nina_session", &sess_cookie)
                .with_header("sec-fetch-site", "cross-site")
                .with_header("x-csrf-token", &csrf_token),
        )
        .await;
    assert_eq!(cross_site.status, 403);

    // Valid CSRF + Auth -> SQLite INSERT via trampoline!
    let created = host
        .send(
            LocalRequest::post_json("/notes", r#"{"slug":"hello","title":"First Note"}"#)
                .with_cookie("nina_session", &sess_cookie)
                .with_header("sec-fetch-site", "same-origin")
                .with_header("x-csrf-token", &csrf_token),
        )
        .await;
    assert_eq!(created.status, 201, "body: {}", created.text());
    assert_eq!(created.header("x-note-slug"), Some("hello"));

    // 6. SQLite READ back via parameterized `:slug` route + multi-query trampoline!
    let shown = host.send(LocalRequest::get("/notes/hello")).await;
    assert_eq!(shown.status, 200);
    let sj: serde_json::Value = serde_json::from_str(&shown.text()).unwrap();
    assert_eq!(sj["slug"], "hello");
    assert_eq!(sj["title"], "First Note");
    assert_eq!(sj["author"], "ada");
    assert_eq!(sj["schema_v"], "1");

    // 7. KV set / get / list / del roundtrip!
    assert_eq!(
        host.send(LocalRequest::post_json("/kv/app:a", r#"{"value":"alpha"}"#))
            .await
            .status,
        200
    );
    assert_eq!(
        host.send(LocalRequest::post_json("/kv/app:b", r#"{"value":"beta"}"#))
            .await
            .status,
        200
    );
    let kg = host.send(LocalRequest::get("/kv/app:a")).await;
    let kgj: serde_json::Value = serde_json::from_str(&kg.text()).unwrap();
    assert_eq!(kgj["found"], true);
    assert_eq!(kgj["value"], "alpha");

    let kl = host.send(LocalRequest::get("/kv-list/app:")).await;
    let klj: serde_json::Value = serde_json::from_str(&kl.text()).unwrap();
    assert_eq!(klj["count"], 2);
    assert_eq!(klj["first"], "app:a");

    assert_eq!(host.send(LocalRequest::delete("/kv/app:a")).await.status, 200);
    let kg2 = host.send(LocalRequest::get("/kv/app:a")).await;
    let kg2j: serde_json::Value = serde_json::from_str(&kg2.text()).unwrap();
    assert_eq!(kg2j["found"], false);

    // 8. External RO SQLite mount: allowlisted table succeeds, unlisted table denied!
    let ro_ok = host.send(LocalRequest::get("/repo/items")).await;
    assert_eq!(ro_ok.status, 200);
    let roj: serde_json::Value = serde_json::from_str(&ro_ok.text()).unwrap();
    assert_eq!(roj["ok"], true);
    assert_eq!(roj["count"], 2);
    assert_eq!(roj["first"], "widget-a");

    let ro_denied = host.send(LocalRequest::get("/repo/secret")).await;
    assert_eq!(ro_denied.status, 200);
    let rdj: serde_json::Value = serde_json::from_str(&ro_denied.text()).unwrap();
    assert_eq!(rdj["ok"], false);

    // 9. Throttle middleware returns 429 + Retry-After after limit (2 per 60s).
    assert_eq!(
        host.send(LocalRequest::get("/limited").with_remote_ip("198.51.100.7"))
            .await
            .status,
        200
    );
    assert_eq!(
        host.send(LocalRequest::get("/limited").with_remote_ip("198.51.100.7"))
            .await
            .status,
        200
    );
    let throttled = host
        .send(LocalRequest::get("/limited").with_remote_ip("198.51.100.7"))
        .await;
    assert_eq!(throttled.status, 429);
    assert!(throttled.header("retry-after").is_some());
}

const PHASE2_REALTIME_MIMAS: &str = r#"
use "web-kit";

fn web_manifest() -> str {
    """{
        "app_name": "phase2-realtime",
        "migrations": [
            {
                "version": "0001_ws_messages",
                "sql": "CREATE TABLE IF NOT EXISTS ws_messages (id INTEGER PRIMARY KEY AUTOINCREMENT, room TEXT NOT NULL, sender TEXT NOT NULL, body TEXT NOT NULL);"
            }
        ],
        "routes": [
            { "method": "GET", "pattern": "/ping", "name": "ping" },
            { "method": "POST", "pattern": "/publish/:channel", "name": "sse.pub" }
        ],
        "sse": [
            { "path": "/events/:channel", "channel": "ch:{channel}" }
        ],
        "ws": [
            { "path": "/ws/:room", "room": "{room}" }
        ]
    }"""
}

fn handle_req(req_json: str) -> WebTurn {
    let ctx = json_doc(req_json);
    let route = req_route(ctx);

    if route == "ping" {
        return ok_json("""{"tls":"ok","runtime":"nina-laravel"}""");
    }

    if route == "sse.pub" {
        let ch = req_param(ctx, "channel");
        let body = req_json_body(ctx);
        let ev = body.get("event").str_or("update");
        let data = body.get("data").str_or("");
        return with_effects(
            ok_json(f"{{\"published\":true,\"channel\":{json_str(ch)}}}"),
            [eff_sse_publish(f"ch:{ch}", ev, data, "evt-1")],
        );
    }

    pass()
}

fn handle_ws(ws_json: str) -> WebTurn {
    let ctx = json_doc(ws_json);
    let ev = ctx.get("event").str_or("");
    let room = ctx.get("room").str_or("");
    let conn_id = ctx.get("conn_id").str_or("");
    let msg = ctx.get("message").str_or("");

    if ev == "connect" {
        return ok_text(f"welcome:{room}:{conn_id}");
    }

    if ev == "message" {
        return with_effects(
            ok_text(f"ack:{msg}"),
            [
                eff_db_exec(
                    "log_ws",
                    "INSERT INTO ws_messages (room, sender, body) VALUES (?, ?, ?)",
                    sql_params([room, conn_id, msg]),
                ),
                eff_ws_broadcast(room, f"room:{room}:{msg}", conn_id),
            ],
        );
    }

    ok_text("")
}
"#;

#[tokio::test]
async fn phase2_live_https_self_signed_tls_handshake() {
    let host = WebHost::build(WebHostConfig {
        page_source: PHASE2_REALTIME_MIMAS.to_owned(),
        ..WebHostConfig::default()
    })
    .await
    .expect("build TLS host");

    let server = host
        .serve_tls("127.0.0.1:0".parse().unwrap(), TlsConfig::self_signed())
        .await
        .expect("bind self-signed TLS server");

    let pem = server
        .tls_cert_pem
        .as_deref()
        .expect("self-signed PEM exported");
    let cert = reqwest::Certificate::from_pem(pem.as_bytes()).expect("valid PEM cert");

    let client = reqwest::Client::builder()
        .add_root_certificate(cert)
        .timeout(Duration::from_secs(5))
        .build()
        .expect("build rustls client");

    let url = format!("https://127.0.0.1:{}/ping", server.addr.port());
    let resp = client.get(&url).send().await.expect("HTTPS GET /ping");
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.contains("\"tls\":\"ok\""), "unexpected body: {body}");

    server.stop().await;
}

#[tokio::test]
async fn phase2_live_sse_event_stream_delivery() {
    let host = WebHost::build(WebHostConfig {
        page_source: PHASE2_REALTIME_MIMAS.to_owned(),
        ..WebHostConfig::default()
    })
    .await
    .expect("build SSE host");

    let server = host
        .clone()
        .serve("127.0.0.1:0".parse().unwrap())
        .await
        .expect("bind SSE server");

    let client = reqwest::Client::new();
    let sse_url = format!("http://{}/events/alerts", server.addr);
    let resp = client.get(&sse_url).send().await.expect("connect SSE");
    assert_eq!(resp.status(), 200);
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(ct.contains("text/event-stream"), "got content-type: {ct}");

    let mut stream = resp.bytes_stream();

    // First chunk is the immediate `connected` event.
    let first = tokio::time::timeout(Duration::from_secs(3), stream.next())
        .await
        .expect("SSE connected timeout")
        .expect("SSE stream item")
        .expect("SSE bytes");
    let first_str = String::from_utf8_lossy(&first);
    assert!(
        first_str.contains("event: connected") && first_str.contains("ch:alerts"),
        "unexpected initial SSE chunk: {first_str}"
    );

    // Trigger `eff_sse_publish` from the Nina page over HTTP POST.
    let pub_url = format!("http://{}/publish/alerts", server.addr);
    let pub_resp = client
        .post(&pub_url)
        .header("content-type", "application/json")
        .body(r#"{"event":"alert","data":"deploy-green"}"#)
        .send()
        .await
        .expect("POST /publish/alerts");
    assert_eq!(pub_resp.status(), 200);

    // Live SSE subscriber receives the published event!
    let mut collected = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline {
        if let Ok(Some(Ok(chunk))) =
            tokio::time::timeout(Duration::from_millis(500), stream.next()).await
        {
            collected.push_str(&String::from_utf8_lossy(&chunk));
            if collected.contains("deploy-green") {
                break;
            }
        }
    }
    assert!(
        collected.contains("event: alert") && collected.contains("deploy-green"),
        "expected SSE event `alert` with `deploy-green`, got: {collected}"
    );

    drop(stream);
    server.stop().await;
}

#[tokio::test]
async fn phase2_live_websocket_connect_message_and_room_broadcast() {
    let host = WebHost::build(WebHostConfig {
        page_source: PHASE2_REALTIME_MIMAS.to_owned(),
        ..WebHostConfig::default()
    })
    .await
    .expect("build WS host");

    let server = host
        .clone()
        .serve("127.0.0.1:0".parse().unwrap())
        .await
        .expect("bind WS server");

    let ws_url = format!("ws://{}/ws/lobby", server.addr);
    let (mut ws_a, _) = tokio_tungstenite::connect_async(&ws_url)
        .await
        .expect("connect ws client A");
    let (mut ws_b, _) = tokio_tungstenite::connect_async(&ws_url)
        .await
        .expect("connect ws client B");

    // Both clients receive welcome message from Nina `handle_ws` `connect` event.
    let w_a = tokio::time::timeout(Duration::from_secs(3), ws_a.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .into_text()
        .unwrap();
    let w_b = tokio::time::timeout(Duration::from_secs(3), ws_b.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .into_text()
        .unwrap();
    assert!(w_a.starts_with("welcome:lobby:ws-"), "got {w_a}");
    assert!(w_b.starts_with("welcome:lobby:ws-"), "got {w_b}");

    // Client A sends a chat message -> A gets `ack:...`, B gets `room:lobby:...`, and DB logs it!
    ws_a.send(tokio_tungstenite::tungstenite::Message::Text(
        "hello-from-a".into(),
    ))
    .await
    .expect("send WS message");

    let ack_a = tokio::time::timeout(Duration::from_secs(3), ws_a.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .into_text()
        .unwrap();
    assert_eq!(ack_a.as_str(), "ack:hello-from-a");

    let bcast_b = tokio::time::timeout(Duration::from_secs(3), ws_b.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .into_text()
        .unwrap();
    assert_eq!(bcast_b.as_str(), "room:lobby:hello-from-a");

    // Verify `handle_ws` persisted the message to SQLite!
    assert_eq!(
        host.sql_scalar_str("SELECT body FROM ws_messages WHERE room = 'lobby'")
            .await
            .unwrap()
            .as_deref(),
        Some("hello-from-a")
    );

    let _ = ws_a.close(None).await;
    let _ = ws_b.close(None).await;
    server.stop().await;
}

const PHASE3_PRODUCTION_MIMAS: &str = r#"
use "web-kit";

fn web_manifest() -> str {
    """{
        "app_name": "phase3-prod-app",
        "migrations": [
            {
                "version": "0001_prod_tables",
                "sql": "CREATE TABLE IF NOT EXISTS job_results (job_key TEXT PRIMARY KEY, attempts INTEGER NOT NULL, note TEXT NOT NULL); CREATE TABLE IF NOT EXISTS cron_ticks (id INTEGER PRIMARY KEY AUTOINCREMENT, ran_at INTEGER NOT NULL);"
            }
        ],
        "routes": [
            { "method": "POST", "pattern": "/jobs/flaky", "name": "jobs.flaky" },
            { "method": "POST", "pattern": "/jobs/doom", "name": "jobs.doom" },
            { "method": "POST", "pattern": "/cache/:key", "name": "cache.put" },
            { "method": "GET", "pattern": "/cache/:key", "name": "cache.get" },
            { "method": "DELETE", "pattern": "/cache/:key", "name": "cache.del" },
            { "method": "POST", "pattern": "/blob/:name", "name": "blob.put" },
            { "method": "GET", "pattern": "/blob/:name", "name": "blob.get" },
            { "method": "DELETE", "pattern": "/blob/:name", "name": "blob.del" },
            { "method": "GET", "pattern": "/blobs", "name": "blob.list" },
            { "method": "POST", "pattern": "/password/test", "name": "pw.test" },
            { "method": "POST", "pattern": "/mail/rich", "name": "mail.rich" },
            { "method": "GET", "pattern": "/rl-check", "name": "rl.check" }
        ],
        "schedules": [
            { "name": "heartbeat", "cron": "@every 40ms", "handler": "heartbeat" }
        ]
    }"""
}

fn handle_req(req_json: str) -> WebTurn {
    let ctx = json_doc(req_json);
    let route = req_route(ctx);
    let step = req_step(ctx);

    if route == "jobs.flaky" {
        return with_effects(
            ok_json("""{"queued":"flaky"}"""),
            [eff_queue_push("emails", "flaky_digest", "k-flaky", "report-42", 3)],
        );
    }

    if route == "jobs.doom" {
        return with_effects(
            ok_json("""{"queued":"doom"}"""),
            [eff_queue_push("default", "always_fail", "k-doom", "bad-payload", 2)],
        );
    }

    if route == "cache.put" {
        let key = req_param(ctx, "key");
        let body = req_json_body(ctx);
        let val = body.get("value").str_or("");
        let ttl_ms = body.get("ttl_ms").int_or(5000);
        return with_effects(
            ok_json("""{"cached":true}"""),
            [eff_cache_put_ms(key, val, ttl_ms)],
        );
    }

    if route == "cache.get" {
        if step == 0 {
            return need_host("c", [eff_cache_get("c", req_param(ctx, "key"))]);
        }
        let res = req_result(ctx, "c");
        let hit = res.get("hit").bool_or(false);
        let val = res.get("value").str_or("");
        return ok_json(f"{{\"hit\":{hit},\"value\":{json_str(val)}}}");
    }

    if route == "cache.del" {
        return with_effects(ok_json("""{"forgotten":true}"""), [eff_cache_forget(req_param(ctx, "key"))]);
    }

    if route == "blob.put" {
        let name = req_param(ctx, "name");
        let content = req_json_body(ctx).get("content").str_or("");
        if step == 0 {
            return need_host("p", [eff_storage_put(f"uploads/{name}", content)]);
        }
        let ok = req_result(ctx, f"uploads/{name}").get("ok").bool_or(false);
        return ok_json(f"{{\"ok\":{ok}}}");
    }

    if route == "blob.get" {
        let name = req_param(ctx, "name");
        if step == 0 {
            return need_host("g", [eff_storage_get("f", f"uploads/{name}")]);
        }
        let res = req_result(ctx, "f");
        let found = res.get("found").bool_or(false);
        let content = res.get("content").str_or("");
        return ok_json(f"{{\"found\":{found},\"content\":{json_str(content)}}}");
    }

    if route == "blob.del" {
        let name = req_param(ctx, "name");
        return with_effects(ok_json("""{"deleted":true}"""), [eff_storage_del(f"uploads/{name}")]);
    }

    if route == "blob.list" {
        if step == 0 {
            return need_host("ls", [eff_storage_list("ls", "uploads")]);
        }
        let res = req_result(ctx, "ls");
        let cnt = res.get("count").int_or(0);
        let first = res.get("files").at(0).str_or("");
        return ok_json(f"{{\"count\":{cnt},\"first\":{json_str(first)}}}");
    }

    if route == "pw.test" {
        let body = req_json_body(ctx);
        let pw = body.get("password").str_or("");
        let wrong = body.get("wrong").str_or("");
        if step == 0 {
            return need_host("hashed", [eff_hash_password("h", pw)]);
        }
        if step == 1 {
            let h = req_result(ctx, "h").get("hash").str_or("");
            return need_host(
                h,
                [
                    eff_verify_password("v_ok", pw, h),
                    eff_verify_password("v_bad", wrong, h),
                ],
            );
        }
        let ok1 = req_result(ctx, "v_ok").get("valid").bool_or(false);
        let ok2 = req_result(ctx, "v_bad").get("valid").bool_or(false);
        return ok_json(f"{{\"hash_ok\":{ok1},\"wrong_ok\":{ok2}}}");
    }

    if route == "mail.rich" {
        let spec = """{"from":"ops@nina.test","reply_to":"support@nina.test","text":"Plain digest","html":"<h1>HTML Digest</h1>","attachments":[{"name":"summary.csv","mime":"text/csv","content":"a,b\\n1,2\\n","base64":false}]}""";
        return with_effects(
            ok_json("""{"sent":true}"""),
            [eff_mail_rich("founder@nina.test", "Daily Digest", spec)],
        );
    }

    if route == "rl.check" {
        if step == 0 {
            return need_host("rl", [eff_rate_limit("rl", "custom-bucket", 2, 60)]);
        }
        let res = req_result(ctx, "rl");
        let allowed = res.get("allowed").bool_or(false);
        let rem = res.get("remaining").int_or(0);
        if !allowed {
            return status_json(429, """{"error":"bucket_exhausted"}""");
        }
        return ok_json(f"{{\"allowed\":true,\"remaining\":{rem}}}");
    }

    pass()
}

fn handle_job(job_json: str) -> WebTurn {
    let ctx = json_doc(job_json);
    let kind = ctx.get("kind").str_or("");
    let key = ctx.get("key").str_or("");
    let payload = ctx.get("payload").str_or("");
    let attempts = ctx.get("attempts").int_or(1);

    if kind == "flaky_digest" {
        if attempts < 2 {
            return status_text(503, "transient upstream glitch");
        }
        let spec = """{"from":"jobs@nina.test","text":"Job finished","html":"<p>Job finished</p>","attachments":[]}""";
        return with_effects(
            ok_text("done"),
            [
                eff_db_exec(
                    "rec",
                    "INSERT OR REPLACE INTO job_results (job_key, attempts, note) VALUES (?, ?, ?)",
                    f"[{json_str(key)},{attempts},{json_str(payload)}]",
                ),
                eff_mail_rich("alerts@nina.test", "Job Done", spec),
            ],
        );
    }

    if kind == "always_fail" {
        return status_text(500, "permanent boom");
    }

    ok_text("ignored")
}

fn handle_cron(cron_json: str) -> WebTurn {
    let ctx = json_doc(cron_json);
    let ran_at = ctx.get("ran_at").int_or(0);
    with_effects(
        ok_text("tick-ok"),
        [eff_db_exec(
            "tick",
            "INSERT INTO cron_ticks (ran_at) VALUES (?)",
            f"[{ran_at}]",
        )],
    )
}
"#;

#[tokio::test]
async fn phase3_db_queue_retry_dead_letter_cron_cache_storage_auth_and_rich_mail() {
    let mail_hook: webhost::MailHook = std::sync::Arc::new(|_email| Box::pin(async { Ok(()) }));
    let storage_tmp = tempfile::tempdir().unwrap();

    let host = WebHost::build(WebHostConfig {
        page_source: PHASE3_PRODUCTION_MIMAS.to_owned(),
        storage_dir: Some(storage_tmp.path().to_path_buf()),
        mail_hook: Some(mail_hook),
        mail: webhost::MailConfig {
            mailer: None,
            form_to: Some("ops@nina.test".to_owned()),
            form_from: Some("noreply@nina.test".to_owned()),
        },
        ..WebHostConfig::default()
    })
    .await
    .expect("build Phase 3 production WebHost");

    // 1. Async DB queue worker: flaky job retries once and succeeds; doomed job moves to dead-letter `nina_failed_jobs`!
    assert_eq!(
        host.send(LocalRequest::post_json("/jobs/flaky", "{}"))
            .await
            .status,
        200
    );
    assert_eq!(
        host.send(LocalRequest::post_json("/jobs/doom", "{}"))
            .await
            .status,
        200
    );

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let done_attempts = host
            .sql_scalar_i64("SELECT attempts FROM job_results WHERE job_key = 'k-flaky'")
            .await
            .unwrap();
        let failed_cnt = host
            .sql_scalar_i64("SELECT count(*) FROM nina_failed_jobs WHERE job_key = 'k-doom'")
            .await
            .unwrap();
        if done_attempts == Some(2) && failed_cnt == Some(1) {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for background DB queue worker (done={done_attempts:?}, failed={failed_cnt:?})"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    assert_eq!(
        host.sql_scalar_str("SELECT error FROM nina_failed_jobs WHERE job_key = 'k-doom'")
            .await
            .unwrap()
            .as_deref(),
        Some("permanent boom")
    );
    assert_eq!(
        host.sql_scalar_i64("SELECT attempts FROM nina_failed_jobs WHERE job_key = 'k-doom'")
            .await
            .unwrap(),
        Some(2)
    );

    // 2. Scheduled cron task (`@every 40ms`) executes automatically & logs to `nina_cron_runs` + SQLite!
    let cron_deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let ticks = host
            .sql_scalar_i64("SELECT count(*) FROM cron_ticks")
            .await
            .unwrap()
            .unwrap_or(0);
        let runs = host
            .sql_scalar_i64("SELECT count(*) FROM nina_cron_runs WHERE task_name = 'heartbeat' AND status = 'ok'")
            .await
            .unwrap()
            .unwrap_or(0);
        if ticks >= 2 && runs >= 2 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < cron_deadline,
            "timed out waiting for cron scheduler (ticks={ticks}, runs={runs})"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    // 3. Cache TTL put -> immediate hit -> expire after 100ms -> miss!
    assert_eq!(
        host.send(LocalRequest::post_json(
            "/cache/ephemeral",
            r#"{"value":"hot-data","ttl_ms":80}"#,
        ))
        .await
        .status,
        200
    );
    let c1: serde_json::Value =
        serde_json::from_str(&host.send(LocalRequest::get("/cache/ephemeral")).await.text())
            .unwrap();
    assert_eq!(c1["hit"], true);
    assert_eq!(c1["value"], "hot-data");

    tokio::time::sleep(Duration::from_millis(120)).await;
    let c2: serde_json::Value =
        serde_json::from_str(&host.send(LocalRequest::get("/cache/ephemeral")).await.text())
            .unwrap();
    assert_eq!(c2["hit"], false);

    // Cache put + explicit forget.
    host.send(LocalRequest::post_json(
        "/cache/manual",
        r#"{"value":"stay","ttl_ms":60000}"#,
    ))
    .await;
    host.send(LocalRequest::delete("/cache/manual")).await;
    let c3: serde_json::Value =
        serde_json::from_str(&host.send(LocalRequest::get("/cache/manual")).await.text()).unwrap();
    assert_eq!(c3["hit"], false);

    // 4. Scoped per-page blob storage put / get / list / delete!
    let put_b = host
        .send(LocalRequest::post_json(
            "/blob/readme.txt",
            r#"{"content":"hello scoped storage"}"#,
        ))
        .await;
    assert_eq!(put_b.status, 200);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&put_b.text()).unwrap()["ok"],
        true
    );

    let get_b: serde_json::Value =
        serde_json::from_str(&host.send(LocalRequest::get("/blob/readme.txt")).await.text())
            .unwrap();
    assert_eq!(get_b["found"], true);
    assert_eq!(get_b["content"], "hello scoped storage");

    let list_b: serde_json::Value =
        serde_json::from_str(&host.send(LocalRequest::get("/blobs")).await.text()).unwrap();
    assert_eq!(list_b["count"], 1);
    assert_eq!(list_b["first"], "uploads/readme.txt");

    assert_eq!(
        host.send(LocalRequest::delete("/blob/readme.txt"))
            .await
            .status,
        200
    );
    let get_b2: serde_json::Value =
        serde_json::from_str(&host.send(LocalRequest::get("/blob/readme.txt")).await.text())
            .unwrap();
    assert_eq!(get_b2["found"], false);

    // 5. Bcrypt password hashing & verification via `laravel::hash`!
    let pw_resp: serde_json::Value = serde_json::from_str(
        &host
            .send(LocalRequest::post_json(
                "/password/test",
                r#"{"password":"correct-horse","wrong":"bad-guess"}"#,
            ))
            .await
            .text(),
    )
    .unwrap();
    assert_eq!(pw_resp["hash_ok"], true);
    assert_eq!(pw_resp["wrong_ok"], false);

    // 6. Rich HTML + text + attachment mail!
    assert_eq!(
        host.send(LocalRequest::post_json("/mail/rich", "{}"))
            .await
            .status,
        200
    );
    let mails = host.captured_mails();
    let rich = mails
        .iter()
        .find(|m| m.subject == "Daily Digest")
        .expect("captured rich email");
    assert_eq!(rich.to, vec!["founder@nina.test"]);
    assert_eq!(rich.text, "Plain digest");
    assert_eq!(rich.html.as_deref(), Some("<h1>HTML Digest</h1>"));
    assert_eq!(rich.attachments, vec!["summary.csv"]);
    assert!(
        mails.iter().any(|m| m.subject == "Job Done"),
        "background queue job should also send HTML mail"
    );

    // 7. Imperative rate limit effect returns 429 on 3rd attempt!
    assert_eq!(
        host.send(LocalRequest::get("/rl-check").with_remote_ip("203.0.113.5"))
            .await
            .status,
        200
    );
    assert_eq!(
        host.send(LocalRequest::get("/rl-check").with_remote_ip("203.0.113.5"))
            .await
            .status,
        200
    );
    assert_eq!(
        host.send(LocalRequest::get("/rl-check").with_remote_ip("203.0.113.5"))
            .await
            .status,
        429
    );
}

#[tokio::test]
async fn phase4_full_platform_demo_page_end_to_end() {
    // 1. Static Mimas checks on `full-platform-demo.mimas` pass with 0 errors and 0 warnings.
    let spliced = literate_eval::splice_includes(webhost::FULL_PLATFORM_DEMO_MIMAS, |name| {
        (name == "web-kit").then(|| webhost::WEB_KIT_MIMAS.to_owned())
    })
    .expect("splice web-kit into full-platform-demo");
    let report = literate_eval::run_source(&spliced);
    assert!(
        report.compile_error.is_none(),
        "demo compile error: {:?}",
        report.compile_error
    );
    assert!(
        report.compile_warnings.is_empty(),
        "demo compile warnings: {:?}",
        report.compile_warnings
    );
    assert!(
        report.results.len() >= 5,
        "expected >= 5 demo checks, got {}",
        report.results.len()
    );
    for r in &report.results {
        assert!(
            r.ok,
            "demo check failed on line {}: {:?}",
            r.check.line, r.message
        );
    }

    // 2. Boot live WebHost with `FULL_PLATFORM_DEMO_MIMAS`.
    let mail_hook: webhost::MailHook = std::sync::Arc::new(|_email| Box::pin(async { Ok(()) }));
    let storage_tmp = tempfile::tempdir().unwrap();
    let host = WebHost::build(WebHostConfig {
        page_source: webhost::FULL_PLATFORM_DEMO_MIMAS.to_owned(),
        storage_dir: Some(storage_tmp.path().to_path_buf()),
        mail_hook: Some(mail_hook),
        mail: webhost::MailConfig {
            mailer: None,
            form_to: Some("editor@nina.test".to_owned()),
            form_from: Some("demo@nina.test".to_owned()),
        },
        ..WebHostConfig::default()
    })
    .await
    .expect("build demo WebHost");

    let server = host
        .clone()
        .serve("127.0.0.1:0".parse().unwrap())
        .await
        .expect("serve demo WebHost");
    let base = format!("http://{}", server.addr);
    let client = reqwest::Client::new();

    // 3. Connect live SSE stream & live WebSocket client before publishing!
    let sse_resp = client
        .get(format!("{base}/events/feed"))
        .send()
        .await
        .expect("connect demo SSE");
    assert_eq!(sse_resp.status(), 200);
    let mut sse_stream = sse_resp.bytes_stream();
    let first_sse = tokio::time::timeout(Duration::from_secs(3), sse_stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&first_sse).contains("demo:feed"));

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{}/ws/lobby", server.addr))
        .await
        .expect("connect demo WS");
    let ws_welcome = tokio::time::timeout(Duration::from_secs(3), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .into_text()
        .unwrap();
    assert_eq!(ws_welcome.as_str(), "connected:demo:lobby");

    // 4. Set site title in KV, then register a user (bcrypt + SQLite + signed session + signed cookie).
    assert_eq!(
        host.send(LocalRequest::post_json(
            "/kv/site_title",
            r#"{"value":"Vannevar Val.town"}"#,
        ))
        .await
        .status,
        200
    );
    let reg = host
        .send(LocalRequest::post_json(
            "/auth/register",
            r#"{"email":"ada@nina.test","password":"super-secret-pass"}"#,
        ))
        .await;
    assert_eq!(reg.status, 201, "register body: {}", reg.text());
    let sess = reg.cookie_value("nina_session").expect("session cookie");
    let pref = reg.cookie_value("demo_pref").expect("signed pref cookie");

    // 5. GET /auth/me confirms auth middleware + signed cookie + CSRF token.
    let me = host
        .send(
            LocalRequest::get("/auth/me")
                .with_cookie("nina_session", &sess)
                .with_cookie("demo_pref", &pref),
        )
        .await;
    assert_eq!(me.status, 200);
    let me_j: serde_json::Value = serde_json::from_str(&me.text()).unwrap();
    assert_eq!(me_j["user_id"], "ada@nina.test");
    assert_eq!(me_j["pref"], "compact");
    let csrf = me_j["csrf_token"].as_str().unwrap().to_owned();

    // 6. SSR HTML dashboard renders KV title + signed-in user + CSRF token.
    let home = host
        .send(LocalRequest::get("/").with_cookie("nina_session", &sess))
        .await;
    assert_eq!(home.status, 200);
    let home_html = home.text();
    assert!(home_html.starts_with("<!DOCTYPE html>"));
    assert!(home_html.contains("Vannevar Val.town"));
    assert!(home_html.contains("ada@nina.test"));

    // 7. POST /posts creates SQLite row + storage blob + cache forget + SSE + WS + async DB job!
    let created = host
        .send(
            LocalRequest::post_json(
                "/posts",
                r##"{"slug":"launch","title":"Instadeploy Live","markdown":"# Hello World"}"##,
            )
            .with_cookie("nina_session", &sess)
            .with_header("x-csrf-token", &csrf),
        )
        .await;
    assert_eq!(created.status, 201, "create post body: {}", created.text());

    // 8. Cache-aside GET /posts/launch: 1st MISS (reads SQLite + storage), 2nd HIT!
    let p1 = host.send(LocalRequest::get("/posts/launch")).await;
    assert_eq!(p1.status, 200);
    assert_eq!(p1.header("x-cache"), Some("MISS"));
    let p1_j: serde_json::Value = serde_json::from_str(&p1.text()).unwrap();
    assert_eq!(p1_j["title"], "Instadeploy Live");
    assert_eq!(p1_j["markdown"], "# Hello World");

    let p2 = host.send(LocalRequest::get("/posts/launch")).await;
    assert_eq!(p2.status, 200);
    assert_eq!(p2.header("x-cache"), Some("HIT"));

    // 9. Live WebSocket received broadcast `new-post:launch`!
    let ws_ev = tokio::time::timeout(Duration::from_secs(3), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .into_text()
        .unwrap();
    assert_eq!(ws_ev.as_str(), "new-post:launch");

    // 10. Live SSE received both `post.created` and background job's `job.done`!
    let mut sse_buf = String::new();
    let sse_deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    while tokio::time::Instant::now() < sse_deadline {
        if let Ok(Some(Ok(chunk))) =
            tokio::time::timeout(Duration::from_millis(300), sse_stream.next()).await
        {
            sse_buf.push_str(&String::from_utf8_lossy(&chunk));
            if sse_buf.contains("post.created") && sse_buf.contains("job.done") {
                break;
            }
        }
    }
    assert!(
        sse_buf.contains("post.created") && sse_buf.contains("job.done"),
        "expected SSE post.created + job.done, got: {sse_buf}"
    );

    // 11. Background DB job sent rich HTML + attachment email and wrote demo_audit; cron updated KV!
    let mails = host.captured_mails();
    let post_mail = mails
        .iter()
        .find(|m| m.subject == "New post: Instadeploy Live")
        .expect("background job rich email");
    assert_eq!(
        post_mail.html.as_deref(),
        Some("<h1>Published: Instadeploy Live</h1>")
    );
    assert_eq!(post_mail.attachments, vec!["launch.txt"]);

    let cron_deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let kv_resp = host.send(LocalRequest::get("/kv/last_cron_posts")).await;
        let kv_j: serde_json::Value = serde_json::from_str(&kv_resp.text()).unwrap();
        if kv_j["value"] == "1" {
            break;
        }
        assert!(
            tokio::time::Instant::now() < cron_deadline,
            "cron task did not update last_cron_posts to 1 (got {kv_j})"
        );
        tokio::time::sleep(Duration::from_millis(30)).await;
    }

    let audit_resp = host.send(LocalRequest::get("/audit")).await;
    let audit_j: serde_json::Value = serde_json::from_str(&audit_resp.text()).unwrap();
    assert!(audit_j["audit_count"].as_i64().unwrap_or(0) >= 1);
    assert!(audit_j["cron_runs"].as_i64().unwrap_or(0) >= 1);

    drop(sse_stream);
    let _ = ws.close(None).await;
    server.stop().await;
}
