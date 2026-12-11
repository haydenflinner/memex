//! Channel-object values sealed to a roster's epoch key. The `to`
//! field of an `Obj` (docs/channels.md).
//!
//! A channel object whose `to` names a roster carries its `value` as
//! `b64(nonce ‖ AES-256-GCM(plaintext))` under a key derived from that
//! roster's epoch secret — anyone who can reach the roster's key (its
//! members, at that epoch or through later history) opens it; everyone
//! else sees only routing metadata. The roster id is the AAD: a value
//! moved between objects or rosters doesn't open.
//! r[impl chan.sealed]

use crate::{b64, rand_n, unb64, Error, Result};
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use hkdf::Hkdf;
use sha2::Sha256;

fn key(secret: &[u8; 32]) -> [u8; 32] {
    let hk = Hkdf::<Sha256>::new(None, secret);
    let mut k = [0u8; 32];
    hk.expand(b"lit/objval/1", &mut k).expect("32 < 255*32");
    k
}

fn aad(to: &str) -> Vec<u8> {
    let mut v = b"lit/objval/1\0".to_vec();
    v.extend_from_slice(to.as_bytes());
    v
}

/// Seal `pt` under the roster-`to` epoch `secret`.
pub fn seal(secret: &[u8; 32], to: &str, pt: &[u8]) -> Result<String> {
    let nonce: [u8; 12] = rand_n();
    let ct = Aes256Gcm::new_from_slice(&key(secret))
        .map_err(|_| Error::Kdf)?
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: pt,
                aad: &aad(to),
            },
        )
        .map_err(|_| Error::Decrypt)?;
    let mut out = nonce.to_vec();
    out.extend_from_slice(&ct);
    Ok(b64(&out))
}

/// Open a sealed value with the roster-`to` epoch `secret`.
pub fn open(secret: &[u8; 32], to: &str, sealed: &str) -> Result<Vec<u8>> {
    let raw = unb64(sealed)?;
    if raw.len() < 12 + 16 {
        return Err(Error::BadFormat("objval length"));
    }
    Aes256Gcm::new_from_slice(&key(secret))
        .map_err(|_| Error::Kdf)?
        .decrypt(
            Nonce::from_slice(&raw[..12]),
            Payload {
                msg: &raw[12..],
                aad: &aad(to),
            },
        )
        .map_err(|_| Error::Decrypt)
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify chan.sealed]
    #[test]
    fn value_round_trips_and_binds() {
        let s = [7u8; 32];
        let ct = seal(&s, "page123", b"ink").unwrap();
        assert_eq!(open(&s, "page123", &ct).unwrap(), b"ink");
        // Another secret, another roster, a swapped string, all fail.
        assert!(open(&[8u8; 32], "page123", &ct).is_err());
        assert!(open(&s, "page456", &ct).is_err());
        assert!(open(&s, "page123", "junk").is_err());
    }
}
