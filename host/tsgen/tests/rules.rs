//! Structural ratchet and end-to-end ejection verification for `host/tsgen`.
//!
//! Ejected `.gen.{ts,svelte.ts,svelte,test.ts}` files are NOT committed in git —
//! they are materialized automatically by `tools/nina verify tsgen-eject` and
//! Vite. These tests verify:
//! 1. ZERO `.gen.*` files are tracked in git (`git ls-files`).
//! 2. Every `.lina` source under `host/web/{rules,memex,components,stores}`
//!    ejects cleanly and deterministically in memory (and matches any
//!    materialized output on disk).
//! 3. `tsgen sync` materializes a clean checkout from scratch, `tsgen check-all`
//!    guards freshness, and deleted `.lina` sources have their orphaned
//!    `.gen.*` outputs pruned.

use parse::lex::{Lexer, TokKind};
use shared::Located;
use std::{fs, path::Path, process::Command};
use tsgen::{
    Paths,
    batch::{TargetKind, discover, run_all},
    eject_in, eject_store_in, eject_svelte_in,
};

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap()
}

fn walk_gen_files(dir: &Path, root: &Path, found: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "node_modules" || n == "target" || n == ".git") {
                continue;
            }
            walk_gen_files(&path, root, found);
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.ends_with(".gen.ts")
                || name.ends_with(".gen.svelte.ts")
                || name.ends_with(".gen.svelte")
                || name.ends_with(".gen.test.ts")
            {
                let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().into_owned();
                found.push(rel);
            }
        }
    }
}

#[test]
fn no_gen_files_are_tracked_in_git() {
    let root = repo();
    let tracked: Vec<String> = if root.join(".git").exists() {
        let out = Command::new("git")
            .current_dir(root)
            .args(["ls-files", "*.gen.ts", "*.gen.svelte.ts", "*.gen.svelte", "*.gen.test.ts"])
            .output()
            .expect("git ls-files");
        assert!(out.status.success(), "git ls-files failed: {}", String::from_utf8_lossy(&out.stderr));
        std::str::from_utf8(&out.stdout)
            .unwrap()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(ToOwned::to_owned)
            .collect()
    } else {
        // Hermetic source copy (e.g. Nix store): contains only tracked files and no .git dir.
        let mut found = Vec::new();
        walk_gen_files(&root.join("host/web"), root, &mut found);
        found
    };
    assert!(
        tracked.is_empty(),
        "ejected .gen.* files must not be committed in git (found {}, e.g. {:?}); untrack with `git rm --cached` and let `tools/nina verify tsgen-eject` materialize them",
        tracked.len(),
        &tracked[..tracked.len().min(5)]
    );
}

// r[verify lina.eject.dot-member]
// Inspect tokens independently of code generation, including unused functions.
// Components also contain CSS selectors, so rely on AST ejection for those.
#[test]
fn no_kebab_case_dot_members_in_typescript_modules() {
    let mut hazards = Vec::new();
    for job in discover(repo()) {
        if matches!(job.kind, TargetKind::Component) {
            continue;
        }
        let src = fs::read_to_string(repo().join(&job.source)).unwrap();
        let mut after_dot = false;
        for token in Lexer::new(&src, 0, job.source.clone()) {
            if after_dot
                && let TokKind::Ident(name) = token.kind
                && name.contains('-')
            {
                let line = src[..token.location.span().start()].matches('\n').count() + 1;
                hazards.push(format!("{}:{line}: .{name}", job.source));
            }
            after_dot = matches!(token.kind, TokKind::Dot);
        }
    }
    assert!(hazards.is_empty(), "Space subtraction or use a string key:\n{}", hazards.join("\n"));
}

#[test]
fn every_rule_and_nina_module_ejects_cleanly() {
    let root = repo();
    let jobs = discover(root);
    assert!(jobs.len() >= 100, "expected >= 100 .lina modules under host/web, got {}", jobs.len());
    let mut rule_seen = 0;
    for job in &jobs {
        if job.source.starts_with("host/web/rules/") {
            rule_seen += 1;
        }
        let src = fs::read_to_string(root.join(&job.source))
            .unwrap_or_else(|e| panic!("{}: {e}", job.source));
        let paths = Paths {
            source: &job.source,
            module: &job.module,
            tests: job.tests.as_deref(),
        };
        let res = match job.kind {
            TargetKind::Rule => eject_in(root, &src, &paths),
            TargetKind::Component => eject_svelte_in(root, &src, &paths),
            TargetKind::Store => eject_store_in(root, &src, &paths),
            TargetKind::TestsOnly => tsgen::eject_tests_in(root, &src, &paths),
        };
        let ejected = res.unwrap_or_else(|r| {
            panic!(
                "{} no longer ejects: {}",
                job.source,
                r.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("; ")
            )
        });
        // If materialized on disk, verify on-disk output is fresh (not hand-edited/stale).
        let mod_path = root.join(&job.module);
        if mod_path.is_file() {
            let disk = fs::read_to_string(&mod_path).unwrap();
            assert!(
                disk == ejected.module,
                "{} on disk is stale vs {}: run `tools/nina verify tsgen-eject`",
                job.module,
                job.source
            );
        }
        if let (Some(trel), Some(ttext)) = (&job.tests, &ejected.tests) {
            let tpath = root.join(trel);
            if tpath.is_file() {
                let disk = fs::read_to_string(&tpath).unwrap();
                assert!(
                    disk == *ttext,
                    "{trel} on disk is stale vs {}: run `tools/nina verify tsgen-eject`",
                    job.source
                );
            }
        }
    }
    assert!(rule_seen > 0, "no rule module found under host/web/rules");
}

fn tsgen_cmd(dir: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_tsgen")).current_dir(dir).args(args).output().unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stderr).unwrap())
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn tsgen_sync_materializes_clean_tree_and_prunes_orphans() {
    let dir = scratch("batch_clean");
    fs::create_dir_all(dir.join("host/web/rules")).unwrap();
    fs::create_dir_all(dir.join("host/web/memex/app/state")).unwrap();
    fs::create_dir_all(dir.join("host/web/components")).unwrap();
    fs::create_dir_all(dir.join("host/web/src")).unwrap();

    fs::write(
        dir.join("host/web/rules/demo.lina"),
        "fn double(n: int) -> int { n * 2 }\ncheck double(3) == 6\n",
    )
    .unwrap();
    fs::write(
        dir.join("host/web/memex/app/state/sample.svelte.lina"),
        "struct SampleState @ts(class) {\n    count: int,\n}\n",
    )
    .unwrap();
    fs::write(
        dir.join("host/web/components/Chip.lina"),
        "props { label: str }\nhtml { <span>{label}</span> }\n",
    )
    .unwrap();
    // Hand-written file must never be touched or pruned.
    fs::write(dir.join("host/web/src/hand.ts"), "export const HAND = 1;\n").unwrap();

    // Clean tree: check-all fails because nothing is materialized yet.
    let rep_missing = run_all(&dir, true);
    assert!(!rep_missing.stale.is_empty(), "clean tree must report missing .gen.* outputs");

    // Materialize from scratch.
    let rep_sync = run_all(&dir, false);
    assert!(rep_sync.errors.is_empty(), "sync errors: {:?}", rep_sync.errors);
    assert_eq!(rep_sync.total, 3);
    assert_eq!(rep_sync.written, 3);
    assert!(dir.join("host/web/src/demo.gen.ts").is_file());
    assert!(dir.join("host/web/test/demo.gen.test.ts").is_file());
    assert!(dir.join("host/web/src/app/state/sample.gen.svelte.ts").is_file());
    assert!(dir.join("host/web/src/Chip.gen.svelte").is_file());

    // Now check-all passes cleanly.
    let rep_ok = run_all(&dir, true);
    assert!(rep_ok.errors.is_empty() && rep_ok.stale.is_empty(), "expected fresh: {rep_ok:?}");

    // Plant an orphaned .gen.ts file -> check-all flags it, sync removes it, hand.ts stays intact.
    let orphan = dir.join("host/web/src/deleted_old.gen.ts");
    fs::write(&orphan, "// orphan\n").unwrap();
    let rep_orphan = run_all(&dir, true);
    assert!(
        rep_orphan.stale.iter().any(|s| s.contains("deleted_old.gen.ts") && s.contains("orphan")),
        "expected orphan detection, got {:?}",
        rep_orphan.stale
    );
    let rep_pruned = run_all(&dir, false);
    assert_eq!(rep_pruned.removed, 1);
    assert!(!orphan.exists(), "orphan .gen.ts should be pruned");
    assert_eq!(fs::read_to_string(dir.join("host/web/src/hand.ts")).unwrap(), "export const HAND = 1;\n");
}

#[test]
fn tsgen_sync_writes_import_shims_and_their_ignore_file() {
    let dir = scratch("batch_shims");
    fs::create_dir_all(dir.join("host/web/rules")).unwrap();
    fs::create_dir_all(dir.join("host/web/memex/app/state")).unwrap();
    fs::create_dir_all(dir.join("host/web/src")).unwrap();
    fs::write(dir.join("host/web/rules/demo.lina"), "fn double(n: int) -> int { n * 2 }\n").unwrap();
    fs::write(dir.join("host/web/memex/app/state/sample.svelte.lina"), "struct SampleState @ts(class) {\n    count: int,\n}\n").unwrap();
    // A bridge claims the pure rules' import path; the rules then get no shim.
    fs::write(dir.join("host/web/memex/demoBridge.lina"), "// tsgen-shim: demo.ts\nfn triple(n: int) -> int { n * 3 }\n").unwrap();
    fs::write(dir.join("host/web/memex/quiet.lina"), "// tsgen-shim: none\nfn one() -> int { 1 }\n").unwrap();

    let rep = run_all(&dir, false);
    assert!(rep.errors.is_empty(), "sync errors: {:?}", rep.errors);
    let read = |rel: &str| fs::read_to_string(dir.join(rel)).unwrap();
    assert_eq!(
        read("host/web/src/demo.ts"),
        "// Generated from Nina (`host/web/memex/demoBridge.lina` -> `host/web/src/demoBridge.gen.ts`).\nexport * from './demoBridge.gen.ts';\n"
    );
    assert_eq!(
        read("host/web/src/app/state/sample.svelte.ts"),
        "// Generated from Nina (`host/web/memex/app/state/sample.svelte.lina` -> `host/web/src/app/state/sample.gen.svelte.ts`).\nexport * from './sample.gen.svelte.ts';\n"
    );
    assert!(!dir.join("host/web/src/demoBridge.ts").exists(), "a named shim replaces the default one");
    assert!(!dir.join("host/web/src/quiet.ts").exists(), "`// tsgen-shim: none` writes no shim");
    assert_eq!(
        read("host/web/src/.gitignore").lines().filter(|l| l.starts_with('/')).collect::<Vec<_>>(),
        ["/.gitignore", "/app/state/sample.svelte.ts", "/demo.ts"]
    );
    let fresh = run_all(&dir, true);
    assert!(fresh.errors.is_empty() && fresh.stale.is_empty(), "expected fresh: {fresh:?}");

    // A dropped source leaves an orphan shim: check flags it, sync prunes it.
    fs::remove_file(dir.join("host/web/memex/demoBridge.lina")).unwrap();
    let rep = run_all(&dir, false);
    assert!(rep.errors.is_empty(), "sync errors: {:?}", rep.errors);
    assert_eq!(
        read("host/web/src/demo.ts"),
        "// Generated from Nina (`host/web/rules/demo.lina` -> `host/web/src/demo.gen.ts`).\nexport * from './demo.gen.ts';\n",
        "the rules' default shim takes the path back"
    );

    // A hand-written file at a shim path is never overwritten.
    fs::write(dir.join("host/web/src/demo.ts"), "export const HAND = 1;\n").unwrap();
    let rep = run_all(&dir, false);
    assert!(rep.errors.iter().any(|e| e.contains("hand-written")), "expected a collision error: {:?}", rep.errors);
    assert_eq!(read("host/web/src/demo.ts"), "export const HAND = 1;\n");
    assert!(!read("host/web/src/.gitignore").contains("/demo.ts"), "a hand-written file is never ignored");
}

#[test]
fn the_binary_writes_both_files_and_check_mode_guards_them() {
    let dir = scratch("writes");
    fs::write(dir.join("a.lina"), "fn one() -> int { 1 }\ncheck one() == 1\n").unwrap();
    let args = ["a.lina", "a.gen.ts", "--tests", "a.gen.test.ts"];
    assert_eq!(tsgen_cmd(&dir, &args), (0, String::new()));
    assert!(fs::read_to_string(dir.join("a.gen.ts")).unwrap().contains("export function one(): number {"));
    assert!(fs::read_to_string(dir.join("a.gen.test.ts")).unwrap().contains("import { one } from './a.gen.ts';"));

    let check = ["--check", "a.lina", "a.gen.ts", "--tests", "a.gen.test.ts"];
    assert_eq!(tsgen_cmd(&dir, &check), (0, String::new()));

    // The source moves on and the materialized file does not: stale.
    fs::write(dir.join("a.lina"), "fn one() -> int { 2 }\ncheck one() == 2\n").unwrap();
    let (code, err) = tsgen_cmd(&dir, &check);
    assert_eq!(code, 1);
    assert!(err.contains("a.gen.ts is stale") && err.contains("a.gen.test.ts is stale"), "{err}");
    // Check mode wrote nothing.
    assert!(fs::read_to_string(dir.join("a.gen.ts")).unwrap().contains("return 1;"));
}

#[test]
fn a_refused_file_writes_nothing() {
    let dir = scratch("refuses");
    fs::write(dir.join("a.lina"), "fn bad(x: int) -> int {\n    x.0\n}\ncheck bad(1) == 1\n").unwrap();
    let (code, err) = tsgen_cmd(&dir, &["a.lina", "a.gen.ts", "--tests", "a.gen.test.ts"]);
    assert_eq!(code, 1);
    assert!(err.starts_with("a.lina:2:5: cannot eject numbered field: "), "{err}");
    assert!(!dir.join("a.gen.ts").exists() && !dir.join("a.gen.test.ts").exists());
}
