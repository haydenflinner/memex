//! Push wake for calls: device push registrations and the ring push.
//!
//! A device registers where it can be woken with a signed channel object
//! `push.<device>` (the same record shape and signature check as any channel
//! object). The keeper keeps the registration in its own table and never
//! serves it on a channel: a push endpoint and its keys let anyone who holds
//! them send to the device. A higher `seq` replaces the registration, the
//! `gone` record removes it, and a device that leaves its person's roster is
//! skipped and dropped at send time.
//!
//! When a ring lands on `dial:ring:<N>` and no device of the number's owner
//! tunes that channel, the keeper pushes a short "ring" message to each
//! registered device of the owner. The message names the number and when it
//! rang. It carries no caller, no page and no key: the woken device links to
//! the keeper and reads the sealed ring itself.
//!
//! Two kinds of endpoint:
//! - `webpush`: RFC 8030 Web Push, encrypted per RFC 8291 and signed with
//!   VAPID (RFC 8292). Browsers and every UnifiedPush distributor take it:
//!   ntfy, a self-hosted server, and the embedded FCM distributor, which
//!   gets a plain `fcm.googleapis.com` Web Push endpoint from Google Play
//!   services. No Firebase project or service account is needed.
//! - `apns`: an Apple PushKit (VoIP) token. The keeper signs an APNs
//!   provider token with a `.p8` key read from a file.

use crate::push::{self, Subscription, SubscriptionKeys};
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The object-id prefix of a device's push registration: `push.<device>`.
pub const REG_PREFIX: &str = "push.";
/// Registrations one person may hold (one per device).
pub const MAX_REGS_PER_PERSON: i64 = 16;
/// A ring push lives this long at the push service: a ring older than this
/// is a missed call, not a call to answer.
pub const RING_TTL_SECS: u32 = 30;
/// Ring pushes one owner may get in a minute, so a caller cannot use the
/// keeper to flood a phone.
pub const RINGS_PER_MIN: usize = 6;
/// The channel prefix a ring lands on: `dial:ring:<N>`.
pub const RING_CHAN_PREFIX: &str = "dial:ring:";
/// A link of the owner that sent a frame this recently hears the ring
/// live, and the keeper does not push.
pub const LIVE_MS: i64 = 60_000;
/// One ring record pushes once in this window, even when the caller
/// writes it again.
pub const RING_DEDUPE_MS: i64 = 60_000;

/// The `value` of a `push.<device>` record.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Reg {
    /// `webpush` or `apns`.
    pub kind: String,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub p256dh: String,
    #[serde(default)]
    pub auth: String,
    /// The APNs device token.
    #[serde(default)]
    pub token: String,
    /// The APNs topic (the app's bundle id plus `.voip`).
    #[serde(default)]
    pub topic: String,
}

/// One stored registration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub person: String,
    pub device: String,
    pub seq: u64,
    pub reg: Reg,
}

pub fn is_reg_id(id: &str) -> bool {
    id.starts_with(REG_PREFIX)
}

fn hex_id(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Check a registration's shape. The record's own signature and the
/// device's roster membership are checked by the caller.
// r[impl push.reg.record]
pub fn check_reg(id: &str, device: &str, value: &str) -> Result<Reg, &'static str> {
    if id != format!("{REG_PREFIX}{device}") {
        return Err("push.<device> names another device");
    }
    let reg: Reg = serde_json::from_str(value).map_err(|_| "bad push registration")?;
    match reg.kind.as_str() {
        "webpush" => {
            let sub = subscription(&reg);
            push::validate_subscription(&sub).map_err(|_| "bad web push subscription")?;
        }
        "apns" => {
            if !(reg.token.len() >= 32 && reg.token.len() <= 200 && reg.token.bytes().all(|b| b.is_ascii_hexdigit())) {
                return Err("bad apns token");
            }
            if reg.topic.is_empty() || reg.topic.len() > 200 || !reg.topic.ends_with(".voip") {
                return Err("bad apns topic");
            }
        }
        _ => return Err("unknown push kind"),
    }
    Ok(reg)
}

fn subscription(reg: &Reg) -> Subscription {
    Subscription {
        endpoint: reg.endpoint.clone(),
        keys: SubscriptionKeys {
            p256dh: reg.p256dh.clone(),
            auth: reg.auth.clone(),
        },
    }
}

/// Store a registration when its `seq` is newer. `Ok(false)`: a stale or
/// repeated record, nothing changed.
pub fn upsert(db: &Connection, person: &str, device: &str, seq: u64, reg: &Reg, now: i64) -> Result<bool, String> {
    if !hex_id(person) || !hex_id(device) {
        return Err("bad ids".into());
    }
    let held: Option<i64> = db
        .query_row(
            "SELECT seq FROM push_devices WHERE person = ?1 AND device = ?2",
            params![person, device],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if held.is_some_and(|h| h as u64 >= seq) {
        return Ok(false);
    }
    if held.is_none() {
        let n: i64 = db
            .query_row("SELECT COUNT(*) FROM push_devices WHERE person = ?1", params![person], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if n >= MAX_REGS_PER_PERSON {
            return Err("too many push devices".into());
        }
    }
    db.execute(
        "INSERT INTO push_devices (person, device, kind, endpoint, p256dh, auth, token, topic, seq, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(person, device) DO UPDATE SET
           kind = excluded.kind, endpoint = excluded.endpoint, p256dh = excluded.p256dh,
           auth = excluded.auth, token = excluded.token, topic = excluded.topic,
           seq = excluded.seq, at = excluded.at",
        params![person, device, reg.kind, reg.endpoint, reg.p256dh, reg.auth, reg.token, reg.topic, seq as i64, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(true)
}

/// The registration held for a device, if any.
pub fn held(db: &Connection, person: &str, device: &str) -> Result<Option<Device>, String> {
    devices_of(db, person).map(|ds| ds.into_iter().find(|d| d.device == device))
}

/// The device's `gone` record: remove a registration older than `seq`.
// r[impl push.reg.revoke]
pub fn revoke(db: &Connection, person: &str, device: &str, seq: u64) -> Result<bool, String> {
    db.execute(
        "DELETE FROM push_devices WHERE person = ?1 AND device = ?2 AND seq < ?3",
        params![person, device, seq as i64],
    )
    .map(|n| n > 0)
    .map_err(|e| e.to_string())
}

/// Remove a registration whose endpoint the push service calls gone.
pub fn remove(db: &Connection, person: &str, device: &str) -> Result<bool, String> {
    db.execute(
        "DELETE FROM push_devices WHERE person = ?1 AND device = ?2",
        params![person, device],
    )
    .map(|n| n > 0)
    .map_err(|e| e.to_string())
}

pub fn devices_of(db: &Connection, person: &str) -> Result<Vec<Device>, String> {
    let mut q = db
        .prepare(
            "SELECT device, kind, endpoint, p256dh, auth, token, topic, seq FROM push_devices
             WHERE person = ?1 ORDER BY at",
        )
        .map_err(|e| e.to_string())?;
    let rows = q
        .query_map(params![person], |r| {
            Ok(Device {
                person: person.to_string(),
                device: r.get(0)?,
                seq: r.get::<_, i64>(7)? as u64,
                reg: Reg {
                    kind: r.get(1)?,
                    endpoint: r.get(2)?,
                    p256dh: r.get(3)?,
                    auth: r.get(4)?,
                    token: r.get(5)?,
                    topic: r.get(6)?,
                },
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

/// The ring push the keeper owes the owner's devices.
#[derive(Clone, Debug, PartialEq)]
pub struct RingPush {
    pub owner: String,
    pub ext: String,
    pub devices: Vec<Device>,
    pub payload: Vec<u8>,
}

/// The ring message. Only what starts the call: the number, where to
/// answer, and when it rang.
// r[impl push.ring.payload]
pub fn ring_payload(ext: &str, at_ms: i64) -> Vec<u8> {
    let title = if ext == "0" { "Operator 0".to_string() } else { format!("Call to #{ext}") };
    serde_json::to_vec(&serde_json::json!({
        "t": "ring",
        "ext": ext,
        "at": at_ms,
        "title": title,
        "body": "Incoming call",
        "url": format!("/#/dial/{ext}"),
        "tag": format!("ring-{ext}"),
    }))
    .unwrap_or_default()
}

/// Where the keeper finds its APNs key settings: `KEEPER_APNS`, else
/// `~/.config/memex/apns.json` (`{"team": .., "key_id": .., "p8": path, "sandbox": bool}`).
pub fn apns_config_path() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("KEEPER_APNS") {
        return Some(PathBuf::from(p));
    }
    std::env::var("HOME").ok().map(|h| PathBuf::from(h).join(".config/memex/apns.json"))
}

/// The RFC 8030 topic of a ring to `ext`: a newer ring replaces an older
/// one that the push service still holds.
fn ring_topic(ext: &str) -> String {
    format!("ring-{ext}")
}

/// The Web Push request of a ring, as `send_ring` sends it: RFC 8291
/// ciphertext, a VAPID signature, a 30 s TTL, `Urgency: high` and the topic.
pub fn webpush_ring_request(vapid: &push::Vapid, reg: &Reg, payload: &[u8], subject: &str, ext: &str) -> Result<push::PushRequest, String> {
    push::build_request_with(vapid, &subscription(reg), payload, subject, RING_TTL_SECS, Some(&ring_topic(ext)))
}

/// One delivery's result, for the log line (no endpoint, no token).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub device: String,
    pub kind: String,
    pub ok: bool,
    pub gone: bool,
    pub why: String,
}

/// Send one ring to every device. A device the push service calls gone
/// (404/410) loses its registration.
// r[impl push.ring.send]
pub async fn send_ring(dir: &Path, job: &RingPush, subject: &str) -> Vec<Sent> {
    let vapid = match push::vapid_load_or_create(dir) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("keeper: ring push: vapid: {e}");
            return vec![];
        }
    };
    let client = match reqwest::Client::builder().timeout(std::time::Duration::from_secs(15)).build() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("keeper: ring push: client: {e}");
            return vec![];
        }
    };
    let topic = ring_topic(&job.ext);
    let mut out = Vec::new();
    for d in &job.devices {
        let r = match d.reg.kind.as_str() {
            "webpush" => {
                let r = push::send_one_with(&client, &vapid, &subscription(&d.reg), &job.payload, subject, RING_TTL_SECS, Some(&topic)).await;
                Sent { device: d.device.clone(), kind: d.reg.kind.clone(), ok: r.ok, gone: r.gone, why: r.error }
            }
            "apns" => send_apns(&client, &d.reg, &job.ext).await.into_sent(d),
            _ => Sent { device: d.device.clone(), kind: d.reg.kind.clone(), ok: false, gone: false, why: "unknown kind".into() },
        };
        out.push(r);
    }
    if out.iter().any(|s| s.gone) {
        if let Ok(db) = Connection::open(dir.join("keeper.db")) {
            let _ = db.busy_timeout(std::time::Duration::from_secs(5));
            for s in out.iter().filter(|s| s.gone) {
                let _ = remove(&db, &job.owner, &s.device);
            }
        }
    }
    out
}

struct Answer {
    ok: bool,
    gone: bool,
    why: String,
}

impl Answer {
    fn fail(why: impl Into<String>) -> Answer {
        Answer { ok: false, gone: false, why: why.into() }
    }
    fn into_sent(self, d: &Device) -> Sent {
        Sent { device: d.device.clone(), kind: d.reg.kind.clone(), ok: self.ok, gone: self.gone, why: self.why }
    }
}

/// The PKCS#8 DER inside a PEM `PRIVATE KEY` block.
fn pem_der(pem: &str) -> Result<Vec<u8>, String> {
    let body: String = pem
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .collect::<Vec<_>>()
        .join("");
    STANDARD.decode(body.trim()).map_err(|_| "the key is not PEM".to_string())
}

#[derive(Deserialize)]
struct ApnsConfig {
    team: String,
    key_id: String,
    p8: PathBuf,
    #[serde(default)]
    sandbox: bool,
}

/// The APNs provider token: an ES256 JWT over the team and key id.
fn apns_jwt(cfg: &ApnsConfig, p8: &str, now: u64) -> Result<String, String> {
    use p256::ecdsa::signature::Signer;
    use p256::pkcs8::DecodePrivateKey;
    let key = p256::ecdsa::SigningKey::from_pkcs8_der(&pem_der(p8)?)
        .map_err(|_| "the APNs key is not a P-256 PKCS#8 key".to_string())?;
    let header = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&serde_json::json!({"alg": "ES256", "kid": cfg.key_id})).unwrap_or_default());
    let claims = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&serde_json::json!({"iss": cfg.team, "iat": now})).unwrap_or_default());
    let unsigned = format!("{header}.{claims}");
    let sig: p256::ecdsa::Signature = key.sign(unsigned.as_bytes());
    Ok(format!("{unsigned}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes())))
}

/// The PushKit payload. iOS requires a VoIP push to report a CallKit call,
/// so it carries what CallKit shows and nothing more.
pub fn apns_payload(ext: &str) -> serde_json::Value {
    serde_json::json!({ "aps": {}, "t": "ring", "ext": ext, "url": format!("/#/dial/{ext}") })
}

async fn send_apns(client: &reqwest::Client, reg: &Reg, ext: &str) -> Answer {
    let Some(path) = apns_config_path() else { return Answer::fail("no APNs settings") };
    let Ok(text) = std::fs::read_to_string(&path) else { return Answer::fail("no APNs settings file") };
    let Ok(cfg) = serde_json::from_str::<ApnsConfig>(&text) else {
        return Answer::fail("the APNs settings file is not valid");
    };
    let Ok(p8) = std::fs::read_to_string(&cfg.p8) else { return Answer::fail("no APNs key file") };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let jwt = match apns_jwt(&cfg, &p8, now) {
        Ok(j) => j,
        Err(e) => return Answer::fail(e),
    };
    let host = if cfg.sandbox { "api.sandbox.push.apple.com" } else { "api.push.apple.com" };
    let url = format!("https://{host}/3/device/{}", reg.token);
    match client
        .post(url)
        .header("authorization", format!("bearer {jwt}"))
        .header("apns-push-type", "voip")
        .header("apns-topic", &reg.topic)
        .header("apns-priority", "10")
        .header("apns-expiration", "0")
        .json(&apns_payload(ext))
        .send()
        .await
    {
        Ok(r) => {
            let status = r.status().as_u16();
            Answer { ok: status == 200, gone: status == 410, why: if status == 200 { String::new() } else { format!("APNs answered {status}") } }
        }
        Err(e) => Answer::fail(format!("APNs send failed: {}", e.without_url())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::elliptic_curve::sec1::ToSec1Point;
    use p256::elliptic_curve::Generate;

    fn keys() -> (String, String) {
        let secret = p256::ecdh::EphemeralSecret::generate();
        let p = URL_SAFE_NO_PAD.encode(secret.public_key().to_sec1_point(false).as_bytes());
        (p, URL_SAFE_NO_PAD.encode(b"0123456789abcdef"))
    }

    fn webpush(endpoint: &str) -> String {
        let (p256dh, auth) = keys();
        serde_json::json!({"kind": "webpush", "endpoint": endpoint, "p256dh": p256dh, "auth": auth}).to_string()
    }

    // r[verify push.reg.record]
    #[test]
    fn a_registration_names_its_own_device_and_a_real_endpoint() {
        let dev = "ab".repeat(32);
        assert!(check_reg(&format!("push.{dev}"), &dev, &webpush("https://ntfy.example/up123")).is_ok());
        assert_eq!(check_reg(&format!("push.{}", "cd".repeat(32)), &dev, &webpush("https://x.example/a")), Err("push.<device> names another device"));
        assert_eq!(check_reg(&format!("push.{dev}"), &dev, &webpush("http://evil.example/a")), Err("bad web push subscription"));
        assert_eq!(check_reg(&format!("push.{dev}"), &dev, r#"{"kind":"sms"}"#), Err("unknown push kind"));
        let apns = serde_json::json!({"kind": "apns", "token": "a1".repeat(32), "topic": "tech.vannevar.memex.voip"}).to_string();
        assert!(check_reg(&format!("push.{dev}"), &dev, &apns).is_ok());
        let apns_bad = serde_json::json!({"kind": "apns", "token": "a1".repeat(32), "topic": "tech.vannevar.memex"}).to_string();
        assert_eq!(check_reg(&format!("push.{dev}"), &dev, &apns_bad), Err("bad apns topic"));
    }

    // r[verify push.reg.revoke]
    #[test]
    fn newer_seq_replaces_and_gone_removes() {
        let db = Connection::open_in_memory().unwrap();
        push::create(&db).unwrap();
        let (person, dev) = ("aa".repeat(32), "bb".repeat(32));
        let reg: Reg = serde_json::from_str(&webpush("https://ntfy.example/one")).unwrap();
        assert!(upsert(&db, &person, &dev, 2, &reg, 1).unwrap());
        assert!(!upsert(&db, &person, &dev, 2, &reg, 2).unwrap(), "a replay changes nothing");
        assert!(!upsert(&db, &person, &dev, 1, &reg, 3).unwrap(), "an older record changes nothing");
        let newer: Reg = serde_json::from_str(&webpush("https://ntfy.example/two")).unwrap();
        assert!(upsert(&db, &person, &dev, 3, &newer, 4).unwrap());
        let all = devices_of(&db, &person).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].reg.endpoint, "https://ntfy.example/two");
        assert!(remove(&db, &person, &dev).unwrap());
        assert!(devices_of(&db, &person).unwrap().is_empty());
    }

    // r[verify push.ring.payload]
    #[test]
    fn the_ring_carries_the_number_and_nothing_secret() {
        let v: serde_json::Value = serde_json::from_slice(&ring_payload("0", 1_700_000_000_000)).unwrap();
        assert_eq!(v["t"], "ring");
        assert_eq!(v["ext"], "0");
        assert_eq!(v["url"], "/#/dial/0");
        let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), 7, "{keys:?}");
        assert!(ring_payload("42", 1).len() < 200);
    }

    // r[verify push.ring.send]
    #[test]
    fn a_web_push_ring_is_urgent_short_lived_and_sealed() {
        let dir = std::env::temp_dir().join(format!("ringpush-test-{}-{}", std::process::id(), line!()));
        std::fs::create_dir_all(&dir).unwrap();
        let vapid = push::vapid_load_or_create(&dir).unwrap();
        let reg: Reg = serde_json::from_str(&webpush("https://ntfy.example/up1")).unwrap();
        let payload = ring_payload("0", 1_700_000_000_000);
        let req = webpush_ring_request(&vapid, &reg, &payload, "mailto:keeper@example.org", "0").unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let header = |k: &str| req.headers.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone()).unwrap_or_default();
        assert_eq!(header("TTL"), "30");
        assert_eq!(header("Urgency"), "high");
        assert_eq!(header("Topic"), "ring-0");
        assert_eq!(header("Content-Encoding"), "aes128gcm");
        let auth = header("Authorization");
        assert!(auth.starts_with("vapid t=") && auth.ends_with(&format!("k={}", vapid.public)), "{auth}");
        // aes128gcm: a 86-byte header (salt, record size, key id) and a 16-byte tag.
        assert!(req.body.len() >= payload.len() + 86 + 16, "{}", req.body.len());
        assert!(!req.body.windows(6).any(|w| w == b"\"ring\""), "the ring is sealed");
    }

    /// The APNs key reader refuses a file that is not PEM.
    #[test]
    fn pem_parsing_refuses_garbage() {
        assert!(pem_der("-----BEGIN PRIVATE KEY-----\n!!!\n-----END PRIVATE KEY-----").is_err());
    }
}
