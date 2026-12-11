//! What a use of a `const` table costs, in ops a frame.
//!
//! A `const` is one value, read-only all the way down (mimas
//! `mimas.const.frozen`, `mimas.const.shared`): it is built once when the
//! program starts, and every use reads it. Before that, a use built a
//! fresh copy, and a read of one field built the whole table: eval world's
//! first icon menu read a const table in a loop and cost 74,000 ops a
//! frame.
//!
//! These limits fail if a use of a const starts to build it again.

use literate_eval::game::{Game, Input};

const TABLE: &str = r#"
use game;
struct B { tool: int, icon: str, row: int, ready: bool }
struct Box { w: float, h: float, rows: int }
const WELL = Box { w = 33.0, h = 44.0, rows = 20 };
const MENU = [
    B { tool = 0, icon = "a", row = 0, ready = true }, B { tool = 1, icon = "b", row = 0, ready = false },
    B { tool = 2, icon = "c", row = 0, ready = true }, B { tool = 3, icon = "d", row = 0, ready = true },
    B { tool = 4, icon = "e", row = 0, ready = true }, B { tool = 5, icon = "f", row = 0, ready = true },
    B { tool = 6, icon = "g", row = 0, ready = true }, B { tool = 7, icon = "h", row = 0, ready = true },
    B { tool = 8, icon = "i", row = 0, ready = true }, B { tool = 9, icon = "j", row = 0, ready = true },
    B { tool = 10, icon = "k", row = 0, ready = false }, B { tool = 11, icon = "l", row = 0, ready = false },
    B { tool = 12, icon = "m", row = 0, ready = true }, B { tool = 13, icon = "n", row = 0, ready = true },
    B { tool = 14, icon = "o", row = 1, ready = false }, B { tool = 15, icon = "p", row = 1, ready = true },
    B { tool = 16, icon = "q", row = 1, ready = false }, B { tool = 17, icon = "r", row = 1, ready = true },
    B { tool = 18, icon = "s", row = 1, ready = false },
];
let total = 0;
while !game::quitting() {
    let n = 0;
    BODY
    total += n;
    game::yield_frame();
}
"#;

/// Mean ops a frame of the table program with `body` as its frame.
fn cost(body: &str) -> u64 {
    let mut g = Game::compile(&TABLE.replace("BODY", body)).unwrap();
    let input = Input {
        dt: 1.0 / 60.0,
        ..Default::default()
    };
    for _ in 0..3 {
        g.feed_and_frame(input.clone(), vec![]).unwrap();
    }
    let before = g.steps;
    for _ in 0..20 {
        g.feed_and_frame(input.clone(), vec![]).unwrap();
    }
    (g.steps - before) / 20
}

// r[verify lina.const.read]
#[test]
fn a_field_read_on_a_const_table_is_cheap() {
    // 19 buttons, two field reads each.
    let reads = cost("for i in 0 .. 19 { n += MENU[i].row; if MENU[i].ready { n += 1; } }");
    // The same loop over a list bound once: what a stored table costs.
    let bound = cost("let m = MENU; for i in 0 .. 19 { n += m[i].row; if m[i].ready { n += 1; } }");
    // A struct const: three field reads a pass.
    let fields = cost("for i in 0 .. 19 { n += WELL.rows; if WELL.w < WELL.h { n += 1; } }");
    println!("const table: field reads {reads}, bound once {bound}, struct fields {fields} ops a frame");
    // Before the compiler change each read built all 19 buttons: about
    // 1,900 ops a frame for the first loop.
    assert!(reads < 400, "`MENU[i].row` costs {reads} ops a frame for 19 buttons");
    assert!(reads <= bound + 150, "a read costs more than a bound list: {reads} against {bound}");
    assert!(fields < 300, "`WELL.rows` costs {fields} ops a frame for 19 passes");
}

// r[verify lina.const.shared]
#[test]
fn a_const_element_taken_whole_is_cheap() {
    // `let b = MENU[i]` reads the one stored table: no button is built.
    // It was 1,399 ops a frame for 19 buttons when each use built the table.
    let whole = cost("for i in 0 .. 19 { let b = MENU[i]; n += b.row; }");
    // The table handed whole to a loop, and its length.
    let each = cost("for b in MENU { n += b.row; }");
    let len = cost("for i in 0 .. 19 { n += MENU.len(); }");
    println!("const table: element whole {whole}, for-each {each}, len {len} ops a frame");
    assert!(whole < 300, "`let b = MENU[i]` costs {whole} ops a frame for 19 buttons");
    assert!(each < 300, "`for b in MENU` costs {each} ops a frame for 19 buttons");
    assert!(len < 300, "`MENU.len()` costs {len} ops a frame for 19 passes");
}

// r[verify lina.const.frozen]
#[test]
fn a_write_to_a_const_stops_the_game_with_the_reason() {
    let mut g = Game::compile(&TABLE.replace("BODY", "let b = MENU[0]; b.row = 5;")).unwrap();
    let input = Input {
        dt: 1.0 / 60.0,
        ..Default::default()
    };
    let err = g.feed_and_frame(input, vec![]).unwrap_err();
    assert!(err.contains("cannot change a constant"), "{err}");
}
