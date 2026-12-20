//! The host engine end to end: clients build rosters and envelopes with
//! `literate-seal` exactly as a browser does, and the engine is driven
//! frame by frame.

use super::*;
use literate_seal::envelope::{self, Cite, PageKey};
use literate_seal::roster::{
    box_opener, device_slot, ed_opener, history_of, keycard_slot, make_epoch, secrets_via,
    wrap_for, Access, Draft, Principal, Recipient, Role, Signer,
};

fn host() -> (tmp::Tmp, World) {
    let t = tmp::Tmp::new();
    let w = World::open(t.path(), "keeper").unwrap();
    (t, w)
}

mod tmp {
    use std::path::{Path, PathBuf};
    pub struct Tmp(PathBuf);
    impl Tmp {
        pub fn new() -> Self {
            let d = std::env::temp_dir().join(format!("keeper-test-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
        pub fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn now() -> u64 {
    now_ms() as u64
}

fn who(name: &str) -> Who {
    Who {
        tab: name.into(),
        name: name.into(),
        hue: 0.0,
    }
}

fn frames<'a>(out: &'a [Out], id: &str) -> Vec<&'a Frame> {
    out.iter()
        .filter(|o| matches!(&o.to, To::Peer(p) if p == id))
        .map(|o| &o.frame)
        .collect()
}

fn denied(out: &[Out], id: &str) -> Option<String> {
    frames(out, id).into_iter().find_map(|f| match f {
        Frame::Deny { hint, .. } => Some(hint.clone().unwrap_or_default()),
        _ => None,
    })
}

/// A person as its client holds it: the keycard, one device, and its own
/// copy of the roster.
struct Me {
    keycard: IdentityKey,
    dev: IdentityKey,
    ro: Roster,
}

impl Me {
    fn id(&self) -> String {
        self.ro.id.clone()
    }
    fn dev_id(&self) -> String {
        self.dev.device_id()
    }
    fn signer(&self) -> Signer {
        Signer::Device {
            device: self.dev_id(),
            person: self.id(),
            as_of: self.ro.seq(),
        }
    }
    fn boxes(&self) -> BTreeMap<u32, [u8; 32]> {
        secrets_via(
            &self.ro,
            &device_slot(&self.dev_id()),
            &ed_opener(&self.dev),
        )
        .unwrap()
    }
}

/// A new person on its own link: genesis appended, `rosterok` back.
fn person(w: &mut World, name: &str) -> Me {
    person_from(w, name, "")
}

/// A new person on its own link from `source`.
fn person_from(w: &mut World, name: &str, source: &str) -> Me {
    try_person_from(w, name, source).unwrap()
}

/// A new person on its own link from `source`: `Err` with the deny
/// hint when the keeper refuses the genesis.
fn try_person_from(w: &mut World, name: &str, source: &str) -> Result<Me, String> {
    try_person_dev(w, name, source, IdentityKey::generate())
}

/// A new person whose first device is `dev`, on a link from `source`.
fn try_person_dev(w: &mut World, name: &str, source: &str, dev: IdentityKey) -> Result<Me, String> {
    let keycard = IdentityKey::generate();
    let bk = BoxKey::mint(0);
    let to = [
        Recipient::ed(device_slot(&dev.device_id()), &dev.device_id()).unwrap(),
        Recipient::ed(keycard_slot(&keycard.device_id()), &keycard.device_id()).unwrap(),
    ];
    let key = make_epoch(
        &keycard.device_id(),
        0,
        bk.secret(),
        Some(bk.public()),
        &to,
        &History::default(),
        false,
    )
    .unwrap();
    let op = Draft::genesis(
        &keycard.device_id(),
        now(),
        Body::Person {
            keycard: keycard.device_id(),
            device: dev.device_id(),
            name: name.into(),
            index: roster::new_id(),
            key,
            bot: false,
            controller: None,
        },
    )
    .sign(
        Signer::Keycard {
            keycard: keycard.device_id(),
        },
        &keycard,
    );
    let ro = Roster::genesis(&op, &roster::Alone, Mode::Replay).unwrap();
    w.on_hi(&dev.device_id(), who(name));
    w.set_source(&dev.device_id(), source);
    let out = w.on_frame(
        &dev.device_id(),
        Frame::Roster {
            id: ro.id.clone(),
            ops: vec![op],
            more: None,
            missing: None,
            wipe: None,
            capability: None,
            push: false,
        },
    );
    if let Some(why) = denied(&out, &dev.device_id()) {
        return Err(why);
    }
    assert!(
        frames(&out, &dev.device_id())
            .iter()
            .any(|f| matches!(f, Frame::RosterOk { .. })),
        "{out:?}"
    );
    Ok(Me { keycard, dev, ro })
}

/// Append `op` to `ro` (the client's copy) and send it; `Ok` on
/// `rosterok`, the deny hint otherwise.
fn send(w: &mut World, by: &str, ro: &mut Roster, op: Op) -> Result<(), String> {
    let out = w.on_frame(
        by,
        Frame::Roster {
            id: ro.id.clone(),
            ops: vec![op.clone()],
            more: None,
            missing: None,
            wipe: None,
            capability: None,
            push: false,
        },
    );
    if let Some(why) = denied(&out, by) {
        return Err(why);
    }
    ro.append(op, &w.rosters, Mode::Replay)
        .map_err(|e| e.to_string())
}

/// A page `me` administers, with its key.
fn page(w: &mut World, me: &Me) -> (Roster, [u8; 32]) {
    let id = roster::new_id();
    let k = literate_seal::envelope::PageKey::mint(0).key;
    let to = [Recipient::member(&Principal::Person(me.id()), &w.rosters).unwrap()];
    let key = make_epoch(&id, 0, &k, None, &to, &History::default(), false).unwrap();
    let op = Draft::genesis(
        &id,
        now(),
        Body::Page {
            admin: me.id(),
            key,
        },
    )
    .sign(me.signer(), &me.dev);
    let out = w.on_frame(
        &me.dev_id(),
        Frame::Roster {
            id: id.clone(),
            ops: vec![op.clone()],
            more: None,
            missing: None,
            wipe: None,
            capability: None,
            push: false,
        },
    );
    assert!(denied(&out, &me.dev_id()).is_none(), "{out:?}");
    (Roster::genesis(&op, &w.rosters, Mode::Replay).unwrap(), k)
}

fn add(w: &mut World, admin: &Me, pg: &mut Roster, k: &[u8; 32], member: &Me, role: Role) {
    let to = Recipient::member(&Principal::Person(member.id()), &w.rosters).unwrap();
    let op = pg
        .next(
            now(),
            Body::Set {
                member: Principal::Person(member.id()),
                role: Some(role),
                wrap: Some(wrap_for(&pg.id, pg.key().epoch, &to, k).unwrap()),
                rotate: None,
            },
        )
        .sign(admin.signer(), &admin.dev);
    send(w, &admin.dev_id(), pg, op).unwrap();
}

/// Remove `member`, rotating to a fresh key the rest are wrapped.
fn remove(w: &mut World, admin: &Me, pg: &mut Roster, member: &Me) -> [u8; 32] {
    let keys = secrets_via(
        pg,
        &Principal::Person(admin.id()).slot(),
        &box_opener(&admin.boxes()),
    )
    .unwrap();
    let k = PageKey::mint(0).key;
    let to: Vec<Recipient> = pg
        .members_now()
        .filter(|(p, _)| p.id() != member.id())
        .map(|(p, _)| Recipient::member(p, &w.rosters).unwrap())
        .collect();
    let open = pg.access_now() >= Access::Read;
    let rot = make_epoch(
        &pg.id,
        pg.key().epoch + 1,
        &k,
        None,
        &to,
        &history_of(&keys),
        open,
    )
    .unwrap();
    let op = pg
        .next(
            now(),
            Body::Set {
                member: Principal::Person(member.id()),
                role: None,
                wrap: None,
                rotate: Some(rot),
            },
        )
        .sign(admin.signer(), &admin.dev);
    send(w, &admin.dev_id(), pg, op).unwrap();
    k
}

fn envelope_for(me: &Me, pg: &Roster, k: &[u8; 32], text: &[u8]) -> String {
    let cite = Cite {
        person: me.id(),
        as_of: me.ro.seq(),
        roster: pg.seq(),
        via: None,
    };
    b64(&envelope::seal(
        &PageKey {
            epoch: pg.key().epoch,
            key: *k,
        },
        &pg.id,
        &me.dev,
        &cite,
        text,
    )
    .unwrap())
}

fn put(w: &mut World, me: &Me, pg: &Roster, k: &[u8; 32], text: &[u8]) -> Vec<Out> {
    let bytes = envelope_for(me, pg, k, text);
    w.on_frame(
        &me.dev_id(),
        Frame::Put {
            key: pg.id.clone(),
            bytes,
            capability: None,
            push: false,
        },
    )
}

fn sub(w: &mut World, dev: &str, page: &str) -> Vec<Out> {
    w.on_frame(
        dev,
        Frame::Sub {
            key: page.to_string(),
            tip: String::new(),
            link: None,
        },
    )
}

/// The envelopes a set of chunk frames carry, opened with `k`.
fn opened(out: &[Out], dev: &str, page: &str, k: &[u8; 32], epoch: u32) -> Vec<Vec<u8>> {
    let mut texts = Vec::new();
    for f in frames(out, dev) {
        let Frame::Chunk { bytes, .. } = f else {
            continue;
        };
        let raw = unb64(bytes).unwrap();
        let mut i = 0;
        while i + 4 <= raw.len() {
            let n = u32::from_le_bytes(raw[i..i + 4].try_into().unwrap()) as usize;
            let env = &raw[i + 4..i + 4 + n];
            if let Ok((pt, _)) = envelope::open(&PageKey { epoch, key: *k }, page, env) {
                texts.push(pt);
            }
            i += 4 + n;
        }
    }
    texts
}

#[test]
fn span_hash_matches_the_browser_preimage_vector() {
    let zero = [0u8; 32];
    let one = [1u8; 32];
    assert_eq!(
        World::gossip_span_hash("page", 7, 2, 4, &[zero, one]),
        "7e5c28d231023704950180b5f6ff8ae3f87c68c7a5bd5528a739cf71cc30374f"
    );
}

#[test]
// r[verify sync.gossip.keeper-authority]
fn span_confirms_only_the_keepers_order_to_readers() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let (pg, k) = page(&mut w, &alice);
    let mut envs = Vec::new();
    for text in [b"one".as_slice(), b"two", b"three"] {
        let enc = envelope_for(&alice, &pg, &k, text);
        envs.push(unb64(&enc).unwrap());
        let out = w.on_frame(
            &alice.dev_id(),
            Frame::Put {
                key: pg.id.clone(),
                bytes: enc,
                capability: None,
                push: false,
            },
        );
        assert!(frames(&out, &alice.dev_id()).iter().any(|f| matches!(f, Frame::Wrote { .. })), "{out:?}");
    }
    let ids: Vec<[u8; 32]> = envs.iter().map(|e| envelope::id_of(e).unwrap()).collect();
    let gen = w.logs.get(&pg.id).unwrap().gen;
    let ask = |w: &mut World, dev: &str, from: u64, upto: u64, hash: String| {
        let out = w.on_frame(
            dev,
            Frame::Span {
                key: pg.id.clone(),
                from,
                upto,
                gen,
                hash,
                tag: Some("t".into()),
            },
        );
        frames(&out, dev).into_iter().find_map(|f| match f {
            Frame::Spanok { ok, base, end, .. } => Some((*ok, *base, *end)),
            _ => None,
        })
    };
    let good = World::gossip_span_hash(&pg.id, gen, 0, 3, &ids);
    assert_eq!(ask(&mut w, &alice.dev_id(), 0, 3, good), Some((true, 0, 3)));
    // Omission inside the claimed bounds and reordering both miss the
    // ordered id hash; neither confirms.
    let omitted = World::gossip_span_hash(&pg.id, gen, 0, 3, &ids[..2]);
    assert_eq!(ask(&mut w, &alice.dev_id(), 0, 3, omitted).map(|x| x.0), Some(false));
    let reordered = World::gossip_span_hash(&pg.id, gen, 0, 3, &[ids[0], ids[2], ids[1]]);
    assert_eq!(ask(&mut w, &alice.dev_id(), 0, 3, reordered).map(|x| x.0), Some(false));
    // A non-reader cannot use the confirmation oracle to probe the log.
    assert_eq!(ask(&mut w, &bob.dev_id(), 0, 3, World::gossip_span_hash(&pg.id, gen, 0, 3, &ids)).map(|x| x.0), Some(false));
}

#[test]
fn a_person_writes_and_reads_their_page() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    assert_eq!(w.devices.get(&alice.dev_id()), Some(&alice.id()));
    let (pg, k) = page(&mut w, &alice);
    let out = put(&mut w, &alice, &pg, &k, b"hello");
    assert!(
        frames(&out, &alice.dev_id())
            .iter()
            .any(|f| matches!(f, Frame::Wrote { .. })),
        "{out:?}"
    );
    let out = sub(&mut w, &alice.dev_id(), &pg.id);
    assert_eq!(
        opened(&out, &alice.dev_id(), &pg.id, &k, 0),
        vec![b"hello".to_vec()]
    );
}

#[test]
fn strangers_cant_read_or_write_a_private_page() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let (pg, k) = page(&mut w, &alice);
    assert_eq!(
        denied(&sub(&mut w, &bob.dev_id(), &pg.id), &bob.dev_id()).as_deref(),
        Some("read")
    );
    // A second refusal of the same page is silent.
    assert!(sub(&mut w, &bob.dev_id(), &pg.id).is_empty());
    assert_eq!(
        denied(&put(&mut w, &bob, &pg, &k, b"spam"), &bob.dev_id()).as_deref(),
        Some("write")
    );
    // A device with no person at all is refused too.
    let anon = IdentityKey::generate().device_id();
    w.on_hi(&anon, who("anon"));
    assert_eq!(
        denied(&sub(&mut w, &anon, &pg.id), &anon).as_deref(),
        Some("read")
    );
}

#[test]
fn members_read_and_write_until_removed() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let (mut pg, k0) = page(&mut w, &alice);
    put(&mut w, &alice, &pg, &k0, b"one");
    add(&mut w, &alice, &mut pg, &k0, &bob, Role::Write);
    // Bob opens the key through his own box and reads.
    let keys = secrets_via(
        &pg,
        &Principal::Person(bob.id()).slot(),
        &box_opener(&bob.boxes()),
    )
    .unwrap();
    assert_eq!(keys[&0], k0);
    let out = sub(&mut w, &bob.dev_id(), &pg.id);
    assert_eq!(
        opened(&out, &bob.dev_id(), &pg.id, &k0, 0),
        vec![b"one".to_vec()]
    );
    let out = put(&mut w, &bob, &pg, &k0, b"two");
    assert!(denied(&out, &bob.dev_id()).is_none(), "{out:?}");
    // Alice's live sub hears bob's write on the next tick.
    sub(&mut w, &alice.dev_id(), &pg.id);
    put(&mut w, &bob, &pg, &k0, b"three");
    let out = w.tick();
    assert_eq!(
        opened(&out, &alice.dev_id(), &pg.id, &k0, 0),
        vec![b"three".to_vec()]
    );

    // Removed: bob's live sub goes quiet, a new one is refused, and his
    // writes (even citing the seq he was a member at) are refused.
    let k1 = remove(&mut w, &alice, &mut pg, &bob);
    let out = put(&mut w, &alice, &pg, &k1, b"after");
    assert!(denied(&out, &alice.dev_id()).is_none(), "{out:?}");
    let out = w.tick();
    assert!(frames(&out, &bob.dev_id()).is_empty(), "{out:?}");
    assert_eq!(
        denied(&sub(&mut w, &bob.dev_id(), &pg.id), &bob.dev_id()).as_deref(),
        Some("read")
    );
    assert_eq!(
        denied(&put(&mut w, &bob, &pg, &k0, b"late"), &bob.dev_id()).as_deref(),
        Some("write")
    );
}

#[test]
fn a_member_who_leaves_stops_being_served() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let (mut pg, k) = page(&mut w, &alice);
    add(&mut w, &alice, &mut pg, &k, &bob, Role::Write);
    sub(&mut w, &bob.dev_id(), &pg.id);
    // Bob signs his own removal; no admin is involved.
    let op = pg.next(now(), Body::Leave {}).sign(bob.signer(), &bob.dev);
    send(&mut w, &bob.dev_id(), &mut pg, op).unwrap();
    put(&mut w, &alice, &pg, &k, b"after");
    let out = w.tick();
    assert!(frames(&out, &bob.dev_id()).is_empty(), "{out:?}");
    assert_eq!(
        denied(&sub(&mut w, &bob.dev_id(), &pg.id), &bob.dev_id()).as_deref(),
        Some("read")
    );
    assert_eq!(
        denied(&put(&mut w, &bob, &pg, &k, b"late"), &bob.dev_id()).as_deref(),
        Some("write")
    );
}

#[test]
fn public_pages_open_to_anyone_and_bans_purge() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (mut pg, k) = page(&mut w, &alice);
    let op = pg
        .next(
            now(),
            Body::Public {
                access: Access::Write,
                open: Some(b64(&k)),
                rotate: None,
            },
        )
        .sign(alice.signer(), &alice.dev);
    send(&mut w, &alice.dev_id(), &mut pg, op).unwrap();
    // A device with no person reads.
    let anon = IdentityKey::generate().device_id();
    w.on_hi(&anon, who("anon"));
    assert!(denied(&sub(&mut w, &anon, &pg.id), &anon).is_none());
    // A brand-new person writes.
    let troll = person(&mut w, "troll");
    for i in 0..3 {
        let out = put(&mut w, &troll, &pg, &k, format!("spam {i}").as_bytes());
        assert!(denied(&out, &troll.dev_id()).is_none(), "{out:?}");
    }
    put(&mut w, &alice, &pg, &k, b"real");
    assert_eq!(w.logs[&pg.id].count, 4);
    let gen = w.logs[&pg.id].gen;
    // Banned: the troll's frames purge, the generation moves, writes stop.
    let op = pg
        .next(now(), Body::Ban { person: troll.id() })
        .sign(alice.signer(), &alice.dev);
    send(&mut w, &alice.dev_id(), &mut pg, op).unwrap();
    assert_eq!(w.logs[&pg.id].count, 1);
    assert_ne!(w.logs[&pg.id].gen, gen);
    assert_eq!(
        denied(&put(&mut w, &troll, &pg, &k, b"again"), &troll.dev_id()).as_deref(),
        Some("write")
    );
    let out = sub(&mut w, &anon, &pg.id);
    assert_eq!(opened(&out, &anon, &pg.id, &k, 0), vec![b"real".to_vec()]);
}

#[test]
fn watchers_hear_roster_ops() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let (mut pg, k) = page(&mut w, &alice);
    // Bob catches up from genesis, then hears new ops live.
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Watch {
            ids: vec![pg.id.clone()],
            from: BTreeMap::new(),
        },
    );
    let got: Vec<&Op> = frames(&out, &bob.dev_id())
        .into_iter()
        .flat_map(|f| match f {
            Frame::Roster { ops, .. } => ops.iter().collect(),
            _ => vec![],
        })
        .collect();
    assert_eq!(got.len(), 1);
    add(&mut w, &alice, &mut pg, &k, &bob, Role::Read);
    // (add sent through `send`, which discards the out, re-run a watch
    // from the known seq to see exactly the new op.)
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Watch {
            ids: vec![pg.id.clone()],
            from: [(pg.id.clone(), 0)].into(),
        },
    );
    let n: usize = frames(&out, &bob.dev_id())
        .iter()
        .map(|f| match f {
            Frame::Roster { ops, .. } => ops.len(),
            _ => 0,
        })
        .sum();
    assert_eq!(n, 1);
    // Live fan-out: alice's next op reaches bob, not alice.
    let op = pg
        .next(now(), Body::Wipe { before: 0 })
        .sign(alice.signer(), &alice.dev);
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Roster {
            id: pg.id.clone(),
            ops: vec![op],
            more: None,
            missing: None,
            wipe: None,
            capability: None,
            push: false,
        },
    );
    assert!(frames(&out, &bob.dev_id())
        .iter()
        .any(|f| matches!(f, Frame::Roster { .. })));
    assert!(!frames(&out, &alice.dev_id())
        .iter()
        .any(|f| matches!(f, Frame::Roster { .. })));
    // An unknown roster says so.
    let ghost = roster::new_id();
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Watch {
            ids: vec![ghost],
            from: BTreeMap::new(),
        },
    );
    assert!(frames(&out, &bob.dev_id()).iter().any(|f| matches!(
        f,
        Frame::Roster {
            missing: Some(true),
            wipe: None,
            ..
        }
    )));
}

#[test]
fn a_device_belongs_to_one_person_and_removal_unbinds_it() {
    let (_t, mut w) = host();
    let mut alice = person(&mut w, "alice");
    let mut bob = person(&mut w, "bob");
    // Bob can't adopt alice's device.
    let cur = bob.boxes()[&bob.ro.key().epoch];
    let to = Recipient::ed(device_slot(&alice.dev_id()), &alice.dev_id()).unwrap();
    let wrap = wrap_for(&bob.id(), bob.ro.key().epoch, &to, &cur).unwrap();
    let op = bob
        .ro
        .next(
            now(),
            Body::AddDevice {
                device: alice.dev_id(),
                name: "x".into(),
                wrap,
                bot: false,
            },
        )
        .sign(bob.signer(), &bob.dev);
    let bob_dev = bob.dev_id();
    assert_eq!(
        send(&mut w, &bob_dev, &mut bob.ro, op).unwrap_err(),
        "device belongs to another person"
    );

    // Alice adds a phone; the phone reads her page; then the laptop
    // removes it and the phone's link loses its person.
    let (pg, k) = page(&mut w, &alice);
    put(&mut w, &alice, &pg, &k, b"mine");
    let phone = IdentityKey::generate();
    let cur = alice.boxes()[&alice.ro.key().epoch];
    let to = Recipient::ed(device_slot(&phone.device_id()), &phone.device_id()).unwrap();
    let wrap = wrap_for(&alice.id(), alice.ro.key().epoch, &to, &cur).unwrap();
    let op = alice
        .ro
        .next(
            now(),
            Body::AddDevice {
                device: phone.device_id(),
                name: "phone".into(),
                wrap,
                bot: false,
            },
        )
        .sign(alice.signer(), &alice.dev);
    let alice_dev = alice.dev_id();
    send(&mut w, &alice_dev, &mut alice.ro, op).unwrap();
    w.on_hi(&phone.device_id(), who("phone"));
    assert_eq!(w.peers[&phone.device_id()].person, Some(alice.id()));
    let out = sub(&mut w, &phone.device_id(), &pg.id);
    assert_eq!(
        opened(&out, &phone.device_id(), &pg.id, &k, 0),
        vec![b"mine".to_vec()]
    );

    let bk = BoxKey::mint(alice.ro.key().epoch + 1);
    let to = vec![
        Recipient::ed(device_slot(&alice.dev_id()), &alice.dev_id()).unwrap(),
        Recipient::ed(
            keycard_slot(&alice.keycard.device_id()),
            &alice.keycard.device_id(),
        )
        .unwrap(),
    ];
    let key = make_epoch(
        &alice.id(),
        bk.epoch,
        bk.secret(),
        Some(bk.public()),
        &to,
        &history_of(&alice.boxes()),
        false,
    )
    .unwrap();
    let op = alice
        .ro
        .next(
            now(),
            Body::RemoveDevice {
                device: phone.device_id(),
                key,
            },
        )
        .sign(alice.signer(), &alice.dev);
    send(&mut w, &alice_dev, &mut alice.ro, op).unwrap();
    assert_eq!(w.peers[&phone.device_id()].person, None);
    assert!(w.devices.get(&phone.device_id()).is_none());
    assert_eq!(
        denied(&sub(&mut w, &phone.device_id(), &pg.id), &phone.device_id()).as_deref(),
        Some("read")
    );
}

#[test]
fn handles_are_first_come() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let claim =
        |me: &Me, h: &str, seq: u64| Handle::sign(h, &me.id(), seq, false, &me.dev, me.ro.seq());
    let ok = |out: &[Out], id: &str| {
        frames(out, id).iter().find_map(|f| match f {
            Frame::HandleOk { ok, why, .. } => Some((*ok, why.clone())),
            _ => None,
        })
    };
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Handle {
            rec: claim(&alice, "alice", 1),
        },
    );
    assert_eq!(ok(&out, &alice.dev_id()), Some((true, None)));
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Handle {
            rec: claim(&bob, "alice", 5),
        },
    );
    assert_eq!(ok(&out, &bob.dev_id()), Some((false, Some("taken".into()))));
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Lookup {
            handles: vec!["@Alice".into(), "zed".into()],
            persons: vec![],
            tag: None,
        },
    );
    match frames(&out, &bob.dev_id())[0] {
        Frame::Handles { recs, free, .. } => {
            assert_eq!(recs.len(), 1);
            assert_eq!(recs[0].person, alice.id());
            assert_eq!(free, &vec!["zed".to_string()]);
        }
        f => panic!("{f:?}"),
    }
    // Seized: the next claim is first-come, and alice's old record can't
    // come back.
    assert_eq!(w.seize("alice"), Some("alice".into()));
    std::thread::sleep(RECORD_COOLDOWN);
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Handle {
            rec: claim(&bob, "alice", 2),
        },
    );
    assert_eq!(ok(&out, &bob.dev_id()), Some((true, None)));
    std::thread::sleep(RECORD_COOLDOWN);
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Handle {
            rec: claim(&alice, "alice", 1),
        },
    );
    assert_eq!(ok(&out, &alice.dev_id()).map(|o| o.0), Some(false));
}

#[test]
fn reserved_handles_are_the_hosts_alone() {
    // r[verify handle.reserved]
    let (_t, mut w) = host();
    w.boot();
    let bob = person(&mut w, "bob");
    let mut claim = |h: &str| {
        let out = w_claim(&mut w, &bob, h);
        std::thread::sleep(RECORD_COOLDOWN);
        out
    };
    fn w_claim(w: &mut World, me: &Me, h: &str) -> Option<(bool, Option<String>)> {
        let rec = Handle::sign(h, &me.id(), 1, false, &me.dev, me.ro.seq());
        let out = w.on_frame(&me.dev_id(), Frame::Handle { rec });
        frames(&out, &me.dev_id()).iter().find_map(|f| match f {
            Frame::HandleOk { ok, why, .. } => Some((*ok, why.clone())),
            _ => None,
        })
    }
    assert_eq!(claim("support"), Some((false, Some("reserved".into()))));
    // Separators don't dodge the list.
    assert_eq!(claim("nina_family"), Some((false, Some("reserved".into()))));
    assert_eq!(claim("a.d.m.i.n"), Some((false, Some("reserved".into()))));
    // A near word is an ordinary handle.
    assert_eq!(claim("ninja"), Some((true, None)));
    // A lookup doesn't offer a reserved handle as free to a stranger.
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Lookup {
            handles: vec!["admin".into(), "zed".into()],
            persons: vec![],
            tag: None,
        },
    );
    match frames(&out, &bob.dev_id())[0] {
        Frame::Handles { recs, free, .. } => {
            assert!(recs.is_empty());
            assert_eq!(free, &vec!["zed".to_string()]);
        }
        f => panic!("{f:?}"),
    }
    // The host's own person claims one from its own device.
    let host = w.id().to_string();
    let p = w.person().to_string();
    w.on_hi(&host, who("keeper"));
    let as_of = w.rosters[&p].seq();
    let rec = Handle::sign("support", &p, 1, false, &w.device, as_of);
    let out = w.on_frame(&host, Frame::Handle { rec });
    let ok = frames(&out, &host).iter().find_map(|f| match f {
        Frame::HandleOk { ok, why, .. } => Some((*ok, why.clone())),
        _ => None,
    });
    assert_eq!(ok, Some((true, None)));
    assert_eq!(w.handles["support"].person, p);
}

fn claim_handle(w: &mut World, me: &Me, h: &str, seq: u64) -> Option<(bool, Option<String>)> {
    let rec = Handle::sign(h, &me.id(), seq, false, &me.dev, me.ro.seq());
    let out = w.on_frame(&me.dev_id(), Frame::Handle { rec });
    if let Some(p) = w.peers.get_mut(&me.dev_id()) {
        p.last_record = None;
    }
    frames(&out, &me.dev_id()).iter().find_map(|f| match f {
        Frame::HandleOk { ok, why, .. } => Some((*ok, why.clone())),
        _ => None,
    })
}

#[test]
fn new_handles_are_ascii_and_unlike_held_ones() {
    // r[verify handle.ascii] r[verify handle.confusable]
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    assert_eq!(claim_handle(&mut w, &alice, "bob1", 1), Some((true, None)));
    // A Cyrillic о is a canonical handle, but not a new one.
    let (ok, why) = claim_handle(&mut w, &bob, "zоe", 1).unwrap();
    assert!(!ok && why.unwrap().contains("a-z"));
    // `l` and `1` read alike: bob can't pose as alice's handle.
    assert_eq!(
        claim_handle(&mut w, &bob, "bobl", 1),
        Some((false, Some("looks like @bob1".into())))
    );
    assert_eq!(
        claim_handle(&mut w, &bob, "b0b.1", 1),
        Some((false, Some("looks like @bob1".into())))
    );
    // A person's own handles never block them.
    assert_eq!(claim_handle(&mut w, &alice, "bobi", 1), Some((true, None)));
    // A lookup offers neither a look-alike nor a non-ASCII handle.
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Lookup {
            handles: vec!["bo-bl".into(), "carol".into(), "cаrol".into()],
            persons: vec![],
            tag: None,
        },
    );
    match frames(&out, &bob.dev_id())[0] {
        Frame::Handles { free, .. } => assert_eq!(free, &vec!["carol".to_string()]),
        f => panic!("{f:?}"),
    }
    // A Unicode handle held from before the rule keeps working: its
    // holder's update lands, and it survives a restart.
    let legacy = Handle::sign("björk", &bob.id(), 1, false, &bob.dev, bob.ro.seq());
    w.put_handle(legacy);
    assert_eq!(claim_handle(&mut w, &bob, "björk", 2), Some((true, None)));
    let dir = _t.path().to_path_buf();
    drop(w);
    let w = World::open(&dir, "keeper").unwrap();
    assert_eq!(w.handles["björk"].seq, 2);
}

#[test]
fn names_publish_under_a_person() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (pg, _) = page(&mut w, &alice);
    let rec = Name::sign(&alice.id(), "garden", &pg.id, 1, &alice.dev, alice.ro.seq());
    let out = w.on_frame(&alice.dev_id(), Frame::Name { rec, capability: None, push: false });
    assert!(
        frames(&out, &alice.dev_id())
            .iter()
            .any(|f| matches!(f, Frame::NameOk { ok: true, .. })),
        "{out:?}"
    );
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::GetNames {
            person: alice.id(),
            tag: None,
        },
    );
    match frames(&out, &alice.dev_id())[0] {
        Frame::Names { recs, .. } => assert_eq!(recs[0].page, pg.id),
        f => panic!("{f:?}"),
    }
    std::thread::sleep(RECORD_COOLDOWN);
    let un = Name::sign(&alice.id(), "garden", "", 2, &alice.dev, alice.ro.seq());
    w.on_frame(&alice.dev_id(), Frame::Name { rec: un, capability: None, push: false });
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::GetNames {
            person: alice.id(),
            tag: None,
        },
    );
    assert!(
        matches!(frames(&out, &alice.dev_id())[0], Frame::Names { recs, .. } if recs.len() == 1 && recs[0].page.is_empty())
    );
}

#[test]
fn posts_reach_every_device_of_a_person() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    // Alice's laptop listens live.
    let out = w.on_frame(&alice.dev_id(), Frame::Inbox { since: 0 });
    assert!(matches!(frames(&out, &alice.dev_id())[0], Frame::Posts { posts } if posts.is_empty()));
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Post {
            post: Post {
                to: alice.id(),
                body: "sealed".into(),
                from: None,
                at: None,
                person: None,
                id: None,
            },
            tag: None,
        },
    );
    match frames(&out, &alice.dev_id()).first() {
        Some(Frame::Post { post, .. }) => {
            assert_eq!(post.from.as_deref(), Some(bob.dev_id().as_str()));
            // the host names the sender's person, not only the device
            assert_eq!(post.person.as_deref(), Some(bob.id().as_str()));
        }
        f => panic!("{f:?}"),
    }
    // A later inbox (another device, or after a restart) gets it too.
    let out = w.on_frame(&alice.dev_id(), Frame::Inbox { since: 0 });
    assert!(matches!(frames(&out, &alice.dev_id())[0], Frame::Posts { posts } if posts.len() == 1 && posts[0].person.as_deref() == Some(bob.id().as_str())));
    // Posts to nobody are refused.
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Post {
            post: Post {
                to: roster::new_id(),
                body: "x".into(),
                from: None,
                at: None,
                person: None,
                id: None,
            },
            tag: None,
        },
    );
    assert!(denied(&out, &bob.dev_id()).is_some());
}

#[test]
fn wipe_and_delete_cut_the_log() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (mut pg, k) = page(&mut w, &alice);
    for t in [b"a", b"b", b"c"] {
        put(&mut w, &alice, &pg, &k, t);
    }
    let op = pg
        .next(now(), Body::Wipe { before: 2 })
        .sign(alice.signer(), &alice.dev);
    send(&mut w, &alice.dev_id(), &mut pg, op).unwrap();
    assert_eq!((w.logs[&pg.id].base, w.logs[&pg.id].count), (2, 1));
    let out = sub(&mut w, &alice.dev_id(), &pg.id);
    assert_eq!(
        opened(&out, &alice.dev_id(), &pg.id, &k, 0),
        vec![b"c".to_vec()]
    );
    // A wiped frame re-pushed is a dup, not a new frame.
    let op = pg
        .next(now(), Body::Delete {})
        .sign(alice.signer(), &alice.dev);
    send(&mut w, &alice.dev_id(), &mut pg, op).unwrap();
    assert!(!w.logs.contains_key(&pg.id));
    assert_eq!(
        denied(&sub(&mut w, &alice.dev_id(), &pg.id), &alice.dev_id()).as_deref(),
        Some("read")
    );
}

#[test]
fn a_restart_replays_everything() {
    let t = tmp::Tmp::new();
    let (alice_id, page_id, k) = {
        let mut w = World::open(t.path(), "keeper").unwrap();
        w.boot();
        let alice = person(&mut w, "alice");
        let (pg, k) = page(&mut w, &alice);
        put(&mut w, &alice, &pg, &k, b"durable");
        w.on_frame(
            &alice.dev_id(),
            Frame::Handle {
                rec: Handle::sign("alice", &alice.id(), 1, false, &alice.dev, 0),
            },
        );
        w.flush();
        (alice.id(), pg.id.clone(), k)
    };
    let mut w = World::open(t.path(), "keeper").unwrap();
    assert!(w.rosters.contains_key(&alice_id));
    assert_eq!(w.logs[&page_id].count, 1);
    assert_eq!(w.handles["alice"].person, alice_id);
    let dev = w.rosters[&alice_id].devices().next().unwrap().clone();
    w.on_hi(&dev, who("alice"));
    let out = sub(&mut w, &dev, &page_id);
    assert_eq!(
        opened(&out, &dev, &page_id, &k, 0),
        vec![b"durable".to_vec()]
    );
    // The keeper is still the same person.
    let before = w.person().to_string();
    w.boot();
    assert_eq!(w.person(), before);
}

#[test]
fn the_keeper_boots_as_a_person() {
    let (_t, mut w) = host();
    w.boot();
    let p = w.person().to_string();
    assert!(w.rosters[&p].has_device(w.id()));
    assert_eq!(w.devices.get(w.id()), Some(&p));
    assert_eq!(w.handles["keeper"].person, p);
    assert!(matches!(w.hello(), Frame::Hi { host: Some(h), .. } if h == p));
    // The keycard ticket hands a browser exactly this person: its keycard
    // recovers it on a new device.
    let t = crate::keycard_ticket(_t.path()).unwrap();
    let payload = t.strip_prefix("#t=keycard.").unwrap();
    let v: serde_json::Value = serde_json::from_slice(
        &data_encoding::BASE64URL_NOPAD
            .decode(payload.as_bytes())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        (v["k"].as_str(), v["r"].as_str(), v["h"].as_str()),
        (Some("keycard"), Some(p.as_str()), Some(w.id()))
    );
    let keycard = IdentityKey::from_secret_hex(v["s"].as_str().unwrap()).unwrap();
    assert_eq!(keycard.device_id(), p);
    assert!(crate::host_ticket(w.id(), "addr-ticket").starts_with("#t=host."));
}

#[test]
fn big_logs_serve_in_paced_chunks() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (pg, k) = page(&mut w, &alice);
    // 20 envelopes of ~900 KiB: past one frame budget.
    for i in 0..20u8 {
        let mut text = vec![i; 900 * 1024];
        text[0] = i;
        let out = put(&mut w, &alice, &pg, &k, &text);
        assert!(denied(&out, &alice.dev_id()).is_none());
        // Stay under the per-transport byte meter.
        w.ep_rate.clear();
    }
    let out = sub(&mut w, &alice.dev_id(), &pg.id);
    let chunks: Vec<&Frame> = frames(&out, &alice.dev_id());
    assert_eq!(chunks.len(), 1);
    assert!(matches!(
        chunks[0],
        Frame::Chunk {
            more: Some(true),
            ..
        }
    ));
    // A backlogged link holds the rest until it drains.
    w.set_backlog_probe(Box::new(|_| BULK_LOW_WATER));
    assert!(frames(&w.tick(), &alice.dev_id()).is_empty());
    w.set_backlog_probe(Box::new(|_| 0));
    let mut got = opened(&out, &alice.dev_id(), &pg.id, &k, 0).len();
    for _ in 0..19 {
        got += opened(&w.tick(), &alice.dev_id(), &pg.id, &k, 0).len();
    }
    assert_eq!(got, 20);
}

#[test]
fn oversize_writes_are_refused() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (pg, k) = page(&mut w, &alice);
    let out = put(&mut w, &alice, &pg, &k, &vec![0u8; MAX_SEAL_FRAME + 1]);
    assert_eq!(denied(&out, &alice.dev_id()).as_deref(), Some("size"));
}

#[test]
fn presence_reaches_only_the_page_audience() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let carol = person(&mut w, "carol");
    let (mut pg, k) = page(&mut w, &alice);
    add(&mut w, &alice, &mut pg, &k, &bob, Role::Read);
    sub(&mut w, &alice.dev_id(), &pg.id);
    sub(&mut w, &bob.dev_id(), &pg.id);
    let msg = format!(
        r#"{{"page":"{}","x":1,"id":"forged","dev":"forged","person":"forged"}}"#,
        pg.id
    );
    let to = w.on_datagram(&alice.dev_id(), msg.as_bytes());
    assert_eq!(to.len(), 1);
    assert_eq!(to[0].0, bob.dev_id());
    let m: serde_json::Value = serde_json::from_slice(&to[0].1).unwrap();
    assert_eq!(m["id"], "alice", "identity re-pinned to the link");
    assert_eq!(
        (m["dev"].as_str(), m["person"].as_str()),
        (Some(alice.dev_id().as_str()), Some(alice.id().as_str()))
    );
    // Carol isn't on the page: her datagrams go nowhere.
    std::thread::sleep(DGRAM_MIN_GAP);
    assert!(w.on_datagram(&carol.dev_id(), msg.as_bytes()).is_empty());
    // A few back to back pass (a beacon then a cursor move); a flood doesn't.
    std::thread::sleep(DGRAM_MIN_GAP * 5);
    let sent = (0..10)
        .filter(|_| !w.on_datagram(&alice.dev_id(), msg.as_bytes()).is_empty())
        .count();
    assert!((4..=5).contains(&sent), "{sent} relayed");
}

/// Taking a member off ends their sub at once: no more presence from
/// the page (a friend list is a page roster, an unfriended person must
/// stop seeing you online), and the page reads as denied.
#[test]
fn removal_ends_the_members_sub() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let carol = person(&mut w, "carol");
    let (mut pg, k) = page(&mut w, &alice);
    add(&mut w, &alice, &mut pg, &k, &bob, Role::Read);
    add(&mut w, &alice, &mut pg, &k, &carol, Role::Read);
    for d in [alice.dev_id(), bob.dev_id(), carol.dev_id()] {
        sub(&mut w, &d, &pg.id);
    }
    let msg = format!(r#"{{"page":"{}","kind":"here"}}"#, pg.id);
    assert_eq!(w.on_datagram(&alice.dev_id(), msg.as_bytes()).len(), 2);
    remove(&mut w, &alice, &mut pg, &bob);
    std::thread::sleep(DGRAM_MIN_GAP * 2);
    let to: Vec<String> = w
        .on_datagram(&alice.dev_id(), msg.as_bytes())
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(
        to,
        vec![carol.dev_id()],
        "bob's sub ended with his membership"
    );
    // Re-subbing is refused.
    assert_eq!(
        denied(&sub(&mut w, &bob.dev_id(), &pg.id), &bob.dev_id()).as_deref(),
        Some("read")
    );
}

#[test]
fn blobs_put_and_serve_by_hash() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bytes = b"module bytes".to_vec();
    let hash = blake3::hash(&bytes).to_hex().to_string();
    w.on_frame(
        &alice.dev_id(),
        Frame::Blob {
            hash: hash.clone(),
            bytes: b64(&bytes),
            part: None,
            parts: None,
            tag: None,
                    capability: None,
            push: false,
},
    );
    let out = w.on_frame(&alice.dev_id(), Frame::Getblob { hash: hash.clone() });
    assert!(
        matches!(frames(&out, &alice.dev_id())[0], Frame::Blob { bytes: b, .. } if unb64(b).unwrap() == bytes)
    );
    // A wrong hash is never stored.
    let bad = blake3::hash(b"other").to_hex().to_string();
    w.on_frame(
        &alice.dev_id(),
        Frame::Blob {
            hash: bad.clone(),
            bytes: b64(&bytes),
            part: None,
            parts: None,
            tag: None,
                    capability: None,
            push: false,
},
    );
    let out = w.on_frame(&alice.dev_id(), Frame::Getblob { hash: bad });
    assert!(matches!(
        frames(&out, &alice.dev_id())[0],
        Frame::Noblob { .. }
    ));
}

/// Sealed blobs (docs/warc.md D9): an `s`-prefixed id isn't checked
/// against the bytes, can't squat a plaintext content hash, and the
/// first put wins.
#[test]
fn sealed_blobs_put_and_serve_first_writer_wins() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let id = format!("s{}", "ab".repeat(32));
    w.on_frame(
        &alice.dev_id(),
        Frame::Blob {
            hash: id.clone(),
            bytes: b64(b"ciphertext one"),
            part: None,
            parts: None,
            tag: None,
                    capability: None,
            push: false,
},
    );
    w.on_frame(
        &alice.dev_id(),
        Frame::Blob {
            hash: id.clone(),
            bytes: b64(b"a late overwrite"),
            part: None,
            parts: None,
            tag: None,
                    capability: None,
            push: false,
},
    );
    let out = w.on_frame(&alice.dev_id(), Frame::Getblob { hash: id.clone() });
    assert!(
        matches!(frames(&out, &alice.dev_id())[0], Frame::Blob { bytes: b, .. } if unb64(b).unwrap() == b"ciphertext one")
    );
    // a plaintext-shaped id still has to match its bytes
    let fake = "cd".repeat(32);
    w.on_frame(
        &alice.dev_id(),
        Frame::Blob {
            hash: fake.clone(),
            bytes: b64(b"not those bytes"),
            part: None,
            parts: None,
            tag: None,
                    capability: None,
            push: false,
},
    );
    let out = w.on_frame(&alice.dev_id(), Frame::Getblob { hash: fake });
    assert!(matches!(
        frames(&out, &alice.dev_id())[0],
        Frame::Noblob { .. }
    ));
    // malformed sealed ids are neither stored nor served
    let short = format!("s{}", "ab".repeat(31));
    w.on_frame(
        &alice.dev_id(),
        Frame::Blob {
            hash: short.clone(),
            bytes: b64(b"x"),
            part: None,
            parts: None,
            tag: None,
                    capability: None,
            push: false,
},
    );
    assert!(w
        .on_frame(&alice.dev_id(), Frame::Getblob { hash: short })
        .is_empty());
}

/// No blob drops for age: two blobs put long ago, one touched and one
/// fetched by nobody, both outlive the hourly sweep. A `touch` and a
/// serve still refresh `touched` (last-access stats).
// r[verify blob.keep]
// r[verify blob.touch]
#[test]
fn an_old_unfetched_blob_survives_the_sweep() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let kept = format!("s{}", "01".repeat(32));
    let cold = format!("s{}", "02".repeat(32));
    let served = format!("s{}", "03".repeat(32));
    for id in [&kept, &cold, &served] {
        w.on_frame(
            &alice.dev_id(),
            Frame::Blob {
                hash: id.clone(),
                bytes: b64(b"bytes"),
                part: None,
                parts: None,
                tag: None,
                            capability: None,
                push: false,
},
        );
    }
    // all put two years ago
    w.db.execute("UPDATE vfs_blobs SET touched = 0", [])
        .unwrap();
    assert!(w
        .on_frame(
            &alice.dev_id(),
            Frame::Touch {
                hashes: vec![kept.clone(), "junk".into()],
                tag: None
            }
        )
        .is_empty());
    assert!(!w
        .on_frame(&alice.dev_id(), Frame::Getblob { hash: served.clone() })
        .is_empty());
    let stamp = |w: &World, id: &str| -> i64 {
        w.db.query_row(
            "SELECT touched FROM vfs_blobs WHERE hash = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert!(stamp(&w, &kept) > 0, "touch refreshes the stamp");
    assert!(stamp(&w, &served) > 0, "a serve refreshes the stamp");
    assert_eq!(stamp(&w, &cold), 0);
    w.swept = 0;
    w.tick();
    assert!(w.swept > 0, "the hourly sweep ran");
    for id in [&kept, &cold, &served] {
        assert!(w.vfs_blob(id).is_some(), "{id} kept");
    }
}

/// A sealed blob id made from one byte, for tests.
fn sid(n: u8) -> String {
    format!("s{}", format!("{n:02x}").repeat(32))
}

/// Put `bytes` under `id` from `me`'s device, untagged.
fn put_blob(w: &mut World, me: &Me, id: &str, bytes: &[u8]) -> Vec<Out> {
    w.on_frame(
        &me.dev_id(),
        Frame::Blob {
            hash: id.to_string(),
            bytes: b64(bytes),
            part: None,
            parts: None,
            tag: None,
                    capability: None,
            push: false,
},
    )
}

/// The `deny` a blob put got: (key, hint, used, cap).
fn full_deny(out: &[Out], dev: &str) -> Option<(String, String, u64, u64)> {
    frames(out, dev).into_iter().find_map(|f| match f {
        Frame::Deny {
            key,
            hint,
            used: Some(used),
            cap: Some(cap),
            ..
        } => Some((key.clone(), hint.clone().unwrap_or_default(), *used, *cap)),
        _ => None,
    })
}

/// A put that would pass the account's cap is refused with the limit,
/// what is used and the cap, and nothing already held is deleted.
// r[verify blob.full]
// r[verify blob.keep]
#[test]
fn a_put_past_the_account_cap_is_refused_not_evicted() {
    let (_t, mut w) = host();
    w.set_blob_limits(10, u64::MAX, 0);
    let alice = person(&mut w, "alice");
    assert!(full_deny(&put_blob(&mut w, &alice, &sid(1), b"bytes"), &alice.dev_id()).is_none());
    assert!(full_deny(&put_blob(&mut w, &alice, &sid(2), b"bytes"), &alice.dev_id()).is_none());
    let out = put_blob(&mut w, &alice, &sid(3), b"bytes");
    assert_eq!(
        full_deny(&out, &alice.dev_id()),
        Some((format!("blob:{}", sid(3)), "quota".into(), 10, 10))
    );
    assert!(w.vfs_blob(&sid(1)).is_some(), "nothing evicted");
    assert!(w.vfs_blob(&sid(2)).is_some(), "nothing evicted");
    assert!(w.vfs_blob(&sid(3)).is_none(), "refused put not stored");
    // A put of a blob already held still confirms, full or not.
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Blob {
            hash: sid(1),
            bytes: b64(b"bytes"),
            part: None,
            parts: None,
            tag: Some("t1".into()),
                    capability: None,
            push: false,
},
    );
    assert!(matches!(frames(&out, &alice.dev_id())[..], [Frame::BlobOk { .. }]));
}

/// The unpaid accounts share one pool: a put that would pass it is
/// refused even when the putter is under its own cap.
// r[verify blob.full]
#[test]
fn a_put_past_the_free_pool_is_refused() {
    let (_t, mut w) = host();
    w.set_blob_limits(u64::MAX, 8, 0);
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    assert!(full_deny(&put_blob(&mut w, &alice, &sid(1), b"bytes"), &alice.dev_id()).is_none());
    let out = put_blob(&mut w, &bob, &sid(2), b"bytes");
    assert_eq!(
        full_deny(&out, &bob.dev_id()),
        Some((format!("blob:{}", sid(2)), "pool".into(), 5, 8))
    );
    assert!(w.vfs_blob(&sid(1)).is_some());
}

/// Under the disk floor every new blob put is refused, so blobs never
/// fill the disk the logs and the WAL write to.
// r[verify blob.disk-floor]
#[test]
fn a_put_under_the_disk_floor_is_refused() {
    let (_t, mut w) = host();
    w.set_blob_limits(u64::MAX, u64::MAX, 18);
    // Alice arrives first: roster ops also stop near the floor (C2).
    let alice = person(&mut w, "alice");
    w.set_disk_probe(Box::new(|| Some((100, 20))));
    // 20 free less 5 bytes leaves 15, under the floor of 18
    let out = put_blob(&mut w, &alice, &sid(1), b"bytes");
    assert_eq!(
        full_deny(&out, &alice.dev_id()),
        Some((format!("blob:{}", sid(1)), "disk".into(), 80, 82))
    );
    assert!(w.vfs_blob(&sid(1)).is_none());
    w.set_disk_probe(Box::new(|| Some((100, 30))));
    assert!(full_deny(&put_blob(&mut w, &alice, &sid(1), b"bytes"), &alice.dev_id()).is_none());
    assert!(w.vfs_blob(&sid(1)).is_some());
}

/// The caps: 1 GiB free and 250 GiB paid with billing on, `--blob-cap`
/// for everyone with it off.
// r[verify blob.cap]
#[test]
fn account_caps_follow_billing() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    assert_eq!(billing::FREE_BLOB_BYTES, 1 << 30);
    assert_eq!(w.blob_cap_of(&alice.id()), billing::SELF_HOST_BLOB_BYTES);
    w.set_blob_limits(123, u64::MAX, 0);
    assert_eq!(w.blob_cap_of(&alice.id()), 123);
    w.set_billing(true);
    assert_eq!(w.blob_cap_of(&alice.id()), billing::FREE_BLOB_BYTES);
    w.set_paid(&alice.id(), true, "", "");
    assert_eq!(w.blob_cap_of(&alice.id()), billing::PAID_BLOB_BYTES);
}

/// The monthly put count runs by calendar month: an account locked out
/// past its grace window can put again once the month turns, though no
/// put was accepted in between (the count used to reset only inside an
/// accepted put, which the lockout never let happen).
// r[verify blob.puts.month]
#[test]
fn the_put_count_resets_with_the_calendar_month() {
    let (_t, mut w) = host();
    w.set_billing(true);
    let alice = person(&mut w, "alice");
    let now = now_ms();
    let past_grace = now - billing::GRACE_MS - 1;
    let over = |month: String, over_at: i64| Usage {
        bytes: 0,
        puts: billing::FREE_PUTS_PER_MONTH + 1,
        month,
        over_at,
    };
    // This month, past the count and past the grace window: refused.
    w.usage.insert(alice.id(), over(month_of(now), past_grace));
    let (_, hint, used, cap) = full_deny(&put_blob(&mut w, &alice, &sid(1), b"bytes"), &alice.dev_id()).expect("refused");
    assert_eq!((hint.as_str(), used, cap), ("puts", billing::FREE_PUTS_PER_MONTH + 1, billing::FREE_PUTS_PER_MONTH));
    // Inside the grace window the same count still puts.
    w.usage.insert(alice.id(), over(month_of(now), now - 1000));
    assert!(full_deny(&put_blob(&mut w, &alice, &sid(2), b"bytes"), &alice.dev_id()).is_none());
    // The same lockout stamped in an earlier month: the month turned,
    // so the count is zero and the put lands.
    w.usage.insert(alice.id(), over("2000-01".into(), past_grace));
    assert!(full_deny(&put_blob(&mut w, &alice, &sid(3), b"bytes"), &alice.dev_id()).is_none());
    assert!(w.vfs_blob(&sid(3)).is_some());
    let u = &w.usage[&alice.id()];
    assert_eq!((u.puts, u.month.clone(), u.over_at), (1, month_of(now), 0));
    // Deleting a blob does not undo a put.
    w.on_frame(&alice.dev_id(), Frame::DelBlobs { hashes: vec![sid(3)], tag: "d".into() });
    assert_eq!(w.usage[&alice.id()].puts, 1);
}

/// An unpaid account over its own cap (a lapsed paid plan, or a lower
/// cap) counts only its cap toward the shared pool, so other persons
/// still put; that account itself puts nothing new until it is under.
// r[verify blob.pool.lapsed]
#[test]
fn bytes_past_an_accounts_own_cap_stay_out_of_the_pool() {
    let (_t, mut w) = host();
    w.set_blob_limits(100, u64::MAX, 0);
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    put_blob(&mut w, &alice, &sid(1), &[1u8; 50]);
    // The cap drops under what Alice holds: she is 40 over a cap of 10.
    w.set_blob_limits(10, 20, 0);
    assert_eq!(w.vfs_free_bytes(), 10, "only her cap counts");
    assert!(full_deny(&put_blob(&mut w, &bob, &sid(2), b"bytes"), &bob.dev_id()).is_none(), "bob still puts");
    let out = put_blob(&mut w, &alice, &sid(3), b"x");
    assert_eq!(full_deny(&out, &alice.dev_id()).map(|d| d.1), Some("quota".into()));
    assert!(w.vfs_blob(&sid(1)).is_some(), "nothing deleted");
    // Under her cap again, she counts in full and puts again.
    w.on_frame(&alice.dev_id(), Frame::DelBlobs { hashes: vec![sid(1)], tag: "d".into() });
    assert!(full_deny(&put_blob(&mut w, &alice, &sid(3), b"x"), &alice.dev_id()).is_none());
    assert_eq!(w.vfs_free_bytes(), 6);

    // The lapse itself: a paid account's bytes sit outside the pool;
    // once unpaid, only its free cap's worth counts.
    let (_t, mut w) = host();
    w.set_billing(true);
    let carol = person(&mut w, "carol");
    w.set_paid(&carol.id(), true, "", "");
    let big = billing::FREE_BLOB_BYTES * 3;
    w.vfs_bytes.insert(carol.id(), big);
    w.vfs_total += big;
    w.recheck_over(&carol.id());
    assert_eq!(w.vfs_free_bytes(), 0, "paid: outside the pool");
    w.set_paid(&carol.id(), false, "", "");
    assert_eq!(w.vfs_free_bytes(), billing::FREE_BLOB_BYTES, "lapsed: her free cap counts");
}

/// `listblobs` lists only the asker's own blobs; `delblobs` deletes
/// only those, frees their bytes, and makes room for a new put.
// r[verify blob.list]
// r[verify blob.delete]
#[test]
fn an_account_lists_and_deletes_only_its_own_blobs() {
    let (_t, mut w) = host();
    w.set_blob_limits(10, u64::MAX, 0);
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    put_blob(&mut w, &alice, &sid(1), b"bytes");
    put_blob(&mut w, &alice, &sid(2), b"byte");
    put_blob(&mut w, &bob, &sid(3), b"bob's");
    let out = w.on_frame(&alice.dev_id(), Frame::ListBlobs { tag: "l".into() });
    let Frame::BlobsOf { tag, used, cap, rows, more } = frames(&out, &alice.dev_id())[0] else {
        panic!("no blobsof");
    };
    assert_eq!((tag.as_str(), *used, *cap, *more), ("l", 9, 10, false));
    let ids: Vec<(&str, u64)> = rows.iter().map(|r| (r.0.as_str(), r.1)).collect();
    assert_eq!(ids, vec![(sid(1).as_str(), 5), (sid(2).as_str(), 4)], "biggest first, own only");
    // Bob can't delete Alice's blob.
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::DelBlobs {
            hashes: vec![sid(1)],
            tag: "d".into(),
        },
    );
    assert!(matches!(frames(&out, &bob.dev_id())[0], Frame::DelBlobsOk { n: 0, used: 5, .. }));
    assert!(w.vfs_blob(&sid(1)).is_some());
    assert!(full_deny(&put_blob(&mut w, &alice, &sid(4), b"bytes"), &alice.dev_id()).is_some());
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::DelBlobs {
            hashes: vec![sid(1), sid(3), "junk".into()],
            tag: "d".into(),
        },
    );
    assert!(matches!(frames(&out, &alice.dev_id())[0], Frame::DelBlobsOk { n: 1, used: 4, .. }));
    assert!(w.vfs_blob(&sid(1)).is_none());
    assert!(w.vfs_blob(&sid(3)).is_some(), "bob's blob stays");
    assert!(full_deny(&put_blob(&mut w, &alice, &sid(4), b"bytes"), &alice.dev_id()).is_none());
}

/// One `touch` stamps its blobs in the order sent, each later than the
/// one before, and a later touch stamps later still.
// r[verify blob.touch.order]
#[test]
fn touch_stamps_follow_the_order_sent() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    for n in 1..=3 {
        put_blob(&mut w, &alice, &sid(n), b"bytes");
    }
    let stamp = |w: &World, id: &str| -> i64 {
        w.db.query_row("SELECT touched FROM vfs_blobs WHERE hash = ?1", [id], |r| r.get(0))
            .unwrap()
    };
    let touch = |w: &mut World, ids: Vec<String>| {
        w.on_frame(&alice.dev_id(), Frame::Touch { hashes: ids, tag: None });
    };
    touch(&mut w, vec![sid(1), sid(2), sid(3)]);
    assert!(stamp(&w, &sid(1)) < stamp(&w, &sid(2)));
    assert!(stamp(&w, &sid(2)) < stamp(&w, &sid(3)));
    touch(&mut w, vec![sid(3), sid(1)]);
    assert!(stamp(&w, &sid(2)) < stamp(&w, &sid(3)));
    assert!(stamp(&w, &sid(3)) < stamp(&w, &sid(1)));
}

// r[verify chan.object]
#[test]
fn hello_says_v11() {
    let (_t, w) = host();
    assert!(matches!(w.hello(), Frame::Hi { v: 11, .. }));
}

// ── protocol v5: correlation, idempotency, watermarks ──────────────

/// A relink replay is answered, never punished: the same op again is
/// a `rosterok` (dedup'd before the seq check or the rate window can
/// see it), and a refused op's `deny` names the seq it refused and the
/// head seq it was weighed at, so a signer whose op was shadowed
/// learns where to rebuild.
// r[verify wire.replay-safe]
// r[verify wire.answered]
#[test]
fn replayed_ops_reanswer_and_denies_carry_seqs() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (pg, _k) = page(&mut w, &alice);
    let op = pg
        .next(now(), Body::Wipe { before: 0 })
        .sign(alice.signer(), &alice.dev);
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Roster {
            id: pg.id.clone(),
            ops: vec![op.clone()],
            more: None,
            missing: None,
            wipe: None,
            capability: None,
            push: false,
        },
    );
    assert!(
        frames(&out, &alice.dev_id())
            .iter()
            .any(|f| matches!(f, Frame::RosterOk { seq: 1, .. })),
        "{out:?}"
    );
    // The relink replay: same op, same answer, not a 'rate' and not a
    // 'not the next op'.
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Roster {
            id: pg.id.clone(),
            ops: vec![op.clone()],
            more: None,
            missing: None,
            wipe: None,
            capability: None,
            push: false,
        },
    );
    assert!(
        frames(&out, &alice.dev_id())
            .iter()
            .any(|f| matches!(f, Frame::RosterOk { seq: 1, .. })),
        "{out:?}"
    );
    assert!(denied(&out, &alice.dev_id()).is_none());
    // A second device's op takes the same seq, the shadowed op denies
    // 'not the next op' naming its own seq and the roster's head, so
    // the signer catches up to `at` and rebuilds.
    let rival = pg
        .next(now(), Body::Delete {})
        .sign(alice.signer(), &alice.dev);
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Roster {
            id: pg.id.clone(),
            ops: vec![rival.clone()],
            more: None,
            missing: None,
            wipe: None,
            capability: None,
            push: false,
        },
    );
    match frames(&out, &alice.dev_id())
        .iter()
        .find(|f| matches!(f, Frame::Deny { .. }))
    {
        Some(Frame::Deny { hint, seq, at, .. }) => {
            assert_eq!(hint.as_deref(), Some("not the next op"));
            assert_eq!((*seq, *at), (Some(1), Some(1)));
        }
        f => panic!("{f:?}"),
    }
}

/// Tagged queries pair by identity: `lookup`/`account` echo their tag,
/// and `handles`/`names` answers carry the roster seq each record was
/// weighed at. The read watermark the client waits its copy up to.
// r[verify wire.read-watermark]
// r[verify wire.answered]
#[test]
fn tagged_queries_echo_and_reads_carry_watermarks() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    w.on_frame(
        &alice.dev_id(),
        Frame::Handle {
            rec: Handle::sign("alice", &alice.id(), 1, false, &alice.dev, alice.ro.seq()),
        },
    );
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Lookup {
            handles: vec!["alice".into()],
            persons: vec![alice.id()],
            tag: Some("t1".into()),
        },
    );
    match frames(&out, &bob.dev_id())[0] {
        Frame::Handles {
            tag, rseqs, recs, ..
        } => {
            assert_eq!(tag.as_deref(), Some("t1"));
            assert_eq!(rseqs[&alice.id()], alice.ro.seq());
            assert_eq!(recs.len(), 1);
        }
        f => panic!("{f:?}"),
    }
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Account {
            since: 0,
            tag: Some("acc".into()),
        },
    );
    assert!(frames(&out, &alice.dev_id())
        .iter()
        .any(|f| matches!(f, Frame::Balance { tag: Some(t), .. } if t == "acc")));
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::GetNames {
            person: alice.id(),
            tag: Some("nm".into()),
        },
    );
    match frames(&out, &bob.dev_id())[0] {
        Frame::Names { rseq, tag, .. } => {
            assert_eq!(*rseq, alice.ro.seq());
            assert_eq!(tag.as_deref(), Some("nm"));
        }
        f => panic!("{f:?}"),
    }
}

/// A replayed claim/publish answers 'stale' naming what the host
/// stored. A 'stale' whose `person`/`seq` is the asker's own record
/// is a relink replay of a write that already landed; another's means
/// it is genuinely held.
// r[verify wire.answered]
#[test]
fn stale_answers_name_the_stored_record() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (pg, _k) = page(&mut w, &alice);
    let rec = Handle::sign("alice", &alice.id(), 1, false, &alice.dev, alice.ro.seq());
    w.on_frame(&alice.dev_id(), Frame::Handle { rec: rec.clone() });
    // The relink replay: stale, and `person` says the stored record is ours.
    let out = w.on_frame(&alice.dev_id(), Frame::Handle { rec });
    match frames(&out, &alice.dev_id()).iter().find_map(|f| match f {
        Frame::HandleOk {
            ok, why, person, ..
        } => Some((*ok, why.clone(), person.clone())),
        _ => None,
    }) {
        Some((false, Some(w), Some(p))) => {
            assert_eq!((w.as_str(), p), ("stale".into(), alice.id()))
        }
        other => panic!("{other:?}"),
    }
    // The record cooldown is per link across handle and name frames,
    // cool it before the publish (replays themselves are stale-checked
    // before the cooldown, which is what the two asserts above prove).
    std::thread::sleep(RECORD_COOLDOWN);
    let name = Name::sign(&alice.id(), "garden", &pg.id, 1, &alice.dev, alice.ro.seq());
    w.on_frame(&alice.dev_id(), Frame::Name { rec: name.clone(), capability: None, push: false });
    // The replay answers 'stale' with the stored seq, the publisher's
    // own rec at seq 1 landed.
    let out = w.on_frame(&alice.dev_id(), Frame::Name { rec: name, capability: None, push: false });
    match frames(&out, &alice.dev_id()).iter().find_map(|f| match f {
        Frame::NameOk { ok, why, seq, .. } => Some((*ok, why.clone(), *seq)),
        _ => None,
    }) {
        Some((false, Some(w), Some(s))) => assert_eq!((w.as_str(), s), ("stale".into(), 1)),
        other => panic!("{other:?}"),
    }
}

/// A tagged post is acked with its stamp and dedup'd by tag: the relink
/// replay answers the same `postok` again and delivers nothing twice.
/// A tagged blob put answers `blobok`. First put wins, so a replay
/// re-answers; a tagged `touch` answers `touchok`.
// r[verify wire.replay-safe]
// r[verify wire.answered]
#[test]
fn tagged_puts_ack_and_dedup() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    w.on_frame(&alice.dev_id(), Frame::Inbox { since: 0 });
    let post = || Frame::Post {
        post: Post {
            to: alice.id(),
            body: "sealed".into(),
            from: None,
            at: None,
            person: None,
            id: None,
        },
        tag: Some("p1".into()),
    };
    let out = w.on_frame(&bob.dev_id(), post());
    let at = match frames(&out, &bob.dev_id()).iter().find_map(|f| match f {
        Frame::PostOk { at, tag, .. } if tag == "p1" => Some(*at),
        _ => None,
    }) {
        Some(at) => at,
        _ => panic!("no postok: {out:?}"),
    };
    assert_eq!(
        frames(&out, &alice.dev_id()).len(),
        1,
        "the live inbox got it"
    );
    // The relink replay: the same stamp, no second delivery.
    let out = w.on_frame(&bob.dev_id(), post());
    assert!(matches!(
        frames(&out, &bob.dev_id()).iter().find(|f| matches!(f, Frame::PostOk { tag, .. } if tag == "p1")),
        Some(Frame::PostOk { at: a, .. }) if *a == at
    ));
    assert!(frames(&out, &alice.dev_id()).is_empty());
    let out = w.on_frame(&alice.dev_id(), Frame::Inbox { since: 0 });
    assert!(matches!(frames(&out, &alice.dev_id())[0], Frame::Posts { posts } if posts.len() == 1));

    let bytes = b"ack me".to_vec();
    let hash = blake3::hash(&bytes).to_hex().to_string();
    let put = || Frame::Blob {
        hash: hash.clone(),
        bytes: b64(&bytes),
        part: None,
        parts: None,
        tag: Some("b1".into()),
            capability: None,
        push: false,
};
    for _ in 0..2 {
        let out = w.on_frame(&alice.dev_id(), put());
        assert!(
            frames(&out, &alice.dev_id())
                .iter()
                .any(|f| matches!(f, Frame::BlobOk { hash: h } if h == &hash)),
            "{out:?}"
        );
    }
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Touch {
            hashes: vec![hash],
            tag: Some("t9".into()),
        },
    );
    assert!(matches!(frames(&out, &alice.dev_id())[0], Frame::TouchOk { tag } if tag == "t9"));
}

/// A `blob` put split across `part`/`parts` frames joins and stores,
/// and a tail without a head stores nothing. r[verify blob.parts]
#[test]
fn parted_blob_puts_join_in_order() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bytes = b"hello parts".to_vec();
    let hash = blake3::hash(&bytes).to_hex().to_string();
    let enc = b64(&bytes);
    let (a, b) = enc.split_at(4);
    w.on_frame(
        &alice.dev_id(),
        Frame::Blob {
            hash: hash.clone(),
            bytes: a.to_string(),
            part: Some(0),
            parts: Some(2),
            tag: None,
                    capability: None,
            push: false,
},
    );
    w.on_frame(
        &alice.dev_id(),
        Frame::Blob {
            hash: hash.clone(),
            bytes: b.to_string(),
            part: Some(1),
            parts: Some(2),
            tag: None,
                    capability: None,
            push: false,
},
    );
    let out = w.on_frame(&alice.dev_id(), Frame::Getblob { hash: hash.clone() });
    assert!(
        matches!(frames(&out, &alice.dev_id())[0], Frame::Blob { bytes: b, .. } if unb64(b).unwrap() == bytes)
    );
    // a tail whose head never arrived stores nothing
    let h2 = blake3::hash(b"other bytes").to_hex().to_string();
    w.on_frame(
        &alice.dev_id(),
        Frame::Blob {
            hash: h2.clone(),
            bytes: "zz".into(),
            part: Some(1),
            parts: Some(2),
            tag: None,
                    capability: None,
            push: false,
},
    );
    let out = w.on_frame(&alice.dev_id(), Frame::Getblob { hash: h2 });
    assert!(matches!(
        frames(&out, &alice.dev_id())[0],
        Frame::Noblob { .. }
    ));
}

/// A blob too big for one frame serves as `part`/`parts` `blob` frames
/// whose `bytes` concatenate into the same payload. r[verify blob.parts]
#[test]
fn a_blob_over_the_frame_budget_serves_in_parts() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bytes = vec![7u8; 12 * 1024 * 1024];
    let hash = blake3::hash(&bytes).to_hex().to_string();
    w.on_frame(
        &alice.dev_id(),
        Frame::Blob {
            hash: hash.clone(),
            bytes: b64(&bytes),
            part: None,
            parts: None,
            tag: None,
                    capability: None,
            push: false,
},
    );
    let out = w.on_frame(&alice.dev_id(), Frame::Getblob { hash: hash.clone() });
    let fs = frames(&out, &alice.dev_id());
    assert!(fs.len() > 1, "a 12 MiB blob splits");
    let mut got = String::new();
    let mut n = 0u32;
    for f in &fs {
        match f {
            Frame::Blob {
                hash: h,
                bytes: b,
                part,
                parts,
                ..
            } => {
                assert_eq!(h, &hash);
                assert_eq!(*parts, Some(fs.len() as u32));
                assert_eq!(part.unwrap(), n);
                n += 1;
                got.push_str(b);
            }
            _ => panic!("unexpected frame {f:?}"),
        }
    }
    assert_eq!(unb64(&got).unwrap(), bytes);
}

/// Storage bills to the person, so every device draws on one quota.
#[test]
fn blob_storage_bills_the_person() {
    let (_t, mut w) = host();
    w.set_billing(true);
    let alice = person(&mut w, "alice");
    let bytes = b"a person's blob".to_vec();
    let hash = blake3::hash(&bytes).to_hex().to_string();
    w.on_frame(
        &alice.dev_id(),
        Frame::Blob {
            hash,
            bytes: b64(&bytes),
            part: None,
            parts: None,
            tag: None,
            capability: None,
            push: false,
        },
    );
    assert_eq!(
        w.usage.get(&alice.id()).map(|u| u.bytes),
        Some(bytes.len() as u64)
    );
    assert!(!w.usage.contains_key(&alice.dev_id()));
}

#[test]
fn max_frame_matches_net() {
    assert_eq!(MAX_FRAME, 16 * 1024 * 1024);
}

#[test]
fn only_its_person_creates_an_index_page() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let mallory = person(&mut w, "mallory");
    let ix = alice.ro.index().unwrap().to_string();
    let page_at = |me: &Me, w: &World, id: &str| {
        let k = PageKey::mint(0).key;
        let to = [Recipient::member(&Principal::Person(me.id()), &w.rosters).unwrap()];
        let key = make_epoch(id, 0, &k, None, &to, &History::default(), false).unwrap();
        Draft::genesis(
            id,
            now(),
            Body::Page {
                admin: me.id(),
                key,
            },
        )
        .sign(me.signer(), &me.dev)
    };
    let op = page_at(&mallory, &w, &ix);
    let out = w.on_frame(
        &mallory.dev_id(),
        Frame::Roster {
            id: ix.clone(),
            ops: vec![op],
            more: None,
            missing: None,
            wipe: None,
            capability: None,
            push: false,
        },
    );
    assert_eq!(
        denied(&out, &mallory.dev_id()).as_deref(),
        Some("reserved for another person's index")
    );
    let op = page_at(&alice, &w, &ix);
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Roster {
            id: ix.clone(),
            ops: vec![op],
            more: None,
            missing: None,
            wipe: None,
            capability: None,
            push: false,
        },
    );
    assert!(denied(&out, &alice.dev_id()).is_none(), "{out:?}");
}

/// A device with no person reads through a bearer link: the link signs
/// the page for that device; a forged or revoked proof reads nothing.
#[test]
fn a_link_reads_for_a_device_without_a_person() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (mut pg, k) = page(&mut w, &alice);
    put(&mut w, &alice, &pg, &k, b"for link holders");
    let link = IdentityKey::generate();
    let lto = Recipient::member(&Principal::Link(link.device_id()), &w.rosters).unwrap();
    let op = pg
        .next(
            now(),
            Body::AddLink {
                link: link.device_id(),
                role: Some(Role::Read),
                exp: 0,
                uses: 0,
                wrap: wrap_for(&pg.id, 0, &lto, &k).unwrap(),
                bot: false,
            },
        )
        .sign(alice.signer(), &alice.dev);
    send(&mut w, &alice.dev_id(), &mut pg, op).unwrap();
    let anon = IdentityKey::generate().device_id();
    w.on_hi(&anon, who("anon"));
    let proof = |signer: &IdentityKey, dev: &str| LinkProof {
        link: link.device_id(),
        sig: b64(&signer.sign(&link_sub_bytes(&pg.id, dev)).to_bytes()),
    };
    // A proof signed by someone else, or for another device, reads nothing.
    let forged = proof(&IdentityKey::generate(), &anon);
    let out = w.on_frame(
        &anon,
        Frame::Sub {
            key: pg.id.clone(),
            tip: String::new(),
            link: Some(forged),
        },
    );
    assert_eq!(denied(&out, &anon).as_deref(), Some("read"));
    let other = IdentityKey::generate().device_id();
    let out = w.on_frame(
        &anon,
        Frame::Sub {
            key: pg.id.clone(),
            tip: String::new(),
            link: Some(proof(&link, &other)),
        },
    );
    assert!(
        opened(&out, &anon, &pg.id, &k, 0).is_empty(),
        "a proof for another device reads nothing"
    );
    let out = w.on_frame(
        &anon,
        Frame::Sub {
            key: pg.id.clone(),
            tip: String::new(),
            link: Some(proof(&link, &anon)),
        },
    );
    assert_eq!(
        opened(&out, &anon, &pg.id, &k, 0),
        vec![b"for link holders".to_vec()]
    );
    // Revoked: the link leaves the roster, its sub goes quiet.
    let keys = secrets_via(
        &pg,
        &Principal::Person(alice.id()).slot(),
        &box_opener(&alice.boxes()),
    )
    .unwrap();
    let to = [Recipient::member(&Principal::Person(alice.id()), &w.rosters).unwrap()];
    let rot = make_epoch(
        &pg.id,
        1,
        &PageKey::mint(0).key,
        None,
        &to,
        &history_of(&keys),
        false,
    )
    .unwrap();
    let op = pg
        .next(
            now(),
            Body::RemoveLink {
                link: link.device_id(),
                rotate: Some(rot),
            },
        )
        .sign(alice.signer(), &alice.dev);
    send(&mut w, &alice.dev_id(), &mut pg, op).unwrap();
    assert!(!w.can_read(&anon, &pg.id));
}

// ── the ledger ─────────────────────────────────────────────────────

fn tx_ok(out: &[Out], id: &str) -> Option<(bool, Option<String>, Option<u64>)> {
    frames(out, id).iter().find_map(|f| match f {
        Frame::TxOk { ok, why, seq, .. } => Some((*ok, why.clone(), *seq)),
        _ => None,
    })
}

fn balance_of(out: &[Out], id: &str) -> Option<(i64, u64)> {
    frames(out, id).iter().find_map(|f| match f {
        Frame::Balance { posted, held, .. } => Some((*posted, *held)),
        _ => None,
    })
}

fn txs_of(out: &[Out], id: &str) -> Vec<literate_ledger::Entry> {
    frames(out, id)
        .iter()
        .flat_map(|f| match f {
            Frame::Txs { recs, .. } => recs.clone(),
            _ => vec![],
        })
        .collect()
}

fn tid(n: u8) -> String {
    format!("{n:02x}").repeat(16)
}

fn signed(
    me: &Me,
    id: &str,
    kind: literate_ledger::Kind,
    from: &str,
    to: &str,
    amount: u64,
    hold: &str,
    timeout: u64,
) -> Tx {
    Tx::sign(
        id,
        kind,
        from,
        to,
        amount,
        hold,
        timeout,
        "for the cat drawing",
        &me.id(),
        &me.dev,
        me.ro.seq(),
    )
}

/// Jacks enter by the operator's mint, move by signed transactions,
/// and each person hears only the entries that name them.
#[test]
fn jacks_move_between_persons_and_the_keeper_mints() {
    // r[verify ledger.scope]
    // r[verify ledger.idempotent]
    use literate_ledger::Kind::Pay;
    let (_t, mut w) = host();
    w.boot();
    w.set_welcome(0);
    let alice = person(&mut w, "alice");
    let bot = person(&mut w, "bot");
    let pay = |id: &str, n: u64| signed(&alice, id, Pay, &alice.id(), &bot.id(), n, "", 0);
    // Nothing to spend yet.
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Tx {
            rec: pay(&tid(1), 3),
        },
    );
    assert_eq!(
        tx_ok(&out, &alice.dev_id()),
        Some((false, Some("insufficient jacks".into()), None))
    );
    // The bot listens to its account; the operator mints for alice.
    let out = w.on_frame(
        &bot.dev_id(),
        Frame::Account {
            since: 0,
            tag: None,
        },
    );
    assert_eq!(balance_of(&out, &bot.dev_id()), Some((0, 0)));
    assert!(txs_of(&out, &bot.dev_id()).is_empty());
    let minted = w.mint(&alice.id(), 10, "welcome").unwrap();
    assert_eq!((minted.seq, minted.tx.from.as_str()), (1, w.person()));
    assert_eq!(w.mint("nobody", 1, ""), Err("unknown person".into()));
    assert_eq!(w.balance(w.person()).posted, -10);
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Tx {
            rec: pay(&tid(1), 3),
        },
    );
    assert_eq!(tx_ok(&out, &alice.dev_id()), Some((true, None, Some(2))));
    // The bot's listening device heard it live; alice's never asked.
    let heard = txs_of(&out, &bot.dev_id());
    assert_eq!(heard.len(), 1);
    assert_eq!(
        (heard[0].seq, heard[0].tx.amount, heard[0].tx.memo.as_str()),
        (2, 3, "for the cat drawing")
    );
    assert!(txs_of(&out, &alice.dev_id()).is_empty());
    // A retry is the same transaction: the first stamp, nothing moves,
    // nobody is told twice.
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Tx {
            rec: pay(&tid(1), 3),
        },
    );
    assert_eq!(tx_ok(&out, &alice.dev_id()), Some((true, None, Some(2))));
    assert!(txs_of(&out, &bot.dev_id()).is_empty());
    // Forged, a stranger's link, an unknown payee.
    let mut forged = pay(&tid(2), 1);
    forged.amount = 7;
    let out = w.on_frame(&alice.dev_id(), Frame::Tx { rec: forged });
    assert_eq!(
        tx_ok(&out, &alice.dev_id()).and_then(|o| o.1).as_deref(),
        Some("bad signature")
    );
    let out = w.on_frame(
        &bot.dev_id(),
        Frame::Tx {
            rec: pay(&tid(2), 1),
        },
    );
    assert_eq!(
        tx_ok(&out, &bot.dev_id()).and_then(|o| o.1).as_deref(),
        Some("not your record")
    );
    let nobody = IdentityKey::generate().device_id();
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Tx {
            rec: signed(&alice, &tid(3), Pay, &alice.id(), &nobody, 1, "", 0),
        },
    );
    assert_eq!(
        tx_ok(&out, &alice.dev_id()).and_then(|o| o.1).as_deref(),
        Some("unknown person")
    );
    // Each person sees their own balance and only the entries naming them.
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Account {
            since: 0,
            tag: None,
        },
    );
    assert_eq!(balance_of(&out, &alice.dev_id()), Some((7, 0)));
    assert_eq!(
        txs_of(&out, &alice.dev_id())
            .iter()
            .map(|e| e.seq)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
    let out = w.on_frame(
        &bot.dev_id(),
        Frame::Account {
            since: 1,
            tag: None,
        },
    );
    assert_eq!(balance_of(&out, &bot.dev_id()), Some((3, 0)));
    assert_eq!(
        txs_of(&out, &bot.dev_id())
            .iter()
            .map(|e| e.seq)
            .collect::<Vec<_>>(),
        vec![2]
    );
    // A device with no person has no account.
    let anon = IdentityKey::generate().device_id();
    w.on_hi(&anon, who("anon"));
    let out = w.on_frame(
        &anon,
        Frame::Account {
            since: 0,
            tag: None,
        },
    );
    assert_eq!(denied(&out, &anon).as_deref(), Some("no person"));
    // A mint reaches a listening device on the next tick.
    w.mint(&bot.id(), 1, "tip").unwrap();
    let out = w.tick();
    assert_eq!(
        txs_of(&out, &bot.dev_id())
            .iter()
            .map(|e| e.tx.amount)
            .collect::<Vec<_>>(),
        vec![1]
    );
}

/// A hold waits in escrow for the payer's post; the keeper voids one
/// whose timeout passed; a restart replays the whole book.
#[test]
fn a_hold_waits_for_the_payer_and_times_out() {
    // r[verify ledger.hold]
    // r[verify ledger.replay]
    use literate_ledger::Kind::{Hold, Post, Void};
    let (t, mut w) = host();
    w.boot();
    w.set_welcome(0);
    let alice = person(&mut w, "alice");
    let bot = person(&mut w, "bot");
    w.mint(&alice.id(), 10, "").unwrap();
    w.on_frame(
        &bot.dev_id(),
        Frame::Account {
            since: 0,
            tag: None,
        },
    );
    w.on_frame(
        &alice.dev_id(),
        Frame::Account {
            since: 0,
            tag: None,
        },
    );
    let hold =
        |id: &str, n: u64, secs: u64| signed(&alice, id, Hold, &alice.id(), &bot.id(), n, "", secs);
    // The hold reserves: the bot hears it, alice's available drops.
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Tx {
            rec: hold(&tid(1), 6, 60),
        },
    );
    assert_eq!(tx_ok(&out, &alice.dev_id()).map(|o| o.0), Some(true));
    assert_eq!(txs_of(&out, &bot.dev_id())[0].tx.kind, Hold);
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Account {
            since: 99,
            tag: None,
        },
    );
    assert_eq!(balance_of(&out, &alice.dev_id()), Some((10, 6)));
    // The payer posts five: the bot has five, the sixth returns.
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Tx {
            rec: signed(&alice, &tid(2), Post, &alice.id(), &bot.id(), 5, &tid(1), 0),
        },
    );
    assert_eq!(tx_ok(&out, &alice.dev_id()).map(|o| o.0), Some(true));
    assert_eq!(
        balance_of(
            &w.on_frame(
                &alice.dev_id(),
                Frame::Account {
                    since: 99,
                    tag: None
                }
            ),
            &alice.dev_id()
        ),
        Some((5, 0))
    );
    assert_eq!(
        balance_of(
            &w.on_frame(
                &bot.dev_id(),
                Frame::Account {
                    since: 99,
                    tag: None
                }
            ),
            &bot.dev_id()
        ),
        Some((5, 0))
    );
    // The bot can't post a hold to itself.
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Tx {
            rec: hold(&tid(3), 2, 60),
        },
    );
    assert_eq!(tx_ok(&out, &alice.dev_id()).map(|o| o.0), Some(true));
    let out = w.on_frame(
        &bot.dev_id(),
        Frame::Tx {
            rec: signed(&bot, &tid(4), Post, &alice.id(), &bot.id(), 2, &tid(3), 0),
        },
    );
    assert_eq!(
        tx_ok(&out, &bot.dev_id()).and_then(|o| o.1).as_deref(),
        Some("not the payer")
    );
    // But it may refund it, and then the hold is settled for good.
    let out = w.on_frame(
        &bot.dev_id(),
        Frame::Tx {
            rec: signed(&bot, &tid(5), Void, &alice.id(), &bot.id(), 0, &tid(3), 0),
        },
    );
    assert_eq!(tx_ok(&out, &bot.dev_id()).map(|o| o.0), Some(true));
    assert_eq!(txs_of(&out, &alice.dev_id())[0].tx.kind, Void);
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Tx {
            rec: signed(&alice, &tid(6), Post, &alice.id(), &bot.id(), 1, &tid(3), 0),
        },
    );
    assert_eq!(
        tx_ok(&out, &alice.dev_id()).and_then(|o| o.1).as_deref(),
        Some("settled")
    );
    // A hold the payer forgets: the keeper voids it once its minute is up.
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Tx {
            rec: hold(&tid(7), 2, 60),
        },
    );
    assert_eq!(tx_ok(&out, &alice.dev_id()).map(|o| o.0), Some(true));
    let now = now_ms();
    assert!(w.sweep_ledger(now + 59_000).is_empty());
    assert_eq!(
        balance_of(
            &w.on_frame(
                &alice.dev_id(),
                Frame::Account {
                    since: 99,
                    tag: None
                }
            ),
            &alice.dev_id()
        ),
        Some((5, 2))
    );
    let out = w.sweep_ledger(now + 61_000);
    let heard = txs_of(&out, &bot.dev_id());
    assert_eq!(
        (
            heard[0].tx.kind,
            heard[0].tx.hold.as_str(),
            heard[0].tx.person.as_str()
        ),
        (Void, tid(7).as_str(), "")
    );
    assert_eq!(txs_of(&out, &alice.dev_id()).len(), 1);
    assert_eq!(
        balance_of(
            &w.on_frame(
                &alice.dev_id(),
                Frame::Account {
                    since: 99,
                    tag: None
                }
            ),
            &alice.dev_id()
        ),
        Some((5, 0))
    );
    assert!(w.sweep_ledger(now + 62_000).is_empty());
    // A restart replays the book: same balances, same seq, same entries.
    let seq = w.book.seq();
    drop(w);
    let mut w = World::open(t.path(), "keeper").unwrap();
    w.boot();
    assert_eq!(w.book.seq(), seq);
    assert_eq!(
        w.balance(&alice.id()),
        literate_ledger::Balance { posted: 5, held: 0 }
    );
    assert_eq!(w.balance(&bot.id()).posted, 5);
    assert_eq!(w.balance(w.person()).posted, -10);
    w.on_hi(&alice.dev_id(), who("alice"));
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Account {
            since: 0,
            tag: None,
        },
    );
    assert_eq!(txs_of(&out, &alice.dev_id()).len(), seq as usize);
    // A row rewritten behind the keeper's back freezes the ledger at open.
    drop(w);
    {
        let db = Connection::open(t.path().join("keeper.db")).unwrap();
        db.execute(
            "UPDATE ledger SET tx = replace(tx, '\"amount\":6', '\"amount\":60') WHERE seq = 2",
            [],
        )
        .unwrap();
    }
    let mut w = World::open(t.path(), "keeper").unwrap();
    w.boot();
    assert_eq!(
        w.balance(&alice.id()).posted,
        10,
        "the book stops before the bad row"
    );
    assert_eq!(
        w.mint(&alice.id(), 1, "")
            .err()
            .map(|e| e.starts_with("frozen")),
        Some(true)
    );
    w.on_hi(&alice.dev_id(), who("alice"));
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Tx {
            rec: hold(&tid(8), 1, 0),
        },
    );
    assert_eq!(
        tx_ok(&out, &alice.dev_id()).and_then(|o| o.1).as_deref(),
        Some("frozen")
    );
}

/// A person is born with a few jacks from the issuer, once, and only
/// where there is an issuer to give them.
#[test]
fn a_new_person_gets_welcome_jacks() {
    // r[verify ledger.welcome]
    let (_t, mut w) = host();
    w.boot();
    let alice = person(&mut w, "alice");
    assert_eq!(w.balance(&alice.id()).posted, WELCOME_JACKS as i64);
    assert_eq!(w.balance(w.person()).posted, -(WELCOME_JACKS as i64));
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Account {
            since: 0,
            tag: None,
        },
    );
    let got = txs_of(&out, &alice.dev_id());
    assert_eq!(got.len(), 1);
    assert_eq!(
        (
            got[0].tx.memo.as_str(),
            got[0].tx.from.as_str(),
            got[0].tx.amount
        ),
        ("welcome", w.person(), WELCOME_JACKS)
    );
    // No booted keeper person, no issuer: nothing to grant, nothing breaks.
    let (_t2, mut w2) = host();
    let bob = person(&mut w2, "bob");
    assert_eq!(w2.balance(&bob.id()).posted, 0);
    // `--welcome 0` grants nothing.
    w.set_welcome(0);
    let carol = person(&mut w, "carol");
    assert_eq!(w.balance(&carol.id()).posted, 0);
}

// ── channel objects (v6) ───────────────────────────────────────────

fn objs_of<'a>(out: &'a [Out], id: &str) -> Vec<&'a Obj> {
    frames(out, id)
        .into_iter()
        .flat_map(|f| match f {
            Frame::Obj { rec, .. } => vec![rec],
            Frame::Objects { recs, .. } => recs.iter().collect(),
            _ => vec![],
        })
        .collect()
}

fn obj_ok(out: &[Out], id: &str) -> Option<(bool, Option<String>, Option<u64>)> {
    frames(out, id).into_iter().find_map(|f| match f {
        Frame::ObjOk { ok, why, seq, .. } => Some((*ok, why.clone(), *seq)),
        _ => None,
    })
}

/// A `#keys` object enters the public transparency chain atomically,
/// carries its inclusion metadata when served, and the head the keeper
/// signs really is its endpoint identity signing the chain tip.
/// r[verify sec.keys.transparency]
#[test]
fn key_objects_enter_the_transparency_log() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Tune {
            chans: vec!["keys".into()],
            from: BTreeMap::new(),
        },
    );
    assert!(objs_of(&out, &bob.dev_id()).is_empty());

    let rec = Obj::sign(
        &alice.id(),
        "alice",
        &["keys".into()],
        "",
        0,
        1,
        false,
        "public-key-record",
        &alice.dev,
        alice.ro.seq(),
    );
    let out = w.on_frame(&alice.dev_id(), Frame::Obj { rec, tag: Some("k".into()), kt: None });
    assert_eq!(obj_ok(&out, &alice.dev_id()).map(|o| o.0), Some(true), "{out:?}");
    assert_eq!(w.keytrans_seq, 1);

    let pushed = frames(&out, &bob.dev_id())
        .into_iter()
        .find_map(|f| match f {
            Frame::Obj { rec, kt, .. } => Some((rec, kt)),
            _ => None,
        })
        .expect("bob sees the live object");
    let kt = pushed.1.as_ref().expect("key object carries transparency metadata");
    assert_eq!(kt.entry.seq, 1);
    assert_eq!(kt.entry.payload, keytrans::payload_for_obj(pushed.0));
    assert_eq!(kt.entry.hash, keytrans::entry_hash_of(&kt.entry));
    let head_bytes = keytrans::head_bytes(&kt.head.keeper, kt.head.seq, &kt.head.chain, kt.head.at);
    let sig = data_encoding::BASE64.decode(kt.head.sig.as_bytes()).unwrap();
    assert!(literate_seal::identity::verify_sig(&kt.head.keeper, &head_bytes, &sig).is_ok());
    assert_eq!(kt.head.chain, kt.entry.hash);

    let out = w.on_frame(&bob.dev_id(), Frame::KeyTransAsk { since: Some(0), tag: Some("tail".into()) });
    let frame = frames(&out, &bob.dev_id()).into_iter().find_map(|f| match f {
        Frame::KeyTrans { entries, head, more, .. } => Some((entries, head, more)),
        _ => None,
    });
    let (entries, head, more) = frame.expect("the public tail answers");
    assert_eq!(entries.len(), 1);
    assert!(!more);
    assert_eq!(head.chain, entries[0].hash);
}

/// Post, tune, live push, dedup, tombstone, untune, persistence,
/// the whole object lifecycle (docs/channels.md).
/// r[verify chan.object] r[verify chan.tune] r[verify chan.blind]
#[test]
fn channel_objects_post_tune_and_tombstone() {
    let (t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let page = "ef".repeat(32);
    let chan = format!("ink:{page}");

    // Alice posts an object to #ink:<page>; a tag gets the objok back.
    let o1 = Obj::sign(
        &alice.id(),
        "ink",
        std::slice::from_ref(&chan),
        "",
        0,
        1,
        false,
        "[s]",
        &alice.dev,
        alice.ro.seq(),
    );
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Obj {
            rec: o1.clone(),
            tag: Some("t1".into()),
            kt: None,
        },
    );
    assert_eq!(
        obj_ok(&out, &alice.dev_id()).map(|o| o.0),
        Some(true),
        "{out:?}"
    );

    // Bob tunes: the backfill answers with the stamped record.
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Tune {
            chans: vec![format!("#{chan}")],
            from: BTreeMap::new(),
        },
    );
    let recs = objs_of(&out, &bob.dev_id());
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].person, alice.id());
    assert!(recs[0].at > 0, "the host stamps at");

    // An update pushes live to bob's tuned link — the writer's own ok
    // is the only frame it gets back.
    let o2 = Obj::sign(
        &alice.id(),
        "ink",
        std::slice::from_ref(&chan),
        "",
        0,
        2,
        false,
        "[s2]",
        &alice.dev,
        alice.ro.seq(),
    );
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Obj {
            rec: o2.clone(),
            tag: Some("t2".into()),
            kt: None,
        },
    );
    assert!(
        objs_of(&out, &bob.dev_id()).iter().any(|r| r.seq == 2),
        "{out:?}"
    );
    assert!(
        !objs_of(&out, &alice.dev_id()).iter().any(|r| r.seq == 2),
        "the sender isn't pushed its own"
    );

    // A replay of the stored record is `ok` again, idempotent put.
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Obj {
            rec: o2.clone(),
            tag: Some("t3".into()),
            kt: None,
        },
    );
    assert_eq!(obj_ok(&out, &alice.dev_id()).map(|o| o.0), Some(true));
    // An older seq is stale, and names the stored seq.
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Obj {
            rec: o1,
            tag: Some("t4".into()),
            kt: None,
        },
    );
    let (ok, why, seq) = obj_ok(&out, &alice.dev_id()).unwrap();
    assert!(
        !ok && why.as_deref() == Some("stale") && seq == Some(2),
        "{out:?}"
    );

    // Bob can't sign for alice, and a non-canonical channel is refused.
    let forged = Obj::sign(
        &alice.id(),
        "ink",
        std::slice::from_ref(&chan),
        "",
        0,
        9,
        false,
        "x",
        &bob.dev,
        bob.ro.seq(),
    );
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Obj {
            rec: forged,
            tag: Some("t5".into()),
            kt: None,
        },
    );
    assert_eq!(obj_ok(&out, &bob.dev_id()).map(|o| o.0), Some(false));
    let sloppy = Obj::sign(
        &alice.id(),
        "ink",
        &["Ink:Page".into()],
        "",
        0,
        9,
        false,
        "x",
        &alice.dev,
        alice.ro.seq(),
    );
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Obj {
            rec: sloppy,
            tag: Some("t6".into()),
            kt: None,
        },
    );
    assert_eq!(
        obj_ok(&out, &alice.dev_id()).map(|o| (o.0, o.1)),
        Some((false, Some("bad channels".into())))
    );

    // A tombstone pushes too, late tuners learn the author took it back.
    let gone = Obj::sign(
        &alice.id(),
        "ink",
        std::slice::from_ref(&chan),
        "",
        0,
        3,
        true,
        "",
        &alice.dev,
        alice.ro.seq(),
    );
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Obj {
            rec: gone,
            tag: Some("t7".into()),
            kt: None,
        },
    );
    assert!(
        objs_of(&out, &bob.dev_id())
            .iter()
            .any(|r| r.gone && r.seq == 3),
        "{out:?}"
    );

    // Untune: further updates don't reach bob's link.
    w.on_frame(
        &bob.dev_id(),
        Frame::Untune {
            chans: vec![chan.clone()],
        },
    );
    let o4 = Obj::sign(
        &alice.id(),
        "ink",
        std::slice::from_ref(&chan),
        "",
        0,
        4,
        false,
        "back",
        &alice.dev,
        alice.ro.seq(),
    );
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Obj {
            rec: o4,
            tag: Some("t8".into()),
            kt: None,
        },
    );
    assert!(objs_of(&out, &bob.dev_id()).is_empty(), "{out:?}");

    // The world re-opens with the object store intact: seq 4 is served
    // (the tombstone was superseded) and replays still answer `stale`.
    drop(w);
    let mut w2 = World::open(t.path(), "keeper").unwrap();
    w2.on_hi(&bob.dev_id(), who("bob"));
    let out = w2.on_frame(
        &bob.dev_id(),
        Frame::Tune {
            chans: vec![chan.clone()],
            from: BTreeMap::new(),
        },
    );
    let recs = objs_of(&out, &bob.dev_id());
    assert_eq!(recs.len(), 1, "{out:?}");
    assert_eq!(recs[0].seq, 4);
    let o3 = Obj::sign(
        &alice.id(),
        "ink",
        std::slice::from_ref(&chan),
        "",
        0,
        3,
        true,
        "",
        &alice.dev,
        alice.ro.seq(),
    );
    w2.on_hi(&alice.dev_id(), who("alice"));
    let out = w2.on_frame(
        &alice.dev_id(),
        Frame::Obj {
            rec: o3,
            tag: Some("t9".into()),
            kt: None,
        },
    );
    assert_eq!(
        obj_ok(&out, &alice.dev_id()).map(|o| (o.0, o.1)),
        Some((false, Some("stale".into())))
    );
}

/// A note an inbox cap refuses names the cap, how full it is, and when
/// space frees, instead of a bare "full" (🧾/note-full). Reading an
/// inbox frees nothing, so the hint must not leave that to a guess.
#[test]
fn a_full_inbox_names_its_cap_and_when_it_frees() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let post = |i: usize| Frame::Post {
        post: Post {
            to: alice.id(),
            body: format!("sealed {i}"),
            from: None,
            at: None,
            person: None,
            id: None,
        },
        tag: Some(format!("n{i}")),
    };
    for i in 0..MAX_POSTS_PER_PAIR {
        let out = w.on_frame(&bob.dev_id(), post(i));
        assert!(
            frames(&out, &bob.dev_id()).iter().any(|f| matches!(f, Frame::PostOk { .. })),
            "note {i} should fit: {out:?}"
        );
    }
    let out = w.on_frame(&bob.dev_id(), post(MAX_POSTS_PER_PAIR));
    let hint = frames(&out, &bob.dev_id())
        .iter()
        .find_map(|f| match f {
            Frame::Deny { hint, .. } => hint.clone(),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no deny: {out:?}"));
    assert!(hint.starts_with("full (pair)"), "{hint}");
    assert!(hint.contains(&format!("{0}/{0}", MAX_POSTS_PER_PAIR)), "{hint}");
    assert!(hint.contains("expires in"), "{hint}");
    assert!(hint.contains("acks it"), "{hint}");
}

/// A recipient frees a handled note by acking its host id, and the cap
/// room comes back at once. Ids are the host's, never timestamps; a
/// stranger's ack removes nothing (🧾/note-ack).
#[test]
fn an_acked_note_frees_its_room() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let carol = person(&mut w, "carol");
    w.on_frame(&alice.dev_id(), Frame::Inbox { since: 0 });
    let post = |i: usize| Frame::Post {
        post: Post { to: alice.id(), body: format!("sealed {i}"), from: None, at: None, person: None, id: None },
        tag: Some(format!("n{i}")),
    };
    // Fill bob's pair cap; every live delivery carries the host's id.
    let mut ids = Vec::new();
    for i in 0..MAX_POSTS_PER_PAIR {
        let out = w.on_frame(&bob.dev_id(), post(i));
        match frames(&out, &alice.dev_id()).first() {
            Some(Frame::Post { post, .. }) => ids.push(post.id.expect("delivered note carries its id")),
            f => panic!("{f:?}"),
        }
    }
    let out = w.on_frame(&bob.dev_id(), post(MAX_POSTS_PER_PAIR));
    assert!(frames(&out, &bob.dev_id()).iter().any(|f| matches!(f, Frame::Deny { .. })), "cap should hold");
    // A stranger cannot free alice's notes.
    let out = w.on_frame(&carol.dev_id(), Frame::Ack { ids: vec![ids[0]], tag: Some("c".into()) });
    assert!(matches!(frames(&out, &carol.dev_id())[0], Frame::AckOk { ids, .. } if ids.is_empty()));
    // Alice acks one: it is gone, and bob has room again.
    let out = w.on_frame(&alice.dev_id(), Frame::Ack { ids: vec![ids[0], 999_999], tag: Some("a".into()) });
    assert!(matches!(frames(&out, &alice.dev_id())[0], Frame::AckOk { ids: got, .. } if *got == vec![ids[0]]));
    let out = w.on_frame(&bob.dev_id(), post(MAX_POSTS_PER_PAIR + 1));
    assert!(frames(&out, &bob.dev_id()).iter().any(|f| matches!(f, Frame::PostOk { .. })), "room freed: {out:?}");
    // The replay no longer carries the acked note.
    let out = w.on_frame(&alice.dev_id(), Frame::Inbox { since: 0 });
    assert!(matches!(frames(&out, &alice.dev_id())[0], Frame::Posts { posts } if posts.len() == MAX_POSTS_PER_PAIR && posts.iter().all(|p| p.id != Some(ids[0]))));
}

// r[verify keeper.post.id-unique]
#[test]
fn an_acked_note_id_is_never_reused() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    w.on_frame(&alice.dev_id(), Frame::Inbox { since: 0 });
    let post = |i: usize| Frame::Post {
        post: Post { to: alice.id(), body: format!("sealed {i}"), from: None, at: None, person: None, id: None },
        tag: Some(format!("r{i}")),
    };
    let id_of = |out: &Vec<Out>| match frames(out, &alice.dev_id()).first() {
        Some(Frame::Post { post, .. }) => post.id.expect("delivered note carries its id"),
        f => panic!("{f:?}"),
    };
    // Ack the newest note each time: a plain rowid would hand its id
    // straight to the next note.
    let mut seen = std::collections::HashSet::new();
    for i in 0..5 {
        let id = id_of(&w.on_frame(&bob.dev_id(), post(i)));
        assert!(seen.insert(id), "id {id} was reused");
        w.on_frame(&alice.dev_id(), Frame::Ack { ids: vec![id], tag: Some(format!("a{i}")) });
    }
}

// r[verify keeper.post.id-unique]
#[test]
fn a_pre_v7_post_table_keeps_ids_and_stops_reusing_them() {
    let t = tmp::Tmp::new();
    {
        // The old shape: no id column, notes named by a plain rowid.
        // Fresh `at` stamps: the open purges notes past their week.
        let db = rusqlite::Connection::open(t.path().join("keeper.db")).unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        db.execute_batch(&format!(
            "CREATE TABLE posts (to_person TEXT NOT NULL, from_dev TEXT NOT NULL, body TEXT NOT NULL,
                                 at INTEGER NOT NULL, tag TEXT NOT NULL DEFAULT '');
             INSERT INTO posts VALUES ('p', 'd', 'one', {now}, ''), ('p', 'd', 'two', {now}, ''), ('p', 'd', 'three', {now}, '');
             DELETE FROM posts WHERE rowid = 3;"
        ))
        .unwrap();
    }
    let w = World::open(t.path(), "keeper").unwrap();
    let kept: Vec<(i64, String)> = w
        .db
        .prepare("SELECT id, body FROM posts ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(kept, vec![(1, "one".into()), (2, "two".into())]);
    w.db.execute("INSERT INTO posts (to_person, from_dev, body, at) VALUES ('p', 'd', 'new', 4000000000000)", []).unwrap();
    assert!(w.db.last_insert_rowid() > 3, "the acked id 3 came back");
    drop(w);
    // A second open finds the new shape and leaves it alone.
    World::open(t.path(), "keeper").unwrap();
}

// r[verify door.notes.policy]
#[test]
fn a_note_policy_refuses_strangers_and_names_the_rule() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let carol = person(&mut w, "carol");
    // the society roster: alice admins it, bob is a member, carol is not
    let (mut society, k) = page(&mut w, &alice);
    add(&mut w, &alice, &mut society, &k, &bob, Role::Read);
    let mut alice = alice;
    let op = alice
        .ro
        .next(now(), Body::Notes { from: Some(society.id.clone()) })
        .sign(alice.signer(), &alice.dev);
    let mut ro = alice.ro.clone();
    send(&mut w, &alice.dev_id(), &mut ro, op).unwrap();
    alice.ro = ro;
    let post = |to: &str| Frame::Post {
        post: Post { to: to.into(), body: "sealed".into(), from: None, at: None, person: None, id: None },
        tag: None,
    };
    // a stranger is refused, and the refusal names the rule
    let out = w.on_frame(&carol.dev_id(), post(&alice.id()));
    let why = denied(&out, &carol.dev_id()).expect("carol is refused");
    assert!(why.contains("takes notes only from members of roster"), "{why}");
    // a member gets through
    let out = w.on_frame(&bob.dev_id(), post(&alice.id()));
    assert!(denied(&out, &bob.dev_id()).is_none(), "{out:?}");
    // alice reaches her own inbox
    let out = w.on_frame(&alice.dev_id(), post(&alice.id()));
    assert!(denied(&out, &alice.dev_id()).is_none(), "{out:?}");
    // bob set no policy, so carol may note bob
    let out = w.on_frame(&carol.dev_id(), post(&bob.id()));
    assert!(denied(&out, &carol.dev_id()).is_none(), "{out:?}");
}

// r[verify door.publish.default]
#[test]
fn only_a_devnet_host_says_publish_means_public() {
    let (_t, mut w) = host();
    assert!(matches!(w.hello(), Frame::Hi { devnet: false, .. }));
    // a public host's hi leaves the field off the wire entirely
    let wire = serde_json::to_string(&w.hello()).unwrap();
    assert!(!wire.contains("devnet"), "{wire}");
    w.set_devnet(true);
    assert!(matches!(w.hello(), Frame::Hi { devnet: true, .. }));
    // an older hi without the field reads as a public host
    let old = r#"{"t":"hi","v":5,"who":{"name":"x"}}"#;
    match serde_json::from_str::<Frame>(old) {
        Ok(Frame::Hi { devnet, .. }) => assert!(!devnet),
        other => panic!("{other:?}"),
    }
}

/// 🧪/sync-dst finding 3: `wrote`'s `tip` is the log end, so a writer
/// that reads its own place off it is wrong once someone else wrote
/// between its parts (a compaction then wiped its own first part).
/// `at` names the envelope's own position, also on a retried put.
// r[verify sync.model.lost]
#[test]
fn wrote_names_the_envelopes_own_position() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (pg, k) = page(&mut w, &alice);
    let wrote = |out: &[Out]| {
        frames(out, &alice.dev_id()).into_iter().find_map(|f| match f {
            Frame::Wrote { tip, at, .. } => Some((u64::from_le_bytes(unb64(tip).unwrap()[..8].try_into().unwrap()), *at)),
            _ => None,
        })
    };
    let first = envelope_for(&alice, &pg, &k, b"part 0");
    let put_raw = |w: &mut World, bytes: &str| {
        w.on_frame(&alice.dev_id(), Frame::Put { key: pg.id.clone(), bytes: bytes.to_string(), capability: None, push: false })
    };
    assert_eq!(wrote(&put_raw(&mut w, &first)), Some((1, Some(0))));
    // Someone else's write lands, then our second part.
    assert_eq!(wrote(&put(&mut w, &alice, &pg, &k, b"between")), Some((2, Some(1))));
    assert_eq!(wrote(&put(&mut w, &alice, &pg, &k, b"part 1")), Some((3, Some(2))));
    // `end - parts` is 1: a wipe there cuts part 0. The retry of part 0
    // still names its own place.
    assert_eq!(wrote(&put_raw(&mut w, &first)), Some((3, Some(0))));
}

/// 🧪/sync-dst finding 5, the keeper half: a person names only a page
/// they hold a role on. A stranger's record for alice's page is
/// refused; once alice adds bob, his record lands.
// r[verify name.role]
#[test]
fn a_name_needs_a_role_on_its_page() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let (mut pg, k) = page(&mut w, &alice);
    let ok_of = |out: &[Out], dev: &str| {
        frames(out, dev).into_iter().find_map(|f| match f {
            Frame::NameOk { ok, why, .. } => Some((*ok, why.clone())),
            _ => None,
        })
    };
    let rec = Name::sign(&bob.id(), "stolen", &pg.id, 1, &bob.dev, bob.ro.seq());
    let out = w.on_frame(&bob.dev_id(), Frame::Name { rec, capability: None, push: false });
    assert_eq!(ok_of(&out, &bob.dev_id()), Some((false, Some("no role on that page".into()))));
    add(&mut w, &alice, &mut pg, &k, &bob, Role::Write);
    std::thread::sleep(RECORD_COOLDOWN);
    let rec = Name::sign(&bob.id(), "shared", &pg.id, 1, &bob.dev, bob.ro.seq());
    let out = w.on_frame(&bob.dev_id(), Frame::Name { rec, capability: None, push: false });
    assert_eq!(ok_of(&out, &bob.dev_id()), Some((true, None)));
}

/// An expired bearer link reads nothing (privacy G5): the keeper asks
/// `Roster::link_grants`, not only whether the roster lists the link.
// r[verify privacy.link.bounds]
#[test]
fn an_expired_link_reads_nothing() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (mut pg, k) = page(&mut w, &alice);
    put(&mut w, &alice, &pg, &k, b"for a week only");
    let link = IdentityKey::generate();
    let lto = Recipient::member(&Principal::Link(link.device_id()), &w.rosters).unwrap();
    let op = pg
        .next(
            now(),
            Body::AddLink {
                link: link.device_id(),
                role: Some(Role::Read),
                exp: 1,
                uses: 0,
                wrap: wrap_for(&pg.id, 0, &lto, &k).unwrap(),
                bot: false,
            },
        )
        .sign(alice.signer(), &alice.dev);
    send(&mut w, &alice.dev_id(), &mut pg, op).unwrap();
    let anon = IdentityKey::generate().device_id();
    w.on_hi(&anon, who("anon"));
    let proof = LinkProof {
        link: link.device_id(),
        sig: b64(&link.sign(&link_sub_bytes(&pg.id, &anon)).to_bytes()),
    };
    let out = w.on_frame(
        &anon,
        Frame::Sub {
            key: pg.id.clone(),
            tip: String::new(),
            link: Some(proof),
        },
    );
    assert!(opened(&out, &anon, &pg.id, &k, 0).is_empty(), "an expired link must not read: {out:?}");
}

/// The answers a writer pairs its puts by: `wrote` and `deny` carry the
/// envelope's head id, and every put is answered, also one whose bytes
/// are not base64 (audit finding 8).
// r[verify wire.answered]
#[test]
fn every_put_answer_names_its_envelope() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (pg, k) = page(&mut w, &alice);
    let bytes = envelope_for(&alice, &pg, &k, b"a card");
    let want = literate_seal::hex_lower(&envelope::id_of(&unb64(&bytes).unwrap()).unwrap());
    let out = w.on_frame(&alice.dev_id(), Frame::Put { key: pg.id.clone(), bytes, capability: None, push: false });
    let got = frames(&out, &alice.dev_id()).into_iter().find_map(|f| match f {
        Frame::Wrote { id, .. } => id.clone(),
        _ => None,
    });
    assert_eq!(got.as_deref(), Some(want.as_str()));
    let out = w.on_frame(&alice.dev_id(), Frame::Put { key: pg.id.clone(), bytes: "not base64!".into(), capability: None, push: false });
    assert!(denied(&out, &alice.dev_id()).is_some(), "a garbled put is answered: {out:?}");
}

/// A replay of a put that landed answers `wrote` with its own place,
/// even after the writer's rate windows filled: the meters come after
/// the dedup (`wire.replay-safe`, audit finding 4).
// r[verify wire.replay-safe]
#[test]
fn a_replayed_put_is_never_metered() {
    with_frozen_clock(now_ms(), || {
        let (_t, mut w) = host();
        let alice = person(&mut w, "alice");
        let (pg, k) = page(&mut w, &alice);
        let first = envelope_for(&alice, &pg, &k, b"first");
        let out = w.on_frame(&alice.dev_id(), Frame::Put { key: pg.id.clone(), bytes: first.clone(), capability: None, push: false });
        assert!(denied(&out, &alice.dev_id()).is_none());
        let mut refused = None;
        for i in 0..2000u32 {
            let out = put(&mut w, &alice, &pg, &k, format!("fill {i}").as_bytes());
            if let Some(Frame::Deny { hint, id, .. }) = frames(&out, &alice.dev_id()).into_iter().find(|f| matches!(f, Frame::Deny { .. })) {
                refused = Some((hint.clone(), id.clone()));
                break;
            }
        }
        let (hint, id) = refused.expect("a window fills");
        assert!(id.is_some(), "the refusal names its envelope ({hint:?})");
        let out = w.on_frame(&alice.dev_id(), Frame::Put { key: pg.id.clone(), bytes: first, capability: None, push: false });
        let at = frames(&out, &alice.dev_id()).into_iter().find_map(|f| match f {
            Frame::Wrote { at, .. } => Some(*at),
            _ => None,
        });
        assert_eq!(at, Some(Some(0)), "the replay is answered as landed: {out:?}");
    });
}

/// Audit finding 5: a roster batch refused part-way keeps the ops
/// before the refusal. Watchers hear them, and a member they removed
/// loses its sub at once.
// r[verify roster.partial-batch]
#[test]
fn a_batch_refused_part_way_reaches_its_watchers() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let carol = person(&mut w, "carol");
    let (mut pg, k) = page(&mut w, &alice);
    add(&mut w, &alice, &mut pg, &k, &bob, Role::Read);
    sub(&mut w, &bob.dev_id(), &pg.id);
    assert!(w.peers[&bob.dev_id()].subs.contains_key(&pg.id));
    w.on_frame(&carol.dev_id(), Frame::Watch { ids: vec![pg.id.clone()], from: [(pg.id.clone(), pg.seq())].into() });
    // The batch: bob's removal, then an op only an admin may sign,
    // signed by carol.
    let keys = secrets_via(&pg, &Principal::Person(alice.id()).slot(), &box_opener(&alice.boxes())).unwrap();
    let to: Vec<Recipient> = pg
        .members_now()
        .filter(|(p, _)| p.id() != bob.id())
        .map(|(p, _)| Recipient::member(p, &w.rosters).unwrap())
        .collect();
    let rot = make_epoch(&pg.id, pg.key().epoch + 1, &PageKey::mint(0).key, None, &to, &history_of(&keys), false).unwrap();
    let gone = pg
        .next(now(), Body::Set { member: Principal::Person(bob.id()), role: None, wrap: None, rotate: Some(rot) })
        .sign(alice.signer(), &alice.dev);
    pg.append(gone.clone(), &w.rosters, Mode::Replay).unwrap();
    let bad = pg.next(now(), Body::Stage { delay: 5 }).sign(carol.signer(), &carol.dev);
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Roster { id: pg.id.clone(), ops: vec![gone, bad], more: None, missing: None, wipe: None, capability: None, push: false },
    );
    assert!(denied(&out, &alice.dev_id()).is_some(), "the second op is refused: {out:?}");
    let heard: usize = frames(&out, &carol.dev_id())
        .iter()
        .map(|f| match f {
            Frame::Roster { ops, .. } => ops.len(),
            _ => 0,
        })
        .sum();
    assert_eq!(heard, 1, "carol hears the op that landed: {out:?}");
    assert!(!w.peers[&bob.dev_id()].subs.contains_key(&pg.id), "bob's sub ended with his removal");
}

/// Audit finding 6: a stale name refusal names the page the stored
/// record binds, so a second device of the same person can tell that
/// the name points at another page.
// r[verify name.stale-page]
#[test]
fn a_stale_name_names_the_stored_page() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (one, _) = page(&mut w, &alice);
    let (two, _) = page(&mut w, &alice);
    let answer = |out: &[Out]| {
        frames(out, &alice.dev_id()).into_iter().find_map(|f| match f {
            Frame::NameOk { ok, why, page, .. } => Some((*ok, why.clone(), page.clone())),
            _ => None,
        })
    };
    let rec = Name::sign(&alice.id(), "notes", &one.id, 1, &alice.dev, alice.ro.seq());
    assert_eq!(answer(&w.on_frame(&alice.dev_id(), Frame::Name { rec, capability: None, push: false })), Some((true, None, None)));
    let rec = Name::sign(&alice.id(), "notes", &two.id, 1, &alice.dev, alice.ro.seq());
    assert_eq!(
        answer(&w.on_frame(&alice.dev_id(), Frame::Name { rec, capability: None, push: false })),
        Some((false, Some("stale".into()), Some(one.id.clone())))
    );
}

/// Audit finding 7: a wipe's hint names the generation its position
/// was counted in and the compaction's first part. The keeper cuts
/// nothing under another generation, and never the kept part.
// r[verify sync.compact.gen]
#[test]
fn a_wipe_hint_bounds_the_cut() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (mut pg, k) = page(&mut w, &alice);
    let mut ids = Vec::new();
    for t in [b"a", b"b", b"c"] {
        let bytes = envelope_for(&alice, &pg, &k, t);
        ids.push(literate_seal::hex_lower(&envelope::id_of(&unb64(&bytes).unwrap()).unwrap()));
        w.on_frame(&alice.dev_id(), Frame::Put { key: pg.id.clone(), bytes, capability: None, push: false });
    }
    let gen = w.logs[&pg.id].gen;
    let mut wipe = |w: &mut World, pg: &mut Roster, hint: proto::WipeHint| {
        let op = pg.next(now(), Body::Wipe { before: 2 }).sign(alice.signer(), &alice.dev);
        let out = w.on_frame(
            &alice.dev_id(),
            Frame::Roster { id: pg.id.clone(), ops: vec![op.clone()], more: None, missing: None, wipe: Some(hint), capability: None, push: false },
        );
        assert!(denied(&out, &alice.dev_id()).is_none(), "{out:?}");
        pg.append(op, &w.rosters, Mode::Replay).unwrap();
    };
    wipe(&mut w, &mut pg, proto::WipeHint { gen: gen + 1, keep: None });
    assert_eq!(w.logs[&pg.id].base, 0, "another generation's wipe cuts nothing");
    wipe(&mut w, &mut pg, proto::WipeHint { gen, keep: Some(ids[1].clone()) });
    assert_eq!(w.logs[&pg.id].base, 1, "the cut stops before the kept part");
}

/// An expired link hears no presence (audit, privacy.link.bounds): its
/// sub opened while the link was live, and expiry is no roster event,
/// so the sub stays open. The fan-out asks again per datagram.
// r[verify privacy.link.bounds]
#[test]
fn an_expired_link_hears_no_presence() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (mut pg, k) = page(&mut w, &alice);
    let link = IdentityKey::generate();
    let lto = Recipient::member(&Principal::Link(link.device_id()), &w.rosters).unwrap();
    let exp = now() + 400;
    let op = pg
        .next(now(), Body::AddLink { link: link.device_id(), role: Some(Role::Read), exp, uses: 0, wrap: wrap_for(&pg.id, 0, &lto, &k).unwrap(), bot: false })
        .sign(alice.signer(), &alice.dev);
    send(&mut w, &alice.dev_id(), &mut pg, op).unwrap();
    let anon = IdentityKey::generate().device_id();
    w.on_hi(&anon, who("anon"));
    let proof = LinkProof { link: link.device_id(), sig: b64(&link.sign(&link_sub_bytes(&pg.id, &anon)).to_bytes()) };
    w.on_frame(&anon, Frame::Sub { key: pg.id.clone(), tip: String::new(), link: Some(proof) });
    sub(&mut w, &alice.dev_id(), &pg.id);
    let beacon = format!(r#"{{"page":"{}","x":1}}"#, pg.id);
    let heard = |w: &mut World| w.on_datagram(&alice.dev_id(), beacon.as_bytes()).iter().any(|(to, _)| *to == anon);
    assert!(heard(&mut w), "a live link hears presence");
    std::thread::sleep(std::time::Duration::from_millis(1200));
    assert!(!heard(&mut w), "an expired link hears nothing");
}


// ── push capabilities ─────────────────────────────────────────────

fn browser_sub(endpoint: &str) -> push::Subscription {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine as _;
    use p256::elliptic_curve::sec1::ToSec1Point;
    use p256::elliptic_curve::Generate;
    let secret = p256::ecdh::EphemeralSecret::generate();
    let public = secret.public_key();
    push::Subscription {
        endpoint: endpoint.into(),
        keys: push::SubscriptionKeys {
            p256dh: URL_SAFE_NO_PAD.encode(public.to_sec1_point(false).as_bytes()),
            auth: URL_SAFE_NO_PAD.encode(b"0123456789abcdef"),
        },
    }
}

fn page_cap(me: &Me, page: &str, extra: Vec<cap::Caveat>) -> String {
    let root = cap::mint(
        &me.dev,
        cap::scope([("page", page)]),
        cap::read_write(),
        now(),
    )
    .unwrap();
    let mut caveats = vec![cap::Caveat::rights_only(["read"])];
    caveats.extend(extra);
    root.attenuate(caveats).unwrap().wire()
}

// r[verify cap.bearer]
#[test]
fn push_subscribe_requires_a_scoped_read_capability() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let (pg, _k) = page(&mut w, &alice);
    let sub = browser_sub("http://127.0.0.1:9/push/one");

    let missing = w.push_subscribe(&pg.id, &sub, "test", "").unwrap_err();
    assert!(missing.contains("capability required"));

    let outsider = page_cap(&bob, &pg.id, vec![]);
    let err = w
        .push_subscribe(&pg.id, &sub, "test", &outsider)
        .unwrap_err();
    assert!(err.contains("not on the page roster"), "{err}");

    let root = cap::mint(
        &alice.dev,
        cap::scope([("page", pg.id.as_str())]),
        cap::read_write(),
        now(),
    )
    .unwrap()
    .wire();
    let broad = w
        .push_subscribe(&pg.id, &sub, "test", &root)
        .unwrap_err();
    assert!(broad.contains("narrowed to read"), "{broad}");

    let good = page_cap(&alice, &pg.id, vec![]);
    w.push_subscribe(&pg.id, &sub, "test", &good).unwrap();
    assert_eq!(push::for_page(&w.db, &pg.id).unwrap().len(), 1);
}

#[test]
fn push_capability_expiry_is_stored_and_swept() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (pg, _k) = page(&mut w, &alice);
    let exp = now() + 60_000;
    let token = page_cap(&alice, &pg.id, vec![cap::Caveat::exp(exp)]);
    let sub = browser_sub("http://127.0.0.1:9/push/expiry");
    w.push_subscribe(&pg.id, &sub, "test", &token).unwrap();
    let stored: i64 = w
        .db
        .query_row(
            "SELECT cap_exp FROM push_subs WHERE endpoint = ?1",
            rusqlite::params![sub.endpoint],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, exp as i64);
    assert_eq!(push::sweep_expired(&w.db, exp as i64).unwrap(), 0);
    assert_eq!(push::sweep_expired(&w.db, exp as i64 + 1).unwrap(), 1);
}

#[test]
fn push_capability_use_count_is_shared_and_enforced() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (pg, _k) = page(&mut w, &alice);
    let token = page_cap(&alice, &pg.id, vec![cap::Caveat::uses(1)]);
    let first = browser_sub("http://127.0.0.1:9/push/use-1");
    let second = browser_sub("http://127.0.0.1:9/push/use-2");
    w.push_subscribe(&pg.id, &first, "test", &token).unwrap();
    let err = w
        .push_subscribe(&pg.id, &second, "test", &token)
        .unwrap_err();
    assert!(err.contains("use count"), "{err}");
    assert_eq!(push::for_page(&w.db, &pg.id).unwrap().len(), 1);
}


fn push_act_cap(me: &Me, page: &str, remote: &str, extra: Vec<cap::Caveat>) -> String {
    let root = cap::mint(
        &me.dev,
        cap::scope([("page", page)]),
        cap::read_write(),
        now(),
    )
    .unwrap();
    let mut caveats = vec![
        cap::Caveat::rights_only(["write"]),
        cap::Caveat::scope([("remote", remote)]),
        cap::Caveat::exp(now() + 60_000),
    ];
    caveats.extend(extra);
    root.attenuate(caveats).unwrap().wire()
}

fn broad_push_act_cap(me: &Me, page: &str, remote: &str) -> String {
    cap::mint(
        &me.dev,
        cap::scope([("page", page)]),
        cap::rights(["admin", "write"]),
        now(),
    )
    .unwrap()
    .attenuate(vec![
        cap::Caveat::scope([("remote", remote)]),
        cap::Caveat::exp(now() + 60_000),
    ])
    .unwrap()
    .wire()
}

fn add_person_device(w: &mut World, me: &mut Me, name: &str) -> IdentityKey {
    let dev = IdentityKey::generate();
    let cur = me.boxes()[&me.ro.key().epoch];
    let to = Recipient::ed(device_slot(&dev.device_id()), &dev.device_id()).unwrap();
    let wrap = wrap_for(&me.id(), me.ro.key().epoch, &to, &cur).unwrap();
    let op = me
        .ro
        .next(
            now(),
            Body::AddDevice {
                device: dev.device_id(),
                name: name.into(),
                wrap,
                bot: false,
            },
        )
        .sign(me.signer(), &me.dev);
    let first = me.dev_id();
    send(w, &first, &mut me.ro, op).unwrap();
    dev
}

fn envelope_for_device(me: &Me, dev: &IdentityKey, pg: &Roster, k: &[u8; 32], text: &[u8]) -> String {
    let cite = Cite {
        person: me.id(),
        as_of: me.ro.seq(),
        roster: pg.seq(),
        via: None,
    };
    b64(&envelope::seal(
        &PageKey {
            epoch: pg.key().epoch,
            key: *k,
        },
        &pg.id,
        dev,
        &cite,
        text,
    )
    .unwrap())
}

// r[verify push.cap]
#[test]
fn push_capability_acts_are_checked_on_rosters_writes_and_names() {
    let (_t, mut w) = host();
    let mut alice = person(&mut w, "alice");
    let (mut pg, k) = page(&mut w, &alice);
    let bot = add_person_device(&mut w, &mut alice, "push-bot");
    let bot_id = bot.device_id();
    w.on_hi(&bot_id, who("push-bot"));
    let remote = w.id().to_string();
    let capability = push_act_cap(&alice, &pg.id, &remote, vec![]);
    assert_eq!(cap::chain_id(&capability).len(), 64, "the receipt hash derives from the frame's chain");

    // The roster op is signed by the bot's own key, as a device of alice;
    // the cap separately proves alice delegated this crossing.
    let signer = Signer::Device {
        device: bot_id.clone(),
        person: alice.id(),
        as_of: alice.ro.seq(),
    };
    let op = pg.next(now(), Body::Stage { delay: 0 }).sign(signer, &bot);
    let out = w.on_frame(
        &bot_id,
        Frame::Roster {
            id: pg.id.clone(),
            ops: vec![op.clone()],
            more: None,
            missing: None,
            wipe: None,
            capability: None,
            push: true,
        },
    );
    assert_eq!(denied(&out, &bot_id).as_deref(), Some("push capability required"));
    let out = w.on_frame(
        &bot_id,
        Frame::Roster {
            id: pg.id.clone(),
            ops: vec![op.clone()],
            more: None,
            missing: None,
            wipe: None,
            capability: Some(capability.clone()),
            push: true,
        },
    );
    assert!(denied(&out, &bot_id).is_none(), "roster op denied: {out:?}");
    pg.append(op, &w.rosters, Mode::Replay).unwrap();

    let bytes = envelope_for_device(&alice, &bot, &pg, &k, b"pushed write");
    let out = w.on_frame(
        &bot_id,
        Frame::Put {
            key: pg.id.clone(),
            bytes,
            capability: Some(capability.clone()),
            push: true,
        },
    );
    assert!(denied(&out, &bot_id).is_none(), "write denied: {out:?}");

    let rec = Name::sign(&alice.id(), "pushed", &pg.id, 1, &bot, alice.ro.seq());
    let out = w.on_frame(
        &bot_id,
        Frame::Name {
            rec,
            capability: Some(capability),
            push: true,
        },
    );
    assert!(
        frames(&out, &bot_id).iter().any(|f| matches!(f, Frame::NameOk { ok: true, .. })),
        "name denied: {out:?}"
    );
}

// r[verify push.cap]
#[test]
fn push_capability_authorizes_a_counted_blob_put() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (pg, _k) = page(&mut w, &alice);
    let capability = push_act_cap(&alice, &pg.id, &w.id().to_string(), vec![cap::Caveat::uses(1)]);
    let hash = format!("s{}", "ef".repeat(32));
    let frame = |capability, push| Frame::Blob {
        hash: hash.clone(),
        bytes: b64(b"sealed ciphertext"),
        part: None,
        parts: None,
        tag: Some("blobput".into()),
        capability,
        push,
    };
    let out = w.on_frame(&alice.dev_id(), frame(None, true));
    assert_eq!(denied(&out, &alice.dev_id()).as_deref(), Some("push capability required"));
    let out = w.on_frame(&alice.dev_id(), frame(Some(capability), true));
    assert!(
        frames(&out, &alice.dev_id()).iter().any(|f| matches!(f, Frame::BlobOk { hash: h } if h == &hash)),
        "blob push denied: {out:?}"
    );
}

// r[verify push.cap]
#[test]
fn push_capability_holder_binds_the_courier_device() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let (pg, k) = page(&mut w, &alice);
    let remote = w.id().to_string();
    let held = push_act_cap(
        &alice,
        &pg.id,
        &remote,
        vec![cap::Caveat::scope([("holder", &bob.dev_id())])],
    );
    let bytes = envelope_for(&alice, &pg, &k, b"courier write");
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Put {
            key: pg.id.clone(),
            bytes,
            capability: Some(held),
            push: true,
        },
    );
    assert!(denied(&out, &bob.dev_id()).is_none(), "holder-scoped courier write denied: {out:?}");

    let wrong_holder = push_act_cap(
        &alice,
        &pg.id,
        &remote,
        vec![cap::Caveat::scope([("holder", &alice.dev_id())])],
    );
    let bytes = envelope_for(&alice, &pg, &k, b"another courier write");
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Put {
            key: pg.id.clone(),
            bytes,
            capability: Some(wrong_holder),
            push: true,
        },
    );
    assert_eq!(denied(&out, &bob.dev_id()).as_deref(), Some("push capability is for another holder"));
}

// r[verify push.cap]
#[test]
fn push_capability_rejects_wrong_remote_wrong_page_wide_rights_and_outsiders() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let (pg, k) = page(&mut w, &alice);
    let put_with = |w: &mut World, capability: String| {
        let bytes = envelope_for(&alice, &pg, &k, b"crossing");
        w.on_frame(
            &alice.dev_id(),
            Frame::Put {
                key: pg.id.clone(),
                bytes,
                capability: Some(capability),
                push: true,
            },
        )
    };

    let wrong_remote = push_act_cap(&alice, &pg.id, &"0".repeat(64), vec![]);
    let out = put_with(&mut w, wrong_remote);
    assert_eq!(denied(&out, &alice.dev_id()).as_deref(), Some("push capability is for another remote"));

    let wrong_page = push_act_cap(&alice, &roster::new_id(), &w.id().to_string(), vec![]);
    let out = put_with(&mut w, wrong_page);
    assert_eq!(denied(&out, &alice.dev_id()).as_deref(), Some("push capability is scoped to another page"));

    let wide = broad_push_act_cap(&alice, &pg.id, &w.id().to_string());
    let out = put_with(&mut w, wide);
    assert_eq!(denied(&out, &alice.dev_id()).as_deref(), Some("push capability must be narrowed to write"));

    let outsider = push_act_cap(&bob, &pg.id, &w.id().to_string(), vec![]);
    let out = put_with(&mut w, outsider);
    assert_eq!(denied(&out, &alice.dev_id()).as_deref(), Some("capability issuer is not on the page roster"));
}


// r[verify push.cap]
#[test]
fn push_capability_cold_starts_person_then_page_roster() {
    let (_src_tmp, mut source) = host();
    let alice = person(&mut source, "alice");
    let (pg, _k) = page(&mut source, &alice);
    let (_dst_tmp, mut dest) = host();
    dest.on_hi(&alice.dev_id(), who("alice"));
    let capability = push_act_cap(&alice, &pg.id, &dest.id().to_string(), vec![]);

    for roster in [alice.id(), pg.id.clone()] {
        let mut st = source
            .db
            .prepare("SELECT op FROM rosters WHERE id = ?1 ORDER BY seq")
            .unwrap();
        let ops: Vec<Op> = st
            .query_map(rusqlite::params![roster], |r| r.get::<_, String>(0))
            .unwrap()
            .map(|row| serde_json::from_str(&row.unwrap()).unwrap())
            .collect();
        assert!(!ops.is_empty());
        for op in ops {
            let id = op.roster.clone();
            let out = dest.on_frame(
                &alice.dev_id(),
                Frame::Roster {
                    id,
                    ops: vec![op],
                    more: None,
                    missing: None,
                    wipe: None,
                    capability: Some(capability.clone()),
                    push: true,
                },
            );
            assert!(denied(&out, &alice.dev_id()).is_none(), "{roster} denied: {out:?}");
        }
    }
    assert!(dest.rosters.get(&pg.id).is_some_and(|r| r.kind == Kind::Page));
}

// r[verify push.cap]
#[test]
fn push_capability_page_scope_intersects_page_roster_ops() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let (pg, _k) = page(&mut w, &alice);
    let remote = w.id().to_string();
    let wrong_page = push_act_cap(&alice, &roster::new_id(), &remote, vec![]);
    let op = pg.next(now(), Body::Stage { delay: 2 }).sign(alice.signer(), &alice.dev);
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Roster {
            id: pg.id.clone(),
            ops: vec![op],
            more: None,
            missing: None,
            wipe: None,
            capability: Some(wrong_page),
            push: true,
        },
    );
    assert_eq!(denied(&out, &alice.dev_id()).as_deref(), Some("push capability is scoped to another page"));
}

mod moderation;
mod admin;
mod flood;
mod secaudit;
mod erase;
mod atproto;
mod page_tunnel;
mod linkgen;
mod dial;

// ── push wake ──────────────────────────────────────────────────────

/// A Web Push registration value with a real P-256 key (the test keeper's
/// own VAPID key serves) and a 16-byte auth secret.
fn webpush_reg(endpoint: &str) -> String {
    let dir = std::env::temp_dir().join(format!("keeper-push-reg-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let key = push::vapid_load_or_create(&dir).unwrap().public;
    let _ = std::fs::remove_dir_all(&dir);
    serde_json::json!({
        "kind": "webpush",
        "endpoint": endpoint,
        "p256dh": key,
        "auth": "BwcHBwcHBwcHBwcHBwcHBw",
    })
    .to_string()
}

fn push_obj(me: &Me, seq: u64, gone: bool, value: &str) -> Obj {
    Obj::sign(
        &me.id(),
        &format!("push.{}", me.dev_id()),
        &["push".into()],
        "",
        0,
        seq,
        gone,
        value,
        &me.dev,
        me.ro.seq(),
    )
}

fn put_obj(w: &mut World, me: &Me, rec: Obj) -> (Vec<Out>, Option<(bool, Option<String>, Option<u64>)>) {
    let id = rec.id.clone();
    let out = w.on_frame(&me.dev_id(), Frame::Obj { rec, tag: Some("t".into()), kt: None });
    let ok = obj_ok(&out, &me.dev_id()).or_else(|| obj_ok(&out, &id));
    (out, ok)
}

/// A device's `push.<device>` registration lands in the keeper's own
/// table, never on the channel it names, and a higher seq replaces it.
/// r[verify push.reg.record]
#[test]
fn push_registration_is_kept_private() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    w.on_frame(&bob.dev_id(), Frame::Tune { chans: vec!["push".into()], from: BTreeMap::new() });

    let (out, ok) = put_obj(&mut w, &alice, push_obj(&alice, 1, false, &webpush_reg("https://push.example/a")));
    assert_eq!(ok.map(|o| o.0), Some(true), "{out:?}");
    assert!(objs_of(&out, &bob.dev_id()).is_empty(), "a tuned link never sees a registration");
    let n: i64 = w.db.query_row("SELECT COUNT(*) FROM objects WHERE id LIKE 'push.%'", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0, "not stored as a channel object");
    let held = ringpush::devices_of(&w.db, &alice.id()).unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].device, alice.dev_id());
    assert_eq!(held[0].reg.endpoint, "https://push.example/a");

    // A new endpoint at a higher seq replaces it; the same seq with other
    // content is stale and names the held seq.
    let (_, ok) = put_obj(&mut w, &alice, push_obj(&alice, 2, false, &webpush_reg("https://push.example/b")));
    assert_eq!(ok.map(|o| o.0), Some(true));
    assert_eq!(ringpush::devices_of(&w.db, &alice.id()).unwrap()[0].reg.endpoint, "https://push.example/b");
    let (_, ok) = put_obj(&mut w, &alice, push_obj(&alice, 2, false, &webpush_reg("https://push.example/c")));
    assert_eq!(ok, Some((false, Some("stale".into()), Some(2))));

    // A bad endpoint or a sealed value is refused.
    let (_, ok) = put_obj(&mut w, &alice, push_obj(&alice, 3, false, &webpush_reg("http://push.example/plain")));
    assert_eq!(ok.map(|o| o.0), Some(false));
}

/// The `gone` record removes the registration; an older `gone` does not.
/// r[verify push.reg.revoke]
#[test]
fn push_registration_is_revoked_by_gone() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    put_obj(&mut w, &alice, push_obj(&alice, 5, false, &webpush_reg("https://push.example/a")));
    let (_, ok) = put_obj(&mut w, &alice, push_obj(&alice, 4, true, ""));
    assert_eq!(ok.map(|o| o.0), Some(false), "an older gone is stale");
    assert_eq!(ringpush::devices_of(&w.db, &alice.id()).unwrap().len(), 1);
    let (_, ok) = put_obj(&mut w, &alice, push_obj(&alice, 6, true, ""));
    assert_eq!(ok.map(|o| o.0), Some(true));
    assert!(ringpush::devices_of(&w.db, &alice.id()).unwrap().is_empty());
}

/// The keeper's own `hi` names its VAPID key, the same key it signs with.
/// r[verify push.reg.key]
#[test]
fn hello_names_the_push_key() {
    let (t, w) = host();
    let key = push::vapid_load_or_create(t.path()).unwrap().public;
    assert!(matches!(w.hello(), Frame::Hi { push: Some(k), .. } if k == key));
}

/// A ring that no device of the owner hears live becomes one ring push to
/// the owner's registered devices: once per ring record, never with the
/// caller in it, and not at all while the owner's link was heard lately.
/// The caller's put answer says when its ring went out as a push.
/// r[verify push.ring.when]
/// r[verify push.ring.payload]
/// r[verify push.ring.wait]
#[test]
fn a_ring_nobody_hears_becomes_a_push() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    // Alice holds #42 and registers her device.
    let claim = Obj::sign(
        &alice.id(),
        "dial.ext.42",
        &[crate::dial::DIR_CHAN.into(), crate::dial::ext_chan("42")],
        "",
        0,
        1,
        false,
        "{}",
        &alice.dev,
        alice.ro.seq(),
    );
    let (out, ok) = put_obj(&mut w, &alice, claim);
    assert_eq!(ok.map(|o| o.0), Some(true), "{out:?}");
    put_obj(&mut w, &alice, push_obj(&alice, 1, false, &webpush_reg("https://push.example/a")));
    let ring = |seq: u64, id: &str| {
        Obj::sign(&bob.id(), id, &["dial:ring:42".into()], "", 0, seq, false, "sealed", &bob.dev, bob.ro.seq())
    };

    // Alice's link tunes the ring channel and was heard just now: no push.
    let pushed = |out: &[Out]| {
        out.iter().any(|o| matches!(&o.frame, Frame::ObjOk { ok: true, pushed: true, .. }))
    };
    w.on_frame(&alice.dev_id(), Frame::Tune { chans: vec!["dial:ring:42".into()], from: BTreeMap::new() });
    let (out, _) = put_obj(&mut w, &bob, ring(1, "dial.call.a"));
    assert!(w.take_ring_pushes().is_empty(), "a live owner hears the ring");
    assert!(!pushed(&out), "a live ring is not a push: {out:?}");

    // Alice's link has gone quiet: the ring pushes, once.
    w.peers.get_mut(&alice.dev_id()).unwrap().heard -= ringpush::LIVE_MS + 1;
    let (out, _) = put_obj(&mut w, &bob, ring(1, "dial.call.b"));
    assert!(pushed(&out), "the caller learns its ring went out as a push: {out:?}");
    let jobs = w.take_ring_pushes();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].owner, alice.id());
    assert_eq!(jobs[0].ext, "42");
    assert_eq!(jobs[0].devices.len(), 1);
    let payload: serde_json::Value = serde_json::from_slice(&jobs[0].payload).unwrap();
    let keys: std::collections::BTreeSet<&str> = payload.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(keys, ["at", "body", "ext", "t", "tag", "title", "url"].into_iter().collect());
    assert_eq!(payload["url"], "/#/dial/42");
    let text = String::from_utf8(jobs[0].payload.clone()).unwrap();
    assert!(!text.contains(&bob.id()) && !text.contains("sealed"), "no caller, no ring body");

    // The caller writes the same ring again: no second push.
    let (out, _) = put_obj(&mut w, &bob, ring(2, "dial.call.b"));
    assert!(w.take_ring_pushes().is_empty());
    assert!(!pushed(&out));

    // A later ring while Alice is still quiet pushes again.
    put_obj(&mut w, &bob, ring(1, "dial.call.c"));
    assert_eq!(w.take_ring_pushes().len(), 1);
}

// r[verify keeper.transport.flaps]
#[test]
fn a_direct_path_that_dies_young_counts_as_a_flap() {
    assert!(is_flap(0));
    assert!(is_flap(FLAP_MS - 1));
    assert!(!is_flap(FLAP_MS));
    let mut t = TransportMetrics::default();
    t.transport_initial("relay");
    // The ~10 s cycle: up on WebRTC, back to the relay 10 s later, twice.
    for _ in 0..2 {
        t.transport_selected("relay", "webrtc", 3_000);
        t.transport_selected("webrtc", "relay", 13_000);
        t.transport_direct_lost(10_000);
    }
    // An honest late downgrade, after five minutes direct.
    t.transport_selected("relay", "webrtc", 20_000);
    t.transport_selected("webrtc", "relay", 320_000);
    t.transport_direct_lost(300_000);
    let j = t.json();
    assert_eq!(j["downgrades"], 3);
    assert_eq!(j["flaps"], 2, "only the young drops are flaps");
    assert_eq!(j["current"]["relay"], 1);
}

// r[verify keeper.transport.flaps]
#[test]
fn the_keeper_and_the_browser_ladder_agree_on_a_flap() {
    // host/net/src/ladder.rs STABLE_MS. The two crates share no code, so
    // this pins the number both ends count with.
    assert_eq!(FLAP_MS, 30_000);
}
