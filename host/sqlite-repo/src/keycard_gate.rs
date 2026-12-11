//! Keycard gate for mounted SQLite: the agent keys the Keycard Minting
//! Bench and `tools/memex key` mint (`literate_seal::keycard`).
//!
//! A `sqlite:<mount>:<t1>,<t2>` keycard (or an `all` keycard) opens one
//! mount for reading. The gate verifies the chain against the owner's
//! root secret and revocation list, then narrows the mount's table
//! allowlist to the keycard's tables before the query runs. The narrowing
//! is enforced by SQLite itself: `execute_query` installs the allowlist
//! with `sqlite3_set_authorizer` and sets `PRAGMA query_only`, so a table
//! outside the list, an `INSERT` or a `DROP` fails inside SQLite.
//!
//! A keycard that carries a Lina guard is refused here: this gate cannot
//! run Lina, and a guard it cannot evaluate must not be skipped.

use crate::executor::{execute_query, QueryOptions, QueryResult, SqlParam};
use crate::mounts::CallerIdentity;
use crate::{SqliteRepo, SqliteRepoError};
use literate_seal::keycard;
use std::collections::BTreeSet;

fn denied(msg: impl Into<String>) -> SqliteRepoError {
    SqliteRepoError::CapabilityDenied(msg.into())
}

/// The tables a verified keycard may read in `mount_id`, intersected with
/// the mount's own allowlist. Never empty on success.
pub fn keycard_tables(
    token: &str,
    root_secret: &str,
    revoked: &BTreeSet<String>,
    mount_id: &str,
    mount_tables: &BTreeSet<String>,
    now_ms: u64,
) -> Result<BTreeSet<String>, SqliteRepoError> {
    if root_secret.is_empty() {
        return Err(denied("no keycard root secret configured"));
    }
    let k = keycard::verify(token, root_secret, revoked, now_ms).map_err(|e| denied(e.0))?;
    if !k.guards().is_empty() {
        return Err(denied(
            "keycard carries a Lina guard, and this SQLite gate cannot run Lina, so it refuses",
        ));
    }
    let tables = match k.sqlite_tables(mount_id).map_err(|e| denied(e.0))? {
        Some(t) => mount_tables.intersection(&t).cloned().collect(),
        None => mount_tables.clone(),
    };
    if tables.is_empty() {
        return Err(denied("keycard opens no table this mount allows"));
    }
    Ok(tables)
}

impl SqliteRepo {
    /// Verify a keycard for a local agent and run a read-only query with
    /// the mount's table allowlist narrowed to the keycard's tables.
    #[allow(clippy::too_many_arguments)]
    pub fn query_keycard(
        &self,
        mount_id: &str,
        sql: &str,
        params: &[SqlParam],
        token: &str,
        root_secret: &str,
        revoked: &BTreeSet<String>,
        options: &QueryOptions,
        now_ms: u64,
    ) -> Result<QueryResult, SqliteRepoError> {
        let mount = self.registry.get(mount_id)?;
        // Keycards are the owner's own agent keys, presented on this device.
        mount.check_audience(&CallerIdentity::LocalSelf, &self.self_devices, None)?;
        let tables = keycard_tables(token, root_secret, revoked, &mount.id, &mount.allowed_tables, now_ms)?;
        let mut narrowed = mount.clone();
        narrowed.allowed_tables = tables;
        execute_query(&narrowed, sql, params, options)
    }
}
