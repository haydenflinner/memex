//! Gumbel MCTS over `use game` pages. The deterministic sim is the
//! dynamics model, `Game::sample` score paths are the value, and the
//! action alphabet is `explore`'s `Action` (held keys + instant events,
//! so "press 1 then click tile (x,y)" is one move).
//!
//! A port of the policy-improvement half of
//! `haydenflinner/gumbel-mcts-benchmark`'s `gumbel_dense.py` to a
//! single-agent deterministic environment: root candidates are the
//! top-k of `logits + g`, the sim budget is halved over ⌈log2 k⌉
//! phases by `logits + g + σ(completedQ)`, interior nodes pick by the
//! deterministic π′ rule `π′(a) − N(a)/(1 + ΣN)`, and a leaf's value is
//! the weighted `score` of its state, or of a short rollout's end
//! state when `rollout` moves remain. Everything interior is pointer
//! chasing: a sim only pays sim time when it expands a leaf or rolls
//! out, so `sims` bounds frames, not tree walks.
//!
//! The output is a distillation target, not just a move: per committed
//! move we keep the improved policy `softmax(logits + σ(completedQ))`
//! and the completed Qs, which is what a small learned prior distills
//! from (the same tensor the benchmark reports winning with).
//!
//! No environment model of the opponent is needed. A built-in AI runs
//! inside `tick`, so it's just part of the dynamics. Imperfect
//! information (a hidden hand) enters only through which `score`/state
//! paths the spec exposes; belief features are extra sample paths, not
//! extra machinery here.

use crate::explore::{frames_of, segment, Action};
use crate::game::Game;
use crate::game::GameSnap;
use crate::game::Secs;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MctsSpec {
    /// Move alphabet; empty → [`crate::explore::default_actions`].
    #[serde(default)]
    pub actions: Vec<Action>,
    /// Frames each action is held.
    #[serde(default = "d_hold")]
    pub hold: u32,
    /// Frame `dt` every simulated step runs at: a number is seconds,
    /// a `"<n><unit>"` string (`"16.7ms"`) parses through
    /// [`crate::game::dur_secs`]. Default `1/60`; set it to the game's
    /// own fixed tick or the search optimizes a different physics
    /// regime than the page runs.
    #[serde(
        default = "d_dt",
        deserialize_with = "crate::game::de_dur",
        serialize_with = "crate::game::se_dur"
    )]
    pub dt: Secs,
    /// Simulations per committed move.
    #[serde(default = "d_sims")]
    pub sims: usize,
    /// Root candidates kept by Gumbel-top-k (power of two behaves best;
    /// capped at the alphabet size).
    #[serde(default = "d_topk")]
    pub top_k: usize,
    /// Committed moves before giving up on the terminal paths.
    #[serde(default = "d_moves")]
    pub moves: usize,
    /// Rollout moves at each expanded leaf before scoring; 0 scores the
    /// leaf directly (a learned value's job later).
    #[serde(default)]
    pub rollout: u32,
    /// `σ(completedQ)` scale: `(c_visit + max_child_n) * c_scale`
    /// (benchmark defaults 50 / 1.0).
    #[serde(default = "d_cvisit")]
    pub c_visit: f64,
    #[serde(default = "d_cscale")]
    pub c_scale: f64,
    #[serde(default)]
    pub seed: u64,
    /// Weighted `Game::sample` paths, the value of a state.
    #[serde(default)]
    pub score: Vec<(f64, String)>,
    /// `Game::sample` paths ending a rollout when any reads > 0.
    #[serde(default)]
    pub terminal: Vec<String>,
    /// `Game::sample` paths sampled at each committed move and stored
    /// on `Move::x`, the feature vector a distilled policy is trained
    /// on. PUBLIC information only: picking paths that read hidden
    /// state (an opponent's undealt hand) trains an oracle that can't
    /// exist at play time. `belief:`-prefixed entries are pseudo-paths
    /// evaluated from the play log instead, see [`BeliefSpec`].
    #[serde(default)]
    pub features: Vec<String>,
    /// Deck-watch + card-cycle config enabling `belief:` feature
    /// channels. None = no tracking (play log stays empty).
    #[serde(default)]
    pub belief: Option<BeliefSpec>,
}

/// Imperfect-information tracking: which deck containers to diff for
/// plays (`watch`, element index = side), and the card-cycle model
/// `belief:` channels evaluate (`hand`/`deck`, a played card returns
/// to hand after `hand` more of that side's plays). `foe` is the side
/// the belief paths describe when they don't name one.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BeliefSpec {
    /// `Game::deck_watch` paths, per-side draw-queue containers
    /// whose first `hand` elements are the hand (e.g. `["w.decks"]`).
    #[serde(default)]
    pub watch: Vec<String>,
    /// Side the `belief:` channels describe by default.
    #[serde(default = "d_foe")]
    pub foe: f64,
    /// Hand size: a played card is unplayable until `hand` more of that
    /// side's plays have gone by.
    #[serde(default = "d_hand")]
    pub hand: usize,
    /// Deck size: for an unseen card the chance it's already in hand
    /// is `(hand + plays)/deck`, by `deck - hand` plays every card
    /// has rotated through.
    #[serde(default = "d_deck")]
    pub deck: usize,
}

fn d_foe() -> f64 {
    1.0
}
fn d_hand() -> usize {
    4
}
fn d_deck() -> usize {
    8
}

fn d_hold() -> u32 {
    30
}
fn d_dt() -> Secs {
    Secs(1.0 / 60.0)
}
fn d_sims() -> usize {
    64
}
fn d_topk() -> usize {
    16
}
fn d_moves() -> usize {
    200
}
fn d_cvisit() -> f64 {
    50.0
}
fn d_cscale() -> f64 {
    1.0
}

impl Default for MctsSpec {
    fn default() -> Self {
        MctsSpec {
            actions: Vec::new(),
            hold: d_hold(),
            dt: d_dt(),
            sims: d_sims(),
            top_k: d_topk(),
            moves: d_moves(),
            rollout: 0,
            c_visit: d_cvisit(),
            c_scale: d_cscale(),
            seed: 0,
            score: Vec::new(),
            terminal: Vec::new(),
            features: Vec::new(),
            belief: None,
        }
    }
}

/// Evaluate one `spec.features` entry against `g`: `belief:` paths
/// derive from the play log (`g.plays`), everything else is a
/// [`Game::sample`] path. Shared by the move loop, rollouts, and
/// learned-prior closures so the distilled net sees the same vector
/// every caller computes.
pub fn eval_features(g: &mut Game, spec: &MctsSpec) -> Vec<f64> {
    spec.features
        .iter()
        .map(|p| {
            if let Some(v) = belief_value(p, &g.plays, spec) {
                v
            } else {
                g.sample(std::slice::from_ref(p))[0].unwrap_or(0.0)
            }
        })
        .collect()
}

/// `belief:<channel>:<side>:<card>` or `belief:plays:<side>`. Values
/// from the observed play log, never hidden state.
///
/// - `seen`. Times this side was observed playing `card`.
/// - `since`, this side's plays since `card`'s last play, /deck,
///   clamped to 1 (never played reads 1).
/// - `avail`. Card-cycle estimate that `card` sits in that side's
///   hand right now: seen cards return `hand` plays after their last
///   play; unseen cards are `min(1, (hand + plays)/deck)`, after
///   `deck - hand` plays every card has rotated through, so anything
///   still unseen is certainly being held.
/// - `plays`, that side's total observed plays, /deck.
fn belief_value(path: &str, plays: &[(f64, f64)], spec: &MctsSpec) -> Option<f64> {
    let p = path.strip_prefix("belief:")?;
    let segs: Vec<&str> = p.split(':').collect();
    let (hand, deck) = spec
        .belief
        .as_ref()
        .map(|b| (b.hand as f64, b.deck as f64))
        .unwrap_or((4.0, 8.0));
    let parse = |s: &str| s.parse::<f64>().ok();
    match segs.as_slice() {
        [ch, s] if *ch == "plays" => {
            let side = parse(s)?;
            let n = plays.iter().filter(|(sd, _)| *sd == side).count();
            Some(n as f64 / deck)
        }
        [ch, s, c] => {
            let side = parse(s)?;
            let card = parse(c)?;
            let seen_in: Vec<f64> = plays
                .iter()
                .filter(|(sd, _)| *sd == side)
                .map(|(_, cd)| *cd)
                .collect();
            let seen = seen_in.iter().filter(|&&cd| cd == card).count() as f64;
            let since = seen_in
                .iter()
                .rposition(|&cd| cd == card)
                .map(|i| seen_in.len() - 1 - i);
            match *ch {
                "seen" => Some(seen),
                "since" => Some(since.map(|s| s as f64 / deck).unwrap_or(1.0).min(1.0)),
                "avail" => Some(match since {
                    Some(s) if s as f64 >= hand => 1.0,
                    Some(_) => 0.0,
                    None => ((hand + seen_in.len() as f64) / deck).min(1.0),
                }),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Search stats for one committed move. The distillation targets.
#[derive(Debug, Clone, Serialize)]
pub struct Move {
    /// Action committed.
    pub action: usize,
    /// Feature vector at this move's root state, `spec.features`
    /// sampled before the search (missing paths are 0). Empty when the
    /// spec has no `features`.
    pub x: Vec<f64>,
    /// Improved policy `softmax(logits + σ(completedQ))` over the whole
    /// alphabet (0 outside the surviving candidates).
    pub pi: Vec<f64>,
    /// Completed Q per action (v_mix where unvisited).
    pub q: Vec<f64>,
    /// Root visits per action.
    pub visits: Vec<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Played {
    /// Committed action indices.
    pub tape: Vec<usize>,
    /// Per-move distillation targets.
    pub moves: Vec<Move>,
    /// Per-frame `gameFrame` input JSON for replay.
    pub frames: Vec<String>,
    /// Score at the final state.
    pub score: f64,
    /// A terminal path read > 0 (or the page quit).
    pub over: bool,
    /// Leaf expansions across all moves (the real sim cost).
    pub expanded: usize,
    /// First runtime error, if the tape died.
    pub error: Option<String>,
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    /// [0,1), for Gumbel noise.
    fn f(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Standard Gumbel.
    fn gumbel(&mut self) -> f64 {
        let u = self.f().clamp(1e-12, 1.0 - 1e-12);
        -(-u.ln()).ln()
    }
}

/// The `score`/`terminal` channel pack. One `sample` call per state.
struct Scorer {
    paths: Vec<String>,
    weights: Vec<f64>,
    terminal: Vec<String>,
}

impl Scorer {
    fn new(spec: &MctsSpec) -> Self {
        Scorer {
            paths: spec.score.iter().map(|(_, p)| p.clone()).collect(),
            weights: spec.score.iter().map(|(w, _)| *w).collect(),
            terminal: spec.terminal.clone(),
        }
    }
    /// Weighted sum of the score paths; missing paths count 0.
    fn eval(&self, g: &mut Game) -> f64 {
        g.sample(&self.paths)
            .iter()
            .zip(&self.weights)
            .map(|(v, w)| v.unwrap_or(0.0) * w)
            .sum()
    }
    /// `game.finished` or any terminal path > 0.
    fn over(&self, g: &mut Game) -> bool {
        g.finished
            || g.sample(&self.terminal)
                .iter()
                .any(|v| v.unwrap_or(0.0) > 0.0)
    }
}

/// One tree node. Single-agent values: `w` accumulates our score.
/// `snap` is `None` on terminal leaves. Nothing descends out of them.
struct Node {
    snap: Option<GameSnap>,
    /// Action that produced this node (the held-keys context for its
    /// children's segments); `usize::MAX` at the root.
    action: usize,
    kids: Vec<i32>,
    n: u32,
    w: f64,
    /// Score at this state when terminal (the backed-up leaf value).
    term_v: f64,
    terminal: bool,
    /// Learned-prior log-probs over actions, sampled at expansion;
    /// empty = uniform (no prior fn).
    log_prior: Vec<f32>,
}

/// `σ(completedQ)`. Softmax scale on normalized Qs.
fn sigma(spec: &MctsSpec, max_child_n: u32) -> f64 {
    (spec.c_visit + max_child_n as f64) * spec.c_scale
}

/// Log-softmax over logits; empty input stays empty.
fn log_softmax(v: &[f64]) -> Vec<f64> {
    if v.is_empty() {
        return Vec::new();
    }
    let max = v.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let z: f64 = v.iter().map(|x| (x - max).exp()).sum();
    v.iter().map(|x| x - max - z.ln()).collect()
}

/// Per-action prior log-prob for `node`; uniform when no learned
/// prior was sampled.
fn node_logp(n: &Node, a: usize, na: usize) -> f64 {
    if n.log_prior.is_empty() {
        -(na as f64).ln()
    } else {
        n.log_prior[a] as f64
    }
}

/// `logits + σ(completedQ)` per candidate. The score sequential
/// halving ranks by and the improved policy normalizes. `logp` is the
/// root's prior log-probs (uniform when no learned prior is wired).
fn candidate_scores(
    spec: &MctsSpec,
    tree: &[Node],
    v_root: f64,
    cands: &[usize],
    gumbel: &[f64],
    logp: &[f64],
    na: usize,
) -> (Vec<f64>, Vec<f64>) {
    let root = &tree[0];
    // completedQ: child mean where visited, else the prior-weighted
    // mix of v_root and the visited children's means (Eq. 33).
    let mut q = vec![0.0; na];
    let mut sum_n = 0.0;
    let mut sum_wq = 0.0;
    let mut sum_pi = 0.0;
    let mut max_n = 0u32;
    for (a, &k) in root.kids.iter().enumerate() {
        if k >= 0 && tree[k as usize].n > 0 {
            let c = &tree[k as usize];
            let qc = c.w / c.n as f64;
            max_n = max_n.max(c.n);
            sum_n += c.n as f64;
            let pi = node_logp(root, a, na).exp();
            sum_wq += pi * qc;
            sum_pi += pi;
            q[a] = qc;
        }
    }
    let v_mix = if sum_pi > 1e-10 && sum_n > 0.0 {
        (v_root + (sum_n / sum_pi) * sum_wq) / (1.0 + sum_n)
    } else {
        v_root
    };
    let mut q_min = v_mix;
    let mut q_max = v_mix;
    for &a in cands {
        if q[a] == 0.0 {
            q[a] = v_mix;
        }
        q_min = q_min.min(q[a]);
        q_max = q_max.max(q[a]);
    }
    let range = (q_max - q_min).max(1e-6);
    let s = sigma(spec, max_n);
    let scores = cands
        .iter()
        .map(|&a| logp[a] + gumbel[a] + s * (q[a] - q_min) / range)
        .collect();
    (
        scores,
        q.iter()
            .map(|&x| if x == 0.0 { v_mix } else { x })
            .collect(),
    )
}

/// Deterministic interior selection (Eq. 14): π′ over `logit + σ(q̂)`,
/// then `argmax π′(a) − N(a)/(1 + ΣN)`.
fn select(tree: &[Node], spec: &MctsSpec, node: usize, na: usize) -> usize {
    let n = &tree[node];
    let v_node = if n.n > 0 { n.w / n.n as f64 } else { 0.0 };
    let mut q = vec![v_node; na];
    let mut max_n = 0u32;
    let mut sum_n = 0f64;
    for (a, &k) in n.kids.iter().enumerate() {
        if k >= 0 {
            let c = &tree[k as usize];
            sum_n += c.n as f64;
            max_n = max_n.max(c.n);
            if c.n > 0 {
                q[a] = c.w / c.n as f64;
            }
        }
    }
    let (q_min, q_max) = q
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &x| {
            (lo.min(x), hi.max(x))
        });
    let range = (q_max - q_min).max(1e-6);
    let s = sigma(spec, max_n);
    let denom = 1.0 + sum_n;
    let mut best = f64::NEG_INFINITY;
    let mut arg = 0;
    for a in 0..na {
        let pi = (node_logp(n, a, na) + s * (q[a] - q_min) / range).exp();
        let n_a = if n.kids[a] >= 0 {
            tree[n.kids[a] as usize].n
        } else {
            0
        };
        let score = pi - n_a as f64 / denom;
        if score > best {
            best = score;
            arg = a;
        }
    }
    arg
}

struct Mcts<'a> {
    spec: &'a MctsSpec,
    actions: Vec<Action>,
    scorer: Scorer,
    game: Game,
    rng: Rng,
    /// Learned-prior logits for the current state (see `play_with`).
    prior: Option<Box<dyn FnMut(&mut Game) -> Vec<f64> + 'a>>,
    /// Self-play opponent: `(side, pick)`, while stepping segments
    /// (live commits and simulations alike), refill `side`'s
    /// `game::bot_take` queue when it's drained. `pick` returns the
    /// `[h, x, y]` play or None to pass. The same closure supplies
    /// the live foe move and the sim-time opponent model, so the
    /// forward model's opponent IS the real one.
    opp: Option<(f64, Box<dyn FnMut(&mut Game) -> Option<[f64; 3]> + 'a>)>,
    expanded: usize,
    error: Option<String>,
}

impl<'a> Mcts<'a> {
    /// Play one action's frames. Terminal is checked at segment
    /// granularity, a `sample` walk costs a full locals inspect, far
    /// more than a frame step, and a mid-segment terminal only
    /// truncates the tail of a move nobody will reuse anyway.
    fn run_segment(&mut self, prev: Option<usize>, a: usize) -> bool {
        if let Some((side, pick)) = &mut self.opp {
            if self.game.bot_idle(*side as i64) {
                if let Some(p) = (pick)(&mut self.game) {
                    self.game.queue_bot(*side as i64, p);
                }
            }
        }
        for (i, e) in segment(&self.actions, prev, a, self.spec.hold, self.spec.dt) {
            if self.game.finished {
                return true;
            }
            if let Err(e2) = self.game.feed_and_frame(i, e) {
                self.error = Some(e2);
                return true;
            }
            self.game.observe();
        }
        self.scorer.over(&mut self.game)
    }

    /// Score from the leaf's state: direct eval, or after `rollout`
    /// random moves.
    fn leaf_value(&mut self, leaf: &Node) -> f64 {
        if leaf.terminal {
            return leaf.term_v;
        }
        let v = if self.spec.rollout == 0 {
            self.scorer.eval(&mut self.game)
        } else {
            let mut prev = if leaf.action == usize::MAX {
                None
            } else {
                Some(leaf.action)
            };
            for _ in 0..self.spec.rollout {
                let a = self.rng.below(self.actions.len());
                if self.run_segment(prev, a) {
                    break;
                }
                prev = Some(a);
            }
            self.scorer.eval(&mut self.game)
        };
        v
    }

    /// One simulation from the root: forced first move `forced`, then
    /// Eq.-14 selection until an unexpanded edge or terminal; the new
    /// leaf's value backs up the path.
    fn simulate(&mut self, tree: &mut Vec<Node>, forced: usize, last: Option<usize>) {
        let mut path = vec![0usize];
        let mut node = 0usize;
        let mut a = forced;
        let v = loop {
            let kid = tree[node].kids[a];
            if kid < 0 {
                // Expand edge `a` out of `node`: restore its state and
                // play the segment for real.
                if let Some(snap) = &tree[node].snap {
                    self.game.restore(snap).ok();
                }
                let prev = if node == 0 {
                    last
                } else {
                    Some(tree[node].action)
                };
                let term = self.run_segment(prev, a);
                let ni = tree.len();
                let mut leaf = Node {
                    snap: None,
                    action: a,
                    kids: vec![-1; self.actions.len()],
                    n: 0,
                    w: 0.0,
                    term_v: 0.0,
                    terminal: term,
                    log_prior: Vec::new(),
                };
                if term {
                    leaf.term_v = self.scorer.eval(&mut self.game);
                } else {
                    leaf.log_prior = self
                        .prior
                        .as_deref_mut()
                        .map(|f| log_softmax(&f(&mut self.game)))
                        .unwrap_or_default()
                        .iter()
                        .map(|&x| x as f32)
                        .collect();
                    leaf.snap = self.game.snapshot().ok();
                }
                tree[node].kids[a] = ni as i32;
                let v = self.leaf_value(&leaf);
                tree.push(leaf);
                path.push(ni);
                self.expanded += 1;
                break v;
            }
            node = kid as usize;
            path.push(node);
            if tree[node].terminal {
                break tree[node].term_v;
            }
            a = select(tree, self.spec, node, self.actions.len());
        };
        for &i in &path {
            tree[i].n += 1;
            tree[i].w += v;
        }
    }
}

/// Play `src` move-by-move under Gumbel MCTS until a terminal path
/// fires or `moves` run out.
pub fn play(src: &str, spec: &MctsSpec) -> Result<Played, String> {
    play_with(src, spec, None)
}

/// `play` with an optional learned prior: called once per committed
/// move (root logits) and once per leaf expansion (interior logits),
/// returning raw logits over `actions.len()`. Policy logits go through
/// `log_softmax`; Gumbel-top-k, halving and Eq.-14 selection all see
/// them through `logp` unchanged.
pub fn play_with<'a>(
    src: &str,
    spec: &'a MctsSpec,
    prior: Option<Box<dyn FnMut(&mut Game) -> Vec<f64> + 'a>>,
) -> Result<Played, String> {
    play_inner(src, spec, prior, None)
}

/// `play_with` against a puppeted self-play opponent: `src` must be a
/// patched program whose loop polls `game::bot_take`, `opp_side` is
/// marked a bot puppet and `opp_pick` refills its queue (returns the
/// `[h, x, y]` play, None to pass). The same closure feeds live foe
/// moves and the sim-time opponent model.
pub fn play_self<'a>(
    src: &str,
    spec: &'a MctsSpec,
    prior: Option<Box<dyn FnMut(&mut Game) -> Vec<f64> + 'a>>,
    opp_side: f64,
    opp_pick: Box<dyn FnMut(&mut Game) -> Option<[f64; 3]> + 'a>,
) -> Result<Played, String> {
    play_inner(src, spec, prior, Some((opp_side, opp_pick)))
}

fn play_inner<'a>(
    src: &str,
    spec: &'a MctsSpec,
    prior: Option<Box<dyn FnMut(&mut Game) -> Vec<f64> + 'a>>,
    opp: Option<(f64, Box<dyn FnMut(&mut Game) -> Option<[f64; 3]> + 'a>)>,
) -> Result<Played, String> {
    let actions = if spec.actions.is_empty() {
        crate::explore::default_actions()
    } else {
        spec.actions.clone()
    };
    let na = actions.len();
    let mut m = Mcts {
        spec,
        actions,
        scorer: Scorer::new(spec),
        game: Game::compile(src)?,
        rng: Rng::new(spec.seed),
        prior,
        opp,
        expanded: 0,
        error: None,
    };
    if let Some(b) = &spec.belief {
        m.game.deck_watch = b.watch.clone();
        m.game.play_hand = b.hand;
    }
    if let Some((s, _)) = &m.opp {
        m.game.set_bot_puppet(*s as i64, true);
    }
    m.game.set_rng_seed(spec.seed);
    // The root state: step the game once so `init` has run and `w` is
    // live for the first eval.
    m.game
        .feed_and_frame(Default::default(), Vec::new())
        .map_err(|e| e.to_string())?;
    m.game.observe();
    let mut last: Option<usize> = None;
    let mut tape = Vec::new();
    let mut moves = Vec::new();
    let k_cap = spec.top_k.max(1).min(na);

    while !m.scorer.over(&mut m.game) && tape.len() < spec.moves {
        // Distillation input: public features at the decision state,
        // plus the root's prior logits when a learned prior is wired.
        let x = eval_features(&mut m.game, spec);
        let root_logp = m
            .prior
            .as_deref_mut()
            .map(|f| log_softmax(&f(&mut m.game)))
            .unwrap_or_else(|| vec![-(na as f64).ln(); na]);
        let mut tree = vec![Node {
            snap: Some(m.game.snapshot()?),
            action: usize::MAX,
            kids: vec![-1; na],
            n: 0,
            w: 0.0,
            term_v: 0.0,
            terminal: false,
            log_prior: root_logp.iter().map(|&v| v as f32).collect(),
        }];
        let gumbel: Vec<f64> = (0..na).map(|_| m.rng.gumbel()).collect();
        let v_root = m.scorer.eval(&mut m.game);
        // Gumbel top-k candidates ranked by logit + g.
        let mut ranked: Vec<usize> = (0..na).collect();
        ranked.sort_by(|&a, &b| (root_logp[b] + gumbel[b]).total_cmp(&(root_logp[a] + gumbel[a])));
        let mut cands: Vec<usize> = ranked[..k_cap].to_vec();
        let phases = (usize::BITS - cands.len().max(2).leading_zeros()) as usize; // ⌈log2 k⌉
        for phase in 0..phases {
            if cands.len() <= 1 {
                break;
            }
            let left = phases - phase;
            let per = (spec.sims / (left * cands.len())).max(1);
            for &c in &cands {
                for _ in 0..per {
                    m.simulate(&mut tree, c, last);
                    if m.error.is_some() {
                        break;
                    }
                }
            }
            if m.error.is_some() {
                break;
            }
            let (scores, _) =
                candidate_scores(spec, &tree, v_root, &cands, &gumbel, &root_logp, na);
            let mut ord: Vec<usize> = (0..cands.len()).collect();
            ord.sort_by(|&i, &j| scores[j].total_cmp(&scores[i]));
            cands = ord[..(cands.len() / 2).max(1)]
                .iter()
                .map(|&i| cands[i])
                .collect();
        }
        if let Some(e) = &m.error {
            return Ok(Played {
                frames: frames_of(&m.actions, &tape, spec.hold, spec.dt),
                score: m.scorer.eval(&mut m.game),
                over: m.scorer.over(&mut m.game),
                expanded: m.expanded,
                error: Some(e.clone()),
                tape,
                moves,
            });
        }
        // Commit: best surviving candidate by the halving score; π′ and
        // completedQ go out as this move's distillation targets.
        let (scores, q) = candidate_scores(spec, &tree, v_root, &cands, &gumbel, &root_logp, na);
        let best_i = scores
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap_or(0);
        let a = cands[best_i];
        let max = scores.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let denom: f64 = scores.iter().map(|x| (x - max).exp()).sum();
        let mut pi = vec![0.0; na];
        for (i, &c) in cands.iter().enumerate() {
            pi[c] = (scores[i] - max).exp() / denom;
        }
        let root = &tree[0];
        let visits: Vec<u32> = root
            .kids
            .iter()
            .map(|&k| if k >= 0 { tree[k as usize].n } else { 0 })
            .collect();
        moves.push(Move {
            action: a,
            x,
            pi,
            q,
            visits,
        });
        tape.push(a);
        m.game.restore(tree[0].snap.as_ref().unwrap())?;
        m.run_segment(last, a);
        last = Some(a);
    }

    Ok(Played {
        frames: frames_of(&m.actions, &tape, spec.hold, spec.dt),
        score: m.scorer.eval(&mut m.game),
        over: m.scorer.over(&mut m.game),
        expanded: m.expanded,
        error: m.error,
        tape,
        moves,
    })
}
