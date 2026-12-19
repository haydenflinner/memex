//! Sealed keeper blobs, the Rust side of `host/web/src/blobseal.ts`
//! (docs/warc.md D9). Everything derives from the plaintext's blake3, the
//! hash a page already names a blob by:
//!
//!   id    = "s" + hex(HKDF-SHA256(hash, salt "nina-blob", "nina blob id v1", 32))
//!   key   = HKDF-SHA256(hash, salt "nina-blob", "nina blob key v1", 32)
//!   nonce = HKDF-SHA256(hash, salt "nina-blob", "nina blob nonce v1", 12)
//!   ct    = AES-256-GCM(key, nonce, plaintext, aad = id)
//!
//! The thin body needs this to read a blob a page names (`getblob`): the
//! keeper holds only the sealed copy under `id`. Keep it byte-for-byte in
//! step with blobseal.ts; the test vector below came from WebCrypto.
//!
//! v1 is convergent on the hash alone: whoever learns the hash opens the
//! blob. That is right for blobs whose hash is the capability (a pinned
//! module, a prop shared with strangers, a trophy's tape). A page's own
//! blobs are sealed v2 (🔒/blob-scope), keyed under a secret only the
//! page's readers hold, so a keeper that learns or guesses a hash can
//! neither open nor confirm the blob:
//!
//!   scope = HKDF-SHA256(genesis page key, salt "nina-blob",
//!                       "nina blob scope v2" || 0 || roster id, 32)
//!   id    = "s" + hex(HKDF-SHA256(hash, salt scope, "nina blob id v2", 32))
//!   key   = HKDF-SHA256(hash, salt scope, "nina blob key v2", 32)
//!   nonce = HKDF-SHA256(hash, salt scope, "nina blob nonce v2", 12)
//!   ct    = AES-256-GCM(key, nonce, plaintext, aad = id)
//!
//! A v2 plaintext is padded first (`pad`: `bytes ‖ 0x80 ‖ 0…` to a Padmé
//! bucket, at most 12% larger), so the keeper sees a bucket, not a size.
//!
//! A v2 id has the same `s` + 64 hex shape as a v1 id, so the keeper
//! cannot tell them apart and needs no change. The reader knows which it
//! asked for: v2 under the page's scope first, then v1 for old blobs.
//! The genesis key is the page's lowest epoch: every reader holds it,
//! because each epoch's wraps carry the earlier ones (`history`).

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use hkdf::Hkdf;
use sha2::Sha256;

const SALT: &[u8] = b"nina-blob";

fn hash_bytes(hash: &str) -> Option<[u8; 32]> {
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&hash[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn derive<const N: usize>(ikm: &[u8; 32], info: &str) -> [u8; N] {
    let mut out = [0u8; N];
    Hkdf::<Sha256>::new(Some(SALT), ikm)
        .expand(info.as_bytes(), &mut out)
        .expect("HKDF output of 12 or 32 bytes is in range");
    out
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn derive_salted<const N: usize>(salt: &[u8], ikm: &[u8; 32], info: &str) -> [u8; N] {
    let mut out = [0u8; N];
    Hkdf::<Sha256>::new(Some(salt), ikm)
        .expand(info.as_bytes(), &mut out)
        .expect("HKDF output of 12 or 32 bytes is in range");
    out
}

/// A page's blob scope (v2): the secret its blobs are keyed under,
/// derived from the page's genesis epoch key and bound to its roster id.
// r[impl privacy.blob.scope]
pub fn blob_scope(roster: &str, genesis_key: &[u8; 32]) -> [u8; 32] {
    let mut info = b"nina blob scope v2\0".to_vec();
    info.extend_from_slice(roster.as_bytes());
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(Some(SALT), genesis_key)
        .expand(&info, &mut out)
        .expect("32 bytes is in range");
    out
}

/// Padmé (Nikitin et al., PETS 2019): the padded length of an `n`-byte
/// message; leaks O(log log n) bits of the length, adds at most 12%.
pub fn padme(n: usize) -> usize {
    if n < 2 {
        return n;
    }
    let e = usize::BITS - 1 - n.leading_zeros();
    let s = (u32::BITS - 1 - e.leading_zeros()) + 1;
    let mask = (1usize << (e - s)) - 1;
    (n + mask) & !mask
}

/// `bytes ‖ 0x80 ‖ 0…` up to `padme(len + 1)` (ISO/IEC 7816-4).
// r[impl privacy.blob.pad]
pub fn pad(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(padme(bytes.len() + 1));
    out.extend_from_slice(bytes);
    out.push(0x80);
    out.resize(padme(bytes.len() + 1), 0);
    out
}

/// The message inside `pad`'s output, or None when the padding is bad.
pub fn unpad(p: &[u8]) -> Option<&[u8]> {
    let end = p.iter().rposition(|&b| b != 0)?;
    (p[end] == 0x80).then(|| &p[..end])
}

/// What one blob is sealed under: its keeper id, its AES-256-GCM key
/// and nonce. The AAD is the id. The sealers below use these; the
/// browser takes them through seal-wasm (`blob_keys`, `blob_keys_v2`)
/// and runs the AES-GCM call in WebCrypto, which has hardware AES.
pub struct BlobKeys {
    pub id: String,
    pub key: [u8; 32],
    pub nonce: [u8; 12],
}

/// v1 keys for the blob whose plaintext blake3 is `hash`. None when
/// `hash` is not 64 lowercase hex digits.
pub fn blob_keys(hash: &str) -> Option<BlobKeys> {
    let ikm = hash_bytes(hash)?;
    Some(BlobKeys {
        id: format!("s{}", hex(&derive::<32>(&ikm, "nina blob id v1"))),
        key: derive::<32>(&ikm, "nina blob key v1"),
        nonce: derive::<12>(&ikm, "nina blob nonce v1"),
    })
}

/// v2 keys under a page's `scope`.
pub fn blob_keys_v2(hash: &str, scope: &[u8; 32]) -> Option<BlobKeys> {
    let ikm = hash_bytes(hash)?;
    Some(BlobKeys {
        id: format!("s{}", hex(&derive_salted::<32>(scope, &ikm, "nina blob id v2"))),
        key: derive_salted::<32>(scope, &ikm, "nina blob key v2"),
        nonce: derive_salted::<12>(scope, &ikm, "nina blob nonce v2"),
    })
}

fn encrypt(k: &BlobKeys, msg: &[u8]) -> Vec<u8> {
    Aes256Gcm::new_from_slice(&k.key)
        .expect("32-byte key")
        .encrypt(Nonce::from_slice(&k.nonce), Payload { msg, aad: k.id.as_bytes() })
        .expect("AES-GCM encrypt does not fail on in-memory input")
}

fn decrypt(k: &BlobKeys, ct: &[u8]) -> Option<Vec<u8>> {
    Aes256Gcm::new_from_slice(&k.key)
        .ok()?
        .decrypt(Nonce::from_slice(&k.nonce), Payload { msg: ct, aad: k.id.as_bytes() })
        .ok()
}

fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// The keeper id a page blob is sealed under in `scope` (v2).
pub fn sealed_id_v2(hash: &str, scope: &[u8; 32]) -> Option<String> {
    blob_keys_v2(hash, scope).map(|k| k.id)
}

/// Seal a page blob under its page's `scope` (v2): `(id, ciphertext)`.
pub fn seal_blob_v2(bytes: &[u8], scope: &[u8; 32]) -> (String, Vec<u8>) {
    let k = blob_keys_v2(&blake3_hex(bytes), scope).expect("blake3 hex is 64 hex digits");
    let ct = encrypt(&k, &pad(bytes));
    (k.id, ct)
}

/// Open a v2 page blob: AEAD under the scope's key, then re-hashed.
pub fn open_blob_v2(hash: &str, ct: &[u8], scope: &[u8; 32]) -> Option<Vec<u8>> {
    let padded = decrypt(&blob_keys_v2(hash, scope)?, ct)?;
    let pt = unpad(&padded)?;
    (blake3_hex(pt) == hash).then(|| pt.to_vec())
}

/// The keeper id the blob whose plaintext blake3 is `hash` is sealed
/// under. None when `hash` is not 64 lowercase hex digits.
pub fn sealed_id(hash: &str) -> Option<String> {
    blob_keys(hash).map(|k| k.id)
}

/// Seal `bytes` for the keeper: `(id, ciphertext)`. The hash is computed
/// here, so a caller can't seal under the wrong one.
pub fn seal_blob(bytes: &[u8]) -> (String, Vec<u8>) {
    let k = blob_keys(&blake3_hex(bytes)).expect("blake3 hex is 64 hex digits");
    let ct = encrypt(&k, bytes);
    (k.id, ct)
}

/// Open a sealed blob: AEAD-authenticated, then re-hashed to match
/// `hash`. None when either check fails.
pub fn open_blob(hash: &str, ct: &[u8]) -> Option<Vec<u8>> {
    let pt = decrypt(&blob_keys(hash)?, ct)?;
    (blake3_hex(&pt) == hash).then_some(pt)
}

#[cfg(test)]
mod tests {
    use super::*;

    // From host/web/src/blobseal.ts's derivation in node's WebCrypto, on
    // the plaintext "nina blob vector" and its blake3.
    const HASH: &str = "fa7b84a052ea0a98e13969739a33cd1d673517092c096c8e1805438459e9a719";
    const ID: &str = "s7ccee8eb057e4da5dae0516ec140cc4aa72d8a754ef4c2ed7e6b6b467df5d479";
    const CT: &str = "8d28bdb6847ad89235cde86f047808459e9b84824fa8cc4b1ebdbe931bd05a76";

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn matches_the_web_sealer() {
        assert_eq!(blake3::hash(b"nina blob vector").to_hex().as_str(), HASH);
        assert_eq!(sealed_id(HASH).as_deref(), Some(ID));
        let (id, ct) = seal_blob(b"nina blob vector");
        assert_eq!(id, ID);
        assert_eq!(ct, unhex(CT));
        assert_eq!(open_blob(HASH, &unhex(CT)).as_deref(), Some(&b"nina blob vector"[..]));
    }

    // From blobseal.ts's v2 in node's WebCrypto: roster "a"×64, genesis
    // key bytes 0..32, the same plaintext.
    const SCOPE: &str = "3d77c9708c9215d4650a19906c6132ead7460590e7563723685b73d5f7e130d0";
    const ID2: &str = "s72ea3790acdee68ba6be4e527e8937c2bfe7b71c6d0eb51662d0d4be2c15b8cf";
    const CT2: &str = "440c0968be01d455e82ff6a43256634fede72fda9b4cfa33f966607393197c28904a";

    fn scope() -> [u8; 32] {
        let key: [u8; 32] = std::array::from_fn(|i| i as u8);
        blob_scope(&"a".repeat(64), &key)
    }

    #[test]
    fn v2_matches_the_web_sealer() {
        let sc = scope();
        assert_eq!(hex(&sc), SCOPE);
        assert_eq!(sealed_id_v2(HASH, &sc).as_deref(), Some(ID2));
        let (id, ct) = seal_blob_v2(b"nina blob vector", &sc);
        assert_eq!((id.as_str(), ct.clone()), (ID2, unhex(CT2)));
        assert_eq!(open_blob_v2(HASH, &ct, &sc).as_deref(), Some(&b"nina blob vector"[..]));
    }

    // r[verify privacy.blob.scope]
    #[test]
    fn the_keepers_view_opens_nothing_under_v2() {
        // Everything a keeper could hold for one blob: its id, its
        // ciphertext, and (worst case, from an old client's `touch` or
        // `getblob`) the plaintext hash too.
        let sc = scope();
        let (id, ct) = seal_blob_v2(b"nina blob vector", &sc);
        // Negative control, the pre-fix leak: v1 opens from the hash
        // alone, so a keeper that saw the hash next to the id read it.
        let (id1, ct1) = seal_blob(b"nina blob vector");
        assert_eq!(sealed_id(HASH).as_deref(), Some(id1.as_str()));
        assert!(open_blob(HASH, &ct1).is_some());
        // v2: the hash does not name the id, and opens nothing, without
        // the scope; another page's scope opens nothing either.
        assert_ne!(sealed_id(HASH).as_deref(), Some(id.as_str()));
        assert_eq!(open_blob(HASH, &ct), None);
        let other = blob_scope(&"b".repeat(64), &std::array::from_fn(|i| i as u8));
        assert_eq!(open_blob_v2(HASH, &ct, &other), None);
        assert_ne!(sealed_id_v2(HASH, &other).as_deref(), Some(id.as_str()));
        // Same page, same bytes: the id is stable (dedup inside a page).
        assert_eq!(seal_blob_v2(b"nina blob vector", &sc).0, id);
    }

    // r[verify privacy.blob.pad]
    #[test]
    fn v2_pads_to_a_padme_bucket() {
        // Padmé: at most 12% over, few distinct sizes.
        for (n, want) in [(0, 0), (1, 1), (17, 18), (1000, 1024), (5000, 5120), (1 << 20, 1 << 20), ((1 << 20) + 1, 1_081_344)] {
            assert_eq!(padme(n), want, "{n}");
        }
        for n in [2usize, 100, 4097, 70_000, 6_757_012] {
            assert!(padme(n) >= n && padme(n) as f64 <= n as f64 * 1.12, "{n}");
        }
        let sc = scope();
        // Two sizes in one bucket seal to one length: the keeper sees the
        // bucket, not the size (v1 shows the exact size).
        let (_, a) = seal_blob_v2(&[7u8; 4000], &sc);
        let (_, b) = seal_blob_v2(&[7u8; 4090], &sc);
        assert_eq!(a.len(), b.len());
        assert_ne!(seal_blob(&[7u8; 4000]).1.len(), seal_blob(&[7u8; 4090]).1.len());
        for n in [0usize, 1, 255, 4096] {
            let bytes = vec![0u8; n];
            assert_eq!(unpad(&pad(&bytes)), Some(&bytes[..]));
            let h = blake3::hash(&bytes).to_hex().to_string();
            let (_, ct) = seal_blob_v2(&bytes, &sc);
            assert_eq!(open_blob_v2(&h, &ct, &sc).as_deref(), Some(&bytes[..]));
        }
        assert_eq!(unpad(&[1, 2, 0, 0]), None);
    }

    #[test]
    fn open_refuses_tampering_and_the_wrong_hash() {
        let mut ct = unhex(CT);
        ct[0] ^= 1;
        assert_eq!(open_blob(HASH, &ct), None);
        let other = blake3::hash(b"something else").to_hex().to_string();
        assert_eq!(open_blob(&other, &unhex(CT)), None);
        assert_eq!(sealed_id("not-a-hash"), None);
        assert_eq!(sealed_id(&HASH.to_uppercase()), None);
    }

    /// The vectors both sides read: `host/web/test/fixtures/blobseal-vectors.json`.
    /// The node test (`checks/blobseal.test.lina`) checks the browser's wasm
    /// build and a WebCrypto reference of the formulas against the same
    /// file, so a change here that would strand sealed blobs fails on both
    /// sides. `BLESS=1 cargo test -p literate-seal blob_vectors` rewrites it,
    /// which is right only for a deliberate new format.
    #[test]
    fn blob_vectors_match_the_shared_fixture() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/test/fixtures/blobseal-vectors.json");
        let roster = "c".repeat(64);
        let genesis: [u8; 32] = std::array::from_fn(|i| (i as u8).wrapping_mul(7).wrapping_add(3));
        let sc = blob_scope(&roster, &genesis);
        let cases: Vec<serde_json::Value> = [0usize, 1, 17, 255, 1000, 4097]
            .iter()
            .map(|&n| {
                let pt: Vec<u8> = (0..n).map(|i| (i * 31 + 7) as u8).collect();
                let (id1, ct1) = seal_blob(&pt);
                let (id2, ct2) = seal_blob_v2(&pt, &sc);
                serde_json::json!({
                    "hash": blake3::hash(&pt).to_hex().to_string(),
                    "n": n,
                    "v1": { "ct": hex(&ct1), "id": id1 },
                    "v2": { "ct": hex(&ct2), "id": id2 },
                })
            })
            .collect();
        let padme_cases: Vec<[usize; 2]> = [0usize, 1, 2, 3, 17, 100, 255, 256, 1000, 4097, 70_000, 1 << 20, (1 << 20) + 1, 6_757_012]
            .iter()
            .map(|&n| [n, padme(n)])
            .collect();
        let want = serde_json::json!({
            "about": "Sealed keeper blobs (host/seal/src/blob.rs). Written by the Rust test blob_vectors_match_the_shared_fixture; read by checks/blobseal.test.lina.",
            "cases": cases,
            "genesis": hex(&genesis),
            "padme": padme_cases,
            "plaintext": "byte i of the n-byte plaintext is (31 * i + 7) mod 256",
            "roster": roster,
            "scope": hex(&sc),
        });
        let text = serde_json::to_string_pretty(&want).unwrap() + "\n";
        if std::env::var_os("BLESS").is_some() {
            std::fs::write(path, &text).unwrap();
        }
        let have = std::fs::read_to_string(path).expect("fixture missing: BLESS=1 cargo test -p literate-seal blob_vectors");
        assert!(have == text, "blob sealing drifted from {path}: a new format strands every sealed blob");
    }
}
