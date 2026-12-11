//! The keeper's transport model (`web/lessons/sync-pipe-dst.mimas`)
//! under host/eval's deterministic tools. The world carries the
//! frames of `keeper_step` through the relay's shared pipes (`SHARED`,
//! the transport today) or through one socket and one bounded queue
//! per visitor (`CARRIER`, the proposed fix). Every action of `acts()`
//! is one scheduler choice, so the AFL-style fuzzer and Go-Explore
//! drive the game page unchanged. A broken property panics in `tick`
//! and surfaces as a fault with a shrunk tape.
//!
//! The pages are read from disk at run time, so a page edit needs no
//! rebuild. Run one test at a time under the lock, perf profile:
//! `tools/build-lock cargo test -p literate-eval --no-default-features
//! --features gen --profile perf --test it -- sync_pipe::`.
//! `SYNC_PIPE_BUDGET` scales the campaigns and `SYNC_PIPE_SEED`
//! reseeds them. `SYNC_PIPE_PROBE=<file>` appends the file's `check`
//! lines to the world and prints each result (`sync_pipe_probe`).

use literate_eval::explore::{Action, Spec, Strategy};
use literate_eval::fuzz::{Find, FuzzSpec, GameFuzzer};

fn page(name: &str) -> String {
    crate::shipped(name).unwrap_or_else(|| panic!("no page {name}"))
}

/// The game page with the checks cut, `NET` set and the demo off: the
/// fuzz target. `net` is a Mimas expression (`CARRIER`, `SHARED`).
fn target(net: &str) -> String {
    let own = page("sync-pipe-dst");
    let cut = own.find("# the checks").expect("checks heading");
    let tail = own.find("game_loop(start(0)").expect("game loop");
    let own = format!("{}{}", &own[..cut], &own[tail..])
        .replace("const NET = CARRIER", &format!("const NET = {net}"))
        .replace("const DEMO = true", "const DEMO = false");
    literate_eval::splice_includes(&own, crate::shipped)
        .unwrap_or_else(|m| panic!("sync-pipe-dst: missing includes {m:?}"))
}

/// The model's own text: from the sync-kit splice to the page end, so
/// coverage also rewards new paths through `keeper_step`.
fn own_range(src: &str) -> std::ops::Range<usize> {
    let at = src.find("page: sync-kit").expect("sync-kit mark");
    let start = src[..at].rfind('\n').map_or(0, |i| i + 1);
    start..src.len()
}

/// The action alphabet, `acts()` in sync-pipe.
fn act_names() -> Vec<String> {
    let mut out = Vec::new();
    for c in ["d", "m", "g", "x"] {
        for v in 0..4 {
            out.push(format!("{c}{v}"));
        }
    }
    for c in ["b", "k", "r", "p", "t", "z"] {
        out.push(c.into());
    }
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

/// A find's genes as a tape `replay` reproduces: a gene that holds its
/// key for `n` frames acts `n` times, once per frame.
fn tape_of_genes(genes: &[literate_eval::fuzz::Gene]) -> Vec<String> {
    let all = act_names();
    let mut out = Vec::new();
    for g in genes {
        for _ in 0..g.hold.max(1) {
            out.push(all[g.action as usize % all.len()].clone());
        }
    }
    out
}

fn replay(src: &str, names: &[&str]) -> Result<(), String> {
    literate_eval::explore::replay(src, &actions(), &tape_of(names), 1, 0, literate_eval::game::Secs(1.0 / 60.0)).map(|_| ())
}

fn budget(default: usize) -> usize {
    std::env::var("SYNC_PIPE_BUDGET").ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn seed(default: u64) -> u64 {
    std::env::var("SYNC_PIPE_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// One AFL campaign of `evals` candidate evaluations, stepped so the
/// fuzzer stays in its main phase (see `sync_dst::campaign`). Faults
/// are shrunk as they are found.
fn campaign(label: &str, net: &str, seed0: u64, evals: usize) -> Vec<Find> {
    let src = target(net);
    let spec = FuzzSpec {
        actions: actions(),
        hold: 1,
        budget: evals * 4,
        seed: seed(seed0),
        max_len: 32,
        nodraw: true,
        ..Default::default()
    };
    let t = std::time::Instant::now();
    let mut f = GameFuzzer::new(&src, Some(own_range(&src)), &spec).unwrap();
    let mut faults: Vec<Find> = Vec::new();
    let mut done = 0;
    let (mut items, mut states) = (0, 0);
    while done < evals {
        let c = f.step(200.min(evals - done));
        done += c.evals.max(1);
        items = c.items;
        states = c.states;
        faults.extend(c.faults);
        if c.done {
            break;
        }
    }
    eprintln!("{label}: {:?} evals={done} items={items} states={states} faults={}", t.elapsed(), faults.len());
    for x in &faults {
        eprintln!("  {} <- {:?}", x.item, tape_of_genes(&x.genes));
    }
    faults
}

/// Go-Explore over one config, cells keyed on the frames in flight,
/// the drops and the admitted visitors, so the archive spreads over
/// schedules rather than repeating one.
fn goexplore(label: &str, net: &str, evals: usize) -> Vec<String> {
    let src = target(net);
    let spec = Spec {
        actions: actions(),
        hold: 1,
        depth: 24,
        budget: evals,
        seed: seed(3),
        strategy: Strategy::GoExplore,
        cells: vec![
            "count:w.w.up.*".into(),
            "count:w.w.down.*".into(),
            "count:w.w.lost.*".into(),
            "count:w.w.stuck.*".into(),
            "sum:w.w.vs.*.tries".into(),
        ],
        nodraw: true,
        ..Default::default()
    };
    let t = std::time::Instant::now();
    let ex = literate_eval::explore::explore(&src, Some(own_range(&src)), &spec).unwrap();
    eprintln!(
        "{label} goexplore: {:?} expanded={} states={} cells={} faults={}",
        t.elapsed(),
        ex.expanded,
        ex.states,
        ex.cells,
        ex.faults.len()
    );
    let mut out = Vec::new();
    for w in &ex.faults {
        eprintln!("  {} <- {:?}", w.item, names_of(&w.tape));
        out.push(w.item.clone());
    }
    out
}

/// The page's own checks pass: the regression tapes and the result
/// table as `check` lines.
#[test]
fn sync_pipe_page_checks() {
    let src = literate_eval::splice_includes(&page("sync-pipe-dst"), crate::shipped).unwrap();
    let rep = literate_eval::run_source(&src);
    assert!(rep.compile_error.is_none(), "{:?}", rep.compile_error);
    let bad: Vec<_> = rep.results.iter().filter(|r| !r.ok).map(|r| r.message.clone()).collect();
    assert!(bad.is_empty(), "failing checks: {bad:#?}");
    assert!(rep.check_count() >= 10, "checks ran: {}", rep.check_count());
}

/// `SYNC_PIPE_PROBE=<file>`: the world page plus the file's lines, each
/// check's result printed. A tool for reading the model, not a test.
#[test]
fn sync_pipe_probe() {
    // `SYNC_PIPE_REPLAY=NET:a,b,c` replays one tape on the game page.
    if let Ok(spec) = std::env::var("SYNC_PIPE_REPLAY") {
        let (net, tape) = spec.split_once(':').unwrap();
        let names: Vec<&str> = tape.split(',').collect();
        eprintln!("replay {net} {names:?}: {:?}", replay(&target(net), &names));
    }
    let Ok(path) = std::env::var("SYNC_PIPE_PROBE") else { return };
    let extra = std::fs::read_to_string(&path).unwrap();
    let own = format!("{}\n{}", page("sync-pipe"), extra);
    let src = literate_eval::splice_includes(&own, crate::shipped).unwrap();
    let rep = literate_eval::run_source(&src);
    if let Some(e) = &rep.compile_error {
        panic!("compile: {e}");
    }
    for r in &rep.results {
        eprintln!("{} {}", if r.ok { "ok  " } else { "FAIL" }, r.message);
    }
}

/// The page's tapes, in the order of its result table.
const STALL: &[&str] = &["b", "z", "x1", "p", "p", "z", "p", "p", "z"];
const BURST: &[&str] = &["b", "z"];
const FAN: &[&str] = &["b", "z", "p", "z"];
const SQUEEZE: &[&str] = &["d0", "z", "d1", "m1", "k", "r", "p", "p", "p", "m0", "m0", "m0", "g1", "m1", "z"];
const SLOW: &[&str] = &["b", "t", "t", "t", "t", "t", "t", "t", "t", "t", "t", "t", "t", "t", "t", "t", "t", "t", "t", "z"];

/// The regression tapes as faults on the game page: per config and
/// tape, the first violation the page panics on (`None`: it passes).
/// The game panics on the first broken property, so each entry names
/// that one; the page's `row` checks pin the whole table.
// r[verify keeper.carrier.isolation]
// r[verify keeper.carrier.admission]
#[test]
fn sync_pipe_regression_tapes() {
    let table: [(&str, [Option<&str>; 5]); 5] = [
        ("CARRIER", [None, None, None, None, None]),
        ("CARRIER_HELD", [Some("P1 isolation: v2"), None, None, None, None]),
        ("SHARED", [Some("P1 isolation: v0"), None, Some("P1 isolation: v2"), Some("P1 isolation: v0"), Some("P2 admission: v3")]),
        ("SHARED_HELD", [None, None, None, Some("P1 isolation: v1"), Some("P2 admission: v3")]),
        ("SHARED_NORETRY", [Some("P2 admission: v3"), Some("P2 admission: v3"), Some("P2 admission: v3"), Some("P1 isolation: v0"), Some("P2 admission: v3")]),
    ];
    let tapes = [STALL, BURST, FAN, SQUEEZE, SLOW];
    let mut wrong = Vec::new();
    for (net, want) in table {
        let src = target(net);
        for (tape, want) in tapes.iter().zip(want) {
            let got = replay(&src, tape).err();
            let ok = match (want, &got) {
                (None, None) => true,
                (Some(w), Some(e)) => e.contains(w),
                _ => false,
            };
            if !ok {
                wrong.push(format!("{net} {tape:?}: want {want:?}, got {got:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The AFL campaign on the carrier: no fault may be found.
#[test]
fn sync_pipe_fuzz_carrier() {
    let faults = campaign("carrier", "CARRIER", 1, budget(10000));
    assert!(faults.is_empty(), "the carrier broke a property: {:?}", faults.iter().map(|f| &f.item).collect::<Vec<_>>());
}

/// The carrier with the old blocking keeper: a stalled reader stops
/// everyone, so the search must find P1.
#[test]
fn sync_pipe_fuzz_carrier_held() {
    let faults = campaign("carrier held", "CARRIER_HELD", 2, budget(10000));
    assert!(faults.iter().any(|f| f.item.contains("P1 isolation")), "no P1 fault found");
}

/// The shared pipe as it runs today (no hold, `Hi` retried): the
/// fan-out drops at the down pipe, so the search must find P1.
#[test]
fn sync_pipe_fuzz_shared() {
    let faults = campaign("shared", "SHARED", 3, budget(10000));
    assert!(faults.iter().any(|f| f.item.contains("P1 isolation")), "no P1 fault found");
}

/// The shared pipe with the old blocking keeper. Its faults need a full
/// pipe held for many ticks (`SQUEEZE`, `SLOW`); this prints what
/// the search reaches and does not assert.
#[test]
fn sync_pipe_fuzz_shared_held() {
    campaign("shared held", "SHARED_HELD", 4, budget(10000));
}

/// Go-Explore on the carrier: a second search, by cells, that must
/// also find nothing.
#[test]
fn sync_pipe_goexplore_carrier() {
    let faults = goexplore("carrier", "CARRIER", budget(20000));
    assert!(faults.is_empty(), "the carrier broke a property: {faults:?}");
}

/// Go-Explore on the shared pipe with the old blocking keeper, whose
/// cells (frames in the pipes, drops, retries) reward a full pipe.
#[test]
fn sync_pipe_goexplore_shared_held() {
    goexplore("shared held", "SHARED_HELD", budget(20000));
}
