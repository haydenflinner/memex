//! Page snapshots use the same native library as editor symbol queries.
//! No page code runs here. Each caller owns its memo lifetime.
use lina::native;
use lina::vm::{Ctx, api::Api};
use solve::query::{QueryDb, Report, Tier};
use std::collections::BTreeMap;

// r[impl page.capillary]
pub fn analyze(db: &mut QueryDb, root: &str, pages: &BTreeMap<String, String>) -> Report {
    let workers = if cfg!(target_arch = "wasm32") { 1 } else {
        std::thread::available_parallelism().map_or(1, usize::from)
    };
    crate::symbols::with_library(|library| {
        if root.ends_with(".memex") {
            db.document(root, pages, library, workers, transclusions)
        } else {
            db.pages(&[root.to_owned()], pages, library, workers)
        }
    })
}

fn transclusions(text: &str) -> std::collections::BTreeSet<String> {
    let mut links = std::collections::BTreeSet::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.starts_with("```") { fenced = !fenced; continue; }
        if fenced { continue; }
        for part in line.split('`').step_by(2) {
            for link in literate_page::directives::page_links(part) {
                if !part[..link.start].ends_with('!') { continue; }
                let name = link.name.split('#').next().unwrap_or_default().trim();
                if !name.is_empty() {
                    links.insert(format!("{}.memex", name.trim_end_matches(".memex")));
                }
            }
        }
    }
    links
}

/// Compare two snapshots in one session. The first name is the entry page.
/// Return the counters, diagnostic text and names of checked functions.
/// Explicit inputs make replay independent of other open pages.
#[native]
#[effects()]
#[must_use]
fn compare<'gc>(_ctx: Ctx<'gc>, names: Vec<String>, before: Vec<String>, after: Vec<String>) -> Vec<String> {
    if names.is_empty() || names.len() != before.len() || names.len() != after.len() {
        return vec![String::new(), "Give each page two source texts.".into()];
    }
    let mut db = QueryDb::default();
    let old = names.iter().cloned().zip(before).collect();
    let new = names.iter().cloned().zip(after).collect();
    let first = analyze(&mut db, &names[0], &old);
    let report = if first.artifact.is_none() { first } else { analyze(&mut db, &names[0], &new) };
    let diagnostic = report.diagnostics.iter().map(|d| format!("{} {}", d.code, d.message))
        .collect::<Vec<_>>().join("\n");
    let mut rows = vec![report.stats.to_string(), diagnostic];
    rows.extend(report.stats.checked);
    rows
}

/// Return sorted `def_name -> CodegenKey::hex()` entries for every definition
/// checked by the last passing revision of `db` for `tier`.
// r[impl capillary.codegen-key.host]
pub fn codegen_keys(db: &QueryDb, tier: Tier) -> BTreeMap<String, String> {
    db.codegen_keys(tier)
        .into_iter()
        .map(|(name, key)| (name, key.hex()))
        .collect()
}

fn parse_tier(name: &str) -> Option<Tier> {
    match name {
        "bytecode" => Some(Tier::Bytecode),
        "jit" => Some(Tier::Jit),
        "tsgen" => Some(Tier::Tsgen),
        _ => None,
    }
}

/// Analyze `names`/`sources` and return sorted `"def=hex"` codegen keys for
/// the requested tier (`"bytecode"`, `"jit"`, or `"tsgen"`).
#[native]
#[effects()]
#[must_use]
fn codegen_keys_for<'gc>(
    _ctx: Ctx<'gc>,
    names: Vec<String>,
    sources: Vec<String>,
    tier: String,
) -> Vec<String> {
    if names.is_empty() || names.len() != sources.len() {
        return Vec::new();
    }
    let Some(tier) = parse_tier(&tier) else {
        return Vec::new();
    };
    let mut db = QueryDb::default();
    let pages = names.iter().cloned().zip(sources).collect();
    let report = analyze(&mut db, &names[0], &pages);
    if report.artifact.is_none() {
        return Vec::new();
    }
    codegen_keys(&db, tier)
        .into_iter()
        .map(|(name, hex)| format!("{name}={hex}"))
        .collect()
}

pub(crate) fn install<'gc>(api: &mut Api<'_, 'gc>) {
    let mut module = api.module("capillary");
    module.add(compare);
    module.add(codegen_keys_for);
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify page.capillary]
    #[test]
    fn prose_loops_ignore_examples_and_ordinary_links() {
        let mut db = QueryDb::default();
        let mut pages = BTreeMap::from([
            ("a.memex".into(), "![[b#Dates]]".into()),
            ("b.memex".into(), "[[a]] and `![[a]]`".into()),
        ]);
        assert!(analyze(&mut db, "a.memex", &pages).artifact.is_some());
        pages.insert("b.memex".into(), "![[a]]".into());
        let report = analyze(&mut db, "a.memex", &pages);
        assert_eq!(report.stats.cycles, 1);
        assert_eq!(report.diagnostics[0].path, ["a.memex", "b.memex", "a.memex"]);
        assert!(report.artifact.is_none());
    }

    // r[verify page.capillary]
    #[test]
    fn cross_page_edit_and_recovery() {
        let mut db = QueryDb::default();
        let mut pages = BTreeMap::from([
            ("entry".into(), "use \"kit\";\nfn due() -> int { rate() }".into()),
            ("kit".into(), "fn rate() -> int { 2 }".into()),
        ]);
        let first = analyze(&mut db, "entry", &pages);
        assert!(first.artifact.is_some(), "{first:?}");
        pages.insert("kit".into(), "fn rate() -> int { 3 }".into());
        let next = analyze(&mut db, "entry", &pages);
        assert_eq!(next.stats.checked, ["kit::rate"]);
        pages.insert("kit".into(), "embed \"entry\";".into());
        assert_eq!(analyze(&mut db, "entry", &pages).stats.cycles, 1);
        pages.insert("kit".into(), "fn rate() -> int { 2 }".into());
        assert_eq!(analyze(&mut db, "entry", &pages).artifact, first.artifact);
    }

    // r[verify capillary.codegen-key.host]
    #[test]
    fn codegen_keys_separate_tiers_and_survive_whitespace() {
        let mut db = QueryDb::default();
        let mut pages = BTreeMap::from([
            ("entry".into(), "use \"kit\";\nfn due() -> int { rate() }".into()),
            ("kit".into(), "fn rate() -> int { 2 }".into()),
        ]);
        assert!(analyze(&mut db, "entry", &pages).artifact.is_some());
        let bc = codegen_keys(&db, Tier::Bytecode);
        let jit = codegen_keys(&db, Tier::Jit);
        let ts = codegen_keys(&db, Tier::Tsgen);
        assert!(bc.contains_key("entry::due"));
        assert_ne!(bc["entry::due"], jit["entry::due"]);
        assert_ne!(bc["entry::due"], ts["entry::due"]);
        assert_ne!(jit["entry::due"], ts["entry::due"]);
        pages.insert("kit".into(), "fn rate() -> int {   2   }\n// comment\n".into());
        assert!(analyze(&mut db, "entry", &pages).artifact.is_some());
        assert_eq!(codegen_keys(&db, Tier::Tsgen)["entry::due"], ts["entry::due"]);
    }
}
