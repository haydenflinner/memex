//! Hybrid post-quantum authentication (`Ed25519 + FIPS 204 ML-DSA-65`) and
//! confidentiality (`X-Wing X25519 + FIPS 203 ML-KEM-768` + `AES-256-GCM`).
//!
//! Designed for objects that are persisted for good or transmitted across
//! untrusted networks (federated Castles, persisted envelopes, invites):
//! - **Authenticity** requires BOTH Ed25519 and ML-DSA-65 to verify over
//!   domain-separated message bytes, so breaking either primitive alone cannot
//!   forge a persisted or transmitted record.
//! - **Confidentiality** wraps a fresh 256-bit AES-GCM content key to each
//!   recipient via X-Wing draft-06 (`X25519 + ML-KEM-768`), defending against
//!   harvest-now-decrypt-later (HNDL) attacks today while remaining at least
//!   as strong as classical X25519.

use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use ed25519_dalek::{
    Signature as EdSignature, Signer as EdSigner, SigningKey as EdSigningKey,
    Verifier as EdVerifier, VerifyingKey as EdVerifyingKey,
};
use hkdf::Hkdf;
use ml_dsa::{
    Keypair as MlKeypair, MlDsa65, Signature as MlSignature, Signer as MlSigner,
    SigningKey as MlSigningKey, Verifier as MlVerifier, VerifyingKey as MlVerifyingKey,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

use crate::{
    b64, hex_lower,
    hybrid::{self, HybridKey},
    rand32, rand_n, unb64, Error, Result,
};

pub const ML_DSA_65_PUBLIC_KEY_LEN: usize = 1952;
pub const ML_DSA_65_SIGNATURE_LEN: usize = 3309;
pub const ED25519_PUBLIC_KEY_LEN: usize = 32;
pub const ED25519_SIGNATURE_LEN: usize = 64;
pub const HYBRID_SIGN_SUITE: &str = crate::suite::SIGN_HYBRID_ED25519_ML_DSA_65;
pub const HYBRID_BOX_SUITE: &str = crate::suite::ENVELOPE_XWING_ED25519_ML_DSA_65_AES256GCM;

fn derive32(seed: &[u8; 32], info: &[u8]) -> [u8; 32] {
    let hk = Hkdf::<Sha256>::new(None, seed);
    let mut out = [0u8; 32];
    hk.expand(info, &mut out).expect("32 < 255*32");
    out
}

fn domain_message(domain: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(domain.len() + 12 + msg.len());
    out.extend_from_slice(b"lit/pqh/1\0");
    out.extend_from_slice(&(domain.len() as u32).to_be_bytes());
    out.extend_from_slice(domain);
    out.extend_from_slice(&(msg.len() as u64).to_be_bytes());
    out.extend_from_slice(msg);
    out
}

/// Public verification key for hybrid `Ed25519 + ML-DSA-65` signatures.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridVerifyingKey {
    pub ed25519_b64: String,
    pub ml_dsa_65_b64: String,
}

/// Dual signature requiring both classical Ed25519 and FIPS 204 ML-DSA-65.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridSignature {
    pub suite: String,
    pub ed25519_b64: String,
    pub ml_dsa_65_b64: String,
}

impl HybridVerifyingKey {
    pub fn from_raw(ed25519: [u8; ED25519_PUBLIC_KEY_LEN], ml_dsa_65: &[u8]) -> Result<Self> {
        if ml_dsa_65.len() != ML_DSA_65_PUBLIC_KEY_LEN {
            return Err(Error::BadFormat("ML-DSA-65 public key length"));
        }
        EdVerifyingKey::from_bytes(&ed25519).map_err(|_| Error::BadFormat("ed25519 public key"))?;
        Ok(Self {
            ed25519_b64: b64(&ed25519),
            ml_dsa_65_b64: b64(ml_dsa_65),
        })
    }

    pub fn ed25519_bytes(&self) -> Result<[u8; ED25519_PUBLIC_KEY_LEN]> {
        let raw = unb64(&self.ed25519_b64)?;
        raw.try_into()
            .map_err(|_| Error::BadFormat("ed25519 public key length"))
    }

    pub fn ml_dsa_65_bytes(&self) -> Result<Vec<u8>> {
        let raw = unb64(&self.ml_dsa_65_b64)?;
        if raw.len() != ML_DSA_65_PUBLIC_KEY_LEN {
            return Err(Error::BadFormat("ML-DSA-65 public key length"));
        }
        Ok(raw)
    }

    /// SHA-256 fingerprint binding both the classical and PQ public keys.
    pub fn fingerprint(&self) -> Result<String> {
        let ed = self.ed25519_bytes()?;
        let ml = self.ml_dsa_65_bytes()?;
        let mut h = Sha256::new();
        h.update(b"lit/pqhybrid-fp/1\0");
        h.update(ed);
        h.update(ml);
        Ok(hex_lower(&h.finalize()))
    }

    /// Verify that BOTH the Ed25519 and ML-DSA-65 signatures are valid for
    /// `domain` and `msg`. Tampering with either signature fails with `BadSig`.
    pub fn verify(&self, domain: &[u8], msg: &[u8], sig: &HybridSignature) -> Result<()> {
        if sig.suite != HYBRID_SIGN_SUITE {
            return Err(Error::BadFormat("unexpected hybrid signature suite"));
        }
        let payload = domain_message(domain, msg);

        let ed_vk = EdVerifyingKey::from_bytes(&self.ed25519_bytes()?)
            .map_err(|_| Error::BadFormat("ed25519 public key"))?;
        let ed_sig_raw: [u8; ED25519_SIGNATURE_LEN] = unb64(&sig.ed25519_b64)?
            .try_into()
            .map_err(|_| Error::BadFormat("ed25519 signature length"))?;
        let ed_sig = EdSignature::from_bytes(&ed_sig_raw);
        ed_vk.verify(&payload, &ed_sig).map_err(|_| Error::BadSig)?;

        let ml_vk_raw = self.ml_dsa_65_bytes()?;
        let ml_vk_enc: ml_dsa::EncodedVerifyingKey<MlDsa65> = ml_vk_raw
            .as_slice()
            .try_into()
            .map_err(|_| Error::BadFormat("ML-DSA-65 public key"))?;
        let ml_vk = MlVerifyingKey::<MlDsa65>::decode(&ml_vk_enc);

        let ml_sig_raw = unb64(&sig.ml_dsa_65_b64)?;
        if ml_sig_raw.len() != ML_DSA_65_SIGNATURE_LEN {
            return Err(Error::BadFormat("ML-DSA-65 signature length"));
        }
        let ml_sig_enc: ml_dsa::EncodedSignature<MlDsa65> = ml_sig_raw
            .as_slice()
            .try_into()
            .map_err(|_| Error::BadFormat("ML-DSA-65 signature"))?;
        let ml_sig =
            MlSignature::<MlDsa65>::decode(&ml_sig_enc).ok_or(Error::BadFormat("ML-DSA-65 signature"))?;
        ml_vk.verify(&payload, &ml_sig).map_err(|_| Error::BadSig)?;

        Ok(())
    }
}

/// Hybrid signing + KEM identity derived deterministically from one 32-byte
/// master seed.
///
/// The Ed25519, ML-DSA-65, and X-Wing (`X25519 + ML-KEM-768`) keys use
/// distinct HKDF domain labels so each primitive receives independent key
/// material while the operator still backs up a single 32-byte seed.
pub struct HybridIdentity {
    master_seed: [u8; 32],
    ed: EdSigningKey,
    ml_dsa: MlSigningKey<MlDsa65>,
    kem: HybridKey,
}

impl Clone for HybridIdentity {
    fn clone(&self) -> Self {
        Self::from_master_seed(self.master_seed).expect("valid master seed")
    }
}

impl Drop for HybridIdentity {
    fn drop(&mut self) {
        self.master_seed.zeroize();
    }
}

impl HybridIdentity {
    /// Generate a fresh random hybrid PQ identity.
    pub fn generate() -> Result<Self> {
        Self::from_master_seed(rand32())
    }

    /// Deterministically expand one 32-byte master seed into independent
    /// Ed25519, ML-DSA-65, and X-Wing (`X25519 + ML-KEM-768`) keys.
    pub fn from_master_seed(master_seed: [u8; 32]) -> Result<Self> {
        let mut ed_seed = derive32(&master_seed, b"lit/pqhybrid-ed25519/1");
        let mut ml_seed = derive32(&master_seed, b"lit/pqhybrid-ml-dsa-65/1");
        let mut kem_seed = derive32(&master_seed, b"lit/pqhybrid-xwing/1");

        let ed = EdSigningKey::from_bytes(&ed_seed);
        let ml_dsa = MlSigningKey::<MlDsa65>::from_seed(&ml_dsa::Seed::from(ml_seed));
        let kem = HybridKey::from_seed(kem_seed)?;

        ed_seed.zeroize();
        ml_seed.zeroize();
        kem_seed.zeroize();

        Ok(Self {
            master_seed,
            ed,
            ml_dsa,
            kem,
        })
    }

    pub fn verifying_key(&self) -> HybridVerifyingKey {
        HybridVerifyingKey {
            ed25519_b64: b64(self.ed.verifying_key().as_bytes()),
            ml_dsa_65_b64: b64(self.ml_dsa.verifying_key().encode().as_slice()),
        }
    }

    pub fn ed25519_public_hex(&self) -> String {
        hex_lower(self.ed.verifying_key().as_bytes())
    }

    pub fn kem_public_bytes(&self) -> &[u8; hybrid::PUBLIC_KEY_LEN] {
        self.kem.public()
    }

    pub fn kem_public_b64(&self) -> String {
        b64(self.kem.public())
    }

    pub fn kem_key(&self) -> &HybridKey {
        &self.kem
    }

    pub fn fingerprint(&self) -> String {
        self.verifying_key()
            .fingerprint()
            .expect("own keys are valid")
    }

    /// Produce a dual `Ed25519 + ML-DSA-65` signature over `(domain, msg)`.
    pub fn sign(&self, domain: &[u8], msg: &[u8]) -> HybridSignature {
        let payload = domain_message(domain, msg);
        let ed_sig = self.ed.sign(&payload);
        let ml_sig = self.ml_dsa.sign(&payload);
        HybridSignature {
            suite: HYBRID_SIGN_SUITE.to_owned(),
            ed25519_b64: b64(&ed_sig.to_bytes()),
            ml_dsa_65_b64: b64(ml_sig.encode().as_slice()),
        }
    }
}

/// One recipient's X-Wing (`X25519 + ML-KEM-768`) wrap of a 256-bit content key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PqRecipientWrap {
    pub recipient: String,
    pub kem_ct_b64: String,
    pub wrap_nonce_b64: String,
    pub wrapped_cek_b64: String,
}

/// Post-quantum hybrid sealed container (`X-Wing draft-06` + `AES-256-GCM`).
///
/// Safe to persist to SQLite/disk or transmit through blind relays: decrypting
/// requires breaking BOTH X25519 and FIPS 203 ML-KEM-768 (or brute-forcing a
/// 256-bit AES-GCM content key).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PqSealedBox {
    pub suite: String,
    pub nonce_b64: String,
    pub ciphertext_b64: String,
    pub recipients: Vec<PqRecipientWrap>,
}

fn wrap_key_for(shared_secret: &[u8; 32], recipient: &str) -> [u8; 32] {
    let hk = Hkdf::<Sha256>::new(None, shared_secret);
    let mut info = b"lit/pqbox-wrap/1\0".to_vec();
    info.extend_from_slice(recipient.as_bytes());
    let mut out = [0u8; 32];
    hk.expand(&info, &mut out).expect("32 < 255*32");
    out
}

impl PqSealedBox {
    /// Seal `plaintext` for one or more recipients (`(recipient_id, xwing_pub_1216)`),
    /// binding `aad` into AES-256-GCM authentication.
    pub fn seal(
        aad: &[u8],
        plaintext: &[u8],
        recipients: &[(&str, &[u8])],
    ) -> Result<Self> {
        if recipients.is_empty() {
            return Err(Error::BadFormat("sealed box requires at least one recipient"));
        }
        let mut cek = rand32();
        let nonce_bytes: [u8; 12] = rand_n();
        let cipher = Aes256Gcm::new_from_slice(&cek).map_err(|_| Error::Kdf)?;
        let ciphertext = cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload { msg: plaintext, aad },
            )
            .map_err(|_| Error::Decrypt)?;

        let mut wraps = Vec::with_capacity(recipients.len());
        for (recipient_id, pub_bytes) in recipients {
            let (kem_ct, mut ss) = hybrid::encapsulate(pub_bytes)?;
            let mut wk = wrap_key_for(&ss, recipient_id);
            let wrap_nonce: [u8; 12] = rand_n();
            let wrap_cipher = Aes256Gcm::new_from_slice(&wk).map_err(|_| Error::Kdf)?;
            let wrapped_cek = wrap_cipher
                .encrypt(
                    Nonce::from_slice(&wrap_nonce),
                    Payload {
                        msg: &cek,
                        aad: recipient_id.as_bytes(),
                    },
                )
                .map_err(|_| Error::Decrypt)?;
            ss.zeroize();
            wk.zeroize();
            wraps.push(PqRecipientWrap {
                recipient: (*recipient_id).to_owned(),
                kem_ct_b64: b64(&kem_ct),
                wrap_nonce_b64: b64(&wrap_nonce),
                wrapped_cek_b64: b64(&wrapped_cek),
            });
        }
        cek.zeroize();

        Ok(Self {
            suite: HYBRID_BOX_SUITE.to_owned(),
            nonce_b64: b64(&nonce_bytes),
            ciphertext_b64: b64(&ciphertext),
            recipients: wraps,
        })
    }

    /// Open a sealed box as `recipient_id` using their `HybridKey` and the
    /// expected `aad`.
    pub fn open(&self, recipient_id: &str, key: &HybridKey, aad: &[u8]) -> Result<Vec<u8>> {
        if self.suite != HYBRID_BOX_SUITE {
            return Err(Error::BadFormat("unexpected sealed box suite"));
        }
        let wrap = self
            .recipients
            .iter()
            .find(|w| w.recipient == recipient_id)
            .ok_or(Error::Decrypt)?;
        let kem_ct = unb64(&wrap.kem_ct_b64)?;
        let mut ss = key.decapsulate(&kem_ct)?;
        let mut wk = wrap_key_for(&ss, recipient_id);
        let wrap_nonce_raw: [u8; 12] = unb64(&wrap.wrap_nonce_b64)?
            .try_into()
            .map_err(|_| Error::BadFormat("wrap nonce length"))?;
        let wrapped_cek = unb64(&wrap.wrapped_cek_b64)?;
        let wrap_cipher = Aes256Gcm::new_from_slice(&wk).map_err(|_| Error::Kdf)?;
        let mut cek = wrap_cipher
            .decrypt(
                Nonce::from_slice(&wrap_nonce_raw),
                Payload {
                    msg: &wrapped_cek,
                    aad: recipient_id.as_bytes(),
                },
            )
            .map_err(|_| Error::Decrypt)?;
        ss.zeroize();
        wk.zeroize();
        if cek.len() != 32 {
            cek.zeroize();
            return Err(Error::Decrypt);
        }

        let nonce_raw: [u8; 12] = unb64(&self.nonce_b64)?
            .try_into()
            .map_err(|_| Error::BadFormat("box nonce length"))?;
        let ciphertext = unb64(&self.ciphertext_b64)?;
        let cipher = Aes256Gcm::new_from_slice(&cek).map_err(|_| Error::Kdf)?;
        let plain = cipher
            .decrypt(
                Nonce::from_slice(&nonce_raw),
                Payload {
                    msg: &ciphertext,
                    aad,
                },
            )
            .map_err(|_| Error::Decrypt);
        cek.zeroize();
        plain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_signature_requires_both_ed25519_and_ml_dsa_65() {
        let id = HybridIdentity::from_master_seed([0x42; 32]).unwrap();
        let vk = id.verifying_key();
        let sig = id.sign(b"castle-envelope", b"hello post-quantum world");
        assert_eq!(vk.ml_dsa_65_bytes().unwrap().len(), ML_DSA_65_PUBLIC_KEY_LEN);
        assert_eq!(unb64(&sig.ml_dsa_65_b64).unwrap().len(), ML_DSA_65_SIGNATURE_LEN);
        vk.verify(b"castle-envelope", b"hello post-quantum world", &sig)
            .expect("valid hybrid signature");

        // Wrong domain fails
        assert!(vk
            .verify(b"wrong-domain", b"hello post-quantum world", &sig)
            .is_err());

        // Flip 1 bit in Ed25519 signature -> MUST fail even though ML-DSA-65 is valid
        let mut bad_ed = sig.clone();
        let mut ed_bytes = unb64(&bad_ed.ed25519_b64).unwrap();
        ed_bytes[0] ^= 0x01;
        bad_ed.ed25519_b64 = b64(&ed_bytes);
        assert!(vk
            .verify(b"castle-envelope", b"hello post-quantum world", &bad_ed)
            .is_err());

        // Flip 1 bit in ML-DSA-65 signature -> MUST fail even though Ed25519 is valid
        let mut bad_ml = sig.clone();
        let mut ml_bytes = unb64(&bad_ml.ml_dsa_65_b64).unwrap();
        ml_bytes[100] ^= 0x80;
        bad_ml.ml_dsa_65_b64 = b64(&ml_bytes);
        assert!(vk
            .verify(b"castle-envelope", b"hello post-quantum world", &bad_ml)
            .is_err());
    }

    #[test]
    fn pq_sealed_box_multi_recipient_roundtrip_and_aad_binding() {
        let nina = HybridIdentity::from_master_seed([1; 32]).unwrap();
        let vannevar = HybridIdentity::from_master_seed([2; 32]).unwrap();
        let eve = HybridIdentity::from_master_seed([3; 32]).unwrap();

        let aad = b"castle:nina.family/keep:env-1";
        let secret = b"quantum-safe sealed page delta";
        let boxed = PqSealedBox::seal(
            aad,
            secret,
            &[
                ("nina.family", nina.kem_public_bytes()),
                ("vannevar.tech", vannevar.kem_public_bytes()),
            ],
        )
        .expect("seal");

        assert_eq!(boxed.open("nina.family", nina.kem_key(), aad).unwrap(), secret);
        assert_eq!(
            boxed.open("vannevar.tech", vannevar.kem_key(), aad).unwrap(),
            secret
        );
        // Non-recipient fails
        assert!(boxed.open("eve.test", eve.kem_key(), aad).is_err());
        // Wrong key for valid recipient id fails
        assert!(boxed.open("vannevar.tech", eve.kem_key(), aad).is_err());
        // Tampered AAD fails
        assert!(boxed
            .open("vannevar.tech", vannevar.kem_key(), b"castle:other")
            .is_err());
    }
}
