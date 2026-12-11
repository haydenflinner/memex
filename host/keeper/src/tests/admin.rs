//! `keeper admin`: the request parser and `World::admin` end to end.

use super::*;
use crate::admin::{parse_cli, parse_time, Cmd, Req, Select};
use serde_json::{json, Value};

fn req(cmd: Cmd) -> Req {
    Req {
        by: "agent-1".into(),
        why: "test".into(),
        cmd,
    }
}

fn args(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_string).collect()
}

#[test]
fn times_parse() {
    let now = 1_800_000_000_000;
    assert_eq!(parse_time("2h", now).unwrap(), now - 7_200_000);
    assert_eq!(parse_time("30m", now).unwrap(), now - 1_800_000);
    assert_eq!(parse_time("3d", now).unwrap(), now - 3 * 86_400_000);
    assert_eq!(parse_time("1700000000000", now).unwrap(), 1_700_000_000_000);
    assert_eq!(parse_time("1970-01-02", now).unwrap(), 86_400_000);
    assert_eq!(parse_time("2026-11-28T10:00Z", now).unwrap(), 1_795_860_000_000);
    assert_eq!(parse_time("2026-11-28T10:00:30Z", now).unwrap(), 1_795_860_030_000);
    assert!(parse_time("yesterday", now).is_err());
}

#[test]
fn the_command_line_builds_requests() {
    let c = parse_cli(&args("--dir /var/lib/nina ban @spam --why flood"), 0, "me").unwrap();
    assert_eq!(c.dir, std::path::PathBuf::from("/var/lib/nina"));
    assert_eq!(c.req.unwrap(), Req { by: "me".into(), why: "flood".into(), cmd: Cmd::Ban { who: "@spam".into() } });
    let c = parse_cli(&args("takedown blob sabc --purge --by ops --why x"), 0, "me").unwrap();
    assert_eq!(
        c.req.unwrap().cmd,
        Cmd::Takedown { kind: TdKind::Blob, key: "sabc".into(), purge: true }
    );
    let c = parse_cli(&args("signups --since 1h --source relay: --idle --limit 5"), 3_600_000, "me").unwrap();
    assert_eq!(
        c.req.unwrap().cmd,
        Cmd::Signups {
            sel: Select { since: 0, source: "relay:".into(), idle: true, ..Select::default() },
            limit: 5
        }
    );
    // `--as` wins over `--by`: a forced ssh command pins who acts.
    let c = parse_cli(&args("--as agent --by root unban x --why y"), 0, "me").unwrap();
    assert_eq!(c.req.unwrap().by, "agent");
    let c = parse_cli(&args("--as agent --stdin"), 0, "me").unwrap();
    assert!(c.req.is_none() && c.fixed_by.as_deref() == Some("agent"));
    assert!(parse_cli(&args("takedown file x"), 0, "me").is_err());
    assert!(parse_cli(&args("explode"), 0, "me").is_err());
    // The wire form is what the socket carries.
    let r: Req = serde_json::from_value(json!({"by":"a","why":"b","cmd":{"op":"seize","handle":"x"}})).unwrap();
    assert_eq!(r.cmd, Cmd::Seize { handle: "x".into() });
}

#[test]
fn changes_need_by_and_why_and_are_logged() {
    // r[verify keeper.admin] r[verify keeper.modlog]
    let (_t, mut w) = host();
    let bob = person(&mut w, "bob");
    assert_eq!(claim_handle(&mut w, &bob, "bobby", 1), Some((true, None)));
    let mut no_why = req(Cmd::Ban { who: "@bobby".into() });
    no_why.why = " ".into();
    let v = w.admin(no_why);
    assert_eq!(v["ok"], false);
    assert!(!w.is_banned(&bob.id()));
    // Reads need neither.
    let v = w.admin(Req { by: String::new(), why: String::new(), cmd: Cmd::Stats });
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["persons"], 1);
    // A handle, a device id and a person id all name bob.
    let v = w.admin(req(Cmd::Ban { who: "@bobby".into() }));
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["person"], bob.id());
    assert!(w.is_banned(&bob.id()));
    let v = w.admin(req(Cmd::Unban { who: bob.dev_id() }));
    assert_eq!(v["ok"], true, "{v}");
    let v = w.admin(req(Cmd::Seize { handle: "bobby".into() }));
    assert_eq!(v["holder"], bob.id());
    let v = w.admin(req(Cmd::Log { limit: 10 }));
    let acts: Vec<&str> = v["log"].as_array().unwrap().iter().map(|r| r["action"].as_str().unwrap()).collect();
    assert_eq!(acts, vec!["seize", "unban", "ban"]);
    assert_eq!(v["log"][0]["by"], "agent-1");
    assert_eq!(v["log"][0]["why"], "test");
}

#[test]
fn a_takedown_by_handle_and_name() {
    let (_t, mut w) = host();
    let alice = person(&mut w, "alice");
    assert_eq!(claim_handle(&mut w, &alice, "alice", 1), Some((true, None)));
    let (pg, _) = page(&mut w, &alice);
    let rec = Name::sign(&alice.id(), "garden", &pg.id, 1, &alice.dev, alice.ro.seq());
    w.on_frame(&alice.dev_id(), Frame::Name { rec, capability: None, push: false });
    let v = w.admin(req(Cmd::Takedown { kind: TdKind::Name, key: "@alice/Garden".into(), purge: false }));
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["key"], format!("{}/garden", alice.id()));
    assert_eq!(v["published"], true);
    let v = w.admin(req(Cmd::Person { who: "alice".into() }));
    assert_eq!(v["name_list"][0]["hidden"], true, "{v}");
    assert_eq!(v["pages"][0]["id"], pg.id);
    let v = w.admin(req(Cmd::Restore { kind: TdKind::Name, key: "@alice/garden".into() }));
    assert_eq!(v["ok"], true, "{v}");
    let v = w.admin(req(Cmd::Restore { kind: TdKind::Name, key: "@alice/garden".into() }));
    assert_eq!(v["ok"], false);
}

#[test]
fn signups_list_by_arrival() {
    let (_t, mut w) = host();
    let t0 = now_ms();
    let alice = person(&mut w, "alice");
    let bob = person(&mut w, "bob");
    assert_eq!(claim_handle(&mut w, &bob, "bob", 1), Some((true, None)));
    let v = w.admin(req(Cmd::Signups { sel: Select { since: t0 - 1, ..Select::default() }, limit: 10 }));
    assert_eq!(v["count"], 2, "{v}");
    assert_eq!(v["persons"][0]["clock"], "keeper");
    let v = w.admin(req(Cmd::Signups { sel: Select { idle: true, ..Select::default() }, limit: 10 }));
    assert_eq!(v["count"], 1);
    assert_eq!(v["persons"][0]["id"], alice.id());
    let v = w.admin(req(Cmd::Signups { sel: Select { until: t0 - 1, ..Select::default() }, limit: 10 }));
    assert_eq!(v["count"], 0);
}

/// Seal `data` as a note to the host's own person, as `social.ts`
/// `report` does through `seal_post`.
fn note_to_host(w: &World, data: &Value) -> String {
    let ro = &w.rosters[w.person()];
    let r = Recipient::boxed(String::new(), ro).unwrap();
    let aad = format!("lit/post/1\0{}", w.person());
    literate_seal::boxkey::seal(&r.public, r.epoch, data.to_string().as_bytes(), aad.as_bytes()).unwrap()
}

fn post(w: &mut World, from: &Me, to: &str, body: String, tag: &str) -> Vec<Out> {
    w.on_frame(
        &from.dev_id(),
        Frame::Post {
            post: Post { to: to.to_string(), body, from: None, at: None, person: None, id: None },
            tag: Some(tag.to_string()),
        },
    )
}

#[test]
fn reports_reach_a_durable_queue() {
    // r[verify keeper.reports]
    let (_t, mut w) = host();
    w.boot();
    let host = w.person().to_string();
    let bob = person(&mut w, "bob");
    let spam = person(&mut w, "spam");
    let body = note_to_host(&w, &json!({ "t": "report", "who": spam.id(), "by": bob.id(), "why": "spam links", "at": 5 }));
    let out = post(&mut w, &bob, &host, body.clone(), "r1");
    assert!(frames(&out, &bob.dev_id()).iter().any(|f| matches!(f, Frame::PostOk { .. })), "{out:?}");
    // A replay of the tagged post files nothing new.
    post(&mut w, &bob, &host, body, "r1");
    // A note that is not a report stays sealed and out of the queue.
    let chat = note_to_host(&w, &json!({ "t": "hello" }));
    post(&mut w, &bob, &host, chat, "c1");
    let v = w.admin(req(Cmd::Reports { all: false, limit: 10 }));
    let rs = v["reports"].as_array().unwrap();
    assert_eq!(rs.len(), 1, "{v}");
    assert_eq!(rs[0]["who"], spam.id());
    assert_eq!(rs[0]["why"], "spam links");
    assert_eq!(rs[0]["from_person"], bob.id());
    let id = rs[0]["id"].as_i64().unwrap();
    let v = w.admin(req(Cmd::Person { who: spam.id() }));
    assert_eq!(v["reports_about"], 1);
    let v = w.admin(req(Cmd::ReportClose { id }));
    assert_eq!(v["ok"], true, "{v}");
    let v = w.admin(req(Cmd::Reports { all: false, limit: 10 }));
    assert!(v["reports"].as_array().unwrap().is_empty());
    let v = w.admin(req(Cmd::Reports { all: true, limit: 10 }));
    assert_eq!(v["reports"][0]["closed_by"], "agent-1");
}

#[test]
fn one_sender_cant_bury_the_queue() {
    let (_t, mut w) = host();
    w.boot();
    let host = w.person().to_string();
    let bob = person(&mut w, "bob");
    let mut ok = 0;
    for i in 0..(crate::admin::MAX_REPORTS_PER_SENDER + 3) {
        let body = note_to_host(&w, &json!({ "t": "report", "who": "x", "why": "y" }));
        let out = post(&mut w, &bob, &host, body, &format!("t{i}"));
        if frames(&out, &bob.dev_id()).iter().any(|f| matches!(f, Frame::PostOk { .. })) {
            ok += 1;
        }
    }
    assert_eq!(ok, crate::admin::MAX_REPORTS_PER_SENDER);
}
