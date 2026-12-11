//! The standard.site verification lookups (`atproto.rs`, the World
//! `atproto_*` methods): a person, a handle, a name and the `atproto`
//! channel object go in through the frames a browser sends, and the
//! three routes' answers come out.

use super::*;

const OP: &str = "test-operator";
const DID: &str = "did:plc:ewvi7nxzyoun6zhxrhs64oiz";

fn cool(w: &mut World, me: &Me) {
    if let Some(p) = w.peers.get_mut(&me.dev_id()) {
        p.last_record = None;
    }
}

fn publish(w: &mut World, me: &Me, name: &str, page: &str, seq: u64) {
    cool(w, me);
    let rec = Name::sign(&me.id(), name, page, seq, &me.dev, me.ro.seq());
    let out = w.on_frame(&me.dev_id(), Frame::Name { rec, capability: None, push: false });
    let ok = frames(&out, &me.dev_id()).iter().find_map(|f| match f {
        Frame::NameOk { ok, why, .. } => Some((*ok, why.clone())),
        _ => None,
    });
    assert_eq!(ok, Some((true, None)), "{name}");
}

/// Store (or with `gone`, take back) the person's `atproto` object, as
/// the web client writes it.
fn tie(w: &mut World, me: &Me, value: &str, seq: u64, gone: bool) {
    let chans = [format!("atproto:{}", me.id()), DID.to_string()];
    let rec = Obj::sign(&me.id(), "atproto", &chans, "", 0, seq, gone, value, &me.dev, me.ro.seq());
    let out = w.on_frame(&me.dev_id(), Frame::Obj { rec, tag: Some("c".into()), kt: None });
    let ok = frames(&out, &me.dev_id()).iter().find_map(|f| match f {
        Frame::ObjOk { ok, why, .. } => Some((*ok, why.clone())),
        _ => None,
    });
    assert_eq!(ok, Some((true, None)));
}

/// alice holds `@alice`, publishes `garden` and `ta~hw1`, and keeps an
/// unpublished `draft`.
fn site() -> (tmp::Tmp, World, Me, String, String) {
    let (t, mut w) = host();
    let alice = person(&mut w, "alice");
    assert_eq!(claim_handle(&mut w, &alice, "alice", 1), Some((true, None)));
    let (pg, _) = page(&mut w, &alice);
    let (pg2, _) = page(&mut w, &alice);
    publish(&mut w, &alice, "garden", &pg.id, 1);
    publish(&mut w, &alice, "ta~hw1", &pg2.id, 1);
    publish(&mut w, &alice, "draft", &pg2.id, 1);
    publish(&mut w, &alice, "draft", "", 2);
    (t, w, alice, pg.id, pg2.id)
}

// r[verify atproto.verify.publication]
#[test]
fn atproto_publication_answers_the_tied_did() {
    let (_t, mut w, alice, _, _) = site();
    // No linked account: the well-known path has nothing to vouch for,
    // and the index still lists the pages.
    assert_eq!(w.atproto_publication("alice"), None);
    let idx = w.atproto_index("alice").unwrap();
    assert!(!idx.contains("site.standard.publication"), "{idx}");
    assert!(idx.contains("<a href=\"/p/alice/garden\">garden</a>"), "{idx}");
    assert!(idx.contains("<a href=\"/p/alice/ta/hw1\">ta/hw1</a>"), "{idx}");
    assert!(!idx.contains("draft"), "{idx}");

    tie(&mut w, &alice, &format!("{{\"did\":\"{DID}\"}}"), 1, false);
    let uri = format!("at://{DID}/site.standard.publication/{}", crate::atproto::rkey(&alice.id()));
    assert_eq!(w.atproto_publication("alice").as_deref(), Some(uri.as_str()));
    // The path segment is a handle as written: case and `@` fold away.
    assert_eq!(w.atproto_publication("%40Alice").as_deref(), Some(uri.as_str()));
    let idx = w.atproto_index("alice").unwrap();
    assert!(idx.contains(&format!("<link rel=\"site.standard.publication\" href=\"{uri}\">")), "{idx}");

    // Nobody holds it, or it is not a handle.
    assert_eq!(w.atproto_publication("bob"), None);
    assert_eq!(w.atproto_index("bob"), None);
    assert_eq!(w.atproto_publication("alice/garden"), None);
    assert_eq!(w.atproto_publication(""), None);

    // A value that names no DID this host takes is no tie.
    tie(&mut w, &alice, "{\"did\":\"did:key:z6Mk\"}", 2, false);
    assert_eq!(w.atproto_publication("alice"), None);
    // The tie object taken back is no tie.
    tie(&mut w, &alice, &format!("{{\"did\":\"{DID}\"}}"), 3, false);
    assert!(w.atproto_publication("alice").is_some());
    tie(&mut w, &alice, "", 4, true);
    assert_eq!(w.atproto_publication("alice"), None);
    assert!(w.atproto_index("alice").is_some());
}

// r[verify atproto.verify.document]
#[test]
fn atproto_document_stub_names_the_record_for_a_published_page() {
    let (_t, mut w, alice, pg, pg2) = site();
    // Without a linked account the stub still sends a reader on.
    let stub = w.atproto_document("alice", "garden").unwrap();
    assert!(!stub.contains("site.standard.document"), "{stub}");
    assert!(stub.contains("content=\"0;url=/~alice/garden\""), "{stub}");

    tie(&mut w, &alice, &format!("{{\"did\":\"{DID}\"}}"), 1, false);
    let stub = w.atproto_document("alice", "garden").unwrap();
    let uri = format!("at://{DID}/site.standard.document/{}", crate::atproto::rkey(&pg));
    assert!(stub.contains(&format!("<link rel=\"site.standard.document\" href=\"{uri}\">")), "{stub}");
    // A namespaced name is a two-segment path.
    let stub = w.atproto_document("alice", "ta/hw1").unwrap();
    let uri2 = format!("at://{DID}/site.standard.document/{}", crate::atproto::rkey(&pg2));
    assert!(stub.contains(&uri2), "{stub}");
    assert!(stub.contains("url=/~alice/ta/hw1"), "{stub}");
    assert_ne!(uri, uri2);

    // An unpublished name, an unknown name and an unknown handle.
    assert_eq!(w.atproto_document("alice", "draft"), None);
    assert_eq!(w.atproto_document("alice", "nope"), None);
    assert_eq!(w.atproto_document("bob", "garden"), None);
    assert_eq!(w.atproto_document("alice", "%zz"), None);
}

#[test]
fn atproto_routes_hide_what_moderation_and_deletion_hide() {
    // r[verify keeper.ban.withhold] r[verify keeper.takedown.name]
    let (_t, mut w, alice, pg, _) = site();
    tie(&mut w, &alice, &format!("{{\"did\":\"{DID}\"}}"), 1, false);
    assert!(w.atproto_document("alice", "garden").is_some());

    // A name taken down answers as an unknown one; the rest stands.
    let key = format!("{}/garden", alice.id());
    w.takedown(TdKind::Name, &key, OP, "court order", false).unwrap();
    assert_eq!(w.atproto_document("alice", "garden"), None);
    assert!(!w.atproto_index("alice").unwrap().contains("garden"));
    assert!(w.atproto_document("alice", "ta/hw1").is_some());
    w.restore(TdKind::Name, &key, OP, "lifted").unwrap();
    assert!(w.atproto_document("alice", "garden").is_some());

    // A page taken down hides the name that binds it.
    w.takedown(TdKind::Page, &pg, OP, "court order", false).unwrap();
    assert_eq!(w.atproto_document("alice", "garden"), None);
    w.restore(TdKind::Page, &pg, OP, "lifted").unwrap();

    // A banned person answers exactly as nobody.
    w.ban(&alice.id(), OP, "spam").unwrap();
    assert_eq!(w.atproto_publication("alice"), None);
    assert_eq!(w.atproto_index("alice"), None);
    assert_eq!(w.atproto_document("alice", "garden"), None);
    w.unban(&alice.id(), OP, "appeal").unwrap();
    assert!(w.atproto_publication("alice").is_some());

    // A seized handle is nobody's.
    assert!(w.seize("alice").is_some());
    assert_eq!(w.atproto_publication("alice"), None);
    assert_eq!(w.atproto_index("alice"), None);
    assert_eq!(w.atproto_document("alice", "garden"), None);
}

#[test]
fn atproto_routes_forget_a_released_handle_and_a_deleted_account() {
    let (_t, mut w, alice, _, _) = site();
    tie(&mut w, &alice, &format!("{{\"did\":\"{DID}\"}}"), 1, false);
    assert!(w.atproto_publication("alice").is_some());
    // Released: the record stays as a tombstone, and answers nothing.
    cool(&mut w, &alice);
    let rec = Handle::sign("alice", &alice.id(), 2, true, &alice.dev, alice.ro.seq());
    w.on_frame(&alice.dev_id(), Frame::Handle { rec });
    assert!(w.handles["alice"].released);
    assert_eq!(w.atproto_publication("alice"), None);
    assert_eq!(w.atproto_index("alice"), None);
    assert_eq!(w.atproto_document("alice", "garden"), None);

    // Tied again, then the account is deleted.
    cool(&mut w, &alice);
    assert_eq!(claim_handle(&mut w, &alice, "alice", 3), Some((true, None)));
    assert!(w.atproto_document("alice", "garden").is_some());
    let out = w.on_frame(
        &alice.dev_id(),
        Frame::DelAccount {
            person: alice.id(),
            tag: "x".into(),
        },
    );
    assert!(
        frames(&out, &alice.dev_id())
            .iter()
            .any(|f| matches!(f, Frame::DelAccountOk { ok: true, .. })),
        "{out:?}"
    );
    assert_eq!(w.atproto_publication("alice"), None);
    assert_eq!(w.atproto_index("alice"), None);
    assert_eq!(w.atproto_document("alice", "garden"), None);
}

// r[verify nav.addr.site-owner]
#[test]
fn the_keeper_claims_more_handles_for_its_own_person() {
    let (_t, mut w) = host();
    w.boot();
    // `nina` is reserved: only the host's own person may hold it.
    assert!(w.claim_own_handle("nina"));
    assert!(w.claim_own_handle("nina"), "a second claim is not an error");
    // The handle answers like any person's: `/p/nina` is the index.
    assert!(w.atproto_index("nina").is_some());
    assert!(!w.claim_own_handle("not a handle"));
    // A handle someone else holds stays theirs.
    let alice = person(&mut w, "alice");
    assert_eq!(claim_handle(&mut w, &alice, "alice", 1), Some((true, None)));
    assert!(!w.claim_own_handle("alice"));
}
