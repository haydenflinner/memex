//! The Nina book (`web/lessons/book/*.memex`, docs/memex-book.memex) through the
//! real eval path. Unlike the exercise books, every check here must pass:
//! the book's examples are its claims. What this asserts for each chapter:
//!
//! - the ```lina cards compile as one program, with its includes spliced;
//! - every check passes, the law checks of the chapter's pacts included;
//! - every prose run typesets (a ```protocol fence is expanded by the web
//!   bundle, so here it is skipped).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Includes come from `DSA_WEB` when set (a clean export), else `web/`.
fn web() -> PathBuf {
    std::env::var("DSA_WEB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../web"))
}

/// The text of each fence of `lang`, and the prose between fences.
fn split(lit: &str) -> (Vec<String>, Vec<String>) {
    let (mut code, mut prose) = (Vec::new(), Vec::new());
    let mut buf: Vec<&str> = Vec::new();
    let mut fence: Option<String> = None;
    for line in lit.split('\n') {
        let t = line.trim_end();
        match &fence {
            None if t.starts_with("```") && t.len() > 3 => {
                let text = buf.join("\n").trim().to_string();
                if !text.is_empty() {
                    prose.push(text);
                }
                buf.clear();
                fence = Some(t[3..].to_string());
            }
            Some(lang) if t == "```" => {
                if lang == "mimas" {
                    code.push(buf.join("\n"));
                }
                buf.clear();
                fence = None;
            }
            _ => buf.push(line),
        }
    }
    let text = buf.join("\n").trim().to_string();
    if !text.is_empty() {
        prose.push(text);
    }
    (code, prose)
}

// r[verify lina.pact.law] r[verify lina.pact.law.impl]
#[test]
fn every_chapter_runs_green() {
    let root = web();
    let mut by_stem: HashMap<String, String> = HashMap::new();
    for dir in ["games", "lessons"] {
        for e in std::fs::read_dir(root.join(dir)).unwrap().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "mimas") {
                by_stem.insert(
                    p.file_stem().unwrap().to_string_lossy().to_lowercase(),
                    std::fs::read_to_string(&p).unwrap(),
                );
            }
        }
    }
    let book = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/lessons/book");
    let mut ts = literate_typeset::Typesetter::new();
    let mut failures = Vec::new();
    let mut chapters = 0;
    for e in std::fs::read_dir(&book).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "lit") {
            continue;
        }
        chapters += 1;
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let lit = std::fs::read_to_string(&p).unwrap();
        // a `data` card's columns come from tablekit (TypeScript), which this
        // test doesn't run; web/test/books.test.ts runs such a chapter whole
        if lit.contains("```data") {
            continue;
        }
        let (code, prose) = split(&lit);
        let src = literate_eval::splice_includes(&code.join("\n"), |n| by_stem.get(&n.to_lowercase()).cloned())
            .unwrap_or_else(|m| panic!("{name}: missing include {m:?}"));
        let rep = literate_eval::run_source(&src);
        if let Some(e) = &rep.compile_error {
            failures.push(format!("{name}: compile error: {e}"));
            continue;
        }
        for r in rep.results.iter().filter(|r| !r.ok) {
            failures.push(format!("{name}: L{} `{}`: {}", r.check.line, r.check.name, r.message));
        }
        let laws = rep.results.iter().filter(|r| r.check.name.starts_with("law ")).count();
        if lit.contains("check |") && laws == 0 {
            failures.push(format!("{name}: a pact states laws, but no law check ran"));
        }
        for text in prose {
            if let Err(e) = ts.render(&text, 820.0, 4.0, "#1b1b1b") {
                failures.push(format!("{name}: prose `{}`: {e}", &text[..text.len().min(40)]));
            }
        }
    }
    assert!(chapters > 0, "no chapters under {}", book.display());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
