//! A scripted flood of new persons: per-source buckets slow it down,
//! and the operator's bulk commands clean up after it.

use super::*;
use crate::admin::{Cmd, Req, Select};
use serde_json::Value;

fn req(cmd: Cmd) -> Req {
    Req {
        by: "agent-1".into(),
        why: "flood 2026-11-28".into(),
        cmd,
    }
}

#[test]
fn one_source_cant_drain_the_new_person_bucket() {
    // r[verify keeper.newperson.source]
    with_frozen_clock(now_ms(), || {
        let (_t, mut w) = host();
        let mut made = 0;
        let refused = loop {
            match try_person_from(&mut w, "bot", "ip:203.0.113.9") {
                Ok(_) => made += 1,
                Err(why) => break why,
            }
            assert!(made <= 200, "the source bucket never ran dry");
        };
        assert_eq!(refused, "rate");
        assert_eq!(made, NEW_KEYS_BURST as usize);
        // A stranger through the relay still gets in.
        assert!(try_person_from(&mut w, "stranger", "relay:nina.family").is_ok());
        // The refusals count against the source, for `admin stats`.
        assert!(w.hits["source:ip:203.0.113.9"]["new-person"] >= 1);
        // The arrivals carry the source, so `signups --source` finds them.
        let v = w.admin(req(Cmd::Signups {
            sel: Select { source: "ip:203.0.113.".into(), ..Select::default() },
            limit: 1,
        }));
        assert_eq!(v["count"], made, "{v}");
        assert_eq!(v["by_source"]["ip:203.0.113.9"], made);
    });
}

#[test]
fn ban_bulk_counts_first_then_bans() {
    // r[verify keeper.flood.bulk]
    let (_t, mut w) = host();
    let alice = person_from(&mut w, "alice", "relay:nina.family");
    let bots: Vec<Me> = (0..4).map(|i| person_from(&mut w, &format!("bot{i}"), "ip:198.51.100.7")).collect();
    let sel = Select { source: "ip:198.51.100.".into(), ..Select::default() };
    let v = w.admin(Req { by: String::new(), why: String::new(), cmd: Cmd::BanBulk { sel: sel.clone(), yes: false, max: 1000 } });
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["dry_run"], true);
    assert_eq!(v["would_ban"], 4);
    assert!(bots.iter().all(|b| !w.is_banned(&b.id())));
    let v = w.admin(req(Cmd::BanBulk { sel, yes: true, max: 3 }));
    assert_eq!(v["banned"], 3, "{v}");
    assert_eq!(v["left"], 1);
    assert!(!w.is_banned(&alice.id()));
}

#[test]
fn purge_bulk_cleans_a_flood_and_spares_the_linked() {
    // r[verify keeper.purge] r[verify keeper.flood.bulk]
    let (t, mut w) = host();
    // Booted, the host mints welcome jacks to each new person: the
    // ledger keeps those rows after a purge and must still replay.
    w.boot();
    let alice = person_from(&mut w, "alice", "relay:nina.family");
    let (mut apg, ak) = page(&mut w, &alice);
    let t0 = now_ms();
    let src = "ip:192.0.2.66";
    let bots: Vec<Me> = (0..4).map(|i| person_from(&mut w, &format!("bot{i}"), src)).collect();
    let mut pages = Vec::new();
    for (i, b) in bots.iter().enumerate() {
        let (pg, k) = page(&mut w, b);
        put(&mut w, b, &pg, &k, b"spam");
        put_blob(&mut w, b, &sid(40 + i as u8), b"spam picture");
        let rec = Name::sign(&b.id(), "spam", &pg.id, 1, &b.dev, b.ro.seq());
        w.on_frame(&b.dev_id(), Frame::Name { rec, capability: None, push: false });
        pages.push((pg, k));
    }
    // bot0 joined alice's page: purging it would break her roster.
    add(&mut w, &alice, &mut apg, &ak, &bots[0], Role::Write);
    // bot1 added bot2 to its own page: they purge together.
    let k1 = pages[1].1;
    add(&mut w, &bots[1], &mut pages[1].0, &k1, &bots[2], Role::Write);
    let sel = Select { since: t0, source: src.into(), ..Select::default() };

    let v = w.admin(Req { by: String::new(), why: String::new(), cmd: Cmd::PurgeBulk { sel: sel.clone(), yes: false, max: 1000 } });
    assert_eq!(v["dry_run"], true, "{v}");
    assert_eq!(v["count"], 4);
    assert_eq!(v["would_purge"], 3);
    assert_eq!(v["skipped"], 1);
    assert_eq!(v["skipped_preview"][0]["id"], bots[0].id());
    assert!(w.rosters.contains_key(&bots[1].id()), "a dry run changes nothing");

    let v = w.admin(req(Cmd::PurgeBulk { sel, yes: true, max: 1000 }));
    assert_eq!(v["purged"], 3, "{v}");
    assert!(v["blob_bytes"].as_u64().unwrap() > 0);
    for b in &bots[1..] {
        assert!(!w.rosters.contains_key(&b.id()));
        assert!(w.is_banned(&b.id()));
        assert!(w.names.keys().all(|(p, _)| *p != b.id()));
        assert_eq!(w.vfs_bytes.get(&b.id()).copied().unwrap_or(0), 0);
    }
    assert!(w.rosters.contains_key(&bots[0].id()));
    let log: Value = w.admin(req(Cmd::Log { limit: 10 }));
    assert_eq!(log["log"].as_array().unwrap().iter().filter(|r| r["action"] == "purge-person").count(), 3);

    // A restart replays cleanly: alice's page and bot0 stay, the purged
    // persons are gone, and their genesis can't come back.
    let dir = t.path().to_path_buf();
    drop(w);
    let mut w = World::open(&dir, "keeper").unwrap();
    assert_eq!(w.ledger_frozen, None);
    assert!(w.rosters.contains_key(&apg.id));
    assert!(w.rosters.contains_key(&bots[0].id()));
    assert!(!w.rosters.contains_key(&bots[2].id()));
    let first = bots[2].ro.ops()[0].clone();
    w.on_hi(&bots[2].dev_id(), who("bot2"));
    let out = w.on_frame(
        &bots[2].dev_id(),
        Frame::Roster { id: bots[2].id(), ops: vec![first], more: None, missing: None, wipe: None, capability: None, push: false },
    );
    assert_eq!(denied(&out, &bots[2].dev_id()).as_deref(), Some("banned"));
}

#[test]
fn purge_refuses_the_host_and_strangers() {
    let (_t, mut w) = host();
    w.boot();
    let p = w.person().to_string();
    let v = w.admin(req(Cmd::Purge { who: p, yes: true }));
    assert_eq!(v["purged"], 0, "{v}");
    assert_eq!(v["skipped"], 1);
}

#[test]
fn the_relay_names_each_browser_source() {
    // r[verify keeper.relay.access] r[verify keeper.newperson.source]
    with_frozen_clock(now_ms(), || {
        let (_t, mut w) = host();
        // The relay reports each endpoint's address as it connects; the
        // endpoint's link to the keeper then comes "through the relay".
        let make = |w: &mut World, ip: &str| -> Result<Me, String> {
            let dev = IdentityKey::generate();
            assert!(w.relay_access(&dev.device_id(), Some(ip)));
            try_person_dev(w, "browser", "relay:nina.family", dev)
        };
        let a = make(&mut w, "203.0.113.5").unwrap();
        assert_eq!(w.arrivals[&a.id()].1, "ip:203.0.113.5");
        let v6 = make(&mut w, "2001:db8:7:8::1").unwrap();
        assert_eq!(w.arrivals[&v6.id()].1, "ip6:2001:db8:7:8::/64");
        // A script behind one address drains its own bucket only.
        let mut made = 1;
        while make(&mut w, "203.0.113.5").is_ok() {
            made += 1;
            assert!(made <= 200);
        }
        assert_eq!(made, NEW_KEYS_BURST as usize);
        assert!(make(&mut w, "198.51.100.20").is_ok());
        // An endpoint the relay never reported keeps the relay as its source.
        let plain = try_person_from(&mut w, "native", "relay:nina.family").unwrap();
        assert_eq!(w.arrivals[&plain.id()].1, "relay:nina.family");
        // A banned person's device is refused at the relay.
        w.ban(&a.id(), "op", "spam").unwrap();
        assert!(!w.relay_access(&a.dev_id(), Some("203.0.113.5")));
        assert!(w.relay_access(&v6.dev_id(), None));
    });
}
