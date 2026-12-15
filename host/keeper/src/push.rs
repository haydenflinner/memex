//! Web Push subscriptions, VAPID keys and delivery.
//!
//! The keeper is blind to page contents, but a push subscription is only a
//! browser delivery address plus the encryption keys for one small payload.
//! Rows are keyed by endpoint: the browser may move one endpoint between
//! pages, and the newest subscribe wins.

use aes_gcm::aead::Aead;
use aes_gcm::{Aes128Gcm, KeyInit};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use hkdf::Hkdf;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::elliptic_curve::Generate;
use p256::{ecdh::EphemeralSecret, PublicKey};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::path::Path;

const KEY_FILE: &str = "vapid.key";
/// Subscription rows in all. Web push endpoints are unauthenticated by
/// design, so the table needs a hard backstop against scripted filler.
const MAX_SUBS: i64 = 100_000;
/// Rows one page may hold.
const MAX_SUBS_PER_PAGE: i64 = 10_000;
/// RFC 8291's authentication secret is exactly 16 bytes.
const AUTH_BYTES: usize = 16;
/// One aes128gcm record covers every notification this skeleton sends.
const RECORD_SIZE: u32 = 4096;
/// Payloads larger than this are refused before encryption. Browser push
/// services generally cap near 4 KiB.
pub const MAX_PUSH_PAYLOAD: usize = 3800;

fn ioerr(msg: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg.into())
}

fn b64e(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn b64d(s: &str) -> Result<Vec<u8>, String> {
    URL_SAFE_NO_PAD
        .decode(s)
        .map_err(|_| "bad base64url".to_string())
}

/// Encryption keys from the browser's PushSubscription JSON.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubscriptionKeys {
    pub p256dh: String,
    pub auth: String,
}

/// One browser push subscription, exactly the shape `pushSubscription.toJSON()`
/// emits (`expirationTime` is ignored when present).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Subscription {
    pub endpoint: String,
    pub keys: SubscriptionKeys,
}

/// A `/__push/subscribe` request.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Subscribe {
    pub page: String,
    pub subscription: Subscription,
    #[serde(default)]
    pub capability: String,
}

/// The keeper's persisted VAPID keypair. `private` is base64url of the raw
/// P-256 scalar, the format most web-push tooling uses; `public` is
/// base64url of the uncompressed SEC1 point `pushManager.subscribe` wants.
pub struct Vapid {
    pub private: String,
    pub public: String,
}

fn keypair(seed: &[u8]) -> Result<(String, String), String> {
    let key = SigningKey::from_slice(seed).map_err(|_| "bad P-256 scalar".to_string())?;
    let public = key.verifying_key().to_sec1_point(false).as_bytes().to_vec();
    Ok((b64e(&key.to_bytes()), b64e(&public)))
}

/// Load `dir/vapid.key`, creating it atomically with mode 600 when absent.
/// The file holds one base64url P-256 scalar. Like `identity.key`, whoever
/// holds it can speak as this application server, so it never enters git.
pub fn vapid_load_or_create(dir: &Path) -> std::io::Result<Vapid> {
    let path = dir.join(KEY_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let private = text.trim().to_string();
            let seed = b64d(&private).map_err(|e| ioerr(format!("vapid.key: {e}")))?;
            let (private, public) = keypair(&seed).map_err(|e| ioerr(format!("vapid.key: {e}")))?;
            Ok(Vapid { private, public })
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let key = SigningKey::generate();
            let seed = key.to_bytes();
            let private = b64e(&seed);
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            match opts.open(&path) {
                Ok(mut f) => {
                    use std::io::Write;
                    f.write_all(private.as_bytes())?;
                    f.write_all(b"\n")?;
                    f.sync_all()?;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    return vapid_load_or_create(dir);
                }
                Err(e) => return Err(e),
            }
            let (_, public) = keypair(&seed).map_err(|e| ioerr(e))?;
            Ok(Vapid { private, public })
        }
        Err(e) => Err(e),
    }
}

pub fn create(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS push_subs (
             endpoint TEXT PRIMARY KEY,
             page     TEXT NOT NULL,
             p256dh   TEXT NOT NULL,
             auth     TEXT NOT NULL,
             agent    TEXT NOT NULL DEFAULT '',
             created  INTEGER NOT NULL,
             updated  INTEGER NOT NULL,
             cap_exp  INTEGER NOT NULL DEFAULT 0
         ) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS push_subs_page ON push_subs (page);
         CREATE TABLE IF NOT EXISTS push_devices (
             person   TEXT NOT NULL,
             device   TEXT NOT NULL,
             kind     TEXT NOT NULL,
             endpoint TEXT NOT NULL DEFAULT '',
             p256dh   TEXT NOT NULL DEFAULT '',
             auth     TEXT NOT NULL DEFAULT '',
             token    TEXT NOT NULL DEFAULT '',
             topic    TEXT NOT NULL DEFAULT '',
             seq      INTEGER NOT NULL,
             at       INTEGER NOT NULL,
             PRIMARY KEY (person, device)
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS cap_uses (
             use_key TEXT PRIMARY KEY,
             spent  INTEGER NOT NULL
         ) WITHOUT ROWID;",
    )?;
    // Older push_subs tables predate expiry-aware subscriptions. Add the
    // column in place; 0 means "no capability expiry recorded".
    let cols = db
        .prepare("PRAGMA table_info(push_subs)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !cols.iter().any(|c| c == "cap_exp") {
        db.execute(
            "ALTER TABLE push_subs ADD COLUMN cap_exp INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    Ok(())
}

/// A development keeper (`--devnet`) also takes plain http push endpoints
/// on private and tailnet addresses: a self-hosted push server on the LAN.
static DEVNET_HTTP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn allow_private_http(on: bool) {
    DEVNET_HTTP.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn private_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let o = v4.octets();
            // RFC 1918, and the 100.64/10 shared range a tailnet uses.
            v4.is_private() || (o[0] == 100 && (o[1] & 0xc0) == 64)
        }
        std::net::IpAddr::V6(v6) => (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

fn endpoint_ok(endpoint: &str) -> bool {
    if endpoint.len() > 2048 {
        return false;
    }
    let Ok(u) = reqwest::Url::parse(endpoint) else {
        return false;
    };
    if u.scheme() == "https" {
        return true;
    }
    // The scripted round-trip uses a loopback mock push service. Real
    // browser endpoints are https; plain http off-loopback is never a
    // subscription we should POST bearer keys to.
    let devnet = DEVNET_HTTP.load(std::sync::atomic::Ordering::Relaxed);
    u.scheme() == "http"
        && u.host_str().is_some_and(|h| {
            h.trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback() || (devnet && private_ip(ip)))
                || h == "localhost"
        })
}

/// Validate one browser subscription. The decoded keys, not just their
/// string shape, must fit P-256 and RFC 8291.
pub fn validate_subscription(sub: &Subscription) -> Result<(), String> {
    if !endpoint_ok(&sub.endpoint) {
        return Err("endpoint must be https (or a loopback mock)".into());
    }
    let p256dh = b64d(&sub.keys.p256dh)?;
    if p256dh.len() != 65 || PublicKey::from_sec1_bytes(&p256dh).is_err() {
        return Err("p256dh is not an uncompressed P-256 point".into());
    }
    let auth = b64d(&sub.keys.auth)?;
    if auth.len() != AUTH_BYTES {
        return Err("auth is not 16 bytes".into());
    }
    Ok(())
}

fn validate_page(page: &str) -> Result<(), String> {
    if page.trim() != page || page.is_empty() || page.len() > 300 || page.bytes().any(|b| b < 0x20)
    {
        Err("page must be 1-300 chars without control bytes".into())
    } else {
        Ok(())
    }
}

/// Insert or refresh one subscription. The endpoint is the capability the
/// push service knows, so it is also the row key.
pub fn upsert(
    db: &Connection,
    page: &str,
    sub: &Subscription,
    agent: &str,
    now: i64,
    cap_exp: i64,
) -> Result<(), String> {
    validate_page(page)?;
    validate_subscription(sub)?;
    let exists: bool = db
        .query_row(
            "SELECT 1 FROM push_subs WHERE endpoint = ?1",
            params![sub.endpoint],
            |_| Ok(()),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .is_some();
    if !exists {
        let total: i64 = db
            .query_row("SELECT COUNT(*) FROM push_subs", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        let mine: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM push_subs WHERE page = ?1",
                params![page],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if total >= MAX_SUBS {
            return Err(format!("push subscription table is full ({MAX_SUBS})"));
        }
        if mine >= MAX_SUBS_PER_PAGE {
            return Err(format!(
                "page holds too many push subscriptions ({MAX_SUBS_PER_PAGE})"
            ));
        }
    }
    db.execute(
        "INSERT INTO push_subs (endpoint, page, p256dh, auth, agent, created, updated, cap_exp)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7)
         ON CONFLICT(endpoint) DO UPDATE SET
           page = excluded.page, p256dh = excluded.p256dh, auth = excluded.auth,
           agent = excluded.agent, updated = excluded.updated, cap_exp = excluded.cap_exp",
        params![
            sub.endpoint,
            page,
            sub.keys.p256dh,
            sub.keys.auth,
            &agent[..agent.len().min(300)],
            now,
            cap_exp
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Counted uses of one capability use-key. The key is the hash of the
/// first chain block that bounded uses, so every descendant shares the
/// same punch card.
pub fn use_spent(db: &Connection, use_key: &str) -> Result<u32, String> {
    db.query_row(
        "SELECT spent FROM cap_uses WHERE use_key = ?1",
        params![use_key],
        |r| r.get::<_, i64>(0),
    )
    .optional()
    .map(|v| v.unwrap_or(0).max(0) as u32)
    .map_err(|e| e.to_string())
}

/// Spend one use, failing closed when the limit is already reached.
pub fn spend_use(db: &Connection, use_key: &str, limit: u32) -> Result<(), String> {
    let spent = use_spent(db, use_key)?;
    if spent >= limit {
        return Err("capability use count exhausted".into());
    }
    db.execute(
        "INSERT INTO cap_uses (use_key, spent) VALUES (?1, 1)
         ON CONFLICT(use_key) DO UPDATE SET spent = spent + 1",
        params![use_key],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Delete subscriptions whose capability expiry has passed. Equality is
/// still valid, matching roster link expiry.
pub fn sweep_expired(db: &Connection, now: i64) -> Result<usize, String> {
    db.execute(
        "DELETE FROM push_subs WHERE cap_exp != 0 AND cap_exp < ?1",
        params![now],
    )
    .map_err(|e| e.to_string())
}

pub fn remove(db: &Connection, endpoint: &str) -> Result<bool, String> {
    db.execute(
        "DELETE FROM push_subs WHERE endpoint = ?1",
        params![endpoint],
    )
    .map(|n| n > 0)
    .map_err(|e| e.to_string())
}

pub fn for_page(db: &Connection, page: &str) -> Result<Vec<Subscription>, String> {
    let mut q = db
        .prepare("SELECT endpoint, p256dh, auth FROM push_subs WHERE page = ?1 ORDER BY updated")
        .map_err(|e| e.to_string())?;
    let rows = q
        .query_map(params![page], |r| {
            Ok(Subscription {
                endpoint: r.get(0)?,
                keys: SubscriptionKeys {
                    p256dh: r.get(1)?,
                    auth: r.get(2)?,
                },
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

fn expand(hk: &Hkdf<Sha256>, info: &[u8], out: &mut [u8], what: &str) -> Result<(), String> {
    hk.expand(info, out)
        .map_err(|_| format!("HKDF expand failed for {what}"))
}

/// RFC 8291 + RFC 8188 aes128gcm encryption for one push payload.
/// The result is the content body: salt ‖ rs ‖ key length ‖ server public
/// key ‖ one encrypted final record.
pub fn encrypt_payload(
    p256dh_b64: &str,
    auth_b64: &str,
    payload: &[u8],
) -> Result<Vec<u8>, String> {
    if payload.len() > MAX_PUSH_PAYLOAD {
        return Err(format!("payload over {MAX_PUSH_PAYLOAD} bytes"));
    }
    let ua_public_bytes = b64d(p256dh_b64)?;
    let auth = b64d(auth_b64)?;
    if auth.len() != AUTH_BYTES {
        return Err("auth is not 16 bytes".into());
    }
    let ua_public =
        PublicKey::from_sec1_bytes(&ua_public_bytes).map_err(|_| "bad p256dh".to_string())?;

    let server_secret = EphemeralSecret::generate();
    let server_public = server_secret
        .public_key()
        .to_sec1_point(false)
        .as_bytes()
        .to_vec();
    let shared = server_secret.diffie_hellman(&ua_public);

    // RFC 8291 §3.3/3.4: HMAC-Extract with the auth secret as salt, then
    // bind the two public keys into the info string.
    let hk = Hkdf::<Sha256>::new(Some(&auth), shared.raw_secret_bytes());
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(&ua_public_bytes);
    key_info.extend_from_slice(&server_public);
    let mut ikm = [0u8; 32];
    expand(&hk, &key_info, &mut ikm, "webpush ikm")?;

    // RFC 8188 §2.2/2.3: extract under a fresh salt, expand the aes128gcm
    // CEK and base nonce. One final record uses sequence number zero, so
    // the base nonce is the record nonce.
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|e| format!("entropy: {e}"))?;
    let hk = Hkdf::<Sha256>::new(Some(&salt), &ikm);
    let mut cek = [0u8; 16];
    expand(&hk, b"Content-Encoding: aes128gcm\0", &mut cek, "cek")?;
    let mut nonce = [0u8; 12];
    expand(&hk, b"Content-Encoding: nonce\0", &mut nonce, "nonce")?;

    let cipher = Aes128Gcm::new_from_slice(&cek).map_err(|e| format!("bad cek: {e}"))?;
    let mut plain = Vec::with_capacity(payload.len() + 1);
    plain.extend_from_slice(payload);
    // 0x02 is the delimiter of the final record. Padding before it is empty.
    plain.push(2);
    let ciphertext = cipher
        .encrypt(aes_gcm::Nonce::from_slice(&nonce), plain.as_slice())
        .map_err(|_| "aes128gcm encrypt failed".to_string())?;

    let mut out = Vec::with_capacity(16 + 4 + 1 + server_public.len() + ciphertext.len());
    out.extend_from_slice(&salt);
    out.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    out.push(server_public.len() as u8);
    out.extend_from_slice(&server_public);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Sign the VAPID JWT for one endpoint. ES256 carries the raw 64-byte
/// R‖S signature (not DER) as the third JWT part.
pub fn vapid_jwt(
    vapid: &Vapid,
    endpoint: &str,
    subject: &str,
    now_secs: u64,
) -> Result<String, String> {
    let seed = b64d(&vapid.private)?;
    let key = SigningKey::from_slice(&seed).map_err(|_| "bad vapid key".to_string())?;
    let url = reqwest::Url::parse(endpoint).map_err(|e| format!("bad endpoint: {e}"))?;
    let aud = url.origin().ascii_serialization();
    let header = b64e(br#"{"typ":"JWT","alg":"ES256"}"#);
    let claims = serde_json::json!({
        "aud": aud,
        "exp": now_secs + 12 * 3600,
        "sub": subject,
    });
    let payload = b64e(
        serde_json::to_string(&claims)
            .map_err(|e| e.to_string())?
            .as_bytes(),
    );
    let unsigned = format!("{header}.{payload}");
    let sig: Signature = key.sign(unsigned.as_bytes());
    Ok(format!("{unsigned}.{}", b64e(&sig.to_bytes())))
}

pub struct PushRequest {
    pub endpoint: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

/// Build the exact POST the push service receives. Kept separate from the
/// HTTP client so the e2e mock can assert VAPID and ciphertext shape.
pub fn build_request(
    vapid: &Vapid,
    sub: &Subscription,
    payload: &[u8],
    subject: &str,
) -> Result<PushRequest, String> {
    build_request_with(vapid, sub, payload, subject, 300, None)
}

/// [`build_request`] with a TTL in seconds and an RFC 8030 `Topic`: a newer
/// message with the same topic replaces one the push service still holds.
pub fn build_request_with(
    vapid: &Vapid,
    sub: &Subscription,
    payload: &[u8],
    subject: &str,
    ttl: u32,
    topic: Option<&str>,
) -> Result<PushRequest, String> {
    validate_subscription(sub)?;
    let body = encrypt_payload(&sub.keys.p256dh, &sub.keys.auth, payload)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let jwt = vapid_jwt(vapid, &sub.endpoint, subject, now)?;
    let mut headers = vec![
            ("TTL", ttl.to_string()),
            ("Urgency", "high".to_string()),
            ("Content-Encoding", "aes128gcm".to_string()),
            ("Content-Type", "application/octet-stream".to_string()),
            (
                "Authorization",
                format!("vapid t={jwt}, k={}", vapid.public),
            ),
        ];
    if let Some(t) = topic {
        headers.push(("Topic", t.to_string()));
    }
    Ok(PushRequest {
        endpoint: sub.endpoint.clone(),
        headers,
        body,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PushResult {
    pub endpoint: String,
    pub ok: bool,
    pub status: u16,
    pub gone: bool,
    pub error: String,
}

pub async fn send_one(
    client: &reqwest::Client,
    vapid: &Vapid,
    sub: &Subscription,
    payload: &[u8],
    subject: &str,
) -> PushResult {
    send_one_with(client, vapid, sub, payload, subject, 300, None).await
}

/// [`send_one`] with a TTL and a topic, see [`build_request_with`].
pub async fn send_one_with(
    client: &reqwest::Client,
    vapid: &Vapid,
    sub: &Subscription,
    payload: &[u8],
    subject: &str,
    ttl: u32,
    topic: Option<&str>,
) -> PushResult {
    let fail = |status: u16, gone: bool, error: String| PushResult {
        endpoint: sub.endpoint.clone(),
        ok: false,
        status,
        gone,
        error,
    };
    let req = match build_request_with(vapid, sub, payload, subject, ttl, topic) {
        Ok(r) => r,
        Err(e) => return fail(0, false, e),
    };
    let mut post = client.post(&req.endpoint).body(req.body);
    for (k, v) in req.headers {
        post = post.header(k, v);
    }
    match post.send().await {
        Ok(res) => {
            let status = res.status().as_u16();
            let text = res.text().await.unwrap_or_default();
            if status == 200 || status == 201 || status == 202 {
                PushResult {
                    endpoint: sub.endpoint.clone(),
                    ok: true,
                    status,
                    gone: false,
                    error: String::new(),
                }
            } else {
                fail(
                    status,
                    status == 404 || status == 410,
                    format!(
                        "push service answered {status}: {}",
                        text.chars().take(300).collect::<String>()
                    ),
                )
            }
        }
        Err(e) => fail(0, false, format!("push POST failed: {}", e.without_url())),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SendReport {
    pub page: String,
    pub total: usize,
    pub sent: usize,
    pub gone: usize,
    pub failed: usize,
    pub results: Vec<PushResult>,
}

/// Deliver one payload to every subscription of `page` in `dir`. A 404/410
/// endpoint is dead by the push service's own answer and is removed.
pub async fn send_page(
    dir: &Path,
    page: &str,
    payload: &[u8],
    subject: &str,
) -> Result<SendReport, String> {
    validate_page(page)?;
    let vapid = vapid_load_or_create(dir).map_err(|e| format!("vapid: {e}"))?;
    let db = Connection::open(dir.join("keeper.db")).map_err(|e| e.to_string())?;
    db.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_millis()
        .min(i64::MAX as u128) as i64;
    sweep_expired(&db, now_ms)?;
    let subs = for_page(&db, page)?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let mut results = Vec::new();
    for sub in subs {
        let r = send_one(&client, &vapid, &sub, payload, subject).await;
        if r.gone {
            let _ = remove(&db, &r.endpoint);
        }
        results.push(r);
    }
    Ok(SendReport {
        page: page.to_string(),
        total: results.len(),
        sent: results.iter().filter(|r| r.ok).count(),
        gone: results.iter().filter(|r| r.gone).count(),
        failed: results.iter().filter(|r| !r.ok).count(),
        results,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed_key() -> (EphemeralSecret, PublicKey) {
        let secret = EphemeralSecret::generate();
        let public = secret.public_key();
        (secret, public)
    }

    #[test]
    fn vapid_file_round_trips_mode_and_public_key() {
        let dir = std::env::temp_dir().join(format!("keeper-push-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = vapid_load_or_create(&dir).unwrap();
        let b = vapid_load_or_create(&dir).unwrap();
        assert_eq!(a.private, b.private);
        assert_eq!(a.public, b.public);
        assert_eq!(URL_SAFE_NO_PAD.decode(&a.public).unwrap().len(), 65);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(dir.join("vapid.key"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn encrypted_payload_has_aes128gcm_header() {
        let (_secret, public) = fixed_key();
        let p256dh = b64e(public.to_sec1_point(false).as_bytes());
        let auth = b64e(b"0123456789abcdef");
        let payload = br#"{"title":"hi"}"#;
        let body = encrypt_payload(&p256dh, &auth, payload).unwrap();
        assert_eq!(body.len(), 16 + 4 + 1 + 65 + payload.len() + 1 + 16);
        assert_eq!(&body[16..20], &RECORD_SIZE.to_be_bytes());
        assert_eq!(body[20], 65);
    }

    #[test]
    fn subscription_validation_accepts_real_shape() {
        let (_secret, public) = fixed_key();
        let sub = Subscription {
            endpoint: "https://push.example/send/abc".into(),
            keys: SubscriptionKeys {
                p256dh: b64e(public.to_sec1_point(false).as_bytes()),
                auth: b64e(b"0123456789abcdef"),
            },
        };
        validate_subscription(&sub).unwrap();
        assert!(validate_page("alice/garden").is_ok());
    }

    #[test]
    fn jwt_has_three_es256_parts() {
        let dir = std::env::temp_dir().join(format!("keeper-push-jwt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let vapid = vapid_load_or_create(&dir).unwrap();
        let jwt = vapid_jwt(
            &vapid,
            "https://push.example/send/abc",
            "https://nina.family/",
            1_700_000_000,
        )
        .unwrap();
        assert_eq!(jwt.split('.').count(), 3);
        assert_eq!(jwt.split('.').nth(2).unwrap().len(), 86);
        let _ = std::fs::remove_dir_all(dir);
    }
}
