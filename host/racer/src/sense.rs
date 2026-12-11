//! Where in a lap do inputs matter? For each tick of a tape, swap in
//! every other input, replay the original tape for `horizon` more ticks
//! and measure the damage: how many swaps crash, and how far the
//! survivors end up from the original trajectory. Flat stretches can be
//! driven at a coarse rhythm; spikes are the frame-perfect moments.

use crate::sim::{Physics, Step};
use crate::track::Track;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    pub input: usize,
    /// Alternatives tried (`inputs() - 1`) and how many crashed.
    pub tried: u32,
    pub crashed: u32,
    /// Mean end-position deviation of the survivors, in cells.
    pub drift: f32,
}

impl Tick {
    /// Crash share plus drift in cells; 0 means any input would do.
    pub fn score(&self) -> f32 {
        self.crashed as f32 / self.tried.max(1) as f32 + self.drift
    }
}

pub fn sensitivity<P: Physics>(p: &P, t: &Track, tape: &[usize], horizon: usize) -> Vec<Tick> {
    let mut states = vec![p.start(t)];
    for &i in &tape[..tape.len().saturating_sub(1)] {
        let Step::Move(n) = p.step(t, states.last().unwrap(), i) else {
            panic!("tape must replay to its last tick")
        };
        states.push(n);
    }
    (0..tape.len())
        .map(|k| {
            if k + 1 == tape.len() {
                return last_tick(p, t, &states[k], tape[k]);
            }
            let end = (k + horizon).min(tape.len() - 1);
            let goal = p.pos(&states[end]);
            let (mut tried, mut crashed, mut drift, mut alive) = (0, 0, 0.0, 0);
            for a in (0..p.inputs()).filter(|&a| a != tape[k]) {
                tried += 1;
                let mut s = states[k].clone();
                let mut lost = false;
                for &i in std::iter::once(&a).chain(&tape[k + 1..end]) {
                    match p.step(t, &s, i) {
                        Step::Move(n) => s = n,
                        Step::Crash => {
                            lost = true;
                            break;
                        }
                        Step::Finish => break,
                    }
                }
                if lost {
                    crashed += 1;
                } else {
                    let (x, y) = p.pos(&s);
                    drift += ((x - goal.0).powi(2) + (y - goal.1).powi(2)).sqrt();
                    alive += 1;
                }
            }
            Tick {
                input: tape[k],
                tried,
                crashed,
                drift: if alive > 0 { drift / alive as f32 } else { 0.0 },
            }
        })
        .collect()
}

/// The finishing tick: an alternative either still crosses the line
/// or it doesn't (counted as a crash, the lap is lost).
fn last_tick<P: Physics>(p: &P, t: &Track, s: &P::State, input: usize) -> Tick {
    let alts = (0..p.inputs()).filter(|&a| a != input);
    let crashed = alts
        .clone()
        .filter(|&a| !matches!(p.step(t, s, a), Step::Finish))
        .count() as u32;
    Tick {
        input,
        tried: alts.count() as u32,
        crashed,
        drift: 0.0,
    }
}

/// One character per tick, ` ` (nothing matters) to `@` (everything does).
pub fn sparkline(ticks: &[Tick]) -> String {
    const LEVELS: &[u8] = b" .:-=+*#%@";
    let max = ticks.iter().map(Tick::score).fold(f32::EPSILON, f32::max);
    ticks
        .iter()
        .map(|k| {
            let l = (k.score() / max * (LEVELS.len() - 1) as f32).round() as usize;
            LEVELS[l] as char
        })
        .collect()
}

/// Closed-loop version: after forcing input `a` at a tick, let a small
/// beam re-plan and count the ticks it needs to get as close to the
/// finish as the tape was `horizon` ticks later. `regret` is that
/// count minus the same re-plan starting with the tape's own input, so
/// a tick where any input recovers scores 0. `None` = unrecoverable.
pub fn regret<P: Physics>(
    p: &P,
    t: &Track,
    tape: &[usize],
    horizon: usize,
    width: usize,
) -> Vec<Vec<Option<u32>>> {
    let dist = t.dist_to_finish();
    let d_of = |s: &P::State| {
        let (x, y) = p.cell(s);
        dist[t.idx(x, y)]
    };
    let mut states = vec![p.start(t)];
    for &i in &tape[..tape.len() - 1] {
        let Step::Move(n) = p.step(t, states.last().unwrap(), i) else {
            panic!("tape must replay to its last tick")
        };
        states.push(n);
    }
    let reach = |s: P::State, target: u32, cap: usize| -> Option<u32> {
        let mut layer = vec![s];
        for ticks in 1..=cap as u32 {
            let mut next: rustc_hash::FxHashMap<P::Key, (u32, P::State)> = Default::default();
            for s in &layer {
                for i in 0..p.inputs() {
                    match p.step(t, s, i) {
                        Step::Finish => return Some(ticks),
                        Step::Crash => {}
                        Step::Move(n) => {
                            let d = d_of(&n);
                            if d <= target {
                                return Some(ticks);
                            }
                            if d != u32::MAX {
                                next.entry(p.key(&n)).or_insert((p.lower_bound(d, &n), n));
                            }
                        }
                    }
                }
            }
            let mut cand: Vec<(u32, P::State)> = next.into_values().collect();
            if cand.len() > width {
                cand.select_nth_unstable_by_key(width, |c| c.0);
                cand.truncate(width);
            }
            layer = cand.into_iter().map(|c| c.1).collect();
            if layer.is_empty() {
                return None;
            }
        }
        None
    };
    (0..tape.len())
        .map(|k| {
            let end = (k + horizon).min(tape.len() - 1);
            let target = if end == tape.len() - 1 && k + horizon >= tape.len() {
                0
            } else {
                d_of(&states[end])
            };
            let cap = 3 * horizon;
            let cost = |a: usize| match p.step(t, &states[k], a) {
                Step::Finish => Some(1),
                Step::Crash => None,
                Step::Move(n) if target > 0 && d_of(&n) <= target => Some(1),
                Step::Move(n) => reach(n, target, cap).map(|c| c + 1),
            };
            let base = cost(tape[k]);
            (0..p.inputs())
                .map(|a| match (cost(a), base) {
                    (Some(c), Some(b)) => Some(c.saturating_sub(b)),
                    (Some(_), None) => Some(0),
                    (None, _) => None,
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{astar, Budget, Outcome};
    use crate::sim::Pac;
    use crate::track::Spec;

    #[test]
    fn pac_lap_sensitivity_shapes() {
        let t = Track::generate(Spec::new(1, 3));
        let Outcome::Solved { tape, .. } = astar(&Pac, &t, Budget::default()).outcome else {
            panic!("pac solves")
        };
        let ticks = sensitivity(&Pac, &t, &tape, 4);
        assert_eq!(ticks.len(), tape.len());
        assert!(ticks.iter().all(|k| k.tried == 3));
        assert_eq!(sparkline(&ticks).chars().count(), tape.len());
        let reg = regret(&Pac, &t, &tape, 4, 8);
        assert_eq!(reg.len(), tape.len());
        // the tape's own input never costs anything against itself
        for (k, r) in reg.iter().enumerate() {
            assert_eq!(r[tape[k]], Some(0), "tick {k}");
        }
    }
}
