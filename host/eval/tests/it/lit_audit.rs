//! Audit for the corpus coordinate sweeps (y-up on 2026-11-14, back to
//! y-down on 2026-12-04): every swept .memex outside the dedicated suites
//! (ninabook/dcic/lphw/sixbirds/egraphs) through the real eval path —
//! mimas cards concat, `use` spliced, compile clean, checks pass.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn web() -> PathBuf {
    std::env::var("DSA_WEB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../web"))
}

fn cells(lit: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf: Vec<&str> = Vec::new();
    let mut fence = "";
    for line in lit.split('\n') {
        let t = line.trim_end();
        if fence.is_empty() && t.starts_with("```") && t.len() > 3 {
            fence = &t[3..];
        } else if !fence.is_empty() && t == "```" {
            if fence == "mimas" {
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
    let root = web();
    let mut by_stem: HashMap<String, String> = HashMap::new();
    for dir in ["games", "lessons", "story", "mel"] {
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
    // wost.memex's ```goose card needs goosegen's `Gpu` tail (web-only,
    // assemble.ts); its cells don't compile under run_source alone.
    let mut paths = vec![root.join("lessons/cars-physics.memex"), root.join("lessons/build-your-own-paint.memex")];
    let env = root.join("lessons/env");
    for e in std::fs::read_dir(&env).unwrap().flatten() {
        if e.path().extension().is_some_and(|x| x == "lit") {
            paths.push(e.path());
        }
    }
    for sub in ["htc", "art"] {
        for e in std::fs::read_dir(root.join("lessons").join(sub)).unwrap().flatten() {
            if e.path().extension().is_some_and(|x| x == "lit") {
                paths.push(e.path());
            }
        }
    }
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
        let src = match literate_eval::splice_includes(&code, |n| {
            by_stem.get(&n.to_lowercase()).cloned()
        }) {
            Ok(s) => s,
            Err(m) => {
                failures.push(format!("{name}: missing include {m:?}"));
                continue;
            }
        };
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
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
