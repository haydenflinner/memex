//! The eval-world book (`web/evalworld/*.lina`): Lina pages that are
//! written inside the app and mirrored here. These tests play the
//! game headless, with a scripted hand, and read what it draws.

use literate_eval::game::{Ev, Game, GameEnv, HostState, Input, Key};
use literate_eval::GameOut;
use std::cell::RefCell;
use literate_eval::DrawPrim;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const DT: f64 = 1.0 / 60.0;

pub(super) fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|e| e == "lina") {
            out.push(p);
        }
    }
}

thread_local! {
    /// The last text the game under test kept with `game::save` in the
    /// slot `place`.
    static LAST_SAVE: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The last text it kept in each slot.
    static SAVES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    /// The frequency (Hz) of each sound the game under test has played.
    static HEARD: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
    /// The viewport width the host reports this frame — the phone
    /// layer keys on it (`phone-kit`'s `on_phone`).
    static VIEW_W: RefCell<f64> = const { RefCell::new(0.0) };
}

fn set_view_w(px: f64) {
    VIEW_W.with(|v| *v.borrow_mut() = px);
}

fn heard() -> Vec<f64> {
    HEARD.with(|h| h.borrow().clone())
}

fn last_save() -> Option<String> {
    LAST_SAVE.with(|s| s.borrow().clone())
}

/// A page of the book, started the way the app starts a page that has
/// kept `place` in its `save` card.
fn page_with_place(name: &str, place: &str) -> Game {
    page_with_saves(name, &[("place", place)])
}

/// A page started with several `save` cards: `(slot, text)` each.
fn page_with_saves(name: &str, saves: &[(&str, &str)]) -> Game {
    let mut g = page(name);
    let mut env = GameEnv::default();
    for (slot, text) in saves {
        env.saves.insert(slot.to_string(), text.to_string());
    }
    g.set_env(env);
    LAST_SAVE.with(|s| *s.borrow_mut() = None);
    SAVES.with(|s| s.borrow_mut().clear());
    HEARD.with(|h| h.borrow_mut().clear());
    VIEW_W.with(|v| *v.borrow_mut() = 0.0);
    g
}

fn saved(slot: &str) -> Option<String> {
    SAVES.with(|s| s.borrow().get(slot).cloned())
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
        assert!(!paths.is_empty(), "no Lina sources in {dir}");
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
            host: HostState {
                view_w: VIEW_W.with(|v| *v.borrow()),
                ..Default::default()
            },
            ..Default::default()
        }
    }
    fn frame(&self, g: &mut Game, evs: Vec<Ev>) -> Vec<DrawPrim> {
        let prims = g.feed_and_frame(self.input(), evs).unwrap();
        for out in g.take_out() {
            match out {
                GameOut::Save { slot, text } => {
                    if slot == "place" {
                        LAST_SAVE.with(|s| *s.borrow_mut() = Some(text.clone()));
                    }
                    SAVES.with(|s| s.borrow_mut().insert(slot, text));
                }
                // a ZzFX array: [volume, randomness, frequency, …]
                GameOut::Sfx { params, .. } => {
                    HEARD.with(|h| h.borrow_mut().push(params.get(2).copied().unwrap_or(0.0)));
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
/// two rows of tool icons and the pedals under them. y grows down.
fn in_menu(x: f64, y: f64) -> bool {
    (80.0..620.0).contains(&x) && y < 170.0
}

/// The texts of the world: everything drawn but the menu. An empty
/// pedal shows `+`, which is also the name of a machine.
fn texts(prims: &[DrawPrim]) -> Vec<(String, f64, f64)> {
    all_texts(prims).into_iter().filter(|(_, x, y)| !in_menu(*x, *y)).collect()
}

/// How many times the menu shows `label`: a pedal's sign, a tool's icon.
fn menu_count(prims: &[DrawPrim], label: &str) -> usize {
    all_texts(prims).iter().filter(|(t, x, y)| t == label && in_menu(*x, *y)).count()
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

/// The `+` machine on the opening stage: center (520, 420), 120 wide,
/// two in-ports on its left edge, the out-port on its right.
const PLUS_IN: (f64, f64) = (460.0, 420.0);
const PLUS_OUT: (f64, f64) = (580.0, 420.0);

/// Grip the ball that shows `label` and carry it into the `+` machine.
fn feed_plus(g: &mut Game, hand: &mut Hand, label: &str) {
    let prims = hand.wait(g, 1);
    let (x, y) = find(&prims, label).unwrap_or_else(|| panic!("no ball {label}"));
    hand.press(g, x, y);
    // Up over the machine first, then down onto its left edge, so the
    // carry does not drag the ball through the box.
    hand.carry(g, PLUS_IN.0 - 60.0, PLUS_IN.1 - 40.0, 40);
    hand.carry(g, PLUS_IN.0 - 6.0, PLUS_IN.1, 30);
    hand.wait(g, 20);
    hand.release(g);
}

// r[verify evalworld.machine.fire]
// r[verify evalworld.hand.grip]
// r[verify evalworld.machine.pull]
#[test]
fn two_and_three_through_plus_make_five() {
    let mut g = page_with_place("eval-world", BENCH);
    let mut hand = Hand {
        x: 100.0,
        y: 200.0,
        down: false,
    };
    // Let the two opening balls settle on the floor.
    let prims = hand.wait(&mut g, 90);
    assert_eq!(count(&prims, "2"), 1);
    assert_eq!(count(&prims, "3"), 1);

    feed_plus(&mut g, &mut hand, "2");
    let prims = hand.wait(&mut g, 10);
    // The 2 left the stage as a ball and shows in a port.
    assert_eq!(count(&prims, "2"), 1, "the 2 is in a port: {:?}", texts(&prims));
    assert_eq!(count(&prims, "5"), 0);

    feed_plus(&mut g, &mut hand, "3");
    let prims = hand.wait(&mut g, 10);
    // Both ports filled, the machine ran: the 5 waits in the out-port.
    assert_eq!(count(&prims, "5"), 1, "no 5 yet: {:?}", texts(&prims));
    assert_eq!(count(&prims, "2") + count(&prims, "3"), 0);

    // Pull the answer out and carry it away.
    hand.press(&mut g, PLUS_OUT.0, PLUS_OUT.1);
    hand.carry(&mut g, 800.0, 300.0, 40);
    hand.release(&mut g);
    let prims = hand.wait(&mut g, 120);
    let (x, y) = find(&prims, "5").expect("the 5 is a ball");
    assert!(x > 620.0, "the 5 was not carried off the machine: {x},{y}");
    assert!(y > 600.0, "the 5 did not fall to the floor: {x},{y}");
}

// r[verify evalworld.spawn.typed]
#[test]
fn typing_drops_values_and_machines() {
    let mut g = page_with_place("eval-world", BENCH);
    let mut hand = Hand {
        x: 800.0,
        y: 300.0,
        down: false,
    };
    hand.wait(&mut g, 5);
    hand.type_line(&mut g, "7");
    (hand.x, hand.y) = (700.0, 500.0);
    hand.wait(&mut g, 1);
    hand.type_line(&mut g, "neg");
    let prims = hand.wait(&mut g, 60);
    assert_eq!(count(&prims, "7"), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "neg"), 1, "{:?}", texts(&prims));
}

// r[verify evalworld.machine.fire]
#[test]
fn a_ball_dropped_on_a_one_port_machine_runs_it() {
    let (mut g, mut hand) = fresh();
    drop_at(&mut g, &mut hand, 800.0, 400.0, "neg");
    drop_at(&mut g, &mut hand, 780.0, 280.0, "7");
    let prims = hand.wait(&mut g, 90);
    assert_eq!(count(&prims, "7"), 0, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "-7"), 1, "{:?}", texts(&prims));
}

// r[verify evalworld.value.bad]
#[test]
fn a_wrong_input_makes_a_bad_ball_that_says_why() {
    let (mut g, mut hand) = fresh();
    drop_at(&mut g, &mut hand, 800.0, 400.0, "neg");
    drop_at(&mut g, &mut hand, 780.0, 280.0, "cat");
    let prims = hand.wait(&mut g, 90);
    assert_eq!(count(&prims, "✗"), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "neg wants a number, got cat"), 1, "{:?}", texts(&prims));
}

/// Move the idle hand to a point and type a line there: the thing or
/// value appears at the hand.
fn drop_at(g: &mut Game, hand: &mut Hand, x: f64, y: f64, text: &str) {
    (hand.x, hand.y) = (x, y);
    hand.wait(g, 1);
    hand.type_line(g, text);
}

/// A small Place for the rule tests: one `+` machine and two balls.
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

// r[verify evalworld.gate.latch]
// r[verify evalworld.gate.shove]
#[test]
fn a_gate_shoves_by_the_bit_on_its_nub() {
    for (bit, right) in [("true", true), ("false", false)] {
        let (mut g, mut hand) = fresh();
        // The gate hangs high on the right, clear of the opening stage.
        drop_at(&mut g, &mut hand, 800.0, 240.0, "gate");
        // Its nub is 66 px left of its center: drop the control there.
        drop_at(&mut g, &mut hand, 734.0, 190.0, bit);
        let prims = hand.wait(&mut g, 60);
        assert_eq!(count(&prims, "dir"), 0, "{bit}: the gate did not latch");
        // A token dropped through the region goes the way it points.
        // Read it soon after the gate, before it can reach a wall.
        drop_at(&mut g, &mut hand, 800.0, 140.0, "7");
        let prims = hand.wait(&mut g, 40);
        let (x, _) = find(&prims, "7").expect("the 7 is still a ball");
        if right {
            assert!(x > 850.0, "true gate: the 7 went to {x}");
        } else {
            assert!(x < 750.0, "false gate: the 7 went to {x}");
        }
        // Press the nub: the gate is unset again.
        hand.press(&mut g, 734.0, 240.0);
        hand.release(&mut g);
        let prims = hand.wait(&mut g, 2);
        assert_eq!(count(&prims, "dir"), 1, "{bit}: the nub did not empty");
    }
}

// r[verify evalworld.gate.unset]
#[test]
fn an_unset_gate_lets_a_ball_fall_straight() {
    let (mut g, mut hand) = fresh();
    drop_at(&mut g, &mut hand, 800.0, 240.0, "gate");
    drop_at(&mut g, &mut hand, 800.0, 140.0, "7");
    let prims = hand.wait(&mut g, 40);
    let (x, y) = find(&prims, "7").unwrap();
    assert!(y > 280.0, "the 7 has not passed the gate yet: y {y}");
    assert!((x - 800.0).abs() < 30.0, "the 7 drifted to {x}");
}

// r[verify evalworld.prism.bend]
#[test]
fn a_prism_sends_yes_and_no_apart() {
    let (mut g, mut hand) = fresh();
    drop_at(&mut g, &mut hand, 780.0, 320.0, "prism");
    drop_at(&mut g, &mut hand, 780.0, 120.0, "true");
    hand.wait(&mut g, 150);
    drop_at(&mut g, &mut hand, 780.0, 120.0, "false");
    let prims = hand.wait(&mut g, 150);
    let (yes, _) = find(&prims, "1").expect("the true ball");
    let (no, _) = find(&prims, "0").expect("the false ball");
    assert!(yes > 800.0, "the yes ball went to {yes}");
    assert!(no < 760.0, "the no ball went to {no}");
}

// r[verify evalworld.copy.twin]
#[test]
fn a_copy_makes_one_twin() {
    let (mut g, mut hand) = fresh();
    drop_at(&mut g, &mut hand, 780.0, 320.0, "copy");
    drop_at(&mut g, &mut hand, 780.0, 120.0, "4");
    let prims = hand.wait(&mut g, 200);
    assert_eq!(count(&prims, "4"), 2, "{:?}", texts(&prims));
}

// r[verify evalworld.list.absorb]
// r[verify evalworld.list.pull]
#[test]
fn a_list_keeps_order_and_gives_back_from_either_end() {
    let (mut g, mut hand) = fresh();
    drop_at(&mut g, &mut hand, 780.0, 400.0, "list");
    // Each ball lands on the right half: it joins the back.
    for v in ["1", "2", "3"] {
        drop_at(&mut g, &mut hand, 820.0, 280.0, v);
        hand.wait(&mut g, 60);
    }
    let prims = hand.wait(&mut g, 5);
    assert_eq!(count(&prims, "[1 2 3]"), 1, "{:?}", texts(&prims));
    // A ball on the left half joins the front.
    drop_at(&mut g, &mut hand, 740.0, 280.0, "0");
    let prims = hand.wait(&mut g, 60);
    assert_eq!(count(&prims, "[0 1 2 3]"), 1, "{:?}", texts(&prims));
    // Press the right end: the back item comes out into the hand.
    hand.press(&mut g, 830.0, 400.0);
    hand.carry(&mut g, 900.0, 240.0, 30);
    hand.release(&mut g);
    let prims = hand.wait(&mut g, 90);
    assert_eq!(count(&prims, "[0 1 2]"), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "3"), 2, "the opening 3 and the pulled 3: {:?}", texts(&prims));
}

// r[verify evalworld.io.source]
// r[verify evalworld.io.sink]
#[test]
fn a_source_hands_out_and_a_sink_takes_in() {
    let (mut g, mut hand) = fresh();
    drop_at(&mut g, &mut hand, 700.0, 240.0, "in a 9");
    drop_at(&mut g, &mut hand, 860.0, 500.0, "out sum");
    hand.wait(&mut g, 5);
    // Press the source: a 9 comes into the hand. Carry it over the
    // sink and let it fall in.
    hand.press(&mut g, 700.0, 240.0);
    hand.carry(&mut g, 860.0, 380.0, 50);
    hand.wait(&mut g, 20);
    hand.release(&mut g);
    let prims = hand.wait(&mut g, 90);
    // The source still shows its 9, the sink shows the 9 it took, and
    // no 9 ball is left.
    assert_eq!(count(&prims, "9"), 2, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "out sum"), 1);
    let nines: Vec<_> = texts(&prims).into_iter().filter(|(t, _, _)| t == "9").collect();
    assert!(nines.iter().any(|(_, x, _)| (x - 860.0).abs() < 2.0), "{nines:?}");
}

impl Hand {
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
}

/// The first pedal's center.
/// The first pedal: 56 by 52, under the tool menu.
const PEDAL_0: (f64, f64) = (116.0, 138.0);
const SRC_A: (f64, f64) = (200.0, 240.0);
const SRC_B: (f64, f64) = (300.0, 240.0);

/// Record one take on the first pedal: feed `+` from the two sources,
/// pull the answer out, throw it right. Leaves the take looping.
fn record_adder(g: &mut Game, hand: &mut Hand) {
    drop_at(g, hand, SRC_A.0, SRC_A.1, "in a 2");
    drop_at(g, hand, SRC_B.0, SRC_B.1, "in b 3");
    hand.wait(g, 5);
    hand.tap(g, PEDAL_0.0, PEDAL_0.1);
    for src in [SRC_A, SRC_B] {
        hand.carry(g, src.0, src.1, 10);
        hand.press(g, src.0, src.1);
        hand.carry(g, 400.0, 370.0, 25);
        hand.carry(g, 454.0, 420.0, 20);
        hand.wait(g, 15);
        hand.release(g);
        hand.wait(g, 10);
    }
    hand.carry(g, PLUS_OUT.0, PLUS_OUT.1, 10);
    hand.press(g, PLUS_OUT.0, PLUS_OUT.1);
    hand.carry(g, 820.0, 280.0, 30);
    hand.release(g);
    hand.wait(g, 20);
    hand.carry(g, PEDAL_0.0, PEDAL_0.1, 10);
    hand.tap(g, PEDAL_0.0, PEDAL_0.1);
}

// r[verify evalworld.take.record]
// r[verify evalworld.take.replay]
// r[verify evalworld.pedal.cycle]
#[test]
fn a_looping_take_runs_the_machine_without_you() {
    let (mut g, mut hand) = fresh();
    record_adder(&mut g, &mut hand);
    let prims = hand.wait(&mut g, 2);
    assert_eq!(menu_count(&prims, "▶"), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "5"), 1, "the one I made by hand: {:?}", texts(&prims));
    // Park the hand and watch three loops go by.
    (hand.x, hand.y) = (900.0, 100.0);
    let prims = hand.wait(&mut g, 900);
    assert!(count(&prims, "5") >= 3, "the loop made no more 5s: {:?}", texts(&prims));
    // Tap the pedal: muted, and the count stops.
    hand.tap(&mut g, PEDAL_0.0, PEDAL_0.1);
    (hand.x, hand.y) = (900.0, 100.0);
    let before = count(&hand.wait(&mut g, 60), "5");
    let prims = hand.wait(&mut g, 600);
    assert_eq!(menu_count(&prims, "‖"), 1);
    assert_eq!(count(&prims, "5"), before, "a muted take kept working");
}

// r[verify evalworld.take.retarget]
// r[verify evalworld.thing.move]
#[test]
fn a_take_follows_a_machine_that_moved() {
    let (mut g, mut hand) = fresh();
    record_adder(&mut g, &mut hand);
    // Move the `+` machine up and to the right.
    hand.move_thing(&mut g, (520.0, 420.0), (700.0, 500.0));
    (hand.x, hand.y) = (900.0, 100.0);
    let prims = hand.wait(&mut g, 30);
    let (mx, my) = find(&prims, "+").expect("the machine's label");
    assert!((mx - 708.0).abs() < 12.0 && (my - 503.0).abs() < 12.0, "machine at {mx},{my}");
    let before = count(&prims, "5");
    // The take's strokes named the machine, so they end on it where it
    // is now. Hands that kept the old path would drop every ball on
    // the floor and make no more 5s.
    let prims = hand.wait(&mut g, 1200);
    assert!(
        count(&prims, "5") >= before + 2,
        "the take did not follow the machine: {} then {} fives, {:?}",
        before,
        count(&prims, "5"),
        texts(&prims)
    );
}

// r[verify evalworld.pedal.erase]
#[test]
fn holding_a_pedal_erases_its_take() {
    let (mut g, mut hand) = fresh();
    record_adder(&mut g, &mut hand);
    hand.press(&mut g, PEDAL_0.0, PEDAL_0.1);
    hand.wait(&mut g, 40);
    hand.release(&mut g);
    let prims = hand.wait(&mut g, 5);
    assert_eq!(menu_count(&prims, "▶"), 0, "{:?}", texts(&prims));
    assert_eq!(menu_count(&prims, "+"), 1, "{:?}", texts(&prims));
}

// r[verify evalworld.thing.move]
#[test]
fn a_moved_thing_stops_where_the_button_came_up() {
    let (mut g, mut hand) = fresh();
    (hand.x, hand.y) = (520.0, 420.0);
    hand.frame(
        &mut g,
        vec![Ev::MouseDown {
            x: 520.0,
            y: 420.0,
            button: "right".into(),
            player: 0,
        }],
    );
    hand.carry(&mut g, 700.0, 500.0, 20);
    // The release and a later move reach the game in one frame: the
    // frame's pointer is already far from where the button came up.
    (hand.x, hand.y) = (950.0, 100.0);
    hand.frame(
        &mut g,
        vec![Ev::MouseUp {
            x: 700.0,
            y: 500.0,
            button: "right".into(),
            player: 0,
        }],
    );
    let prims = hand.wait(&mut g, 10);
    let (mx, my) = find(&prims, "+").expect("the machine's label");
    assert!((mx - 708.0).abs() < 3.0 && (my - 503.0).abs() < 3.0, "machine at {mx},{my}");
}

// r[verify game.save]
// r[verify game.save.load]
// r[verify evalworld.place.text]
// r[verify evalworld.place.keep]
// r[verify evalworld.place.load]
// r[verify evalworld.take.waypoints]
#[test]
fn a_place_is_kept_on_the_page_and_comes_back() {
    let (mut g, mut hand) = fresh();
    record_adder(&mut g, &mut hand);
    drop_at(&mut g, &mut hand, 800.0, 200.0, "gate");
    (hand.x, hand.y) = (900.0, 100.0);
    hand.wait(&mut g, 90);
    let place = last_save().expect("the game kept its Place");
    for line in ["at 520 420 +", "at 200 240 in a 2", "at 300 240 in b 3", "at 800 200 gate", "ball 250 500 2"] {
        assert!(place.lines().any(|l| l == line), "no line {line:?} in:\n{place}");
    }
    assert!(place.lines().any(|l| l.starts_with("take ") && l.ends_with(" play")), "{place}");
    assert!(place.contains(" source:0 200 240 machine:0 520 420"), "{place}");
    // A take of a few hundred frames is a few dozen waypoints.
    let ways = place.lines().filter(|l| l.starts_with("way ")).count();
    assert!((6..60).contains(&ways), "{ways} waypoints:\n{place}");
    assert!(place.len() < 2500, "the Place is {} bytes", place.len());

    // A new session that starts from that text has the same things and
    // the same take, and the take still runs the machine.
    let mut g = page_with_place("eval-world", &place);
    let prims = hand.wait(&mut g, 5);
    assert_eq!(menu_count(&prims, "▶"), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "in a"), 1);
    assert_eq!(count(&prims, "in b"), 1);
    assert_eq!(count(&prims, "gate"), 1);
    assert_eq!(count(&prims, "+"), 1);
    assert_eq!(count(&prims, "5"), 0);
    let prims = hand.wait(&mut g, 900);
    assert!(count(&prims, "5") >= 2, "the kept take made no 5s: {:?}", texts(&prims));
    // Nothing changed, so the game had nothing new to keep.
    assert_eq!(last_save(), None, "a Place read back and written again differs");
}

// r[verify evalworld.place.load]
#[test]
fn a_place_written_by_hand_builds_the_stage() {
    let place = "note: a line this kit does not know is a note\n\
                 at 300 400 neg\n\
                 at 700 300 out result\n\
                 ball 280 280 7";
    let mut g = page_with_place("eval-world", place);
    let hand = Hand {
        x: 900.0,
        y: 100.0,
        down: false,
    };
    // The 7 starts over the `neg` machine and falls into it.
    let prims = hand.wait(&mut g, 90);
    assert_eq!(count(&prims, "neg"), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "out result"), 1);
    assert_eq!(count(&prims, "-7"), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "+"), 0, "the default stage was built too");
}

// r[verify evalworld.place.load]
// r[verify evalworld.take.replay]
#[test]
fn the_page_starts_with_a_machine_that_runs_itself() {
    // No kept Place: the page's own starting Place, written by hand.
    let mut g = page("eval-world");
    let hand = Hand {
        x: 900.0,
        y: 100.0,
        down: false,
    };
    let prims = hand.wait(&mut g, 5);
    assert_eq!(menu_count(&prims, "▶"), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "out sum"), 1);
    // One loop is 300 frames: by then the hand has fed the machine,
    // pulled the 5 and dropped it in the sink.
    let prims = hand.wait(&mut g, 400);
    let fives: Vec<_> = texts(&prims).into_iter().filter(|(t, _, _)| t == "5").collect();
    assert!(
        fives.iter().any(|(_, x, y)| (x - 840.0).abs() < 2.0 && (y - 602.0).abs() < 4.0),
        "the sink does not show a 5: {:?}",
        texts(&prims)
    );
    // It keeps going, and the sink takes each 5: none pile up.
    let prims = hand.wait(&mut g, 1500);
    assert!(count(&prims, "5") <= 3, "5s are piling up: {:?}", texts(&prims));
}

/// Type a tool's name with the hand parked out of the way.
fn take_tool(g: &mut Game, hand: &mut Hand, tool: &str) {
    (hand.x, hand.y) = (120.0, 100.0);
    hand.wait(g, 1);
    hand.type_line(g, tool);
}

/// Drag a line with the tool in hand.
fn draw_line(g: &mut Game, hand: &mut Hand, from: (f64, f64), to: (f64, f64)) {
    (hand.x, hand.y) = from;
    hand.wait(g, 1);
    hand.press(g, from.0, from.1);
    hand.carry(g, to.0, to.1, 20);
    hand.release(g);
}

// r[verify evalworld.wall.draw]
// r[verify evalworld.tool.pick]
// r[verify evalworld.tool.erase]
// r[verify evalworld.place.text]
#[test]
fn a_drawn_wall_holds_a_ball_until_it_is_erased() {
    let (mut g, mut hand) = fresh();
    take_tool(&mut g, &mut hand, "wall");
    draw_line(&mut g, &mut hand, (700.0, 500.0), (900.0, 500.0));
    drop_at(&mut g, &mut hand, 800.0, 320.0, "9");
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 150);
    let (_, y) = find(&prims, "9").expect("the 9");
    assert!(y > 455.0 && y < 500.0, "the 9 is not resting on the wall: y {y}");
    // The wall is part of the Place.
    let place = last_save().expect("the game kept its Place");
    let wall = place.lines().find(|l| l.starts_with("wall ")).expect("a wall line");
    assert!(wall.starts_with("wall 700 500 ") && wall.ends_with(" 900 500"), "{wall}");

    // Erase it, away from the ball: the ball falls to the floor.
    take_tool(&mut g, &mut hand, "erase");
    hand.press(&mut g, 730.0, 498.0);
    hand.release(&mut g);
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 120);
    let (_, y) = find(&prims, "9").expect("the 9");
    assert!(y > 640.0, "the 9 did not fall after the wall went: y {y}");
    assert!(!last_save().unwrap().contains("wall "), "the erased wall is still kept");

    // A new session from the first text has the wall again.
    let mut g = page_with_place("eval-world", &place);
    drop_at(&mut g, &mut hand, 800.0, 320.0, "9");
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 150);
    let (_, y) = find(&prims, "9").expect("the 9");
    assert!(y > 455.0 && y < 500.0, "the kept wall did not hold the 9: y {y}");
}

// r[verify evalworld.wall.lava]
#[test]
fn lava_destroys_a_ball() {
    let (mut g, mut hand) = fresh();
    take_tool(&mut g, &mut hand, "lava");
    draw_line(&mut g, &mut hand, (700.0, 500.0), (900.0, 500.0));
    drop_at(&mut g, &mut hand, 800.0, 320.0, "9");
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 150);
    assert_eq!(count(&prims, "9"), 0, "{:?}", texts(&prims));
    assert!(last_save().unwrap().lines().any(|l| l.starts_with("lava 700 500 ")));
}

// r[verify evalworld.tool.erase]
#[test]
fn erasing_a_thing_keeps_the_takes_on_the_right_things() {
    // The starting Place with a `neg` machine in front of the `+`: the
    // take's carries name the `+` as `machine:1`.
    let place = "bar 300\n\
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
    let mut g = page_with_place("eval-world", place);
    let mut hand = Hand {
        x: 120.0,
        y: 100.0,
        down: false,
    };
    hand.wait(&mut g, 5);
    take_tool(&mut g, &mut hand, "erase");
    hand.press(&mut g, 300.0, 500.0);
    hand.release(&mut g);
    (hand.x, hand.y) = (120.0, 100.0);
    let prims = hand.wait(&mut g, 60);
    assert_eq!(count(&prims, "neg"), 0, "{:?}", texts(&prims));
    let kept = last_save().expect("the game kept the change");
    assert!(kept.contains("machine:0 520 420"), "{kept}");
    assert!(!kept.contains("machine:1"), "{kept}");
    // The take still feeds the `+` and the sink still gets its 5.
    let prims = hand.wait(&mut g, 700);
    let fives: Vec<_> = texts(&prims).into_iter().filter(|(t, _, _)| t == "5").collect();
    assert!(
        fives.iter().any(|(_, x, _)| (x - 840.0).abs() < 2.0),
        "the sink shows no 5 after the erase: {:?}",
        texts(&prims)
    );
}

/// A Place far bigger than a player builds: 20 machines, 20 gates (a
/// region and a nub each), 20 sinks, 20 sources, 50 balls, and 12
/// takes that each carry from a source to a machine.
fn big_place() -> String {
    let mut out = vec!["bar 240".to_string()];
    for i in 0..20 {
        let x = 100 + (i % 10) * 85;
        let row = i / 10;
        out.push(format!("at {x} {} neg", 200 + row * 60));
        out.push(format!("at {x} {} gate", 330 + row * 70));
        out.push(format!("at {x} {} out o{i}", 500 + row * 60));
        out.push(format!("at {x} {} in s{i} {i}", 100 + row * 30));
    }
    for i in 0..50 {
        out.push(format!("ball {} {} {i}", 90 + (i % 25) * 34, 670 - (i / 25) * 45));
    }
    for t in 0..12 {
        let sx = 100 + (t % 10) * 85;
        let sy = 100 + (t / 10) * 30;
        let my = 200 + (t / 10) * 60;
        out.push("take 240 play".to_string());
        out.push(format!("way 0 {sx} {sy}"));
        out.push(format!("way {} {sx} {}", 60 + t * 5, my - 40));
        out.push(format!("way 239 {sx} {sy}"));
        out.push(format!(
            "carry {} {} source:{t} {sx} {sy} machine:{t} {sx} {my}",
            t * 5,
            60 + t * 5
        ));
    }
    out.join("\n")
}

// r[verify evalworld.budget]
#[test]
fn the_opening_place_is_cheap() {
    // The page as it opens: four things, one take, the menu. The menu
    // reads a `const` table the plain way (`TOOL_MENU[i]`, and a count
    // of the buttons before one). When a use of a const built a copy of
    // it, that made this 74,000 ops a frame, and nothing failed. Back
    // down since consts are one shared value: 5,384 measured 2026-11-14.
    // The night added the symbol tool's frame pass and a second menu
    // row's worth of buttons (pin … adjust … listen): 6,179 measured
    // 2026-11-16. Indexes, chips, SoA and the lift added ~290 more;
    // `draw_world` walking `live` place-pulls (a minted handle per item
    // for a read-only draw) pushed it over: 6,608. Back on the index
    // walk: 6,472 measured 2026-11-18.
    let mut g = page("eval-world");
    let hand = idle_hand();
    hand.wait(&mut g, 10);
    let before = g.steps;
    hand.wait(&mut g, 120);
    let mean = (g.steps - before) / 120;
    println!("opening place: {mean} ops a frame");
    assert!(mean < 6_500, "the opening Place runs {mean} ops a frame");
}

// r[verify evalworld.budget]
#[test]
fn a_big_place_stays_far_inside_the_frame_budget() {
    let place = big_place();
    let mut g = page_with_place("eval-world", &place);
    let hand = Hand {
        x: 500.0,
        y: 60.0,
        down: false,
    };
    let (mut worst, mut total, mut worst_at) = (0u64, 0u64, 0u64);
    let mut per = Vec::new();
    // The worst frame's own call tree, for the failure message.
    let mut worst_tree = Vec::new();
    // Few frames: the dev build steps 50 soft bodies slowly. Measured
    // over 600 frames on 2026-11-14: mean 20,624 ops, worst 90,341.
    let frames = 90u64;
    for i in 0..frames {
        let before = g.steps;
        let tree_before = g.op_tree();
        hand.frame(&mut g, vec![]);
        let used = g.steps - before;
        if used > worst {
            worst_at = i;
            worst_tree = frame_tree(&tree_before, &g.op_tree(), used / 50);
        }
        worst = worst.max(used);
        total += used;
        per.push(used);
    }
    println!("big place: mean {} ops a frame, worst {worst} at frame {worst_at}", total / frames);
    println!("big place: first frames {:?}", &per[..per.len().min(12)]);
    // A frame may run 1,000,000 ops. About a tenth of that leaves room
    // for a Place ten times this size. The dims pass raised the worst a
    // little: 102,445 measured 2026-11-14 (was 90,341 before it). The
    // generator work in mimas raised every call's fuel by about a
    // twelfth, and the night added the checkpoint, the in-port hold,
    // the pin tool and ink walls: 114,630 measured 2026-11-16, worst
    // seen 115,478. The `SoA` move (the thing lists keep their
    // tombstone column beside the payload, so a thing read is one
    // column hop deeper) added about four percent: 120,827 measured
    // 2026-11-17. The sweep already runs only on an erase
    // (`needs_sweep`) and `hand_at` caches a carry's ends against the
    // world's `moved` count.
    assert!(
        worst < 125_000,
        "worst frame ran {worst} ops at frame {worst_at}; its calls over 2%:\n{}",
        worst_tree.join("\n")
    );
}

/// The calls one frame ran: the difference of the cumulative op trees
/// read before and after it, keyed by call path, as indented
/// `incl own name` lines. Calls that ran fewer than `floor` ops are left
/// out.
fn frame_tree(
    before: &[(usize, String, u64, u64)],
    after: &[(usize, String, u64, u64)],
    floor: u64,
) -> Vec<String> {
    fn keyed(tree: &[(usize, String, u64, u64)]) -> Vec<(String, usize, String, u64, u64)> {
        let mut path: Vec<&str> = Vec::new();
        tree.iter()
            .map(|(depth, name, incl, own)| {
                path.truncate(*depth);
                path.push(name);
                (path.join("/"), *depth, name.clone(), *incl, *own)
            })
            .collect()
    }
    let old: HashMap<String, (u64, u64)> = keyed(before)
        .into_iter()
        .map(|(k, _, _, incl, own)| (k, (incl, own)))
        .collect();
    keyed(after)
        .into_iter()
        .filter_map(|(k, depth, name, incl, own)| {
            let (i0, o0) = old.get(&k).copied().unwrap_or((0, 0));
            let (incl, own) = (incl.saturating_sub(i0), own.saturating_sub(o0));
            (incl >= floor).then(|| format!("{:>8} {:>8} {}{name}", incl, own, "  ".repeat(depth)))
        })
        .collect()
}

// r[verify evalworld.machine.own]
// r[verify evalworld.machine.reflect]
#[test]
fn a_function_on_the_page_is_a_machine() {
    // `double`, `hyp` and `majority` are plain functions in the page.
    let place = "at 300 420 double\nball 290 300 21\n\
                 at 700 420 hyp\nball 680 280 3\nball 690 200 4";
    let mut g = page_with_place("eval-world", place);
    let hand = Hand {
        x: 120.0,
        y: 100.0,
        down: false,
    };
    let prims = hand.wait(&mut g, 150);
    assert_eq!(count(&prims, "double"), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "42"), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "hyp"), 1);
    assert_eq!(count(&prims, "5"), 1, "{:?}", texts(&prims));
    // The machine is kept by its function's name.
    let kept = last_save().expect("kept");
    assert!(kept.contains("at 300 420 double"), "{kept}");
    // Each machine shows what its function's doc comment says.
    assert_eq!(count(&prims, "Twice a number."), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "The long side of a right triangle."), 1);
}

// r[verify evalworld.machine.reflect]
#[test]
fn a_marked_function_takes_each_parameter_by_its_type() {
    // `greet(name: str) -> str` takes text, and says so when it gets a
    // number. `majority(a: bool, b: bool, c: bool)` takes any value by
    // its truth.
    let place = "at 300 420 greet\nball 290 300 ada\n\
                 at 700 420 greet\nball 690 300 7";
    let mut g = page_with_place("eval-world", place);
    let hand = Hand {
        x: 120.0,
        y: 100.0,
        down: false,
    };
    let prims = hand.wait(&mut g, 150);
    assert_eq!(count(&prims, "\"hello, ada\""), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "✗"), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "greet wants text, got 7"), 1, "{:?}", texts(&prims));
    // The port is named as the parameter is.
    assert_eq!(count(&prims, "name"), 2, "{:?}", texts(&prims));
}

// r[verify evalworld.sound]
#[test]
fn a_machine_sings_its_answer() {
    // 2 into `neg` makes -2. On the five-note scale from middle C,
    // 2 is E4 (329.6 Hz) and -2 is G3 (196.0 Hz).
    let mut g = page_with_place("eval-world", "at 300 420 neg\nball 290 300 2");
    let hand = Hand {
        x: 120.0,
        y: 100.0,
        down: false,
    };
    hand.wait(&mut g, 120);
    let notes = heard();
    assert!(
        notes.iter().any(|f| (f - 196.0).abs() < 1.0),
        "no G3 for the answer -2 among {notes:?}"
    );
}

// r[verify evalworld.machine.outs]
#[test]
fn a_struct_result_has_an_out_port_for_each_field() {
    // `divide(a, b) -> Division { times, left }` on the page: 17 and 5
    // give 3 on the `times` port and 2 on the `left` port.
    let place = "at 500 420 divide\nball 470 280 17\nball 480 180 5";
    let mut g = page_with_place("eval-world", place);
    let mut hand = Hand {
        x: 120.0,
        y: 100.0,
        down: false,
    };
    let prims = hand.wait(&mut g, 5);
    // Empty out-ports say which is which.
    assert_eq!(count(&prims, "times"), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "left"), 1, "{:?}", texts(&prims));
    let prims = hand.wait(&mut g, 150);
    let three = find(&prims, "3").expect("3 on the times port");
    let two = find(&prims, "2").expect("2 on the left port");
    // Two ports on the right edge, `times` above `left` (y grows down).
    assert!((three.0 - 560.0).abs() < 2.0 && (two.0 - 560.0).abs() < 2.0, "{three:?} {two:?}");
    assert!(three.1 < two.1 - 20.0, "times is not above left: {three:?} {two:?}");
    // Each port gives up its own value.
    hand.press(&mut g, two.0, two.1 + 1.0);
    hand.carry(&mut g, 820.0, 280.0, 30);
    hand.release(&mut g);
    let prims = hand.wait(&mut g, 120);
    let (x, _) = find(&prims, "2").expect("the 2 is a ball");
    assert!(x > 700.0, "the 2 was not pulled out: {x}");
    assert!(find(&prims, "3").is_some_and(|(x, _)| (x - 560.0).abs() < 2.0), "the 3 left its port");
}

// r[verify evalworld.chips]
// r[verify evalworld.machine.outs]
#[test]
fn the_chips_page_runs_a_half_adder() {
    // The lessons' `half_adder(a, b) -> (int, int)` is a machine with
    // two out-ports. The page's own take feeds it 1 and 1 and carries
    // the sum bit and the carry bit to their sinks.
    let mut g = page("chips");
    let hand = Hand {
        x: 120.0,
        y: 80.0,
        down: false,
    };
    let prims = hand.wait(&mut g, 5);
    assert_eq!(count(&prims, "half_adder"), 1, "{:?}", texts(&prims));
    let prims = hand.wait(&mut g, 500);
    let at = |label: &str, x: f64| {
        texts(&prims)
            .into_iter()
            .any(|(t, tx, ty)| t == label && (tx - x).abs() < 2.0 && (ty - 552.0).abs() < 4.0)
    };
    assert!(at("0", 780.0), "the sum sink does not show 0: {:?}", texts(&prims));
    assert!(at("1", 900.0), "the carry sink does not show 1: {:?}", texts(&prims));
}

/// A Place that adds: two `in` things, a `+` machine, an `out`, and a
/// take whose hand does the work. The page's own starting Place.
const ADDER: &str = "bar 300
at 520 420 +
at 200 240 in a 2
at 300 240 in b 3
at 840 600 out sum
take 300 play
way 0 200 240
way 40 440 416
way 55 440 416
way 70 300 240
way 110 440 416
way 125 440 416
way 150 580 420
way 190 840 500
way 200 840 500
way 299 200 240
carry 0 55 source:0 200 240 machine:0 520 420
carry 70 125 source:1 300 240 machine:0 520 420
carry 150 200 machine:0 520 420 sink:0 840 600";

// r[verify evalworld.chips.place]
#[test]
fn the_chips_page_saves_a_place_per_chip() {
    let mut g = page("chips");
    let hand = idle_hand();
    hand.wait(&mut g, 5);
    let text = saved("chip:full_adder").expect("the page kept no chip:full_adder");
    eprintln!("chip:full_adder is:\n{text}");
    for line in [
        "in a 1", "in b 1", "in c 1", "chip:half_adder", "out 0", "out 1", "take ", "carry ",
    ] {
        assert!(text.contains(line), "no {line:?} in:\n{text}");
    }
    // The primitive lowers to its transistor machine: gates over
    // funnel walls, lists in the keep pockets, lava on the discard
    // floors — not the operator box.
    let nand = saved("chip:nand").expect("the page kept no chip:nand");
    eprintln!("chip:nand is:\n{nand}");
    for line in ["gate", "list", "lava", "take ", "carry "] {
        assert!(nand.contains(line), "no {line:?} in:\n{nand}");
    }
    assert!(
        !nand.lines().any(|l| l.starts_with("at ") && l.ends_with(" nand")),
        "{nand}"
    );
    for name in ["half_adder", "xor", "and", "or", "not", "add4", "alu1"] {
        eprintln!("chip:{name} is:\n{}", saved(&format!("chip:{name}")).unwrap_or_default());
    }
    // Every marked function saved a Place under `chip:`.
    for name in [
        "nand", "not", "and", "or", "xor", "mux", "dmux",
        "half_adder", "full_adder", "mux4", "add4", "inc4", "alu1",
    ] {
        let text = saved(&format!("chip:{name}")).unwrap_or_else(|| panic!("no chip:{name}"));
        assert!(text.starts_with("bar "), "chip:{name}: {text}");
        assert!(text.contains("\ntake "), "chip:{name}: {text}");
    }
}

// r[verify evalworld.chips.place]
#[test]
fn open_chip_half_adder_runs_the_generated_place() {
    // `chip:half_adder` runs its two machines: `1 xor 1` is 0 on the
    // sum sink and `1 and 1` is 1 on the carry sink.
    let mut g = page("chips");
    let hand = idle_hand();
    hand.wait(&mut g, 5);
    hand.type_line(&mut g, "open chip:half_adder");
    let prims = hand.wait(&mut g, 1000);
    let t = texts(&prims);
    let at = |y: f64| t.iter().find(|(s, x, ty)| (x - 700.0).abs() < 3.0 && (ty - y).abs() < 6.0).map(|(s, _, _)| s.clone());
    assert_eq!(at(612.0).as_deref(), Some("0"), "the sum sink: {t:?}");
    assert_eq!(at(472.0).as_deref(), Some("1"), "the carry sink: {t:?}");
}

// r[verify evalworld.chips.place]
#[test]
fn open_chip_full_adder_runs_the_generated_place() {
    // `chip:full_adder` is the Place `graph!(full_adder)` became: its
    // take feeds 1, 1 and 1 through two half-adder blocks and an or,
    // so both sinks end with a 1. Its sinks sit past the stage's right
    // wall, at the take's own out column.
    let mut g = page("chips");
    let mut hand = idle_hand();
    hand.wait(&mut g, 5);
    hand.type_line(&mut g, "open chip:full_adder");
    let prims = hand.wait(&mut g, 2000);
    let t = texts(&prims);
    let at = |y: f64| t.iter().any(|(s, x, ty)| s == "1" && (x - 1030.0).abs() < 3.0 && (ty - y).abs() < 6.0);
    assert!(at(612.0), "the sum sink shows no 1: {t:?}");
    assert!(at(472.0), "the carry sink shows no 1: {t:?}");
}

// r[verify evalworld.block.ports]
// r[verify evalworld.block.run]
// r[verify evalworld.block.result]
// r[verify evalworld.block.fast]
#[test]
fn a_place_is_a_block_in_another_place() {
    // The stage has one block, `adder`, and two balls over it. The
    // bar is long, so the balls do not come back during the test.
    let outer = "bar 3000\nat 520 420 adder\nball 500 330 7\nball 540 240 8";
    let mut g = page_with_saves("eval-world", &[("place", outer), ("adder", ADDER)]);
    let hand = idle_hand();
    let prims = hand.wait(&mut g, 3);
    // The block has the Place's name, and a port for each `in`.
    for label in ["adder", "a", "b"] {
        assert_eq!(count(&prims, label), 1, "no {label}: {:?}", texts(&prims));
    }
    // The balls fall into the ports, and the Place inside runs: its
    // hand carries the 7 and the 8 into its `+` and the 15 to its
    // `out`. That hand takes 200 frames of the Place's time. The block
    // has the 15 a few frames of the game after it fills.
    let mut filled = None;
    let mut answered = None;
    for f in 0..120 {
        let prims = hand.wait(&mut g, 1);
        let t = texts(&prims);
        let port = |label: &str, x: f64| t.iter().any(|(s, tx, _)| s == label && (tx - x).abs() < 2.0);
        if filled.is_none() && port("7", 460.0) && port("8", 460.0) {
            filled = Some(f);
        }
        if port("15", 580.0) {
            answered = Some(f);
            break;
        }
    }
    let answered = answered.expect("no 15 on the block's out-port");
    // Both balls can go in on one frame, and the 15 is then there on
    // the next frame the test looks at.
    let waited = answered - filled.unwrap_or(answered);
    assert!(waited <= 3, "the block took {waited} frames to answer");
    // The block is part of the Place the page keeps.
    hand.type_line(&mut g, "gate");
    hand.wait(&mut g, 30);
    let kept = saved("place").expect("the game kept its Place");
    assert!(kept.lines().any(|l| l == "at 520 420 adder"), "{kept}");
}

// r[verify evalworld.block.run]
// r[verify evalworld.block.fast]
#[test]
fn a_block_inside_a_block_runs() {
    // `mid` is the adder with a block where its `+` was: its hand
    // feeds the block `adder` and carries what comes out to its `out`.
    // The stage has a block `mid`. To `mid`, its block answers at
    // once, so its hand finds the 15 the first time round.
    let mid = ADDER.replace("at 520 420 +", "at 520 420 adder");
    let outer = "bar 3000\nat 520 420 mid\nball 500 330 7\nball 540 240 8";
    let mut g = page_with_saves("eval-world", &[("place", outer), ("mid", &mid), ("adder", ADDER)]);
    let hand = idle_hand();
    let prims = hand.wait(&mut g, 90);
    assert!(
        texts(&prims).iter().any(|(t, x, _)| t == "15" && (x - 580.0).abs() < 2.0),
        "the block made no 15: {:?}",
        texts(&prims)
    );
}

// r[verify evalworld.block.late]
#[test]
fn a_block_whose_place_does_not_finish_says_so() {
    // `idle` has an `in` and an `out` and no hand to join them.
    let idle = "at 300 300 in x 1\nat 700 500 out y";
    let outer = "at 520 420 idle\nball 500 330 7";
    let mut g = page_with_saves("eval-world", &[("place", outer), ("idle", idle)]);
    let hand = idle_hand();
    let prims = hand.wait(&mut g, 90);
    let stage = texts(&prims);
    assert!(stage.iter().any(|(t, _, _)| t == "idle did not finish"), "{stage:?}");
    // The block's out-port has a bad value.
    assert!(stage.iter().any(|(t, x, _)| t == "✗" && (x - 580.0).abs() < 2.0), "{stage:?}");
}

// r[verify evalworld.place.named]
#[test]
fn open_puts_another_place_on_the_stage() {
    let (mut g, mut hand) = fresh();
    hand.type_line(&mut g, "open adder");
    let prims = hand.wait(&mut g, 3);
    // A new Place is empty, and the stage says its name.
    assert_eq!(count(&prims, "+"), 0, "{:?}", texts(&prims));
    assert!(texts(&prims).iter().any(|(t, _, _)| t == "eval world · adder"), "{:?}", texts(&prims));
    drop_at(&mut g, &mut hand, 500.0, 400.0, "neg");
    hand.wait(&mut g, 30);
    assert_eq!(saved("on-stage").as_deref(), Some("adder"));
    assert!(saved("adder").is_some_and(|t| t.lines().any(|l| l == "at 500 400 neg")), "{:?}", saved("adder"));
    // The first Place was kept when the stage left it, and is as it was.
    assert!(saved("place").is_some_and(|t| t.lines().any(|l| l == "at 520 420 +")));
    hand.type_line(&mut g, "open place");
    let prims = hand.wait(&mut g, 3);
    assert_eq!(count(&prims, "+"), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "neg"), 0);
}

// r[verify evalworld.place.notes]
#[test]
fn a_note_in_the_place_stays_in_the_card() {
    let place = "the adder for lesson 3\nat 520 420 +";
    let mut g = page_with_place("eval-world", place);
    let mut hand = Hand {
        x: 900.0,
        y: 100.0,
        down: false,
    };
    drop_at(&mut g, &mut hand, 300.0, 300.0, "gate");
    hand.wait(&mut g, 30);
    let kept = last_save().expect("the game kept its Place");
    assert!(kept.lines().any(|l| l == "the adder for lesson 3"), "{kept}");
    assert!(kept.lines().any(|l| l == "at 300 300 gate"), "{kept}");
}

fn idle_hand() -> Hand {
    Hand {
        x: 900.0,
        y: 100.0,
        down: false,
    }
}

// r[verify evalworld.tool.tunnel]
#[test]
fn a_tunnel_is_two_walls_a_ball_goes_between() {
    let (mut g, mut hand) = fresh();
    take_tool(&mut g, &mut hand, "tunnel");
    draw_line(&mut g, &mut hand, (700.0, 200.0), (700.0, 500.0));
    // A ball dropped a little to one side of the middle stays between
    // the walls all the way down.
    take_tool(&mut g, &mut hand, "hand");
    drop_at(&mut g, &mut hand, 715.0, 140.0, "9");
    (hand.x, hand.y) = (120.0, 100.0);
    for _ in 0..40 {
        let prims = hand.wait(&mut g, 2);
        if let Some((x, y)) = find(&prims, "9") {
            if y > 200.0 && y < 500.0 {
                assert!((x - 700.0).abs() < 42.0, "the 9 left the tunnel at {x}, {y}");
            }
        }
    }
    let kept = last_save().expect("the game kept its Place");
    for line in ["wall 742 200 742 500", "wall 658 200 658 500"] {
        assert!(kept.lines().any(|l| l == line), "no {line:?} in:\n{kept}");
    }
}

// r[verify evalworld.tool.wheel]
// r[verify evalworld.wheel.turn]
#[test]
fn a_wheel_turns_and_carries_a_ball_over() {
    // A wheel that turns anticlockwise: its right side goes up. A ball
    // that lands on a blade there is carried up and over to the left.
    // With no wheel it falls straight down.
    let mut g = page_with_place("eval-world", "bar 240\nwheel 500 500 130\nball 590 380 7");
    let hand = idle_hand();
    let prims = hand.wait(&mut g, 2);
    let start = find(&prims, "7").expect("the 7");
    assert!((start.0 - 590.0).abs() < 3.0);
    let mut left_most = start.0;
    let mut highest = start.1;
    for _ in 0..120 {
        let prims = hand.wait(&mut g, 2);
        if let Some((x, y)) = find(&prims, "7") {
            left_most = left_most.min(x);
            highest = highest.min(y);
        }
    }
    assert!(left_most < 470.0, "the wheel did not carry the ball over: x {left_most}, y {highest}");
    // The wheel is in the Place the page keeps.
    let mut g = page_with_place("eval-world", BENCH);
    let mut hand = idle_hand();
    take_tool(&mut g, &mut hand, "wheel");
    draw_line(&mut g, &mut hand, (700.0, 300.0), (600.0, 300.0));
    hand.wait(&mut g, 30);
    let kept = last_save().expect("the game kept its Place");
    assert!(kept.lines().any(|l| l == "wheel 700 300 100"), "{kept}");
}

// r[verify evalworld.tool.spring]
// r[verify evalworld.spring.pull]
#[test]
fn a_spring_holds_a_ball_up() {
    // One end on the ball, the other on a point 120 px above it. The
    // ball hangs a little under where it was. With no spring it lies
    // on the floor, at about 690.
    let mut g = page_with_place("eval-world", "ball 400 300 5\nspring 400 300 400 180 120");
    let hand = idle_hand();
    let prims = hand.wait(&mut g, 240);
    let (x, y) = find(&prims, "5").expect("the 5");
    assert!((x - 400.0).abs() < 12.0 && (290.0..360.0).contains(&y), "the ball is at {x}, {y}");
    // The tool makes the same spring.
    let (mut g, mut hand) = fresh();
    let prims = hand.wait(&mut g, 90);
    let (x, y) = find(&prims, "2").expect("the 2 on the floor");
    take_tool(&mut g, &mut hand, "spring");
    draw_line(&mut g, &mut hand, (x, y), (x, 400.0));
    hand.wait(&mut g, 30);
    let kept = last_save().expect("the game kept its Place");
    assert!(kept.lines().any(|l| l.starts_with("spring ")), "{kept}");
    // Carry the ball away along the floor and let go: the spring
    // pulls it back.
    take_tool(&mut g, &mut hand, "hand");
    hand.press(&mut g, x, y);
    hand.carry(&mut g, x + 300.0, y - 20.0, 40);
    hand.release(&mut g);
    (hand.x, hand.y) = (900.0, 100.0);
    let prims = hand.wait(&mut g, 240);
    let (back, _) = find(&prims, "2").expect("the 2");
    assert!(back < x + 150.0, "the spring did not pull the 2 back: x {back}, from {x}");
}

// r[verify evalworld.home.back]
// r[verify evalworld.tool.home]
#[test]
fn a_ball_with_a_home_comes_back_each_bar() {
    // The 7 starts over a `neg` machine and falls in. At the next bar
    // it is made again at its home, and falls in again.
    let mut g = page_with_place("eval-world", "bar 120\nat 520 420 neg\nball 500 330 7");
    let hand = idle_hand();
    let prims = hand.wait(&mut g, 100);
    assert_eq!(count(&prims, "-7"), 1, "{:?}", texts(&prims));
    assert_eq!(count(&prims, "+1"), 0);
    let prims = hand.wait(&mut g, 100);
    assert_eq!(count(&prims, "+1"), 1, "the 7 did not come back: {:?}", texts(&prims));

    // The home tool gives a ball a home, and takes it away again.
    let (mut g, mut hand) = fresh();
    drop_at(&mut g, &mut hand, 800.0, 600.0, "9");
    hand.wait(&mut g, 90);
    let prims = hand.wait(&mut g, 1);
    let (x, y) = find(&prims, "9").expect("the 9");
    take_tool(&mut g, &mut hand, "home");
    hand.tap(&mut g, x, y);
    (hand.x, hand.y) = (120.0, 100.0);
    hand.wait(&mut g, 30);
    let kept = last_save().expect("the game kept its Place");
    assert!(kept.lines().any(|l| l.starts_with("ball ") && l.ends_with(" 9")), "{kept}");
    hand.tap(&mut g, x, y);
    (hand.x, hand.y) = (120.0, 100.0);
    hand.wait(&mut g, 30);
    let kept = last_save().unwrap();
    assert!(!kept.lines().any(|l| l.starts_with("ball ") && l.ends_with(" 9")), "{kept}");
}

// r[verify evalworld.magnet.pull]
#[test]
fn a_magnet_holds_a_ball_against_its_weight() {
    let mut g = page_with_place("eval-world", "magnets on\nat 500 400 magnet\nball 500 448 5\nball 800 448 6");
    let hand = idle_hand();
    let prims = hand.wait(&mut g, 150);
    let (_, held) = find(&prims, "5").expect("the 5");
    let (_, fell) = find(&prims, "6").expect("the 6");
    assert!(held < 470.0, "the magnet let the 5 go: y {held}");
    assert!(fell > 650.0, "the 6 did not fall: y {fell}");
    // A `repel` pushes: a ball that falls beside it goes away from it.
    let mut g = page_with_place("eval-world", "magnets on\nat 500 500 repel\nball 520 380 5");
    let prims = hand.wait(&mut g, 150);
    let (x, _) = find(&prims, "5").expect("the 5");
    assert!(x > 600.0, "the 5 was not pushed away: x {x}");
}

// r[verify evalworld.magnet.off]
#[test]
fn magnets_are_off_until_a_place_turns_them_on() {
    // With no `magnets on` line, `magnet` is a word like any other: a
    // value on a ball.
    let (mut g, mut hand) = fresh();
    drop_at(&mut g, &mut hand, 800.0, 500.0, "magnet");
    let prims = hand.wait(&mut g, 90);
    let (_, y) = find(&prims, "magnet").expect("a ball that says magnet");
    assert!(y > 640.0, "the ball did not fall: y {y}");
    // Turn them on: the same word makes the thing, and the Place says so.
    hand.type_line(&mut g, "magnets on");
    drop_at(&mut g, &mut hand, 800.0, 400.0, "magnet");
    (hand.x, hand.y) = (900.0, 100.0);
    let prims = hand.wait(&mut g, 60);
    assert_eq!(count(&prims, "∩"), 1, "{:?}", texts(&prims));
    let kept = last_save().expect("the game kept its Place");
    assert!(kept.lines().any(|l| l == "magnets on"), "{kept}");
    assert!(kept.lines().any(|l| l == "at 800 400 magnet"), "{kept}");
}

// r[verify evalworld.tool.row]
#[test]
fn a_press_on_the_row_takes_a_tool() {
    let (mut g, mut hand) = fresh();
    // The menu is two rows of icons at the top left. `erase` is the
    // fourth button of the first row.
    let prims = hand.wait(&mut g, 1);
    for icon in ["👆", "␡", "┃", "🛝", "🏠", "🎡"] {
        assert_eq!(menu_count(&prims, icon), 1, "no {icon} in the menu");
    }
    hand.tap(&mut g, 212.0, 61.0);
    hand.tap(&mut g, 520.0, 420.0);
    let prims = hand.wait(&mut g, 2);
    assert_eq!(count(&prims, "+"), 0, "{:?}", texts(&prims));
    // `hand` is the first: a press on a ball grips it again.
    hand.tap(&mut g, 104.0, 61.0);
    let prims = hand.wait(&mut g, 2);
    let (x, y) = find(&prims, "2").expect("the 2");
    hand.press(&mut g, x, y);
    hand.carry(&mut g, x, y - 200.0, 30);
    let prims = hand.wait(&mut g, 2);
    let (_, lifted) = find(&prims, "2").expect("the 2");
    hand.release(&mut g);
    assert!(lifted < y - 120.0, "the hand did not grip the 2");
    // `symbol` is the last button of the row: a press takes it, and
    // the hand's tag carries its `⊞` beside the menu's own — the hand
    // is over the menu, so both are menu texts.
    hand.tap(&mut g, 464.0, 61.0);
    let prims = hand.wait(&mut g, 2);
    assert_eq!(menu_count(&prims, "⊞"), 2, "{:?}", texts(&prims));
}

// r[verify evalworld.tool.twin]
#[test]
fn the_twin_tool_takes_a_second_ball() {
    let (mut g, mut hand) = fresh();
    let prims = hand.wait(&mut g, 90);
    let (x, y) = find(&prims, "2").expect("the 2 on the floor");
    take_tool(&mut g, &mut hand, "twin");
    hand.press(&mut g, x, y);
    hand.carry(&mut g, 700.0, 400.0, 30);
    hand.release(&mut g);
    (hand.x, hand.y) = (900.0, 100.0);
    let prims = hand.wait(&mut g, 90);
    assert_eq!(count(&prims, "2"), 2, "{:?}", texts(&prims));
}

// r[verify evalworld.tool.pick]
// r[verify evalworld.wall.draw]
#[test]
fn a_wall_is_straight_and_a_slide_follows_the_hand() {
    let (mut g, mut hand) = fresh();
    // The same bent drag with each tool.
    let bent = |g: &mut Game, hand: &mut Hand, x: f64| {
        (hand.x, hand.y) = (x, 200.0);
        hand.wait(g, 1);
        hand.press(g, x, 200.0);
        hand.carry(g, x + 100.0, 300.0, 15);
        hand.carry(g, x, 400.0, 15);
        hand.release(g);
    };
    take_tool(&mut g, &mut hand, "wall");
    bent(&mut g, &mut hand, 650.0);
    take_tool(&mut g, &mut hand, "slide");
    bent(&mut g, &mut hand, 800.0);
    (hand.x, hand.y) = (900.0, 100.0);
    hand.wait(&mut g, 30);
    let kept = last_save().expect("the game kept its Place");
    let walls: Vec<&str> = kept.lines().filter(|l| l.starts_with("wall ")).collect();
    assert_eq!(walls.len(), 2, "{kept}");
    assert_eq!(walls[0], "wall 650 200 650 400", "a wall is its two ends");
    assert!(walls[1].split(' ').count() > 9, "a slide keeps its corners: {}", walls[1]);
}

// r[verify evalworld.tool.ports]
// r[verify evalworld.thing.move]
#[test]
fn the_port_tools_place_an_in_and_an_out_and_move_moves_them() {
    let (mut g, mut hand) = fresh();
    take_tool(&mut g, &mut hand, "in-port");
    hand.tap(&mut g, 700.0, 300.0);
    hand.tap(&mut g, 800.0, 300.0);
    take_tool(&mut g, &mut hand, "out-port");
    hand.tap(&mut g, 900.0, 500.0);
    take_tool(&mut g, &mut hand, "move");
    hand.press(&mut g, 900.0, 500.0);
    hand.carry(&mut g, 880.0, 600.0, 20);
    hand.release(&mut g);
    (hand.x, hand.y) = (120.0, 200.0);
    hand.wait(&mut g, 30);
    let kept = last_save().expect("the game kept its Place");
    for line in ["at 700 300 in a ", "at 800 300 in b ", "at 880 600 out out"] {
        assert!(kept.lines().any(|l| l.starts_with(line)), "no {line:?} in:\n{kept}");
    }
}

// r[verify evalworld.phone.pad]
#[test]
fn the_phone_bar_opens_the_words_pad_and_a_word_spawns() {
    let mut g = page_with_place("eval-world", BENCH);
    set_view_w(390.0);
    let mut hand = Hand {
        x: 100.0,
        y: 200.0,
        down: false,
    };
    hand.wait(&mut g, 90);
    // `+` opens the words pad: the values, the ops, the tools — each
    // press the Enter a keyboard would type (`phone-kit`).
    hand.tap(&mut g, 122.0, 82.0);
    let prims = hand.wait(&mut g, 5);
    assert!(
        texts(&prims).iter().any(|(t, _, _)| t == "true"),
        "the words pad did not open: {:?}",
        texts(&prims)
    );
    // `5` is the sixth cell (row 0, col 5 of the pad grid).
    hand.tap(&mut g, 512.0, 160.0);
    let prims = hand.wait(&mut g, 60);
    assert!(
        texts(&prims).iter().all(|(t, _, _)| t != "true"),
        "the pad stayed open: {:?}",
        texts(&prims)
    );
    assert_eq!(count(&prims, "5"), 1, "the 5 never landed: {:?}", texts(&prims));
}

// r[verify evalworld.phone.reset]
#[test]
fn the_phone_bar_resets_the_place() {
    let mut g = page_with_place("eval-world", BENCH);
    set_view_w(390.0);
    let mut hand = Hand {
        x: 100.0,
        y: 200.0,
        down: false,
    };
    hand.wait(&mut g, 90);
    hand.tap(&mut g, 122.0, 82.0);
    hand.wait(&mut g, 5);
    hand.tap(&mut g, 512.0, 160.0);
    let prims = hand.wait(&mut g, 60);
    assert_eq!(count(&prims, "5"), 1, "setup: the 5 never landed");
    // `⟲` reloads the Place from the text it opened with; the reset's
    // save keeps that text, not the run's edits (`w.forget`).
    hand.tap(&mut g, 268.0, 82.0);
    let prims = hand.wait(&mut g, 90);
    assert_eq!(count(&prims, "5"), 0, "the spawned 5 survived the reset");
    assert_eq!(count(&prims, "2"), 1, "the bench balls did not come back");
    // The kept place holds the open text: a `ball … 5` line would mean
    // the run's edits were kept instead.
    let kept = last_save().expect("the game kept its Place");
    assert!(
        !kept.lines().any(|l| l.ends_with(" 5")),
        "the reset kept the run's edits:\n{kept}"
    );
    assert!(kept.contains("ball 250 500 2"), "the bench text is gone:\n{kept}");
}

/// The levels `tools/spacetime/from-place.js` compiles from Nina
/// expressions, played in the real sim: each one's take must put the
/// expression's value in its sink, as its planned trace says it will.
// r[verify spacetime.level.compile]
#[test]
fn compiled_levels_put_the_expression_value_in_the_sink() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/spacetime/corpus");
    // (file, the value the sink must show)
    for (file, want) in [
        ("evalworld-level-1.place", "21"),
        ("evalworld-level-2.place", "12"),
        ("evalworld-level-3.place", "5"),
    ] {
        let place = std::fs::read_to_string(corpus.join(file)).unwrap();
        let bar: usize = place.lines().find_map(|l| l.strip_prefix("bar ")).unwrap().trim().parse().unwrap();
        let sink = place.lines().find(|l| l.starts_with("at ") && l.contains(" out ")).unwrap();
        let mut at = sink.split_whitespace().skip(1).map(|n| n.parse::<f64>().unwrap());
        let (sx, sy) = (at.next().unwrap(), at.next().unwrap());
        let mut g = page_with_place("eval-world", &place);
        let hand = Hand { x: 40.0, y: 760.0, down: false };
        // one whole lap and a little more: the last carry ends at the sink
        let prims = hand.wait(&mut g, bar + 60);
        let seen = texts(&prims);
        assert!(
            seen.iter().any(|(t, x, y)| t == want && (x - sx).abs() < 3.0 && (y - sy).abs() < 6.0),
            "{file}: the sink at ({sx}, {sy}) does not show {want}: {seen:?}"
        );
    }
}

/// Hello world and the eval-world page's own checks, compiled into one
/// Place (`compilePark`), played in the real sim: every row's sink must
/// show what its check wants. With `EVALWORLD_SHOT_DIR` set, the frame's
/// draw list is written there as JSON, camera and all, to be drawn.
// r[verify spacetime.level.park]
#[test]
fn the_compiled_park_passes_every_check_in_the_world() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/spacetime/corpus");
    let place = std::fs::read_to_string(corpus.join("evalworld-park.place")).unwrap();
    let levels: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(corpus.join("evalworld-park.levels.json")).unwrap()).unwrap();
    let bar: usize = place.lines().find_map(|l| l.strip_prefix("bar ")).unwrap().trim().parse().unwrap();
    let hand = Hand { x: 40.0, y: 760.0, down: false };
    // The camera only frames the park: without it the world draws in its
    // own coordinates, so each sink can be found where the Place puts it.
    let plain: String = place.lines().filter(|l| !l.starts_with("cam ")).collect::<Vec<_>>().join("\n");
    let mut g = page_with_place("eval-world", &plain);
    let seen = texts(&hand.wait(&mut g, bar + 60));
    let rows = levels["levels"].as_array().unwrap();
    assert_eq!(rows.len(), 4, "hello world and three checks of the page");
    for row in rows {
        // `face` is what the sink draws: a text in quotes, a bit as 1 or 0
        let want = row["face"].as_str().unwrap();
        let (sx, sy) = (row["sink"][0].as_f64().unwrap(), row["sink"][1].as_f64().unwrap());
        assert!(
            seen.iter().any(|(t, x, y)| t == want && (x - sx).abs() < 3.0 && (y - sy).abs() < 6.0),
            "{}: the sink at ({sx}, {sy}) does not show {want}: {seen:?}",
            row["line"]
        );
    }
    if let Some(dir) = std::env::var_os("EVALWORLD_SHOT_DIR") {
        let dir = Path::new(&dir);
        std::fs::create_dir_all(dir).unwrap();
        let mut g = page_with_place("eval-world", &place);
        for (name, frames) in [("park-mid", bar / 2), ("park-done", bar / 2 + 60)] {
            let prims = hand.wait(&mut g, frames);
            std::fs::write(dir.join(format!("{name}.json")), serde_json::to_string(&prims).unwrap()).unwrap();
        }
    }
}

#[test]
#[ignore]
fn debug_trace_a_compiled_level() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/spacetime/corpus");
    let file = std::env::var("LEVEL").unwrap_or("evalworld-level-1.place".into());
    let place = std::fs::read_to_string(corpus.join(&file)).unwrap();
    let mut g = page_with_place("eval-world", &place);
    let hand = Hand { x: 40.0, y: 760.0, down: false };
    let steps: usize = std::env::var("STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
    for step in 0..steps {
        let prims = hand.wait(&mut g, 25);
        let t: Vec<_> = texts(&prims).into_iter().filter(|(s, _, y)| *y > 100.0 && !s.starts_with("in ") && !s.starts_with("out ")).map(|(s, x, y)| format!("{s}@{x:.0},{y:.0}")).collect();
        eprintln!("f{:4}: {}", (step + 1) * 25, t.join("  "));
    }
}
