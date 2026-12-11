//! The listen tool (`web/evalworld/build-kit.mimas`'s `listen_at`):
//! the stethoscope. Every body's birth is stamped in `w.born`
//! (`machine-kit`'s `stamp_born`) — the world frame, the take it was
//! born to, and the take's own frame. A press on a thing made while
//! a take recorded, or by a take's replay, seeks the take to the
//! birth's frame and says the words typed near it; a hand's making
//! says its bar; a gone take and a body from the Place's text say so.

use literate_eval::game::{Ev, Game, GameEnv, Input, Key};
use literate_eval::DrawPrim;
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

/// A page of the book, started the way the app starts a page that has
/// kept `place` in its `save` card.
fn page_with_place(name: &str, place: &str) -> Game {
    let mut g = page(name);
    let mut env = GameEnv::default();
    env.saves.insert("place".to_string(), place.to_string());
    g.set_env(env);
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
        g.feed_and_frame(self.input(), evs).unwrap()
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
/// two rows of tool icons and the pedals under them.
fn in_menu(x: f64, y: f64) -> bool {
    (80.0..620.0).contains(&x) && y < 170.0
}

/// The texts of the world: everything drawn but the menu.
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

/// Whether some text the world shows holds `part` — the `said` line
/// draws under the title, out of the menu.
fn said(prims: &[DrawPrim], part: &str) -> bool {
    texts(prims).iter().any(|(t, _, _)| t.contains(part))
}

/// The first pedal's center: 56 by 52, under the tool menu.
const PEDAL_0: (f64, f64) = (116.0, 138.0);
/// Where the typed ball of these tests is dropped: clear of the
/// stage's things, high enough to fall to the floor and stay.
const DROP: (f64, f64) = (800.0, 600.0);

fn fresh(place: &str) -> (Game, Hand) {
    let mut g = page_with_place("eval-world", place);
    let hand = Hand {
        x: 120.0,
        y: 100.0,
        down: false,
    };
    hand.wait(&mut g, 2);
    (g, hand)
}

/// Move the idle hand to a point and type a line there: the thing or
/// value appears at the hand.
fn drop_at(g: &mut Game, hand: &mut Hand, x: f64, y: f64, text: &str) {
    (hand.x, hand.y) = (x, y);
    hand.wait(g, 1);
    hand.type_line(g, text);
}

/// Record a take on the first pedal that types `word` at `DROP` about
/// a dozen frames in, then a breath of empty hand. Leaves the take
/// looping, roughly a hundred frames long.
fn record_typer(g: &mut Game, hand: &mut Hand, word: &str) {
    hand.tap(g, PEDAL_0.0, PEDAL_0.1);
    hand.wait(g, 10);
    (hand.x, hand.y) = DROP;
    hand.wait(g, 1);
    hand.type_line(g, word);
    hand.wait(g, 90);
    hand.tap(g, PEDAL_0.0, PEDAL_0.1);
}

/// Put the listen tool in hand.
fn take_listen(g: &mut Game, hand: &mut Hand) {
    hand.type_line(g, "listen");
    hand.wait(g, 2);
}

/// A lone machine from the Place's text: the loaded `+` is the
/// older-than-this-world case.
const BENCH: &str = "at 520 420 +";

// r[verify evalworld.listen]
#[test]
fn a_birth_during_recording_seeks_the_take_and_says_its_words() {
    let (mut g, mut hand) = fresh(BENCH);
    record_typer(&mut g, &mut hand, "7");
    // Mid-loop, well past the birth frame: the natural re-drop is a
    // long way off, so a 7 that lands now is the seek's.
    (hand.x, hand.y) = (950.0, 100.0);
    let prims = hand.wait(&mut g, 60);
    let before = count(&prims, "7");
    let (x, y) = find(&prims, "7").expect("a 7 ball on the floor");
    take_listen(&mut g, &mut hand);
    hand.tap(&mut g, x, y);
    let prims = hand.wait(&mut g, 2);
    assert!(said(&prims, "born on take 0"), "{:?}", texts(&prims));
    assert!(said(&prims, "typing 7"), "{:?}", texts(&prims));
    // The birth's frame plays again at once: the take types the 7
    // anew, sixty-plus frames before its loop would.
    let prims = hand.wait(&mut g, 6);
    assert!(
        count(&prims, "7") > before,
        "no new 7 from the seek: {} then {}, {:?}",
        before,
        count(&prims, "7"),
        texts(&prims)
    );
}

// r[verify evalworld.listen]
#[test]
fn a_hand_made_thing_is_not_from_a_take() {
    let (mut g, mut hand) = fresh(BENCH);
    drop_at(&mut g, &mut hand, 800.0, 500.0, "gate");
    hand.wait(&mut g, 5);
    take_listen(&mut g, &mut hand);
    hand.tap(&mut g, 800.0, 500.0);
    let prims = hand.wait(&mut g, 2);
    assert!(said(&prims, "a hand made it"), "{:?}", texts(&prims));
}

// r[verify evalworld.listen]
#[test]
fn a_loaded_thing_is_older_than_this_world() {
    let (mut g, mut hand) = fresh(BENCH);
    hand.wait(&mut g, 5);
    take_listen(&mut g, &mut hand);
    hand.tap(&mut g, 520.0, 420.0);
    let prims = hand.wait(&mut g, 2);
    assert!(said(&prims, "older than this world"), "{:?}", texts(&prims));
}

// r[verify evalworld.listen]
#[test]
fn a_birth_whose_take_is_erased_says_so() {
    let (mut g, mut hand) = fresh(BENCH);
    record_typer(&mut g, &mut hand, "8");
    let prims = hand.wait(&mut g, 30);
    let (x, y) = find(&prims, "8").expect("an 8 ball on the floor");
    // Hold the pedal until the take is erased.
    hand.press(&mut g, PEDAL_0.0, PEDAL_0.1);
    hand.wait(&mut g, 45);
    hand.release(&mut g);
    take_listen(&mut g, &mut hand);
    hand.tap(&mut g, x, y);
    let prims = hand.wait(&mut g, 2);
    assert!(said(&prims, "the take is gone"), "{:?}", texts(&prims));
}

// r[verify evalworld.listen]
#[test]
fn a_replays_own_spawn_points_at_the_take() {
    let (mut g, mut hand) = fresh(BENCH);
    record_typer(&mut g, &mut hand, "7");
    // Let a loop or two go by, then erase every 7: whatever appears
    // next is the replay's own making, not the hand's.
    hand.wait(&mut g, 150);
    hand.type_line(&mut g, "erase");
    for _ in 0..12 {
        let prims = hand.wait(&mut g, 2);
        match find(&prims, "7") {
            Some((x, y)) => hand.tap(&mut g, x, y),
            None => break,
        }
    }
    // The erase loop only stops when `find` sees no 7, so whatever
    // appears next is the replay's own making.
    take_listen(&mut g, &mut hand);
    let mut at = None;
    for _ in 0..200 {
        let prims = hand.wait(&mut g, 5);
        if let Some(xy) = find(&prims, "7") {
            at = Some(xy);
            break;
        }
    }
    let (x, y) = at.expect("the replay never typed another 7");
    hand.tap(&mut g, x, y);
    let prims = hand.wait(&mut g, 2);
    assert!(said(&prims, "born on take 0"), "{:?}", texts(&prims));
}

// r[verify evalworld.listen]
#[test]
fn a_birth_on_a_still_recording_take_says_so() {
    let (mut g, mut hand) = fresh(BENCH);
    hand.tap(&mut g, PEDAL_0.0, PEDAL_0.1);
    hand.wait(&mut g, 10);
    drop_at(&mut g, &mut hand, 800.0, 500.0, "gate");
    hand.wait(&mut g, 5);
    take_listen(&mut g, &mut hand);
    hand.tap(&mut g, 800.0, 500.0);
    let prims = hand.wait(&mut g, 2);
    assert!(said(&prims, "still recording"), "{:?}", texts(&prims));
}
