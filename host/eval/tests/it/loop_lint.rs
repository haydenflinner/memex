//! r[verify lina.lint.loop-call] — a call inside a loop to a fn that
//! iterates (directly or through its own calls) warns at the call site.

use literate_eval::run_source;

fn warns(src: &str) -> Vec<String> {
    // the loop-call lint is on by default — no env needed
    let rep = run_source(src);
    rep.compile_warnings.iter().map(|w| w.text.clone()).collect()
}

#[test]
fn a_loop_calling_a_scanner_warns() {
    let w = warns(
        r#"
fn scan(xs: [int]) -> int {
    let acc = 0;
    for x in xs { acc += x; }
    acc
}
fn outer(xs: [int]) -> int {
    let acc = 0;
    for x in xs { acc += scan(xs); }
    acc
}
check outer([1, 2, 3]) == 18
"#,
    );
    assert!(
        w.iter().any(|m| m.contains("scan") && m.contains("iterates")),
        "no loop-call warning in {w:?}"
    );
    // the help names the mark that acknowledges a walk on purpose, so a
    // reader whose per-item scan is the algorithm finds the fix in the
    // message (foreman's toy Forth missed it; docs/lina-papercuts.memex)
    assert!(
        w.iter().any(|m| m.contains("#[scans]")),
        "loop-call help does not name #[scans]: {w:?}"
    );
}

#[test]
fn transitivity_counts_as_iterating() {
    let w = warns(
        r#"
fn scan(xs: [int]) -> int {
    let acc = 0;
    for x in xs { acc += x; }
    acc
}
fn wrap(xs: [int]) -> int { scan(xs) }
fn outer(xs: [int]) -> int {
    let acc = 0;
    for x in xs { acc += wrap(xs); }
    acc
}
check outer([1, 2, 3]) == 18
"#,
    );
    assert!(
        w.iter().any(|m| m.contains("wrap") && m.contains("iterates")),
        "transitive loop-call missed: {w:?}"
    );
}

#[test]
fn a_leaf_call_in_a_loop_is_fine() {
    let w = warns(
        r#"
fn leaf(x: int) -> int { x * 2 }
fn outer(xs: [int]) -> int {
    let acc = 0;
    for x in xs { acc += leaf(x); }
    acc
}
check outer([1, 2, 3]) == 12
"#,
    );
    assert!(
        !w.iter().any(|m| m.contains("iterates")),
        "false positive on leaf call: {w:?}"
    );
}

#[test]
fn the_while_header_counts() {
    let w = warns(
        r#"
fn scan(xs: [int]) -> bool {
    for x in xs { if x < 0 { return true; } }
    false
}
fn outer(xs: [int]) -> int {
    let i = 0;
    while i < xs.len() && !scan(xs) { i += 1; }
    i
}
check outer([1, 2, 3]) == 3
"#,
    );
    assert!(
        w.iter().any(|m| m.contains("scan") && m.contains("iterates")),
        "while-header call missed: {w:?}"
    );
}

#[test]
fn a_scans_mark_quiets_the_call() {
    let w = warns(
        r#"
#[scans]
fn scan(xs: [int]) -> int {
    let acc = 0;
    for x in xs { acc += x; }
    acc
}
fn outer(xs: [int]) -> int {
    let acc = 0;
    for x in xs { acc += scan(xs); }
    acc
}
check outer([1, 2, 3]) == 18
"#,
    );
    assert!(
        !w.iter().any(|m| m.contains("iterates")),
        "marked callee still warned: {w:?}"
    );
}

#[test]
fn a_scans_mark_quiets_the_caller() {
    let w = warns(
        r#"
fn scan(xs: [int]) -> int {
    let acc = 0;
    for x in xs { acc += x; }
    acc
}
#[scans]
fn outer(xs: [int]) -> int {
    let acc = 0;
    for x in xs { acc += scan(xs); }
    acc
}
check outer([1, 2, 3]) == 18
"#,
    );
    assert!(
        !w.iter().any(|m| m.contains("iterates")),
        "marked caller still warned: {w:?}"
    );
}

#[test]
fn a_scans_subscript_marks_the_generator() {
    let w = warns(
        r#"
#[scans]
subscript steps(xs: [int]) -> int {
    for x in xs { yield x; };
}
fn outer(xs: [int]) -> int {
    let acc = 0;
    for x in xs { for emitted in steps(xs) { acc += emitted; }; }
    acc
}
check outer([1, 2, 3]) == 18
"#,
    );
    assert!(
        !w.iter().any(|m| m.contains("iterates")),
        "marked subscript still warned: {w:?}"
    );
}

#[test]
fn an_unmarked_subscript_still_warns() {
    let w = warns(
        r#"
subscript steps(xs: [int]) -> int {
    for x in xs { yield x; };
}
fn outer(xs: [int]) -> int {
    let acc = 0;
    for x in xs { for emitted in steps(xs) { acc += emitted; }; }
    acc
}
check outer([1, 2, 3]) == 18
"#,
    );
    assert!(
        w.iter().any(|m| m.contains("steps") && m.contains("iterates")),
        "unmarked subscript missed: {w:?}"
    );
}

#[test]
fn the_opt_out_quiets_it() {
    // `MIMAS_DEEP_LINT` is process-wide env: flipping it here would race
    // the sibling lint tests, so the opt-out runs in a child invocation
    // of this same test with the var already set at spawn.
    if std::env::var("LOOP_LINT_OPT_OUT_CHILD").is_err() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "loop_lint::the_opt_out_quiets_it", "--nocapture"])
            .env("LOOP_LINT_OPT_OUT_CHILD", "1")
            .env("MIMAS_DEEP_LINT", "0")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "opt-out child failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    let rep = run_source(
        r#"
fn scan(xs: [int]) -> int {
    let acc = 0;
    for x in xs { acc += x; }
    acc
}
fn outer(xs: [int]) -> int {
    let acc = 0;
    for x in xs { acc += scan(xs); }
    acc
}
check outer([1, 2, 3]) == 18
"#,
    );
    let w: Vec<String> = rep.compile_warnings.iter().map(|w| w.text.clone()).collect();
    assert!(
        !w.iter().any(|m| m.contains("iterates")),
        "MIMAS_DEEP_LINT=0 still warned: {w:?}"
    );
}

/// r[verify lina.self.unread]
#[test]
fn underscore_self_is_the_unread_receiver() {
    let rep = run_source(
        r#"
struct S { x: int }
impl S {
    fn pack(_self) -> int { 7 }
}
let s = S { x = 1 };
check s.pack() == 7
"#,
    );
    assert!(
        !rep.has_compile_error() && rep.failed() == 0,
        "_self method failed to run"
    );
    assert!(
        rep.compile_warnings.iter().all(|w| !w.text.contains("_self")),
        "unused-param warning on _self: {:?}",
        rep.compile_warnings
    );

    // `self` inside a `_self` body still fails per mimas.self.param —
    // the receiver binds under the name it was written.
    let rep = run_source(
        r#"
struct S { x: int }
impl S {
    fn peek(_self) -> int { self.x }
}
"#,
    );
    assert!(rep.has_compile_error(), "self read inside _self compiled");
}

#[test]
fn scans_on_a_method_quiets_its_looped_call() {
    // the lint flags a method's looped call; `#[scans]` on the method
    // must answer it, as it does on a free fn
    let src = |mark: &str| {
        format!(
            r#"
fn scan(xs: [int]) -> int {{
    let acc = 0;
    for x in xs {{ acc += x; }}
    acc
}}
struct Bag {{ xs: [int] }}
impl Bag {{
    {mark}
    fn total(self) -> int {{
        let acc = 0;
        for x in self.xs {{ acc += scan(self.xs); }}
        acc
    }}
}}
check Bag {{ xs: [1, 2, 3] }}.total() == 18
"#
        )
    };
    let bare = warns(&src(""));
    assert!(bare.iter().any(|m| m.contains("scan") && m.contains("iterates")), "no warning unmarked: {bare:?}");
    let marked = warns(&src("#[scans]"));
    assert!(!marked.iter().any(|m| m.contains("iterates")), "#[scans] on the method did not quiet it: {marked:?}");
}
