//! `ink::` in a game session: a game reads the colour of a sprite frame's
//! bake at a point, the host feeds the bake when the program asks by
//! reading, and a re-fed bake (an ink edit) changes what the rule sees on
//! the next frame.
// r[verify game.ink.read]
// r[verify game.ink.feed]
use literate_eval::game::{Game, Input};

const SRC: &str = "use game;
struct W { hit: int, ready: int, w: px }
fn init() -> W { W { hit = 0, ready = 0, w = 0.0px } }
fn tick(w: W, i) -> W {
    let c = ink::color(\"Hill\", 5.0px, 1.0px);
    let hit = if c == \"green\" { 1 } else if c == \"red\" { 2 } else { 0 };
    let ready = if ink::ready(\"hill\") { 1 } else { 0 };
    W { hit, ready, w = ink::width(\"hill\") }
}
fn draw(w: W) {}
";

/// A `w`×`h` raster, transparent except row `row` (top-down) in `rgb`.
fn raster(w: usize, h: usize, row: usize, rgb: [u8; 3]) -> Vec<u8> {
    let mut px = vec![0u8; w * h * 4];
    for x in 0..w {
        let i = (row * w + x) * 4;
        px[i..i + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    px
}

fn read(g: &mut Game, path: &str) -> f64 {
    g.sample(&[path.to_string()])[0].unwrap_or(f64::NAN)
}

#[test]
fn a_game_reads_ink_the_host_feeds_and_sees_it_change() {
    let mut g = Game::compile(SRC).unwrap_or_else(|e| panic!("{e}"));
    assert!(g.ink_wanted().is_empty());
    g.feed_and_frame(Input::default(), vec![]).unwrap();
    assert_eq!(g.ink_wanted(), vec!["hill".to_string()], "a read asks for the bake, case-blind");
    assert_eq!(read(&mut g, "__w.ready"), 0.0, "nothing fed yet");
    assert_eq!(read(&mut g, "__w.hit"), 0.0, "no bake reads as paper");
    // 10×4, y down: sprite-local y=1 is row 1 from the top
    g.set_ink("hill", 10, 4, raster(10, 4, 1, [40, 170, 60])).unwrap();
    g.feed_and_frame(Input::default(), vec![]).unwrap();
    assert_eq!(read(&mut g, "__w.ready"), 1.0);
    assert_eq!(read(&mut g, "__w.hit"), 1.0, "green ink under the probe");
    assert_eq!(read(&mut g, "__w.w"), 10.0);
    // the ink is redrawn red one row down: the probe now sees paper
    g.set_ink("hill", 10, 4, raster(10, 4, 2, [230, 40, 40])).unwrap();
    g.feed_and_frame(Input::default(), vec![]).unwrap();
    assert_eq!(read(&mut g, "__w.hit"), 0.0);
    g.set_ink("hill", 10, 4, raster(10, 4, 1, [230, 40, 40])).unwrap();
    g.feed_and_frame(Input::default(), vec![]).unwrap();
    assert_eq!(read(&mut g, "__w.hit"), 2.0, "red ink under the probe");
    assert!(g.set_ink("hill", 10, 4, vec![0; 8]).is_err(), "a short buffer is refused");
}

// ── the shipped demo, headless ────────────────────────────────────────────

fn games_dir(name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
    std::fs::read_to_string(dir.join(name)).unwrap()
}

fn ink_hill() -> Game {
    let src = literate_eval::splice_includes(&games_dir("ink-hill.lina"), |inc| {
        Some(games_dir(&format!("{inc}.lina")))
    })
    .unwrap();
    Game::compile(&src).unwrap_or_else(|e| panic!("{e}"))
}

/// The `hill` frame (900×560) holding one 15 px stroke of `rgb` from
/// `(x0, y0)` to `(x1, y1)` in frame px, y down — what a pen line bakes to.
fn stroke_raster(rgb: [u8; 3], (x0, y0): (f64, f64), (x1, y1): (f64, f64)) -> Vec<u8> {
    let (w, h) = (900usize, 560usize);
    let mut px = vec![0u8; w * h * 4];
    let (dx, dy) = (x1 - x0, y1 - y0);
    let len2 = dx * dx + dy * dy;
    for row in 0..h {
        for col in 0..w {
            let (x, y) = (col as f64 + 0.5, row as f64 + 0.5);
            let t = (((x - x0) * dx + (y - y0) * dy) / len2).clamp(0.0, 1.0);
            let (ex, ey) = (x - (x0 + t * dx), y - (y0 + t * dy));
            if ex * ex + ey * ey <= 7.5 * 7.5 {
                let i = (row * w + col) * 4;
                px[i..i + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
        }
    }
    px
}

const GREEN: [u8; 3] = [47, 168, 79];
const RED: [u8; 3] = [226, 59, 59];

/// Run `frames` 60 Hz frames; the ball's `(x, y, top speed, rolls, bounces)`.
fn roll(g: &mut Game, frames: usize) -> (f64, f64, f64, f64, f64) {
    let inp = Input { dt: 1.0 / 60.0, ..Default::default() };
    for _ in 0..frames {
        g.feed_and_frame(inp.clone(), vec![]).unwrap();
    }
    let s: Vec<f64> = g
        .sample(&["w.b.x", "w.b.y", "w.top", "w.rolls", "w.bounces"].map(String::from))
        .into_iter()
        .map(|v| v.unwrap_or(f64::NAN))
        .collect();
    (s[0], s[1], s[2], s[3], s[4])
}

/// A drop onto a slope of `drop` px over the frame's width: the ball's
/// state after `frames` frames. The line starts 110 px below the frame's
/// top (450 px above its floor) and falls `drop` px to the right.
fn slope_run(drop: f64, frames: usize) -> (f64, f64, f64, f64, f64) {
    let mut g = ink_hill();
    roll(&mut g, 1); // the first read asks for the frame
    g.set_ink("hill", 900, 560, stroke_raster(GREEN, (0.0, 110.0), (900.0, 110.0 + drop))).unwrap();
    roll(&mut g, frames)
}

#[test]
fn the_demo_ball_rests_on_green_ink_and_a_steeper_hill_rolls_faster() {
    // held until the pixels arrive: no fall before the first feed
    let mut g = ink_hill();
    let (x, y, ..) = roll(&mut g, 10);
    assert_eq!((x, y), (120.0, 200.0), "the ball waits for the hill's pixels");

    // flat floor: the 560 px frame stands on the field's floor (y 760),
    // so its top is game y 200. The ball lands on the line (game y =
    // 200 + 110 - half the line - radius ≈ 289) and stays there, not
    // through it
    let (_, y, _, rolls, _) = slope_run(0.0, 120);
    assert!(rolls > 0.0, "touched the floor");
    assert!((275.0..300.0).contains(&y), "rests on the line, y = {y}");

    // a hand-drawn 6° slope still rolls: the contact normal comes from
    // the ink's edge, not from rim probes 15° apart (found in the browser:
    // the ball sat still on a pen line this shallow)
    let shallow = slope_run(90.0, 120);
    assert!(shallow.0 > 130.0, "rolls on a 6° slope, x = {}", shallow.0);
    let gentle = slope_run(150.0, 60);
    let steep = slope_run(400.0, 60);
    println!("ink-hill: 6° slope after 2 s x={:.0}; after 1 s: gentle x={:.0} top={:.0} px/s, steep x={:.0} top={:.0} px/s", shallow.0, gentle.0, gentle.2, steep.0, steep.2);
    assert!(gentle.0 > 130.0, "rolls downhill on the gentle slope, x = {}", gentle.0);
    assert!(
        steep.2 > gentle.2 * 1.3,
        "steeper ink rolls faster: top {} vs {}",
        steep.2,
        gentle.2
    );
}

#[test]
fn red_ink_is_a_wall_the_ball_bounces_off() {
    let mut g = ink_hill();
    roll(&mut g, 1);
    // a downhill green line into a red wall standing at frame x = 500
    let mut px = stroke_raster(GREEN, (0.0, 110.0), (900.0, 410.0));
    let wall = stroke_raster(RED, (500.0, 460.0), (500.0, 10.0));
    for (i, chunk) in wall.chunks(4).enumerate() {
        if chunk[3] > 0 {
            px[i * 4..i * 4 + 4].copy_from_slice(chunk);
        }
    }
    g.set_ink("hill", 900, 560, px).unwrap();
    let mut max_x: f64 = 0.0;
    let mut bounces = 0.0;
    for _ in 0..12 {
        let (x, _, _, _, b) = roll(&mut g, 15);
        max_x = max_x.max(x);
        bounces = f64::max(bounces, b);
    }
    assert!(bounces > 0.0, "bounced off the red ink");
    assert!(max_x < 40.0 + 500.0, "never crossed the wall, max x = {max_x}");
}
