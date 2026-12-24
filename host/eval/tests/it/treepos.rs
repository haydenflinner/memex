//! Scratch bisect for the treepos seed failure. Steps each page and
//! reports the op count where it faults.

use literate_eval::game::{Game, Input};
/// Minimal repro attempts, which shape drops the null?
#[test]
fn treepos_repro() {
    for (label, src) in [
        (
            "global-read-in-fn",
            r#"
use game;
fn freq() -> [float] { [0.5, 1.0] }
let CUM = freq();
fn pick() -> float { CUM[0] }
let v = pick();
while !game::quitting() { game::yield_frame(); }
"#,
        ),
        (
            "len-of-global",
            r#"
use game;
let CUM = [0.5, 1.0];
fn pick() -> int { CUM.len() }
let v = pick();
while !game::quitting() { game::yield_frame(); }
"#,
        ),
        (
            "struct-field-init-call",
            r#"
use game;
fn freq() -> [float] { [0.5, 1.0] }
let CUM = freq();
fn pick() -> float { CUM[0] }
struct W { v: float }
let w = W { v = pick() };
while !game::quitting() { game::yield_frame(); }
"#,
        ),
        (
            "two-globals-second-read",
            r#"
use game;
fn freq(x: float) -> [float] { [x, 1.0] }
let A = freq(0.5);
let B = freq(0.25);
fn pick() -> float { B[0] }
let v = pick();
while !game::quitting() { game::yield_frame(); }
"#,
        ),
        (
            "global-arg-nested",
            r#"
use game;
fn freq(x: float) -> [float] { [x, 1.0] }
let A = freq(0.5);
let B = freq(0.25);
fn bsearch(arr: [float], v: float) -> int { arr.len() }
fn word(i: int) -> str {
    let ch = "ab"[bsearch(B, 0.5) mod 2];
    f"x{i}{ch}"
}
fn outer() -> str { word(3) }
let v = outer();
while !game::quitting() { game::yield_frame(); }
"#,
        ),
        (
            "global-arg-in-let-field",
            r#"
use game;
fn freq(x: float) -> [float] { [x, 1.0] }
let B = freq(0.25);
fn bsearch(arr: [float]) -> int { arr.len() }
struct W { word: str, text: str }
let w = W { word = "ok", text = "ab"[bsearch(B) mod 2] };
while !game::quitting() { game::yield_frame(); }
"#,
        ),
        (
            "rand-word-shape",
            r#"
use game;
const LETTERS_FREQ = [0.5, 0.5];
fn cumulative(letters: str) -> [float] {
    let freq: [float] = [];
    for c in letters { freq.push(LETTERS_FREQ[0]); }
    freq
}
let CUM = cumulative("ab");
fn bsearch(arr: [float], v: float) -> int { arr.len() - 1 }
fn word() -> str {
    let ch = "ab"[bsearch(CUM, 0.5)];
    f"x{ch}"
}
let w0 = word();
while !game::quitting() { game::yield_frame(); }
"#,
        ),
    ] {
        let mut g = Game::compile(src).unwrap_or_else(|e| panic!("{label}: compile {e}"));
        for i in 0..3 {
            match g.feed_and_frame(Input::default(), vec![]) {
                Ok(_) => {}
                Err(e) => panic!("{label} frame {i}: {e} (steps={})", g.steps),
            }
            if g.finished {
                break;
            }
        }
    }
}

#[test]
fn treepos_pages_step() {
    // bisect: kit alone runs its top-level lets + defs in frame 0
    {
        let kit = std::fs::read_to_string(literate_eval::shipped::find("treepos-kit").unwrap()).unwrap();
        let mut g = Game::compile(&kit).unwrap_or_else(|e| panic!("kit compile {e}"));
        match g.feed_and_frame(Input::default(), vec![]) {
            Ok(_) => {}
            Err(e) => panic!("kit: {e} (steps={})", g.steps),
        }
    }

    for name in ["treepos-0", "treepos-1", "treepos-2", "treepos-3"] {
        let src = crate::spliced(name);
        let calls_data = src.match_indices("data(").any(|(i, _)| {
            i == 0
                || (!src.as_bytes()[i - 1].is_ascii_alphanumeric() && src.as_bytes()[i - 1] != b'_')
        });
        let src = if calls_data && !src.contains("fn data") {
            format!("use std::polars::*;\nfn data(name: str) -> DataFrame! {{\n    raise \"no data cells in the eval test\"\n}}\n{src}")
        } else {
            src
        };
        let mut g = Game::compile(&src).unwrap_or_else(|e| panic!("{name}: compile {e}"));
        for i in 0..3 {
            match g.feed_and_frame(Input::default(), vec![]) {
                Ok(_) => {}
                Err(e) => panic!("{name} frame {i}: {e} (steps={})", g.steps),
            }
            if g.finished {
                break;
            }
        }
    }
}
