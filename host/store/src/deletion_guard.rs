//! Separate SQLite deletion-guard key store (`PRAGMA secure_delete = ON`).
//!
//! Per-event AES-256-GCM opening keys live in their own SQLite database,
//! strictly separate from encrypted event backup blobs. Shredding an event
//! key overwrites its key bytes in place with zeroes and deletes the row
//! under `PRAGMA secure_delete = ON`, then records the event id in
//! `shred_log` so the same key cannot be silently restored or re-inserted.
//! Restoring an older encrypted event backup leaves live events readable
//! while shredded events remain permanently unreadable.

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::atomic::{compiler_fence, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Fixed byte length of a per-event AES-256-GCM opening key.
pub const EVENT_KEY_LEN: usize = 32;
/// Fixed byte length of a random AES-256-GCM nonce prepended to ciphertext.
pub const NONCE_LEN: usize = 12;
/// Fixed byte length of the AES-256-GCM authentication tag.
pub const TAG_LEN: usize = 16;

/// Errors returned by [`DeletionGuardKeyStore`].
#[derive(Debug, thiserror::Error)]
pub enum DeletionGuardError {
    #[error("event id must not be empty")]
    EmptyEventId,
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("PRAGMA secure_delete could not be enabled (got {0})")]
    SecureDeleteDisabled(i64),
    #[error("entropy failure: {0}")]
    Entropy(String),
    #[error("event key has been permanently shredded: {0}")]
    KeyShredded(String),
    #[error("event key not found: {0}")]
    KeyMissing(String),
    #[error("stored key for {0} has invalid length {1}")]
    BadStoredKeyLen(String, usize),
    #[error("ciphertext too short (got {0} bytes, need at least {1})")]
    CiphertextTooShort(usize, usize),
    #[error("AEAD encryption failed")]
    EncryptFailed,
    #[error("AEAD decryption failed (wrong key, wrong event id, or tampered ciphertext)")]
    DecryptFailed,
}

/// Separate key store backing cryptographic erasure across backup restores.
// r[impl fed.deletion-guard]
pub struct DeletionGuardKeyStore {
    db: Connection,
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn zero_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        // SAFETY: `b` is a valid, aligned, uniquely borrowed byte.
        unsafe {
            std::ptr::write_volatile(b, 0u8);
        }
    }
    compiler_fence(Ordering::SeqCst);
}

fn validate_event_id(event_id: &str) -> Result<(), DeletionGuardError> {
    if event_id.trim().is_empty() {
        return Err(DeletionGuardError::EmptyEventId);
    }
    Ok(())
}

impl DeletionGuardKeyStore {
    /// Open or create a dedicated deletion-guard SQLite key store at `path`.
    ///
    /// Uses `PRAGMA journal_mode = DELETE`, `PRAGMA synchronous = FULL`, and
    /// `PRAGMA secure_delete = ON` so deleted key bytes are overwritten in the
    /// main database file immediately with no lingering WAL frames.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DeletionGuardError> {
        let p = path.as_ref();
        crate::create_parent(p).map_err(|e| {
            DeletionGuardError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        let db = Connection::open(p)?;
        Self::init(db)
    }

    /// Open an isolated in-memory deletion-guard key store (for tests).
    pub fn open_in_memory() -> Result<Self, DeletionGuardError> {
        let db = Connection::open_in_memory()?;
        Self::init(db)
    }

    fn init(db: Connection) -> Result<Self, DeletionGuardError> {
        db.pragma_update(None, "journal_mode", "DELETE")?;
        db.pragma_update(None, "synchronous", "FULL")?;
        db.pragma_update(None, "secure_delete", "ON")?;
        let mode: i64 = db.query_row("PRAGMA secure_delete", [], |r| r.get(0))?;
        if mode != 1 {
            return Err(DeletionGuardError::SecureDeleteDisabled(mode));
        }
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS event_keys (
                 event_id   TEXT PRIMARY KEY,
                 key_bytes  BLOB NOT NULL,
                 created_at INTEGER NOT NULL
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS shred_log (
                 event_id    TEXT PRIMARY KEY,
                 shredded_at INTEGER NOT NULL
             ) WITHOUT ROWID;",
        )?;
        Ok(Self { db })
    }

    /// Return whether SQLite reports `PRAGMA secure_delete = 1` (ON).
    pub fn is_secure_delete_on(&self) -> Result<bool, DeletionGuardError> {
        let mode: i64 = self
            .db
            .query_row("PRAGMA secure_delete", [], |r| r.get(0))?;
        Ok(mode == 1)
    }

    /// Return whether `event_id` has been permanently shredded.
    pub fn is_shredded(&self, event_id: &str) -> Result<bool, DeletionGuardError> {
        validate_event_id(event_id)?;
        let hit: Option<i64> = self
            .db
            .query_row(
                "SELECT 1 FROM shred_log WHERE event_id = ?1",
                params![event_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(hit.is_some())
    }

    /// Store a per-event 32-byte opening key. Refuses previously shredded ids.
    pub fn store_event_key(
        &self,
        event_id: &str,
        key: &[u8; EVENT_KEY_LEN],
    ) -> Result<(), DeletionGuardError> {
        validate_event_id(event_id)?;
        if self.is_shredded(event_id)? {
            return Err(DeletionGuardError::KeyShredded(event_id.to_string()));
        }
        self.db.execute(
            "INSERT INTO event_keys (event_id, key_bytes, created_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(event_id) DO UPDATE SET key_bytes = excluded.key_bytes",
            params![event_id, key.as_slice(), now_secs()],
        )?;
        Ok(())
    }

    /// Fetch the opening key for `event_id`, or `None` if missing or shredded.
    pub fn get_event_key(
        &self,
        event_id: &str,
    ) -> Result<Option<[u8; EVENT_KEY_LEN]>, DeletionGuardError> {
        validate_event_id(event_id)?;
        if self.is_shredded(event_id)? {
            return Ok(None);
        }
        let raw: Option<Vec<u8>> = self
            .db
            .query_row(
                "SELECT key_bytes FROM event_keys WHERE event_id = ?1",
                params![event_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(mut bytes) = raw else {
            return Ok(None);
        };
        if bytes.len() != EVENT_KEY_LEN {
            let len = bytes.len();
            zero_bytes(&mut bytes);
            return Err(DeletionGuardError::BadStoredKeyLen(
                event_id.to_string(),
                len,
            ));
        }
        let mut key = [0u8; EVENT_KEY_LEN];
        key.copy_from_slice(&bytes);
        zero_bytes(&mut bytes);
        Ok(Some(key))
    }

    /// Zero and delete the opening key for `event_id` under `secure_delete = ON`.
    ///
    /// Returns `true` if a live key row existed and was destroyed.
    pub fn shred_event_key(&self, event_id: &str) -> Result<bool, DeletionGuardError> {
        validate_event_id(event_id)?;
        let tx = self.db.unchecked_transaction()?;
        let zeroes = [0u8; EVENT_KEY_LEN];
        let overwritten = tx.execute(
            "UPDATE event_keys SET key_bytes = ?1 WHERE event_id = ?2",
            params![zeroes.as_slice(), event_id],
        )?;
        tx.execute(
            "DELETE FROM event_keys WHERE event_id = ?1",
            params![event_id],
        )?;
        tx.execute(
            "INSERT INTO shred_log (event_id, shredded_at)
             VALUES (?1, ?2)
             ON CONFLICT(event_id) DO UPDATE SET shredded_at = excluded.shredded_at",
            params![event_id, now_secs()],
        )?;
        tx.commit()?;
        Ok(overwritten > 0)
    }

    /// Number of live (unshredded) keys currently held.
    pub fn live_key_count(&self) -> Result<usize, DeletionGuardError> {
        let count: i64 = self
            .db
            .query_row("SELECT COUNT(*) FROM event_keys", [], |r| r.get(0))?;
        Ok(count.max(0) as usize)
    }

    /// Number of event ids recorded as permanently shredded.
    pub fn shredded_count(&self) -> Result<usize, DeletionGuardError> {
        let count: i64 = self
            .db
            .query_row("SELECT COUNT(*) FROM shred_log", [], |r| r.get(0))?;
        Ok(count.max(0) as usize)
    }

    /// Seal `plaintext` under `event_id`'s key using AES-256-GCM.
    ///
    /// Generates and persists a fresh 32-byte key when `event_id` has no live
    /// key yet. Returns `[12-byte nonce][ciphertext + 16-byte tag]` suitable
    /// for storage in a separate backup blob store.
    pub fn seal_event(
        &self,
        event_id: &str,
        plaintext: &[u8],
    ) -> Result<Vec<u8>, DeletionGuardError> {
        validate_event_id(event_id)?;
        if self.is_shredded(event_id)? {
            return Err(DeletionGuardError::KeyShredded(event_id.to_string()));
        }
        let mut key = match self.get_event_key(event_id)? {
            Some(existing) => existing,
            None => {
                let mut fresh = [0u8; EVENT_KEY_LEN];
                getrandom::fill(&mut fresh)
                    .map_err(|e| DeletionGuardError::Entropy(e.to_string()))?;
                self.store_event_key(event_id, &fresh)?;
                fresh
            }
        };
        let mut nonce = [0u8; NONCE_LEN];
        if let Err(e) = getrandom::fill(&mut nonce) {
            zero_bytes(&mut key);
            return Err(DeletionGuardError::Entropy(e.to_string()));
        }
        let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| {
            zero_bytes(&mut key);
            DeletionGuardError::EncryptFailed
        })?;
        let sealed = cipher.encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad: event_id.as_bytes(),
            },
        );
        zero_bytes(&mut key);
        let ct = sealed.map_err(|_| DeletionGuardError::EncryptFailed)?;
        let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        Ok(out)
    }

    /// Decrypt a ciphertext produced by [`Self::seal_event`] for `event_id`.
    ///
    /// Fails closed with [`DeletionGuardError::KeyShredded`] once the event
    /// key has been shredded, even when an earlier ciphertext backup is restored.
    pub fn open_event(
        &self,
        event_id: &str,
        ciphertext: &[u8],
    ) -> Result<Vec<u8>, DeletionGuardError> {
        validate_event_id(event_id)?;
        if self.is_shredded(event_id)? {
            return Err(DeletionGuardError::KeyShredded(event_id.to_string()));
        }
        let mut key = self
            .get_event_key(event_id)?
            .ok_or_else(|| DeletionGuardError::KeyMissing(event_id.to_string()))?;
        if ciphertext.len() < NONCE_LEN + TAG_LEN {
            zero_bytes(&mut key);
            return Err(DeletionGuardError::CiphertextTooShort(
                ciphertext.len(),
                NONCE_LEN + TAG_LEN,
            ));
        }
        let (nonce, body) = ciphertext.split_at(NONCE_LEN);
        let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| {
            zero_bytes(&mut key);
            DeletionGuardError::DecryptFailed
        })?;
        let opened = cipher.decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: body,
                aad: event_id.as_bytes(),
            },
        );
        zero_bytes(&mut key);
        opened.map_err(|_| DeletionGuardError::DecryptFailed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn temp_db_path(label: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("lit-dg-{label}-{}.sqlite", uuid::Uuid::new_v4()))
    }

    // r[verify fed.deletion-guard]
    #[test]
    fn secure_delete_pragma_is_enforced() {
        let path = temp_db_path("pragma");
        let ks = DeletionGuardKeyStore::open(&path).unwrap();
        assert!(ks.is_secure_delete_on().unwrap());
        let _ = std::fs::remove_file(&path);
    }

    // r[verify fed.deletion-guard]
    #[test]
    fn backup_restore_keeps_live_events_and_erases_shredded_events() {
        let path = temp_db_path("restore");
        let secret_key = [0xA7u8; EVENT_KEY_LEN];

        let mut backup_blobs: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        {
            let ks = DeletionGuardKeyStore::open(&path).unwrap();
            let ct_keep = ks
                .seal_event("ev-keep-1", b"Flight confirmed for Tuesday 09:30")
                .unwrap();
            ks.store_event_key("ev-secret-2", &secret_key).unwrap();
            let ct_secret = ks
                .seal_event("ev-secret-2", b"Door code rotated: 4829")
                .unwrap();
            backup_blobs.insert("ev-keep-1".into(), ct_keep);
            backup_blobs.insert("ev-secret-2".into(), ct_secret);

            assert_eq!(
                ks.open_event("ev-keep-1", &backup_blobs["ev-keep-1"])
                    .unwrap(),
                b"Flight confirmed for Tuesday 09:30"
            );
            assert_eq!(
                ks.open_event("ev-secret-2", &backup_blobs["ev-secret-2"])
                    .unwrap(),
                b"Door code rotated: 4829"
            );

            assert!(ks.shred_event_key("ev-secret-2").unwrap());
            assert!(ks.get_event_key("ev-secret-2").unwrap().is_none());
            assert!(ks.is_shredded("ev-secret-2").unwrap());
            assert_eq!(ks.live_key_count().unwrap(), 1);
            assert_eq!(ks.shredded_count().unwrap(), 1);
        }

        // Verify the raw SQLite file no longer retains the shredded key bytes.
        let disk_bytes = std::fs::read(&path).unwrap();
        assert!(
            !disk_bytes
                .windows(EVENT_KEY_LEN)
                .any(|w| w == secret_key.as_slice()),
            "shredded key bytes persisted in SQLite file"
        );

        // Re-open the key store and simulate restoring the pre-shred event backup.
        let restored_ks = DeletionGuardKeyStore::open(&path).unwrap();
        assert_eq!(
            restored_ks
                .open_event("ev-keep-1", &backup_blobs["ev-keep-1"])
                .unwrap(),
            b"Flight confirmed for Tuesday 09:30"
        );
        let err = restored_ks
            .open_event("ev-secret-2", &backup_blobs["ev-secret-2"])
            .unwrap_err();
        assert!(matches!(err, DeletionGuardError::KeyShredded(_)));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn aad_binding_and_shred_reinsertion_guards() {
        let ks = DeletionGuardKeyStore::open_in_memory().unwrap();
        let ct = ks.seal_event("ev-a", b"circle note").unwrap();
        let err = ks.open_event("ev-b", &ct).unwrap_err();
        assert!(matches!(err, DeletionGuardError::KeyMissing(_)));

        ks.store_event_key("ev-b", &[0x11u8; EVENT_KEY_LEN])
            .unwrap();
        let err = ks.open_event("ev-b", &ct).unwrap_err();
        assert!(matches!(err, DeletionGuardError::DecryptFailed));

        assert!(ks.shred_event_key("ev-a").unwrap());
        let err = ks
            .store_event_key("ev-a", &[0x22u8; EVENT_KEY_LEN])
            .unwrap_err();
        assert!(matches!(err, DeletionGuardError::KeyShredded(_)));
    }
}
