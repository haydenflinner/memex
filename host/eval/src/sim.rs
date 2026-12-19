//! A deterministic multi-node harness for `chan` programs.
//!
//! `Sim` runs N [`Game`]s (the same program, or different ones) against
//! a controlled frame scheduler. Frames each node emits are queued as
//! messages and delivered to its peers under a seeded [`Policy`]: fixed
//! delay, duplication, per-tick reorder. Because `chan` is a program's
//! only door out of its VM, *everything* a set of nodes can say to each
//! other flows through this queue. Schedule it deterministically and
//! the whole distributed run replays exactly.
//!
//! ```ignore
//! let mut sim = Sim::new(LOBBY_SRC, 2, 7)?.policy(Policy {
//!     delay: 3, dups: 1, shuffle: true, ..Default::default()
//! });
//! sim.tick(&[Input::default(); 2])?;
//! sim.settle(100)?;
//! assert!(sim.converged("lobby"));
//! ```
//!
//! The fault model is half policy (every delivery. [`Policy`]) and
//! half events the harness fires between ticks: [`Sim::partition`],
//! [`Sim::crash`], [`Sim::join`], [`Sim::skew`]. A dropped frame is gone
//! for good (delta exports carry only ops since the sender's
//! watermark) so recovery goes through [`Sim::sync`], the full-snapshot
//! exchange the real transport does on a reconnect.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use crate::game::{input_to_json, Ev, Game, GameEnv, Input, Key};

/// How frames travel between nodes. Every field deterministic.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct Policy {
    /// Ticks a frame sits in flight before delivery.
    pub delay: u64,
    /// Extra seeded delay, `0..=jitter` drawn per frame, real links
    /// jitter; a fixed delay hides races a range exposes.
    pub delay_jitter: u64,
    /// Extra copies of each frame delivered (network duplication).
    pub dups: u8,
    /// Shuffle each tick's deliveries with the sim seed (reordering).
    pub shuffle: bool,
    /// Percent of harvested frames lost outright, per (frame, dst)
    /// seeded draw (0..=100). A drop is permanent (the sender's export
    /// watermark already advanced) so it exercises [`Sim::sync`], the
    /// resync path `net.ts` runs on a reconnect.
    pub drop_pct: u8,
}

/// A frame's identity on the wire — what a tape's `del` line names.
/// `Emit(k)` is the `k`-th frame `src`'s *program* emitted; `Snap(k)`
/// is the `k`-th snapshot the *harness* queued from `src` (`sync`,
/// `join`). Counters are per-source and restart-free, so a shrunk
/// tape's refs stay meaningful in any replay: "node 0's 3rd emission"
/// names whatever the program actually emits third.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seq {
    Emit(u64),
    Snap(u64),
}

/// One frame in flight to one destination. `frame` is shared per
/// emission. A broadcast to n peers clones the `Rc`, not the bytes.
#[derive(Clone)]
pub(crate) struct Msg {
    /// First tick on which this copy may be delivered.
    at: u64,
    src: usize,
    dst: usize,
    chan: String,
    frame: Rc<Vec<u8>>,
    /// Which emission/snapshot this copy carries, every dup and every
    /// dst copy of one emit shares its `Seq`, so a tape's `del` line
    /// replays the *same logical frame*, bytes of the replay's run.
    seq: Seq,
}

/// A queued message. The heap orders by `(at, seq)`: earliest due
/// first, FIFO among equals (one emission's copies stay in dst order).
/// `BinaryHeap` is a max-heap, so comparisons flip.
#[derive(Clone)]
struct QEntry {
    at: u64,
    /// Insertion counter, stable tie-break, keeps equal-`at` order
    /// identical to the old `Vec` scan.
    seq: u64,
    msg: Msg,
}

impl PartialEq for QEntry {
    fn eq(&self, o: &Self) -> bool {
        (self.at, self.seq) == (o.at, o.seq)
    }
}
impl Eq for QEntry {}
impl PartialOrd for QEntry {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for QEntry {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        (o.at, o.seq).cmp(&(self.at, self.seq))
    }
}

/// A live partition. Frames can't cross between `groups` until the
/// `until` tick, then they deliver in order. Nodes in no group are
/// outside the split and unaffected.
#[derive(Clone)]
struct Part {
    until: u64,
    groups: Vec<Vec<usize>>,
}

/// SplitMix64. A few lines of seeded PRNG, no `rand` dep.
pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    /// Seed a stream. [`Sim::new_cov`]'s seed-run drivers share the
    /// alphabet with `sweep`'s input fuzzer.
    pub(crate) fn seeded(seed: u64) -> Self {
        Rng(seed)
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
}

// ===== harness bounds =====
//
// Everything below runs inside `#[native]` calls or host entry points
// (`simSweep`/`simScrub`/`simShrink`). The VM's op budget counts
// bytecode ops and can't see these loops, and a `// sim` card's tape
// is page-supplied text. Each externally-sized loop carries a ceiling.

/// Nodes one sim may run. Every node is a compiled `Game` (a VM plus
/// its heap), so the count is the harness's memory bound.
pub(crate) const MAX_SIM_NODES: usize = 32;
/// A sim node's memory budget is the main-thread budget divided by this.
const SIM_NODE_MEM_SHARE: usize = 16;
/// Sims live per VM at once. Each holds its nodes' whole heaps.
const MAX_SIMS: usize = 64;
/// Ticks `settle`/`quiesce`/`sim::settle` may run per call. Each tick
/// steps every node under its own frame budget, so this bounds the
/// *outer* loop the per-frame caps can't see.
const MAX_SETTLE_TICKS: u64 = 10_000;
/// Seeds one `sweep` chunk runs. The host chunks larger sweeps itself.
const MAX_SWEEP_SEEDS: u64 = 512;
/// Frame horizon per sweep run.
const MAX_SWEEP_TICKS: u64 = 10_000;
/// Events a parsed tape may carry. A `// tape` card is page text, and
/// every event becomes a `TapeEv` plus (for `in`) its JSON payload.
const MAX_TAPE_EVENTS: usize = 250_000;
/// Recursion/item budget for `val_to_json`. A self-similar nested
/// input dict would otherwise blow the native stack.
const MAX_JSON_NODES: usize = 100_000;
/// Frames in flight across `queue` + `blocked` + every `Hold`'s parked
/// backlog. A program emitting each tick under `delay: u64::MAX` or a
/// permanent partition would otherwise grow these forever. Overflow is
/// recorded as a drop (the shape `drop_pct` already models).
const MAX_IN_FLIGHT: usize = 100_000;

/// Live holds a `sim::hold` program can stack up before [`release`]
/// drains them. Same "cap, not OOM" policy as the in-flight queue.
const MAX_HOLDS: usize = 256;

/// A parked-delivery rule: due frames for `(dst, chan)` accumulate in
/// `msgs` instead of feeding at the tick boundary, until a program read
/// that satisfies `pred` pulls the whole backlog in mid-op.
struct Hold {
    dst: usize,
    chan: String,
    msgs: Vec<Msg>,
    pred: Box<dyn FnMut(&crate::chan::ChanRead) -> bool>,
    /// `pred` is the `|_| true` every hold, true for `hold` and for
    /// tape `hold` lines, false only for `hold_until`. A [`SimSnap`]
    /// round-trip rebuilds non-trivial preds as `|_| true`, the same
    /// granularity loss the tape format already takes ("the predicate
    /// granularity isn't serializable").
    trivial: bool,
}

/// One thing the harness did, in order. The tape's alphabet. A tape
/// records *decisions*, not consequences: `Del` names the frame by its
/// [`Seq`] (which emission), not its bytes, so a replay under a shrunk
/// tape delivers whatever the program actually emitted. An honest
/// execution, not a recorded fiction.
#[derive(Debug, Clone, PartialEq)]
pub enum TapeEv {
    /// One `tick`, step every live node, harvest emissions. Events
    /// since the previous `Tick` are that tick's boundary: `Del`s and
    /// `In`s precede the step, fault events are host calls made between
    /// ticks. Deleting a `Tick` line merges two ticks, that is the
    /// "deliver earlier" shrink op.
    Tick,
    /// `input`/`evs` fed to `node` at this tick's step.
    In {
        node: usize,
        input: Input,
        evs: Vec<Ev>,
    },
    /// `src`'s program emitted frame `k` on `chan`, narration; replay
    /// regenerates emissions itself and ignores the line.
    Emit { src: usize, k: u64, chan: String },
    /// The harness queued snapshot `k` from `src` on `chan`, the
    /// `sync`/`join` case of [`TapeEv::Emit`].
    Snap { src: usize, k: u64, chan: String },
    /// `src`'s `k`-th emission delivered to `dst`. Repeats are real:
    /// a `dups` policy records one `Del` per copy.
    Del { src: usize, k: u64, dst: usize },
    /// `src`'s `k`-th snapshot delivered to `dst`.
    SDel { src: usize, k: u64, dst: usize },
    /// `partition(groups, lasting)` at this point in the run.
    Part {
        groups: Vec<Vec<usize>>,
        lasting: u64,
    },
    /// `crash(node, down)`, `seed` is the sim-rng draw the rebooted
    /// node's program-rng stream was seeded with.
    Crash { node: usize, down: u64, seed: u64 },
    /// `join`, a new node compiled from `page`'s source.
    Join { page: String },
    /// `skew(node, every)`.
    Skew { node: usize, every: u64 },
    /// `sync(chan)`, full-snapshot exchange.
    Sync { chan: String },
    /// `hold(dst, chan)`, predicate holds (`hold_until`) record as
    /// plain holds; the predicate granularity isn't serializable.
    Hold { dst: usize, chan: String },
    /// `release(dst, chan)`.
    Release { dst: usize, chan: String },
}

/// A run, as replayable data: the seed, each node's page label, and
/// the ordered events. This is what shrinking edits. Every line is
/// independently deletable, and refs that stop applying are skipped.
#[derive(Debug, Clone)]
pub struct Tape {
    pub seed: u64,
    /// Page label (or source text, for hosts without names) per
    /// initial node, `join`s carry theirs inline.
    pub pages: Vec<String>,
    pub evs: Vec<TapeEv>,
}

impl Tape {
    /// The tape as text lines, one per event, header first. The card
    /// format: `sim 7 2` / `page pong-mp` / `tick` / `in 0 {json}` /
    /// `emit 0 3 pong` / `del 0 3 1` / `snap 0 0 pong` / `sdel 0 0 1` /
    /// `part 0|1 5` / `crash 1 3 <seed>` / `join pong-mp` /
    /// `skew 1 4` / `sync pong` / `hold 1 pong` / `rel 1 pong`.
    /// Names and chans are last-field verbatim so spaces survive.
    pub fn to_lines(&self) -> Vec<String> {
        let mut out = vec![format!("sim {} {}", self.seed, self.pages.len())];
        for p in &self.pages {
            out.push(format!("page {p}"));
        }
        for ev in &self.evs {
            out.push(ev_line(ev));
        }
        out
    }

    /// The `evs` as tape lines — [`to_lines`](Self::to_lines) without
    /// the `sim`/`page` header. The corpus codec: a genome is the
    /// event list; the header (seed, sources) is ambient context.
    pub fn evs_lines(evs: &[TapeEv]) -> Vec<String> {
        evs.iter().map(ev_line).collect()
    }

    /// Inverse of [`evs_lines`](Self::evs_lines), event lines only,
    /// no `sim` header. Malformed lines error, same as `from_lines`.
    pub fn evs_of_lines(lines: &[String]) -> Result<Vec<TapeEv>, String> {
        let mut evs = Vec::with_capacity(lines.len());
        for (i, line) in lines.iter().enumerate() {
            evs.push(ev_of_line(i + 1, line)?);
            if evs.len() > MAX_TAPE_EVENTS {
                return Err(format!("tape: more than {MAX_TAPE_EVENTS} events"));
            }
        }
        Ok(evs)
    }

    /// Inverse of [`Tape::to_lines`]. Malformed lines error, a tape is
    /// only worth keeping if it parses.
    pub fn from_lines(lines: &[String]) -> Result<Tape, String> {
        let mut it = lines.iter().enumerate();
        let head = it.next().map(|(_, l)| l.as_str()).unwrap_or("");
        let mut hw = head.split_whitespace();
        if hw.next() != Some("sim") {
            return Err("tape: first line must be `sim <seed> <nodes>`".into());
        }
        let seed: u64 = hw
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or("tape: bad seed")?;
        let n: usize = hw
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or("tape: bad node count")?;
        if n > MAX_SIM_NODES {
            return Err(format!("tape: {MAX_SIM_NODES} nodes max"));
        }
        let mut pages = Vec::with_capacity(n);
        let mut evs = Vec::new();
        for (ln, line) in it {
            let err = |m: &str| format!("tape line {}: {m} (`{line}`)", ln + 1);
            let (verb, rest) = line.split_once(' ').unwrap_or((line.as_str(), ""));
            if verb == "page" {
                pages.push(rest.to_string());
                continue;
            }
            evs.push(ev_of_line(ln + 1, line)?);
            if evs.len() > MAX_TAPE_EVENTS {
                return Err(err(&format!("more than {MAX_TAPE_EVENTS} events")));
            }
        }
        if pages.len() != n {
            return Err(format!(
                "tape: header says {n} nodes, got {} pages",
                pages.len()
            ));
        }
        Ok(Tape { seed, pages, evs })
    }
}

/// One event as its tape line. The [`Tape::to_lines`] body, factored
/// out so [`Tape::evs_lines`] reuses it verbatim.
pub(crate) fn ev_line(ev: &TapeEv) -> String {
    match ev {
        TapeEv::Tick => "tick".into(),
        TapeEv::In { node, input, evs } => {
            let js = serde_json::to_string(&(input, evs)).unwrap_or_default();
            format!("in {node} {js}")
        }
        TapeEv::Emit { src, k, chan } => format!("emit {src} {k} {chan}"),
        TapeEv::Snap { src, k, chan } => format!("snap {src} {k} {chan}"),
        TapeEv::Del { src, k, dst } => format!("del {src} {k} {dst}"),
        TapeEv::SDel { src, k, dst } => format!("sdel {src} {k} {dst}"),
        TapeEv::Part { groups, lasting } => {
            let gs = groups
                .iter()
                .map(|g| {
                    g.iter()
                        .map(|i| i.to_string())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .collect::<Vec<_>>()
                .join("|");
            format!("part {gs} {lasting}")
        }
        TapeEv::Crash { node, down, seed } => format!("crash {node} {down} {seed}"),
        TapeEv::Join { page } => format!("join {page}"),
        TapeEv::Skew { node, every } => format!("skew {node} {every}"),
        TapeEv::Sync { chan } => format!("sync {chan}"),
        TapeEv::Hold { dst, chan } => format!("hold {dst} {chan}"),
        TapeEv::Release { dst, chan } => format!("rel {dst} {chan}"),
    }
}

/// One tape line as its event. [`Tape::from_lines`]' event arms
/// factored out for [`Tape::evs_of_lines`]. `ln` is the 1-based line
/// number, only for error text.
fn ev_of_line(ln: usize, line: &str) -> Result<TapeEv, String> {
    let err = |m: &str| format!("tape line {ln}: {m} (`{line}`)");
    let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
    let nums = |rest: &str| -> Vec<usize> {
        rest.split_whitespace()
            .filter_map(|s| s.parse().ok())
            .collect()
    };
    let need = |got: usize, want: usize| -> Result<(), String> {
        if got < want {
            Err(err("missing number"))
        } else {
            Ok(())
        }
    };
    match verb {
        "tick" => Ok(TapeEv::Tick),
        "in" => {
            let (node, js) = rest.split_once(' ').unwrap_or((rest, "{}"));
            let (input, vevs): (Input, Vec<Ev>) =
                serde_json::from_str(js).map_err(|e| err(&format!("bad input json: {e}")))?;
            Ok(TapeEv::In {
                node: node.parse().map_err(|_| err("bad node"))?,
                input,
                evs: vevs,
            })
        }
        "emit" | "snap" => {
            let mut w = rest.splitn(3, ' ');
            let (src, k) = (
                w.next().and_then(|s| s.parse().ok()),
                w.next().and_then(|s| s.parse().ok()),
            );
            let (src, k) = (
                src.ok_or_else(|| err("bad emit/snap"))?,
                k.ok_or_else(|| err("bad emit/snap"))?,
            );
            let chan = w.next().unwrap_or("").to_string();
            Ok(if verb == "emit" {
                TapeEv::Emit { src, k, chan }
            } else {
                TapeEv::Snap { src, k, chan }
            })
        }
        "del" | "sdel" => {
            let ns = nums(rest);
            need(ns.len(), 3)?;
            Ok(if verb == "del" {
                TapeEv::Del {
                    src: ns[0],
                    k: ns[1] as u64,
                    dst: ns[2],
                }
            } else {
                TapeEv::SDel {
                    src: ns[0],
                    k: ns[1] as u64,
                    dst: ns[2],
                }
            })
        }
        "part" => {
            let (gstr, last) = rest
                .split_once(' ')
                .ok_or_else(|| err("part needs <groups> <lasting>"))?;
            let groups: Vec<Vec<usize>> = gstr
                .split('|')
                .map(|g| g.split(',').filter_map(|i| i.parse().ok()).collect())
                .collect();
            Ok(TapeEv::Part {
                groups,
                lasting: last.parse().map_err(|_| err("bad lasting"))?,
            })
        }
        "crash" => {
            let ns = nums(rest);
            need(ns.len(), 3)?;
            Ok(TapeEv::Crash {
                node: ns[0],
                down: ns[1] as u64,
                seed: ns[2] as u64,
            })
        }
        "join" => Ok(TapeEv::Join {
            page: rest.to_string(),
        }),
        "skew" => {
            let ns = nums(rest);
            need(ns.len(), 2)?;
            Ok(TapeEv::Skew {
                node: ns[0],
                every: ns[1] as u64,
            })
        }
        "sync" => Ok(TapeEv::Sync {
            chan: rest.to_string(),
        }),
        "hold" | "rel" => {
            let (dst, chan) = rest.split_once(' ').unwrap_or((rest, ""));
            let ev = TapeEv::Hold {
                dst: dst.parse().map_err(|_| err("bad dst"))?,
                chan: chan.to_string(),
            };
            Ok(if verb == "hold" {
                ev
            } else {
                let TapeEv::Hold { dst, chan } = ev else {
                    unreachable!()
                };
                TapeEv::Release { dst, chan }
            })
        }
        other => Err(err(&format!("unknown event `{other}`"))),
    }
}

/// N running programs plus the frames between them. Node `i`'s inner
/// docs use peer seed `i + 1` and its own program-random stream derived
/// from `seed`. Set at construction, before any `chan::open` or
/// `random` can run.
pub struct Sim {
    nodes: Vec<Game>,
    /// Each node's source, a [`crash`](Sim::crash)ed node recompiles
    /// from it.
    sources: Vec<String>,
    /// In-flight frames, earliest-`at` first, the due-scan pops instead
    /// of rescanning the whole flight set every tick (a deep backlog
    /// cost O(queue) per tick plus O(queue) per `remove`).
    queue: std::collections::BinaryHeap<QEntry>,
    /// Monotonic insertion counter. `QEntry`'s tie-break.
    qseq: u64,
    /// Due-but-gated frames (partition, rebooting dst), re-checked per
    /// tick, delivered oldest-first when they unblock. Kept out of the
    /// heap so a held-up backlog doesn't churn pop/push every tick.
    blocked: Vec<Msg>,
    /// Parked-delivery rules, shared with the per-node read hooks,
    /// which drain matching backlogs into the doc mid-read. [`hold`]
    /// pushes onto this.
    holds: Rc<RefCell<Vec<Hold>>>,
    /// Live partitions, frames can't cross a partition's groups until
    /// its `until` tick passes.
    parts: Vec<Part>,
    /// `Some(until)` while node `i` reboots after [`Sim::crash`]: it
    /// doesn't step and due frames for it wait in the queue.
    down: Vec<Option<u64>>,
    /// Per-node step interval. [`Sim::skew`] sets `pace[i] > 1` so
    /// node `i` steps only when `tick % pace == 0` (a slow machine).
    pace: Vec<u64>,
    /// The construction seed, a late [`Sim::join`] derives streams
    /// from it the same way the original nodes did.
    seed: u64,
    tick_n: u64,
    rng: Rng,
    policy: Policy,
    /// Node source labels, page names when the host resolves them,
    /// the source text otherwise. `join` appends. Recorded into the
    /// tape's `page`/`join` lines.
    labels: Vec<String>,
    /// How many of `labels`/`sources` were initial nodes, the rest
    /// `join`ed. `tape().pages` covers only the initial set; joins
    /// carry their own `join` lines.
    n0: usize,
    /// The recorded run, every event the tape replays.
    tape: Vec<TapeEv>,
    /// Per-node counters: program emissions and harness snapshots, the
    /// `k` a `del`/`sdel` line names. Grown by `emit`/`snap`.
    emit_k: Vec<u64>,
    snap_k: Vec<u64>,
    /// Replay state. `None` while recording (the normal path). The
    /// pools hold replay-time frames by their tape `Seq` so `del`
    /// lines fetch whatever this run actually emitted.
    replay: Option<Replay>,
    /// Each node's draw list from its most recent step, what the
    /// screen showed at the run's last tick. [`Sim::prims`] reads it;
    /// sweeps hash it into a state signature.
    prims: Vec<Vec<crate::DrawPrim>>,
    /// Frames dropped because an in-flight backlog hit
    /// [`MAX_IN_FLIGHT`], the cap makes a `delay: u64::MAX` policy a
    /// lossy link instead of a memory bomb; same failure shape
    /// `drop_pct` already models.
    cap_dropped: u64,
    /// Tape events the run recorded past [`MAX_TAPE_EVENTS`], the tape
    /// is a prefix thereafter, honest about where it ends.
    tape_dropped: u64,
    /// Distinct `(chan, op)` read sites any node observed, the run's
    /// observation coverage, shared with every node's read hook (and
    /// a `join`'d or rebooted node's too). A sweep dedupes on the
    /// final screen; this is the "how it got there" signal.
    read_sites: Rc<RefCell<std::collections::HashSet<(String, &'static str)>>>,
    /// The coverage-instrumented plan every node was compiled from,
    /// `Some` on a [`Sim::new_cov`] sim. Reboots ([`Sim::crash`]) and
    /// `join`s recompile through it so spawned nodes keep the `cov::`
    /// natives the instrumented source calls.
    cov_plan: Option<Rc<crate::coverage::Plan>>,
    /// `Game::set_nodraw` applied to every node, survives the respawn
    /// a crash or join does, so fuzz runs stay draw-free.
    nodraw: bool,
}

/// State a replaying sim keeps. Set for the duration of
/// [`Sim::replay`]. `del`/`sdel` lines whose frame hasn't been produced
/// yet sit in `awaiting` and flush after the first harvest that yields
/// them (a shrunk tape's refs fire as soon as they're legal).
#[derive(Clone, Default)]
struct Replay {
    /// `(src, emit-k)` → frame, program emissions as this run makes them.
    emits: std::collections::HashMap<(usize, u64), (String, Rc<Vec<u8>>)>,
    /// `(src, snap-k)` → frame, harness-queued snapshots ditto.
    snaps: std::collections::HashMap<(usize, u64), (String, Rc<Vec<u8>>)>,
    /// `del`/`sdel` events awaiting their frame — `(seq, src, dst)`.
    awaiting: Vec<(Seq, usize, usize)>,
    /// Inputs accumulated since the last `tick` marker, by node,
    /// merged when a shrunk tape lands two `in`s on one node in a tick.
    inputs: std::collections::HashMap<usize, (Input, Vec<Ev>)>,
}

/// A whole-sim checkpoint. The [`Sim::snapshot`] payload. Node
/// `GameSnap`s plus wire state; `sources`/`labels`/`tape`/`nodes`
/// rewind by length because they only ever grow.
pub(crate) struct SimSnap {
    /// Per-node session snaps, taken on the same `Game`s the snap
    /// restores into (a post-snap `crash`/`join` respawn is the only
    /// case restore has to fix up).
    nodes: Vec<crate::game::GameSnap>,
    queue: std::collections::BinaryHeap<QEntry>,
    qseq: u64,
    blocked: Vec<Msg>,
    holds: Vec<HoldSnap>,
    parts: Vec<Part>,
    down: Vec<Option<u64>>,
    pace: Vec<u64>,
    tick_n: u64,
    /// The sim-rng's raw position, `crash` draws and `shuffle`/`drop`/
    /// `jitter` policy draws must replay identically.
    rng: u64,
    policy: Policy,
    n_sources: usize,
    n_labels: usize,
    n_tape: usize,
    n_nodes: usize,
    n0: usize,
    emit_k: Vec<u64>,
    snap_k: Vec<u64>,
    /// Replay pools, cloned whole so `del`/`sdel` refs resolve against
    /// exactly the emissions this point had registered.
    replay: Option<Replay>,
    prims: Vec<Vec<crate::DrawPrim>>,
    cap_dropped: u64,
    tape_dropped: u64,
    read_sites: std::collections::HashSet<(String, &'static str)>,
}

/// A hold's serializable half: its parked backlog, not the closure.
/// `trivial` records whether `pred` was `|_| true`. Restores rebuild
/// it as such either way, matching the tape format's granularity.
struct HoldSnap {
    dst: usize,
    chan: String,
    msgs: Vec<Msg>,
    trivial: bool,
}

impl SimSnap {
    /// One signature over the nodes' [`GameSnap::sig`]s — the oracle's
    /// "did we visit a new distributed state" key. Order matters:
    /// (node 0 wrote, node 1 idle) differs from (node 0 idle, node 1
    /// wrote), and the fold keeps that.
    pub(crate) fn sig(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for s in &self.nodes {
            std::hash::Hash::hash(&s.sig(), &mut h);
        }
        std::hash::Hasher::finish(&h)
    }
}

/// Build node `i`: compile `src`, fix its deterministic chan-peer and
/// program-rng streams, and install the pull-delivery read hook that
/// lets a [`Hold`]'s parked frames land inside a matching program read.
/// Shared by [`Sim::mixed`], [`Sim::join`], and [`Sim::crash`]'s reboot.
fn spawn(
    src: &str,
    i: usize,
    seed: u64,
    holds: &Rc<RefCell<Vec<Hold>>>,
    sites: &Rc<RefCell<std::collections::HashSet<(String, &'static str)>>>,
) -> Result<Game, String> {
    spawn_game(Game::compile(src)?, i, seed, holds, sites)
}

/// The same node build over a pre-compiled program. A sweep's seeds
/// all run one source, so the front end (parse/solve/lower/emit) runs
/// once per chunk instead of once per node per seed.
fn spawn_parts(
    parts: &crate::game::Parts,
    i: usize,
    seed: u64,
    holds: &Rc<RefCell<Vec<Hold>>>,
    sites: &Rc<RefCell<std::collections::HashSet<(String, &'static str)>>>,
) -> Result<Game, String> {
    spawn_game(
        Game::from_parts(parts.0.clone(), parts.1.clone()),
        i,
        seed,
        holds,
        sites,
    )
}

fn spawn_game(
    mut g: Game,
    i: usize,
    seed: u64,
    holds: &Rc<RefCell<Vec<Hold>>>,
    sites: &Rc<RefCell<std::collections::HashSet<(String, &'static str)>>>,
) -> Result<Game, String> {
    // nodes live inside the caller's process next to it: each gets a
    // share of the main-thread budget, not a whole one
    g.vm.set_mem_budget(crate::game_mem_budget() / SIM_NODE_MEM_SHARE);
    g.set_chan_seed(i as u64 + 1);
    // Program randomness is per-node entropy in reality, derive a
    // distinct deterministic stream per node so the sim still replays
    // without making every node's dice identical.
    g.set_rng_seed(Rng(seed ^ (i as u64 + 1).wrapping_mul(0x9E3779B97F4A7C15)).next());
    // The pull-delivery hook: when this node's program performs a read
    // a [`Hold`] predicates on, that hold's parked frames land *inside
    // the read*, the interleaving "arrived between drain and get" that
    // the tick loop can't schedule. Reads of unheld channels and
    // non-matching ops see nothing.
    let holds = Rc::clone(holds);
    // Every read also lands in `sites`, the run's observation
    // coverage: two runs that reach the same screen through different
    // read sequences differ in the only way that matters to a chan
    // program.
    let sites = Rc::clone(sites);
    g.on_chan_read(move |io, site| {
        sites.borrow_mut().insert((site.chan.clone(), site.op));
        let mut holds = holds.borrow_mut();
        for h in holds.iter_mut() {
            if h.dst != i || h.chan != site.chan || !(h.pred)(site) {
                continue;
            }
            // Parked backlog lands in one `import_batch`, the pull is
            // atomic inside the read by design, so feed the batch once.
            let frames: Vec<Vec<u8>> = std::mem::take(&mut h.msgs)
                .into_iter()
                .map(|m| (*m.frame).clone())
                .collect();
            if !frames.is_empty() {
                io.feed(&h.chan, frames)?;
            }
        }
        Ok(())
    });
    Ok(g)
}

impl Sim {
    /// Ops every node's VM has run so far (top level and frames), what a
    /// sim native charges to its caller's op budget.
    pub fn ops_spent(&self) -> u64 {
        self.nodes
            .iter()
            .map(|g| g.steps)
            .fold(0, u64::saturating_add)
    }

    /// Compile `source` into `n` nodes under `seed`. The same source for
    /// every node is the common case; [`Sim::mixed`] takes per-node
    /// sources.
    pub fn new(source: &str, n: usize, seed: u64) -> Result<Self, String> {
        // reject before the `vec!`, a `sim::new(p, 1e9)` mustn't
        // allocate a billion sources on its way to `mixed`'s error
        if n > MAX_SIM_NODES {
            return Err(format!("sim: {MAX_SIM_NODES} nodes max"));
        }
        Self::mixed(&vec![source; n], seed)
    }

    /// Nodes running different programs, e.g. a lobby host and a
    /// client, each with their own code.
    pub fn mixed(sources: &[&str], seed: u64) -> Result<Self, String> {
        if sources.len() > MAX_SIM_NODES {
            return Err(format!("sim: {MAX_SIM_NODES} nodes max"));
        }
        let holds: Rc<RefCell<Vec<Hold>>> = Rc::new(RefCell::new(Vec::new()));
        let sites = Rc::new(RefCell::new(std::collections::HashSet::new()));
        let mut nodes = Vec::with_capacity(sources.len());
        for (i, src) in sources.iter().enumerate() {
            nodes.push(spawn(src, i, seed, &holds, &sites)?);
        }
        Self::assemble(nodes, sources, seed, holds, sites)
    }

    /// `mixed` over pre-compiled programs ([`Game::compile_parts`]'s
    /// output) so a sweep compiles each source once per chunk instead
    /// of once per node per seed. `labels` names the pages for tapes.
    /// Caveat: the sim has no source text, so [`Sim::crash`] reboots
    /// and [`Sim::join`] can't apply here (they recompile), sweeps
    /// don't use either.
    pub fn mixed_prebuilt(
        parts: &[Rc<crate::game::Parts>],
        labels: &[String],
        seed: u64,
    ) -> Result<Self, String> {
        if parts.len() > MAX_SIM_NODES {
            return Err(format!("sim: {MAX_SIM_NODES} nodes max"));
        }
        let holds: Rc<RefCell<Vec<Hold>>> = Rc::new(RefCell::new(Vec::new()));
        let sites = Rc::new(RefCell::new(std::collections::HashSet::new()));
        let mut nodes = Vec::with_capacity(parts.len());
        for (i, p) in parts.iter().enumerate() {
            nodes.push(spawn_parts(p, i, seed, &holds, &sites)?);
        }
        Self::assemble(nodes, labels, seed, holds, sites)
    }

    fn assemble<T: ToString>(
        nodes: Vec<Game>,
        sources: &[T],
        seed: u64,
        holds: Rc<RefCell<Vec<Hold>>>,
        read_sites: Rc<RefCell<std::collections::HashSet<(String, &'static str)>>>,
    ) -> Result<Self, String> {
        Ok(Self {
            nodes,
            sources: sources.iter().map(|s| s.to_string()).collect(),
            queue: std::collections::BinaryHeap::new(),
            qseq: 0,
            blocked: Vec::new(),
            holds,
            parts: Vec::new(),
            down: vec![None; sources.len()],
            pace: vec![1; sources.len()],
            seed,
            tick_n: 0,
            rng: Rng(seed),
            policy: Policy::default(),
            labels: sources.iter().map(|s| s.to_string()).collect(),
            n0: sources.len(),
            tape: Vec::new(),
            emit_k: vec![0; sources.len()],
            snap_k: vec![0; sources.len()],
            replay: None,
            prims: vec![Vec::new(); sources.len()],
            cap_dropped: 0,
            tape_dropped: 0,
            read_sites,
            cov_plan: None,
            nodraw: false,
        })
    }

    /// `new` over a [`coverage::Plan`](crate::coverage::Plan): every
    /// node compiles the instrumented text, so `cov::` probes fill the
    /// counts each node's `take_hits` drains. The fuzzer's entry point.
    /// Crash reboots and `join`s recompile through the plan (a plain
    /// `compile` would die on the unbound `cov::` natives).
    pub(crate) fn new_cov(
        plan: &Rc<crate::coverage::Plan>,
        n: usize,
        seed: u64,
    ) -> Result<Self, String> {
        if n > MAX_SIM_NODES {
            return Err(format!("sim: {MAX_SIM_NODES} nodes max"));
        }
        let holds: Rc<RefCell<Vec<Hold>>> = Rc::new(RefCell::new(Vec::new()));
        let sites = Rc::new(RefCell::new(std::collections::HashSet::new()));
        let mut nodes = Vec::with_capacity(n);
        for i in 0..n {
            nodes.push(spawn_game(
                Game::compile_cov(plan)?,
                i,
                seed,
                &holds,
                &sites,
            )?);
        }
        let srcs: Vec<&str> = vec![plan.text.as_str(); n];
        let mut sim = Self::assemble(nodes, &srcs, seed, holds, sites)?;
        sim.cov_plan = Some(Rc::clone(plan));
        Ok(sim)
    }

    /// Node source labels, the page names `sim::new` resolved, or the
    /// source text for direct `Sim::new` callers. Recorded as the
    /// tape's `page` lines so `sim::replay` can re-resolve them.
    pub fn set_labels(&mut self, labels: &[String]) {
        self.labels = labels.iter().cloned().collect();
    }

    /// The run so far, as replayable data, the header names `labels`,
    /// events are every recorded step in order.
    pub fn tape(&self) -> Tape {
        Tape {
            seed: self.seed,
            pages: self.labels[..self.n0].to_vec(),
            evs: self.tape.clone(),
        }
    }

    /// Push `m` onto the flight heap under the next insertion seq,
    /// the `QEntry` tie-break that keeps equal-`at` delivery in queue
    /// order. Past [`MAX_IN_FLIGHT`] the frame drops as network loss.
    fn enqueue(&mut self, m: Msg) {
        if self.queue.len() + self.blocked.len() >= MAX_IN_FLIGHT {
            self.cap_dropped += 1;
            return;
        }
        let seq = self.qseq;
        self.qseq += 1;
        self.queue.push(QEntry {
            at: m.at,
            seq,
            msg: m,
        });
    }

    /// Record one tape event, stops appending past
    /// [`MAX_TAPE_EVENTS`] (a long enough run is a memory sink even
    /// with honest policies; the tape is a prefix after that).
    fn note(&mut self, ev: TapeEv) {
        if self.tape.len() < MAX_TAPE_EVENTS {
            self.tape.push(ev);
        } else {
            self.tape_dropped += 1;
        }
    }

    /// Queue a harness-pushed frame (`sync`/`join` snapshots): assign
    /// its `Snap` seq, record the `snap` line, and, in replay,
    /// stash it for `sdel` lookups instead of the live queue (replay
    /// deliveries are all explicit).
    fn push_snap(&mut self, src: usize, dst: usize, chan: String, frame: Rc<Vec<u8>>, at: u64) {
        let k = self.snap_k[src];
        self.snap_k[src] += 1;
        if self.replay.is_some() {
            self.replay
                .as_mut()
                .unwrap()
                .snaps
                .insert((src, k), (chan, frame));
            return;
        }
        self.note(TapeEv::Snap {
            src,
            k,
            chan: chan.clone(),
        });
        self.enqueue(Msg {
            at,
            src,
            dst,
            chan,
            frame,
            seq: Seq::Snap(k),
        });
    }

    /// Deliver one in-flight frame: held channels park for a matching
    /// read, everything else feeds straight in. Shared by the live
    /// due-scan and the replay's `del`/`sdel` handling.
    fn deliver(&mut self, m: Msg) -> Result<(), String> {
        let mut holds = self.holds.borrow_mut();
        if let Some(h) = holds
            .iter_mut()
            .find(|h| h.dst == m.dst && h.chan == m.chan)
        {
            if h.msgs.len() >= MAX_IN_FLIGHT {
                self.cap_dropped += 1;
            } else {
                h.msgs.push(m);
            }
            Ok(())
        } else {
            drop(holds);
            self.nodes[m.dst].chan_feed(&m.chan, vec![(*m.frame).clone()])
        }
    }

    /// Park frames addressed to `dst` on `chan`, due frames stop being
    /// delivered at the tick boundary and instead land atomically inside
    /// the program's *next read* of `chan`. The read-hook lever: what a
    /// `get`/`drain` observes becomes a decision the harness takes at
    /// read granularity, so "the rival's claim lands between `drain`
    /// and `get`" is expressible. Reads of other channels are untouched.
    /// [`hold_until`] scopes which ops pull the backlog;
    /// [`release`] delivers it and lifts the hold.
    pub fn hold(&mut self, dst: usize, chan: &str) -> &mut Self {
        self.hold_impl(dst, chan, |_| true, true)
    }

    /// [`hold`], but only reads matching `pred` pull the backlog, e.g.
    /// `hold_until(1, "pong", |r| r.op == "get")` keeps `drain`/`keys`
    /// blind while `get` sees the write, the exact "arrived between the
    /// two calls" schedule. `pred` sees the [`crate::chan::ChanRead`]
    /// site, match on `op`, `key`, or the `ordinal` (the nth read).
    pub fn hold_until(
        &mut self,
        dst: usize,
        chan: &str,
        pred: impl FnMut(&crate::chan::ChanRead) -> bool + 'static,
    ) -> &mut Self {
        self.hold_impl(dst, chan, pred, false)
    }

    /// Shared body, `trivial` marks the `|_| true` pred [`hold`]
    /// installs, so a [`SimSnap`] restore knows it rebuilds losslessly.
    fn hold_impl(
        &mut self,
        dst: usize,
        chan: &str,
        pred: impl FnMut(&crate::chan::ChanRead) -> bool + 'static,
        trivial: bool,
    ) -> &mut Self {
        if self.holds.borrow().len() >= MAX_HOLDS {
            // Still record the tape event so a replay takes the same
            // capped path; the extra hold just never parks anything.
            if self.replay.is_none() {
                self.note(TapeEv::Hold {
                    dst,
                    chan: chan.to_string(),
                });
            }
            return self;
        }
        self.holds.borrow_mut().push(Hold {
            dst,
            chan: chan.to_string(),
            msgs: Vec::new(),
            trivial,
            pred: Box::new(pred),
        });
        if self.replay.is_none() {
            self.note(TapeEv::Hold {
                dst,
                chan: chan.to_string(),
            });
        }
        self
    }

    /// Stop holding `(dst, chan)` and deliver its backlog now.
    pub fn release(&mut self, dst: usize, chan: &str) -> Result<(), String> {
        if self.replay.is_none() {
            self.note(TapeEv::Release {
                dst,
                chan: chan.to_string(),
            });
        }
        // All matching holds share (dst, chan), so the released backlog
        // is one `import_batch`, frames stay in park order.
        let frames: Vec<Vec<u8>> = self
            .holds
            .borrow_mut()
            .extract_if(.., |h| h.dst == dst && h.chan == chan)
            .flat_map(|h| h.msgs)
            .map(|m| (*m.frame).clone())
            .collect();
        if !frames.is_empty() {
            self.nodes[dst].chan_feed(chan, frames)?;
        }
        Ok(())
    }

    /// Frames currently parked for `(dst, chan)`, how much state a
    /// `hold`'d read is about to observe at once.
    pub fn parked(&self, dst: usize, chan: &str) -> usize {
        self.holds
            .borrow()
            .iter()
            .filter(|h| h.dst == dst && h.chan == chan)
            .map(|h| h.msgs.len())
            .sum()
    }

    /// Override the delivery policy (default: everything delivered next
    /// tick, once, in order).
    pub fn policy(mut self, policy: Policy) -> Self {
        self.policy = policy;
        self
    }

    /// Split `groups` apart for `lasting` ticks, the split-brain
    /// stress test. Frames crossing a group boundary stay queued (TCP
    /// keeps retrying; the pair just can't reach each other) and
    /// deliver in order once the partition lifts. Nodes in no listed
    /// group are outside the split: they talk to everyone.
    pub fn partition(&mut self, groups: &[&[usize]], lasting: u64) -> &mut Self {
        if self.replay.is_none() {
            self.note(TapeEv::Part {
                groups: groups.iter().map(|g| g.to_vec()).collect(),
                lasting,
            });
        }
        self.parts.push(Part {
            until: self.tick_n.saturating_add(lasting),
            groups: groups.iter().map(|g| g.to_vec()).collect(),
        });
        self
    }

    /// Hard-kill `node`: the VM and its world are gone, but the
    /// persisted chan docs survive, the same state the real host had
    /// durably stored on the page. A fresh `Game` is compiled from the
    /// node's source, re-imports the snapshots, and reboots after
    /// `down_ticks`: while down it doesn't step and frames addressed to
    /// it wait in the queue. The reboot keeps the same deterministic
    /// peer id, so a program that identifies itself by `chan::id`
    /// comes back as itself.
    pub fn crash(&mut self, node: usize, down_ticks: u64) -> Result<(), String> {
        // A reboot draws a fresh program-rng stream, still seeded (the
        // sim stream draws it) but not a replay of the dead process's.
        // The draw is recorded so a replay seeds the reboot identically.
        let rng_seed = self.rng.next();
        if self.replay.is_none() {
            self.note(TapeEv::Crash {
                node,
                down: down_ticks,
                seed: rng_seed,
            });
        }
        self.crash_seeded(node, down_ticks, rng_seed)
    }

    /// `crash` with the reboot's program-rng seed given, the replay
    /// path, where the tape carries the draw the recorded run made.
    fn crash_seeded(&mut self, node: usize, down_ticks: u64, rng_seed: u64) -> Result<(), String> {
        // Persisted state survives: snapshot every open chan doc before
        // the process dies, the same bytes the page's wire lists held.
        let snaps: Vec<(String, Vec<u8>)> = self.nodes[node]
            .chan_names()
            .into_iter()
            .filter_map(|name| self.nodes[node].chan_snapshot(&name).map(|b| (name, b)))
            .collect();
        let mut g = self.respawn(node)?;
        g.set_rng_seed(rng_seed);
        for (name, bytes) in snaps {
            g.chan_feed(&name, vec![bytes])?;
        }
        self.nodes[node] = g;
        self.down[node] = Some(self.tick_n.saturating_add(down_ticks.max(1)));
        Ok(())
    }

    /// A late joiner: compile `src` as the next node, then give it the
    /// full state, every peer queues a snapshot frame, the same bytes
    /// the real vv-handshake sends a member that announces an empty
    /// version. Returns the new node's index.
    pub fn join(&mut self, src: &str) -> Result<usize, String> {
        self.join_named(src, src)
    }

    /// `join` carrying the page *name* the host resolved `src` from,
    /// the tape's `join` line records the name so `sim::replay` can
    /// re-resolve it.
    pub(crate) fn join_named(&mut self, src: &str, label: &str) -> Result<usize, String> {
        if self.nodes.len() >= MAX_SIM_NODES {
            return Err(format!("sim: {MAX_SIM_NODES} nodes max — join refused"));
        }
        if self.replay.is_none() {
            self.note(TapeEv::Join {
                page: label.to_string(),
            });
        }
        let i = self.nodes.len();
        // A `join` under a cov sim compiles through the plan, the
        // resolved source text is only ever the plan's own page.
        let g = if self.cov_plan.is_some() {
            self.respawn(i)?
        } else {
            spawn(src, i, self.seed, &self.holds, &self.read_sites)?
        };
        self.nodes.push(g);
        self.sources.push(src.to_string());
        self.labels.push(label.to_string());
        self.down.push(None);
        self.pace.push(1);
        self.emit_k.push(0);
        self.snap_k.push(0);
        self.prims.push(Vec::new());
        for src_i in 0..i {
            for chan in self.nodes[src_i].chan_names() {
                if let Some(frame) = self.nodes[src_i].chan_snapshot(&chan) {
                    let at = self.tick_n.saturating_add(self.policy.delay);
                    self.push_snap(src_i, i, chan, Rc::new(frame), at);
                }
            }
        }
        Ok(i)
    }

    /// Compile node `i`'s source back into a fresh `Game`, the
    /// reboot path ([`Sim::crash`]) and `Sim::restore`'s fix for a
    /// snapshot taken before a swap. Cov sims go through the plan so
    /// the `cov::` natives stay bound; `nodraw` reapplies either way.
    fn respawn(&self, i: usize) -> Result<Game, String> {
        let g = match &self.cov_plan {
            Some(plan) => Game::compile_cov(plan)?,
            None => Game::compile(&self.sources[i])?,
        };
        let g = spawn_game(g, i, self.seed, &self.holds, &self.read_sites)?;
        g.set_nodraw(self.nodraw);
        Ok(g)
    }

    /// `Game::set_nodraw` on every node, draw emitters still run
    /// (their branch coverage is real) but prim construction and the
    /// scene walk are skipped. Reapplies on `crash`/`join` respawns.
    pub(crate) fn set_nodraw(&mut self, on: bool) {
        self.nodraw = on;
        for g in &mut self.nodes {
            g.set_nodraw(on);
        }
    }

    /// Every channel any node has open, the union alphabet the
    /// fuzzer's `hold`/`rel`/`sync` genes name.
    pub(crate) fn chan_names(&self) -> Vec<String> {
        let mut names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for g in &self.nodes {
            names.extend(g.chan_names());
        }
        names.into_iter().collect()
    }

    /// Enter replay mode on a live sim, the fuzzer's `run` drives
    /// [`replay_ev`](Self::replay_ev) itself so it can measure and
    /// checkpoint per tick. Delivery decisions then come from the
    /// events fed in, not the policy.
    pub(crate) fn arm_replay(&mut self) {
        self.replay = Some(Replay::default());
    }

    /// Node `i` ticks slower than the wall clock, it steps once every
    /// `every` sim ticks (frames still arrive and merge while it idles).
    /// `1` restores full speed.
    pub fn skew(&mut self, node: usize, every: u64) -> &mut Self {
        if self.replay.is_none() {
            self.note(TapeEv::Skew { node, every });
        }
        self.pace[node] = every.max(1);
        self
    }

    /// Every node queues a full snapshot of `chan` to every peer, the
    /// resync the real transport runs on a reconnect, and the only way
    /// a `drop_pct` loss heals: delta exports can't reach back before
    /// the sender's watermark.
    pub fn sync(&mut self, chan: &str) -> Result<(), String> {
        if self.replay.is_none() {
            self.note(TapeEv::Sync {
                chan: chan.to_string(),
            });
        }
        let n = self.nodes.len();
        for src in 0..n {
            for dst in 0..n {
                if dst == src {
                    continue;
                }
                // announce → answer: ship only what `dst`'s copy lacks
                // (`export_since` on its oplog vv), the exchange net.ts
                // runs per sub, and what keeps a fat channel's resync
                // from cloning full state per delivery. A `dst` that
                // never opened the channel has no vv, full snapshot.
                let frame = match self.nodes[dst].chan_vv(chan) {
                    Some(vv) => self.nodes[src].chan_export_since(chan, &vv),
                    None => self.nodes[src].chan_snapshot(chan),
                };
                if let Some(frame) = frame {
                    let at = self.tick_n.saturating_add(self.policy.delay);
                    self.push_snap(src, dst, chan.to_string(), Rc::new(frame), at);
                }
            }
        }
        Ok(())
    }

    /// Whether `m` may be delivered this tick, partition and reboot
    /// gating. A blocked frame stays queued and retries next tick.
    fn deliverable(&self, m: &Msg) -> bool {
        if self.down[m.dst].is_some() {
            return false;
        }
        for p in &self.parts {
            if p.until < self.tick_n {
                continue;
            }
            let src_g = p.groups.iter().position(|g| g.contains(&m.src));
            let dst_g = p.groups.iter().position(|g| g.contains(&m.dst));
            if let (Some(a), Some(b)) = (src_g, dst_g) {
                if a != b {
                    return false;
                }
            }
        }
        true
    }

    pub fn node(&self, i: usize) -> &Game {
        &self.nodes[i]
    }

    pub fn node_mut(&mut self, i: usize) -> &mut Game {
        &mut self.nodes[i]
    }

    /// Node `i`'s draw list from its most recent step, what its screen
    /// showed at the run's last tick.
    pub fn prims(&self, i: usize) -> &[crate::DrawPrim] {
        &self.prims[i]
    }

    /// Distinct `(chan, op)` read sites observed so far, summed over
    /// nodes — the run's observation coverage. A sweep's `sig` says
    /// what the screen ended on; this says which observations the
    /// program made getting there (two runs, same screen, different
    /// reads = different executions worth keeping).
    pub fn read_site_count(&self) -> usize {
        self.read_sites.borrow().len()
    }

    /// Nothing left to deliver and nothing rebooting, the wire side of
    /// a fixpoint. (A node can still emit next tick on new input; this
    /// says the *delivery* machinery has drained.)
    pub fn quiet(&self) -> bool {
        self.queue.is_empty() && self.blocked.is_empty() && self.down.iter().all(|d| d.is_none())
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// One tick: deliver due frames to each node, then feed + step every
    /// node once, then harvest what they emitted into the queue.
    /// `inputs[i]` is node `i`'s `(input, events)` for the tick; an
    /// empty slice steps everyone idle.
    ///
    /// On a recording run every decision lands on the tape, each
    /// delivery in order, each input as fed, each emission with its
    /// `Seq`, closed by the `tick` marker. On a replay the due-scan
    /// still runs (it holds only `del`s parked by `deliverable`), but
    /// the harvest registers emissions for `del` lookup instead of
    /// queueing, delivery decisions come from the tape, not policy.
    ///
    /// The marker closes the tick rather than opening it, so events
    /// between two `tick` lines are that tick's boundary, `del`s and
    /// `in`s precede the step, and host fault calls made between ticks
    /// sit exactly where they happened.
    pub fn tick(&mut self, inputs: &[(Input, Vec<Ev>)]) -> Result<(), String> {
        self.tick_n = self.tick_n.saturating_add(1);
        let t = self.tick_n;

        // Deliver: frames due this tick that may actually cross, a
        // live partition or a rebooting node parks them in `blocked` to
        // retry next tick. The heap pops only what's due; `blocked`
        // rescans are O(held backlog), not O(everything in flight).
        // Oldest-due first: gated frames precede fresh pops, which
        // matches the order the old flat queue delivered in.
        let mut due: Vec<Msg> = Vec::new();
        let mut i = 0;
        while i < self.blocked.len() {
            if self.deliverable(&self.blocked[i]) {
                due.push(self.blocked.remove(i));
            } else {
                i += 1;
            }
        }
        while let Some(top) = self.queue.peek() {
            if top.at > t {
                break;
            }
            let m = self.queue.pop().unwrap().msg;
            if self.deliverable(&m) {
                due.push(m);
            } else {
                self.blocked.push(m);
            }
        }
        if self.policy.shuffle {
            // Fisher–Yates on the seeded stream.
            for i in (1..due.len()).rev() {
                let j = (self.rng.next() % (i as u64 + 1)) as usize;
                due.swap(i, j);
            }
        }
        // Batched feeds: every due msg to the same (dst, chan) lands in
        // one `chan_feed`, one `import_batch` (and one causal diff)
        // per pair, not per frame. `deliver` stays for the single-msg
        // replay path. Tape `del` lines keep dequeue order; within a
        // pair the frames keep it too. Cross-pair order is unobservable
        // (separate docs, all drained before any node steps).
        let mut feeds: Vec<(usize, String, Vec<Vec<u8>>)> = Vec::new();
        for m in due {
            if self.replay.is_none() {
                let (src, k, dst) = (m.src, m.seq, m.dst);
                self.note(match k {
                    Seq::Emit(k) => TapeEv::Del { src, k, dst },
                    Seq::Snap(k) => TapeEv::SDel { src, k, dst },
                });
            }
            // Held channels park instead of feeding, a matching program
            // read pulls the backlog mid-op.
            let mut holds = self.holds.borrow_mut();
            if let Some(h) = holds
                .iter_mut()
                .find(|h| h.dst == m.dst && h.chan == m.chan)
            {
                if h.msgs.len() >= MAX_IN_FLIGHT {
                    self.cap_dropped += 1;
                } else {
                    h.msgs.push(m);
                }
                continue;
            }
            drop(holds);
            match feeds
                .iter_mut()
                .find(|(d, c, _)| *d == m.dst && *c == m.chan)
            {
                Some((_, _, frames)) => frames.push((*m.frame).clone()),
                None => feeds.push((m.dst, m.chan, vec![(*m.frame).clone()])),
            }
        }
        for (dst, chan, frames) in feeds {
            self.nodes[dst].chan_feed(&chan, frames)?;
        }

        // Step each live node once, a crashed node sits out until its
        // `until` tick, a skewed one only on its own pace. `In` events
        // are staged first so `note` can take `&mut self` while
        // `nodes` is iterated.
        let ins: Vec<(usize, Input, Vec<Ev>)> = (0..self.nodes.len())
            .filter(|&i| self.down[i].map_or(true, |until| t >= until) && t % self.pace[i] == 0)
            .filter_map(|i| {
                inputs
                    .get(i)
                    .map(|(input, evs)| (i, input.clone(), evs.clone()))
            })
            .collect();
        for (node, input, evs) in ins {
            if self.replay.is_none() {
                self.note(TapeEv::In { node, input, evs });
            }
        }
        for (i, g) in self.nodes.iter_mut().enumerate() {
            if let Some(until) = self.down[i] {
                if t < until {
                    continue;
                }
                self.down[i] = None;
            }
            if t % self.pace[i] != 0 {
                continue;
            }
            let got = inputs.get(i);
            let (input, evs) = got
                .cloned()
                .unwrap_or_else(|| (Input::default(), Vec::new()));
            match g.feed_and_frame(input, evs) {
                Ok(drawn) => self.prims[i] = drawn,
                Err(e) => {
                    // The step ran and died, the tick still closes the
                    // boundary so the tape replays the raise, not just
                    // the ticks before it.
                    if self.replay.is_none() {
                        self.note(TapeEv::Tick);
                    }
                    return Err(e);
                }
            }
        }

        // Harvest: every frame a node emitted becomes `policy.dups + 1`
        // messages to each *other* node (the wire never echoes a node's
        // own frames back to it, same as the page pump). `drop_pct`
        // loses some outright; `delay_jitter` staggers the rest.
        let n = self.nodes.len();
        for src in 0..n {
            for (chan, frame) in self.nodes[src].chan_take()? {
                let k = self.emit_k[src];
                self.emit_k[src] += 1;
                // One allocation per emission, every dst/dup copy of
                // the wire frame shares the `Rc`; the bytes materialize
                // once per *delivery* batch, not per queue entry.
                let frame = Rc::new(frame);
                if let Some(rep) = self.replay.as_mut() {
                    rep.emits.insert((src, k), (chan, frame));
                    continue;
                }
                self.note(TapeEv::Emit {
                    src,
                    k,
                    chan: chan.clone(),
                });
                for dst in 0..n {
                    if dst == src {
                        continue;
                    }
                    if self.policy.drop_pct > 0
                        && self.rng.next() % 100 < self.policy.drop_pct as u64
                    {
                        continue;
                    }
                    for _ in 0..=self.policy.dups {
                        let jitter = if self.policy.delay_jitter > 0 {
                            self.rng.next() % self.policy.delay_jitter.saturating_add(1)
                        } else {
                            0
                        };
                        self.enqueue(Msg {
                            at: t.saturating_add(self.policy.delay).saturating_add(jitter),
                            src,
                            dst,
                            chan: chan.clone(),
                            frame: Rc::clone(&frame),
                            seq: Seq::Emit(k),
                        });
                    }
                }
            }
        }
        if self.replay.is_some() {
            self.flush_awaiting()?;
        }
        if self.replay.is_none() {
            self.note(TapeEv::Tick);
        }
        Ok(())
    }

    /// Replay-side delivery of one recorded `del`/`sdel`: fetch the
    /// frame this run produced under `seq` (the tape names *which*
    /// emission, not its bytes). Not produced yet, park it; produced
    /// but undeliverable (partition, down), queue it to retry like a
    /// live frame. [`flush_awaiting`] re-tries the parked set after
    /// each harvest.
    fn replay_del(&mut self, seq: Seq, src: usize, dst: usize) -> Result<(), String> {
        if dst >= self.nodes.len() || src >= self.nodes.len() {
            return Ok(()); // shrunk tape naming a node that never joined
        }
        let frame = {
            let rep = self.replay.as_ref().unwrap();
            match seq {
                Seq::Emit(k) => rep.emits.get(&(src, k)),
                Seq::Snap(k) => rep.snaps.get(&(src, k)),
            }
            .cloned()
        };
        let Some((chan, bytes)) = frame else {
            self.replay.as_mut().unwrap().awaiting.push((seq, src, dst));
            return Ok(());
        };
        let m = Msg {
            at: 0,
            src,
            dst,
            chan,
            frame: bytes,
            seq,
        };
        if self.deliverable(&m) {
            self.deliver(m)
        } else {
            self.enqueue(Msg {
                at: self.tick_n + 1,
                ..m
            });
            Ok(())
        }
    }

    /// After a replayed harvest: deliver every `del`/`sdel` whose frame
    /// just came into existence, the earliest legal moment. Refs that
    /// never materialize (the shrunk run never emitted them) stay
    /// parked and are simply absent from the replayed schedule.
    fn flush_awaiting(&mut self) -> Result<(), String> {
        let Some(rep) = self.replay.as_mut() else {
            return Ok(());
        };
        let awaiting = std::mem::take(&mut rep.awaiting);
        for (seq, src, dst) in awaiting {
            self.replay_del(seq, src, dst)?;
        }
        Ok(())
    }

    /// Idle-tick until nothing is in flight and a quiet tick emits
    /// nothing, the network has fully settled. Errors out after
    /// `max_ticks` (a program that speaks every tick never settles on
    /// its own; that's a program bug, not a scheduler one).
    pub fn settle(&mut self, max_ticks: u64) -> Result<(), String> {
        let max_ticks = max_ticks.min(MAX_SETTLE_TICKS);
        for _ in 0..max_ticks {
            let had_queued = !self.queue.is_empty() || !self.blocked.is_empty();
            self.tick(&[])?;
            if !had_queued && self.queue.is_empty() && self.blocked.is_empty() {
                return Ok(());
            }
        }
        Err(format!("sim did not settle in {max_ticks} ticks"))
    }

    /// Deliver in-flight frames for `ticks` without stepping any node,
    /// the "everyone paused" drain. A program that emits every tick
    /// (a pong seat-holder writes the ball each frame) never gives
    /// [`settle`](Sim::settle) a quiet tick; quiescing first makes
    /// `converged` observable: every wire frame lands, nobody appends.
    /// Steps restore afterwards, so the run can continue.
    pub fn quiesce(&mut self, ticks: u64) -> Result<(), String> {
        let saved = self.pace.clone();
        for p in self.pace.iter_mut() {
            *p = u64::MAX;
        }
        for _ in 0..ticks.min(MAX_SETTLE_TICKS) {
            self.tick(&[])?;
        }
        self.pace = saved;
        Ok(())
    }

    /// Checkpoint the whole sim: every node's `GameSnap` plus the
    /// wire state (the in-flight queue, parked holds, partitions,
    /// reboot timers) and the counters a replay's `del`/`sdel` refs
    /// resolve against (`emit_k`/`snap_k`, the queue seq, tick, rng).
    /// Restore lands back on a tape boundary: snaps are taken between
    /// events, so a prefix-restored run replays only its changed
    /// suffix, the fork-server analog the multi-node fuzzer needs.
    ///
    /// Fails when any node's `Game::snapshot` does (a live value that
    /// can't leave the heap), callers fall back to full replay.
    pub(crate) fn snapshot(&mut self) -> Result<SimSnap, String> {
        Ok(SimSnap {
            nodes: self
                .nodes
                .iter_mut()
                .map(|g| g.snapshot())
                .collect::<Result<_, _>>()?,
            queue: self.queue.clone(),
            qseq: self.qseq,
            blocked: self.blocked.clone(),
            holds: self
                .holds
                .borrow()
                .iter()
                .map(|h| HoldSnap {
                    dst: h.dst,
                    chan: h.chan.clone(),
                    msgs: h.msgs.clone(),
                    trivial: h.trivial,
                })
                .collect(),
            parts: self.parts.clone(),
            down: self.down.clone(),
            pace: self.pace.clone(),
            tick_n: self.tick_n,
            rng: self.rng.0,
            policy: self.policy,
            // append-only vecs: lengths rewind them exactly
            n_sources: self.sources.len(),
            n_labels: self.labels.len(),
            n_tape: self.tape.len(),
            n_nodes: self.nodes.len(),
            n0: self.n0,
            emit_k: self.emit_k.clone(),
            snap_k: self.snap_k.clone(),
            replay: self.replay.clone(),
            prims: self.prims.clone(),
            cap_dropped: self.cap_dropped,
            tape_dropped: self.tape_dropped,
            read_sites: self.read_sites.borrow().clone(),
        })
    }

    /// Write a [`SimSnap`] back, the inverse of [`snapshot`](Self::snapshot).
    /// Nodes snapshotted before a `crash`/late-`join` swap restore into
    /// the same program's fresh build (BodyIds index the compiled
    /// chunks, not the instance); anything still failing respawns and
    /// retries once.
    pub(crate) fn restore(&mut self, s: &SimSnap) -> Result<(), String> {
        self.nodes.truncate(s.n_nodes);
        for i in 0..s.nodes.len() {
            if self.nodes[i].restore(&s.nodes[i]).is_err() {
                let mut g = self.respawn(i)?;
                g.restore(&s.nodes[i])?;
                self.nodes[i] = g;
            }
        }
        self.queue = s.queue.clone();
        self.qseq = s.qseq;
        self.blocked = s.blocked.clone();
        // Holds live in an `Rc` shared with every node's read hook,
        // write through it, never swap the card. Non-trivial preds
        // come back `|_| true`: the same loss the tape format takes.
        *self.holds.borrow_mut() = s
            .holds
            .iter()
            .map(|h| Hold {
                dst: h.dst,
                chan: h.chan.clone(),
                msgs: h.msgs.clone(),
                trivial: h.trivial,
                pred: Box::new(|_| true),
            })
            .collect();
        self.parts = s.parts.clone();
        self.down = s.down.clone();
        self.pace = s.pace.clone();
        self.tick_n = s.tick_n;
        self.rng = Rng(s.rng);
        self.policy = s.policy;
        self.sources.truncate(s.n_sources);
        self.labels.truncate(s.n_labels);
        self.tape.truncate(s.n_tape);
        self.n0 = s.n0;
        self.emit_k = s.emit_k.clone();
        self.snap_k = s.snap_k.clone();
        self.replay = s.replay.clone();
        self.prims = s.prims.clone();
        self.cap_dropped = s.cap_dropped;
        self.tape_dropped = s.tape_dropped;
        *self.read_sites.borrow_mut() = s.read_sites.clone();
        Ok(())
    }

    /// The merged state of `chan` on every node. `None` where the
    /// channel was never opened.
    pub fn states(&self, chan: &str) -> Vec<Option<loro::LoroValue>> {
        self.nodes.iter().map(|g| g.chan_state(chan)).collect()
    }

    /// True when every node's `chan` state is identical, the CRDT
    /// convergence invariant. Nodes that never opened the channel all
    /// count as `None`; mixing open and unopened nodes is *not*
    /// converged.
    pub fn converged(&self, chan: &str) -> bool {
        let states = self.states(chan);
        states
            .first()
            .is_some_and(|s| states.iter().all(|x| x == s))
    }

    /// Run a tape: fresh nodes from `tape`'s pages (resolved through
    /// `resolve`, the same map `sim::new` uses), then every recorded
    /// event in order. No policy draws, no `delay`/`jitter`/`drop`/
    /// `dups`/`shuffle`, the tape's `del` lines are the delivery
    /// decisions, each carrying the bytes *this* run emitted under that
    /// `Seq`. `del`s naming an emission the replay never makes (a
    /// shrunk tape's dangling ref) park until it happens, else skip.
    ///
    /// The returned sim is live: its tape is the played tape plus
    /// whatever happens next, so `sim::tick` on it keeps recording.
    /// "what if the run continued" is just more calls.
    pub fn replay(
        tape: &Tape,
        mut resolve: impl FnMut(&str) -> Option<String>,
    ) -> Result<Sim, String> {
        let mut sim = Self::replay_init(tape, &mut resolve)?;
        let (_, _, err) = sim.replay_drive(&tape.evs, usize::MAX, &mut resolve)?;
        if let Some(e) = err {
            return Err(e);
        }
        Ok(sim)
    }

    /// The shared front half of [`Sim::replay`] / [`Sim::replay_upto`]:
    /// resolve every initial page, build the nodes, and load the tape
    /// for replay mode.
    fn replay_init(
        tape: &Tape,
        resolve: &mut impl FnMut(&str) -> Option<String>,
    ) -> Result<Sim, String> {
        let mut srcs = Vec::with_capacity(tape.pages.len());
        for p in &tape.pages {
            let Some(src) = resolve(p) else {
                return Err(format!("tape: can't resolve page `{p}`"));
            };
            srcs.push(src);
        }
        let mut sim = Self::mixed(
            &srcs.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
            tape.seed,
        )?;
        sim.labels = tape.pages.clone();
        sim.tape = tape.evs.clone();
        sim.replay = Some(Replay {
            emits: std::collections::HashMap::new(),
            snaps: std::collections::HashMap::new(),
            awaiting: Vec::new(),
            inputs: std::collections::HashMap::new(),
        });
        Ok(sim)
    }

    /// Drive the recorded events until they run out or `upto` `Tick`s
    /// have stepped. Returns the ticks applied and the run's raise if
    /// one ended it, a mid-tape fault leaves the sim holding the last
    /// drawn frame, which is exactly what the scrub pins red. Tape
    /// *structure* errors (an unresolvable `join` page, a bad release)
    /// still return `Err`.
    fn replay_drive(
        &mut self,
        evs: &[TapeEv],
        upto: usize,
        resolve: &mut impl FnMut(&str) -> Option<String>,
    ) -> Result<(usize, usize, Option<String>), String> {
        let mut ticks = 0usize;
        let mut at = 0usize;
        for ev in evs {
            let is_tick = matches!(ev, TapeEv::Tick);
            if is_tick && ticks >= upto {
                break;
            }
            match self.replay_ev(ev, resolve) {
                Ok(()) => {}
                Err(e) if is_tick => {
                    self.replay = None;
                    return Ok((ticks, at, Some(e)));
                }
                Err(e) => return Err(e),
            }
            at += 1;
            if is_tick {
                ticks += 1;
            }
        }
        if at == evs.len() {
            // A trailing `in` with no `tick`, the recording stopped
            // mid-boundary; drop the inputs rather than step past the
            // tape. Stopping at `upto` keeps `replay` (and its pending
            // inputs) so a [`Scrubber`] can resume the drive exactly.
            self.replay = None;
        }
        Ok((ticks, at, None))
    }

    /// Scrub position: replay a tape through `upto` ticks and report
    /// every node's last-drawn frame. One-shot callers use this;
    /// interactive scrubbing goes through [`Scrubber`] so a drag
    /// forward resumes the drive instead of replaying from zero.
    pub fn replay_upto(
        tape: &Tape,
        upto: usize,
        mut resolve: impl FnMut(&str) -> Option<String>,
    ) -> Result<ScrubShot, String> {
        Scrubber::new(tape.clone(), &mut resolve)?.at(upto, &mut resolve)
    }

    /// Apply one recorded event in replay. `Emit`/`Snap` lines are
    /// narration for the human reader, the replay's own harvest
    /// regenerates them.
    pub(crate) fn replay_ev(
        &mut self,
        ev: &TapeEv,
        resolve: &mut impl FnMut(&str) -> Option<String>,
    ) -> Result<(), String> {
        match ev {
            TapeEv::Tick => {
                let inputs = {
                    let rep = self.replay.as_mut().unwrap();
                    let map = std::mem::take(&mut rep.inputs);
                    let n = map.keys().max().map(|m| m + 1).unwrap_or(0);
                    let mut v = vec![(Input::default(), Vec::new()); n];
                    for (i, x) in map {
                        v[i] = x;
                    }
                    v
                };
                self.tick(&inputs)
            }
            TapeEv::In { node, input, evs } => {
                if *node < self.nodes.len() {
                    let rep = self.replay.as_mut().unwrap();
                    rep.inputs
                        .entry(*node)
                        .and_modify(|(i2, e2)| {
                            for k in &input.held {
                                if !i2.held.contains(k) {
                                    i2.held.push(k.clone());
                                }
                            }
                            let held = std::mem::take(&mut i2.held);
                            *i2 = input.clone();
                            i2.held = held;
                            e2.extend(evs.iter().cloned());
                        })
                        .or_insert_with(|| (input.clone(), evs.clone()));
                }
                Ok(())
            }
            TapeEv::Del { src, k, dst } => self.replay_del(Seq::Emit(*k), *src, *dst),
            TapeEv::SDel { src, k, dst } => self.replay_del(Seq::Snap(*k), *src, *dst),
            TapeEv::Emit { .. } | TapeEv::Snap { .. } => Ok(()),
            TapeEv::Part { groups, lasting } => {
                let gs: Vec<&[usize]> = groups.iter().map(|g| g.as_slice()).collect();
                self.partition(&gs, *lasting);
                Ok(())
            }
            TapeEv::Crash { node, down, seed } => {
                if *node >= self.nodes.len() {
                    return Ok(());
                }
                self.crash_seeded(*node, *down, *seed)
            }
            TapeEv::Join { page } => {
                let Some(src) = resolve(page) else {
                    return Err(format!("tape: can't resolve join page `{page}`"));
                };
                self.join_named(&src, page).map(|_| ())
            }
            TapeEv::Skew { node, every } => {
                if *node < self.nodes.len() {
                    self.skew(*node, *every);
                }
                Ok(())
            }
            TapeEv::Sync { chan } => self.sync(chan),
            TapeEv::Hold { dst, chan } => {
                if *dst < self.nodes.len() {
                    self.hold(*dst, chan);
                }
                Ok(())
            }
            TapeEv::Release { dst, chan } => {
                if *dst < self.nodes.len() {
                    self.release(*dst, chan)?;
                }
                Ok(())
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Sweep. The `sim` card's engine. Fuzz `source` across a seed range with
// a seeded input driver, one [`Sim`] node per run (the wire is empty but
// the tape, seeding and stepper are the real multi-node machinery). Each
// seed reports how long it lived, how it ended, and what the screen
// looked like; a clean run whose frame the host already showed comes
// back as a stub, so a steady-state grid costs almost nothing per seed.
// ---------------------------------------------------------------------------

/// The keys a sweep's input driver toggles when the spec doesn't name
/// its own. The alphabet `use game` programs overwhelmingly read.
pub(crate) const SWEEP_KEYS: &[&str] = &[
    "arrowup",
    "arrowdown",
    "arrowleft",
    "arrowright",
    "w",
    "a",
    "s",
    "d",
    " ",
];

/// One chunk of a sweep. The caller runs `from .. from + count` and
/// asks again; chunking keeps a worker under its op deadline and lets
/// results stream while the page is being typed.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct SweepSpec {
    /// First seed of the chunk.
    pub from: u64,
    /// Seeds this chunk runs.
    pub count: u64,
    /// Frame budget per run, a run that never ends reports `finished:
    /// false` at this horizon.
    pub ticks: u64,
    /// Nodes per run, each is the same page, fuzzed independently, so
    /// the wire between them (deliveries, partitions, crashes) is real.
    /// 0 means 1.
    #[serde(default)]
    pub nodes: u64,
    /// Held-key alphabet; empty → [`SWEEP_KEYS`].
    #[serde(default)]
    pub keys: Vec<String>,
    /// Frame signatures the host already displayed, a clean run
    /// landing on one reports a stub (`detail: None`), which keeps
    /// long sweeps cheap to serialize.
    #[serde(default)]
    pub seen: Vec<u64>,
    /// `slim` runs keep `prims` only, `frames`/`tape` recompute
    /// identically from the seed (`from: seed, count: 1`, `slim` off)
    /// when the host inspects one, so a gallery doesn't hoard the
    /// input log of every run it drew.
    #[serde(default)]
    pub slim: bool,
    /// The wire's weather for multi-node runs — delay/jitter/dups/
    /// drop/shuffle, applied to every run's `Sim`. All draws come from
    /// the run seed, so the link conditions are part of what a seed
    /// names. `Default` is the lab link: next tick, once, in order.
    #[serde(default)]
    pub policy: Policy,
    /// Early-retire horizon: a run this many consecutive ticks with an
    /// unchanged screen and nothing in flight (queues drained, no
    /// reboots pending) reports `settled` and stops. `0` (default)
    /// keeps the old always-run-the-budget behavior. Protocol hunts,
    /// sims that reach a fixpoint, get most of their tick budget back.
    #[serde(default)]
    pub stable: u64,
}

/// One seed's outcome.
#[derive(Debug)]
pub struct SweepRun {
    pub seed: u64,
    /// Frames the run lived.
    pub ticks: u64,
    /// The program ran out or faulted, either ends the run.
    pub finished: bool,
    /// A runtime fault's text, the failure the grid pins red.
    pub error: Option<String>,
    /// Last-frame signature, the dedupe key for "already shown".
    pub sig: u64,
    /// Distinct `(chan, op)` read sites the run's nodes observed,
    /// coverage, for ranking/"did it even touch the channel" checks.
    pub reads: u32,
    /// Retired early because the sim went quiet: nothing in flight,
    /// no reboot timers, and the screen identical for `spec.stable`
    /// ticks. A heuristic stop (a settled-looking program can still
    /// react to later fuzzed input) so it only fires when the spec
    /// asks for it.
    pub settled: bool,
    /// `Some` for runs worth a tile (novel frame, fault, early exit);
    /// `None` stubs a clean repeat of a `seen` signature.
    pub detail: Option<SweepDetail>,
}

/// What the host needs to draw and replay a kept run.
#[derive(Debug)]
pub struct SweepDetail {
    /// Each node's draw list at the run's last tick, the scrub tiles'
    /// final frame and the seed strip's thumbnail (`prims[0]`).
    pub prims: Vec<Vec<crate::DrawPrim>>,
    /// Node 0's per-tick `(input, evs)` as `gameFrame` input JSON,
    /// feeds a live session or a `// tape` card unchanged. Other
    /// nodes' inputs live in the tape's `in` lines.
    pub frames: Vec<String>,
    /// The run's tape, shrinkable, `sim::replay`-able.
    pub tape: Vec<String>,
}

/// One tick of fuzzed input. Each alphabet key toggles on a seeded draw
/// (a held key releases ~8× more readily than a free key presses, so
/// holds last a handful of frames); the pointer wanders a bounded walk
/// and clicks rarely. `held` diffs become the tick's key events. A
/// program reading `input().held` or `events()` sees either channel.
pub(crate) fn fuzz_input(
    rng: &mut Rng,
    held: &mut Vec<Key>,
    mouse: &mut (f64, f64, bool),
    keys: &[Key],
) -> (Input, Vec<Ev>) {
    let mut evs = Vec::new();
    for k in keys {
        let r = rng.next() % 64;
        if held.iter().any(|h| h == k) {
            if r < 5 {
                held.retain(|h| h != k);
                evs.push(Ev::KeyUp {
                    key: k.clone(),
                    player: 0,
                });
            }
        } else if r == 0 {
            held.push(k.clone());
            evs.push(Ev::KeyDown {
                key: k.clone(),
                player: 0,
            });
        }
    }
    // The pointer drifts a bounded walk over the display's rough span
    // and taps occasionally, pointer games get coverage too.
    if rng.next() % 4 == 0 {
        mouse.0 = (mouse.0 + (rng.next() % 49) as f64 - 24.0).clamp(0.0, 640.0);
        mouse.1 = (mouse.1 + (rng.next() % 49) as f64 - 24.0).clamp(0.0, 400.0);
        evs.push(Ev::MouseMove {
            x: mouse.0,
            y: mouse.1,
            player: 0,
        });
    }
    if rng.next() % 48 == 0 {
        mouse.2 = !mouse.2;
        evs.push(if mouse.2 {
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
    (
        Input {
            held: held.clone(),
            mouse_x: mouse.0,
            mouse_y: mouse.1,
            mouse_down: mouse.2,
            dt: 1.0 / 60.0,
            ..Default::default()
        },
        evs,
    )
}

/// Hash of a draw list. The grid's "have we shown this screen" key.
/// Serializes straight into the hasher (no JSON string materializes).
pub(crate) fn sig_of(prims: &[crate::DrawPrim]) -> u64 {
    use std::hash::Hasher;
    struct Sink<'a>(&'a mut std::collections::hash_map::DefaultHasher);
    impl std::io::Write for Sink<'_> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.write(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let _ = serde_json::to_writer(Sink(&mut h), prims);
    h.finish()
}

/// Run `spec`'s seed chunk against `source`. A compile fault fails the
/// whole call. The card shows it once instead of N dead tiles.
pub fn sweep(
    source: &str,
    spec: &SweepSpec,
    env: Option<&GameEnv>,
) -> Result<Vec<SweepRun>, String> {
    let parts = Rc::new(Game::compile_parts(source)?);
    sweep_prebuilt(&parts, spec, env)
}

/// `sweep` with the program already compiled. A host running many
/// chunks of the same source keeps the parts and skips the front end
/// on every chunk after the first.
pub fn sweep_prebuilt(
    parts: &Rc<crate::game::Parts>,
    spec: &SweepSpec,
    env: Option<&GameEnv>,
) -> Result<Vec<SweepRun>, String> {
    let keys: Vec<Key> = if spec.keys.is_empty() {
        SWEEP_KEYS.iter().map(|s| Key::from_dom(s)).collect()
    } else {
        // a hostile spec can name a million keys, every fuzz tick
        // scans them per node. Cap the alphabet; extras don't fuzz
        // anything a shorter alphabet couldn't.
        spec.keys.iter().take(64).map(|s| Key::from_dom(s)).collect()
    };
    let nodes = (spec.nodes.max(1) as usize).min(MAX_SIM_NODES);
    let count = spec.count.min(MAX_SWEEP_SEEDS);
    let ticks = spec.ticks.min(MAX_SWEEP_TICKS);
    let mut runs = Vec::with_capacity(count as usize);
    // Tape `page` lines name the page, not the source text, replay
    // re-resolves it, so a taped run follows whatever the code is *now*.
    let label = env.map(|e| e.page.clone()).unwrap_or_else(|| "?".into());
    // Every seed instantiates fresh VMs from the shared parts, the
    // front end ran once, back at `sweep`/`sweep_prebuilt` entry.
    let node_parts: Vec<_> = (0..nodes).map(|_| parts.clone()).collect();
    let node_labels: Vec<String> = vec![label.clone(); nodes];
    // `seen` can be a sweep-long gallery of sigs, hash it once
    // rather than linear-scanning per run.
    let seen: std::collections::HashSet<u64> = spec.seen.iter().copied().collect();
    for seed in spec.from..spec.from.saturating_add(count) {
        let mut sim = Sim::mixed_prebuilt(&node_parts, &node_labels, seed)?.policy(spec.policy);
        if let Some(env) = env {
            for i in 0..nodes {
                sim.node_mut(i).set_env(env.clone());
            }
        }
        // The input driver owns a stream keyed off the run seed,
        // re-deriving inputs under a different policy keeps the tape
        // honest either way, but separate streams keep runs comparable.
        // Per-node held/mouse state; the draw order across nodes is the
        // schedule, so every run's node fuzzing is identical.
        let mut rng = Rng(seed ^ 0x2545_F491_4F6C_DD1D);
        let mut held: Vec<Vec<Key>> = vec![Vec::new(); nodes];
        let mut mice = vec![(320.0, 240.0, false); nodes];
        let mut frames = Vec::new();
        let mut error = None;
        let mut settled = false;
        let mut t = 0;
        // Settle tracking, `prev` diffs the screen tick-over-tick
        // (PartialEq on prims, no hashing); `streak` counts consecutive
        // quiet-and-unchanged ticks. Only live when the spec asks.
        let mut prev: Vec<Vec<crate::DrawPrim>> = Vec::new();
        let mut streak = 0u64;
        while t < ticks && !(0..nodes).all(|i| sim.node(i).finished) {
            let mut inputs = Vec::with_capacity(nodes);
            for i in 0..nodes {
                let (input, evs) = fuzz_input(&mut rng, &mut held[i], &mut mice[i], &keys);
                if i == 0 && !spec.slim {
                    frames.push(input_to_json(&input, &evs).to_string());
                }
                inputs.push((input, evs));
            }
            if let Err(e) = sim.tick(&inputs) {
                error = Some(e);
                break;
            }
            t += 1;
            if spec.stable > 0 {
                let still = sim.quiet()
                    && !prev.is_empty()
                    && (0..nodes).all(|i| sim.prims(i) == prev[i].as_slice());
                streak = if still { streak + 1 } else { 0 };
                if streak >= spec.stable {
                    settled = true;
                    break;
                }
                // keep the latest frame for next tick's diff,
                // extend into cleared Vecs so capacity is reused
                if prev.len() != nodes {
                    prev = (0..nodes).map(|i| sim.prims(i).to_vec()).collect();
                } else {
                    for i in 0..nodes {
                        prev[i].clear();
                        prev[i].extend_from_slice(sim.prims(i));
                    }
                }
            }
        }
        // The signature hashes every node's last frame, two runs that
        // agree on node 0's screen but not node 1's aren't the same
        // end-state.
        let all: Vec<crate::DrawPrim> = (0..nodes)
            .flat_map(|i| sim.prims(i).iter().cloned())
            .collect();
        let sig = sig_of(&all);
        let finished = (0..nodes).all(|i| sim.node(i).finished);
        let dup = error.is_none() && seen.contains(&sig);
        runs.push(SweepRun {
            seed,
            ticks: t,
            finished,
            error,
            sig,
            reads: sim.read_site_count() as u32,
            settled,
            detail: if dup {
                None
            } else {
                Some(SweepDetail {
                    prims: (0..nodes).map(|i| sim.prims(i).to_vec()).collect(),
                    frames,
                    tape: if spec.slim {
                        Vec::new()
                    } else {
                        sim.tape().to_lines()
                    },
                })
            },
        });
    }
    Ok(runs)
}

/// An incremental scrub session over one tape. Resuming a paused drive
/// steps the same `Sim` with the same events (bit-identical to
/// replaying from zero) so a slider dragging right costs only the
/// ticks it crosses. A target behind the position can't resume (a
/// `Sim` can't rewind): it replays fresh unless a shot at that tick
/// was already rendered, which the `shots` map serves. Scrubbing is
/// local back-and-forth around a point of interest, so repeat visits
/// are the common backward case.
pub struct Scrubber {
    sim: Sim,
    tape: Tape,
    /// Ticks applied so far, the shot's position.
    ticks: usize,
    /// Next event to consume, the drive's resume cursor.
    ev_at: usize,
    /// The run's raise once reached; the end state is final for every
    /// later position.
    error: Option<String>,
    /// Rendered shots by tick, LRU-bounded, repeat positions skip the
    /// drive entirely.
    shots: HashMap<usize, ScrubShot>,
    /// `shots` keys by recency, front is the eviction candidate.
    lru: VecDeque<usize>,
}

/// Rendered-shot cache bound. A frame's prims are small and a slider
/// revisits a narrow window, so a modest cap covers the scrub pattern.
const SCRUB_SHOT_CAP: usize = 48;

impl Scrubber {
    pub fn new(
        tape: Tape,
        resolve: &mut impl FnMut(&str) -> Option<String>,
    ) -> Result<Scrubber, String> {
        let sim = Sim::replay_init(&tape, resolve)?;
        Ok(Scrubber {
            sim,
            tape,
            ticks: 0,
            ev_at: 0,
            error: None,
            shots: HashMap::new(),
            lru: VecDeque::new(),
        })
    }

    /// True while the drive itself can serve `upto`, that is, at or
    /// ahead of the current position. `at` additionally serves cached
    /// shots and replays fresh for the rest, so callers needn't check.
    pub fn covers(&self, upto: usize) -> bool {
        upto >= self.ticks
    }

    /// The shot at `upto` ticks: a cached shot if this position was
    /// rendered before; else resumes the drive when the target is
    /// ahead and the run can still step; else rewinds by replaying
    /// fresh. Reports the end state once the run is terminal (faulted
    /// or tape exhausted).
    pub fn at(
        &mut self,
        upto: usize,
        resolve: &mut impl FnMut(&str) -> Option<String>,
    ) -> Result<ScrubShot, String> {
        if let Some(shot) = self.shots.get(&upto) {
            let shot = shot.clone();
            self.touch(upto);
            return Ok(shot);
        }
        if !self.covers(upto) {
            self.sim = Sim::replay_init(&self.tape, resolve)?;
            self.ticks = 0;
            self.ev_at = 0;
            self.error = None;
        }
        if upto > self.ticks && self.error.is_none() && self.ev_at < self.tape.evs.len() {
            let (ticks, used, err) =
                self.sim
                    .replay_drive(&self.tape.evs[self.ev_at..], upto - self.ticks, resolve)?;
            self.ticks += ticks;
            self.ev_at += used;
            self.error = err;
        }
        let shot = ScrubShot {
            nodes: self.sim.len(),
            labels: self.sim.labels.clone(),
            tick: self.ticks,
            error: self.error.clone(),
            prims: (0..self.sim.len())
                .map(|i| self.sim.prims(i).to_vec())
                .collect(),
        };
        self.remember(upto, shot.clone());
        Ok(shot)
    }

    /// Bump `upto` to most-recent, a hit keeps its slot.
    fn touch(&mut self, upto: usize) {
        if let Some(i) = self.lru.iter().position(|&t| t == upto) {
            self.lru.remove(i);
        }
        self.lru.push_back(upto);
    }

    /// Cache `shot` under the requested tick, evicting the coldest.
    fn remember(&mut self, upto: usize, shot: ScrubShot) {
        if self.shots.contains_key(&upto) {
            self.touch(upto);
            return;
        }
        while self.shots.len() >= SCRUB_SHOT_CAP {
            let Some(old) = self.lru.pop_front() else {
                break;
            };
            self.shots.remove(&old);
        }
        self.lru.push_back(upto);
        self.shots.insert(upto, shot);
    }
}

/// A scrub position's render — every node's last-drawn frame at that
/// tick of the tape.
#[derive(Debug, Clone)]
pub struct ScrubShot {
    /// Live nodes at the position (a `join` mid-tape grows it).
    pub nodes: usize,
    /// Node labels, the page each runs, for the tiles' captions.
    pub labels: Vec<String>,
    /// Ticks actually applied, a tape shorter than `upto` clamps here.
    pub tick: usize,
    /// The run's raise if it ended at or before the position, the red
    /// pin's caption.
    pub error: Option<String>,
    /// Per node, its draw list at `tick`.
    pub prims: Vec<Vec<crate::DrawPrim>>,
}

/// One greedy pass of line deletion over `lines`: try dropping every
/// event, keep the drop while `goal` still reproduces. The header
/// (`sim`/`page`) always stays. A tape with no pages replays nothing.
///
/// `goal`:
/// - `"error"` (or anything else): the replay must still raise,
///   shrinking chases the runtime fault the sweep pinned.
/// - `"exit"`: replay raises *or* every node finished. Shrinking an
///   early-exit run keeps it exiting early.
/// - `"err:<s>"`: the raise's text must still contain `s`.
///
/// `resolve` names pages → source (see [`Sim::replay`]); `Error` when
/// the tape doesn't satisfy `goal` in the first place. Shrinking has
/// nothing to preserve.
pub fn shrink_tape(
    lines: &[String],
    goal: &str,
    mut resolve: impl FnMut(&str) -> Option<String>,
) -> Result<Vec<String>, String> {
    let tape = Tape::from_lines(lines)?;
    let mut holds = |evs: &[TapeEv]| -> bool {
        let t = Tape {
            seed: tape.seed,
            pages: tape.pages.clone(),
            evs: evs.to_vec(),
        };
        match goal.strip_prefix("err:") {
            Some(s) => matches!(Sim::replay(&t, &mut resolve), Err(e) if e.contains(s)),
            None if goal == "exit" => match Sim::replay(&t, &mut resolve) {
                Err(_) => true,
                Ok(sim) => sim.node(0).finished,
            },
            _ => Sim::replay(&t, &mut resolve).is_err(),
        }
    };
    if !holds(&tape.evs) {
        return Err("shrink: the tape doesn't satisfy the goal — nothing to preserve".into());
    }
    // Greedy single pass: deleting a `tick` merges boundaries (deliver
    // earlier); deleting an `in`/`del`/fault drops that move. `emit`/
    // `snap` narration always deletes free, refs resolve against the
    // replay's own harvest.
    let mut keep = tape.evs.clone();
    let mut i = 0;
    while i < keep.len() {
        let mut trial = keep.clone();
        trial.remove(i);
        if holds(&trial) {
            keep = trial;
        } else {
            i += 1;
        }
    }
    Ok(Tape { evs: keep, ..tape }.to_lines())
}

// ---------------------------------------------------------------------------
// `use sim`. The harness, driven from inside a page's `check` lines.
//
// Sims live in the per-VM [`SimHost`] fixture keyed by int handles, no
// `Game`/`Sim` ever crosses a VM boundary as a Mimas value. Invariants read
// `chan` doc state (`sim::states`, `sim::converged`); inputs go in as plain
// dicts (`sim::tick_inputs`). `sim::seeds` is signature-only here. Its prop
// closure runs in generated bytecode (`api::Intrinsic::SimSeeds`) because a
// native can't re-enter the VM it's called from.
// ---------------------------------------------------------------------------

/// Per-VM home for live sims, `sim::new` hands out `sims` indexes as
/// handles. Assembles itself on first use, per the `fixtures` rules.
#[derive(Default)]
pub struct SimHost {
    sims: RefCell<Vec<Option<Sim>>>,
    /// `sim::new("page")` resolves names through the host's workspace,
    /// eval installs the lookup on the compiled vm; unset → `new` errors.
    resolve: RefCell<Option<Rc<dyn Fn(&str) -> Option<String>>>>,
    /// Effect grant peer pages are held to: `sim::new`/`mixed`/`replay`
    /// refuse a page whose inferred top-level `Fx` escapes it. `None` is
    /// ungated, hosts that compiled everything they run see no change.
    grant: Cell<Option<shared::Fx>>,
}

impl SimHost {
    /// Wire the host's page-name → source lookup into a compiled vm,
    /// `sim::new("pong-mp")` and `use "x"` inside the resolved source both
    /// consult it.
    pub fn set_resolver(vm: &lina::Vm, f: Rc<dyn Fn(&str) -> Option<String>>) {
        *vm.fixture::<Self>().resolve.borrow_mut() = Some(f);
    }

    /// Wire the host's effect grant, every page `sim::new` resolves gets
    /// audited and refused when its footprint escapes `allowed`. Set it to
    /// the same `Fx` the program itself compiled under (see
    /// `fx::compile_gated`): peer code then can only do what the host
    /// already permits the page that called it.
    pub fn set_grant(vm: &lina::Vm, allowed: shared::Fx) {
        vm.fixture::<Self>().grant.set(Some(allowed));
    }
}

mod sim_nat {
    use super::*;
    use crate::game::input_from_json;
    use lina::native;
    use lina::vm::{api::Api, Ctx, RtErr, RtResult, Val};
    use shared::{FnHeader, FnParam, Ty};

    fn with<R>(ctx: Ctx, h: i64, f: impl FnOnce(&mut Sim) -> RtResult<R>) -> RtResult<R> {
        let host = ctx.fixture::<SimHost>();
        let mut sims = host.sims.borrow_mut();
        let Some(sim) = sims.get_mut(h as usize).and_then(Option::as_mut) else {
            return Err(RtErr::Custom(format!("sim: no live sim at handle {h}")));
        };
        // the nodes' frames are ops the caller's dispatch loop never sees:
        // charge them to the caller, so a `sim::settle` in a loop still
        // ends at the caller's op budget
        let before = sim.ops_spent();
        let out = f(sim);
        ctx.charge_ops(sim.ops_spent().saturating_sub(before));
        out
    }

    /// Mimas data → the `gameFrameAt` JSON shape `input_from_json` reads.
    /// Handles are inputs, not data, a closure in a dict is a bug in the
    /// calling script. Recursion and total nodes are capped: a deeply
    /// nested (or just vast) input would otherwise blow the native
    /// stack or marshal forever, both invisible to the op budget.
    fn val_to_json(v: Val) -> RtResult<serde_json::Value> {
        fn go(v: &Val, depth: usize, budget: &mut usize) -> RtResult<serde_json::Value> {
            *budget = budget.saturating_sub(1);
            if *budget == 0 {
                return Err(RtErr::InvalidArgument(format!(
                    "sim input has more than {MAX_JSON_NODES} nodes"
                )));
            }
            if depth > 64 {
                return Err(RtErr::InvalidArgument(
                    "sim input nested deeper than 64".into(),
                ));
            }
            Ok(match v {
                Val::Null => serde_json::Value::Null,
                Val::Bool(b) => (*b).into(),
                Val::Int(i) => (*i).into(),
                Val::Float(f) => (*f).into(),
                Val::Str(s) => s.as_str().into(),
                _ if v.is_seq() => serde_json::Value::Array(
                    (0..v.seq_len().unwrap_or(0))
                        .filter_map(|i| v.seq_get(i))
                        .map(|v| go(&v, depth + 1, budget))
                        .collect::<RtResult<Vec<_>>>()?,
                ),
                Val::Dict(d) => serde_json::Value::Object(
                    d.0.borrow()
                        .iter()
                        .map(|(&k, v)| match k {
                            Val::Str(k) => Ok((k.as_str().to_string(), go(v, depth + 1, budget)?)),
                            _ => Err(RtErr::InvalidArgument(
                                "sim input dicts take string keys, as JSON objects do".into(),
                            )),
                        })
                        .collect::<RtResult<serde_json::Map<String, serde_json::Value>>>()?,
                ),
                other => {
                    return Err(RtErr::InvalidArgument(format!(
                        "sim input dicts take data, not {other:?}"
                    )));
                }
            })
        }
        let mut budget = MAX_JSON_NODES;
        go(&v, 0, &mut budget)
    }

    fn resolve_page(ctx: Ctx, page: &str) -> RtResult<String> {
        let host = ctx.fixture::<SimHost>();
        let resolve = host.resolve.borrow().clone().ok_or_else(|| {
            RtErr::Custom("sim::new needs a page resolver — the host didn't install one".into())
        })?;
        let Some(src) = resolve(page) else {
            return Err(RtErr::Custom(format!("sim::new: no page `{page}`")));
        };
        // splice_marked emits the same bytes splice_includes would, plus the
        // byte ranges a per-page audit attributes `Fx` segments back onto
        let (src, ranges) =
            crate::fx::splice_marked(page, &src, |inc| resolve(inc)).map_err(|missing| {
                RtErr::Custom(format!("sim::new `{page}` misses includes {missing:?}"))
            })?;
        // A grant means peer code is gated: audit the spliced program and
        // refuse before a Vm ever instantiates it. The verdict names the
        // include that carries the effect, not the importer.
        if let Some(allowed) = host.grant.get() {
            let audit = crate::fx::audit_source(page, &src, &ranges).map_err(RtErr::Custom)?;
            let bad = audit.violations(allowed);
            if !bad.is_empty() {
                let needs = bad
                    .iter()
                    .map(|(name, fx)| format!("`{name}` needs {fx}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(RtErr::Custom(format!(
                    "sim::new `{page}` refused: {needs} — beyond the granted {allowed}"
                )));
            }
        }
        Ok(src)
    }

    fn register(ctx: Ctx, sim: Sim) -> RtResult<i64> {
        // the nodes' top-level runs, made before the handle existed
        ctx.charge_ops(sim.ops_spent());
        let host = ctx.fixture::<SimHost>();
        let mut sims = host.sims.borrow_mut();
        if sims.iter().filter(|s| s.is_some()).count() >= MAX_SIMS {
            return Err(RtErr::Custom(format!("sim: {MAX_SIMS} live sims max")));
        }
        sims.push(Some(sim));
        Ok(sims.len() as i64 - 1)
    }

    /// `sim::new("page", nodes, seed)`, every node runs `page`'s source.
    #[native]
    #[effects(doc, net, rng, io, time)]
    fn new<'gc>(ctx: Ctx<'gc>, page: &str, nodes: i64, seed: i64) -> RtResult<i64> {
        let src = resolve_page(ctx, page)?;
        let n = nodes.max(1) as usize;
        let mut sim = Sim::new(&src, n, seed as u64).map_err(RtErr::Custom)?;
        sim.set_labels(&vec![page.to_string(); n]);
        register(ctx, sim)
    }

    /// `sim::mixed(["host-page", "guest-page"], seed)`, per-node programs.
    #[native]
    #[effects(doc, net, rng, io, time)]
    fn mixed<'gc>(ctx: Ctx<'gc>, pages: Vec<String>, seed: i64) -> RtResult<i64> {
        if pages.len() > MAX_SIM_NODES {
            return Err(RtErr::Custom(format!("sim: {MAX_SIM_NODES} nodes max")));
        }
        let srcs = pages
            .iter()
            .map(|p| resolve_page(ctx, p))
            .collect::<RtResult<Vec<_>>>()?;
        let mut sim = Sim::mixed(
            &srcs.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
            seed as u64,
        )
        .map_err(RtErr::Custom)?;
        sim.set_labels(&pages);
        register(ctx, sim)
    }

    /// `sim::policy(s, delay, jitter, dups, drop, shuffle)`, frame delay in
    /// ticks, seeded jitter range, extra copies per frame, drop percent,
    /// per-tick reorder. Position order is `Policy`'s field order.
    #[native]
    #[effects(doc)]
    #[allow(clippy::too_many_arguments)]
    fn policy<'gc>(
        ctx: Ctx<'gc>,
        s: i64,
        delay: i64,
        jitter: i64,
        dups: i64,
        drop: i64,
        shuffle: bool,
    ) -> RtResult<()> {
        with(ctx, s, |sim| {
            sim.policy = Policy {
                delay: delay.max(0) as u64,
                delay_jitter: jitter.max(0) as u64,
                dups: dups.max(0) as u8,
                shuffle,
                drop_pct: drop.clamp(0, 100) as u8,
            };
            Ok(())
        })
    }

    /// `sim::tick(s)`, one idle tick on every node.
    #[native]
    #[effects(doc, net, rng, io, time)]
    fn tick<'gc>(ctx: Ctx<'gc>, s: i64) -> RtResult<()> {
        with(ctx, s, |sim| sim.tick(&[]).map_err(RtErr::Custom))
    }

    /// `sim::tick_inputs(s, [{held, mouseX, mouseY, mouseDown, dt,
    /// events}, ..])` — one dict per node in the `gameFrameAt` shape;
    /// an empty array ticks everyone idle.
    #[native]
    #[effects(doc, net, rng, io, time)]
    fn tick_inputs<'gc>(ctx: Ctx<'gc>, s: i64, inputs: lina::vm::Array<'gc>) -> RtResult<()> {
        let mut frames = Vec::new();
        for &v in inputs.0.borrow().iter() {
            frames.push(input_from_json(&val_to_json(v)?));
        }
        with(ctx, s, |sim| sim.tick(&frames).map_err(RtErr::Custom))
    }

    /// `sim::settle(s, max_ticks)`, idle-tick until the network drains.
    #[native]
    #[effects(doc, net, rng, io, time)]
    fn settle<'gc>(ctx: Ctx<'gc>, s: i64, max_ticks: i64) -> RtResult<()> {
        with(ctx, s, |sim| {
            sim.settle(max_ticks.max(0) as u64).map_err(RtErr::Custom)
        })
    }

    /// `sim::partition(s, [[0], [1]], lasting)`, split-brain for `lasting`
    /// ticks; unlisted nodes talk to everyone.
    #[native]
    #[effects(doc)]
    fn partition<'gc>(ctx: Ctx<'gc>, s: i64, groups: Vec<Vec<i64>>, lasting: i64) -> RtResult<()> {
        let groups: Vec<Vec<usize>> = groups
            .iter()
            .map(|g| g.iter().map(|&i| i.max(0) as usize).collect())
            .collect();
        with(ctx, s, |sim| {
            sim.partition(
                &groups.iter().map(|g| g.as_slice()).collect::<Vec<_>>(),
                lasting.max(0) as u64,
            );
            Ok(())
        })
    }

    /// `sim::crash(s, node, down_ticks)`, hard-kill + reboot; persisted
    /// chan state survives, the VM doesn't.
    #[native]
    #[effects(doc, net, rng, io, time)]
    fn crash<'gc>(ctx: Ctx<'gc>, s: i64, node: i64, down_ticks: i64) -> RtResult<()> {
        with(ctx, s, |sim| {
            if node < 0 || node as usize >= sim.len() {
                return Err(RtErr::InvalidArgument(format!(
                    "sim::crash: no node {node}"
                )));
            }
            sim.crash(node as usize, down_ticks.max(0) as u64)
                .map_err(RtErr::Custom)
        })
    }

    /// `sim::join(s)`, a late joiner on the sim's first source; peers
    /// queue full snapshots, the real vv-handshake. Returns its index.
    #[native]
    #[effects(doc, net, rng, io, time)]
    fn join<'gc>(ctx: Ctx<'gc>, s: i64) -> RtResult<i64> {
        with(ctx, s, |sim| {
            let src = sim.sources[0].clone();
            let label = sim.labels[0].clone();
            sim.join_named(&src, &label)
                .map(|i| i as i64)
                .map_err(RtErr::Custom)
        })
    }

    /// `sim::skew(s, node, every)`, node steps once per `every` ticks.
    #[native]
    #[effects(doc)]
    fn skew<'gc>(ctx: Ctx<'gc>, s: i64, node: i64, every: i64) -> RtResult<()> {
        with(ctx, s, |sim| {
            if node < 0 || node as usize >= sim.len() {
                return Err(RtErr::InvalidArgument(format!("sim::skew: no node {node}")));
            }
            sim.skew(node as usize, every.max(1) as u64);
            Ok(())
        })
    }

    /// `sim::sync(s, "chan")`, full-snapshot exchange, the resync a real
    /// transport runs on reconnect (the only way `drop` loss heals).
    #[native]
    #[effects(doc, net, rng, io, time)]
    fn sync<'gc>(ctx: Ctx<'gc>, s: i64, chan: &str) -> RtResult<()> {
        with(ctx, s, |sim| sim.sync(chan).map_err(RtErr::Custom))
    }

    /// `sim::hold(s, node, "chan")`, park due deliveries; the program's
    /// next read of `chan` pulls the backlog mid-op.
    #[native]
    #[effects(doc)]
    fn hold<'gc>(ctx: Ctx<'gc>, s: i64, node: i64, chan: &str) -> RtResult<()> {
        with(ctx, s, |sim| {
            sim.hold(node.max(0) as usize, chan);
            Ok(())
        })
    }

    /// `sim::release(s, node, "chan")`, deliver the parked backlog now.
    #[native]
    #[effects(doc)]
    fn release<'gc>(ctx: Ctx<'gc>, s: i64, node: i64, chan: &str) -> RtResult<()> {
        with(ctx, s, |sim| {
            sim.release(node.max(0) as usize, chan)
                .map_err(RtErr::Custom)
        })
    }

    /// `sim::parked(s, node, "chan")`, frames a hold is sitting on.
    #[native]
    #[effects(doc)]
    fn parked<'gc>(ctx: Ctx<'gc>, s: i64, node: i64, chan: &str) -> RtResult<i64> {
        with(ctx, s, |sim| {
            Ok(sim.parked(node.max(0) as usize, chan) as i64)
        })
    }

    /// `sim::nodes(s)`, live + down node count.
    #[native]
    #[effects(doc)]
    fn nodes<'gc>(ctx: Ctx<'gc>, s: i64) -> RtResult<i64> {
        with(ctx, s, |sim| Ok(sim.len() as i64))
    }

    /// `sim::tick_n(s)`, the sim's logical clock.
    #[native]
    #[effects(doc, net, rng, io, time)]
    fn tick_n<'gc>(ctx: Ctx<'gc>, s: i64) -> RtResult<i64> {
        with(ctx, s, |sim| Ok(sim.tick_n as i64))
    }

    /// `sim::converged(s, "chan")`, every node's doc identical.
    #[native]
    #[effects(doc)]
    fn converged<'gc>(ctx: Ctx<'gc>, s: i64, chan: &str) -> RtResult<bool> {
        with(ctx, s, |sim| Ok(sim.converged(chan)))
    }

    /// `sim::states(s, "chan")`, each node's merged `chan` doc as plain
    /// data (`null` where unopened). Loro containers flatten to values,
    /// this is the honest observable; a node's private world isn't one.
    #[native]
    #[effects(doc)]
    fn states<'gc>(ctx: Ctx<'gc>, s: i64, chan: &str) -> RtResult<lina::vm::Array<'gc>> {
        let vals = with(ctx, s, |sim| {
            sim.states(chan)
                .into_iter()
                .map(|st| match st {
                    Some(lv) => crate::chan::loro_to_val(ctx, lv),
                    None => Ok(Val::Null),
                })
                .collect::<RtResult<Vec<_>>>()
        })?;
        Ok(ctx.new_array(vals))
    }

    /// `sim::tape(s)`, the run so far as replayable text lines: the
    /// `sim`/`page` header, then `tick`/`in`/`emit`/`del`/`snap`/`sdel`/
    /// `part`/`crash`/`join`/`skew`/`sync`/`hold`/`rel` in order. Every
    /// line is independently deletable, that property is what makes
    /// the tape shrinkable.
    #[native]
    #[effects(doc)]
    fn tape<'gc>(ctx: Ctx<'gc>, s: i64) -> RtResult<lina::vm::Array<'gc>> {
        let lines = with(ctx, s, |sim| Ok(sim.tape().to_lines()))?;
        Ok(ctx.new_array(
            lines
                .into_iter()
                .map(|l| Val::Str(ctx.intern(&l)))
                .collect(),
        ))
    }

    /// `sim::replay(tape)`, run a recorded tape end to end and hand
    /// back the resulting live sim. Page names resolve through the same
    /// map as `sim::new`; the run takes no policy draws, `del`/`sdel`
    /// lines are the whole delivery schedule.
    #[native]
    #[effects(doc, net, rng, io, time)]
    fn replay<'gc>(ctx: Ctx<'gc>, tape: Vec<String>) -> RtResult<i64> {
        let t = Tape::from_lines(&tape).map_err(RtErr::Custom)?;
        let sim = Sim::replay(&t, |name| resolve_page(ctx, name).ok()).map_err(RtErr::Custom)?;
        register(ctx, sim)
    }

    /// `sim::free(s)`, drop the sim; its handle won't recycle.
    #[native]
    #[effects(doc)]
    fn free<'gc>(ctx: Ctx<'gc>, s: i64) -> RtResult<()> {
        let host = ctx.fixture::<SimHost>();
        let mut sims = host.sims.borrow_mut();
        let Some(slot) = sims.get_mut(s as usize) else {
            return Err(RtErr::Custom(format!("sim: no live sim at handle {s}")));
        };
        *slot = None;
        Ok(())
    }

    pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
        let seeds = {
            let mut m = api.module("sim");
            m.add(new);
            m.add(mixed);
            m.add(policy);
            m.add(tick);
            m.add(tick_inputs);
            m.add(settle);
            m.add(partition);
            m.add(crash);
            m.add(join);
            m.add(skew);
            m.add(sync);
            m.add(hold);
            m.add(release);
            m.add(parked);
            m.add(nodes);
            m.add(tick_n);
            m.add(converged);
            m.add(states);
            m.add(tape);
            m.add(replay);
            m.add(free);
            // `prop` is `(int) -> bool!`, a prop may `raise`, and the
            // intrinsic re-raises it so run errors keep their own message.
            m.add_described(
                "seeds",
                vec![
                    Some(Ty::Int),
                    Some(Ty::Fn(FnHeader::new(
                        vec![FnParam::new(None, Ty::Int, false)],
                        Ty::Result(Box::new(Ty::Bool)),
                        false,
                    ))),
                ],
                Ty::Bool,
                |_, _| unreachable!("sim::seeds lowers to a generated loop"),
            )
        };
        api.mark_intrinsic(seeds, api::Intrinsic::SimSeeds);
    }
}

pub use sim_nat::install;

#[cfg(test)]
mod tests {
    use super::*;

    /// Two nodes sharing different fields of one map via `share` +
    /// raw `map` writes converge under delayed, duplicated, shuffled
    /// delivery.
    #[test]
    fn sim_share_converges_under_faults() {
        let host = r#"use chan;
            struct Pos { x: float, y: float }
            let l = chan::open("lobby");
            l.share("ball", Pos { x = 1.0, y = 2.0 });
            while !game::quitting() { game::yield_frame(); }"#;
        let guest = r#"use chan;
            let l = chan::open("lobby");
            l.map("ball").set("spin", 4.0);
            while !game::quitting() { game::yield_frame(); }"#;
        let mut sim = Sim::mixed(&[host, guest], 3).unwrap().policy(Policy {
            delay: 2,
            dups: 1,
            shuffle: true,
            ..Default::default()
        });
        sim.settle(50).unwrap();
        assert!(sim.converged("lobby"));
        let loro::LoroValue::Map(m) = sim.node(0).chan_state("lobby").unwrap() else {
            panic!("lobby should be a map");
        };
        let Some(loro::LoroValue::Map(b)) = m.get("ball") else {
            panic!("ball should be a map");
        };
        assert_eq!(b.get("x"), Some(&loro::LoroValue::Double(1.0)));
        assert_eq!(b.get("y"), Some(&loro::LoroValue::Double(2.0)));
        assert_eq!(b.get("spin"), Some(&loro::LoroValue::Double(4.0)));
    }

    /// Nodes that write on every tick still converge, settle only ends
    /// when the network is quiet *and* a tick produced nothing.
    #[test]
    fn sim_event_loop_program_converges() {
        let src = r#"use chan;
            let l = chan::open("g");
            let me = l.list("moves");
            me.push("x");
            while !game::quitting() {
                for e in l.changes() {
                    match e.kind() {
                        ChanKind::ListInsert => l.set("seen", e.values().len()),
                        _ => {},
                    }
                }
                game::yield_frame();
            }"#;
        let mut sim = Sim::new(src, 3, 11).unwrap();
        sim.tick(&[]).unwrap();
        sim.settle(50).unwrap();
        assert!(sim.converged("g"));
        // Each node pushed one "x", the merged list has all three.
        let loro::LoroValue::Map(m) = sim.node(1).chan_state("g").unwrap() else {
            panic!();
        };
        let Some(loro::LoroValue::List(xs)) = m.get("moves") else {
            panic!("moves should be a list");
        };
        assert_eq!(xs.len(), 3);
    }

    /// Load a `web/games` page the way `seeded_games_compile_and_step`
    /// does, `use "x"` splices resolved against the same dir.
    fn game_src(name: &str) -> String {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
        let mut pages = std::collections::HashMap::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("lina") {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                pages.insert(stem.to_lowercase(), path);
            }
        }
        let src = std::fs::read_to_string(dir.join(format!("{name}.lina"))).unwrap();
        crate::splice_includes(&src, |inc| {
            pages
                .get(&inc.to_lowercase())
                .and_then(|p| std::fs::read_to_string(p).ok())
        })
        .unwrap_or_else(|missing| panic!("{name}: missing includes {missing:?}"))
    }

    /// `seat:<side>` out of a merged root map, the `Seat{conn, uid,
    /// nick}` claim a live connection holds. `conn` is the holder's
    /// printed `chan::id`. `""` means free.
    fn seat_of<'a>(root: &'a loro::LoroValue, side: &str) -> Option<&'a loro::LoroValue> {
        let loro::LoroValue::Map(m) = root else {
            return None;
        };
        m.get(&format!("seat:{side}"))
            .filter(|v| matches!(v, loro::LoroValue::Map(s) if !seat_conn(v).is_empty()))
    }

    /// A seat's holding connection, the `conn` field (printed chan id).
    fn seat_conn(seat: &loro::LoroValue) -> String {
        let loro::LoroValue::Map(s) = seat else {
            panic!()
        };
        match s.get("conn") {
            Some(loro::LoroValue::String(c)) => c.to_string(),
            other => panic!("seat conn: {other:?}"),
        }
    }

    /// The real demo: `games/pong-mp.mimas`, the same source on both
    /// nodes. Seats get claimed by connection (`seat:<side>` holds the
    /// claimant's `chan::id` and stays only while its `who:<conn>`
    /// heartbeat is fresh), each side writes only its own paddle, the
    /// ball owner shares physics state, and the lobby converges.
    /// `quiesce`, not `settle`: a seated node emits every tick.
    #[test]
    fn sim_pong_mp_two_nodes() {
        let src = game_src("pong-mp");
        let mut sim = Sim::new(&src, 2, 5).unwrap().policy(Policy {
            delay: 1,
            dups: 0,
            shuffle: false,
            ..Default::default()
        });
        // A few idle ticks to claim seats through the merge race.
        for _ in 0..4 {
            sim.tick(&[]).unwrap();
        }
        // Both nodes hold both inputs, whichever seat each landed, its
        // paddle moves (left reads w/s, right reads arrows).
        let both = || {
            (
                Input {
                    held: vec![Key::S, Key::ArrowDown],
                    dt: 0.05,
                    ..Default::default()
                },
                vec![],
            )
        };
        for _ in 0..4 {
            sim.tick(&[both(), both()]).unwrap();
        }
        // Past the first heartbeat cadence (`who:<conn>` publishes
        // every 10 program ticks) so beats have both fired and landed.
        for _ in 0..8 {
            sim.tick(&[]).unwrap();
        }
        // A seat holder writes the ball every tick, the wire never
        // goes quiet, so `settle` can't return. Pause every node and
        // drain the wire instead, then compare the merged state.
        sim.quiesce(10).unwrap();
        assert!(sim.converged("~pong"));
        assert!(sim.converged("pong"));

        let root = sim.node(0).chan_state("~pong").unwrap();
        // Both seats claimed, by different connections.
        let (l, r) = (seat_of(&root, "left"), seat_of(&root, "right"));
        assert!(l.is_some() && r.is_some(), "seats: {root:?}");
        assert_ne!(seat_conn(l.unwrap()), seat_conn(r.unwrap()));
        // `conn` records the holder's printed `chan::id`, one per node.
        let ids: Vec<String> = (0..2)
            .map(|i| sim.node(i).chan_id("~pong").unwrap().to_string())
            .collect();
        for seat in [l.unwrap(), r.unwrap()] {
            assert!(ids.contains(&seat_conn(seat)), "seat: {seat:?}");
        }
        // The live-link beats both seats hang off of are published.
        let loro::LoroValue::Map(m) = &root else {
            panic!()
        };
        assert!(
            m.keys().any(|k| k.starts_with("who:")),
            "no heartbeat keys: {m:?}"
        );
        // Both paddles moved off the start position, each written only
        // by its owner, read on both nodes.
        let Some(loro::LoroValue::Map(p1)) = m.get("p1") else {
            panic!();
        };
        let Some(loro::LoroValue::Map(p2)) = m.get("p2") else {
            panic!();
        };
        assert_ne!(p1.get("y"), Some(&loro::LoroValue::Double(330.0)));
        assert_ne!(p2.get("y"), Some(&loro::LoroValue::Double(330.0)));
        // The left-seated node has been simulating the ball, it's
        // published under "ball" and converged on both sides.
        let Some(loro::LoroValue::Map(ball)) = m.get("ball") else {
            panic!();
        };
        assert!(ball.get("vx").is_some());
    }

    /// Split brain: the two paddles partition mid-game, each side keeps
    /// writing its own paddle, the states diverge, then the partition
    /// lifts, queued frames deliver, and the merge heals the split.
    #[test]
    fn sim_pong_mp_partition_heals() {
        let src = game_src("pong-mp");
        let mut sim = Sim::new(&src, 2, 5).unwrap();
        for _ in 0..4 {
            sim.tick(&[]).unwrap();
        }
        sim.partition(&[&[0], &[1]], 15);
        // Both keep playing through the split, each writes its own
        // paddle into its own copy of the doc.
        let input = |held: &str| {
            (
                Input {
                    held: vec![Key::from_dom(held)],
                    dt: 0.05,
                    ..Default::default()
                },
                vec![],
            )
        };
        for _ in 0..6 {
            sim.tick(&[input("s"), input("arrowup")]).unwrap();
        }
        // Mid-partition: neither side has seen the other's writes.
        assert!(!sim.converged("~pong"));
        // The partition lifts on its own during settle, queued frames
        // deliver in order and the merged map re-unifies.
        sim.settle(60).unwrap();
        assert!(sim.converged("~pong"));
        assert!(sim.converged("pong"));
    }

    /// A node dies mid-game: its VM world is gone, but the chan docs,
    /// what the real host had durably stored, survive. The reboot
    /// re-imports them, comes back as the same peer, and re-claims its
    /// seat; the room converges as if nothing happened.
    #[test]
    fn sim_pong_mp_crash_recovers() {
        let src = game_src("pong-mp");
        let mut sim = Sim::new(&src, 2, 5).unwrap();
        for _ in 0..4 {
            sim.tick(&[]).unwrap();
        }
        let input = |held: &str| {
            (
                Input {
                    held: vec![Key::from_dom(held)],
                    dt: 0.05,
                    ..Default::default()
                },
                vec![],
            )
        };
        for _ in 0..3 {
            sim.tick(&[input("s"), input("arrowdown")]).unwrap();
        }
        // Node 1 dies and reboots, it sits out 3 ticks while node 0
        // keeps playing, then comes back with its old peer id.
        sim.crash(1, 3).unwrap();
        for _ in 0..8 {
            sim.tick(&[input("s"), input("arrowdown")]).unwrap();
        }
        sim.quiesce(10).unwrap();
        assert!(sim.converged("~pong"));
        assert!(sim.converged("pong"));
        // The rebooted node still holds a seat, its conn (the doc's
        // peer id) survived the reboot, and its seat claim was in the
        // persisted doc. Well under HB_TTL, so nothing reaped it.
        let root = sim.node(1).chan_state("~pong").unwrap();
        let (l, r) = (seat_of(&root, "left"), seat_of(&root, "right"));
        assert!(l.is_some() && r.is_some(), "seats: {root:?}");
        let me = sim.node(1).chan_id("~pong").unwrap().to_string();
        assert!(
            seat_conn(l.unwrap()) == me || seat_conn(r.unwrap()) == me,
            "rebooted node lost its seat: {root:?}"
        );
    }

    /// A third host joins mid-game: the peers' snapshot hello brings it
    /// the whole lobby state, and its fresh template defaults don't
    /// stomp the live seats, it lands as a spectator.
    #[test]
    fn sim_pong_mp_late_joiner() {
        let src = game_src("pong-mp");
        let mut sim = Sim::new(&src, 2, 5).unwrap();
        // Well past the first beat cadence: both seats are claimed AND
        // their holders' beats published before the join, so the
        // hello snapshot shows every seat held, a claim attempt here
        // would have to beat a *live* holder, and it can't.
        for _ in 0..15 {
            sim.tick(&[]).unwrap();
        }
        let third = sim.join(&src).unwrap();
        assert_eq!(third, 2);
        // The joiner's doc fills in as the hello frames deliver.
        for _ in 0..10 {
            sim.tick(&[]).unwrap();
        }
        // The joiner's last rendered frame calls itself a spectator,
        // both live seats were already held when it arrived.
        let hud = sim.prims(2).iter().find_map(|p| match p {
            crate::DrawPrim::Text { text, .. } if text.contains("you: ") => Some(text.clone()),
            _ => None,
        });
        assert!(
            hud.as_deref().is_some_and(|t| t.contains("spectator")),
            "joiner HUD: {hud:?}"
        );
        sim.quiesce(10).unwrap();
        assert!(sim.converged("~pong"));
        assert!(sim.converged("pong"));
        let root = sim.node(2).chan_state("~pong").unwrap();
        let (l, r) = (seat_of(&root, "left"), seat_of(&root, "right"));
        // Both seats already claimed, the joiner saw them and stayed
        // a spectator rather than overwriting either.
        assert!(l.is_some() && r.is_some(), "seats: {root:?}");
        assert_ne!(seat_conn(l.unwrap()), seat_conn(r.unwrap()));
    }

    /// Frame-rate independence: a node ticking once every three sim
    /// ticks still merges the frames that arrive while it idles.
    #[test]
    fn sim_pong_mp_skewed_node() {
        let src = game_src("pong-mp");
        let mut sim = Sim::new(&src, 2, 5).unwrap();
        sim.skew(1, 3);
        let input = |held: &str| {
            (
                Input {
                    held: vec![Key::from_dom(held)],
                    dt: 0.05,
                    ..Default::default()
                },
                vec![],
            )
        };
        for _ in 0..9 {
            sim.tick(&[input("s"), input("arrowdown")]).unwrap();
        }
        sim.settle(60).unwrap();
        assert!(sim.converged("~pong"));
        assert!(sim.converged("pong"));
    }

    /// Loss is the fault only a resync heals: dropped delta frames are
    /// gone for good (the sender's watermark already advanced), so the
    /// lobby diverges, then `sync` exchanges snapshots and it heals.
    #[test]
    fn sim_pong_mp_loss_heals_through_resync() {
        let src = game_src("pong-mp");
        let mut sim = Sim::new(&src, 2, 5).unwrap().policy(Policy {
            delay_jitter: 3,
            drop_pct: 40,
            shuffle: true,
            ..Default::default()
        });
        let input = |held: &str| {
            (
                Input {
                    held: vec![Key::from_dom(held)],
                    dt: 0.05,
                    ..Default::default()
                },
                vec![],
            )
        };
        for _ in 0..8 {
            sim.tick(&[input("s"), input("arrowdown")]).unwrap();
        }
        sim.settle(80).unwrap();
        // A 40% lossy link is not guaranteed to have hit anything, so
        // don't assert divergence, assert the resync converges either
        // way. A few sync rounds cover snapshots being dropped too.
        for _ in 0..8 {
            sim.sync("~pong").unwrap();
            sim.sync("pong").unwrap();
            sim.settle(80).unwrap();
            if sim.converged("~pong") && sim.converged("pong") {
                return;
            }
        }
        panic!("lobby never recovered through resync");
    }

    /// The program's own `random()` calls replay with the sim seed,
    /// same seed, same published values; different seed, different
    /// values; and the two nodes draw distinct streams.
    #[test]
    fn sim_seeds_program_rng() {
        let src = r#"use chan;
            let l = chan::open("r");
            l.set(f"r{l.id()}", float::random(1.0));
            while !game::quitting() { game::yield_frame(); }"#;
        let run = |seed| {
            let mut sim = Sim::new(src, 2, seed).unwrap();
            sim.settle(20).unwrap();
            sim.states("r")
        };
        assert_eq!(run(7), run(7));
        assert_ne!(run(7), run(8));
        // The converged doc holds one draw per node, distinct streams
        // (a shared one would make same-value collisions visible here).
        let Some(loro::LoroValue::Map(m)) = run(7)[0].clone() else {
            panic!();
        };
        let vals: Vec<_> = m.keys().filter_map(|k| m.get(k)).collect();
        assert_eq!(vals.len(), 2);
        assert_ne!(vals[0], vals[1]);
    }

    /// `hold` parks a due frame, nothing imports until the program
    /// itself reads that channel, which drains the backlog mid-op.
    /// `release` flushes it early.
    #[test]
    fn sim_hold_delivers_at_the_read() {
        let writer = r#"use chan;
            let l = chan::open("p");
            l.set("x", 7);
            while !game::quitting() { game::yield_frame(); }"#;
        // The reader idles two ticks, then reads on tick 3, at which
        // point the parked frame is already due but withheld.
        let reader = r#"use chan;
            let l = chan::open("p");
            let n = 0;
            while !game::quitting() {
                n += 1;
                if n == 3 {
                    // `??`, not `x!` after a null test: lina narrows `x`
                    // there, and `!` on its still-unknown element type is
                    // an invalid unwrap (todo: lina narrowed-unwrap row)
                    l.set("seen", l.get("x") ?? 0);
                }
                game::yield_frame();
            }"#;
        let mut sim = Sim::mixed(&[writer, reader], 3).unwrap();
        sim.hold(1, "p");
        sim.tick(&[]).unwrap();
        sim.tick(&[]).unwrap();
        // The frame reached the sim but sits in the hold, the reader's
        // doc is still empty even though the tick boundary passed.
        assert_eq!(sim.parked(1, "p"), 1);
        let Some(loro::LoroValue::Map(m)) = sim.node(1).chan_state("p") else {
            panic!();
        };
        assert!(!m.contains_key("x"));
        // Tick 3: the program's own `get("x")` pulls the backlog inside
        // the read, `seen` is already 7 on the same tick's writes.
        sim.tick(&[]).unwrap();
        let Some(loro::LoroValue::Map(m)) = sim.node(1).chan_state("p") else {
            panic!();
        };
        assert_eq!(m.get("seen"), Some(&loro::LoroValue::I64(7)));
        assert_eq!(sim.parked(1, "p"), 0);
    }

    /// `hold_until` scopes which ops pull the backlog, here `get`
    /// sees the rival's write but the `drain` one tick earlier didn't:
    /// the "lands between drain and get" schedule the tick loop can't
    /// express.
    #[test]
    fn sim_hold_until_scopes_delivery_to_matching_reads() {
        let writer = r#"use chan;
            let l = chan::open("p");
            l.map("seats").set("left", l.id());
            while !game::quitting() { game::yield_frame(); }"#;
        let reader = r#"use chan;
            let l = chan::open("p");
            let n = 0;
            while !game::quitting() {
                n += 1;
                if n == 2 {
                    l.set("drained", l.drain().len());
                    l.set("seat", l.map("seats").get("left") ?? 0);
                }
                game::yield_frame();
            }"#;
        let mut sim = Sim::mixed(&[writer, reader], 3).unwrap();
        // Only `map.get` pulls the backlog, `drain` on the same channel
        // one statement earlier still observes an empty doc.
        sim.hold_until(1, "p", |r| r.op == "map.get");
        sim.tick(&[]).unwrap();
        sim.tick(&[]).unwrap();
        let Some(loro::LoroValue::Map(m)) = sim.node(1).chan_state("p") else {
            panic!();
        };
        assert_eq!(m.get("drained"), Some(&loro::LoroValue::I64(0)));
        assert_ne!(m.get("seat"), Some(&loro::LoroValue::I64(0)));
        // And the backlog drained, the import happened inside map.get.
        assert_eq!(sim.parked(1, "p"), 0);
    }

    /// `release` lifts the hold and delivers the backlog immediately,
    /// no program read required.
    #[test]
    fn sim_release_flushes_the_hold() {
        let writer = r#"use chan;
            let l = chan::open("p");
            l.set("x", 7);
            while !game::quitting() { game::yield_frame(); }"#;
        let mut sim = Sim::mixed(&[writer, writer], 3).unwrap();
        sim.hold(1, "p");
        sim.tick(&[]).unwrap();
        sim.tick(&[]).unwrap();
        assert_eq!(sim.parked(1, "p"), 1);
        sim.release(1, "p").unwrap();
        let Some(loro::LoroValue::Map(m)) = sim.node(1).chan_state("p") else {
            panic!();
        };
        assert_eq!(m.get("x"), Some(&loro::LoroValue::I64(7)));
        assert_eq!(sim.parked(1, "p"), 0);
    }

    // ——— tapes: record → replay → shrink ————————————————————————————

    /// The busy-body lobby: writes at boot, answers input with more
    /// writes, exercises `in`/`emit`/`del` under a noisy policy.
    const TAPE_SRC: &str = r#"use chan;
        let l = chan::open("p");
        l.set("boot", l.id());
        while !game::quitting() {
            let i = game::input();
            for k in i.held { l.set(k.name(), l.id()); }
            game::yield_frame();
        }"#;

    /// A recorded run replays to byte-identical merged docs, every
    /// `del` carries whatever this run emitted under its seq, and the
    /// text round-trip (`to_lines`/`from_lines`) preserves it.
    #[test]
    fn sim_tape_replays_identically() {
        let src = TAPE_SRC;
        let mut sim = Sim::new(src, 2, 9).unwrap().policy(Policy {
            delay: 1,
            delay_jitter: 3,
            dups: 1,
            shuffle: true,
            drop_pct: 20,
        });
        sim.set_labels(&["busy".into(), "busy".into()]);
        let inp = |held: &str| {
            (
                Input {
                    held: vec![Key::from_dom(held)],
                    dt: 0.05,
                    ..Default::default()
                },
                vec![],
            )
        };
        for _ in 0..3 {
            sim.tick(&[inp("a"), inp("b")]).unwrap();
        }
        sim.partition(&[&[0], &[1]], 4);
        for _ in 0..8 {
            sim.tick(&[inp("c"), inp("d")]).unwrap();
        }
        sim.crash(0, 2).unwrap();
        sim.join_named(src, "busy").unwrap();
        sim.sync("p").unwrap();
        for _ in 0..6 {
            sim.tick(&[]).unwrap();
        }
        let tape = sim.tape();
        // The tape narrates: emissions, deliveries, faults, snaps.
        let lines = tape.to_lines();
        assert!(lines.iter().any(|l| l.starts_with("emit ")));
        assert!(lines.iter().any(|l| l.starts_with("del ")));
        assert!(lines.iter().any(|l| l.starts_with("in ")));
        assert!(lines.iter().any(|l| l.starts_with("crash ")));
        assert!(lines.iter().any(|l| l.starts_with("sdel ")));

        // Parse it back and replay, states match the recorded run's.
        let tape2 = Tape::from_lines(&lines).unwrap();
        let rep = Sim::replay(&tape2, |p| (p == "busy").then(|| src.to_string())).unwrap();
        assert_eq!(rep.len(), 3);
        for i in 0..sim.len() {
            assert_eq!(
                sim.node(i).chan_state("p"),
                rep.node(i).chan_state("p"),
                "node {i} diverged under replay"
            );
        }
        // And the replayed sim is live, its tape is the played tape
        // plus whatever happens next.
        let rep_lines = rep.tape().to_lines();
        assert_eq!(&lines[..4], &rep_lines[..4]);
    }

    /// Shrinking is greedy line-deletion: while the failure oracle
    /// still fires, drop the event. Here the oracle is "node 1 never
    /// saw `key`", a partition that outlives the tape is the bug, and
    /// the shrink strips the inputs and idle ticks to a short witness.
    #[test]
    fn sim_tape_shrinks_to_a_smaller_witness() {
        let src = TAPE_SRC;
        let mut sim = Sim::new(src, 2, 4).unwrap();
        sim.set_labels(&["busy".into(), "busy".into()]);
        let inp = |held: &str| {
            (
                Input {
                    held: vec![Key::from_dom(held)],
                    dt: 0.05,
                    ..Default::default()
                },
                vec![],
            )
        };
        for _ in 0..4 {
            sim.tick(&[inp("a"), inp("b")]).unwrap();
        }
        sim.partition(&[&[0], &[1]], 500);
        for _ in 0..4 {
            sim.tick(&[inp("c"), inp("d")]).unwrap();
        }
        let tape = sim.tape();
        let fails = |lines: &[String]| -> bool {
            let t = Tape::from_lines(lines).unwrap();
            let rep = Sim::replay(&t, |p| (p == "busy").then(|| src.to_string())).unwrap();
            !rep.converged("p")
        };
        assert!(fails(&tape.to_lines()));

        // Greedy single-deletion pass, dst-kit's shrink, in Rust.
        let mut cur = tape.to_lines();
        let header = 1 + 2; // `sim` line + 2 `page` lines
        let mut i = header;
        while i < cur.len() {
            let cand: Vec<String> = cur
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, l)| l.clone())
                .collect();
            if fails(&cand) {
                cur = cand;
            } else {
                i += 1;
            }
        }
        assert!(fails(&cur));
        assert!(
            cur.len() < tape.to_lines().len(),
            "shrink should remove something ({} vs {})",
            cur.len(),
            tape.to_lines().len()
        );
        // The witness still names the mechanism: a partition is there,
        // or every delivery is gone, either way no merge heals it.
        assert!(
            cur.iter().any(|l| l.starts_with("part "))
                || !cur.iter().any(|l| l.starts_with("del ")),
            "{cur:?}"
        );
    }

    /// `del` refs are per-source emission ordinals, not bytes: delete
    /// the inputs that made a frame and the delivery that named it
    /// simply never fires, replay degrades gracefully instead of
    /// feeding bytes the program never wrote.
    #[test]
    fn sim_tape_dangling_del_refs_skip() {
        let src = TAPE_SRC;
        let mut sim = Sim::new(src, 2, 4).unwrap();
        sim.set_labels(&["busy".into(), "busy".into()]);
        let inp = |held: &str| {
            (
                Input {
                    held: vec![Key::from_dom(held)],
                    dt: 0.05,
                    ..Default::default()
                },
                vec![],
            )
        };
        for _ in 0..6 {
            sim.tick(&[inp("a"), inp("b")]).unwrap();
        }
        let lines = sim.tape().to_lines();
        // Delete every `in` line, no writes, so every `del` dangling.
        let cand: Vec<String> = lines
            .iter()
            .filter(|l| !l.starts_with("in "))
            .cloned()
            .collect();
        let t = Tape::from_lines(&cand).unwrap();
        let rep = Sim::replay(&t, |p| (p == "busy").then(|| src.to_string())).unwrap();
        // The replay ran clean; nodes only carry their own boot write.
        assert_eq!(rep.len(), 2);
    }

    /// Fleet size is capped, `vec![source; n]` before this guard was
    /// an allocation a program-controlled `n` could blow out.
    #[test]
    fn sim_node_cap_rejects_oversized_fleets() {
        let e = Sim::new("let x = 1;", MAX_SIM_NODES + 1, 1).err().unwrap();
        assert!(e.contains("nodes max"), "got {e}");
        let sources: Vec<&str> = vec!["let x = 1;"; MAX_SIM_NODES + 1];
        assert!(Sim::mixed(&sources, 1).is_err(), "mixed must cap too");
        // And a `join` past the cap refuses mid-run.
        let mut sim = Sim::new("let x = 1;", 1, 1).unwrap();
        for _ in 1..MAX_SIM_NODES {
            sim.join("let x = 1;").expect("join under the cap");
        }
        assert!(sim.join("let x = 1;").is_err(), "join past the cap");
    }

    /// Tape parse caps both the declared node count and the event list,
    /// a hostile `simtape` card is bytes the viewer supplied.
    #[test]
    fn tape_from_lines_caps_nodes_and_events() {
        let head = format!("sim 1 {}", MAX_SIM_NODES + 1);
        assert!(Tape::from_lines(&[head]).is_err());
        let mut lines = vec!["sim 1 1".to_string(), "page p".to_string()];
        lines.extend(std::iter::repeat("tick".to_string()).take(MAX_TAPE_EVENTS + 1));
        let e = Tape::from_lines(&lines).err().unwrap();
        assert!(e.contains("events"), "got {e}");
    }

    /// `quiesce(u64::MAX)` uncapped would never return; clamped to
    /// MAX_SETTLE_TICKS it drains the quiet network and comes back.
    #[test]
    fn quiesce_clamps_absurd_tick_counts() {
        let mut sim = Sim::new("let x = 1;", 1, 1).unwrap();
        sim.quiesce(u64::MAX).unwrap();
    }
}
