//! Batch discovery and sync (`tsgen sync` / `tsgen check-all`).
//!
//! Discovers every `.mimas` source under:
//! - `host/web/rules/**/*.mimas`      -> `host/web/src/**/*.gen.ts` (+ `host/web/test/**/*.gen.test.ts` when checks exist)
//! - `host/web/components/**/*.mimas` -> `host/web/src/**/*.gen.svelte`
//! - `host/web/stores/**/*.mimas`     -> `host/web/src/app/state/**/*.gen.svelte.ts`
//! - `host/web/checks/**/*.test.lina` -> `host/web/test/**/*.gen.test.ts` (tests only)
//!
//! Next to every `.gen.ts` / `.gen.svelte.ts` module, `sync` also writes an
//! import shim: a two-line `export * from './x.gen.ts'` file at the module's
//! own import path (`x.ts`, `x.svelte.ts`). Callers import that path, so the
//! shims are build output too and are never committed. `sync` lists them in
//! a generated, self-ignoring `host/web/src/.gitignore`, so `git status`
//! stays clean. A source can move or drop its shim with one line:
//! `// tsgen-shim: other.ts` (a path next to the module) or
//! `// tsgen-shim: none`. A named path wins over another module's default.

use crate::{Paths, cache::ChunkCache, eject_in_cached, eject_store_in, eject_svelte_in, eject_tests_in};
use parse::lex::{Lexer, TokKind};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    Rule,
    Component,
    Store,
    /// `host/web/checks/**/*.test.lina`: one tests-only file.
    TestsOnly,
}

#[derive(Debug, Clone)]
pub struct Job {
    pub kind: TargetKind,
    pub source: String,
    pub module: String,
    pub tests: Option<String>,
    /// What the source asks for with `// tsgen-shim: ...`.
    pub shim: ShimAsk,
}

/// A source's request for its import shim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShimAsk {
    /// The module's own path without `.gen` (`x.gen.ts` -> `x.ts`).
    Default,
    /// `// tsgen-shim: none`.
    None,
    /// `// tsgen-shim: name.ts`: a repo-relative path next to the module.
    At(String),
}

/// The first line of every import shim. Also how `sync` tells a shim it
/// wrote from a hand-written file it must never touch.
pub const SHIM_MARK: &str = "// Generated from Nina (";

/// The generated ignore file that lists every shim.
pub const SHIM_IGNORE: &str = "host/web/src/.gitignore";

/// The import shim's text for `module` ejected from `source`.
pub fn shim_text(source: &str, module: &str, shim: &str) -> String {
    let module_dir = module.rsplit_once('/').map_or("", |(d, _)| d);
    let shim_dir = shim.rsplit_once('/').map_or("", |(d, _)| d);
    let base = module.rsplit_once('/').map_or(module, |(_, b)| b);
    debug_assert_eq!(module_dir, shim_dir, "a shim sits next to its module");
    format!("{SHIM_MARK}`{source}` -> `{module}`).\nexport * from './{base}';\n")
}

/// `x.gen.ts` -> `x.ts`, `x.gen.svelte.ts` -> `x.svelte.ts`; a component has no shim.
fn default_shim(job: &Job) -> Option<String> {
    if job.kind == TargetKind::Component || job.kind == TargetKind::TestsOnly {
        return None;
    }
    let (dir, base) = job.module.rsplit_once('/')?;
    let plain = base
        .strip_suffix(".gen.svelte.ts")
        .map(|s| format!("{s}.svelte.ts"))
        .or_else(|| base.strip_suffix(".gen.ts").map(|s| format!("{s}.ts")))?;
    Some(format!("{dir}/{plain}"))
}

fn read_shim_ask(src: &str, module: &str) -> Result<ShimAsk, String> {
    let mut ask = ShimAsk::Default;
    for line in src.lines() {
        let Some(rest) = line.trim_start().strip_prefix("// tsgen-shim:") else { continue };
        let name = rest.trim();
        if ask != ShimAsk::Default {
            return Err("more than one `// tsgen-shim:` line".into());
        }
        if name == "none" {
            ask = ShimAsk::None;
            continue;
        }
        if name.is_empty() || name.contains('/') || !name.ends_with(".ts") || name.contains(".gen.") {
            return Err(format!(
                "`// tsgen-shim: {name}` must name a `.ts` file next to the module (no `/`, no `.gen.`), or `none`"
            ));
        }
        let dir = module.rsplit_once('/').map_or("", |(d, _)| d);
        ask = ShimAsk::At(format!("{dir}/{name}"));
    }
    Ok(ask)
}

/// Every import shim to write, as `(shim path, job index)`, plus errors.
/// A path a source names wins over the same path as another module's default.
pub fn plan_shims(jobs: &[Job]) -> (std::collections::BTreeMap<String, usize>, Vec<String>) {
    use std::collections::BTreeMap;
    let mut named: BTreeMap<String, usize> = BTreeMap::new();
    let mut errors = Vec::new();
    for (i, job) in jobs.iter().enumerate() {
        if let ShimAsk::At(path) = &job.shim {
            if job.kind == TargetKind::Component {
                errors.push(format!("{}: a component has no import shim", job.source));
            } else if let Some(&j) = named.get(path) {
                errors.push(format!("{}: `{path}` is already the shim of {}", job.source, jobs[j].source));
            } else {
                named.insert(path.clone(), i);
            }
        }
    }
    let mut plan = named.clone();
    for (i, job) in jobs.iter().enumerate() {
        if job.shim != ShimAsk::Default {
            continue;
        }
        let Some(path) = default_shim(job) else { continue };
        if named.contains_key(&path) {
            continue;
        }
        if let Some(&j) = plan.get(&path) {
            errors.push(format!("{}: `{path}` is already the shim of {}", job.source, jobs[j].source));
            continue;
        }
        plan.insert(path, i);
    }
    (plan, errors)
}

/// The generated ignore file's text for these shim paths.
pub fn shim_ignore_text<'a>(shims: impl Iterator<Item = &'a String>) -> String {
    let mut out = String::from(
        "# Generated by tsgen (host/tsgen): the import shims `tools/tsgen sync` writes\n\
         # next to each ejected module. They are build output and never committed.\n\
         # Do not edit this file; sync rewrites it.\n\
         /.gitignore\n",
    );
    let prefix = format!("{}/", SHIM_IGNORE.rsplit_once('/').unwrap().0);
    for s in shims {
        if let Some(rel) = s.strip_prefix(&prefix) {
            out.push('/');
            out.push_str(rel);
            out.push('\n');
        }
    }
    out
}

fn is_shim_text(text: &str) -> bool {
    text.starts_with(SHIM_MARK)
}

fn collect_existing_shims(repo_root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_existing_shims(repo_root, &path, out);
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else { continue };
        if !name.ends_with(".ts") || is_gen_file(&path) {
            continue;
        }
        let mut head = [0u8; 32];
        let n = fs::File::open(&path)
            .and_then(|mut f| std::io::Read::read(&mut f, &mut head))
            .unwrap_or(0);
        if head[..n].starts_with(SHIM_MARK.as_bytes()) {
            let rel = path.strip_prefix(repo_root).unwrap_or(&path);
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

#[derive(Debug, Default)]
pub struct BatchReport {
    pub total: usize,
    pub written: usize,
    pub unchanged: usize,
    pub removed: usize,
    pub stale: Vec<String>,
    pub errors: Vec<String>,
    pub cache_hits: usize,
    pub cache_misses: usize,
    pub cache_entries: usize,
}

fn is_gen_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    name.ends_with(".gen.ts")
        || name.ends_with(".gen.svelte.ts")
        || name.ends_with(".gen.svelte")
        || name.ends_with(".gen.test.ts")
}

fn collect_existing_gen_files(repo_root: &Path, dir: &Path, out: &mut Vec<String>) {
    if !dir.is_dir() {
        return;
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_existing_gen_files(repo_root, &path, out);
        } else if is_gen_file(&path) {
            let rel = path.strip_prefix(repo_root).unwrap_or(&path);
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// The folders whose sources eject as plain modules (`TargetKind::Rule`),
/// each with the folder its modules land in.
pub const RULE_ROOTS: &[(&str, &str)] = &[
    ("host/web/rules", "host/web/src"),
    ("host/web/memex", "host/web/src"),
];

/// The module `tsgen sync` writes for the rule source `source` (a
/// repo-relative path): `host/web/memex/a/x.lina` is
/// `host/web/src/a/x.gen.ts`, and `x.svelte.lina` is `x.gen.svelte.ts`.
/// `None` when no rule root holds it.
pub fn rule_module_for(source: &str) -> Option<String> {
    let norm = source.replace('\\', "/");
    RULE_ROOTS.iter().find_map(|(src, out)| {
        let sub = norm.strip_prefix(src)?.strip_prefix('/')?;
        let stem = sub
            .strip_suffix(".lina")
            .or_else(|| sub.strip_suffix(".mimas"))?;
        Some(match stem.strip_suffix(".svelte") {
            Some(base) => format!("{out}/{base}.gen.svelte.ts"),
            None => format!("{out}/{stem}.gen.ts"),
        })
    })
}

/// Discover all `.mimas` ejection jobs under `repo_root/host/web`.
pub fn discover(repo_root: &Path) -> Vec<Job> {
    let mut jobs = Vec::new();
    for (src, out) in RULE_ROOTS {
        collect_dir(
            repo_root,
            &repo_root.join(src),
            src,
            out,
            Some("host/web/test"),
            ".gen.ts",
            TargetKind::Rule,
            &mut jobs,
        );
    }
    collect_dir(
        repo_root,
        &repo_root.join("host/web/components"),
        "host/web/components",
        "host/web/src",
        None,
        ".gen.svelte",
        TargetKind::Component,
        &mut jobs,
    );
    collect_dir(
        repo_root,
        &repo_root.join("host/web/stores"),
        "host/web/stores",
        "host/web/src/app/state",
        None,
        ".gen.svelte.ts",
        TargetKind::Store,
        &mut jobs,
    );
    collect_tests_only(repo_root, &repo_root.join("host/web/checks"), "host/web/checks", "host/web/test", &mut jobs);
    jobs.sort_by(|a, b| a.source.cmp(&b.source));
    jobs
}

/// `host/web/checks/**/x.test.lina` files eject to `host/web/test/**/x.gen.test.ts`.
/// They hold checks over code that is not one Nina module: plain
/// `src/*.ts`, several modules at once, or files on disk. `checks/` and
/// `test/` sit side by side, so an import specifier reads the same from both.
fn collect_tests_only(repo_root: &Path, dir: &Path, src_prefix: &str, out_prefix: &str, out: &mut Vec<Job>) {
    if !dir.is_dir() {
        return;
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if path.is_dir() {
            collect_tests_only(repo_root, &path, src_prefix, out_prefix, out);
            continue;
        }
        if !name.ends_with(".test.lina") {
            continue;
        }
        let rel = path.strip_prefix(repo_root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        let Some(sub) = rel.strip_prefix(&format!("{src_prefix}/")).and_then(|s| s.strip_suffix(".test.lina")) else {
            continue;
        };
        let module = format!("{out_prefix}/{sub}.gen.test.ts");
        // a tests file is imported by nothing, so it has no import shim
        out.push(Job { kind: TargetKind::TestsOnly, source: rel, module, tests: None, shim: ShimAsk::None });
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_dir(
    repo_root: &Path,
    dir: &Path,
    src_prefix: &str,
    out_prefix: &str,
    test_prefix: Option<&str>,
    out_ext: &str,
    kind: TargetKind,
    out: &mut Vec<Job>,
) {
    if !dir.is_dir() {
        return;
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_dir(repo_root, &path, src_prefix, out_prefix, test_prefix, out_ext, kind, out);
            continue;
        }
        if !matches!(path.extension().and_then(|s| s.to_str()), Some("lina" | "mimas")) {
            continue;
        }
        let rel_to_root = path.strip_prefix(repo_root).unwrap_or(&path);
        let rel_str = rel_to_root.to_string_lossy().replace('\\', "/");
        if rel_str == crate::JS_GLOBALS {
            // ambient stubs every module may name: preloaded, never ejected
            continue;
        }
        let Some(sub) = rel_str.strip_prefix(&format!("{src_prefix}/")) else {
            continue;
        };
        let Some(stem) = sub.strip_suffix(".lina").or_else(|| sub.strip_suffix(".mimas")) else {
            continue;
        };
        let module = if kind == TargetKind::Rule && stem.ends_with(".svelte") {
            let base = stem.strip_suffix(".svelte").unwrap();
            format!("{out_prefix}/{base}.gen.svelte.ts")
        } else {
            format!("{out_prefix}/{stem}{out_ext}")
        };
        let src = fs::read_to_string(&path).unwrap_or_default();
        let tests = test_prefix.and_then(|tp| {
            has_top_level_check(&src).then(|| format!("{tp}/{stem}.gen.test.ts"))
        });
        // A bad `// tsgen-shim:` line is reported by `run_all`; here it falls back.
        let shim = read_shim_ask(&src, &module).unwrap_or(ShimAsk::Default);
        out.push(Job { kind, source: rel_str, module, tests, shim });
    }
}

/// Eject or check every discovered `.mimas` module under `repo_root`.
pub fn run_all(repo_root: &Path, check_only: bool) -> BatchReport {
    let jobs = discover(repo_root);
    let mut rep = BatchReport { total: jobs.len(), ..Default::default() };
    let mut expected_outputs = BTreeSet::new();
    let mut owner: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for job in &jobs {
        for out in std::iter::once(&job.module).chain(job.tests.iter()) {
            expected_outputs.insert(out.clone());
            if let Some(prior) = owner.insert(out.clone(), job.source.clone()) {
                rep.errors.push(format!("{out}: both {prior} and {} eject to it; rename one", job.source));
            }
        }
    }
    let (shims, shim_errors) = plan_shims(&jobs);
    rep.errors.extend(shim_errors);
    let mut shim_of: Vec<Option<String>> = vec![None; jobs.len()];
    for (path, &i) in &shims {
        shim_of[i] = Some(path.clone());
    }
    let mut chunk_cache = ChunkCache::with_disk_dir(repo_root.join(".memex-cache/tsgen-chunks"));
    for (job, shim) in jobs.into_iter().zip(shim_of) {
        let src_path = repo_root.join(&job.source);
        let src = match fs::read_to_string(&src_path) {
            Ok(s) => s,
            Err(e) => {
                rep.errors.push(format!("{}: {e}", job.source));
                continue;
            }
        };
        let paths = Paths {
            source: &job.source,
            module: &job.module,
            tests: job.tests.as_deref(),
        };
        let res = match job.kind {
            TargetKind::Rule => eject_in_cached(repo_root, &src, &paths, &mut chunk_cache),
            TargetKind::Component => eject_svelte_in(repo_root, &src, &paths),
            TargetKind::Store => eject_store_in(repo_root, &src, &paths),
            TargetKind::TestsOnly => eject_tests_in(repo_root, &src, &paths),
        };
        if let Err(e) = read_shim_ask(&src, &job.module) {
            rep.errors.push(format!("{}: {e}", job.source));
        }
        let ejected = match res {
            Ok(e) => e,
            Err(refusals) => {
                for r in refusals {
                    rep.errors.push(format!("{}:{r}", job.source));
                }
                continue;
            }
        };
        let mut shim = shim;
        if let Some(p) = shim.as_deref() {
            // Never overwrite a hand-written file that sits at the shim's path.
            if fs::read_to_string(repo_root.join(p)).is_ok_and(|disk| !is_shim_text(&disk)) {
                rep.errors.push(format!(
                    "{p}: a hand-written file sits at the import shim path of {}; move it, or add `// tsgen-shim: none` to the source",
                    job.source
                ));
                shim = None;
            }
        }
        let shim_body = shim.as_deref().map(|p| shim_text(&job.source, &job.module, p));
        let pairs = [
            (Some(job.module.as_str()), Some(ejected.module.as_str())),
            (job.tests.as_deref(), ejected.tests.as_deref()),
            (shim.as_deref(), shim_body.as_deref()),
        ];
        let mut any_changed = false;
        for (rel_opt, text_opt) in pairs {
            let (Some(rel), Some(text)) = (rel_opt, text_opt) else { continue };
            let abs = repo_root.join(rel);
            let same = fs::read_to_string(&abs).is_ok_and(|disk| disk == text);
            if same {
                continue;
            }
            if check_only {
                rep.stale.push(format!("{rel} is stale (from {})", job.source));
            } else {
                if let Some(parent) = abs.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                match fs::write(&abs, text) {
                    Ok(()) => any_changed = true,
                    Err(e) => rep.errors.push(format!("{rel}: {e}")),
                }
            }
        }
        if !check_only {
            if any_changed {
                rep.written += 1;
            } else {
                rep.unchanged += 1;
            }
        }
    }
    // Prune (or report as stale) any orphaned `.gen.*` files under `host/web/src`
    // and `host/web/test` whose `.mimas` source was removed or renamed.
    let mut existing = Vec::new();
    collect_existing_gen_files(repo_root, &repo_root.join("host/web/src"), &mut existing);
    collect_existing_gen_files(repo_root, &repo_root.join("host/web/test"), &mut existing);
    // Shims: the same, told apart from hand-written `.ts` by their first line.
    collect_existing_shims(repo_root, &repo_root.join("host/web/src"), &mut existing);
    for rel in existing {
        if expected_outputs.contains(&rel) || shims.contains_key(&rel) {
            continue;
        }
        if check_only {
            rep.stale.push(format!("{rel} is an orphan (no matching .lina source)"));
        } else {
            let abs = repo_root.join(&rel);
            match fs::remove_file(&abs) {
                Ok(()) => rep.removed += 1,
                Err(e) => rep.errors.push(format!("{rel}: failed to remove orphan: {e}")),
            }
        }
    }
    // The generated ignore file that keeps every shim out of git.
    if !shims.is_empty() {
        // A hand-written file at a shim path (an error above) is never ignored.
        let owned = shims
            .keys()
            .filter(|p| fs::read_to_string(repo_root.join(p)).map_or(true, |disk| is_shim_text(&disk)));
        let text = shim_ignore_text(owned);
        let abs = repo_root.join(SHIM_IGNORE);
        if !fs::read_to_string(&abs).is_ok_and(|disk| disk == text) {
            if check_only {
                rep.stale.push(format!("{SHIM_IGNORE} is stale (it lists the import shims)"));
            } else if let Err(e) = fs::write(&abs, text) {
                rep.errors.push(format!("{SHIM_IGNORE}: {e}"));
            }
        }
    }
    let _ = chunk_cache.save_dirty();
    let st = chunk_cache.stats();
    rep.cache_hits = st.hits;
    rep.cache_misses = st.misses;
    rep.cache_entries = st.entries;
    rep
}

/// True when `src` contains a top-level `check` token (outside strings,
/// comments, and nested blocks). Replaces line-prefix scanning so multiline
/// string templates that emit Lina `check` lines are not misclassified.
fn has_top_level_check(src: &str) -> bool {
    let mut depth: i32 = 0;
    for tok in Lexer::new(src, 0, String::new()) {
        match tok.kind {
            TokKind::LeftBrace => depth += 1,
            TokKind::RightBrace => depth = (depth - 1).max(0),
            TokKind::Ident("check") if depth == 0 => {
                let start = tok.location.span().start();
                let line_prefix = src[..start].rsplit('\n').next().unwrap_or("");
                if line_prefix.trim().is_empty() {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::has_top_level_check;

    #[test]
    fn ignores_check_inside_multiline_strings_and_comments() {
        let tmpl = "fn emit() -> str {\n    return \"\ncheck 1 == 1\n\";\n}\n";
        assert!(!has_top_level_check(tmpl));

        let triple = "const PROBE: str = \"\"\"\ncheck 1 == 1\n\"\"\";\n";
        assert!(!has_top_level_check(triple));

        let commented = "// check 1 == 1\nfn check(x: int) -> int { x }\n";
        assert!(!has_top_level_check(commented));

        let real = "fn f(x: int) -> int { x + 1 }\ncheck f(1) == 2\n";
        assert!(has_top_level_check(real));
    }
}
