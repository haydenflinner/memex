//! Sealed-box wraps, how a roster key reaches one member.
//!
//! A wrap seals a 32-byte secret (a person or group box secret, or a
//! page key) to one recipient's X25519 public key: an ephemeral X25519
//! keypair, `HKDF-SHA256(DH(e, R), salt = e_pub ‖ R, "lit/wrap/2")` as
//! an AES-256-GCM key, a random nonce. The AAD binds the wrap to where
//! it sits (roster, epoch, recipient), so a host can't move a wrap to
//! another slot and have it open there.
//!
//! Recipients: a device or a link or a keycard is an ed25519 key bridged
//! to X25519 ([`crate::identity`]); a person or group is its current
//! box public key. Box keys are plain X25519 keypairs minted per epoch.
//!
//! The wire form is `<recipient-epoch>.<b64(e_pub ‖ nonce ‖ ct)>`:
//! the recipient epoch says which of the recipient's box secrets opens
//! it (always 0 for an ed25519-bridged recipient, which has one key).

use crate::hybrid::{self, HybridKey};
use crate::{b64, rand32, rand_n, unb64, Error, Result};
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroize;

/// One box epoch's keypair — a person's or group's X25519 identity
/// for that epoch.
#[derive(Clone)]
pub struct BoxKey {
    pub epoch: u32,
    secret: [u8; 32],
}

impl BoxKey {
    pub fn mint(epoch: u32) -> Self {
        Self {
            epoch,
            secret: rand32(),
        }
    }
    pub fn from_secret(epoch: u32, secret: [u8; 32]) -> Self {
        Self { epoch, secret }
    }
    pub fn secret(&self) -> &[u8; 32] {
        &self.secret
    }
    pub fn x_secret(&self) -> StaticSecret {
        StaticSecret::from(self.secret)
    }
    pub fn public(&self) -> [u8; 32] {
        PublicKey::from(&self.x_secret()).to_bytes()
    }
}

impl Drop for BoxKey {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

fn kdf(shared: &[u8; 32], epk: &[u8; 32], rpk: &[u8; 32]) -> [u8; 32] {
    let mut salt = [0u8; 64];
    salt[..32].copy_from_slice(epk);
    salt[32..].copy_from_slice(rpk);
    let hk = Hkdf::<Sha256>::new(Some(&salt), shared);
    let mut k = [0u8; 32];
    hk.expand(b"lit/wrap/2", &mut k).expect("32 < 255*32");
    k
}

/// Seal `secret` to `recipient` (an X25519 public key at
/// `recipient_epoch`), bound to `aad`.
pub fn seal(
    recipient: &[u8; 32],
    recipient_epoch: u32,
    secret: &[u8],
    aad: &[u8],
) -> Result<String> {
    let e = StaticSecret::from(rand32());
    let epk = PublicKey::from(&e).to_bytes();
    let shared = e.diffie_hellman(&PublicKey::from(*recipient)).to_bytes();
    if shared == [0u8; 32] {
        return Err(Error::NonContributory);
    }
    let key = kdf(&shared, &epk, recipient);
    let nonce: [u8; 12] = rand_n();
    let ct = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| Error::Kdf)?
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: secret, aad })
        .map_err(|_| Error::Decrypt)?;
    let mut out = Vec::with_capacity(32 + 12 + ct.len());
    out.extend_from_slice(&epk);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(format!("{recipient_epoch}.{}", b64(&out)))
}

/// Is this wire wrap the hybrid (`x`-prefixed) form?
pub fn is_hybrid(wrap: &str) -> bool {
    wrap.starts_with('x')
}

fn hybrid_kdf(shared: &[u8; 32], ct: &[u8], recipient: &[u8]) -> [u8; 32] {
    let mut salt = Vec::with_capacity(ct.len() + recipient.len());
    salt.extend_from_slice(ct);
    salt.extend_from_slice(recipient);
    let hk = Hkdf::<Sha256>::new(Some(&salt), shared);
    let mut k = [0u8; 32];
    hk.expand(b"lit/wrap/3/xwing-d06", &mut k).expect("32 < 255*32");
    k
}

// r[impl sec.kem.hybrid] r[impl sec.kem.never-pq-alone]
/// Seal `secret` to a recipient X-Wing draft-06 public key. The wire
/// form is `x<recipient-epoch>.<b64(kem-ct ‖ nonce ‖ ct)>`; the `x`
/// makes old readers refuse cleanly instead of misparsing the large KEM
/// ciphertext as an X25519 ephemeral key.
pub fn seal_hybrid(
    recipient: &[u8; hybrid::PUBLIC_KEY_LEN],
    recipient_epoch: u32,
    secret: &[u8],
    aad: &[u8],
) -> Result<String> {
    let (kemct, shared) = hybrid::encapsulate(recipient)?;
    let key = hybrid_kdf(&shared, &kemct, recipient);
    let nonce: [u8; 12] = rand_n();
    let ct = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| Error::Kdf)?
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: secret, aad })
        .map_err(|_| Error::Decrypt)?;
    let mut out = Vec::with_capacity(hybrid::CIPHERTEXT_LEN + 12 + ct.len());
    out.extend_from_slice(&kemct);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(format!("x{recipient_epoch}.{}", b64(&out)))
}

/// Open a hybrid wrap with the recipient's X-Wing key.
pub fn open_hybrid(key: &HybridKey, wrap: &str, aad: &[u8]) -> Result<Vec<u8>> {
    if !is_hybrid(wrap) {
        return Err(Error::BadFormat("hybrid wrap"));
    }
    let (_, body) = wrap.split_once('.').ok_or(Error::BadFormat("wrap"))?;
    let raw = unb64(body)?;
    if raw.len() < hybrid::CIPHERTEXT_LEN + 12 + 16 {
        return Err(Error::BadFormat("hybrid wrap length"));
    }
    let kemct = &raw[..hybrid::CIPHERTEXT_LEN];
    let shared = key.decapsulate(kemct)?;
    let keybits = hybrid_kdf(&shared, kemct, key.public());
    Aes256Gcm::new_from_slice(&keybits)
        .map_err(|_| Error::Kdf)?
        .decrypt(
            Nonce::from_slice(&raw[hybrid::CIPHERTEXT_LEN..hybrid::CIPHERTEXT_LEN + 12]),
            Payload {
                msg: &raw[hybrid::CIPHERTEXT_LEN + 12..],
                aad,
            },
        )
        .map_err(|_| Error::Decrypt)
}

pub fn open32_hybrid(key: &HybridKey, wrap: &str, aad: &[u8]) -> Result<[u8; 32]> {
    open_hybrid(key, wrap, aad)?
        .try_into()
        .map_err(|_| Error::BadFormat("wrapped secret length"))
}

/// The recipient epoch a wrap names, which box secret opens it.
pub fn wrap_epoch(wrap: &str) -> Result<u32> {
    let (e, _) = wrap.split_once('.').ok_or(Error::BadFormat("wrap"))?;
    e.strip_prefix('x').unwrap_or(e).parse().map_err(|_| Error::BadFormat("wrap epoch"))
}

/// Open a wrap with the recipient's X25519 secret.
pub fn open(secret: &StaticSecret, wrap: &str, aad: &[u8]) -> Result<Vec<u8>> {
    let (_, body) = wrap.split_once('.').ok_or(Error::BadFormat("wrap"))?;
    let raw = unb64(body)?;
    if raw.len() < 32 + 12 + 16 {
        return Err(Error::BadFormat("wrap length"));
    }
    let epk: [u8; 32] = raw[..32].try_into().expect("32");
    let rpk = PublicKey::from(secret).to_bytes();
    let shared = secret.diffie_hellman(&PublicKey::from(epk)).to_bytes();
    let key = kdf(&shared, &epk, &rpk);
    Aes256Gcm::new_from_slice(&key)
        .map_err(|_| Error::Kdf)?
        .decrypt(
            Nonce::from_slice(&raw[32..44]),
            Payload {
                msg: &raw[44..],
                aad,
            },
        )
        .map_err(|_| Error::Decrypt)
}

/// Open a wrap whose payload is exactly 32 bytes (every roster secret).
pub fn open32(secret: &StaticSecret, wrap: &str, aad: &[u8]) -> Result<[u8; 32]> {
    open(secret, wrap, aad)?
        .try_into()
        .map_err(|_| Error::BadFormat("wrapped secret length"))
}

/// Earlier epochs' secrets, sealed under the current epoch's secret so
/// a member who arrives later can still open wraps and envelopes
/// addressed to old epochs.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct History {
    pub secrets: Vec<(u32, [u8; 32])>,
}

impl Drop for History {
    fn drop(&mut self) {
        for (_, s) in &mut self.secrets {
            s.zeroize();
        }
    }
}

fn history_key(current: &[u8; 32]) -> [u8; 32] {
    let hk = Hkdf::<Sha256>::new(None, current);
    let mut k = [0u8; 32];
    hk.expand(b"lit/history/1", &mut k).expect("32 < 255*32");
    k
}

pub fn seal_history(current: &[u8; 32], h: &History, aad: &[u8]) -> Result<String> {
    let pt = postcard::to_allocvec(h).map_err(|e| Error::Decode(e.to_string()))?;
    let nonce: [u8; 12] = rand_n();
    let ct = Aes256Gcm::new_from_slice(&history_key(current))
        .map_err(|_| Error::Kdf)?
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: &pt, aad })
        .map_err(|_| Error::Decrypt)?;
    let mut out = nonce.to_vec();
    out.extend_from_slice(&ct);
    Ok(b64(&out))
}

pub fn open_history(current: &[u8; 32], sealed: &str, aad: &[u8]) -> Result<History> {
    let raw = unb64(sealed)?;
    if raw.len() < 12 + 16 {
        return Err(Error::BadFormat("history length"));
    }
    let pt = Aes256Gcm::new_from_slice(&history_key(current))
        .map_err(|_| Error::Kdf)?
        .decrypt(
            Nonce::from_slice(&raw[..12]),
            Payload {
                msg: &raw[12..],
                aad,
            },
        )
        .map_err(|_| Error::Decrypt)?;
    postcard::from_bytes(&pt).map_err(|_| Error::BadFormat("history"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::IdentityKey;

    #[test]
    fn seal_open_box_and_device() {
        let bk = BoxKey::mint(3);
        let w = seal(
            &bk.public(),
            bk.epoch,
            b"0123456789abcdef0123456789abcdef",
            b"ctx",
        )
        .unwrap();
        assert_eq!(wrap_epoch(&w).unwrap(), 3);
        assert_eq!(
            &open32(&bk.x_secret(), &w, b"ctx").unwrap(),
            b"0123456789abcdef0123456789abcdef"
        );
        // The AAD is the slot: a wrap moved elsewhere doesn't open.
        assert!(open(&bk.x_secret(), &w, b"other").is_err());
        // A device's bridged X25519 key is a recipient like any other.
        let dev = IdentityKey::generate();
        let w = seal(&dev.x_public().to_bytes(), 0, &[7u8; 32], b"d").unwrap();
        assert_eq!(open32(&dev.x_secret(), &w, b"d").unwrap(), [7u8; 32]);
        assert!(open(&BoxKey::mint(0).x_secret(), &w, b"d").is_err());
    }

    // r[verify sec.kem.hybrid]
    #[test]
    fn hybrid_wrap_roundtrip_and_legacy_refusal() {
        let key = crate::hybrid::HybridKey::mint().unwrap();
        let wrap = seal_hybrid(key.public(), 7, b"0123456789abcdef0123456789abcdef", b"aad").unwrap();
        assert!(is_hybrid(&wrap));
        assert_eq!(wrap_epoch(&wrap).unwrap(), 7);
        assert_eq!(open32_hybrid(&key, &wrap, b"aad").unwrap(), *b"0123456789abcdef0123456789abcdef");
        assert!(open32_hybrid(&key, &wrap, b"other").is_err());
        assert!(open32_hybrid(&crate::hybrid::HybridKey::mint().unwrap(), &wrap, b"aad").is_err());
    }

    #[test]
    fn history_round_trips_and_binds() {
        let cur = [9u8; 32];
        let h = History {
            secrets: vec![(0, [1u8; 32]), (1, [2u8; 32])],
        };
        let s = seal_history(&cur, &h, b"r").unwrap();
        let back = open_history(&cur, &s, b"r").unwrap();
        assert_eq!(back.secrets, h.secrets);
        assert!(open_history(&[8u8; 32], &s, b"r").is_err());
        assert!(open_history(&cur, &s, b"x").is_err());
    }
}
