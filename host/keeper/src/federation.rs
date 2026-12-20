//! Work <-> Home selective federation with real Ed25519 signatures.
//!
//! Implements the keeper-side authority and transport surface for:
//!   - Two-tier `AccountRecord` hash-chains (`Genesis`, `DelegateDevice`,
//!     `RevokeDevice`, `MigrateHome`, `RotateRoot`) with monotonic device
//!     write counters and deterministic `ForkEvidence` rejection.
//!   - Authority-signed per-Circle `HostPermit` tokens.
//!   - Per-Home peering policy (`deny_all`, `allow_list`, `block_list`).
//!   - Delivery handling returning receiver-signed `AcceptanceReceipt`s
//!     persisted in SQLite before any outbox clear is permitted.
//!
//! All signatures use real Ed25519 via `literate_seal::identity::IdentityKey`
//! (zero new crates). State lives in `keeper.db` (which already enforces
//! `PRAGMA secure_delete = ON`).

use crate::{now_ms, World};
use literate_seal::identity::{verify_sig, IdentityKey};
use literate_seal::{hex_lower, unhex};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// Canonical previous hash for a genesis record.
pub const ZERO_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

const ACCOUNT_SIG_DOMAIN: &[u8] = b"fed/account-record/1\0";
const DEVICE_SIG_DOMAIN: &[u8] = b"fed/device-write/1\0";
const PERMIT_SIG_DOMAIN: &[u8] = b"fed/host-permit/1\0";
const RECEIPT_SIG_DOMAIN: &[u8] = b"fed/acceptance-receipt/1\0";

/// Create federation tables inside `keeper.db`. Called from `World::open`.
pub(crate) fn create(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS fed_account_records (
             account_id  TEXT NOT NULL,
             seq         INTEGER NOT NULL,
             record_hash TEXT NOT NULL,
             prev_hash   TEXT NOT NULL,
             kind        TEXT NOT NULL,
             root_pub    TEXT NOT NULL,
             home_id     TEXT NOT NULL,
             home_ep     TEXT NOT NULL,
             record_json TEXT NOT NULL,
             PRIMARY KEY (account_id, seq)
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS fed_devices (
             account_id   TEXT NOT NULL,
             device_id    TEXT NOT NULL,
             device_pub   TEXT NOT NULL,
             active       INTEGER NOT NULL,
             last_counter INTEGER NOT NULL,
             PRIMARY KEY (account_id, device_id)
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS fed_forks (
             id               INTEGER PRIMARY KEY AUTOINCREMENT,
             account_id       TEXT NOT NULL,
             seq              INTEGER NOT NULL,
             expected_prev    TEXT NOT NULL,
             got_prev         TEXT NOT NULL,
             existing_hash    TEXT NOT NULL,
             conflicting_hash TEXT NOT NULL,
             reason           TEXT NOT NULL,
             created_at       INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS fed_permits (
             permit_id    TEXT PRIMARY KEY,
             issuer_home  TEXT NOT NULL,
             peer_home    TEXT NOT NULL,
             revoked      INTEGER NOT NULL,
             expires_at   INTEGER NOT NULL,
             permit_json  TEXT NOT NULL
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS fed_peering (
             peer_home  TEXT PRIMARY KEY,
             status     TEXT NOT NULL,
             updated_at INTEGER NOT NULL
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS fed_policy (
             k TEXT PRIMARY KEY,
             v TEXT NOT NULL
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS fed_receipts (
             msg_id      TEXT PRIMARY KEY,
             receipt_id  TEXT NOT NULL,
             sig_hex     TEXT NOT NULL,
             accepted_at INTEGER NOT NULL,
             body_json   TEXT NOT NULL
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS fed_outbox (
             msg_id     TEXT PRIMARY KEY,
             status     TEXT NOT NULL,
             receipt_id TEXT NOT NULL,
             item_json  TEXT NOT NULL,
             updated_at INTEGER NOT NULL
         ) WITHOUT ROWID;",
    )
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex_lower(&Sha256::digest(bytes))
}

fn sign_domain_hex(key: &IdentityKey, domain: &[u8], body: &str) -> String {
    let mut msg = Vec::with_capacity(domain.len() + body.len());
    msg.extend_from_slice(domain);
    msg.extend_from_slice(body.as_bytes());
    hex_lower(&key.sign(&msg).to_bytes())
}

fn verify_domain_hex(pub_hex: &str, domain: &[u8], body: &str, sig_hex: &str) -> bool {
    let Ok(sig) = unhex(sig_hex) else {
        return false;
    };
    let mut msg = Vec::with_capacity(domain.len() + body.len());
    msg.extend_from_slice(domain);
    msg.extend_from_slice(body.as_bytes());
    verify_sig(pub_hex, &msg, &sig).is_ok()
}

/// Derive a deterministic account identifier from an Ed25519 root public key.
pub fn account_id_from_root(root_pub_hex: &str) -> String {
    format!("acct:{}", &sha256_hex(root_pub_hex.as_bytes())[..16])
}

/// Kind of record in a two-tier account identity hash-chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountRecordKind {
    Genesis,
    DelegateDevice,
    RevokeDevice,
    MigrateHome,
    RotateRoot,
}

impl AccountRecordKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AccountRecordKind::Genesis => "genesis",
            AccountRecordKind::DelegateDevice => "delegate_device",
            AccountRecordKind::RevokeDevice => "revoke_device",
            AccountRecordKind::MigrateHome => "migrate_home",
            AccountRecordKind::RotateRoot => "rotate_root",
        }
    }
}

/// One root-signed record in the monotonic account identity hash-chain.
// r[impl fed.account-chain]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountRecord {
    pub account_id: String,
    pub seq: u64,
    pub prev_hash: String,
    pub kind: AccountRecordKind,
    pub root_pub: String,
    pub next_root_pub: Option<String>,
    pub device_id: String,
    pub device_pub: String,
    pub home_id: String,
    pub home_endpoint: String,
    pub issued_at: i64,
    pub sig_hex: String,
    pub record_hash: String,
}

impl AccountRecord {
    pub fn canonical_body(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.account_id,
            self.seq,
            self.prev_hash,
            self.kind.as_str(),
            self.root_pub,
            self.next_root_pub.as_deref().unwrap_or(""),
            self.device_id,
            self.device_pub,
            self.home_id,
            self.home_endpoint,
            self.issued_at
        )
    }

    pub fn compute_hash(&self) -> String {
        sha256_hex(self.canonical_body().as_bytes())
    }

    /// Sign and hash this record with the offline Ed25519 root key.
    pub fn sign_with(mut self, root_key: &IdentityKey) -> Self {
        self.root_pub = root_key.device_id();
        if self.account_id.is_empty() {
            self.account_id = account_id_from_root(&self.root_pub);
        }
        let body = self.canonical_body();
        self.record_hash = sha256_hex(body.as_bytes());
        self.sig_hex = sign_domain_hex(root_key, ACCOUNT_SIG_DOMAIN, &body);
        self
    }

    /// Verify canonical hash and Ed25519 root signature against `trusted_root_pub`.
    pub fn verify_sig(&self, trusted_root_pub: &str) -> Result<(), String> {
        if self.root_pub != trusted_root_pub {
            return Err("root_pub_mismatch".into());
        }
        let expected_hash = self.compute_hash();
        if self.record_hash != expected_hash {
            return Err("record_hash_mismatch".into());
        }
        if !verify_domain_hex(
            trusted_root_pub,
            ACCOUNT_SIG_DOMAIN,
            &self.canonical_body(),
            &self.sig_hex,
        ) {
            return Err("invalid_root_signature".into());
        }
        Ok(())
    }
}

/// Signed write envelope produced by a delegated device key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceWriteEnvelope {
    pub account_id: String,
    pub device_id: String,
    pub device_pub: String,
    pub counter: u64,
    pub circle_id: String,
    pub payload_hash: String,
    pub sig_hex: String,
}

impl DeviceWriteEnvelope {
    pub fn canonical_body(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}",
            self.account_id,
            self.device_id,
            self.device_pub,
            self.counter,
            self.circle_id,
            self.payload_hash
        )
    }

    pub fn sign_with(mut self, device_key: &IdentityKey) -> Self {
        self.device_pub = device_key.device_id();
        self.sig_hex = sign_domain_hex(device_key, DEVICE_SIG_DOMAIN, &self.canonical_body());
        self
    }
}

/// Evidence emitted when a conflicting record or bad `prev_hash` is rejected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForkEvidence {
    pub account_id: String,
    pub seq: u64,
    pub expected_prev_hash: String,
    pub got_prev_hash: String,
    pub existing_hash: String,
    pub conflicting_hash: String,
    pub reason: String,
}

/// Result of attempting to apply one [`AccountRecord`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountApplyOutcome {
    pub ok: bool,
    pub account_id: String,
    pub head_seq: Option<u64>,
    pub head_hash: Option<String>,
    pub home_id: Option<String>,
    pub error: Option<String>,
    pub fork: Option<ForkEvidence>,
}

/// Scope carried inside an authority-signed [`HostPermit`].
// r[impl fed.host-permit]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermitScope {
    pub circles: Vec<String>,
    pub contacts: Vec<String>,
    pub pages: Vec<String>,
    pub can_read: bool,
    pub can_write: bool,
}

/// Authority-signed Ed25519 token granting a peer Home bounded Circle access.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPermit {
    pub permit_id: String,
    pub issuer_account: String,
    pub issuer_home: String,
    pub issuer_pub: String,
    pub peer_home: String,
    pub scope: PermitScope,
    pub issued_at: i64,
    pub expires_at: i64,
    pub revoked: bool,
    pub sig_hex: String,
}

impl HostPermit {
    pub fn canonical_body(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.permit_id,
            self.issuer_account,
            self.issuer_home,
            self.issuer_pub,
            self.peer_home,
            self.scope.circles.join(","),
            self.scope.contacts.join(","),
            self.scope.pages.join(","),
            self.scope.can_read,
            self.scope.can_write,
            self.issued_at,
            self.expires_at
        )
    }

    /// Mint and Ed25519-sign a `HostPermit`.
    pub fn mint(
        issuer_key: &IdentityKey,
        issuer_account: &str,
        issuer_home: &str,
        peer_home: &str,
        scope: PermitScope,
        issued_at: i64,
        expires_at: i64,
    ) -> Self {
        let issuer_pub = issuer_key.device_id();
        let pid_src =
            format!("{issuer_account}|{issuer_home}|{peer_home}|{issued_at}|{expires_at}");
        let permit_id = format!("hp:{}", &sha256_hex(pid_src.as_bytes())[..16]);
        let mut p = HostPermit {
            permit_id,
            issuer_account: issuer_account.to_string(),
            issuer_home: issuer_home.to_string(),
            issuer_pub,
            peer_home: peer_home.to_string(),
            scope,
            issued_at,
            expires_at,
            revoked: false,
            sig_hex: String::new(),
        };
        p.sig_hex = sign_domain_hex(issuer_key, PERMIT_SIG_DOMAIN, &p.canonical_body());
        p
    }

    pub fn verify(&self, peer_home: &str, at_secs: i64) -> Result<(), &'static str> {
        if self.revoked {
            return Err("permit_revoked");
        }
        if self.peer_home != peer_home {
            return Err("wrong_peer_home");
        }
        if at_secs < self.issued_at || at_secs >= self.expires_at {
            return Err("permit_expired");
        }
        if !verify_domain_hex(
            &self.issuer_pub,
            PERMIT_SIG_DOMAIN,
            &self.canonical_body(),
            &self.sig_hex,
        ) {
            return Err("invalid_permit_signature");
        }
        Ok(())
    }

    pub fn allows_circle(&self, circle_id: &str) -> bool {
        self.scope.circles.iter().any(|c| c == circle_id)
    }

    pub fn allows_contact(&self, contact: &str) -> bool {
        self.scope.contacts.iter().any(|c| c == contact)
    }

    pub fn allows_page(&self, page: &str) -> bool {
        self.scope.pages.iter().any(|p| p == page)
    }
}

/// Per-Home peering policy mode.
// r[impl fed.peering-policy]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeeringMode {
    DenyAll,
    AllowList,
    BlockList,
}

impl PeeringMode {
    pub fn as_str(self) -> &'static str {
        match self {
            PeeringMode::DenyAll => "deny_all",
            PeeringMode::AllowList => "allow_list",
            PeeringMode::BlockList => "block_list",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "deny_all" => Some(PeeringMode::DenyAll),
            "allow_list" => Some(PeeringMode::AllowList),
            "block_list" => Some(PeeringMode::BlockList),
            _ => None,
        }
    }
}

/// Request sent to `POST /v1/fed/peering`.
#[derive(Debug, Clone, Deserialize)]
pub struct PeeringUpdate {
    pub mode: Option<PeeringMode>,
    pub allow_home: Option<String>,
    pub block_home: Option<String>,
    pub remove_home: Option<String>,
}

/// Inbound federated delivery payload sent to `POST /v1/fed/deliver`.
// r[impl fed.outbox-receipt]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeliveryRequest {
    pub msg_id: String,
    pub event_id: String,
    pub circle_id: String,
    pub payload_hash: String,
    pub from_home: String,
    pub to_home: String,
    pub permit_id: String,
    pub sent_at: i64,
}

/// Receiver-signed Ed25519 acceptance receipt persisted before outbox clear.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceReceipt {
    pub receipt_id: String,
    pub msg_id: String,
    pub event_id: String,
    pub payload_hash: String,
    pub from_home: String,
    pub to_home: String,
    pub accepted_at: i64,
    pub receiver_home_pub: String,
    pub sig_hex: String,
}

impl AcceptanceReceipt {
    pub fn canonical_body(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            self.receipt_id,
            self.msg_id,
            self.event_id,
            self.payload_hash,
            self.from_home,
            self.to_home,
            self.accepted_at,
            self.receiver_home_pub
        )
    }

    pub fn sign_for(receiver_key: &IdentityKey, req: &DeliveryRequest, accepted_at: i64) -> Self {
        let rid_src = format!("rcpt|{}|{}|{}", req.msg_id, req.to_home, accepted_at);
        let receipt_id = format!("rcpt:{}", &sha256_hex(rid_src.as_bytes())[..16]);
        let mut rcpt = AcceptanceReceipt {
            receipt_id,
            msg_id: req.msg_id.clone(),
            event_id: req.event_id.clone(),
            payload_hash: req.payload_hash.clone(),
            from_home: req.from_home.clone(),
            to_home: req.to_home.clone(),
            accepted_at,
            receiver_home_pub: receiver_key.device_id(),
            sig_hex: String::new(),
        };
        rcpt.sig_hex = sign_domain_hex(receiver_key, RECEIPT_SIG_DOMAIN, &rcpt.canonical_body());
        rcpt
    }

    pub fn verify(&self, trusted_receiver_pub: &str) -> bool {
        if self.receiver_home_pub != trusted_receiver_pub {
            return false;
        }
        verify_domain_hex(
            trusted_receiver_pub,
            RECEIPT_SIG_DOMAIN,
            &self.canonical_body(),
            &self.sig_hex,
        )
    }
}

/// Outbound delivery item guarded by receipt persistence before clear.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboxRecord {
    pub msg_id: String,
    pub event_id: String,
    pub circle_id: String,
    pub payload_hash: String,
    pub from_home: String,
    pub to_home: String,
    pub status: String,
    pub receipt_id: String,
}

fn db_get_policy_mode(db: &Connection) -> PeeringMode {
    db.query_row("SELECT v FROM fed_policy WHERE k = 'mode'", [], |r| {
        r.get::<_, String>(0)
    })
    .ok()
    .and_then(|s| PeeringMode::parse(&s))
    .unwrap_or(PeeringMode::AllowList)
}

fn db_list_peering(db: &Connection, status: &str) -> Vec<String> {
    let Ok(mut st) =
        db.prepare("SELECT peer_home FROM fed_peering WHERE status = ?1 ORDER BY peer_home ASC")
    else {
        return Vec::new();
    };
    st.query_map(params![status], |r| r.get(0))
        .ok()
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
}

fn db_evaluate_peering(db: &Connection, peer_home: &str) -> Result<(), &'static str> {
    let status: Option<String> = db
        .query_row(
            "SELECT status FROM fed_peering WHERE peer_home = ?1",
            params![peer_home],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| "peering_db_error")?;
    if status.as_deref() == Some("block") {
        return Err("peer_blocked");
    }
    match db_get_policy_mode(db) {
        PeeringMode::DenyAll => Err("peering_denied_all"),
        PeeringMode::AllowList => {
            if status.as_deref() == Some("allow") {
                Ok(())
            } else {
                Err("peer_not_allowlisted")
            }
        }
        PeeringMode::BlockList => Ok(()),
    }
}

fn db_apply_account_record(db: &Connection, rec: &AccountRecord) -> AccountApplyOutcome {
    let head: Option<(i64, String, String, String)> = db
        .query_row(
            "SELECT seq, record_hash, root_pub, home_id
             FROM fed_account_records
             WHERE account_id = ?1
             ORDER BY seq DESC
             LIMIT 1",
            params![rec.account_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .unwrap_or(None);

    let trusted_root = head
        .as_ref()
        .map(|(_, _, rp, _)| rp.clone())
        .unwrap_or_else(|| rec.root_pub.clone());

    if let Err(err) = rec.verify_sig(&trusted_root) {
        return AccountApplyOutcome {
            ok: false,
            account_id: rec.account_id.clone(),
            head_seq: head.as_ref().map(|(s, _, _, _)| *s as u64),
            head_hash: head.as_ref().map(|(_, h, _, _)| h.clone()),
            home_id: head.as_ref().map(|(_, _, _, hm)| hm.clone()),
            error: Some(err),
            fork: None,
        };
    }

    match head {
        None => {
            if rec.kind != AccountRecordKind::Genesis || rec.seq != 0 || rec.prev_hash != ZERO_HASH
            {
                return AccountApplyOutcome {
                    ok: false,
                    account_id: rec.account_id.clone(),
                    head_seq: None,
                    head_hash: None,
                    home_id: None,
                    error: Some("invalid_genesis".into()),
                    fork: None,
                };
            }
            if rec.account_id != account_id_from_root(&rec.root_pub) {
                return AccountApplyOutcome {
                    ok: false,
                    account_id: rec.account_id.clone(),
                    head_seq: None,
                    head_hash: None,
                    home_id: None,
                    error: Some("account_id_mismatch".into()),
                    fork: None,
                };
            }
        }
        Some((head_seq_i64, head_hash, _root_pub, head_home)) => {
            let head_seq = head_seq_i64.max(0) as u64;
            if rec.seq <= head_seq {
                let existing: Option<(String, String)> = db
                    .query_row(
                        "SELECT prev_hash, record_hash FROM fed_account_records
                         WHERE account_id = ?1 AND seq = ?2",
                        params![rec.account_id, rec.seq as i64],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .unwrap_or(None);
                if let Some((exp_prev, existing_hash)) = existing {
                    if existing_hash == rec.record_hash {
                        return AccountApplyOutcome {
                            ok: true,
                            account_id: rec.account_id.clone(),
                            head_seq: Some(head_seq),
                            head_hash: Some(head_hash),
                            home_id: Some(head_home),
                            error: None,
                            fork: None,
                        };
                    }
                    let fork = ForkEvidence {
                        account_id: rec.account_id.clone(),
                        seq: rec.seq,
                        expected_prev_hash: exp_prev.clone(),
                        got_prev_hash: rec.prev_hash.clone(),
                        existing_hash: existing_hash.clone(),
                        conflicting_hash: rec.record_hash.clone(),
                        reason: "conflicting_record_at_seq".into(),
                    };
                    let _ = db.execute(
                        "INSERT INTO fed_forks (account_id, seq, expected_prev, got_prev, existing_hash, conflicting_hash, reason, created_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        params![
                            fork.account_id,
                            fork.seq as i64,
                            fork.expected_prev_hash,
                            fork.got_prev_hash,
                            fork.existing_hash,
                            fork.conflicting_hash,
                            fork.reason,
                            now_ms()
                        ],
                    );
                    return AccountApplyOutcome {
                        ok: false,
                        account_id: rec.account_id.clone(),
                        head_seq: Some(head_seq),
                        head_hash: Some(head_hash),
                        home_id: Some(head_home),
                        error: Some("fork_detected".into()),
                        fork: Some(fork),
                    };
                }
            }
            if rec.seq != head_seq + 1 {
                return AccountApplyOutcome {
                    ok: false,
                    account_id: rec.account_id.clone(),
                    head_seq: Some(head_seq),
                    head_hash: Some(head_hash),
                    home_id: Some(head_home),
                    error: Some("seq_gap".into()),
                    fork: None,
                };
            }
            if rec.prev_hash != head_hash {
                let fork = ForkEvidence {
                    account_id: rec.account_id.clone(),
                    seq: rec.seq,
                    expected_prev_hash: head_hash.clone(),
                    got_prev_hash: rec.prev_hash.clone(),
                    existing_hash: head_hash.clone(),
                    conflicting_hash: rec.record_hash.clone(),
                    reason: "prev_hash_mismatch".into(),
                };
                let _ = db.execute(
                    "INSERT INTO fed_forks (account_id, seq, expected_prev, got_prev, existing_hash, conflicting_hash, reason, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        fork.account_id,
                        fork.seq as i64,
                        fork.expected_prev_hash,
                        fork.got_prev_hash,
                        fork.existing_hash,
                        fork.conflicting_hash,
                        fork.reason,
                        now_ms()
                    ],
                );
                return AccountApplyOutcome {
                    ok: false,
                    account_id: rec.account_id.clone(),
                    head_seq: Some(head_seq),
                    head_hash: Some(head_hash),
                    home_id: Some(head_home),
                    error: Some("fork_detected".into()),
                    fork: Some(fork),
                };
            }
            if rec.kind == AccountRecordKind::Genesis {
                return AccountApplyOutcome {
                    ok: false,
                    account_id: rec.account_id.clone(),
                    head_seq: Some(head_seq),
                    head_hash: Some(head_hash),
                    home_id: Some(head_home),
                    error: Some("duplicate_genesis".into()),
                    fork: None,
                };
            }
        }
    }

    let stored_root = match rec.kind {
        AccountRecordKind::RotateRoot => match rec.next_root_pub.as_deref() {
            Some(next) if !next.is_empty() => next.to_string(),
            _ => {
                return AccountApplyOutcome {
                    ok: false,
                    account_id: rec.account_id.clone(),
                    head_seq: None,
                    head_hash: None,
                    home_id: None,
                    error: Some("missing_next_root_pub".into()),
                    fork: None,
                };
            }
        },
        _ => rec.root_pub.clone(),
    };

    let json_text = serde_json::to_string(rec).unwrap_or_default();
    if let Err(e) = db.execute(
        "INSERT INTO fed_account_records (account_id, seq, record_hash, prev_hash, kind, root_pub, home_id, home_ep, record_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            rec.account_id,
            rec.seq as i64,
            rec.record_hash,
            rec.prev_hash,
            rec.kind.as_str(),
            stored_root,
            rec.home_id,
            rec.home_endpoint,
            json_text
        ],
    ) {
        return AccountApplyOutcome {
            ok: false,
            account_id: rec.account_id.clone(),
            head_seq: None,
            head_hash: None,
            home_id: None,
            error: Some(format!("db: {e}")),
            fork: None,
        };
    }

    match rec.kind {
        AccountRecordKind::DelegateDevice => {
            let _ = db.execute(
                "INSERT INTO fed_devices (account_id, device_id, device_pub, active, last_counter)
                 VALUES (?1, ?2, ?3, 1, 0)
                 ON CONFLICT(account_id, device_id) DO UPDATE SET device_pub = excluded.device_pub, active = 1",
                params![rec.account_id, rec.device_id, rec.device_pub],
            );
        }
        AccountRecordKind::RevokeDevice => {
            let _ = db.execute(
                "UPDATE fed_devices SET active = 0 WHERE account_id = ?1 AND device_id = ?2",
                params![rec.account_id, rec.device_id],
            );
        }
        AccountRecordKind::Genesis
        | AccountRecordKind::MigrateHome
        | AccountRecordKind::RotateRoot => {}
    }

    AccountApplyOutcome {
        ok: true,
        account_id: rec.account_id.clone(),
        head_seq: Some(rec.seq),
        head_hash: Some(rec.record_hash.clone()),
        home_id: Some(rec.home_id.clone()),
        error: None,
        fork: None,
    }
}

fn db_verify_device_write(db: &Connection, env: &DeviceWriteEnvelope) -> Result<(), &'static str> {
    let row: Option<(String, i64, i64)> = db
        .query_row(
            "SELECT device_pub, active, last_counter FROM fed_devices
             WHERE account_id = ?1 AND device_id = ?2",
            params![env.account_id, env.device_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|_| "db_error")?;
    let Some((dev_pub, active, last_counter)) = row else {
        return Err("unknown_device");
    };
    if active == 0 {
        return Err("device_revoked");
    }
    if dev_pub != env.device_pub {
        return Err("device_pub_mismatch");
    }
    if env.counter <= last_counter.max(0) as u64 {
        return Err("non_monotonic_counter");
    }
    if !verify_domain_hex(
        &dev_pub,
        DEVICE_SIG_DOMAIN,
        &env.canonical_body(),
        &env.sig_hex,
    ) {
        return Err("invalid_device_signature");
    }
    let _ = db.execute(
        "UPDATE fed_devices SET last_counter = ?1 WHERE account_id = ?2 AND device_id = ?3",
        params![env.counter as i64, env.account_id, env.device_id],
    );
    Ok(())
}

fn db_store_permit(db: &Connection, permit: &HostPermit, at_secs: i64) -> Result<(), &'static str> {
    permit.verify(&permit.peer_home, at_secs)?;
    let text = serde_json::to_string(permit).map_err(|_| "encode_error")?;
    db.execute(
        "INSERT INTO fed_permits (permit_id, issuer_home, peer_home, revoked, expires_at, permit_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(permit_id) DO UPDATE SET
             revoked = excluded.revoked,
             expires_at = excluded.expires_at,
             permit_json = excluded.permit_json",
        params![
            permit.permit_id,
            permit.issuer_home,
            permit.peer_home,
            if permit.revoked { 1i64 } else { 0i64 },
            permit.expires_at,
            text
        ],
    )
    .map_err(|_| "db_error")?;
    Ok(())
}

fn db_revoke_permit(db: &Connection, permit_id: &str) -> Result<bool, &'static str> {
    let raw: Option<String> = db
        .query_row(
            "SELECT permit_json FROM fed_permits WHERE permit_id = ?1",
            params![permit_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| "db_error")?;
    let Some(json_str) = raw else {
        return Ok(false);
    };
    let mut permit: HostPermit = serde_json::from_str(&json_str).map_err(|_| "decode_error")?;
    permit.revoked = true;
    let updated = serde_json::to_string(&permit).map_err(|_| "encode_error")?;
    db.execute(
        "UPDATE fed_permits SET revoked = 1, permit_json = ?1 WHERE permit_id = ?2",
        params![updated, permit_id],
    )
    .map_err(|_| "db_error")?;
    Ok(true)
}

fn db_get_permit(db: &Connection, permit_id: &str) -> Option<HostPermit> {
    let raw: String = db
        .query_row(
            "SELECT permit_json FROM fed_permits WHERE permit_id = ?1",
            params![permit_id],
            |r| r.get(0),
        )
        .ok()?;
    serde_json::from_str(&raw).ok()
}

fn db_enqueue_outbox(db: &Connection, item: &OutboxRecord) -> Result<(), &'static str> {
    let text = serde_json::to_string(item).map_err(|_| "encode_error")?;
    db.execute(
        "INSERT INTO fed_outbox (msg_id, status, receipt_id, item_json, updated_at)
         VALUES (?1, 'pending', '', ?2, ?3)
         ON CONFLICT(msg_id) DO NOTHING",
        params![item.msg_id, text, now_ms()],
    )
    .map_err(|_| "db_error")?;
    Ok(())
}

fn db_persist_receipt(
    db: &Connection,
    rcpt: &AcceptanceReceipt,
    trusted_receiver_pub: &str,
) -> Result<(), &'static str> {
    if !rcpt.verify(trusted_receiver_pub) {
        return Err("invalid_receipt_signature");
    }
    let body_json = serde_json::to_string(rcpt).map_err(|_| "encode_error")?;
    db.execute(
        "INSERT INTO fed_receipts (msg_id, receipt_id, sig_hex, accepted_at, body_json)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(msg_id) DO UPDATE SET
             receipt_id = excluded.receipt_id,
             sig_hex = excluded.sig_hex,
             accepted_at = excluded.accepted_at,
             body_json = excluded.body_json",
        params![
            rcpt.msg_id,
            rcpt.receipt_id,
            rcpt.sig_hex,
            rcpt.accepted_at,
            body_json
        ],
    )
    .map_err(|_| "db_error")?;
    db.execute(
        "UPDATE fed_outbox SET status = 'receipt_persisted', receipt_id = ?1, updated_at = ?2 WHERE msg_id = ?3",
        params![rcpt.receipt_id, now_ms(), rcpt.msg_id],
    )
    .map_err(|_| "db_error")?;
    Ok(())
}

fn db_clear_outbox(db: &Connection, msg_id: &str) -> Result<(), &'static str> {
    let has_rcpt: Option<String> = db
        .query_row(
            "SELECT receipt_id FROM fed_receipts WHERE msg_id = ?1",
            params![msg_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| "db_error")?;
    if has_rcpt.is_none() {
        return Err("receipt_not_persisted");
    }
    db.execute(
        "UPDATE fed_outbox SET status = 'cleared', updated_at = ?1 WHERE msg_id = ?2",
        params![now_ms(), msg_id],
    )
    .map_err(|_| "db_error")?;
    Ok(())
}

fn db_deliver(
    db: &Connection,
    receiver_key: &IdentityKey,
    receiver_home: &str,
    req: &DeliveryRequest,
    at_secs: i64,
) -> Result<AcceptanceReceipt, &'static str> {
    if req.to_home != receiver_home {
        return Err("wrong_receiver_home");
    }
    db_evaluate_peering(db, &req.from_home)?;
    let permit = db_get_permit(db, &req.permit_id).ok_or("permit_not_found")?;
    permit.verify(&req.from_home, at_secs)?;
    if !permit.allows_circle(&req.circle_id) {
        return Err("circle_not_permitted");
    }
    let receipt = AcceptanceReceipt::sign_for(receiver_key, req, at_secs);
    let body_json = serde_json::to_string(&receipt).map_err(|_| "encode_error")?;
    db.execute(
        "INSERT INTO fed_receipts (msg_id, receipt_id, sig_hex, accepted_at, body_json)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(msg_id) DO UPDATE SET
             receipt_id = excluded.receipt_id,
             sig_hex = excluded.sig_hex,
             accepted_at = excluded.accepted_at,
             body_json = excluded.body_json",
        params![
            receipt.msg_id,
            receipt.receipt_id,
            receipt.sig_hex,
            receipt.accepted_at,
            body_json
        ],
    )
    .map_err(|_| "db_error")?;
    Ok(receipt)
}

impl World {
    /// Summary returned by `GET /v1/fed/status`.
    pub fn fed_status(&self) -> Value {
        let accounts: i64 = self
            .db
            .query_row(
                "SELECT COUNT(DISTINCT account_id) FROM fed_account_records",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let devices: i64 = self
            .db
            .query_row("SELECT COUNT(*) FROM fed_devices", [], |r| r.get(0))
            .unwrap_or(0);
        let forks: i64 = self
            .db
            .query_row("SELECT COUNT(*) FROM fed_forks", [], |r| r.get(0))
            .unwrap_or(0);
        let permits: i64 = self
            .db
            .query_row(
                "SELECT COUNT(*) FROM fed_permits WHERE revoked = 0",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let receipts: i64 = self
            .db
            .query_row("SELECT COUNT(*) FROM fed_receipts", [], |r| r.get(0))
            .unwrap_or(0);
        let outbox: i64 = self
            .db
            .query_row(
                "SELECT COUNT(*) FROM fed_outbox WHERE status != 'cleared'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        json!({
            "ok": true,
            "mode": "live",
            "home_id": self.who,
            "pub_hex": self.device.device_id(),
            "accounts": accounts,
            "devices": devices,
            "forks": forks,
            "active_permits": permits,
            "receipts": receipts,
            "pending_outbox": outbox,
            "peering_mode": db_get_policy_mode(&self.db).as_str(),
            "allowed_homes": db_list_peering(&self.db, "allow"),
            "blocked_homes": db_list_peering(&self.db, "block"),
        })
    }

    /// Read records for one or all accounts (`GET /v1/fed/account`).
    pub fn fed_list_accounts(&self, account_id: Option<&str>) -> Value {
        let sql = match account_id {
            Some(id) if !id.is_empty() => (
                "SELECT record_json FROM fed_account_records WHERE account_id = ?1 ORDER BY seq ASC",
                Some(id.to_string()),
            ),
            _ => (
                "SELECT record_json FROM fed_account_records ORDER BY account_id ASC, seq ASC",
                None,
            ),
        };
        let mut records: Vec<Value> = Vec::new();
        if let Ok(mut st) = self.db.prepare(sql.0) {
            let parsed: Vec<String> = match sql.1 {
                Some(id) => st
                    .query_map(params![id], |r| r.get(0))
                    .ok()
                    .map(|rs| rs.filter_map(|r| r.ok()).collect())
                    .unwrap_or_default(),
                None => st
                    .query_map([], |r| r.get(0))
                    .ok()
                    .map(|rs| rs.filter_map(|r| r.ok()).collect())
                    .unwrap_or_default(),
            };
            for text in parsed {
                if let Ok(val) = serde_json::from_str::<Value>(&text) {
                    records.push(val);
                }
            }
        }
        let mut forks: Vec<Value> = Vec::new();
        if let Ok(mut st) = self.db.prepare(
            "SELECT account_id, seq, existing_hash, conflicting_hash, reason, created_at
             FROM fed_forks ORDER BY id DESC LIMIT 64",
        ) {
            if let Ok(rows) = st.query_map([], |r| {
                Ok(json!({
                    "account_id": r.get::<_, String>(0)?,
                    "seq": r.get::<_, i64>(1)?,
                    "existing_hash": r.get::<_, String>(2)?,
                    "conflicting_hash": r.get::<_, String>(3)?,
                    "reason": r.get::<_, String>(4)?,
                    "created_at": r.get::<_, i64>(5)?,
                }))
            }) {
                forks = rows.filter_map(|r| r.ok()).collect();
            }
        }
        json!({ "ok": true, "records": records, "forks": forks })
    }

    /// Apply a signed `AccountRecord` (`POST /v1/fed/account`).
    pub fn fed_apply_account_record(&self, rec: &AccountRecord) -> AccountApplyOutcome {
        db_apply_account_record(&self.db, rec)
    }

    /// Verify a delegated device write envelope against stored device state.
    pub fn fed_verify_device_write(&self, env: &DeviceWriteEnvelope) -> Result<(), &'static str> {
        db_verify_device_write(&self.db, env)
    }

    /// List stored `HostPermit` tokens (`GET /v1/fed/permit`).
    pub fn fed_list_permits(&self) -> Value {
        let mut permits: Vec<Value> = Vec::new();
        if let Ok(mut st) = self
            .db
            .prepare("SELECT permit_json FROM fed_permits ORDER BY permit_id ASC")
        {
            if let Ok(rows) = st.query_map([], |r| r.get::<_, String>(0)) {
                for raw in rows.filter_map(|r| r.ok()) {
                    if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                        permits.push(val);
                    }
                }
            }
        }
        json!({ "ok": true, "permits": permits })
    }

    /// Store a verified Ed25519-signed `HostPermit` (`POST /v1/fed/permit`).
    pub fn fed_store_permit(&self, permit: &HostPermit) -> Result<(), &'static str> {
        db_store_permit(&self.db, permit, now_ms() / 1000)
    }

    /// Revoke an existing `HostPermit` by id.
    pub fn fed_revoke_permit(&self, permit_id: &str) -> Result<bool, &'static str> {
        db_revoke_permit(&self.db, permit_id)
    }

    /// Get peering policy (`GET /v1/fed/peering`).
    pub fn fed_get_peering(&self) -> Value {
        json!({
            "ok": true,
            "home_id": self.who,
            "mode": db_get_policy_mode(&self.db).as_str(),
            "allowed_homes": db_list_peering(&self.db, "allow"),
            "blocked_homes": db_list_peering(&self.db, "block"),
        })
    }

    /// Update peering policy mode or allow/block lists (`POST /v1/fed/peering`).
    pub fn fed_update_peering(&self, upd: &PeeringUpdate) -> Value {
        if let Some(mode) = upd.mode {
            let _ = self.db.execute(
                "INSERT INTO fed_policy (k, v) VALUES ('mode', ?1)
                 ON CONFLICT(k) DO UPDATE SET v = excluded.v",
                params![mode.as_str()],
            );
        }
        if let Some(home) = upd.allow_home.as_deref().filter(|s| !s.trim().is_empty()) {
            let _ = self.db.execute(
                "INSERT INTO fed_peering (peer_home, status, updated_at) VALUES (?1, 'allow', ?2)
                 ON CONFLICT(peer_home) DO UPDATE SET status = 'allow', updated_at = excluded.updated_at",
                params![home.trim(), now_ms()],
            );
        }
        if let Some(home) = upd.block_home.as_deref().filter(|s| !s.trim().is_empty()) {
            let _ = self.db.execute(
                "INSERT INTO fed_peering (peer_home, status, updated_at) VALUES (?1, 'block', ?2)
                 ON CONFLICT(peer_home) DO UPDATE SET status = 'block', updated_at = excluded.updated_at",
                params![home.trim(), now_ms()],
            );
        }
        if let Some(home) = upd.remove_home.as_deref().filter(|s| !s.trim().is_empty()) {
            let _ = self.db.execute(
                "DELETE FROM fed_peering WHERE peer_home = ?1",
                params![home.trim()],
            );
        }
        self.fed_get_peering()
    }

    /// Accept a federated delivery and return an Ed25519-signed receipt (`POST /v1/fed/deliver`).
    pub fn fed_deliver(&self, req: &DeliveryRequest) -> Result<AcceptanceReceipt, &'static str> {
        db_deliver(&self.db, &self.device, &self.who, req, now_ms() / 1000)
    }

    /// Enqueue an outbound delivery record before transmission.
    pub fn fed_enqueue_outbox(&self, item: &OutboxRecord) -> Result<(), &'static str> {
        db_enqueue_outbox(&self.db, item)
    }

    /// Verify and persist a receiver's signed receipt before outbox clear.
    pub fn fed_persist_receipt(
        &self,
        rcpt: &AcceptanceReceipt,
        trusted_receiver_pub: &str,
    ) -> Result<(), &'static str> {
        db_persist_receipt(&self.db, rcpt, trusted_receiver_pub)
    }

    /// Clear an outbox item only if a verified receipt is already persisted.
    pub fn fed_clear_outbox(&self, msg_id: &str) -> Result<(), &'static str> {
        db_clear_outbox(&self.db, msg_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "secure_delete", "ON").unwrap();
        create(&db).unwrap();
        db
    }

    // r[verify fed.account-chain]
    #[test]
    fn ed25519_account_chain_device_counters_and_fork_rejection() {
        let db = mem_db();
        let root = IdentityKey::from_seed(&[1u8; 32]);
        let dev = IdentityKey::from_seed(&[2u8; 32]);
        let acct = account_id_from_root(&root.device_id());

        let r0 = AccountRecord {
            account_id: acct.clone(),
            seq: 0,
            prev_hash: ZERO_HASH.into(),
            kind: AccountRecordKind::Genesis,
            root_pub: root.device_id(),
            next_root_pub: None,
            device_id: String::new(),
            device_pub: String::new(),
            home_id: "work-home".into(),
            home_endpoint: "https://work.example".into(),
            issued_at: 1000,
            sig_hex: String::new(),
            record_hash: String::new(),
        }
        .sign_with(&root);
        let o0 = db_apply_account_record(&db, &r0);
        assert!(o0.ok, "{o0:?}");

        let r1 = AccountRecord {
            account_id: acct.clone(),
            seq: 1,
            prev_hash: r0.record_hash.clone(),
            kind: AccountRecordKind::DelegateDevice,
            root_pub: root.device_id(),
            next_root_pub: None,
            device_id: "laptop".into(),
            device_pub: dev.device_id(),
            home_id: "work-home".into(),
            home_endpoint: "https://work.example".into(),
            issued_at: 1010,
            sig_hex: String::new(),
            record_hash: String::new(),
        }
        .sign_with(&root);
        assert!(db_apply_account_record(&db, &r1).ok);

        // Monotonic device writes accept counter 1 and reject replay.
        let w1 = DeviceWriteEnvelope {
            account_id: acct.clone(),
            device_id: "laptop".into(),
            device_pub: dev.device_id(),
            counter: 1,
            circle_id: "cir-shared".into(),
            payload_hash: sha256_hex(b"hello"),
            sig_hex: String::new(),
        }
        .sign_with(&dev);
        assert_eq!(db_verify_device_write(&db, &w1), Ok(()));
        assert_eq!(
            db_verify_device_write(&db, &w1),
            Err("non_monotonic_counter")
        );

        // Conflicting record at seq 1 must be rejected as ForkEvidence.
        let fork_r1 = AccountRecord {
            account_id: acct.clone(),
            seq: 1,
            prev_hash: r0.record_hash.clone(),
            kind: AccountRecordKind::MigrateHome,
            root_pub: root.device_id(),
            next_root_pub: None,
            device_id: String::new(),
            device_pub: String::new(),
            home_id: "evil-home".into(),
            home_endpoint: "https://evil.example".into(),
            issued_at: 1015,
            sig_hex: String::new(),
            record_hash: String::new(),
        }
        .sign_with(&root);
        let fork_out = db_apply_account_record(&db, &fork_r1);
        assert!(!fork_out.ok);
        assert_eq!(fork_out.error.as_deref(), Some("fork_detected"));
        assert!(fork_out.fork.is_some());

        // Mismatched prev_hash at next seq also produces ForkEvidence.
        let bad_prev = AccountRecord {
            account_id: acct.clone(),
            seq: 2,
            prev_hash: ZERO_HASH.into(),
            kind: AccountRecordKind::MigrateHome,
            root_pub: root.device_id(),
            next_root_pub: None,
            device_id: String::new(),
            device_pub: String::new(),
            home_id: "personal-home".into(),
            home_endpoint: "https://personal.example".into(),
            issued_at: 1020,
            sig_hex: String::new(),
            record_hash: String::new(),
        }
        .sign_with(&root);
        let bad_prev_out = db_apply_account_record(&db, &bad_prev);
        assert!(!bad_prev_out.ok);
        assert_eq!(bad_prev_out.error.as_deref(), Some("fork_detected"));

        // Revoking the device blocks further writes even with higher counters.
        let r2 = AccountRecord {
            account_id: acct.clone(),
            seq: 2,
            prev_hash: r1.record_hash.clone(),
            kind: AccountRecordKind::RevokeDevice,
            root_pub: root.device_id(),
            next_root_pub: None,
            device_id: "laptop".into(),
            device_pub: dev.device_id(),
            home_id: "work-home".into(),
            home_endpoint: "https://work.example".into(),
            issued_at: 1030,
            sig_hex: String::new(),
            record_hash: String::new(),
        }
        .sign_with(&root);
        assert!(db_apply_account_record(&db, &r2).ok);

        let w2 = DeviceWriteEnvelope {
            account_id: acct,
            device_id: "laptop".into(),
            device_pub: dev.device_id(),
            counter: 2,
            circle_id: "cir-shared".into(),
            payload_hash: sha256_hex(b"after-revoke"),
            sig_hex: String::new(),
        }
        .sign_with(&dev);
        assert_eq!(db_verify_device_write(&db, &w2), Err("device_revoked"));
    }

    // r[verify fed.host-permit]
    // r[verify fed.peering-policy]
    // r[verify fed.outbox-receipt]
    #[test]
    fn two_home_ed25519_handshake_permit_gate_and_receipt_before_clear() {
        let work_db = mem_db();
        let home_db = mem_db();
        let work_key = IdentityKey::from_seed(&[10u8; 32]);
        let home_key = IdentityKey::from_seed(&[20u8; 32]);
        let acct = account_id_from_root(&work_key.device_id());

        let permit = HostPermit::mint(
            &home_key,
            &acct,
            "personal-home",
            "work-home",
            PermitScope {
                circles: vec!["cir-shared".into()],
                contacts: vec!["alex@home".into()],
                pages: vec!["calendar".into()],
                can_read: true,
                can_write: true,
            },
            1000,
            5000,
        );
        assert_eq!(db_store_permit(&home_db, &permit, 1200), Ok(()));
        assert!(permit.verify("work-home", 1200).is_ok());
        assert_eq!(permit.verify("stranger-home", 1200), Err("wrong_peer_home"));
        assert_eq!(permit.verify("work-home", 5000), Err("permit_expired"));
        assert!(permit.allows_circle("cir-shared"));
        assert!(!permit.allows_circle("cir-private"));

        // Enqueue outbound item on Work Home; clearing without receipt must fail.
        let out_item = OutboxRecord {
            msg_id: "msg-101".into(),
            event_id: "ev-1".into(),
            circle_id: "cir-shared".into(),
            payload_hash: sha256_hex(b"travel-plan"),
            from_home: "work-home".into(),
            to_home: "personal-home".into(),
            status: "pending".into(),
            receipt_id: String::new(),
        };
        assert_eq!(db_enqueue_outbox(&work_db, &out_item), Ok(()));
        assert_eq!(
            db_clear_outbox(&work_db, "msg-101"),
            Err("receipt_not_persisted")
        );

        // Allowlist denies work-home before explicit allow.
        let req = DeliveryRequest {
            msg_id: "msg-101".into(),
            event_id: "ev-1".into(),
            circle_id: "cir-shared".into(),
            payload_hash: sha256_hex(b"travel-plan"),
            from_home: "work-home".into(),
            to_home: "personal-home".into(),
            permit_id: permit.permit_id.clone(),
            sent_at: 1200,
        };
        assert_eq!(
            db_deliver(&home_db, &home_key, "personal-home", &req, 1200),
            Err("peer_not_allowlisted")
        );

        // Allow work-home and test circle isolation.
        home_db
            .execute(
                "INSERT INTO fed_peering (peer_home, status, updated_at) VALUES ('work-home', 'allow', 1200)",
                [],
            )
            .unwrap();
        let blocked_circle_req = DeliveryRequest {
            circle_id: "cir-private".into(),
            ..req.clone()
        };
        assert_eq!(
            db_deliver(
                &home_db,
                &home_key,
                "personal-home",
                &blocked_circle_req,
                1200
            ),
            Err("circle_not_permitted")
        );

        // Permitted delivery returns a real Ed25519-signed AcceptanceReceipt.
        let receipt = db_deliver(&home_db, &home_key, "personal-home", &req, 1200).unwrap();
        assert!(receipt.verify(&home_key.device_id()));
        assert!(!receipt.verify(&work_key.device_id()));

        // Work Home persists the verified receipt before clearing its outbox.
        assert_eq!(
            db_persist_receipt(&work_db, &receipt, &work_key.device_id()),
            Err("invalid_receipt_signature")
        );
        assert_eq!(
            db_persist_receipt(&work_db, &receipt, &home_key.device_id()),
            Ok(())
        );
        assert_eq!(db_clear_outbox(&work_db, "msg-101"), Ok(()));

        // Revoking the permit blocks future deliveries immediately.
        assert_eq!(db_revoke_permit(&home_db, &permit.permit_id), Ok(true));
        assert_eq!(
            db_deliver(&home_db, &home_key, "personal-home", &req, 1205),
            Err("permit_revoked")
        );
    }
}
