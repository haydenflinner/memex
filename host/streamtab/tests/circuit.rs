use literate_streamtab::circuit::*;
use std::cmp::Reverse;

struct Random(u64);
impl Random {
    fn pick(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 32) % n
    }
    fn edit<T: Ord + Clone>(&mut self, z: &mut ZSet<T>, row: T) -> ZSet<T> {
        let (row, w) = if !z.is_empty() && self.pick(2) == 0 {
            (
                z.keys()
                    .nth(self.pick(z.len() as u64) as usize)
                    .unwrap()
                    .clone(),
                -1,
            )
        } else {
            (row, 1)
        };
        add(z, row.clone(), w);
        ZSet::from([(row, w)])
    }
}

// r[verify data.stream.recursive]
#[test]
fn cycles_and_duplicate_paths() {
    let mut rng = Random(29);
    let mut edges = ZSet::new();
    let mut reach = Reach::new(0);
    let mut actual = ZSet::new();
    for i in 0..3000 {
        let mut d = ZSet::new();
        if i == 0 {
            d = ZSet::from([((0, 1), 2), ((1, 2), 1), ((2, 1), 1), ((0, 2), 1)]);
            integrate(&mut edges, &d);
        } else if i <= 3 {
            d.insert((0, if i == 3 { 2 } else { 1 }), -1);
            integrate(&mut edges, &d);
        } else {
            for _ in 0..=rng.pick(3) {
                let e = (rng.pick(12), rng.pick(12));
                integrate(&mut d, &rng.edit(&mut edges, e));
            }
        }
        integrate(&mut actual, &reach.tick(&d));
        let mut expected = ZSet::new();
        let mut stack = vec![0];
        while let Some(n) = stack.pop() {
            for &(a, b) in edges.keys() {
                if n == a && expected.insert(b, 1).is_none() {
                    stack.push(b);
                }
            }
        }
        assert_eq!(actual, expected, "tick {i}");
    }
}

// r[verify data.stream.asof]
#[test]
fn scrambled_asof() {
    for tol in [None, Some(0), Some(3)] {
        let mut rng = Random(68);
        let mut join = AsOf::new(
            Bounds {
                lateness: u64::MAX,
                retention: u64::MAX,
            },
            tol,
        );
        let (mut left, mut right, mut actual) = (ZSet::new(), ZSet::new(), ZSet::new());
        for i in 0..1500 {
            let mut dl = ZSet::new();
            let mut dr = ZSet::new();
            for _ in 0..=rng.pick(4) {
                let row = (rng.pick(3), rng.pick(9), rng.pick(5));
                if rng.pick(2) == 0 {
                    integrate(&mut dl, &rng.edit(&mut left, row));
                } else {
                    integrate(&mut dr, &rng.edit(&mut right, row));
                }
            }
            integrate(&mut actual, &join.tick(0, &dl, &dr));
            let expected: ZSet<_> = left
                .iter()
                .filter_map(|(&(k, t, l), &w)| {
                    let &(_, u, r) = right
                        .keys()
                        .filter(|&&(j, u, _)| j == k && u <= t && tol.is_none_or(|d| t - u <= d))
                        .max()?;
                    Some((((k, t, l), u, r), w))
                })
                .collect();
            assert_eq!(actual, expected, "tick {i}");
        }
    }
}

// r[verify data.stream.retention]
#[test]
fn advancing_clock() {
    let bounds = Bounds {
        lateness: 3,
        retention: 16,
    };
    let mut window = Window::new(bounds);
    let mut join = AsOf::new(bounds, None);
    let mut matches = ZSet::new();
    let mut integral = ZSet::new();
    for t in 4..100_104 {
        let left = ZSet::from([((t, t, 0), 1), ((t, t - 4, 1), 1)]);
        let right = ZSet::from([((t, t - 3, 0), 1), ((t, t - 4, 1), 1)]);
        integrate(&mut integral, &window.tick(t, &left));
        integrate(&mut matches, &join.tick(t, &left, &right));
        assert_eq!(integral.len(), (t - 3).min(17) as usize);
        assert_eq!(window.rows().len(), integral.len());
        assert_eq!(window.retained(), integral.len());
        assert_eq!(matches.len(), (t - 3).min(14) as usize);
        assert_eq!(join.retained(), integral.len() + matches.len());
        assert!(matches.contains_key(&((t, t, 0), t - 3, 0)));
    }
    integrate(
        &mut matches,
        &join.tick(u64::MAX, &ZSet::new(), &ZSet::new()),
    );
    assert!(matches.is_empty());
    assert_eq!(join.retained(), 0);
}

// r[verify data.stream.topk]
#[test]
fn weighted_ranking() {
    let mut rng = Random(75);
    for groups in [1, 4] {
        for k in [0, 1, 5, 19] {
            let mut rank = TopK::new(k);
            let mut rows = ZSet::new();
            let mut actual = ZSet::new();
            for _ in 0..1000 {
                let id = rng.pick(30);
                let score = Reverse(rng.pick(5));
                let mut d = ZSet::new();
                if let Some((&row, &n)) = rows.iter().find(|((_, (_, j)), _)| *j == id) {
                    let remove = if rng.pick(2) == 0 { 1 } else { n };
                    add(&mut d, row, -remove);
                    if remove == n && rng.pick(2) == 1 {
                        add(&mut d, (id % groups, (score, id)), n);
                    }
                } else {
                    add(&mut d, (id % groups, (score, id)), 1 + rng.pick(4) as i64);
                }
                integrate(&mut rows, &d);
                let changes = rank.tick(&d);
                assert!(changes.values().all(|w| *w != 0));
                integrate(&mut actual, &changes);
                let mut expected = ZSet::new();
                for g in 0..groups {
                    let mut bag = vec![];
                    for (&row, &n) in &rows {
                        if row.0 == g {
                            bag.extend(std::iter::repeat_n(row, n as usize));
                        }
                    }
                    bag.sort();
                    for row in bag.into_iter().take(k as usize) {
                        add(&mut expected, row, 1);
                    }
                }
                assert_eq!(actual, expected);
            }
        }
    }
}

// r[verify data.stream.recursive]
#[test]
fn nested_scope_extends_and_shrinks() {
    // Feed each new depth's successor edges into its own recursive
    // reachability circuit. A shorter old trace needs the old child's
    // state, even when only the final successor changed.
    let mut outer = Recursive::<(u8, u8), u8, _>::nested(Reach::new(0));
    let mut result = ZSet::new();
    for (edge, weight, end) in [
        ((0, 1), 1, 4),
        ((4, 5), 1, 6),
        ((0, 1), -1, 0),
        ((0, 1), 1, 6),
        ((4, 5), -1, 4),
    ] {
        let mut d = ZSet::from([(edge, weight)]);
        if result.is_empty() && end == 4 {
            d.insert((1, 2), 1);
        }
        let changes = outer.tick_scoped(&d, |child, _, edits, _, feedback| {
            let mut input = edits.clone();
            for (&n, &w) in feedback {
                if n < 4 || n == 5 {
                    add(&mut input, (n, n + 1), w);
                }
            }
            child.tick(&input)
        });
        integrate(&mut result, &changes);
        assert_eq!(result, (1..=end).map(|n| (n, 1)).collect());
    }
}

// r[verify data.stream.asof]
// r[verify data.stream.retention]
#[test]
fn reference_moves_between_keys_at_lateness_boundary() {
    let mut join = AsOf::new(
        Bounds {
            lateness: 4,
            retention: 9,
        },
        Some(3),
    );
    let a = ("A", 10, 1);
    let b = ("B", 10, 2);
    let left = ZSet::from([(a, 2), (b, 1)]);
    let prices = ZSet::from([(("A", 7, 4), 1), (("A", 7, 6), 1), (("B", 6, 9), 1)]);
    assert_eq!(join.tick(10, &left, &prices), ZSet::from([((a, 7, 6), 2)]));
    let moved = ZSet::from([(("A", 7, 6), -1), (("B", 7, 6), 1)]);
    assert_eq!(
        join.tick(11, &ZSet::new(), &moved),
        ZSet::from([((a, 7, 6), -2), ((a, 7, 4), 2), ((b, 7, 6), 1)])
    );
    // Both sides of the old correction now fall outside LATENESS.
    let old = ZSet::from([(("B", 7, 6), -1), (("A", 7, 6), 1)]);
    assert!(join.tick(12, &ZSet::new(), &old).is_empty());
    assert_eq!(
        join.tick(17, &ZSet::new(), &ZSet::new()),
        ZSet::from([((a, 7, 4), -2), ((b, 7, 6), -1)])
    );
    assert_eq!(join.retained(), 2);
}
