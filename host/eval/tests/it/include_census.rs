//! The include census and its gate. Every shipped page (`.lina` under
//! the web root, the code cards of each `.memex`) is spliced, and each
//! `use` is checked against `use.defs.effects`: an import runs none of
//! the used page's top-level code, so a used page whose top level reads
//! a name only the includer defines (a harness loop that reads the
//! submission's `SList`) is a page the includer must `embed`. A `use`
//! like that fails the gate with the line to write instead.
//! `--nocapture` prints every include line with its kind.
//! `cargo test -p literate-eval --test it -- include_census::`

use literate_eval::shipped;

/// A `.memex` chapter's program: its ```lina and ```exercise cards (the
/// stub above `---- answer`), joined by a blank line as the page joins
/// its code cards.
fn lit_code(lit: &str) -> String {
    let mut cards = Vec::new();
    let mut buf: Vec<&str> = Vec::new();
    let mut fence = "";
    let mut answer = false;
    for line in lit.split('\n') {
        let t = line.trim_end();
        if fence.is_empty() && t.starts_with("```") && t.len() > 3 {
            fence = &t[3..];
            answer = false;
        } else if !fence.is_empty() && t == "```" {
            if fence == "lina" || fence == "exercise" {
                cards.push(buf.join("\n"));
            }
            buf.clear();
            fence = "";
        } else if fence == "exercise" && t == "---- answer" {
            answer = true;
        } else if !fence.is_empty() && !answer {
            buf.push(line);
        }
    }
    cards.join("\n\n")
}

// r[verify use.defs.effects]
#[test]
fn no_shipped_use_leaves_code_waiting_for_the_includer() {
    let root = shipped::root();
    // 457 kits and pages and 2,022 chapters on 2026-12-23
    let dirs = ["games", "lessons", "story", "mel", "evalworld"];
    let mut paths = shipped::files(&dirs, &["lina"], 440);
    paths.extend(shipped::files(&dirs, &["memex"], 1900));
    let mut census = Vec::new();
    let mut waiting = Vec::new();
    for p in &paths {
        let raw = std::fs::read_to_string(p).unwrap();
        let own = if p.extension().is_some_and(|e| e == "memex") { lit_code(&raw) } else { raw };
        let rel = p.strip_prefix(&root).unwrap().display().to_string();
        let sites = literate_eval::include_sites(&own);
        if sites.is_empty() {
            continue;
        }
        for s in &sites {
            census.push(format!("{rel}\t{}\t{}", if s.embed { "embed" } else { "use" }, s.name));
        }
        let stem = p.file_stem().unwrap().to_string_lossy().to_string();
        let sp = literate_eval::splice_program(&own, 0, &stem, shipped::resolver_from(p));
        for (page, line) in literate_eval::imports::waiting(&sp.src) {
            let text = sp.src.lines().nth(line - 1).unwrap_or("").trim();
            waiting.push(format!(
                "{rel}: `use \"{page}\";` imports only definitions, but {page}'s top level waits for this page (`{text}`); write `embed \"{page}\";`"
            ));
        }
    }
    println!("include census: {} lines", census.len());
    assert!(census.len() >= 500, "only {} include lines: the card reader or the walk is broken", census.len());
    for c in &census {
        println!("  {c}");
    }
    waiting.sort();
    waiting.dedup();
    assert!(waiting.is_empty(), "{} uses need an embed:\n{}", waiting.len(), waiting.join("\n"));
}
