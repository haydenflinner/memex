//! The camera (`build-kit`'s pan tool, `stage-kit`'s transform): the
//! wheel zooms about the point under the cursor, the pan tool drags
//! the view, and every pointer position is unprojected before the
//! world sees it — a press still lands on the ball it was on while
//! the view is zoomed. The menu, the pedals and your cursor's words
//! draw outside the camera's transform, and a `cam` line of the
//! Place's text carries the camera to the next run.
//!
//! The tests read the camera out of the frame's prims: `stage_draw`
//! brackets the world's draw calls in a `game::push_tf`, so the first
//! `DrawPrim::Tf` head is the camera — `m = [zoom, 0, 0, zoom, tx, ty]`
//! with `screen = zoom·world + t`.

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

/// The hand: where the mouse is on the screen and whether its button
/// is down.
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
    /// Turn the wheel at a screen point, `dy` already in px.
    fn wheel(&self, g: &mut Game, x: f64, y: f64, dy: f64) {
        self.frame(
            g,
            vec![Ev::Wheel {
                x,
                y,
                dx: 0.0,
                dy,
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

/// A small Place for the tests: one `+` machine and one ball at rest
/// on the floor, so nothing moves before the hand acts.
const BENCH: &str = "at 520 420 +\nball 600 691 7";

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

/// The camera's affine: the first `push_tf` head's matrix,
/// `[zoom, 0, 0, zoom, tx, ty]` — or the identity when the frame kept
/// the camera at home.
fn cam_tf(prims: &[DrawPrim]) -> [f64; 6] {
    for p in prims {
        if let DrawPrim::Tf { m, .. } = p {
            return *m;
        }
    }
    [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]
}

/// The camera bracket's head index and how many prims after it it
/// covers.
fn cam_span(prims: &[DrawPrim]) -> Option<(usize, usize)> {
    prims.iter().position(|p| matches!(p, DrawPrim::Tf { .. })).map(|i| {
        let DrawPrim::Tf { n, .. } = prims[i] else {
            unreachable!()
        };
        (i, n)
    })
}

// r[verify evalworld.cam.zoom]
// r[verify evalworld.cam.unproject]
#[test]
fn the_wheel_zooms_about_the_cursor() {
    let (mut g, hand) = fresh();
    // dy in px: a delta of −346 is about −ln(2)/0.002, so the view
    // doubles. With the camera at home the point under the cursor is
    // its own world point; after the zoom it must still be there.
    let (px, py) = (700.0, 300.0);
    hand.wheel(&mut g, px, py, -346.0);
    let prims = hand.wait(&mut g, 2);
    let m = cam_tf(&prims);
    assert!((m[0] - 2.0).abs() < 0.05, "the zoom was {:?}", m);
    assert!(
        (m[0] * px + m[4] - px).abs() < 0.5,
        "the anchor drifted in x: {m:?}"
    );
    assert!(
        (m[3] * py + m[5] - py).abs() < 0.5,
        "the anchor drifted in y: {m:?}"
    );
}

// r[verify evalworld.cam.zoom]
#[test]
fn the_wheel_clamps_the_zoom() {
    let (mut g, hand) = fresh();
    for _ in 0..40 {
        hand.wheel(&mut g, 560.0, 400.0, -100.0);
    }
    let m = cam_tf(&hand.wait(&mut g, 1));
    assert!((m[0] - 4.0).abs() < 0.001, "zoomed past the top: {:?}", m);
    for _ in 0..80 {
        hand.wheel(&mut g, 560.0, 400.0, 100.0);
    }
    let m = cam_tf(&hand.wait(&mut g, 1));
    assert!((m[0] - 0.25).abs() < 0.001, "zoomed past the bottom: {:?}", m);
}

// r[verify evalworld.cam.pan]
#[test]
fn the_pan_tool_drags_the_camera() {
    let (mut g, mut hand) = fresh();
    hand.type_line(&mut g, "pan");
    hand.wait(&mut g, 2);
    // A press away from the menu and the pedals, then a drag: the
    // world point under the hand follows it, so a drag of (+100, −40)
    // moves the camera's centre (−100, +40) in world space.
    hand.press(&mut g, 600.0, 300.0);
    hand.carry(&mut g, 700.0, 260.0, 6);
    hand.release(&mut g);
    let prims = hand.wait(&mut g, 2);
    let m = cam_tf(&prims);
    assert!((m[0] - 1.0).abs() < 0.001, "a pan changed the zoom: {m:?}");
    assert!((m[4] - 100.0).abs() < 1.0, "the drag went wrong: {m:?}");
    assert!((m[5] + 40.0).abs() < 1.0, "the drag went wrong: {m:?}");
    // Back at the hand tool: a press is a press again, not a pan.
    hand.type_line(&mut g, "hand");
    hand.wait(&mut g, 2);
    hand.press(&mut g, 300.0, 500.0);
    hand.carry(&mut g, 400.0, 500.0, 4);
    hand.release(&mut g);
    let m = cam_tf(&hand.wait(&mut g, 2));
    assert!((m[4] - 100.0).abs() < 1.0, "the hand tool panned: {m:?}");
}

// r[verify evalworld.cam.unproject]
// r[verify evalworld.hand.grip]
#[test]
fn a_press_still_grips_the_ball_while_zoomed() {
    let (mut g, mut hand) = fresh();
    // ×2 about the centre: the ball at world (600, 691) is now under
    // screen (640, 982) — off the stage, but events are not clipped.
    // A press that forgot to unproject would look for a ball at world
    // (640, 982) and miss by almost 300 px.
    hand.wheel(&mut g, 560.0, 400.0, -346.0);
    hand.wait(&mut g, 4);
    hand.press(&mut g, 640.0, 982.0);
    // While the button is held the hand grips: the world draws a line
    // from the hand's world point to the ball's.
    let (hx, hy) = ((800.0 - 560.0) / 2.0 + 560.0, (900.0 - 400.0) / 2.0 + 400.0);
    hand.carry(&mut g, 800.0, 900.0, 6);
    let prims = hand.wait(&mut g, 1);
    let line = prims.iter().any(|p| {
        matches!(p, DrawPrim::Line { x, y, .. } if (*x - hx).abs() < 30.0 && (*y - hy).abs() < 30.0)
    });
    assert!(line, "no grip line from the hand's world point {hx} {hy}");
    // The ball followed the carry too: a missed press would have left
    // it at 600, and nothing pulls it back that way.
    hand.release(&mut g);
    let prims = hand.wait(&mut g, 20);
    let (x, _y) = find_text(&prims, "7").expect("the 7 is still a ball");
    assert!(x > 610.0, "the ball did not follow the press: {x}");
}

// r[verify evalworld.cam]
#[test]
fn the_chrome_stays_screen_fixed() {
    let (mut g, hand) = fresh();
    hand.wheel(&mut g, 560.0, 400.0, -346.0);
    let prims = hand.wait(&mut g, 2);
    let (head, n) = cam_span(&prims).expect("the world drew under no transform");
    // The hand tool's menu button is the rect at (88, 48) 32×26, and
    // the first pedal is at (88, 112) 56×52 — both after the bracket.
    let menu = prims
        .iter()
        .position(|p| {
            matches!(p, DrawPrim::Rect { x, y, w, h, .. }
                if (*x - 88.0).abs() < 0.5 && (*y - 48.0).abs() < 0.5
                    && (*w - 32.0).abs() < 0.5 && (*h - 26.0).abs() < 0.5)
        })
        .expect("the menu button is drawn");
    assert!(
        menu > head + n,
        "the menu drew inside the camera bracket ({menu} <= {head}+{n})"
    );
    let pedal = prims
        .iter()
        .position(|p| {
            matches!(p, DrawPrim::Rect { x, y, w, h, .. }
                if (*x - 88.0).abs() < 0.5 && (*y - 112.0).abs() < 0.5
                    && (*w - 56.0).abs() < 0.5 && (*h - 52.0).abs() < 0.5)
        })
        .expect("the first pedal is drawn");
    assert!(
        pedal > head + n,
        "a pedal drew inside the camera bracket ({pedal} <= {head}+{n})"
    );
    // The stage's wall path is inside it.
    let stage = prims
        .iter()
        .position(|p| matches!(p, DrawPrim::Path { .. }))
        .expect("the stage walls are drawn");
    assert!(stage > head && stage <= head + n, "the stage drew outside the camera");
}

// r[verify evalworld.cam.keep]
#[test]
fn the_camera_is_a_line_of_the_place() {
    let (mut g, hand) = fresh();
    hand.wheel(&mut g, 560.0, 400.0, -346.0);
    // The keeper writes every six frames when nothing is moving.
    hand.wait(&mut g, 12);
    let text = saved("place").expect("the place was kept");
    let cam = text
        .lines()
        .find(|l| l.starts_with("cam "))
        .unwrap_or_else(|| panic!("no cam line in:\n{text}"));
    assert!(cam.starts_with("cam 560 400"), "the centre moved: {cam}");
    // A page that keeps the same text opens with the camera where it
    // was: the view's centre is its own anchor, so it did not move.
    let mut g2 = page_with_place("eval-world", &text);
    let hand2 = Hand {
        x: 100.0,
        y: 100.0,
        down: false,
    };
    let prims = hand2.wait(&mut g2, 2);
    let m = cam_tf(&prims);
    assert!(m[0] > 1.8, "the kept zoom did not load: {m:?}");
    assert!(
        (m[0] * 560.0 + m[4] - 560.0).abs() < 1.0
            && (m[3] * 400.0 + m[5] - 400.0).abs() < 1.0,
        "the kept centre moved: {m:?}"
    );
}
