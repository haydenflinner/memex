//! `export_jsonl(page)` (`export-kit`): a page's cards read as records
//! through `host::read("records:<page>")` and written back as JSONL,
//! one JSON object a line. Serializing is reflection —
//! `json_val!`/`json_enum!` walk `fields!`/`variants!` — so a new
//! record shape needs no new serializer.

use literate_eval::game::{Ev, Game, GameEnv, HostState, Input, ReadReply};
use literate_eval::{DrawPrim, GameOut};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const DT: f64 = 1.0 / 60.0;

thread_local! {
    /// The last text the game under test kept in each `save` slot.
    static SAVES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

fn saved(slot: &str) -> Option<String> {
    SAVES.with(|s| s.borrow().get(slot).cloned())
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|e| e == "mimas") {
            out.push(p);
        }
    }
}

/// The book's pages by stem, for splicing `use` lines.
fn book() -> HashMap<String, String> {
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    let mut by_stem: HashMap<String, String> = HashMap::new();
    for dir in ["evalworld", "games", "lessons"] {
        let mut paths = Vec::new();
        walk(&web.join(dir), &mut paths);
        paths.sort();
        for p in paths {
            by_stem
                .entry(p.file_stem().unwrap().to_string_lossy().to_lowercase())
                .or_insert_with(|| std::fs::read_to_string(&p).unwrap());
        }
    }
    by_stem
}

/// A scratch page `use "export-kit"`, compiled against the real book.
fn scratch_page(code: &str) -> Game {
    let by_stem = book();
    let src = literate_eval::splice_includes(
        &format!("use \"export-kit\";\n{code}"),
        |n| by_stem.get(&n.to_lowercase()).cloned(),
    )
    .unwrap();
    let mut g = Game::compile(&src).unwrap();
    SAVES.with(|s| s.borrow_mut().clear());
    g.set_env(GameEnv::default());
    g
}

fn frame(g: &mut Game, reads: Vec<ReadReply>) -> Vec<DrawPrim> {
    let input = Input {
        dt: DT,
        host: HostState {
            reads,
            ..Default::default()
        },
        ..Default::default()
    };
    let prims = g.feed_and_frame(input, vec![] as Vec<Ev>).unwrap();
    for out in g.take_out() {
        if let GameOut::Save { slot, text } = out {
            SAVES.with(|s| s.borrow_mut().insert(slot, text));
        }
    }
    prims
}

fn records_reply(page: &str, json: &str) -> ReadReply {
    ReadReply {
        name: format!("records:{page}"),
        src: json.into(),
        found: true,
    }
}

/// Two cards of a page as the `records:` read answers them.
const DOCS: &str = r#"[{"id":"a1","kind":"md","text":"first card","x":10,"y":20,"w":300,"h":40},
{"id":"b2","kind":"code","text":"check 1 + 1 == 2","x":10,"y":70,"w":300,"h":60}]"#;

// r[verify game.read-records]
#[test]
fn export_jsonl_writes_each_card_a_line() {
    let mut g = scratch_page(
        r#"let out = export_jsonl("docs")
           if out != null { game::save("jsonl", out!) }"#,
    );
    frame(&mut g, vec![records_reply("docs", DOCS)]);
    assert_eq!(
        saved("jsonl").as_deref(),
        Some(
            "{\"h\":40,\"id\":\"a1\",\"kind\":\"md\",\"text\":\"first card\",\"w\":300,\"x\":10,\"y\":20}\n\
             {\"h\":60,\"id\":\"b2\",\"kind\":\"code\",\"text\":\"check 1 + 1 == 2\",\"w\":300,\"x\":10,\"y\":70}\n"
        )
    );
}

#[test]
fn export_jsonl_polls_until_the_read_lands() {
    let mut g = scratch_page(
        r#"let out = export_jsonl("docs")
           if out != null { game::save("jsonl", out!) }"#,
    );
    frame(&mut g, vec![]);
    assert_eq!(saved("jsonl"), None, "before the reply the call is null");
    // A page that isn't readable answers "".
    let mut g2 = scratch_page(
        r#"let out = export_jsonl("docs")
           if out != null { game::save("jsonl", out!) }"#,
    );
    frame(
        &mut g2,
        vec![ReadReply {
            name: "records:docs".into(),
            src: String::new(),
            found: false,
        }],
    );
    assert_eq!(saved("jsonl").as_deref(), Some(""));
}

#[test]
fn export_records_round_trips_the_text() {
    // A card's prose survives the records -> CardRec -> JSON round-trip.
    let mut g = scratch_page(
        r#"let out = export_jsonl("docs")
           if out != null { game::save("jsonl", out!) }"#,
    );
    let messy = r#"[{"id":"p","kind":"md","text":"a \"quoted\" line\nand <html> & unicode — ∿","x":0,"y":0,"w":1,"h":1}]"#;
    frame(&mut g, vec![records_reply("docs", messy)]);
    let jsonl = saved("jsonl").expect("the export lands");
    let line = jsonl.trim_end_matches('\n');
    let back: serde_json::Value = serde_json::from_str(line).unwrap();
    assert_eq!(
        back["text"].as_str().unwrap(),
        "a \"quoted\" line\nand <html> & unicode — ∿"
    );
}

#[test]
fn a_new_record_shape_needs_no_serializer() {
    // A struct declared on the page itself serializes through fields!.
    let mut g = scratch_page(
        r#"struct Proto { title: str, when: float, flags: [bool] }
           let v = Proto { title = "seed", when = 4.0, flags = [true, false] }
           game::save("json", parse::to_json(json_val!(Proto, v))!)"#,
    );
    frame(&mut g, vec![]);
    assert_eq!(
        saved("json").as_deref(),
        Some("{\"flags\":[true,false],\"title\":\"seed\",\"when\":4}")
    );
}
