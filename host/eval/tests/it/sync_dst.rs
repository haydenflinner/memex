//! The sync protocol model (🧪/sync-dst phase A) under host/eval's own
//! deterministic tools. `web/lessons/sync-dst.mimas` is a game page: its
//! world is three bodies, a keeper and a frame queue, and every action
//! of `acts()` is one scheduler choice. The AFL-style fuzzer and
//! Go-Explore drive it unchanged, with one held key per action; a
//! broken invariant panics in `tick`, so it surfaces as a fault with a
//! tape the fuzzer has already shrunk.
//!
//! Run one test at a time under the lock, perf profile:
//! `tools/build-lock cargo test -p literate-eval --no-default-features
//! --features gen --profile perf --test it -- sync_dst::`.
//! `SYNC_DST_BUDGET` scales the campaigns (default fits the 5-minute
//! hold) and `SYNC_DST_SEED` reseeds them.

use literate_eval::explore::{Action, Spec, Strategy};
use literate_eval::fuzz::{Find, FuzzSpec, GameFuzzer};

/// The page source with the checks cut, `CFG` set and the demo off:
/// the fuzz target. `cfg` is a Mimas expression (`AS_RUST`, `FIXED`).
fn target(cfg: &str) -> String {
    let own = include_str!("../../../web/lessons/sync-dst.lina");
    let cut = own.find("# the checks").expect("checks heading");
    let tail = own.find("game_loop(start(0)").expect("game loop");
    let own = format!("{}{}", &own[..cut], &own[tail..])
        .replace("const CFG = AS_RUST", &format!("const CFG = {cfg}"))
        .replace("const DEMO = true", "const DEMO = false");
    literate_eval::splice_includes(&own, crate::shipped)
        .unwrap_or_else(|m| panic!("sync-dst: missing includes {m:?}"))
}

/// The model's own text: from the sync-kit splice to the page end.
fn own_range(src: &str) -> std::ops::Range<usize> {
    let at = src.find("page: sync-kit").expect("sync-kit mark");
    let start = src[..at].rfind('\n').map_or(0, |i| i + 1);
    start..src.len()
}

/// The action alphabet, `acts()` in sync-world: a letter per action,
/// a digit per body, and `z` (settle).
fn act_names() -> Vec<String> {
    let mut out = Vec::new();
    for c in ["s", "r", "d", "l", "t", "g", "c", "h", "k", "w", "e", "p", "m", "v", "f", "1", "2", "3", "4", "a", "b", "x", "y"] {
        for b in 0..3 {
            out.push(format!("{c}{b}"));
        }
    }
    out.push("z".into());
    out
}

fn actions() -> Vec<Action> {
    act_names().into_iter().map(|a| Action::Keys(vec![a])).collect()
}

fn tape_of(names: &[&str]) -> Vec<usize> {
    let all = act_names();
    names
        .iter()
        .map(|n| all.iter().position(|a| a == n).unwrap_or_else(|| panic!("no action {n}")))
        .collect()
}

fn names_of(tape: &[usize]) -> Vec<String> {
    let all = act_names();
    tape.iter().map(|&i| all[i % all.len()].clone()).collect()
}

fn replay(src: &str, names: &[&str]) -> Result<(), String> {
    literate_eval::explore::replay(src, &actions(), &tape_of(names), 1, 0, literate_eval::game::Secs(1.0 / 60.0)).map(|_| ())
}

fn budget(default: usize) -> usize {
    std::env::var("SYNC_DST_BUDGET")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// One AFL campaign of `evals` candidate evaluations, stepped so the
/// fuzzer stays in its main phase: `fuzz()` would go on to trim every
/// corpus entry and rebuild the MC/DC report twice, which on this page
/// costs minutes. Faults are shrunk as they are found (`shrink_find`).
fn campaign(label: &str, cfg: &str, seed: u64, evals: usize) -> Vec<Find> {
    let src = target(cfg);
    let seed = std::env::var("SYNC_DST_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(seed);
    let spec = FuzzSpec {
        actions: actions(),
        hold: 1,
        budget: evals * 4,
        seed,
        max_len: 32,
        nodraw: true,
        ..Default::default()
    };
    let t = std::time::Instant::now();
    let mut f = GameFuzzer::new(&src, Some(own_range(&src)), &spec).unwrap();
    let mut faults: Vec<Find> = Vec::new();
    let mut last = None;
    let mut done = 0;
    let (mut items, mut states, mut finds) = (0, 0, 0);
    while done < evals {
        let c = f.step(200.min(evals - done));
        done += c.evals.max(1);
        finds += c.finds.len();
        items = c.items;
        states = c.states;
        faults.extend(c.faults);
        if c.report.is_some() {
            last = c.report;
        }
        if c.done {
            break;
        }
    }
    eprintln!("{label}: {:?} evals={done} items={items} states={states} finds={finds} faults={}", t.elapsed(), faults.len());
    if let Some(r) = last {
        let s = &r.summary;
        eprintln!(
            "  coverage: stmt {}/{} branch {}/{} mcdc {}/{}",
            s.stmt.hit, s.stmt.total, s.branch.hit, s.branch.total, s.mcdc.hit, s.mcdc.total
        );
    }
    for x in &faults {
        eprintln!("  {} <- {:?}", x.item, names_of(&x.tape));
        if x.item.contains("yield_frame") {
            eprintln!("    genes: {:?}", x.genes);
        }
    }
    faults
}

/// The page's own checks pass: the regression tapes as `check` lines.
// r[verify sync.model.keeper]
// r[verify sync.model.body]
#[test]
fn sync_dst_page_checks() {
    let own = include_str!("../../../web/lessons/sync-dst.lina");
    let src = literate_eval::splice_includes(own, crate::shipped).unwrap();
    let rep = literate_eval::run_source(&src);
    assert!(rep.compile_error.is_none(), "{:?}", rep.compile_error);
    let bad: Vec<_> = rep.results.iter().filter(|r| !r.ok).map(|r| r.message.clone()).collect();
    assert!(bad.is_empty(), "failing checks: {bad:#?}");
    assert!(rep.check_count() >= 12, "checks ran: {}", rep.check_count());
}

/// The regression tapes as faults on the game: what the Rust does
/// today breaks the named invariant, the fixed switches do not.
// r[verify sync.model.stuck]
// r[verify sync.model.frames]
// r[verify sync.model.ids]
#[test]
fn sync_dst_regression_tapes() {
    let was = target("PHASE_A");
    let rust = target("AS_RUST");
    let fixed = target("FIXED");
    let stray = ["p0", "s0"];
    let e = replay(&was, &stray).unwrap_err();
    assert!(e.contains("stray-name: @devon/comic-twins-1 -> p0"), "{e}");
    replay(&fixed, &stray).unwrap();
    replay(&rust, &stray).unwrap();

    let stuck = target("Cfg { born_new = true, ..AS_RUST }");
    let e = replay(&stuck, &["w2", "12", "z"]).unwrap_err();
    assert!(e.contains("stuck: b2 p0"), "{e}");

    let torn = target("Cfg { cancel_safe = false, ..AS_RUST }");
    let e = replay(&torn, &["e0", "t0", "g0"]).unwrap_err();
    assert!(e.contains("desync: link 0"), "{e}");
    replay(&rust, &["e0", "t0", "g0", "z"]).unwrap();

    let reuse = ["e0", "s0", "r0", "r0", "k0", "w0", "e0"];
    let e = replay(&was, &reuse).unwrap_err();
    assert!(e.contains("id-reuse: op 0.3 on p0"), "{e}");
    replay(&rust, &reuse).unwrap();
}

/// The protocol audit's lost writes (2026-11-23), the page's `RACE`,
/// `POS_FIRST`, `STASHED`, `HALF` and `MISPAIRED` tapes: each breaks an
/// invariant under `AUDIT` (the Rust at c1c953a3) and none under `FIXED`.
// r[verify sync.pos.safe]
// r[verify sync.compact.current]
// r[verify wire.answered]
#[test]
fn sync_dst_audit_tapes() {
    let audit = target("AUDIT");
    let fixed = target("FIXED");
    let tapes: [(&[&str], &str); 5] = [
        (&["40", "41", "z", "e0", "s0", "m1", "s1", "r1", "r1", "s1", "r1", "r1", "s1", "w2", "42", "z"], "unsent: b0 p2"),
        (&["e0", "s0", "r1", "k1", "w1", "z"], "diverged: p0 b0 b1"),
        (&["k0", "e1", "s1", "w0", "s0", "s0", "r0", "k0", "w0", "z"], "lost: b0 p0"),
        (&["w2", "12", "z", "v2", "b0", "s0", "s0", "r2", "k2", "w2", "z"], "diverged: p0 b0 b2"),
        (
            &[
                "40", "41", "z", "x1", "s1", "c0", "h0", "s0", "s0", "s0", "s0", "x1", "s1", "e0", "s0", "x1", "s1", "e0",
                "s0", "r0", "r0", "r0", "r0", "r0", "x1", "s1", "c0", "h0", "z",
            ],
            "unsent: b0 p2",
        ),
    ];
    for (tape, want) in tapes {
        let e = replay(&audit, tape).unwrap_err();
        assert!(e.contains(want), "{tape:?}: {e}");
        replay(&fixed, tape).unwrap_or_else(|e| panic!("fixed {tape:?}: {e}"));
    }
}

/// The AFL-style campaign on the Rust as it is: which invariants a
/// coverage-guided search still breaks, each with its shrunk tape.
/// `AS_RUST` moves as fixes land, so this prints and does not assert.
#[test]
fn sync_dst_fuzz_as_rust() {
    campaign("as-rust", "AS_RUST", 1, budget(12000));
}

/// The Rust as phase A found it: the stray publish sits one action
/// from the start, so the search must find it.
#[test]
fn sync_dst_fuzz_phase_a() {
    let faults = campaign("phase-a", "PHASE_A", 4, budget(12000));
    assert!(!faults.is_empty(), "the stray publish is one action away");
}

/// The same campaign with every known bug switched to its fix: any
/// fault here is a new finding (or a model bug), printed with its tape.
#[test]
fn sync_dst_fuzz_fixed() {
    campaign("fixed", "FIXED", 2, budget(12000));
}

/// Go-Explore over the model (fixed by default), cells keyed on the queue depth and
/// the ops made and acked, so the archive spreads over schedules.
#[test]
fn sync_dst_goexplore() {
    // `SYNC_DST_CFG` picks the switches, e.g. the deep campaign's.
    let cfg = std::env::var("SYNC_DST_CFG").unwrap_or_else(|_| "FIXED".into());
    let src = target(&cfg);
    let spec = Spec {
        actions: actions(),
        hold: 1,
        depth: 24,
        budget: budget(40000),
        seed: 3,
        strategy: Strategy::GoExplore,
        cells: vec!["count:w.w.q.*".into(), "count:w.w.made.*".into(), "count:w.w.acked.*".into()],
        nodraw: true,
        ..Default::default()
    };
    let ex = literate_eval::explore::explore(&src, Some(own_range(&src)), &spec).unwrap();
    let s = &ex.report.summary;
    eprintln!(
        "goexplore: expanded={} states={} cells={} witnesses={} faults={} stmt={}/{} branch={}/{} mcdc={}/{}",
        ex.expanded,
        ex.states,
        ex.cells,
        ex.witnesses.len(),
        ex.faults.len(),
        s.stmt.hit,
        s.stmt.total,
        s.branch.hit,
        s.branch.total,
        s.mcdc.hit,
        s.mcdc.total
    );
    for w in &ex.faults {
        eprintln!("  {} <- {:?}", w.item, names_of(&w.tape));
    }
}

/// Where an instrumented frame's time goes (the fuzzer's unit of work):
/// the frame itself, the coverage hits, the comparison log, the snapshot.
#[test]
fn sync_dst_frame_cost() {
    use literate_eval::game::{Game, Input, Key};
    let src = target("FIXED");
    let plan = literate_eval::coverage::instrument(&src, Some(own_range(&src))).unwrap();
    let mut g = Game::compile_cov(&plan).unwrap();
    let names = act_names();
    let (mut tf, mut th, mut tc, mut ts) = (0.0, 0.0, 0.0, 0.0);
    let mut s: u64 = 12345;
    for _ in 0..64 {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let a = names[(s >> 33) as usize % (names.len() - 1)].clone();
        let inp = Input { dt: 1.0 / 60.0, held: vec![Key::from_dom(&a)], ..Default::default() };
        let t = std::time::Instant::now();
        let _ = g.feed_and_frame(inp, vec![]);
        tf += t.elapsed().as_secs_f64();
        let t = std::time::Instant::now();
        let _ = g.take_hits();
        th += t.elapsed().as_secs_f64();
        let t = std::time::Instant::now();
        let _ = g.take_cmps();
        tc += t.elapsed().as_secs_f64();
        let t = std::time::Instant::now();
        let _ = g.snapshot();
        ts += t.elapsed().as_secs_f64();
    }
    eprintln!("64 frames: frame={tf:.3}s take_hits={th:.3}s take_cmps={tc:.3}s snapshot={ts:.3}s");
}

/// Random 32-action tapes on the instrumented page under the host's
/// 1M-op frame budget: how many run out of ops (a settle that grew
/// too costly for one frame) rather than finishing or faulting.
#[test]
fn sync_dst_budget_sweep() {
    use literate_eval::game::{Game, Input, Key};
    let src = target("FIXED");
    let plan = literate_eval::coverage::instrument(&src, Some(own_range(&src))).unwrap();
    let names = act_names();
    let mut s: u64 = 99;
    let (mut over, mut faults) = (0, 0);
    for _ in 0..150 {
        let mut g = Game::compile_cov(&plan).unwrap();
        g.set_nodraw(true);
        let mut tape = Vec::new();
        for _ in 0..32 {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            tape.push(names[(s >> 33) as usize % names.len()].clone());
        }
        for a in &tape {
            let inp = Input { dt: 1.0 / 60.0, held: vec![Key::from_dom(&a)], ..Default::default() };
            if let Err(e) = g.feed_and_frame(inp, vec![]) {
                if e.contains("without yield_frame") {
                    over += 1;
                    eprintln!("over budget: {tape:?}");
                } else {
                    faults += 1;
                    eprintln!("fault {}: {tape:?}", e.lines().next().unwrap_or(""));
                }
                break;
            }
        }
    }
    eprintln!("150 tapes: {over} over the frame budget, {faults} faults");
    assert_eq!(over, 0);
}


/// One body holding an edit key for many frames, then a settle: the
/// worst case for one frame's ops. `MAXOPS` must keep it under the
/// host's 1M-op frame budget on the instrumented page.
#[test]
fn sync_dst_long_hold_settles_in_one_frame() {
    use literate_eval::game::{Game, Input, Key};
    let src = target("AS_RUST");
    let plan = literate_eval::coverage::instrument(&src, Some(own_range(&src))).unwrap();
    let mut g = Game::compile_cov(&plan).unwrap();
    g.set_nodraw(true);
    let inp = |a: &str| Input { dt: 1.0 / 60.0, held: vec![Key::from_dom(a)], ..Default::default() };
    for _ in 0..40 {
        g.feed_and_frame(inp("e1"), vec![]).unwrap();
    }
    for _ in 0..40 {
        g.feed_and_frame(inp("e0"), vec![]).unwrap();
    }
    g.feed_and_frame(inp("z"), vec![]).unwrap();
}
