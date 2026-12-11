//! Smoke for the structured-IR wasm lane (`wgame.rs`): instrumented
//! compile → instantiate → frames → `take_hits` drain → snapshot/restore
//! — all over the tagged-heap ABI (str objects, dict, [k,v] pairs).

use literate_eval::coverage;
use literate_eval::game::{Input, Key};
use literate_eval::wgame::WasmGame;

/// Small game touching the pieces that used to be resume-only:
/// str equality on a `held` array, a dict field, a `[str]` field,
/// formatted text, an `if`-ladder (decision coverage), float math
/// (inlined `float::*`), and a draw call the host captures.
const SRC: &str = r##"use game;

struct W {
    x: float, score: int, got: [str], hist: {int}, name: str,
}

fn init() -> W {
    W {
        x = 0.0, score = 0, got = [], hist = {right : 100, left : 100}, name = "racer",
    }
}

fn tick(w: W, inp: Input, evs: [Ev]) -> W {
    if inp.held.contains(Key::ArrowRight) {
        w.x += 1.5;
        w.score += 10;
        w.hist["right"] = w.hist["right"]! + 1;
    } else if inp.held.contains(Key::ArrowLeft) && w.x > 0.0 {
        w.x -= 0.5;
        w.hist["left"] = w.hist["left"]! + 1;
    }
    if inp.mouse_down {
        w.got.push("click");
    }
    w.x = w.x.max(0.0).min(960.0);
    let _tag = f"x={w.x.floor().to_int()}";
    w
}

fn draw(w: W) {
    game::rect(w.x * 1.0px, 10.0px, 20.0px, 20.0px, "#ff0000", "", 0.0px);
    game::text(40.0px, 40.0px, w.name, 12.0px, "#ffffff");
}
"##;

#[test]
fn wasm_lane_frames_drain_and_restore() {
    let plan = coverage::instrument(SRC, None).unwrap();
    let mut g = WasmGame::compile_cov(&plan).unwrap();

    let mut inp = Input::default();
    inp.held.push(Key::ArrowRight);
    inp.dt = 0.016;
    for _ in 0..4 {
        g.feed_and_frame(inp.clone(), Vec::new()).unwrap();
    }
    let h = g.take_hits();
    assert!(
        h.points.iter().any(|&c| c > 0),
        "no coverage points drained from the wasm lane"
    );

    // sample reads through the tagged instance: w.x is a float field,
    // w.score an int, w.name a str pointer
    let px = g.sample(&["w.x".to_string()]);
    assert!(px[0].is_some_and(|v| v > 0.0), "w.x sample: {px:?}");

    // snapshot, mutate, restore, re-run, same state must resume
    let s0 = g.snapshot().unwrap();
    for _ in 0..3 {
        g.feed_and_frame(inp.clone(), Vec::new()).unwrap();
    }
    let ahead = g.sample(&["w.x".to_string()])[0].unwrap();
    g.restore(&s0).unwrap();
    let back = g.sample(&["w.x".to_string()])[0].unwrap();
    assert!(back < ahead, "restore didn't rewind w.x: {back} !< {ahead}");
    for _ in 0..3 {
        g.feed_and_frame(inp.clone(), Vec::new()).unwrap();
    }
    let again = g.sample(&["w.x".to_string()])[0].unwrap();
    assert_eq!(
        ahead, again,
        "re-run after restore diverged: {again} != {ahead}"
    );
}

/// A game whose `tick` and `draw` match on payload enums, plus the inline
/// float math (`clamp`, `min`, `max`). The wasm lane once took the default
/// arm of every payload-enum `match` (mimas b30ba45 fixed `Switch`), and
/// `clamp` was a host import. Both lanes must draw the same prims.
const ENUM_SRC: &str = r##"use game;

enum Mover { Walk { dx: float }, Jump { dy: float, g: float }, Rest }

struct W { x: float, y: float, m: Mover, n: int }

fn init() -> W {
    W { x = 10.0, y = 100.0, m = Mover::Walk { dx = 3.0 }, n = 0 }
}

fn step(w: W) -> W {
    match w.m {
        Mover::Walk { dx } => { w.x += dx; }
        Mover::Jump { dy, g } => {
            w.y -= dy;
            w.m = Mover::Jump { dy = dy - g, g };
        }
        Mover::Rest => {}
    }
    w
}

fn tick(w: W, inp: Input, evs: [Ev]) -> W {
    w.n += 1;
    if w.n == 3 { w.m = Mover::Jump { dy = 8.0, g = 2.0 }; }
    if w.n == 7 { w.m = Mover::Rest; }
    w = step(w);
    w.x = w.x.clamp(0.0, 40.0);
    w.y = w.y.max(80.0).min(120.0);
    w
}

fn draw(w: W) {
    let h = match w.m {
        Mover::Walk { dx } => dx * 2.0,
        Mover::Jump { dy, g } => dy + g,
        Mover::Rest => 1.0,
    };
    game::rect(w.x * 1.0px, w.y * 1.0px, 10.0px, h * 1.0px, "#00ff00", "", 0.0px);
}
"##;

#[test]
fn wasm_lane_enum_match_draws_as_the_interpreter() {
    use literate_eval::game::Game;
    let plan = coverage::instrument(ENUM_SRC, None).unwrap();
    let mut vm = Game::compile_cov(&plan).unwrap();
    let mut wg = WasmGame::compile_cov(&plan).unwrap();
    vm.set_primcap(true);
    wg.set_primcap(true);
    let mut inp = Input::default();
    inp.dt = 0.016;
    let mut drew = 0;
    for f in 0..10 {
        let a = vm.feed_and_frame(inp.clone(), Vec::new()).unwrap();
        let b = wg.feed_and_frame(inp.clone(), Vec::new()).unwrap();
        assert_eq!(a, b, "frame {f}: interpreter and wasm lane drew differently");
        drew += a.len();
    }
    assert!(drew >= 10, "the game drew {drew} prims in 10 frames");
}
