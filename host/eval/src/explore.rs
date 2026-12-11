//! Coverage- and bug-directed search over a deterministic [`Game`]'s
//! inputs. The program is [`coverage::instrument`]ed, so every input
//! segment reports which statements, decision outcomes and MC/DC rows
//! it reached plus each comparison leaf's *branch distance* (how far
//! `v > 9.0` was from flipping). Two phases share one snapshot archive:
//!
//! 1. **novelty beam**. Breadth by depth, each node branched over the
//!    action alphabet from its [`GameSnap`]; children ranked by new
//!    coverage items, equal program states (heap hash) merged;
//! 2. **branch-distance best-first** (A\* with a greedy key). For each
//!    still-open outcome (or the requested target) a best-first search
//!    from every archived state, ordered by (branch distance last seen
//!    on the path, approach level plus distance of the current segment,
//!    tape length), until the outcome fires or the budget runs out.
//!
//! [`Strategy::GoExplore`] swaps both phases for Go-Explore (Ecoffet et
//! al. 2019): an archive of *cells* (program states downscaled to a
//! few bins per number) each holding the shortest tape into it;
//! repeatedly pick a rarely-chosen cell, return to it by snapshot, and
//! explore with sticky random actions. It needs no branch structure,
//! so it keeps making spatial progress where branch distance goes flat.
//! `Strategy::Hybrid` is kept only as a spec spelling, it runs
//! Go-Explore.
//!
//! Every new item keeps its witness tape, so a found bug replays as
//! plain `gameFrame` input JSON on the uninstrumented page.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::coverage::{self, CovItem, Hits, Plan};
use crate::fuzz::Watch;
use crate::game::{input_to_json, Ev, Game, GameSnap, Input, Key, Secs};
use crate::DrawPrim;

/// What to hunt beyond "as much coverage as possible".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    /// Execute a statement on this 1-based line.
    Line(usize),
    /// Drive decision `decision` to `value`.
    Outcome { decision: usize, value: bool },
    /// Any runtime fault (panic, failed `assert!`, bad index…).
    Fault,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Strategy {
    /// Novelty beam, then branch-distance best-first per open outcome.
    #[default]
    Directed,
    /// Cell archive + return-and-explore.
    GoExplore,
    /// Accepted spelling for existing `strategy hybrid` specs, the
    /// tape-polish half never won on any measured page, so this just
    /// runs Go-Explore.
    Hybrid,
}

/// One move in the search alphabet. The short form is a bare held-key
/// list (`["arrowup"]`); the object form also fires instant events on
/// the segment's first frame — `{"held": [], "evs": [{"KeyDown":
/// {"key": "1"}}, {"MouseDown": {"x": 520, "y": 600, "button":
/// "left"}}]}` is "select card 1 and click the field" as one move.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Action {
    /// Held-key set, e.g. `["arrowup", "arrowleft"]`.
    Keys(Vec<String>),
    /// Held keys plus instant `Ev`s for the first frame.
    Events {
        #[serde(default)]
        held: Vec<String>,
        #[serde(default)]
        evs: Vec<Ev>,
    },
}

impl Action {
    /// The held-key set either form carries.
    pub fn held(&self) -> &[String] {
        match self {
            Action::Keys(k) => k,
            Action::Events { held, .. } => held,
        }
    }

    /// Instant events for the segment's first frame.
    pub fn evs(&self) -> &[Ev] {
        match self {
            Action::Keys(_) => &[],
            Action::Events { evs, .. } => evs,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Spec {
    /// Held-key sets (or richer actions), one per action; empty →
    /// [`default_actions`].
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
    /// Actions per tape in the beam phase.
    #[serde(default = "d_depth")]
    pub depth: u32,
    #[serde(default = "d_beam")]
    pub beam: usize,
    /// Segment evaluations across both phases.
    #[serde(default = "d_budget")]
    pub budget: usize,
    #[serde(default)]
    pub seed: u64,
    #[serde(default)]
    pub target: Option<Target>,
    #[serde(default)]
    pub strategy: Strategy,
    /// Weighted `Game::sample` paths, a numeric value signal at any
    /// point of a run, e.g. `[[1.0, "w.crowns.0"], [-1.0, "w.crowns.1"],
    /// [0.01, "sum:w.objs.side=Blue.*.hp"]]`. `agg:`/`filter`/`map` path
    /// extensions apply. Empty → coverage only.
    #[serde(default)]
    pub score: Vec<(f64, String)>,
    /// `Game::sample` paths that end a rollout when any reads > 0
    /// (e.g. `w.over`), beyond `game.finished`.
    #[serde(default)]
    pub terminal: Vec<String>,
    /// IJON `cell` paths, semantic Go-Explore features (`w.px`,
    /// `w.py`, `count:w.got`) sampled per archived node and binned into
    /// the cell key alongside the comparison-distance feats. Without
    /// them the cell abstraction is position-blind and the picker
    /// keeps re-entering dead ends that "look the same" to coverage.
    #[serde(default)]
    pub cells: Vec<String>,
    /// Go-Explore progress-reserved pick share (0..1): that fraction of
    /// rollouts picks only from the top decile of cells by their rep's
    /// `*.px` or `count:*` features, the paper's level bias, generic.
    #[serde(default)]
    pub elite: f64,
    /// Observe emitted `DrawPrim`s into a learned rollout policy, a
    /// per-action logistic bandit over hashed (prim kind, offset)
    /// features that learns which inputs grow the archive from a given
    /// scene (a platformer leans into `jump`). Needs `primcap`, so it
    /// keeps prim structs alive under `nodraw`, still no scene walk.
    #[serde(default)]
    pub scene: bool,
    /// Goal-conditioned finishing: `(set-id, x, y)` triples, ids the
    /// game banks through `fuzz::set`, paired with a position in the
    /// `*.px`/`*.py` semantic space (the caller reads them from the
    /// game's own level data, no cheats). Elite picks sometimes launch
    /// at the rep nearest a goal its wallet lacks and steer the rollout
    /// toward it; each launch mints nearer launchpads, so the archive
    /// walks the goal multi-hop instead of waiting for a wander to
    /// assemble the tail. Empty → disabled.
    #[serde(default)]
    pub goals: Vec<(String, f64, f64)>,
    /// `GameIo.nodraw`, search never consumes draw lists; skipping the
    /// scene walk is the cheap half of a frame (draw emitters still run,
    /// so coverage is unaffected).
    #[serde(default)]
    pub nodraw: bool,
}

fn d_hold() -> u32 {
    4
}
fn d_dt() -> Secs {
    Secs(1.0 / 60.0)
}
fn d_depth() -> u32 {
    24
}
fn d_beam() -> usize {
    16
}
fn d_budget() -> usize {
    4000
}

impl Default for Spec {
    fn default() -> Self {
        Spec {
            actions: Vec::new(),
            hold: d_hold(),
            dt: d_dt(),
            depth: d_depth(),
            beam: d_beam(),
            budget: d_budget(),
            seed: 0,
            target: None,
            strategy: Strategy::Directed,
            score: Vec::new(),
            terminal: Vec::new(),
            cells: Vec::new(),
            elite: 0.0,
            scene: false,
            goals: Vec::new(),
            nodraw: false,
        }
    }
}

/// Nothing, each arrow, space, and the diagonals a driving game wants.
pub fn default_actions() -> Vec<Action> {
    let k = |ks: &[&str]| Action::Keys(ks.iter().map(|s| s.to_string()).collect());
    vec![
        k(&[]),
        k(&["arrowup"]),
        k(&["arrowdown"]),
        k(&["arrowleft"]),
        k(&["arrowright"]),
        k(&["arrowup", "arrowleft"]),
        k(&["arrowup", "arrowright"]),
        k(&[" "]),
    ]
}

/// One chunk that tiered up, with the interpreted op count frozen when
/// the body went native.
#[derive(Debug, Clone)]
pub struct TierBody {
    pub body: usize,
    pub name: Option<String>,
    pub source: Option<String>,
    pub chunk_ops: usize,
    pub registers: u16,
    pub shadow_ints: usize,
    pub shadow_floats: usize,
    pub flush_sites: usize,
    pub flush_entries: usize,
    pub frozen_ops: u64,
    pub native_ops: u64,
    pub compile_ms: f64,
    pub submit_ms: f64,
    pub install_ms: f64,
    pub code_bytes: usize,
    pub opt_level: String,
    pub tier: u32,
}

/// The raw tiering evidence a search run leaves behind. `hot_counts` is
/// the VM's per-chunk interpreted-op vector at the end of the run.
#[derive(Debug, Clone)]
pub struct TierSummary {
    pub inert: bool,
    pub compiled: usize,
    pub failed: usize,
    pub compile_ms: f64,
    pub code_bytes: usize,
    pub interpreted_ops_frozen: u64,
    /// Cumulative interpreted ops across every body, including work a
    /// snapshot restore later abandoned.
    pub interpreted_ops: u64,
    /// Cumulative post-tier-up ops across every body, same no-rewind rule.
    pub native_ops: u64,
    /// `interpreted_ops + native_ops`; unlike `Game::steps`, restore does
    /// not rewind it.
    pub total_ops: u64,
    pub requests: u64,
    pub inflight_bodies: usize,
    pub dropped_completions: u64,
    pub backpressure_boundaries: u64,
    pub hot_counts: Vec<u64>,
    pub native_counts: Vec<u64>,
    pub bodies: Vec<TierBody>,
    pub failures: Vec<(usize, String)>,
}

/// A replayable path to something new.
#[derive(Debug, Clone, Serialize)]
pub struct Witness {
    /// What it reached, `stmt L12`, `if L7 → true`, `fault: …`.
    pub item: String,
    /// Action indices.
    pub tape: Vec<usize>,
    /// Per-frame `gameFrame` input JSON, feeds a live session, a
    /// `// tape` cell, or [`replay`].
    pub frames: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Explored {
    /// The target's witness, when one was asked for and found.
    pub found: Option<Witness>,
    /// First path to each item, in discovery order.
    pub witnesses: Vec<Witness>,
    pub faults: Vec<Witness>,
    /// Segment evaluations spent.
    pub expanded: usize,
    /// Distinct program states archived.
    pub states: usize,
    /// Go-Explore archive cells at the end (0 for the directed search).
    #[serde(default)]
    pub cells: usize,
    /// The best-progress state's tape — the champion's run (`None`
    /// when no progress signal exists to rank by).
    #[serde(default)]
    pub best: Option<Witness>,
    pub report: coverage::CovReport,
    #[serde(skip)]
    pub hits: Hits,
    /// Adaptive-tiering evidence for the interpreter lane. `None` when
    /// tiering is off or the backend is wasm.
    #[serde(skip)]
    pub tier: Option<TierSummary>,
}

/// A game-state snapshot the explorer can dedup on and featurize.
/// [`GameSnap`] for the interpreter lane, [`WSnap`](crate::wgame::WSnap)
/// for the wasm lane.
pub trait Snap {
    /// Equal-state hash, two paths to the same program state collapse
    /// to one node.
    fn sig(&self) -> u64;
    /// Every reachable number, for downscaled feature cells.
    fn features(&self) -> Vec<f64>;
}

impl Snap for GameSnap {
    fn sig(&self) -> u64 {
        GameSnap::sig(self)
    }
    fn features(&self) -> Vec<f64> {
        GameSnap::features(self)
    }
}

/// The game backend a [`Search`] rolls out. The interpreter
/// [`Game`] or the wasm lane's [`WasmGame`](crate::wgame::WasmGame).
pub trait Runner {
    type Snap: Snap;
    /// Feed one frame of input + events; returns the frame's draw prims.
    fn feed_and_frame(&mut self, input: Input, events: Vec<Ev>) -> Result<Vec<DrawPrim>, String>;
    fn finished(&self) -> bool;
    fn snapshot(&mut self) -> Result<Self::Snap, String>;
    fn restore(&mut self, snap: &Self::Snap) -> Result<(), String>;
    /// Coverage produced since the last call.
    fn take_hits(&mut self) -> Hits;
    /// `{agg}:{path}` world sampling, `w.px`, `count:w.got`, …
    fn sample(&mut self, paths: &[String]) -> Vec<Option<f64>>;
    fn set_primcap(&mut self, _on: bool) {}
    fn set_nodraw(&mut self, _b: bool) {}
    fn set_rng_seed(&mut self, _seed: u64) {}
    /// The adaptive tiering counters, when this backend is a tiered VM.
    fn tier_report(&self) -> Option<lina::vm::tier::Report> {
        None
    }
}

impl Runner for Game {
    type Snap = GameSnap;
    fn feed_and_frame(&mut self, input: Input, events: Vec<Ev>) -> Result<Vec<DrawPrim>, String> {
        Game::feed_and_frame(self, input, events)
    }
    fn finished(&self) -> bool {
        self.finished
    }
    fn snapshot(&mut self) -> Result<GameSnap, String> {
        Game::snapshot(self)
    }
    fn restore(&mut self, snap: &GameSnap) -> Result<(), String> {
        Game::restore(self, snap)
    }
    fn take_hits(&mut self) -> Hits {
        Game::take_hits(self)
    }
    fn sample(&mut self, paths: &[String]) -> Vec<Option<f64>> {
        Game::sample(self, paths)
    }
    fn set_primcap(&mut self, on: bool) {
        Game::set_primcap(self, on)
    }
    fn set_nodraw(&mut self, b: bool) {
        Game::set_nodraw(self, b)
    }
    fn set_rng_seed(&mut self, seed: u64) {
        Game::set_rng_seed(self, seed)
    }
    fn tier_report(&self) -> Option<lina::vm::tier::Report> {
        self.vm.tier_report()
    }
}

struct Node<S: Snap> {
    snap: S,
    tape: Vec<usize>,
    /// Coverage of the segment that produced this state, its
    /// distances rank it in the A* phase.
    seg: Hits,
    /// Each decision's distances from the last segment on this path
    /// that evaluated it, state persists between evaluations (the
    /// speed the car last crossed the line at), so descendants inherit
    /// their ancestor's standing until they evaluate it again.
    mem: Hits,
    dead: bool,
    /// `spec.cells` paths sampled at archive time, semantic cell
    /// features (`w.px`, `w.py`, `count:w.got`) alongside the
    /// comparison-distance feats, so Go-Explore cells are *spatial*:
    /// a dead-end alcove accumulates visits against itself instead of
    /// aliasing with the frontier.
    sem: Vec<f64>,
    /// Sparse observation (hashed (prim kind, offset-from-node) bits
    /// plus dense `sem` tail dims) when `spec.scene` is on. The
    /// rollout policy reads it as "what's around me".
    phi: Vec<(u32, f64)>,
    /// `Spec.score` at this state (0 without one), the weighted
    /// progress signal: rep dominance and the elite ranker read it as
    /// a third progress axis beside `*.px`/`count:*`.
    score: f64,
    /// New coverage items this node's segment minted, banked
    /// `fuzz::set` values land here, so "which coin" counts as archive
    /// growth even when the cell is already known.
    nov: u32,
    /// Archive index of the node this one expanded from, the
    /// champion's parent chain is the golden path detours launch from.
    parent: usize,
}

/// xorshift64. The explorer's only randomness, seeded from the spec
/// so every run replays.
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
}

/// Slots per feature in a Go-Explore cell.
const CELL_BINS: f64 = 12.0;
const FEATS_SNAP: bool = false;

/// Named numbers a cell is built from, and each name's observed range.
type Feats = Vec<(u64, f64)>;
type Ranges = HashMap<u64, (f64, f64)>;

fn cell_of(f: &Feats, dead: bool, r: &Ranges) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (k, x) in f {
        let (lo, hi) = r[k];
        let w = hi - lo;
        let b = if w < 1e-9 {
            0
        } else {
            (((x - lo) / w) * CELL_BINS).floor().min(CELL_BINS - 1.0) as i8
        };
        (k, b).hash(&mut h);
    }
    dead.hash(&mut h);
    h.finish()
}

/// Widen `r` to cover `f`; true when some range grew by more than a
/// quarter of its width (or a name is new). Time to re-bin.
fn widen(r: &mut Ranges, f: &Feats) -> bool {
    let mut grew = false;
    for &(k, x) in f {
        let e = r.entry(k).or_insert_with(|| {
            grew = true;
            (x, x)
        });
        let w = (e.1 - e.0).max(1e-9);
        if x < e.0 - w / 4.0 || x > e.1 + w / 4.0 {
            grew = true;
        }
        e.0 = e.0.min(x);
        e.1 = e.1.max(x);
    }
    grew
}

struct Search<'a, R: Runner> {
    plan: &'a Plan,
    src: &'a str,
    spec: &'a Spec,
    actions: Vec<Action>,
    game: R,
    archive: Vec<Node<R::Snap>>,
    seen: HashSet<u64>,
    covered: HashSet<CovItem>,
    total: Hits,
    witnesses: Vec<Witness>,
    faults: Vec<Witness>,
    expanded: usize,
    cells: usize,
    /// Archive node with the most banked progress, the champion.
    /// `None` until a progress signal (a `count:` cell or `Spec.score`)
    /// ever reads nonzero.
    best_node: Option<usize>,
    /// FUZZ_WATCH stream (lina/search/watch.html). `None` off.
    watch: Option<Watch>,
    /// Sample paths positions/score come from when watching.
    wpaths: Vec<String>,
    /// Position of the last `expand`'s child, `go_explore` collects
    /// these into the rollout's `commit` trail.
    wpos: Option<(f64, f64)>,
}

/// Dedup key: equal program states only merge when the held keys match
/// too. The next segment's key-down/up diff depends on them.
fn seen_key<S: Snap>(snap: &S, prev: Option<usize>) -> u64 {
    snap.sig() ^ (prev.map_or(0, |a| a as u64 + 1)).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// Inputs for one action held `hold` frames after `prev`: the first
/// frame carries the held-key diff plus the action's own instant events
/// (a positioned click fires `MouseDown` with `game::mouse()` already at
/// its coordinates).
pub fn segment(
    actions: &[Action],
    prev: Option<usize>,
    a: usize,
    hold: u32,
    dt: Secs,
) -> Vec<(Input, Vec<Ev>)> {
    let act = &actions[a];
    let held = act.held();
    let before: &[String] = prev.map_or(&[], |p| actions[p].held());
    let mut evs = Vec::new();
    for k in before.iter().filter(|k| !held.contains(k)) {
        evs.push(Ev::KeyUp {
            key: Key::from_dom(k),
            player: 0,
        });
    }
    for k in held.iter().filter(|k| !before.contains(k)) {
        evs.push(Ev::KeyDown {
            key: Key::from_dom(k),
            player: 0,
        });
    }
    let mut mouse_x = 320.0;
    let mut mouse_y = 240.0;
    for e in act.evs() {
        match e {
            Ev::MouseMove { x, y, .. } | Ev::MouseDown { x, y, .. } | Ev::MouseUp { x, y, .. } => {
                mouse_x = *x;
                mouse_y = *y;
            }
            _ => {}
        }
        evs.push(e.clone());
    }
    (0..hold.max(1))
        .map(|f| {
            (
                Input {
                    held: held.iter().map(|k| Key::from_dom(k)).collect(),
                    mouse_x,
                    mouse_y,
                    dt: dt.0,
                    ..Default::default()
                },
                if f == 0 { evs.clone() } else { Vec::new() },
            )
        })
        .collect()
}

/// A tape's per-frame input JSON.
pub fn frames_of(actions: &[Action], tape: &[usize], hold: u32, dt: Secs) -> Vec<String> {
    let mut out = Vec::new();
    let mut prev = None;
    for &a in tape {
        for (i, e) in segment(actions, prev, a, hold, dt) {
            out.push(input_to_json(&i, &e).to_string());
        }
        prev = Some(a);
    }
    out
}

/// Run a tape on the plain page: `Err` is the fault text.
pub fn replay(
    src: &str,
    actions: &[Action],
    tape: &[usize],
    hold: u32,
    seed: u64,
    dt: Secs,
) -> Result<Game, String> {
    let mut g = Game::compile(src)?;
    g.set_rng_seed(seed);
    let mut prev = None;
    for &a in tape {
        for (i, e) in segment(actions, prev, a, hold, dt) {
            if g.finished {
                return Ok(g);
            }
            g.feed_and_frame(i, e)?;
        }
        prev = Some(a);
    }
    Ok(g)
}

#[derive(PartialEq)]
struct Open((f64, f64, usize), usize);
impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Open {
    // min-heap on (distance, approach, depth), then older node first
    fn cmp(&self, o: &Self) -> Ordering {
        let (a, b) = (self.0, o.0);
        b.0.total_cmp(&a.0)
            .then(b.1.total_cmp(&a.1))
            .then(b.2.cmp(&a.2))
            .then(o.1.cmp(&self.1))
    }
}

impl<'a, R: Runner> Search<'a, R> {
    fn describe(&self, it: &CovItem) -> String {
        let src = self.src;
        let line = |pos: usize| src[..pos.min(src.len())].matches('\n').count() + 1;
        match it {
            CovItem::Point(p) => {
                let pt = &self.plan.points[*p];
                format!("{:?} L{}", pt.kind, line(pt.span.0))
            }
            CovItem::Outcome(d, v) => {
                let dec = &self.plan.decisions[*d];
                format!("{:?} L{} `{}` → {v}", dec.kind, dec.line, dec.text)
            }
            CovItem::Row(d, r) => format!("mcdc L{} {:?}", self.plan.decisions[*d].line, r),
            CovItem::Set(v) => format!("fuzz::set {v}"),
        }
    }

    /// Book one segment's hits under `tape`: first witnesses for new
    /// items, the running total, and the fault if it raised one.
    /// Returns whether it faulted.
    fn record(&mut self, seg: &Hits, tape: &[usize], error: Option<String>) -> bool {
        for it in seg.items() {
            if self.covered.insert(it.clone()) {
                let w = Witness {
                    item: self.describe(&it),
                    frames: frames_of(&self.actions, tape, self.spec.hold, self.spec.dt),
                    tape: tape.to_vec(),
                    error: None,
                };
                if let Some(wt) = &mut self.watch {
                    let row = self.game.sample(&self.wpaths);
                    let (px, py) = wt.pos(&row);
                    wt.emit(serde_json::json!({
                        "t": "find", "kind": "cov", "item": w.item,
                        "px": px, "py": py,
                    }));
                }
                self.witnesses.push(w);
            }
        }
        self.total.merge(seg);
        let Some(e) = error else { return false };
        if !self
            .faults
            .iter()
            .any(|f| f.error.as_deref() == Some(e.as_str()))
        {
            if let Some(w) = &mut self.watch {
                let row = self.game.sample(&self.wpaths);
                let (px, py) = w.pos(&row);
                w.emit(serde_json::json!({
                    "t": "find", "kind": "fault",
                    "item": format!("fault: {}", e.lines().next().unwrap_or("")),
                    "px": px, "py": py,
                }));
            }
            self.faults.push(Witness {
                item: format!("fault: {}", e.lines().next().unwrap_or("")),
                frames: frames_of(&self.actions, tape, self.spec.hold, self.spec.dt),
                tape: tape.to_vec(),
                error: Some(e),
            });
        }
        true
    }

    /// Branch `parent` (or the root) with action `a`; archive the new
    /// state unless already seen. Returns the child index.
    fn expand(&mut self, parent: usize, a: usize) -> Option<usize> {
        self.expanded += 1;
        let (tape, prev, mut mem) = {
            let p = &self.archive[parent];
            if p.dead {
                return None;
            }
            self.game.restore(&p.snap).ok()?;
            let mut t = p.tape.clone();
            let prev = t.last().copied();
            t.push(a);
            (t, prev, p.mem.clone())
        };
        self.game.take_hits();
        let mut error = None;
        let mut prims = Vec::new();
        for (i, e) in segment(&self.actions, prev, a, self.spec.hold, self.spec.dt) {
            if self.game.finished() {
                break;
            }
            match self.game.feed_and_frame(i, e) {
                Ok(ps) => {
                    if self.spec.scene {
                        prims.extend_from_slice(&ps);
                    }
                }
                Err(e2) => {
                    error = Some(e2);
                    break;
                }
            }
        }
        let seg = self.game.take_hits();
        let nov = self.new_items(&seg, &self.covered) as u32;
        if self.record(&seg, &tape, error) {
            return None;
        }
        let snap = self.game.snapshot().ok()?;
        if !self.seen.insert(seen_key(&snap, Some(a))) {
            return None;
        }
        let dead = self.game.finished();
        // Lineage counts accumulate along the path (AFL's per-input hit
        // counts, `distance`'s "this path produced the outcome" check
        // needs them); `dist` instead keeps last-evaluation standing,
        // a decision the segment didn't evaluate keeps its inherited
        // distance, one it did gets the fresh value.
        let touched: HashSet<usize> = seg.dist.keys().map(|k| k.0).collect();
        mem.merge(&seg);
        mem.dist.retain(|k, _| !touched.contains(&k.0));
        mem.dist.extend(seg.dist.iter().map(|(&k, &v)| (k, v)));
        let sem = self.sem_sample();
        let score = self.score_now();
        let phi = if self.spec.scene {
            let semv = |suf: &str| {
                self.spec
                    .cells
                    .iter()
                    .position(|p| p.ends_with(suf))
                    .and_then(|i| sem.get(i).copied())
                    .unwrap_or(0.0)
            };
            Self::prim_phi(&prims, semv(".px"), semv(".py"), &sem)
        } else {
            Vec::new()
        };
        self.archive.push(Node {
            snap,
            tape,
            seg,
            mem,
            dead,
            sem,
            phi,
            score,
            nov,
            parent,
        });
        let c = self.archive.len() - 1;
        if let Some(w) = &mut self.watch {
            let row = self.game.sample(&self.wpaths);
            let (px, py) = w.pos(&row);
            self.wpos = px.zip(py);
            w.emit(serde_json::json!({
                "t": "node", "i": c, "parent": parent, "px": px, "py": py,
                "score": w.val(&row, w.score), "got": w.val(&row, w.got),
                "dead": dead,
                "tlen": self.archive[c].tape.len(),
            }));
        }
        Some(c)
    }

    fn new_items(&self, seg: &Hits, before: &HashSet<CovItem>) -> usize {
        seg.items().iter().filter(|i| !before.contains(i)).count()
    }

    fn beam(&mut self) {
        let mut frontier = vec![0usize];
        for _ in 0..self.spec.depth {
            let before = self.covered.clone();
            let mut kids = Vec::new();
            for &n in &frontier {
                for a in 0..self.actions.len() {
                    if self.expanded >= self.spec.budget / 2 {
                        break;
                    }
                    if let Some(c) = self.expand(n, a) {
                        kids.push(c);
                    }
                }
            }
            if kids.is_empty() || self.done() {
                break;
            }
            // novel coverage first; ties keep discovery order, which
            // spreads the beam across actions
            let mut scored: Vec<(usize, usize)> = kids
                .iter()
                .map(|&c| (self.new_items(&self.archive[c].seg, &before), c))
                .collect();
            scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            frontier = scored
                .into_iter()
                .take(self.spec.beam.max(1))
                .map(|(_, c)| c)
                .collect();
        }
    }

    fn done(&self) -> bool {
        match &self.spec.target {
            Some(Target::Fault) => !self.faults.is_empty(),
            Some(t) => self.hit(t),
            None => false,
        }
    }

    fn hit(&self, t: &Target) -> bool {
        match t {
            Target::Fault => !self.faults.is_empty(),
            Target::Outcome { decision, value } => {
                self.covered.contains(&CovItem::Outcome(*decision, *value))
            }
            Target::Line(l) => self
                .plan
                .points
                .iter()
                .enumerate()
                .any(|(i, p)| p.line == *l && self.covered.contains(&CovItem::Point(i))),
        }
    }

    /// The innermost boolean branch whose body holds `line`.
    fn guard_of(&self, line: usize) -> Option<(usize, bool)> {
        let src = self.src;
        let lstart = src
            .split_inclusive('\n')
            .take(line.saturating_sub(1))
            .map(str::len)
            .sum::<usize>();
        let rest = &src[lstart.min(src.len())..];
        let lend = lstart + rest.find('\n').unwrap_or(rest.len());
        let mut best: Option<(usize, bool, usize)> = None;
        for (d, dec) in self.plan.decisions.iter().enumerate() {
            for (span, want) in [(dec.then_span, true), (dec.else_span, false)] {
                if let Some((a, b)) = span {
                    if a <= lstart.max(a)
                        && a <= lend
                        && b >= lend
                        && b - a < best.map_or(usize::MAX, |x| x.2)
                        && a < lend
                    {
                        best = Some((d, want, b - a));
                    }
                }
            }
        }
        best.map(|(d, w, _)| (d, w))
    }

    /// Approach level + branch distance of this node's own segment:
    /// the decision's distance if the segment evaluated it, else one
    /// level up plus the distance toward the enclosing branch.
    fn approach(&self, n: usize, d: usize, want: bool) -> f64 {
        self.approach_in(&self.archive[n].seg, d, want)
    }

    fn approach_in(&self, seg: &Hits, d: usize, want: bool) -> f64 {
        let (mut d, mut want, mut level) = (d, want, 0.0);
        loop {
            let dec = &self.plan.decisions[d];
            if let Some(x) = seg.distance(d, want, dec.conj, dec.conds.len()) {
                return level + x;
            }
            match dec.parent {
                Some((p, w)) if !self.plan.decisions[p].conds.is_empty() => {
                    (d, want) = (p, w);
                    level += 1.0 + dec.conds.len() as f64;
                }
                _ => return level + 2.0 + dec.conds.len() as f64,
            }
        }
    }

    /// Search key toward `(d, want)`: the path's last-seen distance of
    /// `d` itself (or a large level for paths that never evaluated
    /// it), then this segment's approach, then tape length.
    fn key(&self, n: usize, d: usize, want: bool) -> (f64, f64, usize) {
        let dec = &self.plan.decisions[d];
        let node = &self.archive[n];
        let appr = self.approach(n, d, want);
        let primary = node
            .mem
            .distance(d, want, dec.conj, dec.conds.len())
            .unwrap_or(1e3 + appr);
        (primary, appr, node.tape.len())
    }

    /// Best-first on branch distance toward `(d, want)`.
    fn astar(&mut self, d: usize, want: bool, budget: usize) {
        let stop = self.expanded + budget;
        let goal = CovItem::Outcome(d, want);
        let mut open = BinaryHeap::new();
        for n in 0..self.archive.len() {
            if !self.archive[n].dead {
                open.push(Open(self.key(n, d, want), n));
            }
        }
        while let Some(Open(_, n)) = open.pop() {
            if self.covered.contains(&goal) || self.expanded >= stop || self.done() {
                return;
            }
            for a in 0..self.actions.len() {
                if let Some(c) = self.expand(n, a) {
                    open.push(Open(self.key(c, d, want), c));
                }
            }
        }
    }

    /// Novelty beam, then best-first on branch distance per target,
    /// or, with no target, per nearest open outcome.
    fn directed(&mut self) {
        self.beam();
        self.aim();
    }

    /// Close in on the target, best-first over the archive at the
    /// target's guard (for faults: the guards of `panic`/`assert` sites
    /// first), then at each open outcome nearest-first.
    fn aim(&mut self) {
        let targets: Vec<(usize, bool)> = match &self.spec.target {
            Some(Target::Outcome { decision, value }) => vec![(*decision, *value)],
            Some(Target::Line(l)) => self.guard_of(*l).into_iter().collect(),
            Some(Target::Fault) => self.fault_guards(),
            None => Vec::new(),
        };
        let n = targets.len();
        for (i, (d, w)) in targets.into_iter().enumerate() {
            let left = self.spec.budget.saturating_sub(self.expanded);
            self.steer_best(d, w);
            self.astar(d, w, left / (n - i));
        }
        if !matches!(
            self.spec.target,
            Some(Target::Outcome { .. } | Target::Line(_))
        ) {
            // coverage/fault hunting: keep aiming at the nearest open
            // outcome until nothing reachable is left or the budget is spent
            let mut tried: HashMap<(usize, bool), usize> = HashMap::new();
            while self.expanded < self.spec.budget && !self.done() {
                let Some(&(d, w)) = self
                    .open_outcomes()
                    .iter()
                    .find(|t| tried.get(t).copied().unwrap_or(0) < 1)
                else {
                    break;
                };
                *tried.entry((d, w)).or_default() += 1;
                let left = self.spec.budget.saturating_sub(self.expanded);
                let slice = (left / 2).max(64).min(left);
                self.steer_best(d, w);
                self.astar(d, w, slice);
            }
        }
    }

    /// Open guards of statements that raise on purpose, a `panic(` or
    /// `assert` on the line.
    fn fault_guards(&self) -> Vec<(usize, bool)> {
        let mut out = Vec::new();
        for (i, text) in self.src.lines().enumerate() {
            let t = text.trim_start();
            if t.starts_with("//") || !(t.contains("panic(") || t.contains("assert")) {
                continue;
            }
            if let Some(g) = self.guard_of(i + 1) {
                if !out.contains(&g) && !self.covered.contains(&CovItem::Outcome(g.0, g.1)) {
                    out.push(g);
                }
            }
        }
        out
    }

    /// The archive node nearest to `(d, want)`, same ranking astar
    /// seeds its heap with.
    fn best_node(&self, d: usize, want: bool) -> Option<usize> {
        (0..self.archive.len())
            .filter(|&n| !self.archive[n].dead)
            .min_by(|&a, &b| {
                self.key(a, d, want)
                    .partial_cmp(&self.key(b, d, want))
                    .unwrap_or(Ordering::Equal)
            })
    }

    /// One-step lookahead descent on a goal leaf's live distance, the
    /// CmpLog/input-to-state analog: AFL's I2S maps cmp operands back
    /// to input bytes; here the game's own stepper does that mapping,
    /// sim every action `hold` frames on a scratch restore of the
    /// frontier state, keep the argmin on the leaf distance, and commit
    /// it on a working snapshot (NOT via `expand`, the seen-set can
    /// already hold the reached states even though the position is
    /// novel work). Every candidate sim's coverage is recorded for free
    /// (`wtape` extends a real archive tape, so witnesses replay), and
    /// the reached state banks into the archive when its key is new.
    /// Greedy descent aborts after two non-improving steps.
    fn steer(&mut self, n: usize, d: usize, want: bool, max_steps: usize) {
        let goal = CovItem::Outcome(d, want);
        if self.archive[n].dead {
            return;
        }
        let dec = &self.plan.decisions[d];
        let (conj, leaves) = (dec.conj, dec.conds.len());
        if self.game.restore(&self.archive[n].snap).is_err() {
            return;
        }
        let Ok(mut wsnap) = self.game.snapshot() else {
            return;
        };
        let mut wtape = self.archive[n].tape.clone();
        let mut wmem = self.archive[n].mem.clone();
        let (mut stall, mut last_sc, mut last_seg, mut steps) = (0u32, None, None, 0usize);
        for _ in 0..max_steps {
            if self.covered.contains(&goal) || self.done() || self.expanded >= self.spec.budget {
                break;
            }
            let mut scored: Vec<(f64, usize)> = Vec::new();
            for a in 0..self.actions.len() {
                if self.game.restore(&wsnap).is_err() {
                    break;
                }
                self.game.take_hits();
                let prev = wtape.last().copied();
                let mut error = None;
                for (inp, e) in segment(&self.actions, prev, a, self.spec.hold, self.spec.dt) {
                    if self.game.finished() {
                        break;
                    }
                    if let Err(e2) = self.game.feed_and_frame(inp, e) {
                        error = Some(e2);
                        break;
                    }
                }
                let seg = self.game.take_hits();
                let mut t = wtape.clone();
                t.push(a);
                self.record(&seg, &t, error);
                if let Some(sc) = seg.distance(d, want, conj, leaves) {
                    scored.push((sc, a));
                }
            }
            scored.sort_by(|x, y| x.0.total_cmp(&y.0));
            let Some(&(sc, a)) = scored.first() else {
                break;
            };
            // commit the argmin for real on the working state
            self.expanded += 1;
            if self.game.restore(&wsnap).is_err() {
                break;
            }
            self.game.take_hits();
            let prev = wtape.last().copied();
            let mut error = None;
            for (inp, e) in segment(&self.actions, prev, a, self.spec.hold, self.spec.dt) {
                if self.game.finished() {
                    break;
                }
                if let Err(e2) = self.game.feed_and_frame(inp, e) {
                    error = Some(e2);
                    break;
                }
            }
            let seg = self.game.take_hits();
            wtape.push(a);
            self.record(&seg, &wtape, error);
            let touched: HashSet<usize> = seg.dist.keys().map(|k| k.0).collect();
            wmem.merge(&seg);
            wmem.dist.retain(|k, _| !touched.contains(&k.0));
            wmem.dist.extend(seg.dist.iter().map(|(&k, &v)| (k, v)));
            last_seg = Some(seg);
            let Ok(sn) = self.game.snapshot() else { break };
            wsnap = sn;
            stall = if last_sc.is_some_and(|p| sc >= p - 1e-9) {
                stall + 1
            } else {
                0
            };
            last_sc = Some(sc);
            steps += 1;
            if self.game.finished() || stall >= 2 {
                break;
            }
        }
        // bank the reached state, steering's point is placing states
        // the dedup'd tree can't; the tape is a valid replay either way
        if steps > 0 {
            if let Some(seg) = last_seg {
                if self.seen.insert(seen_key(&wsnap, wtape.last().copied())) {
                    let dead = self.game.finished();
                    let sem = self.sem_sample();
                    let score = self.score_now();
                    self.archive.push(Node {
                        snap: wsnap,
                        tape: wtape,
                        seg,
                        mem: wmem,
                        dead,
                        sem,
                        phi: Vec::new(),
                        score,
                        nov: 0,
                        parent: n,
                    });
                }
            }
        }
    }

    /// Sparse observation for the rollout policy: each prim emitted
    /// during the segment hashed by (kind, quantized offset from the
    /// node's `*.px`/`*.py`) into the low dims of an 8k space, then
    /// `sem` as dense tail dims, with a bias bit at index 0. A coin
    /// 40px up-right and a goomba 20px left land as different bits.
    /// "what's around me" with no one naming the features.
    fn prim_phi(prims: &[DrawPrim], px: f64, py: f64, sem: &[f64]) -> Vec<(u32, f64)> {
        const DIM: u32 = 8192;
        let mut v: Vec<(u32, f64)> = Vec::with_capacity(prims.len() + sem.len() + 1);
        v.push((0, 1.0));
        let mut seen = HashSet::new();
        for p in prims {
            let (kind, x, y, extra) = match p {
                DrawPrim::Rect { x, y, w, h, .. } => (1u64, x + w / 2.0, y + h / 2.0, 0),
                DrawPrim::Ellipse { x, y, w, h, .. } => (2, x + w / 2.0, y + h / 2.0, 0),
                DrawPrim::Line { x, y, x2, y2, .. } => (3, (x + x2) / 2.0, (y + y2) / 2.0, 0),
                DrawPrim::Path { points, .. } => match points.first() {
                    Some(&(x, y)) => (4, x, y, 0),
                    None => continue,
                },
                DrawPrim::Sprite { name, x, y, .. } => {
                    let h = name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
                        (h ^ b as u64).wrapping_mul(0x1000_0000_01B3)
                    });
                    (5, *x, *y, h)
                }
                DrawPrim::Tile { x, y, w, h, .. } => (6, x + w / 2.0, y + h / 2.0, 0),
                DrawPrim::Text { x, y, .. } => (7, *x, *y, 0),
                _ => continue,
            };
            let dx = ((x - px) / 48.0).round().clamp(-8.0, 8.0) as i64 + 8;
            let dy = ((y - py) / 48.0).round().clamp(-8.0, 8.0) as i64 + 8;
            let mut h = kind.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ extra;
            h = (h ^ dx as u64).wrapping_mul(0x1000_0000_01B3);
            h = (h ^ dy as u64).wrapping_mul(0x1000_0000_01B3);
            // Dims 1..=8127 are prim bits; the top 64 hold `sem`.
            let idx = 1 + (h % (DIM as u64 - 64)) as u32;
            if seen.insert(idx) {
                v.push((idx, 1.0));
            }
        }
        for (j, s) in sem.iter().copied().enumerate().take(63) {
            v.push((DIM - 64 + 1 + j as u32, s / 128.0));
        }
        v
    }

    /// σ(θ·φ), the action's predicted archive-growth rate under this
    /// observation.
    fn pol_rate(th: &[f64], phi: &[(u32, f64)]) -> f64 {
        let s: f64 = phi.iter().map(|&(i, v)| th[i as usize] * v).sum();
        1.0 / (1.0 + (-s).exp())
    }

    /// Normalized progress of a node's semantic features vs. the best
    /// seen so far, max(px/best-px, count/best-count) ∈ [0,1]. 0 when
    /// no progress features are annotated.
    fn prog_of(
        &self,
        n: usize,
        pxi: Option<usize>,
        gi: Option<usize>,
        maxpx: f64,
        maxgot: f64,
        maxsc: f64,
    ) -> f64 {
        let node = &self.archive[n];
        let p = pxi.and_then(|i| node.sem.get(i)).copied().unwrap_or(0.0) / maxpx;
        let g = gi.and_then(|i| node.sem.get(i)).copied().unwrap_or(0.0) / maxgot;
        p.max(g).max(node.score / maxsc)
    }

    /// Laplace-smoothed win-rate action draw: an action that has
    /// repeatedly grown the archive from a region samples ∝ its
    /// success rate, a platformer leans into `jump`, a driving game
    /// into `throttle`. Untried actions keep a 1/(n+4) floor so the
    /// table never freezes.
    fn learned_act(rng: &mut Rng, n: usize, wins: &[u32], tries: &[u32]) -> usize {
        let rate = |i: usize| (wins[i] as f64 + 1.0) / (tries[i] as f64 + 4.0);
        let total: f64 = (0..n).map(rate).sum();
        let mut d = (rng.next() as f64 / u64::MAX as f64) * total;
        let mut pick = n - 1;
        for i in 0..n {
            if d < rate(i) {
                pick = i;
                break;
            }
            d -= rate(i);
        }
        pick
    }

    /// The node's `*.px`/`*.py` cell values as a point, none unless
    /// both position paths are annotated.
    fn semxy(&self, n: usize, pxi: Option<usize>, pyi: Option<usize>) -> Option<(f64, f64)> {
        let sem = &self.archive.get(n)?.sem;
        Some((*sem.get(pxi?)?, *sem.get(pyi?)?))
    }

    /// The node's coarse position bin for frontier-density weighting,
    /// the `*.px`/`*.py` `cell` paths, when present, quantized to ~96px.
    fn cell_bin(&self, n: usize, pxi: Option<usize>, pyi: Option<usize>) -> Option<(i64, i64)> {
        let sem = &self.archive.get(n)?.sem;
        let (x, y) = (*sem.get(pxi?)?, *sem.get(pyi?)?);
        Some(((x / 96.0) as i64, (y / 96.0) as i64))
    }

    /// Weighted `Spec.score` paths on the current game state.
    fn score_now(&mut self) -> f64 {
        if self.spec.score.is_empty() {
            return 0.0;
        }
        let paths: Vec<String> = self.spec.score.iter().map(|(_, p)| p.clone()).collect();
        self.game
            .sample(&paths)
            .iter()
            .zip(&self.spec.score)
            .map(|(v, (w, _))| v.unwrap_or(0.0) * w)
            .sum()
    }

    /// `spec.cells` paths on the post-frame state, go-Explore's
    /// semantic features. Empty spec → empty vec (no sampling cost).
    fn sem_sample(&mut self) -> Vec<f64> {
        if self.spec.cells.is_empty() {
            return Vec::new();
        }
        self.game
            .sample(&self.spec.cells)
            .into_iter()
            .map(|v| v.unwrap_or(0.0))
            .collect()
    }

    /// Steer from the archive's best node toward `(d, want)` unless the
    /// outcome is already covered.
    fn steer_best(&mut self, d: usize, want: bool) {
        if self.covered.contains(&CovItem::Outcome(d, want)) {
            return;
        }
        if let Some(bn) = self.best_node(d, want) {
            self.steer(bn, d, want, 40);
        }
    }

    /// Go-Explore until the budget is spent or the target is hit.
    ///
    /// A cell is the program state downscaled: every number in it
    /// ([`GameSnap::features`]) binned into [`CELL_BINS`] slots over the
    /// range seen so far, plus whether the run died. Ranges widen as the
    /// search finds new extremes; the archive is then re-binned (the
    /// paper's dynamic downscaling). Exploration repeats the previous
    /// action with p = 0.8.
    /// Go-Explore (Ecoffet et al., "first return, then explore"): pick
    /// a rarely-chosen cell, restore its rep, roll out `spec.depth`
    /// sticky actions, keep the shortest tape per cell.
    ///
    /// Two extensions over the paper's `1/√(1+chosen)`, the failure
    /// both were added for is "re-explores the beginning forever":
    ///
    /// - `visits`: every rollout that *enters* a cell counts it, not
    ///   just explicit picks. Spawn-basin cells get crossed by every
    ///   rollout and sink without ever being picked.
    /// - `last_win` + cold dormancy: a cell that hasn't produced a new
    ///   cell or a shorter rep in a long while (and has already been
    ///   tried several times) is a dead end, not a frontier. Its
    ///   weight is cut to near zero until a rebin or a lucky visit
    ///   revives it.
    fn go_explore(&mut self, stop: usize) {
        let mut rng = Rng::new(self.spec.seed);
        let mut feats: Vec<(usize, Feats)> = vec![(0, self.feats(0))];
        let mut ranges = Ranges::new();
        widen(&mut ranges, &feats[0].1);
        // cell → (rep node, times chosen, times visited, last productive rollout)
        let mut cells: HashMap<u64, (usize, u32, u32, usize)> = HashMap::new();
        let mut order: Vec<u64> = Vec::new();
        self.rebin(&feats, &ranges, &mut cells, &mut order);
        // Spatial frontier density: which `cell` paths are coordinates
        // (…px/…py), a coarse occupancy grid over cell reps. A cell in
        // a crowded bin (the ground floor accrues hundreds) picks weak;
        // a lone cell at altitude is surrounded by unexplored space.
        // This is the "weight places it hasn't been" term, the semantic
        // analogue of MAP-Elites' local density pressure.
        let pxi = self
            .spec
            .cells
            .iter()
            .position(|p| p.ends_with(".px") || p.ends_with(".x"));
        let pyi = self
            .spec
            .cells
            .iter()
            .position(|p| p.ends_with(".py") || p.ends_with(".y"));
        // Progress features for the elite pick share: furthest `*.px`
        // and fullest `count:*`, the top decile on either is "the
        // frontier that already scored".
        let gi = self.spec.cells.iter().position(|p| p.starts_with("count:"));
        let elite_frac = self.spec.elite.clamp(0.0, 1.0);
        // Running progress maxima, normalize `*.px`/`count:*` into
        // a [0,1] "how far ahead is this rep" term for pick weights.
        let mut maxpx = 1.0f64;
        let mut maxgot = 1.0f64;
        let mut maxsc = 1.0f64;
        // The reigning champion: archive node with the most banked
        // progress. Detour picks walk its parent chain to relaunch
        // mid-run, "one long run" needs branching off the golden
        // path, not just restarting its endpoint.
        let mut champ = 0usize;
        let mut champgot = 0f64;
        // Two-lane bandit over WHERE to launch: [0] = explore (novelty-
        // weighted cell picks), [1] = exploit (elite/harvest frontier +
        // detours). Each lane keeps an EMA of archive growth per rollout
        // and the elite share is its yield proportion, early, both lanes
        // produce and share ≈ spec.elite; when the map saturates, the
        // explore lane's yield collapses and exploit concentrates
        // automatically. No hand-tuned endgame schedule.
        let mut lane: [f64; 2] = [0.0, 0.0];
        // bcrowd: cells per bin (rebuilt on rebin). bvisits: rollout
        // steps per bin, PERSISTENT across rebins since the 96px grid
        // is fixed. This is region-level accounting: an area walked a
        // thousand times gets every cell in it starved, no matter how
        // many fresh micro-cells it keeps minting.
        let mut bcrowd: HashMap<(i64, i64), u32> = HashMap::new();
        let mut bvisits: HashMap<(i64, i64), u32> = HashMap::new();
        // A saturated bin stops minting fresh cells: micro-variations
        // merge into an existing cell so visits/chosen accumulate
        // AGAINST the region instead of resetting per novelty, the
        // "keep finding chosen=1 cells in explored areas" fix. The
        // merged node still archives and can still win the rep's
        // shortest-tape slot.
        const BIN_CAP: u32 = 32;
        let mut bincells: HashMap<(i64, i64), Vec<u64>> = HashMap::new();
        // Macro memory: per cell, the action sequence of the most
        // productive rollout ever launched from it (truncated at its
        // last win). On a re-pick the prefix replays verbatim, a jump
        // arc luck produced ONCE becomes a reusable skill, and
        // replay+extend is how a coin first bumped into becomes a
        // pocket that gets harvested on purpose.
        // Macro memory: per REGION (96px bin), the action sequence of
        // the most productive rollout ever launched from it. Keyed by
        // bin rather than cell so a route re-fires whenever we land
        // back at its start, the cell key carries count:w.got, but a
        // route is worth replaying whether or not its coins are
        // already in the wallet (re-walking collected coins is
        // harmless; missing the replay loses the harvest).
        //
        // (gain, seq, uses, wins): uses/wins count replayed rollouts
        // and how many produced archive growth, the replay chance is
        // the Laplace-smoothed winrate (wins+1)/(uses+3), so a route
        // whose coins are banked decays toward never-replay and any
        // fresh producer can take the slot (see the replace bar).
        let mut best: HashMap<(i64, i64), (u32, Vec<usize>, u32, u32)> = HashMap::new();
        // Goal-conditioned finishing (HER over the Go-Explore archive):
        // `spec.goals` names bankable `fuzz::set` ids with positions in
        // the `*.px`/`*.py` space. A share of elite picks launches at
        // the rep nearest a goal its wallet lacks, the archive itself
        // is the planner's graph, and each launch mints nearer
        // launchpads for the next pick, so the target closes
        // multi-hop instead of needing one lucky rollout. `gyield` is
        // a per-goal yield EMA (MEGA-style): a target that keeps
        // producing stays hot, a dead one fades.
        let spec = self.spec;
        let goals: &[(String, f64, f64)] = &spec.goals;
        let mut gyield = vec![0.0f64; goals.len()];
        let mut gmiss = vec![0u32; goals.len()];
        // Backward-chaining graph over the archive: committed rollout
        // steps record `preds[to_bin] = (from_bin, action)`, a reverse
        // adjacency of demonstrated transitions. A goal launch BFSes
        // backward from the target's pickup bins to a reachable rep's
        // bin, then replays the chain forward as the rollout's route
        // prefix. Bin-keyed like `best` (cells rehash on `widen`; the
        // 96px grid is stable). ≤6 predecessors per bin, oldest evicted.
        let mut preds: HashMap<(i64, i64), Vec<((i64, i64), usize)>> = HashMap::new();
        // Agent57-style policy slots: a fixed population of scheduler
        // configs ((Goal share, detour share, elite depth mult, steer
        // cadence, near-goal radius)) drawn per rollout by UCB1 over
        // realized yield (archive growth + a bank bonus). Early the
        // novelty/detour slots pay; in the endgame the finisher slots
        // concentrate, the explore/exploit mix is learned, not
        // hand-scheduled.
        const SLOTS: [(f64, f64, usize, usize, f64); 8] = [
            (0.00, 0.35, 1, 3, 24.0),
            (0.15, 0.30, 1, 3, 24.0),
            (0.30, 0.15, 1, 2, 40.0),
            (0.50, 0.10, 2, 2, 40.0),
            (0.00, 0.50, 2, 3, 24.0),
            (0.25, 0.25, 2, 2, 32.0),
            (0.00, 0.00, 1, 3, 24.0),
            (0.40, 0.00, 1, 2, 48.0),
        ];
        let mut slot_y = [0.0f64; SLOTS.len()];
        let mut slot_n = [0u32; SLOTS.len()];
        let fill_grid = |s: &Self,
                         cells: &HashMap<u64, (usize, u32, u32, usize)>,
                         grid: &mut HashMap<(i64, i64), u32>,
                         index: &mut HashMap<(i64, i64), Vec<u64>>| {
            grid.clear();
            index.clear();
            for (k, c) in cells.iter() {
                if let Some(b) = s.cell_bin(c.0, pxi, pyi) {
                    *grid.entry(b).or_default() += 1;
                    index.entry(b).or_default().push(*k);
                }
            }
        };
        if pxi.is_some() {
            fill_grid(self, &cells, &mut bcrowd, &mut bincells);
        }
        // Learned action bias: which action, taken from which 96px
        // bin, grew the archive (new cell / shorter rep). The bins
        // persist across rebins so the learning survives; the global
        // row is the prior for regions with no local data yet.
        let nact = self.actions.len();
        let mut gwins = vec![0u32; nact];
        let mut gtries = vec![0u32; nact];
        let mut bwins: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
        let mut btries: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
        // Scene-observing bandit: per-action logistic weights over
        // `prim_phi`, σ(θ_a·φ) predicts "this action grows the
        // archive from a scene like this". Generalizes across space
        // where the per-bin table has to relearn every region.
        const PDIM: usize = 8192;
        let mut theta: Vec<Vec<f64>> = if self.spec.scene {
            vec![vec![0.0; PDIM]; nact]
        } else {
            Vec::new()
        };
        let mut last_pol: Vec<f64> = Vec::new();
        if let Some(w) = &mut self.watch {
            let names: Vec<String> = self
                .actions
                .iter()
                .map(|a| match a {
                    Action::Keys(ks) if ks.is_empty() => "·".into(),
                    Action::Keys(ks) => ks.join("+"),
                    _ => format!("{a:?}"),
                })
                .collect();
            w.emit(serde_json::json!({ "t": "actions", "list": names }));
        }
        let steps = self.spec.depth.max(1) as usize;
        let mut rollout = 0usize;
        while self.expanded < stop && !self.done() {
            rollout += 1;
            let weights: Vec<f64> = order
                .iter()
                .map(|c| {
                    let e = &cells[c];
                    let idle = rollout - e.3;
                    let cold = e.1 >= 8 && idle > 64;
                    let bin = self.cell_bin(e.0, pxi, pyi);
                    let crowd = bin.and_then(|b| bcrowd.get(&b).copied()).unwrap_or(0) as f64;
                    let bvis = bin.and_then(|b| bvisits.get(&b).copied()).unwrap_or(0) as f64;
                    (1.0 / (1.0 + e.1 as f64 + 0.25 * e.2 as f64).sqrt())
                        * (1.0 + 4.0 / (1.0 + idle as f64).sqrt())
                        * (1.0 / (1.0 + crowd * 0.5).sqrt())
                        * (1.0 / (1.0 + bvis * 0.01))
                        * (0.5 + self.prog_of(e.0, pxi, gi, maxpx, maxgot, maxsc))
                        * if cold { 0.05 } else { 1.0 }
                })
                .collect();
            // Lane share: elite gets its proportion of recent
            // per-rollout yield, floored at 10% both ways so neither
            // lane can ever fully starve. `spec.elite <= 0` disables.
            let p_elite = if elite_frac <= 0.0 || order.len() < 10 {
                0.0
            } else {
                ((lane[1] + 0.1) / (lane[0] + lane[1] + 0.2)).clamp(0.1, 0.9)
            };
            let use_elite = p_elite > 0.0 && (rng.next() as f64 / u64::MAX as f64) < p_elite;
            // Slot draw, UCB1 over per-slot yield EMA. `slot` shapes
            // this rollout's sub-mix (goal/detour shares) and control
            // params (steer cadence, near radius, depth).
            let s_pick = {
                let t = (rollout + 1) as f64;
                (0..SLOTS.len())
                    .map(|i| {
                        (
                            i,
                            slot_y[i] + 1.4 * (t.ln() / (slot_n[i] as f64 + 1.0)).sqrt(),
                        )
                    })
                    .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
                    .map(|(i, _)| i)
                    .unwrap_or(0)
            };
            let slot = SLOTS[s_pick];
            // Elite picks launch GOAL rollouts at the slot's share when
            // the spec names bankable positions, but only once the
            // champion carries ≥85% of them. Earlier, plain frontier
            // exploration banks ids cheaper than a steered rollout; the
            // finisher lane is for the endgame tail where composition,
            // not discovery, is the bottleneck.
            let goal_ok = !goals.is_empty()
                && pxi.is_some()
                && pyi.is_some()
                && gi.is_some()
                && maxgot >= goals.len() as f64 * 0.85;
            let goal_pick = use_elite && goal_ok && (rng.next() as f64 / u64::MAX as f64) < slot.0;
            let ci = if use_elite {
                // Reserved pick: the harvest frontier, every cell
                // whose rep is within two coins of the champion (they
                // can all plausibly bank the next one), plus the top
                // decile by (got, px) lexicographic. Rank-biased toward
                // the champion. A fixed decile alone starves endgame:
                // only ~15 cells ever reach 90+ so the px-mixed
                // ranking crowded out the actual launchpads.
                let take = (order.len() / 10).max(1);
                let mut by: Vec<(f64, f64, f64, usize)> = order
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        let n = &self.archive[cells[c].0];
                        let g = gi.and_then(|f| n.sem.get(f)).copied().unwrap_or(0.0);
                        let p = pxi.and_then(|f| n.sem.get(f)).copied().unwrap_or(0.0);
                        (g, n.score, p, i)
                    })
                    .collect();
                by.sort_by(|a, b| {
                    b.0.partial_cmp(&a.0)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
                        .then(b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal))
                });
                let mut eweight = vec![0.0f64; order.len()];
                for (r, &(_, _, _, i)) in by.iter().take(take).enumerate() {
                    eweight[i] = weights[i] * (1.0 + 4.0 / (1.0 + r as f64));
                }
                // Harvest frontier: every near-champion rep gets a
                // floor of elite weight even past the decile cutoff.
                for &(g, _, _, i) in by.iter().take_while(|e| e.0 >= maxgot - 2.0) {
                    eweight[i] = eweight[i].max(weights[i] * (1.0 + 2.0 * g / maxgot));
                }
                let total: f64 = eweight.iter().sum();
                let mut pick = (rng.next() as f64 / u64::MAX as f64) * total;
                let mut ci = 0usize;
                for (i, &w) in eweight.iter().enumerate() {
                    ci = i;
                    if pick < w {
                        break;
                    }
                    pick -= w;
                }
                ci
            } else {
                let total: f64 = weights.iter().sum();
                let mut pick = (rng.next() as f64 / u64::MAX as f64) * total;
                let mut ci = order.len() - 1;
                for (i, w) in weights.iter().enumerate() {
                    if pick < *w {
                        ci = i;
                        break;
                    }
                    pick -= w;
                }
                ci
            };
            let rep = cells[&order[ci]].0;
            let bvis = self
                .cell_bin(rep, pxi, pyi)
                .and_then(|b| bvisits.get(&b).copied())
                .unwrap_or(0);
            let entry = cells.get_mut(&order[ci]).expect("archived cell");
            entry.1 += 1;
            let mut at = entry.0;
            // GOAL pick: launch at the rep nearest a goal its own
            // wallet is missing, HER's "choose a target" over the
            // archive-as-graph. Only near-champion-wallet reps are
            // candidate launchpads (a 20-coin node can't carry the
            // finishing run to 100), which also bounds the scan; per
            // rep the best missing goal trades proximity off against
            // that goal's historical yield, then reps draw ∝ weight.
            let mut goal: Option<(usize, f64, f64)> = None;
            // Backward-chained route prefix for a goal launch, set in
            // the pick block, consumed by the replay cursor below.
            let mut plan_route: Option<Vec<usize>> = None;
            let detour = if goal_pick {
                let gscale = {
                    let span = |i: usize| {
                        ranges
                            .get(&((1u64 << 62) | i as u64))
                            .map(|&(lo, hi)| hi - lo)
                            .unwrap_or(96.0)
                    };
                    (span(pxi.unwrap()).hypot(span(pyi.unwrap())) / 8.0).max(48.0)
                };
                let floor = (maxgot - 16.0).max(maxgot * 0.6);
                // Targets are the CHAMPION's missing goals, not each
                // rep's own: banking an id the champion already holds
                // can't finish the run, the finishers are exactly the
                // goals `archive[champ]` never collected.
                let mut cmiss: HashSet<usize> = goals
                    .iter()
                    .enumerate()
                    .filter(|(_, (id, _, _))| !self.archive[champ].mem.sets.contains(id.as_str()))
                    .map(|(j, _)| j)
                    .collect();
                // Miss shelf: a goal launched at 6+ times that never
                // banked is demonstrably not payable by steering,
                // shelve it while any alternative remains. When it's
                // the only missing id left (the flag at 100 coins)
                // it still gets picked.
                if cmiss.len() > 1 {
                    let open: HashSet<usize> =
                        cmiss.iter().copied().filter(|&j| gmiss[j] < 6).collect();
                    if !open.is_empty() {
                        cmiss = open;
                    }
                }
                // Finale gate: a champ-missing goal that has never
                // appeared in any `fuzz::set` is a terminal (the flag,
                // `won`, not a set id), only a rep already holding
                // every set-producing goal can convert it. Without
                // this, sub-champion branches burn the launch.
                let set_ids: HashSet<&str> = self
                    .covered
                    .iter()
                    .filter_map(|it| match it {
                        CovItem::Set(v) => Some(v.as_str()),
                        _ => None,
                    })
                    .collect();
                let finale = !cmiss.is_empty()
                    && cmiss
                        .iter()
                        .all(|&j| !set_ids.contains(goals[j].0.as_str()));
                let mut cand: Vec<(f64, usize, usize)> = Vec::new();
                for ck in order.iter() {
                    let rep = cells[ck].0;
                    let n = &self.archive[rep];
                    let wc = gi.and_then(|j| n.sem.get(j)).copied().unwrap_or(0.0);
                    if wc < floor {
                        continue;
                    }
                    if finale
                        && !goals.iter().enumerate().all(|(j, (id, _, _))| {
                            cmiss.contains(&j) || n.mem.sets.contains(id.as_str())
                        })
                    {
                        continue;
                    }
                    let Some((nx, ny)) = self.semxy(rep, pxi, pyi) else {
                        continue;
                    };
                    let (mut bw, mut bj) = (0.0f64, usize::MAX);
                    for &j in cmiss.iter() {
                        let (id, gx, gy) = &goals[j];
                        if n.mem.sets.contains(id.as_str()) {
                            continue;
                        }
                        // Yield term: EMA of (banked=1, approached=
                        // 0.2, failed=0) over a miss-count decay, a
                        // target repeatedly tried without payoff
                        // rotates out instead of hogging picks.
                        let w = (0.25 + wc / maxgot) * (0.5 + 3.0 * gyield[j])
                            / (1.0 + 0.2 * gmiss[j] as f64)
                            * (-(nx - gx).hypot(ny - gy) / gscale).exp();
                        if w > bw {
                            bw = w;
                            bj = j;
                        }
                    }
                    if bj != usize::MAX {
                        cand.push((bw, rep, bj));
                    }
                }
                let total: f64 = cand.iter().map(|c| c.0).sum();
                if total > 0.0 {
                    let mut pick = (rng.next() as f64 / u64::MAX as f64) * total;
                    let mut sel = cand.len() - 1;
                    for (i, c) in cand.iter().enumerate() {
                        if pick < c.0 {
                            sel = i;
                            break;
                        }
                        pick -= c.0;
                    }
                    let (_, rep, bj) = cand[sel];
                    at = rep;
                    goal = Some((bj, goals[bj].1, goals[bj].2));
                    // Backward chaining: BFS over demonstrated bin edges
                    // (`preds`) from the target's pickup neighbourhood,
                    // the hop map doubles as a route table (each entry
                    // is the action that exits a bin one step nearer the
                    // goal). A connected rep beats a merely-near one:
                    // repick among same-target candidates by chain
                    // distance when the spatial pick has no path.
                    {
                        let gb = ((goals[bj].1 / 48.0) as i64, (goals[bj].2 / 48.0) as i64);
                        let mut dist: HashMap<(i64, i64), u32> = HashMap::new();
                        let mut hop: HashMap<(i64, i64), (usize, (i64, i64))> = HashMap::new();
                        let mut bq = std::collections::VecDeque::new();
                        for dx in -2i64..=2 {
                            for dy in -2i64..=2 {
                                let b = (gb.0 + dx, gb.1 + dy);
                                if dist.insert(b, 0).is_none() {
                                    bq.push_back(b);
                                }
                            }
                        }
                        while let Some(b) = bq.pop_front() {
                            let d = dist[&b];
                            if d >= 24 {
                                continue;
                            }
                            if let Some(es) = preds.get(&b) {
                                for &(bp, a2) in es {
                                    if !dist.contains_key(&bp) {
                                        dist.insert(bp, d + 1);
                                        hop.insert(bp, (a2, b));
                                        bq.push_back(bp);
                                    }
                                }
                            }
                        }
                        let cdist = |r: usize| {
                            self.semxy(r, pxi, pyi).and_then(|(x, y)| {
                                dist.get(&((x / 48.0) as i64, (y / 48.0) as i64)).copied()
                            })
                        };
                        if let Some(&(d2, r2)) = cand
                            .iter()
                            .filter(|c| c.2 == bj)
                            .filter_map(|c| cdist(c.1).map(|d| (d, c.1)))
                            .collect::<Vec<_>>()
                            .iter()
                            .min_by_key(|(d, _)| *d)
                        {
                            if cdist(at).map_or(true, |da| d2 < da) {
                                at = r2;
                            }
                        }
                        if let Some(rb) = self
                            .semxy(at, pxi, pyi)
                            .map(|(x, y)| ((x / 48.0) as i64, (y / 48.0) as i64))
                        {
                            let mut sq = Vec::new();
                            let mut b = rb;
                            while let Some(&(a2, nb)) = hop.get(&b) {
                                sq.push(a2);
                                b = nb;
                                if sq.len() > 40 {
                                    break;
                                }
                            }
                            if !sq.is_empty() {
                                plan_route = Some(sq);
                            }
                        }
                    }
                }
                false
            // ~1/3 of elite picks are DETOURS: relaunch from a random
            // ancestor of the champion still holding most of its
            // progress, instead of the picked rep itself. Unbanked
            // coins sit beside the golden path, the only states that
            // can pocket them are mid-run branches.
            } else {
                use_elite && champgot >= 1.0 && (rng.next() as f64 / u64::MAX as f64) < slot.1 && {
                    let mut anc = Vec::new();
                    let mut n = champ;
                    while anc.len() < 512 {
                        let nd = &self.archive[n];
                        let g = gi.and_then(|f| nd.sem.get(f)).copied().unwrap_or(0.0);
                        if g >= champgot * 0.8 {
                            anc.push(n);
                        }
                        let p = nd.parent;
                        if p == n {
                            break;
                        }
                        n = p;
                    }
                    if !anc.is_empty() {
                        at = anc[rng.below(anc.len())];
                        true
                    } else {
                        false
                    }
                }
            };
            let entry = cells.get_mut(&order[ci]).expect("archived cell");
            let mut gpos = goal.map(|(_, x, y)| (x, y));
            // Launch distance to the target, yield credit compares the
            // rollout's endpoint against it.
            let gd0 = gpos.and_then(|(gx, gy)| {
                self.semxy(at, pxi, pyi)
                    .map(|(nx, ny)| (nx - gx).hypot(ny - gy))
            });
            if let Some(w) = &mut self.watch {
                // Go-Explore's one real decision: which cell to return
                // to, chosen/visits/idle are the pick's ingredients.
                w.emit(serde_json::json!({
                    "t": "pick", "node": at,
                    "via": if goal.is_some() { "goal" } else if detour { "detour" } else if use_elite { "elite" } else { "cell" },
                    "chosen": entry.1, "visits": entry.2,
                    "idle": rollout - entry.3, "cells": order.len(),
                    "bvis": bvis, "w": weights[ci], "eshare": p_elite,
                    "slot": s_pick,
                }));
                if let Some((j, gx, gy)) = goal {
                    w.emit(serde_json::json!({
                        "t": "goal", "id": goals[j].0, "x": gx, "y": gy,
                        "node": at, "d": gd0,
                        "plan": plan_route.as_ref().map_or(0, |p| p.len()),
                    }));
                }
            }
            let start = at;
            let mut rt: Vec<(f64, f64)> = Vec::new();
            // Cells THIS rollout has passed through, landing in one
            // again means the trajectory looped back unchanged, so it
            // ends here. `count:` features in the key mean returning
            // richer (coins pocketed) is a DIFFERENT cell, a looted
            // lap through known ground keeps going; a pointless lap
            // dies. (`seen` can't do this: `sig()` mixes in the
            // monotonic clock, so no two program states ever collide.)
            let mut rseen: HashMap<u64, u8> = HashMap::new();
            let mut a = self.archive[at].tape.last().copied().unwrap_or(0);
            let mut widened = false;
            let mut produced = false;
            // Re-picks start by replaying this REGION's best known
            // continuation at its observed winrate. (Wins+1)/(uses+3):
            // a route that keeps producing stays near-even odds, a
            // route whose pockets are banked fades to zero. Bin-keyed
            // so the route re-fires on any landing at its start,
            // whatever wallet the return carries.
            let sbin = self.cell_bin(at, pxi, pyi);
            let route = sbin.and_then(|b| best.get(&b));
            let did_replay =
                route.is_some_and(|r| rng.below((r.2 + 3) as usize) < (r.3 + 1) as usize);
            // Owned cursor so goal launches can CHAIN routes: when the
            // replayed prefix exhausts, the landed bin's banked route
            // becomes the next hop, multi-hop planning over the
            // archive's demonstrated transitions, bounded by `rused`.
            // A backward-chained plan beats the region's heuristic
            // route replay, it's a demonstrated chain to THIS goal,
            // not a generic productive walk.
            let mut rseq: Vec<usize> = plan_route.clone().unwrap_or_else(|| {
                if did_replay {
                    route.unwrap().1.clone()
                } else {
                    Vec::new()
                }
            });
            let mut rused: HashSet<(i64, i64)> = sbin.into_iter().collect();
            let mut ri = 0usize;
            // Sticky steering state: the last enumerated steer commit's
            // action, held until it stops approaching or the retarget
            // tick fires; `glast` is the distance at the last eval.
            let mut holda: Option<usize> = None;
            let mut glast = gd0.unwrap_or(f64::MAX);
            let mut gmin = glast;
            let mut gmin_si = 0usize;
            // The archive node the best approach was measured AT,
            // microsearch beams out from it when a steer grazes but
            // doesn't bank.
            let mut gmin_node: Option<usize> = None;
            let mut seq: Vec<usize> = Vec::new();
            let mut gained = 0u32;
            let mut last_win = 0usize;
            // Elite launches ride proven trajectories and need reach
            // to the NEXT pocket, give them double depth (rseen
            // still cuts loops, so the extra depth is all upside).
            // Goal launches enumerate their steps (~nact× the expands),
            // so they keep the normal depth.
            let cap = if use_elite && goal.is_none() {
                steps * slot.2
            } else {
                steps
            };
            let mut todo: Vec<usize> = Vec::with_capacity(nact);
            'roll: for si in 0..cap {
                if self.expanded >= stop || self.done() {
                    break;
                }
                // The bin the action launches FROM, credits local
                // action stats regardless of stickiness.
                let bin0 = self.cell_bin(at, pxi, pyi);
                // The scene the action is chosen under, the picked
                // node's observation.
                let phi0: Vec<(u32, f64)> = self.archive[at].phi.clone();
                // PEEK: an elite launch's FIRST move gets enumerated,
                // not sampled, expand every action once and commit to
                // a child that produced. A hard arc whose constraint is
                // its first input stops being a 1-in-7 roll and becomes
                // a guarantee on every pick; ~nact extra expands.
                let peek = si == 0 && use_elite;
                // STEER: a goal launch is a greedy controller, at each
                // retarget tick (every third step), on a hold-break,
                // and every step within ~24px (where the final pickup
                // arc needs precision) enumerate all actions and commit
                // nearest-the-target; between enumerations the winning
                // action HOLDS until it stops approaching, so random
                // steps can't drift the pull away. Retargeting picks
                // the wallet's nearest still-missing goal, so banking
                // one coin chains the rollout into the next.
                let mut steer = false;
                if gpos.is_some() {
                    let mut dcur = gpos.and_then(|(gx, gy)| {
                        self.semxy(at, pxi, pyi)
                            .map(|(nx, ny)| (nx - gx).hypot(ny - gy))
                    });
                    if si % slot.3 == slot.3 - 1 {
                        let n = &self.archive[at];
                        gpos = self.semxy(at, pxi, pyi).and_then(|(nx, ny)| {
                            let miss: Vec<(usize, f64, f64, f64)> = goals
                                .iter()
                                .enumerate()
                                .filter(|(_, (id, _, _))| !n.mem.sets.contains(id.as_str()))
                                .map(|(j, (_, gx, gy))| (j, (nx - gx).hypot(ny - gy), *gx, *gy))
                                .collect();
                            // Same miss shelf as the pick, don't
                            // retarget onto a repeatedly-dead goal
                            // while alternatives exist.
                            let open: Vec<_> = if miss.len() > 1 {
                                let o: Vec<_> = miss
                                    .iter()
                                    .copied()
                                    .filter(|(j, ..)| gmiss[*j] < 6)
                                    .collect();
                                if o.is_empty() {
                                    miss
                                } else {
                                    o
                                }
                            } else {
                                miss
                            };
                            open.iter()
                                .map(|(_, d, gx, gy)| (*d, (*gx, *gy)))
                                .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap())
                                .map(|(_, p)| p)
                        });
                        holda = None;
                        dcur = gpos.and_then(|(gx, gy)| {
                            self.semxy(at, pxi, pyi)
                                .map(|(nx, ny)| (nx - gx).hypot(ny - gy))
                        });
                    }
                    if let Some(d) = dcur {
                        if holda.is_some() && d > glast + 6.0 {
                            holda = None;
                        }
                        glast = d;
                        if d < gmin {
                            gmin = d;
                            gmin_si = si;
                            gmin_node = Some(at);
                        }
                    }
                    steer =
                        gpos.is_some() && (holda.is_none() || dcur.map_or(false, |d| d < slot.4));
                }
                todo.clear();
                if peek || steer {
                    todo.extend(0..nact);
                } else {
                    if let Some(ha) = holda {
                        // Held steer action, the direction the last
                        // enumeration committed to; replay below can
                        // still override it.
                        a = ha;
                    } else if rng.below(10) >= 8 {
                        // With a scene observation the bandit picks
                        // softmax over predicted win-rates (5% floor);
                        // otherwise the per-bin win table; 1/3 uniform
                        // regardless so a bad early bias can't lock in.
                        a = if !phi0.is_empty() {
                            let ps: Vec<f64> = theta
                                .iter()
                                .map(|th| Self::pol_rate(th, &phi0).max(0.05))
                                .collect();
                            last_pol = ps.clone();
                            let total: f64 = ps.iter().sum();
                            let mut d = (rng.next() as f64 / u64::MAX as f64) * total;
                            let mut pick = nact - 1;
                            for (i, &p) in ps.iter().enumerate() {
                                if d < p {
                                    pick = i;
                                    break;
                                }
                                d -= p;
                            }
                            pick
                        } else if rng.below(3) < 2 {
                            let (w, t) = bin0
                                .map(|b| {
                                    (
                                        bwins.get(&b).map(|v| v.as_slice()),
                                        btries.get(&b).map(|v| v.as_slice()),
                                    )
                                })
                                .unwrap_or((None, None));
                            Self::learned_act(
                                &mut rng,
                                nact,
                                w.unwrap_or(&gwins),
                                t.unwrap_or(&gtries),
                            )
                        } else {
                            rng.below(nact)
                        };
                    }
                    // Macro replay overrides stickiness AND resampling,
                    // stored prefixes are followed verbatim. On a goal
                    // launch an exhausted prefix CHAINS into the landed
                    // bin's banked route, multi-hop planning over the
                    // archive's demonstrated transitions, `rused`
                    // bounding the walk.
                    if ri >= rseq.len() && gpos.is_some() && rused.len() < 8 {
                        if let Some(b) = self.cell_bin(at, pxi, pyi) {
                            if rused.insert(b) {
                                if let Some(r) = best.get(&b) {
                                    rseq.extend_from_slice(&r.1);
                                }
                            }
                        }
                    }
                    if ri < rseq.len() {
                        a = rseq[ri];
                        ri += 1;
                    }
                    todo.push(a);
                }
                let mut won_child: Option<(usize, usize)> = None;
                let mut last_child: Option<(usize, usize)> = None;
                // Goal steering: the candidate nearest the target,
                // produced-children preferred, then any survivor.
                let mut approach_won: Option<(usize, usize, f64)> = None;
                let mut approach_any: Option<(usize, usize, f64)> = None;
                for &a2 in &todo {
                    if self.expanded >= stop || self.done() {
                        break;
                    }
                    let Some(c) = self.expand(at, a2) else {
                        if peek {
                            continue;
                        }
                        break 'roll;
                    };
                    gtries[a2] += 1;
                    if let Some(b) = bin0 {
                        btries.entry(b).or_insert_with(|| vec![0; nact])[a2] += 1;
                    }
                    if let Some(p) = self.wpos.take() {
                        rt.push(p);
                    }
                    let f = self.feats(c);
                    widened |= widen(&mut ranges, &f);
                    let cell = cell_of(&f, self.archive[c].dead, &ranges);
                    feats.push((c, f));
                    // Approach to target, measured before the revisit
                    // gate, backing through a visited cell can be the
                    // min-dist move, and `continue`d children still
                    // deserve a shot at the goal-mode commit.
                    if let Some((gx, gy)) = gpos {
                        if let Some((cx, cy)) = self.semxy(c, pxi, pyi) {
                            let d = (cx - gx).hypot(cy - gy);
                            if approach_any.map_or(true, |a| d < a.2) {
                                approach_any = Some((a2, c, d));
                            }
                        }
                    }
                    let mut step_won = false;
                    // Die on the THIRD revisit of an own-rollout cell,
                    // a failed jump arc drops back through the takeoff
                    // cell once and must be allowed to retry; a true
                    // loop revisits far more than twice. Under
                    // enumeration a looping candidate just loses the
                    // commit. A goal rollout gets slack while it keeps
                    // approaching, working around an obstacle
                    // legitimately re-crosses cells.
                    let lim = if gpos.is_some() {
                        if slot.3 <= 2 {
                            6
                        } else {
                            4
                        }
                    } else {
                        2
                    };
                    if {
                        let e = rseen.entry(cell).or_insert(0);
                        *e += 1;
                        *e
                    } > lim
                    {
                        if peek || steer {
                            continue;
                        }
                        if gpos.is_none() || si >= gmin_si + 8 {
                            break 'roll;
                        }
                    }
                    // Coverage novelty is archive growth too, a banked
                    // `fuzz::set` value (*which* coin, not just the
                    // count) counts as production even when the step
                    // lands in a long-known cell.
                    if self.archive[c].nov > 0 {
                        step_won = true;
                        gained += self.archive[c].nov;
                        last_win = si;
                    }
                    let bin = self.cell_bin(c, pxi, pyi);
                    // Saturated bin? Merge the would-be new cell into the
                    // least-picked existing one, the region accrues the
                    // visit instead of spawning another chosen=0/visits=1
                    // cell. `eff` is the cell this node actually lands in.
                    let eff = if cells.contains_key(&cell) {
                        cell
                    } else {
                        bin.filter(|b| bcrowd.get(b).copied().unwrap_or(0) >= BIN_CAP)
                            .and_then(|b| {
                                bincells
                                    .get(&b)?
                                    .iter()
                                    .min_by_key(|k| cells.get(k).map(|e| e.1).unwrap_or(0))
                                    .copied()
                            })
                            .unwrap_or(cell)
                    };
                    match cells.get_mut(&eff) {
                        None => {
                            cells.insert(cell, (c, 0, 1, rollout));
                            order.push(cell);
                            let sm = &self.archive[c].sem;
                            if let Some(i) = pxi {
                                maxpx = maxpx.max(sm.get(i).copied().unwrap_or(0.0));
                            }
                            if let Some(i) = gi {
                                let g = sm.get(i).copied().unwrap_or(0.0);
                                maxgot = maxgot.max(g);
                                if g > champgot {
                                    champgot = g;
                                    champ = c;
                                }
                            }
                            maxsc = maxsc.max(self.archive[c].score);
                            if let Some(b) = bin {
                                *bcrowd.entry(b).or_default() += 1;
                                *bvisits.entry(b).or_default() += 1;
                                bincells.entry(b).or_default().push(cell);
                            }
                            produced = true;
                            step_won = true;
                            gained += 1;
                            last_win = si;
                            if let Some(w) = &mut self.watch {
                                w.emit(serde_json::json!({
                                    "t": "find", "kind": "cell",
                                    "item": format!("cell {cell:#x} via node {c}"),
                                }));
                            }
                        }
                        Some(e) => {
                            e.2 += 1;
                            if let Some(b) = bin {
                                *bvisits.entry(b).or_default() += 1;
                            }
                            // Progress dominance: a node that reached this
                            // cell with MORE banked progress (count:*) is a
                            // strictly better launchpad (coins pocketed
                            // can't be lost by backtracking) so it takes
                            // the rep slot even over a shorter tape.
                            // Equal progress falls back to shortest tape.
                            let gc = gi
                                .map(|i| self.archive[c].sem.get(i).copied().unwrap_or(0.0))
                                .unwrap_or(0.0);
                            let gr = gi
                                .map(|i| self.archive[e.0].sem.get(i).copied().unwrap_or(0.0))
                                .unwrap_or(0.0);
                            // `Spec.score` and the segment's distinct
                            // `fuzz::set` count are progress axes too,
                            // more banked coins (by id, not just count)
                            // is a strictly better rep.
                            let pc = self.archive[c].score + self.archive[c].mem.sets.len() as f64;
                            let pr =
                                self.archive[e.0].score + self.archive[e.0].mem.sets.len() as f64;
                            if gc > gr
                                || (gc >= gr
                                    && (pc > pr
                                        || (pc >= pr
                                            && self.archive[c].tape.len()
                                                < self.archive[e.0].tape.len())))
                            {
                                e.0 = c;
                                e.3 = rollout;
                                produced = true;
                                step_won = true;
                                gained += 1;
                                last_win = si;
                                if gc > champgot {
                                    champgot = gc;
                                    champ = c;
                                }
                            }
                        }
                    }
                    if step_won {
                        gwins[a2] += 1;
                        if let Some(b) = bin0 {
                            bwins.entry(b).or_insert_with(|| vec![0; nact])[a2] += 1;
                        }
                    }
                    // Logistic step: the action that ran gets θ += lr·(r−p)·φ
                    //, wins raise its rate under scenes like this, losses
                    // push it down. Same credit assignment the bin table
                    // uses, just smoothed over features instead of cells.
                    if !theta.is_empty() && !phi0.is_empty() {
                        let p = Self::pol_rate(&theta[a2], &phi0);
                        let g = 0.4 * (step_won as u8 as f64 - p);
                        for &(i, v) in &phi0 {
                            theta[a2][i as usize] += g * v;
                        }
                    }
                    if let Some((gx, gy)) = gpos {
                        if step_won {
                            if let Some((cx, cy)) = self.semxy(c, pxi, pyi) {
                                let d = (cx - gx).hypot(cy - gy);
                                if approach_won.map_or(true, |a| d < a.2) {
                                    approach_won = Some((a2, c, d));
                                }
                            }
                        }
                    }
                    if step_won && won_child.is_none() {
                        won_child = Some((a2, c));
                    }
                    last_child = Some((a2, c));
                }
                // Commit to the child that produced (else the last
                // tried); for a plain sampled step this is the single
                // candidate. On a goal launch the enumerated steps
                // instead commit to the candidate nearest the target,
                // approach is the point; production still wins ties.
                // No commit = dead end, rollout over.
                let committed = if gpos.is_some() {
                    approach_won
                        .or(approach_any)
                        .map(|(a2, c, _)| (a2, c))
                        .or(won_child)
                        .or(last_child)
                } else {
                    won_child.or(last_child)
                };
                let Some((a2, c)) = committed else {
                    break;
                };
                a = a2;
                if (steer || peek) && gpos.is_some() {
                    holda = Some(a2);
                }
                seq.push(a);
                // Archive-graph edge: `a2` demonstrably moved the
                // launch position's 48px grid cell → this child's,
                // the backward planner's adjacency. (Finer than
                // `cell_bin`: the goal-adjacent graph needs more than
                // a couple of nodes to route through.)
                let pb = |v: usize| {
                    self.semxy(v, pxi, pyi)
                        .map(|(x, y)| ((x / 48.0) as i64, (y / 48.0) as i64))
                };
                if let (Some(fb), Some(tb)) = (pb(at), pb(c)) {
                    if fb != tb {
                        let e = preds.entry(tb).or_default();
                        if e.len() >= 6 {
                            let i = rng.below(e.len());
                            e.swap_remove(i);
                        }
                        e.push((fb, a2));
                    }
                }
                at = c;
            }
            if produced {
                cells.get_mut(&order[ci]).expect("picked cell").3 = rollout;
            }
            // Lane yield: feed this rollout's archive growth back into
            // the explore/exploit bandit that sized the next pick's
            // elite share.
            let li = use_elite as usize;
            lane[li] = lane[li] * 0.98 + gained as f64 * 0.02;
            // Slot yield, archive growth plus a bonus when the rollout
            // banked its launch target (micro wins land in `at` too).
            let banked_goal = goal
                .is_some_and(|(gj, _, _)| self.archive[at].mem.sets.contains(goals[gj].0.as_str()));
            let sy = gained as f64 + if banked_goal { 3.0 } else { 0.0 };
            slot_y[s_pick] = slot_y[s_pick] * 0.92 + sy * 0.08;
            slot_n[s_pick] += 1;
            // Goal yield (MEGA): banking the target pays fully, mere
            // approach pays a trickle, productive targets stay hot,
            // dead ones fade and the pick rotates to the next.
            let gdend = goal.and_then(|(_, gx, gy)| {
                self.semxy(at, pxi, pyi)
                    .map(|(nx, ny)| (nx - gx).hypot(ny - gy))
            });
            // Frame-exact microsearch (finisher): a goal rollout that
            // grazed its target (<48px) without banking replays the
            // approach exactly, beam search over `expand` from the
            // best-approach node, dedup'd by `seen`, each depth ranked
            // nearest-the-goal. The simulator is the model: a few
            // hundred ~100µs frames settles a pickup that sampling
            // keeps grazing. A win is a real archive node with a real
            // tape, rep dominance and the champion chain take it from
            // there.
            let mut mtries = 0usize;
            if let Some((gj, _, _)) = goal {
                let gid = goals[gj].0.as_str();
                if gmin < 48.0 && !self.archive[at].mem.sets.contains(gid) {
                    if let (Some(mroot), Some((gx, gy))) =
                        (gmin_node.filter(|&r| !self.archive[r].dead), gpos)
                    {
                        const MW: usize = 32;
                        const MD: usize = 14;
                        let mstop = (self.expanded + 800).min(stop);
                        let base_sets = self.archive[mroot].mem.sets.len();
                        // Steering already archived all of mroot's
                        // children, expanding mroot directly would
                        // dedup to nothing, so seed the beam with
                        // them; mroot itself stays in to cover any
                        // untried actions.
                        let mut frontier: Vec<usize> = self
                            .archive
                            .iter()
                            .enumerate()
                            .filter(|(i, n)| n.parent == mroot && !n.dead && *i != mroot)
                            .map(|(i, _)| i)
                            .collect();
                        frontier.push(mroot);
                        // A seed may already hold the win, a sibling
                        // the rollout enumeration archived but didn't
                        // commit.
                        let mut micro_win = frontier
                            .iter()
                            .find(|&&sd| self.archive[sd].mem.sets.len() > base_sets)
                            .copied();
                        'micro: for _ in 0..MD {
                            if micro_win.is_some() || self.expanded >= mstop || self.done() {
                                break;
                            }
                            let mut kids: Vec<(f64, usize)> = Vec::new();
                            for &n in &frontier {
                                for a2 in 0..nact {
                                    if self.expanded >= mstop {
                                        break;
                                    }
                                    let Some(c) = self.expand(n, a2) else {
                                        continue;
                                    };
                                    mtries += 1;
                                    // Slim registration so rebins see
                                    // micro children, feats row + cell
                                    // slot (rarely rep material; the
                                    // tape is the point).
                                    let f = self.feats(c);
                                    widened |= widen(&mut ranges, &f);
                                    let cell = cell_of(&f, self.archive[c].dead, &ranges);
                                    feats.push((c, f));
                                    match cells.get_mut(&cell) {
                                        None => {
                                            cells.insert(cell, (c, 0, 1, rollout));
                                            order.push(cell);
                                            let g = gi
                                                .and_then(|i| self.archive[c].sem.get(i))
                                                .copied()
                                                .unwrap_or(0.0);
                                            maxgot = maxgot.max(g);
                                            if g > champgot {
                                                champgot = g;
                                                champ = c;
                                            }
                                            maxsc = maxsc.max(self.archive[c].score);
                                            if let Some(b) = self.cell_bin(c, pxi, pyi) {
                                                *bcrowd.entry(b).or_default() += 1;
                                                bincells.entry(b).or_default().push(cell);
                                            }
                                        }
                                        Some(e) => {
                                            let gc = gi
                                                .map(|i| {
                                                    self.archive[c]
                                                        .sem
                                                        .get(i)
                                                        .copied()
                                                        .unwrap_or(0.0)
                                                })
                                                .unwrap_or(0.0);
                                            let gr = gi
                                                .map(|i| {
                                                    self.archive[e.0]
                                                        .sem
                                                        .get(i)
                                                        .copied()
                                                        .unwrap_or(0.0)
                                                })
                                                .unwrap_or(0.0);
                                            if gc > gr
                                                || (gc >= gr
                                                    && self.archive[c].tape.len()
                                                        < self.archive[e.0].tape.len())
                                            {
                                                e.0 = c;
                                                e.3 = rollout;
                                                if gc > champgot {
                                                    champgot = gc;
                                                    champ = c;
                                                }
                                            }
                                        }
                                    }
                                    // Any newly banked id counts, the
                                    // finish is composition, not just
                                    // this target. A finished game
                                    // (flag, `won`, not a set id)
                                    // counts too.
                                    if self.archive[c].mem.sets.len() > base_sets || self.done() {
                                        micro_win = Some(c);
                                        break 'micro;
                                    }
                                    if !self.archive[c].dead {
                                        let d = self
                                            .semxy(c, pxi, pyi)
                                            .map(|(cx, cy)| (cx - gx).hypot(cy - gy))
                                            .unwrap_or(f64::MAX);
                                        kids.push((d, c));
                                    }
                                }
                            }
                            kids.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                            kids.truncate(MW);
                            frontier = kids.into_iter().map(|(_, c)| c).collect();
                            if frontier.is_empty() {
                                break;
                            }
                        }
                        if let Some(c) = micro_win {
                            gained += 1;
                            at = c;
                        }
                        if let Some(w) = &mut self.watch {
                            w.emit(serde_json::json!({
                                "t": "micro", "id": gid,
                                "ok": micro_win.is_some(), "n": mtries,
                                "d": gmin,
                            }));
                        }
                    }
                }
            }
            if let Some((gj, _, _)) = goal {
                let banked = self.archive[at].mem.sets.contains(goals[gj].0.as_str());
                let out = if banked {
                    1.0
                } else if gdend.zip(gd0).is_some_and(|(e, s)| e < s - 8.0) {
                    0.2
                } else {
                    0.0
                };
                gyield[gj] = gyield[gj] * 0.9 + out * 0.1;
                if !banked {
                    gmiss[gj] += 1;
                }
            }
            // Bank the continuation if this rollout beat the region's
            // incumbent RELIABILITY-weighted, a route whose replays
            // stopped paying (its pockets banked) decays toward a zero
            // bar so any producing continuation takes the slot.
            if let Some(b) = sbin {
                if did_replay {
                    let e = best.get_mut(&b).expect("stored route");
                    e.2 += 1;
                    if gained > 0 {
                        e.3 += 1;
                    }
                }
                let bar = best
                    .get(&b)
                    .map(|e| e.0 as f64 * (e.3 + 1) as f64 / (e.2 + 2) as f64)
                    .unwrap_or(0.0);
                if gained > 0 && gained as f64 > bar {
                    seq.truncate(last_win + 1);
                    if let Some(w) = &mut self.watch {
                        w.emit(serde_json::json!({
                            "t": "route", "bin": [b.0, b.1],
                            "gain": gained, "len": seq.len(),
                        }));
                    }
                    best.insert(b, (gained, seq, 0, 0));
                }
            }
            if let Some(w) = &mut self.watch {
                w.emit(serde_json::json!({
                    "t": "commit", "parent": start, "trail": rt,
                    "landed": at, "cells": order.len(), "gd": gdend,
                    "gm": goal.map(|_| gmin),
                }));
            }
            if widened {
                self.rebin(&feats, &ranges, &mut cells, &mut order);
                fill_grid(self, &cells, &mut bcrowd, &mut bincells);
            }
            // Periodic bin-occupancy snapshot so the GUI can draw the
            // 96px suppression grid, visits are the "walked a
            // gazillion times" counter.
            if rollout % 50 == 0 {
                if let Some(w) = &mut self.watch {
                    let mut bins: Vec<[i64; 4]> = bvisits
                        .iter()
                        .map(|((bx, by), v)| {
                            [
                                *bx,
                                *by,
                                *v as i64,
                                bcrowd.get(&(*bx, *by)).copied().unwrap_or(0) as i64,
                            ]
                        })
                        .collect();
                    bins.sort();
                    w.emit(serde_json::json!({
                        "t": "grid", "bins": bins,
                        "acts": gtries.iter().zip(&gwins)
                            .map(|(t, w)| [*t, *w]).collect::<Vec<_>>(),
                        "pol": last_pol,
                    }));
                }
            }
        }
        self.cells = cells.len();
        // The champion: most `count:` progress, else most `Spec.score`.
        self.best_node = if champgot > 0.0 {
            Some(champ)
        } else {
            self.archive
                .iter()
                .enumerate()
                .filter(|(_, n)| n.score > 0.0)
                .max_by(|(_, a), (_, b)| a.score.total_cmp(&b.score))
                .map(|(i, _)| i)
        };
    }

    /// Node `n`'s cell features: the signed operand gap of every numeric
    /// comparison its path last evaluated (`false`-distance minus
    /// `true`-distance), the program's own predicates pick the state
    /// abstraction, so `car.y < CY` and `px >= FINISH_X` become a coarse
    /// position grid without the explorer knowing what a car is.
    fn feats(&self, n: usize) -> Feats {
        let node = &self.archive[n];
        let mut f: Feats = node
            .mem
            .dist
            .iter()
            .map(|(&(d, k), &(t, fa))| (((d as u64) << 32) | k as u64, fa - t))
            .collect();
        // IJON `cell` paths, position/inventory become part of the
        // cell identity, so "the dead end at mid-left" stops aliasing
        // with "spawn" under the picker.
        for (i, &x) in node.sem.iter().enumerate() {
            f.push(((1u64 << 62) | i as u64, x));
        }
        if FEATS_SNAP {
            f.extend(
                node.snap
                    .features()
                    .into_iter()
                    .enumerate()
                    .map(|(i, x)| ((1u64 << 63) | i as u64, x)),
            );
        }
        f
    }

    /// Rebuild the cell archive under new ranges: shortest tape wins
    /// each cell; selection/visit/productivity counts carry over where
    /// a cell survives.
    fn rebin(
        &self,
        feats: &[(usize, Feats)],
        ranges: &Ranges,
        cells: &mut HashMap<u64, (usize, u32, u32, usize)>,
        order: &mut Vec<u64>,
    ) {
        let old = std::mem::take(cells);
        order.clear();
        for (n, f) in feats {
            let cell = cell_of(f, self.archive[*n].dead, ranges);
            match cells.get_mut(&cell) {
                None => {
                    let stats = old.get(&cell).map_or((0, 0, 0), |e| (e.1, e.2, e.3));
                    cells.insert(cell, (*n, stats.0, stats.1, stats.2));
                    order.push(cell);
                }
                Some(e) if self.archive[*n].tape.len() < self.archive[e.0].tape.len() => e.0 = *n,
                Some(_) => {}
            }
        }
    }

    /// Outcomes still open whose decision was at least evaluated,
    /// nearest (by archive-best distance) first.
    fn open_outcomes(&self) -> Vec<(usize, bool)> {
        let mut out = Vec::new();
        for (d, dec) in self.plan.decisions.iter().enumerate() {
            if dec.conds.is_empty() {
                continue;
            }
            for want in [true, false] {
                if self.covered.contains(&CovItem::Outcome(d, want)) {
                    continue;
                }
                if let Some(x) = self.total.distance(d, want, dec.conj, dec.conds.len()) {
                    out.push((x, d, want));
                }
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.into_iter().map(|(_, d, w)| (d, w)).collect()
    }
}

/// Explore `src` (the full compiled source; `own` bytes are the page's
/// own text, the rest spliced includes) under `spec`.
pub fn explore(
    src: &str,
    own: Option<std::ops::Range<usize>>,
    spec: &Spec,
) -> Result<Explored, String> {
    let plan = coverage::instrument(src, own)?;
    let game = Game::compile_cov(&plan)?;
    explore_on(&plan, src, spec, game, None)
}

/// `explore` with a live event sink, the FUZZ_WATCH JSONL stream
/// (`node`/`commit`/`pick`/`find`/…). Under wasm the sink is a JS
/// callback, so the page's sweep worker streams the search's paths to
/// the UI while the run is still inside the call.
pub fn explore_watch(
    src: &str,
    own: Option<std::ops::Range<usize>>,
    spec: &Spec,
    sink: Box<dyn FnMut(&str)>,
) -> Result<Explored, String> {
    let plan = coverage::instrument(src, own)?;
    let game = Game::compile_cov(&plan)?;
    explore_on(&plan, src, spec, game, Some(sink))
}

/// The wasm lane: same plan, the game compiled to a resumable module
/// and hosted by [`crate::wgame::WasmGame`]. Everything downstream,
/// cells, routes, bandits, detours, is identical; only frame cost
/// changes. Native only, wasmtime can't host inside wasm32.
#[cfg(not(target_arch = "wasm32"))]
pub fn explore_wasm(
    src: &str,
    own: Option<std::ops::Range<usize>>,
    spec: &Spec,
) -> Result<Explored, String> {
    let plan = coverage::instrument(src, own)?;
    let game = crate::wgame::WasmGame::compile_cov(&plan)?;
    explore_on(&plan, src, spec, game, None)
}

/// The search loop, generic over the [`Runner`] backend.
fn explore_on<R: Runner>(
    plan: &coverage::Plan,
    src: &str,
    spec: &Spec,
    mut game: R,
    watch_sink: Option<Box<dyn FnMut(&str)>>,
) -> Result<Explored, String> {
    game.set_rng_seed(spec.seed);
    game.set_nodraw(spec.nodraw);
    game.set_primcap(spec.scene);
    let snap = game.snapshot()?;
    let sem0 = if spec.cells.is_empty() {
        Vec::new()
    } else {
        game.sample(&spec.cells)
            .into_iter()
            .map(|v| v.unwrap_or(0.0))
            .collect()
    };
    let actions = if spec.actions.is_empty() {
        default_actions()
    } else {
        spec.actions.clone()
    };
    // FUZZ_WATCH stream, same JSONL feed the fuzz lane writes. Trail
    // positions come from `spec.cells` when the page declares them
    // (`cell car.x car.y`), else the usual mimo-shaped locals; the
    // score/got columns tag along either way.
    let mut wpaths: Vec<String> = if spec.cells.is_empty() {
        ["w.px", "w.py"].iter().map(|s| s.to_string()).collect()
    } else {
        spec.cells.clone()
    };
    for p in ["w.score", "count:w.got"] {
        if !wpaths.iter().any(|q| q == p) {
            wpaths.push(p.to_string());
        }
    }
    let mut s = Search {
        plan: &plan,
        src,
        spec,
        actions,
        game,
        archive: Vec::new(),
        seen: HashSet::new(),
        covered: HashSet::new(),
        total: Hits::default(),
        witnesses: Vec::new(),
        faults: Vec::new(),
        expanded: 0,
        cells: 0,
        best_node: None,
        watch: match watch_sink {
            Some(sink) => Some(Watch::with_sink(sink, &wpaths)),
            None => Watch::open(&wpaths),
        },
        wpaths,
        wpos: None,
    };
    s.seen.insert(seen_key(&snap, None));
    s.archive.push(Node {
        snap,
        tape: Vec::new(),
        seg: Hits::default(),
        mem: Hits::default(),
        dead: false,
        sem: sem0,
        phi: Vec::new(),
        score: 0.0,
        nov: 0,
        parent: 0,
    });
    s.archive[0].score = s.score_now();
    if let Some(w) = &mut s.watch {
        let row = s.game.sample(&s.wpaths);
        let (px, py) = w.pos(&row);
        w.emit(serde_json::json!({
            "t": "node", "i": 0, "parent": -1, "px": px, "py": py,
            "score": w.val(&row, w.score), "got": w.val(&row, w.got),
            "dead": false, "tlen": 0,
            "kind": "seed",
        }));
    }
    match spec.strategy {
        Strategy::Directed => s.directed(),
        Strategy::GoExplore | Strategy::Hybrid => s.go_explore(spec.budget),
    }
    let found = match &spec.target {
        Some(Target::Fault) => s.faults.first().cloned(),
        Some(t) if s.hit(t) => {
            let want: Vec<CovItem> = match t {
                Target::Outcome { decision, value } => vec![CovItem::Outcome(*decision, *value)],
                Target::Line(l) => plan
                    .points
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.line == *l)
                    .map(|(i, _)| CovItem::Point(i))
                    .collect(),
                Target::Fault => Vec::new(),
            };
            let names: Vec<String> = want.iter().map(|i| s.describe(i)).collect();
            s.witnesses
                .iter()
                .find(|w| names.contains(&w.item))
                .cloned()
        }
        _ => None,
    };
    // The champion's tape, go-Explore tracks it live; the other
    // strategies fall back to the archive's top-`Spec.score` node.
    let best_node = s.best_node.or_else(|| {
        s.archive
            .iter()
            .enumerate()
            .filter(|(_, n)| n.score > 0.0)
            .max_by(|(_, a), (_, b)| a.score.total_cmp(&b.score))
            .map(|(i, _)| i)
    });
    let best = best_node.map(|b| Witness {
        item: format!("best (score {})", s.archive[b].score),
        frames: frames_of(&s.actions, &s.archive[b].tape, s.spec.hold, s.spec.dt),
        tape: s.archive[b].tape.clone(),
        error: None,
    });
    let report = plan.report(src, &s.total);
    let tier = s.game.tier_report().map(|r| {
        let bodies: Vec<TierBody> = r
            .compiled
            .iter()
            .map(|c| TierBody {
                body: c.body.index(),
                name: c.name.clone(),
                source: c.source.map(|loc| match &c.source_file {
                    Some(file) => format!("{}:{}..{}", file, loc.span.start, loc.span.end),
                    None => format!(
                        "file {}:{}..{}",
                        loc.file_id, loc.span.start, loc.span.end
                    ),
                }),
                chunk_ops: c.chunk_ops,
                registers: c.registers,
                shadow_ints: c.shadow_ints,
                shadow_floats: c.shadow_floats,
                flush_sites: c.flush_sites,
                flush_entries: c.flush_entries,
                frozen_ops: r.counts.get(c.body.index()).copied().unwrap_or(0),
                native_ops: r
                    .native_counts
                    .get(c.body.index())
                    .copied()
                    .unwrap_or(0),
                compile_ms: c.compile_time.as_secs_f64() * 1000.0,
                submit_ms: c.submit_elapsed.as_secs_f64() * 1000.0,
                install_ms: c.install_elapsed.as_secs_f64() * 1000.0,
                code_bytes: c.code_size,
                opt_level: c.knobs.opt_level.clone(),
                tier: c.knobs.tier,
            })
            .collect();
        TierSummary {
            inert: r.inert,
            compiled: r.compiled.len(),
            failed: r.failed.len(),
            compile_ms: r.compile_time_total.as_secs_f64() * 1000.0,
            code_bytes: r.compiled.iter().map(|c| c.code_size).sum(),
            interpreted_ops_frozen: bodies.iter().map(|b| b.frozen_ops).sum(),
            interpreted_ops: r.interpreted_ops,
            native_ops: r.native_ops,
            total_ops: r.total_ops,
            requests: r.requests,
            inflight_bodies: r.inflight_bodies,
            dropped_completions: r.dropped_completions,
            backpressure_boundaries: r.backpressure_boundaries,
            hot_counts: r.counts,
            native_counts: r.native_counts,
            bodies,
            failures: r
                .failed
                .into_iter()
                .map(|(body, err)| (body.index(), err))
                .collect(),
        }
    });
    Ok(Explored {
        found,
        witnesses: s.witnesses,
        faults: s.faults,
        expanded: s.expanded,
        states: s.archive.len(),
        cells: s.cells,
        best,
        report,
        hits: s.total,
        tier,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-dimensional racer whose bug fires only when the car crosses
    /// the line on its *second* lap faster than 8, about 30 frames of
    /// held throttle against drag, after a lap's worth of driving.
    const RACER: &str = r#"use game;
struct Car { x: float, v: float, lap: int }
let car = Car { x = 0.0, v = 0.0, lap = 0 };
while !game::quitting() {
    let inp = game::input();
    if inp.held.contains(Key::ArrowRight) {
        car.v += 0.5;
    } else if inp.held.contains(Key::ArrowLeft) {
        car.v -= 0.5;
    }
    car.v = car.v * 0.95;
    car.x += car.v;
    if car.x >= 60.0 {
        car.x = car.x - 60.0;
        car.lap += 1;
        if car.lap >= 2 && car.v > 8.0 {
            panic("finish line crossed over speed");
        }
    }
    if car.x < 0.0 {
        car.x = 0.0;
        car.v = 0.0;
    }
    game::yield_frame();
}
"#;

    fn spec() -> Spec {
        Spec {
            actions: [vec![], vec!["arrowright".into()], vec!["arrowleft".into()]]
                .into_iter()
                .map(Action::Keys)
                .collect(),
            hold: 3,
            depth: 12,
            beam: 6,
            budget: 3000,
            ..Spec::default()
        }
    }

    #[test]
    fn finds_over_speed_finish_and_replays_it() {
        let ex = explore(
            RACER,
            None,
            &Spec {
                target: Some(Target::Fault),
                ..spec()
            },
        )
        .unwrap();
        let bug = ex.found.expect("fault not found");
        assert!(
            bug.error.as_deref().unwrap().contains("over speed"),
            "{bug:?}"
        );
        let s = spec();
        let err = replay(RACER, &s.actions, &bug.tape, s.hold, 0, s.dt).err();
        assert!(err.unwrap().contains("over speed"));
        assert_eq!(bug.frames.len(), bug.tape.len() * s.hold as usize);
    }

    /// A random fuzzer with the same budget almost never holds the
    /// throttle long enough twice, the gap the directed search closes.
    #[test]
    fn random_tapes_rarely_find_it() {
        let s = spec();
        let mut rng = 0x9E37_79B9_7F4A_7C15u64;
        let mut found = 0;
        for _ in 0..200 {
            let tape: Vec<usize> = (0..60)
                .map(|_| {
                    rng ^= rng << 13;
                    rng ^= rng >> 7;
                    rng ^= rng << 17;
                    (rng % 3) as usize
                })
                .collect();
            if replay(RACER, &s.actions, &tape, s.hold, 0, s.dt).is_err() {
                found += 1;
            }
        }
        assert!(found < 5, "random found it {found}/200");
    }

    #[test]
    fn line_target_resolves_to_its_guard() {
        let line = RACER
            .lines()
            .position(|l| l.contains("car.lap += 1"))
            .unwrap()
            + 1;
        let ex = explore(
            RACER,
            None,
            &Spec {
                target: Some(Target::Line(line)),
                ..spec()
            },
        )
        .unwrap();
        let w = ex.found.expect("line not reached");
        let s = spec();
        let g = replay(RACER, &s.actions, &w.tape, 3, 0, s.dt).unwrap();
        assert!(g.steps > 0);
    }

    /// Live-watch harness: Go-Explore over the *real* mimo level (the
    /// docpage's `level` data cell injected as `data()`), streaming
    /// cell picks + rollout trails to FUZZ_WATCH for the watch GUI
    /// (`lina/search/watch.html`, tail mode). `#[ignore]`, it's an
    /// interactive driver, not CI.
    ///
    ///   FUZZ_WATCH=/tmp/mimo-ge.jsonl cargo test -p literate-eval \
    ///     explore_mimo_watch -- --ignored
    #[test]
    #[ignore]
    fn explore_mimo_watch() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
        let mut pages: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for dir in ["games", "lessons", "story", "mel"] {
            let Ok(rd) = std::fs::read_dir(root.join(dir)) else {
                continue;
            };
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()) != Some("lina") {
                    continue;
                }
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    pages.insert(stem.to_lowercase(), std::fs::read_to_string(&p).unwrap());
                }
            }
        }
        const MIMO: &str = include_str!("../../web/games/mimo.lina");
        let src = crate::splice_includes(MIMO, |inc| pages.get(&inc.to_lowercase()).cloned())
            .unwrap_or_else(|missing| panic!("missing includes {missing:?}"));
        let csv = include_str!("../../../lina/search/mimo/level.csv");
        let esc = csv
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n");
        let src = format!(
            "use std::polars::*;\nfn data(name: str) -> DataFrame! {{\n    std::polars::from_csv(\"{esc}\")!\n}}\n{src}"
        );
        // `explore line 338` in page coords, splicing shifts lines, so
        // find `won = true` in the composite source.
        let line = src
            .lines()
            .position(|l| l.contains("won = true"))
            .map(|i| i + 1);
        let k = |ks: &[&str]| Action::Keys(ks.iter().map(|s| s.to_string()).collect());
        let spec = Spec {
            actions: vec![
                k(&[]),
                k(&["arrowup"]),
                k(&["arrowleft"]),
                k(&["arrowright"]),
                k(&["arrowup", "arrowleft"]),
                k(&["arrowup", "arrowright"]),
                k(&[" "]),
            ],
            hold: 4,
            depth: 128,
            budget: std::env::var("FUZZ_WATCH_BUDGET")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(20000),
            seed: 1,
            target: line.map(Target::Line),
            strategy: Strategy::GoExplore,
            // IJON `cell`, position + momentum + pocketed coins fold
            // into the cell key: "standing still here" and "running
            // start here" are different cells, and dead ends
            // accumulate visits against themselves.
            cells: ["w.px", "w.py", "w.vx", "w.vy", "count:w.got"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            elite: 0.5,
            scene: true,
            nodraw: true,
            ..Spec::default()
        };
        let ex = explore(&src, None, &spec).unwrap();
        eprintln!(
            "cells={} states={} found={}",
            ex.cells,
            ex.states,
            ex.found.is_some()
        );
    }

    /// Go-Explore reaches the same rare fault with no target ordering,
    /// the cell archive keeps states that crept closer to `v > 8`.
    #[test]
    fn go_explore_finds_over_speed_finish() {
        let s = Spec {
            target: Some(Target::Fault),
            strategy: Strategy::GoExplore,
            budget: 6000,
            ..spec()
        };
        let ex = explore(RACER, None, &s).unwrap();
        let bug = ex.found.expect("go-explore missed the fault");
        let err = replay(RACER, &s.actions, &bug.tape, s.hold, 0, s.dt).err();
        assert!(err.unwrap().contains("over speed"));
    }

    /// The bundled racer page: a 2-D stadium lap whose planted bug is
    /// the same finish-over-speed panic, a lap (~200 ticks) deep.
    const PAGE: &str = include_str!("../../web/games/racer.lina");

    fn page_spec(strategy: Strategy, budget: usize) -> Spec {
        let k = |ks: &[&str]| Action::Keys(ks.iter().map(|s| s.to_string()).collect());
        Spec {
            actions: vec![
                k(&["arrowup"]),
                k(&["arrowup", "arrowleft"]),
                k(&["arrowup", "arrowright"]),
                k(&["arrowleft"]),
                k(&[]),
            ],
            hold: 6,
            depth: 48,
            beam: 8,
            budget,
            target: Some(Target::Fault),
            strategy,
            ..Spec::default()
        }
    }

    /// A hand-derived tape (pure-pursuit on the centerline, throttle
    /// pinned) proves the page's bug is reachable under this alphabet.
    #[test]
    fn racer_page_bug_is_reachable() {
        let s = page_spec(Strategy::Directed, 0);
        let tape = [
            0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 1, 1, 0, 1, 1, 1, 1, 2, 2, 1, 1, 2, 1, 1, 1, 1, 1,
            1, 1, 1, 2, 2,
        ];
        let err = replay(PAGE, &s.actions, &tape, s.hold, 0, s.dt).err();
        assert!(
            err.as_deref().unwrap_or("").contains("over speed"),
            "{err:?}"
        );
    }

    #[test]
    fn racer_page_explores() {
        let ex = explore(PAGE, None, &page_spec(Strategy::Directed, 600)).unwrap();
        assert!(ex.report.summary.branch.hit >= 6, "{:?}", ex.report.summary);
        assert!(ex.states > 100);
    }

    /// `strategy hybrid` remains an accepted spelling; it runs
    /// Go-Explore and must still bank the page's fault.
    #[test]
    fn hybrid_finds_racer_page_fault() {
        let s = page_spec(Strategy::Hybrid, 30_000);
        let ex = explore(PAGE, None, &s).unwrap();
        let w = ex.found.expect("hybrid finds the over-speed finish");
        let err = replay(PAGE, &s.actions, &w.tape, s.hold, 0, s.dt).err();
        assert!(
            err.as_deref().unwrap_or("").contains("over speed"),
            "{err:?}"
        );
    }

    /// `cargo test -p literate-eval --release racer_page_fault -- --ignored --nocapture`
    ///, how each strategy fares against the page's planted bug.
    #[test]
    #[ignore]
    fn racer_page_fault() {
        for strategy in [Strategy::Directed, Strategy::GoExplore, Strategy::Hybrid] {
            for budget in [8000, 30000, 120000] {
                let t0 = std::time::Instant::now();
                let s = page_spec(strategy, budget);
                let ex = explore(PAGE, None, &s).unwrap();
                eprintln!(
                    "{strategy:?} budget {budget}: found={} tape={:?} states={} cells={} branch={}/{} {:.1}s",
                    ex.found.is_some(),
                    ex.found.as_ref().map(|w| w.tape.len()),
                    ex.states,
                    ex.cells,
                    ex.report.summary.branch.hit,
                    ex.report.summary.branch.total,
                    t0.elapsed().as_secs_f64()
                );
                for d in ex
                    .report
                    .decisions
                    .iter()
                    .filter(|d| d.outcomes.iter().any(|o| !o))
                {
                    eprintln!("    open: line {} {:?} {}", d.line, d.outcomes, d.text);
                }
                if let Some(w) = &ex.found {
                    assert!(replay(PAGE, &s.actions, &w.tape, s.hold, 0, s.dt).is_err());
                    break;
                }
            }
        }
    }

    #[test]
    fn coverage_mode_closes_branches() {
        let ex = explore(RACER, None, &spec()).unwrap();
        let sum = &ex.report.summary;
        // every if outcome except the bug's `true` side is reachable
        // without faulting; the fault itself is recorded
        assert!(sum.branch.hit + 1 >= sum.branch.total, "{sum:?}");
        assert!(!ex.faults.is_empty());
        assert!(ex.witnesses.len() > 10);
    }
}
