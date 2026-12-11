//! Deletion a person asks for: a page's admin deletes the page, and a
//! person deletes their account (`erase.rs`, protocol v9).

use super::*;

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

fn names_of(w: &mut World, asker: &Me, person: &str) -> Vec<Name> {
    let out = w.on_frame(
        &asker.dev_id(),
        Frame::GetNames {
            person: person.to_string(),
            tag: None,
        },
    );
    match frames(&out, &asker.dev_id())[0] {
        Frame::Names { recs, .. } => recs.clone(),
        f => panic!("{f:?}"),
    }
}

fn delaccount(w: &mut World, me: &Me, person: &str) -> (bool, Option<String>, serde_json::Value) {
    let out = w.on_frame(
        &me.dev_id(),
        Frame::DelAccount {
            person: person.to_string(),
            tag: "x".into(),
        },
    );
    match frames(&out, &me.dev_id()).first() {
        Some(Frame::DelAccountOk { ok, why, detail, tag }) => {
            assert_eq!(tag, "x");
            (*ok, why.clone(), detail.clone())
        }
        f => panic!("{f:?}"),
    }
}

fn rows(w: &World, sql: &str, arg: &str) -> i64 {
    w.db.query_row(sql, [arg], |r| r.get(0)).unwrap()
}

/// An admin's `delete{}` drops the page's log and every name that
/// points at it, whoever published it. The roster stays as the signed
/// tombstone, and an old name record can't bring a name back.
// r[verify page.delete.names]
// r[verify page.delete.owner]
#[test]
fn deleting_a_page_drops_its_log_and_its_names() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let (mut pg, k) = page(&mut w, &alice);
    let (other, _) = page(&mut w, &alice);
    add(&mut w, &alice, &mut pg, &k, &bob, Role::Write);
    put(&mut w, &alice, &pg, &k, b"secret words");
    put(&mut w, &bob, &pg, &k, b"bob's words");
    assert_eq!(publish(&mut w, &alice, "garden", &pg.id, 1), (true, None));
    assert_eq!(publish(&mut w, &bob, "alices-garden", &pg.id, 1), (true, None));
    assert_eq!(publish(&mut w, &alice, "shed", &other.id, 1), (true, None));
    let op = pg.next(now(), Body::Delete {}).sign(alice.signer(), &alice.dev);
    send(&mut w, &alice.dev_id(), &mut pg, op).unwrap();
    assert!(!w.logs.contains_key(&pg.id), "log dropped");
    assert_eq!(rows(&w, "SELECT COUNT(*) FROM sealed_log WHERE key = ?1", &pg.id), 0, "frames gone");
    assert!(w.rosters[&pg.id].deleted, "the roster stays, deleted");
    let alices: Vec<String> = names_of(&mut w, &alice, &alice.id()).into_iter().map(|n| n.name).collect();
    assert_eq!(alices, vec!["shed".to_string()], "only the other page's name stays");
    assert!(names_of(&mut w, &alice, &bob.id()).is_empty(), "bob's name for it went too");
    assert_eq!(rows(&w, "SELECT COUNT(*) FROM names WHERE rec LIKE '%' || ?1 || '%'", &pg.id), 0);
    // The old record replayed is refused; a newer one for another page
    // takes the name again.
    assert_eq!(publish(&mut w, &alice, "garden", &pg.id, 1), (false, Some("stale".into())));
    assert_eq!(publish(&mut w, &alice, "garden", &other.id, 2), (true, None));
    // Nobody writes to it again.
    assert!(denied(&put(&mut w, &bob, &pg, &k, b"more"), &bob.dev_id()).is_some());
}

/// A member who is not an admin can't delete the page for everyone;
/// they leave, and the page stays for the rest.
// r[verify page.delete.member]
#[test]
fn a_member_leaves_and_cannot_delete() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let (mut pg, k) = page(&mut w, &alice);
    add(&mut w, &alice, &mut pg, &k, &bob, Role::Write);
    put(&mut w, &alice, &pg, &k, b"kept");
    let op = pg.next(now(), Body::Delete {}).sign(bob.signer(), &bob.dev);
    assert!(send(&mut w, &bob.dev_id(), &mut pg.clone(), op).is_err());
    let op = pg.next(now(), Body::Leave {}).sign(bob.signer(), &bob.dev);
    send(&mut w, &bob.dev_id(), &mut pg, op).unwrap();
    assert_eq!(w.logs[&pg.id].count, 1, "the page stays");
    assert_eq!(opened(&sub(&mut w, &alice.dev_id(), &pg.id), &alice.dev_id(), &pg.id, &k, 0), vec![b"kept".to_vec()]);
    assert_eq!(denied(&sub(&mut w, &bob.dev_id(), &pg.id), &bob.dev_id()).as_deref(), Some("read"));
}

/// A person nobody else names is deleted whole: rosters, logs, names,
/// handle, blobs, waiting notes. Their links and records are refused
/// from then on, and the log row keeps counts, not content.
// r[verify account.delete]
// r[verify account.delete.tombstone]
// r[verify account.delete.log]
// r[verify keeper.delete.real]
#[test]
fn an_account_nobody_else_names_is_deleted_whole() {
    let (t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let (pg, k) = page(&mut w, &alice);
    put(&mut w, &alice, &pg, &k, b"diary");
    assert_eq!(claim_handle(&mut w, &alice, "alice", 1), Some((true, None)));
    assert_eq!(publish(&mut w, &alice, "diary", &pg.id, 1), (true, None));
    put_blob(&mut w, &alice, &sid(7), b"photo");
    // Bob can't delete Alice's account, nor his own by naming hers.
    assert_eq!(delaccount(&mut w, &bob, &alice.id()).1.as_deref(), Some("wrong person"));
    let (ok, why, detail) = delaccount(&mut w, &alice, &alice.id());
    assert!(ok, "{why:?}");
    assert_eq!(why, None, "nothing kept");
    assert_eq!(detail["person_kept"], false);
    assert_eq!(detail["handles"], 1);
    assert!(!w.rosters.contains_key(&alice.id()));
    assert!(!w.rosters.contains_key(&pg.id));
    assert_eq!(rows(&w, "SELECT COUNT(*) FROM rosters WHERE id = ?1", &alice.id()), 0);
    assert_eq!(rows(&w, "SELECT COUNT(*) FROM sealed_log WHERE key = ?1", &pg.id), 0);
    assert_eq!(rows(&w, "SELECT COUNT(*) FROM vfs_blobs WHERE putter = ?1", &alice.id()), 0);
    assert_eq!(rows(&w, "SELECT COUNT(*) FROM names WHERE person = ?1", &alice.id()), 0);
    assert!(!w.handles.contains_key("alice"));
    assert!(w.is_gone(&alice.id()));
    // The log row: counts only, no handle or name text.
    let (action, logged): (String, String) = w
        .db
        .query_row("SELECT action, detail FROM mod_log WHERE target = ?1", [alice.id()], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(action, "delete-account");
    assert!(!logged.contains("alice") && !logged.contains("diary"), "{logged}");
    // Her own link is refused at once; her handle record replayed
    // through another link is refused; so is a note to her.
    assert_eq!(claim_handle(&mut w, &alice, "alice", 1), None);
    assert_eq!(denied(&w.on_frame(&alice.dev_id(), Frame::Inbox { since: 0 }), &alice.dev_id()).as_deref(), Some("account deleted"));
    let rec = Handle::sign("alice", &alice.id(), 1, false, &alice.dev, alice.ro.seq());
    let out = w.on_frame(&bob.dev_id(), Frame::Handle { rec });
    assert!(frames(&out, &bob.dev_id()).iter().any(|f| matches!(f, Frame::HandleOk { ok: false, why: Some(w), .. } if w == "account deleted")));
    assert!(!w.handles.contains_key("alice"));
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Post {
            post: Post {
                to: alice.id(),
                body: "hi".into(),
                from: None,
                at: None,
                person: None,
                id: None,
            },
            tag: None,
        },
    );
    assert!(denied(&out, &bob.dev_id()).is_some());
    // The bytes are overwritten on delete, and the tombstone holds
    // across a restart.
    let secure: i64 = w.db.query_row("PRAGMA secure_delete", [], |r| r.get(0)).unwrap();
    assert_eq!(secure, 1);
    drop(w);
    let w = World::open(t.path(), "keeper").unwrap();
    assert!(w.is_gone(&alice.id()));
    assert!(!w.rosters.contains_key(&alice.id()));
}

/// When other people's rosters or logs name the person, the person
/// roster stays (their pages check her edits against it) and so do her
/// edits in their pages. Everything only she made goes, and nothing
/// she signs lands again. Bob's page still replays after a restart.
// r[verify account.delete.replay]
// r[verify account.delete.tombstone]
#[test]
fn an_account_others_name_keeps_only_what_they_need() {
    let t = tmp::Tmp::new();
    let (alice_id, bob_page, k, solo, alice_dev) = {
        let mut w = World::open(t.path(), "keeper").unwrap();
        let alice = person(&mut w, "alice");
        let bob = person(&mut w, "bob");
        let (mut bp, k) = page(&mut w, &bob);
        add(&mut w, &bob, &mut bp, &k, &alice, Role::Write);
        put(&mut w, &alice, &bp, &k, b"alice wrote this in bob's page");
        let (solo, sk) = page(&mut w, &alice);
        put(&mut w, &alice, &solo, &sk, b"only mine");
        put_blob(&mut w, &alice, &sid(9), b"mine");
        assert_eq!(claim_handle(&mut w, &alice, "alice", 1), Some((true, None)));
        let (ok, why, detail) = delaccount(&mut w, &alice, &alice.id());
        assert!(ok);
        assert_eq!(why.as_deref(), Some("linked"));
        assert_eq!(detail["person_kept"], true);
        assert!(w.rosters.contains_key(&alice.id()), "the person roster stays");
        assert!(!w.rosters.contains_key(&solo.id), "her solo page goes");
        assert_eq!(rows(&w, "SELECT COUNT(*) FROM vfs_blobs WHERE putter = ?1", &alice.id()), 0);
        assert!(!w.handles.contains_key("alice"));
        // She signs nothing more: no leave, no new page, no frame.
        let op = bp.next(now(), Body::Leave {}).sign(alice.signer(), &alice.dev);
        assert!(send(&mut w, &bob.dev_id(), &mut bp.clone(), op).is_err());
        assert_eq!(denied(&sub(&mut w, &alice.dev_id(), &bp.id), &alice.dev_id()).as_deref(), Some("account deleted"));
        (alice.id(), bp.id.clone(), k, solo.id.clone(), alice.dev_id())
    };
    let mut w = World::open(t.path(), "keeper").unwrap();
    assert!(w.rosters.contains_key(&alice_id));
    assert!(!w.rosters.contains_key(&solo));
    let bob_dev = w.rosters[&bob_page].ops()[0].signer.clone();
    let Signer::Device { device, .. } = bob_dev else { panic!() };
    w.on_hi(&device, who("bob"));
    let out = sub(&mut w, &device, &bob_page);
    assert_eq!(opened(&out, &device, &bob_page, &k, 0), vec![b"alice wrote this in bob's page".to_vec()]);
    // Her device's next link is refused at once.
    w.on_hi(&alice_dev, who("alice"));
    assert_eq!(denied(&sub(&mut w, &alice_dev, &bob_page), &alice_dev).as_deref(), Some("account deleted"));
}

/// The host's own person and a paid account can't delete themselves
/// this way; a person-less link has nothing to delete.
// r[verify account.delete]
#[test]
fn delaccount_refuses_paid_and_the_host() {
    let (_t, mut w) = host();
    w.boot();
    let alice = person(&mut w, "alice");
    w.set_paid(&alice.id(), true, "", "");
    assert_eq!(delaccount(&mut w, &alice, &alice.id()).1.as_deref(), Some("paid"));
    assert!(w.rosters.contains_key(&alice.id()));
    w.on_hi("stranger", who("x"));
    let out = w.on_frame("stranger", Frame::DelAccount { person: alice.id(), tag: "t".into() });
    assert!(matches!(frames(&out, "stranger")[0], Frame::DelAccountOk { ok: false, why: Some(w), .. } if w == "no person"));
    let host = w.person().to_string();
    let dev = w.id().to_string();
    w.on_hi(&dev, who("keeper"));
    let out = w.on_frame(&dev, Frame::DelAccount { person: host.clone(), tag: "t".into() });
    assert!(matches!(frames(&out, &dev)[0], Frame::DelAccountOk { ok: false, .. }));
}
