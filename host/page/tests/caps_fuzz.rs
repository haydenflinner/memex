//! Capability-ledger property tests (caps.rs): random grant sets,
//! holders, bearer tokens, leases and punch cards. The invariants
//! every gate relies on. Unlike the unit tests in `caps.rs`, which
//! pin hand-picked ledgers, these hammer `Page`'s ledger API with
//! arbitrary op sequences and check the gates against a model of the
//! spec:
//!
//!   * `caps_permits`/`publish_allows` never admit a request the ledger
//!     has no live, satisfied, well-signed grant for, and always admit
//!     when one exists (sound + complete vs the parsed records)
//!   * `holder_satisfied` never admits without evidence: `key:` wants
//!     the exact token, `peer:`/bare ids want that peer, `any`/`public`
//!     want an identified peer, and no anonymous requester is admitted
//!   * consumed, expired, revoked, released and spent grants never
//!     satisfy, `uses:N` admits exactly N exercises then dies
//!   * evidence is monotone: presenting *more* (a token, an identity)
//!     can only gain admission, never lose it; pushing `now` forward
//!     can only lose it
//!   * on a stamped ledger, unsigned or forged records never satisfy
//!   * replicas agree: the same ops replayed through export/import
//!     answer every gate identically
//!
//! Run: cargo test -p literate-page --test caps_fuzz

use ed25519_dalek::Signer;
use literate_page::caps::{self, Cap, CapState};
use literate_page::Page;
use proptest::prelude::*;

/// Small pools so random requests actually collide with grants.
const PEERS: [&str; 5] = ["alice", "bob", "carol", "dave", "erin"];
const TOKENS: [&str; 5] = ["tok0", "tok1", "tok2", "tok3", "tok4"];
const RIGHTS: [&str; 4] = ["publish", "write", "read", "sync"];
const TARGETS: [&str; 3] = ["self", "page:x", "vm:deadbeef"];
const STATES: [CapState; 4] = [
    CapState::Open,
    CapState::Consumed,
    CapState::Released,
    CapState::Revoked,
];

#[derive(Debug, Clone)]
enum Holder {
    Public,
    Any,
    Peer(usize),
    BarePeer(usize),
    Key(usize),
    EmptyKey,
    Weird,
}

fn holder_str(h: &Holder) -> String {
    match h {
        Holder::Public => "public".into(),
        Holder::Any => "any".into(),
        Holder::Peer(i) => format!("peer:{}", PEERS[i % PEERS.len()]),
        Holder::BarePeer(i) => PEERS[i % PEERS.len()].into(),
        Holder::Key(i) => format!("key:{}", TOKENS[i % TOKENS.len()]),
        Holder::EmptyKey => "key:".into(),
        Holder::Weird => "bot:zaphod".into(),
    }
}

fn arb_holder() -> impl Strategy<Value = Holder> {
    prop_oneof![
        Just(Holder::Public),
        Just(Holder::Any),
        any::<usize>().prop_map(Holder::Peer),
        any::<usize>().prop_map(Holder::BarePeer),
        (any::<usize>(), any::<usize>(), any::<usize>()).prop_map(|(i, _, _)| Holder::Key(i)),
        Just(Holder::EmptyKey),
        Just(Holder::Weird),
    ]
}

/// One ledger mutation against a `Page`.
#[derive(Debug, Clone)]
enum LedgerOp {
    Mint {
        right: usize,
        target: usize,
        holder: Holder,
        until: Option<i64>,
        uses: Option<i64>,
    },
    SetState {
        which: usize,
        state: usize,
    },
    SetUntil {
        which: usize,
        until: Option<i64>,
    },
    SetUses {
        which: usize,
        uses: Option<i64>,
    },
    Consume {
        which: usize,
    },
}

fn arb_op() -> impl Strategy<Value = LedgerOp> {
    prop_oneof![
        (
            any::<usize>(),
            any::<usize>(),
            arb_holder(),
            prop::option::of(-1_000i64..3_000),
            prop::option::of(-1i64..4)
        )
            .prop_map(|(right, target, holder, until, uses)| LedgerOp::Mint {
                right,
                target,
                holder,
                until,
                uses,
            }),
        (any::<usize>(), any::<usize>())
            .prop_map(|(which, state)| LedgerOp::SetState { which, state }),
        (any::<usize>(), prop::option::of(-1_000i64..3_000))
            .prop_map(|(which, until)| LedgerOp::SetUntil { which, until }),
        (any::<usize>(), prop::option::of(-1i64..4))
            .prop_map(|(which, uses)| LedgerOp::SetUses { which, uses }),
        any::<usize>().prop_map(|which| LedgerOp::Consume { which }),
    ]
}

fn apply(page: &mut Page, ops: &[LedgerOp]) {
    for op in ops {
        let ids: Vec<String> = page.caps().into_iter().map(|c| c.id).collect();
        match op {
            LedgerOp::Mint {
                right,
                target,
                holder,
                until,
                uses,
            } => {
                let id = page
                    .caps_add(
                        RIGHTS[right % RIGHTS.len()],
                        TARGETS[target % TARGETS.len()],
                        &holder_str(holder),
                    )
                    .unwrap();
                if let Some(u) = until {
                    page.caps_set_until(&id, Some(*u)).unwrap();
                }
                if let Some(u) = uses {
                    page.caps_set_uses(&id, Some(*u)).unwrap();
                }
            }
            LedgerOp::SetState { which, state } if !ids.is_empty() => {
                page.caps_set_state(&ids[which % ids.len()], STATES[state % STATES.len()])
                    .unwrap();
            }
            LedgerOp::SetUntil { which, until } if !ids.is_empty() => {
                page.caps_set_until(&ids[which % ids.len()], *until)
                    .unwrap();
            }
            LedgerOp::SetUses { which, uses } if !ids.is_empty() => {
                page.caps_set_uses(&ids[which % ids.len()], *uses).unwrap();
            }
            LedgerOp::Consume { which } if !ids.is_empty() => {
                let _ = page.caps_consume(&ids[which % ids.len()]);
            }
            _ => {}
        }
    }
}

/// A random gate request: which peer asks, which token they present
/// (or none), when they ask.
#[derive(Debug, Clone)]
struct Request {
    peer: usize,
    anonymous: bool,
    key: Option<usize>,
    wrong_key: bool,
    now: i64,
}

fn arb_request() -> impl Strategy<Value = Request> {
    (
        any::<usize>(),
        any::<bool>(),
        prop::option::of(any::<usize>()),
        any::<bool>(),
        -1_000i64..3_000,
    )
        .prop_map(|(peer, anonymous, key, wrong_key, now)| Request {
            peer,
            anonymous,
            key,
            wrong_key,
            now,
        })
}

fn request_parts(r: &Request) -> (String, Option<String>) {
    let peer = if r.anonymous {
        String::new()
    } else {
        PEERS[r.peer % PEERS.len()].to_string()
    };
    let key = r.key.map(|i| {
        if r.wrong_key {
            format!("forged-{}", TOKENS[i % TOKENS.len()])
        } else {
            TOKENS[i % TOKENS.len()].to_string()
        }
    });
    (peer, key)
}

/// The spec a gate implements, recomputed over the parsed ledger,
/// written independently of `permits`'s body so a bug in one side of
/// the predicate shows up as a divergence.
fn model_permits<'a>(
    list: &'a [Cap],
    owner: Option<&str>,
    right: &str,
    target: &str,
    peer: &str,
    key: Option<&str>,
    now: i64,
) -> Option<&'a Cap> {
    list.iter().find(|c| {
        c.right == right
            && c.target == target
            && c.state == CapState::Open
            && !caps::lapsed(c, now)
            && caps::uses_left(c).is_none_or(|u| u > 0)
            && caps::holder_satisfied(&c.holder, peer, key)
            && caps::grant_holds(c, owner)
    })
}

fn model_publish_allows(
    list: &[Cap],
    owner: Option<&str>,
    peer: &str,
    key: Option<&str>,
    now: i64,
) -> bool {
    let mut any = false;
    for c in list {
        if c.right != "publish" || c.target != "self" || !caps::grant_holds(c, owner) {
            continue;
        }
        any = true;
        if c.state == CapState::Open
            && !caps::lapsed(c, now)
            && caps::uses_left(c).is_none_or(|u| u > 0)
            && caps::holder_satisfied(&c.holder, peer, key)
        {
            return true;
        }
    }
    !any
}

/// A fixed owner key. Deterministic, no rng needed.
fn owner_signer() -> (ed25519_dalek::SigningKey, String) {
    let sk = ed25519_dalek::SigningKey::from_bytes(&[42; 32]);
    let iss = data_encoding::HEXLOWER.encode(sk.verifying_key().as_bytes());
    (sk, iss)
}

/// Stamp one record under `iss`. The owner-mint flow's tail end;
/// also the restamp after a signed-field edit.
fn stamp_one(page: &mut Page, sk: &ed25519_dalek::SigningKey, iss: &str, id: &str) {
    let payload = page.caps_sign_payload(id, iss).unwrap();
    let sig = data_encoding::BASE64.encode(&sk.sign(&payload).to_bytes());
    assert!(page.caps_stamp(id, iss, &sig).unwrap());
}

/// Stamp every unsigned record under `iss`. The owner-mint flow.
fn stamp_all(page: &mut Page, sk: &ed25519_dalek::SigningKey, iss: &str) {
    for id in page.caps_unsigned() {
        stamp_one(page, sk, iss, &id);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// Every gate answer equals the spec recomputed over the parsed
    /// ledger: `caps_permits` finds a grant iff a live, satisfied,
    /// well-standing record exists; `publish_allows` is "open unless a
    /// held publish grant exists, then it needs a satisfied one";
    /// `publish_any_open` is the relay's publish-or-write version.
    #[test]
    fn gates_match_spec(
        ops in prop::collection::vec(arb_op(), 0..24),
        reqs in prop::collection::vec(arb_request(), 1..8),
    ) {
        let mut page = Page::new().unwrap();
        apply(&mut page, &ops);
        // Signed-by-construction: unsigned records satisfy nothing, so
        // mints stamp under the owner, the ops' deny coverage comes
        // from revoked/lapsed/spent/wrong-holder records instead.
        let (sk, iss) = owner_signer();
        stamp_all(&mut page, &sk, &iss);
        let list = page.caps();
        let owner = page.caps_owner();
        for r in &reqs {
            let (peer, key) = request_parts(r);
            for (right, target) in [("write", "self"), ("publish", "self"), ("read", "self")] {
                let got = page.caps_permits(right, target, &peer, key.as_deref(), r.now);
                let want = model_permits(&list, owner.as_deref(), right, target, &peer, key.as_deref(), r.now);
                prop_assert_eq!(
                    got.as_ref().map(|c| c.id.clone()),
                    want.map(|c| c.id.clone()),
                    "permits({},{},{},{:?}) diverged from spec",
                    right,
                    target,
                    peer,
                    key
                );
            }
            prop_assert_eq!(
                page.caps_publish_allows(&peer, key.as_deref(), r.now),
                model_publish_allows(&list, owner.as_deref(), &peer, key.as_deref(), r.now),
                "publish_allows({},{:?}) diverged",
                peer,
                key
            );
            // publish_any_open == "some held publish/write self grant
            // is live" or "none exist at all".
            let held_any = list.iter().any(|c| {
                matches!(c.right.as_str(), "publish" | "write")
                    && c.target == "self"
                    && caps::grant_holds(c, owner.as_deref())
            });
            let held_live = list.iter().any(|c| {
                matches!(c.right.as_str(), "publish" | "write")
                    && c.target == "self"
                    && caps::grant_holds(c, owner.as_deref())
                    && c.state == CapState::Open
                    && !caps::lapsed(c, r.now)
                    && caps::uses_left(c).is_none_or(|u| u > 0)
            });
            prop_assert_eq!(page.caps_publish_any_open(r.now), !held_any || held_live);
        }
    }

    /// `holder_satisfied` admits only with evidence: a `key:` holder
    /// needs exactly its token (empty token never satisfies, nor does
    /// a presented token match a different `key:`), `peer:`/bare ids
    /// need that endpoint, `any`/`public` need an identified peer, and
    /// an anonymous requester can only ever satisfy a `key:` grant.
    #[test]
    fn holder_never_admits_without_evidence(
        holder in arb_holder(),
        req in arb_request(),
        other_tok in any::<usize>(),
    ) {
        let h = holder_str(&holder);
        let (peer, key) = request_parts(&req);
        let ok = caps::holder_satisfied(&h, &peer, key.as_deref());
        if ok {
            match &holder {
                Holder::Key(i) => {
                    prop_assert_eq!(key.as_deref(), Some(TOKENS[i % TOKENS.len()]));
                }
                Holder::Public | Holder::Any => prop_assert!(!peer.is_empty()),
                Holder::Peer(i) => prop_assert_eq!(peer.as_str(), PEERS[i % PEERS.len()]),
                Holder::BarePeer(i) => prop_assert_eq!(peer.as_str(), PEERS[i % PEERS.len()]),
                Holder::EmptyKey => prop_assert!(false, "key: admitted"),
                Holder::Weird => prop_assert_eq!(peer.as_str(), "bot:zaphod"),
            }
        }
        // Evidence is monotone: a request satisfied with no token is
        // still satisfied with any token, presenting more can only help.
        if caps::holder_satisfied(&h, &peer, None) {
            prop_assert!(caps::holder_satisfied(&h, &peer, Some("whatever")));
        }
        // And a wrong token can't sneak through a `key:` holder.
        let kh = format!("key:{}", TOKENS[other_tok % TOKENS.len()]);
        prop_assert!(!caps::holder_satisfied(&kh, &peer, Some("not-the-token")));
        prop_assert!(!caps::holder_satisfied(&kh, &peer, None));
    }

    /// A punch card admits exactly `uses` exercises then dies:
    /// `caps_consume` returns true until the card is spent, flips it to
    /// `consumed` at zero, and the grant stops satisfying `permits`
    /// the moment the budget is gone. `uses:0` is dead on arrival;
    /// `uses` on a non-open record can't be spent.
    #[test]
    fn punch_card_spend_exactly_uses(
        uses in 0i64..5,
        holder in arb_holder(),
        req in arb_request(),
        extra_burns in 0usize..3,
    ) {
        let mut page = Page::new().unwrap();
        let id = page.caps_add("write", "self", &holder_str(&holder)).unwrap();
        page.caps_set_uses(&id, Some(uses)).unwrap();
        let (sk, iss) = owner_signer();
        stamp_one(&mut page, &sk, &iss, &id);
        let (peer, key) = request_parts(&req);
        let can_satisfy = {
            let c = page.caps().into_iter().find(|c| c.id == id).unwrap();
            caps::holder_satisfied(&c.holder, &peer, key.as_deref())
        };
        let mut admitted = 0i64;
        for _ in 0..(uses.max(0) + extra_burns as i64 + 2) {
            let permit = page.caps_permits("write", "self", &peer, key.as_deref(), 0);
            let consumed = page.caps_consume(&id).unwrap();
            prop_assert_eq!(permit.is_some(), can_satisfy && uses - admitted > 0);
            prop_assert_eq!(consumed, uses - admitted > 0);
            if consumed {
                admitted += 1;
                // A lit/cap/2 record signs burned/state/rev, every
                // consume stales the signature, and `permits` verifies,
                // so the owner restamps before the next admit.
                stamp_one(&mut page, &sk, &iss, &id);
            }
        }
        let c = page.caps().into_iter().find(|c| c.id == id).unwrap();
        prop_assert_eq!(c.burned.unwrap_or(0), uses.max(0).min(admitted));
        if uses > 0 {
            prop_assert_eq!(c.state, CapState::Consumed);
            prop_assert!(page.caps_permits("write", "self", &peer, key.as_deref(), 0).is_none());
        } else {
            // A never-positive budget consumes nothing and admits nothing.
            prop_assert!(page.caps_permits("write", "self", &peer, key.as_deref(), 0).is_none());
        }
    }

    /// `caps_consume` only fires on open, unspent `uses` grants, on
    /// any other record (missing id, no `uses`, non-open state, or an
    /// already-empty card) it returns false and the ledger is
    /// byte-for-byte unchanged.
    #[test]
    fn consume_never_fires_twice_or_on_dead_grants(
        ops in prop::collection::vec(arb_op(), 0..16),
        which in any::<usize>(),
        state in any::<usize>(),
    ) {
        let mut page = Page::new().unwrap();
        apply(&mut page, &ops);
        let ids: Vec<String> = page.caps().into_iter().map(|c| c.id).collect();
        // A dead record: force the state, or pick an id that isn't there.
        if !ids.is_empty() {
            let id = &ids[which % ids.len()];
            page.caps_set_state(id, STATES[state % STATES.len()]).unwrap();
            let before: Vec<Cap> = page.caps();
            let alive = before
                .iter()
                .find(|c| &c.id == id)
                .map(|c| c.state == CapState::Open && caps::uses_left(c).is_some_and(|u| u > 0))
                .unwrap_or(false);
            let fired = page.caps_consume(id).unwrap();
            prop_assert_eq!(fired, alive);
            if !fired {
                prop_assert_eq!(page.caps(), before);
            }
        }
        // A missing id never fires, ledger untouched.
        let before = page.caps();
        prop_assert!(!page.caps_consume("no-such-grant").unwrap());
        prop_assert_eq!(page.caps(), before);
    }

    /// Expiry is a read-time check: a grant with `until <= now` never
    /// satisfies, no matter the holder. Extending the lease past `now`
    /// re-admits the same request, the record itself never needed a
    /// state write.
    #[test]
    fn leases_lapse_at_until(
        until in -500i64..500,
        now in -500i64..500,
        holder in arb_holder(),
        req in arb_request(),
    ) {
        let mut page = Page::new().unwrap();
        let id = page.caps_add("read", "self", &holder_str(&holder)).unwrap();
        page.caps_set_until(&id, Some(until)).unwrap();
        let (sk, iss) = owner_signer();
        stamp_one(&mut page, &sk, &iss, &id);
        let (peer, key) = request_parts(&req);
        let satisfies = caps::holder_satisfied(&holder_str(&holder), &peer, key.as_deref());
        let admitted = page.caps_permits("read", "self", &peer, key.as_deref(), now).is_some();
        prop_assert_eq!(admitted, satisfies && until > now, "lapsed lease admitted");
        // Same request at an earlier clock never loses what a later
        // clock had: liveness is monotone non-increasing in `now`.
        let earlier = page.caps_permits("read", "self", &peer, key.as_deref(), now - 1).is_some();
        prop_assert!(!admitted || earlier);
        // Push the lease out, the record re-admits (if the holder
        // fits). `until` is a signed field, so the extension restamps.
        page.caps_set_until(&id, Some(now + 60_000)).unwrap();
        stamp_one(&mut page, &sk, &iss, &id);
        prop_assert_eq!(
            page.caps_permits("read", "self", &peer, key.as_deref(), now).is_some(),
            satisfies
        );
    }

    /// On a stamped ledger the owner pin makes every unsigned or
    /// mis-signed record forged, it never satisfies any gate, no
    /// matter how generous its holder is. And editing a *signed* field
    /// (`uses`/`until`) on a stamped record forges it the same way.
    #[test]
    fn stamped_ledger_rejects_unstamped_records(
        pre in prop::collection::vec(arb_op(), 1..12),
        post in prop::collection::vec(arb_op(), 0..6),
        req in arb_request(),
        tamper in any::<bool>(),
    ) {
        let mut page = Page::new().unwrap();
        apply(&mut page, &pre);
        // Stamping needs at least one record, an empty ledger never
        // pins an owner and stays unsigned-by-construction.
        prop_assume!(!page.caps().is_empty());
        let (sk, iss) = owner_signer();
        stamp_all(&mut page, &sk, &iss);
        prop_assert_eq!(page.caps_owner(), Some(iss.clone()));
        prop_assert!(page.caps_forged().is_empty());
        prop_assert!(page.caps_unsigned().is_empty());

        // Records minted after stamping stay unsigned → `grant_holds`
        // fails them under the pinned owner → they answer nothing,
        // whichever fields say. (`caps_forged` may also hold stamped
        // records whose signed fields the ops above tampered with.)
        apply(&mut page, &post);
        let unsigned = page.caps_unsigned();
        let (peer, key) = request_parts(&req);
        for id in &unsigned {
            let c = page.caps().into_iter().find(|c| &c.id == id).unwrap();
            prop_assert!(
                !caps::grant_holds(&c, Some(&iss)),
                "unsigned record {id} holds on a stamped ledger"
            );
            // The gate must ignore it entirely: permits can't return it.
            let got = page.caps_permits(&c.right, &c.target, &peer, key.as_deref(), req.now);
            prop_assert!(got.as_ref().map(|g| g.id.as_str()) != Some(id.as_str()), "unheld record satisfied a gate");
        }

        // Tamper with a signed field on a minted record, the stale
        // signature turns it forged; it stops satisfying until restamped.
        if tamper {
            if let Some(id) = page.caps().iter().find(|c| c.sig.is_some()).map(|c| c.id.clone()) {
                let was = page.caps_permits("read", "self", &peer, key.as_deref(), req.now);
                let _ = was;
                page.caps_set_uses(&id, Some(99)).unwrap();
                let c = page.caps().into_iter().find(|c| c.id == id).unwrap();
                prop_assert_eq!(caps::sig_state(&c, Some(&iss)), caps::SigState::Forged);
                let got = page.caps_permits(&c.right, &c.target, &peer, key.as_deref(), req.now);
                prop_assert!(got.as_ref().map(|g| g.id.as_str()) != Some(id.as_str()));
            }
        }
    }

    /// Replicas agree on every gate answer: ops applied on one page,
    /// shipped by full export, imported into a fresh page, the
    /// imported ledger answers `permits`/`publish_allows` identically
    /// for the same request. This is the property the room's delegated
    /// re-check relies on.
    #[test]
    fn replicas_answer_identically(
        ops in prop::collection::vec(arb_op(), 1..20),
        reqs in prop::collection::vec(arb_request(), 1..6),
    ) {
        let mut a = Page::new().unwrap();
        apply(&mut a, &ops);
        let (sk, iss) = owner_signer();
        stamp_all(&mut a, &sk, &iss);
        let bytes = a.export_since(None).unwrap();
        let mut b = Page::new().unwrap();
        b.import_update(&bytes).unwrap();
        prop_assert_eq!(a.caps(), b.caps(), "replicated ledger diverged");
        for r in &reqs {
            let (peer, key) = request_parts(r);
            for right in ["publish", "write", "read"] {
                prop_assert_eq!(
                    a.caps_permits(right, "self", &peer, key.as_deref(), r.now)
                        .map(|c| c.id),
                    b.caps_permits(right, "self", &peer, key.as_deref(), r.now)
                        .map(|c| c.id),
                );
            }
            prop_assert_eq!(
                a.caps_publish_allows(&peer, key.as_deref(), r.now),
                b.caps_publish_allows(&peer, key.as_deref(), r.now)
            );
        }
    }

    /// A one-shot `uses:1` write grant admits exactly once even when
    /// the consume rides in from two racing replicas, the merged
    /// ledger is spent from every side (the room's replica-side burn +
    /// owner-side consume collapse into the same closed grant).
    #[test]
    fn one_shot_never_admits_twice_across_replicas(
        holder in arb_holder(),
        burn_a in any::<bool>(),
        burn_b in any::<bool>(),
    ) {
        let mut a = Page::new().unwrap();
        a.set_peer_id(1).unwrap();
        let id = a.caps_add("write", "self", &holder_str(&holder)).unwrap();
        a.caps_set_uses(&id, Some(1)).unwrap();
        let (sk, iss) = owner_signer();
        stamp_one(&mut a, &sk, &iss, &id);
        let snap = a.save();
        let mut b = Page::load(&snap).unwrap();
        b.set_peer_id(2).unwrap();

        // Each replica consumes independently (a partitioned double
        // spend, merges must still leave the card spent).
        if burn_a {
            assert!(a.caps_consume(&id).unwrap());
        }
        if burn_b {
            assert!(b.caps_consume(&id).unwrap());
        }
        a.merge(&mut b).unwrap();
        b.merge(&mut a).unwrap();

        for (peer, key) in [("alice", None), ("mallory", Some("tok0")), ("alice", Some("x"))] {
            prop_assert!(
                a.caps_permits("write", "self", peer, key, 0).is_none()
                    || !(burn_a || burn_b) && caps::holder_satisfied(&holder_str(&holder), peer, key),
                "uses:1 satisfied after a consume raced in"
            );
        }
        if burn_a || burn_b {
            let ca = a.caps().into_iter().find(|c| c.id == id).unwrap();
            prop_assert!(caps::spent(&ca) || ca.state == CapState::Consumed);
            prop_assert_eq!(a.caps(), b.caps());
        }
    }
}
