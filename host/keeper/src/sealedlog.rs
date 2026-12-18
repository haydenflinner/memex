//! The sealed envelope log on disk (audit K-2). Each admitted frame is
//! written through to `sealed_log` at once and served from there,
//! memory keeps only per-page counters (`sealed::Log`).
//!
//! `seq` is the frame's absolute position: `base + survivor index`.
//! Positions stay dense (a ban purge renumbers the survivors) so a
//! client that counts frames and the host agree on what a roster
//! `wipe{before}` means. The renumbering moves the page's generation
//! (`Log::gen`), the other half of a client's resume claim. `writer` is
//! the writing person, so a ban purges by it.
//!
//! Every mutation here is its own small transaction. A wipe deletes by
//! `seq` (absolute), so a ban purge and a wipe can't delete survivors
//! (K-6).
//!
//! A post-quantum batch stores its ML-DSA signature once, in
//! `sealed_sigs`, and each of its frames stripped of it
//! (`literate_seal::sigdedup`). A read restores the exact bytes the
//! writer sent. A page's bytes are its rows plus its stored signatures,
//! and a cut that drops the last row of a batch drops its signature.
// r[impl keeper.log.sig-dedup]

use literate_seal::sigdedup;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;

/// Schema for the log and its replay guard. Called from `World::open`.
pub fn create(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS sealed_log (
             key    TEXT NOT NULL,
             seq    INTEGER NOT NULL,
             -- writing person (hex) — a ban purge deletes by it
             writer TEXT NOT NULL,
             -- content id — relay-side dedup without a RAM set
             id     BLOB NOT NULL,
             bytes  BLOB NOT NULL
         );
         -- Not UNIQUE: a ban purge renumbers in one UPDATE.
         CREATE INDEX IF NOT EXISTS sealed_log_seq ON sealed_log (key, seq);
         CREATE INDEX IF NOT EXISTS sealed_log_id ON sealed_log (key, id);
         CREATE INDEX IF NOT EXISTS sealed_log_writer ON sealed_log (key, writer);
         CREATE TABLE IF NOT EXISTS enc_wipes (
             key  TEXT NOT NULL,
             id   BLOB NOT NULL
         );
         CREATE INDEX IF NOT EXISTS enc_wipes_key ON enc_wipes (key, id);
         -- one ML-DSA batch signature per (page, reference)
         CREATE TABLE IF NOT EXISTS sealed_sigs (
             key    TEXT NOT NULL,
             sigref BLOB NOT NULL,
             sig    BLOB NOT NULL
         );
         CREATE UNIQUE INDEX IF NOT EXISTS sealed_sigs_ref ON sealed_sigs (key, sigref);",
    )
}

/// The batch signature `key` holds under `reference`.
fn sig_of(db: &Connection, key: &str, reference: &[u8; 32]) -> Option<Vec<u8>> {
    db.prepare_cached("SELECT sig FROM sealed_sigs WHERE key = ?1 AND sigref = ?2")
        .and_then(|mut s| {
            s.query_row(params![key, reference.as_slice()], |r| r.get(0))
                .optional()
        })
        .ok()
        .flatten()
}

/// The bytes a stored row serves. A row that cannot be restored is
/// served as stored: its marker byte is no envelope version, so every
/// reader refuses it, and the sub still moves past it.
fn restored(
    db: &Connection,
    key: &str,
    stored: Vec<u8>,
    held: &mut HashMap<[u8; 32], Vec<u8>>,
) -> Vec<u8> {
    let Some(reference) = sigdedup::reference_of(&stored) else {
        return stored;
    };
    if !held.contains_key(&reference) {
        if let Some(sig) = sig_of(db, key, &reference) {
            held.insert(reference, sig);
        }
    }
    match sigdedup::restore(&stored, |r| held.get(r).cloned()) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("keeper: a stored frame of {key} does not restore: {e}");
            stored
        }
    }
}

/// Drop the signatures of `key` that no stored row names. Returns the
/// bytes freed.
fn drop_unused_sigs(db: &Connection, key: &str) -> rusqlite::Result<u64> {
    const UNUSED: &str = "key = ?1 AND sigref NOT IN (\
         SELECT substr(bytes, 2, 32) FROM sealed_log \
         WHERE key = ?1 AND substr(bytes, 1, 1) = x'B5')";
    let freed: i64 = db.query_row(
        &format!(
            "SELECT COALESCE(SUM(length(sig)), 0) FROM sealed_sigs WHERE {}",
            UNUSED
        ),
        params![key],
        |r| r.get(0),
    )?;
    db.execute(
        &format!("DELETE FROM sealed_sigs WHERE {}", UNUSED),
        params![key],
    )?;
    Ok(freed.max(0) as u64)
}

/// Has `key` already stored or wiped the content id `id`?
pub fn seen(db: &Connection, key: &str, id: &[u8; 32]) -> bool {
    let hit = |sql: &str| {
        db.prepare_cached(sql)
            .and_then(|mut s| s.exists(params![key, id.as_slice()]))
            .unwrap_or(false)
    };
    hit("SELECT 1 FROM sealed_log WHERE key = ?1 AND id = ?2")
        || hit("SELECT 1 FROM enc_wipes WHERE key = ?1 AND id = ?2")
}

/// The absolute position of the stored frame with content id `id`, or
/// `None` when the log holds no such frame (never stored, or wiped).
pub fn seq_of(db: &Connection, key: &str, id: &[u8; 32]) -> Option<u64> {
    db.prepare_cached("SELECT seq FROM sealed_log WHERE key = ?1 AND id = ?2")
        .and_then(|mut s| s.query_row(params![key, id.as_slice()], |r| r.get::<_, i64>(0)))
        .ok()
        .map(|v| v as u64)
}

/// Append one verified frame at absolute position `seq`. A batch frame
/// goes in stripped, and its signature goes in once per batch. Returns
/// the bytes the page now holds more: the row, plus the signature when
/// this frame is the first of its batch.
pub fn append(
    db: &Connection,
    key: &str,
    seq: u64,
    writer: &str,
    id: &[u8; 32],
    bytes: &[u8],
) -> rusqlite::Result<u64> {
    let tx = db.unchecked_transaction()?;
    let (row, charged) = match sigdedup::strip(bytes) {
        Some(s) => {
            let fresh = tx
                .prepare_cached(
                    "INSERT OR IGNORE INTO sealed_sigs (key, sigref, sig) VALUES (?1, ?2, ?3)",
                )?
                .execute(params![key, s.reference.as_slice(), s.signature.as_slice()])?;
            let sig = if fresh > 0 { s.signature.len() } else { 0 };
            let charged = s.stored.len() + sig;
            (s.stored, charged)
        }
        None => (bytes.to_vec(), bytes.len()),
    };
    tx.prepare_cached(
        "INSERT INTO sealed_log (key, seq, writer, id, bytes) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![key, seq as i64, writer, id.as_slice(), row])?;
    tx.commit()?;
    Ok(charged as u64)
}

/// Frames of `key` from position `from` in order, as the writers sent
/// them, stopping before the one that would push `fit(raw_so_far,
/// next_len)` false. Returns the frames and whether the very first frame
/// alone didn't fit (an oversize row from before the ingest cap, the
/// caller steps past it).
pub fn read_from(
    db: &Connection,
    key: &str,
    from: u64,
    fit: &dyn Fn(usize) -> bool,
) -> (Vec<Vec<u8>>, bool) {
    let mut out = Vec::new();
    let Ok(mut st) =
        db.prepare_cached("SELECT bytes FROM sealed_log WHERE key = ?1 AND seq >= ?2 ORDER BY seq")
    else {
        return (out, false);
    };
    let Ok(mut rows) = st.query(params![key, from as i64]) else {
        return (out, false);
    };
    let mut held = HashMap::new();
    let mut raw = 0usize;
    while let Ok(Some(r)) = rows.next() {
        let Ok(stored) = r.get::<_, Vec<u8>>(0) else {
            break;
        };
        let bytes = restored(db, key, stored, &mut held);
        let next = raw + 4 + bytes.len();
        if !fit(next) {
            let first_alone = out.is_empty();
            return (out, first_alone);
        }
        raw = next;
        out.push(bytes);
    }
    (out, false)
}

/// The content ids of `key` over positions `[from, upto)`, in order.
/// Fewer rows than the span means the span is not whole.
pub fn ids_in(db: &Connection, key: &str, from: u64, upto: u64) -> Vec<[u8; 32]> {
    let mut out = Vec::new();
    let Ok(mut st) = db.prepare_cached(
        "SELECT id FROM sealed_log WHERE key = ?1 AND seq >= ?2 AND seq < ?3 ORDER BY seq",
    ) else {
        return out;
    };
    let Ok(mut rows) = st.query(params![key, from as i64, upto as i64]) else {
        return out;
    };
    while let Ok(Some(r)) = rows.next() {
        let Ok(bytes) = r.get::<_, Vec<u8>>(0) else { break };
        let Ok(id) = <[u8; 32]>::try_from(bytes.as_slice()) else { break };
        out.push(id);
    }
    out
}

/// The frame at position `seq` (tests and the oversize skip).
pub fn frame_len(db: &Connection, key: &str, seq: u64) -> Option<usize> {
    db.query_row(
        "SELECT length(bytes) FROM sealed_log WHERE key = ?1 AND seq = ?2",
        params![key, seq as i64],
        |r| r.get::<_, i64>(0),
    )
    .ok()
    .map(|n| n.max(0) as usize)
}

/// Wipe everything before position `first`: the content ids move to
/// `enc_wipes` (the restart-durable replay guard), the rows go, the
/// signatures no survivor names go, and `logs.base` moves in the same
/// transaction. Returns `(frames, bytes)` dropped.
pub fn wipe_before(db: &Connection, key: &str, first: u64) -> rusqlite::Result<(u64, u64)> {
    let tx = db.unchecked_transaction()?;
    let (n, bytes): (i64, i64) = tx.query_row(
        "SELECT COUNT(*), COALESCE(SUM(length(bytes)), 0) FROM sealed_log WHERE key = ?1 AND seq < ?2",
        params![key, first as i64],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    tx.execute(
        "INSERT INTO enc_wipes (key, id) SELECT key, id FROM sealed_log WHERE key = ?1 AND seq < ?2",
        params![key, first as i64],
    )?;
    tx.execute(
        "DELETE FROM sealed_log WHERE key = ?1 AND seq < ?2",
        params![key, first as i64],
    )?;
    let sigs = drop_unused_sigs(&tx, key)?;
    tx.execute(
        "UPDATE logs SET base = ?2 WHERE page = ?1",
        params![key, first as i64],
    )?;
    tx.commit()?;
    Ok((n.max(0) as u64, bytes.max(0) as u64 + sigs))
}

/// Purge every frame `writer` wrote (a ban), then renumber the
/// survivors densely from `base`. A purge that dropped anything moves
/// `logs.gen` to `gen` in the same transaction. Renumbered
/// positions must never be read under the old generation, even after
/// a crash before the next flush. Returns the new `(count, bytes)` and
/// whether any frame went.
pub fn purge_writer(
    db: &Connection,
    key: &str,
    writer: &str,
    base: u64,
    gen: u64,
) -> rusqlite::Result<(u64, u64, bool)> {
    let tx = db.unchecked_transaction()?;
    let gone = tx.execute(
        "DELETE FROM sealed_log WHERE key = ?1 AND writer = ?2",
        params![key, writer],
    )?;
    if gone > 0 {
        tx.execute(
            "UPDATE sealed_log SET seq = r.n FROM (\
                 SELECT rowid AS rid, ?2 + ROW_NUMBER() OVER (ORDER BY seq) - 1 AS n \
                 FROM sealed_log WHERE key = ?1) AS r \
             WHERE sealed_log.rowid = r.rid AND sealed_log.seq != r.n",
            params![key, base as i64],
        )?;
        tx.execute(
            "UPDATE logs SET gen = ?2 WHERE page = ?1",
            params![key, gen as i64],
        )?;
        drop_unused_sigs(&tx, key)?;
    }
    let (count, bytes) = stats_in(&tx, key)?;
    tx.commit()?;
    Ok((count, bytes, gone > 0))
}

/// Drop a page's whole log and replay guard (a `del`).
pub fn drop_page(db: &Connection, key: &str) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    tx.execute("DELETE FROM sealed_log WHERE key = ?1", params![key])?;
    tx.execute("DELETE FROM enc_wipes WHERE key = ?1", params![key])?;
    tx.execute("DELETE FROM sealed_sigs WHERE key = ?1", params![key])?;
    tx.commit()
}

/// `(frames, bytes)` stored for `key`: its rows and its signatures.
pub fn stats(db: &Connection, key: &str) -> rusqlite::Result<(u64, u64)> {
    stats_in(db, key)
}

fn stats_in(db: &Connection, key: &str) -> rusqlite::Result<(u64, u64)> {
    stats_from(db, key, 0)
}

/// `(frames, bytes)` of `key` from position `from`, the signatures
/// included. A load counts a page's log with it.
pub fn stats_from(db: &Connection, key: &str, from: u64) -> rusqlite::Result<(u64, u64)> {
    let (count, rows) = db.query_row(
        "SELECT COUNT(*), COALESCE(SUM(length(bytes)), 0) FROM sealed_log \
         WHERE key = ?1 AND seq >= ?2",
        params![key, from as i64],
        |r| {
            Ok((
                r.get::<_, i64>(0)?.max(0) as u64,
                r.get::<_, i64>(1)?.max(0) as u64,
            ))
        },
    )?;
    let sigs: i64 = db.query_row(
        "SELECT COALESCE(SUM(length(sig)), 0) FROM sealed_sigs WHERE key = ?1",
        params![key],
        |r| r.get(0),
    )?;
    Ok((count, rows + sigs.max(0) as u64))
}

/// Rows whose page has no `logs` row. A page deleted mid-write.
/// Dropped at load.
pub fn drop_orphans(db: &Connection) -> rusqlite::Result<usize> {
    let n = db.execute(
        "DELETE FROM sealed_log WHERE key NOT IN (SELECT page FROM logs)",
        [],
    )?;
    db.execute(
        "DELETE FROM enc_wipes WHERE key NOT IN (SELECT page FROM logs)",
        [],
    )?;
    db.execute(
        "DELETE FROM sealed_sigs WHERE key NOT IN (SELECT page FROM logs)",
        [],
    )?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use literate_seal::batchsig::{BatchSigningKey, ML_DSA_44_SIGNATURE_LEN};
    use literate_seal::envelope::{self, Cite, PageKey};
    use literate_seal::identity::IdentityKey;

    const PAGE: &str = "page";

    fn db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        create(&db).unwrap();
        db.execute_batch(
            "CREATE TABLE logs (page TEXT PRIMARY KEY, owner TEXT NOT NULL, \
             base INTEGER NOT NULL DEFAULT 0, gen INTEGER NOT NULL) WITHOUT ROWID;
             INSERT INTO logs (page, owner, base, gen) VALUES ('page', 'owner', 0, 1);",
        )
        .unwrap();
        db
    }

    fn cite() -> Cite {
        Cite {
            person: "ef".repeat(32),
            as_of: 1,
            roster: 1,
            via: None,
        }
    }

    /// `n` batch envelopes under one signature, and the key to check them.
    fn batch(n: usize, seed: u8) -> (Vec<Vec<u8>>, Vec<u8>) {
        let key = PageKey::mint(1);
        let d = IdentityKey::generate();
        let bk = BatchSigningKey::from_seed(&[seed; 32]);
        let owned: Vec<Vec<u8>> = (0..n)
            .map(|i| format!("op {seed}/{i}").into_bytes())
            .collect();
        let pts: Vec<&[u8]> = owned.iter().map(Vec::as_slice).collect();
        let envs = envelope::seal_v3_batch(&key, PAGE, &d, &cite(), &pts, &bk).unwrap();
        (envs, bk.verifying_key())
    }

    fn put(db: &Connection, seq: u64, writer: &str, env: &[u8]) -> u64 {
        let id = envelope::id_of(env).unwrap();
        append(db, PAGE, seq, writer, &id, env).unwrap()
    }

    fn all(db: &Connection, from: u64) -> Vec<Vec<u8>> {
        read_from(db, PAGE, from, &|_| true).0
    }

    fn sig_rows(db: &Connection) -> i64 {
        db.query_row("SELECT COUNT(*) FROM sealed_sigs", [], |r| r.get(0))
            .unwrap()
    }

    // r[verify keeper.log.sig-dedup]
    #[test]
    fn a_batch_stores_one_signature_and_serves_exact_bytes() {
        let db = db();
        let (envs, vk) = batch(4, 1);
        let classical = envelope::seal_v3_classical(
            &PageKey::mint(1),
            PAGE,
            &IdentityKey::generate(),
            &cite(),
            b"classical",
        )
        .unwrap();
        let mut charged = 0;
        for (i, env) in envs.iter().enumerate() {
            charged += put(&db, i as u64, "w", env);
        }
        charged += put(&db, 4, "w", &classical);
        assert_eq!(sig_rows(&db), 1, "one signature for the batch");
        let (count, bytes) = stats(&db, PAGE).unwrap();
        assert_eq!((count, bytes), (5, charged), "the charge is what is stored");
        let verbatim: u64 =
            envs.iter().map(|e| e.len() as u64).sum::<u64>() + classical.len() as u64;
        let sig = ML_DSA_44_SIGNATURE_LEN as u64;
        assert!(
            verbatim - bytes >= 3 * sig - 4 * 33,
            "saved {} bytes",
            verbatim - bytes
        );
        let mut want = envs.clone();
        want.push(classical);
        let served = all(&db, 0);
        assert_eq!(served, want, "every frame comes back as sent");
        for env in &served[..4] {
            envelope::check_with(PAGE, env, |_, _, _| Some(vk.clone())).unwrap();
        }
    }

    #[test]
    fn a_wipe_keeps_a_signature_while_a_row_names_it() {
        let db = db();
        let (envs, _) = batch(4, 2);
        for (i, env) in envs.iter().enumerate() {
            put(&db, i as u64, "w", env);
        }
        let (_, before) = stats(&db, PAGE).unwrap();
        let (n, dropped) = wipe_before(&db, PAGE, 2).unwrap();
        assert_eq!(n, 2);
        assert_eq!(sig_rows(&db), 1, "rows 2 and 3 still name it");
        assert_eq!(all(&db, 2), envs[2..].to_vec());
        let (_, after) = stats(&db, PAGE).unwrap();
        assert_eq!(before - dropped, after);
        let (n, _) = wipe_before(&db, PAGE, 4).unwrap();
        assert_eq!(n, 2);
        assert_eq!(
            sig_rows(&db),
            0,
            "the last row of the batch took its signature"
        );
        assert_eq!(stats(&db, PAGE).unwrap(), (0, 0));
    }

    #[test]
    fn a_purge_and_a_drop_take_unused_signatures() {
        let db = db();
        let (a, _) = batch(2, 3);
        let (b, _) = batch(2, 4);
        put(&db, 0, "alice", &a[0]);
        put(&db, 1, "bob", &b[0]);
        put(&db, 2, "alice", &a[1]);
        put(&db, 3, "bob", &b[1]);
        assert_eq!(sig_rows(&db), 2);
        let (count, bytes, gone) = purge_writer(&db, PAGE, "bob", 0, 2).unwrap();
        assert!(gone);
        assert_eq!(count, 2);
        assert_eq!(sig_rows(&db), 1);
        assert_eq!(stats(&db, PAGE).unwrap(), (2, bytes));
        assert_eq!(all(&db, 0), a);
        drop_page(&db, PAGE).unwrap();
        assert_eq!(sig_rows(&db), 0);
    }

    /// A stored signature that was changed on disk never serves a frame
    /// that verifies: the row goes out stripped, and readers refuse it.
    #[test]
    fn a_changed_stored_signature_fails_closed() {
        let db = db();
        let (envs, vk) = batch(2, 5);
        put(&db, 0, "w", &envs[0]);
        put(&db, 1, "w", &envs[1]);
        db.execute(
            "UPDATE sealed_sigs SET sig = zeroblob(?1)",
            [ML_DSA_44_SIGNATURE_LEN as i64],
        )
        .unwrap();
        let served = all(&db, 0);
        assert_eq!(served.len(), 2, "the sub still moves past them");
        for env in &served {
            assert_eq!(env[0], sigdedup::STRIPPED);
            assert!(envelope::check_with(PAGE, env, |_, _, _| Some(vk.clone())).is_err());
        }
        db.execute("DELETE FROM sealed_sigs", []).unwrap();
        for env in all(&db, 0) {
            assert!(envelope::check_with(PAGE, &env, |_, _, _| Some(vk.clone())).is_err());
        }
    }
}
