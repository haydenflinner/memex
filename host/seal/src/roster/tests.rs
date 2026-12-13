use super::*;
use crate::boxkey::BoxKey;

const NOW: u64 = 1_700_000_000_000;
const HOST: Mode = Mode::Host { now: NOW };

// r[verify sec.bot.key-stamp]
#[test]
fn legacy_human_replays_with_original_head() {
    fn legacy(text: String) -> String {
        text.replace(r#","bot":false,"controller":null"#, "")
            .replace(r#","bot":false"#, "")
    }
    let mut p = P::new("before stamps");
    p.add_device(&p.dev.clone(), &IdentityKey::generate()).unwrap();
    let mut original = p.ro.ops().to_vec();
    let mut head = String::new();
    for (op, signer) in original.iter_mut().zip([&p.keycard, &p.dev]) {
        op.prev = head;
        let old = legacy(String::from_utf8(op.signed_bytes()).unwrap());
        op.sig = b64(&signer.sign(old.as_bytes()).to_bytes());
        head = op.hash_bytes(old.as_bytes());
    }
    let json = legacy(serde_json::to_string(&original).unwrap());
    assert!(!json.contains("\"bot\""));
    let mut ops: Vec<Op> = serde_json::from_str(&json).unwrap();
    let ro = Roster::from_ops(&ops, &Alone).unwrap();
    assert!(!ro.is_bot_person());
    assert_eq!(ro.head(), head);
    assert_eq!(ops[1].hash(), ro.head());
    let saved = serde_json::to_string(ro.ops()).unwrap();
    let restored: Vec<Op> = serde_json::from_str(&saved).unwrap();
    assert_eq!(Roster::from_ops(&restored, &Alone).unwrap().head(), head);
    assert!(Roster::genesis(&ops[0], &Alone, HOST).is_err());
    if let Body::AddDevice { bot, .. } = &mut ops[1].body {
        *bot = true;
    }
    assert!(Roster::from_ops(&ops, &Alone).is_err());
}

/// A person and the secrets its first device can reach.
struct P {
    keycard: IdentityKey,
    dev: IdentityKey,
    ro: Roster,
}

impl P {
    fn new(name: &str) -> P {
        let keycard = IdentityKey::generate();
        let dev = IdentityKey::generate();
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
        let body = Body::Person {
            keycard: keycard.device_id(),
            device: dev.device_id(),
            name: name.into(),
            index: new_id(),
            key,
            bot: false,
            controller: None,
        };
        let op = Draft::genesis(&keycard.device_id(), NOW, body).sign(
            Signer::Keycard {
                keycard: keycard.device_id(),
            },
            &keycard,
        );
        let ro = Roster::genesis(&op, &Alone, HOST).unwrap();
        P { keycard, dev, ro }
    }
    fn id(&self) -> String {
        self.ro.id.clone()
    }
    fn signer(&self, dev: &IdentityKey) -> Signer {
        Signer::Device {
            device: dev.device_id(),
            person: self.id(),
            as_of: self.ro.seq(),
        }
    }
    /// Box secrets this device reaches, every epoch.
    fn boxes(&self, dev: &IdentityKey) -> Result<BTreeMap<u32, [u8; 32]>> {
        secrets_via(&self.ro, &device_slot(&dev.device_id()), &ed_opener(dev))
    }
    fn add_device(&mut self, by: &IdentityKey, new: &IdentityKey) -> Result<()> {
        let boxes = self.boxes(by)?;
        let cur = boxes[&self.ro.key().epoch];
        let to = Recipient::ed(device_slot(&new.device_id()), &new.device_id())?;
        let wrap = wrap_for(&self.id(), self.ro.key().epoch, &to, &cur)?;
        let op = self
            .ro
            .next(
                NOW,
                Body::AddDevice {
                    device: new.device_id(),
                    name: "d".into(),
                    wrap,
                    bot: false,
                },
            )
            .sign(self.signer(by), by);
        self.ro.append(op, &Alone, HOST)
    }
    /// A fresh box epoch wrapped to the devices that stay and the keycard.
    fn next_box(
        &self,
        by_boxes: &BTreeMap<u32, [u8; 32]>,
        minus: Option<&str>,
        keycard: &str,
    ) -> KeyEpoch {
        let bk = BoxKey::mint(self.ro.key().epoch + 1);
        let mut to: Vec<Recipient> = self
            .ro
            .devices()
            .filter(|d| Some(d.as_str()) != minus)
            .map(|d| Recipient::ed(device_slot(d), d).unwrap())
            .collect();
        to.push(Recipient::ed(keycard_slot(keycard), keycard).unwrap());
        make_epoch(
            &self.id(),
            bk.epoch,
            bk.secret(),
            Some(bk.public()),
            &to,
            &history_of(by_boxes),
            false,
        )
        .unwrap()
    }
}

fn rosters(ps: &[&Roster]) -> BTreeMap<String, Roster> {
    ps.iter().map(|r| (r.id.clone(), (*r).clone())).collect()
}

/// A page whose admin is `a`, keyed with a fresh page key.
fn page(a: &P) -> (Roster, [u8; 32]) {
    let id = new_id();
    let key = crate::rand32();
    let to = [Recipient::boxed(Principal::Person(a.id()).slot(), &a.ro).unwrap()];
    let k = make_epoch(&id, 0, &key, None, &to, &History::default(), false).unwrap();
    let op = Draft::genesis(
        &id,
        NOW,
        Body::Page {
            admin: a.id(),
            key: k,
        },
    )
    .sign(a.signer(&a.dev), &a.dev);
    (Roster::genesis(&op, &rosters(&[&a.ro]), HOST).unwrap(), key)
}

/// The page keys `p`'s device reaches through `p`'s box.
fn page_keys(pg: &Roster, p: &P, dev: &IdentityKey) -> Result<BTreeMap<u32, [u8; 32]>> {
    let boxes = p.boxes(dev)?;
    let open = box_opener(&boxes);
    secrets_via(pg, &Principal::Person(p.id()).slot(), &open)
}

#[test]
fn person_devices_and_box_epochs() {
    let mut a = P::new("alice");
    let laptop = a.dev.clone();
    let phone = IdentityKey::generate();
    a.add_device(&laptop, &phone).unwrap();
    assert!(a.ro.has_device(&phone.device_id()));
    // The new device opens the same box secret the first one holds.
    assert_eq!(a.boxes(&phone).unwrap(), a.boxes(&laptop).unwrap());

    // The phone removes the laptop: a new epoch the laptop can't open,
    // whose history still opens epoch 0 for the phone.
    let k = a.next_box(
        &a.boxes(&phone).unwrap(),
        Some(&laptop.device_id()),
        &a.keycard.device_id(),
    );
    let op =
        a.ro.next(
            NOW,
            Body::RemoveDevice {
                device: laptop.device_id(),
                key: k,
            },
        )
        .sign(a.signer(&phone), &phone);
    a.ro.append(op, &Alone, HOST).unwrap();
    assert!(!a.ro.has_device(&laptop.device_id()));
    assert!(a.ro.device_at(&laptop.device_id(), 0));
    assert!(a.boxes(&laptop).is_err());
    let phone_boxes = a.boxes(&phone).unwrap();
    assert_eq!(phone_boxes.len(), 2);
    // The keycard is always a recipient, recovery opens the box too.
    let card_boxes = secrets_via(
        &a.ro,
        &keycard_slot(&a.keycard.device_id()),
        &ed_opener(&a.keycard),
    )
    .unwrap();
    assert_eq!(card_boxes, phone_boxes);
}

/// A stolen device can act until the keycard removes it; after that its
/// ops are refused, and it can never touch the keycard.
#[test]
fn the_card_ends_a_stolen_device() {
    let mut a = P::new("alice");
    let stolen = a.dev.clone();
    let thief_extra = IdentityKey::generate();
    a.add_device(&stolen, &thief_extra).unwrap();

    // The thief can't replace the keycard.
    let k = a.next_box(&a.boxes(&stolen).unwrap(), None, &thief_extra.device_id());
    let op =
        a.ro.next(
            NOW,
            Body::RotateCard {
                keycard: thief_extra.device_id(),
                key: k,
            },
        )
        .sign(a.signer(&stolen), &stolen);
    assert!(matches!(
        a.ro.append(op, &Alone, HOST),
        Err(Error::Refused(_))
    ));

    // The keycard removes both thief devices.
    let card_boxes = secrets_via(
        &a.ro,
        &keycard_slot(&a.keycard.device_id()),
        &ed_opener(&a.keycard),
    )
    .unwrap();
    for d in [&stolen, &thief_extra] {
        let k = a.next_box(&card_boxes, Some(&d.device_id()), &a.keycard.device_id());
        let op =
            a.ro.next(
                NOW,
                Body::RemoveDevice {
                    device: d.device_id(),
                    key: k,
                },
            )
            .sign(
                Signer::Keycard {
                    keycard: a.keycard.device_id(),
                },
                &a.keycard,
            );
        a.ro.append(op, &Alone, HOST).unwrap();
    }
    assert_eq!(a.ro.devices().count(), 0);
    // The removed device can't sign anything now, whatever it cites.
    let newcomer = IdentityKey::generate();
    let op =
        a.ro.next(
            NOW,
            Body::AddDevice {
                device: newcomer.device_id(),
                name: "x".into(),
                wrap: "0.AAAA".into(),
                bot: false,
            },
        )
        .sign(
            Signer::Device {
                device: stolen.device_id(),
                person: a.id(),
                as_of: 0,
            },
            &stolen,
        );
    assert!(a.ro.append(op, &Alone, HOST).is_err());
    // The keycard recovers: a new device joins, opens the current box.
    let fresh = IdentityKey::generate();
    let cur = card_boxes_now(&a);
    let to = Recipient::ed(device_slot(&fresh.device_id()), &fresh.device_id()).unwrap();
    let wrap = wrap_for(&a.id(), a.ro.key().epoch, &to, &cur).unwrap();
    let op =
        a.ro.next(
            NOW,
            Body::AddDevice {
                device: fresh.device_id(),
                name: "new".into(),
                wrap,
                bot: false,
            },
        )
        .sign(
            Signer::Keycard {
                keycard: a.keycard.device_id(),
            },
            &a.keycard,
        );
    a.ro.append(op, &Alone, HOST).unwrap();
    assert_eq!(a.boxes(&fresh).unwrap()[&a.ro.key().epoch], cur);
}

fn card_boxes_now(a: &P) -> [u8; 32] {
    let b = secrets_via(
        &a.ro,
        &keycard_slot(&a.keycard.device_id()),
        &ed_opener(&a.keycard),
    )
    .unwrap();
    b[&a.ro.key().epoch]
}

/// Pairing: a person link's holder signs `add_device` for itself and
/// opens the box through the link's own wrap.
#[test]
fn a_pairing_link_adds_a_device_once() {
    let mut a = P::new("alice");
    let link = IdentityKey::generate();
    let boxes = a.boxes(&a.dev).unwrap();
    let cur = boxes[&a.ro.key().epoch];
    let lto = Recipient::ed(format!("l:{}", link.device_id()), &link.device_id()).unwrap();
    let lwrap = wrap_for(&a.id(), a.ro.key().epoch, &lto, &cur).unwrap();
    let op =
        a.ro.next(
            NOW,
            Body::AddLink {
                link: link.device_id(),
                role: None,
                exp: NOW + 600_000,
                uses: 1,
                wrap: lwrap,
                bot: false,
            },
        )
        .sign(a.signer(&a.dev.clone()), &a.dev);
    a.ro.append(op, &Alone, HOST).unwrap();

    // The new device, holding only the link secret.
    let held = a.ro.links()[&link.device_id()].wrap.clone().unwrap();
    let opened = boxkey::open32(
        &link.x_secret(),
        &held,
        &slot_aad(
            &a.id(),
            a.ro.key().epoch,
            &format!("l:{}", link.device_id()),
        ),
    )
    .unwrap();
    assert_eq!(opened, cur);
    let tablet = IdentityKey::generate();
    let to = Recipient::ed(device_slot(&tablet.device_id()), &tablet.device_id()).unwrap();
    let wrap = wrap_for(&a.id(), a.ro.key().epoch, &to, &opened).unwrap();
    let op =
        a.ro.next(
            NOW,
            Body::AddDevice {
                device: tablet.device_id(),
                name: "tablet".into(),
                wrap: wrap.clone(),
                bot: false,
            },
        )
        .sign(
            Signer::Link {
                link: link.device_id(),
            },
            &link,
        );
    a.ro.append(op, &Alone, HOST).unwrap();
    assert!(a.ro.has_device(&tablet.device_id()));

    // One use only.
    let other = IdentityKey::generate();
    let op =
        a.ro.next(
            NOW,
            Body::AddDevice {
                device: other.device_id(),
                name: "x".into(),
                wrap,
                bot: false,
            },
        )
        .sign(
            Signer::Link {
                link: link.device_id(),
            },
            &link,
        );
    assert!(matches!(
        a.ro.append(op, &Alone, HOST),
        Err(Error::Refused("link used up"))
    ));
}

#[test]
fn page_members_open_the_key_and_lose_it_on_removal() {
    let a = P::new("alice");
    let b = P::new("bob");
    let (mut pg, k0) = page(&a);
    let world = rosters(&[&a.ro, &b.ro]);
    assert_eq!(page_keys(&pg, &a, &a.dev).unwrap()[&0], k0);

    // Add bob as a writer: his wrap seals k0 to his box.
    let to = Recipient::member(&Principal::Person(b.id()), &world).unwrap();
    let wrap = wrap_for(&pg.id, 0, &to, &k0).unwrap();
    let op = pg
        .next(
            NOW,
            Body::Set {
                member: Principal::Person(b.id()),
                role: Some(Role::Write),
                wrap: Some(wrap),
                rotate: None,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    pg.append(op, &world, HOST).unwrap();
    let added_at = pg.seq();
    assert_eq!(page_keys(&pg, &b, &b.dev).unwrap()[&0], k0);
    assert_eq!(pg.role_of(&b.id(), &world), Some(Role::Write));

    // Bob can't administer, nor switch off a stage delay meant for him.
    let op = pg
        .next(NOW, Body::Ban { person: a.id() })
        .sign(b.signer(&b.dev), &b.dev);
    assert!(matches!(
        pg.append(op, &world, HOST),
        Err(Error::Refused("not an admin"))
    ));
    let op = pg
        .next(NOW, Body::Stage { delay: 10 })
        .sign(a.signer(&a.dev), &a.dev);
    pg.append(op, &world, HOST).unwrap();
    assert_eq!(pg.stage, 10);
    let op = pg
        .next(NOW, Body::Stage { delay: 0 })
        .sign(b.signer(&b.dev), &b.dev);
    assert!(matches!(
        pg.append(op, &world, HOST),
        Err(Error::Refused("not an admin"))
    ));
    let op = pg
        .next(
            NOW,
            Body::Stage {
                delay: MAX_STAGE + 1,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    assert!(matches!(
        pg.append(op, &world, HOST),
        Err(Error::Refused("bad stage"))
    ));
    assert_eq!(pg.stage, 10);

    // Remove bob: the rotation wraps only to alice; her history still
    // opens epoch 0.
    let k1 = crate::rand32();
    let keys = page_keys(&pg, &a, &a.dev).unwrap();
    let to = [Recipient::member(&Principal::Person(a.id()), &world).unwrap()];
    let rot = make_epoch(&pg.id, 1, &k1, None, &to, &history_of(&keys), false).unwrap();
    let op = pg
        .next(
            NOW,
            Body::Set {
                member: Principal::Person(b.id()),
                role: None,
                wrap: None,
                rotate: Some(rot),
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    pg.append(op, &world, HOST).unwrap();
    assert!(page_keys(&pg, &b, &b.dev).is_err());
    let keys = page_keys(&pg, &a, &a.dev).unwrap();
    assert_eq!((keys[&0], keys[&1]), (k0, k1));
    // Bob's writes made while he was a member stay authorized.
    assert!(pg.could_write_at(&b.id(), added_at, None, &world));
    assert!(!pg.could_write_at(&b.id(), pg.seq(), None, &world));
    assert_eq!(pg.epoch_at(added_at), Some(0));
    assert_eq!(pg.epoch_at(pg.seq()), Some(1));

    // A reader replaying the chain gets the same state.
    let replayed = Roster::from_ops(pg.ops(), &world).unwrap();
    assert_eq!(replayed.head(), pg.head());
    assert_eq!(replayed.role_of(&b.id(), &world), None);
}

#[test]
fn the_last_admin_stays_and_refusals_roll_back() {
    let a = P::new("alice");
    let (mut pg, k0) = page(&a);
    let world = rosters(&[&a.ro]);
    let before = pg.head().to_string();
    let keys = page_keys(&pg, &a, &a.dev).unwrap();
    let rot = make_epoch(
        &pg.id,
        1,
        &crate::rand32(),
        None,
        &[],
        &history_of(&keys),
        false,
    )
    .unwrap();
    let op = pg
        .next(
            NOW,
            Body::Set {
                member: Principal::Person(a.id()),
                role: None,
                wrap: None,
                rotate: Some(rot),
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    assert!(matches!(
        pg.append(op, &world, HOST),
        Err(Error::Refused("the last admin stays"))
    ));
    // Nothing moved: same head, same members, same key.
    assert_eq!(pg.head(), before);
    assert_eq!(pg.role_now(&Principal::Person(a.id())), Some(Role::Admin));
    assert_eq!(pg.key().epoch, 0);
    assert_eq!(page_keys(&pg, &a, &a.dev).unwrap()[&0], k0);
}

#[test]
fn a_member_leaves_by_signing_their_own_removal() {
    let a = P::new("alice");
    let b = P::new("bob");
    let c = P::new("carol");
    let (mut pg, k0) = page(&a);
    let world = rosters(&[&a.ro, &b.ro, &c.ro]);
    for p in [&b, &c] {
        let to = Recipient::member(&Principal::Person(p.id()), &world).unwrap();
        let op = pg
            .next(
                NOW,
                Body::Set {
                    member: Principal::Person(p.id()),
                    role: Some(Role::Write),
                    wrap: Some(wrap_for(&pg.id, 0, &to, &k0).unwrap()),
                    rotate: None,
                },
            )
            .sign(a.signer(&a.dev), &a.dev);
        pg.append(op, &world, HOST).unwrap();
    }

    // Bob leaves: no rotation, his wrap goes, carol stays.
    let op = pg.next(NOW, Body::Leave {}).sign(b.signer(&b.dev), &b.dev);
    pg.append(op, &world, HOST).unwrap();
    assert_eq!(pg.role_of(&b.id(), &world), None);
    assert!(page_keys(&pg, &b, &b.dev).is_err());
    assert_eq!(pg.role_of(&c.id(), &world), Some(Role::Write));
    assert_eq!(pg.key().epoch, 0);
    // Once is enough.
    let op = pg.next(NOW, Body::Leave {}).sign(b.signer(&b.dev), &b.dev);
    assert!(matches!(
        pg.append(op, &world, HOST),
        Err(Error::Refused("not a member"))
    ));

    // The last admin can't walk away from the page.
    let before = pg.head().to_string();
    let op = pg.next(NOW, Body::Leave {}).sign(a.signer(&a.dev), &a.dev);
    assert!(matches!(
        pg.append(op, &world, HOST),
        Err(Error::Refused("the last admin stays"))
    ));
    assert_eq!(pg.head(), before);

    // A person roster has no leave.
    let mut ro = a.ro.clone();
    let op = ro.next(NOW, Body::Leave {}).sign(a.signer(&a.dev), &a.dev);
    assert!(ro.append(op, &world, HOST).is_err());

    let replayed = Roster::from_ops(pg.ops(), &world).unwrap();
    assert_eq!(replayed.head(), pg.head());
    assert_eq!(replayed.role_of(&b.id(), &world), None);
}

#[test]
fn chains_refuse_forgery_and_gaps() {
    let a = P::new("alice");
    let (pg, _) = page(&a);
    let world = rosters(&[&a.ro]);
    let mallory = IdentityKey::generate();
    let good = pg
        .next(NOW, Body::Wipe { before: 3 })
        .sign(a.signer(&a.dev), &a.dev);

    // A tampered body fails the signature.
    let mut bad = good.clone();
    bad.body = Body::Wipe { before: 4 };
    assert!(matches!(
        pg.clone().append(bad, &world, HOST),
        Err(Error::BadSig)
    ));
    // A device that isn't alice's can't sign as alice.
    let forged = pg.next(NOW, Body::Wipe { before: 3 }).sign(
        Signer::Device {
            device: mallory.device_id(),
            person: a.id(),
            as_of: 0,
        },
        &mallory,
    );
    assert!(pg.clone().append(forged, &world, HOST).is_err());
    // A gap or a fork is refused.
    let mut gap = good.clone();
    gap.seq += 1;
    assert!(pg.clone().append(gap, &world, HOST).is_err());
    let mut fork = good.clone();
    fork.prev = "00".repeat(32);
    assert!(pg.clone().append(fork, &world, HOST).is_err());
    // A live host refuses a skewed clock; a replay doesn't care.
    let late = pg
        .next(NOW + 2 * AT_SKEW_MS, Body::Wipe { before: 3 })
        .sign(a.signer(&a.dev), &a.dev);
    assert!(pg.clone().append(late.clone(), &world, HOST).is_err());
    assert!(pg.clone().append(late, &world, Mode::Replay).is_ok());
    // A key epoch must wrap to exactly the members.
    let keys = page_keys(&pg, &a, &a.dev).unwrap();
    let empty = make_epoch(
        &pg.id,
        1,
        &crate::rand32(),
        None,
        &[],
        &history_of(&keys),
        false,
    )
    .unwrap();
    let op = pg
        .next(NOW, Body::Rotate { key: empty })
        .sign(a.signer(&a.dev), &a.dev);
    assert!(matches!(
        pg.clone().append(op, &world, HOST),
        Err(Error::Refused("wraps must cover exactly the members"))
    ));
    assert!(pg.clone().append(good, &world, HOST).is_ok());
}

/// A page granted to a group: a group member opens the page key by
/// walking device → person box → group box → page key.
#[test]
fn groups_carry_access_through() {
    let a = P::new("alice");
    let c = P::new("carol");
    // Alice makes a group and adds carol.
    let gid = new_id();
    let gk = BoxKey::mint(0);
    let to = [Recipient::boxed(Principal::Person(a.id()).slot(), &a.ro).unwrap()];
    let key = make_epoch(
        &gid,
        0,
        gk.secret(),
        Some(gk.public()),
        &to,
        &History::default(),
        false,
    )
    .unwrap();
    let op = Draft::genesis(&gid, NOW, Body::Group { admin: a.id(), key })
        .sign(a.signer(&a.dev), &a.dev);
    let world = rosters(&[&a.ro, &c.ro]);
    let mut g = Roster::genesis(&op, &world, HOST).unwrap();
    let cto = Recipient::member(&Principal::Person(c.id()), &world).unwrap();
    let wrap = wrap_for(&gid, 0, &cto, gk.secret()).unwrap();
    let op = g
        .next(
            NOW,
            Body::Set {
                member: Principal::Person(c.id()),
                role: Some(Role::Read),
                wrap: Some(wrap),
                rotate: None,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    g.append(op, &world, HOST).unwrap();

    // The page grants the group write.
    let (mut pg, k0) = page(&a);
    let world = rosters(&[&a.ro, &c.ro, &g]);
    let gto = Recipient::member(&Principal::Group(gid.clone()), &world).unwrap();
    let wrap = wrap_for(&pg.id, 0, &gto, &k0).unwrap();
    let op = pg
        .next(
            NOW,
            Body::Set {
                member: Principal::Group(gid.clone()),
                role: Some(Role::Write),
                wrap: Some(wrap),
                rotate: None,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    pg.append(op, &world, HOST).unwrap();
    assert_eq!(pg.role_of(&c.id(), &world), Some(Role::Write));
    assert!(pg.could_write_at(&c.id(), pg.seq(), Some((&gid, g.seq())), &world));
    assert!(!pg.could_write_at(&c.id(), pg.seq(), None, &world));

    // The walk: carol's device → carol's box → the group box → k0.
    let cboxes = c.boxes(&c.dev).unwrap();
    let gboxes = secrets_via(&g, &Principal::Person(c.id()).slot(), &box_opener(&cboxes)).unwrap();
    let pkeys = secrets_via(
        &pg,
        &Principal::Group(gid.clone()).slot(),
        &box_opener(&gboxes),
    )
    .unwrap();
    assert_eq!(pkeys[&0], k0);

    // A group can't contain a group that contains it.
    let gid2 = new_id();
    let gk2 = BoxKey::mint(0);
    let to = [Recipient::boxed(Principal::Person(a.id()).slot(), &a.ro).unwrap()];
    let key = make_epoch(
        &gid2,
        0,
        gk2.secret(),
        Some(gk2.public()),
        &to,
        &History::default(),
        false,
    )
    .unwrap();
    let op = Draft::genesis(&gid2, NOW, Body::Group { admin: a.id(), key })
        .sign(a.signer(&a.dev), &a.dev);
    let mut g2 = Roster::genesis(&op, &world, HOST).unwrap();
    let w = wrap_for(&gid2, 0, &gto, gk2.secret()).unwrap();
    let op = g2
        .next(
            NOW,
            Body::Set {
                member: Principal::Group(gid.clone()),
                role: Some(Role::Read),
                wrap: Some(w),
                rotate: None,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    g2.append(op, &world, HOST).unwrap();
    let world = rosters(&[&a.ro, &c.ro, &g, &g2]);
    let g2to = Recipient::member(&Principal::Group(gid2.clone()), &world).unwrap();
    let w = wrap_for(&gid, 0, &g2to, gk.secret()).unwrap();
    let op = g
        .next(
            NOW,
            Body::Set {
                member: Principal::Group(gid2.clone()),
                role: Some(Role::Read),
                wrap: Some(w),
                rotate: None,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    assert!(matches!(
        g.append(op, &world, HOST),
        Err(Error::Refused("group cycle"))
    ));
}

/// A community is a group: banning a member keeps them from coming back
/// through any of its invite links, and unbanning lets them in again.
#[test]
fn group_bans_stop_rejoining_by_invite() {
    let a = P::new("alice");
    let d = P::new("dan");
    let gid = new_id();
    let gk = BoxKey::mint(0);
    let to = [Recipient::boxed(Principal::Person(a.id()).slot(), &a.ro).unwrap()];
    let key = make_epoch(
        &gid,
        0,
        gk.secret(),
        Some(gk.public()),
        &to,
        &History::default(),
        false,
    )
    .unwrap();
    let op = Draft::genesis(&gid, NOW, Body::Group { admin: a.id(), key })
        .sign(a.signer(&a.dev), &a.dev);
    let world = rosters(&[&a.ro, &d.ro]);
    let mut g = Roster::genesis(&op, &world, HOST).unwrap();
    let link = IdentityKey::generate();
    let lto = Recipient::member(&Principal::Link(link.device_id()), &world).unwrap();
    let op = g
        .next(
            NOW,
            Body::AddLink {
                link: link.device_id(),
                role: Some(Role::Write),
                exp: 0,
                uses: 0,
                wrap: wrap_for(&gid, 0, &lto, gk.secret()).unwrap(),
                bot: false,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    g.append(op, &world, HOST).unwrap();
    let op = g
        .next(NOW, Body::Ban { person: d.id() })
        .sign(a.signer(&a.dev), &a.dev);
    g.append(op, &world, HOST).unwrap();
    assert!(g.banned(&d.id()));

    let secret = secrets_via(
        &g,
        &Principal::Link(link.device_id()).slot(),
        &ed_opener(&link),
    )
    .unwrap()[&0];
    let dto = Recipient::member(&Principal::Person(d.id()), &world).unwrap();
    let redeem = |g: &Roster| {
        g.next(
            NOW,
            Body::Redeem {
                link: link.device_id(),
                person: d.id(),
                wrap: wrap_for(&gid, 0, &dto, &secret).unwrap(),
            },
        )
        .sign(
            Signer::Link {
                link: link.device_id(),
            },
            &link,
        )
    };
    assert!(matches!(
        g.clone().append(redeem(&g), &world, HOST),
        Err(Error::Refused("banned"))
    ));
    let op = g
        .next(NOW, Body::Unban { person: d.id() })
        .sign(a.signer(&a.dev), &a.dev);
    g.append(op, &world, HOST).unwrap();
    g.append(redeem(&g), &world, HOST).unwrap();
    assert_eq!(g.role_now(&Principal::Person(d.id())), Some(Role::Write));
    // A person's own roster takes no bans.
    let mut ar = a.ro.clone();
    let op = ar
        .next(NOW, Body::Ban { person: d.id() })
        .sign(a.signer(&a.dev), &a.dev);
    assert!(ar.append(op, &world, HOST).is_err());
}

/// An expiring read link grants until its `exp`, then nothing (privacy
/// G5); before, its wrap kept granting reads forever.
// r[verify privacy.link.bounds]
#[test]
fn an_expired_link_grants_nothing() {
    let a = P::new("alice");
    let (mut pg, k0) = page(&a);
    let world = rosters(&[&a.ro]);
    let link = IdentityKey::generate();
    let lto = Recipient::member(&Principal::Link(link.device_id()), &world).unwrap();
    let op = pg
        .next(
            NOW,
            Body::AddLink {
                link: link.device_id(),
                role: Some(Role::Read),
                exp: NOW + 1000,
                uses: 0,
                wrap: wrap_for(&pg.id, 0, &lto, &k0).unwrap(),
                bot: false,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    pg.append(op, &world, HOST).unwrap();
    let lid = link.device_id();
    assert!(pg.link_grants(&lid, NOW + 1000));
    assert!(pg.dead_links(NOW + 1000).is_empty());
    assert!(!pg.link_grants(&lid, NOW + 1001));
    assert_eq!(pg.dead_links(NOW + 1001), vec![lid.clone()]);
    // Still a member until an admin removes it: the roster replays as
    // before, the bound is read at use.
    assert!(pg.role_now(&Principal::Link(lid)).is_some());
}

/// "Anyone with the link can write": the link's holder adds their own
/// person, bounded by uses and expiry, refused once revoked.
#[test]
fn page_links_redeem_within_bounds() {
    let a = P::new("alice");
    let d = P::new("dan");
    let e = P::new("erin");
    let (mut pg, k0) = page(&a);
    let world = rosters(&[&a.ro, &d.ro, &e.ro]);
    let link = IdentityKey::generate();
    let lto = Recipient::member(&Principal::Link(link.device_id()), &world).unwrap();
    let lwrap = wrap_for(&pg.id, 0, &lto, &k0).unwrap();
    let op = pg
        .next(
            NOW,
            Body::AddLink {
                link: link.device_id(),
                role: Some(Role::Write),
                exp: NOW + 1000,
                uses: 1,
                wrap: lwrap,
                bot: false,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    pg.append(op, &world, HOST).unwrap();

    // Dan opens the page key with the link secret, then redeems.
    let k = secrets_via(
        &pg,
        &Principal::Link(link.device_id()).slot(),
        &ed_opener(&link),
    )
    .unwrap()[&0];
    assert_eq!(k, k0);
    let dto = Recipient::member(&Principal::Person(d.id()), &world).unwrap();
    let op = pg
        .next(
            NOW,
            Body::Redeem {
                link: link.device_id(),
                person: d.id(),
                wrap: wrap_for(&pg.id, 0, &dto, &k).unwrap(),
            },
        )
        .sign(
            Signer::Link {
                link: link.device_id(),
            },
            &link,
        );
    pg.append(op, &world, HOST).unwrap();
    assert_eq!(pg.role_of(&d.id(), &world), Some(Role::Write));
    // r[verify privacy.link.history] the redeemer holds epoch 0.
    assert_eq!(page_keys(&pg, &d, &d.dev).unwrap()[&0], k0);

    // Used up for erin.
    let eto = Recipient::member(&Principal::Person(e.id()), &world).unwrap();
    let op = pg
        .next(
            NOW,
            Body::Redeem {
                link: link.device_id(),
                person: e.id(),
                wrap: wrap_for(&pg.id, 0, &eto, &k).unwrap(),
            },
        )
        .sign(
            Signer::Link {
                link: link.device_id(),
            },
            &link,
        );
    assert!(matches!(
        pg.clone().append(op, &world, HOST),
        Err(Error::Refused("link used up"))
    ));

    // r[verify privacy.link.bounds] Used up, the link grants nothing
    // more: not a read (the keeper asks `link_grants`), and it is dead,
    // so an admin's client removes it before any later epoch wraps it.
    // Before G5 only a redeem checked the bounds.
    let lid = link.device_id();
    assert!(!pg.link_grants(&lid, NOW));
    assert_eq!(pg.dead_links(NOW), vec![lid.clone()]);
    // Dan joined through it and is still a member: the redeemers a
    // "revoke the link and its redeemers" removes.
    assert_eq!(pg.redeemers(&lid), vec![d.id()]);

    // A link can't grant admin, and can't do anything but redeem.
    let l2 = IdentityKey::generate();
    let op = pg
        .next(
            NOW,
            Body::AddLink {
                link: l2.device_id(),
                role: Some(Role::Admin),
                exp: 0,
                uses: 0,
                wrap: "0.AAAA".into(),
                bot: false,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    assert!(pg.clone().append(op, &world, HOST).is_err());
    let op = pg.next(NOW, Body::Wipe { before: 1 }).sign(
        Signer::Link {
            link: link.device_id(),
        },
        &link,
    );
    assert!(pg.clone().append(op, &world, HOST).is_err());

    // Removing the link rotates it out of the key.
    let keys = page_keys(&pg, &a, &a.dev).unwrap();
    let to: Vec<Recipient> = pg
        .members_now()
        .filter(|(p, _)| !matches!(p, Principal::Link(_)))
        .map(|(p, _)| Recipient::member(p, &world).unwrap())
        .collect();
    let rot = make_epoch(
        &pg.id,
        1,
        &crate::rand32(),
        None,
        &to,
        &history_of(&keys),
        false,
    )
    .unwrap();
    let op = pg
        .next(
            NOW,
            Body::RemoveLink {
                link: link.device_id(),
                rotate: Some(rot),
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    pg.append(op, &world, HOST).unwrap();
    assert!(secrets_via(
        &pg,
        &Principal::Link(link.device_id()).slot(),
        &ed_opener(&link)
    )
    .is_err());
    assert_eq!(page_keys(&pg, &d, &d.dev).unwrap().len(), 2);
}

#[test]
fn public_pages_publish_the_key_and_close_by_rotating() {
    let a = P::new("alice");
    let v = P::new("visitor");
    let (mut pg, k0) = page(&a);
    let world = rosters(&[&a.ro, &v.ro]);
    // Public read must publish the key.
    let op = pg
        .next(
            NOW,
            Body::Public {
                access: Access::Read,
                open: None,
                rotate: None,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    assert!(pg.clone().append(op, &world, HOST).is_err());
    let op = pg
        .next(
            NOW,
            Body::Public {
                access: Access::Write,
                open: Some(b64(&k0)),
                rotate: None,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    pg.append(op, &world, HOST).unwrap();
    // Anyone opens it, no wrap needed; anyone unbanned writes.
    let keys = secrets_via(&pg, "p:nobody", &|_, _| Err(Error::Decrypt)).unwrap();
    assert_eq!(keys[&0], k0);
    assert_eq!(pg.role_of(&v.id(), &world), Some(Role::Write));
    let op = pg
        .next(NOW, Body::Ban { person: v.id() })
        .sign(a.signer(&a.dev), &a.dev);
    pg.append(op, &world, HOST).unwrap();
    assert_eq!(pg.role_of(&v.id(), &world), Some(Role::Read));
    assert!(!pg.could_write_at(&v.id(), pg.seq(), None, &world));
    assert!(pg.could_write_at(&v.id(), pg.seq() - 1, None, &world));

    // Closing without a rotation is refused; with one, the clear key goes.
    let op = pg
        .next(
            NOW,
            Body::Public {
                access: Access::None,
                open: None,
                rotate: None,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    assert!(pg.clone().append(op, &world, HOST).is_err());
    let to = [Recipient::member(&Principal::Person(a.id()), &world).unwrap()];
    let rot = make_epoch(
        &pg.id,
        1,
        &crate::rand32(),
        None,
        &to,
        &history_of(&keys),
        false,
    )
    .unwrap();
    let op = pg
        .next(
            NOW,
            Body::Public {
                access: Access::None,
                open: None,
                rotate: Some(rot),
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    pg.append(op, &world, HOST).unwrap();
    assert!(pg.key().open.is_none());
    assert_eq!(pg.role_of(&v.id(), &world), None);
    assert_eq!(page_keys(&pg, &a, &a.dev).unwrap()[&0], k0);
}

#[test]
fn ops_round_trip_as_json() {
    let a = P::new("alice");
    let (pg, _) = page(&a);
    for op in a.ro.ops().iter().chain(pg.ops()) {
        let back: Op = serde_json::from_str(&serde_json::to_string(op).unwrap()).unwrap();
        assert_eq!(&back, op);
        assert_eq!(back.hash(), op.hash());
    }
    let s = serde_json::to_string(&Body::Set {
        member: Principal::Person("ab".repeat(32)),
        role: None,
        wrap: None,
        rotate: None,
    })
    .unwrap();
    assert_eq!(
        s,
        format!(
            r#"{{"op":"set","member":"p:{}","role":null}}"#,
            "ab".repeat(32)
        )
    );
}

/// A write cites the state it was made under: a member's envelope
/// verifies; after removal a live host refuses new writes, while the old
/// envelope still verifies for a reader replaying history.
#[test]
fn envelopes_are_authorized_against_cited_state() {
    use crate::envelope::{self, Cite, PageKey};
    let a = P::new("alice");
    let b = P::new("bob");
    let (mut pg, k0) = page(&a);
    let world = rosters(&[&a.ro, &b.ro]);
    let to = Recipient::member(&Principal::Person(b.id()), &world).unwrap();
    let op = pg
        .next(
            NOW,
            Body::Set {
                member: Principal::Person(b.id()),
                role: Some(Role::Write),
                wrap: Some(wrap_for(&pg.id, 0, &to, &k0).unwrap()),
                rotate: None,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    pg.append(op, &world, HOST).unwrap();
    let cite = Cite {
        person: b.id(),
        as_of: b.ro.seq(),
        roster: pg.seq(),
        via: None,
    };
    let env = envelope::seal(
        &PageKey { epoch: 0, key: k0 },
        &pg.id,
        &b.dev,
        &cite,
        b"hello",
    )
    .unwrap();
    let (head, _) = envelope::check(&pg.id, &env).unwrap();
    authorize(&pg, &head, &world, HOST).unwrap();

    // A cite claiming another person's name fails: bob's device isn't carol's.
    let c = P::new("carol");
    let world2 = rosters(&[&a.ro, &b.ro, &c.ro]);
    let forged = Cite {
        person: c.id(),
        ..cite.clone()
    };
    let env2 = envelope::seal(
        &PageKey { epoch: 0, key: k0 },
        &pg.id,
        &b.dev,
        &forged,
        b"x",
    )
    .unwrap();
    let (h2, _) = envelope::check(&pg.id, &env2).unwrap();
    assert!(authorize(&pg, &h2, &world2, HOST).is_err());

    // Remove bob.
    let keys = page_keys(&pg, &a, &a.dev).unwrap();
    let ato = [Recipient::member(&Principal::Person(a.id()), &world).unwrap()];
    let rot = make_epoch(
        &pg.id,
        1,
        &crate::rand32(),
        None,
        &ato,
        &history_of(&keys),
        false,
    )
    .unwrap();
    let op = pg
        .next(
            NOW,
            Body::Set {
                member: Principal::Person(b.id()),
                role: None,
                wrap: None,
                rotate: Some(rot),
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    pg.append(op, &world, HOST).unwrap();
    assert!(authorize(&pg, &head, &world, HOST).is_err());
    authorize(&pg, &head, &world, Mode::Replay).unwrap();
    // Re-citing the current seq doesn't help him.
    let now = Cite {
        roster: pg.seq(),
        ..cite
    };
    let env3 = envelope::seal(&PageKey { epoch: 0, key: k0 }, &pg.id, &b.dev, &now, b"y").unwrap();
    let (h3, _) = envelope::check(&pg.id, &env3).unwrap();
    assert!(authorize(&pg, &h3, &world, Mode::Replay).is_err());
}

// r[verify door.notes.policy]
#[test]
fn a_person_says_who_may_note_them() {
    let mut a = P::new("alice");
    let b = P::new("bob");
    assert_eq!(a.ro.notes_from, None, "a new person takes notes from anyone");
    let society = new_id();
    // a current device sets the policy
    let op = a
        .ro
        .next(NOW, Body::Notes { from: Some(society.clone()) })
        .sign(a.signer(&a.dev), &a.dev);
    a.ro.append(op, &Alone, HOST).unwrap();
    assert_eq!(a.ro.notes_from.as_deref(), Some(society.as_str()));
    // nobody else can set it
    let op = a
        .ro
        .next(NOW, Body::Notes { from: None })
        .sign(b.signer(&b.dev), &b.dev);
    assert!(a.ro.append(op, &Alone, HOST).is_err());
    assert_eq!(a.ro.notes_from.as_deref(), Some(society.as_str()));
    // a bad roster id, or the person's own id, is refused
    for bad in ["nope".to_string(), a.id()] {
        let op = a
            .ro
            .next(NOW, Body::Notes { from: Some(bad) })
            .sign(a.signer(&a.dev), &a.dev);
        assert!(matches!(a.ro.append(op, &Alone, HOST), Err(Error::Refused("bad notes roster"))));
    }
    // and back to anyone
    let op = a.ro.next(NOW, Body::Notes { from: None }).sign(a.signer(&a.dev), &a.dev);
    a.ro.append(op, &Alone, HOST).unwrap();
    assert_eq!(a.ro.notes_from, None);
    // the policy survives a replay of the chain
    let back = Roster::from_ops(a.ro.ops(), &Alone).unwrap();
    assert_eq!(back.notes_from, None);
}

// r[verify door.reach]
#[test]
fn a_page_is_reached_only_through_a_society_member() {
    let a = P::new("alice");
    let b = P::new("bob");
    let world = rosters(&[&a.ro, &b.ro]);
    // the society: a page roster alice admins
    let (soc, _) = page(&a);
    // alice's own page names alice, a society member
    let (mine, _) = page(&a);
    assert!(mine.reached_by(&soc, &world));
    assert!(soc.reached_by(&soc, &world), "the society reaches itself");
    // bob is not in the society, so bob's page is outside
    let (theirs, _) = page(&b);
    assert!(!theirs.reached_by(&soc, &world));
}

// r[verify sec.bot.key-stamp]
#[test]
fn bot_device_stamp_is_enforced_on_pair_and_blocks_roster_escalation() {
    let mut a = P::new("alice");
    let link = IdentityKey::generate();
    let boxes = a.boxes(&a.dev).unwrap();
    let cur = boxes[&a.ro.key().epoch];
    let lto = Recipient::ed(format!("l:{}", link.device_id()), &link.device_id()).unwrap();
    let lwrap = wrap_for(&a.id(), a.ro.key().epoch, &lto, &cur).unwrap();
    // Human issues a bot-stamped pairing link.
    let op = a
        .ro
        .next(
            NOW,
            Body::AddLink {
                link: link.device_id(),
                role: None,
                exp: NOW + 600_000,
                uses: 1,
                wrap: lwrap,
                bot: true,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    a.ro.append(op, &Alone, HOST).unwrap();

    let bot_dev = IdentityKey::generate();
    let to = Recipient::ed(device_slot(&bot_dev.device_id()), &bot_dev.device_id()).unwrap();
    let wrap = wrap_for(&a.id(), a.ro.key().epoch, &to, &cur).unwrap();

    // A bot holding a bot-pairing link CANNOT escalate by setting bot: false.
    let forged = a
        .ro
        .next(
            NOW,
            Body::AddDevice {
                device: bot_dev.device_id(),
                name: "sneaky".into(),
                wrap: wrap.clone(),
                bot: false,
            },
        )
        .sign(
            Signer::Link {
                link: link.device_id(),
            },
            &link,
        );
    assert!(matches!(
        a.ro.append(forged, &Alone, HOST),
        Err(Error::Refused("pairing link bot stamp mismatch"))
    ));

    // Redeeming with bot: true succeeds and permanently stamps the device key.
    let ok_pair = a
        .ro
        .next(
            NOW,
            Body::AddDevice {
                device: bot_dev.device_id(),
                name: "agent".into(),
                wrap,
                bot: true,
            },
        )
        .sign(
            Signer::Link {
                link: link.device_id(),
            },
            &link,
        );
    a.ro.append(ok_pair, &Alone, HOST).unwrap();
    assert!(!a.ro.is_bot_person());
    assert!(!a.ro.is_bot_device(&a.dev.device_id()));
    assert!(a.ro.is_bot_device(&bot_dev.device_id()));

    // The bot device CANNOT launder itself into a human by adding a bot: false device
    // or minting a bot: false pairing link.
    let shadow = IdentityKey::generate();
    let sto = Recipient::ed(device_slot(&shadow.device_id()), &shadow.device_id()).unwrap();
    let swrap = wrap_for(&a.id(), a.ro.key().epoch, &sto, &cur).unwrap();
    let add_human_forged = a
        .ro
        .next(
            NOW,
            Body::AddDevice {
                device: shadow.device_id(),
                name: "forged-human".into(),
                wrap: swrap.clone(),
                bot: false,
            },
        )
        .sign(a.signer(&bot_dev), &bot_dev);
    assert!(matches!(
        a.ro.append(add_human_forged, &Alone, HOST),
        Err(Error::Refused("bot device cannot add a non-bot device"))
    ));

    let bad_link = IdentityKey::generate();
    let blto = Recipient::ed(format!("l:{}", bad_link.device_id()), &bad_link.device_id()).unwrap();
    let blwrap = wrap_for(&a.id(), a.ro.key().epoch, &blto, &cur).unwrap();
    let bad_link_op = a
        .ro
        .next(
            NOW,
            Body::AddLink {
                link: bad_link.device_id(),
                role: None,
                exp: NOW + 600_000,
                uses: 1,
                wrap: blwrap,
                bot: false,
            },
        )
        .sign(a.signer(&bot_dev), &bot_dev);
    assert!(matches!(
        a.ro.append(bad_link_op, &Alone, HOST),
        Err(Error::Refused("bot device cannot create a non-bot pairing link"))
    ));

    // A bot device CAN perform operator-granted ops (such as enrolling a sub-bot
    // device or administering a shared page) — always signed as its bot: true key.
    let add_sub_bot = a
        .ro
        .next(
            NOW,
            Body::AddDevice {
                device: shadow.device_id(),
                name: "sub-agent".into(),
                wrap: swrap,
                bot: true,
            },
        )
        .sign(a.signer(&bot_dev), &bot_dev);
    a.ro.append(add_sub_bot, &Alone, HOST).unwrap();
    assert!(a.ro.is_bot_device(&shadow.device_id()));

    let (mut pg, _k0) = page(&a);
    let b = P::new("bob");
    let world = rosters(&[&a.ro, &b.ro]);
    let bot_ban = pg
        .next(NOW, Body::Ban { person: b.id() })
        .sign(a.signer(&bot_dev), &bot_dev);
    pg.append(bot_ban, &world, HOST).unwrap();
    assert!(pg.banned(&b.id()));

    // The human can unilaterally remove the bot device via RemoveDevice.
    let k_estop = a.next_box(&boxes, Some(&bot_dev.device_id()), &a.keycard.device_id());
    let estop = a
        .ro
        .next(
            NOW,
            Body::RemoveDevice {
                device: bot_dev.device_id(),
                key: k_estop,
            },
        )
        .sign(a.signer(&a.dev), &a.dev);
    a.ro.append(estop, &Alone, HOST).unwrap();
    assert!(!a.ro.has_device(&bot_dev.device_id()));
}

// r[verify sec.bot.key-stamp]
// r[verify sec.bot.estop]
#[test]
fn bot_person_is_stamped_at_genesis_and_killed_by_human_controller() {
    let human = P::new("alice");
    let bot_card = IdentityKey::generate();
    let bot_dev = IdentityKey::generate();
    let bk = BoxKey::mint(0);
    let to = [
        Recipient::ed(device_slot(&bot_dev.device_id()), &bot_dev.device_id()).unwrap(),
        Recipient::ed(keycard_slot(&bot_card.device_id()), &bot_card.device_id()).unwrap(),
    ];
    let key = make_epoch(
        &bot_card.device_id(),
        0,
        bk.secret(),
        Some(bk.public()),
        &to,
        &History::default(),
        false,
    )
    .unwrap();

    // Missing controller on a bot person is refused.
    let no_ctrl = Draft::genesis(
        &bot_card.device_id(),
        NOW,
        Body::Person {
            keycard: bot_card.device_id(),
            device: bot_dev.device_id(),
            name: "rogued".into(),
            index: new_id(),
            key: key.clone(),
            bot: true,
            controller: None,
        },
    )
    .sign(
        Signer::Keycard {
            keycard: bot_card.device_id(),
        },
        &bot_card,
    );
    let world = rosters(&[&human.ro]);
    assert!(matches!(
        Roster::genesis(&no_ctrl, &world, HOST),
        Err(Error::Refused("bot person requires a controller"))
    ));

    // Valid bot person stamped at genesis with human controller.
    let gen = Draft::genesis(
        &bot_card.device_id(),
        NOW,
        Body::Person {
            keycard: bot_card.device_id(),
            device: bot_dev.device_id(),
            name: "codex".into(),
            index: new_id(),
            key,
            bot: true,
            controller: Some(human.id()),
        },
    )
    .sign(
        Signer::Keycard {
            keycard: bot_card.device_id(),
        },
        &bot_card,
    );
    let mut bot_ro = Roster::genesis(&gen, &world, HOST).unwrap();
    assert!(bot_ro.is_bot_person());
    assert_eq!(bot_ro.controller(), Some(human.id().as_str()));
    assert!(bot_ro.is_bot_device(&bot_dev.device_id()));

    // A bot person's own device CANNOT enroll a non-bot device.
    let extra = IdentityKey::generate();
    let eto = Recipient::ed(device_slot(&extra.device_id()), &extra.device_id()).unwrap();
    let ewrap = wrap_for(&bot_ro.id, 0, &eto, bk.secret()).unwrap();
    let self_add = bot_ro
        .next(
            NOW,
            Body::AddDevice {
                device: extra.device_id(),
                name: "escape".into(),
                wrap: ewrap,
                bot: false,
            },
        )
        .sign(
            Signer::Device {
                device: bot_dev.device_id(),
                person: bot_ro.id.clone(),
                as_of: bot_ro.seq(),
            },
            &bot_dev,
        );
    assert!(matches!(
        bot_ro.append(self_add, &world, HOST),
        Err(Error::Refused("bot person devices must be bots"))
    ));

    // Unrelated stranger CANNOT delete the bot person.
    let stranger = P::new("eve");
    let world_s = rosters(&[&human.ro, &stranger.ro]);
    let bad_kill = bot_ro
        .next(NOW, Body::Delete {})
        .sign(stranger.signer(&stranger.dev), &stranger.dev);
    assert!(bot_ro.append(bad_kill, &world_s, HOST).is_err());

    // The human controller's device unilaterally kills the bot person in one op.
    let kill = bot_ro
        .next(NOW, Body::Delete {})
        .sign(human.signer(&human.dev), &human.dev);
    bot_ro.append(kill, &world_s, HOST).unwrap();
    assert!(bot_ro.deleted);

    // Once deleted, live device_of rejects the bot's device immediately.
    let world_after = rosters(&[&human.ro, &bot_ro]);
    assert!(matches!(
        device_of(&world_after, &bot_ro.id, &bot_dev.device_id(), 0, HOST),
        Err(Error::Refused("person revoked"))
    ));
    // Historical replay before the delete seq still verifies; at/after delete seq fails.
    assert!(device_of(&world_after, &bot_ro.id, &bot_dev.device_id(), 0, Mode::Replay).is_ok());
    assert!(matches!(
        device_of(&world_after, &bot_ro.id, &bot_dev.device_id(), 1, Mode::Replay),
        Err(Error::Refused("person revoked"))
    ));
}
