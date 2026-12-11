//! Player slots (`build-kit`'s `handle`, `pedal-kit`'s `seat_hands`
//! and `tidy`): the first `live` hands belong to the players the host
//! fed — `input().players[i]` — hand 0 the local one, and take `i`'s
//! hand is `hands[live + i]`. An event's `player` picks the hand it
//! acts through, so a remote peer presses, carries and lets go with
//! its own hand, while the chrome — typing, the menu, the pedals, the
//! camera — stays the local player's.

use literate_eval::game::{Ev, Game, GameEnv, Input, PlayerIn};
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

/// The two hands a frame feeds: the local player's and one peer's.
/// `players[0]` mirrors the top-level mouse fields, as the host's own
/// single-player synthesis does.
struct Cast {
    local: (f64, f64, bool),
    peer: (f64, f64, bool),
}

impl Cast {
    fn input(&self) -> Input {
        let (lx, ly, ld) = self.local;
        let (px, py, pd) = self.peer;
        Input {
            mouse_x: lx,
            mouse_y: ly,
            mouse_down: ld,
            dt: DT,
            players: vec![
                PlayerIn {
                    mouse_x: lx,
                    mouse_y: ly,
                    mouse_down: ld,
                    local: true,
                    ..Default::default()
                },
                PlayerIn {
                    mouse_x: px,
                    mouse_y: py,
                    mouse_down: pd,
                    ..Default::default()
                },
            ],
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
    /// A press and release on one spot by `player`.
    fn tap(&self, g: &mut Game, player: i64, x: f64, y: f64) {
        self.frame(
            g,
            vec![Ev::MouseDown {
                x,
                y,
                button: "left".into(),
                player,
            }],
        );
        self.frame(g, vec![]);
        self.frame(
            g,
            vec![Ev::MouseUp {
                x,
                y,
                button: "left".into(),
                player,
            }],
        );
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
/// two rows of tool icons and the pedals under them.
fn in_menu(x: f64, y: f64) -> bool {
    (80.0..620.0).contains(&x) && y < 170.0
}

fn texts(prims: &[DrawPrim]) -> Vec<(String, f64, f64)> {
    all_texts(prims)
        .into_iter()
        .filter(|(_, x, y)| !in_menu(*x, *y))
        .collect()
}

/// Where the first text `label` is drawn. A ball draws its value at
/// its center (7 px below), so this finds a ball by its face.
fn find(prims: &[DrawPrim], label: &str) -> Option<(f64, f64)> {
    texts(prims)
        .into_iter()
        .find(|(t, _, _)| t == label)
        .map(|(_, x, y)| (x, y - 7.0))
}

/// The centres of the ellipses stroked `color` — how a hand draws.
fn ellipses(prims: &[DrawPrim], color: [u8; 4]) -> Vec<(f64, f64)> {
    prims
        .iter()
        .filter_map(|p| match p {
            DrawPrim::Ellipse {
                x,
                y,
                w,
                h,
                stroke: Some((c, _)),
                ..
            } if *c == color => Some((x + w / 2.0, y + h / 2.0)),
            _ => None,
        })
        .collect()
}

/// A live peer's hand draws a pale ring.
const PEER_INK: [u8; 4] = [0xe2, 0xe8, 0xf0, 0xff];
/// The first pedal's take hand draws in the first pedal hue.
const TAKE_INK: [u8; 4] = [0xf4, 0x72, 0xb6, 0xff];
/// The first pedal's centre.
const PEDAL_0: (f64, f64) = (116.0, 138.0);

// r[verify evalworld.players]
#[test]
fn a_peer_presses_and_carries_with_its_own_hand() {
    let mut g = page_with_place("eval-world", "ball 300 400 2\nball 500 400 3");
    // The local hand stays parked in the corner the whole test.
    let mut cast = Cast {
        local: (120.0, 100.0, false),
        peer: (500.0, 400.0, false),
    };
    let prims = cast.wait(&mut g, 90);
    let (bx, by) = find(&prims, "3").expect("the 3 is a ball");
    let (x2, y2) = find(&prims, "2").expect("the 2 is a ball");
    // The peer presses the 3 where it rests and carries it right.
    cast.peer = (bx, by, true);
    cast.frame(
        &mut g,
        vec![Ev::MouseDown {
            x: bx,
            y: by,
            button: "left".into(),
            player: 1,
        }],
    );
    let mut prims = Vec::new();
    for i in 1..=60 {
        cast.peer.0 = bx + (700.0 - bx) * i as f64 / 60.0;
        cast.peer.1 = by + (500.0 - by) * i as f64 / 60.0;
        prims = cast.frame(&mut g, vec![]);
    }
    // The 3 went with the peer's hand — not toward the local pointer
    // at (120, 100), where `me = hands[0]` would have dragged it.
    let (nx, ny) = find(&prims, "3").expect("the 3 still draws");
    assert!(
        (nx - 700.0).abs() < 60.0 && (ny - 500.0).abs() < 60.0,
        "the peer's carry left the 3 at {nx},{ny}"
    );
    // The 2 had no hand on it: a carry would move it hundreds of
    // px — the odd floor slide is nothing like that.
    let (nx2, ny2) = find(&prims, "2").expect("the 2 still draws");
    assert!(
        (nx2 - x2).abs() < 60.0 && (ny2 - y2).abs() < 60.0,
        "the 2 moved with no hand on it: {nx2},{ny2} from {x2},{y2}"
    );
    // The peer's hand draws where the peer's pointer is.
    assert!(
        ellipses(&prims, PEER_INK)
            .iter()
            .any(|(x, y)| (*x - 700.0).abs() < 20.0 && (*y - 500.0).abs() < 20.0),
        "no peer hand at the peer's pointer"
    );
    // The peer lets go: its own hand releases.
    cast.peer.2 = false;
    cast.frame(
        &mut g,
        vec![Ev::MouseUp {
            x: 700.0,
            y: 500.0,
            button: "left".into(),
            player: 1,
        }],
    );
    let prims = cast.wait(&mut g, 120);
    assert!(find(&prims, "3").is_some(), "the 3 is gone: {:?}", texts(&prims));
    let _ = saved("place");
}

// r[verify evalworld.players]
#[test]
fn an_event_past_the_fed_players_is_a_no_op() {
    let mut g = page_with_place("eval-world", "ball 500 400 2");
    let cast = Cast {
        local: (120.0, 100.0, false),
        peer: (900.0, 100.0, false),
    };
    let prims = cast.wait(&mut g, 90);
    let (bx, by) = find(&prims, "2").expect("the 2 is a ball");
    // Players 0 and 1 were fed; player 5 has no slot. Its press and
    // release must do nothing — and crash nothing.
    cast.frame(
        &mut g,
        vec![
            Ev::MouseDown {
                x: bx,
                y: by,
                button: "left".into(),
                player: 5,
            },
            Ev::MouseUp {
                x: bx,
                y: by,
                button: "left".into(),
                player: 5,
            },
        ],
    );
    let prims = cast.wait(&mut g, 30);
    let (nx, ny) = find(&prims, "2").expect("the 2 still draws");
    assert!(
        (nx - bx).abs() < 15.0 && (ny - by).abs() < 15.0,
        "an absent player's press moved the 2: {nx},{ny}"
    );
    // The fed peer's hand stayed parked at its own pointer.
    assert!(
        ellipses(&prims, PEER_INK)
            .iter()
            .any(|(x, y)| (*x - 900.0).abs() < 20.0 && (*y - 100.0).abs() < 20.0),
        "the fed peer's hand wandered"
    );
}

// r[verify evalworld.players]
// r[verify evalworld.take.replay]
#[test]
fn a_take_replays_through_the_slot_after_the_players() {
    let mut g = page_with_place("eval-world", "");
    let mut cast = Cast {
        local: (300.0, 400.0, false),
        peer: (900.0, 100.0, false),
    };
    cast.wait(&mut g, 10);
    // Player 0 taps the first pedal and walks the stage for half a
    // second, then taps it again: the take loops.
    cast.tap(&mut g, 0, PEDAL_0.0, PEDAL_0.1);
    for i in 1..=30 {
        cast.local.0 = 300.0 + i as f64 * 5.0;
        cast.frame(&mut g, vec![]);
    }
    cast.tap(&mut g, 0, PEDAL_0.0, PEDAL_0.1);
    // Both players park. The take's hand is hands[live + 0] = hands[2]
    // with two players fed: it must walk the recorded path on its own.
    cast.local = (120.0, 100.0, false);
    let mut saw = false;
    for _ in 0..120 {
        let prims = cast.frame(&mut g, vec![]);
        if ellipses(&prims, TAKE_INK).iter().any(|(x, y)| {
            *x > 340.0 && *x < 520.0 && (*y - 400.0).abs() < 30.0
        }) {
            saw = true;
        }
    }
    assert!(saw, "no take hand walked the recorded path");
    // And the peer's hand is its own slot still, parked at (900, 100).
    let prims = cast.frame(&mut g, vec![]);
    assert!(
        ellipses(&prims, PEER_INK)
            .iter()
            .any(|(x, y)| (*x - 900.0).abs() < 20.0 && (*y - 100.0).abs() < 20.0),
        "the peer's hand was driven by the take"
    );
}
