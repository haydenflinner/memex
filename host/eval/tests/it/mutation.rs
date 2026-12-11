//! r[verify eval.mutation]
//! Program mutation testing: source scan operators, oracle verdicts, and
//! the strong-oracle/weak-oracle boundary the demo teaches.

use literate_eval::mutation::{
    evaluate_oracle, human_report, run_program_mutants, scan, MutantStatus, MutationOperator,
    OracleSpec, ScanSpec,
};

fn spec() -> ScanSpec {
    ScanSpec {
        max_mutants: Some(80),
        ..Default::default()
    }
}

fn oracle() -> OracleSpec {
    OracleSpec {
        per_check_ops: 200_000,
        total_ops: 1_000_000,
        ..Default::default()
    }
}

#[test]
fn scan_finds_the_v1_operators_and_skips_checks() {
    let src = r#"fn bump(x: int) -> int {
    let y = x + 1;
    if y < 3 {
        y
    } else {
        y - 1
    }
}

fn fill(xs: [int]) {
    xs.push(1);
}

check bump(1) == 2
"#;
    let ms = scan(src, &spec()).unwrap();
    assert!(ms
        .iter()
        .any(|m| m.operator == MutationOperator::ComparisonFlip));
    assert!(ms
        .iter()
        .any(|m| m.operator == MutationOperator::ArithmeticSwap));
    assert!(ms
        .iter()
        .any(|m| m.operator == MutationOperator::ConstantOffByOne));
    assert!(ms
        .iter()
        .any(|m| m.operator == MutationOperator::ConditionNegation));
    assert!(ms
        .iter()
        .any(|m| m.operator == MutationOperator::StatementRemoval));
    assert!(ms
        .iter()
        .any(|m| m.operator == MutationOperator::OperandSwap));
    assert!(
        ms.iter().all(|m| m.line < 14),
        "the check line is oracle code, not mutation target: {ms:#?}"
    );
}

#[test]
fn strong_and_weak_oracles_part_on_one_boundary_mutant() {
    let weak = r#"fn lt(x: int) -> bool {
    x < 2
}

check lt(1) == true
"#;
    let strong = r#"fn lt(x: int) -> bool {
    x < 2
}

check lt(1) == true
check lt(2) == false
"#;
    let weak_report = run_program_mutants(weak, &spec(), &oracle()).unwrap();
    let strong_report = run_program_mutants(strong, &spec(), &oracle()).unwrap();
    let weak_cmp = weak_report
        .mutants
        .iter()
        .find(|m| m.mutant.operator == MutationOperator::ComparisonFlip)
        .unwrap();
    let strong_cmp = strong_report
        .mutants
        .iter()
        .find(|m| m.mutant.operator == MutationOperator::ComparisonFlip)
        .unwrap();
    assert_eq!(weak_cmp.status, MutantStatus::Survived);
    assert_eq!(strong_cmp.status, MutantStatus::Killed);
    assert!(human_report(&strong_report).contains("mutation score"));
}

#[test]
fn snapshot_replay_verifies_a_deterministic_oracle() {
    let src = "fn one() -> int { 1 }\ncheck one() == 1\n";
    let out = evaluate_oracle(src, &oracle());
    assert!(out.passes(), "{out:?}");
    assert!(out.deterministic, "{out:?}");
}
