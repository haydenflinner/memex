//! `page::` (H7) and the message path (HC1): a page reads and rewrites
//! its own cards by id, and `@on` handlers answer messages in path
//! order, page first, then each kit, with `pass()` sending one on.

use literate_eval::pagemod::{dispatch, run, Card, Msg, PageEv};
use serde_json::json;

fn cards() -> Vec<Card> {
    vec![
        Card { id: "a1".into(), kind: "code".into(), text: "// code".into(), y: 0.0, h: 40.0, ..Card::default() },
        Card { id: "b2".into(), kind: "markdown".into(), text: "total\n0".into(), y: 60.0, h: 40.0, ..Card::default() },
        Card { id: "c3".into(), kind: "button".into(), text: "add one".into(), y: 120.0, h: 30.0, ..Card::default() },
    ]
}

/// Card coordinates are sheet units, y down: a bare number, a drawing
/// `px` value and a value that points up at a `↓` slot are compile
/// errors. A computed value with no direction reads its positive end,
/// and down is positive (y-down since d0fc7e206), so it moves the card
/// down. A card's own `y` goes back in as it came out.
// r[verify page.sheet-units]
#[test]
fn card_coordinates_are_sheet_units() {
    let refused = |src: &str| run(src, cards()).fault.unwrap_or_else(|| panic!("compiled: {src}"));
    let bare = refused("page::move(\"b2\", 10.0, 20.0);\n");
    assert!(bare.contains("sheet"), "{bare}");
    let px = refused("page::move(\"b2\", 10.0px, 20.0px);\n");
    assert!(px.contains("sheet") && px.contains("px"), "{px}");
    let up = refused("let h = page::card(\"b2\")!.h;\npage::move(\"b2\", 0.0sheet, h↑);\n");
    assert!(up.contains("↓"), "{up}");
    let undirected = run(
        "let h = page::card(\"b2\")!.h;\npage::move(\"b2\", 0.0sheet, h * 2.0);\n",
        cards(),
    );
    assert_eq!(undirected.fault, None);
    assert_eq!(
        undirected.ops,
        vec![json!({"op": "move", "card": "b2", "x": 0.0, "y": 80.0})]
    );
    let out = run("let c = page::card(\"b2\")!;\npage::move(c.id, c.x + 5.0sheet, c.y + c.h↓);\n", cards());
    assert_eq!(out.fault, None);
    assert_eq!(out.ops, vec![json!({"op": "move", "card": "b2", "x": 5.0, "y": 100.0})]);
}

/// A page lists its cards and rewrites one by id, with no `use host`.
// r[verify page.mod.ops]
// r[verify page.mod.cards]
#[test]
fn a_page_lists_and_rewrites_its_own_cards() {
    let src = r#"
let all = page::cards();
let n = all.len();
for c in all {
    if c.kind == "markdown" {
        page::write(c.id, f"{c.name}\n{n} cards");
    }
}
let id = page::insert("markdown", "made", null, null);
page::move(id, 10.0sheet, 300.0sheet);
let c = page::card(id)!;
page::write("b2", f"{c.x.to(1sheet)} {c.y.to(1sheet)}");
page::rekind("c3", "code");
page::delete("a1");
"#;
    let out = run(src, cards());
    assert_eq!(out.fault, None);
    assert_eq!(
        out.ops,
        vec![
            json!({"op": "write", "card": "b2", "text": "total\n3 cards"}),
            json!({"op": "insert", "kind": "markdown", "text": "made", "id": "new:1"}),
            json!({"op": "move", "card": "new:1", "x": 10.0, "y": 300.0}),
            json!({"op": "write", "card": "b2", "text": "10.0 300.0"}),
            json!({"op": "rekind", "card": "c3", "kind": "code"}),
            json!({"op": "delete", "card": "a1"}),
        ]
    );
}

/// A later read in the same run sees an earlier write.
#[test]
fn a_read_after_a_write_sees_it() {
    let src = "page::write(\"b2\", \"x\");\nlet t = page::card(\"b2\")!.text;\npage::write(\"c3\", t);\n";
    let out = run(src, cards());
    assert_eq!(out.fault, None);
    assert_eq!(out.ops[1], json!({"op": "write", "card": "c3", "text": "x"}));
}

fn click(target: &str) -> Msg {
    Msg { name: "click".into(), target: target.into(), ev: Some(PageEv { kind: "click".into(), ..PageEv::default() }) }
}

/// A page's `@on fn click` rewrites another card's text (HC1).
// r[verify page.on.run]
#[test]
fn a_page_click_handler_rewrites_another_card() {
    let src = r#"
fn click(me: page::Card, ev: page::PageEv) @on {
    let t = page::card("b2")!;
    let n = t.text.lines()[1].to_int() ?? 0;
    page::write("b2", f"total\n{n + 1}");
}
"#;
    let out = dispatch(src, cards(), &click("c3"));
    assert_eq!(out.fault, None);
    assert_eq!(out.handled, "click");
    assert_eq!(out.region, "");
    assert_eq!(out.ops, vec![json!({"op": "write", "card": "b2", "text": "total\n1"})]);
}

/// The handler gets the target card first.
#[test]
fn the_handler_gets_its_target() {
    let src = "fn click(me: page::Card, ev: page::PageEv) @on { page::write(me.id, f\"hit {me.text} by {ev.kind}\"); }\n";
    let out = dispatch(src, cards(), &click("c3"));
    assert_eq!(out.fault, None);
    assert_eq!(out.ops, vec![json!({"op": "write", "card": "c3", "text": "hit add one by click"})]);
}

/// A kit's handler runs when the page has none (level 4).
// r[verify page.on.path]
#[test]
fn a_kits_handler_runs_when_the_page_has_none() {
    let src = "//# page: kit\nfn click(me: page::Card) @on { page::write(me.id, \"kit\"); }\n\n//# page: \nlet x = 1;\n";
    let out = dispatch(src, cards(), &click("c3"));
    assert_eq!(out.fault, None);
    assert_eq!(out.handled, "click");
    assert_eq!(out.region, "kit");
    assert_eq!(out.ops, vec![json!({"op": "write", "card": "c3", "text": "kit"})]);
}

/// The page's handler comes before a kit's, and `pass()` sends the
/// message on. Distinct names stand in for the same name until regions
/// are namespaces (C2): the page answers `key`, the kit answers `key` too
/// under its region once C2 lands.
// r[verify page.on.pass]
#[test]
fn pass_sends_the_message_on() {
    let src = "//# page: kit\nfn open_page() @on { page::write(\"b2\", \"kit\"); }\n\n//# page: \nfn close_page() @on { page::write(\"b2\", \"page\"); pass(); }\n";
    let msg = |n: &str| Msg { name: n.into(), ..Msg::default() };
    let out = dispatch(src, cards(), &msg("close_page"));
    assert_eq!(out.fault, None);
    assert_eq!(out.passed, vec!["close_page".to_string()]);
    assert_eq!(out.handled, "");
    let out = dispatch(src, cards(), &msg("open_page"));
    assert_eq!(out.handled, "open_page");
    assert_eq!(out.region, "kit");
}

/// No handler: nothing runs, nothing faults (the host command table is
/// next on the path).
#[test]
fn no_handler_falls_through() {
    let out = dispatch("let x = 1;\n", cards(), &click("c3"));
    assert_eq!(out, Default::default());
}

/// A fault shows with the handler that raised it.
#[test]
fn a_fault_names_its_handler() {
    let out = dispatch("fn click(me: page::Card) @on { let x = [1][5]; }\n", cards(), &click("c3"));
    assert_eq!(out.handled, "click");
    assert!(out.fault.is_some());
}

/// The generated `let page = Page {..}` binding of a page with named
/// cards (spec `page.cards`) and the `page::` module live side by side.
/// Since C2 a `::` head never resolves to a `let`.
#[test]
fn the_page_binding_and_the_page_module_coexist() {
    let src = "struct Page { hero: int }\nlet page = Page { hero = 1 };\nlet n = page::cards().len();\npage::write(\"b2\", f\"{page.hero} {n}\");\n";
    let out = run(src, cards());
    assert_eq!(out.fault, None);
    assert_eq!(out.ops, vec![json!({"op": "write", "card": "b2", "text": "1 3"})]);
}

/// `@on(click)` names the message; the fn name is free, so one region
/// can hold two handlers that `pass()` between them in source order.
#[test]
fn an_on_argument_names_the_message() {
    let src = "fn first(me: page::Card) @on(click) { page::write(\"b2\", \"first\"); pass(); }\nfn second(me: page::Card) @on(click) { page::write(\"b2\", \"second\"); }\n";
    let out = dispatch(src, cards(), &click("c3"));
    assert_eq!(out.fault, None);
    assert_eq!(out.passed, vec!["first".to_string()]);
    assert_eq!(out.handled, "second");
    assert_eq!(out.ops.len(), 2);
}

/// A page command (`@command fn tidy()`, run as `my.tidy`) dispatches
/// as `command:tidy` to that fn (H8).
// r[verify app.cmd.registry]
#[test]
fn a_page_command_runs_its_fn() {
    let src = "/// tidy\nfn tidy() @command { page::write(\"b2\", \"tidied\"); }\n";
    let msg = Msg { name: "command:tidy".into(), ..Msg::default() };
    let out = dispatch(src, cards(), &msg);
    assert_eq!(out.fault, None);
    assert_eq!(out.handled, "tidy");
    assert_eq!(out.ops, vec![json!({"op": "write", "card": "b2", "text": "tidied"})]);
}

/// Since C2 each spliced region is a namespace: a kit and the page can
/// both define `@on fn click`. The page's answers first; after its
/// `pass()` the kit's runs.
#[test]
fn a_page_and_a_kit_both_define_click() {
    let src = "//# page: kit\nfn click(me: page::Card) @on { page::write(\"b2\", \"kit\"); }\n\n//# page: \nfn click(me: page::Card) @on { page::write(\"c3\", \"page\"); pass(); }\n";
    let out = dispatch(src, cards(), &click("c3"));
    assert_eq!(out.fault, None, "{out:?}");
    assert_eq!(out.passed, vec!["click".to_string()]);
    assert_eq!(out.handled, "click");
    assert_eq!(out.region, "kit");
    assert_eq!(
        out.ops,
        vec![json!({"op": "write", "card": "c3", "text": "page"}), json!({"op": "write", "card": "b2", "text": "kit"})]
    );
}

/// HC2: a card's own script is level 1 of the path. Two cards' scripts
/// both define `fn click` and coexist (each is its own region); a click
/// on a card runs its own script before the page's, and never another
/// card's.
// r[verify page.card.script]
#[test]
fn a_cards_own_script_answers_first() {
    use literate_eval::pagemod::with_card_scripts;
    let page = "fn click(me: page::Card) @on { page::write(\"a1\", f\"page saw {me.id}\"); }\n";
    let src = with_card_scripts(
        page,
        &[
            ("c3", "fn click(me: page::Card) @on { page::write(me.id, \"c3 script\"); }"),
            ("b2", "fn click(me: page::Card) @on { page::write(me.id, \"b2 script\"); pass(); }"),
        ],
    );
    let out = dispatch(&src, cards(), &click("c3"));
    assert_eq!(out.fault, None, "{out:?}");
    assert_eq!(out.region, "card-c3");
    assert_eq!(out.ops, vec![json!({"op": "write", "card": "c3", "text": "c3 script"})]);
    // b2's script passes, so the page's handler runs after it
    let out = dispatch(&src, cards(), &click("b2"));
    assert_eq!(out.fault, None, "{out:?}");
    assert_eq!(out.passed, vec!["click".to_string()]);
    assert_eq!(out.region, "");
    assert_eq!(out.ops, vec![json!({"op": "write", "card": "b2", "text": "b2 script"}), json!({"op": "write", "card": "a1", "text": "page saw b2"})]);
    // a card with no script goes straight to the page
    let out = dispatch(&src, cards(), &click("a1"));
    assert_eq!(out.region, "");
    assert_eq!(out.ops, vec![json!({"op": "write", "card": "a1", "text": "page saw a1"})]);
}

/// Properties: read with `page::prop`, set with `page::set_prop`.
// r[verify page.card.props]
#[test]
fn props_read_and_set() {
    let mut cs = cards();
    cs[1].props.insert("value".into(), "7".into());
    let out = run("let v = page::prop(\"b2\", \"value\") ?? \"none\";\npage::set_prop(\"c3\", \"seen\", v);\nlet w = page::prop(\"c3\", \"seen\") ?? \"\";\npage::write(\"a1\", w);\n", cs);
    assert_eq!(out.fault, None);
    assert_eq!(out.ops, vec![json!({"op": "prop", "card": "c3", "key": "seen", "value": "7"}), json!({"op": "write", "card": "a1", "text": "7"})]);
}

/// H10: a kit defines a `pedal` kind with a face fn; a `pedal` card is
/// drawn by it, and the kit's handlers answer the pedal's click before
/// the page (level 2). The pedal's state lives in a property.
// r[verify page.kind.defined]
#[test]
fn a_kit_defines_a_kind_with_a_face_and_a_handler() {
    use literate_eval::pagemod::faces;
    let kit = "//# page: pedal-kit\nstruct Rect { x: float, y: float, w: float, h: float, fill: str }\n/// a tap pedal\nfn pedal_face(me: page::Card) -> [Rect] @kind(pedal, clicks) {\n    let on = (page::prop(me.id, \"on\") ?? \"\") == \"yes\";\n    [Rect { x = 0.0, y = 0.0, w = 80.0, h = 40.0, fill = if on { \"#2a2\" } else { \"#444\" } }]\n}\nfn click(me: page::Card) @on {\n    if me.kind != \"pedal\" { pass(); return; }\n    let on = (page::prop(me.id, \"on\") ?? \"\") == \"yes\";\n    page::set_prop(me.id, \"on\", if on { \"no\" } else { \"yes\" });\n}\n\n";
    let page = "//# page: \nfn click(me: page::Card) @on { page::write(\"a1\", f\"page saw {me.id}\"); }\n";
    let src = format!("{kit}{page}");
    let mut cs = cards();
    cs.push(Card { id: "p1".into(), kind: "pedal".into(), text: "".into(), w: 80.0, h: 40.0, ..Card::default() });
    let f = faces(&src, cs.clone());
    assert_eq!(f.fault, None, "{f:?}");
    assert_eq!(f.kinds.len(), 1);
    assert_eq!((f.kinds[0].kind.as_str(), f.kinds[0].region.as_str(), f.kinds[0].clicks), ("pedal", "pedal-kit", true));
    let face = f.faces.get("p1").expect("the pedal has a face");
    assert_eq!(face[0]["kind"], "rect", "{face}");
    assert!(face.to_string().contains("44"), "{face}");
    // the kit's click answers the pedal first
    let out = dispatch(&src, cs.clone(), &click("p1"));
    assert_eq!(out.fault, None, "{out:?}");
    assert_eq!(out.region, "pedal-kit");
    assert_eq!(out.ops, vec![json!({"op": "prop", "card": "p1", "key": "on", "value": "yes"})]);
    // and a click on another card goes to the page first
    let out = dispatch(&src, cs, &click("c3"));
    assert_eq!(out.region, "");
}

/// H8: a page's `@on fn command(id)` hears a host command first; it
/// handles one by not passing and lets the rest go on with `pass()`.
// r[verify app.cmd.message]
#[test]
fn a_page_hears_host_commands_first() {
    let src = "fn command(id: str) @on {\n    if id == \"page.find\" { page::write(\"b2\", \"no finding here\"); } else { pass(); }\n}\n";
    let msg = |id: &str| Msg { name: "command".into(), target: String::new(), ev: Some(PageEv { kind: "command".into(), key: id.into(), ..PageEv::default() }) };
    let out = dispatch(src, cards(), &msg("page.find"));
    assert_eq!(out.fault, None, "{out:?}");
    assert_eq!(out.handled, "command");
    assert_eq!(out.ops, vec![json!({"op": "write", "card": "b2", "text": "no finding here"})]);
    let out = dispatch(src, cards(), &msg("tool.move"));
    assert_eq!(out.passed, vec!["command".to_string()]);
    assert!(out.handled.is_empty() && out.ops.is_empty());
}

/// A widget model with `page_writes` hands its pending vault writes to
/// the host once: the click records one `vault` op, and the saved model
/// keeps no pending write, so the next click files nothing again.
// r[verify feed.archive.vault]
#[test]
fn a_widget_files_its_vault_writes_once() {
    let src = r#"use ui;
struct Shelf { n: int, pending: [(str, str)] = [] }
impl Shelf {
    fn archive(self) -> Shelf { Shelf { n = self.n + 1, pending = self.pending + [("archive/a-post", "= A post\n[[feeds/blog]]")] } }
    fn page_writes(self) -> ([(str, str)], Shelf) { (self.pending, Shelf { pending = [], ..self }) }
}
impl ui::Face for Shelf {
    fn view(self) -> ui::View<Shelf> { ui::button(f"archive ({self.n})", |m: Shelf| m.archive()) }
}
let shelf = Shelf { n = 0 };
"#;
    let cs = vec![Card {
        id: "w1".into(),
        kind: "code".into(),
        text: src.into(),
        y: 0.0,
        h: 80.0,
        ..Card::default()
    }];
    let press = Msg {
        name: "ui:0".into(),
        target: "w1".into(),
        ev: Some(PageEv {
            kind: "click".into(),
            ..PageEv::default()
        }),
    };
    let out = dispatch(src, cs.clone(), &press);
    assert_eq!(out.fault, None, "{out:?}");
    let vault: Vec<_> = out.ops.iter().filter(|o| o["op"] == "vault").collect();
    assert_eq!(
        vault,
        vec![&json!({"op": "vault", "page": "archive/a-post", "text": "= A post\n[[feeds/blog]]"})]
    );
    let saved = out
        .ops
        .iter()
        .find(|o| o["op"] == "prop")
        .expect("the model saves");
    let model: serde_json::Value = serde_json::from_str(saved["value"].as_str().unwrap()).unwrap();
    assert_eq!(model["pending"], json!([]), "{model}");
    assert_eq!(model["n"], 1, "{model}");
}
