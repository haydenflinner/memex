//! Tombstone erase (`machine-kit`'s `sweep_dead`): a thing marks
//! itself `gone` and leaves its kind's list at the end of the frame.
//! These tests erase two kinds in one frame — the take's `kind:i`
//! names must renumber as though each thing had gone alone — and press
//! again where a thing stood the frame it died, to show it is out of
//! play before the sweep.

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

/// The hand: where the mouse is and whether its button is down.
struct Hand {
    x: f64,
    y: f64,
    down: bool,
}

impl Hand {
    fn input(&self) -> Input {
        Input {
            mouse_x: self.x,
            mouse_y: self.y,
            mouse_down: self.down,
            dt: DT,
            ..Default::default()
        }
    }
    fn frame(&self, g: &mut Game, evs: Vec<Ev>) -> Vec<DrawPrim> {
        let prims = g.feed_and_frame(self.input(), evs).unwrap();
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

fn press_at(g: &mut Game, hand: &mut Hand, x: f64, y: f64) -> Ev {
    hand.x = x;
    hand.y = y;
    Ev::MouseDown {
        x,
        y,
        button: "left".into(),
        player: 0,
    }
}

/// The same bench `evalworld.rs`'s erase test uses: `neg` is
/// `machine:0`, `+` is `machine:1`, `a` is `source:0`, `b` is
/// `source:1`, `sum` is `sink:0`; the take's carries name them.
const BENCH: &str = "bar 300\n\
    at 300 500 neg\n\
    at 520 420 +\n\
    at 200 240 in a 2\n\
    at 300 240 in b 3\n\
    at 840 600 out sum\n\
    take 300 play\n\
    way 0 200 240\nway 40 440 416\nway 55 440 416\nway 70 300 240\n\
    way 110 440 416\nway 125 440 416\nway 150 580 420\nway 190 840 500\n\
    way 200 840 500\nway 299 200 240\n\
    carry 0 55 source:0 200 240 machine:1 520 420\n\
    carry 70 125 source:1 300 240 machine:1 520 420\n\
    carry 150 200 machine:1 520 420 sink:0 840 600";

fn fresh() -> (Game, Hand) {
    let mut g = page_with_place("eval-world", BENCH);
    let hand = Hand {
        x: 120.0,
        y: 100.0,
        down: false,
    };
    hand.wait(&mut g, 5);
    hand.type_line(&mut g, "erase");
    (g, hand)
}

// r[verify evalworld.tool.erase]
#[test]
fn two_erases_in_one_frame_renumber_once() {
    let (mut g, mut hand) = fresh();
    // `neg` and the `a` source die in the same frame: the sweep drops
    // `machine:0` and `source:0`, so the names after each move down —
    // `machine:1` becomes `machine:0`, `source:1` becomes `source:0`.
    let e1 = press_at(&mut g, &mut hand, 300.0, 500.0);
    let e2 = press_at(&mut g, &mut hand, 200.0, 240.0);
    hand.down = true;
    hand.frame(&mut g, vec![e1, e2]);
    hand.wait(&mut g, 60);
    let kept = saved("place").expect("the game kept the change");
    assert!(!kept.contains("neg"), "{kept}");
    assert!(!kept.contains("in a"), "{kept}");
    assert!(kept.contains("at 300 240 in b"), "{kept}");
    assert!(kept.contains("machine:0 520 420"), "{kept}");
    assert!(kept.contains("source:0 300 240"), "{kept}");
    assert!(!kept.contains("machine:1"), "{kept}");
    assert!(!kept.contains("source:1"), "{kept}");
}

// r[verify evalworld.tool.erase]
#[test]
fn a_gone_thing_is_out_of_play_the_frame_it_dies() {
    let (mut g, mut hand) = fresh();
    // Two presses on `neg` in one frame: its bodies are already out of
    // the physics when the second press lands, so nothing else is
    // touched and the names renumber once, not twice.
    let e1 = press_at(&mut g, &mut hand, 300.0, 500.0);
    let e2 = press_at(&mut g, &mut hand, 300.0, 500.0);
    hand.down = true;
    hand.frame(&mut g, vec![e1, e2]);
    hand.wait(&mut g, 60);
    let kept = saved("place").expect("the game kept the change");
    assert!(!kept.contains("neg"), "{kept}");
    assert!(kept.contains("machine:0 520 420"), "{kept}");
    assert!(!kept.contains("machine:1"), "{kept}");
    assert!(kept.contains("source:1 300 240"), "{kept}");
}
