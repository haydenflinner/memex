//! Debug: what do the live frames' locals look like on a clash page?

use literate_eval::game::{Game, Input};

#[test]
fn dump_locals() {
    let own = include_str!("../../../web/games/clash.lina");
    let src = literate_eval::splice_includes(own, crate::shipped).unwrap();
    let mut g = Game::compile(&src).unwrap();
    g.feed_and_frame(Input::default(), vec![]).unwrap();
    for (i, f) in g.vm.frames().iter().enumerate() {
        eprintln!(
            "frame {i} {:?} locals: {:?}",
            f.function_name,
            f.locals_inspect.iter().map(|(n, _)| n).collect::<Vec<_>>()
        );
    }
    let f = g.vm.frames().pop().unwrap();
    let (_, w) = f.locals_inspect.iter().find(|(n, _)| n == "w").unwrap();
    eprintln!("w inspect: {w:?}");
}
