//! Security audit 2026-12-04 (host/web/lessons/devlog-secaudit-2026-12-04.memex).
//!
//! Two kinds of test live here.
//!
//! - `exploit_*` tests run an attack that WORKS today. Each one passes
//!   while the hole is open. When a fix lands, the test fails: turn it
//!   into a regression guard that asserts the refusal, and move its row
//!   in the audit page from "open" to "fixed".
//! - `guard_*` tests were `exploit_*` tests until their fix landed in
//!   the same lane (C1, C2, C3, H1, mitigating H2). They assert the
//!   refusal.
//! - `defended_*` tests run an attack that failed from the start. They
//!   are the audit's negative results, kept as guards.
//!
//! Every attacker here is free to make: a bare device key (no person),
//! or a person minted through the ordinary genesis.

use super::*;
use crate::push::{validate_subscription, Subscription, SubscriptionKeys};

/// A device key with a live link and no person: what a stranger gets
/// for free by generating an ed25519 key and dialing.
fn bare(w: &mut World, name: &str) -> String {
    let id = IdentityKey::generate().device_id();
    w.on_hi(&id, who(name));
    id
}

fn roster_frame(id: &str, op: Op) -> Frame {
    Frame::Roster {
        id: id.to_string(),
        ops: vec![op],
        more: None,
        missing: None,
        wipe: None,
        capability: None,
        push: false,
    }
}

/// A `Rotate` for page `pg` whose `history` holds `pad` filler bytes.
/// The keeper checks that `history` is present on a rotated epoch, but
/// never its size or contents: only members open it.
fn padded_rotate(w: &World, me: &Me, pg: &Roster, pad: usize) -> Op {
    let k = PageKey::mint(0).key;
    let to = [Recipient::member(&Principal::Person(me.id()), &w.rosters).unwrap()];
    let mut key = make_epoch(&pg.id, pg.key().epoch + 1, &k, None, &to, &History::default(), false).unwrap();
    if pad > 0 {
        key.history = Some("A".repeat(pad));
    }
    pg.next(now(), Body::Rotate { key }).sign(me.signer(), &me.dev)
}

fn post(w: &mut World, from: &str, to: &str, n: usize) -> Vec<Out> {
    w.on_frame(
        from,
        Frame::Post {
            post: Post {
                to: to.to_string(),
                body: "A".repeat(n),
                from: None,
                at: None,
                person: None,
                id: None,
            },
            tag: None,
        },
    )
}

fn blob_put(w: &mut World, dev: &str, bytes: &[u8]) -> Vec<Out> {
    let hash = blake3::hash(bytes).to_hex().to_string();
    w.on_frame(
        dev,
        Frame::Blob {
            hash,
            bytes: b64(bytes),
            part: None,
            parts: None,
            tag: None,
            capability: None,
            push: false,
        },
    )
}

fn sealed_rows(w: &World, page: &str) -> i64 {
    w.db
        .query_row("SELECT COUNT(*) FROM sealed_log WHERE key = ?1", [page], |r| r.get(0))
        .unwrap()
}

// ── C2: roster bytes and the roster op rate (fixed) ──────────────────

/// C2, fixed. Before: a free person appended ~1 MB `Rotate` ops (the
/// host never sizes `history`) with no byte limit, every op held in RAM
/// and replayed at boot, and the 240 ops/min window reset on reconnect:
/// about 240 MB a minute per link against `MemoryMax=3072M`. Now the
/// creator's rosters hold at most `OWNER_ROSTER_BYTES`.
#[test]
fn guard_a_persons_roster_bytes_are_capped() {
    let (_t, mut w) = host();
    let me = person(&mut w, "mallory");
    let (mut pg, _k) = page(&mut w, &me);
    const PAD: usize = 1_000_000;
    let mut landed = 0;
    let refused = loop {
        let op = padded_rotate(&w, &me, &pg, PAD);
        match send(&mut w, &me.dev_id(), &mut pg, op) {
            Ok(()) => landed += 1,
            Err(why) => break why,
        }
        assert!(landed <= 20, "no byte limit");
    };
    assert_eq!(refused, "roster full");
    assert!(landed >= 14, "{landed}");
    let held: u64 = w.roster_bytes[&me.id()];
    assert!(held <= OWNER_ROSTER_BYTES, "{held}");
    // Someone else still writes.
    let alice = person(&mut w, "alice");
    let (mut pa, _) = page(&mut w, &alice);
    let op = padded_rotate(&w, &alice, &pa, 0);
    send(&mut w, &alice.dev_id(), &mut pa, op).unwrap();
}

/// C2, fixed. The roster op window is the signer's, kept on the host:
/// a reconnect no longer starts a fresh one.
#[test]
fn guard_the_roster_op_rate_survives_a_reconnect() {
    let (_t, mut w) = host();
    let me = person(&mut w, "mallory");
    let (mut pg, _k) = page(&mut w, &me);
    let mut admitted = 2; // the person's and the page's genesis share the window
    let refused = loop {
        let op = padded_rotate(&w, &me, &pg, 0);
        match send(&mut w, &me.dev_id(), &mut pg, op) {
            Ok(()) => admitted += 1,
            Err(why) => break why,
        }
        assert!(admitted <= ROSTER_OPS_PER_MIN as usize + 1, "no rate window");
    };
    assert_eq!(refused, "rate");
    assert_eq!(admitted, ROSTER_OPS_PER_MIN as usize);
    w.on_leave(&me.dev_id());
    w.on_hi(&me.dev_id(), who("mallory"));
    let op = padded_rotate(&w, &me, &pg, 0);
    assert_eq!(send(&mut w, &me.dev_id(), &mut pg, op).unwrap_err(), "rate");
}

/// H2, mitigated by C2's limit: a person's pages are charged to them,
/// so one person creates tens of thousands of rosters at most, not the
/// host's whole table. Left: persons minted from many sources (M4).
#[test]
fn guard_page_creation_is_charged_to_the_creator() {
    let (_t, mut w) = host();
    let me = person(&mut w, "mallory");
    let before = w.roster_bytes[&me.id()];
    for _ in 0..50 {
        page(&mut w, &me);
    }
    let per_page = (w.roster_bytes[&me.id()] - before) / 50;
    assert!(per_page > 200, "{per_page}");
    assert!(OWNER_ROSTER_BYTES / per_page < 100_000, "one person's pages stay far under MAX_ROSTERS");
}

// ── C3: notes (fixed) ─────────────────────────────────────────────────

/// C3, fixed. Before: notes needed no person and the caps counted the
/// sending device, so 8 bare keys filled an inbox and 32 the host's
/// 64 MiB note pool. Now a bare device may only report to the host.
#[test]
fn guard_a_bare_device_cannot_post_but_can_report() {
    let (_t, mut w) = host();
    w.boot(); // the host's own person, as in production
    let victim = person(&mut w, "victim");
    let dev = bare(&mut w, "spam");
    let out = post(&mut w, &dev, &victim.id(), 100);
    assert_eq!(denied(&out, &dev).as_deref(), Some("no person"));
    let host_person = w.person.clone();
    let out = post(&mut w, &dev, &host_person, 100);
    assert!(denied(&out, &dev).is_none(), "{out:?}");
}

/// C3, fixed. Persons are cheap to mint from one address, so the caps
/// also count the link source: one source fills at most 64 of an inbox's
/// 256 notes, and the victim's friend from elsewhere still gets through.
#[test]
fn guard_one_source_cannot_jam_an_inbox() {
    let (_t, mut w) = host();
    let victim = person_from(&mut w, "victim", "ip:198.51.100.1");
    let friend = person_from(&mut w, "friend", "ip:198.51.100.2");
    let mut landed = 0;
    let mut refusal = None;
    for i in 0..8 {
        let bot = person_from(&mut w, &format!("bot{i}"), "ip:203.0.113.9");
        for _ in 0..MAX_POSTS_PER_PAIR {
            let out = post(&mut w, &bot.dev_id(), &victim.id(), MAX_POST_BYTES);
            match denied(&out, &bot.dev_id()) {
                None => landed += 1,
                Some(why) => refusal = Some(why),
            }
        }
    }
    assert_eq!(landed, MAX_POSTS_PER_SOURCE_BOX);
    assert!(refusal.unwrap().contains("from your network"));
    let out = post(&mut w, &friend.dev_id(), &victim.id(), 200);
    assert!(denied(&out, &friend.dev_id()).is_none(), "{out:?}");
}

/// C3, fixed. One source holds at most `MAX_SOURCE_POST_BYTES` of the
/// host's note pool, an eighth of it.
#[test]
fn guard_one_source_holds_an_eighth_of_the_note_pool() {
    let (_t, mut w) = host();
    let victims: Vec<Me> = (0..4).map(|i| person_from(&mut w, &format!("v{i}"), &format!("ip:198.51.100.{i}"))).collect();
    let mut landed = 0usize;
    let mut refusal = None;
    'outer: for i in 0..8 {
        let bot = person_from(&mut w, &format!("bot{i}"), "ip:203.0.113.9");
        for v in &victims {
            for _ in 0..8 {
                let out = post(&mut w, &bot.dev_id(), &v.id(), MAX_POST_BYTES);
                match denied(&out, &bot.dev_id()) {
                    None => landed += 1,
                    Some(why) => {
                        refusal = Some(why);
                        break 'outer;
                    }
                }
            }
        }
    }
    assert_eq!(landed * MAX_POST_BYTES, MAX_SOURCE_POST_BYTES);
    assert!(refusal.unwrap().contains("from your network"));
    assert!(MAX_SOURCE_POST_BYTES * 8 <= MAX_POSTS_BYTES);
}

// ── H1 and C1: blobs (fixed) ──────────────────────────────────────────

/// H1, fixed. Before: a blob's account was the bare device id when it
/// had no person, and 25 free keys filled the unpaid pool for good.
#[test]
fn guard_a_bare_device_cannot_put_a_blob() {
    let (_t, mut w) = host();
    let dev = bare(&mut w, "filler");
    let out = blob_put(&mut w, &dev, &[7u8; 64]);
    assert_eq!(denied(&out, &dev).as_deref(), Some("no person"));
}

/// H1, fixed. The persons that arrived from one source share an eighth
/// of the unpaid pool. Scaled: pool 8 MiB, so a source holds 1 MiB.
#[test]
fn guard_one_source_holds_an_eighth_of_the_blob_pool() {
    let (_t, mut w) = host();
    w.set_blob_limits(4 << 20, 8 << 20, 0);
    let victim = person_from(&mut w, "victim", "ip:198.51.100.1");
    let a = person_from(&mut w, "filler-a", "ip:203.0.113.9");
    let b = person_from(&mut w, "filler-b", "ip:203.0.113.9");
    let out = blob_put(&mut w, &a.dev_id(), &vec![1u8; 1 << 20]);
    assert!(denied(&out, &a.dev_id()).is_none(), "{out:?}");
    let out = blob_put(&mut w, &b.dev_id(), &vec![2u8; 1 << 20]);
    let (_, hint, used, cap) = full_deny(&out, &b.dev_id()).expect("refused");
    assert_eq!((hint.as_str(), used, cap), ("pool", 1 << 20, 1 << 20));
    let out = blob_put(&mut w, &victim.dev_id(), b"a photo");
    assert!(denied(&out, &victim.dev_id()).is_none(), "{out:?}");
}

fn blob_part(w: &mut World, dev: &str, hash: &str, bytes: &str, part: u32, parts: u32) -> Vec<Out> {
    w.on_frame(
        dev,
        Frame::Blob {
            hash: hash.to_string(),
            bytes: bytes.to_string(),
            part: Some(part),
            parts: Some(parts),
            tag: None,
            capability: None,
            push: false,
        },
    )
}

/// C1, fixed. Before: an account already at its cap still streamed two
/// assemblies of up to 1.06 GiB each into RAM, refused only at the end.
/// Now the first part that does not fit the account is refused and
/// nothing stays buffered.
#[test]
fn guard_a_full_account_cannot_buffer_parts() {
    let (_t, mut w) = host();
    w.set_blob_limits(1 << 20, u64::MAX, 0);
    let hog = person(&mut w, "hog");
    let out = blob_put(&mut w, &hog.dev_id(), &vec![1u8; 1 << 20]);
    assert!(denied(&out, &hog.dev_id()).is_none());
    let part = "A".repeat(1 << 20);
    let out = blob_part(&mut w, &hog.dev_id(), &sid(1), &part, 0, 4);
    let (_, hint, _, _) = full_deny(&out, &hog.dev_id()).expect("refused at part 0");
    assert_eq!(hint, "quota");
    assert!(w.peers[&hog.dev_id()].blob_parts.is_empty());
}

/// C1, fixed. Every link's assemblies together stay under
/// `MAX_BLOB_ASM_TOTAL`: past it, a new part is dropped unbuffered.
#[test]
fn guard_part_assemblies_share_one_host_budget() {
    let (_t, mut w) = host();
    w.set_blob_limits(u64::MAX, u64::MAX, 0);
    let quarter = "A".repeat(MAX_BLOB_ASM_TOTAL / 4);
    let mut devs = Vec::new();
    for i in 0..3u8 {
        let p = person(&mut w, &format!("p{i}"));
        devs.push(p.dev_id());
    }
    let mut n = 0u8;
    for d in devs.iter().take(2) {
        for _ in 0..2 {
            n += 1;
            assert!(blob_part(&mut w, d, &sid(n), &quarter, 0, 4).is_empty());
        }
    }
    let total: usize = w.peers.values().flat_map(|p| p.blob_parts.values()).map(|a| a.size).sum();
    assert_eq!(total, MAX_BLOB_ASM_TOTAL);
    assert!(blob_part(&mut w, &devs[2], &sid(9), "AAAA", 0, 4).is_empty());
    assert!(w.peers[&devs[2]].blob_parts.is_empty(), "a part past the host budget was buffered");
}

// ── F5: anyone reads any roster ───────────────────────────────────────

/// F5 (medium, privacy). `watch` has no gate: a bare device reads any
/// person or page roster by id. A person's roster names every device
/// ("Hayden's iPhone") with the time it joined; a page roster lists its
/// members and every role change. Person ids are public through
/// `lookup` on a handle. Already listed in docs/hostile-client.md; kept
/// here so a fix flips a test.
#[test]
fn exploit_a_stranger_reads_a_persons_device_names() {
    let (_t, mut w) = host();
    let victim = person(&mut w, "Hayden's iPhone");
    let s = bare(&mut w, "stranger");
    let out = w.on_frame(
        &s,
        Frame::Watch {
            ids: vec![victim.id()],
            from: BTreeMap::new(),
        },
    );
    let names: Vec<String> = frames(&out, &s)
        .into_iter()
        .filter_map(|f| match f {
            Frame::Roster { ops, .. } => Some(ops.clone()),
            _ => None,
        })
        .flatten()
        .filter_map(|op| match op.body {
            Body::Person { name, .. } | Body::AddDevice { name, .. } => Some(name),
            _ => None,
        })
        .collect();
    assert_eq!(names, vec!["Hayden's iPhone".to_string()]);
}

// ── F6: push subscriptions take loopback and private targets ──────────

/// F6 (high, latent). A subscription's endpoint may be any https URL or
/// any loopback http URL, and the keeper POSTs to it on delivery (with
/// reqwest's default redirect policy). Any person can subscribe on a page
/// they made. Today only the operator's `keeper push-test` delivers, so
/// the hole opens the day automatic notifications ship: a POST to
/// `http://127.0.0.1:2019/stop` stops Caddy (audit H1's admin API).
#[test]
fn exploit_push_endpoints_may_point_at_loopback_and_link_local() {
    use base64::Engine as _;
    use p256::elliptic_curve::sec1::ToSec1Point;
    use p256::elliptic_curve::Generate;
    let public = p256::ecdh::EphemeralSecret::generate().public_key();
    let b64u = |b: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b);
    for endpoint in [
        "http://127.0.0.1:2019/stop",
        "http://localhost:8471/__admin/seize",
        "https://127.0.0.1:3341/",
        "https://169.254.169.254/latest/meta-data",
        "https://10.0.0.1/",
    ] {
        let sub = Subscription {
            endpoint: endpoint.into(),
            keys: SubscriptionKeys {
                p256dh: b64u(public.to_sec1_point(false).as_bytes()),
                auth: b64u(b"0123456789abcdef"),
            },
        };
        assert!(validate_subscription(&sub).is_ok(), "{endpoint} refused");
    }
}

// ── defended: the attacks that fail ───────────────────────────────────

/// A member writes an envelope, is removed, then sends it (or a stranger
/// who captured it replays it). The keeper refuses both: host mode
/// requires the current epoch and a writer now (`roster::authorize`).
#[test]
fn defended_a_removed_member_cannot_backdate_or_replay_a_write() {
    let (_t, mut w) = host();
    let admin = person(&mut w, "admin");
    let m = person(&mut w, "member");
    let (mut pg, k) = page(&mut w, &admin);
    add(&mut w, &admin, &mut pg, &k, &m, Role::Write);
    let captured = envelope_for(&m, &pg, &k, b"written while a member");
    let before = pg.clone();
    remove(&mut w, &admin, &mut pg, &m);
    let backdated = envelope_for(&m, &before, &k, b"signed after removal, citing the old state");
    let stranger = bare(&mut w, "stranger");
    for (by, bytes) in [
        (m.dev_id(), captured.clone()),
        (stranger.clone(), captured),
        (m.dev_id(), backdated),
    ] {
        let out = w.on_frame(
            &by,
            Frame::Put {
                key: pg.id.clone(),
                bytes,
                capability: None,
                push: false,
            },
        );
        assert!(denied(&out, &by).is_some(), "{out:?}");
    }
    assert_eq!(sealed_rows(&w, &pg.id), 0);
}

/// A stranger replays a member's landed write: the log does not grow.
#[test]
fn defended_a_replayed_write_lands_once() {
    let (_t, mut w) = host();
    let admin = person(&mut w, "admin");
    let (pg, k) = page(&mut w, &admin);
    let bytes = envelope_for(&admin, &pg, &k, b"hello");
    let put = |bytes: String| Frame::Put {
        key: pg.id.clone(),
        bytes,
        capability: None,
        push: false,
    };
    w.on_frame(&admin.dev_id(), put(bytes.clone()));
    assert_eq!(sealed_rows(&w, &pg.id), 1);
    let stranger = bare(&mut w, "stranger");
    for _ in 0..5 {
        w.on_frame(&stranger, put(bytes.clone()));
    }
    assert_eq!(sealed_rows(&w, &pg.id), 1);
}

/// A stranger signs a well-chained op that makes them admin of someone
/// else's page. Refused: only an admin's device signs a page roster op.
#[test]
fn defended_a_stranger_cannot_promote_themselves() {
    let (_t, mut w) = host();
    let admin = person(&mut w, "admin");
    let x = person(&mut w, "mallory");
    let (pg, k) = page(&mut w, &admin);
    let to = Recipient::member(&Principal::Person(x.id()), &w.rosters).unwrap();
    let op = pg
        .next(
            now(),
            Body::Set {
                member: Principal::Person(x.id()),
                role: Some(Role::Admin),
                wrap: Some(wrap_for(&pg.id, pg.key().epoch, &to, &k).unwrap()),
                rotate: None,
            },
        )
        .sign(x.signer(), &x.dev);
    let out = w.on_frame(&x.dev_id(), roster_frame(&pg.id, op));
    assert!(denied(&out, &x.dev_id()).is_some(), "{out:?}");
    assert_eq!(w.rosters[&pg.id].seq(), 0);
}

/// Malformed frames fail as errors, never as a crash: missing fields,
/// deep nesting past serde_json's recursion limit, bad UTF-8. An
/// unknown tag decodes to `Unknown`, which the engine ignores. A frame
/// from a link that never said `hi` is refused.
#[test]
fn defended_malformed_frames_fail_cleanly() {
    assert!(Frame::decode(br#"{"t":"put"}"#).is_err());
    let deep = format!(r#"{{"t":"hi","v":1,"who":{}}}"#, "[".repeat(200_000));
    assert!(Frame::decode(deep.as_bytes()).is_err());
    assert!(Frame::decode(&[0xff, 0xfe, b'{']).is_err());
    assert!(matches!(Frame::decode(br#"{"t":"zzz"}"#), Ok(Frame::Unknown)));
    let (_t, mut w) = host();
    let ghost = IdentityKey::generate().device_id();
    let out = w.on_frame(&ghost, Frame::Getblob { hash: sid(1) });
    assert_eq!(denied(&out, &ghost).as_deref(), Some("not connected"));
    let s = bare(&mut w, "stranger");
    assert!(w.on_frame(&s, Frame::Unknown).is_empty());
}

/// A stranger cannot read a private page, by sub or by guessing a link.
#[test]
fn defended_a_stranger_reads_nothing_of_a_private_page() {
    let (_t, mut w) = host();
    let admin = person(&mut w, "admin");
    let (pg, k) = page(&mut w, &admin);
    put(&mut w, &admin, &pg, &k, b"secret");
    let s = bare(&mut w, "stranger");
    let out = sub(&mut w, &s, &pg.id);
    assert!(opened(&out, &s, &pg.id, &k, 0).is_empty());
    let out = w.on_frame(
        &s,
        Frame::Sub {
            key: pg.id.clone(),
            tip: String::new(),
            link: Some(LinkProof {
                link: IdentityKey::generate().device_id(),
                sig: "00".repeat(64),
            }),
        },
    );
    assert!(opened(&out, &s, &pg.id, &k, 0).is_empty());
}

/// C2, fixed. Roster ops respect the disk too: they stop at half the
/// blob floor, so a full disk refuses them instead of corrupting the WAL.
#[test]
fn guard_roster_ops_stop_near_a_full_disk() {
    let (_t, mut w) = host();
    let me = person(&mut w, "mallory");
    let (mut pg, _k) = page(&mut w, &me);
    w.set_blob_limits(u64::MAX, u64::MAX, 4 << 20);
    w.set_disk_probe(Box::new(|| Some((100 << 20, 2 << 20))));
    let op = padded_rotate(&w, &me, &pg, 0);
    assert_eq!(send(&mut w, &me.dev_id(), &mut pg, op).unwrap_err(), "disk");
    w.set_disk_probe(Box::new(|| Some((100 << 20, 3 << 20))));
    let op = padded_rotate(&w, &me, &pg, 0);
    send(&mut w, &me.dev_id(), &mut pg, op).unwrap();
}
