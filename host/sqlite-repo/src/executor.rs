//! Defense-in-depth WAL-safe read-only SQLite executor.
//!
//! Layers enforced on every query:
//! 1. Logical mount lookup (`mounts.toml`) — raw paths never enter here.
//! 2. `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX | SQLITE_OPEN_URI` (`?mode=ro`),
//!    WAL-safe (concurrent writers never lock out and live committed WAL frames are visible).
//! 3. `PRAGMA busy_timeout = 2000`, `SQLITE_DBCONFIG_DEFENSIVE = true`,
//!    `PRAGMA query_only = ON`, `PRAGMA trusted_schema = OFF`.
//! 4. SQLite Authorizer installed AFTER setup pragmas: whitelists ONLY `Select`,
//!    `Read` against `main` + the mount's `tables` allowlist, and a strict allowlist
//!    of pure scalar/aggregate/date/json functions. Unconditionally DENIES `Attach`,
//!    `Detach`, `Pragma`, `Insert`/`Update`/`Delete`, `Create`/`Drop`, `load_extension`,
//!    and every non-whitelisted action.
//! 5. Single-statement check (`prepare` rejects multiple statements) + `stmt.readonly()`.
//! 6. Hard `progress_handler` wall-clock timeout + hard `max_rows` cap.
//! 7. Strictly positional parameterized queries (`$1, $2` / `?1, ?2`).

use crate::mounts::{MountEntry, HARD_MAX_BYTES, HARD_MAX_FILES};
use crate::SqliteRepoError;
use data_encoding::BASE64;
use rusqlite::config::DbConfig;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::limits::Limit;
use rusqlite::types::{Value as SqliteValue, ValueRef};
use rusqlite::{Connection, ErrorCode, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

/// Maximum single string/blob value SQLite may construct inside one query (1 MiB).
const MAX_SQLITE_CELL_BYTES: usize = 1024 * 1024;
/// Minimum `SQLITE_LIMIT_LENGTH` so small test byte caps still allow statement prep.
const MIN_SQLITE_LIMIT_LENGTH: usize = 4 * 1024;
/// Process-wide SQLite soft heap advisory limit (64 MiB).
const SQLITE_SOFT_HEAP_LIMIT_BYTES: i64 = 64 * 1024 * 1024;
/// Maximum SQL statement text length (64 KiB).
const MAX_SQL_TEXT_LEN: i32 = 64 * 1024;

/// Virtual column prepended on glob-backed multi-DB mounts.
pub const VIRTUAL_DB_FILE_COL: &str = "_db_file";

/// Typed query parameter supplied separately from SQL text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SqlParam {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Blob(BlobEnvelope),
}

/// Explicit base64 envelope for binary blob parameters and result cells in JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobEnvelope {
    #[serde(rename = "$blob_b64")]
    pub blob_b64: String,
}

impl SqlParam {
    pub fn blob(bytes: impl AsRef<[u8]>) -> Self {
        Self::Blob(BlobEnvelope {
            blob_b64: BASE64.encode(bytes.as_ref()),
        })
    }

    fn to_rusqlite(&self) -> Result<SqliteValue, SqliteRepoError> {
        match self {
            SqlParam::Null => Ok(SqliteValue::Null),
            SqlParam::Bool(b) => Ok(SqliteValue::Integer(if *b { 1 } else { 0 })),
            SqlParam::Int(i) => Ok(SqliteValue::Integer(*i)),
            SqlParam::Float(f) => {
                if !f.is_finite() {
                    return Err(SqliteRepoError::InvalidQuery(
                        "non-finite float parameter is not allowed".into(),
                    ));
                }
                Ok(SqliteValue::Real(*f))
            }
            SqlParam::Text(s) => Ok(SqliteValue::Text(s.clone())),
            SqlParam::Blob(env) => {
                let raw = BASE64.decode(env.blob_b64.trim().as_bytes()).map_err(|e| {
                    SqliteRepoError::InvalidQuery(format!("invalid base64 blob param: {e}"))
                })?;
                Ok(SqliteValue::Blob(raw))
            }
        }
    }
}

/// Typed cell value returned from a SQLite query.
///
/// Preserves SQLite's exact 5 storage classes (`Null`, `Integer`, `Real`,
/// `Text`, `Blob`) in Rust while serializing cleanly to JSON (blobs encode as
/// `{"$blob_b64": "..."}`).
#[derive(Clone, Debug, PartialEq)]
pub enum SqlValue {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl SqlValue {
    pub fn type_name(&self) -> &'static str {
        match self {
            SqlValue::Null => "null",
            SqlValue::Integer(_) => "integer",
            SqlValue::Real(_) => "real",
            SqlValue::Text(_) => "text",
            SqlValue::Blob(_) => "blob",
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            SqlValue::Integer(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            SqlValue::Real(v) => Some(*v),
            SqlValue::Integer(v) => Some(*v as f64),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            SqlValue::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_blob(&self) -> Option<&[u8]> {
        match self {
            SqlValue::Blob(b) => Some(b.as_slice()),
            _ => None,
        }
    }
}

impl Serialize for SqlValue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            SqlValue::Null => serializer.serialize_unit(),
            SqlValue::Integer(i) => serializer.serialize_i64(*i),
            SqlValue::Real(f) => serializer.serialize_f64(*f),
            SqlValue::Text(s) => serializer.serialize_str(s),
            SqlValue::Blob(b) => BlobEnvelope {
                blob_b64: BASE64.encode(b),
            }
            .serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for SqlValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(deserializer)?;
        match v {
            serde_json::Value::Null => Ok(SqlValue::Null),
            serde_json::Value::Bool(b) => Ok(SqlValue::Integer(if b { 1 } else { 0 })),
            serde_json::Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Ok(SqlValue::Integer(i))
                } else if let Some(f) = n.as_f64() {
                    Ok(SqlValue::Real(f))
                } else {
                    Err(serde::de::Error::custom("number out of range"))
                }
            }
            serde_json::Value::String(s) => Ok(SqlValue::Text(s)),
            serde_json::Value::Object(map) => {
                if map.len() == 1 {
                    if let Some(serde_json::Value::String(b64)) = map.get("$blob_b64") {
                        let bytes = BASE64
                            .decode(b64.trim().as_bytes())
                            .map_err(serde::de::Error::custom)?;
                        return Ok(SqlValue::Blob(bytes));
                    }
                }
                Err(serde::de::Error::custom("unexpected object in SqlValue"))
            }
            serde_json::Value::Array(_) => Err(serde::de::Error::custom("unexpected array in SqlValue")),
        }
    }
}

impl From<SqliteValue> for SqlValue {
    fn from(v: SqliteValue) -> Self {
        match v {
            SqliteValue::Null => SqlValue::Null,
            SqliteValue::Integer(i) => SqlValue::Integer(i),
            SqliteValue::Real(f) => SqlValue::Real(f),
            SqliteValue::Text(s) => SqlValue::Text(s),
            SqliteValue::Blob(b) => SqlValue::Blob(b),
        }
    }
}

/// Optional per-request overrides (may only narrow the mount's configured limits).
#[derive(Clone, Debug, Default)]
pub struct QueryOptions {
    pub max_rows: Option<usize>,
    pub max_bytes: Option<usize>,
    pub max_files: Option<usize>,
    pub timeout_ms: Option<u64>,
}

/// Structured query output returned by the executor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QueryResult {
    pub mount: String,
    pub columns: Vec<String>,
    pub column_types: Vec<String>,
    pub rows: Vec<Vec<SqlValue>>,
    pub truncated: bool,
    pub files_scanned: usize,
    pub elapsed_ms: u64,
}

/// Strict allowlist of pure scalar, aggregate, window, math, date/time, and JSON
/// read functions built into SQLite.
///
/// Explicitly excludes `load_extension`, `sqlite_load_extension`, `readfile`,
/// `writefile`, `edit`, `fts3_tokenizer`, `sqlite_compileoption_*`, `zeroblob`,
/// and any non-whitelisted extension function.
pub fn is_allowed_pure_function(name: &str) -> bool {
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

/// Format an OS path into a SQLite `file:` URI with `?mode=ro` (percent-encoding `?`, `#`, `%`).
fn sqlite_ro_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut encoded = String::with_capacity(raw.len() + 16);
    encoded.push_str("file:");
    for b in raw.bytes() {
        match b {
            b'%' => encoded.push_str("%25"),
            b'?' => encoded.push_str("%3F"),
            b'#' => encoded.push_str("%23"),
            _ => encoded.push(b as char),
        }
    }
    encoded.push_str("?mode=ro");
    encoded
}

fn open_hardened_ro(
    path: &Path,
    allowed_tables: BTreeSet<String>,
    effective_max_bytes: usize,
    deadline: Instant,
) -> Result<Connection, SqliteRepoError> {
    let uri = sqlite_ro_uri(path);
    let flags =
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI;
    let mut conn = Connection::open_with_flags(&uri, flags).map_err(map_rusqlite_err)?;

    conn.busy_timeout(Duration::from_millis(2000))
        .map_err(map_rusqlite_err)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)
        .map_err(map_rusqlite_err)?;
    conn.execute_batch(&format!(
        "PRAGMA query_only = ON;
         PRAGMA trusted_schema = OFF;
         PRAGMA cache_size = -2048;
         PRAGMA soft_heap_limit = {SQLITE_SOFT_HEAP_LIMIT_BYTES};"
    ))
    .map_err(map_rusqlite_err)?;

    // Bound per-connection SQLite allocations & expression complexity so a single
    // VM instruction (e.g. giant printf/replace/group_concat) cannot allocate unbounded RAM.
    let sqlite_len_limit = effective_max_bytes
        .clamp(MIN_SQLITE_LIMIT_LENGTH, MAX_SQLITE_CELL_BYTES) as i32;
    conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, sqlite_len_limit)
        .map_err(map_rusqlite_err)?;
    conn.set_limit(Limit::SQLITE_LIMIT_SQL_LENGTH, MAX_SQL_TEXT_LEN)
        .map_err(map_rusqlite_err)?;
    conn.set_limit(Limit::SQLITE_LIMIT_COLUMN, 256)
        .map_err(map_rusqlite_err)?;
    conn.set_limit(Limit::SQLITE_LIMIT_EXPR_DEPTH, 64)
        .map_err(map_rusqlite_err)?;
    conn.set_limit(Limit::SQLITE_LIMIT_COMPOUND_SELECT, 16)
        .map_err(map_rusqlite_err)?;
    conn.set_limit(Limit::SQLITE_LIMIT_LIKE_PATTERN_LENGTH, 512)
        .map_err(map_rusqlite_err)?;
    conn.set_limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 256)
        .map_err(map_rusqlite_err)?;
    conn.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)
        .map_err(map_rusqlite_err)?;

    // Install authorizer AFTER setup pragmas so every caller statement has PRAGMA denied.
    conn.authorizer(Some(move |ctx: AuthContext<'_>| -> Authorization {
        match ctx.action {
            AuthAction::Select => Authorization::Allow,
            AuthAction::Read { table_name, .. } => {
                let db_ok = ctx
                    .database_name
                    .is_none_or(|db| db.eq_ignore_ascii_case("main"));
                if db_ok
                    && !table_name.is_empty()
                    && allowed_tables.contains(&table_name.to_ascii_lowercase())
                {
                    Authorization::Allow
                } else {
                    Authorization::Deny
                }
            }
            AuthAction::Function { function_name } => {
                if is_allowed_pure_function(function_name) {
                    Authorization::Allow
                } else {
                    Authorization::Deny
                }
            }
            // Unconditionally deny Attach, Detach, Pragma, Insert, Update, Delete,
            // Create*, Drop*, AlterTable, Transaction, Savepoint, Reindex, Analyze,
            // CreateVtable, DropVtable, Recursive, Unknown.
            _ => Authorization::Deny,
        }
    }))
    .map_err(map_rusqlite_err)?;

    // Enforce wall-clock deadline via progress handler (checked every 1,000 VM ops).
    conn.progress_handler(1000, Some(move || Instant::now() >= deadline))
        .map_err(map_rusqlite_err)?;

    Ok(conn)
}

fn estimate_value_ref_wire_bytes(val: ValueRef<'_>) -> usize {
    match val {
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
        ValueRef::Blob(bytes) => 20 + bytes.len().div_ceil(3) * 4,
    }
}

fn value_ref_to_sql_value(val: ValueRef<'_>) -> SqlValue {
    match val {
        ValueRef::Null => SqlValue::Null,
        ValueRef::Integer(i) => SqlValue::Integer(i),
        ValueRef::Real(f) => SqlValue::Real(f),
        ValueRef::Text(bytes) => SqlValue::Text(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => SqlValue::Blob(bytes.to_vec()),
    }
}

fn map_rusqlite_err(err: rusqlite::Error) -> SqliteRepoError {
    match &err {
        rusqlite::Error::MultipleStatement => {
            SqliteRepoError::AuthorizerDenied("multiple SQL statements are not allowed".into())
        }
        rusqlite::Error::SqlInputError { error, msg, .. } => match error.code {
            ErrorCode::AuthorizationForStatementDenied => {
                SqliteRepoError::AuthorizerDenied(msg.clone())
            }
            ErrorCode::OperationInterrupted => {
                SqliteRepoError::Timeout("query exceeded wall-clock timeout".into())
            }
            ErrorCode::TooBig => {
                SqliteRepoError::ByteBudgetExceeded(format!("SQLite value/query limit exceeded: {msg}"))
            }
            ErrorCode::ReadOnly => SqliteRepoError::AuthorizerDenied(msg.clone()),
            _ if msg.to_ascii_lowercase().contains("not authorized") => {
                SqliteRepoError::AuthorizerDenied(msg.clone())
            }
            _ => SqliteRepoError::Sqlite(err.to_string()),
        },
        rusqlite::Error::SqliteFailure(ffi_err, msg) => match ffi_err.code {
            ErrorCode::AuthorizationForStatementDenied => SqliteRepoError::AuthorizerDenied(
                msg.clone()
                    .unwrap_or_else(|| "statement denied by SQLite authorizer".into()),
            ),
            ErrorCode::OperationInterrupted => {
                SqliteRepoError::Timeout("query exceeded wall-clock timeout".into())
            }
            ErrorCode::TooBig => SqliteRepoError::ByteBudgetExceeded(
                msg.clone()
                    .unwrap_or_else(|| "SQLite value/query size limit exceeded".into()),
            ),
            ErrorCode::ReadOnly => SqliteRepoError::AuthorizerDenied(
                msg.clone()
                    .unwrap_or_else(|| "write attempted on read-only database".into()),
            ),
            _ if msg
                .as_deref()
                .is_some_and(|m| m.to_ascii_lowercase().contains("not authorized")) =>
            {
                SqliteRepoError::AuthorizerDenied(msg.clone().unwrap_or_default())
            }
            _ => SqliteRepoError::Sqlite(err.to_string()),
        },
        _ => SqliteRepoError::Sqlite(err.to_string()),
    }
}

fn infer_column_types(num_cols: usize, rows: &[Vec<SqlValue>]) -> Vec<String> {
    let mut types = vec!["null".to_string(); num_cols];
    for row in rows {
        for (i, val) in row.iter().enumerate() {
            if i >= num_cols {
                break;
            }
            let t = val.type_name();
            if t == "null" {
                continue;
            }
            if types[i] == "null" {
                types[i] = t.to_string();
            } else if types[i] != t {
                types[i] = "mixed".to_string();
            }
        }
    }
    types
}

/// Execute a parameterized read-only SQL query against a validated mount.
pub fn execute_query(
    mount: &MountEntry,
    sql: &str,
    params: &[SqlParam],
    options: &QueryOptions,
) -> Result<QueryResult, SqliteRepoError> {
    let sql_trimmed = sql.trim();
    if sql_trimmed.is_empty() {
        return Err(SqliteRepoError::InvalidQuery("SQL query must not be empty".into()));
    }

    let effective_max_rows = options
        .max_rows
        .map(|n| n.max(1).min(mount.max_rows))
        .unwrap_or(mount.max_rows);
    let effective_max_bytes = options
        .max_bytes
        .map(|b| b.max(1).min(mount.max_bytes))
        .unwrap_or(mount.max_bytes)
        .min(HARD_MAX_BYTES);
    let effective_max_files = options
        .max_files
        .map(|f| f.max(1).min(mount.max_files))
        .unwrap_or(mount.max_files)
        .min(HARD_MAX_FILES);
    let effective_timeout_ms = options
        .timeout_ms
        .map(|ms| ms.max(1).min(mount.timeout_ms))
        .unwrap_or(mount.timeout_ms);

    let bound_params: Vec<SqliteValue> = params
        .iter()
        .map(SqlParam::to_rusqlite)
        .collect::<Result<_, _>>()?;

    // Start the query deadline BEFORE glob enumeration so filesystem work is charged
    // against the same wall-clock and file-count budgets.
    let started = Instant::now();
    let deadline = started + Duration::from_millis(effective_timeout_ms);
    let files = mount.resolve_files_with_budget(effective_max_files, deadline)?;
    let is_glob = mount.is_glob();

    let mut columns: Vec<String> = Vec::new();
    let mut all_rows: Vec<Vec<SqlValue>> = Vec::new();
    let mut accumulated_bytes: usize = 128 + mount.id.len();
    let mut truncated = false;
    let mut files_scanned = 0usize;

    for file in &files {
        if Instant::now() >= deadline {
            return Err(SqliteRepoError::Timeout(format!(
                "query exceeded {effective_timeout_ms}ms timeout"
            )));
        }

        let conn = open_hardened_ro(
            &file.path,
            mount.allowed_tables.clone(),
            effective_max_bytes,
            deadline,
        )?;
        let mut stmt = conn.prepare(sql_trimmed).map_err(map_rusqlite_err)?;
        if !stmt.readonly() {
            return Err(SqliteRepoError::AuthorizerDenied(
                "statement is not read-only".into(),
            ));
        }

        let stmt_cols: Vec<String> = stmt.column_names().into_iter().map(str::to_string).collect();
        let expected_cols: Vec<String> = if is_glob {
            let mut c = Vec::with_capacity(stmt_cols.len() + 1);
            c.push(VIRTUAL_DB_FILE_COL.to_string());
            c.extend(stmt_cols.iter().cloned());
            c
        } else {
            stmt_cols.clone()
        };

        if columns.is_empty() {
            let col_bytes: usize = expected_cols.iter().map(|c| c.len() + 4).sum();
            accumulated_bytes = accumulated_bytes.saturating_add(col_bytes);
            if accumulated_bytes > effective_max_bytes {
                return Err(SqliteRepoError::ByteBudgetExceeded(format!(
                    "query result metadata exceeds {effective_max_bytes} byte budget"
                )));
            }
            columns = expected_cols;
        } else if columns != expected_cols {
            return Err(SqliteRepoError::InvalidQuery(format!(
                "glob mount {:?} returned inconsistent columns across files",
                mount.id
            )));
        }

        let raw_col_count = stmt.column_count();
        let mut rows = stmt
            .query(rusqlite::params_from_iter(bound_params.iter()))
            .map_err(map_rusqlite_err)?;

        files_scanned += 1;

        while let Some(row) = rows.next().map_err(map_rusqlite_err)? {
            if Instant::now() >= deadline {
                return Err(SqliteRepoError::Timeout(format!(
                    "query exceeded {effective_timeout_ms}ms timeout"
                )));
            }
            if all_rows.len() >= effective_max_rows {
                truncated = true;
                break;
            }
            let mut out_row = Vec::with_capacity(raw_col_count + usize::from(is_glob));
            accumulated_bytes = accumulated_bytes.saturating_add(4); // row framing
            if is_glob {
                let id_bytes = file.file_id.len() + 4;
                accumulated_bytes = accumulated_bytes.saturating_add(id_bytes);
                if accumulated_bytes > effective_max_bytes {
                    return Err(SqliteRepoError::ByteBudgetExceeded(format!(
                        "query result exceeded {effective_max_bytes} byte budget"
                    )));
                }
                out_row.push(SqlValue::Text(file.file_id.clone()));
            }
            for i in 0..raw_col_count {
                // Inspect borrowed cell length BEFORE copying into Rust heap.
                let cell_ref = row.get_ref(i).map_err(map_rusqlite_err)?;
                let cell_bytes = estimate_value_ref_wire_bytes(cell_ref);
                accumulated_bytes = accumulated_bytes.saturating_add(cell_bytes);
                if accumulated_bytes > effective_max_bytes {
                    return Err(SqliteRepoError::ByteBudgetExceeded(format!(
                        "query result exceeded {effective_max_bytes} byte budget"
                    )));
                }
                out_row.push(value_ref_to_sql_value(cell_ref));
            }
            all_rows.push(out_row);
        }

        if truncated {
            break;
        }
    }

    let column_types = infer_column_types(columns.len(), &all_rows);
    Ok(QueryResult {
        mount: mount.id.clone(),
        columns,
        column_types,
        rows: all_rows,
        truncated,
        files_scanned,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}
