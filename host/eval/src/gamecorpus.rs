//! Shared source and naming helpers for the shipped-game wasm corpus.

use std::collections::HashMap;

/// Read one shipped `.lina` page or include from the web corpus roots.
pub fn read_game(name: &str) -> Option<String> {
    for dir in ["games", "lessons", "story", "mel"] {
        let p = format!("{}/../web/{dir}/{name}.lina", env!("CARGO_MANIFEST_DIR"));
        if let Ok(s) = std::fs::read_to_string(&p) {
            return Some(s);
        }
    }
    None
}

/// Splice includes, and give `data()` pages their per-game CSV frame.
///
/// The CSV shim mirrors the browser/search harness: source text stays
/// line-stable because the shim is prefixed before instrumentation.
pub fn splice_game(name: &str) -> Result<String, String> {
    let own = read_game(name).ok_or_else(|| format!("read {name}.lina"))?;
    let spliced = crate::splice_includes(&own, |inc| read_game(inc))
        .map_err(|missing| format!("{name}: missing includes {missing:?}"))?;
    if spliced.contains("data(\"") {
        let path = format!("{}/../../lina/search/{name}/level.csv", env!("CARGO_MANIFEST_DIR"));
        let csv = std::fs::read_to_string(&path)
            .map_err(|e| format!("{name} reads data cards, and {path}: {e}"))?
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
        return Ok(format!(
            "use std::polars::*;\nfn data(name: str) -> DataFrame! {{\n    std::polars::from_csv(\"{csv}\")!\n}}\n{spliced}"
        ));
    }
    Ok(spliced)
}

/// Map compiler body ids back to module/function names for reports.
pub fn body_names(program: &lina::vm::Program) -> HashMap<usize, String> {
    let mut names = HashMap::new();
    fn walk(m: &lina::vm::Module, prefix: &str, names: &mut HashMap<usize, String>) {
        for (n, f) in &m.functions {
            names.insert(f.body.index(), format!("{prefix}{n}"));
        }
        for (n, sub) in &m.modules {
            walk(sub, &format!("{prefix}{n}::"), names);
        }
    }
    walk(&program.root, "", &mut names);
    names.insert(program.entry.index(), "<top-level>".into());
    names
}
