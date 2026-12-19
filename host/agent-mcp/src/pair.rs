//! Keycard pairing: keys minted on another device work on this bridge.
//!
//! The Keycard Minting Bench keeps the person's keycard roots and the
//! revoked ids in the person's sealed carry document, so a phone and a
//! desktop browser hold the same roots. This bridge reads its roots from
//! disk. Pairing copies the synced roots and revocations from a browser
//! tab on this machine to the keycard store.
//!
//! A tab proves it may write here with the pairing code. The bridge makes
//! the code once and keeps it in `pair.code` in the store, beside
//! `root.key`. The person reads the code on this machine and types it in
//! the bench. The tab sends `{payload, proof}`, where `proof` is
//! HMAC-SHA-256 of `payload` keyed by the code. The code itself never
//! crosses the wire.
//!
//! A root lets its holder mint any key, so the code is as secret as
//! `root.key`. Any page on a loopback origin passes the origin gate, so
//! the code is the only gate. After three wrong proofs the bridge makes
//! a new code, and a guess must start again. A sync only adds roots and
//! revocations, so a replayed request changes nothing.
// r[impl keycard.sync.pair]

use literate_seal::keycard;
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

/// The pairing code, in the keycard store.
pub const CODE_FILE: &str = "pair.code";
/// The roots that pairing copied: one hex root per line.
pub const ROOTS_FILE: &str = "synced-roots.txt";
/// The keys that pairing copied: `keys.tsv` form, payload, tab, `1` when revoked.
pub const KEYS_FILE: &str = "synced-keys.tsv";
const FAILS_FILE: &str = "pair.fails";
const MAX_FAILS: u32 = 3;
/// No 0/O, 1/I/L: the person types the code from a terminal.
const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
const CODE_LEN: usize = 10;

/// One pairing at a time, so parallel guesses cannot pass the fail count.
static LOCK: Mutex<()> = Mutex::new(());

fn new_code() -> String {
    let mut bytes = [0u8; CODE_LEN];
    SystemRandom::new().fill(&mut bytes).expect("the system has randomness");
    let chars: String = bytes.iter().map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char).collect();
    format!("{}-{}", &chars[..CODE_LEN / 2], &chars[CODE_LEN / 2..])
}

/// The code as the HMAC key: capitals, no dashes or spaces.
pub fn normalize(code: &str) -> String {
    code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect()
}

fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, path)
}

fn read_code(store: &Path) -> Option<String> {
    let c = std::fs::read_to_string(store.join(CODE_FILE)).ok()?;
    let c = c.trim().to_string();
    (!c.is_empty()).then_some(c)
}

/// The pairing code, made on first use.
pub fn code(store: &Path) -> std::io::Result<String> {
    if let Some(c) = read_code(store) {
        return Ok(c);
    }
    std::fs::create_dir_all(store)?;
    let c = new_code();
    write_private(&store.join(CODE_FILE), &format!("{c}\n"))?;
    Ok(c)
}

/// The proof a tab sends: HMAC-SHA-256 of `payload`, keyed by the
/// normalized code, as lower-case hex. The bench computes the same.
pub fn proof(code: &str, payload: &str) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, normalize(code).as_bytes());
    hmac::sign(&key, payload.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

fn is_root(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The synced roots, in file order.
pub fn roots(store: &Path) -> Vec<String> {
    std::fs::read_to_string(store.join(ROOTS_FILE))
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| is_root(l))
        .map(str::to_string)
        .collect()
}

fn fails(store: &Path) -> u32 {
    std::fs::read_to_string(store.join(FAILS_FILE)).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

/// Keys as `id -> (payload, revoked)`, from a `keys.tsv`-form file.
fn read_keys(path: &Path) -> BTreeMap<String, (String, bool)> {
    let mut out = BTreeMap::new();
    for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
        let mut cells = line.split('\t');
        let (Some(payload), Some(flag)) = (cells.next(), cells.next()) else { continue };
        if let Ok(g) = keycard::parse_payload(payload) {
            out.insert(g.id, (payload.to_string(), flag.trim() == "1"));
        }
    }
    out
}

/// Take one sync from a tab. `Err` holds the HTTP status and the reason.
pub fn accept(store: &Path, body: &Value) -> Result<Value, (u16, String)> {
    let _held = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let payload = body.get("payload").and_then(Value::as_str).ok_or((400, "no payload".to_string()))?;
    let sent = body.get("proof").and_then(Value::as_str).and_then(unhex).ok_or((400, "no proof".to_string()))?;
    let Some(code) = read_code(store) else {
        return Err((409, "this bridge has no pairing code yet: restart it".into()));
    };
    let key = hmac::Key::new(hmac::HMAC_SHA256, normalize(&code).as_bytes());
    if hmac::verify(&key, payload.as_bytes(), &sent).is_err() {
        let n = fails(store) + 1;
        if n >= MAX_FAILS {
            let fresh = new_code();
            let _ = write_private(&store.join(CODE_FILE), &format!("{fresh}\n"));
            let _ = std::fs::remove_file(store.join(FAILS_FILE));
            eprintln!(
                "[agent-mcp] {MAX_FAILS} wrong pairing proofs: the pairing code changed. Read the new one in {}",
                store.join(CODE_FILE).display()
            );
            return Err((401, "the pairing code does not match. The bridge made a new code".into()));
        }
        let _ = std::fs::write(store.join(FAILS_FILE), format!("{n}\n"));
        return Err((401, "the pairing code does not match".into()));
    }
    let _ = std::fs::remove_file(store.join(FAILS_FILE));
    let v: Value = serde_json::from_str(payload).map_err(|e| (400, format!("bad payload: {e}")))?;
    if v.get("v").and_then(Value::as_u64) != Some(1) {
        return Err((400, "payload is not v1".into()));
    }
    let mut roots_now = roots(store);
    for r in v.get("roots").and_then(Value::as_array).into_iter().flatten() {
        let Some(r) = r.as_str().map(str::trim) else { continue };
        if is_root(r) && !roots_now.iter().any(|x| x == r) {
            roots_now.push(r.to_string());
        }
    }
    let mut keys = read_keys(&store.join(KEYS_FILE));
    for k in v.get("keys").and_then(Value::as_array).into_iter().flatten() {
        let Some(p) = k.get("payload").and_then(Value::as_str) else { continue };
        let Ok(g) = keycard::parse_payload(p) else { continue };
        let revoked = k.get("revoked").and_then(Value::as_bool).unwrap_or(false);
        // Revoked is for ever: a sync never brings a key back.
        let e = keys.entry(g.id).or_insert_with(|| (p.to_string(), false));
        e.1 = e.1 || revoked;
    }
    let roots_text: String = roots_now.iter().map(|r| format!("{r}\n")).collect();
    let keys_text: String = keys.values().map(|(p, r)| format!("{p}\t{}\n", if *r { 1 } else { 0 })).collect();
    write_private(&store.join(ROOTS_FILE), &roots_text).map_err(|e| (500, format!("write {ROOTS_FILE}: {e}")))?;
    write_private(&store.join(KEYS_FILE), &keys_text).map_err(|e| (500, format!("write {KEYS_FILE}: {e}")))?;
    Ok(json!({"ok": true, "roots": roots_now.len(), "keys": keys.len()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::testkit::{grant, store, NOW};
    use crate::Auth;

    const PHONE_ROOT: &str = "aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11";

    fn sync(dir: &Path, code: &str, payload: &Value) -> Result<Value, (u16, String)> {
        let p = payload.to_string();
        accept(dir, &json!({"payload": p, "proof": proof(code, &p)}))
    }

    // r[verify keycard.sync.pair]
    #[test]
    fn a_paired_tab_adds_a_phone_root_and_its_key_verifies() {
        let s = store("pair-ok");
        let c = code(&s).unwrap();
        assert_eq!(code(&s).unwrap(), c, "the code stays until a wrong proof run changes it");
        let g = grant("phonekey1", "all", "read", 0);
        let tok = keycard::mint(PHONE_ROOT, &g).unwrap();
        let a = Auth::Keyed { store: s.clone() };
        assert!(a.verify_at(Some(&tok), NOW + 1).is_err(), "before pairing the phone key is unknown");
        // Dashes and case do not matter when the person types the code.
        let typed = c.to_lowercase().replace('-', " ");
        let r = sync(&s, &typed, &json!({"v": 1, "roots": [PHONE_ROOT], "keys": [{"payload": keycard::payload(&g), "revoked": false}]})).unwrap();
        assert_eq!(r["roots"], json!(1));
        assert!(a.verify_at(Some(&tok), NOW + 1).is_ok(), "after pairing the phone key verifies");
        // A revocation from the phone holds here, and a later sync cannot undo it.
        sync(&s, &c, &json!({"v": 1, "roots": [], "keys": [{"payload": keycard::payload(&g), "revoked": true}]})).unwrap();
        assert!(a.verify_at(Some(&tok), NOW + 1).is_err(), "the revoked key is refused");
        sync(&s, &c, &json!({"v": 1, "roots": [], "keys": [{"payload": keycard::payload(&g), "revoked": false}]})).unwrap();
        assert!(a.verify_at(Some(&tok), NOW + 1).is_err(), "revoked stays revoked");
    }

    // r[verify keycard.sync.pair]
    #[test]
    fn wrong_proofs_change_the_code_and_add_nothing() {
        let s = store("pair-bad");
        let c = code(&s).unwrap();
        let body = json!({"v": 1, "roots": [PHONE_ROOT], "keys": []});
        for _ in 0..2 {
            assert_eq!(sync(&s, "WRONG-CODE0", &body).unwrap_err().0, 401);
            assert_eq!(code(&s).unwrap(), c);
        }
        assert_eq!(sync(&s, "WRONG-CODE0", &body).unwrap_err().0, 401);
        assert_ne!(code(&s).unwrap(), c, "the third wrong proof makes a new code");
        assert!(roots(&s).is_empty(), "no wrong proof adds a root");
        assert_eq!(sync(&s, &c, &body).unwrap_err().0, 401, "the old code no longer pairs");
    }
}
