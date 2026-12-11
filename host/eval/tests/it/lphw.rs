//! Every LPHW chapter (`web/lessons/lphw/*.memex`) through the real eval
//! path. Unlike `dcic.rs` this does NOT require all-green checks: the
//! chapters ship stubs the reader fills in. Red checks on a fresh page
//! are the exercise working as designed. What we assert:
//!
//! - every ```lina card compiles (except ex26, which ships broken on
//!   purpose, the reader's job is to fix it),
//! - each exercise card that carries `check` lines actually registers
//!   them (they may pass or fail; a check that fails to register is a
//!   silently broken exercise),
//! - every prose card typesets.

use literate_eval::run_source;

thread_local! {
    /// `Typesetter::new()` pays a font search once, so each par_map
    /// worker keeps its own rather than contending on a shared one.
    static TS: std::cell::RefCell<literate_typeset::Typesetter> =
        std::cell::RefCell::new(literate_typeset::Typesetter::new());
}

enum Kind {
    Prose,
    Mimas,
    Data,
    /// ` ```shell ` cards, nushell sessions; not compiled or typeset.
    Shell,
}

struct Card {
    kind: Kind,
    text: String,
}

/// `web/src/chapter.ts`'s `parseChapter`: fences split prose runs,
/// ```lina is code, ```data is a named data card (not typeset).
fn cards(src: &str) -> Vec<Card> {
    let mut out = Vec::new();
    let mut buf: Vec<&str> = Vec::new();
    let mut in_fence: Option<Kind> = None;
    for line in src.split('\n') {
        let t = line.trim_end();
        if in_fence.is_none() && (t == "```lina" || line.trim() == "```lina" || t == "```data" || t == "```shell") {
            let text = buf.join("\n").trim().to_string();
            if !text.is_empty() {
                out.push(Card {
                    kind: Kind::Prose,
                    text,
                });
            }
            buf.clear();
            in_fence = Some(match t {
                "```lina" => Kind::Mimas,
                "```data" => Kind::Data,
                _ => Kind::Shell,
            });
        } else if in_fence.is_some() && t == "```" {
            let text = buf.join("\n").trim().to_string();
            out.push(Card {
                kind: in_fence.take().unwrap(),
                text,
            });
            buf.clear();
        } else {
            buf.push(line);
        }
    }
    let text = buf.join("\n").trim().to_string();
    if !text.is_empty() {
        out.push(Card {
            kind: in_fence.unwrap_or(Kind::Prose),
            text,
        });
    }
    out
}

#[test]
fn lphw_chapters_compile_and_typeset() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/lessons/lphw");
    let kit_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/lessons/lphw/kit.lina");
    let kit = std::fs::read_to_string(kit_path).unwrap();

    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "lit"))
        .collect();
    paths.sort();
    assert!(
        paths.len() >= 25,
        "expected the LPHW chapters, found {}",
        paths.len()
    );

    // ex26's card is broken on purpose, fixing it is the exercise.
    let broken_on_purpose = ["ex26.memex"];
    // exercises with no code card at all: pure prose chapters.
    let prose_only = [
        "ex00.memex",
        "ex22.memex",
        "ex23.memex",
        "ex27.memex",
        "ex36.memex",
        "ex45.memex",
        "next-steps.memex",
        "advice.memex",
        "cli00.memex",
        "cli04.memex",
        "cli07.memex",
        "cli08.memex",
        "cli11.memex",
        "cli14.memex",
    ];

    // Chapters are independent, compile+typeset fans out across
    // par_map's workers (a Typesetter per thread, see TS above);
    // failures collect per chapter and concatenate in chapter order.
    let failures: Vec<String> = literate_eval::par_map(&paths, |path| {
        let mut failures = vec![];
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let cards = cards(&std::fs::read_to_string(&path).unwrap());
        let mut src = cards
            .iter()
            .filter(|c| matches!(c.kind, Kind::Mimas))
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        if src.contains("use \"lphw-kit\"") {
            src += "\n\n";
            src += &kit;
        }
        // the app synthesizes `__card_data_text` for pages that carry a
        // ```data card; chapters using `file()`/`data()` need it to
        // compile here (contents don't matter for stub checks)
        if src.contains("__card_data_text") {
            src += "\nfn __card_data_text(_name: str) -> str! { \"\" }\n";
        }

        let report = run_source(&src);
        if broken_on_purpose.contains(&name.as_str()) {
            if !report.has_compile_error() {
                failures.push(format!("{name}: expected broken, but it compiled"));
            }
        } else {
            if report.has_compile_error() {
                failures.push(format!("{name}: compile error"));
            }
            let has_check_lines = src.lines().any(|l| l.trim_start().starts_with("check "));
            if has_check_lines && report.check_count() == 0 {
                failures.push(format!("{name}: `check` lines present but none registered"));
            }
            if !prose_only.contains(&name.as_str())
                && !has_check_lines
                && src.trim().is_empty()
                && !cards.iter().any(|c| matches!(c.kind, Kind::Shell))
            {
                failures.push(format!("{name}: no code card?"));
            }
        }

        for c in cards.iter().filter(|c| matches!(c.kind, Kind::Prose)) {
            let r = TS.with(|ts| ts.borrow_mut().render(&c.text, 820.0, 4.0, "#1b1b1b"));
            if let Err(e) = r {
                failures.push(format!(
                    "{name}: prose `{}`: {e}",
                    &c.text[..c.text.len().min(30)]
                ));
            }
        }
        failures
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
