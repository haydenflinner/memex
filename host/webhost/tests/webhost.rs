use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use webhost::{
    CapturedEmail, LocalRequest, MailConfig, MailHook, WebHost, WebHostConfig, VANNEVAR_SITE_MIMAS,
    WEB_KIT_MIMAS,
};

fn ok_hook() -> MailHook {
    Arc::new(|_email| Box::pin(async { Ok(()) }))
}

fn fail_hook() -> MailHook {
    Arc::new(|_email| Box::pin(async { Err("mock send failure".to_owned()) }))
}

async fn waitlist_fixture(hook: Option<MailHook>) -> WebHost {
    let cfg = WebHostConfig {
        page_source: VANNEVAR_SITE_MIMAS.to_owned(),
        sqlite_path: ":memory:".to_owned(),
        rate_limit_salt: Some("local-test-only".to_owned()),
        mail: MailConfig {
            mailer: None,
            form_to: Some("owner@example.test".to_owned()),
            form_from: Some("forms@example.test".to_owned()),
        },
        mail_hook: Some(hook.unwrap_or_else(ok_hook)),
        ..WebHostConfig::default()
    };
    WebHost::build(cfg).await.expect("build WebHost fixture")
}

fn assert_waitlist_anchor(resp: &webhost::LocalResponse, expected: &str) {
    assert_eq!(
        resp.status,
        303,
        "expected 303 redirect, got {} with body: {}",
        resp.status,
        resp.text()
    );
    assert_eq!(
        resp.header("location"),
        Some(expected),
        "unexpected redirect location"
    );
}

#[test]
fn bundled_mimas_pages_pass_checks_cleanly() {
    // web-kit uses form-kit and schema-kit: check it as the host builds it.
    let kit = literate_eval::splice_includes(WEB_KIT_MIMAS, webhost::kit_source).expect("splice form-kit into web-kit");
    let kit_report = literate_eval::run_source(&kit);
    assert!(
        kit_report.compile_error.is_none(),
        "web-kit compile error: {:?}",
        kit_report.compile_error
    );
    assert!(
        kit_report.compile_warnings.is_empty(),
        "web-kit warnings: {:?}",
        kit_report.compile_warnings
    );
    assert_eq!(kit_report.results.len(), 7, "web-kit checks");
    for r in &kit_report.results {
        assert!(r.ok, "web-kit check failed on line {}: {:?}", r.check.line, r.message);
    }

    let spliced = literate_eval::splice_includes(VANNEVAR_SITE_MIMAS, webhost::kit_source)
    .expect("splice web-kit");
    let report = literate_eval::run_source(&spliced);
    assert!(
        report.compile_error.is_none(),
        "compile error: {:?}",
        report.compile_error
    );
    assert!(
        report.compile_warnings.is_empty(),
        "compile warnings: {:?}",
        report.compile_warnings
    );
    assert!(
        report.results.len() >= 12,
        "expected >= 12 vannevar-site checks (including Persona + EnumStr law), got {}",
        report.results.len()
    );
    for r in &report.results {
        assert!(r.ok, "check failed on line {}: {:?}", r.check.line, r.message);
    }
}

#[tokio::test]
async fn method_content_type_and_unknown_api_boundaries() {
    let host = waitlist_fixture(None).await;

    let r = host.send(LocalRequest::get("/api/waitlist")).await;
    assert_eq!(r.status, 405);
    assert_eq!(r.header("allow"), Some("POST"));

    let r = host
        .send(
            LocalRequest {
                method: "POST".into(),
                uri: "/api/waitlist".into(),
                headers: vec![("content-type".into(), "text/plain".into())],
                body: b"x".to_vec(),
                remote_ip: None,
            },
        )
        .await;
    assert_eq!(r.status, 415);

    let r = host.send(LocalRequest::get("/api/no")).await;
    assert_eq!(r.status, 404);

    let r = host.send(LocalRequest::get("/up")).await;
    assert_eq!(r.status, 200);

    let r = host.send(LocalRequest::get("/api/health")).await;
    assert_eq!(r.status, 200);
    assert!(r.text().contains("\"runtime\":\"nina-laravel\""));
}

#[tokio::test]
async fn validation_honeypot_rate_limit_and_missing_salt() {
    let host = waitlist_fixture(None).await;

    // Invalid emails
    for bad in [
        "",
        "no",
        "a@b.test\r\nBcc:bad@b.test",
        "<x>@example.test",
        &format!("{}@b.test", "a".repeat(255)),
    ] {
        let r = host
            .send(LocalRequest::post_form("/api/waitlist", &[("email", bad)]))
            .await;
        assert_waitlist_anchor(&r, "/#waitlist-invalid");
    }

    // Unknown or wrongly-cased persona (`Persona` uses `snake_case`) and oversized wants
    for bad_persona in ["unknown", "Writer", "WRITER"] {
        let r = host
            .send(LocalRequest::post_form(
                "/api/waitlist",
                &[("email", "a@b.test"), ("persona", bad_persona)],
            ))
            .await;
        assert_waitlist_anchor(&r, "/#waitlist-invalid");
    }

    let long_wants = "x".repeat(1001);
    let r = host
        .send(LocalRequest::post_form(
            "/api/waitlist",
            &[("email", "a@b.test"), ("wants", &long_wants)],
        ))
        .await;
    assert_waitlist_anchor(&r, "/#waitlist-invalid");

    // Honeypot claims joined with zero DB rows and zero emails
    let r = host
        .send(LocalRequest::post_form(
            "/api/waitlist",
            &[("email", "bot@example.test"), ("website", "https://spam.invalid")],
        ))
        .await;
    assert_waitlist_anchor(&r, "/#waitlist-joined");
    assert_eq!(
        host.sql_scalar_i64("SELECT count(*) FROM waitlist")
            .await
            .unwrap(),
        Some(0)
    );
    assert!(host.captured_mails().is_empty());

    // Missing salt fails closed before writing or sending
    host.set_rate_limit_salt(None);
    let r = host
        .send(LocalRequest::post_form(
            "/api/waitlist",
            &[("email", "person@example.test")],
        ))
        .await;
    assert_waitlist_anchor(&r, "/#waitlist-error");
    assert_eq!(
        host.sql_scalar_i64("SELECT count(*) FROM waitlist")
            .await
            .unwrap(),
        Some(0)
    );
    assert!(host.captured_mails().is_empty());

    // Restore salt and test 5/day rate limit per IP
    host.set_rate_limit_salt(Some("local-test-only".to_owned()));
    for i in 0..5 {
        let email = format!("u{i}@example.test");
        let r = host
            .send(
                LocalRequest::post_form("/api/waitlist", &[("email", &email)])
                    .with_remote_ip("192.0.2.10"),
            )
            .await;
        assert_waitlist_anchor(&r, "/#waitlist-joined");
    }
    let r = host
        .send(
            LocalRequest::post_form("/api/waitlist", &[("email", "u5@example.test")])
                .with_remote_ip("192.0.2.10"),
        )
        .await;
    assert_waitlist_anchor(&r, "/#waitlist-busy");

    // A different IP is not blocked
    let r = host
        .send(
            LocalRequest::post_form("/api/waitlist", &[("email", "other@example.test")])
                .with_remote_ip("192.0.2.11"),
        )
        .await;
    assert_waitlist_anchor(&r, "/#waitlist-joined");

    // Storage failure rolls back transaction and redirects to #waitlist-error with 0 emails
    let broken = waitlist_fixture(None).await;
    broken
        .sql_exec("DROP TABLE waitlist_notifications")
        .await
        .unwrap();
    let r = broken
        .send(LocalRequest::post_form(
            "/api/waitlist",
            &[("email", "rollback@example.test")],
        ))
        .await;
    assert_waitlist_anchor(&r, "/#waitlist-error");
    assert_eq!(
        broken
            .sql_scalar_i64("SELECT count(*) FROM waitlist")
            .await
            .unwrap(),
        Some(0)
    );
    assert!(broken.captured_mails().is_empty());

    // Multipart form-data with a file uploaded into `email` is rejected as invalid
    let boundary = "----NinaBoundary7MA4YWxkTrZu0gW";
    let multipart_body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"email\"; filename=\"email.txt\"\r\nContent-Type: text/plain\r\n\r\nnot an address\r\n--{boundary}--\r\n"
    );
    let r = host
        .send(LocalRequest {
            method: "POST".into(),
            uri: "/api/waitlist".into(),
            headers: vec![(
                "content-type".into(),
                format!("multipart/form-data; boundary={boundary}"),
            )],
            body: multipart_body.into_bytes(),
            remote_ip: Some("192.0.2.99".into()),
        })
        .await;
    assert_waitlist_anchor(&r, "/#waitlist-invalid");
}

#[tokio::test]
async fn atomic_save_before_mail_and_at_most_one_send() {
    let host = waitlist_fixture(None).await;

    let r1 = host
        .send(
            LocalRequest::post_form(
                "/api/waitlist",
                &[
                    ("email", "  PERSON@example.test "),
                    ("persona", "writer"),
                    ("wants", "  <b>My book</b>\nA second line  "),
                    ("source", "https://untrusted.example/"),
                ],
            )
            .with_remote_ip("192.0.2.42")
            .with_header("user-agent", "private-test-agent"),
        )
        .await;
    assert_waitlist_anchor(&r1, "/#waitlist-joined");

    let created_1 = host
        .sql_scalar_i64("SELECT created_at FROM waitlist WHERE email = 'person@example.test'")
        .await
        .unwrap()
        .unwrap();

    // Repeat submission updates wants, keeps created_at, and sends no second email.
    let r2 = host
        .send(LocalRequest::post_form(
            "/api/waitlist",
            &[("email", "person@example.test"), ("wants", "A revised book")],
        ))
        .await;
    assert_waitlist_anchor(&r2, "/#waitlist-joined");

    assert_eq!(
        host.sql_scalar_i64("SELECT created_at FROM waitlist WHERE email = 'person@example.test'")
            .await
            .unwrap(),
        Some(created_1)
    );
    assert_eq!(
        host.sql_scalar_str("SELECT wants FROM waitlist WHERE email = 'person@example.test'")
            .await
            .unwrap()
            .as_deref(),
        Some("A revised book")
    );
    assert_eq!(
        host.sql_scalar_str("SELECT source FROM waitlist WHERE email = 'person@example.test'")
            .await
            .unwrap()
            .as_deref(),
        Some("/")
    );
    assert_eq!(
        host.sql_scalar_str("SELECT state FROM waitlist_notifications WHERE email = 'person@example.test'")
            .await
            .unwrap()
            .as_deref(),
        Some("sent")
    );

    let mails = host.captured_mails();
    assert_eq!(mails.len(), 1);
    let m: &CapturedEmail = &mails[0];
    assert_eq!(m.to, vec!["owner@example.test"]);
    assert_eq!(m.from, "forms@example.test");
    assert_eq!(m.reply_to, vec!["person@example.test"]);
    assert_eq!(m.subject, "Vannevar Write waitlist");
    assert!(m.text.contains("<b>My book</b>\nA second line"));
    for private in [
        "192.0.2.42",
        "private-test-agent",
        "local-test-only",
        "https://untrusted.example/",
    ] {
        assert!(!m.text.contains(private), "mail leaked {private}");
    }
}

#[tokio::test]
async fn mail_failure_missing_config_and_post_send_db_error() {
    // 1. Provider rejection preserves answers, marks failed, never auto-retries.
    let host = waitlist_fixture(Some(fail_hook())).await;
    let r = host
        .send(LocalRequest::post_form(
            "/api/waitlist",
            &[("email", "person@example.test")],
        ))
        .await;
    assert_waitlist_anchor(&r, "/#waitlist-saved");
    assert_eq!(
        host.sql_scalar_str("SELECT state FROM waitlist_notifications")
            .await
            .unwrap()
            .as_deref(),
        Some("failed")
    );
    let r2 = host
        .send(LocalRequest::post_form(
            "/api/waitlist",
            &[("email", "person@example.test")],
        ))
        .await;
    assert_waitlist_anchor(&r2, "/#waitlist-saved");
    assert_eq!(host.captured_mails().len(), 1);

    // 2. Missing mail config queues; later submission after config claims and sends.
    let host2 = waitlist_fixture(None).await;
    host2.set_mail_config(MailConfig {
        mailer: None,
        form_to: None,
        form_from: Some("forms@example.test".to_owned()),
    });
    let r = host2
        .send(LocalRequest::post_form(
            "/api/waitlist",
            &[("email", "later@example.test")],
        ))
        .await;
    assert_waitlist_anchor(&r, "/#waitlist-saved");
    assert_eq!(
        host2
            .sql_scalar_str("SELECT state FROM waitlist_notifications")
            .await
            .unwrap()
            .as_deref(),
        Some("queued")
    );
    assert!(host2.captured_mails().is_empty());

    host2.set_mail_config(MailConfig {
        mailer: None,
        form_to: Some("owner@example.test".to_owned()),
        form_from: Some("forms@example.test".to_owned()),
    });
    let r = host2
        .send(LocalRequest::post_form(
            "/api/waitlist",
            &[("email", "later@example.test")],
        ))
        .await;
    assert_waitlist_anchor(&r, "/#waitlist-joined");
    assert_eq!(host2.captured_mails().len(), 1);

    // 3. State write failure after acceptance stays sending/saved and cannot resend.
    let host3 = waitlist_fixture(None).await;
    host3
        .sql_exec(
            "CREATE TRIGGER fail_sent BEFORE UPDATE ON waitlist_notifications
             WHEN NEW.state = 'sent'
             BEGIN SELECT RAISE(FAIL, 'mock'); END;",
        )
        .await
        .unwrap();
    let r = host3
        .send(LocalRequest::post_form(
            "/api/waitlist",
            &[("email", "once@example.test")],
        ))
        .await;
    assert_waitlist_anchor(&r, "/#waitlist-saved");
    assert_eq!(
        host3
            .sql_scalar_str("SELECT state FROM waitlist_notifications")
            .await
            .unwrap()
            .as_deref(),
        Some("sending")
    );
    let r = host3
        .send(LocalRequest::post_form(
            "/api/waitlist",
            &[("email", "once@example.test")],
        ))
        .await;
    assert_waitlist_anchor(&r, "/#waitlist-saved");
    assert_eq!(host3.captured_mails().len(), 1);
}

#[tokio::test]
async fn overlapping_double_submit_claims_notification_once() {
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let calls = Arc::new(AtomicUsize::new(0));

    let s2 = Arc::clone(&started);
    let r2 = Arc::clone(&release);
    let c2 = Arc::clone(&calls);

    let hook: MailHook = Arc::new(move |_email| {
        let s = Arc::clone(&s2);
        let r = Arc::clone(&r2);
        let c = Arc::clone(&c2);
        Box::pin(async move {
            c.fetch_add(1, Ordering::SeqCst);
            s.notify_one();
            r.notified().await;
            Ok(())
        })
    });

    let host = waitlist_fixture(Some(hook)).await;
    let host_clone = host.clone();
    let first = tokio::spawn(async move {
        host_clone
            .send(LocalRequest::post_form(
                "/api/waitlist",
                &[("email", "race@example.test")],
            ))
            .await
    });

    started.notified().await;
    let second_resp = host
        .send(LocalRequest::post_form(
            "/api/waitlist",
            &[("email", "race@example.test")],
        ))
        .await;
    assert_waitlist_anchor(&second_resp, "/#waitlist-saved");

    release.notify_one();
    let first_resp = first.await.unwrap();
    assert_waitlist_anchor(&first_resp, "/#waitlist-joined");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn serves_static_marketing_site_and_blocks_traversal() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<h1>Vannevar</h1>").unwrap();
    std::fs::create_dir_all(dir.path().join("forms")).unwrap();
    std::fs::write(dir.path().join("forms/index.html"), "<h1>Forms</h1>").unwrap();
    std::fs::write(dir.path().join("app.css"), "body { color: black; }").unwrap();

    let host = WebHost::build(WebHostConfig {
        assets_dir: Some(dir.path().to_path_buf()),
        ..WebHostConfig::default()
    })
    .await
    .unwrap();

    let home = host.send(LocalRequest::get("/")).await;
    assert_eq!(home.status, 200);
    assert_eq!(home.header("content-type"), Some("text/html; charset=utf-8"));
    assert_eq!(home.text(), "<h1>Vannevar</h1>");

    let forms = host.send(LocalRequest::get("/forms")).await;
    assert_eq!(forms.status, 200);
    assert_eq!(forms.text(), "<h1>Forms</h1>");

    let css = host.send(LocalRequest::get("/app.css")).await;
    assert_eq!(css.status, 200);
    assert_eq!(css.header("content-type"), Some("text/css; charset=utf-8"));

    let esc = host.send(LocalRequest::get("/../Cargo.toml")).await;
    assert_eq!(esc.status, 404);
}

#[tokio::test]
async fn live_reload_durable_queue_kv_and_bridge_writeback() {
    // Start a tiny local mock `thin` bridge that captures POST /agent/issue.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let bridge_addr = listener.local_addr().unwrap();
    let captured_bridge = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let cap_clone = Arc::clone(&captured_bridge);

    let bridge_task = tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = vec![0u8; 4096];
            if let Ok(n) = sock.read(&mut buf).await {
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                cap_clone.lock().unwrap().push(req);
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n{\"ok\":true}")
                    .await;
            }
        }
    });

    let host = WebHost::build(WebHostConfig {
        bridge: Some(webhost::BridgeConfig {
            url: format!("http://{bridge_addr}"),
            token: "secret-bridge-token".into(),
            waitlist_page: None,
            waitlist_card: None,
        }),
        ..WebHostConfig::default()
    })
    .await
    .unwrap();

    // Initially `/hello` is 404 (no static site, vannevar-site falls through).
    assert_eq!(host.send(LocalRequest::get("/hello")).await.status, 404);

    // Hot-reload with a brand new Nina page emitting HTML + KV + Laravel Queue + Bridge append!
    let custom_page = r#"
use "web-kit";

fn handle(method: str, path: str, _q: str, _ct: str, _f: str, _b: str) -> WebTurn {
    if path == "/hello" && method == "GET" {
        return with_effects(
            ok_html("<h1>Live from Nina</h1>"),
            [
                eff_kv_set("greeting", "hello-nina"),
                eff_enqueue("welcome_followup", "k1", "payload-1"),
                eff_page_append("inbox", "card-1", "alice,joined", "idem-1"),
            ],
        );
    }
    pass()
}
"#;
    let hash = host
        .reload_page(custom_page, BTreeMap::new())
        .await
        .expect("reload valid Nina page");
    assert_eq!(hash.len(), 16);

    let r = host.send(LocalRequest::get("/hello")).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), "<h1>Live from Nina</h1>");

    // Operational SQLite KV + Laravel Queue job log both persisted.
    assert_eq!(
        host.sql_scalar_str("SELECT v FROM nina_kv WHERE k = 'greeting'")
            .await
            .unwrap()
            .as_deref(),
        Some("hello-nina")
    );
    assert_eq!(
        host.sql_scalar_str("SELECT payload FROM nina_job_log WHERE job_kind = 'welcome_followup'")
            .await
            .unwrap()
            .as_deref(),
        Some("payload-1")
    );

    // Mock `thin` bridge received the authenticated `table_append`.
    bridge_task.await.unwrap();
    let reqs = captured_bridge.lock().unwrap();
    assert_eq!(reqs.len(), 1);
    assert!(reqs[0].contains("Bearer secret-bridge-token"));
    assert!(reqs[0].contains("\"op\":\"table_append\""));
    assert!(reqs[0].contains("\"idempotency_key\":\"idem-1\""));

    // A broken reload fails cleanly and keeps the previous working page alive!
    let bad = host
        .reload_page("fn handle( -> broken syntax", BTreeMap::new())
        .await;
    assert!(bad.is_err());
    assert_eq!(host.send(LocalRequest::get("/hello")).await.status, 200);
}

#[tokio::test]
async fn real_tcp_server_serves_nina_routes_and_shuts_down() {
    let host = waitlist_fixture(None).await;
    let server = host
        .serve("127.0.0.1:0".parse().unwrap())
        .await
        .expect("bind server");
    let url = format!("http://{}/api/health", server.addr);

    let client = reqwest::Client::new();
    let resp = client.get(&url).send().await.expect("GET /api/health");
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.contains("\"site\":\"vannevar\""));

    server.stop().await;
}

#[tokio::test]
async fn dogfood_vannevar_schema_and_ejected_site() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.parent().unwrap().parent().unwrap();
    let waitlist_json_path = repo_root.join("vannevar/src/data/waitlist.json");
    let expected_schema: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&waitlist_json_path).expect("read vannevar waitlist.json"),
    )
    .expect("parse waitlist.json");

    let dist_dir = repo_root.join("vannevar/dist");
    let assets_dir = dist_dir.is_dir().then_some(dist_dir);

    let host = WebHost::build(WebHostConfig {
        assets_dir: assets_dir.clone(),
        rate_limit_salt: Some("dogfood-salt".to_owned()),
        mail: MailConfig {
            mailer: None,
            form_to: Some("owner@vannevar.test".to_owned()),
            form_from: Some("forms@vannevar.test".to_owned()),
        },
        mail_hook: Some(ok_hook()),
        ..WebHostConfig::default()
    })
    .await
    .unwrap();

    // Schema served by the Nina page matches the ejected vannevar artifact identically.
    let schema_resp = host.send(LocalRequest::get("/api/waitlist/schema")).await;
    assert_eq!(schema_resp.status, 200);
    let got_schema: serde_json::Value =
        serde_json::from_str(&schema_resp.text()).expect("parse /api/waitlist/schema");
    assert_eq!(got_schema, expected_schema);

    // Server-rendered HTML waitlist page built with native Mimas `html { ... }` markup.
    let ssr = host.send(LocalRequest::get("/waitlist")).await;
    assert_eq!(ssr.status, 200);
    assert_eq!(ssr.header("content-type"), Some("text/html; charset=utf-8"));
    let ssr_html = ssr.text();
    assert!(ssr_html.starts_with("<!DOCTYPE html>"), "{ssr_html}");
    assert!(ssr_html.contains("<form method=\"POST\" action=\"/api/waitlist\">"));
    assert!(ssr_html.contains("<option value=\"researcher\">A researcher</option>"));

    // When `vannevar/dist` is built, prove the real ejected site + `_headers` + waitlist work together.
    if assets_dir.is_some() {
        let home = host.send(LocalRequest::get("/")).await;
        assert_eq!(home.status, 200);
        assert!(home.text().contains("action=\"/api/waitlist\""));
        assert!(home.header("content-security-policy").is_some());
        assert_eq!(home.header("x-frame-options"), Some("DENY"));

        let forms = host.send(LocalRequest::get("/forms")).await;
        assert_eq!(forms.status, 200);
        assert!(forms.text().contains("id=\"forms-h\""));
        assert!(forms.text().contains("action=\"/api/waitlist\""));

        let missing = host.send(LocalRequest::get("/does-not-exist")).await;
        assert_eq!(missing.status, 404);
        assert_eq!(missing.header("content-type"), Some("text/html; charset=utf-8"));

        let headers_leak = host.send(LocalRequest::get("/_headers")).await;
        assert_eq!(headers_leak.status, 404);

        let submit = host
            .send(LocalRequest::post_form(
                "/api/waitlist",
                &[
                    ("email", "reader@vannevar.test"),
                    ("persona", "writer"),
                    ("wants", "A live book"),
                ],
            ))
            .await;
        assert_waitlist_anchor(&submit, "/#waitlist-joined");
        assert_eq!(host.captured_mails().len(), 1);
    }
}
