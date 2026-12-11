//! The tape a failed check ships: the check re-run from a snapshot of the
//! state it first saw, with statement-level echo recording on — each
//! statement's span and the value it left, in order, for a host to scrub.
//! r[verify check.tape]

use literate_eval::{Inspect, run_source};

fn slice<'a>(src: &'a str, e: &literate_eval::TapeEntry) -> &'a str {
    &src[e.start..e.end]
}

// `x + 1` is no literal: the check desugar evaluates it once into a temp,
// and the tape records that let at the subexpression's own span with the
// value it computed.
// r[verify check.tape]
#[test]
fn failing_check_replays_onto_a_tape() {
    let src = "let x = 39\ncheck x + 1 == 41\n";
    let rep = run_source(src);
    assert!(rep.compile_error.is_none(), "{:?}", rep.compile_error);
    let [r] = &rep.results[..] else {
        panic!("one check: {:?}", rep.results.len())
    };
    assert!(!r.ok, "{}", r.message);
    assert_eq!(r.operands, vec![Inspect::Int(40), Inspect::Int(41)]);
    let tape = r.tape.as_ref().expect("a failed sandbox check tapes itself");
    let [e] = &tape.entries[..] else {
        panic!("one operand let, one entry: {:?}", tape.entries)
    };
    assert_eq!(slice(src, e), "x + 1");
    assert_eq!(e.text, "40");
    assert_eq!(e.value, Inspect::Int(40));
    assert_eq!(e.line, 2);
    assert_eq!(tape.dropped, 0);
}

// A check whose expression is a block tapes its inner statements too, in
// the order they ran: `let a = 2` first, then the block's own value at the
// operand's span.
// r[verify check.tape]
#[test]
fn a_block_check_tapes_its_statements_in_order() {
    let src = "check { let a = 2; a * 3 } == 7\n";
    let rep = run_source(src);
    let [r] = &rep.results[..] else {
        panic!("one check: {:?}", rep.results.len())
    };
    assert!(!r.ok, "{}", r.message);
    let tape = r.tape.as_ref().expect("a failed sandbox check tapes itself");
    let [first, second] = &tape.entries[..] else {
        panic!("two entries: {:?}", tape.entries)
    };
    assert_eq!(slice(src, first), "let a = 2");
    assert_eq!(first.value, Inspect::Int(2));
    assert_eq!(slice(src, second), "{ let a = 2; a * 3 }");
    assert_eq!(second.value, Inspect::Int(6));
}

// A predicate check's tape names the call it made, with the value it got —
// `dup(2)` -> 4 — not just the comparison's failure.
// r[verify check.tape]
#[test]
fn a_predicate_check_names_its_call() {
    let src = "fn dup(x: int) -> int { x * 2 }\ncheck dup(2) == 5\n";
    let rep = run_source(src);
    let [r] = &rep.results[..] else {
        panic!("one check: {:?}", rep.results.len())
    };
    assert!(!r.ok, "{}", r.message);
    let tape = r.tape.as_ref().expect("a failed sandbox check tapes itself");
    let [e] = &tape.entries[..] else {
        panic!("one entry: {:?}", tape.entries)
    };
    assert_eq!(slice(src, e), "dup(2)");
    assert_eq!(e.value, Inspect::Int(4));
}

// Recording is failure-only: a passing check keeps nothing — no tape, no
// operands — and never pays for the rerun.
// r[verify check.tape]
#[test]
fn passing_checks_record_nothing() {
    let rep = run_source("let x = 3\ncheck x + 1 == 4\ncheck x * 2 == 6\n");
    assert_eq!(rep.results.len(), 2);
    assert!(
        rep.results.iter().all(|r| r.ok),
        "{:?}",
        rep.results
            .iter()
            .map(|r| (&r.check.name, r.ok, &r.message))
            .collect::<Vec<_>>()
    );
    for r in &rep.results {
        assert!(r.tape.is_none());
        assert!(r.operands.is_empty());
    }
}

// A check's draw through `int::random` stays inside `{rng}` — it replays:
// the rerun reseeds the stream to what the first run saw, so the taped
// draw equals the operand the failure reported. The tape shipping at all
// is the proof the replay matched — it drops itself otherwise.
// r[verify check.tape]
#[test]
fn random_draws_replay_deterministically() {
    // `int::random(10)` draws 0..10, so `== 10` fails every time — and the
    // draw itself is the witnessed left operand, so the rerun's `let r`
    // must hit the same value for the tape to ship at all.
    let src = "check { let r = int::random(10); r } == 10\n";
    let rep = run_source(src);
    assert!(rep.compile_error.is_none(), "{:?}", rep.compile_error);
    let [r] = &rep.results[..] else {
        panic!("one check: {:?}", rep.results.len())
    };
    assert!(!r.ok, "{}", r.message);
    assert!(r.sandbox, "rng is the one allowed effect: {:?}", r.fx);
    let tape = r.tape.as_ref().expect("an rng check still replays");
    assert!(!tape.entries.is_empty());
    let draw = tape
        .entries
        .iter()
        .find(|e| slice(src, e).contains("int::random"))
        .expect("the draw taped itself");
    // the taped `let r`'s value is the very operand the failure showed —
    // the rerun redrew the same number the first run drew
    assert_eq!(Some(&draw.value), r.operands.first());
}

// `print` is `io` — outside the `{rng}` bound the check can't replay its
// context, so a failure carries the message and operands but no tape.
// r[verify check.tape]
#[test]
fn effectful_checks_ship_no_tape() {
    let rep = run_source("check { print(\"hi\"); 1 == 2 }\n");
    let [r] = &rep.results[..] else {
        panic!("one check: {:?}", rep.results.len())
    };
    assert!(!r.ok, "{}", r.message);
    assert!(r.fx.contains(&"io"), "{:?}", r.fx);
    assert!(!r.sandbox);
    assert!(r.tape.is_none());
}

// A check that writes a global still tapes: the snapshot restores the
// world, the rerun redoes the write, and the checks after it read the same
// `xs` either way.
// r[verify check.tape]
#[test]
fn a_writing_check_replays_and_leaves_the_world() {
    let src = "let xs = [1, 2]\ncheck { xs[0] = 9; xs[0] == 5 }\ncheck xs[0] == 9\n";
    let rep = run_source(src);
    assert!(rep.compile_error.is_none(), "{:?}", rep.compile_error);
    let [wrote, reads] = &rep.results[..] else {
        panic!("two checks: {:?}", rep.results.len())
    };
    assert!(!wrote.ok, "{}", wrote.message);
    assert!(
        wrote.tape.is_some(),
        "a failing sandbox check tapes its rerun: {:?}",
        wrote.fx
    );
    assert!(reads.ok, "the rerun left the same write behind: {}", reads.message);
}

// A check that faults before any statement completes — its operand never
// finished evaluating — tapes an empty strip rather than nothing at all:
// the rerun failed the same way, just earlier.
// r[verify check.tape]
#[test]
fn an_early_fault_tapes_an_empty_strip() {
    let rep = run_source("check [1][5] == 1\n");
    let [r] = &rep.results[..] else {
        panic!("one check: {:?}", rep.results.len())
    };
    assert!(!r.ok, "{}", r.message);
    assert!(r.operands.is_empty(), "the operand never landed: {:?}", r.operands);
    let tape = r.tape.as_ref().expect("the rerun faults the same way");
    assert!(tape.entries.is_empty(), "{:?}", tape.entries);
}

// Two failures, two tapes — each check's rerun starts from its own
// snapshot, so a later strip can't leak an earlier check's records.
// r[verify check.tape]
#[test]
fn each_failure_tapes_itself() {
    let src = "let a = 1\nlet b = 3\ncheck a == 2\ncheck b == 4\n";
    let rep = run_source(src);
    let [first, second] = &rep.results[..] else {
        panic!("two checks: {:?}", rep.results.len())
    };
    for r in [first, second] {
        assert!(!r.ok, "{}", r.message);
    }
    let first = first.tape.as_ref().expect("first tapes");
    let second = second.tape.as_ref().expect("second tapes");
    let [e1] = &first.entries[..] else {
        panic!("one entry: {:?}", first.entries)
    };
    let [e2] = &second.entries[..] else {
        panic!("one entry: {:?}", second.entries)
    };
    assert_eq!(slice(src, e1), "a");
    assert_eq!(e1.value, Inspect::Int(1));
    assert_eq!(slice(src, e2), "b");
    assert_eq!(e2.value, Inspect::Int(3));
}
