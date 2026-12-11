//! HC3: the shipped `hypercard` page, an address-book stack in Nina.
//! Each button carries its own script (HC2): `next ▶` and `◀ prev` step
//! through the records, `new card` adds one. A field edit writes the
//! person back through the page's `changed` handler. State lives in
//! the cards: text and properties.
// r[verify page.on.run]
// r[verify page.card.script]

use literate_eval::pagemod::{dispatch, with_card_scripts, Card, Msg, PageEv};
use serde_json::{json, Value};

fn read(rel: &str) -> String {
    std::fs::read_to_string(format!("{}/../web/games/{rel}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn card(id: &str, kind: &str, text: &str, name: &str) -> Card {
    let mut c = Card { id: id.into(), kind: kind.into(), text: text.into(), h: 40.0, ..Card::default() };
    if !name.is_empty() {
        c.props.insert("name".into(), name.into());
    }
    c
}

fn stack() -> Vec<Card> {
    let mut rec = card("rec", "markdown", "Ada Lovelace | 555-0101 | London\nGrace Hopper | 555-0102 | Arlington\nAlan Turing | 555-0103 | Wilmslow", "records");
    rec.props.insert("at".into(), "0".into());
    vec![
        rec,
        card("where", "markdown", "card 1 of 3", "where"),
        card("f1", "field", "Ada Lovelace", "name"),
        card("f2", "field", "555-0101", "phone"),
        card("f3", "field", "London", "city"),
        card("prev", "button", "◀ prev", ""),
        card("next", "button", "next ▶", ""),
        card("new", "button", "new card", ""),
    ]
}

/// The page's spliced program: its code, then each button's script in
/// its own region, the way the web assembles it.
fn src() -> String {
    let (n, p, w) = (read("hypercard/next.lina"), read("hypercard/prev.lina"), read("hypercard/new.lina"));
    let page = literate_eval::splice_includes(&read("hypercard.lina"), |name| std::fs::read_to_string(format!("{}/../web/games/{name}.lina", env!("CARGO_MANIFEST_DIR"))).ok())
        .unwrap_or_else(|m| panic!("missing includes {m:?}"));
    with_card_scripts(&page, &[("prev", p.as_str()), ("next", n.as_str()), ("new", w.as_str())])
}

/// Apply the ops to the cards, the way the host would.
fn apply(cards: &mut [Card], ops: &[Value]) {
    for op in ops {
        let id = op["card"].as_str().unwrap();
        let c = cards.iter_mut().find(|c| c.id == id).unwrap_or_else(|| panic!("no card {id}"));
        match op["op"].as_str().unwrap() {
            "write" => c.text = op["text"].as_str().unwrap().into(),
            "prop" => {
                c.props.insert(op["key"].as_str().unwrap().into(), op["value"].as_str().unwrap().into());
            }
            other => panic!("unexpected op {other}"),
        }
    }
}

fn click(cards: &mut Vec<Card>, target: &str) {
    let msg = Msg { name: "click".into(), target: target.into(), ev: Some(PageEv { kind: "click".into(), ..PageEv::default() }) };
    let out = dispatch(&src(), cards.clone(), &msg);
    assert_eq!(out.fault, None, "{out:?}");
    assert_eq!(out.region, format!("card-{target}"), "the button's own script answers");
    apply(cards, &out.ops);
}

fn text(cards: &[Card], id: &str) -> String {
    cards.iter().find(|c| c.id == id).unwrap().text.clone()
}

#[test]
fn the_page_compiles() {
    if let Err(e) = literate_eval::manifest::manifest(&src()) {
        panic!("{e}");
    }
}

#[test]
fn next_and_prev_step_through_the_records() {
    let mut cards = stack();
    click(&mut cards, "next");
    assert_eq!(text(&cards, "f1"), "Grace Hopper");
    assert_eq!(text(&cards, "f3"), "Arlington");
    assert_eq!(text(&cards, "where"), "card 2 of 3");
    click(&mut cards, "next");
    click(&mut cards, "next");
    assert_eq!(text(&cards, "f1"), "Ada Lovelace", "wraps around");
    click(&mut cards, "prev");
    assert_eq!(text(&cards, "f1"), "Alan Turing");
    assert_eq!(cards[0].props["at"], "2");
}

#[test]
fn new_card_adds_an_empty_record() {
    let mut cards = stack();
    click(&mut cards, "new");
    assert_eq!(text(&cards, "f1"), "");
    assert_eq!(text(&cards, "where"), "card 4 of 4");
    assert_eq!(text(&cards, "rec").lines().count(), 4);
    assert_eq!(cards[0].props["at"], "3");
}

#[test]
fn a_field_edit_writes_the_record_back() {
    let mut cards = stack();
    cards.iter_mut().find(|c| c.id == "f2").unwrap().text = "555-9999".into();
    let msg = Msg { name: "changed".into(), target: "f2".into(), ev: None };
    let out = dispatch(&src(), cards.clone(), &msg);
    assert_eq!(out.fault, None, "{out:?}");
    assert_eq!(out.ops, vec![json!({"op": "write", "card": "rec", "text": "Ada Lovelace | 555-9999 | London\nGrace Hopper | 555-0102 | Arlington\nAlan Turing | 555-0103 | Wilmslow"})]);
}

/// The HyperCard test: the `next ▶` button and its script, alone on
/// another stack with the same card names, still steps that stack.
#[test]
fn a_copied_button_still_works_on_another_stack() {
    let mut rec = card("r9", "markdown", "Ann | 1 | X\nBob | 2 | Y", "records");
    rec.props.insert("at".into(), "0".into());
    let mut cards = vec![rec, card("n9", "field", "Ann", "name"), card("copy", "button", "next ▶", "")];
    let src = with_card_scripts("let unrelated = 1;\n", &[("copy", read("hypercard/next.lina").as_str())]);
    let msg = Msg { name: "click".into(), target: "copy".into(), ev: None };
    let out = dispatch(&src, cards.clone(), &msg);
    assert_eq!(out.fault, None, "{out:?}");
    apply(&mut cards, &out.ops);
    assert_eq!(text(&cards, "n9"), "Bob");
}

#[test]
fn a_click_on_a_field_runs_no_script() {
    let msg = Msg { name: "click".into(), target: "f1".into(), ev: None };
    let out = dispatch(&src(), stack(), &msg);
    assert_eq!(out.fault, None);
    assert!(out.ops.is_empty() && out.handled.is_empty(), "{out:?}");
}

/// HC3's last clause: `button` and `field` are kinds the shipped kit
/// defines (H10), drawn by its face fns; the host table has no `button`.
// r[verify page.kind.defined]
#[test]
fn the_kit_defines_button_and_field() {
    let f = literate_eval::pagemod::faces(&src(), stack());
    assert_eq!(f.fault, None, "{f:?}");
    let kinds: Vec<(&str, bool)> = f.kinds.iter().map(|k| (k.kind.as_str(), k.clicks)).collect();
    assert_eq!(kinds, vec![("button", true), ("field", false)]);
    assert_eq!(f.kinds[0].region, "hypercard-kit");
    let next = f.faces.get("next").expect("the next button has a face").to_string();
    assert!(next.contains("next ▶"), "{next}");
    let name = f.faces.get("f1").expect("a field has a face").to_string();
    assert!(name.contains("Ada Lovelace"), "{name}");
}
