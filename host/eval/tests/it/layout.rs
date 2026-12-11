//! `layout::*`. The taffy-backed flexbox natives: build a tree, compute
//! it in a box, read `[layout::Rect]`. The checks live in `layout.mimas`'s
//! `check` lines so they run through `run_source` like any page's.

use literate_eval::run_source;

const SRC: &str = include_str!("layout.lina");

#[test]
fn layout_checks_pass() {
    let report = run_source(SRC);
    assert!(
        report.check_count() >= 15,
        "layout.mimas should exercise the module — only {} checks ran",
        report.check_count()
    );
    assert!(report.ok(), "layout.mimas: {}", report.summary());
}
