//! `dff`, `register` and `ram8` are clocked chips: operators with a
//! `clk` in-port as their last and a word of memory between ticks
//! (`eval-kit`'s `seq_ops`). A `1` ball on `clk` is the edge — the
//! machine answers the word it held, then the rule commits the data
//! ports; a `0` is the low half of a pulse and only empties `clk`.
//! Their `chip:` Places are `cwrap`s — the `in` things, the machine,
//! the `out`, and a take that works one tick a bar.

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

/// A page of the book, its includes spliced the way `evalworld_chip`
/// splices them.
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

/// One press-drag-release with the pointer: a `MouseDown` at `from`,
/// a slow drag to `to` by an L (over to `to`'s row, then straight
/// across — a carried ball touches what the drag crosses, so the row
/// it comes in on picks the port), a `MouseUp` there, then a beat to
/// settle.
fn carry(hand: &mut Hand, g: &mut Game, from: (f64, f64), to: (f64, f64)) {
    hand.x = from.0;
    hand.y = from.1;
    hand.frame(
        g,
        vec![Ev::MouseDown {
            x: from.0,
            y: from.1,
            button: "left".into(),
            player: 0,
        }],
    );
    hand.wait(g, 3);
    for (fx, fy, tx, ty) in [(from.0, from.1, from.0, to.1), (from.0, to.1, to.0, to.1)] {
        let steps = 20;
        for i in 1..=steps {
            hand.x = fx + (tx - fx) * i as f64 / steps as f64;
            hand.y = fy + (ty - fy) * i as f64 / steps as f64;
            hand.wait(g, 1);
        }
    }
    // Hold still so the gripped ball settles onto the drop point:
    // which port takes it is decided by where it is when it touches.
    hand.wait(g, 15);
    hand.frame(
        g,
        vec![Ev::MouseUp {
            x: to.0,
            y: to.1,
            button: "left".into(),
            player: 0,
        }],
    );
    hand.wait(g, 6);
}

/// Whether a point is in the menu at the top left of the stage.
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

/// Pump the world until some text is `want`, or `frames` pass.
fn wait_for_text(g: &mut Game, hand: &Hand, want: &str, frames: usize) -> bool {
    for _ in 0..frames {
        let prims = hand.wait(g, 1);
        if texts(&prims).iter().any(|(t, _, _)| t == want) {
            return true;
        }
    }
    false
}

// r[verify evalworld.chips.seq]
#[test]
fn clocked_chips_keep_wrap_places() {
    let mut g = page("chips");
    let hand = idle_hand();
    hand.wait(&mut g, 5);
    for (slot, ins) in [
        ("chip:dff", "at 150 610 in d 1\nat 150 470 in clk 1"),
        ("chip:register", "at 150 610 in in 1\nat 150 470 in load 1\nat 150 330 in clk 1"),
        ("chip:ram8", "at 150 610 in in 1\nat 150 470 in load 1\nat 150 330 in addr 1\nat 150 190 in clk 1"),
    ] {
        let text = saved(slot).unwrap_or_else(|| panic!("the page kept no {slot}"));
        assert!(text.contains(ins), "no `{ins}` in:\n{text}");
        assert!(text.contains("take "), "no take in:\n{text}");
        let name = slot.strip_prefix("chip:").unwrap();
        assert!(
            text.contains(&format!("at 430 610 {name}")),
            "no `{name}` machine in:\n{text}"
        );
        assert!(text.contains("out q"), "no out q in:\n{text}");
    }
}

// r[verify evalworld.chips.seq]
#[test]
fn chip_dff_answers_one_tick_late() {
    let mut g = page("chips");
    let hand = idle_hand();
    hand.wait(&mut g, 5);
    hand.type_line(&mut g, "open chip:dff");
    // One tick a bar: the first answer is the cold 0 the dff held, and
    // the sink keeps it — the later 1s wait on the full `out`. The
    // machine shows the 1 it latched as its held word.
    assert_eq!(
        wait_for(&mut g, &hand, (700.0, 612.0), "0", 4000).as_deref(),
        Some("0"),
        "the out never showed the dff's first answer"
    );
    assert!(
        wait_for_text(&mut g, &hand, "[1]", 2000),
        "the dff never showed the 1 it held"
    );
}

// r[verify evalworld.chips.seq]
#[test]
fn chip_register_and_ram8_hold_their_words() {
    let mut g = page("chips");
    let hand = idle_hand();
    hand.wait(&mut g, 5);
    // `in in 1`, `in load 1`: the first edge answers the cold 0 and
    // latches the 1; the sink keeps the 0 and the register shows [1].
    hand.type_line(&mut g, "open chip:register");
    assert_eq!(
        wait_for(&mut g, &hand, (700.0, 612.0), "0", 4000).as_deref(),
        Some("0"),
        "the register never answered"
    );
    assert!(
        wait_for_text(&mut g, &hand, "[1]", 2000),
        "the register never showed its held 1"
    );
    // `in in 1`, `in load 1`, `in addr 1`: the edge answers the cold 0
    // and writes the 1 at address 1 of the eight.
    hand.type_line(&mut g, "open chip:ram8");
    assert_eq!(
        wait_for(&mut g, &hand, (700.0, 612.0), "0", 4000).as_deref(),
        Some("0"),
        "the ram8 never answered"
    );
    assert!(
        wait_for_text(&mut g, &hand, "[0 1 0 0 0 0 0 0]", 2000),
        "the ram8 never showed the 1 written at address 1"
    );
}

// r[verify evalworld.chips.seq]
#[test]
fn a_low_clk_is_no_edge_the_high_half_ticks() {
    // Three sources work one dff: `d` = 7, then a `0` on `clk` — the
    // low half of the pulse, which only empties the port — then the
    // `1`, whose edge answers the held word and latches `d`. The
    // pointer (hand 0) does the carries: press a source, drag the
    // ball across the port's end of the box, let go.
    let place = "bar 480
at 300 540 in d 7
at 300 400 in lo 0
at 300 260 in hi 1
at 520 420 dff
at 780 420 out q";
    let mut g = page_with_saves("chips", &[("pulse", place), ("on-stage", "pulse")]);
    let mut hand = idle_hand();
    hand.wait(&mut g, 5);
    let d_port = (470.0, 400.0);
    let clk_port = (470.0, 440.0);
    // `d` = 7 into the d port.
    carry(&mut hand, &mut g, (300.0, 540.0), d_port);
    // The low half of the pulse on `clk`: empties the port, no tick.
    carry(&mut hand, &mut g, (300.0, 400.0), clk_port);
    // The edge: the dff answers the cold 0 and latches the 7.
    carry(&mut hand, &mut g, (300.0, 260.0), clk_port);
    let prims = hand.wait(&mut g, 10);
    assert!(
        texts(&prims).iter().any(|(t, _, _)| t == "[7]"),
        "the dff held no 7 after the edge"
    );
    // Pull the answer it queued and drop it over the sink.
    carry(&mut hand, &mut g, (580.0, 417.0), (780.0, 350.0));
    assert_eq!(
        wait_for(&mut g, &hand, (780.0, 422.0), "0", 600).as_deref(),
        Some("0"),
        "the first tick never answered 0"
    );
    // One more pulse answers the latched 7 a tick late: drop the
    // second answer by the full sink and a `7` rolls loose.
    carry(&mut hand, &mut g, (300.0, 540.0), d_port);
    carry(&mut hand, &mut g, (300.0, 400.0), clk_port);
    carry(&mut hand, &mut g, (300.0, 260.0), clk_port);
    carry(&mut hand, &mut g, (580.0, 417.0), (780.0, 300.0));
    assert!(
        wait_for_text(&mut g, &hand, "[7]", 400),
        "the dff lost its 7 between ticks"
    );
    let sevens = texts(&hand.wait(&mut g, 1))
        .iter()
        .filter(|(t, _, _)| t == "7")
        .count();
    assert!(sevens >= 2, "the second tick answered no 7");
}

// r[verify evalworld.chips.seq]
#[test]
fn typed_names_spawn_the_clocked_chips() {
    let mut g = page("chips");
    let hand = idle_hand();
    hand.wait(&mut g, 5);
    for name in ["dff", "register", "ram8"] {
        hand.type_line(&mut g, name);
        // A spawned machine draws its operator name large; the clocked
        // ops are on the page's `chips_ops`, so `dff` is a machine,
        // not a word left floating.
        let mut spawned = false;
        for _ in 0..60 {
            let prims = hand.wait(&mut g, 1);
            spawned = prims.iter().any(|p| matches!(
                p,
                DrawPrim::Text { text, size, .. } if text == name && *size > 15.0
            ));
            if spawned {
                break;
            }
        }
        assert!(spawned, "typing `{name}` made no machine");
    }
}
