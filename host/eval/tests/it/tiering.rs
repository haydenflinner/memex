//! Adaptive tiering must survive the search lanes' state restore: a
//! snapshot carries state, while the compiled-body table stays with the
//! VM and its unchanged program.

use literate_eval::game::{Game, Input};
use lina::vm::Captured;

const HOT: &str = r#"use game;
let n = 0;
let acc = 0;
while !game::quitting() {
    for i in 500 {
        acc = (acc + i * 3 + n) mod 1000003;
    }
    n += 1;
    if n >= 200 { game::quit(); }
    game::yield_frame();
}
"#;

fn ints(g: &mut Game) -> (i64, i64) {
    let n = match g.resolve_name("n") {
        Some(Captured::Int(x)) => x,
        other => panic!("n: {other:?}"),
    };
    let acc = match g.resolve_name("acc") {
        Some(Captured::Int(x)) => x,
        other => panic!("acc: {other:?}"),
    };
    (n, acc)
}

#[test]
fn restore_keeps_tiered_bodies_correct() {
    let mut tiered = Game::compile(HOT).unwrap();
    literate_eval::tiering::enable(&mut tiered.vm);
    let mut control = Game::compile(HOT).unwrap();

    // Async compilation needs later safepoints to install. Run a bounded
    // warm-up while the worker compiles; control takes exactly the same
    // number of frames so the restore comparison below stays aligned.
    for _ in 0..8 {
        tiered.feed_and_frame(Input::default(), vec![]).unwrap();
        control.feed_and_frame(Input::default(), vec![]).unwrap();
    }
    for _ in 0..60 {
        if !tiered
            .vm
            .tier_report()
            .expect("tiering is installed")
            .compiled
            .is_empty()
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
        tiered.feed_and_frame(Input::default(), vec![]).unwrap();
        control.feed_and_frame(Input::default(), vec![]).unwrap();
    }
    let report = tiered.vm.tier_report().expect("tiering is installed");
    assert!(!report.compiled.is_empty(), "the hot loop tiered up");
    assert!(report.failed.is_empty(), "compile failures: {:?}", report.failed);
    for body in &report.compiled {
        assert!(body.chunk_ops > 0, "body {:?} has no op-count metadata", body.body);
        assert!(body.registers > 0, "body {:?} has no register metadata", body.body);
        assert!(body.flush_sites > 0, "body {:?} has no flush-site metadata", body.body);
    }
    assert_eq!(report.total_ops, report.interpreted_ops + report.native_ops);
    let native_before_restore = report.native_ops;

    let snap = tiered.snapshot().unwrap();
    for _ in 0..2 {
        tiered.feed_and_frame(Input::default(), vec![]).unwrap();
    }
    let native_before_rewind = tiered
        .vm
        .tier_report()
        .expect("tiering is installed")
        .native_ops;
    assert!(
        native_before_rewind > native_before_restore,
        "the extra tiered frames counted no native work: before={} after={}",
        native_before_restore,
        native_before_rewind
    );
    for _ in 0..5 {
        control.feed_and_frame(Input::default(), vec![]).unwrap();
    }
    let expected = ints(&mut control);

    tiered.restore(&snap).unwrap();
    let rewound = tiered.vm.tier_report().expect("tiering is installed");
    assert_eq!(
        rewound.native_ops, native_before_rewind,
        "restore rewound cumulative native work"
    );
    for _ in 0..5 {
        tiered.feed_and_frame(Input::default(), vec![]).unwrap();
    }
    assert_eq!(ints(&mut tiered), expected);
    let after = tiered.vm.tier_report().expect("tiering is installed");
    assert!(
        after.native_ops > native_before_restore,
        "restore must not rewind cumulative native work: before={} after={}",
        native_before_restore,
        after.native_ops
    );
    assert!(
        after
            .compiled
            .iter()
            .any(|body| after.native_counts.get(body.body.index()).copied().unwrap_or(0) > 0),
        "no compiled body counted post-compile ops: {:?}",
        after.native_counts
    );
}
