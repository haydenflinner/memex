use super::*;
use literate_seal::boxkey::{BoxKey, History};
use literate_seal::roster::{
    self, device_slot, keycard_slot, Body, Draft, Recipient, Roster, Signer,
};
use std::collections::BTreeMap;

const NOW: i64 = 1_700_000_000_000;
const HOST: Mode = Mode::Host { now: NOW as u64 };

/// A person: its device key and roster, as the keeper holds them.
fn person(name: &str) -> (IdentityKey, Roster) {
    let keycard = IdentityKey::generate();
    let dev = IdentityKey::generate();
    let bk = BoxKey::mint(0);
    let to = [
        Recipient::ed(device_slot(&dev.device_id()), &dev.device_id()).unwrap(),
        Recipient::ed(keycard_slot(&keycard.device_id()), &keycard.device_id()).unwrap(),
    ];
    let key = roster::make_epoch(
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
        NOW as u64,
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
    (
        dev,
        Roster::genesis(&op, &roster::Alone, Mode::Replay).unwrap(),
    )
}

struct Me {
    dev: IdentityKey,
    ro: Roster,
}

impl Me {
    fn id(&self) -> String {
        self.ro.id.clone()
    }
    fn pay(&self, id: &str, to: &str, amount: u64) -> Tx {
        Tx::sign(
            id,
            Kind::Pay,
            &self.id(),
            to,
            amount,
            "",
            0,
            "",
            &self.id(),
            &self.dev,
            self.ro.seq(),
        )
    }
    fn hold(&self, id: &str, to: &str, amount: u64, timeout: u64) -> Tx {
        Tx::sign(
            id,
            Kind::Hold,
            &self.id(),
            to,
            amount,
            "",
            timeout,
            "work",
            &self.id(),
            &self.dev,
            self.ro.seq(),
        )
    }
    fn post(&self, id: &str, to: &str, hold: &str, amount: u64) -> Tx {
        Tx::sign(
            id,
            Kind::Post,
            &self.id(),
            to,
            amount,
            hold,
            0,
            "",
            &self.id(),
            &self.dev,
            self.ro.seq(),
        )
    }
    /// A void signed by `self`, as payer (`from == me`) or payee.
    fn void(&self, id: &str, from: &str, to: &str, hold: &str) -> Tx {
        Tx::sign(
            id,
            Kind::Void,
            from,
            to,
            0,
            hold,
            0,
            "",
            &self.id(),
            &self.dev,
            self.ro.seq(),
        )
    }
}

fn people() -> (Me, Me, Me, BTreeMap<String, Roster>) {
    let (kd, kr) = person("keeper");
    let (ad, ar) = person("alice");
    let (bd, br) = person("bot");
    let mut rosters = BTreeMap::new();
    for r in [&kr, &ar, &br] {
        rosters.insert(r.id.clone(), r.clone());
    }
    (
        Me { dev: kd, ro: kr },
        Me { dev: ad, ro: ar },
        Me { dev: bd, ro: br },
        rosters,
    )
}

fn id(n: u8) -> String {
    format!("{n:02x}").repeat(16)
}

/// Check, admit and apply. The host's path for a signed transaction.
fn enter(
    book: &mut Book,
    rosters: &dyn Resolve,
    t: Tx,
    now: i64,
) -> Result<Option<Entry>, &'static str> {
    check_tx(&t, rosters, Mode::Host { now: now as u64 })?;
    book.enter(t, now)
}

#[test]
fn signed_bytes_and_shape() {
    let (keeper, alice, bot, rosters) = people();
    let t = alice.pay(&id(1), &bot.id(), 5);
    assert_eq!(check_tx(&t, &rosters, HOST), Ok(()));
    // A byte of the record changed, the signature no longer covers it.
    let mut forged = t.clone();
    forged.amount = 500;
    assert_eq!(check_tx(&forged, &rosters, HOST), Err("bad signature"));
    // Signed by a device that isn't the payer's.
    let stranger = Tx::sign(
        &id(2),
        Kind::Pay,
        &alice.id(),
        &bot.id(),
        5,
        "",
        0,
        "",
        &alice.id(),
        &keeper.dev,
        alice.ro.seq(),
    );
    assert_eq!(
        check_tx(&stranger, &rosters, HOST),
        Err("not that person's device")
    );
    // The payee signing a pay for the payer.
    let bot_signs = Tx::sign(
        &id(3),
        Kind::Pay,
        &alice.id(),
        &bot.id(),
        5,
        "",
        0,
        "",
        &bot.id(),
        &bot.dev,
        bot.ro.seq(),
    );
    assert_eq!(check_tx(&bot_signs, &rosters, HOST), Err("not the payer"));
    // Shapes.
    assert_eq!(
        check_tx(&alice.pay("nope", &bot.id(), 5), &rosters, HOST),
        Err("bad id")
    );
    assert_eq!(
        check_tx(&alice.pay(&id(4), &alice.id(), 5), &rosters, HOST),
        Err("self")
    );
    assert_eq!(
        check_tx(&alice.pay(&id(5), &bot.id(), 0), &rosters, HOST),
        Err("zero")
    );
    assert_eq!(
        check_tx(
            &alice.pay(&id(6), &bot.id(), MAX_AMOUNT + 1),
            &rosters,
            HOST
        ),
        Err("too much")
    );
    assert_eq!(
        check_tx(
            &alice.hold(&id(7), &bot.id(), 1, MAX_HOLD_S + 1),
            &rosters,
            HOST
        ),
        Err("too long")
    );
    let long_memo = Tx::sign(
        &id(8),
        Kind::Pay,
        &alice.id(),
        &bot.id(),
        1,
        "",
        0,
        &"m".repeat(MAX_MEMO + 1),
        &alice.id(),
        &alice.dev,
        1,
    );
    assert_eq!(check_tx(&long_memo, &rosters, HOST), Err("bad memo"));
    // A host-made void never comes off the wire.
    let mut book = Book::new(&keeper.id());
    enter(
        &mut book,
        &rosters,
        keeper.pay(&id(9), &alice.id(), 10),
        NOW,
    )
    .unwrap();
    enter(
        &mut book,
        &rosters,
        alice.hold(&id(10), &bot.id(), 4, 0),
        NOW,
    )
    .unwrap();
    let x = book.expiry(&id(10)).unwrap();
    assert_eq!(check_tx(&x, &rosters, HOST), Err("bad id"));
    // JSON round trip keeps the record whole (the browser and keeper
    // must agree byte for byte on what `sig` covers).
    let json = serde_json::to_string(&t).unwrap();
    assert_eq!(serde_json::from_str::<Tx>(&json).unwrap(), t);
}

#[test]
fn only_the_issuer_runs_negative() {
    // r[verify ledger.jack]
    // r[verify ledger.covered]
    let (keeper, alice, bot, rosters) = people();
    let mut book = Book::new(&keeper.id());
    assert_eq!(
        enter(&mut book, &rosters, alice.pay(&id(1), &bot.id(), 1), NOW),
        Err("insufficient jacks")
    );
    let e = enter(
        &mut book,
        &rosters,
        keeper.pay(&id(2), &alice.id(), 10),
        NOW,
    )
    .unwrap()
    .unwrap();
    assert_eq!((e.seq, e.at), (1, NOW));
    assert_eq!(
        book.balance(&keeper.id()),
        Balance {
            posted: -10,
            held: 0
        }
    );
    assert_eq!(
        book.balance(&alice.id()),
        Balance {
            posted: 10,
            held: 0
        }
    );
    enter(
        &mut book,
        &rosters,
        alice.pay(&id(3), &bot.id(), 7),
        NOW + 1,
    )
    .unwrap();
    assert_eq!(
        enter(
            &mut book,
            &rosters,
            alice.pay(&id(4), &bot.id(), 4),
            NOW + 2
        ),
        Err("insufficient jacks")
    );
    assert_eq!(book.balance(&alice.id()).available(), 3);
    assert_eq!(book.balance(&bot.id()).posted, 7);
    // Nothing mints past the cap.
    assert_eq!(
        enter(
            &mut book,
            &rosters,
            keeper.pay(&id(5), &bot.id(), MAX_AMOUNT),
            NOW + 3
        ),
        Err("too much")
    );
}

#[test]
fn a_repeat_is_the_same_transaction() {
    // r[verify ledger.idempotent]
    let (keeper, alice, bot, rosters) = people();
    let mut book = Book::new(&keeper.id());
    enter(
        &mut book,
        &rosters,
        keeper.pay(&id(1), &alice.id(), 10),
        NOW,
    )
    .unwrap();
    let t = alice.pay(&id(2), &bot.id(), 3);
    let first = enter(&mut book, &rosters, t.clone(), NOW + 1)
        .unwrap()
        .unwrap();
    // Retried: nothing moves, the first stamp answers.
    assert_eq!(
        book.admit(&t, NOW + 50),
        Ok(Admit::Same {
            seq: first.seq,
            at: first.at
        })
    );
    assert_eq!(enter(&mut book, &rosters, t.clone(), NOW + 50), Ok(None));
    assert_eq!(book.balance(&bot.id()).posted, 3);
    // A different record under the same id is refused, even re-signed.
    let other = alice.pay(&id(2), &bot.id(), 4);
    assert_eq!(enter(&mut book, &rosters, other, NOW + 51), Err("exists"));
    assert_eq!(book.len(), 2);
}

#[test]
fn holds_post_void_and_expire() {
    // r[verify ledger.hold]
    let (keeper, alice, bot, rosters) = people();
    let mut book = Book::new(&keeper.id());
    enter(
        &mut book,
        &rosters,
        keeper.pay(&id(1), &alice.id(), 10),
        NOW,
    )
    .unwrap();
    // A hold reserves: available drops, posted does not.
    enter(
        &mut book,
        &rosters,
        alice.hold(&id(2), &bot.id(), 6, 60),
        NOW + 1,
    )
    .unwrap();
    assert_eq!(
        book.balance(&alice.id()),
        Balance {
            posted: 10,
            held: 6
        }
    );
    assert_eq!(book.balance(&alice.id()).available(), 4);
    assert_eq!(book.hold_expires(&id(2)), Some(NOW + 1 + 60_000));
    assert_eq!(
        enter(
            &mut book,
            &rosters,
            alice.pay(&id(3), &bot.id(), 5),
            NOW + 2
        ),
        Err("insufficient jacks")
    );
    // Only the payer posts; a post past the hold is refused; the rest returns.
    assert_eq!(
        enter(
            &mut book,
            &rosters,
            bot.post(&id(4), &alice.id(), &id(2), 6),
            NOW + 3
        ),
        Err("not that hold")
    );
    assert_eq!(
        enter(
            &mut book,
            &rosters,
            alice.post(&id(5), &bot.id(), &id(2), 7),
            NOW + 3
        ),
        Err("more than held")
    );
    enter(
        &mut book,
        &rosters,
        alice.post(&id(6), &bot.id(), &id(2), 5),
        NOW + 3,
    )
    .unwrap();
    assert_eq!(book.balance(&alice.id()), Balance { posted: 5, held: 0 });
    assert_eq!(book.balance(&bot.id()).posted, 5);
    // A hold settles once.
    assert_eq!(
        enter(
            &mut book,
            &rosters,
            alice.post(&id(7), &bot.id(), &id(2), 1),
            NOW + 4
        ),
        Err("settled")
    );
    assert_eq!(
        enter(
            &mut book,
            &rosters,
            alice.void(&id(8), &alice.id(), &bot.id(), &id(2)),
            NOW + 4
        ),
        Err("settled")
    );
    // The payee may refund a hold whole; the payer may void it.
    enter(
        &mut book,
        &rosters,
        alice.hold(&id(9), &bot.id(), 2, 0),
        NOW + 5,
    )
    .unwrap();
    enter(
        &mut book,
        &rosters,
        bot.void(&id(10), &alice.id(), &bot.id(), &id(9)),
        NOW + 6,
    )
    .unwrap();
    assert_eq!(book.balance(&alice.id()), Balance { posted: 5, held: 0 });
    enter(
        &mut book,
        &rosters,
        alice.hold(&id(11), &bot.id(), 2, 0),
        NOW + 7,
    )
    .unwrap();
    enter(
        &mut book,
        &rosters,
        alice.void(&id(12), &alice.id(), &bot.id(), &id(11)),
        NOW + 8,
    )
    .unwrap();
    assert_eq!(book.balance(&alice.id()).held, 0);
    // A stranger to the hold can't settle it.
    enter(
        &mut book,
        &rosters,
        alice.hold(&id(13), &bot.id(), 2, 0),
        NOW + 9,
    )
    .unwrap();
    let keeper_voids = keeper.void(&id(14), &alice.id(), &bot.id(), &id(13));
    assert_eq!(check_tx(&keeper_voids, &rosters, HOST), Err("not a party"));
    // The default timeout is a day; the host voids it then, not before.
    let day = DEFAULT_HOLD_S as i64 * 1000;
    assert_eq!(book.expired(NOW + 9 + day - 1), Vec::<String>::new());
    assert_eq!(book.expired(NOW + 9 + day), vec![id(13)]);
    let x = book.expiry(&id(13)).unwrap();
    assert_eq!(book.enter(x.clone(), NOW + 9 + day - 1), Err("not expired"));
    let e = book.enter(x, NOW + 9 + day).unwrap().unwrap();
    assert_eq!(
        (e.tx.kind, e.tx.id.as_str()),
        (Kind::Void, format!("x{}", id(13)).as_str())
    );
    assert_eq!(book.balance(&alice.id()), Balance { posted: 5, held: 0 });
    assert!(book.expiry(&id(13)).is_none());
}

#[test]
fn the_book_replays_and_refuses_what_no_longer_accounts() {
    // r[verify ledger.replay]
    let (keeper, alice, bot, rosters) = people();
    let mut book = Book::new(&keeper.id());
    let mut rows = Vec::new();
    for (t, at) in [
        (keeper.pay(&id(1), &alice.id(), 10), NOW),
        (alice.hold(&id(2), &bot.id(), 4, 0), NOW + 1),
        (alice.post(&id(3), &bot.id(), &id(2), 4), NOW + 2),
        (alice.pay(&id(4), &bot.id(), 1), NOW + 3),
    ] {
        rows.push(enter(&mut book, &rosters, t, at).unwrap().unwrap());
    }
    let (again, stop) = Book::replay(&keeper.id(), rows.clone());
    assert_eq!(stop, None);
    for p in [&keeper, &alice, &bot] {
        assert_eq!(again.balance(&p.id()), book.balance(&p.id()));
    }
    assert_eq!(again.seq(), 4);
    assert_eq!(again.next_expiry(), None);
    // A row that no longer accounts (a tampered amount) stops the replay
    // where it sits, the book holds what came before.
    let mut bad = rows.clone();
    bad[3].tx.amount = 100;
    let (part, stop) = Book::replay(&keeper.id(), bad);
    assert_eq!(stop, Some((4, "insufficient jacks")));
    assert_eq!((part.seq(), part.balance(&bot.id()).posted), (3, 4));
    // Out of order is a caller's bug, not a ledger state.
    let mut gap = rows.clone();
    gap.remove(1);
    assert_eq!(Book::replay(&keeper.id(), gap).1.map(|e| e.0), Some(3));
}

// r[verify venture.ledger-settlement]
/// A scripted venture round trip on the real ledger: the arrangement
/// is machine-readable, an order becomes one signed `pay` per share,
/// and the participant readback is computed from the ledger entries.
#[test]
fn venture_order_settles_as_ledger_payments() {
    let (keeper, alice, bot, mut rosters) = people();
    let (kd, kr) = person("kitchen");
    rosters.insert(kr.id.clone(), kr.clone());
    let kitchen = Me { dev: kd, ro: kr };
    let mut book = Book::new(&keeper.id());

    let mut venture = venture::Venture {
        id: "rooftop-meals".into(),
        title: "Rooftop meals".into(),
        prose: "The courier takes 70%, the kitchen 20%, the platform 10%.".into(),
        shares: vec![
            venture::Share {
                role: "courier".into(),
                person: bot.id(),
                percent: 70,
            },
            venture::Share {
                role: "kitchen".into(),
                person: kitchen.id(),
                percent: 20,
            },
            venture::Share {
                role: "platform".into(),
                person: keeper.id(),
                percent: 10,
            },
        ],
    };
    assert_eq!(
        venture::parse_card(&format!(
            "{}\n{}",
            venture.prose,
            venture::format_machine(&venture)
        ))
        .unwrap(),
        venture
    );

    // Bookkeeping needs a balance first. Here the keeper (the only
    // balance allowed negative) mints the customer's ten jacks.
    let fund = Tx::sign(
        &"00".repeat(16),
        Kind::Pay,
        &keeper.id(),
        &alice.id(),
        10,
        "",
        0,
        "welcome",
        &keeper.id(),
        &keeper.dev,
        keeper.ro.seq(),
    );
    assert_eq!(check_tx(&fund, &rosters, HOST), Ok(()));
    let mut entries = vec![book.enter(fund, NOW).unwrap().unwrap()];

    let order = "order-1";
    let mut txs = Vec::new();
    for (i, a) in venture::split(&venture, order, 10)
        .unwrap()
        .into_iter()
        .enumerate()
    {
        assert!(a.memo.len() <= 140);
        let tx = Tx::sign(
            &format!("{:02x}", i + 1).repeat(16),
            Kind::Pay,
            &alice.id(),
            &a.person,
            a.amount,
            "",
            0,
            &a.memo,
            &alice.id(),
            &alice.dev,
            alice.ro.seq(),
        );
        assert_eq!(check_tx(&tx, &rosters, HOST), Ok(()));
        entries.push(book.enter(tx.clone(), NOW + i as i64 + 1).unwrap().unwrap());
        txs.push(tx.id.clone());
    }
    assert_eq!(txs.len(), 3);

    let read = venture::settlement(entries.clone(), &venture, order, &alice.id()).unwrap();
    assert_eq!(
        read.iter()
            .map(|s| (s.role.as_str(), s.amount, s.txs.len()))
            .collect::<Vec<_>>(),
        [("courier", 7, 1), ("kitchen", 2, 1), ("platform", 1, 1)]
    );
    assert_eq!(book.balance(&bot.id()).posted, 7);
    assert_eq!(book.balance(&kitchen.id()).posted, 2);
    assert_eq!(book.balance(&keeper.id()).posted, -9);
    assert_eq!(book.balance(&alice.id()).posted, 0);

    // A payment with the same order memo to the wrong person is not a
    // settlement of that share.
    venture.shares[0].person = alice.id();
    let foreign = venture::settlement(entries.clone(), &venture, order, &alice.id()).unwrap();
    assert_eq!(foreign[0].amount, 0);
}
