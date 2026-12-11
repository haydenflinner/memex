//! CRDT convergence fuzzing: two replicas of one page diverge under
//! random edits, then merge in both directions. The replicas must end
//! byte-for-byte equivalent in every user-visible projection (cards,
//! source, name, strokes) and the merge must be idempotent (merging
//! again changes nothing) and order-independent.

use literate_page::Page;
use proptest::prelude::*;

/// One edit a replica can make. Card ids are picked from the replica's
/// *base* cards (shared) plus cards the replica itself created. Ops on
/// unseen ids can't be expressed, which is the honest constraint of a
/// disconnected replica.
#[derive(Debug, Clone)]
enum Op {
    AddCard {
        kind: u8,
        text: String,
        x: f64,
        y: f64,
    },
    DelCard {
        which: usize,
    },
    Rekind {
        which: usize,
        kind: u8,
    },
    Rename(String),
    Retext {
        which: usize,
        text: String,
    },
}

const KINDS: [&str; 5] = ["code", "prose", "data", "markdown", "chart"];

fn arb_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (
            prop::sample::select(&KINDS[..]),
            ".{0,80}",
            0f64..2000.0,
            0f64..3000.0
        )
            .prop_map(|(kind, text, x, y)| Op::AddCard {
                kind: KINDS.iter().position(|&k| k == kind).unwrap() as u8,
                text,
                x,
                y
            }),
        any::<usize>().prop_map(|which| Op::DelCard { which }),
        (any::<usize>(), prop::sample::select(&KINDS[..])).prop_map(|(which, kind)| Op::Rekind {
            which,
            kind: KINDS.iter().position(|&k| k == kind).unwrap() as u8
        }),
        "[a-z -]{0,20}".prop_map(Op::Rename),
        (any::<usize>(), ".{0,60}").prop_map(|(which, text)| Op::Retext { which, text }),
    ]
}

fn apply(page: &mut Page, ops: &[Op]) {
    for op in ops {
        // Snapshot the card ids each step, a DelCard earlier in the
        // sequence may have removed what a later op targets.
        let ids: Vec<String> = page.cards().into_iter().map(|c| c.id).collect();
        match op {
            Op::AddCard { kind, text, x, y } => {
                let _ = page.add_card(*x, *y, 320.0, KINDS[(*kind as usize) % KINDS.len()], text);
            }
            Op::DelCard { which } if !ids.is_empty() => {
                let _ = page.delete_card(&ids[which % ids.len()]);
            }
            Op::Rekind { which, kind } if !ids.is_empty() => {
                let _ = page.set_card_kind(
                    &ids[which % ids.len()],
                    KINDS[(*kind as usize) % KINDS.len()],
                );
            }
            Op::Rename(name) => {
                let _ = page.set_name(name);
            }
            Op::Retext { which, text } if !ids.is_empty() => {
                let id = &ids[which % ids.len()];
                let len = page
                    .cards()
                    .into_iter()
                    .find(|c| &c.id == id)
                    .map(|c| c.text.chars().count())
                    .unwrap_or(0);
                let _ = page.splice_card(id, 0, len, text);
            }
            _ => {}
        }
    }
}

/// Everything a user can see, reduced to one comparable value. Card ids
/// are out, `add_card` mints fresh uuids, so two *independent* runs of
/// the same op sequence can never agree on them (convergence within a
/// run shares them through the merge; order comparisons can't).
fn fingerprint(page: &mut Page) -> (String, String, Vec<(String, f64, f64, f64, String)>, usize) {
    let mut cards: Vec<(String, f64, f64, f64, String)> = page
        .cards()
        .into_iter()
        .map(|c| (c.kind, c.x, c.y, c.w, c.text))
        .collect();
    cards.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (
        page.name().unwrap_or_default(),
        page.source().unwrap_or_default(),
        cards,
        page.stroke_count(),
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Two replicas diverge from a shared base, then merge both ways.
    /// Convergence: same name, source, cards, stroke count, heads.
    #[test]
    fn two_replicas_converge(
        base_ops in prop::collection::vec(arb_op(), 0..6),
        ops_a in prop::collection::vec(arb_op(), 0..24),
        ops_b in prop::collection::vec(arb_op(), 0..24),
    ) {
        let mut base = Page::with_name("fuzz").expect("base page");
        apply(&mut base, &base_ops);
        let bytes = base.save();

        let mut a = Page::load(&bytes).expect("replica a");
        let mut b = Page::load(&bytes).expect("replica b");
        apply(&mut a, &ops_a);
        apply(&mut b, &ops_b);

        a.merge(&mut b).expect("a ← b");
        b.merge(&mut a).expect("b ← a");

        prop_assert_eq!(fingerprint(&mut a), fingerprint(&mut b), "replicas diverged");
        prop_assert_eq!(a.heads_key(), b.heads_key(), "frontiers differ");

        // Idempotent: a second merge cycle must not move state.
        let fp = fingerprint(&mut a);
        a.merge(&mut b).unwrap();
        b.merge(&mut a).unwrap();
        prop_assert_eq!(fp, fingerprint(&mut a), "merge not idempotent");
    }

    /// Merge order doesn't matter: three replicas pairwise-merged in
    /// any order land on the same state.
    #[test]
    fn merge_order_irrelevant(
        ops_a in prop::collection::vec(arb_op(), 0..16),
        ops_b in prop::collection::vec(arb_op(), 0..16),
    ) {
        let mut base = Page::with_name("fuzz3").expect("base page");
        let bytes = base.save();
        // Pinned peers: concurrent inserts order by peer id, so two
        // runs only compare when both use the same id assignment.
        let mut a = Page::load(&bytes).unwrap();
        a.set_peer_id(1).unwrap();
        let mut b = Page::load(&bytes).unwrap();
        b.set_peer_id(2).unwrap();
        let mut c = Page::load(&bytes).unwrap();
        c.set_peer_id(3).unwrap();
        apply(&mut a, &ops_a);
        apply(&mut b, &ops_b);

        // Order 1: a←b←c, then c←(b after merge).
        a.merge(&mut b).unwrap();
        b.merge(&mut c).unwrap();
        c.merge(&mut b).unwrap();
        c.merge(&mut a).unwrap();
        a.merge(&mut c).unwrap();
        let fp1 = fingerprint(&mut a);

        // Order 2 (fresh replicas, same pinned peers, reversed): c←b←a then a←c.
        let mut a2 = Page::load(&bytes).unwrap();
        a2.set_peer_id(1).unwrap();
        let mut b2 = Page::load(&bytes).unwrap();
        b2.set_peer_id(2).unwrap();
        let mut c2 = Page::load(&bytes).unwrap();
        c2.set_peer_id(3).unwrap();
        apply(&mut a2, &ops_a);
        apply(&mut b2, &ops_b);
        c2.merge(&mut b2).unwrap();
        b2.merge(&mut a2).unwrap();
        a2.merge(&mut b2).unwrap();
        a2.merge(&mut c2).unwrap();
        c2.merge(&mut a2).unwrap();
        prop_assert_eq!(fp1, fingerprint(&mut a2), "merge order changed the result");
    }
}
