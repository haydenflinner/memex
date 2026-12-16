//! Optional, separate application database. Operational sessions stay on SQLite.
use literate_seal::keycard;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{any::AnyPoolOptions, AnyPool, AssertSqlSafe, Column, Row, TypeInfo, ValueRef};

#[derive(Clone)]
pub(crate) struct ModelDb {
    pool: AnyPool,
    pub dialect: &'static str,
}

#[derive(Deserialize)]
struct Statement {
    sql: String,
    args: Vec<Value>,
}

impl ModelDb {
    pub async fn configured() -> Result<Option<Self>, String> {
        let Ok(url) = std::env::var("MEMEX_MODEL_URL") else {
            return Ok(None);
        };
        let dialect = match url.split(':').next() {
            Some("mysql") => "mysql",
            Some("postgres" | "postgresql") => "postgres",
            Some("sqlite") => "sqlite",
            _ => return Err("Unknown MEMEX_MODEL_URL scheme".into()),
        };
        sqlx::any::install_default_drivers();
        let pool = AnyPoolOptions::new()
            .max_connections(if dialect == "sqlite" { 1 } else { 5 })
            .after_connect(move |conn, _| Box::pin(async move { initialize(conn, dialect).await }))
            .before_acquire(move |conn, _| {
                Box::pin(async move {
                    initialize(conn, dialect).await?;
                    Ok(true)
                })
            })
            .connect(&url)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Some(Self { pool, dialect }))
    }

    // r[impl orm.dialects]
    pub async fn run(
        &self,
        batch: &str,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        let statements: Vec<Statement> = serde_json::from_str(batch)?;
        let mut tx = self.pool.begin().await?;
        let mut rows = Vec::new();
        let mut changed = 0;
        for stmt in statements {
            let read = stmt
                .sql
                .trim_start()
                .to_ascii_uppercase()
                .starts_with("SELECT ");
            let mut q = sqlx::query(AssertSqlSafe(stmt.sql));
            for arg in stmt.args {
                q = match arg {
                    Value::String(s) => q.bind(s),
                    Value::Number(n) if n.is_f64() => {
                        q.bind(n.as_f64().ok_or("expected finite float")?)
                    }
                    Value::Number(n) => q.bind(n.as_i64().ok_or("expected integer")?),
                    Value::Null => q.bind(Option::<String>::None),
                    Value::Bool(b) => q.bind(b),
                    _ => return Err("expected a scalar SQL parameter".into()),
                };
            }
            if !read {
                // r[impl orm.concurrent-votes]
                // Count the rows changed by the atomic UPDATE in this transaction.
                changed += q.execute(&mut *tx).await?.rows_affected();
                continue;
            }
            for row in q.fetch_all(&mut *tx).await? {
                let mut obj = serde_json::Map::new();
                for (i, col) in row.columns().iter().enumerate() {
                    let raw = row.try_get_raw(i)?;
                    let value = if raw.is_null() {
                        Value::Null
                    } else {
                        match raw.type_info().name() {
                            "BIGINT" => json!(row.try_get::<i64, _>(i)?),
                            "INTEGER" => json!(row.try_get::<i32, _>(i)?),
                            "SMALLINT" => json!(row.try_get::<i16, _>(i)?),
                            "BOOLEAN" => json!(row.try_get::<bool, _>(i)?),
                            "DOUBLE" => {
                                let x = row.try_get::<f64, _>(i)?;
                                if x.is_finite() {
                                    json!(x)
                                } else if x.is_nan() {
                                    json!("NaN")
                                } else if x.is_sign_negative() {
                                    json!("-Infinity")
                                } else {
                                    json!("Infinity")
                                }
                            }
                            "REAL" => json!(row.try_get::<f32, _>(i)?),
                            _ => json!(row.try_get::<String, _>(i)?),
                        }
                    };
                    obj.insert(col.name().into(), value);
                }
                rows.push(obj);
            }
        }
        tx.commit().await?;
        Ok(json!({"ok":true,"rows":rows,"changed":changed}))
    }
}

// r[impl orm.native-types]
async fn initialize(conn: &mut sqlx::AnyConnection, dialect: &str) -> sqlx::Result<()> {
    match dialect {
        "mysql" => {
            sqlx::query("SET NAMES utf8mb4 COLLATE utf8mb4_0900_bin")
                .execute(&mut *conn)
                .await?;
            sqlx::query("SET SESSION time_zone = '+00:00', SESSION sql_mode = IF(FIND_IN_SET('STRICT_TRANS_TABLES', @@sql_mode), @@sql_mode, CONCAT_WS(',', NULLIF(@@sql_mode,''), 'STRICT_TRANS_TABLES'))").execute(conn).await?;
        }
        "sqlite" => {
            sqlx::query("PRAGMA foreign_keys = ON")
                .execute(conn)
                .await?;
        }
        _ => {}
    }
    Ok(())
}

// r[impl orm.history]
pub(crate) fn can_edit(token: &str, now: u64) -> bool {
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
        .is_ok_and(|k| k.guards().is_empty() && keycard::allows(&k, "edit", "tutorial/polls"))
}
