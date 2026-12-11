//! Device identity: the ed25519 endpoint key (iroh `SecretKey`,
//! the `who.id` hex peers already know) bridged to X25519 for DH.
//!
//! ed25519 and X25519 share Curve25519. The birational map from the
//! Edwards public key to the Montgomery u-coordinate and the SHA-512
//! clamp of the seed are the standard libsodium conversion, so the
//! *same* key material is the signing identity and the DH identity.
//! Signal's own identities are likewise one keypair used for both.
//! No second identity key exists anywhere in the system.

use crate::{hex_lower, unhex, Error, Result};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use sha2::{Digest, Sha512};
use x25519_dalek::{PublicKey as XPublicKey, StaticSecret as XSecret};

/// One device's identity. Wraps the same 32-byte seed the iroh
/// endpoint uses. A browser hands in `Endpoint::secretHex`, the
/// keeper its secret key bytes.
#[derive(Clone)]
pub struct IdentityKey {
    ed: SigningKey,
}

impl IdentityKey {
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self {
            ed: SigningKey::from_bytes(seed),
        }
    }

    /// From a hex secret (the form `Endpoint::secretHex` returns).
    pub fn from_secret_hex(hex: &str) -> Result<Self> {
        let raw = unhex(hex)?;
        let seed: [u8; 32] = raw
            .try_into()
            .map_err(|_| Error::BadFormat("secret key must be 32 bytes"))?;
        Ok(Self::from_seed(&seed))
    }

    pub fn generate() -> Self {
        Self::from_seed(&crate::rand32())
    }

    pub fn verifying_key(&self) -> VerifyingKey {
        self.ed.verifying_key()
    }

    /// Public key bytes, what an endpoint id encodes.
    pub fn public_bytes(&self) -> [u8; 32] {
        self.ed.verifying_key().to_bytes()
    }

    /// Endpoint id, lowercase hex ed pub, as `Conn::remoteId` prints.
    pub fn device_id(&self) -> String {
        hex_lower(&self.public_bytes())
    }

    /// The X25519 side of this identity (birtional map on the ed pub).
    pub fn x_public(&self) -> XPublicKey {
        ed_to_x_public(&self.public_bytes()).expect("own key decompresses")
    }

    /// The X25519 secret side: `clamp(SHA-512(seed)[..32])`, clamping
    /// is applied inside `StaticSecret`'s scalar multiplication, as in
    /// libsodium's `crypto_sign_ed25519_sk_to_curve25519`.
    pub fn x_secret(&self) -> XSecret {
        let h = Sha512::digest(self.ed.to_bytes());
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&h[..32]);
        XSecret::from(bytes)
    }

    pub fn seed_bytes(&self) -> [u8; 32] {
        self.ed.to_bytes()
    }

    /// Sign `msg` under the identity (the `Endpoint::sign` equivalent).
    pub fn sign(&self, msg: &[u8]) -> Signature {
        self.ed.sign(msg)
    }
}

/// Edwards → Montgomery map on public bytes, for converting a peer's
/// endpoint id into its DH identity without holding its secret.
pub fn ed_to_x_public(ed_pub: &[u8; 32]) -> Result<XPublicKey> {
    let vk = VerifyingKey::from_bytes(ed_pub).map_err(|_| Error::BadFormat("ed25519 pub"))?;
    Ok(XPublicKey::from(vk.to_montgomery().to_bytes()))
}

/// `VerifyingKey` from an endpoint-id hex string.
pub fn verify_key_of(device_id: &str) -> Result<VerifyingKey> {
    let raw = unhex(device_id)?;
    let bytes: [u8; 32] = raw
        .try_into()
        .map_err(|_| Error::BadFormat("endpoint id must be 32-byte hex"))?;
    VerifyingKey::from_bytes(&bytes).map_err(|_| Error::BadFormat("ed25519 pub"))
}

/// Verify `sig` (64 raw bytes or a b64/hex string) under `device_id`.
pub fn verify_sig(device_id: &str, msg: &[u8], sig: &[u8]) -> Result<()> {
    let vk = verify_key_of(device_id)?;
    let arr: [u8; 64] = sig
        .try_into()
        .map_err(|_| Error::BadFormat("sig must be 64 bytes"))?;
    vk.verify(msg, &Signature::from_bytes(&arr))
        .map_err(|_| Error::BadSig)
}
