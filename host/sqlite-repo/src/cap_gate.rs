//! Attenuated capability gate for `sqlite:read` over `literate_seal::cap`.
//!
//! Every SQLite query request must present a valid `lit/cap/1/ed25519` token:
//! - signed by a trusted issuer (this device or a member of the owner's person roster),
//! - carrying the `sqlite:read` right,
//! - explicitly scoped ONLY to `scope.device == <local_device_id>` and
//!   `scope.mount == <mount_id>` (rejecting any additional/unknown scope dimensions
//!   this verifier cannot enforce, preserving `cap.attenuate.kinds` narrowing),
//! - unexpired at the verifier's clock, and
//! - within any verifier-local `uses` cap tracked atomically (and durably across
//!   daemon restarts when backed by SQLite) by `(verifier_id, use_key)`.

use crate::{now_ms, SqliteRepoError};
use literate_seal::cap::{self, Caveat, Token, Verified};
use literate_seal::identity::IdentityKey;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Mutex;

/// Right atom required to execute read-only SQLite queries against a logical mount.
pub const RIGHT_SQLITE_READ: &str = "sqlite:read";

/// Maximum accepted wire length of a capability token (16 KiB).
pub const MAX_CAP_WIRE_LEN: usize = 16 * 1024;

/// Scope dimensions enforced by the SQLite verifier. Any additional scope dimension
/// is rejected fail-closed so offline attenuation can never be silently ignored.
pub const SQLITE_KNOWN_SCOPE_DIMENSIONS: &[&str] = &["device", "mount"];

enum UseStore {
    InMemory(HashMap<String, u32>),
    Persistent {
        conn: Connection,
        verifier_id: String,
    },
}

impl std::fmt::Debug for UseStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UseStore::InMemory(m) => f.debug_tuple("InMemory").field(&m.len()).finish(),
            UseStore::Persistent { verifier_id, .. } => f
                .debug_struct("Persistent")
                .field("verifier_id", verifier_id)
                .finish(),
        }
    }
}

/// Verifier-local spend counter keyed by `(verifier_id, Verified::use_key)`.
///
/// Tracks bounded-use tokens atomically so a caller cannot replay a 1-use
/// capability even by attenuating it into multiple descendant tokens, and when
/// opened via [`UseTracker::open`] persists spends durably across daemon restarts.
#[derive(Debug)]
pub struct UseTracker {
    store: Mutex<UseStore>,
}

impl Default for UseTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl UseTracker {
    /// Ephemeral in-memory use tracker (suitable for unit tests).
    pub fn new() -> Self {
        Self {
            store: Mutex::new(UseStore::InMemory(HashMap::new())),
        }
    }

    /// Durable SQLite-backed use tracker keyed by `(verifier_id, use_key)`.
    ///
    /// Creates parent directories (`0700` on Unix) and initializes `cap_use_spends`
    /// with WAL + `synchronous = FULL` and owner-only (`0600`) file permissions.
    pub fn open(path: &Path, verifier_id: impl Into<String>) -> Result<Self, SqliteRepoError> {
        let verifier_id = verifier_id.into();
        if verifier_id.trim().is_empty() {
            return Err(SqliteRepoError::InvalidConfig(
                "UseTracker verifier_id must not be empty".into(),
            ));
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
                }
            }
        }
        if let Ok(meta) = std::fs::symlink_metadata(path) {
            if meta.file_type().is_symlink() {
                return Err(SqliteRepoError::UnsafePermissions(format!(
                    "{}: capability spend store must not be a symlink",
                    path.display()
                )));
            }
        }
        let conn = Connection::open(path)
            .map_err(|e| SqliteRepoError::Sqlite(format!("open cap use store: {e}")))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;
             PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS cap_use_spends (
                 verifier_id TEXT NOT NULL,
                 use_key TEXT NOT NULL,
                 spent INTEGER NOT NULL,
                 updated_at_ms INTEGER NOT NULL,
                 PRIMARY KEY (verifier_id, use_key)
             );",
        )
        .map_err(|e| SqliteRepoError::Sqlite(format!("init cap use store: {e}")))?;

        Ok(Self {
            store: Mutex::new(UseStore::Persistent { conn, verifier_id }),
        })
    }

    /// Check and atomically consume one use if the token carries a `uses` bound.
    pub fn check_and_consume(&self, grant: &Verified) -> Result<(), SqliteRepoError> {
        let Some(limit) = grant.uses else {
            return Ok(());
        };
        let key = grant.use_key.as_deref().ok_or_else(|| {
            SqliteRepoError::CapabilityDenied("bounded-use token missing use_key".into())
        })?;
        let mut guard = self.store.lock().unwrap_or_else(|e| e.into_inner());
        match &mut *guard {
            UseStore::InMemory(map) => {
                let count = map.entry(key.to_string()).or_insert(0);
                if *count >= limit {
                    return Err(SqliteRepoError::CapabilityDenied(
                        "capability use limit exhausted".into(),
                    ));
                }
                *count += 1;
                Ok(())
            }
            UseStore::Persistent { conn, verifier_id } => {
                let tx = conn
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(|e| SqliteRepoError::Sqlite(format!("begin cap spend tx: {e}")))?;
                let current: u32 = tx
                    .query_row(
                        "SELECT spent FROM cap_use_spends WHERE verifier_id = ?1 AND use_key = ?2",
                        params![verifier_id.as_str(), key],
                        |row| row.get::<_, i64>(0),
                    )
                    .optional()
                    .map_err(|e| SqliteRepoError::Sqlite(format!("read cap spend: {e}")))?
                    .map(|n| n.max(0) as u32)
                    .unwrap_or(0);
                if current >= limit {
                    return Err(SqliteRepoError::CapabilityDenied(
                        "capability use limit exhausted".into(),
                    ));
                }
                let ts = now_ms() as i64;
                tx.execute(
                    "INSERT INTO cap_use_spends (verifier_id, use_key, spent, updated_at_ms)
                     VALUES (?1, ?2, 1, ?3)
                     ON CONFLICT(verifier_id, use_key) DO UPDATE SET
                         spent = spent + 1,
                         updated_at_ms = excluded.updated_at_ms",
                    params![verifier_id.as_str(), key, ts],
                )
                .map_err(|e| SqliteRepoError::Sqlite(format!("write cap spend: {e}")))?;
                tx.commit()
                    .map_err(|e| SqliteRepoError::Sqlite(format!("commit cap spend: {e}")))?;
                Ok(())
            }
        }
    }

    pub fn spent_count(&self, use_key: &str) -> u32 {
        let guard = self.store.lock().unwrap_or_else(|e| e.into_inner());
        match &*guard {
            UseStore::InMemory(map) => map.get(use_key).copied().unwrap_or(0),
            UseStore::Persistent { conn, verifier_id } => conn
                .query_row(
                    "SELECT spent FROM cap_use_spends WHERE verifier_id = ?1 AND use_key = ?2",
                    params![verifier_id.as_str(), use_key],
                    |row| row.get::<_, i64>(0),
                )
                .optional()
                .ok()
                .flatten()
                .map(|n| n.max(0) as u32)
                .unwrap_or(0),
        }
    }
}

/// Mint a `lit/cap/1/ed25519` token scoped to one `(device_id, mount_id)` with right `sqlite:read`.
///
/// If `exp_ms` or `uses` is provided, an attenuation block is appended immediately.
pub fn mint_sqlite_read(
    issuer: &IdentityKey,
    device_id: &str,
    mount_id: &str,
    issued_at_ms: u64,
    exp_ms: Option<u64>,
    uses: Option<u32>,
) -> Result<Token, SqliteRepoError> {
    let root = cap::mint(
        issuer,
        cap::scope([("device", device_id), ("mount", mount_id)]),
        cap::rights([RIGHT_SQLITE_READ]),
        issued_at_ms,
    )
    .map_err(|e| SqliteRepoError::CapabilityDenied(format!("mint failed: {e}")))?;

    let mut caveats = Vec::new();
    if let Some(exp) = exp_ms {
        caveats.push(Caveat::exp(exp));
    }
    if let Some(u) = uses {
        caveats.push(Caveat::uses(u));
    }
    if caveats.is_empty() {
        Ok(root)
    } else {
        root.attenuate(caveats)
            .map_err(|e| SqliteRepoError::CapabilityDenied(format!("attenuate failed: {e}")))
    }
}

/// Verify a `lit/cap/1/ed25519` wire token for read-only access to `(device_id, mount_id)`.
///
/// Enforces fail-closed scope narrowing: any scope dimension beyond `device` and `mount`
/// (or a contradictory/empty scope) is rejected so unknown caveats are never ignored.
pub fn verify_sqlite_read(
    wire: &str,
    trusted_issuers: &BTreeSet<String>,
    device_id: &str,
    mount_id: &str,
    now_ms: u64,
    use_tracker: Option<&UseTracker>,
) -> Result<Verified, SqliteRepoError> {
    if wire.is_empty() {
        return Err(SqliteRepoError::CapabilityDenied(
            "missing capability token".into(),
        ));
    }
    if wire.len() > MAX_CAP_WIRE_LEN {
        return Err(SqliteRepoError::CapabilityDenied(
            "capability token exceeds 16 KiB limit".into(),
        ));
    }
    if trusted_issuers.is_empty() {
        return Err(SqliteRepoError::CapabilityDenied(
            "no trusted issuers configured".into(),
        ));
    }

    let grant = cap::verify_wire(wire, now_ms)
        .map_err(|e| SqliteRepoError::CapabilityDenied(format!("token verification failed: {e}")))?;

    if !trusted_issuers.contains(&grant.issuer) {
        return Err(SqliteRepoError::CapabilityDenied(
            "token issuer is not trusted for this device".into(),
        ));
    }
    if !grant.grants(RIGHT_SQLITE_READ) {
        return Err(SqliteRepoError::CapabilityDenied(format!(
            "token does not grant '{RIGHT_SQLITE_READ}'"
        )));
    }
    match grant.unknown_scope_dimensions(SQLITE_KNOWN_SCOPE_DIMENSIONS) {
        None => {
            return Err(SqliteRepoError::CapabilityDenied(
                "token scope is empty due to contradictory constraints".into(),
            ));
        }
        Some(unknown) if !unknown.is_empty() => {
            return Err(SqliteRepoError::CapabilityDenied(format!(
                "token carries unsupported scope dimension(s) {:?} that the SQLite verifier cannot enforce",
                unknown
            )));
        }
        Some(_) => {}
    }
    if grant.scope_exact("device") != Some(device_id) {
        return Err(SqliteRepoError::CapabilityDenied(
            "token scope.device does not match this device".into(),
        ));
    }
    if grant.scope_exact("mount") != Some(mount_id) {
        return Err(SqliteRepoError::CapabilityDenied(
            "token scope.mount does not match requested mount".into(),
        ));
    }
    if let Some(tracker) = use_tracker {
        tracker.check_and_consume(&grant)?;
    }
    Ok(grant)
}
