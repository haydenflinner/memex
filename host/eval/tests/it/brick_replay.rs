//! brickbreaker.mimas on the shared algebra (2026-11-22). The bricks became
//! a `Tally<(int, int)>` (std's light Z-set), a hit became `cell ∈ bricks`
//! and `bricks -= tally([cell])`, and the paddle keys became the held keys
//! joined with their bindings. The port must replay frame for frame against
//! the source before it: same rng seed, same scripted tape, same prims and
//! out events every frame. It also times both, so the port shows what the
//! algebra costs in a frame loop (run with `--nocapture` to see it).
//!
//! If a later change alters how brickbreaker plays on purpose, re-anchor
//! `BASE` past it.
//!
//! `BASE` is y-up code (2026-11-14 to 2026-12-04) and the page is y-down
//! now. The test mirrors each old frame about the field (`y' = 800 - y`
//! for a point or a text, `800 - y - h` for a box) before it compares.
//! A point exactly on a row boundary is the one thing a mirror does not
//! carry: the y-up `row_at` put it in the row above, the y-down one puts
//! it in the row below. So the old kit gets the mirrored tie-break
//! (`old_kit`), the way `git_show` patches the old key names.

use literate_eval::game::{Ev, Game, Input, Key};
use literate_eval::{DrawPrim, GameOut};

/// The game field's top plus its bottom: the line a y-up field mirrors about.
const FLIP: f64 = 800.0;

/// A y kept to 1e-6, so a mirrored sum that rounds one ulp away still matches.
fn r6(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// One frame's prims with each y mirrored (`up`) or only rounded.
fn prims_y_down(ps: &[DrawPrim], up: bool) -> Vec<DrawPrim> {
    let pt = |y: f64| r6(if up { FLIP - y } else { y });
    let bx = |y: f64, h: f64| r6(if up { FLIP - y - h } else { y });
    ps.iter()
        .map(|p| match p.clone() {
            DrawPrim::Rect { x, y, w, h, fill, stroke, hatch } => {
                DrawPrim::Rect { x, y: bx(y, h), w, h, fill, stroke, hatch }
            }
            DrawPrim::Text { x, y, text, size, fill, align, weight, family, stretch } => {
                DrawPrim::Text { x, y: pt(y), text, size, fill, align, weight, family, stretch }
            }
            other => panic!("brickbreaker draws only rects and text, got {other:?}"),
        })
        .collect()
}

/// One frame's out events with each burst origin mirrored (`up`) or rounded.
fn outs_y_down(os: &[GameOut], up: bool) -> Vec<GameOut> {
    os.iter()
        .map(|o| match o.clone() {
            GameOut::Burst(mut b) => {
                b.y = r6(if up { FLIP - b.y } else { b.y });
                GameOut::Burst(b)
            }
            other => other,
        })
        .collect()
}

const DT: f64 = 1.0 / 60.0;
/// The last commit before the port: brickbreaker on `Grid<int>`.
const BASE: &str = "2283a674";
/// 100 game-seconds: wall and paddle bounces, bricks knocked out, lives lost.
const FRAMES: usize = 6000;

/// `path` as it was at `BASE`. `BASE` predates the `.mimas` to `.lina`
/// rename (04a6af145), so callers name the old `.mimas` paths.
fn git_show(path: &str) -> String {
    let out = std::process::Command::new("git")
        .args(["show", &format!("{BASE}:{path}")])
        .output()
        .unwrap();
    assert!(out.status.success(), "git show {BASE}:{path} failed");
    // The `Key` enum: string key names became variants. The same
    // translation the corpus sweep applied.
    String::from_utf8(out.stdout)
        .unwrap()
        .replace("key == \"r\"", "key == Key::R")
        .replace("held.contains(\"arrowleft\")", "held.contains(ArrowLeft)")
        .replace("held.contains(\"arrowright\")", "held.contains(ArrowRight)")
}

/// The y-up kit at `BASE`, with `Lattice.row_at` rounding a boundary the
/// way the y-down kit does after the mirror: `rows - ceil(Δy / ch)`.
fn old_kit() -> String {
    let kit = git_show("host/web/games/game-kit.mimas");
    let from = "self.rows - 1 - ((y - self.y) / self.ch).floor().to_int()";
    assert!(kit.contains(from), "game-kit row_at anchor drifted");
    kit.replace(from, "self.rows - ((y - self.y) / self.ch).ceil().to_int()")
}

fn games_dir(name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
    std::fs::read_to_string(dir.join(name)).unwrap()
}

fn compile(src: &str, kit: &str) -> Game {
    let src = literate_eval::splice_includes(src, |inc| {
        if inc == "game-kit" {
            Some(kit.to_string())
        } else {
            games_dir(&format!("{inc}.lina")).into()
        }
    })
    .unwrap();
    let g = Game::compile(&src).unwrap();
    g.set_rng_seed(0xB41C);
    g
}

/// A deterministic tape: the paddle sweeps left and right on the arrow
/// keys, one key at a time, with rests where neither is held. `r` restarts
/// every 400 frames, so the run keeps playing after its lives run out.
fn tape(f: usize) -> Input {
    let held: Vec<Key> = match (f / 37) % 3 {
        0 => vec![Key::ArrowLeft],
        1 => vec![],
        _ => vec![Key::ArrowRight],
    };
    Input {
        held,
        dt: DT,
        ..Default::default()
    }
}

// r[verify lina.group.tally]
#[test]
fn tally_port_replays_identically() {
    let mut old = compile(&git_show("host/web/games/brickbreaker.mimas"), &old_kit());
    let mut new = compile(&games_dir("brickbreaker.lina"), &games_dir("game-kit.lina"));

    let mut events = 0usize;
    let (mut t_old, mut t_new) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    for f in 0..FRAMES {
        let inp = tape(f);
        let evs = if f % 400 == 399 {
            vec![Ev::KeyDown { key: Key::R, player: 0 }]
        } else {
            vec![]
        };
        let t0 = std::time::Instant::now();
        let a = old.feed_and_frame(inp.clone(), evs.clone()).unwrap();
        let t1 = std::time::Instant::now();
        let b = new.feed_and_frame(inp, evs).unwrap();
        let t2 = std::time::Instant::now();
        t_old += t1 - t0;
        t_new += t2 - t1;
        let (a, b) = (prims_y_down(&a, true), prims_y_down(&b, false));
        assert_eq!(format!("{a:?}"), format!("{b:?}"), "brickbreaker diverged at frame {f}");
        let oa = outs_y_down(&old.take_out(), true);
        let ob = outs_y_down(&new.take_out(), false);
        assert_eq!(
            format!("{oa:?}"),
            format!("{ob:?}"),
            "brickbreaker out events diverged at frame {f}"
        );
        events += oa.len();
    }
    // sfx fire on wall, paddle and brick hits and on a lost ball; a tape
    // with no events proves nothing
    assert!(events > 20, "tape produced only {events} out events — not exercising");
    let per = |d: std::time::Duration| d.as_secs_f64() * 1e6 / FRAMES as f64;
    eprintln!(
        "brickbreaker: {FRAMES} frames, old {:.1} µs/frame, new {:.1} µs/frame, {events} out events",
        per(t_old),
        per(t_new)
    );
}
