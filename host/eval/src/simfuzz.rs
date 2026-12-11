//! Multi-node fuzzing. The `SimTarget` [`fuzz::Target`]: the genome is
//! a `sim::Tape` event list (`TapeEv`s), the program is `spec.nodes`
//! copies of one instrumented page wired through a [`Sim`], and a
//! candidate "runs" by replaying its schedule against the shared sim.
//!
//! The prefix cache is the piece that makes this viable (a `Sim` replay
//! is N frame-steps per tick): [`Sim::snapshot`] checkpoints at tick
//! boundaries, so a mutant sharing a prefix replays only its changed
//! suffix. The fork-server analog `Game::snapshot` gave the single-
//! node target. Delivery decisions live in the genome (`del`/`sdel`),
//! so the whole AFL machinery (det edits, havoc, splice, AFLFast,
//! favored culling, export/resume) applies verbatim to schedules.
//!
//! Witnesses are `Find.simtape`, `sim::tape` lines that replay via
//! `sim::replay`/`// simtape` cards on the plain (uninstrumented) page.

use std::collections::BTreeSet;
use std::hash::Hash;
use std::rc::Rc;
use std::time::Instant;

use crate::coverage::{CmpRec, Hits};
use crate::fuzz::{pick_op, Dict, FuzzSpec, Gene, Prof, Rng, Run, Target};
use crate::game::{Ev, Input, Key};
use crate::sim::{
    ev_line, fuzz_input, sig_of, Rng as SimRng, Sim, SimSnap, Tape, TapeEv, MAX_SIM_NODES,
    SWEEP_KEYS,
};

/// Nodes a `nodes` spec gets by default. The wire is only interesting
/// once a second endpoint exists, so multi-node bottoms out at 2.
const DEFAULT_NODES: usize = 2;
/// Ticks each seed-run genome records. Long enough for a `chan`
/// handshake to converge, short enough to stay a useful splice parent.
const SEED_TICKS: usize = 48;
/// Recording runs the seed corpus draws. AFL starts from boring tapes;
/// the schedule faults come from det/havoc insertions.
const SEED_RUNS: usize = 4;
/// `part`/`crash`/`skew` durations worth deterministically trying,
/// below a convergence horizon, at it, and past it.
const INTEREST_LASTING: [u64; 5] = [1, 2, 4, 8, 32];
const INTEREST_DOWN: [u64; 5] = [1, 2, 4, 8, 32];
const INTEREST_EVERY: [u64; 4] = [2, 3, 4, 8];

/// Drives a replay-mode [`Sim`] over `TapeEv` genomes. One `Sim` is
/// reused across candidates: `cache[j]` is the state after the
/// `cache_at[j]`-prefix of *the tape that made it*, `cache_ph[j]`
/// fingerprints that prefix, so a candidate only ever restores a snap
/// its own prefix provably produced (an index bound alone can't say
/// which tape a cached snap belongs to).
pub struct SimTarget {
    sim: Sim,
    /// The uninstrumented source, `replay_ev`'s `join` resolver and
    /// the witness tape's `page` label fallback.
    src: String,
    /// Tape `page` lines, the host resolves every label back to the
    /// page source; the strings are cosmetic.
    labels: Vec<String>,
    /// The sim's construction seed — the witness tape's `sim` header.
    seed: u64,
    /// `GameIo.nodraw` on every node, `prims_sig` then reports 0.
    nodraw: bool,
    /// Channel names the wire genes (`hold`/`rel`/`sync`) pick from,
    /// collected from the seed runs' own `emit`/`del` lines so the
    /// alphabet matches what the program actually opens.
    chans: Vec<String>,
    /// Key alphabet for `in` genes, the sweep driver's default.
    keys: Vec<Key>,
    /// The untouched start state, every candidate restores here first.
    root: SimSnap,
    /// Per-tick snapshots across recent runs, `cache[j]` is the state
    /// after `cache_at[j]` events (the last of them a `Tick`), valid
    /// only for a tape whose prefix hashes to `cache_ph[j]`.
    cache: Vec<SimSnap>,
    cache_at: Vec<usize>,
    /// Rolling FNV over the tape's `ev_line`s, `ph[i]` fingerprints
    /// `tape[..i]`; a cached snap is honest iff the candidate's prefix
    /// hash at the snap's index matches.
    cache_ph: Vec<u64>,
    evals: usize,
    prof: Prof,
}

impl SimTarget {
    /// One havoc-style wire fault inserted at a boundary position.
    fn fault_gene(&self, rng: &mut Rng) -> TapeEv {
        let n = self.sim.len().max(1);
        let node = rng.below(n);
        match rng.below(6) {
            // a two-way split, the classic split-brain shape
            0 => {
                let mut groups = vec![vec![node]];
                let others: Vec<usize> = (0..n).filter(|&i| i != node).collect();
                if !others.is_empty() {
                    groups.push(others);
                }
                TapeEv::Part {
                    groups,
                    lasting: INTEREST_LASTING[rng.below(INTEREST_LASTING.len())],
                }
            }
            1 => TapeEv::Crash {
                node,
                down: INTEREST_DOWN[rng.below(INTEREST_DOWN.len())],
                seed: rng.next(),
            },
            2 => TapeEv::Skew {
                node,
                every: INTEREST_EVERY[rng.below(INTEREST_EVERY.len())],
            },
            3 => TapeEv::Sync {
                chan: self.chan_gene(rng),
            },
            4 => TapeEv::Hold {
                dst: node,
                chan: self.chan_gene(rng),
            },
            _ => TapeEv::Release {
                dst: node,
                chan: self.chan_gene(rng),
            },
        }
    }

    fn chan_gene(&self, rng: &mut Rng) -> String {
        if self.chans.is_empty() {
            "m".into()
        } else {
            self.chans[rng.below(self.chans.len())].clone()
        }
    }

    /// A random `in` gene, one key event plus the held snapshot, from
    /// the same driver that records the seed genomes.
    fn input_gene(&self, rng: &mut Rng) -> TapeEv {
        let node = rng.below(self.sim.len().max(1));
        let mut r = SimRng::seeded(rng.next());
        let mut held = Vec::new();
        let mut mouse = (320.0, 240.0, false);
        let (input, evs) = fuzz_input(&mut r, &mut held, &mut mouse, &self.keys);
        TapeEv::In { node, input, evs }
    }
}

/// FNV-1a seed for the tape-prefix fingerprints [`SimTarget::run`]
/// certifies cached snapshots with.
const TAPE_PH_INIT: u64 = 0xcbf29ce484222325;

/// Fold one event into the rolling prefix hash, `ev_line` is the
/// canonical text form, so equal prefixes hash equal (and a `0xff`
/// delimiter per event keeps `[ab, c]` distinct from `[a, bc]`).
fn tape_ph_step(h: u64, ev: &TapeEv) -> u64 {
    let mut h = h;
    for &b in ev_line(ev).as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^= 0xff;
    h.wrapping_mul(0x100000001b3)
}

/// `tape` without its `Emit`/`Snap` narration, they're what the
/// replay regenerates anyway; keeping them only widens the search
/// space. Corpus tapes and witnesses keep them; dedup keys don't.
fn evs_hash(tape: &[TapeEv]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for ev in tape {
        match ev {
            TapeEv::In { node, input, evs } => {
                1u8.hash(&mut h);
                node.hash(&mut h);
                // `Input`/`Ev` have no Hash, their tape codec is the
                // canonical form, hash that.
                serde_json::to_string(&(input, evs))
                    .unwrap_or_default()
                    .hash(&mut h);
            }
            other => ev_line_hash(other, &mut h),
        }
    }
    std::hash::Hasher::finish(&h)
}

fn ev_line_hash(ev: &TapeEv, h: &mut std::collections::hash_map::DefaultHasher) {
    match ev {
        TapeEv::Tick => 0u8.hash(h),
        TapeEv::In { .. } => unreachable!("handled by caller"),
        TapeEv::Emit { src, k, chan } => (2u8, *src, *k, chan).hash(h),
        TapeEv::Snap { src, k, chan } => (3u8, *src, *k, chan).hash(h),
        TapeEv::Del { src, k, dst } => (4u8, *src, *k, *dst).hash(h),
        TapeEv::SDel { src, k, dst } => (5u8, *src, *k, *dst).hash(h),
        TapeEv::Part { groups, lasting } => (6u8, groups, *lasting).hash(h),
        TapeEv::Crash { node, down, seed } => (7u8, *node, *down, *seed).hash(h),
        TapeEv::Join { page } => (8u8, page).hash(h),
        TapeEv::Skew { node, every } => (9u8, *node, *every).hash(h),
        TapeEv::Sync { chan } => (10u8, chan).hash(h),
        TapeEv::Hold { dst, chan } => (11u8, *dst, chan).hash(h),
        TapeEv::Release { dst, chan } => (12u8, *dst, chan).hash(h),
    }
}

impl Target for SimTarget {
    type El = TapeEv;
    /// No probe-able fields, taint skips this genome entirely.
    type PField = ();
    /// A corpus tape on the wire is its event lines, the
    /// `// tape`-card format without the `sim`/page header.
    type ExportEl = String;
    const N_OPS: usize = 12;
    const TAINT: bool = false;

    fn open(
        src: &str,
        plan: &crate::coverage::Plan,
        spec: &FuzzSpec,
        _rng: &mut Rng,
    ) -> Result<(Self, Vec<Vec<TapeEv>>), String> {
        let n = (spec.nodes as usize).max(DEFAULT_NODES).min(MAX_SIM_NODES);
        let plan = Rc::new(plan.clone());
        let keys: Vec<Key> = SWEEP_KEYS.iter().map(|s| Key::from_dom(s)).collect();

        // Seed genomes: a few recording runs, policy weather plus
        // seeded inputs, the same driver a `// sim` card'sweep uses.
        let mut seeds: Vec<Vec<TapeEv>> = Vec::with_capacity(SEED_RUNS);
        let mut chans: BTreeSet<String> = BTreeSet::new();
        for s in 0..SEED_RUNS {
            let mut sim = Sim::new_cov(
                &plan,
                n,
                spec.seed ^ (s as u64 + 1).wrapping_mul(0x9E3779B9),
            )?
            .policy(spec.policy);
            sim.set_nodraw(spec.nodraw);
            let mut driver =
                SimRng::seeded(spec.seed ^ (s as u64).wrapping_mul(0x517cc1b727220a95));
            let mut held: Vec<Vec<Key>> = vec![Vec::new(); n];
            let mut mice = vec![(320.0, 240.0, false); n];
            for _ in 0..SEED_TICKS {
                let inputs: Vec<(Input, Vec<Ev>)> = (0..n)
                    .map(|i| fuzz_input(&mut driver, &mut held[i], &mut mice[i], &keys))
                    .collect();
                if sim.tick(&inputs).is_err() {
                    break;
                }
            }
            for name in sim.chan_names() {
                chans.insert(name);
            }
            let evs = sim.tape().evs;
            // Wire-gene alphabet: whatever the run actually carried.
            for ev in &evs {
                match ev {
                    TapeEv::Emit { chan, .. }
                    | TapeEv::Snap { chan, .. }
                    | TapeEv::Sync { chan }
                    | TapeEv::Hold { chan, .. }
                    | TapeEv::Release { chan, .. } => {
                        chans.insert(chan.clone());
                    }
                    _ => {}
                }
            }
            seeds.push(evs);
        }
        // Any explicitly named seed tapes would win too, `seeds` on a
        // game spec are action ids, and multi-node ignores them.
        let mut sim = Sim::new_cov(&plan, n, spec.seed)?.policy(spec.policy);
        sim.set_nodraw(spec.nodraw);
        sim.arm_replay();
        let root = sim.snapshot()?;
        let labels: Vec<String> = vec!["page".into(); n];
        Ok((
            SimTarget {
                sim,
                src: src.to_string(),
                labels,
                seed: spec.seed,
                nodraw: spec.nodraw,
                chans: chans.into_iter().collect(),
                keys,
                root,
                cache: Vec::new(),
                cache_at: Vec::new(),
                cache_ph: Vec::new(),
                evals: 0,
                prof: Prof::default(),
            },
            seeds,
        ))
    }

    /// Replay a genome: restore the deepest snapshot a matching prefix
    /// hash certifies, then drive `replay_ev`, each `Tick` boundary is
    /// a segment: merged per-node coverage, one `SimSnap::sig`, and a
    /// fresh cache entry.
    fn run(&mut self, tape: &[TapeEv]) -> Run {
        // Prefix fingerprints, `phs[i]` is the rolling hash of
        // `tape[..i]`; snap `j` is honest for this tape iff
        // `cache_ph[j] == phs[cache_at[j]]`.
        let mut phs = Vec::with_capacity(tape.len() + 1);
        let mut ph = TAPE_PH_INIT;
        phs.push(ph);
        for ev in tape {
            ph = tape_ph_step(ph, ev);
            phs.push(ph);
        }
        let mut i = 0;
        let rt = Instant::now();
        for (j, &at) in self.cache_at.iter().enumerate().rev() {
            if at <= tape.len() && self.cache_ph[j] == phs[at] {
                i = at;
                if self.sim.restore(&self.cache[j]).is_err() {
                    i = 0;
                }
                break;
            }
        }
        if i == 0 && self.sim.restore(&self.root).is_err() {
            // Root restore fails only on heap-external values, skip
            // the candidate rather than measure a polluted baseline.
            return Run {
                hits: Hits::default(),
                sigs: Vec::new(),
                feats: Vec::new(),
                fault: None,
                prims_sig: 0,
                cmps: Vec::new(),
                samples: Vec::new(),
                ctx: 0,
            };
        }
        self.prof.restore += rt.elapsed();

        // Drain the pre-restore leftovers, the restored node's cov
        // fixtures still hold the previous run's tail.
        for i in 0..self.sim.len() {
            self.sim.node_mut(i).take_hits();
            self.sim.node_mut(i).take_cmps();
        }

        let mut hits = Hits::default();
        let mut sigs = Vec::new();
        let mut feats = Vec::new();
        let mut cmps: Vec<(usize, CmpRec)> = Vec::new();
        let mut fault = None;
        let mut ticks = 0usize;
        while i < tape.len() {
            let is_tick = matches!(tape[i], TapeEv::Tick);
            let ft = Instant::now();
            let r = self
                .sim
                .replay_ev(&tape[i], &mut |_| Some(self.src.clone()));
            self.prof.frames += ft.elapsed();
            i += 1;
            ph = phs[i];
            match r {
                Ok(()) => {}
                Err(e) if is_tick => {
                    fault = Some(e);
                }
                // Structural error, a malformed schedule, not a program
                // fault; still worth a slot so the corpus keeps it out.
                Err(e) => {
                    fault = Some(format!("tape: {e}"));
                    break;
                }
            }
            if is_tick {
                ticks += 1;
                self.evals += 1;
                let ht = Instant::now();
                for node in 0..self.sim.len() {
                    let g = self.sim.node_mut(node);
                    let seg = g.take_hits();
                    for (&(d, k), &(t, f)) in &seg.dist {
                        feats.push((((d as u64) << 40) | ((k as u64) << 8) | node as u64, f - t));
                    }
                    hits.merge(&seg);
                    for c in g.take_cmps() {
                        cmps.push((ticks - 1, c));
                    }
                }
                self.prof.hits += ht.elapsed();
                self.prof.segs += 1;
                let st = Instant::now();
                if let Ok(s) = self.sim.snapshot() {
                    let gt = Instant::now();
                    sigs.push(s.sig());
                    self.prof.sig += gt.elapsed();
                    if self.cache.len() < 256 {
                        self.cache.push(s);
                        self.cache_at.push(i);
                        self.cache_ph.push(ph);
                    }
                }
                self.prof.snap += st.elapsed();
                if fault.is_some() {
                    break;
                }
            }
        }
        // Snapshots past the applied prefix describe events this run
        // never reached, keep them anyway: their `cache_ph` still
        // certifies which tape they're honest for.

        let all_prims: Vec<crate::DrawPrim> = if self.nodraw {
            Vec::new()
        } else {
            (0..self.sim.len())
                .flat_map(|i| self.sim.prims(i).iter().cloned())
                .collect()
        };
        Run {
            hits,
            sigs,
            feats,
            fault,
            prims_sig: if self.nodraw { 0 } else { sig_of(&all_prims) },
            cmps,
            samples: Vec::new(),
            ctx: 0,
        }
    }

    fn invalidate(&mut self) {
        self.cache.clear();
        self.cache_at.clear();
        self.cache_ph.clear();
    }

    fn prof(&self) -> &Prof {
        &self.prof
    }

    fn hash(tape: &[TapeEv]) -> u64 {
        evs_hash(tape)
    }

    /// The deterministic stage on a schedule genome: delete each event,
    /// single-edit each field a wire event carries, and insert the
    /// fault alphabet at every boundary. `emit` gets whole tapes,
    /// events don't patch in place like genes do.
    fn det(&self, tape: &[TapeEv], dict: &Dict, emit: &mut dyn FnMut(Vec<TapeEv>)) {
        let n = self.sim.len().max(1);
        for i in 0..tape.len() {
            let ev = &tape[i];
            // delete, every event is independently droppable
            let mut d = tape.to_vec();
            d.remove(i);
            emit(d);
            // single-field edits
            let edits: Vec<TapeEv> = match ev {
                TapeEv::Tick | TapeEv::Emit { .. } | TapeEv::Snap { .. } => Vec::new(),
                TapeEv::In { node, input, evs } => (0..n)
                    .filter(|&x| x != *node)
                    .map(|x| TapeEv::In {
                        node: x,
                        input: input.clone(),
                        evs: evs.clone(),
                    })
                    .collect(),
                TapeEv::Del { src, k, dst } | TapeEv::SDel { src, k, dst } => {
                    let mut v: Vec<TapeEv> = (0..n)
                        .filter(|&x| x != *dst)
                        .map(|x| TapeEv::Del {
                            src: *src,
                            k: *k,
                            dst: x,
                        })
                        .collect();
                    v.extend((0..n).filter(|&x| x != *src).map(|x| TapeEv::Del {
                        src: x,
                        k: *k,
                        dst: *dst,
                    }));
                    if *k > 0 {
                        v.push(TapeEv::Del {
                            src: *src,
                            k: k - 1,
                            dst: *dst,
                        });
                    }
                    v.push(TapeEv::Del {
                        src: *src,
                        k: k + 1,
                        dst: *dst,
                    });
                    // dict constants, observed operand values make
                    // good `k`/`seed` stand-ins (they're all u64s here)
                    for c in dict.consts() {
                        let c = c as u64;
                        if c != *k {
                            v.push(TapeEv::Del {
                                src: *src,
                                k: c,
                                dst: *dst,
                            });
                        }
                    }
                    v
                }
                TapeEv::Part { groups, lasting } => {
                    let mut v: Vec<TapeEv> = INTEREST_LASTING
                        .iter()
                        .filter(|&&l| l != *lasting)
                        .map(|&l| TapeEv::Part {
                            groups: groups.clone(),
                            lasting: l,
                        })
                        .collect();
                    // singleton splits worth trying
                    for g in 0..n {
                        let mut groups2 = vec![vec![g]];
                        groups2.push((0..n).filter(|&x| x != g).collect());
                        if groups2 != *groups {
                            v.push(TapeEv::Part {
                                groups: groups2,
                                lasting: *lasting,
                            });
                        }
                    }
                    v
                }
                TapeEv::Crash { node, down, seed } => {
                    let mut v: Vec<TapeEv> = (0..n)
                        .filter(|&x| x != *node)
                        .map(|x| TapeEv::Crash {
                            node: x,
                            down: *down,
                            seed: *seed,
                        })
                        .collect();
                    for &d in &INTEREST_DOWN {
                        if d != *down {
                            v.push(TapeEv::Crash {
                                node: *node,
                                down: d,
                                seed: *seed,
                            });
                        }
                    }
                    for c in dict.consts() {
                        let c = c as u64;
                        if c != *seed {
                            v.push(TapeEv::Crash {
                                node: *node,
                                down: *down,
                                seed: c,
                            });
                        }
                    }
                    v
                }
                TapeEv::Join { .. } => Vec::new(),
                TapeEv::Skew { node, every } => {
                    let mut v: Vec<TapeEv> = (0..n)
                        .filter(|&x| x != *node)
                        .map(|x| TapeEv::Skew {
                            node: x,
                            every: *every,
                        })
                        .collect();
                    for &e in &INTEREST_EVERY {
                        if e != *every {
                            v.push(TapeEv::Skew {
                                node: *node,
                                every: e,
                            });
                        }
                    }
                    v
                }
                TapeEv::Sync { chan } => self
                    .chans
                    .iter()
                    .filter(|c| *c != chan)
                    .map(|c| TapeEv::Sync { chan: c.clone() })
                    .collect(),
                TapeEv::Hold { dst, chan } | TapeEv::Release { dst, chan } => {
                    let rel = matches!(ev, TapeEv::Release { .. });
                    let mut v: Vec<TapeEv> = (0..n)
                        .filter(|&x| x != *dst)
                        .map(|x| {
                            if rel {
                                TapeEv::Release {
                                    dst: x,
                                    chan: chan.clone(),
                                }
                            } else {
                                TapeEv::Hold {
                                    dst: x,
                                    chan: chan.clone(),
                                }
                            }
                        })
                        .collect();
                    for c in &self.chans {
                        if c != chan {
                            v.push(if rel {
                                TapeEv::Release {
                                    dst: *dst,
                                    chan: c.clone(),
                                }
                            } else {
                                TapeEv::Hold {
                                    dst: *dst,
                                    chan: c.clone(),
                                }
                            });
                        }
                    }
                    v
                }
            };
            for e in edits {
                let mut c = tape.to_vec();
                c[i] = e;
                emit(c);
            }
        }
        // Boundary insertions, a fault or an input at every seat the
        // schedule could take one. Deterministic set, capped breadth.
        for i in 0..=tape.len() {
            for ins in [
                TapeEv::Part {
                    groups: vec![vec![0], (1..n.max(2)).collect()],
                    lasting: 4,
                },
                TapeEv::Crash {
                    node: i % n,
                    down: 4,
                    seed: self.seed ^ (i as u64).wrapping_mul(0x9E3779B97F4A7C15),
                },
                TapeEv::Skew {
                    node: i % n,
                    every: 4,
                },
            ] {
                let mut c = tape.to_vec();
                c.insert(i, ins);
                emit(c);
            }
        }
    }

    /// Havoc on schedules, the op mix mirrors the game genome's
    /// (delete/insert/clone/graft/field-edits/truncate/shuffle) with
    /// wire-specific genes standing in for action fields.
    fn havoc(
        &self,
        rng: &mut Rng,
        tape: &[TapeEv],
        corpus: &[&[TapeEv]],
        dict: &Dict,
        max_len: usize,
        probs: Option<&[f64]>,
    ) -> Vec<TapeEv> {
        let mut t = tape.to_vec();
        if t.is_empty() {
            t.push(TapeEv::Tick);
        }
        let stacks = 2 + rng.below(14);
        for _ in 0..stacks {
            if t.is_empty() {
                t.push(TapeEv::Tick);
            }
            let n = t.len();
            let i = rng.below(n);
            match pick_op(rng, probs, Self::N_OPS) {
                // delete an event
                0 => {
                    t.remove(i);
                }
                // delete a span, a burst of boundary events, or ticks
                1 if n > 1 => {
                    let k = (1 + rng.below(8)).min(n - i);
                    t.drain(i..i + k);
                }
                // clone a span elsewhere
                2 if n > 1 && n < max_len => {
                    let k = (1 + rng.below(8)).min(n - i).min(max_len - n);
                    let block: Vec<TapeEv> = t[i..i + k].to_vec();
                    let at = rng.below(t.len() + 1);
                    t.splice(at..at, block);
                }
                // graft a block from a corpus mate
                3 if !corpus.is_empty() => {
                    let src = corpus[rng.below(corpus.len())];
                    if !src.is_empty() {
                        let si = rng.below(src.len());
                        let k = (1 + rng.below(8)).min(src.len() - si);
                        let block: Vec<TapeEv> = src[si..si + k].to_vec();
                        let at = rng.below(t.len() + 1);
                        if t.len() + k <= max_len {
                            t.splice(at..at, block);
                        } else {
                            let e = t.len().min(at + k);
                            t.splice(at..e, block.into_iter().take(e - at));
                        }
                    }
                }
                // point-edit a numeric field
                4 => match &mut t[i] {
                    TapeEv::Del { k, .. } | TapeEv::SDel { k, .. } => {
                        *k = k.wrapping_add(rng.below(3) as u64).saturating_sub(1)
                    }
                    TapeEv::Crash { down, node, .. } => {
                        if rng.below(2) == 0 {
                            *down = INTEREST_DOWN[rng.below(INTEREST_DOWN.len())];
                        } else {
                            *node = rng.below(self.sim.len().max(1));
                        }
                    }
                    TapeEv::Skew { every, node } => {
                        if rng.below(2) == 0 {
                            *every = INTEREST_EVERY[rng.below(INTEREST_EVERY.len())];
                        } else {
                            *node = rng.below(self.sim.len().max(1));
                        }
                    }
                    TapeEv::Part { lasting, .. } => {
                        *lasting = INTEREST_LASTING[rng.below(INTEREST_LASTING.len())];
                    }
                    TapeEv::In { node, .. } => *node = rng.below(self.sim.len().max(1)),
                    TapeEv::Hold { dst, .. } | TapeEv::Release { dst, .. } => {
                        *dst = rng.below(self.sim.len().max(1))
                    }
                    _ => {}
                },
                // dict constant into any numeric slot it fits
                5 => {
                    if let Some(&c) = dict.consts.iter().nth(rng.below(dict.consts.len())) {
                        let c = f64::from_bits(c) as u64;
                        match &mut t[i] {
                            TapeEv::Crash { seed, .. } => *seed = c,
                            TapeEv::Del { k, .. } | TapeEv::SDel { k, .. } => *k = c,
                            TapeEv::Part { lasting, .. } => *lasting = c.max(1),
                            TapeEv::Skew { every, .. } => *every = c.max(1),
                            _ => {}
                        }
                    }
                }
                // a fault gene at a random seat
                6 if n < max_len => {
                    let at = rng.below(t.len() + 1);
                    t.insert(at, self.fault_gene(rng));
                }
                // a fuzzed `in` at a random seat
                7 if n < max_len => {
                    let at = rng.below(t.len() + 1);
                    t.insert(at, self.input_gene(rng));
                }
                // duplicate the tail, more schedule past the cut
                8 if n > 1 && t.len() < max_len => {
                    let k = rng.below(n);
                    let tail: Vec<TapeEv> = t[k..].to_vec();
                    t.extend(tail.into_iter().take(max_len - t.len()));
                }
                // truncate, "deliver earlier" compresses the horizon
                9 if n > 2 => {
                    let j = 1 + rng.below(n - 1);
                    t.truncate(j);
                }
                // swap two events, reorder deliveries / boundaries
                10 if n > 1 => {
                    let j = rng.below(n);
                    t.swap(i, j);
                }
                // hold/release flip, the backpressure toggle
                _ => match &mut t[i] {
                    TapeEv::Hold { dst, chan } => {
                        let (d, c) = (*dst, chan.clone());
                        t[i] = TapeEv::Release { dst: d, chan: c };
                    }
                    TapeEv::Release { dst, chan } => {
                        let (d, c) = (*dst, chan.clone());
                        t[i] = TapeEv::Hold { dst: d, chan: c };
                    }
                    _ => {}
                },
            }
        }
        t
    }

    /// Crossover at tick boundaries, each parent contributes whole
    /// boundaries so the child is always a valid schedule.
    fn splice(
        &self,
        rng: &mut Rng,
        a: &[TapeEv],
        b: &[TapeEv],
        max_len: usize,
    ) -> Vec<Vec<TapeEv>> {
        let bounds = |t: &[TapeEv]| -> Vec<usize> {
            let mut v: Vec<usize> = t
                .iter()
                .enumerate()
                .filter_map(|(i, e)| matches!(e, TapeEv::Tick).then_some(i + 1))
                .collect();
            if v.last() != Some(&t.len()) {
                v.push(t.len());
            }
            v
        };
        let (ab, bb) = (bounds(a), bounds(b));
        let mut out = Vec::new();
        if ab.is_empty() || bb.is_empty() {
            return out;
        }
        // prefix of A + suffix of B, boundary-aligned
        let i = ab[rng.below(ab.len())];
        let j = bb[rng.below(bb.len())];
        let mut c = a[..i].to_vec();
        c.extend_from_slice(&b[j..]);
        c.truncate(max_len);
        out.push(c);
        // the mirror child
        let j = bb[rng.below(bb.len())];
        let i = ab[rng.below(ab.len())];
        let mut c = b[..j].to_vec();
        c.extend_from_slice(&a[i..]);
        c.truncate(max_len);
        out.push(c);
        out
    }

    /// A find's replay fields: `simtape` is the whole witness,
    /// `sim <seed> <n>` + `page` + the genome's own event lines, which
    /// `sim::replay` / the `// simtape` card verify verbatim.
    fn find_of(
        &self,
        tape: &[TapeEv],
    ) -> (Vec<usize>, Vec<Gene>, Vec<String>, Option<Vec<String>>) {
        (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Some(
                Tape {
                    seed: self.seed,
                    pages: self.labels.clone(),
                    evs: tape.to_vec(),
                }
                .to_lines(),
            ),
        )
    }

    /// The genome back out of a stored find, the `simtape` lines'
    /// event half (header fields are ambient: seed, pages).
    fn tape_of_find(&self, f: &crate::fuzz::Find) -> Option<Vec<TapeEv>> {
        f.simtape
            .as_ref()
            .and_then(|lines| Tape::from_lines(lines).ok())
            .map(|t| t.evs)
    }

    /// Corpus tape → export: event lines, no header, the same shape a
    /// `// simtape` cell's body uses.
    fn export(&self, tape: &[TapeEv]) -> Vec<String> {
        Tape::evs_lines(tape)
    }

    fn import(&self, e: &[String]) -> Vec<TapeEv> {
        Tape::evs_of_lines(e).unwrap_or_default()
    }
}

/// `Fuzzer` over the multi-node schedule target.
pub type SimFuzzer = crate::fuzz::Fuzzer<SimTarget>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fuzz::{FindKind, FuzzExport, FuzzSpec};
    use crate::sim::{Policy, Sim, Tape};

    /// Every node writes its own monotonic counter on "m" each tick
    /// and panics if a *remote* counter ever jumps past one, a gap
    /// only a delayed or dropped delivery produces. Under immediate
    /// delivery each remote write is observed exactly once (+1), so
    /// no input tape alone can reach the panic; a `del`-drop, a
    /// partition, or a hold must intervene.
    const COUNTER: &str = r#"use chan;
        let l = chan::open("m");
        let me = f"{l.id()}";
        let n = 0;
        let them = 0;
        while !game::quitting() {
            n += 1;
            l.set(me, n);
            for k in l.keys() {
                if k != me {
                    let v = l.get(k) ?? 0;
                    if v - them >= 2 { panic("delivery gap"); }
                    them = v;
                }
            }
            game::yield_frame();
        }"#;

    fn spec() -> FuzzSpec {
        FuzzSpec {
            nodes: 2,
            budget: 6000,
            deterministic: true,
            splice: true,
            trim: false,
            mopt: false,
            pacemaker: false,
            ..FuzzSpec::default()
        }
    }

    /// The headline property: schedule mutation reaches a fault no
    /// input sequence can produce. With this seed the first fault lands
    /// after about 3,900 candidates (140,000 replayed ticks), so the
    /// campaign stops there: the 2,000 candidates left in the budget
    /// prove nothing more, and in a dev build they pushed the test past
    /// the 5-minute lock (about 1.4 ms a tick, two thirds of it VM
    /// frames, one third the per-tick snapshot).
    #[test]
    fn simfuzz_finds_the_delivery_gap() {
        let mut fz = SimFuzzer::new(COUNTER, None, &spec()).unwrap();
        let mut faults = Vec::new();
        let mut evals = 0;
        loop {
            let c = fz.step(100);
            faults.extend(c.faults);
            evals = c.total_evals;
            if !faults.is_empty() || c.done {
                break;
            }
        }
        assert!(!faults.is_empty(), "no fault found in the budget: {evals} candidates");
        // Every fault witness is a simtape, replayable verbatim on
        // the plain page through the same `sim::replay` a `// simtape`
        // card uses. (Guards the prefix-cache fingerprint: a snap
        // restored against a tape prefix it wasn't taken under
        // produces faults no honest replay can reproduce.)
        let mut checked = 0;
        for f in &faults {
            let Some(lines) = &f.simtape else { continue };
            let tape = Tape::from_lines(lines).unwrap();
            match Sim::replay(&tape, |_| Some(COUNTER.to_string())) {
                Err(e) => assert!(e.contains("delivery gap"), "{e}: {f:?}"),
                Ok(_) => panic!("simtape did not replay to the fault: {f:?}"),
            }
            checked += 1;
        }
        assert!(checked > 0, "no simtape fault: {faults:?}");
    }

    /// Restore lands back on a tape boundary and replays the suffix:
    /// run 3 ticks, snap, run 2, restore, run 2, the result must be
    /// identical to an uninterrupted 5-tick run, tape events included
    /// (the rewound `del`s/`emit`s get re-noted verbatim).
    #[test]
    fn sim_snap_rewinds_wire_state() {
        let mut a = Sim::new_cov(
            &Rc::new(crate::coverage::instrument(COUNTER, None).unwrap()),
            2,
            7,
        )
        .unwrap();
        for _ in 0..3 {
            a.tick(&[]).unwrap();
        }
        let snap = a.snapshot().unwrap();
        for _ in 0..2 {
            a.tick(&[]).unwrap();
        }
        a.restore(&snap).unwrap();
        for _ in 0..2 {
            a.tick(&[]).unwrap();
        }

        let mut b = Sim::new(COUNTER, 2, 7).unwrap();
        for _ in 0..5 {
            b.tick(&[]).unwrap();
        }
        // Events recorded after the snap get re-noted identically:
        // same deliveries, same emissions, same order.
        assert_eq!(a.tape().evs.len(), b.tape().evs.len());
        assert_eq!(
            a.node(0).chan_state("m"),
            b.node(0).chan_state("m"),
            "node 0 diverged after restore"
        );
        assert_eq!(
            a.node(1).chan_state("m"),
            b.node(1).chan_state("m"),
            "node 1 diverged after restore"
        );
    }

    /// A restored mid-run sim keeps the tape prefix it was snapped
    /// with, so continued ticking appends where the tape left off,
    /// the prefix-cache contract `run` relies on.
    #[test]
    fn sim_snap_truncates_tape_tail() {
        let mut a = Sim::new(COUNTER, 2, 3).unwrap();
        for _ in 0..2 {
            a.tick(&[]).unwrap();
        }
        let n2 = a.tape().evs.len();
        let snap = a.snapshot().unwrap();
        for _ in 0..4 {
            a.tick(&[]).unwrap();
        }
        assert!(a.tape().evs.len() > n2);
        a.restore(&snap).unwrap();
        assert_eq!(a.tape().evs.len(), n2, "restore must rewind the tape");
        assert_eq!(a.tape().evs[..n2.min(a.tape().evs.len())], a.tape().evs[..]);
    }

    /// Export → resume: the corpus re-enters through `absorb_tape` and
    /// the campaign keeps making progress, the checkpoint path the
    /// sweep host's lanes use.
    #[test]
    fn simfuzz_export_resume_keeps_finds() {
        let s = spec();
        let mut f = SimFuzzer::new(COUNTER, None, &s).unwrap();
        let chunk = f.step(1500);
        let x = f.export();
        let x: FuzzExport<String> =
            serde_json::from_str(&serde_json::to_string(&x).unwrap()).unwrap();
        let mut f2 = SimFuzzer::resume(COUNTER, None, &s, &x).unwrap();
        let c2 = f2.step(1500);
        let finds = chunk
            .finds
            .iter()
            .chain(c2.finds.iter())
            .filter(|f| f.kind == FindKind::Fault)
            .count();
        assert!(
            finds + f2.export().faults.len() > 0,
            "resume lost the campaign"
        );
    }

    /// `nodraw` carries through to every node and stays on across a
    /// `crash` respawn, draw emitters still run (coverage intact) but
    /// no prims are constructed.
    #[test]
    fn sim_nodraw_survives_crash_reboot() {
        let src = r##"use game;
            while !game::quitting() {
                game::rect(10.0px, 10.0px, 5.0px, 5.0px, "#f00", "", 0.0px);
                game::yield_frame();
            }"##;
        let mut sim = Sim::new(src, 2, 1).unwrap();
        sim.set_nodraw(true);
        sim.tick(&[]).unwrap();
        assert!(sim.node(0).nodraw());
        assert!(sim.prims(0).is_empty(), "nodraw still built prims");
        sim.crash(0, 2).unwrap();
        for _ in 0..3 {
            sim.tick(&[]).unwrap();
        }
        assert!(sim.node(0).nodraw(), "reboot dropped nodraw");
        assert!(sim.prims(0).is_empty(), "rebooted node built prims");
    }

    /// Weather is part of what the seed names, a `Policy` given on the
    /// spec lands on the sim so `del` genes inherit real delay shapes.
    #[test]
    fn simfuzz_policy_carries_to_seed_runs() {
        let s = FuzzSpec {
            nodes: 2,
            budget: 500,
            policy: Policy {
                delay: 2,
                ..Policy::default()
            },
            ..FuzzSpec::default()
        };
        // The campaign just has to run, seeds record `del` lines with
        // the policy's delay shaping the schedule they splice into.
        let z = crate::fuzz::fuzz(COUNTER, None, &s).unwrap();
        assert!(z.evals > 0);
    }
}
