//! The achievements (`award-kit`): a kit registers an id, a name, a
//! description and a condition asked of the world each frame. The
//! first frame the condition holds, the game emits `game::achieve`,
//! keeps the id in the page's `awards` save and shows the plaque —
//! an unlock never fires twice on one page.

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
    /// The names the game under test unlocked with `game::achieve`.
    static ACHIEVED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn saved(slot: &str) -> Option<String> {
    SAVES.with(|s| s.borrow().get(slot).cloned())
}

fn achieved() -> Vec<String> {
    ACHIEVED.with(|a| a.borrow().clone())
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
    ACHIEVED.with(|a| a.borrow_mut().clear());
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

/// The hand: where the mouse is and whether its button is down.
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
            match out {
                GameOut::Save { slot, text } => {
                    SAVES.with(|s| s.borrow_mut().insert(slot, text));
                }
                GameOut::Achieve { name } => {
                    ACHIEVED.with(|a| a.borrow_mut().push(name));
                }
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

/// The empty pedal's center: pedal 0 is the seeded `take 300 play`'s,
/// the free one sits 62 px to its right.
const PEDAL_FREE: (f64, f64) = (178.0, 138.0);

// r[verify evalworld.award]
#[test]
fn opening_a_place_unlocks_first_place_entered() {
    let mut g = page("eval-world");
    let mut hand = idle_hand();
    hand.wait(&mut g, 10);
    assert!(achieved().is_empty(), "an award fired at boot: {:?}", achieved());
    hand.type_line(&mut g, "open adder");
    let mut prims = Vec::new();
    for _ in 0..120 {
        prims = hand.wait(&mut g, 1);
        if achieved().contains(&"first place entered".to_string()) {
            break;
        }
    }
    assert_eq!(achieved(), vec!["first place entered"]);
    assert_eq!(saved("awards").as_deref(), Some("traveled"));
    // The plaque draws the trophy's name and its line under it.
    assert!(
        texts(&prims).iter().any(|(t, _, _)| t == "🏆 first place entered"),
        "no plaque: {:?}",
        texts(&prims)
    );
    // It fires once: a few hundred frames later, still the one claim.
    hand.wait(&mut g, 400);
    assert_eq!(achieved(), vec!["first place entered"]);
}

// r[verify evalworld.award]
#[test]
fn a_take_you_recorded_playing_unlocks_first_take_replayed() {
    let mut g = page("eval-world");
    let mut hand = idle_hand();
    hand.wait(&mut g, 5);
    // The seeded take plays from frame 0 but earns nothing: it was
    // never recorded. Tap the free pedal (pedal 0 is the seeded
    // take's), wave the hand, tap again to loop the take just made.
    hand.tap(&mut g, PEDAL_FREE.0, PEDAL_FREE.1);
    hand.carry(&mut g, 500.0, 400.0, 20);
    hand.wait(&mut g, 10);
    assert!(achieved().is_empty(), "{:?}", achieved());
    hand.tap(&mut g, PEDAL_FREE.0, PEDAL_FREE.1);
    hand.wait(&mut g, 30);
    assert_eq!(achieved(), vec!["first take replayed"]);
    assert_eq!(saved("awards").as_deref(), Some("looped"));
}

// r[verify evalworld.award]
#[test]
fn an_unlock_never_toasts_twice_on_a_page() {
    // The page booted with `awards` already holding `traveled`: the
    // same open is not a first, so no claim and no plaque.
    let mut g = page_with_saves("eval-world", &[("awards", "traveled")]);
    let mut hand = idle_hand();
    hand.wait(&mut g, 5);
    hand.type_line(&mut g, "open adder");
    let prims = hand.wait(&mut g, 120);
    assert!(achieved().is_empty(), "{:?}", achieved());
    assert!(
        !texts(&prims).iter().any(|(t, _, _)| t.starts_with("🏆")),
        "a plaque showed: {:?}",
        texts(&prims)
    );
    // And the game wrote no fresh `awards` save: the seeded one was
    // the env's, never re-emitted.
    assert!(saved("awards").is_none(), "{:?}", saved("awards"));
}

// r[verify evalworld.award]
#[test]
fn opening_chip_nand_unlocks_lowered_entered_and_simulated() {
    // The chips page lowers its chips at boot: `chip:nand` lands in
    // the saves and the transistor award fires on the first frame.
    let mut g = page("chips");
    let mut hand = idle_hand();
    hand.wait(&mut g, 10);
    assert!(saved("chip:nand").is_some(), "no chip:nand lowered");
    assert_eq!(achieved(), vec!["first NAND lowered"]);
    assert_eq!(saved("awards").as_deref(), Some("transistor"));
    // `open chip:nand` enters the lowered Place — the second award —
    // and its takes carry the answer out — the third.
    hand.type_line(&mut g, "open chip:nand");
    let mut sim = false;
    for _ in 0..4000 {
        hand.wait(&mut g, 1);
        if achieved().contains(&"first chip simulated".to_string()) {
            sim = true;
            break;
        }
    }
    let got = achieved();
    assert!(got.contains(&"first place entered".to_string()), "{got:?}");
    assert!(sim, "the chip never answered: {got:?}");
    assert_eq!(got.len(), 3, "{got:?}");
    let awards = saved("awards").unwrap_or_default();
    for id in ["transistor", "traveled", "sim"] {
        assert!(awards.split(' ').any(|s| s == id), "{id} not in {awards:?}");
    }
}
