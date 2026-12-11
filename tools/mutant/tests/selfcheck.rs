//! The harness, tested before it is trusted.
//!
//! A mutation harness that cannot kill a known mutant is worse than
//! none: every survivor it reports would be noise. So each outcome it
//! can report is produced here on purpose, on a program small enough to
//! read, and then once on the real heat kit.
//!
//! Run with `cargo test --release` (the interpreter is slow in a dev build).

use mutant::{Class, Outcome, Target, budget_for, mutants};

const SMALL: &str = r#"
fn area(w: float, h: float) -> float { w * h }
fn floor_at(x: int, lo: int) -> int { x.max(lo) }
fn same(x: float) -> float { x * 1.0 }
fn count(n: int) -> int {
    let i = 0
    while i < n { i += 1 }
    i
}
fn greet(name: str) -> str { "hello " + name }

check area(3.0, 4.0) == 12.0
check floor_at(1, 5) == 5
check same(7.0) == 7.0
check count(3) == 3
check greet("x") == "hello x"
"#;

fn small() -> Target {
    Target::single("small.mim", SMALL)
}

/// The mutant of `SMALL` on `line_has` that changes `from` to `to`.
fn outcome_of(line_has: &str, from: &str, to: &str) -> Outcome {
    let t = small();
    let base = t.baseline();
    assert_eq!(base.outcome, Outcome::Passed, "the unmutated program must pass");
    let (ms, _) = mutants(SMALL, &Class::ALL).unwrap();
    let m = ms
        .iter()
        .find(|m| m.original == from && m.replacement == to && SMALL.lines().nth(m.line - 1).unwrap().contains(line_has))
        .unwrap_or_else(|| panic!("the mutator does not make {from} → {to} on the line with {line_has:?}"));
    t.run_with(&m.apply(SMALL), Some(budget_for(&base))).outcome
}

#[test]
fn the_unmutated_program_passes_all_five_checks() {
    let base = small().baseline();
    assert_eq!(base.outcome, Outcome::Passed);
    assert_eq!(base.checks, 5);
}

/// The seeded bug: `w * h` written `w / h`. `area(3.0, 4.0)` is then 0.75, the
/// first check fails, and the harness must say killed, by that check.
#[test]
fn a_seeded_bug_is_killed() {
    // by hand, with no help from the mutator
    let seeded = SMALL.replace("{ w * h }", "{ w / h }");
    assert_ne!(seeded, SMALL);
    let by_hand = small().run_with(&seeded, None).outcome;
    let Outcome::Failed { by, .. } = &by_hand else { panic!("the seeded bug was not caught: {by_hand:?}") };
    assert_eq!(by.len(), 1, "only the area check sees it: {by:?}");
    // and the same bug as the mutator makes it
    assert_eq!(outcome_of("fn area", "*", "/"), by_hand);
}

/// `min` for `max`: one of today's real bug classes.
#[test]
fn a_min_max_swap_is_killed() {
    assert!(matches!(outcome_of("fn floor_at", "max", "min"), Outcome::Failed { .. }));
}

/// `x * 1.0` and `x / 1.0` are the same function. A harness that called
/// this killed would be calling everything killed.
#[test]
fn an_equivalent_mutant_survives() {
    assert_eq!(outcome_of("fn same", "*", "/"), Outcome::Passed);
}

/// `i += 1` written `i -= 1`: the loop never ends. The op budget stops
/// it, and the harness reports a timeout and goes on.
#[test]
fn a_loop_that_never_ends_is_stopped() {
    assert_eq!(outcome_of("while i < n", "+=", "-="), Outcome::Timeout);
}

/// `"hello " - name` has no meaning. It must be counted apart, not as
/// a kill: the checks did nothing to catch it.
#[test]
fn a_mutant_that_does_not_compile_is_invalid() {
    assert!(matches!(outcome_of("fn greet", "+", "-"), Outcome::Invalid { .. }));
}

/// A mutant in a `check` line would change the test, not the code.
#[test]
fn check_lines_are_never_mutated() {
    let (ms, skipped) = mutants(SMALL, &Class::ALL).unwrap();
    for m in &ms {
        let line = SMALL.lines().nth(m.line - 1).unwrap();
        assert!(!line.starts_with("check"), "mutant {} is in a check: {line}", m.id);
    }
    assert!(skipped.in_checks > 0);
    assert_eq!(skipped.unlocated, 0);
}

/// Every mutant is one patch, and its text is where it says it is.
#[test]
fn every_mutant_is_one_patch_at_its_place() {
    let (ms, _) = mutants(SMALL, &Class::ALL).unwrap();
    assert!(ms.len() > 15, "only {} mutants", ms.len());
    for m in &ms {
        assert_eq!(&SMALL[m.start..m.end], m.original);
        let text = m.apply(SMALL);
        assert_eq!(text.len() + m.original.len(), SMALL.len() + m.replacement.len());
        assert_ne!(text, SMALL);
    }
}

/// Numbers are read as written: `10,000` is one number, and a unit stays.
#[test]
fn numbers_keep_their_groups_and_units() {
    let src = "const N = 10,000;\nconst W = 3.0px;\nconst TINY = 1e-12;\nfn f() -> int { N }\n";
    let (ms, _) = mutants(src, &[Class::Const]).unwrap();
    let texts: Vec<String> = ms.iter().map(|m| format!("{}→{}", m.original, m.replacement)).collect();
    for want in ["10,000→10001", "10,000→9999", "10,000→0", "3.0px→4.0px", "3.0px→2.0px", "3.0px→0.0px", "1e-12→0.0", "1e-12→1.000000000001"] {
        assert!(texts.iter().any(|t| t == want), "no {want} in {texts:?}");
    }
    let (signs, _) = mutants(src, &[Class::Sign]).unwrap();
    assert!(signs.iter().any(|m| m.original == "1e-12" && m.replacement == "(-1e-12)"), "{signs:?}");
}

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The same proof on the real target. In `temperature`, the mean is
/// `sum / n`. Written `sum * n`, a ball held at 7 degrees reads 2,800
/// (20 walks), and the kit's check `temperature(..).t == 7.0` fails.
#[test]
fn the_heat_kit_kills_a_seeded_bug() {
    let t = Target::lesson(&root(), "sdf-heat-kit").unwrap();
    let base = t.baseline();
    assert_eq!(base.outcome, Outcome::Passed, "the kit's own checks must pass first");
    // sdf-kit's checks and the heat kit's 11
    assert!(base.checks >= 23, "only {} checks ran", base.checks);

    let src = t.source().to_string();
    let seeded = src.replace("let mean = sum / n", "let mean = sum * n");
    assert_ne!(seeded, src, "the kit no longer has `let mean = sum / n`");
    let Outcome::Failed { by, .. } = t.run_with(&seeded, Some(budget_for(&base))).outcome else {
        panic!("the kit's checks do not catch `sum * n`")
    };
    assert!(!by.is_empty());

    // the mutator makes this same mutant, and an unchanged kit "survives"
    let (ms, skipped) = mutants(&src, &Class::ALL).unwrap();
    assert!(ms.iter().any(|m| m.apply(&src) == seeded), "the mutator does not make the seeded mutant");
    assert_eq!(skipped.unlocated, 0, "a site in the kit was not found in its text");
    assert_eq!(t.run_with(&src, Some(budget_for(&base))).outcome, Outcome::Passed);
}
