//! The looper's two waits: a replayed carry that names a thing which
//! cannot answer parks the take's clock where the recording stood
//! (`pedal-kit`'s `held`), and a Place that says `checkpoint` puts its
//! objects back at each bar while the takes keep playing
//! (`place-kit`'s `bar_edge`).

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
    /// Drag with the right button: the move tool.
    fn move_thing(&mut self, g: &mut Game, from: (f64, f64), to: (f64, f64)) {
        (self.x, self.y) = from;
        self.frame(
            g,
            vec![Ev::MouseDown {
                x: from.0,
                y: from.1,
                button: "right".into(),
                player: 0,
            }],
        );
        self.carry(g, to.0, to.1, 30);
        self.frame(
            g,
            vec![Ev::MouseUp {
                x: to.0,
                y: to.1,
                button: "right".into(),
                player: 0,
            }],
        );
    }
    fn type_line(&self, g: &mut Game, text: &str) {
        let mut keys: Vec<Key> = text.chars().map(|c| Key::from_dom(&c.to_string())).collect();
        keys.push(Key::Enter);
        for key in keys {
            self.frame(g, vec![Ev::KeyDown { key, player: 0 }]);
        }
    }
}

/// Move the idle hand to a point and type a line there: the thing or
/// value appears at the hand.
fn drop_at(g: &mut Game, hand: &mut Hand, x: f64, y: f64, text: &str) {
    (hand.x, hand.y) = (x, y);
    hand.wait(g, 1);
    hand.type_line(g, text);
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

/// How many times the menu shows `label`: a pedal's sign, a tool's icon.
fn menu_count(prims: &[DrawPrim], label: &str) -> usize {
    all_texts(prims)
        .iter()
        .filter(|(t, x, y)| t == label && in_menu(*x, *y))
        .count()
}

/// Where the first text `label` is drawn. A ball draws its value at
/// its center (7 px below), so this finds a ball by its face.
fn find(prims: &[DrawPrim], label: &str) -> Option<(f64, f64)> {
    texts(prims)
        .into_iter()
        .find(|(t, _, _)| t == label)
        .map(|(_, x, y)| (x, y - 7.0))
}

/// Where the first take's hand is drawn: the pink ellipse of
/// `draw_take_hands` (hue `#f472b6`, `33` hovering and `cc` pressed).
fn take_hands(prims: &[DrawPrim]) -> Vec<(f64, f64)> {
    prims
        .iter()
        .filter_map(|p| match p {
            DrawPrim::Ellipse { x, y, w, h, fill, .. }
                if matches!(fill, Some([0xf4, 0x72, 0xb6, _])) =>
            {
                Some((x + w / 2.0, y + h / 2.0))
            }
            _ => None,
        })
        .collect()
}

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

/// The `in` has no value. The take's first step is the carry's press
/// on `source:0`, so the hand must stay put on the empty port until
/// it has something to give. The release is above the `out`, the way
/// the starting take does it: the freed ball falls onto it.
const EMPTY_IN: &str = "bar 300\n\
    at 200 240 in a\n\
    at 840 600 out sum\n\
    take 300 play\n\
    way 0 200 240\nway 20 200 240\nway 50 840 500\nway 60 840 500\nway 299 200 240\n\
    carry 0 60 source:0 200 240 sink:0 840 600";

// r[verify evalworld.take.hold]
#[test]
fn an_empty_in_parks_the_take_until_it_can_supply() {
    let (mut g, mut hand) = fresh(EMPTY_IN);
    // A hundred frames pass: the take's clock holds at the press, so
    // the hand never leaves the empty `in`.
    for f in 0..100 {
        let prims = hand.wait(&mut g, 1);
        let hs = take_hands(&prims);
        assert_eq!(hs.len(), 1, "frame {f}: one take hand, got {hs:?}");
        let (x, y) = hs[0];
        assert!(
            (x - 200.0).abs() < 15.0 && (y - 240.0).abs() < 15.0,
            "frame {f}: the hand left the empty in: {x},{y}"
        );
        // The empty port gave the carry nothing to hold.
        assert!(find(&prims, "2").is_none(), "frame {f}: a ball appeared");
    }
    // Give the `in` a value: erase the empty one and write `in a 2`
    // where it stood. Now the same step can be honoured. (While the
    // `in` was gone the take slipped past the press, so the value can
    // wait a whole loop for the step to come round again.)
    hand.type_line(&mut g, "erase");
    hand.tap(&mut g, 200.0, 240.0);
    drop_at(&mut g, &mut hand, 200.0, 240.0, "in a 2");
    // The clock runs again: the take pulls the 2 out of the `in` and
    // carries it to the `out`, which shows it.
    let prims = hand.wait(&mut g, 500);
    let at_out = texts(&prims)
        .iter()
        .any(|(t, x, y)| t == "2" && (x - 840.0).abs() < 4.0 && (y - 595.0).abs() < 12.0);
    assert!(at_out, "the carried 2 never reached the out: {:?}", texts(&prims));
}

/// The machine's out-port has nothing queued. A take that presses it
/// to pull a result must park there until a result waits.
const WAITING_PULL: &str = "bar 300\n\
    at 520 420 neg\n\
    at 840 600 out sum\n\
    take 300 play\n\
    way 0 580 420\nway 20 580 420\nway 50 840 500\nway 60 840 500\nway 299 580 420\n\
    carry 0 60 machine:0 520 420 sink:0 840 600";

// r[verify evalworld.take.hold]
#[test]
fn an_empty_out_port_parks_the_pull_until_a_result_waits() {
    let (mut g, mut hand) = fresh(WAITING_PULL);
    for f in 0..60 {
        let prims = hand.wait(&mut g, 1);
        let hs = take_hands(&prims);
        assert_eq!(hs.len(), 1, "frame {f}: one take hand, got {hs:?}");
        let (x, y) = hs[0];
        assert!(
            (x - 580.0).abs() < 15.0 && (y - 420.0).abs() < 15.0,
            "frame {f}: the hand left the empty out-port: {x},{y}"
        );
    }
    // A typed 7 falls into `neg`; the answer queues on its out-port
    // and the take's press pulls it the next time the step is due.
    drop_at(&mut g, &mut hand, 520.0, 420.0, "7");
    let prims = hand.wait(&mut g, 400);
    let at_out = texts(&prims)
        .iter()
        .any(|(t, x, y)| t == "-7" && (x - 840.0).abs() < 4.0 && (y - 595.0).abs() < 12.0);
    assert!(at_out, "the pulled -7 never reached the out: {:?}", texts(&prims));
}

/// The `checkpoint` line makes the object lines the bar's baseline:
/// whatever the bar did to the stage, the next bar starts from it.
const CHECKPOINTED: &str = "bar 300\n\
    checkpoint\n\
    at 520 420 +\n\
    at 200 240 in a 2\n\
    at 300 240 in b 3\n\
    at 840 600 out sum\n\
    take 300 play\n\
    way 0 200 240\nway 40 440 416\nway 55 440 416\nway 70 300 240\n\
    way 110 440 416\nway 125 440 416\nway 150 580 420\nway 190 840 500\n\
    way 200 840 500\nway 299 200 240\n\
    carry 0 55 source:0 200 240 machine:0 520 420\n\
    carry 70 125 source:1 300 240 machine:0 520 420\n\
    carry 150 200 machine:0 520 420 sink:0 840 600";

// r[verify evalworld.place.checkpoint]
#[test]
fn a_checkpoint_puts_the_objects_back_each_bar() {
    let (mut g, mut hand) = fresh(CHECKPOINTED);
    hand.wait(&mut g, 30);
    // Mid-bar: move the `+` off its line and drop a stray ball. The
    // kept text shows the move, and still carries the marker.
    hand.move_thing(&mut g, (520.0, 420.0), (700.0, 480.0));
    drop_at(&mut g, &mut hand, 700.0, 300.0, "9");
    let prims = hand.wait(&mut g, 10);
    let (x, y) = find(&prims, "+").expect("the + machine");
    assert!((x - 708.0).abs() < 10.0 && (y - 483.0).abs() < 10.0, "+ did not move: {x},{y}");
    let kept = saved("place").expect("the game kept the change");
    assert!(kept.contains("checkpoint"), "the kept place lost its marker: {kept}");
    assert!(kept.contains("at 700 480 +"), "the kept place missed the move: {kept}");
    // The bar wraps at frame 300. The `+` returns to its line, the
    // stray ball is gone, and the take is still playing.
    let prims = hand.wait(&mut g, 300);
    let (x, y) = find(&prims, "+").expect("the + machine");
    assert!((x - 528.0).abs() < 10.0 && (y - 423.0).abs() < 10.0, "+ did not come back: {x},{y}");
    assert!(find(&prims, "9").is_none(), "the stray ball lived past the bar");
    assert_eq!(menu_count(&prims, "▶"), 1, "the take did not keep playing");
    assert!(
        saved("place").is_some_and(|p| p.contains("at 520 420 +")),
        "the kept place still shows the move: {:?}",
        saved("place")
    );
    // And it keeps working: the restored stage feeds it another bar,
    // whose sum reaches the `out` again.
    let prims = hand.wait(&mut g, 200);
    let at_out = texts(&prims)
        .iter()
        .any(|(t, x, y)| t == "5" && (x - 840.0).abs() < 4.0 && (y - 595.0).abs() < 12.0);
    assert!(at_out, "no sum reached the out after the wrap: {:?}", texts(&prims));
}
