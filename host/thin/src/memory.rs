//! Bitter-memory on a thin body: an append-only event log with FTS5 and
//! SQL over the same rows.
//!
//! The log is verbatim at ingest. No extraction model, no fact table, no
//! summary. The only exception is secrets: fields that can carry a keycard,
//! ticket, token or device secret are redacted before storage, and known
//! secret strings are excised wherever they appear. Everything else waits
//! for query time, where the agent chooses the compression it needs.

use rusqlite::{params, params_from_iter, Connection};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Mutex;

/// One body session's memory. `Connection` is serialized through the
/// mutex; appends are small and SQLite is local, so the async op path does
/// not need a worker pool for this slice.
pub struct Memory {
    conn: Mutex<Connection>,
    session: String,
    secrets: Vec<String>,
}

const ZERO_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";
const MAX_LIMIT: usize = 200;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn init(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        CREATE TABLE IF NOT EXISTS events (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            at INTEGER NOT NULL,
            kind TEXT NOT NULL,
            name TEXT NOT NULL,
            session TEXT NOT NULL,
            body TEXT NOT NULL,
            prev TEXT NOT NULL,
            hash TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS events_at ON events(at);
        CREATE INDEX IF NOT EXISTS events_kind_at ON events(kind, at);
        CREATE INDEX IF NOT EXISTS events_name_at ON events(name, at);
        CREATE INDEX IF NOT EXISTS events_session ON events(session);
        CREATE VIRTUAL TABLE IF NOT EXISTS events_fts USING fts5(
            body, kind, name,
            content='events', content_rowid='seq'
        );
        CREATE TRIGGER IF NOT EXISTS events_ai AFTER INSERT ON events BEGIN
            INSERT INTO events_fts(rowid, body, kind, name)
            VALUES (new.seq, new.body, new.kind, new.name);
        END;
        ",
    )
}

fn valid_word(s: &str, what: &str, max: usize) -> Result<(), String> {
    if s.is_empty() || s.chars().count() > max || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
        return Err(format!("memory: {what} must be 1..{max} ascii letters, digits, `.`, `_` or `-`"));
    }
    Ok(())
}

fn sensitive_key(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    matches!(
        k.as_str(),
        "secret"
            | "device_secret"
            | "secret_key"
            | "keycard"
            | "ticket"
            | "link"
            | "token"
            | "bridge_token"
            | "authorization"
            | "password"
            | "private_key"
            | "invite"
    ) || k.ends_with("_secret")
        || k.ends_with("_token")
        || k.ends_with("_keycard")
        || k.ends_with("_ticket")
        || k.ends_with("_password")
}

/// Redact secret-shaped fields and known secret values. This is not memory
/// compression: it removes material the body must never write down at all.
pub fn redact_json(v: &Value, secrets: &[String]) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, x)| {
                    if sensitive_key(k) {
                        (k.clone(), Value::String("<redacted>".into()))
                    } else {
                        (k.clone(), redact_json(x, secrets))
                    }
                })
                .collect(),
        ),
        Value::Array(xs) => Value::Array(xs.iter().map(|x| redact_json(x, secrets)).collect()),
        Value::String(s) => {
            let mut out = s.clone();
            for secret in secrets.iter().filter(|s| s.len() >= 8) {
                if out.contains(secret) {
                    out = out.replace(secret, "<redacted>");
                }
            }
            Value::String(out)
        }
        other => other.clone(),
    }
}

fn hash_row(seq: i64, at: i64, kind: &str, name: &str, session: &str, body: &str, prev: &str) -> String {
    let mut h = blake3::Hasher::new();
    let mut part = |s: &[u8]| {
        h.update(&(s.len() as u64).to_le_bytes());
        h.update(s);
    };
    part(&seq.to_le_bytes());
    part(&at.to_le_bytes());
    part(kind.as_bytes());
    part(name.as_bytes());
    part(session.as_bytes());
    part(body.as_bytes());
    part(prev.as_bytes());
    h.finalize().to_hex().to_string()
}

fn json_of_sql(v: rusqlite::types::Value) -> Value {
    use rusqlite::types::Value as S;
    match v {
        S::Null => Value::Null,
        S::Integer(i) => json!(i),
        S::Real(f) => json!(f),
        S::Text(s) => Value::String(s),
        S::Blob(b) => Value::String(format!("blob:{} bytes", b.len())),
    }
}

fn event_row(seq: i64, at: i64, kind: String, name: String, session: String, body: String) -> Value {
    json!({
        "seq": seq,
        "at": at,
        "kind": kind,
        "name": name,
        "session": session,
        "event": serde_json::from_str::<Value>(&body).unwrap_or(Value::String(body)),
    })
}

impl Memory {
    pub fn open(path: &Path, session: String, secrets: Vec<String>) -> Result<Memory, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("memory dir {}: {e}", dir.display()))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("memory db {}: {e}", path.display()))?;
        init(&conn).map_err(|e| format!("memory schema {}: {e}", path.display()))?;
        Ok(Memory { conn: Mutex::new(conn), session, secrets })
    }

    #[cfg(test)]
    pub fn in_memory(session: String) -> Memory {
        let conn = Connection::open_in_memory().unwrap();
        init(&conn).unwrap();
        Memory { conn: Mutex::new(conn), session, secrets: Vec::new() }
    }

    pub fn session(&self) -> &str {
        &self.session
    }

    /// Append one verbatim event. `kind` is the coarse retrieval class
    /// (`op`, `core`, `note`, `wake`, `beat`, …), `name` the exact op or
    /// event name, and `body` the unextracted JSON payload.
    pub fn append(&self, kind: &str, name: &str, body: Value) -> Result<Value, String> {
        self.append_at(kind, name, body, now_ms())
    }

    pub(crate) fn append_at(&self, kind: &str, name: &str, body: Value, at: i64) -> Result<Value, String> {
        valid_word(kind, "kind", 40)?;
        valid_word(name, "name", 80)?;
        let body = redact_json(&body, &self.secrets);
        let body = serde_json::to_string(&body).map_err(|e| e.to_string())?;
        let mut conn = self.conn.lock().map_err(|_| "memory lock poisoned".to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let (seq, prev) = tx
            .query_row(
                "SELECT COALESCE((SELECT MAX(seq) FROM events), 0) + 1, COALESCE((SELECT hash FROM events ORDER BY seq DESC LIMIT 1), ?1)",
                params![ZERO_HASH],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .map_err(|e| e.to_string())?;
        let hash = hash_row(seq, at, kind, name, &self.session, &body, &prev);
        tx.execute(
            "INSERT INTO events(seq, at, kind, name, session, body, prev, hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![seq, at, kind, name, self.session.as_str(), body.as_str(), prev.as_str(), hash.as_str()],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(json!({"seq": seq, "at": at, "kind": kind, "name": name, "hash": hash}))
    }

    /// Full-text search. This deliberately returns scent — positions,
    /// stamps and snippets — not whole events. `memory_window` resolves a
    /// position into verbatim rows.
    pub fn search(&self, a: &Value) -> Result<Value, String> {
        let q = a
            .get("q")
            .or_else(|| a.get("query"))
            .or_else(|| a.get("text"))
            .and_then(Value::as_str)
            .ok_or("memory_search needs `q` (SQLite FTS5 syntax)")?;
        let limit = a.get("limit").and_then(Value::as_u64).unwrap_or(20).clamp(1, MAX_LIMIT as u64) as usize;
        let mut ps = vec![rusqlite::types::Value::Text(q.to_string())];
        let mut sql = String::from(
            "SELECT e.seq, e.at, e.kind, e.name, snippet(events_fts, 0, '«', '»', '…', 18), bm25(events_fts) \
             FROM events_fts JOIN events e ON e.seq = events_fts.rowid \
             WHERE events_fts MATCH ?1",
        );
        if let Some(kind) = a.get("kind").and_then(Value::as_str) {
            ps.push(kind.to_string().into());
            sql.push_str(&format!(" AND e.kind = ?{}", ps.len()));
        }
        if let Some(name) = a.get("name").and_then(Value::as_str) {
            ps.push(name.to_string().into());
            sql.push_str(&format!(" AND e.name = ?{}", ps.len()));
        }
        if let Some(since) = a.get("since").and_then(Value::as_i64) {
            ps.push(since.into());
            sql.push_str(&format!(" AND e.at >= ?{}", ps.len()));
        }
        if let Some(until) = a.get("until").and_then(Value::as_i64) {
            ps.push(until.into());
            sql.push_str(&format!(" AND e.at <= ?{}", ps.len()));
        }
        sql.push_str(&format!(" ORDER BY bm25(events_fts) LIMIT {}", limit + 1));
        let conn = self.conn.lock().map_err(|_| "memory lock poisoned".to_string())?;
        let mut st = conn.prepare(&sql).map_err(|e| format!("memory_search: {e}"))?;
        let rows = st
            .query_map(params_from_iter(ps.iter()), |r| {
                Ok(json!({
                    "seq": r.get::<_, i64>(0)?,
                    "at": r.get::<_, i64>(1)?,
                    "kind": r.get::<_, String>(2)?,
                    "name": r.get::<_, String>(3)?,
                    "snippet": r.get::<_, String>(4)?,
                    "rank": r.get::<_, f64>(5)?,
                }))
            })
            .map_err(|e| format!("memory_search: {e}"))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| format!("memory_search: {e}"))?;
        let truncated = rows.len() > limit;
        let rows: Vec<_> = rows.into_iter().take(limit).collect();
        Ok(json!({"ok": true, "q": q, "rows": rows, "shown": rows.len(), "truncated": truncated,
                  "hint": "window {seq} reads the verbatim events around a hit"}))
    }

    fn query_rows(&self, a: &Value) -> Result<Value, String> {
        let limit = a.get("limit").and_then(Value::as_u64).unwrap_or(50).clamp(1, MAX_LIMIT as u64) as usize;
        let mut ps: Vec<rusqlite::types::Value> = Vec::new();
        let mut sql = String::from("SELECT seq, at, kind, name, session, body FROM events WHERE 1 = 1");
        for (arg, col) in [("kind", "kind"), ("name", "name"), ("op", "name"), ("session", "session")] {
            if let Some(x) = a.get(arg).and_then(Value::as_str) {
                ps.push(x.to_string().into());
                sql.push_str(&format!(" AND {col} = ?{}", ps.len()));
            }
        }
        if let Some(since) = a.get("since").and_then(Value::as_i64) {
            ps.push(since.into());
            sql.push_str(&format!(" AND at >= ?{}", ps.len()));
        }
        if let Some(until) = a.get("until").and_then(Value::as_i64) {
            ps.push(until.into());
            sql.push_str(&format!(" AND at <= ?{}", ps.len()));
        }
        if let Some(text) = a.get("contains").and_then(Value::as_str) {
            ps.push(text.to_string().into());
            sql.push_str(&format!(" AND instr(body, ?{}) > 0", ps.len()));
        }
        let order = if a.get("order").and_then(Value::as_str) == Some("asc") { "ASC" } else { "DESC" };
        sql.push_str(&format!(" ORDER BY seq {order} LIMIT {}", limit + 1));
        let conn = self.conn.lock().map_err(|_| "memory lock poisoned".to_string())?;
        let mut st = conn.prepare(&sql).map_err(|e| format!("memory_query: {e}"))?;
        let rows = st
            .query_map(params_from_iter(ps.iter()), |r| {
                Ok(event_row(
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .map_err(|e| format!("memory_query: {e}"))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| format!("memory_query: {e}"))?;
        let truncated = rows.len() > limit;
        let rows: Vec<_> = rows.into_iter().take(limit).collect();
        Ok(json!({"ok": true, "rows": rows, "shown": rows.len(), "truncated": truncated}))
    }

    fn query_sql(&self, sql: &str, limit: usize) -> Result<Value, String> {
        let one = sql.trim().trim_end_matches(';').trim();
        let first = one.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
        if first != "select" || one.chars().filter(|c| *c == ';').count() > 0 {
            return Err("memory_query sql: one SELECT statement only".into());
        }
        let conn = self.conn.lock().map_err(|_| "memory lock poisoned".to_string())?;
        let mut st = conn.prepare(one).map_err(|e| format!("memory_query sql: {e}"))?;
        let cols: Vec<String> = st.column_names().into_iter().map(str::to_string).collect();
        let width = cols.len();
        let mut out = Vec::new();
        let mut rows = st.query([]).map_err(|e| format!("memory_query sql: {e}"))?;
        let mut truncated = false;
        while let Some(row) = rows.next().map_err(|e| format!("memory_query sql: {e}"))? {
            if out.len() >= limit {
                truncated = true;
                break;
            }
            let mut r = Vec::with_capacity(width);
            for i in 0..width {
                r.push(json_of_sql(row.get::<_, rusqlite::types::Value>(i).map_err(|e| e.to_string())?));
            }
            out.push(Value::Array(r));
        }
        Ok(json!({"ok": true, "columns": cols, "rows": out, "shown": out.len(), "truncated": truncated}))
    }

    /// Structured access: either one read-only SELECT over `events`, or a
    /// small equality/time-window filter when `sql` is absent.
    pub fn query(&self, a: &Value) -> Result<Value, String> {
        if let Some(sql) = a.get("sql").and_then(Value::as_str) {
            let limit = a.get("limit").and_then(Value::as_u64).unwrap_or(100).clamp(1, MAX_LIMIT as u64) as usize;
            return self.query_sql(sql, limit);
        }
        self.query_rows(a)
    }

    /// Read verbatim events around one sequence position. This is the
    /// second half of closed-loop retrieval: search gives scent, the window
    /// gives the exact record and its neighbours.
    pub fn window(&self, a: &Value) -> Result<Value, String> {
        let seq = a
            .get("seq")
            .or_else(|| a.get("around"))
            .and_then(Value::as_i64)
            .ok_or("memory_window needs `seq`")?;
        let before = a.get("before").and_then(Value::as_i64).unwrap_or(3).clamp(0, 50);
        let after = a.get("after").and_then(Value::as_i64).unwrap_or(3).clamp(0, 50);
        let lo = seq - before;
        let hi = seq + after;
        let conn = self.conn.lock().map_err(|_| "memory lock poisoned".to_string())?;
        let mut st = conn
            .prepare("SELECT seq, at, kind, name, session, body FROM events WHERE seq BETWEEN ?1 AND ?2 ORDER BY seq ASC")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map(params![lo, hi], |r| {
                Ok(event_row(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        Ok(json!({"ok": true, "seq": seq, "before": before, "after": after, "rows": rows, "shown": rows.len()}))
    }

    pub fn status(&self, verify: bool) -> Result<Value, String> {
        let conn = self.conn.lock().map_err(|_| "memory lock poisoned".to_string())?;
        let (events, first, last, first_at, last_at) = conn
            .query_row(
                "SELECT COUNT(*), MIN(seq), MAX(seq), MIN(at), MAX(at) FROM events",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, Option<i64>>(3)?, r.get::<_, Option<i64>>(4)?)),
            )
            .map_err(|e| e.to_string())?;
        let mut st = conn.prepare("SELECT kind, COUNT(*) FROM events GROUP BY kind ORDER BY COUNT(*) DESC, kind").map_err(|e| e.to_string())?;
        let kinds = st
            .query_map([], |r| Ok(json!({"kind": r.get::<_, String>(0)?, "events": r.get::<_, i64>(1)?})))
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        let page_count = conn.query_row("PRAGMA page_count", [], |r| r.get::<_, i64>(0)).unwrap_or(0);
        let page_size = conn.query_row("PRAGMA page_size", [], |r| r.get::<_, i64>(0)).unwrap_or(0);
        let chain = verify.then(|| self.verify_chain_locked(&conn));
        Ok(json!({
            "ok": true, "events": events, "first": first, "last": last,
            "first_at": first_at, "last_at": last_at, "kinds": kinds,
            "session": self.session, "db_bytes": page_count * page_size,
            "chain": chain,
        }))
    }

    fn verify_chain_locked(&self, conn: &Connection) -> Value {
        let mut st = match conn.prepare("SELECT seq, at, kind, name, session, body, prev, hash FROM events ORDER BY seq") {
            Ok(s) => s,
            Err(e) => return json!({"ok": false, "error": e.to_string()}),
        };
        let rows = match st.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
            ))
        }) {
            Ok(r) => r,
            Err(e) => return json!({"ok": false, "error": e.to_string()}),
        };
        let mut prev = ZERO_HASH.to_string();
        let mut checked = 0i64;
        for row in rows {
            let Ok((seq, at, kind, name, session, body, had_prev, hash)) = row else {
                return json!({"ok": false, "error": "row decode failed"});
            };
            if had_prev != prev {
                return json!({"ok": false, "seq": seq, "error": "previous hash mismatch"});
            }
            let want = hash_row(seq, at, &kind, &name, &session, &body, &prev);
            if want != hash {
                return json!({"ok": false, "seq": seq, "error": "hash mismatch"});
            }
            prev = hash;
            checked += 1;
        }
        json!({"ok": true, "checked": checked})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn est_tokens(s: &str) -> usize {
        s.len().div_ceil(4)
    }

    #[test]
    fn verbatim_events_survive_reopen_and_answer_fts_sql_and_window() {
        let dir = std::env::temp_dir().join(format!("bitter-memory-proof-{}", crate::rand_hex(6)));
        let path = dir.join("memory.db");
        let fact = "the blue door combination is 48151623 and it must be quoted exactly";
        let (fact_seq, t0, journal_tokens, journal_bytes);
        {
            let m = Memory::open(&path, "session-one".into(), Vec::new()).unwrap();
            t0 = now_ms() - 10_000;
            for i in 0..12 {
                m.append_at(
                    "beat",
                    if i % 2 == 0 { "work" } else { "leisure" },
                    json!({"type":"beat","text":format!("ordinary beat {i}: notes checked, market swept")}),
                    t0 + i * 1000,
                )
                .unwrap();
            }
            fact_seq = m
                .append_at(
                    "note",
                    "in",
                    json!({"type":"note","direction":"in","from":"@fable","text":fact}),
                    t0 + 12_000,
                )
                .unwrap()["seq"]
                .as_i64()
                .unwrap();
        }

        // A fresh session opens the same body state. It gets no journal and
        // no seeded context: only the three retrieval ops below.
        let m = Memory::open(&path, "session-two".into(), Vec::new()).unwrap();
        let hit = m.search(&json!({"q": "\"48151623\""})).unwrap();
        assert_eq!(hit["rows"][0]["seq"], json!(fact_seq), "{hit}");
        let window = m.window(&json!({"seq": fact_seq, "before": 1, "after": 1})).unwrap();
        let answer = window["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["seq"] == json!(fact_seq))
            .and_then(|r| r["event"]["text"].as_str())
            .unwrap_or("");
        assert_eq!(answer, fact);
        let counts = m
            .query(&json!({"sql": "SELECT kind, COUNT(*) AS n FROM events WHERE at >= 0 GROUP BY kind ORDER BY kind"}))
            .unwrap();
        assert!(counts["rows"].as_array().unwrap().iter().any(|r| r[0] == "beat" && r[1] == 12), "{counts}");
        let beats = m.query(&json!({"kind": "beat", "since": t0, "until": t0 + 12_000, "limit": 20, "order": "asc"})).unwrap();
        assert_eq!(beats["shown"], 12);
        assert!(m.status(true).unwrap()["chain"]["ok"].as_bool().unwrap());

        // Honest context cost: the journal baseline is the whole text of
        // the last two journal files, here twelve ordinary rows plus the
        // fact row in the older file. The log path is the search receipt
        // plus the verbatim window receipt. Bytes are exact; tokens are
        // the conservative bytes/4 estimate used in the devlog.
        let journal_old = (0..12)
            .map(|i| format!("{{\"t\":{},\"kind\":\"beat\",\"text\":\"ordinary beat {}\"}}\n", t0 + i * 1000, i))
            .chain(std::iter::once(format!("{{\"t\":{},\"kind\":\"note\",\"text\":\"{}\"}}\n", t0 + 12_000, fact)))
            .collect::<String>();
        let journal_new = "{\"t\":999,\"kind\":\"beat\",\"text\":\"latest ordinary beat\"}\n";
        let journal = format!("{journal_old}{journal_new}");
        journal_bytes = journal.len();
        journal_tokens = est_tokens(&journal);
        let injected = format!("{}{}", hit, window);
        let memory_bytes = injected.len();
        let memory_tokens = est_tokens(&injected);
        eprintln!(
            "memory-proof recall hit seq={fact_seq}; sql kinds ok; journal baseline {journal_bytes} bytes/~{journal_tokens} tokens; memory ops {memory_bytes} bytes/~{memory_tokens} tokens"
        );
        assert!(answer.contains("48151623"));
    }

    #[test]
    fn secrets_are_redacted_before_the_hash_is_written() {
        let secret = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
        let dir = std::env::temp_dir().join(format!("bitter-memory-redact-{}", crate::rand_hex(6)));
        let m = Memory::open(&dir.join("memory.db"), "s".into(), vec![secret.into()]).unwrap();
        let r = m
            .append(
                "op",
                "recover",
                json!({"args": {"keycard": secret, "nested": [{"ticket": "link.x"}, {"note": secret}]}, "result": {"secret": secret}}),
            )
            .unwrap();
        let w = m.window(&json!({"seq": r["seq"], "before": 0, "after": 0})).unwrap();
        let text = w.to_string();
        assert!(!text.contains(secret), "{text}");
        assert!(text.contains("<redacted>"));
    }
}
