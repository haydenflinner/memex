//! Persistent circuits. A tick is one consolidated signed batch. Inputs
//! to bag operators must describe nonnegative bags after each tick.
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Included, Unbounded};

pub type ZSet<T> = BTreeMap<T, i64>;

pub fn add<T: Ord>(z: &mut ZSet<T>, row: T, weight: i64) {
    let n = z.get(&row).copied().unwrap_or(0) + weight;
    if n == 0 {
        z.remove(&row);
    } else {
        z.insert(row, n);
    }
}

pub fn integrate<T: Ord + Clone>(z: &mut ZSet<T>, delta: &ZSet<T>) {
    for (row, w) in delta {
        add(z, row.clone(), *w);
    }
}

fn difference<T: Ord + Clone>(new: &ZSet<T>, old: &ZSet<T>) -> ZSet<T> {
    let mut d = new.clone();
    for (r, w) in old {
        add(&mut d, r.clone(), -w);
    }
    d
}

// r[impl data.stream.recursive]
/// One integral for each inner clock tick, including the first stable
/// tick. The operator may itself enclose scopes. Its derivative must
/// compute F(new input,new feedback) - F(old input,old feedback).
/// F(empty,empty) must be empty (supply constants as input deltas).
/// As with WITH RECURSIVE, the caller must supply a converging body.
#[derive(Clone)]
pub struct Recursive<I, T, S = ()> {
    input: ZSet<I>,
    trace: Vec<ZSet<T>>,
    scopes: Vec<S>,
}

impl<I: Ord + Clone, T: Ord + Clone> Recursive<I, T> {
    pub fn empty() -> Self {
        Self::nested(())
    }
    pub fn tick(
        &mut self,
        delta: &ZSet<I>,
        mut derivative: impl FnMut(&ZSet<I>, &ZSet<I>, &ZSet<T>, &ZSet<T>) -> ZSet<T>,
    ) -> ZSet<T> {
        self.tick_scoped(delta, |_, i, d, y, dy| derivative(i, d, y, dy))
    }
}

impl<I: Ord + Clone, T: Ord + Clone, S: Clone> Recursive<I, T, S> {
    /// Each depth owns its own copy of the child circuit. At depths
    /// beyond the old fixed point, inherit its stable child state.
    pub fn nested(child: S) -> Self {
        Self {
            input: ZSet::new(),
            trace: vec![ZSet::new()],
            scopes: vec![child],
        }
    }
    pub fn output(&self) -> &ZSet<T> {
        self.trace.last().unwrap()
    }
    pub fn tick_scoped(
        &mut self,
        delta: &ZSet<I>,
        mut derivative: impl FnMut(&mut S, &ZSet<I>, &ZSet<I>, &ZSet<T>, &ZSet<T>) -> ZSet<T>,
    ) -> ZSet<T> {
        let stable_scope = self.scopes.last().unwrap().clone();
        let mut scopes = std::mem::take(&mut self.scopes).into_iter();
        let mut children = Vec::new();
        let mut next = vec![ZSet::new()];
        let mut feedback = ZSet::new();
        loop {
            let i = next.len() - 1;
            // Extend a shorter old trace with its fixed point. Never
            // seed the new iteration with an old self-supporting cycle.
            let old = |j: usize| self.trace.get(j).unwrap_or_else(|| self.output());
            let mut child = scopes.next().unwrap_or_else(|| stable_scope.clone());
            feedback = derivative(&mut child, &self.input, delta, old(i), &feedback);
            children.push(child);
            let mut layer = old(i + 1).clone();
            integrate(&mut layer, &feedback);
            let stable = layer == next[i];
            next.push(layer);
            if stable {
                break;
            }
        }
        let out = difference(next.last().unwrap(), self.output());
        self.trace = next;
        self.scopes = children;
        integrate(&mut self.input, delta);
        out
    }
}

/// Positive-length reachability from one source. Feedback stores
/// incoming support counts. Only zero crossings extend a path.
#[derive(Clone)]
pub struct Reach<N> {
    root: N,
    scope: Recursive<(N, N), N>,
}

impl<N: Ord + Clone> Reach<N> {
    pub fn new(root: N) -> Self {
        Self {
            root,
            scope: Recursive::empty(),
        }
    }
    pub fn nodes(&self) -> impl Iterator<Item = &N> {
        self.scope.output().keys()
    }
    pub fn tick(&mut self, edges: &ZSet<(N, N)>) -> ZSet<N> {
        let root = &self.root;
        let changes = self.scope.tick(edges, |old, d, prev, dp| {
            let mut out = ZSet::new();
            // (A+dA)(B+dB)-AB = A dB + dA B + dA dB
            for ((a, b), w) in d {
                if a == root || prev.contains_key(a) {
                    add(&mut out, b.clone(), *w);
                }
            }
            for (node, w) in dp {
                if node == root {
                    continue;
                }
                let before = prev.get(node).copied().unwrap_or(0);
                let sign = i64::from(before + w > 0) - i64::from(before > 0);
                if sign != 0 {
                    for ((a, b), n) in old.iter().chain(d) {
                        if a == node {
                            add(&mut out, b.clone(), sign * n);
                        }
                    }
                }
            }
            out
        });
        changes
            .into_iter()
            .filter_map(|(n, d)| {
                let now = self.scope.output().get(&n).copied().unwrap_or(0);
                let change = i64::from(now > 0) - i64::from(now - d > 0);
                (change != 0).then_some((n, change))
            })
            .collect()
    }
}

// r[impl data.stream.topk]
/// Least ordered rows win. Use (Reverse(score),id) for descending
/// scores and ascending IDs, and () as the global group.
pub struct TopK<G, T> {
    k: i64,
    groups: BTreeMap<G, Partition<T>>,
}
struct Partition<T> {
    winners: ZSet<T>,
    rest: ZSet<T>,
    size: i64,
}
impl<G: Ord + Clone, T: Ord + Clone> TopK<G, T> {
    pub fn new(k: u32) -> Self {
        Self {
            k: k.into(),
            groups: BTreeMap::new(),
        }
    }
    pub fn tick(&mut self, delta: &ZSet<(G, T)>) -> ZSet<(G, T)> {
        let mut out = ZSet::new();
        for ((g, r), w) in delta {
            let p = self.groups.entry(g.clone()).or_insert_with(|| Partition {
                winners: ZSet::new(),
                rest: ZSet::new(),
                size: 0,
            });
            let mut select = |p: &mut Partition<T>, row: T, n: i64| {
                add(&mut p.winners, row.clone(), n);
                p.size += n;
                add(&mut out, (g.clone(), row), n);
            };
            if *w < 0 {
                let removed = (-w).min(p.winners.get(r).copied().unwrap_or(0));
                select(p, r.clone(), -removed);
                add(&mut p.rest, r.clone(), w + removed);
                assert!(p.rest.get(r).is_none_or(|n| *n > 0), "negative bag weight");
            } else {
                select(p, r.clone(), *w);
            }
            while p.size > self.k {
                let (row, n) = p.winners.last_key_value().unwrap();
                let count = (*n).min(p.size - self.k);
                let row = row.clone();
                add(&mut p.rest, row.clone(), count);
                select(p, row, -count);
            }
            while p.size < self.k {
                let Some((row, n)) = p.rest.first_key_value() else {
                    break;
                };
                let count = (*n).min(self.k - p.size);
                let row = row.clone();
                add(&mut p.rest, row.clone(), -count);
                select(p, row, count);
            }
            if p.size == 0 && p.rest.is_empty() {
                self.groups.remove(g);
            }
        }
        out
    }
}

// r[impl data.stream.retention]
#[derive(Clone, Copy)]
pub struct Bounds {
    pub lateness: u64,
    pub retention: u64,
}
pub type Event<K, V> = (K, u64, V);
type Index<K, V> = BTreeMap<K, BTreeMap<u64, ZSet<V>>>;

/// Event-time window integral. An explicit, monotone high-water mark
/// applies to the entire tick, independent of arrival order.
pub struct Window<K, V> {
    bounds: Bounds,
    watermark: u64,
    rows: Index<K, V>,
    expiry: BTreeSet<(u64, K, V)>,
}

impl<K: Ord + Clone, V: Ord + Clone> Window<K, V> {
    pub fn new(bounds: Bounds) -> Self {
        Self {
            bounds,
            watermark: 0,
            rows: BTreeMap::new(),
            expiry: BTreeSet::new(),
        }
    }
    pub fn retained(&self) -> usize {
        self.expiry.len()
    }
    pub fn rows(&self) -> &Index<K, V> {
        &self.rows
    }
    fn changes(&self, mark: u64, delta: &ZSet<Event<K, V>>) -> ZSet<Event<K, V>> {
        assert!(mark >= self.watermark);
        let floor = mark.saturating_sub(self.bounds.retention);
        let accept = floor.max(mark.saturating_sub(self.bounds.lateness));
        let mut d: ZSet<_> = delta
            .iter()
            .filter(|((_, t, _), _)| *t >= accept)
            .map(|(r, w)| (r.clone(), *w))
            .collect();
        for (t, k, v) in self.expiry.iter().take_while(|(t, _, _)| *t < floor) {
            d.insert((k.clone(), *t, v.clone()), -self.rows[k][t][v]);
        }
        d
    }
    fn apply(&mut self, mark: u64, d: &ZSet<Event<K, V>>) {
        self.watermark = mark;
        for ((k, t, v), w) in d {
            let times = self.rows.entry(k.clone()).or_default();
            let bag = times.entry(*t).or_default();
            add(bag, v.clone(), *w);
            let key = (*t, k.clone(), v.clone());
            if bag.contains_key(v) {
                self.expiry.insert(key);
            } else {
                self.expiry.remove(&key);
            }
            if bag.is_empty() {
                times.remove(t);
            }
            if times.is_empty() {
                self.rows.remove(k);
            }
        }
    }
    pub fn tick(&mut self, mark: u64, delta: &ZSet<Event<K, V>>) -> ZSet<Event<K, V>> {
        let d = self.changes(mark, delta);
        self.apply(mark, &d);
        d
    }
}

// r[impl data.stream.asof]
pub type Pair<K, L, R> = (Event<K, L>, u64, R);
/// Inner ASOF. Pick one right row (greatest payload at the latest
/// eligible time). Duplicate right copies keep that match alive.
pub struct AsOf<K, L, R> {
    left: Window<K, L>,
    right: Window<K, R>,
    tolerance: Option<u64>,
}
impl<K: Ord + Clone, L: Ord + Clone, R: Ord + Clone> AsOf<K, L, R> {
    pub fn new(bounds: Bounds, tolerance: Option<u64>) -> Self {
        Self {
            left: Window::new(bounds),
            right: Window::new(bounds),
            tolerance,
        }
    }
    pub fn retained(&self) -> usize {
        self.left.retained() + self.right.retained()
    }
    fn emit(&self, k: &K, t: u64, sign: i64, out: &mut ZSet<Pair<K, L, R>>) {
        let Some(left) = self.left.rows.get(k).and_then(|m| m.get(&t)) else {
            return;
        };
        let Some((time, bag)) = self
            .right
            .rows
            .get(k)
            .and_then(|m| m.range(..=t).next_back())
        else {
            return;
        };
        if self.tolerance.is_some_and(|limit| t - time > limit) {
            return;
        }
        let r = bag.last_key_value().unwrap().0;
        for (v, n) in left {
            add(out, ((k.clone(), t, v.clone()), *time, r.clone()), sign * n);
        }
    }
    pub fn tick(
        &mut self,
        mark: u64,
        left: &ZSet<Event<K, L>>,
        right: &ZSet<Event<K, R>>,
    ) -> ZSet<Pair<K, L, R>> {
        let dl = self.left.changes(mark, left);
        let dr = self.right.changes(mark, right);
        let mut dirty: BTreeSet<_> = dl.keys().map(|(k, t, _)| (k.clone(), *t)).collect();
        // Each changed reference owns [time,next old reference).
        // A removed successor contributes its own interval in this tick.
        for (k, t, _) in dr.keys() {
            let Some(times) = self.left.rows.get(k) else {
                continue;
            };
            let end = self
                .right
                .rows
                .get(k)
                .and_then(|m| m.range((Excluded(t), Unbounded)).next())
                .map_or(Unbounded, |(u, _)| Excluded(*u));
            for (u, _) in times.range((Included(*t), end)) {
                if self.tolerance.is_some_and(|limit| u - t > limit) {
                    break;
                }
                dirty.insert((k.clone(), *u));
            }
        }
        let mut out = ZSet::new();
        for (k, t) in &dirty {
            self.emit(k, *t, -1, &mut out);
        }
        self.left.apply(mark, &dl);
        self.right.apply(mark, &dr);
        for (k, t) in dirty {
            self.emit(&k, t, 1, &mut out);
        }
        out
    }
}
