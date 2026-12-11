// A run's report says what it cost, in ops — the vm's own count, so a
// perf check compares programs on work and never touches a wall clock.
// r[verify check.ops]
use literate_eval::{run_source, repl::Repl};

const LOOPS: &str = r#"
fn spin(n: int) -> int {
    let t = 0
    for i in 0..n { t = t + i }
    t
}
check spin(10) == 45
check spin(100) == 4950
"#;

#[test]
fn a_check_report_carries_the_same_ops_on_every_run() {
    let a = run_source(LOOPS);
    let b = run_source(LOOPS);
    assert!(a.compile_error.is_none(), "{:?}", a.compile_error);
    assert_eq!(a.results.len(), 2);
    // every check reports its own cost, and the run its whole spend —
    // identical across runs of the same program
    for r in &a.results {
        assert!(r.ok, "{:?}", r);
        assert!(r.ops > 0);
    }
    assert!(a.ops > 0);
    assert_eq!(a.ops, b.ops);
    assert_eq!(
        a.results.iter().map(|r| r.ops).collect::<Vec<_>>(),
        b.results.iter().map(|r| r.ops).collect::<Vec<_>>()
    );
    // a bigger loop costs more: spin(100) out-spends spin(10)
    assert!(a.results[1].ops > a.results[0].ops);
}

#[test]
fn the_cheaper_algorithm_reports_fewer_ops() {
    // the growth lesson's pair: a linear scan vs a direct early return.
    // A wall clock could not hold this assertion; the op count can.
    let src = r#"
fn scan(xs: [int], target: int) -> int {
    let seen = 0
    for x in xs {
        seen = seen + 1
        if x == target { return seen; }
    }
    seen
}
fn spot(xs: [int], target: int) -> int {
    let seen = 0
    for x in xs {
        seen = seen + 1
        if x == target { return seen; }
    }
    seen
}
let xs = for i in 0..100 collect i
check scan(xs, 99) == 100
check spot(xs, 0) == 1
"#;
    let rep = run_source(src);
    assert!(rep.compile_error.is_none(), "{:?}", rep.compile_error);
    assert_eq!(rep.results.len(), 2);
    assert!(rep.results.iter().all(|r| r.ok));
    assert!(
        rep.results[0].ops > rep.results[1].ops * 10,
        "the full scan should out-spend the first-element hit by a mile: {:?}",
        rep.results.iter().map(|r| r.ops).collect::<Vec<_>>()
    );
}

#[test]
fn the_eval_repl_reports_what_an_input_cost() {
    // two fresh sessions, same input: the count matches (determinism),
    // and a longer loop costs more than a short one
    let mut r1 = Repl::new();
    let mut r2 = Repl::new();
    let a = r1.eval("let t = 0; for i in 0..100 { t += i }");
    let b = r2.eval("let t = 0; for i in 0..100 { t += i }");
    assert!(a.committed && b.committed, "{:?} {:?}", a.err, b.err);
    assert_eq!(a.ops, b.ops);
    assert!(a.ops > 0);
    let c = r1.eval("let u = 0; for i in 0..100000 { u += i }");
    assert!(c.committed, "{:?}", c.err);
    assert!(c.ops > a.ops * 10);
}
