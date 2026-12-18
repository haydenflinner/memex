//! Sealed page writes. The content layer. Every CRDT delta that leaves
//! a device for a host rides an [`Envelope`]: AES-256-GCM under the
//! page key of one epoch, signed `lit/env/2` by the writing device, and
//! tagged with an `id` a blind host can dedup on (`HMAC(pagekey, pt)`,
//! equal payloads collide, unequal don't, and the tag reveals nothing).
//!
//! The head says who wrote it and under what state: the device, its
//! person, the person-roster seq the device signed under (`as_of`), the
//! page-roster seq the write was authorized at (`roster`), and the
//! group it came through, if any (`via`). [`crate::roster::authorize`]
//! checks those against the rosters, so a write stays valid after its
//! writer is later removed, and a host can't move it to another page.
//!
//! One shared key per page epoch means every member can rewind the
//! whole retained log. Deliberately; the signature keeps authorship.

use crate::identity::{verify_key_of, IdentityKey};
use crate::{b64, hex_lower, rand_n, Error, Result};
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use ed25519_dalek::Verifier;
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

/// The symmetric key for one page epoch.
#[derive(Clone, Serialize, Deserialize)]
pub struct PageKey {
    pub epoch: u32,
    pub key: [u8; 32],
}

impl PageKey {
    pub fn mint(epoch: u32) -> Self {
        PageKey {
            epoch,
            key: crate::rand32(),
        }
    }
    fn enc_key(&self) -> [u8; 32] {
        let hk = Hkdf::<Sha256>::new(None, &self.key);
        let mut k = [0u8; 32];
        hk.expand(b"lit-page-enc/1", &mut k).expect("32 < 255*32");
        k
    }
    /// Dedup/integrity tag the host may see: `HMAC(key, "id"‖pt)`.
    pub fn content_id(&self, pt: &[u8]) -> [u8; 32] {
        let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&self.key).expect("hmac");
        m.update(b"id");
        m.update(pt);
        m.finalize().into_bytes().into()
    }
}

impl Drop for PageKey {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

/// The state a write was made under, what the writer cites and the
/// verifier checks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cite {
    /// The writer's person id.
    pub person: String,
    /// The person-roster seq the device signed under.
    pub as_of: u64,
    /// The page-roster seq the write was authorized at.
    pub roster: u64,
    /// The group (and group-roster seq) the writer's access comes
    /// through, when it isn't direct or public.
    pub via: Option<(String, u64)>,
}

/// A batch attestation carried by a v3 envelope. The signature is the
/// one batch signature for the Merkle root in `proof`; in this first
/// wire integration it travels with each item so every envelope remains
/// independently verifiable in the blind log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BatchAttestation {
    pub proof: crate::batchsig::BatchProof,
    pub signature: Vec<u8>,
}

/// What a host reads off an envelope without the key.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EnvelopeHead {
    /// 2: legacy implicit Ed25519 suite. 3: explicit `suite`.
    pub v: u8,
    pub epoch: u32,
    /// `HMAC(pagekey, "id"‖pt)`, dedup tag.
    pub id: [u8; 32],
    /// The writing device's ed25519 public key.
    pub device: [u8; 32],
    pub cite: Cite,
    pub nonce: [u8; 12],
    /// Ed25519 signature for v2 and v3-classical; empty for a batch suite.
    pub sig: Vec<u8>,
    /// Plaintext cipher-suite id for v3, absent on a decoded v2 envelope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suite: Option<String>,
    #[serde(default)]
    pub batch: Option<BatchAttestation>,
}

impl EnvelopeHead {
    pub fn device_id(&self) -> String {
        hex_lower(&self.device)
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct EnvelopeV2 {
    head: HeadV2,
    ct: Vec<u8>,
}

#[derive(Clone, Serialize, Deserialize)]
struct HeadV2 {
    pub v: u8,
    pub epoch: u32,
    pub id: [u8; 32],
    pub device: [u8; 32],
    pub cite: Cite,
    pub nonce: [u8; 12],
    pub sig: Vec<u8>,
}

impl From<HeadV2> for EnvelopeHead {
    fn from(h: HeadV2) -> Self {
        EnvelopeHead {
            v: h.v,
            epoch: h.epoch,
            id: h.id,
            device: h.device,
            cite: h.cite,
            nonce: h.nonce,
            sig: h.sig,
            suite: None,
            batch: None,
        }
    }
}

impl From<EnvelopeHead> for HeadV2 {
    fn from(h: EnvelopeHead) -> Self {
        HeadV2 {
            v: h.v,
            epoch: h.epoch,
            id: h.id,
            device: h.device,
            cite: h.cite,
            nonce: h.nonce,
            sig: h.sig,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct EnvelopeV3 {
    head: EnvelopeHead,
    ct: Vec<u8>,
}

/// Postcard bytes of an envelope. `sigdedup` re-encodes with it.
pub(crate) fn encode(head: &EnvelopeHead, ct: &[u8]) -> Result<Vec<u8>> {
    if head.v == 2 {
        return postcard::to_allocvec(&EnvelopeV2 {
            head: head.clone().into(),
            ct: ct.to_vec(),
        })
        .map_err(|e| Error::Decode(e.to_string()));
    }
    postcard::to_allocvec(&EnvelopeV3 {
        head: head.clone(),
        ct: ct.to_vec(),
    })
    .map_err(|e| Error::Decode(e.to_string()))
}

pub(crate) fn decode(bytes: &[u8]) -> Result<(EnvelopeHead, Vec<u8>)> {
    match bytes.first() {
        Some(2) => {
            let env: EnvelopeV2 =
                postcard::from_bytes(bytes).map_err(|_| Error::BadFormat("envelope postcard"))?;
            Ok((env.head.into(), env.ct))
        }
        Some(3) => {
            let env: EnvelopeV3 =
                postcard::from_bytes(bytes).map_err(|_| Error::BadFormat("envelope postcard"))?;
            Ok((env.head, env.ct))
        }
        _ => Err(Error::BadFormat("envelope version")),
    }
}

/// The AAD the GCM tag covers. The header fields a host could flip.
fn aad(head: &EnvelopeHead) -> Vec<u8> {
    let mut a = Vec::with_capacity(1 + 4 + 32 + 32 + 80);
    a.push(head.v);
    a.extend_from_slice(&head.epoch.to_be_bytes());
    a.extend_from_slice(&head.id);
    a.extend_from_slice(&head.device);
    if head.v >= 3 {
        let suite = head.suite.as_deref().unwrap_or("");
        a.extend_from_slice(&(suite.len() as u32).to_be_bytes());
        a.extend_from_slice(suite.as_bytes());
    }
    a
}

fn cite_parts(v: &mut Vec<u8>, page: &str, head: &EnvelopeHead, ct: &[u8]) {
    let via = match &head.cite.via {
        Some((g, s)) => format!("{g}@{s}"),
        None => String::new(),
    };
    for part in [
        page,
        &head.epoch.to_string(),
        &b64(&head.id),
        &hex_lower(&Sha256::digest(ct)),
        &head.cite.person,
        &head.cite.as_of.to_string(),
        &head.cite.roster.to_string(),
        &via,
    ] {
        v.push(0);
        v.extend_from_slice(part.as_bytes());
    }
}

/// `lit/env/2`. The page, the epoch, the dedup id, the ciphertext's
/// hash and the cited state.
fn sig_bytes(page: &str, head: &EnvelopeHead, ct: &[u8]) -> Vec<u8> {
    let mut v = b"lit/env/2".to_vec();
    cite_parts(&mut v, page, head, ct);
    v
}

/// `lit/env/3`: the explicit suite is inside every authentication
/// preimage. Batch proofs commit to the SHA-256 item hash of these bytes.
fn sig_bytes_v3(page: &str, head: &EnvelopeHead, ct: &[u8]) -> Vec<u8> {
    let mut v = b"lit/env/3".to_vec();
    v.push(0);
    v.extend_from_slice(head.suite.as_deref().unwrap_or("").as_bytes());
    cite_parts(&mut v, page, head, ct);
    v
}

fn seal_ct(key: &PageKey, head: &EnvelopeHead, pt: &[u8]) -> Result<Vec<u8>> {
    Aes256Gcm::new_from_slice(&key.enc_key())
        .map_err(|_| Error::Kdf)?
        .encrypt(
            Nonce::from_slice(&head.nonce),
            Payload {
                msg: pt,
                aad: &aad(head),
            },
        )
        .map_err(|_| Error::Decrypt)
}

fn base_head(key: &PageKey, device: &crate::identity::IdentityKey, cite: &Cite, pt: &[u8], v: u8, suite: Option<String>) -> EnvelopeHead {
    EnvelopeHead {
        v,
        epoch: key.epoch,
        id: key.content_id(pt),
        device: device.public_bytes(),
        cite: cite.clone(),
        nonce: rand_n(),
        sig: Vec::new(),
        suite,
        batch: None,
    }
}

/// Seal a CRDT delta for `page` under `key`, signed by `device`.
pub fn seal(
    key: &PageKey,
    page: &str,
    device: &IdentityKey,
    cite: &Cite,
    pt: &[u8],
) -> Result<Vec<u8>> {
    let mut head = base_head(key, device, cite, pt, 2, None);
    let ct = seal_ct(key, &head, pt)?;
    head.sig = device
        .sign(&sig_bytes(page, &head, &ct))
        .to_bytes()
        .to_vec();
    encode(&head, &ct)
}

// r[impl sec.suite]
/// Seal one v3 envelope with the explicit classical suite. This is the
/// visible fast/classical user option: authenticated encryption identical
/// to v2, with its suite refusal semantics explicit on the wire.
pub fn seal_v3_classical(
    key: &PageKey,
    page: &str,
    device: &IdentityKey,
    cite: &Cite,
    pt: &[u8],
) -> Result<Vec<u8>> {
    let suite = crate::suite::ENVELOPE_ED25519_AES256GCM.to_string();
    let mut head = base_head(key, device, cite, pt, 3, Some(suite));
    let ct = seal_ct(key, &head, pt)?;
    head.sig = device
        .sign(&sig_bytes_v3(page, &head, &ct))
        .to_bytes()
        .to_vec();
    encode(&head, &ct)
}

// r[impl sec.sign.batch]
/// Seal a batch of plaintext items as v3 envelopes. One ML-DSA signature
/// is computed for the Merkle root of their canonical preimages. The
/// current wire format repeats that attestation with every item so a
/// keeper or reader never needs a second object to authenticate one.
pub fn seal_v3_batch(
    key: &PageKey,
    page: &str,
    device: &IdentityKey,
    cite: &Cite,
    pts: &[&[u8]],
    batch_key: &crate::batchsig::BatchSigningKey,
) -> Result<Vec<Vec<u8>>> {
    if pts.is_empty() {
        return Err(Error::BadFormat("empty envelope batch"));
    }
    let suite = crate::suite::ENVELOPE_BATCH_ML_DSA_44_AES256GCM.to_string();
    let mut rows = Vec::with_capacity(pts.len());
    let mut hashes = Vec::with_capacity(pts.len());
    for pt in pts {
        let head = base_head(key, device, cite, pt, 3, Some(suite.clone()));
        let ct = seal_ct(key, &head, pt)?;
        hashes.push(crate::batchsig::item_hash(&sig_bytes_v3(page, &head, &ct)));
        rows.push((head, ct));
    }
    let signed = crate::batchsig::sign_batch(batch_key, &hashes)?;
    let mut out = Vec::with_capacity(rows.len());
    for (i, (mut head, ct)) in rows.into_iter().enumerate() {
        head.batch = Some(BatchAttestation {
            proof: signed.proofs[i].clone(),
            signature: signed.signature.clone(),
        });
        out.push(encode(&head, &ct)?);
    }
    Ok(out)
}

/// Parse an envelope's header without verifying its signature. Callers use
/// this to check whether the cited page/person/group rosters are loaded and
/// caught up before consulting roster-bound batch verifying keys.
pub fn peek_head(bytes: &[u8]) -> Result<EnvelopeHead> {
    Ok(decode(bytes)?.0)
}

/// The head id of a postcard envelope, read without a key or a
/// signature check: byte 0 is the version, a varint epoch follows,
/// then the 32-byte id. The echo a writer pairs `wrote`/`deny` by.
/// `hub.ts` `envId` reads it the same way.
pub fn id_of(bytes: &[u8]) -> Option<[u8; 32]> {
    let mut i = 1;
    while *bytes.get(i)? & 0x80 != 0 {
        i += 1;
    }
    i += 1;
    bytes.get(i..i + 32)?.try_into().ok()
}

/// Parse and verify an envelope. `batch_key_for` answers the ML-DSA
/// verifying key bound to `(person, device, as_of)` by the roster/key
/// transparency layer. v2 and v3-classical envelopes do not consult it.
pub fn check_with(
    page: &str,
    bytes: &[u8],
    batch_key_for: impl Fn(&str, &str, u64) -> Option<Vec<u8>>,
) -> Result<(EnvelopeHead, Vec<u8>)> {
    let (head, ct) = decode(bytes)?;
    if head.v == 2 {
        let vk = verify_key_of(&head.device_id())?;
        let sig: [u8; 64] = head
            .sig
            .as_slice()
            .try_into()
            .map_err(|_| Error::BadFormat("sig"))?;
        vk.verify(
            &sig_bytes(page, &head, &ct),
            &ed25519_dalek::Signature::from_bytes(&sig),
        )
        .map_err(|_| Error::BadSig)?;
        return Ok((head, ct));
    }
    if head.v != 3 {
        return Err(Error::BadFormat("envelope version"));
    }
    let suite = head.suite.as_deref().ok_or(Error::BadFormat("missing cipher suite"))?;
    crate::suite::require(suite)?;
    match suite {
        crate::suite::ENVELOPE_ED25519_AES256GCM => {
            if head.batch.is_some() {
                return Err(Error::BadFormat("classical envelope carries a batch"));
            }
            let vk = verify_key_of(&head.device_id())?;
            let sig: [u8; 64] = head
                .sig
                .as_slice()
                .try_into()
                .map_err(|_| Error::BadFormat("sig"))?;
            vk.verify(
                &sig_bytes_v3(page, &head, &ct),
                &ed25519_dalek::Signature::from_bytes(&sig),
            )
            .map_err(|_| Error::BadSig)?;
        }
        crate::suite::ENVELOPE_BATCH_ML_DSA_44_AES256GCM => {
            if !head.sig.is_empty() {
                return Err(Error::BadFormat("batch envelope carries an Ed25519 sig"));
            }
            let att = head.batch.as_ref().ok_or(Error::BadFormat("batch attestation"))?;
            let vk = batch_key_for(&head.cite.person, &head.device_id(), head.cite.as_of)
                .ok_or(Error::Refused("batch signing key unknown"))?;
            let item = crate::batchsig::item_hash(&sig_bytes_v3(page, &head, &ct));
            crate::batchsig::verify_batch_item(&vk, &att.signature, &att.proof, &item)?;
        }
        _ => return Err(Error::BadFormat("suite is not an envelope suite")),
    }
    Ok((head, ct))
}

/// Parse an envelope and verify self-contained signatures. Batch-signed
/// envelopes need their roster-bound key, so callers that can meet them
/// must use [`check_with`].
pub fn check(page: &str, bytes: &[u8]) -> Result<(EnvelopeHead, Vec<u8>)> {
    check_with(page, bytes, |_, _, _| None)
}

/// Open a sealed write: `check_with` + decrypt. Returns the delta and the
/// verified head.
pub fn open_with(
    key: &PageKey,
    page: &str,
    bytes: &[u8],
    batch_key_for: impl Fn(&str, &str, u64) -> Option<Vec<u8>>,
) -> Result<(Vec<u8>, EnvelopeHead)> {
    let (head, ct) = check_with(page, bytes, batch_key_for)?;
    if head.epoch != key.epoch {
        return Err(Error::BadFormat("epoch"));
    }
    let pt = Aes256Gcm::new_from_slice(&key.enc_key())
        .map_err(|_| Error::Kdf)?
        .decrypt(
            Nonce::from_slice(&head.nonce),
            Payload {
                msg: &ct,
                aad: &aad(&head),
            },
        )
        .map_err(|_| Error::Decrypt)?;
    if key.content_id(&pt) != head.id {
        return Err(Error::Decrypt);
    }
    Ok((pt, head))
}

/// Open a v2/self-contained sealed write.
pub fn open(key: &PageKey, page: &str, bytes: &[u8]) -> Result<(Vec<u8>, EnvelopeHead)> {
    open_with(key, page, bytes, |_, _, _| None)
}

/// The epoch an envelope was sealed at, without verifying it, which
/// key to try.
pub fn epoch_of(bytes: &[u8]) -> Result<u32> {
    let (head, _) = decode(bytes)?;
    Ok(head.epoch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batchsig::BatchSigningKey;

    fn cite() -> Cite {
        Cite {
            person: "ab".repeat(32),
            as_of: 3,
            roster: 7,
            via: None,
        }
    }

    #[test]
    fn seal_open_roundtrip() {
        let key = PageKey::mint(1);
        let d = IdentityKey::generate();
        let env = seal(&key, "page", &d, &cite(), b"card text here").unwrap();
        let (pt, head) = open(&key, "page", &env).unwrap();
        assert_eq!(pt, b"card text here");
        assert_eq!(head.device, d.public_bytes());
        assert_eq!(head.cite, cite());
        assert_eq!(epoch_of(&env).unwrap(), 1);
    }

    /// `id_of` reads the head id without the key, for every epoch
    /// width the varint takes.
    #[test]
    fn id_of_reads_the_head_id() {
        let d = IdentityKey::generate();
        for epoch in [1u32, 127, 128, 70_000, u32::MAX] {
            let key = PageKey::mint(epoch);
            let env = seal(&key, "p", &d, &cite(), b"x").unwrap();
            let (head, _) = check("p", &env).unwrap();
            assert_eq!(id_of(&env), Some(head.id), "epoch {epoch}");
        }
        assert_eq!(id_of(&[2, 1]), None);
    }

    #[test]
    fn wrong_key_or_epoch_fails() {
        let key = PageKey::mint(1);
        let d = IdentityKey::generate();
        let env = seal(&key, "p", &d, &cite(), b"secret").unwrap();
        assert!(matches!(
            open(&PageKey::mint(1), "p", &env),
            Err(Error::Decrypt)
        ));
        assert!(matches!(
            open(
                &PageKey {
                    epoch: 2,
                    key: key.key
                },
                "p",
                &env
            ),
            Err(Error::BadFormat("epoch"))
        ));
    }

    /// The signature binds the page and the cited state, a host can't
    /// move a write to another page or re-cite it.
    #[test]
    fn the_signature_binds_page_and_cite() {
        let key = PageKey::mint(1);
        let d = IdentityKey::generate();
        let env = seal(&key, "p", &d, &cite(), b"secret").unwrap();
        let (head, ct) = check("p", &env).unwrap();
        assert_eq!(head.device_id(), d.device_id());
        assert!(!ct.is_empty());
        assert!(matches!(check("q", &env), Err(Error::BadSig)));
        let (mut head, ct) = check("p", &env).unwrap();
        head.cite.roster = 8;
        let moved = encode(&head, &ct).unwrap();
        assert!(matches!(check("p", &moved), Err(Error::BadSig)));
        let mut tampered = env.clone();
        let n = tampered.len();
        tampered[n - 1] ^= 1;
        assert!(check("p", &tampered).is_err());
    }
    // r[verify sec.suite] r[verify sec.sign.batch]
    #[test]
    fn v3_batch_roundtrip_and_unknown_key_refusal() {
        let key = PageKey::mint(1);
        let d = IdentityKey::generate();
        let batch = crate::batchsig::BatchSigningKey::generate();
        let pts: Vec<&[u8]> = vec![b"one", b"two", b"three"];
        let envs = seal_v3_batch(&key, "p", &d, &cite(), &pts, &batch).unwrap();
        assert_eq!(envs.len(), 3);
        let vk = batch.verifying_key();
        let resolver = |_: &str, _: &str, _: u64| Some(vk.clone());
        let roots: Vec<_> = envs
            .iter()
            .map(|env| check_with("p", env, resolver).unwrap().0.batch.unwrap().proof.root)
            .collect();
        assert!(roots.iter().all(|r| r == &roots[0]));
        let (pt, head) = open_with(&key, "p", &envs[1], resolver).unwrap();
        assert_eq!(pt, b"two");
        assert_eq!(head.suite.as_deref(), Some(crate::suite::ENVELOPE_BATCH_ML_DSA_44_AES256GCM));
        assert!(check("p", &envs[1]).is_err(), "no silent fallback without the roster key");
        let wrong = BatchSigningKey::generate().verifying_key();
        assert!(check_with("p", &envs[1], |_, _, _| Some(wrong.clone())).is_err());
    }

    // r[verify sec.suite]
    #[test]
    fn v3_classical_names_its_suite() {
        let key = PageKey::mint(1);
        let d = IdentityKey::generate();
        let env = seal_v3_classical(&key, "p", &d, &cite(), b"classical").unwrap();
        let (pt, head) = open(&key, "p", &env).unwrap();
        assert_eq!(pt, b"classical");
        assert_eq!(head.v, 3);
        assert_eq!(head.suite.as_deref(), Some(crate::suite::ENVELOPE_ED25519_AES256GCM));
    }

}
