//! Hardened read-only external SQLite mounts (`PRAGMA query_only = ON`,
//! `PRAGMA trusted_schema = OFF`, `SQLITE_DBCONFIG_DEFENSIVE`, per-connection
//! SQLite memory/expression limits, safe pure-function authorizer allowlist,
//! wall-clock deadline, accumulated byte cap, and bounded concurrency).
//!
//! Lets Nina pages safely query local SQLite repos (e.g. `sessions.db`,
//! `keeper.db`, analytics snapshots) without ever risking writes, PRAGMA
//! mutations, ATTACH escapes, unauthorized table reads, memory bombs, or hangs.

use base64::Engine as _;
use rusqlite::config::DbConfig;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::limits::Limit;
use rusqlite::types::{Value as SqlVal, ValueRef};
use rusqlite::{Connection, ErrorCode, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

pub const DEFAULT_RO_MAX_ROWS: usize = 500;
pub const HARD_RO_MAX_ROWS: usize = 100_000;
pub const DEFAULT_RO_TIMEOUT_MS: u64 = 5_000;
pub const HARD_RO_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_RO_MAX_BYTES: usize = 4 * 1024 * 1024;
pub const HARD_RO_MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_SQLITE_CELL_BYTES: usize = 1024 * 1024;
const MIN_SQLITE_LIMIT_LENGTH: usize = 4 * 1024;
const SQLITE_SOFT_HEAP_LIMIT_BYTES: i64 = 64 * 1024 * 1024;
const RO_MAX_CONCURRENT_QUERIES: usize = 8;
const RO_ACQUIRE_TIMEOUT: Duration = Duration::from_millis(250);

fn ro_mount_semaphore() -> &'static Arc<Semaphore> {
    static SEM: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SEM.get_or_init(|| Arc::new(Semaphore::new(RO_MAX_CONCURRENT_QUERIES)))
}

/// Configuration for one mounted read-only external SQLite database.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoMountConfig {
    /// Logical mount name referenced by Nina pages (`mount_query(name, sql, params)`).
    pub name: String,
    /// Path to the existing SQLite file on disk.
    pub path: PathBuf,
    /// Optional table allowlist. When non-empty, ONLY reads from these tables are permitted.
    #[serde(default)]
    pub allowed_tables: Vec<String>,
    /// Maximum rows returned per query (guards memory / VM budget).
    #[serde(default = "default_max_rows")]
    pub max_rows: usize,
    /// Maximum wall-clock execution time in milliseconds (default 5000, hard cap 30000).
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    /// Maximum accumulated serialized result bytes (default 4 MiB, hard cap 8 MiB).
    #[serde(default = "default_max_bytes")]
    pub max_bytes: usize,
}

fn default_max_rows() -> usize {
    DEFAULT_RO_MAX_ROWS
}

fn default_timeout_ms() -> u64 {
    DEFAULT_RO_TIMEOUT_MS
}

fn default_max_bytes() -> usize {
    DEFAULT_RO_MAX_BYTES
}

impl RoMountConfig {
    pub fn new(name: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            name: name.into(),
            path: path.into(),
            allowed_tables: Vec::new(),
            max_rows: default_max_rows(),
            timeout_ms: default_timeout_ms(),
            max_bytes: default_max_bytes(),
        }
    }

    pub fn with_allowed_tables(mut self, tables: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.allowed_tables = tables.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_max_rows(mut self, max_rows: usize) -> Self {
        self.max_rows = max_rows.clamp(1, HARD_RO_MAX_ROWS);
        self
    }

    pub fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = timeout_ms.clamp(1, HARD_RO_TIMEOUT_MS);
        self
    }

    pub fn with_max_bytes(mut self, max_bytes: usize) -> Self {
        self.max_bytes = max_bytes.clamp(1, HARD_RO_MAX_BYTES);
        self
    }
}

/// Strict allowlist of pure scalar, aggregate, window, math, date/time, and JSON
/// read functions built into SQLite (parity with `literate-sqlite-repo`).
fn is_allowed_pure_function(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        // Core scalar
        "abs"
            | "changes"
            | "char"
            | "coalesce"
            | "concat"
            | "concat_ws"
            | "format"
            | "glob"
            | "hex"
            | "ifnull"
            | "iif"
            | "instr"
            | "length"
            | "like"
            | "likelihood"
            | "likely"
            | "lower"
            | "ltrim"
            | "max"
            | "min"
            | "nullif"
            | "octet_length"
            | "printf"
            | "quote"
            | "replace"
            | "round"
            | "rtrim"
            | "sign"
            | "soundex"
            | "substr"
            | "substring"
            | "trim"
            | "typeof"
            | "unhex"
            | "unicode"
            | "unlikely"
            | "upper"
            // Aggregate
            | "avg"
            | "count"
            | "group_concat"
            | "string_agg"
            | "sum"
            | "total"
            // Window
            | "row_number"
            | "rank"
            | "dense_rank"
            | "percent_rank"
            | "cume_dist"
            | "ntile"
            | "lag"
            | "lead"
            | "first_value"
            | "last_value"
            | "nth_value"
            // Math
            | "acos"
            | "acosh"
            | "asin"
            | "asinh"
            | "atan"
            | "atan2"
            | "atanh"
            | "ceil"
            | "ceiling"
            | "cos"
            | "cosh"
            | "degrees"
            | "exp"
            | "floor"
            | "ln"
            | "log"
            | "log10"
            | "log2"
            | "mod"
            | "pi"
            | "pow"
            | "power"
            | "radians"
            | "sin"
            | "sinh"
            | "sqrt"
            | "tan"
            | "tanh"
            | "trunc"
            // Date / time
            | "date"
            | "time"
            | "datetime"
            | "julianday"
            | "unixepoch"
            | "strftime"
            | "timediff"
            // JSON read-only helpers
            | "json"
            | "json_array"
            | "json_array_length"
            | "json_error_position"
            | "json_extract"
            | "json_group_array"
            | "json_group_object"
            | "json_object"
            | "json_pretty"
            | "json_quote"
            | "json_type"
            | "json_valid"
            | "jsonb"
            | "jsonb_array"
            | "jsonb_extract"
            | "jsonb_group_array"
            | "jsonb_group_object"
            | "jsonb_object"
    )
}

fn estimate_cell_bytes(col_name: &str, val: ValueRef<'_>) -> usize {
    let key_bytes = col_name.len() + 5;
    let val_bytes = match val {
        ValueRef::Null => 5,
        ValueRef::Integer(_) => 21,
        ValueRef::Real(_) => 25,
        ValueRef::Text(bytes) => {
            let escapes = bytes
                .iter()
                .filter(|&&b| b == b'"' || b == b'\\' || b < 0x20)
                .count();
            bytes.len() + escapes + 4
        }
        ValueRef::Blob(bytes) => bytes.len().div_ceil(3) * 4 + 4,
    };
    key_bytes + val_bytes
}

fn map_err(name: &str, phase: &str, err: rusqlite::Error) -> String {
    match &err {
        rusqlite::Error::MultipleStatement => {
            format!("ro mount `{name}`: multiple SQL statements are not allowed")
        }
        rusqlite::Error::SqliteFailure(ffi, _) if ffi.code == ErrorCode::OperationInterrupted => {
            format!("ro mount `{name}` timed out (execution deadline exceeded)")
        }
        rusqlite::Error::SqlInputError { error, .. }
            if error.code == ErrorCode::OperationInterrupted =>
        {
            format!("ro mount `{name}` timed out (execution deadline exceeded)")
        }
        rusqlite::Error::SqliteFailure(ffi, _) if ffi.code == ErrorCode::TooBig => {
            format!("ro mount `{name}` exceeded SQLite value/query size budget")
        }
        rusqlite::Error::SqlInputError { error, .. } if error.code == ErrorCode::TooBig => {
            format!("ro mount `{name}` exceeded SQLite value/query size budget")
        }
        other => format!("ro mount `{name}` {phase} failed: {other}"),
    }
}

/// Run a parameterized SELECT query against a hardened read-only SQLite mount.
pub async fn query_ro_mount(
    cfg: RoMountConfig,
    sql: String,
    params: Vec<serde_json::Value>,
) -> Result<Vec<serde_json::Map<String, serde_json::Value>>, String> {
    let permit = tokio::time::timeout(
        RO_ACQUIRE_TIMEOUT,
        Arc::clone(ro_mount_semaphore()).acquire_owned(),
    )
    .await
    .map_err(|_| format!("ro mount `{}` concurrency limit reached", cfg.name))?
    .map_err(|_| format!("ro mount `{}` concurrency limiter closed", cfg.name))?;

    tokio::task::spawn_blocking(move || {
        let _held = permit;
        query_ro_mount_blocking(&cfg, &sql, &params)
    })
    .await
    .map_err(|e| format!("ro_mount task join error: {e}"))?
}

fn query_ro_mount_blocking(
    cfg: &RoMountConfig,
    sql: &str,
    params: &[serde_json::Value],
) -> Result<Vec<serde_json::Map<String, serde_json::Value>>, String> {
    let effective_max_rows = cfg.max_rows.clamp(1, HARD_RO_MAX_ROWS);
    let effective_timeout_ms = cfg.timeout_ms.clamp(1, HARD_RO_TIMEOUT_MS);
    let effective_max_bytes = cfg.max_bytes.clamp(1, HARD_RO_MAX_BYTES);
    let deadline = Instant::now() + Duration::from_millis(effective_timeout_ms);

    let mut conn = Connection::open_with_flags(
        &cfg.path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("open ro mount `{}` ({}): {e}", cfg.name, cfg.path.display()))?;

    conn.busy_timeout(Duration::from_millis(effective_timeout_ms.min(2_000)))
        .map_err(|e| format!("ro mount busy_timeout: {e}"))?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)
        .map_err(|e| format!("ro mount defensive config: {e}"))?;

    // Enforce SQLite engine-level read-only mode, disable trusted_schema, and bound
    // memory BEFORE installing the authorizer (which denies subsequent PRAGMA calls).
    conn.execute_batch(&format!(
        "PRAGMA query_only = ON;
         PRAGMA trusted_schema = OFF;
         PRAGMA cache_size = -2048;
         PRAGMA soft_heap_limit = {SQLITE_SOFT_HEAP_LIMIT_BYTES};"
    ))
    .map_err(|e| format!("ro mount setup pragmas: {e}"))?;

    let sqlite_len_limit = effective_max_bytes
        .clamp(MIN_SQLITE_LIMIT_LENGTH, MAX_SQLITE_CELL_BYTES) as i32;
    conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, sqlite_len_limit)
        .map_err(|e| format!("ro mount limit length: {e}"))?;
    conn.set_limit(Limit::SQLITE_LIMIT_SQL_LENGTH, 64 * 1024)
        .map_err(|e| format!("ro mount limit sql_length: {e}"))?;
    conn.set_limit(Limit::SQLITE_LIMIT_COLUMN, 256)
        .map_err(|e| format!("ro mount limit column: {e}"))?;
    conn.set_limit(Limit::SQLITE_LIMIT_EXPR_DEPTH, 64)
        .map_err(|e| format!("ro mount limit expr_depth: {e}"))?;
    conn.set_limit(Limit::SQLITE_LIMIT_COMPOUND_SELECT, 16)
        .map_err(|e| format!("ro mount limit compound_select: {e}"))?;
    conn.set_limit(Limit::SQLITE_LIMIT_LIKE_PATTERN_LENGTH, 512)
        .map_err(|e| format!("ro mount limit like_pattern: {e}"))?;
    conn.set_limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 256)
        .map_err(|e| format!("ro mount limit variable_number: {e}"))?;
    conn.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)
        .map_err(|e| format!("ro mount limit attached: {e}"))?;

    let allowset: BTreeSet<String> = cfg
        .allowed_tables
        .iter()
        .map(|t| t.to_ascii_lowercase())
        .collect();

    conn.authorizer(Some(move |ctx: AuthContext<'_>| match ctx.action {
        AuthAction::Select => Authorization::Allow,
        AuthAction::Function { function_name } => {
            if is_allowed_pure_function(function_name) {
                Authorization::Allow
            } else {
                Authorization::Deny
            }
        }
        AuthAction::Read { table_name, .. } => {
            let db_ok = ctx
                .database_name
                .is_none_or(|db| db.eq_ignore_ascii_case("main"));
            if db_ok
                && !table_name.is_empty()
                && (allowset.is_empty() || allowset.contains(&table_name.to_ascii_lowercase()))
            {
                Authorization::Allow
            } else {
                Authorization::Deny
            }
        }
        _ => Authorization::Deny,
    }))
    .map_err(|e| format!("ro mount authorizer: {e}"))?;

    conn.progress_handler(1000, Some(move || Instant::now() >= deadline))
        .map_err(|e| format!("ro mount progress_handler: {e}"))?;

    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| map_err(&cfg.name, "prepare", e))?;
    if !stmt.readonly() {
        return Err(format!("ro mount `{}`: statement is not read-only", cfg.name));
    }

    let col_names: Vec<String> = stmt
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect();

    let bound: Vec<SqlVal> = params.iter().map(json_to_sql_val).collect();
    let param_refs: Vec<&dyn rusqlite::ToSql> =
        bound.iter().map(|v| v as &dyn rusqlite::ToSql).collect();

    let mut rows_iter = stmt
        .query(param_refs.as_slice())
        .map_err(|e| map_err(&cfg.name, "query", e))?;

    let mut out = Vec::new();
    let mut accumulated_bytes: usize = 64;
    while let Some(row) = rows_iter
        .next()
        .map_err(|e| map_err(&cfg.name, "step", e))?
    {
        if Instant::now() >= deadline {
            return Err(format!(
                "ro mount `{}` timed out after {}ms",
                cfg.name, effective_timeout_ms
            ));
        }
        if out.len() >= effective_max_rows {
            break;
        }
        accumulated_bytes = accumulated_bytes.saturating_add(4);
        let mut obj = serde_json::Map::with_capacity(col_names.len());
        for (idx, col) in col_names.iter().enumerate() {
            let val_ref = row
                .get_ref(idx)
                .map_err(|e| map_err(&cfg.name, "read cell", e))?;
            let cell_bytes = estimate_cell_bytes(col, val_ref);
            accumulated_bytes = accumulated_bytes.saturating_add(cell_bytes);
            if accumulated_bytes > effective_max_bytes {
                return Err(format!(
                    "ro mount `{}` exceeded result byte budget ({effective_max_bytes} bytes)",
                    cfg.name
                ));
            }
            let val = match val_ref {
                ValueRef::Null => serde_json::Value::Null,
                ValueRef::Integer(i) => serde_json::Value::Number(i.into()),
                ValueRef::Real(f) => serde_json::Number::from_f64(f)
                    .map(serde_json::Value::Number)
                    .unwrap_or(serde_json::Value::Null),
                ValueRef::Text(bytes) => {
                    serde_json::Value::String(String::from_utf8_lossy(bytes).into_owned())
                }
                ValueRef::Blob(bytes) => serde_json::Value::String(
                    base64::engine::general_purpose::STANDARD.encode(bytes),
                ),
            };
            obj.insert(col.clone(), val);
        }
        out.push(obj);
    }

    Ok(out)
}

fn json_to_sql_val(v: &serde_json::Value) -> SqlVal {
    match v {
        serde_json::Value::Null => SqlVal::Null,
        serde_json::Value::Bool(b) => SqlVal::Integer(if *b { 1 } else { 0 }),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                SqlVal::Integer(i)
            } else if let Some(f) = n.as_f64() {
                SqlVal::Real(f)
            } else {
                SqlVal::Text(n.to_string())
            }
        }
        serde_json::Value::String(s) => SqlVal::Text(s.clone()),
        other => SqlVal::Text(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn ro_mount_reads_allowlisted_table_and_blocks_writes_and_unlisted_tables() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("repo.sqlite");
        {
            let c = Connection::open(&db_path).unwrap();
            c.execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
                 CREATE TABLE secrets (id INTEGER PRIMARY KEY, token TEXT NOT NULL);
                 INSERT INTO items (name) VALUES ('alpha'), ('beta');
                 INSERT INTO secrets (token) VALUES ('top-secret');",
            )
            .unwrap();
        }

        let cfg = RoMountConfig::new("repo", &db_path).with_allowed_tables(["items"]);

        let rows = query_ro_mount(
            cfg.clone(),
            "SELECT id, name FROM items WHERE name = ?".into(),
            vec![serde_json::json!("beta")],
        )
        .await
        .expect("allowed select succeeds");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["name"], serde_json::json!("beta"));

        // Unlisted table denied by authorizer.
        let denied_tbl = query_ro_mount(
            cfg.clone(),
            "SELECT token FROM secrets".into(),
            vec![],
        )
        .await;
        assert!(denied_tbl.is_err(), "unlisted table must be denied");

        // Writes denied by authorizer + query_only.
        let denied_write = query_ro_mount(
            cfg.clone(),
            "INSERT INTO items (name) VALUES ('hack')".into(),
            vec![],
        )
        .await;
        assert!(denied_write.is_err(), "write must be denied");

        // PRAGMA denied by authorizer.
        let denied_pragma = query_ro_mount(
            cfg.clone(),
            "PRAGMA query_only = OFF".into(),
            vec![],
        )
        .await;
        assert!(denied_pragma.is_err(), "pragma must be denied");

        // Unsafe / unallowlisted functions denied.
        assert!(
            query_ro_mount(cfg.clone(), "SELECT zeroblob(10000000)".into(), vec![])
                .await
                .is_err(),
            "zeroblob must be denied"
        );
        assert!(
            query_ro_mount(cfg.clone(), "SELECT sqlite_version()".into(), vec![])
                .await
                .is_err(),
            "non-allowlisted function must be denied"
        );
    }

    #[tokio::test]
    async fn ro_mount_enforces_deadline_and_byte_budget() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("heavy.sqlite");
        {
            let c = Connection::open(&db_path).unwrap();
            c.execute_batch("CREATE TABLE nums (n INTEGER, body TEXT);")
                .unwrap();
            let mut stmt = c.prepare("INSERT INTO nums VALUES (?1, ?2)").unwrap();
            let pad = "X".repeat(2_000);
            for i in 0..200 {
                stmt.execute((i, &pad)).unwrap();
            }
        }

        // Byte budget blocks accumulated payload before allocation explodes.
        let tight_bytes = RoMountConfig::new("heavy", &db_path)
            .with_allowed_tables(["nums"])
            .with_max_bytes(4_096);
        let err = query_ro_mount(tight_bytes, "SELECT n, body FROM nums".into(), vec![])
            .await
            .expect_err("byte budget must reject oversized result");
        assert!(
            err.contains("byte budget") || err.contains("size budget"),
            "unexpected err: {err}"
        );

        // Exponential replace() allocation bomb is stopped inside SQLite by SQLITE_LIMIT_LENGTH.
        let bomb = RoMountConfig::new("heavy", &db_path)
            .with_allowed_tables(["nums"])
            .with_max_bytes(8_192);
        let bomb_err = query_ro_mount(
            bomb,
            "SELECT replace(replace(replace('aaaaaaaaaa', 'a', 'bbbbbbbbbb'), 'b', 'cccccccccc'), 'c', 'dddddddddd')".into(),
            vec![],
        )
        .await
        .expect_err("replace allocation bomb must be stopped by SQLITE_LIMIT_LENGTH");
        assert!(
            bomb_err.contains("size budget") || bomb_err.contains("too big"),
            "unexpected bomb err: {bomb_err}"
        );

        // Wall-clock deadline preempts runaway cross-join query.
        let tight_time = RoMountConfig::new("heavy", &db_path)
            .with_allowed_tables(["nums"])
            .with_timeout_ms(20);
        let timeout_err = query_ro_mount(
            tight_time,
            "SELECT count(*) FROM nums a, nums b, nums c, nums d".into(),
            vec![],
        )
        .await
        .expect_err("runaway cross-join must time out");
        assert!(
            timeout_err.contains("timed out") || timeout_err.contains("deadline"),
            "unexpected timeout err: {timeout_err}"
        );
    }
}
