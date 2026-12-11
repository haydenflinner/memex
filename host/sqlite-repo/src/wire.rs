//! Peer wire protocol for multi-PC SQLite pushdown (`ALPN = b"lit/data-query/1"`).
//!
//! Length-prefixed (`u32` big-endian) UTF-8 JSON frames bounded at 16 MiB,
//! matching Nina's `lit/page-sync/1` framing budget.

use crate::executor::{QueryResult, SqlParam};
use crate::mounts::MountSummary;
use crate::SqliteRepoError;
use serde::{Deserialize, Serialize};

/// ALPN protocol identifier for federated read-only data pushdown over iroh.
pub const DATA_QUERY_ALPN: &[u8] = b"lit/data-query/1";

/// Hard per-frame payload ceiling (16 MiB).
pub const MAX_DATA_FRAME: usize = 16 * 1024 * 1024;

/// Provenance freshness tag attached to federated query results.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Freshness {
    /// Answered live over `lit/data-query/1` (or locally on this device).
    Live,
    /// Answered from an E2E-sealed per-device snapshot while the peer was offline.
    Cached,
}

/// Request sent by a peer over a `lit/data-query/1` bi-directional stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PeerRequest {
    /// List logical mounts advertised by the peer (never includes raw OS paths).
    ListMounts {
        #[serde(default)]
        cap: Option<String>,
    },
    /// Execute one parameterized read-only SQL query against a named mount.
    Query {
        mount: String,
        sql: String,
        #[serde(default)]
        params: Vec<SqlParam>,
        cap: String,
        #[serde(default)]
        max_rows: Option<usize>,
        #[serde(default)]
        max_bytes: Option<usize>,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
}

/// Response returned by a peer over `lit/data-query/1`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PeerResponse {
    Mounts {
        device_id: String,
        mounts: Vec<MountSummary>,
    },
    QueryResult {
        device_id: String,
        freshness: Freshness,
        as_of_ms: u64,
        result: QueryResult,
    },
    Error {
        code: u16,
        error: String,
    },
}

struct BoundedFrameWriter {
    buf: Vec<u8>,
    max_payload: usize,
    exceeded: bool,
}

impl BoundedFrameWriter {
    fn new(max_payload: usize) -> Self {
        let mut buf = Vec::with_capacity(1024);
        buf.extend_from_slice(&[0u8; 4]);
        Self {
            buf,
            max_payload,
            exceeded: false,
        }
    }
}

impl std::io::Write for BoundedFrameWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let payload_len = self.buf.len().saturating_sub(4);
        if payload_len.saturating_add(data.len()) > self.max_payload {
            self.exceeded = true;
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                format!("frame payload exceeds {} byte cap", self.max_payload),
            ));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Encode a wire message as `[u32 big-endian length][json bytes]` while enforcing
/// `MAX_DATA_FRAME` incrementally during serialization (never buffering an unbounded payload).
pub fn encode_frame<T: Serialize>(msg: &T) -> Result<Vec<u8>, SqliteRepoError> {
    let mut writer = BoundedFrameWriter::new(MAX_DATA_FRAME);
    if let Err(e) = serde_json::to_writer(&mut writer, msg) {
        if writer.exceeded {
            return Err(SqliteRepoError::ByteBudgetExceeded(format!(
                "frame payload exceeds {MAX_DATA_FRAME} byte cap"
            )));
        }
        return Err(SqliteRepoError::Wire(format!("encode frame: {e}")));
    }
    let payload_len = writer.buf.len() - 4;
    if payload_len > MAX_DATA_FRAME {
        return Err(SqliteRepoError::ByteBudgetExceeded(format!(
            "frame payload {payload_len} exceeds {MAX_DATA_FRAME} byte cap"
        )));
    }
    writer.buf[..4].copy_from_slice(&(payload_len as u32).to_be_bytes());
    Ok(writer.buf)
}

/// Decode a `[u32 big-endian length][json bytes]` frame.
pub fn decode_frame<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, SqliteRepoError> {
    if bytes.len() < 4 {
        return Err(SqliteRepoError::Wire("truncated frame header".into()));
    }
    let len = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
    if len > MAX_DATA_FRAME {
        return Err(SqliteRepoError::Wire(format!(
            "frame length {len} exceeds {} byte cap",
            MAX_DATA_FRAME
        )));
    }
    if bytes.len() < 4 + len {
        return Err(SqliteRepoError::Wire("truncated frame payload".into()));
    }
    if bytes.len() > 4 + len {
        return Err(SqliteRepoError::Wire("trailing bytes after frame".into()));
    }
    serde_json::from_slice(&bytes[4..4 + len])
        .map_err(|e| SqliteRepoError::Wire(format!("decode frame: {e}")))
}
