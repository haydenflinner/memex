use super::*;
use literate_seal::boxkey::{BoxKey, History};
use literate_seal::roster::{
    self, device_slot, keycard_slot, Body, Draft, Recipient, Roster, Signer,
};
use std::collections::BTreeMap;

const NOW: u64 = 1_700_000_000_000;
const HOST: Mode = Mode::Host { now: NOW };

fn person() -> (IdentityKey, Roster) {
    let card = IdentityKey::generate();
    let dev = IdentityKey::generate();
    let bk = BoxKey::mint(0);
    let to = [
        Recipient::ed(device_slot(&dev.device_id()), &dev.device_id()).unwrap(),
        Recipient::ed(keycard_slot(&card.device_id()), &card.device_id()).unwrap(),
    ];
    let key = roster::make_epoch(
        &card.device_id(),
        0,
        bk.secret(),
        Some(bk.public()),
        &to,
        &History::default(),
        false,
    )
    .unwrap();
    let op = Draft::genesis(
        &card.device_id(),
        NOW,
        Body::Person {
            keycard: card.device_id(),
            device: dev.device_id(),
            name: "d".into(),
            index: roster::new_id(),
            key,
            bot: false,
            controller: None,
        },
    )
    .sign(
        Signer::Keycard {
            keycard: card.device_id(),
        },
        &card,
    );
    (dev, Roster::genesis(&op, &roster::Alone, HOST).unwrap())
}

#[test]
fn canonical_forms() {
    assert_eq!(canon_handle("  @Alice ").as_deref(), Some("alice"));
    assert_eq!(canon_handle("björk").as_deref(), Some("björk"));
    assert_eq!(canon_handle("two words"), None);
    assert_eq!(canon_handle("a/b"), None);
    // A handle caps under an id's 64 chars, so no handle reads as an id.
    assert_ne!(canon_handle(&"ab".repeat(32)), Some("ab".repeat(32)));
    assert_eq!(canon_name(" My Page ").as_deref(), Some("my page"));
    assert_eq!(canon_name("-x"), None);
    let w = parse_wire("@Alice/Garden").unwrap();
    assert_eq!(
        (w.ns.as_str(), w.name.as_str(), w.abs),
        ("alice", "garden", false)
    );
    let id = "cd".repeat(32);
    let w = parse_wire(&format!("@{}/x", id.to_uppercase())).unwrap();
    assert!(w.abs && w.ns == id);
    assert_eq!(wire_string(&parse_wire("tour").unwrap()), "tour");
    assert_eq!(
        cap16(&"é".repeat(60), MAX_HANDLE).encode_utf16().count(),
        MAX_HANDLE
    );
}

#[test]
fn reserved_handles_match_by_skeleton() {
    // r[verify handle.reserved]
    assert!(is_reserved_handle("admin"));
    assert!(is_reserved_handle("nina.family"));
    assert!(is_reserved_handle("n-i-n-a"));
    assert!(is_reserved_handle("sup_port"));
    assert!(!is_reserved_handle("ninja"));
    assert!(!is_reserved_handle("alice"));
    // Every entry is already a canonical skeleton.
    for h in RESERVED_HANDLES {
        assert_eq!(canon_handle(h).as_deref(), Some(*h));
        assert_eq!(handle_skeleton(h), *h);
    }
    // The list is sorted and has no doubles (`reserved.rs`).
    assert!(RESERVED_HANDLES.windows(2).all(|w| w[0] < w[1]));
    // Words a site gives a meaning, from the public lists and our own.
    // r[verify nav.addr.reserved]
    for h in ["about", "admin", "blog", "login", "owner", "root", "settings", "www", "world", "assets", "games"] {
        assert!(is_reserved_handle(h), "{h}");
    }
    // An ordinary name is still free.
    for h in ["alice", "bob", "devon", "moose", "georgie"] {
        assert!(!is_reserved_handle(h), "{h}");
    }
    // Look-alikes of a reserved word are reserved too.
    // r[verify handle.confusable]
    assert!(is_reserved_handle("adm1n"));
    assert!(is_reserved_handle("n1na"));
    assert!(is_reserved_handle("rnod"));
    assert!(is_reserved_handle("supp0rt"));
}

#[test]
fn new_handles_are_ascii() {
    // r[verify handle.ascii]
    assert!(new_handle_ok("alice").is_ok());
    assert!(new_handle_ok("a.b_c~d'e-f9").is_ok());
    assert!(new_handle_ok("9lives").is_ok());
    // A Cyrillic і, a Greek ο, an accent: canonical, but not new.
    for h in ["nіna", "bοb", "björk"] {
        assert_eq!(canon_handle(h).as_deref(), Some(h));
        assert!(new_handle_ok(h).is_err(), "{h}");
    }
    assert!(new_handle_ok("-x").is_err());
    assert!(new_handle_ok("").is_err());
    assert!(new_handle_ok("Alice").is_err());
}

#[test]
fn look_alikes_share_a_skeleton() {
    // r[verify handle.confusable]
    let same = [
        ("m", "rn"),
        ("modern", "rnodern"),
        ("wave", "vvave"),
        ("bob", "b0b"),
        ("bill", "b1ll"),
        ("bill", "biii"),
        ("nina", "nіna"),
        ("nina", "n.i.n.a"),
        ("pop", "рор"),
    ];
    for (a, b) in same {
        assert_eq!(confusable_skeleton(a), confusable_skeleton(b), "{a} vs {b}");
    }
    let differ = [("alice", "alicia"), ("bob", "rob"), ("m", "n"), ("cat", "cot")];
    for (a, b) in differ {
        assert_ne!(confusable_skeleton(a), confusable_skeleton(b), "{a} vs {b}");
    }
}

#[test]
fn handles_are_first_come_and_signed_by_the_person() {
    let (alice_dev, alice) = person();
    let (bob_dev, bob) = person();
    let world: BTreeMap<String, Roster> = [
        (alice.id.clone(), alice.clone()),
        (bob.id.clone(), bob.clone()),
    ]
    .into();
    let a1 = Handle::sign("alice", &alice.id, 1, false, &alice_dev, 0);
    check_handle(&a1, &world, HOST).unwrap();
    admit_handle(None, &a1).unwrap();
    // Bob can't take it, even with a higher seq.
    let b = Handle::sign("alice", &bob.id, 9, false, &bob_dev, 0);
    check_handle(&b, &world, HOST).unwrap();
    assert_eq!(admit_handle(Some(&a1), &b), Err("taken"));
    // Bob can't sign for alice either.
    let forged = Handle::sign("alice", &alice.id, 2, true, &bob_dev, 0);
    assert!(check_handle(&forged, &world, HOST).is_err());
    // Alice releases; her old claim can't replay; bob claims it next.
    let rel = Handle::sign("alice", &alice.id, 2, true, &alice_dev, 0);
    check_handle(&rel, &world, HOST).unwrap();
    admit_handle(Some(&a1), &rel).unwrap();
    assert_eq!(admit_handle(Some(&rel), &a1), Err("stale"));
    let b3 = Handle::sign("alice", &bob.id, 3, false, &bob_dev, 0);
    admit_handle(Some(&rel), &b3).unwrap();
    // A tampered record fails its signature.
    let mut t = b3.clone();
    t.handle = "bob".into();
    assert_eq!(check_handle(&t, &world, HOST), Err("bad signature"));
}

#[test]
fn names_bind_pages_per_person() {
    let (dev, alice) = person();
    let world: BTreeMap<String, Roster> = [(alice.id.clone(), alice.clone())].into();
    let page = "ef".repeat(32);
    let n1 = Name::sign(&alice.id, "garden", &page, 1, &dev, 0);
    check_name(&n1, &world, HOST).unwrap();
    admit_name(None, &n1).unwrap();
    let un = Name::sign(&alice.id, "garden", "", 2, &dev, 0);
    admit_name(Some(&n1), &un).unwrap();
    assert_eq!(admit_name(Some(&un), &n1), Err("stale"));
    assert_eq!(admit_name(None, &un), Err("not published"));
    let bad = Name::sign(&alice.id, "Garden", &page, 3, &dev, 0);
    assert_eq!(check_name(&bad, &world, HOST), Err("not a canonical name"));
}

#[test]
fn channels_and_ids_are_canonical() {
    assert_eq!(canon_channel(" #Announce ").as_deref(), Some("announce"));
    assert_eq!(
        canon_channel(&format!("ink:{}", "cd".repeat(32)))
            .unwrap()
            .len(),
        4 + 64
    );
    assert_eq!(canon_channel("#no space"), None);
    assert_eq!(canon_channel("#-lead"), None);
    assert_eq!(canon_channel("##deep").as_deref(), Some("deep"));
    assert_eq!(canon_channel("#"), None);
    assert!(canon_channel("mod.daily/art").is_some());
    assert_eq!(canon_obj_id(" tr.a.Foo.x ").as_deref(), Some("tr.a.Foo.x"));
    assert_eq!(canon_obj_id("a b"), None);
    assert_eq!(canon_obj_id(""), None);
}

// r[verify chan.object]
#[test]
fn objects_update_in_place_and_tombstone() {
    let (alice_dev, alice) = person();
    let (bob_dev, bob) = person();
    let world: BTreeMap<String, Roster> = [
        (alice.id.clone(), alice.clone()),
        (bob.id.clone(), bob.clone()),
    ]
    .into();
    let page = "ef".repeat(32);
    let o1 = Obj::sign(
        &alice.id,
        "ink",
        &[format!("ink:{page}")],
        "",
        0,
        1,
        false,
        "[]",
        &alice_dev,
        0,
    );
    check_obj(&o1, &world, HOST).unwrap();
    admit_obj(None, &o1).unwrap();
    // The same id at a higher seq replaces; a replayed or older seq can't.
    let o2 = Obj::sign(
        &alice.id,
        "ink",
        &[format!("ink:{page}")],
        "",
        0,
        2,
        false,
        "[1]",
        &alice_dev,
        0,
    );
    admit_obj(Some(&o1), &o2).unwrap();
    assert_eq!(admit_obj(Some(&o2), &o1), Err("stale"));
    // A tombstone is just an update with `gone`; it can be revived.
    let gone = Obj::sign(
        &alice.id,
        "ink",
        &[format!("ink:{page}")],
        "",
        0,
        3,
        true,
        "",
        &alice_dev,
        0,
    );
    check_obj(&gone, &world, HOST).unwrap();
    admit_obj(Some(&o2), &gone).unwrap();
    // Another person can't write into alice's object, and a tampered
    // record fails its signature.
    let forged = Obj::sign(
        &alice.id,
        "ink",
        &[format!("ink:{page}")],
        "",
        0,
        9,
        false,
        "x",
        &bob_dev,
        0,
    );
    assert!(check_obj(&forged, &world, HOST).is_err());
    let mut t = o2.clone();
    t.value = "mine now".into();
    assert_eq!(check_obj(&t, &world, HOST), Err("bad signature"));
    // Non-canonical channels are refused outright.
    let sloppy = Obj::sign(
        &alice.id,
        "ink",
        &["Ink:Page".into()],
        "",
        0,
        2,
        false,
        "[]",
        &alice_dev,
        0,
    );
    assert_eq!(check_obj(&sloppy, &world, HOST), Err("bad channels"));
}
