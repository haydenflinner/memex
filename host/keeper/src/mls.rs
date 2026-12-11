//! MLS public-key directory and per-group handshake ordering.
//!
//! Key packages are public prekey material, but public is not the same as
//! authenticated: every uploaded package carries a small signed binding and a
//! transparency-log payload. The signature itself is checked by the consuming
//! browser (the keeper does not know the person's WebCrypto key); the log makes
//! omission and forked serving detectable.
//!
//! The handshake log is the MLS delivery service's ordering core. It sequences
//! public commit/proposal framing per group and, inside one SQLite immediate
//! transaction, accepts a commit only when its embedded epoch is the group's
//! current epoch. The keeper cannot validate a commit cryptographically — it
//! has no group state — but it can make ordering and one-commit-per-epoch
//! atomic rather than advisory.

use literate_mls::{inspect_handshake, HandshakeKind};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

/// One OpenMLS key package is a few hundred bytes. 8 KiB leaves room for
/// larger future suites without making the directory a blob store.
pub const MAX_PACKAGE_BYTES: usize = 8 * 1024;
/// Commits are small for the groups this spike creates. 64 KiB is far above
/// them while keeping the public endpoint out of the blob-storage business.
pub const MAX_HANDSHAKE_BYTES: usize = 64 * 1024;
/// One person's unpublished supply. A browser replenishes long before this.
pub const MAX_PACKAGES_PER_PERSON: i64 = 128;
/// Directory-wide backstop. Rows are small, but an unauthenticated public
/// write endpoint still needs a hard ceiling.
pub const MAX_PACKAGES_TOTAL: i64 = 20_000;
/// Per-group handshake-log backstop.
pub const MAX_HANDSHAKES_PER_GROUP: i64 = 4096;
/// Rows one fetch serves. Browsers page from `since` when more exist.
pub const HANDSHAKE_PAGE: i64 = 64;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeyPackageBinding {
    pub v: u32,
    pub kind: String,
    pub person: String,
    pub handle: String,
    #[serde(rename = "signAlg")]
    pub sign_alg: String,
    #[serde(rename = "signPub")]
    pub sign_pub: String,
    #[serde(rename = "packageHash")]
    pub package_hash: String,
    pub at: i64,
    pub sig: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeyPackageUpload {
    pub person: String,
    /// base64 (standard alphabet) of the TLS-serialized MLS KeyPackage.
    pub package: String,
    /// Browser-signed public binding between the person/handle key and the
    /// package hash. The consumer verifies the signature after checking the
    /// transparency inclusion proof.
    pub binding: KeyPackageBinding,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeyPackageFetch {
    pub person: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyPackageRow {
    pub package: Vec<u8>,
    pub hash: String,
    /// Canonical JSON of `KeyPackageBinding`; empty for pre-auth spike rows.
    pub binding: String,
    pub at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HandshakeUpload {
    pub person: String,
    /// base64 group id and base64 TLS-serialized MLS commit/proposal.
    pub group: String,
    pub epoch: u64,
    pub body: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HandshakeFetch {
    pub group: String,
    #[serde(default)]
    pub since: u64,
    #[serde(default)]
    pub limit: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandshakeRow {
    pub seq: u64,
    pub kind: String,
    pub epoch: u64,
    pub sender: String,
    pub body: Vec<u8>,
    pub hash: String,
    pub at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandshakeState {
    pub epoch: u64,
    pub seq: u64,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn valid_person(person: &str) -> bool {
    person.len() == 64 && person.bytes().all(|b| b.is_ascii_hexdigit())
}

fn validate_group(group: &[u8]) -> Result<(), String> {
    if group.len() < 8 || group.len() > 1024 {
        return Err("group id must be 8..=1024 bytes".into());
    }
    Ok(())
}

fn validate_binding(person: &str, package: &[u8], binding: &KeyPackageBinding) -> Result<String, String> {
    if binding.v != 1 || binding.kind != "lit.mls-keypackage-binding" {
        return Err("unknown MLS key-package binding kind".into());
    }
    if binding.person != person {
        return Err("key-package binding person does not match upload person".into());
    }
    if binding.handle.is_empty() || binding.handle.len() > 80 || binding.sign_pub.len() > 256 || binding.sig.len() > 512 {
        return Err("key-package binding field is missing or too large".into());
    }
    if binding.sign_alg != "ed25519" && binding.sign_alg != "ecdsa-p256" {
        return Err("unknown key-package binding signature algorithm".into());
    }
    let hash = sha256_hex(package);
    if binding.package_hash != hash {
        return Err("key-package binding hash does not match package bytes".into());
    }
    if binding.at <= 0 {
        return Err("key-package binding timestamp is invalid".into());
    }
    Ok(hash)
}

/// The fixed-order payload committed in the key-transparency chain. This
/// payload commits to the binding and package hash, not to raw private or
/// plaintext material. The package bytes are public and remain fetchable from
/// the directory row itself.
// r[impl mls.auth-service]
pub fn payload_for_keypackage(b: &KeyPackageBinding) -> String {
    serde_json::to_string(&serde_json::json!([
        "lit/mls-keypackage/1",
        "mls-keypackage",
        b.person,
        b.handle,
        b.sign_alg,
        b.sign_pub,
        b.package_hash,
        b.at,
        b.sig
    ]))
    .unwrap_or_default()
}

fn columns(db: &Connection, table: &str) -> rusqlite::Result<HashSet<String>> {
    let mut st = db.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = st.query_map([], |r| r.get::<_, String>(1))?;
    rows.collect()
}

pub fn create(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS mls_keypackages (
             id      INTEGER PRIMARY KEY AUTOINCREMENT,
             person  TEXT NOT NULL,
             package BLOB NOT NULL,
             hash    TEXT NOT NULL DEFAULT '',
             binding TEXT NOT NULL DEFAULT '',
             at      INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS mls_keypackages_person ON mls_keypackages (person, id);
         CREATE TABLE IF NOT EXISTS mls_groups (
             group_id BLOB PRIMARY KEY,
             epoch    INTEGER NOT NULL,
             next_seq INTEGER NOT NULL,
             at       INTEGER NOT NULL
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS mls_handshakes (
             group_id BLOB NOT NULL,
             seq      INTEGER NOT NULL,
             kind     TEXT NOT NULL,
             epoch    INTEGER NOT NULL,
             sender   TEXT NOT NULL,
             body     BLOB NOT NULL,
             hash     TEXT NOT NULL,
             at       INTEGER NOT NULL,
             PRIMARY KEY (group_id, seq),
             UNIQUE (group_id, hash)
         );",
    )?;
    // The first spike schema had only person/package/at. Add the auth columns
    // when opening a keeper db created by that spike; legacy rows stay servable
    // but carry no inclusion evidence and modern clients must refuse them.
    let cols = columns(db, "mls_keypackages")?;
    if !cols.contains("hash") {
        db.execute("ALTER TABLE mls_keypackages ADD COLUMN hash TEXT NOT NULL DEFAULT ''", [])?;
    }
    if !cols.contains("binding") {
        db.execute("ALTER TABLE mls_keypackages ADD COLUMN binding TEXT NOT NULL DEFAULT ''", [])?;
    }
    Ok(())
}

/// Validate and count-check one upload. Insertion and its transparency entry
/// happen in one transaction in `World::mls_keypackage_put`.
pub fn validate_keypackage_upload(
    db: &Connection,
    person: &str,
    package: &[u8],
    binding: &KeyPackageBinding,
) -> Result<String, String> {
    if !valid_person(person) {
        return Err("person must be a 64-character hex id".into());
    }
    if package.len() < 32 || package.len() > MAX_PACKAGE_BYTES {
        return Err(format!("key package must be 32..={MAX_PACKAGE_BYTES} bytes"));
    }
    let hash = validate_binding(person, package, binding)?;
    let for_person: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM mls_keypackages WHERE person = ?1",
            params![person],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if for_person >= MAX_PACKAGES_PER_PERSON {
        return Err("too many unpublished key packages for this person".into());
    }
    let total: i64 = db
        .query_row("SELECT COUNT(*) FROM mls_keypackages", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if total >= MAX_PACKAGES_TOTAL {
        return Err("key package directory is full".into());
    }
    Ok(hash)
}

pub fn insert_keypackage(
    tx: &Transaction<'_>,
    person: &str,
    package: &[u8],
    hash: &str,
    binding_json: &str,
    now_ms: i64,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO mls_keypackages (person, package, hash, binding, at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![person, package, hash, binding_json, now_ms],
    )?;
    Ok(())
}

/// Consume the oldest unpublished package for `person`. Fetching is a one-time
/// handoff: once served, the row is deleted even if the network answer is lost.
pub fn take(db: &Connection, person: &str) -> Result<Option<KeyPackageRow>, String> {
    let row: Option<(i64, Vec<u8>, String, String, i64)> = db
        .query_row(
            "SELECT id, package, hash, binding, at FROM mls_keypackages WHERE person = ?1 ORDER BY id LIMIT 1",
            params![person],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((id, package, hash, binding, at)) = row else { return Ok(None) };
    db.execute("DELETE FROM mls_keypackages WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(Some(KeyPackageRow { package, hash, binding, at }))
}

fn handshake_kind_name(kind: HandshakeKind) -> &'static str {
    match kind {
        HandshakeKind::Commit => "commit",
        HandshakeKind::Proposal => "proposal",
    }
}

/// Append one commit/proposal in the group's total order. The epoch compare,
/// sequence assignment and epoch advancement are one immediate SQLite
/// transaction; concurrent writers cannot both extend the same epoch.
// r[impl mls.delivery-order]
pub fn append_handshake(
    db: &mut Connection,
    person: &str,
    group_id: &[u8],
    declared_epoch: u64,
    body: &[u8],
    now_ms: i64,
) -> Result<(HandshakeRow, bool), String> {
    if !valid_person(person) {
        return Err("person must be a 64-character hex id".into());
    }
    validate_group(group_id)?;
    if body.len() < 16 || body.len() > MAX_HANDSHAKE_BYTES {
        return Err(format!("handshake must be 16..={MAX_HANDSHAKE_BYTES} bytes"));
    }
    let info = inspect_handshake(body).map_err(|e| format!("bad MLS handshake: {e}"))?;
    if info.group_id != group_id {
        return Err("handshake group id does not match the URL/body group".into());
    }
    if info.epoch != declared_epoch {
        return Err(format!("declared epoch {declared_epoch} does not match handshake epoch {}", info.epoch));
    }
    let kind = handshake_kind_name(info.kind);
    let hash = sha256_hex(body);
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT OR IGNORE INTO mls_groups (group_id, epoch, next_seq, at) VALUES (?1, 0, 1, ?2)",
        params![group_id, now_ms],
    )
    .map_err(|e| e.to_string())?;
    if let Some(existing) = tx
        .query_row(
            "SELECT seq, kind, epoch, sender, body, hash, at FROM mls_handshakes WHERE group_id = ?1 AND hash = ?2",
            params![group_id, hash],
            read_handshake,
        )
        .optional()
        .map_err(|e| e.to_string())?
    {
        tx.commit().map_err(|e| e.to_string())?;
        return Ok((existing, true));
    }
    let (current_epoch, next_seq): (i64, i64) = tx
        .query_row(
            "SELECT epoch, next_seq FROM mls_groups WHERE group_id = ?1",
            params![group_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| e.to_string())?;
    if current_epoch < 0 || next_seq <= 0 {
        return Err("keeper handshake group state is corrupt".into());
    }
    if declared_epoch != current_epoch as u64 {
        return Err(format!(
            "{} for epoch {} does not extend current epoch {}",
            kind, declared_epoch, current_epoch
        ));
    }
    let count: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM mls_handshakes WHERE group_id = ?1",
            params![group_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if count >= MAX_HANDSHAKES_PER_GROUP {
        return Err("group handshake log is full".into());
    }
    tx.execute(
        "INSERT INTO mls_handshakes (group_id, seq, kind, epoch, sender, body, hash, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![group_id, next_seq, kind, declared_epoch, person, body, hash, now_ms],
    )
    .map_err(|e| e.to_string())?;
    let new_epoch = if info.kind == HandshakeKind::Commit {
        current_epoch + 1
    } else {
        current_epoch
    };
    let changed = tx
        .execute(
            "UPDATE mls_groups SET epoch = ?1, next_seq = ?2 WHERE group_id = ?3 AND epoch = ?4 AND next_seq = ?5",
            params![new_epoch, next_seq + 1, group_id, current_epoch, next_seq],
        )
        .map_err(|e| e.to_string())?;
    if changed != 1 {
        return Err("group handshake head moved while sequencing".into());
    }
    let row = HandshakeRow {
        seq: next_seq as u64,
        kind: kind.into(),
        epoch: declared_epoch,
        sender: person.into(),
        body: body.to_vec(),
        hash,
        at: now_ms,
    };
    tx.commit().map_err(|e| e.to_string())?;
    Ok((row, false))
}

fn read_handshake(r: &rusqlite::Row<'_>) -> rusqlite::Result<HandshakeRow> {
    Ok(HandshakeRow {
        seq: r.get::<_, i64>(0)?.max(0) as u64,
        kind: r.get(1)?,
        epoch: r.get::<_, i64>(2)?.max(0) as u64,
        sender: r.get(3)?,
        body: r.get(4)?,
        hash: r.get(5)?,
        at: r.get(6)?,
    })
}

/// Serve handshake rows after `since` in strict sequence order, plus the
/// group's current head. Group ids are unguessable capabilities; the rows are
/// public transport ciphertext/public framing, not membership secrets.
// r[impl mls.delivery-order]
pub fn handshakes_after(
    db: &Connection,
    group_id: &[u8],
    since: u64,
    limit: Option<u64>,
) -> Result<(Vec<HandshakeRow>, HandshakeState), String> {
    validate_group(group_id)?;
    let limit = limit.unwrap_or(HANDSHAKE_PAGE as u64).clamp(1, HANDSHAKE_PAGE as u64) as i64;
    let rows = (|| -> rusqlite::Result<Vec<HandshakeRow>> {
        let mut st = db.prepare(
            "SELECT seq, kind, epoch, sender, body, hash, at FROM mls_handshakes WHERE group_id = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
        )?;
        let rows = st.query_map(params![group_id, since as i64, limit], read_handshake)?;
        rows.collect()
    })()
    .map_err(|e| e.to_string())?;
    let state = db
        .query_row(
            "SELECT epoch, next_seq FROM mls_groups WHERE group_id = ?1",
            params![group_id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .map(|(epoch, next_seq)| HandshakeState {
            epoch: epoch.max(0) as u64,
            seq: (next_seq - 1).max(0) as u64,
        })
        .unwrap_or(HandshakeState { epoch: 0, seq: 0 });
    Ok((rows, state))
}

#[cfg(test)]
mod tests {
    use super::*;
    use literate_mls::MlsClient;

    fn binding(person: &str, package: &[u8]) -> KeyPackageBinding {
        KeyPackageBinding {
            v: 1,
            kind: "lit.mls-keypackage-binding".into(),
            person: person.into(),
            handle: "alice".into(),
            sign_alg: "ed25519".into(),
            sign_pub: "pub".into(),
            package_hash: sha256_hex(package),
            at: 1,
            sig: "sig".into(),
        }
    }

    fn put_for_test(db: &Connection, person: &str, package: &[u8], at: i64) {
        let b = binding(person, package);
        let hash = validate_keypackage_upload(db, person, package, &b).unwrap();
        let tx = db.unchecked_transaction().unwrap();
        insert_keypackage(&tx, person, package, &hash, &serde_json::to_string(&b).unwrap(), at).unwrap();
        tx.commit().unwrap();
    }

    #[test]
    fn packages_are_served_once_in_upload_order() {
        let db = Connection::open_in_memory().unwrap();
        create(&db).unwrap();
        let person = &"ab".repeat(32);
        put_for_test(&db, person, &[1u8; 64], 1);
        put_for_test(&db, person, &[2u8; 64], 2);
        assert_eq!(take(&db, person).unwrap().unwrap().package, vec![1u8; 64]);
        assert_eq!(take(&db, person).unwrap().unwrap().package, vec![2u8; 64]);
        assert!(take(&db, person).unwrap().is_none());
    }

    #[test]
    fn caps_shape_and_binding_hash_are_enforced() {
        let db = Connection::open_in_memory().unwrap();
        create(&db).unwrap();
        let person = &"cd".repeat(32);
        let package = vec![1u8; 64];
        assert!(validate_keypackage_upload(&db, "not-a-person", &package, &binding(person, &package)).is_err());
        assert!(validate_keypackage_upload(&db, person, &[1u8; 3], &binding(person, &[1u8; 3])).is_err());
        assert!(validate_keypackage_upload(&db, person, &vec![1u8; MAX_PACKAGE_BYTES + 1], &binding(person, &package)).is_err());
        let mut wrong = binding(person, &package);
        wrong.package_hash = "00".repeat(32);
        assert!(validate_keypackage_upload(&db, person, &package, &wrong).is_err());
    }

    struct Party(MlsClient);
    impl Party {
        fn new(name: &str) -> Self {
            Self(MlsClient::new(name.as_bytes()).unwrap())
        }
    }

    fn ordered_group(db: &mut Connection) -> (Vec<u8>, MlsClient, MlsClient, Vec<u8>, Vec<u8>) {
        let mut alice = MlsClient::new(b"alice").unwrap();
        let mut bob = MlsClient::new(b"bob").unwrap();
        let dave = Party::new("dave");
        let eve = Party::new("eve");
        let group = alice.create_group().unwrap();
        let add = alice.add_member(&group, &bob.key_package().unwrap()).unwrap();
        append_handshake(db, &"aa".repeat(32), &group, 0, &add.commit, 1).unwrap();
        alice.merge_pending_commit(&group).unwrap();
        bob.process(&add.welcome).unwrap();
        (group, alice, bob, dave.0.key_package().unwrap(), eve.0.key_package().unwrap())
    }

    #[test]
    // r[verify mls.delivery-order]
    fn competing_same_epoch_commits_have_exactly_one_winner() {
        let mut db = Connection::open_in_memory().unwrap();
        create(&db).unwrap();
        let (group, mut alice, mut bob, dave_pkg, eve_pkg) = ordered_group(&mut db);
        let a = alice.add_member(&group, &dave_pkg).unwrap();
        let b = bob.add_member(&group, &eve_pkg).unwrap();
        let pa = "aa".repeat(32);
        let pb = "bb".repeat(32);
        let first = append_handshake(&mut db, &pa, &group, 1, &a.commit, 10).unwrap();
        assert!(!first.1);
        assert_eq!(first.0.seq, 2);
        let second = append_handshake(&mut db, &pb, &group, 1, &b.commit, 11);
        assert!(second.is_err(), "same-epoch fork must lose: {second:?}");
        let dup = append_handshake(&mut db, &pa, &group, 1, &a.commit, 12).unwrap();
        assert!(dup.1, "exact retry is idempotent, not a fork");
        let (rows, state) = handshakes_after(&db, &group, 0, None).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].seq, 2);
        assert_eq!(state.epoch, 2);
        assert_eq!(state.seq, 2);
    }

    #[test]
    // r[verify mls.delivery-order]
    fn wrong_epoch_and_foreign_bytes_are_rejected_without_rows() {
        let mut db = Connection::open_in_memory().unwrap();
        create(&db).unwrap();
        let (group, mut alice, _bob, dave_pkg, _eve_pkg) = ordered_group(&mut db);
        let a = alice.add_member(&group, &dave_pkg).unwrap();
        let p = "aa".repeat(32);
        // Move the keeper head forward artificially: this valid epoch-one
        // commit is now stale and must not extend epoch two.
        db.execute("UPDATE mls_groups SET epoch = 2 WHERE group_id = ?1", params![&group]).unwrap();
        assert!(append_handshake(&mut db, &p, &group, 1, &a.commit, 10).is_err());
        assert!(append_handshake(&mut db, &p, &group, 1, b"not tls", 10).is_err());
        let (rows, state) = handshakes_after(&db, &group, 0, None).unwrap();
        assert_eq!(rows.len(), 1, "only the ordered setup commit is present");
        assert_eq!(state.epoch, 2);
    }
}
