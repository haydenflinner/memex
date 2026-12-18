//! 📥/import thin half — `import {url}` on a headless body. The Rust
//! twin of `host/web/src/app/importurl.ts`: fetch once, keep with
//! provenance, dedupe by content hash on the shared index.
//!
//! Thin sees the real HTTP response, so its receipt is a WARC
//! `response` record (the dev-server proxy tier), not the browser's
//! `resource` one. PDFs walk a lopdf content-stream extractor
//! (`importpdf.rs`); everything else walks the same cards.

use crate::importhtml::{html_to_import, ImportDoc, ImportSection};
use crate::importpdf::pdf_to_import;
use crate::ops;
use literate_eval::pl::{table_split, table_unquote};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const INDEX_PAGE: &str = "@devon/commons";
const INDEX_TABLE: &str = "import_index";
const MAX_CARDS: usize = 60;
const MAX_IMAGES: usize = 8;

struct Fetched {
    status: u16,
    reason: String,
    version: &'static str,
    mime: String,
    headers: Vec<(String, String)>,
    bytes: Vec<u8>,
    final_uri: String,
    date: String,
}

fn iso_now() -> String {
    let s = jiff::Timestamp::now().to_string();
    match s.find('.') {
        Some(i) => format!("{}Z", &s[..i]),
        None => s,
    }
}

fn sha256_hex(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}

/// `import-name-here` from a title or the url itself: lowercase,
/// hyphenated, bounded, page-name safe.
fn slug_of(title: &str, url: &str) -> String {
    let mut base = if title.is_empty() {
        url.trim_start_matches("http://")
            .trim_start_matches("https://")
            .to_string()
    } else {
        title.to_string()
    };
    base = base
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '\'') {
                c
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .chars()
        .take(40)
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    format!(
        "import-{}",
        if base.is_empty() {
            "page".to_string()
        } else {
            base
        }
    )
}

/// A host fetch that keeps what the response said. Thin is the proxy
/// tier: it sees the status line and every header, so its receipt is a
/// real WARC `response` record head.
async fn fetch_kept(url: &str) -> Result<Fetched, String> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(8))
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("nina-thin (import)")
        .build()
        .map_err(|e| format!("import: http client: {e}"))?;
    // A `.mesh` host is fetched through a loopback forward. The receipt
    // keeps the name the user gave.
    let target = crate::mesh::rewrite(url)
        .await
        .map_err(|e| format!("import: {e}"))?;
    let res = client
        .get(&target)
        .send()
        .await
        .map_err(|e| format!("import: could not fetch {url}: {e}"))?;
    let status = res.status();
    if !status.is_success() {
        return Err(format!("import: http {} from {url}", status.as_u16()));
    }
    // `http::Version`'s Debug is the status-line token: HTTP/1.1, HTTP/2.
    let version: &'static str = match format!("{:?}", res.version()).as_str() {
        "HTTP/1.0" => "HTTP/1.0",
        "HTTP/2" => "HTTP/2",
        "HTTP/3" => "HTTP/3",
        _ => "HTTP/1.1",
    };
    let mut headers = Vec::new();
    for (k, v) in res.headers() {
        // The stored bytes are transfer-decoded; a `transfer-encoding`
        // line would describe the wire, not them.
        if k.as_str() == "transfer-encoding" {
            continue;
        }
        headers.push((
            k.as_str().to_string(),
            v.to_str().unwrap_or_default().to_string(),
        ));
    }
    let mime = res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let final_uri =
        if target != url && reqwest::Url::parse(&target).ok().as_ref() == Some(res.url()) {
            url.to_string()
        } else {
            res.url().to_string()
        };
    let bytes = res
        .bytes()
        .await
        .map_err(|e| format!("import: read {url}: {e}"))?
        .to_vec();
    Ok(Fetched {
        status: status.as_u16(),
        reason: status.canonical_reason().unwrap_or("").to_string(),
        version,
        mime,
        headers,
        bytes,
        final_uri,
        date: iso_now(),
    })
}

/// The record head `put_fetch_record` keeps: the WARC header block,
/// then the HTTP status line and headers — everything `export_warc`
/// writes before the payload. `Content-Length` covers the HTTP block
/// head (status line, headers, the blank line) plus the payload.
fn warc_head(url: &str, f: &Fetched, blob_hash: &str) -> String {
    let http_head = format!(
        "{} {} {}\r\n{}\r\n",
        f.version,
        f.status,
        f.reason,
        f.headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}\r\n"))
            .collect::<String>()
    );
    let mut w = format!(
        "WARC/1.0\r\nWARC-Type: response\r\nWARC-Target-URI: {url}\r\n\
         WARC-Date: {}\r\nWARC-Record-ID: <urn:uuid:{}>\r\n\
         WARC-Payload-Digest: blake3:{blob_hash}\r\n",
        f.date,
        uuid::Uuid::new_v4(),
    );
    if f.final_uri != url {
        w.push_str(&format!("WARC-Nina-Final-URI: {}\r\n", f.final_uri));
    }
    w.push_str(&format!(
        "Content-Type: application/http;msgtype=response\r\nContent-Length: {}\r\n\r\n",
        http_head.len() + f.bytes.len()
    ));
    w.push_str(&http_head);
    w
}

/// A refetch renews the old receipt instead of writing a second one:
/// WARC-Date moves to now, `WARC-Nina-Revisits` counts up.
/// `warckit.ts`'s `revisited`, word for word.
fn revisited(head: &str, date: &str) -> String {
    let (warc, rest) = match head.split_once("\r\n\r\n") {
        Some((w, r)) => (w, Some(r)),
        None => (head, None),
    };
    let mut n = 0u32;
    let mut out: Vec<String> = warc
        .split("\r\n")
        .filter(|l| {
            if let Some(d) = l.strip_prefix("WARC-Nina-Revisits:") {
                n = d.trim().parse().unwrap_or(0);
                return false;
            }
            true
        })
        .map(|l| {
            if l.to_lowercase().starts_with("warc-date:") {
                format!("WARC-Date: {date}")
            } else {
                l.to_string()
            }
        })
        .collect();
    out.push(format!("WARC-Nina-Revisits: {}", n + 1));
    match rest {
        Some(r) => format!("{}\r\n\r\n{}", out.join("\r\n"), r),
        None => out.join("\r\n"),
    }
}

/// Every index-shaped card on the shared page this replica holds, as
/// `(id, rows)` most-rows first. A diverged replica can resurrect
/// ghost tables with a valid `import_index` head — the probe keeps
/// only cards that really carry the url column, and the fuller table
/// wins the append (the index grows monotonically, ghosts don't).
/// Never mints a table: a create on a stale mirror forks the page —
/// the index already lives on the commons, and an import on a replica
/// that can't see it runs with `indexed: false`, not a second table.
async fn index_cards(ops: &ops::Ops) -> Vec<(String, usize)> {
    let r = ops::read_page(
        ops,
        &json!({"page": INDEX_PAGE, "kinds": INDEX_TABLE, "limit": 60}),
    )
    .await;
    let Ok(v) = r else { return Vec::new() };
    let mut found = Vec::new();
    for c in v["cards"].as_array().cloned().unwrap_or_default() {
        let head = c["head"].as_str().unwrap_or("").to_string();
        let first = c["text"]
            .as_str()
            .map(|t| t.lines().next().unwrap_or("").to_string())
            .unwrap_or(head);
        if first.trim() != INDEX_TABLE {
            continue;
        }
        let id = c["id"].as_str().unwrap_or("").to_string();
        // The probe passes only on a table that really carries the url
        // column; `total` is the row count the fuller-table pick needs.
        if let Ok(q) = ops::table_query(
            ops,
            &json!({"page": INDEX_PAGE, "card": id, "where": {"url": "__probe__"}, "select": ["sha256"], "last": 1}),
        )
        .await
        {
            let total = q["total"].as_u64().unwrap_or(0) as usize;
            found.push((id, total));
        }
    }
    found.sort_by(|a, b| b.1.cmp(&a.1));
    found
}

/// The shared index can't answer "was this imported" while the
/// body's mirror of the commons is still mid-first-serve — refuse in
/// that window rather than trust an empty-looking page. A mirror
/// counted `behind` after its first serve is the chronic state of a
/// big shared doc, not a reason to refuse.
async fn commons_ready(ops: &ops::Ops) -> Result<(), String> {
    let (_local, roster) = ops::resolve(ops, INDEX_PAGE, false)
        .await
        .map_err(|e| format!("import: the {INDEX_PAGE} index is unreachable: {e}"))?;
    let c = ops.core.lock().await;
    match c.subs.get(&roster) {
        Some(sub) if sub.first_done => Ok(()),
        Some(_) => Err(format!(
            "import: the {INDEX_PAGE} index is still serving — retry in a moment"
        )),
        None => Err(format!(
            "import: the {INDEX_PAGE} index has not been served yet — retry in a moment"
        )),
    }
}

/// Rows of the index whose url matches: the page a url+sha row
/// answers, else how many earlier versions of the url exist (a
/// changed hash mints the next one). Every index card is asked —
/// a row parked on a resurrected ghost still dedupes.
async fn index_lookup(
    ops: &ops::Ops,
    cards: &[(String, usize)],
    url: &str,
    sha: &str,
) -> (String, usize) {
    let mut versions = 0;
    for (card, _) in cards {
        let Ok(q) = ops::table_query(
            ops,
            &json!({"page": INDEX_PAGE, "card": card, "where": {"url": url}, "select": ["sha256", "page"], "last": 50}),
        )
        .await
        else {
            continue;
        };
        for r in q["rows"].as_array().cloned().unwrap_or_default() {
            let f: Vec<String> = table_split(r.as_str().unwrap_or(""), ',')
                .into_iter()
                .map(table_unquote)
                .collect();
            if f.len() < 2 {
                continue;
            }
            if f[0] == sha {
                return (f[1].clone(), versions);
            }
            versions += 1;
        }
    }
    (String::new(), versions)
}

/// One card on `page` — the op's own insert path.
async fn card(ops: &ops::Ops, page: &str, kind: &str, text: &str) -> usize {
    ops::insert(ops, &json!({"page": page, "kind": kind, "text": text}))
        .await
        .is_ok() as usize
}

/// The md card that heads every import page.
fn provenance_card(
    url: &str,
    sha: &str,
    mime: &str,
    at: &str,
    license: &str,
    receipt: &str,
) -> String {
    [
        "## imported",
        &format!("source: {url}"),
        &format!("sha256: {sha}"),
        &format!("mime: {mime}"),
        &format!("at: {at}"),
        &format!(
            "license: {}",
            if license.is_empty() {
                "none stated — this page stays private"
            } else {
                license
            }
        ),
        &format!("receipt: {receipt}"),
        "— kept by import, once, with its provenance",
    ]
    .join("\n")
}

/// A fetched image into a figure card on `page`: bytes + receipt in
/// the blob map, an `imported-figure-N` card. `src` resolves against
/// the page's final URI first — html img tags are usually relative.
/// False when the bytes won't come — the caller falls back to a
/// markdown link.
async fn figure_card(
    ops: &ops::Ops,
    page: &str,
    local: &str,
    src: &str,
    n: usize,
    base: &str,
) -> bool {
    let src = match reqwest::Url::parse(src) {
        Ok(u) => u.to_string(),
        Err(_) => match reqwest::Url::parse(base).and_then(|b| b.join(src)) {
            Ok(u) => u.to_string(),
            Err(_) => return false,
        },
    };
    let Ok(f) = fetch_kept(&src).await else {
        return false;
    };
    let Ok(tok) = ops::with_doc(ops, local, |_bus, d| {
        let tok = d.page.put_blob(&f.bytes).map_err(|e| e.to_string())?;
        let hash = tok.trim_start_matches("blob:");
        let head = match d.page.fetch_record(hash) {
            Some(old) => revisited(&old, &f.date),
            None => warc_head(&src, &f, hash),
        };
        d.page
            .put_fetch_record(hash, &head)
            .map_err(|e| e.to_string())?;
        Ok(tok)
    })
    .await
    else {
        return false;
    };
    let mime = if f.mime.is_empty() {
        "image/*"
    } else {
        &f.mime
    };
    card(
        ops,
        page,
        "image",
        &format!("imported-figure-{n}\nimage {mime} {tok}\n"),
    )
    .await
        > 0
}

/// A section's blocks as cards: headings stay md, prose stays md
/// (pre fenced inside it), images fetch into real figure cards and
/// fall back to a markdown link when the bytes won't come.
async fn section_cards(
    ops: &ops::Ops,
    page: &str,
    local: &str,
    doc: &ImportDoc,
    sec: &ImportSection,
    images: &mut usize,
    cards: usize,
    figs: &mut usize,
    base: &str,
) -> usize {
    let mut made = 0;
    if sec.title != doc.title {
        made += card(ops, page, "md", &format!("## {}", sec.title)).await;
    }
    for b in &sec.blocks {
        if made >= cards {
            break;
        }
        if b.kind == "img" {
            if *images == 0 {
                continue;
            }
            let src = b.src.clone().unwrap_or_default();
            *figs += 1;
            if figure_card(ops, page, local, &src, *figs, base).await {
                made += 1;
            } else {
                made += card(
                    ops,
                    page,
                    "md",
                    &format!(
                        "![{}]({src})",
                        b.alt.clone().unwrap_or_else(|| "image".into())
                    ),
                )
                .await;
            }
            *images -= 1;
            continue;
        }
        made += card(
            ops,
            page,
            if b.kind == "code" { "code" } else { "md" },
            &b.text,
        )
        .await;
    }
    made
}

/// A table field quoted CSV-style when it needs it.
fn qf(v: &str) -> String {
    if v.contains(['"', ',', '\n']) {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v.to_string()
    }
}

/// `import {url}` — fetch once, keep with provenance, dedupe by
/// content hash. The created page lands open.
// r[impl app.import]
pub(crate) async fn import_op(ops: &ops::Ops, a: &Value) -> Result<Value, String> {
    let url = ops::arg_str(a, "url")
        .or_else(|| ops::arg_str(a, "u"))
        .unwrap_or_default();
    let url = url.trim();
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("import needs `url` — an http(s) page or pdf".into());
    }
    let f = fetch_kept(url).await?;
    let mime_l = f.mime.to_lowercase();
    let is_html = mime_l.contains("html")
        || (mime_l.is_empty()
            && url
                .to_lowercase()
                .split(['?', '#'])
                .next()
                .is_some_and(|p| {
                    p.ends_with(".htm") || p.ends_with(".html") || p.ends_with(".xhtml")
                }));
    let is_pdf = mime_l == "application/pdf"
        || url
            .to_lowercase()
            .split(['?', '#'])
            .next()
            .is_some_and(|p| p.ends_with(".pdf"));
    let sha = sha256_hex(&f.bytes);
    let sha8 = &sha[..8];
    let me = {
        let c = ops.core.lock().await;
        c.who.name.trim().trim_start_matches('@').to_string()
    };

    // Dedupe: the shared index answers an earlier import of these
    // same bytes before any page is minted. Refuse while the mirror
    // is mid-first-serve; after that, every index-shaped card is read
    // and the fullest is written.
    // r[impl app.import.dedupe]
    commons_ready(ops).await?;
    let cards_idx = index_cards(ops).await;
    let (hit, versions) = index_lookup(ops, &cards_idx, url, &sha).await;
    if !hit.is_empty() {
        return Ok(json!({"ok": true, "page": hit, "url": url, "sha256": sha, "deduped": true}));
    }

    let doc = if is_pdf {
        pdf_to_import(&f.bytes)?
    } else if is_html {
        html_to_import(&String::from_utf8_lossy(&f.bytes))
    } else {
        return Err(format!(
            "import: no importer for {} (text/html, application/pdf)",
            if mime_l.is_empty() {
                "that content type"
            } else {
                &mime_l
            }
        ));
    };
    let into = ops::arg_str(a, "into")
        .or_else(|| ops::arg_str(a, "name"))
        .unwrap_or_default();
    let name = format!(
        "{}-{}",
        slug_of(if into.is_empty() { &doc.title } else { &into }, url),
        sha8
    );
    // Receipts name the shareable `@owner/name` form, the same shape
    // the index row stores and a dedupe hit answers.
    let shareable = if me.is_empty() {
        name.clone()
    } else {
        format!("@{me}/{name}")
    };
    // The name is unique per content hash — a hit means the index row
    // never landed. Never overwrite: answer the page.
    if let Ok(existing) = ops::roster_for(ops, &name).await {
        if !existing.is_empty() {
            return Ok(
                json!({"ok": true, "page": shareable, "url": url, "sha256": sha, "deduped": true, "indexed": false}),
            );
        }
    }

    let g = ops::goto(ops, &json!({"page": &name, "create": true})).await?;
    // thin's goto answers the local doc id under `id`.
    let local = g["local"]
        .as_str()
        .or_else(|| g["id"].as_str())
        .unwrap_or("")
        .to_string();
    if local.is_empty() {
        return Err("import: page did not open".into());
    }

    // Doc.create seeds one empty code card — take it out before the
    // provenance card, like the browser twin does.
    let _ = ops::with_doc(ops, &local, |bus, d| {
        if let Some(seed) = d
            .page
            .cards()
            .iter()
            .find(|c| c.kind == "code" && c.text.trim().is_empty())
            .map(|c| c.id.clone())
        {
            let _ = d.page.delete_card(&seed);
            let _ = bus.send(json!({"type":"doc","op":"delete","page":d.name,"card":seed}));
        }
        Ok(())
    })
    .await;

    // Bytes + receipt under the blob hash, then provenance first.
    let receipt = ops::with_doc(ops, &local, |_bus, d| {
        let tok = d.page.put_blob(&f.bytes).map_err(|e| e.to_string())?;
        let hash = tok.trim_start_matches("blob:").to_string();
        let head = match d.page.fetch_record(&hash) {
            Some(old) => revisited(&old, &f.date),
            None => warc_head(url, &f, &hash),
        };
        d.page
            .put_fetch_record(&hash, &head)
            .map_err(|e| e.to_string())?;
        Ok(tok)
    })
    .await?;
    let mime = if f.mime.is_empty() {
        if is_pdf {
            "application/pdf"
        } else {
            "text/html"
        }
    } else {
        &f.mime
    };
    card(
        ops,
        &name,
        "md",
        &provenance_card(url, &sha, mime, &f.date, &doc.license, &receipt),
    )
    .await;

    let mut images = MAX_IMAGES;
    let mut figs = 0usize;
    let mut made = 0;
    let mut truncated = false;
    for sec in &doc.sections {
        made += section_cards(
            ops,
            &name,
            &local,
            &doc,
            sec,
            &mut images,
            MAX_CARDS,
            &mut figs,
            &f.final_uri,
        )
        .await;
        if made >= MAX_CARDS {
            truncated = true;
            break;
        }
    }
    // The page's own index: a toc data card a Mimas read can page.
    let toc = format!(
        "import_toc\nsection | title\n{}",
        doc.sections
            .iter()
            .enumerate()
            .map(|(i, s)| format!("{i} | {}", s.title.replace('|', "/")))
            .collect::<Vec<_>>()
            .join("\n")
    );
    card(ops, &name, "data", &toc).await;
    if truncated {
        card(
            ops,
            &name,
            "md",
            &format!("… import stopped at {MAX_CARDS} cards; the rest is in the source: {url}"),
        )
        .await;
    }

    // License stated → the dedupe promise only holds if the page can
    // actually be read back, so a stated license earns public-read.
    // None stated → own-roster private, as the contract asks.
    let mut access = "private";
    if !doc.license.is_empty() {
        if ops::access_op(ops, &json!({"page": &name, "anyone": "view"}))
            .await
            .is_ok()
        {
            access = "public-read";
        }
    }

    // The shared index row, best effort: the page exists whether or
    // not the row lands.
    let me = if me.is_empty() { "?".to_string() } else { me };
    let mut indexed = false;
    if let Some((idx, _)) = cards_idx.first() {
        let who = format!("@{me}");
        let holder = format!("{who}/{name}");
        let now = iso_now();
        let lic = if doc.license.is_empty() {
            "none"
        } else {
            doc.license.as_str()
        };
        let row = [
            url,
            sha.as_str(),
            holder.as_str(),
            who.as_str(),
            now.as_str(),
            lic,
        ]
        .iter()
        .map(|v| qf(v))
        .collect::<Vec<_>>()
        .join(",");
        indexed = ops::table_append(
            ops,
            &json!({"page": INDEX_PAGE, "card": idx, "rows": [row]}),
        )
        .await
        .is_ok();
    }
    // Land on the import itself, whatever the index pass touched.
    let _ = ops::goto(ops, &json!({"page": &name})).await;

    let mut r = json!({
        "ok": true, "page": shareable, "url": url, "sha256": sha,
        "mime": mime, "title": doc.title, "sections": doc.sections.len(),
        "cards": made + 2, "access": access, "indexed": indexed,
        "version": versions + 1,
    });
    if !doc.license.is_empty() {
        r["license"] = json!(doc.license);
    }
    if truncated {
        r["truncated"] = json!(true);
    }
    Ok(r)
}
