//! memex-df: a single-threaded DataFusion worker for cluster query
//! fragments. See `README.memex` for the contract: one JSON object on
//! stdout, logs on stderr, exit 0/1/2/75.

pub mod arrowio;
pub mod ask;
pub mod cli;
pub mod distributed;
pub mod exec;
pub mod gen;
pub mod hash;
pub mod info;
pub mod list;
pub mod plan;
pub mod spec;
pub mod sql;
pub mod window;

/// Every command error carries the process exit code it maps to:
/// 1 = query or data error, 2 = usage error, 75 = a resource refusal
/// (memory or disk budget; the caller may try again elsewhere).
#[derive(Debug)]
pub struct Fail {
    pub code: i32,
    pub kind: &'static str,
    pub msg: String,
}

impl Fail {
    pub fn query(msg: impl Into<String>) -> Fail {
        Fail { code: 1, kind: "query", msg: msg.into() }
    }
    pub fn usage(msg: impl Into<String>) -> Fail {
        Fail { code: 2, kind: "usage", msg: msg.into() }
    }
    pub fn resources(msg: impl Into<String>) -> Fail {
        Fail { code: 75, kind: "resources", msg: msg.into() }
    }
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

impl std::error::Error for Fail {}

impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Fail {
        Fail::query(format!("io: {e}"))
    }
}

impl From<serde_json::Error> for Fail {
    fn from(e: serde_json::Error) -> Fail {
        Fail::query(format!("json: {e}"))
    }
}

impl From<datafusion::error::DataFusionError> for Fail {
    fn from(e: datafusion::error::DataFusionError) -> Fail {
        use datafusion::error::DataFusionError::*;
        match e {
            ResourcesExhausted(m) => Fail::resources(m),
            other => {
                let m = other.to_string();
                // The disk manager reports a spill-cap overflow as an io
                // error, not ResourcesExhausted; both are resource refusals.
                if m.contains("exceeded the allowable limit") || m.contains("max_temp_directory_size") {
                    Fail::resources(m)
                } else {
                    Fail::query(m)
                }
            }
        }
    }
}

impl From<arrow::error::ArrowError> for Fail {
    fn from(e: arrow::error::ArrowError) -> Fail {
        Fail::query(format!("arrow: {e}"))
    }
}

impl From<parquet::errors::ParquetError> for Fail {
    fn from(e: parquet::errors::ParquetError) -> Fail {
        Fail::query(format!("parquet: {e}"))
    }
}

pub type R<T> = Result<T, Fail>;
