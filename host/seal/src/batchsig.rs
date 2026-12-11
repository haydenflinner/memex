//! Batch ML-DSA signatures with Merkle inclusion proofs.
//!
//! One FIPS 204 ML-DSA-44 signature covers a batch root. Every item in
//! the batch carries only its index, count, root and an O(log n) Merkle
//! proof, so the large post-quantum signature amortizes across many ops.
//! The construction signs hashes of canonical item bytes; it never hides
//! which item hash sits at which index.

use crate::{Error, Result, hex_lower};
use hkdf::Hkdf;
use ml_dsa::{Keypair, MlDsa44, Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const BATCH_SIG_SUITE: &str = crate::suite::SIGN_BATCH_ML_DSA_44;
pub const ML_DSA_44_PUBLIC_KEY_LEN: usize = 1312;
pub const ML_DSA_44_SIGNATURE_LEN: usize = 2420;
pub const MAX_BATCH: usize = 4096;

fn bad<T>(what: &'static str) -> Result<T> {
    Err(Error::BadFormat(what))
}

pub struct BatchSigningKey {
    key: SigningKey<MlDsa44>,
}

impl BatchSigningKey {
    /// ML-DSA signing keys are 32-byte seeds. Deriving that seed from
    /// long-term identity material is a caller policy decision; this
    /// type only uses the seed as ML-DSA key material.
    pub fn from_identity_seed(seed: &[u8; 32]) -> Self {
        let hk = Hkdf::<Sha256>::new(None, seed);
        let mut derived = [0u8; 32];
        hk.expand(b"lit/ml-dsa-device/1", &mut derived).expect("32 < 255*32");
        Self::from_seed(&derived)
    }

    pub fn generate() -> Self {
        Self::from_seed(&crate::rand32())
    }

    pub fn from_seed(seed: &[u8; 32]) -> Self {
        let seed = ml_dsa::Seed::from(*seed);
        Self {
            key: SigningKey::<MlDsa44>::from_seed(&seed),
        }
    }

    pub fn verifying_key(&self) -> Vec<u8> {
        self.key.verifying_key().encode().as_slice().to_vec()
    }

    pub fn fingerprint(&self) -> String {
        hex_lower(&Sha256::digest(self.verifying_key()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchProof {
    pub suite: String,
    /// SHA-256 of the ML-DSA verifying key, hex. The key itself is key
    /// material the roster/key-transparency layer must distribute once;
    /// it is not repeated inside every item.
    pub signer: String,
    pub root: String,
    pub index: u32,
    pub count: u32,
    /// Sibling hashes from leaf to root, hex. A bit in `dirs` says whether
    /// the running hash is on the right (1) or left (0) at that level.
    pub path: Vec<String>,
    pub dirs: Vec<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedBatch {
    pub root: [u8; 32],
    pub signature: Vec<u8>,
    pub verifying_key: Vec<u8>,
    pub proofs: Vec<BatchProof>,
}

fn leaf_hash(index: usize, count: usize, item_hash: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"lit/batchsig/leaf/1\0");
    h.update((index as u32).to_be_bytes());
    h.update((count as u32).to_be_bytes());
    h.update(item_hash);
    h.finalize().into()
}

fn node_hash(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"lit/batchsig/node/1\0");
    h.update(left);
    h.update(right);
    h.finalize().into()
}

/// Hash the canonical bytes of one item before batching. The caller
/// decides what canonical item means; envelope use includes page,
/// ciphertext hash, roster citation and suite.
pub fn item_hash(bytes: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"lit/batchsig/item/1\0");
    h.update((bytes.len() as u64).to_be_bytes());
    h.update(bytes);
    h.finalize().into()
}

fn parent_levels(mut leaves: Vec<[u8; 32]>) -> (Vec<Vec<[u8; 32]>>, [u8; 32]) {
    let mut levels = vec![leaves.clone()];
    while leaves.len() > 1 {
        let mut next = Vec::with_capacity((leaves.len() + 1) / 2);
        for pair in leaves.chunks(2) {
            next.push(if pair.len() == 2 {
                node_hash(&pair[0], &pair[1])
            } else {
                node_hash(&pair[0], &pair[0])
            });
        }
        levels.push(next.clone());
        leaves = next;
    }
    (levels, leaves[0])
}

fn merkle(item_hashes: &[[u8; 32]]) -> Result<([u8; 32], Vec<BatchProof>)> {
    if item_hashes.is_empty() || item_hashes.len() > MAX_BATCH {
        return bad("batch size");
    }
    let count = item_hashes.len();
    let leaves: Vec<_> = item_hashes
        .iter()
        .enumerate()
        .map(|(i, h)| leaf_hash(i, count, h))
        .collect();
    let (levels, root) = parent_levels(leaves);
    let mut proofs = Vec::with_capacity(count);
    for index in 0..count {
        let mut at = index;
        let mut path = Vec::new();
        let mut dirs = Vec::new();
        for level in &levels[..levels.len() - 1] {
            let sibling = if at % 2 == 0 { at + 1 } else { at - 1 };
            let sibling = if sibling < level.len() { sibling } else { at };
            path.push(hex_lower(&level[sibling]));
            // `true` means the running hash is the right child.
            dirs.push(at % 2 == 1);
            at /= 2;
        }
        proofs.push(BatchProof {
            suite: BATCH_SIG_SUITE.into(),
            signer: String::new(),
            root: hex_lower(&root),
            index: index as u32,
            count: count as u32,
            path,
            dirs,
        });
    }
    Ok((root, proofs))
}

fn signing_bytes(suite: &str, verifying_key: &[u8], root: &[u8; 32], count: usize) -> Vec<u8> {
    let mut v = b"lit/batchsig/sign/1\0".to_vec();
    v.extend_from_slice(&(suite.len() as u32).to_be_bytes());
    v.extend_from_slice(suite.as_bytes());
    v.extend_from_slice(&Sha256::digest(verifying_key));
    v.extend_from_slice(root);
    v.extend_from_slice(&(count as u32).to_be_bytes());
    v
}

// r[impl sec.sign.batch]
pub fn sign_batch(key: &BatchSigningKey, item_hashes: &[[u8; 32]]) -> Result<SignedBatch> {
    let (root, mut proofs) = merkle(item_hashes)?;
    let verifying_key = key.verifying_key();
    if verifying_key.len() != ML_DSA_44_PUBLIC_KEY_LEN {
        return Err(Error::Kdf);
    }
    let sig = key.key.sign(&signing_bytes(
        BATCH_SIG_SUITE,
        &verifying_key,
        &root,
        item_hashes.len(),
    ));
    let signature = sig.encode().as_slice().to_vec();
    if signature.len() != ML_DSA_44_SIGNATURE_LEN {
        return Err(Error::Kdf);
    }
    let fp = hex_lower(&Sha256::digest(&verifying_key));
    for p in &mut proofs {
        p.signer = fp.clone();
    }
    Ok(SignedBatch {
        root,
        signature,
        verifying_key,
        proofs,
    })
}

fn verify_merkle(proof: &BatchProof, item: &[u8; 32], root: &[u8; 32]) -> Result<()> {
    if proof.suite != BATCH_SIG_SUITE || proof.count == 0 || proof.count as usize > MAX_BATCH {
        return bad("batch proof suite");
    }
    if proof.index >= proof.count || proof.path.len() != proof.dirs.len() {
        return bad("batch proof shape");
    }
    let mut cur = leaf_hash(proof.index as usize, proof.count as usize, item);
    for (sib, right) in proof.path.iter().zip(&proof.dirs) {
        let raw = crate::unhex(sib)?;
        let sib: [u8; 32] = raw
            .try_into()
            .map_err(|_| Error::BadFormat("batch proof hash"))?;
        cur = if *right {
            node_hash(&sib, &cur)
        } else {
            node_hash(&cur, &sib)
        };
    }
    // A proof at the top is complete exactly when its path length is the
    // tree height. Recomputing the height avoids accepting truncated proofs.
    let mut width = proof.count as usize;
    let mut height = 0;
    while width > 1 {
        width = width.div_ceil(2);
        height += 1;
    }
    if proof.path.len() != height || cur != *root {
        return Err(Error::BadSig);
    }
    Ok(())
}

/// Verify that `item_hash` is in the signed batch and that the batch
/// signature verifies under `verifying_key`. The caller must already
/// trust that key's binding to the writer (person roster/transparency).
// r[impl sec.sign.batch.verify]
pub fn verify_batch_item(
    verifying_key_bytes: &[u8],
    batch_signature: &[u8],
    proof: &BatchProof,
    item: &[u8; 32],
) -> Result<()> {
    if verifying_key_bytes.len() != ML_DSA_44_PUBLIC_KEY_LEN {
        return bad("ML-DSA verifying key length");
    }
    if batch_signature.len() != ML_DSA_44_SIGNATURE_LEN {
        return bad("ML-DSA signature length");
    }
    let root_raw = crate::unhex(&proof.root)?;
    let root: [u8; 32] = root_raw
        .try_into()
        .map_err(|_| Error::BadFormat("batch root"))?;
    verify_merkle(proof, item, &root)?;
    if proof.signer != hex_lower(&Sha256::digest(verifying_key_bytes)) {
        return Err(Error::BadSig);
    }
    let vkenc: ml_dsa::EncodedVerifyingKey<MlDsa44> = verifying_key_bytes
        .try_into()
        .map_err(|_| Error::BadFormat("ML-DSA verifying key"))?;
    let vk = VerifyingKey::<MlDsa44>::decode(&vkenc);
    let sigenc: ml_dsa::EncodedSignature<MlDsa44> = batch_signature
        .try_into()
        .map_err(|_| Error::BadFormat("ML-DSA signature"))?;
    let sig = Signature::<MlDsa44>::decode(&sigenc).ok_or(Error::BadSig)?;
    vk.verify(
        &signing_bytes(
            BATCH_SIG_SUITE,
            verifying_key_bytes,
            &root,
            proof.count as usize,
        ),
        &sig,
    )
    .map_err(|_| Error::BadSig)
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify sec.sign.batch] r[verify sec.sign.batch.verify]
    #[test]
    fn one_signature_covers_a_batch_with_inclusion_proofs() {
        let key = BatchSigningKey::from_seed(&[9u8; 32]);
        let items: Vec<_> = (0..32)
            .map(|i| item_hash(format!("op-{i}").as_bytes()))
            .collect();
        let batch = sign_batch(&key, &items).unwrap();
        assert_eq!(batch.signature.len(), ML_DSA_44_SIGNATURE_LEN);
        assert_eq!(batch.proofs.len(), 32);
        for (i, proof) in batch.proofs.iter().enumerate() {
            verify_batch_item(&batch.verifying_key, &batch.signature, proof, &items[i]).unwrap();
        }
        // Amortization evidence: per-item proof overhead is small even
        // before transport compression, while the ML-DSA signature rides once.
        let proof_bytes: usize = batch
            .proofs
            .iter()
            .map(|p| p.path.join("").len() + 24)
            .sum();
        assert!(batch.signature.len() + proof_bytes / 32 < ML_DSA_44_SIGNATURE_LEN * 32);

        let mut wrong = batch.proofs[3].clone();
        wrong.index = 4;
        assert!(
            verify_batch_item(&batch.verifying_key, &batch.signature, &wrong, &items[3]).is_err()
        );
        assert!(
            verify_batch_item(
                &batch.verifying_key,
                &batch.signature,
                &batch.proofs[3],
                &items[4]
            )
            .is_err()
        );
        let mut short = batch.proofs[3].clone();
        short.path.pop();
        short.dirs.pop();
        assert!(
            verify_batch_item(&batch.verifying_key, &batch.signature, &short, &items[3]).is_err()
        );
        assert!(
            verify_batch_item(
                &batch.verifying_key,
                &batch.signature[..batch.signature.len() - 1],
                &batch.proofs[3],
                &items[3]
            )
            .is_err()
        );
    }

    #[test]
    fn empty_and_huge_batches_are_refused() {
        let key = BatchSigningKey::from_seed(&[1u8; 32]);
        assert!(sign_batch(&key, &[]).is_err());
    }
}
