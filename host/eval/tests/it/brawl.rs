//! The sprite-sheet fighter showcase: `brawl.mimas` compiles with the
//! same include splice the app applies (`img`, `game-kit`), plus the
//! `levelSource` arms its `level` cells generate. `brawl_levels.mimas`
//! is baked levelkit output for the seeded arena/keep maps. Generated
//! with an `own` that calls `level(...)`, so it carries the polars
//! dataframe arms the live emit gates out when nothing calls them (the
//! lite sweep worker has no `std::polars`). Regenerate with the levelkit
//! TS helpers when the seed grids change.

use literate_eval::game::{Game, Input, Key};
use lina::vm::Inspect;

/// `w.<tail>.<tail>` through the inspect tree. The game's world is a
/// local named `w` inside `game_loop`'s frame.
fn w_path(g: &mut Game, path: &[&str]) -> Option<Inspect> {
    let mut node = g.vm.local_inspect("w")?;
    for seg in path {
        let fields = match node {
            Inspect::Dict(fs) | Inspect::Instance { fields: fs, .. } => fs,
            _ => return None,
        };
        node = fields.into_iter().find(|(k, _)| k == seg).map(|(_, v)| v)?;
    }
    Some(node)
}

/// The levelkit arms under `check`, `level("arena")` is a real
/// polars frame (collision queries are dataframe filters), and the
/// grid/link/scalar fns answer like the cell's painted map.
#[test]
fn level_accessors_feed_checks() {
    let src = format!(
        "{}\n\
        check pull(level(\"arena\")!, \"tile\")!.len() > 250\n\
        check pull(filter(level(\"arena\")!, col(\"solid\") == lit(1))!, \"x\")!.len() > 200\n\
        check level_grid(\"arena\")!.len() == 14\n\
        check level_grid(\"arena\")![0].len() == 60\n\
        check level_link(\"arena\", \"east\")! == \"keep\"\n\
        check level_link(\"arena\", \"west\")! == \"\"\n\
        check level_link(\"keep\", \"west\")! == \"arena\"\n\
        check level_px(\"arena\")! == 24.0\n",
        include_str!("brawl_levels.lina")
    );
    let rep = literate_eval::run_source(&src);
    assert!(
        rep.ok(),
        "checks failed: {:?}",
        rep.results.iter().filter(|r| !r.ok).collect::<Vec<_>>()
    );
}

fn brawl_src() -> String {
    let own = include_str!("../../../web/games/brawl.lina");
    let spliced = literate_eval::splice_includes(own, crate::shipped)
        .unwrap_or_else(|missing| panic!("brawl: missing includes {missing:?}"));
    format!("{spliced}\n\n{}", include_str!("brawl_levels.lina"))
}

#[test]
fn brawl_compiles_and_frames() {
    let mut g = Game::compile(&brawl_src()).unwrap();
    let input = Input {
        dt: 1.0 / 60.0,
        ..Default::default()
    };
    // Idle + movement + a punch: the level accessors, the sheet-frame
    // sprite names, and the bot all run every frame.
    for i in 0..300 {
        let held = if (60..120).contains(&i) {
            vec![Key::D]
        } else if (150..180).contains(&i) {
            vec![Key::F]
        } else {
            vec![]
        };
        let mut inp = input.clone();
        inp.held = held;
        g.feed_and_frame(inp, vec![]).unwrap();
    }
}

/// The verify rail's coverage pass runs `instrument` → `compile_cov`
/// on the same source. The instrumented build must compile too.
#[test]
fn brawl_compiles_instrumented() {
    let plan = literate_eval::coverage::instrument(&brawl_src(), None).unwrap();
    let mut g = Game::compile_cov(&plan).unwrap();
    g.feed_and_frame(
        Input {
            dt: 1.0 / 60.0,
            ..Default::default()
        },
        vec![],
    )
    .unwrap();
    assert!(!g.take_hits().is_empty(), "probes didn't fire");
}

/// Same call the verify rail's `exploreCov` makes. The browser saw
/// "undefined variable"; reproduce through the full `explore` path.
#[test]
fn brawl_explore_runs() {
    let spec = literate_eval::explore::Spec {
        actions: vec![],
        hold: 4,
        depth: 24,
        beam: 16,
        budget: 4000,
        seed: 0,
        target: None,
        ..Default::default()
    };
    let ex = literate_eval::explore::explore(&brawl_src(), None, &spec).unwrap();
    assert!(ex.expanded > 0, "explore evaluated nothing");
    assert!(!ex.witnesses.is_empty(), "no coverage items reached");
}

/// The verify rail's AFL campaign: one `Fuzzer::step`. The browser
/// saw a single-eval chunk exceed its deadline; measure the parts.
#[test]
fn brawl_fuzz_step_cost() {
    use literate_eval::fuzz::{FuzzSpec, GameFuzzer};
    let spec = FuzzSpec {
        hold: 4,
        budget: 2000,
        ..Default::default()
    };
    let t = std::time::Instant::now();
    let mut f = GameFuzzer::new(&brawl_src(), None, &spec).unwrap();
    eprintln!("new: {:?}", t.elapsed());
    let t = std::time::Instant::now();
    let c = f.step(1);
    eprintln!("step(1): {:?} evals={}", t.elapsed(), c.total_evals);
    let t = std::time::Instant::now();
    let c = f.step(4);
    eprintln!("step(4): {:?} evals={}", t.elapsed(), c.total_evals);
}

/// One 96-frame instrumented eval >60s while a plain run is <1s. Time
/// each part of a gene's segment to find the bottleneck.
#[test]
fn brawl_instrumented_frame_cost() {
    let plan = literate_eval::coverage::instrument(&brawl_src(), None).unwrap();
    let mut g = Game::compile_cov(&plan).unwrap();
    let inp = Input {
        dt: 1.0 / 60.0,
        held: vec![Key::D],
        ..Default::default()
    };
    let (mut tf, mut th, mut tc, mut ts) = (0.0, 0.0, 0.0, 0.0);
    for _ in 0..24 {
        let t = std::time::Instant::now();
        g.feed_and_frame(inp.clone(), vec![]).unwrap();
        tf += t.elapsed().as_secs_f64();
        let t = std::time::Instant::now();
        let seg = g.take_hits();
        th += t.elapsed().as_secs_f64();
        let t = std::time::Instant::now();
        let cmps = g.take_cmps();
        tc += t.elapsed().as_secs_f64();
        eprintln!("  frame: seg_pts={} cmps={}", seg.points.len(), cmps.len());
        let t = std::time::Instant::now();
        g.snapshot().unwrap();
        ts += t.elapsed().as_secs_f64();
    }
    eprintln!("frame={tf:.3}s take_hits={th:.3}s take_cmps={tc:.3}s snapshot={ts:.3}s");
}

#[test]
fn brawl_east_edge_links_level() {
    let mut g = Game::compile(&brawl_src()).unwrap();
    let input = Input {
        dt: 1.0 / 60.0,
        held: vec![Key::D, Key::W],
        ..Default::default()
    };
    // Hold right + hop: the mid-air ledges are knee-height solids, so
    // P1 has to jump them, `w` held re-fires the jump every landing.
    // `level_link` swaps the map to `keep` at the arena's east edge.
    for _ in 0..60 * 30 {
        g.feed_and_frame(input.clone(), vec![]).unwrap();
        if matches!(w_path(&mut g, &["lvl", "name"]), Some(Inspect::Str(s)) if s == "keep") {
            return;
        }
    }
    panic!(
        "east link never fired — w.lvl.name stayed {:?}",
        w_path(&mut g, &["lvl", "name"])
    );
}
