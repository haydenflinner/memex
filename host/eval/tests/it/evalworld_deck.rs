//! The nand deck (`web/evalworld/n2d*.mimas`): the index `n2d`, the
//! lesson pages `n2d-nand`, `n2d-gates`, `n2d-adder`, `n2d-alu`, and
//! the `use host` walk `n2d-tour`. Each lesson is a stage whose own
//! take works real machines — the same `chip:` Places `chips` keeps —
//! with a step cursor (`n2d-kit`) whose prompt rides the world's
//! said-line and whose hotspot rings a world point. These tests load
//! every page, play the takes headless, read the sinks, walk the
//! doors, and drive the tour's host effects.

use literate_eval::game::{Ev, Game, Input, Key};
use literate_eval::{DrawPrim, GameOut, Inspect};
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
    /// The pages `host::go` or a door's `game::link` asked to open, in order.
    static GOS: RefCell<Vec<String>> = RefCell::new(Vec::new());
    /// The narration lines `host::say` put up, in order.
    static SAID: RefCell<Vec<String>> = RefCell::new(Vec::new());
    /// The keys `host::press` sent, in order.
    static PRESSED: RefCell<Vec<String>> = RefCell::new(Vec::new());
}

fn saved(slot: &str) -> Option<String> {
    SAVES.with(|s| s.borrow().get(slot).cloned())
}

fn gos() -> Vec<String> {
    GOS.with(|g| g.borrow().clone())
}

fn said() -> Vec<String> {
    SAID.with(|s| s.borrow().clone())
}

fn pressed() -> Vec<String> {
    PRESSED.with(|p| p.borrow().clone())
}

fn clear_seen() {
    SAVES.with(|s| s.borrow_mut().clear());
    GOS.with(|g| g.borrow_mut().clear());
    SAID.with(|s| s.borrow_mut().clear());
    PRESSED.with(|p| p.borrow_mut().clear());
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

/// The hand: where the mouse is and whether its button is down. The
/// takes' own hands do the work; this one only presses doors and
/// steps the cursor.
struct Hand {
    x: f64,
    y: f64,
    down: bool,
    /// What the host chrome shows this frame: the open page and
    /// whether a game session is running on it.
    host_page: String,
    game_on: bool,
    /// The viewport width the host reports — the phone layer keys on
    /// it (`phone-kit`'s `on_phone`); 0 on the default desktop hand.
    view_w: f64,
}

impl Hand {
    fn input(&self) -> Input {
        Input {
            mouse_x: self.x,
            mouse_y: self.y,
            mouse_down: self.down,
            dt: DT,
            host: literate_eval::game::HostState {
                page: self.host_page.clone(),
                game_on: self.game_on,
                view_w: self.view_w,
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
                    SAVES.with(|s| s.borrow_mut().insert(slot, text));
                }
                // the tour drives the host (`host::go`); a door walks in
                // the world (`game::link`)
                GameOut::Go { page } | GameOut::Link { page, .. } => {
                    GOS.with(|g| g.borrow_mut().push(page))
                }
                GameOut::Say { text } => SAID.with(|s| s.borrow_mut().push(text)),
                GameOut::Press { key } => PRESSED.with(|p| p.borrow_mut().push(key)),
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
}

fn idle_hand() -> Hand {
    Hand {
        x: 120.0,
        y: 80.0,
        down: false,
        host_page: "".into(),
        game_on: true,
        view_w: 0.0,
    }
}

/// Whether a point is in the menu at the top left of the stage (y
/// grows down).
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

/// One field of an `Inspect::Instance`.
fn field<'a>(ins: &'a Inspect, name: &str) -> Option<&'a Inspect> {
    match ins {
        Inspect::Instance { fields, .. }
        | Inspect::Dict(fields) => fields
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v),
        _ => None,
    }
}

/// What `show` would draw on a `Val`: `Bit(true)` → "1", `Num(1)` →
/// "1", `Bad` → "✗". Enough to assert a sink's value without pixels.
fn val_show(ins: &Inspect) -> String {
    match ins {
        Inspect::Bool(b) => if *b { "1" } else { "0" }.to_string(),
        Inspect::Int(n) => n.to_string(),
        Inspect::Float(n) if n.fract() == 0.0 => format!("{}", *n as i64),
        Inspect::Float(n) => format!("{n:.2}"),
        Inspect::Str(s) => s.clone(),
        Inspect::Instance { variant, fields, .. } => match variant {
            // Val's declaration order: Num Bit Text Sym List Nothing Bad
            Some(0) | Some(1) => fields.first().map(|(_, v)| val_show(v)).unwrap_or_default(),
            Some(5) => "∅".into(),
            Some(6) => "✗".into(),
            _ => "?".into(),
        },
        _ => "?".into(),
    }
}

/// The world's `sinks` as `(name, value)` read off `game::watch`'s
/// live handle — the same data `show` draws, available when the host
/// runs `set_nodraw` and no prims exist.
fn sink_texts(g: &mut Game) -> Vec<(String, String)> {
    // `w.sinks` watched as its own root: a value shared with the memo
    // or a port queue would show `Cycle` under the whole-`w` walk.
    let Some(Inspect::Array(sinks)) = g.watch("sinks") else {
        return vec![];
    };
    sinks
        .iter()
        .map(|s| {
            (
                field(s, "name").map(val_show).unwrap_or_default(),
                field(s, "v").map(val_show).unwrap_or_default(),
            )
        })
        .collect()
}

/// Poll a sink by name until it holds `want`, or `frames` pass.
/// Sink-state, not pixels — works with drawing skipped.
fn wait_for_sink(
    g: &mut Game,
    hand: &Hand,
    name: &str,
    want: &str,
    frames: usize,
) -> Option<String> {
    let mut got = None;
    for _ in 0..frames {
        got = sink_texts(g)
            .into_iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v);
        if got.as_deref() == Some(want) {
            break;
        }
        hand.wait(g, 1);
    }
    got
}

/// `wait_for_sink` with an op tally: `g.steps` diffs bucketed per
/// window of frames, then the fattest windows and the peak frame — so
/// a slow take shows which stretch of the run costs instead of just
/// timing out. With `cargo test --features op-count` it also prints
/// the VM's per-function histogram, the "which fn ate the budget"
/// view. The `op-count` gate is on the crate, so `None` means the
/// feature is off rather than that there is nothing to see.
fn wait_for_sink_metered(
    g: &mut Game,
    hand: &Hand,
    name: &str,
    want: &str,
    frames: usize,
    window: usize,
    label: &str,
) -> Option<String> {
    let mut got = None;
    let mut wins = vec![0u64; frames.div_ceil(window) + 1];
    let mut peak = (0usize, 0u64);
    let mut ran = 0usize;
    for f in 0..frames {
        let before = g.steps;
        hand.wait(g, 1);
        let ops = g.steps - before;
        ran += 1;
        wins[f / window] += ops;
        if ops > peak.1 {
            peak = (f, ops);
        }
        got = sink_texts(g)
            .into_iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v);
        if got.as_deref() == Some(want) {
            break;
        }
    }
    let total: u64 = wins.iter().sum();
    let avg = if ran == 0 { 0 } else { total / ran as u64 };
    eprintln!(
        "[ops {label}] {ran} frames, {total} ops ({avg}/frame avg, \
         peak {} ops at frame {})",
        peak.1, peak.0
    );
    let mut fat: Vec<(usize, u64)> = wins
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, n)| n > 0)
        .collect();
    fat.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    for (w, n) in fat.iter().take(6) {
        eprintln!(
            "[ops {label}] frames {:>5}-{:>5}: {n:>9} ops",
            w * window,
            w * window + window - 1
        );
    }
    match g.op_histogram() {
        Some(hist) => {
            for (name, n) in hist.iter().take(12) {
                eprintln!("[ops {label}] fn {n:>12}  {name}");
            }
        }
        None => eprintln!(
            "[ops {label}] pass --features op-count for per-function ops"
        ),
    }
    got
}

/// The `out` sinks a Place's kept text names: `(x, y, name)` each.
fn out_positions(place: &str) -> Vec<(f64, f64, String)> {
    place
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            if w.len() >= 5 && w[0] == "at" && w[3] == "out" {
                Some((w[1].parse().ok()?, w[2].parse().ok()?, w[4].into()))
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn every_deck_page_loads() {
    clear_seen();
    for name in ["n2d", "n2d-nand", "n2d-gates", "n2d-adder", "n2d-alu"] {
        let mut g = page(name);
        let hand = idle_hand();
        let prims = hand.wait(&mut g, 30);
        assert!(
            !texts(&prims).is_empty(),
            "{name} draws nothing in its first frames"
        );
        assert!(
            saved("chip:nand").is_some(),
            "{name} kept no chip:nand — save_chips did not run"
        );
        assert!(
            saved("place").is_some(),
            "{name} kept no place of its own"
        );
    }
}

#[test]
fn the_index_runs_a_nand_machine() {
    clear_seen();
    let mut g = page("n2d");
    g.set_nodraw(true);
    let hand = idle_hand();
    // The take feeds the nand 1 and 1 and carries the 0 to `q`.
    assert_eq!(
        wait_for_sink(&mut g, &hand, "q", "0", 1200).as_deref(),
        Some("0"),
        "the index's q sink never showed nand's 0"
    );
}

#[test]
fn the_nand_page_opens_the_transistor_machine() {
    clear_seen();
    let mut g = page("n2d-nand");
    g.set_nodraw(true);
    let hand = idle_hand();
    hand.wait(&mut g, 10);
    // The page's own place is the transistor machine plus its doors.
    let place = saved("place").expect("n2d-nand kept no place");
    for line in ["gate", "list", "lava", "wall ", "take ", "carry "] {
        assert!(place.contains(line), "no {line:?} in:\n{place}");
    }
    assert!(
        place.lines().any(|l| l == "at 930 100 door n2d-gates"),
        "the forward door line is not in the kept place:\n{place}"
    );
    // a = 1, b = 1 latched: the 0 survives both gates to `out`.
    let outs = out_positions(&place);
    assert_eq!(outs.len(), 1, "one out on the transistor nand:\n{place}");
    assert_eq!(
        wait_for_sink(&mut g, &hand, &outs[0].2, "0", 4000).as_deref(),
        Some("0"),
        "the transistor nand never showed its 0 on out"
    );
}

#[test]
fn the_gates_page_answers_with_chip_blocks() {
    clear_seen();
    let mut g = page("n2d-gates");
    g.set_nodraw(true);
    let hand = idle_hand();
    hand.wait(&mut g, 10);
    let place = saved("place").expect("n2d-gates kept no place");
    for block in ["chip:not", "chip:and", "chip:or"] {
        assert!(
            place.lines().any(|l| l.ends_with(block)),
            "no {block} block in:\n{place}"
        );
    }
    // a = 1, b = 0: not says 0, and says 0, or says 1.
    for (name, want) in [("na", "0"), ("ab", "0"), ("ob", "1")] {
        assert_eq!(
            wait_for_sink(&mut g, &hand, name, want, 6000).as_deref(),
            Some(want),
            "the {name} sink never showed {want}"
        );
    }
}

#[test]
fn the_adder_and_alu_pages_run_the_generated_places() {
    clear_seen();
    // full_adder fed 1, 1, 1: sum = 1, carry = 1. Headless: the host
    // skips the draw call, sinks are read off `w` not the pixels.
    let mut g = page("n2d-adder");
    g.set_nodraw(true);
    g.set_fastruns(true);
    g.set_op_budget(50_000_000);
    let hand = idle_hand();
    hand.wait(&mut g, 10);
    let place = saved("place").expect("n2d-adder kept no place");
    assert!(
        place.contains("chip:half_adder"),
        "the adder's place holds no half-adder block:\n{place}"
    );
    let outs = out_positions(&place);
    assert!(outs.len() >= 2, "fewer than two outs in:\n{place}");
    for (_, _, name) in &outs {
        assert_eq!(
            wait_for_sink(&mut g, &hand, name, "1", 8000).as_deref(),
            Some("1"),
            "out {name} never showed 1"
        );
    }

    // alu1 fed every 1: its out is 1. Its generated take is ~15k
    // frames (a carry per wire across 8 chip blocks) and asks for a
    // rate, so the world fast-forwards through it.
    let mut g = page("n2d-alu");
    g.set_nodraw(true);
    g.set_fastruns(true);
    g.set_op_budget(50_000_000);
    let hand = idle_hand();
    hand.wait(&mut g, 10);
    let place = saved("place").expect("n2d-alu kept no place");
    let outs = out_positions(&place);
    assert_eq!(outs.len(), 1, "alu1 should have one out:\n{place}");
    let (_, _, name) = &outs[0];
    assert_eq!(
        wait_for_sink_metered(&mut g, &hand, name, "1", 4000, 500, "alu1").as_deref(),
        Some("1"),
        "the alu's {name} never showed 1"
    );
}

#[test]
fn ops_probe() {
    clear_seen();
    let mut g = page("n2d-alu");
    g.set_nodraw(true);
    g.set_fastruns(true);
    g.set_op_budget(50_000_000);
    let hand = idle_hand();
    hand.wait(&mut g, 10);
    for f in 0..400 {
        let before = g.steps;
        hand.wait(&mut g, 1);
        let ops = g.steps - before;
        if f % 40 == 0 || ops > 100_000 {
            eprintln!("[probe] frame {f}: {ops} ops");
        }
    }
    if let Some(hist) = g.op_histogram() {
        for (name, n) in hist.iter().take(15) {
            eprintln!("[probe] fn {n:>12}  {name}");
        }
    }
    for (depth, name, incl, own) in g.op_tree().iter().take(40) {
        eprintln!(
            "[tree] {incl:>10} {own:>10} {}{name}",
            "  ".repeat(*depth)
        );
    }
    for (name, n) in g.call_histogram().iter().take(15) {
        eprintln!("[calls] {n:>12}  {name}");
    }
    for (name, n) in g
        .call_histogram()
        .iter()
        .filter(|(name, _)| matches!(name.as_str(), "read_place" | "start_run" | "advance" | "step_world" | "advance_runs"))
    {
        eprintln!("[calls] {n:>12}  {name}");
    }
}

/// The fast replay's carry plumbing, without the full take: a few
/// hundred frames of the adder page should already have both outs.
#[test]
fn debug_sinks_probe() {
    clear_seen();
    let mut g = page("n2d-adder");
    g.set_nodraw(true);
    g.set_fastruns(true);
    g.set_op_budget(50_000_000);
    let hand = idle_hand();
    hand.wait(&mut g, 10);
    hand.wait(&mut g, 500);
    assert_eq!(
        sink_texts(&mut g),
        vec![("0".to_string(), "1".to_string()), ("1".to_string(), "1".to_string())],
        "the adder's fast take did not land both outs"
    );
}

#[test]
fn the_lesson_cursor_steps_and_prompts() {
    clear_seen();
    let mut g = page("n2d");
    let hand = idle_hand();
    // Step 1's prompt rides the world's said-line at (640, 110).
    let prims = hand.wait(&mut g, 30);
    let prompt = texts(&prims)
        .into_iter()
        .find(|(t, _, _)| t.contains(" of ") && t.contains("nand deck"));
    assert!(prompt.is_some(), "no step prompt on stage: {:?}", texts(&prims));
    // → moves the cursor on; its prompt text changes.
    for _ in 0..2 {
        hand.frame(
            &mut g,
            vec![Ev::KeyDown {
                key: Key::ArrowRight,
                player: 0,
            }],
        );
    }
    let prims = hand.wait(&mut g, 30);
    let prompt = texts(&prims)
        .into_iter()
        .find(|(t, _, _)| t.starts_with("3 of"));
    assert!(
        prompt.is_some(),
        "→ did not advance the cursor's prompt: {:?}",
        texts(&prims)
    );
}

#[test]
fn the_doors_walk_the_ladder() {
    clear_seen();
    let mut g = page("n2d");
    let mut hand = idle_hand();
    hand.wait(&mut g, 10);
    hand.press(&mut g, 660.0, 100.0);
    hand.release(&mut g);
    assert_eq!(gos(), vec!["n2d-nand".to_string()]);
    hand.press(&mut g, 930.0, 100.0);
    hand.release(&mut g);
    assert_eq!(gos(), vec!["n2d-nand".to_string(), "n2d-alu".to_string()]);
    // The nand page's forward door reaches the gates.
    let mut g = page("n2d-nand");
    let mut hand = idle_hand();
    hand.wait(&mut g, 10);
    hand.press(&mut g, 930.0, 100.0);
    hand.release(&mut g);
    assert_eq!(
        gos().last().map(String::as_str),
        Some("n2d-gates"),
        "the nand page's next door opened {:?}",
        gos()
    );
}

#[test]
fn the_tour_walks_the_whole_deck() {
    clear_seen();
    let mut g = page("n2d-tour");
    let mut hand = idle_hand();
    hand.host_page = "n2d-tour".into();
    hand.game_on = false;
    // Play the host: a go swaps the page (the game stops), a g press
    // starts it, and enter acks each read beat.
    for _ in 0..6000 {
        let before = gos();
        let presses = pressed();
        hand.frame(
            &mut g,
            vec![Ev::KeyDown {
                key: Key::Enter,
                player: 0,
            }],
        );
        let mut new_gos = gos();
        let new_presses = pressed();
        if new_gos.len() > before.len() {
            let page = new_gos.remove(new_gos.len() - 1);
            hand.host_page = page;
            hand.game_on = false;
        }
        if new_presses.len() > presses.len() && new_presses.last().map(String::as_str) == Some("g") {
            hand.game_on = true;
        }
        if g.finished {
            break;
        }
    }
    assert!(g.finished, "the tour never reached its outro");
    assert_eq!(
        gos(),
        vec![
            "n2d".to_string(),
            "n2d-nand".to_string(),
            "n2d-gates".to_string(),
            "n2d-adder".to_string(),
            "n2d-alu".to_string(),
            "n2d".to_string(),
        ],
        "the tour did not walk the ladder"
    );
    // Every page got its game pressed on.
    assert_eq!(
        pressed().iter().filter(|k| k.as_str() == "g").count(),
        5,
        "the tour did not press g on every page: {:?}",
        pressed()
    );
    // The narration said what each rung is.
    let all = said().join("\n");
    for word in ["nand", "not", "and", "adder", "alu"] {
        assert!(all.contains(word), "the tour never said {word}:\n{all}");
    }
}

/// All text prims, the menu filter off — the phone's said-line draws
/// in the region `texts` keeps out.
fn all_texts(prims: &[DrawPrim]) -> Vec<String> {
    prims
        .iter()
        .filter_map(|p| match p {
            DrawPrim::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

// r[verify evalworld.phone.steps]
#[test]
fn the_phone_lesson_steps_by_tap() {
    clear_seen();
    let mut g = page("n2d");
    let mut hand = idle_hand();
    hand.view_w = 390.0;
    hand.wait(&mut g, 90);
    // ▶ is the right-anchored step button (n2d-kit's step_box(1)):
    // a press and a release on it is the → a keyboard would send.
    hand.press(&mut g, 950.0, 82.0);
    hand.release(&mut g);
    let prims = hand.wait(&mut g, 30);
    assert!(
        all_texts(&prims).iter().any(|t| t.starts_with("2 of")),
        "▶ did not advance the lesson: {:?}",
        all_texts(&prims)
    );
    // ◀ walks the cursor back.
    hand.press(&mut g, 872.0, 82.0);
    hand.release(&mut g);
    let prims = hand.wait(&mut g, 30);
    assert!(
        all_texts(&prims).iter().any(|t| t.starts_with("1 of")),
        "◀ did not walk the lesson back: {:?}",
        all_texts(&prims)
    );
}
