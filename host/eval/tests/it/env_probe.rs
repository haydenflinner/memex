use literate_eval::{live_draws_env, DrawPrim};
use lina::vm::Inspect;

#[test]
fn env_captures_top_level_lets() {
    let src = "let x = 40\nlet name = \"lit\"\nfn show_v() -> int! { x + 2 }\n";
    let (_scenes, _prints, env) = live_draws_env(src).unwrap();
    eprintln!("ENV: {env:?}");
    assert!(env
        .iter()
        .any(|(n, v)| matches!((n.as_str(), v), ("x", Inspect::Int(40)))));
    assert!(env
        .iter()
        .any(|(n, v)| matches!((n.as_str(), v), ("name", Inspect::Str(s)) if s == "lit")));
}

#[test]
fn env_survives_game_loop() {
    let src = "use game\nlet s = 7\nwhile !game::quitting() { s = s + 1; }\nlet done = true\nfn show_v() -> int! { s }\n";
    let (_scenes, _prints, env) = live_draws_env(src).unwrap();
    eprintln!("ENV: {env:?}");
    assert!(env.iter().any(|(n, _)| n == "s"));
    assert!(env.iter().any(|(n, _)| n == "done"));
}

#[test]
fn env_bounded_on_infinite_loop() {
    let src = "let a = 1\nwhile true { a = a + 1; }\nlet never = 9\n";
    let (_s, _p, env) = live_draws_env(src).unwrap();
    eprintln!("ENV: {env:?}");
    assert!(env.iter().any(|(n, _)| n == "a"));
}

#[test]
fn env_run_keeps_cold_live_calls() {
    // The env pass runs after the live calls, which keep the cold-vm
    // semantics they've always had: globals read Null, and each call's
    // result lands in regs[0], which is also `x`'s slot, so a later call
    // reading `x` sees the previous call's return (a pre-existing quirk of
    // injected calls, unchanged by the env pass). Assert the call still
    // completes and produces a Prose prim rather than a crash.
    let src = "let x = 40\nfn show_a() -> int! { 42 }\nfn show_b() -> int! { x }\n";
    let (scenes, _p, env) = live_draws_env(src).unwrap();
    eprintln!("ENV: {env:?}");
    let b = scenes.iter().find(|s| s.name == "show_b").unwrap();
    eprintln!("B: {b:?}");
    assert!(b
        .prims
        .iter()
        .any(|p| matches!(p.prim, DrawPrim::Prose { .. })));
    let a = scenes.iter().find(|s| s.name == "show_a").unwrap();
    let markup = a.prims.iter().find_map(|p| match &p.prim {
        DrawPrim::Prose { markup, .. } => Some(markup.clone()),
        _ => None,
    });
    assert!(
        markup.is_some_and(|m| m.contains("42")),
        "scenes: {scenes:?}"
    );
    // and the env itself is the *correct* value, read after all calls
    assert!(env
        .iter()
        .any(|(n, v)| matches!((n.as_str(), v), ("x", Inspect::Int(40)))));
}

#[test]
fn env_collects_containers() {
    let src = "let xs = [1, 2, 3]\nlet d = { a : 1, b : 2 }\nlet f = false\n";
    let (_s, _p, env) = live_draws_env(src).unwrap();
    eprintln!("ENV: {env:?}");
    assert!(env
        .iter()
        .any(|(n, v)| matches!((n.as_str(), v), ("xs", Inspect::Array(_)))));
    assert!(env
        .iter()
        .any(|(n, v)| matches!((n.as_str(), v), ("f", Inspect::Bool(false)))));
}

#[test]
fn env_flattens_dataframes() {
    let src = r#"use std::polars::*;
fn mk() -> DataFrame {
    table {
        a    b
        1    "x"
        2    "y"
    }
}
let t = mk()
"#;
    let (_s, _p, env) = live_draws_env(src).unwrap();
    eprintln!("ENV: {env:?}");
    let t = env.iter().find(|(n, _)| n == "t").map(|(_, v)| v);
    match t {
        Some(Inspect::Table {
            cols,
            rows,
            dropped,
        }) => {
            assert_eq!(cols, &["a", "b"]);
            assert_eq!(rows.len(), 2);
            assert_eq!(*dropped, 0);
            assert!(matches!(rows[0][0], Inspect::Int(1)));
            assert!(matches!(&rows[0][1], Inspect::Str(s) if s == "x"));
        }
        other => panic!("expected Inspect::Table, got {other:?}"),
    }
}
