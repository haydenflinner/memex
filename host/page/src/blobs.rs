//! Media bytes live beside the text, not in it.
//!
//! Audio, images, tapes and voiceovers are opaque binary. As base64 in
//! card text they were a character CRDT. A 200 KB sample became ~270k
//! ops, slow to write, save and load, and permanent in the history even
//! after deletion (`examples/media_cost.rs`: ~250× slower than bytes).
//! Here each blob is one `Binary` scalar in the page's `blobs` map,
//! keyed by its blake3 hash; a card's payload line carries a
//! `blob:<hash>` token instead. Bytes are last-writer-wins (they never
//! merge) and identical content stores once, so two peers adding the
//! same file agree without a conflict.
//!
//! No migration: pages saved with inline base64 keep it (they still read
//! — `web/src/media.ts` decodes either form) and their history stays
//! heavy. Fine while no real user data exists; revisit if that changes.
//!
//! Freeing: `prune_blobs` deletes blobs nothing in the page names. It
//! runs when a card that named a hash is deleted and before
//! `trim_history`. A delete leaves the state (and `export_state_only`)
//! at once; the bytes leave the history only at the next trim.

use super::{Page, Result};
use loro::{LoroValue, ValueOrContainer};
use std::collections::HashSet;

const BLOBS: &str = "blobs";
/// The text-side reference prefix: `sample audio/wav blob:<hash>`.
pub const BLOB_REF: &str = "blob:";
/// The fetch-receipt sidecar: one WARC record header block per blob
/// hash. Receipts never keep a blob alive, `prune_blobs` drops a
/// `warc` entry the moment its hash leaves `blobs`.
const WARC: &str = "warc";

impl Page {
    /// Store `bytes` (once per distinct content) and return the
    /// `blob:<hash>` token a card's payload line carries.
    pub fn put_blob(&mut self, bytes: &[u8]) -> Result<String> {
        let hash = blake3::hash(bytes).to_hex().to_string();
        let blobs = self.doc.get_map(BLOBS);
        if blobs.get(hash.as_str()).is_none() {
            blobs.insert(hash.as_str(), LoroValue::from(bytes.to_vec()))?;
        }
        Ok(format!("{BLOB_REF}{hash}"))
    }

    /// The bytes behind a `blob:<hash>` token (or a bare hash).
    pub fn blob(&self, token: &str) -> Option<Vec<u8>> {
        let hash = token.strip_prefix(BLOB_REF).unwrap_or(token);
        match self.doc.get_map(BLOBS).get(hash)? {
            ValueOrContainer::Value(LoroValue::Binary(b)) => Some((*b).clone()),
            _ => None,
        }
    }

    pub fn blob_count(&self) -> usize {
        self.doc.get_map(BLOBS).len()
    }

    /// Keep the WARC header block for a fetched blob, the receipt the
    /// fetch threw away: `WARC/1.0` version line, `WARC-Type`,
    /// `WARC-Target-URI`, `WARC-Date`, the HTTP response lines. Stored
    /// under the blob's hash so `export_warc` joins bytes back; a
    /// `blob:`-prefixed token works too.
    pub fn put_fetch_record(&mut self, hash: &str, headers: &str) -> Result<()> {
        let hash = hash.strip_prefix(BLOB_REF).unwrap_or(hash);
        self.doc
            .get_map(WARC)
            .insert(hash, LoroValue::from(headers.to_string()))?;
        Ok(())
    }

    /// The header block stored for a blob hash, if any.
    pub fn fetch_record(&self, hash: &str) -> Option<String> {
        let hash = hash.strip_prefix(BLOB_REF).unwrap_or(hash);
        match self.doc.get_map(WARC).get(hash)? {
            ValueOrContainer::Value(LoroValue::String(s)) => Some((*s).clone()),
            _ => None,
        }
    }

    /// Every `(hash, headers)` pair in the sidecar, sorted by hash so
    /// `export_warc` writes a deterministic stream.
    pub fn fetch_records(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        self.doc.get_map(WARC).for_each(|k, v| {
            if let ValueOrContainer::Value(LoroValue::String(s)) = v {
                out.push((k.to_string(), (*s).clone()));
            }
        });
        out.sort_unstable();
        out
    }

    /// The page's receipts as a gzip'd WARC stream: a `warcinfo` member
    /// first, then one member per receipt whose blob is still live,
    /// headers, `\r\n\r\n`, payload bytes, `\r\n\r\n`. One gzip member
    /// per record, as the WARC convention wants, so Range reads work.
    /// A receipt with no blob emits nothing: no bytes, no record.
    ///
    /// `&mut` like `save`: pending ops flush first so the warcinfo
    /// `WARC-Date` can name the doc's newest change (the page layer has
    /// no wall clock; an untimed doc says 1970 rather than lie).
    pub fn export_warc(&mut self) -> Vec<u8> {
        self.doc.commit();
        let date = self
            .change_metas()
            .ok()
            .and_then(|m| m.last().map(|m| m.timestamp))
            .filter(|t| *t > 0)
            .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok())
            .map(|t| t.to_string())
            .unwrap_or_else(|| "1970-01-01T00:00:00Z".to_string());
        let info = format!(
            "software: nina\r\nformat: WARC File Format 1.0\r\nnina-page: {}\r\n",
            self.name().unwrap_or_default()
        );
        let head = format!(
            "WARC/1.0\r\nWARC-Type: warcinfo\r\nWARC-Date: {date}\r\n\
             WARC-Record-ID: <urn:uuid:{}>\r\n\
             Content-Type: application/warc-fields\r\nContent-Length: {}\r\n",
            uuid::Uuid::new_v4(),
            info.len()
        );
        let mut out = Vec::new();
        push_member(&mut out, head.as_bytes(), info.as_bytes());
        for (hash, headers) in self.fetch_records() {
            if let Some(bytes) = self.blob(&hash) {
                push_member(&mut out, headers.as_bytes(), &bytes);
            }
        }
        out
    }

    /// Delete every blob nothing in the page names; returns how many
    /// went. "Names" is deliberately loose: a blob stays when its
    /// 64-hex hash appears in any string or map key anywhere in the doc
    /// outside `blobs`, a payload's `blob:<hash>`, a pinned
    /// `use "page@<hash>"`, a `data blob:<hash>` line, a caps entry.
    /// A false keep costs bytes; a false drop loses media.
    ///
    /// The delete is an ordinary op: it syncs to peers. A peer that
    /// concurrently adds a card naming the same hash (without re-adding
    /// the bytes, because it already held them) ends with a dangling
    /// token. Same content re-added through `put_blob` heals it.
    pub fn prune_blobs(&mut self) -> Result<usize> {
        let blobs = self.doc.get_map(BLOBS);
        let warc = self.doc.get_map(WARC);
        if blobs.is_empty() && warc.is_empty() {
            return Ok(0);
        }
        let mut named = HashSet::new();
        // Shallow roots, then deep-read each root but the byte maps: a
        // whole-doc `get_deep_value` would clone every blob just to skip it.
        if let LoroValue::Map(roots) = self.doc.get_value() {
            for (k, v) in roots.iter() {
                if k == BLOBS || k == WARC {
                    continue;
                }
                match v {
                    LoroValue::Container(id) => {
                        if let Some(c) = self.doc.get_container(id.clone()) {
                            collect_hashes(
                                &ValueOrContainer::Container(c).get_deep_value(),
                                &mut named,
                            );
                        }
                    }
                    other => collect_hashes(other, &mut named),
                }
            }
        }
        let mut dead = Vec::new();
        blobs.for_each(|k, _| {
            if !named.contains(&k.to_ascii_lowercase()) {
                dead.push(k.to_string());
            }
        });
        for k in &dead {
            blobs.delete(k)?;
        }
        // A receipt never keeps its blob alive, drop every `warc`
        // entry whose hash is neither a live blob nor named anywhere
        // else in the doc. (A pinned `url:<u> blob:<hash> <size>` vfs
        // token names a pointer blob whose bytes live outside the doc,
        // docs/warc.md D7, and its receipt stays with the token.)
        let mut dead_receipts = Vec::new();
        warc.for_each(|k, _| {
            if blobs.get(k).is_none() && !named.contains(&k.to_ascii_lowercase()) {
                dead_receipts.push(k.to_string());
            }
        });
        for k in &dead_receipts {
            warc.delete(k)?;
        }
        Ok(dead.len())
    }
}

#[cfg(feature = "warc-import")]
impl Page {
    /// The inverse of `export_warc` (docs/warc.md Stage 6): every
    /// `response`/`resource` record in a WARC stream (raw, or one gzip
    /// member per record) becomes a page blob (the HTTP body for a
    /// response, the block for a resource) with its record head filed
    /// as the blob's receipt. `warcinfo`, `request`, `revisit` and empty
    /// records are skipped. Returns `(target URI, blob token)` per
    /// imported record, in stream order; the same payload twice keeps
    /// the later head. A page (or a `Sim` fixture) holding these needs
    /// no network to read its sources.
    pub fn import_warc(&mut self, bytes: &[u8]) -> Result<Vec<(String, String)>> {
        use std::io::Read;
        use warc::{RecordType, WarcHeader, WarcReader};
        let mut raw = Vec::new();
        if bytes.starts_with(&[0x1f, 0x8b]) {
            flate2::read::MultiGzDecoder::new(bytes)
                .read_to_end(&mut raw)
                .map_err(|e| crate::PageError::Message(format!("warc gzip: {e}")))?;
        } else {
            raw.extend_from_slice(bytes);
        }
        let mut out = Vec::new();
        for rec in WarcReader::new(std::io::BufReader::new(&raw[..])).iter_records() {
            let rec = rec.map_err(|e| crate::PageError::Message(format!("warc: {e}")))?;
            let kind = rec.warc_type().clone();
            if !matches!(kind, RecordType::Response | RecordType::Resource) {
                continue;
            }
            let uri = rec
                .header(WarcHeader::TargetURI)
                .map(|u| u.to_string())
                .unwrap_or_default();
            let (raw_head, body) = rec.into_raw_parts();
            let body: &[u8] = body.as_ref();
            let (http_head, payload): (Option<&[u8]>, &[u8]) = if kind == RecordType::Response {
                match body.windows(4).position(|w| w == b"\r\n\r\n") {
                    Some(i) => (Some(&body[..i]), &body[i + 4..]),
                    None => (None, body),
                }
            } else {
                (None, body)
            };
            if payload.is_empty() {
                continue;
            }
            let mut head = format!("WARC/1.1\r\n");
            for (k, v) in raw_head.headers.iter() {
                head.push_str(&format!("{}: {}\r\n", k, String::from_utf8_lossy(v)));
            }
            head.push_str("WARC-Nina-Source: import\r\n");
            if let Some(h) = http_head {
                head.push_str("\r\n");
                head.push_str(&String::from_utf8_lossy(h));
            }
            let token = self.put_blob(payload)?;
            self.put_fetch_record(&token, &head)?;
            out.push((uri, token));
        }
        Ok(out)
    }
}

/// Append one WARC record as its own gzip member: `headers` (any
/// trailing newlines stripped, the block separator owns them),
/// `\r\n\r\n`, `body`, `\r\n\r\n`.
fn push_member(out: &mut Vec<u8>, headers: &[u8], body: &[u8]) {
    use std::io::Write;
    let end = headers
        .iter()
        .rposition(|b| *b != b'\r' && *b != b'\n')
        .map_or(0, |i| i + 1);
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    for part in [
        &headers[..end],
        b"\r\n\r\n".as_slice(),
        body,
        b"\r\n\r\n".as_slice(),
    ] {
        enc.write_all(part).expect("vec write");
    }
    out.extend(enc.finish().expect("gzip finish"));
}

/// True when `s` holds a 64-hex run. A candidate blob hash.
pub(crate) fn names_a_hash(s: &str) -> bool {
    let mut found = false;
    hex_runs(s, |_| found = true);
    found
}

/// Call `f` with each maximal run of exactly 64 hex digits in `s`.
fn hex_runs(s: &str, mut f: impl FnMut(&str)) {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_hexdigit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_hexdigit() {
            i += 1;
        }
        if i - start == 64 {
            f(&s[start..i]);
        }
    }
}

fn collect_hashes(v: &LoroValue, out: &mut HashSet<String>) {
    match v {
        LoroValue::String(s) => hex_runs(s, |h| {
            out.insert(h.to_ascii_lowercase());
        }),
        LoroValue::List(l) => l.iter().for_each(|x| collect_hashes(x, out)),
        LoroValue::Map(m) => {
            for (k, x) in m.iter() {
                hex_runs(k, |h| {
                    out.insert(h.to_ascii_lowercase());
                });
                collect_hashes(x, out);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_blob_round_trips_and_dedupes() {
        let mut page = Page::new().unwrap();
        let a = page.put_blob(b"hello wav").unwrap();
        let b = page.put_blob(b"hello wav").unwrap();
        assert_eq!(a, b);
        assert!(a.starts_with(BLOB_REF));
        assert_eq!(page.blob_count(), 1);
        assert_eq!(page.blob(&a).as_deref(), Some(&b"hello wav"[..]));
        assert!(page.blob("blob:nope").is_none());
        // survives save/load and a merge into a fork
        let mut back = Page::load(&page.save()).unwrap();
        assert_eq!(back.blob(&a).as_deref(), Some(&b"hello wav"[..]));
        let mut other = Page::load(&page.save()).unwrap();
        let c = other.put_blob(b"another").unwrap();
        back.merge(&mut other).unwrap();
        assert_eq!(back.blob(&c).as_deref(), Some(&b"another"[..]));
        assert_eq!(back.blob_count(), 2);
    }

    /// A card whose payload line names `token`.
    fn media_card(page: &mut Page, token: &str) -> String {
        page.add_card(
            0.0,
            0.0,
            200.0,
            "image",
            &format!("image image/png {token}"),
        )
        .unwrap()
    }

    #[test]
    fn deleting_the_last_card_naming_a_blob_frees_it_and_undo_restores() {
        let mut page = Page::new().unwrap();
        let mut hist = crate::History::new();
        let shared = page.put_blob(b"shared png").unwrap();
        let only = page.put_blob(b"private png").unwrap();
        let a = media_card(&mut page, &shared);
        media_card(&mut page, &shared);
        let c = media_card(&mut page, &only);
        page.commit();
        hist.checkpoint(&mut page);
        page.delete_card(&c).unwrap();
        page.commit();
        assert!(page.blob(&only).is_none(), "private bytes left the state");
        assert!(page.blob(&shared).is_some());
        // ...and never reach a new joiner.
        let joiner = Page::load(&page.export_state_only().unwrap()).unwrap();
        assert!(joiner.blob(&only).is_none());
        // one undo brings the card and its bytes back together
        hist.undo(&mut page).unwrap();
        assert!(page.cards().iter().any(|x| x.id == c));
        assert_eq!(page.blob(&only).as_deref(), Some(&b"private png"[..]));
        // a card that shares its blob with another card frees nothing
        page.delete_card(&a).unwrap();
        assert!(page.blob(&shared).is_some());
    }

    #[test]
    fn prune_keeps_any_hash_the_page_still_names() {
        let mut page = Page::new().unwrap();
        let pin = page.put_blob(b"pinned module source").unwrap();
        let hash = pin.strip_prefix(BLOB_REF).unwrap().to_string();
        let orphan = page.put_blob(b"nobody names me").unwrap();
        // a pinned include names the hash without the `blob:` prefix
        page.replace_source(&format!("use \"lib@{hash}\"\n"))
            .unwrap();
        assert_eq!(page.prune_blobs().unwrap(), 1);
        assert!(page.blob(&pin).is_some());
        assert!(page.blob(&orphan).is_none());
    }

    /// Well-formed WARC record head for `uri` over `len` payload bytes.
    fn record_head(uri: &str, hash: &str, len: usize) -> String {
        format!(
            "WARC/1.0\r\nWARC-Type: response\r\nWARC-Target-URI: {uri}\r\n\
             WARC-Date: 2026-10-30T12:00:00Z\r\nWARC-Record-ID: <urn:uuid:{}>\r\n\
             WARC-Payload-Digest: blake3:{hash}\r\n\
             Content-Type: application/octet-stream\r\nContent-Length: {len}\r\n",
            uuid::Uuid::new_v4()
        )
    }

    #[test]
    fn fetch_record_round_trips_through_save_load() {
        let mut page = Page::new().unwrap();
        let tok = page.put_blob(b"fetched png").unwrap();
        let hash = tok.strip_prefix(BLOB_REF).unwrap();
        let head = record_head("https://example.com/a.png", hash, 11);
        page.put_fetch_record(&tok, &head).unwrap();
        // bare hash or blob: token both name the receipt
        assert_eq!(page.fetch_record(hash).as_deref(), Some(head.as_str()));
        assert_eq!(page.fetch_record(&tok).as_deref(), Some(head.as_str()));
        assert_eq!(page.fetch_records(), vec![(hash.to_string(), head.clone())]);
        assert!(page.fetch_record("blob:beef").is_none());
        let back = Page::load(&page.save()).unwrap();
        assert_eq!(back.fetch_record(hash).as_deref(), Some(head.as_str()));
    }

    #[cfg(feature = "warc-import")]
    #[test]
    fn import_warc_is_export_warc_backwards() {
        let mut a = Page::new().unwrap();
        let tok = a.put_blob(b"[{\"x\": 1}]").unwrap();
        let hash = tok.strip_prefix(BLOB_REF).unwrap().to_string();
        a.put_fetch_record(&hash, &record_head("https://example.com/t.json", &hash, 10))
            .unwrap();
        media_card(&mut a, &tok);
        let gz = a.export_warc();
        let mut b = Page::new().unwrap();
        let got = b.import_warc(&gz).unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].0, "https://example.com/t.json");
        assert_eq!(got[0].1, tok, "same payload, same blob key");
        assert_eq!(b.blob(&tok).as_deref(), Some(&b"[{\"x\": 1}]"[..]));
        let head = b.fetch_record(&hash).unwrap();
        assert!(head.contains("WARC-Nina-Source: import"), "{head}");
        assert!(
            head.to_ascii_lowercase()
                .contains("warc-target-uri: https://example.com/t.json"),
            "{head}"
        );
    }

    #[test]
    fn a_pointer_blobs_receipt_lives_while_its_token_does() {
        // `url:` files keep bytes outside the doc; the pinned token names
        // the hash, and that alone keeps the receipt (docs/warc.md D7).
        let mut page = Page::new().unwrap();
        let hash = "c".repeat(64);
        page.put_fetch_record(&hash, &record_head("https://x/big.csv", &hash, 9))
            .unwrap();
        let id = page
            .add_card(
                0.0,
                0.0,
                400.0,
                "vfs",
                &format!("=== big.csv ===\nurl:https://x/big.csv 9 blob:{hash} 9\n"),
            )
            .unwrap();
        page.commit();
        page.prune_blobs().unwrap();
        assert!(
            page.fetch_record(&hash).is_some(),
            "named by a pinned token"
        );
        page.delete_card(&id).unwrap();
        page.commit();
        page.prune_blobs().unwrap();
        assert!(
            page.fetch_record(&hash).is_none(),
            "token gone, receipt goes"
        );
    }

    #[test]
    fn prune_drops_a_receipt_with_its_blob_never_the_reverse() {
        let mut page = Page::new().unwrap();
        let orphan = page.put_blob(b"nobody names me").unwrap();
        let kept = page.put_blob(b"still named").unwrap();
        for tok in [&orphan, &kept] {
            let hash = tok.strip_prefix(BLOB_REF).unwrap();
            page.put_fetch_record(hash, &record_head("https://x/", hash, 5))
                .unwrap();
        }
        // a receipt for a blob that never landed, dropped, not kept
        let ghost = "a".repeat(64);
        page.put_fetch_record(&ghost, &record_head("https://x/ghost", &ghost, 0))
            .unwrap();
        media_card(&mut page, &kept);
        page.commit();
        assert_eq!(page.prune_blobs().unwrap(), 1);
        assert!(page.blob(&orphan).is_none());
        assert!(
            page.fetch_record(&orphan).is_none(),
            "receipt outlived its blob"
        );
        assert!(page.fetch_record(&ghost).is_none());
        assert!(page.blob(&kept).is_some());
        assert!(page.fetch_record(&kept).is_some());
    }

    #[test]
    fn export_warc_parses_back_with_every_receipt() {
        use std::io::Read;
        let mut page = Page::new().unwrap();
        let a = page.put_blob(b"first payload").unwrap();
        let b = page.put_blob(b"second payload").unwrap();
        for (tok, uri) in [(&a, "https://x/a"), (&b, "https://x/b")] {
            let hash = tok.strip_prefix(BLOB_REF).unwrap();
            let len = page.blob(tok).unwrap().len();
            page.put_fetch_record(hash, &record_head(uri, hash, len))
                .unwrap();
        }
        // a receipt whose blob is missing emits no record
        let ghost = "b".repeat(64);
        page.put_fetch_record(&ghost, &record_head("https://x/g", &ghost, 0))
            .unwrap();
        let stream = page.export_warc();
        let mut raw = Vec::new();
        flate2::read::MultiGzDecoder::new(&stream[..])
            .read_to_end(&mut raw)
            .unwrap();
        let records: Vec<_> = warc::WarcReader::new(std::io::BufReader::new(&raw[..]))
            .iter_records()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(records.len(), 3, "warcinfo + two receipts");
        assert_eq!(records[0].warc_type(), &warc::RecordType::WarcInfo);
        assert!(records[0]
            .body()
            .windows(b"software: nina".len())
            .any(|w| w == b"software: nina"));
        let mut expect = [(&a, "https://x/a"), (&b, "https://x/b")];
        expect.sort_by_key(|(tok, _)| tok.strip_prefix(BLOB_REF).unwrap().to_string());
        for (i, (tok, uri)) in expect.iter().enumerate() {
            let r = &records[i + 1];
            let hash = tok.strip_prefix(BLOB_REF).unwrap();
            assert_eq!(r.warc_type(), &warc::RecordType::Response);
            assert_eq!(r.header(warc::WarcHeader::TargetURI).as_deref(), Some(*uri));
            assert_eq!(
                r.header(warc::WarcHeader::PayloadDigest).as_deref(),
                Some(format!("blake3:{hash}").as_str())
            );
            assert_eq!(r.body(), page.blob(tok).unwrap().as_slice());
        }
    }

    #[test]
    fn trim_history_drops_removed_media_from_every_export() {
        let mut page = Page::new().unwrap();
        // incompressible, so the byte count below proves they left
        let noise: Vec<u8> = (0..8192u32)
            .scan(0x2545_f491u32, |x, _| {
                *x ^= *x << 13;
                *x ^= *x >> 17;
                *x ^= *x << 5;
                Some(*x as u8)
            })
            .collect();
        let tok = page.put_blob(&noise).unwrap();
        let id = media_card(&mut page, &tok);
        page.commit();
        // remove the card through a path that does not prune itself
        page.cards_map().delete(&id).unwrap();
        page.commit();
        assert!(page.blob(&tok).is_some(), "plain map delete leaves bytes");
        page.trim_history().unwrap();
        assert!(page.blob(&tok).is_none());
        let saved = Page::load(&page.save()).unwrap();
        assert!(saved.blob(&tok).is_none());
        assert!(Page::load(&page.export_state_only().unwrap())
            .unwrap()
            .blob(&tok)
            .is_none());
        // the 8 KiB of noise is gone from the bytes, history included
        assert!(page.save().len() < 8192, "{}", page.save().len());
    }
}
