//! The `sequencer` kind (owner's item after the paint papercuts): a step
//! sequencer defined in Nina by the shipped `seq-kit`. Each seq card
//! draws its grid as a face, a click on a cell rewrites its text through
//! `page::write`, and the `seq` page's game reads the cards.
// r[verify page.kind.defined]

use literate_eval::pagemod::{dispatch, faces, Card, Msg, PageEv};
use serde_json::json;

fn read(rel: &str) -> String {
    std::fs::read_to_string(format!("{}/../web/games/{rel}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn src() -> String {
    literate_eval::splice_includes(&read("seq.lina"), |name| std::fs::read_to_string(format!("{}/../web/games/{name}.lina", env!("CARGO_MANIFEST_DIR"))).ok())
        .unwrap_or_else(|m| panic!("missing includes {m:?}"))
}

fn seq_card(id: &str, name: &str, text: &str, y: f64) -> Card {
    let mut c = Card { id: id.into(), kind: "sequencer".into(), text: text.into(), x: 0.0, y, w: 300.0, h: 92.0, ..Card::default() };
    c.props.insert("name".into(), name.into());
    c
}

fn cards() -> Vec<Card> {
    vec![
        seq_card("d", "drums", "bd ~ sd ~ bd ~ sd ~ /*.late(0.125)*/", 0.0),
        seq_card("b", "bass", "c2 ~ ~ c2 ~ ~ g1 ~", 200.0),
    ]
}

#[test]
fn seq_cards_draw_their_grids() {
    let out = faces(&src(), cards());
    assert_eq!(out.fault, None);
    assert!(out.kinds.iter().any(|k| k.kind == "sequencer" && k.clicks), "{:?}", out.kinds);
    let rects = |id: &str| out.faces.get(id).map(|f| f.as_array().unwrap().iter().filter(|p| p["kind"] == "rect").count()).unwrap_or(0);
    // backdrop + 2 rows × 8 steps + a chip
    assert_eq!(rects("d"), 18, "{:?}", out.faces.get("d"));
    assert_eq!(rects("b"), 17);
}

#[test]
fn a_click_on_a_cell_toggles_its_step() {
    // bass: c2 row, step 1, in face units (8 pad + 56 label + 22 per step,
    // 8 pad + 22 per row), mapped onto the card as the face is fitted
    let (fw, k) = (8.0 * 2.0 + 56.0 + 8.0 * 22.0, 300.0);
    let scale = k / (fw + 8.0);
    let (fx, fy) = (8.0 + 56.0 + 22.0 * 1.5, 8.0 + 5.0);
    let ev = PageEv { kind: "click".into(), x: (fx + 4.0) * scale, y: 200.0 + (fy + 4.0) * scale, ..PageEv::default() };
    let out = dispatch(&src(), cards(), &Msg { name: "click".into(), target: "b".into(), ev: Some(ev) });
    assert_eq!(out.fault, None);
    assert_eq!(out.ops, vec![json!({"op": "write", "card": "b", "text": "c2 c2 ~ c2 ~ ~ g1 ~"})]);
    // a card away from the origin, as the web lays it out
    let mut cs = cards();
    cs[1].x = 1060.0;
    cs[1].y = 4420.0;
    cs[1].h = 111.0;
    let ev = PageEv { kind: "click".into(), x: 1060.0 + (8.0 + 56.0 + 22.0 * 0.5 + 4.0) * scale, y: 4420.0 + (8.0 + 5.0 + 4.0) * scale, ..PageEv::default() };
    let out = dispatch(&src(), cs, &Msg { name: "click".into(), target: "b".into(), ev: Some(ev) });
    assert_eq!(out.ops, vec![json!({"op": "write", "card": "b", "text": "~ ~ ~ c2 ~ ~ g1 ~"})], "{out:?}");
}
