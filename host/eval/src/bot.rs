//! Distill the Gumbel-MCTS teacher into a tiny policy+value MLP. The
//! "fast turnaround" half of the stack: `mcts::play` produces
//! (state-features, π′, completedQ) triples, a few hundred gradient
//! steps on Burn's pure-Rust Flex backend fit them, and the result
//! is a byte record a browser page can load to play without any
//! search at all (or to seed `mcts::play_with`'s prior for a
//! policy-iteration round).
//!
//! Feature discipline is the imperfect-information contract: the net
//! sees exactly `spec.features` sample paths, so the caller picks
//! public channels only. An opponent's undealt hand is a belief
//! problem (play-order history), not a feature path. A state path
//! that leaks hidden state would train an oracle that can't exist at
//! play time.

use burn::module::Module;
use burn::nn::{Linear, LinearConfig};
use burn::optim::{AdamConfig, GradientsParams};
use burn::store::ModuleRecord;
use burn::tensor::{activation, Bytes, Device, Tensor, TensorData};
use serde::{Deserialize, Serialize};

use crate::game::Game;
use crate::mcts::{self, MctsSpec};

/// Inference device records load into. Pinned to Flex rather than
/// `Device::default()`, which follows `BURN_DEVICE`; training wraps it
/// in `.autodiff()`.
pub fn infer_device() -> Device {
    Device::flex()
}

/// Two-layer MLP with separate policy-logit and scalar-value heads.
#[derive(Module, Debug)]
pub struct PolicyNet {
    l1: Linear,
    l2: Linear,
    pi: Linear,
    v: Linear,
}

impl PolicyNet {
    pub fn init(device: &Device, in_dim: usize, out_dim: usize, hidden: usize) -> Self {
        PolicyNet {
            l1: LinearConfig::new(in_dim, hidden).init(device),
            l2: LinearConfig::new(hidden, hidden).init(device),
            pi: LinearConfig::new(hidden, out_dim).init(device),
            v: LinearConfig::new(hidden, 1).init(device),
        }
    }

    /// (policy logits `[batch, out]`, value `[batch, 1]`).
    pub fn forward(&self, x: Tensor<2>) -> (Tensor<2>, Tensor<2>) {
        let h = activation::relu(self.l1.forward(x));
        let h = activation::relu(self.l2.forward(h));
        (self.pi.forward(h.clone()), self.v.forward(h))
    }

    /// Rebuild a net from `Distilled::weights` (binbytes record).
    pub fn load_bytes(
        device: &Device,
        weights: &[u8],
        in_dim: usize,
        out_dim: usize,
        hidden: usize,
    ) -> Result<PolicyNet, String> {
        let rec = ModuleRecord::from_bytes(Bytes::from_bytes_vec(weights.to_vec()))
            .map_err(|e| format!("bot: record load: {e}"))?;
        PolicyNet::init(device, in_dim, out_dim, hidden)
            .try_load_record(rec)
            .map_err(|e| format!("bot: record load: {e}"))
    }

    /// Policy logits over one feature row, the `play_with` prior.
    /// `norm` is the train-time standardization from `Distilled::norm`.
    pub fn infer_logits(&self, device: &Device, x: &[f64], norm: &BotNorm) -> Vec<f64> {
        let f: Vec<f32> = x
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                ((v as f32) - norm.x_mean.get(i).copied().unwrap_or(0.0))
                    / norm.x_std.get(i).copied().unwrap_or(1.0).max(1e-6)
            })
            .collect();
        let n = x.len();
        let t = Tensor::<2>::from_data(TensorData::new(f, [1, n]), device);
        let (logits, _) = self.forward(t);
        logits
            .into_data()
            .try_into_vec::<f32>()
            .unwrap_or_default()
            .iter()
            .map(|&v| v as f64)
            .collect()
    }
}

/// Teacher collection + fit config.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistillSpec {
    /// Search spec; `mcts.features` is the input dim, `mcts.actions`
    /// the output dim. `seed + i` decorrelates teacher matches.
    pub mcts: MctsSpec,
    /// Teacher matches to collect.
    #[serde(default = "d_matches")]
    pub matches: usize,
    /// Self-play opponents: when set, matches run `mcts::play_self`
    /// on `SelfPlay::src` (a `bot_take`-patched program) with `gen`
    /// as both the MCTS prior and the puppeted foe's brain — the
    /// distill-iterate loop. None = the game's own opponent.
    #[serde(default)]
    pub selfplay: Option<SelfPlay>,
    /// Hidden width (tiny on purpose, dev-time training).
    #[serde(default = "d_hidden")]
    pub hidden: usize,
    #[serde(default = "d_epochs")]
    pub epochs: usize,
    #[serde(default = "d_batch")]
    pub batch: usize,
    #[serde(default = "d_lr")]
    pub lr: f64,
}

fn d_matches() -> usize {
    4
}
fn d_hidden() -> usize {
    64
}
fn d_epochs() -> usize {
    30
}
fn d_batch() -> usize {
    64
}
fn d_lr() -> f64 {
    3e-3
}

/// A previously-distilled net. Everything `PolicyNet::load_bytes` +
/// `infer_logits` need to run it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrevNet {
    pub weights: Vec<u8>,
    pub in_dim: usize,
    pub out_dim: usize,
    pub hidden: usize,
    pub norm: BotNorm,
}

impl From<&Distilled> for PrevNet {
    fn from(d: &Distilled) -> Self {
        PrevNet {
            weights: d.weights.clone(),
            in_dim: d.in_dim,
            out_dim: d.out_dim,
            hidden: d.hidden,
            norm: d.norm.clone(),
        }
    }
}

/// Self-play wiring for [`DistillSpec::selfplay`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelfPlay {
    /// Puppet-patched program source, its loop must poll
    /// `game::bot_take` for puppeted sides.
    pub src: String,
    /// Mirrored spec the foe net reads (foe-perspective feature
    /// paths); its `actions` are unused, picks come from `plays`.
    pub foe: MctsSpec,
    /// Alphabet index → the `[h, x, y]` triple `game::bot_take`
    /// hands the program; None = pass this tick.
    pub plays: Vec<Option<[f64; 3]>>,
    /// Puppeted side id.
    pub side: f64,
    /// Previous-generation net, the teacher's prior AND the foe's
    /// brain. None = the puppet idles (bootstrap with `selfplay:
    /// None` for the scripted opponent instead).
    pub gen: Option<PrevNet>,
}

/// Train-time standardization. The net is tiny, so hp-scale inputs
/// (tower hp ~13k beside elixir ~10) and score-scale targets would
/// swamp it otherwise. Serialize alongside the weights.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotNorm {
    pub x_mean: Vec<f32>,
    pub x_std: Vec<f32>,
    pub v_mean: f32,
    pub v_std: f32,
}

pub struct Distilled {
    /// Binbytes record of the inference module (`PolicyNet::load_bytes`).
    pub weights: Vec<u8>,
    pub in_dim: usize,
    pub out_dim: usize,
    pub hidden: usize,
    /// Standardization the inference path must apply (`infer_logits`).
    pub norm: BotNorm,
    /// Mean loss per epoch.
    pub losses: Vec<f64>,
    /// States the teacher committed to (for held-out metrics).
    pub samples: usize,
}

/// Collect `matches` teacher games then fit `DistillSpec`. Targets:
/// `π′` (soft cross-entropy) and the committed action's completed Q
/// (MSE). The improved-policy tensor the benchmark distills.
pub fn distill(src: &str, spec: &DistillSpec) -> Result<Distilled, String> {
    let na = if spec.mcts.actions.is_empty() {
        crate::explore::default_actions().len()
    } else {
        spec.mcts.actions.len()
    };
    let f_dim = spec.mcts.features.len();
    if f_dim == 0 {
        return Err("bot: spec.mcts.features is empty — no inputs".into());
    }
    let mut xs: Vec<Vec<f32>> = Vec::new();
    let mut pis: Vec<Vec<f32>> = Vec::new();
    let mut vs: Vec<f32> = Vec::new();
    for i in 0..spec.matches {
        let mut s = spec.mcts.clone();
        s.seed = spec.mcts.seed.wrapping_add(i as u64);
        let p = match &spec.selfplay {
            None => mcts::play(src, &s)?,
            Some(sp) => {
                let device = infer_device();
                // The previous generation is both brains at once:
                // the teacher's learned prior and the puppeted foe.
                let net = sp
                    .gen
                    .as_ref()
                    .map(|g| {
                        PolicyNet::load_bytes(&device, &g.weights, g.in_dim, g.out_dim, g.hidden)
                    })
                    .transpose()?;
                let pick: Box<dyn FnMut(&mut Game) -> Option<[f64; 3]>> = {
                    let net = net.clone();
                    let device = device.clone();
                    let foe = sp.foe.clone();
                    let plays = sp.plays.clone();
                    let nm = sp.gen.as_ref().map(|g| g.norm.clone());
                    Box::new(move |g: &mut Game| -> Option<[f64; 3]> {
                        let (n, nm) = net.as_ref().zip(nm.as_ref())?;
                        let x = mcts::eval_features(g, &foe);
                        let logits = n.infer_logits(&device, &x, nm);
                        let a = logits
                            .iter()
                            .enumerate()
                            .max_by(|a, b| a.1.total_cmp(b.1))
                            .map(|(i, _)| i)?;
                        plays.get(a).copied().flatten()
                    })
                };
                let prior: Option<Box<dyn FnMut(&mut Game) -> Vec<f64>>> = net.as_ref().map(|n| {
                    let n = n.clone();
                    let nm = sp.gen.as_ref().unwrap().norm.clone();
                    let s2 = s.clone();
                    let dev = device.clone();
                    Box::new(move |g: &mut Game| -> Vec<f64> {
                        let x = mcts::eval_features(g, &s2);
                        n.infer_logits(&dev, &x, &nm)
                    }) as Box<dyn FnMut(&mut Game) -> Vec<f64>>
                });
                mcts::play_self(&sp.src, &s, prior, sp.side, pick)?
            }
        };
        for m in &p.moves {
            if m.x.len() != f_dim {
                continue;
            }
            xs.push(m.x.iter().map(|&v| v as f32).collect());
            pis.push(m.pi.iter().map(|&v| v as f32).collect());
            vs.push(m.q.get(m.action).copied().unwrap_or(0.0) as f32);
        }
    }
    if xs.is_empty() {
        return Err("bot: teacher produced no samples".into());
    }

    // Standardize features and value targets, tiny nets can't span
    // 1e4-dynamic-range inputs. Policy targets need no scaling.
    let n0 = xs.len();
    let mut x_mean = vec![0f32; f_dim];
    for x in &xs {
        for (i, &v) in x.iter().enumerate() {
            x_mean[i] += v;
        }
    }
    for m in &mut x_mean {
        *m /= n0 as f32;
    }
    let mut x_std = vec![0f32; f_dim];
    for x in &xs {
        for (i, &v) in x.iter().enumerate() {
            x_std[i] += (v - x_mean[i]).powi(2);
        }
    }
    for s in &mut x_std {
        *s = (*s / n0 as f32).sqrt().max(1e-3);
    }
    let v_mean = vs.iter().sum::<f32>() / n0 as f32;
    let v_std = (vs.iter().map(|v| (v - v_mean).powi(2)).sum::<f32>() / n0 as f32)
        .sqrt()
        .max(1e-3);
    let norm = BotNorm {
        x_mean,
        x_std,
        v_mean,
        v_std,
    };
    for x in &mut xs {
        for (i, v) in x.iter_mut().enumerate() {
            *v = (*v - norm.x_mean[i]) / norm.x_std[i];
        }
    }
    for v in &mut vs {
        *v = (*v - norm.v_mean) / norm.v_std;
    }

    let device = infer_device().autodiff();
    let mut net = PolicyNet::init(&device, f_dim, na, spec.hidden);
    let mut opt = AdamConfig::new().init();
    let mut rng_state = spec.mcts.seed ^ 0xB07;
    let mut losses = Vec::new();
    let n = xs.len();

    for _ in 0..spec.epochs {
        // Fisher–Yates with the crate-local rng (xorshift).
        let mut order: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            rng_state ^= rng_state << 13;
            rng_state ^= rng_state >> 7;
            rng_state ^= rng_state << 17;
            order.swap(i, (rng_state as usize) % (i + 1));
        }
        let mut ep_sum = 0.0f64;
        let mut ep_n = 0usize;
        for chunk in order.chunks(spec.batch.max(1)) {
            let bx: Vec<f32> = chunk.iter().flat_map(|&i| xs[i].iter().copied()).collect();
            let bt: Vec<f32> = chunk.iter().flat_map(|&i| pis[i].iter().copied()).collect();
            let bv: Vec<f32> = chunk.iter().map(|&i| vs[i]).collect();
            let m = chunk.len();
            let xb = Tensor::<2>::from_data(TensorData::new(bx, [m, f_dim]), &device);
            let tb = Tensor::<2>::from_data(TensorData::new(bt, [m, na]), &device);
            let vb = Tensor::<2>::from_data(TensorData::new(bv, [m, 1]), &device);
            let (logits, v) = net.forward(xb);
            // Soft cross-entropy to π′ + MSE to completedQ.
            let logp = activation::log_softmax(logits, 1);
            let ce = -(tb * logp).sum_dim(1).mean();
            let mse = (v - vb).powf_scalar(2.0).mean();
            let loss = ce + mse * 0.5;
            ep_sum += loss.clone().into_scalar::<f32>() as f64;
            ep_n += 1;
            let grads = GradientsParams::from_grads(loss.backward(), &net);
            net = opt.step(spec.lr, net, grads);
        }
        losses.push(ep_sum / ep_n.max(1) as f64);
    }

    let weights = net
        .valid()
        .into_record()
        .into_bytes()
        .map_err(|e| format!("bot: record: {e}"))?
        .to_vec();
    Ok(Distilled {
        weights,
        in_dim: f_dim,
        out_dim: na,
        hidden: spec.hidden,
        norm,
        losses,
        samples: n,
    })
}
