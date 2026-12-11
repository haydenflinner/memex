//! The `paperbot` module's natives resolve in a game page, on the game
//! host and on the check host the corpus gate uses. The gate once failed
//! games/paperbotlink.mimas on `paperbot::estop`: its `LIBS` list lacked
//! `paperbot`, so it spliced the page games/paperbot.mimas in place of
//! the module.

use literate_eval::game::Game;

fn compiles(call: &str) -> Result<(), String> {
    let src = format!("use game;\nuse paperbot;\n\nloop {{\n    {call}\n    game::yield_frame();\n}}\n");
    Game::compile(&src).map(|_| ()).map_err(|e| format!("{e:?}"))
}

// r[verify device.paperbot]
#[test]
fn every_paperbot_native_resolves() {
    let mut bad = vec![];
    for call in [
        "let pb = paperbot::state();",
        "paperbot::lease();",
        "paperbot::release();",
        "paperbot::estop(true);",
        "paperbot::estop(false);",
        "paperbot::cmd(1, 0.5, 200.0);",
    ] {
        if let Err(e) = compiles(call) {
            bad.push(format!("{call}\n  {}", e.lines().take(6).collect::<Vec<_>>().join("\n  ")));
        }
    }
    assert!(bad.is_empty(), "paperbot natives that do not resolve:\n{}", bad.join("\n"));
}

/// The shape games/paperbotlink.mimas uses: the call inside a key arm of
/// a match, inside a fn the game loop calls.
#[test]
fn estop_resolves_inside_a_key_handler() {
    let src = r##"use game;
use paperbot;

fn tick(evs: [Ev]) {
    for e in evs {
        match e {
            Ev::KeyDown { key } => {
                if key == Key::Z {
                    paperbot::estop(true);
                }
            },
            _ => {},
        }
    }
}

loop {
    tick(game::events());
    game::yield_frame();
}
"##;
    if let Err(e) = Game::compile(src) {
        panic!("{e:?}");
    }
}

/// The corpus gate compiles game pages through `run_source` (the check
/// host). Every paperbot native must resolve there too.
#[test]
fn every_paperbot_native_resolves_on_the_check_host() {
    let mut bad = vec![];
    for call in ["let pb = paperbot::state();", "paperbot::lease();", "paperbot::release();", "paperbot::estop(true);", "paperbot::cmd(1, 0.5, 200.0);"] {
        let src = format!("use game;\nuse paperbot;\n\nloop {{\n    {call}\n    game::yield_frame();\n}}\n");
        let rep = literate_eval::run_source(&src);
        if let Some(e) = rep.compile_error {
            bad.push(format!("{call}\n  {}", e.lines().take(8).collect::<Vec<_>>().join("\n  ")));
        }
    }
    assert!(bad.is_empty(), "paperbot natives that do not resolve on the check host:\n{}", bad.join("\n"));
}
