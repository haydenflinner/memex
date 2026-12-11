//! Searches over input tapes. `bfs` and `astar` are exact, when they
//! answer `optimal: true` no shorter lap exists under the physics.
//! `beam` is the escape hatch: bounded memory, no proof. The exact
//! searches are the `pathfinding` crate's; beam has no off-the-shelf
//! equivalent with a per-layer cut, so it stays here. `hybrid` is
//! Hybrid A* (Dolgov et al. 2008) for continuous rungs: A* over the
//! physics' quantized [`Physics::Key`] cells, each cell keeping the real
//! state of the first path to reach it, so every tape it returns is
//! drivable but "optimal" is only up to the quantization.

use crate::sim::{Physics, Step};
use crate::track::Track;
use rustc_hash::FxHashMap as FxMap;
use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::hash::{Hash, Hasher};
use std::time::Instant;

#[derive(Clone, Copy, Debug)]
pub struct Budget {
    /// Expansions (beam: remembered states) before giving up.
    pub max_states: usize,
    pub max_ms: u128,
}

impl Default for Budget {
    fn default() -> Self {
        Budget {
            max_states: 20_000_000,
            max_ms: 20_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Solved { tape: Vec<usize>, optimal: bool },
    NoPath,
    OutOfBudget,
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub expanded: u64,
    pub states: usize,
    pub ms: f64,
}

#[derive(Clone, Debug)]
pub struct Run {
    pub outcome: Outcome,
    pub stats: Stats,
}

impl Run {
    pub fn ticks(&self) -> Option<usize> {
        match &self.outcome {
            Outcome::Solved { tape, .. } => Some(tape.len()),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Solver {
    /// Breadth-first over exact states, every edge costs one tick.
    Bfs,
    /// A* with the physics' admissible lower bound over the track's
    /// distance field.
    AStar,
    /// Keep the `width` states with the best lower bound each tick.
    Beam(usize),
    /// Hybrid A* over quantized keys; exact rungs get plain A*
    /// answers, flagged unproven.
    Hybrid,
    /// Beam over (input, hold-ticks) options.
    DurBeam(usize),
}

impl Solver {
    pub fn label(&self) -> String {
        match self {
            Solver::Bfs => "bfs".into(),
            Solver::AStar => "astar".into(),
            Solver::Beam(w) => format!("beam{w}"),
            Solver::Hybrid => "hybrid".into(),
            Solver::DurBeam(w) => format!("dur{w}"),
        }
    }

    /// `bfs`/`astar` need an exact key; on a continuous rung they fall
    /// back to `hybrid` (same frontier order, no proof).
    pub fn run<P: Physics>(&self, p: &P, t: &Track, b: Budget) -> Run {
        match *self {
            Solver::Bfs if p.exact() => bfs(p, t, b),
            Solver::AStar if p.exact() => astar(p, t, b),
            Solver::Bfs | Solver::AStar | Solver::Hybrid => hybrid(p, t, b),
            Solver::Beam(w) => beam(p, t, w, b),
            Solver::DurBeam(w) => durbeam(p, t, w, b),
        }
    }
}

struct Node<S> {
    /// Dropped once expanded, only the frontier needs live states.
    s: Option<S>,
    parent: u32,
    input: u8,
    /// Ticks from the root (durbeam steps count several).
    depth: u32,
    /// How many ticks `input` repeats (durbeam; 1 elsewhere).
    dur: u8,
}

const ROOT: u32 = u32::MAX;

fn tape_of<S>(nodes: &[Node<S>], mut i: u32, last: usize) -> Vec<usize> {
    let mut tape = vec![last];
    while nodes[i as usize].parent != ROOT {
        for _ in 0..nodes[i as usize].dur.max(1) {
            tape.push(nodes[i as usize].input as usize);
        }
        i = nodes[i as usize].parent;
    }
    tape.reverse();
    tape
}

type Cand<S> = (u32, u32, u8, u8, S);

/// Beam with a learned heuristic `h(state)` on the score:
/// `depth + lb − wv·h`. With h = the PPO critic's expected remaining
/// return this is AlphaZero-lite. The learned value steers the
/// frontier instead of the geometric bound alone.
pub fn beam_h<P: Physics>(
    p: &P,
    t: &Track,
    width: usize,
    wv: f32,
    b: Budget,
    // batched: all surviving children of the layer at once
    h: &mut dyn FnMut(&[P::State]) -> Vec<f32>,
) -> Run {
    let t0 = Instant::now();
    let dist = t.dist_to_finish();
    let mut nodes = vec![Node {
        s: Some(p.start(t)),
        parent: ROOT,
        input: 0,
        depth: 0,
        dur: 1,
    }];
    let mut layer: Vec<u32> = vec![0];
    let mut expanded = 0u64;
    while !layer.is_empty() {
        // gather surviving children first so h evaluates in one batch
        let mut kids: Vec<(u32, u8, P::State)> = vec![];
        for &idx in &layer {
            expanded += 1;
            let s = nodes[idx as usize]
                .s
                .take()
                .expect("frontier node has a state");
            for i in 0..p.inputs() {
                match p.step(t, &s, i) {
                    Step::Finish => {
                        return done(
                            Outcome::Solved {
                                tape: tape_of(&nodes, idx, i),
                                optimal: false,
                            },
                            expanded,
                            nodes.len(),
                            t0,
                        );
                    }
                    Step::Crash => {}
                    Step::Move(n) => {
                        let (x, y) = p.cell(&n);
                        if dist[t.idx(x, y)] == u32::MAX {
                            continue;
                        }
                        kids.push((idx, i as u8, n));
                    }
                }
            }
        }
        let hs = h(&kids.iter().map(|k| k.2.clone()).collect::<Vec<_>>());
        let mut next: FxMap<P::Key, (f32, u32, u8, P::State)> = FxMap::default();
        for ((idx, i, n), hv) in kids.into_iter().zip(hs) {
            let (x, y) = p.cell(&n);
            let d = dist[t.idx(x, y)];
            let score = nodes[idx as usize].depth as f32 + p.lower_bound(d, &n) as f32 - wv * hv;
            next.entry(p.key(&n))
                .and_modify(|e| {
                    if score < e.0 {
                        *e = (score, idx, i, n.clone());
                    }
                })
                .or_insert((score, idx, i, n));
        }
        if t0.elapsed().as_millis() > b.max_ms || nodes.len() + width > b.max_states {
            return done(Outcome::OutOfBudget, expanded, nodes.len(), t0);
        }
        let mut cand: Vec<(f32, u32, u8, P::State)> = next.into_values().collect();
        if cand.len() > width {
            cand.select_nth_unstable_by(width, |a, b| a.0.total_cmp(&b.0));
            cand.truncate(width);
        }
        layer = cand
            .into_iter()
            .map(|(_, parent, input, s)| {
                nodes.push(Node {
                    s: Some(s),
                    parent,
                    input,
                    depth: nodes[parent as usize].depth + 1,
                    dur: 1,
                });
                nodes.len() as u32 - 1
            })
            .collect();
    }
    done(Outcome::NoPath, expanded, nodes.len(), t0)
}

/// Duration options (Sutton): one input held for k ticks. On long
/// straights a step covers 8 ticks, so search depth (and the budget
/// the lap needs) shrinks by about that factor.
pub fn durbeam<P: Physics>(p: &P, t: &Track, width: usize, b: Budget) -> Run {
    const DURS: [u32; 4] = [1, 2, 4, 8];
    let t0 = Instant::now();
    let dist = t.dist_to_finish();
    let mut nodes = vec![Node {
        s: Some(p.start(t)),
        parent: ROOT,
        input: 0,
        depth: 0,
        dur: 1,
    }];
    let mut layer: Vec<u32> = vec![0];
    let mut expanded = 0u64;
    while !layer.is_empty() {
        let mut next: FxMap<P::Key, Cand<P::State>> = FxMap::default();
        for &idx in &layer {
            expanded += 1;
            let s = nodes[idx as usize]
                .s
                .take()
                .expect("frontier node has a state");
            for i in 0..p.inputs() {
                let mut n = s.clone();
                // emit an option at each duration boundary; a hold that
                // dies mid-way still yields its shorter survivable runs
                let mut at = 0usize;
                for d in 0..*DURS.last().expect("durs") {
                    match p.step(t, &n, i) {
                        Step::Finish => {
                            let mut tape = tape_of(&nodes, idx, i);
                            tape.extend(std::iter::repeat_n(i, d as usize));
                            return done(
                                Outcome::Solved {
                                    tape,
                                    optimal: false,
                                },
                                expanded,
                                nodes.len(),
                                t0,
                            );
                        }
                        Step::Crash => break,
                        Step::Move(m) => n = m,
                    }
                    if d + 1 == DURS[at] {
                        at += 1;
                        let (x, y) = p.cell(&n);
                        let dist_d = dist[t.idx(x, y)];
                        if dist_d == u32::MAX {
                            continue;
                        }
                        let held = (d + 1) as u8;
                        let score =
                            nodes[idx as usize].depth + held as u32 + p.lower_bound(dist_d, &n);
                        next.entry(p.key(&n))
                            .and_modify(|e| {
                                if score < e.0 {
                                    *e = (score, idx, i as u8, held, n.clone());
                                }
                            })
                            .or_insert((score, idx, i as u8, held, n.clone()));
                    }
                }
            }
        }
        if t0.elapsed().as_millis() > b.max_ms || nodes.len() + width > b.max_states {
            return done(Outcome::OutOfBudget, expanded, nodes.len(), t0);
        }
        let mut cand: Vec<Cand<P::State>> = next.into_values().collect();
        if cand.len() > width {
            cand.select_nth_unstable_by_key(width, |c| c.0);
            cand.truncate(width);
        }
        layer = cand
            .into_iter()
            .map(|(_, parent, input, dur, s)| {
                nodes.push(Node {
                    s: Some(s),
                    parent,
                    input,
                    depth: nodes[parent as usize].depth + dur as u32,
                    dur,
                });
                nodes.len() as u32 - 1
            })
            .collect();
    }
    done(Outcome::NoPath, expanded, nodes.len(), t0)
}

fn done(outcome: Outcome, expanded: u64, states: usize, t0: Instant) -> Run {
    Run {
        outcome,
        stats: Stats {
            expanded,
            states,
            ms: t0.elapsed().as_secs_f64() * 1e3,
        },
    }
}

/// A search vertex for the graph crates: a car state, or the single
/// sink every finishing transition leads to. The finish is an edge
/// under our physics, not a place.
/// Equality and hashing see only the key; for the exact rungs the key
/// is the state.
#[derive(Clone)]
enum V<K, S> {
    Car(K, S),
    Goal,
}

impl<K: PartialEq, S> PartialEq for V<K, S> {
    fn eq(&self, o: &Self) -> bool {
        match (self, o) {
            (V::Car(a, _), V::Car(b, _)) => a == b,
            (V::Goal, V::Goal) => true,
            _ => false,
        }
    }
}

impl<K: Eq, S> Eq for V<K, S> {}

impl<K: Hash, S> Hash for V<K, S> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        match self {
            V::Car(k, _) => k.hash(h),
            V::Goal => h.write_u8(0xff),
        }
    }
}

type Vx<P> = V<<P as Physics>::Key, <P as Physics>::State>;

fn car<P: Physics>(p: &P, s: P::State) -> Vx<P> {
    V::Car(p.key(&s), s)
}

/// Expansion counter + budget. Once over, successors come back empty,
/// so the crate's search drains and returns; the run then reports
/// `OutOfBudget` unless a path was already proven.
struct Meter {
    expanded: Cell<u64>,
    over: Cell<bool>,
    t0: Instant,
    b: Budget,
}

impl Meter {
    fn new(b: Budget) -> Self {
        Meter {
            expanded: Cell::new(0),
            over: Cell::new(false),
            t0: Instant::now(),
            b,
        }
    }

    fn admit(&self) -> bool {
        if self.over.get() {
            return false;
        }
        let e = self.expanded.get() + 1;
        self.expanded.set(e);
        if e as usize >= self.b.max_states
            || (e & 0xfff == 0 && self.t0.elapsed().as_millis() > self.b.max_ms)
        {
            self.over.set(true);
        }
        true
    }

    fn finish(&self, path: Option<Vec<usize>>) -> Run {
        let e = self.expanded.get();
        let outcome = match path {
            Some(tape) => Outcome::Solved {
                tape,
                optimal: !self.over.get(),
            },
            None if self.over.get() => Outcome::OutOfBudget,
            None => Outcome::NoPath,
        };
        done(outcome, e, e as usize, self.t0)
    }
}

fn successors<P: Physics>(
    p: &P,
    t: &Track,
    m: &Meter,
    v: &Vx<P>,
    keep: impl Fn(&P::State) -> bool,
) -> Vec<Vx<P>> {
    let V::Car(_, s) = v else { return vec![] };
    if !m.admit() {
        return vec![];
    }
    let mut out: Vec<Vx<P>> = Vec::with_capacity(p.inputs());
    for i in 0..p.inputs() {
        let n = match p.step(t, s, i) {
            Step::Crash => continue,
            Step::Finish => V::Goal,
            Step::Move(n) if keep(&n) => car(p, n),
            Step::Move(_) => continue,
        };
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// A vertex path back to inputs: re-drive from the start, taking the
/// first input that lands on each hop's key.
fn tape_of_path<P: Physics>(p: &P, t: &Track, path: &[Vx<P>]) -> Vec<usize> {
    let mut s = p.start(t);
    let mut tape = Vec::with_capacity(path.len());
    for hop in &path[1..] {
        let (i, next) = (0..p.inputs())
            .find_map(|i| match (p.step(t, &s, i), hop) {
                (Step::Finish, V::Goal) => Some((i, None)),
                (Step::Move(n), V::Car(k, _)) if p.key(&n) == *k => Some((i, Some(n))),
                _ => None,
            })
            .expect("hop has an input");
        tape.push(i);
        if let Some(n) = next {
            s = n;
        }
    }
    tape
}

/// Breadth-first over exact states (`pathfinding::bfs`).
pub fn bfs<P: Physics>(p: &P, t: &Track, b: Budget) -> Run {
    let m = Meter::new(b);
    let path = pathfinding::directed::bfs::bfs(
        &car(p, p.start(t)),
        |v| successors(p, t, &m, v, |_| true),
        |v| *v == V::Goal,
    );
    m.finish(path.map(|path| tape_of_path(p, t, &path)))
}

/// A* (`pathfinding::astar`) with the physics' admissible lower bound
/// over the track's distance field; cells that can't reach the finish
/// are pruned outright.
pub fn astar<P: Physics>(p: &P, t: &Track, b: Budget) -> Run {
    let m = Meter::new(b);
    let dist = t.dist_to_finish();
    let d_of = |s: &P::State| {
        let (x, y) = p.cell(s);
        dist[t.idx(x, y)]
    };
    let s0 = p.start(t);
    if d_of(&s0) == u32::MAX {
        return m.finish(None);
    }
    let path = pathfinding::directed::astar::astar(
        &car(p, s0),
        |v| {
            successors(p, t, &m, v, |n| d_of(n) != u32::MAX)
                .into_iter()
                .map(|n| (n, 1u32))
        },
        |v| match v {
            V::Car(_, s) => p.lower_bound(d_of(s), s),
            V::Goal => 0,
        },
        |v| *v == V::Goal,
    );
    m.finish(path.map(|(path, _)| tape_of_path(p, t, &path)))
}

pub fn beam<P: Physics>(p: &P, t: &Track, width: usize, b: Budget) -> Run {
    beam_from(p, t, p.start(t), width, b)
}

/// Beam search starting from an arbitrary state: used to repair a tape
/// that broke partway on a changed track instead of solving from
/// scratch.
pub fn beam_from<P: Physics>(p: &P, t: &Track, s0: P::State, width: usize, b: Budget) -> Run {
    let dist = t.dist_to_finish();
    beam_to(p, t, s0, width, b, &|_| false, &|s| {
        let (x, y) = p.cell(s);
        p.lower_bound(dist[t.idx(x, y)], s)
    })
}

/// Beam search toward a caller-supplied goal, ranked by a caller score.
/// `goal` decides when a segment is done; a `Finish` step always wins.
/// Reaching the finish is accepted even if `goal` never fires.
pub fn beam_to<P: Physics>(
    p: &P,
    t: &Track,
    s0: P::State,
    width: usize,
    b: Budget,
    goal: &dyn Fn(&P::State) -> bool,
    score: &dyn Fn(&P::State) -> u32,
) -> Run {
    let t0 = Instant::now();
    let dist = t.dist_to_finish();
    let mut nodes = vec![Node {
        s: Some(s0),
        parent: ROOT,
        input: 0,
        depth: 0,
        dur: 1,
    }];
    let mut layer: Vec<u32> = vec![0];
    let mut expanded = 0u64;
    while !layer.is_empty() {
        let mut next: FxMap<P::Key, (u32, u32, u8, P::State)> = FxMap::default();
        for &idx in &layer {
            expanded += 1;
            let s = nodes[idx as usize]
                .s
                .take()
                .expect("frontier node has a state");
            for i in 0..p.inputs() {
                match p.step(t, &s, i) {
                    Step::Crash => {}
                    Step::Finish => {
                        let tape = tape_of(&nodes, idx, i);
                        return done(
                            Outcome::Solved {
                                tape,
                                optimal: false,
                            },
                            expanded,
                            nodes.len(),
                            t0,
                        );
                    }
                    Step::Move(n) => {
                        if goal(&n) {
                            let tape = tape_of(&nodes, idx, i);
                            return done(
                                Outcome::Solved {
                                    tape,
                                    optimal: false,
                                },
                                expanded,
                                nodes.len(),
                                t0,
                            );
                        }
                        let (x, y) = p.cell(&n);
                        if dist[t.idx(x, y)] == u32::MAX {
                            continue;
                        }
                        next.entry(p.key(&n))
                            .or_insert((score(&n), idx, i as u8, n));
                    }
                }
            }
        }
        if t0.elapsed().as_millis() > b.max_ms || nodes.len() + width > b.max_states {
            return done(Outcome::OutOfBudget, expanded, nodes.len(), t0);
        }
        let mut cand: Vec<(u32, u32, u8, P::State)> = next.into_values().collect();
        if cand.len() > width {
            cand.select_nth_unstable_by_key(width, |c| c.0);
            cand.truncate(width);
        }
        layer = cand
            .into_iter()
            .map(|(_, parent, input, s)| {
                nodes.push(Node {
                    s: Some(s),
                    parent,
                    input,
                    depth: nodes[parent as usize].depth + 1,
                    dur: 1,
                });
                nodes.len() as u32 - 1
            })
            .collect();
    }
    done(Outcome::NoPath, expanded, nodes.len(), t0)
}

/// Hybrid A*: best-first on `ticks + lower_bound`, closing each key on
/// first expansion. A child whose key is closed, or already queued at
/// no worse depth, is dropped. The continuous state it carried is
/// lost, which is the price of a finite graph.
pub fn hybrid<P: Physics>(p: &P, t: &Track, b: Budget) -> Run {
    let t0 = Instant::now();
    let dist = t.dist_to_finish();
    let s0 = p.start(t);
    let d_of = |s: &P::State| {
        let (x, y) = p.cell(s);
        dist[t.idx(x, y)]
    };
    if d_of(&s0) == u32::MAX {
        return done(Outcome::NoPath, 0, 1, t0);
    }
    let mut best: FxMap<P::Key, u32> = FxMap::default();
    let mut closed: rustc_hash::FxHashSet<P::Key> = Default::default();
    let mut heap = BinaryHeap::new();
    best.insert(p.key(&s0), 0);
    heap.push(Reverse((p.lower_bound(d_of(&s0), &s0), 0u32, 0u32)));
    let mut nodes = vec![Node {
        s: Some(s0),
        parent: ROOT,
        input: 0,
        depth: 0,
        dur: 1,
    }];
    let mut expanded = 0u64;
    while let Some(Reverse((_, g, idx))) = heap.pop() {
        let Some(s) = nodes[idx as usize].s.take() else {
            continue;
        };
        if !closed.insert(p.key(&s)) {
            continue;
        }
        expanded += 1;
        if expanded as usize >= b.max_states
            || (expanded & 0xff == 0 && t0.elapsed().as_millis() > b.max_ms)
        {
            return done(Outcome::OutOfBudget, expanded, nodes.len(), t0);
        }
        for i in 0..p.inputs() {
            match p.step(t, &s, i) {
                Step::Crash => {}
                Step::Finish => {
                    return done(
                        Outcome::Solved {
                            tape: tape_of(&nodes, idx, i),
                            optimal: false,
                        },
                        expanded,
                        nodes.len(),
                        t0,
                    );
                }
                Step::Move(n) => {
                    let k = p.key(&n);
                    let d = d_of(&n);
                    if d == u32::MAX || closed.contains(&k) {
                        continue;
                    }
                    let g1 = g + 1;
                    if best.get(&k).is_some_and(|&bg| bg <= g1) {
                        continue;
                    }
                    best.insert(k, g1);
                    let f = g1 + p.lower_bound(d, &n);
                    nodes.push(Node {
                        s: Some(n),
                        parent: idx,
                        input: i as u8,
                        depth: g1,
                        dur: 1,
                    });
                    heap.push(Reverse((f, g1, nodes.len() as u32 - 1)));
                }
            }
        }
    }
    done(Outcome::NoPath, expanded, nodes.len(), t0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{replay, Pac, Vector};
    use crate::track::Spec;

    #[test]
    fn exact_solvers_agree_and_replay() {
        for scale in 0..4 {
            let t = Track::generate(Spec::new(scale, 7));
            let b = Budget::default();
            let pb = bfs(&Pac, &t, b);
            let pa = astar(&Pac, &t, b);
            assert_eq!(pb.ticks(), pa.ticks(), "pac scale {scale}");
            let vb = bfs(&Vector, &t, b);
            let va = astar(&Vector, &t, b);
            assert_eq!(vb.ticks(), va.ticks(), "vector scale {scale}");
            let vw = beam(&Vector, &t, 64, b);
            assert!(vw.ticks().unwrap() >= va.ticks().unwrap());
            for run in [&vb, &va, &vw] {
                let Outcome::Solved { tape, .. } = &run.outcome else {
                    panic!("unsolved at scale {scale}")
                };
                assert_eq!(replay(&Vector, &t, tape), Ok(tape.len() as u32));
            }
            assert!(va.stats.expanded <= vb.stats.expanded);
        }
    }
}
