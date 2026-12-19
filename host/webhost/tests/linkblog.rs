//! The public linkblog page (`pages/linkblog.lina`): RSS and Atom with
//! their content types, well-formed and escaped XML, and reader comments
//! that go to the guestbook's bridge path. Pure: no socket, no network.

use std::collections::BTreeMap;
use webhost::{
    encode_form_lines, PageEngine, PageRequest, PageTurn, DEFAULT_CALL_BUDGET, LINKBLOG_MIMAS,
};

fn engine() -> PageEngine {
    PageEngine::start(LINKBLOG_MIMAS, BTreeMap::new(), DEFAULT_CALL_BUDGET)
        .expect("the bundled linkblog page compiles")
}

async fn get(e: &PageEngine, path: &str) -> PageTurn {
    e.handle(PageRequest {
        method: "GET".into(),
        path: path.into(),
        ..PageRequest::default()
    })
    .await
    .expect("handle GET")
}

async fn post_form(e: &PageEngine, path: &str, ct: &str, pairs: &[(&str, &str)]) -> PageTurn {
    e.handle(PageRequest {
        method: "POST".into(),
        path: path.into(),
        content_type: ct.into(),
        form_lines: encode_form_lines(pairs.iter().copied()),
        ..PageRequest::default()
    })
    .await
    .expect("handle POST")
}

const FORM: &str = "application/x-www-form-urlencoded";

/// A small XML well-formedness check: every tag closes in order, every
/// attribute value is quoted, and every `&` starts a known entity. It
/// is enough to catch an unescaped title or a broken template.
fn well_formed(xml: &str) -> Result<Vec<String>, String> {
    let body = xml
        .strip_prefix("<?xml version=\"1.0\" encoding=\"utf-8\"?>")
        .ok_or("no XML declaration")?;
    let mut stack: Vec<String> = Vec::new();
    let mut seen = Vec::new();
    let mut rest = body;
    while let Some(i) = rest.find(['<', '&']) {
        let (text, tail) = rest.split_at(i);
        if text.contains('>') {
            return Err(format!("a bare `>` in text: {text:?}"));
        }
        if let Some(after) = tail.strip_prefix('&') {
            let end = after.find(';').ok_or("an `&` with no `;`")?;
            let name = &after[..end];
            let known = ["amp", "lt", "gt", "quot", "apos"].contains(&name)
                || (name.starts_with('#') && name[1..].chars().all(|c| c.is_ascii_digit()));
            if !known {
                return Err(format!("unknown entity &{name};"));
            }
            rest = &after[end + 1..];
            continue;
        }
        let end = tail.find('>').ok_or("a tag with no `>`")?;
        let tag = &tail[1..end];
        rest = &tail[end + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            let open = stack.pop().ok_or(format!("`</{name}>` closes nothing"))?;
            if open != name {
                return Err(format!("`</{name}>` closes `<{open}>`"));
            }
            continue;
        }
        let self_closing = tag.ends_with('/');
        let tag = tag.trim_end_matches('/');
        let name = tag
            .split_whitespace()
            .next()
            .ok_or("an empty tag")?
            .to_string();
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == ':' || c == '-')
        {
            return Err(format!("a bad tag name `{name}`"));
        }
        let attrs = tag[name.len()..].trim();
        if attrs.matches('"').count() % 2 != 0 || attrs.contains('<') {
            return Err(format!("bad attributes in `<{tag}>`"));
        }
        seen.push(name.clone());
        if !self_closing {
            stack.push(name);
        }
    }
    if rest.contains('>') {
        return Err("a bare `>` after the last tag".into());
    }
    if !stack.is_empty() {
        return Err(format!("unclosed tags: {stack:?}"));
    }
    Ok(seen)
}

#[test]
fn the_checker_refuses_broken_xml() {
    let decl = "<?xml version=\"1.0\" encoding=\"utf-8\"?>";
    assert!(well_formed(&format!("{decl}<a><b/></a>")).is_ok());
    assert!(well_formed(&format!("{decl}<a><b></a>")).is_err());
    assert!(well_formed(&format!("{decl}<a>R&D</a>")).is_err());
    assert!(well_formed(&format!("{decl}<a>1 > 0</a>")).is_err());
    assert!(well_formed("<a></a>").is_err());
}

/// `/links/feed.xml` is RSS 2.0 and `/links/atom.xml` is Atom, each with
/// its own content type, each well-formed, each with one entry per
/// public post.
// r[verify feed.linkblog.route]
// r[verify feed.linkblog.xml]
#[tokio::test]
async fn rss_and_atom_have_their_types_and_are_well_formed() {
    let e = engine();
    for path in ["/links/feed.xml", "/links/rss.xml"] {
        let t = get(&e, path).await;
        assert_eq!(t.resp.status, 200, "{path}");
        assert_eq!(t.resp.content_type, "application/rss+xml; charset=utf-8");
        let tags = well_formed(&t.resp.body)
            .unwrap_or_else(|err| panic!("{path}: {err}\n{}", t.resp.body));
        assert_eq!(tags.first().map(String::as_str), Some("rss"));
        assert!(t.resp.body.contains("<rss version=\"2.0\">"));
        assert!(tags.iter().filter(|n| *n == "item").count() >= 1);
    }
    let t = get(&e, "/links/atom.xml").await;
    assert_eq!(t.resp.status, 200);
    assert_eq!(t.resp.content_type, "application/atom+xml; charset=utf-8");
    let tags =
        well_formed(&t.resp.body).unwrap_or_else(|err| panic!("atom: {err}\n{}", t.resp.body));
    assert_eq!(tags.first().map(String::as_str), Some("feed"));
    assert!(t
        .resp
        .body
        .contains("xmlns=\"http://www.w3.org/2005/Atom\""));
    // An Atom id is an IRI, not a bare post id.
    assert!(
        t.resp.body.contains("<id>https://example.org/links#"),
        "{}",
        t.resp.body
    );
    let html = get(&e, "/links").await;
    assert_eq!(html.resp.content_type, "text/html; charset=utf-8");
    assert!(html
        .resp
        .body
        .contains("type=\"application/atom+xml\" href=\"/links/atom.xml\""));
    // A feed path takes only GET; another path falls through.
    let wrong = post_form(&e, "/links/feed.xml", FORM, &[]).await;
    assert_eq!(wrong.resp.status, 405);
    assert_eq!(get(&e, "/elsewhere").await.resp.status, 0);
}

/// The post's own HTML goes into the feeds as escaped text, and the
/// markup a post note carries never reaches the XML as tags.
// r[verify feed.linkblog.xml]
#[tokio::test]
async fn feeds_escape_post_markup() {
    let e = engine();
    let rss = get(&e, "/links/feed.xml").await.resp.body;
    assert!(rss.contains("&lt;blockquote&gt;"), "{rss}");
    assert!(!rss.contains("<blockquote>"), "{rss}");
    let atom = get(&e, "/links/atom.xml").await.resp.body;
    assert!(atom.contains("<content type=\"html\">&lt;"), "{atom}");
}

/// A reader comment becomes one `page_append` effect: the guestbook's
/// page and comment card, a CSV row (post, name, text) and an
/// idempotency key. A bot that fills the honeypot gets a quiet redirect
/// and no effect.
// r[verify feed.linkblog.comments]
#[tokio::test]
async fn comments_go_to_the_guestbook_path() {
    let e = engine();
    let t = post_form(
        &e,
        "/links/note-1/comments",
        FORM,
        &[("who", "Bo"), ("text", "Nice, \"really\"")],
    )
    .await;
    assert_eq!(t.resp.status, 303, "{t:?}");
    assert_eq!(t.resp.location, "/links#note-1-thanks");
    assert_eq!(t.effects.len(), 1, "{t:?}");
    let eff = &t.effects[0];
    assert_eq!(eff.kind, "page_append");
    assert_eq!(
        (eff.a.as_str(), eff.b.as_str()),
        ("guestbook", "linkblog-comments")
    );
    assert_eq!(eff.c, "note-1,Bo,\"Nice, \"\"really\"\"\"");
    assert!(eff.d.starts_with("linkblog|note-1|Bo|"));

    let bot = post_form(
        &e,
        "/links/note-1/comments",
        FORM,
        &[("who", "x"), ("text", "y"), ("website", "spam")],
    )
    .await;
    assert_eq!((bot.resp.status, bot.effects.len()), (303, 0));
    let empty = post_form(
        &e,
        "/links/note-1/comments",
        FORM,
        &[("who", "Bo"), ("text", "  ")],
    )
    .await;
    assert_eq!(empty.resp.location, "/links#note-1-invalid");
    assert!(empty.effects.is_empty());
    let long = "x".repeat(2001);
    let too_long = post_form(
        &e,
        "/links/note-1/comments",
        FORM,
        &[("who", "Bo"), ("text", &long)],
    )
    .await;
    assert!(too_long.effects.is_empty());
    let unknown = post_form(
        &e,
        "/links/no-such-post/comments",
        FORM,
        &[("who", "Bo"), ("text", "hi")],
    )
    .await;
    assert_eq!((unknown.resp.status, unknown.effects.len()), (404, 0));
    let plain = post_form(&e, "/links/note-1/comments", "text/plain", &[]).await;
    assert_eq!(plain.resp.status, 415);
    let read = get(&e, "/links/note-1/comments").await;
    assert_eq!(read.resp.status, 405);
}

/// The bundled page and feed-kit compile together with no warning, and
/// every check in them passes, the way the host builds the page.
#[test]
fn bundled_linkblog_page_passes_its_checks() {
    let spliced =
        literate_eval::splice_includes(LINKBLOG_MIMAS, webhost::kit_source).expect("splice kits");
    let report = literate_eval::run_source(&spliced);
    assert!(
        report.compile_error.is_none(),
        "compile error: {:?}",
        report.compile_error
    );
    assert!(
        report.compile_warnings.is_empty(),
        "warnings: {:?}",
        report.compile_warnings
    );
    assert!(
        report.results.len() >= 14,
        "linkblog checks: {}",
        report.results.len()
    );
    for r in &report.results {
        assert!(
            r.ok,
            "check failed on line {}: {:?}",
            r.check.line, r.message
        );
    }
}
