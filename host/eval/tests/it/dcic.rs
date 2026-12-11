//! Every DCIC chapter (`web/lessons/dcic/*.memex`) through the real eval path:
//! its ```lina cards compile as one source, every `check` line
//! passes (strictly), the top-level run reaches the end without a fault,
//! every binding's picture (and any `show_*` panel) draws and typesets, and
//! every prose card typesets. The native twin of `web/test/chapters.test.ts`.

use literate_eval::{live_draws_diag, run_source};

thread_local! {
    /// `Typesetter::new()` pays a font search once, so each par_map
    /// worker keeps its own rather than contending on a shared one.
    static TS: std::cell::RefCell<literate_typeset::Typesetter> =
        std::cell::RefCell::new(literate_typeset::Typesetter::new());
}

struct Card {
    code: bool,
    text: String,
}

/// `web/src/chapter.ts`'s `parseChapter`: ```lina fences split prose runs.
fn cards(src: &str) -> Vec<Card> {
    let mut out = Vec::new();
    let mut buf: Vec<&str> = Vec::new();
    let mut in_code = false;
    let mut flush = |in_code: bool, buf: &mut Vec<&str>| {
        let text = buf.join("\n").trim().to_string();
        if !text.is_empty() {
            out.push(Card {
                code: in_code,
                text,
            });
        }
        buf.clear();
    };
    for line in src.split('\n') {
        let t = line.trim_end();
        if !in_code && t == "```lina" || line.trim() == "```lina" {
            flush(false, &mut buf);
            in_code = true;
        } else if in_code && t == "```" {
            flush(true, &mut buf);
            in_code = false;
        } else {
            buf.push(line);
        }
    }
    flush(in_code, &mut buf);
    out
}

#[test]
fn dcic_chapters_compile_check_draw_and_typeset() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/lessons/dcic");
    let kit_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/lessons/dcic-kit.lina");
    let kit = std::fs::read_to_string(kit_path).unwrap();

    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "lit"))
        .collect();
    paths.sort();
    assert!(
        paths.len() >= 20,
        "expected the DCIC chapters, found {}",
        paths.len()
    );

    // Chapters are independent, compile+draw+typeset fans out across
    // par_map's workers (a Typesetter per thread, see TS above);
    // failures collect per chapter and concatenate in chapter order.
    let failures: Vec<String> = literate_eval::par_map(&paths, |path| {
        let mut failures = vec![];
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let cards = cards(&std::fs::read_to_string(&path).unwrap());
        let mut src = cards
            .iter()
            .filter(|c| c.code)
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        // a chapter gets the kit only if it asks (`use "dcic-kit";`), as in the app
        if src.contains("use \"dcic-kit\"") {
            src += "\n\n";
            src += &kit;
        }

        let report = run_source(&src);
        if report.has_compile_error() {
            failures.push(format!("{name}: compile error"));
        }
        let bad: Vec<_> = report
            .results
            .iter()
            .filter(|r| !r.ok)
            .map(|r| format!("{}: {}", r.check.left, r.message))
            .collect();
        if report.check_count() == 0 {
            failures.push(format!("{name}: no checks ran"));
        }
        for b in &bad {
            failures.push(format!("{name}: check {b}"));
        }

        match live_draws_diag(&src, true, None) {
            Ok(out) => {
                // a faulting top-level `let` stops the run: every binding after
                // it, and every `#m.` value in the prose, goes missing
                for p in out.prints.iter().filter(|p| p.warn) {
                    failures.push(format!("{name}: line {}: {}", p.line, p.text));
                }
                let typeset =
                    |what: &str, prims: &[literate_eval::LivePrim], failures: &mut Vec<String>| {
                        for p in prims {
                            match &p.prim {
                                literate_eval::DrawPrim::Prose { markup, .. }
                                | literate_eval::DrawPrim::Table { markup, .. } => {
                                    let r = TS.with(|ts| {
                                        ts.borrow_mut().render(markup, 820.0, 4.0, "#1b1b1b")
                                    });
                                    if let Err(e) = r {
                                        failures.push(format!("{name}: {what}: {e}"));
                                    }
                                }
                                _ => {}
                            }
                        }
                    };
                for s in out.scenes.iter().filter(|s| s.name.starts_with("show_")) {
                    if let Some(e) = &s.error {
                        failures.push(format!("{name}: {}: {e}", s.name));
                    }
                    typeset(&s.name, &s.prims, &mut failures);
                }
                for (n, prims) in &out.env_draws {
                    typeset(n, prims, &mut failures);
                }
            }
            Err(e) => failures.push(format!("{name}: live draws: {e}")),
        }

        for c in cards.iter().filter(|c| !c.code) {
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
