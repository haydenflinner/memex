//! PPO (Schulman et al. 2017) on [`Env`], with two knobs from the
//! "rhythm" hypothesis. Most of a lap needs no attention, a few
//! moments need a lot:
//!
//! * `hold`: the policy also picks how many ticks (1/2/4/8) to spend
//!   reaching its new (steer, pedal) target, along a minimum-jerk ramp
//!   from the previous controls. Keyframes, not per-tick commands. The
//!   transition is a semi-MDP step discounted by γ^ticks.
//! * `noise`: exploration is `μ + σ·ε`; `Pink` draws ε from a
//!   Voss–McCartney 1/f source so perturbations persist across ticks
//!   (Eberhard et al., "Pink Noise Is All You Need", ICLR 2023) instead
//!   of white noise that averages itself away.
//!
//! Networks are `candle` MLPs; environments step in parallel on rayon.

use crate::env::{End, Env, OBS};
use crate::rapier::Rapier;
use crate::track::Track;
use candle_core::{DType, Device, Result, Tensor, D};
use candle_nn::{linear, ops::log_softmax, Init, Linear, Module, Optimizer, VarBuilder, VarMap};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub const HOLDS: [u32; 4] = [1, 2, 4, 8];
const LN_2PI: f32 = 1.837_877;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Noise {
    White,
    Pink,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub envs: usize,
    pub rollout: usize,
    pub iters: usize,
    pub epochs: usize,
    pub minibatch: usize,
    pub lr: f64,
    pub critic_lr: f64,
    pub delay: usize,
    pub gamma: f32,
    pub lambda: f32,
    pub clip: f32,
    pub ent: f32,
    pub vf: f32,
    pub hidden: usize,
    pub noise: Noise,
    pub hold: bool,
    pub smooth: [f32; 3],
    pub tick_cost: f32,
    pub anneal: bool,
    /// Streaming observation normalization.
    pub norm: bool,
    /// Scale value targets by the running return std.
    pub ret_norm: bool,
    /// Global grad-norm clip; 0 disables.
    pub grad_clip: f64,
    /// RND intrinsic-reward coefficient; 0 disables (Burda et al. 2018).
    pub rnd: f64,
    /// Surprise-prioritized minibatch sampling exponent on |adv|; 0 off.
    pub prio: f64,
    /// Approx-KL early stop for the update loop; 0 disables. Stepping
    /// the actor past ~0.01 KL tends to destabilize, so we stop burning
    /// epochs once the policy has already moved that far.
    pub kl: f64,
    /// Rapier physics frames per input tick (fidelity knob).
    pub frames: u32,
    /// Chassis linear damping; the terminal speed is 2·engine/(m·drag),
    /// so 0 removes the speed cap entirely.
    pub drag: f32,
    /// Engine force per driven wheel, N.
    pub engine: f32,
    /// Train on the car-july joints rig (`Rapier::july`) (the real
    /// suspension/tire car) instead of the raycast approximation.
    pub july: bool,
    /// Behavior-clone warm-start epochs on the seed tape (0 = none).
    pub bc: usize,
    /// Backplay curriculum: spawn from checkpoints of the best tape,
    /// walking the spawn point back as the finish rate climbs.
    pub backplay: bool,
    /// KL target for adaptive lr (PPO's KL early-stop scheme); 0 off.
    pub kl_lr: f64,
    pub max_ticks: u32,
    pub seed: u64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            envs: 64,
            rollout: 128,
            iters: 100,
            epochs: 4,
            minibatch: 512,
            lr: 3e-4,
            critic_lr: 3e-4,
            delay: 1,
            gamma: 0.99,
            lambda: 0.95,
            clip: 0.2,
            ent: 0.0,
            vf: 0.5,
            hidden: 64,
            noise: Noise::White,
            hold: false,
            smooth: [0.0; 3],
            tick_cost: 0.0,
            anneal: false,
            norm: false,
            ret_norm: false,
            grad_clip: 0.0,
            rnd: 0.0,
            prio: 0.0,
            kl: 0.0,
            frames: 6,
            drag: 0.35,
            engine: 60.0,
            july: false,
            bc: 0,
            backplay: false,
            kl_lr: 0.0,
            max_ticks: 400,
            seed: 1,
        }
    }
}

/// An env honoring the run's physics knobs (frames, drag, smooth, tick
/// cost). Every construction site goes through here.
fn cfg_env(t: &Track, cfg: &Config) -> Env {
    let r = if cfg.july {
        Rapier::july()
    } else {
        let mut r = Rapier::tuned(cfg.frames, cfg.drag);
        r.engine = cfg.engine;
        r
    };
    let mut e = Env::with_physics(r, t.clone(), cfg.max_ticks);
    e.smooth = cfg.smooth;
    e.tick_cost = cfg.tick_cost;
    e
}

/// Welford running mean/variance per dimension, for streaming
/// observation and return normalization.
struct Running {
    n: f32,
    mean: Vec<f32>,
    m2: Vec<f32>,
}

impl Running {
    fn new(d: usize) -> Self {
        Running {
            n: 0.0,
            mean: vec![0.0; d],
            m2: vec![0.0; d],
        }
    }

    fn push(&mut self, x: &[f32]) {
        self.n += 1.0;
        for (k, &v) in x.iter().enumerate() {
            let d = v - self.mean[k];
            self.mean[k] += d / self.n;
            self.m2[k] += d * (v - self.mean[k]);
        }
    }

    fn norm(&self, x: &[f32]) -> Vec<f32> {
        if self.n < 2.0 {
            return x.to_vec();
        }
        x.iter()
            .enumerate()
            .map(|(k, &v)| {
                let sd = (self.m2[k] / (self.n - 1.0)).sqrt() + 1e-8;
                ((v - self.mean[k]) / sd).clamp(-10.0, 10.0)
            })
            .collect()
    }

    fn scale(&self) -> f32 {
        if self.n < 2.0 {
            return 1.0;
        }
        1.0 / ((self.m2[0] / (self.n - 1.0)).sqrt() + 1e-8)
    }

    /// `n|mean,csv|m2,csv`, the sidecar encoding for save/load.
    fn encode(&self) -> String {
        let csv = |v: &[f32]| {
            v.iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(",")
        };
        format!("{}|{}|{}", self.n, csv(&self.mean), csv(&self.m2))
    }

    fn decode(s: &str) -> Result<Self> {
        let mut parts = s.split('|');
        let bad = || candle_core::Error::msg("net meta: malformed stats");
        let n: f32 = parts
            .next()
            .and_then(|v| v.parse().ok())
            .ok_or_else(bad)?;
        let vec = |p: Option<&str>| -> Result<Vec<f32>> {
            p.unwrap_or_default()
                .split(',')
                .filter(|x| !x.is_empty())
                .map(|x| x.parse::<f32>().map_err(|_| bad()))
                .collect()
        };
        Ok(Running {
            n,
            mean: vec(parts.next())?,
            m2: vec(parts.next())?,
        })
    }
}

/// RND (Burda et al. 2018): a fixed random target net f* and a
/// predictor f̂ trained to match it. Novelty = ||f̂(o) − f*(o)||²,
/// high on unfamiliar states, so an intrinsic bonus pulls the policy
/// toward parts of the state space it has not visited (coverage).
struct Rnd {
    tgt: [Linear; 2],
    pred: [Linear; 2],
    opt: candle_nn::AdamW,
    /// Normalizes the raw novelty stream to ~unit scale.
    stats: Running,
}

const RND_D: usize = 32;

impl Rnd {
    fn new(dev: &Device, lr: f64, rng: &mut Rng) -> Result<Self> {
        // the target net has no grads: own VarMap never stepped
        let tvm = VarMap::new();
        let tvb = VarBuilder::from_varmap(&tvm, DType::F32, dev);
        let tgt = [
            linear(OBS, RND_D, tvb.pp("t0"))?,
            linear(RND_D, RND_D, tvb.pp("t1"))?,
        ];
        let pvm = VarMap::new();
        let pvb = VarBuilder::from_varmap(&pvm, DType::F32, dev);
        let pred = [
            linear(OBS, RND_D, pvb.pp("p0"))?,
            linear(RND_D, RND_D, pvb.pp("p1"))?,
        ];
        // same drawn-from-rng trick as Nets::seed keeps runs seeded
        for vm in [&tvm, &pvm] {
            let vars = vm.data().lock().unwrap();
            let mut names: Vec<&String> = vars.keys().collect();
            names.sort();
            for name in names {
                let v = &vars[name];
                let dims = v.dims().to_vec();
                let fan_in = if dims.len() > 1 { dims[1] } else { 1 } as f32;
                let w: Vec<f32> = (0..dims.iter().product::<usize>())
                    .map(|_| rng.normal() / fan_in.sqrt())
                    .collect();
                v.set(&Tensor::from_vec(w, dims, dev)?)?;
            }
        }
        let opt = candle_nn::AdamW::new(
            pvm.all_vars(),
            candle_nn::ParamsAdamW {
                lr,
                weight_decay: 0.0,
                ..Default::default()
            },
        )?;
        Ok(Rnd {
            tgt,
            pred,
            opt,
            stats: Running::new(1),
        })
    }

    /// Squared predictor error per row, high where the net can't yet
    /// reproduce the random target, i.e. on rarely seen states.
    fn novelty(&self, x: &Tensor) -> Result<Vec<f32>> {
        let t = self.tgt[1].forward(&self.tgt[0].forward(x)?.tanh()?)?;
        let p = self.pred[1].forward(&self.pred[0].forward(x)?.tanh()?)?;
        (p - t)?.sqr()?.sum(1)?.to_vec1()
    }

    /// One fit step of the predictor on the collected batch.
    fn learn(&mut self, x: &Tensor) -> Result<()> {
        let t = self.tgt[1].forward(&self.tgt[0].forward(x)?.tanh()?)?;
        let p = self.pred[1].forward(&self.pred[0].forward(x)?.tanh()?)?;
        let loss = (p - t)?.sqr()?.mean_all()?;
        self.opt.step(&loss.backward()?)
    }

    /// z-scored novelty usable as a bonus.
    fn bonus(&mut self, x: &Tensor) -> Result<Vec<f32>> {
        let raw = self.novelty(x)?;
        for &r in &raw {
            self.stats.push(&[r]);
        }
        let (mean, s) = (self.stats.mean[0], self.stats.scale());
        Ok(raw
            .iter()
            .map(|&r| ((r - mean) * s).clamp(-10.0, 10.0))
            .collect())
    }
}

/// splitmix64 + Box–Muller: tiny, seedable, reproducible.
#[derive(Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    pub fn u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn unit(&mut self) -> f32 {
        (self.u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn normal(&mut self) -> f32 {
        let u = self.unit().max(1e-7);
        let v = self.unit();
        (-2.0 * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos()
    }
}

/// Voss–McCartney pink noise: row k is redrawn every 2^k steps; the sum
/// of rows (plus a white row) has a ~1/f spectrum and unit variance.
#[derive(Clone)]
struct Pink {
    rows: [f32; 8],
    n: u32,
}

impl Pink {
    fn new(rng: &mut Rng) -> Self {
        let mut rows = [0.0; 8];
        rows.iter_mut().for_each(|r| *r = rng.normal());
        Pink { rows, n: 0 }
    }
    fn next(&mut self, rng: &mut Rng) -> f32 {
        self.n = self.n.wrapping_add(1);
        let k = self.n.trailing_zeros() as usize;
        if k < self.rows.len() {
            self.rows[k] = rng.normal();
        }
        (self.rows.iter().sum::<f32>() + rng.normal()) / 3.0
    }
}

struct Nets {
    vm: VarMap,
    pi: [Linear; 2],
    mu: Linear,
    holds: Linear,
    log_std: Tensor,
    v: [Linear; 3],
}

impl Nets {
    fn new(hidden: usize, dev: &Device, rng: &mut Rng) -> Result<Self> {
        let vm = VarMap::new();
        let vb = VarBuilder::from_varmap(&vm, DType::F32, dev);
        let nets = Nets {
            pi: [
                linear(OBS, hidden, vb.pp("pi0"))?,
                linear(hidden, hidden, vb.pp("pi1"))?,
            ],
            mu: linear(hidden, 2, vb.pp("mu"))?,
            holds: linear(hidden, HOLDS.len(), vb.pp("holds"))?,
            log_std: vb.get_with_hints(2, "log_std", Init::Const(-0.5))?,
            v: [
                linear(OBS, hidden, vb.pp("v0"))?,
                linear(hidden, hidden, vb.pp("v1"))?,
                linear(hidden, 1, vb.pp("v2"))?,
            ],
            vm,
        };
        nets.seed(rng)?;
        Ok(nets)
    }

    /// candle's initialisers draw from an unseeded RNG; redraw every
    /// weight from ours so a run is a function of its seed. Normal
    /// weights scaled by 1/√fan_in, zero biases, and a near-zero policy
    /// head so training starts from "centred controls, σ = e^-0.5".
    fn seed(&self, rng: &mut Rng) -> Result<()> {
        let vars = self.vm.data().lock().unwrap();
        let mut names: Vec<&String> = vars.keys().collect();
        names.sort();
        for name in names {
            let v = &vars[name];
            if name == "log_std" {
                continue;
            }
            let dims = v.dims().to_vec();
            let n: usize = dims.iter().product();
            let scale = match (
                name.ends_with("weight"),
                name.starts_with("mu.") || name.starts_with("holds."),
            ) {
                (false, _) => 0.0,
                (true, true) => 0.01,
                (true, false) => 1.0 / (dims[1] as f32).sqrt(),
            };
            let w: Vec<f32> = (0..n).map(|_| scale * rng.normal()).collect();
            v.set(&Tensor::from_vec(w, dims, v.device())?)?;
        }
        Ok(())
    }

    /// (mean controls [n,2], hold log-probs [n,4]).
    fn policy(&self, x: &Tensor) -> Result<(Tensor, Tensor)> {
        let h = self.pi[1]
            .forward(&self.pi[0].forward(x)?.tanh()?)?
            .tanh()?;
        Ok((
            self.mu.forward(&h)?,
            log_softmax(&self.holds.forward(&h)?, D::Minus1)?,
        ))
    }

    fn value(&self, x: &Tensor) -> Result<Tensor> {
        let h = self.v[1].forward(&self.v[0].forward(x)?.tanh()?)?.tanh()?;
        self.v[2].forward(&h)?.squeeze(1)
    }

    fn gauss_logp(&self, a: &Tensor, mu: &Tensor) -> Result<Tensor> {
        let z = a.broadcast_sub(mu)?.broadcast_div(&self.log_std.exp()?)?;
        let per = (z.sqr()?.affine(-0.5, -0.5 * LN_2PI as f64)?).broadcast_sub(&self.log_std)?;
        per.sum_keepdim(1)?.squeeze(1)
    }
}

/// One agent decision: `k` ticks along a min-jerk ramp to `target`.
/// Returns (reward discounted within the hold, γ^ticks, end, ticks).
fn act(
    env: &mut Env,
    target: [f32; 2],
    k: u32,
    gamma: f32,
    tape: Option<&mut Vec<[f32; 2]>>,
) -> (f32, f32, Option<End>) {
    let from = env.prev;
    let target = [target[0].clamp(-1.0, 1.0), target[1].clamp(-1.0, 1.0)];
    let (mut ret, mut disc) = (0.0, 1.0);
    let mut tape = tape;
    for j in 1..=k {
        let tau = j as f32 / k as f32;
        let s = tau * tau * tau * (10.0 - 15.0 * tau + 6.0 * tau * tau);
        let a = [
            from[0] + (target[0] - from[0]) * s,
            from[1] + (target[1] - from[1]) * s,
        ];
        if let Some(t) = tape.as_deref_mut() {
            t.push(a);
        }
        let (_, r, end) = env.step(a[0], a[1]);
        ret += disc * r;
        disc *= gamma;
        if end.is_some() {
            return (ret, disc, end);
        }
    }
    (ret, disc, None)
}

#[derive(Clone)]
pub struct Lap {
    pub end: End,
    pub ticks: u32,
    pub tape: Vec<[f32; 2]>,
}

/// Mean |1st|, |2nd| and |3rd| difference per tick of a control tape,
/// over both controls, starting from rest.
pub fn roughness(tape: &[[f32; 2]]) -> [f32; 3] {
    let mut sum = [0.0f32; 3];
    for k in 0..2 {
        let mut d: Vec<f32> = std::iter::once(0.0)
            .chain(tape.iter().map(|a| a[k]))
            .collect();
        for s in &mut sum {
            d = d.windows(2).map(|w| w[1] - w[0]).collect();
            *s += d.iter().map(|v| v.abs()).sum::<f32>() / d.len().max(1) as f32;
        }
    }
    sum.map(|s| s / 2.0)
}

/// Replays per-tick analog controls on a fresh env.
pub fn replay(t: &Track, max_ticks: u32, tape: &[[f32; 2]]) -> (Option<End>, u32) {
    replay_with(&Rapier::default(), t, max_ticks, tape)
}

/// `replay` on caller-tuned physics (drag, frames).
pub fn replay_with(r: &Rapier, t: &Track, max_ticks: u32, tape: &[[f32; 2]]) -> (Option<End>, u32) {
    replay_cfg_env(Env::with_physics(r.clone(), t.clone(), max_ticks), tape)
}

/// `replay` under a run `Config`'s physics (frames/drag/engine/smooth/tick_cost).
pub fn replay_cfg(t: &Track, cfg: &Config, tape: &[[f32; 2]]) -> (Option<End>, u32) {
    replay_cfg_env(cfg_env(t, cfg), tape)
}

fn replay_cfg_env(mut e: Env, tape: &[[f32; 2]]) -> (Option<End>, u32) {
    e.reset();
    for a in tape {
        if let (_, _, Some(end)) = e.step(a[0], a[1]) {
            return (Some(end), e.ticks);
        }
    }
    (None, e.ticks)
}

pub struct Report {
    pub iter: usize,
    pub steps: u64,
    pub secs: f32,
    pub episodes: usize,
    pub finish_rate: f32,
    pub mean_return: f32,
    pub greedy: (End, u32),
    pub best: Option<u32>,
    /// Per-track greedy results and best laps (multi-course runs).
    pub greedies: Vec<(End, u32)>,
    pub bests: Vec<Option<u32>>,
    /// Wall time in (rollout, update, greedy eval).
    pub split: [f32; 3],
}

/// An env with its noise sources, current observation and episode return.
type Worker = (Env, Rng, [Pink; 2], [f32; OBS], f32);

pub struct Ppo {
    pub cfg: Config,
    nets: Nets,
    actor: candle_nn::AdamW,
    critic: candle_nn::AdamW,
    steps: usize,
    dev: Device,
    envs: Vec<Worker>,
    rng: Rng,
    obs_stats: Running,
    ret_stats: Running,
    t: Track,
    /// All tracks this run trains on (`self.t` is `tracks[0]`).
    pub tracks: Vec<Track>,
    /// Best lap per track index (multi-course generalist runs).
    pub bests: Vec<Option<Lap>>,
    /// Workers driving `t` itself (true for all envs in single-track
    /// mode; one per course in multi-track mode). Only these may spawn
    /// from `ckpts`, whose states belong to `t`.
    primary: Vec<bool>,
    pub best: Option<Lap>,
    rnd: Option<Rnd>,
    /// Checkpoint states along the best lap, one per tick, for
    /// backplay spawning.
    ckpts: Vec<crate::rapier::CarState>,
    /// Curriculum spawn position as a fraction through `ckpts`:
    /// starts at ~0.9 (near the finish), walks back to 0 as the
    /// finish rate at the current window exceeds the threshold.
    spawn: f32,
}

impl Ppo {
    pub fn new(t: &Track, cfg: Config) -> Result<Self> {
        Self::new_multi(std::slice::from_ref(t), cfg)
    }

    /// One policy across `tracks`: worker `i` drives
    /// `tracks[i % tracks.len()]` every episode, so one policy learns
    /// all of them at once. Obs are track-agnostic (lidar + field
    /// gradient), so the same policy runs on every course. `greedy`,
    /// `best`, `vbeam` and backplay checkpoints refer to `tracks[0]`;
    /// `greedy_on` evaluates any course (zero-shot held-out eval).
    pub fn new_multi(tracks: &[Track], cfg: Config) -> Result<Self> {
        assert!(!tracks.is_empty());
        let t = &tracks[0];
        let dev = Device::Cpu;
        let mut rng = Rng::new(cfg.seed);
        let nets = Nets::new(cfg.hidden, &dev, &mut rng)?;
        let (cv, av): (Vec<_>, Vec<_>) = {
            let data = nets.vm.data().lock().expect("varmap");
            let mut named: Vec<_> = data.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            named.sort_by(|a, b| a.0.cmp(&b.0));
            named.into_iter().partition(|(k, _)| k.starts_with('v'))
        };
        let adam = |vars: Vec<(String, candle_core::Var)>, lr| {
            candle_nn::AdamW::new(
                vars.into_iter().map(|(_, v)| v).collect(),
                candle_nn::ParamsAdamW {
                    lr,
                    weight_decay: 0.0,
                    ..Default::default()
                },
            )
        };
        let actor = adam(av, cfg.lr)?;
        let critic = adam(cv, cfg.critic_lr)?;
        let envs = (0..cfg.envs)
            .map(|i| {
                let mut e = cfg_env(&tracks[i % tracks.len()], &cfg);
                let o = e.reset();
                let mut r = Rng::new(rng.u64());
                let pink = [Pink::new(&mut r), Pink::new(&mut r)];
                (e, r, pink, o, 0.0)
            })
            .collect();
        let rnd = if cfg.rnd > 0.0 {
            Some(Rnd::new(&dev, 1e-3, &mut rng)?)
        } else {
            None
        };
        Ok(Ppo {
            nets,
            actor,
            critic,
            steps: 0,
            dev,
            envs,
            rng,
            obs_stats: Running::new(OBS),
            ret_stats: Running::new(1),
            t: t.clone(),
            tracks: tracks.to_vec(),
            bests: vec![None; tracks.len()],
            primary: (0..cfg.envs)
                .map(|i| i % tracks.len() == 0)
                .collect::<Vec<_>>(),
            best: None,
            rnd,
            ckpts: vec![],
            spawn: 0.9,
            cfg,
        })
    }

    /// The sidecar holding what the safetensors can't: the knobs that
    /// change what the weights mean (hidden width, hold, normalizers)
    /// plus the streaming obs/return stats a normalized policy needs.
    fn meta_path(path: &Path) -> PathBuf {
        PathBuf::from(format!("{}.meta", path.display()))
    }

    /// Persist the weights (`path`, safetensors) and the meta sidecar
    /// so a trained policy can come back as a probe, a prior, or the
    /// parent of a fine-tune. The RND predictor is not saved.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(d).map_err(|e| candle_core::Error::msg(e.to_string()))?;
        }
        self.nets.vm.save(path)?;
        let mut meta = [
            format!("hidden {}", self.cfg.hidden),
            format!("hold {}", self.cfg.hold as u8),
            format!("norm {}", self.cfg.norm as u8),
            format!("ret_norm {}", self.cfg.ret_norm as u8),
            format!("obs {}", self.obs_stats.encode()),
            format!("ret {}", self.ret_stats.encode()),
        ]
        .join("\n");
        // the best tape is the policy's evidence, a reload should be
        // able to hand it to a planner as a seed, not just the weights
        if let Some(b) = &self.best {
            let tape = b
                .tape
                .iter()
                .map(|a| format!("{},{}", a[0], a[1]))
                .collect::<Vec<_>>()
                .join(";");
            meta += &format!("\nbest {:?} {} {}", b.end, b.ticks, tape);
        }
        std::fs::write(Self::meta_path(path), meta + "\n")
            .map_err(|e| candle_core::Error::msg(e.to_string()))
    }

    /// Load a `save`d policy. `cfg` supplies the run knobs; the sidecar
    /// overrides the four that change the net's meaning.
    pub fn load(path: &Path, tracks: &[Track], mut cfg: Config) -> Result<Self> {
        let err = |e: std::io::Error| {
            candle_core::Error::msg(format!("{}: {e}", Self::meta_path(path).display()))
        };
        let meta = std::fs::read_to_string(Self::meta_path(path)).map_err(err)?;
        let (mut obs, mut ret, mut best) = (None, None, None);
        for line in meta.lines() {
            let Some((k, v)) = line.split_once(' ') else {
                continue;
            };
            match k {
                "hidden" => {
                    cfg.hidden = v
                        .parse()
                        .map_err(|_| candle_core::Error::msg("net meta: bad hidden"))?
                }
                "hold" => cfg.hold = v == "1",
                "norm" => cfg.norm = v == "1",
                "ret_norm" => cfg.ret_norm = v == "1",
                "obs" => obs = Some(Running::decode(v)?),
                "ret" => ret = Some(Running::decode(v)?),
                "best" => {
                    let mut f = v.splitn(3, ' ');
                    let (Some(e), Some(t), Some(tape)) = (f.next(), f.next(), f.next()) else {
                        continue;
                    };
                    let end = match e {
                        "Crash" => crate::env::End::Crash,
                        "Finish" => crate::env::End::Finish,
                        "Timeout" => crate::env::End::Timeout,
                        "Stuck" => crate::env::End::Stuck,
                        _ => continue,
                    };
                    let Ok(ticks) = t.parse() else { continue };
                    let tape: Option<Vec<[f32; 2]>> = tape
                        .split(';')
                        .map(|a| {
                            let (s, p) = a.split_once(',')?;
                            Some([s.parse().ok()?, p.parse().ok()?])
                        })
                        .collect();
                    if let Some(tape) = tape {
                        best = Some(Lap { end, ticks, tape });
                    }
                }
                _ => {}
            }
        }
        let mut p = Self::new_multi(tracks, cfg)?;
        p.nets.vm.load(path)?;
        p.obs_stats = obs.unwrap_or_else(|| Running::new(OBS));
        p.ret_stats = ret.unwrap_or_else(|| Running::new(1));
        p.best = best;
        Ok(p)
    }

    /// The actor as one flat vector, pi0.w [hidden,OBS] row-major,
    /// pi0.b, pi1.w [hidden,hidden], pi1.b, mu.w [2,hidden], mu.b,
    /// for embedding the policy where candle can't go (the Mimas
    /// driver page replays this forward pass in `use world`).
    pub fn actor_flat(&self) -> Result<Vec<f32>> {
        let mut w = vec![];
        for t in [
            self.nets.pi[0].weight(),
            self.nets.pi[0].bias().unwrap(),
            self.nets.pi[1].weight(),
            self.nets.pi[1].bias().unwrap(),
            self.nets.mu.weight(),
            self.nets.mu.bias().unwrap(),
        ] {
            w.extend(t.flatten_all()?.to_vec1::<f32>()?);
        }
        Ok(w)
    }

    /// Keep the policy, move every env to a new track: the start of an
    /// adaptation experiment. The best lap belonged to the old track.
    pub fn retrack(&mut self, t: &Track) {
        for w in &mut self.envs {
            let mut e = cfg_env(t, &self.cfg);
            w.3 = e.reset();
            w.4 = 0.0;
            w.0 = e;
        }
        self.t = t.clone();
        self.tracks = vec![t.clone()];
        self.bests = vec![None];
        self.primary = vec![true; self.envs.len()];
        self.best = None;
    }


    fn batch(&self, rows: &[[f32; OBS]]) -> Result<Tensor> {
        let flat: Vec<f32> = if self.cfg.norm {
            rows.iter().flat_map(|r| self.obs_stats.norm(r)).collect()
        } else {
            rows.iter().flatten().copied().collect()
        };
        Tensor::from_slice(&flat, (rows.len(), OBS), &self.dev)
    }

    /// Behavior-clone warm-start: replay a tape collecting
    /// (obs, action, return-to-go), then fit mu → action and v → return
    /// supervised. Uses the same optimizers, so PPO resumes from the
    /// imitation instead of from scratch.
    pub fn bc(&mut self, tape: &[[f32; 2]], epochs: usize) -> Result<()> {
        if tape.is_empty() {
            return Ok(());
        }
        // rollout pairs + the return each state still has coming
        let mut e = cfg_env(&self.t, &self.cfg);
        e.reset();
        let (mut xs, mut ys, mut rs) = (vec![], vec![], vec![]);
        for &a in tape {
            xs.push(e.obs());
            ys.push(a);
            let (_, r, end) = e.step(a[0], a[1]);
            rs.push(r);
            if end.is_some() {
                break;
            }
        }
        // return-to-go under gamma, matching the rollout's accounting
        let mut g = 0.0f32;
        let mut rets = vec![0.0f32; rs.len()];
        for k in (0..rs.len()).rev() {
            g = rs[k] + self.cfg.gamma * g;
            rets[k] = g;
        }
        let n = xs.len();
        let x_all = Tensor::from_slice(
            &xs.iter().flatten().copied().collect::<Vec<f32>>(),
            (n, OBS),
            &self.dev,
        )?;
        let y_all = Tensor::from_slice(
            &ys.iter().flatten().copied().collect::<Vec<f32>>(),
            (n, 2),
            &self.dev,
        )?;
        let r_all = Tensor::from_slice(&rets, n, &self.dev)?;
        for _ in 0..epochs {
            let (mu, _lh) = self.nets.policy(&x_all)?;
            // maximize log p(tape|obs): imitation as MLE
            let pi_loss = self.nets.gauss_logp(&y_all, &mu)?.mean_all()?.neg()?;
            let v = self.nets.value(&x_all)?;
            let v_loss = (v - &r_all)?.sqr()?.mean_all()?;
            let loss = (pi_loss + v_loss.affine(self.cfg.vf as f64, 0.0)?)?;
            let grads = loss.backward()?;
            self.critic.step(&grads)?;
            self.actor.step(&grads)?;
            self.steps += 1;
        }
        self.reset_ckpts();
        Ok(())
    }

    /// Refresh the backplay checkpoints from the current best tape:
    /// one saved state per tick of the lap.
    fn reset_ckpts(&mut self) {
        self.ckpts.clear();
        if let Some(lap) = &self.best {
            let mut e = cfg_env(&self.t, &self.cfg);
            e.reset();
            for &a in &lap.tape {
                let (_, _, end) = e.step(a[0], a[1]);
                if end.is_some() {
                    break;
                }
                self.ckpts.push(e.s.clone());
            }
        }
    }

    /// Critic-guided beam: run `beam_h` on the current track with the
    /// trained value net as the heuristic. wv scales how hard v pulls
    /// the frontier (v ≈ expected remaining return ≈ finish bonus +
    /// progress).
    pub fn vbeam(&self, width: usize, wv: f32, b: crate::search::Budget) -> crate::search::Run {
        let r = if self.cfg.july {
            Rapier::july()
        } else {
            let mut r = Rapier::tuned(self.cfg.frames, self.cfg.drag);
            r.engine = self.cfg.engine;
            r
        };
        let mut probe = cfg_env(&self.t, &self.cfg);
        crate::search::beam_h(
            &r,
            &self.t,
            width,
            wv,
            b,
            &mut |ss: &[crate::rapier::CarState]| {
                let rows: Vec<[f32; OBS]> = ss.iter().map(|s| probe.obs_of(s.clone())).collect();
                self.nets
                    .value(&self.batch(&rows).expect("batch"))
                    .expect("value")
                    .to_vec1::<f32>()
                    .expect("vec")
            },
        )
    }

    /// Mean controls and most likely hold, no noise.
    pub fn greedy(&self) -> Result<Lap> {
        self.greedy_on(&self.t.clone())
    }

    /// Greedy rollout on any track, the multi-course generalist's
    /// per-course evaluation and the holdout test.
    pub fn greedy_on(&self, t: &Track) -> Result<Lap> {
        let mut e = cfg_env(t, &self.cfg);
        let mut o = e.reset();
        let mut tape = vec![];
        loop {
            let (mu, lh) = self.nets.policy(&self.batch(&[o])?)?;
            let mu = mu.to_vec2::<f32>()?.remove(0);
            let k = if self.cfg.hold {
                let lh = lh.to_vec2::<f32>()?.remove(0);
                HOLDS[(0..HOLDS.len())
                    .max_by(|&a, &b| lh[a].total_cmp(&lh[b]))
                    .unwrap()]
            } else {
                1
            };
            let (_, _, end) = act(&mut e, [mu[0], mu[1]], k, self.cfg.gamma, Some(&mut tape));
            if let Some(end) = end {
                return Ok(Lap {
                    end,
                    ticks: e.ticks,
                    tape,
                });
            }
            o = e.obs();
        }
    }

    pub fn iterate(&mut self, iter: usize, t0: Instant, steps: &mut u64) -> Result<Report> {
        let (n, tlen) = (self.cfg.envs, self.cfg.rollout);
        let gamma = self.cfg.gamma;
        if self.cfg.anneal {
            let f = 1.0 - iter as f64 / self.cfg.iters.max(1) as f64;
            self.actor.set_learning_rate(self.cfg.lr * f);
            self.critic.set_learning_rate(self.cfg.critic_lr * f);
        }
        let (mut obs, mut acts, mut holds, mut logp, mut vals, mut rews, mut discs, mut dones) = (
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        );
        let (mut episodes, mut finishes, mut ret_sum) = (0usize, 0usize, 0.0f32);
        let t_roll = Instant::now();
        let std: Vec<f32> = self.nets.log_std.exp()?.to_vec1()?;
        for _ in 0..tlen {
            let o: Vec<[f32; OBS]> = self.envs.iter().map(|e| e.3).collect();
            if self.cfg.norm {
                for r in &o {
                    self.obs_stats.push(r);
                }
            }
            let x = self.batch(&o)?;
            let (mu, lh) = self.nets.policy(&x)?;
            let v: Vec<f32> = self.nets.value(&x)?.to_vec1()?;
            let (mu, lh) = (mu.to_vec2::<f32>()?, lh.to_vec2::<f32>()?);
            let mut step_acts = Vec::with_capacity(n);
            for (i, e) in self.envs.iter_mut().enumerate() {
                let (_, r, pink, _, _) = e;
                let mut a = [0.0; 2];
                let mut lp = 0.0;
                for d in 0..2 {
                    let eps = match self.cfg.noise {
                        Noise::White => r.normal(),
                        Noise::Pink => pink[d].next(r),
                    };
                    a[d] = mu[i][d] + std[d] * eps;
                    lp += -0.5 * eps * eps - std[d].ln() - 0.5 * LN_2PI;
                }
                let h = if self.cfg.hold {
                    let u = r.unit();
                    let mut acc = 0.0;
                    let mut pick = HOLDS.len() - 1;
                    for (k, l) in lh[i].iter().enumerate() {
                        acc += l.exp();
                        if u < acc {
                            pick = k;
                            break;
                        }
                    }
                    lp += lh[i][pick];
                    pick
                } else {
                    0
                };
                step_acts.push((a, h));
                obs.push(o[i]);
                acts.push(a);
                holds.push(h as u32);
                logp.push(lp);
                vals.push(v[i]);
            }
            let hold = self.cfg.hold;
            let out: Vec<(f32, f32, Option<End>, u32)> = self
                .envs
                .par_iter_mut()
                .zip(&step_acts)
                .map(|(e, &(a, h))| {
                    let before = e.0.ticks;
                    let k = if hold { HOLDS[h] } else { 1 };
                    let (r, disc, end) = act(&mut e.0, a, k, gamma, None);
                    (r, disc, end, e.0.ticks - before)
                })
                .collect();
            // timeouts bootstrap from the value of where they stopped
            let cut: Vec<usize> = (0..n).filter(|&i| out[i].2 == Some(End::Timeout)).collect();
            let boot: Vec<f32> = if cut.is_empty() {
                vec![]
            } else {
                let rows: Vec<[f32; OBS]> = cut.iter().map(|&i| self.envs[i].0.obs()).collect();
                self.nets.value(&self.batch(&rows)?)?.to_vec1()?
            };
            // novelty on the post-step observation, per env
            // take() frees the field so batch()'s &self borrow can't
            // overlap the &mut rnd one
            let bonus: Vec<f32> = if let Some(mut rnd) = self.rnd.take() {
                let rows: Vec<[f32; OBS]> = (0..n).map(|i| self.envs[i].0.obs()).collect();
                let x = self.batch(&rows)?;
                let b = rnd.bonus(&x)?;
                self.rnd = Some(rnd);
                b
            } else {
                vec![0.0; n]
            };
            for (i, &(mut r, disc, end, ticks)) in out.iter().enumerate() {
                *steps += ticks as u64;
                r += self.cfg.rnd as f32 * bonus[i];
                if let Some(j) = cut.iter().position(|&c| c == i) {
                    r += disc * boot[j];
                }
                let e = &mut self.envs[i];
                e.4 += r;
                rews.push(r);
                discs.push(disc);
                dones.push(end.is_some());
                if let Some(end) = end {
                    episodes += 1;
                    finishes += (end == End::Finish) as usize;
                    ret_sum += e.4;
                    e.4 = 0.0;
                    e.3 = if self.cfg.backplay && !self.ckpts.is_empty() && self.primary[i] {
                        // spawn from a checkpoint near spawn·len; the
                        // spawn window walks back as finishes arrive
                        let i = (self.spawn * (self.ckpts.len() - 1) as f32)
                            .round()
                            .clamp(0.0, (self.ckpts.len() - 1) as f32)
                            as usize;
                        let jit = (self.rng.unit() * 4.0) as usize;
                        e.0.reset_at(self.ckpts[i.saturating_sub(jit)].clone())
                    } else {
                        e.0.reset()
                    };
                } else {
                    e.3 = e.0.obs();
                }
            }
        }
        let last: Vec<[f32; OBS]> = self.envs.iter().map(|e| e.3).collect();
        let last_v: Vec<f32> = self.nets.value(&self.batch(&last)?)?.to_vec1()?;
        // GAE; rows are step-major: index = step * n + env
        let total = n * tlen;
        let (mut adv, mut ret) = (vec![0.0f32; total], vec![0.0f32; total]);
        for (i, &lv) in last_v.iter().enumerate() {
            let mut gae = 0.0;
            for s in (0..tlen).rev() {
                let idx = s * n + i;
                let next_v = if s + 1 == tlen { lv } else { vals[idx + n] };
                let live = if dones[idx] { 0.0 } else { 1.0 };
                let delta = rews[idx] + discs[idx] * next_v * live - vals[idx];
                gae = delta + discs[idx] * self.cfg.lambda * live * gae;
                adv[idx] = gae;
                ret[idx] = gae + vals[idx];
            }
        }
        let roll_secs = t_roll.elapsed().as_secs_f32();
        let t_upd = Instant::now();
        let x_all = self.batch(&obs)?;
        if let Some(rnd) = self.rnd.as_mut() {
            rnd.learn(&x_all)?;
        }
        let a_flat: Vec<f32> = acts.iter().flatten().copied().collect();
        let a_all = Tensor::from_slice(&a_flat, (total, 2), &self.dev)?;
        let h_all = Tensor::from_slice(&holds, (total, 1), &self.dev)?;
        let lp_all = Tensor::from_slice(&logp, total, &self.dev)?;
        if self.cfg.ret_norm {
            for &r in &ret {
                self.ret_stats.push(&[r]);
            }
        }
        let ret: Vec<f32> = if self.cfg.ret_norm {
            let s = self.ret_stats.scale();
            ret.iter().map(|r| r * s).collect()
        } else {
            ret
        };
        let ret_all = Tensor::from_slice(&ret, total, &self.dev)?;
        let mut order: Vec<u32> = (0..total as u32).collect();
        'epochs: for _ in 0..self.cfg.epochs {
            let (mut kl_sum, mut kl_n) = (0.0f32, 0usize);
            if self.cfg.prio > 0.0 {
                // exponential-race weighted shuffle: P(row i first) ∝
                // |adv_i|^prio, surprising transitions get replayed more
                let mut key: Vec<(f32, u32)> = (0..total as u32)
                    .map(|i| {
                        let w = adv[i as usize].abs().powf(self.cfg.prio as f32) + 1e-6;
                        (self.rng.unit().powf(1.0 / w), i)
                    })
                    .collect();
                key.sort_by(|a, b| b.0.total_cmp(&a.0));
                order = key.into_iter().map(|(_, i)| i).collect();
            } else {
                for i in (1..order.len()).rev() {
                    order.swap(i, (self.rng.u64() % (i as u64 + 1)) as usize);
                }
            }
            for mb in order.chunks(self.cfg.minibatch) {
                let ix = Tensor::from_slice(mb, mb.len(), &self.dev)?;
                let a_mb: Vec<f32> = mb.iter().map(|&i| adv[i as usize]).collect();
                let mean = a_mb.iter().sum::<f32>() / a_mb.len() as f32;
                let sd = (a_mb.iter().map(|a| (a - mean).powi(2)).sum::<f32>() / a_mb.len() as f32)
                    .sqrt()
                    + 1e-8;
                let a_mb: Vec<f32> = a_mb.iter().map(|a| (a - mean) / sd).collect();
                let adv_t = Tensor::from_slice(&a_mb, mb.len(), &self.dev)?;
                let x = x_all.index_select(&ix, 0)?;
                let (mu, lh) = self.nets.policy(&x)?;
                let mut lp = self.nets.gauss_logp(&a_all.index_select(&ix, 0)?, &mu)?;
                let mut ent = self.nets.log_std.sum_all()?;
                if self.cfg.hold {
                    lp = (lp + lh.gather(&h_all.index_select(&ix, 0)?, 1)?.squeeze(1)?)?;
                    let h_ent = (lh.exp()? * &lh)?.sum_keepdim(1)?.neg()?.mean_all()?;
                    ent = (ent + h_ent)?;
                }
                let ratio = (lp - lp_all.index_select(&ix, 0)?)?.exp()?;
                let c = self.cfg.clip;
                let surr =
                    (&ratio * &adv_t)?.minimum(&(ratio.clamp(1.0 - c, 1.0 + c)? * &adv_t)?)?;
                let v = self.nets.value(&x)?;
                let v_loss = (v - ret_all.index_select(&ix, 0)?)?.sqr()?.mean_all()?;
                let loss = ((surr.mean_all()?.neg()?
                    + v_loss.affine(self.cfg.vf as f64, 0.0)?)?
                    - ent.affine(self.cfg.ent as f64, 0.0)?)?;
                let mut grads = loss.backward()?;
                if self.cfg.grad_clip > 0.0 {
                    let ids: Vec<_> = grads.get_ids().copied().collect();
                    let mut ss = 0.0f64;
                    for id in &ids {
                        if let Some(g) = grads.get_id(*id) {
                            ss += g.sqr()?.sum_all()?.to_scalar::<f32>()? as f64;
                        }
                    }
                    let norm = ss.sqrt();
                    if norm > self.cfg.grad_clip {
                        let f = self.cfg.grad_clip / norm;
                        for id in ids {
                            if let Some(g) = grads.get_id(id) {
                                let scaled = g.affine(f, 0.0)?;
                                grads.insert_id(id, scaled);
                            }
                        }
                    }
                }
                self.critic.step(&grads)?;
                if self.steps.is_multiple_of(self.cfg.delay.max(1)) {
                    self.actor.step(&grads)?;
                }
                self.steps += 1;
                if self.cfg.kl > 0.0 || self.cfg.kl_lr > 0.0 {
                    // approx KL(old || new) via squared log-ratio
                    let approx = ratio.log()?.sqr()?.mean_all()?.to_scalar::<f32>()? * 0.5;
                    kl_sum += approx;
                    kl_n += 1;
                    if self.cfg.kl > 0.0 && approx > self.cfg.kl as f32 {
                        break 'epochs;
                    }
                }
            }
            // OpenAI's KL-target scheme: shrink lr when the policy is
            // drifting faster than the target, grow it when under
            if self.cfg.kl_lr > 0.0 && kl_n > 0 {
                let mean = kl_sum / kl_n as f32;
                for (opt, base) in [
                    (&mut self.actor, self.cfg.lr),
                    (&mut self.critic, self.cfg.critic_lr),
                ] {
                    let lr = opt.learning_rate();
                    let f = if mean > (self.cfg.kl_lr * 1.5) as f32 {
                        0.5
                    } else if mean < (self.cfg.kl_lr / 1.5) as f32 {
                        1.5
                    } else {
                        1.0
                    };
                    opt.set_learning_rate((lr * f).clamp(base * 0.01, base * 4.0));
                }
            }
        }
        let upd_secs = t_upd.elapsed().as_secs_f32();
        let t_eval = Instant::now();
        let n_tracks = self.tracks.len();
        let mut greedies = Vec::with_capacity(n_tracks);
        for k in 0..n_tracks {
            let tk = self.tracks[k].clone();
            let lap = self.greedy_on(&tk)?;
            if lap.end == End::Finish && self.bests[k].as_ref().is_none_or(|b| lap.ticks < b.ticks)
            {
                self.bests[k] = Some(lap.clone());
                if k == 0 {
                    self.best = Some(lap.clone());
                    self.reset_ckpts();
                }
            }
            greedies.push((lap.end, lap.ticks));
        }
        let greedy = greedies[0];
        // backplay: once finishes at the current window are routine,
        // walk the spawn point back toward the start line
        if self.cfg.backplay && !self.ckpts.is_empty() {
            let rate = finishes as f32 / episodes.max(1) as f32;
            if rate > 0.4 {
                self.spawn = (self.spawn - 0.1).max(0.0);
            } else if rate < 0.1 {
                self.spawn = (self.spawn + 0.05).min(0.9);
            }
        }
        Ok(Report {
            iter,
            steps: *steps,
            secs: t0.elapsed().as_secs_f32(),
            episodes,
            finish_rate: finishes as f32 / episodes.max(1) as f32,
            mean_return: ret_sum / episodes.max(1) as f32,
            greedy,
            best: self.best.as_ref().map(|b| b.ticks),
            greedies,
            bests: self.bests.iter().map(|b| b.as_ref().map(|l| l.ticks)).collect(),
            split: [roll_secs, upd_secs, t_eval.elapsed().as_secs_f32()],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::Spec;

    #[test]
    fn pink_is_unit_scale_and_correlated() {
        let mut r = Rng::new(3);
        let mut p = Pink::new(&mut r);
        let xs: Vec<f32> = (0..20_000).map(|_| p.next(&mut r)).collect();
        let var = xs.iter().map(|x| x * x).sum::<f32>() / xs.len() as f32;
        let lag1 = xs.windows(2).map(|w| w[0] * w[1]).sum::<f32>() / (xs.len() - 1) as f32;
        assert!((0.7..1.3).contains(&var), "var {var}");
        assert!(lag1 / var > 0.5, "lag-1 autocorrelation {}", lag1 / var);
    }

    #[test]
    fn one_iteration_runs_and_greedy_replays() {
        let t = Track::generate(Spec::new(0, 7));
        for hold in [false, true] {
            let cfg = Config {
                envs: 4,
                rollout: 32,
                epochs: 2,
                minibatch: 64,
                hold,
                noise: Noise::Pink,
                max_ticks: 60,
                ..Config::default()
            };
            let mut ppo = Ppo::new(&t, cfg.clone()).unwrap();
            let mut steps = 0;
            let rep = ppo.iterate(0, Instant::now(), &mut steps).unwrap();
            assert!(steps >= 128);
            let lap = ppo.greedy().unwrap();
            assert_eq!((lap.end, lap.ticks), rep.greedy);
            assert_eq!(replay_cfg(&t, &cfg, &lap.tape), (Some(lap.end), lap.ticks));
        }
    }

    /// save → load reproduces the greedy lap exactly: weights plus the
    /// normalizer sidecar are the whole policy.
    #[test]
    fn save_load_roundtrip() {
        let t = Track::generate(Spec::new(0, 7));
        let cfg = Config {
            envs: 4,
            rollout: 32,
            epochs: 2,
            minibatch: 64,
            hidden: 16,
            max_ticks: 60,
            ..Config::default()
        };
        let path = std::env::temp_dir().join(format!("racer-ppo-{}.st", std::process::id()));
        let mut p = Ppo::new(&t, cfg.clone()).unwrap();
        let mut steps = 0;
        p.iterate(0, Instant::now(), &mut steps).unwrap();
        let before = p.greedy_on(&t).unwrap();
        p.save(&path).unwrap();
        let q = Ppo::load(&path, &[t.clone()], cfg).unwrap();
        let after = q.greedy_on(&t).unwrap();
        assert_eq!((before.end, before.ticks), (after.end, after.ticks));
        assert_eq!(before.tape, after.tape);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(Ppo::meta_path(&path));
    }
}
