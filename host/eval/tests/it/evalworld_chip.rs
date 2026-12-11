//! `open chip:nand` shows the transistor machine the chip lowered
//! to (`chip-kit`'s `transistor_place`): two `gate`s sorting over
//! funnel walls, a `list` in each keep pocket, lava on the discard
//! floors, and takes whose hands latch the gates and drop a `0`
//! through them. With `a` and `b` latched `1` the `0` survives to
//! `out`; with `a` latched `0` it burns on the discard floor and the
//! default `1` the late hand walks over lands instead.

use literate_eval::game::{Ev, Game, GameEnv, Input, Key};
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

/// A page started with several `save` cards: `(slot, text)` each.
fn page_with_saves(name: &str, saves: &[(&str, &str)]) -> Game {
    let mut g = page(name);
    let mut env = GameEnv::default();
    for (slot, text) in saves {
        env.saves.insert(slot.to_string(), text.to_string());
    }
    g.set_env(env);
    SAVES.with(|s| s.borrow_mut().clear());
    g
}

/// A page of the book, its includes spliced from the book first, then
/// the games folder, then the lessons (the chips page includes the
/// lessons' `n2t-lib`).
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

/// The hand: where the mouse is and whether its button is down. These
/// tests only type with it; the takes' own hands do the carrying.
struct Hand {
    x: f64,
    y: f64,
    down: bool,
}

impl Hand {
    fn frame(&self, g: &mut Game, evs: Vec<Ev>) -> Vec<DrawPrim> {
        let prims = g
            .feed_and_frame(
                Input {
                    mouse_x: self.x,
                    mouse_y: self.y,
                    mouse_down: self.down,
                    dt: DT,
                    ..Default::default()
                },
                evs,
            )
            .unwrap();
        for out in g.take_out() {
            if let GameOut::Save { slot, text } = out {
                SAVES.with(|s| s.borrow_mut().insert(slot, text));
            }
        }
        prims
    }
    fn wait(&self, g: &mut Game, frames: usize) -> Vec<DrawPrim> {
        let mut last = Vec::new();
        for _ in 0..frames {
            last = self.frame(g, vec![]);
        }
        last
    }
    fn type_line(&self, g: &mut Game, text: &str) {
        let mut keys: Vec<Key> = text.chars().map(|c| Key::from_dom(&c.to_string())).collect();
        keys.push(Key::Enter);
        for key in keys {
            self.frame(g, vec![Ev::KeyDown { key, player: 0 }]);
        }
    }
}

fn idle_hand() -> Hand {
    Hand {
        x: 900.0,
        y: 100.0,
        down: false,
    }
}

/// Whether a point is in the menu at the top left of the stage: the
/// two rows of tool icons and the pedals under them (y grows down).
fn in_menu(x: f64, y: f64) -> bool {
    (80.0..620.0).contains(&x) && y < 170.0
}

fn texts(prims: &[DrawPrim]) -> Vec<(String, f64, f64)> {
    prims
        .iter()
        .filter_map(|p| match p {
            DrawPrim::Text { text, x, y, .. } => Some((text.clone(), *x, *y)),
            _ => None,
        })
        .filter(|(_, x, y)| !in_menu(*x, *y))
        .collect()
}

/// What the text at (`x`,`y`) is this frame, if one sits there.
fn text_at(prims: &[DrawPrim], x: f64, y: f64) -> Option<String> {
    texts(prims)
        .into_iter()
        .find(|(_, tx, ty)| (tx - x).abs() < 4.0 && (ty - y).abs() < 6.0)
        .map(|(t, _, _)| t)
}

/// The nand place's `out` sink: `at 950 370 out …`, whose held value
/// draws 2 px under its centre (y grows down).
fn sink_text(prims: &[DrawPrim]) -> Option<String> {
    text_at(prims, 950.0, 372.0)
}

/// Pump the world until `at` shows `want`, or `frames` pass; the last
/// thing it showed.
fn wait_for(g: &mut Game, hand: &Hand, at: (f64, f64), want: &str, frames: usize) -> Option<String> {
    let mut shown = None;
    for _ in 0..frames {
        let prims = hand.wait(g, 1);
        if let Some(t) = text_at(&prims, at.0, at.1) {
            shown = Some(t);
            if shown.as_deref() == Some(want) {
                break;
            }
        }
    }
    shown
}

// r[verify evalworld.chips.place]
#[test]
fn chip_nand_is_a_transistor_machine_that_answers_0() {
    let mut g = page("chips");
    let hand = idle_hand();
    hand.wait(&mut g, 5);
    // The kept Place is the gadget, not the operator box: gates,
    // pockets with lists, lava on the discard floors, the takes.
    let nand = saved("chip:nand").expect("the page kept no chip:nand");
    eprintln!("chip:nand is:\n{nand}");
    for line in ["gate", "list", "lava", "wall ", "take ", "carry "] {
        assert!(nand.contains(line), "no {line:?} in:\n{nand}");
    }
    assert!(
        !nand.lines().any(|l| l.starts_with("at ") && l.ends_with(" nand")),
        "still the operator box:\n{nand}"
    );
    // `in a 1`, `in b 1` as generated: the hand latches both gates,
    // the `0` survives to `out`, and the sink shows it — and keeps
    // showing it, since the default `1` then waits on the full `out`.
    hand.type_line(&mut g, "open chip:nand");
    let mut shown = None;
    for _ in 0..4000 {
        let prims = hand.wait(&mut g, 1);
        if let Some(t) = sink_text(&prims) {
            shown = Some(t);
            if shown.as_deref() == Some("0") {
                break;
            }
        }
    }
    assert_eq!(shown.as_deref(), Some("0"), "the out never showed a 0");
}

// r[verify evalworld.chips.place]
#[test]
fn chip_nand_with_a_0_leaves_the_default_1() {
    let mut g = page("chips");
    let hand = idle_hand();
    hand.wait(&mut g, 5);
    let nand = saved("chip:nand").expect("the page kept no chip:nand");
    // The same Place with `a` fed 0: the dropped ball goes left and
    // burns, the shelf pull waits forever, and the late `1` reaches
    // the `out`.
    let nand0 = nand.replacen("in a 1", "in a 0", 1);
    assert_ne!(nand0, nand, "the place had no `in a 1` to feed");
    let mut g = page_with_saves("chips", &[("nand0", &nand0), ("on-stage", "nand0")]);
    let mut seen = (false, false);
    for _ in 0..4000 {
        let prims = hand.wait(&mut g, 1);
        match sink_text(&prims).as_deref() {
            Some("0") => seen.0 = true,
            Some("1") => seen.1 = true,
            _ => {}
        }
        if seen.0 {
            break;
        }
    }
    assert!(
        seen.1 && !seen.0,
        "with a = 0 the out should hold the default 1, never a 0: {seen:?}"
    );
}

// r[verify evalworld.chips.place]
#[test]
fn chip_mux_and_dmux_open_as_machines_too() {
    // `mux` is two gates sharing a keep-left pocket, one inverted, so
    // `sel` = 1 keeps `b`. `dmux` is one gate routing `in`: `sel` = 1
    // keeps it on `b`'s side and the late hand's `0` answers for `a`.
    let mut g = page("chips");
    let hand = idle_hand();
    hand.wait(&mut g, 5);
    let mux = saved("chip:mux").expect("the page kept no chip:mux");
    let dmux = saved("chip:dmux").expect("the page kept no chip:dmux");
    eprintln!("chip:mux is:\n{mux}\nchip:dmux is:\n{dmux}");
    for line in ["gate", "not-gate", "list", "lava"] {
        assert!(mux.contains(line), "no {line:?} in:\n{mux}");
    }
    for line in ["gate", "list", "lava"] {
        assert!(dmux.contains(line), "no {line:?} in:\n{dmux}");
    }
    // in a 1, in b 1, in sel 1: `sel` latches both gates, `a` burns on
    // the right and `b` keeps left and rides to `out`.
    hand.type_line(&mut g, "open chip:mux");
    assert_eq!(
        wait_for(&mut g, &hand, (940.0, 372.0), "1", 4000).as_deref(),
        Some("1"),
        "mux never showed b's 1 on its out"
    );
    // in a 1, in sel 1: `in` keeps right to out 1 (`b`), and the late
    // hand's 0 lands on the silent out 0 (`a`).
    hand.type_line(&mut g, "open chip:dmux");
    assert_eq!(
        wait_for(&mut g, &hand, (880.0, 192.0), "1", 4000).as_deref(),
        Some("1"),
        "dmux never showed in's 1 on out 1"
    );
    assert_eq!(
        wait_for(&mut g, &hand, (200.0, 192.0), "0", 2500).as_deref(),
        Some("0"),
        "dmux's silent side never got its 0"
    );
}
