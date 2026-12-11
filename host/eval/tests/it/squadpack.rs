//! SquadPack-in-Nina: the editable-template/form-rendering spike.
//! The card faces are Nina-defined kinds, and their input is the page's
//! ordinary field cards — no host-side product form.

use literate_eval::pagemod::{dispatch, faces, with_card_scripts, Card, Msg, PageEv};
use serde_json::json;

fn src() -> String {
    let page = literate_eval::splice_includes(&crate::shipped("squadpack").unwrap(), |name| crate::shipped(name))
        .unwrap_or_else(|m| panic!("missing includes {m:?}"));
    let attem = std::fs::read_to_string(format!("{}/../web/games/squadpack/attem.lina", env!("CARGO_MANIFEST_DIR"))).unwrap();
    with_card_scripts(&page, &[("attem", attem.as_str())])
}

fn field(id: &str, name: &str, text: &str) -> Card {
    let mut c = Card { id: id.into(), kind: "field".into(), text: text.into(), w: 330.0, h: 44.0, ..Card::default() };
    c.props.insert("name".into(), name.into());
    c
}

fn squad(id: &str, kind: &str) -> Card {
    let mut c = Card { id: id.into(), kind: kind.into(), text: kind.into(), w: 375.0, h: 525.0, ..Card::default() };
    c.props.insert("primary".into(), "#9e1b32".into());
    c.props.insert("secondary".into(), "#f4ecd6".into());
    c.props.insert("accent".into(), "#2f6f8f".into());
    c
}

fn studio() -> Vec<Card> {
    vec![
        squad("front", "squadcard"),
        squad("back", "squadback"),
        field("f-name", "player-name", "Amina Rivera"),
        field("f-team", "team-name", "Elk Bend Bobcats"),
        field("f-pos", "player-position", "WR"),
        field("f-number", "player-number", "7"),
        field("f-class", "player-class", "JR"),
        field("f-height", "player-height", "5'9\""),
        field("f-weight", "player-weight", "164"),
        field("f-home", "player-hometown", "Elk Bend, OH"),
        field("f-spd", "rating-spd", "91"),
        field("f-str", "rating-str", "73"),
        field("f-agi", "rating-agi", "88"),
        field("f-awr", "rating-awr", "82"),
        field("f-ctl", "rating-ctl", "79"),
        field("f-clu", "rating-clu", "86"),
        field("f-bio", "player-bio", "Quick feet, late hands, and the first one back to practice."),
        Card { id: "attem".into(), kind: "button".into(), text: "lemme attem — edit the template".into(), w: 330.0, h: 48.0, ..Card::default() },
    ]
}

#[test]
fn the_page_and_kit_compile() {
    if let Err(e) = literate_eval::manifest::manifest(&src()) {
        panic!("{e}");
    }
}

#[test]
fn the_card_faces_are_nina_defined_kinds() {
    let f = faces(&src(), studio());
    assert_eq!(f.fault, None, "{f:?}");
    let kinds: Vec<&str> = f.kinds.iter().map(|k| k.kind.as_str()).collect();
    assert!(kinds.contains(&"field"), "{kinds:?}");
    assert!(kinds.contains(&"squadcard"), "{kinds:?}");
    assert!(kinds.contains(&"squadback"), "{kinds:?}");
    let front = f.faces.get("front").expect("the front has a face").to_string();
    assert!(front.contains("Amina Rivera"), "{front}");
    assert!(front.contains("Elk Bend Bobcats"), "{front}");
    assert!(front.contains("OVR"), "{front}");
    let back = f.faces.get("back").expect("the back has a face").to_string();
    assert!(back.contains("Quick feet"), "{back}");
    assert!(back.contains("SPD"), "{back}");
}

#[test]
fn editing_the_form_renders_a_different_card() {
    let mut cards = studio();
    let before = faces(&src(), cards.clone());
    cards.iter_mut().find(|c| c.id == "f-name").unwrap().text = "Junie Walsh".into();
    cards.iter_mut().find(|c| c.id == "f-spd").unwrap().text = "99".into();
    let after = faces(&src(), cards);
    assert_eq!(after.fault, None, "{after:?}");
    let before_front = before.faces.get("front").unwrap().to_string();
    let after_front = after.faces.get("front").unwrap().to_string();
    assert!(after_front.contains("Junie Walsh"), "{after_front}");
    assert!(!after_front.contains("Amina Rivera"), "{after_front}");
    assert_ne!(before_front, after_front, "the form is the renderer's input");
    let after_back = after.faces.get("back").unwrap().to_string();
    assert!(after_back.contains("99"), "{after_back}");
}

#[test]
fn lemme_attem_opens_the_editable_template() {
    let msg = Msg { name: "click".into(), target: "attem".into(), ev: Some(PageEv { kind: "click".into(), ..PageEv::default() }) };
    let out = dispatch(&src(), studio(), &msg);
    assert_eq!(out.fault, None, "{out:?}");
    assert_eq!(out.region, "card-attem");
    assert_eq!(out.ops, vec![json!({"op": "goto", "page": "squadpack-kit"})]);
}
