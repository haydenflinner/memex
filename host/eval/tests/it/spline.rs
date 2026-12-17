//! `Spline`. The S9 interpolating spline as a game value: pathing
//! (`at`/`at_dist`/`tangent`/`closest`/`progress`), drawing (`pts` into
//! `game::path`), and easing (`value_at` on (input, output) knots).
// r[verify game.spline]
// r[verify game.spline.geom]
// r[verify game.spline.ease]
// r[verify program.livelit.spline]

use literate_eval::{run_source, splice_includes, DrawPrim, Session};

const IMG: &str = include_str!("../../../web/games/img.lina");

/// The queries a pathing game asks: position, heading, length,
/// nearest-point, progress. All over normalized arc length.
#[test]
fn spline_geometry_queries() {
    let page = r##"use game;

let s = Spline::new([Vec2::new(0.0, 0.0), Vec2::new(50.0, 40.0), Vec2::new(100.0, 0.0)], false)!

check s.knots.len() == 3
check s.at(0.0).x.abs() < 0.01 && s.at(0.0).y.abs() < 0.01
check (s.at(1.0).x - 100.0).abs() < 0.01 && s.at(1.0).y.abs() < 0.01
check s.len() > 100.0 && s.len() < 140.0
check (s.tangent(0.5).len() - 1.0).abs() < 0.01
check s.closest(Vec2::new(50.0, 0.0)).dist(Vec2::new(50.0, 40.0)) < 8.0
check s.progress(Vec2::new(0.0, 0.0)) < 0.05 && s.progress(Vec2::new(100.0, 0.0)) > 0.95
check s.at_dist(0.0).dist(s.at(0.0)) < 0.01
"##;
    let report = run_source(page);
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    for r in &report.results {
        assert!(r.ok, "{}", r.message);
    }
    assert!(report.results.len() >= 8);
}

/// A closed spline returns knot zero at `t = 1` and keeps interpolating
/// through the wrap.
#[test]
fn spline_closed_loops() {
    let page = r##"use game;

let s = Spline::new([Vec2::new(0.0, 0.0), Vec2::new(60.0, -20.0), Vec2::new(60.0, 40.0)], true)!

check s.at(0.0).dist(s.at(1.0)) < 0.01
check s.len() > 150.0
"##;
    let report = run_source(page);
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    for r in &report.results {
        assert!(r.ok, "{}", r.message);
    }
}

/// `Spline::new` raises on degenerate knots, `absolve` catches the
/// raise into a fallback spline (the handler must return a `Spline`),
/// and `!` unwraps to a fault naming the reason.
#[test]
fn spline_new_rejects_degenerate_knots() {
    let empty = "Spline { knots = [], closed = false }";
    let page = format!(
        r##"use game;

let one = Spline::new([Vec2::new(0.0, 0.0)], false) absolve |e| {{ {empty} }}
let dup = Spline::new([Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)], false) absolve |e| {{ {empty} }}
let pair = Spline::new([Vec2::new(0.0, 0.0), Vec2::new(5.0, 5.0)], true) absolve |e| {{ {empty} }}
let good = Spline::new([Vec2::new(0.0, 0.0), Vec2::new(50.0, 40.0)], false) absolve |e| {{ {empty} }}

check one.knots.len() == 0
check dup.knots.len() == 0
check pair.knots.len() == 0
check good.knots.len() == 2
"##
    );
    let report = run_source(&page);
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    for r in &report.results {
        assert!(r.ok, "{}", r.message);
    }

    // The raise carries the reason. `!` surfaces it as the fault.
    let page = r##"use game;
let s = Spline::new([Vec2::new(0.0, 0.0)], false)!
check true
"##;
    let report = run_source(page);
    assert!(
        report
            .top_level_error
            .as_ref()
            .is_some_and(|e| e.contains("at least 2 distinct knots")),
        "{:?}",
        report.top_level_error
    );
}

/// `value_at` on knots authored as (input, output) keys is the easing
/// read: a smooth curve through keyframes, queried by input.
#[test]
fn spline_value_at_is_the_easing_read() {
    let page = r##"use game;

// ease-out-ish keys: fast rise early, flat at the end
let ease = Spline::new([Vec2::new(0.0, 0.0), Vec2::new(0.5, 0.9), Vec2::new(1.0, 1.0)], false)!

check ease.value_at(0.0).abs() < 0.01
check (ease.value_at(1.0) - 1.0).abs() < 0.01
check ease.value_at(-1.0) == 0.0 && ease.value_at(2.0) == 1.0
check ease.value_at(0.25) > 0.3 && ease.value_at(0.25) < 0.9
check ease.value_at(0.75) > 0.9
"##;
    let report = run_source(page);
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    for r in &report.results {
        assert!(r.ok, "{}", r.message);
    }
}

/// `s.pts(n)` feeds `game::path`. The draw prim carries the resampled
/// polyline.
#[test]
fn spline_pts_draws_through_game_path() {
    let src = r##"use game;

let s = Spline::new([Vec2::new(0.0, 0.0), Vec2::new(50.0, 40.0), Vec2::new(100.0, 0.0)], false)!
while !game::quitting() {
    game::path(s.pts(16), false, "", "#fff", 2.0px);
    game::yield_frame();
}
"##;
    let mut session = Session::compile(src).unwrap();
    assert!(!session.step_frame().unwrap());
    assert!(session.game_yielded());
    let prims = session.take_prims();
    let [DrawPrim::Path { points, closed, .. }] = prims.as_slice() else {
        panic!("expected one path prim, got {prims:?}")
    };
    assert!(!closed);
    assert_eq!(points.len(), 17);
    assert_eq!(points[0], (0.0, 0.0));
    assert!((points[16].0 - 100.0).abs() < 0.01);
}

/// `game::path` declares `[(px→, px↑)]`: `[[float]]` points fail the
/// type check, axis-swapped or axisless tuples fail the dims check, and
/// untagged `px` pairs adopt the slots. The same axis tags guard every
/// draw call's `x`/`y`.
// r[verify lina.unit.nested] r[verify game.coords]
#[test]
fn path_points_are_axis_typed_tuples() {
    let wrap = |body: &str| {
        format!(
            "use game;\nwhile !game::quitting() {{\n    {body}\n    game::yield_frame();\n}}"
        )
    };
    // a `[[float]]` shape is a type error, not a dims one
    let report = run_source(&wrap(
        "game::path([[1.0, 2.0], [3.0, 4.0]], false, \"\", \"#fff\", 2.0px);",
    ));
    assert!(
        report.compile_error.is_some(),
        "[[float]] points should be rejected"
    );
    // axis-swapped tuple members fail the nested dims check
    let report = run_source(&wrap(
        "game::path([(1.0px↑, 2.0px)], false, \"\", \"#fff\", 2.0px);",
    ));
    let err = format!("{:?}", report.compile_error);
    assert!(report.compile_error.is_some() && err.contains("along x"), "{err}");
    // dimensionless floats don't adopt px either — units are spelled
    let report = run_source(&wrap(
        "game::path([(1.0, 2.0px)], false, \"\", \"#fff\", 2.0px);",
    ));
    let err = format!("{:?}", report.compile_error);
    assert!(report.compile_error.is_some() && err.contains("plain number"), "{err}");
    // untagged `px` adopts each slot's axis — compiles and draws
    let report = run_source(&wrap(
        "game::path([(1.0px, 2.0px), (3.0px, 4.0px)], false, \"\", \"#fff\", 2.0px);",
    ));
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    // a signed element inside a composite can't be converted
    // element-wise — the call rejects rather than wholesale-negating.
    // The point slot is `(px→, px↓)` (y-down since d0fc7e206), so the
    // element that needs converting points up.
    let report = run_source(&wrap(
        "game::path([(1.0px, 2.0px), (3.0px, 4.0px↑)], false, \"\", \"#fff\", 2.0px);",
    ));
    let err = format!("{:?}", report.compile_error);
    assert!(
        report.compile_error.is_some() && err.contains("signed elements"),
        "{err}"
    );
    // a draw call's `x`/`y` refuse a swap
    let report = run_source(&wrap(
        "let y: px↕ = 10.0px;\n    game::rect(y, 10.0px, 8.0px, 8.0px, \"#fff\", \"\", 0.0px);",
    ));
    let err = format!("{:?}", report.compile_error);
    assert!(report.compile_error.is_some() && err.contains("along y"), "{err}");
}

/// A `Spline { knots, closed }` literal is the same value
/// `Spline::new` builds. Knots are the whole state.
#[test]
fn spline_literal_round_trips() {
    let page = r##"use game;

let a = Spline::new([Vec2::new(0.0, 0.0), Vec2::new(50.0, 40.0), Vec2::new(100.0, 0.0)], false)!
let b = Spline { knots = [Vec2::new(0.0, 0.0), Vec2::new(50.0, 40.0), Vec2::new(100.0, 0.0)], closed = false }

check a == b
check (a.len() - b.len()).abs() < 0.001
"##;
    let report = run_source(page);
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    for r in &report.results {
        assert!(r.ok, "{}", r.message);
    }
}

/// `use "img"` gives `Spline` the draw/drag pacts: the curve plus a
/// `Poke` handle per knot, a `Vary` spec on a knot press, and `vary`
/// rebuilding the knot list. The knot-drag livelit.
#[test]
fn spline_img_draw_and_knot_drag() {
    let page = r##"use "img";
use game;

let s = Spline::new([Vec2::new(0.0, 0.0), Vec2::new(50.0, 40.0), Vec2::new(100.0, 0.0)], false)!

// draw: one Path for the curve + one Poke handle per knot
let img = s.draw()
check img.len() == 4
let path_ok = match img[0] { Img::Path { points, closed, .. } => !closed && points.len() == 49, _ => false }
let poke_ok = match img[2] { Img::Poke { on, .. } => on == "knot1", _ => false }
check path_ok && poke_ok

// a press on knot1 varies that knot; anywhere else the value stays
let spec = s.drag(LitEv { on = "knot1", kind = Gesture::Down, x = 0.0px, y = 0.0px, dx = 0.0px, dy = 0.0px })
let spec_ok = match spec { DragSpec::Vary { on, at, .. } => on == "knot1" && at == [50.0, 40.0], _ => false }
check spec_ok
let still = s.drag(LitEv { on = "nothing", kind = Gesture::Down, x = 0.0px, y = 0.0px, dx = 0.0px, dy = 0.0px })
let still_ok = match still { DragSpec::To(_) => true, _ => false }
check still_ok

// vary moves just knot1, the drop's write-back state
let moved = s.vary(VaryAt { on = "knot1", p = [60.0, 60.0] })
check moved.knots[1].x == 60.0 && moved.knots[1].y == 60.0
check moved.knots[0].x == 0.0 && moved.knots[2].x == 100.0
check moved.closed == s.closed
"##;
    let src = splice_includes(page, |n| {
        n.eq_ignore_ascii_case("img").then(|| IMG.to_string())
    })
    .unwrap();
    let report = run_source(&src);
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    for r in &report.results {
        assert!(r.ok, "{}", r.message);
    }
}
