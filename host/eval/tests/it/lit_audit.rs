//! Audit for the corpus coordinate sweeps (y-up on 2026-11-14, back to
//! y-down on 2026-12-04): every swept .memex outside the dedicated suites
//! (ninabook/dcic/lphw/sixbirds/egraphs) through the real eval path —
//! lina cards concat, `use` spliced, compile clean, checks pass.

use literate_eval::shipped;

fn cells(lit: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf: Vec<&str> = Vec::new();
    let mut fence = "";
    for line in lit.split('\n') {
        let t = line.trim_end();
        if fence.is_empty() && t.starts_with("```") && t.len() > 3 {
            fence = &t[3..];
        } else if !fence.is_empty() && t == "```" {
            if fence == "lina" {
                out.push(buf.join("\n"));
            }
            buf.clear();
            fence = "";
        } else if !fence.is_empty() {
            buf.push(line);
        }
    }
    out
}

/// `widgetkit`'s scalar lets: a ```widget card binds `name = default`
/// ahead of the page code. Only the scalar kinds the migrated chapters
/// use are handled; a `form` or unknown spec makes the audit skip.
fn widget_lets(lit: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut fence = "";
    let mut buf: Vec<&str> = Vec::new();
    let flush = |fence: &str, buf: &mut Vec<&str>, out: &mut Vec<String>| -> bool {
        if fence != "widget" {
            buf.clear();
            return true;
        }
        let mut lines = buf.iter();
        let Some(name) = lines.next().map(|l| l.trim()) else {
            buf.clear();
            return true;
        };
        let Some(spec) = lines.next().map(|l| l.trim()) else {
            return false;
        };
        let Some((kind, val)) = spec.split_once('=') else {
            return false;
        };
        let (kind, val) = (kind.trim().split(' ').next().unwrap_or(""), val.trim());
        let src = match kind {
            "number" | "check" => format!("let {name} = {val};"),
            "dropdown" | "radio" | "text" | "area" | "date" => {
                format!("let {name} = \"{val}\";")
            }
            _ => return false,
        };
        out.push(src);
        buf.clear();
        true
    };
    for line in lit.split('\n') {
        let t = line.trim_end();
        if fence.is_empty() && t.starts_with("```") && t.len() > 3 {
            fence = match t[3..].to_string().leak() as &str {
                f => f,
            };
        } else if !fence.is_empty() && t == "```" {
            if !flush(fence, &mut buf, &mut out) {
                return None;
            }
            fence = "";
        } else if !fence.is_empty() {
            buf.push(line);
        }
    }
    Some(out)
}

#[test]
fn migrated_lit_chapters_compile_and_check() {
    let root = shipped::root();
    // wost.memex's ```goose card needs goosegen's `Gpu` tail (web-only,
    // assemble.ts); its cells don't compile under run_source alone.
    let mut paths = vec![root.join("lessons/cars-physics.memex"), root.join("lessons/build-your-own-paint.memex")];
    // 4 + 16 + 8 chapters on 2026-12-23
    paths.extend(shipped::files(&["lessons/env", "lessons/htc", "lessons/art"], &["memex"], 28));
    let mut ran = 0;
    let mut failures = Vec::new();
    for p in &paths {
        let name = p.strip_prefix(&root).unwrap().display().to_string();
        let lit = std::fs::read_to_string(p).unwrap();
        if lit.contains("```data") {
            continue;
        }
        let Some(widgets) = widget_lets(&lit) else {
            continue;
        };
        let code = [widgets.join("\n"), cells(&lit).join("\n")].join("\n");
        if code.trim().is_empty() {
            continue;
        }
        let src = match literate_eval::splice_includes(&code, shipped::resolver_from(p)) {
            Ok(s) => s,
            Err(m) => {
                failures.push(format!("{name}: missing include {m:?}"));
                continue;
            }
        };
        ran += 1;
        let rep = literate_eval::run_source(&src);
        if let Some(e) = &rep.compile_error {
            failures.push(format!("{name}: compile error: {e}"));
            continue;
        }
        for r in rep.results.iter().filter(|r| !r.ok) {
            failures.push(format!(
                "{name}: L{} `{}`: {}",
                r.check.line, r.check.name, r.message
            ));
        }
    }
    println!("audited {ran} of {} chapters", paths.len());
    assert!(ran >= 10, "only {ran} chapters have code: the card reader is broken");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
