//! Text ages: which change wrote each character of a card.
//!
//! The age view tints every card by how long ago it was last edited
//! and bands code cards by the change behind each line, like a Magit
//! blame. The doc already knows all of this. Page docs record a
//! timestamp per commit (`new_doc`), and each character of a card's
//! `LoroText` keeps the id of the op that inserted it. A character's
//! op id names its change, and the change carries the time and the
//! peer.
//!
//! The lookups only read the doc. They never commit and never write.

use std::collections::HashMap;
use std::sync::Mutex;

use loro::cursor::Side;
use loro::Frontiers;

use super::{map_at, text_at, Page, Result};

/// One stretch of a card's text that a single change inserted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgeRun {
    /// UTF-16 offsets into the card text, end exclusive. The web
    /// editor (CodeMirror, JS strings) counts in UTF-16 units.
    pub start: usize,
    pub end: usize,
    /// Commit time, Unix milliseconds. `None` when the doc has no time
    /// for the change: history written before timestamps were kept, a
    /// trimmed history, or ops not yet committed (see `pending`).
    pub ts: Option<i64>,
    /// The Loro peer that wrote the change. 0 when unknown.
    pub peer: u64,
    /// The change's first op counter. `(peer, ctr)` names the change.
    pub ctr: i32,
    /// The ops are still in the open transaction: written just now,
    /// not committed yet.
    pub pending: bool,
}

/// A card's runs plus its newest and oldest commit times.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CardAges {
    pub runs: Vec<AgeRun>,
    /// Newest and oldest known timestamp over the runs, ms.
    pub newest: Option<i64>,
    pub oldest: Option<i64>,
    /// Some run is still uncommitted, so the card was edited just now.
    pub pending: bool,
}

/// Per-card results for one doc version. Scrolling asks for the same
/// cards again and again; a new commit clears the whole table.
#[derive(Default)]
pub(crate) struct AgeCache(Mutex<Option<(Frontiers, HashMap<String, CardAges>)>>);

/// Timestamps from before the fork moved Loro to milliseconds are in
/// seconds. No millisecond stamp is below 1e11 (that is March 1973),
/// and no second stamp is above it (that is the year 5138).
fn norm_ts(ts: i64) -> Option<i64> {
    match ts {
        t if t <= 0 => None,
        t if t < 100_000_000_000 => Some(t * 1000),
        t => Some(t),
    }
}

impl Page {
    /// Which change wrote each part of card `id`'s text, merged into
    /// runs of consecutive characters from one change.
    ///
    /// Read-only. Cached per doc version (`state_frontiers`); while a
    /// transaction is open the result is computed fresh every time.
    // r[impl app.view.age.runs]
    pub fn text_ages(&self, id: &str) -> Result<CardAges> {
        let clean = self.doc.get_pending_txn_len() == 0;
        let version = self.doc.state_frontiers();
        if clean {
            let cache = self.ages.0.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((v, table)) = cache.as_ref() {
                if *v == version {
                    if let Some(hit) = table.get(id) {
                        return Ok(hit.clone());
                    }
                }
            }
        }
        let ages = self.compute_text_ages(id)?;
        if clean {
            let mut cache = self.ages.0.lock().unwrap_or_else(|e| e.into_inner());
            match cache.as_mut() {
                Some((v, table)) if *v == version => {
                    table.insert(id.to_string(), ages.clone());
                }
                _ => {
                    let mut table = HashMap::new();
                    table.insert(id.to_string(), ages.clone());
                    *cache = Some((version, table));
                }
            }
        }
        Ok(ages)
    }

    fn compute_text_ages(&self, id: &str) -> Result<CardAges> {
        let card = map_at(&self.cards_map(), id)?;
        let text = text_at(&card, "text")?;
        let s = text.to_string();
        let open_txn = self.doc.get_pending_txn_len() > 0;
        let me = self.doc.peer_id();
        let mut out = CardAges::default();
        // The change the previous character came from: (peer, first
        // counter, end counter, ts). Consecutive characters typed in one
        // change sit in one counter range, so most characters skip the
        // oplog lookup.
        let mut change: Option<(u64, i32, i32, Option<i64>)> = None;
        let mut at16 = 0usize;
        // `get_cursor` takes the event index, which is the Unicode
        // scalar index in this build (loro-internal without `wasm`).
        for (i, ch) in s.chars().enumerate() {
            let w = ch.len_utf16();
            let op = text.get_cursor(i, Side::Middle).and_then(|c| c.id);
            let (peer, ctr, ts, pending) = match op {
                None => (0, 0, None, false),
                Some(op) => match change {
                    Some((p, lo, hi, ts)) if p == op.peer && (lo..hi).contains(&op.counter) => {
                        (p, lo, ts, false)
                    }
                    _ => match self.doc.get_change(op) {
                        Some(meta) => {
                            let lo = meta.id.counter;
                            let ts = norm_ts(meta.timestamp);
                            change = Some((op.peer, lo, lo + meta.len as i32, ts));
                            (op.peer, lo, ts, false)
                        }
                        None => {
                            // No change holds it: our own open transaction,
                            // or history the doc no longer keeps.
                            let pending = open_txn && op.peer == me;
                            (op.peer, if pending { -1 } else { 0 }, None, pending)
                        }
                    },
                },
            };
            match out.runs.last_mut() {
                Some(r)
                    if r.peer == peer && r.ctr == ctr && r.end == at16 && r.pending == pending =>
                {
                    r.end += w;
                }
                _ => out.runs.push(AgeRun {
                    start: at16,
                    end: at16 + w,
                    ts,
                    peer,
                    ctr,
                    pending,
                }),
            }
            at16 += w;
        }
        for r in &out.runs {
            out.pending |= r.pending;
            if let Some(t) = r.ts {
                out.newest = Some(out.newest.map_or(t, |n| n.max(t)));
                out.oldest = Some(out.oldest.map_or(t, |o| o.min(t)));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bare page whose first commit is stamped `t0`, the start of the
    /// test clock. Injected stamps only move forward.
    fn page_at(t0: i64) -> Page {
        let page = Page::bare();
        page.doc
            .get_map("meta")
            .insert("kind", super::super::KIND)
            .unwrap();
        page.doc.set_next_commit_timestamp(t0);
        page.doc.commit();
        page
    }

    const T0: i64 = 1_700_000_000_000;
    const DAY: i64 = 86_400_000;

    // r[verify app.view.age.runs]
    #[test]
    fn two_commits_give_two_runs_with_their_times() {
        let mut page = page_at(T0);
        page.doc.set_next_commit_timestamp(T0 + DAY);
        let id = page.add_card(0.0, 0.0, 100.0, "code", "old\n").unwrap();
        page.doc.commit();
        page.doc.set_next_commit_timestamp(T0 + 30 * DAY);
        page.splice_card(&id, 4, 0, "new\n").unwrap();
        page.doc.commit();

        let ages = page.text_ages(&id).unwrap();
        assert_eq!(ages.runs.len(), 2, "{:?}", ages.runs);
        assert_eq!((ages.runs[0].start, ages.runs[0].end), (0, 4));
        assert_eq!(ages.runs[0].ts, Some(T0 + DAY));
        assert_eq!((ages.runs[1].start, ages.runs[1].end), (4, 8));
        assert_eq!(ages.runs[1].ts, Some(T0 + 30 * DAY));
        assert_eq!(ages.newest, Some(T0 + 30 * DAY));
        assert_eq!(ages.oldest, Some(T0 + DAY));
        assert!(!ages.pending);
        assert_eq!(ages.runs[0].peer, page.peer_id());
    }

    // r[verify app.view.age.runs]
    #[test]
    fn an_edit_in_the_middle_splits_a_run() {
        let mut page = page_at(T0);
        page.doc.set_next_commit_timestamp(T0 + DAY);
        let id = page.add_card(0.0, 0.0, 100.0, "code", "abcdef").unwrap();
        page.doc.commit();
        page.doc.set_next_commit_timestamp(T0 + 2 * DAY);
        page.splice_card(&id, 3, 0, "XY").unwrap();
        page.doc.commit();

        let ages = page.text_ages(&id).unwrap();
        let spans: Vec<_> = ages.runs.iter().map(|r| (r.start, r.end, r.ts)).collect();
        assert_eq!(
            spans,
            vec![
                (0, 3, Some(T0 + DAY)),
                (3, 5, Some(T0 + 2 * DAY)),
                (5, 8, Some(T0 + DAY)),
            ]
        );
        // The two outer runs are one change.
        assert_eq!(ages.runs[0].ctr, ages.runs[2].ctr);
        assert_ne!(ages.runs[0].ctr, ages.runs[1].ctr);
    }

    // r[verify app.view.age.runs]
    #[test]
    fn deleted_text_leaves_no_run() {
        let mut page = page_at(T0);
        page.doc.set_next_commit_timestamp(T0 + DAY);
        let id = page.add_card(0.0, 0.0, 100.0, "code", "keep ").unwrap();
        page.doc.commit();
        page.doc.set_next_commit_timestamp(T0 + 2 * DAY);
        page.splice_card(&id, 5, 0, "gone").unwrap();
        page.doc.commit();
        page.doc.set_next_commit_timestamp(T0 + 3 * DAY);
        page.splice_card(&id, 5, 4, "").unwrap();
        page.doc.commit();

        let ages = page.text_ages(&id).unwrap();
        assert_eq!(ages.runs.len(), 1, "{:?}", ages.runs);
        assert_eq!((ages.runs[0].start, ages.runs[0].end), (0, 5));
        assert_eq!(ages.newest, Some(T0 + DAY));
    }

    /// Offsets count UTF-16 units: an astral char is two.
    #[test]
    fn offsets_are_utf16() {
        let mut page = page_at(T0);
        page.doc.set_next_commit_timestamp(T0 + DAY);
        let id = page.add_card(0.0, 0.0, 100.0, "code", "a😀b").unwrap();
        page.doc.commit();
        page.doc.set_next_commit_timestamp(T0 + 2 * DAY);
        page.splice_card(&id, 4, 0, "c").unwrap();
        page.doc.commit();
        let ages = page.text_ages(&id).unwrap();
        let spans: Vec<_> = ages.runs.iter().map(|r| (r.start, r.end)).collect();
        assert_eq!(spans, vec![(0, 4), (4, 5)]);
    }

    /// An uncommitted edit shows as pending, and the cached answer for
    /// the committed version doesn't hide it.
    #[test]
    fn open_transaction_is_pending_and_bypasses_the_cache() {
        let mut page = page_at(T0);
        page.doc.set_next_commit_timestamp(T0 + DAY);
        let id = page.add_card(0.0, 0.0, 100.0, "code", "abc").unwrap();
        page.doc.commit();
        assert!(!page.text_ages(&id).unwrap().pending);
        page.splice_card(&id, 3, 0, "d").unwrap();
        let ages = page.text_ages(&id).unwrap();
        assert!(ages.pending);
        assert_eq!(
            ages.runs.last().map(|r| (r.start, r.end, r.pending)),
            Some((3, 4, true))
        );
        assert_eq!(ages.newest, Some(T0 + DAY));
    }

    /// Reading ages writes nothing: the version is the same after.
    // r[verify app.view.age.readonly]
    #[test]
    fn reading_ages_never_writes() {
        let mut page = page_at(T0);
        let id = page.add_card(0.0, 0.0, 100.0, "code", "abc").unwrap();
        page.doc.commit();
        let before = page.doc.oplog_vv();
        let _ = page.text_ages(&id).unwrap();
        let _ = page.text_ages(&id).unwrap();
        assert_eq!(page.doc.oplog_vv(), before);
        assert_eq!(page.doc.get_pending_txn_len(), 0);
    }

    /// Dated history built on a bare doc keeps its stamps through an
    /// import into a doc whose own commits are newer.
    #[test]
    fn imported_history_keeps_its_age() {
        let mut host = page_at(T0 + 30 * DAY);
        let mut old = Page::bare();
        let id = old
            .add_card(0.0, 0.0, 100.0, "code", "fn old() {}")
            .unwrap();
        old.commit_at(T0 + DAY);
        host.import_update(&old.export_since(None).unwrap())
            .unwrap();
        let ages = host.text_ages(&id).unwrap();
        assert_eq!(ages.newest, Some(T0 + DAY));
        assert_eq!(ages.runs.len(), 1);
    }

    #[test]
    fn second_stamps_read_as_milliseconds() {
        assert_eq!(norm_ts(1_700_000_000), Some(1_700_000_000_000));
        assert_eq!(norm_ts(1_700_000_000_123), Some(1_700_000_000_123));
        assert_eq!(norm_ts(0), None);
    }
}
