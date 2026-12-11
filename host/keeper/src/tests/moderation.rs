//! Operator moderation: bans and takedowns that hold across syncs and
//! restarts (`moderation.rs`, `docs/operator.md`).

use super::*;

const OP: &str = "test-operator";

fn publish(w: &mut World, me: &Me, name: &str, page: &str, seq: u64) -> (bool, Option<String>) {
    if let Some(p) = w.peers.get_mut(&me.dev_id()) {
        p.last_record = None;
    }
    let rec = Name::sign(&me.id(), name, page, seq, &me.dev, me.ro.seq());
    let out = w.on_frame(&me.dev_id(), Frame::Name { rec, capability: None, push: false });
    frames(&out, &me.dev_id())
        .iter()
        .find_map(|f| match f {
            Frame::NameOk { ok, why, .. } => Some((*ok, why.clone())),
            _ => None,
        })
        .unwrap()
}

fn names_of(w: &mut World, asker: &str, person: &str) -> Vec<Name> {
    let out = w.on_frame(
        asker,
        Frame::GetNames {
            person: person.to_string(),
            tag: None,
        },
    );
    match frames(&out, asker)[0] {
        Frame::Names { recs, .. } => recs.clone(),
        f => panic!("{f:?}"),
    }
}

fn getblob(w: &mut World, dev: &str, hash: &str) -> Option<Vec<u8>> {
    if let Some(p) = w.peers.get_mut(dev) {
        p.getblob_at.clear();
    }
    let out = w.on_frame(dev, Frame::Getblob { hash: hash.to_string() });
    frames(&out, dev).iter().find_map(|f| match f {
        Frame::Blob { bytes, .. } => Some(unb64(bytes).unwrap()),
        _ => None,
    })
}

fn log_actions(w: &World) -> Vec<(String, String, String, String)> {
    let mut st = w
        .db
        .prepare("SELECT by, action, target, why FROM mod_log ORDER BY id")
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}

#[test]
fn a_name_takedown_holds_until_restored() {
    // r[verify keeper.takedown.name] r[verify keeper.modlog]
    let (t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let (pg, _) = page(&mut w, &alice);
    assert_eq!(publish(&mut w, &alice, "garden", &pg.id, 1), (true, None));
    let key = format!("{}/garden", alice.id());
    w.takedown(TdKind::Name, &key, OP, "court order 1", false).unwrap();
    assert!(names_of(&mut w, &bob.dev_id(), &alice.id()).is_empty());
    // The author's next sync can't put it back.
    assert_eq!(
        publish(&mut w, &alice, "garden", &pg.id, 2),
        (false, Some("taken down".into()))
    );
    // A restart keeps it down.
    let dir = t.path().to_path_buf();
    drop(w);
    let mut w = World::open(&dir, "keeper").unwrap();
    w.on_hi(&alice.dev_id(), who("alice"));
    w.on_hi(&bob.dev_id(), who("bob"));
    assert!(names_of(&mut w, &bob.dev_id(), &alice.id()).is_empty());
    assert_eq!(
        publish(&mut w, &alice, "garden", &pg.id, 2),
        (false, Some("taken down".into()))
    );
    // Lifted, the stored record serves again and the author publishes.
    w.restore(TdKind::Name, &key, OP, "order lifted").unwrap();
    assert_eq!(names_of(&mut w, &bob.dev_id(), &alice.id()).len(), 1);
    assert_eq!(publish(&mut w, &alice, "garden", &pg.id, 2), (true, None));
    let log = log_actions(&w);
    assert_eq!(log[0], (OP.into(), "takedown-name".into(), key.clone(), "court order 1".into()));
    assert_eq!(log[1].1, "restore-name");
}

impl World {
    fn takedown_plain(&mut self, kind: TdKind, key: &str) {
        self.takedown(kind, key, OP, "test", false).unwrap();
    }
}

#[test]
fn a_page_takedown_withholds_its_log() {
    // r[verify keeper.takedown.page]
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let (mut pg, k) = page(&mut w, &alice);
    add(&mut w, &alice, &mut pg, &k, &bob, Role::Write);
    put(&mut w, &alice, &pg, &k, b"one");
    assert_eq!(publish(&mut w, &alice, "garden", &pg.id, 1), (true, None));
    sub(&mut w, &bob.dev_id(), &pg.id);
    w.takedown_plain(TdKind::Page, &pg.id);
    // The live sub ends, a new one is refused, writes are refused, and
    // a name that binds the page is withheld too.
    assert!(!w.peers[&bob.dev_id()].subs.contains_key(&pg.id));
    assert_eq!(
        denied(&sub(&mut w, &bob.dev_id(), &pg.id), &bob.dev_id()).as_deref(),
        Some("read")
    );
    assert_eq!(
        denied(&put(&mut w, &alice, &pg, &k, b"two"), &alice.dev_id()).as_deref(),
        Some("removed")
    );
    assert!(names_of(&mut w, &bob.dev_id(), &alice.id()).is_empty());
    // Restored, the kept log serves again.
    w.restore(TdKind::Page, &pg.id, OP, "test").unwrap();
    let out = sub(&mut w, &bob.dev_id(), &pg.id);
    assert_eq!(opened(&out, &bob.dev_id(), &pg.id, &k, 0), vec![b"one".to_vec()]);
    // A purge deletes the frames for good, the page stays usable after.
    w.takedown(TdKind::Page, &pg.id, OP, "test", true).unwrap();
    w.restore(TdKind::Page, &pg.id, OP, "test").unwrap();
    let out = sub(&mut w, &bob.dev_id(), &pg.id);
    assert!(opened(&out, &bob.dev_id(), &pg.id, &k, 0).is_empty());
    let out = put(&mut w, &alice, &pg, &k, b"fresh");
    assert!(denied(&out, &alice.dev_id()).is_none(), "{out:?}");
}

#[test]
fn a_blob_takedown_refuses_the_put_back() {
    // r[verify keeper.takedown.blob]
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let id = sid(7);
    put_blob(&mut w, &alice, &id, b"picture");
    assert_eq!(getblob(&mut w, &bob.dev_id(), &id).as_deref(), Some(&b"picture"[..]));
    w.takedown(TdKind::Blob, &id, OP, "test", true).unwrap();
    assert_eq!(getblob(&mut w, &bob.dev_id(), &id), None);
    // The author's client re-puts it: refused while the takedown stands.
    let out = put_blob(&mut w, &alice, &id, b"picture");
    assert_eq!(denied(&out, &alice.dev_id()).as_deref(), Some("removed"));
    assert_eq!(getblob(&mut w, &bob.dev_id(), &id), None);
    assert_eq!(w.vfs_bytes.get(&alice.id()).copied().unwrap_or(0), 0);
    // Lifted, a put lands again.
    w.restore(TdKind::Blob, &id, OP, "test").unwrap();
    put_blob(&mut w, &alice, &id, b"picture");
    assert_eq!(getblob(&mut w, &bob.dev_id(), &id).as_deref(), Some(&b"picture"[..]));
}

#[test]
fn a_ban_refuses_frames_and_withholds_what_they_made() {
    // r[verify keeper.ban] r[verify keeper.ban.withhold]
    let (t, mut w) = host();
    let alice = person(&mut w, "alice");
    let mut bob = person(&mut w, "bob");
    assert_eq!(claim_handle(&mut w, &bob, "bobby", 1), Some((true, None)));
    let (mut pg, k) = page(&mut w, &bob);
    add(&mut w, &bob, &mut pg, &k, &alice, Role::Write);
    put(&mut w, &bob, &pg, &k, b"spam");
    assert_eq!(publish(&mut w, &bob, "spam", &pg.id, 1), (true, None));
    put_blob(&mut w, &bob, &sid(9), b"spam picture");
    sub(&mut w, &alice.dev_id(), &pg.id);

    w.ban(&bob.id(), OP, "spam").unwrap();
    // Every frame from bob's link is refused.
    assert_eq!(
        denied(&put(&mut w, &bob, &pg, &k, b"more"), &bob.dev_id()).as_deref(),
        Some("banned")
    );
    // His page, names, handle and blobs are withheld from everyone.
    assert!(!w.peers[&alice.dev_id()].subs.contains_key(&pg.id));
    assert_eq!(
        denied(&sub(&mut w, &alice.dev_id(), &pg.id), &alice.dev_id()).as_deref(),
        Some("read")
    );
    assert!(names_of(&mut w, &alice.dev_id(), &bob.id()).is_empty());
    assert_eq!(getblob(&mut w, &alice.dev_id(), &sid(9)), None);
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::Lookup {
            handles: vec!["bobby".into()],
            persons: vec![bob.id()],
            tag: None,
        },
    );
    match frames(&out, &alice.dev_id())[0] {
        Frame::Handles { recs, free, .. } => assert!(recs.is_empty() && free.is_empty()),
        f => panic!("{f:?}"),
    }
    // A new device for the banned person id is refused, also on a link
    // that has no person yet.
    let phone = IdentityKey::generate();
    w.on_hi(&phone.device_id(), who("phone"));
    let cur = bob.boxes()[&bob.ro.key().epoch];
    let to = Recipient::ed(device_slot(&phone.device_id()), &phone.device_id()).unwrap();
    let wrap = wrap_for(&bob.id(), bob.ro.key().epoch, &to, &cur).unwrap();
    let op = bob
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
        .sign(
            Signer::Keycard {
                keycard: bob.keycard.device_id(),
            },
            &bob.keycard,
        );
    assert_eq!(
        send(&mut w, &phone.device_id(), &mut bob.ro, op).unwrap_err(),
        "banned"
    );
    // The ban survives a restart.
    let dir = t.path().to_path_buf();
    drop(w);
    let mut w = World::open(&dir, "keeper").unwrap();
    assert!(w.is_banned(&bob.id()));
    w.on_hi(&alice.dev_id(), who("alice"));
    w.on_hi(&bob.dev_id(), who("bob"));
    assert!(names_of(&mut w, &alice.dev_id(), &bob.id()).is_empty());
    // Lifted, everything serves again; nothing was deleted.
    w.unban(&bob.id(), OP, "appeal").unwrap();
    assert_eq!(names_of(&mut w, &alice.dev_id(), &bob.id()).len(), 1);
    assert_eq!(getblob(&mut w, &alice.dev_id(), &sid(9)).as_deref(), Some(&b"spam picture"[..]));
    let out = sub(&mut w, &alice.dev_id(), &pg.id);
    assert_eq!(opened(&out, &alice.dev_id(), &pg.id, &k, 0), vec![b"spam".to_vec()]);
    let acts: Vec<String> = log_actions(&w).into_iter().map(|a| a.1).collect();
    assert_eq!(acts, vec!["ban", "unban"]);
}

#[test]
fn the_host_person_cant_be_banned() {
    let (_t, mut w) = host();
    w.boot();
    let p = w.person().to_string();
    assert!(w.ban(&p, OP, "oops").is_err());
    assert!(w.ban("not an id", OP, "oops").is_err());
}
