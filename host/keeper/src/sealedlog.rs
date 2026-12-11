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

use rusqlite::{params, Connection};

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
         CREATE INDEX IF NOT EXISTS enc_wipes_key ON enc_wipes (key, id);",
    )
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

/// Append one frame at absolute position `seq`.
pub fn append(
    db: &Connection,
    key: &str,
    seq: u64,
    writer: &str,
    id: &[u8; 32],
    bytes: &[u8],
) -> rusqlite::Result<()> {
    db.prepare_cached(
        "INSERT INTO sealed_log (key, seq, writer, id, bytes) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![key, seq as i64, writer, id.as_slice(), bytes])?;
    Ok(())
}

/// Frames of `key` from position `from` in order, stopping before the
/// one that would push `fit(raw_so_far, next_len)` false. Returns the
/// frames and whether the very first frame alone didn't fit (an
/// oversize row from before the ingest cap, the caller steps past it).
pub fn read_from(
    db: &Connection,
    key: &str,
    from: u64,
    fit: &dyn Fn(usize) -> bool,
) -> (Vec<Vec<u8>>, bool) {
    let mut out = Vec::new();
    let Ok(mut st) = db.prepare_cached(
        "SELECT length(bytes), bytes FROM sealed_log WHERE key = ?1 AND seq >= ?2 ORDER BY seq",
    ) else {
        return (out, false);
    };
    let Ok(mut rows) = st.query(params![key, from as i64]) else {
        return (out, false);
    };
    let mut raw = 0usize;
    while let Ok(Some(r)) = rows.next() {
        let len: i64 = r.get(0).unwrap_or(0);
        let next = raw + 4 + len.max(0) as usize;
        if !fit(next) {
            let first_alone = out.is_empty();
            return (out, first_alone);
        }
        let Ok(bytes) = r.get::<_, Vec<u8>>(1) else {
            break;
        };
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
/// `enc_wipes` (the restart-durable replay guard), the rows go, and
/// `logs.base` moves in the same transaction. Returns
/// `(frames, bytes)` dropped.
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
    tx.execute(
        "UPDATE logs SET base = ?2 WHERE page = ?1",
        params![key, first as i64],
    )?;
    tx.commit()?;
    Ok((n.max(0) as u64, bytes.max(0) as u64))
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
    tx.commit()
}

/// `(frames, bytes)` stored for `key`.
pub fn stats(db: &Connection, key: &str) -> rusqlite::Result<(u64, u64)> {
    stats_in(db, key)
}

fn stats_in(db: &Connection, key: &str) -> rusqlite::Result<(u64, u64)> {
    db.query_row(
        "SELECT COUNT(*), COALESCE(SUM(length(bytes)), 0) FROM sealed_log WHERE key = ?1",
        params![key],
        |r| {
            Ok((
                r.get::<_, i64>(0)?.max(0) as u64,
                r.get::<_, i64>(1)?.max(0) as u64,
            ))
        },
    )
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
    Ok(n)
}
