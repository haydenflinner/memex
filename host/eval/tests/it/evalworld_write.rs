//! The write tool (`web/evalworld/write-kit.mimas`): letters drawn
//! with the pen are heard as words after a pause, and each word is
//! made the way the same typed line would be. These tests draw the
//! strokes headless and read what the world drew in answer.

use literate_eval::game::{Ev, Game, GameEnv, Input, Key};
use literate_eval::DrawPrim;
use literate_eval::GameOut;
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
    /// The text the game under test kept in each save slot.
    static SAVES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

fn saved(slot: &str) -> Option<String> {
    SAVES.with(|s| s.borrow().get(slot).cloned())
}

/// The book's pages by stem, for `use` splicing.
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

/// A page of the book, includes spliced.
fn page(name: &str) -> Game {
    let by_stem = book();
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    let own = std::fs::read_to_string(web.join(format!("evalworld/{name}.lina"))).unwrap();
    let src = literate_eval::splice_includes(&own, |n| by_stem.get(&n.to_lowercase()).cloned())
        .unwrap();
    Game::compile(&src).unwrap()
}

/// The kit alone as a page: its `check` lines run.
fn kit_source(name: &str) -> String {
    let by_stem = book();
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    let own = std::fs::read_to_string(web.join(format!("evalworld/{name}.lina"))).unwrap();
    literate_eval::splice_includes(&own, |n| by_stem.get(&n.to_lowercase()).cloned()).unwrap()
}

/// A page started with `save` cards held.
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
    /// One drag through the points, a stroke of the pen.
    fn stroke(&mut self, g: &mut Game, pts: &[(f64, f64)]) {
        self.press(g, pts[0].0, pts[0].1);
        for w in pts.windows(2) {
            let (x, y) = w[1];
            self.carry(g, x, y, 4);
        }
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

/// Whether a point is in the menu or pedal chrome.
fn in_menu(x: f64, y: f64) -> bool {
    (80.0..620.0).contains(&x) && y < 170.0
}

/// The texts of the world: everything drawn but the menu.
fn texts(prims: &[DrawPrim]) -> Vec<(String, f64, f64)> {
    all_texts(prims).into_iter().filter(|(_, x, y)| !in_menu(*x, *y)).collect()
}

/// Where the first text `label` is drawn (a ball shows its value 7 px
/// below its center).
fn find(prims: &[DrawPrim], label: &str) -> Option<(f64, f64)> {
    texts(prims)
        .into_iter()
        .find(|(t, _, _)| t == label)
        .map(|(_, x, y)| (x, y - 7.0))
}

/// An empty stage, with the write tool in hand: no `place` card to
/// open, so the world starts empty.
fn write_stage() -> (Game, Hand) {
    let mut g = page_with_saves("eval-world", &[("place", "")]);
    let mut hand = Hand {
        x: 100.0,
        y: 500.0,
        down: false,
    };
    hand.wait(&mut g, 2);
    hand.type_line(&mut g, "write");
    hand.wait(&mut g, 2);
    (g, hand)
}

/// The kit's own `check` lines all pass: the cloud match, the
/// stroke-to-letter split, the hull, the autocorrect.
// r[verify evalworld.tool.write]
#[test]
fn write_kit_checks_pass() {
    let rep = literate_eval::run_source(&kit_source("write-kit"));
    for r in rep.results.iter().filter(|r| !r.ok) {
        eprintln!("FAIL line {}: {} — {}", r.check.line, r.check.name, r.message);
    }
    assert!(rep.ok(), "write-kit checks: {}", rep.summary());
}

/// Diagnostic: every template cloud should pick its own name.
#[test]
fn templates_recognize_themselves() {
    const NAMES: &[&str] = &[
        "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r",
        "s", "t", "u", "v", "w", "x", "y", "z", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9",
        "#", "+", "-", "=", "\"",
    ];
    let mut src = kit_source("write-kit");
    src.push_str("\nlet T = glyph_clouds(base_glyphs());\nlet G = base_glyphs();\n");
    for (i, name) in NAMES.iter().enumerate() {
        let digit = name.len() == 1 && name.chars().next().unwrap().is_ascii_digit();
        let lit = if *name == "\"" { "\\\"" } else { name };
        src.push_str(&format!(
            "check cloud_pick(cloud_of(G[{i}].strokes), T, {digit}) == \"{lit}\"\n"
        ));
    }
    let rep = literate_eval::run_source(&src);
    for r in rep.results.iter().filter(|r| !r.ok) {
        eprintln!("FAIL {}", r.message);
    }
    assert!(rep.ok(), "self-recognition: {}", rep.summary());
}

/// Diagnostic: what the drawn strokes of the gate test are read as.
#[test]
fn drawn_letters_read() {
    let mut src = kit_source("write-kit");
    src.push_str(
        r#"
let T = glyph_clouds([wr_down(g) for g in base_glyphs()]);
let g1 = cloud_of([[[400.0, 370.0], [388.0, 378.0], [384.0, 390.0], [388.0, 402.0], [400.0, 406.0], [412.0, 402.0], [416.0, 390.0], [412.0, 378.0], [400.0, 370.0]], [[416.0, 372.0], [416.0, 420.0], [410.0, 430.0], [400.0, 432.0], [392.0, 428.0]]]);
let a1 = cloud_of([[[460.0, 374.0], [448.0, 382.0], [444.0, 394.0], [448.0, 402.0], [460.0, 406.0], [472.0, 402.0], [476.0, 394.0], [472.0, 382.0], [460.0, 374.0]], [[476.0, 380.0], [476.0, 410.0]]]);
let t1 = cloud_of([[[512.0, 344.0], [512.0, 392.0], [516.0, 398.0], [524.0, 399.0]], [[500.0, 362.0], [526.0, 362.0]]]);
let e1 = cloud_of([[[584.0, 378.0], [560.0, 378.0], [558.0, 370.0], [562.0, 362.0], [572.0, 358.0], [581.0, 362.0], [585.0, 371.0], [583.0, 380.0], [575.0, 387.0], [563.0, 392.0], [556.0, 396.0], [560.0, 400.0], [574.0, 400.0], [582.0, 395.0]]]);
check cloud_pick(g1, T, false) == "g"
check cloud_pick(a1, T, false) == "a"
check cloud_pick(t1, T, false) == "t"
check cloud_pick(e1, T, false) == "e"
"#,
    );
    let rep = literate_eval::run_source(&src);
    for r in rep.results.iter().filter(|r| !r.ok) {
        eprintln!("FAIL line {}: {} — {}", r.check.line, r.check.name, r.message);
    }
    eprintln!("summary: {}", rep.summary());
}

/// Draw `+` (two strokes) with the write tool: a pause later the
/// world has a `+` machine where the letter was.
// r[verify evalworld.tool.write]
#[test]
fn drawn_plus_makes_a_machine() {
    let (mut g, mut hand) = write_stage();
    // The cross bars of a `+`, 30 px tall.
    hand.stroke(&mut g, &[(584.0, 396.0), (616.0, 396.0)]);
    hand.stroke(&mut g, &[(600.0, 412.0), (600.0, 380.0)]);
    hand.wait(&mut g, 80);
    hand.wait(&mut g, 2);
    // A `+` machine: the Place keeps it as an `at` line.
    let place = saved("place").unwrap_or_default();
    assert!(
        place.contains("+"),
        "a + machine on the stage; place:\n{place}"
    );
    assert!(
        !place.contains("wall"),
        "the strokes made no wall; place:\n{place}"
    );
}

/// `#7` in one word is the number 7, not a hash glyph and a letter.
// r[verify evalworld.tool.write]
#[test]
fn drawn_hash_seven_makes_a_seven() {
    let (mut g, mut hand) = write_stage();
    // A `#`: two verticals, two horizontals, ~40 px tall.
    hand.stroke(&mut g, &[(410.0, 380.0), (410.0, 420.0)]);
    hand.stroke(&mut g, &[(424.0, 380.0), (424.0, 420.0)]);
    hand.stroke(&mut g, &[(400.0, 390.0), (432.0, 390.0)]);
    hand.stroke(&mut g, &[(402.0, 410.0), (430.0, 410.0)]);
    // A `7` beside it, inside the letter gap.
    hand.stroke(&mut g, &[(460.0, 380.0), (490.0, 380.0), (470.0, 420.0)]);
    let prims = {
        hand.wait(&mut g, 80);
        hand.wait(&mut g, 2)
    };
    // The ball falls once made; that it exists is the point.
    assert!(
        find(&prims, "7").is_some(),
        "a 7 ball; texts {:?}",
        texts(&prims)
    );
}

/// Four letters close together are one word: `gate` is a gate. The
/// same word typed would be made by `spawn_typed` — this is that
/// path, fed by the pen.
// r[verify evalworld.tool.write]
#[test]
fn drawn_gate_makes_a_gate() {
    let (mut g, mut hand) = write_stage();
    // g: a circle and a descending hook.
    hand.stroke(
        &mut g,
        &[
            (400.0, 370.0),
            (388.0, 378.0),
            (384.0, 390.0),
            (388.0, 402.0),
            (400.0, 406.0),
            (412.0, 402.0),
            (416.0, 390.0),
            (412.0, 378.0),
            (400.0, 370.0),
        ],
    );
    hand.stroke(
        &mut g,
        &[
            (416.0, 372.0),
            (416.0, 420.0),
            (410.0, 430.0),
            (400.0, 432.0),
            (392.0, 428.0),
        ],
    );
    // a: a circle and a right stem.
    hand.stroke(
        &mut g,
        &[
            (460.0, 374.0),
            (448.0, 382.0),
            (444.0, 394.0),
            (448.0, 402.0),
            (460.0, 406.0),
            (472.0, 402.0),
            (476.0, 394.0),
            (472.0, 382.0),
            (460.0, 374.0),
        ],
    );
    hand.stroke(&mut g, &[(476.0, 380.0), (476.0, 410.0)]);
    // t: a stem with a foot, and a cross bar.
    hand.stroke(&mut g, &[(512.0, 344.0), (512.0, 392.0), (516.0, 398.0), (524.0, 399.0)]);
    hand.stroke(&mut g, &[(500.0, 362.0), (526.0, 362.0)]);
    // e: the eye, the loop, the tail.
    hand.stroke(
        &mut g,
        &[
            (584.0, 378.0),
            (560.0, 378.0),
            (558.0, 370.0),
            (562.0, 362.0),
            (572.0, 358.0),
            (581.0, 362.0),
            (585.0, 371.0),
            (583.0, 380.0),
            (575.0, 387.0),
            (563.0, 392.0),
            (556.0, 396.0),
            (560.0, 400.0),
            (574.0, 400.0),
            (582.0, 395.0),
        ],
    );
    hand.wait(&mut g, 80);
    let prims = hand.wait(&mut g, 2);
    let place = saved("place").unwrap_or_default();
    assert!(
        place.contains("gate"),
        "a gate on the stage; place:\n{place}\ntexts: {:?}",
        texts(&prims)
    );
    assert!(!place.contains("wall"), "the strokes made no wall; place:\n{place}");
}

/// A closed triangle is a prism, whatever letter it matched.
// r[verify evalworld.tool.write]
#[test]
fn drawn_triangle_makes_a_prism() {
    let (mut g, mut hand) = write_stage();
    hand.stroke(&mut g, &[(500.0, 450.0), (560.0, 450.0), (530.0, 390.0), (500.0, 450.0)]);
    let prims = {
        hand.wait(&mut g, 80);
        hand.wait(&mut g, 2)
    };
    let place = saved("place").unwrap_or_default();
    assert!(place.contains("prism"), "a prism on the stage; place:\n{place}");
    // The prism's `?` face near where the triangle was drawn.
    let pos = find(&prims, "?").unwrap_or_else(|| panic!("no prism face; texts {:?}", texts(&prims)));
    assert!((pos.0 - 530.0).abs() < 40.0 && (pos.1 - 420.0).abs() < 40.0);
}

/// `learn star` keeps the waiting strokes in the `write` save card,
/// and drawing the same shape later makes the `star` ball.
// r[verify evalworld.tool.write]
#[test]
fn learn_teaches_a_shape() {
    let star = [
        (600.0, 360.0),
        (609.4, 387.1),
        (561.9, 387.6),
        (590.6, 387.1),
        (576.5, 432.4),
        (584.8, 404.9),
        (623.5, 432.4),
        (600.0, 416.0),
        (638.0, 387.6),
        (615.2, 404.9),
        (600.0, 360.0),
    ];
    let (mut g, mut hand) = write_stage();
    hand.stroke(&mut g, &star);
    // Inside the pause, teach it.
    hand.wait(&mut g, 10);
    hand.type_line(&mut g, "learn star");
    let card = saved("write").unwrap_or_default();
    assert!(card.contains("star"), "the write card kept it: {card}");

    // A fresh page with that card reads the shape back.
    let mut g2 = page_with_saves("eval-world", &[("place", ""), ("write", &card)]);
    let mut hand2 = Hand {
        x: 100.0,
        y: 500.0,
        down: false,
    };
    hand2.wait(&mut g2, 2);
    hand2.type_line(&mut g2, "write");
    hand2.stroke(&mut g2, &star);
    let prims = {
        hand2.wait(&mut g2, 80);
        hand2.wait(&mut g2, 2)
    };
    assert!(
        find(&prims, "star").is_some(),
        "a star ball; texts {:?}",
        texts(&prims)
    );
}
