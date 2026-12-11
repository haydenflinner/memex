//! The pin and no-poke tools (`build-kit`'s `pin_at`/`nopoke_at`, the
//! `w.pins`/`w.loose`/`w.nopokes` of `machine-kit`). Pin toggles
//! whether a body is held: an anchored thing is freed — it falls and
//! can be knocked about, ports and all — and a free ball is held at
//! the point it is. No-poke marks a thing: it answers no press, and
//! the mark is a trailing `nopoke` on the thing's `at` line of the
//! Place's text.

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
/// two rows of tool icons and the pedals under them.
fn in_menu(x: f64, y: f64) -> bool {
    (80.0..620.0).contains(&x) && y < 170.0
}

fn texts(prims: &[DrawPrim]) -> Vec<(String, f64, f64)> {
    all_texts(prims)
        .into_iter()
        .filter(|(_, x, y)| !in_menu(*x, *y))
        .collect()
}

/// Where the first text `label` is drawn. A ball draws its value at
/// its center (7 px below), so this finds a ball by its face.
fn find(prims: &[DrawPrim], label: &str) -> Option<(f64, f64)> {
    texts(prims)
        .into_iter()
        .find(|(t, _, _)| t == label)
        .map(|(_, x, y)| (x, y - 7.0))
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

/// The `pin` button: the first of the menu's second row.
const PIN_BUTTON: (f64, f64) = (104.0, 93.0);

// r[verify evalworld.tool.pin]
#[test]
fn a_pinned_ball_stays_where_it_is_until_unpinned() {
    // The 9 starts high on the right and falls at once. The pin tool —
    // taken by its menu button this time — holds it where it is.
    let mut g = page_with_place("eval-world", "ball 800 200 9");
    let mut hand = idle_hand();
    let prims = hand.wait(&mut g, 3);
    let (x, y) = find(&prims, "9").expect("the 9");
    hand.tap(&mut g, PIN_BUTTON.0, PIN_BUTTON.1);
    hand.tap(&mut g, x, y);
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 120);
    let (_, held) = find(&prims, "9").expect("the 9");
    assert!(
        (held - y).abs() < 15.0,
        "the pinned 9 fell from {y} to {held}"
    );
    // A second press lifts the pin: the ball falls to the floor.
    hand.tap(&mut g, x, held);
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 120);
    let (_, fell) = find(&prims, "9").expect("the 9");
    assert!(fell > 500.0, "the unpinned 9 did not fall: y {fell}");
}

// r[verify evalworld.tool.pin]
#[test]
fn pin_frees_an_anchored_machine_and_anchors_it_again() {
    let mut g = page_with_place("eval-world", "at 800 300 neg");
    let mut hand = idle_hand();
    take_tool(&mut g, &mut hand, "pin");
    // A machine is anchored to start with: the first press frees it.
    // It falls to the floor, its name going with it.
    hand.tap(&mut g, 800.0, 300.0);
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 150);
    let (_, fell) = find(&prims, "neg").expect("the neg machine");
    assert!(fell > 450.0, "the freed machine did not fall: y {fell}");
    // A second press anchors it where it is now.
    hand.tap(&mut g, 800.0, fell);
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 60);
    let (_, held) = find(&prims, "neg").expect("the neg machine");
    assert!(
        (held - fell).abs() < 8.0,
        "the re-anchored machine moved: {fell} to {held}"
    );
    // The Place text kept its new place.
    hand.wait(&mut g, 30);
    let kept = saved("place").expect("the game kept its Place");
    let line = kept
        .lines()
        .find(|l| l.starts_with("at 800 "))
        .expect("an at line for the machine");
    let y: f64 = line.split(' ').nth(2).unwrap().parse().unwrap();
    assert!(y > 450.0, "the kept line did not follow the fall: {line}");
}

// r[verify evalworld.tool.nopoke]
// r[verify evalworld.machine.pull]
#[test]
fn a_nopoke_machine_answers_no_poke() {
    // The 7 falls into `neg`: the -7 waits in its out-port.
    let mut g = page_with_place("eval-world", "at 800 400 neg\nball 780 280 7");
    let mut hand = idle_hand();
    let prims = hand.wait(&mut g, 120);
    let (px, py) = find(&prims, "-7").expect("the -7 on the out-port");
    assert!((px - 860.0).abs() < 4.0, "the -7 is not on the port: {px},{py}");
    // Mark the machine nopoke and press the port: nothing comes out.
    take_tool(&mut g, &mut hand, "no-poke");
    hand.tap(&mut g, 800.0, 400.0);
    take_tool(&mut g, &mut hand, "hand");
    hand.press(&mut g, 860.0, 400.0);
    hand.carry(&mut g, 940.0, 200.0, 20);
    hand.release(&mut g);
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 60);
    let (x, y) = find(&prims, "-7").expect("the -7");
    assert!(
        (x - 860.0).abs() < 4.0 && (y - py).abs() < 8.0,
        "the nopoke port gave up its -7: {x},{y}"
    );
    // The mark is on the machine's line of the Place it kept.
    let kept = saved("place").expect("the game kept its Place");
    assert!(
        kept.lines().any(|l| l == "at 800 400 neg nopoke"),
        "no nopoke mark in:\n{kept}"
    );
    // A second press clears the mark: the port answers again.
    take_tool(&mut g, &mut hand, "no-poke");
    hand.tap(&mut g, 800.0, 400.0);
    take_tool(&mut g, &mut hand, "hand");
    hand.press(&mut g, 860.0, 400.0);
    hand.carry(&mut g, 940.0, 200.0, 20);
    hand.release(&mut g);
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 60);
    // The seeded 7 may have come home meanwhile and made the port a
    // fresh -7; the one the hand pulled is the ball it carried off.
    let pulled = texts(&prims)
        .iter()
        .any(|(t, x, _)| t == "-7" && *x > 880.0);
    assert!(
        pulled,
        "the port did not give up its -7: {:?}",
        texts(&prims)
    );
    let kept = saved("place").expect("the game kept its Place");
    assert!(
        kept.lines().any(|l| l == "at 800 400 neg"),
        "the cleared mark is still kept:\n{kept}"
    );
}

// r[verify evalworld.tool.nopoke]
// r[verify evalworld.place.load]
#[test]
fn the_nopoke_mark_comes_back_with_the_place_text() {
    // The same stage read back from a `nopoke` line: the port is
    // refused without the tool ever being pressed.
    let mut g = page_with_place("eval-world", "at 800 400 neg nopoke\nball 780 280 7");
    let mut hand = idle_hand();
    let prims = hand.wait(&mut g, 120);
    let (_, py) = find(&prims, "-7").expect("the -7 on the out-port");
    hand.press(&mut g, 860.0, 400.0);
    hand.carry(&mut g, 940.0, 200.0, 20);
    hand.release(&mut g);
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 60);
    let (x, y) = find(&prims, "-7").expect("the -7");
    assert!(
        (x - 860.0).abs() < 4.0 && (y - py).abs() < 8.0,
        "the nopoke port gave up its -7: {x},{y}"
    );
    // And a marked source hands out nothing.
    let mut g = page_with_place("eval-world", "at 700 240 in a 5 nopoke");
    let mut hand = idle_hand();
    hand.tap(&mut g, 700.0, 240.0);
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 30);
    assert_eq!(
        count(&prims, "5"),
        1,
        "a nopoke source handed out a ball: {:?}",
        texts(&prims)
    );
    // An unmarked one answers, as before.
    let mut g = page_with_place("eval-world", "at 700 240 in a 5");
    let mut hand = idle_hand();
    hand.tap(&mut g, 700.0, 240.0);
    let prims = hand.wait(&mut g, 10);
    assert_eq!(
        count(&prims, "5"),
        2,
        "the plain source did not answer: {:?}",
        texts(&prims)
    );
}
