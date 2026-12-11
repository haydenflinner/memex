//! `open PAGE:FN` (`reflect-kit`): a function of another page is
//! read (`host::read`), its `graph!` reflected out of `host::eval`,
//! lowered to a Place the way `chip-kit` lowers a chip, kept under
//! `PAGE:FN`, and opened — callees of the foreign page become
//! `chip:NAME` blocks, the same shape a local chip's Place takes.
//! An unknown function or a page that is not readable says so on
//! the status line instead.

use literate_eval::game::{Ev, Game, GameEnv, HostState, Input, ReadReply, Key};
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
    SAVES.with(|s| s.borrow_mut().clear());
    // The harness does not persist `game::save` into the env the way
    // a host does — mirror it back so `game::load` sees what was kept.
    let mut env = GameEnv::default();
    env.saves.clear();
    g.set_env(env);
    g
}

/// The whole book as delivered `host::read` replies: `open chips:X`
/// reads `chips`, and its eval asks for the `use` pages inside it.
fn reads_of(by_stem: &HashMap<String, String>) -> Vec<ReadReply> {
    by_stem
        .iter()
        .map(|(name, src)| ReadReply {
            name: name.clone(),
            src: src.clone(),
            found: true,
        })
        .collect()
}

/// The hand: where the mouse is, whether its button is down, and the
/// `host::read` replies this frame's input carries.
struct Hand {
    x: f64,
    y: f64,
    down: bool,
    reads: Vec<ReadReply>,
}

impl Hand {
    fn input(&self) -> Input {
        Input {
            mouse_x: self.x,
            mouse_y: self.y,
            mouse_down: self.down,
            dt: DT,
            host: HostState {
                reads: self.reads.clone(),
                ..Default::default()
            },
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
    fn type_line(&self, g: &mut Game, text: &str) {
        let mut keys: Vec<Key> = text.chars().map(|c| Key::from_dom(&c.to_string())).collect();
        keys.push(Key::Enter);
        for key in keys {
            self.frame(g, vec![Ev::KeyDown { key, player: 0 }]);
        }
    }
}

fn idle_hand(reads: Vec<ReadReply>) -> Hand {
    Hand {
        x: 900.0,
        y: 100.0,
        down: false,
        reads,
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

fn count(prims: &[DrawPrim], label: &str) -> usize {
    texts(prims).iter().filter(|(t, _, _)| t == label).count()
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

/// A page of two functions in the lowerable subset: `half`'s body is
/// a tuple, `whole` calls it and picks a part.
const ALGOS: &str = "fn half(a: int, b: int) -> (int, int) { (a, b) }\n\
                     fn whole(a: int, b: int) -> int { half(a, b).1 }\n";

fn reply(name: &str, src: &str) -> ReadReply {
    ReadReply {
        name: name.into(),
        src: src.into(),
        found: true,
    }
}

// r[verify evalworld.reflect.page]
#[test]
fn open_page_fn_lowers_the_graph_to_a_place() {
    let mut g = page("eval-world");
    let hand = idle_hand(vec![reply("algos", ALGOS)]);
    hand.wait(&mut g, 5);
    hand.type_line(&mut g, "open algos:whole");
    let prims = hand.wait(&mut g, 30);
    // The Place the graph lowered to is kept under the typed name and
    // is the one on the stage.
    assert_eq!(
        saved("on-stage").as_deref(),
        Some("algos:whole"),
        "the reflected Place is not on the stage"
    );
    let place = saved("algos:whole").expect("no algos:whole was kept");
    eprintln!("algos:whole is:\n{place}");
    // `in`s left, a block for the call to `half`, the `out` right,
    // and the take that works the wires.
    for line in ["in a", "in b", "chip:half", "out out", "take ", "carry "] {
        assert!(place.contains(line), "no {line:?} in:\n{place}");
    }
    // Its callee's Place is kept the way a local chip's is.
    let half = saved("chip:half").expect("no chip:half was kept");
    for line in ["in a", "in b", "out 0", "out 1", "take ", "carry "] {
        assert!(half.contains(line), "no {line:?} in:\n{half}");
    }
    // And on the stage the call is one block named for its Place.
    assert_eq!(
        count(&prims, "chip:half"),
        1,
        "the block did not draw: {:?}",
        texts(&prims)
    );
}

// r[verify evalworld.reflect.page]
#[test]
fn open_chips_fn_nests_the_chip_places() {
    let mut g = page("eval-world");
    let hand = idle_hand(reads_of(&book()));
    hand.wait(&mut g, 5);
    hand.type_line(&mut g, "open chips:half_adder");
    let prims = hand.wait(&mut g, 60);
    assert_eq!(
        saved("on-stage").as_deref(),
        Some("chips:half_adder"),
        "the reflected Place is not on the stage: {:?}",
        said(&prims)
    );
    let place = saved("chips:half_adder").expect("no chips:half_adder was kept");
    eprintln!("chips:half_adder is:\n{place}");
    // half_adder = (xor(a, b), and(a, b)): a block per call, two outs.
    for line in ["chip:xor", "chip:and", "out 0", "out 1", "take ", "carry "] {
        assert!(place.contains(line), "no {line:?} in:\n{place}");
    }
    // The leaf's Place is the transistor machine, like the chips
    // page's own `chip:nand`.
    let nand = saved("chip:nand").expect("no chip:nand was kept");
    for line in ["gate", "list", "lava", "take "] {
        assert!(nand.contains(line), "no {line:?} in:\n{nand}");
    }
    assert_eq!(count(&prims, "chip:xor"), 1, "the xor block did not draw");
    assert_eq!(count(&prims, "chip:and"), 1, "the and block did not draw");
}

// r[verify evalworld.reflect.page]
#[test]
fn an_unknown_fn_says_so() {
    let mut g = page("eval-world");
    let hand = idle_hand(vec![reply("algos", ALGOS)]);
    hand.wait(&mut g, 5);
    hand.type_line(&mut g, "open algos:nosuch");
    let prims = hand.wait(&mut g, 30);
    assert!(
        said(&prims).iter().any(|t| t.contains("nosuch")),
        "the status line never named the unknown fn: {:?}",
        said(&prims)
    );
    // And the stage is still `place`, not an empty slot.
    assert_ne!(saved("on-stage").as_deref(), Some("algos:nosuch"));
}

// r[verify evalworld.reflect.page]
#[test]
fn a_missing_page_says_so() {
    let mut g = page("eval-world");
    let hand = idle_hand(vec![ReadReply {
        name: "nopage".into(),
        src: String::new(),
        found: false,
    }]);
    hand.wait(&mut g, 5);
    hand.type_line(&mut g, "open nopage:f");
    let prims = hand.wait(&mut g, 30);
    assert!(
        said(&prims).iter().any(|t| t.contains("nopage")),
        "the status line never named the missing page: {:?}",
        said(&prims)
    );
    assert_ne!(saved("on-stage").as_deref(), Some("nopage:f"));
}

// r[verify evalworld.reflect.page]
#[test]
fn a_cold_page_fn_typed_as_a_thing_spawns_its_block() {
    let mut g = page("eval-world");
    let hand = idle_hand(vec![reply("algos", ALGOS)]);
    hand.wait(&mut g, 5);
    // Not `open`: the name of a foreign function typed as a thing
    // asks for the same reflection, then spawns its block on the
    // stage instead of navigating to it.
    hand.type_line(&mut g, "algos:whole");
    let prims = hand.wait(&mut g, 30);
    assert!(
        saved("algos:whole").is_some(),
        "no algos:whole was kept: {:?}",
        said(&prims)
    );
    assert_ne!(
        saved("on-stage").as_deref(),
        Some("algos:whole"),
        "the stage opened the Place instead of spawning its block"
    );
    assert_eq!(
        count(&prims, "algos:whole"),
        1,
        "the block did not draw: {:?}",
        texts(&prims)
    );
}
