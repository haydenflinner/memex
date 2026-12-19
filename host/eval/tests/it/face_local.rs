//! Per-viewer local state for `ui::Face` models. A model with `local`
//! and `with_local` keeps its shared part in the card prop and each
//! viewer's part in that viewer's local store. A local-only event makes
//! no page op. A shared event keeps every viewer's local part.

use literate_eval::facelocal::{split_locals, CardIn, LocalStore, LocalWrite, Locals};
use literate_eval::manifest::manifest;
use literate_eval::pagemod::{dispatch, dispatch_local, faces, faces_local, Card, Msg, PageEv};
use serde_json::{json, Value};

/// A shared thread with per-viewer tabs, folded notes and a draft. The
/// model opts in through the `FaceLocal` host pact.
const BOARD: &str = r#"struct Note { who: str, text: str }
struct Seat { tab: str = "all", draft: str = "", folded: [int] = [] }
struct Board { notes: [Note], seat: Seat }
impl FaceLocal for Board {
    type Mine = Seat;
    fn local(self) -> Seat { self.seat }
    fn with_local(self, mine: Seat) -> Board { Board { seat = mine, ..self } }
}
fn pick(b: Board, tab: str) -> Board { b.seat.tab = tab; b }
fn draft(b: Board, v: str) -> Board { b.seat.draft = v; b }
fn fold(b: Board) -> Board { b.seat.folded.push(0); b }
fn send(b: Board) -> Board {
    if b.seat.draft == "" { return b }
    b.notes.push(Note { who = "me", text = b.seat.draft });
    b.seat.draft = "";
    b
}
impl ui::Face for Board {
    fn view(self) -> ui::View<Board> {
        ui::vstack([
            ui::hstack([ui::button("all", |b| pick(b, "all")), ui::button("mine", |b| pick(b, "mine"))]),
            ui::input(self.seat.draft, draft),
            ui::button("send", send),
            ui::button("fold", fold),
            ui::text(f"{self.notes.len()} notes, tab {self.seat.tab}, folded {self.seat.folded.len()}"),
        ])
    }
}
let board = Board { notes = [], seat = Seat { } }
"#;

/// The same model with inherent methods and no pact.
const INHERENT: &str = r#"struct Seat { tab: str = "all" }
struct Board { n: int, seat: Seat }
impl Board {
    fn local(self) -> Seat { self.seat }
    fn with_local(self, mine: Seat) -> Board { Board { seat = mine, ..self } }
}
impl ui::Face for Board {
    fn view(self) -> ui::View<Board> {
        ui::vstack([
            ui::button("tab", |b: Board| { b.seat.tab = "x"; b }),
            ui::button("add", |b: Board| { b.n += 1; b }),
            ui::text(f"{self.n} {self.seat.tab}"),
        ])
    }
}
let board = Board { n = 0, seat = Seat { } }
"#;

/// A single-model face, as every face before the split was written.
const COUNTER: &str = r#"struct Counter { n: int }
impl ui::Face for Counter {
    fn view(self) -> ui::View<Counter> {
        ui::vstack([ui::button("add", |c: Counter| Counter { n = c.n + 1 }), ui::text(f"{self.n}")])
    }
}
let counter = Counter { n = 0 }
"#;

const KEY: &str = "ui.board";

fn code(src: &str) -> Card {
    Card {
        id: "c1".into(),
        kind: "code".into(),
        text: src.into(),
        h: 80.0,
        ..Card::default()
    }
}

fn ev(path: &str, value: &str) -> Msg {
    let kind = if value.is_empty() { "click" } else { "input" };
    Msg {
        name: format!("ui:0/{path}"),
        target: "c1".into(),
        ev: Some(PageEv {
            kind: kind.into(),
            value: value.into(),
            ..PageEv::default()
        }),
    }
}

/// Apply the page ops to the shared card, as the CRDT would.
fn apply_shared(card: &mut Card, ops: &[Value]) {
    for op in ops {
        assert_eq!(op["op"], "prop", "a face writes only its prop: {op}");
        let key = op["key"].as_str().unwrap_or_default();
        let value = op["value"].as_str().unwrap_or_default();
        card.props.insert(key.into(), value.into());
    }
}

/// The text node a viewer sees on the card.
fn shown(src: &str, card: &Card, locals: &Locals) -> String {
    let out = faces_local(src, vec![card.clone()], locals);
    assert_eq!(out.fault, None);
    let tree = &out.trees["c1"];
    let kids = tree["kids"][0]["kids"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    kids.last()
        .and_then(|n| n["text"].as_str())
        .unwrap_or_default()
        .to_string()
}

fn seat(w: &LocalWrite) -> Value {
    serde_json::from_str(&w.value).unwrap_or_else(|e| panic!("{e}: {}", w.value))
}

/// A single-model face keeps its old path: one prop write per change, no
/// local writes and no `local` mark on its tree.
// r[verify ui.face.local.compat]
#[test]
fn a_single_model_face_is_unchanged() {
    let m = manifest(COUNTER).unwrap();
    assert_eq!(m.widgets.len(), 1);
    assert!(!m.widgets[0].local);
    let out = dispatch(COUNTER, vec![code(COUNTER)], &ev("0", ""));
    assert_eq!(out.fault, None);
    assert_eq!(
        out.ops,
        vec![json!({"op": "prop", "card": "c1", "key": "ui.counter", "value": "{\"n\":1}"})]
    );
    assert!(out.local.is_empty());
    let drawn = faces(COUNTER, vec![code(COUNTER)]);
    assert_eq!(drawn.trees["c1"].get("local"), None);
}

/// Both halves of the split opt in, through the pact or inherent methods.
/// One half alone does not.
// r[verify ui.face.local.optin]
#[test]
fn the_split_needs_local_and_with_local() {
    assert!(manifest(BOARD).unwrap().widgets[0].local);
    assert!(manifest(INHERENT).unwrap().widgets[0].local);
    let half = INHERENT.replace(
        "    fn with_local(self, mine: Seat) -> Board { Board { seat = mine, ..self } }\n",
        "",
    );
    assert!(!manifest(&half).unwrap().widgets[0].local);
    let drawn = faces(BOARD, vec![code(BOARD)]);
    assert_eq!(drawn.trees["c1"]["local"], true);
    assert_eq!(drawn.trees["c1"]["kids"][0]["local"], true);
}

/// A tab, a fold and a keystroke change only the viewer's part: no page
/// op, one local write each.
// r[verify ui.face.local.zero-writes]
// r[verify ui.face.local.split]
#[test]
fn a_local_only_event_writes_nothing_shared() {
    let card = code(BOARD);
    let mut mine = Locals::new();
    for (path, value) in [("0/1", ""), ("3", ""), ("1", "half")] {
        let out = dispatch_local(BOARD, vec![card.clone()], &ev(path, value), &mine);
        assert_eq!(out.fault, None);
        assert!(out.ops.is_empty(), "{path}: {:?}", out.ops);
        assert_eq!(out.local.len(), 1, "{path}");
        assert_eq!(
            (out.local[0].card.as_str(), out.local[0].key.as_str()),
            ("c1", KEY)
        );
        mine.entry("c1".into())
            .or_default()
            .insert(KEY.into(), out.local[0].value.clone());
    }
    let last: Value = serde_json::from_str(&mine["c1"][KEY]).unwrap();
    assert_eq!(last, json!({"tab": "mine", "draft": "half", "folded": [0]}));
    assert!(card.props.is_empty());
    assert_eq!(shown(BOARD, &card, &mine), "0 notes, tab mine, folded 1");
    assert_eq!(
        shown(BOARD, &card, &Locals::new()),
        "0 notes, tab all, folded 0"
    );
}

/// A shared event writes the shared part with the local part reset: the
/// sender's draft goes into the note, never into the prop as a draft.
/// The sender's draft clears in its own store.
// r[verify ui.face.local.keep]
#[test]
fn a_shared_event_writes_only_the_shared_part() {
    let mut card = code(BOARD);
    let mut a = Locals::new();
    let typed = dispatch_local(BOARD, vec![card.clone()], &ev("1", "hello"), &a);
    a.entry("c1".into())
        .or_default()
        .insert(KEY.into(), typed.local[0].value.clone());
    let sent = dispatch_local(BOARD, vec![card.clone()], &ev("2", ""), &a);
    assert_eq!(sent.fault, None);
    assert_eq!(sent.ops.len(), 1);
    apply_shared(&mut card, &sent.ops);
    let shared: Value = serde_json::from_str(&card.props[KEY]).unwrap();
    assert_eq!(shared["notes"], json!([{"who": "me", "text": "hello"}]));
    assert_eq!(
        shared["seat"],
        json!({"tab": "all", "draft": "", "folded": []})
    );
    assert_eq!(sent.local.len(), 1);
    assert_eq!(seat(&sent.local[0])["draft"], "");
}

/// Two viewers over one card: A's local events never reach B, and A's
/// shared event reaches B with B's tab, folds and draft intact.
// r[verify ui.face.local.isolation]
// r[verify ui.face.local.store]
#[test]
fn two_viewers_keep_their_own_local_state() {
    let page = "studio/face-local-state";
    let mut card = code(BOARD);
    let mut store = LocalStore::default();
    let run = |viewer: &str, path: &str, value: &str, card: &mut Card, store: &mut LocalStore| {
        let locals = store.locals(page, viewer);
        let out = dispatch_local(BOARD, vec![card.clone()], &ev(path, value), &locals);
        assert_eq!(out.fault, None);
        apply_shared(card, &out.ops);
        store.apply(page, viewer, &out.local);
        out.ops.len()
    };
    // B picks a tab, folds a note and starts a draft.
    assert_eq!(run("b", "0/1", "", &mut card, &mut store), 0);
    assert_eq!(run("b", "3", "", &mut card, &mut store), 0);
    assert_eq!(run("b", "1", "unsent", &mut card, &mut store), 0);
    let b_before = store.get(page, "c1", "b", KEY).map(str::to_string);
    // A does the same kinds of local things: B does not change.
    assert_eq!(run("a", "0/0", "", &mut card, &mut store), 0);
    assert_eq!(run("a", "1", "hello", &mut card, &mut store), 0);
    assert_eq!(
        store.get(page, "c1", "b", KEY).map(str::to_string),
        b_before
    );
    assert!(card.props.is_empty());
    // A sends: one shared write. B sees the note and keeps its own state.
    assert_eq!(run("a", "2", "", &mut card, &mut store), 1);
    assert_eq!(
        store.get(page, "c1", "b", KEY).map(str::to_string),
        b_before
    );
    assert_eq!(
        shown(BOARD, &card, &store.locals(page, "b")),
        "1 notes, tab mine, folded 1"
    );
    assert_eq!(
        shown(BOARD, &card, &store.locals(page, "a")),
        "1 notes, tab all, folded 0"
    );
    let b: Value = serde_json::from_str(store.get(page, "c1", "b", KEY).unwrap()).unwrap();
    assert_eq!(b["draft"], "unsent");
    // The same viewer on another page starts fresh.
    assert!(store.locals("studio/other", "b").is_empty());
}

/// A host sends cards with the viewer's locals beside them. The split
/// leaves the page's cards as they were and keys the locals by card.
// r[verify ui.face.local.store]
#[test]
fn host_cards_split_into_cards_and_locals() {
    let raw = r#"[{"id":"c1","kind":"code","text":"x","x":0,"y":0,"w":10,"h":10,"props":{"ui.board":"{}"},"local":{"ui.board":"{\"tab\":\"mine\"}"}},
                 {"id":"c2","kind":"code","text":"y"}]"#;
    let cards: Vec<CardIn> = serde_json::from_str(raw).unwrap();
    let (cards, locals) = split_locals(cards);
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].props[KEY], "{}");
    assert_eq!(locals.len(), 1);
    assert_eq!(locals["c1"][KEY], "{\"tab\":\"mine\"}");
}

/// An inherent split behaves as the pact one: the tab is local, the
/// count is shared.
// r[verify ui.face.local.split]
#[test]
fn an_inherent_split_keeps_the_tab_local() {
    let mut card = code(INHERENT);
    let tab = dispatch_local(INHERENT, vec![card.clone()], &ev("0", ""), &Locals::new());
    assert!(tab.ops.is_empty());
    assert_eq!(seat(&tab.local[0]), json!({"tab": "x"}));
    let add = dispatch_local(INHERENT, vec![card.clone()], &ev("1", ""), &Locals::new());
    assert!(add.local.is_empty());
    apply_shared(&mut card, &add.ops);
    assert_eq!(shown(INHERENT, &card, &Locals::new()), "1 all");
}
