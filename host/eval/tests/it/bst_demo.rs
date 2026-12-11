use literate_eval::coverage;
use literate_eval::explore::Action;
use literate_eval::fuzz::{replay_genes, FuzzSpec, GameFuzzer};

fn src() -> String {
    let own = std::fs::read_to_string("../web/lessons/bst-demo.lina").unwrap();
    literate_eval::splice_includes(&own, crate::shipped).unwrap()
}
fn target(s: &str) -> String {
    let i = s.find("// The checks").unwrap();
    let j = s.rfind("game_loop(init(), tick, draw)").unwrap();
    format!("{}{}", &s[..i], &s[j..])
}
fn spec(budget: usize) -> FuzzSpec {
    FuzzSpec {
        actions: vec![Action::Keys(vec![]), Action::Keys(vec!["z".into()])],
        hold: 1, budget, ..Default::default()
    }
}
#[test]
fn bst_demo_rehearsal() {
    let src = src();
    let rr = literate_eval::run_source(&src);
    println!("CHECKS correct naive: passed={}/{} failed={} compile={:?} top={:?}", rr.passed(), rr.check_count(), rr.failed(), rr.compile_error, rr.top_level_error);
    for c in &rr.results { println!("CHECK naive {:?} ok={} msg={}", c.check, c.ok, c.message); }
    assert!(rr.ok());

    let wrong = src
        .replace("if k < n.key { // oracle-mutation-site", "if k > n.key { // oracle-mutation-site")
        .replace("const CHECK_HEIGHT = true", "const CHECK_HEIGHT = false");
    let wr = literate_eval::run_source(&wrong);
    println!("MANUAL MUTANT inverted comparison: passed={}/{} failed={} compile={:?} top={:?}", wr.passed(), wr.check_count(), wr.failed(), wr.compile_error, wr.top_level_error);
    for c in &wr.results { println!("MUTANT check ok={} msg={}", c.ok, c.message); }
    assert!(wr.compile_error.is_none());
    assert!(wr.failed() > 0);

    let avl = src.replace("const IMPL = \"naive\"", "const IMPL = \"avl\"");
    let ar = literate_eval::run_source(&avl);
    println!("CHECKS avl mode: passed={}/{} failed={} compile={:?} top={:?}", ar.passed(), ar.check_count(), ar.failed(), ar.compile_error, ar.top_level_error);
    assert!(ar.ok());

    for (name, path) in [("array", "../web/lessons/bst-array-demo.lina"), ("enum", "../web/lessons/bst-enum-demo.lina")] {
        let page = std::fs::read_to_string(path).unwrap();
        let r = literate_eval::run_source(&page);
        println!("CHECKS {name}: passed={}/{} failed={} compile={:?} top={:?}", r.passed(), r.check_count(), r.failed(), r.compile_error, r.top_level_error);
        for c in &r.results { println!("CHECK {name} ok={} msg={}", c.ok, c.message); }
        assert!(r.ok());
    }

    for (name, text, budget) in [("inverted", wrong.clone(), 800), ("naive-height", src.clone(), 800), ("avl", avl.clone(), 400)] {
        let tgt = target(&text);
        std::fs::write(format!("/tmp/bst-fuzz-{name}.lina"), &tgt).unwrap();
        let own = tgt.find("struct Node { key").map(|i| i..tgt.len());
        let sp = FuzzSpec { max_len: 20, nodraw: true, ..spec(budget) };
        let mut fz = GameFuzzer::new(&tgt, own, &sp).unwrap();
        let (mut done, mut finds, mut items, mut states) = (0, 0, 0, 0);
        let mut faults = Vec::new();
        let mut dists = Vec::new();
        let mut lastrep = None;
        while done < budget {
            let c = fz.step(100.min(budget - done));
            done += c.evals.max(1);
            finds += c.finds.len();
            dists.extend(c.finds.iter().filter(|f| f.item.starts_with("dist ")).map(|f| f.item.clone()));
            items = c.items; states = c.states;
            faults.extend(c.faults);
            if c.report.is_some() { lastrep = c.report; }
            if c.done { break; }
        }
        println!("FUZZ {name}: evals={done} items={items} states={states} finds={finds} faults={}", faults.len());
        if let Some(r) = lastrep {
            let q = &r.summary;
            println!("FUZZ {name} coverage: stmt {}/{} branch {}/{} mcdc {}/{}", q.stmt.hit, q.stmt.total, q.branch.hit, q.branch.total, q.mcdc.hit, q.mcdc.total);
        }
        for f in faults.iter().take(4) { println!("FUZZ {name} fault: {}", f.item); }
        if faults.len() > 4 { println!("FUZZ {name}: {} more fault finds omitted", faults.len() - 4); }
        if !dists.is_empty() { println!("FUZZ {name} branch-distance finds: {:?}", dists.iter().take(8).collect::<Vec<_>>()); }
        if name == "inverted" { assert!(!faults.is_empty(), "fuzzer missed inverted-comparison mutant"); }
        if let Some(f) = faults.first() {
            let replay = replay_genes(&tgt, &sp.actions, &f.genes, sp.hold);
            println!("REPLAY {name}: tape_len={} tape={:?} genes={:?} replay={:?}", f.genes.len(), f.tape, f.genes.iter().take(8).collect::<Vec<_>>(), replay);
        }
    }

    let own = src.find("struct Node { key").map(|i| i..src.len());
    let plan = coverage::instrument(&src, own).unwrap();
    let (hits, checks) = coverage::check_hits(&plan).unwrap();
    let cov = plan.report(&src, &hits);
    println!("COVERAGE checks passed={}/{} failed={} compile={:?} top={:?}", checks.passed(), checks.check_count(), checks.failed(), checks.compile_error, checks.top_level_error);
    let q = &cov.summary;
    println!("COVERAGE summary: stmt {}/{} branch {}/{} mcdc {}/{} control {}/{} data {}/{} dal_c={} dal_b={} dal_a={}",
        q.stmt.hit, q.stmt.total, q.branch.hit, q.branch.total, q.mcdc.hit, q.mcdc.total,
        q.control.hit, q.control.total, q.data.hit, q.data.total, q.dal_c, q.dal_b, q.dal_a);
    for d in cov.decisions.iter().filter(|d| !d.conds.is_empty()).take(14) {
        println!("COVDEC line {} fn {} `{}` outcomes={:?} rows={}", d.line, d.func, d.text, d.outcomes, d.rows.len());
        for c in &d.conds {
            println!("  MCDC cond `{}` independent_shown={} pair={:?}", c.text, c.shown, c.pair);
        }
    }
    for l in cov.lines.iter().filter(|l| !l.tip.is_empty()).take(10) {
        println!("COVLINE {} {:?}: {}", l.line, l.state, l.tip);
    }
}
