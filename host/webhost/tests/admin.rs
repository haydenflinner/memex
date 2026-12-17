//! The generated admin (`/_admin`), its keycard gate and its form rules,
//! and route middleware that the host does not know.

use literate_seal::keycard::{mint, Grant};
use std::time::{SystemTime, UNIX_EPOCH};
use webhost::{LocalRequest, RoMountConfig, WebHost, WebHostConfig};

const SECRET: &str = "admin-test-secret";

const SHOP_PAGE: &str = r#"
use "web-kit";

form_hook("books", |f: Form| -> Form {
    add_rule(relabel(f, "author_id", "Author"), "title", |v: str, _row: {str: str}| -> str {
        if v.trim().to_lower() == "untitled" { "Give the book a real title." } else { "" }
    })
})

fn web_manifest() -> str {
    """{
        "app_name": "shop",
        "migrations": [
            {
                "version": "0001_authors_books",
                "sql": "CREATE TABLE authors (id INTEGER PRIMARY KEY, name VARCHAR(40) NOT NULL UNIQUE); CREATE TABLE books (slug VARCHAR(24) PRIMARY KEY, title TEXT NOT NULL CHECK (length(trim(title)) > 0), author_id INTEGER NOT NULL REFERENCES authors(id), pages INTEGER CHECK (pages >= 1 AND pages <= 5000), format TEXT NOT NULL DEFAULT 'paper' CHECK (format IN ('paper', 'ebook', 'audio'))); INSERT INTO authors (id, name) VALUES (1, 'Frank Herbert'), (2, 'Jane Austen');"
            }
        ],
        "routes": [
            { "method": "GET", "pattern": "/", "name": "home" }
        ]
    }"""
}

fn handle_req(req_json: str) -> WebTurn {
    ok_text("shop")
}
"#;

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64
}

fn key(scope: &str, powers: &str) -> String {
    let now = now_ms();
    let g = Grant {
        id: format!("k_{}", powers.replace(',', "_")),
        parent: String::new(),
        label: "test".into(),
        scope: scope.into(),
        powers: powers.into(),
        delegate: false,
        ttl: "24h".into(),
        exp: now + 86_400_000,
        fx: String::new(),
        budget: 0,
        guard: String::new(),
        iat: now,
    };
    mint(SECRET, &g).expect("mint a test keycard")
}

async fn shop(ro_mounts: Vec<RoMountConfig>) -> WebHost {
    WebHost::build(WebHostConfig {
        page_source: SHOP_PAGE.to_owned(),
        admin_keycard_secret: Some(SECRET.to_owned()),
        ro_mounts,
        enable_background_workers: false,
        ..WebHostConfig::default()
    })
    .await
    .expect("build the shop host")
}

fn bearer(req: LocalRequest, tok: &str) -> LocalRequest {
    req.with_header("authorization", &format!("Bearer {tok}"))
}

// r[verify capture.clip]
#[tokio::test]
async fn scoped_clip_over_loopback() {
    let root = tempfile::tempdir().unwrap();
    let host = WebHost::build(WebHostConfig {
        page_source: SHOP_PAGE.to_owned(),
        admin_keycard_secret: Some(SECRET.to_owned()),
        storage_dir: Some(root.path().into()),
        enable_background_workers: false,
        ..Default::default()
    }).await.unwrap();
    let server = host.serve("127.0.0.1:0".parse().unwrap()).await.unwrap();
    let client = reqwest::Client::new();
    let url = format!("http://{}/api/clip", server.addr);
    let post = |power: &str, shelf: &str| client.post(&url)
        .bearer_auth(key("shelf:clips/*", power))
        .json(&serde_json::json!({"shelf": shelf, "page": "= Example", "metadata": {"author":"Ada"},
            "source":"https://example.org", "highlights":[{"quote":"exact","selector":"p"}]}));
    assert_eq!(client.post(&url).send().await.unwrap().status(), 401);
    for (power, shelf, status) in [("read","clips/lab",403), ("append","other",403), ("append","clips/../other",400)] {
        assert_eq!(post(power,shelf).send().await.unwrap().status(), status);
    }
    let resp = post("append","clips/lab").send().await.unwrap();
    assert_eq!(resp.status(), 201);
    let receipt = json(&resp.text().await.unwrap());
    let hash = receipt["hash"].as_str().unwrap();
    let get = |power: &str| client.get(format!("http://{}{}", server.addr, receipt["url"].as_str().unwrap()))
        .bearer_auth(key("shelf:clips/*", power));
    assert_eq!(get("append").send().await.unwrap().status(), 403);
    let body = std::fs::read_to_string(root.path().join(format!("captures/clips/lab/{hash}.memex"))).unwrap();
    assert!(body.contains("exact") && body.contains("Ada") && body.contains("https://example.org"));
    assert_eq!(get("read").send().await.unwrap().text().await.unwrap(), body);
    assert_eq!(post("append","clips/lab").send().await.unwrap().status(), 409);
    server.stop().await;
}

fn json(body: &str) -> serde_json::Value {
    serde_json::from_str(body).unwrap_or_else(|e| panic!("not JSON ({e}): {body}"))
}

// r[verify admin.server]
// r[verify admin.powers]
// r[verify admin.keycard-scope]
#[tokio::test]
async fn admin_needs_a_keycard_with_the_right_power() {
    let host = shop(Vec::new()).await;
    assert_eq!(host.send(LocalRequest::get("/_admin")).await.status, 401);
    assert_eq!(host.send(bearer(LocalRequest::get("/_admin"), "vcap_1.bad.00")).await.status, 401);

    let reader = key("sqlite:shop:books", "read");
    let tables = host.send(bearer(LocalRequest::get("/_admin"), &reader)).await;
    assert_eq!(tables.status, 200, "{}", tables.text());
    let t = json(&tables.text());
    let names: Vec<&str> = t["tables"].as_array().unwrap().iter().map(|x| x["table"].as_str().unwrap()).collect();
    assert_eq!(names, ["books"], "a key for books lists books only");

    let list = host.send(bearer(LocalRequest::get("/_admin/shop/books"), &reader)).await;
    assert_eq!(list.status, 200, "{}", list.text());
    assert_eq!(host.send(bearer(LocalRequest::get("/_admin/shop/authors"), &reader)).await.status, 403);
    let add = host
        .send(bearer(LocalRequest::post_json("/_admin/shop/books", r#"{"slug":"dune","title":"Dune","author_id":1}"#), &reader))
        .await;
    assert_eq!(add.status, 403, "read cannot add: {}", add.text());

    let dropbox = key("sqlite:shop:books", "append");
    let added = host
        .send(bearer(LocalRequest::post_json("/_admin/shop/books", r#"{"slug":"dune","title":"Dune","author_id":1,"pages":412}"#), &dropbox))
        .await;
    assert_eq!(added.status, 201, "append adds: {}", added.text());
    let change = host
        .send(bearer(LocalRequest::put_json("/_admin/shop/books/dune", r#"{"slug":"dune","title":"Dune!","author_id":1}"#), &dropbox))
        .await;
    assert_eq!(change.status, 403, "append cannot change: {}", change.text());
    assert_eq!(host.send(bearer(LocalRequest::delete("/_admin/shop/books/dune"), &dropbox)).await.status, 403);
}

// r[verify forms.hook]
// r[verify forms.schema]
// r[verify forms.one-source]
// r[verify forms.server-enforced]
#[tokio::test]
async fn the_server_checks_rows_with_the_form_rules_and_the_page_hook() {
    let host = shop(Vec::new()).await;
    let editor = key("sqlite:shop:*", "read,append,edit");
    let post = |body: &'static str| bearer(LocalRequest::post_json("/_admin/shop/books", body), &editor);

    let bad = host.send(post(r#"{"slug":"","title":" ","author_id":9,"pages":0,"format":"scroll"}"#)).await;
    assert_eq!(bad.status, 422, "{}", bad.text());
    let e = json(&bad.text())["errors"].clone();
    assert_eq!(e["slug"], "Slug is required.");
    assert_eq!(e["title"], "Title is required.");
    assert_eq!(e["author_id"], "Author must name a row in authors.", "the page hook relabels on the server too");
    assert_eq!(e["pages"], "Pages must be at least 1.");
    assert_eq!(e["format"], "Format must be one of: paper, ebook, audio.");

    let hooked = host.send(post(r#"{"slug":"x","title":"Untitled","author_id":1}"#)).await;
    assert_eq!(hooked.status, 422);
    assert_eq!(json(&hooked.text())["errors"]["title"], "Give the book a real title.");

    let long = host.send(post(r#"{"slug":"a-very-long-slug-past-the-limit","title":"T","author_id":1}"#)).await;
    assert_eq!(json(&long.text())["errors"]["slug"], "Slug must be 24 characters or fewer.");

    assert_eq!(host.send(post(r#"{"slug":"emma","title":"Emma","author_id":2,"pages":320}"#)).await.status, 201);
    let dup = host.send(post(r#"{"slug":"emma","title":"Emma again","author_id":2}"#)).await;
    assert_eq!(dup.status, 422);
    assert_eq!(json(&dup.text())["errors"]["slug"], "Another row already has this slug.");

    // A check call returns the same messages and writes nothing.
    let check = host
        .send(bearer(LocalRequest::post_json("/_admin/shop/books/check", r#"{"slug":"emma","title":"T","author_id":2}"#), &editor))
        .await;
    assert_eq!(json(&check.text())["errors"]["slug"], "Another row already has this slug.");
    assert_eq!(host.sql_scalar_i64("SELECT count(*) FROM books").await.unwrap(), Some(1));

    // The default fills a field the body leaves out.
    assert_eq!(host.sql_scalar_i64("SELECT count(*) FROM books WHERE format = 'paper'").await.unwrap(), Some(1));

    // A change keeps its own value out of the UNIQUE check.
    let same = host
        .send(bearer(LocalRequest::put_json("/_admin/shop/books/emma", r#"{"slug":"emma","title":"Emma","author_id":2,"pages":321}"#), &editor))
        .await;
    assert_eq!(same.status, 200, "{}", same.text());
    assert_eq!(host.sql_scalar_i64("SELECT pages FROM books WHERE slug = 'emma'").await.unwrap(), Some(321));
}

// r[verify admin.list]
// r[verify admin.bulk-confirm]
#[tokio::test]
async fn list_search_sort_pages_and_bulk_delete_with_confirm() {
    let host = shop(Vec::new()).await;
    let editor = key("sqlite:shop:*", "read,append,edit");
    for (slug, title, author, pages) in [
        ("dune", "Dune", 1, 412),
        ("emma", "Emma", 2, 320),
        ("persuasion", "Persuasion", 2, 249),
        ("children", "Children of Dune", 1, 444),
        ("heretics", "Heretics of Dune", 1, 471),
    ] {
        let body = format!(r#"{{"slug":"{slug}","title":"{title}","author_id":{author},"pages":{pages}}}"#);
        let r = host.send(bearer(LocalRequest::post_json("/_admin/shop/books", &body), &editor)).await;
        assert_eq!(r.status, 201, "{}", r.text());
    }
    let get = |q: &str| bearer(LocalRequest::get(&format!("/_admin/shop/books{q}")), &editor);

    let found = json(&host.send(get("?q=dune&sort=pages&desc=1")).await.text());
    // r[verify orm.admin-queries]
    assert_eq!(found["total"], 3);
    assert_eq!(found["rows"][0]["_label_author_id"], "Frank Herbert");
    let lookup = json(&host.send(get("?autocomplete=author_id&q=aust")).await.text());
    assert_eq!(lookup["total"], 1);
    assert_eq!(lookup["rows"][0]["_key"], 2);
    let cursor = json(&host.send(get("?after=dune&per=1")).await.text());
    assert_eq!(cursor["rows"][0]["slug"], "emma");
    assert_eq!(cursor["total"], 5);
    assert_eq!(host.send(get("?after=dune&sort=pages")).await.status, 400);
    let reader = key("sqlite:shop:books", "read");
    let limited = json(&host.send(bearer(LocalRequest::get("/_admin/shop/books"), &reader)).await.text());
    assert!(limited["rows"][0].get("_label_author_id").is_none());
    let denied = LocalRequest::get("/_admin/shop/books?autocomplete=author_id");
    assert_eq!(host.send(bearer(denied, &reader)).await.status, 404);
    let slugs: Vec<&str> = found["rows"].as_array().unwrap().iter().map(|r| r["slug"].as_str().unwrap()).collect();
    assert_eq!(slugs, ["heretics", "children", "dune"]);

    let filtered = json(&host.send(get("?col=author_id&val=2")).await.text());
    assert_eq!(filtered["total"], 2);

    let paged = json(&host.send(get("?sort=slug&per=2&page=1")).await.text());
    assert_eq!(paged["pages"], 3);
    let page1: Vec<&str> = paged["rows"].as_array().unwrap().iter().map(|r| r["slug"].as_str().unwrap()).collect();
    assert_eq!(page1, ["emma", "heretics"]);
    assert_eq!(paged["meta"]["fields"][2]["label"], "Author");
    assert_eq!(paged["meta"]["fields"][2]["references"], "authors");

    let unconfirmed = host
        .send(bearer(LocalRequest::post_json("/_admin/shop/books/delete", r#"{"keys":["dune","children"]}"#), &editor))
        .await;
    assert_eq!(unconfirmed.status, 409, "{}", unconfirmed.text());
    assert_eq!(host.sql_scalar_i64("SELECT count(*) FROM books").await.unwrap(), Some(5));
    let confirmed = host
        .send(bearer(LocalRequest::post_json("/_admin/shop/books/delete", r#"{"keys":["dune","children"],"confirm":true}"#), &editor))
        .await;
    assert_eq!(confirmed.status, 200, "{}", confirmed.text());
    assert_eq!(json(&confirmed.text())["deleted"], 2);
    assert_eq!(host.send(bearer(LocalRequest::delete("/_admin/shop/books/emma"), &editor)).await.status, 200);
    assert_eq!(host.sql_scalar_i64("SELECT count(*) FROM books").await.unwrap(), Some(2));
}

// r[verify admin.mounts]
#[tokio::test]
async fn a_mounted_file_lists_and_refuses_writes() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("crm.sqlite");
    {
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute_batch(
            "CREATE TABLE leads (id INTEGER PRIMARY KEY, name TEXT NOT NULL, stage TEXT CHECK (stage IN ('new', 'won')));
             CREATE TABLE salaries (id INTEGER PRIMARY KEY, amount INTEGER);
             INSERT INTO leads (name, stage) VALUES ('Ada', 'new'), ('Grace', 'won');",
        )
        .unwrap();
    }
    let host = shop(vec![RoMountConfig::new("crm", &db).with_allowed_tables(["leads"])]).await;
    let all = key("sqlite:crm:*", "read,append,edit");
    let listed = json(&host.send(bearer(LocalRequest::get("/_admin"), &all)).await.text());
    let crm: Vec<&str> = listed["tables"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["db"] == "crm")
        .map(|t| t["table"].as_str().unwrap())
        .collect();
    assert_eq!(crm, ["leads"], "only the mount's allowed tables");
    let leads = host.send(bearer(LocalRequest::get("/_admin/crm/leads?q=gra"), &all)).await;
    assert_eq!(leads.status, 200, "{}", leads.text());
    assert_eq!(json(&leads.text())["total"], 1);
    let write = host.send(bearer(LocalRequest::post_json("/_admin/crm/leads", r#"{"name":"Linus","stage":"new"}"#), &all)).await;
    assert_eq!(write.status, 403, "{}", write.text());
    assert_eq!(host.send(bearer(LocalRequest::get("/_admin/crm/salaries"), &all)).await.status, 404);
}

#[tokio::test]
async fn admin_is_off_without_a_secret() {
    let host = WebHost::build(WebHostConfig {
        page_source: SHOP_PAGE.to_owned(),
        enable_background_workers: false,
        ..WebHostConfig::default()
    })
    .await
    .unwrap();
    let tok = key("sqlite:shop:*", "read");
    assert_eq!(host.send(bearer(LocalRequest::get("/_admin"), &tok)).await.status, 404);
}

const ROLE_PAGE: &str = r#"
use "web-kit";

fn web_manifest() -> str {
    """{
        "routes": [
            { "method": "GET", "pattern": "/open", "name": "open" },
            { "method": "POST", "pattern": "/login", "name": "login" },
            { "method": "GET", "pattern": "/staff", "name": "staff", "middleware": ["auth", "role:admin"] }
        ]
    }"""
}

fn handle_req(req_json: str) -> WebTurn {
    let ctx = json_doc(req_json)
    let route = req_route(ctx)
    if route == "login" {
        let body = req_json_body(ctx)
        return with_effects(ok_json("{}"), [eff_auth_login(body.get("user").str_or(""), body.get("role").str_or(""))])
    }
    ok_text(route)
}
"#;

// r[verify webhost.middleware.fail-closed]
// A tag the host does not know used to pass with no check at all.
#[tokio::test]
async fn an_unknown_middleware_tag_fails_closed() {
    let refused = WebHost::build(WebHostConfig {
        page_source: ROLE_PAGE.to_owned(),
        enable_background_workers: false,
        ..WebHostConfig::default()
    })
    .await;
    let err = match refused {
        Ok(host) => {
            let r = host.send(LocalRequest::get("/staff")).await;
            panic!("a page with `role:admin` and no handler mounted; /staff answered {}", r.status);
        }
        Err(e) => e.to_string(),
    };
    assert!(err.contains("role:admin") && err.contains("handle_middleware"), "{err}");

    // With a handler, the page decides.
    let with_handler = format!(
        "{ROLE_PAGE}\nfn handle_middleware(mw_json: str) -> WebTurn {{\n    let mw = json_doc(mw_json)\n    if mw.get(\"tag\").str_or(\"\") == \"role:admin\" && mw.get(\"session\").get(\"role\").str_or(\"\") == \"admin\" {{ return pass() }}\n    forbidden_json(\"staff only\")\n}}\n"
    );
    let host = WebHost::build(WebHostConfig {
        page_source: with_handler,
        enable_background_workers: false,
        ..WebHostConfig::default()
    })
    .await
    .expect("a page with handle_middleware mounts");
    assert_eq!(host.send(LocalRequest::get("/open")).await.status, 200);
    let login = |role: &str| LocalRequest::post_json("/login", &format!(r#"{{"user":"u","role":"{role}"}}"#));
    let member = host.send(login("member")).await;
    let member_cookie = member.cookie_value("nina_session").expect("session cookie");
    let denied = host.send(LocalRequest::get("/staff").with_cookie("nina_session", &member_cookie)).await;
    assert_eq!(denied.status, 403, "{}", denied.text());
    let admin = host.send(login("admin")).await;
    let admin_cookie = admin.cookie_value("nina_session").expect("session cookie");
    let allowed = host.send(LocalRequest::get("/staff").with_cookie("nina_session", &admin_cookie)).await;
    assert_eq!(allowed.status, 200, "{}", allowed.text());
    assert_eq!(allowed.text(), "staff");
}

// r[verify webhost.middleware.fail-closed]
// A handler that asks for host effects cannot pass a request: the gate has
// no effects, so the host refuses.
#[tokio::test]
async fn a_middleware_handler_that_needs_the_host_refuses() {
    let page = r#"
use "web-kit";
fn web_manifest() -> str {
    """{ "routes": [ { "method": "GET", "pattern": "/audited", "name": "audited", "middleware": ["audit"] } ] }"""
}
fn handle_req(req_json: str) -> WebTurn { ok_text(req_route(json_doc(req_json))) }
fn handle_middleware(_mw_json: str) -> WebTurn {
    need_host("wait", [eff_db_query("x", "SELECT 1", "[]")])
}
"#;
    let host = WebHost::build(WebHostConfig {
        page_source: page.to_owned(),
        enable_background_workers: false,
        ..WebHostConfig::default()
    })
    .await
    .expect("a page with handle_middleware mounts");
    let r = host.send(LocalRequest::get("/audited")).await;
    assert_eq!(r.status, 403, "{}", r.text());
}
