use super::*;
use serde_json::Value;

const AT: u64 = 1_700_000_000_000;

fn dev() -> Keyring {
    Keyring::new(&hex_lower(&IdentityKey::generate().seed_bytes())).unwrap()
}

fn j(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

/// Ship roster `id` from one keyring to another (what a host relays).
fn ship(from: &Keyring, to: &mut Keyring, id: &str) {
    to.apply(id, &from.ops_from(id, 0).unwrap()).unwrap();
}

/// Apply one op JSON (as built) to every keyring listed.
fn land(op: &str, ks: &mut [&mut Keyring]) {
    let v = j(op);
    let op = if v.get("op").is_some() {
        v["op"].clone()
    } else {
        v
    };
    let id = op["roster"].as_str().unwrap().to_string();
    for k in ks.iter_mut() {
        k.apply(&id, &format!("[{op}]")).unwrap();
    }
}

fn person(name: &str) -> (Keyring, String) {
    let mut k = dev();
    let p = j(&k.new_person(name, AT).unwrap());
    (k, p["person"].as_str().unwrap().to_string())
}

fn page(k: &mut Keyring) -> String {
    let r = j(&k.new_roster("", false, AT).unwrap());
    let id = r["id"].as_str().unwrap().to_string();
    k.apply(&id, &format!("[{}]", r["op"])).unwrap();
    id
}

#[test]
fn a_person_seals_and_opens_their_page() {
    let (mut a, alice) = person("alice");
    assert_eq!(a.person().as_deref(), Some(alice.as_str()));
    assert!(a.keycard_hex().is_some(), "the keycard stays until saved");
    let pg = page(&mut a);
    let env = a.seal(&pg, &[], b"hello").unwrap();
    let o = a.open(&pg, &env).unwrap();
    assert_eq!(
        (o.delta.as_slice(), o.person.as_str(), o.device.as_str()),
        (&b"hello"[..], alice.as_str(), a.device_id().as_str())
    );
    assert!(o.admin, "the page's creator is its admin");
    let v = j(&a.view(&alice).unwrap());
    assert_eq!(v["kind"], "person");
    assert_eq!(v["devices"][0]["id"], a.device_id());
    assert!(v["index"].as_str().unwrap().len() == 64);
}

#[test]
fn members_open_through_their_own_box_and_lose_new_epochs_on_removal() {
    let (mut a, alice) = person("alice");
    let (mut b, bob) = person("bob");
    let pg = page(&mut a);
    ship(&b, &mut a, &bob);
    ship(&a, &mut b, &alice);
    let add = a.add_member(&pg, &format!("p:{bob}"), "write", AT).unwrap();
    land(&add, &mut [&mut a]);
    ship(&a, &mut b, &pg);
    assert_eq!(b.role(&pg, &bob).unwrap(), "write");
    // Bob writes; alice opens it.
    let env = b.seal(&pg, &[], b"from bob").unwrap();
    assert_eq!(a.open(&pg, &env).unwrap().person, bob);
    // A page roster without its admin's person: `need`.
    let (mut c, _) = person("carol");
    assert_eq!(
        c.apply(&pg, &a.ops_from(&pg, 0).unwrap()).unwrap_err(),
        format!("need {alice}")
    );
    // Removed: bob reaches no key now; his old envelope still opens for
    // alice (it cites the seq he could write at).
    let rm = a.remove_member(&pg, &format!("p:{bob}"), AT).unwrap();
    land(&rm, &mut [&mut a, &mut b]);
    assert!(b.page_keys(&pg).is_err());
    assert!(b.seal(&pg, &[], b"late").is_err());
    assert_eq!(a.open(&pg, &env).unwrap().delta, b"from bob");
    assert_eq!(j(&a.page_keys(&pg).unwrap()).as_object().unwrap().len(), 2);
}

#[test]
fn a_pairing_link_brings_a_new_device_to_every_page() {
    let (mut laptop, alice) = person("alice");
    let pg = page(&mut laptop);
    let link = j(&laptop.add_link(&alice, "", AT + 600_000, 1, false, AT).unwrap());
    land(&link["op"].to_string(), &mut [&mut laptop]);
    // The phone has only the ticket (person id + link secret).
    let mut phone = dev();
    ship(&laptop, &mut phone, &alice);
    let op = phone
        .pair(&alice, link["secret"].as_str().unwrap(), "phone", AT)
        .unwrap();
    land(&op, &mut [&mut laptop, &mut phone]);
    ship(&laptop, &mut phone, &pg);
    assert_eq!(
        phone.page_keys(&pg).unwrap(),
        laptop.page_keys(&pg).unwrap()
    );
    let env = phone.seal(&pg, &[], b"from the phone").unwrap();
    assert_eq!(laptop.open(&pg, &env).unwrap().device, phone.device_id());
    // The laptop removes the phone; the phone reaches nothing new.
    let rm = laptop.remove_device(&phone.device_id(), AT).unwrap();
    land(&rm, &mut [&mut laptop, &mut phone]);
    let rot = laptop.rotate(&pg, AT).unwrap();
    land(&rot, &mut [&mut laptop, &mut phone]);
    assert!(phone.page_keys(&pg).is_err());
}

#[test]
fn the_card_recovers_a_lost_person() {
    let (mut old, alice) = person("alice");
    let keycard = old.keycard_hex().unwrap();
    let pg = page(&mut old);
    let env = old.seal(&pg, &[], b"before the loss").unwrap();
    // A brand-new device with only the keycard.
    let mut fresh = dev();
    ship(&old, &mut fresh, &alice);
    let op = fresh.recover(&alice, &keycard, "new laptop", AT).unwrap();
    land(&op, &mut [&mut fresh]);
    ship(&old, &mut fresh, &pg);
    assert_eq!(fresh.open(&pg, &env).unwrap().delta, b"before the loss");
    // It can then remove the lost device itself, and rotate the keycard.
    let rm = fresh.remove_device(&old.device_id(), AT).unwrap();
    land(&rm, &mut [&mut fresh]);
    let rc = j(&fresh.rotate_keycard(AT).unwrap());
    land(&rc["op"].to_string(), &mut [&mut fresh]);
    assert_ne!(rc["keycard"].as_str().unwrap(), keycard);
    assert_eq!(
        j(&fresh.view(&alice).unwrap())["devices"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn public_pages_and_page_links() {
    let (mut a, alice) = person("alice");
    let pg = page(&mut a);
    let op = a.set_public(&pg, "read", AT).unwrap();
    land(&op, &mut [&mut a]);
    // A device with no person at all reads.
    let mut anon = dev();
    ship(&a, &mut anon, &alice);
    ship(&a, &mut anon, &pg);
    assert_eq!(anon.page_keys(&pg).unwrap(), a.page_keys(&pg).unwrap());
    let env = a.seal(&pg, &[], b"hi all").unwrap();
    assert_eq!(anon.open(&pg, &env).unwrap().delta, b"hi all");

    // A write link: dan redeems it and writes.
    let link = j(&a.add_link(&pg, "write", 0, 0, false, AT).unwrap());
    land(&link["op"].to_string(), &mut [&mut a]);
    let (mut d, dan) = person("dan");
    ship(&a, &mut d, &alice);
    ship(&a, &mut d, &pg);
    let op = d.redeem(&pg, link["secret"].as_str().unwrap(), AT).unwrap();
    ship(&d, &mut a, &dan);
    land(&op, &mut [&mut a, &mut d]);
    assert_eq!(a.role(&pg, &dan).unwrap(), "write");
    let env = d.seal(&pg, &[], b"via link").unwrap();
    assert_eq!(a.open(&pg, &env).unwrap().person, dan);
}

#[test]
fn groups_carry_write_access() {
    let (mut a, alice) = person("alice");
    let (mut b, bob) = person("bob");
    ship(&b, &mut a, &bob);
    ship(&a, &mut b, &alice);
    let g = j(&a.new_roster("", true, AT).unwrap());
    let gid = g["id"].as_str().unwrap().to_string();
    land(&g["op"].to_string(), &mut [&mut a]);
    let add = a.add_member(&gid, &format!("p:{bob}"), "read", AT).unwrap();
    land(&add, &mut [&mut a]);
    let pg = page(&mut a);
    let add = a.add_member(&pg, &format!("g:{gid}"), "write", AT).unwrap();
    land(&add, &mut [&mut a]);
    ship(&a, &mut b, &gid);
    ship(&a, &mut b, &pg);
    assert_eq!(b.page_keys(&pg).unwrap(), a.page_keys(&pg).unwrap());
    let env = b.seal(&pg, &[], b"through the group").unwrap();
    assert_eq!(a.open(&pg, &env).unwrap().delta, b"through the group");
}

/// A community: members write through one group, moderators manage
/// through another. A person in both signs citing the moderators group,
/// so readers see the write as an admin's (their deletes count).
#[test]
fn a_moderator_signs_through_the_group_that_grants_the_most() {
    let (mut a, alice) = person("alice");
    let (mut b, bob) = person("bob");
    ship(&b, &mut a, &bob);
    ship(&a, &mut b, &alice);
    let mut group = |a: &mut Keyring| {
        let g = j(&a.new_roster("", true, AT).unwrap());
        let gid = g["id"].as_str().unwrap().to_string();
        land(&g["op"].to_string(), &mut [a]);
        let add = a.add_member(&gid, &format!("p:{bob}"), "read", AT).unwrap();
        land(&add, &mut [a]);
        gid
    };
    let members = group(&mut a);
    let mods = group(&mut a);
    let pg = page(&mut a);
    for (g, role) in [(&members, "write"), (&mods, "admin")] {
        let add = a.add_member(&pg, &format!("g:{g}"), role, AT).unwrap();
        land(&add, &mut [&mut a]);
    }
    for id in [&members, &mods, &pg] {
        ship(&a, &mut b, id);
    }
    let env = b.seal(&pg, &[], b"deleting spam").unwrap();
    let o = a.open(&pg, &env).unwrap();
    assert_eq!(o.person, bob);
    assert!(o.admin, "bob signs as a moderator");
}

#[test]
fn posts_open_only_for_their_person() {
    let (mut a, _) = person("alice");
    let (b, bob) = person("bob");
    ship(&b, &mut a, &bob);
    let body = a.seal_post(&bob, b"shared a page with you").unwrap();
    assert_eq!(b.open_post(&body).unwrap(), b"shared a page with you");
    assert!(a.open_post(&body).is_err());
}

#[test]
fn handles_and_names_sign_for_the_person() {
    let (mut a, alice) = person("alice");
    let h = a.sign_handle("@Alice", 1, false).unwrap();
    assert!(a.check_handle(&h));
    assert_eq!(j(&h)["handle"], "alice");
    let pg = page(&mut a);
    let n = a.sign_name("Garden", &pg, 1).unwrap();
    assert!(a.check_name(&n));
    assert_eq!(j(&n)["person"], alice);
    assert_eq!(j(&parse_wire("@alice/garden"))["ns"], "alice");
}

#[test]
fn a_forked_op_is_refused() {
    let (mut a, _) = person("alice");
    let pg = page(&mut a);
    let w1 = a.wipe(&pg, 1, AT).unwrap();
    let w2 = a.wipe(&pg, 2, AT).unwrap();
    land(&w1, &mut [&mut a]);
    // Same seq, different op.
    assert!(a
        .apply(&pg, &format!("[{w2}]"))
        .unwrap_err()
        .starts_with("fork"));
    // The same op again is a no-op.
    a.apply(&pg, &format!("[{w1}]")).unwrap();
}

/// A member's write carries claims for its own peers only: another
/// member's peer doesn't hash to the writer's device, and a non-admin
/// writer is no admin.
#[test]
fn writes_claim_only_their_own_peers() {
    let (mut a, alice) = person("alice");
    let (mut b, bob) = person("bob");
    let pg = page(&mut a);
    ship(&b, &mut a, &bob);
    ship(&a, &mut b, &alice);
    let add = a.add_member(&pg, &format!("p:{bob}"), "write", AT).unwrap();
    land(&add, &mut [&mut a]);
    ship(&a, &mut b, &pg);
    let mine = Claim {
        peer: b.peer_of(b"tab"),
        n: b"tab".to_vec(),
    };
    let o = a
        .open(&pg, &b.seal(&pg, &[mine.clone()], b"ops").unwrap())
        .unwrap();
    assert_eq!((o.peers, o.admin), (vec![mine.peer], false));
    // Bob copies alice's claim: the whole write refuses.
    let hers = Claim {
        peer: a.peer_of(b"tab"),
        n: b"tab".to_vec(),
    };
    assert!(a
        .open(&pg, &b.seal(&pg, &[hers], b"forged").unwrap())
        .is_err());
}

// r[verify sec.sign.batch] r[verify sec.kem.hybrid]
#[test]
fn published_crypto_keys_verify_batch_writes_and_hybrid_wraps() {
    let (mut a, alice) = person("alice");
    let pg = page(&mut a);
    let pubop = a.crypto_op(AT).unwrap();
    land(&pubop, &mut [&mut a]);
    a.set_signature_mode("pq").unwrap();
    let items = vec![(Vec::new(), b"one".to_vec()), (Vec::new(), b"two".to_vec())];
    let envs = a.seal_batch(&pg, &items).unwrap();
    assert_eq!(envs.len(), 2);
    assert_eq!(a.open(&pg, &envs[0]).unwrap().delta, b"one");
    assert_eq!(a.open(&pg, &envs[1]).unwrap().delta, b"two");
    let keys = j(&a.page_keys(&pg).unwrap());
    assert!(keys.as_object().unwrap().len() >= 1);
    let view = j(&a.view(&alice).unwrap());
    assert_eq!(view["kind"], "person");
}

// r[verify sec.kem.hybrid]
#[test]
fn a_published_keycard_gets_hybrid_rotation_wraps() {
    let (mut a, alice) = person("alice");
    let device_op = a.crypto_op(AT).unwrap();
    land(&device_op, &mut [&mut a]);
    let card_op = a.crypto_op_keycard(AT).unwrap();
    land(&card_op, &mut [&mut a]);
    let rot = a.rotate(&alice, AT).unwrap();
    land(&rot, &mut [&mut a]);
    let op = j(&rot);
    let wraps = op["body"]["key"]["wraps"].as_object().unwrap();
    assert!(wraps.values().any(|w| w.as_str().unwrap().starts_with('x')), "rotation uses hybrid wraps");
    assert!(wraps.keys().any(|slot| slot.starts_with("c:")), "the keycard still has a wrap");
}

// r[verify sec.kem.hybrid]
#[test]
fn migration_rotation_is_marked_and_old_boxes_rotate_lazily() {
    let (mut a, alice) = person("alice");
    let pg = page(&mut a);
    assert!(!a.migration_rotation_needed(), "unpublished recipients block migration rotation");
    assert!(!a.crypto_ready(), "PQ mode is not ready before the device binding");
    land(&a.crypto_op(AT + 1).unwrap(), &mut [&mut a]);
    assert!(a.crypto_ready(), "the exact device binding enables PQ mode");
    land(&a.crypto_op_keycard(AT + 2).unwrap(), &mut [&mut a]);
    assert!(a.migration_rotation_needed());
    let rot = a.rotate(&alice, AT + 3).unwrap();
    land(&rot, &mut [&mut a]);
    assert!(!a.migration_rotation_needed());
    assert_eq!(a.migration_rotation_at(), Some(AT + 3));
    assert!(a.migration_box_rotation_needed(&pg), "the pre-migration page epoch is still exposed through the old person key");
    let page_rot = a.rotate(&pg, AT + 4).unwrap();
    land(&page_rot, &mut [&mut a]);
    assert!(!a.migration_box_rotation_needed(&pg));
}

// r[verify sec.bot.key-stamp]
// r[verify sec.bot.estop]
#[test]
fn keyring_stamps_bot_devices_and_kills_controlled_bot_persons() {
    let (mut human, alice) = person("alice");
    // Bot pairing link stamps the paired device as bot: true automatically.
    let link = j(&human.add_link(&alice, "", AT + 600_000, 1, true, AT).unwrap());
    land(&link["op"].to_string(), &mut [&mut human]);

    let mut bot_dev = dev();
    ship(&human, &mut bot_dev, &alice);
    let pair_op = bot_dev
        .pair(&alice, link["secret"].as_str().unwrap(), "claude-cli", AT)
        .unwrap();
    land(&pair_op, &mut [&mut human, &mut bot_dev]);
    assert!(!human.is_bot(&alice, &human.device_id()));
    assert!(human.is_bot(&alice, &bot_dev.device_id()));
    assert!(bot_dev.is_bot(&alice, &bot_dev.device_id()));
    let view = j(&human.view(&alice).unwrap());
    assert_eq!(view["bot"], false);
    assert!(view["devices"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["id"] == bot_dev.device_id() && d["bot"] == true));

    // Separate controlled bot person stamped at genesis + killed by human controller.
    let mut bot = dev();
    let made = j(&bot.new_bot_person("nina-agent", &alice, AT).unwrap());
    let bot_id = made["person"].as_str().unwrap().to_string();
    ship(&bot, &mut human, &bot_id);
    assert!(human.is_bot(&bot_id, ""));
    assert!(human.is_bot(&bot_id, &bot.device_id()));
    let bview = j(&human.view(&bot_id).unwrap());
    assert_eq!(bview["bot"], true);
    assert_eq!(bview["controller"], alice);

    let kill_op = human.kill_bot(&bot_id, AT + 1).unwrap();
    ship(&human, &mut bot, &alice);
    land(&kill_op, &mut [&mut human, &mut bot]);
    assert_eq!(j(&bot.view(&bot_id).unwrap())["deleted"], true);
}
