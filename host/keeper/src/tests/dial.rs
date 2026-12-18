//! Dial numbers on the keeper (`dial.rs`): the extension directory with
//! first-claim-wins and reserved numbers, presence, ring and group-call
//! signalling on channel objects, and the voicemail dropbox on the inbox.
//! These replace the standalone SQLite dial service that lived in
//! `host/webhost/src/dial.rs`.

use super::*;

fn ext_rec(me: &Me, ext: &str, seq: u64, gone: bool, value: &str) -> Obj {
    let chans = vec![crate::dial::DIR_CHAN.to_string(), crate::dial::ext_chan(ext)];
    Obj::sign(
        &me.id(),
        &format!("{}{ext}", crate::dial::EXT_PREFIX),
        &chans,
        "",
        0,
        seq,
        gone,
        value,
        &me.dev,
        me.ro.seq(),
    )
}

fn put(w: &mut World, me: &Me, rec: Obj) -> (bool, Option<String>) {
    let out = w.on_frame(&me.dev_id(), Frame::Obj { rec, tag: Some("t".into()), kt: None });
    let (ok, why, _) = obj_ok(&out, &me.dev_id()).expect("objok");
    (ok, why)
}

fn claim(w: &mut World, me: &Me, ext: &str, seq: u64) -> (bool, Option<String>) {
    let value = format!(r#"{{"ext":"{ext}","display_name":"x","mode":"live_direct"}}"#);
    put(w, me, ext_rec(me, ext, seq, false, &value))
}

fn tune(w: &mut World, me: &Me, chan: &str) -> Vec<Out> {
    w.on_frame(
        &me.dev_id(),
        Frame::Tune {
            chans: vec![chan.into()],
            from: BTreeMap::new(),
        },
    )
}

fn sig(me: &Me, id: &str, chan: &str, seq: u64, gone: bool, value: &str) -> Obj {
    Obj::sign(&me.id(), id, &[chan.to_string()], "", 0, seq, gone, value, &me.dev, me.ro.seq())
}

/// `0` is the Operator's and the emergency and service numbers are
/// nobody's: a person's claim is refused as `reserved`, the keeper's own
/// person may hold them.
/// r[verify dial.ext.reserved]
#[test]
fn reserved_numbers_refuse_every_person() {
    let (_t, mut w) = host();
    w.boot();
    let bob = person(&mut w, "bob");
    for ext in ["0", "000", "911", "112", "999", "411"] {
        assert_eq!(claim(&mut w, &bob, ext, 1), (false, Some("reserved".into())), "{ext}");
    }
    // A non-canonical spelling cannot dodge the list.
    let chans = vec![crate::dial::DIR_CHAN.to_string(), crate::dial::ext_chan("00")];
    let rec = Obj::sign(&bob.id(), "dial.ext.00", &chans, "", 0, 1, false, "{}", &bob.dev, bob.ro.seq());
    assert_eq!(put(&mut w, &bob, rec), (false, Some("bad extension".into())));
    // The keeper's own person holds the Operator number.
    let host = w.person().to_string();
    let host_dev = w.device.device_id();
    w.on_hi(&host_dev, who("operator"));
    let chans = vec![crate::dial::DIR_CHAN.to_string(), crate::dial::ext_chan("0")];
    let as_of = w.rosters[&host].seq();
    let rec = Obj::sign(&host, "dial.ext.0", &chans, "", 0, 1, false, r#"{"ext":"0"}"#, &w.device, as_of);
    let out = w.on_frame(&host_dev, Frame::Obj { rec, tag: Some("op".into()), kt: None });
    assert_eq!(obj_ok(&out, &host_dev).map(|o| o.0), Some(true), "{out:?}");
    assert_eq!(w.dial_owners.get("0"), Some(&host));
}

/// Two persons race for one number: the first stored claim holds it, the
/// second is refused as `taken`, and the rule survives a restart.
/// r[verify dial.ext.claim]
#[test]
fn first_claim_wins_and_survives_restart() {
    let (t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    assert_eq!(claim(&mut w, &alice, "42", 1), (true, None));
    assert_eq!(claim(&mut w, &bob, "42", 1), (false, Some("taken".into())));
    // The holder's own update (a presence change) still lands.
    assert_eq!(claim(&mut w, &alice, "42", 2), (true, None));
    // One number per person.
    assert_eq!(claim(&mut w, &alice, "43", 1), (false, Some("one extension per person".into())));
    // A record that names the wrong channels is refused.
    let rec = Obj::sign(&bob.id(), "dial.ext.77", &[crate::dial::DIR_CHAN.to_string()], "", 0, 1, false, "{}", &bob.dev, bob.ro.seq());
    assert_eq!(put(&mut w, &bob, rec), (false, Some("bad channels".into())));

    // Reopen the store: the claim still holds.
    drop(w);
    let mut w = World::open(t.path(), "keeper").unwrap();
    w.on_hi(&alice.dev_id(), who("alice"));
    w.on_hi(&bob.dev_id(), who("bob"));
    assert_eq!(w.dial_owners.get("42"), Some(&alice.id()));
    assert_eq!(claim(&mut w, &bob, "42", 2), (false, Some("taken".into())));

    // The holder releases it with the tombstone; the next claim wins.
    let rel = ext_rec(&alice, "42", 3, true, "");
    assert_eq!(put(&mut w, &alice, rel), (true, None));
    assert_eq!(claim(&mut w, &bob, "42", 3), (true, None));
    assert_eq!(claim(&mut w, &alice, "42", 4), (false, Some("taken".into())));
    assert_eq!(claim(&mut w, &alice, "43", 2), (true, None));
}

/// A lookup is a tune of `dial:ext:<N>`: the backlog holds the live
/// record of a claimed number and nothing for a free one, and an owner's
/// presence change reaches every tuned reader live.
/// r[verify dial.ext.lookup]
#[test]
fn lookup_and_presence_ride_the_extension_channel() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let carol = person(&mut w, "carol");
    assert_eq!(claim(&mut w, &alice, "42", 1), (true, None));
    let out = tune(&mut w, &carol, "dial:ext:42");
    let recs = objs_of(&out, &carol.dev_id());
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].person, alice.id());
    let out = tune(&mut w, &carol, "dial:ext:77");
    assert!(objs_of(&out, &carol.dev_id()).is_empty());
    assert!(frames(&out, &carol.dev_id()).iter().any(|f| matches!(f, Frame::Objects { chan, .. } if chan == "dial:ext:77")));
    // Presence: the owner's update is pushed to the tuned reader.
    let value = r#"{"ext":"42","mode":"offline"}"#;
    let out = w.on_frame(&alice.dev_id(), Frame::Obj { rec: ext_rec(&alice, "42", 2, false, value), tag: None, kt: None });
    let pushed = objs_of(&out, &carol.dev_id());
    assert_eq!(pushed.len(), 1);
    assert_eq!(pushed[0].value, value);
}

/// Ringing and call signalling: a caller's ring reaches the owner tuned
/// to `dial:ring:<N>`, the owner's answer reaches only the caller's device
/// channel, and a group roster is the backlog of `dial:group:<N>`.
/// r[verify dial.ring.signal]
#[test]
fn ring_and_group_signals_reach_only_their_channels() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let carol = person(&mut w, "carol");
    assert_eq!(claim(&mut w, &alice, "42", 1), (true, None));
    tune(&mut w, &alice, "dial:ring:42");
    let bob_box = format!("dial:to:{}", bob.dev_id());
    tune(&mut w, &bob, &bob_box);

    // Bob rings #42.
    let ring = sig(&bob, "dial.call.42", "dial:ring:42", 1, false, "sealed-ring");
    let out = w.on_frame(&bob.dev_id(), Frame::Obj { rec: ring, tag: None, kt: None });
    assert_eq!(objs_of(&out, &alice.dev_id()).len(), 1);
    assert!(objs_of(&out, &carol.dev_id()).is_empty());

    // Alice answers on Bob's device channel; Carol hears nothing.
    let id = format!("dial.sig.{}", bob.dev_id());
    let ans = sig(&alice, &id, &bob_box, 1, false, "sealed-accept");
    let out = w.on_frame(&alice.dev_id(), Frame::Obj { rec: ans, tag: None, kt: None });
    let to_bob = objs_of(&out, &bob.dev_id());
    assert_eq!(to_bob.len(), 1);
    assert_eq!(to_bob[0].value, "sealed-accept");
    assert!(objs_of(&out, &carol.dev_id()).is_empty());
    // The next signal replaces the last (offer, answer, ICE): each is pushed.
    let ice = sig(&alice, &id, &bob_box, 2, false, "sealed-ice");
    let out = w.on_frame(&alice.dev_id(), Frame::Obj { rec: ice, tag: None, kt: None });
    assert_eq!(objs_of(&out, &bob.dev_id())[0].value, "sealed-ice");

    // Group call: two members join; a late tuner reads the roster.
    for (me, seq) in [(&alice, 1), (&bob, 1)] {
        let j = sig(me, "dial.group.42", "dial:group:42", seq, false, "joined");
        w.on_frame(&me.dev_id(), Frame::Obj { rec: j, tag: None, kt: None });
    }
    let out = tune(&mut w, &carol, "dial:group:42");
    assert_eq!(objs_of(&out, &carol.dev_id()).len(), 2);
    // Bob leaves with the tombstone; the tuned member hears it.
    let leave = sig(&bob, "dial.group.42", "dial:group:42", 2, true, "");
    let out = w.on_frame(&bob.dev_id(), Frame::Obj { rec: leave, tag: None, kt: None });
    let heard = objs_of(&out, &carol.dev_id());
    assert_eq!(heard.len(), 1);
    assert!(heard[0].gone);
}

/// The voicemail dropbox is the owner's inbox: a caller can append a
/// sealed note, cannot read the owner's inbox and cannot delete from it;
/// only the owner's device reads and deletes (`ack`).
/// r[verify dial.voicemail.dropbox]
#[test]
fn voicemail_dropbox_is_append_only_for_callers() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let mallory = person(&mut w, "mallory");
    let out = w.on_frame(
        &bob.dev_id(),
        Frame::Post {
            post: Post { to: alice.id(), body: "sealed-voicemail".into(), from: None, at: None, person: None, id: None },
            tag: Some("vm1".into()),
        },
    );
    assert!(frames(&out, &bob.dev_id()).iter().any(|f| matches!(f, Frame::PostOk { .. })), "{out:?}");

    // Bob's own inbox does not hold Alice's voicemail.
    let out = w.on_frame(&bob.dev_id(), Frame::Inbox { since: 0 });
    assert!(matches!(frames(&out, &bob.dev_id())[0], Frame::Posts { posts } if posts.is_empty()));

    // Alice reads it, with the host's id and the sender's person.
    let out = w.on_frame(&alice.dev_id(), Frame::Inbox { since: 0 });
    let id = match frames(&out, &alice.dev_id())[0] {
        Frame::Posts { posts } => {
            assert_eq!(posts.len(), 1);
            assert_eq!(posts[0].body, "sealed-voicemail");
            assert_eq!(posts[0].person.as_deref(), Some(bob.id().as_str()));
            posts[0].id.unwrap()
        }
        f => panic!("{f:?}"),
    };

    // Neither the caller nor a stranger can delete it.
    for me in [&bob, &mallory] {
        let out = w.on_frame(&me.dev_id(), Frame::Ack { ids: vec![id], tag: Some("x".into()) });
        assert!(matches!(frames(&out, &me.dev_id())[0], Frame::AckOk { ids, .. } if ids.is_empty()));
    }
    let out = w.on_frame(&alice.dev_id(), Frame::Inbox { since: 0 });
    assert!(matches!(frames(&out, &alice.dev_id())[0], Frame::Posts { posts } if posts.len() == 1));

    // The owner deletes it.
    let out = w.on_frame(&alice.dev_id(), Frame::Ack { ids: vec![id], tag: Some("d".into()) });
    assert!(matches!(frames(&out, &alice.dev_id())[0], Frame::AckOk { ids, .. } if ids == &vec![id]));
    let out = w.on_frame(&alice.dev_id(), Frame::Inbox { since: 0 });
    assert!(matches!(frames(&out, &alice.dev_id())[0], Frame::Posts { posts } if posts.is_empty()));
}

fn operator_record(w: &World, seq: u64, target: &str, until: i64) -> Obj {
    let mut chans = vec!["dial:dir".into(), "dial:ext:0".into()];
    if !target.is_empty() {
        chans.push(format!("dial:grant:{target}:{until}"));
    }
    Obj::sign(
        &w.person, "dial.ext.0", &chans, "", 0, seq, false,
        r#"{"ext":"0"}"#, &w.device, w.rosters[&w.person].seq(),
    )
}

fn submit_operator(w: &mut World, rec: Obj) -> (bool, Option<String>) {
    let dev = w.device.device_id();
    let out = w.on_frame(&dev, Frame::Obj { rec, tag: Some("operator".into()), kt: None });
    let (ok, why, _) = obj_ok(&out, &dev).unwrap();
    (ok, why)
}

// r[verify dial.operator.delegate]
#[test]
fn operator_rejects_forgery_unknown_accounts_and_expired_grants() {
    let (_t, mut w) = host();
    w.boot();
    w.on_hi(&w.device.device_id(), who("keeper"));
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let good = operator_record(&w, 1, &alice.id(), 0);
    let mut forged = good.clone();
    forged.chans = operator_record(&w, 1, &bob.id(), 0).chans;
    assert_eq!(submit_operator(&mut w, forged.clone()), (false, Some("bad signature".into())));
    let impostor = Obj::sign(
        &w.person, &good.id, &good.chans, "", 0, 1, false, &good.value, &bob.dev, good.as_of,
    );
    assert!(!submit_operator(&mut w, impostor).0);
    for (target, until) in [
        (alice.dev_id(), 0), (w.person.clone(), 0), (alice.id(), -1),
        (alice.id(), now_ms() - 1), ("@alice".to_string(), 0),
    ] {
        let bad = operator_record(&w, 1, &target, until);
        assert!(!submit_operator(&mut w, bad).0);
        assert_eq!(w.operator_at(now_ms()), w.person());
    }
    assert!(submit_operator(&mut w, good).0);
    assert_eq!(submit_operator(&mut w, forged), (false, Some("bad signature".into())));
    assert!(!put(&mut w, &alice, ext_rec(&alice, "0", 2, true, "")).0);
    assert!(!claim(&mut w, &alice, "0", 3).0);
    assert!(!claim(&mut w, &alice, "911", 1).0);
    assert!(claim(&mut w, &alice, "42", 1).0);
    assert_eq!(w.operator_at(now_ms()), alice.id());
}

// r[verify dial.operator.delegate]
#[test]
fn operator_moves_pushes_and_reclaim_survives_replay_and_restart() {
    let (t, mut w) = host();
    w.boot();
    w.on_hi(&w.device.device_id(), who("keeper"));
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    let caller = person(&mut w, "caller");
    let first = operator_record(&w, 1, &alice.id(), 0);
    assert!(submit_operator(&mut w, first.clone()).0);
    drop(w);
    let mut w = World::open(t.path(), "keeper").unwrap();
    w.on_hi(&w.device.device_id(), who("keeper"));
    w.on_hi(&caller.dev_id(), who("caller"));
    for (me, endpoint) in [(&alice, "https://push.example/a"), (&bob, "https://push.example/b")] {
        w.on_hi(&me.dev_id(), who("phone"));
        assert!(put(&mut w, me, push_obj(me, 1, false, &webpush_reg(endpoint))).0);
    }
    let ring = |w: &mut World, id: &str| {
        assert!(put(w, &caller, sig(&caller, id, "dial:ring:0", 1, false, "sealed")).0);
        w.take_ring_pushes().into_iter().map(|p| p.owner).collect::<Vec<_>>()
    };
    assert_eq!(ring(&mut w, "dial.call.a"), vec![alice.id()]);
    let until = now_ms() + 60_000;
    let second = operator_record(&w, 2, &bob.id(), until);
    assert!(submit_operator(&mut w, second.clone()).0);
    assert_eq!(ring(&mut w, "dial.call.b"), vec![bob.id()]);
    assert_eq!(w.operator_at(until - 1), bob.id());
    assert_eq!(w.operator_at(until), w.person());
    let reclaim = operator_record(&w, 3, "", 0);
    assert!(submit_operator(&mut w, reclaim).0);
    assert!(!submit_operator(&mut w, first).0);
    assert!(ring(&mut w, "dial.call.c").is_empty());
    drop(w);
    let mut w = World::open(t.path(), "keeper").unwrap();
    w.on_hi(&w.device.device_id(), who("keeper"));
    assert_eq!(submit_operator(&mut w, second), (false, Some("stale".into())));
    assert_eq!(w.operator_at(now_ms()), w.person());
}

// r[verify dial.operator.delegate]
#[test]
fn deleting_the_line_never_revives_an_open_grant() {
    let (t, mut w) = host();
    w.boot();
    w.on_hi(&w.device.device_id(), who("keeper"));
    let alice = person(&mut w, "alice");
    let grant = operator_record(&w, 1, &alice.id(), 0);
    assert!(submit_operator(&mut w, grant.clone()).0);
    let gone = Obj::sign(
        &w.person, &grant.id, &grant.chans, "", 0, 2, true, "", &w.device, grant.as_of,
    );
    assert!(submit_operator(&mut w, gone).0);
    w.sweep_objs(now_ms() + OBJ_GONE_TTL_MS + 1);
    drop(w);
    let mut w = World::open(t.path(), "keeper").unwrap();
    w.on_hi(&w.device.device_id(), who("keeper"));
    assert_eq!(submit_operator(&mut w, grant), (false, Some("stale".into())));
    assert_eq!(w.operator_at(now_ms()), w.person());
}
