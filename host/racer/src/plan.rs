//! Analog-tape planners: cross-entropy method, MPPI, and a
//! finite-difference gradient polish. CEM+grad in the spirit of
//! Bharadhwaj, Xie & Shkurti (2020), except the model is the
//! deterministic sim itself, so "the model" is exact and rollouts are
//! the only cost. All three run receding-horizon: plan `horizon`
//! ticks from the committed state, execute `shift`, replan. MPC over
//! ground truth.
//!
//! CEM refits (μ, σ) to the elite set each iteration; MPPI shifts μ
//! by an exponential-weighted average of every sample instead. Both
//! sample with AR(1) noise (`rho`) so perturbations persist across
//! ticks. The pink-noise argument, applied to open-loop tape space
//! rather than policy exploration.

use crate::env::{End, Env};
use crate::ppo::Rng;
use crate::rapier::{CarState, Rapier};
use crate::sim::Physics;
use crate::track::Track;
use rayon::prelude::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Elite refit (μ, σ), cross-entropy method.
    Cem,
    /// Exponential-weighted mean shift, σ held, MPPI (Williams et al.).
    Mppi,
}

#[derive(Clone, Debug)]
pub struct Plan {
    /// Refit iterations per window.
    pub iters: usize,
    /// Tapes sampled per iteration.
    pub pop: usize,
    /// Elite set size (CEM).
    pub elite: usize,
    /// MPPI inverse temperature.
    pub temp: f32,
    /// Ticks planned ahead per window.
    pub horizon: usize,
    /// Ticks committed per window.
    pub shift: usize,
    /// AR(1) correlation of the sampling noise across ticks.
    pub rho: f32,
    /// Initial σ per control; refits decay toward a floor of σ/4.
    pub sigma: f32,
    /// CEM refit smoothing (0 = hard refit).
    pub alpha: f32,
    /// FD-gradient polish passes over the committed tape.
    pub polish: usize,
    /// FD perturbation size for polish.
    pub eps: f32,
    /// Window cap before the plan gives up.
    pub max_windows: usize,
    /// Per-tick cost in the planner's score, makes earlier finishes
    /// and faster progress score higher.
    pub tick_cost: f32,
    /// Physics.
    pub frames: u32,
    pub drag: f32,
    /// Plan on the car-july joints rig instead of the raycast car.
    pub july: bool,
    pub seed: u64,
}

impl Default for Plan {
    fn default() -> Self {
        Plan {
            iters: 6,
            pop: 128,
            elite: 16,
            temp: 20.0,
            horizon: 48,
            shift: 12,
            rho: 0.6,
            sigma: 0.8,
            alpha: 0.2,
            polish: 2,
            eps: 0.05,
            max_windows: 60,
            tick_cost: 0.02,
            frames: 6,
            drag: 0.35,
            july: false,
            seed: 1,
        }
    }
}

impl Plan {
    pub fn rapier(&self) -> Rapier {
        if self.july {
            return Rapier::july();
        }
        Rapier::tuned(self.frames, self.drag)
    }

    fn env(&self, t: &Track) -> Env {
        let mut e = Env::with_physics(self.rapier(), t.clone(), (self.horizon + 16) as u32);
        e.tick_cost = self.tick_cost;
        e
    }
}

#[derive(Clone, Debug)]
pub struct Planned {
    /// The committed tape (analog controls per tick).
    pub tape: Vec<[f32; 2]>,
    /// How the committed run ended, if it did.
    pub end: Option<End>,
    pub ticks: u32,
    /// Score of the committed tape under the planner's cost.
    pub score: f32,
    pub windows: usize,
    pub rollouts: u64,
    pub ms: f64,
}

thread_local! {
    /// One env per rayon worker, keyed on the track it was built for;
    /// `reset_at` makes scoring a tape from any committed state a
    /// cheap clone-and-step.
    static PENVS: RefCell<Option<(usize, Env)>> = const { RefCell::new(None) };
}

/// Rollout penalty for leaving the committed corridor. The same
/// magnitude as a crash.
const ZONE_LEAVE: f32 = -5.0;

/// Roll out `tape` from `s`, scoring env return (progress − tick cost,
/// finish bonus included). `t`,`cfg` build the per-thread env on first
/// use (and again whenever `t` changes); `s` is the committed car
/// state the window starts from. When `zones` is given, a rollout that
/// strays into a zone outside the set scores a crash and stops. The
/// corridor lock that keeps a guide's route commitment.
fn score(
    t: &Track,
    cfg: &Plan,
    s: &CarState,
    tape: &[[f32; 2]],
    zones: Option<&HashSet<u8>>,
) -> f32 {
    PENVS.with(|c| {
        let mut b = c.borrow_mut();
        // the cells buffer's address is unique per live Track instance
        let key = t.cells().as_ptr() as usize;
        let fresh = match b.as_ref() {
            Some((k, _)) => *k != key,
            None => true,
        };
        if fresh {
            let mut e = Env::with_physics(cfg.rapier(), t.clone(), (tape.len() + 16) as u32);
            e.tick_cost = cfg.tick_cost;
            *b = Some((key, e));
        }
        let (_, e) = b.as_mut().unwrap();
        e.max_ticks = e.max_ticks.max(tape.len() as u32 + 16);
        e.reset_at(s.clone());
        let mut total = 0.0;
        for a in tape {
            let (_, mut r, end) = e.step(a[0], a[1]);
            let left = zones.is_some_and(|k| {
                let (x, y) = e.r.pos(&e.s);
                !k.contains(&t.zone(x.floor() as i32, y.floor() as i32))
            });
            if left {
                r = ZONE_LEAVE;
            }
            total += r;
            if end.is_some() || left {
                break;
            }
        }
        total
    })
}

/// Sample a tape around `mu` with per-tick σ and AR(1) noise.
fn sample(mu: &[[f32; 2]], sd: &[[f32; 2]], rho: f32, rng: &mut Rng) -> Vec<[f32; 2]> {
    let g = (1.0 - rho * rho).sqrt();
    let mut n = [0.0f32; 2];
    mu.iter()
        .zip(sd)
        .map(|(&m, &s)| {
            let mut a = [0.0f32; 2];
            for d in 0..2 {
                n[d] = rho * n[d] + g * s[d] * rng.normal();
                a[d] = (m[d] + n[d]).clamp(-1.0, 1.0);
            }
            a
        })
        .collect()
}

/// The planner: receding-horizon `style` over analog tapes.
pub fn plan(style: Style, cfg: &Plan, t: &Track) -> Planned {
    plan_guided(style, cfg, t, &[])
}

/// `plan` biased by a guide tape (e.g. the beam line): each window's
/// μ starts on the guide rather than the incumbent, so the sampler
/// refines a known-good coarse line instead of discovering one.
pub fn plan_guided(style: Style, cfg: &Plan, t: &Track, guide: &[[f32; 2]]) -> Planned {
    plan_from(style, cfg, t, &cfg.env(t).start_state().clone(), guide)
}

/// The corridor a guide commits to: the zone ids under its own trace,
/// plus shared space (0). Guided sampling then penalizes anything that
/// leaves it. A guide stops being a suggestion and becomes the route.
/// `None` for an empty guide or a track without zones.
fn guide_zones(cfg: &Plan, t: &Track, guide: &[[f32; 2]]) -> Option<HashSet<u8>> {
    if guide.is_empty() || t.zones.is_empty() {
        return None;
    }
    let mut e = cfg.env(t);
    e.reset();
    let mut keep = HashSet::from([0u8]);
    for a in guide {
        let (_, _, end) = e.step(a[0], a[1]);
        let (x, y) = e.r.pos(&e.s);
        keep.insert(t.zone(x.floor() as i32, y.floor() as i32));
        if end.is_some() {
            break;
        }
    }
    (keep.len() > 1).then_some(keep)
}

/// `plan_guided` from an arbitrary committed state. The fork-local
/// probe and suffix-planning entry point.
pub fn plan_from(
    style: Style,
    cfg: &Plan,
    t: &Track,
    start: &CarState,
    guide: &[[f32; 2]],
) -> Planned {
    let t0 = Instant::now();
    let zone_lock = guide_zones(cfg, t, guide);
    let zones = zone_lock.as_ref();
    let mut home = cfg.env(t);
    let mut rng = Rng::new(cfg.seed);
    let (h, sh) = (cfg.horizon, cfg.shift.min(cfg.horizon));
    let mut cur = start.clone();
    let mut committed: Vec<[f32; 2]> = vec![];
    let mut rollouts = 0u64;
    let mut end = None;
    // μ starts on the guide if given, else "straight, half throttle".
    let mut mu = vec![[0.0f32, 0.5]; h];
    for (k, a) in guide.iter().take(h).enumerate() {
        mu[k] = *a;
    }
    let mut sd = vec![[cfg.sigma; 2]; h];
    let mut windows = 0;

    while end.is_none() && windows < cfg.max_windows {
        windows += 1;
        let mut best: Option<(f32, Vec<[f32; 2]>)> = None;
        for _it in 0..cfg.iters {
            // elite-mean + incumbent always in the pool
            let mut tapes: Vec<Vec<[f32; 2]>> = Vec::with_capacity(cfg.pop);
            tapes.push(mu.clone());
            for _ in 1..cfg.pop {
                tapes.push(sample(&mu, &sd, cfg.rho, &mut rng));
            }
            let scored: Vec<(f32, Vec<[f32; 2]>)> = tapes
                .into_par_iter()
                .map(|tp| (score(t, cfg, &cur, &tp, zones), tp))
                .collect();
            rollouts += scored.len() as u64;
            match style {
                Style::Cem => {
                    let mut pool = scored;
                    pool.sort_by(|a, b| b.0.total_cmp(&a.0));
                    if best.as_ref().is_none_or(|(bs, _)| pool[0].0 > *bs) {
                        best = Some((pool[0].0, pool[0].1.clone()));
                    }
                    let elites = &pool[..cfg.elite.min(pool.len())];
                    let (mut m, mut v) = (vec![[0.0f32; 2]; h], vec![[0.0f32; 2]; h]);
                    for (_, tp) in elites {
                        for (k, a) in tp.iter().enumerate() {
                            m[k][0] += a[0];
                            m[k][1] += a[1];
                        }
                    }
                    let ne = elites.len() as f32;
                    for a in &mut m {
                        a[0] /= ne;
                        a[1] /= ne;
                    }
                    for (_, tp) in elites {
                        for (k, a) in tp.iter().enumerate() {
                            v[k][0] += (a[0] - m[k][0]).powi(2);
                            v[k][1] += (a[1] - m[k][1]).powi(2);
                        }
                    }
                    for k in 0..h {
                        for d in 0..2 {
                            mu[k][d] = (1.0 - cfg.alpha) * m[k][d] + cfg.alpha * mu[k][d];
                            let new_sd = (v[k][d] / ne).sqrt().max(cfg.sigma / 4.0);
                            sd[k][d] = (1.0 - cfg.alpha) * new_sd + cfg.alpha * sd[k][d];
                        }
                    }
                }
                Style::Mppi => {
                    let smax = scored
                        .iter()
                        .map(|s| s.0)
                        .fold(f32::MIN, f32::max);
                    let svar = scored
                        .iter()
                        .map(|s| (s.0 - smax).powi(2))
                        .sum::<f32>()
                        / scored.len() as f32;
                    let scale = svar.sqrt().max(0.5);
                    let mut wsum = 0.0f32;
                    let mut m = vec![[0.0f32; 2]; h];
                    for (s, tp) in &scored {
                        let w = (cfg.temp * (s - smax) / scale).exp();
                        wsum += w;
                        if best.as_ref().is_none_or(|(bs, _)| s > bs) {
                            best = Some((*s, tp.clone()));
                        }
                        for (k, a) in tp.iter().enumerate() {
                            m[k][0] += w * a[0];
                            m[k][1] += w * a[1];
                        }
                    }
                    if wsum > 1e-9 {
                        for a in &mut m {
                            a[0] /= wsum;
                            a[1] /= wsum;
                        }
                        mu = m;
                    }
                    for a in &mut sd {
                        a[0] = (a[0] * 0.98).max(cfg.sigma / 4.0);
                        a[1] = (a[1] * 0.98).max(cfg.sigma / 4.0);
                    }
                }
            }
        }
        let Some((_, best_tape)) = best else { break };
        // Commit the best sampled tape's first `shift` controls on the
        // authoritative env, MPC executes the plan's head, not μ.
        home.reset_at(cur.clone());
        let mut did = 0;
        for a in &best_tape[..sh.min(best_tape.len())] {
            let (_, _, e) = home.step(a[0], a[1]);
            committed.push(*a);
            did += 1;
            if let Some(e) = e {
                end = Some(e);
                break;
            }
        }
        cur = home.s.clone();
        // warm-start the next window: the guide if we have one, else
        // the tail of the winning tape.
        let off = committed.len();
        mu = if off < guide.len() {
            guide[off..(off + h).min(guide.len())].to_vec()
        } else {
            best_tape[did..].to_vec()
        };
        while mu.len() < h {
            mu.push(*mu.last().unwrap_or(&[0.0, 0.5]));
        }
        sd = vec![[cfg.sigma; 2]; h];
    }
    let mut tape = committed;
    let mut score_v = score(t, cfg, start, &tape, zones);
    if cfg.polish > 0 {
        let (taped, sc, ro) = polish(cfg, t, start, tape, zones);
        tape = taped;
        score_v = sc;
        rollouts += ro;
    }
    Planned {
        ticks: tape.len() as u32,
        tape,
        end,
        score: score_v,
        windows,
        rollouts,
        ms: t0.elapsed().as_secs_f64() * 1e3,
    }
}

/// Finite-difference gradient ascent on the whole committed tape,
/// the GradCEM polish stage. Each pass computes ∂score/∂a for every
/// control dim by central differences (rollouts in parallel), then
/// takes a bounded step accepted only if the re-scored tape improves.
/// `zones` carries the corridor lock a guided plan committed to.
pub fn polish(
    cfg: &Plan,
    t: &Track,
    start: &CarState,
    tape: Vec<[f32; 2]>,
    zones: Option<&HashSet<u8>>,
) -> (Vec<[f32; 2]>, f32, u64) {
    let start = start.clone();
    let mut tape = tape;
    let mut s_now = score(t, cfg, &start, &tape, zones);
    let mut rollouts = 0u64;
    let n = tape.len();
    for _pass in 0..cfg.polish {
        // grads for every (tick, dim), one rollout each side
        let dims: Vec<usize> = (0..n * 2).collect();
        let grads: Vec<f32> = dims
            .par_iter()
            .map(|&j| {
                let (ti, d) = (j / 2, j % 2);
                let (mut hi, mut lo) = (tape.clone(), tape.clone());
                hi[ti][d] = (hi[ti][d] + cfg.eps).min(1.0);
                lo[ti][d] = (lo[ti][d] - cfg.eps).max(-1.0);
                let ds = hi[ti][d] - lo[ti][d];
                if ds < 1e-6 {
                    return 0.0;
                }
                (score(t, cfg, &start, &hi, zones) - score(t, cfg, &start, &lo, zones)) / ds
            })
            .collect();
        rollouts += (2 * n) as u64;
        // bounded sup-norm step, halved until it helps
        let gmax = grads.iter().fold(0.0f32, |m, g| m.max(g.abs())).max(1e-6);
        let mut accepted = false;
        for lr in [0.2f32, 0.05, 0.0125] {
            let cand: Vec<[f32; 2]> = tape
                .iter()
                .enumerate()
                .map(|(ti, a)| {
                    [
                        (a[0] + lr * grads[2 * ti] / gmax).clamp(-1.0, 1.0),
                        (a[1] + lr * grads[2 * ti + 1] / gmax).clamp(-1.0, 1.0),
                    ]
                })
                .collect();
            let s = score(t, cfg, &start, &cand, zones);
            rollouts += 1;
            if s > s_now {
                tape = cand;
                s_now = s;
                accepted = true;
                break;
            }
        }
        if !accepted {
            break;
        }
    }
    (tape, s_now, rollouts)
}

/// Replay a tape recording the chassis pose each tick. For the
/// ghost-overlay visualizer.
pub fn trace(r: &Rapier, t: &Track, tape: &[[f32; 2]]) -> (Vec<[f32; 4]>, Option<End>, u32) {
    let mut e = Env::with_physics(r.clone(), t.clone(), (tape.len() + 16) as u32);
    e.reset();
    let mut pts = Vec::with_capacity(tape.len());
    for a in tape {
        let (_, _, end) = e.step(a[0], a[1]);
        let p = e.s.pose();
        pts.push([p.x, p.z, p.heading, p.speed]);
        if let Some(end) = end {
            return (pts, Some(end), e.ticks);
        }
    }
    (pts, None, e.ticks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::Spec;

    /// CEM should run bounded and produce a tape that steps.
    #[test]
    fn cem_pushes_progress() {
        let t = Track::generate(Spec::new(0, 7));
        let cfg = Plan {
            iters: 3,
            pop: 32,
            elite: 8,
            horizon: 24,
            shift: 8,
            max_windows: 8,
            polish: 0,
            ..Plan::default()
        };
        let p = plan(Style::Cem, &cfg, &t);
        assert!(p.ticks > 0);
        assert!(p.rollouts <= (cfg.iters * cfg.pop * cfg.max_windows) as u64 + 4096);
    }

    #[test]
    fn polish_only_improves() {
        let t = Track::generate(Spec::new(0, 7));
        let cfg = Plan {
            polish: 2,
            eps: 0.1,
            ..Plan::default()
        };
        let r = cfg.rapier();
        let start_tape = vec![[0.0f32, 0.6]; 32];
        let e = Env::with_physics(r.clone(), t.clone(), 48);
        let s0 = score(&t, &cfg, e.start_state(), &start_tape, None);
        let (t2, s1, _) = polish(&cfg, &t, e.start_state(), start_tape, None);
        assert!(s1 >= s0 - 1e-4, "polish regressed {s0} -> {s1}");
        let _ = t2;
    }

    /// A planned lap on routes commits to exactly one corridor, so its
    /// guide lock is {shared, that corridor}, never two lanes at once.
    #[test]
    fn guide_locks_to_its_corridor() {
        let t = crate::course::routes_track().unwrap();
        let cfg = Plan {
            iters: 3,
            pop: 24,
            elite: 6,
            horizon: 32,
            shift: 16,
            max_windows: 24,
            polish: 0,
            ..Plan::default()
        };
        let p = plan(Style::Cem, &cfg, &t);
        let keep = guide_zones(&cfg, &t, &p.tape).unwrap();
        assert!(keep.contains(&0));
        let picks = [
            crate::track::ZONE_JUMP,
            crate::track::ZONE_CHICANE,
            crate::track::ZONE_LOOP,
        ]
        .iter()
        .filter(|z| keep.contains(z))
        .count();
        assert_eq!(picks, 1, "guide leaked corridors: {keep:?}");
    }
}
