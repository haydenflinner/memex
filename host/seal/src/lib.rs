//! `literate-seal`. The cryptography under `docs/network.md`.
//!
//! * **Rosters** ([`roster`]). The signed, hash-chained record of a
//!   person, group or page: members, roles, key epochs. One structure
//!   and one set of rules decide every access question, for hosts and
//!   readers alike.
//! * **Wraps** ([`boxkey`]). A roster key sealed to one member's
//!   X25519 key (ephemeral DH → HKDF → AES-256-GCM), with earlier
//!   epochs carried as sealed history.
//! * **Envelopes** ([`envelope`]). Every page write, AES-256-GCM under
//!   the page key and signed by the writing device, citing the roster
//!   state it was written under.
//! * **Identity** ([`identity`]). A device's ed25519 endpoint key,
//!   bridged to X25519 so the same key signs and receives wraps.
//! * **Escrow** ([`escrow`]). PBKDF2 → AES-256-GCM password wraps, the
//!   same format `host/web/src/secrets.ts`'s `wrapSecret` emits, so a
//!   stolen local store yields ciphertext.

pub mod authorship;
pub mod batchsig;
pub mod blob;
pub mod boxkey;
pub mod cap;
pub mod guardian;
pub mod envelope;
pub mod escrow;
pub mod hybrid;
pub mod identity;
pub mod keycard;
pub mod objval;
pub mod pqhybrid;
pub mod roster;
pub mod sigdedup;
pub mod suite;

/// Crate-wide error.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("malformed encoding: {0}")]
    BadFormat(&'static str),
    #[error("signature does not verify")]
    BadSig,
    #[error("DH output is non-contributory")]
    NonContributory,
    #[error("decryption failed (bad key or tamper)")]
    Decrypt,
    #[error("decode: {0}")]
    Decode(String),
    #[error("kdf expand failed")]
    Kdf,
    #[error("wrong password or unknown wrap format")]
    Escrow,
    #[error("refused: {0}")]
    Refused(&'static str),
}

pub type Result<T> = std::result::Result<T, Error>;

// Encoding helpers are pub. The keeper's sealed-path and the wasm
// facade both build and parse wire bodies outside this crate.
pub fn b64(bytes: &[u8]) -> String {
    data_encoding::BASE64.encode(bytes)
}
pub fn unb64(s: &str) -> Result<Vec<u8>> {
    data_encoding::BASE64
        .decode(s.trim().as_bytes())
        .map_err(|_| Error::BadFormat("base64"))
}
pub fn b64u(bytes: &[u8]) -> String {
    data_encoding::BASE64URL_NOPAD.encode(bytes)
}
pub fn unb64u(s: &str) -> Result<Vec<u8>> {
    data_encoding::BASE64URL_NOPAD
        .decode(s.trim().as_bytes())
        .map_err(|_| Error::BadFormat("base64url"))
}
pub fn hex_lower(bytes: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(bytes)
}
pub fn unhex(s: &str) -> Result<Vec<u8>> {
    data_encoding::HEXLOWER_PERMISSIVE
        .decode(s.trim().as_bytes())
        .map_err(|_| Error::BadFormat("hex"))
}

pub(crate) fn rand32() -> [u8; 32] {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).expect("getrandom");
    b
}

pub(crate) fn rand_n<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).expect("getrandom");
    b
}
