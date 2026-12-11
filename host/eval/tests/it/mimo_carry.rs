//! `web/games/mimo.mimas` under the replay panel's ⇥ snapshot carry: a
//! checkpoint taken on one build resumes in an edited build by name
//! ([`Game::rebind`]), even when the edit moved code or registers.

use literate_eval::game::{Game, Input, Key};

fn mimo_src(edit: impl Fn(String) -> String) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
    let src = std::fs::read_to_string(dir.join("mimo.lina")).unwrap();
    let src = literate_eval::splice_includes(&src, |inc| {
        std::fs::read_to_string(dir.join(format!("{inc}.lina"))).ok()
    })
    .unwrap();
    let canned = r"id,kind,x,y,w,h\ns0,spawn,60,64,24,36\ng0,ground,40,100,400,20\nc0,coin,120,60,20,20\nflag,goal,300,36,12,64\n";
    edit(format!(
        "use std::polars::*;\nfn data(name: str) -> DataFrame! {{\n    std::polars::from_csv(\"{canned}\")!\n}}\n{src}"
    ))
}

fn grav(g: &'static str) -> impl Fn(String) -> String {
    move |s| s.replace("const GRAV = 1800.0", &format!("const GRAV = {g}"))
}

fn step(g: &mut Game, right: bool) {
    g.feed_and_frame(
        Input {
            dt: 1.0 / 60.0,
            held: if right {
                vec![Key::ArrowRight]
            } else {
                vec![]
            },
            ..Default::default()
        },
        vec![],
    )
    .unwrap();
}

fn run(src: &str, frames: usize) -> Game {
    let mut g = Game::compile(src).unwrap();
    for _ in 0..frames {
        step(&mut g, true);
    }
    g
}

const PATHS: [&str; 4] = ["w.px", "w.py", "w.vx", "w.t"];

fn sample(g: &mut Game) -> Vec<Option<f64>> {
    g.sample(&PATHS.map(String::from))
}

/// Carry the world at frame 20 of `from` into `to`, returning both sessions.
fn carry(from: &str, to: &str) -> (Game, Game, Result<literate_eval::game::Rebind, String>) {
    let mut old = run(from, 20);
    let snap = old.snapshot().unwrap();
    let mut new = Game::compile(to).unwrap();
    let r = new.rebind(&mut old, &snap);
    (old, new, r)
}

/// `GRAV = 0.0` folds `vy + GRAV * dt` away, and a top-level line ahead of
/// the loop moves the code and the registers the paused frames stand on,
/// the page's top level and game-kit's `game_loop`. (Includes splice
/// first, so an edit inside the page's fns alone no longer shifts a kit's
/// frames, hence the top-level line.) A positional restore resumes
/// mid-instruction; rebinding by name carries the world regardless.
#[test]
fn zero_gravity_rebinds_across_a_layout_change() {
    let zero_moved = |s: String| {
        grav("0.0")(s).replace(
            "game_loop(init(), tick, draw);",
            "let _moved = [1 2 3].len();\ngame_loop(init(), tick, draw);",
        )
    };
    let (base, zero) = (mimo_src(grav("1800.0")), mimo_src(zero_moved));
    assert_ne!(run(&base, 5).frame_sites(), run(&zero, 5).frame_sites());
    let (mut old, mut new, r) = carry(&base, &zero);
    let r = r.unwrap();
    assert!(r.carried > 0, "{r:?}");
    let want = sample(&mut old);
    assert!(
        want[0].is_some_and(|x| x > 60.0),
        "the player ran right: {want:?}"
    );
    assert_eq!(sample(&mut new), want);
    for _ in 0..30 {
        step(&mut new, false);
    }
    let after = sample(&mut new);
    assert!(
        after[3] > want[3],
        "time runs on in the edited build: {after:?}"
    );
}

/// A field the edit adds starts from the edited program's first frame; the
/// rest of the world carries.
#[test]
fn added_field_starts_from_the_first_frame() {
    let hp = |s: String| {
        s.replace(
            "won: bool, t: s, lv: [LRow],\n}",
            "won: bool, t: s, lv: [LRow], hp: int,\n}",
        )
        .replace(
            "won = false, t = 0.0s, lv }",
            "won = false, t = 0.0s, lv, hp = 3 }",
        )
        .replace("won = w.won, t, lv };", "won = w.won, t, lv, hp = w.hp };")
        .replace("won, t, lv = w.lv }", "won, t, lv = w.lv, hp = w.hp }")
    };
    let (base, more) = (mimo_src(|s| s), mimo_src(hp));
    assert_ne!(base, more);
    let (mut old, mut new, r) = carry(&base, &more);
    let r = r.unwrap();
    assert!(r.fresh.contains(&"W.hp".to_string()), "{r:?}");
    assert_eq!(sample(&mut new), sample(&mut old));
    assert_eq!(new.sample(&["w.hp".into()]), vec![Some(3.0)]);
    step(&mut new, true);
}

/// A function the paused world holds, renamed away, can't be matched. The
/// host replays from frame 0 instead.
#[test]
fn renamed_callback_refuses() {
    let renamed = |s: String| {
        s.replace("fn tick(", "fn step(")
            .replace("init(), tick,", "init(), step,")
    };
    let (base, other) = (mimo_src(|s| s), mimo_src(renamed));
    assert_ne!(base, other);
    let (_, _, r) = carry(&base, &other);
    assert!(r.is_err(), "{r:?}");
}

#[test]
fn sample_reads_dotted_paths_out_of_live_locals() {
    let mut g = run(&mimo_src(|s| s), 5);
    let got = g.sample(&[
        "w.py".into(),
        "w.px".into(),
        "w.score".into(),
        "nope".into(),
        "w.nope".into(),
    ]);
    assert!(got[0].is_some_and(f64::is_finite), "{got:?}");
    assert!(got[1].is_some_and(f64::is_finite), "{got:?}");
    assert_eq!(got[2], Some(0.0));
    assert_eq!(got[3], None);
    assert_eq!(got[4], None);
}
