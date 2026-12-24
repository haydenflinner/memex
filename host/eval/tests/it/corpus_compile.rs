//! Corpus gate: splice + run every shipped .mimas page and assert each
//! compiles with all `check` lines passing. KNOWN_FAIL pins the pages
//! that fail by design (homework) or for a named reason, each to the
//! outcome it must show; a `use world` page compiles on its
//! own host, and a page that reads data cards compiles against a stub.
//! `DSA_WEB=<dir>` redirects the web root (baseline diffs).
//! `DSA_CORPUS_FILTER=a,b` limits evaluation to paths containing either substring.
//! `DSA_CORPUS_FULL=1` prints each compile error whole.
//! `DSA_CORPUS_HANGS=1` runs the KNOWN_HANG pages too.
//! `cargo test -p literate-eval --test it -- --nocapture corpus_compile::`

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Pages that fail today for known reasons, each with the text its
/// outcome must contain. A known page that fails some other way is a new
/// failure, and one that passes is reported so its entry goes: the list
/// can only shrink. The homework pages fail by design: a starter's checks
/// are red until the student writes the code, and each wrong submission
/// carries the bug its grader is built to catch. Each pins its count, so
/// one more red check on a submission is news too.
const KNOWN_FAIL: &[(&str, &str)] = &[
    ("lessons/dsa-graph-hw.lina", "CHECK-FAIL 1/1"),
    ("lessons/dsa-list-hw.lina", "CHECK-FAIL 1/1"),
    ("lessons/dsa-search-hw.lina", "CHECK-FAIL 2/3"),
    ("lessons/dsa-sort-hw.lina", "CHECK-FAIL 3/3"),
    ("lessons/n2t-ram-hw.lina", "CHECK-FAIL 3/4"),
    ("lessons/n2t-seq-hw.lina", "CHECK-FAIL 3/4"),
    ("lessons/hw1-bob.lina", "CHECK-FAIL 6/6"),
    ("lessons/hw2-dan.lina", "CHECK-FAIL 5/6"),
    ("lessons/hw2-eli.lina", "CHECK-FAIL 3/6"),
    ("lessons/hw2-fay.lina", "CHECK-FAIL 1/6"),
    ("lessons/hw2-gus.lina", "CHECK-FAIL 1/6"),
    ("lessons/hw2-hank.lina", "CHECK-FAIL 3/6"),
    ("lessons/hw3-dan.lina", "CHECK-FAIL 6/6"),
    ("lessons/hw3-eli.lina", "CHECK-FAIL 4/6"),
    ("lessons/hw3-fay.lina", "CHECK-FAIL 1/6"),
    ("lessons/hw3-gus.lina", "CHECK-FAIL 1/6"),
    ("lessons/hw3-hank.lina", "CHECK-FAIL 1/6"),
];

/// Parts: pages whose `include-only` property is set (`meta` in
/// src/lessons.ts and src/games.ts, `EVALWORLD_META` in src/bundle.ts).
/// The app never compiles one alone; its code compiles spliced into each
/// consumer, which the gate covers.
const INCLUDE_ONLY: &[&str] = &[
    "evalworld/take-kit.lina",
    "lessons/hw1-secret.lina",
    "lessons/hw2-secret.lina",
    "lessons/hw3-secret.lina",
    "lessons/hw2-run.lina",
    "lessons/hw3-run.lina",
    "games/racerviz-kit.lina",
];

/// Pages the gate cannot finish at all: their eval does not terminate
/// (a solver burn, not a failed check). One hanging page used to hold
/// the whole corpus — and with it the build lock — for hours. Skipped
/// with a printed line so a later solve fix can retire the entry.
const KNOWN_HANG: &[&str] = &[
    // man-kit burned the solver here until mimas e487cc4 capped the
    // derived-writes fixpoint; it compiles in well under a second now.
];

/// Pages another test owns: `brawl` needs its generated levels chunk,
/// which `tests/it/brawl.rs` builds.
const OWNED_ELSEWHERE: &[&str] = &["games/brawl.lina"];

/// Library modules a bare `use name;` names. Any other bare `use name;`
/// that names a shipped page is the host's splice spelling (sheets-test
/// says `use sheets;`): the page comes in like `use "name";`.
///
/// Every host module belongs here, the `api.module("…")` names in
/// host/eval/src. A module missing from the list and sharing a page's
/// name gets that page spliced in its place: `use paperbot;` spliced
/// games/paperbot.mimas, and `paperbot::estop` read as undefined.
const LIBS: &[&str] = &[
    "std", "game", "sim", "world", "scene", "phys", "squish", "tensor", "cpp", "cad", "cache", "chan", "cov",
    "fuzz", "host", "ink", "io", "jit", "js", "layout", "metrics", "midi", "music", "page", "paperbot",
    "tr", "ws",
];

/// `use page;` lines that name a shipped page, rewritten as the
/// `use "page";` include the splice reads. Linewise, so a quote of the
/// line inside a comment stays as it is.
fn bare_uses_as_includes(src: &str, by_stem: &HashMap<String, String>) -> String {
    src.lines()
        .map(|l| {
            let t = l.trim();
            if let Some(name) = t.strip_prefix("use ").and_then(|r| r.strip_suffix(';')) {
                let name = name.trim();
                if !LIBS.contains(&name)
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                    && by_stem.contains_key(&name.to_lowercase())
                {
                    return format!("use \"{name}\";");
                }
            }
            l.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether the page has a top-level `use name;` line.
fn uses(src: &str, name: &str) -> bool {
    let want = format!("use {name};");
    src.lines().any(|l| l.trim() == want)
}

/// Whether the source calls `data(` as a name of its own (not `x.data(`
/// or `my_data(`) and defines no `fn data(`. A kit's `fn data_bbox` is
/// another name, so it does not count as a definition.
fn needs_data_cards(src: &str) -> bool {
    !src.contains("fn data(") &&
        !src.contains("fn data<") &&
        src.match_indices("data(").any(|(i, _)| {
            i == 0 || {
                let b = src.as_bytes()[i - 1];
                !b.is_ascii_alphanumeric() && b != b'_' && b != b'.'
            }
        })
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

#[test]
fn every_page_compiles() {
    let root = std::env::var("DSA_WEB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../web")));
    let mut paths = Vec::new();
    for dir in ["games", "lessons", "story", "mel", "evalworld"] {
        let d = root.join(dir);
        if d.is_dir() {
            walk(&d, &mut paths);
        }
    }
    paths.sort();
    let mut by_stem: HashMap<String, String> = HashMap::new();
    for p in &paths {
        by_stem
            .entry(p.file_stem().unwrap().to_string_lossy().to_lowercase())
            .or_insert_with(|| std::fs::read_to_string(p).unwrap());
    }
    let mut bad = Vec::new();
    for p in &paths {
        let name = p.strip_prefix(&root).unwrap().to_string_lossy().to_string();
        if let Ok(filter) = std::env::var("DSA_CORPUS_FILTER") {
            if !filter.split(',').any(|part| !part.is_empty() && name.contains(part)) {
                continue;
            }
        }
        // `DSA_CORPUS_HANGS=1` runs them anyway, to see whether a fix
        // retired one (run it alone: a page that hangs takes the job with it)
        if KNOWN_HANG.contains(&name.as_str()) && std::env::var("DSA_CORPUS_HANGS").is_err() {
            println!("{name:32} SKIP known-hang");
            continue;
        }
        if INCLUDE_ONLY.contains(&name.as_str()) {
            println!("{name:32} SKIP include-only");
            continue;
        }
        if OWNED_ELSEWHERE.contains(&name.as_str()) {
            println!("{name:32} SKIP owned by another test");
            continue;
        }
        let own = bare_uses_as_includes(&std::fs::read_to_string(p).unwrap(), &by_stem);
        let known = KNOWN_FAIL.iter().find(|(k, _)| *k == name).map(|(_, why)| *why);
        let src =
            match literate_eval::splice_includes(&own, |n| by_stem.get(&n.to_lowercase()).cloned())
            {
                Ok(s) => s,
                Err(missing) => {
                    let outcome = format!("SPLICE-FAIL {missing:?}");
                    println!("{name:32} {outcome}");
                    if !known.is_some_and(|k| outcome.contains(k)) {
                        bad.push(format!("{name}: {outcome}"));
                    }
                    continue;
                }
            };
        let full = std::env::var("DSA_CORPUS_FULL").is_ok();
        let head = |msg: String| -> String {
            // `DSA_CORPUS_FULL=1` prints the whole diagnostic, not its head
            if full { msg } else { msg[..msg.floor_char_boundary(200)].to_string() }
        };
        // A `use world` page runs on its own host, not the
        // check worker: the gate compiles it there, as the app mounts it.
        // Checks on such a page are not run here.
        let host = if uses(&src, "world") {
            Some(("world", literate_eval::world::World::compile(&src).err()))
        } else {
            None
        };
        // `detail` is the whole diagnostic: a KNOWN_FAIL reason may sit
        // past the printed head
        let mut detail = String::new();
        let (outcome, passed) = if let Some((h, err)) = host {
            match err {
                Some(e) => {
                    detail = e.clone();
                    (format!("COMPILE-FAIL {}", head(e)), false)
                }
                None => (format!("ok-compile ({h} host)"), true),
            }
        } else {
            // A page that reads data cards gets the accessor the app
            // prepends (src/datakit.ts). The cards' rows live in the
            // app's page specs, not here, so the stub serves one dummy
            // row: the compile is gated, the checks are not.
            let stubbed = needs_data_cards(&src);
            let src = if stubbed {
                format!(
                    "use std::polars::*;\nfn data(_name: str) -> DataFrame! {{\n    std::polars::from_csv(\"k\\n1\\n\")!\n}}\n{src}"
                )
            } else {
                src
            };
            let rep = literate_eval::run_source(&src);
            // `DSA_LINT_REPORT=1` dumps every compile warning each page
            // earns — the corpus's lint-noise meter, for tuning a lint that
            // is precise enough to gate on.
            if std::env::var("DSA_LINT_REPORT").is_ok() {
                for w in &rep.compile_warnings {
                    println!("{name:32}   warn {}:{}: {}", w.file, w.line, w.text);
                }
            }
            if rep.has_compile_error() {
                detail = rep.compile_error.clone().unwrap_or_default();
                let msg = if full { rep.compile_error.clone().unwrap_or_default() } else { rep.summary() };
                (format!("COMPILE-FAIL {}", head(msg)), false)
            } else if stubbed {
                (format!("ok-compile (data cards stubbed; {} checks not gated)", rep.check_count()), true)
            } else if let Some(error) = &rep.top_level_error {
                (format!("RUNTIME-FAIL {error}"), false)
            } else if rep.failed() > 0 {
                (format!("CHECK-FAIL {}/{}", rep.failed(), rep.check_count()), false)
            } else {
                (format!("ok ({} checks)", rep.check_count()), true)
            }
        };
        println!("{name:32} {outcome}");
        match known {
            Some(_) if passed => bad.push(format!("{name}: passes now ({outcome}); drop it from KNOWN_FAIL")),
            Some(k) if !outcome.contains(k) && !detail.contains(k) => bad.push(format!("{name}: {outcome} (KNOWN_FAIL expects `{k}`)")),
            Some(_) => {}
            None if !passed => bad.push(format!("{name}: {outcome}")),
            None => {}
        }
    }
    // an entry naming a page that is gone
    for (k, _) in KNOWN_FAIL {
        if !root.join(k).exists() {
            bad.push(format!("{k}: in KNOWN_FAIL but not in the corpus"));
        }
    }
    assert!(bad.is_empty(), "new corpus failures:\n{}", bad.join("\n"));
}
