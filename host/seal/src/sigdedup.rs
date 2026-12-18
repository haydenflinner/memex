//! One ML-DSA batch signature at rest per batch, not per envelope.
//!
//! A v3 batch envelope (`ENVELOPE_BATCH_ML_DSA_44_AES256GCM`) carries
//! the whole 2420-byte ML-DSA-44 batch signature, so a reader can check
//! each envelope alone (`envelope::BatchAttestation`). A batch of `n`
//! envelopes thus stores the same signature `n` times. The keeper keeps
//! the signature once per batch and keeps each envelope stripped: a
//! marker byte, a 32-byte reference and the envelope with an empty
//! signature. It restores the exact bytes before it serves a frame, so
//! the wire, every reader and every v2 and v3 envelope stay as they are.
//!
//! The reference hashes the signer fingerprint, the batch root, the
//! item count and the signature. A restore recomputes it from the
//! stripped head and the stored signature, and refuses a mismatch. A
//! swapped, cut or foreign signature never yields an envelope. The
//! restored envelope still goes through `envelope::check_with` at the
//! reader, so the stored form adds no trust.
//!
//! Design choice (item 222, 2026-12-17). The review weighed four ways
//! to shrink the sealed log's ML-DSA overhead.
//!
//! 1. Signature dedup. Built here, at rest only. A v4 wire without the
//!    signature lost for two reasons. A wipe can cut the envelope that
//!    carries the signature and leave the rest of its batch unverifiable.
//!    Every reader, the gossip cache and the keeper's admission path
//!    would need a second object per envelope. At rest the keeper
//!    restores the bytes, so none of that changes.
//! 2. Hash-chained write streaks with one ML-DSA anchor at the tip.
//!    Deferred. An envelope inside a streak has no post-quantum
//!    signature until the tip lands. The keeper would admit it on
//!    Ed25519 alone. A writer that stops mid-streak leaves its tail
//!    classical for good. That breaks `sec.sign.batch.verify`, which
//!    checks each write when it arrives. The hub's 80 ms post-quantum
//!    batch window already joins the writes of one burst.
//! 3. Automatic `wipe_before` compaction. Deferred. The mechanism
//!    exists: an admin's `session.compact` with the `sync.compact.*`
//!    guards. An automatic trigger runs a destructive wipe from a
//!    browser. Only an end-to-end run can prove it, and this change ran
//!    none. Dedup makes each compaction cheaper. A snapshot in one
//!    multi-part batch stores one signature.
//! 4. Two-speed game checkpoints. Built in Lina
//!    (`host/web/games/checkpoint-kit.lina`). It has the most effect on
//!    games. 60 Hz play stays on rollback and `~` live channels. One
//!    checkpoint every 20 s keeps a game's log near 1 MB an hour.
// r[impl keeper.log.sig-dedup]

use crate::envelope::{decode as decode_parts, encode as encode_parts};
use crate::{Error, Result};
use sha2::{Digest, Sha256};

/// The first byte of a stripped envelope at rest. Never a wire version
/// (2 or 3), so a stripped row served by mistake fails every reader's
/// `envelope version` check.
pub const STRIPPED: u8 = 0xB5;

/// Bytes a stripped row adds in front of the envelope: the marker and
/// the reference.
pub const STRIPPED_HEAD: usize = 1 + 32;

/// A batch envelope split for storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stripped {
    /// The key the signature is stored under.
    pub reference: [u8; 32],
    /// The batch signature, stored once per reference.
    pub signature: Vec<u8>,
    /// `STRIPPED ‖ reference ‖ envelope with an empty signature`.
    pub stored: Vec<u8>,
}

/// The storage key of one batch signature.
pub fn reference(signer: &str, root: &str, count: u32, signature: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"lit/sigdedup/ref/1\0");
    h.update((signer.len() as u32).to_be_bytes());
    h.update(signer.as_bytes());
    h.update((root.len() as u32).to_be_bytes());
    h.update(root.as_bytes());
    h.update(count.to_be_bytes());
    h.update(Sha256::digest(signature));
    h.finalize().into()
}

/// Split a batch envelope that the caller verified. `None` for
/// anything else: v2, v3 classical, a batch without a full ML-DSA-44
/// signature, or bytes whose re-encoding differs from the input. The
/// keeper stores those as sent, so a restore is always byte-exact.
pub fn strip(bytes: &[u8]) -> Option<Stripped> {
    let (mut head, ct) = decode_parts(bytes).ok()?;
    if head.v != 3
        || head.suite.as_deref() != Some(crate::suite::ENVELOPE_BATCH_ML_DSA_44_AES256GCM)
    {
        return None;
    }
    if encode_parts(&head, &ct).ok()?.as_slice() != bytes {
        return None;
    }
    let att = head.batch.as_mut()?;
    if att.signature.len() != crate::batchsig::ML_DSA_44_SIGNATURE_LEN {
        return None;
    }
    let signature = std::mem::take(&mut att.signature);
    let reference = reference(
        &att.proof.signer,
        &att.proof.root,
        att.proof.count,
        &signature,
    );
    let inner = encode_parts(&head, &ct).ok()?;
    let mut stored = Vec::with_capacity(STRIPPED_HEAD + inner.len());
    stored.push(STRIPPED);
    stored.extend_from_slice(&reference);
    stored.extend_from_slice(&inner);
    Some(Stripped {
        reference,
        signature,
        stored,
    })
}

/// The reference of a stripped row, or `None` for a verbatim one.
pub fn reference_of(stored: &[u8]) -> Option<[u8; 32]> {
    if stored.first() != Some(&STRIPPED) {
        return None;
    }
    stored.get(1..STRIPPED_HEAD)?.try_into().ok()
}

/// The bytes the writer sent. A verbatim row comes back as it is. A
/// stripped row gets the signature `sig_for` holds under its reference.
/// The restore fails closed when that signature is missing or has the
/// wrong length. It also fails when the signature, the head's signer,
/// root and count do not hash to the reference.
pub fn restore(stored: &[u8], sig_for: impl Fn(&[u8; 32]) -> Option<Vec<u8>>) -> Result<Vec<u8>> {
    let Some(want) = reference_of(stored) else {
        if stored.first() == Some(&STRIPPED) {
            return Err(Error::BadFormat("stripped envelope"));
        }
        return Ok(stored.to_vec());
    };
    let (mut head, ct) = decode_parts(&stored[STRIPPED_HEAD..])?;
    let att = head
        .batch
        .as_mut()
        .ok_or(Error::BadFormat("stripped envelope without a batch"))?;
    if !att.signature.is_empty() {
        return Err(Error::BadFormat("stripped envelope carries a signature"));
    }
    let signature = sig_for(&want).ok_or(Error::Refused("batch signature not held"))?;
    if signature.len() != crate::batchsig::ML_DSA_44_SIGNATURE_LEN
        || reference(
            &att.proof.signer,
            &att.proof.root,
            att.proof.count,
            &signature,
        ) != want
    {
        return Err(Error::BadSig);
    }
    att.signature = signature;
    encode_parts(&head, &ct)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batchsig::BatchSigningKey;
    use crate::envelope::{check_with, seal, seal_v3_batch, seal_v3_classical, Cite, PageKey};
    use crate::identity::IdentityKey;
    use std::collections::HashMap;

    fn cite() -> Cite {
        Cite {
            person: "cd".repeat(32),
            as_of: 2,
            roster: 5,
            via: None,
        }
    }

    fn batch(n: usize) -> (Vec<Vec<u8>>, Vec<u8>) {
        let key = PageKey::mint(1);
        let d = IdentityKey::generate();
        let bk = BatchSigningKey::from_seed(&[4u8; 32]);
        let owned: Vec<Vec<u8>> = (0..n).map(|i| format!("delta {i}").into_bytes()).collect();
        let pts: Vec<&[u8]> = owned.iter().map(Vec::as_slice).collect();
        let envs = seal_v3_batch(&key, "p", &d, &cite(), &pts, &bk).unwrap();
        (envs, bk.verifying_key())
    }

    // r[verify keeper.log.sig-dedup]
    #[test]
    fn a_batch_stores_one_signature_and_restores_exact_bytes() {
        let n = 8;
        let (envs, vk) = batch(n);
        let mut sigs: HashMap<[u8; 32], Vec<u8>> = HashMap::new();
        let mut stored = Vec::new();
        for env in &envs {
            let s = strip(env).expect("a batch envelope strips");
            assert_eq!(reference_of(&s.stored), Some(s.reference));
            sigs.insert(s.reference, s.signature);
            stored.push(s.stored);
        }
        assert_eq!(sigs.len(), 1, "one signature for the whole batch");
        let resolver = |_: &str, _: &str, _: u64| Some(vk.clone());
        for (env, row) in envs.iter().zip(&stored) {
            let back = restore(row, |r| sigs.get(r).cloned()).unwrap();
            assert_eq!(&back, env, "the restore is byte-exact");
            check_with("p", &back, resolver).unwrap();
        }
        // Bytes per write: verbatim against stripped plus one signature.
        let verbatim: usize = envs.iter().map(Vec::len).sum();
        let at_rest: usize = stored.iter().map(Vec::len).sum::<usize>()
            + sigs.values().map(Vec::len).sum::<usize>()
            + 32;
        let sig = crate::batchsig::ML_DSA_44_SIGNATURE_LEN;
        // Each row drops the signature and gains the marker and the
        // reference; the signature and its key are stored once.
        let saved = verbatim - at_rest;
        assert!(
            saved >= (n - 1) * sig - n * STRIPPED_HEAD - 32,
            "saved {saved} bytes"
        );
        // 8 writes: about 2,080 bytes saved a write, 2,388 on each row.
        assert!(saved / n >= 2_000, "saved {} bytes a write", saved / n);
        for (env, row) in envs.iter().zip(&stored) {
            assert!(env.len() - row.len() >= sig - STRIPPED_HEAD);
        }
    }

    #[test]
    fn verbatim_suites_are_left_alone() {
        let key = PageKey::mint(1);
        let d = IdentityKey::generate();
        let v2 = seal(&key, "p", &d, &cite(), b"v2").unwrap();
        let v3 = seal_v3_classical(&key, "p", &d, &cite(), b"v3").unwrap();
        for env in [v2, v3] {
            assert!(strip(&env).is_none());
            assert_eq!(reference_of(&env), None);
            assert_eq!(restore(&env, |_| None).unwrap(), env);
        }
    }

    #[test]
    fn a_swapped_or_missing_signature_fails_closed() {
        let (envs, _) = batch(3);
        let (other, _) = batch(2);
        let a = strip(&envs[1]).unwrap();
        let b = strip(&other[0]).unwrap();
        // No signature held.
        assert!(restore(&a.stored, |_| None).is_err());
        // Another batch's signature under this reference.
        assert!(matches!(
            restore(&a.stored, |_| Some(b.signature.clone())),
            Err(Error::BadSig)
        ));
        // A cut signature.
        let cut = a.signature[..a.signature.len() - 1].to_vec();
        assert!(restore(&a.stored, |_| Some(cut.clone())).is_err());
        // A flipped bit in the signature.
        let mut flipped = a.signature.clone();
        flipped[7] ^= 1;
        assert!(matches!(
            restore(&a.stored, |_| Some(flipped.clone())),
            Err(Error::BadSig)
        ));
        // A reference that names another batch.
        let mut moved = a.stored.clone();
        moved[1..STRIPPED_HEAD].copy_from_slice(&b.reference);
        assert!(restore(&moved, |r| (*r == b.reference).then(|| b.signature.clone())).is_err());
        // A truncated row.
        assert!(restore(&a.stored[..20], |_| Some(a.signature.clone())).is_err());
        assert!(restore(&[STRIPPED], |_| None).is_err());
    }

    #[test]
    fn a_tampered_restore_does_not_verify() {
        let (envs, vk) = batch(2);
        let s = strip(&envs[0]).unwrap();
        let mut row = s.stored.clone();
        let n = row.len();
        row[n - 1] ^= 1;
        let back = restore(&row, |_| Some(s.signature.clone())).unwrap();
        assert!(check_with("p", &back, |_, _, _| Some(vk.clone())).is_err());
    }

    #[test]
    fn non_canonical_bytes_stay_verbatim() {
        let (envs, _) = batch(1);
        let mut padded = envs[0].clone();
        padded.push(0);
        assert!(strip(&padded).is_none());
    }
}
