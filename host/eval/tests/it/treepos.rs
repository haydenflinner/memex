//! Scratch bisect for the treepos seed failure. Steps each page and
//! reports the op count where it faults.

use literate_eval::game::{Game, Input};
use std::collections::HashMap;

fn pages() -> HashMap<String, std::path::PathBuf> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    let mut pages = HashMap::new();
    for dir_name in ["games", "lessons", "story", "mel"] {
        for entry in std::fs::read_dir(root.join(dir_name)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) == Some("lina") {
                pages.insert(
                    path.file_stem().unwrap().to_str().unwrap().to_lowercase(),
                    path,
                );
            }
        }
    }
    pages
}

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
    let pages = pages();
    // bisect: kit alone runs its top-level lets + defs in frame 0
    {
        let kit = std::fs::read_to_string(&pages["treepos-kit"]).unwrap();
        let mut g = Game::compile(&kit).unwrap_or_else(|e| panic!("kit compile {e}"));
        match g.feed_and_frame(Input::default(), vec![]) {
            Ok(_) => {}
            Err(e) => panic!("kit: {e} (steps={})", g.steps),
        }
    }

    for name in ["treepos-0", "treepos-1", "treepos-2", "treepos-3"] {
        let path = &pages[name];
        let src = std::fs::read_to_string(path).unwrap();
        let src = literate_eval::splice_includes(&src, |inc| {
            pages
                .get(&inc.to_lowercase())
                .and_then(|p| std::fs::read_to_string(p).ok())
        })
        .unwrap();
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
