//! Doors (`machine-kit`'s `Door`, `pedal-kit`'s `door:i` names): the
//! typed text `door NAME` makes a thing bound to the page `NAME`, and
//! a press on it opens that page — `game::link` emits `GameOut::Link`,
//! the same walk a page link takes (`host::go` is a driver verb, which
//! a canvas session drops). A door is a thing like a source
//! or a sink: it draws with its page's name, keeps an
//! `at x y door NAME` line of the Place's text, and the erase tool
//! takes it.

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
    /// The pages the game under test asked to open (`game::link`).
    static GOS: RefCell<Vec<String>> = RefCell::new(Vec::new());
}

fn saved(slot: &str) -> Option<String> {
    SAVES.with(|s| s.borrow().get(slot).cloned())
}

fn gos() -> Vec<String> {
    GOS.with(|g| g.borrow().clone())
}

/// A page of the book, started the way the app starts a page that has
/// kept `place` in its `save` card.
fn page_with_place(name: &str, place: &str) -> Game {
    let mut g = page(name);
    let mut env = GameEnv::default();
    env.saves.insert("place".to_string(), place.to_string());
    g.set_env(env);
    SAVES.with(|s| s.borrow_mut().clear());
    GOS.with(|g| g.borrow_mut().clear());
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
            match out {
                GameOut::Save { slot, text } => {
                    SAVES.with(|s| s.borrow_mut().insert(slot, text));
                }
                GameOut::Link { page, .. } => GOS.with(|g| g.borrow_mut().push(page)),
                _ => {}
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
    /// A press and release on one spot: a tap.
    fn tap(&mut self, g: &mut Game, x: f64, y: f64) {
        self.press(g, x, y);
        self.wait(g, 3);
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

fn all_texts(prims: &[DrawPrim]) -> Vec<(String, f64, f64)> {
    prims
        .iter()
        .filter_map(|p| match p {
            DrawPrim::Text { text, x, y, .. } => Some((text.clone(), *x, *y)),
            _ => None,
        })
        .collect()
}

/// Whether a point is in the menu at the top left of the stage: the
/// two rows of tool icons and the pedals under them (y grows down).
fn in_menu(x: f64, y: f64) -> bool {
    (80.0..620.0).contains(&x) && y < 170.0
}

fn texts(prims: &[DrawPrim]) -> Vec<(String, f64, f64)> {
    all_texts(prims)
        .into_iter()
        .filter(|(_, x, y)| !in_menu(*x, *y))
        .collect()
}

fn count(prims: &[DrawPrim], label: &str) -> usize {
    texts(prims).iter().filter(|(t, _, _)| t == label).count()
}

fn idle_hand() -> Hand {
    Hand {
        x: 120.0,
        y: 100.0,
        down: false,
    }
}

/// Type a tool's name with the hand parked out of the way.
fn take_tool(g: &mut Game, hand: &mut Hand, tool: &str) {
    (hand.x, hand.y) = (120.0, 100.0);
    hand.wait(g, 1);
    hand.type_line(g, tool);
}

// r[verify evalworld.door]
#[test]
fn a_door_draws_its_page_name_and_keeps_its_line() {
    let mut g = page_with_place("eval-world", "at 600 400 door keys");
    let hand = idle_hand();
    let prims = hand.wait(&mut g, 10);
    assert_eq!(
        count(&prims, "keys"),
        1,
        "the door does not name its page: {:?}",
        texts(&prims)
    );
    // The Place it keeps names the door the same way.
    hand.wait(&mut g, 30);
    let kept = saved("place").expect("the game kept its Place");
    assert!(
        kept.lines().any(|l| l == "at 600 400 door keys"),
        "no door line in:\n{kept}"
    );
}

// r[verify evalworld.door]
#[test]
fn a_press_on_a_door_opens_its_page() {
    let mut g = page_with_place("eval-world", "at 600 400 door keys");
    let mut hand = idle_hand();
    hand.wait(&mut g, 3);
    hand.press(&mut g, 600.0, 400.0);
    hand.release(&mut g);
    assert_eq!(gos(), vec!["keys".to_string()]);
    // A press off the door opens nothing.
    hand.press(&mut g, 800.0, 400.0);
    hand.release(&mut g);
    assert_eq!(gos(), vec!["keys".to_string()]);
}

// r[verify evalworld.door]
#[test]
fn a_typed_door_spawns_at_the_hand() {
    let mut g = page_with_place("eval-world", "");
    let mut hand = idle_hand();
    (hand.x, hand.y) = (500.0, 400.0);
    hand.wait(&mut g, 1);
    hand.type_line(&mut g, "door pong");
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 10);
    assert_eq!(
        count(&prims, "pong"),
        1,
        "no door for the typed line: {:?}",
        texts(&prims)
    );
    // And a press on it opens `pong`.
    hand.tap(&mut g, 500.0, 400.0);
    assert_eq!(gos(), vec!["pong".to_string()]);
}

// r[verify evalworld.door]
// r[verify evalworld.tool.erase]
#[test]
fn the_erase_tool_takes_a_door() {
    let mut g = page_with_place("eval-world", "at 600 400 door keys");
    let mut hand = idle_hand();
    hand.wait(&mut g, 3);
    take_tool(&mut g, &mut hand, "erase");
    hand.tap(&mut g, 600.0, 400.0);
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 30);
    assert_eq!(
        count(&prims, "keys"),
        0,
        "the door is still there: {:?}",
        texts(&prims)
    );
    let kept = saved("place").expect("the game kept its Place");
    assert!(!kept.contains("door"), "the door line stayed:\n{kept}");
    // A press where the door was opens nothing.
    hand.press(&mut g, 600.0, 400.0);
    hand.release(&mut g);
    assert!(gos().is_empty(), "an erased door still answered");
}
