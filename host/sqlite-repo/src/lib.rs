//! Device-scoped read-only SQLite repositories.
//!
//! Pages reference logical `(device, mount_id)` URIs (`sqlite://<target>/<mount_id>`),
//! never raw filesystem paths. Each device maps `mount_id`s in an owner-only
//! (`0600`) `~/.nina/mounts.toml` file, enforces attenuated `lit/cap/1/ed25519`
//! capabilities (`sqlite:read` + `scope.device` + `scope.mount`), and executes
//! strictly parameterized read-only queries under SQLite's authorizer,
//! `SQLITE_DBCONFIG_DEFENSIVE`, `query_only`, `trusted_schema = OFF`,
//! `progress_handler` timeout, and `max_rows` cap.

pub mod cap_gate;
pub mod executor;
pub mod keycard_gate;
pub mod mounts;
pub mod proto;
pub mod uri;
pub mod wire;

pub use keycard_gate::keycard_tables;
pub use cap_gate::{mint_sqlite_read, verify_sqlite_read, UseTracker, RIGHT_SQLITE_READ};
pub use executor::{
    execute_query, is_allowed_pure_function, BlobEnvelope, QueryOptions, QueryResult, SqlParam,
    SqlValue, VIRTUAL_DB_FILE_COL,
};
pub use mounts::{
    Audience, CallerIdentity, MountEntry, MountRegistry, MountSource, MountSummary, ResolvedDbFile,
    DEFAULT_MAX_BYTES, DEFAULT_MAX_FILES, DEFAULT_MAX_ROWS, DEFAULT_TIMEOUT_MS, HARD_MAX_BYTES,
    HARD_MAX_FILES, HARD_MAX_ROWS, HARD_MAX_TIMEOUT_MS,
};
pub use proto::{decode_wire, decode_wire_json, ProtoError, ProtoField, ProtoValue, WireType};
pub use uri::{validate_mount_id, SqliteTarget, SqliteUri};
pub use wire::{
    decode_frame, encode_frame, Freshness, PeerRequest, PeerResponse, DATA_QUERY_ALPN,
    MAX_DATA_FRAME,
};

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

/// Unified error type for device-scoped SQLite repository operations.
#[derive(Debug, Error)]
pub enum SqliteRepoError {
    #[error("invalid sqlite URI: {0}")]
    InvalidUri(String),
    #[error("invalid mounts.toml configuration: {0}")]
    InvalidConfig(String),
    #[error("unsafe mounts.toml permissions: {0}")]
    UnsafePermissions(String),
    #[error("mount not found: {0}")]
    MountNotFound(String),
    #[error("capability denied: {0}")]
    CapabilityDenied(String),
    #[error("SQLite authorizer denied query: {0}")]
    AuthorizerDenied(String),
    #[error("query timed out: {0}")]
    Timeout(String),
    #[error("query byte or file budget exceeded: {0}")]
    ByteBudgetExceeded(String),
    #[error("SQLite query concurrency limit reached: {0}")]
    TooBusy(String),
    #[error("invalid query: {0}")]
    InvalidQuery(String),
    #[error("sqlite error: {0}")]
    Sqlite(String),
    #[error("wire framing error: {0}")]
    Wire(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl SqliteRepoError {
    /// Appropriate HTTP status code when served over `host/thin` or `lit/data-query/1`.
    pub fn http_status(&self) -> u16 {
        match self {
            SqliteRepoError::InvalidUri(_)
            | SqliteRepoError::InvalidQuery(_)
            | SqliteRepoError::Wire(_) => 400,
            SqliteRepoError::CapabilityDenied(_) | SqliteRepoError::AuthorizerDenied(_) => 403,
            SqliteRepoError::MountNotFound(_) => 404,
            SqliteRepoError::Timeout(_) => 408,
            SqliteRepoError::ByteBudgetExceeded(_) => 413,
            SqliteRepoError::TooBusy(_) => 503,
            SqliteRepoError::InvalidConfig(_)
            | SqliteRepoError::UnsafePermissions(_)
            | SqliteRepoError::Sqlite(_)
            | SqliteRepoError::Io(_) => 500,
        }
    }
}

/// Current wall-clock time in Unix milliseconds.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// High-level guarded SQLite repository combining a `MountRegistry`,
/// trusted issuer policy, owner self-device set, verifier-local `UseTracker`,
/// and hardened executor.
#[derive(Debug)]
pub struct SqliteRepo {
    pub device_id: String,
    pub registry: MountRegistry,
    pub trusted_issuers: BTreeSet<String>,
    /// Owner's own devices that qualify as `self` for `Audience::SelfOnly` mounts.
    pub self_devices: BTreeSet<String>,
    pub use_tracker: UseTracker,
}

impl SqliteRepo {
    pub fn new(
        device_id: impl Into<String>,
        registry: MountRegistry,
        trusted_issuers: BTreeSet<String>,
    ) -> Self {
        let device_id = device_id.into();
        let mut self_devices = BTreeSet::new();
        self_devices.insert(device_id.to_ascii_lowercase());
        Self {
            device_id,
            registry,
            trusted_issuers,
            self_devices,
            use_tracker: UseTracker::new(),
        }
    }

    pub fn with_self_devices(mut self, self_devices: BTreeSet<String>) -> Self {
        self.self_devices = self_devices
            .into_iter()
            .map(|d| d.to_ascii_lowercase())
            .collect();
        self.self_devices.insert(self.device_id.to_ascii_lowercase());
        self
    }

    pub fn with_use_tracker(mut self, use_tracker: UseTracker) -> Self {
        self.use_tracker = use_tracker;
        self
    }

    pub fn summaries(&self) -> Vec<MountSummary> {
        self.registry.summaries()
    }

    /// Authorize a `lit/cap/1/ed25519` token for a local self caller and execute
    /// a read-only parameterized SQL query.
    pub fn query(
        &self,
        mount_id: &str,
        sql: &str,
        params: &[SqlParam],
        cap_wire: &str,
        options: &QueryOptions,
        now_ms: u64,
    ) -> Result<QueryResult, SqliteRepoError> {
        self.query_as(
            &CallerIdentity::LocalSelf,
            mount_id,
            sql,
            params,
            cap_wire,
            options,
            now_ms,
        )
    }

    /// Authorize a `lit/cap/1/ed25519` token and mount audience for an explicit
    /// transport caller identity, then execute a read-only parameterized SQL query.
    #[allow(clippy::too_many_arguments)]
    pub fn query_as(
        &self,
        caller: &CallerIdentity,
        mount_id: &str,
        sql: &str,
        params: &[SqlParam],
        cap_wire: &str,
        options: &QueryOptions,
        now_ms: u64,
    ) -> Result<QueryResult, SqliteRepoError> {
        let mount = self.registry.get(mount_id)?;
        // Enforce transport audience at admission BEFORE spending capability uses.
        mount.check_audience(caller, &self.self_devices, None)?;
        let grant = verify_sqlite_read(
            cap_wire,
            &self.trusted_issuers,
            &self.device_id,
            &mount.id,
            now_ms,
            None,
        )?;
        mount.check_audience(caller, &self.self_devices, Some(&grant.issuer))?;
        self.use_tracker.check_and_consume(&grant)?;
        execute_query(mount, sql, params, options)
    }
}
