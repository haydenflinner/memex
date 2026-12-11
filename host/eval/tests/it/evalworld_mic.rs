//! The mic as an input device (`host::mic()` → `GameOut::WantMic` →
//! `input.host.mic` → `machine-kit`'s `mic` source): typed `mic` puts
//! a source on the stage that listens; each tick its value is the
//! note the detector heard, and a press hands that note out as a
//! ball. These tests feed pitch frames through the input channel
//! headless, the way `evalworld_ink` feeds strokes — no hardware, the
//! host's analyser is mocked by the `Input` itself.

use literate_eval::game::{Ev, Game, GameEnv, HostState, Input, Mic, Key};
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
    /// The `want_mic` asks the game under test emitted (frame count).
    static WANTED: RefCell<usize> = RefCell::new(0);
}

fn saved(slot: &str) -> Option<String> {
    SAVES.with(|s| s.borrow().get(slot).cloned())
}

fn wanted() -> usize {
    WANTED.with(|w| *w.borrow())
}

/// A page of the book, started the way the app starts a page that has
/// kept `place` in its `save` card.
fn page_with_place(name: &str, place: &str) -> Game {
    let mut g = page(name);
    let mut env = GameEnv::default();
    env.saves.insert("place".to_string(), place.to_string());
    g.set_env(env);
    SAVES.with(|s| s.borrow_mut().clear());
    WANTED.with(|w| *w.borrow_mut() = 0);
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

/// The hand plus this frame's mic frame — the mocked source: `hz`
/// the detector's answer, `on` the stream's liveness.
struct Hand {
    x: f64,
    y: f64,
    down: bool,
    mic: Mic,
}

impl Hand {
    fn input(&self) -> Input {
        Input {
            mouse_x: self.x,
            mouse_y: self.y,
            mouse_down: self.down,
            dt: DT,
            host: HostState {
                mic: self.mic,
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
                GameOut::WantMic => WANTED.with(|w| *w.borrow_mut() += 1),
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

/// The detector hearing concert A loud and clear.
fn humming() -> Mic {
    Mic {
        hz: 440.0,
        level: 0.5,
        on: true,
        peak: 0.5,
        click: 0.1,
    }
}

fn hand(mic: Mic) -> Hand {
    Hand {
        x: 120.0,
        y: 100.0,
        down: false,
        mic,
    }
}

fn texts(prims: &[DrawPrim]) -> Vec<(String, f64, f64)> {
    prims
        .iter()
        .filter_map(|p| match p {
            DrawPrim::Text { text, x, y, .. } => Some((text.clone(), *x, *y)),
            _ => None,
        })
        .collect()
}

// r[verify game.mic.ask]
// r[verify game.mic.frame]
// r[verify evalworld.io.mic]
#[test]
fn a_mic_source_hears_the_note() {
    let mut g = page_with_place("eval-world", "at 400 500 mic");
    let mut h = hand(humming());
    // Asking for the mic is the opt-in: the source's first tick
    // emits `want_mic`, and each frame after that reads the pitch.
    let prims = h.wait(&mut g, 10);
    assert!(wanted() > 0, "no want_mic ask reached the host");
    // The source draws the note it hears: 440 Hz is MIDI 69.
    assert!(
        texts(&prims).iter().any(|(t, _, _)| t == "69"),
        "the source isn't showing 69: {:?}",
        texts(&prims)
    );
    // And a press on it hands a 69 ball out into the world.
    h.tap(&mut g, 400.0, 500.0);
    let prims = h.wait(&mut g, 60);
    assert!(
        texts(&prims).iter().any(|(t, _, _)| t == "69"),
        "no 69 ball came out of the mic: {:?}",
        texts(&prims)
    );
}

// r[verify evalworld.io.mic]
#[test]
fn a_silent_mic_hands_out_nothing() {
    let mut g = page_with_place("eval-world", "at 400 500 mic");
    // The stream is live but nothing pitched is sounding — and a
    // denied mic reads exactly the same way.
    let mut h = hand(Mic {
        hz: 0.0,
        level: 0.0,
        on: true,
        peak: 0.0,
        click: 0.0,
    });
    h.wait(&mut g, 5);
    h.tap(&mut g, 400.0, 500.0);
    let prims = h.wait(&mut g, 60);
    assert!(
        !texts(&prims).iter().any(|(t, _, _)| t == "69"),
        "silence hummed a note: {:?}",
        texts(&prims)
    );
}

// r[verify evalworld.io.mic]
#[test]
fn a_mic_source_keeps_no_pitch_in_its_line() {
    let mut g = page_with_place("eval-world", "at 400 500 mic");
    let h = hand(humming());
    h.wait(&mut g, 30);
    let kept = saved("place").expect("the game kept the place");
    // The heard note is not the source's to keep: the line reloads a
    // listener, and a pitch that shifts every frame never dirties the
    // save.
    assert!(
        kept.lines().any(|l| l == "at 400 500 in mic"),
        "no `in mic` line in:\n{kept}"
    );
}

// r[verify evalworld.io.mic]
#[test]
fn a_typed_mic_spawns_a_listening_source() {
    let mut g = page_with_place("eval-world", "");
    let mut h = hand(humming());
    (h.x, h.y) = (500.0, 400.0);
    h.wait(&mut g, 1);
    h.type_line(&mut g, "mic");
    let prims = h.wait(&mut g, 10);
    assert!(
        texts(&prims).iter().any(|(t, _, _)| t == "in mic"),
        "no mic source for the typed line: {:?}",
        texts(&prims)
    );
}
