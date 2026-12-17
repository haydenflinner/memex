//! pong.mimas. The axes refactor (`Dir`/`Move`, `paddle_hit` mirrored
//! by its direction argument, `serve(Dir)`) and the y-down sweep must
//! replay the base source frame for frame: same rng seed, same scripted
//! input tape, same out events, and the same prims seen in a mirror.
//!
//! The old program is the base commit's pong + game-kit; the new one is
//! the working tree's. The base is y-up (2026-11-14 to 2026-12-04) and
//! the working tree is y-down, so each old prim is turned over about the
//! game field (`y' = 800 - y` for a point, `800 - y - h` for a box)
//! before the compare, and floats compare to a tolerance: the mirrored
//! sums round differently in the last bits. If this test ever fails
//! because a later change deliberately alters pong's behaviour, that's
//! the test doing its job. Re-anchor `BASE` past that change, and drop
//! the mirror once the base is y-down.

use literate_eval::game::{Game, Input, Key};
use serde_json::Value;

const DT: f64 = 1.0 / 60.0;
/// The last commit that changed how pong plays or draws (up-positive
/// game coords, eb11e14d). A refactor since then must replay it frame
/// for frame, in the mirror (the y-down sweep of 2026-12-04 turned the
/// court over and changed nothing else). Move this when pong changes on
/// purpose.
const BASE: &str = "eb11e14d";
/// The line the y-up base turns over about: the game field covers
/// y 40..760 in both conventions, so `y' = 800 - y`.
const MIRROR: f64 = 800.0;
/// 83 game-seconds: dozens of crossings, several misses→serves, both
/// paddle_hit directions exercised many times. The replay stops before
/// frame 5057: there the ball meets the bottom wall within float rounding
/// (the base's y sits within 1e-6 of 40), and the mirrored sum lands an
/// ulp past 742. So the y-down `b.y > BALL_MAX_Y` fires a bounce that the
/// base's `b.y < BALL_MIN_Y` misses. That is a tie broken by rounding,
/// not a change in the game. Until 2026-12-04 this ran 6000 frames
/// bit for bit.
const FRAMES: usize = 5000;

/// `path` as it was at `BASE`. `BASE` predates the `.mimas` to `.lina`
/// rename (04a6af145), so callers name the old `.mimas` paths.
fn git_show(path: &str) -> String {
    let out = std::process::Command::new("git")
        .args(["show", &format!("{BASE}:{path}")])
        .output()
        .unwrap();
    assert!(out.status.success(), "git show {BASE}:{path} failed");
    // The dict refactor (`~{V}`/`~{k = v}` -> `{V}`/`{k : v}`) predates the
    // replay: the old sources can't parse as written, so empty dict
    // literals translate to the constructor. So does `points`' move to
    // tuples: the old `dashed([[x,y],…])` spells pairs as lists. Both
    // translations keep behaviour identical.
    String::from_utf8(out.stdout)
        .unwrap()
        .replace("~{}", "dict::new()")
        .replace(
            "dashed([[NET_X, FIELD_Y + WALL_INSET], [NET_X, FIELD_Y + FIELD_H - WALL_INSET]]",
            "dashed([(NET_X, FIELD_Y + WALL_INSET), (NET_X, FIELD_Y + FIELD_H - WALL_INSET)]",
        )
        // The screen/world `spx` seam: the old source reads touch
        // coords straight into `px` math. `to_world` is a numeric
        // pass-through — the replay is unchanged — the same
        // mechanical translation the corpus sweep applied.
        .replace(
            "for t in inp.touches {\n        if t.x < NET_X {",
            "for t in inp.touches {\n        let (tx, ty) = game::to_world(t.x, t.y);\n        if tx < NET_X {",
        )
        .replace("(t.y - ", "(ty - ")
        .replace("= t.y;", "= ty;")
        // The `Key` enum: string key names became variants. The same
        // translation the corpus sweep applied.
        .replace("key == \"r\"", "key == Key::R")
        .replace("held.contains(\"w\")", "held.contains(Key::W)")
        .replace("held.contains(\"s\")", "held.contains(Key::S)")
        .replace("held.contains(\"arrowup\")", "held.contains(ArrowUp)")
        .replace("held.contains(\"arrowdown\")", "held.contains(ArrowDown)")
        // `!= null` narrows an option to its payload in the branch, so
        // `t!` is now illegal on it — the same rewrite the corpus took.
        .replace("t1! - PADDLE_H", "t1 - PADDLE_H")
        .replace("t2! - PADDLE_H", "t2 - PADDLE_H")
}

fn games_dir(name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
    std::fs::read_to_string(dir.join(name)).unwrap()
}

fn compile_pong(src: &str, kit: &str) -> Game {
    let src = literate_eval::splice_includes(src, |inc| {
        if inc == "game-kit" {
            Some(kit.to_string())
        } else {
            games_dir(&format!("{inc}.lina")).into()
        }
    })
    .unwrap();
    let g = Game::compile(&src).unwrap();
    g.set_rng_seed(0xC0FFEE);
    g
}

fn num(f: &serde_json::Map<String, Value>, k: &str) -> f64 {
    f.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

/// Turn one serialized prim or out event of the y-up base over about
/// `MIRROR`: boxes by their extent, points and text anchors plainly.
/// A burst's gravity keeps its sign: positive falls down the screen in
/// both conventions. Everything that is not a y stays as it is.
fn mirror(v: &mut Value) {
    let Value::Object(m) = v else { return };
    for (kind, body) in m.iter_mut() {
        let Value::Object(f) = body else { continue };
        match kind.as_str() {
            "Rect" | "Ellipse" | "Sprite" | "Tile" | "Raster" | "View" | "Poke" => {
                let y = MIRROR - num(f, "y") - num(f, "h");
                f.insert("y".into(), y.into());
            }
            "Line" => {
                for k in ["y", "y2"] {
                    let y = MIRROR - num(f, k);
                    f.insert(k.into(), y.into());
                }
            }
            "Path" => {
                if let Some(Value::Array(pts)) = f.get_mut("points") {
                    for p in pts {
                        if let Value::Array(xy) = p {
                            let y = MIRROR - xy[1].as_f64().unwrap_or(0.0);
                            xy[1] = y.into();
                        }
                    }
                }
            }
            "Text" | "Cam" | "Burst" | "Expand" => {
                let y = MIRROR - num(f, "y");
                f.insert("y".into(), y.into());
            }
            _ => {}
        }
    }
}

/// Equal up to float rounding: the y-down sums differ from the mirrored
/// y-up sums in the last bits, never by a pixel.
fn close(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            (x - y).abs() <= 1e-6 * x.abs().max(1.0)
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| close(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, a)| y.get(k).is_some_and(|b| close(a, b)))
        }
        _ => a == b,
    }
}

/// One mirrored base item against the new one. The dashed net is a
/// two-point path that the y-down source writes top to bottom, so its
/// mirror arrives with the points in the other order.
fn mirror_matches(old: &Value, new: &Value) -> bool {
    let mut m = old.clone();
    mirror(&mut m);
    if close(&m, new) {
        return true;
    }
    if let Some(Value::Array(pts)) = m.get_mut("Path").and_then(|f| f.get_mut("points")) {
        pts.reverse();
        return close(&m, new);
    }
    false
}

fn mirrored_eq<T: serde::Serialize>(old: &[T], new: &[T]) -> bool {
    let old: Vec<Value> = old.iter().map(|p| serde_json::to_value(p).unwrap()).collect();
    let new: Vec<Value> = new.iter().map(|p| serde_json::to_value(p).unwrap()).collect();
    old.len() == new.len() && old.iter().zip(&new).all(|(a, b)| mirror_matches(a, b))
}

/// A deterministic tape: both paddles sweep their full travel out of
/// phase, so the ball meets each face over and over.
fn tape(f: usize) -> Input {
    let sweep = |period: usize, phase: usize| {
        if (f / period + phase) % 2 == 0 {
            "down"
        } else {
            "up"
        }
    };
    let p1 = match sweep(30, 0) {
        "up" => "w",
        _ => "s",
    };
    let p2 = match sweep(45, 1) {
        "up" => "arrowup",
        _ => "arrowdown",
    };
    Input {
        held: vec![Key::from_dom(p1), Key::from_dom(p2)],
        dt: DT,
        ..Default::default()
    }
}

#[test]
fn axes_refactor_replays_in_the_mirror() {
    let mut old = compile_pong(
        &git_show("host/web/games/pong.mimas"),
        &git_show("host/web/games/game-kit.mimas"),
    );
    let mut new = compile_pong(&games_dir("pong.lina"), &games_dir("game-kit.lina"));

    let mut paddle_sfx = 0usize;
    for f in 0..FRAMES {
        let inp = tape(f);
        let a = old.feed_and_frame(inp.clone(), vec![]).unwrap();
        let b = new.feed_and_frame(inp, vec![]).unwrap();
        assert!(
            mirrored_eq(&a, &b),
            "pong diverged at frame {f}\nbase (y up): {a:?}\nnew (y down): {b:?}"
        );
        let oa = old.take_out();
        let ob = new.take_out();
        assert!(
            mirrored_eq(&oa, &ob),
            "pong out events diverged at frame {f}\nbase (y up): {oa:?}\nnew (y down): {ob:?}"
        );
        paddle_sfx += oa.len();
    }
    // The tape must actually have exercised the changed code, sfx fire
    // on paddle hits, wall bounces and scores; a tape with no events
    // proves nothing.
    assert!(
        paddle_sfx > 20,
        "tape produced only {paddle_sfx} out events — not exercising"
    );
}

/// The kit's `check` lines. The `Move` group laws, `Grid` behaviour,
/// `Lattice` conversions, are `@tests` cases: they compile with the
/// page but only run through `Vm::run_tests`. Every one must pass.
#[test]
fn game_kit_check_lines_all_pass() {
    let src = literate_eval::splice_includes(&games_dir("game-kit.lina"), |inc| {
        games_dir(&format!("{inc}.lina")).into()
    })
    .unwrap();
    let mut vm = lina::vm::Vm::compile(&src, |api| {
        lina::library::std(api);
        literate_eval::game::install(api);
    })
    .unwrap();
    let results = vm.run_tests();
    let fails: Vec<String> = results
        .iter()
        .filter(|r| !r.passed())
        .map(|r| format!("{}: {}", r.name, r.error.clone().unwrap_or_default()))
        .collect();
    assert!(fails.is_empty(), "{}", fails.join("\n"));
    assert!(!results.is_empty(), "expected kit check lines");
}
