//! Ed25519 identity for signed namespace claims.
//!
//! One 32-byte seed, `identity.key`, lives next to a workspace's other
//! sidecars. Its public key hex *is* the publishing name's home: a claim
//! `names[name][hash] = "<pk>.<sig>"` proves the signer wanted `hash`
//! under `name` (see [`claim_bytes`]), so a merged-in claim authored by
//! a key you don't hold is verifiably foreign, not just attributed.
//! Same key format as the web endpoint secrets (`secretHex`), so a user
//! carries one identity across hosts.
//!
//! Whoever holds `identity.key` holds the name's claims — don't copy it
//! into a folder you're handing out. (Sharing a workspace dir shares
//! your identity.)

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::fs;
use std::path::Path;

const KEY_FILE: &str = "identity.key";
/// Domain separator for claim signatures: `name` binds `hash`.
pub const CLAIM_TAG: &[u8] = b"lit/name/1\0";

/// What gets signed: `lit/name/1\0` + name + `\0` + hash.
pub fn claim_bytes(name: &str, hash: &str) -> Vec<u8> {
    let mut v = Vec::with_capacity(CLAIM_TAG.len() + name.len() + hash.len() + 1);
    v.extend_from_slice(CLAIM_TAG);
    v.extend_from_slice(name.as_bytes());
    v.push(0);
    v.extend_from_slice(hash.as_bytes());
    v
}

/// A signing keypair. The public half (`id`) is safe to print.
#[derive(Clone)]
pub struct Identity {
    key: SigningKey,
    id: String,
}

impl Identity {
    pub fn generate() -> Self {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).expect("entropy");
        Self::from_seed(seed)
    }

    pub fn from_seed(seed: [u8; 32]) -> Self {
        let key = SigningKey::from_bytes(&seed);
        let id = hex(key.verifying_key().as_bytes());
        Self { key, id }
    }

    /// Public key hex, the `home`/`owner` string on claims.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The raw 32-byte seed, the keeper hands it to iroh's
    /// `SecretKey::from_bytes` so the endpoint id IS this identity.
    pub fn seed(&self) -> [u8; 32] {
        self.key.to_bytes()
    }

    /// Load `dir/identity.key`, creating it (mode 600) if absent.
    pub fn load_or_create(dir: &Path) -> std::io::Result<Self> {
        let path = dir.join(KEY_FILE);
        match fs::read(&path) {
            Ok(bytes) => {
                let seed: [u8; 32] = bytes
                    .as_slice()
                    .try_into()
                    .map_err(|_| bad("identity.key isn't a 32-byte seed"))?;
                Ok(Self::from_seed(seed))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let id = Self::generate();
                // Born 0600 (audit K-13): the file is created with its
                // final mode (never world-readable for an instant, as
                // write-then-chmod was) and every error propagates.
                // `create_new` loses a race to a concurrent creator
                // cleanly: we load theirs instead of clobbering it.
                let mut opts = fs::OpenOptions::new();
                opts.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    opts.mode(0o600);
                }
                match opts.open(&path) {
                    Ok(mut f) => {
                        use std::io::Write;
                        f.write_all(&id.key.to_bytes())?;
                        f.sync_all()?;
                        Ok(id)
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        Self::load_or_create(dir)
                    }
                    Err(e) => Err(e),
                }
            }
            Err(e) => Err(e),
        }
    }

    /// Sign `msg`, the return is a 128-hex-char signature.
    pub fn sign(&self, msg: &[u8]) -> String {
        hex(self.key.sign(msg).to_bytes().as_slice())
    }

    /// The `pk.sig` value a `names` map entry holds.
    pub fn claim(&self, name: &str, hash: &str) -> String {
        format!("{}.{}", self.id, self.sign(&claim_bytes(name, hash)))
    }
}

/// Generic signature check, `sig` signs `data` under `pk`. The room
/// namespace payloads (`lit/name/2` claims, `lit/dev/1` device ops,
/// `lit/deleg/1` delegations, `lit/pub/1` publishes, room.ts /
/// nameclaims.ts) all verify through this. `false` on any malformed
/// input.
pub fn verify_sig(pk: &str, data: &[u8], sig: &str) -> bool {
    let Some(pk) = unhex32(pk) else {
        return false;
    };
    let Some(sig) = unhex64(sig) else {
        return false;
    };
    let Ok(vk) = VerifyingKey::from_bytes(&pk) else {
        return false;
    };
    let sig = Signature::from_bytes(&sig);
    vk.verify_strict(data, &sig).is_ok()
}

/// Verify a `pk.sig` claim value: does `sig` sign `claim_bytes(name,
/// hash)` under `pk`? `false` on any malformed input.
pub fn verify_claim(name: &str, hash: &str, pk: &str, sig: &str) -> bool {
    let Some(pk) = unhex32(pk) else { return false };
    let Some(sig) = unhex64(sig) else {
        return false;
    };
    let Ok(vk) = VerifyingKey::from_bytes(&pk) else {
        return false;
    };
    let sig = Signature::from_bytes(&sig);
    vk.verify_strict(&claim_bytes(name, hash), &sig).is_ok()
}

/// Split a `"pk.sig"` claim value, verified: `Some(pk)` iff `sig`
/// signs `(name, hash)` under `pk`. Unsigned/legacy values → `None`.
pub fn claim_author(name: &str, hash: &str, value: &str) -> Option<String> {
    let (pk, sig) = value.split_once('.')?;
    verify_claim(name, hash, pk, sig).then(|| pk.to_string())
}

fn bad(msg: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str, out: &mut [u8]) -> bool {
    if s.len() != out.len() * 2 {
        return false;
    }
    for (i, b) in out.iter_mut().enumerate() {
        *b = match u8::from_str_radix(&s[i * 2..i * 2 + 2], 16) {
            Ok(b) => b,
            Err(_) => return false,
        };
    }
    true
}

fn unhex32(s: &str) -> Option<[u8; 32]> {
    let mut b = [0u8; 32];
    unhex(s, &mut b).then_some(b)
}

fn unhex64(s: &str) -> Option<[u8; 64]> {
    let mut b = [0u8; 64];
    unhex(s, &mut b).then_some(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_file_is_born_0600_and_reloads() {
        let dir = std::env::temp_dir().join(format!("lit-ident-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let a = Identity::load_or_create(&dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.join(KEY_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert_eq!(Identity::load_or_create(&dir).unwrap().id(), a.id());
        let _ = fs::remove_dir_all(&dir);
        // An unwritable dir is an error, not a silently missing key.
        assert!(Identity::load_or_create(&dir.join("missing/sub")).is_err());
    }
}
