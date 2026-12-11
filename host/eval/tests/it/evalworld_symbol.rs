//! The symbol tool (`web/evalworld/symbol-kit.mimas`): a drag around
//! things captures their object lines as a symbol — rebased to the
//! rect's low corner, kept under a name on the page's `symbols` card —
//! and a later drag stamps a copy scaled to the dragged rect by the
//! 9-piece map. These tests drive the drags headless and read what the
//! world kept in answer.

use literate_eval::game::{Ev, Game, GameEnv, Input, Key};
use literate_eval::DrawPrim;
use literate_eval::GameOut;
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
    /// The text the game under test kept in each save slot.
    static SAVES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

fn saved(slot: &str) -> Option<String> {
    SAVES.with(|s| s.borrow().get(slot).cloned())
}

/// The book's pages by stem, for `use` splicing.
fn book() -> HashMap<String, String> {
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
    by_stem
}

/// A page of the book, includes spliced.
fn page(name: &str) -> Game {
    let by_stem = book();
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    let own = std::fs::read_to_string(web.join(format!("evalworld/{name}.lina"))).unwrap();
    let src = literate_eval::splice_includes(&own, |n| by_stem.get(&n.to_lowercase()).cloned())
        .unwrap();
    Game::compile(&src).unwrap()
}

/// The kit alone as a page: its `check` lines run.
fn kit_source(name: &str) -> String {
    let by_stem = book();
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    let own = std::fs::read_to_string(web.join(format!("evalworld/{name}.lina"))).unwrap();
    literate_eval::splice_includes(&own, |n| by_stem.get(&n.to_lowercase()).cloned()).unwrap()
}

/// A page started with `save` cards held.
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
    fn press(&mut self, g: &mut Game, x: f64, y: f64) {
        (self.x, self.y, self.down) = (x, y, true);
        self.frame(
            g,
            vec![Ev::MouseDown {
                x,
                y,
                button: "left".into(),
                player: 0,
            }],
        );
    }
    /// Carry to a point over `frames` frames, button held.
    fn carry(&mut self, g: &mut Game, x: f64, y: f64, frames: usize) {
        let (x0, y0) = (self.x, self.y);
        for i in 1..=frames {
            let t = i as f64 / frames as f64;
            self.x = x0 + (x - x0) * t;
            self.y = y0 + (y - y0) * t;
            self.frame(g, vec![]);
        }
    }
    fn release(&mut self, g: &mut Game) {
        self.down = false;
        self.frame(
            g,
            vec![Ev::MouseUp {
                x: self.x,
                y: self.y,
                button: "left".into(),
                player: 0,
            }],
        );
    }
    /// One drag through the points, a stroke of the pen.
    fn stroke(&mut self, g: &mut Game, pts: &[(f64, f64)]) {
        self.press(g, pts[0].0, pts[0].1);
        for w in pts.windows(2) {
            let (x, y) = w[1];
            self.carry(g, x, y, 4);
        }
        self.release(g);
    }
    fn type_line(&self, g: &mut Game, text: &str) {
        let mut keys: Vec<Key> = text.chars().map(|c| Key::from_dom(&c.to_string())).collect();
        keys.push(Key::Enter);
        for key in keys {
            self.frame(g, vec![Ev::KeyDown { key, player: 0 }]);
        }
    }
}

/// A stage with `place` as its Place, the symbol tool in hand.
fn symbol_stage(place: &str) -> (Game, Hand) {
    let mut g = page_with_saves("eval-world", &[("place", place)]);
    let hand = Hand {
        x: 100.0,
        y: 500.0,
        down: false,
    };
    hand.wait(&mut g, 2);
    hand.type_line(&mut g, "symbol");
    hand.wait(&mut g, 2);
    (g, hand)
}

/// A gate in the capture rect's corner zone, a `+` machine in its
/// center, and a wall across the bottom.
const PLACE: &str = "at 230 580 gate\nat 350 450 +\nwall 200 540 500 540";

/// The kit's own `check` lines all pass: the 9-piece map, the snap,
/// the line mapping and the card text.
// r[verify evalworld.tool.symbol]
#[test]
fn symbol_kit_checks_pass() {
    let rep = literate_eval::run_source(&kit_source("symbol-kit"));
    for r in rep.results.iter().filter(|r| !r.ok) {
        eprintln!("FAIL line {}: {} — {}", r.check.line, r.check.name, r.message);
    }
    assert!(rep.ok(), "symbol-kit checks: {}", rep.summary());
}

/// Capture a rect of things, name it, and stamp a 2× copy: the corner
/// thing only moves, the center thing lands by the stretch, and the
/// wall's ends each find their own zone.
// r[verify evalworld.tool.symbol]
#[test]
fn capture_then_stamp_scales_a_copy() {
    let (mut g, mut hand) = symbol_stage(PLACE);
    hand.type_line(&mut g, "symbol capture");
    hand.wait(&mut g, 2);
    // The capture rect: (200,300)–(500,600), 300×300, dragged from
    // its bottom-left corner.
    hand.stroke(&mut g, &[(200.0, 600.0), (500.0, 300.0)]);
    hand.wait(&mut g, 2);
    hand.type_line(&mut g, "symbol trio");
    hand.wait(&mut g, 2);
    let card = saved("symbols").unwrap_or_default();
    assert!(
        card.contains("symbol trio 300 300 100 200 100 200"),
        "the header keeps the box and the slices: {card}"
    );
    assert!(card.contains("at 30 280 gate"), "rebased lines: {card}");
    assert!(card.contains("wall 0 240 300 240"), "rebased lines: {card}");

    // The stamp drag: (600,100)–(1200,700), twice the capture each way.
    hand.stroke(&mut g, &[(600.0, 700.0), (1200.0, 100.0)]);
    hand.wait(&mut g, 12);
    let place = saved("place").unwrap_or_default();
    assert!(
        place.contains("at 630 680 gate"),
        "the corner gate translates; place:\n{place}"
    );
    assert!(
        place.contains("at 900 400 +"),
        "the center machine scales on both axes; place:\n{place}"
    );
    assert!(
        place.contains("wall 600 640 1200 640"),
        "the wall's ends map each through its own zone; place:\n{place}"
    );
}

/// A second drag while a symbol is current stamps again — here at the
/// capture's own size, snapped back to a 1:1 copy.
// r[verify evalworld.tool.symbol]
#[test]
fn a_same_size_drag_stamps_a_copy() {
    let (mut g, mut hand) = symbol_stage(PLACE);
    hand.stroke(&mut g, &[(200.0, 600.0), (500.0, 300.0)]);
    hand.wait(&mut g, 2);
    hand.type_line(&mut g, "symbol trio");
    hand.wait(&mut g, 2);
    hand.stroke(&mut g, &[(600.0, 700.0), (904.0, 398.0)]);
    hand.wait(&mut g, 12);
    let place = saved("place").unwrap_or_default();
    // 304×302 snaps to 300×300: the copy lands unscaled.
    assert!(place.contains("at 630 680 gate"), "place:\n{place}");
    assert!(place.contains("at 750 550 +"), "place:\n{place}");
    assert!(place.contains("wall 600 640 900 640"), "place:\n{place}");
}

/// A symbol on the `symbols` card survives a reload: a fresh page
/// reads it back, `symbol trio` picks it, and a drag stamps it.
// r[verify evalworld.tool.symbol]
#[test]
fn a_symbol_survives_a_reload() {
    let card = "symbol trio 300 300 100 200 100 200\nat 30 270 gate\nat 150 150 +\nwall 0 240 300 240";
    let mut g = page_with_saves("eval-world", &[("place", ""), ("symbols", card)]);
    let mut hand = Hand {
        x: 100.0,
        y: 500.0,
        down: false,
    };
    hand.wait(&mut g, 2);
    hand.type_line(&mut g, "symbol");
    hand.type_line(&mut g, "symbol trio");
    hand.wait(&mut g, 2);
    hand.stroke(&mut g, &[(600.0, 700.0), (900.0, 400.0)]);
    hand.wait(&mut g, 12);
    let place = saved("place").unwrap_or_default();
    assert!(place.contains("at 630 670 gate"), "place:\n{place}");
    assert!(place.contains("at 750 550 +"), "place:\n{place}");
    assert!(place.contains("wall 600 640 900 640"), "place:\n{place}");
}

/// `symbols` names what the card holds, in the world's own voice.
// r[verify evalworld.tool.symbol]
#[test]
fn symbols_lists_the_card() {
    let card = "symbol trio 300 300 100 200 100 200\nat 30 270 gate";
    let mut g = page_with_saves("eval-world", &[("place", ""), ("symbols", card)]);
    let hand = Hand {
        x: 100.0,
        y: 500.0,
        down: false,
    };
    hand.wait(&mut g, 2);
    hand.type_line(&mut g, "symbols");
    let prims = hand.wait(&mut g, 2);
    let texts: Vec<String> = prims
        .iter()
        .filter_map(|p| match p {
            DrawPrim::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("symbols: trio")),
        "the card's names said; texts {texts:?}"
    );
}
