//! A `check` inside a block that no run reached shows as "not reached" in
//! the host's check list: neither passed nor failed.
use literate_eval::run_source;

// r[verify check.block.unreached]
#[test]
fn an_unreached_block_check_is_neither_pass_nor_fail() {
    let report = run_source(
        "fn f(x: int) -> int {\n    check x > 0\n    x\n}\nfn g(x: int) -> int {\n    check x < 100\n    x\n}\nlet a = f(1)\ncheck a == 1\n",
    );
    let by = |name: &str| report.results.iter().find(|r| r.check.name == name).unwrap_or_else(|| panic!("{name}: {:?}", report.results));
    assert!(by("x > 0").ok, "{:?}", report.results);
    let missed = by("x < 100");
    assert!(!missed.ok && missed.not_reached && missed.message == "not reached", "{missed:?}");
    assert_eq!(report.failed(), 0);
    assert!(report.ok());
}

// Reached by a later top-level check, a block check is settled, not
// "not reached"; and the check after a failing one is not blamed for it.
// r[verify check.block.unreached]
#[test]
fn a_block_check_reached_by_a_later_check_is_settled() {
    let report = run_source("fn half(n: int) -> int {\n    check n mod 2 == 0\n    n ~/ 2\n}\ncheck half(3) == 1\ncheck half(4) == 2\n");
    let by = |name: &str| report.results.iter().find(|r| r.check.name == name).unwrap_or_else(|| panic!("{name}: {:?}", report.results));
    let inner = by("n mod 2 == 0");
    assert!(!inner.ok && !inner.not_reached, "{inner:?}");
    assert!(!by("half(3) == 1").ok);
    assert!(by("half(4) == 2").ok, "{:?}", report.results);
}
