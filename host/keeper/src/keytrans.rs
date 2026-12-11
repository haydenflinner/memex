//! Key-registration transparency (spec `sec.keys.transparency`): one
//! append-only hash chain of the public key objects this keeper stores.
//!
//! v1 is deliberately a chain, not a Merkle tree. Verification is a
//! replay of the chain tail, cheap at nina.family scale; what it does
//! not give is a compact inclusion or consistency proof. The signed
//! head still gives clients one small value to compare, so a keeper
//! that forks history leaves evidence.

use literate_names::Obj;
use literate_seal::identity::IdentityKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const ZERO_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";
/// Entries one public tail answer carries. Tail verification is the v1
/// cost model; the page keeps one answer well under the wire frame cap.
pub const TAIL_PAGE: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyEntry {
    pub seq: u64,
    pub prev: String,
    /// Canonical JSON payload of the signed channel object.
    pub payload: String,
    pub at: i64,
    pub hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyHead {
    pub keeper: String,
    /// Entry count. Entries are contiguous from 1, so this is also the
    /// last entry's sequence number.
    pub seq: u64,
    /// Hash of the last entry, zeroes on an empty log.
    pub chain: String,
    pub at: i64,
    /// Ed25519 signature, standard base64, over `head_bytes`.
    pub sig: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyInclusion {
    pub entry: KeyEntry,
    pub head: KeyHead,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256(parts: &[&[u8]]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    hex(&h.finalize())
}

/// Bytes of one chain entry's hash preimage. Numbers render decimal;
/// every field after the tag is NUL-separated.
pub fn entry_bytes(seq: u64, prev: &str, at: i64, payload: &str) -> Vec<u8> {
    let mut v = b"lit/keytrans/entry/1\0".to_vec();
    v.extend_from_slice(seq.to_string().as_bytes());
    v.push(0);
    v.extend_from_slice(prev.as_bytes());
    v.push(0);
    v.extend_from_slice(at.to_string().as_bytes());
    v.push(0);
    v.extend_from_slice(payload.as_bytes());
    v
}

pub fn entry_hash(seq: u64, prev: &str, at: i64, payload: &str) -> String {
    let bytes = entry_bytes(seq, prev, at, payload);
    sha256(&[&bytes])
}

pub fn entry_hash_of(e: &KeyEntry) -> String {
    entry_hash(e.seq, &e.prev, e.at, &e.payload)
}

/// Bytes the keeper signs in a log head.
pub fn head_bytes(keeper: &str, seq: u64, chain: &str, at: i64) -> Vec<u8> {
    let mut v = b"lit/keytrans/head/1\0".to_vec();
    v.extend_from_slice(keeper.as_bytes());
    v.push(0);
    v.extend_from_slice(seq.to_string().as_bytes());
    v.push(0);
    v.extend_from_slice(chain.as_bytes());
    v.push(0);
    v.extend_from_slice(at.to_string().as_bytes());
    v
}

pub fn sign_head(keeper: &IdentityKey, seq: u64, chain: &str, at: i64) -> KeyHead {
    let id = keeper.device_id();
    let bytes = head_bytes(&id, seq, chain, at);
    KeyHead {
        keeper: id,
        seq,
        chain: chain.to_string(),
        at,
        sig: data_encoding::BASE64.encode(&keeper.sign(&bytes).to_bytes()),
    }
}

/// The canonical registration payload committed in the log: the whole
/// signed channel object as the keeper serves it, as a fixed-order JSON
/// array. Keeping it an array avoids object-key-order canonicalization.
/// `at` is unsigned host metadata in the object itself; here it becomes
/// part of what the log attests the keeper served.
pub fn payload_for_obj(o: &Obj) -> String {
    serde_json::to_string(&serde_json::json!([
        "lit/key-registration/1",
        o.person,
        o.id,
        o.chans,
        o.to,
        o.epoch,
        o.seq,
        o.gone,
        o.value,
        o.at,
        o.device,
        o.as_of,
        o.sig
    ]))
    .unwrap_or_default()
}

pub fn entry_for_payload(seq: u64, prev: &str, payload: String, at: i64) -> KeyEntry {
    KeyEntry {
        seq,
        prev: prev.to_string(),
        hash: entry_hash(seq, prev, at, &payload),
        payload,
        at,
    }
}

pub fn entry_for(seq: u64, prev: &str, rec: &Obj, at: i64) -> KeyEntry {
    entry_for_payload(seq, prev, payload_for_obj(rec), at)
}

/// Whether an object belongs to the public key channel. The keeper is
/// blind to `value`; every object in this channel is a registration or
/// a retraction claim, and the log commits to it without interpreting it.
pub fn is_key_obj(o: &Obj) -> bool {
    o.chans.iter().any(|c| c == "keys")
}

/// The map key a served object frame uses for its inclusion metadata.
pub fn obj_key(o: &Obj) -> String {
    format!("{}/{}/{}", o.person, o.id, o.seq)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_domain_separated_and_ordered() {
        let a = entry_hash(1, ZERO_HASH, 10, "payload");
        assert_ne!(a, entry_hash(2, ZERO_HASH, 10, "payload"));
        assert_ne!(a, entry_hash(1, ZERO_HASH, 11, "payload"));
        assert_ne!(a, entry_hash(1, ZERO_HASH, 10, "other"));
        assert_eq!(a.len(), 64);
    }
}
