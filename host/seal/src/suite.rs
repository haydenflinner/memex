//! Cipher-suite registry: the one inventory every protocol version names.
//!
//! The id grammar follows `webkey.ts`:
//! `lit/suite/1/<key-establishment>+<signing>+<bulk-encryption>`.
//! `none` means that leg is absent in the object using the suite. The
//! object format itself still has its own version (`lit/env/3`, a roster
//! domain, an MLS cipher suite, or the sync `hi.v`); the suite id names
//! the cryptographic primitives inside that format.

use crate::{Error, Result};

/// Cipher-suite ids are versioned as a family. New ids are appended;
/// old ids stay readable for old ciphertexts.
pub const SUITE_FAMILY_V: u32 = 1;

/// The current classical page-write construction: Ed25519 authorship
/// signatures over AES-256-GCM ciphertexts. Key establishment is not
/// inside the envelope; the page key arrives through a wrap suite.
pub const ENVELOPE_ED25519_AES256GCM: &str = "lit/suite/1/none+ed25519+aes-256-gcm";
/// The batch-signed post-quantum page-write construction specified in
/// `sec.sign.batch`: one ML-DSA-44 signature covers a Merkle root over
/// many write hashes; each write carries an inclusion proof.
pub const ENVELOPE_BATCH_ML_DSA_44_AES256GCM: &str = "lit/suite/1/none+batch-ml-dsa-44+aes-256-gcm";
/// Classical roster key wrap: ephemeral X25519, HKDF-SHA-256 and
/// AES-256-GCM. This is the harvest-now-decrypt-later weak link.
pub const WRAP_X25519_AES256GCM: &str = "lit/suite/1/x25519+none+aes-256-gcm";
/// Hybrid roster key wrap spike: X-Wing draft-06 (X25519 + FIPS 203
/// ML-KEM-768) with HKDF-SHA-256 and AES-256-GCM. The hybrid KEM is a
/// draft combiner over standardized primitives; it is never ML-KEM alone.
pub const WRAP_XWING_D06_AES256GCM: &str = "lit/suite/1/xwing-d06+none+aes-256-gcm";
/// Classical Ed25519 signature-only objects: roster ops, handles,
/// names, channel objects, capabilities and the transparency head.
pub const SIGN_ED25519: &str = "lit/suite/1/none+ed25519+none";
/// Hybrid Ed25519 + FIPS 204 ML-DSA-65 signatures for persisted and
/// transmitted federation records. Both signatures must verify.
pub const SIGN_HYBRID_ED25519_ML_DSA_65: &str = "lit/suite/1/none+ed25519-ml-dsa-65+none";
/// Hybrid X-Wing (X25519 + FIPS 203 ML-KEM-768) + Ed25519/ML-DSA-65 +
/// AES-256-GCM sealed envelope suite for federated Castles and persisted boxes.
pub const ENVELOPE_XWING_ED25519_ML_DSA_65_AES256GCM: &str =
    "lit/suite/1/xwing-d06+ed25519-ml-dsa-65+aes-256-gcm";
/// Batch ML-DSA-44 signature-only objects. ML-DSA-44 is FIPS 204;
/// the batching construction is Nina's Merkle inclusion format.
pub const SIGN_BATCH_ML_DSA_44: &str = "lit/suite/1/none+batch-ml-dsa-44+none";
/// Password escrow: PBKDF2-SHA-256 plus AES-256-GCM.
pub const ESCROW_PBKDF2_AES256GCM: &str = "lit/suite/1/pbkdf2-sha256+none+aes-256-gcm";
/// Sealed blobs: BLAKE3/HKDF-SHA-256 key derivation plus AES-256-GCM.
pub const BLOB_BLAKE3_AES256GCM: &str = "lit/suite/1/blake3+none+aes-256-gcm";
/// The current page-sync transport protocol version. Transport cipher
/// negotiation belongs to QUIC/TLS; this id names the application wire.
pub const TRANSPORT_PAGE_SYNC_V11: &str = "lit/page-sync/1+hi-v11";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuiteClass {
    Envelope,
    Wrap,
    Signature,
    Symmetric,
    Transport,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SuiteInfo {
    pub id: &'static str,
    pub class: SuiteClass,
    /// Higher is stronger within one class. Classical entries are 10,
    /// standardized post-quantum entries 20, hybrid key establishment 30.
    pub strength: u8,
    pub post_quantum: bool,
    pub hybrid: bool,
    pub note: &'static str,
}

// r[impl sec.suite]
pub const SUITES: &[SuiteInfo] = &[
    SuiteInfo {
        id: ENVELOPE_ED25519_AES256GCM,
        class: SuiteClass::Envelope,
        strength: 10,
        post_quantum: false,
        hybrid: false,
        note: "classical Ed25519 page-write signature; AES-256-GCM bulk encryption",
    },
    SuiteInfo {
        id: ENVELOPE_BATCH_ML_DSA_44_AES256GCM,
        class: SuiteClass::Envelope,
        strength: 20,
        post_quantum: true,
        hybrid: false,
        note: "FIPS 204 ML-DSA-44 batch signature; AES-256-GCM bulk encryption",
    },
    SuiteInfo {
        id: WRAP_X25519_AES256GCM,
        class: SuiteClass::Wrap,
        strength: 10,
        post_quantum: false,
        hybrid: false,
        note: "classical ephemeral X25519 key establishment",
    },
    SuiteInfo {
        id: WRAP_XWING_D06_AES256GCM,
        class: SuiteClass::Wrap,
        strength: 30,
        post_quantum: true,
        hybrid: true,
        note: "hybrid X25519 + ML-KEM-768 through X-Wing draft-06",
    },
    SuiteInfo {
        id: SIGN_ED25519,
        class: SuiteClass::Signature,
        strength: 10,
        post_quantum: false,
        hybrid: false,
        note: "classical Ed25519 signature",
    },
    SuiteInfo {
        id: SIGN_HYBRID_ED25519_ML_DSA_65,
        class: SuiteClass::Signature,
        strength: 30,
        post_quantum: true,
        hybrid: true,
        note: "hybrid Ed25519 + FIPS 204 ML-DSA-65 dual signature",
    },
    SuiteInfo {
        id: ENVELOPE_XWING_ED25519_ML_DSA_65_AES256GCM,
        class: SuiteClass::Envelope,
        strength: 30,
        post_quantum: true,
        hybrid: true,
        note: "hybrid X-Wing (X25519 + ML-KEM-768) wrap + Ed25519/ML-DSA-65 signature + AES-256-GCM",
    },
    SuiteInfo {
        id: SIGN_BATCH_ML_DSA_44,
        class: SuiteClass::Signature,
        strength: 20,
        post_quantum: true,
        hybrid: false,
        note: "FIPS 204 ML-DSA-44 batch signature",
    },
    SuiteInfo {
        id: ESCROW_PBKDF2_AES256GCM,
        class: SuiteClass::Symmetric,
        strength: 20,
        post_quantum: true,
        hybrid: false,
        note: "password KDF plus AES-256-GCM; password strength dominates",
    },
    SuiteInfo {
        id: BLOB_BLAKE3_AES256GCM,
        class: SuiteClass::Symmetric,
        strength: 20,
        post_quantum: true,
        hybrid: false,
        note: "hash-derived AES-256-GCM blob sealing",
    },
    SuiteInfo {
        id: TRANSPORT_PAGE_SYNC_V11,
        class: SuiteClass::Transport,
        strength: 10,
        post_quantum: false,
        hybrid: false,
        note: "application wire version; QUIC/TLS key establishment is classical today",
    },
];

pub fn info(id: &str) -> Option<SuiteInfo> {
    SUITES.iter().copied().find(|s| s.id == id)
}

/// Parse a suite id or refuse it. Unknown suites are never guessed or
/// mapped to a near neighbour.
// r[impl sec.suite.unknown]
pub fn require(id: &str) -> Result<SuiteInfo> {
    info(id).ok_or(Error::BadFormat("unknown cipher suite"))
}

/// The implemented ids, strongest first inside their classes. This is
/// what `hi.crypto` advertises; it is a capability statement, not a
/// decision by itself.
pub fn implemented() -> Vec<&'static str> {
    let mut out: Vec<_> = SUITES.iter().map(|s| s.id).collect();
    out.sort_by_key(|id| std::cmp::Reverse(info(id).map(|s| s.strength).unwrap_or(0)));
    out
}

/// Pick the strongest suite common to both lists within `class`. An
/// explicit choice is honoured only when both sides really implement it;
/// otherwise negotiation fails rather than silently substituting.
// r[impl sec.suite.negotiate]
pub fn negotiate(
    class: SuiteClass,
    ours: &[&str],
    theirs: &[&str],
    explicit: Option<&str>,
) -> Result<&'static str> {
    for id in explicit.into_iter() {
        let info = require(id)?;
        if info.class != class || !ours.contains(&id) || !theirs.contains(&id) {
            return Err(Error::Refused("chosen cipher suite is not common"));
        }
        return Ok(info.id);
    }
    let mut best: Option<SuiteInfo> = None;
    for id in ours {
        if !theirs.contains(id) {
            continue;
        }
        let Some(info) = info(id) else { continue };
        if info.class != class {
            continue;
        }
        if best.is_none_or(|b| info.strength > b.strength) {
            best = Some(info);
        }
    }
    best.map(|s| s.id)
        .ok_or(Error::Refused("no common cipher suite"))
}

/// The versioned crypto advertisement carried in `hi` frames. It is
/// deliberately small: a format version plus suite ids. A peer that
/// cannot parse it is simply a pre-agility peer.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CryptoHello {
    pub v: u32,
    pub suites: Vec<String>,
}

impl CryptoHello {
    pub fn current() -> Self {
        CryptoHello {
            v: 1,
            suites: implemented().into_iter().map(str::to_string).collect(),
        }
    }

    /// Validate an arriving advertisement. Unknown entries are preserved
    /// but not silently turned into support; validation means the shape
    /// is honestly versioned, not that every id is ours.
    pub fn checked(mut self) -> Result<Self> {
        if self.v != 1 {
            return Err(Error::BadFormat("crypto hello version"));
        }
        self.suites.retain(|id| info(id).is_some());
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify sec.suite] r[verify sec.suite.unknown] r[verify sec.suite.negotiate]
    #[test]
    fn registry_refuses_unknown_and_negotiates_strongest() {
        assert!(require(WRAP_XWING_D06_AES256GCM).unwrap().hybrid);
        assert!(require("lit/suite/1/x25519+none+aes-256-gcm").is_ok());
        assert!(require("lit/suite/1/x25519+none+aes-128-gcm").is_err());
        let ours = [WRAP_X25519_AES256GCM, WRAP_XWING_D06_AES256GCM];
        let theirs = [WRAP_XWING_D06_AES256GCM, WRAP_X25519_AES256GCM];
        assert_eq!(
            negotiate(SuiteClass::Wrap, &ours, &theirs, None).unwrap(),
            WRAP_XWING_D06_AES256GCM
        );
        assert_eq!(
            negotiate(
                SuiteClass::Wrap,
                &ours,
                &theirs,
                Some(WRAP_X25519_AES256GCM)
            )
            .unwrap(),
            WRAP_X25519_AES256GCM
        );
        assert!(
            negotiate(
                SuiteClass::Wrap,
                &ours,
                &[WRAP_X25519_AES256GCM],
                Some(WRAP_XWING_D06_AES256GCM)
            )
            .is_err()
        );
        assert!(negotiate(SuiteClass::Wrap, &ours, &[ENVELOPE_ED25519_AES256GCM], None).is_err());
    }

    #[test]
    fn hello_is_versioned_and_drops_nonlocal_ids() {
        let h = CryptoHello::current().checked().unwrap();
        assert_eq!(h.v, 1);
        assert!(h.suites.iter().any(|s| s == WRAP_XWING_D06_AES256GCM));
        let mut alien = h.clone();
        alien.suites.push("lit/suite/1/future+future+future".into());
        let alien = alien.checked().unwrap();
        assert!(!alien.suites.iter().any(|s| s.contains("future")));
        assert!(
            CryptoHello {
                v: 99,
                suites: vec![]
            }
            .checked()
            .is_err()
        );
    }
}
