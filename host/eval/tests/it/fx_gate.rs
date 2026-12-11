//! Stage 3 host half: `fx::audit_includes` attributes each `use`-included
//! page's top-level `Fx` separately (over the same textual splice the eval
//! path runs), and `fx::compile_gated` refuses to build a program whose peer
//! code exceeds the grant. The load-time check that makes shared pages safe
//! to eval on arrival.

use literate_eval::fx::{audit_includes, compile_gated, splice_marked, IncludeAudit};
use literate_eval::splice_includes;
use shared::Fx;

fn no_pages(_: &str) -> Option<String> {
    None
}

fn audit(own_name: &str, own: &str, pages: &[(&str, &str)]) -> IncludeAudit {
    let map: std::collections::HashMap<String, String> = pages
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    audit_includes(own_name, own, move |n| map.get(n).cloned()).unwrap()
}

#[test]
fn audit_reports_each_pages_top_level_fx() {
    let a = audit(
        "own",
        "use \"kit\";\nlet _x = helper();",
        &[("kit", "fn helper() -> int { int::random(3) }")],
    );
    // own's top level pulls in helper's rng through the call edge; kit's own
    // top level stays pure -- the fn only *would* do rng when called
    let own = a.effects.iter().find(|(n, _)| n == "own").unwrap().1;
    let kit = a.effects.iter().find(|(n, _)| n == "kit").unwrap().1;
    assert!(own.contains(Fx::RNG), "{own}");
    assert_eq!(kit, Fx::empty(), "{kit}");
}

#[test]
fn audit_surfaces_lint_warnings_per_page() {
    let a = audit(
        "own",
        "use \"kit\";\nlet _x = helper();",
        &[("kit", "fn helper() -> int { let unused = 4; 1 }")],
    );
    let w = a
        .warnings
        .iter()
        .find(|w| w.contains("unused"))
        .unwrap_or_else(|| panic!("expected an unused-binding warning: {:?}", a.warnings));
    assert!(w.starts_with("kit"), "{w}");
}

#[test]
fn audit_diags_are_anchored_to_their_page() {
    let a = audit(
        "own",
        "use \"kit\";\nprint(1);",
        &[("kit", "fn helper() -> int { let unused = 4; 1 }")],
    );
    let d = a
        .diags
        .iter()
        .find(|d| d.text.contains("unused"))
        .unwrap_or_else(|| panic!("expected an unused-binding diag: {:?}", a.diags));
    assert_eq!(d.file, "kit");
    // the lint fired on kit's first line, not its concat-space line
    assert_eq!(d.line, 1, "{d:?}");
    assert!(d.text.contains("[kit:1:"), "{}", d.text);
}

#[test]
fn gate_refuses_peer_page_beyond_grant() {
    let err = compile_gated(
        "own",
        "use \"kit\";\nlet _x = helper();",
        Fx::DOC,
        move |n| {
            (n == "kit").then(|| {
                // kit's own top level does rng -- the audit names kit, not the importer
                "fn helper() -> int { int::random(3) }\nlet _r = int::random(9);".to_string()
            })
        },
    )
    .err()
    .expect("an rng-wanting include must not build under a doc grant");
    assert!(err.contains("kit"), "{err}");
}

#[test]
fn gate_admits_fitting_peer_code() {
    let map: std::collections::HashMap<String, String> = [(
        "kit".to_string(),
        "fn helper() -> int { int::random(3) }".to_string(),
    )]
    .into_iter()
    .collect();
    let vm = compile_gated(
        "own",
        "use \"kit\";\nlet _x = helper();",
        Fx::DOC | Fx::RNG,
        move |n| map.get(n).cloned(),
    )
    .unwrap();
    // the program built; the gated include's fn is callable
    drop(vm);
}

#[test]
fn unaudited_calls_need_the_flag() {
    // `[1].len()` declares no #[effects] -- ungraded code only runs when the
    // host explicitly opts into UNAUDITED
    assert!(
        compile_gated("own", "let _x = [1].len();", Fx::ANY, no_pages).is_err(),
        "unaudited calls must not pass an audited-only grant"
    );
    assert!(compile_gated(
        "own",
        "let _x = [1].len();",
        Fx::ANY | Fx::UNAUDITED,
        no_pages
    )
    .is_ok());
}

#[test]
fn splice_marked_matches_splice_includes() {
    // the audit's view must be byte-identical to what the eval path splices --
    // same traversal, same separators, ranges covering each page's text
    let map: std::collections::HashMap<String, String> = [
        ("b".to_string(), "use \"c\";".to_string()),
        ("c".to_string(), "fn deep() -> int { 0 }".to_string()),
    ]
    .into_iter()
    .collect();
    let resolve = |n: &str| map.get(n).cloned();
    let (src, ranges) = splice_marked("own", "use \"b\";\nuse \"c\";\n", resolve).unwrap();
    assert_eq!(
        src,
        splice_includes("use \"b\";\nuse \"c\";\n", resolve).unwrap()
    );
    // own first in the list; the includes in run order (`c` before `b`,
    // which uses it) and own's text last in the source
    let names: Vec<&str> = ranges.iter().map(|(n, _, _)| n.as_str()).collect();
    assert_eq!(names, ["own", "c", "b"]);
    // each page's range covers its own source text exactly
    assert_eq!(&src[ranges[0].1..ranges[0].2], "use \"b\";\nuse \"c\";\n");
    assert_eq!(&src[ranges[1].1..ranges[1].2], "fn deep() -> int { 0 }");
    assert_eq!(&src[ranges[2].1..ranges[2].2], "use \"c\";");
    assert!(src.ends_with("use \"b\";\nuse \"c\";\n"), "own runs last");
}

#[test]
fn missing_include_reports_name() {
    let err = splice_marked("own", "use \"ghost\";", no_pages).unwrap_err();
    assert_eq!(err, vec!["ghost".to_string()]);
}

fn eval_vm(source: &str) -> lina::Vm {
    lina::vm::Vm::compile(source, |api| {
        lina::library::std(api);
        literate_eval::game::install(api);
        literate_eval::sim::install(api);
    })
    .unwrap()
}

/// `sim::new("peer")` resolves peer code at *runtime*. `SimHost::set_grant`
/// makes the native audit every page it pulls in and refuse what escapes the
/// grant, before the peer's Vm ever builds.
#[test]
fn sim_new_peer_code_is_held_to_the_grant() {
    let own = "use sim;\nlet _s = sim::new(\"peer\", 1, 0);";
    let pages: std::collections::HashMap<String, String> =
        [("peer".to_string(), "print(\"hax\");".to_string())]
            .into_iter()
            .collect();
    let mut vm = eval_vm(own);
    literate_eval::sim::SimHost::set_resolver(
        &vm,
        std::rc::Rc::new(move |n| pages.get(n).cloned()),
    );
    literate_eval::sim::SimHost::set_grant(&vm, Fx::DOC | Fx::RNG);
    let err = vm
        .run()
        .err()
        .expect("an io-wanting peer must be refused at load");
    let msg = err.to_string();
    assert!(msg.contains("peer"), "{msg}");
    assert!(msg.contains("refused"), "{msg}");
    assert!(msg.contains("io"), "{msg}");
}

/// The point of annotating the eval natives: a real page that drives the
/// game loop and talks to its channel grades `{doc, yield, net}` (a set a
/// host can actually grant) instead of `UNAUDITED` ("could do anything").
#[test]
fn game_page_grades_narrow_without_unaudited() {
    let a = audit(
        "own",
        "use game;\nuse chan;\nlet _i = game::input();\ngame::yield_frame();\nlet _l = chan::open(\"lobby\");",
        &[],
    );
    let own = a.effects.iter().find(|(n, _)| n == "own").unwrap().1;
    assert_eq!(own, Fx::DOC | Fx::YIELD | Fx::NET, "{own}");
}

/// Before the eval natives carried `#[effects]`, a peer calling `game::*`
/// audited `UNAUDITED` and needed the whole set, a grant couldn't be
/// narrower than "anything". Now a game peer fits `{doc, yield}`.
#[test]
fn sim_new_admits_graded_game_peer() {
    let own = "use sim;\nlet _s = sim::new(\"peer\", 1, 0);";
    let pages: std::collections::HashMap<String, String> = [(
        "peer".to_string(),
        "use game;\ngame::yield_frame();".to_string(),
    )]
    .into_iter()
    .collect();
    let mut vm = eval_vm(own);
    literate_eval::sim::SimHost::set_resolver(
        &vm,
        std::rc::Rc::new(move |n| pages.get(n).cloned()),
    );
    literate_eval::sim::SimHost::set_grant(&vm, Fx::DOC | Fx::YIELD);
    vm.run().unwrap();
}

#[test]
fn sim_new_admits_peer_within_grant() {
    let own = "use sim;\nlet _s = sim::new(\"peer\", 1, 0);";
    let pages: std::collections::HashMap<String, String> =
        [("peer".to_string(), "let _r = int::random(9);".to_string())]
            .into_iter()
            .collect();
    let mut vm = eval_vm(own);
    literate_eval::sim::SimHost::set_resolver(
        &vm,
        std::rc::Rc::new(move |n| pages.get(n).cloned()),
    );
    literate_eval::sim::SimHost::set_grant(&vm, Fx::DOC | Fx::RNG);
    vm.run().unwrap();
}

#[test]
fn check_grades_surface_per_check() {
    // Stage 2 host half: each `check` reports its own inferred `Fx`,
    // `⊆ {rng}` marks it sandbox-safe, and a check reaching `yield`
    // fails with a pump diagnostic instead of running into the budget.
    let report = literate_eval::run_source(
        "use game;\ncheck 1 + 1 == 2;\nfn ticks() -> int { game::yield_frame(); 1 }\ncheck ticks() == 1;",
    );
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    assert_eq!(report.results.len(), 2, "{:?}", report.results);

    let pure = &report.results[0];
    assert!(pure.ok, "{pure:?}");
    assert!(pure.sandbox, "{pure:?}");
    assert_eq!(pure.fx, Vec::<&'static str>::new());

    let pumping = &report.results[1];
    assert!(!pumping.ok, "{pumping:?}");
    assert!(
        pumping.message.contains("frame pump"),
        "{}",
        pumping.message
    );
    assert!(pumping.fx.contains(&"yield"), "{pumping:?}");
    assert!(!pumping.sandbox, "{pumping:?}");
}

#[test]
fn unaudited_check_still_runs() {
    // `.len()` declares no `#[effects]`, so its check grades `unknown()`,
    // which carries the YIELD bit. That's "maybe yields", not "reaches
    // yield": the check must run, not fail the pump-check.
    let report =
        literate_eval::run_source("use game;\nfn n() -> int { [1, 2].len() }\ncheck n() == 2;");
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    let r = &report.results[0];
    assert!(r.ok, "{r:?}");
    assert!(r.fx.contains(&"yield"), "{r:?}");
    assert!(!r.sandbox, "{r:?}");
}
