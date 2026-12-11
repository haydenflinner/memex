//! SQLite schema (WAL + FTS5 + relational graph tables) for `literate-code-graph`.

use crate::types::SCHEMA_VERSION;
use rusqlite::{Connection, Result};

const DDL: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -32000;

CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS files (
    path      TEXT PRIMARY KEY,
    lang      TEXT NOT NULL,
    subsystem TEXT NOT NULL,
    loc       INTEGER NOT NULL,
    mtime     INTEGER NOT NULL,
    size      INTEGER NOT NULL,
    sha256    TEXT NOT NULL,
    summary   TEXT NOT NULL DEFAULT '',
    headings  TEXT NOT NULL DEFAULT '',
    is_corpus INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_files_lang ON files(lang);
CREATE INDEX IF NOT EXISTS idx_files_subsystem ON files(subsystem);

CREATE TABLE IF NOT EXISTS symbols (
    id        TEXT PRIMARY KEY,
    file_path TEXT NOT NULL,
    name      TEXT NOT NULL,
    kind      TEXT NOT NULL,
    line      INTEGER NOT NULL,
    signature TEXT NOT NULL,
    doc       TEXT NOT NULL,
    lang      TEXT NOT NULL,
    is_pub    INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_symbols_file ON symbols(file_path);
CREATE INDEX IF NOT EXISTS idx_symbols_name ON symbols(name);
CREATE INDEX IF NOT EXISTS idx_symbols_name_nocase ON symbols(name COLLATE NOCASE);
CREATE INDEX IF NOT EXISTS idx_symbols_kind ON symbols(kind);
CREATE INDEX IF NOT EXISTS idx_symbols_lang ON symbols(lang);

CREATE TABLE IF NOT EXISTS edges (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    src_type  TEXT NOT NULL,
    src_id    TEXT NOT NULL,
    dst_type  TEXT NOT NULL,
    dst_id    TEXT NOT NULL,
    edge_kind TEXT NOT NULL,
    file_path TEXT NOT NULL,
    line      INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_edges_src ON edges(src_id);
CREATE INDEX IF NOT EXISTS idx_edges_dst ON edges(dst_id);
CREATE INDEX IF NOT EXISTS idx_edges_kind ON edges(edge_kind);
CREATE INDEX IF NOT EXISTS idx_edges_file ON edges(file_path);

CREATE TABLE IF NOT EXISTS spec_rules (
    rule_id   TEXT PRIMARY KEY,
    file_path TEXT NOT NULL,
    line      INTEGER NOT NULL,
    title     TEXT NOT NULL,
    level     TEXT NOT NULL DEFAULT '',
    chapter   TEXT NOT NULL DEFAULT ''
);

CREATE INDEX IF NOT EXISTS idx_spec_rules_file ON spec_rules(file_path);
CREATE INDEX IF NOT EXISTS idx_spec_rules_chapter ON spec_rules(chapter);

CREATE VIRTUAL TABLE IF NOT EXISTS fts_symbols USING fts5(
    symbol_id UNINDEXED,
    name,
    tokens,
    signature,
    doc,
    file_path,
    subsystem,
    lang UNINDEXED,
    kind UNINDEXED,
    tokenize = "unicode61 tokenchars '_.-'"
);

CREATE VIRTUAL TABLE IF NOT EXISTS fts_files USING fts5(
    path,
    subsystem,
    lang UNINDEXED,
    headings,
    summary,
    symbols_text,
    tokenize = "unicode61 tokenchars '_.-/'"
);

CREATE TABLE IF NOT EXISTS file_vecs (
    path       TEXT PRIMARY KEY,
    dim        INTEGER NOT NULL,
    source     TEXT NOT NULL,
    norm       REAL NOT NULL,
    vec        BLOB NOT NULL,
    x2d        REAL NOT NULL DEFAULT 0.0,
    y2d        REAL NOT NULL DEFAULT 0.0,
    cluster_id INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS spec_vecs (
    rule_id TEXT PRIMARY KEY,
    dim     INTEGER NOT NULL,
    norm    REAL NOT NULL,
    vec     BLOB NOT NULL
);

CREATE TABLE IF NOT EXISTS vector_clusters (
    cluster_id         INTEGER PRIMARY KEY,
    label              TEXT NOT NULL,
    dominant_subsystem TEXT NOT NULL,
    primary_lang       TEXT NOT NULL,
    files              INTEGER NOT NULL,
    loc                INTEGER NOT NULL,
    cx                 REAL NOT NULL,
    cy                 REAL NOT NULL,
    top_files          TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS idf_terms (
    term TEXT PRIMARY KEY,
    idf  REAL NOT NULL
);
"#;

pub fn init_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(DDL)?;
    // Seamless migration for existing v1 DBs: add `is_corpus` column if missing.
    let has_is_corpus: bool = conn
        .prepare("PRAGMA table_info(files)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .flatten()
        .any(|col| col == "is_corpus");
    if !has_is_corpus {
        conn.execute(
            "ALTER TABLE files ADD COLUMN is_corpus INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    let existing: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_version'",
            [],
            |r| r.get(0),
        )
        .ok();
    if existing.as_deref() != Some(SCHEMA_VERSION) {
        conn.execute(
            "INSERT INTO meta (key, value) VALUES ('schema_version', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [SCHEMA_VERSION],
        )?;
    }
    Ok(())
}

/// Reset all indexed data (used by full `extract`).
pub fn clear_all(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM fts_symbols;
         DELETE FROM fts_files;
         DELETE FROM file_vecs;
         DELETE FROM spec_vecs;
         DELETE FROM vector_clusters;
         DELETE FROM idf_terms;
         DELETE FROM edges;
         DELETE FROM symbols;
         DELETE FROM spec_rules;
         DELETE FROM files;",
    )
}

/// Split camelCase, PascalCase, snake_case, kebab-case, and `::` paths into searchable words.
pub fn tokenize_identifier(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    let mut prev_lower = false;
    for ch in input.chars() {
        if ch == '_' || ch == '-' || ch == ':' || ch == '/' || ch == '.' {
            out.push(' ');
            prev_lower = false;
        } else if ch.is_uppercase() {
            if prev_lower {
                out.push(' ');
            }
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_lower = false;
        } else {
            out.push(ch);
            prev_lower = ch.is_lowercase();
        }
    }
    out
}
