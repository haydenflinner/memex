//! The switchboard's rules (`web/lessons/switchboard-kit.mimas`) among
//! the people who lie to it (`switchboard-world`): the page's checks
//! search every tape of four actions and name the shortest tape that
//! breaks each naive rule. `switchboard-wire` is the door the Rust edge
//! calls (`host/switchboard`), and `site-kit` is the projector it runs.
//!
//! The pages are read from disk at run time, so a page edit needs no
//! rebuild: `tools/build-lock cargo test -p literate-eval
//! --no-default-features --features gen --profile perf --test it --
//! switchboard::`.

fn checks(name: &str, least: usize) {
    let page = crate::shipped(name).unwrap_or_else(|| panic!("no page {name}"));
    let src = literate_eval::splice_includes(&page, crate::shipped).unwrap();
    let rep = literate_eval::run_source(&src);
    assert!(rep.compile_error.is_none(), "{name}: {:?}", rep.compile_error);
    assert!(rep.top_level_error.is_none(), "{name}: {:?}", rep.top_level_error);
    let bad: Vec<_> = rep.results.iter().filter(|r| !r.ok).map(|r| r.message.clone()).collect();
    assert!(bad.is_empty(), "{name}: failing checks: {bad:#?}");
    assert!(rep.check_count() >= least, "{name}: checks ran: {}", rep.check_count());
}

// r[verify switchboard.authority]
// r[verify switchboard.once]
// r[verify switchboard.answer.bound]
// r[verify switchboard.attention]
// r[verify switchboard.screen-first]
// r[verify switchboard.owner-turn]
// r[verify switchboard.narrow]
// r[verify switchboard.end]
// r[verify switchboard.fence]
// r[verify switchboard.draft]
// r[verify switchboard.reviewed-is-live]
#[test]
fn switchboard_world_page_checks() {
    checks("switchboard-world", 70);
}

// r[verify switchboard.desk]
#[test]
fn switchboard_kit_and_wire_page_checks() {
    checks("switchboard-kit", 15);
    checks("switchboard-wire", 14);
}

/// `site-kit` projects a page's cards to a website. Its checks pin that
/// no card can add a tag, a script, a style or an address of its own.
// r[verify switchboard.edge.project]
#[test]
fn site_kit_page_checks() {
    checks("site-kit", 20);
}
