use literate_eval::game::{Game, Input};
use literate_eval::GameOut;

/// `game::burst`'s `colors` arg must decode whether the list is literal
/// strings, `const` strings, or tuple-destructured `const`s. Array
/// literals may arrive as any of the VM's sequence shapes
/// (`Array`/`IntArray`/`FloatArray`), and `ColorList` must read them all.
#[test]
fn burst_colors_from_const() {
    let mut g = Game::compile(
        r##"
use game;
const G_(DEEP, BG, PANEL) = ("#0b1020", "#0f172a", "#1e293b");
const GOLD = "#ffd700";
while !game::quitting() {
    game::burst(10.0px, 10.0px, 5.0, 100.0px/s, 2.0px, 0.5s, 100.0px/s^2, ["#ff0000"]);
    game::burst(11.0px, 11.0px, 5.0, 100.0px/s, 2.0px, 0.5s, 100.0px/s^2, [GOLD]);
    game::burst(12.0px, 12.0px, 5.0, 100.0px/s, 2.0px, 0.5s, 100.0px/s^2, [G_PANEL]);
    game::burst(13.0px, 13.0px, 5.0, 100.0px/s, 2.0px, 0.5s, 100.0px/s^2, [GOLD, "#e2554a"]);
    game::burst(14.0px, 14.0px, 5.0, 100.0px/s, 2.0px, 0.5s, 100.0px/s^2, ["#f00", "#0f0"]);
    game::yield_frame();
}
"##,
    )
    .unwrap();
    g.feed_and_frame(Input::default(), vec![]).unwrap();
    let out = g.take_out();
    let colors: Vec<Vec<[u8; 4]>> = out
        .iter()
        .map(|o| match o {
            GameOut::Burst(b) => b.colors.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        colors,
        vec![
            vec![[255, 0, 0, 255]],
            vec![[255, 215, 0, 255]],
            vec![[30, 41, 59, 255]],
            vec![[255, 215, 0, 255], [226, 85, 74, 255]],
            vec![[255, 0, 0, 255], [0, 255, 0, 255]],
        ]
    );
}
