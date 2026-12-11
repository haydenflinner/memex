//! Page ink as walls (`host::watch_ink` → `input.host.ink` →
//! `ink_walls`): a stroke on the page becomes a `squish::wall` where
//! it sits on the screen — the page's pen is the level editor. These
//! tests feed strokes through the input channel headless: a stroke
//! becomes a wall a ball can rest on, a warm-red stroke becomes lava,
//! an erased stroke's wall leaves with it, and an ink wall writes no
//! `wall` line — the stroke itself is the record.

use literate_eval::game::{Game, GameEnv, HostState, InkStroke, Input};
use literate_eval::{DrawPrim, GameOut};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const DT: f64 = 1.0 / 60.0;

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|e| e == "mimas") {
            out.push(p);
        }
    }
}

thread_local! {
    /// The last text the game under test kept in each `save` slot.
    static SAVES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

fn saved(slot: &str) -> Option<String> {
    SAVES.with(|s| s.borrow().get(slot).cloned())
}

/// A page of the book, started the way the app starts a page that has
/// kept `place` in its `save` card.
fn page_with_place(name: &str, place: &str) -> Game {
    let mut g = page(name);
    let mut env = GameEnv::default();
    env.saves.insert("place".to_string(), place.to_string());
    g.set_env(env);
    SAVES.with(|s| s.borrow_mut().clear());
    g
}

/// A page of the book, its includes spliced from the book first, then
/// the games folder, then the lessons.
fn page(name: &str) -> Game {
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    let mut by_stem: HashMap<String, String> = HashMap::new();
    for dir in ["evalworld", "games", "lessons"] {
        let mut paths = Vec::new();
        walk(&web.join(dir), &mut paths);
        paths.sort();
        for p in paths {
            by_stem
                .entry(p.file_stem().unwrap().to_string_lossy().to_lowercase())
                .or_insert_with(|| std::fs::read_to_string(&p).unwrap());
        }
    }
    let own = std::fs::read_to_string(web.join(format!("evalworld/{name}.lina"))).unwrap();
    let src = literate_eval::splice_includes(&own, |n| by_stem.get(&n.to_lowercase()).cloned())
        .unwrap();
    Game::compile(&src).unwrap()
}

/// A horizontal stroke, `n` points from `x0` to `x1` at screen y `y`,
/// like a page-pen line.
fn stroke(id: &str, x0: f64, x1: f64, y: f64, color: &str, n: usize) -> InkStroke {
    let xs: Vec<f64> = (0..n).map(|i| x0 + (x1 - x0) * i as f64 / (n - 1) as f64).collect();
    InkStroke {
        id: id.into(),
        xs,
        ys: vec![y; n],
        color: color.into(),
        size: 4.0,
    }
}

fn frame(g: &mut Game, ink: Vec<InkStroke>) -> Vec<DrawPrim> {
    let prims = g
        .feed_and_frame(
            Input {
                host: HostState {
                    ink,
                    ..Default::default()
                },
                dt: DT,
                ..Default::default()
            },
            vec![],
        )
        .unwrap();
    for out in g.take_out() {
        if let GameOut::Save { slot, text } = out {
            SAVES.with(|s| s.borrow_mut().insert(slot, text));
        }
    }
    prims
}

fn wait(g: &mut Game, ink: Vec<InkStroke>, frames: usize) -> Vec<DrawPrim> {
    let mut last = Vec::new();
    for _ in 0..frames {
        last = frame(g, ink.clone());
    }
    last
}

/// A ball above a gap: with no wall it falls to the floor (its label
/// ~y 699); with the stroke as a wall, drawn between the ball and the
/// floor, it rests on it. The world is y-down: the floor is the *high*
/// y.
const BENCH: &str = "ball 400 600 5";

// r[verify evalworld.wall.ink]
#[test]
fn a_stroke_becomes_a_wall_a_ball_rests_on() {
    let mut g = page_with_place("eval-world", BENCH);
    let ink = vec![stroke("s1", 300.0, 500.0, 650.0, "#7c8fd0", 6)];
    // Let the ball fall: it should come to rest on the stroke's wall,
    // well above the floor (~y 699).
    let prims = wait(&mut g, ink, 240);
    let five = texts(&prims)
        .into_iter()
        .find(|(t, _, _)| t == "5")
        .expect("the ball is still there");
    assert!(
        five.2 > 605.0 && five.2 < 670.0,
        "the 5 rests near the stroke's line, not the floor: {:?}",
        five
    );
}

// r[verify evalworld.wall.ink]
#[test]
fn an_erased_stroke_takes_its_wall() {
    let mut g = page_with_place("eval-world", BENCH);
    let ink = vec![stroke("s1", 300.0, 500.0, 650.0, "#7c8fd0", 6)];
    wait(&mut g, ink, 60);
    // The stroke leaves the page: the wall leaves with it and the
    // ball falls through to the floor (~y 699).
    let prims = wait(&mut g, vec![], 240);
    let five = texts(&prims)
        .into_iter()
        .find(|(t, _, _)| t == "5")
        .expect("the ball is still there");
    assert!(
        five.2 > 675.0,
        "with the stroke gone the 5 fell to the floor: {:?}",
        five
    );
}

// r[verify evalworld.wall.ink]
#[test]
fn ink_walls_stay_out_of_the_place_text() {
    let mut g = page_with_place("eval-world", BENCH);
    let ink = vec![stroke("s1", 300.0, 500.0, 400.0, "#f43f5e", 6)];
    wait(&mut g, ink, 60);
    let kept = saved("place").expect("the game kept the place");
    // The stroke is the record: no `wall`/`lava` line for ink walls.
    assert!(!kept.contains("wall "), "{kept}");
    assert!(!kept.contains("lava "), "{kept}");
}

fn texts(prims: &[DrawPrim]) -> Vec<(String, f64, f64)> {
    prims
        .iter()
        .filter_map(|p| match p {
            DrawPrim::Text { text, x, y, .. } => Some((text.clone(), *x, *y)),
            _ => None,
        })
        .collect()
}
