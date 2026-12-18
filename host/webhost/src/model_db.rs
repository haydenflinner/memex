//! Native drivers for separate application and operational pools.
pub(crate) mod operations;
use literate_seal::keycard;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Connection, AssertSqlSafe, Column, Row, TypeInfo, ValueRef};
use sqlx::types::{BigDecimal, Json, Uuid};
use time::{OffsetDateTime, PrimitiveDateTime, format_description::well_known::Rfc3339};

type Error = Box<dyn std::error::Error + Send + Sync>;
type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Clone)]
enum Pool {
    Lite(sqlx::SqlitePool),
    Pg(sqlx::PgPool),
    My(sqlx::MySqlPool),
}

#[derive(Clone)]
pub(crate) struct ModelDb {
    pool: Pool,
    pub dialect: &'static str,
}

// r[impl orm.native-drivers] r[impl orm.native-types]
// String payloads preserve decimal precision, full-width keys and IEEE sentinels.
#[derive(Deserialize)]
pub(crate) struct SqlParam {
    kind: String,
    value: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Statement {
    sql: String,
    args: Vec<SqlParam>,
    // r[impl orm.result-mode]
    returns_rows: bool,
    #[serde(skip)]
    if_changed: bool,
    outside: bool,
    savepoint: Option<Vec<Statement>>,
    recover: bool,
    // For an eager load the compiler splits at the IN-list node. The host
    // supplies keys from the preceding result, never from SQL text.
    parent_key: String,
    suffix: String,
    codecs: std::collections::HashMap<String, String>,
}

#[derive(Default)]
struct Output {
    sets: Vec<Vec<Value>>,
    changed: u64,
    queries: usize,
    recovered: usize,
}

impl Statement {
    fn expand(&mut self, out: &Output, pg: bool) -> Result<bool> {
        if self.parent_key.is_empty() { return Ok(true) }
        let parents = out.sets.last().ok_or("missing parent query")?;
        let mut ids = std::collections::BTreeSet::new();
        for row in parents {
            ids.insert(row[self.parent_key.as_str()].as_i64().ok_or("expected integer parent key")?);
        }
        if ids.is_empty() { return Ok(false) }
        let mut slots = Vec::new();
        for id in ids {
            self.args.push(SqlParam { kind: "int".into(), value: Some(id.to_string()) });
            slots.push(if pg { format!("${}", self.args.len()) } else { "?".into() });
        }
        self.sql.push_str(&slots.join(", "));
        self.sql.push_str(&self.suffix);
        Ok(true)
    }
}

fn blob(hex: &str) -> Result<Vec<u8>> {
    if !hex.is_ascii() || hex.len() % 2 != 0 { return Err("invalid binary value".into()) }
    (0..hex.len()).step_by(2).map(|i| Ok(u8::from_str_radix(&hex[i..i+2], 16)?)).collect()
}

fn instant(s: &str) -> Result<OffsetDateTime> {
    let at = OffsetDateTime::parse(s, &Rfc3339)?.to_offset(time::UtcOffset::UTC);
    if at.nanosecond() % 1000 != 0 { return Err("expected microseconds".into()) }
    Ok(at)
}

fn wall(s: &str) -> Result<PrimitiveDateTime> {
    let at = instant(&format!("{}Z", s.replace(' ', "T")))?;
    Ok(PrimitiveDateTime::new(at.date(), at.time()))
}

enum SqlValue {
    Scalar(Value),
    Real(f64),
    Binary(Vec<u8>),
    Local(PrimitiveDateTime),
}

impl SqlValue {
    fn wire(self, codec: &str) -> Result<Value> {
        Ok(match self {
            Self::Real(x) if x.is_nan() => json!("NaN"),
            Self::Real(x) if x.is_infinite() => json!(if x < 0.0 { "-Infinity" } else { "Infinity" }),
            Self::Real(x) => json!(x),
            Self::Binary(b) if codec == "Uuid" => json!(Uuid::from_slice(&b)?.to_string()),
            Self::Binary(b) => json!(b.iter().map(|x| format!("{x:02x}")).collect::<String>()),
            Self::Local(t) => {
                let iso = t.assume_utc().format(&Rfc3339)?;
                if codec == "Moment" { json!(iso) } else { json!(iso.trim_end_matches('Z')) }
            }
            Self::Scalar(Value::Number(n)) if codec == "bool" => json!(n.as_i64() != Some(0)),
            Self::Scalar(v) => v,
        })
    }
}

macro_rules! bind_native {
    (lite, $q:ident, $k:expr, $v:ident) => {{
        match $k {
            "Moment" | "WallTime" | "Decimal" | "Uuid" | "Value" => $q.bind($v),
            _ => return Err("unknown SQLite parameter".into()),
        }
    }};
    ($db:ident, $q:ident, $k:expr, $v:ident) => {{
        match $k {
            "Moment" => bind_instant!($db, $q, $v),
            "WallTime" => $q.bind($v.map(wall).transpose()?),
            "Decimal" => $q.bind($v.map(str::parse::<BigDecimal>).transpose()?),
            "Uuid" => $q.bind($v.map(Uuid::parse_str).transpose()?),
            "Value" => $q.bind($v.map(serde_json::from_str::<Value>).transpose()?.map(Json)),
            _ => return Err("unknown server parameter".into()),
        }
    }};
}

macro_rules! bind_instant {
    (pg, $q:ident, $v:ident) => { $q.bind($v.map(instant).transpose()?) };
    (my, $q:ident, $v:ident) => { $q.bind($v.map(wall).transpose()?) };
}

fn lite_value(row: &sqlx::sqlite::SqliteRow, i: usize, ty: &str) -> Result<SqlValue> {
    Ok(match ty {
        "BOOLEAN" => SqlValue::Scalar(json!(row.try_get::<bool,_>(i)?)),
        "INTEGER" | "INT4" => SqlValue::Scalar(json!(row.try_get::<i64,_>(i)?)),
        "REAL" => SqlValue::Real(row.try_get(i)?),
        "BLOB" => SqlValue::Binary(row.try_get(i)?),
        _ => SqlValue::Scalar(json!(row.try_get::<String,_>(i)?)),
    })
}

fn pg_value(row: &sqlx::postgres::PgRow, i: usize, ty: &str) -> Result<SqlValue> {
    use SqlValue::*;
    // information_schema returns domains over NAME and VARCHAR.
    if let sqlx::postgres::PgTypeKind::Domain(base) = row.column(i).type_info().kind() {
        if <String as sqlx::Type<sqlx::Postgres>>::compatible(base) {
            return Ok(Scalar(json!(row.try_get_unchecked::<String,_>(i)?)))
        }
    }
    Ok(match ty {
        "INT8" => Scalar(json!(row.try_get::<i64,_>(i)?)),
        "INT4" => Scalar(json!(row.try_get::<i32,_>(i)?)),
        "INT2" => Scalar(json!(row.try_get::<i16,_>(i)?)),
        "BOOL" => Scalar(json!(row.try_get::<bool,_>(i)?)),
        "FLOAT8" => Real(row.try_get(i)?),
        "FLOAT4" => Real(row.try_get::<f32,_>(i)? as f64),
        "BYTEA" => Binary(row.try_get(i)?),
        "NUMERIC" => Scalar(json!(row.try_get::<BigDecimal,_>(i)?.to_string())),
        "UUID" => Scalar(json!(row.try_get::<Uuid,_>(i)?.to_string())),
        "TIMESTAMPTZ" => Scalar(json!(row.try_get::<OffsetDateTime,_>(i)?.format(&Rfc3339)?)),
        "TIMESTAMP" => Local(row.try_get(i)?),
        "JSONB" | "JSON" => return Ok(Scalar(row.try_get::<Json<Value>,_>(i)?.0)),
        _ => Scalar(json!(row.try_get::<String,_>(i)?)),
    })
}

fn my_value(row: &sqlx::mysql::MySqlRow, i: usize, ty: &str) -> Result<SqlValue> {
    use SqlValue::*;
    // A binary sort order can set BINARY_FLAG on UTF-8 columns. SQLx checks
    // the actual character set, so ask it before choosing the blob codec.
    if <String as sqlx::Type<sqlx::MySql>>::compatible(row.column(i).type_info()) {
        return Ok(Scalar(json!(row.try_get::<String,_>(i)?)))
    }
    Ok(match ty {
        "BIGINT" => Scalar(json!(row.try_get::<i64,_>(i)?)),
        "INT" | "MEDIUMINT" => Scalar(json!(row.try_get::<i32,_>(i)?)),
        "SMALLINT" => Scalar(json!(row.try_get::<i16,_>(i)?)),
        "TINYINT" => Scalar(json!(row.try_get::<i8,_>(i)?)),
        "BOOLEAN" => Scalar(json!(row.try_get::<bool,_>(i)?)),
        t if t.ends_with(" UNSIGNED") => Scalar(json!(row.try_get::<u64,_>(i)?)),
        "DOUBLE" => Real(row.try_get(i)?),
        "FLOAT" => Real(row.try_get::<f32,_>(i)? as f64),
        "BINARY" | "VARBINARY" | "BLOB" | "LONGBLOB" | "MEDIUMBLOB" | "TINYBLOB" => Binary(row.try_get(i)?),
        "DECIMAL" => Scalar(json!(row.try_get::<BigDecimal,_>(i)?.to_string())),
        "DATETIME" => Local(row.try_get(i)?),
        "TIMESTAMP" => Scalar(json!(row.try_get::<OffsetDateTime,_>(i)?.format(&Rfc3339)?)),
        "JSON" => Scalar(row.try_get::<Json<Value>,_>(i)?.0),
        _ => Scalar(json!(row.try_get::<String,_>(i)?)),
    })
}

// SQLite runs ON DELETE actions on DROP TABLE. Recheck dependencies on
// the write connection after the shadow copy has taken the write lock.
async fn guard_drop(conn: &mut sqlx::SqliteConnection, sql: &str, out: &mut Output) -> Result<()> {
    let Some(quoted) = sql.strip_prefix("DROP TABLE ") else { return Ok(()) };
    let Some(name) = quoted.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return Err("expected a quoted table name".into())
    };
    out.queries += 1;
    let incoming = sqlx::query(
        "SELECT 1 FROM sqlite_master m, pragma_foreign_key_list(m.name) f
         WHERE m.type = 'table' AND f.[table] = ? COLLATE NOCASE
         AND m.name <> f.[table] COLLATE NOCASE LIMIT 1"
    ).bind(name.replace("\"\"", "\"")).fetch_optional(conn).await?;
    if incoming.is_some() { return Err("a table still references the original".into()) }
    Ok(())
}

macro_rules! before_statement {
    (lite, $conn:ident, $stmt:ident, $out:ident) => { guard_drop($conn, &$stmt.sql, $out).await? };
    ($db:ident, $conn:ident, $stmt:ident, $out:ident) => {};
}

// r[impl orm.scopes] r[impl orm.loaders]
// Monomorphize only the execution loop. All codecs use the driver's concrete
// Encode and Decode implementations, including null parameters.
macro_rules! driver {
    ($run:ident, $db:ident, $conn:ty, $engine:ty, $decode:ident) => {
        fn $run<'a>(conn: &'a mut $conn, batch: Vec<Statement>, out: &'a mut Output)
            -> futures_util::future::BoxFuture<'a, Result<()>>
        {
            Box::pin(async move {
                for mut stmt in batch {
                    if stmt.if_changed && out.changed == 0 { continue }
                    if let Some(inner) = stmt.savepoint.take() {
                        let checkpoint = (out.sets.len(), out.changed);
                        let mut nested = conn.begin().await?;
                        match $run(&mut *nested, inner, out).await {
                            Ok(()) => nested.commit().await?,
                            Err(e) => {
                                nested.rollback().await?;
                                if !stmt.recover { return Err(e) }
                                out.sets.truncate(checkpoint.0);
                                out.changed = checkpoint.1;
                                out.recovered += 1;
                            }
                        }
                        continue;
                    }
                    if stmt.outside { return Err("DDL needs its own autocommit batch".into()) }
                    if !stmt.expand(out, stringify!($db) == "pg")? {
                        out.sets.push(vec![]);
                        continue;
                    }
                    before_statement!($db, conn, stmt, out);
                    let check_links = stmt.sql == "PRAGMA foreign_key_check";
                    let mut q = sqlx::query::<$engine>(AssertSqlSafe(stmt.sql));
                    for arg in &stmt.args {
                        let v = arg.value.as_deref();
                        q = match arg.kind.as_str() {
                            "int" => q.bind(v.map(str::parse::<i64>).transpose()?),
                            "i32" => q.bind(v.map(str::parse::<i32>).transpose()?),
                            "bool" => q.bind(v.map(str::parse::<bool>).transpose()?),
                            "str" => q.bind(v),
                            "Bytes" => q.bind(v.map(blob).transpose()?),
                            "float" => {
                                let n = v.map(str::parse::<f64>).transpose()?;
                                if stringify!($db) != "pg" && n.is_some_and(|x| !x.is_finite()) {
                                    return Err("non-finite float needs Postgres".into())
                                }
                                q.bind(n)
                            }
                            other => bind_native!($db, q, other, v),
                        };
                    }
                    out.queries += 1;
                    if !stmt.returns_rows {
                        // r[impl orm.concurrent-votes]
                        out.changed += q.execute(&mut *conn).await?.rows_affected();
                        continue;
                    }
                    let mut set = Vec::new();
                    for row in q.fetch_all(&mut *conn).await? {
                        if check_links { return Err("SQLite rebuild would leave broken references".into()) }
                        let mut obj = serde_json::Map::new();
                        for (i, col) in row.columns().iter().enumerate() {
                            let raw = row.try_get_raw(i)?;
                            let codec = stmt.codecs.get(col.name()).map(String::as_str).unwrap_or("");
                            let mut value = if raw.is_null() { Value::Null } else {
                                $decode(&row, i, raw.type_info().name())?.wire(codec)?
                            };
                            if stringify!($db) == "lite" && codec == "Value" {
                                if let Some(text) = value.as_str() { value = serde_json::from_str(text)? }
                            }
                            if obj.insert(col.name().into(), value).is_some() {
                                return Err("duplicate result name, supply an alias".into())
                            }
                        }
                        set.push(Value::Object(obj));
                    }
                    out.sets.push(set);
                }
                Ok(())
            })
        }
    }
}
driver!(run_lite, lite, sqlx::SqliteConnection, sqlx::Sqlite, lite_value);
driver!(run_pg, pg, sqlx::PgConnection, sqlx::Postgres, pg_value);
driver!(run_my, my, sqlx::MySqlConnection, sqlx::MySql, my_value);

impl ModelDb {
    pub async fn configured() -> Result<Option<Self>, String> {
        let Ok(url) = std::env::var("MEMEX_MODEL_URL") else { return Ok(None) };
        Self::connect(&url).await.map(Some).map_err(|e| e.to_string())
    }

    async fn connect(url: &str) -> Result<Self> {
        Self::open(url, false).await
    }

    // r[impl orm.explorer]
    // Use a separate pool: session-level read settings must never leak to
    // an application's writer, including after a cancelled read.
    pub(crate) async fn reader() -> Result<Self> {
        Self::open(&std::env::var("MEMEX_MODEL_URL")?, true).await
    }

    async fn open(url: &str, read_only: bool) -> Result<Self> {
        let url = crate::mesh_url::rewrite(url).await?;
        let url = url.as_str();
        let (dialect, pool) = match url.split(':').next() {
            Some("sqlite") => ("sqlite", Pool::Lite(sqlx::sqlite::SqlitePoolOptions::new()
                .max_connections(1)
                .before_acquire(|c, _| Box::pin(async move {
                    sqlx::query("PRAGMA foreign_keys = ON").execute(c).await?;
                    Ok(true)
                })).connect_with({
                    let opts = url.parse::<sqlx::sqlite::SqliteConnectOptions>()?.foreign_keys(true);
                    if read_only { opts.read_only(true).create_if_missing(false).pragma("query_only", "ON") }
                    else { opts }
                }).await?)),
            Some("mysql") => ("mysql", Pool::My(sqlx::mysql::MySqlPoolOptions::new()
                .max_connections(5)
                .after_connect(move |c, _| Box::pin(async move {
                    mysql_init(c).await?;
                    if read_only {
                        sqlx::query("SET SESSION TRANSACTION READ ONLY").execute(c).await?;
                    }
                    Ok(())
                }))
                .before_acquire(|c, _| Box::pin(async move { mysql_init(c).await?; Ok(true) }))
                .connect(url).await?)),
            Some("postgres" | "postgresql") => ("postgres", Pool::Pg(
                sqlx::postgres::PgPoolOptions::new().max_connections(5)
                    .after_connect(move |c, _| Box::pin(async move {
                        if read_only {
                            sqlx::query("SET default_transaction_read_only = on").execute(c).await?;
                        }
                        Ok(())
                    })).connect(url).await?)),
            _ => return Err("Unknown database URL scheme".into()),
        };
        Ok(Self { dialect, pool })
    }

    // r[impl orm.dialects] r[impl orm.migration-phases]
    pub async fn run(&self, batch: &str) -> Result<Value> {
        let out = self.execute(serde_json::from_str(batch)?).await?;
        let rows: Vec<_> = out.sets.iter().flatten().collect();
        Ok(json!({"ok":true, "rows":rows, "sets":out.sets, "changed":out.changed,
                  "queries":out.queries, "recovered":out.recovered}))
    }

    async fn execute(&self, mut stmts: Vec<Statement>) -> Result<Output> {
        let mut out = Output::default();
        if stmts.iter().any(|s| s.outside) {
            let Pool::Pg(pool) = &self.pool else { return Err("expected PostgreSQL".into()) };
            if stmts.len() != 1 || !(stmts[0].sql.starts_with("CREATE INDEX CONCURRENTLY ")
                || stmts[0].sql.starts_with("CREATE UNIQUE INDEX CONCURRENTLY "))
                || !stmts[0].args.is_empty() || stmts[0].savepoint.is_some() {
                return Err("expected one concurrent index".into())
            }
            sqlx::query(AssertSqlSafe(stmts.remove(0).sql)).execute(pool).await?;
            out.queries = 1;
        } else {
            macro_rules! tx {
                ($pool:expr, $run:ident) => {{
                    let mut tx = $pool.begin().await?;
                    $run(&mut *tx, stmts, &mut out).await?;
                    tx.commit().await?;
                }}
            }
            match &self.pool {
                Pool::Lite(p) => tx!(p, run_lite),
                Pool::Pg(p) => tx!(p, run_pg),
                Pool::My(p) => tx!(p, run_my),
            }
        }
        Ok(out)
    }
}

async fn mysql_init(conn: &mut sqlx::MySqlConnection) -> sqlx::Result<()> {
    sqlx::query("SET NAMES utf8mb4 COLLATE utf8mb4_0900_bin").execute(&mut *conn).await?;
    sqlx::query("SET SESSION time_zone = '+00:00', SESSION sql_mode = IF(FIND_IN_SET('STRICT_TRANS_TABLES', @@sql_mode), @@sql_mode, CONCAT_WS(',', NULLIF(@@sql_mode,''), 'STRICT_TRANS_TABLES'))").execute(conn).await?;
    Ok(())
}

// r[impl orm.history]
pub(crate) fn can_edit(scope: Option<&str>, token: &str, now: u64) -> bool {
    let Some(scope) = scope else { return false };
    let Ok(secret) = std::env::var("MEMEX_MODEL_SECRET") else {
        return false;
    };
    if secret.is_empty() {
        return false;
    }
    let revoked = std::env::var("MEMEX_MODEL_REVOKED")
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_owned())
        .collect();
    keycard::verify(token, &secret, &revoked, now)
        .is_ok_and(|k| k.guards().is_empty() && keycard::allows(&k, "edit", scope))
}
