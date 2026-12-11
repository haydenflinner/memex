//! The pure half of the standard.site verification routes
//! (`main.rs` `serve_http` serves them, `lib.rs` `atproto_*` reads the
//! stored records). A person links an atproto account with a channel
//! object whose id is `atproto` and whose value is `{"did":"…"}`. The
//! web client writes a `site.standard.publication` record and one
//! `site.standard.document` record per published page into that
//! account's repo. A standard.site reader then asks this host whether
//! the records are the site's own. These helpers build the answers.
//!
//! Record keys are derived from ids both sides already hold, so the
//! keeper stores nothing new: `rkey(person)` names the publication and
//! `rkey(page)` names a document.
//!
//! Every handle and name here came from a client. The builders escape
//! each one for the place it lands in: HTML text, an HTML attribute, or
//! a URL path segment.

use literate_names as names;
use sha2::{Digest, Sha256};

/// The atproto base32-sortable alphabet a TID uses.
const ALPH: &[u8; 32] = b"234567abcdefghijklmnopqrstuvwxyz";
/// 2026-01-01T00:00:00Z in microseconds. A derived key's timestamp
/// half lands in the 203 days after it, so no reader sees a key from
/// the future.
const RKEY_BASE_US: u64 = 1_767_225_600_000_000;
/// Links one index page lists at most. A person may hold many more
/// names; the index is a convenience, not the catalog.
pub const MAX_INDEX_LINKS: usize = 2_000;

/// The record key for `id` (a person id or a page roster id): a string
/// with a TID's syntax, the same on every device and on this host.
pub fn rkey(id: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"lit/atproto/rkey/1\0");
    h.update(id.as_bytes());
    let d = h.finalize();
    let mut first = [0u8; 8];
    first.copy_from_slice(&d[..8]);
    let x = u64::from_be_bytes(first);
    let ts = RKEY_BASE_US + ((x >> 10) % (1u64 << 44));
    let v = (ts << 10) | (x & 1023);
    (0..13)
        .map(|i| ALPH[((v >> (60 - 5 * i)) & 31) as usize] as char)
        .collect()
}

/// Is `did` an account DID this host will put in an answer? Only
/// `did:plc:` with its 24 base32 characters, or a hostname-level
/// `did:web:` with a dot and no escapes.
pub fn did_ok(did: &str) -> bool {
    if let Some(id) = did.strip_prefix("did:plc:") {
        return id.len() == 24 && id.bytes().all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b));
    }
    if let Some(host) = did.strip_prefix("did:web:") {
        return host.len() <= 253
            && host.contains('.')
            && host
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-');
    }
    false
}

/// The DID a tie object's value names, when it is one `did_ok` takes.
pub fn tie_did(value: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(value).ok()?;
    let did = v.get("did")?.as_str()?;
    did_ok(did).then(|| did.to_string())
}

pub fn publication_uri(did: &str, person: &str) -> String {
    format!("at://{did}/site.standard.publication/{}", rkey(person))
}

pub fn document_uri(did: &str, page: &str) -> String {
    format!("at://{did}/site.standard.document/{}", rkey(page))
}

/// Percent-decode a URL path piece. `None` for a broken escape or bytes
/// that are not UTF-8.
pub fn pct_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = b.get(i + 1..i + 3)?;
            let hi = (hex[0] as char).to_digit(16)?;
            let lo = (hex[1] as char).to_digit(16)?;
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Percent-encode one path segment as the browser's
/// `encodeURIComponent` does, so a link made here equals the one the
/// web client writes into a record.
pub fn pct_encode(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for &b in seg.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Escape text for HTML content or a quoted attribute.
pub fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// The handle a `/p/<handle>` segment names, canonical.
pub fn path_handle(seg: &str) -> Option<String> {
    names::canon_handle(&pct_decode(seg)?)
}

/// The published name a document path names. The path is the local
/// form (`ta/hw1`); the stored name is the wire form (`ta~hw1`,
/// `host/web/src/nav.ts` `wireName`). `None` when the result is not a
/// page name.
pub fn path_name(path: &str) -> Option<String> {
    let local = pct_decode(path)?;
    if local.is_empty() {
        return None;
    }
    let wire = local.replace('/', "~");
    // `canon_name` cuts a long name. A cut name is a different name, so
    // a path too long to be one answers nothing.
    let canon = names::canon_name(&wire)?;
    (canon == wire.to_lowercase()).then_some(canon)
}

/// A stored (wire form) name as a URL path below `/p/<handle>/`.
pub fn name_path(name: &str) -> String {
    name.split('~').map(pct_encode).collect::<Vec<_>>().join("/")
}

const STYLE: &str = "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">";

/// The index at `/p/<handle>`: the person's published names as links.
/// `pub_uri` is the publication's AT-URI when the person linked an
/// atproto account. `names` are stored names, wire form.
pub fn index_html(handle: &str, pub_uri: Option<&str>, names: &[String]) -> String {
    let h = html_escape(handle);
    let seg = html_escape(&pct_encode(handle));
    let mut out = String::new();
    out.push_str("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str(STYLE);
    out.push_str(&format!("\n<title>@{h}</title>\n"));
    if let Some(uri) = pub_uri {
        out.push_str(&format!(
            "<link rel=\"site.standard.publication\" href=\"{}\">\n",
            html_escape(uri)
        ));
    }
    out.push_str(&format!("</head>\n<body>\n<h1>@{h}</h1>\n<ul>\n"));
    for n in names.iter().take(MAX_INDEX_LINKS) {
        out.push_str(&format!(
            "<li><a href=\"/p/{seg}/{}\">{}</a></li>\n",
            html_escape(&name_path(n)),
            html_escape(&n.replace('~', "/"))
        ));
    }
    out.push_str("</ul>\n");
    if names.len() > MAX_INDEX_LINKS {
        out.push_str(&format!(
            "<p>The first {MAX_INDEX_LINKS} of {} pages.</p>\n",
            names.len()
        ));
    }
    out.push_str("</body>\n</html>\n");
    out
}

/// The stub at `/p/<handle>/<path>`: a verification link and a redirect
/// to `/~<handle>/<path>` in the app. It carries the handle and the name,
/// never page content. `doc_uri` is the document's AT-URI when the person
/// linked an atproto account. `name` is the stored name, wire form.
pub fn doc_html(handle: &str, name: &str, doc_uri: Option<&str>) -> String {
    let h = html_escape(handle);
    let title = html_escape(&name.replace('~', "/"));
    let np = name_path(name);
    // Keep dotted slugs on the hash route: Caddy and the web/SW path rules
    // reject dotted slug segments as static file extensions.
    let raw_target = if name.contains('.') {
        format!("/#/{}/{np}", pct_encode(handle))
    } else {
        format!("/~{}/{np}", pct_encode(handle))
    };
    let target = html_escape(&raw_target);
    let mut out = String::new();
    out.push_str("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str(STYLE);
    out.push_str(&format!("\n<title>{title} · @{h}</title>\n"));
    if let Some(uri) = doc_uri {
        out.push_str(&format!(
            "<link rel=\"site.standard.document\" href=\"{}\">\n",
            html_escape(uri)
        ));
    }
    out.push_str(&format!(
        "<meta http-equiv=\"refresh\" content=\"0;url={target}\">\n</head>\n<body>\n\
         <p><a href=\"{target}\">{title}</a></p>\n</body>\n</html>\n"
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doc_html_keeps_dotted_slugs_on_hash_route() {
        let html = doc_html("alice", "garden.memex", None);
        assert!(html.contains("url=/#/alice/garden.memex"), "{html}");
        assert!(html.contains("href=\"/#/alice/garden.memex\""), "{html}");

        let plain = doc_html("alice.smith", "garden", None);
        assert!(plain.contains("url=/~alice.smith/garden"), "{plain}");
        assert!(plain.contains("href=\"/~alice.smith/garden\""), "{plain}");

        let nested = doc_html("alice", "v1~notes.txt", None);
        assert!(nested.contains("url=/#/alice/v1/notes.txt"), "{nested}");
    }

    #[test]
    fn atproto_rkey_matches_the_web_client() {
        // Vectors computed with node from the same rule.
        assert_eq!(rkey("abc"), "3mlq6ruo2bnln");
        assert_eq!(
            rkey("9e4306f89e9fc158a4cf02b7bb01d6f1fb88a6c0af65e8b5538e5e2933537a13"),
            "3mliwpomswbvv"
        );
        assert_eq!(rkey(""), "3mev6xbxhw5gr");
    }

    #[test]
    fn atproto_rkey_has_tid_syntax() {
        for id in ["a", "b", "garden", &"ef".repeat(32)] {
            let k = rkey(id);
            assert_eq!(k.len(), 13);
            assert!(k.bytes().all(|b| ALPH.contains(&b)), "{k}");
            // The top bit of a TID is 0: the first character is one of
            // the alphabet's first 16.
            assert!(ALPH[..16].contains(&k.as_bytes()[0]), "{k}");
        }
    }

    #[test]
    fn atproto_did_check_takes_plc_and_hostname_web_only() {
        assert!(did_ok("did:plc:ewvi7nxzyoun6zhxrhs64oiz"));
        assert!(did_ok("did:web:alice.example.com"));
        assert!(!did_ok("did:plc:ewvi7nxzyoun6zhxrhs64oi")); // 23
        assert!(!did_ok("did:plc:EWVI7NXZYOUN6ZHXRHS64OIZ"));
        assert!(!did_ok("did:plc:ewvi7nxzyoun6zhxrhs64oi1")); // 1 is not base32
        assert!(!did_ok("did:web:localhost"));
        assert!(!did_ok("did:web:localhost%3A2583"));
        assert!(!did_ok("did:web:example.com:user"));
        assert!(!did_ok("did:web:Example.com"));
        assert!(!did_ok("did:key:z6Mk"));
        assert!(!did_ok("did:plc:ewvi7nxzyoun6zhxrhs64oiz\"><script>"));
        assert!(!did_ok(""));
    }

    #[test]
    fn atproto_tie_reads_the_did_and_ignores_other_fields() {
        assert_eq!(
            tie_did(r#"{"did":"did:plc:ewvi7nxzyoun6zhxrhs64oiz","handle":"a.example"}"#).as_deref(),
            Some("did:plc:ewvi7nxzyoun6zhxrhs64oiz")
        );
        assert_eq!(tie_did(r#"{"did":"did:key:z6Mk"}"#), None);
        assert_eq!(tie_did(r#"{"did":7}"#), None);
        assert_eq!(tie_did("did:plc:ewvi7nxzyoun6zhxrhs64oiz"), None);
        assert_eq!(tie_did(""), None);
    }

    #[test]
    fn atproto_path_names_round_trip() {
        assert_eq!(path_name("garden").as_deref(), Some("garden"));
        assert_eq!(path_name("ta/hw1").as_deref(), Some("ta~hw1"));
        assert_eq!(path_name("my%20page").as_deref(), Some("my page"));
        assert_eq!(path_name("Garden").as_deref(), Some("garden"));
        assert_eq!(path_name("bj%C3%B6rk's").as_deref(), Some("björk's"));
        assert_eq!(path_name(""), None);
        assert_eq!(path_name("%zz"), None);
        assert_eq!(path_name("%ff"), None);
        assert_eq!(path_name("a%3Cb"), None);
        assert_eq!(path_name(&"a".repeat(names::MAX_NAME + 1)), None);
        for n in ["garden", "ta~hw1", "my page", "björk's"] {
            assert_eq!(path_name(&name_path(n)).as_deref(), Some(n));
        }
        assert_eq!(name_path("ta~my page"), "ta/my%20page");
        assert_eq!(path_handle("%40Alice").as_deref(), Some("alice"));
        assert_eq!(path_handle("a%2Fb"), None);
    }

    #[test]
    fn atproto_bodies_escape_hostile_names() {
        // A handle's charset admits `'`, a legacy handle admits any
        // letter. Feed the builders worse than the stores can hold.
        let evil = "a\"><script>alert(1)</script>";
        let html = doc_html(evil, "x~<b>&\"'", Some("at://did:plc:x/y/\"z"));
        assert!(!html.contains("<script>"), "{html}");
        assert!(!html.contains("<b>"), "{html}");
        assert!(!html.contains("\"z\""), "{html}");
        assert!(html.contains("&lt;b&gt;&amp;&quot;&#39;"), "{html}");
        let idx = index_html(evil, None, &["<i>".to_string()]);
        assert!(!idx.contains("<script>") && !idx.contains("<i>"), "{idx}");
        assert!(!idx.contains("site.standard.publication"));
    }

    // r[verify atproto.verify.document]
    #[test]
    fn atproto_document_stub_links_and_redirects() {
        let uri = document_uri("did:plc:ewvi7nxzyoun6zhxrhs64oiz", "abc");
        assert_eq!(
            uri,
            "at://did:plc:ewvi7nxzyoun6zhxrhs64oiz/site.standard.document/3mlq6ruo2bnln"
        );
        let html = doc_html("alice", "ta~my page", Some(&uri));
        assert!(html.contains(&format!("<link rel=\"site.standard.document\" href=\"{uri}\">")));
        assert!(html.contains("<meta http-equiv=\"refresh\" content=\"0;url=/~alice/ta/my%20page\">"));
        assert!(html.contains("<a href=\"/~alice/ta/my%20page\">ta/my page</a>"));
        assert!(!html.contains("<script"));
        let bare = doc_html("alice", "garden", None);
        assert!(!bare.contains("site.standard.document"));
        assert!(bare.contains("url=/~alice/garden"));
    }

    // r[verify atproto.verify.publication]
    #[test]
    fn atproto_publication_uri_and_index() {
        let uri = publication_uri("did:web:alice.example.com", "abc");
        assert_eq!(uri, "at://did:web:alice.example.com/site.standard.publication/3mlq6ruo2bnln");
        let html = index_html("alice", Some(&uri), &["garden".into(), "ta~hw1".into()]);
        assert!(html.contains(&format!("<link rel=\"site.standard.publication\" href=\"{uri}\">")));
        assert!(html.contains("<a href=\"/p/alice/garden\">garden</a>"));
        assert!(html.contains("<a href=\"/p/alice/ta/hw1\">ta/hw1</a>"));
    }
}
