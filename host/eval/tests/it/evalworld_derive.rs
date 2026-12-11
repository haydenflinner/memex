//! `code` (`derive-kit`): the inverse of `chip-kit`'s lowering. The
//! wired graph of the Place on the stage reads back into `fn` text:
//! `in` things are parameters, each machine or block a call bound by
//! the carries that fed its ports, `out` things the results, kept
//! under `code:NAME`. A Place that is no function — an unwired port,
//! a carry on nothing — ends the ask with the reason on the status
//! line instead.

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

/// Every page of the book by stem: evalworld first, then games and
/// lessons — the same map `page()` splices includes through.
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

/// A page of the book, its includes spliced from the book.
fn page(name: &str) -> Game {
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    let by_stem = book();
    let own = std::fs::read_to_string(web.join(format!("evalworld/{name}.lina"))).unwrap();
    let src = literate_eval::splice_includes(&own, |n| by_stem.get(&n.to_lowercase()).cloned())
        .unwrap();
    let mut g = Game::compile(&src).unwrap();
    // The harness does not persist `game::save` into the env the way
    // a host does — mirror it back so `game::load` sees what was kept.
    g.set_env(GameEnv::default());
    SAVES.with(|s| s.borrow_mut().clear());
    g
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

/// The hand: where the mouse is and whether its button is down. These
/// tests only type with it; the takes' own hands do the carrying.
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

/// Whether a point is in the menu at the top left of the stage: the
/// two rows of tool icons and the pedals under them.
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

/// What the status line is saying, if anything: `said` draws at
/// (640, 110), screen-fixed under the title.
fn said(prims: &[DrawPrim]) -> Vec<String> {
    texts(prims)
        .into_iter()
        .filter(|(_, x, y)| (*x - 640.0).abs() < 4.0 && (*y - 110.0).abs() < 6.0)
        .map(|(t, _, _)| t)
        .collect()
}

// r[verify evalworld.place.code]
#[test]
fn code_reads_a_chip_place_back_to_a_fn() {
    let mut g = page("chips");
    let hand = idle_hand();
    hand.wait(&mut g, 5);
    hand.type_line(&mut g, "open chip:half_adder");
    hand.wait(&mut g, 30);
    assert_eq!(
        saved("on-stage").as_deref(),
        Some("chip:half_adder"),
        "the chip Place is not on the stage"
    );
    hand.type_line(&mut g, "code half_back");
    let prims = hand.wait(&mut g, 10);
    let code = saved("code:half_back").expect("no code:half_back was kept");
    eprintln!("code:half_back is:\n{code}");
    // a and b are the params, xor and and the calls in a valid order,
    // the two `out`s the results.
    for line in [
        "fn half_back(a: int, b: int) -> (int, int) {",
        "let t0 = xor(a, b)",
        "let t1 = and(a, b)",
        "(t0, t1)",
    ] {
        assert!(code.contains(line), "no {line:?} in:\n{code}");
    }
    // The status line says where the code was kept.
    assert!(
        said(&prims).iter().any(|t| t.contains("code:half_back")),
        "the status line never named the slot: {:?}",
        said(&prims)
    );
}

// r[verify evalworld.place.code]
#[test]
fn derived_code_answers_the_same_truth_table() {
    let mut g = page("chips");
    let hand = idle_hand();
    hand.wait(&mut g, 5);
    hand.type_line(&mut g, "open chip:half_adder");
    hand.wait(&mut g, 30);
    hand.type_line(&mut g, "code half_back");
    hand.wait(&mut g, 10);
    let code = saved("code:half_back").expect("no code:half_back was kept");
    // Compile it beside the library the calls come from: the derived
    // `half_back` must answer `half_adder`'s truth table.
    let n2t = book().get("n2t-lib").expect("no n2t-lib in the book").clone();
    let mut src = n2t;
    src.push_str(&code);
    src.push('\n');
    for a in [0, 1] {
        for b in [0, 1] {
            src.push_str(&format!(
                "check half_back({a}, {b}) == half_adder({a}, {b})\n"
            ));
        }
    }
    let report = literate_eval::run_source(&src);
    assert!(
        report.ok(),
        "the derived fn does not answer the truth table:\n{}",
        report.summary()
    );
    assert_eq!(report.check_count(), 4);
}

// r[verify evalworld.place.code]
#[test]
fn an_unwired_port_says_so() {
    // `and` with only its `a` port wired: the carry feeds it `a`, but
    // `b` and `out sum` have no wires.
    const BAD: &str = "bar 300
at 520 420 and
at 200 240 in a 2
at 800 500 out sum
take 300 play
way 0 200 240
way 50 460 403
way 55 460 403
carry 0 55 source:0 200 240 machine:0 520 420";
    let mut g = page_with_saves("chips", &[("bad", BAD), ("on-stage", "bad")]);
    let hand = idle_hand();
    hand.wait(&mut g, 5);
    hand.type_line(&mut g, "code broken");
    let prims = hand.wait(&mut g, 10);
    assert!(
        saved("code:broken").is_none(),
        "a broken Place still kept code: {:?}",
        saved("code:broken")
    );
    assert!(
        said(&prims).iter().any(|t| t.contains("no wire")),
        "the status line never named the unwired port: {:?}",
        said(&prims)
    );
    // The stage is still `bad` (the title line under the stage names
    // it): the failed ask went nowhere.
    assert!(
        texts(&prims).iter().any(|(t, x, y)| {
            (*x - 640.0).abs() < 4.0 && (*y - 68.0).abs() < 6.0 && t.contains("bad")
        }),
        "the title line no longer names the bad Place: {:?}",
        texts(&prims)
    );
}

// r[verify evalworld.place.code]
#[test]
fn a_transistor_place_names_why_it_is_no_function() {
    // `chip:nand` is the transistor machine: its carries ride to
    // gates and lists, not to machine ports, so `code` must say why
    // rather than crash or emit nonsense.
    let mut g = page("chips");
    let hand = idle_hand();
    hand.wait(&mut g, 5);
    hand.type_line(&mut g, "open chip:nand");
    hand.wait(&mut g, 30);
    assert_eq!(saved("on-stage").as_deref(), Some("chip:nand"));
    hand.type_line(&mut g, "code");
    let prims = hand.wait(&mut g, 10);
    assert!(saved("code:chip_nand").is_none());
    // The reason names the wire the subset cannot read — nand's
    // control-bit drops land in free space by design.
    let msgs = said(&prims);
    eprintln!("a transistor Place says: {msgs:?}");
    assert!(
        msgs.iter().any(|t| t.contains("carry")),
        "the status line never said why: {msgs:?}"
    );
    assert_eq!(saved("on-stage").as_deref(), Some("chip:nand"));
}
