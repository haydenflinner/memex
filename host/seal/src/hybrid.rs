//! Hybrid X25519 + ML-KEM-768 key establishment (X-Wing draft-06).
//!
//! This is a migration spike around standardized pieces, not a homebrew
//! primitive: ML-KEM-768 is FIPS 203, X25519 is the existing classical
//! side, and the combiner is the X-Wing draft construction implemented
//! by libcrux. We deliberately do not expose ML-KEM-only operation.

use crate::{Error, Result, hex_lower, rand32, unhex};
use hkdf::Hkdf;
use libcrux_kem::{Algorithm, Ct, PrivateKey, PublicKey, key_gen_derand};
use sha2::Sha256;

const ALG: Algorithm = Algorithm::XWingKemDraft06;
pub const HYBRID_SUITE: &str = crate::suite::WRAP_XWING_D06_AES256GCM;
pub const PUBLIC_KEY_LEN: usize = 1216;
pub const PRIVATE_SEED_LEN: usize = 32;
pub const CIPHERTEXT_LEN: usize = 1120;
pub const SHARED_SECRET_LEN: usize = 32;

/// Derive a hybrid KEM seed from already-secret key material. This is
/// key generation for the migration binding, not a public-key derivation:
/// anyone holding the high-entropy device/box secret can reproduce the
/// hybrid key, nobody holding only its public half can.
pub fn derive_seed(secret: &[u8; 32], info: &[u8]) -> [u8; PRIVATE_SEED_LEN] {
    let hk = Hkdf::<Sha256>::new(None, secret);
    let mut out = [0u8; PRIVATE_SEED_LEN];
    hk.expand(info, &mut out).expect("32 < 255*32");
    out
}

pub fn device_key(seed: &[u8; 32]) -> Result<HybridKey> {
    HybridKey::from_seed(derive_seed(seed, b"lit/xwing-device/1"))
}

pub fn box_key(secret: &[u8; 32]) -> Result<HybridKey> {
    HybridKey::from_seed(derive_seed(secret, b"lit/xwing-box/1"))
}

fn bad<T>(what: &'static str) -> Result<T> {
    Err(Error::BadFormat(what))
}

/// One long-lived hybrid KEM key. The private encoding is the X-Wing
/// 32-byte seed; the public encoding is ML-KEM-768 public key ‖ X25519
/// public key (1216 bytes). The seed expands deterministically inside
/// libcrux on every decapsulation.
pub struct HybridKey {
    seed: [u8; PRIVATE_SEED_LEN],
    public: [u8; PUBLIC_KEY_LEN],
}

impl HybridKey {
    pub fn mint() -> Result<Self> {
        Self::from_seed(rand32())
    }

    pub fn from_seed(seed: [u8; PRIVATE_SEED_LEN]) -> Result<Self> {
        let (_sk, pk) = key_gen_derand(ALG, &seed).map_err(|_| Error::Kdf)?;
        let raw = pk.encode();
        let public: [u8; PUBLIC_KEY_LEN] = raw.try_into().map_err(|_| Error::Kdf)?;
        Ok(Self { seed, public })
    }

    pub fn from_seed_hex(hex: &str) -> Result<Self> {
        let raw = unhex(hex)?;
        let seed: [u8; PRIVATE_SEED_LEN] = raw
            .try_into()
            .map_err(|_| Error::BadFormat("hybrid seed must be 32 bytes"))?;
        Self::from_seed(seed)
    }

    pub fn seed(&self) -> &[u8; PRIVATE_SEED_LEN] {
        &self.seed
    }

    pub fn seed_hex(&self) -> String {
        hex_lower(&self.seed)
    }

    pub fn public(&self) -> &[u8; PUBLIC_KEY_LEN] {
        &self.public
    }

    pub fn public_hex(&self) -> String {
        hex_lower(&self.public)
    }

    pub fn decapsulate(&self, ciphertext: &[u8]) -> Result<[u8; SHARED_SECRET_LEN]> {
        if ciphertext.len() != CIPHERTEXT_LEN {
            return bad("hybrid ciphertext length");
        }
        let sk = PrivateKey::decode(ALG, &self.seed)
            .map_err(|_| Error::BadFormat("hybrid private key"))?;
        let ct = Ct::decode(ALG, ciphertext).map_err(|_| Error::BadFormat("hybrid ciphertext"))?;
        let ss = ct.decapsulate(&sk).map_err(|_| Error::Decrypt)?.encode();
        ss.try_into().map_err(|_| Error::Decrypt)
    }
}

/// Encapsulate to a public key. Returns `(ciphertext, shared_secret)`.
pub fn encapsulate(public_key: &[u8]) -> Result<(Vec<u8>, [u8; SHARED_SECRET_LEN])> {
    if public_key.len() != PUBLIC_KEY_LEN {
        return bad("hybrid public key length");
    }
    let pk =
        PublicKey::decode(ALG, public_key).map_err(|_| Error::BadFormat("hybrid public key"))?;
    // X-Wing encapsulation randomness is ML-KEM randomness ‖ X25519
    // ephemeral seed, 32 + 32 bytes. Supplying it explicitly keeps the
    // wasm binding independent of libcrux's rand feature split.
    let mut entropy = [0u8; 64];
    entropy[..32].copy_from_slice(&rand32());
    entropy[32..].copy_from_slice(&rand32());
    let (ss, ct) = pk.encapsulate_derand(&entropy).map_err(|_| Error::Kdf)?;
    let ssraw = ss.encode();
    let ss: [u8; SHARED_SECRET_LEN] = ssraw.try_into().map_err(|_| Error::Kdf)?;
    let ct = ct.encode();
    if ct.len() != CIPHERTEXT_LEN {
        return Err(Error::Kdf);
    }
    Ok((ct, ss))
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify sec.kem.hybrid]
    #[test]
    fn xwing_roundtrip_and_negative_cases() {
        let a = HybridKey::mint().unwrap();
        let b = HybridKey::mint().unwrap();
        assert_eq!(a.public().len(), PUBLIC_KEY_LEN);
        let (ct, ss1) = encapsulate(a.public()).unwrap();
        assert_eq!(ct.len(), CIPHERTEXT_LEN);
        assert_eq!(a.decapsulate(&ct).unwrap(), ss1);
        assert_ne!(b.decapsulate(&ct).unwrap(), ss1);
        assert!(encapsulate(&a.public()[..PUBLIC_KEY_LEN - 1]).is_err());
        assert!(a.decapsulate(&ct[..CIPHERTEXT_LEN - 1]).is_err());
    }

    #[test]
    fn deterministic_seed_expansion_is_stable() {
        let seed = [7u8; 32];
        let a = HybridKey::from_seed(seed).unwrap();
        let b = HybridKey::from_seed(seed).unwrap();
        assert_eq!(a.public(), b.public());
        assert_eq!(a.public().len(), 1216);
    }
}
