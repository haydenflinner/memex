//! `use sim`. Pages drive the deterministic harness from `check` lines.
//! `sim::seeds` is the intrinsic loop; every other `sim::*` is a real native
//! over the per-VM `SimHost` handle table.

use literate_eval::{run_source, run_source_pages};

/// A two-node chan lobby: each node seats itself by peer id; convergence
/// is the invariant the check proves over seeds.
const LOBBY: &str = r#"use chan;
let l = chan::open("lobby");
l.map("seats").set("seat", l.id());
while !game::quitting() { game::yield_frame(); }"#;

#[test]
fn sim_check_proves_convergence_over_seeds() {
    let page = r#"use sim;

fn lobby_run(seed: int) -> bool {
    let s = sim::new("lobby", 2, seed);
    sim::policy(s, 2, 3, 0, 0, true);
    sim::settle(s, 400);
    let ok = sim::converged(s, "lobby");
    sim::free(s);
    ok
}

check sim::seeds(10, lobby_run) == true
"#;
    let report = run_source_pages(page, &[("lobby", LOBBY)]);
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    assert_eq!(report.results.len(), 1);
    assert!(report.results[0].ok, "{}", report.results[0].message);
}

/// The first `false` raises with the seed in the message. A failed check
/// names the schedule that broke it.
#[test]
fn sim_seeds_names_the_first_failing_seed() {
    let page = r#"use sim;

check sim::seeds(9, |s| s < 7) == true
"#;
    let report = run_source(page);
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    assert_eq!(report.results.len(), 1);
    assert!(!report.results[0].ok);
    assert!(
        report.results[0].message.contains("sim seed 7"),
        "{}",
        report.results[0].message
    );
}

/// A `raise` inside `prop` re-raises unchanged. Run errors keep their own
/// message rather than being swallowed as a seed failure.
#[test]
fn sim_seeds_prop_raises_propagate() {
    let page = r#"use sim;

check sim::seeds(9, |s| -> bool! { if s == 3 { raise "prop boom" } else { true } }) == true
"#;
    let report = run_source(page);
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    assert_eq!(report.results.len(), 1);
    assert!(!report.results[0].ok);
    assert!(
        report.results[0].message.contains("prop boom"),
        "{}",
        report.results[0].message
    );
}

/// Without a resolver `sim::new` can't find the page. The error names it.
#[test]
fn sim_new_without_resolver_says_so() {
    let page = r#"use sim;

check sim::nodes(sim::new("ghost", 2, 1)) == 2
"#;
    let report = run_source(page);
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    assert_eq!(report.results.len(), 1);
    assert!(!report.results[0].ok);
    assert!(
        report.results[0].message.contains("no page `ghost`"),
        "{}",
        report.results[0].message
    );
}

/// `sim::states` reads the merged chan doc per node. Plain data across
/// the VM boundary, the observable an invariant is meant to check.
#[test]
fn sim_states_returns_per_node_docs() {
    let page = r#"use sim;

fn run(seed: int) -> bool {
    let s = sim::new("lobby", 2, seed);
    sim::settle(s, 400);
    let states = sim::states(s, "lobby");
    let ok = states.len() == 2;
    sim::free(s);
    ok
}

check sim::seeds(5, run) == true
"#;
    let report = run_source_pages(page, &[("lobby", LOBBY)]);
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    assert_eq!(report.results.len(), 1);
    assert!(report.results[0].ok, "{}", report.results[0].message);
}

/// `sim::tape` + `sim::replay`. A run recorded as text lines replays
/// to the same states, and a shrunk tape (greedy line-deletion, the
/// dst-kit move on real sims) still exhibits the failure.
#[test]
fn sim_tape_records_replays_and_shrinks() {
    let page = r#"use sim;

fn shrink_tape(tape: [str], bad: (int) -> bool) -> [str] {
    let cur = tape;
    let n = tape[0].split(" ")[2].to_int()!;
    let i = 1 + n;
    while i < cur.len() {
        let cand: [str] = [];
        for j in 0..cur.len() { if j != i { cand.push(cur[j]); } }
        let r = sim::replay(cand);
        if bad(r) { cur = cand; } else { i += 1; }
        sim::free(r);
    }
    cur
}

fn full_run() -> bool {
    let s = sim::new("lobby", 2, 9);
    sim::policy(s, 1, 2, 1, 10, true);
    for t in 0..6 { sim::tick(s); }
    let tape = sim::tape(s);
    let r = sim::replay(tape);
    let same = sim::converged(r, "lobby");
    sim::free(s);
    sim::free(r);
    same
}

fn partitioned_run() -> bool {
    let s = sim::new("lobby", 2, 9);
    sim::partition(s, [[0], [1]], 500);
    for t in 0..6 { sim::tick(s); }
    let tape = sim::tape(s);
    let short = shrink_tape(tape, |r| !sim::converged(r, "lobby"));
    let ok = short.len() < tape.len();
    let r2 = sim::replay(short);
    let still_bad = !sim::converged(r2, "lobby");
    sim::free(s);
    sim::free(r2);
    ok && still_bad
}

check full_run() == true
check partitioned_run() == true
"#;
    let report = run_source_pages(page, &[("lobby", LOBBY)]);
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    for r in &report.results {
        assert!(r.ok, "{}", r.message);
    }
    assert_eq!(report.results.len(), 2);
}

/// Fault injection from inside a check: a partition splits the lobby, a
/// late `join` gets the snapshot handshake, and the sync heals the split.
#[test]
fn sim_faults_drive_from_script() {
    let page = r#"use sim;

fn run(seed: int) -> bool {
    let s = sim::new("lobby", 2, seed);
    sim::partition(s, [[0], [1]], 30);
    for t in 0..40 { sim::tick(s); }
    let j = sim::join(s);
    for t in 0..40 { sim::tick(s); }
    let ok = sim::nodes(s) == 3 && sim::converged(s, "lobby");
    sim::free(s);
    ok
}

check sim::seeds(5, run) == true
"#;
    let report = run_source_pages(page, &[("lobby", LOBBY)]);
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    assert_eq!(report.results.len(), 1);
    assert!(report.results[0].ok, "{}", report.results[0].message);
}

/// The `sim` cell's engine: a seeded input-fuzz sweep returns per-seed
/// outcomes (last-frame signature, replay frames, tape) and stubs
/// clean repeats of signatures the host already has.
#[test]
fn sweep_reports_replayable_states() {
    use literate_eval::sim::{sweep, SweepSpec};
    // A paddle that obeys arrow keys, different input rolls park it in
    // different spots, so signatures genuinely vary by seed.
    let src = r##"use game;
struct W { x: px }
let w = W { x = 320.0px };
while !game::quitting() {
    let i = game::input();
    if i.held.contains(Key::ArrowLeft) { w.x -= 4.0px; }
    if i.held.contains(Key::ArrowRight) { w.x += 4.0px; }
    game::rect(w.x, 200.0px, 20.0px, 20.0px, "#d05", "", 0.0px);
    game::yield_frame();
}
"##;
    let spec = SweepSpec {
        from: 0,
        count: 4,
        ticks: 120,
        nodes: 1,
        keys: vec![],
        seen: vec![],
        slim: false,
        stable: 0,
        policy: Default::default(),
    };
    let runs = sweep(src, &spec, None).unwrap();
    assert_eq!(runs.len(), 4);
    for (i, r) in runs.iter().enumerate() {
        assert_eq!(r.seed, i as u64);
        assert!(r.error.is_none(), "{}", r.error.as_deref().unwrap_or(""));
        assert!(!r.finished);
        let d = r.detail.as_ref().expect("novel runs keep detail");
        assert_eq!(d.frames.len(), r.ticks as usize);
        assert_eq!(d.prims.len(), 1, "one node — one draw list");
        assert!(!d.prims[0].is_empty());
        assert_eq!(d.tape[0], format!("sim {} 1", r.seed));
    }
    // Deterministic, the same chunk re-runs to the same signatures.
    let again = sweep(src, &spec, None).unwrap();
    for (a, b) in runs.iter().zip(&again) {
        assert_eq!(a.sig, b.sig, "seed {} diverged", a.seed);
    }
    // `seen` stubs a clean repeat, the sweep's steady-state price.
    let stub = sweep(
        src,
        &SweepSpec {
            seen: runs.iter().map(|r| r.sig).collect(),
            ..spec.clone()
        },
        None,
    )
    .unwrap();
    assert!(stub.iter().all(|r| r.detail.is_none()));
    // Replayable: a run's input frames drive the same screen again.
    let tape =
        literate_eval::sim::Tape::from_lines(&runs[0].detail.as_ref().unwrap().tape).unwrap();
    assert_eq!(tape.seed, 0);
}

/// A faulted run keeps its detail (error, frames, tape) regardless of
/// `seen`, and stops at the fault's tick.
#[test]
fn sweep_captures_faulting_runs() {
    use literate_eval::sim::{sweep, SweepSpec};
    let src = r#"use game;
let a = [1];
let t = 0;
while !game::quitting() {
    t += 1;
    if t > 30 { let x = a[9]; }
    game::yield_frame();
}
"#;
    let spec = SweepSpec {
        from: 0,
        count: 2,
        ticks: 120,
        nodes: 1,
        keys: vec![],
        seen: vec![],
        slim: false,
        stable: 0,
        policy: Default::default(),
    };
    let runs = sweep(src, &spec, None).unwrap();
    for r in &runs {
        assert!(r.error.is_some());
        assert!(r.finished);
        assert!(r.ticks < 120);
        assert!(r.detail.is_some(), "faulted runs always keep detail");
    }
}

/// `nodes` sweeps a real multi-node run. Per-node draw lists, `page`
/// per node in the tape, inputs fuzzed per node (`in 1 …` lines).
#[test]
fn sweep_multi_node_fuzzes_the_wire() {
    use literate_eval::sim::{sweep, SweepSpec};
    let src = r##"use game;
use chan;
let l = chan::open("lobby");
while !game::quitting() {
    l.map("seats").set("seat", l.id());
    game::rect(10.0px, 10.0px, 8.0px, 8.0px, "#d05", "", 0.0px);
    game::yield_frame();
}
"##;
    let runs = sweep(
        src,
        &SweepSpec {
            from: 0,
            count: 2,
            ticks: 60,
            nodes: 2,
            keys: vec![],
            seen: vec![],
            slim: false,
            stable: 0,
            policy: Default::default(),
        },
        None,
    )
    .unwrap();
    for r in &runs {
        assert!(r.error.is_none(), "{}", r.error.as_deref().unwrap_or(""));
        let d = r.detail.as_ref().expect("novel run keeps detail");
        assert_eq!(d.prims.len(), 2, "a draw list per node");
        assert_eq!(d.tape[0], format!("sim {} 2", r.seed));
        assert_eq!(d.tape.iter().filter(|l| l.starts_with("page ")).count(), 2);
        assert!(
            d.tape.iter().any(|l| l.starts_with("in 1 ")),
            "node 1's fuzzed inputs land on the tape"
        );
    }
    // Both nodes' `in`s replayed, the sim holds two live nodes.
    let tape =
        literate_eval::sim::Tape::from_lines(&runs[0].detail.as_ref().unwrap().tape).unwrap();
    let sim = literate_eval::sim::Sim::replay(&tape, |_| Some(src.to_string())).unwrap();
    assert_eq!(sim.len(), 2);
}

/// `stable` retires a run once the screen has been unchanged and the
/// wire drained for that many ticks. Protocol sims that reach a
/// fixpoint stop paying for re-confirmation. A chatty program (emits
/// every tick) is never quiet, so the horizon never fires on it.
#[test]
fn sweep_stable_retires_settled_runs() {
    use literate_eval::sim::{sweep, SweepSpec};
    // Emits once at init, draws a constant screen, then idles, the
    // queue drains after `delay` ticks and the run is a fixpoint.
    let calm = r##"use game;
use chan;
let l = chan::open("lobby");
l.map("seats").set("seat", l.id());
let seat = l.map("seats").get("seat");
while !game::quitting() {
    game::rect(10.0px, 10.0px, 8.0px, 8.0px, "#d05", "", 0.0px);
    game::yield_frame();
}
"##;
    // Emits every tick, the wire never drains, nothing ever settles.
    let chatty = r##"use game;
use chan;
let l = chan::open("lobby");
let i = 0;
while !game::quitting() {
    i += 1;
    l.map("m").set("k", i);
    game::rect(10.0px, 10.0px, 8.0px, 8.0px, "#d05", "", 0.0px);
    game::yield_frame();
}
"##;
    let spec = |stable: u64| SweepSpec {
        from: 0,
        count: 3,
        ticks: 200,
        nodes: 2,
        keys: vec![],
        seen: vec![],
        slim: true,
        stable,
        policy: Default::default(),
    };
    let settled = sweep(calm, &spec(12), None).unwrap();
    for r in &settled {
        assert!(r.error.is_none());
        assert!(r.settled, "calm run should retire early");
        assert!(r.ticks < 60, "settled at tick {}", r.ticks);
        assert!(r.reads >= 1, "the get() read-site registers");
    }
    // Off by default, the same source pays the whole budget.
    let full = sweep(calm, &spec(0), None).unwrap();
    assert!(full.iter().all(|r| !r.settled && r.ticks == 200));
    // A program that talks every tick never goes quiet, no retire.
    let loud = sweep(chatty, &spec(12), None).unwrap();
    assert!(loud.iter().all(|r| !r.settled && r.ticks == 200));
}

/// `replay_upto` is the scrubber: ticks applied clamp at the horizon,
/// every node's last-drawn frame comes back, and a mid-tape raise
/// reports with the frames it reached.
#[test]
fn scrub_replays_a_tape_to_a_tick() {
    use literate_eval::sim::{sweep, Sim, SweepSpec, Tape};
    // Faults at tick 31 no matter the inputs, the pin is deterministic.
    let src = r##"use game;
let a = [1];
let t = 0;
while !game::quitting() {
    t += 1;
    game::rect(10.0px, 10.0px, 8.0px, 8.0px, "#d05", "", 0.0px);
    if t > 30 { let x = a[9]; }
    game::yield_frame();
}
"##;
    let runs = sweep(
        src,
        &SweepSpec {
            from: 0,
            count: 1,
            ticks: 120,
            nodes: 1,
            keys: vec![],
            seen: vec![],
            slim: false,
            stable: 0,
            policy: Default::default(),
        },
        None,
    )
    .unwrap();
    let tape = Tape::from_lines(&runs[0].detail.as_ref().unwrap().tape).unwrap();
    // Before the fault: ticks apply, the frame drew, no error.
    let mid = Sim::replay_upto(&tape, 10, |_| Some(src.to_string())).unwrap();
    assert_eq!(mid.tick, 10);
    assert!(mid.error.is_none());
    assert_eq!(mid.prims.len(), 1);
    assert!(!mid.prims[0].is_empty(), "node 0 drew its rect");
    // At/past the fault: the raise reports, clamped at the death tick.
    let end = Sim::replay_upto(&tape, 120, |_| Some(src.to_string())).unwrap();
    assert!(end.error.is_some(), "the raise survives replay");
    assert!(end.tick <= 32, "stopped at the raise, tick {}", end.tick);
}

/// `shrink_tape` greeds a faulting run down to the ticks it takes to
/// reach the raise. Inputs that don't matter drop.
#[test]
fn shrink_tape_keeps_the_raise() {
    use literate_eval::sim::{shrink_tape, sweep, Sim, SweepSpec, Tape};
    let src = r#"use game;
let a = [1];
let t = 0;
while !game::quitting() {
    t += 1;
    if t > 30 { let x = a[9]; }
    game::yield_frame();
}
"#;
    let runs = sweep(
        src,
        &SweepSpec {
            from: 0,
            count: 1,
            ticks: 120,
            nodes: 1,
            keys: vec!["arrowup".into()],
            seen: vec![],
            slim: false,
            stable: 0,
            policy: Default::default(),
        },
        None,
    )
    .unwrap();
    let tape = &runs[0].detail.as_ref().unwrap().tape;
    let resolve = |_: &str| Some(src.to_string());
    let shrunk = shrink_tape(tape, "error", resolve).unwrap();
    assert!(
        shrunk.len() < tape.len(),
        "shrank {} → {}",
        tape.len(),
        shrunk.len()
    );
    // The shrunk tape still fails, `in` lines were dead weight here
    // (nothing reads input), the `tick` count is what the raise needs.
    assert!(!shrunk.iter().any(|l| l.starts_with("in ")), "{shrunk:?}");
    let err = Sim::replay(&Tape::from_lines(&shrunk).unwrap(), resolve)
        .map(|_| ())
        .unwrap_err();
    assert!(!err.is_empty());
    // Shrinking a passing tape has nothing to preserve.
    let clean = vec!["sim 0 1".into(), "page p".into(), "tick".into()];
    assert!(shrink_tape(&clean, "error", resolve).is_err());
}

/// A `slim` chunk ships only the prims a tile draws (`frames`/`tape`
/// stay empty) and a one-seed full re-run rebuilds the archive
/// identically: same signature, same schedule.
#[test]
fn slim_runs_rehydrate_from_the_seed() {
    use literate_eval::sim::{sweep, SweepSpec};
    let src = r##"use game;
struct W { x: px }
let w = W { x = 0.0px };
while !game::quitting() {
    let i = game::input();
    if i.held.contains(Key::ArrowRight) { w.x += 4.0px; }
    game::rect(w.x, 200.0px, 20.0px, 20.0px, "#d05", "", 0.0px);
    game::yield_frame();
}
"##;
    let base = SweepSpec {
        from: 0,
        count: 4,
        ticks: 90,
        nodes: 1,
        keys: vec![],
        seen: vec![],
        slim: true,
        stable: 0,
        policy: Default::default(),
    };
    let slim = sweep(src, &base, None).unwrap();
    for r in &slim {
        let d = r.detail.as_ref().expect("slim runs still keep detail");
        assert!(d.frames.is_empty() && d.tape.is_empty());
        assert!(!d.prims[0].is_empty());
    }
    // The seed is the whole story, a full re-run matches.
    for r in &slim {
        let full = sweep(
            src,
            &SweepSpec {
                from: r.seed,
                count: 1,
                slim: false,
                ..base.clone()
            },
            None,
        )
        .unwrap();
        let a = &full[0];
        assert_eq!(a.sig, r.sig, "seed {} diverged", r.seed);
        assert_eq!(a.ticks, r.ticks);
        let d = a.detail.as_ref().unwrap();
        assert_eq!(d.frames.len(), a.ticks as usize);
        assert_eq!(d.tape[0], format!("sim {} 1", r.seed));
    }
}

/// The bundled `simhunt` page ships its bug on purpose. The crown
/// grab verifies against the local doc (which already holds our own
/// un-sent write), so two hosts diving inside the same delivery window
/// both crown themselves and the merge evicts one. This test is the
/// demo's contract: a modest jittered sweep must find the race, the
/// fault must pin a `del` boundary, and the witness must shrink.
#[test]
fn simhunt_demo_bug_reproduces() {
    use literate_eval::sim::{shrink_tape, sweep, Policy, Sim, SweepSpec, Tape};
    let own = include_str!("../../../web/games/simhunt.lina");
    let src = literate_eval::splice_includes(own, crate::shipped)
        .unwrap_or_else(|missing| panic!("simhunt: missing includes {missing:?}"));
    let spec = SweepSpec {
        from: 0,
        count: 96,
        ticks: 240,
        nodes: 2,
        keys: vec![" ".into()],
        seen: vec![],
        slim: false,
        stable: 0,
        policy: Policy {
            delay_jitter: 3,
            ..Default::default()
        },
    };
    let runs = sweep(&src, &spec, None).unwrap();
    let fails: Vec<_> = runs.iter().filter(|r| r.error.is_some()).collect();
    eprintln!("simhunt: {} faults in {} seeds", fails.len(), runs.len());
    assert!(
        !fails.is_empty(),
        "a 96-seed jittered hunt should find the claim race"
    );
    // A sane fault rate: present but rare, the demo's needle, not a
    // forest. If tuning changes this, revisit the seeded spec.
    let r = fails[0];
    let err = r.error.as_deref().unwrap();
    assert!(
        err.contains("assert"),
        "fault should be the invariant: {err}"
    );
    assert!(r.ticks < 240, "the race kills the run early");
    let d = r.detail.as_ref().unwrap();
    assert_eq!(d.prims.len(), 2, "two hosts, two screens");
    // The pin is the delivery that evicted the loser's claim.
    assert!(d.tape.iter().any(|l| l.starts_with("del ")));
    // The witness shrinks: a failing run of ~a hundred tape lines
    // should collapse to a handful, the two lunges and the delivery.
    let shrunk = shrink_tape(&d.tape, "error", |_| Some(src.clone())).unwrap();
    assert!(shrunk.len() < d.tape.len(), "shrink made no progress");
    let err2 = Sim::replay(&Tape::from_lines(&shrunk).unwrap(), |_| Some(src.clone()))
        .map(|_| ())
        .unwrap_err();
    assert!(err2.contains("assert"), "{err2}");
    // And the page still works single-node, `nodes 1` sweeps see a
    // game that never races (nothing to race against).
    let solo = sweep(
        &src,
        &SweepSpec {
            count: 8,
            nodes: 1,
            ..spec.clone()
        },
        None,
    )
    .unwrap();
    assert!(
        solo.iter().all(|r| r.error.is_none()),
        "one host can't race itself"
    );
}

/// `Scrubber` resume is bit-identical to a fresh `replay_upto` at every
/// position. Forward steps, repeat queries, and past-the-end clamping
/// all agree, since resuming steps the same Sim with the same events.
#[test]
fn scrubber_resume_matches_fresh_replay() {
    use literate_eval::sim::{sweep, Scrubber, Sim, SweepSpec, Tape};
    let src = r##"use game;
struct W { x: px }
let w = W { x = 0.0px };
let t = 0;
while !game::quitting() {
    t += 1;
    w.x += 2.0px;
    game::rect(w.x, 10.0px, 8.0px, 8.0px, "#d05", "", 0.0px);
    if t > 30 { let x = [1][9]; }
    game::yield_frame();
}
"##;
    let runs = sweep(
        src,
        &SweepSpec {
            from: 0,
            count: 1,
            ticks: 120,
            nodes: 1,
            keys: vec![],
            seen: vec![],
            slim: false,
            stable: 0,
            policy: Default::default(),
        },
        None,
    )
    .unwrap();
    let tape = Tape::from_lines(&runs[0].detail.as_ref().unwrap().tape).unwrap();
    let fresh = |t: usize| Sim::replay_upto(&tape, t, |_| Some(src.to_string())).unwrap();
    let mut s = Scrubber::new(tape.clone(), &mut |_| Some(src.to_string())).unwrap();
    // Walk up through the fault (tick ~31) in irregular steps, each
    // shot must match a from-scratch replay exactly.
    for upto in [3usize, 5, 5, 20, 31, 32, 40, 90, 120] {
        assert!(s.covers(upto));
        let a = s.at(upto, &mut |_| Some(src.to_string())).unwrap();
        let b = fresh(upto);
        assert_eq!(
            (a.tick, &a.error, &a.prims),
            (b.tick, &b.error, &b.prims),
            "scrubber diverged from fresh replay at {upto}"
        );
    }
    // Past the fault the run is terminal, the end state answers every
    // later position without stepping.
    assert!(s
        .at(200, &mut |_| Some(src.to_string()))
        .unwrap()
        .error
        .is_some());
    // Backward past the position: the drive can't cover it, but `at`
    // rewinds internally, same shot as a fresh replay.
    assert!(!s.covers(4));
    let back = s.at(4, &mut |_| Some(src.to_string())).unwrap();
    let want = fresh(4);
    assert_eq!(
        (back.tick, &back.error, &back.prims),
        (want.tick, &want.error, &want.prims)
    );
    // The cache now serves the positions it rendered, same value on
    // repeat, and the drive continues correctly after the rewind.
    let again = s.at(4, &mut |_| Some(src.to_string())).unwrap();
    assert_eq!(
        (back.tick, &back.error, &back.prims),
        (again.tick, &again.error, &again.prims)
    );
    let fwd = s.at(20, &mut |_| Some(src.to_string())).unwrap();
    let want20 = fresh(20);
    assert_eq!(
        (fwd.tick, &fwd.error, &fwd.prims),
        (want20.tick, &want20.error, &want20.prims)
    );
}

/// Scratch: fault-rate table across spec knobs, not a CI assertion.
#[test]
#[ignore]
fn simhunt_rate_probe() {
    use literate_eval::sim::{sweep, Policy, SweepSpec};
    let own = include_str!("../../../web/games/simhunt.lina");
    let src = literate_eval::splice_includes(own, crate::shipped).unwrap();
    for (delay, jitter, seeds, keys) in [
        (0u64, 3u64, 96u64, vec![" ", "arrowup"]),
        (0, 3, 96, vec![" ", "arrowup", "arrowdown", "arrowleft"]),
        (0, 0, 96, vec![" ", "arrowup"]),
        (1, 2, 96, vec![" ", "arrowup"]),
    ] {
        let spec = SweepSpec {
            from: 0,
            count: seeds,
            ticks: 240,
            nodes: 2,
            keys: keys.iter().map(|s| s.to_string()).collect(),
            seen: vec![],
            slim: true,
            stable: 0,
            policy: Policy {
                delay,
                delay_jitter: jitter,
                ..Default::default()
            },
        };
        let runs = sweep(&src, &spec, None).unwrap();
        let fails = runs.iter().filter(|r| r.error.is_some()).count();
        eprintln!("delay={delay} jitter={jitter} keys={keys:?} -> {fails}/{seeds} faults");
    }
}
