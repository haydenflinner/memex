//! `repl` cell semantics: value echo, `__it`, persisted bindings, the
//! captured-print tail, and failed inputs staying out of the transcript.

use literate_eval::repl::Repl;

#[test]
fn exprs_echo_their_value() {
    let mut repl = Repl::new();
    let out = repl.eval("1 + 2");
    assert_eq!(out.err, None);
    assert!(out.committed);
    assert_eq!(out.out, "3\n");
    let out = repl.eval("\"hello\"");
    assert_eq!(out.out, "hello\n");
}

#[test]
fn bindings_persist_across_inputs() {
    let mut repl = Repl::new();
    let out = repl.eval("let x = 5");
    assert_eq!(out.out, "");
    assert!(out.committed);
    assert_eq!(repl.eval("x * 2").out, "10\n");
}

#[test]
fn it_binds_the_last_value() {
    let mut repl = Repl::new();
    repl.eval("40 + 2");
    assert_eq!(repl.eval("__it * 2").out, "84\n");
}

#[test]
fn unit_calls_stay_quiet() {
    let mut repl = Repl::new();
    repl.eval("let xs = [1, 2]");
    assert_eq!(repl.eval("xs.push(3)").out, "");
    assert_eq!(repl.eval("xs").out, "[1, 2, 3]\n");
}

#[test]
fn prints_report_once() {
    let mut repl = Repl::new();
    repl.eval("print(\"first\")");
    let out = repl.eval("print(\"second\")");
    // Only the new line, the replayed transcript's `first` is already shown.
    assert_eq!(out.out, "second\n");
}

#[test]
fn runtime_errors_dont_poison() {
    let mut repl = Repl::new();
    repl.eval("let x = 5");
    let out = repl.eval("[1][99]");
    assert!(out.err.is_some());
    assert!(!out.committed);
    // Session still alive; transcript didn't take the bad line.
    assert_eq!(repl.eval("x + 1").out, "6\n");
}

#[test]
fn compile_errors_dont_poison() {
    let mut repl = Repl::new();
    repl.eval("let x = 5");
    let out = repl.eval("x ++++");
    assert!(out.err.is_some());
    assert!(!out.committed);
    assert_eq!(repl.eval("x + 1").out, "6\n");
}

#[test]
fn failed_exprs_dont_clobber_it() {
    let mut repl = Repl::new();
    repl.eval("7");
    repl.eval("[1][99]");
    assert_eq!(repl.eval("__it").out, "7\n");
}
