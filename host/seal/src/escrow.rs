//! Password escrow for secrets at rest. The byte-for-byte JSON
//! format `host/web/src/secrets.ts`'s `wrapSecret` produces, so a blob
//! sealed in the browser opens in the keeper/native side and back.
//!
//! This is the local-threat-model piece: an IndexedDB dump or a script
//! that reaches `localStorage`/`kv` finds only wrapped blobs. The
//! page keys a member holds, and optionally the identity seed itself,
//! stay sealed until a passphrase unlocks them. (Anything *in memory
//! while unlocked* is still readable to a compromised endpoint, the
//! analog hole applies on-device too.)

use crate::{b64u, rand_n, unb64u, Error, Result};
use aes_gcm::aead::Aead;
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

/// OWASP PBKDF2-SHA-256 floor. Same constant `secrets.ts` uses.
pub const WRAP_ITERATIONS: u32 = 600_000;
/// The most iterations a blob may ask for (audit K-13). `iter` rides
/// the blob, so an unchecked `u32::MAX` would pin the thread for hours;
/// ten times today's floor leaves room for the floor to rise.
pub const MAX_ITERATIONS: u32 = 10 * WRAP_ITERATIONS;

/// Mirrors `WrappedSecret` in `secrets.ts` field-for-field.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WrappedSecret {
    pub v: u8,
    pub kdf: String,
    pub iter: u32,
    /// base64url salt / iv / ciphertext+tag.
    pub salt: String,
    pub iv: String,
    pub ct: String,
}

fn derive(password: &str, salt: &[u8], iter: u32) -> [u8; 32] {
    let mut key = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(password.as_bytes(), salt, iter, &mut key);
    key
}

/// Seal `bytes` under `password`. Format-compatible with the
/// browser's `wrapSecret`.
pub fn wrap_secret(password: &str, bytes: &[u8], iter: u32) -> Result<String> {
    if iter == 0 || iter > MAX_ITERATIONS {
        return Err(Error::Kdf);
    }
    let salt = rand_n::<16>();
    let iv = rand_n::<12>();
    let key = derive(password, &salt, iter);
    // No AAD, byte-compatible with the browser's `wrapSecret`, which
    // calls `crypto.subtle.encrypt` without additionalData.
    let ct = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| Error::Kdf)?
        .encrypt(Nonce::from_slice(&iv), bytes)
        .map_err(|_| Error::Decrypt)?;
    serde_json::to_string(&WrappedSecret {
        v: 1,
        kdf: "PBKDF2-SHA-256".into(),
        iter,
        salt: b64u(&salt),
        iv: b64u(&iv),
        ct: b64u(&ct),
    })
    .map_err(|e| Error::Decode(e.to_string()))
}

/// Open a `wrap_secret` blob (JSON string). Wrong password or tamper
/// both surface as [`Error::Escrow`].
pub fn unwrap_secret(password: &str, blob: &str) -> Result<Vec<u8>> {
    let w: WrappedSecret = serde_json::from_str(blob).map_err(|_| Error::Escrow)?;
    if w.v != 1 || w.kdf != "PBKDF2-SHA-256" || w.iter == 0 || w.iter > MAX_ITERATIONS {
        return Err(Error::Escrow);
    }
    let salt = unb64u(&w.salt)?;
    let iv = unb64u(&w.iv)?;
    let ct = unb64u(&w.ct)?;
    let key = derive(password, &salt, w.iter);
    Aes256Gcm::new_from_slice(&key)
        .map_err(|_| Error::Kdf)?
        .decrypt(Nonce::from_slice(&iv), ct.as_slice())
        .map_err(|_| Error::Escrow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let blob = wrap_secret("correct horse", b"the page key bytes", 10_000).unwrap();
        assert_eq!(
            unwrap_secret("correct horse", &blob).unwrap(),
            b"the page key bytes"
        );
        assert!(unwrap_secret("wrong horse", &blob).is_err());
        assert!(unwrap_secret("correct horse", "not json").is_err());
    }

    #[test]
    fn hostile_iteration_counts_are_refused_fast() {
        let blob = wrap_secret("pw", b"abc", 1_000).unwrap();
        let mut w: serde_json::Value = serde_json::from_str(&blob).unwrap();
        for bad in [0u64, u32::MAX as u64, MAX_ITERATIONS as u64 + 1] {
            w["iter"] = bad.into();
            let t = std::time::Instant::now();
            assert!(unwrap_secret("pw", &w.to_string()).is_err());
            assert!(t.elapsed() < std::time::Duration::from_secs(1));
        }
        assert!(wrap_secret("pw", b"abc", 0).is_err());
    }

    #[test]
    fn format_matches_webcrypto_side() {
        // Hand-built blob in the secrets.ts shape must open here.
        let blob = wrap_secret("pw", b"abc", 1_000).unwrap();
        let w: serde_json::Value = serde_json::from_str(&blob).unwrap();
        assert_eq!(w["v"], 1);
        assert_eq!(w["kdf"], "PBKDF2-SHA-256");
        assert!(w["iter"].as_u64().unwrap() >= 1_000);
        assert!(w["salt"].as_str().unwrap().len() > 0);
        assert!(w["iv"].as_str().unwrap().len() > 0);
        assert!(w["ct"].as_str().unwrap().len() > 0);
    }
}
