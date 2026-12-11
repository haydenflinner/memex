//! The adjust tool (`build-kit`): a `ui-kit` panel of sliders bound to
//! the world's `Tune` — the numbers that used to be `const`s. These
//! tests drive the panel headless: the typed name takes the tool, a
//! slider drag turns a knob, a gate shoves less, `reset` restores, a
//! press inside the panel stays out of the stage, and the `knob` lines
//! of the Place's text carry the tuning to the next run.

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
        self.press_at(g, x, y, "left");
    }
    fn press_at(&mut self, g: &mut Game, x: f64, y: f64, button: &str) {
        (self.x, self.y, self.down) = (x, y, true);
        self.frame(
            g,
            vec![Ev::MouseDown {
                x,
                y,
                button: button.into(),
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
        self.release_at(g, "left");
    }
    fn release_at(&mut self, g: &mut Game, button: &str) {
        self.down = false;
        self.frame(
            g,
            vec![Ev::MouseUp {
                x: self.x,
                y: self.y,
                button: button.into(),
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

fn all_texts(prims: &[DrawPrim]) -> Vec<(String, f64, f64)> {
    prims
        .iter()
        .filter_map(|p| match p {
            DrawPrim::Text { text, x, y, .. } => Some((text.clone(), *x, *y)),
            _ => None,
        })
        .collect()
}

/// Where the first text `label` is drawn, or none.
fn find_text(prims: &[DrawPrim], label: &str) -> Option<(f64, f64)> {
    all_texts(prims)
        .into_iter()
        .find(|(t, _, _)| t == label)
        .map(|(_, x, y)| (x, y))
}

fn count(prims: &[DrawPrim], label: &str) -> usize {
    all_texts(prims).iter().filter(|(t, _, _)| t == label).count()
}

/// A small Place for the tests: one `+` machine and two balls, the
/// same bench `evalworld.rs` uses.
const BENCH: &str = "at 520 420 +\nball 250 500 2\nball 330 500 3";

fn fresh() -> (Game, Hand) {
    let mut g = page_with_place("eval-world", BENCH);
    let hand = Hand {
        x: 100.0,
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

/// The gate shove slider's value text, drawn at the slider's right
/// edge once the panel is open. Its track begins 82 px to the left.
fn shove_text(prims: &[DrawPrim]) -> Option<(f64, f64)> {
    find_text(prims, "380.0")
}

/// Press the gate shove slider at its track's left end: the knob goes
/// to 0. `at` is where the value text was.
fn zero_shove(g: &mut Game, hand: &mut Hand, at: (f64, f64)) {
    hand.press(g, at.0 - 82.0, at.1 - 6.5);
    hand.release(g);
}

/// Drop a latched gate and a token through it, and answer where the
/// token ends up. The gate and nub sit inside the panel's rect, which
/// is the point: typing, not pressing, builds them.
fn dropped_through_gate(g: &mut Game, hand: &mut Hand) -> (f64, f64) {
    drop_at(g, hand, 800.0, 240.0, "gate");
    drop_at(g, hand, 734.0, 190.0, "true");
    hand.wait(g, 60);
    drop_at(g, hand, 800.0, 140.0, "7");
    let prims = hand.wait(g, 40);
    all_texts(&prims)
        .into_iter()
        .find(|(t, _, _)| t == "7")
        .map(|(_, x, y)| (x, y - 7.0))
        .expect("the 7 is still a ball")
}

// r[verify evalworld.tool.adjust]
#[test]
fn the_adjust_tool_opens_the_panel_and_turns_a_knob() {
    let (mut g, mut hand) = fresh();
    // The tool by name.
    hand.type_line(&mut g, "adjust");
    let prims = hand.wait(&mut g, 3);
    let at = shove_text(&prims).unwrap_or_else(|| {
        panic!("no gate shove value: {:?}", all_texts(&prims))
    });
    assert!(find_text(&prims, "feel").is_some(), "no panel title");
    // Press at the left end of the slider's track: the shove goes to 0.
    zero_shove(&mut g, &mut hand, at);
    let prims = hand.wait(&mut g, 3);
    assert!(
        find_text(&prims, "0.0").is_some(),
        "the knob did not turn: {:?}",
        all_texts(&prims)
    );
    assert!(shove_text(&prims).is_none());
    // `reset` gives the defaults back.
    let (rx, ry) = find_text(&prims, "reset").expect("the reset button");
    hand.press(&mut g, rx, ry);
    hand.release(&mut g);
    let prims = hand.wait(&mut g, 3);
    assert!(
        shove_text(&prims).is_some(),
        "reset did not restore: {:?}",
        all_texts(&prims)
    );
}

// r[verify evalworld.tool.adjust]
#[test]
fn a_turned_knob_changes_the_rules() {
    // With the default shove the token leaves the gate to the right.
    let (mut g, mut hand) = fresh();
    let (x, _) = dropped_through_gate(&mut g, &mut hand);
    assert!(x > 850.0, "default gate: the 7 went to {x}");

    // With the shove turned to nothing the token falls straight.
    let (mut g, mut hand) = fresh();
    hand.type_line(&mut g, "adjust");
    let prims = hand.wait(&mut g, 3);
    let at = shove_text(&prims).expect("the panel is open");
    zero_shove(&mut g, &mut hand, at);
    let (x, _) = dropped_through_gate(&mut g, &mut hand);
    assert!(
        (x - 800.0).abs() < 40.0,
        "turned-down gate: the 7 went to {x}"
    );
}

// r[verify evalworld.tool.adjust]
#[test]
fn the_panel_takes_only_the_presses_inside_it() {
    let (mut g, mut hand) = fresh();
    // A source inside where the panel's rect will be.
    drop_at(&mut g, &mut hand, 800.0, 240.0, "in a 9");
    // With the hand tool (panel hidden) a press on it hands out a
    // ball: the panel's rect is no dead zone while it is away.
    hand.press(&mut g, 800.0, 240.0);
    hand.wait(&mut g, 5);
    hand.release(&mut g);
    let prims = hand.wait(&mut g, 5);
    assert_eq!(count(&prims, "9"), 2, "the press gave no ball");
    // With the adjust tool a left press inside the panel is the
    // panel's: no ball comes out of the source under it.
    hand.type_line(&mut g, "adjust");
    hand.wait(&mut g, 3);
    hand.press(&mut g, 800.0, 240.0);
    hand.wait(&mut g, 5);
    hand.release(&mut g);
    let prims = hand.wait(&mut g, 5);
    assert_eq!(
        count(&prims, "9"),
        2,
        "the panel press reached the stage: {:?}",
        all_texts(&prims)
    );
    // The right button stays the stage's even inside the panel's box:
    // a right-drag picks the source up and moves it.
    hand.press_at(&mut g, 800.0, 240.0, "right");
    hand.carry(&mut g, 760.0, 320.0, 5);
    hand.release_at(&mut g, "right");
    let prims = hand.wait(&mut g, 3);
    let (ix, iy) = find_text(&prims, "in a").expect("the source's label");
    assert!(
        (ix - 800.0).abs() > 15.0 || (iy - 260.0).abs() > 15.0,
        "the right-drag did not move the source: {ix} {iy}"
    );
    // A press outside the panel still reaches the stage: the 👆 menu
    // button takes the hand tool back, and the panel closes.
    hand.press(&mut g, 104.0, 67.0);
    hand.release(&mut g);
    let prims = hand.wait(&mut g, 3);
    assert!(
        find_text(&prims, "feel").is_none(),
        "the panel stayed open: {:?}",
        all_texts(&prims)
    );
    // With the panel shut its old rect is live again: a press on the
    // moved source hands another ball out.
    hand.press(&mut g, ix + 0.0, iy - 20.0);
    hand.wait(&mut g, 5);
    hand.release(&mut g);
    let prims = hand.wait(&mut g, 5);
    assert_eq!(
        count(&prims, "9"),
        3,
        "a press under the closed panel did not reach the stage: {:?}",
        all_texts(&prims)
    );
}

// r[verify evalworld.tool.adjust]
// r[verify evalworld.place.text]
#[test]
fn a_turned_knob_is_a_line_of_the_place() {
    let (mut g, mut hand) = fresh();
    hand.type_line(&mut g, "adjust");
    let prims = hand.wait(&mut g, 3);
    let at = shove_text(&prims).expect("the panel is open");
    zero_shove(&mut g, &mut hand, at);
    // The keeper writes every six frames when nothing is moving.
    hand.wait(&mut g, 12);
    let text = saved("place").expect("the place was kept");
    assert!(
        text.contains("knob gate_shove 0"),
        "no knob line in:\n{text}"
    );
    // A page that keeps the same text opens with the knob turned.
    let mut g2 = page_with_place("eval-world", &text);
    let hand2 = Hand {
        x: 100.0,
        y: 100.0,
        down: false,
    };
    hand2.wait(&mut g2, 2);
    hand2.type_line(&mut g2, "adjust");
    let prims = hand2.wait(&mut g2, 3);
    assert!(
        find_text(&prims, "0.0").is_some(),
        "the kept knob did not load: {:?}",
        all_texts(&prims)
    );
    assert!(shove_text(&prims).is_none());
}

/// The panel costs nothing while it is closed, and one layout pass
/// while it is open.
#[test]
fn the_panel_is_cheap_when_closed() {
    let (mut g, hand) = fresh();
    hand.wait(&mut g, 10);
    let before = g.steps;
    hand.wait(&mut g, 30);
    let closed = (g.steps - before) / 30;
    hand.type_line(&mut g, "adjust");
    hand.wait(&mut g, 10);
    let before = g.steps;
    hand.wait(&mut g, 30);
    let open = (g.steps - before) / 30;
    println!("ops a frame: closed {closed}, adjust panel open {open}");
    assert!(open - closed < 60_000, "the panel costs {open} ops a frame");
}
