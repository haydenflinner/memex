//! AFL++-style coverage-guided fuzzing over a [`Game`]'s input space.
//!
//! Where [`crate::explore`] runs *one* bounded search (beam, A*, or
//! Go-Explore), this module runs the classic AFL++ loop: a persistent
//! corpus of tapes, power-scheduled energy per entry, deterministic
//! then havoc then splice stages, corpus culling, trimming, and
//! cmplog-driven value guidance. All on top of [`crate::coverage`]'s
//! probes and `Game::snapshot` restore, which replaces the fork server
//! with a `memcpy`.
//!
//! The genome is a [`Gene`] tape: per-segment action choice plus
//! optional `hold`/`mouse`/`dt` overrides. Structured, so every splice
//! lands on a frame boundary and every mutant stays a valid input.
//! The oracle is wider than AFL's bitmap: a run is *surprising* when it
//! hits a new coverage item, a new program-state signature, a new
//! downscaled state cell, a new hit-count bucket, a branch-distance
//! record, or a fault. Finding beats minimizing: `trim`/`cmin` only
//! ever touch entries that already earned their slot.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::time::Duration;
use web_time::Instant;

use serde::{Deserialize, Serialize};

use crate::coverage::{self, CmpRec, CovItem, Hits};
use crate::game::{input_to_json, Ev, Game, GameSnap, Input, Key};

// ── genome ──────────────────────────────────────────────────────────

/// One segment of input. An action from the alphabet held `hold`
/// frames, plus per-segment overrides AFL would twiddle in a byte
/// buffer: pointer position/button and frame `dt`. `None`/`0` fields
/// inherit the spec defaults, keeping the common gene 8 bytes of data.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Gene {
    /// Index into `Spec::actions`.
    pub action: u16,
    /// Frames to hold; 0 → `spec.hold`.
    pub hold: u16,
    /// Pointer position override (`None` → hold last).
    pub mouse: Option<(i16, i16)>,
    /// Mouse button state; `None` → carry over.
    pub down: Option<bool>,
    /// Frame delta override in 1/1000 s units; 0 → `1/60`.
    pub dt_ms: u16,
}

impl Gene {
    pub fn new(action: usize) -> Self {
        Gene {
            action: action as u16,
            hold: 0,
            mouse: None,
            down: None,
            dt_ms: 0,
        }
    }

    /// The action index (clamped at eval time).
    pub fn a(&self) -> usize {
        self.action as usize
    }
}

/// A tape as plain action indices. The witness format `explore` and
/// the `sim` cell already speak.
pub fn actions_of(tape: &[Gene]) -> Vec<usize> {
    tape.iter().map(|g| g.a()).collect()
}

/// Per-frame `(Input, events)` for gene `g` after `prev`, resolving the
/// overrides. Same key-diff semantics as `explore`'s segment: edge
/// events ride the first frame only.
fn gene_frames(
    actions: &[crate::explore::Action],
    prev: Option<&Gene>,
    g: &Gene,
    hold: u32,
    mouse: &mut (f64, f64, bool),
) -> Vec<(Input, Vec<Ev>)> {
    let held = actions[g.a() % actions.len().max(1)].held();
    let before: &[String] = prev.map_or(&[], |p| actions[p.a() % actions.len().max(1)].held());
    let n = (if g.hold == 0 { hold } else { g.hold as u32 }).max(1);
    let mut frames = Vec::with_capacity(n as usize);
    for f in 0..n {
        let mut evs = Vec::new();
        if f == 0 {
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
        }
        if let Some((x, y)) = g.mouse {
            if (x as f64, y as f64) != (mouse.0, mouse.1) {
                mouse.0 = x as f64;
                mouse.1 = y as f64;
                evs.push(Ev::MouseMove {
                    x: x.into(),
                    y: y.into(),
                    player: 0,
                });
            }
        }
        if let Some(d) = g.down {
            if d != mouse.2 {
                mouse.2 = d;
                evs.push(if d {
                    Ev::MouseDown {
                        x: mouse.0,
                        y: mouse.1,
                        button: "left".into(),
                        player: 0,
                    }
                } else {
                    Ev::MouseUp {
                        x: mouse.0,
                        y: mouse.1,
                        button: "left".into(),
                        player: 0,
                    }
                });
            }
        }
        frames.push((
            Input {
                held: held.iter().map(|k| Key::from_dom(k)).collect(),
                mouse_x: mouse.0,
                mouse_y: mouse.1,
                mouse_down: mouse.2,
                dt: if g.dt_ms == 0 {
                    1.0 / 60.0
                } else {
                    g.dt_ms as f64 / 1000.0
                },
                ..Default::default()
            },
            evs,
        ));
    }
    frames
}

/// Replay a gene tape against the plain (uninstrumented) page. The
/// checker for "is this find real, or an instrumentation artifact?".
/// Errors are the page's own runtime error; `Ok(())` means the tape
/// ran to exhaustion or `game::quitting`.
pub fn replay_genes(
    src: &str,
    actions: &[crate::explore::Action],
    tape: &[Gene],
    hold: u32,
) -> Result<(), String> {
    let mut g = Game::compile(src)?;
    let mut mouse = (320.0, 240.0, false);
    let mut prev = None;
    for gene in tape {
        for (inp, evs) in gene_frames(actions, prev, gene, hold, &mut mouse) {
            if g.finished {
                return Ok(());
            }
            g.feed_and_frame(inp, evs)?;
        }
        prev = Some(gene);
    }
    Ok(())
}

/// A tape's per-frame `gameFrame` input JSON. Drop-in for `// tape`
/// cells and live replay.
pub fn frames_of_genes(
    actions: &[crate::explore::Action],
    tape: &[Gene],
    hold: u32,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut mouse = (320.0, 240.0, false);
    let mut prev = None;
    for g in tape {
        for (i, e) in gene_frames(actions, prev, g, hold, &mut mouse) {
            out.push(input_to_json(&i, &e).to_string());
        }
        prev = Some(g);
    }
    out
}

// ── spec & report ───────────────────────────────────────────────────

/// AFLFast power schedules, how many havoc evaluations an entry earns
/// per cycle, as a function of times already fuzzed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sched {
    /// AFL's original constant energy.
    #[default]
    Explore,
    /// AFLFast: `2^n_fuzzed`, capped.
    Fast,
    /// AFLFast COE: `2^ceil(log2(n))`.
    Coe,
    /// Quadratic.
    Quad,
    /// Linear.
    Lin,
    /// Favor short/fast entries.
    Exploit,
    /// Favor entries covering rare items.
    Rare,
    /// Rare plus a depth bonus.
    Mmopt,
    /// Alternate explore/seek phases.
    Seek,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FuzzSpec {
    /// Held-key sets, one per action; empty → [`crate::explore::default_actions`].
    #[serde(default)]
    pub actions: Vec<crate::explore::Action>,
    /// Default frames per segment.
    #[serde(default = "d_hold")]
    pub hold: u32,
    /// Segment evaluations total.
    #[serde(default = "d_budget")]
    pub budget: usize,
    #[serde(default)]
    pub seed: u64,
    /// Seed tapes (action indices). Empty → one 24-length random tape.
    #[serde(default)]
    pub seeds: Vec<Vec<usize>>,
    /// Power schedule.
    #[serde(default)]
    pub schedule: Sched,
    /// Walk the deterministic stages on each new queue entry once.
    #[serde(default = "d_true")]
    pub deterministic: bool,
    /// Run splice rounds when havoc stalls.
    #[serde(default = "d_true")]
    pub splice: bool,
    /// Trim entries that earned a slot (coverage-preserving).
    #[serde(default = "d_true")]
    pub trim: bool,
    /// Tape-length cap for inserts/growth.
    #[serde(default = "d_maxlen")]
    pub max_len: usize,
    /// MOpt particle swarm over the havoc operators.
    #[serde(default = "d_true")]
    pub mopt: bool,
    /// Pacemaker: entries already havoc-fuzzed skip the det stage.
    #[serde(default = "d_true")]
    pub pacemaker: bool,
    /// Differential taint probing on det-stage entries.
    #[serde(default = "d_true")]
    pub taint: bool,
    /// Parallel lanes. 0 or 1 runs a single fuzzer.
    #[serde(default)]
    pub lanes: usize,
    /// Skip draw-list construction: `game::draw`/`draw_in` skip their
    /// scene walk and prim pushes drop, branch coverage still
    /// records. Opt-in for exploration-first campaigns on draw-heavy
    /// pages (the screen oracle disables, no draws to distinguish).
    #[serde(default)]
    pub nodraw: bool,
    /// Sim nodes. ≥2 makes the genome a `sim::TapeEv` *schedule* over
    /// a coverage-instrumented [`crate::sim::Sim`] instead of a `Gene`
    /// tape over one `Game` (see `simfuzz`).
    #[serde(default)]
    pub nodes: usize,
    /// Wire weather the multi-node seed runs record under, delivery
    /// delay/jitter/dups/drops are part of what the tape's `del`
    /// positions encode.
    #[serde(default)]
    pub policy: crate::sim::Policy,
    /// IJON_SET. `Game::sample` paths whose per-segment values are
    /// appended to the run's cell features: analyst-chosen *data* as
    /// coverage. `cell w.px w.py` is the paper's maze annotation,
    /// a position never visited before reads as a new cell.
    #[serde(default)]
    pub cell: Vec<String>,
    /// IJON_STATE. `Game::sample` paths whose binned end-of-run
    /// values tag every novelty key. The same coverage under a
    /// different sampled state counts again: `state w.score`
    /// re-explores the program once per coin-count.
    #[serde(default)]
    pub state: Vec<String>,
    /// IJON_MAX, per-slot hill climbing (the maxmap). A run that
    /// improves a slot earns a corpus slot and a `FindKind::Max`
    /// find; the scheduler draws slot-best entries at `maxmix`.
    #[serde(default)]
    pub max: Vec<MaxRule>,
    /// Percent of queue picks drawn from the maxmap's slot-best
    /// entries instead of the AFL pick. `IJON_SCHEDULE_MAXMAP`.
    #[serde(default = "d_maxmix")]
    pub maxmix: u8,
}

/// One `max`/`min` annotation: optimize a sampled value, optionally
/// per slot of another sampled value. `max w.px by w.py/64` is the
/// paper's `IJON_MAX(player_y, player_x)`. The furthest-right run
/// at each ~64px altitude is kept and fuzzed on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaxRule {
    /// `Game::sample` path to optimize, `w.px`, `count:w.got.*`.
    pub path: String,
    /// `Game::sample` path choosing the slot this rule competes in;
    /// `None` → one global slot.
    #[serde(default)]
    pub slot: Option<String>,
    /// Slot bin quantum, `by w.py/64` → 64.0; `<= 0` → 16.
    #[serde(default)]
    pub quantum: f64,
    /// Minimize instead of maximize (the paper's `IJON_MAX(-x)`).
    #[serde(default)]
    pub min: bool,
}

/// The spec's annotation lines resolved to `sample` columns. Paths
/// are dedup'd into one list the target samples once per segment;
/// `Ann` maps columns back to their roles.
#[derive(Default)]
struct Ann {
    /// `paths` columns appended to `Run::feats` (IJON_SET).
    cell_cols: Vec<usize>,
    /// `paths` columns forming the state context (IJON_STATE).
    state_cols: Vec<usize>,
    /// Rules as `(value col, slot col, quantum, min, display)`.
    rules: Vec<(usize, Option<usize>, f64, bool, String)>,
}

impl Ann {
    fn of(spec: &FuzzSpec) -> (Ann, Vec<String>) {
        let mut paths: Vec<String> = Vec::new();
        let mut col = |p: &str| -> usize {
            match paths.iter().position(|x| x == p) {
                Some(i) => i,
                None => {
                    paths.push(p.to_string());
                    paths.len() - 1
                }
            }
        };
        let mut ann = Ann::default();
        for p in &spec.cell {
            ann.cell_cols.push(col(p));
        }
        for p in &spec.state {
            ann.state_cols.push(col(p));
        }
        for r in &spec.max {
            ann.rules.push((
                col(&r.path),
                r.slot.as_deref().map(|p| col(p)),
                if r.quantum > 0.0 { r.quantum } else { 16.0 },
                r.min,
                format!("{} {}", if r.min { "min" } else { "max" }, r.path),
            ));
        }
        (ann, paths)
    }
}

/// Feature-key tags for analyst paths. Clear of the `(decision <<
/// 32) | leaf` keys coverage probes produce.
const FEAT_USER: u64 = 1 << 62;
const FEAT_CTX: u64 = 2 << 62;

fn d_hold() -> u32 {
    4
}
fn d_budget() -> usize {
    20000
}
fn d_maxlen() -> usize {
    256
}
fn d_maxmix() -> u8 {
    50
}
fn d_true() -> bool {
    true
}

impl Default for FuzzSpec {
    fn default() -> Self {
        FuzzSpec {
            actions: Vec::new(),
            hold: d_hold(),
            budget: d_budget(),
            seed: 0,
            seeds: Vec::new(),
            schedule: Sched::Explore,
            deterministic: true,
            splice: true,
            trim: true,
            max_len: d_maxlen(),
            mopt: true,
            pacemaker: true,
            taint: true,
            lanes: 0,
            nodraw: false,
            nodes: 0,
            policy: crate::sim::Policy::default(),
            cell: Vec::new(),
            state: Vec::new(),
            max: Vec::new(),
            maxmix: d_maxmix(),
        }
    }
}

/// One saved run. A tape that earned its slot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Find {
    /// What made it interesting (`new outcome if L7 → true`,
    /// `new state sig`, `fault: …`).
    pub item: String,
    /// Which oracle fired.
    pub kind: FindKind,
    /// The raw coverage item when the find is coverage-shaped, the
    /// gutter maps it back to a line/decision.
    #[serde(default)]
    pub item_cov: Option<CovItem>,
    /// Action indices, replays via `explore::replay`.
    pub tape: Vec<usize>,
    /// Full genes, replays via [`frames_of_genes`] / [`run`].
    pub genes: Vec<Gene>,
    /// Per-frame `gameFrame` input JSON.
    pub frames: Vec<String>,
    /// Multi-node witness, `sim::tape` lines; replays via
    /// [`crate::sim::Sim::replay`] / the `// simtape` cell format.
    /// `Some` only on finds a `Sim` target produced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simtape: Option<Vec<String>>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FindKind {
    /// New coverage item.
    Cov,
    /// New program-state signature.
    State,
    /// New downscaled state cell.
    Cell,
    /// New hit-count bucket on a known item.
    Bucket,
    /// New point→point transition, the edge bitmap.
    Edge,
    /// Best-ever branch distance improved.
    Dist,
    /// A maxmap slot improved (IJON_MAX).
    Max,
    /// A runtime fault.
    Fault,
}

#[derive(Debug, Clone, Serialize)]
pub struct Fuzzed {
    /// Every find, in discovery order.
    pub finds: Vec<Find>,
    pub faults: Vec<Find>,
    /// The minimized corpus, cmin set-cover over final coverage.
    pub corpus: Vec<Find>,
    /// Segment evaluations spent.
    pub evals: usize,
    /// Distinct coverage items seen.
    pub items: usize,
    /// Distinct program states seen.
    pub states: usize,
    /// Maxmap slots discovered, the IJON_MAX annotation surface.
    pub slots: usize,
    /// Report over the union of all hits.
    pub report: coverage::CovReport,
}

// ── rng ─────────────────────────────────────────────────────────────

/// SplitMix64/xorshift. The fuzzer's only randomness; a `FuzzSpec.seed`
/// plus this stream makes a whole campaign replayable.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    pub fn f(&mut self) -> f64 {
        self.next() as f64 / u64::MAX as f64
    }
}

// ── oracle ──────────────────────────────────────────────────────────

/// Hit-count bucketing. AFL's map buckets: a stmt hit 40× is a
/// different run than one hit 4×.
fn bucket(n: u64) -> u8 {
    match n {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 3,
        4..=7 => 4,
        8..=15 => 5,
        16..=31 => 6,
        32..=127 => 7,
        _ => 8,
    }
}

/// AFL's `has_new_bits` + the wider "surprising state" senses. Cheap
/// counters first; the `kind` on a `Find` names what fired.
#[derive(Default, Serialize, Deserialize)]
struct Oracle {
    /// Items ever covered.
    items: HashSet<CovItem>,
    /// `(point|dec, bucket)` ever seen, hit-count novelty.
    buckets: HashSet<(u64, u8)>,
    /// Program-state signatures ever seen (`GameSnap::sig`), plus the
    /// position bucket so the same state *at a new depth* still counts.
    sigs: HashSet<u64>,
    /// Downscaled state cells (Go-Explore binning).
    cells: HashSet<u64>,
    /// Point→point transitions observed, the edge bitmap, keyed
    /// `(ctx, prev, cur, count-bucket)`: AFL's cell is the edge hit
    /// count bucketed, so a coin-pickup edge firing 8/16/32× is fresh
    /// coverage each time. `state` re-derives it per context.
    edges: HashSet<(u64, usize, usize, u8)>,
    /// Feature ranges for cell binning, widened like explore's.
    ranges: HashMap<u64, (f64, f64)>,
    /// Best branch distance per leaf, a record is a find.
    dist: BTreeMap<(usize, usize), (f64, f64)>,
    /// Fault texts already kept.
    faults: HashSet<String>,
    /// The spec's `cell`/`state`/`max` lines as sample columns,
    /// rebuilt from the spec on resume, like every other set here.
    #[serde(skip)]
    ann: Ann,
    /// IJON's second queue: `(rule, slot)` → `(best value, corpus
    /// entry)` — `usize::MAX` until a winning run lands the slot.
    /// Rebuilt by `observe` as the corpus replays. `BTreeMap` — the
    /// `max_pick` draw indexes into iteration order, which has to be
    /// replayable.
    #[serde(skip)]
    maxmap: BTreeMap<(usize, u64), (f64, usize)>,
    /// Slots the last `scan` improved, the caller stamps the winning
    /// corpus index in via `claim_max`.
    #[serde(skip)]
    max_wins: Vec<(usize, u64)>,
    /// `(ctx, item)` pairs, iJON_STATE's virtual copies of coverage:
    /// the same item under a different sampled state still counts.
    #[serde(skip)]
    ctx_items: HashSet<(u64, CovItem)>,
}

const CELL_BINS: f64 = 12.0;

impl Oracle {
    /// Resolve the spec's annotations against one run's samples,
    /// before `judge`/`observe`: analyst `cell` values join the
    /// feature list (IJON_SET), `state` values fold into `run.ctx`
    /// (IJON_STATE), and `max` rules update the maxmap, recording
    /// improved slots in `max_wins` for the caller to claim.
    fn scan(&mut self, run: &mut Run) {
        self.max_wins.clear();
        if run.samples.is_empty() {
            return;
        }
        for row in &run.samples {
            for &c in &self.ann.cell_cols {
                if let Some(x) = row[c] {
                    run.feats.push((FEAT_USER | c as u64, x));
                }
            }
        }
        // The paper's instantaneous virtual state, at run granularity:
        // the last segment's sampled values, binned like a cell.
        run.ctx = self.ctx_of(run.samples.last().map_or(&[][..], |r| &r[..]));
        // Best value each (rule, slot) reached anywhere in the run.
        // IJON_MAX's shared maxmap.
        let mut best: BTreeMap<(usize, u64), f64> = BTreeMap::new();
        for row in &run.samples {
            for (ri, &(vc, sc, q, min, _)) in self.ann.rules.iter().enumerate() {
                let Some(mut v) = row[vc] else { continue };
                if min {
                    v = -v;
                }
                let sk = sc.map_or(0, |c| {
                    row[c].map_or(u64::MAX, |x| (x / q).floor() as i64 as u64)
                });
                let e = best.entry((ri, sk)).or_insert(v);
                *e = e.max(v);
            }
        }
        for ((ri, sk), v) in best {
            match self.maxmap.entry((ri, sk)) {
                std::collections::btree_map::Entry::Occupied(mut e) if v > e.get().0 => {
                    e.get_mut().0 = v;
                    self.max_wins.push((ri, sk));
                }
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert((v, usize::MAX));
                    self.max_wins.push((ri, sk));
                }
                _ => {}
            }
        }
    }

    /// `state` columns binned over observed ranges into one context
    /// hash. 0 when the spec asks for none (keys stay as before).
    fn ctx_of(&mut self, row: &[Option<f64>]) -> u64 {
        if self.ann.state_cols.is_empty() {
            return 0;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for &c in &self.ann.state_cols {
            let Some(x) = row.get(c).copied().flatten() else {
                continue;
            };
            let k = FEAT_CTX | c as u64;
            let (lo, hi) = *self.ranges.entry(k).or_insert((x, x));
            let w = (hi - lo).max(1e-9);
            let b = (((x - lo) / w) * CELL_BINS).floor().min(CELL_BINS - 1.0) as i8;
            (k, b).hash(&mut h);
        }
        h.finish()
    }

    /// Stamp the corpus index that produced the pending max wins.
    /// Returns `(rule, slot, new best)` per claimed slot, the watch
    /// stream surfaces them as `max` events.
    fn claim_max(&mut self, entry: usize) -> Vec<(usize, u64, f64)> {
        let mut out = Vec::with_capacity(self.max_wins.len());
        for &(ri, sk) in &self.max_wins {
            if let Some(e) = self.maxmap.get_mut(&(ri, sk)) {
                e.1 = entry;
                out.push((ri, sk, e.0));
            }
        }
        self.max_wins.clear();
        out
    }

    /// A random maxmap slot's best entry — IJON's second queue.
    fn max_pick(&self, rng: &mut Rng) -> Option<usize> {
        let n = self.maxmap.values().filter(|e| e.1 != usize::MAX).count();
        if n == 0 {
            return None;
        }
        let i = rng.below(n);
        self.maxmap
            .values()
            .filter(|e| e.1 != usize::MAX)
            .nth(i)
            .map(|e| e.1)
    }

    /// Classify a finished run. Returns the *first* reason it earns a
    /// slot; a run can earn several, the engine records them all.
    fn judge(
        &mut self,
        run: &mut Run,
        describe: &dyn Fn(&CovItem) -> String,
    ) -> Vec<(FindKind, String, Option<CovItem>)> {
        self.scan(run);
        let mut why = Vec::new();
        if let Some(e) = &run.fault {
            if self.faults.insert(e.clone()) {
                why.push((
                    FindKind::Fault,
                    format!("fault: {}", e.lines().next().unwrap_or("")),
                    None,
                ));
            }
        }
        let ctx = run.ctx;
        for it in run.hits.items() {
            // IJON_STATE: a new item (or a known item under a state
            // context never seen) both read as new coverage.
            let raw_new = self.items.insert(it.clone());
            let ctx_new = ctx != 0 && self.ctx_items.insert((ctx, it.clone()));
            if raw_new || ctx_new {
                why.push((FindKind::Cov, describe(&it), Some(it)));
            }
        }
        for (i, &n) in run.hits.points.iter().enumerate() {
            if n > 0 && self.buckets.insert((i as u64 ^ ctx, bucket(n))) {
                why.push((FindKind::Bucket, format!("bucket {i} ×{}", bucket(n)), None));
            }
        }
        for (d, dh) in run.hits.decs.iter().enumerate() {
            for (v, n) in [(true, dh.t), (false, dh.f)] {
                if n > 0
                    && self
                        .buckets
                        .insert((((d as u64) << 32 | 1 << 31 | v as u64) ^ ctx, bucket(n)))
                {
                    why.push((
                        FindKind::Bucket,
                        format!("dec {d} {v} ×{}", bucket(n)),
                        None,
                    ));
                }
            }
        }
        for (pos, &sig) in run.sigs.iter().enumerate() {
            let k = sig ^ ((pos as u64 / 8) << 56).rotate_left(11);
            if self.sigs.insert(k) {
                why.push((FindKind::State, format!("new state @{pos}"), None));
            }
        }
        // What the last drawn frame looked like, sweep's screen dedup,
        // catches "different picture, same VM heap" divergences.
        let k = run.prims_sig ^ 0xa11c_e55e_2d7e_f11e;
        if run.prims_sig != 0 && self.sigs.insert(k) {
            why.push((FindKind::State, format!("new screen {k:#x}"), None));
        }
        for (&k, &(t, f)) in &run.hits.dist {
            match self.dist.get_mut(&k) {
                Some(e) if t < e.0 || f < e.1 => {
                    e.0 = e.0.min(t);
                    e.1 = e.1.min(f);
                    why.push((
                        FindKind::Dist,
                        format!("dist ({},{}) → {:.3}", k.0, k.1, t.min(f)),
                        None,
                    ));
                }
                None => {
                    self.dist.insert(k, (t, f));
                }
                _ => {}
            }
        }
        for (&e, &n) in &run.hits.edges {
            if self.edges.insert((ctx, e.0, e.1, bucket(n))) {
                why.push((
                    FindKind::Edge,
                    format!("edge {}→{} ×{}", e.0, e.1, bucket(n)),
                    Some(CovItem::Point(e.1)),
                ));
            }
        }
        if let Some(c) = self.cell(&run.feats) {
            why.push((FindKind::Cell, format!("new cell {c:#x}"), None));
        }
        for &(ri, sk) in &self.max_wins {
            let (v, _) = self.maxmap[&(ri, sk)];
            let (_, _, _, min, ref disp) = self.ann.rules[ri];
            let v = if min { -v } else { v };
            let slot = if self.ann.rules[ri].1.is_some() {
                format!(" slot {sk}")
            } else {
                String::new()
            };
            why.push((FindKind::Max, format!("{disp} → {v:.2}{slot}"), None));
        }
        why
    }

    /// Update every set from a run without reporting, corpus absorb
    /// (parallel sync / resume) restores the oracle deterministically.
    fn observe(&mut self, run: &mut Run) {
        self.scan(run);
        if let Some(e) = &run.fault {
            self.faults.insert(e.clone());
        }
        let ctx = run.ctx;
        for it in run.hits.items() {
            self.items.insert(it.clone());
            if ctx != 0 {
                self.ctx_items.insert((ctx, it));
            }
        }
        for (i, &n) in run.hits.points.iter().enumerate() {
            if n > 0 {
                self.buckets.insert((i as u64 ^ ctx, bucket(n)));
            }
        }
        for (d, dh) in run.hits.decs.iter().enumerate() {
            for (v, n) in [(true, dh.t), (false, dh.f)] {
                if n > 0 {
                    self.buckets
                        .insert((((d as u64) << 32 | 1 << 31 | v as u64) ^ ctx, bucket(n)));
                }
            }
        }
        for (pos, &sig) in run.sigs.iter().enumerate() {
            self.sigs
                .insert(sig ^ ((pos as u64 / 8) << 56).rotate_left(11));
        }
        if run.prims_sig != 0 {
            self.sigs.insert(run.prims_sig ^ 0xa11c_e55e_2d7e_f11e);
        }
        for (&k, &(t, f)) in &run.hits.dist {
            let e = self.dist.entry(k).or_insert((f64::INFINITY, f64::INFINITY));
            e.0 = e.0.min(t);
            e.1 = e.1.min(f);
        }
        self.edges.extend(
            run.hits
                .edges
                .iter()
                .map(|(&e, &n)| (ctx, e.0, e.1, bucket(n))),
        );
        self.cell(&run.feats);
    }

    fn cell(&mut self, feats: &[(u64, f64)]) -> Option<u64> {
        if feats.is_empty() {
            return None;
        }
        let mut grew = false;
        for &(k, x) in feats {
            let e = self.ranges.entry(k).or_insert_with(|| {
                grew = true;
                (x, x)
            });
            e.0 = e.0.min(x);
            e.1 = e.1.max(x);
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for &(k, x) in feats {
            let (lo, hi) = self.ranges[&k];
            let w = (hi - lo).max(1e-9);
            let b = (((x - lo) / w) * CELL_BINS).floor().min(CELL_BINS - 1.0) as i8;
            (k, b).hash(&mut h);
        }
        let cell = h.finish();
        if self.cells.insert(cell) {
            Some(cell)
        } else {
            let _ = grew;
            None
        }
    }
}

// ── runner ──────────────────────────────────────────────────────────

/// One evaluated tape.
pub struct Run {
    pub(crate) hits: Hits,
    /// Program-state signature after each segment, the "did we visit a
    /// new world" oracle.
    pub(crate) sigs: Vec<u64>,
    /// Cell material: comparison-gap features (like explore's feats)
    /// plus the final state's numbers.
    pub(crate) feats: Vec<(u64, f64)>,
    pub(crate) fault: Option<String>,
    /// Final frame's draw-list signature — sweep's screen dedup.
    pub(crate) prims_sig: u64,
    /// `cov::cmp` operands tagged by segment, the taint prober
    /// compares per-site streams across perturbations, restricted to
    /// segments the run actually replayed.
    pub(crate) cmps: Vec<(usize, CmpRec)>,
    /// The spec's annotation paths sampled once per segment
    /// (aligned with `sigs`), empty unless the spec carries
    /// `cell`/`state`/`max` lines.
    pub(crate) samples: Vec<Vec<Option<f64>>>,
    /// The `state` context `Oracle::scan` folds into novelty keys.
    pub(crate) ctx: u64,
}

/// Where eval time goes. Cheap `Instant` pairs per phase, read by the
/// `fuzz_profile` bench (and `Fuzzer::prof`) instead of guessing.
#[derive(Default, Debug)]
pub struct Prof {
    pub restore: Duration,
    pub frames: Duration,
    pub hits: Duration,
    pub snap: Duration,
    pub sig: Duration,
    pub segs: usize,
}

/// Cumulative hit counters kept beside each cached snapshot. AFL
/// counts hits over the *whole run*, a child tape that shares a long
/// prefix still counts its prefix's pickups toward the bucket, so
/// the prefix's counters ride the cache and seed the next run's
/// `Hits` (presence-only state like `rows`/`dist` stays tail-relative:
/// the parent already recorded it).
struct Counts {
    pts: Vec<u64>,
    dcs: Vec<(u64, u64)>,
    eds: BTreeMap<(usize, usize), u64>,
}

impl Counts {
    fn of(h: &Hits) -> Self {
        Counts {
            pts: h.points.clone(),
            dcs: h.decs.iter().map(|d| (d.t, d.f)).collect(),
            eds: h.edges.clone(),
        }
    }
}

/// Drives one instrumented `Game`. Remembers the last tape's per-segment
/// snapshots so a mutated tape replays only its changed suffix. The
/// interpreter's answer to AFL's persistent mode.
struct Runner {
    game: Game,
    actions: Vec<crate::explore::Action>,
    hold: u32,
    /// `GameIo.nodraw`, the screen oracle needs the flag too: with no
    /// prims ever drawn, a computed `sig_of(&[])` constant would read
    /// as one bogus novelty. `prims_sig` is 0 (the "no data" sentinel).
    nodraw: bool,
    /// The untouched start state, every run restores here first.
    root: GameSnap,
    /// Per-segment snapshots of the last run, `cache[i]` is the state
    /// after segment `i`, so a tape sharing a prefix replays only its
    /// changed suffix. The `Counts` are the cumulative counters at the
    /// same point, the restore's head start toward whole-run buckets.
    cache: Vec<(GameSnap, Counts)>,
    cache_tape: Vec<Gene>,
    /// The spec's annotation `sample` paths, `cell`/`state`/`max`
    /// lines resolved to one list, empty when the spec has none.
    paths: Vec<String>,
    evals: usize,
    prof: Prof,
}

impl Runner {
    /// Drop the prefix cache, a baseline run that must measure the
    /// whole tape (taint probing) can't ride a cached prefix.
    fn invalidate(&mut self) {
        self.cache.clear();
        self.cache_tape.clear();
    }

    fn run(&mut self, tape: &[Gene]) -> Run {
        // Longest shared prefix with the cached run → restore there.
        let mut from = 0;
        while from < tape.len()
            && from < self.cache_tape.len()
            && tape[from] == self.cache_tape[from]
        {
            from += 1;
        }
        let i0 = from.min(self.cache.len());
        let mut i = i0;
        let rt = Instant::now();
        if i0 > 0 {
            if self.game.restore(&self.cache[i0 - 1].0).is_err() {
                i = 0;
            }
        }
        if i == 0 && self.game.restore(&self.root).is_err() {
            // restore only fails on values that can't leave the heap,
            // a root restore right after compile can't hit that.
        }
        self.prof.restore += rt.elapsed();
        let mut mouse = (320.0, 240.0, false);
        let mut prev = i.checked_sub(1).map(|j| tape[j]);
        // Reconstruct the pointer state at the restore point, the
        // cached snapshots don't know where the fuzzer's mouse was.
        for g in &tape[..i] {
            if let Some((x, y)) = g.mouse {
                mouse.0 = x as f64;
                mouse.1 = y as f64;
            }
            if let Some(d) = g.down {
                mouse.2 = d;
            }
        }
        let mut hits = Hits::default();
        // Whole-run counting: the restore point's cumulative counters
        // seed `hits`, so count buckets measure the whole tape like
        // AFL, not just the re-executed suffix.
        if i > 0 {
            let c = &self.cache[i - 1].1;
            hits.points = c.pts.clone();
            hits.edges = c.eds.clone();
            hits.decs = c
                .dcs
                .iter()
                .map(|&(t, f)| coverage::DecHits {
                    t,
                    f,
                    rows: BTreeSet::new(),
                })
                .collect();
        }
        let mut sigs = Vec::new();
        let mut feats = Vec::new();
        let mut samples = Vec::new();
        let mut fault = None;
        let mut last_prims: Vec<crate::DrawPrim> = Vec::new();
        let mut cmps: Vec<(usize, CmpRec)> = Vec::new();
        self.game.take_hits();
        self.game.take_cmps();
        while i < tape.len() {
            self.evals += 1;
            let mut err = None;
            for (inp, evs) in gene_frames(
                &self.actions,
                prev.as_ref(),
                &tape[i],
                self.hold,
                &mut mouse,
            ) {
                if self.game.finished {
                    break;
                }
                let ft = Instant::now();
                match self.game.feed_and_frame(inp, evs) {
                    Ok(prims) => last_prims = prims,
                    Err(e) => {
                        err = Some(e);
                        self.prof.frames += ft.elapsed();
                        break;
                    }
                }
                self.prof.frames += ft.elapsed();
            }
            let ht = Instant::now();
            let seg = self.game.take_hits();
            hits.merge(&seg);
            for c in self.game.take_cmps() {
                cmps.push((i, c));
            }
            for (&(d, k), &(t, f)) in &seg.dist {
                feats.push((((d as u64) << 32) | k as u64, f - t));
            }
            self.prof.hits += ht.elapsed();
            self.prof.segs += 1;
            let st = Instant::now();
            let s = self.game.snapshot();
            self.prof.snap += st.elapsed();
            if let Ok(s) = s {
                let gt = Instant::now();
                sigs.push(s.sig());
                self.prof.sig += gt.elapsed();
                if i >= self.cache.len() {
                    self.cache.push((s, Counts::of(&hits)));
                } else {
                    self.cache[i] = (s, Counts::of(&hits));
                }
            }
            if !self.paths.is_empty() {
                samples.push(self.game.sample(&self.paths));
            }
            if let Some(e) = err {
                fault = Some(e);
                break;
            }
            prev = Some(tape[i]);
            i += 1;
        }
        self.cache_tape = tape.to_vec();
        self.cache.truncate(i);
        Run {
            hits,
            sigs,
            feats,
            fault,
            prims_sig: if self.nodraw { 0 } else { sig_of(&last_prims) },
            cmps,
            samples,
            ctx: 0,
        }
    }
}

/// Hash of a draw list. Same trick as `sweep`'s screen dedup.
fn sig_of(prims: &[crate::DrawPrim]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(prims)
        .unwrap_or_default()
        .hash(&mut h);
    h.finish()
}

// ── corpus ──────────────────────────────────────────────────────────

struct Entry<E> {
    tape: Vec<E>,
    hits: Hits,
    items: HashSet<CovItem>,
    /// Segments of wall time relative to siblings, the perf_score
    /// stand-in: shorter tapes are cheaper to fuzz.
    len: usize,
    n_fuzzed: u64,
    depth: usize,
    favored: bool,
    det_done: bool,
}

/// For each coverage item, mark the shortest entry covering it.
/// AFL's `cull_queue` favored marking.
fn cull_favored<E>(corpus: &mut [Entry<E>]) {
    let mut best: HashMap<CovItem, usize> = HashMap::new();
    for (i, e) in corpus.iter().enumerate() {
        for it in &e.items {
            match best.get(it) {
                None => {
                    best.insert(it.clone(), i);
                }
                Some(&b) if corpus[b].len > e.len => {
                    best.insert(it.clone(), i);
                }
                _ => {}
            }
        }
    }
    for e in corpus.iter_mut() {
        e.favored = false;
    }
    for (_, i) in best {
        corpus[i].favored = true;
    }
}

/// afl-cmin: greedy rarity-weighted set cover over the corpus's items.
/// Returns indexes of the minimal covering entries.
fn cmin<E>(corpus: &[Entry<E>]) -> Vec<usize> {
    let mut freq: HashMap<CovItem, usize> = HashMap::new();
    for e in corpus {
        for it in &e.items {
            *freq.entry(it.clone()).or_default() += 1;
        }
    }
    let mut uncovered: HashSet<CovItem> = freq.keys().cloned().collect();
    let mut picked = Vec::new();
    let mut avail: HashSet<usize> = (0..corpus.len()).collect();
    while !uncovered.is_empty() {
        let Some(&bi) = avail.iter().max_by(|&&a, &&b| {
            let score = |i: usize| -> f64 {
                corpus[i]
                    .items
                    .iter()
                    .filter(|it| uncovered.contains(*it))
                    .map(|it| 1.0 / *freq.get(it).unwrap_or(&1) as f64)
                    .sum::<f64>()
                    - corpus[i].len as f64 / 1e6
            };
            score(a).total_cmp(&score(b))
        }) else {
            break;
        };
        avail.remove(&bi);
        picked.push(bi);
        for it in &corpus[bi].items {
            uncovered.remove(it);
        }
    }
    picked.sort_unstable();
    picked
}

/// Trim `tape` while it still covers `keep`. Decreasing chunk sizes,
/// afl-tmin style. `run` must evaluate a candidate; `has` reports its
/// item set. Returns the smallest tape still covering `keep`.
fn trim_tape<E: Clone>(
    tape: &[E],
    keep: &HashSet<CovItem>,
    run: &mut dyn FnMut(&[E]) -> Hits,
    budget: &mut usize,
) -> Vec<E> {
    let mut cur = tape.to_vec();
    let mut step = (cur.len() / 2).max(1);
    while step >= 1 && *budget > 0 {
        let mut i = 0;
        while i + step < cur.len() && *budget > 0 {
            let mut cand = cur.clone();
            cand.drain(i..(i + step).min(cur.len()));
            if cand.is_empty() {
                i += step;
                continue;
            }
            *budget -= 1;
            let h = run(&cand);
            let its: HashSet<CovItem> = h.items().into_iter().collect();
            if keep.iter().all(|k| its.contains(k)) {
                cur = cand;
            } else {
                i += step;
            }
        }
        step /= 2;
    }
    cur
}

// ── mutations ───────────────────────────────────────────────────────

/// Constants worth stuffing into a numeric field. AFL's
/// `interesting_8/16/32` plus what `cov::cmp` actually observed.
pub struct Dict {
    pub(crate) consts: BTreeSet<u64>,
    /// Observed `(a, b)` operand pairs for redqueen substitution.
    pub(crate) pairs: Vec<(f64, f64)>,
}

impl Dict {
    pub(crate) fn new() -> Self {
        let mut consts = BTreeSet::new();
        for v in [
            0.0f64, 1.0, -1.0, 2.0, 8.0, 16.0, 60.0, 64.0, 120.0, 240.0, 320.0, 480.0, 640.0,
        ] {
            consts.insert(v.to_bits());
        }
        Dict {
            consts,
            pairs: Vec::new(),
        }
    }

    pub(crate) fn feed(&mut self, cmps: impl IntoIterator<Item = CmpRec>) {
        for c in cmps {
            for v in [c.a, c.b] {
                if v.is_finite() && v.abs() < 1e9 {
                    self.consts.insert(v.to_bits());
                }
            }
            if self.pairs.len() < 1024 {
                self.pairs.push((c.a, c.b));
            }
        }
    }

    pub(crate) fn consts(&self) -> Vec<f64> {
        self.consts.iter().map(|b| f64::from_bits(*b)).collect()
    }
}

const INTEREST_HOLDS: [u16; 8] = [1, 2, 4, 8, 16, 32, 60, 120];
const INTEREST_DT_MS: [u16; 4] = [1, 4, 16, 100];
const ARITH: [i32; 6] = [1, 2, 4, 8, 16, 32];
/// Screen corners/edges, where pointer-reading programs change state.
const MOUSE_SPOTS: [(i16, i16); 5] = [(0, 0), (640, 0), (0, 400), (640, 400), (320, 200)];

fn clamp_hold(h: u16) -> u16 {
    h.clamp(1, 240)
}

/// The deterministic walk. AFL's bitflip/arithmetic/interest/dict
/// stages recast on genes. Calls `emit` with each single-edit mutant.
fn det_mutants(
    tape: &[Gene],
    actions: &[crate::explore::Action],
    dict: &Dict,
    mut emit: impl FnMut(Gene, usize),
) {
    for i in 0..tape.len() {
        let g = tape[i];
        // bitflip-8/8: every action at this position
        for a in 0..actions.len() {
            if a != g.a() {
                let mut m = g;
                m.action = a as u16;
                emit(m, i);
            }
        }
        // arithmetic on hold
        let base = g.hold.max(1);
        for &s in &ARITH {
            for sign in [-1i32, 1] {
                let h = (base as i32 + sign * s).clamp(1, 240) as u16;
                if h != g.hold {
                    let mut m = g;
                    m.hold = h;
                    emit(m, i);
                }
            }
        }
        // interesting holds / dt
        for &h in &INTEREST_HOLDS {
            if h != g.hold {
                let mut m = g;
                m.hold = h;
                emit(m, i);
            }
        }
        for &d in &INTEREST_DT_MS {
            if d != g.dt_ms {
                let mut m = g;
                m.dt_ms = d;
                emit(m, i);
            }
        }
        // pointer spots + dictionary constants as coordinates
        for &(x, y) in &MOUSE_SPOTS {
            if g.mouse != Some((x, y)) {
                let mut m = g;
                m.mouse = Some((x, y));
                emit(m, i);
            }
        }
        for c in dict.consts() {
            let c = c as i16;
            if c < 0 || c > 2000 || g.mouse == Some((c, c)) {
                continue;
            }
            let mut m = g;
            m.mouse = Some((c, c));
            emit(m, i);
        }
        // button toggle
        if g.down != Some(true) {
            let mut m = g;
            m.down = Some(true);
            emit(m, i);
        }
        if g.down != Some(false) && g.down.is_some() {
            let mut m = g;
            m.down = Some(false);
            emit(m, i);
        }
    }
}

/// Draw a havoc operator. An MOpt particle's probability vector
/// when one is set, uniform otherwise.
pub(crate) fn pick_op(rng: &mut Rng, probs: Option<&[f64]>, n_ops: usize) -> usize {
    if let Some(p) = probs {
        let x = rng.f() * p.iter().sum::<f64>();
        let mut acc = 0.0;
        for (i, &w) in p.iter().enumerate() {
            acc += w;
            if x < acc {
                return i.min(n_ops - 1);
            }
        }
        n_ops - 1
    } else {
        rng.below(n_ops)
    }
}

/// One havoc edit, returns a mutated tape. `corpus` feeds the
/// block-graft and splice ops; `dict` feeds value ops.
fn havoc_mutate(
    rng: &mut Rng,
    tape: &[Gene],
    corpus_tapes: &[&[Gene]],
    n_actions: usize,
    dict: &Dict,
    max_len: usize,
    probs: Option<&[f64]>,
) -> Vec<Gene> {
    let mut t = tape.to_vec();
    if t.is_empty() {
        t.push(Gene::new(0));
    }
    // MOpt: an operator draw can come from a particle's probability
    // vector instead of the uniform `below(14)`.
    let pick_op = |rng: &mut Rng| -> usize {
        if let Some(p) = probs {
            let x = rng.f() * p.iter().sum::<f64>();
            let mut acc = 0.0;
            for (i, &w) in p.iter().enumerate() {
                acc += w;
                if x < acc {
                    return i;
                }
            }
            13
        } else {
            rng.below(14)
        }
    };
    let stacks = 2 + rng.below(14);
    for _ in 0..stacks {
        if t.is_empty() {
            t.push(Gene::new(rng.below(n_actions)));
        }
        let n = t.len();
        let i = rng.below(n);
        match pick_op(&mut *rng) {
            // set action
            0 => t[i].action = rng.below(n_actions) as u16,
            // paint a run
            1 => {
                let a = rng.below(n_actions) as u16;
                let k = (1 + rng.below(4)).min(n - i);
                t[i..i + k].iter_mut().for_each(|g| g.action = a);
            }
            // insert random genes
            2 if n < max_len => {
                let k = (1 + rng.below(8)).min(max_len - n);
                let at = rng.below(n + 1);
                for _ in 0..k {
                    t.insert(at, Gene::new(rng.below(n_actions)));
                }
            }
            // delete a slice
            3 if n > 1 => {
                let k = (1 + rng.below(8)).min(n - i);
                t.drain(i..i + k);
            }
            // clone a block elsewhere
            4 if n > 1 && n < max_len => {
                let k = (1 + rng.below(8)).min(n - i).min(max_len - n);
                let block: Vec<Gene> = t[i..i + k].to_vec();
                let at = rng.below(n + 1);
                t.splice(at..at, block);
            }
            // graft a block from a corpus mate (mini-splice)
            5 if !corpus_tapes.is_empty() => {
                let src = corpus_tapes[rng.below(corpus_tapes.len())];
                if !src.is_empty() {
                    let si = rng.below(src.len());
                    let k = (1 + rng.below(8)).min(src.len() - si);
                    let block: Vec<Gene> = src[si..si + k].to_vec();
                    let at = rng.below(t.len() + 1);
                    if t.len() + k <= max_len {
                        t.splice(at..at, block);
                    } else {
                        let e = t.len().min(at + k);
                        t.splice(at..e, block.into_iter().take(e - at));
                    }
                }
            }
            // hold arithmetic
            6 => {
                let s = ARITH[rng.below(ARITH.len())] as i32;
                let sign = if rng.below(2) == 0 { -1 } else { 1 };
                let b = t[i].hold.max(1) as i32;
                t[i].hold = clamp_hold((b + sign * s) as u16);
            }
            // interesting hold
            7 => t[i].hold = INTEREST_HOLDS[rng.below(INTEREST_HOLDS.len())],
            // mouse: spot, dict const, or redqueen substitution
            8 => match rng.below(3) {
                0 => t[i].mouse = Some(MOUSE_SPOTS[rng.below(MOUSE_SPOTS.len())]),
                1 => {
                    if let Some(&c) = dict.consts.iter().nth(rng.below(dict.consts.len())) {
                        let v = f64::from_bits(c) as i16;
                        t[i].mouse = Some((v, v));
                    }
                }
                _ => {
                    // redqueen: an input value equal to an observed `a`
                    // takes `b`, solves `mouse_x > 320` directly.
                    if let Some(&(a, b)) = dict.pairs.get(rng.below(dict.pairs.len().max(1))) {
                        if let Some((x, y)) = t[i].mouse {
                            let mut p = (x, y);
                            if (x as f64 - a).abs() < 1e-6 {
                                p.0 = b as i16;
                            }
                            if (y as f64 - a).abs() < 1e-6 {
                                p.1 = b as i16;
                            }
                            t[i].mouse = Some(p);
                        }
                    }
                }
            },
            // dt perturbation
            9 => t[i].dt_ms = INTEREST_DT_MS[rng.below(INTEREST_DT_MS.len())],
            // mouse button flip
            10 => t[i].down = Some(!t[i].down.unwrap_or(false)),
            // truncate the tail, early-exit probes
            11 if n > 2 => t.truncate(1 + rng.below(n - 1)),
            // duplicate tail
            12 if n > 1 && t.len() < max_len => {
                let k = rng.below(n);
                let tail: Vec<Gene> = t[k..].to_vec();
                t.extend(tail.into_iter().take(max_len - t.len()));
            }
            // shuffle a slice, reorder two positions
            _ if n > 1 => {
                let j = rng.below(n);
                t.swap(i, j);
            }
            _ => {}
        }
    }
    t
}

/// Classic crossover: A's prefix + B's suffix at independent cut points,
/// plus a weave child alternating segments.
fn splice(rng: &mut Rng, a: &[Gene], b: &[Gene], max_len: usize) -> Vec<Vec<Gene>> {
    let mut out = Vec::new();
    if a.is_empty() || b.is_empty() {
        return out;
    }
    let i = rng.below(a.len());
    let j = rng.below(b.len());
    let mut c = a[..i].to_vec();
    c.extend_from_slice(&b[j..]);
    c.truncate(max_len);
    out.push(c);
    // weave: alternating actions on the shorter length
    let n = a.len().min(b.len());
    let mut w = Vec::with_capacity(n);
    for k in 0..n {
        w.push(if k % 2 == 0 { a[k] } else { b[k] });
    }
    out.push(w);
    out
}

// ── energy ──────────────────────────────────────────────────────────

/// Havoc evaluations an entry earns this cycle.
fn energy<E>(sched: Sched, e: &Entry<E>, rarity: f64) -> usize {
    let n = e.n_fuzzed;
    let fav = if e.favored { 2.0 } else { 1.0 };
    let base = match sched {
        Sched::Explore => 64.0,
        Sched::Fast => (1u64 << n.min(10)) as f64,
        Sched::Coe => {
            if n == 0 {
                64.0
            } else {
                (1u64 << ((64 - (n - 1).leading_zeros()).min(10))) as f64
            }
        }
        Sched::Quad => ((n * n).min(1 << 20)) as f64,
        Sched::Lin => (n * 32) as f64,
        Sched::Exploit => 64.0 * (64.0 / (e.len as f64).max(1.0)),
        Sched::Rare => 32.0 * (1.0 + rarity * 4.0),
        Sched::Mmopt => 32.0 * (1.0 + rarity * 4.0) * (1.0 + e.depth as f64 / 8.0),
        Sched::Seek => {
            if n < 4 {
                128.0
            } else {
                16.0
            }
        }
    };
    (base * fav / (e.len as f64 / 24.0).clamp(0.5, 4.0)).clamp(8.0, 2048.0) as usize
}

/// How many entries cover the rarest item `e` covers. Rare-covering
/// entries earn more energy.
fn rarity<E>(e: &Entry<E>, corpus: &[Entry<E>]) -> f64 {
    if corpus.is_empty() || e.items.is_empty() {
        return 0.0;
    }
    let mut freq: HashMap<&CovItem, usize> = HashMap::new();
    for o in corpus {
        for it in &o.items {
            *freq.entry(it).or_default() += 1;
        }
    }
    let rarest = e
        .items
        .iter()
        .map(|it| *freq.get(it).unwrap_or(&1))
        .min()
        .unwrap_or(1) as f64;
    // normalize: 1.0 = the rarest item is unique to this entry
    (corpus.len() as f64 / rarest).ln_1p() / (corpus.len() as f64).ln_1p().max(1.0)
}

// ── the fuzzer ──────────────────────────────────────────────────────

/// Describe a coverage item against the plan/source. `Point`→line,
/// `Outcome`→`dec → v`, `Row`→mcdc.
fn describe(plan: &coverage::Plan, src: &str, it: &CovItem) -> String {
    let line = |pos: usize| src[..pos.min(src.len())].matches('\n').count() + 1;
    match it {
        CovItem::Point(p) => {
            let pt = &plan.points[*p];
            format!("{:?} L{}", pt.kind, line(pt.span.0))
        }
        CovItem::Outcome(d, v) => {
            let dec = &plan.decisions[*d];
            format!("{:?} L{} `{}` → {v}", dec.kind, dec.line, dec.text)
        }
        CovItem::Row(d, r) => format!("mcdc L{} {:?}", plan.decisions[*d].line, r),
        CovItem::Set(v) => format!("fuzz::set {v}"),
    }
}

/// Stable hash of a tape. The dedup key for corpus sync/resume.
fn tape_hash(t: &[Gene]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for g in t {
        for w in [g.action as u64, g.hold as u64, g.dt_ms as u64] {
            h = (h ^ w).wrapping_mul(0x0000_0100_0000_01B3);
        }
        for m in [
            g.mouse.map(|(x, y)| ((x as u64) << 16) | y as u64),
            g.down.map(|d| d as u64),
        ] {
            h = (h ^ m.unwrap_or(u64::MAX)).wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    h
}

/// Which input surface a taint probe perturbs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Action,
    Hold,
    MouseX,
    MouseY,
    Down,
    Dt,
}

/// Probes for one gene: one perturbed clone per (field, delta) worth
/// measuring. Numeric fields get ±δ so direction is observable.
fn probes_of(g: &Gene) -> Vec<(Field, Gene)> {
    let mut v = Vec::new();
    v.push((
        Field::Action,
        Gene {
            action: g.action.wrapping_add(1),
            ..*g
        },
    ));
    let mut h = *g;
    h.hold = g.hold.saturating_mul(2).max(1);
    v.push((Field::Hold, h));
    let mut h = *g;
    h.hold = (g.hold / 2).max(1);
    v.push((Field::Hold, h));
    if let Some((x, y)) = g.mouse {
        v.push((
            Field::MouseX,
            Gene {
                mouse: Some((x.wrapping_add(64), y)),
                ..*g
            },
        ));
        v.push((
            Field::MouseY,
            Gene {
                mouse: Some((x, y.wrapping_add(64))),
                ..*g
            },
        ));
    }
    if let Some(d) = g.down {
        v.push((
            Field::Down,
            Gene {
                down: Some(!d),
                ..*g
            },
        ));
    }
    if g.dt_ms != 0 {
        v.push((
            Field::Dt,
            Gene {
                dt_ms: g.dt_ms.saturating_mul(2),
                ..*g
            },
        ));
    }
    v
}

/// How deep into a tape taint probing reaches (probes get exponentially
/// less informative past the first dozen segments).
const TAINT_DEPTH: usize = 16;
/// Cap on guided mutants emitted per probing pass.
const TAINT_MUT_CAP: usize = 96;

/// The dynamic-taint map: per comparison site, which (segment, field)
/// moved which operand, plus the last operand pair seen there.
struct Taint<F> {
    sites: HashMap<(usize, usize), Prov<F>>,
}

impl<F> Default for Taint<F> {
    fn default() -> Self {
        Taint {
            sites: HashMap::new(),
        }
    }
}

#[derive(Debug)]
struct Prov<F> {
    a: Vec<(usize, F)>,
    b: Vec<(usize, F)>,
    /// Most recent `(a, b)` operand pair logged at this site.
    last: Option<(f64, f64)>,
}

impl<F> Default for Prov<F> {
    fn default() -> Self {
        Prov {
            a: Vec::new(),
            b: Vec::new(),
            last: None,
        }
    }
}

/// A generated tape waiting for evaluation. Either a real candidate
/// (judged by the oracle) or a taint probe (compared against the
/// baseline operand streams).
struct Pend<E, F> {
    tape: Vec<E>,
    probe: Option<Probe<F>>,
}

struct Probe<F> {
    seg: usize,
    field: F,
}

/// MOpt: particle-swarm optimization over the havoc operator table.
/// Each particle is a probability vector over the target's `N_OPS`;
/// every window the swarm drifts toward the most find-efficient
/// particle (AFL++'s PSO mutator selection).
const MOPT_SWARM: usize = 8;
const MOPT_WINDOW: usize = 128;

struct Mopt {
    on: bool,
    n_ops: usize,
    /// The swarm, one probability vector per particle.
    swarm: Vec<Vec<f64>>,
    /// Finds / evals attributed to each particle this window.
    finds: Vec<u32>,
    evals: Vec<u32>,
    /// The global-best vector (index of its particle in the swarm).
    gbest: usize,
    /// Particle currently credited.
    cur: usize,
    ticks: usize,
}

impl Mopt {
    fn new(on: bool, n_ops: usize, rng: &mut Rng) -> Self {
        let u = vec![1.0 / n_ops as f64; n_ops];
        let mut swarm = vec![u];
        for _ in 1..MOPT_SWARM {
            let mut v = vec![0.0f64; n_ops];
            let mut sum = 0.0;
            for x in &mut v {
                *x = rng.f() + 0.05;
                sum += *x;
            }
            for x in &mut v {
                *x /= sum;
            }
            swarm.push(v);
        }
        Mopt {
            on,
            n_ops,
            swarm,
            finds: vec![0; MOPT_SWARM],
            evals: vec![0; MOPT_SWARM],
            gbest: 0,
            cur: 0,
            ticks: 0,
        }
    }

    /// Choose the particle for the next havoc mutant: mostly exploit the
    /// best-so-far, sometimes explore a random one (AFL++'s pilot use).
    fn pick(&mut self, rng: &mut Rng) -> usize {
        self.cur = if self.on && rng.f() < 0.85 {
            self.gbest
        } else {
            rng.below(MOPT_SWARM)
        };
        self.cur
    }

    fn probs(&self) -> Option<&[f64]> {
        self.on.then(|| self.swarm[self.cur].as_slice())
    }

    /// Attribute one mutant's outcome, and maybe slide the swarm.
    fn credit(&mut self, found: bool, rng: &mut Rng) {
        if !self.on {
            return;
        }
        self.evals[self.cur] += 1;
        if found {
            self.finds[self.cur] += 1;
        }
        self.ticks += 1;
        if self.ticks < MOPT_WINDOW {
            return;
        }
        self.ticks = 0;
        // Window best becomes gbest if it beats the incumbent's rate.
        let best = (0..MOPT_SWARM)
            .filter(|&i| self.evals[i] > 0)
            .max_by(|&a, &b| {
                (self.finds[a] as f64 / self.evals[a] as f64)
                    .partial_cmp(&(self.finds[b] as f64 / self.evals[b] as f64))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        if let Some(b) = best {
            let eff = |i: usize| self.finds[i] as f64 / self.evals[i].max(1) as f64;
            if eff(b) > eff(self.gbest) || self.evals[self.gbest] == 0 {
                self.gbest = b;
            }
        }
        // PSO move: each particle drifts toward gbest plus jitter.
        let g = self.swarm[self.gbest].clone();
        for (i, p) in self.swarm.iter_mut().enumerate() {
            if i == self.gbest {
                continue;
            }
            let mut sum = 0.0;
            for k in 0..self.n_ops {
                let w = 0.3 + 0.4 * rng.f();
                p[k] = (p[k] * (1.0 - w) + g[k] * w).max(0.01);
                sum += p[k];
            }
            for x in p.iter_mut() {
                *x /= sum;
            }
        }
        self.finds.iter_mut().for_each(|x| *x = 0);
        self.evals.iter_mut().for_each(|x| *x = 0);
    }
}

enum Phase {
    Seeds,
    Main,
    Trim,
    Done,
}

/// One `step` slice's report. The resumable unit the UI consumes.
#[derive(Debug, Clone, Serialize)]
pub struct Chunk {
    /// Finds discovered since the previous `step`.
    pub finds: Vec<Find>,
    /// Fault finds this step (a subset of `finds` by kind).
    pub faults: Vec<Find>,
    /// Candidate evaluations spent this step.
    pub evals: usize,
    /// Cumulative candidate evaluations.
    pub total_evals: usize,
    /// Distinct coverage items seen so far.
    pub items: usize,
    /// Distinct program states seen so far.
    pub states: usize,
    /// Maxmap slots discovered. 0 unless the spec carries `max`.
    pub slots: usize,
    /// Coverage report over the corpus union, the gutter feed. The
    /// report runs the MC/DC independence pass, which is quadratic in
    /// decisions on a big instrumented page, so it's `None` on steps
    /// that landed no new evidence; the caller carries the previous
    /// report forward.
    pub report: Option<coverage::CovReport>,
    /// Budget spent (or corpus exhausted): steady state is `Done`.
    pub done: bool,
}

/// Serializable campaign state. Survives a worker recycle or a page
/// reload. Corpus tapes + prior finds; the oracle/cell/dict state is
/// *rebuilt deterministically* on resume by re-observing the corpus.
/// `E` is the target's export element. `Gene` for a `Game`, a tape
/// line (`String`) for a `Sim`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(bound(serialize = "E: Serialize", deserialize = "E: Deserialize<'de>"))]
pub struct FuzzExport<E> {
    pub corpus: Vec<EntryLite<E>>,
    pub finds: Vec<Find>,
    pub faults: Vec<Find>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(bound(serialize = "E: Serialize", deserialize = "E: Deserialize<'de>"))]
pub struct EntryLite<E> {
    pub tape: Vec<E>,
    pub det_done: bool,
    pub n_fuzzed: u64,
}

/// What a [`Fuzzer`] evaluates. The only program-specific bit of the
/// campaign (docs/fuzzing.md: the engine is target-agnostic).
/// [`GameTarget`] drives one instrumented `Game` over `Gene` tapes;
/// `simfuzz::SimTarget` drives a replay-mode `Sim` over `TapeEv`
/// schedules. The oracle, schedules, stages, dictionary, MOpt and the
/// taint machinery are all written against this surface.
pub trait Target {
    /// One genome event. `Gene` for a single `Game`, `TapeEv` for a `Sim`.
    type El: Clone + PartialEq + std::fmt::Debug;
    /// The field a taint probe perturbs, any small `Copy + Eq` type
    /// for targets without probe-able fields (the stage never runs).
    type PField: Copy + Eq;
    /// One corpus tape on the export/sync wire. `Gene`s for a game,
    /// tape lines (`String`s) for a sim.
    type ExportEl: Serialize + for<'de> Deserialize<'de>;
    /// Havoc operator count, the MOpt swarm's width.
    const N_OPS: usize;
    /// Differential taint probing pays only when the genome carries
    /// typed scalar fields, `false` skips the stage's baseline eval.
    const TAINT: bool;
    /// Build the target and its seed corpus tapes.
    fn open(
        src: &str,
        plan: &coverage::Plan,
        spec: &FuzzSpec,
        rng: &mut Rng,
    ) -> Result<(Self, Vec<Vec<Self::El>>), String>
    where
        Self: Sized;
    /// Evaluate one candidate, the "run the binary" half of AFL.
    fn run(&mut self, tape: &[Self::El]) -> Run;
    /// Drop any prefix cache, a baseline re-measure (taint probing)
    /// must replay the whole genome.
    fn invalidate(&mut self);
    /// Phase timings the profile bench reads.
    fn prof(&self) -> &Prof;
    /// Stable genome hash, the dedup key for corpus sync/resume.
    fn hash(tape: &[Self::El]) -> u64;
    /// The deterministic stage's single-edit mutants, emitted whole.
    fn det(&self, tape: &[Self::El], dict: &Dict, emit: &mut dyn FnMut(Vec<Self::El>));
    /// One stacked havoc mutation.
    fn havoc(
        &self,
        rng: &mut Rng,
        tape: &[Self::El],
        corpus: &[&[Self::El]],
        dict: &Dict,
        max_len: usize,
        probs: Option<&[f64]>,
    ) -> Vec<Self::El>;
    /// Crossover children of two parents.
    fn splice(
        &self,
        rng: &mut Rng,
        a: &[Self::El],
        b: &[Self::El],
        max_len: usize,
    ) -> Vec<Vec<Self::El>>;
    /// A find's replay fields — `(action tape, genes, frames, simtape)`.
    fn find_of(
        &self,
        tape: &[Self::El],
    ) -> (Vec<usize>, Vec<Gene>, Vec<String>, Option<Vec<String>>);
    /// The genome back out of a stored find, the shrinker's input.
    fn tape_of_find(&self, f: &Find) -> Option<Vec<Self::El>>;
    /// `(seg, field, candidate)` probes for the taint stage, empty
    /// disables it for this genome.
    fn probes(&self, _tape: &[Self::El]) -> Vec<(usize, Self::PField, Vec<Self::El>)> {
        Vec::new()
    }
    /// The guided substitution: `field` at `seg` set to operand `v`.
    fn set_probe(
        &self,
        _tape: &[Self::El],
        _seg: usize,
        _field: Self::PField,
        _v: f64,
    ) -> Option<Vec<Self::El>> {
        None
    }
    /// Corpus tape → the export wire shape.
    fn export(&self, tape: &[Self::El]) -> Vec<Self::ExportEl>;
    /// Export wire shape → corpus tape.
    fn import(&self, e: &[Self::ExportEl]) -> Vec<Self::El>;
}

/// The single-node target: one coverage-instrumented `Game` driven by
/// gene tapes. `Fuzzer<GameTarget>` is exactly the campaign the fuzzer
/// always ran. Every other piece is engine, not program.
pub struct GameTarget {
    runner: Runner,
    actions: Vec<crate::explore::Action>,
    hold: u32,
}

impl Target for GameTarget {
    type El = Gene;
    type PField = Field;
    type ExportEl = Gene;
    const N_OPS: usize = 14;
    const TAINT: bool = true;

    fn open(
        _src: &str,
        plan: &coverage::Plan,
        spec: &FuzzSpec,
        rng: &mut Rng,
    ) -> Result<(Self, Vec<Vec<Gene>>), String> {
        let mut game = Game::compile_cov(plan)?;
        game.set_rng_seed(spec.seed);
        game.set_nodraw(spec.nodraw);
        let actions = if spec.actions.is_empty() {
            crate::explore::default_actions()
        } else {
            spec.actions.clone()
        };
        let root = game.snapshot()?;
        let seeds: Vec<Vec<Gene>> = if spec.seeds.is_empty() {
            vec![(0..24)
                .map(|_| Gene::new(rng.below(actions.len())))
                .collect()]
        } else {
            spec.seeds
                .iter()
                .map(|t| t.iter().map(|&a| Gene::new(a)).collect())
                .collect()
        };
        Ok((
            GameTarget {
                runner: Runner {
                    game,
                    actions: actions.clone(),
                    hold: spec.hold,
                    nodraw: spec.nodraw,
                    root,
                    cache: Vec::new(),
                    cache_tape: Vec::new(),
                    paths: Ann::of(spec).1,
                    evals: 0,
                    prof: Prof::default(),
                },
                actions,
                hold: spec.hold,
            },
            seeds,
        ))
    }

    fn run(&mut self, tape: &[Gene]) -> Run {
        self.runner.run(tape)
    }

    fn invalidate(&mut self) {
        self.runner.invalidate()
    }

    fn prof(&self) -> &Prof {
        &self.runner.prof
    }

    fn hash(tape: &[Gene]) -> u64 {
        tape_hash(tape)
    }

    fn det(&self, tape: &[Gene], dict: &Dict, emit: &mut dyn FnMut(Vec<Gene>)) {
        det_mutants(tape, &self.actions, dict, |m, pos| {
            let mut c = tape.to_vec();
            c[pos] = m;
            emit(c);
        });
    }

    fn havoc(
        &self,
        rng: &mut Rng,
        tape: &[Gene],
        corpus: &[&[Gene]],
        dict: &Dict,
        max_len: usize,
        probs: Option<&[f64]>,
    ) -> Vec<Gene> {
        havoc_mutate(rng, tape, corpus, self.actions.len(), dict, max_len, probs)
    }

    fn splice(&self, rng: &mut Rng, a: &[Gene], b: &[Gene], max_len: usize) -> Vec<Vec<Gene>> {
        splice(rng, a, b, max_len)
    }

    fn find_of(&self, tape: &[Gene]) -> (Vec<usize>, Vec<Gene>, Vec<String>, Option<Vec<String>>) {
        (
            actions_of(tape),
            tape.to_vec(),
            frames_of_genes(&self.actions, tape, self.hold),
            None,
        )
    }

    fn tape_of_find(&self, f: &Find) -> Option<Vec<Gene>> {
        (!f.genes.is_empty()).then(|| f.genes.clone())
    }

    fn probes(&self, tape: &[Gene]) -> Vec<(usize, Field, Vec<Gene>)> {
        let mut v = Vec::new();
        for j in 0..tape.len().min(TAINT_DEPTH) {
            for (field, g) in probes_of(&tape[j]) {
                let mut cand = tape.to_vec();
                cand[j] = g;
                v.push((j, field, cand));
            }
        }
        v
    }

    fn set_probe(&self, tape: &[Gene], seg: usize, field: Field, v: f64) -> Option<Vec<Gene>> {
        set_field(*tape.get(seg)?, field, v).map(|g| {
            let mut cand = tape.to_vec();
            cand[seg] = g;
            cand
        })
    }

    fn export(&self, tape: &[Gene]) -> Vec<Gene> {
        tape.to_vec()
    }

    fn import(&self, e: &[Gene]) -> Vec<Gene> {
        e.to_vec()
    }
}

/// Live event stream for the solver watch GUI (`lina/search/watch.html`).
/// `FUZZ_WATCH=/path.jsonl` opens it; every evaluated tape writes JSONL:
/// `pick` (scheduler decision + queue), `commit` (eval + sampled px/py
/// trail), `node` (corpus admission), `find`, `max` (maxmap claims).
/// Native tests tail the file; under wasm `with_sink` feeds the page's
/// sweep worker a live event stream instead.
pub(crate) struct Watch {
    /// Where a serialized event goes, the FUZZ_WATCH file on native,
    /// a worker `postMessage` callback under wasm.
    sink: Box<dyn FnMut(&str)>,
    /// `paths` column indices for position/score, mimo's `w.px`/`w.py`/
    /// `w.score`, found by suffix so any game with `*.px`-style locals
    /// gets trails for free; bare `.x`/`.y` fields (racer's `car.x`)
    /// qualify too.
    pub(crate) px: Option<usize>,
    pub(crate) py: Option<usize>,
    pub(crate) score: Option<usize>,
    /// `count:*.got`-style column, collectibles pocketed (mimo coins).
    pub(crate) got: Option<usize>,
    /// Evals counted, `commit` trails emit every `commit_every`-th
    /// one. The wasm sink can't take a full-trail line per eval (each
    /// crosses postMessage and gets JSON.parsed on the main thread,
    /// the backlog wedged the page under a fuzz flood); a file copes.
    n: u64,
    commit_every: u64,
}

impl Watch {
    fn new(sink: Box<dyn FnMut(&str)>, paths: &[String], commit_every: u64) -> Watch {
        let col = |sufs: &[&str]| {
            sufs.iter()
                .find_map(|s| paths.iter().position(|p| p.ends_with(s)))
        };
        Watch {
            sink,
            px: col(&[".px", ".x"]),
            py: col(&[".py", ".y"]),
            score: col(&[".score"]),
            got: col(&[".got"]),
            n: 0,
            commit_every,
        }
    }
    /// The wasm lane: events stream to a JS callback instead of a file.
    /// Trails sample 1-in-8, the map fills via `node`s anyway, and a
    /// per-eval commit is a postMessage flood the page can't drain.
    pub(crate) fn with_sink(sink: Box<dyn FnMut(&str)>, paths: &[String]) -> Watch {
        Watch::new(sink, paths, 8)
    }
    pub(crate) fn open(paths: &[String]) -> Option<Watch> {
        let p = std::env::var("FUZZ_WATCH").ok()?;
        let f = std::fs::File::create(&p).ok()?;
        eprintln!("fuzz watch → {p}");
        let mut f = std::io::BufWriter::new(f);
        Some(Watch::new(
            Box::new(move |line: &str| {
                use std::io::Write;
                if writeln!(f, "{line}").is_ok() {
                    let _ = f.flush(); // live tail, don't batch
                }
            }),
            paths,
            1,
        ))
    }
    pub(crate) fn emit(&mut self, v: serde_json::Value) {
        (self.sink)(&v.to_string());
    }
    pub(crate) fn pos(&self, row: &[Option<f64>]) -> (Option<f64>, Option<f64>) {
        let g = |i: Option<usize>| i.and_then(|i| row.get(i).copied().flatten());
        (g(self.px), g(self.py))
    }
    pub(crate) fn val(&self, row: &[Option<f64>], i: Option<usize>) -> Option<f64> {
        i.and_then(|i| row.get(i).copied().flatten())
    }
    /// One run's worth of events: `commit` trails sample at
    /// `commit_every` (admissions and faults always emit, they're
    /// the map's substance), `node` when it earned a corpus slot.
    fn eval(
        &mut self,
        run: &Run,
        parent: Option<usize>,
        admitted: Option<usize>,
        kinds: &[String],
    ) {
        self.n += 1;
        let last = run.samples.last().map(|r| &r[..]).unwrap_or(&[]);
        let (px, py) = self.pos(last);
        if admitted.is_some() || run.fault.is_some() || self.n % self.commit_every == 0 {
            let trail: Vec<[f64; 2]> = run
                .samples
                .iter()
                .filter_map(|r| {
                    let (x, y) = self.pos(r);
                    x.zip(y).map(|(x, y)| [x, y])
                })
                .collect();
            self.emit(serde_json::json!({
                "t": "commit", "parent": parent, "ok": admitted.is_some(),
                "trail": trail, "px": px, "py": py,
                "score": self.val(last, self.score),
                "fault": run.fault.is_some(), "ctx": run.ctx,
            }));
        }
        if let Some(i) = admitted {
            self.emit(serde_json::json!({
                "t": "node", "i": i, "parent": parent, "px": px, "py": py,
                "score": self.val(last, self.score), "kinds": kinds,
            }));
        }
    }
}

/// `Fuzzer` over the classic single-`Game` target. The default type.
pub type GameFuzzer = Fuzzer<GameTarget>;

/// The resumable AFL++ driver, generic over the [`Target`] being
/// fuzzed. `fuzz()` is now a wrapper: construct, `step` slices of
/// budget, `export`/`resume` across boundaries.
pub struct Fuzzer<T: Target = GameTarget> {
    src: String,
    plan: coverage::Plan,
    target: T,
    oracle: Oracle,
    dict: Dict,
    taint: Taint<T::PField>,
    mopt: Mopt,
    corpus: Vec<Entry<T::El>>,
    /// Finds since the last `step`, `step` drains these.
    finds: Vec<Find>,
    faults: Vec<Find>,
    /// Every find ever, the export trail.
    all_finds: Vec<Find>,
    all_faults: Vec<Find>,
    rng: Rng,
    spec: FuzzSpec,
    /// Candidate evaluations remaining (tapes, not segments).
    evals_left: usize,
    /// Total candidate evaluations.
    evals: usize,
    cycle: usize,
    /// Havoc rounds since a find, splice trigger.
    stale: usize,
    phase: Phase,
    seeds: VecDeque<Vec<T::El>>,
    trim_q: VecDeque<usize>,
    pending: VecDeque<Pend<T::El, T::PField>>,
    /// Hashes of evaluated tapes, dedup for sync & resume.
    seen: HashSet<u64>,
    /// Corpus index currently on the anvil.
    cur: Option<usize>,
    /// Havoc evals owed to `cur`.
    havoc_left: usize,
    /// Outstanding probe evals for the probing entry.
    probing: usize,
    /// Baseline operand streams per site for the probing pass,
    /// `(segment, (a, b))` entries so a probe perturbed at seg j
    /// compares only the `j..` suffix.
    base_sites: BTreeMap<(usize, usize), Vec<(usize, (f64, f64))>>,
    /// The tape being probed, guided mutants edit it when the pass ends.
    probe_tape: Vec<T::El>,
    /// Replay evals the current `step` may spend on shrinking, tmin
    /// runs inside a tick, so `step`'s eval bound can't see them. On a
    /// coverage-rich page the first run yields hundreds of finds and
    /// unbounded per-find tmin would burn the caller's deadline inside
    /// step(1). `step` refills it. Shrink replays deliberately don't
    /// touch `evals`/`evals_left`: they're polish, not campaign work,
    /// and charging them would make the campaign depend on the caller's
    /// chunk size (chunked vs one-shot runs would diverge).
    shrink_quota: usize,
    /// Shortest entry per coverage item, the incremental half of
    /// `cull_favored`, updated per push so a growing corpus doesn't
    /// rescan every entry's whole item set each find.
    fav_best: HashMap<CovItem, usize>,
    /// Items each corpus entry is favored for, `favored` ⇔ `fav_n[i] > 0`.
    fav_n: Vec<usize>,
    /// FUZZ_WATCH JSONL sink. `None` unless the env var names a file.
    watch: Option<Watch>,
}

impl<T: Target> Fuzzer<T> {
    /// Compile `src` instrumented and lay the queue's seed entries,
    /// the target's `open` decides what "instrumented" means (one
    /// `Game` for genes, N cov-compiled nodes for a sim).
    pub fn new(
        src: &str,
        own: Option<std::ops::Range<usize>>,
        spec: &FuzzSpec,
    ) -> Result<Self, String> {
        let plan = coverage::instrument(src, own)?;
        let mut rng = Rng::new(spec.seed);
        let (ann, paths) = Ann::of(spec);
        let watch = Watch::open(&paths);
        let (target, seeds) = T::open(src, &plan, spec, &mut rng)?;
        Ok(Fuzzer {
            src: src.into(),
            plan,
            target,
            oracle: Oracle {
                ann,
                ..Oracle::default()
            },
            dict: Dict::new(),
            taint: Taint::default(),
            mopt: Mopt::new(spec.mopt, T::N_OPS, &mut rng),
            corpus: Vec::new(),
            finds: Vec::new(),
            faults: Vec::new(),
            all_finds: Vec::new(),
            all_faults: Vec::new(),
            rng,
            spec: spec.clone(),
            evals_left: spec.budget,
            evals: 0,
            cycle: 0,
            stale: 0,
            phase: Phase::Seeds,
            seeds: seeds.into(),
            trim_q: VecDeque::new(),
            pending: VecDeque::new(),
            seen: HashSet::new(),
            cur: None,
            shrink_quota: 0,
            havoc_left: 0,
            probing: 0,
            base_sites: BTreeMap::new(),
            probe_tape: Vec::new(),
            fav_best: HashMap::new(),
            fav_n: Vec::new(),
            watch,
        })
    }

    /// The wasm lane: redirect the live event stream to a per-campaign
    /// callback instead of the `FUZZ_WATCH` file (which doesn't exist
    /// under wasm). The sweep worker's sink re-posts each JSONL line
    /// as an `{id, ev}` side message while a `fuzzStep` is in flight.
    /// Position columns recompute from the spec's `Ann` paths.
    pub fn watch_to(&mut self, sink: Box<dyn FnMut(&str)>) {
        let (_, paths) = Ann::of(&self.spec);
        self.watch = Some(Watch::with_sink(sink, &paths));
    }

    /// Phase timings from the replay loop, the `fuzz_profile` bench's
    /// evidence for where eval time goes.
    pub fn prof(&self) -> &Prof {
        self.target.prof()
    }

    /// Do up to `evals` candidate evaluations (or finish the campaign).
    /// Finds and faults drain out of each returned `Chunk`.
    pub fn step(&mut self, evals: usize) -> Chunk {
        let e0 = self.evals;
        // A tick may spend replay evals shrinking finds/corpus before it
        // returns, cap those at the step size so `step(n)` stays ~n
        // evals of wall time.
        self.shrink_quota = self.shrink_quota.max(evals);
        while self.evals - e0 < evals {
            match self.phase {
                Phase::Seeds => {
                    if let Some(t) = self.seeds.pop_front() {
                        self.seed_eval(&t);
                    } else {
                        self.recull();
                        self.phase = Phase::Main;
                    }
                }
                Phase::Main => self.main_tick(),
                Phase::Trim => {
                    if let Some(i) = self.trim_q.pop_front() {
                        self.trim_entry(i);
                    } else {
                        self.phase = Phase::Done;
                    }
                }
                Phase::Done => break,
            }
        }
        // The report's MC/DC independence pass is quadratic in
        // decisions on a big instrumented page (minutes where an eval
        // is milliseconds) so it only rebuilds when the step crossed a
        // 64-eval boundary or finished. The caller shows the last
        // `Some` in between.
        let done = matches!(self.phase, Phase::Done);
        let report = if done || self.evals / 64 != e0 / 64 {
            Some(self.report())
        } else {
            None
        };
        Chunk {
            finds: std::mem::take(&mut self.finds),
            faults: std::mem::take(&mut self.faults),
            evals: self.evals - e0,
            total_evals: self.evals,
            items: self.oracle.items.len(),
            states: self.oracle.sigs.len(),
            slots: self.oracle.maxmap.len(),
            report,
            done,
        }
    }

    /// One campaign, end to end, `fuzz()`'s loop.
    fn run_all(&mut self) {
        while !matches!(self.phase, Phase::Done) {
            self.step(usize::MAX);
        }
    }

    /// A seed/entry eval: always records corpus membership, emits finds.
    fn seed_eval(&mut self, tape: &[T::El]) {
        let mut run = self.target.run(tape);
        self.evals += 1;
        self.dict.feed(run.cmps.iter().map(|c| c.1));
        let whys = {
            let (plan, src) = (&self.plan, &self.src);
            self.oracle.judge(&mut run, &|it| describe(plan, src, it))
        };
        self.seen.insert(T::hash(tape));
        let items: HashSet<CovItem> = run.hits.items().into_iter().collect();
        self.corpus.push(Entry {
            len: tape.len(),
            tape: tape.to_vec(),
            hits: run.hits.clone(),
            items,
            n_fuzzed: 0,
            depth: 0,
            favored: true,
            det_done: false,
        });
        let wins = self.oracle.claim_max(self.corpus.len() - 1);
        self.wmax(wins);
        if let Some(w) = &mut self.watch {
            w.eval(&run, None, Some(self.corpus.len() - 1), &["seed".into()]);
        }
        self.record(whys, tape, &run);
    }

    /// Evaluate one candidate tape under the oracle. Returns true when
    /// it earned a corpus slot (oracle novelty).
    fn eval_cand(&mut self, tape: Vec<T::El>, depth: usize) -> bool {
        if self.evals_left == 0 || !self.seen.insert(T::hash(&tape)) {
            return false;
        }
        self.evals_left -= 1;
        self.evals += 1;
        let mut run = self.target.run(&tape);
        self.dict.feed(run.cmps.iter().map(|c| c.1));
        let whys = {
            let (plan, src) = (&self.plan, &self.src);
            self.oracle.judge(&mut run, &|it| describe(plan, src, it))
        };
        if whys.is_empty() {
            if let Some(w) = &mut self.watch {
                w.eval(&run, self.cur, None, &[]);
            }
            return false;
        }
        let items: HashSet<CovItem> = run.hits.items().into_iter().collect();
        self.corpus.push(Entry {
            len: tape.len(),
            tape: tape.clone(),
            hits: run.hits.clone(),
            items,
            n_fuzzed: 0,
            depth,
            favored: true,
            det_done: false,
        });
        self.favor_new(self.corpus.len() - 1);
        let kinds: Vec<String> = whys.iter().map(|(k, _, _)| format!("{k:?}")).collect();
        let wins = self.oracle.claim_max(self.corpus.len() - 1);
        self.wmax(wins);
        if let Some(w) = &mut self.watch {
            w.eval(&run, self.cur, Some(self.corpus.len() - 1), &kinds);
        }
        self.record(whys, &tape, &run);
        true
    }

    /// Emit maxmap claims to the watch stream. An admission can claim
    /// hundreds of slots, under the wasm sink that's the actual flood
    /// (~15 lines/eval, mostly `max`), so claims sample at
    /// `commit_every` like trails do.
    fn wmax(&mut self, wins: Vec<(usize, u64, f64)>) {
        if let Some(w) = &mut self.watch {
            for (ri, sk, v) in wins {
                w.n += 1;
                if w.n % w.commit_every != 0 {
                    continue;
                }
                w.emit(serde_json::json!({
                    "t": "max", "rule": ri, "slot": sk, "val": v,
                    "node": self.corpus.len() - 1,
                }));
            }
        }
    }

    /// A new entry competes only for the items it covers: steal favored
    /// from the longer incumbent, lose nothing else. `recull` rebuilds
    /// the same state wholesale, for bulk corpus loads.
    fn favor_new(&mut self, n: usize) {
        // Entries pushed outside this path (seeds, absorb) keep count 0
        //, unfavored until a `recull` or a later steal says otherwise.
        self.fav_n.resize(self.corpus.len(), 0);
        let len = self.corpus[n].len;
        let items: Vec<CovItem> = self.corpus[n].items.iter().cloned().collect();
        for it in items {
            match self.fav_best.get(&it) {
                None => {
                    self.fav_best.insert(it, n);
                    self.fav_n[n] += 1;
                }
                Some(&b) if self.corpus[b].len > len => {
                    self.fav_n[b] -= 1;
                    if self.fav_n[b] == 0 {
                        self.corpus[b].favored = false;
                    }
                    self.fav_best.insert(it, n);
                    self.fav_n[n] += 1;
                }
                _ => {}
            }
        }
        self.corpus[n].favored = self.fav_n[n] > 0;
    }

    /// Rebuild the favored maps from scratch, same result as the batch
    /// `cull_favored`, plus the incremental indexes `favor_new` needs.
    fn recull(&mut self) {
        cull_favored(&mut self.corpus);
        let mut best: HashMap<CovItem, usize> = HashMap::new();
        for (i, e) in self.corpus.iter().enumerate() {
            for it in &e.items {
                match best.get(it) {
                    None => {
                        best.insert(it.clone(), i);
                    }
                    Some(&b) if self.corpus[b].len > e.len => {
                        best.insert(it.clone(), i);
                    }
                    _ => {}
                }
            }
        }
        let mut n = vec![0usize; self.corpus.len()];
        for (_, i) in &best {
            n[*i] += 1;
        }
        self.fav_best = best;
        self.fav_n = n;
    }

    fn record(
        &mut self,
        whys: Vec<(FindKind, String, Option<CovItem>)>,
        tape: &[T::El],
        run: &Run,
    ) {
        for (kind, item, item_cov) in whys {
            if let Some(w) = &mut self.watch {
                let (px, py) = run.samples.last().map(|r| w.pos(r)).unwrap_or((None, None));
                w.emit(serde_json::json!({
                    "t": "find", "kind": format!("{kind:?}"), "item": item,
                    "px": px, "py": py,
                }));
            }
            let (tape_i, genes, frames, simtape) = self.target.find_of(tape);
            let mut f = Find {
                item,
                kind,
                item_cov,
                tape: tape_i,
                genes,
                frames,
                simtape,
                error: run.fault.clone(),
            };
            self.shrink_find(&mut f);
            if kind == FindKind::Fault {
                self.faults.push(f.clone());
                self.all_faults.push(f.clone());
            }
            self.finds.push(f.clone());
            self.all_finds.push(f);
        }
    }

    /// afl-tmin on a stored find: greedily delete segments while the
    /// shrunk tape still produces the find, the same fault text for
    /// faults, the same covered item for coverage finds (state/bucket/
    /// dist finds have no replayable oracle key, so they keep their
    /// tape). Replays count against the campaign's budget. `trim`
    /// gates it, a find is an entry that earned a slot too.
    fn shrink_find(&mut self, f: &mut Find) {
        if !self.spec.trim {
            return;
        }
        let want_fault = match f.kind {
            FindKind::Fault => Some(f.item.clone()),
            FindKind::Cov => None,
            _ => return,
        };
        let Some(mut t) = self.target.tape_of_find(f) else {
            return;
        };
        if t.len() <= 1 {
            return;
        }
        let item_cov = f.item_cov.clone();
        for _pass in 0..2 {
            let mut i = 0;
            while i < t.len() && self.evals_left > 0 && self.shrink_quota > 0 {
                let mut cand = t.clone();
                cand.remove(i);
                if cand.is_empty() {
                    i += 1;
                    continue;
                }
                self.shrink_quota -= 1;
                let run = self.target.run(&cand);
                let keep = if let Some(w) = &want_fault {
                    run.fault
                        .as_ref()
                        .is_some_and(|e| format!("fault: {}", e.lines().next().unwrap_or("")) == *w)
                } else {
                    item_cov
                        .as_ref()
                        .is_some_and(|c| run.hits.items().contains(c))
                };
                if keep {
                    t = cand;
                } else {
                    i += 1;
                }
            }
        }
        if Some(&t) != self.target.tape_of_find(f).as_ref() {
            let (tape_i, genes, frames, simtape) = self.target.find_of(&t);
            f.tape = tape_i;
            f.frames = frames;
            f.genes = genes;
            f.simtape = simtape;
        }
    }

    /// A taint probe: run the perturbed tape, diff its per-site operand
    /// streams against the baseline, differences prove influence.
    fn probe_eval(&mut self, tape: Vec<T::El>, seg: usize, field: T::PField) {
        if self.evals_left == 0 {
            self.probing = self.probing.saturating_sub(1);
            return;
        }
        self.evals_left -= 1;
        self.evals += 1;
        let run = self.target.run(&tape);
        // The probe shares the baseline's prefix, so only segments
        // `seg`.. are meaningful, compare per-site operand streams on
        // that suffix.
        let mut got: BTreeMap<(usize, usize), Vec<(f64, f64)>> = BTreeMap::new();
        for (s, c) in &run.cmps {
            if *s >= seg {
                got.entry((c.decision, c.leaf))
                    .or_default()
                    .push((c.a, c.b));
            }
        }
        for (site, pairs) in &got {
            let Some(base) = self.base_sites.get(site) else {
                continue;
            };
            let bsuf: Vec<(f64, f64)> = base.iter().filter(|e| e.0 >= seg).map(|e| e.1).collect();
            let pa: Vec<f64> = pairs.iter().map(|p| p.0).collect();
            let pb: Vec<f64> = pairs.iter().map(|p| p.1).collect();
            let ba: Vec<f64> = bsuf.iter().map(|p| p.0).collect();
            let bb: Vec<f64> = bsuf.iter().map(|p| p.1).collect();
            let prov = self.taint.sites.entry(*site).or_default();
            if pa != ba && !prov.a.contains(&(seg, field)) {
                prov.a.push((seg, field));
            }
            if pb != bb && !prov.b.contains(&(seg, field)) {
                prov.b.push((seg, field));
            }
            prov.last = pairs.last().copied();
        }
        self.probing -= 1;
        if self.probing == 0 {
            self.emit_taint_mutants();
        }
    }

    /// Emit probes for an entry: baseline operand streams, then one
    /// pending probe per (segment, field) perturbation.
    fn emit_taint(&mut self, i: usize) {
        if !T::TAINT || self.evals_left == 0 || self.probing > 0 {
            return;
        }
        let tape = self.corpus[i].tape.clone();
        let probes = self.target.probes(&tape);
        if probes.is_empty() {
            return;
        }
        self.evals_left -= 1;
        self.evals += 1;
        // The baseline must re-measure, an identical tape would ride
        // the prefix cache and produce no operand streams.
        self.target.invalidate();
        let run = self.target.run(&tape);
        let mut sites: BTreeMap<(usize, usize), Vec<(usize, (f64, f64))>> = BTreeMap::new();
        for (s, c) in &run.cmps {
            sites
                .entry((c.decision, c.leaf))
                .or_default()
                .push((*s, (c.a, c.b)));
        }
        for (site, pairs) in &sites {
            if let Some(&last) = pairs.last() {
                self.taint.sites.entry(*site).or_default().last = Some(last.1);
            }
        }
        self.base_sites = sites;
        self.probe_tape = tape;
        for (seg, field, t) in probes {
            self.pending.push_back(Pend {
                tape: t,
                probe: Some(Probe { seg, field }),
            });
            self.probing += 1;
        }
    }

    /// After the last probe lands: for each site with known provenance,
    /// emit mutants that set the influencing field to the *other*
    /// operand (±1), surgical redqueen instead of dictionary spray.
    fn emit_taint_mutants(&mut self) {
        let tape = self.probe_tape.clone();
        let mut n = 0;
        for ((_d, _l), prov) in &self.taint.sites {
            let Some((a, b)) = prov.last else { continue };
            for (seg, field) in prov.a.iter().copied().chain(prov.b.iter().copied()) {
                if seg >= tape.len() {
                    continue;
                }
                let target = if prov.a.contains(&(seg, field)) { b } else { a };
                for v in [target - 1.0, target, target + 1.0] {
                    if let Some(t) = self.target.set_probe(&tape, seg, field, v) {
                        self.pending.push_back(Pend {
                            tape: t,
                            probe: None,
                        });
                        n += 1;
                        if n >= TAINT_MUT_CAP {
                            return;
                        }
                    }
                }
            }
        }
    }

    /// One unit of main-loop work. May spend 0 evals (emitting pending
    /// work) or ≥1 (evaluating).
    fn main_tick(&mut self) {
        if let Some(p) = self.pending.pop_front() {
            match p.probe {
                Some(pb) => self.probe_eval(p.tape, pb.seg, pb.field),
                None => {
                    let depth = self.cur.map(|i| self.corpus[i].depth + 1).unwrap_or(1);
                    if self.eval_cand(p.tape, depth) {
                        self.stale = 0;
                    }
                }
            }
            return;
        }
        if self.evals_left == 0 {
            self.start_trim();
            return;
        }
        self.cycle += 1;
        // IJON's two queues: `maxmix`% of picks fuzz a slot's best
        // tape (the maxmap), the rest the AFL pick (`IJON_SCHEDULE_MAXMAP`).
        let mut via = "afl";
        let i = if self.spec.maxmix > 0 && self.rng.f() * 100.0 < self.spec.maxmix as f64 {
            match self.oracle.max_pick(&mut self.rng) {
                Some(x) => {
                    via = "max";
                    x
                }
                None => pick(&self.corpus, &mut self.rng, self.cycle),
            }
        } else {
            pick(&self.corpus, &mut self.rng, self.cycle)
        };
        if let Some(w) = &mut self.watch {
            w.emit(serde_json::json!({
                "t": "pick", "node": i, "via": via, "cycle": self.cycle,
                "corpus": self.corpus.len(), "stale": self.stale,
            }));
        }
        if i >= self.corpus.len() {
            self.start_trim();
            return;
        }
        self.cur = Some(i);

        // deterministic stage, once per entry. Pacemaker: entries that
        // already did havoc evals skip it (AFL++ "det skipped if fuzzed").
        if self.spec.deterministic
            && !self.corpus[i].det_done
            && !(self.spec.pacemaker && self.corpus[i].n_fuzzed > 0)
        {
            self.corpus[i].det_done = true;
            let base = self.corpus[i].tape.clone();
            let pend = &mut self.pending;
            self.target.det(&base, &self.dict, &mut |c| {
                pend.push_back(Pend {
                    tape: c,
                    probe: None,
                });
            });
            while self.pending.len() > 1024 {
                self.pending.pop_back();
            }
            if self.spec.taint && !self.corpus[i].hits.dist.is_empty() {
                self.emit_taint(i);
            }
            return;
        }

        // splice round when havoc stalls
        if self.spec.splice && self.stale >= 4 && self.corpus.len() > 1 {
            self.stale = 0;
            for _ in 0..16 {
                let a = self.rng.below(self.corpus.len());
                let mut b = self.rng.below(self.corpus.len());
                if b == a {
                    b = (b + 1) % self.corpus.len();
                }
                for t in self.target.splice(
                    &mut self.rng,
                    &self.corpus[a].tape,
                    &self.corpus[b].tape,
                    self.spec.max_len,
                ) {
                    self.pending.push_back(Pend {
                        tape: t,
                        probe: None,
                    });
                }
            }
            return;
        }

        // havoc stage, `energy` evals, one per tick
        if self.havoc_left == 0 {
            let rare = rarity(&self.corpus[i], &self.corpus);
            self.havoc_left = energy(self.spec.schedule, &self.corpus[i], rare);
            self.mopt.pick(&mut self.rng);
        }
        let corpus_tapes: Vec<&[T::El]> = self.corpus.iter().map(|c| c.tape.as_slice()).collect();
        let cand = self.target.havoc(
            &mut self.rng,
            &self.corpus[i].tape,
            &corpus_tapes,
            &self.dict,
            self.spec.max_len,
            self.mopt.probs(),
        );
        self.havoc_left -= 1;
        self.corpus[i].n_fuzzed += 1;
        let found = self.eval_cand(cand, self.corpus[i].depth + 1);
        self.mopt.credit(found, &mut self.rng);
        if self.havoc_left == 0 {
            if found {
                self.stale = 0;
            } else {
                self.stale += 1;
            }
            self.cur = None;
        }
    }

    fn start_trim(&mut self) {
        self.trim_q = if self.spec.trim {
            (0..self.corpus.len()).collect()
        } else {
            VecDeque::new()
        };
        self.phase = Phase::Trim;
    }

    /// Deterministic trimming, AFL's tmin pass on one corpus entry.
    fn trim_entry(&mut self, i: usize) {
        if i >= self.corpus.len() {
            return;
        }
        let t = self.corpus[i].tape.clone();
        let keep = self.corpus[i].items.clone();
        let cap = (16 + self.corpus.len() * 4).min(self.shrink_quota);
        let mut tleft = cap;
        let shorter = trim_tape(
            &t,
            &keep,
            &mut |cand| self.target.run(cand).hits,
            &mut tleft,
        );
        self.shrink_quota -= cap - tleft;
        if shorter.len() < t.len() {
            self.corpus[i].tape = shorter.clone();
            self.corpus[i].len = shorter.len();
        }
    }

    /// Silent eval, corpus absorb (parallel sync / resume): updates the
    /// oracle, dict and corpus without emitting finds. Doesn't burn the
    /// generation budget.
    pub fn absorb_tape(&mut self, tape: &[T::El], det_done: bool, n_fuzzed: u64) {
        if !self.seen.insert(T::hash(tape)) {
            return;
        }
        let mut run = self.target.run(tape);
        self.dict.feed(run.cmps.iter().map(|c| c.1));
        self.oracle.observe(&mut run);
        let items: HashSet<CovItem> = run.hits.items().into_iter().collect();
        self.corpus.push(Entry {
            len: tape.len(),
            tape: tape.to_vec(),
            hits: run.hits.clone(),
            items,
            n_fuzzed,
            depth: 0,
            favored: true,
            det_done,
        });
        self.favor_new(self.corpus.len() - 1);
        let wins = self.oracle.claim_max(self.corpus.len() - 1);
        self.wmax(wins);
        if let Some(w) = &mut self.watch {
            w.eval(&run, None, Some(self.corpus.len() - 1), &["absorb".into()]);
        }
    }

    /// Cross-lane corpus sync, absorb an export's tapes through
    /// `absorb_tape` (dedup'd by `T::hash`, silent on finds).
    pub fn absorb_export(&mut self, x: &FuzzExport<T::ExportEl>) {
        for e in &x.corpus {
            let tape = self.target.import(&e.tape);
            self.absorb_tape(&tape, e.det_done, e.n_fuzzed);
        }
    }

    /// Coverage report over the corpus union, what the gutter marks.
    pub fn report(&self) -> coverage::CovReport {
        self.plan.report(&self.src, &self.merged_hits())
    }

    fn merged_hits(&self) -> Hits {
        let mut all = Hits::default();
        for e in &self.corpus {
            all.merge(&e.hits);
        }
        all
    }

    /// Serializable campaign state.
    pub fn export(&self) -> FuzzExport<T::ExportEl> {
        FuzzExport {
            corpus: self
                .corpus
                .iter()
                .map(|e| EntryLite {
                    tape: self.target.export(&e.tape),
                    det_done: e.det_done,
                    n_fuzzed: e.n_fuzzed,
                })
                .collect(),
            finds: self.all_finds.clone(),
            faults: self.all_faults.clone(),
        }
    }

    /// Rebuild a fuzzer from an export: the corpus re-enters through
    /// `absorb_tape`, which deterministically repopulates the oracle,
    /// dict and cell ranges, resume is a replay, not a snapshot.
    pub fn resume(
        src: &str,
        own: Option<std::ops::Range<usize>>,
        spec: &FuzzSpec,
        x: &FuzzExport<T::ExportEl>,
    ) -> Result<Self, String> {
        let mut f: Fuzzer<T> = Fuzzer::new(src, own, spec)?;
        f.seeds.clear();
        f.phase = Phase::Main;
        for e in &x.corpus {
            let tape = f.target.import(&e.tape);
            f.absorb_tape(&tape, e.det_done, e.n_fuzzed);
        }
        f.all_finds = x.finds.clone();
        f.all_faults = x.faults.clone();
        Ok(f)
    }

    /// The whole remaining campaign in one call, the batch `fuzz()`.
    fn into_fuzzed(mut self) -> Fuzzed {
        self.run_all();
        let report = self.report();
        let picked = cmin(&self.corpus);
        let corpus_finds: Vec<Find> = picked
            .iter()
            .map(|&i| {
                let (tape_i, genes, frames, simtape) = self.target.find_of(&self.corpus[i].tape);
                Find {
                    item: format!("corpus[{i}]"),
                    kind: FindKind::Cov,
                    item_cov: None,
                    tape: tape_i,
                    genes,
                    frames,
                    simtape,
                    error: None,
                }
            })
            .collect();
        Fuzzed {
            finds: self.all_finds,
            faults: self.all_faults,
            corpus: corpus_finds,
            evals: self.evals,
            items: self.oracle.items.len(),
            states: self.oracle.sigs.len(),
            slots: self.oracle.maxmap.len(),
            report,
        }
    }
}

/// Set a numeric field of a gene to `v`. The taint-guided substitution.
/// `Action`/`Down` are non-numeric: they influence comparisons but
/// can't be operand-set.
fn set_field(g: Gene, field: Field, v: f64) -> Option<Gene> {
    let v16 = |v: f64| (v.round() as i64).clamp(0, i16::MAX as i64) as i16;
    let vu16 = |v: f64| (v.round() as i64).clamp(0, u16::MAX as i64) as u16;
    match field {
        Field::MouseX => Some(Gene {
            mouse: Some((v16(v), g.mouse.map(|(_, y)| y).unwrap_or(240))),
            ..g
        }),
        Field::MouseY => Some(Gene {
            mouse: Some((g.mouse.map(|(x, _)| x).unwrap_or(320), v16(v))),
            ..g
        }),
        Field::Hold => Some(Gene { hold: vu16(v), ..g }),
        Field::Dt => Some(Gene {
            dt_ms: vu16(v),
            ..g
        }),
        Field::Action | Field::Down => None,
    }
}

/// Run `src` under the AFL++ loop described in `docs/fuzzing.md`.
/// `own` is the instrumentable prefix length (see
/// [`coverage::instrument`]); `None` covers the whole source.
/// `spec.nodes >= 2` takes the multi-node lane: `TapeEv` schedule
/// genomes over a replay-mode `Sim`. Witnesses come back as
/// `Find.simtape` lines.
pub fn fuzz(
    src: &str,
    own: Option<std::ops::Range<usize>>,
    spec: &FuzzSpec,
) -> Result<Fuzzed, String> {
    if spec.nodes >= 2 {
        return crate::simfuzz::SimFuzzer::new(src, own, spec).map(|f| f.into_fuzzed());
    }
    if spec.lanes > 1 {
        return fuzz_par(src, own, spec, spec.lanes);
    }
    Fuzzer::<GameTarget>::new(src, own, spec).map(|f| f.into_fuzzed())
}

/// `lanes` sibling fuzzers with AFL-style corpus sync: each lane runs
/// its own `Game` on its own seed; every `ROUND` candidates, corpora
/// are broadcast (dedup'd) and oracles merge. Same aggregate budget.
pub fn fuzz_par(
    src: &str,
    own: Option<std::ops::Range<usize>>,
    spec: &FuzzSpec,
    lanes: usize,
) -> Result<Fuzzed, String> {
    const ROUND: usize = 256;
    let mut fzs: Vec<GameFuzzer> = (0..lanes.max(1))
        .map(|i| {
            let mut s = spec.clone();
            s.seed = spec.seed.wrapping_add((i as u64).wrapping_mul(0x9E37_79B9));
            Fuzzer::new(src, own.clone(), &s)
        })
        .collect::<Result<_, _>>()?;
    let mut all_finds: Vec<Find> = Vec::new();
    let mut all_faults: Vec<Find> = Vec::new();
    let mut reported: HashSet<String> = HashSet::new();
    loop {
        let mut done = true;
        for f in &mut fzs {
            let c = f.step(ROUND);
            for x in c.finds {
                if reported.insert(format!("{:?}:{}", x.kind, x.item)) {
                    if x.kind == FindKind::Fault {
                        all_faults.push(x.clone());
                    }
                    all_finds.push(x);
                }
            }
            done &= c.done;
        }
        // corpus broadcast, every lane absorbs everyone else's tapes
        let tapes: Vec<Vec<EntryLite<Gene>>> = fzs
            .iter()
            .map(|f| {
                f.corpus
                    .iter()
                    .map(|e| EntryLite {
                        tape: e.tape.clone(),
                        det_done: e.det_done,
                        n_fuzzed: e.n_fuzzed,
                    })
                    .collect()
            })
            .collect();
        for (i, f) in fzs.iter_mut().enumerate() {
            for (j, ts) in tapes.iter().enumerate() {
                if i != j {
                    for t in ts {
                        f.absorb_tape(&t.tape, t.det_done, t.n_fuzzed);
                    }
                }
            }
        }
        if done {
            break;
        }
    }
    // Lane 0 absorbed every corpus, its oracle is the union.
    let f0 = fzs.remove(0);
    let report = f0.report();
    let picked = cmin(&f0.corpus);
    let corpus_finds: Vec<Find> = picked
        .iter()
        .map(|&i| {
            let (tape_i, genes, frames, simtape) = f0.target.find_of(&f0.corpus[i].tape);
            Find {
                item: format!("corpus[{i}]"),
                kind: FindKind::Cov,
                item_cov: None,
                tape: tape_i,
                genes,
                frames,
                simtape,
                error: None,
            }
        })
        .collect();
    Ok(Fuzzed {
        finds: all_finds,
        faults: all_faults,
        corpus: corpus_finds,
        evals: f0.evals + fzs.iter().map(|f| f.evals).sum::<usize>(),
        items: f0.oracle.items.len(),
        states: f0.oracle.sigs.len(),
        slots: f0.oracle.maxmap.len(),
        report,
    })
}

/// AFL's queue pick: favored entries first while any are virgin, then
/// weighted random. `cycle` rotates the deterministic pass.
fn pick<E>(corpus: &[Entry<E>], rng: &mut Rng, _cycle: usize) -> usize {
    if corpus.is_empty() {
        return usize::MAX;
    }
    let favs: Vec<usize> = corpus
        .iter()
        .enumerate()
        .filter(|(_, e)| e.favored && !e.det_done)
        .map(|(i, _)| i)
        .collect();
    if !favs.is_empty() && rng.f() < 0.85 {
        favs[rng.below(favs.len())]
    } else {
        rng.below(corpus.len())
    }
}

// ── tests ───────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage;

    /// The same second-lap-over-speed bug `explore`'s tests hunt: the
    /// guard fires only when the car crosses the finish on lap ≥ 2 at
    /// `v > 8.0`, a dozen-odd held-throttle segments away.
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

    fn spec() -> FuzzSpec {
        FuzzSpec {
            actions: [vec![], vec!["arrowright".into()], vec!["arrowleft".into()]]
                .into_iter()
                .map(crate::explore::Action::Keys)
                .collect(),
            hold: 3,
            budget: 12000,
            seeds: vec![vec![0, 1, 1, 0, 2, 0, 1, 0]],
            deterministic: true,
            splice: true,
            trim: false,
            ..FuzzSpec::default()
        }
    }

    #[test]
    fn fuzz_finds_the_over_speed_fault() {
        let z = fuzz(RACER, None, &spec()).unwrap();
        assert!(!z.faults.is_empty(), "no fault found: {z:?}");
        let f = &z.faults[0];
        assert!(f.error.as_deref().unwrap().contains("over speed"), "{f:?}");
        // the witness replays on the *uninstrumented* page, genes
        // faithfully, since their hold/dt overrides carry meaning.
        let err = replay_genes(RACER, &spec().actions, &f.genes, spec().hold);
        match err {
            Err(e) => assert!(e.contains("over speed"), "{e}"),
            Ok(()) => panic!("genes did not replay to the fault: {f:?}"),
        }
    }

    /// IJON: `state` splits coverage by sampled program state, `max`
    /// hill-climbs per slot, the same campaign that hunts the fault
    /// now reports altitude-class progress as `FindKind::Max` finds.
    #[test]
    fn fuzz_ijon_annotations() {
        let mut s = spec();
        s.state = vec!["car.lap".into()];
        s.cell = vec!["car.x".into()];
        s.max = vec![MaxRule {
            path: "car.x".into(),
            slot: Some("car.lap".into()),
            quantum: 1.0,
            min: false,
        }];
        let z = fuzz(RACER, None, &s).unwrap();
        assert!(
            z.finds.iter().any(|f| f.kind == FindKind::Max),
            "no maxmap finds: {:?}",
            z.finds
                .iter()
                .map(|f| (f.kind, f.item.clone()))
                .collect::<Vec<_>>()
        );
        assert!(z.slots > 0, "no maxmap slots: {z:?}");
    }

    /// Live-watch harness: runs the *real* mimo level (the `level` data
    /// cell from games.ts, injected as `data()`) under the docpage's
    /// annotated spec, streaming pick/commit/node/find/max events to
    /// `FUZZ_WATCH`. Tail it from `lina/search/watch.html?log=<path>`.
    ///
    ///   FUZZ_WATCH=/tmp/mimo.jsonl FUZZ_WATCH_BUDGET=40000 \
    ///     cargo test -p literate-eval fuzz_mimo_watch -- --ignored
    ///
    /// `#[ignore]`, this is an interactive campaign driver, not CI.
    #[test]
    #[ignore]
    fn fuzz_mimo_watch() {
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
        // The docpage's `level` data cell as a `data()` stand-in, same
        // injection shape as seeded_games_compile_and_step's CANNED.
        let csv = include_str!("../../../lina/search/mimo/level.csv");
        let esc = csv
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n");
        let src = format!(
            "use std::polars::*;\nfn data(name: str) -> DataFrame! {{\n    std::polars::from_csv(\"{esc}\")!\n}}\n{src}"
        );
        let spec = FuzzSpec {
            actions: [
                vec![],
                vec!["arrowup"],
                vec!["arrowleft"],
                vec!["arrowright"],
                vec!["arrowup", "arrowleft"],
                vec!["arrowup", "arrowright"],
            ]
            .into_iter()
            .map(|k| crate::explore::Action::Keys(k.into_iter().map(String::from).collect()))
            .collect(),
            hold: 4,
            budget: std::env::var("FUZZ_WATCH_BUDGET")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(20000),
            max_len: 600,
            cell: vec!["w.px".into(), "w.py".into()],
            state: vec!["w.score".into()],
            max: vec![
                MaxRule {
                    path: "w.score".into(),
                    slot: None,
                    quantum: 1.0,
                    min: false,
                },
                MaxRule {
                    path: "w.px".into(),
                    slot: Some("w.py".into()),
                    quantum: 64.0,
                    min: false,
                },
            ],
            maxmix: 50,
            // mimo's frame re-parses the level CSV, nodraw skips the
            // draw-list half of each frame, the watch still gets trails
            // from the sampled paths.
            nodraw: true,
            ..FuzzSpec::default()
        };
        let mut f = Fuzzer::<GameTarget>::new(&src, None, &spec).unwrap();
        loop {
            let c = f.step(200);
            eprintln!(
                "evals={} items={} slots={}",
                c.total_evals, c.items, c.slots
            );
            if c.done {
                break;
            }
        }
    }

    /// A `Run` built by hand, `samples` rows stand in for a target's
    /// per-segment `Game::sample` calls.
    fn fake_run(hits: Hits, samples: Vec<Vec<Option<f64>>>) -> Run {
        Run {
            hits,
            sigs: Vec::new(),
            feats: Vec::new(),
            fault: None,
            prims_sig: 0,
            cmps: Vec::new(),
            samples,
            ctx: 0,
        }
    }

    /// IJON_STATE: identical coverage under a different sampled state
    /// counts as new coverage again.
    #[test]
    fn state_ctx_recovers_coverage_novelty() {
        let mut spec = FuzzSpec::default();
        spec.state = vec!["car.lap".into()];
        let (ann, _) = Ann::of(&spec);
        let mut o = Oracle {
            ann,
            ..Oracle::default()
        };
        let hits = || Hits {
            points: vec![1],
            ..Default::default()
        };
        let desc = |_: &CovItem| "p".to_string();
        // lap 0, new item, a Cov find
        let mut r = fake_run(hits(), vec![vec![Some(0.0)]]);
        let w = o.judge(&mut r, &desc);
        assert!(w.iter().any(|(k, ..)| *k == FindKind::Cov), "{w:?}");
        // same coverage, same lap, nothing new
        let mut r = fake_run(hits(), vec![vec![Some(0.0)]]);
        let w = o.judge(&mut r, &desc);
        assert!(w.iter().all(|(k, ..)| *k != FindKind::Cov), "{w:?}");
        // same coverage, lap 2, the item is new *in this state*
        let mut r = fake_run(hits(), vec![vec![Some(2.0)]]);
        let w = o.judge(&mut r, &desc);
        assert!(w.iter().any(|(k, ..)| *k == FindKind::Cov), "{w:?}");
    }

    /// IJON_MAX: a run only earns a Max find when it improves its
    /// slot, and a fresh slot starts a new race.
    #[test]
    fn maxmap_only_rewards_improvement() {
        let mut spec = FuzzSpec::default();
        spec.max = vec![MaxRule {
            path: "car.x".into(),
            slot: Some("car.lap".into()),
            quantum: 1.0,
            min: false,
        }];
        let (ann, _) = Ann::of(&spec);
        let mut o = Oracle {
            ann,
            ..Oracle::default()
        };
        let desc = |_: &CovItem| "p".to_string();
        let run = |x: f64, lap: f64| fake_run(Hits::default(), vec![vec![Some(x), Some(lap)]]);
        let mut r = run(10.0, 0.0);
        let w = o.judge(&mut r, &desc);
        assert!(w.iter().any(|(k, ..)| *k == FindKind::Max), "{w:?}");
        o.claim_max(0);
        // regression in the same slot → no find
        let mut r = run(5.0, 0.0);
        let w = o.judge(&mut r, &desc);
        assert!(w.iter().all(|(k, ..)| *k != FindKind::Max), "{w:?}");
        // new best → find; a different lap opens a fresh slot → find
        let mut r = run(20.0, 0.0);
        assert!(o
            .judge(&mut r, &desc)
            .iter()
            .any(|(k, ..)| *k == FindKind::Max));
        let mut r = run(1.0, 1.0);
        assert!(o
            .judge(&mut r, &desc)
            .iter()
            .any(|(k, ..)| *k == FindKind::Max));
        assert_eq!(o.maxmap.len(), 2);
    }

    #[test]
    fn oracle_counts_states_not_just_coverage() {
        let z = fuzz(RACER, None, &spec()).unwrap();
        assert!(z.states > z.items, "states {z:?}");
        assert!(
            z.finds.iter().any(|f| f.kind == FindKind::State),
            "no state finds: {z:?}"
        );
        assert!(
            z.finds.iter().any(|f| f.kind == FindKind::Cell),
            "no cell finds: {z:?}"
        );
    }

    #[test]
    fn det_walk_touches_every_action_per_position() {
        let actions: Vec<crate::explore::Action> =
            vec![vec![], vec!["a".to_string()], vec!["b".to_string()]]
                .into_iter()
                .map(crate::explore::Action::Keys)
                .collect();
        let tape = vec![Gene::new(0); 2];
        let dict = Dict::new();
        let mut seen: HashSet<(usize, u16)> = HashSet::new();
        det_mutants(&tape, &actions, &dict, |m, pos| {
            seen.insert((pos, m.action));
        });
        for pos in 0..2 {
            for a in 0..3 {
                assert!(seen.contains(&(pos, a as u16)), "pos {pos} action {a}");
            }
        }
    }

    #[test]
    fn cmplog_captures_operands() {
        let plan = coverage::instrument(RACER, None).unwrap();
        let mut g = Game::compile_cov(&plan).unwrap();
        let actions = spec().actions;
        let mut mouse = (320.0, 240.0, false);
        for (inp, evs) in gene_frames(&actions, None, &Gene::new(1), 3, &mut mouse) {
            g.feed_and_frame(inp, evs).unwrap();
        }
        let cmps = g.take_cmps();
        assert!(
            cmps.iter().any(|c| c.b == 8.0 || c.b == 60.0),
            "operand 8.0 not captured: {cmps:?}"
        );
    }

    #[test]
    fn splice_children_mix_parents() {
        let mut rng = Rng::new(7);
        let a: Vec<Gene> = (0..8).map(|_| Gene::new(0)).collect();
        let b: Vec<Gene> = (0..8).map(|_| Gene::new(1)).collect();
        let kids = splice(&mut rng, &a, &b, 64);
        assert_eq!(kids.len(), 2);
        let mixed = &kids[0];
        assert!(
            mixed.iter().any(|g| g.a() == 0) && mixed.iter().any(|g| g.a() == 1),
            "crossover child unmixed: {mixed:?}"
        );
    }

    #[test]
    fn cmin_picks_a_covering_subset() {
        let mk = |items: &[usize], len: usize| Entry {
            tape: vec![Gene::new(0); len],
            hits: Hits::default(),
            items: items.iter().map(|&i| CovItem::Point(i)).collect(),
            len,
            n_fuzzed: 0,
            depth: 0,
            favored: false,
            det_done: false,
        };
        let corpus = vec![
            mk(&[0, 1, 2], 10),
            mk(&[0], 3),
            mk(&[1, 2, 3], 8),
            mk(&[3], 2),
        ];
        let picked = cmin(&corpus);
        assert!(picked.len() <= 2, "cmin over-covered: {picked:?}");
        let covered: HashSet<usize> = picked
            .iter()
            .flat_map(|&i| {
                corpus[i].items.iter().map(|it| match it {
                    CovItem::Point(p) => *p,
                    _ => usize::MAX,
                })
            })
            .collect();
        for i in 0..4 {
            assert!(covered.contains(&i));
        }
    }

    #[test]
    fn trim_keeps_the_required_items() {
        // tape covers items 0..2 through its first few genes; trimming
        // must keep them while cutting the redundant tail
        let tape: Vec<Gene> = (0..12).map(|i| Gene::new(i % 3)).collect();
        let keep: HashSet<CovItem> = (0..3).map(CovItem::Point).collect();
        let mut budget = 64;
        // a fake run: items = each gene's action as a point, first 4 win
        let mut run = |t: &[Gene]| -> Hits {
            let mut h = Hits::default();
            h.points = vec![0; 4];
            for g in t.iter().take(4) {
                h.points[g.a() % 3] += 1;
            }
            h
        };
        let trimmed = trim_tape(&tape, &keep, &mut run, &mut budget);
        assert!(trimmed.len() < tape.len(), "no trim: {trimmed:?}");
        let h = run(&trimmed);
        for i in 0..3 {
            assert!(h.points[i] > 0, "trimmed lost item {i}: {trimmed:?}");
        }
    }

    #[test]
    fn havoc_stays_valid_and_bounded() {
        let mut rng = Rng::new(42);
        let actions = spec().actions;
        let tape: Vec<Gene> = (0..16).map(|i| Gene::new(i % 3)).collect();
        let dict = Dict::new();
        for _ in 0..200 {
            let t = havoc_mutate(&mut rng, &tape, &[], actions.len(), &dict, 64, None);
            assert!(!t.is_empty() && t.len() <= 64);
            for g in &t {
                assert!(g.hold <= 240 && g.a() < actions.len());
            }
        }
    }

    /// `mouse_x` reads through `inp`, the taint prover's target.
    const MOUSEY: &str = r#"use game;
let n = 0;
while !game::quitting() {
    let inp = game::input();
    if inp.mouse_x > 500.0px {
        n = n + 1;
    }
    if n >= 3 {
        panic("hovered the far right");
    }
    game::yield_frame();
}
"#;

    fn mouse_spec() -> FuzzSpec {
        FuzzSpec {
            actions: vec![
                crate::explore::Action::Keys(vec![]),
                crate::explore::Action::Keys(vec!["arrowright".into()]),
            ],
            hold: 2,
            budget: 400,
            seeds: vec![vec![0, 0, 0, 0]],
            ..FuzzSpec::default()
        }
    }

    #[test]
    fn taint_maps_operands_to_gene_fields() {
        // A tape whose first gene parks the mouse, probing mouse_x±
        // must move operand `a` of the `mouse_x > 500` comparison site.
        let mut f = Fuzzer::<GameTarget>::new(MOUSEY, None, &mouse_spec()).unwrap();
        f.seeds.clear();
        let tape: Vec<Gene> = vec![
            Gene {
                action: 0,
                hold: 2,
                mouse: Some((10, 10)),
                down: None,
                dt_ms: 0,
            },
            Gene {
                action: 0,
                hold: 2,
                mouse: None,
                down: None,
                dt_ms: 0,
            },
            Gene::new(0),
            Gene::new(0),
        ];
        f.seed_eval(&tape);
        assert_eq!(f.corpus.len(), 1);
        f.emit_taint(0);
        assert!(f.probing > 0, "no probes emitted: {:?}", f.taint.sites);
        let mut saw_guided = false;
        while let Some(p) = f.pending.pop_front() {
            match p.probe {
                Some(pb) => f.probe_eval(p.tape, pb.seg, pb.field),
                None => {
                    // a taint-guided mutant, operand-targeted
                    saw_guided = true;
                    let _ = f.eval_cand(p.tape, 1);
                }
            }
        }
        let hit_mouse = f
            .taint
            .sites
            .values()
            .any(|p| p.a.iter().any(|&(_, fld)| fld == Field::MouseX));
        assert!(hit_mouse, "no site provenance for mouse_x");
        assert!(saw_guided, "no guided mutants emitted");
    }

    #[test]
    fn step_chunks_match_one_shot() {
        // Chunked stepping is a pure driver change, the same campaign,
        // same finds.
        let one = {
            let mut f = Fuzzer::<GameTarget>::new(MOUSEY, None, &mouse_spec()).unwrap();
            while !f.step(usize::MAX).done {}
            (f.all_finds, f.corpus.len())
        };
        let chunked = {
            let mut f = Fuzzer::<GameTarget>::new(MOUSEY, None, &mouse_spec()).unwrap();
            loop {
                let c = f.step(8);
                if c.done {
                    break;
                }
            }
            (f.all_finds, f.corpus.len())
        };
        let key = |f: &Find| (f.kind, f.item.clone());
        let a: Vec<_> = one.0.iter().map(key).collect();
        let b: Vec<_> = chunked.0.iter().map(key).collect();
        assert_eq!(a, b, "chunked finds diverged");
        assert_eq!(one.1, chunked.1, "chunked corpus diverged");
    }

    #[test]
    fn export_resume_rebuilds_oracle() {
        let mut f = Fuzzer::<GameTarget>::new(MOUSEY, None, &mouse_spec()).unwrap();
        f.step(64);
        let x = f.export();
        let mut spec = mouse_spec();
        spec.budget = 200;
        let g = Fuzzer::<GameTarget>::resume(MOUSEY, None, &spec, &x).unwrap();
        // oracle rebuilt deterministically from the corpus, resumed
        // fuzzer remembers what the first run already covered.
        assert_eq!(
            g.oracle.items.len(),
            f.oracle.items.len(),
            "oracle items lost on resume"
        );
        assert_eq!(g.corpus.len(), x.corpus.len());
        // finds trail carries over, and the export round-trips
        assert_eq!(g.all_finds.len(), x.finds.len());
        let ser = serde_json::to_string(&x).unwrap();
        let back: FuzzExport<Gene> = serde_json::from_str(&ser).unwrap();
        assert_eq!(back.corpus.len(), x.corpus.len());
    }

    #[test]
    fn edges_emerge_as_first_class_finds() {
        let z = fuzz(MOUSEY, None, &mouse_spec()).unwrap();
        let has_edge = z.finds.iter().any(|f| f.kind == FindKind::Edge);
        assert!(
            has_edge,
            "no edge finds in {:?}",
            z.finds.iter().map(|f| &f.item).collect::<Vec<_>>()
        );
        // edge finds carry a gutter-mappable CovItem
        assert!(z
            .finds
            .iter()
            .filter(|f| f.kind == FindKind::Edge)
            .all(|f| matches!(f.item_cov, Some(CovItem::Point(_)))));
    }

    #[test]
    fn cov_finds_carry_the_raw_item() {
        let z = fuzz(MOUSEY, None, &mouse_spec()).unwrap();
        assert!(
            z.finds
                .iter()
                .filter(|f| f.kind == FindKind::Cov)
                .all(|f| f.item_cov.is_some()),
            "cov find without item_cov"
        );
    }

    #[test]
    fn fuzz_par_merges_lanes() {
        let mut spec = mouse_spec();
        spec.budget = 200;
        spec.lanes = 3;
        let z = fuzz(MOUSEY, None, &spec).unwrap();
        assert!(!z.finds.is_empty(), "parallel lanes found nothing");
        assert!(z.items > 0);
    }

    #[test]
    fn mopt_swarm_stays_normalized() {
        let mut rng = Rng::new(7);
        let mut m = Mopt::new(true, GameTarget::N_OPS, &mut rng);
        // drive several windows; probabilities must stay a distribution
        for _ in 0..MOPT_WINDOW * 3 {
            let p = m.pick(&mut rng);
            assert!(p < MOPT_SWARM);
            let w = m.probs().unwrap();
            let s: f64 = w.iter().sum();
            assert!((s - 1.0).abs() < 0.01, "swarm drifted: {s}");
            m.credit(rng.below(4) == 0, &mut rng);
        }
        // and the uniform fallback never panics
        let m2 = Mopt::new(false, GameTarget::N_OPS, &mut rng);
        assert!(m2.probs().is_none());
    }

    #[test]
    fn finds_shrink_to_minimal_witnesses() {
        // A real fault tape padded with no-op segments shrinks back,
        // and still faults on the uninstrumented page.
        let z = fuzz(RACER, None, &spec()).unwrap();
        let f0 = z.faults[0].clone();
        let mut spec = spec();
        spec.trim = true;
        spec.budget = 2000;
        let mut f = Fuzzer::<GameTarget>::new(RACER, None, &spec).unwrap();
        let mut find = Find {
            item: f0.item.clone(),
            kind: FindKind::Fault,
            item_cov: None,
            tape: Vec::new(),
            genes: [
                vec![Gene::new(0); 6],
                f0.genes.clone(),
                vec![Gene::new(0); 4],
            ]
            .concat(),
            frames: Vec::new(),
            simtape: None,
            error: f0.error.clone(),
        };
        let padded = find.genes.len();
        // `step` normally refills the shrink quota, a direct call
        // grants it explicitly, same as a one-shot campaign would.
        f.shrink_quota = usize::MAX;
        f.shrink_find(&mut find);
        assert!(
            find.genes.len() < padded,
            "padding survived the shrink: {find:?}"
        );
        match replay_genes(RACER, &spec.actions, &find.genes, spec.hold) {
            Err(e) => assert!(e.contains("over speed"), "{e}"),
            Ok(()) => panic!("shrunk witness lost the fault: {find:?}"),
        }
    }

    /// Perf bench, not a correctness test: `cargo test -p literate-eval
    /// --features gen fuzz_profile -- --ignored --nocapture` (optionally
    /// under `perf record -g`) runs a fixed havoc campaign against a real
    /// seeded game, `FUZZ_PROF_GAME=pong` picks another stem, so
    /// perf-report shows where eval time goes (dispatch vs snapshot vs
    /// sig vs prims) instead of guessing.
    #[test]
    #[ignore]
    fn fuzz_profile_campaign() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
        let mut pages = std::collections::HashMap::new();
        for dir_name in ["games", "lessons", "story", "mel"] {
            if let Ok(rd) = std::fs::read_dir(root.join(dir_name)) {
                for entry in rd.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) == Some("lina") {
                        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                            pages.insert(stem.to_lowercase(), path);
                        }
                    }
                }
            }
        }
        let name = std::env::var("FUZZ_PROF_GAME").unwrap_or_else(|_| "racer".into());
        let path = pages
            .get(&name.to_lowercase())
            .unwrap_or_else(|| panic!("no seeded game {name}"));
        let raw = std::fs::read_to_string(path).unwrap();
        let src = crate::splice_includes(&raw, |inc| {
            pages
                .get(&inc.to_lowercase())
                .and_then(|p| std::fs::read_to_string(p).ok())
        })
        .expect("splice");
        // FUZZ_PROF_NODRAW=1 drops top-level `draw(...)` calls, an A/B of
        // how much of per-frame dispatch is the draw pass vs the tick.
        let src = if std::env::var_os("FUZZ_PROF_NODRAW").is_some() {
            src.lines()
                .filter(|l| !l.trim_start().starts_with("draw("))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            src
        };
        let spec = FuzzSpec {
            actions: [
                vec![],
                vec!["arrowup".into()],
                vec!["arrowdown".into()],
                vec!["arrowleft".into()],
                vec!["arrowright".into()],
            ]
            .into_iter()
            .map(crate::explore::Action::Keys)
            .collect(),
            hold: 3,
            budget: std::env::var("FUZZ_PROF_BUDGET")
                .ok()
                .and_then(|b| b.parse().ok())
                .unwrap_or(20000),
            deterministic: false,
            splice: true,
            ..FuzzSpec::default()
        };
        let t0 = std::time::Instant::now();
        let mut f = Fuzzer::<GameTarget>::new(&src, None, &spec).unwrap();
        let target: usize = std::env::var("FUZZ_PROF_EVALS")
            .ok()
            .and_then(|b| b.parse().ok())
            .unwrap_or(6000);
        let mut c;
        loop {
            c = f.step(256);
            if c.done || c.total_evals >= target {
                break;
            }
        }
        let dt = t0.elapsed();
        let p = f.prof();
        eprintln!(
            "PROF {name}: {} evals {} segs in {dt:.2?} ({:.0} evals/s) — {} items {} states",
            c.total_evals,
            p.segs,
            c.total_evals as f64 / dt.as_secs_f64(),
            c.items,
            c.states,
        );
        eprintln!(
            "PROF phases: frames={:.2?} snap={:.2?} sig={:.2?} hits={:.2?} restore={:.2?}",
            p.frames, p.snap, p.sig, p.hits, p.restore,
        );
    }
}
